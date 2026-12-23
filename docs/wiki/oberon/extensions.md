# Extensions

An **extension** adds tools to Oberon without touching Rust: a plain
Python file in your project's `extensions/` folder, declaring what it
offers. Today's extensions run from the terminal against the open
editor — tools and importers work now; menu items and panels are
declared too and get their buttons and docks when the editor host
lands.

```python
# extensions/level_tools.py
from automata import ext

@ext.tool("Scatter rocks", help="Ring cubes around the selection.")
def scatter(ctx: ext.Context, count: int = 8, spread: float = 3.0) -> None:
    """Place count cubes in a ring around every selected entity."""
    for entity in ctx.scene["entities"]:
        if entity["id"] in ctx.selection and "position" in entity:
            x, y, z = entity["position"]
            ctx.create(kind="Cube", position=(x + spread, y, z))
```

## Quick start

1. Turn on **Settings ▸ AI Link** (the editor link — see
   [the editor link](editor-link.md)) so the extension can reach the
   open editor. Every change it makes lands as a normal undo step.
2. Drop a `.py` file into `extensions/` in your project.
3. Look at it and run it:

```console
python -m automata.ext list
python -m automata.ext run scatter --ask
python -m automata.ext run scatter --set count=12
```

`list` needs no editor — it just reads the folder. `run` connects to
the open one, so keep the editor running.

## The four declarations

| Declaration | What it is | Status |
|---|---|---|
| `@ext.tool("Label")` | A runnable operation: `python -m automata.ext run name` | runs now |
| `@ext.importer("*.csv", name="CSV level")` | A file handler; its first parameter gets the path: `run import_csv levels/one.csv` | runs now |
| `@ext.menu("Level", "Import CSV…")` | A menu entry in the editor | declared; drawn when the editor host lands |
| `@ext.panel("Selection stats")` | A dockable panel returning a dict | declared; drawn when the editor host lands |

The first line of the function's docstring becomes its one-line help
(the `help=` argument overrides it). `list` shows everything the
folder declares, tagging the two that still need the editor host with
*needs the editor UI*.

## Running

```console
python -m automata.ext list [--dir FOLDER]
python -m automata.ext run NAME [VALUE ...] [--ask] [--set NAME=VALUE] [--dir FOLDER]
```

- **Values** fill the required parameters in order, right after the
  name (`run import_csv levels/one.csv`).
- **`--set`** sets any parameter by name and converts it to the
  parameter's type (`--set density=0.5`, `--set verbose=true`);
  repeatable.
- **`--ask`** prompts for every parameter that wasn't set, showing
  each default — hit Enter to keep it.

Exit codes follow the [command line](command-line.md) convention: 0
worked, 1 the run failed (no editor, unknown name, a broken extension
file), 2 bad usage.

## The context

Every runnable function receives `ctx` (name it that — first or last,
your call):

| Call | What it does |
|---|---|
| `ctx.scene` | The whole scene tree: `scene`, `dirty`, `playing`, `selected`, `entities` |
| `ctx.selection` | The selected entity ids |
| `ctx.entity(id)` | One entity's full data |
| `ctx.create(kind=…, name=…, position=…)` | Create an entity; returns its id |
| `ctx.edit(id, **fields)` | Merge-patch an entity |
| `ctx.delete(id)` / `ctx.select(ids)` | Delete / select entities |
| `ctx.save(path=None)` | Save the open scene |
| `ctx.project_root` | The project folder (with `build.ron`), for reading files |
| `ctx.log(...)` | Print a line: `[scatter] placed 8 cubes` |
| `ctx.call("method", …)` | Any [editor link](editor-link.md) method, raw |

Nothing here imports the engine: an extension runs in your project's
Python, talks JSON over the local link, and gets out.

## The example

[`examples/extensions/level_tools.py`](../../examples/extensions/level_tools.py)
declares all four kinds: a **scatter** tool (rings of cubes around the
selection), a **CSV importer** (`name,kind,x,y,z` rows, `#` comments),
the menu form of the importer, and a selection-stats panel. Try it:

```console
python -m automata.ext list --dir examples/extensions
python -m automata.ext run scatter --dir examples/extensions --ask
```

## Safety

The link is local-only, token-gated, and refuses web pages — the full
story is on [the editor link](editor-link.md) page. Because extension
calls go through the link, **Ctrl+Z** undoes what an extension did,
exactly like your own edits.
