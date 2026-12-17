"""Tests for Control Room: a UI document with an image frame, a Custom
widget drawn by the script, and animations made in the UI editor.

    pytest examples/oberon/control_room/tests

The script runs the way Oberon's Play runs it: a ScriptHost fed the
scripted entity, keys, mouse buttons and the cursor each frame, with the
project folder as the base ``ui/hud.ui.ron`` is found under.
"""

import os
import re
import struct
import zlib

import pytest

from automata import script_api as api
from automata.scripting import load_script

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")
build_level = load_script(os.path.join(GAME, "build_level.py"))
console = load_script(os.path.join(GAME, "scripts", "console.py"))


class Backend(api.Backend):
    def error(self, report):
        raise AssertionError(report["traceback"])

    def log(self, level, message):
        if level == "error":
            raise AssertionError(message)

    def base_dir(self):
        return GAME


class Play:
    """The scene's scripted entity, stepped one 60 Hz frame at a time."""

    def __init__(self, screen=(1280, 720)):
        self.screen = screen
        self.keys = api.KeySource()
        self.host = api.ScriptHost(Backend(), self.keys)
        script = os.path.join(GAME, "scripts", "console.py")
        self.records = [{"id": 1, "name": "Beacon", "script": script, "attrs": {}}]
        self.n = 0
        self.cursor = (0, 0)

    def step(self, pos=None, buttons=(), keys=()):
        if pos is not None:
            self.cursor = pos
        self.n += 1
        self.keys.update(keys, buttons, (0.0, 0.0), False, self.cursor)
        self.out = self.host.frame(self.records, delta=1 / 60, elapsed=self.n / 60,
                                   frame=self.n, screen=self.screen)
        for w in self.out.writes:
            if "attrs" in w:
                self.records[0]["attrs"] = w["attrs"]
        return self.out

    def run(self, seconds):
        for _ in range(round(seconds * 60)):
            self.step()

    def item(self, text):
        return next(i for i in self.out.hud if i["k"] == "text" and i["text"] == text)

    def texts(self):
        return [i["text"] for i in self.out.hud if i["k"] == "text"]

    @property
    def state(self):
        return self.host.entities[1].state

    @property
    def hud(self):
        return self.host.ctx.ui.screen("hud")


@pytest.fixture
def play():
    p = Play()
    p.step()
    return p


def _numbers_rounded(text):
    return re.sub(r"-?\d+\.\d+(?:e-?\d+)?", lambda m: f"{float(m.group()):.5g}", text.strip())


def test_saved_level_matches_the_build_script():
    with open(LEVEL, encoding="utf-8") as f:
        saved = f.read()
    assert _numbers_rounded(saved) == _numbers_rounded(build_level.build().to_ron())


def test_the_panel_image_matches_the_build_script():
    with open(os.path.join(GAME, "ui", "panel.png"), "rb") as f:
        png = f.read()
    assert png[:8] == b"\x89PNG\r\n\x1a\n"
    w, h = struct.unpack(">II", png[16:24])
    assert (w, h) == (build_level.PANEL_SIZE, build_level.PANEL_SIZE)
    size = struct.unpack(">I", png[33:37])[0]
    raw = zlib.decompress(png[41:41 + size])
    rows = build_level.panel_pixels()
    want = b"".join(b"\0" + bytes(c for px in row for c in px) for row in rows)
    assert raw == want, "run build_level.py again"


def test_the_document_has_what_the_script_uses(play):
    hud = play.hud
    assert hud.widgets == ["alert", "contacts", "frame", "panel", "ping", "radar", "signal",
                           "title"]
    assert hud.animations == ["intro", "pulse"]
    doc = hud.document
    assert doc.hud and not doc.modal
    assert doc.show_animation == "intro"


def test_the_frame_is_a_nine_sliced_image(play):
    frames = [i for i in play.out.hud if i["k"] == "img" and i["path"].endswith("panel.png")]
    assert frames, "the frame is drawn"
    frame = frames[0]
    assert frame.get("fit") == "slice"
    assert frame.get("slice") == [8.0, 8.0, 8.0, 8.0]


def test_the_panel_slides_in_and_settles(play):
    first = play.item("SECTOR SCAN")
    assert play.hud.playing("intro")
    play.run(1.0)
    assert not play.hud.playing("intro")
    settled = play.item("SECTOR SCAN")
    assert settled["x"] > first["x"] + 100, "it came in from the left"
    assert settled["c"][3] == pytest.approx(1.0)


def test_the_radar_is_drawn_by_the_script(play):
    play.run(1.0)
    # The Custom widget clips what's drawn on it to its box.
    radar = [i for i in play.out.hud if i["k"] == "quads" and "clip" in i]
    # Its disc, rings, cross hairs, the beam's wedges and its edge at least.
    assert len(radar) >= 11
    x, y, w, h = radar[0]["clip"]
    assert (w, h) == (280.0, 240.0)
    assert all(i["clip"] == [x, y, w, h] for i in radar)


def test_contacts_raise_the_alert_and_pulse(play):
    assert "CONTACT" not in play.texts()
    play.run(console.EVERY + 0.1)
    assert play.records[0]["attrs"]["contacts"] == 1
    assert "CONTACTS 1" in play.texts()
    assert "CONTACT" in play.texts()
    assert play.hud.playing("pulse")
    play.run(0.6)
    # The bar slid there (animate), as its text says.
    assert "SIGNAL 20%" in play.texts()


def test_ping_clears_contacts_and_recharges(play):
    play.run(console.EVERY * 2 + 0.1)
    assert play.state["charge"] == 1.0
    assert "READY" in play.texts()
    play.step(keys=["space"])
    play.step()
    assert play.records[0]["attrs"]["contacts"] == 0
    assert play.records[0]["attrs"]["cleared"] == 2
    assert not play.hud.playing("pulse")
    assert "CONTACT" not in play.texts()
    # Charging again: the dial says how far.
    play.run(console.CHARGE / 2)
    assert "50%" in play.texts() or "49%" in play.texts() or "51%" in play.texts()
    # The button can't be pressed until it's charged.
    play.step(pos=(play.item("PING  [SPACE]")["x"], play.item("PING  [SPACE]")["y"]),
              buttons=["left"])
    play.step()
    assert play.state["charge"] < 1.0 and play.records[0]["attrs"]["cleared"] == 2


def test_the_charge_dial_is_an_arc_on_ctx_hud(play):
    play.run(0.5)
    arcs = [i for i in play.out.hud if i["k"] == "quads" and "clip" not in i]
    assert len(arcs) >= 3, "background, track and the charge arc"
