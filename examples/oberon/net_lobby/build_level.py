#!/usr/bin/env python3
"""Writes Net Lobby: host or join a game, see who's there, wave.

    python examples/oberon/net_lobby/build_level.py   # then open it in Oberon
    cargo run -p oberon --release examples/oberon/net_lobby/level.ron

The **Lobby** entity's script (``scripts/lobby.py``) hosts a game (H) or
joins one (J, at its ``address`` attribute) with ``ctx.net``. Four seats
stand in a row: every machine raises one per player from
``ctx.net.players`` and hops a player's seat when their emote arrives
(1, 2, 3: ``ctx.net.send("emote", ...)``). The seats need no replication,
since every machine knows who's playing. This script writes the scene.
"""

import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))

FLOOR = (0.2, 0.22, 0.27, 1.0)
SEATS = [
    (0.95, 0.42, 0.36, 1.0),
    (0.36, 0.7, 0.95, 1.0),
    (0.5, 0.85, 0.45, 1.0),
    (0.98, 0.8, 0.3, 1.0),
]


def build():
    scene = at.Scene()
    scene.add(at.Entity("Environment").add(at.Environment.preset("dusk")))
    scene.add(
        at.Entity("Sun").add(
            at.DirectionalLight(direction=(-0.3, -1.0, -0.5), color=(1.0, 0.92, 0.85), ambient=0.35)
        )
    )
    scene.add(
        at.Entity("Camera")
        .add(at.Transform(position=(0.0, 4.0, 10.0)))
        .add(at.Camera3D(position=(0.0, 4.0, 10.0), target=(0.0, 0.5, 0.0), fov=50.0))
    )
    scene.add(
        at.Entity("Floor")
        .add(at.Transform(position=(0.0, -0.6, 0.0), scale=(12.0, 0.2, 5.0)))
        .add(at.MeshRenderer.cube(size=1.0, color=FLOOR, roughness=0.9))
    )
    for i, color in enumerate(SEATS):
        # Sunk into the floor until a player takes it.
        scene.add(
            at.Entity(f"Seat {i + 1}")
            .add(at.Transform(position=(-4.5 + 3.0 * i, -1.2, 0.0)))
            .add(at.MeshRenderer.cube(size=1.2, color=color, roughness=0.5))
        )
    lobby = at.Entity("Lobby").add(at.Transform())
    lobby.script = "scripts/lobby.py"
    lobby.attributes["address"] = "127.0.0.1:7777"
    lobby.attributes["port"] = 7777
    lobby.attributes["player_name"] = ""
    # Set by tests and dedicated hosts (environment variables override them).
    lobby.attributes["auto_host"] = False
    lobby.attributes["auto_join"] = False
    lobby.attributes["auto_wave"] = False
    lobby.attributes["memory"] = False
    scene.add(lobby)
    return scene


def write(folder=HERE):
    """Writes ``level.ron`` into ``folder``; returns its path."""
    path = os.path.join(folder, "level.ron")
    build().save(path)
    return path


if __name__ == "__main__":
    print(f"wrote {write()}")
