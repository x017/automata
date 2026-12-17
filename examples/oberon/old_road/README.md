# The Old Road

A small **third-person game across a streamed world**. The Wayfarer walks
an old road from a ruined fort to a burnt wood, 256 by 128 metres loaded
around her as she goes. Training dummies stand in the fort's yard and in a
clearing in the wood; punch them, throw stones at them, or lock on and
send homing bolts.

![The fort's training yard](../../../docs/assets/old_road.png)

```bash
cargo run -p oberon --release examples/oberon/old_road/level.ron
pytest examples/oberon/old_road/tests
```

Press **Play**.

| Key | What it does |
|---|---|
| **W A S D** | walk where the camera looks (**Shift** runs, **Ctrl** walks slowly) |
| **Mouse** | turn the camera (**Esc** frees the cursor, a click takes it back) |
| **Space** | jump |
| **Left click** (or **J**) | punch; click again during the jab for a cross |
| **Right click** (or **K**) | throw a stone |
| **F** (or **L**) | fire a bolt |
| **Tab** | lock on to the dummy nearest the middle of the screen; again to let go |
| **Q** / **E** | the next target to the left / right |

A gamepad's buttons and D-pad work too.

## What's in it

The engine has no melee system, health or lock-on mode. Those are rules,
and they live in four scripts made from the engine's general pieces:

| Script | What it does | Engine pieces it uses |
|---|---|---|
| `scripts/wayfarer.py` | walking, jumping, punches, throws and the damage a blow does | character controller, foot IK, hit volumes on bones, animation events, buffered input, projectiles, `ctx.time.freeze` |
| `scripts/camera.py` | the camera over her shoulder, kept out of walls; the lock-on | raycasts, `ctx.camera.pick`, `ctx.camera.frame`, `to_screen`, the HUD |
| `scripts/dummy.py` | a dummy flinches, falls at 0 health and gets up 20 seconds later | attributes, animation clips, messages, `entity.solid` |
| `scripts/game.py` | place names, "loading…", the slow-motion finish when a group is cleared | `ctx.world`, `ctx.time.scale`, messages, the HUD |

The world is eight cells of 64 m. The main scene, `level.ron`, holds
only what's always there: the sky, the sun, the Wayfarer, the camera, the
**World Streamer** and the rules. The cells in `old_road/` hold the
terrain, the scenery and the dummies. Cells within 72 m are loaded; past
that, baked stand-ins (`*.far.obj`) show the hills on the skyline. Knock a
dummy down, walk on until its cell unloads, come back: it's still down,
because the streamer remembers what changed in a cell.

The guide [Bigger Games](../../../docs/wiki/guides/bigger-games.md) walks
through how the pieces fit together.

## Things to try in Oberon

- Open the **World** tab to see the eight cells. Click one to open it in
  the scene, and edit it alongside its neighbours.
- Turn on **Show Colliders** and play: the fists' hit volumes light up
  only between the `jab_on` and `jab_off` events of the punch (they're in
  `models/mannequin.glb.import.ron`).
- Change `DAMAGE` in `wayfarer.py`, or `REST` in `dummy.py`, and press
  Play again.

## Rebuilding

The models and ground textures are checked in (4.7 MB), already shrunk.
To rebuild them from the originals, and then rewrite the world:

```bash
python examples/oberon/old_road/pack_assets.py   # downloads, checks and shrinks the assets
python examples/oberon/old_road/build_level.py   # rewrites level.ron, the cells and the stand-ins
```

`pack_assets.py` downloads Poly Haven models and textures and the
mannequin with its animations, checks each file against a SHA-256 list,
then cuts triangles and texture sizes. `build_level.py` lays out the
world from one height function, so neighbouring cells join up.

## Tests

`tests/test_old_road.py` runs the game headless. It checks that the
checked-in files match what `build_level.py` writes and that the world
stays small. It also plays: she waits for the ground before moving, a
locked-on jab and cross knock a dummy down, three bolts do the same, and
the last dummy of a group brings on the slow motion.

Credits: [CREDITS.md](CREDITS.md). All assets are CC0.
