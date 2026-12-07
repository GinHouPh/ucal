# `agents.toml` reference

The registry lives next to the store under the platform data directory
(`%LOCALAPPDATA%\ucal\agents.toml` on Windows, `~/.local/state/ucal/agents.toml`
on Linux/macOS). UCAL writes it atomically (write to `agents.toml.tmp`, rename)
and only after the full file round-trips through the parser — an unreadable
result is never written.

The file is read at startup. After editing it by hand, run **Reload the agent
registry from agents.toml** in the command palette (Ctrl+K). A file that fails
to parse is refused with the agent id and key named, and the previous registry
stays active.

## `[agents.<id>]` entries

| Key | Type | Default | Meaning |
|---|---|---|---|
| `name` | string | — (required) | Display name; empty names are refused. |
| `executable` | string | — (required) | Program on `PATH`; resolved at launch ("configured executable '…' was not found"). Line breaks refused. |
| `enabled` | bool | `true` | `false` removes the agent from the launchers without deleting it. |
| `args` | array of strings | `[]` | argv for every launch of this agent. |
| `version_check` | array of strings | none | argv run once to fill the card's VERSION row (e.g. `["--version"]`). |
| `waiting_for_input` | array of strings | `[]` | Output substrings that mark the session "needs you" (see `docs/adapters.md`). |
| `readonly_args` | array of strings | `[]` | argv appended when a read-only profile launches this agent. |
| `idle_after` | duration string | `"5s"` | How long without output maps Running → Idle (checklist F4-3). Accepts `250ms`, `5s`, `2m`; bare numbers are seconds. Invalid values are refused with the key named. |
| `env` | table of strings | `{}` | Environment variables set for every session of this agent (checklist F1-2). A profile variable of the same name wins. |
| `working_directory` | string | none | Replaces the project directory when it exists (checklist F1-2). A missing directory refuses the launch with the agent named. |

Example:

```toml
[agents.my-agent]
name = "My Agent"
executable = "my-agent"
args = ["--verbose"]
version_check = ["--version"]
waiting_for_input = ["Approve this action?", "Enter your choice:"]
idle_after = "10s"
env = { MY_AGENT_COLOR = "always" }
# working_directory = "C:/work/scratch"
readonly_args = ["--safe-mode"]
```

## `[profiles.<name>]` (team config only)

Profiles live in the SQLite store, managed in the UI. They travel between
machines through the team config export (same folder, `team-config.toml`),
which stamps `schema_version = 1`; imports of a missing or newer version are
refused before anything is applied, and applying asks for explicit trust
(every command is shown first).

## Validation

`id`, `name` and `executable` must be non-empty; `waiting_for_input` patterns
may not be blank; `idle_after` must parse; `env` names must be non-empty;
`working_directory` may not be blank. Load-time and editor-time validation is
the same code path, so anything the UI accepts, the file accepts, and the
other way around.
