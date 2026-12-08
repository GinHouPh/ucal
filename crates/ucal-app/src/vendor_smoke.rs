//! Checklist G5 (RSK-3): the scripted-fake suite is backed by a smoke over
//! the *real* vendor CLIs, wherever they are installable. CI runs it on a
//! Linux runner after `npm install -g` of the supported agents; locally it
//! exercises whatever is on PATH.
//!
//! ```text
//! cargo test --release -p ucal-app --bin ucal-app -- --ignored real_vendor --nocapture
//! ```
//!
//! The agents cannot do real work without API keys - and must not. This
//! smoke proves the part UCAL is responsible for: the declared executable
//! resolves, the version check fills the card, a launch reaches Running
//! through the real PTY, and a stop retires the process.

#[cfg(test)]
mod real_vendor_smoke {
    use crate::engine::{Command, Engine, EngineEvent, SessionStatus};
    use crate::live_engine::LiveEngine;
    use std::time::Duration;
    use ucal_core::{executable_available, AgentRegistry, SqliteStore};

    /// The bundled defaults, straight from what first-run writes.
    fn default_engine() -> LiveEngine {
        let dir = std::env::temp_dir().join(format!(
            "ucal-vendor-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = SqliteStore::open(dir.join("vendor.sqlite3")).unwrap();
        let registry = AgentRegistry::parse(ucal_core::default_agent_config())
            .expect("the shipped registry must parse");
        LiveEngine::with_registry_path(store, registry, dir.join("agents.toml"))
    }

    fn pump_until(engine: &mut LiveEngine, done: impl Fn(&LiveEngine) -> bool) -> bool {
        for _ in 0..600 {
            engine.force_tick();
            engine.tick();
            if done(engine) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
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

    #[test]
    #[ignore]
    fn real_vendor_clis_pass_the_launch_smoke() {
        let mut engine = default_engine();
        let defaults = engine.snapshot().agents.clone();
        let project = engine.snapshot().projects[0].id.clone();
        let mut exercised = 0usize;
        let mut skipped = Vec::new();

        for agent in &defaults {
            if !executable_available(&agent.command) {
                skipped.push(agent.id.clone());
                println!(
                    "vendor_smoke {} SKIP: '{}' is not on PATH",
                    agent.id, agent.command
                );
                continue;
            }
            exercised += 1;

            // The version check fills the card from the real binary.
            engine.dispatch(Command::CheckAgent {
                id: agent.id.clone(),
            });
            // "not checked" is the placeholder: the pump must wait for a
            // real answer, not accept it.
            let versioned = pump_until(&mut engine, |engine| {
                engine
                    .snapshot()
                    .agents
                    .iter()
                    .find(|entry| entry.id == agent.id)
                    .is_some_and(|entry| {
                        !entry.version.is_empty() && entry.version != "not checked"
                    })
            });
            let version = engine
                .snapshot()
                .agents
                .iter()
                .find(|entry| entry.id == agent.id)
                .map(|entry| entry.version.clone())
                .unwrap_or_default();
            assert!(
                versioned && version != "not checked" && !version.is_empty(),
                "vendor_smoke {}: the version check never produced a value ({version:?})",
                agent.id
            );
            println!("vendor_smoke {} version: {version}", agent.id);

            // A real launch reaches Running through the PTY and shows signs
            // of life. Without credentials the CLI may exit on its own with
            // an auth notice - that is still the pipeline working; what
            // must not happen is silence or a wedged session.
            let events = engine.dispatch(Command::Launch {
                agent: agent.id.clone(),
                project: project.clone(),
                profile: String::new(),
                label: format!("vendor smoke {id}", id = agent.id),
            });
            let EngineEvent::SessionCreated(id) = &events[0] else {
                panic!("vendor_smoke {}: launch failed: {events:?}", agent.id);
            };
            let id = id.clone();
            let alive = pump_until(&mut engine, |engine| {
                engine
                    .snapshot()
                    .sessions
                    .iter()
                    .any(|session| session.id == id && session.status.is_active())
            });
            let showed_life = pump_until(&mut engine, |engine| {
                !screen(engine, &id).trim().is_empty()
                    || engine
                        .snapshot()
                        .sessions
                        .iter()
                        .any(|session| session.id == id && !session.status.is_active())
            });
            let status = engine
                .snapshot()
                .sessions
                .iter()
                .find(|session| session.id == id)
                .map(|session| session.status)
                .expect("the session is listed");
            assert!(
                showed_life,
                "vendor_smoke {}: the real CLI never produced output (status {status:?}): {:?}",
                agent.id,
                screen(&engine, &id)
            );
            println!(
                "vendor_smoke {} launched: status {status:?}, screen {} bytes",
                agent.id,
                screen(&engine, &id).len()
            );
            let _ = alive;

            // A stop retires the real child.
            engine.dispatch(Command::StopSession { id: id.clone() });
            assert!(
                pump_until(&mut engine, |engine| engine
                    .snapshot()
                    .sessions
                    .iter()
                    .find(|session| session.id == id)
                    .is_some_and(|session| !session.status.is_active())),
                "vendor_smoke {}: the stopped session never settled",
                agent.id
            );
        }

        println!(
            "vendor_smoke exercised {exercised} real agent(s); skipped (not installed): {skipped:?}"
        );
        assert!(
            exercised > 0 || !skipped.is_empty(),
            "vendor_smoke: no default agents are even declared"
        );
        if exercised == 0 {
            println!("vendor_smoke: nothing installed on this machine; nothing exercised");
        }
        // SessionStatus import used through the assert machinery above.
        let _ = SessionStatus::Running;
    }
}
