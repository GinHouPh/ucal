//! In-memory prototype state: mirrors the HTML prototype's `state` object.

use crate::engine::{
    Activity, Agent, Command, Engine, EngineEvent, Profile, Project, Session, Settings, Snapshot,
    ViewState,
};
use crate::mock_engine::MockEngine;
use eframe::egui::{self, Rect};
use std::collections::HashMap;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Overview,
    Sessions,
    Activity,
    Agents,
    Compare,
    Projects,
    Profiles,
    Settings,
    Live,
}

impl Page {
    pub fn breadcrumb(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Sessions => "All sessions",
            Self::Activity => "History",
            Self::Agents => "Agent registry",
            Self::Compare => "Compare results",
            Self::Projects => "Projects",
            Self::Profiles => "Profiles",
            Self::Settings => "Settings",
            Self::Live => "Live sessions",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutMode {
    SplitV,
    /// One large pane on the left, two stacked on the right (the v2 `lw` grid).
    Wide,
    SplitH,
    Grid2,
    Grid4,
    Grid6,
    Focus,
}

/// What a pressed Esc means, given the shell state (checklist F11-3).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum EscapeRoute {
    /// Fullscreen owns Esc: it is the documented exit beside the tile button.
    ExitFullscreen,
    /// Close an open dialog.
    CloseDialog,
    /// A focused terminal keeps the key (vim, less); nobody else wants it.
    None,
}

/// Esc routing: fullscreen first, then dialogs; otherwise the shell does
/// nothing, so a focused terminal keeps the key. Fullscreen is the exception:
/// there Esc is the exit the user expects (like tmux).
pub fn route_escape(live_fullscreen: bool, modal_open: bool) -> EscapeRoute {
    if live_fullscreen {
        EscapeRoute::ExitFullscreen
    } else if modal_open {
        EscapeRoute::CloseDialog
    } else {
        // Terminal focused or not: with no dialog open nobody claims Esc.
        EscapeRoute::None
    }
}

impl LayoutMode {
    /// Parses `LayoutMode::key()` back, for restoring the stored workspace.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.key() == key)
    }

    pub const ALL: [LayoutMode; 7] = [
        LayoutMode::SplitV,
        LayoutMode::SplitH,
        LayoutMode::Wide,
        LayoutMode::Grid2,
        LayoutMode::Grid4,
        LayoutMode::Grid6,
        LayoutMode::Focus,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Wide => "wide",
            Self::SplitV => "splitv",
            Self::SplitH => "splith",
            Self::Grid2 => "grid2",
            Self::Grid4 => "grid4",
            Self::Grid6 => "grid6",
            Self::Focus => "focus",
        }
    }

    /// Human label, used by the palette's layout entries.
    pub fn label(self) -> &'static str {
        match self {
            Self::Wide => "One large, two small",
            Self::SplitV => "Split 2 · side by side",
            Self::SplitH => "Split · stacked",
            Self::Grid2 => "2-up",
            Self::Grid4 => "2 × 2",
            Self::Grid6 => "3 × 2",
            Self::Focus => "Focus",
        }
    }

    pub fn columns(self) -> usize {
        match self {
            Self::Wide => 0, // special-cased in the grid (1.35fr / 1fr)
            Self::SplitV | Self::Grid2 | Self::Grid4 => 2,
            Self::SplitH | Self::Focus => 1,
            Self::Grid6 => 3,
        }
    }

    pub fn rows(self) -> usize {
        match self {
            Self::Wide => 0, // special-cased in the grid
            Self::SplitV | Self::Grid2 | Self::Focus => 1,
            Self::SplitH | Self::Grid4 | Self::Grid6 => 2,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Modal {
    Launch {
        agent: String,
        project: String,
        profile: String,
        label: String,
    },
    AddProject {
        name: String,
        path: String,
        branch: String,
    },
    AddAgent {
        name: String,
        command: String,
        vendor: String,
        description: String,
    },
    AddProfile {
        name: String,
        description: String,
        agent: String,
        /// Selected workspace path, or "" for decide-at-launch.
        project: String,
        worktree: bool,
        readonly: bool,
    },
    SessionDetails {
        session: String,
    },
    /// Stopping a live process kills the running agent, so it asks first.
    ConfirmStop {
        session: String,
    },
    /// Broadcasting into a session that is waiting for input may answer the
    /// agent mid-question, so it names the affected sessions first (F9-3).
    ConfirmBroadcast {
        waiting: Vec<String>,
    },
    /// Launching a second session into a folder that already has one (F10-3).
    ConfirmSharedFolder {
        agent: String,
        project: String,
        profile: String,
        label: String,
        directory: String,
    },
    /// A team config parsed but not applied: the commands are shown and an
    /// explicit confirm applies them (checklist SEC-6).
    ConfirmImport {
        path: String,
        agents: Vec<(String, String)>,
        profiles: Vec<String>,
    },
    ConfirmDelete {
        session: String,
    },
    ConfirmRemoveProject {
        id: String,
    },
    ConfirmCleanup {
        session: String,
    },
    ConfirmCleanupAll {
        count: usize,
    },
    ConfirmClearActivity,
    AgentEdit {
        id: String,
        /// The id is editable; changing it moves profiles with the agent.
        new_id: String,
        name: String,
        command: String,
    },
    ProjectEdit {
        id: String,
        name: String,
        path: String,
        branch: String,
    },
    ProfileEdit {
        id: String,
        name: String,
        description: String,
        agent: String,
        /// Selected workspace path, or "" for decide-at-launch.
        project: String,
        worktree: bool,
        readonly: bool,
        /// Draft name for a variable that is not declared yet.
        new_variable: String,
        /// Typed secret values, keyed by secret id, until each row is saved.
        values: std::collections::HashMap<String, String>,
    },
    /// Import a team config file from a typed or pasted path.
    ImportTeamConfig {
        path: String,
    },
    /// The Ctrl+K command palette: query plus the highlighted row.
    Palette {
        query: String,
        selected: usize,
    },
    Help,
}

impl Modal {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Launch { .. } => "Launch an agent",
            Self::AddProject { .. } => "Add project workspace",
            Self::AddAgent { .. } => "Register a CLI agent",
            Self::AddProfile { .. } => "Create session profile",
            Self::SessionDetails { .. } => "Session details",
            Self::ConfirmStop { .. } => "Stop this session?",
            Self::ConfirmBroadcast { .. } => "Broadcast into waiting sessions?",
            Self::ConfirmSharedFolder { .. } => "Share the folder?",
            Self::ConfirmImport { .. } => "Trust this config?",
            Self::ConfirmDelete { .. } => "Remove this session?",
            Self::ConfirmRemoveProject { .. } => "Remove this project?",
            Self::ConfirmCleanup { .. } => "Remove the worktree?",
            Self::ConfirmCleanupAll { .. } => "Remove finished worktrees?",
            Self::ConfirmClearActivity => "Clear the activity history?",
            Self::AgentEdit { .. } => "Configure agent",
            Self::ProjectEdit { .. } => "Edit project",
            Self::ProfileEdit { .. } => "Edit profile",
            Self::ImportTeamConfig { .. } => "Import team config",
            Self::Palette { .. } => "Command palette",
            Self::Help => "Keyboard shortcuts",
        }
    }

    pub fn confirm_label(&self) -> &'static str {
        match self {
            Self::Launch { .. } => "Create session ↗",
            Self::AddProject { .. } => "Add project",
            Self::AddAgent { .. } => "Register agent",
            Self::AddProfile { .. } => "Save profile",
            Self::SessionDetails { .. } | Self::Help => "Close",
            Self::ConfirmStop { .. } => "Stop session",
            Self::ConfirmBroadcast { .. } => "Send broadcast",
            Self::ConfirmSharedFolder { .. } => "Launch anyway",
            Self::ConfirmImport { .. } => "Trust and import",
            Self::ConfirmDelete { .. } => "Remove session",
            Self::ConfirmRemoveProject { .. } => "Remove project",
            Self::ConfirmCleanup { .. } => "Remove worktree",
            Self::ConfirmCleanupAll { .. } => "Remove worktrees",
            Self::ConfirmClearActivity => "Clear history",
            Self::AgentEdit { .. } => "Save changes",
            Self::ProjectEdit { .. } => "Save project",
            Self::ProfileEdit { .. } => "Save profile",
            Self::ImportTeamConfig { .. } => "Import",
            Self::Palette { .. } => "Run",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Toast {
    pub message: String,
    pub shown_at: Instant,
}

pub struct AppState {
    pub page: Page,
    /// Set when `apply` changed which modal is open, so the modal shell can
    /// ignore the very click that opened it (it is still this frame's pointer
    /// event and would otherwise read as a click outside the new dialog).
    pub modal_opened_this_frame: bool,
    pub sidebar_collapsed: bool,
    pub status_filter: String,
    pub project_filter: String,
    pub query: String,
    pub selected_session: String,
    pub selected_project: String,
    pub live_project: String,
    pub layout_mode: LayoutMode,
    pub maximized_session: Option<String>,
    /// The session currently being dragged across the live canvas grid, if
    /// any. Drop it on another tile to swap the two panes.
    pub dragging_session: Option<String>,
    /// Fullscreen view mode: the focused live session fills the whole window
    /// content (rail and top bar hidden). Ephemeral: Esc or the tile's exit
    /// button leaves it, and navigating away clears it.
    pub live_fullscreen: bool,
    pub quick_project: String,
    pub quick_agent: String,
    pub broadcast_text: String,
    /// Sessions the next broadcast goes to; empty means "every active session".
    pub broadcast_targets: Vec<String>,
    pub activity_search: String,
    pub activity_type: String,
    pub activity_project: String,
    pub modal: Option<Modal>,
    pub toast: Option<Toast>,
    /// Tile the keyboard and mouse are routed to (the maximized tile by default).
    pub focused_tile: Option<String>,
    /// Terminal surface rects painted this frame, keyed by session id, plus the
    /// cell metrics they were painted with. Input coordinates are resolved here.
    pub tile_surfaces: HashMap<String, (Rect, f32, f32)>,
    pub mouse_buttons_down: u8,
    pub mouse_wheel_remainder: f32,
    /// Schema v2 Compare view: the sessions picked for comparison.
    pub compare_sel: Vec<String>,
    /// Schema v2 `g`-chord: when `g` was pressed, if a second key may finish
    /// the chord (900 ms window, like the prototype).
    pub chord_at: Option<std::time::Instant>,
    /// Which engine is running, shown in the rail footer.
    pub engine_label: &'static str,
    /// Last view state handed to the engine, so writes happen only on change.
    saved_view: ViewState,
    saved_session_search: String,
    saved_activity_filter: crate::engine::ActivityFilter,
    engine: Box<dyn Engine>,
    pub snapshot: Snapshot,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new(Box::new(MockEngine::new()), "prototype")
    }
}

impl AppState {
    /// Opens the live engine (real PTYs) and starts the app on it.
    pub fn live() -> Result<Self, String> {
        let engine = crate::live_engine::LiveEngine::bootstrap()?;
        Ok(Self::new(Box::new(engine), "live"))
    }

    fn new(engine: Box<dyn Engine>, engine_label: &'static str) -> Self {
        let snapshot = engine.snapshot();
        Self {
            modal_opened_this_frame: false,
            page: Page::Overview,
            live_fullscreen: false,
            dragging_session: None,
            compare_sel: Vec::new(),
            chord_at: None,
            sidebar_collapsed: snapshot.sidebar_collapsed,
            status_filter: "all".into(),
            project_filter: "all".into(),
            query: String::new(),
            // Selections come from the projection, so a live engine opens on a
            // real project and a real agent instead of prototype ids.
            selected_session: snapshot
                .sessions
                .first()
                .map(|session| session.id.clone())
                .unwrap_or_default(),
            selected_project: snapshot
                .projects
                .first()
                .map(|project| project.id.clone())
                .unwrap_or_default(),
            live_project: snapshot
                .projects
                .first()
                .map(|project| project.id.clone())
                .unwrap_or_default(),
            layout_mode: snapshot
                .restore
                .layout
                .as_deref()
                .and_then(LayoutMode::from_key)
                .unwrap_or(LayoutMode::Grid2),
            maximized_session: None,
            quick_project: snapshot
                .projects
                .first()
                .map(|project| project.id.clone())
                .unwrap_or_default(),
            quick_agent: snapshot
                .launchable_agents()
                .first()
                .map(|agent| agent.id.clone())
                .unwrap_or_default(),
            broadcast_text: String::new(),
            broadcast_targets: Vec::new(),
            activity_search: String::new(),
            saved_session_search: String::new(),
            activity_type: "all".into(),
            activity_project: "all".into(),
            modal: None,
            toast: None,
            focused_tile: None,
            tile_surfaces: HashMap::new(),
            mouse_buttons_down: 0,
            mouse_wheel_remainder: 0.0,
            engine_label,
            saved_view: ViewState::default(),
            saved_activity_filter: crate::engine::ActivityFilter::default(),
            engine,
            snapshot,
        }
    }
}

impl AppState {
    /// True when the engine owns real PTY sessions (and a store on disk).
    pub fn is_live(&self) -> bool {
        self.engine_label == "live"
    }

    // ---- Snapshot projection -------------------------------------------------
    // The engine owns domain state; the UI reads this projection and sends
    // commands. These accessors keep page code free of engine details.

    pub fn projects(&self) -> &[Project] {
        &self.snapshot.projects
    }

    pub fn agents(&self) -> &[Agent] {
        &self.snapshot.agents
    }

    pub fn activities(&self) -> &[Activity] {
        &self.snapshot.activities
    }

    pub fn profiles(&self) -> &[Profile] {
        &self.snapshot.profiles
    }

    pub fn settings(&self) -> &Settings {
        &self.snapshot.settings
    }

    pub fn agent(&self, id: &str) -> Option<&Agent> {
        self.snapshot.agent(id)
    }

    pub fn project(&self, id: &str) -> Option<&Project> {
        self.snapshot.project(id)
    }

    /// Every projected session, live or restored.
    pub fn sessions(&self) -> &[Session] {
        &self.snapshot.sessions
    }

    pub fn session(&self, id: &str) -> Option<&Session> {
        self.snapshot.session(id)
    }

    pub fn agent_name(&self, id: &str) -> String {
        self.snapshot.agent_name(id)
    }

    pub fn project_name(&self, id: &str) -> String {
        self.snapshot.project_name(id)
    }

    pub fn launchable_agents(&self) -> Vec<&Agent> {
        self.snapshot.launchable_agents()
    }

    pub fn active_count(&self) -> usize {
        self.snapshot.active_count()
    }

    pub fn running_count(&self) -> usize {
        self.snapshot.running_count()
    }

    pub fn waiting_count(&self) -> usize {
        self.snapshot.waiting_count()
    }

    pub fn missing_agent_count(&self) -> usize {
        self.snapshot.missing_agent_count()
    }

    pub fn available_agent_count(&self) -> usize {
        self.snapshot.available_agent_count()
    }

    pub fn project_session_count(&self, project_id: &str) -> usize {
        self.snapshot.project_session_count(project_id)
    }

    /// Sessions of the selected project, capped at four (`renderOverview`).
    pub fn overview_sessions(&self) -> Vec<&Session> {
        self.snapshot.project_sessions(&self.selected_project)
    }

    pub fn focused_session(&self) -> Option<&Session> {
        self.snapshot.focused(&self.selected_session)
    }

    /// The session that owns the single-pane view: the maximized tile, or - in
    /// the Focus layout - the focused tile, else the first visible session.
    /// Fullscreen engages exactly when this returns a session, which is why the
    /// Focus layout can go fullscreen too.
    pub fn single_pane_session(&self) -> Option<String> {
        if let Some(id) = self.maximized_session.clone() {
            return Some(id);
        }
        if self.layout_mode != LayoutMode::Focus {
            return None;
        }
        if let Some(id) = self.focused_tile.clone() {
            if self.snapshot.session(&id).is_some() {
                return Some(id);
            }
        }
        self.snapshot
            .live_sessions(&self.live_project, None)
            .first()
            .map(|session| session.id.clone())
    }
    /// `renderSessions` filtering: status + project + case-insensitive text.
    /// The usage rows of the last `days` days, aggregated per agent.
    pub fn usage_last_days(&self, days: u32) -> Vec<crate::engine::UsageRow> {
        let cutoff = today_minus(days);
        let mut per_agent: Vec<crate::engine::UsageRow> = Vec::new();
        for row in &self.snapshot.usage {
            if row.day < cutoff {
                continue;
            }
            if !per_agent.iter().any(|slot| slot.agent == row.agent) {
                per_agent.push(crate::engine::UsageRow {
                    agent: row.agent.clone(),
                    day: String::new(),
                    input_tokens: 0,
                    output_tokens: 0,
                    cache_read_tokens: 0,
                    cache_write_tokens: 0,
                    cost: None,
                });
            }
            let slot = per_agent
                .iter_mut()
                .find(|slot| slot.agent == row.agent)
                .expect("just pushed");
            slot.input_tokens += row.input_tokens;
            slot.output_tokens += row.output_tokens;
            slot.cache_read_tokens += row.cache_read_tokens;
            slot.cache_write_tokens += row.cache_write_tokens;
            if let Some(cost) = row.cost {
                slot.cost = Some(slot.cost.unwrap_or(0.0) + cost);
            }
        }
        per_agent
    }

    pub fn filtered_sessions(&self) -> Vec<&Session> {
        self.snapshot
            .filter_sessions(&self.status_filter, &self.project_filter, &self.query)
    }

    pub fn filtered_activities(&self) -> Vec<&Activity> {
        self.snapshot.filter_activities(
            &self.activity_type,
            &self.activity_project,
            &self.activity_search,
        )
    }

    pub fn live_sessions(&self) -> Vec<&Session> {
        self.snapshot
            .live_sessions(&self.live_project, self.maximized_session.as_deref())
    }

    // ---- Commands ------------------------------------------------------------

    /// Sends one command to the engine and refreshes the projection.
    /// Tells the engine how many terminal cells a surface can show. Cheap when
    /// nothing changed: the engine answers `false` and nothing is re-projected,
    /// so this is safe to call every frame.
    pub fn resize_terminal(&mut self, session: &str, rows: u16, cols: u16) {
        if self.engine.resize_terminal(session, rows, cols) {
            self.refresh();
        }
    }

    pub fn dispatch(&mut self, command: Command) -> Vec<EngineEvent> {
        let events = self.engine.dispatch(command);
        self.refresh();
        for event in &events {
            self.handle_event(event);
        }
        events
    }

    // ---- Terminal input ------------------------------------------------------

    /// Session that should receive keystrokes: only the focused tile of a live,
    /// running session, and never while a dialog owns the keyboard.
    pub fn input_target(&self) -> Option<String> {
        if self.page != Page::Live || self.modal.is_some() {
            return None;
        }
        let id = self.focused_tile.as_deref()?;
        let session = self.snapshot.session(id)?;
        if !session.status.is_active() {
            return None;
        }
        self.snapshot.terminal(id).map(|_| session.id.clone())
    }

    /// Routes this frame's events to the focused terminal. Called once per
    /// frame after the pages are painted, so it sees the surfaces of this frame.
    pub fn pump_terminal_input(&mut self, ctx: &egui::Context) {
        let Some(id) = self.input_target() else {
            return;
        };
        let Some(grid) = self.snapshot.terminal(&id).cloned() else {
            return;
        };
        let events = ctx.input(|input| input.events.clone());
        let modifiers = ctx.input(|input| input.modifiers);
        let actions = crate::terminal_input::translate(&events, grid.modes, modifiers);
        if actions.copy_screen {
            let text = crate::terminal_input::screen_text(&grid);
            ctx.copy_text(text);
            self.notify("Screen copied to the clipboard.");
        }
        if !actions.bytes.is_empty() {
            self.dispatch(Command::WriteInput {
                session: id.clone(),
                bytes: actions.bytes,
            });
        }

        let Some((surface, advance, line_height)) = self.tile_surfaces.get(&id).copied() else {
            return;
        };
        let pointer = ctx.input(|input| input.pointer.interact_pos());
        let mouse = crate::terminal_input::translate_mouse(crate::terminal_input::MouseInput {
            events: &events,
            surface,
            rows: grid.rows,
            cols: grid.cols,
            advance,
            line_height,
            modes: grid.modes,
            current_modifiers: modifiers,
            pointer_position: pointer,
            buttons_down: self.mouse_buttons_down,
            wheel_remainder: self.mouse_wheel_remainder,
        });
        self.mouse_buttons_down = mouse.buttons_down;
        self.mouse_wheel_remainder = mouse.wheel_remainder;
        if !mouse.reports.is_empty() {
            let bytes = mouse.reports.concat();
            self.dispatch(Command::WriteInput {
                session: id.clone(),
                bytes,
            });
        }
        if mouse.scroll != 0 && self.engine.scroll_terminal(&id, mouse.scroll) {
            self.refresh();
        }
    }

    /// Advances the engine one frame. Cheap for the static prototype engine;
    /// the live engine drains PTY output and re-projects when it changed.
    pub fn tick(&mut self) {
        let events = self.engine.tick();
        self.refresh();
        for event in &events {
            self.handle_event(event);
        }
        self.persist_view();
    }

    fn handle_event(&mut self, event: &EngineEvent) {
        match event {
            EngineEvent::Toast(message) | EngineEvent::Error(message) => {
                self.notify(message.clone())
            }
            EngineEvent::TranscriptSaved(path) => {
                self.toast = Some(Toast {
                    message: format!("Transcript saved to {path}"),
                    shown_at: Instant::now(),
                });
            }
            // F10-3: the launch was held back; swap the dialog for the
            // shared-folder confirm so confirming re-sends the same launch.
            EngineEvent::ConfirmSharedFolder { .. } => {}
            // SEC-6: the import preview is routed where the dialog opened.
            EngineEvent::ImportPreview { .. } => {}
            EngineEvent::SessionCreated(id) => self.selected_session = id.clone(),
            EngineEvent::ProjectCreated(id) => self.selected_project = id.clone(),
            EngineEvent::ProjectRemoved(id) => {
                // Drop the removed project from every selection so no view
                // keeps naming a workspace that is gone.
                if self.selected_project == *id {
                    self.selected_project = self
                        .snapshot
                        .projects
                        .first()
                        .map(|project| project.id.clone())
                        .unwrap_or_default();
                }
                if self.live_project == *id {
                    self.live_project = self.selected_project.clone();
                }
                if self.activity_project == *id {
                    self.activity_project = "all".into();
                }
                self.broadcast_targets.retain(|target| target != id);
            }
        }
    }

    /// Hands the engine the view state and activity filter only when the user
    /// actually changed them, so the store is not polled every frame.
    fn persist_view(&mut self) {
        let filter = crate::engine::ActivityFilter {
            kind: self.activity_type.clone(),
            project: self.activity_project.clone(),
            search: self.activity_search.clone(),
        };
        if filter != self.saved_activity_filter {
            self.engine.set_activity_filter(&filter);
            self.saved_activity_filter = filter;
            self.refresh();
        }
        if self.query != self.saved_session_search {
            self.engine.set_session_search(&self.query);
            self.saved_session_search = self.query.clone();
            self.refresh();
        }
        let view = ViewState {
            layout: self.layout_mode.key().to_string(),
            selected_session: self.selected_session.clone(),
            maximized_session: self.maximized_session.clone(),
            sidebar_collapsed: self.sidebar_collapsed,
        };
        if view != self.saved_view {
            self.engine.save_view(&view);
            self.saved_view = view;
        }
    }

    /// Re-reads the engine projection (after a command or on startup).
    pub fn refresh(&mut self) {
        self.snapshot = self.engine.snapshot();
        // A renamed (or removed) agent must not leave the quick-launch dropdown
        // pointing at an id that no longer exists.
        if !self.snapshot.agents.is_empty()
            && !self
                .snapshot
                .agents
                .iter()
                .any(|agent| agent.id == self.quick_agent)
        {
            self.quick_agent = self
                .snapshot
                .launchable_agents()
                .first()
                .map(|agent| agent.id.clone())
                .unwrap_or_default();
        }
    }

    pub fn notify(&mut self, message: impl Into<String>) {
        self.toast = Some(Toast {
            message: message.into(),
            shown_at: Instant::now(),
        });
    }
}

#[cfg(test)]
mod usage_tests {
    use super::*;
    use crate::engine::UsageRow;

    #[test]
    fn usage_aggregates_per_agent_within_the_window() {
        let mut app = AppState::default();
        app.snapshot.usage = vec![
            UsageRow {
                agent: "claude".into(),
                day: today_minus(0),
                input_tokens: 100,
                output_tokens: 50,
                cache_read_tokens: 10,
                cache_write_tokens: 5,
                cost: Some(0.5),
            },
            UsageRow {
                agent: "claude".into(),
                day: today_minus(3),
                input_tokens: 200,
                output_tokens: 60,
                cache_read_tokens: 20,
                cache_write_tokens: 6,
                cost: Some(0.25),
            },
            UsageRow {
                agent: "codex".into(),
                day: today_minus(9),
                input_tokens: 10,
                output_tokens: 5,
                cache_read_tokens: 1,
                cache_write_tokens: 1,
                cost: None,
            },
        ];
        let rows = app.usage_last_days(7);
        // Codex's only row is 9 days old, outside the window.
        assert_eq!(rows.len(), 1);
        let claude = rows.iter().find(|row| row.agent == "claude").unwrap();
        assert_eq!(claude.input_tokens, 300);
        assert_eq!(claude.output_tokens, 110);
        assert_eq!(claude.cost, Some(0.75));
        // Rows outside the window drop out: the 3-day-old claude row and all
        // of codex (9 days old) fall away with a 2-day window.
        let rows = app.usage_last_days(2);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].agent, "claude");
        assert_eq!(rows[0].input_tokens, 100);
    }
}

#[cfg(test)]
mod escape_tests {
    use super::*;

    #[test]
    fn esc_leaves_focused_terminals_alone_but_exits_fullscreen() {
        // Checklist F11-3: Esc is vim's key; the shell only takes it back in
        // fullscreen or to close a dialog. With no dialog open the shell does
        // nothing, so the focused terminal keeps it.
        assert_eq!(route_escape(false, false), EscapeRoute::None);
        assert_eq!(
            route_escape(true, false),
            EscapeRoute::ExitFullscreen,
            "fullscreen keeps its documented exit"
        );
        assert_eq!(
            route_escape(false, true),
            EscapeRoute::CloseDialog,
            "a dialog closes on Esc"
        );
        assert_eq!(route_escape(true, true), EscapeRoute::ExitFullscreen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::Action;
    use crate::engine::SessionStatus;

    /// Builds an app on the live engine against a throwaway store, so the whole
    /// AppState path (commands, tick, projection) runs against real PTYs.
    fn live_app() -> AppState {
        let dir = std::env::temp_dir().join(format!(
            "ucal-app-live-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        live_app_at(&dir)
    }

    fn live_app_at(dir: &std::path::Path) -> AppState {
        // A shell every supported OS ships, so these tests are not Windows-only.
        let executable = if cfg!(windows) { "cmd.exe" } else { "sh" };
        let store = ucal_core::SqliteStore::open(dir.join("app.sqlite3")).unwrap();
        let registry = ucal_core::AgentRegistry::parse(&format!(
            "[agents.sh]
name = \"Shell\"
executable = \"{executable}\"
args = []
"
        ))
        .unwrap();
        let engine = crate::live_engine::LiveEngine::new(store, registry);
        AppState::new(Box::new(engine), "live")
    }

    fn pump(app: &mut AppState, done: impl Fn(&AppState) -> bool) -> bool {
        for _ in 0..120 {
            app.tick();
            if done(app) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        false
    }

    fn screen(app: &AppState, id: &str) -> String {
        let Some(grid) = app.snapshot.terminal(id).cloned() else {
            return String::new();
        };
        (0..grid.rows)
            .map(|row| grid.row_text(row))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_session_details_name_the_profile() {
        // Checklist F9-2: the session record keeps its profile and the
        // details modal shows it.
        let dir = std::env::temp_dir().join(format!(
            "ucal-profile-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = live_app_at(&dir);
        let project = app.projects()[0].id.clone();
        // Without a profile (and none selected) the session stays honest.
        app.dispatch(Command::Launch {
            agent: "sh".into(),
            project: project.clone(),
            profile: String::new(),
            label: "plain".into(),
        });
        app.tick();
        let plain = app.snapshot.sessions[0].clone();
        assert!(
            plain.profile.is_none(),
            "no profile, no invented name: {:?}",
            plain.profile
        );
        // With a profile, the session records it by name.
        app.dispatch(Command::AddProfile {
            project: None,
            name: "Relaunch profile".into(),
            description: String::new(),
            agent: "sh".into(),
            worktree: false,
            readonly: false,
        });
        let profile = app.snapshot.profiles[0].id.clone();
        // The plain session is still running in the same folder: launch
        // past the shared-folder confirm (F10-3).
        app.dispatch(Command::LaunchAnyway {
            agent: "sh".into(),
            project,
            profile,
            label: "profiled".into(),
        });
        app.tick();
        let session = app.snapshot.sessions[0].clone();
        assert_eq!(
            session.profile.as_deref(),
            Some("Relaunch profile"),
            "the session carries its profile"
        );
    }

    #[test]
    fn a_missing_project_folder_is_marked_and_launch_refuses() {
        // Checklist F6-2: a moved or deleted folder is visible on the card,
        // launch refuses with a next step, and editing relocates the project.
        let dir = std::env::temp_dir().join(format!(
            "ucal-gone-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let project_dir = dir.join("vanishing");
        std::fs::create_dir_all(&project_dir).unwrap();
        let mut app = live_app_at(&dir);
        app.dispatch(Command::AddProject {
            name: "Vanishing".into(),
            path: project_dir.to_string_lossy().to_string(),
            branch: String::new(),
        });
        app.tick();
        assert!(
            !app.snapshot
                .projects
                .iter()
                .find(|project| project.name == "vanishing")
                .unwrap()
                .folder_missing,
            "a present folder is not marked"
        );
        // The folder disappears; the engine's tick notices on its own.
        std::fs::remove_dir_all(&project_dir).unwrap();
        assert!(
            pump(&mut app, |app| {
                app.snapshot
                    .projects
                    .iter()
                    .find(|project| project.name == "vanishing")
                    .is_some_and(|project| project.folder_missing)
            }),
            "the gone folder is marked"
        );
        let project = app
            .snapshot
            .projects
            .iter()
            .find(|project| project.name == "vanishing")
            .expect("the project row stays")
            .clone();
        // Launch refuses with an actionable message.
        let events = app.dispatch(Command::Launch {
            agent: "sh".into(),
            project: project.id.clone(),
            profile: String::new(),
            label: "gone".into(),
        });
        let EngineEvent::Error(message) = &events[0] else {
            panic!("expected a refusal, got {events:?}");
        };
        assert!(
            message.contains("vanishing") && message.contains("Edit the project"),
            "the refusal names the project and the fix: {message}"
        );
        // Editing the path relocates the project and launching works.
        let relocated = dir.join("relocated");
        std::fs::create_dir_all(&relocated).unwrap();
        app.dispatch(Command::UpdateProject {
            id: project.id.clone(),
            name: "Vanishing".into(),
            path: relocated.to_string_lossy().to_string(),
            branch: String::new(),
        });
        app.tick();
        let project = app
            .snapshot
            .projects
            .iter()
            .find(|project| project.id == project.id)
            .unwrap()
            .clone();
        assert!(!project.folder_missing, "the relocation clears the mark");
        let events = app.dispatch(Command::Launch {
            agent: "sh".into(),
            project: project.id,
            profile: String::new(),
            label: "relocated".into(),
        });
        assert!(
            matches!(events.as_slice(), [EngineEvent::SessionCreated(_), ..]),
            "the relocated project launches: {events:?}"
        );
    }

    #[test]
    fn a_palette_reload_rereads_the_registry_file() {
        // Checklist F1-5: the documented reload step re-reads agents.toml.
        let dir = std::env::temp_dir().join(format!(
            "ucal-reload-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let executable = if cfg!(windows) { "cmd.exe" } else { "sh" };
        let path = dir.join("agents.toml");
        std::fs::write(
            &path,
            format!(
                "[agents.one]
name = \"One\"
executable = \"{executable}\"
args = []
"
            ),
        )
        .unwrap();
        let registry =
            ucal_core::AgentRegistry::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let store = ucal_core::SqliteStore::open(dir.join("app.sqlite3")).unwrap();
        let engine =
            crate::live_engine::LiveEngine::with_registry_path(store, registry, path.clone());
        let mut app = AppState::new(Box::new(engine), "live");
        assert!(app.snapshot.agents.iter().any(|agent| agent.id == "one"));
        // Edit the file on disk, then reload through the palette action.
        std::fs::write(
            &path,
            format!(
                "[agents.one]
name = \"One\"
executable = \"{executable}\"
args = []
[agents.two]
name = \"Two\"
executable = \"{executable}\"
args = []
"
            ),
        )
        .unwrap();
        app.apply(Action::ReloadRegistry);
        assert!(
            app.snapshot.agents.iter().any(|agent| agent.id == "two"),
            "the reloaded registry reached the snapshot"
        );
        // A broken file is refused and leaves the registry as it was.
        std::fs::write(&path, "not toml at all = = =").unwrap();
        app.apply(Action::ReloadRegistry);
        assert!(
            app.snapshot.agents.iter().any(|agent| agent.id == "two"),
            "a refused reload keeps the previous registry"
        );
    }

    #[test]
    fn broadcasting_into_a_waiting_session_asks_first() {
        // Checklist F9-3: a session that is waiting for input may be mid
        // question; the broadcast names it before sending.
        let mut app = AppState::default();
        let waiting = app
            .sessions()
            .iter()
            .find(|session| session.status == SessionStatus::Waiting)
            .map(|session| session.id.clone())
            .expect("the mock has a waiting session");
        app.broadcast_text = "hello there".into();
        app.broadcast_targets = vec![waiting.clone()];
        app.apply(Action::Broadcast);
        match &app.modal {
            Some(Modal::ConfirmBroadcast { waiting: named }) => {
                assert_eq!(named.len(), 1, "the modal names the waiting session");
            }
            other => panic!("expected a broadcast confirm modal, got {other:?}"),
        }
        // Confirming sends it and closes the dialog.
        app.apply(Action::ConfirmModal);
        assert!(app.modal.is_none());

        // A running-only selection sends without asking.
        let running = app
            .sessions()
            .iter()
            .find(|session| matches!(session.status, SessionStatus::Running))
            .map(|session| session.id.clone())
            .expect("the mock has a running session");
        app.broadcast_targets = vec![running];
        app.apply(Action::Broadcast);
        assert!(
            app.modal.is_none(),
            "no confirm needed for running sessions"
        );
    }

    #[test]
    fn quick_launch_follows_a_renamed_agent() {
        // The mock engine keeps everything in memory, so the test never touches
        // the real agents.toml that a rename would rewrite.
        let mut app = AppState::new(Box::new(crate::mock_engine::MockEngine::new()), "mock");
        let original = app.snapshot.agents[0].id.clone();
        app.quick_agent = original.clone();
        let new_id = format!("{original}-moved");
        app.dispatch(Command::RenameAgent {
            id: original,
            new_id: new_id.clone(),
        });
        assert_eq!(app.quick_agent, new_id, "the selection follows the rename");
    }

    #[test]
    fn a_live_launch_flows_from_action_to_terminal_bytes() {
        let mut app = live_app();
        assert_eq!(app.engine_label, "live");
        let project = app.projects()[0].id.clone();
        app.apply(Action::GoLive(project.clone()));
        assert_eq!(app.page, Page::Live);

        app.modal = Some(Modal::Launch {
            agent: "sh".into(),
            project,
            profile: "default".into(),
            label: "live test".into(),
        });
        app.apply(Action::ConfirmModal);
        assert_eq!(app.snapshot.sessions.len(), 1);
        let id = app.selected_session.clone();
        // Confirm lands in the session table; the canvas is where input lives.
        let project = app.projects()[0].id.clone();
        app.apply(Action::GoLive(project));
        // Entering the canvas focuses the selected tile, so typing works at once.
        assert_eq!(app.input_target().as_deref(), Some(id.as_str()));

        // Clicking the tile maximises it and keeps the focus.
        app.apply(Action::Maximize(id.clone()));
        assert_eq!(app.input_target().as_deref(), Some(id.as_str()));
        assert!(pump(&mut app, |app| !screen(app, &id).trim().is_empty()));

        // Keyboard events typed at the focused tile reach the process.
        let ctx = eframe::egui::Context::default();
        let input = eframe::egui::RawInput {
            events: vec![
                eframe::egui::Event::Text("echo through-the-app".into()),
                eframe::egui::Event::Key {
                    key: eframe::egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: eframe::egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        ctx.begin_pass(input);
        app.pump_terminal_input(&ctx);
        let _ = ctx.end_pass();
        assert!(pump(&mut app, |app| screen(app, &id).contains("through-the-app")));

        app.apply(Action::StopOrRestart(id));
    }

    #[test]
    fn the_workspace_layout_comes_back_from_the_store() {
        let dir = std::env::temp_dir().join(format!(
            "ucal-app-layout-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        {
            let mut app = live_app_at(&dir);
            // A fresh store defaults to the two-up vertical layout.
            assert_eq!(app.layout_mode, LayoutMode::SplitV);
            app.apply(Action::SetLayout(LayoutMode::Grid6));
            app.tick();
        }
        let restored = live_app_at(&dir);
        assert_eq!(restored.layout_mode, LayoutMode::Grid6);
    }

    #[test]
    fn the_collapsed_sidebar_comes_back_from_the_store() {
        let dir = std::env::temp_dir().join(format!(
            "ucal-app-sidebar-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        {
            let mut app = live_app_at(&dir);
            assert!(!app.sidebar_collapsed);
            app.apply(Action::ToggleSidebar);
            assert!(app.sidebar_collapsed);
            app.tick();
        }
        let restored = live_app_at(&dir);
        assert!(restored.sidebar_collapsed);
    }

    #[test]
    fn stopping_a_live_session_asks_before_killing_it() {
        let mut app = live_app();
        let project = app.projects()[0].id.clone();
        app.modal = Some(Modal::Launch {
            agent: "sh".into(),
            project,
            profile: "default".into(),
            label: "confirm stop".into(),
        });
        app.apply(Action::ConfirmModal);
        let id = app.selected_session.clone();
        assert!(app.session(&id).unwrap().status.is_active());

        app.apply(Action::StopOrRestart(id.clone()));
        assert!(matches!(app.modal, Some(Modal::ConfirmStop { .. })));
        assert!(
            app.session(&id).unwrap().status.is_active(),
            "nothing is killed before the dialog is confirmed"
        );
        app.apply(Action::ConfirmModal);
        assert_eq!(app.session(&id).unwrap().status, SessionStatus::Exited);
    }

    #[test]
    fn g_chords_map_to_the_v2_views() {
        use eframe::egui::Key;
        assert_eq!(super::chord_target(Key::S), Some(Page::Live));
        assert_eq!(super::chord_target(Key::C), Some(Page::Compare));
        assert_eq!(super::chord_target(Key::A), Some(Page::Agents));
        assert_eq!(super::chord_target(Key::H), Some(Page::Activity));
        assert_eq!(super::chord_target(Key::X), None);
    }

    #[test]
    fn fullscreen_engages_for_the_focus_layout() {
        let mut app = AppState::default();
        let project = app.projects()[0].id.clone();
        app.apply(Action::GoLive(project));
        // Focus layout: no tile is maximized.
        app.apply(Action::SetLayout(LayoutMode::Focus));
        assert!(app.maximized_session.is_none());
        // The single-pane view resolves to the focused tile, else the first
        // visible session - that is the session fullscreen fills with.
        let target = app.single_pane_session().expect("focus shows one session");
        app.apply(Action::ToggleLiveFullscreen);
        assert!(app.live_fullscreen);
        assert_eq!(app.single_pane_session().as_deref(), Some(target.as_str()));
        // Leaving fullscreen clears the flag, not the layout.
        app.apply(Action::ToggleLiveFullscreen);
        assert!(!app.live_fullscreen);
        assert_eq!(app.layout_mode, LayoutMode::Focus);
    }

    #[test]
    fn compare_selection_flips() {
        let mut app = AppState::default();
        let id = app.sessions()[0].id.clone();
        assert!(
            app.compare_sel.is_empty(),
            "compare starts on its first open"
        );
        app.apply(Action::Go(Page::Compare));
        assert_eq!(
            app.compare_sel.len(),
            3,
            "the first three sessions preselect"
        );
        app.apply(Action::CompareToggle(id.clone()));
        assert!(!app.compare_sel.contains(&id));
        app.apply(Action::CompareToggle(id.clone()));
        assert!(app.compare_sel.contains(&id));
    }

    #[test]
    fn focus_steps_cycle_the_visible_panes() {
        let mut app = AppState::default();
        let project = app.projects()[0].id.clone();
        app.apply(Action::GoLive(project));
        let visible: Vec<String> = app
            .live_sessions()
            .iter()
            .map(|session| session.id.clone())
            .collect();
        assert!(
            visible.len() >= 2,
            "the mock workspace seeds several sessions"
        );
        let first = visible[0].clone();
        app.focused_tile = Some(first.clone());
        app.apply(Action::FocusPaneStep(1));
        assert_eq!(app.focused_tile.as_deref(), Some(visible[1].as_str()));
        app.apply(Action::FocusPaneStep(-1));
        assert_eq!(app.focused_tile.as_deref(), Some(first.as_str()));
    }

    #[test]
    fn live_engine_reports_what_it_cannot_do_yet() {
        let mut app = live_app();
        app.apply(Action::ToggleSetting("telemetry".into()));
        let message = app
            .toast
            .as_ref()
            .map(|toast| toast.message.clone())
            .unwrap_or_default();
        assert!(message.contains("Telemetry is not available"), "{message}");
    }
}

/// Schema v2 `g`-chords: the second key of the chord picks the view.
pub fn chord_target(key: eframe::egui::Key) -> Option<Page> {
    match key {
        eframe::egui::Key::S => Some(Page::Live),
        eframe::egui::Key::C => Some(Page::Compare),
        eframe::egui::Key::A => Some(Page::Agents),
        eframe::egui::Key::H => Some(Page::Activity),
        _ => None,
    }
}

/// `days` days before today as `YYYY-MM-DD` (UTC), for usage windows.
fn today_minus(days: u32) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_secs() as i64)
        .unwrap_or_default();
    let shifted = now - (i64::from(days) * 24 * 60 * 60);
    let days_part = shifted / 86_400;
    // Civil-from-days (Howard Hinnant's algorithm), UTC.
    let z = days_part + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 1_461_600) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}
