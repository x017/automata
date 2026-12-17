"""Tests for Pebble Hills: polygon, segment and polyline 2D colliders,
colliders traced from sprites, and tilemaps that collide as outlines.

    pytest examples/oberon/pebble_hills/tests

The project rebuilds from ``build_level.py`` and ``build_art.py``; the
tests check the committed files match, then play the scene headless.
"""

import math
import os
import shutil

import automata as at
from automata.scripting import load_script

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")
build_level = load_script(os.path.join(GAME, "build_level.py"))
build_art = load_script(os.path.join(GAME, "build_art.py"))
shapes = load_script(os.path.join(GAME, "shapes.py"))
PREFABS = ("boulder", "crescent", "pebble")


def test_the_committed_files_match_the_builders(tmp_path):
    build_art.main(str(tmp_path / "sprites"))
    for name in build_art.images():
        with open(os.path.join(GAME, "sprites", name), "rb") as f:
            assert (tmp_path / "sprites" / name).read_bytes() == f.read(), f"run build_art.py ({name})"
    build_level.write(str(tmp_path))
    for rel in ["level.ron"] + [f"prefabs/{p}.prefab" for p in PREFABS]:
        with open(os.path.join(GAME, rel), encoding="utf-8") as f:
            assert (tmp_path / rel).read_text(encoding="utf-8") == f.read(), f"run build_level.py ({rel})"


def part(entity, kind):
    return next(c for c in entity.components() if isinstance(c, kind))


def hill_top(x):
    """The hills' surface height at world ``x``."""
    return shapes.HILLS_AT[1] + shapes.hill_height(x - shapes.HILLS_AT[0])


def test_the_scene_uses_every_new_shape():
    scene = at.Scene.load(LEVEL)
    hills = part(scene.find("Hills"), at.Collider2D)
    assert hills.shape == "Polygon" and len(hills.points) >= 12
    # The traced outline follows the drawn hills to within a pixel or so.
    cx, cy = part(scene.find("Hills"), at.Transform).position[:2]
    for x, y in hills.points:
        if y + cy > shapes.HILLS_AT[1] + 0.3:  # a point on the top edge
            assert abs(y + cy - hill_top(x + cx)) < 0.35, (x + cx, y + cy)

    pipe = part(scene.find("Half-pipe"), at.Collider2D)
    assert (pipe.shape, pipe.closed, len(pipe.points)) == ("Polyline", False, 2 * shapes.PIPE_HALF_WIDTH + 1)
    cage = part(scene.find("Cage"), at.Collider2D)
    assert (cage.shape, cage.closed, len(cage.points)) == ("Polyline", True, 6)
    ramp = part(scene.find("Ramp"), at.Collider2D)
    assert ramp.shape == "Segment"
    # The ramp's segment, turned and moved with the plank, runs from
    # RAMP_FROM to RAMP_TO.
    t = part(scene.find("Ramp"), at.Transform)
    turn = t.rotation_euler[2]
    ends = [
        (t.position[0] + x * math.cos(turn) - y * math.sin(turn), t.position[1] + x * math.sin(turn) + y * math.cos(turn))
        for x, y in ramp.points
    ]
    for got, want in zip(ends, (shapes.RAMP_FROM, shapes.RAMP_TO)):
        assert math.dist(got, want) < 1e-3, (got, want)

    rocks = {p: part(at.Prefab.load(os.path.join(GAME, "prefabs", f"{p}.prefab")).entities()[0], at.Collider2D) for p in PREFABS}
    assert rocks["boulder"].shape == rocks["crescent"].shape == "Polygon"
    assert rocks["pebble"].shape == "Circle"
    # The crescent is concave: some corner turns the other way.
    pts = rocks["crescent"].points
    turns = [
        (pts[(i + 1) % len(pts)][0] - p[0]) * (pts[(i + 2) % len(pts)][1] - p[1])
        - (pts[(i + 1) % len(pts)][1] - p[1]) * (pts[(i + 2) % len(pts)][0] - p[0])
        for i, p in enumerate(pts)
    ]
    assert min(turns) < 0 < max(turns), turns


def test_a_headless_run_piles_rocks_on_the_hills_and_keeps_balls_in():
    rocks, pipe, cage, dropped = {}, [], [], {}

    def after(ctx):
        for e in ctx.scene:
            if e.name.split()[0] in ("Boulder", "Crescent", "Pebble"):
                rocks[e.name] = tuple(e.transform.position)
        pipe.append(tuple(ctx.scene["Pipe Pebble 1"].transform.position))
        cage.append(tuple(ctx.scene["Cage Ball"].transform.position))
        dropped["n"] = ctx.scene["Dropper"].attributes["dropped"]

    at.run_scene(LEVEL, headless=True, max_frames=900, update=after, fixed_delta=1 / 60)
    assert dropped["n"] >= 20
    left, right = 1.0, shapes.WIDTH - 1.0
    for name, (x, y, _) in rocks.items():
        assert left < x < right and y > 0.95, f"{name} stayed in the level: {(x, y)}"
        if shapes.HILLS_AT[0] + 0.5 < x < shapes.HILLS_AT[0] + shapes.HILLS_SIZE[0] - 0.5:
            # Over the hills: on them (or on other rocks), never inside.
            assert y > hill_top(x) - 0.6, f"{name} sank into the hills: {(x, y)}"

    # The pipe pebble rolls to and fro across the bottom, inside the pipe.
    xs = [x for x, _, _ in pipe]
    crossings = sum((a - shapes.PIPE_CENTRE_X) * (b - shapes.PIPE_CENTRE_X) < 0 for a, b in zip(xs, xs[1:]))
    assert crossings >= 2, crossings
    lo = shapes.PIPE_CENTRE_X - shapes.PIPE_HALF_WIDTH
    assert all(lo <= x <= lo + 2 * shapes.PIPE_HALF_WIDTH and y > shapes.PIPE_BOTTOM for x, y, _ in pipe)

    # The cage ball bounces about inside the hollow hexagon, never out.
    kx, ky = shapes.CAGE_CENTRE
    far = max(math.hypot(x - kx, y - ky) for x, y, _ in cage)
    assert far < shapes.CAGE_RADIUS, far
    assert max(x for x, _, _ in cage) - min(x for x, _, _ in cage) > 1.5, "bounced across"


PILOT = '''
"""A test pilot: walks right over the hills, on to the floor beyond."""

def update(entity, ctx):
    s = entity.state
    vy = s.get("vy", 0.0)
    vy = -0.5 if entity.grounded and vy <= 0 else max(vy - 28.0 * ctx.time.delta, -18.0)
    s["vy"] = vy
    entity.character_velocity = (4.0, vy, 0.0)
    entity.attributes["grounded"] = entity.grounded
'''


def test_the_character_walks_over_the_traced_hills(tmp_path):
    game = tmp_path / "game"
    shutil.copytree(GAME, game, ignore=shutil.ignore_patterns("tests", "__pycache__", "build"))
    (game / "scripts" / "player.py").write_text(PILOT)
    (game / "scripts" / "dropper.py").write_text("def update(entity, ctx):\n    pass\n")
    path = []

    def after(ctx):
        p = ctx.scene["Player"]
        path.append((p.transform.position, p.attributes.get("grounded", False)))

    at.run_scene(str(game / "level.ron"), headless=True, max_frames=450, update=after, fixed_delta=1 / 60)
    x_end = path[-1][0][0]
    assert x_end > shapes.HILLS_AT[0] + shapes.HILLS_SIZE[0], f"made it over the hills: {x_end}"
    on_hills = [(p, g) for p, g in path[30:] if shapes.HILLS_AT[0] + 1 < p[0] < 21.0]
    assert sum(g for _, g in on_hills) > 0.8 * len(on_hills), "kept its feet going up and down"
    for (x, y, _), _ in on_hills:
        assert y > hill_top(x) - 0.1, f"never sank into the hills: {(x, y)}"


def test_the_dropper_skips_spots_that_are_taken(tmp_path):
    """A block parked under the first drop spot: the dropper asks the
    physics (``overlap_circle``) and drops at the next spot instead."""
    game = tmp_path / "game"
    shutil.copytree(GAME, game, ignore=shutil.ignore_patterns("tests", "__pycache__", "build"))
    scene = at.Scene.load(str(game / "level.ron"))
    x0, y0, _ = part(scene.find("Dropper"), at.Transform).position
    scene.add(at.Entity("Block").add(at.Transform(position=(x0, y0 - 0.8, 0.0))).add(at.Collider2D.cuboid(1.0, 1.0)))
    scene.save(str(game / "level.ron"))
    first, attrs = {}, {}

    def after(ctx):
        for e in ctx.scene:
            if e.name.split()[0] in PREFABS_TITLES and "x" not in first:
                first["x"] = e.transform.position[0]
        attrs.update(dict(ctx.scene["Dropper"].attributes))

    at.run_scene(str(game / "level.ron"), headless=True, max_frames=60, update=after, fixed_delta=1 / 60)
    assert attrs["dropped"] == 1 and attrs.get("skipped") == 1, attrs
    assert first["x"] == build_level.DROP_XS[1], first


PREFABS_TITLES = tuple(p.title() for p in PREFABS)


def test_the_player_sees_rocks_coming(tmp_path):
    """The first rock drops just beside where the player starts: the circle
    swept up from its head (``cast_circle``) sees it coming."""
    seen = []

    def after(ctx):
        seen.append(ctx.scene["Player"].attributes.get("rock_above", False))

    at.run_scene(LEVEL, headless=True, max_frames=90, update=after, fixed_delta=1 / 60)
    assert not any(seen[:30]), "nothing above before the first drop"
    assert any(seen), "the falling boulder was seen"
