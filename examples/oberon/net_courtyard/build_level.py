#!/usr/bin/env python3
"""Writes Net Courtyard: everyone walks around one courtyard together.

    python examples/oberon/net_courtyard/build_level.py   # then open it in Oberon
    cargo run -p oberon --release examples/oberon/net_courtyard/level.ron

The **Game** entity's script (``scripts/game.py``) hosts (H) or joins (J)
with ``ctx.net``. Then the engine copies three kinds of Network Object to
everyone (ROADMAP F1c):

- **Avatars** (``prefabs/avatar.prefab``, ``authority="owner"``): the
  server spawns one per player with ``owner=``. Each player moves their own,
  and their machine sends where it went.
- The **Beacon** (in the scene, ``authority="server"``): the server circles
  it and counts its ``laps``, a synced attribute.
- The **Ball** (in the scene, ``authority="server"``, ``velocity=True``):
  a physics body only the server simulates; everyone else sees it move.

This script writes the scene and the prefab.
"""

import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))

FLOOR = (0.22, 0.26, 0.24, 1.0)
AVATAR = (0.95, 0.62, 0.3, 1.0)
BEACON = (0.4, 0.75, 1.0, 1.0)
BALL = (0.95, 0.35, 0.4, 1.0)

#: Avatars are beans (capsules): this wide and this tall, centred at half it.
AVATAR_RADIUS, AVATAR_HEIGHT = 0.4, 1.4
#: How fast avatars walk (metres per second). The server refuses faster.
SPEED = 4.0


def avatar():
    """The player prefab: the server spawns one per player."""
    e = (
        at.Entity("Avatar")
        .add(at.Transform(position=(0.0, AVATAR_HEIGHT * 0.5, 0.0)))
        .add(at.MeshRenderer.capsule(AVATAR_RADIUS, AVATAR_HEIGHT, color=AVATAR, roughness=0.6))
        .add(at.NetworkObject(authority="owner", attributes=["steps"],
                              max_speed=SPEED * 1.5))
    )
    e.script = "scripts/avatar.py"
    e.attributes["speed"] = SPEED
    e.attributes["steps"] = 0
    return at.Prefab(e)


def build():
    scene = at.Scene()
    scene.add(at.Entity("Environment").add(at.Environment.preset("day")))
    scene.add(
        at.Entity("Sun").add(
            at.DirectionalLight(direction=(-0.4, -1.0, -0.3), color=(1.0, 0.96, 0.9), ambient=0.4)
        )
    )
    scene.add(
        at.Entity("Camera")
        .add(at.Transform(position=(0.0, 11.0, 11.0)))
        .add(at.Camera3D(position=(0.0, 11.0, 11.0), target=(0.0, 0.0, 0.0), fov=50.0))
    )
    scene.add(
        at.Entity("Floor")
        .add(at.Transform(position=(0.0, -0.25, 0.0), scale=(16.0, 0.5, 16.0)))
        .add(at.MeshRenderer.cube(size=1.0, color=FLOOR, roughness=0.95))
        .add(at.RigidBody.fixed())
        .add(at.Collider3D.cuboid(1.0, 1.0, 1.0))
    )
    beacon = (
        at.Entity("Beacon")
        .add(at.Transform(position=(4.0, 1.5, 0.0)))
        .add(at.MeshRenderer.sphere(size=0.8, color=BEACON, emissive=(0.4, 0.75, 1.0)))
        .add(at.NetworkObject(attributes=["laps"]))
    )
    beacon.script = "scripts/beacon.py"
    beacon.attributes["radius"] = 4.0
    beacon.attributes["lap_time"] = 3.0
    beacon.attributes["laps"] = 0
    scene.add(beacon)
    scene.add(
        at.Entity("Ball")
        .add(at.Transform(position=(0.0, 5.0, -3.0)))
        .add(at.MeshRenderer.sphere(size=1.0, color=BALL, roughness=0.4))
        .add(at.RigidBody.dynamic())
        .add(at.Collider3D.ball(0.5))
        .add(at.NetworkObject(velocity=True))
    )
    game = at.Entity("Game").add(at.Transform())
    game.script = "scripts/game.py"
    game.attributes["address"] = "127.0.0.1:7777"
    game.attributes["port"] = 7777
    game.attributes["player_name"] = ""
    # Set by tests and dedicated hosts (environment variables override them).
    game.attributes["auto_host"] = False
    game.attributes["memory"] = False
    scene.add(game)
    return scene


def write(folder=HERE):
    """Writes ``level.ron`` and ``prefabs/avatar.prefab`` into ``folder``;
    returns the scene's path."""
    os.makedirs(os.path.join(folder, "prefabs"), exist_ok=True)
    avatar().save(os.path.join(folder, "prefabs", "avatar.prefab"))
    path = os.path.join(folder, "level.ron")
    build().save(path)
    return path


if __name__ == "__main__":
    print(f"wrote {write()}")
