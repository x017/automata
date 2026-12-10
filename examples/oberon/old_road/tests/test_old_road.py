"""Tests for The Old Road: a third-person walk across a streamed world, with
punches, throws, lock-on and a slow-motion moment.

    pytest examples/oberon/old_road/tests

The level rebuilds from ``build_level.py``. The tests check the committed
files match it and that everything they name is there, then run it
headless: the Wayfarer waits for the ground to stream in and stands on it;
Tab locks on to a dummy and Q / E step to the next; a jab and a cross knock
one down; bolts home in on the locked target; and the last dummy of a group
falling slows time for a moment. The throw's aim is checked on its own.
"""

import math
import os
import time

import pytest

import automata as at
from automata.scripting import load_script

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")
build_level = load_script(os.path.join(GAME, "build_level.py"))
wayfarer = load_script(os.path.join(GAME, "scripts", "wayfarer.py"))
game = load_script(os.path.join(GAME, "scripts", "game.py"))
STEP = 1 / 30
YARD = ("Yard Dummy 1", "Yard Dummy 2", "Yard Dummy 3")


def generated(root):
    """The files the builder writes (not the baked stand-ins), relative."""
    names = [build_level.LEVEL, build_level.WORLD, "prefabs/stone.prefab", "prefabs/bolt.prefab"]
    names += [f"old_road/{x}_{z}.cell.ron" for x, z in build_level.CELLS]
    return {n: os.path.join(root, n) for n in names}


def test_the_committed_files_match_the_builder(tmp_path):
    build_level.build(out=str(tmp_path), bake=False)
    for name, path in generated(tmp_path).items():
        with open(path, encoding="utf-8") as fresh, \
                open(os.path.join(GAME, name), encoding="utf-8") as committed:
            assert fresh.read() == committed.read(), f"{name}: run build_level.py"


def test_every_file_the_level_names_is_there_and_it_stays_small():
    names = set()
    for path in generated(GAME).values():
        with open(path, encoding="utf-8") as f:
            text = f.read()
        for token in text.split('"'):
            if token.startswith(("models/", "ground/", "scripts/", "prefabs/")):
                names.add(token)
    assert {"models/mannequin.glb", "scripts/wayfarer.py", "ground/road.jpg"} <= names
    missing = [n for n in sorted(names) if not os.path.isfile(os.path.join(GAME, n))]
    assert missing == []
    for x, z in build_level.CELLS:
        far = os.path.join(GAME, "old_road", f"{x}_{z}.far.obj")
        assert os.path.getsize(far) > 1000, f"run build_level.py to bake {far}"
    size = sum(os.path.getsize(os.path.join(d, f))
               for d, _, files in os.walk(GAME) if "__pycache__" not in d for f in files)
    assert size < 8_000_000, f"the example is {size / 1e6:.1f} MB"


def test_a_lobbed_stone_lands_on_its_target():
    origin, goal = (0.0, 1.5, 0.0), (9.0, 0.4, -5.0)
    vx, vy, vz = wayfarer.lob(origin, goal)
    assert math.hypot(vx, vz) == pytest.approx(wayfarer.THROW_SPEED)
    t = math.hypot(goal[0], goal[2]) / wayfarer.THROW_SPEED
    y = origin[1] + vy * t - 0.5 * 9.81 * t * t
    assert (vx * t, y, vz * t) == pytest.approx(goal, abs=1e-6)


def test_a_punch_steps_in_only_to_a_target_just_out_of_reach():
    class Spot:
        def __init__(self, x, z):
            self.transform = type("T", (), {"position": (x, 0.0, z)})()

    me = Spot(0.0, 0.0)
    assert wayfarer.lunge_towards(me, None) is None
    assert wayfarer.lunge_towards(me, Spot(0.0, 0.5)) is None  # in reach
    assert wayfarer.lunge_towards(me, Spot(0.0, 9.0)) is None  # too far
    vx, vz = wayfarer.lunge_towards(me, Spot(0.0, 2.0))
    assert vx == pytest.approx(0.0)
    assert vz * wayfarer.LUNGE_TIME == pytest.approx(2.0 - wayfarer.REACH)


def run(frames, inputs=(), place=None, at_frame=None):
    """Runs the level headless at 30 fps with ``inputs`` (frame, kind, key).
    ``place`` (x, z, yaw) puts the Wayfarer there first. Each frame waits a
    while cells are loading, as a real frame would, so they stream in.
    Returns per-frame records."""
    seen = []

    def before(g):
        g.headless_script(input=[(f, kind, key, 0.0, 0.0) for f, kind, key in inputs])

    def after(ctx):
        time.sleep(0.002 if ctx.world.ready else 0.03)
        frame = len(seen) + 1
        me = ctx.scene["Wayfarer"]
        if frame == 1 and place is not None:
            x, z, yaw = place
            me.transform.position = (x, build_level.height(x, z) + 0.05, z)
            me.transform.rotation_euler = (0.0, math.radians(yaw), 0.0)
        record = {
            "pos": tuple(me.transform.position),
            "ready": ctx.world.ready,
            "target": ctx.scene["Camera"].attributes.get("target"),
            "health": {n: ctx.scene[n].attributes.get("health")
                       for n in YARD if ctx.scene.find(n) is not None},
            "scale": ctx.time.scale,
            "clips": {n: ctx.scene[n].animation.clip
                      for n in YARD if ctx.scene.find(n) is not None},
            "solid": {n: ctx.scene[n].solid
                      for n in YARD if ctx.scene.find(n) is not None},
        }
        seen.append(record)
        if at_frame is not None:
            at_frame(ctx, frame)

    at.run_scene(LEVEL, headless=True, max_frames=frames, update=after, fixed_delta=STEP,
                 before_run=before)
    return seen


def wait_for_ground(frames, limit=600):
    """The first frame the world was ready (fails if it never was)."""
    for i, f in enumerate(frames):
        if f["ready"]:
            return i
    pytest.fail("the cells round the Wayfarer never loaded")
    return limit


def test_she_waits_for_the_ground_then_stands_on_it():
    frames = run(150)
    ready = wait_for_ground(frames)
    x, z = build_level.SPAWN
    start = build_level.height(x, z) + 0.05
    # Before the ground is in she doesn't fall.
    assert all(abs(f["pos"][1] - start) < 0.05 for f in frames[:ready])
    # After, she stands on it, where she started.
    px, py, pz = frames[-1]["pos"]
    assert (px, pz) == pytest.approx((x, z), abs=0.05)
    assert py == pytest.approx(build_level.height(x, z), abs=0.15)


def press(frame, key):
    return [(frame, "down", key), (frame + 1, "up", key)]


def test_lock_on_steps_between_dummies_and_a_jab_and_cross_knock_one_down():
    # Facing Yard Dummy 2 from a couple of metres away.
    inputs = press(60, "tab") + press(70, "mouse_left") + press(80, "mouse_left")
    inputs += press(130, "e") + press(140, "q")
    frames = run(180, inputs, place=(48.5, 73.6, 0.0))
    assert frames[58]["target"] == ""
    assert frames[62]["target"] == "Yard Dummy 2"
    health = [f["health"].get("Yard Dummy 2") for f in frames]
    assert health[65] == build_level.DUMMY_HEALTH
    assert health[125] == 0, health[60:125]
    # It falls (its collider off, so she can step over it), and the lock
    # lets go of it...
    assert frames[65]["solid"]["Yard Dummy 2"]
    assert frames[125]["clips"]["Yard Dummy 2"] == "Death01"
    assert not frames[125]["solid"]["Yard Dummy 2"]
    assert frames[125]["target"] == ""
    # ...so E and Q do nothing until Tab takes a new one.
    assert frames[-1]["target"] == ""
    assert frames[-1]["health"]["Yard Dummy 1"] == build_level.DUMMY_HEALTH


def test_bolts_home_in_on_the_locked_target():
    inputs = press(60, "tab")
    for k in range(3):
        inputs += press(70 + 18 * k, "f")
    frames = run(200, inputs, place=(48.5, 70.0, 0.0))
    target = frames[64]["target"]
    assert target in YARD
    assert frames[-1]["health"][target] == 0, [f["health"] for f in frames[60::20]]
    others = [n for n in YARD if n != target]
    assert all(frames[-1]["health"][n] == build_level.DUMMY_HEALTH for n in others)


def test_the_last_dummy_of_a_group_falling_slows_time():
    def knock_down(ctx, frame):
        if frame in (70, 90, 110):
            ctx.scene[YARD[(frame - 70) // 20]].attributes["health"] = 0

    frames = run(200, place=(48.5, 70.0, 0.0), at_frame=knock_down)
    scale = [f["scale"] for f in frames]
    # Not for the first two; for the third, for a moment.
    assert all(s == 1.0 for s in scale[:110])
    slow = [i for i, s in enumerate(scale) if s == pytest.approx(game.SLOW_SCALE)]
    assert slow and slow[0] <= 114, scale[105:120]
    assert scale[-1] == 1.0
