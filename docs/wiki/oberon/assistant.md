# The Assistant

The **Assistant** tab (bottom dock, next to the Console) is a chat
panel that runs *your* agent command for you. Each message you Send
spawns the command once, in the project folder, writes the scene
preamble and the message to its stdin, and streams whatever it prints
back into the panel. Oberon stores no keys — the command's own login
is what the agent uses — and Puck comes attached as the agent's MCP
server, so the agent can read and change the scene through the
[editor link](editor-link.md).

```text
you: "make the cube spin"
        │  (Send / Enter)
        ▼
preamble: scene level.ron · 12 entities · 1 selected     ┐
             + your message                              │  stdin
claude -p   ◀── cwd = your project folder, Puck attached │
        │                                                ┘
        ├── stdout ──┐
        └── stderr ──┤  reader threads → the log, drawn every frame
                    ▼
[the reply, line by line; when it ends: "2 edits — Ctrl+Z"]
```

## Quick start

1. Open **Settings ▸ Assistant**. The **Presets** row fills Command
   and Arguments for a known CLI (`claude` or `codex`), and **Detect**
   takes the first one it finds on the PATH. Leave **Enabled** and
   **Attach Puck** on.
2. Optionally turn on **Settings ▸ AI Link** so the agent's
   `editor_*` tools can reach the open editor — see
   [what it can do](#what-the-agent-can-do-today) below.
3. Click the **Assistant** tab at the right end of the bottom dock,
   type a message, press **Enter** (or **Send**).

The log keeps the latest 500 lines; scroll with the wheel.

## Settings ▸ Assistant

| Setting | What it does |
| --- | --- |
| **Enabled** | The panel's master switch. Off means Send refuses politely. |
| **Attach Puck** | Spawn the agent with [Puck](puck.md) as its MCP server, wired for this run only — nothing is written to the project or to the CLI's own config. Needs `puck-mcp` (or `uvx`) on the PATH; when it isn't there, the panel says so and the turn runs without it. |
| **Command** | The program to run. Empty means the panel asks you first. Its working folder is always the project folder. |
| **Arguments** | Split on whitespace (no quote handling), passed to the command as-is. Your message goes to stdin, one line, after the preamble. |
| **Presets** | `claude` → `claude -p`; `codex` → `codex exec --skip-git-repo-check -`. **Detect** fills the first preset whose command is on the PATH. |

**Reset this page** puts everything back to its defaults (enabled,
attach on, no command, no arguments). The values live in your
`prefs.ron` like every other preference.

A turn is one-shot: Send starts the command, the panel streams its
output until the command exits, and only then does Send work again.
While a turn runs the same button reads **Stop** — press it to kill
the command and the panel notes `stopped`.

Turns stay in one conversation. The first Send tells Claude Code to
run under a session id of ours (`--session-id`) and every later turn
resumes it (`--resume`); Codex hands its `session id:` back on the
stderr header and the next turn continues with
`codex exec … resume <id> <text>`. The id lives with the panel, so
the thread survives closing and reopening the tab, and it is dropped
when the command or the project folder changes — or when a run
fails, since a failed run may have left nothing to resume. Any other
CLI runs one-shot, exactly as before.

## What the agent can do today

Every turn starts with a **scene preamble** Oberon builds from the
open document — scene name, entity count, the selection, and the
entity list (capped at 40 lines) — so the answer starts from what's
on screen, not a guess. With **Attach Puck** on, the spawned command
gets Puck as an MCP server for that run (Claude Code via
`--mcp-config`, Codex via `-c mcp_servers…` overrides, the same wiring
[Setting up Puck](puck-setup.md) documents by hand), which gives the
agent the project, scene, script, run and test tools plus the
`editor_*` tools that drive the open editor. When tools change the
scene through the link, the panel notes it when the turn ends:
`2 edits — Ctrl+Z`.

## Stopping, finding, copying

The toolbar above the log holds **Find** and **Copy**:

- **Find** opens a filter field. The log then shows only the lines
  containing what you type (case-insensitive), with a `3 of 17`
  count next to the field; press **Find** again — or clear the
  field — to bring the whole log back.
- **Copy** puts the lines currently shown — everything, or just the
  filtered ones — on the system clipboard, and the button says
  `Copied` for a moment.

The message field keeps your draft, and the log keeps the latest
500 lines; scroll with the wheel.

## Safety

- **Nothing runs until you press Send or Enter** — there is no
  background agent and no silent action.
- **One turn at a time.** A second Send while the command runs is a
  note, not a second process.
- **No keys in Oberon.** The command authenticates itself; the panel
  never sees or stores a token.
- **Puck attaches for the run only.** No `.mcp.json` or CLI config is
  written; turn **Attach Puck** off and the agent runs with just its
  own tools. Scene changes still go through the token-gated
  [editor link](editor-link.md) and land as normal undo steps.
- A failed spawn or a non-zero exit shows up as a note in the log
  (`can't start …`, `the command exited with …`), never as a crash.

## Troubleshooting

- **"no command set"** — fill in Settings ▸ Assistant, or press a
  preset / Detect.
- **"can't start `claude`: …"** — the command is not on the PATH
  Oberon sees, or the spelling is off.
- **"Puck isn't on the PATH"** — `pip install puck-mcp` (or install
  `uvx`); the turn still runs, without the agent's tools.
- **"no Puck preset for …"** — Attach Puck knows Claude Code and
  Codex; other CLIs need the wiring from
  [Setting up Puck](puck-setup.md) in their own config.
- **The reply arrives all at once at the end** — some CLIs buffer
  stdout when they are not attached to a terminal. One-shot modes
  (like `claude -p`) print when they finish; that is expected.
- **The turn seems stuck** — the command has not exited yet; the
  panel streams lines as they come. Press **Stop** to kill it.

## See also

- [AI assistants (Puck)](puck.md) — the MCP server that gets
  attached, and its `editor_*` tools.
- [Setting up Puck](puck-setup.md) — the same wiring by hand for
  every agent CLI.
- [The editor link](editor-link.md) — how tools reach the open
  editor, with consent.
- [Extensions](extensions.md) — adding your own tools for scripts and
  agents to call.
