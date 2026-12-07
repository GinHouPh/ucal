# Adapter guide

How UCAL drives each supported CLI agent, and what an agent needs from
`agents.toml` (`docs/config.md` has the full key reference).

## What UCAL reads from an agent

UCAL never reads terminal content beyond what it already renders. Status
detection works on three signals only:

1. **Process liveness** — the PTY's child is running.
2. **`waiting_for_input` patterns** — substrings the agent prints when it
   wants a decision (approve a tool call, pick an option). A match flips the
   tile to "needs you"; leaving the pattern's context flips it back.
3. **Exit code** — a non-zero exit maps to Error (the code is still recorded
   and shown), zero to Exited.

Everything else (Idle after `idle_without_output`, progress percentages) is
derived, never parsed from agent-internal state.

## Bundled defaults

First run writes these five entries (all with `version_check =
["--version"]`); none is bundled — UCAL only registers the command:

| id | executable | Notes |
|---|---|---|
| `claude-code` | `claude` | Add waiting patterns yourself (e.g. `Approve this action?`, `Enter your choice:`) to catch the tool-approval prompt. |
| `codex` | `codex` | Same: add your approval-prompt patterns. |
| `gemini` | `gemini` | Same. |
| `aider` | `aider` | Usage reads aider's own chat history; launch behaviour is generic. |
| `opencode` | `opencode` | Usage reads OpenCode's storage (SQLite preferred, legacy JSON tree fallback). |

The defaults ship with `version_check` only — waiting patterns are
intentionally left to you, because prompt wording differs per install and a
wrong pattern only costs a wrong "needs you" badge, never behaviour.

Adding an agent is config-only: append an `[agents.<id>]` entry (or register
it in the UI, which writes the same file) and reload the registry from the
palette. The reload test (`a_palette_reload_rereads_the_registry_file`)
demonstrates exactly that flow: a hand-edited entry appears in the UI without
a restart, which is the evidence for the config-only agent count (checklist
MET-6).

## Read-only profiles

A profile marked read-only appends the adapter's `readonly_args` to the
launch and badges the tile READ-ONLY. Declare per adapter:

```toml
[agents.my-agent]
readonly_args = ["--safe-mode"]
```

Agents without `readonly_args` keep the flag advisory — the badge shows, the
launch is unchanged. Nothing is silently ignored.

## Waiting patterns that work

- Match **stable UI text**, not prose: the exact prompt line the agent prints
  when blocked ("Approve this action?"), never a paraphrase.
- Include **both** halves of a question when possible: the prompt and the
  choice line, so a resize or repaint that reflows the text still matches.
- Keep patterns short — they are matched against the visible screen text.
- A false positive costs a wrong "needs you" state and nothing else; the
  session stays interactive.

## What UCAL does not do per agent

- No agent is bundled, downloaded or updated by UCAL.
- No per-agent network calls (UCAL itself makes none; see the README).
- No shell interpolation: `executable` and `args` go to the PTY spawn as
  argv. Hostile strings survive verbatim (tested; see `SEC-5`/`SEC-6` in
  `docs/execution.md`).
