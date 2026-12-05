# Pebble Hills

Polygon, segment and polyline 2D colliders, colliders traced from
sprites, and tilemaps that collide as smooth outlines
([2D shapes](../../../docs/wiki/guides/physics.md#2d-shapes)).

```console
cargo run -p oberon --release examples/oberon/pebble_hills/level.ron
```

Press **Play**. **A/D** or the arrow keys run and **Space** (or W / up)
jumps. A dropper moves along the top dropping boulders, crescents and
pebbles. They pile up in the valleys, slide down the ramp and roll into
the half-pipe.

Press **C** to show every collider (or turn on **View → Show Colliders**
in Oberon). The outlines show the shapes the physics really uses: the
traced hills, the crescent's convex parts, the tilemap's single smooth
outline, with red dots where things touch. Rocks that come to rest are
dimmed: they're asleep until something knocks them.

## Asking the physics

Two scripts ask the physics questions
([Asking about shapes](../../../docs/wiki/guides/physics.md#asking-about-shapes)):

- The **Dropper** checks each drop spot with
  `ctx.physics.overlap_circle` before dropping. Where rocks have piled up
  to the top, it moves on to the next spot.
- The **Player** sweeps a circle up from its head with
  `ctx.physics.cast_circle`. When a rock is falling overhead it shows
  **Look out above!**

## What's in it

| Entity | Collider | Why |
|---|---|---|
| **Hills** | Polygon traced from `sprites/hills.png` | The art decides what collides: **Outline From Sprite** |
| **Half-pipe** | Polyline (open), 15 points | A curved track. Thin lines, so it's hollow |
| **Ramp** | Segment | One line along a turned plank |
| **Cage** | Polyline, **Closed** | A hollow hexagon; the ball bounces about inside |
| **Boulder**, **Crescent** prefabs | Polygons traced from `props.png` | The crescent is concave, split into convex parts for you |
| **Floor** | Tilemap | Solid cells collide as one outline, so nothing catches on the seams |

The hills and the crescent are **concave** (they have dents). The physics
splits a concave polygon into convex parts. A polyline is never split:
it's just lines, solid from either side but empty inside. That's why the
cage can hold a ball. Use polylines for ground, tracks and walls that
stay put, and polygons for things that fall and tumble.

## Editing the shapes

Select the **Half-pipe** and switch the view to **2D**. Its points have
handles:

- **Drag** a handle to move a point (Ctrl flips snapping).
- **Double-click** a line to add a point there.
- **Right-click** a handle to remove it.

Every change is one undo step. In the Inspector, **Shape** cycles through
Box → Circle → Capsule → Polygon → Segment → Polyline. A polyline has a
**Closed** tick. An entity with a Sprite gets an **Outline From Sprite**
button, which traces the sprite's current frame into a polygon. A shape
that can't collide (say, a polygon whose points are all on one line) shows
a warning in yellow and collides as a small ball until it's fixed.

Things to try:

- Select the **Cage** and untick **Closed**. The last side (lower right)
  goes, and the ball soon bounces out through the gap.
- Drag the half-pipe's middle point up into a hump. Pebbles now roll back
  from it into the dip on either side.
- Select **Hills**, draw on `sprites/hills.png` in a paint program, then
  press **Outline From Sprite**. The collider follows your drawing.

## From a script

```python
import automata as at

at.Collider2D.polygon([(0, 0), (2, 0), (2, 1), (1, 0.4), (0, 1)])   # concave is fine
at.Collider2D.segment((0, 0), (4, 2))
at.Collider2D.polyline([(0, 0), (3, 1), (6, 0)], closed=False)
at.Collider2D.outline("sprites/props.png", size=(1, 1), columns=8, frame=1)
```

## Files

`shapes.py` holds the geometry: the hills' height, the half-pipe's curve,
the cage's corners and the ramp's ends. `build_art.py` draws from it and
`build_level.py` builds the colliders from it, so pictures and colliders
always match. The tiles and the hero come from the platformer.

```console
python examples/oberon/pebble_hills/build_art.py
python examples/oberon/pebble_hills/build_level.py
pytest examples/oberon/pebble_hills/tests
```
