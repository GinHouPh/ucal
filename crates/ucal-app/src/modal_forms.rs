//! Modal bodies: one form per prototype `openModal` call.

use crate::app::{AppState, Modal, Page};

/// One row of the Ctrl+K command palette.
pub struct PaletteEntry {
    pub label: String,
    pub hint: &'static str,
    pub action: crate::actions::Action,
}

/// Everything the palette can run, in display order: navigation, launches,
/// then workspace utilities.
pub fn palette_entries(app: &AppState) -> Vec<PaletteEntry> {
    let mut entries = Vec::new();
    for page in [
        Page::Overview,
        Page::Sessions,
        Page::Activity,
        Page::Agents,
        Page::Projects,
        Page::Profiles,
        Page::Settings,
    ] {
        entries.push(PaletteEntry {
            label: format!("Go to {}", page.breadcrumb()),
            hint: "Navigate",
            action: crate::actions::Action::Go(page),
        });
    }
    let profile = app
        .profiles()
        .first()
        .map(|profile| profile.id.clone())
        .unwrap_or_default();
    for project in app.projects() {
        for agent in app.launchable_agents() {
            entries.push(PaletteEntry {
                label: format!("Launch {} in {}", agent.name, project.name),
                hint: "Launch",
                action: crate::actions::Action::OpenModal(Modal::Launch {
                    agent: agent.id.clone(),
                    project: project.id.clone(),
                    profile: profile.clone(),
                    label: String::new(),
                }),
            });
        }
    }
    // One entry per profile that is bound to a launchable agent: it opens the
    // launch dialog with the profile already selected.
    for profile in app.profiles() {
        if profile.agent_missing || profile.agent.trim().is_empty() {
            continue;
        }
        let launchable = app.launchable_agents();
        let Some(agent) = launchable
            .iter()
            .find(|candidate| candidate.id == profile.agent)
        else {
            continue;
        };
        let project = profile
            .project_override
            .as_ref()
            .and_then(|path| {
                app.projects()
                    .iter()
                    .find(|candidate| &candidate.path == path)
            })
            .or_else(|| app.project(&app.live_project))
            .or_else(|| app.projects().first());
        let Some(project) = project else {
            continue;
        };
        entries.push(PaletteEntry {
            label: format!("Launch {} \u{b7} {}", profile.name, agent.name),
            hint: "Profile",
            action: crate::actions::Action::OpenModal(Modal::Launch {
                agent: agent.id.clone(),
                project: project.id.clone(),
                profile: profile.id.clone(),
                label: String::new(),
            }),
        });
    }
    // Checklist F11-2: every core action is reachable without the mouse.
    // Layout presets, the focused session's stop/restart, its transcript
    // export, and broadcast.
    for mode in crate::app::LayoutMode::ALL {
        entries.push(PaletteEntry {
            label: format!("Layout: {}", mode.label()),
            hint: "Layout",
            action: crate::actions::Action::SetLayout(mode),
        });
    }
    if let Some(session) = app
        .session(&app.selected_session)
        .cloned()
        .or_else(|| app.focused_session().cloned())
    {
        let title = session.title.clone();
        entries.push(PaletteEntry {
            label: format!("Stop or restart {}", title),
            hint: "Session",
            action: crate::actions::Action::StopOrRestart(session.id.clone()),
        });
        entries.push(PaletteEntry {
            label: format!("Export transcript of {}", title),
            hint: "Export",
            action: crate::actions::Action::ExportTranscript(session.id.clone()),
        });
    }
    entries.push(PaletteEntry {
        label: "Broadcast a prompt to several sessions".to_string(),
        hint: "Broadcast",
        action: crate::actions::Action::Go(Page::Live),
    });
    entries.push(PaletteEntry {
        label: "Reload the agent registry from agents.toml".to_string(),
        hint: "Reload",
        action: crate::actions::Action::ReloadRegistry,
    });
    entries.push(PaletteEntry {
        label: "New project workspace".to_string(),
        hint: "Create",
        action: crate::actions::Action::OpenModal(Modal::AddProject {
            name: String::new(),
            path: String::new(),
            branch: String::new(),
        }),
    });
    entries.push(PaletteEntry {
        label: "Register a CLI agent".to_string(),
        hint: "Create",
        action: crate::actions::Action::OpenModal(Modal::AddAgent {
            name: String::new(),
            command: String::new(),
            vendor: String::new(),
            description: String::new(),
        }),
    });
    entries.push(PaletteEntry {
        label: "Create session profile".to_string(),
        hint: "Create",
        action: crate::actions::Action::OpenModal(Modal::AddProfile {
            name: String::new(),
            description: String::new(),
            agent: app
                .launchable_agents()
                .first()
                .map(|agent| agent.id.clone())
                .unwrap_or_default(),
            project: app
                .projects()
                .first()
                .map(|p| p.path.clone())
                .unwrap_or_default(),
            worktree: false,
            readonly: false,
        }),
    });
    entries.push(PaletteEntry {
        label: "Toggle light / dark theme".to_string(),
        hint: "Settings",
        action: crate::actions::Action::ToggleSetting("theme".into()),
    });
    entries.push(PaletteEntry {
        label: "Export activity as JSON".to_string(),
        hint: "Activity",
        action: crate::actions::Action::ExportActivity,
    });
    entries
}

/// Substring filter, case-insensitive, over label and hint.
pub fn palette_matches(entry: &PaletteEntry, query: &str) -> bool {
    let query = query.to_lowercase();
    query.is_empty()
        || entry.label.to_lowercase().contains(&query)
        || entry.hint.to_lowercase().contains(&query)
}
use crate::collections::choice_slot;
use crate::theme::*;
use crate::widgets::{
    badge, button, field_label, input, secret_input, select, text, wrapped, BtnKind,
};
use eframe::egui::{Sense, Ui, Vec2};

/// Two-column option grid laid out on explicit rects (`.choices`).
fn choice_grid<T>(
    ui: &mut Ui,
    items: &[T],
    height: f32,
    mut add: impl FnMut(&mut Ui, &T, eframe::egui::Rect),
) {
    let gap = 7.0;
    let width = ui.available_width();
    let cell = ((width - gap) / 2.0).floor();
    for chunk in items.chunks(2) {
        let (row, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        for (index, item) in chunk.iter().enumerate() {
            let min = eframe::egui::pos2(row.left() + index as f32 * (cell + gap), row.top());
            let rect = eframe::egui::Rect::from_min_size(min, Vec2::new(cell, height));
            add(ui, item, rect);
        }
        ui.add_space(gap);
    }
}

fn field(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    field_label(ui, label);
    ui.add_space(6.0);
    add(ui);
    ui.add_space(13.0);
}

fn full_input(ui: &mut Ui, id: &str, buffer: &mut String, hint: &str) {
    let width = ui.available_width();
    input(ui, id, buffer, hint, width);
}

/// The workspace a profile always opens in, or decide-at-launch.
fn project_select(app: &AppState, ui: &mut Ui, project: &mut String, id: &str) {
    field(ui, "Project override", |ui| {
        let mut options: Vec<(String, String)> =
            vec![("".to_string(), "Decide at launch".to_string())];
        options.extend(app.projects().iter().map(|candidate| {
            (
                candidate.path.clone(),
                format!("{} \u{b7} {}", candidate.name, candidate.path),
            )
        }));
        if !options.iter().any(|(value, _)| value == project) {
            *project = String::new();
        }
        if let Some(value) = full_select(ui, id, project, &options) {
            *project = value;
        }
    });
}

/// The agent a profile launches, chosen from the launchable registry.
fn agent_select(app: &AppState, ui: &mut Ui, agent: &mut String, id: &str) {
    field(ui, "Agent", |ui| {
        let options: Vec<(String, String)> = app
            .launchable_agents()
            .iter()
            .map(|candidate| (candidate.id.clone(), candidate.name.clone()))
            .collect();
        if options.is_empty() {
            text(ui, "No launchable agents registered.", sans(12.0), MUTED());
            return;
        }
        if !options.iter().any(|(value, _)| value == agent) {
            *agent = options[0].0.clone();
        }
        if let Some(value) = full_select(ui, id, agent, &options) {
            *agent = value;
        }
    });
}

fn full_select(
    ui: &mut Ui,
    id: &str,
    current: &str,
    options: &[(String, String)],
) -> Option<String> {
    let width = ui.available_width();
    select(ui, id, current, options, width)
}

pub fn body(
    app: &AppState,
    ui: &mut Ui,
    modal: &mut Modal,
    actions: &mut Vec<crate::actions::Action>,
) {
    match modal {
        Modal::ImportTeamConfig { path } => {
            field(ui, "Config file path", |ui| {
                full_input(ui, "m-import-path", path, "C:/team/ucal-team-config.toml")
            });
            hint(
                ui,
                "Agents and profiles are merged in: new agents are added, profiles are matched by name. Secret values never travel \u{2014} variable names are declared and stay empty until you fill them in.",
            );
        }
        // The palette renders in its own window (see `modals::palette`), never
        // through the standard modal body.
        Modal::Palette { .. } => {}
        Modal::Launch {
            agent,
            project,
            profile,
            label,
        } => launch(app, ui, agent, project, profile, label),
        Modal::AddProject { name, path, branch } => {
            field(ui, "Project name", |ui| {
                full_input(ui, "m-project-name", name, "my-project")
            });
            field(ui, "Local folder path", |ui| {
                full_input(ui, "m-project-path", path, "~/work/my-project")
            });
            field(ui, "Default branch", |ui| {
                full_input(ui, "m-project-branch", branch, "main")
            });
        }
        Modal::AddAgent {
            name,
            command,
            vendor,
            description,
        } => {
            field(ui, "Display name", |ui| {
                full_input(ui, "m-agent-name", name, "My CLI Agent")
            });
            field(ui, "Executable command", |ui| {
                full_input(ui, "m-agent-command", command, "my-agent")
            });
            field(ui, "Vendor / publisher", |ui| {
                full_input(ui, "m-agent-vendor", vendor, "Community")
            });
            field(ui, "Description", |ui| {
                full_input(
                    ui,
                    "m-agent-desc",
                    description,
                    "What this agent is used for",
                )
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
            field(ui, "Profile name", |ui| {
                full_input(ui, "m-profile-name", name, "Code review")
            });
            field(ui, "Description", |ui| {
                full_input(
                    ui,
                    "m-profile-desc",
                    description,
                    "When should this profile be used?",
                )
            });
            agent_select(app, ui, agent, "m-profile-agent");
            project_select(app, ui, project, "m-profile-project");
            field(ui, "Working directory strategy", |ui| {
                let options = [
                    ("false".to_string(), "Use project directory".to_string()),
                    (
                        "true".to_string(),
                        "Create isolated git worktree".to_string(),
                    ),
                ];
                let current = if *worktree { "true" } else { "false" };
                if let Some(value) = full_select(ui, "m-profile-worktree", current, &options) {
                    *worktree = value == "true";
                }
            });
            field(ui, "Access mode", |ui| {
                let options = [
                    ("false".to_string(), "Interactive read/write".to_string()),
                    ("true".to_string(), "Read-only workflow".to_string()),
                ];
                let current = if *readonly { "true" } else { "false" };
                if let Some(value) = full_select(ui, "m-profile-readonly", current, &options) {
                    *readonly = value == "true";
                }
            });
        }
        Modal::SessionDetails { session } => {
            if let Some(found) = app.session(session).cloned() {
                detail(ui, "Session", &found.title, true);
                detail(
                    ui,
                    "Agent / project",
                    &format!(
                        "{} · {}",
                        app.agent_name(&found.agent),
                        app.project_name(&found.project)
                    ),
                    false,
                );
                detail(ui, "Working branch", &found.branch, false);
                // Checklist F9-2: the session carries its profile by name.
                if let Some(profile) = &found.profile {
                    detail(ui, "Profile", profile, false);
                }
                detail(ui, "Started", &found.started, false);
                if let Some(code) = found.exit_code {
                    detail(ui, "Exit code", &code.to_string(), false);
                }
                if let Some(worktree) = &found.worktree {
                    detail(ui, "Worktree", worktree, false);
                }
                detail(ui, "Activity summary", &found.detail, false);
                // Checklist F4-4: a manual override the user sets here wins
                // over detection until cleared. Exits clear it.
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    text(ui, "MARK AS", mono(9.0), DIM());
                    for (label, override_status) in [
                        ("Needs you", Some(crate::engine::SessionStatus::Waiting)),
                        ("Running", Some(crate::engine::SessionStatus::Running)),
                        ("Clear", None),
                    ] {
                        if crate::widgets::button(ui, label, crate::widgets::BtnKind::Mini)
                            .clicked()
                        {
                            actions.push(crate::actions::Action::SetStatusOverride {
                                id: found.id.clone(),
                                status: override_status,
                            });
                        }
                    }
                });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    let active = found.status.is_active();
                    if crate::widgets::button(
                        ui,
                        if active {
                            "Stop session"
                        } else {
                            "Restart session"
                        },
                        crate::widgets::BtnKind::Ghost,
                    )
                    .clicked()
                    {
                        actions.push(crate::actions::Action::StopOrRestart(found.id.clone()));
                    }
                    if crate::widgets::button(ui, "Remove session", crate::widgets::BtnKind::Ghost)
                        .clicked()
                    {
                        actions.push(crate::actions::Action::DeleteSession(found.id.clone()));
                    }
                    if found.worktree.is_some()
                        && crate::widgets::button(
                            ui,
                            "Clean up worktree",
                            crate::widgets::BtnKind::Ghost,
                        )
                        .clicked()
                    {
                        actions.push(crate::actions::Action::CleanupWorktree(found.id.clone()));
                    }
                });
            }
        }
        Modal::ConfirmStop { session } => {
            let title = app
                .session(session)
                .map(|found| found.title.clone())
                .unwrap_or_else(|| "this session".into());
            hint(
                ui,
                &format!(
                    "Stopping {title} ends the running process. Its row stays in the session list and can be relaunched from the store."
                ),
            );
        }
        Modal::ConfirmBroadcast { waiting } => {
            hint(
                ui,
                &format!(
                    "{} still waiting for input: {}. Sending now answers the agent mid-question. Send anyway?",
                    if waiting.len() == 1 { "This session is" } else { "These sessions are" },
                    waiting.join(", ")
                ),
            );
        }
        Modal::ConfirmSharedFolder { directory, .. } => {
            hint(
                ui,
                &format!(
                    "Another session is already running in {directory} without a worktree. Two agents in one checkout share the git index and can fight over lock files. Launch anyway?"
                ),
            );
        }
        Modal::ConfirmImport {
            agents, profiles, ..
        } => {
            hint(
                ui,
                "Imported agents run arbitrary programs. Check every command below; nothing is added until you confirm.",
            );
            for (id, command) in agents {
                detail(ui, id, command, false);
            }
            if !profiles.is_empty() {
                detail(ui, "profiles", &profiles.join(", "), false);
            }
        }
        Modal::ConfirmDelete { session } => {
            let title = app
                .session(session)
                .map(|found| found.title.clone())
                .unwrap_or_else(|| "this session".into());
            hint(
                ui,
                &format!(
                    "Removing {title} deletes its row from the session store. A running process is stopped first; any UCAL-managed worktree stays on disk until you remove it separately."
                ),
            );
        }
        Modal::ConfirmRemoveProject { id } => {
            let name = app
                .projects()
                .iter()
                .find(|project| project.id == *id)
                .map(|project| project.name.clone())
                .unwrap_or_else(|| "this workspace".into());
            hint(
                ui,
                &format!(
                    "This removes {name} from the workspace. Sessions launched from it keep their rows and history, and the folder on disk is untouched. A project can be added again at any time."
                ),
            );
        }
        Modal::ConfirmCleanup { session } => {
            let path = app
                .session(session)
                .and_then(|found| found.worktree.clone())
                .unwrap_or_else(|| "its managed worktree".into());
            hint(
                ui,
                &format!(
                    "This deletes the UCAL-managed worktree at {path}. Your shared checkout and its commits are left alone."
                ),
            );
        }
        Modal::ConfirmCleanupAll { count } => {
            hint(
                ui,
                &format!(
                    "This deletes the UCAL-managed worktrees of {count} stopped session{}. Shared checkouts and their commits are left alone.",
                    if *count == 1 { "" } else { "s" }
                ),
            );
        }
        Modal::ConfirmClearActivity => {
            hint(
                ui,
                "This deletes every stored activity event. Session rows, worktrees and terminal state are untouched.",
            );
        }
        Modal::AgentEdit {
            id,
            new_id,
            name,
            command,
            ..
        } => {
            field(ui, "Agent id", |ui| {
                full_input(ui, "m-edit-agent-id", new_id, "claude-code");
            });
            wrapped(
                ui,
                format!(
                    "Renaming '{id}' moves the agent's registry entry; profiles that point at it follow. Sessions already running keep their process."
                ),
                sans(9.5),
                DIM(),
            );
            field(ui, "Display name", |ui| {
                full_input(ui, "m-edit-agent-name", name, "")
            });
            field(ui, "Executable command", |ui| {
                full_input(ui, "m-edit-agent-command", command, "")
            });
            field(ui, "Version check", |ui| {
                let width = ui.available_width();
                let (rect, _) =
                    ui.allocate_exact_size(Vec2::new(width, 32.0), eframe::egui::Sense::hover());
                ui.painter().rect(
                    rect,
                    cr(7),
                    INPUT_BG(),
                    eframe::egui::Stroke::new(1.0_f32, LINE()),
                    eframe::egui::StrokeKind::Inside,
                );
                let galley =
                    ui.painter()
                        .layout_no_wrap(format!("{command} --version"), sans(10.0), DIM());
                let position =
                    eframe::egui::pos2(rect.left() + 9.0, rect.center().y - galley.size().y / 2.0);
                ui.painter().galley(position, galley, DIM());
            });
            hint(
                ui,
                "Prototype editor for declarative agent adapter metadata.",
            );
        }
        Modal::ProjectEdit {
            name, path, branch, ..
        } => {
            field(ui, "Project name", |ui| {
                full_input(ui, "m-edit-project-name", name, "")
            });
            field(ui, "Folder path", |ui| {
                full_input(ui, "m-edit-project-path", path, "")
            });
            field(ui, "Branch", |ui| {
                full_input(ui, "m-edit-project-branch", branch, "")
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
            new_variable,
            values,
        } => {
            field(ui, "Profile name", |ui| {
                full_input(ui, "m-edit-profile-name", name, "")
            });
            field(ui, "Description", |ui| {
                full_input(ui, "m-edit-profile-desc", description, "")
            });
            agent_select(app, ui, agent, "m-edit-profile-agent");
            project_select(app, ui, project, "m-edit-profile-project");
            field(ui, "Git worktree", |ui| {
                let options = [
                    ("false".to_string(), "Disabled".to_string()),
                    ("true".to_string(), "Enabled".to_string()),
                ];
                if let Some(value) = full_select(
                    ui,
                    "m-edit-profile-worktree",
                    if *worktree { "true" } else { "false" },
                    &options,
                ) {
                    *worktree = value == "true";
                }
            });
            field(ui, "Read only", |ui| {
                let options = [
                    ("false".to_string(), "No".to_string()),
                    ("true".to_string(), "Yes".to_string()),
                ];
                if let Some(value) = full_select(
                    ui,
                    "m-edit-profile-readonly",
                    if *readonly { "true" } else { "false" },
                    &options,
                ) {
                    *readonly = value == "true";
                }
            });
            // Values are typed here and go straight to the OS keychain; they are
            // never written to the database or to `agents.toml`.
            field(ui, "Environment variables", |ui| {
                let declared = app
                    .profiles()
                    .iter()
                    .find(|profile| &profile.id == id)
                    .map(|profile| profile.variables.clone())
                    .unwrap_or_default();
                if declared.is_empty() {
                    wrapped(
                        ui,
                        "None declared. Secret values live in the OS keychain, never in the profile.".to_string(),
                        sans(9.5),
                        DIM(),
                    );
                }
                for variable in &declared {
                    // One left-to-right row per variable. Nesting a right-to-left
                    // layout inside the field's measured width made the dialog
                    // measure as empty and render as a blank panel.
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        badge(
                            ui,
                            if variable.has_value {
                                "Stored"
                            } else {
                                "Missing"
                            },
                            if variable.has_value { GREEN() } else { AMBER() },
                            if variable.has_value {
                                GREEN_BG()
                            } else {
                                AMBER_BG()
                            },
                        );
                        text(ui, variable.name.clone(), mono(9.5), TEXT());
                        let draft = values.entry(variable.secret.clone()).or_default();
                        secret_input(ui, "m-profile-secret", draft, "value", 120.0);
                        if button(ui, "Save", BtnKind::Mini).clicked() {
                            actions.push(crate::actions::Action::SetProfileSecret {
                                profile: id.clone(),
                                secret: variable.secret.clone(),
                                value: std::mem::take(draft),
                            });
                        }
                        if button(ui, "Remove", BtnKind::Mini).clicked() {
                            actions.push(crate::actions::Action::RemoveProfileVariable {
                                profile: id.clone(),
                                secret: variable.secret.clone(),
                            });
                        }
                    });
                    ui.add_space(4.0);
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    input(
                        ui,
                        "m-profile-newvar",
                        new_variable,
                        "ANTHROPIC_API_KEY",
                        200.0,
                    );
                    if button(ui, "Add variable", BtnKind::Mini).clicked()
                        && !new_variable.trim().is_empty()
                    {
                        actions.push(crate::actions::Action::AddProfileVariable {
                            profile: id.clone(),
                            name: std::mem::take(new_variable),
                        });
                    }
                });
            });
        }
        Modal::Help => {
            shortcut(ui, "Ctrl / Cmd + K", "Command palette");
            shortcut(ui, "Ctrl / Cmd + L", "Sessions grid");
            shortcut(
                ui,
                "g then s / c / a / h",
                "Sessions / Compare / Agents / History",
            );
            shortcut(ui, "Alt + N", "New session");
            shortcut(ui, "[ and ]", "Previous / next pane");
            shortcut(ui, "Enter / Esc", "Confirm / close dialog");
            shortcut(ui, "Click session card", "Focus session");
            shortcut(ui, "Ctrl / Cmd + Shift + C", "Copy terminal screen");
            hint(
                ui,
                "Keys reach the focused terminal while a session is running. Click a tile to focus it.",
            );
        }
    }
}

fn launch(
    app: &AppState,
    ui: &mut Ui,
    agent: &mut String,
    project: &mut String,
    profile: &mut String,
    label: &mut String,
) {
    let agents = app.launchable_agents();
    let rows = agents
        .iter()
        .map(|entry| {
            (
                entry.id.clone(),
                entry.icon.clone(),
                entry.style.chip(),
                entry.name.clone(),
                format!("{} · {}", entry.vendor, entry.version),
            )
        })
        .collect::<Vec<_>>();
    field(ui, "Choose agent", |ui| {
        choice_grid(ui, &rows, 46.0, |ui, row, rect| {
            let (id, icon, style, name, subtitle) = row;
            if choice_slot(ui, rect, agent == id, icon, *style, name, subtitle).clicked() {
                *agent = id.clone();
            }
        });
    });
    let projects = app
        .projects()
        .iter()
        .map(|project| {
            (
                project.id.clone(),
                format!("{} — {}", project.name, project.path),
            )
        })
        .collect::<Vec<_>>();
    field(ui, "Project folder", |ui| {
        if let Some(value) = full_select(ui, "m-launch-project", project, &projects) {
            *project = value;
        }
    });
    let profiles = app
        .profiles()
        .iter()
        .map(|profile| (profile.id.clone(), profile.name.clone()))
        .collect::<Vec<_>>();
    field(ui, "Session profile", |ui| {
        if let Some(value) = full_select(ui, "m-launch-profile", profile, &profiles) {
            *profile = value;
        }
    });
    field(ui, "Session label (optional)", |ui| {
        full_input(
            ui,
            "m-launch-label",
            label,
            "e.g. Refactor authentication module",
        )
    });
}

fn detail(ui: &mut Ui, label: &str, value: &str, strong: bool) {
    field(ui, label, |ui| {
        if strong {
            wrapped(ui, value.to_string(), bold(11.0), TEXT());
        } else {
            wrapped(ui, value.to_string(), sans(11.0), MUTED());
        }
    });
}

fn shortcut(ui: &mut Ui, keys: &str, action: &str) {
    let width = ui.available_width();
    let response = eframe::egui::Frame::new()
        .inner_margin(eframe::egui::Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width((width - 32.0).max(80.0));
            ui.horizontal(|ui| {
                text(ui, keys.to_string(), bold(11.0), TEXT());
                ui.with_layout(
                    eframe::egui::Layout::right_to_left(eframe::egui::Align::Center),
                    |ui| {
                        text(ui, action.to_string(), sans(10.0), MUTED());
                    },
                );
            });
        })
        .response;
    ui.painter().hline(
        response.rect.x_range(),
        response.rect.bottom() - 0.5,
        eframe::egui::Stroke::new(1.0_f32, SETTING_LINE()),
    );
}

fn hint(ui: &mut Ui, message: &str) {
    ui.add_space(2.0);
    wrapped(ui, message, sans(9.0), DIM());
}

#[cfg(test)]
mod palette_tests {
    use super::*;

    #[test]
    fn entries_cover_navigation_launch_and_utilities() {
        let app = AppState::default();
        let entries = palette_entries(&app);
        assert!(entries
            .iter()
            .any(|entry| entry.label == "Go to All sessions" && entry.hint == "Navigate"));
        // One launch entry per project × launchable agent.
        let launches = entries
            .iter()
            .filter(|entry| entry.hint == "Launch")
            .count();
        assert_eq!(
            launches,
            app.projects().len() * app.launchable_agents().len()
        );
        assert!(entries
            .iter()
            .any(|entry| entry.label.contains("theme") && entry.hint == "Settings"));
        assert!(entries
            .iter()
            .any(|entry| entry.label.contains("Export activity") && entry.hint == "Activity"));
    }

    #[test]
    fn every_core_action_is_in_the_palette() {
        // Checklist F11-2: launch, layout, switch, stop/restart, export and
        // broadcast are reachable without the mouse.
        let app = AppState::default();
        let entries = palette_entries(&app);
        let hints: Vec<&str> = entries.iter().map(|entry| entry.hint).collect();
        assert!(hints.contains(&"Layout"), "layout presets are listed");
        assert!(hints.contains(&"Broadcast"), "broadcast is listed");
        assert!(hints.contains(&"Reload"), "the registry reload is listed");
        assert!(
            entries
                .iter()
                .any(|entry| entry.label.starts_with("Launch ")),
            "launch entries are listed"
        );
        // One layout entry per preset.
        assert_eq!(
            entries
                .iter()
                .filter(|entry| entry.hint == "Layout")
                .count(),
            crate::app::LayoutMode::ALL.len()
        );
        // The focused-session entries appear once a session is selected.
        let mut app = AppState::default();
        let id = app.sessions()[0].id.clone();
        app.apply(crate::actions::Action::FocusSession(id));
        let entries = palette_entries(&app);
        assert!(entries
            .iter()
            .any(|entry| entry.hint == "Session" && entry.label.starts_with("Stop or restart ")));
        assert!(entries.iter().any(
            |entry| entry.hint == "Export" && entry.label.starts_with("Export transcript of ")
        ));
    }

    #[test]
    fn the_query_filters_entries_case_insensitively() {
        let app = AppState::default();
        let entries = palette_entries(&app);
        let hits = |query: &str| {
            entries
                .iter()
                .filter(|entry| palette_matches(entry, query))
                .count()
        };
        assert!(hits("SESSION") < entries.len());
        assert!(hits("session") == hits("SESSION"));
        assert_eq!(hits("zzz-no-such-entry"), 0);
        // An empty query shows everything.
        assert_eq!(hits(""), entries.len());
    }

    #[test]
    fn a_launch_entry_opens_the_launch_modal_prefilled() {
        let mut app = AppState::default();
        let entries = palette_entries(&app);
        let entry = entries
            .iter()
            .find(|entry| entry.hint == "Launch")
            .expect("at least one launch entry");
        app.apply(entry.action.clone());
        assert!(matches!(app.modal, Some(Modal::Launch { .. })));
    }

    #[test]
    fn profiles_bound_to_launchable_agents_get_launch_entries() {
        let app = AppState::default();
        let entries = palette_entries(&app);
        let profile_entries: Vec<&PaletteEntry> = entries
            .iter()
            .filter(|entry| entry.hint == "Profile")
            .collect();
        assert!(!profile_entries.is_empty(), "mock profiles are agent-bound");
        // Running one opens the launch dialog with that profile preselected.
        let entry = profile_entries[0];
        let mut app = AppState::default();
        app.apply(entry.action.clone());
        let Some(Modal::Launch { profile, .. }) = &app.modal else {
            panic!("expected the launch modal");
        };
        let expected = app
            .profiles()
            .iter()
            .find(|candidate| entry.label.contains(&candidate.name))
            .map(|candidate| candidate.id.clone())
            .unwrap();
        assert_eq!(*profile, expected);
    }

    #[test]
    fn a_profile_override_steers_its_palette_entry_at_that_project() {
        let mut app = AppState::default();
        let project = app.projects()[0].id.clone();
        let path = app.projects()[0].path.clone();
        let profile = app.profiles()[0].id.clone();
        app.dispatch(crate::engine::Command::UpdateProfile {
            id: profile.clone(),
            name: app.profiles()[0].name.clone(),
            description: app.profiles()[0].desc.clone(),
            agent: app.profiles()[0].agent.clone(),
            project: Some(path),
            worktree: false,
            readonly: false,
        });
        let entries = palette_entries(&app);
        let entry = entries
            .iter()
            .find(|entry| entry.hint == "Profile" && entry.label.contains("Default"))
            .expect("an entry for the overridden profile");
        app.apply(entry.action.clone());
        let Some(Modal::Launch {
            project: target, ..
        }) = &app.modal
        else {
            panic!("expected the launch modal");
        };
        assert_eq!(*target, project);
    }

    #[test]
    fn creation_entries_open_their_dialogs() {
        let mut app = AppState::default();
        for label in [
            "New project workspace",
            "Register a CLI agent",
            "Create session profile",
        ] {
            let entries = palette_entries(&app);
            let entry = entries
                .iter()
                .find(|entry| entry.label == label)
                .unwrap_or_else(|| panic!("{label} missing"));
            app.apply(entry.action.clone());
            assert!(app.modal.is_some(), "{label} opened nothing");
            app.modal = None;
        }
    }

    #[test]
    fn the_palette_action_opens_the_palette() {
        let mut app = AppState::default();
        app.apply(crate::actions::Action::Palette);
        assert!(matches!(
            app.modal,
            Some(Modal::Palette {
                query: _,
                selected: 0
            })
        ));
    }
}
