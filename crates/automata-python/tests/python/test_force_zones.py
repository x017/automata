"""Conveyors and Force Zones from Python (H2a): the builders and what they
refuse, saving and loading, a belt carrying a crate, wind pushing bodies
whatever they weigh, and what characters read (``ctx.physics.zone_force``,
``launch``, ``ground``). What scripts see is held to Oberon's Play by
``tests/script_conformance/force_zones``."""

import automata as at
import pytest


def test_zone_builders_and_what_they_refuse():
    fan = at.ForceZone.directional((2, 0, 0), 6.0)
    assert (fan.kind, fan.direction, fan.strength) == ("directional", (1.0, 0.0, 0.0), 6.0)
    assert fan.falloff == "none" and fan.enabled
    well = at.ForceZone.radial(-4, falloff="Smooth")
    assert (well.kind, well.strength, well.falloff) == ("radial", -4.0, "smooth")
    pad = at.ForceZone.impulse((0, 1), 12, enabled=False)
    assert pad.direction == (0.0, 1.0, 0.0) and not pad.enabled
    assert repr(pad) == "ForceZone.impulse((0.0, 1.0, 0.0), 12.0, enabled=False)"
    assert fan == at.ForceZone.directional((1, 0, 0), 6.0) and fan != pad
    for bad in (
        lambda: at.ForceZone.directional((0, 0, 0)),
        lambda: at.ForceZone.directional((1, 2, 3, 4)),
        lambda: at.ForceZone.impulse((0, 1), float("nan")),
        lambda: at.ForceZone.radial(3, falloff="cubic"),
    ):
        with pytest.raises(ValueError):
            bad()

    belt = at.Collider3D.cuboid(4, 0.5, 1).surface_speed((2, 0, 0))
    assert belt.conveyor_speed == (2.0, 0.0, 0.0)
    assert "surface_speed=(2, 0, 0)" in repr(belt)
    assert at.Collider2D.cuboid(4, 0.5).surface_speed((-1, 0)).conveyor_speed == (-1.0, 0.0)
    assert "surface_speed" not in repr(at.Collider3D.ball(1))
    with pytest.raises(ValueError):
        at.Collider3D.ball(1).surface_speed((1, 0))
    with pytest.raises(ValueError):
        at.Collider2D.ball(1).surface_speed((1, 0, 0))


def test_zones_and_belts_save_and_load(tmp_path):
    scene = (
        at.Scene()
        .add(at.Entity("Fan").add(at.Collider3D.cuboid(2, 2, 2).sensor(True))
             .add(at.ForceZone.directional((0, 1, 0), 15, falloff="linear")))
        .add(at.Entity("Belt").add(at.Collider2D.cuboid(6, 1).surface_speed((3, 0))))
    )
    path = str(tmp_path / "level.ron")
    scene.save(path)
    text = (tmp_path / "level.ron").read_text()
    assert "force_zone" in text and "surface_speed" in text
    back = at.Scene.load(path)
    fan = next(e for e in back.entities() if e.name == "Fan")
    zone = next(c for c in fan.components() if isinstance(c, at.ForceZone))
    assert zone == at.ForceZone.directional((0, 1, 0), 15, falloff="linear")
    belt = next(e for e in back.entities() if e.name == "Belt")
    collider = next(c for c in belt.components() if isinstance(c, at.Collider2D))
    assert collider.conveyor_speed == (3.0, 0.0)


def _play(scene, frames, update=None):
    g = at.Game(headless=True, fixed_delta=1 / 60)
    g.load_scene(scene)
    seen = []

    @g.update
    def track(ctx):
        seen.append({e: ctx.scene[e].transform.position for e in ("A", "B")})
        if update is not None:
            update(ctx)

    g.run(max_frames=frames)
    return seen


def test_a_belt_carries_a_crate_and_wind_pushes_any_weight():
    belt = (
        at.Scene()
        .add(at.Entity("Belt").add(at.Transform(position=(0, -0.5, 0)))
             .add(at.Collider3D.cuboid(40, 1, 4).surface_speed((2, 0, 0))))
        .add(at.Entity("A").add(at.Transform(position=(0, 0.5, 0)))
             .add(at.RigidBody.dynamic()).add(at.Collider3D.cuboid(1, 1, 1)))
        .add(at.Entity("B").add(at.Transform(position=(0, 0.5, 3)))
             .add(at.RigidBody.dynamic()).add(at.Collider3D.cuboid(1, 1, 1)))
    )
    seen = _play(belt, 121)
    # Up to belt speed within the first second, then 2 m/s.
    x0, x1 = seen[60]["A"][0], seen[120]["A"][0]
    assert (x1 - x0) == pytest.approx(2.0, abs=0.2), (x0, x1)

    wind = (
        at.Scene()
        .add(at.Entity("Gust").add(at.Collider3D.cuboid(100, 100, 100).sensor(True))
             .add(at.ForceZone.directional((1, 0, 0), 3)))
        .add(at.Entity("A").add(at.Transform(position=(0, 0, 0)))
             .add(at.RigidBody(gravity_scale=0.0)).add(at.Collider3D.ball(0.5)))
        .add(at.Entity("B").add(at.Transform(position=(0, 0, 5)))
             .add(at.RigidBody(gravity_scale=0.0)).add(at.Collider3D.ball(0.5).density(20)))
    )
    seen = _play(wind, 61)
    a, b = seen[-1]["A"][0], seen[-1]["B"][0]
    # x = a t² / 2 = 1.5 m after a second, light or heavy.
    assert a == pytest.approx(1.5, abs=0.12) and b == pytest.approx(a, abs=1e-3), (a, b)


def test_characters_read_pushes_launches_and_ground():
    scene = (
        at.Scene()
        .add(at.Entity("Floor").add(at.Transform(position=(0, -0.5, 0)))
             .add(at.Collider2D.cuboid(40, 1)))
        .add(at.Entity("A").add(at.Transform(position=(0, 1, 0)))
             .add(at.RigidBody.kinematic_position()).add(at.Collider2D.capsule(0.4, 0.3))
             .add(at.CharacterController(snap_to_ground=0.2)).add(at.CharacterVelocity((0, -2, 0))))
        .add(at.Entity("B").add(at.Transform(position=(30, 0, 0))))
        .add(at.Entity("Pad").add(at.Transform(position=(0, 0.5, 0)))
             .add(at.Collider2D.cuboid(2, 1).sensor(True)).add(at.ForceZone.impulse((0, 1), 9)))
        .add(at.Entity("Breeze").add(at.Transform(position=(0, 1, 0)))
             .add(at.Collider2D.cuboid(4, 4).sensor(True)).add(at.ForceZone.directional((-1, 0), 2)))
    )
    reads = []

    def read(ctx):
        hero = ctx.scene["A"]
        p = ctx.physics2d
        floor = ctx.scene["Floor"]
        reads.append((p.zone_force(hero), p.launch(hero), p.ground(hero) == floor.id))
        # The 3D world knows nothing of 2D characters.
        assert ctx.physics.zone_force(hero) == (0.0, 0.0, 0.0)
        assert ctx.physics.launch(hero) is None and ctx.physics.ground(hero) is None

    _play(scene, 30, read)
    launches = [r[1] for r in reads if r[1] is not None]
    assert launches == [(0.0, 9.0, 0.0)], reads[:4]
    assert reads[-1][0] == pytest.approx((-2.0, 0.0, 0.0))
    assert reads[-1][2], "standing on the floor"
