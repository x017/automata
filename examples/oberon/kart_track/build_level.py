#!/usr/bin/env python3
"""Writes Kart Track: two go-karts race round an oval.

    python examples/oberon/kart_track/build_level.py   # then open it in Oberon
    cargo run -p oberon --release examples/oberon/kart_track/level.ron

Each kart is a dynamic body with a box collider and a **Vehicle** with four
wheels: the front pair steers, the rear pair drives. Their wheels are
nodes of ``models/kart.glb`` (see ``make_kart.py``), named like the
Vehicle's wheels, so they spin, steer and ride their springs. The red
**Kart** is yours: the default controls drive it (W/S or the triggers, A/D
or the stick, Space brakes); ``scripts/laps.py`` counts its laps. The blue
**Rival** is driven by ``scripts/rival.py`` through ``entity.vehicle``.
"""

import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))

GRASS = (0.32, 0.55, 0.25, 1.0)
ROAD = (0.22, 0.23, 0.25, 1.0)
WALL = (0.85, 0.85, 0.82, 1.0)
KERB = (0.8, 0.15, 0.12, 1.0)
LINE = (0.95, 0.95, 0.95, 1.0)

#: The infield's and the outer wall's half-sizes (x, z), in metres: the
#: road runs between them, 9 m wide.
INNER = (14.0, 6.0)
OUTER = (23.0, 15.0)
WALL_HEIGHT = 0.8

#: The karts' wheels: where make_kart.py puts them.
TRACK, LENGTH, DROP, RADIUS = 1.3, 1.6, 0.25, 0.3


def slab(name, position, size, color, solid=True, yaw=0.0):
    """A box; `solid` ones are fixed bodies with a collider."""
    e = (
        at.Entity(name)
        .add(at.Transform(position=position, scale=size, rotation_euler=(0.0, yaw, 0.0)))
        .add(at.MeshRenderer.cube(size=1.0, color=color, roughness=0.9))
    )
    if solid:
        e = e.add(at.RigidBody.fixed()).add(at.Collider3D.cuboid(*size))  # full size: physics ignores scale
    return e


def kart(name, position, color, script=None, **handling):
    """A kart facing +X: chassis, model and a four-wheeled Vehicle."""
    e = (
        at.Entity(name)
        .add(at.Transform(position=position, rotation_euler=(0.0, -1.5707964, 0.0)))
        .add(at.MeshRenderer.model("models/kart.glb", color))
        .add(at.RigidBody.dynamic())
        .add(at.Collider3D.cuboid(1.2, 0.4, 2.0).density(150.0))
        .add(at.Vehicle.four_wheels(TRACK, LENGTH, DROP, RADIUS, acceleration=11.0,
                                    top_speed=17.0, steer_angle=28.0, **handling))
    )
    if script:
        e.script = script
    return e


def track(scene):
    ix, iz = INNER
    ox, oz = OUTER
    scene.add(slab("Ground", (0.0, -0.5, 0.0), (120.0, 1.0, 120.0), GRASS))
    # The road: four straights drawn on the grass (no colliders).
    for name, pos, size in (
        ("Road South", (0.0, 0.005, (iz + oz) / 2), (2 * ox, 0.01, oz - iz)),
        ("Road North", (0.0, 0.005, -(iz + oz) / 2), (2 * ox, 0.01, oz - iz)),
        ("Road East", ((ix + ox) / 2, 0.006, 0.0), (ox - ix, 0.01, 2 * oz)),
        ("Road West", (-(ix + ox) / 2, 0.006, 0.0), (ox - ix, 0.01, 2 * oz)),
    ):
        scene.add(slab(name, pos, size, ROAD, solid=False))
    scene.add(slab("Start Line", (0.0, 0.012, (iz + oz) / 2), (0.8, 0.01, oz - iz), LINE, solid=False))
    # The infield: a low island with kerbs; the karts drive round it.
    scene.add(slab("Infield", (0.0, 0.2, 0.0), (2 * ix, 0.4, 2 * iz), GRASS))
    scene.add(slab("Kerb South", (0.0, 0.08, iz + 0.25), (2 * ix + 1.0, 0.16, 0.5), KERB))
    scene.add(slab("Kerb North", (0.0, 0.08, -iz - 0.25), (2 * ix + 1.0, 0.16, 0.5), KERB))
    scene.add(slab("Kerb East", (ix + 0.25, 0.08, 0.0), (0.5, 0.16, 2 * iz), KERB))
    scene.add(slab("Kerb West", (-ix - 0.25, 0.08, 0.0), (0.5, 0.16, 2 * iz), KERB))
    # The outer wall, its corners cut at 45°.
    h = WALL_HEIGHT
    scene.add(slab("Wall South", (0.0, h / 2, oz + 0.3), (2 * ox + 1.2, h, 0.6), WALL))
    scene.add(slab("Wall North", (0.0, h / 2, -oz - 0.3), (2 * ox + 1.2, h, 0.6), WALL))
    scene.add(slab("Wall East", (ox + 0.3, h / 2, 0.0), (0.6, h, 2 * oz), WALL))
    scene.add(slab("Wall West", (-ox - 0.3, h / 2, 0.0), (0.6, h, 2 * oz), WALL))
    for sx in (1, -1):
        for sz in (1, -1):
            yaw = 0.7853982 if sx * sz > 0 else -0.7853982
            scene.add(slab(f"Corner {'E' if sx > 0 else 'W'}{'S' if sz > 0 else 'N'}",
                           (sx * (ox - 2.6), h / 2, sz * (oz - 2.6)), (8.0, h, 0.6), WALL, yaw=yaw))


def build():
    at.set_asset_root(HERE)  # model paths are relative to this folder
    scene = at.Scene()
    scene.add(at.Entity("Physics").add(at.PhysicsSettings(rate=60, smooth=True)))
    scene.add(at.Entity("Environment").add(at.Environment.preset("day")))
    scene.add(
        at.Entity("Sun").add(
            at.DirectionalLight(direction=(-0.4, -1.0, -0.3), color=(1.0, 0.96, 0.9), ambient=0.3)
        )
    )
    camera = (
        at.Entity("Camera")
        .add(at.Transform(position=(-10.0, 4.0, 10.5)))
        .add(at.Camera3D(position=(-10.0, 4.0, 10.5), target=(-3.0, 0.5, 10.5), fov=65.0))
    )
    camera.script = "scripts/chase_camera.py"
    scene.add(camera)
    track(scene)
    mid = (INNER[1] + OUTER[1]) / 2
    scene.add(kart("Kart", (-3.0, 0.6, mid - 2.0), (0.9, 0.18, 0.15, 1.0), "scripts/laps.py"))
    scene.add(kart("Rival", (-3.0, 0.6, mid + 2.0), (0.2, 0.4, 0.95, 1.0), "scripts/rival.py",
                   controls=False))
    return scene


def write(folder=HERE):
    """Writes ``level.ron`` into ``folder``; returns its path."""
    path = os.path.join(folder, "level.ron")
    build().save(path)
    return path


if __name__ == "__main__":
    print(f"wrote {write()}")
