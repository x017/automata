"""Tests for the Pose Studio scene (two mannequins on bone-key clips).

    pytest examples/oberon/pose_studio/tests
"""

import os

import pytest

import automata as at
from automata.scripting import load_script

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")
build_level = load_script(os.path.join(GAME, "build_level.py"))


def clip(name):
    return at.Clip.load(os.path.join(GAME, "anims", f"{name}.clip.ron"))


def test_level_loads_and_runs():
    assert at.run_scene(LEVEL, headless=True, max_frames=30) == 30


def test_saved_files_match_the_build_script():
    with open(LEVEL, encoding="utf-8") as f:
        assert f.read().strip() == build_level.build().to_ron().strip()
    for name, make in build_level.CLIPS.items():
        assert clip(name).to_ron() == make().to_ron(), name


def test_clips_key_only_bones_and_check_clean():
    for name in build_level.CLIPS:
        c = clip(name)
        assert c.problems() == [], name
        for target, prop in c.tracks:
            assert target == "" and prop.startswith("bone.DEF-"), (name, prop)
            assert prop.endswith(".rotation")
    # Every keyed bone is one of the mannequin's.
    bones = set(build_level.SKELETON)
    for name in build_level.CLIPS:
        for _, prop in clip(name).tracks:
            assert prop[len("bone."):-len(".rotation")] in bones, prop


def test_euler_degrees_turn_back_into_the_same_turn():
    q = build_level.q_mul(build_level.q_axis((1, 2, 3), 40), build_level.q_axis((0, 1, 0), -70))
    back = build_level.q_from_euler_xyz(build_level.q_euler_xyz(q))
    assert abs(sum(a * b for a, b in zip(q, back))) == pytest.approx(1.0, abs=1e-6)


def run_with_markers(frames, bones=("DEF-hand.R", "DEF-hand.L", "DEF-head")):
    """Where bones of each mannequin are at `frames`, by markers attached
    to them."""
    scene = at.Scene.load(LEVEL)
    for who in ("Waver", "Bower"):
        for bone in bones:
            scene.add(at.Entity(f"{who} {bone}").add(at.Transform()).add(at.Attach(who, bone)))
    game = at.Game(headless=True, fixed_delta=1 / 60)
    game.load_scene(scene)
    seen = {}

    def update(ctx):
        if ctx.time.frame in frames:
            seen[ctx.time.frame] = {
                (who, bone): ctx.scene[f"{who} {bone}"].transform.position
                for who in ("Waver", "Bower")
                for bone in bones
            }

    game.run(update, max_frames=max(frames) + 1)
    return seen


def test_the_waver_waves_above_her_head_and_the_bower_bows():
    seen = run_with_markers((2, 30, 60))
    for frame in (2, 30, 60):
        hand = seen[frame][("Waver", "DEF-hand.R")]
        head = seen[frame][("Waver", "DEF-head")]
        assert hand[1] > head[1] + 0.2, frame
        # Her other arm hangs by her side.
        assert seen[frame][("Waver", "DEF-hand.L")][1] < 1.0
    # The forearm swings: the hand is somewhere else half a second on.
    a, b = seen[2][("Waver", "DEF-hand.R")], seen[30][("Waver", "DEF-hand.R")]
    assert sum((x - y) ** 2 for x, y in zip(a, b)) ** 0.5 > 0.1
    # One second in, the bower's head has gone forward and down.
    up, down = seen[2][("Bower", "DEF-head")], seen[60][("Bower", "DEF-head")]
    assert down[2] > up[2] + 0.2 and down[1] < up[1] - 0.05
