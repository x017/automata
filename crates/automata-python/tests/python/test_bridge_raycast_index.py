"""Oberon's bridge (``crates/oberon/src/bridge.py``) answers ray casts from a
grid of the frame's colliders once a scene has many. The grid must give
exactly the hits that testing every collider gives."""

import importlib.util
import math
import os
import random
import sys

import automata.script_api as script_api

BRIDGE = os.path.join(
    os.path.dirname(__file__), "..", "..", "..", "oberon", "src", "bridge.py"
)


def load_bridge():
    sys.modules.setdefault("_automata_script_api", script_api)
    spec = importlib.util.spec_from_file_location("oberon_bridge_under_test", BRIDGE)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def brute_force(bridge, shapes, o, d, max_distance, ignore_id, meshes):
    best = None
    for s in shapes:
        if s[0] == ignore_id:
            continue
        hit = bridge._hit_shape(s, o, d, meshes)
        if hit is not None and hit[0] <= max_distance and (best is None or hit[0] < best[1]):
            best = (s[0], hit[0])
    return best


def random_scene(rng, count):
    shapes = [[0, "box", 0.0, -0.5, 0.0, 0.0, 0.0, 0.0, 1.0, 60.0, 0.5, 60.0]]  # a big ground
    for i in range(1, count):
        c = [rng.uniform(-30, 30), rng.uniform(0, 6), rng.uniform(-30, 30)]
        axis = [rng.uniform(-1, 1) for _ in range(3)]
        n = math.sqrt(sum(a * a for a in axis)) or 1.0
        half = rng.uniform(0, math.pi)
        q = [a / n * math.sin(half) for a in axis] + [math.cos(half)]
        kind = rng.choice(("ball", "box", "capsule"))
        if kind == "ball":
            shapes.append([i, "ball", *c, rng.uniform(0.2, 1.5)])
        elif kind == "box":
            shapes.append([i, "box", *c, *q, *(rng.uniform(0.1, 2.0) for _ in range(3))])
        else:
            shapes.append([i, "capsule", *c, *q, rng.uniform(0.1, 1.0), rng.uniform(0.1, 0.6)])
    return shapes


def test_the_grid_finds_the_same_hits_as_testing_everything():
    bridge = load_bridge()
    rng = random.Random(7)
    for count in (10, 300):
        shapes = random_scene(rng, count)
        index = bridge.ShapeIndex(shapes)
        assert (index.cells is None) == (count < bridge.ShapeIndex.GRID_FROM)
        for _ in range(400):
            o = (rng.uniform(-35, 35), rng.uniform(-1, 8), rng.uniform(-35, 35))
            d = [rng.uniform(-1, 1) for _ in range(3)]
            n = math.sqrt(sum(v * v for v in d))
            d = tuple(v / n for v in d)
            max_distance = rng.choice((5.0, 40.0, 100.0))
            ignore = rng.choice((None, rng.randrange(count)))
            got = index.raycast(o, d, max_distance, ignore)
            want = brute_force(bridge, shapes, o, d, max_distance, ignore, None)
            if want is None:
                assert got is None
            else:
                assert got is not None and math.isclose(got[3], want[1], abs_tol=1e-9)


def test_axis_aligned_rays_walk_the_grid():
    bridge = load_bridge()
    shapes = [[i, "ball", float(i * 2), 0.0, 0.0, 0.5] for i in range(50)]
    index = bridge.ShapeIndex(shapes)
    hit = bridge.raycast_shapes(shapes, (-5.0, 0.0, 0.0), (1, 0, 0), 100.0, index=index)
    assert hit[0] == 0 and math.isclose(hit[3], 4.5)
    hit = bridge.raycast_shapes(shapes, (200.0, 0.0, 0.0), (-1, 0, 0), 150.0, ignore_id=49, index=index)
    assert hit[0] == 48 and math.isclose(hit[3], 200.0 - 96.0 - 0.5)
    assert bridge.raycast_shapes(shapes, (0.0, 5.0, 0.0), (1, 0, 0), 100.0, index=index) is None


def terrain_mesh(bridge, cols, rows, size_x, size_z, height):
    """A grid mesh as Oberon sends a terrain, and the same surface as plain
    triangles (split the way the physics world splits its cells)."""
    verts = []
    for j in range(rows):
        for i in range(cols):
            x = (i / (cols - 1) - 0.5) * size_x
            z = (j / (rows - 1) - 0.5) * size_z
            verts += [x, height(x, z), z]
    tris = []
    for j in range(rows - 1):
        for i in range(cols - 1):
            p00, p10 = j * cols + i, j * cols + i + 1
            p01, p11 = (j + 1) * cols + i, (j + 1) * cols + i + 1
            tris += [p00, p01, p11, p00, p11, p10]
    return bridge.Mesh(verts, [], (cols, rows)), bridge.Mesh(verts, tris)


def test_terrain_grids_are_walked_cell_by_cell():
    bridge = load_bridge()
    rng = random.Random(7)
    grid, plain = terrain_mesh(
        bridge, 17, 13, 32.0, 24.0, lambda x, z: 3.0 * math.sin(x * 0.4) * math.cos(z * 0.3) + 0.1 * x
    )
    shape = [5, "mesh", 2.0, 1.0, -3.0, 0.0, 0.0, 0.0, 1.0, "t"]
    hits = 0
    for n in range(400):
        o = (rng.uniform(-25, 25), rng.uniform(-6, 12), rng.uniform(-20, 20))
        if n % 4 == 0:  # straight down, the common case
            d = (0.0, -1.0, 0.0)
        else:
            d = (rng.uniform(-1, 1), rng.uniform(-1, 0.3), rng.uniform(-1, 1))
            length = math.sqrt(sum(c * c for c in d))
            d = tuple(c / length for c in d)
        a = bridge._hit_shape(shape, o, d, {"t": grid})
        b = bridge._hit_shape(shape, o, d, {"t": plain})
        assert (a is None) == (b is None), (o, d, a, b)
        if a is not None:
            hits += 1
            assert math.isclose(a[0], b[0], abs_tol=1e-6), (o, d, a, b)
            assert all(math.isclose(p, q, abs_tol=1e-6) for p, q in zip(a[1], b[1]))
    assert hits > 60


def test_rays_limited_to_layers_skip_the_other_layers():
    # H1b: Oberon sends the layer names and each non-Default collider's bit.
    bridge = load_bridge()
    rng = random.Random(11)
    for count in (10, 300):
        shapes = random_scene(rng, count)
        backend = bridge.BridgeBackend()
        backend.set_shapes(shapes)
        names = ["Default", "Player", "World"]
        bits = {s[0]: 1 << (s[0] % 3) for s in shapes if s[0] % 3}
        backend.set_layers(names, list(bits.items()))
        for _ in range(100):
            o = (rng.uniform(-30, 30), rng.uniform(1, 8), rng.uniform(-30, 30))
            d = [rng.uniform(-1, 1), rng.uniform(-1, 0.2), rng.uniform(-1, 1)]
            n = math.sqrt(sum(a * a for a in d)) or 1.0
            d = (d[0] / n, d[1] / n, d[2] / n)
            for layers, keep in (
                (["World"], {2}),
                (["Default", "Player"], {0, 1}),
                (["default"], {0}),
                (["Nope"], set()),
            ):
                visible = [s for s in shapes if s[0] % 3 in keep]
                want = brute_force(bridge, visible, o, d, 80.0, None, {})
                got = backend.raycast(o, d, 80.0, None, layers)
                got = None if got is None else (got[0], got[3])
                if want is None:
                    assert got is None, (layers, got)
                else:
                    assert got[0] == want[0] and abs(got[1] - want[1]) < 1e-6, (layers, got, want)
        # No layers given: everything is hit, as before.
        assert backend.raycast((0, 20, 0), (0, -1, 0), 80.0, None) is not None


def test_moved_shapes_are_refiled_and_hit_as_a_fresh_grid_would():
    """Oberon sends only the collider rows that changed (``"colsd"``); the
    grid refiles those rather than starting over, and must answer exactly
    as a grid built from scratch, ties included."""
    bridge = load_bridge()
    rng = random.Random(11)
    shapes = random_scene(rng, 300)
    backend = bridge.BridgeBackend()
    backend.set_shapes(shapes)
    for frame in range(40):
        moved = [list(s) for s in shapes]
        for s in moved[1:]:
            if rng.random() < 0.3:
                s[2] += rng.uniform(-2.0, 2.0)
                s[4] += rng.uniform(-2.0, 2.0)
        if frame % 2:
            rows = [[i, s] for i, s in enumerate(moved) if s != shapes[i]]
            backend.set_shapes(None, None, [len(moved), rows])
        else:
            backend.set_shapes(moved)  # the full list: it finds what changed
        shapes = moved
        assert backend.shapes == shapes
        if backend.index is None:
            backend.index = bridge.ShapeIndex(backend.shapes)
        fresh = bridge.ShapeIndex(shapes)
        for _ in range(100):
            o = (rng.uniform(-35, 35), rng.uniform(-1, 8), rng.uniform(-35, 35))
            d = [rng.uniform(-1, 1) for _ in range(3)]
            got = bridge.raycast_shapes(None, o, d, 60.0, None, index=backend.index)
            want = bridge.raycast_shapes(None, o, d, 60.0, None, index=fresh)
            assert got == want
    # Fewer rows than before: the grid starts over.
    backend.set_shapes(None, None, [10, []])
    assert backend.shapes == shapes[:10] and backend.index is None


def test_entity_records_merge_from_their_changes():
    """Oberon sends each entity's changed fields (``"ents"``); the runner
    keeps the records, and a full ``"entities"`` list still works."""
    bridge = load_bridge()
    runner = bridge.Runner.__new__(bridge.Runner)
    runner._records, runner._order = {}, []
    first = {"ents": {"ch": [{"id": 1, "name": "A", "p": [0, 0, 0], "v": [1, 0, 0]},
                             {"id": 2, "name": "B", "p": [5, 0, 0]}], "ids": [1, 2]}}
    a, b = runner._entities(first)
    assert (a["name"], b["name"]) == ("A", "B")
    # A moves and loses its velocity; B is as it was.
    a2, b2 = runner._entities({"ents": {"ch": [{"id": 1, "p": [1, 0, 0], "-": ["v"]}]}})
    assert a2 == {"id": 1, "name": "A", "p": [1, 0, 0]} and b2 is b
    assert a["p"] == [0, 0, 0], "last frame's record is left as it was"
    # A new one in front, B gone.
    c, a3 = runner._entities({"ents": {"ch": [{"id": 3, "name": "C"}], "ids": [3, 1]}})
    assert (c["name"], a3["name"]) == ("C", "A") and set(runner._records) == {1, 3}
    # The old way: the whole list.
    (d,) = runner._entities({"entities": [{"id": 9, "name": "D"}]})
    assert d["name"] == "D" and runner._order == [9]
    assert runner._entities({}) == []
