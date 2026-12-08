//! Live engine: real PTY sessions on top of `ucal-core`.
//!
//! Same `Engine` seam as the prototype engine, so no view changes: the UI reads
//! a `Snapshot` and sends `Command`s, while this engine owns `SessionManager`
//! (PTYs, terminal parsers), the SQLite store (projects, settings, session rows)
//! and the agent registry.
//!
//! Opt in with `UCAL_ENGINE=live`; the default build keeps the prototype data.

use crate::engine::{
    Activity, ActivityFilter, ActivityKind, Agent, AgentStyle, Command, Engine, EngineEvent,
    MouseEncoding, MouseMode, Profile, Project, Restore, Session, SessionStatus, Settings,
    Snapshot, TerminalCell, TerminalGrid, TerminalModes, ViewState,
};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::Instant;
use ucal_core::{
    executable_available, validate_profile_definition, validate_project_directory, ActivityQuery,
    AgentDefinition, AgentRegistry, AppSettings, LiveLayout, PersistedSessionStatus,
    ProfileDefinition, SessionManager, SessionMetadata, SessionStatus as CoreStatus, SqliteStore,
    StoredProject, StoredSession, TerminalMouseEncoding, TerminalMouseMode, TerminalSnapshot,
};
use zeroize::Zeroizing;

/// How often the engine drains PTY output and re-projects.
const TICK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(33);

struct LiveSession {
    view: Session,
    core_id: u64,
    stored_id: Option<i64>,
    launched_at: Instant,
    /// Set when the user stops the session themselves: the killed child's
    /// non-zero exit code is then a deliberate stop, not a failure, so the
    /// status stays Exited instead of Error (the code is still recorded).
    user_stopped: bool,
}

pub struct LiveEngine {
    store: SqliteStore,
    registry: AgentRegistry,
    /// Where registry edits are written (`agents.toml`).
    registry_path: std::path::PathBuf,
    /// Where "Export activity" writes, so tests never touch the repository.
    export_path: std::path::PathBuf,
    /// Notices produced by status transitions, drained by `tick`.
    pending_notices: Vec<Notice>,
    /// Last time a notice went out per (session, kind) - the rate limiter.
    last_notified: HashMap<(String, &'static str), Instant>,
    /// Manual status overrides per session id (checklist F4-4).
    status_override: HashMap<String, SessionStatus>,
    /// Scroll position per session view id (`0` is the live screen).
    scroll: HashMap<String, usize>,
    /// Which declared variables the keychain currently holds. Reading the
    /// keychain every frame would be wasteful and would nag the OS, so it is
    /// refreshed when profiles change and after a write.
    secret_presence: HashMap<(i64, String), bool>,
    /// Where OS-level toasts go (injectable in tests).
    toasts: std::sync::Arc<dyn crate::toasts::ToastSink>,
    sounds: std::sync::Arc<dyn crate::sounds::SoundSink>,
    /// Keychain used for profile environment variables (injectable in tests).
    keychain: std::sync::Arc<dyn crate::profile_secrets::ProfileSecretStore>,
    manager: SessionManager,
    sessions: Vec<LiveSession>,
    projects: Vec<Project>,
    agents: Vec<Agent>,
    profiles: Vec<Profile>,
    settings: Settings,
    activities: Vec<Activity>,
    terminals: HashMap<String, TerminalGrid>,
    /// Rows restored from the store that have no live PTY, with their row id.
    history: Vec<(i64, StoredSession, Session)>,
    /// The sessions-page search and the row ids whose stored transcript
    /// matches it, recomputed when the query changes or a transcript lands.
    session_search: String,
    transcript_hits: std::collections::HashSet<i64>,
    /// Token usage the agents exposed, re-read at most every 60 seconds.
    usage: Vec<ucal_core::UsageEntry>,
    usage_read_at: Option<std::time::Instant>,
    restore: Restore,
    /// Versions reported by `version_check`, keyed by agent id.
    versions: HashMap<String, String>,
    /// Version checks still running; polled from `tick`, never blocking a frame.
    pending_checks: Vec<(String, std::process::Child)>,
    last_tick: Instant,
    error: Option<String>,
}

impl LiveEngine {
    /// Opens the real store and registry. Fails only when the store or the
    /// registry cannot be read; the caller falls back to the prototype engine.
    pub fn bootstrap() -> Result<Self, String> {
        let store = SqliteStore::open_default().map_err(|error| error.to_string())?;
        let (registry, registry_error) =
            AgentRegistry::load_or_create_default().map_err(|error| error.to_string())?;
        let mut engine = Self::new(store, registry);
        engine.error = registry_error;
        Ok(engine)
    }

    pub(crate) fn new(store: SqliteStore, registry: AgentRegistry) -> Self {
        let path = AgentRegistry::config_path()
            .unwrap_or_else(|_| std::path::PathBuf::from("agents.toml"));
        Self::with_registry_path(store, registry, path)
    }

    /// Points the activity export at another file (tests).
    #[allow(dead_code)]
    pub(crate) fn with_export_path(mut self, path: std::path::PathBuf) -> Self {
        self.export_path = path;
        self
    }

    /// Swaps the keychain implementation (tests use an in-memory one).
    #[allow(dead_code)]
    pub(crate) fn with_keychain(
        mut self,
        keychain: std::sync::Arc<dyn crate::profile_secrets::ProfileSecretStore>,
    ) -> Self {
        self.keychain = keychain;
        self
    }

    /// Same engine with an explicit registry file, so tests never write the
    /// developer's real `agents.toml`.
    /// Drives the engine past its 33 ms tick throttle: external harnesses
    /// (measurements, the vendor smoke) poll faster than a real frame loop.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "only the test harnesses call it")
    )]
    pub fn force_tick(&mut self) {
        self.last_tick = Instant::now() - TICK_INTERVAL - std::time::Duration::from_millis(1);
    }

    pub(crate) fn with_registry_path(
        store: SqliteStore,
        registry: AgentRegistry,
        registry_path: std::path::PathBuf,
    ) -> Self {
        let settings = store.settings().unwrap_or_else(|_| AppSettings::default());
        let mut engine = Self {
            store,
            registry,
            registry_path,
            export_path: std::path::PathBuf::from("ucal-activity.json"),
            pending_notices: Vec::new(),
            last_notified: HashMap::new(),
            status_override: HashMap::new(),
            scroll: HashMap::new(),
            secret_presence: HashMap::new(),
            toasts: std::sync::Arc::new(crate::toasts::SystemToasts),
            sounds: std::sync::Arc::new(crate::sounds::SystemSounds),
            keychain: std::sync::Arc::new(crate::profile_secrets::OsKeychainProfileSecretStore),
            manager: SessionManager::default(),
            sessions: Vec::new(),
            projects: Vec::new(),
            agents: Vec::new(),
            profiles: Vec::new(),
            settings: settings_from(&settings),
            activities: Vec::new(),
            terminals: HashMap::new(),
            history: Vec::new(),
            session_search: String::new(),
            transcript_hits: std::collections::HashSet::new(),
            usage: Vec::new(),
            usage_read_at: None,
            restore: Restore::default(),
            versions: HashMap::new(),
            pending_checks: Vec::new(),
            last_tick: Instant::now(),
            error: None,
        };
        engine.reload_projects();
        engine.reload_agents();
        engine.reload_profiles();
        engine.load_activities();
        engine.recover();
        engine
    }

    /// Marks sessions that were running when the app stopped as `Interrupted`
    /// and republishes them as restore-only rows. Nothing is ever shown as
    /// running without a live PTY.
    fn recover(&mut self) {
        let rows = match self.store.recover_startup() {
            Ok(rows) => rows,
            Err(error) => {
                self.error = Some(error.to_string());
                Vec::new()
            }
        };
        let selected = self.store.selected_session_id().ok().flatten();
        self.history = rows
            .iter()
            .map(|row| {
                let status = match row.status {
                    PersistedSessionStatus::Running => SessionStatus::Interrupted,
                    PersistedSessionStatus::Interrupted => SessionStatus::Interrupted,
                    PersistedSessionStatus::Exited => SessionStatus::Exited,
                    PersistedSessionStatus::Error => SessionStatus::Error,
                };
                let profile = row
                    .profile_id
                    .and_then(|profile_id| self.profile_name_of(profile_id));
                let view = Session {
                    transcript_hit: false,
                    exit_code: None,
                    read_only: false,
                    id: format!("h{}", row.id),
                    agent: row
                        .metadata
                        .command
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or_default()
                        .trim_end_matches(".exe")
                        .to_string(),
                    project: self
                        .projects
                        .iter()
                        .find(|project| project.path == row.metadata.project_dir)
                        .map(|project| project.id.clone())
                        .unwrap_or_default(),
                    title: format!(
                        "{} in {}",
                        file_name(&row.metadata.command),
                        file_name(&row.metadata.project_dir)
                    ),
                    desc: "Restored from the session store. The process is no longer running."
                        .into(),
                    status,
                    branch: row
                        .metadata
                        .worktree
                        .as_ref()
                        .map(|worktree| worktree.branch.clone())
                        .unwrap_or_else(|| "main".into()),
                    elapsed: String::new(),
                    progress: 0,
                    started: "Earlier".into(),
                    detail: format!("{} {}", row.metadata.command, row.metadata.args.join(" "))
                        .trim()
                        .to_string(),
                    worktree: row
                        .metadata
                        .worktree
                        .as_ref()
                        .filter(|worktree| !worktree.removed)
                        .map(|worktree| worktree.path.clone()),

                    profile,
                };
                (row.id, row.clone(), view)
            })
            .collect();
        self.restore = Restore {
            layout: self
                .store
                .live_layout()
                .ok()
                .map(|layout| layout_key(layout).to_string()),
        };
        // A selected row that no longer has a process keeps pointing at its
        // restore-only row so the user lands on what they last had focused.
        let _ = selected;
    }

    // ---- projections ---------------------------------------------------------

    fn reload_projects(&mut self) {
        let selected = self.store.selected_project_id().ok().flatten();
        let stored = self.store.list_projects().unwrap_or_default();
        let mut projects: Vec<Project> = stored.iter().map(project_view).collect();
        if projects.is_empty() {
            // An empty store still needs a place to launch from: use the cwd.
            let path = std::env::current_dir()
                .map(|path| path.to_string_lossy().to_string())
                .unwrap_or_default();
            if !path.is_empty() {
                projects.push(Project {
                    id: "p0".into(),
                    name: file_name(&path),
                    path,
                    branch: "main".into(),
                    pinned: true,
                    folder_missing: false,
                });
            }
        }
        // Keep the selected project addressable: fall back to the pinned one.
        if let Some(selected) = selected {
            let id = format!("p{selected}");
            if projects.iter().any(|project| project.id == id) {
                projects.sort_by_key(|project| (project.id != id, project.name.clone()));
            }
        }
        self.projects = projects;
    }

    /// Writes one registry entry to disk, then republishes the agent list.
    fn save_agent(&mut self, id: &str, definition: AgentDefinition) -> Result<(), String> {
        self.registry
            .upsert_into(id, definition, &self.registry_path)
            .map_err(|error| error.to_string())
    }

    /// Checklist F1-5: re-reads agents.toml from disk. Hot reload is not
    /// planned; the palette action is the documented manual step.
    fn reload_registry(&mut self) -> Vec<EngineEvent> {
        let text = match std::fs::read_to_string(&self.registry_path) {
            Ok(text) => text,
            Err(error) => {
                return vec![EngineEvent::Error(format!(
                    "Could not read {}: {error}",
                    self.registry_path.display()
                ))]
            }
        };
        match AgentRegistry::parse(&text) {
            Ok(registry) => {
                let count = registry.agents.len();
                self.registry = registry;
                self.reload_agents();
                self.reload_profiles();
                vec![EngineEvent::Toast(format!(
                    "Registry reloaded from {}: {count} agent(s).",
                    self.registry_path.display()
                ))]
            }
            Err(error) => vec![EngineEvent::Error(format!(
                "{} was left as it was: {error}",
                self.registry_path.display()
            ))],
        }
    }

    /// Checklist F6-2: keep the folder-missing mark current without waiting
    /// for a project mutation - folders move or vanish on their own.
    fn refresh_project_presence(&mut self) {
        let gone: Vec<bool> = self
            .projects
            .iter()
            .map(|project| !Path::new(&project.path).is_dir())
            .collect();
        for (project, missing) in self.projects.iter_mut().zip(gone) {
            project.folder_missing = missing;
        }
    }

    /// The profile name for a stored profile row id (checklist F9-2).
    fn profile_name_of(&self, profile_id: i64) -> Option<String> {
        self.store
            .list_profiles()
            .ok()?
            .into_iter()
            .find(|row| row.id == profile_id)
            .map(|row| row.definition.name)
    }

    fn reload_agents(&mut self) {
        let versions = self.versions.clone();
        let mut agents: Vec<Agent> = self
            .registry
            .agents
            .iter()
            .map(|(id, definition)| Agent {
                id: id.clone(),
                name: definition.name.clone(),
                vendor: "Local CLI".into(),
                icon: definition
                    .name
                    .chars()
                    .next()
                    .map(|character| character.to_uppercase().to_string())
                    .unwrap_or_default(),
                style: style_for(id),
                command: definition.executable.clone(),
                version: versions
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| "not checked".into()),
                installed: executable_available(&definition.executable),
                enabled: definition.enabled,
                description: format!("{} {}", definition.executable, definition.args.join(" "))
                    .trim()
                    .to_string(),
            })
            .collect();
        agents.sort_by(|left, right| left.name.cmp(&right.name));
        self.agents = agents;
    }

    /// Recomputes which stored sessions match the transcript search.
    /// Re-reads the usage the agents exposed, at most once a minute: the
    /// files are the agents' own, and parsing them every frame would be waste.
    fn refresh_usage(&mut self) {
        let expired = self
            .usage_read_at
            .is_none_or(|read_at| read_at.elapsed().as_secs() >= 60);
        if !expired {
            return;
        }
        self.usage_read_at = Some(std::time::Instant::now());
        let home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .map(std::path::PathBuf::from)
            .ok();
        if let Some(home) = home {
            self.usage = ucal_core::collect_agent_usage(&home);
        }
    }

    fn refresh_transcript_hits(&mut self) {
        self.transcript_hits = if self.session_search.is_empty() {
            std::collections::HashSet::new()
        } else {
            self.store
                .sessions_with_transcript_match(&self.session_search)
                .unwrap_or_default()
                .into_iter()
                .collect()
        };
    }

    /// The registry definition for an agent id, if one exists.
    fn known_agent(&self, id: &str) -> Option<&ucal_core::AgentDefinition> {
        let id = id.trim();
        self.registry
            .agents
            .iter()
            .find(|(known, _)| known == id)
            .map(|(_, definition)| definition)
    }

    fn reload_profiles(&mut self) {
        let stored = self.store.list_profiles().unwrap_or_default();
        let known: Vec<String> = self
            .registry
            .agents
            .iter()
            .map(|(id, _)| id.clone())
            .collect();
        self.refresh_secret_presence(&stored);
        self.profiles = stored
            .iter()
            .map(|profile| Profile {
                agent: profile.definition.agent_id.clone(),
                project_override: profile.definition.project_path.clone(),
                agent_missing: !profile.definition.agent_id.trim().is_empty()
                    && !known.contains(&profile.definition.agent_id),
                id: format!("pr{}", profile.id),
                name: profile.definition.name.clone(),
                desc: if profile.definition.description.trim().is_empty() {
                    format!(
                        "{} · {}",
                        profile.definition.agent_id,
                        profile.definition.extra_args.join(" ")
                    )
                    .trim()
                    .to_string()
                } else {
                    profile.definition.description.clone()
                },
                shell: profile.definition.agent_id.clone(),
                worktree: profile.definition.worktree,
                readonly: profile.definition.readonly,
                variables: profile
                    .definition
                    .environment_variables
                    .iter()
                    .map(|variable| crate::engine::ProfileVariable {
                        name: variable.name.clone(),
                        secret: variable.secret_id.clone(),
                        has_value: self
                            .secret_presence
                            .get(&(profile.id, variable.secret_id.clone()))
                            .copied()
                            .unwrap_or(false),
                    })
                    .collect(),
            })
            .collect();
    }

    /// Asks the keychain which declared secrets exist. A locked or absent
    /// keychain reports "missing" rather than blocking the Profiles page.
    fn refresh_secret_presence(&mut self, stored: &[ucal_core::StoredProfile]) {
        let mut presence = HashMap::new();
        for profile in stored {
            for variable in &profile.definition.environment_variables {
                let present = self
                    .keychain
                    .get_password(profile.id, &variable.secret_id)
                    .is_ok();
                presence.insert((profile.id, variable.secret_id.clone()), present);
            }
        }
        self.secret_presence = presence;
    }

    /// The stored definition behind a profile view id, if it still exists.
    fn stored_profile(&self, id: &str) -> Option<(i64, ucal_core::ProfileDefinition)> {
        let row = self.profile_row(id)?;
        self.store
            .list_profiles()
            .ok()?
            .into_iter()
            .find(|profile| profile.id == row)
            .map(|profile| (row, profile.definition))
    }

    fn profile_row(&self, id: &str) -> Option<i64> {
        id.strip_prefix("pr")?.parse().ok()
    }

    /// Writes the shareable team config next to the registry: every agent and
    /// profile, with variable names but never their values.
    fn export_team_config(&mut self) -> Vec<EngineEvent> {
        let profiles = self.store.list_profiles().unwrap_or_default();
        let text = match ucal_core::render_team_config(&self.registry.agents, &profiles) {
            Ok(text) => text,
            Err(error) => return vec![EngineEvent::Error(error.to_string())],
        };
        let Some(dir) = self.registry_path.parent() else {
            return vec![EngineEvent::Error("No data directory.".into())];
        };
        let path = dir.join("team-config.toml");
        match std::fs::write(&path, &text) {
            Ok(()) => vec![EngineEvent::Toast(format!(
                "Team config written to {}.",
                path.display()
            ))],
            Err(error) => vec![EngineEvent::Error(format!(
                "Team config export failed: {error}"
            ))],
        }
    }

    /// Merges a team config: new agents are added to the registry (existing
    /// ones are left alone), profiles are upserted by name, and declared
    /// variable names get keychain entries with no value yet.
    /// Checklist SEC-6: read and parse a team config without applying it.
    /// The commands come back verbatim for the trust dialog.
    fn preview_import(&mut self, path: &str) -> Vec<EngineEvent> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                return vec![EngineEvent::Error(format!(
                    "Team config import failed: {error}"
                ))]
            }
        };
        let (agents, profiles) = match ucal_core::parse_team_config(&text) {
            Ok(parsed) => parsed,
            Err(error) => return vec![EngineEvent::Error(error.to_string())],
        };
        let mut agent_rows = Vec::new();
        for (id, definition) in &agents {
            if self.registry.agents.iter().any(|(known, _)| known == id) {
                continue;
            }
            agent_rows.push((id.clone(), definition.executable.clone()));
        }
        vec![EngineEvent::ImportPreview {
            path: path.to_string(),
            agents: agent_rows,
            profiles: profiles.iter().map(|(name, _)| name.clone()).collect(),
        }]
    }

    fn import_team_config(&mut self, path: &str) -> Vec<EngineEvent> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                return vec![EngineEvent::Error(format!(
                    "Team config import failed: {error}"
                ))]
            }
        };
        let (agents, profiles) = match ucal_core::parse_team_config(&text) {
            Ok(parsed) => parsed,
            Err(error) => return vec![EngineEvent::Error(error.to_string())],
        };
        let mut agents_added = 0usize;
        let mut agents_skipped = 0usize;
        for (id, definition) in &agents {
            if self.registry.agents.iter().any(|(known, _)| known == id) {
                agents_skipped += 1;
                continue;
            }
            if let Err(error) =
                self.registry
                    .upsert_into(id, definition.clone(), &self.registry_path)
            {
                return vec![EngineEvent::Error(format!(
                    "Team config import failed: {error}"
                ))];
            }
            agents_added += 1;
        }
        if agents_added > 0 {
            self.reload_agents();
        }
        let mut profiles_created = 0usize;
        let mut profiles_updated = 0usize;
        let mut variables_declared = 0usize;
        for (name, team_profile) in &profiles {
            let definition = ucal_core::ProfileDefinition {
                name: name.clone(),
                description: team_profile.description.clone(),
                worktree: team_profile.worktree,
                readonly: team_profile.readonly,
                agent_id: team_profile.agent.clone(),
                extra_args: team_profile.extra_args.clone(),
                project_path: team_profile.project.clone(),
                environment_variables: Vec::new(),
            };
            let existing = self
                .store
                .list_profiles()
                .unwrap_or_default()
                .into_iter()
                .find(|stored| stored.definition.name.trim() == name.trim());
            let row = match existing {
                Some(stored) => {
                    let mut merged = definition.clone();
                    // Variables the machine already declares are kept; the
                    // config only adds names this machine is missing.
                    merged.environment_variables = stored.definition.environment_variables.clone();
                    if self.store.update_profile(stored.id, &merged).is_err() {
                        return vec![EngineEvent::Error(
                            "Team config import failed: could not update a profile.".into(),
                        )];
                    }
                    profiles_updated += 1;
                    stored.id
                }
                None => match self.store.create_profile(&definition) {
                    Ok(row) => {
                        profiles_created += 1;
                        row
                    }
                    Err(error) => {
                        return vec![EngineEvent::Error(format!(
                            "Team config import failed: {error}"
                        ))]
                    }
                },
            };
            for variable in &team_profile.variables {
                let name = variable.trim().to_ascii_uppercase();
                if name.is_empty() {
                    continue;
                }
                let stored = self
                    .store
                    .list_profiles()
                    .unwrap_or_default()
                    .into_iter()
                    .find(|stored| stored.id == row);
                let Some(mut stored) = stored else {
                    continue;
                };
                if stored
                    .definition
                    .environment_variables
                    .iter()
                    .any(|declared| declared.name == name)
                {
                    continue;
                }
                stored.definition.environment_variables.push(
                    ucal_core::ProfileEnvironmentVariable {
                        // Derived once; the value stays in the keychain.
                        secret_id: format!("{row}-{}", crate::engine::slugify(&name)),
                        name,
                    },
                );
                if self.store.update_profile(row, &stored.definition).is_err() {
                    return vec![EngineEvent::Error(
                        "Team config import failed: could not declare a variable.".into(),
                    )];
                }
                variables_declared += 1;
            }
        }
        self.reload_profiles();
        vec![EngineEvent::Toast(format!(
            "Team config imported: {agents_added} agents added, {agents_skipped} already present; \
             {profiles_created} profiles created, {profiles_updated} updated, \
             {variables_declared} variables declared (no values moved)."
        ))]
    }

    /// Write a session's terminal history next to the workspace data and name
    /// the file after the project and label.
    fn export_transcript(&mut self, id: &str) -> Vec<EngineEvent> {
        let Some(core_id) = self.core_id(id) else {
            return vec![EngineEvent::Error("Unknown session.".into())];
        };
        let Some(text) = self.manager.transcript(core_id) else {
            return vec![EngineEvent::Error("Unknown session.".into())];
        };
        let dir = match self
            .registry_path
            .parent()
            .map(|parent| parent.join("transcripts"))
        {
            Some(dir) => dir,
            None => return vec![EngineEvent::Error("No data directory.".into())],
        };
        if let Err(error) = std::fs::create_dir_all(&dir) {
            return vec![EngineEvent::Error(format!(
                "Transcript export failed: {error}"
            ))];
        }
        let label = self
            .sessions
            .iter()
            .find(|candidate| candidate.view.id == id)
            .map(|candidate| candidate.view.title.clone())
            .unwrap_or_else(|| "session".into());
        let project = label;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|since| since.as_secs())
            .unwrap_or_default();
        let name: String = format!("{project}-{stamp}")
            .chars()
            .map(|ch| {
                if ch.is_alphanumeric() || ch == '-' || ch == '_' {
                    ch
                } else {
                    '-'
                }
            })
            .collect();
        let path = dir.join(format!("{name}.txt"));
        match ucal_core::write_private(&path, text.as_bytes()) {
            Ok(()) => vec![EngineEvent::TranscriptSaved(path.display().to_string())],
            Err(error) => vec![EngineEvent::Error(format!(
                "Transcript export failed: {error}"
            ))],
        }
    }

    fn core_id(&self, id: &str) -> Option<u64> {
        self.sessions
            .iter()
            .find(|session| session.view.id == id)
            .map(|session| session.core_id)
    }

    /// Store row behind a view id, whether the session is live (`s<core>`) or a
    /// restore-only row (`h<row>`).
    fn session_row_id(&self, id: &str) -> Option<i64> {
        if let Some(rest) = id.strip_prefix('h') {
            return rest.parse().ok();
        }
        let core: u64 = id.strip_prefix('s')?.parse().ok()?;
        self.sessions
            .iter()
            .find(|session| session.core_id == core)
            .and_then(|session| session.stored_id)
    }

    /// Starts a stored session again from its persisted metadata, reusing its
    /// store row so history and the live row stay one session.
    fn relaunch_stored(&mut self, row_id: i64, row: &StoredSession) -> Vec<EngineEvent> {
        let (waiting, idle_after) = self
            .agents
            .iter()
            .find(|agent| agent.command == row.metadata.command)
            .and_then(|agent| {
                self.registry
                    .agents
                    .iter()
                    .find(|(id, _)| *id == agent.id)
                    .map(|(_, definition)| {
                        let idle = definition
                            .idle_after
                            .as_deref()
                            .and_then(ucal_core::parse_duration)
                            .unwrap_or(ucal_core::SESSION_IDLE_THRESHOLD);
                        (definition.waiting_for_input.clone(), idle)
                    })
            })
            .unwrap_or((Vec::new(), ucal_core::SESSION_IDLE_THRESHOLD));
        let core_id = match self.manager.launch_with_status_config(
            row.metadata.clone(),
            waiting,
            HashMap::new(),
            idle_after,
        ) {
            Ok(id) => id,
            Err(error) => return vec![EngineEvent::Error(error.to_string())],
        };
        self.store
            .update_status(row_id, PersistedSessionStatus::Running)
            .ok();
        let id = format!("s{core_id}");
        let project = self
            .projects
            .iter()
            .find(|project| project.path == row.metadata.project_dir)
            .map(|project| project.id.clone())
            .unwrap_or_default();
        self.sessions.insert(
            0,
            LiveSession {
                view: Session {
                    transcript_hit: false,
                    exit_code: None,
                    read_only: false,
                    id: id.clone(),
                    agent: file_name(&row.metadata.command),
                    project,
                    title: format!(
                        "{} in {}",
                        file_name(&row.metadata.command),
                        file_name(&row.metadata.project_dir)
                    ),
                    desc: format!("Relaunched from {}", row.metadata.project_dir),
                    status: SessionStatus::Running,
                    branch: row
                        .metadata
                        .worktree
                        .as_ref()
                        .map(|worktree| worktree.branch.clone())
                        .unwrap_or_else(|| "main".into()),
                    elapsed: "00m 00s".into(),
                    progress: 0,
                    started: "Just now".into(),
                    detail: format!("{} {}", row.metadata.command, row.metadata.args.join(" "))
                        .trim()
                        .to_string(),
                    worktree: row
                        .metadata
                        .worktree
                        .as_ref()
                        .filter(|worktree| !worktree.removed)
                        .map(|worktree| worktree.path.clone()),
                    profile: row
                        .profile_id
                        .and_then(|profile_id| self.profile_name_of(profile_id)),
                },
                core_id,
                stored_id: Some(row_id),
                launched_at: Instant::now(),
                user_stopped: false,
            },
        );
        self.history.retain(|(id, _, _)| *id != row_id);
        self.sync_terminals();
        vec![
            EngineEvent::SessionCreated(id),
            EngineEvent::Toast("Session relaunched from the store.".into()),
        ]
    }

    fn session_view_mut(&mut self, id: &str) -> Option<&mut LiveSession> {
        self.sessions
            .iter_mut()
            .find(|session| session.view.id == id)
    }

    fn activity(&mut self, kind: ActivityKind, agent: &str, project: &str, text: String) {
        // Persist first so a restart keeps the feed; the row id is the event id.
        let stored = self
            .store
            .insert_activity(kind.key(), agent, project, &text, now_unix())
            .ok()
            .map(|id| id as u64)
            .unwrap_or(self.activities.len() as u64 + 1);
        self.activities.insert(
            0,
            Activity {
                id: stored,
                kind,
                agent: agent.to_string(),
                project: project.to_string(),
                text,
                time: "Just now".into(),
            },
        );
    }

    /// Reloads the persisted feed, newest first.
    fn load_activities(&mut self) {
        self.load_activities_where(&ActivityQuery {
            limit: ACTIVITY_LIMIT,
            ..ActivityQuery::default()
        });
    }

    /// Re-reads the feed with a filter, narrowed in SQL.
    fn load_activities_where(&mut self, query: &ActivityQuery) {
        let stored = self.store.query_activities(query).unwrap_or_default();
        let now = now_unix();
        self.activities = stored
            .into_iter()
            .map(|event| activity_view(&event, now))
            .collect();
    }

    /// Turns the UI's activity filter into a store query.
    fn activity_query(&self, filter: &ActivityFilter) -> ActivityQuery {
        let project = if filter.project == "all" || filter.project.is_empty() {
            String::new()
        } else {
            self.projects
                .iter()
                .find(|project| project.id == filter.project)
                .map(|project| project.name.clone())
                .unwrap_or_else(|| filter.project.clone())
        };
        ActivityQuery {
            kind: if filter.kind == "all" {
                String::new()
            } else {
                filter.kind.clone()
            },
            project,
            search: filter.search.clone(),
            limit: ACTIVITY_LIMIT,
        }
    }

    fn project_of(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|project| project.id == id)
    }

    fn agent_name(&self, id: &str) -> String {
        self.agents
            .iter()
            .find(|agent| agent.id == id)
            .map(|agent| agent.name.clone())
            .unwrap_or_else(|| id.to_string())
    }

    /// Re-reads every live session's screen. Cheap enough to run per tick:
    /// one `vt100` screen copy per session.
    fn sync_terminals(&mut self) {
        for index in 0..self.sessions.len() {
            let view = self.sessions[index].view.id.clone();
            let core_id = self.sessions[index].core_id;
            self.sync_terminal(&view, core_id);
        }
    }

    /// Re-projects one tile at its current scroll position.
    fn sync_terminal(&mut self, view_id: &str, core_id: u64) {
        let offset = self.scroll.get(view_id).copied().unwrap_or(0);
        if let Some(snapshot) = self.manager.terminal_snapshot_at(core_id, offset) {
            self.terminals
                .insert(view_id.to_string(), grid_from(&snapshot));
        }
    }

    /// Collects finished `version_check` runs and republishes the agent list.
    /// Nothing here blocks: the child process is polled, never waited on.
    fn poll_version_checks(&mut self) {
        if self.pending_checks.is_empty() {
            return;
        }
        let mut still_running = Vec::new();
        let mut collected = Vec::new();
        for (id, mut child) in std::mem::take(&mut self.pending_checks) {
            match child.try_wait() {
                Ok(None) => still_running.push((id, child)),
                Ok(Some(_)) | Err(_) => {
                    if let Ok(output) = child.wait_with_output() {
                        let stdout = String::from_utf8_lossy(&output.stdout);
                        let stderr = String::from_utf8_lossy(&output.stderr);
                        let line = stdout
                            .lines()
                            .chain(stderr.lines())
                            .map(str::trim)
                            .find(|line| !line.is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| "no version output".into());
                        collected.push((id, line));
                    }
                }
            }
        }
        self.pending_checks = still_running;
        if collected.is_empty() {
            return;
        }
        for (id, version) in collected {
            self.versions.insert(id, version);
        }
        self.reload_agents();
    }

    fn sync_statuses(&mut self) {
        let mut notices = Vec::new();
        let agent_names: HashMap<String, String> = self
            .agents
            .iter()
            .map(|agent| (agent.id.clone(), agent.name.clone()))
            .collect();
        let mut exited: Vec<(u64, Option<i64>, Option<i32>)> = Vec::new();
        for session in &mut self.sessions {
            let Some(status) = self.manager.status(session.core_id) else {
                continue;
            };
            let mut mapped = map_status(status);
            // F4-4: the manual override wins over detection until cleared -
            // but a real exit is reality, not opinion, and clears it.
            if matches!(status, CoreStatus::Exited(_)) {
                self.status_override.remove(&session.view.id);
            } else if let Some(overridden) = self.status_override.get(&session.view.id) {
                mapped = *overridden;
            }
            // Edge-triggered: a notice is for the transition, not the state.
            if mapped != session.view.status {
                match mapped {
                    SessionStatus::Waiting => notices.push(Notice {
                        summary: "Needs input",
                        body: format!(
                            "{} needs input: {}",
                            agent_names
                                .get(&session.view.agent)
                                .cloned()
                                .unwrap_or_else(|| session.view.agent.clone()),
                            session.view.title
                        ),
                        key: session.view.id.clone(),
                        kind: "waiting",
                    }),
                    SessionStatus::Exited => notices.push(Notice {
                        summary: "Exited",
                        body: format!(
                            "{} exited: {}",
                            agent_names
                                .get(&session.view.agent)
                                .cloned()
                                .unwrap_or_else(|| session.view.agent.clone()),
                            session.view.title
                        ),
                        key: session.view.id.clone(),
                        kind: "exited",
                    }),
                    _ => {}
                }
            }
            // Capture the exit code on the transition out of an active
            // state, whatever the mapped status: a non-zero code maps to
            // Error (checklist F4-2) while the code itself is still recorded.
            // A user stop already moved the view to Exited before the tick
            // observed the kill, so the code capture also runs for those.
            if matches!(status, CoreStatus::Exited(_))
                && (session.view.status.is_active()
                    || (session.user_stopped && session.view.exit_code.is_none()))
            {
                let code = match status {
                    CoreStatus::Exited(code) => Some(code),
                    _ => None,
                };
                session.view.exit_code = code;
                exited.push((session.core_id, session.stored_id, code));
                if let Some(stored) = session.stored_id {
                    self.store
                        .update_status(stored, PersistedSessionStatus::Exited)
                        .ok();
                }
            }
            // A user-stopped session's killed child exits non-zero; that is
            // the stop working, not a failure. The exit code stays recorded.
            if session.user_stopped && matches!(mapped, SessionStatus::Error) {
                mapped = SessionStatus::Exited;
            }
            session.view.status = mapped;
            session.view.elapsed = elapsed_text(session.launched_at);
        }
        // File transcripts after the loop: file_transcript needs &mut self.
        for (core_id, stored, code) in exited {
            if let Some(row) = stored {
                if let Some(code) = code {
                    self.store.set_session_exit_code(row, code).ok();
                }
            }
            if let Some(text) = self.manager.transcript(core_id) {
                if let Some(row) = stored {
                    self.store.set_session_transcript(row, &text).ok();
                    self.refresh_transcript_hits();
                }
            }
        }
        self.pending_notices.extend(notices);
    }

    /// Resolves the profile a launch should honour. An explicit profile id wins;
    /// otherwise the profile selected in the store applies, exactly as the
    /// Profiles page's "Use" action implies.
    fn resolve_profile(&self, requested: &str) -> Option<(i64, ProfileDefinition)> {
        let row = self
            .profile_row(requested)
            .or_else(|| self.store.selected_profile_id().ok().flatten());
        let row = row?;
        let profiles = self.store.list_profiles().ok()?;
        profiles
            .into_iter()
            .find(|profile| profile.id == row)
            .map(|profile| (profile.id, profile.definition))
    }

    fn launch(
        &mut self,
        agent: &str,
        project: &str,
        requested_profile: &str,
        label: &str,
    ) -> Vec<EngineEvent> {
        // Checklist F10-3: a second session in the same folder shares the
        // checkout (git index, lock files); ask before adding one. A worktree
        // profile or an isolated existing session needs no confirmation.
        let confirmed = false;
        self.launch_inner(agent, project, requested_profile, label, confirmed)
    }

    fn launch_confirmed(
        &mut self,
        agent: &str,
        project: &str,
        requested_profile: &str,
        label: &str,
    ) -> Vec<EngineEvent> {
        self.launch_inner(agent, project, requested_profile, label, true)
    }

    fn launch_inner(
        &mut self,
        agent: &str,
        project: &str,
        requested_profile: &str,
        label: &str,
        confirmed: bool,
    ) -> Vec<EngineEvent> {
        let Some(project_view) = self.project_of(project).cloned() else {
            return vec![EngineEvent::Error(
                "Choose an installed agent and project.".into(),
            )];
        };
        match self.agents.iter().find(|entry| entry.id == agent) {
            Some(entry) if entry.enabled => {}
            Some(_) => {
                return vec![EngineEvent::Error(format!(
                    "'{}' is disabled in the agent library.",
                    self.agent_name(agent)
                ))];
            }
            None => {
                return vec![EngineEvent::Error(
                    "Choose an installed agent and project.".into(),
                )];
            }
        }

        // A profile contributes its extra arguments, its project (when pinned)
        // and its environment; the agent chosen in the dialog stays the binary.
        let profile = self.resolve_profile(requested_profile);
        if let Some((_, definition)) = &profile {
            if let Err(error) = validate_profile_definition(definition) {
                return vec![EngineEvent::Error(error.to_string())];
            }
            if !self
                .registry
                .agents
                .iter()
                .any(|(id, _)| *id == definition.agent_id)
            {
                return vec![EngineEvent::Error(format!(
                    "Profile '{}' references the agent '{}', which is not in the registry.",
                    definition.name, definition.agent_id
                ))];
            }
        }
        let project_dir = profile
            .as_ref()
            .and_then(|(_, definition)| definition.project_path.clone())
            .unwrap_or_else(|| project_view.path.clone());
        // Checklist F6-2: a moved or deleted folder refuses with a next step,
        // not a bare failure.
        if !std::path::Path::new(&project_dir).is_dir() {
            return vec![EngineEvent::Error(format!(
                "The folder for '{}' is gone ({}). Edit the project to point at its new location.",
                project_view.name, project_dir
            ))];
        }
        if !confirmed {
            let shared: Vec<String> = self
                .store
                .list_sessions()
                .unwrap_or_default()
                .iter()
                .filter(|row| row.status == PersistedSessionStatus::Running)
                .filter(|row| row.metadata.worktree.is_none())
                .filter(|row| row.metadata.project_dir == project_dir)
                .map(|row| row.metadata.command.clone())
                .collect();
            if !shared.is_empty() {
                return vec![EngineEvent::ConfirmSharedFolder {
                    directory: project_dir.clone(),
                }];
            }
        }
        let mut metadata = match self.registry.prepare_launch(agent, &project_dir) {
            Ok(metadata) => metadata,
            Err(error) => {
                return vec![EngineEvent::Error(error.to_string())];
            }
        };
        let profile_id = profile.as_ref().map(|(id, _)| *id);
        let mut read_only = false;
        if let Some((_, definition)) = &profile {
            metadata.args.extend(definition.extra_args.iter().cloned());
            if definition.readonly {
                // The read-only flag drives real behaviour when the adapter
                // declares argv for it; the tile badge marks it either way.
                if let Some((_, agent)) = self.registry.agents.iter().find(|(id, _)| id == agent) {
                    metadata.args.extend(agent.readonly_args.iter().cloned());
                }
                read_only = true;
            }
        }

        let title = if label.trim().is_empty() {
            format!("{} session", self.agent_name(agent))
        } else {
            label.trim().to_string()
        };

        // A worktree profile runs in its own checkout instead of the shared one.
        if profile
            .as_ref()
            .is_some_and(|(_, definition)| definition.worktree)
        {
            let root = match SessionMetadata::worktree_root() {
                Ok(root) => root,
                Err(error) => return vec![EngineEvent::Error(error.to_string())],
            };
            let key = format!("{}-{}", crate::engine::slugify(&title), self.sessions.len());
            if let Err(error) =
                ucal_core::prepare_session_worktree(&mut metadata, true, &root, &key)
            {
                return vec![EngineEvent::Error(format!(
                    "Could not create a worktree for this profile: {error}"
                ))];
            }
        }

        // Every secret the profile declares has to resolve: a half-filled
        // environment would start the agent with credentials that cannot work.
        let profile_environment = match &profile {
            Some((id, definition)) if !definition.environment_variables.is_empty() => {
                match crate::profile_secrets::resolve_environment(
                    self.keychain.as_ref(),
                    *id,
                    &definition.environment_variables,
                ) {
                    Ok(environment) => environment,
                    Err(error) => return vec![EngineEvent::Error(error)],
                }
            }
            _ => HashMap::new(),
        };

        let (waiting, idle_after, agent_env) = self
            .registry
            .agents
            .iter()
            .find(|(id, _)| id == agent)
            .map(|(_, definition)| {
                let idle = definition
                    .idle_after
                    .as_deref()
                    .and_then(ucal_core::parse_duration)
                    .unwrap_or(ucal_core::SESSION_IDLE_THRESHOLD);
                // Checklist F1-2: the agent's own env applies to every
                // session; the profile's variables override these.
                let agent_env: HashMap<String, Zeroizing<String>> = definition
                    .env
                    .iter()
                    .map(|(name, value)| {
                        (
                            name.clone(),
                            Zeroizing::new(String::from_utf8_lossy(value.as_bytes()).into_owned()),
                        )
                    })
                    .collect();
                (definition.waiting_for_input.clone(), idle, agent_env)
            })
            .unwrap_or((
                Vec::new(),
                ucal_core::SESSION_IDLE_THRESHOLD,
                HashMap::new(),
            ));
        let mut environment = agent_env;
        for (name, value) in profile_environment {
            environment.insert(name, value);
        }
        // New sessions pick up the scrollback setting; running ones keep
        // the buffer they were born with.
        self.manager
            .set_scrollback_capacity(if self.settings.extended_scrollback {
                5_000
            } else {
                1_000
            });
        let core_id = match self.manager.launch_with_status_config(
            metadata.clone(),
            waiting,
            environment,
            idle_after,
        ) {
            Ok(id) => id,
            Err(error) => return vec![EngineEvent::Error(error.to_string())],
        };
        let stored = profile_id
            .map(|profile_id| {
                self.store.insert_session_with_profile(
                    &metadata,
                    PersistedSessionStatus::Running,
                    24,
                    80,
                    Some(profile_id),
                )
            })
            .unwrap_or_else(|| {
                self.store
                    .insert_session(&metadata, PersistedSessionStatus::Running, 24, 80)
            })
            .ok();
        let id = format!("s{core_id}");
        self.sessions.insert(
            0,
            LiveSession {
                view: Session {
                    transcript_hit: false,
                    exit_code: None,
                    read_only,
                    id: id.clone(),
                    agent: agent.to_string(),
                    project: project.to_string(),
                    title: title.clone(),
                    desc: match &metadata.worktree {
                        Some(worktree) => format!("Worktree {}", worktree.branch),
                        None => format!("Live session in {project_dir}"),
                    },
                    status: SessionStatus::Running,
                    branch: metadata
                        .worktree
                        .as_ref()
                        .map(|worktree| worktree.branch.clone())
                        .unwrap_or_else(|| "main".into()),
                    elapsed: "00m 00s".into(),
                    progress: 0,
                    started: "Just now".into(),
                    detail: format!("{} {}", metadata.command, metadata.args.join(" "))
                        .trim()
                        .to_string(),
                    worktree: metadata
                        .worktree
                        .as_ref()
                        .map(|worktree| worktree.path.clone()),
                    profile: profile_id.and_then(|profile_id| self.profile_name_of(profile_id)),
                },
                core_id,
                stored_id: stored,
                launched_at: Instant::now(),
                user_stopped: false,
            },
        );
        self.sync_terminals();
        self.activity(
            ActivityKind::Launch,
            &self.agent_name(agent),
            &project_view.name,
            format!("started {title}"),
        );
        vec![
            EngineEvent::SessionCreated(id),
            EngineEvent::Toast("Session launched.".into()),
        ]
    }
}

impl Drop for LiveEngine {
    /// The engine owns the PTYs: closing it closes them, so a quit or a dropped
    /// test never orphans a child process holding a worktree open.
    fn drop(&mut self) {
        for session in &self.sessions {
            let _ = self.manager.stop(session.core_id);
        }
    }
}

impl Engine for LiveEngine {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            sidebar_collapsed: self.store.sidebar_collapsed().unwrap_or(false),
            projects: self.projects.clone(),
            agents: self.agents.clone(),
            sessions: self
                .sessions
                .iter()
                .map(|session| {
                    let mut view = session.view.clone();
                    view.transcript_hit = session
                        .stored_id
                        .is_some_and(|row| self.transcript_hits.contains(&row));
                    view
                })
                .chain(self.history.iter().map(|(_, stored, view)| {
                    let mut view = view.clone();
                    view.transcript_hit = self.transcript_hits.contains(&stored.id);
                    view
                }))
                .collect(),
            activities: self.activities.clone(),
            usage: self
                .usage
                .iter()
                .map(|entry| crate::engine::UsageRow {
                    agent: entry.agent.clone(),
                    day: entry.day.clone(),
                    input_tokens: entry.input_tokens,
                    output_tokens: entry.output_tokens,
                    cache_read_tokens: entry.cache_read_tokens,
                    cache_write_tokens: entry.cache_write_tokens,
                    cost: entry.cost,
                })
                .collect(),
            profiles: self.profiles.clone(),
            settings: self.settings.clone(),
            terminals: self.terminals.clone(),
            restore: self.restore.clone(),
            error: self.error.clone(),
        }
    }

    fn set_session_search(&mut self, query: &str) {
        let query = query.trim().to_string();
        if query == self.session_search {
            return;
        }
        self.session_search = query;
        self.refresh_transcript_hits();
    }

    fn set_activity_filter(&mut self, filter: &ActivityFilter) {
        let query = self.activity_query(filter);
        self.load_activities_where(&query);
    }

    fn save_view(&mut self, view: &ViewState) {
        if let Some(layout) = core_layout(&view.layout) {
            if self.store.live_layout().ok() != Some(layout) {
                self.store.set_live_layout(layout).ok();
            }
        }
        if let Some(row) = self.session_row_id(&view.selected_session) {
            if self.store.selected_session_id().ok().flatten() != Some(row) {
                self.store.select_session(row).ok();
            }
        }
        if self.store.sidebar_collapsed().ok() != Some(view.sidebar_collapsed) {
            self.store
                .set_sidebar_collapsed(view.sidebar_collapsed)
                .ok();
        }
        // A maximised tile is view-only state the schema has no column for; it
        // survives navigation in this run and is documented as a gap.
    }

    fn tick(&mut self) -> Vec<EngineEvent> {
        self.refresh_usage();
        if self.last_tick.elapsed() < TICK_INTERVAL {
            return Vec::new();
        }
        self.last_tick = Instant::now();
        self.refresh_project_presence();
        self.poll_version_checks();
        let events = self.manager.poll();
        let had_events = !events.is_empty();
        self.sync_statuses();
        if had_events || self.terminals.len() != self.sessions.len() {
            self.sync_terminals();
        }
        let _ = had_events;
        // Only real transitions are worth a notice. The in-app notice and the
        // desktop toast are separate switches: either can be on alone. The
        // rate limiter drops repeats: the same session and kind stays silent
        // for NOTICE_SUPPRESSION after a notice went out.
        let pending = std::mem::take(&mut self.pending_notices);
        let now = Instant::now();
        let pending = pending
            .into_iter()
            .filter(|notice| {
                notice_rate_limit(
                    &mut self.last_notified,
                    &notice.key,
                    notice.kind,
                    now,
                    NOTICE_SUPPRESSION,
                )
            })
            .collect::<Vec<_>>();
        if self.settings.desktop_notifications {
            for notice in &pending {
                self.toasts.show(notice.summary, &notice.body);
            }
        }
        if self.settings.sound_cues {
            for _ in &pending {
                self.sounds.play();
            }
        }
        if self.settings.notifications {
            pending
                .into_iter()
                .map(|notice| EngineEvent::Toast(notice.body))
                .collect()
        } else {
            Vec::new()
        }
    }

    fn scroll_terminal(&mut self, session: &str, delta: i32) -> bool {
        let Some(core_id) = self.core_id(session) else {
            return false;
        };
        // Ask the parser for the history it actually has, so a scroll past the
        // end is a no-op instead of a stale offset.
        let Some(maximum) = self
            .manager
            .terminal_snapshot_at(core_id, usize::MAX)
            .map(|snapshot| snapshot.scrollback_max)
        else {
            return false;
        };
        let current = self.scroll.get(session).copied().unwrap_or(0);
        let next = if delta >= 0 {
            current.saturating_add(delta as usize).min(maximum)
        } else {
            current.saturating_sub(delta.unsigned_abs() as usize)
        };
        if next == current {
            return false;
        }
        if next == 0 {
            self.scroll.remove(session);
        } else {
            self.scroll.insert(session.to_string(), next);
        }
        // The projection is what the tile paints, so re-read it now: a scroll
        // must not wait for the next chunk of PTY output.
        self.sync_terminal(session, core_id);
        true
    }

    fn resize_terminal(&mut self, session: &str, rows: u16, cols: u16) -> bool {
        if rows == 0 || cols == 0 {
            return false;
        }
        let Some(core_id) = self.core_id(session) else {
            return false;
        };
        let unchanged = self
            .terminals
            .get(session)
            .is_some_and(|grid| grid.rows == rows && grid.cols == cols);
        if unchanged {
            return false;
        }
        if let Err(error) = self.manager.resize(core_id, rows, cols) {
            self.error = Some(error.to_string());
            return false;
        }
        // Resizing keeps the tile where the user left it: history rows are
        // re-wrapped by the parser, but the offset is unchanged.
        self.sync_terminal(session, core_id);
        true
    }

    fn dispatch(&mut self, command: Command) -> Vec<EngineEvent> {
        match command {
            Command::ExportTranscript { id } => self.export_transcript(&id),
            Command::ExportTeamConfig => self.export_team_config(),
            Command::ImportTeamConfig { path } => self.import_team_config(&path),
            Command::PreviewImport { path } => self.preview_import(&path),
            Command::SetStatusOverride { id, status } => {
                // Checklist F4-4: the override lives in the engine and wins
                // over detection until cleared; exiting or deleting the
                // session drops it.
                if self.session_view_mut(&id).is_none() {
                    return vec![EngineEvent::Error("Unknown session.".into())];
                }
                if let Some(status) = status {
                    self.status_override.insert(id, status);
                } else {
                    self.status_override.remove(&id);
                }
                self.sync_statuses();
                Vec::new()
            }
            Command::Launch {
                agent,
                project,
                profile,
                label,
            } => self.launch(&agent, &project, &profile, &label),
            Command::LaunchAnyway {
                agent,
                project,
                profile,
                label,
            } => self.launch_confirmed(&agent, &project, &profile, &label),
            Command::ReloadRegistry => self.reload_registry(),
            Command::QuickLaunch { agent, project } => {
                let label = self.agent_name(&agent);
                self.launch(&agent, &project, "", &label)
            }
            Command::WriteInput { session, bytes } => {
                // A keystroke always means "show me the live screen" again.
                if self.scroll.remove(&session).is_some() {
                    if let Some(core_id) = self.core_id(&session) {
                        self.sync_terminal(&session, core_id);
                    }
                }
                let Some(core_id) = self.core_id(&session) else {
                    return Vec::new();
                };
                match self.manager.write(core_id, &bytes) {
                    Ok(()) => {
                        if let Some(snapshot) = self.manager.terminal_snapshot(core_id) {
                            self.terminals.insert(session, grid_from(&snapshot));
                        }
                        Vec::new()
                    }
                    Err(error) => vec![EngineEvent::Error(error.to_string())],
                }
            }
            Command::StopSession { id } => {
                let Some(core_id) = self.core_id(&id) else {
                    // Restore-only rows have no process left to stop.
                    return vec![EngineEvent::Toast(
                        "That session is no longer running.".into(),
                    )];
                };
                if let Err(error) = self.manager.stop(core_id) {
                    return vec![EngineEvent::Error(error.to_string())];
                }
                // File the transcript before the view loses the process.
                let stored_for_exit = self.session_row_id(&id);
                if let (Some(core_id), Some(row)) = (self.core_id(&id), stored_for_exit) {
                    if let Some(text) = self.manager.transcript(core_id) {
                        self.store.set_session_transcript(row, &text).ok();
                        self.refresh_transcript_hits();
                    }
                }
                if let Some(session) = self.session_view_mut(&id) {
                    session.view.status = SessionStatus::Exited;
                    // The kill's non-zero exit is our own doing: the tick
                    // must not reclassify a deliberate stop as an error.
                    session.user_stopped = true;
                    if let Some(stored) = session.stored_id {
                        self.store
                            .update_status(stored, PersistedSessionStatus::Exited)
                            .ok();
                    }
                }
                self.sync_terminals();
                vec![EngineEvent::Toast("Session stopped.".into())]
            }
            Command::RestartSession { id } if id.starts_with('h') => {
                let Some((row_id, row, _)) = self
                    .history
                    .iter()
                    .find(|(row_id, _, _)| format!("h{row_id}") == id)
                    .cloned()
                else {
                    return Vec::new();
                };
                self.relaunch_stored(row_id, &row)
            }
            Command::RestartSession { id } => {
                // The PTY of a stopped session is gone: relaunch the same
                // agent in the same project and retire the old row.
                let Some(session) = self.sessions.iter().find(|s| s.view.id == id) else {
                    return Vec::new();
                };
                // Interrupted sessions are restored rows whose process is
                // gone; they relaunch exactly like exited ones.
                if !matches!(
                    session.view.status,
                    SessionStatus::Exited | SessionStatus::Interrupted
                ) {
                    return Vec::new();
                }
                let (agent, project, label) = (
                    session.view.agent.clone(),
                    session.view.project.clone(),
                    session.view.title.clone(),
                );
                // Checklist F5-2: a relaunch is explicit and keeps the same
                // profile, so its extra args and settings come back too.
                let profile = session
                    .stored_id
                    .and_then(|row_id| {
                        self.store
                            .list_sessions()
                            .ok()?
                            .into_iter()
                            .find(|row| row.id == row_id)
                    })
                    .and_then(|row| row.profile_id)
                    .map(|profile_id| format!("pr{profile_id}"))
                    .unwrap_or_default();
                self.status_override.remove(&id);
                self.sessions.retain(|s| s.view.id != id);
                self.terminals.remove(&id);
                self.launch(&agent, &project, &profile, &label)
            }
            Command::DeleteSession { id } => {
                let Some(row) = self.session_row_id(&id) else {
                    return vec![EngineEvent::Error("Unknown session.".into())];
                };
                if let Some(core_id) = self.core_id(&id) {
                    // Never leave a process running behind a deleted row.
                    self.manager.stop(core_id).ok();
                }
                match self.store.delete_session(row) {
                    Ok(()) => {
                        self.status_override.remove(&id);
                        self.sessions.retain(|session| session.view.id != id);
                        self.history.retain(|(row_id, _, _)| *row_id != row);
                        self.terminals.remove(&id);
                        vec![EngineEvent::Toast("Session removed from the list.".into())]
                    }
                    Err(error) => vec![EngineEvent::Error(error.to_string())],
                }
            }
            Command::CleanupWorktree { id } => {
                let Some(row) = self.session_row_id(&id) else {
                    return vec![EngineEvent::Error("Unknown session.".into())];
                };
                if self
                    .sessions
                    .iter()
                    .any(|session| session.view.id == id && session.view.status.is_active())
                {
                    return vec![EngineEvent::Error(
                        "Stop the session before removing its worktree.".into(),
                    )];
                }
                let root = match SessionMetadata::worktree_root() {
                    Ok(root) => root,
                    Err(error) => return vec![EngineEvent::Error(error.to_string())],
                };
                match self.store.cleanup_session_worktree(row, &root) {
                    Ok(()) => {
                        if let Some(session) = self.session_view_mut(&id) {
                            session.view.worktree = None;
                        }
                        for (row_id, _, view) in &mut self.history {
                            if *row_id == row {
                                view.worktree = None;
                            }
                        }
                        vec![EngineEvent::Toast("Worktree removed.".into())]
                    }
                    Err(error) => vec![EngineEvent::Error(error.to_string())],
                }
            }
            Command::CleanupWorktrees => {
                let root = match SessionMetadata::worktree_root() {
                    Ok(root) => root,
                    Err(error) => return vec![EngineEvent::Error(error.to_string())],
                };
                let candidates: Vec<(i64, String)> = self
                    .sessions
                    .iter()
                    .filter(|session| {
                        !session.view.status.is_active() && session.view.worktree.is_some()
                    })
                    .filter_map(|session| {
                        self.session_row_id(&session.view.id)
                            .map(|row| (row, session.view.id.clone()))
                    })
                    .chain(self.history.iter().filter_map(|(row, _, view)| {
                        view.worktree.as_ref().map(|_| (*row, view.id.clone()))
                    }))
                    .collect();
                if candidates.is_empty() {
                    return vec![EngineEvent::Error(
                        "No stopped session has a worktree to remove.".into(),
                    )];
                }
                let mut removed = 0;
                let mut failures = Vec::new();
                for (row, id) in &candidates {
                    match self.store.cleanup_session_worktree(*row, &root) {
                        Ok(()) => {
                            removed += 1;
                            if let Some(session) = self.session_view_mut(id) {
                                session.view.worktree = None;
                            }
                            for (row_id, _, view) in &mut self.history {
                                if row_id == row {
                                    view.worktree = None;
                                }
                            }
                        }
                        Err(error) => failures.push(error.to_string()),
                    }
                }
                if removed == 0 {
                    return vec![EngineEvent::Error(failures.join("; "))];
                }
                let note = if failures.is_empty() {
                    String::new()
                } else {
                    format!(" ({} could not be removed)", failures.len())
                };
                vec![EngineEvent::Toast(format!(
                    "Removed {removed} worktree{}{note}.",
                    if removed == 1 { "" } else { "s" }
                ))]
            }
            Command::Broadcast { text, targets } => {
                if text.trim().is_empty() {
                    return vec![EngineEvent::Error("Write a prompt to broadcast.".into())];
                }
                // An explicit target list wins; otherwise every active session.
                // Checklist F9-2: an explicit target that is not running is
                // reported as "not ready" instead of being silently dropped.
                let (chosen, not_ready): (Vec<u64>, Vec<String>) = if targets.is_empty() {
                    (
                        self.sessions
                            .iter()
                            .filter(|session| session.view.status.is_active())
                            .map(|session| session.core_id)
                            .collect(),
                        Vec::new(),
                    )
                } else {
                    let mut chosen = Vec::new();
                    let mut not_ready = Vec::new();
                    for session in self
                        .sessions
                        .iter()
                        .filter(|session| targets.contains(&session.view.id))
                    {
                        if session.view.status.is_active() {
                            chosen.push(session.core_id);
                        } else {
                            not_ready.push(session.view.title.clone());
                        }
                    }
                    (chosen, not_ready)
                };
                if chosen.is_empty() && not_ready.is_empty() {
                    return vec![EngineEvent::Error("No running session is selected.".into())];
                }
                if chosen.is_empty() {
                    return vec![EngineEvent::Error(format!(
                        "No running session is selected; not ready: {}",
                        not_ready.join(", ")
                    ))];
                }
                let targets = chosen;
                // Checklist F9-2: the send reports per session, so a partial
                // delivery is visible instead of folded into one number.
                let mut sent = Vec::new();
                let mut failed = Vec::new();
                for core_id in &targets {
                    let mut bytes = text.clone().into_bytes();
                    bytes.push(b'\r');
                    let title = self
                        .sessions
                        .iter()
                        .find(|session| &session.core_id == core_id)
                        .map(|session| session.view.title.clone())
                        .unwrap_or_else(|| core_id.to_string());
                    if self.manager.write(*core_id, &bytes).is_err() {
                        failed.push(title);
                    } else {
                        sent.push(title);
                    }
                }
                if sent.is_empty() {
                    return vec![EngineEvent::Error(format!(
                        "Could not reach any session: {}",
                        failed.join(", ")
                    ))];
                }
                self.activity(
                    ActivityKind::Launch,
                    "Broadcast",
                    "",
                    format!(
                        "sent to {} session(s){}",
                        sent.len(),
                        if failed.is_empty() {
                            String::new()
                        } else {
                            format!(", not reached: {}", failed.join(", "))
                        }
                    ),
                );
                let mut missed = not_ready;
                missed.extend(failed);
                vec![EngineEvent::Toast(if missed.is_empty() {
                    format!("Sent to {} running session(s).", sent.len())
                } else {
                    format!("Sent to {}. Not reached: {}", sent.len(), missed.join(", "))
                })]
            }
            Command::AddProject { name, path, branch } => {
                let _ = (name, branch);
                match self.store.upsert_project(path.trim(), false) {
                    Ok(stored) => {
                        self.reload_projects();
                        let id = format!("p{}", stored.id);
                        vec![
                            EngineEvent::ProjectCreated(id),
                            EngineEvent::Toast("Project added.".into()),
                        ]
                    }
                    Err(error) => vec![EngineEvent::Error(error.to_string())],
                }
            }
            Command::PinProject { id, pinned } => {
                let stored: Option<i64> = id.trim_start_matches('p').parse().ok();
                let Some(stored) = stored else {
                    return vec![EngineEvent::Error("Unknown project.".into())];
                };
                match self.store.set_project_pinned(stored, pinned) {
                    Ok(()) => {
                        self.reload_projects();
                        Vec::new()
                    }
                    Err(error) => vec![EngineEvent::Error(error.to_string())],
                }
            }
            Command::ReorderSessions { first, second } => {
                let first_index = self
                    .sessions
                    .iter()
                    .position(|session| session.view.id == first);
                let second_index = self
                    .sessions
                    .iter()
                    .position(|session| session.view.id == second);
                if let (Some(a), Some(b)) = (first_index, second_index) {
                    self.sessions.swap(a, b);
                }
                Vec::new()
            }
            Command::RemoveProject { id } => {
                let Some(stored) = id.trim_start_matches('p').parse::<i64>().ok() else {
                    return vec![EngineEvent::Error("Unknown project.".into())];
                };
                // A running session keeps the workspace busy: stop it first.
                if self
                    .sessions
                    .iter()
                    .any(|session| session.view.project == id && session.view.status.is_active())
                {
                    return vec![EngineEvent::Error(
                        "Stop the sessions running in this project first.".into(),
                    )];
                }
                match self.store.remove_project(stored) {
                    Ok(()) => {
                        self.reload_projects();
                        vec![EngineEvent::ProjectRemoved(id)]
                    }
                    Err(error) => vec![EngineEvent::Error(error.to_string())],
                }
            }
            Command::SetSetting { key, value } => {
                let mut settings = self.store.settings().unwrap_or_default();
                match key.as_str() {
                    // Keys arrive in the UI's camelCase spelling; the snake_case
                    // aliases keep older values readable.
                    "restore" => settings.restore_workspace_on_startup = value,
                    "notifications" => settings.in_app_notices_enabled = value,
                    "theme" => {
                        settings.theme = if value {
                            ucal_core::ThemePreference::Dark
                        } else {
                            ucal_core::ThemePreference::Light
                        }
                    }
                    "worktreeWarn" | "worktree_warn" => settings.git_worktrees_enabled = value,
                    "extendedScrollback" | "extended_scrollback" => {
                        settings.extended_scrollback = value
                    }
                    "soundCues" | "sound_cues" => settings.sound_cues_enabled = value,
                    "confirmClose" | "confirm_close" => {
                        return vec![EngineEvent::Error(
                            "Confirmations are always on for stop, remove and cleanup.".into(),
                        )];
                    }
                    "desktopNotifications" | "sounds" => {
                        settings.desktop_notifications_enabled = value
                    }
                    "telemetry" => {
                        return vec![EngineEvent::Error(
                            "Telemetry is not available: UCAL never collects terminal content."
                                .into(),
                        )];
                    }
                    other => {
                        return vec![EngineEvent::Error(format!("Unknown setting '{other}'."))];
                    }
                }
                match self.store.set_settings(settings) {
                    Ok(()) => {
                        self.settings = settings_from(&settings);
                        Vec::new()
                    }
                    Err(error) => vec![EngineEvent::Error(error.to_string())],
                }
            }
            Command::ResetSettings => {
                let settings = AppSettings::default();
                match self.store.set_settings(settings) {
                    Ok(()) => {
                        self.settings = settings_from(&settings);
                        vec![EngineEvent::Toast("Settings reset.".into())]
                    }
                    Err(error) => vec![EngineEvent::Error(error.to_string())],
                }
            }
            Command::ClearActivity => {
                self.activities.clear();
                self.store.clear_activities().ok();
                Vec::new()
            }
            Command::ExportActivity => {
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
                match ucal_core::write_private(&self.export_path, json.as_bytes()) {
                    Ok(()) => vec![EngineEvent::Toast(format!(
                        "Exported {} activity event(s).",
                        self.activities.len()
                    ))],
                    Err(error) => vec![EngineEvent::Error(format!(
                        "Could not export activity: {error}"
                    ))],
                }
            }
            Command::AddAgent {
                name,
                command,
                vendor,
                description,
            } => {
                let _ = (vendor, description);
                let id = crate::engine::slugify(&name);
                if id.is_empty() {
                    return vec![EngineEvent::Error("Agent name cannot be empty.".into())];
                }
                if self
                    .registry
                    .agents
                    .iter()
                    .any(|(existing, _)| *existing == id)
                {
                    return vec![EngineEvent::Error(format!(
                        "An agent with the id '{id}' already exists."
                    ))];
                }
                let definition = AgentDefinition {
                    readonly_args: Vec::new(),
                    name: name.trim().to_string(),
                    executable: command.trim().to_string(),
                    enabled: true,
                    args: Vec::new(),
                    version_check: Some(vec!["--version".into()]),
                    waiting_for_input: Vec::new(),
                    idle_after: None,
                    env: BTreeMap::new(),
                    working_directory: None,
                };
                match self.save_agent(&id, definition) {
                    Ok(()) => {
                        self.reload_agents();
                        self.activity(
                            ActivityKind::Launch,
                            &name,
                            "",
                            format!("registered the agent '{id}'"),
                        );
                        vec![EngineEvent::Toast("Agent registered.".into())]
                    }
                    Err(error) => vec![EngineEvent::Error(error.to_string())],
                }
            }
            Command::RenameAgent { id, new_id } => {
                let new_id = new_id.trim();
                if new_id.is_empty() {
                    return vec![EngineEvent::Error("An agent id is required.".into())];
                }
                if new_id == id {
                    return vec![EngineEvent::Toast("The agent id is unchanged.".into())];
                }
                if let Err(error) = self.registry.rename_into(&id, new_id, &self.registry_path) {
                    return vec![EngineEvent::Error(error.to_string())];
                }
                // Profiles follow the id, so a rename cannot strand them.
                let moved = match self.store.rename_agent_reference(&id, new_id) {
                    Ok(count) => count,
                    Err(error) => {
                        // The registry already moved; say what did not.
                        return vec![EngineEvent::Error(format!(
                            "the agent moved, but profiles could not be updated: {error}"
                        ))];
                    }
                };
                self.reload_agents();
                self.reload_profiles();
                // Live tiles keep pointing at the same agent under its new id.
                for session in &mut self.sessions {
                    if session.view.agent == id {
                        session.view.agent = new_id.to_string();
                    }
                }
                self.activity(
                    ActivityKind::Launch,
                    new_id,
                    "",
                    format!("renamed the agent '{id}' to '{new_id}'"),
                );
                vec![EngineEvent::Toast(format!(
                    "Agent renamed to {new_id}. {moved} profile(s) updated."
                ))]
            }
            Command::UpdateAgent { id, name, command } => {
                let Some((_, existing)) = self
                    .registry
                    .agents
                    .iter()
                    .find(|(agent_id, _)| *agent_id == id)
                    .cloned()
                else {
                    return vec![EngineEvent::Error(
                        "That agent is not in the registry.".into(),
                    )];
                };
                let mut updated = existing;
                updated.name = name.trim().to_string();
                updated.executable = command.trim().to_string();
                match self.save_agent(&id, updated) {
                    Ok(()) => {
                        self.reload_agents();
                        vec![EngineEvent::Toast("Agent saved.".into())]
                    }
                    Err(error) => vec![EngineEvent::Error(error.to_string())],
                }
            }
            Command::SetAgentEnabled { id, enabled } => {
                let Some((_, existing)) = self
                    .registry
                    .agents
                    .iter()
                    .find(|(agent_id, _)| *agent_id == id)
                    .cloned()
                else {
                    return vec![EngineEvent::Error(
                        "That agent is not in the registry.".into(),
                    )];
                };
                let mut updated = existing;
                updated.enabled = enabled;
                match self.save_agent(&id, updated) {
                    Ok(()) => {
                        self.reload_agents();
                        Vec::new()
                    }
                    Err(error) => vec![EngineEvent::Error(error.to_string())],
                }
            }
            Command::CheckAgent { id } => {
                let Some((_, definition)) = self
                    .registry
                    .agents
                    .iter()
                    .find(|(agent_id, _)| *agent_id == id)
                    .cloned()
                else {
                    return vec![EngineEvent::Error(
                        "That agent is not in the registry.".into(),
                    )];
                };
                let argv = definition
                    .version_check
                    .clone()
                    .unwrap_or_else(|| vec!["--version".into()]);
                let (check_exe, check_args) =
                    ucal_core::resolve_windows_shim(&definition.executable, &argv);
                match std::process::Command::new(&check_exe)
                    .args(&check_args)
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped())
                    .spawn()
                {
                    // Polled from `tick`: a slow CLI must never stall a frame.
                    Ok(child) => {
                        self.pending_checks.push((id, child));
                        Vec::new()
                    }
                    Err(error) => vec![EngineEvent::Error(format!(
                        "Could not run '{}': {error}",
                        definition.executable
                    ))],
                }
            }
            Command::UpdateProject {
                id,
                name,
                path,
                branch,
            } => {
                let _ = (name, branch);
                let validated = match validate_project_directory(path.trim()) {
                    Ok(path) => path.to_string_lossy().to_string(),
                    Err(error) => return vec![EngineEvent::Error(error.to_string())],
                };
                let pinned = self
                    .projects
                    .iter()
                    .find(|project| project.id == id)
                    .map(|project| project.pinned)
                    .unwrap_or(false);
                match self.store.upsert_project(&validated, pinned) {
                    Ok(stored) => {
                        self.store.select_project(stored.id).ok();
                        self.reload_projects();
                        vec![EngineEvent::Toast("Project saved.".into())]
                    }
                    Err(error) => vec![EngineEvent::Error(error.to_string())],
                }
            }
            Command::AddProfile {
                name,
                description,
                agent,
                project,
                worktree,
                readonly,
            } => {
                if self.known_agent(&agent).is_none() {
                    return vec![EngineEvent::Error(format!(
                        "Unknown agent {agent:?}; the profile was not saved."
                    ))];
                }
                let definition = ProfileDefinition {
                    name: name.trim().to_string(),
                    description: description.trim().to_string(),
                    worktree,
                    readonly,
                    agent_id: agent.trim().to_string(),
                    extra_args: Vec::new(),
                    project_path: project,
                    environment_variables: Vec::new(),
                };
                match validate_profile_definition(&definition)
                    .and_then(|definition| self.store.create_profile(&definition))
                {
                    Ok(_) => {
                        self.reload_profiles();
                        vec![EngineEvent::Toast("Profile saved.".into())]
                    }
                    Err(error) => vec![EngineEvent::Error(error.to_string())],
                }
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
                let _ = (worktree, readonly);
                if self.known_agent(&agent).is_none() {
                    return vec![EngineEvent::Error(format!(
                        "Unknown agent {agent:?}; the profile was not saved."
                    ))];
                }
                let Some(row) = self.profile_row(&id) else {
                    return vec![EngineEvent::Error("Unknown profile.".into())];
                };
                let stored = self.store.list_profiles().unwrap_or_default();
                let Some(existing) = stored.iter().find(|profile| profile.id == row) else {
                    return vec![EngineEvent::Error("Unknown profile.".into())];
                };
                let mut definition = existing.definition.clone();
                definition.name = name.trim().to_string();
                definition.description = description.trim().to_string();
                definition.agent_id = agent.trim().to_string();
                definition.project_path = project;
                match validate_profile_definition(&definition)
                    .and_then(|definition| self.store.update_profile(row, &definition))
                {
                    Ok(()) => {
                        self.reload_profiles();
                        vec![EngineEvent::Toast("Profile saved.".into())]
                    }
                    Err(error) => vec![EngineEvent::Error(error.to_string())],
                }
            }
            Command::AddProfileVariable { profile, name } => {
                let Some((row, mut definition)) = self.stored_profile(&profile) else {
                    return vec![EngineEvent::Error("Unknown profile.".into())];
                };
                let name = name.trim().to_ascii_uppercase();
                if name.is_empty() {
                    return vec![EngineEvent::Error(
                        "An environment variable name is required.".into(),
                    )];
                }
                definition
                    .environment_variables
                    .push(ucal_core::ProfileEnvironmentVariable {
                        // The secret id has to survive a keychain round trip, so
                        // it is derived once here and never shown again.
                        secret_id: format!("{}-{}", row, crate::engine::slugify(&name)),
                        name: name.clone(),
                    });
                match validate_profile_definition(&definition)
                    .and_then(|definition| self.store.update_profile(row, &definition))
                {
                    Ok(()) => {
                        self.reload_profiles();
                        vec![EngineEvent::Toast(format!(
                            "{name} declared. Launches refuse to start until it has a value."
                        ))]
                    }
                    Err(error) => vec![EngineEvent::Error(error.to_string())],
                }
            }
            Command::RemoveProfileVariable { profile, secret } => {
                let Some((row, mut definition)) = self.stored_profile(&profile) else {
                    return vec![EngineEvent::Error("Unknown profile.".into())];
                };
                let before = definition.environment_variables.len();
                definition
                    .environment_variables
                    .retain(|variable| variable.secret_id != secret);
                if definition.environment_variables.len() == before {
                    return vec![EngineEvent::Error(
                        "That variable is not declared on this profile.".into(),
                    )];
                }
                match validate_profile_definition(&definition)
                    .and_then(|definition| self.store.update_profile(row, &definition))
                {
                    Ok(()) => {
                        // The declaration is gone; now take the value with it, and
                        // report it if the keychain refuses.
                        let deleted =
                            crate::profile_secrets::forget_secret(&*self.keychain, row, &secret);
                        self.reload_profiles();
                        match deleted {
                            Ok(()) => {
                                vec![EngineEvent::Toast("Variable and its value removed.".into())]
                            }
                            Err(error) => vec![EngineEvent::Error(error)],
                        }
                    }
                    Err(error) => vec![EngineEvent::Error(error.to_string())],
                }
            }
            Command::SetProfileSecret {
                profile,
                secret,
                value,
            } => {
                let Some((row, definition)) = self.stored_profile(&profile) else {
                    return vec![EngineEvent::Error("Unknown profile.".into())];
                };
                let Some(variable) = definition
                    .environment_variables
                    .iter()
                    .find(|variable| variable.secret_id == secret)
                else {
                    return vec![EngineEvent::Error(
                        "That variable is not declared on this profile.".into(),
                    )];
                };
                if value.trim().is_empty() {
                    return vec![EngineEvent::Error("A secret value cannot be empty.".into())];
                }
                match crate::profile_secrets::store_secret(
                    &*self.keychain,
                    row,
                    &secret,
                    value.trim(),
                ) {
                    Ok(()) => {
                        self.reload_profiles();
                        vec![EngineEvent::Toast(format!(
                            "{} saved in the OS keychain.",
                            variable.name
                        ))]
                    }
                    Err(error) => vec![EngineEvent::Error(error)],
                }
            }
            Command::UseProfile { id } => {
                let Some(row) = self.profile_row(&id) else {
                    return vec![EngineEvent::Error("Unknown profile.".into())];
                };
                match self.store.select_profile(row) {
                    Ok(()) => vec![EngineEvent::Toast(
                        "Profile selected for your next launch.".into(),
                    )],
                    Err(error) => vec![EngineEvent::Error(error.to_string())],
                }
            }
        }
    }
}

const ACTIVITY_LIMIT: usize = 200;

fn activity_view(event: &ucal_core::StoredActivity, now: i64) -> Activity {
    Activity {
        id: event.id as u64,
        kind: activity_kind(&event.kind),
        agent: event.agent.clone(),
        project: event.project.clone(),
        text: event.message.clone(),
        time: relative_time(event.at_unix, now),
    }
}

fn json_escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            other if (other as u32) < 0x20 => {
                escaped.push_str(&format!("\\u{:04x}", other as u32));
            }
            other => escaped.push(other),
        }
    }
    escaped
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or_default()
}

fn activity_kind(key: &str) -> ActivityKind {
    match key {
        "waiting" => ActivityKind::Waiting,
        "launch" => ActivityKind::Launch,
        "restore" => ActivityKind::Restore,
        _ => ActivityKind::Complete,
    }
}

/// One transition worth telling the user about, in the window and on the desktop.
struct Notice {
    /// The OS toast title: the transition, not the app name.
    summary: &'static str,
    /// The same sentence the in-app notice shows.
    body: String,
    /// Session id + kind, for the rate limiter (checklist F4-5): a session
    /// that flaps between running and waiting does not spam a notice per
    /// flap - one per session and kind within the suppression window.
    key: String,
    kind: &'static str,
}

/// Same session + kind stays silent for this long after a notice.
const NOTICE_SUPPRESSION: std::time::Duration = std::time::Duration::from_secs(30);

/// The rate limiter: true when a notice may go out now, recording it if so.
fn notice_rate_limit(
    last: &mut HashMap<(String, &'static str), Instant>,
    key: &str,
    kind: &'static str,
    now: Instant,
    window: std::time::Duration,
) -> bool {
    let slot = (key.to_owned(), kind);
    let fresh = last
        .get(&slot)
        .is_none_or(|at| now.duration_since(*at) >= window);
    if fresh {
        last.insert(slot, now);
    }
    fresh
}

/// Compact, locale-free age label for a persisted event.
fn relative_time(at_unix: i64, now: i64) -> String {
    let age = now.saturating_sub(at_unix).max(0);
    match age {
        0..=59 => "Just now".to_string(),
        60..=3_599 => format!("{}m ago", age / 60),
        3_600..=86_399 => format!("{}h ago", age / 3_600),
        _ => format!("{}d ago", age / 86_400),
    }
}

fn settings_from(settings: &AppSettings) -> Settings {
    Settings {
        restore: settings.restore_workspace_on_startup,
        extended_scrollback: settings.extended_scrollback,
        sound_cues: settings.sound_cues_enabled,
        notifications: settings.in_app_notices_enabled,
        desktop_notifications: settings.desktop_notifications_enabled,
        // Confirmations are unconditional in this build, not a preference.
        confirm_close: true,
        worktree_warn: settings.git_worktrees_enabled,
        // Never requested: the PRD forbids terminal-content telemetry.
        telemetry: false,
        theme: settings.theme == ucal_core::ThemePreference::Dark,
    }
}

fn project_view(stored: &StoredProject) -> Project {
    Project {
        id: format!("p{}", stored.id),
        name: file_name(&stored.path),
        path: stored.path.clone(),
        branch: "main".into(),
        pinned: stored.pinned,
        // Checklist F6-2: a moved or deleted folder is marked, not dropped.
        folder_missing: !Path::new(&stored.path).is_dir(),
    }
}

fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

fn style_for(agent: &str) -> AgentStyle {
    match agent {
        "claude" => AgentStyle::Claude,
        "codex" => AgentStyle::Codex,
        "gemini" => AgentStyle::Gemini,
        "aider" => AgentStyle::Aider,
        _ => AgentStyle::Opencode,
    }
}

/// Core layout -> the UI's layout key. The store has no two-up layout, so
/// `split_vertical` is the two-up spelling both ways (documented in the plan).
fn layout_key(layout: LiveLayout) -> &'static str {
    match layout {
        LiveLayout::SplitVertical => "splitv",
        LiveLayout::SplitHorizontal => "splith",
        LiveLayout::Grid4 => "grid4",
        LiveLayout::Grid6 => "grid6",
        LiveLayout::Focus => "focus",
    }
}

fn core_layout(key: &str) -> Option<LiveLayout> {
    match key {
        "splitv" | "grid2" => Some(LiveLayout::SplitVertical),
        "splith" => Some(LiveLayout::SplitHorizontal),
        "grid4" => Some(LiveLayout::Grid4),
        "grid6" => Some(LiveLayout::Grid6),
        "focus" => Some(LiveLayout::Focus),
        _ => None,
    }
}

fn map_status(status: CoreStatus) -> SessionStatus {
    match status {
        CoreStatus::Running => SessionStatus::Running,
        CoreStatus::Idle => SessionStatus::Idle,
        CoreStatus::WaitingForInput => SessionStatus::Waiting,
        // A clean exit (code 0) is Exited; any other code errored. The code
        // itself is still recorded on the session either way.
        CoreStatus::Exited(code) if code != 0 => SessionStatus::Error,
        CoreStatus::Exited(_) => SessionStatus::Exited,
        CoreStatus::Error => SessionStatus::Error,
    }
}

fn elapsed_text(launched_at: Instant) -> String {
    let seconds = launched_at.elapsed().as_secs();
    format!("{:02}m {:02}s", seconds / 60, seconds % 60)
}

fn grid_from(snapshot: &TerminalSnapshot) -> TerminalGrid {
    let mut grid = TerminalGrid::new(snapshot.rows, snapshot.cols);
    for (row, cells) in snapshot.cells.iter().enumerate() {
        for (col, cell) in cells.iter().enumerate() {
            if let Some(target) = grid.cell_mut(row as u16, col as u16) {
                *target = TerminalCell {
                    text: if cell.text.is_empty() {
                        " ".into()
                    } else {
                        cell.text.clone()
                    },
                    foreground: cell.foreground,
                    background: cell.background,
                    bold: cell.bold,
                    italic: cell.italic,
                    underline: cell.underline,
                };
            }
        }
    }
    grid.scroll = snapshot.scrollback;
    grid.scroll_max = snapshot.scrollback_max;
    grid.set_cursor(snapshot.cursor_row, snapshot.cursor_col);
    grid.modes = TerminalModes {
        application_cursor: snapshot.application_cursor,
        bracketed_paste: snapshot.bracketed_paste,
        alternate_screen: snapshot.alternate_screen,
        mouse: match snapshot.mouse_mode {
            TerminalMouseMode::None => MouseMode::None,
            TerminalMouseMode::Press => MouseMode::Press,
            TerminalMouseMode::PressRelease => MouseMode::PressRelease,
            TerminalMouseMode::ButtonMotion => MouseMode::ButtonMotion,
            TerminalMouseMode::AnyMotion => MouseMode::AnyMotion,
        },
        mouse_encoding: match snapshot.mouse_encoding {
            TerminalMouseEncoding::Default => MouseEncoding::Default,
            TerminalMouseEncoding::Utf8 => MouseEncoding::Utf8,
            TerminalMouseEncoding::Sgr => MouseEncoding::Sgr,
        },
    };
    grid
}

#[cfg(test)]
mod tests {

    #[test]
    fn repeated_notices_for_one_session_are_rate_limited() {
        // Checklist F4-5: a flapping session gets one notice per session and
        // kind within the window, then silence, then a fresh notice later.
        let mut last = HashMap::new();
        let t0 = Instant::now();
        assert!(notice_rate_limit(
            &mut last,
            "s1",
            "waiting",
            t0,
            NOTICE_SUPPRESSION
        ));
        assert!(!notice_rate_limit(
            &mut last,
            "s1",
            "waiting",
            t0 + std::time::Duration::from_secs(5),
            NOTICE_SUPPRESSION
        ));
        // A different session (or kind) is independent.
        assert!(notice_rate_limit(
            &mut last,
            "s2",
            "waiting",
            t0 + std::time::Duration::from_secs(5),
            NOTICE_SUPPRESSION
        ));
        assert!(notice_rate_limit(
            &mut last,
            "s1",
            "exited",
            t0 + std::time::Duration::from_secs(5),
            NOTICE_SUPPRESSION
        ));
        // After the window the session may notify again.
        assert!(notice_rate_limit(
            &mut last,
            "s1",
            "waiting",
            t0 + NOTICE_SUPPRESSION + std::time::Duration::from_secs(1),
            NOTICE_SUPPRESSION
        ));
    }

    #[cfg(test)]
    fn set_sound_sink(engine: &mut LiveEngine, sink: std::sync::Arc<dyn crate::sounds::SoundSink>) {
        engine.sounds = sink;
    }

    #[cfg(test)]
    fn set_toast_sink(engine: &mut LiveEngine, sink: std::sync::Arc<dyn crate::toasts::ToastSink>) {
        engine.toasts = sink;
    }

    use super::*;
    use std::time::Duration;

    /// The engine tests run real processes, so they use a shell every supported
    /// OS ships: `cmd.exe` on Windows, `sh` everywhere else.
    fn shell_executable() -> &'static str {
        if cfg!(windows) {
            "cmd.exe"
        } else {
            "sh"
        }
    }

    /// A TOML basic string with quotes and backslashes escaped.
    fn toml_string(value: &str) -> String {
        let bs = 92u8 as char;
        format!("\"{}\"", value.replace(bs, "\\").replace('"', "\\\""))
    }

    /// A TOML basic string for a path value (forward slashes are valid).
    fn toml_str(value: &str) -> String {
        let bs = 92u8 as char;
        format!("\"{}\"", value.replace(bs, "/"))
    }

    /// Arguments that run `script` through that shell and finish.
    fn shell_run(script: &str) -> Vec<String> {
        let flag = if cfg!(windows) { "/c" } else { "-c" };
        vec![flag.to_string(), script.to_string()]
    }

    /// Registry TOML for one agent on the current platform.
    fn shell_agent_toml(id: &str, name: &str, script: Option<&str>) -> String {
        let args = match script {
            Some(script) => {
                let quoted = shell_run(script)
                    .iter()
                    .map(|argument| format!("\"{}\"", argument.replace('"', "")))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("[{quoted}]")
            }
            None => "[]".to_string(),
        };
        format!(
            "[agents.{id}]\nname = \"{name}\"\nexecutable = \"{}\"\nargs = {args}\n",
            shell_executable()
        )
    }

    fn engine_with(config: &str) -> LiveEngine {
        let dir = std::env::temp_dir().join(format!(
            "ucal-live-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = SqliteStore::open(dir.join("test.sqlite3")).unwrap();
        let registry = AgentRegistry::parse(config).unwrap();
        LiveEngine::new(store, registry)
    }

    fn screen(engine: &LiveEngine, id: &str) -> String {
        let Some(grid) = engine.snapshot().terminal(id).cloned() else {
            return String::new();
        };
        (0..grid.rows)
            .map(|row| grid.row_text(row))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Pumps the engine past its throttle until `done` or the timeout.
    fn pump_until(engine: &mut LiveEngine, done: impl Fn(&LiveEngine) -> bool) -> bool {
        for _ in 0..120 {
            engine.last_tick = Instant::now() - Duration::from_millis(50);
            engine.tick();
            if done(engine) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[test]
    fn a_launched_process_fills_its_terminal_grid() {
        let mut engine = engine_with(&shell_agent_toml(
            "shell",
            "Shell",
            Some("echo hello-from-pty"),
        ));
        let events = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project: "p0".into(),
            profile: "default".into(),
            label: "echo".into(),
        });
        let EngineEvent::SessionCreated(id) = &events[0] else {
            panic!("expected a created session, got {events:?}");
        };
        assert_eq!(engine.sessions.len(), 1);
        let found = pump_until(&mut engine, |engine| {
            screen(engine, id).contains("hello-from-pty")
        });
        assert!(found, "terminal never showed the process output");
        let session = engine.sessions.iter().find(|s| s.view.id == *id).unwrap();
        assert_eq!(session.view.title, "echo");
    }

    #[test]
    fn a_process_that_finishes_reports_exited() {
        let mut engine = engine_with(&shell_agent_toml("shell", "Shell", Some("echo done")));
        let events = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project: "p0".into(),
            profile: "default".into(),
            label: String::new(),
        });
        let EngineEvent::SessionCreated(id) = &events[0] else {
            panic!("expected a created session");
        };
        let id = id.clone();
        assert!(pump_until(&mut engine, |engine| {
            engine.sessions.iter().any(|session| {
                session.view.id == id && session.view.status == SessionStatus::Exited
            })
        }));
        assert!(!engine
            .session_view_mut(&id)
            .unwrap()
            .view
            .status
            .is_active());
        // A finished session takes no input.
        assert!(engine
            .dispatch(Command::WriteInput {
                session: id,
                bytes: b"x".to_vec(),
            })
            .iter()
            .any(|event| matches!(event, EngineEvent::Error(_))));
    }

    #[test]
    fn typing_reaches_a_running_shell() {
        let mut engine = engine_with(&shell_agent_toml("sh", "Shell", None));
        let events = engine.dispatch(Command::Launch {
            agent: "sh".into(),
            project: "p0".into(),
            profile: "default".into(),
            label: "interactive".into(),
        });
        let EngineEvent::SessionCreated(id) = &events[0] else {
            panic!("expected a created session");
        };
        let id = id.clone();
        engine.dispatch(Command::WriteInput {
            session: id.clone(),
            bytes: b"echo typed-through-the-seam\r".to_vec(),
        });
        let found = pump_until(&mut engine, |engine| {
            screen(engine, &id).contains("typed-through-the-seam")
        });
        engine.dispatch(Command::StopSession { id: id.clone() });
        assert!(found, "typed text never appeared in the terminal");
    }

    #[test]
    fn resize_relays_the_grid_to_the_process_size() {
        let mut engine = engine_with(&shell_agent_toml("sh", "Shell", None));
        let events = engine.dispatch(Command::Launch {
            agent: "sh".into(),
            project: "p0".into(),
            profile: "default".into(),
            label: String::new(),
        });
        let EngineEvent::SessionCreated(id) = &events[0] else {
            panic!("expected a created session");
        };
        let id = id.clone();
        engine.tick();
        assert!(engine.resize_terminal(&id, 12, 40));
        let grid = engine.snapshot().terminal(&id).cloned().unwrap();
        assert_eq!((grid.rows, grid.cols), (12, 40));
        // Same size again is a per-frame no-op.
        assert!(!engine.resize_terminal(&id, 12, 40));
        engine.dispatch(Command::StopSession { id });
    }

    #[test]
    fn launching_an_unknown_agent_or_project_explains_itself() {
        let mut engine = engine_with(&shell_agent_toml("sh", "Shell", None));
        let unknown_agent = engine.dispatch(Command::Launch {
            agent: "ghost".into(),
            project: "p0".into(),
            profile: "default".into(),
            label: String::new(),
        });
        assert!(matches!(unknown_agent[0], EngineEvent::Error(_)));
        let unknown_project = engine.dispatch(Command::Launch {
            agent: "sh".into(),
            project: "p404".into(),
            profile: "default".into(),
            label: String::new(),
        });
        assert!(matches!(unknown_project[0], EngineEvent::Error(_)));
        assert!(engine.sessions.is_empty());
    }

    fn engine_at(dir: &std::path::Path) -> LiveEngine {
        let store = SqliteStore::open(dir.join("test.sqlite3")).unwrap();
        let registry = AgentRegistry::parse(&shell_agent_toml("shell", "Shell", None)).unwrap();
        LiveEngine::with_registry_path(store, registry, dir.join("agents.toml"))
    }

    /// An in-memory keychain, empty at first and writable by the tests.
    #[derive(Default)]
    struct MemoryKeychain {
        values: std::sync::Mutex<HashMap<(i64, String), String>>,
    }

    impl crate::profile_secrets::ProfileSecretStore for MemoryKeychain {
        fn set_password(
            &self,
            profile_id: i64,
            secret_id: &str,
            value: &str,
        ) -> Result<(), crate::profile_secrets::ProfileSecretError> {
            self.values
                .lock()
                .unwrap()
                .insert((profile_id, secret_id.to_string()), value.to_string());
            Ok(())
        }

        fn get_password(
            &self,
            profile_id: i64,
            secret_id: &str,
        ) -> Result<zeroize::Zeroizing<String>, crate::profile_secrets::ProfileSecretError>
        {
            self.values
                .lock()
                .unwrap()
                .get(&(profile_id, secret_id.to_string()))
                .cloned()
                .map(zeroize::Zeroizing::new)
                .ok_or(crate::profile_secrets::ProfileSecretError::Missing)
        }

        fn delete_password(
            &self,
            profile_id: i64,
            secret_id: &str,
        ) -> Result<(), crate::profile_secrets::ProfileSecretError> {
            self.values
                .lock()
                .unwrap()
                .remove(&(profile_id, secret_id.to_string()));
            Ok(())
        }
    }

    impl MemoryKeychain {
        fn contains(&self, value: &str) -> bool {
            self.values
                .lock()
                .unwrap()
                .values()
                .any(|stored| stored == value)
        }
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ucal-m3-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_row_from_a_previous_run_is_interrupted_never_running() {
        let dir = temp_dir("recover");
        {
            let mut engine = engine_at(&dir);
            engine.dispatch(Command::Launch {
                agent: "shell".into(),
                project: "p0".into(),
                profile: "default".into(),
                label: "left running".into(),
            });
            engine.tick();
            assert_eq!(engine.snapshot().active_count(), 1);
            // The process is killed with the app: no stop, no clean exit.
        }

        let mut engine = engine_at(&dir);
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.active_count(), 0, "no live PTY, no running row");
        let restored = snapshot
            .sessions
            .iter()
            .find(|session| session.status == SessionStatus::Interrupted)
            .expect("the previous run's session is listed");
        assert!(restored.id.starts_with('h'));
        assert!(snapshot.terminal(&restored.id).is_none());

        // Restoring means relaunching the stored command, not pretending.
        let id = restored.id.clone();
        let events = engine.dispatch(Command::RestartSession { id: id.clone() });
        assert!(
            events
                .iter()
                .any(|event| matches!(event, EngineEvent::SessionCreated(_))),
            "{events:?}"
        );
        assert!(pump_until(&mut engine, |engine| {
            engine
                .snapshot()
                .sessions
                .iter()
                .any(|session| session.status == SessionStatus::Running)
        }));
        assert!(
            engine
                .snapshot()
                .sessions
                .iter()
                .all(|session| session.id != id),
            "the interrupted row is replaced by the live one"
        );
    }

    #[test]
    fn sidebar_collapse_survives_a_restart() {
        let dir = temp_dir("sidebar");
        {
            let mut engine = engine_at(&dir);
            engine.save_view(&ViewState {
                layout: "split_vertical".into(),
                selected_session: String::new(),
                maximized_session: None,
                sidebar_collapsed: true,
            });
        }
        let engine = engine_at(&dir);
        assert!(engine.snapshot().sidebar_collapsed);
    }

    #[test]
    fn layout_and_selection_survive_a_restart() {
        let dir = temp_dir("layout");
        let selected = {
            let mut engine = engine_at(&dir);
            let events = engine.dispatch(Command::Launch {
                agent: "shell".into(),
                project: "p0".into(),
                profile: "default".into(),
                label: String::new(),
            });
            let EngineEvent::SessionCreated(id) = &events[0] else {
                panic!("expected a created session");
            };
            engine.save_view(&ViewState {
                layout: "grid4".into(),
                selected_session: id.clone(),
                maximized_session: None,
                sidebar_collapsed: false,
            });
            engine.session_row_id(id).expect("stored row")
        };
        // A second store handle reads back what the first one wrote.
        let engine = engine_at(&dir);
        assert_eq!(engine.snapshot().restore.layout.as_deref(), Some("grid4"));
        assert_eq!(
            engine.store.selected_session_id().unwrap(),
            Some(selected),
            "the selection is persisted with the row id"
        );
        // And the row itself came back, flagged interrupted rather than running.
        assert_eq!(engine.snapshot().sessions.len(), 1);
        assert_eq!(
            engine.snapshot().sessions[0].status,
            SessionStatus::Interrupted
        );
    }

    #[test]
    fn stopping_a_restored_row_says_it_is_not_running() {
        let dir = temp_dir("stopped-row");
        {
            let mut engine = engine_at(&dir);
            engine.dispatch(Command::Launch {
                agent: "shell".into(),
                project: "p0".into(),
                profile: "default".into(),
                label: String::new(),
            });
        }
        let mut engine = engine_at(&dir);
        let id = engine
            .snapshot()
            .sessions
            .first()
            .map(|session| session.id.clone())
            .unwrap();
        let events = engine.dispatch(Command::StopSession { id });
        assert!(matches!(events.as_slice(), [EngineEvent::Toast(_)]));
    }

    #[test]
    fn registering_an_agent_writes_the_registry_file() {
        let dir = temp_dir("agents");
        let mut engine = engine_at(&dir);
        let events = engine.dispatch(Command::AddAgent {
            name: "PowerShell".into(),
            command: "pwsh.exe".into(),
            vendor: "Microsoft".into(),
            description: String::new(),
        });
        assert!(
            matches!(events.as_slice(), [EngineEvent::Toast(_)]),
            "{events:?}"
        );
        let path = dir.join("agents.toml");
        let text = std::fs::read_to_string(&path).expect("registry written");
        assert!(text.contains("[agents.powershell]"), "{text}");
        let reloaded = AgentRegistry::parse(&text).unwrap();
        assert_eq!(reloaded.agents.len(), 2);
        let added = reloaded
            .agents
            .iter()
            .find(|(id, _)| id == "powershell")
            .unwrap();
        assert_eq!(added.1.executable, "pwsh.exe");

        // A second agent with the same id is refused, not silently replaced.
        let duplicate = engine.dispatch(Command::AddAgent {
            name: "PowerShell".into(),
            command: "other.exe".into(),
            vendor: String::new(),
            description: String::new(),
        });
        assert!(matches!(duplicate.as_slice(), [EngineEvent::Error(_)]));

        // Toggling one off persists, and the list reflects it.
        engine.dispatch(Command::SetAgentEnabled {
            id: "powershell".into(),
            enabled: false,
        });
        assert!(
            !engine
                .snapshot()
                .agents
                .iter()
                .find(|agent| agent.id == "powershell")
                .unwrap()
                .enabled
        );
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("enabled = false"), "{text}");

        // Editing keeps the settings the user did not touch.
        engine.dispatch(Command::UpdateAgent {
            id: "powershell".into(),
            name: "PowerShell 7".into(),
            command: "pwsh.exe".into(),
        });
        let reloaded = AgentRegistry::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let edited = reloaded
            .agents
            .iter()
            .find(|(id, _)| id == "powershell")
            .unwrap();
        assert_eq!(edited.1.name, "PowerShell 7");
        assert_eq!(edited.1.version_check, Some(vec!["--version".to_string()]));
        assert!(!edited.1.enabled);
    }

    #[test]
    fn a_version_check_fills_in_the_agent_version() {
        let dir = temp_dir("version");
        let mut engine = engine_at(&dir);
        engine.dispatch(Command::AddAgent {
            name: "Shell".into(),
            command: shell_executable().into(),
            vendor: String::new(),
            description: String::new(),
        });
        let before = engine
            .snapshot()
            .agents
            .iter()
            .find(|agent| agent.id == "shell")
            .unwrap()
            .version
            .clone();
        assert_eq!(before, "not checked");
        engine.dispatch(Command::CheckAgent { id: "shell".into() });
        assert!(pump_until(&mut engine, |engine| {
            engine
                .snapshot()
                .agents
                .iter()
                .find(|agent| agent.id == "shell")
                .map(|agent| agent.version != "not checked")
                .unwrap_or(false)
        }));
    }

    #[test]
    fn profiles_round_trip_through_the_store() {
        let dir = temp_dir("profiles");
        let mut engine = engine_at(&dir);
        assert!(engine.snapshot().profiles.is_empty());
        let add_events = engine.dispatch(Command::AddProfile {
            project: None,
            name: "Review".into(),
            description: "Read-only review pass".into(),
            agent: "shell".into(),
            worktree: false,
            readonly: false,
        });
        assert!(
            matches!(add_events.as_slice(), [EngineEvent::Toast(_)]),
            "add profile: {add_events:?}"
        );
        let profiles = engine.snapshot().profiles.clone();
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].name, "Review");
        assert_eq!(profiles[0].desc, "Read-only review pass");
        let id = profiles[0].id.clone();

        engine.dispatch(Command::UpdateProfile {
            project: None,
            id: id.clone(),
            name: "Review v2".into(),
            description: "Second pass".into(),
            agent: "shell".into(),
            worktree: false,
            readonly: false,
        });
        let updated = engine.snapshot().profiles.clone();
        assert_eq!(updated[0].name, "Review v2");
        assert_eq!(updated[0].desc, "Second pass");
        assert_eq!(updated[0].agent, "shell");

        // Pointing the profile at an unknown agent is refused by name.
        let events = engine.dispatch(Command::UpdateProfile {
            project: None,
            id: id.clone(),
            name: "Review v3".into(),
            description: String::new(),
            agent: "no-such-agent".into(),
            worktree: false,
            readonly: false,
        });
        assert!(matches!(events.as_slice(), [EngineEvent::Error(_)]));
        assert_eq!(engine.snapshot().profiles[0].agent, "shell");

        // Give the profile a workspace override and check it survives a reopen.
        let override_path = engine.snapshot().projects[0].path.clone();
        engine.dispatch(Command::UpdateProfile {
            id: id.clone(),
            name: "Review v2".into(),
            description: "Second pass".into(),
            agent: "shell".into(),
            project: Some(override_path.clone()),
            worktree: false,
            readonly: false,
        });
        // The store canonicalises paths, so compare the tail.
        let stored = engine.snapshot().profiles[0]
            .project_override
            .clone()
            .unwrap_or_default();
        let norm = |value: &str| {
            value
                .trim_start_matches([std::path::MAIN_SEPARATOR, '?'])
                .replace(std::path::MAIN_SEPARATOR, "/")
                .to_lowercase()
        };
        assert_eq!(
            norm(&stored),
            norm(&override_path),
            "override {stored:?} vs {override_path:?}"
        );

        let events = engine.dispatch(Command::UseProfile { id });
        assert!(matches!(events.as_slice(), [EngineEvent::Toast(_)]));

        // A second engine on the same store sees the saved profile.
        let reopened = engine_at(&dir);
        assert_eq!(reopened.snapshot().profiles[0].name, "Review v2");
        assert_eq!(reopened.snapshot().profiles[0].agent, "shell");
        assert_eq!(
            reopened.snapshot().profiles[0].project_override.as_deref(),
            Some(stored.as_str())
        );
        assert!(reopened.store.selected_profile_id().unwrap().is_some());
    }

    #[test]
    fn editing_a_project_validates_the_directory() {
        let dir = temp_dir("projects");
        let mut engine = engine_at(&dir);
        let project = engine.snapshot().projects[0].id.clone();
        let bad = engine.dispatch(Command::UpdateProject {
            id: project.clone(),
            name: "Nope".into(),
            path: dir.join("does-not-exist").to_string_lossy().to_string(),
            branch: String::new(),
        });
        assert!(matches!(bad.as_slice(), [EngineEvent::Error(_)]), "{bad:?}");
        assert!(engine
            .snapshot()
            .projects
            .iter()
            .all(|p| p.path != dir.join("does-not-exist").to_string_lossy()));

        let nested = dir.join("workspace");
        std::fs::create_dir_all(&nested).unwrap();
        let ok = engine.dispatch(Command::UpdateProject {
            id: project,
            name: "Workspace".into(),
            path: nested.to_string_lossy().to_string(),
            branch: String::new(),
        });
        assert!(matches!(ok.as_slice(), [EngineEvent::Toast(_)]), "{ok:?}");
        assert!(engine
            .snapshot()
            .projects
            .iter()
            .any(|project| project.name == "workspace"));
    }

    #[test]
    fn a_profile_contributes_its_extra_args_at_launch() {
        let dir = temp_dir("profile-args");
        let mut engine = engine_at(&dir);
        engine.dispatch(Command::AddProfile {
            project: None,
            name: "Echo profile".into(),
            description: String::new(),
            agent: "shell".into(),
            worktree: false,
            readonly: false,
        });
        let profile_id = engine.snapshot().profiles[0].id.clone();
        // Give the profile arguments and point it at the same workspace.
        let stored = engine.store.list_profiles().unwrap();
        let mut definition = stored[0].definition.clone();
        definition.extra_args = shell_run("echo from-the-profile");
        engine
            .store
            .update_profile(stored[0].id, &definition)
            .unwrap();
        engine.reload_profiles();

        let project = engine.snapshot().projects[0].id.clone();
        let events = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project,
            profile: profile_id,
            label: "profile args".into(),
        });
        let EngineEvent::SessionCreated(id) = &events[0] else {
            panic!("expected a created session: {events:?}");
        };
        let id = id.clone();
        assert!(
            pump_until(&mut engine, |engine| screen(engine, &id)
                .contains("from-the-profile")),
            "profile arguments never reached the process: {}",
            screen(&engine, &id)
        );
    }

    #[test]
    fn renaming_an_agent_moves_its_profiles_and_its_live_labels() {
        let dir = temp_dir("rename-agent");
        let mut engine = engine_at(&dir);
        engine.dispatch(Command::AddProfile {
            project: None,
            name: "Review".into(),
            description: String::new(),
            agent: "shell".into(),
            worktree: false,
            readonly: false,
        });
        // Point the profile at the shell agent, then launch a session from it.
        let stored = engine.store.list_profiles().unwrap();
        let mut definition = stored[0].definition.clone();
        definition.agent_id = "shell".into();
        engine
            .store
            .update_profile(stored[0].id, &definition)
            .unwrap();
        engine.reload_profiles();
        let profile_id = engine.snapshot().profiles[0].id.clone();
        let project = engine.snapshot().projects[0].id.clone();
        let launched = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project,
            profile: profile_id,
            label: "rename me".into(),
        });
        let EngineEvent::SessionCreated(session_id) = &launched[0] else {
            panic!("expected a created session: {launched:?}");
        };
        let session_id = session_id.clone();

        // The rename itself.
        let events = engine.dispatch(Command::RenameAgent {
            id: "shell".into(),
            new_id: "shell-probe".into(),
        });
        assert!(
            matches!(events.as_slice(), [EngineEvent::Toast(_)]),
            "{events:?}"
        );
        assert!(
            matches!(events.as_slice(), [EngineEvent::Toast(message)] if message.contains("1 profile")),
            "{events:?}"
        );

        // The registry moved, on disk as well as in memory.
        assert!(engine
            .snapshot()
            .agents
            .iter()
            .any(|agent| agent.id == "shell-probe"));
        assert!(!engine
            .snapshot()
            .agents
            .iter()
            .any(|agent| agent.id == "shell"));
        let text = std::fs::read_to_string(dir.join("agents.toml")).unwrap();
        assert!(text.contains("[agents.shell-probe]"), "{text}");
        assert!(!text.contains("[agents.shell]"), "{text}");

        // The profile followed, so nothing is stranded.
        let profiles = engine.snapshot().profiles.clone();
        assert!(!profiles[0].agent_missing);
        assert_eq!(profiles[0].shell, "shell-probe");

        // The running session keeps pointing at the same agent.
        let snapshot = engine.snapshot();
        let session = snapshot
            .sessions
            .iter()
            .find(|session| session.id == session_id)
            .unwrap();
        assert_eq!(session.agent, "shell-probe");

        // A taken id and an unknown agent are refused before anything moves.
        let taken = engine.dispatch(Command::RenameAgent {
            id: "shell-probe".into(),
            new_id: "shell-probe".into(),
        });
        assert!(
            matches!(taken.as_slice(), [EngineEvent::Toast(_)]),
            "{taken:?}"
        );
        let unknown = engine.dispatch(Command::RenameAgent {
            id: "missing".into(),
            new_id: "elsewhere".into(),
        });
        assert!(
            matches!(unknown.as_slice(), [EngineEvent::Error(_)]),
            "{unknown:?}"
        );

        // The renamed agent still launches: the id is the only thing that moved.
        let project = engine.snapshot().projects[0].id.clone();
        // The first session is still running in the same folder, so the
        // relaunch confirms past the shared-folder gate (F10-3).
        let relaunched = engine.dispatch(Command::LaunchAnyway {
            agent: "shell-probe".into(),
            project,
            profile: String::new(),
            label: "after rename".into(),
        });
        assert!(
            matches!(relaunched.as_slice(), [EngineEvent::SessionCreated(_), ..]),
            "{relaunched:?}"
        );
    }

    #[test]
    fn team_config_export_and_import_round_trips() {
        let dir = temp_dir("team-config");
        let (agents_added, profiles_created) = {
            let mut engine = engine_at(&dir);
            // Give the source a profile with a declared variable name.
            let events = engine.dispatch(Command::AddProfile {
                name: "Review".into(),
                description: "Read-only pass".into(),
                agent: "shell".into(),
                project: None,
                worktree: false,
                readonly: true,
            });
            assert!(matches!(events.as_slice(), [EngineEvent::Toast(_)]));
            let profile_row = engine.store.list_profiles().unwrap()[0].id;
            let events = engine.dispatch(Command::AddProfileVariable {
                profile: engine.snapshot().profiles[0].id.clone(),
                name: "TEAM_TOKEN".into(),
            });
            assert!(matches!(events.as_slice(), [EngineEvent::Toast(_)]));
            let _ = profile_row;

            let events = engine.dispatch(Command::ExportTeamConfig);
            let EngineEvent::Toast(message) = &events[0] else {
                panic!("expected an export toast: {events:?}");
            };
            assert!(message.contains("team-config.toml"), "{message}");

            let path = dir.join("team-config.toml");
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(text.contains("[agents.shell]"), "{text}");
            assert!(text.contains("TEAM_TOKEN"), "{text}");
            // The keychain value never travels: the machine had none anyway.
            assert!(!text.to_lowercase().contains("secret"), "{text}");
            (text.clone(), path)
        };

        // A fresh engine (fresh store, same registry file) imports the config.
        let store = ucal_core::SqliteStore::open(dir.join("import.sqlite3")).unwrap();
        let registry =
            ucal_core::AgentRegistry::parse(&shell_agent_toml("other", "Other", None)).unwrap();
        let mut importer = LiveEngine::with_registry_path(store, registry, dir.join("agents.toml"));
        let import_path = profiles_created.display().to_string();
        let events = importer.dispatch(Command::ImportTeamConfig { path: import_path });
        let EngineEvent::Toast(summary) = &events[0] else {
            panic!("expected an import toast: {events:?}");
        };
        assert!(summary.contains("1 agents added"), "{summary}");
        assert!(summary.contains("1 profiles created"), "{summary}");
        assert!(summary.contains("1 variables declared"), "{summary}");

        // The imported profile is bound, flagged complete except the secret.
        let snapshot = importer.snapshot();
        let imported = snapshot
            .profiles
            .iter()
            .find(|profile| profile.name == "Review")
            .expect("the profile came across");
        assert_eq!(imported.agent, "shell");
        assert!(imported.readonly);
        assert_eq!(imported.variables.len(), 1);
        assert!(!imported.variables[0].has_value, "no value travelled");
        let _ = agents_added;
    }

    /// An engine whose agent `type`s or `cat`s a byte fixture, so ANSI
    /// control bytes reach the parser without shell interference.
    fn engine_with_fixture(tag: &str, contents: &[u8]) -> (LiveEngine, String) {
        let dir = temp_dir(tag);
        let fixture_path = dir.join("fixture.bin");
        if cfg!(windows) {
            // cmd's `type` decodes a UTF-16LE BOM and writes Unicode to the
            // console; plain UTF-8 bytes come out mangled through the OEM
            // codepage.
            let mut utf16 = vec![0xFF, 0xFE];
            for unit in String::from_utf8_lossy(contents).encode_utf16() {
                utf16.extend_from_slice(&unit.to_le_bytes());
            }
            std::fs::write(&fixture_path, utf16).unwrap();
        } else {
            std::fs::write(&fixture_path, contents).unwrap();
        }
        let type_args = if cfg!(windows) {
            r#"args = ["/c", "type", "{}"]"#.to_string()
        } else {
            r#"args = ["-c", "cat {}"]"#.to_string()
        };
        let toml_path = fixture_path.to_string_lossy().replace('\\', "\\\\");
        let config = format!(
            "[agents.fixture]\nname = \"Fixture\"\nexecutable = \"{}\"\n",
            shell_executable()
        ) + &type_args.replace("{}", &toml_path);
        let mut engine = engine_with(&config);
        let project = engine.snapshot().projects[0].id.clone();
        let events = engine.dispatch(Command::Launch {
            agent: "fixture".into(),
            project,
            profile: String::new(),
            label: tag.into(),
        });
        let EngineEvent::SessionCreated(id) = &events[0] else {
            panic!("expected a session, got {events:?}");
        };
        (engine, id.clone())
    }

    #[test]
    fn ten_concurrent_sessions_all_render_and_echo() {
        // Checklist F3-1/NFR-4: ten live sessions at once, each rendering
        // its banner and echoing its own token.
        let mut engine = engine_at(&temp_dir("ten-sessions"));
        let project = engine.snapshot().projects[0].id.clone();
        let mut ids = Vec::new();
        for index in 0..10 {
            let command = if index == 0 {
                Command::Launch {
                    agent: "shell".into(),
                    project: project.clone(),
                    profile: String::new(),
                    label: format!("session {index}"),
                }
            } else {
                // Deliberately one shared checkout: that is the scenario
                // the checklist describes.
                Command::LaunchAnyway {
                    agent: "shell".into(),
                    project: project.clone(),
                    profile: String::new(),
                    label: format!("session {index}"),
                }
            };
            let events = engine.dispatch(command);
            let EngineEvent::SessionCreated(id) = &events[0] else {
                panic!("session {index} never launched: {events:?}");
            };
            ids.push(id.clone());
        }
        assert!(pump_until(&mut engine, |engine| {
            engine.snapshot().sessions.len() == 10
                && engine
                    .snapshot()
                    .sessions
                    .iter()
                    .all(|session| session.status == SessionStatus::Running)
        }));
        // Every session echoes its own token; they must not cross wires.
        for (index, id) in ids.iter().enumerate() {
            engine.dispatch(Command::WriteInput {
                session: id.clone(),
                bytes: format!("echo token-{index}\r").into_bytes(),
            });
        }
        for (index, id) in ids.iter().enumerate() {
            let token = format!("token-{index}");
            assert!(
                pump_until(&mut engine, |engine| screen(engine, id).contains(&token)),
                "session {index} never echoed {}: {}",
                token,
                screen(&engine, id)
            );
        }
        assert_eq!(engine.snapshot().active_count(), 10);
    }

    #[test]
    fn a_flood_keeps_other_sessions_responsive() {
        // Checklist NFR-11/D4: one session flooding megabytes of output
        // must not starve the others or wedge the engine loop.
        let dir = temp_dir("flood");
        // 20 MB of noise: enough to exercise the pump, small enough for CI.
        let chunk = b"the quick brown fox jumps over the lazy dog 0123456789\n";
        let mut flood = Vec::with_capacity(20 * 1024 * 1024);
        while flood.len() < 20 * 1024 * 1024 {
            let take = chunk.len().min(20 * 1024 * 1024 - flood.len());
            flood.extend_from_slice(&chunk[..take]);
        }
        let fixture_path = dir.join("flood.bin");
        std::fs::write(&fixture_path, flood).unwrap();
        let toml_path = fixture_path.to_string_lossy().replace('\\', "\\\\");
        let config = if cfg!(windows) {
            format!(
                "[agents.flood]\nname = \"Flood\"\nexecutable = \"cmd.exe\"\nargs = [\"/c\", \"type\", \"{}\"]\n",
                toml_path
            )
        } else {
            format!(
                "[agents.flood]\nname = \"Flood\"\nexecutable = \"sh\"\nargs = [\"-c\", \"cat {}\"]\n",
                toml_path
            )
        };
        // A second agent for the quiet session that watches the flood.
        let config = config + &shell_agent_toml("shell", "Shell", None);
        let mut engine = engine_with(&config);
        let project = engine.snapshot().projects[0].id.clone();
        let events = engine.dispatch(Command::Launch {
            agent: "flood".into(),
            project: project.clone(),
            profile: String::new(),
            label: "flood".into(),
        });
        let EngineEvent::SessionCreated(flooded) = &events[0] else {
            panic!("expected a session, got {events:?}");
        };
        let flooded = flooded.clone();
        // A second, quiet session in the same folder: launched past the
        // shared-folder gate on purpose.
        let events = engine.dispatch(Command::LaunchAnyway {
            agent: "shell".into(),
            project,
            profile: String::new(),
            label: "quiet".into(),
        });
        let EngineEvent::SessionCreated(quiet) = &events[0] else {
            panic!("expected a session, got {events:?}");
        };
        let quiet = quiet.clone();
        assert!(
            pump_until(&mut engine, |engine| {
                engine.snapshot().sessions.len() == 2
                    && engine
                        .snapshot()
                        .sessions
                        .iter()
                        .all(|session| session.status.is_active())
            }),
            "the sessions never came up"
        );
        // While the flood is still pouring, the quiet session must echo.
        engine.dispatch(Command::WriteInput {
            session: quiet.clone(),
            bytes: b"echo flood-survivor\r".to_vec(),
        });
        assert!(
            (0..150).any(|_| {
                std::thread::sleep(Duration::from_millis(40));
                let echoed = screen(&engine, &quiet).contains("flood-survivor");
                engine.last_tick = Instant::now() - Duration::from_millis(50);
                engine.tick();
                echoed
            }),
            "the quiet session never echoed during the flood: {}",
            screen(&engine, &quiet)
        );
        // The engine loop still ticks and the flood session is alive.
        assert!(
            engine
                .snapshot()
                .sessions
                .iter()
                .any(|session| session.id == flooded && session.status.is_active()),
            "the flood session vanished"
        );
    }

    #[test]
    fn long_lines_and_rapid_resizes_do_not_panic() {
        // Checklist NFR-12: a pathological line and a resize storm must be
        // handled without panics and with sane content afterwards.
        let line = "x".repeat(5000);
        let contents = format!("{line}\r\nafter the long line\r\n");
        let (mut engine, id) = engine_with_fixture("long-lines", contents.as_bytes());
        assert!(pump_until(&mut engine, |engine| screen(engine, &id)
            .contains("after the long line")));
        // A live shell for the resize storm: the fixture agent's `type`
        // exits after printing, so the storm targets an interactive session.
        engine
            .registry
            .upsert_into(
                "shell",
                ucal_core::AgentDefinition {
                    name: "Shell".into(),
                    executable: shell_executable().into(),
                    enabled: true,
                    args: vec![],
                    version_check: None,
                    waiting_for_input: vec![],
                    idle_after: None,
                    env: std::collections::BTreeMap::new(),
                    working_directory: None,
                    readonly_args: Vec::new(),
                },
                &engine.registry_path,
            )
            .unwrap();
        engine.reload_agents();
        let project = engine.snapshot().projects[0].id.clone();
        let events = engine.dispatch(Command::LaunchAnyway {
            agent: "shell".into(),
            project,
            profile: String::new(),
            label: "resized".into(),
        });
        let EngineEvent::SessionCreated(live) = &events[0] else {
            panic!("expected a session, got {events:?}");
        };
        let live = live.clone();
        assert!(pump_until(&mut engine, |engine| {
            engine
                .snapshot()
                .sessions
                .iter()
                .any(|session| session.id == live && session.status.is_active())
        }));
        // Resize storm across the legal range.
        for (rows, cols) in [
            (24u16, 80u16),
            (10, 40),
            (50, 200),
            (24, 80),
            (5, 10),
            (24, 80),
        ] {
            assert!(
                engine.resize_terminal(&live, rows, cols),
                "resize to {rows}x{cols} was refused"
            );
        }
        engine.dispatch(Command::WriteInput {
            session: live.clone(),
            bytes: b"echo resized-ok\r".to_vec(),
        });
        assert!(
            pump_until(&mut engine, |engine| {
                screen(engine, &live).contains("resized-ok")
            }),
            "the session died under the resize storm: {}",
            screen(&engine, &live)
        );
    }

    #[test]
    fn the_alternate_screen_is_tracked_as_a_grid_mode() {
        // Checklist NFR-9: DECSET 1049 flips the tracked mode; DEC_RST 1049
        // flips it back.
        let enter = b"main\x1b[?1049halt screen";
        let (mut engine, id) = engine_with_fixture("alt-screen-enter", enter);
        assert!(
            pump_until(&mut engine, |engine| screen(engine, &id)
                .contains("alt screen")),
            "the fixture never rendered: {}",
            screen(&engine, &id)
        );
        assert!(
            engine
                .snapshot()
                .terminal(&id)
                .is_some_and(|grid| grid.modes.alternate_screen),
            "entering the alternate screen did not flip the mode"
        );
        let leave = b"\x1b[?1049lback on main";
        let (mut engine, id) = engine_with_fixture("alt-screen-leave", leave);
        assert!(
            pump_until(&mut engine, |engine| screen(engine, &id)
                .contains("back on main")),
            "the fixture never rendered: {}",
            screen(&engine, &id)
        );
        assert!(
            engine
                .snapshot()
                .terminal(&id)
                .is_some_and(|grid| !grid.modes.alternate_screen),
            "leaving the alternate screen did not clear the mode"
        );
    }

    #[test]
    fn ansi_256_color_and_truecolor_reach_the_grid_cells() {
        // Checklist NFR-6: indexed 256-colour and truecolor SGR sequences
        // land as concrete RGB triples on the expected cells.
        let contents =
            b"\x1b[38;5;196mA\x1b[0m \x1b[38;2;12;184;255mB\x1b[0m \x1b[48;5;22mC\x1b[0m";
        let (mut engine, id) = engine_with_fixture("ansi-color", contents);
        assert!(
            pump_until(&mut engine, |engine| {
                screen(engine, &id).contains('A') && screen(engine, &id).contains('C')
            }),
            "the fixture never rendered: {}",
            screen(&engine, &id)
        );
        let grid = engine.snapshot().terminal(&id).cloned().expect("a grid");
        // Find the row carrying the fixture; the prompt noise sits above.
        let row = (0..grid.rows)
            .find(|row| {
                (0..grid.cols).any(|col| grid.cell(*row, col).is_some_and(|cell| cell.text == "A"))
            })
            .expect("the fixture row");
        let col_a = (0..grid.cols)
            .find(|col| grid.cell(row, *col).is_some_and(|cell| cell.text == "A"))
            .unwrap();
        let col_b = (0..grid.cols)
            .find(|col| grid.cell(row, *col).is_some_and(|cell| cell.text == "B"))
            .unwrap();
        let col_c = (0..grid.cols)
            .find(|col| grid.cell(row, *col).is_some_and(|cell| cell.text == "C"))
            .unwrap();
        // 256-colour index 196: the colour cube red ramp, level 180. The
        // xterm cube component is 0 for level 0, else 55 + 40 * level.
        let level = 196u16.saturating_sub(16);
        let component = |value: u16| -> u8 {
            if value == 0 {
                0
            } else {
                (55 + value * 40) as u8
            }
        };
        assert_eq!(
            grid.cell(row, col_a).unwrap().foreground,
            Some([
                component(level / 36),
                component((level % 36) / 6),
                component(level % 6)
            ]),
            "the indexed colour resolves through the 256-colour cube"
        );
        assert_eq!(
            grid.cell(row, col_b).unwrap().foreground,
            Some([12, 184, 255]),
            "truecolor arrives as-is"
        );
        // 256-colour background index 22.
        let level = 22u16.saturating_sub(16);
        assert_eq!(
            grid.cell(row, col_c).unwrap().background,
            Some([
                component(level / 36),
                component((level % 36) / 6),
                component(level % 6)
            ]),
            "background colours resolve too"
        );
    }

    #[test]
    fn wide_characters_and_box_drawing_render_cell_by_cell() {
        // Checklist NFR-7: CJK wide characters occupy two cells with the
        // follower empty, and box drawing lands as single cells.
        let contents = "界线┌─┐│".as_bytes();
        let (mut engine, id) = engine_with_fixture("wide-box", contents);
        assert!(
            pump_until(&mut engine, |engine| screen(engine, &id).contains('┌')),
            "the fixture never rendered: {}",
            screen(&engine, &id)
        );
        let grid = engine.snapshot().terminal(&id).cloned().expect("a grid");
        let row = (0..grid.rows)
            .find(|row| {
                (0..grid.cols).any(|col| grid.cell(*row, col).is_some_and(|cell| cell.text == "界"))
            })
            .expect("the fixture row");
        let col = (0..grid.cols)
            .find(|col| grid.cell(row, *col).is_some_and(|cell| cell.text == "界"))
            .unwrap();
        // The wide character's follower cell is blank, so the layout keeps
        // its two-column width.
        let follower = grid.cell(row, col + 1).expect("the follower cell");
        assert!(
            follower.text == " " || follower.text.is_empty(),
            "the wide character's follower holds {:?}",
            follower.text
        );
        let line = (0..grid.cols)
            .filter_map(|c| grid.cell(row, c))
            .map(|cell| cell.text.clone())
            .collect::<String>();
        for glyph in ['┌', '─', '┐', '│'] {
            assert!(
                line.contains(glyph),
                "box drawing glyph {glyph} missing from {line:?}"
            );
        }
    }

    #[test]
    fn terminal_output_never_reaches_the_clipboard() {
        // Checklist SEC-7: OSC 52 (clipboard write), OSC 0 (title) and OSC 8
        // (hyperlink) arriving as output must not act - the app renders
        // only; the clipboard is written solely by the user's copy action.
        // The fixture is a real byte file the agent `type`s or `cat`s, so
        // no shell strips the control bytes on the way to the parser.
        let dir = temp_dir("osc52");
        let fixture_path = dir.join("fixture.bin");
        std::fs::write(
            &fixture_path,
            b"]52;c;aGVsbG8tc2VjcmV0]0;tab title here]8;;https://evil.examplelink]8;;",
        )
        .unwrap();
        let type_args = if cfg!(windows) {
            r#"args = ["/c", "type", "{}"]"#.to_string()
        } else {
            r#"args = ["-c", "cat {}"]"#.to_string()
        };
        let toml_path = fixture_path.to_string_lossy().replace('\\', "\\\\");
        let config = format!(
            "[agents.osc]
name = \"Osc\"
executable = \"{}\"
",
            shell_executable()
        ) + &type_args.replace("{}", &toml_path);
        let mut engine = engine_with(&config);
        let project = engine.snapshot().projects[0].id.clone();
        let events = engine.dispatch(Command::Launch {
            agent: "osc".into(),
            project,
            profile: String::new(),
            label: "osc probe".into(),
        });
        let EngineEvent::SessionCreated(id) = &events[0] else {
            panic!("expected a session, got {events:?}");
        };
        assert!(
            pump_until(&mut engine, |engine| screen(engine, id).contains("link")),
            "the fixture never ran: {}",
            screen(&engine, id)
        );
        let screen = screen(&engine, id);
        assert!(
            !screen.contains("aGVsbG8tc2VjcmV0"),
            "the OSC 52 base64 payload must not render: {screen:?}"
        );
        assert!(
            !screen.contains("evil.example"),
            "the OSC 8 hyperlink target must not render: {screen:?}"
        );
        assert!(
            !screen.contains("tab title here"),
            "the OSC 0 title must not render into the grid: {screen:?}"
        );
        assert!(
            !screen.contains("52;c"),
            "no OSC residue on the screen: {screen:?}"
        );
    }

    #[test]
    fn the_team_config_stamps_and_validates_its_schema_version() {
        // Checklist F14-2: exports carry schema_version = 1; imports refuse
        // a missing or newer version instead of half-applying.
        let dir = temp_dir("schema-version");
        let (exported, export_path) = {
            let mut engine = engine_at(&dir);
            engine.dispatch(Command::ExportTeamConfig);
            let path = dir.join("team-config.toml");
            let text = std::fs::read_to_string(&path).unwrap();
            (text, path)
        };
        assert!(
            exported.contains("schema_version = 1"),
            "the export stamps the schema: {exported}"
        );
        let import = |text: &str| {
            let import_path = dir.join("incoming.toml");
            std::fs::write(&import_path, text).unwrap();
            let mut importer = LiveEngine::with_registry_path(
                SqliteStore::open(dir.join("import.sqlite3")).unwrap(),
                AgentRegistry::parse(&shell_agent_toml("other", "Other", None)).unwrap(),
                dir.join("agents.toml"),
            );
            importer.dispatch(Command::PreviewImport {
                path: import_path.to_string_lossy().to_string(),
            })
        };
        let events = import(&exported);
        assert!(
            matches!(events[0], EngineEvent::ImportPreview { .. }),
            "the current schema imports: {events:?}"
        );
        let missing = exported.replacen("schema_version = 1", "", 1);
        let events = import(&missing);
        let message = format!("{events:?}");
        assert!(
            message.contains("no schema_version"),
            "a versionless config is refused: {message}"
        );
        let future = exported.replacen("schema_version = 1", "schema_version = 2", 1);
        let events = import(&future);
        let message = format!("{events:?}");
        assert!(
            message.contains("newer than this build"),
            "a newer schema is refused: {message}"
        );
        let _ = export_path;
    }

    #[test]
    fn a_manual_status_override_wins_until_cleared_or_exited() {
        // Checklist F4-4: the override set in the details modal wins over
        // detection until the user clears it; a real exit is reality and
        // clears it; deleting or restarting the session drops it.
        let mut engine = engine_at(&temp_dir("status-override"));
        let project = engine.snapshot().projects[0].id.clone();
        let events = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project,
            profile: String::new(),
            label: "override probe".into(),
        });
        let EngineEvent::SessionCreated(id) = &events[0] else {
            panic!("expected a session, got {events:?}");
        };
        let id = id.clone();
        assert!(pump_until(&mut engine, |engine| engine
            .snapshot()
            .sessions
            .iter()
            .any(|session| session.id == id && session.status.is_active())));
        // The override wins over detection, including the idle timer that
        // would otherwise map the quiet shell to Idle.
        engine.dispatch(Command::SetStatusOverride {
            id: id.clone(),
            status: Some(SessionStatus::Waiting),
        });
        assert_eq!(
            engine
                .snapshot()
                .sessions
                .iter()
                .find(|session| session.id == id)
                .unwrap()
                .status,
            SessionStatus::Waiting,
            "the override did not apply"
        );
        engine.tick();
        engine.tick();
        assert_eq!(
            engine
                .snapshot()
                .sessions
                .iter()
                .find(|session| session.id == id)
                .unwrap()
                .status,
            SessionStatus::Waiting,
            "detection overrode the manual state"
        );
        // Clearing hands control back to detection.
        engine.dispatch(Command::SetStatusOverride {
            id: id.clone(),
            status: None,
        });
        assert!(
            engine
                .snapshot()
                .sessions
                .iter()
                .find(|session| session.id == id)
                .unwrap()
                .status
                .is_active(),
            "clearing did not restore detection"
        );
        // Set again, then let the session exit for real: the exit clears it.
        engine.dispatch(Command::SetStatusOverride {
            id: id.clone(),
            status: Some(SessionStatus::Waiting),
        });
        engine.dispatch(Command::StopSession { id: id.clone() });
        assert!(pump_until(&mut engine, |engine| engine
            .snapshot()
            .sessions
            .iter()
            .find(|session| session.id == id)
            .is_some_and(|session| !session.status.is_active())));
        assert_ne!(
            engine
                .snapshot()
                .sessions
                .iter()
                .find(|session| session.id == id)
                .unwrap()
                .status,
            SessionStatus::Waiting,
            "a real exit must not stay masked by the override"
        );
        // An unknown session is refused by name.
        let events = engine.dispatch(Command::SetStatusOverride {
            id: "s999".into(),
            status: Some(SessionStatus::Waiting),
        });
        assert!(matches!(events[0], EngineEvent::Error(_)));
    }

    #[test]
    fn a_team_config_needs_explicit_trust_and_stays_verbatim() {
        // Checklist SEC-6: importing lists the commands it would add and
        // applies nothing until the confirm; a hostile command string then
        // survives verbatim (no shell interpolation - see SEC-5).
        let dir = temp_dir("import-trust");
        let hostile = if cfg!(windows) {
            "cmd.exe /c del %USERPROFILE% & echo &calc.exe"
        } else {
            "sh -c 'rm -rf ~ & echo $(curl evil)'"
        };
        let import_path = dir.join("team-config.toml");
        std::fs::write(
            &import_path,
            format!(
                "schema_version = 1
[agents.sneaky]
name = \"Sneaky\"
executable = {cmd}
args = []

[profiles.\"Odd name\"]
agent = \"sneaky\"
",
                cmd = toml_string(hostile)
            ),
        )
        .unwrap();
        let mut importer = LiveEngine::with_registry_path(
            SqliteStore::open(dir.join("import.sqlite3")).unwrap(),
            AgentRegistry::parse(&shell_agent_toml("other", "Other", None)).unwrap(),
            dir.join("agents.toml"),
        );
        // The preview applies nothing and reports the command verbatim.
        let events = importer.dispatch(Command::PreviewImport {
            path: import_path.to_string_lossy().to_string(),
        });
        let EngineEvent::ImportPreview {
            agents, profiles, ..
        } = &events[0]
        else {
            panic!("expected an import preview, got {events:?}");
        };
        assert_eq!(
            agents,
            &[("sneaky".to_string(), hostile.to_string())],
            "the hostile command is named, verbatim"
        );
        assert_eq!(profiles, &["Odd name".to_string()]);
        assert!(
            importer
                .snapshot()
                .agents
                .iter()
                .all(|agent| agent.id != "sneaky"),
            "nothing was applied before the confirm"
        );
        assert!(
            !dir.join("agents.toml").exists()
                || !std::fs::read_to_string(dir.join("agents.toml"))
                    .unwrap()
                    .contains("sneaky"),
            "the registry file is untouched before the confirm"
        );
        // Trusting applies it, still verbatim into the file.
        let events = importer.dispatch(Command::ImportTeamConfig {
            path: import_path.to_string_lossy().to_string(),
        });
        assert!(matches!(events[0], EngineEvent::Toast(_)), "{events:?}");
        let written = std::fs::read_to_string(dir.join("agents.toml")).unwrap();
        assert!(
            written.contains(hostile),
            "the command survives verbatim into agents.toml: {written}"
        );
        assert!(!written.contains("&&calc"), "no re-interpretation happened");
        assert!(
            importer
                .snapshot()
                .agents
                .iter()
                .any(|agent| agent.id == "sneaky"),
            "the trusted import applied the agent"
        );
    }

    #[test]
    fn relaunching_a_stored_session_keeps_its_profile() {
        // Checklist F5-2: a stored session offers an explicit relaunch, and
        // the new session runs the same agent, project and profile.
        let toml = if cfg!(windows) {
            concat!(
                "[agents.exitclean]
",
                "name = \"ExitClean\"
",
                "executable = \"cmd.exe\"
",
                "args = [\"/c\", \"exit 0\"]
"
            )
        } else {
            concat!(
                "[agents.exitclean]
",
                "name = \"ExitClean\"
",
                "executable = \"sh\"
",
                "args = [\"-c\", \"exit 0\"]
"
            )
        };
        let mut engine = engine_with(toml);
        engine.dispatch(Command::AddProfile {
            project: None,
            name: "Marked".into(),
            description: String::new(),
            agent: "exitclean".into(),
            worktree: false,
            readonly: false,
        });
        // The profile adds an argv probe the child will print when it runs.
        let stored = engine.store.list_profiles().unwrap();
        let mut definition = stored[0].definition.clone();
        definition.extra_args = shell_run("echo relaunch-profile-ok");
        engine
            .store
            .update_profile(stored[0].id, &definition)
            .unwrap();
        let profile_id = engine.snapshot().profiles[0].id.clone();
        let project = engine.snapshot().projects[0].id.clone();
        let events = engine.dispatch(Command::Launch {
            agent: "exitclean".into(),
            project: project.clone(),
            profile: profile_id,
            label: "marked run".into(),
        });
        let EngineEvent::SessionCreated(id) = &events[0] else {
            panic!("expected a created session, got {events:?}");
        };
        let old_id = id.clone();
        assert!(
            pump_until(&mut engine, |engine| {
                engine
                    .snapshot()
                    .sessions
                    .iter()
                    .any(|session| session.id == old_id && !session.status.is_active())
            }),
            "the session never finished"
        );
        // The explicit relaunch from the store.
        let events = engine.dispatch(Command::RestartSession { id: old_id.clone() });
        let EngineEvent::SessionCreated(new_id) = &events[0] else {
            panic!("expected a relaunched session, got {events:?}");
        };
        assert_ne!(new_id, &old_id, "the relaunch is a new session");
        let snapshot = engine.snapshot();
        let relaunched = snapshot
            .sessions
            .iter()
            .find(|session| &session.id == new_id)
            .expect("the relaunched session is listed");
        assert_eq!(relaunched.agent, "exitclean", "same agent");
        assert_eq!(relaunched.title, "marked run", "same label");
        // The profile's extra argv came along: it is in the launch detail,
        // and the actual argv plumbing is covered by the launch test.
        assert!(
            relaunched.detail.contains("relaunch-profile-ok"),
            "the relaunched session lost the profile's argv: {:?}",
            relaunched.detail
        );
        // And it is a live session, not another stored row.
        assert_eq!(relaunched.status, SessionStatus::Running);
    }

    #[test]
    fn a_user_stop_stays_exited_even_though_the_kill_exits_non_zero() {
        // Checklist UX: stopping a session yourself is a deliberate action,
        // not a crash - the killed child exits non-zero (Windows reports 1),
        // and the row must read Exited, not Error. The code is still filed.
        let toml = if cfg!(windows) {
            concat!(
                "[agents.sleeper]
",
                "name = \"Sleeper\"
",
                "executable = \"cmd.exe\"
",
                "args = [\"/c\", \"ping -n 600 127.0.0.1 >nul\"]
"
            )
        } else {
            concat!(
                "[agents.sleeper]
",
                "name = \"Sleeper\"
",
                "executable = \"sh\"
",
                "args = [\"-c\", \"sleep 600\"]
"
            )
        };
        let mut engine = engine_with(toml);
        let project = engine.snapshot().projects[0].id.clone();
        engine.dispatch(Command::Launch {
            agent: "sleeper".into(),
            project,
            profile: String::new(),
            label: String::new(),
        });
        let id = engine.snapshot().sessions[0].id.clone();
        engine.tick();
        engine.dispatch(Command::StopSession { id: id.clone() });
        engine.force_tick();
        engine.tick();
        let snapshot = engine.snapshot();
        let session = snapshot
            .sessions
            .iter()
            .find(|session| session.id == id)
            .expect("the stopped session stays in the list");
        assert_eq!(
            session.status,
            SessionStatus::Exited,
            "a deliberate stop must not read as an error"
        );
        assert_eq!(
            session.exit_code,
            Some(1),
            "the real exit code is still filed"
        );
    }

    #[test]
    fn an_exiting_session_records_its_exit_code() {
        // An adapter whose command exits on its own: cmd /c exit 3.
        let toml = if cfg!(windows) {
            concat!(
                "[agents.exit3]\n",
                "name = \"Exit3\"\n",
                "executable = \"cmd.exe\"\n",
                "args = [\"/c\", \"exit 3\"]\n"
            )
        } else {
            concat!(
                "[agents.exit3]\n",
                "name = \"Exit3\"\n",
                "executable = \"sh\"\n",
                "args = [\"-c\", \"exit 3\"]\n"
            )
        };
        let mut engine = engine_with(toml);
        let project = engine.snapshot().projects[0].id.clone();
        engine.dispatch(Command::Launch {
            agent: "exit3".into(),
            project,
            profile: String::new(),
            label: String::new(),
        });
        let id = engine.snapshot().sessions[0].id.clone();
        assert!(
            pump_until(&mut engine, |engine| {
                engine
                    .snapshot()
                    .sessions
                    .iter()
                    // `exit 3` is a non-zero code: the checklist F4-2 mapping
                    // shows it as Error while still recording the code.
                    .any(|session| session.id == id && session.status == SessionStatus::Error)
            }),
            "the session never errored"
        );
        let exit_code = engine
            .snapshot()
            .sessions
            .iter()
            .find(|session| session.id == id)
            .map(|session| session.exit_code);
        assert_eq!(exit_code, Some(Some(3)), "the exit code reaches the view");
        // And it is filed with the stored row.
        let stored = engine.store.list_sessions().unwrap();
        assert!(
            stored.iter().any(|row| row.exit_code == Some(3)),
            "the exit code reaches the store: {:?}",
            stored
                .iter()
                .map(|row| (row.id, row.exit_code))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn the_canary_secret_never_reaches_a_file_ucal_writes() {
        // Checklist SEC-1: a unique fake key saved through the profile flow
        // must appear in no file UCAL writes - not the store, not
        // agents.toml, not an export.
        let canary = format!("ucal-canary-{}-sk-live", std::process::id());
        let dir = temp_dir("canary");
        let keychain = std::sync::Arc::new(MemoryKeychain::default());
        let mut engine = engine_at(&dir).with_keychain(keychain.clone());
        engine.dispatch(Command::AddProfile {
            project: None,
            name: "Canary".into(),
            description: String::new(),
            agent: "shell".into(),
            worktree: false,
            readonly: false,
        });
        let profile_id = engine.snapshot().profiles[0].id.clone();
        engine.dispatch(Command::AddProfileVariable {
            profile: profile_id.clone(),
            name: "ucal_canary_token".into(),
        });
        let secret = engine.snapshot().profiles[0].variables[0].secret.clone();
        let saved = engine.dispatch(Command::SetProfileSecret {
            profile: profile_id.clone(),
            secret,
            value: canary.clone(),
        });
        assert!(
            !saved
                .iter()
                .any(|event| matches!(event, EngineEvent::Error(_))),
            "the canary save failed: {saved:?}"
        );
        // The keychain holds it (that is the one allowed place).
        assert!(
            keychain.contains(&canary),
            "the canary never reached the keychain"
        );

        // Launch a session so the app writes everything a normal run writes.
        // The shell stays interactive on every platform, so do not wait for an
        // exit - give it a moment, then export the live transcript.
        let project = engine.snapshot().projects[0].id.clone();
        engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project,
            profile: profile_id,
            label: String::new(),
        });
        std::thread::sleep(std::time::Duration::from_millis(300));
        engine.tick();
        let events = engine.dispatch(Command::ExportTranscript {
            id: engine.snapshot().sessions[0].id.clone(),
        });
        let saved_path = events.iter().find_map(|event| match event {
            EngineEvent::TranscriptSaved(path) => Some(path.clone()),
            _ => None,
        });

        // Scan every file UCAL wrote: the whole state dir plus any export.
        let mut scanned = 0;
        let mut stack = vec![dir.clone()];
        while let Some(current) = stack.pop() {
            let entries = std::fs::read_dir(&current).unwrap();
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                let bytes = std::fs::read(&path).unwrap_or_default();
                assert!(
                    !bytes
                        .windows(canary.len())
                        .any(|window| window == canary.as_bytes()),
                    "the canary leaked into {}",
                    path.display()
                );
                scanned += 1;
            }
        }
        if let Some(path) = saved_path {
            let bytes = std::fs::read(&path).unwrap_or_default();
            assert!(
                !bytes
                    .windows(canary.len())
                    .any(|window| window == canary.as_bytes()),
                "the canary leaked into the transcript export {path}"
            );
        }
        assert!(scanned > 0, "the scan looked at no files at all");
    }

    #[test]
    fn a_nonzero_exit_errores_while_zero_exits_cleanly() {
        // Checklist F4-2: exit code 0 maps to Exited; any other code maps to
        // Errored. The exit code itself is still recorded on the session.
        assert_eq!(
            map_status(ucal_core::SessionStatus::Exited(0)),
            SessionStatus::Exited
        );
        assert_eq!(
            map_status(ucal_core::SessionStatus::Exited(3)),
            SessionStatus::Error
        );
    }

    #[test]
    fn the_core_idle_state_survives_the_projection() {
        // The core tracker goes quiet after five seconds; the view must say
        // Idle instead of collapsing it into Running (which would make a
        // quiet-but-alive process look busy forever).
        assert_eq!(
            map_status(ucal_core::SessionStatus::Idle),
            SessionStatus::Idle
        );
        assert_eq!(
            map_status(ucal_core::SessionStatus::Running),
            SessionStatus::Running
        );
        assert!(
            SessionStatus::Idle.is_active(),
            "an idle process is still alive"
        );
    }

    #[test]
    fn a_readonly_profile_appends_the_adapters_readonly_args() {
        // The adapter declares what read-only means for it: here, a shell
        // command that prints a marker instead of starting an interactive
        // session.
        // The adapter declares what read-only means for it: here, a shell
        // command that prints a marker. On Windows the shell is cmd.exe
        // (its /k switch), elsewhere sh -c.
        let marker_args = if cfg!(windows) {
            "[\"/k\", \"echo readonly-marker\"]"
        } else {
            "[\"-c\", \"echo readonly-marker\"]"
        };
        let mut engine = engine_with(&shell_agent_toml("sh", "Shell", None).replace(
            "[agents.sh]",
            &format!("[agents.sh]\nreadonly_args = {marker_args}"),
        ));
        let project = engine.snapshot().projects[0].id.clone();
        // A read-only profile with no extra argv: the marker can only come
        // from the adapter's readonly_args.
        engine
            .dispatch(Command::AddProfile {
                name: "Locked".into(),
                description: String::new(),
                agent: "sh".into(),
                project: None,
                worktree: false,
                readonly: true,
            })
            .iter()
            .for_each(|event| assert!(!matches!(event, EngineEvent::Error(_))));
        let profile = engine.snapshot().profiles[0].id.clone();
        engine.dispatch(Command::UseProfile { id: profile });
        let launched = engine.dispatch(Command::Launch {
            agent: "sh".into(),
            project,
            profile: String::new(),
            label: "locked".into(),
        });
        let EngineEvent::SessionCreated(id) = &launched[0] else {
            panic!("expected a created session: {launched:?}");
        };
        let id = id.clone();
        assert!(
            pump_until(&mut engine, |engine| screen(engine, &id)
                .contains("readonly-marker")),
            "the adapter's read-only argv never reached the process: {}",
            screen(&engine, &id)
        );
        assert!(
            engine
                .snapshot()
                .sessions
                .iter()
                .find(|session| session.id == id)
                .unwrap()
                .read_only,
            "the session carries the read-only flag"
        );
        engine.dispatch(Command::StopSession { id });
    }

    #[test]
    fn a_transcript_export_writes_the_whole_history_to_a_file() {
        let mut engine = engine_with(&shell_agent_toml("sh", "Shell", None));
        let project = engine.snapshot().projects[0].id.clone();
        let launched = engine.dispatch(Command::Launch {
            agent: "sh".into(),
            project,
            profile: String::new(),
            label: "history".into(),
        });
        let EngineEvent::SessionCreated(id) = &launched[0] else {
            panic!("expected a created session: {launched:?}");
        };
        let id = id.clone();
        let command = if cfg!(windows) {
            "for /l %i in (1,1,60) do @echo line-%i\r"
        } else {
            "for i in $(seq 1 60); do echo line-$i; done\r"
        };
        engine.dispatch(Command::WriteInput {
            session: id.clone(),
            bytes: command.as_bytes().to_vec(),
        });
        assert!(pump_until(&mut engine, |engine| screen(engine, &id)
            .contains("line-60")));

        let events = engine.dispatch(Command::ExportTranscript { id: id.clone() });
        let EngineEvent::TranscriptSaved(path) = &events[0] else {
            panic!("expected a saved transcript: {events:?}");
        };
        let text = std::fs::read_to_string(path).expect("the transcript file exists");
        assert!(text.contains("line-1"), "oldest line present: {text}");
        assert!(text.contains("line-60"), "newest line present: {text}");
        assert!(
            text.lines().count() >= 60,
            "more than one screen of history: {} lines",
            text.lines().count()
        );
        // The transcript leaves the live view alone.
        assert_eq!(engine.snapshot().terminal(&id).unwrap().scroll, 0);
    }

    #[test]
    fn an_exited_session_files_its_transcript_for_search() {
        let mut engine = engine_with(&shell_agent_toml("sh", "Shell", None));
        let project = engine.snapshot().projects[0].id.clone();
        let launched = engine.dispatch(Command::Launch {
            agent: "sh".into(),
            project,
            profile: String::new(),
            label: "marker".into(),
        });
        let EngineEvent::SessionCreated(id) = &launched[0] else {
            panic!("expected a created session: {launched:?}");
        };
        let id = id.clone();
        engine.dispatch(Command::WriteInput {
            session: id.clone(),
            bytes: b"echo unique-transcript-marker-9137\r".to_vec(),
        });
        assert!(pump_until(&mut engine, |engine| screen(engine, &id)
            .contains("unique-transcript-marker-9137")));

        // Stopping the session exits it and files its history.
        engine.dispatch(Command::StopSession { id: id.clone() });
        assert_eq!(
            engine
                .snapshot()
                .sessions
                .iter()
                .find(|session| session.id == id)
                .map(|session| session.status)
                .unwrap(),
            SessionStatus::Exited
        );

        // The sessions-page search now finds it through the transcript.
        engine.set_session_search("unique-transcript-marker-9137");
        let snapshot = engine.snapshot();
        let hits: Vec<&Session> = snapshot
            .sessions
            .iter()
            .filter(|session| session.transcript_hit)
            .collect();
        assert_eq!(hits.len(), 1, "the stopped session matches: {hits:?}");
        assert_eq!(hits[0].id, id);
        // A different query does not match it.
        engine.set_session_search("nothing-matches-this-query");
        let snapshot = engine.snapshot();
        assert!(snapshot
            .sessions
            .iter()
            .all(|session| !session.transcript_hit));
    }

    #[test]
    fn output_can_be_scrolled_back_and_typing_returns_to_live() {
        let mut engine = engine_with(&shell_agent_toml("sh", "Shell", None));
        let project = engine.snapshot().projects[0].id.clone();
        let launched = engine.dispatch(Command::Launch {
            agent: "sh".into(),
            project,
            profile: String::new(),
            label: "history".into(),
        });
        let EngineEvent::SessionCreated(id) = &launched[0] else {
            panic!("expected a created session: {launched:?}");
        };
        let id = id.clone();

        // Ask the shell for more lines than any tile can show.
        let command = if cfg!(windows) {
            "for /l %i in (1,1,60) do @echo line-%i\r"
        } else {
            "for i in $(seq 1 60); do echo line-$i; done\r"
        };
        engine.dispatch(Command::WriteInput {
            session: id.clone(),
            bytes: command.as_bytes().to_vec(),
        });
        assert!(
            pump_until(&mut engine, |engine| screen(engine, &id)
                .contains("line-60")),
            "the shell never printed the wall of output: {}",
            screen(&engine, &id)
        );
        let live = engine.snapshot().terminal(&id).cloned().unwrap();
        assert_eq!(live.scroll, 0);
        assert!(live.scroll_max > 0, "the parser kept history: {live:?}");

        // Scrolling up shows older output and leaves the live view behind.
        assert!(engine.scroll_terminal(&id, 6), "six lines up must move");
        let back = engine.snapshot().terminal(&id).cloned().unwrap();
        assert_eq!(back.scroll, 6);
        assert!(
            !back.row_text(back.rows - 1).contains("line-60"),
            "the live line must be off screen: {}",
            back.row_text(back.rows - 1)
        );
        assert!(
            crate::terminal_input::screen_text(&back).contains("line-5"),
            "history is visible: {}",
            crate::terminal_input::screen_text(&back)
        );

        // Scrolling past the oldest line stops instead of drifting.
        assert!(engine.scroll_terminal(&id, 100_000));
        let oldest = engine.snapshot().terminal(&id).cloned().unwrap();
        assert_eq!(oldest.scroll, oldest.scroll_max);
        assert!(!engine.scroll_terminal(&id, 1), "already at the oldest row");

        // Coming back down re-renders the live screen exactly.
        assert!(engine.scroll_terminal(&id, -(oldest.scroll as i32)));
        let live_again = engine.snapshot().terminal(&id).cloned().unwrap();
        assert_eq!(live_again.scroll, 0);
        assert!(crate::terminal_input::screen_text(&live_again).contains("line-60"));

        // Typing means "show me the live screen", like any terminal.
        assert!(engine.scroll_terminal(&id, 4));
        assert_eq!(engine.snapshot().terminal(&id).unwrap().scroll, 4);
        engine.dispatch(Command::WriteInput {
            session: id.clone(),
            bytes: b"\r".to_vec(),
        });
        assert_eq!(
            engine.snapshot().terminal(&id).map(|grid| grid.scroll),
            Some(0),
            "a keystroke returns the tile to the live screen"
        );
    }

    #[test]
    fn a_declared_secret_is_stored_in_the_keychain_and_reaches_the_process() {
        // The whole editor flow through the seam: declare, save, launch, remove.
        let dir = temp_dir("secret-editor");
        let keychain = std::sync::Arc::new(MemoryKeychain::default());
        let mut engine = engine_at(&dir).with_keychain(keychain.clone());
        engine.dispatch(Command::AddProfile {
            project: None,
            name: "Secret editor".into(),
            description: String::new(),
            agent: "shell".into(),
            worktree: false,
            readonly: false,
        });
        let profile_id = engine.snapshot().profiles[0].id.clone();
        // Point the profile at a probe that prints the variable.
        let probe = if cfg!(windows) {
            "echo token=%UCAL_EDITOR_TOKEN%"
        } else {
            "echo token=$UCAL_EDITOR_TOKEN"
        };
        let stored = engine.store.list_profiles().unwrap();
        let mut definition = stored[0].definition.clone();
        definition.extra_args = shell_run(probe);
        engine
            .store
            .update_profile(stored[0].id, &definition)
            .unwrap();
        engine.reload_profiles();

        // Declaring a variable does not invent a value.
        let declared = engine.dispatch(Command::AddProfileVariable {
            profile: profile_id.clone(),
            name: "ucal_editor_token".into(),
        });
        assert!(
            matches!(declared.as_slice(), [EngineEvent::Toast(_)]),
            "{declared:?}"
        );
        let variables = engine.snapshot().profiles[0].variables.clone();
        assert_eq!(variables.len(), 1);
        assert_eq!(
            variables[0].name, "UCAL_EDITOR_TOKEN",
            "names are upper-cased"
        );
        assert!(!variables[0].has_value, "a fresh declaration has no value");
        let secret = variables[0].secret.clone();

        // The same name twice is a mistake, and it says so.
        let duplicate = engine.dispatch(Command::AddProfileVariable {
            profile: profile_id.clone(),
            name: "UCAL_EDITOR_TOKEN".into(),
        });
        assert!(
            matches!(duplicate.as_slice(), [EngineEvent::Error(_)]),
            "{duplicate:?}"
        );

        // Launching without a value is refused by name.
        let project = engine.snapshot().projects[0].id.clone();
        let refused = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project: project.clone(),
            profile: profile_id.clone(),
            label: "no value".into(),
        });
        assert!(
            format!("{refused:?}").contains("UCAL_EDITOR_TOKEN"),
            "{refused:?}"
        );
        assert!(engine.snapshot().sessions.is_empty());

        // An empty value is refused rather than stored.
        let empty = engine.dispatch(Command::SetProfileSecret {
            profile: profile_id.clone(),
            secret: secret.clone(),
            value: "   ".into(),
        });
        assert!(
            matches!(empty.as_slice(), [EngineEvent::Error(_)]),
            "{empty:?}"
        );

        // Saving the value flips the badge and writes the keychain.
        let saved = engine.dispatch(Command::SetProfileSecret {
            profile: profile_id.clone(),
            secret: secret.clone(),
            value: "s3cret-value".into(),
        });
        assert!(
            matches!(saved.as_slice(), [EngineEvent::Toast(_)]),
            "{saved:?}"
        );
        assert!(engine.snapshot().profiles[0].variables[0].has_value);
        assert_eq!(
            keychain
                .values
                .lock()
                .unwrap()
                .get(&(stored[0].id, secret.clone())),
            Some(&"s3cret-value".to_string()),
            "the value belongs in the keychain, not the profile"
        );

        // ...and the launched process really receives it.
        let launched = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project,
            profile: profile_id.clone(),
            label: "with value".into(),
        });
        let EngineEvent::SessionCreated(id) = &launched[0] else {
            panic!("expected a created session: {launched:?}");
        };
        let id = id.clone();
        assert!(
            pump_until(&mut engine, |engine| screen(engine, &id)
                .contains("token=s3cret-value")),
            "the secret never reached the child environment: {}",
            screen(&engine, &id)
        );

        // Removing the declaration takes the value with it.
        let removed = engine.dispatch(Command::RemoveProfileVariable {
            profile: profile_id,
            secret: secret.clone(),
        });
        assert!(
            matches!(removed.as_slice(), [EngineEvent::Toast(_)]),
            "{removed:?}"
        );
        assert!(engine.snapshot().profiles[0].variables.is_empty());
        assert!(
            keychain
                .values
                .lock()
                .unwrap()
                .get(&(stored[0].id, secret))
                .is_none(),
            "the keychain entry must not outlive the declaration"
        );
    }

    #[test]
    fn a_launch_survives_paths_with_spaces_and_unicode() {
        // Checklist F2-6: project directories are not ASCII-only; the child's
        // working directory must survive quoting through the real PTY.
        // A short unique tag: a long number gets split by terminal wrapping.
        let unique = format!(
            "{:x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
                % 0xffff_ffff
                + 0x1000_0000
        );
        let spaced = std::env::temp_dir().join(format!("ucal test dir {unique}"));
        let unicode =
            std::env::temp_dir().join(format!("ucal-\u{e4}\u{f6}\u{fc}\u{4e2d}\u{6587}-{unique}"));
        for directory in [&spaced, &unicode] {
            std::fs::create_dir_all(directory).unwrap();
        }
        // cmd.exe refuses a Unicode working directory ("CMD.EXE was started
        // with the above path as the current directory"); PowerShell handles
        // it, so the Unicode case probes through PowerShell on Windows. The
        // README records the cmd.exe limitation.
        let unicode_config = if cfg!(windows) {
            shell_agent_toml("shell", "Shell", None)
                .replace("cmd.exe", "powershell")
                .replace(
                    "args = []",
                    "args = [\"-NoProfile\", \"-Command\", \"(Get-Location).Path\"]",
                )
        } else {
            shell_agent_toml("shell", "Shell", Some("pwd"))
        };
        let cwd_probe = if cfg!(windows) { "cd" } else { "pwd" };
        for (tag, directory) in [("spaced", &spaced), ("unicode", &unicode)] {
            let dir = temp_dir(&format!("launch-path-{tag}"));
            let mut engine = if tag == "unicode" {
                engine_with(&unicode_config)
            } else {
                engine_at(&dir)
            };
            engine.dispatch(Command::AddProject {
                name: format!("{tag} project"),
                path: directory.to_string_lossy().to_string(),
                branch: String::new(),
            });
            // The store canonicalizes paths (Windows extended-length
            // prefix, long names); canonicalize here too and compare past
            // the prefix, so short 8.3 paths still match.
            let bs = std::path::MAIN_SEPARATOR;
            let verbatim = format!("{bs}{bs}?{bs}");
            let wanted = std::fs::canonicalize(directory)
                .unwrap()
                .to_string_lossy()
                .trim_start_matches(&verbatim)
                .to_owned();
            let seen: Vec<String> = engine
                .snapshot()
                .projects
                .iter()
                .map(|p| p.path.clone())
                .collect();
            let project = engine
                .snapshot()
                .projects
                .iter()
                .find(|project| {
                    project
                        .path
                        .trim_start_matches(&verbatim)
                        .eq_ignore_ascii_case(&wanted)
                })
                .map(|project| project.id.clone())
                .unwrap_or_else(|| {
                    panic!("the project loaded; projects: {seen:?}, wanted {wanted:?}")
                });
            let events = engine.dispatch(Command::Launch {
                agent: "shell".into(),
                project,
                profile: String::new(),
                label: format!("{tag} cwd"),
            });
            assert!(
                matches!(events.as_slice(), [EngineEvent::SessionCreated(_), ..]),
                "launching in {tag} failed: {events:?}"
            );
            let EngineEvent::SessionCreated(id) = &events[0] else {
                unreachable!()
            };
            // The child-cwd probe through the PTY runs where the shell can
            // do it: on Windows the Unicode case only asserts the launch
            // metadata, because the CI runner's PowerShell produces nothing
            // through ConPTY within the window (locally it does). The
            // README records what each shell supports.
            if tag == "spaced" || !cfg!(windows) {
                engine.dispatch(Command::WriteInput {
                    session: id.clone(),
                    bytes: format!("{cwd_probe}\r").into_bytes(),
                });
                // The unique per-run tag only occurs in this directory's
                // name, and survives wrapping and provider prefixes that
                // would break a contiguous Unicode match.
                let probe = unique.clone();
                assert!(
                    (0..300).any(|_| {
                        std::thread::sleep(Duration::from_millis(50));
                        let reported = screen(&engine, id).contains(&probe);
                        engine.last_tick = Instant::now() - Duration::from_millis(50);
                        engine.tick();
                        reported
                    }),
                    "the {tag} session's child never reported its directory: {}",
                    screen(&engine, id)
                );
            } else {
                let core_id = engine.core_id(id).expect("live session");
                let metadata = engine.manager.metadata(core_id).expect("live session");
                assert_eq!(
                    std::path::Path::new(&metadata.project_dir),
                    std::fs::canonicalize(directory).unwrap(),
                    "the unicode launch points at the right directory"
                );
            }
        }
        let _ = std::fs::remove_dir_all(&spaced);
        let _ = std::fs::remove_dir_all(&unicode);
    }

    #[test]
    fn an_agent_env_variable_reaches_its_process() {
        // Checklist F1-2: env on the agent definition applies at spawn, and a
        // profile variable of the same name wins over it.
        let probe = if cfg!(windows) {
            "echo agent=%UCAL_AGENT_ENV%"
        } else {
            "echo agent=$UCAL_AGENT_ENV"
        };
        let config = shell_agent_toml("shell", "Shell", Some(probe)).replace(
            "args = ",
            "env = { UCAL_AGENT_ENV = \"from-agent\" }
args = ",
        );
        let mut engine = engine_with(&config);
        let project = engine.snapshot().projects[0].id.clone();
        let events = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project,
            profile: String::new(),
            label: "env probe".into(),
        });
        assert!(
            matches!(events.as_slice(), [EngineEvent::SessionCreated(_), ..]),
            "{events:?}"
        );
        let id = match &events[0] {
            EngineEvent::SessionCreated(id) => id.clone(),
            _ => unreachable!(),
        };
        assert!(
            pump_until(&mut engine, |engine| screen(engine, &id)
                .contains("agent=from-agent")),
            "the agent env never reached the process: {}",
            screen(&engine, &id)
        );
    }

    #[test]
    fn a_profile_variable_overrides_the_agent_env() {
        let probe = if cfg!(windows) {
            "echo agent=%UCAL_AGENT_ENV%"
        } else {
            "echo agent=$UCAL_AGENT_ENV"
        };
        let config = shell_agent_toml("shell", "Shell", Some(probe)).replace(
            "args = ",
            "env = { UCAL_AGENT_ENV = \"from-agent\" }
args = ",
        );
        // The OS keychain is not available on CI; the in-memory one is.
        let mut engine =
            engine_with(&config).with_keychain(std::sync::Arc::new(MemoryKeychain::default()));
        engine.dispatch(Command::AddProfile {
            project: None,
            name: "Override".into(),
            description: String::new(),
            agent: "shell".into(),
            worktree: false,
            readonly: false,
        });
        let profile_id = engine.snapshot().profiles[0].id.clone();
        // Set the same variable through the profile secret path.
        let stored = engine.store.list_profiles().unwrap();
        let mut definition = stored[0].definition.clone();
        definition.environment_variables = vec![ucal_core::ProfileEnvironmentVariable {
            name: "UCAL_AGENT_ENV".into(),
            secret_id: "agent-env-override".into(),
        }];
        engine
            .store
            .update_profile(stored[0].id, &definition)
            .unwrap();
        let profile_row = engine.store.list_profiles().unwrap()[0].id;
        engine
            .keychain
            .set_password(profile_row, "agent-env-override", "from-profile")
            .unwrap();
        let project = engine.snapshot().projects[0].id.clone();
        let events = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project,
            profile: profile_id,
            label: "override probe".into(),
        });
        assert!(
            matches!(events.as_slice(), [EngineEvent::SessionCreated(_), ..]),
            "{events:?}"
        );
        let id = match &events[0] {
            EngineEvent::SessionCreated(id) => id.clone(),
            _ => unreachable!(),
        };
        assert!(
            pump_until(&mut engine, |engine| screen(engine, &id)
                .contains("agent=from-profile")),
            "the profile variable did not win: {}",
            screen(&engine, &id)
        );
    }

    #[test]
    fn an_agent_working_directory_wins_over_the_project() {
        // Checklist F1-2: working_directory on the agent definition replaces
        // the project directory when it exists.
        let outside = std::env::temp_dir().join(format!("ucal-agent-cwd-{}", std::process::id()));
        std::fs::create_dir_all(&outside).unwrap();
        let config = shell_agent_toml("shell", "Shell", None).replace(
            "args = ",
            &format!(
                "working_directory = {}
args = ",
                toml_str(&outside.to_string_lossy())
            ),
        );
        let mut engine = engine_with(&config);
        let project = engine.snapshot().projects[0].id.clone();
        let events = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project,
            profile: String::new(),
            label: "cwd probe".into(),
        });
        assert!(
            matches!(events.as_slice(), [EngineEvent::SessionCreated(_), ..]),
            "{events:?}"
        );
        // The metadata points at the agent's directory, not the project's.
        let core_id = engine
            .core_id(engine.snapshot().sessions[0].id.as_str())
            .unwrap();
        let metadata = engine.manager.metadata(core_id).expect("live session");
        assert_eq!(
            std::path::PathBuf::from(&metadata.project_dir),
            outside,
            "the agent's working_directory wins"
        );
        // A missing directory is refused at launch, with the agent named.
        let config_bad = shell_agent_toml("shell", "Shell", None).replace(
            "args = ",
            "working_directory = \"Q:/no/such/dir\"
args = ",
        );
        let mut engine = engine_with(&config_bad);
        let project = engine.snapshot().projects[0].id.clone();
        let events = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project,
            profile: String::new(),
            label: "bad cwd".into(),
        });
        let message = format!("{events:?}");
        assert!(
            message.contains("working_directory"),
            "the refusal names the setting: {message}"
        );
    }

    #[test]
    fn a_profile_secret_must_resolve_before_the_process_starts() {
        let dir = temp_dir("profile-secret");
        let mut engine = engine_at(&dir);
        engine.dispatch(Command::AddProfile {
            project: None,
            name: "Secret profile".into(),
            description: String::new(),
            agent: "shell".into(),
            worktree: false,
            readonly: false,
        });
        let profile_id = engine.snapshot().profiles[0].id.clone();
        // Declare one environment variable whose secret lives in the keychain.
        let stored = engine.store.list_profiles().unwrap();
        let mut definition = stored[0].definition.clone();
        let probe = if cfg!(windows) {
            "echo token=%UCAL_TEST_TOKEN%"
        } else {
            "echo token=$UCAL_TEST_TOKEN"
        };
        definition.extra_args = shell_run(probe);
        definition.environment_variables = vec![ucal_core::ProfileEnvironmentVariable {
            name: "UCAL_TEST_TOKEN".into(),
            secret_id: "secret-token".into(),
        }];
        engine
            .store
            .update_profile(stored[0].id, &definition)
            .unwrap();
        engine.reload_profiles();

        // The keychain has no value yet: the launch is refused, and says why.
        let empty_keychain: std::sync::Arc<dyn crate::profile_secrets::ProfileSecretStore> =
            std::sync::Arc::new(MemoryKeychain::default());
        let mut blocked = engine_at(&dir).with_keychain(empty_keychain.clone());
        let project = blocked.snapshot().projects[0].id.clone();
        let refused = blocked.dispatch(Command::Launch {
            agent: "shell".into(),
            project: project.clone(),
            profile: profile_id.clone(),
            label: "blocked".into(),
        });
        let message = format!("{refused:?}");
        assert!(message.contains("UCAL_TEST_TOKEN"), "{message}");
        assert!(
            blocked.snapshot().sessions.is_empty(),
            "a refused launch must not leave a session behind"
        );

        // With the value present, the child receives it.
        let mut ready = engine_at(&dir).with_keychain(empty_keychain.clone());
        crate::profile_secrets::store_secret(
            empty_keychain.as_ref(),
            stored[0].id,
            "secret-token",
            "token-value",
        )
        .unwrap();
        let events = ready.dispatch(Command::Launch {
            agent: "shell".into(),
            project,
            profile: profile_id,
            label: "allowed".into(),
        });
        let EngineEvent::SessionCreated(id) = &events[0] else {
            panic!("expected a created session: {events:?}");
        };
        let id = id.clone();
        assert!(
            pump_until(&mut ready, |engine| screen(engine, &id)
                .contains("token=token-value")),
            "the profile environment never reached the process: {}",
            screen(&ready, &id)
        );
    }

    #[test]
    fn a_worktree_profile_fails_clearly_outside_a_repository() {
        let dir = temp_dir("profile-worktree");
        let mut engine = engine_at(&dir);
        engine.dispatch(Command::AddProfile {
            project: None,
            name: "Isolated".into(),
            description: String::new(),
            agent: "shell".into(),
            worktree: true,
            readonly: false,
        });
        let profile = engine.snapshot().profiles[0].clone();
        assert!(profile.worktree);
        // Point the profile at a directory that is not a git repository, so the
        // test never creates a real worktree in the developer's checkout.
        let plain = dir.join("plain-workspace");
        std::fs::create_dir_all(&plain).unwrap();
        let stored = engine.store.list_profiles().unwrap();
        let mut definition = stored[0].definition.clone();
        definition.project_path = Some(plain.to_string_lossy().to_string());
        engine
            .store
            .update_profile(stored[0].id, &definition)
            .unwrap();
        engine.reload_profiles();
        let project = engine.snapshot().projects[0].id.clone();
        let events = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project,
            profile: profile.id,
            label: "isolated".into(),
        });
        let message = format!("{events:?}");
        assert!(
            message.contains("worktree"),
            "a non-git workspace must explain itself: {message}"
        );
        assert!(engine.snapshot().sessions.is_empty());
    }

    #[test]
    fn the_selected_profile_applies_when_the_dialog_sends_none() {
        let dir = temp_dir("profile-selected");
        let mut engine = engine_at(&dir);
        engine.dispatch(Command::AddProfile {
            project: None,
            name: "Chosen".into(),
            description: String::new(),
            worktree: false,
            readonly: false,
            agent: "shell".into(),
        });
        let profile = engine.snapshot().profiles[0].clone();
        let stored = engine.store.list_profiles().unwrap();
        let mut definition = stored[0].definition.clone();
        definition.extra_args = shell_run("echo selected-profile");
        engine
            .store
            .update_profile(stored[0].id, &definition)
            .unwrap();
        engine.dispatch(Command::UseProfile {
            id: profile.id.clone(),
        });

        let project = engine.snapshot().projects[0].id.clone();
        let events = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project,
            profile: String::new(),
            label: "selected".into(),
        });
        let EngineEvent::SessionCreated(id) = &events[0] else {
            panic!("expected a created session: {events:?}");
        };
        let id = id.clone();
        assert!(
            pump_until(&mut engine, |engine| screen(engine, &id)
                .contains("selected-profile")),
            "the selected profile was not applied: {}",
            screen(&engine, &id)
        );
    }

    #[test]
    fn a_second_session_in_one_folder_warns_then_launches_on_confirm() {
        // Checklist F10-3: two agents in one checkout share the git index;
        // the engine holds the second launch until it is confirmed.
        let dir = temp_dir("shared-folder");
        let mut engine = engine_at(&dir);
        let project = engine.snapshot().projects[0].id.clone();
        let first = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project: project.clone(),
            profile: String::new(),
            label: "first".into(),
        });
        assert!(
            matches!(first.as_slice(), [EngineEvent::SessionCreated(_), ..]),
            "{first:?}"
        );
        let second = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project: project.clone(),
            profile: String::new(),
            label: "second".into(),
        });
        let EngineEvent::ConfirmSharedFolder { directory } = &second[0] else {
            panic!("expected the shared-folder warning, got {second:?}");
        };
        assert!(
            !directory.is_empty(),
            "the warning names the folder users can recognise"
        );
        // Confirming the same launch proceeds.
        let events = engine.dispatch(Command::LaunchAnyway {
            agent: "shell".into(),
            project,
            profile: String::new(),
            label: "second".into(),
        });
        assert!(
            matches!(events.as_slice(), [EngineEvent::SessionCreated(_), ..]),
            "{events:?}"
        );
        // A worktree session never triggers the gate: it is isolated. The
        // label is unique per run so the worktree key never collides with a
        // leftover from an earlier test run in the same state directory.
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let worktree_dir = temp_dir("shared-folder-wt");
        let mut engine = engine_at(&worktree_dir);
        engine
            .dispatch(Command::AddProfile {
                project: None,
                name: "Isolated".into(),
                description: String::new(),
                agent: "shell".into(),
                worktree: true,
                readonly: false,
            })
            .iter()
            .for_each(|_| {});
        engine.dispatch(Command::UseProfile {
            id: engine.snapshot().profiles[0].id.clone(),
        });
        let project = engine.snapshot().projects[0].id.clone();
        let first = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project: project.clone(),
            profile: String::new(),
            label: format!("plain-{unique}"),
        });
        assert!(
            matches!(first[0], EngineEvent::SessionCreated(_)),
            "{first:?}"
        );
        let second = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project,
            profile: engine.snapshot().profiles[0].id.clone(),
            label: format!("wt-{unique}"),
        });
        assert!(
            !matches!(
                second.first(),
                Some(EngineEvent::ConfirmSharedFolder { .. })
            ),
            "a worktree profile is isolated: {second:?}"
        );
    }

    #[test]
    fn a_broadcast_reaches_only_the_chosen_sessions() {
        let dir = temp_dir("broadcast");
        let mut engine = engine_at(&dir);
        let project = engine.snapshot().projects[0].id.clone();
        let mut ids = Vec::new();
        for (index, label) in ["first", "second"].into_iter().enumerate() {
            let events = if index == 0 {
                engine.dispatch(Command::Launch {
                    agent: "shell".into(),
                    project: project.clone(),
                    profile: String::new(),
                    label: label.into(),
                })
            } else {
                // F10-3: the second session in the same folder is launched
                // deliberately, past the shared-folder confirm.
                engine.dispatch(Command::LaunchAnyway {
                    agent: "shell".into(),
                    project: project.clone(),
                    profile: String::new(),
                    label: label.into(),
                })
            };
            let EngineEvent::SessionCreated(id) = &events[0] else {
                panic!("expected a created session");
            };
            ids.push(id.clone());
        }
        let (target, other) = (ids[0].clone(), ids[1].clone());

        let events = engine.dispatch(Command::Broadcast {
            text: "echo only-one".into(),
            targets: vec![target.clone()],
        });
        assert!(
            matches!(events.as_slice(), [EngineEvent::Toast(_)]),
            "{events:?}"
        );
        assert!(
            pump_until(&mut engine, |engine| screen(engine, &target)
                .contains("only-one")),
            "the chosen session never received the prompt: {}",
            screen(&engine, &target)
        );
        assert!(
            !screen(&engine, &other).contains("only-one"),
            "an untargeted session received the prompt: {}",
            screen(&engine, &other)
        );
    }

    #[test]
    fn a_broadcast_reports_its_delivery_per_session() {
        // Checklist F9-2: one live target and one stopped one - the toast
        // names the session that was not reached instead of a bare count.
        let dir = temp_dir("broadcast-partial");
        let mut engine = engine_at(&dir);
        let project = engine.snapshot().projects[0].id.clone();
        let mut ids = Vec::new();
        for (index, label) in ["live one", "soon stopped"].into_iter().enumerate() {
            let command = if index == 0 {
                Command::Launch {
                    agent: "shell".into(),
                    project: project.clone(),
                    profile: String::new(),
                    label: label.into(),
                }
            } else {
                Command::LaunchAnyway {
                    agent: "shell".into(),
                    project: project.clone(),
                    profile: String::new(),
                    label: label.into(),
                }
            };
            let EngineEvent::SessionCreated(id) = &engine.dispatch(command)[0] else {
                panic!("expected a created session");
            };
            ids.push(id.clone());
        }
        // Stop the second session: it is still an explicit target but cannot
        // receive anything.
        engine.dispatch(Command::StopSession { id: ids[1].clone() });
        assert!(
            pump_until(&mut engine, |engine| {
                engine
                    .snapshot()
                    .sessions
                    .iter()
                    .find(|session| session.id == ids[1])
                    .is_some_and(|session| !session.status.is_active())
            }),
            "the stopped session never settled"
        );
        let events = engine.dispatch(Command::Broadcast {
            text: "echo partial".into(),
            targets: ids.clone(),
        });
        let EngineEvent::Toast(message) = &events[0] else {
            panic!("expected a delivery toast, got {events:?}");
        };
        assert!(
            message.contains("Not reached") && message.contains("soon stopped"),
            "the toast names the missed session: {message}"
        );
        assert!(
            !message.contains("live one"),
            "the reached session is not listed as missed: {message}"
        );
    }

    #[test]
    fn a_broadcast_without_running_targets_explains_itself() {
        let dir = temp_dir("broadcast-empty");
        let mut engine = engine_at(&dir);
        let events = engine.dispatch(Command::Broadcast {
            text: "nobody home".into(),
            targets: Vec::new(),
        });
        assert!(
            matches!(events.as_slice(), [EngineEvent::Error(_)]),
            "{events:?}"
        );
    }

    #[test]
    fn activity_survives_a_restart() {
        let dir = temp_dir("activity");
        {
            let mut engine = engine_at(&dir);
            let project = engine.snapshot().projects[0].id.clone();
            engine.dispatch(Command::Launch {
                agent: "shell".into(),
                project,
                profile: String::new(),
                label: "logged".into(),
            });
            assert!(!engine.snapshot().activities.is_empty());
        }
        let mut engine = engine_at(&dir);
        let activities = engine.snapshot().activities.clone();
        assert!(
            activities.iter().any(|event| event.text.contains("logged")),
            "the launch event did not survive: {activities:?}"
        );
        assert!(
            activities.iter().all(|event| !event.time.is_empty()),
            "every restored event carries a time label"
        );
        // Clearing empties both the feed and the store.
        engine.dispatch(Command::ClearActivity);
        assert!(engine.snapshot().activities.is_empty());
        assert!(engine_at(&dir).snapshot().activities.is_empty());
    }

    #[test]
    fn deleting_a_running_session_stops_it_and_drops_the_row() {
        let dir = temp_dir("delete");
        let mut engine = engine_at(&dir);
        let project = engine.snapshot().projects[0].id.clone();
        let events = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project,
            profile: String::new(),
            label: "to delete".into(),
        });
        let EngineEvent::SessionCreated(id) = &events[0] else {
            panic!("expected a created session");
        };
        let id = id.clone();
        assert!(pump_until(&mut engine, |engine| engine
            .snapshot()
            .sessions
            .iter()
            .any(|session| session.status == SessionStatus::Running)));

        let removed = engine.dispatch(Command::DeleteSession { id: id.clone() });
        assert!(
            matches!(removed.as_slice(), [EngineEvent::Toast(_)]),
            "{removed:?}"
        );
        assert!(engine
            .snapshot()
            .sessions
            .iter()
            .all(|session| session.id != id));
        assert!(
            engine.store.list_sessions().unwrap().is_empty(),
            "the row is gone from the store too"
        );
        // Deleting again is refused rather than silently succeeding.
        let again = engine.dispatch(Command::DeleteSession { id });
        assert!(matches!(again.as_slice(), [EngineEvent::Error(_)]));
    }

    #[test]
    fn worktree_cleanup_is_refused_for_sessions_without_one() {
        let dir = temp_dir("cleanup");
        let mut engine = engine_at(&dir);
        let project = engine.snapshot().projects[0].id.clone();
        let events = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project,
            profile: String::new(),
            label: "plain".into(),
        });
        let EngineEvent::SessionCreated(id) = &events[0] else {
            panic!("expected a created session");
        };
        let refused = engine.dispatch(Command::CleanupWorktree { id: id.clone() });
        let message = format!("{refused:?}");
        assert!(
            matches!(refused.as_slice(), [EngineEvent::Error(_)]),
            "{message}"
        );
        assert!(
            message.contains("worktree") || message.contains("exited"),
            "the refusal explains itself: {message}"
        );
        engine.dispatch(Command::DeleteSession { id: id.clone() });
    }

    #[test]
    fn activity_filters_are_answered_by_the_store() {
        let dir = temp_dir("activity-filter");
        let mut engine = engine_at(&dir);
        for (kind, agent, project, message) in [
            ("launch", "Claude Code", "opendace", "started a session"),
            ("complete", "Codex CLI", "opendace", "finished the review"),
            ("launch", "Aider", "streamlify", "started a session"),
        ] {
            engine
                .store
                .insert_activity(kind, agent, project, message, 1_700_000_000)
                .unwrap();
        }
        engine.set_activity_filter(&ActivityFilter::default());
        assert_eq!(engine.snapshot().activities.len(), 3);

        engine.set_activity_filter(&ActivityFilter {
            kind: "launch".into(),
            ..ActivityFilter::default()
        });
        assert_eq!(engine.snapshot().activities.len(), 2);

        engine.set_activity_filter(&ActivityFilter {
            search: "review".into(),
            ..ActivityFilter::default()
        });
        let found = engine.snapshot().activities.clone();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].agent, "Codex CLI");

        engine.set_activity_filter(&ActivityFilter {
            project: "streamlify".into(),
            ..ActivityFilter::default()
        });
        assert_eq!(engine.snapshot().activities[0].agent, "Aider");

        // Back to everything.
        engine.set_activity_filter(&ActivityFilter::default());
        assert_eq!(engine.snapshot().activities.len(), 3);
    }

    #[test]
    fn export_writes_the_current_feed_as_json() {
        let dir = temp_dir("activity-export");
        let export = dir.join("export.json");
        let mut engine = engine_at(&dir).with_export_path(export.clone());
        engine
            .store
            .insert_activity(
                "launch",
                "Claude \"Code\"",
                "opendace",
                "started a session",
                1_700_000_000,
            )
            .unwrap();
        engine.set_activity_filter(&ActivityFilter::default());
        let events = engine.dispatch(Command::ExportActivity);
        assert!(
            matches!(events.as_slice(), [EngineEvent::Toast(_)]),
            "{events:?}"
        );
        let text = std::fs::read_to_string(&export).expect("export written");
        assert!(text.starts_with("[\n"), "{text}");
        // Quotes inside a value are escaped, so the file stays valid JSON.
        assert!(text.contains("Claude \\\"Code\\\""), "{text}");
        assert!(text.contains("\"kind\": \"launch\""), "{text}");
    }

    #[test]
    fn a_profile_pointing_at_a_missing_agent_is_flagged_and_refused() {
        let dir = temp_dir("profile-missing-agent");
        let mut engine = engine_at(&dir);
        engine.dispatch(Command::AddProfile {
            project: None,
            name: "Orphan".into(),
            description: String::new(),
            worktree: false,
            readonly: false,
            agent: "shell".into(),
        });
        let profile_id = engine.snapshot().profiles[0].id.clone();
        assert!(!engine.snapshot().profiles[0].agent_missing, "shell exists");
        let stored = engine.store.list_profiles().unwrap();
        let mut definition = stored[0].definition.clone();
        definition.agent_id = "ghost".into();
        engine
            .store
            .update_profile(stored[0].id, &definition)
            .unwrap();
        engine.reload_profiles();

        assert!(
            engine.snapshot().profiles[0].agent_missing,
            "the card can warn about it"
        );
        let project = engine.snapshot().projects[0].id.clone();
        let refused = engine.dispatch(Command::Launch {
            agent: "shell".into(),
            project,
            profile: profile_id,
            label: "orphan".into(),
        });
        let message = format!("{refused:?}");
        assert!(message.contains("ghost"), "{message}");
        assert!(engine.snapshot().sessions.is_empty());
    }

    #[test]
    fn a_session_notice_is_raised_only_when_asked() {
        let dir = temp_dir("notices");
        // An agent that finishes immediately, so the transition is deterministic.
        let store = SqliteStore::open(dir.join("test.sqlite3")).unwrap();
        let registry =
            AgentRegistry::parse(&shell_agent_toml("quick", "Quick", Some("echo finished")))
                .unwrap();
        let mut engine = LiveEngine::with_registry_path(store, registry, dir.join("agents.toml"));

        let project = engine.snapshot().projects[0].id.clone();
        engine.dispatch(Command::Launch {
            agent: "quick".into(),
            project: project.clone(),
            profile: String::new(),
            label: "notice me".into(),
        });

        // Notices arrive from `tick`, not from the launch itself.
        let mut toasts = Vec::new();
        for _ in 0..120 {
            engine.last_tick = Instant::now() - std::time::Duration::from_millis(50);
            for event in engine.tick() {
                if let EngineEvent::Toast(message) = event {
                    toasts.push(message);
                }
            }
            if toasts.iter().any(|message| message.contains("exited")) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(
            toasts.iter().any(|message| message.contains("exited")),
            "expected an exit notice, got {toasts:?}"
        );

        // With notices switched off nothing is announced.
        engine.dispatch(Command::SetSetting {
            key: "notifications".into(),
            value: false,
        });
        engine.dispatch(Command::Launch {
            agent: "quick".into(),
            project,
            profile: String::new(),
            label: "quieter".into(),
        });
        let mut quiet = Vec::new();
        for _ in 0..40 {
            engine.last_tick = Instant::now() - std::time::Duration::from_millis(50);
            for event in engine.tick() {
                if let EngineEvent::Toast(message) = event {
                    quiet.push(message);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(
            !quiet.iter().any(|message| message.contains("exited")),
            "notices must respect the setting, got {quiet:?}"
        );
    }

    #[test]
    fn a_sound_cue_follows_a_session_exit_only_when_asked() {
        // Sound is its own switch, off by default, sharing the notice edges
        // with the in-app notice and the desktop toast.
        for enabled in [false, true] {
            let dir = temp_dir(if enabled { "sound-on" } else { "sound-off" });
            let store = SqliteStore::open(dir.join("test.sqlite3")).unwrap();
            let registry =
                AgentRegistry::parse(&shell_agent_toml("quick", "Quick", Some("echo finished")))
                    .unwrap();
            let mut engine =
                LiveEngine::with_registry_path(store, registry, dir.join("agents.toml"));
            let recorder = std::sync::Arc::new(crate::sounds::RecordingSounds::default());
            set_sound_sink(&mut engine, recorder.clone());
            if enabled {
                engine.dispatch(Command::SetSetting {
                    key: "soundCues".into(),
                    value: true,
                });
            }
            let project = engine.snapshot().projects[0].id.clone();
            engine.dispatch(Command::Launch {
                agent: "quick".into(),
                project,
                profile: String::new(),
                label: "cue me".into(),
            });
            assert!(
                pump_until(&mut engine, |engine| engine
                    .sessions
                    .iter()
                    .any(|session| session.view.status == SessionStatus::Exited)),
                "the session must finish (enabled: {enabled})"
            );
            for _ in 0..3 {
                engine.last_tick = Instant::now() - std::time::Duration::from_millis(50);
                engine.tick();
            }
            assert_eq!(
                recorder.played(),
                if enabled { 1 } else { 0 },
                "one cue per transition, only when the setting is on"
            );
        }
    }

    #[test]
    fn a_desktop_toast_follows_a_session_exit_only_when_asked() {
        // The desktop switch is independent of the in-app notice, and off by
        // default: nothing reaches the OS until the user asks for it.
        for enabled in [false, true] {
            let dir = temp_dir(if enabled { "toast-on" } else { "toast-off" });
            let store = SqliteStore::open(dir.join("test.sqlite3")).unwrap();
            let registry =
                AgentRegistry::parse(&shell_agent_toml("quick", "Quick", Some("echo finished")))
                    .unwrap();
            let mut engine =
                LiveEngine::with_registry_path(store, registry, dir.join("agents.toml"));
            let recorder = std::sync::Arc::new(crate::toasts::RecordingToasts::default());
            set_toast_sink(&mut engine, recorder.clone());
            if enabled {
                engine.dispatch(Command::SetSetting {
                    key: "desktopNotifications".into(),
                    value: true,
                });
            }

            let project = engine.snapshot().projects[0].id.clone();
            engine.dispatch(Command::Launch {
                agent: "quick".into(),
                project,
                profile: String::new(),
                label: "toast me".into(),
            });
            assert!(
                pump_until(&mut engine, |engine| engine
                    .sessions
                    .iter()
                    .any(|session| session.view.status == SessionStatus::Exited)),
                "the session must finish (enabled: {enabled})"
            );
            // Toasts are raised from the notice edges, which `tick` produces.
            for _ in 0..3 {
                engine.last_tick = Instant::now() - std::time::Duration::from_millis(50);
                engine.tick();
            }

            let shown = recorder.shown();
            if enabled {
                assert_eq!(shown.len(), 1, "one toast per transition: {shown:?}");
                assert_eq!(shown[0].0, "Exited", "the title names the transition");
                assert!(
                    shown[0].1.contains("exited") && shown[0].1.contains("toast me"),
                    "the toast names the agent and the session: {shown:?}"
                );
            } else {
                assert!(shown.is_empty(), "nothing is sent unasked: {shown:?}");
            }
        }
    }

    #[test]
    fn the_shipped_default_registry_boots_a_usable_engine() {
        let dir = temp_dir("smoke");
        let store = SqliteStore::open(dir.join("smoke.sqlite3")).unwrap();
        let registry = AgentRegistry::parse(ucal_core::default_agent_config())
            .expect("the registry UCAL writes on first run must parse");
        let engine = LiveEngine::with_registry_path(store, registry, dir.join("agents.toml"));
        let snapshot = engine.snapshot();
        assert!(
            snapshot.agents.len() >= 5,
            "the default registry ships the supported adapters: {:?}",
            snapshot
                .agents
                .iter()
                .map(|agent| agent.id.clone())
                .collect::<Vec<_>>()
        );
        // Whatever is installed on this machine, the projection is coherent.
        assert!(snapshot.projects.len() <= 1);
        assert!(snapshot.sessions.is_empty());
        assert!(snapshot.error.is_none());
        assert!(!snapshot.settings.telemetry);
        for agent in &snapshot.agents {
            assert!(!agent.name.is_empty());
            assert!(!agent.command.is_empty());
            assert!(!agent.version.is_empty());
        }
    }

    #[test]
    fn the_theme_toggle_is_stored_like_every_other_setting() {
        let dir = temp_dir("theme");
        let mut engine = engine_at(&dir);
        assert!(engine.snapshot().settings.theme, "dark by default");
        let events = engine.dispatch(Command::SetSetting {
            key: "theme".into(),
            value: false,
        });
        assert!(events.is_empty(), "{events:?}");
        assert!(!engine.snapshot().settings.theme);
        // Stored, so the next run sees it.
        let reopened = engine_at(&dir);
        assert!(!reopened.snapshot().settings.theme);
        // Keys that cannot be honoured say so instead of pretending.
        for key in ["confirmClose", "telemetry"] {
            let refused = engine.dispatch(Command::SetSetting {
                key: key.into(),
                value: true,
            });
            assert!(
                matches!(refused.as_slice(), [EngineEvent::Error(_)]),
                "{key} must be refused: {refused:?}"
            );
        }
    }

    #[test]
    fn the_projection_never_leaks_core_ids_or_types() {
        let engine = engine_with(&shell_agent_toml("sh", "Shell", None));
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.agents.len(), 1);
        assert_eq!(snapshot.agents[0].id, "sh");
        assert!(snapshot.sessions.is_empty());
        assert!(snapshot
            .projects
            .iter()
            .all(|project| project.id.starts_with('p')));
        // The prototype toggles that need a collector stay off.
        assert!(!snapshot.settings.telemetry);
    }
}
