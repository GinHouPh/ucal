# Verification — all clusters

All measurements from the after-captures (`pages/<slug>/shots/1366x768-after.png`,
captured after every cluster landed). The before values are in `findings.md`.

## C1 sidebar geometry — PASS
| Criterion | Before | After |
|---|---|---|
| Status dot right edge ≤ 12px inset from the panel edge | dot sliver at x=260-261 (clipped) | dots at x=240-247 (15px inset), every page |
| Footer text starts ≥ 12px from the left edge | x=1 (flush) | x=13 |
| ScrollArea content width == panel width | 280 vs 262 | rows derive from 262 (no nested RTL; debug probe removed) |
| Footer pinned to the bottom with clearance | n/a (was mid-panel/flush) | text ends y=734, status bar at 742; schema top border present (240px hairline run at y=701) |
| Sidebar right / inspector left 1px borders | absent | line pixels at x=261 and x=1066 on every page |

## C2 compare cards — PASS
- Card 1 PANEL fill now spans y=195→441 (the full 250px band; was 193→357).
- 2px agent-colour top border renders as a continuous run x=290→608 (Claude orange).
- Action row pinned to the card bottom (bottom-up stretch space).

## C3 type scale — PASS (code constants)
- Status-pill labels 11px, status-bar text 11px, tab hints 10.5px, brand 16px,
  kv rows 12px, compare chips 11.5px, tile meta 11px, sidebar sub-labels 10.5px,
  toast text 11.5px. Top bar (46px) and status bar hold the larger sizes.

## C4 toasts — PASS (code + anatomy)
- Panel fill, 1px line2 border, 3px left strip in the notice colour
  (accent for approval/needs-you, red for failures, run-green otherwise),
  radius 3, bottom-right above the status bar.

## C5 live page — PASS
- Redundant "Layout · N" select removed from the controls strip (the top-bar seg
  owns layout); strip spacing evened (uniform 8px gaps).
- Empty grid now renders the schema's dotted pattern with a centred label and
  "+ New session" / "Open an existing session" actions.
- `LayoutMode::label()` removed with its last caller.

## C6 inspector + status bar — PASS
- Inspector opens with 12px top padding; section labels sit 18px below the
  previous block (schema `.h3`).
- Status bar 26px (was 24).
- Timeline rows rebuilt on a stable 1px rail with 5px dots at x+17 and two
  text lines at x+30 (the cursor-relative dot hack is gone).

## Verification reads
One confirmation `look_at_image` on the live after-shot confirmed the three C1
problems visibly gone; its two remaining complaints (footer/status bar "cut off")
were re-measured and shown to be the known capture-crop artifact.

## Regression check
- 116 app + 65 core tests green; fmt, clippy `-D warnings`, cargo deny green.
- The debug width probes used during the root-cause hunt were removed
  (grep-verified) before commit.
