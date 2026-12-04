"""Tests for the Key Yard scene (a gate, a lift and a lamp on keyframe clips).

    pytest examples/oberon/key_yard/tests
"""

import math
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


def test_clips_check_clean_and_each_entity_plays_its_own():
    for name in build_level.CLIPS:
        assert clip(name).problems() == [], name
    scene = at.Scene.load(LEVEL)
    anims = {
        e.name: c
        for e in scene.entities()
        for c in e.components()
        if isinstance(c, at.Animation)
    }
    assert sorted(anims) == ["Gate", "Lamp", "Lift"]
    for owner, anim in anims.items():
        assert anim.clip_files == [f"anims/{anim.clip}.clip.ron"], owner
        assert anim.play_on_start


def test_the_gate_keeps_its_edge_on_the_hinge():
    gate = clip("gate")
    hx, _, hz = build_level.HINGE
    for i in range(51):
        time = i / 10
        (_, deg, _) = gate.sample("transform.rotation", time)
        (x, _, z) = gate.sample("transform.position", time)
        a = math.radians(deg)
        # The panel's hinge edge: half a width back along its own x axis.
        edge = (x - math.cos(a) * build_level.GATE_W / 2, z + math.sin(a) * build_level.GATE_W / 2)
        assert edge == pytest.approx((hx, hz), abs=0.12), time
    assert gate.sample("transform.rotation", 2.0)[1] == pytest.approx(90.0)
    assert gate.sample("transform.rotation", 4.5)[1] == pytest.approx(0.0)


def test_the_lamp_pulses_light_and_glow_together():
    lamp = clip("lamp")
    assert lamp.sample("point_light.intensity", 0.0) == pytest.approx(1.0)
    assert lamp.sample("point_light.intensity", 1.0) == pytest.approx(6.0)
    assert lamp.sample("point_light.intensity", 0.5) == pytest.approx(3.5, abs=0.01)
    glow = lamp.sample("mesh_visual.emissive", 1.0)
    assert glow[:3] == pytest.approx((1.0, 0.8, 0.35))


def test_playing_moves_the_gate_and_the_lift():
    seen = {}

    def update(ctx):
        frame = ctx.time.frame
        if frame in (60, 120, 210, 300):
            seen[frame] = (
                ctx.scene["Gate"].transform.rotation_euler[1],
                ctx.scene["Lift"].transform.position[1],
            )

    at.run_scene(LEVEL, headless=True, max_frames=301, update=update, fixed_delta=1 / 60)
    # A second in: the gate is nearly open and the lift still waits.
    gate, lift = seen[60]
    assert math.degrees(gate) == pytest.approx(89.6, abs=1.5)
    assert lift == pytest.approx(build_level.LIFT_LOW, abs=0.02)
    # Two seconds: open and holding; the lift is on its way up.
    gate, lift = seen[120]
    assert math.degrees(gate) == pytest.approx(90.0, abs=0.5)
    assert build_level.LIFT_LOW + 0.2 < lift < build_level.LIFT_HIGH - 0.2
    # Three and a half: the lift is at the top.
    assert seen[210][1] == pytest.approx(build_level.LIFT_HIGH, abs=0.02)
    # Five: the gate has swung shut again.
    assert math.degrees(seen[300][0]) == pytest.approx(0.0, abs=1.0)
