# Problems — clusters

Ranked by severity × reach × centrality ÷ effort. Six clusters carried; the rest
deferred at the end.

## C1 — Sidebar geometry is broken by one layout pattern (P1, every page)
- Root cause: `rail.rs::header` nests a right-to-left `with_layout` inside a
  horizontal row; the nested ui inflates the ScrollArea's min content width by 18px
  (262 → 280), so every row allocates 280 and the status dots clip at the panel edge.
  The footer's left padding was attempted with `ui.add_space`, which in a vertical
  layout adds vertical space — the text stays flush left.
- Findings: live#dots, live#footer, agents#dots, settings#dots.
- Acceptance: status dot right edge ≤ 250px from the panel left (≥12px inset);
  footer text starts ≥12px from the left edge; `available_width` inside the
  ScrollArea equals the panel width (262).

## C2 — Compare cards: dead bands, no card identity border (P1)
- Root cause: cards are content-height inside fixed 250px bands; the schema stretches
  cards to the cell and pins the action row to the bottom; cards also miss the 2px
  agent-colour top border.
- Findings: compare#bands, compare#border.
- Acceptance: no gap between a card's painted bottom and its cell bottom; buttons
  bottom-aligned across cards in a row; 2px top border in the agent colour.

## C3 — Type scale drifts below the schema (P2, every surface)
- Root cause: ad-hoc sizes during implementation (9/9.5/11.5px) where the schema
  fixes 10.5 kbd / 11 meta+sbar+pill / 12 kv / 16 h1+brand.
- Findings: live#type, compare#kv, agents#micro.
- Acceptance: pill labels, status-bar text and tab hints ≥10.5px; kv rows 12px;
  brand 16px; tile meta 11px; measured via code constants.

## C4 — Toasts keep the v1 fill (P2)
- Root cause: `toasts.rs` was never restyled; schema says panel fill, 1px `line2`
  border, 3px left border in the status colour.
- Acceptance: toast background = PANEL, left border 3px in the notice's status
  colour, radius 3.

## C5 — Live page: empty state and control strip (P2)
- Root cause: the v1 empty message and control strip were kept verbatim; the schema's
  empty pane is a dotted background with a primary "New session" and a ghost "Open an
  existing session"; the layout select duplicates the top-bar seg.
- Acceptance: empty grid shows the dotted pattern + the two buttons; no layout select
  in the strip; strip gaps even.

## C6 — Inspector and status bar rhythm (P2)
- Root cause: inspector has no top padding, sections sit 10px apart (schema 18px),
  status bar is 24px (schema 26px).
- Acceptance: 12px top padding in the inspector; 18px above section labels; status
  bar 26px.

## Deferred
- "ALWAYS OFF" lock badge colour (P3; schema uses accent for note badges).
- Dark-theme `dim` at 3.3:1 (documented schema compromise; v1 carried the same note).
- v1-page internals (Overview's 60-70px gap above Session focus) — carried pages,
  out of the v2 re-base scope.
- Narrow-window reflow and modals — not reachable by the capture harness.
