Planning

UCAL

Focus Areas

- 
- 
- 
- 
- 
- 

MVP ✓ · v1.x Planning

Feature Roadmap · Dec 2026

# UCAL v1.x — Updates & Improvisation Plan

MVP is live. This plan covers UI polish, the Orchestration layer, DX improvements, performance, and what comes after.

StatusMVP Done

FocusUI + Orchestration

Items18 features

Phasev1.1 → v1.3

✦

## UI Polish & Improvisation

Make it feel great to use

HIGH

Tab Bar Redesign — Agent Identity

Each CLI agent tab gets its own visual identity: custom icon, color accent stripe, and a live status indicator (idle / running / error).

UI

What to build

- Color-coded left-border accent per agent type (Claude Code → blue, Gemini CLI → teal, Aider → violet, etc.)
- Favicon/icon slot per tab — small SVG or emoji from agent config
- Animated dot indicator: pulsing green = running, solid gray = idle, red = error/crashed
- Tab overflow: scroll tabs horizontally or collapse into "+" dropdown after N tabs

Effort:3–4 days

Impact:High

HIGH

Terminal Output — Syntax & Semantic Highlighting

Move beyond raw ANSI rendering — parse agent output and apply semantic colors to file paths, durations, success/error keywords, and code blocks.

UI

What to build

- ANSI escape code renderer (already likely done) + extended: file paths in accent, timestamps in muted, errors in red
- Collapsible tool-call blocks — a folded block per agent tool invocation showing name + status, expanding to full output
- Code fence detection in output: render as a mini syntax-highlighted block, not raw text
- Smart scroll-lock: auto-scroll while output flows, freeze when user scrolls up, resume button appears

Effort:4–5 days

Impact:Very High

MED

Split-Pane Layout with Resizable Dividers

Let users tile two or more terminal panes side-by-side or stacked, draggable dividers, independent scrollback per pane.

UI

What to build

- Horizontal / vertical split commands: split-right, split-down per active tab
- Draggable resize handle with snap-to-50% when dragged to center
- Focus indicator border: active pane gets an accent ring
- Keyboard: Ctrl+← / → to switch focus between panes
- Layout persistence: save active split layout per workspace session

Effort:5–7 days

Impact:High

MED

Command Palette (⌘K / Ctrl+K)

Fuzzy-search all actions: launch agent, switch tab, run command, change theme — without touching the mouse.

UIDX

What to build

- Modal overlay with fuzzy-search input using simple string-distance scoring
- Action categories: Agents, Tabs, Layout, Settings — prefixable with > / @ etc.
- Recent commands surfaced at top (localStorage)
- Keyboard-navigable result list with keyboard shortcut hints per action

Effort:3–4 days

Impact:High (power users love this)

LOW

Theme Engine — Custom Color Schemes

Ship 4–5 built-in themes (Dracula, Catppuccin, Nord, Tokyo Night, Light) and let users import/export a JSON theme file.

UI

What to build

- CSS variable token map exported as JSON theme schema
- Theme picker in Settings with live preview thumbnail
- Import theme JSON — validate required keys and apply
- Share link that encodes theme as base64 URL param

Effort:2–3 days

Impact:Medium (community appeal)

⬡

## Orchestration Layer

The killer feature — agents working together

Architecture Blueprint

Input

User Prompt / Task

↓

Router

Orchestrator — Task Router

↙ ↓ ↘

Agents

Claude Code

Aider

Gemini CLI

Custom

↓ Merge Results

Output

Unified Result Pane

The orchestrator dispatches tasks to agents in parallel or sequentially, collects output, and surfaces a merged result — all visible in UCAL's existing multi-tab view.

HIGH

Orchestrator Core — Task Router

A built-in task-routing engine that takes a natural language goal and dispatches subtasks to the right CLI agents automatically.

ORCHESTRATION

What to build

- Orchestrator config file: define agent capabilities, trust level, and input/output formats
- Task decomposition: user types a high-level goal → UCAL breaks it into subtasks and assigns each to the best available agent
- Routing rules: regex/keyword patterns, or pluggable LLM-based router (call a small model to classify the task)
- Dependency graph: subtask B waits for subtask A's output before starting
- Visual routing log: show routing decisions in a collapsible sidebar panel

Effort:2–3 weeks

Impact:Flagship

HIGH

Pipeline Builder — Visual DAG Editor

Drag-and-drop canvas to wire agents into multi-step pipelines. Each node is an agent run; edges are data handoffs.

ORCHESTRATIONUI

What to build

- Canvas pane with node/edge graph (can use a lightweight lib or plain SVG+JS)
- Node types: Agent Run, File Input, Shell Command, Condition, Merge
- Edge data types: stdout text, file path, JSON object, error stream
- Run pipeline button: executes the DAG and streams per-node output back into UCAL tabs
- Save/load pipelines as JSON — shareable config files

Effort:3–4 weeks

Impact:Very High

MED

Shared Context / Memory Bus

Agents in the same session can read/write a shared in-memory context store — files, summaries, variables — so each agent picks up where the last left off.

ORCHESTRATION

What to build

- Session-scoped key-value store: agents write outputs tagged by key (e.g. "PLAN", "DIFF", "REVIEW")
- Context injection: before launching an agent, prepend relevant context keys as stdin or file
- Context viewer panel: see the current session's shared store in a sidebar
- TTL / eviction: auto-prune stale context after session closes

Effort:1–2 weeks

Impact:High

MED

Parallel Execution & Result Merging

Run multiple agents on the same task simultaneously (e.g. Claude Code + Aider both review a diff), then surface a merged, deduplicated result.

ORCHESTRATION

What to build

- Parallel launch: spin up N agent processes concurrently for the same input
- Streaming aggregation: show each agent's output in a split view as it arrives
- Merge strategies: union (combine all), vote (majority wins), primary+fallback
- Diff view between two agents' outputs — highlight agreements and conflicts

Effort:1 week

Impact:High

⚙

## Developer Experience & Config

Make setup and customization fast

HIGH

Agent Registry — One-Click Install

A built-in catalog of supported CLI agents with auto-install and auto-config: detect if installed, offer install command, pre-fill defaults.

DX

What to build

- Registry JSON / manifest: agent name, install command, binary name, default flags, icon, homepage URL
- Auto-detect: check if binary exists in $PATH on launch, show green tick or "Install" button
- One-click install: run install command in a dedicated UCAL terminal pane, show progress
- Config template: pre-fill UCAL's agent config with sane defaults for each known agent

Effort:3–5 days

Impact:High (reduces onboarding friction)

MED

Workspace Profiles — Save & Restore Sessions

Save a named snapshot of the current set of open tabs, splits, working directories, and active agents. Load any profile in one click.

DX

What to build

- Workspace profile schema: list of tabs (agent, cwd, args), split layout, active theme
- Save to \~/.ucal/profiles/name.json — human-readable, git-committable
- Profile switcher in sidebar: recent profiles with last-used timestamp
- Auto-save on exit, restore on launch (opt-in)

Effort:3–4 days

Impact:Medium-High

MED

Hot-Reload Config — No Restart Required

Watch ucal.toml / ucal.json for changes and apply updates live: add a new agent, change a keybind, update a theme — no quit needed.

DX

What to build

- File watcher on config path using inotify/kqueue/FSEvents
- Diff the new config against current state: only re-apply changed keys
- Toast notification on successful hot-reload: "Config reloaded — 2 agents updated"
- Error display for invalid config changes without breaking running sessions

Effort:2–3 days

Impact:Medium

▲

## Performance

Keep it snappy at scale

HIGH

Virtual Scrollback Buffer

Render only the visible rows of terminal output — no DOM bloat when an agent produces 100k+ lines.

PERF

What to build

- Ring buffer for raw output lines (configurable max, default 50k lines)
- Virtual list renderer: only render lines in the visible viewport ± buffer
- Scroll position tracking with proportional scrollbar thumb
- Search within scrollback: Ctrl+F opens inline search, highlights matches, jumps between them

Effort:1 week

Impact:Critical at scale

MED

Process Lifecycle Management

Proper suspend/resume, graceful kill, zombie cleanup, and resource usage display per agent process.

PERFDX

What to build

- Per-tab process info: PID, CPU %, RAM usage, run duration
- Graceful shutdown: send SIGTERM → wait → SIGKILL with timeout
- Process group management: kill entire process tree, not just parent
- Restart button with restart count and backoff for crashed agents

Effort:3–4 days

Impact:Medium

◈

## Future — v2.x Ideas

Post-orchestration horizon

LATER

Plugin SDK — Community Agent Adapters

A defined plugin interface so anyone can write a UCAL adapter for a new CLI tool — publish to a community registry.

FUTURE

What to build

- Plugin manifest: name, binary, capabilities, config schema, icon
- Plugin host: sandboxed process or WASM runtime
- Community registry: GitHub-based index of plugins, installable from UCAL Settings

LATER

Cloud Sync — Sessions Across Machines

Sync workspace profiles and pipeline configs across machines via a lightweight self-hostable or cloud backend.

FUTURE

What to build

- Encrypted profile sync: push/pull from S3-compatible storage or a UCAL-cloud API
- Conflict resolution: last-write-wins or manual merge
- Share pipelines: a URL to share a pipeline config with a teammate

LATER

Natural Language Orchestration — "Hey UCAL"

Type a task in plain English; UCAL's built-in LLM router picks agents, constructs the pipeline, and runs it — no manual wiring.

FUTUREORCHESTRATION

What to build

- Configurable LLM backend: Anthropic API, OpenAI, local Ollama
- System prompt encodes available agents and their capabilities
- LLM returns a pipeline DAG as structured JSON → UCAL executes it
- "Explain plan" mode: show the proposed pipeline before running, let user approve

▸

## Suggested Timeline

Done

v1.0 — MVP

Multi-tab CLI launcher · Agent config · Working terminal I/O · Core UI

Now · 2–3 weeks

v1.1 — UI Polish Sprint

Tab identity + status indicators · Semantic output highlighting · Command palette · Virtual scrollback

Next · 3–4 weeks

v1.2 — Orchestration Alpha

Shared context bus · Parallel execution · Orchestrator core router · Agent registry

After · 4–5 weeks

v1.3 — Pipeline Builder + DX

Visual DAG editor · Split-pane layout · Workspace profiles · Hot-reload config

Future · v2.x

v2.0 — Platform

Plugin SDK · Community registry · Cloud sync · Natural language orchestration