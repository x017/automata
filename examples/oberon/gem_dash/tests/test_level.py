"""Tests for the level. Run them with `oberon test` (or `pytest`)."""

import os

import automata as at

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(ROOT, "level.ron")


def test_the_level_loads():
    scene = at.Scene.load(LEVEL)
    assert scene.find("Player") is not None
    assert scene.find("Camera") is not None


def test_the_level_runs_headless():
    # Scripts run as in Play; no window opens.
    frames = at.run_scene(LEVEL, max_frames=60, headless=True, fixed_delta=1 / 60)
    assert frames == 60
