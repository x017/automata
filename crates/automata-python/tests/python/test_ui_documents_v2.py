"""Version 2 of the UI format, drawn by the script API: vector shapes and
styles, frames, components with instances, scene tracks, and documents
placed over entities or on panels in the 3D world.

Driven like ``test_ui_documents.py``: Oberon's bridge's way, on an 800x600
screen.
"""

import json
import math

import pytest

from automata import script_api as api

from test_ui_documents import Backend


class Rig:
    """A game with UI documents, a camera entity and other entities."""

    def __init__(self, tmp_path, source, docs=(), entities=(), cam=None, screen=(800, 600)):
        ui = tmp_path / "ui"
        ui.mkdir(parents=True, exist_ok=True)
        for name, doc in docs:
            text = json.dumps(doc) if isinstance(doc, dict) else doc
            (ui / name).write_text(text, encoding="utf-8")
        path = tmp_path / "game.py"
        path.write_text(source, encoding="utf-8")
        self.keys = api.KeySource()
        self.backend = Backend(tmp_path)
        self.host = api.ScriptHost(self.backend, self.keys)
        self.records = [{"id": 1, "name": "Game", "script": str(path), "attrs": {}}]
        if cam is not None:
            self.records.append({"id": 2, "name": "Cam", "cam": list(cam)})
        for i, e in enumerate(entities, start=3):
            self.records.append(dict(e, id=i))
        self.screen = screen
        self.n = 0

    def step(self, pos=None, buttons=(), keys=()):
        self.n += 1
        self.keys.update(keys, buttons, (0.0, 0.0), False, pos)
        self.out = self.host.frame(self.records, delta=1 / 60, elapsed=self.n / 60,
                                   frame=self.n, screen=self.screen)
        self.state = self.host.entities[1].state
        # The engine applies what scripts wrote.
        by_id = {r["id"]: r for r in self.records}
        for w in self.out.writes:
            rec = by_id.get(w["id"])
            if rec is not None:
                rec.update({k: list(v) if isinstance(v, tuple) else v
                            for k, v in w.items() if k != "id"})
        return self.out

    def click(self, pos):
        self.step(pos, ["left"])
        return self.step(pos)

    @property
    def ui(self):
        return self.host.ctx.ui

    def items(self, kind=None):
        return [i for i in self.out.hud if kind is None or i["k"] == kind]

    def text(self, t):
        hits = [i for i in self.items("text") if i["text"] == t]
        assert hits, f"no text {t!r} in {[i.get('text') for i in self.items('text')]}"
        return hits[0]

    def problems(self):
        return [m for level, m in self.backend.logs if level in ("warn", "error")]


def doc(nodes, **extra):
    return dict({"format": "automata-ui", "version": 2, "design_size": [800, 600],
                 "hud": True, "nodes": nodes}, **extra)


IDLE = "def update(entity, ctx):\n    pass\n"


def test_shapes_draw_from_their_style(tmp_path):
    nodes = [
        {"kind": "Rect", "name": "card", "x": 100, "y": 50, "width": 200, "height": 100,
         "style": {"gradient": {"kind": "linear", "angle": 90,
                                "stops": [{"position": 0, "color": [1, 0, 0, 1]},
                                          {"position": 1, "color": [0, 0, 1, 1]}]},
                   "radius": 12, "border": 2, "border_color": [1, 1, 1, 1],
                   "shadow": {"x": 0, "y": 4, "blur": 8, "spread": 0,
                              "color": [0, 0, 0, 0.5]}}},
        {"kind": "Ellipse", "x": 400, "y": 50, "width": 50, "height": 50,
         "style": {"fill": [0.5, 0.5, 0.5, 1]}},
        {"kind": "Path", "x": 500, "y": 50, "points": [[0, 0], [40, 0], [20, 30]]},
        {"kind": "Line", "x": 600, "y": 50, "points": [[0, 0], [100, 0]],
         "style": {"border": 3}},
    ]
    rig = Rig(tmp_path, IDLE, [("hud.ui.json", doc(nodes))])
    rig.step()
    assert not rig.problems()
    rect, ellipse, path, line = rig.items("shape")
    assert (rect["shape"], rect["x"], rect["y"], rect["w"], rect["h"]) == ("rect", 100, 50, 200, 100)
    assert rect["r"] == [12.0] * 4
    assert rect["grad"]["angle"] == 90 and len(rect["grad"]["stops"]) == 2
    assert rect["grad"]["stops"][0][1:] == [1.0, 0.0, 0.0, 1.0]
    assert rect["bw"] == 2 and rect["sh"][:4] == [0, 4, 8, 0]
    assert "srgb" not in rect, "colours were made linear in Python"
    assert ellipse["shape"] == "ellipse"
    assert ellipse["fill"][0] == pytest.approx(api._linear((0.5, 0.5, 0.5, 1))[0])
    # No style: the theme's accent; a path's points in pixels.
    assert path["shape"] == "path" and path["pts"] == [0, 0, 40, 0, 20, 30]
    assert path["fill"] == pytest.approx(list(api._linear(rig.ui.theme.accent)))
    assert line["shape"] == "line" and line["bw"] == 3


def test_frames_place_children_inside_them(tmp_path):
    nodes = [{"kind": "Frame", "name": "box", "anchor": "center", "width": 300, "height": 200,
              "style": {"fill": [0.1, 0.1, 0.1, 1], "radius": 8},
              "children": [
                  {"kind": "Label", "name": "title", "text": "Title", "x": 10, "y": 10},
                  {"kind": "Button", "name": "ok", "text": "OK", "anchor": "bottom_right",
                   "x": 10, "y": 10, "width": 80, "height": 30},
                  {"kind": "Column", "x": 10, "y": 60, "width": 100,
                   "children": [{"kind": "Rect", "height": 20}]},
              ]}]
    source = """
def update(entity, ctx):
    if ctx.ui.screen("hud").clicked("ok"):
        entity.state["ok"] = True
"""
    rig = Rig(tmp_path, source, [("hud.ui.json", doc(nodes))])
    rig.step()
    assert not rig.problems()
    back, rect = rig.items("shape")
    # The frame at the centre of 800x600: (250, 200).
    assert (back["x"], back["y"], back["w"], back["h"]) == (250, 200, 300, 200)
    assert rig.text("Title")["x"] == 260
    # The column's rect: 10, 60 in, as wide as the column.
    assert (rect["x"], rect["y"], rect["w"]) == (260, 260, 100)
    ok = rig.text("OK")
    assert (ok["x"], ok["y"]) == (250 + 300 - 10 - 40, 200 + 200 - 10 - 15)
    rig.click((ok["x"], ok["y"]))
    rig.step()
    assert rig.state.get("ok")


def test_instances_copy_their_component_with_overrides(tmp_path):
    card = {"kind": "Column", "padding": 8, "panel": True, "children": [
        {"kind": "Label", "name": "title", "text": "Card"},
        {"kind": "Progress", "name": "bar", "value": 0.5}]}
    nodes = [{"kind": "Row", "children": [
        {"kind": "Instance", "name": "a", "component": "Card"},
        {"kind": "Instance", "name": "b", "component": "Card",
         "overrides": {"title": {"text": "Second"}, "bar": {"value": 0.9}}},
        {"kind": "Instance", "name": "c", "component": "Missing"},
    ]}]
    source = """
def update(entity, ctx):
    hud = ctx.ui.screen("hud")
    hud.set("a.title", "First")
    entity.state["widgets"] = hud.widgets
"""
    rig = Rig(tmp_path, source, [("hud.ui.json", doc(nodes, components=[
        {"name": "Card", "node": card}]))])
    rig.step()
    rig.step()
    assert rig.text("First") and rig.text("Second")
    assert "a.bar" in rig.state["widgets"] and "b.title" in rig.state["widgets"]
    warns = rig.problems()
    assert len(warns) == 1 and "'Missing'" in warns[0], warns
    d = rig.ui._document("hud")
    assert d.by_name["b.bar"]["value"] == 0.9
    assert d.by_name["a"]["instance_of"] == "Card"


def test_styles_dress_widgets_and_fade_them(tmp_path):
    nodes = [{"kind": "Column", "x": 10, "y": 10, "width": 200, "gap": 10,
              "style": {"fill": [0.2, 0.2, 0.3, 1], "radius": 10, "opacity": 0.5},
              "children": [
                  {"kind": "Button", "name": "go", "text": "Go",
                   "style": {"radius": 6, "shadow": {"y": 2, "blur": 4}}},
                  {"kind": "Label", "text": "Hi"},
              ]}]
    rig = Rig(tmp_path, IDLE, [("hud.ui.json", doc(nodes))])
    rig.step()
    back, button = rig.items("shape")
    assert back["x"] == 10 and back["w"] == 200 and back["o"] == pytest.approx(0.5)
    # The button's box is the style now, in the button's own colour.
    assert button["r"] == [6.0] * 4 and button["o"] == pytest.approx(0.5)
    assert button["fill"] == pytest.approx(list(api._linear(rig.ui.theme.button)))
    assert not rig.items("rect"), "no plain box is left"
    assert rig.text("Hi")["c"][3] == pytest.approx(0.5)
    # Hovered, it takes the hover colour.
    go = rig.text("Go")
    rig.step((go["x"], go["y"]))
    button = rig.items("shape")[1]
    assert button["fill"] == pytest.approx(list(api._linear(rig.ui.theme.hover)))


SCENE_ANIM = {"name": "intro", "tracks": [
    {"target": "@camera", "property": "shot", "keys": [
        {"time": 0, "value": "Wide"}, {"time": 0.5, "value": "Close", "ease": "out_cubic"}]},
    {"target": "@event", "property": "emit", "keys": [{"time": 0.25, "value": "boom"}]},
    {"target": "@sound", "property": "play", "keys": [{"time": 0, "value": "sounds/hi.ogg"}]},
    {"target": "@entity/Hero", "property": "visible", "keys": [
        {"time": 0, "value": 0, "ease": "step"}, {"time": 0.4, "value": 1}]},
    {"target": "@entity/Ghost", "property": "animation", "keys": [{"time": 0, "value": "x"}]},
]}


def test_scene_tracks_move_the_camera_and_fire_events(tmp_path):
    source = """
def update(entity, ctx):
    menu = ctx.ui.screen("menu")
    if ctx.time.frame == 1:
        ctx.subscribe("ui:boom", lambda msg: entity.state.__setitem__("heard", msg.data))
        menu.play("intro")
    if menu.fired("boom"):
        entity.state["fired_at"] = ctx.time.frame
"""
    entities = [
        {"name": "Wide", "p": [0, 10, 20], "r": [0, 0, 0]},
        {"name": "Close", "cam": [1, 2, 3, 0, 2, 0, 40]},
        {"name": "Hero", "p": [0, 0, 0]},
    ]
    rig = Rig(tmp_path, source, [("menu.ui.json", doc([], animations=[SCENE_ANIM]))],
              entities, cam=(0, 5, 10, 0, 0, 0, 60))
    rig.step()
    cam = rig.host.ctx.camera
    # Frame 1: the first keys. Wide has no camera: it looks along its -Z.
    assert cam.position == pytest.approx((0, 10, 20))
    assert cam.target == pytest.approx((0, 10, 19))
    assert not rig.host.ctx.scene.find("Hero").visible
    assert rig.out.sounds[0][0] == "sounds/hi.ogg"
    assert any("Ghost" in m for m in rig.problems())
    for _ in range(20):
        rig.step()
    assert rig.state["heard"] == "menu"
    # Passed at 0.25 s (frame 16 or 17, by rounding), read the frame after.
    assert rig.state["fired_at"] in (17, 18)
    # Close's key (0.5 s) glides for a second (out_cubic, the last key):
    # part of the way there at 0.75 s, then there.
    for _ in range(25):
        rig.step()
    mid = cam.position
    assert 0 < mid[0] < 1 and mid[1] != 10
    for _ in range(80):
        rig.step()
    assert rig.host.ctx.scene.find("Hero").visible  # from 0.4 s
    assert cam.position == pytest.approx((1, 2, 3)) and cam.fov == pytest.approx(40)


def test_scene_tracks_are_checked(tmp_path):
    bad = {"name": "x", "tracks": [{"target": "@camera", "property": "zoom",
                                    "keys": [{"time": 0, "value": 1}]}]}
    rig = Rig(tmp_path, IDLE, [("hud.ui.json", doc([], animations=[bad]))])
    rig.step()
    errors = [m for level, m in rig.backend.logs if level == "error"]
    assert "no scene track @camera zoom" in errors[0], errors


def test_follow_documents_sit_over_entities_with_their_values(tmp_path):
    plate = doc([{"kind": "Column", "anchor": "bottom", "width": 100, "children": [
        {"kind": "Label", "name": "who", "text": "?", "bind": "name", "align": "center"},
        {"kind": "Progress", "name": "hp", "max": 100, "bind": "health"},
        {"kind": "Button", "name": "pick", "text": "Pick", "width": 60, "height": 20},
    ]}], design_size=[200, 100],
        placement={"mode": "follow", "entity": "Foe*", "offset": [0, 1, 0], "reach": 30})
    source = """
def update(entity, ctx):
    foe = ctx.ui.screen("plate").clicked_on("pick")
    if foe:
        entity.state["picked"] = foe.name
"""
    entities = [
        {"name": "FoeA", "p": [-2, 0, 0], "attrs": {"health": 40}},
        {"name": "FoeB", "p": [2, 0, 0], "attrs": {"health": 90}},
        {"name": "FoeFar", "p": [0, 0, -50], "attrs": {"health": 1}},
        {"name": "Friend", "p": [0, 0, 0]},
    ]
    rig = Rig(tmp_path, source, [("plate.ui.json", plate)], entities,
              cam=(0, 1, 10, 0, 1, 0, 60))
    rig.step()
    rig.step()
    assert not rig.problems()
    names = sorted(i["text"] for i in rig.items("text") if i["text"].startswith("Foe"))
    assert names == ["FoeA", "FoeB"], "the far one is out of reach"
    cam = rig.host.ctx.camera
    sx, _ = cam.to_screen((-2, 1, 0))
    a = rig.text("FoeA")
    # The progress bar (the column's width) is centred on it.
    bar = min((r for r in rig.items("rect") if r["w"] == pytest.approx(100 * 0.625)),
              key=lambda r: r["x"])
    assert bar["x"] == pytest.approx(sx, abs=0.5)
    assert a["x"] < rig.text("FoeB")["x"]
    # The design's bottom middle sits on the point: everything is above it.
    _, sy = cam.to_screen((-2, 1, 0))
    assert a["y"] < sy
    # Bound values: 40 and 90 of 100.
    fills = sorted((r for r in rig.items("rect") if r["h"] == pytest.approx(14 * 0.625)),
                   key=lambda r: r["x"])
    assert [round(f["w"] / (96 * 0.625), 2) for f in fills] == [0.4, 0.9]
    picks = [i for i in rig.items("text") if i["text"] == "Pick"]
    right = max(picks, key=lambda i: i["x"])
    rig.click((right["x"], right["y"]))
    rig.step()
    assert rig.state["picked"] == "FoeB"


def test_world_panels_are_warped_onto_the_scene_and_take_clicks(tmp_path):
    panel = doc([{"kind": "Button", "name": "open", "text": "Open", "anchor": "center",
                  "width": 400, "height": 200}],
                design_size=[800, 600],
                placement={"mode": "world", "offset": [0, 1, 0], "width": 2, "reach": 20})
    source = """
def update(entity, ctx):
    if ctx.ui.screen("door").clicked("open"):
        entity.state["opened"] = True
"""
    rig = Rig(tmp_path, source, [("door.ui.json", panel)], cam=(0, 1, 5, 0, 1, 0, 60))
    rig.step()
    assert not rig.problems()
    items = rig.items()
    assert items and all(len(i.get("warp", ())) == 9 for i in items)
    box = rig.items("rect")[0]
    # The button's middle (the panel's) lands on the screen's middle,
    # where the camera looks.
    assert api._warp_point(box["warp"], box["x"], box["y"]) == pytest.approx((400, 300), abs=0.5)
    # 2 m wide, 5 m away at 60 degrees: about 2 / (2 tan 30 * 5) * 800 px.
    corner = api._warp_point(box["warp"], box["x"] + box["w"] / 2, box["y"])
    assert corner[0] - 400 == pytest.approx(0.5 / (2 * math.tan(math.radians(30)) * 5)
                                            * 600 * 2 / 2, rel=0.05)
    centre = (400, 300)
    rig.click(centre)
    rig.step()
    assert rig.state.get("opened")
    # From behind, or out of reach, nothing shows or clicks.
    rig2 = Rig(tmp_path / "behind", source, [("door.ui.json", panel)],
               cam=(0, 1, -5, 0, 1, 0, 60))
    rig2.step()
    assert not rig2.items()
    rig3 = Rig(tmp_path / "far", source, [("door.ui.json", panel)],
               cam=(0, 1, 40, 0, 1, 0, 60))
    rig3.click((400, 300))
    rig3.step()
    assert rig3.items() and not rig3.state.get("opened")


def test_keys_and_gamepads_reach_world_panels_and_follow_documents(tmp_path):
    panel = doc([{"kind": "Row", "anchor": "center", "gap": 40, "children": [
        {"kind": "Button", "name": "left", "text": "Left", "width": 200, "height": 120},
        {"kind": "Button", "name": "right", "text": "Right", "width": 200, "height": 120},
    ]}], design_size=[800, 600],
        placement={"mode": "world", "offset": [0, 1, 0], "width": 2, "reach": 20})
    plate = doc([{"kind": "Button", "name": "pick", "text": "Pick", "anchor": "bottom",
                  "width": 80, "height": 30}], design_size=[200, 100],
                placement={"mode": "follow", "entity": "Foe", "offset": [0, 3, 0]})
    source = """
def update(entity, ctx):
    ctx.ui.keyboard_navigation = True
    for name in ("left", "right"):
        if ctx.ui.screen("door").clicked(name):
            entity.state["hit"] = name
    if ctx.ui.screen("plate").clicked_on("pick"):
        entity.state["hit"] = "pick"
"""
    entities = [{"name": "Foe", "p": [0, 0, 0]}]
    rig = Rig(tmp_path, source, [("door.ui.json", panel), ("plate.ui.json", plate)], entities,
              cam=(0, 1, 5, 0, 1, 0, 60))
    rig.step()
    rig.step()

    def press(key):
        rig.step(keys=[key])
        rig.step()

    def focused():
        f = rig.ui._focus
        return None if f is None else f[2][1][:2]

    # The focus stops are where the widgets are seen: the panel's left
    # button left of the screen's middle, the plate above it.
    stops = {wid[2][1][1]: rect for wid, rect in rig.ui._prev_focusables}
    assert set(stops) == {"left", "right", "pick"}
    assert stops["left"][0] + stops["left"][2] < 400 < stops["right"][0]
    assert stops["pick"][1] + stops["pick"][3] < stops["left"][1]
    press("pad_right")
    assert focused() is not None
    # Step between them with the d-pad, as they sit on screen.
    rig.ui._focus = next(w for w in rig.ui._prev_focusables if w[0][2][1][1] == "left")[0]
    press("pad_right")
    assert focused() == ("door", "right")
    press("pad_up")
    assert focused() == ("plate", "pick")
    press("pad_down")
    press("pad_south")
    rig.step()
    assert rig.state.get("hit") in ("left", "right")
    press("arrow_up")
    press("enter")
    rig.step()
    assert rig.state["hit"] == "pick"
    # The focused widget wears the ring, warped onto the panel with it.
    press("arrow_down")
    ring = list(api._linear(rig.ui.theme.focus))
    rings = [i for i in rig.items("rect") if i["c"] == pytest.approx(ring)]
    assert len(rings) == 4 and all(len(r.get("warp", ())) == 9 for r in rings)
    # Two pixels thick on screen, however small the panel is drawn.
    assert min(min(r["w"], r["h"]) for r in rings) == pytest.approx(2.0, abs=0.01)
    # Out of reach a panel takes no keys either.
    far = Rig(tmp_path / "far", source, [("door.ui.json", panel), ("plate.ui.json", plate)],
              entities, cam=(0, 1, 40, 0, 1, 0, 60))
    far.step()
    far.step()
    assert [w[0][2][1][1] for w in far.ui._prev_focusables] == ["pick"]


def test_the_warp_maps_the_rectangle_onto_the_quad():
    quad = [(10, 20), (300, 40), (280, 260), (30, 200)]
    m = api._warp_from_rect(400, 300, quad)
    for (x, y), want in zip(((0, 0), (400, 0), (400, 300), (0, 300)), quad):
        assert api._warp_point(m, x, y) == pytest.approx(want, abs=1e-6)
    inv = api._warp_invert(m)
    assert api._warp_point(inv, 280, 260) == pytest.approx((400, 300), abs=1e-6)
    ident = api._warp_compose(m, inv)
    assert ident == pytest.approx([1, 0, 0, 0, 1, 0, 0, 0, 1], abs=1e-9)
    assert api._warp_from_rect(10, 10, [(0, 0)] * 4) is None


def test_version_one_readers_and_old_documents(tmp_path):
    # A version 1 document still loads (and draws no shapes).
    old = {"format": "automata-ui", "version": 1, "hud": True,
           "nodes": [{"kind": "Label", "text": "Old"}]}
    rig = Rig(tmp_path, IDLE, [("hud.ui.json", old)])
    rig.step()
    assert rig.text("Old") and not rig.items("shape")
    assert api.UI_FORMAT_VERSION == 2
    assert {"frame", "rect", "ellipse", "line", "path", "instance"} <= set(api.UI_NODE_KINDS)
    assert math.isclose(api._UI_PLACEMENT_DEFAULTS["scale"], 1.0)


def test_hud_shapes_and_warps_from_scripts(tmp_path):
    source = """
def update(entity, ctx):
    ctx.hud.shape("rect", 100, 50, 80, 40, radius=(4, 4, 0, 0), border=2,
                  gradient={"angle": 90, "stops": [(0, (1, 0, 0)), (1, (0, 0, 1))]},
                  shadow={"y": 3, "blur": 6})
    with ctx.hud.warp(100, 100, [(10, 10), (110, 20), (110, 90), (10, 110)]):
        ctx.hud.shape("ellipse", 50, 50, 100, 100, fill=(0, 1, 0, 1), opacity=0.5)
        ctx.hud.shape("path", 50, 50, 100, 100, points=[(0, 0), (100, 0), (50, 80)])
    try:
        ctx.hud.shape("star", 0, 0, 1, 1)
    except ValueError as exc:
        entity.state["err"] = str(exc)
"""
    rig = Rig(tmp_path, source)
    rig.step()
    rect, ellipse, path = rig.items("shape")
    assert (rect["x"], rect["y"], rect["w"], rect["h"]) == (60, 30, 80, 40)
    assert rect["r"] == [4, 4, 0, 0] and rect["bw"] == 2
    assert rect["grad"]["stops"][1] == [1.0, 0.0, 0.0, 1.0, 1.0]
    assert rect["sh"][:4] == [0, 3, 6, 0] and "warp" not in rect
    assert ellipse["o"] == 0.5 and ellipse["fill"] == [0, 1, 0, 1]
    assert path["pts"] == [0, 0, 100, 0, 50, 80]
    for item in (ellipse, path):
        assert api._warp_point(item["warp"], 100, 0) == pytest.approx((110, 20))
    assert "shape kind must be one of" in rig.state["err"] and "star" in rig.state["err"]
