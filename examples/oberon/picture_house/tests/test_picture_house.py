"""Tests for the Picture House: an intro video and a TV playing on a mesh.

    pytest examples/oberon/picture_house/tests

The scene rebuilds from ``build_level.py``; the videos are files in
``videos/``. The tests check the videos pass the engine's checks, the scene
carries both Video Players, and a headless run plays the intro to the end
while the TV loops and the script takes over.
"""

import os

import pytest

import automata as at
from automata.scripting import load_script

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")
build_level = load_script(os.path.join(GAME, "build_level.py"))


def test_the_videos_pass_the_engine_checks():
    for name in ("intro.webm", "tv.webm"):
        path = os.path.join(GAME, "videos", name)
        assert at.check_video(path) is None, name
        # Repository assets: keep them small.
        assert os.path.getsize(path) < 100_000, name
    assert "not found" in at.check_video(os.path.join(GAME, "videos", "gone.webm"))


def test_the_committed_scene_matches_the_builder(tmp_path):
    path = tmp_path / "level.ron"
    build_level.build().save(str(path))
    with open(LEVEL, encoding="utf-8") as f:
        assert path.read_text(encoding="utf-8") == f.read(), "run build_level.py"


def players():
    scene = at.Scene.load(LEVEL)
    out = {}
    for e in scene.entities():
        for c in e.components():
            if isinstance(c, at.VideoPlayer):
                out[e.name] = c
    return out


def test_the_intro_plays_full_screen_and_the_tv_on_its_mesh():
    found = players()
    assert set(found) == {"Intro", "Screen"}
    intro, tv = found["Intro"], found["Screen"]
    assert intro.target == "screen" and intro.play_on_start and intro.skippable
    assert not intro.looping
    assert tv.target == "mesh" and tv.play_on_start and tv.looping
    for player in found.values():
        assert os.path.isfile(os.path.join(GAME, player.clip)), player.clip


def test_a_headless_run_plays_the_intro_then_hands_over(tmp_path):
    seen = {"intro": [], "tv": [], "covering": [], "after": None}

    def after(ctx):
        intro = ctx.video.state(ctx.scene["Intro"])
        tv = ctx.video.state(ctx.scene["Screen"])
        seen["intro"].append(intro)
        seen["tv"].append(tv)
        seen["covering"].append(ctx.video.covering)
        seen["after"] = ctx.scene["Projectionist"].attributes.get("intro")

    # 6 s at 20 fps: past the 5 s intro; the 4 s TV loop comes round.
    at.run_scene(LEVEL, headless=True, max_frames=120, update=after, fixed_delta=0.05)
    intros = [s for s in seen["intro"] if s is not None]
    assert intros[0]["playing"]
    assert intros[-1]["finished"] and not intros[-1]["skipped"]
    assert intros[-1]["duration"] == pytest.approx(5.0, abs=0.1)
    # The intro covers the screen for its 5 s (frames 1..100), then not.
    assert all(seen["covering"][2:95]) and not any(seen["covering"][105:])
    tvs = [s for s in seen["tv"] if s is not None]
    assert all(s["playing"] for s in tvs), "the TV loops"
    times = [s["time"] for s in tvs]
    assert max(times) > 3.0 and times[-1] < max(times), "it came round"
    assert seen["after"] == "watched"
