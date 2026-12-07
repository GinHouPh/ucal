# UCAL — Feature analysis and replan

Inputs: `ucal_full_interactive_prototype_v3.html` (design reference and behaviour oracle),
`crates/ucal-app` (UI port, mock data), `crates/ucal-core` + `crates/ucal-app/{agent_health,profile_secrets}.rs`
(engine built earlier, currently not compiled into the UI), `UCAL PRD … .md`.

---

## 1. What the prototype actually implements

The prototype is a single-page, in-memory app: 8 pages, 3 modals families, 5 mock agents,
3 projects, 4 sessions, 5 activity rows, 3 profiles and 7 settings. Every action mutates the
module-level `state` object and re-renders the page from scratch. There is no process, no storage,
no network.

### 1.1 Surfaces and controls (32 controls total)

| Surface | Controls | Behaviour in the prototype |
|---|---|---|
| Shell | sidebar toggle, 7 nav items (+ live count), 3 pinned project rows, add-project, search (Ctrl K), notifications, avatar | Navigation, collapse to icon rail, quick-switch modal |
| Overview | Manage agents, Launch agent, View all ↗, Open Live Session, 4 session cards, Open session manager, Stop/Restart, Session details, quick project+agent selects, Launch in project, broadcast textarea, Send to selected, View all | Selection, launch (simulated), broadcast (activity row + toast), status flip |
| All sessions | New session, search, state filter, project filter, Clear filters, Focus / Stop-Restart / ••• per row | Filtering, focus, status flip, details modal |
| Activity | Export activity (JSON download), search, type, project, Clear filters | Filtering; "Clear filters" **clears the list** (quirk) |
| Agent library | Add agent, Configure / Disable-Enable / Check per card | Editor modal, enable flag, toast-only health |
| Projects | Add project, Overview / Live session / Edit / Pin-Unpin per card | CRUD-ish, selection, pin |
| Profiles | New profile, Configure / Use profile per card | Editor modal, "Use profile" = toast only |
| Settings | Reset defaults + 7 toggles | Local booleans only, nothing consumes them |
| Live | project select, layout select (6 modes), Back to grid, ← overview, Launch agent, tile click = maximize, per-tile Maximize | Canvas rendering, maximize, layout switch |

### 1.2 State machine (as implemented)

- `page`, `sidebarCollapsed`, `statusFilter`, `projectFilter`, `query`, `selectedSession`,
  `selectedProject`, `liveProject`, `layoutMode`, `maximizedSession`.
- Session statuses: `running`, `waiting`, `done`, `error`, `exited`; only the first two occur.
- Actions: launch/quick-launch insert a session at index 0 with `branch = work/<slug>`,
  progress 2, elapsed `00m 01s`; stop → `exited` + progress 100; restart → `running` + progress 2.
- Toast is the only feedback channel besides re-render.

### 1.3 What the prototype proves — and what it only simulates

Proven (worth keeping verbatim): the information architecture, the density, the terminal-first
live canvas with six layouts, the session-status vocabulary, project/profile/agent mental model.

Simulated (must be replaced): process launch, status detection, terminal output, health checks,
secrets, worktrees, persistence, notifications, export, and every setting's effect.

---

## 2. Where the repository stands today

| Layer | State |
|---|---|
| UI (all 8 pages, 3 modal families, toast, rail, tables, live tiles) | **Done**, faithful to the prototype, mock-data driven (`app.rs`, `actions.rs`, `mock.rs`, `pages/*`) |
| Design tokens/components | **Done** (`theme.rs`, `widgets.rs`, `collections.rs`, `cards.rs`) — see `docs/design-schema.md` |
| PTY sessions, terminal parsing, status tracking | **Built, disconnected** (`ucal-core`: `SessionManager`, `vt100`, `SessionStatusTracker`) |
| SQLite persistence, restore semantics | **Built, disconnected** (`SqliteStore`, migrations, startup recovery) |
| Agent registry + version checks | **Built, disconnected** (`AgentRegistry`, `agent_health.rs`) |
| Profiles + keychain secrets | **Built and wired** (`profile_secrets.rs`, editor declares variables and collects values) |
| Worktrees + cleanup | **Built, disconnected** (`git_worktree.rs`) |
| Desktop notifications | **Built and wired** (`toasts.rs` over `notify-rust`, separate from in-app notices) |
| Terminal input translation (keys, mouse, paste, copy) | **Removed** with the old UI (recoverable from git `HEAD`) |
| Commands/event bus between UI and engine | **Missing** |

So the project is not "build the app" any more; it is **connect two finished halves and fill the
seven gaps the prototype never specified**.

---

## 3. Gap inventory

**(a) UI exists, engine missing** — live terminals in tiles, real status badges, launch/stop,
broadcast delivery, per-agent health with versions, profile env injection, worktrees per session,
persistence/restore, notification delivery, activity feed persistence, JSON export source.

**(b) Engine exists, UI missing** — worktree cleanup + confirm row (core refuses unsafe removals),
"relaunch interrupted session" semantics, shared-folder warning (`git_worktrees_enabled` off),
keychain pending-cleanup errors, registry validation errors, PTY write errors, agent version
parsing, session row for live sessions vs stored-only sessions.

**(c) Neither** — idle status badge, light theme, sound, close confirmation, focus ring, loading
states, destructive confirmations, command palette beyond quick switch, transcript search/export,
usage/cost, per-agent status parsers, drag-to-split.

---

## 4. Replan

### 4.1 Architecture decision: one process, one seam

Keep the single-process GUI (no IPC, no async runtime): the UI thread owns the engine and polls it
once per frame. Insert a **DataAccess seam** so the finished UI can run on mock data today and on
the engine tomorrow, page by page.

```
ui (pages, widgets)  ← Snapshot {projects, agents, sessions, activities, profiles, settings, health}
        │                     ▲
        └── Command ──────────┘
                │
        ┌───────┴─────────────────────────────┐
        │ Engine trait                        │
        ├─ MockEngine   (current mock.rs)     │
        └─ LiveEngine   (ucal-core)           │
              SessionManager · SqliteStore · AgentRegistry · keychain · git
```

- **Commands** (typed, one per user action): `Launch{agent,project,profile,label}`, `QuickLaunch`,
  `Stop`, `Relaunch{stored_id}`, `Focus`, `Broadcast{recipients,prompt}`, `AddProject`, `SelectProject`,
  `PinProject`, `ForgetProject`, `AddAgent`, `SetAgentEnabled`, `CheckAgent`, `AddProfile`,
  `UpdateProfile`, `DeleteProfile`, `UseProfile`, `SetSetting`, `ResetSettings`, `ClearActivity`,
  `ExportActivity`, `CleanupWorktree{session}`.
- **Snapshot** carries view models, not core types, so the UI never learns about PTYs:
  `SessionRow{id, source: Live|Stored, agent, project, title, status, progress, branch, elapsed,
  profile, worktree, detail}`, `AgentRow{…, health: Checking|Missing|Available|Version|Error}`,
  `ActivityRow{…}`, `ProjectRow{…}`, `ProfileRow{…}`, `SettingsView`, `LayoutView`.
- `LiveEngine` translates `SessionManager` summaries + `vt100` snapshots + SQLite rows into those
  view models; `MockEngine` returns today's `mock.rs` data. UI code stays untouched.
- Terminal bytes never enter the view-model layer: tiles pull a `TerminalGrid` from the engine by
  session id.

### 4.2 Persistence mapping

| Prototype entity | Table | New columns/tables |
|---|---|---|
| project{name,path,branch,pinned,sessions} | `projects(path, pinned, last_used_unix)` | `name`, `branch` (branch is git-derived, store display only) |
| session{agent,project,title,desc,status,progress,branch,elapsed,started,detail} | `sessions(project_dir,command,args_json,status,rows,cols,profile_id,worktree_*)` | `title`, `started_at`, `exit_code`, `agent_id` |
| activity{kind,agent,project,text,time} | — | **new** `events(id, at_unix, kind, session_id, agent_id, project_id, text)` |
| profile{name,desc,shell,worktree,readonly} | `profiles`, `profile_environment_variables` | `description`, `shell`, `readonly` |
| settings{7} | `app_state` | `sounds_enabled`, `confirm_close`, `worktree_warn`; drop `telemetry` |
| UI state | `app_state` | already covers layout/selection; add `maximized_session` |

Derived fields (`elapsed`, `progress`, `started`) become computed in the engine: elapsed from
`started_at`, progress from the agent's own progress output when available, otherwise
"unknown" (the prototype's percentages are fiction and must not be invented).

### 4.3 Milestones

Sizes are relative (S < 1 day, M 1–3, L > 3).

| # | Milestone | Scope | Acceptance | Size |
|---|---|---|---|---|
| **M0** | Prototype port (done) | UI + schema + CI | 8 pages match screenshots, clippy/fmt/test green | — |
| **M1** | Seam (done) | `Engine` trait, `Snapshot`/`Command`/`EngineEvent`, `MockEngine`, UI wired to it | Zero visual change; every prototype interaction goes through a command | M |
| **M2** | Live sessions | `LiveEngine` PTY launch/stop/focus/relaunch, terminal grid inside tiles, live status badges, real counts, broadcast writes | Launch Claude/Codex from Quick launch and modal; badge follows process; stop/restart works; two PTYs isolated; tiles resize | L |
| **M3** | Persistence | projects/sessions/profiles/settings/layout + restore + interrupted relaunch | Kill and restart the app: same project, layout and session list; interrupted rows offer Relaunch; no reattach claims | M |
| **M4** | Agents | registry → Agent library, async version checks, Configure writes TOML, enable persisted | Detected/versions match `--version`; bad TOML shows inline error; disabling blocks launch | M |
| **M5** | Profiles & secrets | CRUD, keychain env, project override, extra argv, `Use profile` selects launch profile | Launch uses profile agent/args/project; missing secret blocks launch with a clear error; nothing secret in SQLite/argv/logs | M |
| **M6** | Worktrees | per-session worktree, badge in card/tile, cleanup confirm row, shared-folder warning | Two agents on one repo never touch the same files; cleanup only removes clean, registered worktrees; warning respects the setting | M |
| **M7** | Activity & notifications | `events` table, feed from real events, waiting/exited notifications, action toasts, sound | Feed shows real transitions after restart; notification contains only agent+project; dedup per transition | M |
| **M8** | Settings completion | restore, notifications, sounds, confirm close, worktree warning; **light theme**; drop telemetry toggle | Every toggle changes observable behaviour; both themes meet contrast | M |
| **M9** | Comparison & polish | real broadcast selection UI, transcript export (JSON/MD), command palette (launch + navigate), idle badge, focus ring, drag-to-split parity | A user can send one prompt to N agents and diff outputs; keyboard-only path exists | L |

Ordering: M1 → M2 → M3 are strictly sequential (each unlocks the next). M4/M5 can run in parallel
with M3 (both are store/registry bound, independent of PTY lifecycle). M6 depends on M2+M3.
M7 after M3. M8 after M7 (needs real state to toggle). M9 last, except the idle badge and focus
ring, which are cheap and should ride along M2.

Gates: after M2 the app must be usable for real work (launch, watch, stop) even without
persistence. After M3 it must survive a crash without lying about state. After M6 the PRD's
P0/P1 set (F1–F10) is complete.

### 4.4 Replace or fix prototype behaviours when wiring

| Prototype behaviour | Replace with |
|---|---|
| Activity "Clear filters" wipes the list | Clear the three filters |
| Broadcast "Targets: 3 selected sessions" is static text | Recipient checkboxes over live sessions + count |
| Launch modal ignores the selected profile | Store `profile_id` on the session and resolve env at launch |
| Progress percentages are invented | Show real progress only if the agent reports it, else an indeterminate bar |
| `stop` marks the session exited forever | Keep the stored row, allow relaunch (new PTY), never reattach |
| Agent "Check" only toasts | Async check that updates the card state |
| `Use profile` only toasts | Selects the profile used by the next launch (rail/quick-launch badge) |
| Settings are inert | Each toggle drives engine behaviour (M8) |
| Profile `readonly`/`worktree` flags unused | Worktree flag drives isolation; `readonly` maps to a documented launch strategy (e.g. advisory banner + optional `--read-only` per adapter), never silently ignored |

### 4.5 Do not build

Telemetry ("Share anonymous usage diagnostics") — remove the toggle; there is no collector and the
PRD forbids terminal-content telemetry. Also out of scope: LLM proxying, bundled agents, cloud
sync, plugin API (F15) until the declarative registry is exhausted.

### 4.6 Risks and mitigations

1. **Terminal fidelity** (`vt100` vs real TUIs on Windows/ConPTY). Mitigation: per-agent smoke
   matrix (Claude, Codex, Gemini, Aider, OpenCode) before M3; keep the option to swap the parser.
2. **Per-frame cost** of snapshots (cells → view models). Mitigation: revision counters, cache the
   grid per session, redraw only dirty rows.
3. **Status detection** is literal-substring today. Mitigation: strip ANSI before matching, allow
   per-agent `waiting_for_input`, add idle as a separate state so "waiting" is never inferred.
4. **Worktree cleanup** can destroy work. Mitigation: keep the core's clean/registered checks,
   add a confirm row that lists the path and branch, never auto-delete.
5. **Keychain** may be unavailable (Linux CI). Mitigation: block launch with an explicit error,
   keep the cleanup-tracking table (already built).
6. **No UI tests.** Mitigation: add an egui headless harness (`Context::run`) asserting page
   structure + a manual screenshot walkthrough per milestone (used for M0 already).

---

## 5. M1 delivered (seam)

Files: `engine.rs` (domain view models, `Snapshot`, `Command`, `EngineEvent`, `Engine`),
`mock_engine.rs` (`MockEngine`: prototype data + prototype mutations), `app.rs` (projection +
`dispatch`/`refresh`, UI state only), `actions.rs` (every `Action` → one `Command`).

- The UI reads `AppState::snapshot` through thin accessors (`projects()`, `filtered_sessions()`,
  `live_sessions()`, …); it no longer owns domain data.
- `AppState::dispatch` refreshes the projection and turns engine events into UI effects
  (`SessionCreated` selects the row, `ProjectCreated` selects the project, `Toast`/`Error` show a
  toast).
- `MockEngine` reproduces every prototype mutation with the prototype's exact strings, so the
  screenshots are unchanged.
- Tests: 8 engine tests (launch, validation, fallback title, stop/restart, settings, projects,
  broadcast, snapshot isolation) + 7 action-path tests (launch confirm, quick launch, invalid
  launch, settings/pins, stop→restart, add/edit records, profile use) + 2 pure `Snapshot` tests.
- Latent bug found and fixed: generated ids used to restart at `1`, so a new project could reuse
  `p2`. Generator now starts above the seed range and a regression test asserts id uniqueness.

## 6. M2 slice 1 delivered (terminal surface)

- `engine.rs`: `TerminalCell`, `TerminalGrid` (row-major cells, `cell`/`cell_mut`, wrapped
  `write_segment`, clamped `set_cursor`, `row_text`), `Snapshot.terminals: HashMap<String,
  TerminalGrid>`, `Snapshot::terminal(id)`, and the `Engine::resize_terminal(id, rows, cols) ->
  bool` hook (the seam a PTY resize will use).
- `terminal.rs`: measures the real monospace metrics from a rendered galley, reports the cells
  that fit a rect, and paints the grid — run-merged text, per-cell background, inverted cursor
  block. Clipped to the tile body, top-left aligned.
- `cards.rs`: the live tile measures its body, asks the engine for that many cells, then paints
  the grid; the prototype's title/description/progress body is kept as the fallback for sessions
  without a grid (e.g. a session the store restored without a live process).
- `mock_engine.rs`: every session carries a demo transcript built from its own mock data
  (`$ agent`, `● title`, branch · elapsed, `✓` detail sentences, status line) with greedy word
  wrap, so tiles never split words like a hard-wrapped raw stream would. Transcripts are rebuilt
  on launch, stop, restart and resize; `resize_terminal` answers `false` when the size is
  unchanged, so per-frame calls cost nothing.
- Tests: 26 app tests (grid wrap/clamp, cell fitting, colour round-trip, transcript contents,
  resize no-op, launch/stop transcript updates, word wrap) + 37 core.

Live canvas verified by screenshot in both 2-up grid and focused single-tile modes: columns
aligned, cursor visible, no split words, no clipping.

## 7. M2 slice 2 delivered (input layer)

- `terminal_input.rs` (restored from `HEAD`, adapted): `key_bytes` (cursor/function/tilde
  sequences, Ctrl/Alt prefixes, Ctrl+Space..Ctrl+8 control bytes), `translate` (text, paste with
  bracketed-paste framing, copy/cut semantics, suppress-duplicate-text after Ctrl keys),
  `translate_mouse` (press / press-release / button-motion / any-motion, SGR + UTF-8 + legacy
  encodings, fractional wheel remainder), `cell_coordinates`, `screen_text`.
- Pure and unit-tested: 8 tests cover navigation encodings, application-cursor mode, paste
  framing, Ctrl+Shift+C vs Ctrl+C, mouse mode gating, report encodings, clamp on release and
  wheel remainders.
- Routing: `AppState::input_target()` = the focused tile, only on the Live page, only while no
  dialog owns the keyboard, and only for an active session with a grid. `pump_terminal_input`
  runs once per frame after painting, so it sees the surfaces painted that frame; bytes go out as
  `Command::WriteInput`, copy requests go to the clipboard and a toast.
- Focus: entering the canvas focuses the selected session; clicking a tile maximises and focuses
  it; the focused tile shows a `⌨ TYPING` marker. Ctrl+L jumps to the canvas, Enter confirms and
  Escape closes dialogs (listed in Help & shortcuts).
- The mock engine echoes input into its demo transcript (text, Enter, Backspace, `^C`, escape
  sequences swallowed), so the whole path is demonstrable before a PTY exists.

## 8. M2 slice 3 delivered (live engine)

- `LiveEngine` implements the same `Engine` trait on top of `ucal-core`: `SessionManager`
  (PTYs + `vt100` parsers), `SqliteStore` (projects, settings, session rows), `AgentRegistry`.
  `AppState::live()` boots it; `UCAL_ENGINE=live` selects it, otherwise the prototype data stays.
  A bootstrap failure falls back to the prototype engine with a toast explaining why.
- `Engine::tick()` added to the seam: the live engine polls PTYs at most every 33 ms, re-projects
  statuses/elapsed labels and re-reads grids only when output arrived. The Live page requests a
  33 ms repaint so terminals animate without mouse movement.
- Mapping: `s<core id>` view ids (core ids never leak), `SessionStatus` (Running/Idle →
  Running, WaitingForInput → Waiting, Exited/Error), `TerminalSnapshot` → `TerminalGrid`
  including application-cursor, bracketed-paste, mouse mode and encoding.
- Commands wired: launch (with the agent's `waiting_for_input` patterns), quick launch, input,
  stop, restart-as-relaunch, broadcast to every active session, add project, pin project,
  settings get/set/reset, clear activity. Registry/profile editing (M4/M5) and activity export
  answer with an explicit "not yet" error instead of silently doing nothing, and `telemetry`
  is refused because UCAL never collects terminal content.
- `resize_terminal` drives `SessionManager::resize`, so tiles size the real PTY (verified: a
  12×40 tile resizes the child process).
- Tests: 6 engine tests against real `cmd.exe` PTYs (output reaches the grid, exit status,
  typing reaches the process, resize, validation errors, projection hygiene) and 2 AppState
  integration tests (launch → focus → keystrokes → output, and the "cannot do that yet" path).

## 9. Verification

`cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and
`cargo test --workspace` (42 app + 37 core) are green, three runs in a row. Screenshots of the
live engine show a real `cmd.exe` in the tile: `echo live-pty-works` typed through the seam
returns `live-pty-works`, with the block cursor after the prompt and the rail footer reading
`UCAL LIVE`.

## 10. M3 delivered (persistence and honest restore)

- Seam: `Snapshot.restore` (`Restore { layout }`) tells the UI what workspace to reopen, and
  `Engine::save_view(&ViewState)` takes layout/selection back, called only when the user moved
  something (AppState compares against the last saved value each tick).
- `LiveEngine::recover()` runs on startup: `SqliteStore::recover_startup` marks rows that were
  running as `interrupted`, and every stored row becomes a restore-only view (`h<row id>`) with
  no terminal grid and no running badge. Nothing is ever shown as running without a live PTY.
- `SessionStatus::Interrupted` added to the seam (neutral badge, `interrupted` key, included in
  the `exited` filter) so the badge tells the truth instead of reusing `Exited`.
- Relaunch: `Command::RestartSession` on a restore-only row rebuilds the launch from its persisted
  `SessionMetadata`, reuses the same store row (status back to `running`) and replaces the
  interrupted view with the live one.
- Destructive actions ask first: stopping a live session opens `Modal::ConfirmStop` and only
  kills the process on confirm. The prototype engine keeps its instant stop, so prototype behaviour
  is untouched.
- Persisted: layout (`live_layout`) and selected session (`select_session`). Known gaps, both
  documented rather than faked: the maximised tile has no column in the schema (survives
  navigation in a run, not a restart), and the store has no two-up layout, so `grid2` maps to
  `split_vertical` in both directions.
- Tests: 3 live-engine tests (a killed run reopens as `Interrupted` and relaunches into a live
  session; layout + selection round-trip through a second store handle; stopping a restore-only
  row is a toast) and 2 AppState tests (layout comes back from the store; stop asks before
  killing). 47 app + 37 core tests.

## 11. Verification

Killed the live app mid-session and reopened it: the overview showed `Active sessions 00`, the
card badge read `INTERRUPTED` with "Restored from the session store. The process is no longer
running.", and the live canvas opened on the same workspace with the same honest tile — no tile
claiming to run. `cargo fmt --check`, `cargo clippy -D warnings` and `cargo test --workspace`
are green.

## 12. M4 delivered (agent library, projects, profiles)

Core additions (`ucal-core`, all backwards compatible):

- `AgentDefinition.enabled` (serde default `true`) so an agent can be switched off without
  deleting its configuration.
- `AgentRegistry::upsert` / `upsert_into` / `save`: validates one entry the way `parse`
  validates a whole file, re-parses the serialized TOML before writing ("refusing to write an
  unreadable registry"), and writes atomically through `agents.toml.tmp` + rename.
- `ProfileDefinition.description` with a `profiles.description` column and an `ALTER TABLE`
  migration for existing databases, so the form's description field is actually stored.

Live engine:

- Register / edit / enable agents: all three write `agents.toml` and republish the library.
  Adding an agent whose slug already exists is refused rather than silently replacing it.
- Version check runs the agent's `version_check` argv (or `--version`) and is polled from
  `tick` — a slow CLI never stalls a frame. Results land in the card's VERSION line.
- Launch refuses an agent that is disabled in the library, and says which one.
- Project edit validates the directory with `validate_project_directory`, upserts the path,
  selects it and republishes, so renames/relocations survive a restart.
- Profiles: create / edit / select through `SqliteStore`, validated with
  `validate_profile_definition`; the card shows the description, the agent and the args.
- Tests: 4 live-engine tests (registry file round-trip incl. duplicate/toggle/edit and
  unchanged version_check, version check landing in the view, profile CRUD + reopen, project
  validation refusing a missing directory) and 1 core test (upsert round-trip through a file,
  invalid entries refused without touching the file). 51 app + 38 core.

## 13. Verification

Ran the live engine against a temp `LOCALAPPDATA` with a hand-written `agents.toml`: the library
rendered all three adapters with `DETECTED` / `NOT DETECTED` badges from the real executables,
`VERSION not checked` before a check, and `Enabled for launch` from the stored flag. Editing the
stored flag to `enabled = false` and reopening the app flipped that card to `Disabled` with an
`Enable` action, and the other two cards kept `Disable`.

### Flaky test fixed

The core suite failed intermittently (`pty_process_starts_in_the_persisted_worktree_path`):
the test unwrapped `remove_dir_all` on its temp root while Windows still held the directory
briefly after the child exited. Cleanup now retries and never fails an assertion about process
behaviour; six consecutive core runs are green. Remember this if CI shows a single core failure.

## 14. M5 delivered (profiles and secrets)

- Core: `ProfileDefinition` gained `worktree` and `readonly`, stored as `profiles.worktree` /
  `profiles.readonly` with an `ALTER TABLE` migration, plus the profile flags/description
  round-trip test.
- `profile_secrets.rs` restored from `HEAD` and trimmed: `ProfileSecretStore` trait, the OS
  keychain implementation (one service per profile id), `resolve_environment`, `store_secret`,
  `forget_secret`, and 5 tests against an in-memory keychain (complete profile, missing entry,
  unavailable keychain, per-profile scoping, no-variable profiles never touching the keychain).
- Launch binding: a profile contributes `extra_args`, its pinned project path, a session worktree
  when `worktree` is set, and its environment (read from the keychain). Every declared variable
  must resolve first: a missing secret or an unavailable keychain refuses the launch and names
  the variable instead of starting the agent with half an environment.
- Selection: an explicit profile id from the dialog wins; otherwise the profile selected with
  "Use" on the Profiles page applies, which is what that action promises.
- `readonly` is stored and shown but not enforced; the plan and schema say so rather than
  implying a sandbox.
- Robustness: `impl Drop for LiveEngine` stops every PTY it owns, so quitting or dropping the
  engine no longer orphans children that hold worktrees open (verified: 18 live tests spawn and
  stop shells without leaving a single `cmd.exe` behind).
- Tests: 60 app + 39 core. New: profile args reach the process, missing secret refuses the
  launch and the value enables it, a worktree profile fails clearly outside a repository, the
  selected profile applies when the dialog sends none.

## 15. Verification

Live engine, real shell: quick launch, Ctrl+L, `echo m5-launch-ok` typed through the seam and
echoed back by `cmd.exe`; the tile shows `⌨ FOCUS` (renamed from `⌨ TYPING` because it marks the
tile that receives keys, not an active keystroke).

## 16. M6 delivered (broadcast, session manager, activity)

Core:
- `activity` table (`kind`, `agent`, `project`, `message`, `at_unix`) with `insert_activity`,
  `list_activities(limit)` and `clear_activities`; summaries only, never terminal content.
- `delete_session(id)`, which also clears the `selected_session_id` reference so a removed row
  cannot stay selected.

Engine seam:
- `Command::Broadcast { text, targets }`: an explicit target list wins, an empty list means
  "every active session", and zero running targets is an error rather than a silent no-op.
- `Command::DeleteSession` (stops a live process first, then drops the row) and
  `Command::CleanupWorktree` (refuses while the session runs, then defers to
  `cleanup_session_worktree`, which already refuses paths or branches that are not the
  session's own).
- `Session.worktree` exposes the managed checkout path to the UI.
- `MockEngine` keeps prototype behaviour: delete removes the row, cleanup answers "no managed
  worktree".

UI:
- The Broadcast panel is real: one chip per running session with a filled/hollow marker, a live
  `N selected session(s)` count, and a first toggle that materialises "all" into an explicit
  list before removing one.
- Session details gained Stop/Restart, Remove session and Clean up worktree, each destructive
  one behind `Modal::ConfirmDelete` / `Modal::ConfirmCleanup` with text that names the session
  and the worktree path. Modals can now emit actions, so management lives where the user already
  looks instead of adding a fifth table button.
- Activity is persisted through the engine and reloaded at startup with relative time labels
  ("Just now", "12m ago", "3h ago", "4d ago"), newest first, capped at 50.

Tests: 67 app + 41 core. New: activity store round-trip (newest first, limit, clear, survives a
second handle), delete-session row + selection reference, broadcast reaches only the chosen
session, broadcast with no targets errors, activity survives a restart and clears, delete stops
and drops a running session, cleanup refused without a worktree, target toggling seeds the list,
delete asks before forgetting.

## 17. Verification

Mock mode: the Broadcast panel renders one chip per running agent with a live "4 selected
sessions" count (the prototype hard-coded "3 selected sessions"). Live mode: two sessions
launched from one row of chips, activity persisted across a restart. Behaviour beyond the two
screenshots is covered by the tests above.

## 18. M7 delivered (activity queries, agent references, worktree visibility)

- Core: `ActivityQuery { kind, project, search, limit }` and `SqliteStore::query_activities`,
  which narrows in SQL (kind/project equality, `LIKE` across agent, project and message).
  `list_activities` is now a thin wrapper. Activity tests cover every filter plus the limit.
- Seam: `Engine::set_activity_filter(&ActivityFilter)`; `AppState` compares the filter against
  the last one it sent and re-queries only when the user changes a control (typing in the search
  box, switching type or project). The prototype engine keeps filtering its in-memory feed, so
  mock behaviour is unchanged.
- Export writes the *current* feed (filtered), through a configurable path so tests never touch
  the repository; quotes and control characters are escaped.
- The Activity page's "Clear filters" finally clears filters instead of deleting history, and
  history deletion moved to its own "Clear history" action behind `Modal::ConfirmClearActivity`.
- Profiles warn about broken references: `Profile.agent_missing` is set when the stored
  `agent_id` is not in the registry, the card shows an amber "Agent missing" badge, and a launch
  through such a profile is refused with the agent id named. (The guard still matters for registry
  files edited by hand; inside UCAL a rename now moves the profiles with the agent, so it cannot
  create this state.)
- Worktrees are visible and cheap to clean: sessions running in a managed checkout show `⌂` in
  the branch column, and the session toolbar offers "Clean up worktrees (N)" when stopped
  sessions hold any, behind `Modal::ConfirmCleanupAll`; `Command::CleanupWorktrees` reports how
  many were removed and how many failed.
- Flaky-test cleanup finished: every `remove_dir_all(...).unwrap()` in core tests now uses the
  tolerant helper, so the PTY tests cannot fail on Windows handle release.

Tests: 71 app + 42 core. New: SQL activity filters (kind/project/search/limit), export content
and escaping, missing-agent profile flagged and refused, filters cleared without deleting
history (and a confirmed wipe), plus the worktree/bulk-cleanup paths.

## 19. M8 delivered (honesty sweep)

- Settings rows are now typed (`Row::Toggle` / `Row::Fixed`), and two of them cannot be switched
  at all because this build cannot honour them:
  - "Share anonymous usage diagnostics" is a statement with an "Always off" badge — there is no
    collector and terminal content is never captured.
  - "Desktop notifications" carries a "Not available" badge; OS toasts are not wired, and the
    text says session notices appear inside UCAL instead.
- Session notices are real and wired: `Engine::tick` now returns `EngineEvent`s, the live engine
  raises one on every edge transition to *needs input* or *exited* when the "Session notices"
  toggle is on, and `AppState::tick` routes them through the same toast path as commands.
- First-run guidance: `widgets::empty_action` renders an empty state with one primary action, used
  where an empty list used to be a dead end — Overview ("no sessions in this project" →
  "Launch agent"), Agent library (→ "Register agent"), Projects (→ "Add project").
- Tests: 72 app + 42 core. New: a session notice is raised on exit only when the setting is on.

## 20. Verification

The settings page was rebuilt around the typed rows; a screenshot attempt landed on the Profiles
page instead (which rendered cleanly), so the new fixed rows are verified by code and the existing
`static_row` widget rather than by eye this round.

## 21. M9 delivered (docs, audit, release)

- Audit, command reachability: all **23 `Command` variants are constructed from the UI layer**
  (`actions.rs` / pages), so no command is dead and no control is a no-op. The live engine's
  match is exhaustive, so the old "cannot do that yet" catch-all is gone: anything that cannot be
  honoured now refuses by name (confirmations, sounds, telemetry).
- Audit, settings: every toggle the page can show is stored — `restore`, `notifications`,
  `worktreeWarn`, `theme`. Two rows are statements rather than switches (confirmations are always
  on; telemetry is always off) and one is a badge because the build cannot honour it (desktop
  notifications). Two real bugs were found here: the live engine matched snake_case keys while the
  UI sends camelCase (so `confirmClose`/`worktreeWarn` fell into "unknown setting"), and `theme`
  had no handler at all. Both fixed, with a round-trip test.
- Copy truth: five strings told the user "launch is simulated", "prototype state", "not connected",
  "prototype data" — now engine-aware. In live mode the quick-launch caption, the workspace-health
  card, the activity footnote and the settings About rows describe PTY sessions, the local store
  and the keychain instead.
- PRD: the "repository state" paragraph and the worktree-cleanup paragraph were factually wrong;
  both rewritten. A new section 20 is a per-area implementation table (implemented / prototype-only
  / deferred) so the product document can be read against the code.
- Release hygiene: `the_shipped_default_registry_boots_a_usable_engine` parses the exact registry
  UCAL writes on first run and boots an engine from it, asserting a coherent projection — a broken
  default cannot ship silently. Live boot against a temp store was also checked by hand.

Tests: 74 app + 42 core. Final state: `cargo fmt --check`, `cargo clippy --workspace
--all-targets -- -D warnings`, `cargo test --workspace` all green; the live app starts, renders
and exits cleanly.

## 22. Post-milestone releases (0.3.0 → 0.6.0)

After M9 the plan went into release cadence, driven by dogfooding and the PRD's
remaining P1/P2 items. Each release kept the three-OS CI matrix, `cargo-deny`
policy and release binaries green.

### 0.3.0 — the port ships

Custom window chrome replaced the native title bar (drag, double-click
maximise, custom window buttons, eight invisible resize strips); the sidebar
became full-height and collapsible, with the collapsed state persisted; the
live engine became the default so the app opens on the real workspace. Three
real bugs were fixed along the way: modals opened by clicking a control outside
their own rect closed themselves on the opening frame (the header search pill
and top-right launch button had never worked by mouse); a live tile's
whole-card click handler shadowed its own header buttons, which is why the
header's Maximize button was dead code; and on Unix the PTY reader's EOF made
clean exits read as failures.

### 0.4.0 — F11 and F12

The command palette (F11): Ctrl+K opens a type-to-filter palette over
navigation, launches, profiles and workspace utilities, with keyboard-first
selection. Profiles gained agent and project-override bindings from the UI,
validated against the registry and persisted, which is what the palette's
profile entries launch. Profile cards show the agent and workspace they launch.
Transcript export (F12): a maximized tile writes the whole terminal history —
scrollback plus live screen, soft-wrapped rows joined — to a text file, and
when a session exits its history is filed with its stored row so the
sessions-page search matches transcript content (F12's search half), with a
green marker on rows that matched through their transcript.

### 0.5.0 — F13 and F14

Shareable team config (F14): Settings exports every agent and profile as TOML
next to the registry, with variable names but never values; import merges it —
new agents join through the validated atomic registry write, existing ones are
left alone, profiles are upserted by name, and missing variable names are
declared with empty keychain entries. Usage view (F13): the Overview gains
per-agent token totals for the last seven days, read from the files the agents
themselves write (Claude Code's session JSONL, deduplicated per API call — one
call spans several lines with a growing `output_tokens`, so per-line counting
over-counts by more than 2x); costs appear only where an agent exposes them.

The README screenshots were re-captured against the current chrome, including a
real Claude Code session in the live canvas shot.

Tests at 0.5.0: 105 app + 49 core.

### 0.5.6 pre-release — dogfooding round one

Two items came straight from using the app. Project removal: the store
already had `remove_project`; the seam, both engines, a confirmation dialog
and a per-card Remove button now expose it, with a named refusal while a
session is active in the project and selection cleanup on removal
(`ProjectRemoved` crosses the seam). Fullscreen live view: a Fullscreen
control on the canvas fills the entire window content with the focused
session's terminal - the rail, top bar and canvas chrome are skipped for
that mode in the shell - and Esc or the tile's exit button returns to the
grid; the mode is ephemeral and navigating away clears it.

### 0.5.6 — the plan review closes its gaps

The plan review found real items behind the docs: Idle status existed in
the core (tracker, five-second threshold, tests) but the projection
collapsed it into Running, so the README's promised "idle" never showed;
both fixed, with an Idle filter option and a seam-mapping test. The exit
code the core already reported is now persisted (sessions.exit_code) and
shown in the session details. The PRD's stale "waiting patterns do not
normalize ANSI" line was corrected, and §23 records sound and
drag-to-split as deliberate non-goals instead of letting them stay
half-scoped in the milestone table.

### 0.5.6 pre-release — density and fullscreen polish

Dogfooding continued: the fullscreen live view had a phantom 36 px strip
above the tile (the grid still offset below the unpainted controls strip) -
the tile now owns the canvas outright. The app launches maximized. A
density pass trims the chubby chrome: sidebar 246 to 218, page padding 25
to 18, panel padding 13/14 to 10/11, cards 168/198/224 to 148/176/196, and
the live tile header/footer 41/28 to 34/24 with 8 px gaps. Follow-ups:
focusing a session no longer teleports to the Overview (selection + toast),
icon buttons got real hit targets, and `docs/screens/refresh.ps1` regenerates
the static shots. The tall-window trick (window taller than the screen, top
off-screen, PrintWindow still captures) finally let the Team config buttons
be click-verified: export wrote the TOML beside the registry and an import
through the real dialog merged a probe agent into it. The first cut
clipped the project card's action row (the shell inset still took 28 px
vertical); the card interior inset dropped to 10 and project cards settled
at 158 px, verified button-row-clear on projects, agents and profiles.

### 0.5.5 — aider completes the adapter set

The aider adapter reads `~/.aider/analytics.jsonl`, the opt-in log the
agent itself writes: `message_send` events carry per-message
`prompt_tokens`, `completion_tokens` and `cost`, summed per UTC day from
the event's unix timestamp, while the cumulative `total_cost` is never
summed again. No file means the user opted out — the honest result is
nothing, not an invented zero. A custom `--analytics-log` path is not
discoverable and the docs say so.

### 0.5.4 — OpenCode joins the usage view

The OpenCode adapter reads the agent's own storage with the database
preferred: `opencode.db` and the v2 `opencode-next.db` are opened read-only
(`mode=ro`, so the running CLI keeps its WAL lock), the legacy
`storage/message` JSON tree is read only when no database file exists so a
migrated install is never counted twice, and an unreadable database yields
no entries for that refresh rather than an error — the 60 s usage refresh
simply retries. OpenCode decomposes its own tokens (`input` excludes the
cache reads, `reasoning` is separate and billed at the output rate), so the
adapter folds reasoning into output and takes OpenCode's `cost` figure only
when it is positive; a zero cost (subscription, local models) stays "no cost
exposed".

### 0.5.3 — Gemini joins, input semantics unify

The Gemini CLI adapter reads `~/.gemini/tmp/*/chats/session-*.json(l)`
(honouring `GEMINI_DATA_DIR`/`GEMINI_DIR`): `type == "gemini"` messages with
a `tokens` object count, the cached part reported as the cache-read bucket
and subtracted from the input figure, thought tokens staying in the output,
day from the message's UTC timestamp with the session `startTime` as
fallback. Gemini exposes no cost. The same pass unified input semantics
across adapters: every input figure now excludes the cached part, so Codex
rows changed meaning (its rollouts carry cached tokens inside the input
total) and the panel no longer mixes two conventions.

### 0.5.2 — Codex joins the usage view

The Codex CLI adapter reads `~/.codex/sessions` rollout files the way Codex
actually writes them: per-response `token_usage_record` lines are summed per
UTC day and deduplicated by `response_id` (a resumed thread replays its
ancestor's records into the new file), and older files fall back to the last
cumulative `token_count` snapshot — a running total that is never summed, with
threads sharing a lineage keeping only the largest total so replayed history
is not counted twice. Codex's own arithmetic puts `cached_input_tokens` inside
`input_tokens`, so the cache-read bucket reports it rather than adding it on
top. Codex exposes no cost, so its rows say so.

### 0.5.1 — the last deferrals close

The three items §23 had been carrying all landed. Double-click-to-maximize
uses its own 500 ms window instead of egui's built-in 0.3 s detection, so it
is robust and verifiable with synthetic input. Extended scrollback became a
real persisted setting: a Settings toggle makes new sessions keep 5000 lines
instead of 1000 (running sessions keep the buffer they were born with). The
read-only profile flag stopped being advisory: adapters can declare
`readonly_args` in `agents.toml`, a read-only launch appends them to the
child's argv, and the tile shows a READ-ONLY badge — verified end-to-end
against a real PTY. Tests at 0.5.1: 106 app + 53 core.

### 0.6.0 — the interface is re-based on design schema v2

A second prototype arrived (`ucal-prototype.html`) with a new information
architecture, and the app was re-based onto it (`docs/design-schema-v2.md`):
IBM Plex Mono everywhere, amber accent on teal-charcoal, a warm-paper light
theme, status as colour + shape, top-bar tabs with `g`-chords, a projects
sidebar, a session inspector, a status bar, a Wide pane layout and a Compare
view. The honesty rules carried over and sharpened: the prototype's transcript
blocks, approval buttons and diff statistics are simulation, so the port keeps
only UCAL-owned facts and states the refusal in the interface - the Compare
cards show status, branch, worktree, exit code and uptime, and the "files
touched" section says why the rest cannot be shown. The theme tokens carry
test floors (4.5:1 small copy, 3:1 controls) which lifted two of the schema's
light-theme values; the deviation is documented in `theme.rs`.

### License (DEC-1)

MIT, chosen 2026-12-06: the project is local-first tooling with no service
component, and every dependency is MIT/Apache-compatible (enforced by
`cargo deny` in CI). Recorded in `LICENSE` and the README.

## 22b. Decision record (checklist E5)

- **UI framework: egui/eframe 0.33.** Chosen for one Rust toolchain across the
  three shipping platforms, immediate-mode repaint tied to engine ticks (no
  retained widget tree to keep in sync with the terminal grid), and a small
  dependency footprint (egui, eframe, winit, glutin/wgpu via eframe's default;
  no HTML/CSS runtime, no Electron). Cost: custom chrome is hand-painted and
  the visual language lives in `docs/design-schema-v2.md`.
- **Remote/SSH sessions: out of scope.** UCAL launches local processes in a
  local PTY. Running an agent on a remote machine is the agent's or SSH's
  job (launch `ssh host claude` as the agent command); UCAL does not manage
  remote PTYs, port forwarding or credentials.
- **Platform order: Windows first, then macOS, then Linux.** The CI matrix
  runs all three on every push; Windows is the development platform and the
  one dogfooded daily, so ConPTY quirks (force-kill orphans, Unicode cwd)
  were found and documented first.
- **PRD assumptions held:** "never read terminal content" means the app never
  parses agent output for anything but the declared waiting patterns and the
  rendered grid; telemetry is ALWAYS OFF — the PRD's opt-in metrics (MET-3..5)
  have no collector and no toggle, and that gap stays open until the PRD
  defines one.
- **Metrics without telemetry (MET-3/4/5):** usage numbers come from the
  agents' own local records (aider's chat history, OpenCode's storage, session
  transcripts) read locally; nothing leaves the machine.

## 23. What is deliberately not done

- Sound and drag-to-split were the last two half-scoped items and both are
  now built: sound cues are a Settings toggle playing the platform's own
  notification sound on needs-input/exited transitions (no bundled audio
  assets), and the live canvas grid supports dragging a tile onto another
  to swap the panes, with the drop target highlighted. The swap is a
  canvas arrangement, deliberately not persisted: sessions restore in
  store order, like every other surface.
- Terminal tiles keep the dark palette in the light theme (the ANSI colours
  an agent emits are not restyled). Everything else on the old deferral list
  has since landed: the read-only profile flag now drives the launch (an
  adapter's `readonly_args` in `agents.toml` are appended to the child's argv
  and the tile shows a READ-ONLY badge; agents without that argv keep the
  flag advisory), and scrollback is a preference — 1000 lines by default,
  5000 with Extended scrollback, persisted in SQLite and applied to sessions
  launched after the change. Double-click-to-maximize uses its own 500 ms
  timing window in the title-bar handler instead of egui's built-in 0.3 s
  detection, so it is verifiable and no longer timing-luck.
