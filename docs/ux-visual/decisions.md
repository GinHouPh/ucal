# Proposals & Decisions — all clusters

Proposals A (minimal), B (restructure), C (convention) per cluster; then the scored
decision. Scoring lenses: usability (U), visual craft (V), engineering (E), 1-5.

## C1 sidebar geometry
- **A Minimal**: clamp row width (`available_width().min(244)`) and hand-pad the
  footer. Fixes symptoms; the 18px inflation survives and resurfaces in new rows. U3 V2 E5.
- **B Restructure**: rebuild `header` as a painter-only row (explicit x offsets, like
  the other rows) so no nested RTL layout exists; wrap the footer in a padded
  horizontal. Removes the root cause; all rows derive from true `available_width`. U5 V4 E4.
- **C Convention**: drop the section-header buttons (label-only headers, actions live
  in the overflow menu). Loses the + affordance the prototype specifies. U3 V3 E5.
- **Decision: B.** Only B removes the inflation at the root and keeps the schema's
  header buttons. Test: assert `available_width` inside the ScrollArea == panel width
  via a debug-only probe is not testable headless; instead assert dot x-offset math:
  rows draw dots at `right-16` with `right ≤ 262`, verified by pixel scan after the fix.

## C2 compare cards
- **A Minimal**: reduce the band height to content height (`allocate_ui` auto height).
  Rows become ragged; bottom buttons wander. U3 V2 E5.
- **B Restructure**: keep the grid band; make the card `Frame` fill the cell
  (`set_min_height(row_height)`) and pin the button row to the bottom with a stretch
  space; add the 2px agent-colour top border while touching the frame. U5 V5 E4.
- **C Convention**: replace cards with a comparison table (rows = sessions). Loses the
  prototype's card pattern and the room for the refusal note per card. U3 V3 E3.
- **Decision: B.** Matches the schema's flex-column card exactly and fixes both the
  dead band and the missing identity border in one edit.

## C3 type scale
- **A Minimal**: bump only the worst offenders (pill 9.5→10.5, sbar 9.5→10.5). U3 V3 E5.
- **B Restructure**: align every drifted size to the schema in one pass: pill 11,
  sbar 11, tab hints 10.5, brand 16, kv 12, chipsel 11.5, tile meta 11, h1 16.
  Height budget: top bar 46px holds 16px brand + 30px tabs ✓; sbar 26px holds 11px ✓.
  U4 V5 E4.
- **C Convention**: introduce named text-style tokens (META, LABEL, BODY…) and replace
  call sites gradually. Right long-term, but a partial sweep now adds churn without
  finishing. U3 V4 E2.
- **Decision: B now, with C's token names added for the sizes I touch** (new fns
  `meta(size)`/`label(size)` are just mono/sans aliases — skip; keep concrete FontIds).

## C4 toasts
- **A Minimal**: change fill/line colours only. U3 V3 E5.
- **B Restructure**: restructure to schema anatomy: panel fill, 1px line2, 3px left
  border in the notice colour, radius 3, keep click-to-session. U4 V5 E4.
- **C Convention**: move toasts to the bottom-right above the sbar (schema position).
  Already effectively there. Merge into B.
- **Decision: B** (including the schema position check — bottom-right, above sbar).

## C5 live page
- **A Minimal**: only remove the redundant layout select. U3 V2 E5.
- **B Restructure**: remove the layout select; even out strip spacing; rebuild the
  empty state with the dotted pattern + primary/ghost buttons per schema. U5 V4 E4.
- **C Convention**: drop the controls strip entirely (top bar holds launch via
  palette/Alt+N). Loses the project readout and one-click launch. U2 V3 E4.
- **Decision: B.**

## C6 inspector + sbar rhythm
- **A Minimal**: add top padding only. U3 V3 E5.
- **B Restructure**: 12px top padding; `section()` top margin 18px (schema `.h3`);
  status bar 26px; also fix the timeline dot placement to a stable x (12px inset) —
  the current `ui.cursor()`-based dot is fragile. U4 V5 E4.
- **C Convention**: collapse the inspector into the details modal. Removes a schema
  surface. U1 V1 E3.
- **Decision: B.**
