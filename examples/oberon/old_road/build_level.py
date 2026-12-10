#!/usr/bin/env python3
"""Writes The Old Road: a third-person walk from a ruined fort, down an old
road, into a burnt wood, across a streamed world.

    python examples/oberon/old_road/build_level.py   # then open it in Oberon
    cargo run -p oberon --release examples/oberon/old_road/level.ron

The world is 256 by 128 metres, eight cells of 64 m (``old_road.world.ron``
and ``old_road/<x>_<z>.cell.ron``). The west half is **the Ruins**: pieces of
an old fort round a courtyard, a statue, and a training yard. The east half
is **the Burnt Wood**: dead trees standing and fallen, stumps and dry
branches, and a clearing with more training dummies. The road joins them.
Only the cells near the Wayfarer are loaded; the others show baked
stand-ins on the skyline.

``level.ron`` holds what's always there: the sky, the sun, the Wayfarer and
her fists, the camera, the world streamer, invisible walls round the edge
and the game's rules (``scripts/game.py``). Everything else is in the
cells. This script writes them all, and bakes the stand-ins.

The scenery is Poly Haven's (CC0), packed small by ``pack_assets.py``; the
Wayfarer and the dummies are Quaternius' CC0 mannequin. See ``CREDITS.md``.
"""

import math
import os
import random

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))
WORLD = "old_road.world.ron"
LEVEL = "level.ron"
MODEL = "models/mannequin.glb"

CELL = 64.0
CELLS = [(x, z) for z in range(2) for x in range(4)]
WIDTH, DEPTH = 4 * CELL, 2 * CELL
RESOLUTION = 33  # height samples a side: one every 2 m
LOAD_DISTANCE = 72.0  # cells load when the Wayfarer is this near them
FAR_DISTANCE = 400.0  # stand-ins show this far
WOOD_X = 2 * CELL  # where the Burnt Wood begins

# The old road, west to east, and where it widens into places.
ROAD = [(10.0, 58.0), (30.0, 60.0), (48.0, 62.0), (72.0, 58.0), (100.0, 63.0),
        (128.0, 66.0), (156.0, 60.0), (186.0, 63.0), (214.0, 60.0), (246.0, 58.0)]
ROAD_HALF_WIDTH = 2.6
COURTYARD = (48.0, 84.0, 17.0)  # centre x, z and radius: the fort's yard
CLEARING = (204.0, 40.0, 13.0)  # in the Burnt Wood

SPAWN = (24.0, 59.4)  # x, z: where the Wayfarer starts, facing east
PLAYER_COLOR = (0.26, 0.31, 0.38, 1.0)  # a slate suit
DUMMY_COLOR = (0.78, 0.66, 0.5, 1.0)  # canvas

# Training dummies: name, x, z, which way they face (degrees), group.
DUMMIES = [
    ("Yard Dummy 1", 41.0, 80.0, 150.0, "yard"),
    ("Yard Dummy 2", 48.5, 75.5, 180.0, "yard"),
    ("Yard Dummy 3", 56.0, 81.0, 210.0, "yard"),
    ("Clearing Dummy 1", 196.0, 36.0, 20.0, "clearing"),
    ("Clearing Dummy 2", 207.0, 31.0, -10.0, "clearing"),
    ("Clearing Dummy 3", 213.0, 45.0, -60.0, "clearing"),
]
DUMMY_HEALTH = 3

GROUND_LAYERS = [
    at.TerrainLayer((0.85, 0.9, 0.75), "ground/grass.jpg", 4.0),
    at.TerrainLayer((0.9, 0.9, 0.9), "ground/rocky.jpg", 6.0),
    at.TerrainLayer((0.9, 0.9, 0.9), "ground/road.jpg", 3.0),
    at.TerrainLayer((0.75, 0.7, 0.65), "ground/forest_floor.jpg", 4.0),
]
GRASS, ROCK, ROAD_LAYER, FOREST = 0, 1, 2, 3


# ----- the shape of the land ----------------------------------------------------


def smoothstep(edge0, edge1, x):
    t = max(0.0, min(1.0, (x - edge0) / (edge1 - edge0)))
    return t * t * (3.0 - 2.0 * t)


def road_distance(x, z):
    """Metres from (x, z) to the road's centre line."""
    best = 1e9
    for (ax, az), (bx, bz) in zip(ROAD, ROAD[1:]):
        dx, dz = bx - ax, bz - az
        t = max(0.0, min(1.0, ((x - ax) * dx + (z - az) * dz) / (dx * dx + dz * dz)))
        best = min(best, math.hypot(x - ax - t * dx, z - az - t * dz))
    return best


def road_level(x):
    """How high the road runs at ``x``: a long gentle swell."""
    return 0.9 * math.sin(x * 0.024) + 0.4 * math.sin(x * 0.061 + 1.3)


def rolling(x, z):
    """The lie of the land before the road and the places cut into it."""
    h = (1.4 * math.sin(x * 0.043 + 0.7) * math.cos(z * 0.051 - 0.4)
         + 0.7 * math.sin(x * 0.107 + z * 0.073)
         + 0.35 * math.sin(x * 0.23 - z * 0.19 + 2.0))
    # Hills along the long sides of the world, so it ends in a skyline.
    return h + 11.0 * smoothstep(26.0, 0.0, min(z, DEPTH - z)) ** 1.5


def end_hill(x):
    """The hills at the two ends, which the road climbs into and is lost."""
    return 12.0 * smoothstep(22.0, 0.0, min(x, WIDTH - x)) ** 1.5


def height(x, z):
    """The ground's height at world (x, z)."""
    h = rolling(x, z)
    level = road_level(x)
    for cx, cz, r in (COURTYARD, CLEARING):
        flat = smoothstep(r + 8.0, r, math.hypot(x - cx, z - cz))
        h += (road_level(cx) - h) * flat
    near_road = smoothstep(ROAD_HALF_WIDTH + 6.0, ROAD_HALF_WIDTH + 0.5, road_distance(x, z))
    return h + (level - h) * near_road + end_hill(x)


def slope(x, z):
    """The steepness at (x, z), in degrees."""
    e = 1.0
    gx = (height(x + e, z) - height(x - e, z)) / (2 * e)
    gz = (height(x, z + e) - height(x, z - e)) / (2 * e)
    return math.degrees(math.atan(math.hypot(gx, gz)))


def cell_of(x, z):
    return (int(x // CELL), int(z // CELL))


# ----- cells: ground --------------------------------------------------------------


def ground(cell):
    """The cell's terrain, shaped and painted, and its grass."""
    cx, cz = cell
    ox, oz = (cx + 0.5) * CELL, (cz + 0.5) * CELL
    terrain = at.Terrain(size=CELL, resolution=RESOLUTION, layers=GROUND_LAYERS, roughness=0.95)
    terrain = terrain.shape(lambda x, z: height(ox + x, oz + z))
    spacing = CELL / (RESOLUTION - 1)
    for j in range(RESOLUTION):
        for i in range(RESOLUTION):
            x, z = ox - CELL / 2 + i * spacing, oz - CELL / 2 + j * spacing
            local = (x - ox, z - oz)
            woods = smoothstep(WOOD_X - 14.0, WOOD_X + 10.0, x)
            if woods > 0.05:
                terrain = terrain.paint(FOREST, local, spacing, woods)
            steep = smoothstep(14.0, 26.0, slope(x, z))
            if steep > 0.05:
                terrain = terrain.paint(ROCK, local, spacing, steep)
            road = smoothstep(ROAD_HALF_WIDTH + 1.2, ROAD_HALF_WIDTH - 0.8, road_distance(x, z))
            yard = smoothstep(COURTYARD[2] - 2.0, COURTYARD[2] - 6.0,
                              math.hypot(x - COURTYARD[0], z - COURTYARD[1]))
            if max(road, yard * 0.85) > 0.05:
                terrain = terrain.paint(ROAD_LAYER, local, spacing, max(road, yard * 0.85))
    yield (
        at.Entity(f"Ground {cx} {cz}")
        .add(at.Transform(position=(ox, 0.0, oz)))
        .add(terrain)
    )

    woods = cx * CELL >= WOOD_X
    grass = at.Grass(
        area=(CELL, CELL),
        density=14.0 if woods else 34.0,
        height=0.45 if woods else 0.55,
        base_color=(0.16, 0.13, 0.06) if woods else (0.08, 0.14, 0.04),
        tip_color=(0.52, 0.44, 0.25) if woods else (0.36, 0.46, 0.16),
        color_variation=0.4,
        draw_distance=45.0,
        seed=cx * 7 + cz,
        follow_terrain=True,
    )
    for x in range(int(cx * CELL), int((cx + 1) * CELL) + 1, 2):
        for z in range(int(cz * CELL), int((cz + 1) * CELL) + 1, 2):
            inside_yard = math.hypot(x - COURTYARD[0], z - COURTYARD[1]) < COURTYARD[2] - 3
            if road_distance(x, z) < ROAD_HALF_WIDTH + 0.5 or inside_yard:
                grass = grass.erase((x - ox, 0.0, z - oz), 1.6)
    yield (
        at.Entity(f"Grass {cx} {cz}")
        .add(at.Transform(position=(ox, 0.0, oz)))
        .add(grass)
    )


# ----- cells: things --------------------------------------------------------------


def prop(name, model, x, z, yaw=0.0, scale=1.0, tilt=(0.0, 0.0), sink=0.0, collider="hull",
         y=None):
    """A model on the ground at (x, z). ``collider`` is "hull" (its convex
    hull), "mesh" (every triangle: walls with doorways), or None."""
    base = height(x, z) if y is None else y
    entity = (
        at.Entity(name)
        .add(at.Transform(position=(x, base - sink, z),
                          rotation_euler=(math.radians(tilt[0]), math.radians(yaw),
                                          math.radians(tilt[1])),
                          scale=(scale, scale, scale)))
        .add(at.MeshRenderer.model(model))
    )
    if collider == "hull":
        entity.add(at.Collider3D.convex_hull(model))
    elif collider == "mesh":
        entity.add(at.Collider3D.mesh(model))
    return entity


def fort():
    """The ruined fort round the courtyard, its gate facing the road."""
    yield prop("Fort Tower", "models/fort_tower.gltf", 32.0, 101.0, sink=0.6, collider="mesh")
    yield prop("Fort West Wall", "models/fort_wall.gltf", 27.0, 70.0, sink=0.5, collider="mesh")
    yield prop("Fort West Wall 2", "models/fort_wall.gltf", 27.0, 84.5, sink=0.5,
               collider="mesh")
    yield prop("Fort North Wall", "models/fort_wall.gltf", 39.5, 102.5, yaw=90.0, sink=0.5,
               collider="mesh")
    yield prop("Fort North End", "models/fort_wall_end.gltf", 54.0, 102.5, yaw=90.0, sink=0.5,
               collider="mesh")
    yield prop("Fort East Corner", "models/fort_corner.gltf", 64.0, 96.0, yaw=180.0, sink=0.5,
               collider="mesh")
    yield prop("Fort East Wall", "models/fort_wall_end.gltf", 66.0, 74.0, sink=0.7,
               tilt=(0.0, -4.0), collider="mesh")
    yield prop("Fort Stairs", "models/fort_stairs.gltf", 31.2, 71.0, sink=0.4, collider="mesh")
    yield prop("Fort Gate", "models/fort_gate.gltf", 44.5, 68.4, yaw=90.0, sink=0.4,
               collider="mesh")
    yield prop("Fort South End", "models/fort_wall_end.gltf", 52.0, 70.2, yaw=90.0, sink=0.9,
               tilt=(3.0, 0.0), collider="mesh")
    yield prop("Statue", "models/statue.gltf", 48.0, 90.0, yaw=180.0, scale=1.6)
    yield prop("Fire Pit", "models/fire_pit.gltf", 58.0, 88.0, collider=None)


def scattered(rng, count, area, keep_clear, make):
    """``count`` things placed at random in ``area`` (x0, x1, z0, z1), away
    from the road, the courtyard and the clearing by ``keep_clear`` metres."""
    placed = 0
    tries = 0
    while placed < count and tries < count * 40:
        tries += 1
        x = rng.uniform(area[0], area[1])
        z = rng.uniform(area[2], area[3])
        if road_distance(x, z) < ROAD_HALF_WIDTH + keep_clear:
            continue
        if any(math.hypot(x - cx, z - cz) < r + keep_clear for cx, cz, r in (COURTYARD, CLEARING)):
            continue
        placed += 1
        yield make(placed, x, z)


def ruins_scenery(rng):
    """Boulders and outcrops on the slopes round the fort."""
    yield from scattered(rng, 16, (4.0, WOOD_X - 8.0, 6.0, DEPTH - 6.0), 3.0,
                         lambda i, x, z: prop(f"Boulder {i}", "models/boulder.gltf", x, z,
                                              yaw=rng.uniform(0, 360),
                                              scale=rng.uniform(0.8, 2.2), sink=0.3))
    yield from scattered(rng, 7, (4.0, WOOD_X - 8.0, 4.0, DEPTH - 4.0), 6.0,
                         lambda i, x, z: prop(f"Outcrop {i}", "models/boulder.gltf", x, z,
                                              yaw=rng.uniform(0, 360),
                                              scale=rng.uniform(2.6, 3.6), sink=0.9))
    yield from scattered(rng, 5, (60.0, WOOD_X - 4.0, 6.0, DEPTH - 6.0), 2.0,
                         lambda i, x, z: prop(f"Old Stump {i}", "models/stump.gltf", x, z,
                                              yaw=rng.uniform(0, 360),
                                              scale=rng.uniform(1.0, 1.6), sink=0.1))


def snag(rng, i, x, z):
    """A dead tree still standing: a scanned trunk stood on its end."""
    if rng.random() < 0.6:
        return prop(f"Dead Tree {i}", "models/dead_tree_2.gltf", x, z,
                    yaw=rng.uniform(0, 360), scale=rng.uniform(1.6, 2.6),
                    tilt=(rng.uniform(-6, 6), 90.0 + rng.uniform(-6, 6)), sink=0.4)
    return prop(f"Dead Pole {i}", "models/dead_tree.gltf", x, z,
                yaw=rng.uniform(0, 360), scale=rng.uniform(2.4, 3.6),
                tilt=(rng.uniform(-4, 4), 90.0 + rng.uniform(-4, 4)), sink=0.3)


def wood_scenery(rng):
    """The Burnt Wood: standing dead trees, fallen ones, stumps, branches."""
    area = (WOOD_X - 6.0, WIDTH - 4.0, 4.0, DEPTH - 4.0)
    yield from scattered(rng, 70, area, 2.0, lambda i, x, z: snag(rng, i, x, z))
    yield from scattered(rng, 18, area, 1.5,
                         lambda i, x, z: prop(f"Fallen Tree {i}", "models/dead_tree.gltf", x, z,
                                              yaw=rng.uniform(0, 360),
                                              scale=rng.uniform(1.2, 2.0), sink=0.08))
    yield from scattered(rng, 26, area, 1.0,
                         lambda i, x, z: prop(f"Stump {i}", "models/stump.gltf", x, z,
                                              yaw=rng.uniform(0, 360),
                                              scale=rng.uniform(0.9, 1.5), sink=0.08))
    yield from scattered(rng, 40, area, 0.5,
                         lambda i, x, z: prop(f"Branches {i}", "models/branches.gltf", x, z,
                                              yaw=rng.uniform(0, 360),
                                              scale=rng.uniform(1.0, 1.8), collider=None))
    yield from scattered(rng, 8, area, 3.0,
                         lambda i, x, z: prop(f"Mossy Rocks {i}", "models/mossy_rocks.gltf",
                                              x, z, yaw=rng.uniform(0, 360),
                                              scale=rng.uniform(0.5, 0.9), sink=0.25))
    # Logs and stumps round the clearing to sit on.
    cx, cz, r = CLEARING
    for i, angle in enumerate((40.0, 160.0, 280.0), start=1):
        a = math.radians(angle)
        yield prop(f"Clearing Log {i}", "models/dead_tree.gltf", cx + (r - 2) * math.cos(a),
                   cz + (r - 2) * math.sin(a), yaw=-angle, scale=1.3, sink=0.1)


def dummy(name, x, z, facing, group):
    """A training dummy: the mannequin in canvas. It's solid, so fists and
    shots strike it; ``scripts/dummy.py`` makes it reel and fall."""
    entity = (
        at.Entity(name)
        .add(at.Transform(position=(x, height(x, z), z),
                          rotation_euler=(0.0, math.radians(facing), 0.0)))
        .add(at.MeshRenderer.model(MODEL, color=DUMMY_COLOR))
        .add(at.Animation("Idle_Loop", speed=0.6, play_on_start=True))
        .add(at.Collider3D.capsule(0.55, 0.3).offset(0.0, 0.9, 0.0))
    )
    entity.script = "scripts/dummy.py"
    entity.attributes["health"] = DUMMY_HEALTH
    entity.attributes["group"] = group
    return entity


def cell_contents():
    """``{cell: [entities]}`` for the whole world."""
    cells = {cell: [] for cell in CELLS}

    def put(entity):
        x, _, z = entity.components()[0].position
        cells[cell_of(x, z)].append(entity)

    for cell in CELLS:
        for entity in ground(cell):
            cells[cell].append(entity)
    for entity in fort():
        put(entity)
    rng = random.Random(7)
    for entity in ruins_scenery(rng):
        put(entity)
    for entity in wood_scenery(random.Random(11)):
        put(entity)
    for name, x, z, facing, group in DUMMIES:
        put(dummy(name, x, z, facing, group))
    return cells


# ----- the main scene -------------------------------------------------------------


def stone_prefab():
    """A thrown stone: arcs, bounces and rolls to a stop."""
    return (
        at.Entity("Stone")
        .add(at.Transform(scale=(3.0, 3.0, 3.0)))
        .add(at.MeshRenderer.model("models/stone.gltf"))
        .add(at.Projectile(16.0, radius=0.12, gravity=1.0, drag=0.05, lifetime=6.0,
                           on_contact="bounce", bounces=3, restitution=0.35, push=3.0,
                           name="stone"))
    )


def bolt_prefab():
    """A bolt of light: fast, straight, and it can home in on a target."""
    entity = (
        at.Entity("Bolt")
        .add(at.Transform(scale=(0.16, 0.16, 0.16)))
        .add(at.MeshRenderer.sphere(color=(1.0, 0.8, 0.5, 1.0), emissive=(4.0, 2.6, 1.2),
                                    emissive_strength=0.0))
        .add(at.PointLight(color=(1.0, 0.75, 0.45), intensity=3.0, range=6.0))
        .add(at.Projectile(34.0, radius=0.1, lifetime=3.0, range=70.0, homing=240.0,
                           name="bolt"))
    )
    return entity


def fist(name, side, volume, on, off):
    """A hit volume riding the Wayfarer's hand, live from ``on`` to ``off``
    (animation events in ``mannequin.glb.import.ron``)."""
    return (
        at.Entity(name)
        .add(at.Transform())
        .add(at.Attach("Wayfarer", bone=f"DEF-hand.{side}"))
        .add(at.HitVolume.sphere(0.16, name=volume, offset=(0.0, 0.08, 0.0),
                                 on_event=on, off_event=off))
    )


LOOK = ("sky_color", "ground_color", "background", "exposure", "tonemapping", "sky",
        "zenith_color", "sun_size", "sun_glow", "lens_flare", "ambient_occlusion",
        "fog", "fog_height", "fog_falloff", "fog_sun", "god_rays", "wind_direction")


def environment():
    """Daylight, hazier and cloudier, with a breeze in the grass."""
    base = at.Environment.preset("daylight")
    return at.Environment(
        **{name: getattr(base, name) for name in LOOK},
        fog_color=(0.62, 0.66, 0.7),
        fog_density=0.008,
        fog_start=30.0,
        clouds=0.55,
        wind=0.35,
    )


def edges():
    """Invisible walls just inside the hills round the world, so nobody walks
    off its edge. They're in the main scene, so they're always there."""
    inset, tall = 6.0, 60.0
    walls = [
        ("Edge West", (inset, DEPTH / 2), (1.0, DEPTH)),
        ("Edge East", (WIDTH - inset, DEPTH / 2), (1.0, DEPTH)),
        ("Edge South", (WIDTH / 2, inset), (WIDTH, 1.0)),
        ("Edge North", (WIDTH / 2, DEPTH - inset), (WIDTH, 1.0)),
    ]
    for name, (x, z), (w, d) in walls:
        yield (at.Entity(name)
               .add(at.Transform(position=(x, 0.0, z)))
               .add(at.RigidBody.fixed())
               .add(at.Collider3D.cuboid(w, tall, d)))


def main_scene():
    scene = at.Scene()
    scene.add(at.Entity("Environment").add(environment()))
    scene.add(at.Entity("Sun").add(at.DirectionalLight(
        direction=(-0.45, -0.62, 0.4), color=(1.0, 0.9, 0.78), ambient=0.32)))

    x, z = SPAWN
    start = (x, height(x, z) + 0.05, z)
    wayfarer = (
        at.Entity("Wayfarer")
        .add(at.Transform(position=start, rotation_euler=(0.0, math.pi / 2, 0.0)))
        .add(at.MeshRenderer.model(MODEL, color=PLAYER_COLOR))
        .add(at.Animation("Idle_Loop", play_on_start=True, foot_ik=True))
        .add(at.RigidBody.kinematic_position())
        .add(at.Collider3D.capsule(0.55, 0.3).offset(0.0, 0.88, 0.0))
        .add(at.CharacterController(snap_to_ground=0.4, autostep=0.35))
        .add(at.CharacterVelocity())
    )
    wayfarer.script = "scripts/wayfarer.py"
    scene.add(wayfarer)
    scene.add(fist("Left Fist", "L", "jab", "jab_on", "jab_off"))
    scene.add(fist("Right Fist", "R", "cross", "cross_on", "cross_off"))

    eye = (start[0] - 5.0, start[1] + 2.2, start[2])
    camera = (
        at.Entity("Camera")
        .add(at.Transform(position=eye))
        .add(at.Camera3D(position=eye, target=(start[0], start[1] + 1.3, start[2]), fov=55.0))
    )
    camera.script = "scripts/camera.py"
    scene.add(camera)

    scene.add(at.Entity("World").add(at.Transform()).add(at.WorldStreamer(WORLD, focus="Wayfarer")))
    for entity in edges():
        scene.add(entity)
    game = at.Entity("Game").add(at.Transform())
    game.script = "scripts/game.py"
    scene.add(game)
    return scene


def world_file():
    return at.WorldFile(cell_size=CELL, cells=CELLS, load_distance=LOAD_DISTANCE,
                        far_distance=FAR_DISTANCE)


def build(out=HERE, bake=True):
    """Writes the prefabs, the world, its cells and the main scene into
    ``out`` (this folder unless a test says otherwise); bakes the stand-ins
    unless ``bake`` is False. Returns the main scene's path."""
    at.set_asset_root(HERE)  # where the models are
    os.makedirs(os.path.join(out, "prefabs"), exist_ok=True)
    at.Prefab(stone_prefab()).save(os.path.join(out, "prefabs", "stone.prefab"))
    at.Prefab(bolt_prefab()).save(os.path.join(out, "prefabs", "bolt.prefab"))
    world_path = os.path.join(out, WORLD)
    world = world_file()
    world.save(world_path)
    os.makedirs(os.path.join(out, "old_road"), exist_ok=True)
    for cell, entities in cell_contents().items():
        scene = at.Scene()
        for entity in entities:
            scene.add(entity)
        scene.save(world.cell_scene(world_path, cell))
    path = os.path.join(out, LEVEL)
    main_scene().save(path)
    if bake:
        at.bake_world(world_path, force=True)
    return path


def main():
    print(f"wrote {build()}")


if __name__ == "__main__":
    main()
