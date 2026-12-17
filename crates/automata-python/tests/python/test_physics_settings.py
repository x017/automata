"""Physics Settings (ROADMAP H1a): the scene's physics rate and smooth
motion, and game speed that doesn't depend on the frame rate."""

import pytest

import automata as at


def _falling_scene(settings=None):
    scene = at.Scene().add(
        at.Entity("ball")
        .add(at.Transform(position=(0.0, 50.0, 0.0)))
        .add(at.RigidBody.dynamic())
        .add(at.Collider3D.ball(0.5))
    )
    if settings is not None:
        scene.add(at.Entity("Physics").add(settings))
    return scene


def _fall(settings=None, frames=30, **game):
    """How far the ball falls in `frames` frames."""
    g = at.Game(headless=True, **game)
    g.load_scene(_falling_scene(settings))
    heights = []

    @g.update
    def track(ctx):
        heights.append(ctx.scene["ball"].transform.position[1])

    g.run(max_frames=frames)
    return 50.0 - heights[-1]


def test_settings_have_defaults_checks_and_a_repr():
    s = at.PhysicsSettings()
    assert (s.rate, s.smooth) == (60, True)
    assert s.timestep == pytest.approx(1 / 60)
    s = at.PhysicsSettings(rate=120, smooth=False)
    assert (s.rate, s.smooth) == (120, False)
    assert repr(s) == "PhysicsSettings(rate=120, smooth=False)"
    for bad in (0, 9, 241, 1000):
        with pytest.raises(ValueError, match="10 to 240"):
            at.PhysicsSettings(rate=bad)


def test_settings_save_and_load_with_the_scene(tmp_path):
    path = tmp_path / "level.ron"
    _falling_scene(at.PhysicsSettings(rate=30, smooth=False)).save(str(path))
    text = path.read_text()
    assert "physics_settings" in text and "rate: 30" in text
    loaded = at.Scene.load(str(path))
    physics = loaded.find("Physics")
    found = [c for c in physics.components() if isinstance(c, at.PhysicsSettings)]
    assert [(c.rate, c.smooth) for c in found] == [(30, False)]


def test_the_game_runs_at_the_same_speed_whatever_the_rate():
    # Fixed 60 fps frames: one simulated second either way.
    at60 = _fall(fixed_delta=1 / 60, frames=60)
    at30 = _fall(at.PhysicsSettings(rate=30), fixed_delta=1 / 60, frames=60)
    at120 = _fall(at.PhysicsSettings(rate=120), fixed_delta=1 / 60, frames=60)
    # About half of g in a second.
    for fall in (at60, at30, at120):
        assert fall == pytest.approx(4.9, abs=0.5)


def test_flat_out_headless_frames_take_one_step_of_the_scenes_rate():
    # No frame pacing and no fixed delta: one physics step per frame.
    at60 = _fall(frames=30)
    at30 = _fall(at.PhysicsSettings(rate=30), frames=30)
    # 30 steps: half a second at 60 Hz, a whole one at 30 Hz.
    assert at60 == pytest.approx(1.2, abs=0.3)
    assert at30 == pytest.approx(4.9, abs=0.6)
