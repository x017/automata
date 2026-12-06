# AI assistants (Puck)

**Puck** is an [MCP](https://modelcontextprotocol.io) server that lets an
AI assistant make games with AUTOMATA. It works with Claude Code, Cursor,
Codex, VS Code, Claude Desktop, or any MCP client.

With Puck, the assistant can:
- make a project and build its scenes
- write scripts that are checked against the engine's real API
- play the game headless with scripted input, and read what happened
- run your tests, and export the game

You don't need Oberon open for any of it.

Puck uses only the `oberon` command's JSON output (see
[Tools, JSON & headless runs](tools-and-json.md)), so anything it can do,
a script can do too. Its source is in
[`tools/puck`](https://github.com/x017/automata/tree/main/tools/puck).

## Setting it up

You need Oberon (for the `oberon` command) and Python 3.10 or newer.

```sh
pip install puck-mcp       # or run it straight away: uvx puck-mcp
puck-mcp --check           # shows what it found: oberon, the project, the docs
```

Then add it to your assistant as a **stdio** server. `puck-mcp
--client-config CLIENT` prints the snippet with your paths filled in.
**[Setting up Puck](puck-setup.md)** covers each client step by step:
Claude Code, Cursor, Codex, VS Code and Claude Desktop. For Claude Code,
it's one line:

```sh
claude mcp add puck -- puck-mcp --project .
```

| Option | Default | |
|---|---|---|
| `--project DIR` | the current folder | The folder Puck works in. It acts on the project there, or on a project folder directly inside it. `new_project` makes new ones inside it. |
| `--oberon PATH` | `$PUCK_OBERON`, then the `PATH` | The `oberon` program. |
| `--docs DIR` | found, else online | An engine checkout's `docs/` folder. Without one, Puck downloads the pages it needs and caches them in `~/.cache/puck`. |
| `--link FILE` | `$PUCK_LINK`, then Oberon's | The open editor's `link.json` (see [The open editor](#the-open-editor)). |
| `--client-config CLIENT` | | Print the setup snippet for `claude-code`, `cursor`, `vscode`, `codex` or `claude-desktop`, then exit. |

## What it can do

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

**Scenes.** The scene tools use [`oberon scene`](editor-link.md#without-the-editor-oberon-scene),
the editor link's calls applied to the file. So:
- The assistant changes scenes through the editor's own document, never
  by rewriting text.
- Every value is checked against the scene format, and a mistake names
  the field.
- Entities can be named by id or by name.
- `edit_scene` makes several changes in one go and saves only if all of
  them work.
- `component_schema` and `scene_kinds` tell the assistant what exists
  before it guesses.

**Scripts.** `write_script` checks a script before saving it:
- **Syntax:** nothing is written while there's a syntax error.
- **Names that aren't in the engine's API**, with close matches:
  `automata has no Sprite2D; did you mean Sprite?`.
- **Hook parameters:** `update(entity, ctx)`.
- **Members the entity doesn't have**, read from a hook's `entity`
  parameter: `Entity has no position; did you mean entity.transform.position?`.
- **Type errors** from your project's own basedpyright, when its `.venv`
  has it (`oberon new` installs it).

It can attach the script to an entity in the same call. `script_api` shows
the engine's classes and functions with their signatures and docs. They're
read from the engine your project uses, so they're never out of date.

**Running.** `run_game` plays a scene headless for a number of frames, with
input on chosen frames: hold, tap, press and release keys and buttons, or
move the mouse. It reports:
- whether a script raised, with the file, line and frame
- the log
- every entity's position, rotation, scale and attributes at the end

On a machine with a GPU, it also returns pictures of the frames you ask
for, which the assistant can look at. Without a GPU, the report says no
picture was taken and the run still counts. `run_tests` runs your
project's tests and `check_project` finds broken references. That way the
assistant checks its own work before telling you it's done.

**Resources and prompts.**
- **Resources:**
  - the docs: `automata://docs` and `automata://docs/{page}`
  - the scene schema: `automata://schema` and `automata://schema/{component}`
  - the Python API overview: `automata://api`
  - the current project: `automata://project`
- **Prompts** (starting points): `make_2d_platformer`, `make_3d_walk`,
  `make_top_down_shooter` and `fix_game`. Each one walks the assistant
  from an empty folder (or a broken game) to something checked and working.

## Safety

- Puck writes only inside its folder. Paths that leave it are refused:
  `..`, absolute paths elsewhere, and symlinks pointing out.
- `import_asset` copies in a file you name. A `.gltf` brings the `.bin`
  and textures next to it.
- Nothing is sent anywhere. The only network use is downloading
  documentation pages when Puck can't find them on disk.

## Versions

Puck checks `oberon --version --json` before doing anything. This Puck
speaks tool protocol **1**. If your Oberon reports a different one, Puck
refuses with a message saying which one to update.

## The open editor

The scene tools above work on files. The `editor_*` tools work on the
scene **open in Oberon**, while you watch. Each change shows up in the
editor straight away, and each is a normal undo step, so Ctrl+Z takes back
what the assistant did.

To let Puck in, turn on the [editor link](editor-link.md): in Oberon,
**Settings → AI Link**. The editor then writes `link.json` next to its
settings, with the port and a secret token, readable only by you. Puck
reads that file to find the editor, so there's nothing to copy or
configure. `editor_status` says whether Puck can reach an editor. If it
can't, it says why: the link is off, the editor has quit, or the token is
wrong.

| Tool | What it does |
|---|---|
| `editor_status` | Whether an editor is reachable, what it has open, and every call it takes. |
| `editor_scene_tree`, `editor_inspect` | The live scene and one entity's values. |
| `editor_select` | Selects entities, to show you what the assistant means. |
| `editor_add_entity`, `editor_edit_entity`, `editor_remove_entity` | Changes, one undo step each. |
| `editor_calls` | Any other [editor link call](editor-link.md#methods), in order: components, tiles, terrain, prefabs. It stops at the first one that fails. |
| `editor_undo` | Undo or redo, as Ctrl+Z and Ctrl+Y do. |
| `editor_save`, `editor_open_scene` | Save the scene, or open another. It won't open over unsaved changes unless told to discard them. |
| `editor_play` | Play, pause and stop, like the Play button. |
| `editor_console` | The console: script errors, `print()` output, warnings. |
| `editor_view` | A picture of the view (of the game, while it plays), after turning the camera if asked. |

While you work in Oberon, the assistant should use these tools rather
than the file tools. The file tools would change the file underneath the
open editor.

**Without a display.** `start_editor` runs Oberon without a window
([`oberon serve`](command-line.md#commands)) for the `editor_*` tools: on a
server, in CI, or when you just don't have the editor open. It gets its
own private `link.json`, so it doesn't get in the way of an editor you
open yourself. It stops when Puck stops, or with `stop_editor`. Without a
GPU, `editor_view` draws a wireframe. If an editor is already running,
`start_editor` uses that one instead, and Puck never stops an editor it
didn't start.
