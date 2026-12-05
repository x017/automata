# Puck

**Puck** is an [MCP](https://modelcontextprotocol.io) server for making games
with the [AUTOMATA](https://github.com/x017/automata) engine. It gives an AI
assistant (Claude Code, Cursor, Codex, VS Code, Claude Desktop, or any MCP
client) the tools to:
- make a project
- build its scenes
- write and check its scripts
- play it headless with scripted input and read what happened
- run its tests
- export it

Puck is Oberon's helper. It talks to the engine only through the `oberon`
command line's JSON output, so the two can be updated separately.

## Install

You need **Oberon** (the AUTOMATA editor, which brings the `oberon` command)
and Python 3.10 or newer.

```sh
pip install puck-mcp      # or run it without installing: uvx puck-mcp
puck-mcp --check          # finds oberon and the project, prints the setup as JSON
```

Then add it to your MCP client as a stdio server. It runs in the folder with
your game. For Claude Code:

```sh
claude mcp add puck -- puck-mcp
```

For clients configured with JSON (Cursor, Claude Desktop, VS Code):

```json
{ "mcpServers": { "puck": { "command": "puck-mcp", "args": ["--project", "/path/to/my-games"] } } }
```

Options:

| Option | Default | |
|---|---|---|
| `--project DIR` | the current folder | The folder Puck works in. It acts on the project there, or on a project folder directly inside it. |
| `--oberon PATH` | `$PUCK_OBERON`, then the PATH | The `oberon` program. |
| `--docs DIR` | found, else online | An engine checkout's `docs/` folder. Without one, Puck downloads the pages it needs from GitHub and caches them in `~/.cache/puck`. |
| `--link FILE` | `$PUCK_LINK`, then Oberon's | The running editor's `link.json`. |
| `--check` | | Print the setup and exit. |

## What the assistant gets

### Tools

| Group | Tools |
|---|---|
| Project | `project_info`, `new_project`, `list_files`, `read_file`, `import_asset` |
| Scenes | `new_scene`, `scene_tree`, `scene_kinds`, `component_schema`, `inspect_entity`, `add_entity`, `edit_entity`, `duplicate_entity`, `remove_entity`, `add_component`, `remove_component`, `paint_tiles`, `sculpt_terrain`, `instantiate_prefab`, `make_prefab`, `edit_scene` |
| Scripts | `script_api`, `write_script`, `check_script` |
| Checking | `check_project`, `run_tests` |
| Running | `run_game`, `screenshot` |
| Building | `export_game` |
| Docs | `docs_search`, `docs_read` |
| The open editor | `editor_status`, `start_editor`, `stop_editor`, `editor_scene_tree`, `editor_inspect`, `editor_select`, `editor_add_entity`, `editor_edit_entity`, `editor_remove_entity`, `editor_calls`, `editor_undo`, `editor_save`, `editor_open_scene`, `editor_play`, `editor_console`, `editor_view` |

- **Scene tools edit through the editor's own document model**, via
  `oberon scene`, so every value is checked, a mistake names the field
  (`transform.scale: expected an array of length 3`), and files stay valid.
  Entities are named by id or by name. `edit_scene` makes several changes
  at once, all or nothing.
- **`write_script`** checks a script before writing it:
  - syntax (nothing is written on a syntax error)
  - names that aren't in the engine's API (`at.Sprite2D`, with close matches)
  - hook parameters (`update(entity, ctx)`)
  - type errors from the project's own basedpyright, when its `.venv` has one
- **`run_game`** plays a scene headless with scripted input (hold, tap, press,
  release, move the mouse). It reports:
  - the first script error, with file, line and frame
  - the log
  - every entity's position, rotation, scale and attributes at the end
  - pictures of chosen frames, when the machine has a GPU
- **The `editor_*` tools drive a running Oberon**, live, over its editor
  link. Turn it on in Oberon (Settings → AI Link). Puck finds the editor
  through the `link.json` it writes (port and token). Every change is a
  normal undo step in the editor. `editor_play`, `editor_console` and
  `editor_view` play the game there, read its console and look at the
  view. With no editor open (or no display), `start_editor` runs
  `oberon serve`, the editor without a window, owned by Puck. The link
  client uses only the standard library.

### Resources

- `automata://docs` (the docs index) and `automata://docs/{page}` (one page)
- `automata://schema` and `automata://schema/{component}` (the scene format
  as JSON Schema)
- `automata://api` (the Python API overview)
- `automata://project` (the current project)

### Prompts

Starting points that walk the assistant from an empty folder to a checked,
working game:
- `make_2d_platformer`
- `make_3d_walk`
- `make_top_down_shooter`
- `fix_game`

## Safety

- Puck writes only inside its project folder. Paths that leave it (`..`,
  absolute paths elsewhere, symlinks pointing out) are refused.
- `import_asset` reads the file you name and copies it in.
- Nothing is sent anywhere. The one network use is downloading
  documentation pages when no local docs are found.

## Compatibility

The engine reports a tool-protocol number (`oberon --version --json`). This
Puck understands protocol **1** and refuses others, saying whether to update
Puck or Oberon.

## Development

```sh
pip install -e ".[test]"
pytest                       # the unit tests run anywhere
PUCK_OBERON=/path/to/oberon pytest   # plus the tests that drive the real engine
```

The integration tests drive Puck through a real MCP client: in-process and
over stdio. They need `oberon`, and a Python with the engine's `automata`
package. The editor tests start `oberon serve` and drive it. The link
client is also tested against a small fake server, so those tests run
anywhere.

Puck is a self-contained package. It lives in the engine's repository under
`tools/puck` for now, and can move to its own repository unchanged.

## License

MIT or Apache-2.0, at your option.
