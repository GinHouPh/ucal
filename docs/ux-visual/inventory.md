# UX Visual Inventory — UCAL v2 interface (egui desktop app)

Adapted audit: no DOM exists, so `layout-audit.js`/`geometry-audit.js` are replaced by a
pixel-measurement script over `shot.ps1` captures (`shot.ps1` crops the window's 8px
shadow margins on the right; all right-edge x values are therefore ~16px short and are
noted as capture artifacts where relevant).

## Surfaces (all captured with the prototype engine, dark theme, 1366x768 shot)

| Page (Page enum) | File | Notes |
|---|---|---|
| Live / Sessions tab (`Page::Live`) | `pages/live/shots/1366x768-main.png` | grid canvas, controls strip, sidebar+inspector+sbar visible |
| Compare (`Page::Compare`) | `pages/compare/...` | chips, cards, refusal note |
| Agents (`Page::Agents`) | `pages/agents/...` | v1 page re-skinned by palette |
| History (`Page::Activity`) | `pages/activity/...` | v1 activity page (History tab) |
| Overview | `pages/overview/...` | v1 page re-skinned |
| Projects | `pages/projects/...` | v1 page re-skinned |
| Profiles | `pages/profiles/...` | v1 page re-skinned |
| Settings | `pages/settings/...` | v1 page re-skinned |

Shared chrome on every capture: top bar (46px), sidebar (262px), inspector (300px),
status bar (24px). States not reachable by the shot harness (menus open, toasts, modals,
light theme beyond `UCAL_SHOT_LIGHT`) are judged from code + one light capture made
earlier (`artifacts/screens/v2_light.png`).

## Component groups and where they live

| Group | Code | Schema section |
|---|---|---|
| Top bar: brand, tabs, seg, icon buttons, palette trigger, overflow menu | `main.rs::top_bar`, `tab_button`, `icon_button*`, `palette_trigger` | v2 §5.1 |
| Sidebar: headers, project rows, session rows, agent rows, footer | `rail.rs` | v2 §5.2 |
| Inspector: head, kv rows, refusal note, timeline, buttons | `inspector.rs` | v2 §5.3 |
| Status bar | `inspector.rs::status_bar` | v2 §5.4 |
| Status vocabulary (dot shapes, pill) | `widgets.rs::status_dot`, `status_pill` | v2 §4 |
| Cards (compare, session, activity, agent) | `pages/compare.rs`, `cards.rs` | v2 §6.4 |
| Live tiles | `cards.rs::live_tile`, `pages/live.rs` | v2 §7.1 |
| Chips | `pages/compare.rs::chips` | v2 §6.3 |
| Buttons/inputs/tables (v1 pages) | `widgets.rs`, v1 pages | carried, re-skinned |
| Toasts | `toasts.rs` | v2 §6.5 |
| Modal shell | `modals.rs`, `theme::apply_style` | v2 §6.5 |

## Design system

Tokens: `theme.rs` `Palette` (one struct, dark+light), accessor fns per token; fonts
`F_SANS/F_SEMI/F_MONO` all IBM Plex Mono. No enforcement script beyond `theme.rs` unit
tests (contrast floors). Fixes land in `theme.rs`/`widgets.rs` first.
