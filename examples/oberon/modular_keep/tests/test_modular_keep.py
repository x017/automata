"""Tests for Modular Keep: a level made in Oberon from blocks, a modular
kit that snaps together, Drop to Floor and the Prefab Brush.

    pytest examples/oberon/modular_keep/tests

The level is built (and checked against these files) by the Oberon test
``crates/oberon/tests/modular_keep.rs``. These tests load it as a game:
the kit's linked prefab copies keep their snap points where they joined,
the dropped crates rest where they landed, and the camera tours.
"""

import math
import os

import pytest

import automata as at

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")


def components(entity, kind):
    return [c for c in entity.components() if isinstance(c, kind)]


def test_the_kit_prefabs_carry_their_snap_points():
    for name, kinds in (("wall", 2), ("doorway", 2), ("pillar", 1)):
        prefab = at.Prefab.load(os.path.join(GAME, "prefabs", f"{name}.prefab"))
        root, *parts = prefab.entities()
        assert components(root, at.Block), name
        points = [p for p in parts if components(p, at.SnapPoint)]
        assert len(points) == kinds, name
        for p in points:
            assert components(p, at.SnapPoint)[0].kind == "wall"
            assert components(p, at.Attach)[0].to == root.name


def test_the_level_is_linked_kit_pieces_crates_and_painted_rocks():
    scene = at.Scene.load(LEVEL)
    prefabs = {}
    for e in scene.entities():
        if e.prefab:
            prefabs[e.prefab] = prefabs.get(e.prefab, 0) + 1
    # A wall is three entities (the wall and its two ends), a pillar two.
    assert prefabs["prefabs/wall.prefab"] == 15 * 3
    assert prefabs["prefabs/doorway.prefab"] == 3
    assert prefabs["prefabs/pillar.prefab"] == 4 * 2
    assert prefabs["prefabs/crate.prefab"] == 5
    assert prefabs["prefabs/rock.prefab"] + prefabs["prefabs/bush.prefab"] >= 25
    brush = components(scene.find("Rocks"), at.PrefabBrush)[0]
    assert [p for p, _ in brush.palette] == ["prefabs/rock.prefab", "prefabs/bush.prefab"]


def is_snap_point(name):
    """The kit's snap points: "Wall End L 3", "Door End R", "Pillar Foot 2"."""
    return bool(name) and (" End " in f"{name} " or name.startswith("Pillar Foot"))


def crates(ctx):
    return {e.name: e.transform.position for e in ctx.scene if (e.name or "").startswith("Crate")}


def test_a_headless_run_keeps_the_kit_joined_and_the_crates_at_rest():
    seen = {}

    def after(ctx):
        frame = ctx.time.frame
        if frame == 2:
            seen["points"] = [e.transform.position for e in ctx.scene if is_snap_point(e.name)]
            seen["crates"] = crates(ctx)
            seen["camera"] = ctx.scene["Tour Camera"].camera_3d.position
        if frame == 120:
            seen["crates_later"] = crates(ctx)
            seen["camera_later"] = ctx.scene["Tour Camera"].camera_3d.position

    at.run_scene(LEVEL, headless=True, max_frames=120, update=after, fixed_delta=1 / 60)

    # Every end joins another end or a pillar's foot, on the ground.
    points = seen["points"]
    assert len(points) == 4 + 16 * 2
    for p in points:
        assert p[1] == pytest.approx(0.0, abs=1e-3)
        partners = [q for q in points if q is not p and math.dist(p, q) < 1e-3]
        assert partners, f"an end at {p} joins nothing"

    # Dropped to the floor: physics leaves them where they are.
    assert len(seen["crates"]) == 5
    for name, start in seen["crates"].items():
        later = seen["crates_later"][name]
        assert math.dist(start, later) < 0.05, f"{name}: {start} -> {later}"

    # The tour camera drifts round the keep, keeping its distance.
    target = (2.0, 1.0, 0.0)
    a, b = seen["camera"], seen["camera_later"]
    assert math.dist(a, b) > 0.1
    assert math.dist(a, target) == pytest.approx(28.0, abs=0.1)
    assert math.dist(b, target) == pytest.approx(28.0, abs=0.1)
