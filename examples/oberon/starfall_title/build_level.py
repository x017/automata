#!/usr/bin/env python3
"""Writes the Starfall Title scene: UI made in Oberon's UI editor, shown
everywhere the format can put it.

    python examples/oberon/starfall_title/build_level.py   # then open it in Oberon
    cargo run -p oberon --release examples/oberon/starfall_title/level.ron

A courtyard at dusk: three lanterns, a gate with a sign, and a banner.
``ui/title.ui.json`` is the title menu over the live scene; its intro
animation flies the camera between two shots (``ShotSky``, ``ShotGate``),
plays a sound and fires an event. ``ui/lantern.ui.json`` follows every
lantern with its name and a flame bar bound to its ``flame`` attribute.
``ui/sign.ui.json`` is a panel on the gate's sign in the 3D world, clicked
with the mouse.
"""

import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))

FLOOR = (0.16, 0.15, 0.17, 1.0)
STONE = (0.36, 0.34, 0.32, 1.0)
LANTERNS = [
    # name, position, flame (0..1)
    ("Lantern North", (-3.0, 1.2, -2.0), 0.2),
    ("Lantern East", (3.0, 1.2, -1.0), 0.6),
    ("Lantern West", (-1.0, 1.2, 1.5), 0.0),
]
#: Camera shots the title's animations cut and glide between.
SHOTS = [
    ("ShotSky", (0.0, 9.0, 14.0), (0.0, 4.0, 0.0)),
    ("ShotGate", (2.5, 2.2, 6.5), (0.0, 1.6, -3.0)),
    ("ShotPlay", (0.0, 4.5, 9.0), (0.0, 1.0, 0.0)),
]


def build():
    scene = at.Scene()
    scene.add(at.Entity("Environment").add(at.Environment.preset("dusk")))
    scene.add(
        at.Entity("Sun").add(
            at.DirectionalLight(direction=(-0.5, -1.0, -0.3), color=(1.0, 0.75, 0.55),
                                ambient=0.3)
        )
    )
    scene.add(
        at.Entity("Floor")
        .add(at.Transform(position=(0.0, -0.05, 0.0), scale=(30.0, 0.1, 30.0)))
        .add(at.MeshRenderer.cube(size=1.0, color=FLOOR, roughness=0.9))
    )
    for name, (x, y, z), flame in LANTERNS:
        lantern = (
            at.Entity(name)
            .add(at.Transform(position=(x, y, z), scale=(0.4, 0.8, 0.4)))
            .add(at.MeshRenderer.cube(size=1.0, color=(1.0, 0.75, 0.35, 1.0), roughness=0.4))
        )
        lantern.attributes["flame"] = flame
        scene.add(lantern)
    scene.add(
        at.Entity("Gate")
        .add(at.Transform(position=(0.0, 1.5, -3.0), scale=(3.0, 3.0, 0.3)))
        .add(at.MeshRenderer.cube(size=1.0, color=STONE, roughness=0.8))
    )
    scene.add(
        at.Entity("Gate Sign")
        .add(at.Transform(position=(2.4, 1.6, -2.8)))
    )
    scene.add(
        at.Entity("Banner")
        .add(at.Transform(position=(-2.4, 2.6, -2.8), scale=(0.8, 1.6, 0.05)))
        .add(at.MeshRenderer.cube(size=1.0, color=(0.7, 0.15, 0.2, 1.0), roughness=0.7))
    )
    title = at.Entity("Title")
    title.script = "scripts/title.py"
    scene.add(title)
    # The first camera renders; the shots are where the title sends it.
    scene.add(
        at.Entity("Main Camera")
        .add(at.Transform(position=SHOTS[0][1]))
        .add(at.Camera3D(position=SHOTS[0][1], target=SHOTS[0][2]))
    )
    for name, eye, look in SHOTS:
        scene.add(
            at.Entity(name)
            .add(at.Transform(position=eye))
            .add(at.Camera3D(position=eye, target=look, fov=50.0))
        )
    return scene


if __name__ == "__main__":
    path = os.path.join(HERE, "level.ron")
    build().save(path)
    print(f"wrote {path}")
