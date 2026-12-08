//! UI actions → engine commands. Every mutation is dispatched through the
//! `Engine` seam; navigation, modals and selection stay in the UI.

use crate::app::{AppState, LayoutMode, Modal, Page};
use crate::engine::{Command, EngineEvent};
use crate::engine::{Session, SessionStatus};

#[derive(Clone, Debug)]
pub enum Action {
    Go(Page),
    OpenModal(Modal),
    CloseModal,
    ConfirmModal,
    FocusSession(String),
    GoLive(String),
    QuickLaunch,
    Broadcast,
    LaunchAgent,
    Maximize(String),
    RestoreGrid,
    BackOverview,
    ToggleLiveFullscreen,
    DragStart(String),
    DragDrop(String),
    StopOrRestart(String),
    RemoveProject(String),
    SessionDetails(String),
    DeleteSession(String),
    /// Export a session's terminal history to a text file.
    ExportTranscript(String),
    /// Write the shareable team config next to the registry.
    ExportTeamConfig,
    /// Open the import dialog for a team config file.
    ImportTeamConfig,
    /// Re-read agents.toml from disk (checklist F1-5).
    ReloadRegistry,
    /// Set or clear a session's manual status override (checklist F4-4).
    /// `None` clears it so detection wins again.
    SetStatusOverride {
        id: String,
        status: Option<SessionStatus>,
    },
    CleanupWorktree(String),
    CleanupWorktrees,
    ClearActivityFilters,
    ToggleBroadcastTarget(String),
    AgentEdit(String),
    AgentToggle(String),
    AgentCheck(String),
    ProjectOpen(String),
    ProjectEdit(String),
    ProjectPin(String),
    ProfileEdit(String),
    ProfileUse(String),
    /// Declare a new keychain-backed environment variable on a profile.
    AddProfileVariable {
        profile: String,
        name: String,
    },
    RemoveProfileVariable {
        profile: String,
        secret: String,
    },
    /// Write one value to the OS keychain; the profile id and secret stay opaque.
    SetProfileSecret {
        profile: String,
        secret: String,
        value: String,
    },
    ClearFilters,
    ToggleSetting(String),
    ResetSettings,
    ExportActivity,
    ClearActivity,
    ToggleSidebar,
    Notifications,
    Help,
    /// Open the Ctrl+K command palette.
    Palette,
    SetStatusFilter(String),
    SetProjectFilter(String),
    SetLiveProject(String),
    SetLayout(LayoutMode),
    /// Add or remove a session from the Compare view selection.
    CompareToggle(String),
    /// Step the focused pane through the visible grid (`[` / `]`).
    /// Positive steps forward, negative backward.
    FocusPaneStep(i32),
    SetActivityType(String),
    SetActivityProject(String),
}

impl AppState {
    pub fn apply(&mut self, action: Action) {
        let before = self.modal.as_ref().map(std::mem::discriminant);
        match action {
            Action::Go(page) => {
                self.page = page;
                // The Compare view preselects the first three sessions on its
                // first open, like the prototype's comparison set.
                if page == Page::Compare && self.compare_sel.is_empty() {
                    self.compare_sel = self
                        .snapshot
                        .sessions
                        .iter()
                        .take(3)
                        .map(|session| session.id.clone())
                        .collect();
                }
            }
            Action::OpenModal(modal) => self.modal = Some(modal),
            Action::CloseModal => self.modal = None,
            Action::ConfirmModal => self.confirm_modal(),
            Action::FocusSession(id) => {
                // Selecting a session is not navigation: it used to teleport
                // the user to the Overview, which read as a misclick. The
                // selection is visible on the Overview focus panel whenever
                // they go there; here it is confirmed by a toast.
                self.selected_session = id.clone();
                self.live_fullscreen = false;
                if let Some(session) = self.session(&id) {
                    self.notify(format!("Focused {}", session.title));
                }
            }
            Action::CompareToggle(id) => {
                if let Some(index) = self.compare_sel.iter().position(|sel| *sel == id) {
                    self.compare_sel.remove(index);
                } else {
                    self.compare_sel.push(id.clone());
                }
            }
            Action::FocusPaneStep(step) => {
                let visible = self.live_sessions();
                if visible.is_empty() {
                    return;
                }
                let current = visible
                    .iter()
                    .position(|session| Some(session.id.as_str()) == self.focused_tile.as_deref())
                    .unwrap_or(0);
                let count = visible.len();
                let next = (current as i32 + step).rem_euclid(count as i32) as usize;
                let id = visible[next].id.clone();
                self.focused_tile = Some(id.clone());
                self.selected_session = id;
            }
            Action::GoLive(id) => {
                if !id.is_empty() {
                    self.live_project = id.clone();
                    self.selected_project = id;
                }
                self.maximized_session = None;
                self.live_fullscreen = false;
                // Landing on the canvas focuses the selected tile so typing works
                // immediately, exactly like clicking it.
                if let Some(session) = self.snapshot.focused(&self.selected_session) {
                    if session.status.is_active() {
                        self.focused_tile = Some(session.id.clone());
                    }
                }
                self.page = Page::Live;
            }
            Action::QuickLaunch => {
                let agent = self.quick_agent.clone();
                let project = self.quick_project.clone();
                self.dispatch(Command::QuickLaunch { agent, project });
            }
            Action::Broadcast => {
                let text = self.broadcast_text.trim().to_owned();
                if text.is_empty() {
                    self.dispatch(Command::Broadcast {
                        text,
                        targets: Vec::new(),
                    });
                    return;
                }
                // F9-3: a session waiting for input may be mid-question;
                // naming the affected sessions before the send asks first.
                let chosen: Vec<&Session> = if self.broadcast_targets.is_empty() {
                    self.sessions()
                        .iter()
                        .filter(|session| session.status.is_active())
                        .collect()
                } else {
                    self.sessions()
                        .iter()
                        .filter(|session| {
                            self.broadcast_targets.contains(&session.id)
                                && session.status.is_active()
                        })
                        .collect()
                };
                let waiting: Vec<String> = chosen
                    .iter()
                    .filter(|session| session.status == SessionStatus::Waiting)
                    .map(|session| session.title.clone())
                    .collect();
                if waiting.is_empty() {
                    let targets = self.broadcast_targets.clone();
                    self.dispatch(Command::Broadcast { text, targets });
                } else {
                    self.modal = Some(Modal::ConfirmBroadcast { waiting });
                }
            }
            Action::ReloadRegistry => {
                self.dispatch(Command::ReloadRegistry);
            }
            Action::SetStatusOverride { id, status } => {
                self.dispatch(Command::SetStatusOverride { id, status });
            }
            Action::LaunchAgent => self.modal = Some(self.launch_modal()),
            Action::Maximize(id) => {
                self.selected_session = id.clone();
                self.focused_tile = Some(id.clone());
                self.maximized_session = Some(id);
            }
            Action::RestoreGrid => {
                self.maximized_session = None;
                self.live_fullscreen = false;
                self.dragging_session = None;
            }
            Action::DragStart(id) => {
                self.dragging_session = Some(id);
            }
            Action::DragDrop(id) => {
                if let Some(source) = self.dragging_session.take() {
                    if source != id {
                        self.dispatch(Command::ReorderSessions {
                            first: source,
                            second: id,
                        });
                    }
                }
            }
            Action::ToggleLiveFullscreen => {
                self.live_fullscreen = !self.live_fullscreen;
                if self.live_fullscreen {
                    // Fullscreen shows one session: keep the focused one, or
                    // take the first live session of the canvas.
                    if self.maximized_session.is_none() {
                        self.maximized_session = self
                            .snapshot
                            .sessions
                            .iter()
                            .find(|session| {
                                session.project == self.live_project && session.status.is_active()
                            })
                            .or_else(|| {
                                self.snapshot
                                    .sessions
                                    .iter()
                                    .find(|session| session.project == self.live_project)
                            })
                            .map(|session| session.id.clone());
                    }
                    if self.maximized_session.is_none() {
                        // Nothing to show fullsize: stay in the grid.
                        self.live_fullscreen = false;
                    }
                } else {
                    self.maximized_session = None;
                }
            }
            Action::BackOverview => {
                self.maximized_session = None;
                self.live_fullscreen = false;
                self.page = Page::Overview;
            }
            Action::StopOrRestart(id) => {
                let active = self
                    .session(&id)
                    .is_some_and(|session| session.status.is_active());
                // Killing a live process asks first; the prototype engine only
                // flips mock state, so it stays instant.
                if active && self.engine_label == "live" {
                    self.modal = Some(Modal::ConfirmStop { session: id });
                } else {
                    let command = if active {
                        Command::StopSession { id }
                    } else {
                        Command::RestartSession { id }
                    };
                    self.dispatch(command);
                }
            }
            Action::DeleteSession(id) => {
                self.modal = Some(Modal::ConfirmDelete { session: id });
            }
            Action::RemoveProject(id) => {
                self.modal = Some(Modal::ConfirmRemoveProject { id });
            }
            Action::ExportTranscript(id) => {
                self.dispatch(Command::ExportTranscript { id });
            }
            Action::ExportTeamConfig => {
                self.dispatch(Command::ExportTeamConfig);
            }
            Action::ImportTeamConfig => {
                self.modal = Some(Modal::ImportTeamConfig {
                    path: String::new(),
                });
            }
            Action::CleanupWorktree(id) => {
                self.modal = Some(Modal::ConfirmCleanup { session: id });
            }
            Action::ToggleBroadcastTarget(id) => {
                // An empty list means "every running session"; the first toggle
                // materialises that list so the outcome is what the user sees.
                if self.broadcast_targets.is_empty() {
                    self.broadcast_targets = self
                        .snapshot
                        .sessions
                        .iter()
                        .filter(|session| session.status.is_active())
                        .map(|session| session.id.clone())
                        .collect();
                }
                if let Some(index) = self.broadcast_targets.iter().position(|entry| *entry == id) {
                    self.broadcast_targets.remove(index);
                } else {
                    self.broadcast_targets.push(id);
                }
            }
            Action::SessionDetails(id) => {
                self.modal = Some(Modal::SessionDetails { session: id });
            }
            Action::AgentEdit(id) => {
                if let Some(agent) = self.agent(&id).cloned() {
                    self.modal = Some(Modal::AgentEdit {
                        new_id: agent.id.clone(),
                        id,
                        name: agent.name,
                        command: agent.command,
                    });
                }
            }
            Action::AgentToggle(id) => {
                let enabled = self.agent(&id).is_some_and(|agent| !agent.enabled);
                self.dispatch(Command::SetAgentEnabled { id, enabled });
            }
            Action::AgentCheck(id) => {
                self.dispatch(Command::CheckAgent { id });
            }
            Action::ProjectOpen(id) => {
                self.selected_project = id;
                self.page = Page::Overview;
            }
            Action::ProjectEdit(id) => {
                if let Some(project) = self.project(&id).cloned() {
                    self.modal = Some(Modal::ProjectEdit {
                        id,
                        name: project.name,
                        path: project.path,
                        branch: project.branch,
                    });
                }
            }
            Action::ProjectPin(id) => {
                let pinned = self.project(&id).is_some_and(|project| !project.pinned);
                self.dispatch(Command::PinProject { id, pinned });
            }
            Action::ProfileEdit(id) => {
                if let Some(profile) = self.profiles().iter().find(|p| p.id == id).cloned() {
                    self.modal = Some(Modal::ProfileEdit {
                        id,
                        name: profile.name,
                        description: profile.desc,
                        agent: profile.agent.clone(),
                        project: profile.project_override.clone().unwrap_or_default(),
                        worktree: profile.worktree,
                        readonly: profile.readonly,
                        new_variable: String::new(),
                        values: std::collections::HashMap::new(),
                    });
                }
            }
            Action::ProfileUse(id) => {
                self.dispatch(Command::UseProfile { id });
            }
            Action::AddProfileVariable { profile, name } => {
                self.dispatch(Command::AddProfileVariable { profile, name });
            }
            Action::RemoveProfileVariable { profile, secret } => {
                self.dispatch(Command::RemoveProfileVariable { profile, secret });
            }
            Action::SetProfileSecret {
                profile,
                secret,
                value,
            } => {
                self.dispatch(Command::SetProfileSecret {
                    profile,
                    secret,
                    value,
                });
            }
            Action::ClearFilters => {
                self.status_filter = "all".into();
                self.project_filter = "all".into();
                self.query.clear();
            }
            Action::ToggleSetting(key) => {
                let value = !self.settings().get(&key);
                // Diagnostic for an unreproduced theme flip seen under UI
                // automation: every settings toggle announces itself on
                // stderr, so a captured run shows exactly when and what.
                eprintln!("[ucal] ToggleSetting {key} -> {value}");
                self.dispatch(Command::SetSetting { key, value });
            }
            Action::ResetSettings => {
                self.dispatch(Command::ResetSettings);
            }
            Action::ExportActivity => {
                self.dispatch(Command::ExportActivity);
            }
            Action::ClearActivity => {
                self.modal = Some(Modal::ConfirmClearActivity);
            }
            Action::ClearActivityFilters => {
                self.activity_search.clear();
                self.activity_type = "all".into();
                self.activity_project = "all".into();
            }
            Action::CleanupWorktrees => {
                let count = self
                    .sessions()
                    .iter()
                    .filter(|session| !session.status.is_active() && session.worktree.is_some())
                    .count();
                self.modal = Some(Modal::ConfirmCleanupAll { count });
            }
            Action::ToggleSidebar => self.sidebar_collapsed = !self.sidebar_collapsed,
            Action::Notifications => {
                self.page = Page::Activity;
                self.notify("Showing recent workspace events.");
            }
            Action::Help => self.modal = Some(Modal::Help),
            Action::Palette => {
                self.modal = Some(Modal::Palette {
                    query: String::new(),
                    selected: 0,
                })
            }
            Action::SetStatusFilter(value) => self.status_filter = value,
            Action::SetProjectFilter(value) => self.project_filter = value,
            Action::SetLiveProject(value) => {
                self.live_project = value.clone();
                self.selected_project = value;
                self.maximized_session = None;
            }
            Action::SetLayout(mode) => {
                self.layout_mode = mode;
                self.maximized_session = None;
            }
            Action::SetActivityType(value) => self.activity_type = value,
            Action::SetActivityProject(value) => self.activity_project = value,
        }
        let after = self.modal.as_ref().map(std::mem::discriminant);
        if before != after {
            self.modal_opened_this_frame = true;
        }
    }

    fn launch_modal(&self) -> Modal {
        Modal::Launch {
            agent: self
                .launchable_agents()
                .first()
                .map(|agent| agent.id.clone())
                .unwrap_or_default(),
            project: self
                .project(&self.live_project)
                .or_else(|| self.projects().first())
                .map(|project| project.id.clone())
                .unwrap_or_default(),
            profile: self
                .profiles()
                .first()
                .map(|profile| profile.id.clone())
                .unwrap_or_default(),
            label: String::new(),
        }
    }

    /// Applies the pending modal's command, then closes the dialog (the
    /// prototype closes on confirm even when validation fails).
    pub fn confirm_modal(&mut self) {
        let Some(modal) = self.modal.clone() else {
            return;
        };
        self.modal = None;
        match modal {
            Modal::Launch {
                agent,
                project,
                profile,
                label,
            } => {
                let events = self.dispatch(Command::Launch {
                    agent: agent.clone(),
                    project: project.clone(),
                    profile: profile.clone(),
                    label: label.clone(),
                });
                // F10-3: the engine held the launch back; keep the same
                // parameters in a confirm dialog instead of closing.
                if let Some(EngineEvent::ConfirmSharedFolder { directory }) = events
                    .iter()
                    .find(|event| matches!(event, EngineEvent::ConfirmSharedFolder { .. }))
                {
                    self.modal = Some(Modal::ConfirmSharedFolder {
                        agent,
                        project,
                        profile,
                        label,
                        directory: directory.clone(),
                    });
                    return;
                }
                if events
                    .iter()
                    .any(|event| matches!(event, EngineEvent::SessionCreated(_)))
                {
                    self.page = Page::Sessions;
                }
            }
            Modal::ConfirmSharedFolder {
                agent,
                project,
                profile,
                label,
                ..
            } => {
                let events = self.dispatch(Command::LaunchAnyway {
                    agent,
                    project,
                    profile,
                    label,
                });
                if events
                    .iter()
                    .any(|event| matches!(event, EngineEvent::SessionCreated(_)))
                {
                    self.page = Page::Sessions;
                }
            }
            Modal::AddProject { name, path, branch } => {
                self.dispatch(Command::AddProject { name, path, branch });
            }
            Modal::AddAgent {
                name,
                command,
                vendor,
                description,
            } => {
                self.dispatch(Command::AddAgent {
                    name,
                    command,
                    vendor,
                    description,
                });
            }
            Modal::AddProfile {
                name,
                description,
                agent,
                project,
                worktree,
                readonly,
            } => {
                self.dispatch(Command::AddProfile {
                    name,
                    description,
                    agent,
                    project: (!project.is_empty()).then_some(project),
                    worktree,
                    readonly,
                });
            }
            Modal::AgentEdit {
                id,
                new_id,
                name,
                command,
            } => {
                self.dispatch(Command::UpdateAgent {
                    id: id.clone(),
                    name,
                    command,
                });
                // The id field sits in the same dialog; a change moves the
                // agent and every profile that points at it.
                if new_id.trim() != id {
                    self.dispatch(Command::RenameAgent {
                        id,
                        new_id: new_id.trim().to_string(),
                    });
                }
            }
            Modal::ProjectEdit {
                id,
                name,
                path,
                branch,
            } => {
                self.dispatch(Command::UpdateProject {
                    id,
                    name,
                    path,
                    branch,
                });
            }
            Modal::ProfileEdit {
                id,
                name,
                description,
                agent,
                project,
                worktree,
                readonly,
                // Secrets are saved one at a time from their own row, so the
                // dialog's confirm button only writes the profile itself.
                ..
            } => {
                self.dispatch(Command::UpdateProfile {
                    id,
                    name,
                    description,
                    agent,
                    project: (!project.is_empty()).then_some(project),
                    worktree,
                    readonly,
                });
            }
            Modal::ImportTeamConfig { path } => {
                // Checklist SEC-6: the path alone never applies anything; the
                // parsed commands come back for the trust dialog.
                let events = self.dispatch(Command::PreviewImport {
                    path: path.trim().to_string(),
                });
                if let Some(EngineEvent::ImportPreview {
                    path,
                    agents,
                    profiles,
                }) = events
                    .iter()
                    .find(|event| matches!(event, EngineEvent::ImportPreview { .. }))
                {
                    self.modal = Some(Modal::ConfirmImport {
                        path: path.clone(),
                        agents: agents.clone(),
                        profiles: profiles.clone(),
                    });
                }
            }
            Modal::ConfirmImport { path, .. } => {
                self.dispatch(Command::ImportTeamConfig { path: path.clone() });
            }
            Modal::Palette { .. } => {} // the palette runs its own selection
            Modal::ConfirmStop { session } => {
                self.dispatch(Command::StopSession { id: session });
            }
            Modal::ConfirmBroadcast { .. } => {
                let text = self.broadcast_text.clone();
                let targets = self.broadcast_targets.clone();
                self.dispatch(Command::Broadcast { text, targets });
            }
            Modal::ConfirmDelete { session } => {
                self.dispatch(Command::DeleteSession { id: session });
            }
            Modal::ConfirmRemoveProject { id } => {
                self.dispatch(Command::RemoveProject { id: id.clone() });
            }
            Modal::ConfirmCleanup { session } => {
                self.dispatch(Command::CleanupWorktree { id: session });
            }
            Modal::ConfirmCleanupAll { .. } => {
                self.dispatch(Command::CleanupWorktrees);
            }
            Modal::ConfirmClearActivity => {
                self.dispatch(Command::ClearActivity);
            }
            Modal::SessionDetails { .. } | Modal::Help => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::SessionStatus;

    fn app() -> AppState {
        AppState::default()
    }

    #[test]
    fn a_project_is_removed_with_confirmation_and_refuses_active_sessions() {
        let mut app = app();
        // The prototype seeds running sessions in p1: removal refuses while
        // any of them is active, by name.
        app.apply(Action::RemoveProject("p1".into()));
        assert!(matches!(
            app.modal,
            Some(Modal::ConfirmRemoveProject { .. })
        ));
        app.apply(Action::ConfirmModal);
        assert!(
            app.snapshot.projects.iter().any(|p| p.id == "p1"),
            "the project survives while a session runs in it"
        );

        // Stop every active session of the project; then the removal goes
        // through and the selection that named it is cleaned up.
        while let Some(active) = app
            .snapshot
            .sessions
            .iter()
            .find(|session| session.project == "p1" && session.status.is_active())
            .map(|session| session.id.clone())
        {
            // The prototype engine stops without a confirmation dialog.
            app.apply(Action::StopOrRestart(active));
        }
        app.selected_project = "p1".into();
        app.apply(Action::RemoveProject("p1".into()));
        app.apply(Action::ConfirmModal);
        assert!(
            !app.snapshot.projects.iter().any(|p| p.id == "p1"),
            "the project is gone after confirmation"
        );
        assert!(
            app.snapshot.projects.iter().any(|p| p.id == "p2"),
            "other projects remain"
        );
        assert_ne!(
            app.selected_project, "p1",
            "the selection no longer names the removed project"
        );
    }

    #[test]
    fn live_fullscreen_toggles_and_navigating_away_clears_it() {
        let mut app = app();
        app.apply(Action::GoLive("p1".into()));
        assert!(!app.live_fullscreen);
        app.apply(Action::ToggleLiveFullscreen);
        assert!(app.live_fullscreen);
        // Entering fullscreen focuses a session so the tile has content.
        assert!(app.maximized_session.is_some());
        // Navigating away clears the mode; coming back is a normal canvas.
        app.apply(Action::BackOverview);
        assert!(!app.live_fullscreen);
        assert!(app.maximized_session.is_none());
    }

    #[test]
    fn live_fullscreen_without_sessions_stays_in_the_grid() {
        let mut app = app();
        // p2 has no sessions: there is nothing to show fullsize, so the
        // canvas stays in its grid.
        app.apply(Action::GoLive("p2".into()));
        app.apply(Action::ToggleLiveFullscreen);
        assert!(
            !app.live_fullscreen,
            "with no sessions to show, fullscreen does not engage"
        );
    }

    #[test]
    fn dragging_a_tile_onto_another_swaps_their_panes() {
        let mut app = app();
        // The prototype seeds several sessions in p1.
        let ids: Vec<String> = app
            .snapshot
            .sessions
            .iter()
            .filter(|session| session.project == "p1")
            .take(2)
            .map(|session| session.id.clone())
            .collect();
        assert!(ids.len() == 2, "two seeded sessions to swap");
        let before: Vec<String> = app
            .snapshot
            .sessions
            .iter()
            .map(|session| session.id.clone())
            .collect();
        app.apply(Action::DragStart(ids[0].clone()));
        app.apply(Action::DragDrop(ids[1].clone()));
        assert!(app.dragging_session.is_none(), "the drag is consumed");
        let after: Vec<String> = app
            .snapshot
            .sessions
            .iter()
            .map(|session| session.id.clone())
            .collect();
        // Swapping two elements changes the order; everything else stays.
        assert_eq!(
            before.iter().filter(|id| !ids.contains(*id)).count(),
            after.iter().filter(|id| !ids.contains(*id)).count()
        );
        assert_eq!(
            after.iter().position(|id| *id == ids[0]),
            before.iter().position(|id| *id == ids[1])
        );
        // Dropping on the same tile is a no-op that still clears the drag.
        app.apply(Action::DragStart(ids[0].clone()));
        app.apply(Action::DragDrop(ids[0].clone()));
        assert!(app.dragging_session.is_none());
    }

    #[test]
    fn confirming_a_launch_creates_selects_and_opens_the_registry() {
        let mut app = app();
        app.modal = Some(Modal::Launch {
            agent: "claude".into(),
            project: "p1".into(),
            profile: "default".into(),
            label: "Fix parser bug".into(),
        });
        app.apply(Action::ConfirmModal);
        assert_eq!(app.page, Page::Sessions);
        assert_eq!(app.snapshot.sessions.len(), 5);
        let created = &app.snapshot.sessions[0];
        assert_eq!(created.title, "Fix parser bug");
        assert_eq!(app.selected_session, created.id);
        assert!(app.modal.is_none());
        assert_eq!(
            app.toast.as_ref().map(|toast| toast.message.as_str()),
            Some("Session created in prototype state.")
        );
    }

    #[test]
    fn quick_launch_selects_the_new_session_without_leaving_the_page() {
        let mut app = app();
        app.apply(Action::QuickLaunch);
        assert_eq!(app.page, Page::Overview);
        assert_eq!(app.snapshot.sessions.len(), 5);
        assert_eq!(app.selected_session, app.snapshot.sessions[0].id);
    }

    #[test]
    fn invalid_launch_keeps_state_and_reports_the_reason() {
        let mut app = app();
        app.modal = Some(Modal::Launch {
            agent: "ghost-agent".into(),
            project: "p1".into(),
            profile: "default".into(),
            label: String::new(),
        });
        app.apply(Action::ConfirmModal);
        assert_eq!(app.snapshot.sessions.len(), 4);
        assert_eq!(app.page, Page::Overview);
        assert_eq!(
            app.toast.as_ref().map(|toast| toast.message.as_str()),
            Some("Choose an installed agent and project.")
        );
    }

    #[test]
    fn settings_and_pins_round_trip_through_the_engine() {
        let mut app = app();
        app.apply(Action::ToggleSetting("notifications".into()));
        assert!(!app.settings().notifications);
        app.apply(Action::ResetSettings);
        assert!(app.settings().notifications);
        app.apply(Action::ProjectPin("p1".into()));
        assert!(!app.project("p1").unwrap().pinned);
    }

    #[test]
    fn stop_then_restart_uses_the_session_status_to_pick_a_command() {
        let mut app = app();
        app.apply(Action::StopOrRestart("s1".into()));
        assert_eq!(app.session("s1").unwrap().status, SessionStatus::Exited);
        app.apply(Action::StopOrRestart("s1".into()));
        assert_eq!(app.session("s1").unwrap().status, SessionStatus::Running);
    }

    #[test]
    fn adding_and_editing_records_reaches_the_snapshot() {
        let mut app = app();
        app.modal = Some(Modal::AddProject {
            name: "new-repo".into(),
            path: "~/work/new".into(),
            branch: String::new(),
        });
        app.apply(Action::ConfirmModal);
        assert_eq!(app.projects().len(), 4);
        assert_eq!(app.project_name(&app.selected_project), "new-repo");

        app.modal = Some(Modal::AgentEdit {
            new_id: String::new(),
            id: "opencode".into(),
            name: "OpenCode Local".into(),
            command: "opencode".into(),
        });
        app.apply(Action::ConfirmModal);
        assert_eq!(app.agent("opencode").unwrap().name, "OpenCode Local");
    }

    #[test]
    fn toggling_a_broadcast_target_materialises_the_selection() {
        let mut app = app();
        assert!(
            app.broadcast_targets.is_empty(),
            "empty means every session"
        );
        app.apply(Action::ToggleBroadcastTarget("s2".into()));
        assert_eq!(app.broadcast_targets.len(), 3);
        assert!(!app.broadcast_targets.contains(&"s2".to_string()));
        app.apply(Action::ToggleBroadcastTarget("s2".into()));
        assert_eq!(app.broadcast_targets.len(), 4);
        assert!(app.broadcast_targets.contains(&"s2".to_string()));
    }

    #[test]
    fn clearing_activity_filters_keeps_the_history() {
        let mut app = app();
        let before = app.filtered_activities().len();
        assert!(before > 0);
        app.activity_search = "session".into();
        app.activity_type = "launch".into();
        app.activity_project = "p1".into();
        app.apply(Action::ClearActivityFilters);
        assert_eq!(app.activity_search, "");
        assert_eq!(app.activity_type, "all");
        assert_eq!(app.activity_project, "all");
        assert_eq!(
            app.filtered_activities().len(),
            before,
            "clearing filters must not delete events"
        );
        // Wiping history is a separate, confirmed command.
        app.apply(Action::ClearActivity);
        assert!(matches!(app.modal, Some(Modal::ConfirmClearActivity)));
        app.apply(Action::ConfirmModal);
        assert!(app.filtered_activities().is_empty());
    }

    #[test]
    fn removing_a_session_asks_before_forgetting_it() {
        let mut app = app();
        app.apply(Action::DeleteSession("s1".into()));
        assert!(matches!(app.modal, Some(Modal::ConfirmDelete { .. })));
        assert!(app.session("s1").is_some(), "nothing is removed yet");
        app.apply(Action::ConfirmModal);
        assert!(app.session("s1").is_none());
        assert_eq!(app.snapshot.sessions.len(), 3);
        assert_eq!(
            app.toast.as_ref().map(|toast| toast.message.as_str()),
            Some("Session removed from the list.")
        );
    }

    #[test]
    fn use_profile_is_a_command_now() {
        let mut app = app();
        app.apply(Action::ProfileUse("planning".into()));
        assert_eq!(
            app.toast.as_ref().map(|toast| toast.message.as_str()),
            Some("Profile selected for your next launch.")
        );
    }
}
