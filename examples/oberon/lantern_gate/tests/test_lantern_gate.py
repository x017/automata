"""Tests for Lantern Gate: an intro cutscene that hands over to the game.

    pytest examples/oberon/lantern_gate/tests

The scene and the intro rebuild from ``build_level.py``. The tests check the
committed files match it and check clean, that a headless run plays the
intro (the gate rises, the lantern lights, the Gatekeeper hears the end)
and leaves the game's camera exactly where the last shot was, that a skip
lands in the same place, and that the Wanderer stands still while the
intro holds the input and walks, through the open gate, once it's over.
"""

import math
import os
import re

import pytest

import automata as at
from automata import script_api as api
from automata.scripting import load_script

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")
build_level = load_script(os.path.join(GAME, "build_level.py"))
wanderer = load_script(os.path.join(GAME, "scripts", "wanderer.py"))
STEP = 1 / 30


def test_the_committed_files_match_the_builder(tmp_path):
    at.set_asset_root(GAME)  # where the builder finds the model
    path = tmp_path / "level.ron"
    build_level.build().save(str(path))
    with open(LEVEL, encoding="utf-8") as f:
        assert path.read_text(encoding="utf-8") == f.read(), "run build_level.py"
    saved = at.Cutscene.load(os.path.join(GAME, build_level.INTRO))
    assert saved == build_level.intro(), "run build_level.py"


def test_the_intro_checks_clean_and_names_real_entities():
    cut = at.Cutscene.load(os.path.join(GAME, build_level.INTRO))
    assert cut.problems() == []
    assert cut.duration == pytest.approx(build_level.LENGTH)
    names = {e.name for e in at.Scene.load(LEVEL).entities()}
    assert set(cut.entities) <= names, set(cut.entities) - names
    assert os.path.isfile(os.path.join(GAME, "sounds", "thump.ogg"))
    assert os.path.isfile(os.path.join(GAME, build_level.MODEL))


def run(frames, at_frame=None):
    """Runs the level headless at 30 fps; `at_frame(ctx)` runs after the
    scripts each frame. Returns what the after-hook saw."""
    seen = []

    def after(ctx):
        cam = ctx.scene["Main Camera"].camera_3d
        keeper = ctx.scene["Gatekeeper"].attributes
        seen.append({
            "playing": ctx.cutscene.playing,
            "time": ctx.cutscene.time,
            "held": ctx.cutscene.holds_input,
            "gate": ctx.scene["Gate"].transform.position[1],
            "lantern": ctx.scene["Lantern"].visible,
            "light": ctx.scene["Lantern Light"].visible,
            "free": keeper.get("free"),
            "eye": tuple(cam.position),
            "target": tuple(cam.target),
        })
        if at_frame is not None:
            at_frame(ctx)

    at.run_scene(LEVEL, headless=True, max_frames=frames, update=after, fixed_delta=STEP)
    return seen


def near(frames, t):
    return min(frames, key=lambda f: abs(f["time"] - t) if f["playing"] else 1e9)


def test_a_headless_run_plays_the_intro_and_hands_over():
    frames = run(int((build_level.LENGTH + 0.6) / STEP))
    assert frames[1]["playing"] and frames[1]["held"]
    start = near(frames, 1.0)
    assert start["gate"] == pytest.approx(build_level.GATE_DOWN[1])
    assert not start["lantern"] and not start["light"] and not start["free"]
    assert build_level.GATE_DOWN[1] < near(frames, 4.0)["gate"] < build_level.GATE_UP[1]
    lit = near(frames, 5.5)
    assert lit["gate"] == pytest.approx(build_level.GATE_UP[1]) and lit["lantern"] and lit["light"]
    assert not near(frames, 7.3)["free"], "not handed over before the end"
    end = frames[-1]
    assert not end["playing"] and not end["held"] and end["free"]


def shots():
    """The intro's camera shots as saved: (time, eye, target, fov, blend)."""
    with open(os.path.join(GAME, build_level.INTRO), encoding="utf-8") as f:
        text = f.read()
    camera = text[text.index("Camera("):text.index("Fade(")]
    found = []
    for block in camera.split("time: ")[1:]:
        def field(name, block=block):
            m = re.search(name + r": ([^\n]+?),\n", block)
            return None if m is None else m.group(1)
        vec = lambda v: tuple(float(x) for x in v.strip("()").split(","))  # noqa: E731
        found.append((float(block.split(",")[0]), vec(field("eye")), vec(field("target")),
                      float(field("fov")), float(field("blend") or 0.0)))
    return found


def test_the_last_shot_is_where_the_game_camera_takes_over():
    time, eye, target, fov, blend = shots()[-1]
    assert time + blend == pytest.approx(build_level.LENGTH), "it lands on the end"
    assert eye == pytest.approx(build_level.FOLLOW_EYE)
    assert target == pytest.approx(build_level.FOLLOW_TARGET)
    assert fov == pytest.approx(build_level.FOV)
    # The follow camera holds that pose through the intro and after it.
    frames = run(int((build_level.LENGTH + 0.3) / STEP))
    for f in (frames[0], near(frames, 4.0), frames[-1]):
        assert f["eye"] == pytest.approx(build_level.FOLLOW_EYE, abs=1e-4)
        assert f["target"] == pytest.approx(build_level.FOLLOW_TARGET, abs=1e-4)


def test_skipping_lands_in_the_same_end_state():
    def skip(ctx):
        if ctx.time.frame == 10:
            ctx.cutscene.skip()

    end = run(14, skip)[-1]
    assert not end["playing"] and not end["held"] and end["free"]
    assert end["gate"] == pytest.approx(build_level.GATE_UP[1])
    assert end["lantern"] and end["light"]


def test_she_stays_on_the_paving_and_needs_the_gate_open():
    assert wanderer.walkable(0.0, 5.0, False)
    assert not wanderer.walkable(8.5, 0.0, True), "through the east wall"
    assert not wanderer.walkable(0.0, -8.0, False), "the gate is shut"
    assert wanderer.walkable(0.0, -8.0, True)
    assert not wanderer.walkable(1.2, -8.0, True), "into a pillar"
    assert wanderer.walkable(0.0, -17.0, False)


@pytest.mark.parametrize("speed, clip", [(0.0, "Idle_Loop"), (1.5, "Walk_Loop"),
                                         (3.6, "Jog_Fwd_Loop")])
def test_she_picks_the_clip_for_her_speed(speed, clip):
    assert wanderer.clip_for(speed) == clip


class Engine(api.Backend):
    """Plays the engine's part: the intro's state, and errors raised."""

    def __init__(self):
        self.state = None

    def error(self, report):
        raise AssertionError(report["traceback"])

    def cutscene_state(self):
        return self.state

    def cutscene_request(self, op):
        pass


def test_she_waits_while_the_intro_holds_the_input_then_walks():
    back, keys = Engine(), api.KeySource()
    host = api.ScriptHost(back, keys)
    script = os.path.join(GAME, "scripts", "wanderer.py")
    her = {"id": 1, "name": "Wanderer", "script": script, "p": build_level.START,
           "r": (0.0, math.pi, 0.0)}
    gate = {"id": 2, "name": "Gate", "p": build_level.GATE_UP, "r": (0.0, 0.0, 0.0)}
    intro = build_level.INTRO
    playing = {"path": intro, "time": 7.0, "length": build_level.LENGTH, "skippable": True,
               "hold": True, "news": [[1, intro, "started"]]}
    keys.update(["w"])

    def frame(n):
        out = host.frame([her, gate], delta=STEP, elapsed=n * STEP, frame=n,
                         screen=(1280, 720))
        for w in out.writes:
            if w.get("id") == 1 and "p" in w:
                her["p"] = tuple(w["p"])

    back.state = playing
    for n in range(1, 16):
        frame(n)
    assert her["p"] == pytest.approx(build_level.START), "held: W does nothing"
    back.state = {"news": [[1, intro, "started"], [2, intro, "finished"]]}
    for n in range(16, 46):
        frame(n)
    x, _, z = her["p"]
    assert x == pytest.approx(0.0, abs=1e-3)
    assert z == pytest.approx(build_level.START[2] - wanderer.WALK, abs=0.1), "a second's walk"
