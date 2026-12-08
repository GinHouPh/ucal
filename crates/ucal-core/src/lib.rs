use anyhow::{anyhow, Context, Result};
use portable_pty::{native_pty_system, Child, CommandBuilder, ExitStatus, MasterPty, PtySize};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    mpsc::{channel, Receiver, TryRecvError},
    Arc, Mutex,
};
use std::thread;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

mod git_worktree;
pub use git_worktree::{
    create_session_worktree, remove_managed_worktree, session_worktree_path,
    validate_session_worktree, worktree_add_args, SessionWorktree,
};

pub const SESSION_IDLE_THRESHOLD: Duration = Duration::from_secs(5);

/// Parses a human duration for config keys (`idle_after = "5s"`): accepts
/// `250ms`, `5s`, `2m`. Bare numbers are seconds. Returns None when the text
/// is not a duration, so the registry can name the offending key.
/// Checklist SEC-9: files UCAL writes hold transcripts, the session store
/// and agent commands - on Unix they are created 0600 so only the current
/// user reads them. Windows relies on the profile directory's ACL (the
/// default `%LOCALAPPDATA%` user-only ACL); documented in the README.
pub fn restrict_to_owner(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(path)?.permissions();
        permissions.set_mode(0o600);
        std::fs::set_permissions(path, permissions)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

/// Write `contents` and restrict the file to its owner on Unix.
pub fn write_private(path: &std::path::Path, contents: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?
            .write_all(contents)
    }
    #[cfg(not(unix))]
    std::fs::write(path, contents)
}

pub fn parse_duration(text: &str) -> Option<Duration> {
    let text = text.trim();
    let (number, unit) = text.split_at(
        text.find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(text.len()),
    );
    let value: f64 = if number.is_empty() {
        return None;
    } else {
        number.parse().ok()?
    };
    let multiplier = match unit.trim() {
        "" | "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
        "ms" | "millis" => 0.001,
        "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
        _ => return None,
    };
    if value < 0.0 {
        return None;
    }
    Some(Duration::from_secs_f64(value * multiplier))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionMetadata {
    pub project_dir: String,
    pub command: String,
    pub args: Vec<String>,
    #[serde(default)]
    pub worktree: Option<SessionWorktree>,
}

impl SessionMetadata {
    pub fn working_directory(&self) -> PathBuf {
        match &self.worktree {
            Some(worktree) => {
                let path = PathBuf::from(&worktree.path);
                worktree
                    .project_subdirectory
                    .as_deref()
                    .map_or(path.clone(), |subdirectory| path.join(subdirectory))
            }
            None => PathBuf::from(&self.project_dir),
        }
    }

    pub fn worktree_root() -> Result<PathBuf> {
        let persistence_path = Self::persistence_path()?;
        let app_data_dir = persistence_path
            .parent()
            .context("UCAL app data directory has no parent")?;
        Ok(app_data_dir.join("worktrees"))
    }
}

pub fn prepare_session_worktree(
    metadata: &mut SessionMetadata,
    enabled: bool,
    worktree_root: &Path,
    session_key: &str,
) -> Result<()> {
    if let Some(worktree) = &metadata.worktree {
        if worktree.removed {
            anyhow::bail!(
                "saved worktree was explicitly removed; refusing to fall back to the shared project"
            );
        }
        validate_session_worktree(worktree)?;
    } else if enabled {
        metadata.worktree = Some(create_session_worktree(
            &metadata.project_dir,
            worktree_root,
            session_key,
        )?);
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileDefinition {
    pub name: String,
    /// Free-text note shown in the profile list (optional, stored as given).
    pub description: String,
    /// Launch in a fresh git worktree instead of the shared checkout.
    pub worktree: bool,
    /// Advisory: the profile is meant for read-only work.
    pub readonly: bool,
    pub agent_id: String,
    pub extra_args: Vec<String>,
    pub project_path: Option<String>,
    pub environment_variables: Vec<ProfileEnvironmentVariable>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileEnvironmentVariable {
    pub name: String,
    pub secret_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredProfile {
    pub id: i64,
    pub definition: ProfileDefinition,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AgentDefinition {
    pub name: String,
    pub executable: String,
    /// Users can switch an agent off without deleting its configuration.
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub version_check: Option<Vec<String>>,
    #[serde(default)]
    pub waiting_for_input: Vec<String>,
    /// Extra argv appended when a read-only profile launches this agent, so
    /// the flag can drive real behaviour (e.g. a `--read-only`-style flag the
    /// CLI understands). Agents without one keep the flag advisory.
    #[serde(default)]
    pub readonly_args: Vec<String>,
    /// How long without output maps Running to Idle, e.g. `"5s"` (checklist
    /// F4-3). Defaults to the global threshold when absent.
    #[serde(default)]
    pub idle_after: Option<String>,
    /// Environment variables set for every session of this agent (checklist
    /// F1-2). A profile's variables override these.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Where the agent's sessions run instead of the project directory
    /// (checklist F1-2). Must exist when a session launches.
    #[serde(default)]
    pub working_directory: Option<String>,
}

fn enabled_by_default() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct AgentConfigFile {
    #[serde(default)]
    agents: HashMap<String, AgentDefinition>,
}

/// One profile in a shareable team config. Values never travel: variables
/// carry names only, and the values stay in each machine's keychain.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TeamProfile {
    pub agent: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub worktree: bool,
    #[serde(default)]
    pub readonly: bool,
    #[serde(default)]
    pub extra_args: Vec<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub variables: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, Default)]
struct TeamConfigFile {
    /// Checklist F14-2: the exporter stamps the version; the importer only
    /// reads the one version it knows how to apply.
    #[serde(default)]
    schema_version: Option<u64>,
    #[serde(default)]
    agents: HashMap<String, AgentDefinition>,
    #[serde(default)]
    profiles: HashMap<String, TeamProfile>,
}

/// The only team-config schema this build understands.
pub const TEAM_CONFIG_SCHEMA_VERSION: u64 = 1;

/// Renders the shareable team config: every registry agent and every stored
/// profile, with environment variable *names* but never their values.
pub fn render_team_config(
    agents: &[(String, AgentDefinition)],
    profiles: &[StoredProfile],
) -> Result<String> {
    let file = TeamConfigFile {
        schema_version: Some(TEAM_CONFIG_SCHEMA_VERSION),
        agents: agents.iter().cloned().collect(),
        profiles: profiles
            .iter()
            .map(|stored| {
                (
                    stored.definition.name.trim().to_string(),
                    TeamProfile {
                        agent: stored.definition.agent_id.clone(),
                        description: stored.definition.description.clone(),
                        worktree: stored.definition.worktree,
                        readonly: stored.definition.readonly,
                        extra_args: stored.definition.extra_args.clone(),
                        project: stored.definition.project_path.clone(),
                        variables: stored
                            .definition
                            .environment_variables
                            .iter()
                            .map(|variable| variable.name.clone())
                            .collect(),
                    },
                )
            })
            .collect(),
    };
    let text = toml::to_string_pretty(&file).context("failed to render the team config")?;
    // Round-trip first: never share something this code cannot read back.
    parse_team_config(&text)?;
    Ok(text)
}

/// One agent-day of token usage, as the agent itself exposed it. Costs appear
/// only when the agent's own records carry them; UCAL never prices tokens it
/// did not see a price for.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageEntry {
    /// Which adapter the numbers came from, e.g. `claude`.
    pub agent: String,
    /// UTC day the usage happened, as `YYYY-MM-DD`.
    pub day: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub cost: Option<f64>,
}

/// Reads the usage that Claude Code exposes in its own session logs under
/// `<projects_dir>/**\/*.jsonl`. One API call spans several JSONL lines (one
/// per content block) sharing `requestId` and `message.id` with a growing
/// `output_tokens`, so lines are deduplicated by that pair keeping the largest
/// final count; per-line counting over-counts by more than 2x.
/// One deduplicated API call: (input, output, cache read, cache write,
/// exposed cost, UTC day).
type Call = (u64, u64, u64, u64, Option<f64>, String);

pub fn collect_claude_usage(projects_dir: &std::path::Path) -> Vec<UsageEntry> {
    let mut calls: std::collections::HashMap<(String, String), Call> =
        std::collections::HashMap::new();
    let Ok(entries) = std::fs::read_dir(projects_dir) else {
        return Vec::new();
    };
    for project in entries.flatten() {
        let Ok(project) = std::fs::read_dir(project.path()) else {
            continue;
        };
        for file in project.flatten() {
            let path = file.path();
            if path
                .extension()
                .is_some_and(|extension| extension != "jsonl")
            {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            for line in text.lines() {
                let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
                    continue;
                };
                if value.get("type").and_then(|kind| kind.as_str()) != Some("assistant") {
                    continue;
                }
                let message = value.get("message").cloned().unwrap_or_default();
                let model = message.get("model").and_then(|model| model.as_str());
                if model == Some("<synthetic>") {
                    continue;
                }
                let Some(usage) = message.get("usage") else {
                    continue;
                };
                let tokens = |field: &str| {
                    usage
                        .get(field)
                        .and_then(|value| value.as_u64())
                        .unwrap_or(0)
                };
                let key = (
                    value
                        .get("requestId")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    message
                        .get("id")
                        .and_then(|value| value.as_str())
                        .unwrap_or_else(|| {
                            value
                                .get("uuid")
                                .and_then(|value| value.as_str())
                                .unwrap_or_default()
                        })
                        .to_string(),
                );
                let day = value
                    .get("timestamp")
                    .and_then(|value| value.as_str())
                    .and_then(|stamp| stamp.get(..10))
                    .unwrap_or_default()
                    .to_string();
                let cost = value.get("costUSD").and_then(|value| value.as_f64());
                let sample = (
                    tokens("input_tokens"),
                    tokens("output_tokens"),
                    tokens("cache_read_input_tokens"),
                    tokens("cache_creation_input_tokens"),
                    cost,
                    day,
                );
                // Keep the line with the largest final output count.
                let entry = calls.entry(key).or_insert(sample.clone());
                if sample.1 > entry.1 {
                    *entry = sample;
                }
            }
        }
    }
    let mut days: std::collections::HashMap<String, (u64, u64, u64, u64, Option<f64>)> =
        std::collections::HashMap::new();
    for (_, (input, output, cache_read, cache_write, cost, day)) in calls {
        if day.is_empty() {
            continue;
        }
        let entry = days.entry(day).or_insert((0, 0, 0, 0, None));
        entry.0 += input;
        entry.1 += output;
        entry.2 += cache_read;
        entry.3 += cache_write;
        if let Some(cost) = cost {
            entry.4 = Some(entry.4.unwrap_or(0.0) + cost);
        }
    }
    let mut entries: Vec<UsageEntry> = days
        .into_iter()
        .map(
            |(day, (input, output, cache_read, cache_write, cost))| UsageEntry {
                agent: "claude".to_string(),
                day,
                input_tokens: input,
                output_tokens: output,
                cache_read_tokens: cache_read,
                cache_write_tokens: cache_write,
                cost,
            },
        )
        .collect();
    entries.sort_by(|left, right| right.day.cmp(&left.day));
    entries
}

/// Reads usage from every adapter the machine has data for, starting at the
/// user's home directory.
/// Reads the usage Codex CLI exposes in its own rollout files under
/// `<codex_home>/sessions/**/*.jsonl` (one file per thread, one JSON object
/// per line). Two record shapes carry tokens:
///
/// - `token_usage_record` (newer builds): one per model response with a
///   `payload.response_id`; these are summed per UTC day, deduplicated by
///   `response_id` because a resumed thread replays its ancestor's records
///   into the new file.
/// - `event_msg` with `payload.type == "token_count"`: a running
///   `info.total_token_usage` snapshot. Never summed — the last snapshot per
///   thread is the total. Files without any records fall back to this, and
///   threads sharing a `session_meta.session_id` (a resumed session) keep
///   only the largest total so the replayed history is not counted twice.
///
/// Conventions, kept consistent across the adapters: Codex's
/// `cached_input_tokens` sits *inside* its `input_tokens`, so — like every
/// adapter — the input figure here is the non-cached part and the cached
/// part is the cache-read bucket; reasoning tokens sit inside
/// `output_tokens` and stay there. Codex exposes no cost, so `cost` stays
/// `None` and the UI says so.
pub fn collect_codex_usage(codex_home: &std::path::Path) -> Vec<UsageEntry> {
    // (input, output, cache read, day) for one deduplicated response.
    type Record = (u64, u64, u64, String);
    let mut records: std::collections::HashMap<String, Record> = std::collections::HashMap::new();
    // Last cumulative snapshot per file: (thread id, lineage id, total
    // input, total output, total cached, day).
    struct Snapshot {
        thread: String,
        lineage: String,
        input: u64,
        output: u64,
        cached: u64,
        day: String,
    }
    let mut snapshots: Vec<Snapshot> = Vec::new();
    let sessions = codex_home.join("sessions");
    let Ok(days) = std::fs::read_dir(&sessions) else {
        return Vec::new();
    };
    for year in days.flatten() {
        let Ok(months) = std::fs::read_dir(year.path()) else {
            continue;
        };
        for month in months.flatten() {
            let Ok(days_of_month) = std::fs::read_dir(month.path()) else {
                continue;
            };
            for day_of_month in days_of_month.flatten() {
                let Ok(files) = std::fs::read_dir(day_of_month.path()) else {
                    continue;
                };
                for file in files.flatten() {
                    let path = file.path();
                    if path
                        .extension()
                        .is_some_and(|extension| extension != "jsonl")
                    {
                        continue;
                    }
                    let Ok(text) = std::fs::read_to_string(&path) else {
                        continue;
                    };
                    let mut thread = String::new();
                    let mut lineage = String::new();
                    let mut file_records = false;
                    let mut last: Option<(u64, u64, u64, String)> = None;
                    for line in text.lines() {
                        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
                            continue;
                        };
                        let stamp = value
                            .get("timestamp")
                            .and_then(|value| value.as_str())
                            .and_then(|stamp| stamp.get(..10))
                            .unwrap_or_default()
                            .to_string();
                        match value.get("type").and_then(|kind| kind.as_str()) {
                            Some("session_meta") => {
                                let payload = value.get("payload").cloned().unwrap_or_default();
                                thread = payload
                                    .get("id")
                                    .and_then(|value| value.as_str())
                                    .unwrap_or_default()
                                    .to_string();
                                lineage = payload
                                    .get("session_id")
                                    .and_then(|value| value.as_str())
                                    .unwrap_or(&thread)
                                    .to_string();
                            }
                            Some("token_usage_record") => {
                                let payload = value.get("payload").cloned().unwrap_or_default();
                                let Some(response_id) =
                                    payload.get("response_id").and_then(|value| value.as_str())
                                else {
                                    continue;
                                };
                                let Some(usage) = payload.get("usage") else {
                                    continue;
                                };
                                let tokens = |field: &str| {
                                    usage
                                        .get(field)
                                        .and_then(|value| value.as_u64())
                                        .unwrap_or(0)
                                };
                                let cached = tokens("cached_input_tokens");
                                let record = (
                                    tokens("input_tokens").saturating_sub(cached),
                                    tokens("output_tokens"),
                                    cached,
                                    stamp.clone(),
                                );
                                file_records = true;
                                // A replayed response keeps its id; keep the
                                // first sighting (they report the same call).
                                records.entry(response_id.to_string()).or_insert(record);
                            }
                            Some("event_msg") => {
                                let payload = value.get("payload").cloned().unwrap_or_default();
                                if payload.get("type").and_then(|kind| kind.as_str())
                                    != Some("token_count")
                                {
                                    continue;
                                }
                                let Some(total) = payload
                                    .get("info")
                                    .and_then(|info| info.get("total_token_usage"))
                                else {
                                    // Rate-limit-only events carry no usage.
                                    continue;
                                };
                                let tokens = |field: &str| {
                                    total
                                        .get(field)
                                        .and_then(|value| value.as_u64())
                                        .unwrap_or(0)
                                };
                                // Cumulative: the last one wins, never summed.
                                let cached = tokens("cached_input_tokens");
                                last = Some((
                                    tokens("input_tokens").saturating_sub(cached),
                                    tokens("output_tokens"),
                                    cached,
                                    stamp,
                                ));
                            }
                            _ => {}
                        }
                    }
                    if file_records {
                        continue;
                    }
                    if let Some((input, output, cached, day)) = last {
                        snapshots.push(Snapshot {
                            thread,
                            lineage,
                            input,
                            output,
                            cached,
                            day,
                        });
                    }
                }
            }
        }
    }
    // Snapshot fallback: one figure per thread (the largest last total), then
    // one per lineage so a resumed thread's replayed history is not counted
    // twice alongside its ancestor.
    let mut per_thread: std::collections::HashMap<String, &Snapshot> =
        std::collections::HashMap::new();
    for snapshot in &snapshots {
        let key = if snapshot.thread.is_empty() {
            snapshot.lineage.clone()
        } else {
            snapshot.thread.clone()
        };
        match per_thread.get(&key) {
            Some(existing)
                if existing.input + existing.output >= snapshot.input + snapshot.output => {}
            _ => {
                per_thread.insert(key, snapshot);
            }
        }
    }
    let mut per_lineage: std::collections::HashMap<String, &Snapshot> =
        std::collections::HashMap::new();
    for snapshot in per_thread.values() {
        match per_lineage.get(&snapshot.lineage) {
            Some(existing)
                if existing.input + existing.output >= snapshot.input + snapshot.output => {}
            _ => {
                per_lineage.insert(snapshot.lineage.clone(), snapshot);
            }
        }
    }
    let mut days: std::collections::HashMap<String, (u64, u64, u64)> =
        std::collections::HashMap::new();
    let mut fold = |input: u64, output: u64, cached: u64, day: &str| {
        if day.is_empty() {
            return;
        }
        let entry = days.entry(day.to_string()).or_insert((0, 0, 0));
        entry.0 += input;
        entry.1 += output;
        entry.2 += cached;
    };
    for (_, (input, output, cached, day)) in records {
        fold(input, output, cached, &day);
    }
    for snapshot in per_lineage.into_values() {
        fold(
            snapshot.input,
            snapshot.output,
            snapshot.cached,
            &snapshot.day,
        );
    }
    let mut entries: Vec<UsageEntry> = days
        .into_iter()
        .map(|(day, (input, output, cached))| UsageEntry {
            agent: "codex".to_string(),
            day,
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: cached,
            cache_write_tokens: 0,
            cost: None,
        })
        .collect();
    entries.sort_by(|left, right| right.day.cmp(&left.day));
    entries
}

/// Reads the usage Gemini CLI exposes in its own session files under
/// `<gemini_dir>/tmp/<project hash>/chats/session-*.json(l)`. Two shapes
/// exist: a single JSON session object with a `messages` array, and a JSONL
/// variant with the session metadata as the first line and message lines
/// after it (`$set` lines are internal state, not messages). Only messages
/// of `type == "gemini"` that carry a `tokens` object count.
///
/// Mapping, from Gemini's own arithmetic (corroborated across independent
/// readers of this format): `tokens.input` *includes* `tokens.cached`, so the
/// cached part is reported as the cache-read bucket and subtracted from the
/// input figure rather than counted twice; `tokens.thoughts` are part of the
/// output and stay in it. The day comes from the message's UTC timestamp,
/// falling back to the session's `startTime`. Gemini exposes no cost in these
/// files, so `cost` stays `None` and the UI says so.
pub fn collect_gemini_usage(gemini_dir: &std::path::Path) -> Vec<UsageEntry> {
    // (input, output, cache read, day) per UTC day.
    let mut days: std::collections::HashMap<String, (u64, u64, u64)> =
        std::collections::HashMap::new();
    let tmp = gemini_dir.join("tmp");
    let Ok(projects) = std::fs::read_dir(&tmp) else {
        return Vec::new();
    };
    for project in projects.flatten() {
        let Ok(chats) = std::fs::read_dir(project.path().join("chats")) else {
            continue;
        };
        for file in chats.flatten() {
            let path = file.path();
            let extension = path
                .extension()
                .and_then(|extension| extension.to_str())
                .map(|extension| extension.to_ascii_lowercase());
            let is_session = path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("session-"));
            if !is_session || !matches!(extension.as_deref(), Some("json" | "jsonl")) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            // One pass handles both shapes: a JSONL file yields one JSON
            // object per line, a JSON file exactly one (the whole document).
            let documents = if extension.as_deref() == Some("jsonl") {
                text.lines()
                    .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                    .collect::<Vec<_>>()
            } else {
                serde_json::from_str::<serde_json::Value>(&text)
                    .map(|value| vec![value])
                    .unwrap_or_default()
            };
            for value in documents {
                if value.get("$set").is_some() {
                    continue;
                }
                let session_start = value
                    .get("startTime")
                    .and_then(|value| value.as_str())
                    .and_then(|stamp| stamp.get(..10))
                    .unwrap_or_default()
                    .to_string();
                // A JSON session wraps its messages in an array; a JSONL
                // message line *is* the message.
                let messages = match value.get("messages").and_then(|m| m.as_array()) {
                    Some(messages) => messages.clone(),
                    None => vec![value.clone()],
                };
                for message in messages {
                    if message.get("type").and_then(|kind| kind.as_str()) != Some("gemini") {
                        continue;
                    }
                    let Some(tokens) = message.get("tokens") else {
                        continue;
                    };
                    let field = |name: &str| {
                        tokens
                            .get(name)
                            .and_then(|value| value.as_u64())
                            .unwrap_or(0)
                    };
                    let cached = field("cached");
                    let input = field("input").saturating_sub(cached);
                    let output = field("output") + field("thoughts");
                    let day = message
                        .get("timestamp")
                        .and_then(|value| value.as_str())
                        .and_then(|stamp| stamp.get(..10))
                        .map(|stamp| stamp.to_string())
                        .filter(|day| !day.is_empty())
                        .unwrap_or_else(|| session_start.clone());
                    if day.is_empty() {
                        continue;
                    }
                    let entry = days.entry(day).or_insert((0, 0, 0));
                    entry.0 += input;
                    entry.1 += output;
                    entry.2 += cached;
                }
            }
        }
    }
    let mut entries: Vec<UsageEntry> = days
        .into_iter()
        .map(|(day, (input, output, cached))| UsageEntry {
            agent: "gemini".to_string(),
            day,
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: cached,
            cache_write_tokens: 0,
            cost: None,
        })
        .collect();
    entries.sort_by(|left, right| right.day.cmp(&left.day));
    entries
}

/// Reads the usage OpenCode exposes in its own storage under
/// `<data_dir>` (normally `~/.local/share/opencode`, honouring
/// `OPENCODE_DATA` and `XDG_DATA_HOME`). Two generations exist:
///
/// - Current (≥1.2): a SQLite database — `opencode.db`, or
///   `opencode-next.db` for the v2 schema — whose `message` rows carry the
///   assistant message JSON in `data`: `tokens{input, output, reasoning,
///   cache{read, write}}`, `time{created, completed}` (unix milliseconds)
///   and OpenCode's own `cost` figure.
/// - Legacy: a JSON tree under `storage/message/<session>/*.json` with the
///   same message shape.
///
/// The database is preferred when present (a migrated install keeps both,
/// and reading both would double-count); the JSON tree is read only when no
/// database file exists. Read-only access: the owning CLI may hold the
/// database open, and an unreadable database yields no entries rather than
/// an error — the usage view simply retries on its next refresh.
///
/// Token conventions: OpenCode already decomposes the counts — its `input`
/// excludes the cached reads (the same convention as the other adapters),
/// `reasoning` is separate from `output` and billed at the output rate, so
/// reasoning is folded into the output figure here. A `cost` is taken only
/// when OpenCode reports a positive figure; zero means no cost was exposed.
pub fn collect_opencode_usage(data_dir: &std::path::Path) -> Vec<UsageEntry> {
    let mut days: std::collections::HashMap<String, (u64, u64, u64, u64, Option<f64>)> =
        std::collections::HashMap::new();
    // Returns (input, output, cache read, cache write, cost, day).
    let fold =
        |message: &serde_json::Value,
         created_ms: Option<u64>,
         days: &mut std::collections::HashMap<String, (u64, u64, u64, u64, Option<f64>)>| {
            let Some(tokens) = message.get("tokens") else {
                return;
            };
            let field = |name: &str| {
                tokens
                    .get(name)
                    .and_then(|value| value.as_u64())
                    .unwrap_or(0)
            };
            let cache = tokens.get("cache").cloned().unwrap_or_default();
            let cache_read = cache
                .get("read")
                .and_then(|value| value.as_u64())
                .unwrap_or(0);
            let cache_write = cache
                .get("write")
                .and_then(|value| value.as_u64())
                .unwrap_or(0);
            let cost = message
                .get("cost")
                .and_then(|value| value.as_f64())
                .filter(|cost| *cost > 0.0);
            let day = created_ms
                .map(|ms| utc_day_from_millis(ms as i64))
                .unwrap_or_default();
            if day.is_empty() {
                return;
            }
            let entry = days.entry(day).or_insert((0, 0, 0, 0, None));
            entry.0 += field("input");
            entry.1 += field("output") + field("reasoning");
            entry.2 += cache_read;
            entry.3 += cache_write;
            if let Some(cost) = cost {
                entry.4 = Some(entry.4.unwrap_or(0.0) + cost);
            }
        };
    // One assistant message JSON, either straight from the JSON tree or from
    // a database `data` column.
    let database = ["opencode.db", "opencode-next.db"]
        .iter()
        .map(|name| data_dir.join(name))
        .find(|path| path.is_file());
    if let Some(path) = database {
        let uri = format!("file:{}?mode=ro", path.to_string_lossy().replace('\\', "/"));
        let Ok(connection) = Connection::open_with_flags(
            &uri,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                | rusqlite::OpenFlags::SQLITE_OPEN_URI
                | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ) else {
            return Vec::new();
        };
        // v2 renamed the table and moves the role into a `type` column; the
        // message JSON nests the model under `model` — the fold only needs
        // `tokens`/`cost`, which both shapes share.
        let schema: Option<String> = connection
            .query_row(
                "SELECT name FROM sqlite_master WHERE type = 'table'
                 AND name IN ('message', 'session_message') LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten();
        let sql = match schema.as_deref() {
            Some("session_message") => {
                "SELECT time_created, data FROM session_message
                 WHERE type = 'assistant'"
            }
            _ => {
                "SELECT time_created, data FROM message
                 WHERE json_extract(data, '$.role') = 'assistant'"
            }
        };
        let Ok(mut statement) = connection.prepare(sql) else {
            return Vec::new();
        };
        let mut rows = match statement.query([]) {
            Ok(rows) => rows,
            Err(_) => return Vec::new(),
        };
        while let Ok(Some(row)) = rows.next() {
            let created: Option<i64> = row.get(0).ok();
            let data: String = match row.get(1) {
                Ok(data) => data,
                Err(_) => continue,
            };
            let Ok(message) = serde_json::from_str::<serde_json::Value>(&data) else {
                continue;
            };
            fold(&message, created.map(|ms| ms.max(0) as u64), &mut days);
        }
    } else {
        let Ok(sessions) = std::fs::read_dir(data_dir.join("storage").join("message")) else {
            return Vec::new();
        };
        for session in sessions.flatten() {
            let Ok(files) = std::fs::read_dir(session.path()) else {
                continue;
            };
            for file in files.flatten() {
                let path = file.path();
                if path
                    .extension()
                    .is_some_and(|extension| extension != "json")
                {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let Ok(message) = serde_json::from_str::<serde_json::Value>(&text) else {
                    continue;
                };
                let created = message
                    .get("time")
                    .and_then(|time| time.get("created"))
                    .and_then(|value| value.as_u64());
                fold(&message, created, &mut days);
            }
        }
    }
    let mut entries: Vec<UsageEntry> = days
        .into_iter()
        .map(
            |(day, (input, output, cache_read, cache_write, cost))| UsageEntry {
                agent: "opencode".to_string(),
                day,
                input_tokens: input,
                output_tokens: output,
                cache_read_tokens: cache_read,
                cache_write_tokens: cache_write,
                cost,
            },
        )
        .collect();
    entries.sort_by(|left, right| right.day.cmp(&left.day));
    entries
}

/// The UTC `YYYY-MM-DD` day for a unix timestamp in milliseconds (Howard
/// Hinnant's civil-from-days, the same arithmetic the UI's usage window
/// uses).
fn utc_day_from_millis(millis: i64) -> String {
    let days = millis.div_euclid(86_400_000);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", if m <= 2 { y + 1 } else { y }, m, d)
}

/// Reads the usage Aider exposes in its own analytics log, normally
/// `~/.aider/analytics.jsonl`. The file exists **only** when the user opted
/// in to analytics (or passed `--analytics-log`); aider never creates it
/// otherwise, so a missing file means "no usage exposed", never an error —
/// and UCAL does not invent one. A log written to a custom path via
/// `--analytics-log` is not discoverable, which is a documented limitation.
///
/// Each `message_send` event carries that one message's `prompt_tokens`,
/// `completion_tokens` and `cost`, plus a `total_cost` that is cumulative
/// inside an aider process and is therefore never summed here. Aider
/// exposes no cache figures, so those buckets stay zero. The day comes from
/// the event's `time` (a unix timestamp in seconds), as UTC.
pub fn collect_aider_usage(home: &std::path::Path) -> Vec<UsageEntry> {
    let path = home.join(".aider").join("analytics.jsonl");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut days: std::collections::HashMap<String, (u64, u64, Option<f64>)> =
        std::collections::HashMap::new();
    for line in text.lines() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if value.get("event").and_then(|event| event.as_str()) != Some("message_send") {
            continue;
        }
        let properties = value.get("properties").cloned().unwrap_or_default();
        let tokens = |name: &str| properties.get(name).and_then(|value| value.as_u64());
        let Some(prompt) = tokens("prompt_tokens") else {
            continue;
        };
        let Some(completion) = tokens("completion_tokens") else {
            continue;
        };
        let cost = properties
            .get("cost")
            .and_then(|value| value.as_f64())
            .filter(|cost| *cost > 0.0);
        let Some(time) = value.get("time").and_then(|value| value.as_i64()) else {
            continue;
        };
        let day = utc_day_from_millis(time * 1_000);
        let entry = days.entry(day).or_insert((0, 0, None));
        entry.0 += prompt;
        entry.1 += completion;
        if let Some(cost) = cost {
            entry.2 = Some(entry.2.unwrap_or(0.0) + cost);
        }
    }
    let mut entries: Vec<UsageEntry> = days
        .into_iter()
        .map(|(day, (input, output, cost))| UsageEntry {
            agent: "aider".to_string(),
            day,
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            cost,
        })
        .collect();
    entries.sort_by(|left, right| right.day.cmp(&left.day));
    entries
}

pub fn collect_agent_usage(home: &std::path::Path) -> Vec<UsageEntry> {
    let mut entries = collect_claude_usage(&home.join(".claude").join("projects"));
    entries.extend(collect_aider_usage(home));
    entries.extend(collect_codex_usage(&home.join(".codex")));
    // Gemini honours GEMINI_DATA_DIR / GEMINI_DIR for its data root.
    let gemini_dir = std::env::var("GEMINI_DATA_DIR")
        .or_else(|_| std::env::var("GEMINI_DIR"))
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| home.join(".gemini"));
    entries.extend(collect_gemini_usage(&gemini_dir));
    // OpenCode stores under the XDG data root on every platform, with
    // OPENCODE_DATA overriding the whole directory.
    let opencode_dir = std::env::var("OPENCODE_DATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| {
            std::env::var("XDG_DATA_HOME")
                .map(|root| std::path::PathBuf::from(root).join("opencode"))
                .unwrap_or_else(|_| home.join(".local").join("share").join("opencode"))
        });
    entries.extend(collect_opencode_usage(&opencode_dir));
    entries.sort_by(|left, right| right.day.cmp(&left.day));
    entries
}

/// The parsed contents of a shareable team config: agents keyed by id and
/// profiles keyed by name.
pub type TeamConfig = (Vec<(String, AgentDefinition)>, Vec<(String, TeamProfile)>);

/// Parses a shareable team config into agents and profiles.
pub fn parse_team_config(text: &str) -> Result<TeamConfig> {
    let file: TeamConfigFile = toml::from_str(text).context("failed to read the team config")?;
    // Checklist F14-2: a future schema must not be half-applied.
    match file.schema_version {
        None => anyhow::bail!(
            "team config has no schema_version; this build reads schema_version = {TEAM_CONFIG_SCHEMA_VERSION}"
        ),
        Some(version) if version == TEAM_CONFIG_SCHEMA_VERSION => {}
        Some(version) => anyhow::bail!(
            "team config schema_version {version} is newer than this build reads ({TEAM_CONFIG_SCHEMA_VERSION}); update UCAL"
        ),
    }
    let mut agents: Vec<_> = file.agents.into_iter().collect();
    agents.sort_by(|left, right| left.0.cmp(&right.0));
    let mut profiles: Vec<_> = file.profiles.into_iter().collect();
    profiles.sort_by(|left, right| left.0.cmp(&right.0));
    Ok((agents, profiles))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRegistry {
    pub agents: Vec<(String, AgentDefinition)>,
}

impl AgentRegistry {
    pub fn config_path() -> Result<PathBuf> {
        let base = if let Ok(dir) = std::env::var("LOCALAPPDATA") {
            PathBuf::from(dir)
        } else if let Ok(dir) = std::env::var("XDG_CONFIG_HOME") {
            PathBuf::from(dir)
        } else {
            let home = std::env::var("HOME").context("HOME is not set")?;
            PathBuf::from(home).join(".config")
        };
        let dir = base.join("ucal");
        std::fs::create_dir_all(&dir)?;
        Ok(dir.join("agents.toml"))
    }

    pub fn load_or_create_default() -> Result<(Self, Option<String>)> {
        let path = Self::config_path()?;
        if !path.exists() {
            std::fs::write(&path, default_agent_config())?;
        }
        match std::fs::read_to_string(&path) {
            Ok(text) => match Self::parse(&text) {
                Ok(registry) => Ok((registry, None)),
                Err(error) => Ok((Self { agents: Vec::new() }, Some(error.to_string()))),
            },
            Err(error) => Ok((Self { agents: Vec::new() }, Some(error.to_string()))),
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        let file: AgentConfigFile =
            toml::from_str(text).map_err(|error| anyhow!("failed to parse agent TOML: {error}"))?;
        if file.agents.is_empty() {
            anyhow::bail!("agent registry contains no [agents.<id>] entries");
        }

        let mut agents: Vec<_> = file.agents.into_iter().collect();
        agents.sort_by(|left, right| left.0.cmp(&right.0));
        // One validation path for load and upsert alike (checklist F1-1: an
        // invalid entry is refused with the agent id and key named).
        for (id, agent) in &agents {
            Self::validate_entry(id, agent)?;
        }
        Ok(Self { agents })
    }

    /// Validates one entry the same way `parse` validates a whole file.
    fn validate_entry(id: &str, agent: &AgentDefinition) -> Result<()> {
        if id.trim().is_empty() {
            anyhow::bail!("agent id cannot be empty");
        }
        if id.contains(['.', ' ', '\t', '\n', '\r']) {
            anyhow::bail!("agent id cannot contain dots or whitespace");
        }
        if agent.name.trim().is_empty() {
            anyhow::bail!("agent '{id}' name cannot be empty");
        }
        if agent.executable.trim().is_empty() {
            anyhow::bail!("agent '{id}' executable cannot be empty");
        }
        if agent.executable.trim().contains(['\n', '\r']) {
            anyhow::bail!("agent '{id}' executable contains a line break");
        }
        if agent
            .waiting_for_input
            .iter()
            .any(|pattern| pattern.trim().is_empty())
        {
            anyhow::bail!("agent '{id}' has an empty waiting_for_input pattern");
        }
        if let Some(text) = &agent.idle_after {
            if parse_duration(text).is_none() {
                anyhow::bail!(
                    "agent '{id}' idle_after is not a duration like \"5s\" or \"250ms\": {text:?}"
                );
            }
        }
        if agent
            .working_directory
            .as_deref()
            .is_some_and(|directory| directory.trim().is_empty())
        {
            anyhow::bail!("agent '{id}' working_directory cannot be empty");
        }
        for name in agent.env.keys() {
            if name.trim().is_empty() {
                anyhow::bail!("agent '{id}' has an empty environment variable name");
            }
        }
        Ok(())
    }

    /// Adds or replaces one agent and writes `agents.toml` atomically.
    ///
    /// The file is re-parsed before it is written, so a rejected edit can never
    /// leave an unreadable registry behind.
    pub fn upsert(&mut self, id: &str, agent: AgentDefinition) -> Result<()> {
        let path = Self::config_path()?;
        self.upsert_into(id, agent, &path)
    }

    /// `upsert` against an explicit configuration file.
    pub fn upsert_into(&mut self, id: &str, agent: AgentDefinition, path: &Path) -> Result<()> {
        let id = id.trim();
        Self::validate_entry(id, &agent)?;
        let mut agents: HashMap<String, AgentDefinition> = self.agents.iter().cloned().collect();
        agents.insert(id.to_string(), agent);
        let candidate = Self {
            agents: {
                let mut entries: Vec<_> = agents.into_iter().collect();
                entries.sort_by(|left, right| left.0.cmp(&right.0));
                entries
            },
        };
        candidate.save_to(path)?;
        *self = candidate;
        Ok(())
    }

    /// Moves one agent to a new id and rewrites `agents.toml` atomically.
    ///
    /// The definition is unchanged; only the key moves. Callers own migrating
    /// whatever referenced the old id (profiles do).
    pub fn rename(&mut self, old: &str, new: &str) -> Result<()> {
        let path = Self::config_path()?;
        self.rename_into(old, new, &path)
    }

    /// `rename` against an explicit configuration file.
    pub fn rename_into(&mut self, old: &str, new: &str, path: &Path) -> Result<()> {
        let new = new.trim();
        let Some((_, definition)) = self
            .agents
            .iter()
            .find(|(agent_id, _)| agent_id == old)
            .cloned()
        else {
            anyhow::bail!("unknown agent '{}'", old);
        };
        if new.is_empty() {
            anyhow::bail!("agent id cannot be empty");
        }
        if new != old {
            if self.agents.iter().any(|(agent_id, _)| agent_id == new) {
                anyhow::bail!("an agent with the id '{new}' already exists");
            }
            Self::validate_entry(new, &definition)?;
        }
        let mut agents: HashMap<String, AgentDefinition> = self.agents.iter().cloned().collect();
        agents.remove(old);
        agents.insert(new.to_string(), definition);
        let candidate = Self {
            agents: {
                let mut entries: Vec<_> = agents.into_iter().collect();
                entries.sort_by(|left, right| left.0.cmp(&right.0));
                entries
            },
        };
        candidate.save_to(path)?;
        *self = candidate;
        Ok(())
    }

    /// Writes the registry to its configuration file.
    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::config_path()?)
    }

    fn save_to(&self, path: &Path) -> Result<()> {
        let file = AgentConfigFile {
            agents: self.agents.iter().cloned().collect(),
        };
        let text = toml::to_string(&file).context("failed to serialize the agent registry")?;
        // Round-trip first: never persist something this code cannot read back.
        Self::parse(&text).context("refusing to write an unreadable agent registry")?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension("toml.tmp");
        write_private(&temporary, text.as_bytes())?;
        std::fs::rename(&temporary, path)?;
        restrict_to_owner(path).ok();
        Ok(())
    }

    pub fn prepare_launch(&self, id: &str, project_dir: &str) -> Result<SessionMetadata> {
        let (_, agent) = self
            .agents
            .iter()
            .find(|(agent_id, _)| agent_id == id)
            .context("selected agent is not in the registry")?;
        let project = Path::new(project_dir);
        if !project.is_dir() {
            anyhow::bail!("project directory does not exist: {project_dir}");
        }
        if !executable_available(&agent.executable) {
            anyhow::bail!("configured executable '{}' was not found", agent.executable);
        }
        // Checklist F1-2: the agent's own working directory wins over the
        // project directory when it is set, and has to exist.
        let directory = match &agent.working_directory {
            Some(directory) if !directory.trim().is_empty() => {
                let directory = Path::new(directory.trim());
                if !directory.is_dir() {
                    anyhow::bail!(
                        "agent '{}' working_directory does not exist: {}",
                        id,
                        directory.display()
                    );
                }
                directory.to_string_lossy().to_string()
            }
            _ => project_dir.to_string(),
        };
        Ok(SessionMetadata {
            project_dir: directory,
            command: agent.executable.clone(),
            args: agent.args.clone(),
            worktree: None,
        })
    }

    pub fn prepare_profile_launch(
        &self,
        profile: &ProfileDefinition,
        fallback_project_dir: &str,
    ) -> Result<SessionMetadata> {
        let project_dir = profile
            .project_path
            .as_deref()
            .unwrap_or(fallback_project_dir);
        let mut metadata = self.prepare_launch(&profile.agent_id, project_dir)?;
        validate_profile_args(&profile.extra_args)?;
        metadata.args.extend(profile.extra_args.iter().cloned());
        Ok(metadata)
    }
}

/// Checklist G5 finding: npm installs CLI agents as a `name` shell shim plus
/// a `name.cmd` batch shim. Windows' CreateProcess - what the PTY spawner and
/// `std::process::Command` both use - runs neither: the shim is a POSIX
/// script and extensionless names are not resolved. When a `.cmd`/`.bat`
/// shim is what exists on PATH, the spawn is wrapped in `cmd.exe /d /s /c`
/// so npm-installed agents launch exactly like natively installed ones.
/// Returns the executable and the argv to use.
pub fn resolve_windows_shim(command: &str, args: &[String]) -> (String, Vec<String>) {
    #[cfg(windows)]
    {
        let path = Path::new(command);
        // A concrete, existing file spawns as-is; only a bare extensionless
        // name is the npm-shim case.
        if (command.contains('.') && path.is_file()) || path.components().count() > 1 {
            return (command.to_string(), args.to_vec());
        }
        let Ok(path_value) = std::env::var("PATH") else {
            return (command.to_string(), args.to_vec());
        };
        for directory in std::env::split_paths(&path_value) {
            for extension in ["cmd", "bat"] {
                let mut candidate = directory.join(command);
                candidate.set_extension(extension);
                if candidate.is_file() {
                    let mut wrapped = Vec::with_capacity(args.len() + 4);
                    wrapped.push("/d".to_string());
                    wrapped.push("/s".to_string());
                    wrapped.push("/c".to_string());
                    wrapped.push(command.to_string());
                    wrapped.extend(args.iter().cloned());
                    return ("cmd.exe".to_string(), wrapped);
                }
            }
        }
        (command.to_string(), args.to_vec())
    }
    #[cfg(not(windows))]
    {
        let _ = (command, args);
        (command.to_string(), args.to_vec())
    }
}

pub fn executable_available(executable: &str) -> bool {
    let path = Path::new(executable);
    if path.components().count() > 1 {
        return path.is_file();
    }

    let Some(path_value) = std::env::var_os("PATH") else {
        return false;
    };
    let extensions = if cfg!(windows) {
        std::env::var_os("PATHEXT")
            .unwrap_or_else(|| OsStr::new(".COM;.EXE;.BAT;.CMD").to_os_string())
    } else {
        OsStr::new("").to_os_string()
    };

    for directory in std::env::split_paths(&path_value) {
        if cfg!(windows) {
            let pathext = extensions
                .to_string_lossy()
                .split(';')
                .filter(|value| !value.is_empty())
                .map(|value| value.to_lowercase())
                .collect::<Vec<_>>();
            for extension in pathext {
                let mut candidate = directory.join(executable);
                candidate.set_extension(extension.trim_start_matches('.'));
                if candidate.is_file() {
                    return true;
                }
            }
            if directory.join(executable).is_file() {
                return true;
            }
        } else if directory.join(executable).is_file() {
            return true;
        }
    }
    false
}

/// The registry written on first run. Public so a smoke test can boot the app
/// from exactly the configuration a new user gets.
pub fn default_agent_config() -> &'static str {
    r#"[agents.claude-code]
name = "Claude Code"
executable = "claude"
args = []
version_check = ["--version"]

[agents.codex]
name = "Codex CLI"
executable = "codex"
args = []
version_check = ["--version"]

[agents.gemini]
name = "Gemini CLI"
executable = "gemini"
args = []
version_check = ["--version"]

[agents.aider]
name = "Aider"
executable = "aider"
args = []
version_check = ["--version"]

[agents.opencode]
name = "OpenCode"
executable = "opencode"
args = []
version_check = ["--version"]
"#
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PersistedSessionStatus {
    Running,
    Exited,
    Error,
    Interrupted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveLayout {
    SplitVertical,
    SplitHorizontal,
    Grid4,
    Grid6,
    Focus,
}

impl LiveLayout {
    fn as_str(self) -> &'static str {
        match self {
            Self::SplitVertical => "split_vertical",
            Self::SplitHorizontal => "split_horizontal",
            Self::Grid4 => "grid_4",
            Self::Grid6 => "grid_6",
            Self::Focus => "focus",
        }
    }

    fn from_str(value: &str) -> Result<Self> {
        match value {
            "split_vertical" => Ok(Self::SplitVertical),
            "split_horizontal" => Ok(Self::SplitHorizontal),
            "grid_4" => Ok(Self::Grid4),
            "grid_6" => Ok(Self::Grid6),
            "focus" => Ok(Self::Focus),
            other => anyhow::bail!("unknown persisted Live layout: {other}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemePreference {
    Light,
    Dark,
}

impl ThemePreference {
    fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    fn from_str(value: &str) -> Result<Self> {
        match value {
            "light" => Ok(Self::Light),
            "dark" => Ok(Self::Dark),
            other => anyhow::bail!("unknown persisted theme: {other}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppSettings {
    pub theme: ThemePreference,
    /// New sessions keep 5000 lines of scrollback instead of 1000.
    pub extended_scrollback: bool,
    /// Play a short system sound when an agent needs input or exits.
    pub sound_cues_enabled: bool,
    pub in_app_notices_enabled: bool,
    pub desktop_notifications_enabled: bool,
    pub restore_workspace_on_startup: bool,
    pub git_worktrees_enabled: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            extended_scrollback: false,
            sound_cues_enabled: false,
            theme: ThemePreference::Dark,
            in_app_notices_enabled: true,
            desktop_notifications_enabled: false,
            restore_workspace_on_startup: true,
            git_worktrees_enabled: false,
        }
    }
}

fn setting_bool(value: i64, name: &str) -> Result<bool> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        other => anyhow::bail!("unknown persisted {name} value: {other}"),
    }
}

impl PersistedSessionStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Exited => "exited",
            Self::Error => "error",
            Self::Interrupted => "interrupted",
        }
    }

    fn from_str(value: &str) -> Result<Self> {
        match value {
            "running" => Ok(Self::Running),
            "exited" => Ok(Self::Exited),
            "error" => Ok(Self::Error),
            "interrupted" => Ok(Self::Interrupted),
            other => anyhow::bail!("unknown persisted session status: {other}"),
        }
    }
}

/// Filter for the persisted activity feed. Empty strings mean "any".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActivityQuery {
    pub kind: String,
    pub project: String,
    pub search: String,
    pub limit: usize,
}

/// One activity event as persisted. Text is a summary line, never terminal output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredActivity {
    pub id: i64,
    pub kind: String,
    pub agent: String,
    pub project: String,
    pub message: String,
    pub at_unix: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSession {
    pub id: i64,
    pub metadata: SessionMetadata,
    pub profile_id: Option<i64>,
    pub status: PersistedSessionStatus,
    pub rows: u16,
    pub cols: u16,
    pub selected: bool,
    /// The process exit code, recorded when the session exits. Rows from
    /// before this column existed carry None.
    pub exit_code: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredProject {
    pub id: i64,
    pub path: String,
    pub pinned: bool,
    pub last_used_unix: i64,
}

fn validate_profile_args(args: &[String]) -> Result<()> {
    if args.iter().any(|arg| arg.contains('\0')) {
        anyhow::bail!("profile arguments cannot contain NUL bytes");
    }
    Ok(())
}

/// A non-zero terminal dimension, which is what `vt100` 0.18 requires.
fn dimension(value: u16) -> std::num::NonZeroU16 {
    #[allow(clippy::expect_used, reason = "max(1) is never zero: proven invariant")]
    std::num::NonZeroU16::new(value.max(1)).expect("max(1) is never zero")
}

pub fn validate_profile_definition(profile: &ProfileDefinition) -> Result<ProfileDefinition> {
    let name = profile.name.trim();
    if name.is_empty() {
        anyhow::bail!("profile name cannot be empty");
    }
    let agent_id = profile.agent_id.trim();
    if agent_id.is_empty() {
        anyhow::bail!("profile must reference a configured agent");
    }
    validate_profile_args(&profile.extra_args)?;
    let mut environment_names = std::collections::HashSet::new();
    let mut secret_ids = std::collections::HashSet::new();
    for variable in &profile.environment_variables {
        let mut chars = variable.name.chars();
        let valid_name = chars
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
            && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
        if !valid_name {
            anyhow::bail!("profile environment variable names must use portable identifier syntax");
        }
        if !environment_names.insert(variable.name.to_ascii_uppercase()) {
            anyhow::bail!(
                "profile contains duplicate environment variable names (case-insensitive)"
            );
        }
        if variable.secret_id.is_empty()
            || variable.secret_id.len() > 128
            || !variable
                .secret_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            anyhow::bail!("profile contains an invalid OS keychain secret identifier");
        }
        if !secret_ids.insert(&variable.secret_id) {
            anyhow::bail!("profile contains a duplicate OS keychain secret identifier");
        }
    }
    let project_path = profile
        .project_path
        .as_deref()
        .map(validate_project_directory)
        .transpose()?
        .map(|path| {
            path.canonicalize()
                .unwrap_or(path)
                .to_string_lossy()
                .to_string()
        });
    Ok(ProfileDefinition {
        name: name.to_string(),
        description: profile.description.trim().to_string(),
        worktree: profile.worktree,
        readonly: profile.readonly,
        agent_id: agent_id.to_string(),
        extra_args: profile.extra_args.clone(),
        project_path,
        environment_variables: profile.environment_variables.clone(),
    })
}

pub fn validate_project_directory(path: &str) -> Result<PathBuf> {
    if path.trim().is_empty() {
        anyhow::bail!("project directory cannot be empty");
    }
    let path = Path::new(path);
    if !path.exists() {
        anyhow::bail!("project directory does not exist: {}", path.display());
    }
    if !path.is_dir() {
        anyhow::bail!("project path is not a directory: {}", path.display());
    }
    Ok(path.to_path_buf())
}

pub struct SqliteStore {
    connection: Connection,
}

impl SqliteStore {
    pub fn open_default() -> Result<Self> {
        let path = SessionMetadata::database_path()?;
        Self::open(path)
    }

    pub fn open(path: impl AsRef<std::path::Path>) -> Result<Self> {
        let connection = Connection::open(&path)?;
        // SEC-9: the store holds commands and transcripts.
        restrict_to_owner(path.as_ref()).ok();
        connection.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS app_state (
                 id INTEGER PRIMARY KEY CHECK (id = 1),
                 selected_session_id INTEGER,
                 live_layout TEXT NOT NULL DEFAULT 'split_vertical',
                 theme TEXT NOT NULL DEFAULT 'dark',
                 in_app_notices_enabled INTEGER NOT NULL DEFAULT 1
                     CHECK (in_app_notices_enabled IN (0, 1)),
                 desktop_notifications_enabled INTEGER NOT NULL DEFAULT 0
                     CHECK (desktop_notifications_enabled IN (0, 1)),
                 sidebar_collapsed INTEGER NOT NULL DEFAULT 0
                     CHECK (sidebar_collapsed IN (0, 1)),
                 restore_workspace_on_startup INTEGER NOT NULL DEFAULT 1
                     CHECK (restore_workspace_on_startup IN (0, 1)),
                 extended_scrollback INTEGER NOT NULL DEFAULT 0
                     CHECK (extended_scrollback IN (0, 1)),
                 sound_cues_enabled INTEGER NOT NULL DEFAULT 0
                     CHECK (sound_cues_enabled IN (0, 1)),
                 git_worktrees_enabled INTEGER NOT NULL DEFAULT 0
                     CHECK (git_worktrees_enabled IN (0, 1)),
                 selected_profile_id INTEGER,
                 FOREIGN KEY (selected_session_id) REFERENCES sessions(id)
             );
             CREATE TABLE IF NOT EXISTS sessions (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 project_dir TEXT NOT NULL,
                 command TEXT NOT NULL,
                 args_json TEXT NOT NULL,
                 status TEXT NOT NULL,
                 rows INTEGER NOT NULL CHECK (rows > 0),
                 cols INTEGER NOT NULL CHECK (cols > 0),
                 selected INTEGER NOT NULL DEFAULT 0 CHECK (selected IN (0, 1)),
                 profile_id INTEGER,
                 worktree_path TEXT,
                 worktree_branch TEXT,
                 worktree_subdirectory TEXT,
                 worktree_removed INTEGER NOT NULL DEFAULT 0
                     CHECK (worktree_removed IN (0, 1))
             );
             CREATE INDEX IF NOT EXISTS sessions_status_idx ON sessions(status);
             CREATE TABLE IF NOT EXISTS activity (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 kind TEXT NOT NULL,
                 agent TEXT NOT NULL,
                 project TEXT NOT NULL,
                 message TEXT NOT NULL,
                 at_unix INTEGER NOT NULL
             );",
        )?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS projects (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 path TEXT NOT NULL UNIQUE,
                 pinned INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0, 1)),
                 last_used_unix INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS projects_pinned_used_idx
                 ON projects(pinned DESC, last_used_unix DESC);",
        )?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS profiles (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 name TEXT NOT NULL UNIQUE,
                 agent_id TEXT NOT NULL,
                 extra_args_json TEXT NOT NULL,
                 project_path TEXT,
                 description TEXT NOT NULL DEFAULT '',
                 worktree INTEGER NOT NULL DEFAULT 0 CHECK (worktree IN (0, 1)),
                 readonly INTEGER NOT NULL DEFAULT 0 CHECK (readonly IN (0, 1))
             );
             CREATE INDEX IF NOT EXISTS profiles_agent_idx ON profiles(agent_id);",
        )?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS profile_environment_variables (
                 profile_id INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
                 name TEXT NOT NULL,
                 secret_id TEXT NOT NULL,
                 PRIMARY KEY (profile_id, name),
                 UNIQUE (profile_id, secret_id)
             );
             CREATE TABLE IF NOT EXISTS profile_secret_cleanup (
                 profile_id INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
                 secret_id TEXT NOT NULL,
                 PRIMARY KEY (profile_id, secret_id)
             );",
        )?;
        let session_columns = connection
            .prepare("PRAGMA table_info(sessions)")?
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if !session_columns.iter().any(|name| name == "profile_id") {
            connection.execute_batch("ALTER TABLE sessions ADD COLUMN profile_id INTEGER;")?;
        }
        if !session_columns.iter().any(|name| name == "worktree_path") {
            connection.execute_batch("ALTER TABLE sessions ADD COLUMN worktree_path TEXT;")?;
        }
        if !session_columns.iter().any(|name| name == "worktree_branch") {
            connection.execute_batch("ALTER TABLE sessions ADD COLUMN worktree_branch TEXT;")?;
        }
        if !session_columns
            .iter()
            .any(|name| name == "worktree_subdirectory")
        {
            connection
                .execute_batch("ALTER TABLE sessions ADD COLUMN worktree_subdirectory TEXT;")?;
        }
        if !session_columns
            .iter()
            .any(|name| name == "worktree_removed")
        {
            connection.execute_batch(
                "ALTER TABLE sessions
                 ADD COLUMN worktree_removed INTEGER NOT NULL DEFAULT 0
                     CHECK (worktree_removed IN (0, 1));",
            )?;
        }
        connection.execute_batch(
            "CREATE INDEX IF NOT EXISTS sessions_profile_idx ON sessions(profile_id);",
        )?;
        let app_state_columns = connection
            .prepare("PRAGMA table_info(app_state)")?
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if !app_state_columns
            .iter()
            .any(|name| name == "selected_project_id")
        {
            connection.execute_batch(
                "ALTER TABLE app_state ADD COLUMN selected_project_id INTEGER;
                 CREATE INDEX IF NOT EXISTS app_state_project_idx
                     ON app_state(selected_project_id);",
            )?;
        }
        if !app_state_columns.iter().any(|name| name == "live_layout") {
            connection.execute_batch(
                "ALTER TABLE app_state
                 ADD COLUMN live_layout TEXT NOT NULL DEFAULT 'split_vertical';",
            )?;
        }
        if !app_state_columns.iter().any(|name| name == "theme") {
            connection.execute_batch(
                "ALTER TABLE app_state ADD COLUMN theme TEXT NOT NULL DEFAULT 'dark';",
            )?;
        }
        let session_columns = connection
            .prepare("PRAGMA table_info(sessions)")?
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if !session_columns.iter().any(|name| name == "transcript") {
            connection.execute_batch("ALTER TABLE sessions ADD COLUMN transcript TEXT;")?;
        }
        if !session_columns.iter().any(|name| name == "exit_code") {
            connection.execute_batch("ALTER TABLE sessions ADD COLUMN exit_code INTEGER;")?;
        }
        if !app_state_columns
            .iter()
            .any(|name| name == "sound_cues_enabled")
        {
            connection.execute_batch(
                "ALTER TABLE app_state
                 ADD COLUMN sound_cues_enabled INTEGER NOT NULL DEFAULT 0
                     CHECK (sound_cues_enabled IN (0, 1));",
            )?;
        }
        if !app_state_columns
            .iter()
            .any(|name| name == "extended_scrollback")
        {
            connection.execute_batch(
                "ALTER TABLE app_state
                 ADD COLUMN extended_scrollback INTEGER NOT NULL DEFAULT 0
                     CHECK (extended_scrollback IN (0, 1));",
            )?;
        }
        if !app_state_columns
            .iter()
            .any(|name| name == "sidebar_collapsed")
        {
            connection.execute_batch(
                "ALTER TABLE app_state
                 ADD COLUMN sidebar_collapsed INTEGER NOT NULL DEFAULT 0
                     CHECK (sidebar_collapsed IN (0, 1));",
            )?;
        }
        if !app_state_columns
            .iter()
            .any(|name| name == "in_app_notices_enabled")
        {
            connection.execute_batch(
                "ALTER TABLE app_state
                 ADD COLUMN in_app_notices_enabled INTEGER NOT NULL DEFAULT 1
                     CHECK (in_app_notices_enabled IN (0, 1));",
            )?;
        }
        if !app_state_columns
            .iter()
            .any(|name| name == "desktop_notifications_enabled")
        {
            connection.execute_batch(
                "ALTER TABLE app_state
                 ADD COLUMN desktop_notifications_enabled INTEGER NOT NULL DEFAULT 0
                     CHECK (desktop_notifications_enabled IN (0, 1));",
            )?;
        }
        if !app_state_columns
            .iter()
            .any(|name| name == "restore_workspace_on_startup")
        {
            connection.execute_batch(
                "ALTER TABLE app_state
                 ADD COLUMN restore_workspace_on_startup INTEGER NOT NULL DEFAULT 1
                     CHECK (restore_workspace_on_startup IN (0, 1));",
            )?;
        }
        if !app_state_columns
            .iter()
            .any(|name| name == "selected_profile_id")
        {
            connection
                .execute_batch("ALTER TABLE app_state ADD COLUMN selected_profile_id INTEGER;")?;
        }
        let profile_columns: Vec<String> = {
            let mut statement = connection.prepare("PRAGMA table_info(profiles)")?;
            let rows = statement.query_map([], |row| row.get::<_, String>(1))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        if !profile_columns.iter().any(|name| name == "worktree") {
            connection.execute_batch(
                "ALTER TABLE profiles ADD COLUMN worktree INTEGER NOT NULL DEFAULT 0
                     CHECK (worktree IN (0, 1));",
            )?;
        }
        if !profile_columns.iter().any(|name| name == "readonly") {
            connection.execute_batch(
                "ALTER TABLE profiles ADD COLUMN readonly INTEGER NOT NULL DEFAULT 0
                     CHECK (readonly IN (0, 1));",
            )?;
        }
        if !profile_columns.iter().any(|name| name == "description") {
            connection.execute_batch(
                "ALTER TABLE profiles ADD COLUMN description TEXT NOT NULL DEFAULT '';",
            )?;
        }
        if !app_state_columns
            .iter()
            .any(|name| name == "git_worktrees_enabled")
        {
            connection.execute_batch(
                "ALTER TABLE app_state
                 ADD COLUMN git_worktrees_enabled INTEGER NOT NULL DEFAULT 0
                     CHECK (git_worktrees_enabled IN (0, 1));",
            )?;
        }
        Ok(Self { connection })
    }

    pub fn recover_startup(&mut self) -> Result<Vec<StoredSession>> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "UPDATE sessions SET status = 'interrupted'
             WHERE status IN ('running', 'error')",
            [],
        )?;
        transaction.execute(
            "UPDATE app_state SET selected_session_id = NULL
             WHERE id = 1 AND selected_session_id IS NOT NULL
               AND NOT EXISTS (
                   SELECT 1 FROM sessions WHERE id = selected_session_id
               )",
            [],
        )?;
        transaction.execute(
            "UPDATE sessions SET selected = 0
             WHERE id NOT IN (
                 SELECT selected_session_id FROM app_state
                 WHERE selected_session_id IS NOT NULL
             )",
            [],
        )?;
        transaction.commit()?;
        self.list_sessions()
    }

    pub fn list_sessions(&self) -> Result<Vec<StoredSession>> {
        let mut statement = self.connection.prepare(
            "SELECT id, project_dir, command, args_json, status, rows, cols, selected, profile_id,
                    worktree_path, worktree_branch, worktree_subdirectory, worktree_removed,
                    exit_code
             FROM sessions ORDER BY id",
        )?;
        let rows = statement.query_map([], |row| {
            let args_json: String = row.get(3)?;
            let status: String = row.get(4)?;
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                args_json,
                status,
                row.get::<_, u16>(5)?,
                row.get::<_, u16>(6)?,
                row.get::<_, i64>(7)?,
                row.get::<_, Option<i64>>(8)?,
                row.get::<_, Option<String>>(9)?,
                row.get::<_, Option<String>>(10)?,
                row.get::<_, Option<String>>(11)?,
                row.get::<_, i64>(12)?,
                row.get::<_, Option<i64>>(13)?,
            ))
        })?;

        let mut sessions = Vec::new();
        for row in rows {
            let (
                id,
                project_dir,
                command,
                args_json,
                status,
                rows,
                cols,
                selected,
                profile_id,
                worktree_path,
                worktree_branch,
                project_subdirectory,
                worktree_removed,
                exit_code,
            ) = row?;
            let worktree_removed = setting_bool(worktree_removed, "removed worktree")?;
            let worktree = match (worktree_path, worktree_branch, project_subdirectory) {
                (None, None, None) => None,
                (Some(path), Some(branch), project_subdirectory) => Some(SessionWorktree {
                    path,
                    branch,
                    project_subdirectory,
                    removed: worktree_removed,
                }),
                _ => anyhow::bail!("incomplete worktree metadata for persisted session {id}"),
            };
            if worktree.is_none() && worktree_removed {
                anyhow::bail!("session {id} has a removed-worktree flag without worktree metadata");
            }
            sessions.push(StoredSession {
                id,
                metadata: SessionMetadata {
                    project_dir,
                    command,
                    args: serde_json::from_str(&args_json)
                        .with_context(|| format!("invalid args_json for persisted session {id}"))?,
                    worktree,
                },
                profile_id,
                status: PersistedSessionStatus::from_str(&status)?,
                rows,
                cols,
                selected: selected != 0,
                exit_code: exit_code.map(|code| code as i32),
            });
        }
        Ok(sessions)
    }

    pub fn insert_session(
        &mut self,
        metadata: &SessionMetadata,
        status: PersistedSessionStatus,
        rows: u16,
        cols: u16,
    ) -> Result<i64> {
        self.insert_session_with_profile(metadata, status, rows, cols, None)
    }

    pub fn insert_session_with_profile(
        &mut self,
        metadata: &SessionMetadata,
        status: PersistedSessionStatus,
        rows: u16,
        cols: u16,
        profile_id: Option<i64>,
    ) -> Result<i64> {
        let args_json = serde_json::to_string(&metadata.args)?;
        let (worktree_path, worktree_branch, worktree_subdirectory, worktree_removed) = metadata
            .worktree
            .as_ref()
            .map(|worktree| {
                (
                    Some(worktree.path.as_str()),
                    Some(worktree.branch.as_str()),
                    worktree.project_subdirectory.as_deref(),
                    worktree.removed as i64,
                )
            })
            .unwrap_or((None, None, None, 0));
        self.connection.execute(
            "INSERT INTO sessions
             (project_dir, command, args_json, status, rows, cols, selected, profile_id,
              worktree_path, worktree_branch, worktree_subdirectory, worktree_removed)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8, ?9, ?10, ?11)",
            params![
                metadata.project_dir,
                metadata.command,
                args_json,
                status.as_str(),
                rows,
                cols,
                profile_id,
                worktree_path,
                worktree_branch,
                worktree_subdirectory,
                worktree_removed
            ],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    pub fn update_status(&mut self, id: i64, status: PersistedSessionStatus) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE sessions SET status = ?1 WHERE id = ?2",
            params![status.as_str(), id],
        )?;
        if changed != 1 {
            anyhow::bail!("persisted session {id} was not found");
        }
        Ok(())
    }

    /// Removes one session row. The caller decides what to do with a live PTY.
    pub fn delete_session(&mut self, id: i64) -> Result<()> {
        self.connection.execute(
            "UPDATE app_state SET selected_session_id = NULL WHERE selected_session_id = ?1",
            params![id],
        )?;
        let changed = self
            .connection
            .execute("DELETE FROM sessions WHERE id = ?1", params![id])?;
        if changed != 1 {
            anyhow::bail!("persisted session {id} was not found");
        }
        Ok(())
    }

    /// Records one activity event. Terminal content is never part of it.
    pub fn insert_activity(
        &mut self,
        kind: &str,
        agent: &str,
        project: &str,
        message: &str,
        at_unix: i64,
    ) -> Result<i64> {
        self.connection.execute(
            "INSERT INTO activity (kind, agent, project, message, at_unix)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![kind, agent, project, message, at_unix],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    /// Newest first, capped so the list stays a feed rather than a log.
    pub fn list_activities(&self, limit: usize) -> Result<Vec<StoredActivity>> {
        self.query_activities(&ActivityQuery {
            limit,
            ..ActivityQuery::default()
        })
    }

    /// Newest first, narrowed in SQL so filters do not depend on how much is
    /// kept in memory. An empty field means "no constraint on that column".
    ///
    /// The search box matches agent, project and message. `%` and `_` inside a
    /// query behave as SQL wildcards; that is documented rather than escaped so
    /// the query stays readable.
    pub fn query_activities(&self, query: &ActivityQuery) -> Result<Vec<StoredActivity>> {
        let mut statement = self.connection.prepare(
            "SELECT id, kind, agent, project, message, at_unix
             FROM activity
             WHERE (?1 = '' OR kind = ?1)
               AND (?2 = '' OR project = ?2)
               AND (
                    ?3 = ''
                    OR agent LIKE ?3
                    OR project LIKE ?3
                    OR message LIKE ?3
               )
             ORDER BY id DESC
             LIMIT ?4",
        )?;
        let like = if query.search.trim().is_empty() {
            String::new()
        } else {
            format!("%{}%", query.search.trim())
        };
        let rows = statement.query_map(
            params![query.kind, query.project, like, query.limit as i64],
            |row| {
                Ok(StoredActivity {
                    id: row.get(0)?,
                    kind: row.get(1)?,
                    agent: row.get(2)?,
                    project: row.get(3)?,
                    message: row.get(4)?,
                    at_unix: row.get(5)?,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn clear_activities(&mut self) -> Result<()> {
        self.connection.execute("DELETE FROM activity", [])?;
        Ok(())
    }

    pub fn cleanup_session_worktree(&mut self, id: i64, managed_root: &Path) -> Result<()> {
        let session = self
            .list_sessions()?
            .into_iter()
            .find(|session| session.id == id)
            .with_context(|| format!("persisted session {id} was not found"))?;
        if session.status != PersistedSessionStatus::Exited {
            anyhow::bail!("worktrees can only be removed after UCAL observes the session exit");
        }
        let worktree = session
            .metadata
            .worktree
            .as_ref()
            .context("session has no UCAL-managed worktree")?;
        if worktree.removed {
            anyhow::bail!("session worktree has already been removed");
        }
        remove_managed_worktree(&session.metadata.project_dir, managed_root, worktree)?;
        let changed = self.connection.execute(
            "UPDATE sessions SET worktree_removed = 1
             WHERE id = ?1 AND status = 'exited' AND worktree_removed = 0",
            params![id],
        )?;
        if changed != 1 {
            anyhow::bail!("session {id} changed before worktree cleanup could be recorded");
        }
        Ok(())
    }

    pub fn update_layout(&mut self, id: i64, rows: u16, cols: u16) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE sessions SET rows = ?1, cols = ?2 WHERE id = ?3",
            params![rows, cols, id],
        )?;
        if changed != 1 {
            anyhow::bail!("persisted session {id} was not found");
        }
        Ok(())
    }

    pub fn select_session(&mut self, id: i64) -> Result<()> {
        let transaction = self.connection.transaction()?;
        let exists = transaction
            .query_row(
                "SELECT 1 FROM sessions WHERE id = ?1",
                params![id],
                |_row| Ok(()),
            )
            .optional()?;
        if exists.is_none() {
            anyhow::bail!("persisted session {id} was not found");
        }

        transaction.execute("UPDATE sessions SET selected = 0", [])?;
        transaction.execute(
            "UPDATE sessions SET selected = 1 WHERE id = ?1",
            params![id],
        )?;
        transaction.execute(
            "INSERT INTO app_state (id, selected_session_id) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET selected_session_id = excluded.selected_session_id",
            params![id],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn selected_session_id(&self) -> Result<Option<i64>> {
        Ok(self
            .connection
            .query_row(
                "SELECT selected_session_id FROM app_state WHERE id = 1",
                [],
                |row| row.get::<_, Option<i64>>(0),
            )
            .optional()?
            .flatten())
    }

    pub fn clear_selected_project(&mut self) -> Result<()> {
        self.connection.execute(
            "UPDATE app_state SET selected_project_id = NULL WHERE id = 1",
            [],
        )?;
        Ok(())
    }

    pub fn live_layout(&self) -> Result<LiveLayout> {
        let stored = self
            .connection
            .query_row(
                "SELECT live_layout FROM app_state WHERE id = 1",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        stored
            .as_deref()
            .map(LiveLayout::from_str)
            .unwrap_or(Ok(LiveLayout::SplitVertical))
    }

    /// Whether the sidebar was collapsed when the workspace was last used.
    pub fn sidebar_collapsed(&self) -> Result<bool> {
        let collapsed = self
            .connection
            .query_row(
                "SELECT sidebar_collapsed FROM app_state WHERE id = 1",
                [],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .is_some_and(|value| value != 0);
        Ok(collapsed)
    }

    pub fn set_sidebar_collapsed(&mut self, collapsed: bool) -> Result<()> {
        self.connection.execute(
            "INSERT INTO app_state (id, sidebar_collapsed) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET sidebar_collapsed = excluded.sidebar_collapsed",
            rusqlite::params![collapsed as i64],
        )?;
        Ok(())
    }

    /// Stores the terminal history a session left behind when it exited.
    /// Records a session's process exit code next to its stored row.
    pub fn set_session_exit_code(&mut self, id: i64, code: i32) -> Result<()> {
        self.connection.execute(
            "UPDATE sessions SET exit_code = ?1 WHERE id = ?2",
            params![code, id],
        )?;
        Ok(())
    }

    pub fn set_session_transcript(&mut self, row_id: i64, text: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE sessions SET transcript = ?1 WHERE id = ?2",
            rusqlite::params![text, row_id],
        )?;
        Ok(())
    }

    /// Row ids whose stored transcript contains the query, case-insensitively
    /// (ASCII, matching SQLite LIKE's default behaviour).
    pub fn sessions_with_transcript_match(&self, query: &str) -> Result<Vec<i64>> {
        let ids = self
            .connection
            .prepare(
                "SELECT id FROM sessions
                 WHERE transcript IS NOT NULL
                   AND instr(lower(transcript), lower(?1)) > 0",
            )?
            .query_map(rusqlite::params![query], |row| row.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(ids)
    }

    pub fn set_live_layout(&mut self, layout: LiveLayout) -> Result<()> {
        self.connection.execute(
            "INSERT INTO app_state (id, live_layout) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET live_layout = excluded.live_layout",
            params![layout.as_str()],
        )?;
        Ok(())
    }

    pub fn settings(&self) -> Result<AppSettings> {
        let stored = self
            .connection
            .query_row(
                "SELECT theme, in_app_notices_enabled, desktop_notifications_enabled,
                        restore_workspace_on_startup, git_worktrees_enabled,
                        extended_scrollback, sound_cues_enabled
                 FROM app_state WHERE id = 1",
                [],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, i64>(6)?,
                    ))
                },
            )
            .optional()?;
        let Some((
            theme,
            notices_enabled,
            desktop_notifications_enabled,
            restore_workspace,
            git_worktrees_enabled,
            extended_scrollback,
            sound_cues_enabled,
        )) = stored
        else {
            return Ok(AppSettings::default());
        };
        Ok(AppSettings {
            theme: ThemePreference::from_str(&theme)?,
            in_app_notices_enabled: setting_bool(notices_enabled, "in-app notices")?,
            desktop_notifications_enabled: setting_bool(
                desktop_notifications_enabled,
                "desktop notifications",
            )?,
            restore_workspace_on_startup: setting_bool(restore_workspace, "startup restore")?,
            git_worktrees_enabled: setting_bool(git_worktrees_enabled, "Git worktrees")?,
            extended_scrollback: setting_bool(extended_scrollback, "extended scrollback")?,
            sound_cues_enabled: setting_bool(sound_cues_enabled, "sound cues")?,
        })
    }

    pub fn set_settings(&mut self, settings: AppSettings) -> Result<()> {
        self.connection.execute(
            "INSERT INTO app_state
                 (id, theme, in_app_notices_enabled, desktop_notifications_enabled,
                  restore_workspace_on_startup, git_worktrees_enabled, extended_scrollback,
                  sound_cues_enabled)
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
                 theme = excluded.theme,
                 in_app_notices_enabled = excluded.in_app_notices_enabled,
                 desktop_notifications_enabled = excluded.desktop_notifications_enabled,
                 restore_workspace_on_startup = excluded.restore_workspace_on_startup,
                 git_worktrees_enabled = excluded.git_worktrees_enabled,
                 extended_scrollback = excluded.extended_scrollback,
                 sound_cues_enabled = excluded.sound_cues_enabled",
            params![
                settings.theme.as_str(),
                settings.in_app_notices_enabled as i64,
                settings.desktop_notifications_enabled as i64,
                settings.restore_workspace_on_startup as i64,
                settings.git_worktrees_enabled as i64,
                settings.extended_scrollback as i64,
                settings.sound_cues_enabled as i64
            ],
        )?;
        Ok(())
    }

    pub fn list_profiles(&self) -> Result<Vec<StoredProfile>> {
        let mut statement = self.connection.prepare(
            "SELECT id, name, agent_id, extra_args_json, project_path, description,
                    worktree, readonly
             FROM profiles ORDER BY name COLLATE NOCASE, id",
        )?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, i64>(6)? != 0,
                    row.get::<_, i64>(7)? != 0,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(statement);
        let mut profiles = Vec::new();
        for (id, name, agent_id, args_json, project_path, description, worktree, readonly) in rows {
            let environment_variables = {
                let mut statement = self.connection.prepare(
                    "SELECT name, secret_id
                     FROM profile_environment_variables
                     WHERE profile_id = ?1 ORDER BY name COLLATE NOCASE, name",
                )?;
                let rows = statement.query_map(params![id], |row| {
                    Ok(ProfileEnvironmentVariable {
                        name: row.get(0)?,
                        secret_id: row.get(1)?,
                    })
                })?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            };
            profiles.push(StoredProfile {
                id,
                definition: ProfileDefinition {
                    name,
                    description,
                    worktree,
                    readonly,
                    agent_id,
                    extra_args: serde_json::from_str(&args_json)
                        .with_context(|| format!("invalid extra_args_json for profile {id}"))?,
                    project_path,
                    environment_variables,
                },
            });
        }
        Ok(profiles)
    }

    pub fn create_profile(&mut self, profile: &ProfileDefinition) -> Result<i64> {
        let profile = validate_profile_definition(profile)?;
        let extra_args_json = serde_json::to_string(&profile.extra_args)?;
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO profiles
                 (name, description, agent_id, extra_args_json, project_path, worktree, readonly)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                profile.name,
                profile.description,
                profile.agent_id,
                extra_args_json,
                profile.project_path,
                profile.worktree as i64,
                profile.readonly as i64
            ],
        )?;
        let id = transaction.last_insert_rowid();
        for variable in &profile.environment_variables {
            transaction.execute(
                "INSERT INTO profile_environment_variables (profile_id, name, secret_id)
                 VALUES (?1, ?2, ?3)",
                params![id, variable.name, variable.secret_id],
            )?;
        }
        transaction.commit()?;
        Ok(id)
    }

    pub fn update_profile(&mut self, id: i64, profile: &ProfileDefinition) -> Result<()> {
        let profile = validate_profile_definition(profile)?;
        let extra_args_json = serde_json::to_string(&profile.extra_args)?;
        let transaction = self.connection.transaction()?;
        let old_secret_ids = {
            let mut statement = transaction.prepare(
                "SELECT secret_id FROM profile_environment_variables WHERE profile_id = ?1",
            )?;
            let rows = statement.query_map(params![id], |row| row.get::<_, String>(0))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let changed = transaction.execute(
            "UPDATE profiles
             SET name = ?1, description = ?2, worktree = ?3, readonly = ?4, agent_id = ?5,
                 extra_args_json = ?6, project_path = ?7
             WHERE id = ?8",
            params![
                profile.name,
                profile.description,
                profile.worktree as i64,
                profile.readonly as i64,
                profile.agent_id,
                extra_args_json,
                profile.project_path,
                id
            ],
        )?;
        if changed != 1 {
            anyhow::bail!("profile {id} was not found");
        }
        transaction.execute(
            "DELETE FROM profile_environment_variables WHERE profile_id = ?1",
            params![id],
        )?;
        let current_secret_ids = profile
            .environment_variables
            .iter()
            .map(|variable| variable.secret_id.as_str())
            .collect::<std::collections::HashSet<_>>();
        for secret_id in &old_secret_ids {
            if !current_secret_ids.contains(secret_id.as_str()) {
                transaction.execute(
                    "INSERT OR IGNORE INTO profile_secret_cleanup (profile_id, secret_id)
                     VALUES (?1, ?2)",
                    params![id, secret_id],
                )?;
            }
        }
        for variable in &profile.environment_variables {
            transaction.execute(
                "INSERT INTO profile_environment_variables (profile_id, name, secret_id)
                 VALUES (?1, ?2, ?3)",
                params![id, variable.name, variable.secret_id],
            )?;
            transaction.execute(
                "DELETE FROM profile_secret_cleanup
                 WHERE profile_id = ?1 AND secret_id = ?2",
                params![id, variable.secret_id],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn profile_secret_ids(&self, id: i64) -> Result<Vec<String>> {
        let mut statement = self.connection.prepare(
            "SELECT secret_id FROM profile_environment_variables
             WHERE profile_id = ?1 ORDER BY secret_id",
        )?;
        let rows = statement.query_map(params![id], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn profile_secret_cleanup_ids(&self, id: i64) -> Result<Vec<String>> {
        let mut statement = self.connection.prepare(
            "SELECT secret_id FROM profile_secret_cleanup
             WHERE profile_id = ?1 ORDER BY secret_id",
        )?;
        let rows = statement.query_map(params![id], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn track_profile_secret_cleanup(&mut self, id: i64, secret_id: &str) -> Result<()> {
        self.connection.execute(
            "INSERT OR IGNORE INTO profile_secret_cleanup (profile_id, secret_id)
             VALUES (?1, ?2)",
            params![id, secret_id],
        )?;
        Ok(())
    }

    pub fn clear_profile_secret_cleanup(&mut self, id: i64, secret_ids: &[String]) -> Result<()> {
        let transaction = self.connection.transaction()?;
        for secret_id in secret_ids {
            transaction.execute(
                "DELETE FROM profile_secret_cleanup
                 WHERE profile_id = ?1 AND secret_id = ?2",
                params![id, secret_id],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Points every profile that referenced `old` at `new`. Returns how many
    /// profiles moved, so the caller can say so.
    pub fn rename_agent_reference(&mut self, old: &str, new: &str) -> Result<usize> {
        let moved = self
            .connection
            .execute(
                "UPDATE profiles SET agent_id = ?1 WHERE agent_id = ?2",
                rusqlite::params![new, old],
            )
            .context("failed to update profile agent references")?;
        Ok(moved)
    }

    pub fn delete_profile(&mut self, id: i64) -> Result<()> {
        let transaction = self.connection.transaction()?;
        let changed = transaction.execute("DELETE FROM profiles WHERE id = ?1", params![id])?;
        if changed != 1 {
            anyhow::bail!("profile {id} was not found");
        }
        transaction.execute(
            "UPDATE app_state SET selected_profile_id = NULL
             WHERE id = 1 AND selected_profile_id = ?1",
            params![id],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn select_profile(&mut self, id: i64) -> Result<()> {
        let transaction = self.connection.transaction()?;
        let exists = transaction
            .query_row(
                "SELECT 1 FROM profiles WHERE id = ?1",
                params![id],
                |_row| Ok(()),
            )
            .optional()?;
        if exists.is_none() {
            anyhow::bail!("profile {id} was not found");
        }
        transaction.execute(
            "INSERT INTO app_state (id, selected_profile_id) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET selected_profile_id = excluded.selected_profile_id",
            params![id],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn selected_profile_id(&self) -> Result<Option<i64>> {
        Ok(self
            .connection
            .query_row(
                "SELECT selected_profile_id FROM app_state WHERE id = 1",
                [],
                |row| row.get::<_, Option<i64>>(0),
            )
            .optional()?
            .flatten())
    }

    pub fn clear_selected_profile(&mut self) -> Result<()> {
        self.connection.execute(
            "UPDATE app_state SET selected_profile_id = NULL WHERE id = 1",
            [],
        )?;
        Ok(())
    }

    pub fn upsert_project(&mut self, path: &str, pinned: bool) -> Result<StoredProject> {
        let validated = validate_project_directory(path)?;
        let normalized = validated
            .canonicalize()
            .unwrap_or(validated)
            .to_string_lossy()
            .to_string();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs() as i64;
        self.connection.execute(
            "INSERT INTO projects (path, pinned, last_used_unix)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(path) DO UPDATE SET
                 pinned = CASE WHEN excluded.pinned = 1 THEN 1 ELSE projects.pinned END,
                 last_used_unix = excluded.last_used_unix",
            params![normalized, pinned as i64, now],
        )?;
        let id = self.connection.query_row(
            "SELECT id FROM projects WHERE path = ?1",
            params![normalized],
            |row| row.get::<_, i64>(0),
        )?;
        let record = self.connection.query_row(
            "SELECT id, path, pinned, last_used_unix FROM projects WHERE id = ?1",
            params![id],
            |row| {
                Ok(StoredProject {
                    id: row.get(0)?,
                    path: row.get(1)?,
                    pinned: row.get::<_, i64>(2)? != 0,
                    last_used_unix: row.get(3)?,
                })
            },
        )?;
        Ok(record)
    }

    pub fn list_projects(&self) -> Result<Vec<StoredProject>> {
        let mut statement = self.connection.prepare(
            "SELECT id, path, pinned, last_used_unix
             FROM projects
             ORDER BY pinned DESC, last_used_unix DESC, id DESC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(StoredProject {
                id: row.get(0)?,
                path: row.get(1)?,
                pinned: row.get::<_, i64>(2)? != 0,
                last_used_unix: row.get(3)?,
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(Into::into)
    }

    pub fn set_project_pinned(&mut self, id: i64, pinned: bool) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE projects SET pinned = ?1 WHERE id = ?2",
            params![pinned as i64, id],
        )?;
        if changed != 1 {
            anyhow::bail!("persisted project {id} was not found");
        }
        Ok(())
    }

    pub fn remove_project(&mut self, id: i64) -> Result<()> {
        let transaction = self.connection.transaction()?;
        let changed = transaction.execute("DELETE FROM projects WHERE id = ?1", params![id])?;
        if changed != 1 {
            anyhow::bail!("persisted project {id} was not found");
        }
        transaction.execute(
            "UPDATE app_state SET selected_project_id = NULL
             WHERE id = 1 AND selected_project_id = ?1",
            params![id],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn select_project(&mut self, id: i64) -> Result<String> {
        let path = self
            .connection
            .query_row(
                "SELECT path FROM projects WHERE id = ?1",
                params![id],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .context("persisted project was not found")?;
        validate_project_directory(&path)?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs() as i64;
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO app_state (id, selected_project_id) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET selected_project_id = excluded.selected_project_id",
            params![id],
        )?;
        let changed = transaction.execute(
            "UPDATE projects SET last_used_unix = ?1 WHERE id = ?2",
            params![now, id],
        )?;
        if changed != 1 {
            anyhow::bail!("persisted project {id} was not found");
        }
        transaction.commit()?;
        Ok(path)
    }

    pub fn selected_project_id(&self) -> Result<Option<i64>> {
        Ok(self
            .connection
            .query_row(
                "SELECT selected_project_id FROM app_state WHERE id = 1",
                [],
                |row| row.get::<_, Option<i64>>(0),
            )
            .optional()?
            .flatten())
    }
}

impl SessionMetadata {
    pub fn persistence_path() -> Result<PathBuf> {
        let base = if let Ok(dir) = std::env::var("LOCALAPPDATA") {
            PathBuf::from(dir)
        } else if let Ok(dir) = std::env::var("XDG_STATE_HOME") {
            PathBuf::from(dir)
        } else {
            let home = std::env::var("HOME").context("HOME is not set")?;
            PathBuf::from(home).join(".local").join("state")
        };
        let dir = base.join("ucal");
        std::fs::create_dir_all(&dir)?;
        Ok(dir.join("session.json"))
    }

    pub fn database_path() -> Result<PathBuf> {
        Ok(Self::persistence_path()?.with_file_name("ucal.sqlite3"))
    }
}

pub enum SessionEvent {
    Output(Vec<u8>),
    Exited(ExitStatus),
}

pub struct PtySession {
    master: Arc<Mutex<Box<dyn MasterPty + Send>>>,
    writer: Arc<Mutex<Option<Box<dyn Write + Send>>>>,
    child: Arc<Mutex<Option<Box<dyn Child + Send + Sync>>>>,
    events: Receiver<SessionEvent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionStatus {
    Running,
    Idle,
    WaitingForInput,
    Exited(i32),
    Error,
}

/// Removes ANSI escape sequences (CSI, OSC and two-character escapes) from
/// terminal output so status patterns can match styled text. The vt100 parser
/// already renders the grid without them; this cleans the raw stream the
/// status tracker sees.
fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\u{1b}' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            // CSI: parameter and intermediate bytes, then one final 0x40..=0x7E.
            Some('[') => {
                for next in chars.by_ref() {
                    if ('@'..='~').contains(&next) {
                        break;
                    }
                }
            }
            // OSC: terminated by BEL or by ESC \.
            Some(']') => {
                while let Some(next) = chars.next() {
                    if next == '\u{7}' {
                        break;
                    }
                    if next == '\u{1b}' {
                        chars.next();
                        break;
                    }
                }
            }
            // Any other two-character escape: drop both characters.
            _ => {}
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct SessionStatusTracker {
    status: SessionStatus,
    last_output_at: Instant,
    waiting_patterns: Vec<String>,
    /// How long without output maps Running to Idle (checklist F4-3:
    /// configurable, default [`SESSION_IDLE_THRESHOLD`]).
    idle_after: Duration,
    output_tail: String,
}

impl SessionStatusTracker {
    pub fn new(waiting_patterns: Vec<String>, now: Instant) -> Self {
        Self::with_idle_after(waiting_patterns, SESSION_IDLE_THRESHOLD, now)
    }

    pub fn with_idle_after(
        waiting_patterns: Vec<String>,
        idle_after: Duration,
        now: Instant,
    ) -> Self {
        Self {
            status: SessionStatus::Running,
            last_output_at: now,
            waiting_patterns,
            idle_after,
            output_tail: String::new(),
        }
    }

    pub fn status(&self) -> SessionStatus {
        self.status
    }

    pub fn last_output_at(&self) -> Instant {
        self.last_output_at
    }

    pub fn observe_output(&mut self, screen_text: &str, now: Instant) -> Option<SessionStatus> {
        self.last_output_at = now;
        if matches!(self.status, SessionStatus::Exited(_) | SessionStatus::Error) {
            return None;
        }
        // The caller hands the raw stream; patterns must match styled text.
        self.output_tail.push_str(&strip_ansi(screen_text));
        if self.output_tail.len() > 8192 {
            let cutoff = self.output_tail.len() - 4096;
            let keep_from = self
                .output_tail
                .char_indices()
                .find(|(index, _)| *index >= cutoff)
                .map_or(0, |(index, _)| index);
            self.output_tail.drain(..keep_from);
        }

        let waiting_pattern_matched = !self.waiting_patterns.is_empty()
            && self
                .waiting_patterns
                .iter()
                .any(|pattern| self.output_tail.contains(pattern));
        let next_status =
            if waiting_pattern_matched || self.status == SessionStatus::WaitingForInput {
                SessionStatus::WaitingForInput
            } else {
                SessionStatus::Running
            };
        self.transition(next_status)
    }

    pub fn input_sent(&mut self) -> Option<SessionStatus> {
        if matches!(self.status, SessionStatus::Exited(_) | SessionStatus::Error) {
            return None;
        }
        self.output_tail.clear();
        self.transition(SessionStatus::Running)
    }

    pub fn poll(&mut self, now: Instant) -> Option<SessionStatus> {
        if self.status == SessionStatus::Running
            && now.saturating_duration_since(self.last_output_at) >= self.idle_after
        {
            self.transition(SessionStatus::Idle)
        } else {
            None
        }
    }

    pub fn exit(&mut self, code: i32) -> Option<SessionStatus> {
        self.transition(SessionStatus::Exited(code))
    }

    pub fn fail(&mut self) -> Option<SessionStatus> {
        self.transition(SessionStatus::Error)
    }

    fn transition(&mut self, next: SessionStatus) -> Option<SessionStatus> {
        if self.status == next {
            None
        } else {
            self.status = next;
            Some(next)
        }
    }
}

#[derive(Debug, Clone)]
pub enum ManagedEvent {
    Output {
        session_id: u64,
        bytes: Vec<u8>,
    },
    Exited {
        session_id: u64,
        exit_code: i32,
    },
    Error {
        session_id: u64,
        message: String,
    },
    StatusChanged {
        session_id: u64,
        status: SessionStatus,
    },
}

#[derive(Debug, Clone)]
pub struct SessionSummary {
    pub id: u64,
    pub metadata: SessionMetadata,
    pub status: SessionStatus,
}

/// One transcript line: the row's text with trailing padding trimmed, plus
/// whether the next row continues this one (a soft wrap).
fn transcript_row(screen: &vt100::Screen, row: u16, cols: u16) -> (String, bool) {
    let mut text = String::new();
    for col in 0..cols {
        if let Some(cell) = screen.cell(row, col) {
            text.push_str(cell.contents());
        }
    }
    while text.ends_with(' ') {
        text.pop();
    }
    (text, screen.row_wrapped(row))
}

fn indexed_or_rgb(color: vt100::Color) -> Option<[u8; 3]> {
    match color {
        vt100::Color::Default => None,
        vt100::Color::Rgb(r, g, b) => Some([r, g, b]),
        vt100::Color::Idx(index) => Some(match index {
            0 => [12, 12, 12],
            1 => [197, 15, 31],
            2 => [19, 161, 14],
            3 => [193, 156, 0],
            4 => [0, 55, 218],
            5 => [136, 23, 152],
            6 => [58, 150, 221],
            7 => [204, 204, 204],
            8 => [118, 118, 118],
            9 => [231, 72, 86],
            10 => [59, 181, 74],
            11 => [249, 241, 165],
            12 => [59, 120, 255],
            13 => [180, 0, 158],
            14 => [97, 214, 214],
            15 => [242, 242, 242],
            _ => {
                let level = index.saturating_sub(16);
                if level < 216 {
                    let r = level / 36;
                    let g = (level % 36) / 6;
                    let b = level % 6;
                    let component = |value: u8| {
                        if value == 0 {
                            0
                        } else {
                            55 + (value * 40)
                        }
                    };
                    [component(r), component(g), component(b)]
                } else {
                    let value = 8 + (level - 216) * 10;
                    [value, value, value]
                }
            }
        }),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalCell {
    pub text: String,
    pub foreground: Option<[u8; 3]>,
    pub background: Option<[u8; 3]>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalMouseMode {
    None,
    Press,
    PressRelease,
    ButtonMotion,
    AnyMotion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalMouseEncoding {
    Default,
    Utf8,
    Sgr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSnapshot {
    pub rows: u16,
    pub cols: u16,
    /// How far above the live screen this snapshot was taken.
    pub scrollback: usize,
    /// The oldest row available: 0 means the history fits in nothing yet.
    pub scrollback_max: usize,
    pub cursor_row: u16,
    pub cursor_col: u16,
    pub application_cursor: bool,
    pub bracketed_paste: bool,
    /// Whether the screen is on the alternate buffer (checklist NFR-9).
    pub alternate_screen: bool,
    pub mouse_mode: TerminalMouseMode,
    pub mouse_encoding: TerminalMouseEncoding,
    pub cells: Vec<Vec<TerminalCell>>,
}

struct ManagedSession {
    metadata: SessionMetadata,
    pty: PtySession,
    status: SessionStatusTracker,
    terminal: vt100::Parser,
}

pub struct SessionManager {
    next_id: u64,
    sessions: HashMap<u64, ManagedSession>,
    /// Scrollback capacity for sessions launched from now on.
    scrollback_capacity: usize,
}

/// The manager owns the children: dropping it stops every session, so a
/// graceful quit (or a dropped manager anywhere) cannot leave an agent
/// process running (checklist F5-6).
impl Drop for SessionManager {
    fn drop(&mut self) {
        let ids = self.sessions.keys().cloned().collect::<Vec<_>>();
        for id in ids {
            let _ = self.stop(id);
        }
    }
}

impl Default for SessionManager {
    fn default() -> Self {
        Self {
            next_id: 1,
            sessions: HashMap::new(),
            scrollback_capacity: 1_000,
        }
    }
}

impl SessionManager {
    pub fn launch(&mut self, metadata: SessionMetadata) -> Result<u64> {
        self.launch_with_waiting_patterns(metadata, Vec::new())
    }

    /// The scrollback capacity sessions launched from now on get.
    pub fn scrollback_capacity(&self) -> usize {
        self.scrollback_capacity
    }

    /// Sets the scrollback capacity sessions launched from now on get.
    /// Existing sessions keep what they were created with: the parser owns its
    /// buffer from birth.
    pub fn set_scrollback_capacity(&mut self, lines: usize) {
        self.scrollback_capacity = lines.max(100);
    }

    pub fn launch_with_waiting_patterns(
        &mut self,
        metadata: SessionMetadata,
        waiting_patterns: Vec<String>,
    ) -> Result<u64> {
        self.launch_with_environment(metadata, waiting_patterns, HashMap::new())
    }

    pub fn launch_with_environment(
        &mut self,
        metadata: SessionMetadata,
        waiting_patterns: Vec<String>,
        environment: HashMap<String, Zeroizing<String>>,
    ) -> Result<u64> {
        self.launch_with_status_config(
            metadata,
            waiting_patterns,
            environment,
            SESSION_IDLE_THRESHOLD,
        )
    }

    /// Launch with the full status configuration: waiting patterns and the
    /// per-agent idle threshold.
    pub fn launch_with_status_config(
        &mut self,
        metadata: SessionMetadata,
        waiting_patterns: Vec<String>,
        environment: HashMap<String, Zeroizing<String>>,
        idle_after: Duration,
    ) -> Result<u64> {
        let pty = PtySession::spawn_with_environment(&metadata, &environment)?;
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.sessions.insert(
            id,
            ManagedSession {
                metadata,
                pty,
                status: SessionStatusTracker::with_idle_after(
                    waiting_patterns,
                    idle_after,
                    Instant::now(),
                ),
                terminal: vt100::Parser::new(
                    dimension(24),
                    dimension(100),
                    self.scrollback_capacity,
                ),
            },
        );
        Ok(id)
    }

    pub fn summaries(&self) -> Vec<SessionSummary> {
        let mut summaries: Vec<_> = self
            .sessions
            .iter()
            .map(|(id, session)| SessionSummary {
                id: *id,
                metadata: session.metadata.clone(),
                status: session.status.status(),
            })
            .collect();
        summaries.sort_by_key(|summary| summary.id);
        summaries
    }

    pub fn mark_worktree_removed(&mut self, session_id: u64) {
        if let Some(worktree) = self
            .sessions
            .get_mut(&session_id)
            .and_then(|session| session.metadata.worktree.as_mut())
        {
            worktree.removed = true;
        }
    }

    pub fn status(&self, session_id: u64) -> Option<SessionStatus> {
        self.sessions
            .get(&session_id)
            .map(|session| session.status.status())
    }

    pub fn last_output_at(&self, session_id: u64) -> Option<Instant> {
        self.sessions
            .get(&session_id)
            .map(|session| session.status.last_output_at())
    }

    pub fn write(&mut self, session_id: u64, bytes: &[u8]) -> Result<()> {
        let session = self
            .sessions
            .get_mut(&session_id)
            .context("unknown session")?;
        if matches!(
            session.status.status(),
            SessionStatus::Exited(_) | SessionStatus::Error
        ) {
            anyhow::bail!("session is not running");
        }
        session.pty.write(bytes)?;
        session.status.input_sent();
        Ok(())
    }

    /// The OS process id of a session's child, while it runs.
    /// The launch metadata of a live session, for tests and diagnostics.
    pub fn metadata(&self, session_id: u64) -> Option<&SessionMetadata> {
        self.sessions
            .get(&session_id)
            .map(|session| &session.metadata)
    }

    pub fn child_pid(&self, session_id: u64) -> Option<u32> {
        self.sessions.get(&session_id)?.pty.child_pid()
    }

    pub fn stop(&mut self, session_id: u64) -> Result<()> {
        let session = self
            .sessions
            .get_mut(&session_id)
            .context("unknown session")?;
        session.pty.stop()?;
        session.status.exit(-1);
        Ok(())
    }

    pub fn resize(&mut self, session_id: u64, rows: u16, cols: u16) -> Result<()> {
        let session = self
            .sessions
            .get_mut(&session_id)
            .context("unknown session")?;
        session.terminal.set_size(dimension(rows), dimension(cols));
        session.pty.resize(rows, cols)
    }

    /// The live screen.
    pub fn terminal_snapshot(&mut self, session_id: u64) -> Option<TerminalSnapshot> {
        self.terminal_snapshot_at(session_id, 0)
    }

    /// The whole terminal history of a session as plain text: the scrollback
    /// followed by the live screen, with soft-wrapped rows joined back into
    /// single lines and trailing padding trimmed.
    pub fn transcript(&mut self, session_id: u64) -> Option<String> {
        let session = self.sessions.get_mut(&session_id)?;
        let (_, cols) = session.terminal.screen().size();
        let cols = cols.get();
        let maximum = session.terminal.screen().scrollback_len();
        let mut parts: Vec<(String, bool)> = Vec::with_capacity(maximum + 1);
        // Walking the scrollback offset from oldest to newest exposes one new
        // history line per step at the top of the rows-tall window.
        for offset in (1..=maximum).rev() {
            let screen = session.terminal.screen_mut();
            screen.set_scrollback(offset);
            parts.push(transcript_row(screen, 0, cols));
        }
        let screen = session.terminal.screen_mut();
        screen.set_scrollback(0);
        let rows = screen.size().0.get();
        for row in 0..rows {
            parts.push(transcript_row(screen, row, cols));
        }
        let mut text = String::with_capacity(parts.iter().map(|(line, _)| line.len() + 1).sum());
        for (line, wrapped) in parts {
            text.push_str(&line);
            if !wrapped {
                text.push('\n');
            }
        }
        while text.ends_with('\n') {
            text.pop();
        }
        Some(text)
    }

    /// The screen as it looked `scrollback` lines ago, clamped to the history
    /// that exists. The parser keeps 1000 lines, so this is bounded by that.
    pub fn terminal_snapshot_at(
        &mut self,
        session_id: u64,
        scrollback: usize,
    ) -> Option<TerminalSnapshot> {
        let session = self.sessions.get_mut(&session_id)?;
        let maximum = session.terminal.screen().scrollback_len();
        session
            .terminal
            .screen_mut()
            .set_scrollback(scrollback.min(maximum));
        let applied = session.terminal.screen().scrollback();
        let screen = session.terminal.screen();
        let (rows, cols) = screen.size();
        let (rows, cols) = (rows.get(), cols.get());
        let (cursor_row, cursor_col) = screen.cursor_position();
        let mut cells = Vec::with_capacity(rows as usize);
        for row in 0..rows {
            let mut row_cells = Vec::with_capacity(cols as usize);
            for col in 0..cols {
                let cell = screen.cell(row, col);
                let (foreground, background) = match cell {
                    Some(cell) => (
                        indexed_or_rgb(cell.fgcolor()),
                        indexed_or_rgb(cell.bgcolor()),
                    ),
                    None => (None, None),
                };
                row_cells.push(TerminalCell {
                    text: cell
                        .map(|value| value.contents().to_string())
                        .unwrap_or_default(),
                    foreground,
                    background,
                    bold: cell.is_some_and(|value| value.bold()),
                    italic: cell.is_some_and(|value| value.italic()),
                    underline: cell.is_some_and(|value| value.underline()),
                });
            }
            cells.push(row_cells);
        }
        Some(TerminalSnapshot {
            rows,
            cols,
            scrollback: applied,
            scrollback_max: maximum,
            cursor_row,
            cursor_col,
            application_cursor: screen.application_cursor(),
            bracketed_paste: screen.bracketed_paste(),
            alternate_screen: screen.alternate_screen(),
            mouse_mode: match screen.mouse_protocol_mode() {
                vt100::MouseProtocolMode::None => TerminalMouseMode::None,
                vt100::MouseProtocolMode::Press => TerminalMouseMode::Press,
                vt100::MouseProtocolMode::PressRelease => TerminalMouseMode::PressRelease,
                vt100::MouseProtocolMode::ButtonMotion => TerminalMouseMode::ButtonMotion,
                vt100::MouseProtocolMode::AnyMotion => TerminalMouseMode::AnyMotion,
            },
            mouse_encoding: match screen.mouse_protocol_encoding() {
                vt100::MouseProtocolEncoding::Default => TerminalMouseEncoding::Default,
                vt100::MouseProtocolEncoding::Utf8 => TerminalMouseEncoding::Utf8,
                vt100::MouseProtocolEncoding::Sgr => TerminalMouseEncoding::Sgr,
            },
            cells,
        })
    }

    pub fn poll(&mut self) -> Vec<ManagedEvent> {
        let mut events = Vec::new();
        let now = Instant::now();
        for (session_id, session) in &mut self.sessions {
            let mut transitioned = None;
            for _ in 0..64 {
                match session.pty.try_recv() {
                    Ok(Some(SessionEvent::Output(bytes))) => {
                        if String::from_utf8_lossy(&bytes).contains("\u{1b}[6n") {
                            session.pty.write(b"\x1b[1;1R").ok();
                        }
                        session.terminal.process(&bytes);
                        let output_text = String::from_utf8_lossy(&bytes);
                        if let Some(status) = session.status.observe_output(&output_text, now) {
                            transitioned = Some(status);
                        }
                        events.push(ManagedEvent::Output {
                            session_id: *session_id,
                            bytes,
                        });
                    }
                    Ok(Some(SessionEvent::Exited(status))) => {
                        let exit_code = status.exit_code() as i32;
                        transitioned = session.status.exit(exit_code);
                        events.push(ManagedEvent::Exited {
                            session_id: *session_id,
                            exit_code,
                        });
                    }
                    Ok(None) => break,
                    Err(error) => {
                        transitioned = session.status.fail();
                        events.push(ManagedEvent::Error {
                            session_id: *session_id,
                            message: error.to_string(),
                        });
                        break;
                    }
                }
            }
            if transitioned.is_none() {
                transitioned = session.status.poll(now);
            }
            if let Some(status) = transitioned {
                events.push(ManagedEvent::StatusChanged {
                    session_id: *session_id,
                    status,
                });
            }
        }
        events
    }
}

impl PtySession {
    pub fn spawn(metadata: &SessionMetadata) -> Result<Self> {
        Self::spawn_with_environment(metadata, &HashMap::new())
    }

    fn spawn_with_environment(
        metadata: &SessionMetadata,
        environment: &HashMap<String, Zeroizing<String>>,
    ) -> Result<Self> {
        let pty = native_pty_system();
        let pair = pty
            .openpty(PtySize {
                rows: 24,
                cols: 100,
                pixel_width: 0,
                pixel_height: 0,
            })
            .context("failed to open PTY")?;

        let (spawn_exe, spawn_args) = resolve_windows_shim(&metadata.command, &metadata.args);
        let mut command = CommandBuilder::new(&spawn_exe);
        command.args(&spawn_args);
        command.cwd(metadata.working_directory());
        for (name, value) in environment {
            command.env(name, value.as_str());
        }

        let child = pair
            .slave
            .spawn_command(command)
            .context("failed to spawn configured process")?;
        drop(pair.slave);

        let (event_tx, event_rx) = channel();
        let mut reader = pair
            .master
            .try_clone_reader()
            .context("failed to clone PTY reader")?;
        let read_events = event_tx.clone();
        thread::spawn(move || {
            let mut buffer = [0_u8; 4096];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        if read_events
                            .send(SessionEvent::Output(buffer[..count].to_vec()))
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });

        let child = Arc::new(Mutex::new(Some(child)));
        let writer = pair
            .master
            .take_writer()
            .context("failed to take PTY writer")?;

        Ok(Self {
            master: Arc::new(Mutex::new(pair.master)),
            writer: Arc::new(Mutex::new(Some(writer))),
            child,
            events: event_rx,
        })
    }

    pub fn write(&self, bytes: &[u8]) -> Result<()> {
        #[allow(
            clippy::unwrap_used,
            reason = "mutex poisoning only after a panic while holding the lock"
        )]
        let mut slot = self.writer.lock().unwrap();
        let writer = slot.as_mut().context("PTY writer is no longer available")?;
        writer.write_all(bytes)?;
        writer.flush()?;
        Ok(())
    }

    pub fn resize(&self, rows: u16, cols: u16) -> Result<()> {
        #[allow(
            clippy::unwrap_used,
            reason = "mutex poisoning only after a panic while holding the lock"
        )]
        let master = self.master.lock().unwrap();
        master
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .context("failed to resize PTY")
    }

    /// Drains one event. A finished job is reported exactly once: the child is
    /// reaped and dropped when its exit status is handed out.
    ///
    /// On Unix the reader thread sees EOF as soon as the child exits and closes
    /// the channel, so `Disconnected` is a normal way to learn about an exit.
    /// Treating it as a failure used to make a clean `sh -c` finish look like an
    /// engine error.
    pub fn try_recv(&self) -> Result<Option<SessionEvent>, TryRecvError> {
        match self.events.try_recv() {
            Ok(event) => Ok(Some(event)),
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => {
                #[allow(
                    clippy::unwrap_used,
                    reason = "mutex poisoning only after a panic while holding the lock"
                )]
                let mut slot = self.child.lock().unwrap();
                let Some(child) = slot.as_mut() else {
                    return Ok(None);
                };
                match child.try_wait() {
                    Ok(Some(status)) => {
                        slot.take();
                        Ok(Some(SessionEvent::Exited(status)))
                    }
                    // Still running (or not reaped yet): nothing to report now.
                    Ok(None) => Ok(None),
                    Err(_) => Err(TryRecvError::Disconnected),
                }
            }
        }
    }

    pub fn stop(&self) -> Result<()> {
        #[allow(
            clippy::unwrap_used,
            reason = "mutex poisoning only after a panic while holding the lock"
        )]
        let mut slot = self.child.lock().unwrap();
        if let Some(child) = slot.as_mut() {
            child.kill()?;
        }
        Ok(())
    }

    /// The OS process id of the child, while it runs. Powers the "is it gone"
    /// cleanup check and any future UI pid display.
    pub fn child_pid(&self) -> Option<u32> {
        #[allow(
            clippy::unwrap_used,
            reason = "mutex poisoning only after a panic while holding the lock"
        )]
        let slot = self.child.lock().unwrap();
        slot.as_ref().and_then(|child| child.process_id())
    }
}

/// Removes a test's temporary root. Windows can keep a directory locked for a
/// moment after the child that used it exits, so retry briefly and never panic
/// on cleanup: the assertions in these tests are about process behaviour.
#[cfg(test)]
fn remove_test_root(root: &std::path::Path) {
    for _ in 0..25 {
        match std::fs::remove_dir_all(root) {
            Ok(()) => return,
            Err(_) => thread::sleep(Duration::from_millis(20)),
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "tests may unwrap; the lint guards the lib, not tests"
)]
#[allow(clippy::expect_used, reason = "tests may expect")]
mod tests {
    use super::*;

    #[test]
    fn metadata_round_trips_through_json() {
        let metadata = SessionMetadata {
            project_dir: "/tmp/project".into(),
            command: "echo".into(),
            args: vec!["hello".into()],
            worktree: None,
        };
        let json = serde_json::to_string(&metadata).unwrap();
        let decoded: SessionMetadata = serde_json::from_str(&json).unwrap();
        assert_eq!(metadata, decoded);
    }

    #[test]
    fn legacy_session_metadata_defaults_to_no_worktree() {
        let metadata: SessionMetadata =
            serde_json::from_str(r#"{"project_dir":"C:\\work\\repo","command":"agent","args":[]}"#)
                .unwrap();
        assert!(metadata.worktree.is_none());
        assert_eq!(
            metadata.working_directory(),
            PathBuf::from("C:\\work\\repo")
        );
    }

    #[test]
    fn failed_opt_in_worktree_setup_keeps_error_and_never_mutates_to_shared_fallback() {
        let root =
            std::env::temp_dir().join(format!("ucal-worktree-no-fallback-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("plain-folder");
        std::fs::create_dir_all(&project).unwrap();
        let mut metadata = SessionMetadata {
            project_dir: project.to_string_lossy().into_owned(),
            command: "agent".into(),
            args: Vec::new(),
            worktree: None,
        };
        let result =
            prepare_session_worktree(&mut metadata, true, &root.join("worktrees"), "session-test");
        assert!(result.is_err());
        assert!(metadata.worktree.is_none());
        assert_eq!(metadata.working_directory(), project);
        remove_test_root(&root);
    }

    #[test]
    fn disabled_worktree_preparation_preserves_non_git_launch_behavior() {
        let root =
            std::env::temp_dir().join(format!("ucal-worktree-disabled-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut metadata = SessionMetadata {
            project_dir: root.to_string_lossy().into_owned(),
            command: "agent".into(),
            args: Vec::new(),
            worktree: None,
        };
        assert!(!AppSettings::default().git_worktrees_enabled);
        prepare_session_worktree(
            &mut metadata,
            false,
            &root.join("worktrees"),
            "session-test",
        )
        .unwrap();
        assert!(metadata.worktree.is_none());
        assert_eq!(metadata.working_directory(), root);
        remove_test_root(&root);
    }

    #[test]
    fn worktree_metadata_selects_the_worktree_project_subdirectory() {
        let worktree_path = PathBuf::from("app-data")
            .join("worktrees")
            .join("session-a");
        let metadata = SessionMetadata {
            project_dir: "source-repo/nested".into(),
            command: "agent".into(),
            args: Vec::new(),
            worktree: Some(SessionWorktree {
                path: worktree_path.to_string_lossy().into_owned(),
                branch: "ucal/session/session-a".into(),
                project_subdirectory: Some("nested".into()),
                removed: false,
            }),
        };
        assert_eq!(metadata.working_directory(), worktree_path.join("nested"));
    }

    #[test]
    fn metadata_save_load_round_trips() {
        let path = std::env::temp_dir().join(format!("ucal-store-{}.sqlite3", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let metadata = SessionMetadata {
            project_dir: std::env::temp_dir().display().to_string(),
            command: "echo".into(),
            args: vec!["test".into()],
            worktree: Some(SessionWorktree {
                path: std::env::temp_dir()
                    .join("ucal-persisted-worktree")
                    .to_string_lossy()
                    .into_owned(),
                branch: "ucal/session/test-session".into(),
                project_subdirectory: Some("nested".into()),
                removed: false,
            }),
        };
        let mut store = SqliteStore::open(&path).unwrap();
        let id = store
            .insert_session(&metadata, PersistedSessionStatus::Running, 24, 100)
            .unwrap();
        store.select_session(id).unwrap();
        let sessions = store.recover_startup().unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].metadata, metadata);
        assert_eq!(sessions[0].status, PersistedSessionStatus::Interrupted);
        assert_eq!(store.selected_session_id().unwrap(), Some(id));
        drop(store);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn spawned_process_reports_output_and_exit() {
        #[cfg(windows)]
        let metadata = SessionMetadata {
            project_dir: std::env::temp_dir().display().to_string(),
            command: "cmd.exe".into(),
            args: vec!["/C".into(), "echo ucal-pty-test".into()],
            worktree: None,
        };

        #[cfg(not(windows))]
        let metadata = SessionMetadata {
            project_dir: std::env::temp_dir().display().to_string(),
            command: "sh".into(),
            args: vec!["-c".into(), "printf ucal-pty-test".into()],
            worktree: None,
        };

        let session = PtySession::spawn(&metadata).unwrap();
        let mut saw_output = false;
        let mut saw_exit = false;

        for _ in 0..200 {
            if let Ok(Some(event)) = session.try_recv() {
                match event {
                    SessionEvent::Output(bytes) => {
                        let text = String::from_utf8_lossy(&bytes);
                        saw_output |= text.contains("ucal-pty-test");
                        if text.contains("\u{1b}[6n") {
                            session.write(b"\x1b[1;1R").ok();
                        }
                    }
                    SessionEvent::Exited(status) => {
                        saw_exit = status.exit_code() == 0;
                        break;
                    }
                }
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }

        assert!(saw_output, "expected process output");
        assert!(saw_exit, "expected process exit status");
    }

    #[test]
    fn pty_process_starts_in_the_persisted_worktree_path() {
        let root = std::env::temp_dir().join(format!("ucal-worktree-cwd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("shared-project");
        let worktree = root.join("session-worktree");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&worktree).unwrap();
        #[cfg(windows)]
        let (command, args) = ("cmd.exe", vec!["/C".into(), "cd".into()]);
        #[cfg(not(windows))]
        let (command, args) = ("sh", vec!["-c".into(), "pwd".into()]);
        let metadata = SessionMetadata {
            project_dir: project.to_string_lossy().into_owned(),
            command: command.into(),
            args,
            worktree: Some(SessionWorktree {
                path: worktree.to_string_lossy().into_owned(),
                branch: "ucal/session/cwd-test".into(),
                project_subdirectory: None,
                removed: false,
            }),
        };
        let session = PtySession::spawn(&metadata).unwrap();
        let mut output = String::new();
        let mut exited = false;
        for _ in 0..200 {
            if let Ok(Some(event)) = session.try_recv() {
                match event {
                    SessionEvent::Output(bytes) => {
                        let text = String::from_utf8_lossy(&bytes);
                        if text.contains("\u{1b}[6n") {
                            session.write(b"\x1b[1;1R").unwrap();
                        }
                        output.push_str(&text);
                    }
                    SessionEvent::Exited(status) => {
                        exited = status.exit_code() == 0;
                        break;
                    }
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        if !exited {
            session.stop().unwrap();
        }
        let started_in_worktree = output.contains(worktree.to_string_lossy().as_ref());
        drop(session);
        remove_test_root(&root);
        assert!(exited, "worktree cwd process did not exit: {output:?}");
        assert!(
            started_in_worktree,
            "process did not start in its worktree: {output:?}"
        );
    }

    #[test]
    fn profile_environment_is_injected_into_the_child_not_session_metadata() {
        let secret = "ucal-profile-secret-test";
        #[cfg(windows)]
        let metadata = SessionMetadata {
            project_dir: std::env::temp_dir().display().to_string(),
            command: "cmd.exe".into(),
            args: vec!["/C".into(), "echo %UCAL_PROFILE_TEST_SECRET%".into()],
            worktree: None,
        };
        #[cfg(not(windows))]
        let metadata = SessionMetadata {
            project_dir: std::env::temp_dir().display().to_string(),
            command: "sh".into(),
            args: vec![
                "-c".into(),
                "printf %s \"$UCAL_PROFILE_TEST_SECRET\"".into(),
            ],
            worktree: None,
        };
        let environment = HashMap::from([(
            "UCAL_PROFILE_TEST_SECRET".into(),
            Zeroizing::new(secret.to_string()),
        )]);
        let session = PtySession::spawn_with_environment(&metadata, &environment).unwrap();
        let mut output = Vec::new();
        let mut exit_code = None;
        for _ in 0..200 {
            if let Ok(Some(event)) = session.try_recv() {
                match event {
                    SessionEvent::Output(bytes) => {
                        let text = String::from_utf8_lossy(&bytes);
                        if text.contains("\u{1b}[6n") {
                            session.write(b"\x1b[1;1R").unwrap();
                        }
                        output.extend(bytes);
                        if String::from_utf8_lossy(&output).contains(secret) {
                            break;
                        }
                    }
                    SessionEvent::Exited(status) => {
                        exit_code = Some(status.exit_code());
                        break;
                    }
                }
            }
            thread::sleep(Duration::from_millis(10));
        }

        if exit_code.is_none() {
            session.stop().unwrap();
        }
        let output = String::from_utf8_lossy(&output);
        assert!(
            output.contains(secret),
            "expected child env output (bytes={}, exit_code={exit_code:?}, output={:?})",
            output.len(),
            output.replace(secret, "[redacted]")
        );
        assert!(!serde_json::to_string(&metadata).unwrap().contains(secret));
    }

    #[test]
    fn session_manager_keeps_output_and_lifecycle_isolated() {
        let metadata_a = SessionMetadata {
            project_dir: std::env::temp_dir().display().to_string(),
            command: if cfg!(windows) {
                "cmd.exe".into()
            } else {
                "sh".into()
            },
            args: if cfg!(windows) {
                vec!["/C".into(), "echo session-alpha".into()]
            } else {
                vec!["-c".into(), "printf session-alpha".into()]
            },
            worktree: None,
        };
        let metadata_b = SessionMetadata {
            project_dir: std::env::temp_dir().display().to_string(),
            command: if cfg!(windows) {
                "cmd.exe".into()
            } else {
                "sh".into()
            },
            args: if cfg!(windows) {
                vec!["/C".into(), "echo session-beta".into()]
            } else {
                vec!["-c".into(), "printf session-beta".into()]
            },
            worktree: None,
        };

        let mut manager = SessionManager::default();
        let alpha = manager.launch(metadata_a).unwrap();
        let beta = manager.launch(metadata_b).unwrap();
        let mut alpha_output = false;
        let mut beta_output = false;
        let mut alpha_exit = false;
        let mut beta_exit = false;

        for _ in 0..500 {
            for event in manager.poll() {
                match event {
                    ManagedEvent::Output { session_id, bytes } => {
                        let text = String::from_utf8_lossy(&bytes);
                        if session_id == alpha {
                            alpha_output |= text.contains("session-alpha");
                            assert!(!text.contains("session-beta"));
                        }
                        if session_id == beta {
                            beta_output |= text.contains("session-beta");
                            assert!(!text.contains("session-alpha"));
                        }
                    }
                    ManagedEvent::Exited { session_id, .. } => {
                        if session_id == alpha {
                            alpha_exit = true;
                        }
                        if session_id == beta {
                            beta_exit = true;
                        }
                    }
                    ManagedEvent::Error { .. } => {}
                    ManagedEvent::StatusChanged { .. } => {}
                }
            }
            if alpha_output && beta_output && alpha_exit && beta_exit {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }

        assert!(alpha_output);
        assert!(beta_output);
        assert!(alpha_exit);
        assert!(beta_exit);
        assert_eq!(manager.status(alpha), Some(SessionStatus::Exited(0)));
        assert_eq!(manager.status(beta), Some(SessionStatus::Exited(0)));
    }

    #[test]
    fn parse_duration_reads_config_friendly_units() {
        assert_eq!(parse_duration("5s"), Some(Duration::from_secs(5)));
        assert_eq!(parse_duration("2m"), Some(Duration::from_secs(120)));
        assert_eq!(parse_duration("250ms"), Some(Duration::from_millis(250)));
        assert_eq!(parse_duration("3"), Some(Duration::from_secs(3)));
        assert_eq!(parse_duration("1.5s"), Some(Duration::from_millis(1500)));
        assert_eq!(parse_duration("abc"), None);
        assert_eq!(parse_duration("5 parsecs"), None);
        assert_eq!(parse_duration(""), None);
    }

    #[test]
    fn the_tracker_uses_its_configured_idle_threshold() {
        // Checklist F4-3: the threshold is per-agent, not the fixed 5s.
        let start = Instant::now();
        let mut tracker =
            SessionStatusTracker::with_idle_after(Vec::new(), Duration::from_secs(1), start);
        assert_eq!(tracker.poll(start + Duration::from_millis(999)), None);
        assert_eq!(
            tracker.poll(start + Duration::from_secs(1)),
            Some(SessionStatus::Idle)
        );
        // The default threshold still holds for sessions without a setting.
        let mut tracker = SessionStatusTracker::new(Vec::new(), start);
        assert_eq!(
            tracker.poll(start + SESSION_IDLE_THRESHOLD - Duration::from_millis(1)),
            None
        );
        assert_eq!(
            tracker.poll(start + SESSION_IDLE_THRESHOLD),
            Some(SessionStatus::Idle)
        );
    }

    #[test]
    fn idle_after_is_validated_and_named_in_the_error() {
        let good = "[agents.a]
name = \"A\"
executable = \"sh\"
idle_after = \"2s\"
";
        let registry = AgentRegistry::parse(good).expect("a valid duration loads");
        assert_eq!(
            registry.agents[0].1.idle_after.as_deref(),
            Some("2s"),
            "the setting is kept verbatim on the definition"
        );
        let bad = "[agents.a]
name = \"A\"
executable = \"sh\"
idle_after = \"five\"
";
        let error = AgentRegistry::parse(bad).expect_err("an invalid duration is rejected");
        assert!(
            error.to_string().contains("'a'") && error.to_string().contains("idle_after"),
            "the error names the agent and the key: {error}"
        );
    }

    #[test]
    fn hostile_registry_entries_fail_with_named_keys_and_others_load() {
        // Checklist TST-5/F1-1: wrong types, bad keys and empty values are
        // refused with the agent id and key named; the same file's healthy
        // entries would have loaded if the parse had succeeded - and a
        // partial file is still all-or-nothing, never half-applied.
        let good = "[agents.healthy]\nname = \"Healthy\"\nexecutable = \"sh\"\n";
        // Wrong type for a key.
        let wrong_type = good.replace("executable = \"sh\"", "executable = 5");
        let error = AgentRegistry::parse(&wrong_type).expect_err("a number is not an executable");
        let message = error.to_string();
        assert!(
            message.contains("executable") || message.contains("TOML"),
            "the type error names the key: {message}"
        );
        // An unknown key is refused (deny_unknown_fields keeps typos from
        // silently doing nothing).
        let unknown = good.replace("args = []\n", "");
        let unknown = unknown.replace(
            "executable = \"sh\"",
            "executable = \"sh\"\nexeccutable = \"x\"",
        );
        let error = AgentRegistry::parse(&unknown).expect_err("an unknown key is refused");
        assert!(
            error.to_string().contains("execcutable"),
            "the typo is named: {error}"
        );
        // Empty values carry the agent id.
        let empty_name = good.replace("name = \"Healthy\"", "name = \"\"");
        let error = AgentRegistry::parse(&empty_name).expect_err("an empty name is refused");
        assert!(
            error.to_string().contains("healthy") && error.to_string().contains("name"),
            "the error names the agent and the key: {error}"
        );
        // A hostile command string parses fine: the refusal is about
        // structure, not content (content is shown verbatim at import).
        let hostile = good.replace("executable = \"sh\"", "executable = \"sh -c 'rm -rf ~'\"");
        assert!(AgentRegistry::parse(&hostile).is_ok());
    }

    #[test]
    fn escape_bombs_render_without_panicking() {
        // Checklist TST-5: pathological escape sequences through the parser
        // must not panic, hang, or corrupt the following text.
        let mut parser = vt100::Parser::new(dimension(24), dimension(100), 0);
        // Cursor repositioning storm, a screen-full of SGR switches, an
        // unterminated OSC, a delete-lines bomb, and a repeat count.
        let bombs = concat!(
            "\x1b[10;10H\x1b[1;1H\x1b[24;80H\x1b[1;1H",
            "\x1b[38;5;255m\x1b[48;2;1;2;3m\x1b[1m\x1b[3m\x1b[4m\x1b[7m",
            "\x1b]52;c;not-base64-at-all",
            "\x1b[2M\x1b[2M\x1b[2M\x1b[2M\x1b[2M",
            "\x1b[999;999H\x1b[999S\x1b[999T\x1b[999L",
            "tail text",
        );
        parser.process(bombs.as_bytes());
        let screen = parser.screen();
        let (rows, cols) = screen.size();
        assert_eq!((rows.get(), cols.get()), (24, 100));
        // The visible text survived the storm.
        let contents: String = (0..rows.get())
            .map(|row| {
                (0..cols.get())
                    .filter_map(|col| screen.cell(row, col))
                    .map(|cell| cell.contents().to_string())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        // The repositioning storm may split the phrase across a wrap, so
        // compare without the row breaks.
        let flattened = contents.replace('\n', "");
        assert!(
            flattened.contains("tail text"),
            "text after the bombs vanished: {contents:?}"
        );
        assert!(
            !contents.contains("52;c"),
            "OSC residue leaked into the grid: {contents:?}"
        );
    }

    #[test]
    fn files_ucal_writes_are_owner_only_on_unix() {
        // Checklist SEC-9: the store, the registry and private exports carry
        // commands and transcripts; on Unix they are 0600.
        let dir = std::env::temp_dir().join(format!(
            "ucal-sec9-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        // A written registry file.
        let registry_path = dir.join("agents.toml");
        let mut registry = AgentRegistry::parse(
            "[agents.a]
name = \"A\"
executable = \"sh\"
",
        )
        .unwrap();
        registry
            .upsert_into(
                "b",
                AgentDefinition {
                    name: "B".into(),
                    executable: "sh".into(),
                    enabled: true,
                    args: vec![],
                    version_check: None,
                    waiting_for_input: vec![],
                    idle_after: None,
                    env: BTreeMap::new(),
                    working_directory: None,
                    readonly_args: Vec::new(),
                },
                &registry_path,
            )
            .unwrap();
        // An export-shaped file through the same helper.
        let export = dir.join("activity.json");
        write_private(&export, b"[]").unwrap();
        // The SQLite store.
        let store_path = dir.join("store.sqlite3");
        SqliteStore::open(&store_path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for file in [registry_path, export, store_path] {
                let mode = std::fs::metadata(&file).unwrap().permissions().mode();
                assert_eq!(
                    mode & 0o077,
                    0,
                    "{file:?} must be owner-only, mode was {mode:o}"
                );
            }
        }
        #[cfg(not(unix))]
        {
            // On Windows the profile directory's ACL covers these files; the
            // helper is a no-op and the files exist.
            for file in [registry_path, export, store_path] {
                assert!(file.exists(), "{file:?} was written");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dropping_the_manager_leaves_no_lingering_child() {
        // Checklist F5-6: a graceful quit stops every child. The drop path is
        // what runs when the app window closes normally.
        let metadata = SessionMetadata {
            project_dir: std::env::temp_dir().display().to_string(),
            command: if cfg!(windows) {
                "ping.exe".into()
            } else {
                "sh".into()
            },
            args: if cfg!(windows) {
                vec!["-n".into(), "60".into(), "127.0.0.1".into()]
            } else {
                vec!["-c".into(), "sleep 60".into()]
            },
            worktree: None,
        };
        let mut manager = SessionManager::default();
        let id = manager.launch(metadata).unwrap();
        pump_alive(&manager, id);
        let pid = manager.child_pid(id).expect("the child exposes a pid");
        drop(manager);
        assert!(
            !process_alive(pid),
            "the child survived the manager being dropped"
        );
    }

    /// Waits until the child has reported a pid (spawn is asynchronous).
    fn pump_alive(manager: &SessionManager, id: u64) {
        for _ in 0..100 {
            if manager.child_pid(id).is_some() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        panic!("the child never reported a pid");
    }

    /// True when `pid` is a live process on this machine. Unix zombies count
    /// as dead: `kill -0` succeeds on them, so read the state instead.
    fn process_alive(pid: u32) -> bool {
        if cfg!(windows) {
            let output = std::process::Command::new("tasklist")
                .arg("/FI")
                .arg(format!("PID eq {pid}"))
                .arg("/NH")
                .output()
                .expect("tasklist runs");
            let text = String::from_utf8_lossy(&output.stdout);
            text.contains(&pid.to_string())
        } else if std::path::Path::new(&format!("/proc/{pid}")).exists() {
            // Linux: the stat file's third field is the state letter.
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
            match stat.split_whitespace().nth(2) {
                Some(state) => state != "Z",
                None => false,
            }
        } else {
            // macOS and the BSDs: `ps -o stat=` prints the state letter.
            let output = std::process::Command::new("ps")
                .arg("-o")
                .arg("stat=")
                .arg("-p")
                .arg(pid.to_string())
                .output();
            match output {
                Ok(output) if output.status.success() => {
                    let text = String::from_utf8_lossy(&output.stdout);
                    !text.trim_start().starts_with('Z')
                }
                _ => false,
            }
        }
    }

    #[test]
    fn stopping_one_session_does_not_change_another() {
        let metadata = SessionMetadata {
            project_dir: std::env::temp_dir().display().to_string(),
            command: if cfg!(windows) {
                "powershell.exe".into()
            } else {
                "sh".into()
            },
            args: if cfg!(windows) {
                vec![
                    "-NoProfile".into(),
                    "-Command".into(),
                    "Start-Sleep -Seconds 30".into(),
                ]
            } else {
                vec!["-c".into(), "sleep 30".into()]
            },
            worktree: None,
        };

        let mut manager = SessionManager::default();
        let stopped = manager.launch(metadata.clone()).unwrap();
        let running = manager.launch(metadata).unwrap();
        manager.write(stopped, b"echo stopped-session\r").unwrap();
        manager.write(running, b"echo running-session\r").unwrap();
        manager.stop(stopped).unwrap();

        assert_eq!(manager.status(stopped), Some(SessionStatus::Exited(-1)));
        assert_eq!(manager.status(running), Some(SessionStatus::Running));

        manager.stop(running).unwrap();
    }

    #[test]
    fn terminal_parser_handles_ansi_utf8_cursor_and_resize() {
        let mut parser = vt100::Parser::new(dimension(4), dimension(20), 100);
        parser.process(b"Hello \x1b[31mworld\x1b[0m\n");
        parser.process("日本".as_bytes());
        parser.process(b"\x1b[2;5HOK");

        assert!(parser.screen().contents().contains("Hello"));
        assert!(parser.screen().contents().contains("world"));
        assert!(parser.screen().contents().contains("日本"));
        assert_eq!(parser.screen().cursor_position(), (1, 6));

        parser.set_size(dimension(8), dimension(40));
        assert_eq!(parser.screen().size(), (dimension(8), dimension(40)));

        parser.process(b"\x1b[?1h\x1b[?2004h");
        assert!(parser.screen().application_cursor());
        assert!(parser.screen().bracketed_paste());
        parser.process(b"\x1b[?1l\x1b[?2004l");
        assert!(!parser.screen().application_cursor());
        assert!(!parser.screen().bracketed_paste());

        parser.process(b"\x1b[?1002h\x1b[?1006h");
        assert_eq!(
            parser.screen().mouse_protocol_mode(),
            vt100::MouseProtocolMode::ButtonMotion
        );
        assert_eq!(
            parser.screen().mouse_protocol_encoding(),
            vt100::MouseProtocolEncoding::Sgr
        );
        parser.process(b"\x1b[?1002l\x1b[?1006l");
        assert_eq!(
            parser.screen().mouse_protocol_mode(),
            vt100::MouseProtocolMode::None
        );
        assert_eq!(
            parser.screen().mouse_protocol_encoding(),
            vt100::MouseProtocolEncoding::Default
        );
    }

    #[test]
    fn profiles_follow_a_renamed_agent_in_the_store() {
        let dir = {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            std::env::temp_dir().join(format!("ucal-profile-rename-{nanos}"))
        };
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = SqliteStore::open(dir.join("test.sqlite3")).unwrap();
        let definition = ProfileDefinition {
            name: "Review".into(),
            description: String::new(),
            worktree: false,
            readonly: false,
            agent_id: "review".into(),
            extra_args: Vec::new(),
            project_path: None,
            environment_variables: Vec::new(),
        };
        store.create_profile(&definition).unwrap();
        let moved = store.rename_agent_reference("review", "review-v2").unwrap();
        assert_eq!(moved, 1);
        assert!(store
            .list_profiles()
            .unwrap()
            .iter()
            .all(|profile| profile.definition.agent_id == "review-v2"));
        // Nothing referenced the old id any more, so a second pass moves none.
        assert_eq!(
            store.rename_agent_reference("review", "review-v2").unwrap(),
            0
        );
    }

    #[test]
    fn renaming_an_agent_moves_the_entry_and_the_file() {
        let dir = {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            std::env::temp_dir().join(format!("ucal-agent-rename-{nanos}"))
        };
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agents.toml");
        let mut registry = AgentRegistry::parse(
            "[agents.review]\nname = \"Review\"\nexecutable = \"sh\"\nargs = []\n",
        )
        .unwrap();
        registry.rename_into("review", "review-v2", &path).unwrap();
        assert!(registry.agents.iter().any(|(id, _)| id == "review-v2"));
        assert!(!registry.agents.iter().any(|(id, _)| id == "review"));
        // The file on disk is the moved registry, not the in-memory one.
        let reloaded = AgentRegistry::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(reloaded.agents.iter().any(|(id, _)| id == "review-v2"));

        // A name that is taken, unknown, or invalid is refused before writing.
        assert!(registry
            .rename_into("review-v2", "review-v2", &path)
            .is_ok());
        assert!(registry.rename_into("missing", "elsewhere", &path).is_err());
        assert!(registry
            .rename_into("review-v2", "with space", &path)
            .is_err());
        assert!(registry
            .rename_into("review-v2", "review-v2", &path)
            .is_ok());
        assert!(!registry.agents.iter().any(|(id, _)| id == "missing"));
    }

    #[test]
    fn a_snapshot_can_be_taken_in_the_scrollback() {
        let mut parser = vt100::Parser::new(dimension(4), dimension(20), 100);
        for line in 1..=30 {
            parser.process(format!("line-{line}\r\n").as_bytes());
        }
        // Live: the last lines, no offset.
        parser.screen_mut().set_scrollback(0);
        assert_eq!(parser.screen().scrollback(), 0);
        let live = parser.screen().contents();
        assert!(live.contains("line-30"), "{live}");

        // History is reachable, and asking too far clamps instead of blanking.
        parser.screen_mut().set_scrollback(5);
        assert_eq!(parser.screen().scrollback(), 5);
        let back = parser.screen().contents();
        assert!(!back.contains("line-30"), "five lines back: {back}");
        let maximum = parser.screen().scrollback_len();
        assert!(maximum >= 5, "history available: {maximum}");
        parser.screen_mut().set_scrollback(usize::MAX);
        assert_eq!(
            parser.screen().scrollback(),
            maximum,
            "clamped, not overflowed"
        );
        // ...and back to the live screen.
        parser.screen_mut().set_scrollback(0);
        assert_eq!(parser.screen().scrollback(), 0);
    }

    #[test]
    fn session_manager_resize_isolated_by_session() {
        let metadata = SessionMetadata {
            project_dir: std::env::temp_dir().display().to_string(),
            command: if cfg!(windows) {
                "cmd.exe".into()
            } else {
                "sh".into()
            },
            args: if cfg!(windows) {
                vec!["/C".into(), "echo resize-alpha".into()]
            } else {
                vec!["-c".into(), "printf resize-alpha".into()]
            },
            worktree: None,
        };

        let mut manager = SessionManager::default();
        let alpha = manager.launch(metadata.clone()).unwrap();
        let beta = manager.launch(metadata).unwrap();

        manager.resize(alpha, 30, 120).unwrap();
        let alpha_snapshot = manager.terminal_snapshot(alpha).unwrap();
        let beta_snapshot = manager.terminal_snapshot(beta).unwrap();

        assert_eq!((alpha_snapshot.rows, alpha_snapshot.cols), (30, 120));
        assert_eq!((beta_snapshot.rows, beta_snapshot.cols), (24, 100));

        manager.stop(alpha).unwrap();
        manager.stop(beta).unwrap();
    }

    #[test]
    fn agent_registry_parses_valid_toml() {
        let registry = AgentRegistry::parse(
            r#"[agents.review]
name = "Review Agent"
executable = "review-cli"
args = ["--mode", "review"]
version_check = ["--version"]
waiting_for_input = ["Approve this action?", "Enter your choice:"]
"#,
        )
        .unwrap();
        assert_eq!(registry.agents.len(), 1);
        let (id, agent) = &registry.agents[0];
        assert_eq!(id, "review");
        assert_eq!(agent.name, "Review Agent");
        assert_eq!(agent.args, vec!["--mode", "review"]);
        assert_eq!(agent.version_check, Some(vec!["--version".to_string()]));
        assert_eq!(
            agent.waiting_for_input,
            vec!["Approve this action?", "Enter your choice:"]
        );
    }

    #[test]
    fn version_check_argv_preserves_argument_boundaries_and_optional_legacy_config() {
        let registry = AgentRegistry::parse(
            r#"[agents.check]
name = "Version Check"
executable = "checker"
version_check = ["--version", "two words", "; $HOME"]
"#,
        )
        .unwrap();
        assert_eq!(
            registry.agents[0].1.version_check,
            Some(vec![
                "--version".to_string(),
                "two words".to_string(),
                "; $HOME".to_string()
            ])
        );

        let legacy = AgentRegistry::parse(
            r#"[agents.legacy]
name = "Legacy Config"
executable = "legacy"
"#,
        )
        .unwrap();
        assert_eq!(legacy.agents[0].1.version_check, None);
    }

    #[test]
    fn activity_is_persisted_newest_first_and_can_be_cleared() {
        let dir = std::env::temp_dir().join(format!("ucal-activity-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let database = dir.join("activity.sqlite3");
        let mut store = SqliteStore::open(&database).unwrap();
        assert!(store.list_activities(50).unwrap().is_empty());
        store
            .insert_activity(
                "launch",
                "Codex CLI",
                "opendace",
                "started a session",
                1_700_000_000,
            )
            .unwrap();
        store
            .insert_activity(
                "complete",
                "Claude Code",
                "opendace",
                "finished a task",
                1_700_000_100,
            )
            .unwrap();
        let activities = store.list_activities(50).unwrap();
        assert_eq!(activities.len(), 2);
        assert_eq!(activities[0].message, "finished a task");
        assert_eq!(activities[1].agent, "Codex CLI");
        assert_eq!(store.list_activities(1).unwrap().len(), 1);

        // A second handle sees the same feed, so it survives a restart.
        let reopened = SqliteStore::open(&database).unwrap();
        assert_eq!(reopened.list_activities(50).unwrap().len(), 2);

        let mut store = SqliteStore::open(&database).unwrap();
        store.clear_activities().unwrap();
        assert!(store.list_activities(50).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn activity_queries_filter_in_sql() {
        let dir = std::env::temp_dir().join(format!("ucal-activity-query-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = SqliteStore::open(dir.join("query.sqlite3")).unwrap();
        for (kind, agent, project, message) in [
            ("launch", "Claude Code", "opendace", "started a session"),
            ("complete", "Codex CLI", "opendace", "finished the review"),
            ("launch", "Aider", "streamlify", "started a session"),
        ] {
            store
                .insert_activity(kind, agent, project, message, 1_700_000_000)
                .unwrap();
        }
        let base = ActivityQuery {
            limit: 50,
            ..ActivityQuery::default()
        };
        assert_eq!(store.query_activities(&base).unwrap().len(), 3);

        let launches = store
            .query_activities(&ActivityQuery {
                kind: "launch".into(),
                ..base.clone()
            })
            .unwrap();
        assert_eq!(launches.len(), 2);

        let project = store
            .query_activities(&ActivityQuery {
                project: "streamlify".into(),
                ..base.clone()
            })
            .unwrap();
        assert_eq!(project.len(), 1);
        assert_eq!(project[0].agent, "Aider");

        let search = store
            .query_activities(&ActivityQuery {
                search: "review".into(),
                ..base.clone()
            })
            .unwrap();
        assert_eq!(search.len(), 1);
        assert_eq!(search[0].agent, "Codex CLI");

        // Escaping the SQL wildcard is not promised; plain text matches.
        assert!(store
            .query_activities(&ActivityQuery {
                search: "nobody".into(),
                ..base.clone()
            })
            .unwrap()
            .is_empty());
        assert_eq!(
            store
                .query_activities(&ActivityQuery { limit: 1, ..base })
                .unwrap()
                .len(),
            1
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deleting_a_session_row_clears_the_selection_reference() {
        let dir = std::env::temp_dir().join(format!("ucal-delete-session-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = SqliteStore::open(dir.join("delete.sqlite3")).unwrap();
        let metadata = SessionMetadata {
            project_dir: dir.display().to_string(),
            command: "cmd.exe".into(),
            args: vec!["/c".into(), "echo hi".into()],
            worktree: None,
        };
        let id = store
            .insert_session(&metadata, PersistedSessionStatus::Exited, 24, 80)
            .unwrap();
        store.select_session(id).unwrap();
        assert_eq!(store.selected_session_id().unwrap(), Some(id));
        store.delete_session(id).unwrap();
        assert!(store.list_sessions().unwrap().is_empty());
        assert_eq!(store.selected_session_id().unwrap(), None);
        assert!(
            store.delete_session(id).is_err(),
            "deleting twice reports it"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn profile_flags_and_description_round_trip() {
        let dir = std::env::temp_dir().join(format!("ucal-profile-flags-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = SqliteStore::open(dir.join("flags.sqlite3")).unwrap();
        let definition = ProfileDefinition {
            name: "Worktree review".into(),
            description: "  isolated checkout  ".into(),
            worktree: true,
            readonly: true,
            agent_id: "codex".into(),
            extra_args: vec!["--sandbox".into()],
            project_path: None,
            environment_variables: Vec::new(),
        };
        let id = store.create_profile(&definition).unwrap();
        let stored = store.list_profiles().unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].definition.name, "Worktree review");
        assert_eq!(stored[0].definition.description, "isolated checkout");
        assert!(stored[0].definition.worktree);
        assert!(stored[0].definition.readonly);
        assert_eq!(
            stored[0].definition.extra_args,
            vec!["--sandbox".to_string()]
        );

        let mut off = stored[0].definition.clone();
        off.worktree = false;
        off.readonly = false;
        store.update_profile(id, &off).unwrap();
        let stored = store.list_profiles().unwrap();
        assert!(!stored[0].definition.worktree);
        assert!(!stored[0].definition.readonly);
        // The rest of the row survived the update.
        assert_eq!(stored[0].definition.description, "isolated checkout");
        assert_eq!(
            stored[0].definition.extra_args,
            vec!["--sandbox".to_string()]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agent_registry_upsert_round_trips_through_a_readable_file() {
        let dir = std::env::temp_dir().join(format!("ucal-agents-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agents.toml");
        let mut registry = AgentRegistry::parse(
            r#"[agents.claude]
name = "Claude Code"
executable = "claude"
version_check = ["--version"]
"#,
        )
        .unwrap();
        registry
            .upsert_into(
                "local",
                AgentDefinition {
                    readonly_args: Vec::new(),
                    name: "Local shell".into(),
                    executable: "cmd.exe".into(),
                    enabled: true,
                    args: vec![],
                    version_check: None,
                    waiting_for_input: vec![],
                    idle_after: None,
                    env: BTreeMap::new(),
                    working_directory: None,
                },
                &path,
            )
            .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[agents.local]"), "{text}");
        assert!(text.contains("name = \"Local shell\""), "{text}");
        // The file this code wrote is a file it can read back.
        let reloaded = AgentRegistry::parse(&text).unwrap();
        assert_eq!(reloaded.agents.len(), 2);
        assert!(
            reloaded.agents.iter().all(|(_, agent)| agent.enabled),
            "enabled defaults to true"
        );

        // Existing entries keep their settings when another one is added.
        assert_eq!(
            reloaded
                .agents
                .iter()
                .find(|(id, _)| id == "claude")
                .unwrap()
                .1
                .version_check,
            Some(vec!["--version".to_string()])
        );

        // Invalid entries are refused before anything is written.
        let before = std::fs::read_to_string(&path).unwrap();
        for bad in [
            AgentDefinition {
                readonly_args: Vec::new(),
                name: String::new(),
                executable: "cmd.exe".into(),
                enabled: true,
                args: vec![],
                version_check: None,
                waiting_for_input: vec![],
                idle_after: None,
                env: BTreeMap::new(),
                working_directory: None,
            },
            AgentDefinition {
                readonly_args: Vec::new(),
                name: "No command".into(),
                executable: "  ".into(),
                enabled: true,
                args: vec![],
                version_check: None,
                waiting_for_input: vec![],
                idle_after: None,
                env: BTreeMap::new(),
                working_directory: None,
            },
        ] {
            assert!(registry.upsert_into("bad", bad, &path).is_err());
        }
        assert!(registry
            .upsert_into("dotted.id", registry.agents[0].1.clone(), &path)
            .is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    }

    #[test]
    fn agent_registry_rejects_invalid_toml_and_missing_fields() {
        assert!(AgentRegistry::parse("agents =").is_err());
        assert!(AgentRegistry::parse(
            r#"[agents.bad]
name = ""
executable = ""
"#
        )
        .is_err());
        assert!(AgentRegistry::parse(
            r#"[agents.bad]
name = "Bad"
"#
        )
        .is_err());
        assert!(AgentRegistry::parse(
            r#"[agents.bad]
name = "Bad"
executable = "bad"
waiting_for_input = [""]
"#
        )
        .is_err());
    }

    #[test]
    fn strip_ansi_removes_escape_sequences_but_keeps_text() {
        assert_eq!(strip_ansi("plain text"), "plain text");
        // A styled prompt collapses to its words.
        assert_eq!(
            strip_ansi("Approve \u{1b}[1mthis action?\u{1b}[0m"),
            "Approve this action?"
        );
        // Cursor movement and colours with parameters disappear whole.
        assert_eq!(strip_ansi("a\u{1b}[2;3Hb\u{1b}[38;5;196mc"), "abc");
        // OSC titles with a BEL terminator vanish, including the terminator.
        assert_eq!(strip_ansi("x\u{1b}]0;title\u{1b}\u{7}y"), "xy");
        // OSC ended by ESC \ consumes both terminator characters.
        assert_eq!(strip_ansi("x\u{1b}]0;title\u{1b}\\y"), "xy");
        // A bare two-character escape is dropped entirely.
        assert_eq!(strip_ansi("a\u{1b}Mb"), "ab");
        // An unterminated sequence at the end of the stream stays safe.
        assert_eq!(strip_ansi("tail\u{1b}[3"), "tail");
    }

    #[test]
    fn status_patterns_match_styled_output() {
        let start = Instant::now();
        let mut tracker = SessionStatusTracker::new(vec!["Approve this action?".into()], start);
        // The agent bolds part of the prompt; the pattern still matches.
        assert_eq!(
            tracker.observe_output("Approve \u{1b}[1mthis action?\u{1b}[0m", start),
            Some(SessionStatus::WaitingForInput)
        );
    }

    #[test]
    fn session_status_tracker_uses_injected_time_and_explicit_patterns() {
        let start = Instant::now();
        let mut tracker = SessionStatusTracker::new(vec!["Approve this action?".into()], start);
        assert_eq!(tracker.status(), SessionStatus::Running);

        assert_eq!(
            tracker.poll(start + SESSION_IDLE_THRESHOLD - Duration::from_millis(1)),
            None
        );
        assert_eq!(
            tracker.poll(start + SESSION_IDLE_THRESHOLD),
            Some(SessionStatus::Idle)
        );

        let output_at = start + SESSION_IDLE_THRESHOLD + Duration::from_secs(1);
        assert_eq!(
            tracker.observe_output("Approve this action?", output_at),
            Some(SessionStatus::WaitingForInput)
        );
        assert_eq!(tracker.last_output_at(), output_at);
        assert_eq!(tracker.input_sent(), Some(SessionStatus::Running));
        assert_eq!(tracker.exit(0), Some(SessionStatus::Exited(0)));
        assert_eq!(
            tracker.observe_output("late output", output_at + Duration::from_secs(1)),
            None
        );
        assert_eq!(tracker.status(), SessionStatus::Exited(0));
    }

    #[test]
    fn npm_shimmed_commands_wrap_into_cmd_for_the_spawn() {
        // Checklist G5 finding: a bare `codex` that exists only as an npm
        // .cmd shim must reach the process as `cmd.exe /d /s /c codex`.
        let resolved = resolve_windows_shim("codex", &["--version".to_string()]);
        if cfg!(windows) {
            if Path::new("codex.cmd").is_file()
                || std::env::split_paths(&std::env::var("PATH").unwrap_or_default())
                    .any(|directory| directory.join("codex.cmd").is_file())
            {
                assert_eq!(
                    resolved,
                    (
                        "cmd.exe".to_string(),
                        vec![
                            "/d".to_string(),
                            "/s".to_string(),
                            "/c".to_string(),
                            "codex".to_string(),
                            "--version".to_string()
                        ]
                    ),
                    "the npm shim wraps into cmd"
                );
            } else {
                assert_eq!(resolved.0, "codex", "no shim on this machine: spawned bare");
            }
        } else {
            assert_eq!(resolved.0, "codex", "non-Windows spawns bare");
        }
        // A concrete existing file spawns as-is.
        let itself = std::env::current_exe().unwrap();
        let name = itself.file_name().unwrap().to_string_lossy().to_string();
        let (exe, args) = resolve_windows_shim(&name, &["--flag".to_string()]);
        if cfg!(windows) {
            assert_eq!(exe, name, "a concrete .exe is never wrapped");
            assert_eq!(args, vec!["--flag".to_string()]);
        }
    }

    #[test]
    fn recorded_transcript_fixtures_drive_status_detection() {
        // Checklist TST-4: fixtures shaped like real agent transcripts, with
        // the patterns embedded in styled, spinner-heavy output - and the
        // false positives recorded next to them.
        let start = Instant::now();
        let mut tracker = SessionStatusTracker::new(
            vec!["Approve this action?".into(), "Enter your choice:".into()],
            start,
        );
        // A codex-style session: banner, styled plan lines, a spinner frame,
        // then the approval prompt split across two output chunks - the tail
        // buffer must still catch it.
        let banner = "\x1b[1mOpenAI Codex\x1b[0m v2.3\r\n";
        let plan = " \x1b[2m·\x1b[0m Reading src/lib.rs\r\n";
        let spinner = "\x1b[1A⠋ thinking\x1b[1D";
        assert_eq!(tracker.observe_output(banner, start), None);
        assert_eq!(tracker.observe_output(plan, start), None);
        assert_eq!(tracker.observe_output(spinner, start), None);
        assert_eq!(
            tracker.observe_output("Do you want to allow this? Approve ", start),
            None,
            "a split pattern is not a match yet"
        );
        assert_eq!(
            tracker.observe_output("this action? [y/n]", start),
            Some(SessionStatus::WaitingForInput),
            "the tail buffer joins the chunks and matches"
        );
        // The user answers; the tracker returns to Running.
        assert_eq!(tracker.input_sent(), Some(SessionStatus::Running));
        // A claude-style session: the choice prompt inside a styled card.
        assert_eq!(
            tracker.observe_output(
                "\x1b[36m╭─\x1b[0m Enter your choice: \x1b[32m1. Yes\x1b[0m\r\n",
                start
            ),
            Some(SessionStatus::WaitingForInput),
        );
        assert_eq!(tracker.input_sent(), Some(SessionStatus::Running));

        // False positives, recorded: the pattern text appearing inside
        // unrelated output still matches - a wrong "needs you" badge is the
        // accepted cost, never a wrong behaviour.
        let echo = "you typed: echo \"Approve this action?\"\r\n";
        assert_eq!(
            tracker.observe_output(echo, start),
            Some(SessionStatus::WaitingForInput),
            "an echoed pattern is the known false positive"
        );
        // The tail buffer bounds the damage: after 4096+ characters of
        // unrelated output the stale match is forgotten.
        let filler = "x".repeat(5000);
        assert_eq!(tracker.input_sent(), Some(SessionStatus::Running));
        assert_eq!(
            tracker.observe_output(&filler, start),
            None,
            "the tail trim forgets the stale match"
        );
        assert_eq!(tracker.status(), SessionStatus::Running);
    }

    #[test]
    fn unconfigured_waiting_text_does_not_change_session_status() {
        let now = Instant::now();
        let mut tracker = SessionStatusTracker::new(Vec::new(), now);
        assert_eq!(
            tracker.observe_output("Approve this action?", now + Duration::from_secs(1)),
            None
        );
        assert_eq!(tracker.status(), SessionStatus::Running);
    }

    #[test]
    fn session_status_tracker_preserves_error_state() {
        let now = Instant::now();
        let mut tracker = SessionStatusTracker::new(Vec::new(), now);
        assert_eq!(tracker.fail(), Some(SessionStatus::Error));
        assert_eq!(tracker.poll(now + SESSION_IDLE_THRESHOLD), None);
        assert_eq!(tracker.status(), SessionStatus::Error);
    }

    #[test]
    fn agent_launch_prepares_structured_argv_without_shell_interpolation() {
        let config = if cfg!(windows) {
            r#"[agents.echo-agent]
name = "Echo Agent"
executable = "cmd.exe"
args = ["/C", "echo", "two words", "--literal=; not a shell command"]
"#
        } else {
            r#"[agents.echo-agent]
name = "Echo Agent"
executable = "sh"
args = ["-c", "printf '%s' \"$1\"", "ucal", "two words", "--literal=; not a shell command"]
"#
        };
        let registry = AgentRegistry::parse(config).unwrap();
        let project_dir = std::env::temp_dir();
        let metadata = registry
            .prepare_launch("echo-agent", project_dir.to_str().unwrap())
            .unwrap();
        assert_eq!(metadata.project_dir, project_dir.display().to_string());
        if cfg!(windows) {
            assert_eq!(
                metadata.args,
                vec!["/C", "echo", "two words", "--literal=; not a shell command"]
            );
        } else {
            assert_eq!(
                metadata.args,
                vec![
                    "-c",
                    "printf '%s' \"$1\"",
                    "ucal",
                    "two words",
                    "--literal=; not a shell command"
                ]
            );
        }
    }

    #[test]
    fn profile_launch_validates_bindings_and_appends_structured_arguments() {
        let config = if cfg!(windows) {
            r#"[agents.echo-agent]
name = "Echo Agent"
executable = "cmd.exe"
args = ["/C", "echo", "base argument"]
"#
        } else {
            r#"[agents.echo-agent]
name = "Echo Agent"
executable = "sh"
args = ["-c", "printf '%s' \"$1\"", "ucal", "base argument"]
"#
        };
        let registry = AgentRegistry::parse(config).unwrap();
        let fallback_project = std::env::temp_dir();
        let profile = ProfileDefinition {
            description: "Review pass".into(),
            worktree: false,
            readonly: false,
            name: "Review".into(),
            agent_id: "echo-agent".into(),
            extra_args: vec!["two words".into(), "--literal=; not shell".into()],
            project_path: None,
            environment_variables: vec![ProfileEnvironmentVariable {
                name: "API_TOKEN".into(),
                secret_id: "profile-secret-one".into(),
            }],
        };
        let metadata = registry
            .prepare_profile_launch(&profile, fallback_project.to_str().unwrap())
            .unwrap();
        let mut expected: Vec<String> = if cfg!(windows) {
            vec!["/C".into(), "echo".into(), "base argument".into()]
        } else {
            vec![
                "-c".into(),
                "printf '%s' \"$1\"".into(),
                "ucal".into(),
                "base argument".into(),
            ]
        };
        expected.extend(["two words".into(), "--literal=; not shell".into()]);
        assert_eq!(metadata.args, expected);
        assert!(registry
            .prepare_profile_launch(
                &ProfileDefinition {
                    agent_id: "missing-agent".into(),
                    ..profile.clone()
                },
                fallback_project.to_str().unwrap()
            )
            .is_err());
        assert!(registry
            .prepare_profile_launch(
                &ProfileDefinition {
                    project_path: Some("MISSING-UCAL-PROFILE-PROJECT".into()),
                    ..profile
                },
                fallback_project.to_str().unwrap()
            )
            .is_err());
    }

    #[test]
    fn sqlite_layout_and_selection_round_trip() {
        let path = std::env::temp_dir().join(format!("ucal-layout-{}.sqlite3", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let metadata = SessionMetadata {
            project_dir: "/tmp/project".into(),
            command: "agent".into(),
            args: vec!["--mode".into(), "review".into()],
            worktree: None,
        };

        let mut store = SqliteStore::open(&path).unwrap();
        let id = store
            .insert_session(&metadata, PersistedSessionStatus::Exited, 24, 80)
            .unwrap();
        store.update_layout(id, 36, 140).unwrap();
        store.select_session(id).unwrap();
        let sessions = store.list_sessions().unwrap();
        assert_eq!(sessions[0].rows, 36);
        assert_eq!(sessions[0].cols, 140);
        assert!(sessions[0].selected);
        assert_eq!(store.selected_session_id().unwrap(), Some(id));
        drop(store);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn sqlite_workspace_state_survives_restart_without_reattaching_sessions() {
        let path = std::env::temp_dir().join(format!(
            "ucal-workspace-state-{}.sqlite3",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let project_path = std::env::temp_dir();
        let metadata = SessionMetadata {
            project_dir: project_path.display().to_string(),
            command: "agent".into(),
            args: vec!["--resume".into()],
            worktree: None,
        };

        let (project_id, session_id) = {
            let mut store = SqliteStore::open(&path).unwrap();
            let project = store
                .upsert_project(project_path.to_str().unwrap(), true)
                .unwrap();
            let session_id = store
                .insert_session(&metadata, PersistedSessionStatus::Running, 24, 80)
                .unwrap();
            store.select_project(project.id).unwrap();
            store.select_session(session_id).unwrap();
            store.set_live_layout(LiveLayout::Grid6).unwrap();
            (project.id, session_id)
        };

        let mut store = SqliteStore::open(&path).unwrap();
        let sessions = store.recover_startup().unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, session_id);
        assert_eq!(sessions[0].status, PersistedSessionStatus::Interrupted);
        assert!(sessions[0].selected);
        assert_eq!(store.selected_session_id().unwrap(), Some(session_id));
        assert_eq!(store.selected_project_id().unwrap(), Some(project_id));
        assert_eq!(store.live_layout().unwrap(), LiveLayout::Grid6);
        drop(store);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn gemini_json_sessions_map_tokens_the_way_gemini_counts_them() {
        let home = std::env::temp_dir().join(format!("ucal-gem-{}", std::process::id()));
        let chats = home.join("tmp").join("hash1").join("chats");
        std::fs::create_dir_all(&chats).unwrap();
        std::fs::write(
            chats.join("session-abc.json"),
            r#"{
  "sessionId": "s1",
  "startTime": "2026-12-04T18:00:00.000Z",
  "messages": [
    {"id": "u1", "type": "user", "content": "hi"},
    {"id": "g1", "type": "gemini", "timestamp": "2026-12-04T18:00:10.000Z",
     "model": "gemini-2.5-pro",
     "tokens": {"input": 120, "output": 30, "cached": 20, "thoughts": 5, "total": 125}},
    {"id": "g2", "type": "gemini", "timestamp": "2026-12-04T18:00:30.000Z",
     "model": "gemini-2.5-flash",
     "tokens": {"input": 60, "output": 10, "cached": 0}}
  ]
}"#,
        )
        .unwrap();
        let entries = collect_gemini_usage(&home);
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.agent, "gemini");
        assert_eq!(entry.day, "2026-12-04");
        // Gemini's input includes the cached part; the cached part becomes
        // the cache-read bucket, not a second count of the same tokens.
        assert_eq!(entry.input_tokens, 160);
        assert_eq!(entry.output_tokens, 45);
        assert_eq!(entry.cache_read_tokens, 20);
        assert_eq!(entry.cost, None);
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn gemini_jsonl_sessions_and_set_lines_are_handled() {
        let home = std::env::temp_dir().join(format!("ucal-geml-{}", std::process::id()));
        let chats = home.join("tmp").join("hash2").join("chats");
        std::fs::create_dir_all(&chats).unwrap();
        std::fs::write(
            chats.join("session-def.jsonl"),
            concat!(
                r#"{"sessionId":"s2","startTime":"2026-12-03T20:00:00.000Z"}"#,
                "\n",
                r#"{"$set":{"some":"internal state"}}"#,
                "\n",
                r#"{"id":"g1","type":"gemini","timestamp":"2026-12-03T20:00:10.000Z","tokens":{"input":100,"output":8,"cached":40}}"#,
                "\n",
                // A message without tokens contributes nothing.
                r#"{"id":"u2","type":"user","content":"go on"}"#,
                "\n",
                // The next day's message lands on its own UTC day.
                r#"{"id":"g2","type":"gemini","timestamp":"2026-12-04T09:00:00.000Z","tokens":{"input":10,"output":2,"cached":0}}"#,
                "\n"
            ),
        )
        .unwrap();
        let entries = collect_gemini_usage(&home);
        assert_eq!(entries.len(), 2);
        // Sorted newest day first.
        assert_eq!(entries[0].day, "2026-12-04");
        assert_eq!(entries[0].input_tokens, 10);
        assert_eq!(entries[1].day, "2026-12-03");
        assert_eq!(entries[1].input_tokens, 60);
        assert_eq!(entries[1].output_tokens, 8);
        assert_eq!(entries[1].cache_read_tokens, 40);
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn gemini_missing_directory_and_other_files_are_ignored() {
        let home = std::env::temp_dir().join(format!("ucal-gemm-{}", std::process::id()));
        let chats = home.join("tmp").join("hash3").join("chats");
        std::fs::create_dir_all(&chats).unwrap();
        // Only session-* files count; other files and unknown extensions do
        // not.
        std::fs::write(chats.join("session-x.yaml"), "not json").unwrap();
        std::fs::write(chats.join("notes.json"), "{\"messages\": []}").unwrap();
        assert!(collect_gemini_usage(&home).is_empty());
        assert!(collect_gemini_usage(&std::env::temp_dir().join("ucal-gem-missing")).is_empty());
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn aider_analytics_events_fold_into_days() {
        let home = std::env::temp_dir().join(format!("ucal-aider-{}", std::process::id()));
        let dir = home.join(".aider");
        std::fs::create_dir_all(&dir).unwrap();
        // Real event shapes from aider's sample analytics log. `time` is a
        // unix timestamp in seconds; 1764861600 is 2025-12-04 UTC.
        std::fs::write(
            dir.join("analytics.jsonl"),
            concat!(
                r#"{"event":"launched","properties":{},"time":1764861600}"#,
                "\n",
                r#"{"event":"message_send","properties":{"main_model":"gemini/gemini-2.5-pro","prompt_tokens":17302,"completion_tokens":87,"total_tokens":17389,"cost":0.0224975,"total_cost":0.0224975},"time":1764861723}"#,
                "\n",
                r#"{"event":"message_send","properties":{"main_model":"gemini/gemini-2.5-pro","prompt_tokens":1000,"completion_tokens":13,"total_tokens":1013,"cost":0.0,"total_cost":0.0224975},"time":1764861800}"#,
                "\n",
                // The next UTC day.
                r#"{"event":"message_send","properties":{"prompt_tokens":500,"completion_tokens":20,"cost":0.01},"time":1764948000}"#,
                "\n",
                // Malformed and unrelated lines are skipped.
                "not json\n",
                "\n"
            ),
        )
        .unwrap();
        let entries = collect_aider_usage(&home);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].agent, "aider");
        assert_eq!(entries[0].day, "2025-12-05");
        assert_eq!(entries[0].input_tokens, 500);
        assert_eq!(entries[0].output_tokens, 20);
        assert_eq!(entries[0].cost, Some(0.01));
        assert_eq!(entries[1].day, "2025-12-04");
        assert_eq!(entries[1].input_tokens, 18302);
        assert_eq!(entries[1].output_tokens, 100);
        // The per-message cost sums; the cumulative total_cost is ignored.
        assert!((entries[1].cost.unwrap() - 0.0224975).abs() < 1e-9);
        // Aider exposes no cache figures.
        assert_eq!(entries[1].cache_read_tokens, 0);
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn aider_without_the_opt_in_log_exposes_nothing() {
        // No ~/.aider at all: the honest result is empty, not an error.
        let home = std::env::temp_dir().join(format!("ucal-aider-m{}", std::process::id()));
        assert!(collect_aider_usage(&home).is_empty());
        // The directory existing without the log is the same.
        std::fs::create_dir_all(home.join(".aider")).unwrap();
        assert!(collect_aider_usage(&home).is_empty());
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn opencode_database_is_preferred_and_tokens_are_folded() {
        let dir = std::env::temp_dir().join(format!("ucal-oc-db-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let connection = Connection::open(dir.join("opencode.db")).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT,
                                        time_created INTEGER, data TEXT);
                 CREATE TABLE session (id TEXT PRIMARY KEY);",
            )
            .unwrap();
        // One assistant message with the documented shape; created is unix
        // milliseconds. Cached reads sit outside input; reasoning sits
        // outside output and folds into it.
        let data = r#"{"role":"assistant","tokens":{"input":100,"output":20,
                      "reasoning":5,"cache":{"read":300,"write":7}},
                      "modelID":"gemini-2.5-pro","providerID":"google",
                      "cost":0.42,"time":{"created":1764861600000}}"#;
        connection
            .execute(
                "INSERT INTO message VALUES ('m1', 's1', 1764861600000, ?1)",
                params![data],
            )
            .unwrap();
        // A user message and a costless (subscription) assistant message.
        connection
            .execute(
                "INSERT INTO message VALUES ('m2', 's1', 1764861601000, ?1)",
                params![r#"{"role":"user","time":{"created":1764861601000}}"#],
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO message VALUES ('m3', 's1', 1764861602000, ?1)",
                params![
                    r#"{"role":"assistant","tokens":{"input":10,"output":2,
                             "reasoning":0,"cache":{"read":0,"write":0}},
                             "cost":0,"time":{"created":1764861602000}}"#
                ],
            )
            .unwrap();
        let entries = collect_opencode_usage(&dir);
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.agent, "opencode");
        assert_eq!(entry.day, "2025-12-04");
        assert_eq!(entry.input_tokens, 110);
        assert_eq!(entry.output_tokens, 27);
        assert_eq!(entry.cache_read_tokens, 300);
        assert_eq!(entry.cache_write_tokens, 7);
        // OpenCode's own cost is taken; the zero (subscription) cost is not
        // invented into a number.
        assert_eq!(entry.cost, Some(0.42));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn opencode_legacy_json_tree_is_read_when_no_database_exists() {
        let dir = std::env::temp_dir().join(format!("ucal-oc-json-{}", std::process::id()));
        let messages = dir.join("storage").join("message").join("ses_1");
        std::fs::create_dir_all(&messages).unwrap();
        std::fs::write(
            messages.join("msg_1.json"),
            r#"{"role":"assistant","tokens":{"input":50,"output":4,
                "reasoning":1,"cache":{"read":10,"write":0}},
                "cost":0.11,"time":{"created":1764861600000}}"#,
        )
        .unwrap();
        std::fs::write(messages.join("msg_2.json"), "not json").unwrap();
        let entries = collect_opencode_usage(&dir);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].input_tokens, 50);
        assert_eq!(entries[0].output_tokens, 5);
        assert_eq!(entries[0].cache_read_tokens, 10);
        assert_eq!(entries[0].cost, Some(0.11));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn opencode_next_schema_and_missing_directories_are_handled() {
        let dir = std::env::temp_dir().join(format!("ucal-oc-v2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let connection = Connection::open(dir.join("opencode-next.db")).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE session_message (id TEXT PRIMARY KEY,
                     session_id TEXT, type TEXT, time_created INTEGER, data TEXT);",
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO session_message VALUES ('m1', 's1', 'assistant',
                     1764861600000, ?1)",
                params![
                    r#"{"tokens":{"input":9,"output":3,"reasoning":0,
                             "cache":{"read":0,"write":0}},"cost":0.01}"#
                ],
            )
            .unwrap();
        let entries = collect_opencode_usage(&dir);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].input_tokens, 9);
        assert_eq!(entries[0].output_tokens, 3);
        assert_eq!(entries[0].cost, Some(0.01));
        // And a data root that does not exist yields nothing.
        assert!(collect_opencode_usage(&std::env::temp_dir().join("ucal-oc-missing")).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn codex_records_are_deduplicated_by_response_id() {
        let home = std::env::temp_dir().join(format!("ucal-codex-{}", std::process::id()));
        let day = home.join("sessions").join("2026").join("12").join("04");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(
            day.join("rollout-a.jsonl"),
            concat!(
                r#"{"timestamp":"2026-12-04T10:00:00Z","type":"session_meta","payload":{"id":"t1","session_id":"t1"}}"#,
                "\n",
                r#"{"timestamp":"2026-12-04T10:01:00Z","type":"token_usage_record","payload":{"response_id":"r1","usage":{"input_tokens":100,"cached_input_tokens":80,"output_tokens":10,"total_tokens":110}}}"#,
                "\n",
                // A replay of the same response (resumed thread) must not
                // count twice.
                r#"{"timestamp":"2026-12-04T10:02:00Z","type":"token_usage_record","payload":{"response_id":"r1","usage":{"input_tokens":100,"cached_input_tokens":80,"output_tokens":10,"total_tokens":110}}}"#,
                "\n",
                r#"{"timestamp":"2026-12-04T10:03:00Z","type":"token_usage_record","payload":{"response_id":"r2","usage":{"input_tokens":50,"cached_input_tokens":0,"output_tokens":5,"total_tokens":55}}}"#,
                "\n"
            ),
        )
        .unwrap();
        let entries = collect_codex_usage(&home);
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.agent, "codex");
        assert_eq!(entry.day, "2026-12-04");
        // The cached tokens sit inside Codex's input figure; this adapter
        // reports the non-cached part as input and the cached part as the
        // cache-read bucket, the same split the other adapters use.
        assert_eq!(entry.input_tokens, 70);
        assert_eq!(entry.output_tokens, 15);
        assert_eq!(entry.cache_read_tokens, 80);
        assert_eq!(entry.cost, None);
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn codex_snapshots_take_the_last_total_never_the_sum() {
        let home = std::env::temp_dir().join(format!("ucal-codex-s{}", std::process::id()));
        let day = home.join("sessions").join("2026").join("12").join("04");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(
            day.join("rollout-b.jsonl"),
            concat!(
                r#"{"timestamp":"2026-12-04T10:00:00Z","type":"session_meta","payload":{"id":"t2","session_id":"t2"}}"#,
                "\n",
                r#"{"timestamp":"2026-12-04T10:01:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":1000,"output_tokens":100,"cached_input_tokens":900},"last_token_usage":{"input_tokens":1000,"output_tokens":100}}}}"#,
                "\n",
                // A rate-limit-only re-emission carries no usage figures.
                r#"{"timestamp":"2026-12-04T10:02:00Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":10}}}}"#,
                "\n",
                r#"{"timestamp":"2026-12-04T10:03:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":2000,"output_tokens":200,"cached_input_tokens":1800},"last_token_usage":{"input_tokens":1000,"output_tokens":100}}}}"#,
                "\n"
            ),
        )
        .unwrap();
        let entries = collect_codex_usage(&home);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].input_tokens, 200);
        assert_eq!(entries[0].output_tokens, 200);
        assert_eq!(entries[0].cache_read_tokens, 1800);
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn codex_resumed_threads_do_not_double_count() {
        let home = std::env::temp_dir().join(format!("ucal-codex-r{}", std::process::id()));
        let day = home.join("sessions").join("2026").join("12").join("04");
        std::fs::create_dir_all(&day).unwrap();
        // The ancestor thread ends at 1000 input; the resumed rollout replays
        // that history and continues to 1500. Both share the lineage id.
        std::fs::write(
            day.join("rollout-c1.jsonl"),
            concat!(
                r#"{"timestamp":"2026-12-04T09:00:00Z","type":"session_meta","payload":{"id":"old","session_id":"lineage"}}"#,
                "\n",
                r#"{"timestamp":"2026-12-04T09:30:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":1000,"output_tokens":100,"cached_input_tokens":0}}}}"#,
                "\n"
            ),
        )
        .unwrap();
        std::fs::write(
            day.join("rollout-c2.jsonl"),
            concat!(
                r#"{"timestamp":"2026-12-04T10:00:00Z","type":"session_meta","payload":{"id":"new","session_id":"lineage"}}"#,
                "\n",
                r#"{"timestamp":"2026-12-04T10:30:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":1500,"output_tokens":150,"cached_input_tokens":0}}}}"#,
                "\n"
            ),
        )
        .unwrap();
        let entries = collect_codex_usage(&home);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].input_tokens, 1500);
        assert_eq!(entries[0].output_tokens, 150);
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn codex_files_without_usage_contribute_nothing() {
        let home = std::env::temp_dir().join(format!("ucal-codex-e{}", std::process::id()));
        let day = home.join("sessions").join("2026").join("12").join("04");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(
            day.join("rollout-d.jsonl"),
            concat!(
                r#"{"timestamp":"2026-12-04T10:00:00Z","type":"session_meta","payload":{"id":"t3"}}"#,
                "\n",
                r#"{"timestamp":"2026-12-04T10:01:00Z","type":"event_msg","payload":{"type":"task_complete"}}"#,
                "\n"
            ),
        )
        .unwrap();
        assert!(collect_codex_usage(&home).is_empty());
        // And a missing directory is an empty result, not an error.
        assert!(collect_codex_usage(&std::env::temp_dir().join("ucal-codex-missing")).is_empty());
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn readonly_args_round_trip_through_the_registry() {
        let text = "[agents.probe]
name = \"Probe\"
executable = \"sh\"
readonly_args = [\"--sandbox\", \"--no-write\"]
";
        let registry = AgentRegistry::parse(text).unwrap();
        let (_, agent) = &registry.agents[0];
        assert_eq!(agent.readonly_args.len(), 2);
        assert_eq!(agent.readonly_args[0], "--sandbox");
        // Round-trips through the serializer too.
        let path =
            std::env::temp_dir().join(format!("ucal-readonly-args-{}.toml", std::process::id()));
        registry.save_to(&path).unwrap();
        let rendered = std::fs::read_to_string(&path).unwrap();
        assert!(rendered.contains("readonly_args"), "{rendered}");
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn scrollback_capacity_is_honored_for_new_sessions() {
        let mut manager = SessionManager::default();
        let metadata = SessionMetadata {
            project_dir: std::env::temp_dir().display().to_string(),
            command: "echo".into(),
            args: Vec::new(),
            worktree: None,
        };
        manager.set_scrollback_capacity(5_000);
        let id = manager
            .launch_with_waiting_patterns(metadata.clone(), Vec::new())
            .unwrap();
        assert_eq!(manager.scrollback_capacity(), 5_000);
        manager.stop(id).ok();
    }

    #[test]
    fn claude_usage_is_deduplicated_per_api_call() {
        let dir = std::env::temp_dir().join(format!("ucal-usage-{}", std::process::id()));
        let project = dir.join("D--projects-ucal");
        std::fs::create_dir_all(&project).unwrap();
        // One API call spanning two lines (same requestId + message.id, the
        // second line carries the final, larger output count), plus a second
        // call on another day, a synthetic model, and a user line.
        let line = |request: &str, message_id: &str, output: u64, day: &str, cost: Option<f64>| {
            let cost_field = cost
                .map(|value| format!(r#""costUSD": {value},"#))
                .unwrap_or_default();
            format!(
                r#"{{"type":"assistant","requestId":"{request}","timestamp":"{day}T10:00:00.000Z",{cost_field}"message":{{"id":"{message_id}","model":"claude-opus-5","usage":{{"input_tokens":10,"output_tokens":{output},"cache_read_input_tokens":100,"cache_creation_input_tokens":50}}}}}}"#
            )
        };
        std::fs::write(
            project.join("session-1.jsonl"),
            format!(
                "{}
{}
{}
{}
{}
",
                line("req_1", "msg_1", 10, "2026-12-04", None),
                line("req_1", "msg_1", 25, "2026-12-04", Some(0.5)),
                line("req_2", "msg_2", 100, "2026-12-03", None),
                r#"{"type":"user","timestamp":"2026-12-03T09:00:00.000Z","message":{}}"#,
                r#"{"type":"assistant","requestId":"req_3","timestamp":"2026-12-03T09:00:00.000Z","message":{"id":"msg_3","model":"<synthetic>","usage":{"input_tokens":999,"output_tokens":999}}}"#
            ),
        )
        .unwrap();
        let entries = collect_claude_usage(&dir);
        assert_eq!(entries.len(), 2, "one row per day: {entries:?}");
        // Newest day first.
        assert_eq!(entries[0].day, "2026-12-04");
        // The deduplicated call counted once, at its final output count.
        assert_eq!(entries[0].input_tokens, 10);
        assert_eq!(entries[0].output_tokens, 25);
        assert_eq!(entries[0].cache_read_tokens, 100);
        assert_eq!(entries[0].cache_write_tokens, 50);
        assert_eq!(entries[0].cost, Some(0.5));
        assert_eq!(entries[1].day, "2026-12-03");
        assert_eq!(entries[1].output_tokens, 100);
        assert_eq!(
            entries[1].cost, None,
            "cost only where the agent exposes it"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn team_config_round_trips_without_secret_values() {
        let agents = vec![(
            "claude".to_string(),
            AgentDefinition {
                readonly_args: Vec::new(),
                name: "Claude Code".into(),
                executable: "claude".into(),
                enabled: true,
                args: vec!["--verbose".into()],
                version_check: None,
                waiting_for_input: Vec::new(),
                idle_after: None,
                env: BTreeMap::new(),
                working_directory: None,
            },
        )];
        let profiles = vec![StoredProfile {
            id: 7,
            definition: ProfileDefinition {
                name: "Review".into(),
                description: "Read-only pass".into(),
                worktree: false,
                readonly: true,
                agent_id: "claude".into(),
                extra_args: vec!["--dry".into()],
                project_path: Some("~/work/ekklesia".into()),
                environment_variables: vec![ProfileEnvironmentVariable {
                    name: "ANTHROPIC_API_KEY".into(),
                    secret_id: "7-anthropic_api_key".into(),
                }],
            },
        }];
        let text = render_team_config(&agents, &profiles).unwrap();
        assert!(text.contains("ANTHROPIC_API_KEY"));
        assert!(
            !text.contains("sk-"),
            "no secret values in the file: {text}"
        );
        let (agents_back, profiles_back) = parse_team_config(&text).unwrap();
        assert_eq!(agents_back.len(), 1);
        assert_eq!(agents_back[0].0, "claude");
        assert_eq!(profiles_back.len(), 1);
        assert_eq!(profiles_back[0].0, "Review");
        let profile = &profiles_back[0].1;
        assert_eq!(profile.agent, "claude");
        assert_eq!(profile.variables, vec!["ANTHROPIC_API_KEY".to_string()]);
        assert_eq!(profile.project.as_deref(), Some("~/work/ekklesia"));
    }

    #[test]
    fn session_transcripts_are_stored_and_searchable() {
        let path =
            std::env::temp_dir().join(format!("ucal-transcript-{}.sqlite3", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let metadata = SessionMetadata {
            project_dir: std::env::temp_dir().display().to_string(),
            command: "agent".into(),
            args: Vec::new(),
            worktree: None,
        };
        let mut store = SqliteStore::open(&path).unwrap();
        let first = store
            .insert_session(&metadata, PersistedSessionStatus::Exited, 24, 80)
            .unwrap();
        let second = store
            .insert_session(&metadata, PersistedSessionStatus::Exited, 24, 80)
            .unwrap();
        assert!(store
            .sessions_with_transcript_match("cargo")
            .unwrap()
            .is_empty());
        store
            .set_session_transcript(
                first,
                "cargo test --workspace passed
all green",
            )
            .unwrap();
        assert_eq!(
            store.sessions_with_transcript_match("cargo").unwrap(),
            vec![first]
        );
        assert_eq!(
            store.sessions_with_transcript_match("green").unwrap(),
            vec![first]
        );
        assert!(store
            .sessions_with_transcript_match("nothing-matches-this")
            .unwrap()
            .is_empty());
        // The other session has no transcript, so it never matches.
        assert!(!store
            .sessions_with_transcript_match("cargo")
            .unwrap()
            .contains(&second));
        drop(store);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn sidebar_collapse_state_round_trips() {
        let path =
            std::env::temp_dir().join(format!("ucal-sidebar-{}.sqlite3", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let mut store = SqliteStore::open(&path).unwrap();
            assert!(!store.sidebar_collapsed().unwrap());
            store.set_sidebar_collapsed(true).unwrap();
            assert!(store.sidebar_collapsed().unwrap());
            store.set_sidebar_collapsed(false).unwrap();
            assert!(!store.sidebar_collapsed().unwrap());
        }
        // Existing stores migrate the column in with the default (expanded).
        let mut store = SqliteStore::open(&path).unwrap();
        assert!(!store.sidebar_collapsed().unwrap());
        store.set_sidebar_collapsed(true).unwrap();
        assert!(store.sidebar_collapsed().unwrap());
        drop(store);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn startup_clears_a_removed_selected_session_but_keeps_layout() {
        let path = std::env::temp_dir().join(format!(
            "ucal-stale-selection-{}.sqlite3",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let metadata = SessionMetadata {
            project_dir: std::env::temp_dir().display().to_string(),
            command: "agent".into(),
            args: Vec::new(),
            worktree: None,
        };

        {
            let mut store = SqliteStore::open(&path).unwrap();
            let session_id = store
                .insert_session(&metadata, PersistedSessionStatus::Exited, 24, 80)
                .unwrap();
            store.select_session(session_id).unwrap();
            store.set_live_layout(LiveLayout::Focus).unwrap();
            store
                .connection
                .execute_batch("PRAGMA foreign_keys = OFF;")
                .unwrap();
            store
                .connection
                .execute("DELETE FROM sessions WHERE id = ?1", params![session_id])
                .unwrap();
        }

        let mut store = SqliteStore::open(&path).unwrap();
        assert!(store.recover_startup().unwrap().is_empty());
        assert_eq!(store.selected_session_id().unwrap(), None);
        assert_eq!(store.live_layout().unwrap(), LiveLayout::Focus);
        drop(store);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn existing_app_state_schema_migrates_with_default_live_layout() {
        let path = std::env::temp_dir().join(format!(
            "ucal-layout-migration-{}.sqlite3",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        {
            let connection = Connection::open(&path).unwrap();
            connection
                .execute_batch(
                    "CREATE TABLE app_state (
                         id INTEGER PRIMARY KEY CHECK (id = 1),
                         selected_session_id INTEGER
                     );
                     CREATE TABLE sessions (
                         id INTEGER PRIMARY KEY AUTOINCREMENT,
                         project_dir TEXT NOT NULL,
                         command TEXT NOT NULL,
                         args_json TEXT NOT NULL,
                         status TEXT NOT NULL,
                         rows INTEGER NOT NULL,
                         cols INTEGER NOT NULL,
                         selected INTEGER NOT NULL DEFAULT 0
                     );
                     INSERT INTO app_state (id, selected_session_id) VALUES (1, NULL);",
                )
                .unwrap();
        }

        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.live_layout().unwrap(), LiveLayout::SplitVertical);
        assert_eq!(store.selected_project_id().unwrap(), None);
        assert_eq!(store.settings().unwrap(), AppSettings::default());
        assert_eq!(store.selected_profile_id().unwrap(), None);
        assert!(store.list_profiles().unwrap().is_empty());
        drop(store);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn sqlite_settings_round_trip_and_invalid_theme_is_reported() {
        let path =
            std::env::temp_dir().join(format!("ucal-settings-{}.sqlite3", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let settings = AppSettings {
            theme: ThemePreference::Light,
            extended_scrollback: true,
            sound_cues_enabled: true,
            in_app_notices_enabled: false,
            desktop_notifications_enabled: true,
            restore_workspace_on_startup: false,
            git_worktrees_enabled: true,
        };
        {
            let mut store = SqliteStore::open(&path).unwrap();
            store.set_settings(settings).unwrap();
        }

        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.settings().unwrap(), settings);
        store
            .connection
            .execute("UPDATE app_state SET theme = 'system' WHERE id = 1", [])
            .unwrap();
        assert!(store.settings().is_err());
        store
            .connection
            .execute("UPDATE app_state SET theme = 'light' WHERE id = 1", [])
            .unwrap();
        store
            .connection
            .execute_batch("PRAGMA ignore_check_constraints = ON;")
            .unwrap();
        store
            .connection
            .execute(
                "UPDATE app_state SET desktop_notifications_enabled = 2 WHERE id = 1",
                [],
            )
            .unwrap();
        assert!(store.settings().is_err());
        store
            .connection
            .execute(
                "UPDATE app_state SET desktop_notifications_enabled = 1 WHERE id = 1",
                [],
            )
            .unwrap();
        store
            .connection
            .execute(
                "UPDATE app_state SET in_app_notices_enabled = 2 WHERE id = 1",
                [],
            )
            .unwrap();
        assert!(store.settings().is_err());
        drop(store);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn sqlite_profiles_support_crud_selection_and_safe_project_validation() {
        let path =
            std::env::temp_dir().join(format!("ucal-profiles-{}.sqlite3", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let project_path = std::env::temp_dir();
        let profile = ProfileDefinition {
            description: "Review pass".into(),
            worktree: false,
            readonly: false,
            name: "  Review  ".into(),
            agent_id: "codex".into(),
            extra_args: vec!["two words".into(), "--mode=review".into()],
            project_path: Some(project_path.display().to_string()),
            environment_variables: vec![ProfileEnvironmentVariable {
                name: "API_TOKEN".into(),
                secret_id: "profile-secret-1".into(),
            }],
        };
        let mut store = SqliteStore::open(&path).unwrap();
        let id = store.create_profile(&profile).unwrap();
        assert_eq!(store.list_profiles().unwrap()[0].definition.name, "Review");
        assert_eq!(
            store.list_profiles().unwrap()[0]
                .definition
                .environment_variables,
            profile.environment_variables
        );
        store.select_profile(id).unwrap();
        assert_eq!(store.selected_profile_id().unwrap(), Some(id));
        let session_id = store
            .insert_session_with_profile(
                &SessionMetadata {
                    project_dir: project_path.display().to_string(),
                    command: "codex".into(),
                    args: Vec::new(),
                    worktree: None,
                },
                PersistedSessionStatus::Exited,
                24,
                80,
                Some(id),
            )
            .unwrap();
        assert_eq!(
            store
                .list_sessions()
                .unwrap()
                .into_iter()
                .find(|session| session.id == session_id)
                .unwrap()
                .profile_id,
            Some(id)
        );

        let updated = ProfileDefinition {
            description: "Review pass".into(),
            worktree: false,
            readonly: false,
            name: "Review with tests".into(),
            agent_id: "codex".into(),
            extra_args: vec!["--tests".into()],
            project_path: None,
            environment_variables: Vec::new(),
        };
        store.update_profile(id, &updated).unwrap();
        assert_eq!(store.list_profiles().unwrap()[0].definition, updated);
        assert_eq!(
            store.profile_secret_cleanup_ids(id).unwrap(),
            vec!["profile-secret-1"]
        );
        assert_eq!(store.selected_profile_id().unwrap(), Some(id));

        assert!(store
            .create_profile(&ProfileDefinition {
                name: "Invalid project".into(),
                project_path: Some("MISSING-UCAL-PROFILE-PROJECT".into()),
                ..updated.clone()
            })
            .is_err());
        assert!(store
            .create_profile(&ProfileDefinition {
                name: "Invalid agent".into(),
                agent_id: String::new(),
                ..updated.clone()
            })
            .is_err());
        assert!(store
            .create_profile(&ProfileDefinition {
                name: "Invalid environment name".into(),
                environment_variables: vec![ProfileEnvironmentVariable {
                    name: "BAD=NAME".into(),
                    secret_id: "profile-secret-invalid".into(),
                }],
                ..updated.clone()
            })
            .is_err());

        store.delete_profile(id).unwrap();
        assert!(store.list_profiles().unwrap().is_empty());
        assert_eq!(store.selected_profile_id().unwrap(), None);
        assert_eq!(
            store
                .list_sessions()
                .unwrap()
                .into_iter()
                .find(|session| session.id == session_id)
                .unwrap()
                .profile_id,
            Some(id)
        );
        drop(store);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn existing_profiles_and_sessions_migrate_without_secret_values() {
        let path = std::env::temp_dir().join(format!(
            "ucal-profile-secret-migration-{}.sqlite3",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        {
            let connection = Connection::open(&path).unwrap();
            connection
                .execute_batch(
                    "CREATE TABLE profiles (
                         id INTEGER PRIMARY KEY AUTOINCREMENT,
                         name TEXT NOT NULL UNIQUE,
                         agent_id TEXT NOT NULL,
                         extra_args_json TEXT NOT NULL,
                         project_path TEXT
                     );
                     INSERT INTO profiles (name, agent_id, extra_args_json)
                     VALUES ('Legacy', 'codex', '[]');
                     CREATE TABLE sessions (
                         id INTEGER PRIMARY KEY AUTOINCREMENT,
                         project_dir TEXT NOT NULL,
                         command TEXT NOT NULL,
                         args_json TEXT NOT NULL,
                         status TEXT NOT NULL,
                         rows INTEGER NOT NULL,
                         cols INTEGER NOT NULL,
                         selected INTEGER NOT NULL DEFAULT 0
                     );
                     INSERT INTO sessions (project_dir, command, args_json, status, rows, cols)
                     VALUES ('C:\\\\work', 'codex', '[]', 'exited', 24, 80);",
                )
                .unwrap();
        }

        let store = SqliteStore::open(&path).unwrap();
        let profiles = store.list_profiles().unwrap();
        assert_eq!(profiles.len(), 1);
        assert!(profiles[0].definition.environment_variables.is_empty());
        let sessions = store.list_sessions().unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].profile_id, None);
        drop(store);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn project_directory_validation_rejects_missing_and_file_paths() {
        assert!(validate_project_directory("").is_err());
        assert!(validate_project_directory("MISSING-UCAL-PROJECT-PATH").is_err());

        let file =
            std::env::temp_dir().join(format!("ucal-project-file-{}.txt", std::process::id()));
        std::fs::write(&file, "not a directory").unwrap();
        assert!(validate_project_directory(file.to_str().unwrap()).is_err());
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn sqlite_projects_round_trip_pin_and_selection() {
        let path =
            std::env::temp_dir().join(format!("ucal-project-store-{}.sqlite3", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let project_dir = std::env::temp_dir();

        let mut store = SqliteStore::open(&path).unwrap();
        let project = store
            .upsert_project(project_dir.to_str().unwrap(), true)
            .unwrap();
        assert!(project.pinned);
        assert_eq!(store.select_project(project.id).unwrap(), project.path);
        assert_eq!(store.selected_project_id().unwrap(), Some(project.id));
        let projects = store.list_projects().unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].path, project.path);
        store.set_project_pinned(project.id, false).unwrap();
        assert!(!store.list_projects().unwrap()[0].pinned);
        store.set_project_pinned(project.id, true).unwrap();
        assert!(store.list_projects().unwrap()[0].pinned);
        assert!(std::path::Path::new(&project.path).is_dir());
        store.remove_project(project.id).unwrap();
        assert!(store.list_projects().unwrap().is_empty());
        assert_eq!(store.selected_project_id().unwrap(), None);
        assert!(std::path::Path::new(&project.path).is_dir());
        drop(store);
        std::fs::remove_file(path).unwrap();
    }
}
