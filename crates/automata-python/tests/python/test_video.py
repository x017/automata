"""Video Player components, ctx.video and entity.video (headless: the
clocks, sound and events run without a GPU)."""

import pathlib
import shutil

import pytest

import automata as at

CLIPS = pathlib.Path(__file__).resolve().parents[2].parent / "automata-video" / "tests" / "data"


def test_video_player_components_validate_and_round_trip(tmp_path):
    vp = at.VideoPlayer("videos\\intro.webm", play_on_start=True, fit="cover")
    assert vp.clip == "videos/intro.webm"
    assert vp.target == "screen" and vp.fit == "cover"
    assert vp.play_on_start and vp.skippable and not vp.looping
    assert vp.volume == pytest.approx(1.0)
    assert "intro.webm" in repr(vp)
    with pytest.raises(ValueError, match="screen"):
        at.VideoPlayer("a.webm", target="wall")
    with pytest.raises(ValueError, match="contain"):
        at.VideoPlayer("a.webm", fit="zoom")
    with pytest.raises(ValueError):
        at.VideoPlayer("a.webm", volume=-1)

    tv = at.VideoPlayer("news.webm", target="mesh", looping=True)
    at.Scene().add(at.Entity("TV").add(at.Transform()).add(tv)).save(str(tmp_path / "s.ron"))
    text = (tmp_path / "s.ron").read_text()
    assert "video_player" in text and "news.webm" in text and "Mesh" in text
    back_tv = next(e for e in at.Scene.load(str(tmp_path / "s.ron")).entities() if e.name == "TV")
    back = next(c for c in back_tv.components() if isinstance(c, at.VideoPlayer))
    assert back.target == "mesh" and back.looping


SCRIPT = '''
def update(entity, ctx):
    s = entity.state
    s["frames"] = s.get("frames", 0) + 1
    v = entity.video
    entity.attributes["clip"] = v.clip
    entity.attributes["target"] = v.target
    if s["frames"] == 3:
        entity.attributes["started"] = v.playing
    if s["frames"] == 4:
        v.pause()
    if s["frames"] == 6:
        entity.attributes["paused"] = v.paused
        entity.attributes["held"] = v.time
        v.seek(0.6)
        v.resume()
    if s["frames"] == 8:
        entity.attributes["after_seek"] = v.time
        entity.attributes["duration"] = v.duration
        v.skip()
    if s["frames"] == 10:
        entity.attributes["finished"] = v.finished
        entity.attributes["skipped"] = v.skipped
        entity.attributes["playing_after"] = v.playing
'''


def test_scripts_drive_videos_and_read_their_state(tmp_path):
    shutil.copy(CLIPS / "tiny.webm", tmp_path / "tiny.webm")
    (tmp_path / "screen.py").write_text(SCRIPT)
    screen = at.Entity("Screen").add(at.Transform()).add(
        at.VideoPlayer("tiny.webm", play_on_start=True, skippable=False)
    )
    screen.script = "screen.py"
    at.Scene().add(screen).add(at.Entity("Plain").add(at.Transform())).save(str(tmp_path / "level.ron"))

    seen = {}
    no_video = []

    def after(ctx):
        seen.update(dict(ctx.scene["Screen"].attributes))
        no_video.append(ctx.video.state(ctx.scene["Plain"]) is None)

    at.run_scene(str(tmp_path / "level.ron"), headless=True, max_frames=12, update=after,
                 fixed_delta=0.05)
    assert seen["clip"] == "tiny.webm" and seen["target"] == "screen"
    assert seen["started"] is True
    assert seen["paused"] is True
    assert seen["held"] < 0.3
    assert seen["after_seek"] >= 0.6
    assert seen["duration"] == pytest.approx(1.0, abs=0.1)
    assert seen["finished"] is True and seen["skipped"] is True
    assert seen["playing_after"] is False
    assert all(no_video)


def test_ctx_video_plays_entities_and_reports_the_end(tmp_path):
    shutil.copy(CLIPS / "tiny.ivf", tmp_path / "tiny.ivf")
    scene = at.Scene().add(at.Entity("Intro").add(at.VideoPlayer("tiny.ivf")))
    game = at.Game(headless=True, fixed_delta=0.05)
    game.load_scene(scene)
    at.set_asset_root(str(tmp_path))
    states = []

    def update(ctx):
        intro = ctx.scene.find("Intro")
        assert intro.video_player.clip == "tiny.ivf"
        if ctx.time.frame == 1:
            ctx.video.play(intro)
        states.append(ctx.video.state(intro))

    game.run(update, max_frames=40)
    assert states[0] is None
    played = [s for s in states if s is not None]
    assert played[0]["playing"] and not played[0]["finished"]
    assert played[-1]["finished"] and not played[-1]["skipped"]
    assert played[-1]["duration"] == pytest.approx(1.0, abs=0.1)
    assert max(s["time"] for s in played) >= 1.0
