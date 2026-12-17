#!/usr/bin/env python3
"""Writes the Pose Studio scene and its two character clips.

    python examples/oberon/pose_studio/build_level.py   # then open it in Oberon
    cargo run -p oberon --release examples/oberon/pose_studio/level.ron

Two mannequins (Quaternius' CC0 Universal Animation Library mannequin, 53
bones) on a studio floor, each playing a clip made of **bone keys** and
nothing else:

* **Waver** raises her right arm and waves (`anims/wave.clip.ron`).
* **Bower** lowers his arms and bows (`anims/bow.clip.ron`).

Bone keys hold a bone's own rotation from its parent (Euler degrees, XYZ),
like the channels of a clip made in Blender. You'd normally make them in
Oberon: select a mannequin, open the **Animation** panel, click a bone's dot
in the scene view and turn it with the Rotate gizmo. This script makes the
same keys from poses written as turns about the model's axes (see
[`pose`]), so it can describe a pose in words: "the right upper arm turns
60 degrees up about Z".
"""

import json
import math
import os
import struct

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))
MODEL = "models/mannequin.glb"

FLOOR = (0.36, 0.37, 0.4, 1.0)
WALL = (0.62, 0.6, 0.57, 1.0)

WAVER_AT = (-1.0, 0.0, 0.0)
BOWER_AT = (1.0, 0.0, 0.0)

# ----- a little quaternion maths (x, y, z, w), as glam does it ------------


def q_mul(a, b):
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return (
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    )


def q_inv(q):
    x, y, z, w = q
    return (-x, -y, -z, w)


def q_axis(axis, degrees):
    a = math.radians(degrees) / 2
    x, y, z = axis
    n = math.sqrt(x * x + y * y + z * z)
    s = math.sin(a) / n
    return (x * s, y * s, z * s, math.cos(a))


def q_euler_xyz(q):
    """Euler degrees (XYZ: x, then y, then z, about the turning axes) of q,
    as `Quat::to_euler(EulerRot::XYZ)` gives them."""
    x, y, z, w = q
    m00 = 1 - 2 * (y * y + z * z)
    m01 = 2 * (x * y - w * z)
    m02 = 2 * (x * z + w * y)
    m12 = 2 * (y * z - w * x)
    m22 = 1 - 2 * (x * x + y * y)
    b = math.asin(max(-1.0, min(1.0, m02)))
    a = math.atan2(-m12, m22)
    c = math.atan2(-m01, m00)
    return tuple(round(math.degrees(v), 3) + 0.0 for v in (a, b, c))


def q_from_euler_xyz(degrees):
    x, y, z = degrees
    return q_mul(q_mul(q_axis((1, 0, 0), x), q_axis((0, 1, 0), y)), q_axis((0, 0, 1), z))


# ----- the mannequin's skeleton ------------------------------------------


def skeleton(path=os.path.join(HERE, MODEL)):
    """Each node's name, parent and rest rotation, read from the .glb."""
    with open(path, "rb") as f:
        data = f.read()
    (length,) = struct.unpack("<I", data[12:16])
    gltf = json.loads(data[20:20 + length])
    nodes = gltf["nodes"]
    parent = {}
    for i, node in enumerate(nodes):
        for child in node.get("children", []):
            parent[child] = i
    return {
        node.get("name", f"node{i}"): {
            "parent": nodes[parent[i]].get("name") if i in parent else None,
            "rest": tuple(node.get("rotation", (0.0, 0.0, 0.0, 1.0))),
        }
        for i, node in enumerate(nodes)
    }


SKELETON = skeleton()


def rest_world(name):
    """A node's rest turn in the model."""
    node = SKELETON[name]
    above = rest_world(node["parent"]) if node["parent"] else (0.0, 0.0, 0.0, 1.0)
    return q_mul(above, node["rest"])


def pose(turns):
    """Bone keys for a pose: `turns` maps bones to (axis, degrees) turns
    about the model's axes (the mannequin faces +Z, its left is +X),
    applied after the bones above them have turned. Returns each turned
    bone's rotation from its parent, in Euler degrees."""
    posed = {}

    def world(name):
        if name is None:
            return (0.0, 0.0, 0.0, 1.0)
        if name in posed:
            return posed[name]
        node = SKELETON[name]
        carried = q_mul(world(node["parent"]), node["rest"])
        if name in turns:
            axis, degrees = turns[name]
            carried = q_mul(q_axis(axis, degrees), carried)
        posed[name] = carried
        return carried

    out = {}
    for name in turns:
        local = q_mul(q_inv(world(SKELETON[name]["parent"])), world(name))
        out[name] = q_euler_xyz(local)
    return out


X, Y, Z = (1, 0, 0), (0, 1, 0), (0, 0, 1)

# Arms down at the sides, from the T-pose.
ARMS_DOWN = {"DEF-upper_arm.L": (Z, -76.0), "DEF-upper_arm.R": (Z, 76.0)}


def key_pose(clip, time, turns, ease="in_out_sine"):
    for bone, degrees in pose(turns).items():
        clip.key(f"bone.{bone}.rotation", time, degrees, ease=ease)


def wave_clip():
    """The right arm up, the forearm swinging side to side twice a
    loop, and the head tilting with it."""
    clip = at.Clip(length=2.0, looping=True)
    for time, swing, tilt in [(0.0, 0.0, 4.0), (0.5, 40.0, -4.0), (1.0, 0.0, 4.0),
                              (1.5, 40.0, -4.0), (2.0, 0.0, 4.0)]:
        key_pose(clip, time, {
            "DEF-upper_arm.L": (Z, -76.0),
            "DEF-upper_arm.R": (Z, -55.0),
            "DEF-forearm.R": (Z, -35.0 - swing),
            "DEF-head": (Z, tilt),
        })
    clip.event(0.5, "wave")
    clip.event(1.5, "wave")
    return clip


def bow_clip():
    """Arms down, bend forward from the waist, hold, and come back up."""
    clip = at.Clip(length=3.0, looping=True)
    for time, bend in [(0.0, 0.0), (1.0, 1.0), (1.8, 1.0), (2.8, 0.0), (3.0, 0.0)]:
        key_pose(clip, time, {
            **ARMS_DOWN,
            "DEF-spine.001": (X, 28.0 * bend),
            "DEF-spine.002": (X, 18.0 * bend),
            "DEF-neck": (X, 12.0 * bend),
        })
    clip.event(1.0, "bowed")
    return clip


CLIPS = {"wave": wave_clip, "bow": bow_clip}


def box(name, position, scale, color, **surface):
    return (
        at.Entity(name)
        .add(at.Transform(position=position, scale=scale))
        .add(at.MeshRenderer.cube(size=1.0, color=color, **surface))
    )


def mannequin(name, position, clip):
    return (
        at.Entity(name)
        .add(at.Transform(position=position))
        .add(at.MeshRenderer.model(MODEL))
        .add(at.Animation(clip, play_on_start=True,
                          clip_files=[f"anims/{c}.clip.ron" for c in CLIPS]))
    )


def build():
    scene = at.Scene()
    scene.add(at.Entity("Key Light").add(at.DirectionalLight(
        direction=(-0.4, -1.0, -0.6), color=(0.95, 0.92, 0.88), ambient=0.3)))
    scene.add(at.Entity("Environment").add(at.Environment.preset("neutral")))
    scene.add(box("Floor", (0, -0.05, 0), (8, 0.1, 6), FLOOR, roughness=0.6))
    scene.add(box("Backdrop", (0, 2.0, -2.0), (8, 4.0, 0.2), WALL, roughness=0.9))
    scene.add(mannequin("Waver", WAVER_AT, "wave"))
    scene.add(mannequin("Bower", BOWER_AT, "bow"))
    scene.add(at.Entity("Camera").add(at.Camera3D(
        position=(0.0, 1.5, 4.2), target=(0.0, 1.0, 0.0), fov=45.0)))
    return scene


def main():
    os.makedirs(os.path.join(HERE, "anims"), exist_ok=True)
    for name, make in CLIPS.items():
        make().save(os.path.join(HERE, "anims", f"{name}.clip.ron"))
    build().save(os.path.join(HERE, "level.ron"))
    print("wrote", os.path.join(HERE, "level.ron"))


if __name__ == "__main__":
    main()
