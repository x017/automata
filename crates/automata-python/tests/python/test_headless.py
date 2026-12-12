"""Headless runs for tools (`automata.headless`, `oberon run --report`):
scripted input, the JSON report, script errors with their file and line,
and screenshots, which need a GPU (without one they say so)."""

import json
import os

import pytest

import automata as at
from automata.headless import InputError, load_input, run_report, summary

WALKER = """
def update(entity, ctx):
    x, y, z = entity.transform.position
    if ctx.input.pressed('d'):
        entity.transform.position = (x + 0.1, y, z)
    if ctx.input.just_pressed('space'):
        entity.attributes['jumps'] = entity.attributes.get('jumps', 0) + 1
    if ctx.input.mouse_just_pressed('left'):
        entity.attributes['clicked_at'] = ctx.time.frame
    if ctx.input.just_pressed('q'):
        ctx.quit()
    if ctx.input.just_pressed('b'):
        print('about to break')
        broken_on_purpose()
"""


def level(tmp_path):
    (tmp_path / "walker.py").write_text(WALKER)
    hero = at.Entity("Hero").add(at.Transform())
    hero.script = "walker.py"
    hero.attributes["team"] = "blue"
    at.set_asset_root(str(tmp_path))
    path = tmp_path / "level.ron"
    at.Scene().add(hero).add(at.Entity("Prop").add(at.Transform(position=(1, 2, 3)))).save(str(path))
    return str(path)


def test_input_files_turn_into_engine_events(tmp_path):
    events = [
        {"frame": 1, "hold": "d", "frames": 10},
        {"frame": 3, "tap": "space"},
        {"frame": 4, "down": "mouse_left"},
        {"frame": 5, "up": "mouse_left"},
        {"frame": 6, "move": [10, 20.5]},
        {"frame": 7, "screenshot": "shots/a.png"},
    ]
    path = tmp_path / "moves.json"
    path.write_text(json.dumps({"events": events}))
    inputs, shots = load_input(str(path))
    assert inputs == [
        (1, "down", "d", 0.0, 0.0), (11, "up", "d", 0.0, 0.0),
        (3, "down", "space", 0.0, 0.0), (4, "up", "space", 0.0, 0.0),
        (4, "down", "mouse_left", 0.0, 0.0), (5, "up", "mouse_left", 0.0, 0.0),
        (6, "move", "", 10.0, 20.5),
    ]
    # Pictures land beside the input file.
    assert shots == [(7, os.path.join(str(tmp_path), "shots/a.png"))]
    assert load_input(events)[0] == inputs  # a list works too
    assert load_input(None) == ([], [])


@pytest.mark.parametrize("bad, message", [
    ({"frame": 0, "tap": "a"}, "frame"),
    ({"frame": 2}, "exactly one"),
    ({"frame": 2, "tap": "a", "up": "a"}, "exactly one"),
    ({"frame": 2, "hold": "a"}, "how many"),
    ({"frame": 2, "move": [1]}, r"\[x, y\]"),
    ("tap space", "object"),
])
def test_bad_input_says_what_is_wrong(bad, message):
    with pytest.raises(InputError, match=message):
        load_input([bad])


def test_a_misspelt_key_is_bad_input(tmp_path):
    path = level(tmp_path)
    with pytest.raises(InputError, match='input on frame 3: unknown key "spcae"'):
        run_report(path, frames=5, input=[{"frame": 3, "tap": "spcae"}], echo=None)


def test_unreadable_input_files_say_so(tmp_path):
    with pytest.raises(InputError, match="cannot read"):
        load_input(str(tmp_path / "missing.json"))
    (tmp_path / "bad.json").write_text("{nope")
    with pytest.raises(InputError, match="isn't JSON"):
        load_input(str(tmp_path / "bad.json"))
    with pytest.raises(InputError, match="list of events"):
        load_input({"frames": 3})


def test_a_report_shows_what_scripted_input_did(tmp_path):
    path = level(tmp_path)
    out = tmp_path / "out" / "report.json"
    report = run_report(path, frames=30, report=str(out), input=[
        {"frame": 1, "hold": "d", "frames": 10},
        {"frame": 12, "tap": "space"},
        {"frame": 14, "tap": "space"},
        {"frame": 20, "move": [5, 5]},
        {"frame": 20, "tap": "mouse_left"},
    ])
    assert report["ok"] and report["ended"] == "frames"
    assert report["protocol"] == 1
    assert report["frames"] == report["frames_asked"] == 30
    assert report["entities_frame"] == 30
    hero = report["entities"]["Hero"]
    assert hero["position"][0] == pytest.approx(1.0, abs=1e-4), "held d for 10 frames"
    assert hero["attributes"] == {"team": "blue", "jumps": 2, "clicked_at": 20}
    assert hero["script"] == "walker.py"
    assert report["entities"]["Prop"]["position"] == [1.0, 2.0, 3.0]
    # The same report, written as JSON.
    assert json.loads(out.read_text()) == report


def test_a_script_error_ends_the_run_and_says_where(tmp_path):
    path = level(tmp_path)
    report = run_report(path, frames=60, input=[{"frame": 9, "tap": "b"}], echo=None)
    assert not report["ok"]
    assert report["ended"] == "error"
    err = report["error"]
    assert err["type"] == "NameError"
    assert "broken_on_purpose" in err["message"]
    assert err["file"] == "walker.py"
    assert err["line"] == 14
    assert err["frame"] == 9
    assert "Traceback" in err["traceback"]
    # The entities as of the last good frame, and what the script printed.
    assert report["entities_frame"] < 9
    assert {"stream": "stdout", "level": "info", "text": "about to break"} in report["log"]
    assert "error on frame 9: NameError" in summary(report)


def test_a_game_that_quits_early_says_so(tmp_path):
    path = level(tmp_path)
    report = run_report(path, frames=100, input=[{"frame": 5, "tap": "q"}], echo=None)
    assert report["ok"] and report["ended"] == "quit"
    assert report["frames"] == 5
    assert report["entities_frame"] == 1 or report["entities"], "a snapshot from before"


def test_screenshots_are_saved_or_say_why_not(tmp_path):
    path = level(tmp_path)
    shot = tmp_path / "shots" / "end.png"
    report = run_report(path, frames=4, screenshot=str(shot), size=(64, 48),
                        input=[{"frame": 2, "screenshot": str(tmp_path / "early.png")},
                               {"frame": 50, "screenshot": str(tmp_path / "late.png")}],
                        echo=None)
    assert report["ok"], "pictures never fail the run"
    by_frame = {s["frame"]: s for s in report["screenshots"]}
    assert set(by_frame) == {2, 4, 50}
    assert "ended at frame 4" in by_frame[50]["error"]
    for frame in (2, 4):
        s = by_frame[frame]
        if s["ok"]:
            data = open(s["path"], "rb").read()
            assert data[:8] == b"\x89PNG\r\n\x1a\n"
            assert int.from_bytes(data[16:20], "big") == 64  # IHDR width
        else:
            assert "GPU" in s["error"], s


def test_headless_script_checks_its_arguments(tmp_path):
    game = at.Game(headless=True)
    with pytest.raises(ValueError, match="unknown key"):
        game.headless_script(input=[(1, "down", "warp", 0.0, 0.0)])
    with pytest.raises(ValueError, match="down, up or move"):
        game.headless_script(input=[(1, "hold", "w", 0.0, 0.0)])
    with pytest.raises(ValueError, match="1x1"):
        game.headless_script(screenshots=[(1, "a.png")], size=(0, 10))
    game.headless_script(input=[(1, "down", "w", 0.0, 0.0)])
    seen = []
    game.run(lambda ctx: seen.append(ctx.input.pressed("w")), max_frames=2)
    assert seen == [True, True]
    assert game.captures == []
    with pytest.raises(ValueError, match="before run"):
        game.headless_script()
