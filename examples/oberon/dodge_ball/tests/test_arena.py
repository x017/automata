"""Tests for Dodge Ball. Run them with `oberon test` (or `pytest`).

Where balls come from is random (`ctx.random` has a new seed each run), so
these check what's true whatever the dice say.
"""

import json
import math
import os

import pytest

import automata as at
from automata.headless import run_report

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(ROOT, "level.ron")
MINUTE = 60 * 60  # frames


def arena(report):
    assert report["ok"], report["error"]
    return report["entities"]["Arena"]["attributes"]


def test_standing_still_ends_the_game():
    state = arena(run_report(LEVEL, frames=MINUTE))
    assert state["over"] and state["lives"] == 0
    assert 3.0 < state["time"] < 60.0


def test_r_starts_over_once_it_is_over():
    state = arena(run_report(LEVEL, frames=MINUTE + 10, input=[{"frame": MINUTE, "tap": "r"}]))
    assert not state["over"] and state["lives"] == 3 and state["time"] < 1.0


def test_balls_roll_in_from_the_edge_in_straight_lines():
    tracks = {}

    def after(ctx):
        for e in ctx.scene:
            if e.name.startswith("Ball "):
                tracks.setdefault(e.name, []).append(e.transform.position)

    at.run_scene(LEVEL, headless=True, max_frames=600, fixed_delta=1 / 60, update=after)
    assert len(tracks) >= 5
    for track in tracks.values():
        x0, _, z0 = track[0]
        assert max(abs(x0), abs(z0)) == pytest.approx(11.0, abs=0.5)
        assert all(abs(x) < 13.5 and abs(z) < 13.5 for x, _, z in track)
        if len(track) > 2:  # every step goes the same way
            (ax, _, az), (bx, _, bz), (cx, _, cz) = track[0], track[1], track[-1]
            cross = (bx - ax) * (cz - az) - (bz - az) * (cx - ax)
            assert abs(cross) < 1e-3 * math.dist(track[0], track[-1]) + 1e-6


def test_falling_off_the_edge_costs_a_life_and_puts_you_back():
    seen = {}

    def after(ctx):
        player = ctx.scene["Player"]
        if ctx.time.frame == 5:
            player.transform.position = (16.0, 0.9, 0.0)  # off the ground
        if ctx.time.frame == 65:  # fallen, before the first ball can reach
            seen["lives"] = ctx.scene["Arena"].attributes["lives"]
            seen["at"] = player.transform.position

    at.run_scene(LEVEL, headless=True, max_frames=66, fixed_delta=1 / 60, update=after)
    assert seen["lives"] == 2
    assert math.dist(seen["at"], (0.0, 0.9, 0.0)) < 0.2


def test_the_best_time_is_saved(tmp_path):
    at.run_scene(LEVEL, headless=True, max_frames=MINUTE, fixed_delta=1 / 60, save_dir=str(tmp_path))
    with open(tmp_path / "saves" / "default.json", encoding="utf-8") as f:
        best = json.load(f)["data"]["best"]
    assert 3.0 < best < 60.0
