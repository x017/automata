#!/usr/bin/env python3
"""Writes Lantern Gate: a short intro cutscene that hands over to the game.

    python examples/oberon/lantern_gate/build_level.py   # then open it in Oberon
    cargo run -p oberon --release examples/oberon/lantern_gate/level.ron

A walled courtyard at dusk, a gate that has been shut for years and a
lantern on the far side. The **Director**'s Cutscene Player plays
``cutscenes/intro.cutscene.ron`` when the game starts. Over seven and a
half seconds it:

* fades in on a high shot over the courtyard;
* blends down to look through the gate as it rises (an inline keyframe
  clip), with a thump when it reaches the top;
* lights the lantern beyond (a Visibility track shows it and its light);
* blends to **exactly** where the follow camera sits behind the Wanderer,
  so when it ends the game's own camera takes over without a cut.

Its Cutscene Player holds the input, so the Wanderer's script needs no
"cutscene playing?" checks: W A S D read nothing until the intro ends (or is
skipped with Enter, Space, or a gamepad's Start or A), then she walks. The
Gatekeeper's script hears ``cutscene:finished`` and puts up the goal; walk
through the gate to the lantern.

Open it in Oberon and the **Timeline** tab edits the intro: scrub with the
playhead, Look Through to see the shots, **+ Shot From View** to key the
camera where the scene view is.

The mannequin is Quaternius' CC0 Universal Animation Library model with
three of its clips (``Idle_Loop``, ``Walk_Loop``, ``Jog_Fwd_Loop``), packed
by ``../pose_studio/pack_mannequin.py``. See ``CREDITS.md``.
"""

import math
import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))
MODEL = "models/mannequin.glb"
INTRO = "cutscenes/intro.cutscene.ron"
LENGTH = 7.5

GRASS = (0.22, 0.3, 0.16, 1.0)
PAVING = (0.42, 0.4, 0.37, 1.0)
STONE = (0.5, 0.47, 0.42, 1.0)
IRON = (0.12, 0.12, 0.13, 1.0)
GLOW = (1.0, 0.75, 0.4, 1.0)

# The gate in the north wall (z = -8), and how far it rises.
WALL_Z = -8.0
GATE_DOWN = (0.0, 1.3, WALL_Z)
GATE_UP = (0.0, 3.9, WALL_Z)
LANTERN_AT = (0.0, 0.0, -17.0)

# The Wanderer starts facing the gate (the model faces +Z, so turn her 180°),
# and the follow camera sits DISTANCE behind and HEIGHT above her, looking
# at her chest: the cutscene's last shot is that same pose.
START = (0.0, 0.0, 5.0)
DISTANCE = 4.5
HEIGHT = 1.8
LOOK_HEIGHT = 1.1
FOV = 50.0
FOLLOW_EYE = (START[0], START[1] + HEIGHT, START[2] + DISTANCE)
FOLLOW_TARGET = (START[0], START[1] + LOOK_HEIGHT, START[2])


def intro():
    """The intro cutscene (7.5 s)."""
    rise = at.Clip(length=2.0, looping=False)
    rise.key("transform.position", 0.0, GATE_DOWN, target="Gate")
    rise.key("transform.position", 2.0, GATE_UP, ease="in_out_cubic", target="Gate")
    return (
        at.Cutscene(LENGTH)
        .shot(0.0, eye=(10.0, 10.0, 14.0), target=(0.0, 0.0, -4.0), fov=FOV)
        .shot(2.0, eye=(0.0, 2.2, -2.0), target=(0.0, 2.0, -12.0), fov=FOV,
              blend=1.6, ease="in_out_sine")
        .shot(6.0, eye=FOLLOW_EYE, target=FOLLOW_TARGET, fov=FOV,
              blend=LENGTH - 6.0, ease="in_out_sine")
        .fade(0.0, (0.0, 0.0, 0.0, 1.0))
        .fade(1.2, (0.0, 0.0, 0.0, 0.0))
        .keyframes(rise, start=3.0)
        .sound(4.9, "sounds/thump.ogg", volume=0.8)
        .show(5.2, "Lantern")
        .show(5.2, "Lantern Light")
        .subtitle(3.2, "The old gate opens.", 1.8)
        .subtitle(5.4, "Reach the lantern beyond it.", 2.0)
    )


def box(name, position, scale, color, **surface):
    return (
        at.Entity(name)
        .add(at.Transform(position=position, scale=scale))
        .add(at.MeshRenderer.cube(size=1.0, color=color, **surface))
    )


def walls():
    """The courtyard's walls: x = ±8, z = -8 to 10, a gap for the gate."""
    h = 2.5
    yield box("West Wall", (-8.0, h / 2, 1.0), (0.5, h, 18.5), STONE, roughness=0.95)
    yield box("East Wall", (8.0, h / 2, 1.0), (0.5, h, 18.5), STONE, roughness=0.95)
    yield box("South Wall", (0.0, h / 2, 10.0), (16.5, h, 0.5), STONE, roughness=0.95)
    # The north wall in two halves either side of the 3 m gateway.
    yield box("North Wall W", (-4.75, h / 2, WALL_Z), (6.5, h, 0.5), STONE, roughness=0.95)
    yield box("North Wall E", (4.75, h / 2, WALL_Z), (6.5, h, 0.5), STONE, roughness=0.95)
    for name, x in (("Gate Pillar W", -1.5), ("Gate Pillar E", 1.5)):
        yield box(name, (x, 1.75, WALL_Z), (0.6, 3.5, 0.7), STONE, roughness=0.9)
    yield box("Lintel", (0.0, 3.65, WALL_Z), (3.6, 0.4, 0.7), STONE, roughness=0.9)


def build():
    scene = at.Scene()
    scene.add(at.Entity("Environment").add(at.Environment.preset("dusk")))
    scene.add(at.Entity("Sun").add(at.DirectionalLight(
        direction=(0.5, -0.6, 0.6), color=(1.0, 0.72, 0.5), ambient=0.25)))
    scene.add(box("Ground", (0.0, -0.06, -4.0), (40.0, 0.1, 40.0), GRASS, roughness=1.0))
    scene.add(box("Courtyard", (0.0, -0.04, 1.0), (15.5, 0.1, 18.0), PAVING, roughness=0.85))
    scene.add(box("Path", (0.0, -0.04, -13.0), (2.2, 0.1, 10.0), PAVING, roughness=0.85))
    for wall in walls():
        scene.add(wall)
    scene.add(box("Gate", GATE_DOWN, (2.4, 2.6, 0.15), IRON, metallic=0.8, roughness=0.4))
    lx, _, lz = LANTERN_AT
    scene.add(box("Lantern Post", (lx, 1.0, lz), (0.18, 2.0, 0.18), IRON, metallic=0.6))
    # Unlit until the cutscene shows them.
    scene.add(
        box("Lantern", (lx, 2.2, lz), (0.4, 0.45, 0.4), GLOW, emissive=(1.0, 0.7, 0.35))
        .add(at.Hidden())
    )
    scene.add(
        at.Entity("Lantern Light")
        .add(at.Transform(position=(lx, 2.4, lz)))
        .add(at.PointLight(color=(1.0, 0.75, 0.45), intensity=9.0, range=9.0))
        .add(at.Hidden())
    )
    wanderer = (
        at.Entity("Wanderer")
        .add(at.Transform(position=START, rotation_euler=(0.0, math.pi, 0.0)))
        .add(at.MeshRenderer.model(MODEL))
        .add(at.Animation("Idle_Loop", play_on_start=True))
    )
    wanderer.script = "scripts/wanderer.py"
    scene.add(wanderer)
    scene.add(
        at.Entity("Director")
        .add(at.Transform())
        .add(at.CutscenePlayer(INTRO, play_on_start=True))
    )
    keeper = at.Entity("Gatekeeper").add(at.Transform())
    keeper.script = "scripts/gatekeeper.py"
    scene.add(keeper)
    camera = (
        at.Entity("Main Camera")
        .add(at.Transform(position=FOLLOW_EYE))
        .add(at.Camera3D(position=FOLLOW_EYE, target=FOLLOW_TARGET, fov=FOV))
    )
    camera.script = "scripts/follow_camera.py"
    scene.add(camera)
    return scene


def main():
    at.set_asset_root(HERE)  # model paths are relative to this folder
    intro().save(os.path.join(HERE, INTRO))
    path = os.path.join(HERE, "level.ron")
    build().save(path)
    print(f"wrote {path}")


if __name__ == "__main__":
    main()
