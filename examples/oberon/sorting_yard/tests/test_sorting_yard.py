"""Tests for Sorting Yard: collision layers sort falling balls.

    pytest examples/oberon/sorting_yard/tests

The project rebuilds from ``build_level.py``. The tests check the committed
files match it, then run the scene headless: red balls fall through the
sieve, blue ones stay on it, ghost balls drop through everything onto the
floor, and a ray limited to the Red layer looks through the sieve.
"""

import os

import automata as at
from automata.scripting import load_script

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")
build_level = load_script(os.path.join(GAME, "build_level.py"))


def test_the_committed_files_match_the_builder(tmp_path):
    build_level.write(str(tmp_path))
    for rel in ("level.ron", "prefabs/red_ball.prefab", "prefabs/blue_ball.prefab",
                "prefabs/ghost_ball.prefab"):
        with open(os.path.join(GAME, rel), encoding="utf-8") as f:
            assert (tmp_path / rel).read_text(encoding="utf-8") == f.read(), f"run build_level.py ({rel})"


def test_the_physics_settings_say_what_passes_through():
    physics = at.Scene.load(LEVEL).find("Physics")
    (settings,) = [c for c in physics.components() if isinstance(c, at.PhysicsSettings)]
    assert settings.layers == ["Red", "Blue", "Sieve", "World"]
    assert not settings.collides("Red", "Sieve") and not settings.collides("Red", "Blue")
    assert settings.collides("Blue", "Sieve") and settings.collides("Red", "World")


def test_a_headless_run_sorts_the_balls():
    seen = {}

    def after(ctx):
        if ctx.time.frame == 480:
            seen.update(dict(ctx.scene["Scanner"].attributes.items()))
            seen["heights"] = {
                e.name: e.transform.position[1]
                for e in ctx.scene
                if e.name and "Ball" in e.name
            }

    # 8 s at 60 fps: a ball every 0.5 s; the early ones have settled.
    at.run_scene(LEVEL, headless=True, max_frames=480, update=after, fixed_delta=1 / 60)
    heights = seen["heights"]
    settled = {name: y for name, y in heights.items() if int(name.split()[-1]) <= 10}
    assert len(settled) == 10, sorted(heights)
    for name, y in settled.items():
        if name.startswith("Blue"):
            assert 3.0 < y < 3.6, f"{name} rests on the sieve: {y}"
        else:
            assert 0.0 < y < 0.6, f"{name} fell to the floor: {y}"
    assert seen["blue_on_sieve"] >= 4 and seen["red_on_sieve"] == 0
    assert seen["red_on_floor"] >= 4 and seen["ghost_on_floor"] >= 2
    # Straight down hits the sieve (or a blue ball on it); a Red-only ray
    # sees through to the floor, or nothing.
    assert seen["sees"] == "Sieve" or seen["sees"].startswith("Blue Ball")
    assert seen["sees_red"] == "" or seen["sees_red"].startswith("Red Ball")
