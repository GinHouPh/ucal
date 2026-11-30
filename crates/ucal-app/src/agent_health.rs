use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};
use ucal_core::{executable_available, AgentDefinition};

const VERSION_CHECK_TIMEOUT: Duration = Duration::from_secs(5);
const VERSION_OUTPUT_LIMIT: usize = 4096;
const VERSION_TOKEN_LIMIT: usize = 64;
const OUTPUT_DRAIN_TIMEOUT: Duration = Duration::from_millis(250);
const PROCESS_POLL_INTERVAL: Duration = Duration::from_millis(25);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentHealthStatus {
    Checking,
    Missing,
    Available,
    Version(String),
    Error(String),
}

impl AgentHealthStatus {
    pub fn display_text(&self) -> String {
        match self {
            Self::Checking => "Checking...".into(),
            Self::Missing => "Missing executable".into(),
            Self::Available => "Available".into(),
            Self::Version(version) => format!("Version {version}"),
            Self::Error(error) => format!("Error: {error}"),
        }
    }
}

pub struct AgentHealthResult {
    pub generation: u64,
    pub agent_id: String,
    pub status: AgentHealthStatus,
}

struct AgentHealthRequest {
    generation: u64,
    agent_id: String,
    agent: AgentDefinition,
}

pub struct AgentHealthWorker {
    sender: Option<Sender<AgentHealthRequest>>,
    results: Receiver<AgentHealthResult>,
    startup_error: Option<String>,
}

impl AgentHealthWorker {
    pub fn new() -> Self {
        let (sender, requests) = mpsc::channel::<AgentHealthRequest>();
        let (result_sender, results) = mpsc::channel::<AgentHealthResult>();
        match thread::Builder::new()
            .name("ucal-agent-health".into())
            .spawn(move || {
                for request in requests {
                    let status = check_agent_health(&request.agent, &ProcessVersionCommandRunner);
                    let _ = result_sender.send(AgentHealthResult {
                        generation: request.generation,
                        agent_id: request.agent_id,
                        status,
                    });
                }
            }) {
            Ok(_) => Self {
                sender: Some(sender),
                results,
                startup_error: None,
            },
            Err(error) => Self {
                sender: None,
                results,
                startup_error: Some(format!("could not start health checker: {error}")),
            },
        }
    }

    pub fn enqueue(
        &self,
        generation: u64,
        agent_id: String,
        agent: AgentDefinition,
    ) -> Result<(), String> {
        let Some(sender) = &self.sender else {
            return Err(self
                .startup_error
                .clone()
                .unwrap_or_else(|| "health checker is unavailable".into()));
        };
        sender
            .send(AgentHealthRequest {
                generation,
                agent_id,
                agent,
            })
            .map_err(|_| "health checker stopped".into())
    }

    pub fn try_recv(&self) -> Option<AgentHealthResult> {
        self.results.try_recv().ok()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VersionCheckFailure {
    SpawnFailed,
    TimedOut,
    Exited(i32),
    OutputTooLarge,
    OutputReadFailed,
    VersionNotFound,
}

trait VersionCommandRunner {
    fn run(
        &self,
        executable: &str,
        args: &[String],
        timeout: Duration,
    ) -> Result<Vec<u8>, VersionCheckFailure>;
}

struct ProcessVersionCommandRunner;

impl VersionCommandRunner for ProcessVersionCommandRunner {
    fn run(
        &self,
        executable: &str,
        args: &[String],
        timeout: Duration,
    ) -> Result<Vec<u8>, VersionCheckFailure> {
        let mut command = Command::new(executable);
        command
            .args(args)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
        }
        #[cfg(windows)]
        for key in ["PATHEXT", "SYSTEMROOT", "WINDIR", "TEMP", "TMP"] {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }

        let mut child = command
            .spawn()
            .map_err(|_| VersionCheckFailure::SpawnFailed)?;
        let stdout = child
            .stdout
            .take()
            .ok_or(VersionCheckFailure::OutputReadFailed)?;
        let (stdout_sender, stdout_receiver) = mpsc::channel::<io::Result<(Vec<u8>, bool)>>();
        if thread::Builder::new()
            .name("ucal-version-output".into())
            .spawn(move || {
                let _ = stdout_sender.send(read_bounded_output(stdout));
            })
            .is_err()
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(VersionCheckFailure::OutputReadFailed);
        }

        let deadline = Instant::now() + timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if Instant::now() < deadline => thread::sleep(PROCESS_POLL_INTERVAL),
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(VersionCheckFailure::SpawnFailed);
                }
            }
        };
        let output = stdout_receiver
            .recv_timeout(OUTPUT_DRAIN_TIMEOUT)
            .map_err(|_| VersionCheckFailure::OutputReadFailed)?
            .map_err(|_| VersionCheckFailure::OutputReadFailed)?;
        let Some(status) = status else {
            return Err(VersionCheckFailure::TimedOut);
        };
        if !status.success() {
            return Err(VersionCheckFailure::Exited(status.code().unwrap_or(-1)));
        }
        let (output, exceeded_limit) = output;
        if exceeded_limit {
            return Err(VersionCheckFailure::OutputTooLarge);
        }
        Ok(output)
    }
}

fn read_bounded_output(mut reader: impl Read) -> io::Result<(Vec<u8>, bool)> {
    let mut output = Vec::with_capacity(VERSION_OUTPUT_LIMIT);
    let mut buffer = [0; 512];
    let mut exceeded_limit = false;
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            return Ok((output, exceeded_limit));
        }
        let remaining = VERSION_OUTPUT_LIMIT.saturating_sub(output.len());
        let captured = read.min(remaining);
        output.extend_from_slice(&buffer[..captured]);
        exceeded_limit |= captured < read;
    }
}

fn check_agent_health(
    agent: &AgentDefinition,
    runner: &impl VersionCommandRunner,
) -> AgentHealthStatus {
    if !executable_available(&agent.executable) {
        return AgentHealthStatus::Missing;
    }
    let Some(args) = agent
        .version_check
        .as_deref()
        .filter(|args| !args.is_empty())
    else {
        return AgentHealthStatus::Available;
    };
    match runner.run(&agent.executable, args, VERSION_CHECK_TIMEOUT) {
        Ok(output) => match extract_safe_version(&output) {
            Ok(version) => AgentHealthStatus::Version(version),
            Err(error) => AgentHealthStatus::Error(error.to_string()),
        },
        Err(error) => AgentHealthStatus::Error(error.to_string()),
    }
}

fn extract_safe_version(output: &[u8]) -> Result<String, VersionCheckFailure> {
    let is_continuation =
        |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'+' | b'-');
    for start in 0..output.len() {
        let mut cursor = start;
        if matches!(output[cursor], b'v' | b'V')
            && output.get(cursor + 1).is_some_and(u8::is_ascii_digit)
        {
            cursor += 1;
        } else if !output[cursor].is_ascii_digit() {
            continue;
        }
        if start > 0 && is_continuation(output[start - 1]) {
            continue;
        }
        while output.get(cursor).is_some_and(u8::is_ascii_digit) {
            cursor += 1;
        }
        let mut has_separator = false;
        while output.get(cursor) == Some(&b'.')
            && output.get(cursor + 1).is_some_and(u8::is_ascii_digit)
        {
            has_separator = true;
            cursor += 1;
            while output.get(cursor).is_some_and(u8::is_ascii_digit) {
                cursor += 1;
            }
        }
        if has_separator
            && cursor - start <= VERSION_TOKEN_LIMIT
            && !output
                .get(cursor)
                .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'.')
        {
            return Ok(String::from_utf8_lossy(&output[start..cursor]).into_owned());
        }
    }
    Err(VersionCheckFailure::VersionNotFound)
}

impl std::fmt::Display for VersionCheckFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SpawnFailed => formatter.write_str("could not start version check"),
            Self::TimedOut => formatter.write_str("version check timed out after 5 seconds"),
            Self::Exited(code) => write!(formatter, "version check exited with status {code}"),
            Self::OutputTooLarge => formatter.write_str("version output exceeded the 4 KiB limit"),
            Self::OutputReadFailed => formatter.write_str("could not read version output"),
            Self::VersionNotFound => {
                formatter.write_str("version output did not contain a safe version number")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct FakeRunner {
        result: Result<Vec<u8>, VersionCheckFailure>,
        invocation: Mutex<Option<(String, Vec<String>, Duration)>>,
    }

    impl FakeRunner {
        fn returning(result: Result<Vec<u8>, VersionCheckFailure>) -> Self {
            Self {
                result,
                invocation: Mutex::new(None),
            }
        }
    }

    impl VersionCommandRunner for FakeRunner {
        fn run(
            &self,
            executable: &str,
            args: &[String],
            timeout: Duration,
        ) -> Result<Vec<u8>, VersionCheckFailure> {
            *self.invocation.lock().unwrap() = Some((executable.into(), args.to_vec(), timeout));
            self.result.clone()
        }
    }

    fn available_agent(version_check: Option<Vec<String>>) -> AgentDefinition {
        AgentDefinition {
            name: "Test agent".into(),
            executable: std::env::current_exe().unwrap().display().to_string(),
            args: vec![],
            version_check,
            waiting_for_input: vec![],
        }
    }

    #[test]
    fn health_check_passes_version_argv_without_shell_splitting_and_only_returns_version() {
        let agent = available_agent(Some(vec![
            "--version".into(),
            "two words".into(),
            "; $HOME".into(),
        ]));
        let runner = FakeRunner::returning(Ok(
            b"Test Agent v3.4.5 (private output should not be shown)".to_vec(),
        ));

        let status = check_agent_health(&agent, &runner);
        assert_eq!(status, AgentHealthStatus::Version("v3.4.5".into()));
        assert_eq!(
            *runner.invocation.lock().unwrap(),
            Some((
                agent.executable,
                vec!["--version".into(), "two words".into(), "; $HOME".into()],
                VERSION_CHECK_TIMEOUT
            ))
        );
    }

    #[test]
    fn health_check_maps_timeout_spawn_failure_exit_and_unrecognized_output() {
        let agent = available_agent(Some(vec!["--version".into()]));
        let cases = [
            (
                Err(VersionCheckFailure::TimedOut),
                AgentHealthStatus::Error("version check timed out after 5 seconds".into()),
            ),
            (
                Err(VersionCheckFailure::SpawnFailed),
                AgentHealthStatus::Error("could not start version check".into()),
            ),
            (
                Err(VersionCheckFailure::Exited(9)),
                AgentHealthStatus::Error("version check exited with status 9".into()),
            ),
            (
                Ok(b"version unavailable".to_vec()),
                AgentHealthStatus::Error(
                    "version output did not contain a safe version number".into(),
                ),
            ),
        ];
        for (result, expected) in cases {
            assert_eq!(
                check_agent_health(&agent, &FakeRunner::returning(result)),
                expected
            );
        }
    }

    #[test]
    fn health_check_reports_missing_and_available_without_a_version_check() {
        let missing = AgentDefinition {
            executable: std::env::temp_dir()
                .join("ucal-executable-that-does-not-exist")
                .display()
                .to_string(),
            ..available_agent(None)
        };
        assert_eq!(
            check_agent_health(&missing, &FakeRunner::returning(Ok(vec![]))),
            AgentHealthStatus::Missing
        );

        let available = available_agent(None);
        assert_eq!(
            check_agent_health(&available, &FakeRunner::returning(Ok(vec![]))),
            AgentHealthStatus::Available
        );
    }

    #[test]
    fn version_output_is_limited_and_version_extraction_ignores_surrounding_text() {
        assert_eq!(
            extract_safe_version(b"Codex CLI 1.2.3-beta+build"),
            Ok("1.2.3".into())
        );
        assert_eq!(
            extract_safe_version(format!("1.{}", "2".repeat(VERSION_TOKEN_LIMIT)).as_bytes()),
            Err(VersionCheckFailure::VersionNotFound)
        );
        assert_eq!(
            read_bounded_output(&b"abc"[..]).unwrap(),
            (b"abc".to_vec(), false)
        );
        let large = vec![b'x'; VERSION_OUTPUT_LIMIT + 1];
        let (captured, exceeded) = read_bounded_output(&large[..]).unwrap();
        assert_eq!(captured.len(), VERSION_OUTPUT_LIMIT);
        assert!(exceeded);
    }
}
