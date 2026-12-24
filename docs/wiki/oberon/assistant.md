# The Assistant

The **Assistant** tab (bottom dock, next to the Console) is a chat
panel that runs *your* agent command for you. Each message you Send
spawns the command once, in the project folder, writes the message to
its stdin and streams whatever it prints back into the panel. Oberon
stores no keys — the command's own login is what the agent uses.

```text
you: "sketch a jump pad"
        │  (Send / Enter)
        ▼
claude -p   ◀── cwd = your project folder, message on stdin
        │
        ├── stdout ──┐
        └── stderr ──┤  reader threads → the log, drawn every frame
                    ▼
[the panel shows the reply, line by line; Send enables again on exit]
```

## Quick start

1. Open **Settings ▸ Assistant** and set **Command** to the agent you
   use (for example `claude`) and **Arguments** to its one-shot flag
   (for example `-p`). Leave **Enabled** on.
2. Optionally turn on **Settings ▸ AI Link** and set up
   [Puck](puck-setup.md) so the agent can reach the editor — see
   [what it can do](#what-the-agent-can-do-today) below.
3. Click the **Assistant** tab at the right end of the bottom dock,
   type a message, press **Enter** (or **Send**).

The log keeps the latest 500 lines; scroll with the wheel.

## Settings ▸ Assistant

| Setting | What it does |
| --- | --- |
| **Enabled** | The panel's master switch. Off means Send refuses politely. |
| **Command** | The program to run. Empty means the panel asks you first. Its working folder is always the project folder. |
| **Arguments** | Split on whitespace (no quote handling), passed to the command as-is. Your message goes to stdin, one line. |

**Reset this page** puts all three back to their defaults (enabled, no
command, no arguments). The values live in your `prefs.ron` like every
other preference.

A turn is one-shot: Send starts the command, the panel streams its
output until the command exits, and only then does Send work again.
While a turn runs the button reads `…`.

## What the agent can do today

Slice A gives the agent exactly what its own tools allow: the message
you send and whatever the command does by itself. To let it work on
your scene, run it with the [editor link](editor-link.md) on and
[Puck](puck.md) configured — then its `editor_*` tools can read the
scene, change files and press Play, with every change landing as a
normal undo step. Oberon does not (yet) inject the scene into the
message itself; that preamble, per-CLI presets and a visible "edits
landed" note are slice B, and session resume and Stop are slice C.

## Safety

- **Nothing runs until you press Send or Enter** — there is no
  background agent and no silent action.
- **One turn at a time.** A second Send while the command runs is a
  note, not a second process.
- **No keys in Oberon.** The command authenticates itself; the panel
  never sees or stores a token.
- A failed spawn or a non-zero exit shows up as a note in the log
  (`can't start …`, `the command exited with …`), never as a crash.

## Troubleshooting

- **"no command set"** — fill in Settings ▸ Assistant.
- **"can't start `claude`: …"** — the command is not on the PATH
  Oberon sees, or the spelling is off.
- **The reply arrives all at once at the end** — some CLIs buffer
  stdout when they are not attached to a terminal. One-shot modes
  (like `claude -p`) print when they finish; that is expected.
- **The turn seems stuck** — the command has not exited yet; the
  panel streams lines as they come. Slice C adds a Stop button.

## See also

- [AI assistants (Puck)](puck.md) — the MCP server the agent attaches
  to, and its `editor_*` tools.
- [Setting up Puck](puck-setup.md) — the one-liner per agent CLI.
- [The editor link](editor-link.md) — how tools reach the open
  editor, with consent.
- [Extensions](extensions.md) — adding your own tools for scripts and
  agents to call.
