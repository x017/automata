# Setting up Puck

This page shows how to add [Puck](puck.md), the MCP server for AUTOMATA, to
Claude Code, Cursor, Codex, VS Code or Claude Desktop. Any other MCP client
works too: Puck is a plain **stdio** server.

## 1. Install

You need Oberon (for the `oberon` program) and Python 3.10 or newer.

```sh
pip install puck-mcp          # or don't install it: every client below can run "uvx puck-mcp"
puck-mcp --check              # shows what it found: oberon, the project, the docs
```

If you work from an engine checkout instead, use `pip install ./tools/puck`.

`--check` prints JSON. Look at `engine`: if it's an error, Puck can't find
`oberon`. In that case, add `--oberon /path/to/oberon` to the commands below,
or set `PUCK_OBERON`.

## 2. Let Puck write your snippet

```sh
cd ~/games/my-game
puck-mcp --client-config cursor     # or claude-code, vscode, codex, claude-desktop
```

This prints the snippet for that client with this computer's paths filled in,
and says where it goes. The sections below show the same thing by hand.

Every snippet passes `--project`, the folder Puck works in. That folder is
either your game's folder or the folder your games go in. Puck never writes
outside it.

## Claude Code

```sh
cd ~/games/my-game
claude mcp add puck -- puck-mcp --project .
```

- Add `--scope project` to save it in `.mcp.json`, so everyone who clones
  the game gets it. Add `--scope user` to have it in every folder.
- Add `-e PUCK_OBERON=/path/to/oberon` before the `--` when `oberon` isn't
  on the PATH.
- Type `/mcp` in Claude Code to see Puck and its tools.
- Long headless runs can go past the default tool timeout. If one is cut off,
  start Claude Code with `MCP_TOOL_TIMEOUT=600000` (in milliseconds).

## Cursor

Put this in `.cursor/mcp.json` in the game's folder, or in
`~/.cursor/mcp.json` to use it for every project:

```json
{
  "mcpServers": {
    "puck": {
      "command": "puck-mcp",
      "args": ["--project", "/home/me/games/my-game"],
      "env": { "PUCK_OBERON": "/path/to/oberon" }
    }
  }
}
```

Leave out `env` when `oberon` is on the PATH. Then open **Cursor Settings**,
find the MCP section, check that Puck is listed with its tools, and turn it on. The agent in chat
uses it from then on.

## VS Code

Put this in `.vscode/mcp.json` in the game's folder. You can also run
**MCP: Add Server** from the Command Palette.

```json
{
  "servers": {
    "puck": {
      "type": "stdio",
      "command": "puck-mcp",
      "args": ["--project", "${workspaceFolder}"]
    }
  }
}
```

Click **Start** above the server in the file. Then open Copilot Chat in
**Agent** mode and turn on Puck's tools in the tools picker. VS Code's top-level
key is `servers`, not `mcpServers`.

## Codex

```sh
codex mcp add puck -- puck-mcp --project /home/me/games/my-game
```

This writes the following to `~/.codex/config.toml`. You can also write it
there yourself:

```toml
[mcp_servers.puck]
command = "puck-mcp"
args = ["--project", "/home/me/games/my-game"]
startup_timeout_sec = 30
tool_timeout_sec = 600
```

- The command alone sets neither timeout. Add the last two lines by hand:
  Codex stops tools after 60 seconds by default, and a long headless run or a
  test suite can take longer.
- `env = { PUCK_OBERON = "/path/to/oberon" }` tells Codex where `oberon` is.
- `/mcp` in Codex shows the server. The Codex IDE extension and app read the
  same file.

## Claude Desktop

Open **Settings → Developer → Edit Config**. Add Puck to the file, merging it
with anything already there:

- macOS: `~/Library/Application Support/Claude/claude_desktop_config.json`
- Windows: `%APPDATA%\Claude\claude_desktop_config.json`

```json
{
  "mcpServers": {
    "puck": {
      "command": "/Users/me/.local/bin/puck-mcp",
      "args": ["--project", "/Users/me/games"]
    }
  }
}
```

Claude Desktop doesn't start programs with your shell's PATH. Use **full
paths**: find yours with `which puck-mcp` (or `where puck-mcp` on Windows).
The same goes for `uvx`, and for `--oberon` if you use it.

Restart Claude Desktop. Puck's tools then appear under the tools button in
the chat box.

## Try it

Ask: *"Make a small 2D platformer with a coin, and test that the player can
reach it."* The assistant should then:

1. make the project
2. build the level
3. write the scripts
4. play it headless with held keys
5. tell you the coin count it saw

Puck has three ready-made starting points: the **make_2d_platformer**,
**make_top_down_shooter** and **make_3d_walk** prompts. In most clients you
find them by typing `/`.

The same three games are built over MCP on every change to the engine, by a
scripted client in the test suite (`tools/puck/tests/test_tasks.py`). So if
the assistant gets stuck, the tools themselves are working, and it's worth
showing it what the tool said.

## When something's wrong

| What you see | What to do |
|---|---|
| The client lists no Puck, or "failed to start" | Run the same command in a terminal. `puck-mcp --check` should print JSON. If the program isn't found, use the full path. |
| `engine` in `--check` is an error | Pass `--oberon /path/to/oberon` or set `PUCK_OBERON`. On Windows, point it at `oberon.exe`. |
| "speaks protocol N" | Puck and Oberon are different versions. Update the one the message names. |
| Tool calls time out | Raise the client's tool timeout (see your client above). Long `run_game` calls and test suites can take minutes. |
| The `editor_*` tools say no editor is open | Open Oberon, or call `start_editor`. See [The open editor](puck.md#the-open-editor). |
| Puck wrote to the wrong folder | It never writes outside `--project`. Check that the path in your snippet is the one you mean. |
