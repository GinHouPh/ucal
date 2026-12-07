# UCAL measurements (checklist D1 / NFR-1..5, F2-3, F3-1, F3-4, F5-3)

One measurement pass over the release build. Machine and OS recorded below;
the engine-level numbers come from the committed harness
(`crates/ucal-app/src/measurements.rs`, `#[ignore]`d tests so CI stays fast):

```
cargo test --release -p ucal-app --bin ucal-app -- --ignored --nocapture \
    launch_overhead memory_with_10_sessions keystroke_to_echo_with_10_sessions \
    layout_save_on_change
```

## Machine and OS

| | |
|---|---|
| OS | Windows 11 Home Single Language (build 10.0.26300.0) |
| CPU | 12th Gen Intel(R) Core(TM) i5-1235U, 12 logical processors |
| RAM | 15.7 GiB |
| Toolchain | rustc/cargo 1.99.1, release profile, egui/eframe 0.33.3 |

## Cold start (NFR-1)

Time from `Process.Start` to the first window handle, fresh profile each run
(`LOCALAPPDATA` pointed at an empty temp dir), measured from a PowerShell
harness that samples every 5 ms:

| Engine | Runs (ms) | Mean |
|---|---|---|
| Default (prototype data) | 172, 181, 124, 126, 122 | ~145 ms |
| `UCAL_ENGINE=live` | 128, 133, 111, 130, 130 | ~126 ms |

Both engines open a window in well under 200 ms; the live engine's registry
and store load adds nothing measurable.

## Launch overhead (NFR-2/F5-1)

Dispatch of `Command::LaunchAnyway` to the `SessionCreated` event — registry
lookup, PTY (ConPTY) spawn, first poll. Mean over 5 runs per engine size,
release harness:

| Sessions already live | Mean |
|---|---|
| 1 | 26.4 ms |
| 10 | 29.6 ms |

Scaling from 1 to 10 live sessions costs ~3 ms per launch; the PTY spawn
dominates and does not degrade with session count.

## Memory with 10 sessions (NFR-3/F3-1)

Engine process working set / private bytes with 10 live shell sessions
(real PTYs, each with its own 1000-line scrollback parser), sampled
externally at steady state (PowerShell `Get-Process`, three runs):

| | Working set | Private bytes |
|---|---|---|
| Harness process, 10 sessions | 13.4–13.7 MiB | 6.9–7.6 MiB |

The child `cmd.exe` processes live outside UCAL's process (~3–5 MiB each on
this machine) and are not counted. The engine-side cost of ten sessions is
roughly 0.7 MiB private per session including scrollback.

## Keystroke-to-echo with 10 sessions (NFR-4/F3-4)

Dispatch of `Command::WriteInput` (`echo <token>\r`) until the token appears
in that session's grid, cycled across all 10 sessions, 20 runs:

| | Mean | Worst |
|---|---|---|
| 10 live sessions | 41–47 ms | 56–60 ms |

The round trip includes the PTY write, the child shell's echo, the read
thread, the vt100 parse and the poll cycle (33 ms tick), so the number is
bounded by the poll interval rather than the input path.

## Layout save on change (NFR-5/F3-4)

`SqliteStore::set_live_layout` writes synchronously when the layout changes
(not on exit). Mean over 40 store writes in the release harness:

| | Mean |
|---|---|
| `set_live_layout` (one SQLite row update) | 5.3–6.6 ms |

## What is not measured here

- UI-frame timings (the harness drives the engine seam, not the egui paint
  loop); the audit in `docs/ux-visual/` covers layout geometry instead.
- Flood/resize behaviour is D4's separate automated pass.
- The `sessions=10` figures use the live engine's real PTYs but run inside
  the test harness, not the packaged binary; cold start is the packaged
  binary measured externally.
