"""Tests for Curtain Call: a theatre whose opening is a cutscene.

    pytest examples/oberon/curtain_call/tests

The scene and the cutscene rebuild from ``build_level.py``. The tests check
the committed files match it and check clean, and that a headless run
plays the opening: the camera follows its shots, the Actor appears, the
curtain rises, the script hears the applause, input is held, and a skip or
an encore work.
"""

import os

import pytest

import automata as at
from automata.scripting import load_script

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")
build_level = load_script(os.path.join(GAME, "build_level.py"))
STEP = 1 / 30


def test_the_committed_files_match_the_builder(tmp_path):
    at.set_asset_root(GAME)  # where the builder finds the model
    path = tmp_path / "level.ron"
    build_level.build().save(str(path))
    with open(LEVEL, encoding="utf-8") as f:
        assert path.read_text(encoding="utf-8") == f.read(), "run build_level.py"
    saved = at.Cutscene.load(os.path.join(GAME, build_level.OPENING))
    assert saved == build_level.opening(), "run build_level.py"
    inner = at.Cutscene.load(os.path.join(GAME, build_level.APPLAUSE))
    assert inner == build_level.applause(), "run build_level.py"


def test_the_cutscene_checks_clean_and_names_real_entities():
    cut = at.Cutscene.load(os.path.join(GAME, build_level.OPENING))
    assert cut.problems() == []
    assert cut.duration == pytest.approx(8.0)
    names = {e.name for e in at.Scene.load(LEVEL).entities()}
    assert set(cut.entities) <= names, set(cut.entities) - names
    for kind, _ in cut.tracks:
        assert kind in {"Camera", "Fade", "Keyframes", "Visibility", "Audio", "Animation",
                        "Subtitles", "Events", "Letterbox", "Cutscene"}, kind
    assert ("Cutscene", build_level.APPLAUSE) in cut.tracks
    # As it plays: the applause joins in at 6.3 s, inside the 8 s.
    full, problems = cut.expanded(GAME)
    assert problems == []
    assert full.duration == pytest.approx(8.0)
    assert full.subtitle_at(6.5) == "(Applause)"
    assert cut.subtitle_at(6.5) is None, "only once joined in"
    assert full.letterbox_at(1.0) == 0.0 and full.letterbox_at(4.0) == 1.0
    assert 0.0 < full.letterbox_at(7.2) < 1.0
    assert at.Clip.load(os.path.join(GAME, "anims", "wave.clip.ron")).problems() == []
    assert os.path.isfile(os.path.join(GAME, "sounds", "thump.ogg"))


def run(frames, at_frame=None):
    """Runs the level headless at 30 fps; `at_frame(ctx)` runs after the
    scripts each frame. Returns what the after-hook saw."""
    seen = {"frames": []}

    def after(ctx):
        c = ctx.cutscene
        manager = ctx.scene["Stage Manager"]
        seen["frames"].append({
            "frame": ctx.time.frame,
            "playing": c.playing,
            "time": c.time,
            "held": c.holds_input,
            "sub": c.subtitle,
            "fade": c.fade,
            "actor": ctx.scene["Actor"].visible,
            "house": ctx.scene["House Light L"].visible,
            "curtain": ctx.scene["Curtain"].transform.position[1],
            "applause": manager.attributes.get("applause"),
            "bows": manager.attributes.get("bows"),
            "bars": c.letterbox,
            "shows": manager.attributes.get("shows"),
        })
        if at_frame is not None:
            at_frame(ctx)

    at.run_scene(LEVEL, headless=True, max_frames=frames, update=after, fixed_delta=STEP)
    return seen["frames"]


def near(frames, t):
    return min(frames, key=lambda f: abs(f["time"] - t) if f["playing"] else 1e9)


def test_a_headless_run_plays_the_opening():
    frames = run(int(9.0 / STEP))
    assert frames[1]["playing"] and frames[1]["held"]
    assert frames[1]["fade"][3] > 0.8, "starts black"
    start = near(frames, 0.3)
    assert not start["actor"] and start["curtain"] < 2.0
    assert near(frames, 1.0)["house"] is False, "the house lights went out"
    mid = near(frames, 4.5)
    assert mid["actor"] and mid["curtain"] > 5.0, "curtain up, Actor on stage"
    assert mid["sub"] == "Good evening, and welcome!"
    assert near(frames, 5.0)["applause"] == 0
    assert near(frames, 6.0)["applause"] == 1 and near(frames, 6.0)["house"]
    # The bars are in for the middle, and out by the end.
    assert near(frames, 1.0)["bars"] == 0.0 and mid["bars"] == 1.0
    # The applause cutscene plays inside the opening, on its clock.
    assert near(frames, 6.5)["sub"] == "(Applause)"
    assert near(frames, 6.5)["bows"] == 0 and near(frames, 6.8)["bows"] == 1
    end = frames[-1]
    assert not end["playing"] and not end["held"] and end["fade"] is None
    assert end["actor"] and end["house"] and end["shows"] == 1 and end["bows"] == 1
    assert end["bars"] == 0.0


def test_skipping_jumps_to_the_end_state():
    def skip(ctx):
        if ctx.time.frame == 10:
            ctx.cutscene.skip()

    frames = run(20, skip)
    end = frames[-1]
    assert not end["playing"] and end["actor"] and end["curtain"] > 5.0
    # The applause was skipped, but the script turns the lights on at the end.
    assert end["applause"] == 0 and end["house"]
    assert end["bows"] == 0, "the inner cutscene's event was skipped too"


def test_the_encore_plays_it_again():
    def encore(ctx):
        if ctx.time.frame == 12:
            ctx.cutscene.skip()
        if ctx.time.frame == 16:
            ctx.cutscene.play(build_level.OPENING)

    frames = run(50, encore)  # 1 s into the replay
    assert frames[-1]["playing"] and frames[-1]["shows"] == 2
    assert frames[-1]["house"] is False, "the replay dims the house lights again"
