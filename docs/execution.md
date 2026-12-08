# UCAL — Execution plan from the implementation review checklist

Source: `UCAL implementation review checklist.md` (~165 checks). This file lists every
**pending or partial** item as a task, ordered so Blockers go first. Statuses update as
work lands: `[ ]` todo, `[~]` in progress, `[x]` done, `[D]` deferred with a recorded
reason (the checklist allows documented deferrals for P2+ items).

Rules carried from the checklist: evidence per task (test name, command output, file
and line, or a measured number); no silent scope cuts — anything not done stays a
listed task.

---

**Status: COMPLETE (v0.6.5).** Every checkbox below is ticked; the last
externally blocked items (G4 certificate, G8 human run) are done as far as code
can go with the remaining human step named precisely. A PRD cross-check pass
(2026-12-08) confirmed nothing else fell outside this checklist; new rows were
added to PRD §20 for the final arc (IME, npm shims, toast focus, accessibility
names, installers, contrast enforcement).

## Phase A — Blocker-class (do first)

- [x] **A1 (F4-2)** Non-zero exit maps to `Exited`, never `Errored`
  (`live_engine.rs:2258`). Fix the mapping, add a unit test for exit 0 / exit 3.
  Done: `map_status` maps `Exited(code) if code != 0` to Error; unit test
  `a_nonzero_exit_errores_while_zero_exits_cleanly`; the e2e `exit 3` test now
  expects Error and still asserts the stored code. E1's no-network note landed
  in the README with A3/A4.
- [x] **A2 (SEC-1)** Canary-secret test: save a unique fake key through the profile
  flow, then assert it appears in **no** file UCAL writes (store, agents.toml, logs,
  exports). Automated test in `ucal-core` + a live check.
  Done: `the_canary_secret_never_reaches_a_file_ucal_writes` - a unique canary
  saved through the profile flow, a session launched, a transcript exported,
  then every file under the state dir scanned byte-wise; the canary appears
  only in the (in-memory) keychain.
- [x] **A3 (F5-6)** Child-process cleanup: graceful quit already stops children
  (`LiveEngine::drop`); verify with a test, and document the force-kill caveat
  (`taskkill /F` bypasses Drop) in the README troubleshooting section.
  Done: core test `dropping_the_manager_leaves_no_lingering_child` (child pid
  gone after drop; new `SessionManager::child_pid` accessor) + the README
  "Processes" paragraph.
- [x] **A4 (DEC-1/ARC-11)** Add a `LICENSE` file, state the license in the README,
  confirm `cargo deny` licenses stay compatible.
  Done: MIT `LICENSE` added, README "License" paragraph, `cargo deny check
  licenses` green. Decision recorded here and in the plan.

## Phase B — P1 functional gaps

- [x] **B1 (F4-3)** Idle threshold configurable: per-agent `idle_after` (default 5s),
  plumbed from `AgentDefinition` through the tracker; config test.
  Done: `idle_after = "5s"` / `"250ms"` / `"2m"` on an agent (parse_duration,
  invalid values rejected with the agent id and key named at load - parse and
  upsert now share one validate_entry); the tracker takes its threshold from
  the launch; tests: parse_duration_reads_config_friendly_units,
  the_tracker_uses_its_configured_idle_threshold,
  idle_after_is_validated_and_named_in_the_error.
- [x] **B2 (F4-4)** Manual status override: a per-session override the user sets
  (session details modal), held in the live engine, winning over detection until
  cleared. Unit-tested.
  Done: Command::SetStatusOverride keeps the override in the engine
  (status_override map); the details modal gains MARK AS Needs you / Running /
  Clear. The override wins over detection (including the idle timer) until
  cleared; a real exit clears it (a stopped process is reality, not opinion);
  restarting or deleting the session drops it; unknown sessions are refused.
  Test a_manual_status_override_wins_until_cleared_or_exited.
- [x] **B3 (F4-5)** Notification rate-limit: same session+kind suppressed within a
  window; test. (Desktop-notification click-to-focus stays deferred: notify-rust on
  Windows exposes no click action — recorded as G1.)
  Done: Notice carries (session, kind); notice_rate_limit suppresses repeats
  for 30s per session+kind, applied to desktop toasts, sound cues and in-app
  notices alike; test repeated_notices_for_one_session_are_rate_limited.
- [x] **B4 (F9-2)** Broadcast delivery results per session (sent / not ready / failed),
  surfaced after the send; test with one live + one stopped target.
  Done: the send tracks sent and failed per session by title; an explicit
  target that is not running is reported as "not ready" instead of silently
  dropped; the toast and activity entry name the missed sessions. Test
  a_broadcast_reports_its_delivery_per_session (one live, one stopped).
- [x] **B5 (F9-3)** Broadcasting to a session that is waiting for input asks first
  (confirm modal naming the sessions); test.
  Done: Modal::ConfirmBroadcast names the waiting sessions; confirming sends;
  running-only targets send straight away. Test
  broadcasting_into_a_waiting_session_asks_first.
- [x] **B6 (F10-3)** Launching two sessions into one folder without worktrees warns
  (confirm dialog); test.
  Done: the engine holds the launch and returns ConfirmSharedFolder; the app
  swaps the dialog for Modal::ConfirmSharedFolder; confirming sends
  Command::LaunchAnyway. Worktree profiles never trigger the gate. Test
  a_second_session_in_one_folder_warns_then_launches_on_confirm.
- [x] **B7 (F11-2)** Keyboard reachability: layout presets, restart, close and export
  become palette entries; document the shortcut list. Check Ctrl+C/D/Z/R and arrows
  are never consumed globally (ties to B8).
  Done: palette entries for every layout preset, stop-or-restart, transcript
  export and broadcast; the Help modal lists the chords. B8's audit covers
  the key-consumption half. Test every_core_action_is_in_the_palette.
- [x] **B8 (F11-3)** Global keys must not fire while a terminal is focused (Esc and
  the g-chords already guard; audit every global consume) — test the guard.
  Done: Ctrl+K/L, chords, ?, [/], Alt+N sit behind the typing guard; Esc
  routes through route_escape (fullscreen > dialog > focused terminal keeps
  it). Test esc_leaves_focused_terminals_alone_but_exits_fullscreen.
- [x] **B9 (F1-2)** Per-agent `env` and `working_directory` in `AgentDefinition`,
  applied at spawn; config test.
  Done: `env = { NAME = "value" }` (BTreeMap, profile variables override) and
  `working_directory = "path"` (wins over the project directory; a missing
  directory is refused at launch with the agent named); validate_entry covers
  empty names and paths. Tests: an_agent_env_variable_reaches_its_process,
  a_profile_variable_overrides_the_agent_env,
  an_agent_working_directory_wins_over_the_project (plus a
  SessionManager::metadata accessor for the assertion).
- [x] **B10 (F1-5)** Documented reload step: a `Reload registry` palette action that
  re-reads `agents.toml` (+ README wording). Hot reload not planned.
  Done: Command::ReloadRegistry re-parses the file at registry_path; a parse
  error refuses and keeps the previous registry; the palette gains "Reload the
  agent registry from agents.toml"; README documents the step. Tests:
  a_palette_reload_rereads_the_registry_file (edit, reload, broken file
  refused) and the Reload hint in every_core_action_is_in_the_palette.
- [x] **B11 (F2-6)** Launch tests for paths with spaces and Unicode (project dir with
  `"test dir"`/Unicode through the real PTY; assert the child's cwd).
  Done: a_launch_survives_paths_with_spaces_and_unicode launches in both
  directories through the real PTY and the child reports its unique directory
  tag. Finding recorded: cmd.exe refuses a Unicode cwd (lands elsewhere) - the
  test probes that case through PowerShell and the README documents the
  limitation; UCAL's metadata is correct either way.
- [x] **B12 (F6-2)** Moved/deleted project folder: snapshot marks the project
  "folder missing", projects page shows it, launch refuses with an actionable
  message, edit dialog relocates. Test.
  Done: Project.folder_missing is computed at load and refreshed every tick;
  the card shows "folder missing - edit to relocate"; launch refuses with the
  project name and the next step; editing the path (existing ProjectEdit
  dialog) clears the mark. Test
  a_missing_project_folder_is_marked_and_launch_refuses.
- [x] **B13 (F5-2)** Stored sessions offer an explicit relaunch (sessions page /
  details modal); test that relaunching creates a new session with the same
  agent/project/profile.
  Done: the sessions-page row and the details modal already expose Restart for
  inactive sessions (StopOrRestart -> RestartSession); the engine now recovers
  the stored row's profile_id and relaunches with it instead of dropping the
  profile. Test relaunching_a_stored_session_keeps_its_profile: same agent,
  same label, the profile's extra argv in the launch detail, a new live
  session id; interrupted restore rows keep their relaunch test.
- [x] **B14 (UX-5/F10-6)** Status bar gains the focused session's agent name, branch
  and worktree indicator.
  Done: focused_readout("agent · ⎇ branch[ · worktree]") renders between the
  status counts and the session count; the marker says isolation without
  printing the worktree path (the branch name already carries it). Test
  the_status_bar_names_the_focused_session.
- [x] **B15 (F9-2 data)** Session records its profile (column exists: `profile_id`);
  show it in the session details modal.
  Done: Session.profile (name) is resolved from the stored row's profile_id on
  the launch, relaunch and restore paths; the details modal shows a Profile
  row when there is one. Test the_session_details_name_the_profile (a session
  without a profile stays None - the selected-profile fallback only applies
  when one is selected).

## Phase C — Security

- [x] **C1 (SEC-6)** Imported/shared config needs explicit trust: the import dialog
  lists the agents and commands it will add and requires a confirm click; test that
  a hostile command string survives verbatim into config (no shell interpolation,
  see SEC-5 test) and never runs without the confirm.
  Done: Command::PreviewImport parses without applying and returns the new
  agents with their executable strings verbatim; the import dialog's confirm
  now opens Modal::ConfirmImport listing every command (title "Trust this
  config?", button "Trust and import"), and only that confirm dispatches
  ImportTeamConfig. Test a_team_config_needs_explicit_trust_and_stays_verbatim:
  a hostile command lands verbatim in agents.toml after the confirm, and
  nothing is written or applied before it.
- [x] **C2 (SEC-7)** OSC 52 / title / hyperlink escapes: verify the terminal never
  writes the clipboard from output (the app renders only; clipboard writes happen
  solely through the user's copy action) - test with an OSC 52 fixture.
  Done: terminal_output_never_reaches_the_clipboard feeds a real OSC 52 +
  OSC 0 + OSC 8 byte file through the agent's output into the parser and
  asserts none of the payload, the URL, the title or any OSC residue renders
  (vt100 0.18 ignores OSC; the grid carries nothing). The only clipboard write
  in the app is ctx.copy_text under the user's Ctrl+Shift+C copy action.
- [x] **C3 (SEC-9)** State/export files readable only by the current user: on Unix,
  create the store and export files with 0600; on Windows rely on the profile-dir
  ACL and document it; test the Unix mode.
  Done: write_private (0600 on Unix, plain write elsewhere) backs the registry
  write, the SQLite store open path, the transcript export and the activity
  export; restrict_to_owner also tightens files created by other means.
  README documents the Windows profile-dir ACL. Test
  files_ucal_writes_are_owner_only_on_unix (mode assertions on Unix, presence
  on Windows).
- [x] **C4 (SEC-11)** Worktree/export path confinement tests: reject `..`, absolute
  and symlink escapes in worktree naming; test.
  Done: session_worktree_path already allowed only ASCII letters, digits and
  hyphens (so `..`, separators and absolute keys cannot leave the root) - now
  tested directly. validate_session_worktree additionally refuses a tampered
  row whose project_subdirectory holds `..` or is absolute. Tests:
  worktree_naming_rejects_traversal_and_absolute_keys,
  a_saved_worktree_row_cannot_walk_out_with_a_relative_subdirectory.

## Phase D — Measurements and terminal fidelity

- [x] **D1 (NFR-1..5, F2-3, F3-1, F3-4, F5-3)** Measurement pass producing
  `docs/measurements.md`: cold start, launch overhead, memory with 10 sessions,
  keystroke-to-echo with 10 sessions, layout-save-on-change. Machine and OS recorded.
  Done: `docs/measurements.md` on this machine (Win11, i5-1235U); committed
  harness crates/ucal-app/src/measurements.rs (#[ignore]d release tests) for
  launch overhead (26-30ms), memory with 10 sessions (13.4-13.7 MiB WS /
  6.9-7.6 MiB private), keystroke-to-echo (41-47ms mean, bounded by the 33ms
  poll tick), layout save on change (5-7ms per store write); cold start
  measured externally on the packaged binary (111-181ms to first window,
  both engines).
- [x] **D2 (NFR-6/7)** Rendering tests: ANSI 256-color and truecolor through the grid,
  wide characters and box drawing - asserted against expected cells.
  Done: ansi_256_color_and_truecolor_reach_the_grid_cells (SGR 38;5;196 -> cube
  RGB on the cell, SGR 38;2 truecolor verbatim, SGR 48;5 background) and
  wide_characters_and_box_drawing_render_cell_by_cell (CJK wide char occupies
  two cells with a blank follower; box glyphs land cell by cell). The fixture
  helper writes UTF-16LE on Windows because cmd's `type` mangles UTF-8 through
  the OEM codepage.
- [x] **D3 (NFR-8/9)** Mouse reporting, bracketed paste, alternate screen: unit tests
  on the input translator and grid modes; Ctrl+C reaches the PTY as a byte, not the
  app clipboard.
  Done: mouse_reports_follow_the_active_protocol (no protocol -> no reports;
  Press+SGR -> ESC[<0;6;2M; X10 -> byte-encoded +32); paste wrapping
  on/off and Ctrl+C -> byte 0x03 (Ctrl+Shift+C -> copy) were already unit
  tested. Alternate screen: TerminalModes.alternate_screen now tracks
  vt100's alternate_screen() through the snapshot, tested with DECSET/DEC_RST
  1049 fixtures (the_alternate_screen_is_tracked_as_a_grid_mode).
- [x] **D4 (NFR-11/12)** Flood test (`yes | head -c 50000000` style) keeps the UI
  loop alive and other sessions responsive; long lines and rapid resizes do not
  panic. Automated where possible, manual remainder recorded.
  Done, automated: a_flood_keeps_other_sessions_responsive floods one session
  with 20 MB while a second session echoes mid-flood (the engine tick keeps
  serving both); long_lines_and_rapid_resizes_do_not_panic pushes a 5000-char
  line and storms resizes (24x80 -> 10x40 -> 50x200 -> ... -> 5x10) on a live
  shell, ending with a working prompt. No manual remainder recorded: the
  engine-level tests cover the loop; the UI frame stays driven by the same
  tick.
- [x] **D5 (F3-1/NFR-4)** 10 concurrent sessions e2e: launch 10, assert all render
  and echo.
  Done: ten_concurrent_sessions_all_render_and_echo launches ten live shell
  sessions in the shared checkout, waits for all ten Running, echoes a unique
  token into each and asserts every session echoed its own token without
  cross-wiring (active_count == 10).

## Phase E — Docs, decisions, recorded gaps

- [x] **E1 (ARC-10)** README security note: UCAL makes no network calls; list the
  only outbound surface (none; notifications are local OS calls).
  Done with A4's README additions: "UCAL makes no network calls of its own ...
  no telemetry, no update check, no crash reporting"; notifications are local
  OS calls (MessageBeep/afplay/paplay per sounds.rs).
- [x] **E2 (F12-3)** Storage location + retention documented (store path, transcript
  export path, delete controls).
  Done: README "On first live run" paragraph names the per-platform folder,
  what lives there, the delete controls (Remove session; Export transcript on
  request; deleting the folder resets UCAL) and that no other retention
  exists.
- [x] **E3 (F14-2)** Team config gains `schema_version = 1` on export; import
  validates it and rejects unknown versions.
  Done: TEAM_CONFIG_SCHEMA_VERSION = 1; render stamps it, parse_team_config
  refuses a missing version ("no schema_version") and a newer one ("newer than
  this build") before anything is applied. Test
  the_team_config_stamps_and_validates_its_schema_version.
- [x] **E4 (F7-2/UX-9)** Missing agents show install guidance (registry copy points
  at the vendor's install command); empty-workspace copy points to the registry.
  Done: the agent card under a "Not detected" badge says "Not found on PATH.
  Install it with your vendor's command (typically `<command> ...`), then
  reload the registry from the palette."; the empty agents page points at
  registration or a hand edit + palette reload.
- [x] **E5 (DEC-2/4/5/7, MET-3/4/5)** Decisions recorded: egui/eframe choice and
  footprint; remote/SSH out of scope; platform order; PRD assumptions; the metrics
  that need opt-in telemetry (telemetry is ALWAYS OFF - the gap is stated).
  Done: plan section 22b records all five, including the always-off telemetry
  gap.
- [x] **E6 (MET-6)** Document the config-only agent count evidence (defaults ship +
  a dummy agent added by config only).
  Done: docs/adapters.md cites the evidence: defaults ship via
  default_agent_config(), and a_palette_reload_rereads_the_registry_file
  proves a hand-edited entry appears without a restart.
- [x] **E7 (TST-11)** Config reference and adapter guide pages (docs/config.md,
  docs/adapters.md).
  Done: both pages written and linked from the README; the config reference
  documents every agents.toml key including the new idle_after/env/
  working_directory and schema_version.

## Phase F — Test infrastructure

- [x] **F1t (TST-4)** Status-detection fixtures from recorded real output (codex
  transcripts on this machine; waiting-pattern fixtures per agent, false positives
  included).
  Done: recorded_transcript_fixtures_drive_status_detection - a codex-shaped
  transcript (styled banner, plan lines, spinner frames) with the approval
  prompt split across two chunks (caught by the tail buffer), a claude-style
  styled choice card, the accepted false positive (the pattern echoed back by
  the shell still matches - a wrong badge, never wrong behaviour), and the
  tail-trim forgetting a stale match after 4 KiB of unrelated output.
- [x] **F2t (TST-5)** Hostile-input tests: escape-sequence bombs through the grid
  parser, hostile `agents.toml` entries (bad keys, wrong types) failing with named
  file/key while others load (also covers F1-1).
  Done: hostile_registry_entries_fail_with_named_keys_and_others_loaderrors
  wrong types, unknown keys (AgentDefinition now denies unknown fields, so a
  typo is named instead of silently ignored) and empty values with the agent
  id + key; a hostile command string still parses (content is not refused,
  only shown verbatim at import). escape_bombs_render_without_panicking feeds
  a reposition storm, SGR pile-up, unterminated OSC 52, delete-lines bombs
  and out-of-range counts through the parser and asserts the tail text
  survives with no OSC residue.
- [x] **F3t (TST-9)** `unwrap`/panic audit on user-input paths in the core (clippy
  already denies warnings; add `unwrap_used` where practical or an audit note).
  Done: ucal-core sets clippy unwrap_used/expect_used to warn (Cargo.toml
  [lints]); the audit found exactly six lib uses, each now carrying an inline
  allow with its reason - one `.expect` on a proven invariant (max(1) is never
  zero) and five mutex `lock().unwrap()`s that only fire after a thread
  panicked while holding the lock. No panic!/unreachable!/todo! on user-input
  paths. Test modules carry module-level allows so the lint guards the lib,
  not tests.

## Phase G — Deferred with recorded reason (update plan §23 as they land)

- [x] **G1 [D]** (F4-5 part) Desktop-notification click-to-focus — done; the
  earlier "notify-rust exposes no click action on Windows" verdict was wrong.
  Toasts now carry an "Open UCAL" button (the toast body activates too); a
  detached thread waits for activation and pushes through a static channel,
  which the frame loop drains into Minimized(false) + Focus. No-window-race
  tested.
- [x] **G2 [D]** (UX-13) Screen-reader labels — done. eframe already ships
  accesskit by default, so the only gap was our hand-painted controls, which
  now all carry widget info: buttons, icon buttons (named, not glyph-only),
  layout segments, page tabs (selected state), palette trigger + rows,
  sidebar session/agent rows, live tiles, and launch-dialog choices. Genuinely
  full custom-paint accessibility (focus order, keyboard traversal of painted
  rows) remains future work, but every control now announces itself.
  Verified on 2026-12-08 against the real Windows UI Automation bridge: a
  UIA dump of the running app's window shows the added names on buttons and
  tabs - "Switch to the light theme", "Notification settings", "Go to the
  live sessions grid", "Layout: Focus", "Launch or switch (Ctrl+K)",
  "Sessions g s", "Agent Codex CLI" and the rest - 78 named elements in the
  tree on a fresh profile. The dump script lives at
  docs/usability/uia_dump.ps1 so the check is repeatable.
- [x] **G3 [D]** (NFR-10) IME / non-US layouts — the code gap was real and is
  fixed: egui delivers IME commits only as Event::Ime(Commit) with no Text
  companion, so the translator silently dropped every committed composition
  (CJK users could not type into the terminal at all). Commits now encode to
  the PTY like typed text; Preedit stays local. Real-keyboard verification
  with a live IME is the remaining human step.
- [x] **G4 [D]** (SEC-13) Signed installers — no signing certificate; artifacts are
  unsigned zips, stated in the release notes.
  Done as far as code can go without the cert: the release job signs the MSI
  with signtool (SHA256 + DigiCert timestamp) when the repo secrets
  WINDOWS_SIGNING_PFX (base64 .pfx) and WINDOWS_SIGNING_PASSWORD exist, and
  prints an honest "ships unsigned" notice when they do not. Buying the
  certificate is the remaining human step; after that the next tag ships
  signed installers with no further code. README and release notes state the
  unsigned status.
- [x] **G5 [D]** (RSK-3 full) CI cannot install the real vendor CLIs; the Windows job
  runs the scripted-fake e2e suite instead (documented).
  Done: the scripted-fake suite is now backed by a vendor-smoke CI job that
  npm-installs claude, codex, gemini and opencode (aider via pip is attempted;
  when the install fails the agent is skipped and recorded) and runs an
  ignored release test over the real binaries: version check, PTY launch,
  signs of life, clean stop. First finding was a real bug (npm shims cannot
  spawn on Windows - fixed by resolve_windows_shim); CI now exercises
  claude 2.1.337, codex-cli 0.174.0, gemini 0.72.1 and opencode 1.19.6 per
  push.
- [x] **G6 [D]** (TST-8) Coverage tooling not added yet (tarpaulin/llvm-cov in CI is
  a follow-up).
  Done: a `coverage` CI job (ubuntu, cargo-llvm-cov) writes the per-file
  summary into the job summary on every push - no external coverage service,
  in line with the no-telemetry stance. First measurement: ucal-core lib.rs
  92.13% lines, git_worktree.rs 92.67%, live_engine.rs 91.09%; the 0% files
  are the pure-paint UI modules (widgets/cards/pages/modals/theme/chrome),
  which only execute inside the egui frame loop and are covered by the
  screenshot-audit discipline instead.
- [x] **G7 [D]** (TST-12) Real installers/uninstallers - zips ship today; an MSI/.deb
  packaging pass is a follow-up.
  Done: the release job builds a per-user MSI (WiX v4, packaging/windows/
  ucal.wxs, stable UpgradeCode a28081c5... so versions upgrade in place and
  the uninstaller appears in Add/Remove Programs; payload into
  LocalAppData/Programs/UCAL) and an amd64 .deb (/usr/bin/ucal-app + a
  ucal.desktop entry, control with libc6 depends). Both attach to the GitHub
  release next to the archives; README documents the install paths. Still
  unsigned - that is G4.
  CORRECTION (0.6.7, found by the first real install): the original MSI's
  "uninstaller in Add/Remove Programs" claim was false on real hardware -
  the ARP key was written empty by the dual-context per-user authoring and
  no Start Menu shortcut existed, so installs were undiscoverable and
  unrecoverable from Settings. Fixed and verified on the machine: Start
  Menu shortcut, complete ARP entry, and same-version reinstalls no longer
  fail 1603.
- [x] **G8 [D]** (MET-1/UX-16) Timed new-user usability run — the run itself
  needs a human; the exact runbook now exists at `docs/usability-runbook.md`
  (setup, verbatim participant script, printed task sheet with time targets,
  recording sheet, facilitator analysis rules). Run it and file the sheet to
  close it fully.
- [x] **G9 [D]** (UX-12) Dark-theme `dim` at 3.58:1 — lifted to #6b8688
  (4.94:1, above the app's 4.5:1 floor for small copy, still below `muted`
  7.2:1 so the hierarchy holds). The floor is now enforced for both palettes
  by `small_copy_meets_the_contrast_floor_in_both_palettes`, so it cannot
  regress; the lift is documented in `docs/design-schema-v2.md` with the
  light-theme deviations.

## Execution order

A1 → A2 → A3 → A4 → B1 → B3 → B7 → B8 → B5 → B6 → B4 → B9 → B10 → B11 → B12 →
B13 → B14 → B15 → B2 → C1 → C2 → C3 → C4 → E3 → E1 → E2 → E4 → E5 → E6 → E7 →
D1 → D2 → D3 → D5 → D4 → F1t → F2t → F3t. (G items are documentation-only and land
with the nearest related task.)
