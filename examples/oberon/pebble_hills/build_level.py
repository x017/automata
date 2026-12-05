#!/usr/bin/env python3
"""Writes Pebble Hills: polygon, segment and polyline 2D colliders, colliders
traced from sprites, and tilemaps that collide as smooth outlines (ROADMAP
H1d).

    python examples/oberon/pebble_hills/build_art.py    # the images (once)
    python examples/oberon/pebble_hills/build_level.py  # writes level.ron
    cargo run -p oberon --release examples/oberon/pebble_hills/level.ron

* The **Hills** are one picture; their collider is a polygon traced round
  its opaque pixels (``Collider2D.outline``). It's concave (the valleys),
  so the physics splits it into convex parts.
* The **Half-pipe** is an open polyline: thin lines through its points.
  Two pebbles roll to and fro in it.
* The **Ramp** is a plank turned on its side with a segment collider.
* The **Cage** is a closed polyline: a hollow hexagon with a bouncing ball.
* The **Dropper** drops boulders and crescents (both traced from their
  frames in ``props.png``; the crescent is concave) and pebbles on to the
  hills, the ramp and the half-pipe.
* The **Floor** and walls are a tilemap. Its solid cells collide as one
  outline, so things slide and roll across the cells without catching on
  the seams between them.

The shapes come from ``shapes.py``, the same numbers ``build_art.py`` draws.
"""

import math
import os
import sys

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import shapes  # noqa: E402

W, H = shapes.WIDTH, shapes.HEIGHT
P = shapes.PPU
ROCKS = [  # (prefab, frame in props.png)
    ("boulder", 0),
    ("crescent", 1),
]
PEBBLE_RADIUS = 0.42
CAGE_BOUNCE = 0.95
DROP_XS = [3.0, 13.0, 17.0, 21.0, 30.0, 38.0, 15.0, 42.0]  # clear of the cage (x 5 to 11)
HERO_CLIPS = [
    at.SpriteClip("idle", 0, 1, fps=2),
    at.SpriteClip("run", 2, 5, fps=12),
    at.SpriteClip("jump", 6),
    at.SpriteClip("fall", 7),
]


def sprite_size(name):
    """A picture's size in cells (``PPU`` pixels each)."""
    import struct

    with open(os.path.join(HERE, "sprites", name), "rb") as f:
        w, h = struct.unpack(">II", f.read(24)[16:24])
    return w / P, h / P


def prop(frame, size=(1.0, 1.0), layer=1):
    return at.Sprite("sprites/props.png", size=size, columns=8, rows=1, frame=frame, layer=layer)


def rock(name, frame):
    """A rock prefab's entity: its collider traced from its frame."""
    outline = at.Collider2D.outline(os.path.join(HERE, "sprites", "props.png"), columns=8, frame=frame)
    return (
        at.Entity(name.title())
        .add(at.Transform())
        .add(prop(frame, layer=2))
        .add(at.RigidBody.dynamic())
        .add(outline.friction(0.8))
    )


def pebble(name="Pebble", position=(0.0, 0.0), bounce=0.0):
    return (
        at.Entity(name)
        .add(at.Transform(position=(position[0], position[1], 0.0)))
        .add(prop(2, (2 * PEBBLE_RADIUS, 2 * PEBBLE_RADIUS), layer=2))
        .add(at.RigidBody.dynamic())
        .add(at.Collider2D.ball(PEBBLE_RADIUS).friction(0.6).restitution(bounce))
    )


def write_prefabs(folder):
    prefabs = os.path.join(folder, "prefabs")
    os.makedirs(prefabs, exist_ok=True)
    for name, frame in ROCKS:
        at.Prefab(rock(name, frame)).save(os.path.join(prefabs, f"{name}.prefab"))
    at.Prefab(pebble()).save(os.path.join(prefabs, "pebble.prefab"))


def floor_rows():
    """The Floor tilemap, top row first: ground along the bottom, walls up
    both sides."""
    rows = []
    for row in range(H):
        y = H - 1 - row
        rows.append("".join("#" if y == 0 or x in (0, W - 1) else "." for x in range(W)))
    return rows


def build():
    scene = at.Scene()
    scene.add(at.Entity("Physics").add(at.PhysicsSettings(rate=60, smooth=True)))
    scene.add(
        at.Entity("Sky")
        .add(at.Transform(position=(W / 2, H / 2, 0.0)))
        .add(at.Sprite("sprites/sky.png", size=(48.0, 27.0), layer=-10))
    )
    scene.add(
        at.Entity("Floor")
        .add(at.Transform())
        .add(
            at.Tilemap.from_rows(
                floor_rows(),
                legend={"#": -1},
                tileset="sprites/tiles.png",
                columns=8,
                rows=4,
                autotiles=[at.AutoTile("Ground", first=0)],
            )
        )
    )

    # The hills: traced from their picture, sized and centred like it.
    (hx, hy), (hw, hh) = shapes.HILLS_AT, shapes.HILLS_SIZE
    hills = at.Collider2D.outline(os.path.join(HERE, "sprites", "hills.png"), size=(hw, hh))
    scene.add(
        at.Entity("Hills")
        .add(at.Transform(position=(hx + hw / 2, hy + hh / 2, 0.0)))
        .add(at.Sprite("sprites/hills.png", size=(float(hw), float(hh)), layer=-1))
        .add(hills.friction(0.8))
    )

    # The half-pipe: its picture spans from its left rim down to y = 0,
    # each rail pixel centred on a point (hence the half-pixel shifts).
    pts = shapes.pipe_points()
    pw, ph = sprite_size("pipe.png")
    cx, cy = pts[0][0] - 0.5 / P + pw / 2, -0.5 / P + ph / 2
    scene.add(
        at.Entity("Half-pipe")
        .add(at.Transform(position=(cx, cy, 0.0)))
        .add(at.Sprite("sprites/pipe.png", size=(pw, ph), layer=-1))
        .add(at.Collider2D.polyline([(x - cx, y - cy) for x, y in pts]))
    )
    for i, side in enumerate((-1, 1), start=1):
        x, y = pts[0 if side < 0 else -1]
        # Dropped just inside each rim, so they roll to and fro.
        scene.add(pebble(f"Pipe Pebble {i}", (x - side * 0.6, y + 0.6)))

    # The ramp: a plank turned to run from RAMP_FROM to RAMP_TO; its
    # collider is one segment along the plank's top.
    (ax, ay), (bx, by) = shapes.RAMP_FROM, shapes.RAMP_TO
    length = math.hypot(bx - ax, by - ay)
    angle = math.atan2(by - ay, bx - ax)
    top = 0.25 - 6 / 16 * 0.5  # the wood's top edge in the 0.5-high frame
    scene.add(
        at.Entity("Ramp")
        .add(
            at.Transform(
                # Shifted down so the wood's top runs along the line.
                position=((ax + bx) / 2 + math.sin(angle) * top, (ay + by) / 2 - math.cos(angle) * top, 0.0),
                rotation_euler=(0.0, 0.0, angle),
            )
        )
        .add(prop(3, (length, 0.5)))
        .add(at.Collider2D.segment((-length / 2, top), (length / 2, top)).friction(0.3))
    )

    # The cage: a closed polyline (hollow), bouncy, with a ball inside.
    (kx, ky), r = shapes.CAGE_CENTRE, shapes.CAGE_RADIUS
    side = 2 * r + 4 / P
    scene.add(
        at.Entity("Cage")
        .add(at.Transform(position=(kx, ky, 0.0)))
        .add(at.Sprite("sprites/cage.png", size=(side, side), layer=-1))
        .add(at.Collider2D.polyline(shapes.cage_points(), closed=True).restitution(CAGE_BOUNCE))
    )
    # Over a slanted side, so it bounces across as well as up.
    scene.add(pebble("Cage Ball", (kx - 2.0, ky + 1.0), bounce=CAGE_BOUNCE))

    dropper = (
        at.Entity("Dropper")
        .add(at.Transform(position=(DROP_XS[0], H - 2.0, 0.0)))
        .add(prop(4, layer=3))
    )
    dropper.script = "scripts/dropper.py"
    dropper.attributes["interval"] = 0.7
    dropper.attributes["most"] = 24
    dropper.attributes["xs"] = ",".join(f"{x:g}" for x in DROP_XS)
    scene.add(dropper)

    player = (
        at.Entity("Player")
        .add(at.Transform(position=(3.5, 7.5, 0.0)))
        .add(at.Sprite("sprites/hero.png", columns=4, rows=2, clips=HERO_CLIPS, play="idle", layer=4))
        .add(at.RigidBody.kinematic_position())
        .add(at.Collider2D.capsule(0.2, 0.3))
        .add(at.CharacterController(snap_to_ground=0.3, max_slope_climb_angle=math.radians(60)))
        .add(at.CharacterVelocity())
    )
    player.script = "scripts/player.py"
    scene.add(player)

    scene.add(
        at.Entity("Camera")
        .add(at.Transform(position=(3.5, 7.5, 0.0)))
        .add(at.Camera2D(half_height=7.0))
        .add(
            at.CameraFollow2D(
                "Player",
                offset=(3.0, 1.0),
                smoothing=0.12,
                dead_zone=(1.0, 1.0),
                bounds=(0.0, 0.0, float(W), float(H)),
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
