#!/usr/bin/env python3
"""Writes the platformer's two levels from the ASCII maps below.

    python examples/oberon/platformer/build_art.py    # the images (once)
    python examples/oberon/platformer/build_level.py  # level.ron, level2.ron
    cargo run -p oberon --release examples/oberon/platformer/level.ron

Everything here can be done by hand in Oberon: + Create → Tilemap, pick the
tileset in the Inspector and paint with the palette's brush (the Ground
auto-tile picks its edge pieces by itself), + Create → 2D Player, + Create
→ 2D Camera, and so on. Building it in code keeps the example reproducible
and makes the layout easy to change: edit ``MAP`` and run this again.

The map is listed top row first. One character per 1 x 1 cell:

    #  ground (the Ground auto-tile)      B  brick block    C  crate
    b  bush   f  flower   g  tall grass   >  sign post   (scenery, no collision)
    @  the player's start                 o  a coin
    s  a slime (patrols ``SLIME_RANGE`` cells either side)
    F  the goal flag

Level 2 (``MAP2``, the cave) uses only rule tiles and layers. Its legend:

    #  rock (the ``Rock`` rule tile: the 47-tile blob set, plain fill
       mixed with cracked and gem-studded pieces)
    ~  water (the ``Water`` rule tile: an animated surface, deep water
       below; drawn over the player, see-through, no collision)
    v  a drip   t  a mushroom   p  a crystal (``Crystals``: one of three
       colours at random)        (scenery, no collision)
    @ o s F    as in level 1

In Oberon that is: + Rule Tile on the tilemap (with ``cave.png``'s 72
tiles it writes ``cave.rules.ron`` as a blob set), Edit to give the last
rule its variants, and the Layers tab for the backgrounds' parallax.
"""

import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))

MAP = [
    "................................................................",
    "................................................................",
    "................................................................",
    "................................................................",
    "...........................................o.o..................",
    ".........................................BBBBBBB................",
    "..............................o...............................F.",
    "..................o.o.o...............C..........o.o........####",
    ".........o.o.....BBBBBBB.....###.....CC.....#######.........####",
    "........######.............o.......#####..................######",
    ".....................g...s.....#########....f..g.s...g....######",
    "..@.>gCb....b.f.###########...##########..b.##########..########",
    "###########################...########################..########",
    "###########################...########################..########",
]

SOLID = {"#": -1, "B": 17, "C": 18}
SCENERY = {"b": 19, "f": 20, "g": 21, ">": 22}
SLIME_RANGE = 2.0

# Sprite sheets (see build_art.py).
HERO_CLIPS = [
    at.SpriteClip("idle", 0, 1, fps=2),
    at.SpriteClip("run", 2, 5, fps=12),
    at.SpriteClip("jump", 6),
    at.SpriteClip("fall", 7),
]


MAP2 = [
    "########################################################################",
    "#######.v..v####.v..v.#########.v..v..v.####v..v..v.#######v..v..v######",
    "#v..v........v........v.####v...........v..v........v.###.v........v..v#",
    "#.......................v..v..........................v................#",
    "#......................................................................#",
    "#......................o.o.o............................o.o............#",
    "#.......................t................................p.............#",
    "#.........o.o.o.......######..............o.o..........#####...........#",
    "#..........p.....................................o.o...................#",
    "#........######................p.t.......#####....t.............o...o..#",
    "#...................o.........#####...o.........#####......o......s..F.#",
    "#..@..t.......p.........s..t..#####........s..p.#####........p.#########",
    "###################...###############...##################...###########",
    "###################~~~###############~~~##################~~~###########",
    "###################~~~###############~~~##################~~~###########",
    "###################~~~###############~~~##################~~~###########",
]

# The cave's tileset (see build_art.py) and its rule tiles.
CAVE = "sprites/cave.png"
ROCK_RULES = "sprites/cave.rules.ron"
WATER_RULES = "sprites/water.rules.ron"
CRYSTAL_RULES = "sprites/crystals.rules.ron"
FILL_VARIANTS = ([46, 47, 48], [10.0, 1.0, 1.0])  # plain, cracked, gems
WATER_SURFACE, WATER_DEEP = [49, 50, 51, 52], [53, 54]
CRYSTALS = ([57, 58, 59], [3.0, 2.0, 1.0])
SCENERY2 = {"v": 56, "t": 57, "p": -1}  # drip and mushroom tiles (+1); crystals

# The cave's draw layers, back to front (the Layers panel's rows).
LAYERS2 = [
    at.Layer2D("Far Wall", -20, parallax=(0.3, 0.6), origin=(0.0, 8.0), repeat_x=True),
    at.Layer2D("Pillars", -10, parallax=(0.6, 0.8), origin=(0.0, 8.0), repeat_x=True),
    at.Layer2D("Scenery", -1),
    at.Layer2D("Rock", 0),
    at.Layer2D("Things", 1),
    at.Layer2D("Player", 2),
    at.Layer2D("Water", 3, opacity=0.8),
]


def rule_tiles():
    """The cave's three rule files, by path."""
    rock = at.TileRules.blob47("Rock")
    rules = rock.rules
    # The last blob piece is "rock all round": mix in the variants.
    rules[-1] = at.TileRule(rules[-1].pattern, FILL_VARIANTS[0], weights=FILL_VARIANTS[1])
    rock = at.TileRules("Rock", rules, edges_join=True)
    water = at.TileRules(
        "Water",
        [
            # Nothing above: the surface. Water all round: deep.
            at.TileRule(["?.?", "?*?", "???"], WATER_SURFACE, fps=6.0),
            at.TileRule(["???", "?*?", "???"], WATER_DEEP, fps=2.0),
        ],
        edges_join=True,
    )
    crystals = at.TileRules.random("Crystals", *CRYSTALS)
    return {ROCK_RULES: rock, WATER_RULES: water, CRYSTAL_RULES: crystals}


def cells(char, grid=MAP):
    """Cell coordinates (x, y from the bottom) of every ``char`` in a map."""
    height = len(grid)
    for row, line in enumerate(grid):
        for x, c in enumerate(line):
            if c == char:
                yield x, height - 1 - row


def layer(legend, collide, depth):
    rows = ["".join(c if c in legend else "." for c in line) for line in MAP]
    return at.Tilemap.from_rows(
        rows,
        legend=legend,
        tileset="sprites/tiles.png",
        columns=8,
        rows=4,
        autotiles=[at.AutoTile("Ground", first=0)],
        collide=collide,
        layer=depth,
    )


def cave_layer(legend, rules, collide, depth):
    rows = ["".join(c if c in legend else "." for c in line) for line in MAP2]
    return at.Tilemap.from_rows(
        rows,
        legend=legend,
        tileset=CAVE,
        columns=8,
        rows=8,
        autotiles=[at.AutoTile(name, rules=path) for name, path in rules],
        collide=collide,
        layer=depth,
    )


def add_player(scene, grid):
    (sx, sy), = cells("@", grid)
    player = (
        at.Entity("Player")
        .add(at.Transform(position=(sx + 0.5, sy + 0.5, 0.0)))
        .add(at.Sprite("sprites/hero.png", columns=4, rows=2, clips=HERO_CLIPS, play="idle", layer=2))
        .add(at.RigidBody.kinematic_position())
        # A little narrower than the art, so ledges don't catch on a pixel;
        # its bottom meets the sprite's feet.
        .add(at.Collider2D.cuboid(0.6, 0.9).offset(0.0, -0.05))
        .add(at.CharacterController(snap_to_ground=0.2))
        .add(at.CharacterVelocity())
    )
    player.script = "scripts/player.py"
    player.attributes["coins"] = 0
    scene.add(player)
    return sx, sy


def add_things(scene, grid):
    """Coins, slimes and the flag, from a map."""
    for i, (x, y) in enumerate(sorted(cells("o", grid)), start=1):
        scene.add(
            at.Entity(f"Coin {i}")
            .add(at.Transform(position=(x + 0.5, y + 0.5, 0.0)))
            .add(
                at.Sprite(
                    "sprites/coin.png",
                    size=(0.75, 0.75),
                    columns=4,
                    clips=[at.SpriteClip("spin", 0, 3, fps=8)],
                    play="spin",
                    layer=1,
                )
            )
        )

    for i, (x, y) in enumerate(sorted(cells("s", grid)), start=1):
        slime = (
            at.Entity(f"Slime {i}")
            .add(at.Transform(position=(x + 0.5, y + 0.5, 0.0)))
            .add(
                at.Sprite(
                    "sprites/slime.png",
                    columns=2,
                    clips=[at.SpriteClip("hop", 0, 1, fps=3)],
                    play="hop",
                    layer=1,
                )
            )
        )
        slime.script = "scripts/slime.py"
        slime.attributes["range"] = SLIME_RANGE
        scene.add(slime)

    (fx, fy), = cells("F", grid)
    scene.add(
        at.Entity("Flag")
        .add(at.Transform(position=(fx + 0.5, fy + 1.0, 0.0)))
        .add(
            at.Sprite(
                "sprites/flag.png",
                size=(1.0, 2.0),
                columns=2,
                clips=[at.SpriteClip("wave", 0, 1, fps=4)],
                play="wave",
                layer=1,
            )
        )
    )


def add_physics_and_camera(scene, start, width, height):
    # Physics steps 60 times a second; Smooth Motion draws the hero
    # between steps, so it glides on 120 and 144 Hz screens too.
    scene.add(at.Entity("Physics").add(at.PhysicsSettings(rate=60, smooth=True)))

    # Ten cells tall; it trails the player and stays over the level.
    sx, sy = start
    scene.add(
        at.Entity("Camera")
        .add(at.Transform(position=(sx + 0.5, sy + 0.5, 0.0)))
        .add(at.Camera2D(half_height=5.0))
        .add(
            at.CameraFollow2D(
                "Player",
                offset=(0.0, 1.0),
                smoothing=0.12,
                dead_zone=(1.0, 0.75),
                bounds=(0.0, 0.0, float(width), float(height)),
            )
        )
    )


def build():
    width, height = len(MAP[0]), len(MAP)
    assert all(len(line) == width for line in MAP), "every MAP row is as long"
    scene = at.Scene()

    # The backdrop: sky.py slides it a little behind the camera (parallax).
    sky = (
        at.Entity("Sky")
        .add(at.Transform(position=(width / 2, height / 2, 0.0)))
        .add(at.Sprite("sprites/sky.png", size=(32.0, 18.0), layer=-10))
    )
    sky.script = "scripts/sky.py"
    scene.add(sky)

    scene.add(at.Entity("Ground").add(at.Transform()).add(layer(SOLID, True, 0)))
    scene.add(at.Entity("Scenery").add(at.Transform()).add(layer(SCENERY, False, -1)))

    start = add_player(scene, MAP)
    add_things(scene, MAP)
    add_physics_and_camera(scene, start, width, height)
    return scene


def build2():
    """The cave: rule tiles and layers only (no scripts move the backdrop)."""
    width, height = len(MAP2[0]), len(MAP2)
    assert all(len(line) == width for line in MAP2), "every MAP2 row is as long"
    scene = at.Scene()

    # The Layers panel's settings live on this one entity.
    scene.add(at.Entity("Layers").add(at.Layers2D(LAYERS2)))

    # Two backdrops; their layers give them parallax and repeat them.
    scene.add(
        at.Entity("Far Wall")
        .add(at.Transform(position=(8.0, 8.0, 0.0)))
        .add(at.Sprite("sprites/cave_far.png", size=(16.0, 16.0), layer=-20))
    )
    scene.add(
        at.Entity("Pillars")
        .add(at.Transform(position=(12.0, 8.0, 0.0)))
        .add(at.Sprite("sprites/cave_pillars.png", size=(24.0, 16.0), layer=-10))
    )

    scene.add(at.Entity("Rock").add(at.Transform()).add(cave_layer({"#": -1}, [("Rock", ROCK_RULES)], True, 0)))
    scene.add(
        at.Entity("Scenery")
        .add(at.Transform())
        .add(cave_layer(SCENERY2, [("Crystals", CRYSTAL_RULES)], False, -1))
    )
    scene.add(
        at.Entity("Water").add(at.Transform()).add(cave_layer({"~": -1}, [("Water", WATER_RULES)], False, 3))
    )

    start = add_player(scene, MAP2)
    add_things(scene, MAP2)
    add_physics_and_camera(scene, start, width, height)
    return scene


def main():
    for path, rules in rule_tiles().items():
        rules.save(os.path.join(HERE, path))
        print(f"wrote {path}")
    for name, make in (("level.ron", build), ("level2.ron", build2)):
        path = os.path.join(HERE, name)
        make().save(path)
        print(f"wrote {path}")


if __name__ == "__main__":
    main()
