# Tools, JSON & headless runs

Scripts, CI jobs and AI assistants can use AUTOMATA without opening a
window and without parsing text meant for people. The commands below
answer in JSON, describe the scene format as JSON Schema, and play a scene
headless with scripted input and a report of what happened.

```console
oberon --version --json                     # which tool protocol this speaks
oberon schema point_light                   # what a component's fields are
automata-cli check --json                   # is the project sound?
oberon run --frames 600 --input moves.json --report out.json
oberon test --json                          # did the tests pass?
oberon export --json --target linux         # did the build work?
```

`automata-cli` has the same `--version --json`, `schema` and `--json`
switches (`check`, `build`), so a machine without Oberon can do everything
except `run` and `test`. Those need the project's Python.

## The protocol version

Every JSON answer has a `"protocol"` number, and `--version --json` prints
it with the tool's name, version and build (`built`: when its engine code
was committed, in Unix seconds; `source`: a hash of the engine sources):

```json
{"name": "oberon", "version": "0.1.1", "protocol": 1, "built": 1797103495, "source": "ce47aabdb628ec92"}
```

Plain `--version` prints only the name and version (`oberon 0.1.1`), for
scripts that read it.

The number changes only when a field is removed or changes its meaning. New
fields can appear at any time, so ignore the ones you don't know.

## Exit codes and streams

- With `--json`, stdout holds exactly one JSON value. Everything meant for
  people, including the game's own prints, goes to stderr.
- The exit code still means success (0) or failure (1), as on the
  [command line](command-line.md), so you can check it without reading the
  JSON.
- Bad usage, like an unknown option, exits with 2 and a message on stderr.

## The scene schema

`oberon schema` (or `automata-cli schema`) prints a JSON Schema
(draft 2020-12) for scene files. It covers every component and field, with
its type, default and description, plus a range where the engine has one.
It is made from the engine's own types, so it always matches the Oberon you
have.

```console
oberon schema --list            # the component names, one per line
oberon schema rigid_body        # one component
oberon schema > scene.json      # all of them
```

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "AUTOMATA component point_light",
  "x-component": "point_light",
  "default": {"color": [1.0, 0.85, 0.65], "intensity": 3.0, "range": 0.0, "radius": 0.05, "shadows": true},
  "$ref": "#/$defs/PointLight",
  "$defs": {"PointLight": {"type": "object", "properties": {
    "color": {"description": "Light color (linear RGB, 0..1).", "type": "array",
              "items": {"type": "number", "minimum": 0, "maximum": 1}, "minItems": 3, "maxItems": 3}
  }}}
}
```

Some things to know:
- Fields can be left out of a scene file. The value then comes from the
  component's `default`. A `required` list names the few fields that have no
  default of their own.
- Objects have `"additionalProperties": false`, so a misspelt field is an
  error, just as it is when the engine loads the scene.
- An enum is a `oneOf`: a plain string for a simple variant (`"Dynamic"`),
  or an object with one key for a variant that carries data
  (`{"Sphere": {"radius": 0.5}}`).
- `x-protocol`, `x-engine-version` and `x-scene-version` say which engine
  and scene format the schema was made from.

## Checking a project

`automata-cli check --json` (or `oberon export check --json`) validates
`build.ron` and every scene it starts:

```json
{
  "protocol": 1, "ok": false, "project": "/home/me/mygame", "name": "My Game",
  "errors": 1, "warnings": 0,
  "problems": [
    {"level": "error", "text": "Door: script scripts/door.py not found",
     "file": "level.ron", "entity": "Door"}
  ]
}
```

`file` (relative to the project) and `entity` are there when a problem
belongs to one. With errors, the command exits 1.

## Headless runs with a report

```console
oberon run level.ron --frames 600 --input moves.json --report out.json --screenshot end.png
```

This plays the scene for 600 frames at a fixed 1/60 s step, with no window.
It presses the keys in `moves.json` on the frames they name, and writes
`out.json`. `--input`, `--report`, `--screenshot` and `--json` all imply
`--headless`, and they need `--frames`. `--json` prints the report on stdout
instead of writing a file. `--size 1280x720` sets the screenshot size, which
is also what `ctx.screen.size` reports.

### The input file

The input file is a JSON list of events, or `{"events": [...]}`. Frames
count from 1, and each event does exactly one thing:

```json
[
  {"frame": 1,   "hold": "d", "frames": 60},
  {"frame": 70,  "tap": "space"},
  {"frame": 80,  "down": "mouse_left"},
  {"frame": 85,  "up": "mouse_left"},
  {"frame": 90,  "move": [640, 360]},
  {"frame": 120, "screenshot": "shots/jump.png"}
]
```

| Event | What it does |
|---|---|
| `"down": KEY` / `"up": KEY` | Presses or releases a key or mouse button. |
| `"tap": KEY` | Presses it on that frame and releases it on the next. |
| `"hold": KEY, "frames": N` | Presses it for N frames. |
| `"move": [x, y]` | Puts the mouse cursor there, in pixels from the top left. |
| `"screenshot": PATH` | Saves that frame as a PNG, relative to the input file. |

Keys use the names scripts use: `"w"`, `"space"`, `"shift_left"`,
`"arrow_up"`, `"f1"`. Mouse buttons are `"mouse_left"`, `"mouse_right"` and
`"mouse_middle"`. A script reads them with `ctx.input.pressed("w")` or
`ctx.input.mouse_pressed("left")`. A misspelt key stops the command before the
first frame, naming the event's frame and the key.

### The report

```json
{
  "protocol": 1, "ok": true, "scene": "/home/me/mygame/level.ron",
  "frames": 600, "frames_asked": 600, "seconds": 10.0, "ended": "frames",
  "error": null,
  "log": [{"stream": "stdout", "level": "info", "text": "door opened"}],
  "log_truncated": false,
  "entities_frame": 600,
  "entities": {
    "Wanderer": {"id": 12, "position": [0.0, 0.0, 2.0], "rotation": [0.0, 0.0, 0.0, 1.0],
                 "scale": [1.0, 1.0, 1.0], "visible": true,
                 "script": "scripts/wanderer.py", "attributes": {"health": 100}}
  },
  "screenshots": [{"frame": 600, "path": "/home/me/mygame/end.png", "ok": true}]
}
```

| Field | What it holds |
|---|---|
| `ok` | `false` when a script raised an error (the command then exits 1). |
| `ended` | `"frames"` if every frame ran, `"quit"` if the game called `ctx.quit()`, `"error"` if a script failed. |
| `error` | The first script error: `type`, `message`, `file` and `line` in the project's code, the `frame` it happened on, and the full `traceback`. |
| `log` | What the game printed and logged, line by line, up to 2000 lines. `log_truncated` says if there was more. |
| `entities` | Every named entity's transform, whether it's visible, its script and its attributes, as of frame `entities_frame`. Rotations are quaternions (x, y, z, w). |
| `screenshots` | One entry per picture asked for. A picture that couldn't be taken has `"ok": false` and an `error`. |

Screenshots need a GPU. Without one, each picture's `error` says
`no GPU for screenshots`, but the run still passes, so the same command
works on a CI runner with no GPU and on a desktop.

### From Python

The same run is available to tests as `automata.headless.run_report`:

```python
from automata.headless import run_report

report = run_report("level.ron", frames=120, input=[{"frame": 1, "hold": "w", "frames": 60}])
assert report["ok"], report["error"]
assert report["entities"]["Wanderer"]["position"][2] < 5
```

## Test results

`oberon test --json` runs `tests/` as usual and prints one object when it's
done:

```json
{
  "protocol": 1, "ok": false, "runner": "pytest", "exit_code": 1,
  "passed": 2, "failed": 1, "skipped": 0,
  "tests": [
    {"id": "tests/test_door.py::test_opens", "outcome": "passed", "seconds": 0.21},
    {"id": "tests/test_door.py::test_locks", "outcome": "failed", "seconds": 0.05,
     "message": "assert door.locked ..."}
  ]
}
```

`runner` is `"pytest"` when the project has pytest, and `"oberon"` for
Oberon's own small runner, which skips tests that need pytest fixtures.
`failed` counts errors too, such as a test file that doesn't import.
`message` is the end of the failure text, at most 4000 characters.

## Build results

`oberon export --json` (or `automata-cli build --json`) reports each
target. Paths are absolute, `problems` holds warnings and errors (shaped
like `check`'s), and `log` holds the progress lines:

```json
{
  "protocol": 1, "ok": false, "project": "/home/me/mygame", "name": "My Game",
  "builds": [
    {"target": "linux", "ok": true, "folder": "/home/me/mygame/build/linux/My Game",
     "executable": "/home/me/mygame/build/linux/My Game/My Game",
     "archive": "/home/me/mygame/build/My Game-0.1.0-linux-x86_64.tar.gz"},
    {"target": "web", "ok": false, "error": "no Web template installed in ..."}
  ],
  "problems": [],
  "log": ["..."]
}
```

## Changing scene files

`oberon scene FILE` changes a scene file with the editor link's calls,
without opening the editor: `entity.create`, `entity.edit`, `component.add`,
`tiles.paint`, `terrain.sculpt`, `prefab.instantiate` and the rest. They go
through the editor's own document, so every value is checked, a mistake
names the field, and the file stays valid. A list of calls is all or
nothing. See
[Without the editor](editor-link.md#without-the-editor-oberon-scene).

## Working in the open editor

Everything above works on files, without Oberon open. To change the scene
that's open in Oberon while you watch, and see its view, use the
[editor link](editor-link.md): a local WebSocket that speaks JSON-RPC,
switched on in **Settings → AI Link**.

## For language models

The documentation site has an
[`llms.txt`](https://raw.githubusercontent.com/x017/automata/main/docs/site/llms.txt)
index and an
[`llms-full.txt`](https://raw.githubusercontent.com/x017/automata/main/docs/site/llms-full.txt)
with the text of every page, so an assistant can read the whole manual in
one go. `scripts/build_site.py` writes both with the rest of the site.

For assistants that speak MCP (Claude Code, Cursor, Codex, VS Code, Claude
Desktop), [Puck](puck.md) wraps everything on this page as tools.
