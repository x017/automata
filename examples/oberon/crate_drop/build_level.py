#!/usr/bin/env python3
"""Writes Crate Drop: a Dropper that spawns crates from prefabs.

    python examples/oberon/crate_drop/build_level.py   # then open it in Oberon
    cargo run -p oberon --release examples/oberon/crate_drop/level.ron

The **Dropper**'s script (``scripts/dropper.py``) spawns
``prefabs/crate.prefab`` every ``interval`` seconds with
``ctx.scene.spawn``, and every ``gold_every``-th drop is
``prefabs/gold_crate.prefab``, a variant of the crate. Each crate is a
physics cube with a script of its own (``scripts/crate.py``), which starts
running on every spawned copy. This script writes the prefabs and the scene.
"""

import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))

WOOD = (0.62, 0.42, 0.24, 1.0)
GOLD = (1.0, 0.78, 0.22, 1.0)
FLOOR = (0.24, 0.27, 0.3, 1.0)
RIM = (0.16, 0.18, 0.2, 1.0)


def crate():
    """The crate prefab's one entity: a physics cube worth 1 point."""
    e = (
        at.Entity("Crate")
        .add(at.Transform())
        .add(at.MeshRenderer.cube(size=1.0, color=WOOD, roughness=0.8))
        .add(at.RigidBody.dynamic())
        .add(at.Collider3D.cuboid(1.0, 1.0, 1.0))
    )
    e.script = "scripts/crate.py"
    e.attributes["value"] = 1
    return e


def write_prefabs(folder):
    """Writes ``folder/prefabs``: the crate and its gold variant. Prefab
    links are relative to the asset root, so it points at ``folder``
    meanwhile."""
    at.set_asset_root(folder)
    try:
        prefabs = os.path.join(folder, "prefabs")
        os.makedirs(prefabs, exist_ok=True)
        at.Prefab(crate()).save(os.path.join(prefabs, "crate.prefab"))
        # The variant follows the crate and stores only its changes.
        gold = at.Prefab.load(os.path.join(prefabs, "crate.prefab")).instantiate(name="Gold Crate")
        gold.add(at.MeshRenderer.cube(size=1.0, color=GOLD, roughness=0.3, metallic=1.0))
        gold.attributes["value"] = 5
        at.Prefab(gold).save(os.path.join(prefabs, "gold_crate.prefab"))
    finally:
        at.set_asset_root(None)


def wall(name, position, scale):
    return (
        at.Entity(name)
        .add(at.Transform(position=position, scale=scale))
        .add(at.MeshRenderer.cube(size=1.0, color=RIM, roughness=0.9))
        .add(at.RigidBody.fixed())
        .add(at.Collider3D.cuboid(1, 1, 1))  # a unit box, scaled with the wall
    )


def build():
    scene = at.Scene()
    scene.add(at.Entity("Environment").add(at.Environment.preset("day")))
    scene.add(
        at.Entity("Sun").add(
            at.DirectionalLight(direction=(-0.4, -1.0, -0.3), color=(1.0, 0.96, 0.9), ambient=0.3)
        )
    )
    scene.add(
        at.Entity("Camera")
        .add(at.Transform(position=(0.0, 9.0, 15.0)))
        .add(at.Camera3D(position=(0.0, 9.0, 15.0), target=(0.0, 2.0, 0.0), fov=55.0))
    )
    scene.add(wall("Floor", (0.0, -0.1, 0.0), (10.0, 0.2, 10.0)))
    scene.add(wall("Back Rim", (0.0, 0.4, -5.1), (10.4, 1.0, 0.2)))
    scene.add(wall("Left Rim", (-5.1, 0.4, 0.0), (0.2, 1.0, 10.0)))
    scene.add(wall("Right Rim", (5.1, 0.4, 0.0), (0.2, 1.0, 10.0)))
    dropper = (
        at.Entity("Dropper")
        .add(at.Transform(position=(0.0, 8.0, 0.0)))
        .add(at.MeshRenderer.sphere(size=0.5, color=(0.3, 0.8, 1.0, 1.0), emissive=(0.3, 0.8, 1.0),
                                    emissive_strength=1.0))
    )
    dropper.script = "scripts/dropper.py"
    dropper.attributes["interval"] = 0.4
    dropper.attributes["gold_every"] = 5
    dropper.attributes["max_crates"] = 30
    scene.add(dropper)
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
