"""Cutscenes from Python: the `Cutscene` file builder, the `CutscenePlayer`
and `Hidden` components, `ctx.cutscene` in a game's update and in
behaviour scripts, and the input a playing cutscene holds."""

import pytest

import automata as at
from automata import script_api as api


def intro():
    """A one-second cutscene: a shot, a fade in, a subtitle, an event and
    the Ghost appearing halfway."""
    return (
        at.Cutscene(1.0)
        .shot(0.0, eye=(0, 2, 5), target=(0, 0, 0), fov=50)
        .fade(0.0, (0, 0, 0, 1))
        .fade(0.4, (0, 0, 0, 0))
        .subtitle(0.2, "intro.hello", 0.5)
        .event(0.3, "boom")
        .show(0.5, "Ghost")
    )


def test_builder_samples_saves_and_loads(tmp_path):
    c = intro()
    assert c.length == 1.0 and c.duration == 1.0
    kinds = [k for k, _ in c.tracks]
    assert kinds == ["Camera", "Fade", "Subtitles", "Events", "Visibility"]
    assert c.entities == ["Ghost"]
    assert c.fade_at(0.0) == (0.0, 0.0, 0.0, 1.0)
    assert c.fade_at(0.2)[3] == pytest.approx(0.5)
    assert c.fade_at(0.5) is None
    assert c.subtitle_at(0.3) == "intro.hello"
    assert c.subtitle_at(0.8) is None
    assert c.problems() == []
    text = c.to_ron()
    assert text.startswith("// A cutscene") and "intro.hello" in text
    path = tmp_path / "cutscenes" / "intro.cutscene.ron"
    c.save(str(path))
    assert path.read_text() == text
    assert at.Cutscene.load(str(path)) == c
    # Length 0: up to the last item.
    assert at.Cutscene().event(2.5, "late").duration == pytest.approx(2.5)


def test_weather_cues_fade_and_round_trip(tmp_path):
    c = at.Cutscene().weather(1.0, "Storm", fade=4.0).weather(6.0, "clear")
    assert [k for k, _ in c.tracks] == ["Weather"]
    assert c.duration == pytest.approx(6.0)
    assert c.weather_at(0.5) == at.Weather().to_dict()
    half = c.weather_at(3.0)
    assert half["rain"] == pytest.approx(0.5) and half["lightning"] == pytest.approx(0.3)
    # From a rainy scene: 0.75 of the way to the storm, eased.
    assert c.weather_at(4.0, base="rain")["rain"] == pytest.approx(0.6 + 0.4 * 0.84375)
    assert c.weather_at(9.0)["rain"] == 0.0
    from_rain = c.weather_at(0.0, base=at.Weather("rain"))
    assert from_rain["rain"] == pytest.approx(0.6)
    assert at.Cutscene().weather_at(1.0) is None
    path = tmp_path / "squall.cutscene.ron"
    c.save(str(path))
    assert "preset: \"storm\"" in path.read_text()
    assert at.Cutscene.load(str(path)) == c
    assert c.problems() == []
    with pytest.raises(ValueError, match="preset"):
        at.Cutscene().weather(1.0, "hail")
    with pytest.raises(ValueError):
        at.Cutscene().weather(1.0, "rain", fade=-1)


def test_run_scene_plays_weather_cues(tmp_path):
    (tmp_path / "squall.cutscene.ron").write_text(
        at.Cutscene().weather(0.1, "snow", fade=0.0).to_ron()
    )
    scene = at.Scene().add(
        at.Entity("Director").add(at.CutscenePlayer("squall.cutscene.ron", play_on_start=True))
    )
    at.set_asset_root(str(tmp_path))
    scene.save(str(tmp_path / "level.ron"))
    seen = []
    at.run_scene(
        str(tmp_path / "level.ron"),
        headless=True,
        max_frames=20,
        fixed_delta=1 / 30,
        update=lambda ctx: seen.append(ctx.weather.preset),
    )
    assert seen[0] == "clear" and seen[-1] == "snow"


def test_builder_rejects_bad_input(tmp_path):
    with pytest.raises(ValueError, match="length"):
        at.Cutscene(-1.0)
    with pytest.raises(ValueError):
        at.Cutscene().event(-0.5, "early")
    with pytest.raises(ValueError):
        at.Cutscene().shot(0.0, ease="wobbly")
    with pytest.raises(ValueError, match=r"\.cutscene\.ron"):
        intro().save(str(tmp_path / "intro.ron"))
    with pytest.raises(OSError):
        at.Cutscene.load(str(tmp_path / "missing.cutscene.ron"))


def test_problems_name_reserved_event_names():
    problems = at.Cutscene(1.0).event(0.5, "finished").problems()
    assert len(problems) == 1 and "finished" in problems[0], problems


def test_components_round_trip_through_scene_files():
    scene = (
        at.Scene()
        .add(at.Entity("Director").add(at.CutscenePlayer("cutscenes/intro.cutscene.ron",
                                                         play_on_start=True, hold_input=False)))
        .add(at.Entity("Ghost").add(at.Transform()).add(at.Hidden()))
    )
    text = scene.to_ron()
    assert "hidden: true" in text and "play_on_start: true" in text
    back = at.Scene.from_ron(text)
    player = next(c for c in back.find("Director").components() if isinstance(c, at.CutscenePlayer))
    assert player.file == "cutscenes/intro.cutscene.ron"
    assert player.play_on_start and player.skippable and not player.hold_input
    assert any(isinstance(c, at.Hidden) for c in back.find("Ghost").components())


def cutscene_game(tmp_path, update, frames, play_on_start=True):
    at.set_asset_root(str(tmp_path))
    intro().save(str(tmp_path / "cutscenes" / "intro.cutscene.ron"))
    game = at.Game(headless=True, fixed_delta=1 / 60)
    scene = (
        at.Scene()
        .add(at.Entity("Director").add(at.CutscenePlayer("cutscenes/intro.cutscene.ron",
                                                         play_on_start=play_on_start)))
        .add(at.Entity("Ghost").add(at.Transform()).add(at.Hidden()))
        .add(at.Entity("Cam").add(at.Camera3D(position=(0, 1, 10), target=(0, 0, 0))))
    )
    game.load_scene(scene)
    game.run(update, max_frames=frames)


def test_a_cutscene_plays_on_start_and_reports_its_news(tmp_path):
    seen = {}

    def update(ctx):
        c = ctx.cutscene
        f = ctx.time.frame
        seen.setdefault("playing", []).append(c.playing)
        seen["news"] = [n[2] for n in c.news]
        if f == 13:  # 0.2 s in
            seen["mid"] = (c.path, c.time, c.length, c.holds_input, c.skippable,
                           c.fade, c.subtitle, ctx.scene["Ghost"].visible)
        if f == 40:
            seen["ghost"] = ctx.scene["Ghost"].visible

    cutscene_game(tmp_path, update, 70)
    path, time, length, hold, skippable, fade, sub, ghost = seen["mid"]
    assert path == "cutscenes/intro.cutscene.ron" and length == pytest.approx(1.0)
    assert time == pytest.approx(0.2, abs=0.02) and hold and skippable
    assert fade[3] == pytest.approx(0.5, abs=0.05) and sub == "intro.hello"
    assert not ghost, "hidden until 0.5 s"
    assert seen["ghost"], "the Visibility track showed it"
    assert seen["news"] == ["started", "boom", "finished"]
    assert seen["playing"][-1] is False and True in seen["playing"]


def test_letterbox_keys_and_inner_cutscenes_build_and_expand(tmp_path):
    inner = intro()
    inner.save(str(tmp_path / "cutscenes" / "intro.cutscene.ron"))
    outer = (
        at.Cutscene()
        .letterbox(0.0, 0.0)
        .letterbox(1.0, 1.0, ease="in_out_sine")
        .cutscene(2.0, "cutscenes/intro.cutscene.ron")
    )
    assert outer.tracks == [("Letterbox", ""), ("Cutscene", "cutscenes/intro.cutscene.ron")]
    assert outer.letterbox_at(0.5) == pytest.approx(0.5)
    assert outer.letterbox_at(3.0) == 1.0
    assert outer.problems() == []
    # Unexpanded, the inner one's items aren't there.
    assert outer.subtitle_at(2.3) is None
    full, problems = outer.expanded(tmp_path)
    assert problems == []
    assert full.duration == pytest.approx(3.0)
    assert full.subtitle_at(2.3) == "intro.hello"
    assert full.fade_at(2.2)[3] == pytest.approx(0.5)
    # Round trip, and the file holds only the track.
    path = tmp_path / "cutscenes" / "outer.cutscene.ron"
    outer.save(str(path))
    assert at.Cutscene.load(str(path)) == outer
    assert "Subtitles" not in path.read_text()
    # A missing file is a problem; so is one inside itself.
    _, problems = at.Cutscene().cutscene(0.0, "cutscenes/gone.cutscene.ron").expanded(tmp_path)
    assert "cutscene not found" in problems[0]
    me = at.Cutscene().cutscene(0.0, "cutscenes/me.cutscene.ron")
    me.save(str(tmp_path / "cutscenes" / "me.cutscene.ron"))
    _, problems = me.expanded(tmp_path)
    assert any("inside itself" in p for p in problems), problems
    with pytest.raises(ValueError):
        at.Cutscene().letterbox(0.0, 1.5)
    with pytest.raises(ValueError):
        at.Cutscene().cutscene(0.0, "anims/wave.clip.ron")


def test_letterbox_bars_crop_to_cinemascope():
    bar = api.letterbox_bar(1.0, 1920.0, 1080.0)
    assert (1080.0 - 2 * bar) * api.LETTERBOX_ASPECT == pytest.approx(1920.0, abs=0.01)
    assert api.letterbox_bar(0.5, 1920.0, 1080.0) == pytest.approx(bar / 2)
    assert api.letterbox_bar(1.0, 3000.0, 1000.0) == 0.0
    assert api.letterbox_bar(float("nan"), 1920.0, 1080.0) == 0.0


def test_an_inner_cutscene_plays_inside_and_the_bars_come_in(tmp_path):
    at.set_asset_root(str(tmp_path))
    intro().save(str(tmp_path / "cutscenes" / "intro.cutscene.ron"))
    (
        at.Cutscene()
        .event(0.1, "knock")
        .letterbox(0.0, 0.0)
        .letterbox(0.5, 1.0)
        .cutscene(0.5, "cutscenes/intro.cutscene.ron")
        .save(str(tmp_path / "cutscenes" / "outer.cutscene.ron"))
    )
    seen = {}

    def update(ctx):
        c = ctx.cutscene
        seen["news"] = [n[2] for n in c.news]
        if ctx.time.frame == 2:
            seen["length"] = c.length
        if ctx.time.frame == 25:  # 0.4 s in
            seen["early"] = (c.letterbox, ctx.scene["Ghost"].visible)
        if ctx.time.frame == 60:  # ~1 s in: the intro ~0.5 s in, its line up
            seen["late"] = (c.letterbox, c.subtitle)
        if ctx.time.frame == 80:  # past the intro's 0.5 s show key
            seen["ghost"] = ctx.scene["Ghost"].visible

    game = at.Game(headless=True, fixed_delta=1 / 60)
    game.load_scene(
        at.Scene()
        .add(at.Entity("Director").add(at.CutscenePlayer("cutscenes/outer.cutscene.ron",
                                                         play_on_start=True)))
        .add(at.Entity("Ghost").add(at.Transform()).add(at.Hidden()))
    )
    game.run(update, max_frames=110)
    assert seen["length"] == pytest.approx(1.5)
    assert seen["early"][0] == pytest.approx(0.8, abs=0.05) and not seen["early"][1]
    assert seen["late"] == (1.0, "intro.hello")
    assert seen["ghost"], "the intro's Visibility key showed it"
    assert seen["news"] == ["started", "knock", "boom", "finished"]


def test_scripts_play_skip_and_stop(tmp_path):
    seen = {}

    def update(ctx):
        c = ctx.cutscene
        f = ctx.time.frame
        if f == 2:
            assert not c.playing
            c.play("cutscenes/intro.cutscene.ron", skippable=False)
        elif f == 4:
            assert c.playing and not c.skippable
            c.skip()
        elif f == 6:
            seen["after_skip"] = (c.playing, ctx.scene["Ghost"].visible, [n[2] for n in c.news])
            c.play("cutscenes/intro.cutscene.ron", hold_input=False)
        elif f == 8:
            assert c.playing and not c.holds_input
            c.stop()
        elif f == 10:
            seen["after_stop"] = (c.playing, [n[2] for n in c.news][-1])
        with pytest.raises(ValueError):
            c.play("intro.webm")

    cutscene_game(tmp_path, update, 11, play_on_start=False)
    playing, ghost, news = seen["after_skip"]
    assert not playing and ghost, "skipping jumps to the end state"
    assert news == ["started", "skipped", "finished"], "events it skipped don't fire"
    assert seen["after_stop"] == (False, "stopped")


def test_hidden_entities_drop_out_of_raycasts_and_come_back(tmp_path):
    seen = []

    def update(ctx):
        wall = ctx.scene["Wall"]
        hit = ctx.physics.raycast((0, 1, 5), (0, 0, -1), 20.0)
        seen.append(hit is not None)
        if ctx.time.frame == 2:
            wall.visible = False
        elif ctx.time.frame == 4:
            wall.visible = True

    game = at.Game(headless=True, fixed_delta=1 / 60)
    game.load_scene(at.Scene().add(
        at.Entity("Wall").add(at.Transform(position=(0, 1, 0))).add(at.Collider3D.cuboid(4, 2, 0.4))))
    game.run(update, max_frames=6)
    assert seen[:2] == [True, True] and seen[3] is False and seen[-1] is True, seen


# --- behaviour scripts (the shared script API) -------------------------------


class FakeBackend(api.Backend):
    """Plays the part of the engine: hands out a cutscene state and keeps
    the requests."""

    def __init__(self):
        self.state = None
        self.requests = []

    def error(self, report):
        raise AssertionError(report["traceback"])

    def cutscene_state(self):
        return self.state

    def cutscene_request(self, op):
        self.requests.append(op)


WATCHER = """
def start(entity, ctx):
    entity.state['heard'] = []
    ctx.subscribe('cutscene:*', lambda m: entity.state['heard'].append((m.channel, m.data)))

def update(entity, ctx):
    entity.state['jump'] = ctx.input.pressed('space')
    entity.state['playing'] = ctx.cutscene.playing
    if ctx.time.frame == 1:
        ctx.cutscene.play('cutscenes/intro.cutscene.ron', hold_input=False)
    if ctx.time.frame == 3:
        ctx.cutscene.skip()
        entity.visible = False
"""


def test_scripts_hear_news_once_and_lose_the_input_while_held(tmp_path):
    script = tmp_path / "watcher.py"
    script.write_text(WATCHER)
    back = FakeBackend()
    keys = api.KeySource()
    host = api.ScriptHost(back, keys)
    rec = {"id": 1, "name": "Hero", "script": str(script)}
    keys.update(["space"])
    host.frame([rec], delta=1 / 60, frame=1, screen=(800, 600))
    hero = host.entities[1]
    assert back.requests == [["play", "cutscenes/intro.cutscene.ron", True, False]]
    assert hero.state["jump"] and not hero.state["playing"]
    news = [[1, "cutscenes/intro.cutscene.ron", "started"]]
    back.state = {"path": "cutscenes/intro.cutscene.ron", "time": 0.25, "length": 1.0,
                  "skippable": True, "hold": True, "fade": [0, 0, 0, 0.5], "sub": "Hello",
                  "news": news}
    out = host.frame([rec], delta=1 / 60, frame=2, screen=(800, 600))
    assert hero.state["playing"] and not hero.state["jump"], "the cutscene holds input"
    assert hero.state["heard"] == [("cutscene:started", "cutscenes/intro.cutscene.ron")]
    kinds = [item["k"] for item in out.hud]
    assert "rect" in kinds and "text" in kinds, out.hud
    assert any(item.get("text") == "Hello" for item in out.hud)
    assert host.ctx.input._src is keys, "the live source comes back after the frame"
    out = host.frame([rec], delta=1 / 60, frame=3, screen=(800, 600))
    assert back.requests[-1] == ["skip"]
    assert out.writes == [{"id": 1, "hid": True}]
    assert len(hero.state["heard"]) == 1, "news is delivered once"
    # Over: only news is left, and the input is back.
    back.state = {"news": news + [[2, "cutscenes/intro.cutscene.ron", "finished"]]}
    host.frame([dict(rec, hid=True)], delta=1 / 60, frame=4)
    assert not hero.state["playing"] and hero.state["jump"]
    assert hero.state["heard"][-1] == ("cutscene:finished", "cutscenes/intro.cutscene.ron")
    assert not hero.visible


def test_the_default_backend_says_cutscenes_need_the_engine():
    host = api.ScriptHost(api.Backend(), api.KeySource())
    assert not host.ctx.cutscene.playing and host.ctx.cutscene.time == 0.0
    with pytest.raises(RuntimeError, match="engine"):
        host.ctx.cutscene.play("cutscenes/intro.cutscene.ron")


GATE = """
def start(entity, ctx):
    ctx.subscribe('cutscene:boom', lambda m: entity.attributes.__setitem__('boom', ctx.time.frame))
    ctx.subscribe('cutscene:finished', lambda m: entity.attributes.__setitem__('done', ctx.time.frame))

def update(entity, ctx):
    if ctx.cutscene.playing:
        entity.attributes['held'] = not ctx.input.pressed('space') and entity.attributes.get('held', True)
"""


def test_run_scene_plays_cutscenes_for_scripts(tmp_path):
    (tmp_path / "gate.py").write_text(GATE)
    intro().save(str(tmp_path / "cutscenes" / "intro.cutscene.ron"))
    gate = at.Entity("Gate").add(at.Transform())
    gate.script = "gate.py"
    scene = (
        at.Scene()
        .add(gate)
        .add(at.Entity("Director").add(at.CutscenePlayer("cutscenes/intro.cutscene.ron",
                                                         play_on_start=True)))
        .add(at.Entity("Ghost").add(at.Transform()).add(at.Hidden()))
    )
    at.set_asset_root(str(tmp_path))
    path = tmp_path / "level.ron"
    scene.save(str(path))
    seen = {}

    def after(ctx):
        g = ctx.scene["Gate"]
        seen["boom"] = g.attributes.get("boom")
        seen["done"] = g.attributes.get("done")
        seen["ghost"] = ctx.scene["Ghost"].visible

    at.run_scene(str(path), headless=True, fixed_delta=1 / 60, max_frames=70, update=after)
    assert seen["boom"] is not None and seen["done"] is not None
    assert seen["boom"] < seen["done"]
    assert seen["ghost"]
