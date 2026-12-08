# UCAL Design Schema v2

Source of truth: `ucal-prototype.html` (CSS `:root` / `[data-theme=light]` + component
classes + the embedded JS behaviour). Companion to **Design Schema v1**
(`docs/design-schema.md`), which transcribed `ucal_full_interactive_prototype_v3.html` —
the schema the Rust port currently ships.

v2 is a new information architecture, not a reskin. **The Rust port now ships this
schema** (the 0.6.0 interface); three values were lifted past the schema's literals
to keep the app's own contrast floors, as documented in `theme.rs`: the light-theme
`dim` and toggle track, and (since 0.6.4) the dark-theme `dim` (#566f72 measured
3.58:1 on the near-black background; lifted to #6b8688 = 4.94:1, still below
`muted`'s 7.2:1 so the hierarchy holds). A unit test
(`small_copy_meets_the_contrast_floor_in_both_palettes`) enforces the 4.5:1 floor
for both palettes so this cannot regress. Everything below is transcribed from
the prototype's **cascade-resolved** values. Status markers, where used:
`NEW` = does not exist in v1, `CHANGED` = exists in v1 with different values/behaviour,
`CARRIED` = unchanged from v1, `GAP` = required by the product but not defined here.

---

## 1. Delta summary (v1 → v2)

| Area | v1 (shipped port) | v2 (this prototype) |
|---|---|---|
| Typography | system UI stack + mono accents | **IBM Plex Mono everywhere**, 13 px base |
| Accent | green `#8cddb0` | **amber `#f2b84b`**, ink `#1b1200` |
| Dark surfaces | blue-charcoal `#0b0f14…` | **teal-charcoal** `#071012 / #0a1518 / #0d1a1d` |
| Light theme | cool grey | **warm paper** `#e9ecdf` with olive lines |
| Navigation | left rail with page icons | **top-bar tabs** (4 views) + chord keys |
| Sessions list | Sessions page cards | **sidebar**: projects → sessions, agents quick-launch |
| Live canvas | full-viewport page | **Sessions tab**: grid inside the main area, layout switcher in the top bar |
| Status vocabulary | dot + label | **color + shape, never color alone** (§4) |
| Inspector | Session details modal | **persistent right panel** (300 px, toggle `i`) |
| Status bar | none | **26 px footer**: status counts + shortcut hints + session count |
| Compare view | none | **new view**: per-agent result cards, best-branch badge, files table |
| Activity transcript | raw VT100 tiles | **structured blocks** (user/think/tool/diff/run/say/sys/err/ask) — see §10 honesty |
| Ask approval | none (honest gap) | **Approve/Deny buttons** in the transcript — prototype-only, see §10 |
| Persistence | SQLite store | `localStorage ucal-proto-v1`: layout, slots, focus, theme, ins |

Deliberately **not** in v2: Projects / Profiles / Settings management pages (v1 owns
those; a port reuses them under v2 tokens), keyboard-shortcut modal carries the v1 list
plus the new chords (§8).

---

## 2. Tokens — dark theme

### 2.1 Surfaces

| Token | Value | Use |
|---|---|---|
| `bg` | `#071012` | App background, page canvas, text inputs, empty panes |
| `bg2` | `#0a1518` | Top bar, sidebar, inspector, status bar fill |
| `panel` | `#0d1a1d` | Cards, panes, modals, toasts, tab hover |
| `panel2` | `#112226` | Active tab, seg-selected, table hover, run/diff headers, pane focus tint |
| `line` | `#1a2e33` | Hairlines: every 1 px border, grid gap fill (§7.1) |
| `line2` | `#25414a` | Strong borders: buttons, fields, chips, selected glyph |
| `stripe` | `rgba(255,255,255,.016)` | Even transcript rows |

### 2.2 Content

| Token | Value | Use | Contrast on panel |
|---|---|---|---|
| `tx` | `#dfe8e0` | Primary copy, headings | 13.9:1 |
| `dim` | `#85a0a0` | Secondary copy, meta, tab rest, hints | 7.2:1 |
| `mute` | `#566f72` | Tertiary: timestamps, labels, table heads | 3.6:1 (11 px meta only, see §11) |

### 2.3 Accent & semantics

| Token | Value | Use |
|---|---|---|
| `accent` | `#f2b84b` | Primary accent: active-tab underline, primary buttons, prompt sigil, user blocks, focus rings, brand cursor |
| `accent-ink` | `#1b1200` | Text on accent fills |
| `run` | `#6fe3b4` | Running status, positive diffs, `exit 0`, ok badges |
| `wait` | `#f2b84b` | Needs-you status, ask boxes, waiting toasts |
| `idle` | `#7f9a9c` | Idle status (hollow dot), default glyph fallback |
| `err` | `#ff7466` | Errors, danger buttons, `exit 1` |
| `add` | `#6fe3b4` | Added diff lines |
| `del` | `#ff8a7a` | Removed diff lines |
| `info` | `#7cb7ff` | Tool chips, idle notifications, neutral info toasts |

### 2.4 Light theme (`data-theme=light`) — warm paper

| Token | Value |
|---|---|
| `bg` / `bg2` | `#e9ecdf` / `#e1e5d5` |
| `panel` / `panel2` | `#f6f7ee` / `#eef1e3` |
| `line` / `line2` | `#d3d9c4` / `#bcc5a8` |
| `tx` / `dim` / `mute` | `#1c2a23` / `#52665c` / `#7d9086` |
| `accent` / `accent-ink` | `#a85a00` / `#fff` |
| `run` / `wait` / `idle` / `err` | `#0b7a55` / `#a85a00` / `#5f7168` / `#b8321f` |
| `add` / `del` / `info` | `#0b7a55` / `#b8321f` / `#1f5fc0` |
| `stripe` | `rgba(70,120,80,.075)` |

Both themes are **first-class**: every component references only tokens; no component
hard-codes a colour.

### 2.5 Type

| Rule | Value |
|---|---|
| Family | `'IBM Plex Mono', ui-monospace, SFMono-Regular, Menlo, Consolas, 'Liberation Mono', monospace` — everything, no proportional face |
| Base | 13 px / line 1.5 |
| Small | 12 px tables, kv rows, editor; 11.5 px meta/labels/timeline; 11 px status bar, chips, pal groups; 10.5 px kbd-adjacent, badges, timestamps |
| Headings | `h1` 16 px semibold; `h2`/`.h3` 12.5 px semibold; logo 16 px semibold, letter-spacing `.14em` |
| Tabular numerals | timestamps, elapsed clocks (`font-variant-numeric`) |
| kbd | 10.5 px, 1 px `line2` border with **2 px bottom** (key-cap look), radius 3, `bg2` fill |

### 2.6 Geometry

| Token | Value |
|---|---|
| Radii | 3 px standard (buttons, fields, chips, tabs, glyphs); 4 px bell drop; 5 px modals; 99 px pills |
| Shell grid | rows `46px 1fr 26px`; columns `262px 1fr 300px`; areas `top/side/main/ins` + full-width `sbar` |
| Inspector-off | `.noins`: columns `262px 1fr`, inspector hidden |
| Focus ring | 2 px `accent` outline, offset 1 px (`:focus-visible` only) |
| Motion | `blink` 1.1 s steps(1), `pulse` 1.6 s, `tin` .18 s; **all disabled** under `prefers-reduced-motion` |

---

## 3. Agent identity system

Per-agent identity drives **glyphs and `--c` colours** throughout (sidebar, panes,
chips, compare cards, history rows, new-session picker):

| Agent | Glyph | `--c` |
|---|---|---|
| Claude Code | `C` | `#e8825a` |
| Codex CLI | `X` | `#6fcf97` |
| Gemini CLI | `G` | `#7aa2ff` |
| Aider | `A` | `#e6d36b` |
| OpenCode | `O` | `#5ad1e6` |
| Goose | `S` | `#c39bff` (prototype inconsistency: glyph is `S`, not `G`) |

- `.glyph`: 20×20, radius 3, agent colour as **fill**, glyph letter in `#06100f`,
  11 px semibold. Small variant in chips: 16×16, radius 99 (round), 9.5 px.
- Agent **health states** (sidebar sub-labels + badges): `ok → "ready"`,
  `update → "update available"` (badge `note`, amber), `missing → "not found"`
  (badge `bad`, row opacity .55).

---

## 4. Status vocabulary — colour + shape, never colour alone

The core accessibility rule of v2. Every status is encoded **three ways**: colour,
dot shape/animation, and text.

| Status | Label | Dot | Colour | Extra |
|---|---|---|---|---|
| Running | `running` | filled circle, pulsing opacity | `run` | — |
| Waiting | `needs you` | filled circle + 3 px halo ring (28 % alpha) | `wait` | — |
| Idle | `idle` | **hollow**: transparent fill, 1.5 px ring | `idle` | — |
| Error | `error` | **diamond**: 1 px-radius square rotated 45° | `err` | — |

Applied identically to: pane-head `.stat` pills, sidebar `.srow` dots, status-bar
counts, inspector kv, toasts (left border 3 px in the status colour), bell rows,
compare cards. Elapsed time rides inside the pill as `.el` (dim, tabular).

Labels are fixed strings (`LBL`): `running / needs you / idle / error`.

---

## 5. Shell

### 5.1 Top bar (46 px, `bg2`, 1 px bottom `line`)

Left → right:

1. *(mobile only)* menu icon-button.
2. **Brand**: `UCAL` logo + **blinking amber cursor block** (9×16, `translateY(3px)`,
   steps(1) blink) + `Universal CLI Agent Launcher` tag (11 px `mute`; hidden ≤1180 px).
3. **Tabs** (`.tabs`, gap 2): Sessions `g s` · Compare `g c` · Agents `g a` · History
   `g h`. Tab = icon + label + dimmed kbd; padding 6×10, radius 3. Active: `panel2`
   fill + **2 px inset amber underline** (`box-shadow: inset 0 -2px 0 var(--accent)`).
4. Spacer.
5. `sample data` tag — dashed 99-px pill, 10.5 px `mute`, tooltip "All sessions, output
   and numbers in this prototype are simulated". **Prototype-only: do not port.**
6. **Command-palette trigger** (`.cmdk`): search icon + "Launch or switch" + `Ctrl K`,
   min-width 230, `bg` fill, hover border brightens to `dim`.
7. **Layout switcher** (`.seg`, 4 icon buttons): 1 / 2 / w / 4 panes; selected =
   `panel2` fill + amber text.
8. **Broadcast** icon-button (title "Broadcast one prompt to several agents (Alt+B)");
   `.on` state while the bar is open.
9. **Inspector toggle** (`.on` by default; title "Session details (i)").
10. **Bell** with unread-count bubble (absolute, top −1 right −2, accent fill,
    `accent-ink` 9.5 px text, radius 99; hidden at 0).
11. **Theme** sun/moon toggle.

### 5.2 Sidebar (262 px, `bg2`, 1 px right `line`)

- `.sh` header rows: `mute` 11.5 px label + trailing icon-button (`+` new session /
  `</>` open registry).
- **Projects**: `.proj` row = folder icon + name + session count (`mute`); children
  `.srow` (indented 30 px): glyph + name/branch (`nm b` + `small` `mute`, both
  ellipsized) + status dot. States: `vis` = on the grid (`panel` fill), `focus` =
  focused slot (**2 px left border in `--c`**, `panel2` fill).
- **Agents**: `.arow` (no indent): glyph + name + version/health sub-label. Missing
  agents dim to .55 and route to the registry instead of launching.
- **Footer** `.sfoot` (margin-top auto, top border): "Runs on this machine. No cloud
  service, no account. Layout is saved automatically." — the honesty line.

### 5.3 Inspector (300 px, right, `bg2`, 1 px left `line`, padding 14)

Per focused session; hidden with `.noins`; `i` toggles; empty state "Select a session
to see its details here."

- Head: glyph + name + project.
- `h3` section labels (18 px top margin, `mute`, 500).
- **Session** kv dl: Status (with dot) · Branch · Worktree (`in place` if none) ·
  Profile · Process (`pid N` — prototype fakes it; the port shows the **real** pid) ·
  Uptime (live clock).
- **Files changed (n)**: `.frow` per file, name ellipsized left, `+a −d` right; empty =
  "Nothing yet." (Port: **cannot** compute this without reading terminal content —
  render the honest refusal, §10.)
- **Activity** kv: Tool calls · Tests (`not run` / `passing` / `failing`) · Steps.
- **Timeline**: `.tl` vertical list, 1 px left rail `line2`, 5 px dots; last 6 events,
  newest first, `HH:MM:SS  text`, 11.5 px `dim`.
- Buttons row: Export (download icon) · Merge worktree (branch icon).

### 5.4 Status bar (26 px, `bg2`, 1 px top `line`, 11 px `dim`)

`[dot] n running` · `[dot] n needs you` · `[dot] n idle` · `[dot] n error` — shape+colour
dots per §4 — then grow-hint `Ctrl+K palette · Alt+N new · Alt+B broadcast · g then s,
c, a, h to switch view · ? for all shortcuts` (`mute`), right-aligned
`N sessions · layout saved`. Everything `white-space: nowrap`, ellipsized on overflow;
the grow hint hides ≤900 px.

---

## 6. Components

### 6.1 Buttons

| Class | Anatomy |
|---|---|
| `.btn` | 6×12 padding, 1 px `line2`, radius 3, `panel` fill, hover border → `dim`; icon+label gap 7; `disabled` opacity .45 |
| `.btn.primary` | `accent` fill, `accent-ink` text, semibold, `accent` border |
| `.btn.ghost` | no fill |
| `.btn.danger` | `err` text (keeps standard fill) |
| `.ib` | icon button: 5×7 padding, radius 3, `dim`; hover `panel2`+`tx`; `.on` = `accent` |
| `.card .cbtns` | card footer buttons: flex wrap, gap 8, each `flex: 1 1 auto`, centred labels |

### 6.2 Inputs

- `.field`: `bg` fill, 1 px `line2`, radius 3, 6×9 padding; focus border `accent`,
  no outline. `textarea.field` min-height 70, resize vertical.
- `.lbl`: 11.5 px `dim`, 5 px bottom margin.
- `.chk`: checkbox + label, `accent-color: var(--accent)`; sub-hint line in `mute`.

### 6.3 Pills, chips, badges

| Component | Anatomy |
|---|---|
| `.stat` | status pill: 2×8 padding, radius 99, 1 px border in status colour at 45 % mix, status-colour text, dot, optional `.el` clock |
| `.badge` | 10.5 px, 1 px `currentColor` border, radius 3; `.ok` run · `.bad` err · `.note` accent |
| `.chipsel` | selectable chip: radius 99, 1 px `line2`; selected: `tx` + `--c` border; 16 px round glyph |
| `.sample` | dashed prototype-data pill (do not port) |
| `.chip` | tool-call chip: 11.5 px, `info` text, radius 3 |

### 6.4 Cards & data

- `.card`: radius 3, 1 px `line`, 2 px **top border in `--c`**, `panel` fill, 12 px
  padding, 10 gap, column flex. `.best`: 1 px `run` outer ring.
- `.kv` dl: 2-col grid `auto 1fr`, gap 4/14, 12 px; `dt` `mute`, `dd` right-aligned
  ellipsized.
- `.bar`: 8 px stacked add/del meter, `bg` track, radius 2.
- `table`: 12 px; cells 7×10, 1 px bottom `line`; `th` `mute` 500; hover `panel`; `.sel`
  row `panel2`; rows are clickable (Enter activates too).
- `.hrow` (history rows): 10×8 padding, 1 px bottom `line`, **2 px left border** turning
  `--c` when selected; title + `small` agent/project/when + optional snippet.

### 6.5 Overlays

- `.scrim`: `rgba(2,8,9,.62)`, content starts 11 vh down.
- `.modal`: max 680 px, max-height 78 vh, radius 5, `panel`, 1 px `line2`, deep shadow.
  Structure: `.mh` header (12×16, bottom border) · `.mb` body (14×16, 14 gap) ·
  `.mf` footer (right-aligned buttons, top border).
- Palette (`.pal`): borderless input with **1 px bottom border**, 14 px font; list max
  50 vh; rows 7×10, radius 3; selected `panel2` + **2 px amber inset left**; group
  headers 11 px `mute`; hint column `mute` 11.5 px.
- Bell drop (`.drop`): fixed top-right, 340 px, max-height 60 vh, radius 4; `.dh2`
  header with "Mark all read"; rows `.nrow` = dot + title/body, unread rows `panel2`.
- Toasts: fixed bottom-right (above the status bar), max 4, 6.5 s life, radius 3,
  **3 px left border in the status colour**, dot + bold title + 12 px body, click
  navigates to the session.

---

## 7. Views

### 7.1 Sessions (default tab)

- **Broadcast bar** (`.bcbar`, toggle Alt+B / bell-row button): `bg` fill, bottom
  border, `panel2` background when open. `Broadcast` label + per-visible-session
  chips (toggle selection) + prompt field + `Send to n` primary (disabled at 0) +
  `Compare results` ghost (jumps to Compare with the selection) + close.
- **Grid** (`.grid`): fills the main area; panes separated by **1 px `line` gaps on a
  `line` background** (hairline, not padding). Layouts: `l1` 1 col; `l2` 2 cols;
  `l4` 2×2; `lw` `1fr 1fr` rows with the first pane spanning both rows in a
  `1.35fr 1fr` column pair. Maximize (`max`/`min` icon) shows a single pane; the
  layout switcher reflects the current grid.
- **Pane** (`.pane`): `panel` fill, **2 px top border in `--c`**; focused: inset 1 px
  ring of `--c` at 55 % (plus sidebar sync). Header `.ph` (min-height 44, bottom
  border): glyph, name + meta (project · branch icon+name, 11 px `dim`), `.stat`
  status pill with live elapsed, actions: max/min · stop (live) or restart (stopped) ·
  close-slot ("Remove from layout (session keeps running)").
- **Body** (`.pb`): the transcript, auto-scrolled, sticks only when already near the
  bottom (≤90 px). Blocks per §10.
- **Prompt** (`.pf`): footer form, `bg2` fill, top border; `›` sigil in `accent`;
  borderless input (placeholder "Message {agent}…"), send icon button. Focused form:
  **2 px amber inset top** (the v1 input treatment, now colour-coded).
- **Empty pane**: `bg` fill with an 18 px radial dot pattern, centred: "Pane n is
  empty" + `New session Alt+N` primary + `Open an existing session` ghost.

### 7.2 Compare (NEW)

- Page head: "Compare results" + "Same task, different agents. Pick the branch you want
  to keep." + `Send another prompt to all` button (re-opens broadcast).
- Session chips (`.chipsel`) toggle the comparison set (default first three).
- **Cards** per selected session: glyph/name/branch + status pill; optional
  `Smallest passing diff` badge (`.badge ok`) on the best card; kv rows Time · Tool
  calls · Tests · Files · Lines; add/del `.bar` scaled to the max total; the latest
  `say` block as the summary; footer `Open pane` + `Adopt this branch` (disabled at
  zero changes). **Best** = smallest add+del among cards with passing tests *and*
  changes.
- **Files touched** table: union of files × sessions, `+a −d` or `not touched`.
- Stats derive from transcript blocks only (`stats()`): diff lines by sign, tool
  blocks, any `run` block whose cmd matches `/test/`.

### 7.3 Agents

- Split view (left `1fr` / right `1.1fr`, 1 px `line` gap).
- Left: registry table (Agent+glyph · Command · Version · Status badge) with
  selectable rows; **Profiles** table (Profile · Environment keys · "Stored in: OS
  keychain") + the honesty note "Key values never appear in config files, transcripts
  or logs."; `Add agent` button.
- Right: agent detail — path or "Not found on this machine", health badge, TOML
  editor (12 px, pre, tab-size 2), `Validate` / `Test launch` (+ `Show install steps`
  when missing, `Update agent` when update-available); `.checks` results list
  (✓/✕, 12 px, gap 3) filled by `tomlCheck` (name/command required, args must be a
  list, version_check warning) and the staged test-launch sequence (380 ms per step).

### 7.4 History

- Split view. Left: search field (placeholder "Search, for example rate limit or
  flutter") + result rows (`.hrow`, glyph + title + meta + snippet).
- Items = live sessions ("Now" / "Today") **and** archived sessions ("Yesterday…").
  Title = first user block; searchable text = all block text flattened.
- Match highlighting: `<mark>` = 35 % accent mix behind the query, in titles and in a
  ±30-char snippet around the first match.
- Right: preview pane (`.prev`, 2 px `--c` top border) re-rendering the transcript
  blocks with truncated title; buttons `Open pane` (live only) + `Export`.

---

## 8. Interaction & keyboard contract

| Key | Action |
|---|---|
| `Ctrl+K` / `⌘K` | Command palette (scores: substring → `100 − index`, else subsequence → 20; grouped when the query is empty) |
| `Alt+N` | New session modal (project select, agent radio grid, profile select, worktree checkbox with explainer, optional first prompt) |
| `Alt+B` | Broadcast bar |
| `Alt+1…4` | Focus pane n (switches to Sessions first; focuses the pane's input) |
| `[` / `]` | Previous / next visible pane |
| `g` then `s/c/a/h` | Switch view (900 ms chord window) |
| `i` | Toggle inspector |
| `?` | Keyboard shortcuts modal (two-column kbd grid) |
| `Esc` | Close any dialog / bell drop |
| click pane | Focus it (sidebar + inspector follow) |

Palette item groups: Launch (per installed agent, pre-targeting the focused session's
project, worktree on) · Sessions (jump to) · Go to (views) · Layout (1/2/w/4) ·
Actions (broadcast, inspector, theme, shortcuts).

---

## 9. Behaviour contract (prototype engine)

- **Tick** every 1.1 s: running sessions emit the next scripted block with p=.55;
  script exhausted → `idle` + notify; `ask` block → `waiting` + notify; `err` block →
  `error` + notify. Approve splices the on-yes script; deny splices a skip line;
  replying answers the open ask and starts a new script.
- **Notify** = bell row (unread badge) + toast, both status-coloured, click → session.
- Stop/restart/close-slot semantics as labelled; `placeSession` refills empty visible
  slots without stealing a running pane.
- **Persistence** (`ucal-proto-v1`): layout, slots (validated against known ids),
  focus, theme, inspector. On restore: "Layout restored" info toast.
- Export: Markdown per §10 block grammar (`**You:**`, `_thinking_`,
  `` `tool` arg (out) ``, ```diff fenced```, ``` fenced``` for runs, `>` quotes for
  sys/ask, `**Error:**`); filename `{agent}-{project}.md`.
- Prototype-only, never port: fake pids (`4000 + n·137`), randomised generation,
  `sample data` tag, "prototype" toasts on Adopt/Merge.

---

## 10. Structured transcript blocks — and the honesty boundary

`.blk` rows: 3-col grid (44 px relative timestamp · 16 px glyph · content), even rows
striped. Timestamps are `+mm:ss` since session start, tabular. Block types:

| Type | Glyph | Styling |
|---|---|---|
| user | `›` | **amber** glyph + `you` label; medium weight |
| think | `∴` | `dim`, italic |
| tool | `▸` | `info` chip with name, arg, dim output |
| say | `◆` | glyph in `--c`; the agent's summary voice |
| sys | `·` | `mute` 11.5 |
| err | `✕` | `err` |
| diff | `±` | framed box: header (file, +n −n) + line grid (34 px num, sign, code) with 11 % tint per sign |
| run | `▣` | framed box: header (cmd + `exit 0`/`exit 1` badge) + output pre |
| ask | `?` | 1 px `wait` border, 9 % tint; question + Approve/Deny; answered: collapsed one-liner ("Approved: …") |

**Honesty boundary for the port.** The block grammar is a *simulated* transcript. A
real UCAL pane is a raw VT100 stream, and UCAL's standing rule is **never read
terminal content** — which forbids:

- parsing output into blocks (user/think/tool/diff/run) — do not promise this;
- detecting an agent's approval prompt and rendering Approve/Deny buttons — approval
  stays "type into the PTY yourself";
- computing Files changed / Tests-passed / Adopt-best (§7.2 stats) from output.

The port may keep: relative timestamps per line it *wrote itself* (launch sys lines,
status events), the status/event timeline in the inspector (real events), export of
the real scrollback, and Compare's **honest subset** (status, uptime, exit code,
worktree/branch — data UCAL owns) with the diff-based columns explicitly refused by
name in the UI.

---

## 11. Porting map (Rust, `ucal-app`)

| v2 surface | Port plan |
|---|---|
| Tokens, both themes | Replace `theme.rs` palette tables; IBM Plex Mono **if bundleable** — fallback stack otherwise (no font download at runtime) |
| Top bar + tabs | Replace rail navigation; chords `g s/c/a/h` join the existing handler. Port deviation: every page is a tab (nine) in a horizontally scrollable strip, so no overflow menu exists |
| Sidebar | Rebuild rail as projects→sessions list + agent quick-launch + honesty footer |
| Sessions grid | Live canvas moves inside the Sessions tab; layout switcher seg in the top bar; `lw` layout is new |
| Inspector | Built as designed, then **removed by product decision**: the details modal carries the content, the canvas gains the room (§10 refusals still stand) |
| Status bar | New 26 px bottom panel; shape-encoded status counts |
| Status vocabulary | Extend `status_badge` with shape variants (pulse/halo/hollow/diamond) |
| Compare | New view on UCAL-owned data only (§10 subset) |
| Agents view | Merge of existing Agents + Profiles pages with the registry table + TOML editor + checks list |
| History | Existing transcript export + history search, restyled with `.hrow`/`.prev`/mark |
| Blocks / ask / stats | Not portable — §10 boundary; UI copy states it by name |
| Broadcast bar | Exists (F-broadcast); restyle as the bar, add `Compare results` hand-off |
| Persistence | Port keeps SQLite; the layout/focus/theme keys map onto existing settings |

Known egui limitations to accept: no CSS `color-mix` (precompute blended colours);
no `<mark>` mid-text styling without rich-text (use a dim-search + accent-hit
composite or render the snippet as one styled run); no blinking-cursor or pulse
animations (replace with static shapes — the §4 shapes carry the meaning without
animation); native file-save already used for exports.
