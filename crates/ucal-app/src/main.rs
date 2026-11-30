mod agent_health;
mod profile_secrets;

use agent_health::{AgentHealthStatus, AgentHealthWorker};
use eframe::egui;
use notify_rust::Notification;
use profile_secrets::{
    delete_profile as delete_profile_secrets, resolve_profile_environment, save_profile,
    OsKeychainProfileSecretStore, ProfileEnvironmentInput, ProfileSecretStore,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use ucal_core::{
    executable_available, prepare_session_worktree, validate_project_directory, AgentRegistry,
    AppSettings, LiveLayout as StoredLiveLayout, ManagedEvent, PersistedSessionStatus,
    ProfileDefinition, SessionManager, SessionMetadata, SessionStatus, SqliteStore, StoredProfile,
    StoredProject, StoredSession, TerminalMouseEncoding, TerminalMouseMode, TerminalSnapshot,
    ThemePreference,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppPage {
    Overview,
    Live,
    Sessions,
    Agents,
    Projects,
    Settings,
    Profiles,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionStatusFilter {
    All,
    Active,
    Waiting,
    Exited,
    Error,
    Interrupted,
}

impl SessionStatusFilter {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All statuses",
            Self::Active => "Active",
            Self::Waiting => "Waiting for input",
            Self::Exited => "Exited",
            Self::Error => "Error",
            Self::Interrupted => "Interrupted",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SessionEntryStatus {
    Running,
    Idle,
    Waiting,
    Exited(Option<i32>),
    Error,
    Interrupted,
}

impl SessionEntryStatus {
    fn label(&self) -> String {
        match self {
            Self::Running => "Running".to_string(),
            Self::Idle => "Idle".to_string(),
            Self::Waiting => "Waiting for input".to_string(),
            Self::Exited(Some(code)) => format!("Exited ({code})"),
            Self::Exited(None) => "Exited".to_string(),
            Self::Error => "Error".to_string(),
            Self::Interrupted => "Interrupted".to_string(),
        }
    }

    fn matches_filter(&self, filter: SessionStatusFilter) -> bool {
        match filter {
            SessionStatusFilter::All => true,
            SessionStatusFilter::Active => {
                matches!(self, Self::Running | Self::Idle | Self::Waiting)
            }
            SessionStatusFilter::Waiting => matches!(self, Self::Waiting),
            SessionStatusFilter::Exited => matches!(self, Self::Exited(_)),
            SessionStatusFilter::Error => matches!(self, Self::Error),
            SessionStatusFilter::Interrupted => matches!(self, Self::Interrupted),
        }
    }

    fn is_active(&self) -> bool {
        matches!(self, Self::Running | Self::Idle | Self::Waiting)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionEntrySource {
    Live(u64),
    Stored(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SessionListEntry {
    source: SessionEntrySource,
    metadata: SessionMetadata,
    profile_id: Option<i64>,
    status: SessionEntryStatus,
    terminal_size: (u16, u16),
}

#[derive(Debug, Default, PartialEq, Eq)]
struct BroadcastDeliveryReport {
    selected: Vec<u64>,
    delivered: Vec<u64>,
    failures: Vec<(u64, String)>,
}

fn deliver_broadcast_to_selected(
    recipients: &[u64],
    statuses: &HashMap<u64, SessionStatus>,
    bytes: &[u8],
    mut write: impl FnMut(u64, &[u8]) -> Result<(), String>,
) -> BroadcastDeliveryReport {
    let mut report = BroadcastDeliveryReport {
        selected: recipients.to_vec(),
        ..BroadcastDeliveryReport::default()
    };
    report.selected.sort_unstable();
    report.selected.dedup();

    for session_id in &report.selected {
        match statuses.get(session_id) {
            Some(SessionStatus::Running | SessionStatus::Idle | SessionStatus::WaitingForInput) => {
                match write(*session_id, bytes) {
                    Ok(()) => report.delivered.push(*session_id),
                    Err(error) => report.failures.push((*session_id, error)),
                }
            }
            Some(SessionStatus::Exited(code)) => report.failures.push((
                *session_id,
                format!("session is not running (exited with code {code})"),
            )),
            Some(SessionStatus::Error) => report
                .failures
                .push((*session_id, "session is in an error state".into())),
            None => report
                .failures
                .push((*session_id, "session is no longer available".into())),
        }
    }

    report
}

fn collect_session_entries(
    manager: &SessionManager,
    persisted: &[StoredSession],
    live_store_ids: &HashMap<u64, i64>,
    live_profile_ids: &HashMap<u64, i64>,
) -> Vec<SessionListEntry> {
    let mut entries: Vec<_> = manager
        .summaries()
        .into_iter()
        .map(|summary| {
            let profile_id = live_profile_ids.get(&summary.id).copied();
            SessionListEntry {
                source: SessionEntrySource::Live(summary.id),
                metadata: summary.metadata,
                profile_id,
                status: match summary.status {
                    SessionStatus::Running => SessionEntryStatus::Running,
                    SessionStatus::Idle => SessionEntryStatus::Idle,
                    SessionStatus::WaitingForInput => SessionEntryStatus::Waiting,
                    SessionStatus::Exited(code) => SessionEntryStatus::Exited(Some(code)),
                    SessionStatus::Error => SessionEntryStatus::Error,
                },
                terminal_size: manager
                    .terminal_snapshot(summary.id)
                    .map(|snapshot| (snapshot.rows, snapshot.cols))
                    .unwrap_or((24, 100)),
            }
        })
        .collect();
    entries.extend(
        persisted
            .iter()
            .filter(|stored| !live_store_ids.values().any(|id| *id == stored.id))
            .map(|stored| SessionListEntry {
                source: SessionEntrySource::Stored(stored.id),
                metadata: stored.metadata.clone(),
                profile_id: stored.profile_id,
                status: match stored.status {
                    PersistedSessionStatus::Running => SessionEntryStatus::Interrupted,
                    PersistedSessionStatus::Exited => SessionEntryStatus::Exited(None),
                    PersistedSessionStatus::Error => SessionEntryStatus::Error,
                    PersistedSessionStatus::Interrupted => SessionEntryStatus::Interrupted,
                },
                terminal_size: (stored.rows, stored.cols),
            }),
    );
    entries
}

fn project_session_count(entries: &[SessionListEntry], project_path: &str) -> usize {
    entries
        .iter()
        .filter(|entry| entry.metadata.project_dir == project_path)
        .count()
}

fn filter_session_entries<'a>(
    entries: &'a [SessionListEntry],
    query: &str,
    status_filter: SessionStatusFilter,
    project_filter: &str,
) -> Vec<&'a SessionListEntry> {
    let query = query.trim().to_lowercase();
    entries
        .iter()
        .filter(|entry| entry.status.matches_filter(status_filter))
        .filter(|entry| project_filter.is_empty() || entry.metadata.project_dir == project_filter)
        .filter(|entry| {
            query.is_empty()
                || format!(
                    "{} {} {} {}",
                    entry.metadata.command,
                    entry.metadata.args.join(" "),
                    entry.metadata.project_dir,
                    entry.status.label()
                )
                .to_lowercase()
                .contains(&query)
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LiveLayout {
    SplitVertical,
    SplitHorizontal,
    Grid4,
    Grid6,
    Focus,
}

impl LiveLayout {
    fn stored(self) -> StoredLiveLayout {
        match self {
            Self::SplitVertical => StoredLiveLayout::SplitVertical,
            Self::SplitHorizontal => StoredLiveLayout::SplitHorizontal,
            Self::Grid4 => StoredLiveLayout::Grid4,
            Self::Grid6 => StoredLiveLayout::Grid6,
            Self::Focus => StoredLiveLayout::Focus,
        }
    }

    fn from_stored(layout: StoredLiveLayout) -> Self {
        match layout {
            StoredLiveLayout::SplitVertical => Self::SplitVertical,
            StoredLiveLayout::SplitHorizontal => Self::SplitHorizontal,
            StoredLiveLayout::Grid4 => Self::Grid4,
            StoredLiveLayout::Grid6 => Self::Grid6,
            StoredLiveLayout::Focus => Self::Focus,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::SplitVertical => "Split 2 · side by side",
            Self::SplitHorizontal => "Split 2 · stacked",
            Self::Grid4 => "2 × 2",
            Self::Grid6 => "3 × 2",
            Self::Focus => "Focus",
        }
    }

    fn capacity(self) -> usize {
        match self {
            Self::SplitVertical | Self::SplitHorizontal => 2,
            Self::Grid4 => 4,
            Self::Grid6 => 6,
            Self::Focus => 1,
        }
    }

    fn columns(self) -> usize {
        match self {
            Self::SplitVertical => 2,
            Self::SplitHorizontal | Self::Focus => 1,
            Self::Grid4 => 2,
            Self::Grid6 => 3,
        }
    }
}

struct UcalApp {
    page: AppPage,
    settings: AppSettings,
    live_layout: LiveLayout,
    live_project_filter: String,
    session_query: String,
    session_status_filter: SessionStatusFilter,
    session_project_filter: String,
    project_dir: String,
    selected_project_id: Option<i64>,
    confirm_forget_project: Option<i64>,
    pending_worktree_cleanup_id: Option<i64>,
    projects: Vec<StoredProject>,
    profiles: Vec<StoredProfile>,
    selected_profile_id: Option<i64>,
    editing_profile_id: Option<i64>,
    profile_name_input: String,
    profile_agent_input: String,
    profile_extra_args_input: String,
    profile_project_path_input: String,
    profile_environment_inputs: Vec<ProfileEnvironmentInput>,
    pending_delete_profile_id: Option<i64>,
    profile_error: Option<String>,
    agents: AgentRegistry,
    selected_agent_id: Option<String>,
    registry_error: Option<String>,
    input: String,
    broadcast_prompt: String,
    broadcast_recipients: HashSet<u64>,
    broadcast_report: Option<BroadcastDeliveryReport>,
    selected_session: Option<u64>,
    focused_terminal_session: Option<u64>,
    terminal_mouse_buttons_down: u8,
    terminal_mouse_wheel_remainder: f32,
    selected_stored_session_id: Option<i64>,
    terminal_sizes: HashMap<u64, (u16, u16)>,
    live_store_ids: HashMap<u64, i64>,
    live_profile_ids: HashMap<u64, i64>,
    manager: SessionManager,
    persisted_sessions: Vec<StoredSession>,
    store: Option<SqliteStore>,
    store_error: Option<String>,
    launch_error: Option<String>,
    worktree_cleanup_error: Option<String>,
    activity_events: VecDeque<String>,
    desktop_notifications: DesktopNotificationDispatcher,
    notification_transitions: NotificationTransitionDeduplicator,
    notification_error: Option<String>,
    agent_health_worker: AgentHealthWorker,
    agent_health: HashMap<String, AgentHealthStatus>,
    agent_health_generation: u64,
    profile_secret_store: Arc<dyn ProfileSecretStore>,
}

impl Default for UcalApp {
    fn default() -> Self {
        let mut store_error = None;
        let mut store = None;
        let mut persisted_sessions = Vec::new();
        let mut projects = Vec::new();
        let mut profiles = Vec::new();
        let mut selected_profile_id = None;
        let mut settings = AppSettings::default();
        let mut selected_project_id = None;
        let mut selected_stored_session_id = None;
        let mut live_layout = LiveLayout::SplitVertical;
        match SqliteStore::open_default() {
            Ok(mut opened) => match opened.recover_startup() {
                Ok(sessions) => {
                    persisted_sessions = sessions;
                    match opened.list_projects() {
                        Ok(items) => projects = items,
                        Err(error) => store_error = Some(error.to_string()),
                    }
                    let profiles_loaded = match opened.list_profiles() {
                        Ok(items) => {
                            profiles = items;
                            true
                        }
                        Err(error) => {
                            store_error = Some(error.to_string());
                            false
                        }
                    };
                    match opened.selected_profile_id() {
                        Ok(id) => selected_profile_id = id,
                        Err(error) => store_error = Some(error.to_string()),
                    }
                    if profiles_loaded
                        && selected_profile_id
                            .is_some_and(|id| !profiles.iter().any(|profile| profile.id == id))
                    {
                        selected_profile_id = None;
                        store_error = Some(
                            "selected profile record is missing; choose a profile again".into(),
                        );
                        if let Err(error) = opened.clear_selected_profile() {
                            store_error = Some(error.to_string());
                        }
                    }
                    match opened.settings() {
                        Ok(saved_settings) => settings = saved_settings,
                        Err(error) => store_error = Some(error.to_string()),
                    }
                    if settings.restore_workspace_on_startup {
                        match opened.selected_project_id() {
                            Ok(id) => selected_project_id = id,
                            Err(error) => store_error = Some(error.to_string()),
                        }
                        match opened.selected_session_id() {
                            Ok(id) => selected_stored_session_id = id,
                            Err(error) => store_error = Some(error.to_string()),
                        }
                        match opened.live_layout() {
                            Ok(layout) => live_layout = LiveLayout::from_stored(layout),
                            Err(error) => store_error = Some(error.to_string()),
                        }
                    }
                    store = Some(opened);
                }
                Err(error) => store_error = Some(error.to_string()),
            },
            Err(error) => store_error = Some(error.to_string()),
        }
        let first = persisted_sessions
            .iter()
            .find(|session| session.selected)
            .or_else(|| persisted_sessions.first());
        let selected_project_path = selected_project_id.and_then(|id| {
            projects
                .iter()
                .find(|project| project.id == id)
                .map(|project| project.path.clone())
        });
        if selected_project_id.is_some() && selected_project_path.is_none() {
            selected_project_id = None;
            store_error = Some("selected project record is missing; choose a project again".into());
            if let Some(store) = &mut store {
                if let Err(error) = store.clear_selected_project() {
                    store_error = Some(error.to_string());
                }
            }
        }
        let project_dir = startup_project_path(
            settings.restore_workspace_on_startup,
            selected_project_path,
            first.map(|value| value.metadata.project_dir.clone()),
        )
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|path| path.display().to_string())
        })
        .unwrap_or_default();
        let (agents, registry_error) = match AgentRegistry::load_or_create_default() {
            Ok((agents, error)) => (agents, error),
            Err(error) => (
                AgentRegistry { agents: Vec::new() },
                Some(error.to_string()),
            ),
        };
        let selected_agent_id = agents.agents.first().map(|(id, _)| id.clone());
        let profile_secret_store: Arc<dyn ProfileSecretStore> =
            Arc::new(OsKeychainProfileSecretStore);
        let desktop_notifications = DesktopNotificationDispatcher::new();
        let notification_error = desktop_notifications.startup_error.clone();
        let mut app = Self {
            page: AppPage::Overview,
            settings,
            live_layout,
            live_project_filter: String::new(),
            session_query: String::new(),
            session_status_filter: SessionStatusFilter::All,
            session_project_filter: String::new(),
            project_dir,
            selected_project_id,
            confirm_forget_project: None,
            pending_worktree_cleanup_id: None,
            projects,
            profiles,
            selected_profile_id,
            editing_profile_id: None,
            profile_name_input: String::new(),
            profile_agent_input: agents
                .agents
                .first()
                .map(|(id, _)| id.clone())
                .unwrap_or_default(),
            profile_extra_args_input: String::new(),
            profile_project_path_input: String::new(),
            profile_environment_inputs: Vec::new(),
            pending_delete_profile_id: None,
            profile_error: None,
            input: String::new(),
            agents,
            selected_agent_id,
            registry_error,
            selected_session: None,
            focused_terminal_session: None,
            terminal_mouse_buttons_down: 0,
            terminal_mouse_wheel_remainder: 0.0,
            selected_stored_session_id,
            broadcast_prompt: String::new(),
            broadcast_recipients: HashSet::new(),
            broadcast_report: None,
            terminal_sizes: HashMap::new(),
            live_store_ids: HashMap::new(),
            live_profile_ids: HashMap::new(),
            manager: SessionManager::default(),
            persisted_sessions,
            store,
            store_error,
            launch_error: None,
            worktree_cleanup_error: None,
            activity_events: VecDeque::new(),
            desktop_notifications,
            notification_transitions: NotificationTransitionDeduplicator::default(),
            notification_error,
            agent_health_worker: AgentHealthWorker::new(),
            agent_health: HashMap::new(),
            agent_health_generation: 0,
            profile_secret_store,
        };
        app.refresh_agent_health_checks();
        app
    }
}

fn status_text(status: Option<SessionStatus>) -> String {
    match status {
        Some(SessionStatus::Running) => "Running".into(),
        Some(SessionStatus::Idle) => "Idle".into(),
        Some(SessionStatus::WaitingForInput) => "Waiting for input".into(),
        Some(SessionStatus::Exited(code)) => format!("Exited ({code})"),
        Some(SessionStatus::Error) => "Error".into(),
        None => "No selection".into(),
    }
}

fn persisted_status_text(status: PersistedSessionStatus) -> &'static str {
    match status {
        PersistedSessionStatus::Running => "Running",
        PersistedSessionStatus::Exited => "Exited",
        PersistedSessionStatus::Error => "Error",
        PersistedSessionStatus::Interrupted => "Interrupted",
    }
}

fn startup_project_path(
    restore_workspace: bool,
    selected_project_path: Option<String>,
    selected_session_project: Option<String>,
) -> Option<String> {
    if restore_workspace {
        selected_project_path.or(selected_session_project)
    } else {
        None
    }
}

fn profile_args_from_text(text: &str) -> Vec<String> {
    text.lines().map(str::to_string).collect()
}

fn profile_args_to_text(args: &[String]) -> String {
    args.join("\n")
}

fn record_activity_notice(notices: &mut VecDeque<String>, enabled: bool, message: String) {
    if enabled {
        notices.push_front(message);
        notices.truncate(8);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DesktopNotificationKind {
    Waiting,
    Exited,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DesktopNotificationPayload {
    title: String,
    body: String,
}

fn safe_notification_component(value: &str) -> String {
    let mut safe = String::new();
    for character in value.chars().take(100) {
        match character {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            '\n' | '\r' => safe.push(' '),
            character if character.is_control() => {}
            character => safe.push(character),
        }
    }
    safe
}

fn desktop_notification_payload(
    kind: DesktopNotificationKind,
    agent_label: &str,
    project_name: &str,
) -> DesktopNotificationPayload {
    let title = match kind {
        DesktopNotificationKind::Waiting => "Agent waiting for input",
        DesktopNotificationKind::Exited => "Agent exited",
    };
    DesktopNotificationPayload {
        title: title.into(),
        body: format!(
            "{} · {}",
            safe_notification_component(agent_label),
            safe_notification_component(project_name)
        ),
    }
}

fn session_notification_payload(
    kind: DesktopNotificationKind,
    session_id: u64,
    metadata: Option<&SessionMetadata>,
    agents: &AgentRegistry,
) -> DesktopNotificationPayload {
    let agent_label = metadata
        .and_then(|metadata| {
            agents
                .agents
                .iter()
                .find(|(_, agent)| agent.executable == metadata.command)
                .map(|(_, agent)| agent.name.clone())
        })
        .unwrap_or_else(|| format!("Session {session_id}"));
    let project_name = metadata
        .and_then(|metadata| Path::new(&metadata.project_dir).file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Project".into());
    desktop_notification_payload(kind, &agent_label, &project_name)
}

#[derive(Default)]
struct NotificationTransitionDeduplicator {
    last_status: HashMap<u64, SessionStatus>,
}

impl NotificationTransitionDeduplicator {
    fn observe(
        &mut self,
        enabled: bool,
        session_id: u64,
        status: SessionStatus,
    ) -> Option<DesktopNotificationKind> {
        if self.last_status.insert(session_id, status) == Some(status) || !enabled {
            return None;
        }
        match status {
            SessionStatus::WaitingForInput => Some(DesktopNotificationKind::Waiting),
            SessionStatus::Exited(_) => Some(DesktopNotificationKind::Exited),
            SessionStatus::Running | SessionStatus::Idle | SessionStatus::Error => None,
        }
    }
}

struct DesktopNotificationDispatcher {
    sender: Option<Sender<DesktopNotificationPayload>>,
    errors: Receiver<String>,
    startup_error: Option<String>,
}

impl DesktopNotificationDispatcher {
    fn new() -> Self {
        let (sender, requests) = mpsc::channel::<DesktopNotificationPayload>();
        let (error_sender, errors) = mpsc::channel::<String>();
        match thread::Builder::new()
            .name("ucal-desktop-notifications".into())
            .spawn(move || {
                for payload in requests {
                    if let Err(error) = send_desktop_notification(&payload) {
                        let _ = error_sender.send(error);
                    }
                }
            }) {
            Ok(_) => Self {
                sender: Some(sender),
                errors,
                startup_error: None,
            },
            Err(error) => Self {
                sender: None,
                errors,
                startup_error: Some(format!("could not start notification worker: {error}")),
            },
        }
    }

    fn enqueue(&self, payload: DesktopNotificationPayload) -> Result<(), String> {
        let Some(sender) = &self.sender else {
            return Err(self
                .startup_error
                .clone()
                .unwrap_or_else(|| "notification worker is unavailable".into()));
        };
        sender
            .send(payload)
            .map_err(|_| "notification worker stopped".into())
    }

    fn poll_error(&self) -> Option<String> {
        self.errors.try_recv().ok()
    }
}

fn send_desktop_notification(payload: &DesktopNotificationPayload) -> Result<(), String> {
    let mut notification = Notification::new();
    notification
        .appname("UCAL")
        .summary(&payload.title)
        .body(&payload.body);
    notification
        .show()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn apply_theme(ctx: &egui::Context, theme: ThemePreference) {
    ctx.set_visuals(match theme {
        ThemePreference::Light => egui::Visuals::light(),
        ThemePreference::Dark => egui::Visuals::dark(),
    });
}

#[derive(Debug, Default, PartialEq, Eq)]
struct TerminalInputActions {
    bytes: Vec<u8>,
    copy_screen: bool,
}

fn terminal_screen_text(snapshot: &TerminalSnapshot) -> String {
    snapshot
        .cells
        .iter()
        .map(|row| {
            row.iter()
                .map(|cell| cell.text.as_str())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Debug, Default, PartialEq)]
struct TerminalMouseActions {
    reports: Vec<Vec<u8>>,
    buttons_down: u8,
    wheel_remainder: f32,
}

fn mouse_cell_coordinates(
    position: egui::Pos2,
    surface: egui::Rect,
    rows: u16,
    cols: u16,
    clamp_to_surface: bool,
) -> Option<(u16, u16)> {
    if rows == 0 || cols == 0 || (!clamp_to_surface && !surface.contains(position)) {
        return None;
    }

    let col = ((position.x - surface.min.x) / 8.0).floor() as i32;
    let row = ((position.y - surface.min.y) / 16.0).floor() as i32;
    Some((
        col.clamp(0, cols as i32 - 1) as u16 + 1,
        row.clamp(0, rows as i32 - 1) as u16 + 1,
    ))
}

fn mouse_modifier_bits(modifiers: egui::Modifiers) -> u8 {
    (u8::from(modifiers.shift) * 4)
        | (u8::from(modifiers.alt) * 8)
        | (u8::from(modifiers.ctrl) * 16)
}

fn encode_mouse_report(
    encoding: TerminalMouseEncoding,
    button_code: u8,
    modifiers: egui::Modifiers,
    col: u16,
    row: u16,
    motion: bool,
    release: bool,
) -> Option<Vec<u8>> {
    let code = button_code | mouse_modifier_bits(modifiers) | if motion { 32 } else { 0 };
    match encoding {
        TerminalMouseEncoding::Sgr => Some(
            format!(
                "\x1b[<{code};{col};{row}{}",
                if release { 'm' } else { 'M' }
            )
            .into_bytes(),
        ),
        TerminalMouseEncoding::Default => {
            let values = [code as u16 + 32, col + 32, row + 32];
            if values.iter().any(|value| *value > u8::MAX as u16) {
                return None;
            }
            Some(vec![
                0x1b,
                b'[',
                b'M',
                values[0] as u8,
                values[1] as u8,
                values[2] as u8,
            ])
        }
        TerminalMouseEncoding::Utf8 => {
            let mut bytes = b"\x1b[M".to_vec();
            for value in [code as u32 + 32, col as u32 + 32, row as u32 + 32] {
                let mut encoded = [0; 4];
                bytes
                    .extend_from_slice(char::from_u32(value)?.encode_utf8(&mut encoded).as_bytes());
            }
            Some(bytes)
        }
    }
}

fn pointer_button_code(button: egui::PointerButton) -> Option<(u8, u8)> {
    match button {
        egui::PointerButton::Primary => Some((0, 1 << 0)),
        egui::PointerButton::Middle => Some((1, 1 << 1)),
        egui::PointerButton::Secondary => Some((2, 1 << 2)),
        egui::PointerButton::Extra1 | egui::PointerButton::Extra2 => None,
    }
}

struct TerminalMouseInput<'a> {
    events: &'a [egui::Event],
    surface: egui::Rect,
    rows: u16,
    cols: u16,
    mode: TerminalMouseMode,
    encoding: TerminalMouseEncoding,
    current_modifiers: egui::Modifiers,
    pointer_position: Option<egui::Pos2>,
    buttons_down: u8,
    wheel_remainder: f32,
}

fn translate_terminal_mouse_events(input: TerminalMouseInput<'_>) -> TerminalMouseActions {
    let TerminalMouseInput {
        events,
        surface,
        rows,
        cols,
        mode,
        encoding,
        current_modifiers,
        pointer_position: initial_pointer,
        buttons_down,
        wheel_remainder,
    } = input;
    let mut actions = TerminalMouseActions {
        reports: Vec::new(),
        buttons_down,
        wheel_remainder,
    };
    if mode == TerminalMouseMode::None {
        actions.buttons_down = 0;
        actions.wheel_remainder = 0.0;
        return actions;
    }

    let mut pointer_position = initial_pointer;
    for event in events {
        match event {
            egui::Event::PointerMoved(position) => {
                pointer_position = Some(*position);
                let Some((col, row)) =
                    mouse_cell_coordinates(*position, surface, rows, cols, false)
                else {
                    continue;
                };
                let send_motion = match mode {
                    TerminalMouseMode::ButtonMotion => actions.buttons_down != 0,
                    TerminalMouseMode::AnyMotion => true,
                    TerminalMouseMode::None
                    | TerminalMouseMode::Press
                    | TerminalMouseMode::PressRelease => false,
                };
                if send_motion {
                    let button = (0..3)
                        .find(|index| actions.buttons_down & (1 << index) != 0)
                        .map_or(3, |index| index as u8);
                    if let Some(report) = encode_mouse_report(
                        encoding,
                        button,
                        current_modifiers,
                        col,
                        row,
                        true,
                        false,
                    ) {
                        actions.reports.push(report);
                    }
                }
            }
            egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            } => {
                pointer_position = Some(*pos);
                let Some((button_code, button_mask)) = pointer_button_code(*button) else {
                    continue;
                };
                let is_tracked_release = !pressed && actions.buttons_down & button_mask != 0;
                let Some((col, row)) =
                    mouse_cell_coordinates(*pos, surface, rows, cols, is_tracked_release)
                else {
                    continue;
                };
                if *pressed {
                    if let Some(report) = encode_mouse_report(
                        encoding,
                        button_code,
                        *modifiers,
                        col,
                        row,
                        false,
                        false,
                    ) {
                        actions.reports.push(report);
                    }
                    actions.buttons_down |= button_mask;
                } else {
                    if is_tracked_release && mode != TerminalMouseMode::Press {
                        let release_code = if encoding == TerminalMouseEncoding::Sgr {
                            button_code
                        } else {
                            3
                        };
                        if let Some(report) = encode_mouse_report(
                            encoding,
                            release_code,
                            *modifiers,
                            col,
                            row,
                            false,
                            true,
                        ) {
                            actions.reports.push(report);
                        }
                    }
                    actions.buttons_down &= !button_mask;
                }
            }
            egui::Event::MouseWheel {
                unit,
                delta,
                modifiers,
            } => {
                let Some(position) = pointer_position else {
                    continue;
                };
                let Some((col, row)) = mouse_cell_coordinates(position, surface, rows, cols, false)
                else {
                    continue;
                };
                let steps = match unit {
                    egui::MouseWheelUnit::Point => delta.y / 40.0,
                    egui::MouseWheelUnit::Line => delta.y,
                    egui::MouseWheelUnit::Page => delta.y * 3.0,
                };
                if !steps.is_finite() {
                    continue;
                }
                actions.wheel_remainder += steps;
                let whole_steps = actions.wheel_remainder.trunc() as i32;
                actions.wheel_remainder -= whole_steps as f32;
                for _ in 0..whole_steps.unsigned_abs() {
                    let wheel_button = if whole_steps > 0 { 64 } else { 65 };
                    if let Some(report) = encode_mouse_report(
                        encoding,
                        wheel_button,
                        *modifiers,
                        col,
                        row,
                        false,
                        false,
                    ) {
                        actions.reports.push(report);
                    }
                }
            }
            _ => {}
        }
    }

    actions
}

fn terminal_input_target(
    page: AppPage,
    focused_session: Option<u64>,
    statuses: &HashMap<u64, SessionStatus>,
) -> Option<u64> {
    if page != AppPage::Live {
        return None;
    }

    focused_session.filter(|session_id| {
        matches!(
            statuses.get(session_id),
            Some(SessionStatus::Running | SessionStatus::Idle | SessionStatus::WaitingForInput)
        )
    })
}

fn terminal_modifier_number(modifiers: egui::Modifiers) -> u8 {
    1 + u8::from(modifiers.shift) + 2 * u8::from(modifiers.alt) + 4 * u8::from(modifiers.ctrl)
}

fn command_modifier(modifiers: egui::Modifiers) -> bool {
    modifiers.ctrl || modifiers.command || modifiers.mac_cmd
}

fn modified_cursor_sequence(
    final_byte: char,
    modifiers: egui::Modifiers,
    application_cursor: bool,
) -> Vec<u8> {
    let modifier = terminal_modifier_number(modifiers);
    let sequence = if modifier == 1 && application_cursor {
        format!("\x1bO{final_byte}")
    } else if modifier == 1 {
        format!("\x1b[{final_byte}")
    } else {
        format!("\x1b[1;{modifier}{final_byte}")
    };
    sequence.into_bytes()
}

fn modified_function_sequence(final_byte: char, modifiers: egui::Modifiers) -> Vec<u8> {
    let modifier = terminal_modifier_number(modifiers);
    let sequence = if modifier == 1 {
        format!("\x1bO{final_byte}")
    } else {
        format!("\x1b[1;{modifier}{final_byte}")
    };
    sequence.into_bytes()
}

fn modified_tilde_sequence(number: u8, modifiers: egui::Modifiers) -> Vec<u8> {
    let modifier = terminal_modifier_number(modifiers);
    let sequence = if modifier == 1 {
        format!("\x1b[{number}~")
    } else {
        format!("\x1b[{number};{modifier}~")
    };
    sequence.into_bytes()
}

fn terminal_control_byte(key: egui::Key) -> Option<u8> {
    use egui::Key;

    let byte = match key {
        Key::A => b'a',
        Key::B => b'b',
        Key::C => b'c',
        Key::D => b'd',
        Key::E => b'e',
        Key::F => b'f',
        Key::G => b'g',
        Key::H => b'h',
        Key::I => b'i',
        Key::J => b'j',
        Key::K => b'k',
        Key::L => b'l',
        Key::M => b'm',
        Key::N => b'n',
        Key::O => b'o',
        Key::P => b'p',
        Key::Q => b'q',
        Key::R => b'r',
        Key::S => b's',
        Key::T => b't',
        Key::U => b'u',
        Key::V => b'v',
        Key::W => b'w',
        Key::X => b'x',
        Key::Y => b'y',
        Key::Z => b'z',
        Key::Space | Key::Num2 => return Some(0),
        Key::Num3 | Key::OpenBracket => return Some(0x1b),
        Key::Num4 | Key::Backslash => return Some(0x1c),
        Key::Num5 | Key::CloseBracket => return Some(0x1d),
        Key::Num6 => return Some(0x1e),
        Key::Num7 | Key::Slash => return Some(0x1f),
        Key::Num8 | Key::Questionmark => return Some(0x7f),
        _ => return None,
    };
    Some(byte & 0x1f)
}

fn is_textual_key(key: egui::Key) -> bool {
    use egui::Key;

    matches!(
        key,
        Key::A
            | Key::B
            | Key::C
            | Key::D
            | Key::E
            | Key::F
            | Key::G
            | Key::H
            | Key::I
            | Key::J
            | Key::K
            | Key::L
            | Key::M
            | Key::N
            | Key::O
            | Key::P
            | Key::Q
            | Key::R
            | Key::S
            | Key::T
            | Key::U
            | Key::V
            | Key::W
            | Key::X
            | Key::Y
            | Key::Z
            | Key::Num0
            | Key::Num1
            | Key::Num2
            | Key::Num3
            | Key::Num4
            | Key::Num5
            | Key::Num6
            | Key::Num7
            | Key::Num8
            | Key::Num9
            | Key::Space
            | Key::Colon
            | Key::Comma
            | Key::Backslash
            | Key::Slash
            | Key::Pipe
            | Key::Questionmark
            | Key::Exclamationmark
            | Key::OpenBracket
            | Key::CloseBracket
            | Key::OpenCurlyBracket
            | Key::CloseCurlyBracket
            | Key::Backtick
            | Key::Minus
            | Key::Period
            | Key::Plus
            | Key::Equals
            | Key::Semicolon
            | Key::Quote
    )
}

fn terminal_key_bytes(
    key: egui::Key,
    modifiers: egui::Modifiers,
    application_cursor: bool,
) -> Option<Vec<u8>> {
    use egui::Key;

    if modifiers.ctrl {
        if let Some(byte) = terminal_control_byte(key) {
            let mut bytes = Vec::new();
            if modifiers.alt {
                bytes.push(0x1b);
            }
            bytes.push(byte);
            return Some(bytes);
        }
    }

    let bytes = match key {
        Key::ArrowUp => modified_cursor_sequence('A', modifiers, application_cursor),
        Key::ArrowDown => modified_cursor_sequence('B', modifiers, application_cursor),
        Key::ArrowRight => modified_cursor_sequence('C', modifiers, application_cursor),
        Key::ArrowLeft => modified_cursor_sequence('D', modifiers, application_cursor),
        Key::Home => modified_cursor_sequence('H', modifiers, false),
        Key::End => modified_cursor_sequence('F', modifiers, false),
        Key::Insert => modified_tilde_sequence(2, modifiers),
        Key::Delete => modified_tilde_sequence(3, modifiers),
        Key::PageUp => modified_tilde_sequence(5, modifiers),
        Key::PageDown => modified_tilde_sequence(6, modifiers),
        Key::F1 => modified_function_sequence('P', modifiers),
        Key::F2 => modified_function_sequence('Q', modifiers),
        Key::F3 => modified_function_sequence('R', modifiers),
        Key::F4 => modified_function_sequence('S', modifiers),
        Key::F5 => modified_tilde_sequence(15, modifiers),
        Key::F6 => modified_tilde_sequence(17, modifiers),
        Key::F7 => modified_tilde_sequence(18, modifiers),
        Key::F8 => modified_tilde_sequence(19, modifiers),
        Key::F9 => modified_tilde_sequence(20, modifiers),
        Key::F10 => modified_tilde_sequence(21, modifiers),
        Key::F11 => modified_tilde_sequence(23, modifiers),
        Key::F12 => modified_tilde_sequence(24, modifiers),
        Key::Escape => vec![0x1b],
        Key::Tab if modifiers.shift => {
            if terminal_modifier_number(modifiers) == 2 {
                b"\x1b[Z".to_vec()
            } else {
                modified_cursor_sequence('Z', modifiers, false)
            }
        }
        Key::Tab => vec![b'\t'],
        Key::Backspace => vec![0x7f],
        Key::Enter => vec![b'\r'],
        _ => return None,
    };

    if modifiers.alt
        && !matches!(
            key,
            Key::ArrowUp
                | Key::ArrowDown
                | Key::ArrowLeft
                | Key::ArrowRight
                | Key::Home
                | Key::End
                | Key::Insert
                | Key::Delete
                | Key::PageUp
                | Key::PageDown
                | Key::F1
                | Key::F2
                | Key::F3
                | Key::F4
                | Key::F5
                | Key::F6
                | Key::F7
                | Key::F8
                | Key::F9
                | Key::F10
                | Key::F11
                | Key::F12
                | Key::Tab
        )
    {
        let mut prefixed = vec![0x1b];
        prefixed.extend(bytes);
        Some(prefixed)
    } else {
        Some(bytes)
    }
}

fn terminal_mouse_target(
    page: AppPage,
    focused_session: Option<u64>,
    statuses: &HashMap<u64, SessionStatus>,
    terminal_rects: &HashMap<u64, egui::Rect>,
) -> Option<u64> {
    terminal_input_target(page, focused_session, statuses)
        .filter(|session_id| terminal_rects.contains_key(session_id))
}

fn terminal_surface_at(
    position: egui::Pos2,
    terminal_rects: &HashMap<u64, egui::Rect>,
) -> Option<u64> {
    terminal_rects
        .iter()
        .find(|(_, rect)| rect.contains(position))
        .map(|(session_id, _)| *session_id)
}

fn translate_terminal_events(
    events: &[egui::Event],
    application_cursor: bool,
    bracketed_paste: bool,
    current_modifiers: egui::Modifiers,
) -> TerminalInputActions {
    let mut actions = TerminalInputActions::default();
    let mut suppress_text = false;
    let mut prefix_next_text = false;

    for event in events {
        match event {
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                suppress_text = false;
                prefix_next_text = false;
                let command = command_modifier(*modifiers);
                if *key == egui::Key::Copy || (*key == egui::Key::C && modifiers.shift && command) {
                    actions.copy_screen = true;
                    suppress_text = true;
                } else if *key == egui::Key::Paste || (*key == egui::Key::V && command) {
                    suppress_text = true;
                } else {
                    let is_control_text = modifiers.ctrl && terminal_control_byte(*key).is_some();
                    if let Some(bytes) = terminal_key_bytes(*key, *modifiers, application_cursor) {
                        actions.bytes.extend(bytes);
                        suppress_text = is_control_text;
                    } else if modifiers.alt && is_textual_key(*key) {
                        prefix_next_text = true;
                    }
                }
            }
            egui::Event::Text(text) => {
                if suppress_text {
                    suppress_text = false;
                    prefix_next_text = false;
                    continue;
                }
                if prefix_next_text {
                    actions.bytes.push(0x1b);
                }
                actions.bytes.extend_from_slice(text.as_bytes());
                prefix_next_text = false;
            }
            egui::Event::Paste(text) => {
                suppress_text = false;
                prefix_next_text = false;
                if bracketed_paste {
                    actions.bytes.extend_from_slice(b"\x1b[200~");
                }
                actions.bytes.extend_from_slice(text.as_bytes());
                if bracketed_paste {
                    actions.bytes.extend_from_slice(b"\x1b[201~");
                }
            }
            egui::Event::Copy => {
                suppress_text = false;
                prefix_next_text = false;
                if current_modifiers.ctrl && !current_modifiers.shift && !current_modifiers.mac_cmd
                {
                    actions.bytes.push(0x03);
                } else {
                    actions.copy_screen = true;
                }
            }
            egui::Event::Cut => {
                suppress_text = false;
                prefix_next_text = false;
                if current_modifiers.ctrl && !current_modifiers.mac_cmd {
                    actions.bytes.push(0x18);
                }
            }
            _ => {
                suppress_text = false;
                prefix_next_text = false;
            }
        }
    }

    actions
}

fn render_terminal(
    ui: &mut egui::Ui,
    snapshot: &TerminalSnapshot,
    terminal_focused: bool,
) -> egui::Rect {
    let response = egui::Frame::new()
        .fill(egui::Color32::from_rgb(13, 20, 27))
        .inner_margin(8.0)
        .stroke(egui::Stroke::new(
            1.0_f32,
            egui::Color32::from_rgb(38, 52, 66),
        ))
        .corner_radius(8.0)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::both()
                .max_height((snapshot.rows as f32 * 16.0).min(ui.available_height()))
                .scroll_source(
                    if snapshot.mouse_mode != TerminalMouseMode::None && terminal_focused {
                        egui::containers::scroll_area::ScrollSource::NONE
                    } else {
                        egui::containers::scroll_area::ScrollSource::ALL
                    },
                )
                .show(ui, |ui| {
                    ui.set_min_width((snapshot.cols as f32 * 8.0).max(ui.available_width()));
                    for (row_index, row) in snapshot.cells.iter().enumerate() {
                        ui.horizontal(|row_ui| {
                            row_ui.spacing_mut().item_spacing.x = 0.0;
                            for (col_index, cell) in row.iter().enumerate() {
                                let text = if cell.text.is_empty() {
                                    " "
                                } else {
                                    &cell.text
                                };
                                let mut rich = egui::RichText::new(text)
                                    .monospace()
                                    .family(egui::FontFamily::Monospace);
                                if let Some(rgb) = cell.foreground {
                                    rich =
                                        rich.color(egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
                                } else {
                                    rich = rich.color(egui::Color32::from_rgb(232, 238, 245));
                                }
                                if let Some(rgb) = cell.background {
                                    rich = rich.background_color(egui::Color32::from_rgb(
                                        rgb[0], rgb[1], rgb[2],
                                    ));
                                }
                                if cell.bold {
                                    rich = rich.strong();
                                }
                                if cell.italic {
                                    rich = rich.italics();
                                }
                                if cell.underline {
                                    rich = rich.underline();
                                }
                                if row_index as u16 == snapshot.cursor_row
                                    && col_index as u16 == snapshot.cursor_col
                                {
                                    rich = rich
                                        .background_color(egui::Color32::from_rgb(140, 221, 176));
                                    rich = rich.color(egui::Color32::from_rgb(11, 15, 20));
                                }
                                row_ui.add(egui::Label::new(rich).selectable(
                                    snapshot.mouse_mode == TerminalMouseMode::None
                                        || !terminal_focused,
                                ));
                            }
                        });
                    }
                })
        });
    response.inner.inner_rect
}

fn visible_session_ids(
    session_ids: &[u64],
    selected_session: Option<u64>,
    layout: LiveLayout,
) -> Vec<u64> {
    let mut visible = Vec::with_capacity(session_ids.len());
    if let Some(selected) = selected_session.filter(|id| session_ids.contains(id)) {
        visible.push(selected);
    }
    visible.extend(
        session_ids
            .iter()
            .copied()
            .filter(|id| Some(*id) != selected_session),
    );
    visible.truncate(layout.capacity());
    visible
}

struct TerminalSurfaceRender {
    resized: Option<(u16, u16)>,
    rect: Option<egui::Rect>,
}

fn render_session_surface(
    ui: &mut egui::Ui,
    session_id: u64,
    manager: &mut SessionManager,
    terminal_sizes: &mut HashMap<u64, (u16, u16)>,
    terminal_focused: bool,
) -> anyhow::Result<TerminalSurfaceRender> {
    let available = ui.available_rect_before_wrap();
    let cols = ((available.width() / 8.0) as u16).clamp(20, 300);
    let rows = ((available.height() / 16.0) as u16).clamp(10, 100);
    let resized = if terminal_sizes.get(&session_id) != Some(&(rows, cols)) {
        manager.resize(session_id, rows, cols)?;
        terminal_sizes.insert(session_id, (rows, cols));
        Some((rows, cols))
    } else {
        None
    };
    let terminal_rect = if let Some(snapshot) = manager.terminal_snapshot(session_id) {
        Some(render_terminal(ui, &snapshot, terminal_focused))
    } else {
        ui.label("Terminal screen is unavailable.");
        None
    };
    Ok(TerminalSurfaceRender {
        resized,
        rect: terminal_rect,
    })
}

struct LiveTileRender {
    selected: bool,
    terminal_rect: Option<egui::Rect>,
    resized: Option<(u16, u16)>,
}

fn render_live_tile(
    ui: &mut egui::Ui,
    session_id: u64,
    selected_session: Option<u64>,
    focused_terminal_session: Option<u64>,
    manager: &mut SessionManager,
    terminal_sizes: &mut HashMap<u64, (u16, u16)>,
) -> anyhow::Result<LiveTileRender> {
    let summary = manager
        .summaries()
        .into_iter()
        .find(|summary| summary.id == session_id)
        .ok_or_else(|| anyhow::anyhow!("session disappeared from the live workspace"))?;
    let mut selected = false;
    let mut terminal_rect = None;
    let mut resized = None;
    let mut render_error = None;
    egui::Frame::group(ui.style())
        .fill(egui::Color32::from_rgb(17, 25, 34))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                selected = ui
                    .selectable_label(
                        selected_session == Some(session_id),
                        format!(
                            "{} · {}",
                            summary.metadata.command,
                            status_text(Some(summary.status))
                        ),
                    )
                    .clicked();
            });
            ui.small(&summary.metadata.project_dir);
            if let Some(worktree) = &summary.metadata.worktree {
                ui.small(format!(
                    "Git worktree: {} · {}",
                    worktree.branch, worktree.path
                ));
            }
            match render_session_surface(
                ui,
                session_id,
                manager,
                terminal_sizes,
                focused_terminal_session == Some(session_id),
            ) {
                Ok(rendered) => {
                    resized = rendered.resized;
                    terminal_rect = rendered.rect;
                }
                Err(error) => {
                    let message = error.to_string();
                    ui.colored_label(egui::Color32::LIGHT_RED, &message);
                    render_error = Some(message);
                }
            }
        });
    if let Some(error) = render_error {
        anyhow::bail!(error);
    }
    Ok(LiveTileRender {
        selected,
        terminal_rect,
        resized,
    })
}

impl UcalApp {
    fn sync_project_state(&mut self) -> anyhow::Result<()> {
        let store = self
            .store
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("SQLite project storage is unavailable"))?;
        self.projects = store.list_projects()?;
        self.selected_project_id = store.selected_project_id()?;
        if let Some(selected_id) = self.selected_project_id {
            if let Some(project) = self
                .projects
                .iter()
                .find(|project| project.id == selected_id)
            {
                self.project_dir = project.path.clone();
            } else {
                self.selected_project_id = None;
                self.project_dir.clear();
            }
        }
        Ok(())
    }

    fn add_and_select_project(&mut self, path: &str, pinned: bool) -> anyhow::Result<()> {
        let validated = validate_project_directory(path)?;
        let store = self
            .store
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("SQLite project storage is unavailable"))?;
        let project = store.upsert_project(&validated.to_string_lossy(), pinned)?;
        let selected_path = store.select_project(project.id)?;
        self.selected_project_id = Some(project.id);
        self.project_dir = selected_path;
        self.projects = store.list_projects()?;
        Ok(())
    }

    fn select_project(&mut self, project_id: i64) -> anyhow::Result<()> {
        let store = self
            .store
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("SQLite project storage is unavailable"))?;
        let path = store.select_project(project_id)?;
        self.selected_project_id = Some(project_id);
        self.project_dir = path;
        self.projects = store.list_projects()?;
        Ok(())
    }

    fn set_project_pinned(&mut self, project_id: i64, pinned: bool) -> anyhow::Result<()> {
        {
            let store = self
                .store
                .as_mut()
                .ok_or_else(|| anyhow::anyhow!("SQLite project storage is unavailable"))?;
            store.set_project_pinned(project_id, pinned)?;
        }
        self.sync_project_state()
    }

    fn forget_project(&mut self, project_id: i64) -> anyhow::Result<()> {
        let store = self
            .store
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("SQLite project storage is unavailable"))?;
        store.remove_project(project_id)?;
        self.projects = store.list_projects()?;
        self.selected_project_id = store.selected_project_id()?;
        if self.selected_project_id.is_none() {
            self.project_dir.clear();
        }
        self.confirm_forget_project = None;
        Ok(())
    }

    fn cleanup_session_worktree(&mut self, session_id: i64) -> anyhow::Result<()> {
        let managed_root = SessionMetadata::worktree_root()?;
        {
            let store = self
                .store
                .as_mut()
                .ok_or_else(|| anyhow::anyhow!("SQLite session storage is unavailable"))?;
            store.cleanup_session_worktree(session_id, &managed_root)?;
            self.persisted_sessions = store.list_sessions()?;
        }
        self.pending_worktree_cleanup_id = None;
        self.worktree_cleanup_error = None;
        Ok(())
    }

    fn select_profile(&mut self, profile_id: i64) -> anyhow::Result<()> {
        if !self.profiles.iter().any(|profile| profile.id == profile_id) {
            anyhow::bail!("profile {profile_id} was not found");
        }
        let store = self
            .store
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("SQLite profile storage is unavailable"))?;
        store.select_profile(profile_id)?;
        self.selected_profile_id = Some(profile_id);
        self.page = AppPage::Overview;
        Ok(())
    }

    fn clear_selected_profile(&mut self) -> anyhow::Result<()> {
        let store = self
            .store
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("SQLite profile storage is unavailable"))?;
        store.clear_selected_profile()?;
        self.selected_profile_id = None;
        Ok(())
    }

    fn edit_profile(&mut self, profile_id: i64) -> anyhow::Result<()> {
        let profile = self
            .profiles
            .iter()
            .find(|profile| profile.id == profile_id)
            .ok_or_else(|| anyhow::anyhow!("profile {profile_id} was not found"))?;
        self.editing_profile_id = Some(profile_id);
        self.profile_name_input = profile.definition.name.clone();
        self.profile_agent_input = profile.definition.agent_id.clone();
        self.profile_extra_args_input = profile_args_to_text(&profile.definition.extra_args);
        self.profile_project_path_input =
            profile.definition.project_path.clone().unwrap_or_default();
        self.profile_environment_inputs = profile
            .definition
            .environment_variables
            .iter()
            .map(|variable| ProfileEnvironmentInput::new(variable.name.clone()))
            .collect();
        self.profile_error = None;
        Ok(())
    }

    fn save_profile_form(&mut self) -> anyhow::Result<()> {
        let result = self.save_profile_form_inner();
        for input in &mut self.profile_environment_inputs {
            input.clear();
        }
        result
    }

    fn save_profile_form_inner(&mut self) -> anyhow::Result<()> {
        if !self
            .agents
            .agents
            .iter()
            .any(|(id, _)| id == &self.profile_agent_input)
        {
            anyhow::bail!("profile must reference a currently configured agent");
        }
        let project_path = if self.profile_project_path_input.trim().is_empty() {
            None
        } else {
            let validated = validate_project_directory(&self.profile_project_path_input)?;
            let canonical = validated
                .canonicalize()
                .unwrap_or(validated)
                .to_string_lossy()
                .to_string();
            if !self
                .projects
                .iter()
                .any(|project| project.path == canonical)
            {
                anyhow::bail!("profile project must be added to UCAL Projects first");
            }
            Some(canonical)
        };
        let profile = ProfileDefinition {
            name: self.profile_name_input.clone(),
            agent_id: self.profile_agent_input.clone(),
            extra_args: profile_args_from_text(&self.profile_extra_args_input),
            project_path,
            environment_variables: Vec::new(),
        };
        let existing = self
            .editing_profile_id
            .and_then(|id| self.profiles.iter().find(|stored| stored.id == id).cloned());
        if self.editing_profile_id.is_some() && existing.is_none() {
            anyhow::bail!("profile no longer exists; reload profiles before saving");
        }
        let is_new_profile = self.editing_profile_id.is_none();
        let name_was_already_used = self.profiles.iter().any(|stored| {
            stored
                .definition
                .name
                .eq_ignore_ascii_case(profile.name.trim())
        });
        let store = self
            .store
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("SQLite profile storage is unavailable"))?;
        let result = save_profile(
            store,
            self.profile_secret_store.as_ref(),
            existing.as_ref(),
            profile.clone(),
            &mut self.profile_environment_inputs,
        );
        self.profiles = store.list_profiles()?;
        match result {
            Ok(outcome) => {
                self.editing_profile_id = Some(outcome.profile_id);
                self.profile_environment_inputs = self
                    .profiles
                    .iter()
                    .find(|stored| stored.id == outcome.profile_id)
                    .map(|stored| {
                        stored
                            .definition
                            .environment_variables
                            .iter()
                            .map(|variable| ProfileEnvironmentInput::new(variable.name.clone()))
                            .collect()
                    })
                    .unwrap_or_default();
                self.profile_error = outcome.cleanup_warning;
                Ok(())
            }
            Err(error) => {
                if is_new_profile && !name_was_already_used {
                    if let Some(retained) = self
                        .profiles
                        .iter()
                        .find(|stored| stored.definition.name == profile.name.trim())
                    {
                        self.editing_profile_id = Some(retained.id);
                    }
                }
                self.profile_error = Some(error.to_string());
                Err(error)
            }
        }
    }

    fn delete_profile(&mut self, profile_id: i64) -> anyhow::Result<()> {
        let keychain = Arc::clone(&self.profile_secret_store);
        let store = self
            .store
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("SQLite profile storage is unavailable"))?;
        delete_profile_secrets(store, keychain.as_ref(), profile_id)?;
        self.profiles = store.list_profiles()?;
        self.selected_profile_id = store.selected_profile_id()?;
        if self.editing_profile_id == Some(profile_id) {
            self.editing_profile_id = None;
            self.profile_name_input.clear();
            self.profile_extra_args_input.clear();
            self.profile_project_path_input.clear();
            self.profile_environment_inputs.clear();
            self.profile_agent_input = self
                .agents
                .agents
                .first()
                .map(|(id, _)| id.clone())
                .unwrap_or_default();
        }
        self.pending_delete_profile_id = None;
        Ok(())
    }

    fn launch_metadata(
        &mut self,
        mut metadata: SessionMetadata,
        rows: u16,
        cols: u16,
        profile_id: Option<i64>,
    ) -> anyhow::Result<u64> {
        let environment = match profile_id {
            Some(profile_id) => {
                let profile = self
                    .profiles
                    .iter()
                    .find(|profile| profile.id == profile_id)
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "the profile used by this session no longer exists; choose a profile before relaunch"
                        )
                    })?;
                let store = self.store.as_ref().ok_or_else(|| {
                    anyhow::anyhow!(
                        "SQLite profile storage is unavailable; cannot resolve profile secrets"
                    )
                })?;
                resolve_profile_environment(store, self.profile_secret_store.as_ref(), profile)?
            }
            None => HashMap::new(),
        };
        if self.settings.git_worktrees_enabled || metadata.worktree.is_some() {
            let worktree_root = SessionMetadata::worktree_root()?;
            let session_key = uuid::Uuid::new_v4().simple().to_string();
            prepare_session_worktree(
                &mut metadata,
                self.settings.git_worktrees_enabled,
                &worktree_root,
                &session_key,
            )?;
        }
        let waiting_patterns = self
            .agents
            .agents
            .iter()
            .find(|(_, agent)| agent.executable == metadata.command)
            .map(|(_, agent)| agent.waiting_for_input.clone())
            .unwrap_or_default();
        let session_id = self.manager.launch_with_environment(
            metadata.clone(),
            waiting_patterns,
            environment,
        )?;
        if let Some(profile_id) = profile_id {
            self.live_profile_ids.insert(session_id, profile_id);
        }
        self.selected_session = Some(session_id);
        self.selected_stored_session_id = None;
        self.page = AppPage::Live;

        if let Some(store) = &mut self.store {
            let stored_id = store.insert_session_with_profile(
                &metadata,
                PersistedSessionStatus::Running,
                rows,
                cols,
                profile_id,
            )?;
            self.live_store_ids.insert(session_id, stored_id);
            store.select_session(stored_id)?;
            self.persisted_sessions = store.list_sessions()?;
            self.selected_stored_session_id = Some(stored_id);
        }
        Ok(session_id)
    }

    fn focus_live_session(&mut self, session_id: u64) -> anyhow::Result<()> {
        if self.manager.status(session_id).is_none() {
            anyhow::bail!("session is no longer available");
        }
        let stored_id = self.live_store_ids.get(&session_id).copied();
        if let (Some(store), Some(stored_id)) = (&mut self.store, stored_id) {
            store.select_session(stored_id)?;
            self.persisted_sessions = store.list_sessions()?;
        }
        self.selected_session = Some(session_id);
        self.selected_stored_session_id = stored_id;
        self.page = AppPage::Live;
        Ok(())
    }

    fn select_stored_session(&mut self, stored_id: i64) -> anyhow::Result<()> {
        if !self
            .persisted_sessions
            .iter()
            .any(|session| session.id == stored_id)
        {
            anyhow::bail!("persisted session {stored_id} was not found");
        }
        if let Some(store) = &mut self.store {
            store.select_session(stored_id)?;
            self.persisted_sessions = store.list_sessions()?;
        }
        self.selected_session = None;
        self.selected_stored_session_id = Some(stored_id);
        self.page = AppPage::Live;
        Ok(())
    }

    fn stop_live_session(&mut self, session_id: u64) -> anyhow::Result<()> {
        self.manager.stop(session_id)?;
        let name = self
            .manager
            .summaries()
            .into_iter()
            .find(|summary| summary.id == session_id)
            .map(|summary| summary.metadata.command)
            .unwrap_or_else(|| format!("Session {session_id}"));
        record_activity_notice(
            &mut self.activity_events,
            self.settings.in_app_notices_enabled,
            format!("{name} stopped"),
        );
        if let (Some(store), Some(stored_id)) = (
            &mut self.store,
            self.live_store_ids.get(&session_id).copied(),
        ) {
            store.update_status(stored_id, PersistedSessionStatus::Exited)?;
            self.persisted_sessions = store.list_sessions()?;
        }
        Ok(())
    }

    fn send_broadcast_prompt(&mut self) {
        let mut bytes = self.broadcast_prompt.as_bytes().to_vec();
        bytes.push(b'\r');
        let mut recipients: Vec<_> = self.broadcast_recipients.iter().copied().collect();
        recipients.sort_unstable();
        let statuses: HashMap<_, _> = recipients
            .iter()
            .filter_map(|session_id| {
                self.manager
                    .status(*session_id)
                    .map(|status| (*session_id, status))
            })
            .collect();
        self.broadcast_report = Some(deliver_broadcast_to_selected(
            &recipients,
            &statuses,
            &bytes,
            |session_id, bytes| {
                self.manager
                    .write(session_id, bytes)
                    .map_err(|error| error.to_string())
            },
        ));
    }

    fn handle_terminal_input(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let statuses: HashMap<_, _> = self
            .manager
            .summaries()
            .into_iter()
            .map(|summary| (summary.id, summary.status))
            .collect();
        let Some(session_id) =
            terminal_input_target(self.page, self.focused_terminal_session, &statuses)
        else {
            return;
        };
        let Some(snapshot) = self.manager.terminal_snapshot(session_id) else {
            return;
        };
        let events = ctx.input(|input| input.raw.events.clone());
        let current_modifiers = ctx.input(|input| input.modifiers);
        let actions = translate_terminal_events(
            &events,
            snapshot.application_cursor,
            snapshot.bracketed_paste,
            current_modifiers,
        );
        if actions.copy_screen {
            ctx.copy_text(terminal_screen_text(&snapshot));
        }
        if !actions.bytes.is_empty() {
            if let Err(error) = self.manager.write(session_id, &actions.bytes) {
                self.launch_error = Some(error.to_string());
            }
        }
    }

    fn handle_terminal_mouse_input(
        &mut self,
        events: &[egui::Event],
        modifiers: egui::Modifiers,
        pointer_position: Option<egui::Pos2>,
        terminal_rects: &HashMap<u64, egui::Rect>,
    ) {
        let statuses: HashMap<_, _> = self
            .manager
            .summaries()
            .into_iter()
            .map(|summary| (summary.id, summary.status))
            .collect();
        let Some(session_id) = terminal_mouse_target(
            self.page,
            self.focused_terminal_session,
            &statuses,
            terminal_rects,
        ) else {
            self.terminal_mouse_buttons_down = 0;
            self.terminal_mouse_wheel_remainder = 0.0;
            return;
        };
        let Some(surface) = terminal_rects.get(&session_id).copied() else {
            self.terminal_mouse_buttons_down = 0;
            self.terminal_mouse_wheel_remainder = 0.0;
            return;
        };
        let Some(snapshot) = self.manager.terminal_snapshot(session_id) else {
            return;
        };
        let actions = translate_terminal_mouse_events(TerminalMouseInput {
            events,
            surface,
            rows: snapshot.rows,
            cols: snapshot.cols,
            mode: snapshot.mouse_mode,
            encoding: snapshot.mouse_encoding,
            current_modifiers: modifiers,
            pointer_position,
            buttons_down: self.terminal_mouse_buttons_down,
            wheel_remainder: self.terminal_mouse_wheel_remainder,
        });
        self.terminal_mouse_buttons_down = actions.buttons_down;
        self.terminal_mouse_wheel_remainder = actions.wheel_remainder;
        for report in actions.reports {
            if let Err(error) = self.manager.write(session_id, &report) {
                self.launch_error = Some(error.to_string());
            }
        }
    }

    fn send_notification_for_session(&mut self, session_id: u64, kind: DesktopNotificationKind) {
        let metadata = self
            .manager
            .summaries()
            .into_iter()
            .find(|summary| summary.id == session_id)
            .map(|summary| summary.metadata);
        let payload =
            session_notification_payload(kind, session_id, metadata.as_ref(), &self.agents);
        if let Err(error) = self.desktop_notifications.enqueue(payload) {
            self.notification_error = Some(format!("Desktop notification failed: {error}"));
        }
    }

    fn refresh_agent_health_checks(&mut self) {
        self.agent_health_generation = self.agent_health_generation.wrapping_add(1);
        self.agent_health.clear();
        let generation = self.agent_health_generation;
        let agents = self.agents.agents.clone();
        for (agent_id, agent) in agents {
            self.agent_health
                .insert(agent_id.clone(), AgentHealthStatus::Checking);
            if let Err(error) =
                self.agent_health_worker
                    .enqueue(generation, agent_id.clone(), agent)
            {
                self.agent_health
                    .insert(agent_id, AgentHealthStatus::Error(error));
            }
        }
    }

    fn drain_agent_health_results(&mut self) {
        while let Some(result) = self.agent_health_worker.try_recv() {
            if result.generation == self.agent_health_generation
                && self
                    .agents
                    .agents
                    .iter()
                    .any(|(agent_id, _)| agent_id == &result.agent_id)
            {
                self.agent_health.insert(result.agent_id, result.status);
            }
        }
    }

    fn reload_registry(&mut self) {
        match AgentRegistry::load_or_create_default() {
            Ok((agents, error)) => {
                self.agents = agents;
                self.registry_error = error;
                if self.selected_agent_id.as_ref().is_none_or(|id| {
                    !self
                        .agents
                        .agents
                        .iter()
                        .any(|(agent_id, _)| agent_id == id)
                }) {
                    self.selected_agent_id = self.agents.agents.first().map(|(id, _)| id.clone());
                }
                self.refresh_agent_health_checks();
            }
            Err(error) => self.registry_error = Some(error.to_string()),
        }
    }
}

impl eframe::App for UcalApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        apply_theme(ctx, self.settings.theme);
        let mut terminal_rects = HashMap::new();
        let mut copy_focused_screen = false;
        self.drain_agent_health_results();
        while let Some(error) = self.desktop_notifications.poll_error() {
            self.notification_error = Some(format!("Desktop notification failed: {error}"));
        }
        for event in self.manager.poll() {
            match event {
                ManagedEvent::Output { .. } => {}
                ManagedEvent::Exited {
                    session_id,
                    exit_code,
                } => {
                    if let Some(kind) = self.notification_transitions.observe(
                        self.settings.desktop_notifications_enabled,
                        session_id,
                        SessionStatus::Exited(exit_code),
                    ) {
                        self.send_notification_for_session(session_id, kind);
                    }
                    let name = self
                        .manager
                        .summaries()
                        .into_iter()
                        .find(|summary| summary.id == session_id)
                        .map(|summary| summary.metadata.command)
                        .unwrap_or_else(|| format!("Session {session_id}"));
                    record_activity_notice(
                        &mut self.activity_events,
                        self.settings.in_app_notices_enabled,
                        format!("{name} exited"),
                    );
                    if let Some(store) = &mut self.store {
                        if let Some(stored_id) = self.live_store_ids.get(&session_id).copied() {
                            if let Err(error) =
                                store.update_status(stored_id, PersistedSessionStatus::Exited)
                            {
                                self.store_error = Some(error.to_string());
                            }
                        }
                        match store.list_sessions() {
                            Ok(sessions) => self.persisted_sessions = sessions,
                            Err(error) => self.store_error = Some(error.to_string()),
                        }
                    }
                    if self.selected_session == Some(session_id) {
                        self.input.clear();
                    }
                }
                ManagedEvent::Error { session_id, .. } => {
                    self.notification_transitions.observe(
                        self.settings.desktop_notifications_enabled,
                        session_id,
                        SessionStatus::Error,
                    );
                    if let (Some(store), Some(stored_id)) = (
                        &mut self.store,
                        self.live_store_ids.get(&session_id).copied(),
                    ) {
                        if let Err(error) =
                            store.update_status(stored_id, PersistedSessionStatus::Error)
                        {
                            self.store_error = Some(error.to_string());
                        }
                    }
                    if self.selected_session == Some(session_id) {
                        self.input.clear();
                    }
                }
                ManagedEvent::StatusChanged { session_id, status } => {
                    if let Some(kind) = self.notification_transitions.observe(
                        self.settings.desktop_notifications_enabled,
                        session_id,
                        status,
                    ) {
                        self.send_notification_for_session(session_id, kind);
                    }
                    if status == SessionStatus::WaitingForInput {
                        let name = self
                            .manager
                            .summaries()
                            .into_iter()
                            .find(|summary| summary.id == session_id)
                            .map(|summary| summary.metadata.command)
                            .unwrap_or_else(|| format!("Session {session_id}"));
                        record_activity_notice(
                            &mut self.activity_events,
                            self.settings.in_app_notices_enabled,
                            format!("{name} is waiting for input"),
                        );
                    }
                }
            }
        }
        self.activity_events.truncate(8);

        egui::SidePanel::left("sessions")
            .resizable(true)
            .default_width(220.0)
            .show(ctx, |ui| {
                ui.heading("UCAL");
                if ui
                    .selectable_label(self.page == AppPage::Overview, "Overview")
                    .clicked()
                {
                    self.page = AppPage::Overview;
                }
                if ui
                    .selectable_label(self.page == AppPage::Live, "Live workspace")
                    .clicked()
                {
                    self.page = AppPage::Live;
                }
                if ui
                    .selectable_label(self.page == AppPage::Sessions, "All sessions")
                    .clicked()
                {
                    self.page = AppPage::Sessions;
                }
                if ui
                    .selectable_label(self.page == AppPage::Agents, "Agent registry")
                    .clicked()
                {
                    self.page = AppPage::Agents;
                }
                if ui
                    .selectable_label(self.page == AppPage::Projects, "Projects")
                    .clicked()
                {
                    self.page = AppPage::Projects;
                }
                if ui
                    .selectable_label(self.page == AppPage::Settings, "Settings")
                    .clicked()
                {
                    self.page = AppPage::Settings;
                }
                if ui
                    .selectable_label(self.page == AppPage::Profiles, "Profiles")
                    .clicked()
                {
                    self.page = AppPage::Profiles;
                }
                ui.separator();
                ui.heading("Sessions");
                let summaries = self.manager.summaries();
                for summary in summaries {
                    let label = format!(
                        "{} - {}",
                        summary.metadata.command,
                        match summary.status {
                            SessionStatus::Running => "Running",
                            SessionStatus::Idle => "Idle",
                            SessionStatus::WaitingForInput => "Waiting for input",
                            SessionStatus::Exited(code) => {
                                if code == -1 {
                                    "Stopped"
                                } else {
                                    "Exited"
                                }
                            }
                            SessionStatus::Error => "Error",
                        }
                    );
                    if ui
                        .selectable_label(self.selected_session == Some(summary.id), label)
                        .clicked()
                    {
                        if let Err(error) = self.focus_live_session(summary.id) {
                            self.store_error = Some(error.to_string());
                        }
                    }
                }

                ui.separator();
                ui.label("Previously launched");
                if let Some(error) = &self.worktree_cleanup_error {
                    ui.colored_label(
                        egui::Color32::LIGHT_RED,
                        format!("Worktree cleanup failed: {error}"),
                    );
                }
                let active_worktree_paths: HashSet<_> = self
                    .manager
                    .summaries()
                    .into_iter()
                    .filter(|summary| !matches!(summary.status, SessionStatus::Exited(_)))
                    .filter_map(|summary| {
                        summary
                            .metadata
                            .worktree
                            .map(|worktree| worktree.path)
                    })
                    .collect();
                let persisted_sessions = self.persisted_sessions.clone();
                for stored in persisted_sessions {
                    ui.horizontal(|ui| {
                        let selected = self.selected_stored_session_id == Some(stored.id);
                        if ui
                            .selectable_label(
                                selected,
                                format!(
                                    "{} {}",
                                    stored.metadata.command,
                                    stored.metadata.args.join(" ")
                                ),
                            )
                            .clicked()
                        {
                            if let Err(error) = self.select_stored_session(stored.id) {
                                self.store_error = Some(error.to_string());
                            }
                        }
                        let status = match stored.status {
                            PersistedSessionStatus::Running => "Running",
                            PersistedSessionStatus::Exited => "Exited",
                            PersistedSessionStatus::Error => "Error",
                            PersistedSessionStatus::Interrupted => "Interrupted",
                        };
                        ui.label(status);
                        if let Some(worktree) = &stored.metadata.worktree {
                            if worktree.removed {
                                ui.small(format!("{} · removed", worktree.branch));
                            } else {
                                ui.small(format!("{} · {}", worktree.branch, worktree.path));
                            }
                        }
                        let worktree_removed = stored
                            .metadata
                            .worktree
                            .as_ref()
                            .is_some_and(|worktree| worktree.removed);
                        if ui
                            .add_enabled(
                                stored.status != PersistedSessionStatus::Running
                                    && !worktree_removed,
                                egui::Button::new("Relaunch"),
                            )
                            .clicked()
                        {
                            if let Err(error) = self.launch_metadata(
                                stored.metadata.clone(),
                                stored.rows,
                                stored.cols,
                                stored.profile_id,
                            ) {
                                self.launch_error = Some(error.to_string());
                            }
                        }
                        if let Some(worktree) = &stored.metadata.worktree {
                            if worktree.removed {
                                ui.label("Cleaned");
                            } else {
                                let can_cleanup = stored.status == PersistedSessionStatus::Exited
                                    && !active_worktree_paths.contains(&worktree.path);
                                if self.pending_worktree_cleanup_id == Some(stored.id) {
                                    ui.label("Confirm below");
                                } else if ui
                                    .add_enabled(
                                        can_cleanup,
                                        egui::Button::new("Clean up worktree"),
                                    )
                                    .clicked()
                                {
                                    self.pending_worktree_cleanup_id = Some(stored.id);
                                    self.worktree_cleanup_error = None;
                                }
                            }
                        }
                    });
                    if self.pending_worktree_cleanup_id == Some(stored.id) {
                        if let Some(worktree) = stored.metadata.worktree.as_ref() {
                            if !worktree.removed {
                                ui.group(|ui| {
                                    ui.label(format!(
                                        "Remove worktree path '{}' on branch '{}'? Only this clean worktree will be removed; the branch and source project will remain.",
                                        worktree.path, worktree.branch
                                    ));
                                    ui.horizontal(|ui| {
                                        if ui.button("Confirm worktree removal").clicked() {
                                            if let Err(error) =
                                                self.cleanup_session_worktree(stored.id)
                                            {
                                                self.worktree_cleanup_error =
                                                    Some(error.to_string());
                                            }
                                        }
                                        if ui.button("Cancel").clicked() {
                                            self.pending_worktree_cleanup_id = None;
                                            self.worktree_cleanup_error = None;
                                        }
                                    });
                                });
                            }
                        }
                    }
                }
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading(match self.page {
                    AppPage::Overview => "Workspace overview",
                    AppPage::Live => "Live workspace",
                    AppPage::Sessions => "All sessions",
                    AppPage::Agents => "Agent registry",
                    AppPage::Projects => "Projects",
                    AppPage::Settings => "Settings",
                    AppPage::Profiles => "Profiles",
                });
                ui.separator();
                if ui
                    .selectable_label(self.page == AppPage::Overview, "Overview")
                    .clicked()
                {
                    self.page = AppPage::Overview;
                }
                if ui
                    .selectable_label(self.page == AppPage::Live, "Live")
                    .clicked()
                {
                    self.page = AppPage::Live;
                }
                if ui
                    .selectable_label(self.page == AppPage::Sessions, "Sessions")
                    .clicked()
                {
                    self.page = AppPage::Sessions;
                }
                if ui
                    .selectable_label(self.page == AppPage::Agents, "Agents")
                    .clicked()
                {
                    self.page = AppPage::Agents;
                }
                if ui
                    .selectable_label(self.page == AppPage::Projects, "Projects")
                    .clicked()
                {
                    self.page = AppPage::Projects;
                }
                if ui
                    .selectable_label(self.page == AppPage::Settings, "Settings")
                    .clicked()
                {
                    self.page = AppPage::Settings;
                }
                if ui
                    .selectable_label(self.page == AppPage::Profiles, "Profiles")
                    .clicked()
                {
                    self.page = AppPage::Profiles;
                }
            });
            if let Some(error) = &self.notification_error {
                ui.colored_label(
                    egui::Color32::LIGHT_RED,
                    format!("Desktop notification error: {error}"),
                );
            }

            if self.page == AppPage::Overview {
                ui.label("Projects, configured agents, running sessions and recent activity.");
                let sessions = self.manager.summaries();
                let active_count = sessions
                    .iter()
                    .filter(|summary| {
                        matches!(
                            summary.status,
                            SessionStatus::Running
                                | SessionStatus::Idle
                                | SessionStatus::WaitingForInput
                        )
                    })
                    .count();
                let waiting_count = sessions
                    .iter()
                    .filter(|summary| summary.status == SessionStatus::WaitingForInput)
                    .count();
                let stats = [
                    ("Projects", self.projects.len()),
                    ("Agents", self.agents.agents.len()),
                    ("Live sessions", active_count),
                    ("Needs input", waiting_count),
                ];
                let card_style = ui.style().clone();
                ui.columns(4, |columns| {
                    for (column, (label, value)) in columns.iter_mut().zip(stats) {
                        egui::Frame::group(&card_style).show(column, |ui| {
                            ui.label(label);
                            ui.heading(value.to_string());
                        });
                    }
                });

                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.heading("Sessions");
                        ui.label(self.project_dir.clone());
                    });
                    let mut open_session = None;
                    let overview_sessions: Vec<_> = sessions
                        .iter()
                        .filter(|summary| {
                            self.project_dir.is_empty()
                                || summary.metadata.project_dir == self.project_dir
                        })
                        .take(4)
                        .collect();
                    if overview_sessions.is_empty() {
                        ui.label("No live sessions for this project yet. Launch an agent below.");
                    }
                    for summary in overview_sessions {
                        if ui
                            .button(format!(
                                "{} · {} · Open live",
                                summary.metadata.command,
                                status_text(Some(summary.status))
                            ))
                            .clicked()
                        {
                            open_session = Some(summary.id);
                        }
                    }
                    if let Some(session_id) = open_session {
                        if let Err(error) = self.focus_live_session(session_id) {
                            self.store_error = Some(error.to_string());
                        }
                    }
                });

                if !self.activity_events.is_empty() {
                    ui.group(|ui| {
                        ui.heading("Recent activity · in-app");
                        for event in self.activity_events.iter().take(4) {
                            ui.label(event);
                        }
                    });
                }
            } else if self.page == AppPage::Live {
                ui.label("Real PTY sessions from this process. Layout changes resize each session terminal.");
                if let Some(error) = &self.launch_error {
                    ui.colored_label(egui::Color32::LIGHT_RED, format!("Session error: {error}"));
                }
                if let Some(error) = &self.store_error {
                    ui.colored_label(egui::Color32::LIGHT_RED, format!("SQLite store error: {error}"));
                }
            }

            if self.page == AppPage::Overview {
            ui.heading("Quick launch");
            ui.horizontal(|ui| {
                ui.label("Project:");
                ui.text_edit_singleline(&mut self.project_dir);
                if ui.button("Browse").clicked() {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        match folder.to_str() {
                            Some(path) if self.store.is_some() => {
                                if let Err(error) = self.add_and_select_project(path, false) {
                                    self.launch_error = Some(error.to_string());
                                }
                            }
                            Some(path) => match validate_project_directory(path) {
                                Ok(validated) => {
                                    self.project_dir = validated.to_string_lossy().to_string();
                                    self.selected_project_id = None;
                                }
                                Err(error) => self.launch_error = Some(error.to_string()),
                            },
                            None => {
                                self.launch_error =
                                    Some("selected folder path is not valid UTF-8".into())
                            }
                        }
                    }
                }
                if ui.button("Pin").clicked() {
                    if self.store.is_some() {
                        if let Err(error) =
                            self.add_and_select_project(&self.project_dir.clone(), true)
                        {
                            self.launch_error = Some(error.to_string());
                        }
                    } else {
                        match validate_project_directory(&self.project_dir) {
                            Ok(_) => {}
                            Err(error) => self.launch_error = Some(error.to_string()),
                        }
                    }
                }
            });
            if !self.projects.is_empty() {
                ui.horizontal(|ui| {
                    ui.label("Recent/pinned:");
                    let projects = self.projects.clone();
                    for project in projects {
                        let label = if project.pinned {
                            format!("* {}", project.path)
                        } else {
                            project.path.clone()
                        };
                        if ui.button(label).clicked() {
                            if self.store.is_some() {
                                if let Err(error) = self.select_project(project.id) {
                                    self.launch_error = Some(error.to_string());
                                }
                            } else {
                                self.project_dir = project.path;
                                self.selected_project_id = None;
                            }
                        }
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.label("Profile:");
                let mut selected_profile = self.selected_profile_id;
                egui::ComboBox::from_id_salt("launch_profile")
                    .selected_text(
                        selected_profile
                            .and_then(|id| {
                                self.profiles
                                    .iter()
                                    .find(|profile| profile.id == id)
                                    .map(|profile| profile.definition.name.as_str())
                            })
                            .unwrap_or("Manual agent selection"),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut selected_profile,
                            None,
                            "Manual agent selection",
                        );
                        for profile in &self.profiles {
                            ui.selectable_value(
                                &mut selected_profile,
                                Some(profile.id),
                                &profile.definition.name,
                            );
                        }
                    });
                if selected_profile != self.selected_profile_id {
                    let result = match selected_profile {
                        Some(id) => self.select_profile(id),
                        None => self.clear_selected_profile(),
                    };
                    if let Err(error) = result {
                        self.launch_error = Some(error.to_string());
                    }
                }
                if let Some(profile_id) = self.selected_profile_id {
                    if let Some(profile) =
                        self.profiles.iter().find(|profile| profile.id == profile_id)
                    {
                        ui.label(format!(
                            "{} · {} · {} extra arg(s)",
                            profile.definition.name,
                            profile.definition.agent_id,
                            profile.definition.extra_args.len()
                        ));
                    }
                }
                if ui.button("Manage profiles").clicked() {
                    self.page = AppPage::Profiles;
                }
            });
            ui.horizontal(|ui| {
                ui.label("Agent:");
                if let Some(profile_id) = self.selected_profile_id {
                    if let Some(profile) =
                        self.profiles.iter().find(|profile| profile.id == profile_id)
                    {
                        ui.label(format!(
                            "{} (from selected profile)",
                            profile.definition.agent_id
                        ));
                    } else {
                        ui.colored_label(egui::Color32::LIGHT_RED, "Selected profile is missing.");
                    }
                } else if self.agents.agents.is_empty() {
                    ui.label("No agents configured");
                } else {
                    let mut selected = self.selected_agent_id.clone();
                    egui::ComboBox::from_id_salt("agent_registry")
                        .selected_text(
                            selected
                                .as_deref()
                                .and_then(|id| {
                                    self.agents
                                        .agents
                                        .iter()
                                        .find(|(agent_id, _)| agent_id == id)
                                        .map(|(_, agent)| agent.name.as_str())
                                })
                                .unwrap_or("Select agent"),
                        )
                        .show_ui(ui, |ui| {
                            for (id, agent) in &self.agents.agents {
                                let available = executable_available(&agent.executable);
                                ui.selectable_value(
                                    &mut selected,
                                    Some(id.clone()),
                                    format!(
                                        "{} ({})",
                                        agent.name,
                                        if available { "available" } else { "not found" }
                                    ),
                                );
                            }
                        });
                    self.selected_agent_id = selected;
                    if let Some(id) = &self.selected_agent_id {
                        if let Some((_, agent)) = self
                            .agents
                            .agents
                            .iter()
                            .find(|(agent_id, _)| agent_id == id)
                        {
                            ui.label(format!("{} {}", agent.executable, agent.args.join(" ")));
                        }
                    }
                }
                if ui.button("Launch").clicked() {
                    let profile_id = self.selected_profile_id;
                    let prepared = if let Some(profile_id) = profile_id {
                        let profile = self
                            .profiles
                            .iter()
                            .find(|profile| profile.id == profile_id)
                            .cloned()
                            .ok_or_else(|| anyhow::anyhow!("selected profile was not found"));
                        profile.and_then(|profile| {
                            self.agents
                                .prepare_profile_launch(&profile.definition, &self.project_dir)
                        })
                    } else {
                        self.selected_agent_id
                            .as_deref()
                            .ok_or_else(|| anyhow::anyhow!("select a configured agent"))
                            .and_then(|id| self.agents.prepare_launch(id, &self.project_dir))
                    };
                    let mut metadata = match prepared {
                        Ok(metadata) => metadata,
                        Err(error) => {
                            self.launch_error = Some(error.to_string());
                            return;
                        }
                    };
                    if self.store.is_some() {
                        match self.add_and_select_project(&metadata.project_dir.clone(), false) {
                            Ok(()) => metadata.project_dir = self.project_dir.clone(),
                            Err(error) => {
                                self.store_error = Some(error.to_string());
                                return;
                            }
                        }
                    }
                    if let Err(error) = self.launch_metadata(metadata, 24, 100, profile_id) {
                        self.launch_error = Some(error.to_string());
                    }
                }
            });
            if let Some(error) = &self.launch_error {
                ui.colored_label(egui::Color32::LIGHT_RED, format!("Launch error: {error}"));
            }
            if let Some(error) = &self.registry_error {
                ui.colored_label(
                    egui::Color32::LIGHT_RED,
                    format!("Agent registry error: {error}"),
                );
            }
            if let Some(error) = &self.store_error {
                ui.colored_label(
                    egui::Color32::LIGHT_RED,
                    format!("SQLite store error: {error}"),
                );
            }
            if let Ok(path) = AgentRegistry::config_path() {
                ui.horizontal(|ui| {
                    ui.label(format!("Agent config: {}", path.display()));
                    if ui.button("Reload registry").clicked() {
                        self.reload_registry();
                    }
                });
            }
            }

            if self.page == AppPage::Sessions {
                ui.label("Search and filter live or previously launched sessions.");
                let entries = collect_session_entries(
                    &self.manager,
                    &self.persisted_sessions,
                    &self.live_store_ids,
                    &self.live_profile_ids,
                );
                let mut project_paths: Vec<_> = entries
                    .iter()
                    .map(|entry| entry.metadata.project_dir.clone())
                    .collect();
                project_paths.sort();
                project_paths.dedup();
                ui.horizontal(|ui| {
                    ui.label("Search:");
                    ui.text_edit_singleline(&mut self.session_query);
                    egui::ComboBox::from_id_salt("session_status_filter")
                        .selected_text(self.session_status_filter.label())
                        .show_ui(ui, |ui| {
                            for filter in [
                                SessionStatusFilter::All,
                                SessionStatusFilter::Active,
                                SessionStatusFilter::Waiting,
                                SessionStatusFilter::Exited,
                                SessionStatusFilter::Error,
                                SessionStatusFilter::Interrupted,
                            ] {
                                ui.selectable_value(
                                    &mut self.session_status_filter,
                                    filter,
                                    filter.label(),
                                );
                            }
                        });
                    egui::ComboBox::from_id_salt("session_project_filter")
                        .selected_text(if self.session_project_filter.is_empty() {
                            "All projects".to_string()
                        } else {
                            self.session_project_filter.clone()
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.session_project_filter,
                                String::new(),
                                "All projects",
                            );
                            for path in &project_paths {
                                ui.selectable_value(
                                    &mut self.session_project_filter,
                                    path.clone(),
                                    path,
                                );
                            }
                        });
                });
                let filtered = filter_session_entries(
                    &entries,
                    &self.session_query,
                    self.session_status_filter,
                    &self.session_project_filter,
                );
                ui.label(format!("{} matching sessions", filtered.len()));
                if filtered.is_empty() {
                    ui.group(|ui| {
                        ui.label("No sessions match these filters. Clear the search or launch an agent from Overview.");
                    });
                }
                for entry in filtered {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.heading(&entry.metadata.command);
                            ui.label(entry.status.label());
                            let selected = match entry.source {
                                SessionEntrySource::Live(id) => {
                                    self.selected_session == Some(id)
                                }
                                SessionEntrySource::Stored(id) => {
                                    self.selected_session.is_none()
                                        && self.selected_stored_session_id == Some(id)
                                }
                            };
                            if selected {
                                ui.weak("Selected");
                            }
                        });
                        ui.label(format!("Project: {}", entry.metadata.project_dir));
                        ui.small(format!("Arguments: {}", entry.metadata.args.join(" ")));
                        ui.horizontal(|ui| match entry.source {
                            SessionEntrySource::Live(session_id) => {
                                if ui.button("Focus").clicked() {
                                    if let Err(error) = self.focus_live_session(session_id) {
                                        self.launch_error = Some(error.to_string());
                                    }
                                }
                                if entry.status.is_active() {
                                    if ui.button("Stop").clicked() {
                                        if let Err(error) = self.stop_live_session(session_id) {
                                            self.launch_error = Some(error.to_string());
                                        }
                                    }
                                } else if ui.button("Relaunch").clicked() {
                                    if let Err(error) = self.launch_metadata(
                                        entry.metadata.clone(),
                                        entry.terminal_size.0,
                                        entry.terminal_size.1,
                                        entry.profile_id,
                                    ) {
                                        self.launch_error = Some(error.to_string());
                                    }
                                }
                            }
                            SessionEntrySource::Stored(stored_id) => {
                                if ui.button("Select").clicked() {
                                    if let Err(error) = self.select_stored_session(stored_id) {
                                        self.store_error = Some(error.to_string());
                                    }
                                }
                                if ui.button("Relaunch").clicked() {
                                    if let Err(error) = self.launch_metadata(
                                        entry.metadata.clone(),
                                        entry.terminal_size.0,
                                        entry.terminal_size.1,
                                        entry.profile_id,
                                    ) {
                                        self.launch_error = Some(error.to_string());
                                    }
                                }
                            }
                        });
                    });
                }
                if let Some(error) = &self.launch_error {
                    ui.colored_label(egui::Color32::LIGHT_RED, format!("Session action error: {error}"));
                }
                if let Some(error) = &self.store_error {
                    ui.colored_label(egui::Color32::LIGHT_RED, format!("SQLite store error: {error}"));
                }
            }

            if self.page == AppPage::Agents {
                ui.label("Configured from the user TOML registry; UCAL does not edit or enable agents here.");
                ui.horizontal(|ui| {
                    match AgentRegistry::config_path() {
                        Ok(path) => {
                            ui.label(format!("Registry: {}", path.display()));
                        }
                        Err(error) => {
                            ui.colored_label(
                                egui::Color32::LIGHT_RED,
                                format!("Cannot locate agent registry: {error}"),
                            );
                        }
                    }
                    if ui.button("Reload registry").clicked() {
                        self.reload_registry();
                    }
                });
                if let Some(error) = &self.registry_error {
                    ui.colored_label(
                        egui::Color32::LIGHT_RED,
                        format!("Agent registry error: {error}"),
                    );
                }
                if self.agents.agents.is_empty() {
                    ui.group(|ui| {
                        ui.label("No valid agents are configured. Check the TOML file or add entries there, then reload.");
                    });
                }
                for (id, agent) in &self.agents.agents {
                    let id = id.clone();
                    let name = agent.name.clone();
                    let executable = agent.executable.clone();
                    let args = agent.args.clone();
                    let version_check_configured = agent
                        .version_check
                        .as_ref()
                        .is_some_and(|args| !args.is_empty());
                    let waiting_patterns = agent.waiting_for_input.clone();
                    let health = self
                        .agent_health
                        .get(&id)
                        .cloned()
                        .unwrap_or(AgentHealthStatus::Checking);
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.heading(name);
                            ui.label(health.display_text());
                        });
                        ui.label(format!("ID: {id}"));
                        ui.label(format!("Executable: {executable}"));
                        ui.label(format!("Arguments: {}", args.join(" ")));
                        if version_check_configured {
                            ui.label("Version check: configured");
                        } else {
                            ui.label("Version check: not configured");
                        }
                        if !waiting_patterns.is_empty() {
                            ui.label(format!(
                                "Waiting patterns: {}",
                                waiting_patterns.join(" · ")
                            ));
                        }
                        if ui.button("Select for launch").clicked() {
                            self.selected_agent_id = Some(id.clone());
                            self.page = AppPage::Overview;
                        }
                    });
                }
            }

            if self.page == AppPage::Settings {
                ui.label("These preferences have real behavior and save to SQLite immediately.");
                let previous_settings = self.settings;
                ui.group(|ui| {
                    ui.heading("Appearance");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.settings.theme, ThemePreference::Dark, "Dark");
                        ui.radio_value(&mut self.settings.theme, ThemePreference::Light, "Light");
                    });
                    ui.heading("In-app notices");
                    ui.checkbox(
                        &mut self.settings.in_app_notices_enabled,
                        "Show waiting and exit notices",
                    );
                    ui.heading("Desktop notifications");
                    ui.checkbox(
                        &mut self.settings.desktop_notifications_enabled,
                        "Show native notifications for waiting and exited agents",
                    );
                    ui.small("Notifications contain only the configured agent name or session label and the project folder name. Clicking a notification does not focus UCAL.");
                    ui.heading("Startup");
                    ui.checkbox(
                        &mut self.settings.restore_workspace_on_startup,
                        "Restore last project, selected session and Live layout",
                    );
                    ui.small("This preference takes effect the next time UCAL starts. Saved sessions are never reattached automatically.");
                    ui.heading("Git worktree isolation");
                    ui.checkbox(
                        &mut self.settings.git_worktrees_enabled,
                        "Launch new sessions in a separate Git worktree",
                    );
                    ui.small("Opt-in and off by default; requires Git on PATH. Worktrees branch from HEAD, so uncommitted shared-project changes are not copied. Setup errors block launch rather than falling back. Worktrees remain after exit or forgetting a session; cleanup is not yet exposed.");
                });
                if self.settings != previous_settings {
                    if previous_settings.in_app_notices_enabled
                        && !self.settings.in_app_notices_enabled
                    {
                        self.activity_events.clear();
                    }
                    if previous_settings.desktop_notifications_enabled
                        && !self.settings.desktop_notifications_enabled
                    {
                        self.notification_error = None;
                    }
                    if let Some(store) = &mut self.store {
                        if let Err(error) = store.set_settings(self.settings) {
                            self.store_error = Some(error.to_string());
                        }
                    } else {
                        self.store_error =
                            Some("SQLite store is unavailable; settings were not persisted".into());
                    }
                    if previous_settings.theme != self.settings.theme {
                        apply_theme(ctx, self.settings.theme);
                    }
                }
                if let Some(error) = &self.store_error {
                    ui.colored_label(egui::Color32::LIGHT_RED, format!("SQLite store error: {error}"));
                }
            }

            if self.page == AppPage::Profiles {
                ui.label("Saved launch presets use configured agents, structured arguments and optional UCAL project folders.");
                ui.colored_label(
                    egui::Color32::YELLOW,
                    "Extra arguments are stored locally and must remain non-secret. Environment values are write-only here and stored in the OS keychain, never in SQLite or TOML.",
                );
                let profiles = self.profiles.clone();
                if profiles.is_empty() {
                    ui.label("No profiles saved yet.");
                }
                for profile in profiles {
                    let agent_name = self
                        .agents
                        .agents
                        .iter()
                        .find(|(agent_id, _)| agent_id == &profile.definition.agent_id)
                        .map(|(_, agent)| agent.name.clone())
                        .unwrap_or_else(|| {
                            format!("Missing agent: {}", profile.definition.agent_id)
                        });
                    let selected = self.selected_profile_id == Some(profile.id);
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.heading(&profile.definition.name);
                            ui.label(agent_name);
                            if selected {
                                ui.strong("Selected for launch");
                            }
                        });
                        ui.label(format!(
                            "Project: {}",
                            profile
                                .definition
                                .project_path
                                .as_deref()
                                .unwrap_or("Use project selected at launch")
                        ));
                        ui.label(format!(
                            "Extra args: {}",
                            profile.definition.extra_args.join(" · ")
                        ));
                        ui.label(format!(
                            "Environment variables: {}",
                            profile
                                .definition
                                .environment_variables
                                .iter()
                                .map(|variable| variable.name.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                        if let Some(path) = profile.definition.project_path.as_deref() {
                            if !std::path::Path::new(path).is_dir() {
                                ui.colored_label(
                                    egui::Color32::LIGHT_RED,
                                    "Profile project is missing; update this profile before launch.",
                                );
                            }
                        }
                        ui.horizontal(|ui| {
                            if ui.button("Select for launch").clicked() {
                                if let Err(error) = self.select_profile(profile.id) {
                                    self.profile_error = Some(error.to_string());
                                }
                            }
                            if ui.button("Edit").clicked() {
                                if let Err(error) = self.edit_profile(profile.id) {
                                    self.profile_error = Some(error.to_string());
                                }
                            }
                            if self.pending_delete_profile_id == Some(profile.id) {
                                if ui.button("Confirm delete").clicked() {
                                    if let Err(error) = self.delete_profile(profile.id) {
                                        self.profile_error = Some(error.to_string());
                                    }
                                }
                                if ui.button("Cancel").clicked() {
                                    self.pending_delete_profile_id = None;
                                }
                            } else if ui.button("Delete").clicked() {
                                self.pending_delete_profile_id = Some(profile.id);
                            }
                        });
                    });
                }
                ui.separator();
                ui.heading(if self.editing_profile_id.is_some() {
                    "Edit profile"
                } else {
                    "Create profile"
                });
                ui.horizontal(|ui| {
                    ui.label("Name:");
                    ui.text_edit_singleline(&mut self.profile_name_input);
                });
                ui.horizontal(|ui| {
                    ui.label("Agent:");
                    if self.agents.agents.is_empty() {
                        ui.label("No configured agents are available.");
                    } else {
                        egui::ComboBox::from_id_salt("profile_agent")
                            .selected_text(
                                self.agents
                                    .agents
                                    .iter()
                                    .find(|(id, _)| id == &self.profile_agent_input)
                                    .map(|(_, agent)| agent.name.as_str())
                                    .unwrap_or("Select agent"),
                            )
                            .show_ui(ui, |ui| {
                                for (id, agent) in &self.agents.agents {
                                    ui.selectable_value(
                                        &mut self.profile_agent_input,
                                        id.clone(),
                                        &agent.name,
                                    );
                                }
                            });
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Project:");
                    egui::ComboBox::from_id_salt("profile_project")
                        .selected_text(if self.profile_project_path_input.is_empty() {
                            "Use project selected at launch"
                        } else {
                            &self.profile_project_path_input
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.profile_project_path_input,
                                String::new(),
                                "Use project selected at launch",
                            );
                            for project in &self.projects {
                                ui.selectable_value(
                                    &mut self.profile_project_path_input,
                                    project.path.clone(),
                                    &project.path,
                                );
                            }
                        });
                });
                ui.label("Extra args (one complete argv item per line; no shell parsing):");
                ui.text_edit_multiline(&mut self.profile_extra_args_input);
                ui.small("Non-secret arguments only. UCAL does not store environment values or credentials in profiles.");
                ui.separator();
                ui.heading("Environment variables");
                ui.small("Entered values are stored in the OS keychain. Leave an existing value blank to keep it; new variables require a value. Values are never shown after saving.");
                let mut remove_environment_row = None;
                for (index, variable) in self.profile_environment_inputs.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut variable.name)
                                .hint_text("VARIABLE_NAME"),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut *variable.secret_value)
                                .password(true)
                                .hint_text("Secret value"),
                        );
                        if ui.button("Remove").clicked() {
                            remove_environment_row = Some(index);
                        }
                    });
                }
                if let Some(index) = remove_environment_row {
                    self.profile_environment_inputs.remove(index);
                }
                if ui.button("Add environment variable").clicked() {
                    self.profile_environment_inputs
                        .push(ProfileEnvironmentInput::new(String::new()));
                }
                ui.horizontal(|ui| {
                    if ui.button("Save profile").clicked() {
                        if let Err(error) = self.save_profile_form() {
                            self.profile_error = Some(error.to_string());
                        }
                    }
                    if ui.button("New profile").clicked() {
                        self.editing_profile_id = None;
                        self.profile_name_input.clear();
                        self.profile_agent_input = self
                            .agents
                            .agents
                            .first()
                            .map(|(id, _)| id.clone())
                            .unwrap_or_default();
                        self.profile_extra_args_input.clear();
                        self.profile_project_path_input.clear();
                        self.profile_environment_inputs.clear();
                        self.profile_error = None;
                    }
                });
                if let Some(error) = &self.profile_error {
                    ui.colored_label(egui::Color32::LIGHT_RED, format!("Profile error: {error}"));
                }
                if let Some(error) = &self.store_error {
                    ui.colored_label(egui::Color32::LIGHT_RED, format!("SQLite store error: {error}"));
                }
            }

            if self.page == AppPage::Projects {
                ui.label("Recent and pinned local folders. Forgetting a project removes only its UCAL record; files remain untouched.");
                if ui.button("Browse and add project folder").clicked() {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        match folder.to_str() {
                            Some(path) => {
                                if let Err(error) = self.add_and_select_project(path, false) {
                                    self.launch_error = Some(error.to_string());
                                }
                            }
                            None => {
                                self.launch_error =
                                    Some("selected folder path is not valid UTF-8".into());
                            }
                        }
                    }
                }
                if let Some(selected_id) = self.selected_project_id {
                    if let Some(project) =
                        self.projects.iter().find(|project| project.id == selected_id)
                    {
                        ui.label(format!("Current project: {}", project.path));
                    }
                } else {
                    ui.label("No project selected. Choose a folder before launching an agent.");
                }

                let entries = collect_session_entries(
                    &self.manager,
                    &self.persisted_sessions,
                    &self.live_store_ids,
                    &self.live_profile_ids,
                );
                let projects = self.projects.clone();
                if projects.is_empty() {
                    ui.group(|ui| {
                        ui.label("No project folders saved yet. Browse to add a local folder.");
                    });
                }
                for project in projects {
                    let is_selected = self.selected_project_id == Some(project.id);
                    let session_count = project_session_count(&entries, &project.path);
                    let directory_exists = std::path::Path::new(&project.path).is_dir();
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.heading(&project.path);
                            if is_selected {
                                ui.strong("Selected");
                            }
                            ui.label(if project.pinned { "Pinned" } else { "Recent" });
                        });
                        ui.label(format!(
                            "{} session{}",
                            session_count,
                            if session_count == 1 { "" } else { "s" }
                        ));
                        if !directory_exists {
                            ui.colored_label(
                                egui::Color32::LIGHT_RED,
                                "Folder is missing or unavailable.",
                            );
                        }
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(directory_exists, egui::Button::new("Select"))
                                .clicked()
                            {
                                if let Err(error) = self.select_project(project.id) {
                                    self.launch_error = Some(error.to_string());
                                }
                            }
                            if ui
                                .button(if project.pinned { "Unpin" } else { "Pin" })
                                .clicked()
                            {
                                if let Err(error) =
                                    self.set_project_pinned(project.id, !project.pinned)
                                {
                                    self.store_error = Some(error.to_string());
                                }
                            }
                            if self.confirm_forget_project == Some(project.id) {
                                if ui.button("Confirm forget").clicked() {
                                    if let Err(error) = self.forget_project(project.id) {
                                        self.store_error = Some(error.to_string());
                                    }
                                }
                                if ui.button("Cancel").clicked() {
                                    self.confirm_forget_project = None;
                                }
                            } else if ui.button("Forget record").clicked() {
                                self.confirm_forget_project = Some(project.id);
                            }
                        });
                    });
                }
                if let Some(error) = &self.launch_error {
                    ui.colored_label(egui::Color32::LIGHT_RED, format!("Project action error: {error}"));
                }
                if let Some(error) = &self.store_error {
                    ui.colored_label(egui::Color32::LIGHT_RED, format!("SQLite store error: {error}"));
                }
            }

            if self.page == AppPage::Live {
                let status = self
                    .selected_session
                    .and_then(|session_id| self.manager.status(session_id));
                ui.horizontal(|ui| {
                    let selected_label = status
                        .map(|status| status_text(Some(status)))
                        .unwrap_or_else(|| {
                        self.selected_stored_session_id
                            .and_then(|id| {
                                self.persisted_sessions.iter().find(|session| session.id == id)
                            })
                            .map(|session| {
                                format!(
                                    "{} · {} (not reattached)",
                                    session.metadata.command,
                                    persisted_status_text(session.status)
                                )
                            })
                            .unwrap_or_else(|| status_text(None))
                    });
                    ui.label(format!("Selected: {selected_label}"));
                    if ui
                        .add_enabled(
                            matches!(
                                status,
                                Some(
                                    SessionStatus::Running
                                        | SessionStatus::Idle
                                        | SessionStatus::WaitingForInput
                                )
                            ),
                            egui::Button::new("Stop selected"),
                        )
                        .clicked()
                    {
                        if let Some(session_id) = self.selected_session {
                            match self.stop_live_session(session_id) {
                                Ok(()) => {}
                                Err(error) => self.launch_error = Some(error.to_string()),
                            }
                        }
                    }
                    if ui.button("Launch another").clicked() {
                        self.page = AppPage::Overview;
                    }
                });

                let mut session_projects: Vec<_> = self
                    .projects
                    .iter()
                    .map(|project| project.path.clone())
                    .chain(
                        self.manager
                            .summaries()
                            .into_iter()
                            .map(|summary| summary.metadata.project_dir),
                    )
                    .collect();
                session_projects.sort();
                session_projects.dedup();
                let previous_layout = self.live_layout;
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("live_project_filter")
                        .selected_text(if self.live_project_filter.is_empty() {
                            "All projects".to_string()
                        } else {
                            self.live_project_filter.clone()
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.live_project_filter,
                                String::new(),
                                "All projects",
                            );
                            for path in &session_projects {
                                ui.selectable_value(
                                    &mut self.live_project_filter,
                                    path.clone(),
                                    path,
                                );
                            }
                        });
                    for layout in [
                        LiveLayout::SplitVertical,
                        LiveLayout::SplitHorizontal,
                        LiveLayout::Grid4,
                        LiveLayout::Grid6,
                        LiveLayout::Focus,
                    ] {
                        ui.selectable_value(&mut self.live_layout, layout, layout.label());
                    }
                });
                if self.live_layout != previous_layout {
                    if let Some(store) = &mut self.store {
                        if let Err(error) = store.set_live_layout(self.live_layout.stored()) {
                            self.store_error = Some(error.to_string());
                        }
                    }
                }
                let summaries = self.manager.summaries();
                let focused_terminal_name = self
                    .focused_terminal_session
                    .and_then(|session_id| {
                        summaries
                            .iter()
                            .find(|summary| summary.id == session_id)
                    })
                    .filter(|summary| {
                        matches!(
                            summary.status,
                            SessionStatus::Running
                                | SessionStatus::Idle
                                | SessionStatus::WaitingForInput
                        )
                    })
                    .map(|summary| summary.metadata.command.as_str())
                    .unwrap_or("none");
                let can_copy_focused = self
                    .focused_terminal_session
                    .and_then(|session_id| self.manager.status(session_id))
                    .is_some_and(|status| {
                        matches!(
                            status,
                            SessionStatus::Running
                                | SessionStatus::Idle
                                | SessionStatus::WaitingForInput
                        )
                    });
                ui.horizontal(|ui| {
                    ui.weak(format!(
                        "Keyboard focus: {focused_terminal_name}. Click a terminal to focus it. Ctrl+C sends interrupt; Ctrl/Cmd+V pastes."
                    ));
                    if ui
                        .add_enabled(can_copy_focused, egui::Button::new("Copy focused screen"))
                        .clicked()
                    {
                        copy_focused_screen = true;
                    }
                });

                let mut send_broadcast = false;
                ui.group(|ui| {
                    ui.heading("Broadcast prompt");
                    ui.label("Choose each live session explicitly. Text is sent as terminal input, not as a shell command.");
                    for summary in &summaries {
                        let is_live = matches!(
                            summary.status,
                            SessionStatus::Running
                                | SessionStatus::Idle
                                | SessionStatus::WaitingForInput
                        );
                        let was_selected =
                            self.broadcast_recipients.contains(&summary.id);
                        let mut selected = was_selected;
                        let label = format!(
                            "{} · {}",
                            summary.metadata.command,
                            status_text(Some(summary.status))
                        );
                        if ui
                            .add_enabled(
                                is_live || was_selected,
                                egui::Checkbox::new(&mut selected, label),
                            )
                            .changed()
                        {
                            if selected {
                                self.broadcast_recipients.insert(summary.id);
                            } else {
                                self.broadcast_recipients.remove(&summary.id);
                            }
                        }
                    }

                    let mut selected_ids: Vec<_> =
                        self.broadcast_recipients.iter().copied().collect();
                    selected_ids.sort_unstable();
                    ui.label(format!("Selected recipients: {}", selected_ids.len()));
                    if selected_ids.is_empty() {
                        ui.weak("No recipients selected.");
                    } else {
                        ui.label("Will send to:");
                        for session_id in &selected_ids {
                            if let Some(summary) =
                                summaries.iter().find(|summary| summary.id == *session_id)
                            {
                                ui.label(format!(
                                    "- {} · {}",
                                    summary.metadata.command,
                                    status_text(Some(summary.status))
                                ));
                            } else {
                                ui.label(format!("- Session {session_id} · no longer available"));
                            }
                        }
                    }

                    ui.add(
                        egui::TextEdit::multiline(&mut self.broadcast_prompt)
                            .desired_rows(3)
                            .hint_text("Prompt to send to the selected sessions"),
                    );
                    let can_send =
                        !selected_ids.is_empty() && !self.broadcast_prompt.is_empty();
                    if ui
                        .add_enabled(
                            can_send,
                            egui::Button::new(format!(
                                "Send to {} session{}",
                                selected_ids.len(),
                                if selected_ids.len() == 1 { "" } else { "s" }
                            )),
                        )
                        .clicked()
                    {
                        send_broadcast = true;
                    }

                    if let Some(report) = &self.broadcast_report {
                        ui.separator();
                        ui.label(format!(
                            "Last broadcast: delivered to {} of {} selected sessions.",
                            report.delivered.len(),
                            report.selected.len()
                        ));
                        for session_id in &report.delivered {
                            let name = summaries
                                .iter()
                                .find(|summary| summary.id == *session_id)
                                .map(|summary| summary.metadata.command.as_str())
                                .unwrap_or("Unavailable session");
                            ui.label(format!("Delivered to {name} (session {session_id})."));
                        }
                        for (session_id, error) in &report.failures {
                            let name = summaries
                                .iter()
                                .find(|summary| summary.id == *session_id)
                                .map(|summary| summary.metadata.command.as_str())
                                .unwrap_or("Unavailable session");
                            ui.colored_label(
                                egui::Color32::LIGHT_RED,
                                format!("Not delivered to {name} (session {session_id}): {error}"),
                            );
                        }
                    }
                });
                if send_broadcast {
                    self.send_broadcast_prompt();
                }

                let session_ids: Vec<_> = summaries
                    .iter()
                    .filter(|summary| {
                        self.live_project_filter.is_empty()
                            || summary.metadata.project_dir == self.live_project_filter
                    })
                    .map(|summary| summary.id)
                    .collect();
                if self
                    .selected_session
                    .is_none_or(|selected| !session_ids.contains(&selected))
                    && !(self.selected_session.is_none()
                        && self.selected_stored_session_id.is_some())
                {
                    self.selected_session = session_ids.first().copied();
                    self.selected_stored_session_id = self
                        .selected_session
                        .and_then(|id| self.live_store_ids.get(&id).copied());
                    if let (Some(store), Some(stored_id)) =
                        (&mut self.store, self.selected_stored_session_id)
                    {
                        if let Err(error) = store.select_session(stored_id) {
                            self.store_error = Some(error.to_string());
                        } else if let Ok(sessions) = store.list_sessions() {
                            self.persisted_sessions = sessions;
                        }
                    }
                }
                let visible = visible_session_ids(
                    &session_ids,
                    self.selected_session,
                    self.live_layout,
                );
                if visible.is_empty() {
                    ui.group(|ui| {
                        if let Some(stored) = self
                            .selected_stored_session_id
                            .and_then(|id| {
                                self.persisted_sessions
                                    .iter()
                                    .find(|session| session.id == id)
                            })
                            .cloned()
                        {
                            ui.heading(format!(
                                "Last selected: {} · {}",
                                stored.metadata.command,
                                persisted_status_text(stored.status)
                            ));
                            ui.label("This saved session is metadata only; its prior PTY was not reattached.");
                            if ui.button("Relaunch selected session").clicked() {
                                if let Err(error) = self.launch_metadata(
                                    stored.metadata,
                                    stored.rows,
                                    stored.cols,
                                    stored.profile_id,
                                ) {
                                    self.launch_error = Some(error.to_string());
                                }
                            }
                        } else {
                            ui.heading("No sessions in this workspace");
                            ui.label("Launch an agent from Overview to create a real PTY session.");
                            if ui.button("Go to Overview").clicked() {
                                self.page = AppPage::Overview;
                            }
                        }
                    });
                } else {
                    let mut selected_from_tile = None;
                    let mut resized_sessions = Vec::new();
                    let mut render_errors = Vec::new();
                    if self.live_layout == LiveLayout::SplitHorizontal {
                        for session_id in &visible {
                            match render_live_tile(
                                ui,
                                *session_id,
                                self.selected_session,
                                self.focused_terminal_session,
                                &mut self.manager,
                                &mut self.terminal_sizes,
                            ) {
                                Ok(rendered) => {
                                    if rendered.selected {
                                        selected_from_tile = Some(*session_id);
                                    }
                                    if let Some(rect) = rendered.terminal_rect {
                                        terminal_rects.insert(*session_id, rect);
                                    }
                                    if let Some(size) = rendered.resized {
                                        resized_sessions.push((*session_id, size));
                                    }
                                }
                                Err(error) => render_errors.push(error.to_string()),
                            }
                        }
                    } else {
                        let columns_count = self.live_layout.columns();
                        let manager = &mut self.manager;
                        let terminal_sizes = &mut self.terminal_sizes;
                        let selected_session = self.selected_session;
                        let focused_terminal_session = self.focused_terminal_session;
                        ui.columns(columns_count, |columns| {
                            for (index, session_id) in visible.iter().enumerate() {
                                match render_live_tile(
                                    &mut columns[index % columns_count],
                                    *session_id,
                                    selected_session,
                                    focused_terminal_session,
                                    manager,
                                    terminal_sizes,
                                ) {
                                    Ok(rendered) => {
                                        if rendered.selected {
                                            selected_from_tile = Some(*session_id);
                                        }
                                        if let Some(rect) = rendered.terminal_rect {
                                            terminal_rects.insert(*session_id, rect);
                                        }
                                        if let Some(size) = rendered.resized {
                                            resized_sessions.push((*session_id, size));
                                        }
                                    }
                                    Err(error) => render_errors.push(error.to_string()),
                                }
                            }
                        });
                    }
                    for error in render_errors {
                        ui.colored_label(egui::Color32::LIGHT_RED, error);
                    }
                    if let Some(store) = &mut self.store {
                        for (session_id, (rows, cols)) in resized_sessions {
                            if let Some(stored_id) = self.live_store_ids.get(&session_id).copied() {
                                if let Err(error) = store.update_layout(stored_id, rows, cols) {
                                    self.store_error = Some(error.to_string());
                                }
                            }
                        }
                    }
                    if let Some(session_id) = selected_from_tile {
                        self.selected_session = Some(session_id);
                        self.selected_stored_session_id =
                            self.live_store_ids.get(&session_id).copied();
                        if let (Some(store), Some(stored_id)) =
                            (&mut self.store, self.selected_stored_session_id)
                        {
                            if let Err(error) = store.select_session(stored_id) {
                                self.store_error = Some(error.to_string());
                            } else if let Ok(sessions) = store.list_sessions() {
                                self.persisted_sessions = sessions;
                            }
                        }
                    }
                    if visible.len() < session_ids.len() {
                        ui.weak(format!(
                            "Showing {} of {} sessions in this layout. Select Focus or a larger grid to change the visible set.",
                            visible.len(),
                            session_ids.len()
                        ));
                    }
                }

                ui.horizontal(|ui| {
                    ui.label("Input:");
                    let input_response = ui.text_edit_singleline(&mut self.input);
                    let submitted = input_response.has_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    if (ui.button("Send").clicked() || submitted)
                        && matches!(
                            status,
                            Some(
                                SessionStatus::Running
                                    | SessionStatus::Idle
                                    | SessionStatus::WaitingForInput
                            )
                        )
                    {
                        if let Some(session_id) = self.selected_session {
                            let mut bytes = self.input.as_bytes().to_vec();
                            bytes.push(b'\r');
                            if let Err(error) = self.manager.write(session_id, &bytes) {
                                self.launch_error = Some(error.to_string());
                            }
                        }
                        self.input.clear();
                    }
                });
            }
        });

        if copy_focused_screen {
            if let Some(session_id) = self.focused_terminal_session {
                if let Some(snapshot) = self.manager.terminal_snapshot(session_id) {
                    ctx.copy_text(terminal_screen_text(&snapshot));
                }
            }
        }
        let (events, modifiers, pointer_position, app_focused) = ctx.input(|input| {
            (
                input.raw.events.clone(),
                input.modifiers,
                input.pointer.hover_pos(),
                input.focused,
            )
        });
        let clicked_terminal = events.iter().find_map(|event| match event {
            egui::Event::PointerButton {
                pos, pressed: true, ..
            } => terminal_surface_at(*pos, &terminal_rects),
            _ => None,
        });
        if let Some(session_id) = clicked_terminal {
            if self.focused_terminal_session != Some(session_id) {
                self.terminal_mouse_buttons_down = 0;
                self.terminal_mouse_wheel_remainder = 0.0;
            }
            if let Err(error) = self.focus_live_session(session_id) {
                self.launch_error = Some(error.to_string());
                self.focused_terminal_session = None;
            } else {
                self.focused_terminal_session = Some(session_id);
            }
        } else if events
            .iter()
            .any(|event| matches!(event, egui::Event::PointerButton { pressed: true, .. }))
        {
            self.focused_terminal_session = None;
            self.terminal_mouse_buttons_down = 0;
            self.terminal_mouse_wheel_remainder = 0.0;
        }
        if self.page != AppPage::Live
            || !app_focused
            || self
                .focused_terminal_session
                .is_some_and(|session_id| !terminal_rects.contains_key(&session_id))
        {
            self.focused_terminal_session = None;
            self.terminal_mouse_buttons_down = 0;
            self.terminal_mouse_wheel_remainder = 0.0;
        }
        self.handle_terminal_mouse_input(&events, modifiers, pointer_position, &terminal_rects);
        self.handle_terminal_input(ctx);

        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions::default();
    eframe::run_native(
        "UCAL",
        options,
        Box::new(|_cc| Ok(Box::new(UcalApp::default()))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ucal_core::TerminalCell;

    fn key_event(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn mouse_input<'a>(
        events: &'a [egui::Event],
        surface: egui::Rect,
        mode: TerminalMouseMode,
        encoding: TerminalMouseEncoding,
        pointer_position: Option<egui::Pos2>,
        buttons_down: u8,
        wheel_remainder: f32,
    ) -> TerminalMouseInput<'a> {
        TerminalMouseInput {
            events,
            surface,
            rows: 2,
            cols: 10,
            mode,
            encoding,
            current_modifiers: egui::Modifiers::NONE,
            pointer_position,
            buttons_down,
            wheel_remainder,
        }
    }

    #[test]
    fn startup_restore_preference_gates_saved_project_and_session_paths() {
        assert_eq!(
            startup_project_path(
                true,
                Some("C:\\work\\selected".into()),
                Some("C:\\work\\session".into())
            ),
            Some("C:\\work\\selected".into())
        );
        assert_eq!(
            startup_project_path(true, None, Some("C:\\work\\session".into())),
            Some("C:\\work\\session".into())
        );
        assert_eq!(
            startup_project_path(
                false,
                Some("C:\\work\\selected".into()),
                Some("C:\\work\\session".into())
            ),
            None
        );
    }

    #[test]
    fn profile_argument_editor_keeps_lines_as_structured_arguments() {
        let text = "two words\n--literal=; not a shell command";
        let args = profile_args_from_text(text);
        assert_eq!(args, vec!["two words", "--literal=; not a shell command"]);
        assert_eq!(profile_args_to_text(&args), text);
    }

    #[test]
    fn in_app_notice_preference_gates_and_bounds_notice_history() {
        let mut notices = VecDeque::new();
        record_activity_notice(&mut notices, false, "hidden".into());
        assert!(notices.is_empty());

        for index in 0..10 {
            record_activity_notice(&mut notices, true, format!("event {index}"));
        }
        assert_eq!(notices.len(), 8);
        assert_eq!(notices.front().map(String::as_str), Some("event 9"));
        assert_eq!(notices.back().map(String::as_str), Some("event 2"));
    }

    #[test]
    fn desktop_notification_preference_gates_and_deduplicates_transitions() {
        let mut transitions = NotificationTransitionDeduplicator::default();
        assert_eq!(
            transitions.observe(false, 7, SessionStatus::WaitingForInput),
            None
        );
        assert_eq!(
            transitions.observe(true, 7, SessionStatus::WaitingForInput),
            None
        );
        assert_eq!(transitions.observe(true, 7, SessionStatus::Running), None);
        assert_eq!(
            transitions.observe(true, 7, SessionStatus::WaitingForInput),
            Some(DesktopNotificationKind::Waiting)
        );
        assert_eq!(
            transitions.observe(true, 7, SessionStatus::WaitingForInput),
            None
        );
        assert_eq!(
            transitions.observe(true, 7, SessionStatus::Exited(0)),
            Some(DesktopNotificationKind::Exited)
        );
        assert_eq!(transitions.observe(true, 7, SessionStatus::Exited(0)), None);
    }

    #[test]
    fn desktop_notification_payload_contains_only_agent_and_project_labels() {
        let registry = AgentRegistry {
            agents: vec![(
                "claude".into(),
                ucal_core::AgentDefinition {
                    name: "Claude Code".into(),
                    executable: "claude".into(),
                    args: vec!["--print".into()],
                    version_check: None,
                    waiting_for_input: vec!["prompt".into()],
                },
            )],
        };
        let project_path = std::env::temp_dir().join("ucal-project");
        let metadata = SessionMetadata {
            project_dir: project_path.display().to_string(),
            command: "claude".into(),
            args: vec!["--token".into(), "private-value".into()],
            worktree: None,
        };

        let payload = session_notification_payload(
            DesktopNotificationKind::Waiting,
            7,
            Some(&metadata),
            &registry,
        );
        assert_eq!(payload.title, "Agent waiting for input");
        assert_eq!(payload.body, "Claude Code · ucal-project");
        assert!(!payload.body.contains("private-value"));
        assert!(!payload.body.contains("--token"));
        assert!(!payload.body.contains("prompt"));
        assert!(!payload.body.contains("claude"));

        let fallback =
            desktop_notification_payload(DesktopNotificationKind::Exited, "<session>\n&", "repo");
        assert_eq!(fallback.title, "Agent exited");
        assert_eq!(fallback.body, "&lt;session&gt; &amp; · repo");
    }

    #[test]
    fn live_layouts_prioritize_selection_and_never_create_placeholder_sessions() {
        let sessions = [10, 20, 30, 40, 50, 60, 70];
        assert_eq!(
            visible_session_ids(&sessions, Some(40), LiveLayout::Grid4),
            vec![40, 10, 20, 30]
        );
        assert_eq!(
            visible_session_ids(&sessions, Some(40), LiveLayout::Focus),
            vec![40]
        );
        assert_eq!(
            visible_session_ids(&sessions, Some(999), LiveLayout::SplitVertical),
            vec![10, 20]
        );
    }

    #[test]
    fn terminal_key_translation_covers_navigation_modifiers_and_control_bytes() {
        let events = [
            key_event(egui::Key::ArrowUp, egui::Modifiers::NONE),
            key_event(egui::Key::ArrowRight, egui::Modifiers::CTRL),
            key_event(egui::Key::Tab, egui::Modifiers::SHIFT),
            key_event(egui::Key::F1, egui::Modifiers::NONE),
            key_event(egui::Key::F5, egui::Modifiers::NONE),
            key_event(egui::Key::C, egui::Modifiers::CTRL),
        ];
        let actions = translate_terminal_events(&events, false, false, egui::Modifiers::NONE);
        assert_eq!(actions.bytes, b"\x1b[A\x1b[1;5C\x1b[Z\x1bOP\x1b[15~\x03");

        let application_cursor = translate_terminal_events(
            &[key_event(egui::Key::ArrowDown, egui::Modifiers::NONE)],
            true,
            false,
            egui::Modifiers::NONE,
        );
        assert_eq!(application_cursor.bytes, b"\x1bOB");

        let utf8 = translate_terminal_events(
            &[egui::Event::Text("λ".into())],
            false,
            false,
            egui::Modifiers::NONE,
        );
        assert_eq!(utf8.bytes, "λ".as_bytes());
    }

    #[test]
    fn terminal_paste_wraps_only_when_bracketed_paste_mode_is_active() {
        let events = [
            key_event(egui::Key::V, egui::Modifiers::CTRL),
            egui::Event::Paste("first\nλ".into()),
        ];
        let plain = translate_terminal_events(&events, false, false, egui::Modifiers::CTRL);
        let bracketed = translate_terminal_events(&events, false, true, egui::Modifiers::CTRL);

        assert_eq!(plain.bytes, "first\nλ".as_bytes());
        assert_eq!(bracketed.bytes, b"\x1b[200~first\n\xce\xbb\x1b[201~");
    }

    #[test]
    fn terminal_input_routes_only_to_focused_active_session() {
        let statuses = [
            (41, SessionStatus::Running),
            (42, SessionStatus::Idle),
            (43, SessionStatus::Exited(0)),
        ]
        .into_iter()
        .collect();
        let selected_session = Some(42_u64);

        let target = terminal_input_target(AppPage::Live, Some(41), &statuses);
        assert_eq!(target, Some(41));
        assert_ne!(target, selected_session);
        assert_eq!(
            terminal_input_target(AppPage::Live, Some(43), &statuses),
            None
        );
        assert_eq!(terminal_input_target(AppPage::Live, None, &statuses), None);
        assert_eq!(
            terminal_input_target(AppPage::Overview, Some(41), &statuses),
            None
        );
    }

    #[test]
    fn terminal_mouse_target_requires_focused_active_visible_session() {
        let statuses = [
            (41, SessionStatus::Running),
            (42, SessionStatus::Idle),
            (43, SessionStatus::Exited(0)),
        ]
        .into_iter()
        .collect();
        let first = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(80.0, 40.0));
        let second = egui::Rect::from_min_size(egui::pos2(100.0, 20.0), egui::vec2(80.0, 40.0));
        let rects = [(41, first), (42, second)].into_iter().collect();

        assert_eq!(
            terminal_mouse_target(AppPage::Live, Some(41), &statuses, &rects),
            Some(41)
        );
        assert_eq!(
            terminal_mouse_target(AppPage::Live, Some(43), &statuses, &rects),
            None
        );
        assert_eq!(
            terminal_mouse_target(AppPage::Live, Some(99), &statuses, &rects),
            None
        );
        assert_eq!(
            terminal_mouse_target(AppPage::Overview, Some(41), &statuses, &rects),
            None
        );
        assert_eq!(
            terminal_surface_at(egui::pos2(110.0, 25.0), &rects),
            Some(42)
        );

        let background_pointer = [egui::Event::PointerButton {
            pos: egui::pos2(110.0, 25.0),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }];
        let actions = translate_terminal_mouse_events(mouse_input(
            &background_pointer,
            first,
            TerminalMouseMode::PressRelease,
            TerminalMouseEncoding::Sgr,
            None,
            0,
            0.0,
        ));
        assert!(actions.reports.is_empty());
    }

    #[test]
    fn terminal_mouse_encoding_supports_default_utf8_and_sgr() {
        assert_eq!(
            encode_mouse_report(
                TerminalMouseEncoding::Default,
                0,
                egui::Modifiers::NONE,
                1,
                1,
                false,
                false
            ),
            Some(vec![0x1b, b'[', b'M', 32, 33, 33])
        );
        assert_eq!(
            encode_mouse_report(
                TerminalMouseEncoding::Utf8,
                0,
                egui::Modifiers::NONE,
                200,
                2,
                false,
                false
            ),
            Some("\x1b[M \u{00e8}\"".as_bytes().to_vec())
        );
        assert_eq!(
            encode_mouse_report(
                TerminalMouseEncoding::Sgr,
                0,
                egui::Modifiers::CTRL,
                200,
                2,
                false,
                true
            ),
            Some(b"\x1b[<16;200;2m".to_vec())
        );
        assert_eq!(
            encode_mouse_report(
                TerminalMouseEncoding::Default,
                0,
                egui::Modifiers::NONE,
                224,
                1,
                false,
                false
            ),
            None
        );
    }

    #[test]
    fn terminal_mouse_coordinates_map_to_one_based_cells_and_clamp_releases() {
        let surface = egui::Rect::from_min_size(egui::pos2(5.0, 10.0), egui::vec2(32.0, 32.0));
        assert_eq!(
            mouse_cell_coordinates(egui::pos2(12.0, 18.0), surface, 2, 4, false),
            Some((1, 1))
        );
        assert_eq!(
            mouse_cell_coordinates(egui::pos2(34.0, 40.0), surface, 2, 4, false),
            Some((4, 2))
        );
        assert_eq!(
            mouse_cell_coordinates(egui::pos2(38.0, 43.0), surface, 2, 4, false),
            None
        );
        assert_eq!(
            mouse_cell_coordinates(egui::pos2(38.0, 43.0), surface, 2, 4, true),
            Some((4, 2))
        );
    }

    #[test]
    fn terminal_mouse_modes_gate_press_release_and_motion_reports() {
        let surface = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(80.0, 32.0));
        let press = egui::Event::PointerButton {
            pos: egui::pos2(14.0, 28.0),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        };
        let release = egui::Event::PointerButton {
            pos: egui::pos2(14.0, 28.0),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        };
        let pressed_only = translate_terminal_mouse_events(mouse_input(
            &[press.clone(), release.clone()],
            surface,
            TerminalMouseMode::Press,
            TerminalMouseEncoding::Sgr,
            None,
            0,
            0.0,
        ));
        assert_eq!(pressed_only.reports, vec![b"\x1b[<0;1;1M".to_vec()]);
        assert_eq!(pressed_only.buttons_down, 0);

        let press_release = translate_terminal_mouse_events(mouse_input(
            &[press.clone(), release],
            surface,
            TerminalMouseMode::PressRelease,
            TerminalMouseEncoding::Sgr,
            None,
            0,
            0.0,
        ));
        assert_eq!(
            press_release.reports,
            vec![b"\x1b[<0;1;1M".to_vec(), b"\x1b[<0;1;1m".to_vec()]
        );

        let motion = translate_terminal_mouse_events(mouse_input(
            &[press, egui::Event::PointerMoved(egui::pos2(22.0, 28.0))],
            surface,
            TerminalMouseMode::ButtonMotion,
            TerminalMouseEncoding::Sgr,
            None,
            0,
            0.0,
        ));
        assert_eq!(
            motion.reports,
            vec![b"\x1b[<0;1;1M".to_vec(), b"\x1b[<32;2;1M".to_vec()]
        );

        let any_motion = translate_terminal_mouse_events(mouse_input(
            &[egui::Event::PointerMoved(egui::pos2(14.0, 28.0))],
            surface,
            TerminalMouseMode::AnyMotion,
            TerminalMouseEncoding::Sgr,
            None,
            0,
            0.0,
        ));
        assert_eq!(any_motion.reports, vec![b"\x1b[<35;1;1M".to_vec()]);

        let disabled = translate_terminal_mouse_events(mouse_input(
            &[egui::Event::PointerMoved(egui::pos2(14.0, 28.0))],
            surface,
            TerminalMouseMode::None,
            TerminalMouseEncoding::Sgr,
            None,
            1,
            0.5,
        ));
        assert!(disabled.reports.is_empty());
        assert_eq!(disabled.buttons_down, 0);
        assert_eq!(disabled.wheel_remainder, 0.0);
    }

    #[test]
    fn terminal_mouse_wheel_encodes_direction_modifiers_and_fractional_steps() {
        let surface = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(80.0, 32.0));
        let wheel = |delta| egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, delta),
            modifiers: egui::Modifiers::CTRL,
        };
        let upward = translate_terminal_mouse_events(mouse_input(
            &[wheel(20.0), wheel(20.0)],
            surface,
            TerminalMouseMode::PressRelease,
            TerminalMouseEncoding::Sgr,
            Some(egui::pos2(14.0, 28.0)),
            0,
            0.0,
        ));
        assert_eq!(upward.reports, vec![b"\x1b[<80;1;1M".to_vec()]);
        assert_eq!(upward.wheel_remainder, 0.0);

        let downward = translate_terminal_mouse_events(mouse_input(
            &[wheel(-40.0)],
            surface,
            TerminalMouseMode::PressRelease,
            TerminalMouseEncoding::Sgr,
            Some(egui::pos2(14.0, 28.0)),
            0,
            0.0,
        ));
        assert_eq!(downward.reports, vec![b"\x1b[<81;1;1M".to_vec()]);
    }

    #[test]
    fn terminal_copy_shortcut_requests_visible_screen_copy() {
        let events = [key_event(
            egui::Key::C,
            egui::Modifiers {
                ctrl: true,
                shift: true,
                command: false,
                ..egui::Modifiers::NONE
            },
        )];
        let actions = translate_terminal_events(
            &events,
            false,
            false,
            egui::Modifiers {
                ctrl: true,
                shift: true,
                command: false,
                ..egui::Modifiers::NONE
            },
        );

        assert!(actions.copy_screen);
        assert!(actions.bytes.is_empty());

        let ctrl_c =
            translate_terminal_events(&[egui::Event::Copy], false, false, egui::Modifiers::CTRL);
        assert_eq!(ctrl_c.bytes, [0x03]);
        assert!(!ctrl_c.copy_screen);

        let ctrl_shift_c = translate_terminal_events(
            &[egui::Event::Copy],
            false,
            false,
            egui::Modifiers {
                ctrl: true,
                shift: true,
                command: false,
                ..egui::Modifiers::NONE
            },
        );
        assert!(ctrl_shift_c.copy_screen);
        assert!(ctrl_shift_c.bytes.is_empty());
    }

    #[test]
    fn terminal_screen_copy_preserves_rows_and_trims_blank_tail_cells() {
        let cell = |text: &str| TerminalCell {
            text: text.into(),
            foreground: None,
            background: None,
            bold: false,
            italic: false,
            underline: false,
        };
        let snapshot = TerminalSnapshot {
            rows: 2,
            cols: 4,
            cursor_row: 0,
            cursor_col: 0,
            application_cursor: false,
            bracketed_paste: false,
            mouse_mode: TerminalMouseMode::None,
            mouse_encoding: TerminalMouseEncoding::Default,
            cells: vec![
                vec![cell("h"), cell("i"), cell(" "), cell(" ")],
                vec![cell("λ"), cell(""), cell(" "), cell(" ")],
            ],
        };

        assert_eq!(terminal_screen_text(&snapshot), "hi\nλ");
    }

    #[test]
    fn broadcast_writes_only_explicitly_selected_live_sessions() {
        let statuses = [
            (1, SessionStatus::Running),
            (2, SessionStatus::Idle),
            (3, SessionStatus::Running),
        ]
        .into_iter()
        .collect();
        let mut writes = Vec::new();
        let bytes = b"literal ; $HOME\r";

        let report =
            deliver_broadcast_to_selected(&[2, 1, 2], &statuses, bytes, |session_id, input| {
                writes.push((session_id, input.to_vec()));
                Ok(())
            });

        assert_eq!(report.selected, vec![1, 2]);
        assert_eq!(report.delivered, vec![1, 2]);
        assert!(report.failures.is_empty());
        assert_eq!(writes, vec![(1, bytes.to_vec()), (2, bytes.to_vec())]);
    }

    #[test]
    fn broadcast_reports_write_failures_and_sessions_that_are_no_longer_running() {
        let statuses = [
            (1, SessionStatus::Running),
            (2, SessionStatus::Exited(0)),
            (3, SessionStatus::Idle),
        ]
        .into_iter()
        .collect();

        let report =
            deliver_broadcast_to_selected(&[1, 2, 3, 4], &statuses, b"prompt\r", |id, _| {
                if id == 1 {
                    Err("broken pipe".into())
                } else {
                    Ok(())
                }
            });

        assert_eq!(report.delivered, vec![3]);
        assert_eq!(
            report.failures,
            vec![
                (1, "broken pipe".into()),
                (2, "session is not running (exited with code 0)".into()),
                (4, "session is no longer available".into()),
            ]
        );
    }

    #[test]
    fn session_filters_use_only_real_command_argument_project_and_status_fields() {
        let entries = vec![
            SessionListEntry {
                source: SessionEntrySource::Live(1),
                metadata: SessionMetadata {
                    project_dir: "C:\\work\\alpha".into(),
                    command: "claude".into(),
                    args: vec!["--model".into(), "two words".into()],
                    worktree: None,
                },
                profile_id: None,
                status: SessionEntryStatus::Waiting,
                terminal_size: (24, 80),
            },
            SessionListEntry {
                source: SessionEntrySource::Stored(2),
                metadata: SessionMetadata {
                    project_dir: "C:\\work\\beta".into(),
                    command: "codex".into(),
                    args: vec!["--full-auto".into()],
                    worktree: None,
                },
                profile_id: None,
                status: SessionEntryStatus::Interrupted,
                terminal_size: (30, 100),
            },
        ];

        assert_eq!(
            filter_session_entries(&entries, "TWO WORDS", SessionStatusFilter::All, "").len(),
            1
        );
        assert_eq!(
            filter_session_entries(&entries, "alpha", SessionStatusFilter::Waiting, "").len(),
            1
        );
        assert!(filter_session_entries(
            &entries,
            "fictional agent alias",
            SessionStatusFilter::All,
            ""
        )
        .is_empty());
        assert_eq!(
            filter_session_entries(
                &entries,
                "",
                SessionStatusFilter::Interrupted,
                "C:\\work\\beta"
            )
            .len(),
            1
        );
        assert_eq!(
            filter_session_entries(&entries, "", SessionStatusFilter::Active, "").len(),
            1
        );
        assert_eq!(project_session_count(&entries, "C:\\work\\alpha"), 1);
        assert_eq!(project_session_count(&entries, "C:\\work\\missing"), 0);
    }

    #[test]
    fn stored_running_sessions_are_not_presented_as_live_or_reattached() {
        let metadata = SessionMetadata {
            project_dir: "C:\\work\\alpha".into(),
            command: "claude".into(),
            args: Vec::new(),
            worktree: None,
        };
        let persisted = vec![
            StoredSession {
                id: 20,
                metadata: metadata.clone(),
                profile_id: Some(12),
                status: PersistedSessionStatus::Running,
                rows: 24,
                cols: 80,
                selected: false,
            },
            StoredSession {
                id: 21,
                metadata,
                profile_id: None,
                status: PersistedSessionStatus::Exited,
                rows: 24,
                cols: 80,
                selected: false,
            },
        ];
        let mut live_store_ids = HashMap::new();
        live_store_ids.insert(7, 20);
        let mut live_profile_ids = HashMap::new();
        live_profile_ids.insert(7, 12);
        let entries = collect_session_entries(
            &SessionManager::default(),
            &persisted,
            &live_store_ids,
            &live_profile_ids,
        );
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].source, SessionEntrySource::Stored(21));
        assert_eq!(entries[0].status, SessionEntryStatus::Exited(None));

        let unassociated = collect_session_entries(
            &SessionManager::default(),
            &persisted[..1],
            &HashMap::new(),
            &HashMap::new(),
        );
        assert_eq!(unassociated[0].status, SessionEntryStatus::Interrupted);
        assert_eq!(unassociated[0].profile_id, Some(12));
    }
}
