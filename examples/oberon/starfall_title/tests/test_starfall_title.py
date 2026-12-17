"""Tests for the Starfall Title scene: UI documents everywhere.

    pytest examples/oberon/starfall_title/tests

The scripts run the way Oberon's Play runs them: a ScriptHost fed the
scene's entities each frame on an 800x600 screen, with what the scripts
wrote (the camera, attributes, visibility) applied the way the engine
applies it. Widgets are found by where their text is drawn.
"""

import json
import os
import re

import pytest

from automata import script_api as api
from automata.scripting import load_script

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")
build_level = load_script(os.path.join(GAME, "build_level.py"))


class Backend(api.Backend):
    def __init__(self):
        self.logs = []

    def base_dir(self):
        return GAME

    def log(self, level, message):
        self.logs.append((level, message))

    def error(self, report):
        raise AssertionError(report["traceback"])


class Play:
    def __init__(self, screen=(800, 600)):
        self.screen = screen
        self.keys = api.KeySource()
        self.backend = Backend()
        self.host = api.ScriptHost(self.backend, self.keys)
        title = os.path.join(GAME, "scripts", "title.py")
        self.records = [{"id": 1, "name": "Title", "script": title, "attrs": {}}]
        n = 2
        _, eye, look = build_level.SHOTS[0]
        self.records.append({"id": n, "name": "Main Camera", "p": list(eye),
                             "cam": [*eye, *look, 60.0]})
        for name, eye, look in build_level.SHOTS:
            n += 1
            self.records.append({"id": n, "name": name, "p": list(eye),
                                 "cam": [*eye, *look, 50.0]})
        for name, pos, flame in build_level.LANTERNS:
            n += 1
            self.records.append({"id": n, "name": name, "p": list(pos),
                                 "attrs": {"flame": flame}})
        for name, pos in (("Gate Sign", (2.4, 1.6, -2.8)), ("Banner", (-2.4, 2.6, -2.8))):
            n += 1
            self.records.append({"id": n, "name": name, "p": list(pos)})
        self.n = 0
        self.cursor = None

    def step(self, pos=None, buttons=(), keys=()):
        if pos is not None:
            self.cursor = pos
        self.n += 1
        self.keys.update(keys, buttons, (0.0, 0.0), False, self.cursor)
        out = self.host.frame(self.records, delta=1 / 60, elapsed=self.n / 60, frame=self.n,
                              screen=self.screen)
        by_id = {r["id"]: r for r in self.records}
        for w in out.writes:
            by_id[w["id"]].update({k: list(v) if isinstance(v, tuple) else v
                                   for k, v in w.items() if k != "id"})
        self.out = out
        return out

    def run(self, frames):
        for _ in range(frames):
            self.step()

    def click(self, pos):
        self.step(pos, ["left"])
        return self.step(pos)

    def press(self, key):
        """Down for a frame, then up (a key or a ``pad_*`` button)."""
        self.step(keys=[key])
        return self.step()

    @property
    def focus(self):
        """The widget keys and gamepads have focused: (document, path), or None."""
        f = self.host.ctx.ui._focus
        return None if f is None else f[2][1][:2]

    def texts(self):
        return [i["text"] for i in self.out.hud if i["k"] == "text"]

    def at(self, text, pick=min):
        hits = [i for i in self.out.hud if i["k"] == "text" and i["text"] == text]
        assert hits, f"{text!r} isn't drawn: {self.texts()}"
        item = pick(hits, key=lambda i: i["x"])
        if "warp" in item:
            return api._warp_point(item["warp"], item["x"], item["y"])
        return (item["x"], item["y"])

    @property
    def state(self):
        return self.host.entities[1].state

    @property
    def camera(self):
        return self.host.ctx.camera

    def problems(self):
        return [m for level, m in self.backend.logs if level in ("warn", "error")]


def _numbers_rounded(text):
    return re.sub(r"-?\d+\.\d+(?:e-?\d+)?", lambda m: f"{float(m.group()):.5g}", text.strip())


def test_saved_level_matches_the_build_script():
    with open(LEVEL, encoding="utf-8") as f:
        saved = f.read()
    assert _numbers_rounded(saved) == _numbers_rounded(build_level.build().to_ron())


def test_the_documents_are_version_two_and_follow_the_schema():
    jsonschema = pytest.importorskip("jsonschema")
    root = os.path.join(GAME, "..", "..", "..", "docs", "ui-format")
    with open(os.path.join(root, "automata-ui-2.schema.json"), encoding="utf-8") as f:
        schema = json.load(f)
    for name in ("title", "options", "lantern", "sign"):
        with open(os.path.join(GAME, "ui", f"{name}.ui.json"), encoding="utf-8") as f:
            doc = json.load(f)
        assert doc["version"] == 2
        jsonschema.Draft202012Validator(schema).validate(doc)


def test_the_title_flies_in_over_the_live_scene():
    play = Play()
    play.step()
    # The intro's first keys: the sky shot, a sound, the banner hidden.
    assert play.camera.position == pytest.approx(build_level.SHOTS[0][1])
    assert play.out.sounds and play.out.sounds[0][0] == "sounds/thump.ogg"
    assert not play.host.ctx.scene.find("Banner").visible
    assert "STARFALL" in play.texts() and "Play" in play.texts()
    play.run(90)
    # Glided to the gate; the banner is back; the menu is in and ready.
    assert play.camera.position == pytest.approx(build_level.SHOTS[1][1], abs=1e-3)
    assert play.host.ctx.scene.find("Banner").visible
    assert play.state.get("ready")
    assert not play.problems(), play.problems()
    # The menu's buttons are styled shapes from one component.
    shapes = [i for i in play.out.hud if i["k"] == "shape"]
    assert len([s for s in shapes if s.get("sh")]) == 2, "two MenuButton instances"


def test_play_glides_to_the_game_and_hides_the_title():
    play = Play()
    play.run(90)
    play.click(play.at("Play"))
    play.run(80)
    assert play.state["playing"]
    assert play.host.ctx.ui.screens.names == []
    assert play.camera.position == pytest.approx(build_level.SHOTS[2][1], abs=1e-3)
    assert "STARFALL" not in play.texts()


def test_lanterns_wear_nameplates_bound_to_their_flame():
    play = Play()
    play.run(90)
    play.click(play.at("Play"))
    play.run(80)
    names = sorted(t for t in play.texts() if t.startswith("Lantern"))
    assert names == sorted(n for n, _, _ in build_level.LANTERNS)
    # Light the west lantern from its own plate.
    west = play.at("Lantern West")
    lights = [i for i in play.out.hud if i["k"] == "text" and i["text"] == "Light"]
    light = min(lights, key=lambda i: abs(i["x"] - west[0]))
    play.click((light["x"], light["y"]))
    play.step()
    west_rec = next(r for r in play.records if r["name"] == "Lantern West")
    assert west_rec["attrs"]["flame"] == 1.0


def test_the_gate_sign_is_a_panel_in_the_world():
    play = Play()
    play.run(90)
    play.click(play.at("Play"))
    play.run(80)
    ring = play.at("Ring")
    warped = [i for i in play.out.hud if i.get("warp")]
    assert warped, "the sign is drawn through a warp"
    play.click(ring)
    play.step()
    assert play.state["rings"] == 1
    assert "Rung 1x" in play.texts()


def _begin(play):
    play.run(90)
    play.click(play.at("Play"))
    play.run(80)


def test_options_set_the_volume_size_and_nameplates():
    play = Play()
    play.run(90)
    play.click(play.at("Options"))
    play.step()
    assert play.host.ctx.ui.screens.names == ["title", "options"]
    assert "OPTIONS" in play.texts() and "Back" in play.texts()
    # Nameplates off: the lanterns' follow document hides, and the
    # setting is kept.
    play.click(play.at("Lantern nameplates"))
    play.step()
    settings = play.host.ctx.settings
    assert settings.get("nameplates") is False
    assert not play.host.ctx.ui.screen("lantern")
    # Back to the title; the menu still works.
    play.click(play.at("Back"))
    play.step()
    assert play.host.ctx.ui.screens.names == ["title"]
    play.click(play.at("Play"))
    play.run(80)
    assert play.state["playing"]
    assert not [t for t in play.texts() if t.startswith("Lantern")], "nameplates stay off"
    assert not play.problems(), play.problems()


def test_the_menus_work_from_a_gamepad_alone():
    play = Play()
    play.run(90)
    play.press("pad_down")
    assert play.focus == ("title", "play.label")
    play.press("pad_down")
    assert play.focus == ("title", "options.label")
    play.press("pad_south")
    play.step()
    assert play.host.ctx.ui.screens.names == ["title", "options"]
    # The options open with their first widget focused: the volume.
    play.step()
    assert play.focus[0] == "options"
    play.press("pad_left")
    play.step()
    assert play.host.ctx.settings.volume == pytest.approx(0.9)
    # B goes back; A on Play starts the game.
    play.press("pad_east")
    play.step()
    assert play.host.ctx.ui.screens.names == ["title"]
    # Closed with the gamepad: the title's first button has focus again.
    assert play.focus == ("title", "play.label")
    play.press("pad_south")
    play.run(80)
    assert play.state["playing"]


def test_the_sign_rings_from_the_keyboard():
    play = Play()
    _begin(play)
    # Tab steps through the widgets in the world and over the lanterns
    # until it reaches the sign's Ring; Enter rings it.
    for _ in range(6):
        play.press("tab")
        if play.focus == ("sign", "ring"):
            break
    assert play.focus == ("sign", "ring")
    play.press("enter")
    play.step()
    assert play.state["rings"] == 1
    assert "Rung 1x" in play.texts()
