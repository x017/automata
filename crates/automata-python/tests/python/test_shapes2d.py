"""Polygon, segment and polyline 2D colliders and Outline From Sprite
(ROADMAP H1d): building them, saving them, and how they play (headless)."""

import struct
import zlib

import pytest

import automata as at


def _png(path, width, height, opaque):
    """Writes a white RGBA PNG whose pixel (x, y) (y down) is opaque when
    ``opaque(x, y)``."""
    rows = b"".join(
        b"\x00" + b"".join(b"\xff\xff\xff" + (b"\xff" if opaque(x, y) else b"\x00") for x in range(width))
        for y in range(height)
    )

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    head = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    path.write_bytes(
        b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")
    )


def test_point_shapes_build_and_check_their_points():
    tri = at.Collider2D.polygon([(0, 0), (2, 0), (1, 1)])
    assert tri.shape == "Polygon"
    assert tri.points == [(0.0, 0.0), (2.0, 0.0), (1.0, 1.0)]
    assert "Polygon" in repr(tri) and "3" in repr(tri)
    seg = at.Collider2D.segment((-1, 0), (1, 0.5))
    assert (seg.shape, seg.points) == ("Segment", [(-1.0, 0.0), (1.0, 0.5)])
    line = at.Collider2D.polyline([(0, 0), (1, 1), (2, 0)], closed=True)
    assert (line.shape, line.closed, len(line.points)) == ("Polyline", True, 3)
    assert not at.Collider2D.polyline([(0, 0), (1, 1)]).closed
    box = at.Collider2D.cuboid(1, 1)
    assert (box.shape, box.points, box.closed) == ("Box", None, False)
    assert at.Collider2D.ball(1).shape == "Circle"

    with pytest.raises(ValueError, match="3"):
        at.Collider2D.polygon([(0, 0), (1, 0)])
    with pytest.raises(ValueError):
        at.Collider2D.polygon([(0, 0), (1, 0), (2, 0)])
    with pytest.raises(ValueError):
        at.Collider2D.polyline([(0, 0)])
    with pytest.raises(ValueError):
        at.Collider2D.segment((1, 1), (1, 1))


def test_point_shapes_save_and_load(tmp_path):
    scene = (
        at.Scene()
        .add(at.Entity("Rock").add(at.Transform()).add(at.Collider2D.polygon([(0, 0), (2, 0), (2, 1), (1, 0.4), (0, 1)])))
        .add(at.Entity("Slope").add(at.Transform()).add(at.Collider2D.segment((0, 0), (4, 2))))
        .add(at.Entity("Hills").add(at.Transform()).add(at.Collider2D.polyline([(0, 0), (3, 1), (6, 0)], closed=True)))
    )
    path = tmp_path / "level.ron"
    scene.save(str(path))
    flat = " ".join(path.read_text().split())
    assert "Polygon(" in flat and "Segment(" in flat and "closed: true" in flat
    loaded = {e.name: e for e in at.Scene.load(str(path)).entities()}

    def collider(name):
        return next(c for c in loaded[name].components() if isinstance(c, at.Collider2D))

    rock = collider("Rock")
    assert rock.shape == "Polygon" and len(rock.points) == 5
    assert collider("Hills").closed
    assert collider("Slope").points == [(0.0, 0.0), (4.0, 2.0)]


def test_outline_traces_a_sprite(tmp_path):
    # A 16×16 opaque triangle: the bottom row full, a point at the top.
    _png(tmp_path / "hill.png", 16, 16, lambda x, y: x + (y + 1) // 2 >= 8 and x < 8 + (y + 1) // 2)
    c = at.Collider2D.outline(str(tmp_path / "hill.png"), size=(2, 2))
    assert c.shape == "Polygon"
    xs = [p[0] for p in c.points]
    ys = [p[1] for p in c.points]
    assert 3 <= len(c.points) <= 8, c.points
    assert min(xs) == pytest.approx(-1, abs=0.15) and max(xs) == pytest.approx(1, abs=0.15)
    assert min(ys) == pytest.approx(-1, abs=0.15) and max(ys) == pytest.approx(1, abs=0.15)
    # The top point sits above the middle of the bottom edge.
    top = max(c.points, key=lambda p: p[1])
    assert abs(top[0]) < 0.3, top
    flipped = at.Collider2D.outline(str(tmp_path / "hill.png"), size=(2, 2), flip_y=True)
    assert max(flipped.points, key=lambda p: -p[1])[1] == pytest.approx(-1, abs=0.15)

    _png(tmp_path / "empty.png", 4, 4, lambda x, y: False)
    with pytest.raises(ValueError, match="opaque"):
        at.Collider2D.outline(str(tmp_path / "empty.png"))
    with pytest.raises(OSError):
        at.Collider2D.outline(str(tmp_path / "missing.png"))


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


def test_concave_rocks_land_on_slopes_and_balls_roll_down_hills():
    scene = (
        at.Scene()
        .add(at.Entity("Floor").add(at.Transform()).add(at.Collider2D.segment((-20, 0), (20, 0))))
        .add(
            at.Entity("Rock")
            .add(at.Transform(position=(0.0, 4.0, 0.0)))
            .add(at.RigidBody.dynamic())
            # A U shape: concave, split into convex parts.
            .add(at.Collider2D.polygon([(-1, 0), (1, 0), (1, 1), (0.6, 1), (0.6, 0.3), (-0.6, 0.3), (-0.6, 1), (-1, 1)]))
        )
        .add(
            at.Entity("Hill")
            .add(at.Transform(position=(30.0, 0.0, 0.0)))
            .add(at.Collider2D.polyline([(-6, 6), (-3, 2), (0, 0), (4, 0), (6, 8)]))
        )
        .add(
            at.Entity("Ball")
            .add(at.Transform(position=(24.5, 6.6, 0.0)))
            .add(at.RigidBody.dynamic())
            .add(at.Collider2D.ball(0.3))
        )
    )
    seen = _play(scene, 240, ["Rock", "Ball"])
    rock = seen["Rock"][-1]
    assert -0.05 <= rock[1] < 0.2, rock
    ball_x = [p[0] for p in seen["Ball"]]
    assert max(ball_x) > 30.0, "rolled down past the bottom of the hill"
    assert min(p[1] for p in seen["Ball"]) > -0.1, "stayed on the hill"
