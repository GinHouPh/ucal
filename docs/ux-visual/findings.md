# Findings — audit summary

Capture: 1366x768 shots per page (dark, prototype engine) in `pages/<slug>/shots/`;
pixel measurements via `geom_audit.py` + targeted scans. Vision reads: live, agents,
overview, settings (compare read in the earlier pass). Vision claims were only kept
when a measurement confirmed them.

## live (Sessions tab)
- P1 sidebar session-row status dots clipped at the panel edge (dot sliver at x=260-261,
  panel edge 262; row rects measure 280px wide vs 262 available) — measured.
- P1 sidebar footer text flush against the left panel edge (`ui.add_space` in a vertical
  layout adds vertical, not horizontal, space) — measured + observed.
- P2 sidebar/inspector missing their 1px schema borders (fill runs straight into BG at
  x=262 / x=1066) — measured.
- P2 live controls strip duplicates the top-bar layout switcher ("Layout · 2-up" select
  next to the seg) and its gaps are uneven (observed).
- P2 empty state is a bare dim sentence; schema calls for the dotted empty-pane pattern
  with a primary "New session" and a ghost "Open an existing session" (code).
- P2 tile meta/`WORKSPACE`/`GRID2` labels at 9px, status-pill label 9.5px — below the
  schema's 11px (code).
- Status bar fully painted (fill rows 744-768, text rows to 767) — the "clipped status
  bar" repeatedly reported by the vision model is a capture artifact; not a finding.
- Excellent: tile headers align (two-line identity block), footers align, inspector kv
  rows right-align consistently.

## compare
- P1 cards render at content height (~164px) inside fixed 250px bands → ~86px dead gap
  between rows, and action buttons are not pinned to the card bottom (schema
  `.cbtns { margin-top: auto }`) — measured (PANEL runs 193-357 in a 250px band).
- P2 cards miss the schema's 2px agent-colour top border (code).
- P2 kv labels 11.5px vs schema 12px; chip labels 11px vs 11.5px (code).
- Excellent: chips wrap, refusal note is present and readable, cards even widths
  (~349px, 14px gap).

## agents (and by code inspection: projects, profiles, activity, overview, settings)
- P1 same sidebar dot clipping and footer flush (shared chrome).
- P2 inspector head touches the panel top (no top padding) and section labels sit 10px
  from the previous block vs the schema's 18px `.h3` margin (code).
- P2 sidebar sub-labels and micro-labels at 9-10px are at the legibility floor
  (observed); schema uses 11px for meta.
- Excellent: two-column card grid aligns across columns; amber/teal language coherent;
  tables and buttons share edges.

## settings
- P1 sidebar dots clipped (shared chrome).
- P2 "ALWAYS OFF" lock badge uses the accent amber like the ON locks — muddy semantics
  (schema uses accent for note badges; a neutral treatment would read better).
- P2 dim secondary copy at the legibility floor (observed; dark `dim` = 3.3:1 by
  design, documented in the schema).
- Excellent: cards share edges, toggles right-align to one column, on/off states clear.

## overview
- Vision claimed an "overlay drawer" truncating cards — **refuted by measurement**
  (content ends x=987, inspector starts x=1067). The only real note: a ~60-70px gap
  above the Session focus panel (v1 page internals; carried, not a v2 regression).

## Deferred / not audited
- Modals, palette, bell drop, toasts beyond code inspection; light theme beyond one
  capture; narrow-window reflow; drag interactions (covered by earlier work).
