"""Builds Co-op Crates: 2 to 4 players push crates onto pads (ROADMAP F1d).

    python examples/oberon/coop_crates/build_level.py

Writes ``level.ron`` and the two prefabs the server spawns: one avatar and
one crate per player. The pads, their lights and the gate are in the scene.
"""

import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))

FLOOR = (0.2, 0.22, 0.27, 1.0)
WALL = (0.32, 0.34, 0.4, 1.0)
PAD = (0.22, 0.5, 0.36, 1.0)
LIGHT = (0.45, 1.0, 0.6, 1.0)
GATE = (0.85, 0.42, 0.3, 1.0)
CRATE = (0.72, 0.52, 0.3, 1.0)
AVATAR = (0.35, 0.65, 0.95, 1.0)

#: Avatars are beans (capsules): this wide and this tall, centred at half it.
AVATAR_RADIUS, AVATAR_HEIGHT = 0.35, 1.3
#: How fast avatars walk (metres per second). The server refuses faster.
SPEED = 4.0
#: One lane per player: x of its avatar, crate and pad.
LANES = (-4.5, -1.5, 1.5, 4.5)
#: Where in a lane the avatar starts, the crate waits and the pad lies (z).
START_Z, CRATE_Z, PAD_Z = 5.0, 2.5, -3.5


def avatar():
    """A player: the server spawns one each, owned by that player."""
    e = (
        at.Entity("Avatar")
        .add(at.Transform(position=(0.0, AVATAR_HEIGHT * 0.5, 0.0)))
        .add(at.MeshRenderer.capsule(AVATAR_RADIUS, AVATAR_HEIGHT, color=AVATAR, roughness=0.5))
        .add(at.NetworkObject(authority="owner", max_speed=SPEED * 1.5))
    )
    e.script = "scripts/avatar.py"
    e.attributes["speed"] = SPEED
    return at.Prefab(e)


def crate():
    """A crate: the server spawns one per player and pushes it around."""
    e = (
        at.Entity("Crate")
        .add(at.Transform(position=(0.0, 0.5, 0.0)))
        .add(at.MeshRenderer.cube(size=1.0, color=CRATE, roughness=0.8))
        .add(at.NetworkObject(attributes=["lane"]))
    )
    e.attributes["lane"] = 0
    return at.Prefab(e)


def build():
    scene = at.Scene()
    scene.add(at.Entity("Environment").add(at.Environment.preset("day")))
    scene.add(
        at.Entity("Sun").add(
            at.DirectionalLight(direction=(-0.3, -1.0, -0.4), color=(1.0, 0.96, 0.9), ambient=0.4)
        )
    )
    scene.add(
        at.Entity("Camera")
        .add(at.Transform(position=(0.0, 14.0, 11.0)))
        .add(at.Camera3D(position=(0.0, 14.0, 11.0), target=(0.0, 0.0, 0.5), fov=50.0))
    )
    scene.add(
        at.Entity("Floor")
        .add(at.Transform(position=(0.0, -0.25, 0.0), scale=(16.0, 0.5, 16.0)))
        .add(at.MeshRenderer.cube(size=1.0, color=FLOOR, roughness=0.95))
    )
    for name, pos, size in (
        ("Wall West", (-8.25, 0.5, 0.0), (0.5, 1.0, 16.0)),
        ("Wall East", (8.25, 0.5, 0.0), (0.5, 1.0, 16.0)),
        ("Wall South", (0.0, 0.5, 8.25), (17.0, 1.0, 0.5)),
        ("Wall North West", (-5.0, 0.5, -8.25), (7.0, 1.0, 0.5)),
        ("Wall North East", (5.0, 0.5, -8.25), (7.0, 1.0, 0.5)),
    ):
        scene.add(
            at.Entity(name)
            .add(at.Transform(position=pos, scale=size))
            .add(at.MeshRenderer.cube(size=1.0, color=WALL, roughness=0.9))
        )
    for i, x in enumerate(LANES):
        scene.add(
            at.Entity(f"Pad {i + 1}")
            .add(at.Transform(position=(x, 0.02, PAD_Z), scale=(1.2, 0.04, 1.2)))
            .add(at.MeshRenderer.cube(size=1.0, color=PAD, roughness=0.7))
        )
        # Rises above its pad while a crate covers it (the server moves it).
        scene.add(
            at.Entity(f"Light {i + 1}")
            .add(at.Transform(position=(x, 0.15, PAD_Z)))
            .add(at.MeshRenderer.sphere(size=0.4, color=LIGHT, emissive=(0.4, 1.0, 0.6)))
            .add(at.NetworkObject())
        )
    # The way out: opens (sinks) once every player's pad is covered.
    scene.add(
        at.Entity("Gate")
        .add(at.Transform(position=(0.0, 0.75, -8.25), scale=(3.0, 1.5, 0.5)))
        .add(at.MeshRenderer.cube(size=1.0, color=GATE, roughness=0.6))
        .add(at.NetworkObject())
    )
    game = (
        at.Entity("Game")
        .add(at.Transform())
        .add(at.NetworkObject(attributes=["needed", "covered", "solved", "solve_time"]))
    )
    game.script = "scripts/game.py"
    game.attributes["needed"] = 0
    game.attributes["covered"] = 0
    game.attributes["solved"] = False
    game.attributes["solve_time"] = 0.0
    scene.add(game)
    return scene


def write(folder=HERE):
    """Writes ``level.ron`` and the prefabs into ``folder``; returns the
    scene's path."""
    os.makedirs(os.path.join(folder, "prefabs"), exist_ok=True)
    avatar().save(os.path.join(folder, "prefabs", "avatar.prefab"))
    crate().save(os.path.join(folder, "prefabs", "crate.prefab"))
    path = os.path.join(folder, "level.ron")
    build().save(path)
    return path


if __name__ == "__main__":
    print(f"wrote {write()}")
