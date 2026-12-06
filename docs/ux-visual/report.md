# UX Visual Report — v2 interface spacing/size audit

Surfaces audited: 8 pages (live/Sessions, Compare, Agents, History, Overview,
Projects, Profiles, Settings) with the shared chrome on every capture. Method
adapted for a native egui app: screenshot harness + pixel measurement script
(`geom_audit.py`) instead of DOM audits; 5 vision reads for judgment; vision
claims kept only when a measurement confirmed them.

Findings: 3 P1 (sidebar dot clipping, sidebar footer flush, compare card dead
bands), 9 P2 (missing borders, type-scale drift, v1 toasts, live empty state,
redundant layout select, inspector rhythm, status-bar height), deferred 4 (P3
and out-of-scope items, listed in problems.md).

## Implemented (all verified, see verification/all-clusters.md)
- C1 sidebar geometry: the section header's nested right-to-left layout inflated
  the scroll content to 280px, clipping every status dot; rebuilt painter-only,
  footer restructured as a bordered fixed block below the list with a real
  12px gutter. Sidebar and inspector gained their schema hairline borders.
- C2 compare cards: cards fill their grid cell, the action row pins to the
  bottom, and each card carries the 2px agent-colour top border.
- C3 type scale: pill/sbar labels 11px, tab hints 10.5px, brand 16px, kv 12px,
  tile meta 11px, chips 11.5px.
- C4 toasts: schema anatomy (panel fill, 1px line2, 3px status-colour left edge).
- C5 live page: redundant layout select removed, strip spacing evened, schema
  empty-pane pattern (dot grid + New session / Open existing) implemented.
- C6 inspector + status bar: 12px top padding, 18px section rhythm, 26px status
  bar, timeline rows on a stable rail.

## Deferred (in problems.md)
"ALWAYS OFF" badge colour, dark `dim` 3.3:1 (documented schema compromise),
v1-page internals (Overview gap), narrow-window reflow and modal states.

## Excellent as is
Tile header alignment, inspector kv right-alignment, compare chip wrapping,
settings card/toggle column alignment, agent glyph system, coherent amber/teal
language across every surface.
