"""Clear script errors: the script's own lines, the error, and a hint in
plain words for the usual first mistakes (`automata.script_api.explain`),
whether the script runs under `run_scene`, `oberon run` or Oberon's Play;
warnings for misspelt hooks and for setting what entities don't have."""

import pytest

import automata as at
from automata import script_api as api
from automata.headless import run_report, summary
from automata.scripting import script_error


def level(tmp_path, code, name="Hero"):
    (tmp_path / "hero.py").write_text(code)
    hero = at.Entity(name).add(at.Transform(position=(0, 1, 0)))
    hero.script = "hero.py"
    at.set_asset_root(str(tmp_path))
    path = tmp_path / "level.ron"
    scene = at.Scene().add(hero)
    for i in (1, 2):
        scene.add(at.Entity(f"Coin {i}").add(at.Transform()))
    scene.save(str(path))
    return str(path)


def failure(tmp_path, body):
    """Runs a scene whose script's update is ``body``; returns the error.
    (A folder each: a rewrite of the same size in the same second would
    get the old file's cached bytecode.)"""
    folder = tmp_path / f"run{len(list(tmp_path.iterdir()))}"
    folder.mkdir()
    path = level(folder, "import math\n\ndef update(entity, ctx):\n" + body + "\n")
    with pytest.raises(Exception) as info:
        at.run_scene(path, headless=True, max_frames=3)
    return info.value


@pytest.mark.parametrize(
    "body, error, hint",
    [
        ("    entity.transfrom.position = (0, 1, 0)", "AttributeError",
         "did you mean 'transform'?"),
        ("    entity.position", "AttributeError", "entity.transform.position"),
        ("    entity.transform.position[1] = 2", "TypeError", "set a whole new one"),
        ("    entity.transform.position.x += 1", "AttributeError", "set a whole new one"),
        ("    entity.transform.position = entity.transform.position + (0, 1, 0)",
         "ValueError", "one number at a time"),
        ("    entity.transform.position = (1, 2)", "ValueError", "exactly 3 numbers"),
        ("    entity.state['score'] += 1", "KeyError", "entity.state.get('score', default)"),
        ("    ctx.input.pressed('spcae')", "KeyError", "did you mean 'space'?"),
        ("    random.random()", "NameError", "add `import random`"),
        ("    ctx.scene.find('Coin 1').visibel", "AttributeError", "did you mean 'visible'?"),
        ("    ctx.scene.find('Nobody').visible = False", "AttributeError", "is None"),
    ],
)
def test_first_mistakes_get_a_hint(tmp_path, body, error, hint):
    exc = failure(tmp_path, body)
    text = script_error(exc)
    assert text is not None and text.startswith("error in update(Hero):")
    assert error in text
    assert "File \"hero.py\", line 4, in update" in text
    assert "site-packages" not in text and "scripting.py" not in text  # only the script's lines
    if hint is not None:
        assert "hint: " in text and hint in text, text
        assert any(hint in note for note in getattr(exc, "__notes__", [hint]))


def test_names_that_are_almost_right_are_suggested(tmp_path):
    text = script_error(failure(tmp_path, "    ctx.scene['Hreo']"))
    assert "KeyError: no entity named 'Hreo'; did you mean 'Hero'?" in text  # no quotes around it
    text = script_error(failure(tmp_path, "    ctx.scene['Coin']"))
    assert "there are 'Coin 1', 'Coin 2'" in text and "e.name.startswith('Coin')" in text
    text = script_error(failure(tmp_path, "    ctx.tiem"))
    assert "ctx has no 'tiem'; did you mean 'time'?" in text
    assert text.count("did you mean") == 1
    assert "FrameContext" not in text


def test_ctx_belongs_to_the_functions_oberon_calls(tmp_path):
    path = level(tmp_path, "def score():\n    return ctx.time.elapsed\n\n"
                           "def update(entity, ctx):\n    score()\n")
    with pytest.raises(NameError) as info:
        at.run_scene(path, headless=True, max_frames=3)
    assert "pass it on to your own functions" in script_error(info.value)


def test_a_hook_with_the_wrong_arguments_says_how_it_is_called(tmp_path):
    path = level(tmp_path, "def update(entity):\n    pass\n")
    with pytest.raises(TypeError) as info:
        at.run_scene(path, headless=True, max_frames=3)
    assert "write def update(entity, ctx):" in script_error(info.value)


def test_a_syntax_error_points_at_the_line(tmp_path):
    path = level(tmp_path, "def update(entity, ctx)\n    pass\n")
    with pytest.raises(SyntaxError) as info:
        at.run_scene(path, headless=True, max_frames=3)
    text = script_error(info.value)
    assert text.startswith("error loading hero.py:")
    assert "frozen" not in text and "line 1" in text and "expected ':'" in text


def test_a_misspelt_hook_is_reported_once_loaded(tmp_path, capsys):
    path = level(tmp_path, "def strat(entity, ctx):\n    pass\n\n"
                           "def Update(entity, ctx):\n    pass\n\n"
                           "def restart(entity, ctx):\n    pass\n")
    assert at.run_scene(path, headless=True, max_frames=3) == 3
    err = capsys.readouterr().err
    assert "strat() looks like a misspelling of start()" in err
    assert "Update() looks like a misspelling of update()" in err
    assert "restart" not in err  # a name of its own, not a typo


def test_misspelt_hooks_leave_real_names_alone():
    import types

    module = types.ModuleType("m")
    exec("def updated(e, c): pass\ndef stopwatch(e, c): pass\ndef udpate(e, c): pass\n"
         "def on_hits(e, c): pass\ndef star(e, c): pass\n", module.__dict__)
    assert api.misspelled_hooks(module) == [("udpate", "update"), ("star", "start")]
    exec("def start(e, c): pass\n", module.__dict__)
    assert api.misspelled_hooks(module) == [("udpate", "update")]  # start is there


def test_setting_what_entities_do_not_have_warns_once(tmp_path, capsys):
    path = level(tmp_path, "def update(entity, ctx):\n"
                           "    entity.positon = (1, 2, 3)\n"
                           "    entity.visible = True\n"
                           "    entity.score = 3\n")
    assert at.run_scene(path, headless=True, max_frames=5) == 5
    err = capsys.readouterr().err
    assert err.count("hero.py:2: entities have no 'positon'") == 1
    assert "entity.state['score']" in err
    assert "visible" not in err


def test_a_report_and_its_summary_carry_the_hint(tmp_path):
    path = level(tmp_path, "def update(entity, ctx):\n    entity.state['lives'] -= 1\n")
    report = run_report(path, frames=5)
    assert not report["ok"] and report["error"]["file"] == "hero.py"
    assert "entity.state.get('lives', default)" in report["error"]["hint"]
    assert "  hint: entity.state has no 'lives' yet" in summary(report)


def test_errors_reported_to_a_console_have_the_hint_too(tmp_path):
    """Oberon's Play (on_error="report"): msg, file, line, then the
    traceback lines, which end with the hint."""
    (tmp_path / "s.py").write_text("def update(entity, ctx):\n    entity.transform.position[0] = 1\n")
    errors = []

    class Backend(api.Backend):
        def error(self, report):
            errors.append(report)

    host = api.ScriptHost(Backend(), on_error="report")
    script = host.script(str(tmp_path / "s.py"))
    entity = api.Entity(host, 1)
    entity.name = "Box"
    host.call(script, "update", entity)
    (report,) = errors
    assert report["msg"] == "s.py: TypeError: 'tuple' object does not support item assignment (in update(Box))"
    assert report["line"] == 2
    assert report["traceback"].splitlines()[-1].startswith("hint: positions, rotations")
    assert "script_api" not in report["traceback"]


def test_errors_without_a_hint_have_none():
    assert api.explain(KeyError("x"), line="d['x']") is None
    assert api.explain(ZeroDivisionError("division by zero")) is None


@pytest.mark.parametrize(
    "body, hint",
    [
        ("    entity.attributes['v'] = (1, 2)", "this is 2 numbers"),
        ("    entity.attributes['v'] = {'a': 1}", "keep values like that in entity.state"),
        ("    entity.attributes.update(v=[1, 2])", "this is 2 numbers"),
    ],
)
def test_attributes_say_what_they_can_hold_on_the_line_that_sets_them(tmp_path, body, hint):
    exc = failure(tmp_path, body)
    text = script_error(exc)
    assert isinstance(exc, TypeError) and hint in str(exc)
    assert "hero.py\", line 4" in text and body.strip() in text


def test_attributes_hold_vectors_colours_and_plain_values():
    for value in (True, 3, 2.5, "red", (1, 2, 3), [0.1, 0.2, 0.3, 1.0]):
        assert api._attribute_value("v", value) is not None


def test_a_misspelt_attribute_name_is_suggested(tmp_path):
    folder = tmp_path / "run"
    folder.mkdir()
    path = level(folder, "def start(entity, ctx):\n    entity.attributes['speed'] = 3.0\n\n"
                         "def update(entity, ctx):\n    entity.attributes['spede']\n")
    with pytest.raises(KeyError) as info:
        at.run_scene(path, headless=True, max_frames=3)
    assert "hint: did you mean 'speed'?" in script_error(info.value)



def test_a_shipped_game_reports_a_script_error_the_same_way(tmp_path, monkeypatch, capsys):
    import json

    from automata import player

    level(tmp_path, "def update(entity, ctx):\n    entity.positon.x\n")
    (tmp_path / "game.json").write_text(json.dumps({"name": "Oops", "start_scene": "level.ron"}))
    monkeypatch.setenv("AUTOMATA_SAVE_DIR", str(tmp_path / "saves"))
    monkeypatch.setattr(api.sys, "path", list(api.sys.path))
    assert player.main([str(tmp_path), "--headless", "--frames", "3"]) == 1
    err = capsys.readouterr().err
    assert "error in update(Hero):" in err and "did you mean entity.transform.position?" in err
    assert "automata/" not in err  # no engine frames
