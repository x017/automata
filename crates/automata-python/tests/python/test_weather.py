"""Weather from Python: the Environment's weather, `FogVolume`, `ctx.weather`
in a game's update and in behaviour scripts (`run_scene`)."""

import pytest

import automata as at
from automata import script_api as api


def test_environment_weather_presets_fields_and_copies():
    env = at.Environment()
    assert env.weather_preset == "clear"
    assert env.weather["rain"] == 0.0 and len(env.weather) == len(at.Environment.weather_fields())
    assert at.Environment.weather_presets() == [
        "clear", "rain", "storm", "snow", "sandstorm", "fog", "windy",
    ]
    storm = at.Environment(weather="storm")
    assert storm.weather_preset == "storm"
    assert storm.weather["rain"] == pytest.approx(1.0)
    assert storm.weather["lightning"] > 0.0
    wetter = storm.with_weather(wetness=0.4)
    assert wetter.weather_preset is None, "no longer exactly a preset"
    assert wetter.weather["wetness"] == pytest.approx(0.4)
    assert wetter.weather["rain"] == pytest.approx(1.0), "the rest is kept"
    custom = at.Environment(weather={"snow": 0.5, "haze_color": (1.0, 0.9, 0.8)})
    assert custom.weather["snow"] == pytest.approx(0.5)
    assert custom.weather["haze_color"] == pytest.approx((1.0, 0.9, 0.8))
    assert custom.with_weather("clear").weather_preset == "clear"
    with pytest.raises(ValueError, match="sandstorm"):
        at.Environment(weather="hail")
    with pytest.raises(ValueError, match="hail"):
        env.with_weather(hail=1.0)
    with pytest.raises(TypeError):
        at.Environment(weather=3)


def test_weather_and_fog_volumes_round_trip_through_scene_files():
    scene = (
        at.Scene()
        .add(at.Entity("Environment").add(at.Environment(weather="snow")))
        .add(
            at.Entity("Mist")
            .add(at.Transform(position=(0, 1, 0)))
            .add(at.FogVolume(size=(20, 3, 20), density=0.2, falloff=0.8))
        )
    )
    text = scene.to_ron()
    assert "snow_cover" in text and "fog_volume" in text
    back = at.Scene.from_ron(text)
    env = next(c for c in back.find("Environment").components() if isinstance(c, at.Environment))
    assert env.weather_preset == "snow"
    fog = next(c for c in back.find("Mist").components() if isinstance(c, at.FogVolume))
    assert fog.size == pytest.approx((20, 3, 20)) and fog.density == pytest.approx(0.2)
    assert fog.falloff == pytest.approx(0.8) and fog.enabled
    # Clear skies aren't written at all.
    assert "snow_cover" not in at.Scene().add(at.Entity("E").add(at.Environment())).to_ron()


def test_fog_volume_rejects_bad_sizes():
    with pytest.raises(ValueError):
        at.FogVolume(size=(0, 1, 1))
    with pytest.raises(ValueError):
        at.FogVolume(density=-1)
    assert "FogVolume" in repr(at.FogVolume())


def weather_game(update, frames, env=None):
    game = at.Game(headless=True, fixed_delta=1 / 60)
    scene = at.Scene().add(at.Entity("Cam").add(at.Camera3D(position=(0, 1, 10), target=(0, 0, 0))))
    if env is not None:
        scene.add(at.Entity("Environment").add(env))
    game.load_scene(scene)
    game.run(update, max_frames=frames)


def test_ctx_weather_fades_and_reports():
    seen = {}

    def update(ctx):
        w = ctx.weather
        f = ctx.time.frame
        if f == 1:
            seen["start"] = (w.preset, w.current["rain"], w.fading)
            w.set("rain", fade=0.5, wetness=0.2)
        elif f == 2:
            seen["fading"] = (w.preset, w.fading, w.fade_left, w.current["rain"], w.target["rain"])
        elif f == 50:
            seen["there"] = (w.fading, w.current["rain"], w.current["wetness"], w.current["gust"])
            w.set(wind=1.0)  # no preset: over the weather it's heading to
        elif f == 52:
            seen["windier"] = (w.target["wind"], w.target["rain"])
            w.clear(fade=0)
        elif f == 54:
            seen["clear"] = (w.preset, w.current["rain"])
        with pytest.raises(ValueError):
            w.set("hail")
        with pytest.raises(ValueError):
            w.set(fade=-1)

    weather_game(update, 55)
    assert seen["start"] == ("clear", 0.0, False)
    preset, fading, left, rain, target = seen["fading"]
    assert preset is None and fading and 0.4 < left < 0.5
    assert 0.0 < rain < 0.1 and target == pytest.approx(0.6)
    fading, rain, wet, gust = seen["there"]
    assert not fading and rain == pytest.approx(0.6) and wet == pytest.approx(0.2)
    assert 0.1 < gust < 2.0
    assert seen["windier"] == (pytest.approx(1.0), pytest.approx(0.6))
    assert seen["clear"] == ("clear", 0.0)


def test_storms_strike():
    seen = {}

    def update(ctx):
        seen["strikes"] = ctx.weather.strikes
        seen["flash"] = max(seen.get("flash", 0.0), ctx.weather.current["flash"])

    env = at.Environment(weather={"rain": 1.0, "lightning": 1.0})
    weather_game(update, 60 * 20, env)  # one strike every ~4 s on average
    assert seen["strikes"] >= 1 and seen["flash"] > 0.1, seen


# --- behaviour scripts (the shared script API) -------------------------------


class FakeBackend(api.Backend):
    """Plays the part of the engine: hands out a weather and keeps the
    requests."""

    def __init__(self):
        self.state = None
        self.reads = 0
        self.requests = []

    def error(self, report):
        raise AssertionError(report["traceback"])

    def weather_state(self):
        self.reads += 1
        return self.state

    def weather_request(self, op):
        self.requests.append(op)


WATCHER = """
def update(entity, ctx):
    w = ctx.weather
    entity.state['seen'] = (w.preset, w.current['rain'], w.fading, w.strikes)
    entity.state['again'] = w.target['rain']
    if ctx.time.frame == 1:
        w.set('storm', fade=10, haze_color=(1, 0, 0))
    if ctx.time.frame == 2:
        w.set(wind=0.5)
"""


def test_scripts_read_the_weather_and_ask_for_changes(tmp_path):
    script = tmp_path / "watcher.py"
    script.write_text(WATCHER)
    back = FakeBackend()
    host = api.ScriptHost(back, api.KeySource())
    rec = {"id": 1, "name": "Hero", "script": str(script)}
    host.frame([rec], delta=1 / 60, frame=1)
    hero = host.entities[1]
    assert hero.state["seen"] == ("clear", 0.0, False, 0)
    assert back.reads == 1, "read once a frame"
    assert back.requests == [["storm", 10.0, {"haze_color": [1.0, 0.0, 0.0]}]]
    cur = dict(api._clear_weather(), rain=0.1, flash=0.0, gust=1.0)
    back.state = {"cur": cur, "tgt": dict(api._clear_weather(), rain=1.0), "preset": "storm",
                  "fade": 9.0, "strikes": 2}
    host.frame([rec], delta=1 / 60, frame=2)
    assert hero.state["seen"] == ("storm", 0.1, True, 2)
    assert hero.state["again"] == 1.0
    assert back.requests[-1] == [None, 0.0, {"wind": 0.5}]
    w = host.ctx.weather
    with pytest.raises(ValueError, match="presets"):
        w.set("hail")
    with pytest.raises(ValueError, match="fields"):
        w.set(hail=1)
    with pytest.raises(ValueError, match="haze_color"):
        w.set(haze_color=(1, 0))
    assert "storm" in repr(w)
    assert api.Weather.presets()[0] == "clear" and "lightning" in api.Weather.fields()


def test_the_default_backend_says_weather_changes_need_the_engine():
    host = api.ScriptHost(api.Backend(), api.KeySource())
    assert host.ctx.weather.preset == "clear" and host.ctx.weather.current["rain"] == 0.0
    with pytest.raises(RuntimeError, match="engine"):
        host.ctx.weather.set("rain")


def test_script_api_lists_match_the_engine():
    assert list(api.WEATHER_PRESETS) == at.Environment.weather_presets()
    assert list(api.WEATHER_FIELDS) == at.Environment.weather_fields()
    clear, engine = api._clear_weather(), at.Environment().weather
    assert clear.pop("haze_color") == pytest.approx(engine.pop("haze_color"))
    assert clear == engine


DIRECTOR = """
def update(entity, ctx):
    if ctx.time.frame == 2:
        ctx.weather.set('snow', fade=0)
    entity.attributes['preset'] = ctx.weather.preset or ''
    entity.attributes['snow'] = ctx.weather.current['snow']
"""


def test_run_scene_gives_scripts_the_weather(tmp_path):
    (tmp_path / "director.py").write_text(DIRECTOR)
    director = at.Entity("Director").add(at.Transform())
    director.script = "director.py"
    scene = at.Scene().add(director).add(at.Entity("Environment").add(at.Environment(weather="fog")))
    at.set_asset_root(str(tmp_path))
    path = tmp_path / "level.ron"
    scene.save(str(path))
    seen = []

    def after(ctx):
        d = ctx.scene["Director"]
        seen.append((d.attributes.get("preset"), d.attributes.get("snow")))

    at.run_scene(str(path), headless=True, fixed_delta=1 / 60, max_frames=6, update=after)
    assert seen[0] == ("fog", 0.0)
    assert seen[-1] == ("snow", pytest.approx(0.7))


def test_weather_values_from_presets_dicts_and_fields():
    storm = at.Weather("storm")
    assert storm.preset == "storm" and storm.rain == pytest.approx(1.0)
    assert storm.haze_color == pytest.approx((0.32, 0.34, 0.38))
    squall = at.Weather("storm", lightning=0.2, haze=0.3)
    assert squall.preset is None and squall.lightning == pytest.approx(0.2)
    assert at.Weather().is_clear and at.Weather().preset == "clear"
    assert at.Weather({"rain": 0.4}).rain == pytest.approx(0.4)
    assert at.Weather(squall) == squall and at.Weather("storm") == storm
    # Immutable: replace makes a changed copy.
    calmer = squall.replace(wind=0.1)
    assert calmer.wind == pytest.approx(0.1) and squall.wind == pytest.approx(0.75)
    with pytest.raises(AttributeError):
        squall.rain = 0.0
    half = at.Weather().lerp(at.Weather("rain"), 0.5)
    assert half.rain == pytest.approx(0.3) and half.clouds == pytest.approx(0.375)
    d = storm.to_dict()
    assert d["lightning"] == pytest.approx(0.6) and set(d) == set(at.Weather.fields())
    assert at.Weather.presets() == at.Environment.weather_presets()
    assert at.Weather.fields() == at.Environment.weather_fields()
    assert repr(storm) == "Weather('storm')" or repr(storm) == 'Weather("storm")'
    assert "lightning=0.2" in repr(squall)
    with pytest.raises(ValueError, match="presets"):
        at.Weather("hail")
    with pytest.raises(ValueError):
        at.Weather(drizzle=1.0)
    with pytest.raises(AttributeError, match="fields"):
        _ = storm.drizzle
    # Taken wherever a weather is.
    env = at.Environment(weather=squall)
    assert env.weather["lightning"] == pytest.approx(0.2)
    assert at.Environment().with_weather(at.Weather("snow"), wind=0.5).weather["wind"] == pytest.approx(0.5)


def test_ctx_weather_takes_a_weather_value():
    seen = {}
    squall = at.Weather("storm", lightning=0.0, haze=0.1)

    def update(ctx):
        f = ctx.time.frame
        if f == 1:
            ctx.weather.set(squall)
        elif f == 3:
            seen["target"] = dict(ctx.weather.target)
            ctx.weather.set(at.Weather("rain"), fade=1.0, wind=1.0)
        elif f == 5:
            seen["again"] = (ctx.weather.target["wind"], ctx.weather.target["rain"])
        with pytest.raises(TypeError):
            ctx.weather.set(3)

    weather_game(update, 6)
    assert seen["target"]["haze"] == pytest.approx(0.1)
    assert seen["target"]["lightning"] == 0.0 and seen["target"]["rain"] == pytest.approx(1.0)
    assert seen["again"] == (pytest.approx(1.0), pytest.approx(0.6))


def test_oberon_scripts_send_a_weather_value_as_exact_fields(tmp_path):
    back = FakeBackend()
    host = api.ScriptHost(back, api.KeySource())
    host.ctx.weather.set(at.Weather("fog", haze=0.5), fade=3)
    preset, fade, fields = back.requests[-1]
    assert (preset, fade) == ("clear", 3.0)
    assert fields["haze"] == pytest.approx(0.5) and fields["fog_noise"] == pytest.approx(0.6)
    assert set(fields) == set(at.Weather.fields())
