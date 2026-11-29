# UCAL PRD: Universal CLI Agent Launcher

Nov 29, 2026 · @Demkhogin Haokip

## 1. Overview

UCAL is a desktop app that launches and manages any number of CLI coding agents (Claude Code, Codex CLI, Gemini CLI, Aider, OpenCode and others) from one window, with one configuration, one session list and one place to see what every agent is doing.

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

**Proposed stack (to confirm in the prototype)**

- Core in Rust, for PTY handling, a small memory footprint and safe concurrency.
- Desktop shell in Tauri (smaller footprint) or Electron (more mature), with xterm.js for terminal rendering.
- Local storage in SQLite or plain files for layouts and history; secrets only in the OS keychain.
- Agent adapters as declarative config files, with an optional script for status parsing.

**Illustrative agent adapter**

```toml
[agent.claude-code]
name = "Claude Code"
command = "claude"
args = []
version_check = "claude --version"
profile = "default"
```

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

The MVP (phase 1) covers requirements F1 to F5; phase 2 adds F6 to F11 and phase 3 adds F12 to F15 (section 5).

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

## 12. Open questions and assumptions

**Assumptions in this draft**

- UCAL is a cross-platform desktop app, not a web or mobile app.
- It launches existing CLI agents unmodified and does not bundle or proxy any model.
- It is local-first, with no account or cloud service required.
- The first supported agents are Claude Code, Codex CLI, Gemini CLI, Aider and OpenCode; confirm the list.

**Open questions**

- [ ] Open source, commercial, or both (open core)?
- [ ] Desktop framework: Tauri (Rust) or Electron? A Rust core would also let UCAL reuse parts of a Rust-based agent.
- [ ] Should UCAL ever offer its own lightweight agent, or stay a pure launcher?
- [ ] Is remote or SSH session support needed in v1?
- [ ] Which platform comes first for the MVP, if not all three?
- [ ] Should broadcast and comparison (F9) move into the MVP, since it is the most distinctive feature?
