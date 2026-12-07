//! The measurement harness behind `docs/measurements.md` (checklist D1).
//!
//! Runs against the real live engine — real PTYs, real store, release build:
//!
//! ```text
//! cargo test --release -p ucal-app --test measurements -- --ignored --nocapture
//! ```
//!
//! The tests are `#[ignore]` so CI never pays for them; the results they
//! print are transcribed into `docs/measurements.md` together with the
//! machine and OS they were taken on.

use std::time::{Duration, Instant};

use crate::engine::{Command, Engine, EngineEvent, SessionStatus};
use crate::live_engine::LiveEngine;
use ucal_core::SqliteStore;

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "ucal-measure-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn shell_executable() -> &'static str {
    if cfg!(windows) {
        "cmd.exe"
    } else {
        "sh"
    }
}

fn engine_with_sessions(count: usize) -> (LiveEngine, Vec<String>) {
    let dir = temp_dir("sessions");
    let store = SqliteStore::open(dir.join("measure.sqlite3")).unwrap();
    let registry = ucal_core::AgentRegistry::parse(&format!(
        "[agents.sh]\nname = \"Shell\"\nexecutable = \"{}\"\nargs = []\n",
        shell_executable()
    ))
    .unwrap();
    let mut engine = LiveEngine::new(store, registry);
    let project = engine.snapshot().projects[0].id.clone();
    let mut ids = Vec::new();
    for index in 0..count {
        let command = if index == 0 {
            Command::Launch {
                agent: "sh".into(),
                project: project.clone(),
                profile: String::new(),
                label: format!("measure {index}"),
            }
        } else {
            // Past the shared-folder gate: the measurements deliberately
            // share one checkout, which is what the NFR describes.
            Command::LaunchAnyway {
                agent: "sh".into(),
                project: project.clone(),
                profile: String::new(),
                label: format!("measure {index}"),
            }
        };
        let events = engine.dispatch(command);
        let EngineEvent::SessionCreated(id) = &events[0] else {
            panic!("expected a session, got {events:?}");
        };
        ids.push(id.clone());
    }
    (engine, ids)
}

fn pump_until(engine: &mut LiveEngine, done: impl Fn(&LiveEngine) -> bool) -> bool {
    for _ in 0..600 {
        engine.tick();
        if done(engine) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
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

/// NFR-2/F5-1: time from dispatching a launch to the session being live.
#[test]
#[ignore]
fn launch_overhead() {
    for count in [1usize, 10] {
        let (mut engine, ids) = engine_with_sessions(count);
        let runs = 5;
        let mut total = Duration::ZERO;
        let mut id = ids[0].clone();
        for run in 0..runs {
            engine.dispatch(Command::StopSession { id: id.clone() });
            assert!(pump_until(&mut engine, |engine| engine
                .snapshot()
                .sessions
                .iter()
                .find(|session| session.id == id)
                .is_some_and(|session| !session.status.is_active())));
            let started = Instant::now();
            // LaunchAnyway measures the launch path itself; the shared-
            // folder gate would hold a plain restart while the other
            // sessions keep running, which is deliberate product behaviour,
            // not launch cost.
            let events = engine.dispatch(Command::LaunchAnyway {
                agent: "sh".into(),
                project: engine.snapshot().projects[0].id.clone(),
                profile: String::new(),
                label: format!("measure relaunch {run}"),
            });
            assert!(
                events
                    .iter()
                    .any(|event| matches!(event, EngineEvent::SessionCreated(_))),
                "the relaunch produced nothing: {events:?}"
            );
            total += started.elapsed();
            if let EngineEvent::SessionCreated(new_id) = &events[0] {
                id = new_id.clone();
            }
            assert!(pump_until(&mut engine, |engine| engine
                .snapshot()
                .sessions
                .iter()
                .find(|session| session.id == id)
                .is_some_and(|session| session.status.is_active())));
        }
        println!(
            "launch_overhead sessions={} mean={}ms over {} runs (dispatch to SessionCreated)",
            count,
            total.as_millis() as f64 / runs as f64,
            runs
        );
        for sid in &ids {
            engine.dispatch(Command::StopSession { id: sid.clone() });
        }
        engine.dispatch(Command::StopSession { id });
    }
}

/// NFR-3/F3-1: process memory of the engine holding 10 live sessions.
#[test]
#[ignore]
fn memory_with_10_sessions() {
    let (mut engine, ids) = engine_with_sessions(10);
    assert!(pump_until(&mut engine, |engine| engine
        .snapshot()
        .sessions
        .iter()
        .all(|session| session.status == SessionStatus::Running)));
    // Drain any banner output so the measurement sees steady state, then
    // hold long enough for the external sampler (PowerShell) to read this
    // process's working set.
    std::thread::sleep(Duration::from_millis(500));
    println!(
        "memory_with_10_sessions ready pid={} sessions=10 (sample externally, see docs/measurements.md)",
        std::process::id()
    );
    std::thread::sleep(Duration::from_millis(4_000));
    for id in &ids {
        engine.dispatch(Command::StopSession { id: id.clone() });
    }
}

/// NFR-4/F3-4: keystroke-to-echo latency with 10 live sessions.
#[test]
#[ignore]
fn keystroke_to_echo_with_10_sessions() {
    let (mut engine, ids) = engine_with_sessions(10);
    assert!(pump_until(&mut engine, |engine| engine
        .snapshot()
        .sessions
        .iter()
        .all(|session| session.status.is_active())));
    let runs = 20;
    let mut worst = Duration::ZERO;
    let mut total = Duration::ZERO;
    for run in 0..runs {
        let id = &ids[run % ids.len()];
        let token = format!("echo-metric-{run}");
        let started = Instant::now();
        engine.dispatch(Command::WriteInput {
            session: id.clone(),
            bytes: format!("echo {token}\r").into_bytes(),
        });
        let echoed = pump_until(&mut engine, |engine| screen(engine, id).contains(&token));
        let elapsed = started.elapsed();
        assert!(echoed, "the token never echoed back");
        total += elapsed;
        worst = worst.max(elapsed);
    }
    println!(
        "keystroke_to_echo sessions=10 mean={}ms worst={}ms over {} runs",
        total.as_millis() as f64 / runs as f64,
        worst.as_millis() as f64,
        runs
    );
    for id in &ids {
        engine.dispatch(Command::StopSession { id: id.clone() });
    }
}

/// NFR-5: the layout preference is saved when it changes, not on exit.
#[test]
#[ignore]
fn layout_save_on_change() {
    let dir = temp_dir("layout");
    let store = SqliteStore::open(dir.join("measure.sqlite3")).unwrap();

    let mut store = store;
    let runs = 20;
    let mut total = Duration::ZERO;
    let layouts = [
        ucal_core::LiveLayout::Focus,
        ucal_core::LiveLayout::SplitVertical,
    ];
    let mut writes = 0usize;
    for _ in 0..runs {
        for layout in layouts {
            let started = Instant::now();
            store.set_live_layout(layout).unwrap();
            total += started.elapsed();
            writes += 1;
        }
    }
    println!(
        "layout_save_on_change mean={}ms over {} store writes (the app saves the layout when it changes)",
        total.as_millis() as f64 / writes as f64,
        writes
    );
}

/// NFR-1: cold start is measured outside this harness, on the real binary:
/// PowerShell samples process start to first window handle. The command and
/// the numbers live in `docs/measurements.md`.
#[test]
#[ignore]
fn cold_start_note() {
    println!("cold_start is measured on the packaged binary; see docs/measurements.md");
}
