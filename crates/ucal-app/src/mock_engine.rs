//! Prototype engine: answers from the HTML prototype's mock data and reproduces
//! its state mutations, so the finished UI runs through the same seam a real
//! engine will use.

use crate::engine::{
    Activity, ActivityKind, Agent, AgentStyle, Command, Engine, EngineEvent, Profile, Project,
    Session, SessionStatus, Settings, Snapshot, TerminalCell, TerminalGrid,
};
use crate::theme;
use std::collections::HashMap;

/// Cell size the prototype-era tiles were laid out for.
const DEFAULT_TERMINAL: (u16, u16) = (24, 80);

pub struct MockEngine {
    projects: Vec<Project>,
    agents: Vec<Agent>,
    sessions: Vec<Session>,
    activities: Vec<Activity>,
    profiles: Vec<Profile>,
    /// Prototype-only in-memory secrets, keyed by (profile id, secret id).
    secret_values: HashMap<(String, String), String>,
    settings: Settings,
    terminals: HashMap<String, TerminalGrid>,
    next_id: u64,
}

impl Default for MockEngine {
    fn default() -> Self {
        let sessions = seed_sessions();
        let (rows, cols) = DEFAULT_TERMINAL;
        let terminals = sessions
            .iter()
            .map(|session| (session.id.clone(), demo_terminal(session, rows, cols)))
            .collect();
        Self {
            projects: seed_projects(),
            agents: seed_agents(),
            sessions,
            activities: seed_activities(),
            profiles: seed_profiles(),
            secret_values: HashMap::new(),
            settings: Settings::default(),
            terminals,
            // Seed ids are 1..5 (s1..s4, p1..p3, custom…, pr…); new records
            // start well above them so generated ids can never collide.
            next_id: 1000,
        }
    }
}

impl MockEngine {
    pub fn new() -> Self {
        Self::default()
    }

    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn activity(&mut self, kind: ActivityKind, agent: &str, project: &str, text: String) {
        let id = self.id();
        self.activities.insert(
            0,
            Activity {
                id,
                kind,
                agent: agent.to_string(),
                project: project.to_string(),
                text,
                time: "Just now".into(),
            },
        );
    }

    /// Rebuilds a session's demo transcript at the current cell size.
    fn refresh_terminal(&mut self, session_id: &str) {
        let (rows, cols) = self
            .terminals
            .get(session_id)
            .map(|grid| (grid.rows, grid.cols))
            .unwrap_or(DEFAULT_TERMINAL);
        if let Some(session) = self.sessions.iter().find(|entry| entry.id == session_id) {
            let grid = demo_terminal(session, rows, cols);
            self.terminals.insert(session_id.to_string(), grid);
        }
    }

    fn agent_name(&self, id: &str) -> String {
        self.agents
            .iter()
            .find(|agent| agent.id == id)
            .map(|agent| agent.name.clone())
            .unwrap_or_default()
    }

    fn project_name(&self, id: &str) -> String {
        self.projects
            .iter()
            .find(|project| project.id == id)
            .map(|project| project.name.clone())
            .unwrap_or_default()
    }

    fn launch(&mut self, agent: &str, project: &str, label: &str) -> Vec<EngineEvent> {
        if !self.agents.iter().any(|entry| entry.id == agent)
            || !self.projects.iter().any(|entry| entry.id == project)
        {
            return vec![EngineEvent::Error(
                "Choose an installed agent and project.".into(),
            )];
        }
        let agent_name = self.agent_name(agent);
        let project_name = self.project_name(project);
        let title = if label.trim().is_empty() {
            format!("New {agent_name} session")
        } else {
            label.trim().to_string()
        };
        let mut branch = String::from("work/");
        branch.push_str(&crate::engine::slugify(&title));
        let id = format!("s{}", self.id());
        self.sessions.insert(
            0,
            Session {
                exit_code: None,
                read_only: false,
                transcript_hit: false,
                id: id.clone(),
                agent: agent.to_string(),
                project: project.to_string(),
                title: title.clone(),
                desc: "New session created from the UCAL launcher.".into(),
                status: SessionStatus::Running,
                branch,
                elapsed: "00m 01s".into(),
                progress: 2,
                started: "Just now".into(),
                detail: "Session launch requested. The actual CLI process is not started in this browser prototype.".into(),
                worktree: None,
                    profile: None,
            },
        );
        self.refresh_terminal(&id);
        self.activity(
            ActivityKind::Launch,
            &agent_name,
            &project_name,
            format!("launch requested for {title}"),
        );
        vec![
            EngineEvent::SessionCreated(id),
            EngineEvent::Toast("Session created in prototype state.".into()),
        ]
    }

    fn export_activity(&self) -> Vec<EngineEvent> {
        let mut json = String::from("[\n");
        for (index, activity) in self.activities.iter().enumerate() {
            json.push_str(&format!(
                "  {{\n    \"id\": {},\n    \"kind\": \"{}\",\n    \"agent\": \"{}\",\n    \"project\": \"{}\",\n    \"text\": \"{}\",\n    \"time\": \"{}\"\n  }}",
                activity.id,
                activity.kind.key(),
                json_escape(&activity.agent),
                json_escape(&activity.project),
                json_escape(&activity.text),
                json_escape(&activity.time)
            ));
            if index + 1 < self.activities.len() {
                json.push(',');
            }
            json.push('\n');
        }
        json.push(']');
        match std::fs::write("ucal-activity.json", json) {
            Ok(()) => vec![EngineEvent::Toast("Activity export generated.".into())],
            Err(error) => vec![EngineEvent::Error(format!(
                "Could not export activity: {error}"
            ))],
        }
    }
}

impl Engine for MockEngine {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            usage: demo_usage(),
            sidebar_collapsed: false,
            projects: self.projects.clone(),
            agents: self.agents.clone(),
            sessions: self.sessions.clone(),
            activities: self.activities.clone(),
            profiles: self.profiles.clone(),
            settings: self.settings.clone(),
            terminals: self.terminals.clone(),
            restore: crate::engine::Restore::default(),
            error: None,
        }
    }

    fn resize_terminal(&mut self, session: &str, rows: u16, cols: u16) -> bool {
        if rows == 0 || cols == 0 {
            return false;
        }
        let Some(grid) = self.terminals.get(session) else {
            return false;
        };
        if grid.rows == rows && grid.cols == cols {
            return false;
        }
        let Some(session) = self.sessions.iter().find(|entry| entry.id == session) else {
            return false;
        };
        let grid = demo_terminal(session, rows, cols);
        self.terminals.insert(session.id.clone(), grid);
        true
    }

    fn dispatch(&mut self, command: Command) -> Vec<EngineEvent> {
        match command {
            Command::ExportTranscript { .. } => vec![EngineEvent::Error(
                "Transcript export needs a live session; the prototype has no real terminal."
                    .into(),
            )],
            Command::ExportTeamConfig => vec![EngineEvent::Error(
                "Team config export needs the live engine and its registry file.".into(),
            )],
            Command::ImportTeamConfig { .. } => vec![EngineEvent::Error(
                "Team config import needs the live engine and its registry file.".into(),
            )],
            Command::Launch {
                agent,
                project,
                profile,
                label,
            } => {
                // The prototype has no live profile binding; M5 stores it per session.
                let _ = profile;
                self.launch(&agent, &project, &label)
            }
            Command::LaunchAnyway {
                agent,
                project,
                profile,
                label,
            } => {
                let _ = profile;
                self.launch(&agent, &project, &label)
            }
            Command::PreviewImport { .. } => vec![EngineEvent::Error(
                "Team config import needs the live engine and its registry file.".into(),
            )],
            Command::SetStatusOverride { id, status } => {
                match self.sessions.iter_mut().find(|session| session.id == id) {
                    Some(session) => {
                        session.status = status.unwrap_or(SessionStatus::Running);
                        Vec::new()
                    }
                    None => vec![EngineEvent::Error("Unknown session.".into())],
                }
            }
            Command::ReloadRegistry => vec![EngineEvent::Toast(
                "The mock registry is always current.".into(),
            )],
            Command::QuickLaunch { agent, project } => {
                if !self.agents.iter().any(|entry| entry.id == agent)
                    || !self.projects.iter().any(|entry| entry.id == project)
                {
                    return vec![EngineEvent::Error(
                        "Choose an installed agent and project.".into(),
                    )];
                }
                let agent_name = self.agent_name(&agent);
                let project_name = self.project_name(&project);
                let id = format!("s{}", self.id());
                self.sessions.insert(
                    0,
                    Session {
                        exit_code: None,
                        read_only: false,
                        transcript_hit: false,
                        id: id.clone(),
                        agent: agent.clone(),
                        project: project.clone(),
                        title: "Quick launch session".into(),
                        desc: "Session created using quick launch.".into(),
                        status: SessionStatus::Running,
                        branch: "work/quick-launch".into(),
                        elapsed: "00m 01s".into(),
                        progress: 1,
                        started: "Just now".into(),
                        detail: "Quick launch requested. The real CLI is not executed by this HTML prototype.".into(),
                        worktree: None,
                    profile: None,
                    },
                );
                self.refresh_terminal(&id);
                self.activity(
                    ActivityKind::Launch,
                    &agent_name,
                    &project_name,
                    "quick launch requested".into(),
                );
                vec![
                    EngineEvent::SessionCreated(id),
                    EngineEvent::Toast("Session added to prototype.".into()),
                ]
            }
            Command::StopSession { id } => {
                let Some(session) = self.sessions.iter_mut().find(|entry| entry.id == id) else {
                    return Vec::new();
                };
                if !session.status.is_active() {
                    return Vec::new();
                }
                session.status = SessionStatus::Exited;
                session.progress = 100;
                session.detail = "Session was stopped from the session manager.".into();
                self.refresh_terminal(&id);
                vec![EngineEvent::Toast(
                    "Session stopped in prototype state.".into(),
                )]
            }
            Command::RestartSession { id } => {
                let Some(session) = self.sessions.iter_mut().find(|entry| entry.id == id) else {
                    return Vec::new();
                };
                session.status = SessionStatus::Running;
                session.progress = 2;
                session.detail =
                    "Session restart requested; no process is started in this prototype.".into();
                self.refresh_terminal(&id);
                vec![EngineEvent::Toast(
                    "Restart requested in prototype state.".into(),
                )]
            }
            Command::WriteInput { session, bytes } => {
                let Some(grid) = self.terminals.get_mut(&session) else {
                    return Vec::new();
                };
                echo_input(grid, &bytes);
                Vec::new()
            }
            Command::DeleteSession { id } => {
                let before = self.sessions.len();
                self.sessions.retain(|session| session.id != id);
                self.terminals.remove(&id);
                if self.sessions.len() == before {
                    return Vec::new();
                }
                vec![EngineEvent::Toast("Session removed from the list.".into())]
            }
            Command::CleanupWorktree { id } => {
                let _ = id;
                vec![EngineEvent::Error(
                    "This session has no UCAL-managed worktree.".into(),
                )]
            }
            Command::CleanupWorktrees => vec![EngineEvent::Error(
                "The prototype engine has no worktrees to clean up.".into(),
            )],
            Command::Broadcast { text, targets } => {
                let _ = targets;
                if text.trim().is_empty() {
                    return vec![EngineEvent::Error(
                        "Enter a prompt before broadcasting.".into(),
                    )];
                }
                self.activity(
                    ActivityKind::Launch,
                    "Broadcast",
                    "opendace",
                    "prompt dispatched to selected sessions (simulated)".into(),
                );
                vec![EngineEvent::Toast(
                    "Broadcast simulated for selected sessions.".into(),
                )]
            }
            Command::AddProject { name, path, branch } => {
                if name.trim().is_empty() || path.trim().is_empty() {
                    return vec![EngineEvent::Error(
                        "Project name and folder path are required.".into(),
                    )];
                }
                let id = format!("p{}", self.id());
                self.projects.push(Project {
                    id: id.clone(),
                    name: name.trim().into(),
                    path: path.trim().into(),
                    branch: if branch.trim().is_empty() {
                        "main".into()
                    } else {
                        branch.trim().into()
                    },
                    pinned: true,
                    folder_missing: false,
                });
                vec![
                    EngineEvent::ProjectCreated(id),
                    EngineEvent::Toast("Project added to prototype workspace.".into()),
                ]
            }
            Command::UpdateProject {
                id,
                name,
                path,
                branch,
            } => {
                if let Some(project) = self.projects.iter_mut().find(|entry| entry.id == id) {
                    project.name = name;
                    project.path = path;
                    project.branch = branch;
                }
                vec![EngineEvent::Toast("Project updated.".into())]
            }
            Command::PinProject { id, pinned } => {
                if let Some(project) = self.projects.iter_mut().find(|entry| entry.id == id) {
                    project.pinned = pinned;
                }
                Vec::new()
            }
            Command::ReorderSessions { first, second } => {
                let first_index = self.sessions.iter().position(|s| s.id == first);
                let second_index = self.sessions.iter().position(|s| s.id == second);
                if let (Some(a), Some(b)) = (first_index, second_index) {
                    self.sessions.swap(a, b);
                }
                Vec::new()
            }
            Command::RemoveProject { id } => {
                // A running session keeps the workspace busy: stop it first.
                if self
                    .sessions
                    .iter()
                    .any(|session| session.project == id && session.status.is_active())
                {
                    return vec![EngineEvent::Error(
                        "Stop the sessions running in this project first.".into(),
                    )];
                }
                self.projects.retain(|project| project.id != id);
                vec![EngineEvent::ProjectRemoved(id)]
            }
            Command::AddAgent {
                name,
                command,
                vendor,
                description,
            } => {
                if name.trim().is_empty() || command.trim().is_empty() {
                    return vec![EngineEvent::Error("Name and command are required.".into())];
                }
                let icon = name
                    .trim()
                    .chars()
                    .next()
                    .map(|character| character.to_uppercase().to_string())
                    .unwrap_or_default();
                let id = format!("custom{}", self.id());
                self.agents.push(Agent {
                    id,
                    name: name.trim().into(),
                    vendor: if vendor.trim().is_empty() {
                        "Custom".into()
                    } else {
                        vendor.trim().into()
                    },
                    icon,
                    style: AgentStyle::Opencode,
                    command: command.trim().into(),
                    version: "Not checked".into(),
                    installed: false,
                    enabled: true,
                    description: if description.trim().is_empty() {
                        "Custom CLI agent adapter.".into()
                    } else {
                        description.trim().into()
                    },
                });
                vec![EngineEvent::Toast("Agent adapter added.".into())]
            }
            Command::UpdateAgent { id, name, command } => {
                if let Some(agent) = self.agents.iter_mut().find(|entry| entry.id == id) {
                    if !name.trim().is_empty() {
                        agent.name = name.trim().to_string();
                    }
                    if !command.trim().is_empty() {
                        agent.command = command.trim().to_string();
                    }
                }
                vec![EngineEvent::Toast("Agent configuration updated.".into())]
            }
            Command::RenameAgent { id, new_id } => {
                let new_id = new_id.trim().to_ascii_lowercase();
                if new_id.is_empty() {
                    return vec![EngineEvent::Error("An agent id is required.".into())];
                }
                if new_id == id {
                    return vec![EngineEvent::Toast("The agent id is unchanged.".into())];
                }
                if !self.agents.iter().any(|agent| agent.id == id) {
                    return vec![EngineEvent::Error("Agent no longer exists.".into())];
                }
                if self.agents.iter().any(|agent| agent.id == new_id) {
                    return vec![EngineEvent::Error(format!(
                        "An agent with the id '{new_id}' already exists."
                    ))];
                }
                for agent in &mut self.agents {
                    if agent.id == id {
                        agent.id = new_id.clone();
                    }
                }
                // Sessions and the quick-launch selection keep pointing at the
                // same agent under its new id.
                for session in &mut self.sessions {
                    if session.agent == id {
                        session.agent = new_id.clone();
                    }
                }
                vec![EngineEvent::Toast(format!(
                    "Agent renamed to {new_id} in prototype state."
                ))]
            }
            Command::SetAgentEnabled { id, enabled } => {
                let Some(agent) = self.agents.iter_mut().find(|entry| entry.id == id) else {
                    return Vec::new();
                };
                agent.enabled = enabled;
                let message = format!(
                    "{}{}",
                    agent.name,
                    if enabled { " enabled" } else { " disabled" }
                );
                vec![EngineEvent::Toast(message)]
            }
            Command::CheckAgent { id } => {
                let Some(agent) = self.agents.iter().find(|entry| entry.id == id) else {
                    return Vec::new();
                };
                let message = if agent.installed {
                    format!("{} detected · {}", agent.name, agent.version)
                } else {
                    format!("No executable detected. Install {} locally.", agent.command)
                };
                vec![EngineEvent::Toast(message)]
            }
            Command::AddProfile {
                name,
                description,
                agent,
                project,
                worktree,
                readonly,
            } => {
                if name.trim().is_empty() {
                    return vec![EngineEvent::Error("Profile name is required.".into())];
                }
                let agent = if agent.trim().is_empty() {
                    self.agents
                        .iter()
                        .find(|candidate| candidate.installed)
                        .map(|candidate| candidate.id.clone())
                        .unwrap_or_default()
                } else {
                    agent.trim().to_string()
                };
                let id = format!("pr{}", self.id());
                self.profiles.push(Profile {
                    agent_missing: false,
                    agent,
                    project_override: project,
                    variables: Vec::new(),
                    id,
                    name: name.trim().into(),
                    desc: if description.trim().is_empty() {
                        "Custom session profile.".into()
                    } else {
                        description.trim().into()
                    },
                    shell: "Default shell".into(),
                    worktree,
                    readonly,
                });
                vec![EngineEvent::Toast("Profile saved.".into())]
            }
            Command::UpdateProfile {
                id,
                name,
                description,
                agent,
                project,
                worktree,
                readonly,
            } => {
                if let Some(profile) = self.profiles.iter_mut().find(|entry| entry.id == id) {
                    profile.name = name;
                    profile.desc = description;
                    profile.agent = agent;
                    profile.project_override = project;
                    profile.worktree = worktree;
                    profile.readonly = readonly;
                }
                vec![EngineEvent::Toast("Profile updated.".into())]
            }
            Command::AddProfileVariable { profile, name } => {
                let name = name.trim().to_ascii_uppercase();
                if name.is_empty() {
                    return vec![EngineEvent::Error(
                        "An environment variable name is required.".into(),
                    )];
                }
                let Some(entry) = self.profiles.iter_mut().find(|entry| entry.id == profile) else {
                    return vec![EngineEvent::Error("Profile no longer exists.".into())];
                };
                if entry.variables.iter().any(|variable| variable.name == name) {
                    return vec![EngineEvent::Error(format!(
                        "{name} is already declared on this profile."
                    ))];
                }
                entry.variables.push(crate::engine::ProfileVariable {
                    secret: crate::engine::slugify(&name),
                    name: name.clone(),
                    has_value: false,
                });
                vec![EngineEvent::Toast(format!(
                    "{name} declared. Add its value in this profile."
                ))]
            }
            Command::RemoveProfileVariable { profile, secret } => {
                let Some(entry) = self.profiles.iter_mut().find(|entry| entry.id == profile) else {
                    return vec![EngineEvent::Error("Profile no longer exists.".into())];
                };
                let before = entry.variables.len();
                entry.variables.retain(|variable| variable.secret != secret);
                if entry.variables.len() == before {
                    return vec![EngineEvent::Error(
                        "That variable is not declared on this profile.".into(),
                    )];
                }
                self.secret_values.remove(&(profile, secret));
                vec![EngineEvent::Toast(
                    "Variable removed from the prototype profile.".into(),
                )]
            }
            Command::SetProfileSecret {
                profile,
                secret,
                value,
            } => {
                // The prototype engine keeps values in memory so the flow can be
                // reviewed without a keychain; it says so rather than pretending.
                let Some(entry) = self.profiles.iter_mut().find(|entry| entry.id == profile) else {
                    return vec![EngineEvent::Error("Profile no longer exists.".into())];
                };
                if value.trim().is_empty() {
                    return vec![EngineEvent::Error("A secret value cannot be empty.".into())];
                }
                let Some(variable) = entry
                    .variables
                    .iter_mut()
                    .find(|variable| variable.secret == secret)
                else {
                    return vec![EngineEvent::Error(
                        "That variable is not declared on this profile.".into(),
                    )];
                };
                variable.has_value = true;
                let name = variable.name.clone();
                self.secret_values
                    .insert((profile, secret), value.trim().to_string());
                vec![EngineEvent::Toast(format!(
                    "{name} saved in the prototype state."
                ))]
            }
            Command::UseProfile { id } => {
                if !self.profiles.iter().any(|profile| profile.id == id) {
                    return vec![EngineEvent::Error("Profile no longer exists.".into())];
                }
                vec![EngineEvent::Toast(
                    "Profile selected for your next launch.".into(),
                )]
            }
            Command::SetSetting { key, value } => {
                self.settings.set(&key, value);
                Vec::new()
            }
            Command::ResetSettings => {
                self.settings.reset_defaults();
                vec![EngineEvent::Toast("Preferences reset.".into())]
            }
            Command::ClearActivity => {
                self.activities.clear();
                vec![EngineEvent::Toast(
                    "Activity list cleared in prototype state.".into(),
                )]
            }
            Command::ExportActivity => self.export_activity(),
        }
    }
}

fn json_escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

fn seed_projects() -> Vec<Project> {
    vec![
        Project {
            id: "p1".into(),
            name: "opendace".into(),
            path: "~/work/opendace".into(),
            branch: "main".into(),
            pinned: true,
            folder_missing: false,
        },
        Project {
            id: "p2".into(),
            name: "ekklesia-saas".into(),
            path: "~/work/ekklesia".into(),
            branch: "develop".into(),
            pinned: true,
            folder_missing: false,
        },
        Project {
            id: "p3".into(),
            name: "streamplify".into(),
            path: "~/work/streamplify".into(),
            branch: "main".into(),
            pinned: true,
            folder_missing: false,
        },
    ]
}

fn seed_agents() -> Vec<Agent> {
    vec![
        Agent {
            id: "claude".into(),
            name: "Claude Code".into(),
            vendor: "Anthropic".into(),
            icon: "C".into(),
            style: AgentStyle::Claude,
            command: "claude".into(),
            version: "2.0.55".into(),
            installed: true,
            enabled: true,
            description: "Agentic coding assistant for complex software engineering tasks.".into(),
        },
        Agent {
            id: "codex".into(),
            name: "Codex CLI".into(),
            vendor: "OpenAI".into(),
            icon: "✳".into(),
            style: AgentStyle::Codex,
            command: "codex".into(),
            version: "0.64.0".into(),
            installed: true,
            enabled: true,
            description: "Code-focused agent for implementation, review and debugging.".into(),
        },
        Agent {
            id: "gemini".into(),
            name: "Gemini CLI".into(),
            vendor: "Google".into(),
            icon: "✧".into(),
            style: AgentStyle::Gemini,
            command: "gemini".into(),
            version: "0.18.0".into(),
            installed: true,
            enabled: true,
            description: "Terminal-based AI workflow with large-context project understanding."
                .into(),
        },
        Agent {
            id: "aider".into(),
            name: "Aider".into(),
            vendor: "Community".into(),
            icon: "A".into(),
            style: AgentStyle::Aider,
            command: "aider".into(),
            version: "0.86.1".into(),
            installed: true,
            enabled: true,
            description: "Pair-programming assistant with repository-aware editing.".into(),
        },
        Agent {
            id: "opencode".into(),
            name: "OpenCode".into(),
            vendor: "Open source".into(),
            icon: "⌘".into(),
            style: AgentStyle::Opencode,
            command: "opencode".into(),
            version: "Not detected".into(),
            installed: false,
            enabled: true,
            description: "Open-source coding agent with configurable model providers.".into(),
        },
    ]
}

/// Stands in for PTY output until the live engine (M2 slice 3) supplies real
/// grids. Every line comes from the session's own mock data, so a tile and its
/// session row never disagree.
fn demo_terminal(session: &Session, rows: u16, cols: u16) -> TerminalGrid {
    let mut grid = TerminalGrid::new(rows, cols);
    let accent = style(Some(theme::TERM_GREEN), true);
    let dim = style(Some(theme::TERM_DIM), false);
    let text = style(Some(theme::TERM_TEXT), false);
    let code = style(Some(theme::TERM_CODE), false);

    let mut row = 0;
    write_line(&mut grid, &mut row, &format!("$ {}", session.agent), &dim);
    write_paragraph(&mut grid, &mut row, "● ", &session.title, &accent, &accent);
    write_line(
        &mut grid,
        &mut row,
        &format!("{} · {}", session.branch, session.elapsed),
        &dim,
    );
    row += 1;
    for sentence in session.detail.split_inclusive(". ") {
        let sentence = sentence.trim();
        if sentence.is_empty() {
            continue;
        }
        write_paragraph(&mut grid, &mut row, "✓ ", sentence, &accent, &text);
    }
    match session.status {
        SessionStatus::Waiting => write_paragraph(
            &mut grid,
            &mut row,
            "? ",
            "Approve the pending change to continue",
            &style(Some(theme::TERM_AMBER), true),
            &style(Some(theme::TERM_AMBER), true),
        ),
        SessionStatus::Running => write_line(&mut grid, &mut row, "→ working", &code),
        SessionStatus::Idle => write_line(&mut grid, &mut row, "· quiet", &dim),
        SessionStatus::Exited => write_line(
            &mut grid,
            &mut row,
            "[process exited]",
            &style(Some(theme::MUTED()), false),
        ),
        SessionStatus::Done | SessionStatus::Error | SessionStatus::Interrupted => {}
    }
    row += 1;
    let cursor_row = row;
    write_line(&mut grid, &mut row, "$ ", &dim);
    grid.set_cursor(
        cursor_row.min(rows.saturating_sub(1)),
        (cols.saturating_sub(1)).min(2),
    );
    grid
}

/// Applies stdin bytes to a demo transcript the way a real CLI would: text is
/// echoed, Enter starts a line, Backspace erases, and escape sequences are
/// swallowed (a demo transcript has no cursor addressing).
fn echo_input(grid: &mut TerminalGrid, bytes: &[u8]) {
    let (mut row, mut col) = grid
        .cursor
        .unwrap_or((grid.rows.saturating_sub(1), grid.cols.saturating_sub(1)));
    let plain = TerminalCell {
        text: String::new(),
        foreground: Some([0xe8, 0xee, 0xf5]),
        background: None,
        bold: false,
        italic: false,
        underline: false,
    };
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        match byte {
            0x1b => {
                // Skip the whole escape sequence: CSI (ESC [ … final) or two-byte.
                index += 1;
                if index < bytes.len() && bytes[index] == b'[' {
                    index += 1;
                    while index < bytes.len() && !(0x40..=0x7e).contains(&bytes[index]) {
                        index += 1;
                    }
                }
            }
            b'\r' | b'\n' => {
                col = 0;
                if row + 1 >= grid.rows {
                    scroll_up(grid);
                } else {
                    row += 1;
                }
            }
            0x7f | 0x08 => {
                if col > 0 {
                    col -= 1;
                    if let Some(cell) = grid.cell_mut(row, col) {
                        *cell = TerminalCell::default();
                    }
                }
            }
            0x03 => {
                let (next_row, next_col) = grid.write_segment(row, col, "^C", &plain);
                row = next_row;
                col = next_col;
            }
            0x20..=0x7e => {
                let (next_row, next_col) =
                    grid.write_segment(row, col, &(byte as char).to_string(), &plain);
                row = next_row;
                col = next_col;
            }
            _ => {}
        }
        index += 1;
    }
    grid.set_cursor(
        row.min(grid.rows.saturating_sub(1)),
        col.min(grid.cols.saturating_sub(1)),
    );
}

fn scroll_up(grid: &mut TerminalGrid) {
    let rows = grid.rows;
    let cols = grid.cols;
    for row in 1..rows {
        for col in 0..cols {
            if let Some(source) = grid.cell(row, col).cloned() {
                if let Some(target) = grid.cell_mut(row - 1, col) {
                    *target = source;
                }
            }
        }
    }
    for col in 0..cols {
        if let Some(cell) = grid.cell_mut(rows.saturating_sub(1), col) {
            *cell = TerminalCell::default();
        }
    }
}

fn write_line(grid: &mut TerminalGrid, row: &mut u16, text: &str, cell: &TerminalCell) {
    let (next_row, _) = grid.write_segment(*row, 0, text, cell);
    *row = next_row + 1;
}

/// Writes `prefix + text`, wrapping at word boundaries the way the agent CLIs
/// themselves wrap (a hard mid-word break reads as a rendering bug).
fn write_paragraph(
    grid: &mut TerminalGrid,
    row: &mut u16,
    prefix: &str,
    text: &str,
    prefix_cell: &TerminalCell,
    body_cell: &TerminalCell,
) {
    let indent = prefix.chars().count();
    let width = usize::from(grid.cols).saturating_sub(indent).max(1);
    let mut first = true;
    for chunk in wrap_words(text, width) {
        if *row >= grid.rows {
            return;
        }
        if first {
            let (next_row, next_col) = grid.write_segment(*row, 0, prefix, prefix_cell);
            let (next_row, _) = grid.write_segment(next_row, next_col, &chunk, body_cell);
            *row = next_row + 1;
            first = false;
        } else {
            let (next_row, _) = grid.write_segment(*row, indent as u16, &chunk, body_cell);
            *row = next_row + 1;
        }
    }
}

/// Greedy word wrap; words longer than `width` are hard-split.
fn wrap_words(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let mut word = word;
        while word.chars().count() > width {
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
            }
            let split = width.max(1);
            let head_len = word
                .char_indices()
                .nth(split)
                .map(|(index, _)| index)
                .unwrap_or(word.len());
            let (head, rest) = word.split_at(head_len);
            lines.push(head.to_string());
            word = rest;
        }
        if current.is_empty() {
            current.push_str(word);
        } else if current.chars().count() + 1 + word.chars().count() <= width {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(std::mem::take(&mut current));
            current.push_str(word);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn style(foreground: Option<eframe::egui::Color32>, bold: bool) -> TerminalCell {
    TerminalCell {
        text: String::new(),
        foreground: foreground.map(|color| [color.r(), color.g(), color.b()]),
        background: None,
        bold,
        italic: false,
        underline: false,
    }
}

fn seed_sessions() -> Vec<Session> {
    vec![
        Session {
            exit_code: None,
            read_only: false,
            transcript_hit: false,
            id: "s1".into(),
            agent: "claude".into(),
            project: "p1".into(),
            title: "Implement mission orchestration layer".into(),
            desc: "Building the mission scheduler and connecting task lifecycle events to the execution coordinator.".into(),
            status: SessionStatus::Running,
            branch: "feat/mission-engine".into(),
            elapsed: "12m 08s".into(),
            progress: 68,
            started: "Today, 04:58".into(),
            detail: "Mission scheduler module created and registered. Task lifecycle events are connected to the execution coordinator. Currently adding retry handling for interrupted mission steps.".into(),
            worktree: None,
                    profile: None,
        },
        Session {
            exit_code: None,
            read_only: false,
            transcript_hit: false,
            id: "s2".into(),
            agent: "codex".into(),
            project: "p1".into(),
            title: "Review platform architecture".into(),
            desc: "Found two design decisions that need approval before updating architecture notes.".into(),
            status: SessionStatus::Waiting,
            branch: "docs/architecture-v2".into(),
            elapsed: "18m 42s".into(),
            progress: 42,
            started: "Today, 04:51".into(),
            detail: "Architecture review is paused pending confirmation of the session ownership boundary and plugin adapter contract.".into(),
            worktree: None,
                    profile: None,
        },
        Session {
            exit_code: None,
            read_only: false,
            transcript_hit: false,
            id: "s3".into(),
            agent: "gemini".into(),
            project: "p1".into(),
            title: "Expand integration test coverage".into(),
            desc: "Adding tests for session recovery, process isolation and workspace restoration.".into(),
            status: SessionStatus::Running,
            branch: "test/session-recovery".into(),
            elapsed: "06m 19s".into(),
            progress: 31,
            started: "Today, 05:02".into(),
            detail: "Test plan covers crash recovery, layout restoration and isolated PTY process lifecycle.".into(),
            worktree: None,
                    profile: None,
        },
        Session {
            exit_code: None,
            read_only: false,
            transcript_hit: false,
            id: "s4".into(),
            agent: "aider".into(),
            project: "p1".into(),
            title: "Refine session persistence model".into(),
            desc: "Mapping persisted layout state to the session registry and checking migration behavior.".into(),
            status: SessionStatus::Running,
            branch: "feat/session-store".into(),
            elapsed: "24m 51s".into(),
            progress: 84,
            started: "Today, 04:42".into(),
            detail: "Session store schema has been updated. Migration compatibility checks are in progress.".into(),
            worktree: None,
                    profile: None,
        },
    ]
}

fn seed_activities() -> Vec<Activity> {
    vec![
        Activity {
            id: 1,
            kind: ActivityKind::Complete,
            agent: "Claude Code".into(),
            project: "opendace".into(),
            text: "updated mission-scheduler.ts".into(),
            time: "2 minutes ago".into(),
        },
        Activity {
            id: 2,
            kind: ActivityKind::Waiting,
            agent: "Codex CLI".into(),
            project: "opendace".into(),
            text: "is waiting for your approval".into(),
            time: "4 minutes ago".into(),
        },
        Activity {
            id: 3,
            kind: ActivityKind::Launch,
            agent: "Gemini CLI".into(),
            project: "opendace".into(),
            text: "started integration test coverage".into(),
            time: "6 minutes ago".into(),
        },
        Activity {
            id: 4,
            kind: ActivityKind::Restore,
            agent: "Aider".into(),
            project: "opendace".into(),
            text: "session restored after workspace launch".into(),
            time: "Today, 04:42".into(),
        },
        Activity {
            id: 5,
            kind: ActivityKind::Complete,
            agent: "Claude Code".into(),
            project: "ekklesia-saas".into(),
            text: "completed API schema inspection".into(),
            time: "Yesterday, 18:20".into(),
        },
    ]
}

/// The prototype's demo usage: static rows in the shape the live engine
/// reads from the agents' own files.
fn demo_usage() -> Vec<crate::engine::UsageRow> {
    vec![
        crate::engine::UsageRow {
            agent: "claude".into(),
            day: "2026-12-04".into(),
            input_tokens: 41_200,
            output_tokens: 9_450,
            cache_read_tokens: 318_000,
            cache_write_tokens: 54_000,
            cost: Some(1.84),
        },
        crate::engine::UsageRow {
            agent: "claude".into(),
            day: "2026-12-03".into(),
            input_tokens: 28_700,
            output_tokens: 6_120,
            cache_read_tokens: 204_000,
            cache_write_tokens: 31_500,
            cost: Some(1.12),
        },
        crate::engine::UsageRow {
            agent: "codex".into(),
            day: "2026-12-04".into(),
            input_tokens: 12_400,
            output_tokens: 3_300,
            cache_read_tokens: 88_000,
            cache_write_tokens: 12_000,
            cost: None,
        },
    ]
}

fn seed_profiles() -> Vec<Profile> {
    vec![
        Profile {
            agent_missing: false,
            agent: "claude".into(),
            project_override: None,
            id: "default".into(),
            name: "Default".into(),
            desc: "Standard interactive session with inherited environment.".into(),
            shell: "Default shell".into(),
            worktree: false,
            readonly: false,
            variables: Vec::new(),
        },
        Profile {
            agent_missing: false,
            agent: "codex".into(),
            project_override: None,
            id: "planning".into(),
            name: "Planning & review".into(),
            desc: "Read-first workflow for architecture, planning and code review.".into(),
            shell: "Default shell".into(),
            worktree: false,
            readonly: true,
            variables: Vec::new(),
        },
        Profile {
            agent_missing: false,
            agent: "claude".into(),
            project_override: Some("~/work/ekklesia".into()),
            id: "implementation".into(),
            name: "Implementation".into(),
            desc: "Development profile with isolated worktree enabled.".into(),
            shell: "Default shell".into(),
            worktree: true,
            readonly: false,
            variables: Vec::new(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn team_config_commands_are_refused_in_the_prototype() {
        let mut engine = MockEngine::default();
        assert!(matches!(
            engine.dispatch(Command::ExportTeamConfig).as_slice(),
            [EngineEvent::Error(_)]
        ));
        assert!(matches!(
            engine
                .dispatch(Command::ImportTeamConfig {
                    path: "x.toml".into()
                })
                .as_slice(),
            [EngineEvent::Error(_)]
        ));
    }

    #[test]
    fn transcript_export_is_refused_in_the_prototype() {
        let mut engine = MockEngine::default();
        let events = engine.dispatch(Command::ExportTranscript { id: "s1".into() });
        assert!(matches!(events.as_slice(), [EngineEvent::Error(_)]));
    }

    #[test]
    fn launch_prepends_a_running_session_and_emits_its_id() {
        let mut engine = MockEngine::new();
        let before = engine.sessions.len();
        let events = engine.dispatch(Command::Launch {
            agent: "claude".into(),
            project: "p1".into(),
            profile: "default".into(),
            label: "Fix parser bug".into(),
        });
        assert_eq!(engine.sessions.len(), before + 1);
        let session = &engine.sessions[0];
        assert_eq!(session.title, "Fix parser bug");
        assert_eq!(session.branch, "work/fix-parser-bug");
        assert_eq!(session.status, SessionStatus::Running);
        assert_eq!(session.progress, 2);
        assert!(events.contains(&EngineEvent::SessionCreated(session.id.clone())));
        assert_eq!(engine.activities[0].kind, ActivityKind::Launch);
        assert_eq!(
            events.last(),
            Some(&EngineEvent::Toast(
                "Session created in prototype state.".into()
            ))
        );
    }

    #[test]
    fn launch_rejects_an_unknown_agent_or_project() {
        let mut engine = MockEngine::new();
        let before = engine.sessions.len();
        let events = engine.dispatch(Command::Launch {
            agent: "does-not-exist".into(),
            project: "p1".into(),
            profile: "default".into(),
            label: String::new(),
        });
        assert_eq!(engine.sessions.len(), before);
        assert_eq!(
            events,
            vec![EngineEvent::Error(
                "Choose an installed agent and project.".into()
            )]
        );
    }

    #[test]
    fn an_empty_label_falls_back_to_the_agent_name() {
        let mut engine = MockEngine::new();
        engine.dispatch(Command::Launch {
            agent: "codex".into(),
            project: "p1".into(),
            profile: "default".into(),
            label: "   ".into(),
        });
        assert_eq!(engine.sessions[0].title, "New Codex CLI session");
    }

    #[test]
    fn stop_and_restart_flip_status_and_progress() {
        let mut engine = MockEngine::new();
        engine.dispatch(Command::StopSession { id: "s1".into() });
        let stopped = engine.sessions.iter().find(|s| s.id == "s1").unwrap();
        assert_eq!(stopped.status, SessionStatus::Exited);
        assert_eq!(stopped.progress, 100);
        engine.dispatch(Command::RestartSession { id: "s1".into() });
        let restarted = engine.sessions.iter().find(|s| s.id == "s1").unwrap();
        assert_eq!(restarted.status, SessionStatus::Running);
        assert_eq!(restarted.progress, 2);
        // stopping again is allowed, and stopping an inactive session is a no-op
        engine.dispatch(Command::StopSession { id: "s1".into() });
        assert_eq!(
            engine
                .sessions
                .iter()
                .find(|s| s.id == "s1")
                .unwrap()
                .status,
            SessionStatus::Exited
        );
        assert!(engine
            .dispatch(Command::StopSession { id: "s1".into() })
            .is_empty());
    }

    #[test]
    fn settings_toggle_and_reset_restore_defaults() {
        let mut engine = MockEngine::new();
        engine.dispatch(Command::SetSetting {
            key: "notifications".into(),
            value: false,
        });
        assert!(!engine.snapshot().settings.notifications);
        // The prototype key still works; the camelCase one is the real name.
        engine.dispatch(Command::SetSetting {
            key: "sounds".into(),
            value: true,
        });
        assert!(engine.snapshot().settings.desktop_notifications);
        engine.dispatch(Command::SetSetting {
            key: "desktopNotifications".into(),
            value: false,
        });
        assert!(!engine.snapshot().settings.desktop_notifications);
        engine.dispatch(Command::ResetSettings);
        let settings = engine.snapshot().settings;
        assert!(settings.notifications);
        assert!(!settings.desktop_notifications);
    }

    #[test]
    fn prototype_agents_can_be_renamed_and_sessions_follow() {
        let mut engine = MockEngine::new();
        let original = engine.snapshot().agents[0].id.clone();
        // Put a session on the agent so the rename has something to carry.
        let project = engine.snapshot().projects[0].id.clone();
        engine.dispatch(Command::Launch {
            agent: original.clone(),
            project,
            profile: String::new(),
            label: "before rename".into(),
        });
        // The prototype seeds demo sessions on other agents; only ours must follow.
        assert!(
            engine
                .snapshot()
                .sessions
                .iter()
                .find(|session| session.title == "before rename")
                .is_some_and(|session| session.agent == original),
            "the launched session is not on {original}"
        );

        let taken = engine.dispatch(Command::RenameAgent {
            id: original.clone(),
            new_id: engine
                .snapshot()
                .agents
                .get(1)
                .map(|a| a.id.clone())
                .unwrap(),
        });
        assert!(
            matches!(taken.as_slice(), [EngineEvent::Error(_)]),
            "{taken:?}"
        );

        let events = engine.dispatch(Command::RenameAgent {
            id: original.clone(),
            new_id: "renamed-probe".into(),
        });
        assert!(
            matches!(events.as_slice(), [EngineEvent::Toast(_)]),
            "{events:?}"
        );
        assert!(engine
            .snapshot()
            .agents
            .iter()
            .any(|agent| agent.id == "renamed-probe"));
        assert!(!engine
            .snapshot()
            .agents
            .iter()
            .any(|agent| agent.id == original));
        assert!(
            engine
                .snapshot()
                .sessions
                .iter()
                .find(|session| session.title == "before rename")
                .is_some_and(|session| session.agent == "renamed-probe"),
            "the session did not follow the rename"
        );

        // Unknown agent, empty id, unchanged id.
        assert!(matches!(
            engine
                .dispatch(Command::RenameAgent {
                    id: "missing".into(),
                    new_id: "x".into()
                })
                .as_slice(),
            [EngineEvent::Error(_)]
        ));
        assert!(matches!(
            engine
                .dispatch(Command::RenameAgent {
                    id: "renamed-probe".into(),
                    new_id: "  ".into()
                })
                .as_slice(),
            [EngineEvent::Error(_)]
        ));
        assert!(matches!(
            engine
                .dispatch(Command::RenameAgent {
                    id: "renamed-probe".into(),
                    new_id: "renamed-probe".into()
                })
                .as_slice(),
            [EngineEvent::Toast(_)]
        ));
    }

    #[test]
    fn prototype_profiles_accept_declared_variables_and_values() {
        let mut engine = MockEngine::new();
        let profile = engine.snapshot().profiles[0].id.clone();
        assert!(engine.snapshot().profiles[0].variables.is_empty());

        let declared = engine.dispatch(Command::AddProfileVariable {
            profile: profile.clone(),
            name: "anthropic_api_key".into(),
        });
        assert!(
            matches!(declared.as_slice(), [EngineEvent::Toast(_)]),
            "{declared:?}"
        );
        let variables = engine.snapshot().profiles[0].variables.clone();
        assert_eq!(variables[0].name, "ANTHROPIC_API_KEY");
        assert!(!variables[0].has_value);

        let empty = engine.dispatch(Command::SetProfileSecret {
            profile: profile.clone(),
            secret: variables[0].secret.clone(),
            value: String::new(),
        });
        assert!(
            matches!(empty.as_slice(), [EngineEvent::Error(_)]),
            "{empty:?}"
        );

        engine.dispatch(Command::SetProfileSecret {
            profile: profile.clone(),
            secret: variables[0].secret.clone(),
            value: "sk-prototype".into(),
        });
        assert!(engine.snapshot().profiles[0].variables[0].has_value);

        engine.dispatch(Command::RemoveProfileVariable {
            profile,
            secret: variables[0].secret.clone(),
        });
        assert!(engine.snapshot().profiles[0].variables.is_empty());
    }

    #[test]
    fn generated_ids_never_collide_with_seeded_ones() {
        let mut engine = MockEngine::new();
        let seeded = engine.projects.len() + engine.sessions.len();
        engine.dispatch(Command::AddProject {
            name: "collision-probe".into(),
            path: "~/work/probe".into(),
            branch: String::new(),
        });
        engine.dispatch(Command::Launch {
            agent: "claude".into(),
            project: "p1".into(),
            profile: "default".into(),
            label: "probe".into(),
        });
        let ids = engine
            .projects
            .iter()
            .map(|project| project.id.clone())
            .chain(engine.sessions.iter().map(|session| session.id.clone()))
            .collect::<Vec<_>>();
        assert_eq!(ids.len(), seeded + 2);
        let mut unique = ids.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(ids.len(), unique.len(), "duplicate ids: {ids:?}");
    }

    #[test]
    fn add_project_emits_its_id_and_pins_it() {
        let mut engine = MockEngine::new();
        let events = engine.dispatch(Command::AddProject {
            name: "  new-repo  ".into(),
            path: "~/work/new".into(),
            branch: String::new(),
        });
        let created = engine.projects.last().unwrap();
        assert_eq!(created.name, "new-repo");
        assert_eq!(created.branch, "main");
        assert!(created.pinned);
        assert!(events.contains(&EngineEvent::ProjectCreated(created.id.clone())));
        // validation keeps the mock data untouched
        let before = engine.projects.len();
        let rejected = engine.dispatch(Command::AddProject {
            name: String::new(),
            path: "~/work/new".into(),
            branch: String::new(),
        });
        assert_eq!(engine.projects.len(), before);
        assert_eq!(
            rejected,
            vec![EngineEvent::Error(
                "Project name and folder path are required.".into()
            )]
        );
    }

    #[test]
    fn broadcast_requires_prompt_text() {
        let mut engine = MockEngine::new();
        let before = engine.activities.len();
        assert_eq!(
            engine.dispatch(Command::Broadcast {
                text: "   ".into(),
                targets: Vec::new(),
            }),
            vec![EngineEvent::Error(
                "Enter a prompt before broadcasting.".into()
            )]
        );
        assert_eq!(engine.activities.len(), before);
        engine.dispatch(Command::Broadcast {
            text: "run the tests".into(),
            targets: Vec::new(),
        });
        assert_eq!(engine.activities.len(), before + 1);
        assert_eq!(engine.activities[0].agent, "Broadcast");
    }

    #[test]
    fn snapshot_reflects_engine_state_and_never_leaks_ids() {
        let mut engine = MockEngine::new();
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.projects.len(), 3);
        assert_eq!(snapshot.agents.len(), 5);
        assert_eq!(snapshot.sessions.len(), 4);
        assert_eq!(snapshot.active_count(), 4);
        assert_eq!(snapshot.available_agent_count(), 4);
        engine.dispatch(Command::SetAgentEnabled {
            id: "aider".into(),
            enabled: false,
        });
        assert_eq!(engine.snapshot().available_agent_count(), 3);
        // the snapshot is a projection: mutating it cannot touch engine state
        let mut copy = engine.snapshot();
        copy.projects.clear();
        assert_eq!(engine.projects.len(), 3);
    }

    fn transcript(engine: &MockEngine, id: &str) -> String {
        let grid = engine.snapshot().terminal(id).expect("grid").clone();
        (0..grid.rows)
            .map(|row| grid.row_text(row))
            .collect::<Vec<_>>()
            .join(
                "
",
            )
    }

    #[test]
    fn transcripts_describe_their_own_session() {
        let engine = MockEngine::new();
        let claude = transcript(&engine, "s1");
        assert!(
            claude.contains("Implement mission orchestration layer"),
            "{claude}"
        );
        assert!(claude.contains("feat/mission-engine"), "{claude}");
        assert!(claude.contains("→ working"), "{claude}");
        assert!(claude.contains("$ claude"), "{claude}");

        let waiting = transcript(&engine, "s2");
        assert!(waiting.contains("? Approve"), "{waiting}");
    }

    #[test]
    fn transcripts_wrap_at_word_boundaries() {
        let engine = MockEngine::new();
        let wide = transcript(&engine, "s2");
        let narrow = engine.snapshot().terminal("s2").cloned().expect("grid");
        assert_eq!((narrow.rows, narrow.cols), DEFAULT_TERMINAL);
        for row in 0..narrow.rows {
            assert!(
                narrow.row_text(row).chars().count() <= usize::from(narrow.cols),
                "row {row} overflows"
            );
        }
        assert!(wide.contains("architecture"), "{wide}");
    }

    #[test]
    fn resize_terminal_relays_out_and_reports_change() {
        let mut engine = MockEngine::new();
        assert!(engine.resize_terminal("s1", 10, 40));
        let grid = engine.snapshot().terminal("s1").cloned().expect("grid");
        assert_eq!((grid.rows, grid.cols), (10, 40));
        // the same size again is a no-op, so per-frame calls stay cheap
        assert!(!engine.resize_terminal("s1", 10, 40));
        // unknown sessions and degenerate sizes are ignored
        assert!(!engine.resize_terminal("nope", 10, 40));
        assert!(!engine.resize_terminal("s1", 0, 40));
    }

    #[test]
    fn launch_and_stop_update_the_transcript() {
        let mut engine = MockEngine::new();
        let events = engine.dispatch(Command::Launch {
            agent: "claude".into(),
            project: "p1".into(),
            profile: "default".into(),
            label: "Wire the terminal".into(),
        });
        let EngineEvent::SessionCreated(id) = &events[0] else {
            panic!("expected a created session");
        };
        let id = id.clone();
        assert!(transcript(&engine, &id).contains("Wire the terminal"));
        engine.dispatch(Command::StopSession { id: id.clone() });
        assert!(transcript(&engine, &id).contains("[process exited]"));
    }

    #[test]
    fn word_wrap_keeps_words_whole_and_respects_width() {
        assert_eq!(
            wrap_words("the quick brown fox jumps", 10),
            vec!["the quick", "brown fox", "jumps"]
        );
        assert_eq!(wrap_words("abcdefghij", 4), vec!["abcd", "efgh", "ij"]);
        assert!(wrap_words("", 8).is_empty());
        for line in wrap_words("alpha beta gamma delta epsilon", 9) {
            assert!(line.chars().count() <= 9, "{line}");
        }
    }
}
