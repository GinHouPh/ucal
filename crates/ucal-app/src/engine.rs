//! The DataAccess seam: view models, commands and the `Engine` trait.
//!
//! The UI only ever reads a [`Snapshot`] and sends [`Command`]s. `MockEngine`
//! answers from the prototype data today; `LiveEngine` will answer from
//! `ucal-core` (PTY, SQLite, registry, keychain) without touching the views.

use crate::theme;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentStyle {
    Claude,
    Codex,
    Gemini,
    Aider,
    Opencode,
}

impl AgentStyle {
    pub fn chip(self) -> (eframe::egui::Color32, eframe::egui::Color32) {
        match self {
            Self::Claude => theme::AGENT_CLAUDE(),
            Self::Codex => theme::AGENT_CODEX(),
            Self::Gemini => theme::AGENT_GEMINI(),
            Self::Aider => theme::AGENT_AIDER(),
            Self::Opencode => theme::AGENT_OPENCODE(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    pub branch: String,
    pub pinned: bool,
    /// The folder on disk is gone (moved or deleted); launch refuses and the
    /// edit dialog relocates (checklist F6-2).
    pub folder_missing: bool,
}

#[derive(Clone, Debug)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub icon: String,
    pub style: AgentStyle,
    pub command: String,
    pub version: String,
    pub installed: bool,
    pub enabled: bool,
    pub description: String,
}

/// `Done`, `Error` and `Interrupted` are reachable through the session filters
/// and labels; no prototype session starts in those states. `Interrupted` is
/// what a stored session becomes when the app stopped without a clean exit.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionStatus {
    Running,
    /// The process is alive but has produced no output for a while (the
    /// core's five-second threshold). Never inferred from waiting patterns.
    Idle,
    Waiting,
    Done,
    Error,
    Exited,
    Interrupted,
}

impl SessionStatus {
    pub fn key(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Idle => "idle",
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::Error => "error",
            Self::Exited => "exited",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn label(self) -> &'static str {
        // Schema v2 status labels (lowercase, fixed strings).
        match self {
            Self::Running => "running",
            Self::Idle => "idle",
            Self::Waiting => "needs you",
            Self::Done => "done",
            Self::Error => "error",
            Self::Exited => "exited",
            Self::Interrupted => "stopped",
        }
    }

    pub fn is_active(self) -> bool {
        // Idle is a live process too: stopping it asks first.
        matches!(self, Self::Running | Self::Idle | Self::Waiting)
    }
}

#[derive(Clone, Debug)]
pub struct Session {
    pub id: String,
    /// The profile launched read-only: adapter read-only args were appended
    /// and the tile shows the badge.
    pub read_only: bool,
    /// Whether the session's stored terminal history matches the current
    /// sessions-page search (set by the engine, not by the UI).
    pub transcript_hit: bool,
    /// The process exit code, recorded when a session exits and persisted
    /// with its stored row. Rows from before the column existed carry None.
    pub exit_code: Option<i32>,
    pub agent: String,
    pub project: String,
    pub title: String,
    pub desc: String,
    pub status: SessionStatus,
    pub branch: String,
    pub elapsed: String,
    /// Percentage reported by the agent; the mock data carries invented values.
    pub progress: u8,
    pub started: String,
    pub detail: String,
    /// Path of the UCAL-managed worktree, when the session runs in one.
    pub worktree: Option<String>,
    /// The profile the session was launched with, by name (checklist F9-2).
    pub profile: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityKind {
    Complete,
    Waiting,
    Launch,
    Restore,
}

impl ActivityKind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Waiting => "waiting",
            Self::Launch => "launch",
            Self::Restore => "restore",
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Self::Complete => "✓",
            Self::Waiting => "!",
            Self::Launch => "↗",
            Self::Restore => "↻",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Activity {
    pub id: u64,
    pub kind: ActivityKind,
    pub agent: String,
    pub project: String,
    pub text: String,
    pub time: String,
}

#[derive(Clone, Debug)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub desc: String,
    /// The agent id this profile launches, as stored in the registry.
    pub agent: String,
    /// Workspace path the profile always opens in, when it has an override.
    pub project_override: Option<String>,
    pub shell: String,
    pub worktree: bool,
    pub readonly: bool,
    /// The profile points at an agent that is not in the registry any more.
    pub agent_missing: bool,
    /// Environment the profile injects from the OS keychain.
    pub variables: Vec<ProfileVariable>,
}

/// One environment variable a profile declares, and whether the OS keychain
/// currently holds its value. The value itself never crosses the seam.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileVariable {
    /// Name the launched agent sees.
    pub name: String,
    /// Keychain entry id; opaque to the UI.
    pub secret: String,
    pub has_value: bool,
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub restore: bool,
    /// New sessions keep 5000 lines of scrollback instead of 1000.
    pub extended_scrollback: bool,
    /// A short system sound when an agent needs input or exits.
    pub sound_cues: bool,
    pub notifications: bool,
    /// OS-level toasts, not the in-app notice.
    pub desktop_notifications: bool,
    pub confirm_close: bool,
    pub worktree_warn: bool,
    pub telemetry: bool,
    pub theme: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            restore: true,
            extended_scrollback: false,
            sound_cues: false,
            notifications: true,
            desktop_notifications: false,
            confirm_close: true,
            worktree_warn: true,
            telemetry: false,
            theme: true,
        }
    }
}

impl Settings {
    pub fn get(&self, key: &str) -> bool {
        match key {
            "restore" => self.restore,
            "notifications" => self.notifications,
            // The prototype key, kept so older values still read.
            "desktopNotifications" | "sounds" => self.desktop_notifications,
            "confirmClose" => self.confirm_close,
            "worktreeWarn" => self.worktree_warn,
            "telemetry" => self.telemetry,
            "theme" => self.theme,
            _ => false,
        }
    }

    pub fn set(&mut self, key: &str, value: bool) {
        match key {
            "restore" => self.restore = value,
            "extendedScrollback" => self.extended_scrollback = value,
            "soundCues" => self.sound_cues = value,
            "notifications" => self.notifications = value,
            "desktopNotifications" | "sounds" => self.desktop_notifications = value,
            "confirmClose" => self.confirm_close = value,
            "worktreeWarn" => self.worktree_warn = value,
            "telemetry" => self.telemetry = value,
            "theme" => self.theme = value,
            _ => {}
        }
    }

    pub fn reset_defaults(&mut self) {
        *self = Self::default();
    }
}

/// Mouse reporting mode the running program asked for (DECSET 1000/1002/1003).
/// Only the live engine produces non-default values; the mock never asks for
/// mouse reports, so the other variants exist for that engine and the tests.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseMode {
    #[default]
    None,
    Press,
    PressRelease,
    ButtonMotion,
    AnyMotion,
}

/// Mouse report encoding the running program asked for (1005/1006).
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseEncoding {
    #[default]
    Default,
    Utf8,
    Sgr,
}

/// Terminal modes the input layer needs: they decide how a keystroke or a
/// click is encoded before it reaches the process.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerminalModes {
    pub application_cursor: bool,
    pub bracketed_paste: bool,
    /// The agent switched to the alternate screen buffer (NFR-9).
    pub alternate_screen: bool,
    pub mouse: MouseMode,
    pub mouse_encoding: MouseEncoding,
}

/// One rendered terminal cell. Mirrors `ucal_core::TerminalCell` without
/// leaking core types across the seam.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalCell {
    pub text: String,
    pub foreground: Option<[u8; 3]>,
    pub background: Option<[u8; 3]>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

/// The visible screen of one session's terminal, row-major.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalGrid {
    pub rows: u16,
    pub cols: u16,
    pub cursor: Option<(u16, u16)>,
    pub modes: TerminalModes,
    /// Lines above the live screen this grid shows; 0 is the live view.
    pub scroll: usize,
    /// Oldest row reachable by scrolling.
    pub scroll_max: usize,
    cells: Vec<TerminalCell>,
}

impl TerminalGrid {
    pub fn new(rows: u16, cols: u16) -> Self {
        Self {
            rows,
            cols,
            cursor: None,
            modes: TerminalModes::default(),
            scroll: 0,
            scroll_max: 0,
            cells: vec![TerminalCell::default(); usize::from(rows) * usize::from(cols)],
        }
    }

    pub fn cell(&self, row: u16, col: u16) -> Option<&TerminalCell> {
        if row >= self.rows || col >= self.cols {
            return None;
        }
        self.cells
            .get(usize::from(row) * usize::from(self.cols) + usize::from(col))
    }

    pub fn cell_mut(&mut self, row: u16, col: u16) -> Option<&mut TerminalCell> {
        if row >= self.rows || col >= self.cols {
            return None;
        }
        self.cells
            .get_mut(usize::from(row) * usize::from(self.cols) + usize::from(col))
    }

    /// Plain text of one row, trailing blanks trimmed. The renderer paints
    /// cells directly; this is what transcript tests and the copy/selection
    /// layer (M2 slice 2) read.
    #[allow(dead_code)]
    pub fn row_text(&self, row: u16) -> String {
        if row >= self.rows {
            return String::new();
        }
        let start = usize::from(row) * usize::from(self.cols);
        let end = start + usize::from(self.cols);
        let text: String = self.cells[start..end]
            .iter()
            .map(|cell| {
                if cell.text.is_empty() {
                    " "
                } else {
                    cell.text.as_str()
                }
            })
            .collect();
        text.trim_end().to_string()
    }

    pub fn set_cursor(&mut self, row: u16, col: u16) {
        self.cursor = Some((
            row.min(self.rows.saturating_sub(1)),
            col.min(self.cols.saturating_sub(1)),
        ));
    }

    /// Writes one styled segment, wrapping at `cols` like a real terminal.
    /// One character per cell; wide/combining glyphs arrive with the real
    /// terminal renderer in M2 slice 3.
    pub fn write_segment(
        &mut self,
        mut row: u16,
        mut col: u16,
        text: &str,
        style: &TerminalCell,
    ) -> (u16, u16) {
        for character in text.chars() {
            if col >= self.cols {
                col = 0;
                row += 1;
            }
            if row >= self.rows {
                break;
            }
            if let Some(cell) = self.cell_mut(row, col) {
                cell.text = character.to_string();
                cell.foreground = style.foreground;
                cell.background = style.background;
                cell.bold = style.bold;
                cell.italic = style.italic;
                cell.underline = style.underline;
            }
            col += 1;
        }
        (row, col)
    }
}

/// Filter for the activity feed. The live engine narrows in SQL; the prototype
/// engine filters its in-memory list with the same predicates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActivityFilter {
    pub kind: String,
    pub project: String,
    pub search: String,
}

/// Workspace state the engine can restore on startup. Selections come from the
/// snapshot itself; this carries what only the engine knows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Restore {
    /// Layout the workspace was left in (`LayoutMode::key()` spelling).
    pub layout: Option<String>,
}

/// UI state handed back to the engine so it can persist it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewState {
    pub layout: String,
    pub selected_session: String,
    pub maximized_session: Option<String>,
    /// Whether the sidebar was collapsed.
    pub sidebar_collapsed: bool,
}

/// One agent-day of token usage the agent itself exposed.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageRow {
    pub agent: String,
    pub day: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub cost: Option<f64>,
}

/// Immutable projection of engine state for one frame.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub projects: Vec<Project>,
    pub agents: Vec<Agent>,
    /// Token usage the agents themselves exposed, newest day first.
    pub usage: Vec<UsageRow>,
    /// Whether the sidebar starts collapsed.
    pub sidebar_collapsed: bool,
    pub sessions: Vec<Session>,
    pub activities: Vec<Activity>,
    pub profiles: Vec<Profile>,
    pub settings: Settings,
    /// Visible terminal screen per session id (live sessions only).
    pub terminals: HashMap<String, TerminalGrid>,
    /// Workspace state to restore on startup.
    pub restore: Restore,
    /// Engine-level problem worth showing (store, registry, engine startup).
    pub error: Option<String>,
}

impl Snapshot {
    pub fn project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|project| project.id == id)
    }

    pub fn agent(&self, id: &str) -> Option<&Agent> {
        self.agents.iter().find(|agent| agent.id == id)
    }

    pub fn session(&self, id: &str) -> Option<&Session> {
        self.sessions.iter().find(|session| session.id == id)
    }

    pub fn agent_name(&self, id: &str) -> String {
        self.agent(id)
            .map(|agent| agent.name.clone())
            .unwrap_or_default()
    }

    pub fn project_name(&self, id: &str) -> String {
        self.project(id)
            .map(|project| project.name.clone())
            .unwrap_or_default()
    }

    pub fn launchable_agents(&self) -> Vec<&Agent> {
        self.agents
            .iter()
            .filter(|agent| agent.installed && agent.enabled)
            .collect()
    }

    pub fn active_count(&self) -> usize {
        self.sessions
            .iter()
            .filter(|session| session.status.is_active())
            .count()
    }

    pub fn running_count(&self) -> usize {
        self.sessions
            .iter()
            .filter(|session| session.status == SessionStatus::Running)
            .count()
    }

    pub fn waiting_count(&self) -> usize {
        self.sessions
            .iter()
            .filter(|session| session.status == SessionStatus::Waiting)
            .count()
    }

    pub fn missing_agent_count(&self) -> usize {
        self.agents.iter().filter(|agent| !agent.installed).count()
    }

    pub fn available_agent_count(&self) -> usize {
        self.agents
            .iter()
            .filter(|agent| agent.installed && agent.enabled)
            .count()
    }

    pub fn project_session_count(&self, project_id: &str) -> usize {
        self.sessions
            .iter()
            .filter(|session| session.project == project_id)
            .count()
    }

    /// Sessions of one project, newest first, capped at four like `renderOverview`.
    pub fn project_sessions(&self, project_id: &str) -> Vec<&Session> {
        self.sessions
            .iter()
            .filter(|session| session.project == project_id)
            .take(4)
            .collect()
    }

    pub fn terminal(&self, id: &str) -> Option<&TerminalGrid> {
        self.terminals.get(id)
    }

    pub fn focused(&self, id: &str) -> Option<&Session> {
        self.session(id).or_else(|| self.sessions.first())
    }

    pub fn filter_sessions(
        &self,
        status_filter: &str,
        project_filter: &str,
        query: &str,
    ) -> Vec<&Session> {
        let query = query.trim().to_lowercase();
        self.sessions
            .iter()
            .filter(|session| status_filter == "all" || session.status.key() == status_filter)
            .filter(|session| project_filter == "all" || session.project == project_filter)
            .filter(|session| {
                query.is_empty()
                    || session.transcript_hit
                    || format!(
                        "{} {} {}",
                        session.title,
                        self.agent_name(&session.agent),
                        self.project_name(&session.project)
                    )
                    .to_lowercase()
                    .contains(&query)
            })
            .collect()
    }

    pub fn filter_activities(&self, kind: &str, project: &str, query: &str) -> Vec<&Activity> {
        let query = query.trim().to_lowercase();
        self.activities
            .iter()
            .filter(|activity| kind == "all" || activity.kind.key() == kind)
            .filter(|activity| project == "all" || activity.project == project)
            .filter(|activity| {
                let haystack = format!("{} {} {}", activity.agent, activity.text, activity.project)
                    .to_lowercase();
                haystack.contains(&query)
            })
            .collect()
    }

    /// Live-workspace sessions for a project, honouring a maximised session.
    pub fn live_sessions(&self, project_id: &str, maximized: Option<&str>) -> Vec<&Session> {
        self.sessions
            .iter()
            .filter(|session| session.project == project_id)
            .filter(|session| maximized.is_none_or(|id| session.id == id))
            .collect()
    }
}

/// User intent. One variant per control that changes domain state.
#[derive(Clone, Debug)]
pub enum Command {
    /// Write a session's terminal history to a text file.
    ExportTranscript {
        id: String,
    },
    /// Write the shareable team config (agents and profiles, no secret values).
    ExportTeamConfig,
    /// Merge a team config file from the given path.
    ImportTeamConfig {
        path: String,
    },
    Launch {
        agent: String,
        project: String,
        profile: String,
        label: String,
    },
    /// The same launch after the user confirmed a shared folder (F10-3).
    LaunchAnyway {
        agent: String,
        project: String,
        profile: String,
        label: String,
    },
    /// Re-read agents.toml from disk (checklist F1-5). Hot reload is not
    /// planned; this is the documented manual step.
    ReloadRegistry,
    /// A manual status override the user set in the details modal (checklist
    /// F4-4). It wins over detection until cleared with `None`.
    SetStatusOverride {
        id: String,
        status: Option<SessionStatus>,
    },
    /// Read and parse a team config without applying it; the reply carries
    /// the agents and commands it would add, for the trust dialog (SEC-6).
    PreviewImport {
        path: String,
    },
    QuickLaunch {
        agent: String,
        project: String,
    },
    StopSession {
        id: String,
    },
    RestartSession {
        id: String,
    },
    /// Bytes for one session's stdin, already encoded by the input layer.
    WriteInput {
        session: String,
        bytes: Vec<u8>,
    },
    Broadcast {
        text: String,
        /// Sessions that should receive the prompt; empty means "every active one".
        targets: Vec<String>,
    },
    /// Removes a session row (stopping a live process first).
    DeleteSession {
        id: String,
    },
    /// Deletes only the managed worktree, never the shared checkout.
    CleanupWorktree {
        id: String,
    },
    /// Removes every managed worktree of sessions that have already exited.
    CleanupWorktrees,
    AddProject {
        name: String,
        path: String,
        branch: String,
    },
    UpdateProject {
        id: String,
        name: String,
        path: String,
        branch: String,
    },
    PinProject {
        id: String,
        pinned: bool,
    },
    /// Removes a project from the workspace. Sessions launched from it keep
    /// their rows and history; a project can be added again at any time.
    RemoveProject {
        id: String,
    },
    /// Swaps two sessions' panes in the live canvas grid (drag to split).
    /// The order is a canvas arrangement, not persisted state.
    ReorderSessions {
        first: String,
        second: String,
    },
    AddAgent {
        name: String,
        command: String,
        vendor: String,
        description: String,
    },
    UpdateAgent {
        id: String,
        name: String,
        command: String,
    },
    SetAgentEnabled {
        id: String,
        enabled: bool,
    },
    /// Moves an agent to a new id. Profiles that referenced the old id follow,
    /// so a rename cannot strand them.
    RenameAgent {
        id: String,
        new_id: String,
    },
    CheckAgent {
        id: String,
    },
    AddProfile {
        name: String,
        description: String,
        agent: String,
        /// Workspace path the profile always opens in; `None` decides at launch.
        project: Option<String>,
        worktree: bool,
        readonly: bool,
    },
    UpdateProfile {
        id: String,
        name: String,
        description: String,
        agent: String,
        /// Workspace path the profile always opens in; `None` decides at launch.
        project: Option<String>,
        worktree: bool,
        readonly: bool,
    },
    UseProfile {
        id: String,
    },
    /// Declares a new environment variable on a profile. The value is a separate
    /// step: a declaration without a stored value refuses to launch.
    AddProfileVariable {
        profile: String,
        name: String,
    },
    /// Drops the declaration and deletes the value from the OS keychain.
    RemoveProfileVariable {
        profile: String,
        secret: String,
    },
    /// Writes one value to the OS keychain. It never reaches the database.
    SetProfileSecret {
        profile: String,
        secret: String,
        value: String,
    },
    SetSetting {
        key: String,
        value: bool,
    },
    ResetSettings,
    ClearActivity,
    ExportActivity,
}

/// Feedback the engine sends back to the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineEvent {
    Toast(String),
    Error(String),
    /// A transcript was written; the value is the file path.
    TranscriptSaved(String),
    /// A new mock/session record; the UI may select it.
    SessionCreated(String),
    /// A new project record; the UI may select it.
    ProjectCreated(String),
    /// A project was removed; the UI drops it from its selections.
    ProjectRemoved(String),
    /// The launch was held back: another session already runs in the same
    /// folder without a worktree (checklist F10-3). Confirming sends
    /// Command::LaunchAnyway with the same parameters.
    ConfirmSharedFolder {
        directory: String,
    },
    /// A team config was parsed but not applied; the UI shows what it would
    /// add and asks for explicit trust (checklist SEC-6).
    ImportPreview {
        path: String,
        agents: Vec<(String, String)>,
        profiles: Vec<String>,
    },
}

pub trait Engine {
    fn snapshot(&self) -> Snapshot;
    /// Hands the engine the sessions-page search so stored transcripts can
    /// participate in the match. The default ignores it.
    fn set_session_search(&mut self, _query: &str) {}
    fn dispatch(&mut self, command: Command) -> Vec<EngineEvent>;

    /// Advances the engine by one frame and returns anything the user should be
    /// told (a session now waits for input, a process exited). The projection is
    /// re-read after every frame regardless, so this only carries notices.
    fn tick(&mut self) -> Vec<EngineEvent> {
        Vec::new()
    }

    /// Persists view state the user changed (layout, selection). Called only
    /// when it actually changed, so this is not a per-frame write.
    fn save_view(&mut self, _view: &ViewState) {}

    /// Re-reads the activity feed for a filter. Called only when the filter
    /// changed; the projection carries the result.
    fn set_activity_filter(&mut self, _filter: &ActivityFilter) {}

    /// Moves the visible window into the session's history. `delta` is in lines:
    /// positive scrolls towards older output. Returns `true` when the view moved,
    /// so the caller can re-read the projection. Engines without history (the
    /// prototype) return `false` instead of pretending.
    fn scroll_terminal(&mut self, _session: &str, _delta: i32) -> bool {
        false
    }

    /// Tells the engine how many cells the surface can show. Returns `true`
    /// when the visible grid changed and the snapshot must be re-read.
    ///
    /// The live engine maps this to `SessionManager::resize` (PTY resize);
    /// the mock engine re-lays-out its demo transcript.
    fn resize_terminal(&mut self, _session: &str, _rows: u16, _cols: u16) -> bool {
        false
    }
}

/// `work/<slug>` branch suffix used when a session is created by label.
pub fn slugify(text: &str) -> String {
    let mut slug = String::new();
    let mut dash = false;
    for character in text.to_lowercase().chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character);
            dash = false;
        } else if !dash && !slug.is_empty() {
            slug.push('-');
            dash = true;
        }
    }
    slug.truncate(22);
    slug.trim_end_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugify_matches_the_prototype_branch_shape() {
        assert_eq!(
            slugify("Refactor authentication module"),
            "refactor-authenticatio"
        );
        assert_eq!(slugify("  Fix: parser   v2!  "), "fix-parser-v2");
        assert_eq!(slugify(""), "");
    }

    #[test]
    fn terminal_grid_writes_wraps_and_clamps() {
        let mut grid = TerminalGrid::new(2, 4);
        let style = TerminalCell::default();
        let (row, col) = grid.write_segment(0, 0, "abcdef", &style);
        assert_eq!((row, col), (1, 2));
        assert_eq!(grid.row_text(0), "abcd");
        assert_eq!(grid.row_text(1), "ef");
        // Writes past the last row are dropped rather than panicking.
        let (row, _) = grid.write_segment(1, 0, "0123456789", &style);
        assert_eq!(row, 2);
        assert_eq!(grid.row_text(1), "0123");
        assert!(grid.cell(9, 9).is_none());
        grid.set_cursor(99, 99);
        assert_eq!(grid.cursor, Some((1, 3)));
    }

    #[test]
    fn snapshot_counts_and_filters_are_pure() {
        let snapshot = Snapshot {
            sessions: vec![Session {
                transcript_hit: false,
                exit_code: None,
                read_only: false,
                id: "s1".into(),
                agent: "a".into(),
                project: "p".into(),
                title: "Implement thing".into(),
                desc: String::new(),
                status: SessionStatus::Waiting,
                branch: "work/x".into(),
                elapsed: "01m 00s".into(),
                progress: 10,
                started: "Today".into(),
                detail: String::new(),
                worktree: None,
                profile: None,
            }],
            ..Snapshot::default()
        };
        assert_eq!(snapshot.active_count(), 1);
        assert_eq!(snapshot.waiting_count(), 1);
        assert_eq!(snapshot.filter_sessions("waiting", "all", "thing").len(), 1);
        assert_eq!(snapshot.filter_sessions("running", "all", "").len(), 0);
    }
}
