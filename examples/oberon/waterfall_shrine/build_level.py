#!/usr/bin/env python3
"""Writes the Waterfall Shrine scene: big particle effects in one place.

    python examples/oberon/waterfall_shrine/build_level.py   # then open it in Oberon
    cargo run -p oberon --release examples/oberon/waterfall_shrine/level.ron

Three effects at dusk, each a Particle Emitter:

- A **waterfall** pours off the cliff: the "waterfall" preset, thousands of
  particles at once. Its Simulation is Auto, and with that many particles
  Auto runs it on the GPU (on the CPU where the GPU can't). Past 30 m it
  thins out and past 150 m it stops (its LOD and Cull Distance). Mist rises
  where it lands and spray kicks up off the pool.
- A **brazier** burns by the shrine steps, with a Point Light in the fire.
- A **ward** glows on the rune circle (the "spell" preset), and a script
  casts a flare from it every few seconds with
  `ctx.particles.burst("effects/flare.particles", ...)`. The flare is an
  effect file: open it from the Files panel to change it in the Particle
  editor.
"""

import math
import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))
FLARE = os.path.join("effects", "flare.particles")

GRASS = (0.13, 0.18, 0.11, 1.0)
ROCK = (0.3, 0.29, 0.28, 1.0)
WET_ROCK = (0.17, 0.17, 0.18, 1.0)
WATER = (0.05, 0.12, 0.16, 1.0)
STONE = (0.5, 0.48, 0.44, 1.0)
BRONZE = (0.36, 0.24, 0.12, 1.0)
RUNE = (0.08, 0.08, 0.1, 1.0)

CLIFF_TOP = 6.0
LIP = (0.0, CLIFF_TOP, -2.45)  # where the water leaves the cliff
BRAZIER = (-3.2, 0.0, 1.6)
WARD = (2.8, 0.0, 1.4)


def r4(v):
    """Rounded, so the saved level is the same on every platform's maths
    library."""
    return round(v, 4)


def box(name, position, scale, color, rotation=(0.0, 0.0, 0.0), **surface):
    return (
        at.Entity(name)
        .add(at.Transform(position=position, scale=scale, rotation_euler=rotation))
        .add(at.MeshRenderer.cube(size=1.0, color=color, **surface))
    )


def disc(name, position, radius, color, **surface):
    return (
        at.Entity(name)
        .add(at.Transform(position=position, scale=(1.0, 0.01, 1.0)))
        .add(at.MeshRenderer.sphere(size=radius * 2, color=color, **surface))
    )


def flare():
    """The ward's flare: a one-off burst of violet stars, saved as an effect
    file so the Particle editor can change it."""
    return at.ParticleEmitter.preset(
        "starburst",
        color=(1.2, 0.5, 2.6, 1.0),
        color_end=(0.5, 0.2, 2.0, 0.0),
        gradient=[],
        burst=70,
        speed=(1.5, 3.5),
        gravity=-0.5,
        sprite="star",
    )


def build():
    scene = at.Scene()
    scene.add(
        at.Entity("Sun").add(
            at.DirectionalLight(
                direction=(0.5, -0.6, -0.4), color=(1.0, 0.62, 0.42), ambient=0.12
            )
        )
    )
    scene.add(at.Entity("Environment").add(at.Environment.preset("dusk")))
    scene.add(box("Ground", (0, -0.1, 3), (40, 0.2, 18), GRASS, roughness=0.95))

    # The cliff the water pours off, wet and dark behind the falls.
    scene.add(box("Cliff", (0, CLIFF_TOP / 2 - 0.2, -5.5), (14, CLIFF_TOP + 0.4, 6), ROCK,
                  roughness=0.9))
    scene.add(box("Wet Rock", (0, CLIFF_TOP / 2, -2.49), (2.8, CLIFF_TOP, 0.02), WET_ROCK,
                  roughness=0.25))
    scene.add(box("River", (0, CLIFF_TOP + 0.01, -4.5), (2.4, 0.04, 4.0), WATER,
                  roughness=0.05))
    for i, x in enumerate((-4.6, -2.3, 2.4, 4.4), start=1):
        scene.add(box(f"Boulder {i}", (x, 0.35, -2.0 + 0.2 * (i % 2)), (1.1, 0.8, 0.9), ROCK,
                      rotation=(0.0, r4(0.4 * i), 0.0), roughness=0.9))

    # The plunge pool. The waterfall's particles fall into it and vanish
    # under its surface.
    scene.add(box("Pool", (0, -0.05, -0.6), (6.0, 0.12, 3.6), WATER, roughness=0.04,
                  metallic=0.0))

    lx, ly, lz = LIP
    scene.add(
        at.Entity("Waterfall")
        .add(at.Transform(position=(lx, ly, lz)))
        .add(at.ParticleEmitter.preset("waterfall"))
    )
    scene.add(
        at.Entity("Mist")
        .add(at.Transform(position=(lx, 0.3, lz + 0.6)))
        .add(at.ParticleEmitter.preset(
            "smoke",
            rate=14.0,
            shape="box",
            shape_size=(1.4, 0.1, 0.5),
            color=(0.8, 0.86, 0.9, 0.18),
            color_end=(0.9, 0.93, 0.96, 0.0),
            size=(0.8, 2.6),
            gravity=-0.25,
            lifetime=(2.5, 4.0),
        ))
    )
    scene.add(
        at.Entity("Spray")
        .add(at.Transform(position=(lx, 0.05, lz + 0.35)))
        .add(at.ParticleEmitter.preset(
            "splash",
            rate=60.0,
            burst=0,
            one_shot=False,
            shape="box",
            shape_size=(1.2, 0.05, 0.25),
            speed=(1.0, 2.6),
            size=(0.06, 0.18),
        ))
    )

    # The shrine: steps, and a stone gate between the brazier and the ward.
    for i in range(3):
        scene.add(box(f"Step {i + 1}", (0, 0.1 + 0.2 * i, 4.2 - 0.5 * i),
                      (4.0 - 0.6 * i, 0.2, 1.4), STONE, roughness=0.8))
    for side, x in (("Left", -1.3), ("Right", 1.3)):
        scene.add(box(f"Gate Post {side}", (x, 1.9, 2.9), (0.35, 3.0, 0.35), STONE))
    scene.add(box("Gate Beam", (0, 3.5, 2.9), (3.4, 0.3, 0.45), STONE))

    # The brazier: a bronze bowl on a pillar, burning.
    bx, by, bz = BRAZIER
    scene.add(box("Brazier Pillar", (bx, 0.45, bz), (0.4, 0.9, 0.4), STONE))
    scene.add(
        at.Entity("Brazier Bowl")
        .add(at.Transform(position=(bx, 0.98, bz), scale=(1.0, 0.4, 1.0)))
        .add(at.MeshRenderer.sphere(size=0.7, color=BRONZE, metallic=0.8, roughness=0.4))
    )
    scene.add(
        at.Entity("Brazier Fire")
        .add(at.Transform(position=(bx, by + 1.08, bz)))
        .add(at.ParticleEmitter.preset("fire", rate=45.0, shape_size=(0.22, 0.05, 0.22)))
    )
    scene.add(
        at.Entity("Brazier Light")
        .add(at.Transform(position=(bx, by + 1.7, bz)))
        .add(at.PointLight(color=(1.0, 0.55, 0.22), intensity=3.0, range=9.0, radius=0.2))
    )

    # The ward: a rune circle with a spell turning above it.
    wx, wy, wz = WARD
    scene.add(disc("Rune Circle", (wx, wy + 0.01, wz), 1.0, RUNE, emissive=(0.5, 0.25, 1.0),
                   emissive_strength=0.6, glow_light=0.0))
    for i in range(6):
        a = i / 6 * math.tau
        scene.add(box(f"Rune Stone {i + 1}",
                      (r4(wx + math.cos(a) * 1.15), 0.18, r4(wz + math.sin(a) * 1.15)),
                      (0.16, 0.36, 0.16), STONE, rotation=(0.0, r4(a), 0.0)))
    ward = (
        at.Entity("Ward")
        .add(at.Transform(position=(wx, wy + 0.15, wz)))
        .add(at.ParticleEmitter.preset("spell"))
    )
    ward.script = "scripts/cast.py"
    scene.add(ward)
    scene.add(
        at.Entity("Ward Light")
        .add(at.Transform(position=(wx, wy + 1.0, wz)))
        .add(at.PointLight(color=(0.6, 0.35, 1.0), intensity=1.6, range=6.0, radius=0.3))
    )

    scene.add(
        at.Entity("Main Camera")
        .add(at.Transform(position=(0.0, 2.6, 9.0)))
        .add(at.Camera3D(position=(0.0, 2.6, 9.0), target=(0.0, 2.2, -1.0)))
    )
    return scene


def save():
    path = os.path.join(HERE, "level.ron")
    build().save(path)
    flare().save(os.path.join(HERE, FLARE))
    return path


if __name__ == "__main__":
    print(f"wrote {save()}")
