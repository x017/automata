"""Tests for Brick Break. Run them with `oberon test` (or `pytest`).

Nothing here is random, so a run with the same keys plays out the same.
"""

import json
import os

import automata as at
from automata.headless import load_input, run_report

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(ROOT, "level.ron")


def play(frames, keys=(), at_frame=None, save_dir=None):
    """Runs the level with `keys` (run_report's input events) pressed;
    `at_frame(n, ctx)` may move things. Returns the game's attributes and
    the number of bricks, as of the last frame."""
    seen = {}
    inputs, _ = load_input(list(keys))

    def after(ctx):
        if at_frame is not None:
            at_frame(ctx.time.frame, ctx)
        seen["game"] = dict(ctx.scene["Game"].attributes)
        seen["ball"] = dict(ctx.scene["Ball"].attributes)
        seen["bricks"] = sum(1 for e in ctx.scene if e.name.startswith("Brick"))

    at.run_scene(LEVEL, headless=True, max_frames=frames, fixed_delta=1 / 60, update=after,
                 save_dir=save_dir, before_run=lambda game: game.headless_script(input=inputs))
    return seen


def test_the_paddle_stops_at_the_wall():
    report = run_report(LEVEL, frames=120, input=[{"frame": 1, "hold": "d", "frames": 110}])
    assert report["ok"], report["error"]
    assert report["entities"]["Paddle"]["position"][0] == 6.8


def test_the_ball_waits_for_space_then_breaks_bricks():
    waiting = play(120)
    assert waiting["bricks"] == 50 and waiting["game"]["score"] == 0
    assert not waiting["ball"]["launched"]
    playing = play(600, keys=[{"frame": 10, "tap": "space"}])
    assert playing["game"]["score"] > 0 and playing["bricks"] < 50


def test_a_lost_ball_costs_a_life_and_waits_on_the_paddle():
    seen = play(400, keys=[{"frame": 10, "tap": "space"}, {"frame": 12, "hold": "a", "frames": 380}])
    assert seen["game"]["lives"] == 2 and not seen["ball"]["launched"]


def drop_ball(*frames):
    """Puts the ball below the paddle on these frames."""
    def at_frame(n, ctx):
        if n in frames:
            ctx.scene["Ball"].transform.position = (0.0, -8.0, 0.0)
    return at_frame


def test_three_lost_balls_end_the_game_and_r_starts_over(tmp_path):
    keys = [{"frame": f, "tap": "space"} for f in (10, 700, 730)]
    over = play(760, keys=keys, at_frame=drop_ball(690, 720, 750), save_dir=str(tmp_path))
    assert over["game"]["over"] and over["game"]["lives"] == 0
    with open(tmp_path / "saves" / "default.json", encoding="utf-8") as f:
        assert json.load(f)["data"]["best"] == over["game"]["score"] > 0

    again = play(780, keys=keys + [{"frame": 765, "tap": "r"}], at_frame=drop_ball(690, 720, 750))
    assert not again["game"]["over"] and again["game"]["lives"] == 3
    assert again["game"]["score"] == 0 and again["bricks"] == 50


def test_clearing_the_bricks_starts_a_faster_level():
    def clear(n, ctx):
        if n == 5:
            for e in ctx.scene:
                if e.name.startswith("Brick"):
                    ctx.scene.despawn(e.id)

    seen = play(12, at_frame=clear)
    assert seen["game"]["level"] == 2 and seen["game"]["speed"] == 9.0
    assert seen["bricks"] == 50
