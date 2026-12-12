# Cloud Tower

One-way platforms, dropping through them, Fast bodies, locked rotation and
Max Speed ([Body settings](../../../docs/wiki/guides/physics.md#body-settings),
[One-way platforms](../../../docs/wiki/guides/physics.md#one-way-platforms)).

```console
cargo run -p oberon --release examples/oberon/cloud_tower/level.ron
```

Press **Play**. **A/D** or the arrow keys run, **Space** (or W / up) jumps,
and **S** or the down arrow drops through whatever you stand on.

## The tower (left)

Climb it on two kinds of one-way platform:

- **Planks** are tiles. Select **Ledges** and pick the plank in its tile
  palette: **One-Way Tile** is ticked, so every plank on the map lets you
  jump up through it from below and land on top.
- **Clouds** are entities. Each has a Collider with **One-Way** ticked;
  its **Solid Side** is up (0, 1).

`scripts/player.py` drops through with one line:

```python
if grounded and ctx.input.just_pressed("s"):
    entity.drop_through(0.25)   # ignore one-way platforms for 0.25 s
```

The solid ground (the **Walls** tilemap) is not one-way, so Down does
nothing there.

Two crates fall when you press Play. Both have **Lock Rotation** and a
**Max Speed** of 4:

- **Crate 1** lands hanging over the end of a plank. A crate that could
  turn would tip off; this one stays put.
- **Crate 2** floats all the way down to the floor at 4 units a second,
  as if on a parachute.

## The gallery (right)

Two hoppers drop heavy pellets (Gravity Scale 30, so they hit at about 90
units a second) on to a thin **Gate** that slides from side to side
(`scripts/gate.py`). The pellets are the same except for one tick:

| Hopper | Prefab | Rigidbody |
|---|---|---|
| Plain Hopper | `prefabs/pellet.prefab` | plain |
| Fast Hopper | `prefabs/fast_pellet.prefab` | **Fast** ticked |

A pellet moves 1.5 units between physics steps and the gate is 0.2 thick,
so a plain pellet usually jumps straight past it. A Fast one is swept along
its whole path (continuous collision) and always lands on the gate. Each
hopper's HUD line counts pellets dropped and pellets that got through
(`scripts/hopper.py`).

Fixed walls stop fast bodies already, Fast or not. Fast is for hitting
things that move: kinematic platforms, doors, other bodies.

Things to try:

- Open `prefabs/fast_pellet.prefab` and untick **Fast**. Both hoppers now
  leak.
- Select the Gate and change its Collider's height from 0.2 to 2. Thick
  things are hit without Fast.
- Untick **Lock Rotation** on Crate 1. Press Play: it tips off the plank.
- Select a cloud and set its **Solid Side** to (0, -1). Now it is solid
  from below and you fall through it from above.

`build_art.py` draws the images (tiles and the hero come from the
platformer); `build_level.py` writes the scene and both prefabs.

```console
python examples/oberon/cloud_tower/build_art.py
python examples/oberon/cloud_tower/build_level.py
pytest examples/oberon/cloud_tower/tests
```
