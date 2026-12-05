#!/usr/bin/env python3
"""Writes Sorting Yard: collision layers sort falling balls.

    python examples/oberon/sorting_yard/build_level.py   # then open it in Oberon
    cargo run -p oberon --release examples/oberon/sorting_yard/level.ron

The **Physics** entity's Physics Settings name four collision layers (Red,
Blue, Sieve and World) and two pairs that pass through each other: red
balls fall through the Sieve (and through blue balls), blue balls rest on
it. Ghost balls stay on Default but only collide with World, so they drop
through everything onto the floor. The **Scanner** looks down through the
sieve with ``ctx.physics.raycast(..., layers=["Red"])``.
"""

import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))

RED = (0.9, 0.22, 0.2, 1.0)
BLUE = (0.2, 0.45, 0.95, 1.0)
GHOST = (0.85, 0.9, 1.0, 1.0)
SIEVE = (0.55, 0.6, 0.62, 1.0)
FLOOR = (0.24, 0.27, 0.3, 1.0)

#: The scene's layers, after Default, and the pairs that pass through.
LAYERS = ["Red", "Blue", "Sieve", "World"]
IGNORE = [("Red", "Sieve"), ("Red", "Blue")]

#: The sieve's top and the floor's top (metres).
SIEVE_TOP = 3.0
FLOOR_TOP = 0.0


def ball(name, color, collider):
    """A ball prefab's one entity."""
    e = (
        at.Entity(name)
        .add(at.Transform())
        .add(at.MeshRenderer.sphere(size=0.7, color=color, roughness=0.4))
        .add(at.RigidBody.dynamic())
        .add(collider)
    )
    e.script = "scripts/ball.py"
    return e


def write_prefabs(folder):
    """Writes ``folder/prefabs``: a red, a blue and a ghost ball."""
    prefabs = os.path.join(folder, "prefabs")
    os.makedirs(prefabs, exist_ok=True)
    balls = {
        "red_ball": ball("Red Ball", RED, at.Collider3D.ball(0.35).layer("Red")),
        "blue_ball": ball("Blue Ball", BLUE, at.Collider3D.ball(0.35).layer("Blue")),
        # On Default, but it only collides with World: it ignores the sieve
        # and every other ball.
        "ghost_ball": ball("Ghost Ball", GHOST, at.Collider3D.ball(0.35).collides_with(["World"])),
    }
    for file, entity in balls.items():
        at.Prefab(entity).save(os.path.join(prefabs, f"{file}.prefab"))


def slab(name, position, scale, color, layer):
    return (
        at.Entity(name)
        .add(at.Transform(position=position, scale=scale))
        .add(at.MeshRenderer.cube(size=1.0, color=color, roughness=0.9))
        .add(at.RigidBody.fixed())
        .add(at.Collider3D.cuboid(*scale).layer(layer))  # full size: physics ignores scale
    )


def tray(scene, prefix, top, half, color, layer, rim=0.6):
    """A square plate with low walls, its top at ``top``."""
    scene.add(slab(prefix, (0.0, top - 0.1, 0.0), (half * 2, 0.2, half * 2), color, layer))
    y = top + rim / 2
    scene.add(slab(f"{prefix} Back", (0.0, y, -half - 0.1), (half * 2 + 0.4, rim, 0.2), color, layer))
    scene.add(slab(f"{prefix} Front", (0.0, y, half + 0.1), (half * 2 + 0.4, rim, 0.2), color, layer))
    scene.add(slab(f"{prefix} Left", (-half - 0.1, y, 0.0), (0.2, rim, half * 2), color, layer))
    scene.add(slab(f"{prefix} Right", (half + 0.1, y, 0.0), (0.2, rim, half * 2), color, layer))


def build():
    scene = at.Scene()
    scene.add(
        at.Entity("Physics").add(at.PhysicsSettings(rate=60, smooth=True, layers=LAYERS, ignore=IGNORE))
    )
    scene.add(at.Entity("Environment").add(at.Environment.preset("day")))
    scene.add(
        at.Entity("Sun").add(
            at.DirectionalLight(direction=(-0.4, -1.0, -0.3), color=(1.0, 0.96, 0.9), ambient=0.3)
        )
    )
    scene.add(
        at.Entity("Camera")
        .add(at.Transform(position=(0.0, 8.0, 13.0)))
        .add(at.Camera3D(position=(0.0, 8.0, 13.0), target=(0.0, 2.0, 0.0), fov=55.0))
    )
    tray(scene, "Floor", FLOOR_TOP, 5.0, FLOOR, "World")
    tray(scene, "Sieve", SIEVE_TOP, 2.5, SIEVE, "Sieve", rim=0.5)

    dropper = (
        at.Entity("Dropper")
        .add(at.Transform(position=(0.0, 8.0, 0.0)))
        .add(at.MeshRenderer.sphere(size=0.5, color=(0.3, 0.8, 1.0, 1.0), emissive=(0.3, 0.8, 1.0),
                                    emissive_strength=1.0))
    )
    dropper.script = "scripts/dropper.py"
    dropper.attributes["interval"] = 0.5
    dropper.attributes["max_balls"] = 24
    scene.add(dropper)

    scanner = at.Entity("Scanner").add(at.Transform(position=(0.0, 7.0, 0.0)))
    scanner.script = "scripts/scanner.py"
    scene.add(scanner)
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
