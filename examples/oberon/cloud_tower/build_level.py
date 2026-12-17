#!/usr/bin/env python3
"""Writes Cloud Tower: one-way platforms, drop-through, Fast bodies, locked
rotation and Max Speed (ROADMAP H1c).

    python examples/oberon/cloud_tower/build_art.py    # the images (once)
    python examples/oberon/cloud_tower/build_level.py  # writes level.ron
    cargo run -p oberon --release examples/oberon/cloud_tower/level.ron

The **tower** (left) is climbed on one-way platforms of two kinds:

* the **Ledges** tilemap: its plank tile (cell value 1) is listed in the
  map's ``one_way`` cells, so every plank is jumped up through and stood on;
* **Cloud** entities: a ``Collider2D`` made one-way with ``.one_way()``.

Down (S or the down arrow) drops the player through whatever it stands on,
with ``entity.drop_through()``. Two **crates** fall: their Rigidbody locks
rotation (Crate 1 lands half over a ledge's edge and stays put instead of
tipping off) and has a Max Speed (Crate 2 floats all the way down to the
floor as if on a parachute).

The **gallery** (right) has two hoppers dropping heavy pellets (gravity x
30, so they hit about 90 units a second) on to a thin **Gate** that slides
from side to side. The left hopper's pellets are plain; the right one's are
**Fast** (continuous collision). A plain pellet moves more than a cell
between physics steps, so it mostly skips straight through the moving gate;
a Fast one never does.

The map is listed top row first. One character per 1 x 1 cell:

    #  wall / ground (the Ground auto-tile)   =  a plank (one-way tile)
    ~  cloud (one entity per run of ~)        C  a crate
    c  a crate set CRATE_NUDGE cells left, so it lands hanging over an edge
    @  the player's start                     P  plain hopper   F  fast hopper
    -  the gate's middle (it spans GATE_WIDTH cells)
"""

import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))

MAP = [
    "#################........................",
    "#...............#........................",
    "#..........c...C#.......................#",
    "#...............#.......P........F......#",
    "#..~~~~....====.#.......................#",
    "#...............#.......................#",
    "#...............#.......................#",
    "#.=====...~~~~..#.......................#",
    "#...............#.......................#",
    "#...............#.......................#",
    "#......=====....#.......................#",
    "#...............#.......................#",
    "#...............#.......................#",
    "#.====.....====.#.......................#",
    "#...............#.......................#",
    "#...............#.......................#",
    "#.....~~~~~.....#.......................#",
    "#...............#.......................#",
    "#...............#...........-...........#",
    "#...............#.......................#",
    "#.@.............#.......................#",
    "#...............#.......................#",
    "#########################################",
]

SOLID = {"#": -1}
LEDGE = 1  # the plank: frame 0 of props.png
CLOUD_HEIGHT = 0.25
GATE_WIDTH = 16.0
GATE_THICKNESS = 0.2
PELLET_RADIUS = 0.08
PELLET_GRAVITY = 30.0
CRATE_MAX_SPEED = 4.0
CRATE_NUDGE = 0.6

HERO_CLIPS = [
    at.SpriteClip("idle", 0, 1, fps=2),
    at.SpriteClip("run", 2, 5, fps=12),
    at.SpriteClip("jump", 6),
    at.SpriteClip("fall", 7),
]


def cells(char):
    """Cell coordinates (x, y from the bottom) of every ``char`` in MAP."""
    height = len(MAP)
    for row, line in enumerate(MAP):
        for x, c in enumerate(line):
            if c == char:
                yield x, height - 1 - row


def runs(char):
    """``(x, y, length)`` for each horizontal run of ``char``."""
    height = len(MAP)
    for row, line in enumerate(MAP):
        x = 0
        while x < len(line):
            if line[x] == char:
                start = x
                while x < len(line) and line[x] == char:
                    x += 1
                yield start, height - 1 - row, x - start
            else:
                x += 1


def prop(frame, size, layer=1):
    return at.Sprite("sprites/props.png", size=size, columns=8, rows=1, frame=frame, layer=layer)


def pellet(fast):
    """A pellet prefab's entity: a tiny, very heavy-falling ball."""
    return (
        at.Entity("Fast Pellet" if fast else "Pellet")
        .add(at.Transform())
        .add(prop(2, (0.3, 0.3), layer=3))
        .add(at.RigidBody("dynamic", gravity_scale=PELLET_GRAVITY, fast=fast))
        .add(at.Collider2D.ball(PELLET_RADIUS).restitution(0.0))
    )


def write_prefabs(folder):
    prefabs = os.path.join(folder, "prefabs")
    os.makedirs(prefabs, exist_ok=True)
    at.Prefab(pellet(False)).save(os.path.join(prefabs, "pellet.prefab"))
    at.Prefab(pellet(True)).save(os.path.join(prefabs, "fast_pellet.prefab"))


def build():
    width, height = len(MAP[0]), len(MAP)
    assert all(len(line) == width for line in MAP), "every MAP row is as long"
    scene = at.Scene()
    scene.add(at.Entity("Physics").add(at.PhysicsSettings(rate=60, smooth=True)))

    sky = (
        at.Entity("Sky")
        .add(at.Transform(position=(width / 2, height / 2, 0.0)))
        .add(at.Sprite("sprites/sky.png", size=(48.0, 27.0), layer=-10))
    )
    scene.add(sky)

    rows = ["".join(c if c in SOLID else "." for c in line) for line in MAP]
    scene.add(
        at.Entity("Walls")
        .add(at.Transform())
        .add(
            at.Tilemap.from_rows(
                rows,
                legend=SOLID,
                tileset="sprites/tiles.png",
                columns=8,
                rows=4,
                autotiles=[at.AutoTile("Ground", first=0)],
            )
        )
    )
    # Planks: one-way cells. Their collision box is the whole cell; the
    # plank is drawn along its top, where you land.
    planks = ["".join("=" if c == "=" else "." for c in line) for line in MAP]
    scene.add(
        at.Entity("Ledges")
        .add(at.Transform())
        .add(
            at.Tilemap.from_rows(
                planks,
                legend={"=": LEDGE},
                tileset="sprites/props.png",
                columns=8,
                rows=1,
                one_way=[LEDGE],
                layer=1,
            )
        )
    )

    for i, (x, y, n) in enumerate(runs("~"), start=1):
        # Its top lines up with the tops of the cells beside it.
        scene.add(
            at.Entity(f"Cloud {i}")
            .add(at.Transform(position=(x + n / 2, y + 1.0 - CLOUD_HEIGHT / 2, 0.0)))
            .add(prop(1, (float(n), 1.0)))
            .add(at.Collider2D.cuboid(float(n), CLOUD_HEIGHT).one_way())
        )

    crates = [(x - CRATE_NUDGE, y) for x, y in cells("c")] + list(cells("C"))
    for i, (x, y) in enumerate(crates, start=1):
        # Locked rotation: it never tips, even landing half over an edge.
        # Max Speed: it floats down instead of plummeting.
        scene.add(
            at.Entity(f"Crate {i}")
            .add(at.Transform(position=(x + 0.5, y + 0.5, 0.0)))
            .add(at.Sprite("sprites/tiles.png", columns=8, rows=4, frame=17, layer=1))
            .add(at.RigidBody("dynamic", lock_rotation="z", max_speed=CRATE_MAX_SPEED))
            .add(at.Collider2D.cuboid(0.95, 0.95))
        )

    (sx, sy), = cells("@")
    player = (
        at.Entity("Player")
        .add(at.Transform(position=(sx + 0.5, sy + 0.5, 0.0)))
        .add(at.Sprite("sprites/hero.png", columns=4, rows=2, clips=HERO_CLIPS, play="idle", layer=2))
        .add(at.RigidBody.kinematic_position())
        .add(at.Collider2D.cuboid(0.6, 0.9).offset(0.0, -0.05))
        .add(at.CharacterController(snap_to_ground=0.2))
        .add(at.CharacterVelocity())
    )
    player.script = "scripts/player.py"
    scene.add(player)

    (gx, gy), = cells("-")
    gate = (
        at.Entity("Gate")
        .add(at.Transform(position=(gx + 0.5, gy + 0.5, 0.0)))
        .add(prop(3, (GATE_WIDTH, 0.5)))
        .add(at.RigidBody.kinematic_position())
        .add(at.Collider2D.cuboid(GATE_WIDTH, GATE_THICKNESS))
    )
    gate.script = "scripts/gate.py"
    gate.attributes["amplitude"] = 0.6
    gate.attributes["speed"] = 1.5
    scene.add(gate)

    for name, char, prefab in (("Plain Hopper", "P", "pellet"), ("Fast Hopper", "F", "fast_pellet")):
        (hx, hy), = cells(char)
        hopper = (
            at.Entity(name)
            .add(at.Transform(position=(hx + 0.5, hy + 0.5, 0.0)))
            .add(prop(4, (1.0, 1.0), layer=2))
        )
        hopper.script = "scripts/hopper.py"
        hopper.attributes["prefab"] = f"prefabs/{prefab}.prefab"
        hopper.attributes["interval"] = 0.25
        hopper.attributes["gate_y"] = gy + 0.5
        scene.add(hopper)

    # Twelve cells tall, trailing the player inside the level.
    scene.add(
        at.Entity("Camera")
        .add(at.Transform(position=(sx + 0.5, sy + 0.5, 0.0)))
        .add(at.Camera2D(half_height=6.0))
        .add(
            at.CameraFollow2D(
                "Player",
                offset=(3.0, 1.0),
                smoothing=0.12,
                dead_zone=(1.0, 1.0),
                bounds=(0.0, 0.0, float(width), float(height)),
            )
        )
    )
    return scene


def write(folder=HERE):
    """Writes the prefabs and ``level.ron`` into ``folder``; returns the
    scene file's path."""
    write_prefabs(folder)
    path = os.path.join(folder, "level.ron")
    build().save(path)
    return path


if __name__ == "__main__":
    print(f"wrote {write()}")
