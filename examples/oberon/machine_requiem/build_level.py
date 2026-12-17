#!/usr/bin/env python3
"""Builds Machine Requiem's arena.

    python examples/oberon/machine_requiem/build_level.py

It writes ``level.ron`` next to this file (the file ``main.py`` plays).
Building the scene in code is optional: the result is an ordinary scene
file, editable in Oberon like any other.
"""

import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))

# A washed-out machine city: concrete, dust and one cold moon.
CONCRETE = (0.40, 0.38, 0.34, 1.0)
PALE_CONCRETE = (0.46, 0.44, 0.39, 1.0)
DARK_CONCRETE = (0.28, 0.27, 0.25, 1.0)
RUST = (0.42, 0.34, 0.27, 1.0)
SUN_DIRECTION = (-0.42, -0.62, -0.36)


def environment():
    """The NieR-ish look: hazy, desaturated, grainy, soft-eyed."""
    return at.Environment(
        sky_color=(0.68, 0.66, 0.60),
        ground_color=(0.42, 0.40, 0.34),
        background=(0.56, 0.55, 0.50),
        exposure=1.25,
        tonemapping="aces",
        fog=True,
        fog_color=(0.56, 0.55, 0.50),
        fog_density=0.010,
        fog_start=10.0,
        sky=True,
        zenith_color=(0.42, 0.46, 0.50),
        sun_size=3.0,
        sun_glow=1.2,
        clouds=0.45,
        lens_flare=0.6,
        ambient_occlusion=1.0,
        fog_height=2.5,
        fog_falloff=0.2,
        fog_sun=1.2,
        god_rays=1.0,
        depth_of_field=0.35,
        focus_distance=0.0,
        focus_range=8.0,
        rim_light=0.15,
        bloom=1.6,
        contrast=0.95,
        saturation=0.65,
        temperature=0.04,
        lift=(0.04, 0.04, 0.045),
        gain=(1.10, 1.08, 1.04),
        vignette=0.35,
        grain=0.16,
        chromatic_aberration=0.18,
        wind=0.25,
        wind_direction=120.0,
    )


def box(scene, name, position, scale, color, *, collider=True, emissive=(0, 0, 0),
        emissive_strength=1.0, glow_light=1.0, roughness=0.85, metallic=0.0,
        script=None, attributes=None):
    """One static blockout box (with an optional script and attributes)."""
    entity = (
        at.Entity(name)
        .add(at.Transform(position=position, scale=scale))
        .add(at.MeshRenderer.cube(1.0, color=color, roughness=roughness,
                                 metallic=metallic, emissive=emissive,
                                 emissive_strength=emissive_strength,
                                 glow_light=glow_light))
    )
    if collider:
        entity.add(at.RigidBody.fixed()).add(at.Collider3D.cuboid(1, 1, 1))
    if script is not None:
        entity.script = script
    for key, value in (attributes or {}).items():
        entity.attributes[key] = value
    scene.add(entity)
    return entity


def build():
    scene = at.Scene()
    scene.add(at.Entity("Sun").add(
        at.DirectionalLight(direction=SUN_DIRECTION, color=(1.0, 0.93, 0.82),
                            ambient=0.45, shadows=True)))
    scene.add(at.Entity("Environment").add(environment()))

    # The plaza.
    box(scene, "Ground", (0, -0.2, 0), (64, 0.4, 64), CONCRETE)
    # Arena walls (the machines come from beyond them).
    box(scene, "Wall North", (0, 4, -32), (64, 8, 2), DARK_CONCRETE)
    box(scene, "Wall South", (0, 4, 32), (64, 8, 2), DARK_CONCRETE)
    box(scene, "Wall East", (32, 4, 0), (2, 8, 64), DARK_CONCRETE)
    box(scene, "Wall West", (-32, 4, 0), (2, 8, 64), DARK_CONCRETE)

    # Broken towers ringing the plaza (outside the fighting ground).
    towers = [
        ("Tower A", (-24, 6, -22), (8, 12, 8), PALE_CONCRETE),
        ("Tower B", (22, 4.5, -24), (6, 9, 7), CONCRETE),
        ("Tower C", (25, 7, 18), (9, 14, 8), PALE_CONCRETE),
        ("Tower D", (-25, 5, 20), (7, 10, 9), CONCRETE),
        ("Tower E", (-14, 2.5, -27), (5, 5, 5), DARK_CONCRETE),
        ("Tower F", (14, 3, 26), (6, 6, 5), DARK_CONCRETE),
        ("Pillar A", (23, 3, -2), (2.5, 6, 2.5), RUST),
        ("Pillar B", (-23, 2.5, 4), (2.2, 5, 2.2), RUST),
    ]
    for name, position, scale, color in towers:
        box(scene, name, position, scale, color)

    # A collapsed arch and rubble: cover that never blocks the centre.
    box(scene, "Arch Left", (-27, 3, 4), (2, 6, 2), PALE_CONCRETE)
    box(scene, "Arch Right", (-21, 3, 4), (2, 6, 2), PALE_CONCRETE)
    box(scene, "Arch Top", (-24, 5.7, 4), (8, 1.2, 2), PALE_CONCRETE)
    rubble = [
        (-20, 0.5, -6, (3, 1, 2)),
        (20, 0.6, 6, (4, 1.2, 2.5)),
        (-6, 0.4, -24, (3, 0.8, 2)),
        (8, 0.4, 24, (3, 0.8, 3)),
        (26, 0.5, -12, (2, 1, 3)),
    ]
    for i, (x, y, z, scale) in enumerate(rubble):
        box(scene, f"Rubble {i + 1}", (x, y, z), scale, DARK_CONCRETE)

    # The dead moon, hanging over everything.
    scene.add(
        at.Entity("Moon")
        .add(at.Transform(position=(-70, 55, -110), scale=(18, 18, 18)))
        .add(at.MeshRenderer.sphere(1.0, color=(0.92, 0.90, 0.84, 1.0),
                                   roughness=1.0,
                                   emissive=(0.8, 0.8, 0.74),
                                   emissive_strength=1.4, glow_light=0.0))
    )

    # Glowing "data flowers": the machines' little gardens.
    flowers = [(-9, 0.3, -6), (10, 0.3, -4), (-4, 0.3, 11), (6, 0.3, 9),
               (-16, 0.3, 12), (16, 0.3, -10)]
    for i, (x, y, z) in enumerate(flowers):
        box(scene, f"Data Flower {i + 1}", (x, y, z), (0.25, 0.6, 0.25),
            (0.3, 0.8, 0.9, 1.0), collider=False,
            emissive=(0.2, 0.8, 1.0), emissive_strength=3.0, glow_light=6.0)

    # Player: Echo, a blade android with a character controller.
    # The CC0 model stands on its origin (feet), so the entity sits on the
    # ground and the capsule is offset up to match the model. The collider
    # scales with the model, so its sizes are in the model's units: metres
    # divided by the scale.
    scale = 1.31
    player = (
        at.Entity("Player")
        .add(at.Transform(position=(0, 0, 8), scale=(scale, scale, scale)))
        .add(at.MeshRenderer.model("models/echo.glb"))
        .add(at.RigidBody.kinematic_position())
        .add(at.Collider3D.capsule(0.6 / scale, 0.3 / scale)
             .offset(0.0, 0.9 / scale, 0.0).layer("Player"))
        .add(at.CharacterController(snap_to_ground=0.3, offset=0.05))
        .add(at.CharacterVelocity())
        .add(at.Animation(clip="CharacterArmature|Idle_Sword"))
    )
    player.script = "scripts/player.py"
    player.attributes["health"] = 100
    player.attributes["max_health"] = 100
    scene.add(player)

    # Echo's blade: the sword is the model's own, held by its "Weapon"
    # bone. This rides that bone with a hit volume up the blade (the bone's
    # +Y runs along it; the blade is about 1.4 m at Echo's size), switched
    # on and off by the slash's animation events (models/echo.glb.import.ron).
    # It belongs to the Player, so scripts/player.py hears its hits.
    scene.add(
        at.Entity("Blade")
        .add(at.Transform(position=(0.0, 0.8, 0.0)))
        .add(at.Attach("Player", bone="Weapon"))
        .add(at.HitVolume.capsule(0.5, 0.2, name="blade", on_event="slash_on",
                                  off_event="slash_off", layer="PlayerHits",
                                  collides_with=["Enemies"]))
    )

    # The pod: a little support drone, hovering at Echo's shoulder.
    scene.add(
        at.Entity("Pod")
        .add(at.Transform(position=(-0.6, 2.3, 8.2)))
        .add(at.MeshRenderer.model("models/pod.glb"))
    )

    # Machines and Echo pass through each other: being body-blocked by a
    # crowd (or shoved into a wall by the boss) was what made close combat
    # feel broken. They still share the world's collisions.
    # Attacks have layers of their own: Echo's blade and pod shots
    # (PlayerHits) reach machines, never Echo; the machines' blows and shots
    # (EnemyHits) reach Echo, never a machine. Everything else (the level)
    # is on Default.
    scene.add(at.Entity("Physics").add(
        at.PhysicsSettings(layers=["Enemies", "Player", "PlayerHits", "EnemyHits"],
                           ignore=[("Enemies", "Player"),
                                   ("PlayerHits", "Player"),
                                   ("PlayerHits", "PlayerHits"),
                                   ("EnemyHits", "Enemies"),
                                   ("EnemyHits", "EnemyHits"),
                                   ("PlayerHits", "EnemyHits")])))

    # Third-person camera, driven by scripts/camera.py.
    camera = (
        at.Entity("Camera")
        .add(at.Transform(position=(0, 5, 15.5)))
        .add(at.Camera3D(position=(0, 5, 15.5), target=(0, 1.5, 8), fov=62))
    )
    camera.script = "scripts/camera.py"
    scene.add(camera)

    # The mission director: waves, score, banners.
    rules = at.Entity("Rules").add(at.Transform(position=(0, 0, 0)))
    rules.script = "scripts/rules.py"
    scene.add(rules)
    return scene


if __name__ == "__main__":
    import sys

    out = sys.argv[1] if len(sys.argv) > 1 else HERE
    path = os.path.join(out, "level.ron")
    build().save(path)
    print(f"wrote {path}")
