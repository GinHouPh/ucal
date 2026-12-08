# UCAL PRD: Universal CLI Agent Launcher

Nov 29, 2026 · @Demkhogin Haokip

## 1. Overview

UCAL is a desktop app that launches and manages any number of CLI coding agents (Claude Code, Codex CLI, Gemini CLI, Aider, OpenCode and others) from one window, with one configuration, one session list and one place to see what every agent is doing.

**Current repository state.** The repository now contains both the browser-based prototype described below and a native Rust implementation (`crates/ucal-app` + `crates/ucal-core`). The prototype remains the visual source of truth; the Rust app reproduces its layout and runs either on the prototype's mock data or, with `UCAL_ENGINE=live`, on real PTY sessions backed by SQLite and the OS keychain. Section 20 tracks exactly which behaviours are implemented, which are prototype-only and which are deferred, so this document can be read against the code.

**The problem.** Each coding agent ships as its own CLI with its own install, login, config and terminal tab. Developers who use two or more end up with a pile of terminal windows, lose track of which agent is working in which repo, re-enter setup per tool and cannot compare results.

**The vision.** One launcher that treats every CLI agent as a plug-in: pick a project, pick an agent (or several), and work. UCAL wraps the real, unmodified CLIs, so users keep each agent's full features and get a shared layer for launching, sessions, status and settings on top.

## 2. Goals and non-goals

UCAL succeeds if launching and juggling several CLI agents feels faster and calmer than using separate terminals.

**Goals**

- Launch any supported agent in a chosen project folder in 3 clicks or fewer, and under 1 second excluding the agent's own startup.
- Run 10 or more concurrent sessions with no input lag.
- Add a new agent through a config entry, with no code change.
- Show a live status for every session (running, idle, waiting for input, exited, errored).
- Restore sessions and layout after a restart or crash.
- Keep every agent's TUI rendering exactly as it would in a native terminal.

**Non-goals**

- Not a new coding agent or a replacement for any existing one.
- Not an LLM gateway, proxy or API-key reseller.
- Not an IDE or code editor.
- No re-implementation of agent features; UCAL never patches or forks the CLIs it launches.

## 3. Target users

The primary user is a developer who already runs two or more CLI coding agents and feels the friction of switching between them.

| Persona | Who they are | What they need from UCAL |
| --- | --- | --- |
| Multi-agent developer (primary) | Uses different agents for different tasks or compares them on the same task | One window, fast switching, parallel sessions, side-by-side comparison |
| Agent evaluator | Engineer or tech lead choosing which agent to adopt | Same prompt to many agents, comparable transcripts, usage view |
| Team or IT admin | Standardizes developer tooling across machines | Shareable agent config, install and version checks, no secrets in plain text |
| Newcomer | Wants to try CLI agents without setup pain | Guided install, detected agents, sensible defaults |

## 4. User stories and core workflow

The core workflow is: open a project, launch one or more agents, monitor them, and come back to results later.

**User stories**

1. As a developer, I open a project folder and launch my usual agent with one click, so I skip typing paths and commands.
2. As a developer, I run three agents in three panes on the same repo, so I can compare approaches.
3. As a developer, I get a notification when an agent is waiting for my input, so I can work elsewhere meanwhile.
4. As a developer, I close the app and reopen it to find my sessions and layout restored, so I never lose context.
5. As an evaluator, I send one prompt to several agents at once and view their outputs side by side.
6. As an admin, I define agents and profiles once in a shared config file, so every machine launches them the same way.

**Core workflow**

1. Choose or add a project folder.
2. Pick an agent (or a saved agent group) from the launcher.
3. UCAL starts the agent in its own terminal session, in that folder, with the right profile and environment.
4. Watch status badges across all sessions; click one to focus it.
5. Close or detach; reopen later and resume.

## 5. Functional requirements

P0 is the MVP; P1 follows in the first major release; P2 is later.

| ID | Requirement | Priority |
| --- | --- | --- |
| F1 | Agent registry: define each agent in config (name, command, args, env, working dir, install check) | P0 |
| F2 | One-click launch of an agent in a chosen project folder, inside an embedded terminal | P0 |
| F3 | Multiple concurrent sessions, with tabs and split panes | P0 |
| F4 | Session status detection (running, idle, waiting for input, exited, errored) with desktop notifications | P0 |
| F5 | Session persistence: restore layout, folders and agents after restart; relaunch or reattach | P0 |
| F6 | Project workspaces: pinned and recent folders, default agents per project | P1 |
| F7 | Install and health check: detect installed agents and versions, show install or update steps | P1 |
| F8 | Per-agent profiles and environment variables, with secrets stored in the OS keychain | P1 |
| F9 | Broadcast prompt: send one prompt to several sessions and compare outputs side by side | P1 |
| F10 | Optional git worktree per session so parallel agents do not overwrite each other | P1 |
| F11 | Command palette and keyboard-first navigation | P1 |
| F12 | Searchable session history and transcript export | P2 |
| F13 | Usage and cost view where an agent exposes it | P2 |
| F14 | Shareable team config (agents, profiles) as a file in a repo or dotfiles | P2 |
| F15 | Plugin API for custom agent adapters and status parsers | P2 |

## 6. Non-functional requirements

Terminal fidelity and isolation matter most, because UCAL fails if an agent looks or behaves worse than in a plain terminal. The numeric targets below are proposals to validate with a prototype.

- **Performance:** cold start under 2 seconds; session launch under 1 second excluding the agent's own startup; UCAL's own overhead under 500 MB with 10 sessions open.
- **Terminal fidelity:** full ANSI, 256-color and truecolor, Unicode, mouse, bracketed paste and live resize, so each agent's TUI renders as it does natively.
- **Isolation and reliability:** one PTY per session; a crash or hang in one agent never affects others or the app. Layout state is saved on every change.
- **Platforms:** Windows 11 (ConPTY), macOS and Linux, with Windows treated as first-class from day one.
- **Security and privacy:** secrets live in the OS keychain and are never written to logs or config files; transcripts stay local; no telemetry of terminal content; agents run with the user's own permissions and UCAL never escalates them.
- **Offline:** UCAL itself works fully offline; only the agents need a network.
- **Extensibility:** adding an agent requires only a config entry in the common case.

## 7. Technical approach

UCAL is a thin shell around real terminals: it starts each agent as an unmodified child process in its own PTY and adds launching, status and settings around it.

&#91;embedded content: UCAL architecture · UI, core, agent CLIs\]

The UI never talks to an agent directly; the session manager owns every PTY (ConPTY on Windows), so one crashed agent cannot take down another.

**Production stack decision**

UCAL must be implemented as a native Rust application. The user-facing UI, application services, session manager, configuration, persistence, terminal integration and agent adapters are written in Rust. Electron and JavaScript/TypeScript application code are not permitted.

- **Native UI:** evaluate `egui/eframe` or `iced` as the primary Rust UI toolkit. The chosen toolkit must support Unicode, keyboard navigation, native menus, desktop notifications and a sufficiently flexible terminal widget or custom terminal surface.
- **Terminal implementation:** use a Rust PTY library such as `portable-pty`, with ConPTY on Windows and Unix PTY APIs on macOS/Linux.
- **Terminal emulation:** use a Rust terminal emulator/parser such as `alacritty_terminal`, or a maintained equivalent, so ANSI, UTF-8, alternate screen, cursor state and resize behavior remain native Rust responsibilities.
- **Concurrency:** use Tokio or a comparable Rust async runtime for process supervision, PTY I/O and UI-to-core communication.
- **Local storage:** use SQLite through `sqlx` or `rusqlite`, and keyring integration through `keyring-rs` for secrets. SQLite and system keychain implementations may contain platform-native code or native libraries, but UCAL application code and data logic remain Rust.
- **Agent adapters:** TOML/YAML agent definitions mapped to typed Rust structures. Optional status parsers are Rust modules or safe declarative rules, not shell/Python plugins in the MVP.
- **Native platform integration:** use ConPTY and Windows APIs on Windows, Unix APIs on macOS/Linux, and OS notification/keychain integration through Rust crates or thin platform bindings.
- **Distribution:** Cargo workspace crates, platform-native installers, signed binaries, and cross-platform CI. This is a Rust application; "pure Rust" means no JavaScript/TypeScript UI or Electron runtime, not an impossible prohibition on RustOS bindings or cryptography/compression/platform libraries.

**Illustrative agent adapter**

```toml
[agent.claude-code]
name = "Claude Code"
command = "claude"
args = []
version_check = "claude --version"
profile = "default"
```

## 7A. Current prototype implementation

The current implementation is `ucal_full_interactive_prototype_v3.html`, a self-contained HTML/CSS/JavaScript prototype.

### Implemented in the prototype

- **Workspace shell:** top navigation, collapsible sidebar, project navigation and page routing.
- **Overview dashboard:** workspace and project summaries, active-session cards, quick launch, broadcast input, recent activity and selected-session focus.
- **Session management:** searchable and filterable session registry with agent, project, status, branch and duration fields.
- **Live session workspace:** project selector, split/stacked/2-up/2×2/3×2/focus layouts, session tiles and maximize/back-to-grid controls.
- **Agent library:** configured agent cards, detection state, versions, enable/disable controls and add/edit/configure flows.
- **Projects:** add/edit/pin project workspaces and project-level session counts.
- **Profiles:** create/edit/read-only/worktree-profile concepts and profile selection.
- **Settings:** restore, notification, sound, close-confirmation, worktree-warning, telemetry and theme preferences.
- **Prototype interactions:** adding sessions/projects/agents/profiles, stopping/restarting sessions, filtering activity and exporting a JSON activity snapshot.

### Prototype data and execution model

The prototype uses a module-level `state` object for projects, agents, sessions, activities, profiles and settings. Pages are regenerated from that state and user interactions update DOM and state in the browser. Data is lost on refresh because no storage adapter is connected.

The prototype intentionally simulates operations:

- A launch creates a JavaScript session record; it does not execute a CLI or create a PTY.
- Status values and progress are seeded or changed locally; process output is not monitored.
- Version checks, session restoration, stop/restart operations and broadcast delivery do not call local executables or external services.
- Settings, layouts and session history are not persisted.
- The prototype uses the user's browser font-loading and export APIs, but no agent credentials or terminal content is handled.

### Prototype-to-product implications

The prototype validates that a terminal-first information architecture can fit a multi-session desktop workspace. It also identifies the product surfaces that need implementation:

1. Replace the in-memory state and rerender flow with a session manager and durable repository.
2. Add a real desktop shell and one PTY session per agent process.
3. Feed process, status and notification state into the existing project/session model.
4. Implement real project directory, branch/worktree and profile launch behavior.
5. Connect agent detection and version checks to local executables.
6. Add persistence for layout, projects, profiles, sessions and event history.
7. Preserve terminal fidelity by rendering an actual terminal, rather than static session summaries.

## 7B. Rust implementation boundaries and first vertical slice

The first implementation is a Rust workspace with small, independently testable crates. A likely crate layout is:

- `ucal-app`: native window, application lifecycle, navigation and global keyboard handling.
- `ucal-ui`: the overview, session registry, live layout and launch UI.
- `ucal-core`: typed application state, commands, events and session/project/profile models.
- `ucal-pty`: PTY spawning, read/write/resize and platform-specific process supervision.
- `ucal-terminal`: terminal parser, screen model and Rust-native rendering adapter.
- `ucal-agents`: agent registry, executable detection and profile-to-process configuration.
- `ucal-store`: SQLite migrations and repositories for projects, sessions and layout state.
- `ucal-platform`: notifications, OS keychain integration and platform-specific launch behavior.

The UI calls `ucal-core` only; `ucal-core` owns commands and events for session operations. It must not embed terminal bytes or agent output in UI markup. The PTY, terminal and session services report typed lifecycle events so one failed process cannot terminate the application or another session.

### MVP vertical slice

The first milestone is complete only when a user can perform this flow with real processes:

1. Add or select a local project folder.
2. Select one detected agent and launch it in that directory.
3. Display the agent's real TUI in a Rust terminal surface.
4. Read, write and resize one isolated PTY session.
5. Record running/exited state and basic idle/waiting signals.
6. Stop and restart the session.
7. Persist the project, session metadata and layout, then restore it after app restart.
8. Demonstrate crash-isolated process handling in the first Windows and Unix integration tests.

The base MVP does not require worktree isolation: it is an explicit, persisted opt-in that is off by default. Broadcast prompts, an account, transcript search, usage reporting and a plugin API remain outside the initial milestone. It should include F1–F5 before those P1/P2 features.

### Rust MVP acceptance criteria

- No JavaScript/TypeScript application runtime or Electron process is shipped.
- The agent process is an unmodified child process with stdin/stdout/stderr connected through a PTY.
- Windows uses ConPTY or a supported Rust binding; Unix platforms use native PTY APIs.
- One session process or terminal task failure does not crash or block the application session loop.
- PTY output preserves ANSI/Unicode/mouse/bracketed-paste behavior for the supported terminal emulator.
- Session and layout changes are transactional and durable, with restoration on normal startup and after crash/recovery.
- Unit tests cover model transitions and adapters; platform integration tests cover spawn, output, input, resize and exit; UI snapshot tests cover the major launch and session views.
- GitHub Actions or equivalent CI runs formatter, Clippy, test suites and platform builds on Windows, macOS and Linux. Windows is a release-blocking target from the first milestone.

### Current Rust multi-session milestone

The current implementation has progressed beyond the single-slot prototype. A Rust `SessionManager` owns multiple independently keyed PTY sessions, polls bounded output for each session, routes input only to the selected session, tracks exit/stop state and persists launch metadata to a local JSON session list.

This metadata supports displaying previously launched commands after restart; it does **not** reattach or relaunch live processes automatically. The MVP's durable session restore remains a later implementation step.

### Current Rust terminal emulator milestone

The current terminal view is backed by the maintained Rust `vt100` parser, not a raw text buffer. `vt100` maintains a screen grid and processes ANSI escape sequences, UTF-8 output, cursor movement, screen updates and resize state independently for each PTY session. The egui surface renders the current screen cells with basic indexed/RGB foreground and background colors, bold/italic/underline attributes and a cursor highlight.

The native view propagates its estimated grid size back to the selected PTY session on resize. Isolation tests confirm that resizing or stopping one session does not alter another.

Delivered subset:

- ANSI screen and cursor sequences supported by `vt100`
- UTF-8 and wide text representation
- Current-screen grid, alternate screen and scrollback state maintained by `vt100`
- Basic egui cell rendering for text and terminal colors
- Per-session terminal screen state and PTY resize propagation
- Click-to-focus keyboard routing to one active PTY only; focus clears when clicking elsewhere or leaving Live
- Normal/application cursor arrow sequences, Home/End, Insert/Delete, Page Up/Down, F1-F12, Tab/Shift+Tab, Enter, Escape and Backspace
- Xterm modifier parameters for supported navigation/function keys, Ctrl+A-Z and common Ctrl+punctuation control bytes; printable text is sent as UTF-8, and Alt+printable text is ESC-prefixed
- The Copy focused screen button or Ctrl/Cmd+Shift+C copies the focused terminal's visible screen text; Ctrl/Cmd+V paste is sent directly, wrapped in bracketed-paste delimiters when that session's parser reports DEC mode 2004 active
- Mouse reports are sent only to the explicitly focused, visible, active terminal. `vt100`-reported DEC modes 9 (press), 1000 (press/release), 1002 (button motion) and 1003 (any motion) are honored; default, UTF-8 (1005) and SGR (1006) encodings are supported.
- Primary/middle/secondary button events, mode-appropriate motion, and vertical wheel steps are encoded with modifier bits and one-based terminal cell coordinates. When reporting is disabled—or enabled on an unfocused surface—egui retains normal text selection and scrolling. A focused reporting terminal routes its mouse events to its own PTY only.

Not yet implemented or claimed:

- Full alacritty-level terminal fidelity or a separate Rust terminal renderer beyond `vt100`
- Extended mouse buttons, horizontal wheel reporting, and exact platform/font-derived cell metrics; pointer-to-cell mapping currently uses the renderer's estimated 8×16 logical-pixel cell size
- Text selection/copying a selected range; copy currently copies the visible screen
- IME, accessibility, extended function keys beyond F12, every terminal-specific key convention, and complete keyboard escape translation

Keyboard and mouse input are accepted only while a terminal surface is explicitly focused and the app is on Live; egui text fields retain their own input. Focus must belong to a current Running, Idle or Waiting session, so saved/interrupted, exited and error sessions never receive terminal input. On native egui-winit, Ctrl+C is delivered as an interrupt and Ctrl/Cmd+Shift+C copies the screen; the explicit copy button is also available. The parser's application-cursor, bracketed-paste and mouse-protocol modes are read per session; unsupported modes are not inferred.
- Durable terminal snapshots/recovery and live-process reattachment

### Current Rust SQLite persistence milestone

Durable application state is stored in a bundled-SQLite database under the UCAL local application data directory. A migration creates:

- `sessions` records containing project directory, command, structured arguments, status, terminal rows/columns and selected state
- `profiles` records containing a name, configured agent ID, structured extra arguments and optional validated project path
- `app_state` containing selected project, session and profile identifiers, Live layout, light/dark theme, in-app notice preference and startup-restore preference

Startup recovery:

- Reads the stored session and layout listings
- Marks previously running or errored sessions as interrupted
- By default, restores the selected project, selected session metadata and Live layout; the selected session remains an interrupted record until the user explicitly relaunches it
- When startup restore is disabled, opens with the current directory, default Live layout and no selected project/session; session history remains available and prior PTYs are still marked interrupted
- Shows an explicit Relaunch action for interrupted, exited or errored metadata
- Does not relaunch or reattach a live process without user action
- Clears stale selected-session references when the corresponding record is missing and reports a stale selected-project record before clearing it
- Surfaces SQLite open, migration, query and update errors in the native UI rather than silently resetting state

Tests cover SQLite round trips for settings, persisted layout and project/session selection across restart, schema migration, stale selection recovery and startup interruption recovery. Terminal transcript snapshots are not yet durable; SQLite currently stores terminal dimensions and metadata only.

### Current Rust agent registry milestone

The launch flow uses a typed TOML agent registry loaded from a user-editable `ucal/agents.toml` file in the platform application data/config directory.

Each registry entry defines:

- Stable agent id
- Display name
- Executable name or path
- Structured argument array
- Optional version-check argument array

The native UI lists configured agents with available/not-found executable status, selects an agent instead of accepting a free-form command, shows the registry file path and reload action, and displays TOML validation, missing executable and project-directory errors visibly.

Launch preparation validates the project directory and executable, then passes the configured argv directly to `CommandBuilder` through portable-pty. It does not interpolate, concatenate or parse a shell command. Optional version-check arguments are registry metadata for later health checks and are not shell-invoked by the MVP launch flow.

The first implementation excludes agent plugins, environment overrides in shared agent TOML and team-shared secret management. Profile-specific environment values are supported through the OS keychain, as described below; secrets are never written to TOML or SQLite. Claude Code, Codex, Gemini, Aider and OpenCode may be seeded as sample registry entries, but availability depends on the user's local executable.

### Current Rust project-selection milestone

The native launch flow accepts a real project directory selected by a Rust/native folder dialog or entered directly in the project field. `rfd` supplies the platform folder picker; UCAL only updates its selected directory after a valid directory is returned. Cancelling the dialog leaves the prior selection unchanged.

Project paths are validated before launch and persisted in SQLite with pinned and last-used state. Recent/pinned project entries are shown in the native UI and can be selected or pinned. Launching from a project updates its recent-use state.

Delivered behavior:

- Native folder browsing on supported desktop platforms
- Existing-directory validation before launch
- SQLite project round trips and pinned/recent ordering
- Selected project restoration from SQLite
- Visible invalid/missing/cancellation-safe errors
- Project directory used as the PTY working directory

This slice does not yet provide a full project browser, Git repository discovery beyond worktree launch validation, or SSH/remotes.

### Current Rust Git worktree isolation milestone

Settings provides a persisted **Git worktree isolation** opt-in, disabled by default. When enabled, each new session validates that its selected project is inside a Git repository, then creates a uniquely named `ucal/session/<id>` branch and a linked worktree under UCAL's application-data `worktrees` directory. The installed Git executable is required; UCAL invokes it directly through Rust with structured arguments (`git -C … worktree add …`), never through a shell. The worktree starts from `HEAD`; uncommitted changes in the shared project are not copied.

Session metadata retains the original project path for project association and separately persists the worktree path, branch and selected-project subdirectory in SQLite. The PTY working directory is the corresponding directory inside the worktree. Live and saved-session views show the actual worktree branch and path. Relaunch validates that a saved worktree still exists and is on its recorded branch; it refuses to fall back to the shared folder. Turning the preference off affects new sessions only and does not detach existing sessions from their worktrees.

Git validation, branch creation or worktree setup failures are shown as launch errors before an agent process is started; there is no shared-folder fallback. Setup failures do not silently convert the session to a non-isolated launch.

UCAL never removes a worktree automatically. Cleanup is an explicit action on a stopped session (or a bulk "Clean up worktrees" for every stopped session that has one), it only runs after UCAL has observed the session exit, and it refuses paths or branches that do not match that session's own worktree. The safety checks in `git_worktree.rs` reject tracked, staged, untracked or ignored data, so uncommitted work is never destroyed silently. Users may still manage retained worktrees with Git themselves. Tests cover Git repository validation and real worktree creation, argv/path boundaries, SQLite round trips, launch working-directory selection, and missing/failed-worktree no-fallback behavior.

### Current Rust session-status milestone

Each live session tracks its own process lifecycle and monotonic last-output time. A process is `Running` until it has produced no output for five seconds, then becomes `Idle`; subsequent output returns it to `Running`. A stopped or completed process becomes `Exited` with its exit code, and PTY polling failures become `Error`. These transient runtime states are not persisted as if a process could be reattached.

Agent TOML may optionally define `waiting_for_input = ["literal text"]`. UCAL marks a session as waiting only when one of that agent's configured literal strings is found in the PTY output; sending input clears the waiting state. No patterns are seeded for the sample agents, and there is no heuristic classification for arbitrary CLIs.

The native UI displays each live status and, when enabled in Settings, keeps up to eight recent waiting/exit notices in an in-app activity list. Waiting-pattern matching runs on ANSI-stripped output, so colored or otherwise transformed prompts still match (literal substring matching on the cleaned text). Idle timing and last-output timestamps are in-memory only; cross-restart process status and notification history are not restored.

### Current Rust desktop-notification slice

The app can send native waiting-for-input and exited notifications through `notify-rust`. Desktop notifications are disabled by default and have a separate SQLite-persisted preference from the in-app activity notices. A transition tracker deduplicates notifications per live session; repeated state events do not produce duplicate notifications, while a later transition back into Waiting can notify again. In-app notices continue independently as the fallback when the OS notification service is unavailable.

The notification title is the transition itself ("Needs input" or "Exited"), and its body is the same sentence the in-app notice shows: the configured agent display name and the session label. Terminal output, prompts, executable paths, command arguments, and secrets are not included. Notification-click focus is not implemented: UCAL does not register action callbacks because click delivery is not consistently reliable across the supported native backends.

`notify-rust` uses its pure-Rust `zbus` backend by default on Linux/BSD, requiring a session D-Bus service with an XDG-compatible notification daemon at runtime but no `libdbus` development headers to build. macOS uses the platform notification API through `mac-notification-sys`; Windows uses WinRT through `tauri-winrt-notification`. CI's Windows/Linux/macOS matrix compiles these platform backends and tests payload construction, preference gating, and transition deduplication; it does not require a live desktop notification service. The app and UI remain Rust-native.

### Current Rust overview and live-workspace UI milestone

The native Rust UI now has separate **Overview** and **Live workspace** pages, reachable from the sidebar and page header. Overview summarizes actual configured projects and agents, live PTY session counts and waiting sessions; it lists current-project sessions, recent in-app lifecycle events and the existing project/agent launch controls. Selecting a session opens it in Live.

Live shows the real in-process session list and terminal snapshots, supports project filtering, session selection and focus, side-by-side or stacked two-session splits, and 2×2 or 3×2 layouts. Layouts render only existing sessions, prioritize the selected session, and resize each PTY to its visible surface. Single-session input and stop controls operate on the selected live session. The chosen layout and selected project/session metadata persist in SQLite; the project filter remains transient. The layout selector remains in Live. After restart the selected session is shown as saved/interrupted metadata with an explicit relaunch action; no prior PTY is represented as attached or live. Settings can disable this startup restoration without deleting the saved session history.

The Live workspace also provides a broadcast prompt. Recipients start unselected and must be explicitly checked from the current in-memory PTY sessions; exited/error sessions cannot newly be selected, and stored/interrupted records are never treated as live. Before sending, the UI shows the selected recipient count and command/status list. It sends the prompt bytes plus a carriage return directly to each selected PTY as terminal input, without shell parsing or adding unselected sessions. Each write is reported by session; sessions that exited after selection and individual PTY write errors appear as failures, including when some other recipients received the prompt. Recipient selection and broadcast history are transient and are not persisted.

This is a functional parity slice, not a full port of the HTML prototype. The prototype's simulated summaries, branch/task/progress metadata, drag-to-split/maximize interactions, multi-page session manager, and desktop-notification concepts are not represented as working features. The current app uses real process/status data where available and does not fabricate those demo values.

### Current Rust Sessions, Agents and Profiles views

The native navigation now includes dedicated **All sessions** and **Agent registry** views. Sessions combines live in-process sessions with stored session records that do not represent a currently attached process. Search is case-insensitive over only the model's real command, argument, project-path and status fields; filters cover active, waiting, exited, error and interrupted states, plus project path. Live rows can be focused, stopped or relaunched when exited; stored rows offer an explicit relaunch only. Selecting a stored row never implies process reattachment.

The Agents view lists entries parsed from the user TOML registry, including configured ID/name, executable, structured arguments, optional version-check configuration, waiting patterns and current health state. A background checker displays **Checking**, **Missing executable**, **Available** (when no version check is configured), **Version**, or **Error** states. Reloading the registry starts a new check generation so stale results cannot overwrite current state.

`version_check` remains an optional TOML argv array, e.g. `version_check = ["--version"]`; existing array configurations remain valid, and omitting the field remains valid. UCAL runs the configured executable directly with those structured arguments, never through a shell. Each check has a five-second timeout and runs off the UI thread. The checker clears the child environment except for `PATH` and required Windows system/temp variables, discards stderr, caps captured stdout at 4 KiB, and displays only an optional-`v` numeric dotted version token of at most 64 characters. Timeout, spawn, exit-code, oversized-output and unrecognized-version failures become safe fixed error messages; raw process output and version-check arguments are not rendered. Registry configuration remains user-managed TOML rather than an in-app editor.

The checker does not verify authentication, network access, model availability or agent health beyond executable presence and the optional version command. Session filtering cannot use agent display names, task summaries, branches or elapsed duration because those fields are not currently present in the real session model.

The native **Profiles** page provides SQLite-backed create, select, update and delete for launch presets. A profile stores only its display name, configured agent ID, structured extra argv items, an optional existing project folder already added to UCAL Projects, and environment-variable names paired with opaque OS-keychain identifiers. It never stores environment values. Names and project paths are validated; agent bindings must resolve in the current TOML registry when saving and launching. Selecting a profile is persisted independently of workspace restore and routes back to Overview, where launch preparation uses the profile's agent, appends extra arguments as argv elements without shell parsing, and resolves all required environment values before creating the PTY. A profile's project overrides the project selected in Overview; otherwise the current project is used. Profile IDs are recorded as non-sensitive session metadata so stored-session relaunches resolve the same profile or fail clearly if it has been deleted; they never reattach an old PTY.

Environment values are entered into masked, write-only fields and saved through the Rust `keyring` crate to macOS Keychain, Windows Credential Manager, or Linux Secret Service (via zbus). The account namespace includes the owning profile ID; deleting or updating a profile only cleans the keychain identifiers listed as owned by that profile. Removed or replaced identifiers are tracked in SQLite until cleanup succeeds. Missing entries, unavailable keychains, or pending cleanup block launch rather than silently omitting configured variables. Values are resolved just-in-time, held in zeroizing buffers, and injected only into the child process environment; they are excluded from argv, SQLite, TOML, profile summaries, UCAL logs, and notifications. Existing profiles migrate with no environment variables. A launched CLI can still print its own environment to terminal output; UCAL cannot prevent arbitrary child output, so only use trusted agents.

Profile arguments remain explicitly **non-secret only**; the UI warns not to enter credentials or tokens there. Agent TOML remains shared, user-managed configuration and has no environment-value field. Keychain access is injectable for deterministic tests; CI compiles the native backends on Windows, macOS and Linux, while runtime keychain availability is supplied by the user's OS (Linux requires an unlocked Secret Service implementation).

### Current Rust Projects page

The native navigation includes a Projects page backed by SQLite project records. It shows each real local folder path, pinned/recent state, current selection, and a session count calculated from live and stored session metadata without double-counting records linked to a live process. When startup restoration is enabled, the selected SQLite project is restored independently of process reattachment; selecting a project updates the working directory used by the Overview launch flow.

Users can browse/add a validated folder, select it, pin or unpin its record, or confirm forgetting the record. Forgetting removes only the UCAL database entry and clears it as the selected project when applicable; it never deletes or modifies files in that folder. Missing folders are identified and cannot be selected until browsed again. Project records do not infer Git metadata. Worktree branch and path information is shown only for sessions that actually have persisted worktree metadata.

### Current Rust Settings page

The native Settings page exposes only persisted preferences with implemented behavior:

- **Theme:** Light or Dark, applied immediately and saved in SQLite.
- **In-app notices:** enables/disables waiting, stop and exit notices in the in-app activity list; disabling clears currently visible notices.
- **Desktop notifications:** disabled by default; when enabled, sends a native toast on every *needs input* and *exited* transition and saves the preference in SQLite. It is independent of the in-app notice, so either can be on alone. Content is limited to the agent display name and session label. A missing or failing notification service is ignored rather than surfaced: it must never interrupt a running session, and the in-app notice remains the reliable channel.
- **Restore last project/session/layout:** enabled by default; toggling it is saved immediately and changes the next startup. When disabled, the next startup does not select the previous project/session or restore the Live layout. Session history is retained, and old processes are still marked interrupted rather than reattached.
- **Git worktree isolation:** disabled by default; when enabled, new launches use a per-session worktree. Failed Git validation/setup blocks launch without falling back to the shared project. Existing session worktrees remain in use after toggling the setting off.

Sound, telemetry, separate shared-folder conflict warnings, close confirmation, safe worktree cleanup, and notification history remain unimplemented and are not exposed as controls.

## 8. UX concepts

The interface is terminal-first: the terminal is the product, and everything else stays out of its way.

- **Left sidebar:** projects, with each project's sessions listed under it and a status badge per session (running, idle, waiting, exited).
- **Main area:** tabbed terminals with split panes. Drag a session to split; a grid preset shows 2, 4 or 6 agents at once.
- **Launcher:** a command palette (Ctrl/Cmd+K) to pick project, agent and profile, or a saved agent group such as "all three on this repo".
- **Broadcast bar:** an optional input that sends one prompt to every selected pane.
- **Notifications:** a desktop alert when a session needs input or finishes, which opens that session when clicked.
- **Status bar:** agent name and version, working directory, git branch, and a worktree indicator.
- **Design principles:** keyboard-first, no modal dialogs during a session, dark and light themes, and the agent's own colors never overridden.

## 9. Success metrics

The targets are proposals to confirm after the first user tests; UCAL collects no terminal content, so usage metrics need an explicit opt-in.

| Metric | Target | How measured |
| --- | --- | --- |
| Time to first launch for a new user | Under 5 minutes from install | Moderated user tests |
| Clicks from app open to a running agent | 3 or fewer | Usability test |
| Median concurrent sessions per active user | 3 or more | Opt-in usage counts |
| Seven-day retention of installed users | 40% or higher | Opt-in usage counts |
| Crash-free sessions | 99.5% or higher | Opt-in crash reports |
| Agents supported by config only (no code) | 8 or more at launch | Agent registry |

## 10. Roadmap and milestones

UCAL ships in four phases, and each phase starts only after the gate before it is met; calendar dates are set once the prototype shows how hard terminal fidelity is.

&#91;embedded content: UCAL roadmap · 4 phases, 3 gates\]

The first validated milestone is complete: the repository has an interactive UI prototype covering the major product surfaces and navigation. The prototype is not yet the phase 1 MVP because it has no real process, terminal or persistence layer.

The MVP (phase 1) therefore covers requirements F1 to F5 and must replace the prototype's simulated behavior with a Rust implementation. Its first vertical slice is: native Rust shell; typed project, agent and session models; one real PTY process; Rust terminal rendering; SQLite-backed session/layout metadata; and crash/restart coverage.

The MVP gate is a real end-to-end launch from project selection through persisted session restoration on at least Windows and Unix. Phase 2 adds F6 to F11 and phase 3 adds F12 to F15 (section 5). Implementation work should proceed crate-by-crate behind integration tests rather than as a rewrite of the HTML prototype.

## 11. Risks and mitigations

The biggest risk is that agent CLIs change faster than UCAL can track them.

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Agent CLIs change flags, output or login flow | Launch or status detection breaks | Config-driven adapters, per-agent version checks, community-updatable registry |
| Status detection from terminal output is unreliable | Wrong "waiting for input" badges | Start with simple signals (process state, idle time); add per-agent parsers later; allow manual override |
| Windows PTY quirks (ConPTY) break some TUIs | Poor first impression on Windows | Test every supported agent on Windows in CI from the first milestone |
| Agent vendors ship their own multi-session or desktop apps | Reduced differentiation | Stay vendor-neutral and local-first; compete on cross-agent comparison and team config |
| Credential handling mistakes | Leaked API keys | OS keychain only, no secrets in config or logs, security review before release |
| Parallel agents corrupt the same repo | Lost work | Optional git worktree per session; warn when two agents share a folder |
| Terms of service of agent vendors | Blocked usage | Launch unmodified official CLIs only; never proxy or reuse credentials outside the CLI |
| Rust UI/terminal crates do not meet terminal fidelity or platform-quality requirements | Poor TUI rendering or unreliable native behavior | Prove the rendering stack with a Windows-first spike, automate known-agent escape-sequence and resize tests, and retain the freedom to build a focused Rust terminal widget if existing crates are insufficient |
| Native Rust UI toolkit lacks expected desktop features | Inconsistent menus, notifications or accessibility | Choose after a short UI/terminal spike; use platform bindings or narrowly scoped native adapters, not a web runtime |

## 12. Open questions and assumptions

**Current prototype decisions**

- The prototype establishes a browser-only interaction reference, not the production implementation.
- Production implementation is native Rust, with no Electron or JavaScript/TypeScript UI.
- Rust application code may use platform-native libraries and APIs for OS services and PTY behavior, but UCAL itself remains Rust-built and Rust-driven.
- The Rust UI toolkit will be selected through a terminal-fidelity and desktop-feature spike before application implementation begins.
- The first screen uses workspace overview and project/session navigation, with live sessions as a dedicated full-workspace view.
- The prototype treats agent launch and status as visible product concepts only; no terminal fidelity or process isolation has been proven.
- The prototype uses three projects, five agent definitions and four sessions as demo data and does not infer live machine state.
- Broadcast, maximize/focus, stop/restart and export are simulated interactions and must be designed for real processes before being considered complete.

**Assumptions in this draft**

- UCAL is a cross-platform desktop app, not a web or mobile app.
- It launches existing CLI agents unmodified and does not bundle or proxy any model.
- It is local-first, with no account or cloud service required.
- The first supported agents are Claude Code, Codex CLI, Gemini CLI, Aider and OpenCode; confirm the list.

**Open questions**

- [ ] Open source, commercial, or both (open core)?
- [ ] Which Rust UI toolkit: `egui/eframe`, `iced`, or a more purpose-built native shell?
- [ ] Which terminal emulator/parser crate best balances terminal fidelity, maintenance and Rust UI integration?
- [ ] Should SQLite use `rusqlite` or `sqlx` for the first release?
- [ ] Should UCAL ever offer its own lightweight agent, or stay a pure launcher?
- [ ] Is remote or SSH session support needed in v1?
- [ ] Which platform comes first for the MVP, if not all three?
- [ ] Should broadcast and comparison (F9) move into the MVP, since it is the most distinctive feature?

## 20. Implementation status (Rust app)

A feature is only "done" when the live engine does it; the prototype engine deliberately keeps the
mock data and the prototype's copy so the design can still be reviewed in isolation.

| Area | Status |
| --- | --- |
| Layout, navigation, all eight pages, dialogs, toasts | Implemented 1:1 with the prototype (egui) |
| Terminal surface | Implemented: cell-accurate grid, colours, cursor, per-tile resize |
| Scrollback | Implemented: the parser keeps 1000 lines; the wheel over a tile scrolls into them when the running CLI has not asked for mouse reporting, a chip shows the position, and any keystroke returns to the live screen |
| Keyboard, paste, copy, mouse reporting | Implemented: application-cursor mode, bracketed paste, SGR/UTF-8/legacy mouse, Ctrl+Shift+C |
| Launch, quick launch, stop, restart, broadcast | Implemented on real PTYs; broadcast targets are the sessions the user ticks |
| Session restore | Implemented: layout + selection restore, killed sessions reopen as `Interrupted` and relaunch from the stored metadata |
| Projects, agents, profiles | Implemented: SQLite rows, `agents.toml` writes with round-trip validation, profile args/project/env applied at launch |
| Profile secrets | Implemented end to end: the profile editor declares variables and collects each value in a masked field, values go to the OS keychain (`keyring`, one service per profile id) and never to SQLite or `agents.toml`. A declaration without a value refuses the launch by name; removing the declaration deletes the value |
| Worktrees | Implemented: per-profile worktrees, visible in the session table, explicit single and bulk cleanup with confirmations |
| Activity | Implemented: summaries persisted in SQLite, queried by type/project/search, exportable as JSON |
| Session notices | Implemented in-app (needs input / exited) |
| Desktop notifications | Implemented for live sessions: an OS toast on every *needs input* / *exited* edge when the setting is on, separate from the in-app notice. A missing notification service is inert. Prototype sessions show the row as a statement, because they have no processes to watch |
| Telemetry | **Not implemented by design** — no collector, no terminal-content capture; the setting is a statement, not a switch |
| Themes | Both palettes: the prototype's dark one and a light counterpart, switched live from Settings and stored in SQLite. Every colour is read from a palette table, and a test holds body text to a 4.5:1 contrast floor on every surface in both. Terminal tiles stay dark in both themes, because the ANSI colours the CLI emits are not restyled |
| Agent rename | Implemented: the agent editor exposes the id; renaming rewrites the registry entry atomically and moves every profile that referenced the old id in the same action, reporting how many moved. A running session keeps its process and follows the new id; the quick-launch selection follows too. A taken, empty or invalid id is refused before anything is written |
| Window chrome | Implemented: the native title bar is replaced by a custom header (drag to move, double-click to maximise, custom minimise/maximise/close) with invisible resize strips on all eight edges and corners, skipped while maximised. The full-height sidebar collapses to an icon strip from a chevron in the compact header, and the choice is persisted |
| Command palette (F11) | Implemented: Ctrl+K or the header search pill opens a type-to-filter palette over navigation, one launch entry per project and agent, one per agent-bound profile, quick-create dialogs, theme and activity export; arrow keys select, Enter runs, Esc closes |
| Profile bindings | Implemented: the create and edit dialogs choose the agent and a project override (or decide-at-launch); the binding is validated against the registry, persists, shows on the profile card, and steers the palette's launch entries |
| Transcript export (F12) | Implemented: a maximized session tile writes the whole terminal history — scrollback plus live screen, soft-wrapped rows joined — to a timestamped text file under the workspace data directory; the prototype engine refuses by name |
| Session history search (F12) | Implemented: when a session exits its terminal history is filed with its stored row; the sessions-page search matches that transcript too, and matching rows carry a visible marker |
| Team config (F14) | Implemented: Settings exports every agent and profile as TOML (variable names travel, values never do), and import merges it — new agents join the registry through the validated atomic write, existing ones are left alone, profiles are upserted by name, missing variable names are declared with empty keychain entries |
| Usage view (F13) | Implemented for Claude Code, Codex CLI, Gemini CLI, OpenCode and aider: the Overview shows per-agent token totals for the last seven days, read from the agents' own files — `~/.claude/projects` session logs deduplicated per API call (`requestId` + `message.id`, keeping the largest final `output_tokens` — per-line counting over-counts by more than 2x), `~/.codex/sessions` rollout files (per-response `token_usage_record` lines deduplicated by `response_id`, falling back to the last cumulative `token_count` snapshot per thread — never summed; resumed threads keep only the largest total), `~/.gemini/tmp/*/chats` session files (JSON and JSONL, `GEMINI_DATA_DIR`/`GEMINI_DIR` honoured), OpenCode's `~/.local/share/opencode` storage (SQLite `opencode.db` / v2 `opencode-next.db` read-only when present, else the legacy JSON tree — never both, so migrated installs are not counted twice; reasoning folds into output; a positive `cost` is taken), and aider's opt-in `~/.aider/analytics.jsonl` (per-message `prompt_tokens`/`completion_tokens`/`cost`; the cumulative `total_cost` is never summed; missing means opted out, and UCAL says so). Input figures exclude the cached part everywhere (the cache-read bucket carries it); thought tokens stay part of the output. Codex and Gemini expose no cost, so their rows say so. No terminal content is ever read |
| Live engine by default | Implemented: the app opens on the real workspace with no seeded data; `UCAL_ENGINE=prototype` opts into the design demo |
| Read-only profiles | Implemented: an adapter may declare `readonly_args` in `agents.toml`; launching a read-only profile appends them to the child's argv and marks the tile with a READ-ONLY badge. Agents without `readonly_args` keep the flag advisory (badge only) |
| Sound cues (F4) | Implemented: a Settings toggle plays the platform's notification sound on every needs-input / exited transition (Windows message beep, macOS `afplay`, Linux best-effort `paplay`); independent of the desktop-notification and in-app switches |
| Drag to split (F3) | Implemented: in the live canvas grid, dragging a tile onto another swaps the two panes, with the drop target highlighted while the tile is carried. The arrangement is ephemeral — sessions restore in store order |
| Idle status (F4) | Implemented: a live process that produces no output for five seconds shows Idle (the core's own threshold); new output returns it to Running. Never inferred from waiting patterns |
| Exit code (F4) | Implemented: when a session exits, its real exit code is captured from the PTY, shown in the session details, and filed with the stored row |
| Extended scrollback | Implemented: a Settings toggle (persisted in SQLite) makes new sessions keep 5000 lines of scrollback instead of 1000; running sessions keep the buffer they were born with |
| IME input (F2) | Implemented: egui delivers IME commits only as `Event::Ime(Commit)` with no `Text` companion; commits now encode to the PTY like typed text (preedit stays local). Before 0.6.5 committed IME text was silently dropped |
| npm-installed agents (F2) | Implemented: agents that arrive as a `name.cmd` batch shim (npm installs) spawn through `cmd.exe /d /s /c` automatically; native executables spawn bare. Verified in CI against the real CLIs (vendor smoke) |
| Toast click-to-focus (F4) | Implemented: clicking a desktop notification (or its "Open UCAL" button) restores and focuses the window |
| Screen-reader names | Implemented: every hand-painted control (buttons, tabs, palette rows, sidebar rows, live tiles, launch choices) carries its label into the accesskit tree that eframe already emits for real widgets |
| Installers | Implemented: per-user Windows MSI (WiX, stable UpgradeCode, in-place upgrades) and amd64 .deb attached to every release next to the archives; unsigned until a signing certificate is configured, at which point CI signs automatically |
| Contrast enforcement | Implemented: a unit test holds `dim` and `muted` to the 4.5:1 floor on both palettes' backgrounds; the light `dim` and dark `dim` are lifted past the schema's literals for exactly this reason |

Known deviations from this document, kept deliberately: terminal tiles keep the
dark palette in the light theme. F15 (plugin API) remains out of scope until the declarative
registry is exhausted, as the project plan records.
