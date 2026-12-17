"""Body locks, Fast, Max Speed and one-way platforms (ROADMAP H1c): the
components, saving them, and how they play (headless)."""

import pytest

import automata as at


def test_rigid_body_locks_fast_and_max_speed():
    b = at.RigidBody("dynamic", lock_position="z", lock_rotation=(True, True, True))
    assert (b.lock_position, b.lock_rotation) == ("z", "xyz")
    assert not b.fast and b.max_speed == 0.0
    b = at.RigidBody(fast=True, max_speed=12, lock_rotation="X, z")
    assert b.fast and b.max_speed == 12.0 and b.lock_rotation == "xz"
    assert repr(b) == 'RigidBody(Dynamic, lock_rotation="xz", fast=True, max_speed=12)'
    assert repr(at.RigidBody.dynamic()) == "RigidBody(Dynamic)"
    with pytest.raises(ValueError, match="axis letters"):
        at.RigidBody(lock_position="w")
    with pytest.raises(ValueError, match="max_speed"):
        at.RigidBody(max_speed=-1)


def test_one_way_colliders_and_tiles():
    c = at.Collider2D.cuboid(4, 0.2).one_way()
    assert c.one_way_direction == [0.0, 1.0]
    assert "one_way=(0, 1)" in repr(c)
    side = at.Collider3D.cuboid(0.2, 4, 4).one_way((-3, 0, 0))
    assert side.one_way_direction == [-1.0, 0.0, 0.0], "kept as a unit vector"
    assert side.one_way(None).one_way_direction is None
    assert at.Collider3D.ball(1).one_way_direction is None
    with pytest.raises(ValueError, match="non-zero"):
        at.Collider2D.ball(1).one_way((0, 0))
    with pytest.raises(ValueError, match="2 numbers"):
        at.Collider2D.ball(1).one_way((0, 1, 0))

    tiles = at.Tilemap(8, 4, one_way=[3, 2, 3])
    assert tiles.one_way == [2, 3]
    assert tiles.with_one_way([-1]).one_way == [-1]
    with pytest.raises(ValueError, match="empty cell"):
        at.Tilemap(2, 2, one_way=[0])


def test_motion_settings_save_and_load(tmp_path):
    scene = (
        at.Scene()
        .add(
            at.Entity("Bullet")
            .add(at.Transform())
            .add(at.RigidBody(fast=True, max_speed=40, lock_position="z"))
            .add(at.Collider3D.ball(0.1))
        )
        .add(at.Entity("Ledge").add(at.Transform()).add(at.Collider2D.cuboid(4, 0.2).one_way()))
        .add(at.Entity("Tiles").add(at.Transform()).add(at.Tilemap(4, 4, one_way=[2])))
        .add(at.Entity("Plain").add(at.Transform()).add(at.RigidBody.dynamic()))
    )
    path = tmp_path / "level.ron"
    scene.save(str(path))
    flat = " ".join(path.read_text().split())
    assert "fast: true" in flat and "max_speed: 40.0" in flat
    assert "one_way: Some(" in flat
    back = at.Scene.load(str(path))

    def part(name, kind):
        return next(x for x in back.find(name).components() if isinstance(x, kind))

    body = part("Bullet", at.RigidBody)
    assert (body.fast, body.max_speed, body.lock_position) == (True, 40.0, "z")
    assert part("Ledge", at.Collider2D).one_way_direction == [0.0, 1.0]
    assert part("Tiles", at.Tilemap).one_way == [2]
    assert repr(part("Plain", at.RigidBody)) == "RigidBody(Dynamic)"


def _play(scene, frames, names):
    g = at.Game(headless=True, fixed_delta=1 / 60)
    g.load_scene(scene)
    seen = {n: [] for n in names}

    @g.update
    def track(ctx):
        for n in names:
            seen[n].append(ctx.scene[n].transform.position)

    g.run(max_frames=frames)
    return seen


def test_locked_and_speed_limited_bodies_fall_differently():
    scene = (
        at.Scene()
        .add(
            at.Entity("Free")
            .add(at.Transform(position=(0.0, 50.0, 0.0)))
            .add(at.RigidBody.dynamic())
            .add(at.Collider3D.ball(0.5))
        )
        .add(
            at.Entity("Held")
            .add(at.Transform(position=(5.0, 50.0, 0.0)))
            .add(at.RigidBody(lock_position="y"))
            .add(at.Collider3D.ball(0.5))
        )
        .add(
            at.Entity("Slow")
            .add(at.Transform(position=(10.0, 50.0, 0.0)))
            .add(at.RigidBody(max_speed=2.0))
            .add(at.Collider3D.ball(0.5))
        )
    )
    seen = _play(scene, 61, ["Free", "Held", "Slow"])
    free, held, slow = (seen[n][-1][1] for n in ("Free", "Held", "Slow"))
    assert free < 46.0, free
    assert held == pytest.approx(50.0, abs=1e-3), held
    assert 47.8 < slow < 49.0, slow


DROPPER = """
def update(entity, ctx):
    entity.state["frames"] = entity.state.get("frames", 0) + 1
    if entity.state["frames"] == 90:
        entity.drop_through()
"""


def test_a_script_drops_a_body_through_a_one_way_ledge(tmp_path):
    (tmp_path / "dropper.py").write_text(DROPPER)
    ball = (
        at.Entity("Ball")
        .add(at.Transform(position=(0.0, 3.0, 0.0)))
        .add(at.RigidBody.dynamic())
        .add(at.Collider2D.ball(0.4))
    )
    ball.script = "dropper.py"
    scene = (
        at.Scene()
        .add(
            at.Entity("Ledge")
            .add(at.Transform(position=(0.0, 0.0, 0.0)))
            .add(at.Collider2D.cuboid(4, 0.2).one_way())
        )
        .add(
            at.Entity("Floor")
            .add(at.Transform(position=(0.0, -4.0, 0.0)))
            .add(at.Collider2D.cuboid(20, 0.5))
        )
        .add(ball)
    )
    scene.save(str(tmp_path / "level.ron"))
    heights = []

    def after(ctx):
        heights.append(ctx.scene["Ball"].transform.position[1])

    at.run_scene(str(tmp_path / "level.ron"), headless=True, max_frames=180, update=after)
    on_ledge = heights[80]
    assert 0.4 < on_ledge < 0.6, ("resting on the ledge", on_ledge)
    assert -3.4 < heights[-1] < -3.2, ("dropped to the floor", heights[-1])


def test_bodies_jump_up_through_one_way_tiles():
    # Row 0 solid ground (tile 1); row 3 a one-way ledge (tile 2).
    tiles = at.Tilemap.from_rows(
        ["........", "..====..", "........", "........", "########"],
        legend={"#": 1, "=": 2},
        one_way=[2],
    )
    scene = (
        at.Scene()
        .add(at.Entity("Tiles").add(at.Transform()).add(tiles))
        .add(
            at.Entity("Ball")
            .add(at.Transform(position=(4.0, 1.5, 0.0)))
            .add(at.RigidBody.dynamic())
            .add(at.Collider2D.ball(0.3))
        )
    )
    g = at.Game(headless=True, fixed_delta=1 / 60)
    g.load_scene(scene)
    heights = []

    @g.update
    def track(ctx):
        if len(heights) == 2:
            # About 9 units/s up for a ball this size.
            ctx.physics2d.apply_impulse(ctx.scene["Ball"], (0.0, 2.6))
        heights.append(ctx.scene["Ball"].transform.position[1])

    g.run(max_frames=150)
    assert max(heights) > 4.3, "up through the ledge"
    assert 4.2 < heights[-1] < 4.4, ("landed on top of it", heights[-1])
