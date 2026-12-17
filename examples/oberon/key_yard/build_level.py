#!/usr/bin/env python3
"""Writes the Key Yard scene and its three keyframe clips.

    python examples/oberon/key_yard/build_level.py   # then open it in Oberon
    cargo run -p oberon --release examples/oberon/key_yard/level.ron

A yard with three things that move with keyframe clips and no scripts:

* A **gate** swings open on its hinge, waits, and swings shut
  (`anims/gate.clip.ron`). Scene entities have no parents, so the swing is
  a rotation key plus a position key every few frames that keeps the panel's
  edge on the hinge. The clip fires `"opened"` and `"closed"` events.
* A **lift** rises to the upper deck, waits there, and comes back down
  (`anims/lift.clip.ron`), eased with `in_out_sine`.
* A **lamp** pulses (`anims/lamp.clip.ron`): its Point Light's intensity
  and its bulb's glow go up and down together.

Open the scene in Oberon, select one of them, and its clip opens in the
**Animation** panel at the bottom: scrub the playhead, drag keys, turn on
Record and move things.
"""

import math
import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))

STONE = (0.55, 0.52, 0.48, 1.0)
GRASS = (0.25, 0.42, 0.2, 1.0)
WOOD = (0.45, 0.3, 0.17, 1.0)
STEEL = (0.5, 0.53, 0.56, 1.0)

HINGE = (-3.0, 0.0, -1.0)    # the gate's hinge post, on the ground
GATE_W, GATE_H = 2.0, 1.6    # the panel's width and height
GATE_OPEN = 1.2              # seconds to swing open (and shut)
GATE_HOLD = (1.2, 2.8)       # it stays open between these times
GATE_LENGTH = 5.0

LIFT_X, LIFT_Z = 3.0, -1.0
LIFT_LOW, LIFT_HIGH = 0.15, 2.65
LAMP = (0.0, 2.6, -3.2)


def box(name, position, scale, color, **surface):
    return (
        at.Entity(name)
        .add(at.Transform(position=position, scale=scale))
        .add(at.MeshRenderer.cube(size=1.0, color=color, **surface))
    )


def out_cubic(t):
    return 1.0 - (1.0 - t) ** 3


def gate_pose(degrees):
    """The panel's centre when it has swung `degrees` about the hinge."""
    a = math.radians(degrees)
    hx, _, hz = HINGE
    half = GATE_W / 2
    return (round(hx + half * math.cos(a), 4), GATE_H / 2 + 0.1,
            round(hz - half * math.sin(a), 4))


def gate_clip():
    """Open with an `out_cubic` swing, hold, close the same way, hold."""
    clip = at.Clip(length=GATE_LENGTH, looping=True)
    steps = 8
    swings = [(0.0, 0.0, 90.0), (GATE_HOLD[1], 90.0, 0.0)]
    for start, frm, to in swings:
        for i in range(steps + 1):
            t = i / steps
            deg = frm + (to - frm) * out_cubic(t)
            time = round(start + GATE_OPEN * t, 4)
            clip.key("transform.rotation", time, (0.0, round(deg, 3), 0.0))
            clip.key("transform.position", time, gate_pose(deg))
    clip.event(GATE_OPEN, "opened")
    clip.event(GATE_HOLD[1] + GATE_OPEN, "closed")
    return clip


def lift_clip():
    low, high = (LIFT_X, LIFT_LOW, LIFT_Z), (LIFT_X, LIFT_HIGH, LIFT_Z)
    return (
        at.Clip(length=8.0, looping=True)
        .key("transform.position", 0.0, low, ease="in_out_sine")
        .key("transform.position", 1.0, low, ease="in_out_sine")
        .key("transform.position", 3.5, high, ease="in_out_sine")
        .key("transform.position", 5.0, high, ease="in_out_sine")
        .key("transform.position", 7.5, low)
        .event(3.5, "top")
        .event(7.5, "bottom")
    )


def lamp_clip():
    dim, bright = (0.35, 0.22, 0.06), (1.0, 0.8, 0.35)
    return (
        at.Clip(length=2.0, looping=True)
        .key("point_light.intensity", 0.0, 1.0, ease="in_out_sine")
        .key("point_light.intensity", 1.0, 6.0, ease="in_out_sine")
        .key("point_light.intensity", 2.0, 1.0)
        .key("mesh_visual.emissive", 0.0, dim, ease="in_out_sine")
        .key("mesh_visual.emissive", 1.0, bright, ease="in_out_sine")
        .key("mesh_visual.emissive", 2.0, dim)
    )


CLIPS = {"gate": gate_clip, "lift": lift_clip, "lamp": lamp_clip}


def animated(name, clip):
    return at.Animation(name, play_on_start=True,
                        clip_files=[f"anims/{clip}.clip.ron"])


def build():
    scene = at.Scene()
    scene.add(at.Entity("Sun").add(at.DirectionalLight(
        direction=(0.4, -1.0, 0.3), color=(0.75, 0.7, 0.65), ambient=0.25)))
    scene.add(at.Entity("Environment").add(at.Environment.preset("dusk")))
    scene.add(box("Ground", (0, -0.1, 0), (20, 0.2, 14), GRASS, roughness=0.9))
    scene.add(box("Back Wall", (0, 1.5, -3.6), (10, 3.0, 0.4), STONE, roughness=0.85))

    # The gate: a post on each side and the panel that swings between them.
    hx, _, hz = HINGE
    scene.add(box("Hinge Post", (hx, 1.0, hz), (0.2, 2.0, 0.2), WOOD))
    scene.add(box("Latch Post", (hx + GATE_W + 0.1, 1.0, hz), (0.2, 2.0, 0.2), WOOD))
    x, y, z = gate_pose(0.0)
    scene.add(
        box("Gate", (x, y, z), (GATE_W - 0.05, GATE_H, 0.08), WOOD, roughness=0.7)
        .add(animated("gate", "gate"))
    )

    # The lift: a steel platform that rides up to a deck and back down.
    scene.add(box("Upper Deck", (LIFT_X + 1.6, LIFT_HIGH - 0.1, LIFT_Z), (1.6, 0.2, 2.0),
                  STONE))
    scene.add(box("Lift Rail", (LIFT_X, 1.5, LIFT_Z - 1.05), (1.4, 3.0, 0.1), STEEL,
                  metallic=0.8, roughness=0.4))
    scene.add(
        box("Lift", (LIFT_X, LIFT_LOW, LIFT_Z), (1.4, 0.15, 1.8), STEEL,
            metallic=0.8, roughness=0.35)
        .add(animated("lift", "lift"))
    )

    # The lamp: one entity with a glowing bulb and the light it gives.
    scene.add(
        at.Entity("Lamp")
        .add(at.Transform(position=LAMP))
        .add(at.MeshRenderer.sphere(size=0.3, color=(1.0, 0.95, 0.8, 1.0),
                                    emissive=(0.35, 0.22, 0.06), emissive_strength=4.0,
                                    glow_light=0.0))
        .add(at.PointLight(color=(1.0, 0.8, 0.5), intensity=1.0, range=9.0))
        .add(animated("lamp", "lamp"))
    )
    scene.add(box("Lamp Bracket", (LAMP[0], LAMP[1] + 0.35, LAMP[2] - 0.2), (0.08, 0.5, 0.08),
                  (0.05, 0.05, 0.05, 1.0), metallic=1.0))

    scene.add(
        at.Entity("Main Camera")
        .add(at.Transform(position=(0.5, 4.2, 8.5)))
        .add(at.Camera3D(position=(0.5, 4.2, 8.5), target=(0.0, 1.0, -1.5)))
    )
    return scene


if __name__ == "__main__":
    for name, make in CLIPS.items():
        path = os.path.join(HERE, "anims", f"{name}.clip.ron")
        make().save(path)
        print(f"wrote {path}")
    path = os.path.join(HERE, "level.ron")
    build().save(path)
    print(f"wrote {path}")
