"""Vehicles from Python (H2b): the builders and what they refuse, saving
and loading, a 3D car on its wheels (drive, steer, brake, reverse) and a
top-down 2D car, driven through ``EntityView.vehicle_edit`` as scripts'
``entity.vehicle`` does. What scripts see is held to Oberon's Play by
``tests/script_conformance/vehicles``."""

import math

import automata as at
import pytest


def test_vehicle_builders_and_what_they_refuse():
    w = at.Wheel((0.8, 0, -1.2), 0.4, steers=True, drives=False, node="wheel_fl")
    assert w.position == pytest.approx((0.8, 0.0, -1.2)) and w.radius == pytest.approx(0.4)
    assert w.steers and not w.drives and w.node == "wheel_fl"
    assert (w.suspension, w.travel, w.stiffness, w.damping, w.grip) == pytest.approx((0.3, 0.2, 40.0, 4.0, 2.0))

    car = at.Vehicle.four_wheels(1.6, 2.6, 0.3, 0.35, top_speed=30, controls=False)
    assert len(car.wheels) == 4 and car.top_speed == 30.0 and not car.controls
    names = [w.node for w in car.wheels]
    assert names == ["wheel_fl", "wheel_fr", "wheel_rl", "wheel_rr"]
    front, rear = car.wheels[0], car.wheels[3]
    assert front.steers and not front.drives and rear.drives and not rear.steers
    assert front.position[2] < 0 < rear.position[2], "the front is toward -Z"
    assert "4 wheels" in repr(car) and "controls=False" in repr(car)
    assert car == at.Vehicle.four_wheels(1.6, 2.6, 0.3, 0.35, top_speed=30, controls=False)
    assert car != at.Vehicle()

    flat = at.Vehicle(grip=10, wheelbase=1.5, steer_angle=200)
    assert flat.wheels == [] and flat.grip == 10.0 and flat.steer_angle == 89.0
    for bad in (
        lambda: at.Wheel(radius=0),
        lambda: at.Wheel((1, 2)),
        lambda: at.Wheel(stiffness=-1),
        lambda: at.Vehicle(acceleration=float("nan")),
        lambda: at.Vehicle.four_wheels(track=0),
        lambda: at.Vehicle.four_wheels(braking=-3),
    ):
        with pytest.raises(ValueError):
            bad()
    with pytest.raises(TypeError):
        at.Vehicle.four_wheels(colour="red")


def test_vehicles_save_and_load(tmp_path):
    car = at.Vehicle.four_wheels(1.4, 2.2, 0.25, 0.3, acceleration=9)
    scene = at.Scene().add(
        at.Entity("Kart").add(at.RigidBody.dynamic()).add(at.Collider3D.cuboid(1.4, 0.5, 2.2)).add(car)
    )
    path = str(tmp_path / "track.ron")
    scene.save(path)
    assert "vehicle" in (tmp_path / "track.ron").read_text()
    kart = next(e for e in at.Scene.load(path).entities() if e.name == "Kart")
    back = next(c for c in kart.components() if isinstance(c, at.Vehicle))
    assert back == car


def _kart_scene():
    return (
        at.Scene()
        .add(at.Entity("Ground").add(at.Transform(position=(0, -0.5, 0)))
             .add(at.Collider3D.cuboid(400, 1, 400)))
        .add(at.Entity("Kart").add(at.Transform(position=(0, 0.7, 0)))
             .add(at.RigidBody.dynamic()).add(at.Collider3D.cuboid(1.2, 0.4, 2.0))
             .add(at.Vehicle.four_wheels(1.2, 1.8, 0.3, 0.3)))
    )


def _drive(scene, frames, inputs, name="Kart"):
    """Runs `frames` frames; `inputs(frame)` is the `vehicle_edit` for each
    (or None). Returns each frame's (position, vehicle_state)."""
    g = at.Game(headless=True, fixed_delta=1 / 60, log_filter="error")
    g.load_scene(scene)
    seen = []

    @g.update
    def step(ctx):
        car = ctx.scene[name]
        seen.append((car.transform.position, car.vehicle_state))
        edit = inputs(len(seen))
        if edit:
            car.vehicle_edit(**edit)

    g.run(max_frames=frames)
    return seen


def test_a_car_drives_on_its_wheels_steers_brakes_and_reverses():
    def inputs(frame):
        if frame == 1:
            return {"throttle": 1.0}
        if frame == 120:
            return {"steer": 1.0}
        if frame == 180:
            return {"throttle": 0.0, "steer": 0.0, "brake": 1.0}
        if frame == 300:
            return {"brake": 0.0, "throttle": -1.0}
        return None

    seen = _drive(_kart_scene(), 420, inputs)
    pos, st = seen[0]
    assert st["n"] == 4 and st["ctl"] and len(st["wheels"]) == 4

    pos, st = seen[110]
    assert not st["ctl"], "a script's input takes the car over"
    assert st["t"] == 1.0 and st["gnd"] and all(w["on"] for w in st["wheels"])
    assert st["speed"] > 8.0 and pos[2] < -5.0, (st["speed"], pos)
    assert 0.3 < pos[1] < 1.0, "riding on its suspension"
    assert st["wheels"][2]["spin"] > 10.0, "the wheels roll"

    pos, st = seen[170]
    assert st["steering"] == pytest.approx(1.0)
    assert st["wheels"][0]["steer"] == pytest.approx(30.0, abs=0.5)
    assert st["wheels"][2]["steer"] == 0.0
    assert pos[0] > 1.0, "turning right"

    _, st = seen[290]
    assert abs(st["speed"]) < 0.3, "the brakes stop it"
    pos, st = seen[-1]
    assert -7.0 < st["speed"] < -3.0, "it reverses, slower"
    # Still upright after the turn.
    assert 0.3 < pos[1] < 1.0


def test_a_top_down_car_drives_along_its_y_and_turns():
    scene = at.Scene().add(
        at.Entity("Car").add(at.Transform(position=(0, 0, 0)))
        .add(at.RigidBody.dynamic()).add(at.Collider2D.cuboid(1, 2))
        .add(at.Vehicle(top_speed=10))
    )

    def inputs(frame):
        if frame == 1:
            return {"throttle": 1.0}
        if frame == 90:
            return {"steer": 0.5}
        return None

    seen = _drive(scene, 150, inputs, name="Car")
    pos, st = seen[85]
    assert st["gnd"] and st["n"] == 0
    assert pos[1] > 4.0 and abs(pos[0]) < 1e-3, "up its +Y, with no gravity"
    assert st["speed"] == pytest.approx(10.0, abs=0.5), "held at top speed"
    pos, st = seen[-1]
    assert pos[0] > 0.5, "turning right"
    assert math.isclose(st["steering"], 0.5, abs_tol=1e-3)
