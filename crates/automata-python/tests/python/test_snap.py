"""``at.SnapPoint``: where modular kit pieces join in Oberon."""

import pytest

import automata as at


def snap_of(entity):
    (point,) = [c for c in entity.components() if isinstance(c, at.SnapPoint)]
    return point


def test_kinds_and_what_joins():
    assert at.SnapPoint().kind == ""
    door = at.SnapPoint(" door ")
    assert door.kind == "door", "trimmed"
    assert door.joins(at.SnapPoint("DOOR")), "case doesn't matter"
    assert not door.joins(at.SnapPoint("window"))
    assert door.joins(at.SnapPoint()) and at.SnapPoint().joins(door), "empty joins anything"
    assert door == at.SnapPoint("door") and door != at.SnapPoint("wall")
    assert repr(door) == 'SnapPoint("door")'
    with pytest.raises(AttributeError):
        door.kind = "wall"  # frozen, like the other small value components


def wall_kit():
    """A wall piece with a snap point at each end, riding on it."""
    wall = (
        at.Entity("Wall")
        .add(at.Transform(position=(0.0, 1.5, 0.0)))
        .add(at.Block("box", (4.0, 3.0, 0.5)))
    )
    ends = [
        at.Entity(f"Wall End {i}")
        .add(at.Transform(position=(x, -1.5, 0.0)))
        .add(at.SnapPoint("wall"))
        .add(at.Attach("Wall"))
        for i, x in enumerate((-2.0, 2.0))
    ]
    return [wall, *ends]


def test_snap_points_round_trip_through_scenes_and_prefabs(tmp_path):
    scene = at.Scene()
    for e in wall_kit():
        scene.add(e)
    text = scene.to_ron()
    assert "snap_point" in text and '"wall"' in text
    path = tmp_path / "kit.ron"
    scene.save(str(path))
    back = at.Scene.load(str(path))
    assert snap_of(back.find("Wall End 1")) == at.SnapPoint("wall")
    # An empty kind still saves the marker.
    lone = at.Scene().add(at.Entity("Any").add(at.Transform()).add(at.SnapPoint()))
    assert snap_of(at.Scene.from_ron(lone.to_ron()).find("Any")).kind == ""

    prefab = at.Prefab(wall_kit())
    prefab.save(str(tmp_path / "wall.prefab"))
    loaded = at.Prefab.load(str(tmp_path / "wall.prefab"))
    kinds = [
        snap_of(e).kind
        for e in loaded.entities()
        if any(isinstance(c, at.SnapPoint) for c in e.components())
    ]
    assert kinds == ["wall", "wall"]


def test_a_running_game_carries_snap_points_along_and_ignores_them():
    scene = at.Scene()
    for e in wall_kit():
        scene.add(e)
    game = at.Game(headless=True, fixed_delta=1 / 60)
    game.load_scene(scene)
    seen = {}

    def update(ctx):
        if ctx.time.frame == 1:
            ctx.scene["Wall"].transform.position = (10.0, 1.5, 0.0)
        if ctx.time.frame == 3:
            seen["end"] = ctx.scene["Wall End 1"].transform.position

    game.run(update, max_frames=4)
    # The end rides on the wall, (2, -1.5, 0) from it, and nothing else
    # (no snapping at run time) moved it.
    assert seen["end"] == pytest.approx((12.0, 0.0, 0.0), abs=1e-4)
