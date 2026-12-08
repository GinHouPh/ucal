# Dogfooding notes

Findings from driving the real app (v0.6.6 build) through Windows UI
Automation — each entry says what was verified and what it changed.

## Verified working (2026-12-08)

- **Reload registry**: editing `agents.toml` while the app runs, then running
  the palette's "Reload the agent registry from agents.toml", brings the new
  agent into the sidebar, launch dialog and Agents page without a restart.
- **Shared-folder warning (B6)**: a second launch into the same folder raises
  "Share the folder?" with the exact copy and honours "Launch anyway".
- **Broadcast delivery**: the Overview broadcast panel sends to the running
  sessions and the activity feed records "Broadcast sent to 1 session(s)".
  An empty prompt is refused by name before anything reaches a PTY.
- **Stop/restart/relish**: stop → row reads `exited` (not `error`, per the
  0.6.6 fix), restart returns the session to `running`.
- **Palette**: filter-as-you-type, arrow/Enter selection, category tags; the
  launch entries open the dialog prefilled rather than launching blind.
- **Theme toggle**: verified in both directions; the stored preference
  survives an app restart.
- **Overview columns**: stack to a single column below 1050px of available
  width (the designed breakpoint) — at 1366×768 with the sidebar open the
  right column sits below the fold; collapsing the sidebar brings it back.

## Found and fixed

- Sidebar session rows announced "<title> session session" (the G2 label
  appended "session" to a title that already ended with it). Fixed to speak
  the title verbatim.

## Open observation: one-off theme flip

Across ~50 automation actions the theme flipped to light three times without
a scripted toggle. Every controlled step-by-step replay stayed dark; the app
code has exactly three user-facing toggle paths (icon button, Settings row,
palette entry), all requiring a real click. `ToggleSetting` now announces
itself on stderr (see `actions.rs`), so if it ever happens again — including
in daily human use — running `ucal-app.exe` from a console captures exactly
when and what toggled. An instrumented full session recorded zero
unintended toggles.

## Accessibility notes for future work

- egui `TextEdit` does not honour the UIA `ValuePattern.SetValue` request:
  screen-reader/automation clients can read but not set text fields.Typed
  input still works through the keyboard path. Worth an upstream check
  (egui/accesskit) — marking the field read-only to UIA is misleading.
- The Windows on-screen keyboard and IME candidates follow the system focus,
  which egui manages; the IME commit path is covered by the 0.6.5 fix.
