"""Keyframe clips from Python: building, saving and reading ``at.Clip``,
``at.Animation(clip_files=...)``, and a Game playing them."""

from pathlib import Path

import pytest

import automata as at


def door():
    return (
        at.Clip(looping=False)
        .key("transform.rotation", 0.0, (0, 0, 0), ease="out_cubic", target="Panel")
        .key("transform.rotation", 1.0, (0, 90, 0), target="Panel")
        .key("mesh_visual.color", 0.0, (1, 1, 1, 1), ease="step")
        .key("mesh_visual.color", 1.0, (1, 0, 0, 1))
        .key("attributes.open", 0.0, False)
        .key("attributes.open", 0.9, True)
        .event(1.0, "opened")
    )


def test_a_clip_is_built_sampled_and_saved(tmp_path):
    clip = door()
    assert clip.duration == 1.0 and not clip.looping and clip.length == 0.0
    assert clip.tracks == [
        ("Panel", "transform.rotation"),
        ("", "mesh_visual.color"),
        ("", "attributes.open"),
    ]
    assert clip.events == [(1.0, "opened")]
    # out_cubic halfway: 1 - 0.5**3 of the way.
    y = clip.sample("transform.rotation", 0.5, target="Panel")[1]
    assert y == pytest.approx(90 * 0.875)
    assert clip.sample("mesh_visual.color", 0.99) == (1, 1, 1, 1)
    assert clip.sample("attributes.open", 0.95) is True
    assert clip.sample("transform.scale", 0.5) is None
    assert clip.keys("transform.rotation", target="Panel") == [
        (0.0, (0.0, 0.0, 0.0), "out_cubic"),
        (1.0, (0.0, 90.0, 0.0), "linear"),
    ]
    # A key at the same time replaces the old one.
    clip.key("attributes.open", 0.9, False)
    assert len(clip.keys("attributes.open")) == 2
    assert clip.problems() == []
    path = tmp_path / "anims" / "door_open.clip.ron"
    clip.save(path)
    assert "out_cubic" in path.read_text()
    assert at.Clip.load(path) == clip
    assert "Clip(3 tracks, 1 events, 1s, once)" == repr(clip)
    assert "out_bounce" in at.Clip.eases() and "step" in at.Clip.eases()


def test_mistakes_say_what_would_work(tmp_path):
    clip = at.Clip()
    with pytest.raises(ValueError, match="can't be keyed"):
        clip.key("transform.wobble", 0, 1.0)
    with pytest.raises(TypeError, match="takes"):
        clip.key("transform.position", 0, 1.0)
    with pytest.raises(ValueError, match="unknown ease"):
        clip.key("camera.fov", 0, 60.0, ease="wobbly")
    with pytest.raises(ValueError, match="0 or more"):
        clip.key("camera.fov", -1, 60.0)
    with pytest.raises(TypeError):
        clip.key("camera.fov", 0, "sixty")
    clip.key("attributes.hp", 0, 1.0)
    with pytest.raises(TypeError, match="numbers"):
        clip.key("attributes.hp", 1, (1, 2, 3))
    with pytest.raises(ValueError, match="name"):
        clip.event(0.5, " ")
    with pytest.raises(ValueError, match=".clip.ron"):
        clip.save(tmp_path / "hp.ron")
    with pytest.raises(OSError):
        at.Clip.load(tmp_path / "missing.clip.ron")
    (tmp_path / "bad.clip.ron").write_text("(tracks: oops)")
    with pytest.raises(ValueError, match="isn't a keyframe clip"):
        at.Clip.load(tmp_path / "bad.clip.ron")
    with pytest.raises(ValueError):
        at.Clip(length=-1)


def test_the_component_lists_clip_files():
    anim = at.Animation("door_open", play_on_start=False, clip_files=["anims/door_open.clip.ron"])
    assert anim.clip_files == ["anims/door_open.clip.ron"]
    assert "clip_files=" in repr(anim)
    assert at.Animation().clip_files == []
    text = at.Scene().add(at.Entity("Door").add(at.Transform()).add(anim)).to_ron()
    assert "clip_files" in text
    loaded = at.Scene.from_ron(text)
    (got,) = [c for e in loaded.entities() for c in e.components() if isinstance(c, at.Animation)]
    assert got.clip_files == ["anims/door_open.clip.ron"]


def test_a_game_plays_clip_files(tmp_path):
    path = tmp_path / "door_open.clip.ron"
    door().save(path)
    scene = at.Scene()
    scene.add(
        at.Entity("Door")
        .add(at.Transform())
        .add(at.MeshRenderer.cube(1.0))
        .add(at.Animation("door_open", play_on_start=False, clip_files=[str(path)]))
    )
    scene.add(at.Entity("Panel").add(at.Transform()))
    game = at.Game(headless=True, fixed_delta=1 / 60)
    game.load_scene(scene)
    seen = {}

    def update(ctx):
        frame = ctx.time.frame
        d = ctx.scene["Door"]
        if frame == 1:
            seen["clips"] = d.animation.clips
            seen["playing"] = d.animation.playing
            seen["length"] = d.animation.length("door_open")
            d.animation.play("door_open", loop=False)
        if frame == 80:
            seen["panel"] = ctx.scene["Panel"].transform.rotation_euler
            seen["open"] = d.attributes.get("open")

    game.run(update, max_frames=81)
    assert seen["clips"] == ["door_open"]
    assert seen["playing"] is False
    assert seen["length"] == pytest.approx(1.0)
    assert seen["panel"][1] == pytest.approx(1.5708, abs=1e-3)
    assert seen["open"] is True


RUNNER = Path(__file__).resolve().parents[4] / "examples/oberon/meadow/models/runner.glb"


def test_bone_tracks_pose_the_models_own_bones(tmp_path):
    raise_arm = (
        at.Clip(looping=False)
        .key("bone.UpperArmL.rotation", 0.0, (0, 0, 0))
        .key("bone.UpperArmL.rotation", 0.5, (0, 0, 120))
    )
    assert raise_arm.sample("bone.UpperArmL.rotation", 0.25) == pytest.approx((0, 0, 60))
    with pytest.raises(TypeError, match="takes"):
        raise_arm.key("bone.UpperArmL.rotation", 1.0, 30.0)
    with pytest.raises(ValueError, match="bone"):
        raise_arm.key("bone..rotation", 1.0, (0, 0, 0))
    path = tmp_path / "raise_arm.clip.ron"
    raise_arm.save(path)
    assert "bone.UpperArmL.rotation" in path.read_text()
    scene = at.Scene()
    scene.add(
        at.Entity("Runner")
        .add(at.Transform())
        .add(at.MeshRenderer.model(str(RUNNER)))
        .add(at.Animation("raise_arm", clip_files=[str(path)]))
    )
    scene.add(at.Entity("Hand").add(at.Transform()).add(at.Attach("Runner", "HandL")))
    game = at.Game(headless=True, fixed_delta=1 / 60)
    game.load_scene(scene)
    seen = {}

    def update(ctx):
        if ctx.time.frame == 2:
            seen["start"] = ctx.scene["Hand"].transform.position
        if ctx.time.frame == 50:
            seen["end"] = ctx.scene["Hand"].transform.position

    game.run(update, max_frames=51)
    moved = sum((a - b) ** 2 for a, b in zip(seen["start"], seen["end"])) ** 0.5
    assert moved > 0.3, f"the hand swung with the arm ({seen})"
