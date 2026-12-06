# UCAL implementation review checklist

Dec 6, 2026 · @Demkhogin Haokip

## How to use this checklist

The agent reviews the implemented UCAL code against the PRD and ticks an item only when it has evidence; every unticked item becomes a finding. The checklist has about 165 checks in 11 sections, each with an ID (for example F2-3) so findings can point back to it.

**Rules for the agent**

1. Verify by running, not by reading alone: build from a clean checkout, run the tests, and launch real agents wherever the item says so.
2. Evidence is a file and line, a test name, a command with its output, or a measured number. No evidence means the item stays unticked and is marked unverified.
3. Report only. Do not change code during the review unless asked.
4. Where the PRD and the code disagree, report the gap; do not decide which one is right.
5. Mark items that do not apply (for example, F13 if usage view was deliberately skipped) as "deferred" and check that the decision is documented.

**Severity**

| Level | Meaning | Example |
| --- | --- | --- |
| Blocker | Breaks a P0 requirement, loses data, or leaks a secret | Secret written to a log; session restore corrupts layout |
| Major | Misses a P1 requirement or a non-functional target | 10 sessions lag; Windows launch fails |
| Minor | Works but deviates from the PRD or is awkward | Status badge uses color only |
| Nit | Style, naming or docs polish | Inconsistent button wording |

**Report format.** One entry per finding with: finding ID, checklist item ID, severity, evidence, expected versus actual, and a suggested fix. End with a summary table of passed, failed and unverified counts per section, and a go or no-go call for the MVP.

## 1. Architecture and repository

The code should match the PRD design: a UI over a local core that owns one PTY per agent process.

- [ ] **ARC-1** The core owns every PTY and child process; the UI never talks to an agent directly.
- [ ] **ARC-2** One PTY per session (ConPTY on Windows, openpty or forkpty on macOS and Linux).
- [ ] **ARC-3** Agents run as unmodified child processes. No patching, no forked CLIs, no proxying of model traffic.
- [ ] **ARC-4** Agents are declarative config entries (name, command, args, env, working dir, version check, profile, worktree). Prove it: add a dummy agent by editing config only, with no code change and no rebuild.
- [ ] **ARC-5** The optional status-parser script hook is optional, isolated, and cannot crash the core.
- [ ] **ARC-6** Layouts and history live in local storage (SQLite or files) with a schema version and a migration path.
- [ ] **ARC-7** Secrets go only through an OS keychain abstraction; no other code path touches them.
- [ ] **ARC-8** Session manager, status detector, agent registry, workspaces and git, secrets, and history are separate modules with clear interfaces and can be unit tested alone.
- [ ] **ARC-9** Isolation holds: killing one agent with `kill -9`, a child that hangs, and a child that floods output do not affect other sessions or the app.
- [ ] **ARC-10** UCAL makes no network calls of its own. List every outbound call found (update check, telemetry, crash reports); each must be opt-in or documented.
- [ ] **ARC-11** The repo has a README with build and run steps for each OS, a documented config schema with an example, and a recorded license.

## 2. P0 requirements (MVP): F1 to F5

Any failure here is a Blocker, because the MVP ships on F1 to F5.

**F1 Agent registry**

- [ ] **F1-1** Agents load from config at startup. An invalid entry gives an error naming the file and key, and the other agents still load.
- [ ] **F1-2** Each entry supports name, command, args, env, working directory and install check.
- [ ] **F1-3** A missing binary shows "not found" in the UI and never crashes the app.
- [ ] **F1-4** Defaults ship for Claude Code, Codex CLI, Gemini CLI, Aider and OpenCode, and each launches on the reviewer's machine.
- [ ] **F1-5** Config changes take effect by hot reload or a documented reload step.

**F2 One-click launch**

- [ ] **F2-1** From app open to a running agent takes 3 clicks or fewer. Count and record them.
- [ ] **F2-2** The session starts in the chosen folder (verify with the shell's working directory).
- [ ] **F2-3** Launch overhead is under 1 second excluding the agent's own startup. Record the measured time.
- [ ] **F2-4** Args and env from config reach the child process (verify with a test agent that prints its environment).
- [ ] **F2-5** A bad command, missing folder or permission error shows an actionable message, never a blank pane.
- [ ] **F2-6** Paths with spaces, Unicode characters and Windows drive letters launch correctly.

**F3 Multiple concurrent sessions**

- [ ] **F3-1** 10 or more concurrent sessions run with no input lag. Measure keystroke-to-echo time.
- [ ] **F3-2** Tabs and split panes work: split, resize, close, and drag a session into a split.
- [ ] **F3-3** Closing a pane has defined behavior (kills the session, or keeps it running), and the UI says which.
- [ ] **F3-4** Keystrokes go only to the focused pane's PTY, and focus is always visible.
- [ ] **F3-5** Pane and window resize reach the PTY (SIGWINCH or ConPTY resize) and the agent's TUI redraws correctly.
- [ ] **F3-6** Output from sessions that are not visible is still consumed, so a child never blocks on a full buffer, and nothing is lost.

**F4 Session status and notifications**

- [ ] **F4-1** The five states (running, idle, waiting for input, exited, errored) are shown with text or shape as well as color.
- [ ] **F4-2** Exit code 0 maps to exited and a non-zero code maps to errored.
- [ ] **F4-3** Idle detection uses a configurable idle time.
- [ ] **F4-4** "Waiting for input" uses per-agent patterns and has a manual override.
- [ ] **F4-5** A desktop notification fires when a session needs input or finishes. Clicking it focuses that session, repeats are rate-limited, and notifications can be turned off.
- [ ] **F4-6** Status detection is tested against recorded real output from each supported agent, including false-positive cases.

**F5 Session persistence**

- [ ] **F5-1** Layout, folders and agents are saved on every change.
- [ ] **F5-2** After a restart the layout is restored, and each session offers relaunch or reattach with defined behavior.
- [ ] **F5-3** After `kill -9` of the app, state recovers to the last change. Writes are atomic and nothing is corrupted.
- [ ] **F5-4** A corrupt or missing state file does not block startup: the app falls back to defaults and keeps a backup.
- [ ] **F5-5** Restore never silently re-runs commands; relaunching an agent is an explicit user action.
- [ ] **F5-6** Child processes do not linger after the app quits or crashes. Check the process list.

## 3. P1 requirements: F6 to F11

A missing P1 item is a Major finding, not a Blocker, unless it breaks a P0 item.

**F6 Project workspaces**

- [ ] **F6-1** Pinned and recent folders are listed, and each project can have default agents.
- [ ] **F6-2** A folder that was moved or deleted shows a clear state and can be removed or relocated; it does not crash.

**F7 Install and health check**

- [ ] **F7-1** Installed agents and their versions are detected through each agent's version check.
- [ ] **F7-2** Missing and outdated agents show install or update steps.
- [ ] **F7-3** A slow or hanging version check times out and never blocks startup.

**F8 Profiles and secrets**

- [ ] **F8-1** Per-agent profiles and environment variables are supported, and a session records which profile it used.
- [ ] **F8-2** Secret values are stored in the OS keychain (Windows Credential Manager, macOS Keychain, libsecret on Linux), and the fallback when no keychain exists is defined and safe.
- [ ] **F8-3** Secret values are masked in the UI and never shown in plain text after being saved.
- [ ] **F8-4** A profile's keys reach only the agent that uses that profile.

**F9 Broadcast and compare**

- [ ] **F9-1** One prompt can be sent to any chosen set of sessions, and each session receives it exactly once.
- [ ] **F9-2** Per-session delivery result is shown (sent, failed, session not ready).
- [ ] **F9-3** Sessions that are waiting on an approval are not silently approved or answered by a broadcast; the user is warned.
- [ ] **F9-4** Multi-line prompts and special characters arrive intact in each agent (bracketed paste handled per agent).
- [ ] **F9-5** Outputs can be viewed side by side for comparison.

**F10 Git worktree per session**

- [ ] **F10-1** A session can optionally get its own worktree and branch, with names that cannot collide.
- [ ] **F10-2** Folders that are not git repositories disable the option gracefully.
- [ ] **F10-3** A warning appears when two sessions share one folder without worktrees.
- [ ] **F10-4** Closing a session with unmerged or uncommitted changes asks before removing its worktree.
- [ ] **F10-5** A dirty working tree, detached HEAD and long Windows paths are handled.
- [ ] **F10-6** The worktree indicator shows in the status bar.

**F11 Command palette and keyboard**

- [ ] **F11-1** The palette opens with a shortcut, supports fuzzy search, and launches agents and switches sessions.
- [ ] **F11-2** Every core action (launch, split, switch, close, broadcast, restart) is reachable without the mouse.
- [ ] **F11-3** App shortcuts never steal terminal keys such as Ctrl+C, Ctrl+D, Ctrl+Z, Ctrl+R and arrow keys inside a focused terminal.

## 4. P2 requirements: F12 to F15

P2 items may be deferred. For every one that is not built, confirm the decision is documented and that no half-finished menu item, button or setting is left behind.

**F12 Session history and export**

- [ ] **F12-1** Transcripts are searchable across sessions, and search stays fast on a large history.
- [ ] **F12-2** A transcript exports to a file, and the export contains no secret values.
- [ ] **F12-3** Retention and deletion are controllable, and the storage location is documented.

**F13 Usage and cost view**

- [ ] **F13-1** Usage appears only where an agent actually exposes it; an unavailable value is shown as unavailable, never as zero.
- [ ] **F13-2** Anything estimated is labeled as an estimate.

**F14 Shareable team config**

- [ ] **F14-1** Agents and profiles can be shared as a file in a repo or dotfiles, and the file contains no secret values.
- [ ] **F14-2** The file has a schema version, and precedence between shared and local config is documented.
- [ ] **F14-3** An invalid or hostile shared file is rejected safely and does not break startup.

**F15 Plugin API for adapters and status parsers**

- [ ] **F15-1** The plugin API is versioned and documented, with at least one working example.
- [ ] **F15-2** A plugin error or crash is isolated and never takes down the core.
- [ ] **F15-3** Plugins cannot read secrets by default, and the permission model is documented.

**Deferred items**

- [ ] **DEF-1** A list of deliberately skipped requirements exists, with the reason for each.
- [ ] **DEF-2** No dead UI, stub command or unreachable setting exists for a skipped requirement.

## 5. Non-functional requirements

The targets below come from the PRD and were marked as proposals to validate. The agent fills in the measured value and the machine used, and a miss is a Major finding.

| ID | Metric | PRD target | Measured | Machine and OS |
| --- | --- | --- | --- | --- |
| NFR-1 | Cold start to usable window | Under 2 seconds |  |  |
| NFR-2 | Session launch, excluding agent startup | Under 1 second |  |  |
| NFR-3 | Memory with 10 sessions open | Under 500 MB |  |  |
| NFR-4 | Keystroke to echo with 10 sessions running | No perceptible lag |  |  |
| NFR-5 | Layout save after a change | Every change, no loss on crash |  |  |

**Terminal fidelity.** Test with each supported agent's own TUI and with `vim`, `less` and `htop`.

- [ ] **NFR-6** ANSI, 256-color and truecolor render exactly as in a native terminal (compare side by side).
- [ ] **NFR-7** Unicode renders correctly: wide characters, emoji, combining marks and box-drawing.
- [ ] **NFR-8** Mouse reporting, bracketed paste, alternate screen and live resize work.
- [ ] **NFR-9** Scrollback, text selection, copy and paste work, and Ctrl+C in a terminal interrupts the agent rather than copying.
- [ ] **NFR-10** Input methods (IME) and non-US keyboard layouts work.

**Reliability**

- [ ] **NFR-11** A flood of output (for example `yes | head -n 100000000`) does not freeze the UI or other sessions.
- [ ] **NFR-12** Very long lines, binary output and rapid resizing do not crash the app.
- [ ] **NFR-13** A crash in one agent leaves the others running and the app responsive.
- [ ] **NFR-14** Long runs (several hours with 10 sessions) show no memory growth that points to a leak.

**Platforms and offline**

- [ ] **NFR-15** Windows 11 (ConPTY) works first class, checked on a real machine and in CI.
- [ ] **NFR-16** macOS works on both Apple silicon and Intel, or the supported set is documented.
- [ ] **NFR-17** Linux works on X11 and Wayland, or the supported set is documented.
- [ ] **NFR-18** With the network disconnected, UCAL itself starts, launches sessions and restores layout; only the agents need a network.

## 6. Security and privacy

Any secret leak or privilege escalation is a Blocker. Test with a canary secret (a unique fake key) and search everything UCAL writes for it.

- [ ] **SEC-1** The canary secret never appears in config files, logs, transcripts, exports, crash reports, error messages or the UI after it is saved.
- [ ] **SEC-2** Secrets live only in the OS keychain, and the code path that reads them is small and reviewed.
- [ ] **SEC-3** Terminal content is never sent anywhere. Any usage or crash reporting is opt-in, off by default, and lists exactly what it collects.
- [ ] **SEC-4** Agents run with the user's own permissions. UCAL never asks for admin or root and never uses setuid or UAC elevation.
- [ ] **SEC-5** Commands from config run without shell interpolation, so a crafted agent entry cannot inject extra commands.
- [ ] **SEC-6** A new command from a shared or imported config needs explicit user trust before its first launch.
- [ ] **SEC-7** Terminal escape sequences cannot act silently: OSC 52 clipboard writes, title changes and hyperlinks are disabled or require a prompt.
- [ ] **SEC-8** Pasting multi-line text is safe (bracketed paste) and does not execute on paste.
- [ ] **SEC-9** Transcripts and state files are readable only by the current user (mode 0600 or an equivalent ACL).
- [ ] **SEC-10** If the UI is a webview (Tauri or Electron): context isolation on, strict content security policy, no remote content, IPC limited to an allowlist, navigation blocked.
- [ ] **SEC-11** Worktree and export paths are confined to expected folders, and symlink and path traversal tricks are rejected.
- [ ] **SEC-12** Dependencies are pinned with a lockfile and audited (`cargo audit`, `npm audit` or equivalent), and licenses are compatible with the chosen license.
- [ ] **SEC-13** Installers and any updater are signed (Authenticode on Windows, notarization on macOS), and updates are verified before applying.
- [ ] **SEC-14** Only official, unmodified agent CLIs are launched, and agent credentials are never reused or proxied outside the CLI itself.

## 7. UX, keyboard and accessibility

The interface is terminal-first: the terminal is the product, and everything else stays out of its way.

**Layout and flow**

- [ ] **UX-1** A sidebar lists projects with their sessions and a status badge per session.
- [ ] **UX-2** The main area has tabbed terminals with split panes, plus grid presets for 2, 4 and 6 agents.
- [ ] **UX-3** A command palette launches projects, agents, profiles and saved agent groups.
- [ ] **UX-4** A broadcast bar sends one prompt to the selected panes.
- [ ] **UX-5** The status bar shows agent name and version, working directory, git branch and worktree indicator.
- [ ] **UX-6** No modal dialog interrupts a running session.
- [ ] **UX-7** Dark and light themes exist, and the agent's own ANSI colors are never overridden.

**Wording and states**

- [ ] **UX-8** Errors say what happened and how to fix it, empty screens point to the next action, and an action keeps the same name everywhere (for example "Launch" in the button and the confirmation).
- [ ] **UX-9** A new user with no agents sees install guidance and detected agents, not a blank window.

**Keyboard and accessibility**

- [ ] **UX-10** The whole app is usable with the keyboard alone, and keyboard focus is always visible.
- [ ] **UX-11** Status never relies on color alone (text, icon or shape accompanies it).
- [ ] **UX-12** Text and controls meet WCAG AA contrast in both themes.
- [ ] **UX-13** Non-terminal controls have accessible names and roles that a screen reader announces.
- [ ] **UX-14** Animation respects the system reduced-motion setting.
- [ ] **UX-15** Font size and OS display scaling work, including high-DPI and multi-monitor setups.
- [ ] **UX-16** A usability check with a new user reaches a first running agent in under 5 minutes (PRD success metric).

## 8. Testing, CI and code quality

The agent should run the whole suite itself and report the results, not just confirm that tests exist.

- [ ] **TST-1** The project builds from a clean checkout on each OS by following only the README.
- [ ] **TST-2** Unit tests cover registry parsing, the status detector, the session manager and persistence, and they pass.
- [ ] **TST-3** Integration tests use a scripted fake agent that prints, waits for input, exits with chosen codes, hangs and floods output.
- [ ] **TST-4** Status detection has fixtures of real recorded output for each supported agent.
- [ ] **TST-5** Config parsing and escape-sequence handling are fuzzed or tested with hostile input.
- [ ] **TST-6** An end-to-end smoke test launches the app, starts a session and restores the layout on Windows, macOS and Linux in CI.
- [ ] **TST-7** CI runs build, lint, format check, type check, tests and a dependency audit on every change, and the main branch is green.
- [ ] **TST-8** Coverage is reported for the core modules, and gaps in P0 code are listed.
- [ ] **TST-9** P0 code paths contain no TODO or FIXME, no unfinished stubs, no leftover debug output, and no swallowed errors (and no `unwrap` or panics on user input, if the core is Rust).
- [ ] **TST-10** Logs have levels and carry enough context to diagnose a failed launch, without secrets.
- [ ] **TST-11** Docs exist: README, config reference, an adapter guide for adding an agent, an architecture note and a changelog.
- [ ] **TST-12** Installers or packages build for each OS, and an uninstall leaves no running processes behind.

## 9. PRD risks: are the mitigations real?

For each risk, the agent confirms that the mitigation promised in the PRD exists in code and works, and ticks the last column only with evidence.

| ID | Risk | PRD mitigation | What to verify in the implementation | Result |
| --- | --- | --- | --- | --- |
| RSK-1 | Agent CLIs change flags, output or login flow | Config-driven adapters, per-agent version checks, community-updatable registry | A changed or unknown version shows a warning, not a crash; the registry can be updated without a new app release | Not checked |
| RSK-2 | Status detection from output is unreliable | Simple signals first, per-agent parsers later, manual override | Process state and idle time work alone; a manual override exists; fixture tests cover false positives | Not checked |
| RSK-3 | Windows ConPTY quirks break some TUIs | Test every supported agent on Windows in CI from the first milestone | A Windows CI job launches each supported agent and checks rendering | Not checked |
| RSK-4 | Agent vendors ship their own multi-session apps | Stay vendor-neutral and local-first | No vendor-specific code in the core; no account or cloud service is needed | Not checked |
| RSK-5 | Credential handling mistakes | Keychain only, no secrets in config or logs, security review before release | All SEC items pass, and a written security review exists | Not checked |
| RSK-6 | Parallel agents corrupt the same repo | Optional worktree per session; warn when two agents share a folder | F10-1 to F10-4 pass | Not checked |
| RSK-7 | Vendor terms of service | Launch unmodified official CLIs only; never proxy or reuse credentials | SEC-14 passes | Not checked |

## 10. Success metrics and release readiness

Some PRD metrics can only be measured with real users. For those, the agent checks that a way to measure them exists and is opt-in, and records anything missing as a gap.

| ID | Metric | PRD target | What the agent checks |
| --- | --- | --- | --- |
| MET-1 | Time to first launch for a new user | Under 5 minutes from install | A timed run on a clean machine, or a recorded usability test |
| MET-2 | Clicks from app open to a running agent | 3 or fewer | Counted (see F2-1) |
| MET-3 | Median concurrent sessions per active user | 3 or more | Opt-in usage counting exists and collects no terminal content |
| MET-4 | Seven-day retention of installed users | 40% or higher | Opt-in usage counting exists, or the gap is recorded |
| MET-5 | Crash-free sessions | 99.5% or higher | Opt-in crash reporting exists, or the gap is recorded |
| MET-6 | Agents supported by config only | 8 or more at launch | Count of working registry entries that needed no code |

**Release gates from the PRD roadmap**

- [ ] **REL-1** Gate 0: agent TUIs render like a native terminal (NFR-6 to NFR-9 pass).
- [ ] **REL-2** Gate 1: 10 sessions run with no input lag (F3-1 and NFR-4 pass).
- [ ] **REL-3** Gate 2: 99.5% crash-free sessions, with the measurement method stated.

**Before shipping**

- [ ] **REL-4** Every Blocker is closed, and every Major is closed or accepted in writing.
- [ ] **REL-5** F1 to F5 are verified on Windows, macOS and Linux, with OS versions recorded.
- [ ] **REL-6** SEC-1 is retested on the release build, not only a development build.
- [ ] **REL-7** The release build installs on a clean machine, launches, restores a layout and uninstalls cleanly.
- [ ] **REL-8** Upgrading from the previous build keeps saved layouts and history (migration tested).
- [ ] **REL-9** Telemetry and crash reporting are off by default in the release build.
- [ ] **REL-10** Release notes list known issues, and an earlier version can be reinstalled.

## 11. Decisions the PRD left open

The PRD ended with open questions. The code has necessarily answered each one, so the agent confirms the answer is recorded (in the README or a decisions folder) and consistent with the code.

- [ ] **DEC-1** License (open source, commercial or open core): a LICENSE file exists, dependency licenses are compatible, and the README states it.
- [ ] **DEC-2** Desktop framework (Tauri or Electron): the choice and the reasons are recorded, and its footprint is measured against NFR-1 and NFR-3.
- [ ] **DEC-3** Pure launcher or own agent: confirm no built-in agent ships, or that it is clearly labeled and optional.
- [ ] **DEC-4** Remote or SSH sessions: confirm they are in or explicitly out of this release. If in, the security review covers key handling.
- [ ] **DEC-5** Platform order: the platforms that ship in the MVP and those that come later are stated, and match NFR-15 to NFR-17.
- [ ] **DEC-6** Broadcast and compare (F9): the phase it landed in is recorded, and the docs match.
- [ ] **DEC-7** PRD assumptions still hold (desktop app, unmodified CLIs, local-first with no account, first supported agents). Any assumption that changed is listed.

## 12. Prompt for the review agent

Export this doc as Markdown and paste or attach it after the prompt below, along with the repository path.

```text
You are an independent reviewer of the UCAL (Universal CLI Agent Launcher) implementation. UCAL is a desktop app that launches and manages many CLI coding agents (Claude Code, Codex CLI, Gemini CLI, Aider, OpenCode) from one window, each agent in its own PTY.

Inputs: the repository (path below), the UCAL PRD (requirements F1 to F15, non-functional targets, risks), and the review checklist that follows this prompt.

What to do:
1. Read the PRD and the whole checklist before touching the code.
2. Build from a clean checkout using only the README. Record the OS, toolchain versions and any step the README got wrong.
3. Work through every checklist item in order. Run the app and the tests; do not rely on reading code alone. Treat claims in the README, comments and commit messages as unverified until you reproduce them.
4. Tick an item only with evidence: a file and line, a test name, a command with its output, or a measured number. If you cannot verify an item (for example, no macOS machine is available), leave it unticked and mark it unverified with the reason.
5. Fill in the Measured and Machine columns for the performance table, and use a canary secret to test SEC-1.
6. Do not modify the code and do not fix findings. Report only.

Output:
- One entry per finding: finding ID, checklist item ID, severity (Blocker, Major, Minor, Nit), evidence, expected versus actual, suggested fix.
- A summary table per checklist section with counts of passed, failed and unverified items.
- A list of everything you could not verify and why.
- A clear go or no-go recommendation for the MVP (F1 to F5), with the Blockers that decide it.

Repository: <path or URL>
```
