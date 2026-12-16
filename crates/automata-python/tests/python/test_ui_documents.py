"""UI documents from Oberon's UI editor (``ui/<name>.ui.ron`` or
``ui/<name>.ui.json``), bound to
scripts by name through ``ctx.ui.screen(name)``.

Driven the way Oberon's bridge drives scripts: a KeySource fed keys,
buttons and a cursor each frame, on an 800x600 screen.
"""

import math
import os
import time

import pytest

from automata import script_api as api


class Backend(api.Backend):
    def __init__(self, base):
        self.base = str(base)
        self.logs = []

    def base_dir(self):
        return self.base

    def log(self, level, message):
        self.logs.append((level, message))

    def error(self, report):
        raise AssertionError(report["traceback"])


HUD = """// A HUD made in Oberon
(
    design_size: (1280.0, 720.0),
    hud: true,
    nodes: [
        (
            kind: Column,
            name: "stats",
            anchor: "top_left",
            x: 20.0,
            y: 20.0,
            width: Some(300.0),
            gap: 8.0,
            children: [
                (kind: Label, name: "score", text: "Score 0", size: Some(24.0)),
                (kind: Progress, name: "health", value: 80.0, max: 100.0, text: "{value}/{max}"),
            ],
        ),
        (kind: Button, name: "pause", text: "Pause", anchor: "top_right", x: 20.0, y: 20.0,
         width: Some(120.0)),
    ],
)
"""

MENU = """(
    design_size: (800.0, 600.0),
    pause: true,
    theme: (accent: Some((1.0, 0.5, 0.0, 1.0)), text_size: Some(18.0)),
    nodes: [
        (kind: Column, anchor: "center", width: Some(300.0), padding: 20.0, panel: true,
         children: [
            (kind: Label, text: "MENU", align: "center"),
            (kind: Button, name: "play", text: "Play"),
            (kind: Button, name: "quit", text: "Quit"),
            (kind: Slider, name: "volume", value: 0.5, step: 0.1),
            (kind: Toggle, name: "music", text: "Music", value: 1.0),
            (kind: Space, height: Some(10.0)),
            (kind: Row, columns: 2, children: [
                (kind: Button, name: "a", text: "A"),
                (kind: Button, name: "b", text: "B"),
            ]),
        ]),
    ],
)
"""


class Rig:
    def __init__(self, tmp_path, source, docs=(), screen=(800, 600)):
        ui = tmp_path / "ui"
        ui.mkdir(parents=True, exist_ok=True)
        for name, text in docs:
            path = ui / (name if name.endswith((".ui.ron", ".ui.json")) else f"{name}.ui.ron")
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")
        self.path = tmp_path / "game.py"
        self.path.write_text(source, encoding="utf-8")
        self.keys = api.KeySource()
        self.backend = Backend(tmp_path)
        self.host = api.ScriptHost(self.backend, self.keys)
        self.records = [{"id": 1, "name": "Game", "script": str(self.path), "attrs": {}}]
        self.screen = screen
        self.n = 0

    def step(self, pos=None, buttons=(), keys=()):
        self.n += 1
        self.keys.update(keys, buttons, (0.0, 0.0), False, pos)
        self.out = self.host.frame(self.records, delta=1 / 60, elapsed=self.n / 60,
                                   frame=self.n, screen=self.screen)
        self.state = self.host.entities[1].state
        return self.out

    def click(self, pos):
        self.step(pos, ["left"])
        return self.step(pos)

    def press(self, text):
        return self.click(self.at(text))

    def tap(self, *keys):
        self.step(keys=keys)
        return self.step()

    @property
    def ui(self):
        return self.host.ctx.ui

    def texts(self):
        return [i["text"] for i in self.out.hud if i["k"] == "text"]

    def text(self, label):
        return next(i for i in self.out.hud if i["k"] == "text" and i["text"] == label)

    def at(self, label):
        item = self.text(label)
        return (item["x"], item["y"])


# -- reading RON --------------------------------------------------------------


def test_ron_reads_what_rust_writes():
    value = api._ron_parse("""#![enable(implicit_some)]
    // a comment
    (
        name: "a \\"quoted\\" line\\n\\u{1F600}",   /* block */
        raw: r#"C:\\path "x""#,
        n: -3, f: 1.5e2, h: 0xff, tup: (1, 2.0,), list: [Some(1), None, true, false],
        kind: Column, map: {"k": [1]}, unit: (), nested: Some((x: 1.0)),
        suffix: 2u8, ch: 'x',
    )""")
    assert value == {
        "name": 'a "quoted" line\n\U0001F600', "raw": 'C:\\path "x"', "n": -3, "f": 150.0,
        "h": 255, "tup": [1, 2.0], "list": [1, None, True, False], "kind": "Column",
        "map": {"k": [1]}, "unit": [], "nested": {"x": 1.0}, "suffix": 2, "ch": "x",
    }


def test_ron_errors_say_where():
    with pytest.raises(api.RonError, match=r"hud.ui.ron:3:12: expected ',' or '\)'"):
        api._ron_parse("(\n  a: 1,\n  b: (1, 2 3),\n)", "hud.ui.ron")
    with pytest.raises(api.RonError, match="string never ends"):
        api._ron_parse('("abc')


# -- HUD documents -------------------------------------------------------------


def test_a_hud_document_shows_from_the_start_and_binds_by_name(tmp_path):
    rig = Rig(tmp_path, """
def update(entity, ctx):
    hud = ctx.ui.screen("hud")
    entity.state["shown"] = bool(hud)
    if ctx.time.frame >= 2:
        hud.set("score", f"Score {ctx.time.frame}")
        hud.set("health", 25)
    if hud.clicked("pause"):
        entity.state["paused"] = True
""", [("hud", HUD)])
    rig.step()
    assert rig.state["shown"]
    assert "Score 0" in rig.texts() and "80/100" in rig.texts()
    # 800x600 against 1280x720: scale 0.625. The column's top-left is 20
    # units in from the corner; its label (24 units) is centred on its line.
    score = rig.text("Score 0")
    assert score["size"] == pytest.approx(24 * 0.625)
    assert score["y"] == pytest.approx((20 + 12) * 0.625)
    rig.step()
    assert "Score 2" in rig.texts() and "25/100" in rig.texts()
    rig.press("Pause")
    rig.step()
    assert rig.state["paused"]


def test_hiding_a_hud_and_its_widgets(tmp_path):
    rig = Rig(tmp_path, """
def update(entity, ctx):
    hud = ctx.ui.screen("hud")
    if ctx.time.frame == 2:
        hud.set_visible("stats", False)
    if ctx.time.frame == 3:
        hud.visible = False
    entity.state["visible"] = hud.visible
""", [("hud", HUD)])
    rig.step()
    rig.step()
    assert "Score 0" not in rig.texts() and "Pause" in rig.texts()
    rig.step()
    assert rig.texts() == [] and rig.state["visible"] is False


# -- screens --------------------------------------------------------------------


def test_a_menu_document_is_a_screen_with_its_own_options(tmp_path):
    rig = Rig(tmp_path, """
def start(entity, ctx):
    ctx.ui.screens.show("menu")

def update(entity, ctx):
    menu = ctx.ui.screen("menu")
    if menu.clicked("play"):
        ctx.ui.screens.hide("menu")
        entity.state["played"] = ctx.time.frame
    entity.state["paused"] = ctx.ui.screens.paused
    entity.state["modal"] = ctx.ui.screens.modal
""", [("menu", MENU)])
    rig.step()
    assert rig.state["paused"] and rig.state["modal"] == "menu", "options from the file"
    # The document's own design size (800x600) and theme.
    assert rig.ui.design_size is None, "scripts keep theirs"
    title = rig.text("MENU")
    assert title["size"] == pytest.approx(18) and title["x"] == pytest.approx(400)
    rig.press("Play")  # pressed on frame 2, released (clicked) on frame 3
    assert "played" not in rig.state, "scripts hear of a click the frame after"
    rig.step()
    assert rig.state["played"] == 4
    rig.step()
    assert "Play" not in rig.texts()


def test_sliders_and_toggles_report_changes(tmp_path):
    rig = Rig(tmp_path, """
def start(entity, ctx):
    ctx.ui.screens.show("menu")

def update(entity, ctx):
    menu = ctx.ui.screen("menu")
    entity.state.setdefault("log", [])
    for name in ("volume", "music"):
        if menu.changed(name):
            entity.state["log"].append((name, menu.get(name)))
""", [("menu", MENU)])
    rig.step()
    rig.press("Music")
    rig.step()
    assert rig.state["log"] == [("music", False)]
    # Focus the slider with the keys and nudge it.
    rig.tap("arrow_down")
    rig.tap("arrow_down")
    rig.tap("arrow_down")
    rig.tap("arrow_right")
    rig.step()
    assert ("volume", pytest.approx(0.6)) in rig.state["log"]


def test_disabled_widgets_dont_click(tmp_path):
    rig = Rig(tmp_path, """
def start(entity, ctx):
    ctx.ui.screens.show("menu")

def update(entity, ctx):
    menu = ctx.ui.screen("menu")
    menu.set_enabled("quit", False)
    if menu.clicked("quit"):
        entity.state["quit"] = True
""", [("menu", MENU)])
    rig.step()
    rig.press("Quit")
    rig.step()
    assert "quit" not in rig.state


def test_rows_and_spaces_lay_out_like_the_script_api(tmp_path):
    rig = Rig(tmp_path, "def update(entity, ctx):\n    pass\n", [("menu", MENU)])
    rig.ui.screens.show("menu")
    rig.step()
    rig.step()
    a, b = rig.text("A"), rig.text("B")
    # Inside a 300-wide column with 20 padding: two 125-wide cells.
    assert b["x"] - a["x"] == pytest.approx(135)
    assert a["y"] == pytest.approx(b["y"])


# -- mistakes ---------------------------------------------------------------------


def test_misspelt_widgets_and_wrong_values_say_so(tmp_path):
    rig = Rig(tmp_path, "def update(entity, ctx):\n    pass\n", [("hud", HUD)])
    rig.step()
    hud = rig.ui.screen("hud")
    with pytest.raises(KeyError, match="no widget named 'helth'.*'health'"):
        hud.set("helth", 3)
    with pytest.raises(TypeError, match="'health' is a progress: set it to a number"):
        hud.set("health", "lots")
    with pytest.raises(TypeError, match="'stats' is a column"):
        hud.set("stats", 1)
    assert hud.widgets == ["health", "pause", "score", "stats"]
    with pytest.raises(LookupError, match="no UI document ui/nope.ui.ron"):
        rig.ui.screen("nope").set("x", 1)


def test_a_broken_document_is_reported_once_and_others_still_draw(tmp_path):
    rig = Rig(tmp_path, "def update(entity, ctx):\n    pass\n",
              [("hud", HUD), ("broken", "(hud: true, nodes: [(kind: Buton)])")])
    rig.step()
    rig.step()
    errors = [m for level, m in rig.backend.logs if level == "error"]
    assert len(errors) == 1 and "no node kind 'Buton'" in errors[0] and "'button'" in errors[0]
    assert "Score 0" in rig.texts()


def test_documents_reload_when_their_files_change(tmp_path):
    rig = Rig(tmp_path, "def update(entity, ctx):\n    pass\n", [("hud", HUD)])
    rig.step()
    path = tmp_path / "ui" / "hud.ui.ron"
    path.write_text(HUD.replace("Score 0", "Points 0"), encoding="utf-8")
    later = time.time() + 5
    os.utime(path, (later, later))
    (tmp_path / "ui" / "extra.ui.ron").write_text(
        '(hud: true, nodes: [(kind: Label, text: "NEW", x: 5.0, y: 5.0)])', encoding="utf-8")
    rig.ui._check_documents()
    rig.step()
    assert "Points 0" in rig.texts() and "NEW" in rig.texts()


def test_space_needs_a_layout(tmp_path):
    rig = Rig(tmp_path, "def update(entity, ctx):\n    ctx.ui.space(10, 10)\n")
    with pytest.raises(TypeError, match="ui.space only works inside"):
        rig.step()


# -- the same layout as Oberon's UI editor ------------------------------------------

FIXTURES = os.path.join(os.path.dirname(__file__), "..", "..", "..", "oberon", "tests", "fixtures")


@pytest.mark.parametrize("spelling", [".ui.ron", ".ui.json"])
@pytest.mark.parametrize("screen", [(800, 600), (1920, 1080), (720, 1280)])
def test_documents_lay_out_where_oberons_editor_shows_them(tmp_path, screen, spelling):
    import json

    with open(os.path.join(FIXTURES, "ui_layout" + spelling), encoding="utf-8") as f:
        source = f.read()
    with open(os.path.join(FIXTURES, "ui_layout.json"), encoding="utf-8") as f:
        want = json.load(f)[f"{screen[0]}x{screen[1]}"]
    rig = Rig(tmp_path, "def update(entity, ctx):\n    pass\n", [("check" + spelling, source)],
              screen)
    pressed = {}
    real = api.Ui._press

    def spy(self, wid, rect, enabled, focusable=True):
        if isinstance(wid[2], tuple) and wid[2][0] == "id":
            doc, key = wid[2][1]
            if doc == "check" and isinstance(key, str):
                s = self.scale
                pressed[key] = [rect[0] * s, rect[1] * s, rect[2] * s, rect[3] * s]
        return real(self, wid, rect, enabled, focusable)

    api.Ui._press = spy
    try:
        rig.step()
        rig.step()  # anchored layouts settle on their first frame; check a steady one
    finally:
        api.Ui._press = real
    doc = rig.ui._document("check")
    got = dict(pressed)
    for name, node in doc.by_name.items():
        if node["kind"] == "label" and node["visible"]:
            item = rig.text(node["text"])
            got[name] = [item["x"], item["y"], item["size"]]
    assert sorted(got) == sorted(want)
    for name, numbers in want.items():
        assert got[name] == pytest.approx(numbers, abs=0.011), name


# -- animation, custom widgets and images ------------------------------------------

ANIMATED = """(
    design_size: (800.0, 600.0),
    hud: true,
    show_animation: "intro",
    nodes: [
        (kind: Label, name: "title", text: "TITLE", x: 100.0, y: 100.0, size: Some(20.0)),
        (kind: Progress, name: "bar", x: 100.0, y: 200.0, width: Some(200.0), max: 100.0,
         value: 50.0),
        (kind: Custom, name: "dial", x: 400.0, y: 300.0, width: Some(80.0), height: Some(80.0),
         value: 0.25),
        (kind: Image, name: "frame", text: "frame.png", x: 0.0, y: 0.0, width: Some(120.0),
         height: Some(40.0), fit: "slice", slice: 6.0, region: Some((0.0, 0.0, 24.0, 24.0))),
    ],
    animations: [
        (
            name: "intro",
            tracks: [
                (target: "title", property: "y", keys: [
                    (time: 0.0, value: -60.0, ease: "out_cubic"),
                    (time: 0.5, value: 0.0),
                ]),
                (target: "title", property: "opacity", keys: [
                    (time: 0.0, value: 0.0),
                    (time: 0.5, value: 1.0),
                ]),
            ],
        ),
        (
            name: "spin",
            looping: true,
            length: 1.0,
            tracks: [
                (target: "frame", property: "rotation", keys: [
                    (time: 0.0, value: 0.0),
                    (time: 1.0, value: 360.0),
                ]),
            ],
        ),
        (
            name: "tint",
            tracks: [
                (target: "bar", property: "color", keys: [
                    (time: 0.0, value: (1.0, 0.0, 0.0, 1.0), ease: "step"),
                ]),
            ],
        ),
    ],
)
"""


def test_document_animations_parse_and_sample_like_oberon():
    doc_anim = api._ui_anim({"name": "a", "tracks": [{"target": "w", "property": "x", "keys": [
        {"time": 1.0, "value": 10.0, "ease": "smooth"},
        {"time": 0.0, "value": 0.0, "ease": "in_quad"},
        {"time": 2.0, "value": 0.0},
    ]}]}, "t.ui.ron")
    (track,) = doc_anim["tracks"]
    assert track["times"] == [0.0, 1.0, 2.0] and doc_anim["duration"] == 2.0
    sample = lambda t: api._sample_keys(track["keys"], track["times"], t)  # noqa: E731
    assert sample(-1) == 0.0 and sample(0.5) == pytest.approx(2.5)  # in_quad: 10 * 0.25
    assert sample(1.0) == 10.0 and sample(5) == 0.0
    # Smooth through a peak is flat there and never overshoots.
    assert 0 < sample(1.5) < 10
    with pytest.raises(api.RonError, match="can't animate 'size'"):
        api._ui_anim({"name": "b", "tracks": [{"property": "size", "keys": []}]}, "t.ui.ron")
    with pytest.raises(api.RonError, match="no ease 'out_wobble'"):
        api._ui_anim({"name": "b", "tracks": [{"property": "x", "keys": [
            {"time": 0, "value": 1, "ease": "out_wobble"}]}]}, "t.ui.ron")


def test_the_show_animation_plays_when_a_document_appears(tmp_path):
    rig = Rig(tmp_path, "def update(entity, ctx):\n    pass\n", [("hud", ANIMATED)])
    rig.step()
    first = rig.text("TITLE")
    # Starts 60 units up and see-through.
    assert first["y"] == pytest.approx(100 + 10 - 60)
    assert first["c"][3] == 0
    for _ in range(40):
        rig.step()
    title = rig.text("TITLE")
    assert title["y"] == pytest.approx(110) and title["c"][3] == pytest.approx(1.0)
    assert not rig.ui.screen("hud").playing("intro")


def test_scripts_play_stop_and_tween_widgets(tmp_path):
    rig = Rig(tmp_path, """
def update(entity, ctx):
    hud = ctx.ui.screen("hud")
    f = ctx.time.frame
    if f == 1:
        entity.state["names"] = hud.animations
        hud.stop()
        hud.play("spin")
        hud.animate("bar", "value", 100, 0.5, ease="linear")
        hud.animate("title", "x", 50, 0.0)
    if f == 20:
        hud.stop("spin")
        hud.play("tint")
    entity.state["spinning"] = hud.playing("spin")
""", [("hud", ANIMATED), ])
    rig.step()
    assert rig.state["names"] == ["intro", "spin", "tint"]
    for _ in range(14):
        rig.step()
    # The dial turns about its middle; the bar fills; the title moved over.
    turns = [i["turn"] for i in rig.out.hud if "turn" in i]
    assert turns and turns[0][0] == pytest.approx(math.radians(360 * 14 / 60), abs=0.01)
    assert turns[0][1:] == pytest.approx([60, 20])  # the image's middle
    assert rig.text("TITLE")["x"] == pytest.approx(150)
    assert rig.state["spinning"]
    for _ in range(20):
        rig.step()
    assert not rig.state["spinning"]
    assert not any("turn" in i for i in rig.out.hud)
    bar_fill = [i for i in rig.out.hud if i["k"] == "rect" and i["c"][:3] == pytest.approx(
        list(api._linear((1.0, 0.0, 0.0, 1.0))[:3]))]
    assert bar_fill and bar_fill[0]["w"] == pytest.approx(200 - 2, abs=2)


def test_animating_needs_real_names_and_properties(tmp_path):
    rig = Rig(tmp_path, """
def update(entity, ctx):
    hud = ctx.ui.screen("hud")
    for call in (lambda: hud.play("outro"), lambda: hud.animate("bar", "width", 1),
                 lambda: hud.animate("nope", "x", 1), lambda: hud.animate("bar", "x", 1, ease="zig")):
        try:
            call()
        except (KeyError, ValueError) as exc:
            entity.state.setdefault("errors", []).append(str(exc))
""", [("hud", ANIMATED)])
    rig.step()
    errors = rig.state["errors"]
    assert "no animation 'outro'" in errors[0] and "intro, spin, tint" in errors[0]
    assert "can't animate 'width'" in errors[1]
    assert "no widget named 'nope'" in errors[2]
    assert "no ease 'zig'" in errors[3]


def test_custom_widgets_draw_with_the_script_and_click(tmp_path):
    rig = Rig(tmp_path, """
def gauge(c):
    c.arc(c.width / 2, c.height / 2, 30, 0, 360 * c.value, (1, 0, 0, 1), width=6)
    c.text(f"{c.value:.2f}", c.width / 2, c.height / 2, align="center")
    c.rect(-50, 0, 10, 10, (0, 1, 0, 1))  # sticks out: clipped to the widget

def start(entity, ctx):
    ctx.ui.screen("hud").on_draw("dial", gauge)

def update(entity, ctx):
    hud = ctx.ui.screen("hud")
    if ctx.time.frame == 3:
        hud.set("dial", 0.5)
    if hud.clicked("dial"):
        entity.state["clicked"] = True
""", [("hud", ANIMATED)])
    rig.step()
    assert "0.25" in rig.texts()
    arc = next(i for i in rig.out.hud if i["k"] == "quads")
    assert arc["x"] == pytest.approx(440) and arc["y"] == pytest.approx(340)
    assert arc["clip"] == pytest.approx([400, 300, 80, 80])
    rig.step()
    rig.step()
    assert "0.50" in rig.texts()
    rig.click((440, 340))
    rig.step()
    assert rig.state["clicked"]


def test_a_broken_draw_function_is_reported_with_the_script(tmp_path):
    rig = Rig(tmp_path, """
def gauge(c):
    c.circle(0, 0, "big")

def start(entity, ctx):
    ctx.ui.screen("hud").on_draw("dial", gauge)

def update(entity, ctx):
    pass
""", [("hud", ANIMATED)])
    # run_scene's way: the script's error goes on up, saying where.
    with pytest.raises(ValueError, match="'big'") as caught:
        rig.step()
    assert caught.value.automata_error["file"].endswith("game.py")
    with pytest.raises(TypeError, match="on_draw is for Custom widgets"):
        rig.ui.screen("hud").on_draw("bar", print)


def test_document_images_carry_their_fit(tmp_path):
    rig = Rig(tmp_path, "def update(entity, ctx):\n    pass\n", [("hud", ANIMATED)])
    rig.step()
    (img,) = [i for i in rig.out.hud if i["k"] == "img"]
    assert img["fit"] == "slice" and img["slice"] == [6, 6, 6, 6]
    assert img["region"] == [0, 0, 24, 24]
    assert (img["w"], img["h"]) == (120, 40)


MENU_FADE = MENU.replace("pause: true,", """pause: true,
    show_animation: "in",
    hide_animation: "out",
    animations: [
        (name: "in", tracks: [(property: "opacity", keys: [(time: 0.0, value: 0.0), (time: 0.2, value: 1.0)])]),
        (name: "out", tracks: [(property: "opacity", keys: [(time: 0.0, value: 1.0), (time: 0.2, value: 0.0)])]),
    ],""")


def test_screens_fade_in_and_out_and_take_no_clicks_on_the_way_out(tmp_path):
    rig = Rig(tmp_path, """
def update(entity, ctx):
    f = ctx.time.frame
    if f == 1:
        ctx.ui.screens.show("menu")
    if f == 30:
        ctx.ui.screens.hide("menu")
    if ctx.ui.screen("menu").clicked("play"):
        entity.state["played"] = True
""", [("menu", MENU_FADE)])
    rig.step()
    rig.step()
    assert rig.text("Play")["c"][3] < 0.3  # a whole-screen track: target ""
    for _ in range(28):
        rig.step()
    assert rig.text("Play")["c"][3] == pytest.approx(1.0)
    # Hidden: still drawn while it fades, and clicking it does nothing.
    rig.step()
    play = rig.at("Play")
    rig.click(play)
    assert "Play" in rig.texts()
    assert not rig.state.get("played")
    for _ in range(15):
        rig.step()
    assert "Play" not in rig.texts()


def test_canvas_widgets_in_layouts(tmp_path):
    rig = Rig(tmp_path, """
def update(entity, ctx):
    with ctx.ui.column(10, 10, 200):
        ctx.ui.label("Stats")
        c = ctx.ui.canvas(height=50)
        c.polyline([(0, 50), (100, 0), (200, 25)], (0, 1, 0, 1))
        entity.state["size"] = c.size
        entity.state["hovered"] = c.hovered
""")
    rig.step((100, 60))
    assert rig.state["size"] == (200, 50)
    assert rig.state["hovered"]
    line = next(i for i in rig.out.hud if i["k"] == "quads")
    assert line["clip"][2:] == pytest.approx([200, 50])


def test_oberons_animation_lists_match_the_script_api():
    """The UI editor offers what scripts accept: the same eases and
    properties (crates/oberon/src/uidoc.rs)."""
    import re

    path = os.path.join(FIXTURES, "..", "..", "src", "uidoc.rs")
    with open(path, encoding="utf-8") as f:
        source = f.read()

    def rust_list(name):
        body = re.search(rf"pub const {name}: \[&str; \d+\] = \[(.*?)\];", source, re.S)
        assert body, name
        return re.findall(r'"([a-z_]+)"', body.group(1))
    assert set(rust_list("ANIM_EASES")) == set(api.EASINGS) | {"step", "smooth"}
    assert rust_list("ANIM_PROPERTIES") == list(api.UI_ANIM_PROPERTIES)
    assert "Custom" in source and "custom" in api.UI_NODE_KINDS


# -- the universal format: .ui.json, versions, extensions ---------------------------

HUD_JSON = """{
  "$schema": "https://raw.githubusercontent.com/x017/automata/main/docs/ui-format/automata-ui-1.schema.json",
  "format": "automata-ui",
  "version": 1,
  "design_size": [1280.0, 720.0],
  "hud": true,
  "nodes": [
    {"kind": "Column", "name": "stats", "anchor": "top_left", "x": 20.0, "y": 20.0,
     "width": 300.0, "gap": 8.0,
     "extensions": {"x-studio": {"locked": true}},
     "children": [
       {"kind": "Label", "name": "score", "text": "Score 0", "size": 24.0},
       {"kind": "Progress", "name": "health", "value": 80.0, "max": 100.0, "text": "{value}/{max}"}
     ]},
    {"kind": "button", "name": "pause", "text": "Pause", "anchor": "top_right", "x": 20.0,
     "y": 20.0, "width": 120.0, "height": null}
  ],
  "extensions": {"x-studio": {"guides": [640, 360]}}
}
"""


def test_json_documents_draw_like_ron_ones(tmp_path):
    source = """
def update(entity, ctx):
    hud = ctx.ui.screen("hud")
    hud.set("score", f"Score {ctx.time.frame}")
    entity.state["clicked"] = entity.state.get("clicked") or hud.clicked("pause")
"""
    ron = Rig(tmp_path / "ron", source, [("hud", HUD)])
    json_rig = Rig(tmp_path / "json", source, [("hud.ui.json", HUD_JSON)])
    for rig in (ron, json_rig):
        rig.step()
        rig.step()
    assert json_rig.out.hud == ron.out.hud
    assert json_rig.ui._document("hud").file == "ui/hud.ui.json"
    json_rig.press("Pause")
    json_rig.step()
    assert json_rig.state["clicked"]
    assert not [m for level, m in json_rig.backend.logs if level in ("warn", "error")]


def test_newer_or_foreign_documents_are_refused(tmp_path):
    newer = HUD_JSON.replace('"version": 1', '"version": 2')
    rig = Rig(tmp_path, "def update(entity, ctx):\n    pass\n",
              [("hud.ui.json", newer), ("other", '(format: "figma", hud: true, nodes: [])')])
    rig.step()
    errors = sorted(m for level, m in rig.backend.logs if level == "error")
    assert len(errors) == 2, errors
    assert "version 2" in errors[0] and "update it" in errors[0]
    assert "'figma'" in errors[1] and "automata-ui" in errors[1]
    rig = Rig(tmp_path / "bad", "def update(entity, ctx):\n    pass\n",
              [("hud.ui.json", "[1, 2]"), ("menu.ui.json", "{nope")])
    rig.step()
    errors = sorted(m for level, m in rig.backend.logs if level == "error")
    assert "JSON object" in errors[0] and "not JSON" in errors[1], errors


def test_extensions_are_not_widgets(tmp_path):
    rig = Rig(tmp_path, "def update(entity, ctx):\n    pass\n", [("hud.ui.json", HUD_JSON)])
    rig.step()
    stats = rig.ui._document("hud").by_name["stats"]
    assert "extensions" not in stats


def test_ron_wins_when_a_screen_has_both_and_conversion_hot_swaps(tmp_path):
    rig = Rig(tmp_path, "def update(entity, ctx):\n    pass\n",
              [("hud", HUD), ("hud.ui.json", HUD_JSON.replace("Score 0", "From JSON"))])
    rig.step()
    assert "Score 0" in rig.texts() and "From JSON" not in rig.texts()
    warns = [m for level, m in rig.backend.logs if level == "warn"]
    assert len(warns) == 1 and "hud.ui.ron and hud.ui.json" in warns[0], warns
    # Converted for good: the .ui.ron goes, and the game carries on from
    # the .ui.json.
    (tmp_path / "ui" / "hud.ui.ron").unlink()
    rig.ui._check_documents()
    rig.step()
    assert "From JSON" in rig.texts()
    assert rig.ui._document("hud").file == "ui/hud.ui.json"
