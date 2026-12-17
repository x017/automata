"""``ctx.hud``'s drawing beyond images, rectangles and text: lines,
circles, arcs, polygons, rounded boxes, clipping, and how images are cut
and fitted. Shapes become ``quads`` items (eight numbers a quad, relative to
the item's x, y) that every runner draws the same way."""

import math

import pytest

from automata import script_api as api


def quads_area(item):
    """The area the quads of an item cover (they don't overlap)."""
    q = item["q"]
    total = 0.0
    for i in range(0, len(q), 8):
        pts = [(q[i + 2 * k], q[i + 2 * k + 1]) for k in range(4)]
        a = 0.0
        for k in range(4):
            (x1, y1), (x2, y2) = pts[k], pts[(k + 1) % 4]
            a += x1 * y2 - x2 * y1
        total += abs(a) / 2
    return total


def points(item):
    q = item["q"]
    return [(item["x"] + q[i], item["y"] + q[i + 1]) for i in range(0, len(q), 2)]


def test_a_line_is_one_quad_its_width_thick():
    hud = api.Hud()
    hud.line(10, 20, 110, 20, (1, 0, 0, 1), width=4)
    (item,) = hud._items
    assert item["k"] == "quads" and item["c"] == [1, 0, 0, 1]
    assert len(item["q"]) == 8
    assert quads_area(item) == pytest.approx(400)
    ys = sorted({round(y, 6) for _, y in points(item)})
    assert ys == [18, 22]


def test_circles_rings_and_arcs_cover_the_right_area():
    hud = api.Hud()
    hud.circle(100, 100, 50)
    hud.circle(100, 100, 50, width=10)
    hud.arc(100, 100, 50, 0, 90)
    disc, ring, quarter = hud._items
    assert quads_area(disc) == pytest.approx(math.pi * 50 ** 2, rel=0.01)
    assert quads_area(ring) == pytest.approx(math.pi * (50 ** 2 - 40 ** 2), rel=0.01)
    assert quads_area(quarter) == pytest.approx(math.pi * 50 ** 2 / 4, rel=0.01)
    # Clockwise from 12 o'clock: the quarter from 12 to 3 is up and right.
    assert all(x >= 100 - 1e-6 and y <= 100 + 1e-6 for x, y in points(quarter))
    # Every point is on the circle's centre or edge.
    for x, y in points(disc):
        d = math.hypot(x - 100, y - 100)
        assert d == pytest.approx(0, abs=1e-6) or d == pytest.approx(50, abs=1e-6)


def test_an_empty_arc_draws_nothing():
    hud = api.Hud()
    hud.arc(0, 0, 10, 45, 45)
    hud.circle(0, 0, 0)
    assert hud._items == []


def test_polygons_concave_too():
    hud = api.Hud()
    hud.polygon([(0, 0), (10, 0), (10, 10), (0, 10)])
    # An L: a 20x20 square missing its top-right 10x10.
    hud.polygon([(0, 0), (10, 0), (10, 10), (20, 10), (20, 20), (0, 20)])
    square, ell = hud._items
    assert quads_area(square) == pytest.approx(100)
    assert quads_area(ell) == pytest.approx(300)
    # Either way round.
    hud.polygon([(0, 20), (20, 20), (20, 10), (10, 10), (10, 0), (0, 0)])
    assert quads_area(hud._items[2]) == pytest.approx(300)


def test_rounded_boxes_filled_and_outlined():
    hud = api.Hud()
    hud.rounded_rect(50, 50, 100, 60, 10)
    hud.rounded_rect(50, 50, 100, 60, 10, border=2)
    filled, edge = hud._items
    want = 100 * 60 - (4 - math.pi) * 10 ** 2
    assert quads_area(filled) == pytest.approx(want, rel=0.01)
    inner = 96 * 56 - (4 - math.pi) * 8 ** 2
    assert quads_area(edge) == pytest.approx(want - inner, rel=0.02)
    # Centred like rect.
    xs = [x for x, _ in points(filled)]
    assert min(xs) == pytest.approx(0) and max(xs) == pytest.approx(100)


def test_polylines_join_their_corners():
    hud = api.Hud()
    hud.polyline([(0, 0), (10, 0), (10, 10)], width=1)
    assert len(hud._items[0]["q"]) == 16  # two segments, thin: no joins
    hud.polyline([(0, 0), (10, 0), (10, 10)], width=6, closed=True)
    assert len(hud._items[1]["q"]) > 3 * 8  # three segments and their joins


def test_shapes_follow_the_hud_scale():
    hud = api.Hud()
    hud.scale = 2
    hud.circle(10, 10, 5)
    (item,) = hud._items
    assert (item["x"], item["y"]) == (20, 20)
    assert quads_area(item) == pytest.approx(math.pi * 10 ** 2, rel=0.01)


def test_bad_shapes_say_what_is_wrong():
    hud = api.Hud()
    with pytest.raises(ValueError, match="width must be a positive number"):
        hud.line(0, 0, 1, 1, width=0)
    with pytest.raises(TypeError, match=r"points are \[\(x, y\)"):
        hud.polygon([1, 2, 3])
    with pytest.raises(ValueError, match="radius"):
        hud.circle(0, 0, -1)


def test_clipping_marks_what_is_drawn_inside_and_nests():
    hud = api.Hud()
    hud.rect(0, 0, 10, 10)
    with hud.clip(10, 10, 100, 50):
        hud.text("hi", 20, 20)
        with hud.clip(50, 0, 100, 40):
            hud.circle(60, 20, 5)
        hud.image("a.png", 30, 30)
    hud.rect(0, 0, 10, 10)
    a, text, circle, image, b = hud._items
    assert "clip" not in a and "clip" not in b
    assert text["clip"] == [10, 10, 100, 50] and image["clip"] == [10, 10, 100, 50]
    assert circle["clip"] == [50, 10, 60, 30]


def test_images_take_a_region_a_fit_and_nine_slice_borders():
    hud = api.Hud()
    hud.scale = 2
    hud.image("sheet.png", 50, 50, (32, 32), region=(32, 0, 32, 32))
    hud.image("photo.png", 50, 50, (100, 50), fit="cover")
    hud.image("frame.png", 50, 50, (200, 80), slice=6)
    hud.image("frame.png", 50, 50, (200, 80), fit="slice", slice=(1, 2, 3, 4))
    sheet, photo, frame, frame2 = hud._items
    assert sheet["region"] == [32, 0, 32, 32] and "fit" not in sheet
    assert photo["fit"] == "cover"
    # A slice border alone means nine-slice; borders draw at the HUD scale.
    assert frame["fit"] == "slice" and frame["slice"] == [6, 6, 6, 6] and frame["px"] == 2
    assert frame2["slice"] == [1, 2, 3, 4]
    with pytest.raises(ValueError, match="fit must be one of .* not 'cover all'"):
        hud.image("a.png", 0, 0, fit="cover all")
    with pytest.raises(ValueError, match="slice borders"):
        hud.image("a.png", 0, 0, slice=-1)
    with pytest.raises(ValueError, match="region is"):
        hud.image("a.png", 0, 0, region=(0, 0, 0, 10))


def test_fit_names_have_aliases():
    hud = api.Hud()
    hud.image("a.png", 0, 0, (10, 10), fit="Nine-Slice", slice=2)
    hud.image("a.png", 0, 0, (10, 10), fit="fit")
    assert [i["fit"] for i in hud._items] == ["slice", "contain"]
