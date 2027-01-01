#!/usr/bin/env python3
"""Writes Net Arena: a small competitive shooting gallery (ROADMAP F1i).

    python examples/oberon/net_arena/build_level.py   # then open it in Oberon
    cargo run -p oberon --release examples/oberon/net_arena/level.ron

Everything the server checks, nothing the players can fake:

- **Avatars** (``prefabs/avatar.prefab``, ``authority="predicted"``, a
  Character Controller). Each player's machine sends what they press, not
  where they are: the server walks the avatar through its Character
  Controller, and the player's machine walks it at once too, correcting
  itself when the server disagrees. Nobody walks through the **Pillar** or
  faster than ``max_speed``.
- The **Drone** (``authority="server"``) sweeps across the far end. Players
  shoot it where they see it; the server checks each shot with
  ``ctx.physics.raycast(..., at=shooter)``, against where the drone was on
  the shooter's screen (lag compensation), and scores the hits.
- The **Lantern** (``range=6``) is only sent to players near it (interest
  management): walk over to see it bob.

This script writes the scene and the prefab.
"""

import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))

FLOOR = (0.2, 0.22, 0.27, 1.0)
AVATAR = (0.95, 0.62, 0.3, 1.0)
DRONE = (1.0, 0.35, 0.4, 1.0)
PILLAR = (0.55, 0.58, 0.65, 1.0)
LANTERN = (1.0, 0.85, 0.4, 1.0)

#: Avatars are beans (capsules) matching their collider: 1.8 m tall, 0.8 wide.
AVATAR_RADIUS, AVATAR_HEIGHT = 0.4, 1.8
#: How fast avatars walk (metres per second).
SPEED = 4.0


def avatar():
    """The player prefab: the server spawns one per player."""
    e = (
        at.Entity("Avatar")
        .add(at.Transform(position=(0.0, AVATAR_HEIGHT * 0.5, 0.0)))
        .add(at.MeshRenderer.capsule(AVATAR_RADIUS, AVATAR_HEIGHT, color=AVATAR, roughness=0.6))
        .add(at.RigidBody.kinematic_position())
        .add(at.Collider3D.capsule(0.5, 0.4))
        .add(at.CharacterController(snap_to_ground=0.3))
        .add(at.NetworkObject(authority="predicted", attributes=["score", "shots"],
                              max_speed=SPEED * 1.25))
    )
    e.script = "scripts/avatar.py"
    e.attributes["speed"] = SPEED
    e.attributes["score"] = 0
    e.attributes["shots"] = 0
    return at.Prefab(e)


def build():
    scene = at.Scene()
    scene.add(at.Entity("Environment").add(at.Environment.preset("dusk")))
    scene.add(
        at.Entity("Sun").add(
            at.DirectionalLight(direction=(-0.4, -1.0, -0.3), color=(1.0, 0.9, 0.8), ambient=0.4)
        )
    )
    scene.add(
        at.Entity("Camera")
        .add(at.Transform(position=(0.0, 12.0, 12.0)))
        .add(at.Camera3D(position=(0.0, 12.0, 12.0), target=(0.0, 0.0, -2.0), fov=50.0))
    )
    scene.add(
        at.Entity("Floor")
        .add(at.Transform(position=(0.0, -0.25, 0.0), scale=(24.0, 0.5, 24.0)))
        .add(at.MeshRenderer.cube(size=1.0, color=FLOOR, roughness=0.95))
        .add(at.RigidBody.fixed())
        .add(at.Collider3D.cuboid(1.0, 1.0, 1.0))
    )
    scene.add(
        at.Entity("Pillar")
        .add(at.Transform(position=(4.0, 1.5, 4.0), scale=(1.0, 3.0, 1.0)))
        .add(at.MeshRenderer.cube(size=1.0, color=PILLAR, roughness=0.8))
        .add(at.RigidBody.fixed())
        .add(at.Collider3D.cuboid(1.0, 1.0, 1.0))
    )
    drone = (
        at.Entity("Drone")
        .add(at.Transform(position=(0.0, 1.5, -6.0)))
        .add(at.MeshRenderer.sphere(size=1.0, color=DRONE, emissive=(0.6, 0.1, 0.1)))
        .add(at.RigidBody.kinematic_position())
        .add(at.Collider3D.ball(0.5))
        .add(at.NetworkObject(attributes=["hits"]))
    )
    drone.script = "scripts/drone.py"
    drone.attributes["sweep"] = 5.0  # metres either side
    drone.attributes["period"] = 3.0  # seconds there and back
    drone.attributes["hits"] = 0
    scene.add(drone)
    lantern = (
        at.Entity("Lantern")
        .add(at.Transform(position=(-8.0, 1.5, 8.0)))
        .add(at.MeshRenderer.sphere(size=0.6, color=LANTERN, emissive=(1.0, 0.8, 0.3)))
        .add(at.NetworkObject(range=6.0))
    )
    lantern.script = "scripts/lantern.py"
    scene.add(lantern)
    game = at.Entity("Game").add(at.Transform())
    game.script = "scripts/game.py"
    game.attributes["address"] = "127.0.0.1:7777"
    game.attributes["port"] = 7777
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
