# Big Worlds: Streaming

A world too big to keep in memory at once is split into a grid of square
**cells**, each one an ordinary scene file. Only the cells near the
player are loaded. As the player moves, cells ahead load on a background
thread and cells behind are unloaded, so the game doesn't stall while it
reads files. Terrains in neighbouring cells join up with no seams. Far
cells show as cheap baked **stand-ins**, so hills and buildings stay on
the skyline. What the player changes in a cell (a crate destroyed, a door
opened) is remembered when the cell unloads, and it can go in the save
game.

Every cell keeps its normal world position. The world doesn't move
around the player, which keeps physics, scripts and saves simple. That
works well for worlds a few kilometres across.

## The files

```text
mygame/
  main.ron                 # the player, the camera, the sky, and a World Streamer
  land.world.ron           # the grid
  land/
    0_0.cell.ron           # cell (0, 0): a normal scene file
    1_0.cell.ron
    0_0.far.obj, .far.mtl  # its baked stand-in (made by `automata-cli world bake`)
```

`land.world.ron` lists the cells and how far to load:

```ron
(
    version: 1,
    cell_size: 128.0,       // metres along each side
    load_distance: 0.0,     // 0: 1.25 cells from the focus
    unload_distance: 0.0,   // 0: half a cell past load_distance (no flicker at an edge)
    far_distance: 1000.0,   // stand-ins show up to this far (0: no stand-ins)
    spawn_budget_ms: 2.0,   // time per frame for placing a cell's entities
    folder: "",             // "": the file's name without .world.ron
    cells: [(0, 0), (1, 0), (0, 1)],
)
```

Cell `(x, z)` covers `x * cell_size` to `(x + 1) * cell_size` along X,
and the same along Z. Entities in a cell file are at their world
positions. A cell can be missing from the grid (sea, or a hole in the
map); a cell can't be listed twice.

## Making a world in Oberon

Open the main scene (save it first, so the world's files have a folder)
and pick the **World** tab in the right dock. **Make a World** writes
`<scene>.world.ron` next to the scene and adds a **World** entity with a
World Streamer pointing at it.

![The World tab](../../assets/oberon/world.png)

The tab shows the grid around your cells, X across and Z down:

| Square | Meaning |
|---|---|
| Light | An open cell: its entities are in the scene now |
| Grey | A cell on the grid, closed |
| Outline | No cell yet |
| Yellow dot | A closed cell with changes that aren't saved yet |
| Red ring | Where the scene view is looking |

- **Click an empty square** to add a cell, **with ground** (a flat
  terrain the size of the cell, its edges already matching the
  neighbours') or **empty**.
- **Click a cell** to open it, click again to close it. Right-click for
  **Open with Neighbours**, **Look at It** and **Take Off the Grid** (its
  file stays on disk).
- **Open Around View** opens the cell the scene view looks at and the
  eight around it; **Close All** closes them all.

Open cells sit side by side in the scene, outlined in blue with their
coordinates, so you edit them as one place: move things, use prefabs and
the prefab brush, and sculpt and paint terrain right across a cell edge.
A terrain brush reaches every flat terrain under it and joins their
edges as you go, so no seam opens.

**Which cell owns what.** Everything belongs to the main scene or to one
cell, and the Inspector says which (*In world cell (2, 0)*), with
**Move to Main Scene** / **Move Into World** buttons. The main scene
keeps what must always be there: the player, the camera, the sky, the
World entity. Something you drag into another open cell moves to it; one
dragged into a closed cell or a square with no cell moves there when you
save (the cell is added and opened). New things go into the open cell
under them, or the main scene if there's none.

**Saving.** Ctrl+S writes the main scene without the cells, the world
file, and only the cells that changed. Closing a cell with changes keeps
them (the yellow dot) until you save. Opening, closing and adding cells
are undo steps. **Play** plays the world as it is in the editor, saved or
not. Autosave keeps the open cells inside its one file.

The **Streaming** rows set how near cells load (*Auto* is 1¼ cells), how
far stand-ins show, and how much of each frame goes on placing a
loading cell's things; the cell size can change only while the grid is
empty. **Bake Changed** saves and bakes the stand-ins of cells changed
since their last bake; **Bake All** bakes every one again.

`automata-cli check` reads the start scene's world too: the world file
and every cell must load and be inside the project (and not excluded
from the export), the cells' entities are checked like the scene's
(missing scripts, models, sounds…), and cells with no file or no
stand-in get a warning.

## Making a world in Python

```python
import os
import automata as at

world = at.WorldFile(cell_size=64.0, cells=[(x, z) for x in range(4) for z in range(4)])
world.save("land.world.ron")
os.makedirs("land", exist_ok=True)            # Scene.save doesn't make folders
for (x, z) in world.cells:
    cx, _, cz = world.cell_centre((x, z))
    ground = at.Entity(f"Ground {x} {z}").add(at.Transform(position=(cx, 0.0, cz)))
    ground.add(at.Terrain(size=64.0, resolution=33).shape(lambda u, v: 3.0 * u))
    at.Scene().add(ground).save(world.cell_scene("land.world.ron", (x, z)))

at.bake_world("land.world.ron")               # the far stand-ins

main = at.Scene()
main.add(at.Entity("Player").add(at.Transform(position=(32.0, 2.0, 32.0))))
main.add(at.Entity("World").add(at.WorldStreamer("land.world.ron", focus="Player")))
main.save("main.ron")
at.run_scene("main.ron")
```

**`at.WorldStreamer(file, focus="")`** goes on one entity of the main
scene. Cells load around the entity named `focus`. With no `focus` they
load around what's on screen: a playing cutscene's camera, otherwise the
scene's first camera.

## Seamless terrain

When a cell comes in, its terrain's edges are matched to the terrains of
the cells already loaded beside it: the heights, the slopes (so the
lighting has no crease), and the four paint layers. Put one terrain per
cell, centred in it, the size of the cell, not rotated or scaled, and the
edges meet.

## Far stand-ins

`automata-cli world bake land.world.ron` (or `at.bake_world(path)`) writes a
simple stand-in for every cell: the terrain at low detail, coloured by
its paint, and the cell's meshes merged and simplified. Stand-ins are
flat-coloured and have no colliders. A cell whose stand-in is newer than
its scene file is skipped; `--force` (`force=True`) bakes everything.
The command lists problems (a cell file missing or broken) and exits
with an error if there are any.

Cells further than `load_distance` but within `far_distance` show their
stand-in. When a cell is loaded its stand-in hides.

## What the player changed

When a cell unloads, the streamer notes, per entity: whether it was
destroyed, and its position, attributes and whether it's hidden if they
changed. When the cell loads again, those changes come back. This memory
is kept for the whole run, and goes in the save game:

```python
def update(entity, ctx):
    if ctx.input.just_pressed("f5"):
        ctx.world.save()            # into ctx.save["world"] next frame (written to disk then)

def start(entity, ctx):
    if not ctx.world.load():        # False: the save has no world in it
        ctx.world.forget()          # a new game: every cell as its file has it
```

Entities are matched by name within their cell, so give the entities a
player can change unique names. Entities a script spawns aren't part of
any cell and aren't streamed.

## Scripts: `ctx.world`

| Member | Meaning |
|---|---|
| `ctx.world.active` | Whether a world is streaming |
| `ctx.world.file`, `ctx.world.cell_size` | The world file, and a cell's side in metres |
| `ctx.world.loaded` | The cells in now, as `(x, z)` |
| `ctx.world.just_loaded`, `ctx.world.just_unloaded` | Cells that came in, or went, since the last frame |
| `ctx.world.ready` | Every cell near the focus is in (wait for this before dropping the player in) |
| `ctx.world.pending` | Cells being read or placed |
| `ctx.world.stand_ins` | Far cells showing stand-ins |
| `ctx.world.focus` | Where cells load around |
| `ctx.world.cell_at(point)`, `ctx.world.is_loaded(cell)` | Which cell a point is in; whether a cell is in |
| `ctx.world.focus_on(target)` | Load around an entity, an `(x, y, z)` point, or (`None`) the streamer's own focus. Use it to load a place before the camera cuts there |
| `ctx.world.save(key="world")` | Put every world's memory in `ctx.save[key]` next frame |
| `ctx.world.load(key="world")` | Put back the memory from `ctx.save[key]`; `False` if there is none |
| `ctx.world.forget()` | Forget every change (a new game) |

`at.Game` update callbacks get the same view as `ctx.world`, with
`request_save()` (and `memory()` the next frame, a dict of world file to
text) instead of `save`, and `load(memory)` taking that dict.

Oberon's Play mode streams too: cells come and go around the focus, and
their entities' scripts run while they're loaded. (Editing a world in
Oberon is coming in its World view.)

## How smooth it is

Reading a cell file happens on a background thread. Placing its entities
in the scene is spread over frames, at most `spawn_budget_ms` per frame,
and at most two cells load at once, nearest first. The streaming bench
flies across a world at 60 m/s and compares the frame times with standing
still (see [Performance](performance.md#streaming-a-big-world)).

## See also

- [Terrain](../oberon/terrain.md) for sculpting and painting (across cells too)
- [Scene Files](scene-files.md) for the cell file format
- [Performance](performance.md) for the bench
- [Bigger Games](bigger-games.md) for The Old Road, a game across a streamed world
