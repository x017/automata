"""``at.PrefabBrush``: a group that Oberon paints prefab copies into."""

import pytest

import automata as at


def brush_of(entity):
    (brush,) = [c for c in entity.components() if isinstance(c, at.PrefabBrush)]
    return brush


def test_defaults_and_palette_entries():
    brush = at.PrefabBrush()
    assert brush.palette == []
    assert brush.density == 0.25 and brush.spacing == 1.5 and brush.turn == 360.0
    assert brush.scale == pytest.approx((0.8, 1.2))
    assert brush.align == 0.0 and brush.offset == 0.0 and brush.max_slope == 90.0
    rocks = at.PrefabBrush(
        ["prefabs/rock.prefab", ("prefabs\\tree.prefab", 3.0)],
        density=1.0,
        spacing=2.0,
        turn=45.0,
        scale=(1.0, 1.5),
        align=0.5,
        offset=-0.1,
        max_slope=30.0,
    )
    assert rocks.palette == [("prefabs/rock.prefab", 1.0), ("prefabs/tree.prefab", 3.0)]
    assert (rocks.density, rocks.spacing, rocks.turn) == (1.0, 2.0, 45.0)
    assert rocks.scale == (1.0, 1.5) and rocks.align == 0.5
    assert rocks.offset == pytest.approx(-0.1) and rocks.max_slope == 30.0
    assert rocks == rocks and rocks != brush
    assert "PrefabBrush" in repr(rocks)


def test_bad_settings_say_what_was_wrong():
    with pytest.raises(TypeError):
        at.PrefabBrush([3])
    with pytest.raises(ValueError):
        at.PrefabBrush([""])
    with pytest.raises(ValueError):
        at.PrefabBrush([("rock.prefab", 0.0)])
    for bad in (
        {"density": -1.0},
        {"spacing": -0.5},
        {"turn": 400.0},
        {"align": 2.0},
        {"max_slope": 95.0},
        {"scale": (1.5, 1.0)},
        {"scale": (0.0, 1.0)},
        {"offset": float("nan")},
    ):
        with pytest.raises(ValueError):
            at.PrefabBrush(**bad)


def test_brushes_round_trip_through_scene_files(tmp_path):
    brush = at.PrefabBrush([("prefabs/rock.prefab", 2.0)], density=0.5, max_slope=40.0)
    scene = at.Scene().add(at.Entity("rocks").add(at.Transform()).add(brush))
    text = scene.to_ron()
    assert "prefab_brush" in text and "rock.prefab" in text
    path = tmp_path / "level.ron"
    scene.save(str(path))
    assert brush_of(at.Scene.load(str(path)).find("rocks")) == brush


def test_painted_copies_ride_on_their_group_from_the_first_frame():
    group = (
        at.Entity("rocks")
        .add(at.Transform(position=(10.0, 0.0, 0.0)))
        .add(at.PrefabBrush(["prefabs/rock.prefab"]))
    )
    copy = (
        at.Entity("Rock 1")
        .add(at.Transform(position=(1.0, 0.5, 0.0)))
        .add(at.Attach("rocks"))
    )
    game = at.Game(headless=True, fixed_delta=1 / 60)
    game.load_scene(at.Scene().add(group).add(copy))
    seen = {}

    def update(ctx):
        frame = ctx.time.frame
        seen.setdefault("first", ctx.scene["Rock 1"].transform.position)
        if frame == 1:
            ctx.scene["rocks"].transform.position = (0.0, 0.0, 5.0)
        if frame == 3:
            seen["moved"] = ctx.scene["Rock 1"].transform.position

    game.run(update, max_frames=4)
    assert seen["first"] == pytest.approx((11.0, 0.5, 0.0), abs=1e-4)
    assert seen["moved"] == pytest.approx((1.0, 0.5, 5.0), abs=1e-4)
