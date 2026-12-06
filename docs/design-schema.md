# UCAL Design Schema v1

> Superseded as the design source of truth by **v2** (`docs/design-schema-v2.md`,
> transcribed from `ucal-prototype.html`). This v1 document remains the accurate
> description of what the Rust port currently ships.

Source of truth: `ucal_full_interactive_prototype_v3.html` (CSS `:root` + component classes),
transcribed into `crates/ucal-app/src/theme.rs` and the widget layer.
Every value below is taken from the prototype's final, **cascade-resolved** CSS
(the later "navigation rail refinements" block overrides earlier rules — page titles are
hidden, the rail becomes an inset card, and Live becomes a full-viewport canvas).

Status: `IMPLEMENTED` = shipping in the Rust port, `PARTIAL` = implemented with a documented
egui limitation, `GAP` = required by the product but not defined by the prototype.

---

## 1. Tokens

### 1.1 Surfaces

| Token | Value | Use | Status |
|---|---|---|---|
| `bg` | `#0b0f14` | App background, page canvas | IMPLEMENTED |
| `top` | `#0d1218` | Top bar (60 px, 1 px bottom border) | IMPLEMENTED |
| `side` | `#0e1319` | Legacy sidebar fill (superseded) | unused |
| `rail` | `#0e141b` | Navigation rail card (radius 16, 1 px `line`) | IMPLEMENTED |
| `panel` | `#121922` | Default panel/card surface (radius 12) | IMPLEMENTED |
| `panel2` | `#17212b` | Ghost buttons, nav hover, table row hover | IMPLEMENTED |
| `panel3` | `#1d2935` | Pressed/hover-darker surfaces | IMPLEMENTED |
| `line` | `#263442` | Every 1 px border, hairline separator | IMPLEMENTED |
| `input` | `#0d141b` | Text inputs, selects, textarea, live canvas | IMPLEMENTED |
| `repohead` | `#141d26` | Project strip above session cards; live controls bar | IMPLEMENTED |
| `th` | `#141c25` | Table header band | IMPLEMENTED |
| `row-hover` | `#17212b` | Table row hover | IMPLEMENTED |

### 1.2 Content

| Token | Value | Use | Contrast | Status |
|---|---|---|---|---|
| `text` | `#e8eef5` | Primary copy, headings | 15.1:1 on panel | IMPLEMENTED |
| `muted` | `#96a4b3` | Descriptions, nav idle, table cells | 6.9:1 | IMPLEMENTED |
| `dim` | `#647383` | 9 px mono meta, captions, paths | **3.6:1 — fails WCAG AA** | IMPLEMENTED, see §8 |

### 1.3 Accent & semantics

| Token | Value | Use |
|---|---|---|
| `green` | `#8cddb0` | Primary accent: active nav, running, positive values, links |
| `green-bg` | `#193528` | Running badge / "Detected" fill |
| `primary` | `#a9e9c4` | Primary button fill (hover `#c3f5d7`, ink `#10251a`) |
| `amber` / `amber-bg` | `#f2c477` / `#3b301d` | Waiting-for-input, "Not detected", notice badges |
| `red` / `red-bg` | `#ef8b91` / `#3b2227` | Errors |
| `done` / `done-bg` | `#aebbc8` / `#28323c` | Completed / exited (neutral, not green) |
| `info` | `#91bfff` | Declared, currently unused (reserved for **idle**) |
| `cyan` | `#82d8de` | Declared, unused |

### 1.4 Component surfaces

`session #151e27` + border `#2b3947` + selected border `#57906e`;
`track #2b3945`; `smeta-line #293641`; `td-line #222e39`; `branch #9ab8d8`;
`summary #b8c4cf`; `code #a7c9ff`; `activity-line #24303a`; `activity-icon #202c37`;
`live tile #111922` + `#344454`, `live head #19232e`, `live activity line #293744`,
`live selected #70b58b`; `modal #151e27` + `#3a4b5a`; `backdrop rgba(2,6,10,.75)`;
`toast #1b3027/#47795e/#c9f4d9`; `notice #182a27/#315a46/#b8e9ca`;
`choice #101720`, `choice-sel #1b2e26/#6fa887`; `setting-line #26323d`;
`toggle off #34414e / on #367654`, knob `#aab6c2 / #d5f8e3`;
`avatar #2b4050/#b9e3ed`; `folder #26384b/#a8ceff`; `brand-line #202c37`.

### 1.5 Agent identity chips

Each adapter has a fixed 24 × 24 (27 px in project cards) rounded-7 chip with 42 % glyph.

| Agent | Background | Foreground |
|---|---|---|
| Claude Code | `#49372e` | `#e9bb99` |
| Codex CLI | `#1e403a` | `#8fe2bd` |
| Gemini CLI | `#293d5a` | `#a6caff` |
| Aider | `#423550` | `#d7b9ff` |
| OpenCode | `#3d3925` | `#e8d58b` |
| Profile (generic) | `#273748` | `#a9c9ed` |

Rule: identity colors are decorative only; they never encode status, and unknown agents fall
back to the OpenCode pair.

---

## 2. Typography

Font stacks: **DM Sans** 400/500/600/700/800, **DM Mono** 400/500, **DejaVu Sans** as symbol
fallback (bundled locally, OFL). Base size **13 px**; UI is dense — 9 px is the floor.

| Role | Family / weight | Size | Where |
|---|---|---|---|
| Stat value | DM Sans 700 | 24 | `04`, `03`, `Healthy` |
| Modal title | DM Sans 700 | 15 | `Launch an agent` |
| Brand | DM Sans 800 | 15 / 14 | `ucal` wordmark |
| Panel title | DM Sans 700 | 12 | `Live sessions`, `Session registry` |
| Card title / session task | DM Sans 600 | 12 | session + live tile headline |
| Agent/card name | DM Sans 700 | 11 | `.agentname`, setting row titles |
| Body | DM Sans 400 | 13 | buttons, general text |
| Table cell | DM Sans 400 | 10 | project, branch, duration |
| Table cell emphasis | DM Sans 600 | 10 | `.tdmain` agent name |
| Small body | DM Sans 400 | 10 / 9 | descriptions, hints, footnotes |
| Eyebrow | DM Mono 400 | 9 | `UCAL WORKSPACE`, `WORKSPACE OVERVIEW` |
| Micro meta | DM Mono 400 | 9 | branches, paths, `COMMAND`, timestamps |
| Status badge | DM Mono 400 | 8 | uppercase, `letter-spacing .4px` |
| Key chip | DM Mono 400 | 9 | `Ctrl K` |

Rules: uppercase only for eyebrows, labels and badges; tabular micro text always mono; the
prototype never uses a weight below 400 or above 800. Letter-spacing (1.2–1.4 px on eyebrows,
.4 px on badges, .6 px on table headers) is **PARTIAL** — egui has no tracking, so labels rely on
mono metrics instead.

---

## 3. Space, radius, borders, motion

- **Spacing:** page padding 25 28 50; rail inset 10/10, inner padding 13/10; panel head 13×15;
  card padding 12 (sessions) / 14 (agent, project, profile); grid gaps 13 (page), 11 (cards),
  10 (session cards, live tiles), 8 (nav/button rows), 7 (selects, choice grid), 6 (mini button
  rows), 5 (badge internals).
- **Radii:** 4 key chip · 6 folder/mini button · 7 input/select/chip/link · 8 button/nav/choice ·
  10 session card/live tile/agent card · 12 panel/live canvas · 14 modal · 16 rail · pill = 8–20.
- **Borders:** every surface is a 1 px `line` (or its component variant). No elevation-by-border
  stacking, no double borders.
- **Shadows:** rail `0 8 28 rgba(0,0,0,.13)`; modal `0 25 90 rgba(0,0,0,.63)`. Everything else is
  flat.
- **Motion:** hover transitions 150 ms on border-color/shadow (session card, live tile); toast
  200 ms fade+7 px rise, auto-dismiss 2.4 s. No other animation.

---

## 4. Layout schema

```
┌───────────────────────────────────────────────────────────────┐ 60 px top bar, padding 0 22
│ toggle │ logo ucal │ Workspace / <Page>        search  ♧  (D) │
├──────────┬────────────────────────────────────────────────────┤
│ rail 246 │ content: max 1600, padding 25 28 50, centered      │
│ (70 when │  ┌──────────── page actions (right-aligned) ───────┐│
│ collapsed│  │ stats ×4 → 13 → 1.6fr / 0.85fr two-column grid  ││
│ inset 10 │  └────────────────────────────────────────────────┘│
└──────────┴────────────────────────────────────────────────────┘
```

- Shell: `grid-template-columns: 246px 1fr`, `grid-template-rows: 60px 1fr`.
- Rail: inset 10 px left/top/bottom, radius 16, own scroll; collapsed to 70 px — brand glyph
  centred, nav icon-only, counts/labels/paths/version hidden, hover tooltips carry the label.
- Page header: **title block hidden** (cascade override) — only right-aligned actions remain,
  with 12 px bottom margin. The page name lives in the top-bar breadcrumb.
- Content grid ratios: `1.6fr | 0.85fr`, gap 13. **Below 1050 px** both columns stack.
- Session cards: exactly 2 columns, gap 10, max 4 cards on Overview, full set in Live.
- Card grids (agents/projects/profiles): 3 columns gap 11; **2 columns below 1050 px**.
- Table column fractions: **30 / 14 / 14 / 18 / 10 / 14** (agent-session, project, status, branch,
  duration, actions); header 38 px, rows 58 px, cell padding 0 14.
- Live canvas: actions row 36 + 9, canvas fills the viewport (`100vh − 60`), controls bar 36,
  grid padding 10, gap 10; layouts split-v (2×1), split-h (1×2), 2-up (2×1), 2×2, 3×2, focus (1×1).
- Breakpoints: **1050** stack page grid / 2-col cards · **900** 3×2 → 2 columns · **760** mobile
  shell, rail hidden, 2-col stats · **600** single column.

---

## 5. Component schema

| Component | Anatomy | States | Rules |
|---|---|---|---|
| **Panel** | 1 px border, radius 12, head (title 12/700 + mono sub) + 1 px rule + body | default | Body padding is component-owned (12/13/14/15) |
| **Stat card** | label + corner glyph, 24 px value, 9 px footnote pieces separated by `·` | value coloured (text / green) | Numbers zero-padded to 2 digits |
| **Session card** | chip+agent name · status pill / task title / description / 3 px progress / rule / branch · elapsed | hover border `#607689`, selected border `#57906e`, waiting progress amber | Whole card is the click target (focus) |
| **Activity row** | 23 px icon tile (✓ complete, ! waiting, ↗ launch, ↻ restore) + bold actor + text + mono `time · project` | hover none | Bottom hairline, last row none |
| **Table** | header band `#141c25` 9 px mono uppercase; rows 58 px with bottom hairline | row hover `#17212b` | Empty state = `.empty` centred 11 px |
| **Buttons** | primary (mint), ghost (panel2+line), icon (panel), mini (9 px), small (text-only) | hover: primary lightens, ghost/border lightens, small turns green | Padding 9×13 / 9×12 / 8×11 / 5×7 / 5×5; radius 8 (mini 6) |
| **Badge** | 6 px dot + 8 px uppercase mono, pill | running/waiting/done/error palettes | `NEEDS INPUT` is the only 2-word label |
| **Progress** | 3 px track `#2b3945`, radius 2, fill = % | green running / amber waiting | Exited sets 100 % |
| **Toggle** | 34×19 pill + 15 px knob | off `#34414e`/`#aab6c2`, on `#367654`/`#d5f8e3` | Always right-aligned in a setting row |
| **Input / select / textarea** | `#0d141b`, 1 px line, radius 7, 10 px text, hint in `dim` | focus ring 2 px `#79bc98` (browser default in prototype) | Selects are 10 px with chevron |
| **Live tile** | head 41 px (chip, name, branch, badge, Maximize) / body (task, desc, progress, latest activity) / foot 28 px (project · branch, elapsed) | hover border `#7891a5`, selected/maximised `#70b58b` | Body is clipped, never scrolls the grid; maximise enlarges to 18/13/12 px |
| **Modal** | backdrop 75 % `#02060a`, card 540 max, head (eyebrow + title + ✕) / body / foot (Cancel, confirm) | backdrop click and Esc close | Confirm label is action-specific (`Create session ↗`) |
| **Toast** | 10 px text, mint on `#1b3027`, bottom-right 22/20 | 2.4 s lifetime | Never stacks; replaces the previous message |
| **Notice** | mint text on `#182a27` | static | Only Agents and Profiles use it |
| **Choice card** | 46 px, chip + title + `vendor · version`, 2 per row | selected = green border + `#1b2e26` | Used by Launch and Quick switch |
| **Nav item** | 34 px row, 17 px icon column, optional right-aligned 2-digit count | active `#1b2b27` + `#b7f1cf`, hover `#17212b` | Collapsed = 36 px icon-only |
| **Project item** | 47 px, folder chip 20, name + count, mono path | selected/hover `#17212b` | Collapsed 43 px, chip only |

---

## 6. Page schemas

| Page | Regions (in order) | Notes |
|---|---|---|
| **Overview** | actions (Manage agents, + Launch agent) → stats ×4 → left: Live sessions (repo strip + 2×2 cards), Session focus (summary, workdir, branch, Stop/Restart, details) · right: Quick launch, Broadcast prompt, Recent activity ×4 | Only page with a project strip and the 3-panel right rail |
| **All sessions** | actions (+ New session) → stats ×4 → Session registry panel (search / state / project / clear, then table) | Row count in panel sub (`/ 4 RESULTS`) |
| **Activity** | actions (Export activity) → Event timeline panel (search / type / project / clear, rows) → 9 px footnote | "Clear filters" clears the list (prototype quirk, kept) |
| **Agent library** | actions (+ Add agent) → notice → Configured agents grid (3×) → Adapter configuration panel | Card = chip, name, vendor, detected badge, description, COMMAND/VERSION, enabled line, Configure/Disable/Check |
| **Projects** | actions (+ Add project) → Your projects grid (3×) → Workspace behavior (2 static rows) | Cards carry 4 mini actions incl. Pin/Unpin |
| **Profiles** | actions (+ New profile) → Saved profiles grid (3×) → keychain notice | Card states `Default` / `Saved` |
| **Settings** | actions (Reset defaults) → Session management (3) → Notifications (2) → Privacy & appearance (2) → About UCAL (2 static rows) | Toggle rows are 1 px separated; About shows the crate version and a `Not connected` badge (prototype only) |
| **Live** | actions (project select, layout select, Back to grid / overview, + Launch agent) → canvas (controls bar + tile grid) | No page padding beyond 10/14/12; canvas owns `100vh − 60` |

---

## 7. Content & state rules

- **Status vocabulary:** `running` → Running · `waiting` → Needs input · `done` → Completed ·
  `error` → Error · `exited` → Exited. Badges uppercase the label; the filter menu uses the
  sentence-case label. `idle` (production-only) must map to a new badge — see §9.
- **Counts:** "N sessions" in project cards, `04` in the rail, `/ N RESULTS` in the table head,
  `Targets: 3 selected sessions` (static in the prototype) in Broadcast.
- **Sessions:** title ≤ ~2 lines, description ≤ 3 lines, details ≤ 2 lines, branch always
  `work/…`, `feat/…`, `test/…`, `docs/…`; elapsed always `NNm NNs`.
- **Selection:** `selectedSession` drives the card border, Session focus and Live focus;
  `selectedProject` drives Overview content and the sidebar highlight; `liveProject` and
  `selectedProject` are kept in sync when entering Live.
- **Empty states:** exactly two strings exist ("No sessions in this project yet.",
  "No sessions found. Launch an agent to get started.", "No activity matches these filters.").
- **Destructive actions have no confirmation** in the prototype (stop session, forget project);
  production needs a confirm pattern — a **GAP**.
- **Truncation:** single-line ellipsis for names/paths/branches; tooltips only in the collapsed
  rail. Cards clip rather than scroll.

---

## 8. Accessibility

Measured contrast (WCAG 2.1 relative luminance):

| Pair | Ratio | Verdict |
|---|---|---|
| `text` / `panel` | 15.14 | AAA |
| `muted` / `panel` | 6.95 | AA |
| `dim` / `panel` | **3.64** | **fails AA (4.5) for 9 px text** |
| `green` / `green-bg` | 8.28 | AAA |
| `amber` / `amber-bg` | 7.95 | AAA |
| `red` / `red-bg` | 6.07 | AA |
| `done` / `done-bg` | 6.66 | AA |
| primary ink / primary | 11.63 | AAA |

Repair path: raise `dim` to **`#7d8a9a`** (5.03:1 on panel, 4.64:1 on panel2) — the lightest change
that keeps the muted feel. This is an intentional deviation to make in production, not a style
choice to preserve.

Other gaps: focus is a browser default (`2 px #79bc98`, offset 2) that egui does not reproduce —
production must draw its own focus ring; hit targets are 34 px rows but **mini buttons are
~22 px** (below 24 px); the prototype has no reduced-motion, screen-reader labels beyond ARIA on
collapsed nav, or keyboard path for the table (Focus/Stop are mouse-only).

---

## 9. Tokens the prototype does not define (production additions)

| Need | Proposed token | Why |
|---|---|---|
| **Idle** session state (process alive, no output 5 s) | `info #91bfff` / bg `#1d2f42`, label `IDLE` | The status model in `ucal-core` already produces it |
| **Light theme** | invert surfaces: `bg #f5f7fa`, `panel #ffffff`, `line #d8dfe7`, `text #0f1720`, keep the green accent | Implemented as a second `Palette`; the toggle applies it on the next frame. Terminal tiles keep the dark canvas |
| Focus ring | `focus #79bc98`, 2 px, offset 2 | egui draws none |
| Disabled control | 45 % opacity on text + 60 % border | Needed for unavailable agents/actions |
| Loading | 3 px indeterminate bar reusing `track`/`green` | Version checks are async |
| Destructive confirm | modal variant with `red` confirm button | Stop session / forget project |
| Scrollbar | thumb `#2b3947`, track transparent, 8 px | Live tile bodies and long pages scroll |
| Terminal surface | `#0d141b` bg, 8×16 px cell grid, ANSI palette ×16 | Replacing mock text in live tiles |

---

## 10. Code map

| Schema piece | Implementation |
|---|---|
| Colour + type tokens | `crates/ucal-app/src/theme.rs` |
| Buttons, panel, badge, progress, toggle, inputs, empty/notice | `crates/ucal-app/src/widgets.rs` |
| Cards, tables, settings rows, choice cards | `crates/ucal-app/src/collections.rs` |
| Session card, activity row, live tile | `crates/ucal-app/src/cards.rs` |
| Shell, top bar, breadcrumb, search chip | `crates/ucal-app/src/main.rs` |
| Rail, pinned projects, footer | `crates/ucal-app/src/rail.rs` |
| Modal shell, toast | `crates/ucal-app/src/modals.rs`, `modal_forms.rs` |
| Page grids (`1.6fr/0.85fr`, 3-col cards, stats) | `crates/ucal-app/src/pages/mod.rs` |
| Mock content (exact prototype data) | `crates/ucal-app/src/mock.rs` |

## Terminal surface and input (implemented)

The live tile body is a cell-accurate terminal, not a text block:

- Metrics are measured from the rendered monospace galley each frame (`advance`, `line_height`);
  the tile reports the whole cells that fit and the engine sizes its PTY to them.
- Cells carry `text`, `fg`, `bg`, `bold`, `italic`, `underline`; runs of equal style are merged
  into one draw call. The cursor is a filled `--green` block with the glyph repainted in
  `--canvas`. DM Mono has a single weight, so bold cells rely on colour, not weight.
- Modes travel with the grid (`application_cursor`, `bracketed_paste`, `mouse`, `mouse_encoding`)
  and drive the encoders: arrow keys become `ESC O A` in application-cursor mode, pastes are
  framed in `ESC [ 200 ~ … ESC [ 201 ~`, and clicks/wheel become SGR, UTF-8 or legacy reports.
- Focus rule: keystrokes reach exactly one session — the focused tile (`⌨ FOCUS` marker), only
  on the live canvas, only while no dialog is open, and only while the session is active.
- Shortcuts: `Ctrl/Cmd + K` quick switch, `Ctrl/Cmd + L` live canvas, `Ctrl/Cmd + Shift + C` copy
  the visible screen, `Enter`/`Esc` confirm/cancel a dialog.

## Status vocabulary (final)

| key | label | badge | meaning |
| --- | --- | --- | --- |
| `running` | Running | `--green` / `--green-bg` | a live process is attached |
| `waiting` | Needs input | `--amber` / `--amber-bg` | the CLI asked a question |
| `done` | Completed | neutral | finished its task |
| `error` | Error | `--red` / `--red-bg` | failed |
| `exited` | Exited | neutral | the process ended |
| `interrupted` | Interrupted | neutral | stored row whose process died with the app; relaunchable, never shown as running |

Destructive actions on a live process open a confirmation dialog (`Stop this session?`) that
names the session and states that the row survives and can be relaunched.

## Profiles (final)

A profile is a launch recipe, and the live engine honours all of it:

| field | stored in | used at launch |
| --- | --- | --- |
| name, description | `profiles` table | shown on the card |
| extra args | `profiles.extra_args_json`, validated for NUL bytes | appended to the agent's argv |
| project path | `profiles.project_path` | overrides the project chosen in the dialog |
| worktree | `profiles.worktree` | creates a session worktree before the PTY starts; a non-repository workspace fails with a clear message instead of silently sharing the checkout |
| read-only | `profiles.readonly` | advisory only — UCAL does not restrict the agent yet, and the card says so by showing the flag, not by promising enforcement |
| environment | keychain (`com.ginhouph.ucal.profile.<id>`), names in `profile_environment_variables` | injected into the child process, never into metadata or logs |

Secrets: every declared variable must resolve before the process starts. A missing entry or an
unavailable keychain refuses the launch and names the variable — a half-filled environment is
never passed on. The engine stops its PTY children when it is dropped, so a quit or a crashed
test does not orphan a process holding a worktree open.

## Multi-agent broadcast (final)

The prototype's static "3 selected sessions" is a live control:

- one chip per running session in the workspace (agent name + filled/hollow marker),
- `N selected session(s)` reflects what will actually receive the prompt; an empty selection
  means every running session,
- the first toggle materialises that implicit "all" into an explicit list, so the count never
  disagrees with the chips,
- sending with no running target is an error the user can see, not a silent no-op.

Session management lives in the session details dialog (Stop/Restart, Remove session, Clean up
worktree) with a confirmation for anything destructive; the confirmation names the session and,
for worktrees, the exact path that will be deleted.

## Activity, references and worktrees (final)

- Activity filters are queries, not decoration: type, project and search narrow the persisted
  feed in SQL, "Clear filters" only resets the controls, and deleting history is a separate
  confirmed action ("Clear history").
- A session that runs in a UCAL-managed checkout shows `⌂` before its branch, and the session
  toolbar grows a "Clean up worktrees (N)" button only when stopped sessions hold one. Both the
  single and the bulk cleanup name what will be deleted and never touch the shared checkout.
- A profile whose agent id is absent from the registry is marked "Agent missing" in the card and
  cannot launch; the error names the agent id so the registry file can be fixed.

## Settings honesty (final)

A settings row is either a switch the build honours or a statement of fact with a badge:

| row | control | why |
| --- | --- | --- |
| Restore sessions on startup | switch | persisted layout + selection |
| Confirm before closing active sessions | switch | confirmation dialogs on stop/remove/cleanup |
| Warn about shared working directories | switch | stored; warn copy lives in the Worktree section |
| Session notices | switch | in-app notice on *needs input* / *exited* transitions |
| Desktop notifications | switch (live) / badge "Live sessions only" (prototype) | OS toast on *needs input* / *exited*, independent of the in-app notice |
| Share anonymous usage diagnostics | badge "Always off" | no collector; terminal content is never captured |
| Use dark appearance | switch | swaps the whole palette live and stores the preference |

Empty lists always offer the one action that fills them (launch an agent, register one, add a
project) instead of a dead end.

## Implementation note

This schema is the prototype's contract, and the Rust app implements it: the eight pages, the
component inventory, the tokens and the interaction rules above are what `crates/ucal-app`
renders. Where the prototype described a behaviour the build does not have, the deviation is
recorded rather than hidden — see `docs/project-plan.md` sections 19–22 and the "Implementation
status" table in the PRD. Everything in this document runs against real PTY sessions with a
local SQLite store.
