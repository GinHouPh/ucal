# Changelog

## 0.6.7 - 2026-12-09

Reported from the first real install attempt: "the installer ran and
vanished but nothing happened." Diagnosis on real hardware found three
installer defects, all fixed and verified by installing on the machine:

- Fixed: the MSI created **no Start Menu shortcut**, so a successful
  install left nothing to launch - the app was on disk and registered
  but undiscoverable. The Start Menu now gets a UCAL shortcut
  (Start Menu > UCAL), removed again on uninstall.
- Fixed: the MSI never created a working **Add/Remove Programs entry**
  (the key was written empty, a side effect of the dual-context
  per-user authoring), so the app could not be uninstalled from
  Settings > Apps. The entry is now written explicitly: name, version,
  publisher and uninstall string.
- Fixed: re-running the same version's MSI failed with error 1603
  (Windows Installer maintenance mode demanding the original .msi).
  Same-version installs now perform a proper upgrade instead.

The installer remains per-user and silent; after it finishes, UCAL is
in the Start Menu and in Settings > Installed apps.

## 0.6.6 - 2026-12-08

Two fixes found by driving the shipped app through Windows UI Automation
(accessibility verification doubled as a dogfooding pass):

- Fixed: stopping a session yourself showed the row as **error**, because the
  killed child exits non-zero and the tick's status mapping treated that as a
  failure. A deliberate stop now stays **Exited** while the real exit code is
  still recorded on the row; genuine crashes keep showing error.
- Fixed: the app's own version string lagged the release - v0.6.5 shipped with
  the sidebar footer and Settings page reading 0.6.4, because the crates'
  `Cargo.toml` was never bumped when a tag was cut. The version now ships with
  the release, and a guard test requires the newest CHANGELOG entry to match
  `CARGO_PKG_VERSION` so a tag can never outrun the crate version again.
- Verified with real UI automation: every hand-painted control carries its
  name into the Windows UI Automation tree (78 named elements on a fresh
  profile) and buttons are activatable through `InvokePattern` - the
  accessibility work of 0.6.5 confirmed working against the real bridge.

## 0.6.5 - 2026-12-08

Closing out every remaining checklist item that code could close:

- Fixed: IME users could not type into the terminal at all. egui delivers
  IME commits only as `Event::Ime(Commit)` - no `Text` companion - so the
  input translator silently dropped every committed composition (Japanese,
  Chinese, Korean and every other IME layout). Commits now encode to the
  PTY like typed text, and uncommitted composition (preedit) correctly
  stays local (G3).
- New: clicking a desktop notification brings UCAL back to the foreground
  (restores it if minimized). Toasts gained an "Open UCAL" button; the
  notification body activates too (G1).
- New: screen-reader support for the hand-painted controls. eframe already
  ships accesskit for real egui widgets; every custom control now carries
  its name into the accessibility tree - action buttons, icon buttons
  (named, not glyph-only), layout segments, page tabs with their selected
  state, the palette trigger and its rows, sidebar session/agent rows,
  live tiles, and launch-dialog choices (G2).
- Fixed: the dark theme's `dim` text color measured 3.58:1 contrast on the
  near-black background - under the app's own 4.5:1 floor for small copy.
  Lifted to #6b8688 (4.94:1), still dimmer than `muted` so the hierarchy
  holds; the floor is now enforced for both palettes by a unit test that
  cannot regress silently (G9).
- Installers: the release job signs the MSI with signtool (SHA256,
  timestamped) as soon as a signing certificate is configured via the
  WINDOWS_SIGNING_PFX/PASSWORD repo secrets; until then it prints an
  honest "ships unsigned" notice. Buying the certificate is the one
  remaining human step (G4).
- Docs: the timed new-user usability run has an exact runbook -
  `docs/usability-runbook.md` - with setup, verbatim script, printed task
  sheet with time targets, recording sheet and analysis rules (G8).

### Interface changes from dogfooding

- The right-hand session inspector is gone: it duplicated the session
  details modal and boxed the canvas in. The modal keeps the content; the
  live grid gains the room.
- The sidebar is resizable (drag its edge, 180-420 points, remembered for
  the run) and collapsible from a dedicated top-bar toggle; a 12px gutter
  separates the sidebar from the content.
- Every page is now a tab - Sessions, Compare, Agents, History, Overview,
  All sessions, Projects, Profiles, Settings - in a horizontally scrollable
  top-bar strip, so nothing hides behind an overflow menu any more.
- Fullscreen works from the Focus layout: the focused tile fills the window
  edge to edge (previously only a maximized tile could go fullscreen), with
  Esc or the tile button leaving it.

## 0.6.4 - 2026-12-08

- Fixed: npm-installed CLI agents (codex, gemini, opencode - anything arriving
  as a `name.cmd` batch shim rather than a `name.exe`) could not launch on
  Windows at all: the PTY spawner and the version check both use
  `CreateProcess`, which runs neither the npm shell shim nor a bare
  extensionless name. Such agents now spawn through
  `cmd.exe /d /s /c <command> …` automatically (`resolve_windows_shim`);
  natively installed executables are untouched. Found by the new
  vendor-smoke suite (G5), which CI runs against the real CLIs on every
  push - per installed agent it verifies the version check fills the card,
  the launch reaches Running through the real PTY, and a stop retires the
  process.

## 0.6.3 - 2026-12-07

- Real installers (G7): the release now ships a per-user Windows MSI (WiX v4;
  upgrades in place, uninstaller in Add/Remove Programs, payload in
  `%LOCALAPPDATA%/Programs/UCAL`) and an amd64 `.deb` (`/usr/bin/ucal-app`
  plus a desktop entry), next to the archives. Both unsigned - SmartScreen
  may ask on first Windows run.
- CI: a coverage job writes the per-file llvm-cov summary to every push's
  job summary (G6); core sits at ~92% lines.

## 0.6.2 - 2026-12-07

- Manual status override (F4-4): the session details modal gains MARK AS
  **Needs you / Running / Clear**. The override lives in the engine and wins
  over detection (including the idle timer) until cleared; a real exit
  clears it, restarting or deleting the session drops it, and unknown
  sessions are refused.
- CI: the workflow accepts `workflow_dispatch`, so a runner outage can be
  retried without pushing.

## 0.6.1 - 2026-12-07

The UCAL implementation review checklist is executed end to end (Phases
A-F in `docs/execution.md`); every item carries its acceptance test.

### Correctness and safety
- Non-zero exits map to Error while the exit code stays recorded (F4-2).
- The session manager owns its children: dropping it stops every agent, so
  no orphaned processes on any platform (F5-6).
- Team config imports ask for explicit trust: every command is shown
  verbatim and nothing applies without the confirm (SEC-6).
- Output-driven clipboard/title/hyperlink escapes are inert; the only
  clipboard write is the user's copy action (SEC-7).
- State and export files are owner-only on Unix, 0600 (SEC-9); worktree
  naming and saved rows refuse `..`/absolute escapes (SEC-11).
- `agents.toml` denies unknown keys: a typo is refused with the key named
  (TST-5).

### Agent control
- Per-agent `idle_after` (F4-3), `env` and `working_directory` (F1-2) in
  `agents.toml`; a 30 s per-session notice rate limit (F4-5); manual status
  override plumbing; a "Reload the agent registry" palette action (F1-5).
- Broadcast reports delivery per session, names stopped targets as "not
  ready", and asks before answering a waiting session (F9-2/F9-3).
- A second session in one folder without worktrees asks first (F10-3).
- Relaunching a stored session keeps its profile (F5-2); sessions record
  and show their profile by name (F9-2 data); the status bar names the
  focused session with branch and worktree marker (F10-6).

### Keyboard and platform
- Global keys never steal a focused terminal's Ctrl+K/L/Esc/? (F11-3);
  every core action is reachable from the palette (F11-2).
- Launches survive paths with spaces and Unicode (finding: cmd.exe cannot
  start in a Unicode directory - documented) (F2-6); moved/deleted project
  folders are marked and refuse launches with a next step (F6-2).

### Verification
- Measurements: cold start 111-181 ms, launch overhead 26-30 ms at 10
  sessions, keystroke-to-echo 41-47 ms, memory ~13 MiB with 10 sessions
  (`docs/measurements.md`) (NFR-1..5).
- Rendering asserted on grid cells: 256-colour, truecolor, wide chars, box
  drawing (NFR-6/7); mouse protocols, bracketed paste, alternate-screen
  tracking (NFR-8/9); flood and resize-storm tests (NFR-11/12); ten
  concurrent sessions e2e (F3-1).
- Status detection exercised with real transcript shapes including the
  recorded false positives (TST-4); hostile-input tests (TST-5); an
  unwrap/panic audit with the clippy lint armed (TST-9).
- Docs: config reference, adapter guide, storage/retention, install
  guidance, and the decision record (`docs/config.md`, `docs/adapters.md`,
  README, plan section 22b).

### Unreleased

### Interface polish (ux-visual audit)

- Sidebar: fixed a layout inflation that pushed every row's status dot past
  the panel edge (a nested right-to-left layout inside the section headers
  widened the scroll content by 18px); the honesty footer is now a bordered
  fixed block pinned below the list with a real left gutter; the sidebar and
  inspector gained their schema hairline borders.
- Compare cards fill their grid cell with the action row pinned to the bottom
  and carry the schema's 2px agent-colour top border.
- Type scale aligned to the schema: status pills and status-bar text 11px, tab
  hints 10.5px, brand 16px, key-value rows 12px, tile meta 11px.
- Toasts restyled to the v2 anatomy: panel fill, 1px border, 3px left edge in
  the notice's status colour.
- Live canvas: the redundant layout dropdown is gone (the top-bar switcher
  owns layout), the control strip is evenly spaced, and the empty grid shows
  the dotted empty-pane pattern with New session / Open an existing session.
- Inspector: 12px top padding, 18px section rhythm, timeline rows on a stable
  rail; status bar is 26px as specified.

## 0.6.0 - 2026-12-05

### The v2 interface (schema v2, `docs/design-schema-v2.md`)

- New design language transcribed from `ucal-prototype.html`: amber accent
  (#f2b84b) on teal-charcoal surfaces, warm-paper light theme, IBM Plex Mono
  for every face (bundled, OFL-licensed), and the status vocabulary of
  colour + shape - running pulses, waiting wears a halo, idle is hollow,
  error is a diamond, finished states are a neutral dot.
- New shell: a 46px top bar with view tabs (Sessions, Compare, Agents,
  History, with `g`-chords), a layout switcher (1 / 2 / W / 4), the
  command-palette trigger and icon toggles; a 262px sidebar listing projects
  with their sessions and agents with quick launch; a 300px session
  inspector (toggle with `i`) showing status, branch, worktree, uptime, exit
  code, the activity timeline and export - and, where the prototype showed
  per-file diffs, an explicit note that UCAL never reads terminal content;
  a 24px status bar with shape-coded status counts.
- New Compare view: pick two or more sessions, see status, branch, worktree,
  uptime and exit code side by side. Diff-based ranking ("smallest passing
  diff") is refused by name for the same reason.
- New `Wide` pane layout (one large pane, two small) alongside the existing
  presets; keyboard: `g` then `s/c/a/h` switches views, `i` toggles the
  inspector, `[` / `]` cycle the focused pane, `?` lists shortcuts.

## 0.5.6 — 2026-12-05

### Added

- Idle status (F4): a live process that produces no output for five seconds
  shows Idle (the core already had the threshold - the projection was
  collapsing it into Running, so a quiet-but-alive session looked busy
  forever). New output returns it to Running; the sessions-page filter and
  the status badge know it; it counts as an active process for
  stop-confirmation.
- Exit code: when a session exits, its real exit code is captured from the
  PTY, shown in the session details, and filed with the stored row
  (sessions.exit_code column + migration).
- Sound cues (F4): a "Play sound cues" toggle plays a short system sound on
  every needs-input / exited transition - the Windows message beep, macOS
  `afplay` with the system sound set, Linux best-effort `paplay` on the
  freedesktop bell. Fire-and-forget like notifications: a missing sound
  service never breaks a session.
- Drag to split (F3): in the live canvas grid a tile can be dragged onto
  another to swap the two panes, with the drop target highlighted while the
  tile is carried. The order is a canvas arrangement, not persisted state.

### Changed

- Focusing a session no longer teleports to the Overview: the selection is
  made (and confirmed with a toast); the focus panel is there when you go.
- Icon buttons (sidebar chevron, bell, theme) have a larger hit target.
- A `docs/screens/refresh.ps1` task regenerates the three static README
  screenshots in one command.

### Changed

- A density pass trims the chrome: the sidebar is 218 px instead of 246,
  page and panel padding shrink (25 px page top to 18, cards 13 to 10),
  project/agent/profile cards lose 16-28 px of height, and the live tile's
  header and footer slim down (41/28 to 34/24) with tighter gaps. Card
  interiors were re-fit after the trim (inset 14 to 10, project cards back
  to 158 px) so no action row clips at a card's bottom edge.

### Added

- Project removal: every project card gains a Remove action behind a
  confirmation dialog that says exactly what happens - the workspace entry
  goes, sessions keep their rows and history, the folder on disk is
  untouched, and the project can be added again. Removal refuses by name
  while a session is still running in the project, and every selection that
  named it (quick launch, live canvas, activity filter, broadcast targets)
  is cleaned up.
- Fullscreen live view: the live canvas gains a Fullscreen control that
  fills the whole window content with the focused session's terminal - rail,
  top bar and canvas chrome all give way. Esc or the tile's Exit fullscreen
  button returns to the grid; navigating away clears the mode.

## 0.5.4 — 2026-12-05

### Added

- Aider usage adapter (F13): the Usage panel also reads aider's own
  analytics log at `~/.aider/analytics.jsonl`. The file exists only when the
  user opted in to analytics, so a missing file means "no usage exposed",
  never an error - UCAL does not invent one. Each `message_send` event
  carries that message's `prompt_tokens`, `completion_tokens` and `cost`;
  the cumulative `total_cost` is never summed. Aider exposes no cache
  figures, so those buckets stay zero, and a log written to a custom
  `--analytics-log` path is not discoverable (documented limitation).
- OpenCode usage adapter (F13): the Usage panel also reads OpenCode's own
  storage (`~/.local/share/opencode`, honouring `OPENCODE_DATA` and
  `XDG_DATA_HOME`) — the SQLite database when present (both the current
  `opencode.db` and the v2 `opencode-next.db` schema, opened read-only),
  falling back to the legacy `storage/message` JSON tree only when no
  database file exists so migrated installs are never counted twice. Its
  `reasoning` tokens fold into the output figure and its own `cost` figure
  is taken when positive. An unreadable database yields no entries for that
  refresh rather than an error.

## 0.5.3 — 2026-12-05

### Added

- Gemini CLI usage adapter (F13): the Usage panel also reads Gemini's own
  session files under `~/.gemini/tmp/*/chats` (both the single-JSON and the
  JSONL shape), honouring `GEMINI_DATA_DIR`/`GEMINI_DIR`. Gemini's `input`
  includes its cached tokens, so the cached part is reported as the
  cache-read bucket and subtracted from the input figure; thought tokens
  stay part of the output. Gemini exposes no cost, so its rows say so.

### Changed

- Usage figures are now consistent across agents: every adapter reports the
  input figure *without* the cached part (the cached part is the separate
  cache-read bucket). Codex CLI's rollout files carry the cached tokens
  inside their input total, so its rows change meaning: 0.5.2 counted a
  Codex session's 35M cached reads inside "in"; 0.5.3 shows them under
  "cache reads" and "in" carries only the non-cached prompt tokens.

## 0.5.2 — 2026-12-05

### Added

- Codex CLI usage adapter (F13): the Usage panel now also reads Codex's own
  rollout files under `~/.codex/sessions`, preferring the per-response
  `token_usage_record` lines (deduplicated by `response_id`, since a resumed
  thread replays its ancestor's records) and falling back to the last
  cumulative `token_count` snapshot per thread — a running total that is
  never summed. Codex exposes no cost, so its rows say so.

## 0.5.1 — 2026-12-05

### Added

- Robust double-click-to-maximize: two clicks on the title bar within 500 ms
  toggle maximize/restore (own timing window instead of egui's built-in
  0.3 s detection, which was too tight to hit reliably).
- Extended scrollback preference: Settings gains an "Extended scrollback"
  toggle; new sessions then keep 5000 lines of terminal history instead of
  1000. The choice persists in SQLite, and sessions already running keep the
  buffer they were born with.
- Read-only profiles now drive the launch: an adapter can declare
  `readonly_args` in `agents.toml`, and launching a read-only profile appends
  them to the child's argv and marks the tile with a READ-ONLY badge. Agents
  without `readonly_args` keep the flag advisory (badge only).

### Fixed

- Status detection now strips ANSI escape sequences before matching an agent's
  `waiting_for_input` patterns, so a prompt the agent styles with colours or
  bold text (escapes between the words) still flips the session to *needs
  input*. Previously the raw PTY bytes were matched literally and styled
  prompts were invisible to the tracker.

## 0.5.0 — 2026-12-04

### Added

- Shareable team config (F14): Settings gains a Team config panel. Export
  writes a TOML file next to the registry — every agent and profile, with
  environment variable *names* but never their values — that can live in a
  repo or dotfiles. Import merges it: new agents are added to the registry
  (existing ones are left alone), profiles are matched by name and updated,
  and missing variable names are declared with empty keychain entries. The
  prototype engine refuses both by name.

### Added

- Usage view (F13): the Overview gains a Usage panel with per-agent token
  totals for the last seven days, read from the files the agents themselves
  write — today, Claude Code's own session logs, deduplicated per API call
  (one call spans several log lines, and per-line counting over-counts by
  more than 2x). Costs appear only where an agent exposes them; UCAL never
  reads terminal content and never prices tokens it has no price for.

## 0.4.0 — 2026-12-04

### Changed

- The live engine is now the default, so the app opens on your real workspace
  with no seeded data; `UCAL_ENGINE=prototype` opts into the design demo.
- The header is a slim 34px strip with smaller controls, all vertically
  centred.

### Added

- A real command palette (F11): Ctrl+K or the header search pill opens a
  type-to-filter palette with navigation, one launch entry per project and
  agent, one launch entry per agent-bound profile (resolved to the profile's
  project override when it has one), quick-create entries for projects,
  agents and profiles, a theme toggle and activity export. Arrow keys move
  the selection, Enter runs it, Esc closes; the old click-only quick-switch
  grid is gone.
- Profile cards now show what will launch: the badge carries the agent name
  (or "Unbound"/"Agent missing"), and the behaviour lines include AGENT and
  PROJECT, resolving a pinned override to the workspace's name.

- Profiles can now be bound to an agent and a workspace from the UI: the
  create and edit dialogs have an agent selector and a project-override
  selector (or decide-at-launch). The agent binding is validated against the
  registry (an unknown agent is refused by name); both persist in the store,
  cross the profile projection, and drive the palette's profile entries.

- Transcript export (F12): a maximized session tile offers "Export
  transcript", writing the whole terminal history — scrollback plus live
  screen, soft-wrapped rows joined — to a timestamped text file under the
  workspace data directory, and names the path in a toast. The prototype
  engine refuses by name because it has no real terminal.
- Searchable session history (F12): when a session exits, its terminal
  history is filed with its stored row. The sessions-page search now also
  matches that stored transcript, and matching rows carry a green
  "transcript" marker so the reason a row surfaced is visible.

### Fixed

- A live tile's whole-card click handler was registered after its header
  widgets, so it won every hit test against them — the header's Maximize
  button was dead code, and new header buttons could never receive a click.
  The card click is now registered first, so header buttons win.

- Modals opened by clicking a control outside the dialog's own rect (the
  header search pill, the top-right launch button) closed themselves on the
  frame they opened, because the opening click was still that frame's pointer
  event. The shell now ignores the opening click.

### Added

- Custom window chrome: the native title bar is gone; the app draws its own
  header with drag-to-move, double-click to maximise, and minimise / maximise /
  close buttons. Invisible resize strips cover the window edges and corners,
  and are skipped while maximised.
- The sidebar is now full height and starts the header: the brand row sits in
  the rail, and a chevron in the compact 40px header collapses it to an
  icon-only strip. The collapsed state is persisted in the workspace store and
  restored on the next start.

## 0.3.0 — 2026-12-02

The port from the browser prototype to the native egui app, driven through the
milestones in `docs/project-plan.md`. One seam, two engines: the UI reads a
`Snapshot` and sends `Command`s, so the prototype's mock data and the live PTY
engine render through the same views.

### Added

- Live engine over real PTY sessions (`UCAL_ENGINE=live`): launch, quick launch,
  stop/restart with confirmations, broadcast, session restore with interrupted
  rows, and per-tile resize.
- Cell-accurate terminal surface with colours and cursor, keyboard, bracketed
  paste, copy and mouse-report translation, and 1000 lines of scrollback
  (wheel scrolls a tile unless the CLI owns the mouse; a keystroke returns to
  live). Backed by `vt100` 0.18, which fixed a scroll-offset overflow in 0.15.
- Persistence in SQLite: projects, profiles, sessions, activity feed with
  filters and JSON export, and workspace view state.
- Agent registry writes to `agents.toml` with validated atomic round-trips,
  version checks, enable/disable, and renaming that moves referencing profiles.
- Profiles with extra argv, project override, git-worktree isolation, and
  environment variables whose values live only in the OS keychain; a missing
  value refuses the launch by name.
- Desktop notifications on *needs input* / *exited* transitions, separate from
  the in-app notice, inert when the OS has no notification service.
- Light palette alongside the prototype's dark one, switched live from Settings;
  terminal tiles keep a dark canvas in both themes.

### Fixed

- A clean process exit was reported as an engine error on Unix, because the PTY
  reader's EOF was treated as a failure instead of an exit.
- Settings keys were matched in snake_case while the UI sends camelCase, so
  `confirmClose` and `worktreeWarn` fell into "unknown setting", and `theme` had
  no handler at all.
- "Clear filters" on the Activity page deleted history instead of clearing.
- An unpainted gap between the rail and the content showed the platform clear
  colour as a black bar (visible on the light palette).
- Generated ids restarted at 1 and could collide with seeded prototype ids.

### Deliberately not done

- `worktree`/`readonly` profile flags are stored but advisory only.
- Scrollback is bounded at 1000 lines.
- Terminal tiles keep the dark palette in the light theme.
