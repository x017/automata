"""The Character Motor from Python: the builders and what they refuse,
saving and loading (settings only), and a character walked and jumped
through ``EntityView.motor_edit`` as scripts' ``entity.motor`` does. What
scripts see is held to Oberon's Play by
``tests/script_conformance/character_motor``."""

import automata as at
import pytest


def test_motor_builders_and_what_they_refuse():
    m = at.CharacterMotor()
    assert (m.speed, m.acceleration, m.deceleration) == (5.0, 40.0, 60.0)
    assert (m.turn_speed, m.jump_speed, m.gravity, m.max_fall_speed) == (14.0, 7.0, 20.0, 50.0)
    assert (m.air_control, m.coyote_time, m.jump_buffer) == pytest.approx((0.4, 0.1, 0.12))
    assert repr(m) == "CharacterMotor()"
    flat = at.CharacterMotor.platformer(speed=7)
    assert (flat.speed, flat.jump_speed, flat.gravity, flat.turn_speed) == (7.0, 11.0, 28.0, 0.0)
    assert "speed=7.0" in repr(flat) and "turn_speed=0.0" in repr(flat)
    assert at.CharacterMotor(speed=8) == at.CharacterMotor(speed=8.0) != m
    with pytest.raises(TypeError, match='no setting "sped"'):
        at.CharacterMotor(sped=3)
    for bad in (dict(speed=-1), dict(gravity=float("nan"))):
        with pytest.raises(ValueError):
            at.CharacterMotor(**bad)


def _hero_scene(motor):
    return (
        at.Scene()
        .add(at.Entity("Ground").add(at.Transform(position=(0, -0.5, 0)))
             .add(at.Collider3D.cuboid(40, 1, 10)))
        .add(at.Entity("Hero").add(at.Transform(position=(0, 1, 0)))
             .add(at.RigidBody.kinematic_position()).add(at.Collider3D.capsule(0.4, 0.3))
             .add(at.CharacterController(snap_to_ground=0.2)).add(motor))
    )


def test_motors_save_and_load_their_settings(tmp_path):
    path = str(tmp_path / "level.ron")
    _hero_scene(at.CharacterMotor(speed=9, coyote_time=0.2)).save(path)
    text = (tmp_path / "level.ron").read_text()
    assert "character_motor" in text and "speed: 9.0" in text
    back = at.Scene.load(path)
    hero = next(e for e in back.entities() if e.name == "Hero")
    motor = next(c for c in hero.components() if isinstance(c, at.CharacterMotor))
    assert motor == at.CharacterMotor(speed=9, coyote_time=0.2)


def test_a_character_walks_and_jumps_on_its_motor():
    g = at.Game(headless=True, fixed_delta=1 / 60)
    g.load_scene(_hero_scene(at.CharacterMotor()))
    seen = []

    @g.update
    def drive(ctx):
        hero = ctx.scene["Hero"]
        frame = len(seen)
        state = hero.motor_state
        seen.append((hero.transform.position, state))
        if frame == 0:
            assert state["g"] is False and state["w"] == [0.0, 0.0]
            hero.motor_edit(move=(1.0, 0.0), speed=6.0)
            assert hero.motor_state["speed"] == 6.0  # this frame's view sees it
        if frame == 50:
            hero.motor_edit(jump=True)
        if frame == 80:
            hero.motor_edit(move=(0.0, 0.0), velocity=(0.0, 0.0, 0.0))
        with pytest.raises(TypeError):
            hero.motor_edit(warp=1)

    g.run(max_frames=100)
    walked = seen[50][0][0] - seen[20][0][0]
    assert walked == pytest.approx(3.0, abs=0.05), walked  # 6 m/s for half a second
    assert seen[49][1]["g"] and seen[49][1]["v"][0] == pytest.approx(6.0)
    top = max(p[1] for p, _ in seen[50:80])
    assert top - seen[49][0][1] == pytest.approx(7.0 ** 2 / 40, abs=0.15)  # v² / 2g
    assert seen[99][1]["v"][0] == 0.0  # stopped dead by the velocity write
    assert seen[99][1]["w"] == [0.0, 0.0]
