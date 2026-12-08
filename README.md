# UCAL — Universal CLI Agent Launcher

UCAL is a desktop launcher and session manager for CLI coding agents (Claude
Code, Codex, Gemini CLI, Aider, OpenCode). It is not another agent: it starts
the CLIs you already have in their own PTY-backed sessions, keeps them organised
per project, and tells you when one needs your input or has exited.

**Download:** prebuilt binaries for Windows, macOS (Apple silicon) and Linux are
attached to the [latest release](https://github.com/GinHouPh/ucal/releases/latest).

The UI is a faithful port of the interactive prototype in `ucal-prototype.html`
(design schema v2: amber accent, IBM Plex Mono, top-bar tabs, session inspector,
status bar); the design contract lives in
[docs/design-schema-v2.md](docs/design-schema-v2.md), and
[docs/project-plan.md](docs/project-plan.md) records how the implementation went.

| Dark | Light |
| --- | --- |
| ![Sessions grid in the dark palette](docs/screens/sessions.png) | ![Overview in the light palette](docs/screens/overview.png) |

The Sessions grid runs one real PTY per tile, with a Compare view that only
compares what UCAL owns:

| ![Compare results](docs/screens/compare.png) |

## Two engines, one interface

The UI never talks to the platform directly. It reads an immutable `Snapshot`
and sends `Command`s through the `Engine` seam, so the same interface runs on:

- **the live engine** (default) — real PTY sessions backed by SQLite, the OS
  keychain and `agents.toml`, starting from your real workspace with no seeded
  data; and
- **the prototype engine** (`UCAL_ENGINE=prototype`) — the prototype's mock
  data and copy, for reviewing the design in isolation.

Every behaviour the live engine cannot honour is refused by name or shown as a
statement, never offered as a switch that does nothing. Telemetry does not
exist: there is no collector and terminal content is never captured.

## What works today

- **Window chrome**: a custom header replaces the native title bar — drag to
  move, double-click to maximise, and the usual minimise / maximise / close
  buttons — with invisible resize strips on every edge and corner. The compact
  header carries a chevron that folds the full-height sidebar to an icon
  strip, and the choice is remembered.
- **Sessions**: launch, quick launch, stop/restart (with confirmations),
  broadcast to selected sessions, per-session status (`running`, `idle`,
  `needs input`, `exited`, `interrupted`), and restore after a restart — killed
  sessions reopen as *interrupted* and relaunch from their stored metadata.
- **Terminal surface**: cell-accurate grid with colours and cursor, 1000
  lines of scrollback (5000 with the Extended scrollback preference; wheel
  scrolls a tile when the CLI has not taken the mouse; a keystroke returns to
  live), keyboard/paste/copy and mouse-report translation.
- **Agent registry reference**: `docs/config.md`; adapter-specific guidance:
  `docs/adapters.md`.
- **Agents**: registry in `agents.toml` with atomic validated writes, version
  checks, enable/disable, and renaming that moves referencing profiles with it.
  The registry is read at startup; after editing the file by hand, run
  **Reload the agent registry from agents.toml** in the command palette
  (Ctrl+K) to re-read it - invalid entries are refused with the agent id and
  key named, and the previous registry stays active.
- **Profiles**: reusable launch presets with extra argv, a project override,
  git-worktree isolation, and environment variables whose values live only in
  the OS keychain (Windows Credential Manager, macOS Keychain, Secret Service).
  A declaration without a value refuses the launch by name. A read-only
  profile appends the agent's `readonly_args` (declared per adapter in
  `agents.toml`) to the launch and marks the tile READ-ONLY; agents without
  that argv keep the flag advisory.
- **Projects**: SQLite-backed workspaces with pinning and validation.
- **Screenshot refresh**: `docs/screens/capture.md` documents the debug-only
  `UCAL_SHOT_PAGE`/`UCAL_SHOT_LIGHT` hooks and the capture script flow that
  keeps these images in sync with the chrome.
- **Activity**: persisted event feed with type/project/search filters and JSON
  export.
- **Command palette**: Ctrl+K (or the header search pill) opens a
  type-to-filter palette over navigation, launches, profiles and workspace
  utilities; arrow keys select, Enter runs.
- **Transcripts**: a maximized session tile exports the whole terminal history
  to a text file, and when a session exits its history is filed so the
  sessions-page search can find it later.
- **Team config**: export every agent and profile as a TOML file for a repo or
  dotfiles, and import one back — secret values never travel; variable names
  are declared and each machine fills its own keychain.
- **Usage**: per-agent token totals for the last seven days, read from the
  files the agents themselves write (today Claude Code's session logs, Codex
  CLI's rollout files, Gemini CLI's session
  files, OpenCode's SQLite storage or legacy JSON tree, and aider's opt-in
  analytics log, each deduplicated and token-mapped the way that agent
  actually writes them; the input figure never includes the
  cached part — that is the separate cache-read bucket).
  Costs appear only where an agent exposes them; UCAL never reads terminal
  content.
- **Desktop notifications**: an OS toast on *needs input* / *exited* transitions,
  independent of the in-app notice.
- **Themes**: the prototype's dark palette plus a light counterpart, switched
  live; terminal tiles keep a dark canvas in both.

## Building and running

```console
cargo build -p ucal-app
# real sessions (the default):
./target/debug/ucal-app.exe
# the prototype's demo data instead:
UCAL_ENGINE=prototype ./target/debug/ucal-app.exe
```

**Windows note**: `cmd.exe` cannot start inside a directory whose name needs
Unicode (it prints "CMD.EXE was started with the above path as the current
directory" and lands elsewhere). Launch such a project with an agent that
handles Unicode directories (PowerShell, bash) — UCAL places the launch
correctly; the shell has to support it.

On first live run UCAL writes `agents.toml` and a SQLite store under the
platform data directory (`%LOCALAPPDATA%\ucal` on Windows; `~/.local/state/ucal`
on Linux, macOS per `XDG_STATE_HOME`/`HOME`). Everything lives in that one
folder: the session store (commands, args, statuses, transcripts), the agent
registry and the per-session worktrees. There is no other retention: rows stay
until you remove them on the sessions page (**Remove session**, which also
stops a running process), transcripts are only exported when you ask
(**Export transcript** in the palette or the details modal), and deleting the
folder resets UCAL completely. Linux needs the usual X11/Wayland/GL
development packages; the CI workflow installs them.

## Install

Every release ships an archive for all three platforms, plus installers where
the platform has a packaging story:

- **Windows**: `ucal-<version>-x64.msi` — per-user install (no elevation) into
  `%LOCALAPPDATA%/Programs/UCAL`, with a Start Menu shortcut and an entry in
  Settings > Installed apps (Add/Remove Programs). The installer is silent;
  when it finishes, launch UCAL from the Start Menu.
  The MSI is currently unsigned, so SmartScreen will ask on first run; the
  release job signs it automatically once a signing certificate is configured
  for CI (see G4 in `docs/execution.md`).
- **Linux (amd64)**: `ucal-<version>-amd64.deb` — installs to `/usr/bin/ucal-app`
  with a desktop entry (`ucal.desktop`). `sudo dpkg -i ucal-<version>-amd64.deb`.
- **macOS / portable**: the tar.gz/zip archives — unpack and run the binary.

## Development

```console
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

CI runs all of the above on Windows, Ubuntu and macOS. The suite covers the
seam, both engines, the terminal parser and input translation, the store
migrations, the keychain (through an injected fake), and theme contrast floors;
the live-engine tests drive real processes.

Workspace layout:

- `crates/ucal-core` — PTY sessions, terminal parsing, SQLite store, agent
  registry, worktrees.
- `crates/ucal-app` — the egui UI, the `Engine` seam, both engines, and the
  platform integrations (keychain, notifications).

## Status

See the implementation-status table in the
[PRD](UCAL%20PRD%20Universal%20CLI%20Agent%20Launcher.md) for the honest list:
what the live engine does, what stays prototype-only, and what is deliberately
not built. The short version: everything above is wired to real sessions;
terminal tiles keep the dark palette in the light theme.

**License:** MIT (see [`LICENSE`](LICENSE)). Every dependency's license is
checked in CI (`cargo deny`); compatible with MIT.

**Processes:** quitting UCAL normally stops every agent child it started. If
UCAL itself is force-killed (for example `taskkill /F`), the OS orphaned the
children by bypassing the shutdown path - stop sessions in the app first, or
close them from your terminal.

**Network:** UCAL makes no network calls of its own. Agents need the network;
UCAL does not. There is no telemetry, no update check, no crash reporting, and
terminal content is never read, stored anywhere but the local store, or sent
anywhere.

State and export files (the SQLite store, `agents.toml`, transcript and
activity exports) are created owner-only on Unix (`0600`); on Windows they sit
under the user profile directory, whose default ACL already restricts them to
the current user.

Secrets never touch SQLite, `agents.toml`, logs or notifications. Agents run
with your own permissions; UCAL never escalates them.
