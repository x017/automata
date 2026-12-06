"""Tests for Storm Island (a cutscene's Weather track turning the weather).

    pytest examples/oberon/storm_island/tests
"""

import os

import pytest

import automata as at
from automata.scripting import load_script

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")
STORM = os.path.join(GAME, "cutscenes", "storm.cutscene.ron")
build_level = load_script(os.path.join(GAME, "build_level.py"))


def test_saved_files_match_the_build_script():
    with open(LEVEL, encoding="utf-8") as f:
        assert f.read().strip() == build_level.build().to_ron().strip()
    assert at.Cutscene.load(STORM) == build_level.storm()


def test_the_storm_rolls_in_and_clears():
    storm = at.Cutscene.load(STORM)
    assert storm.problems() == []
    assert [k for k, _ in storm.tracks] == ["Weather", "Keyframes", "Keyframes"]
    base = at.Environment().weather
    calm = storm.weather_at(0.0, base=base)
    assert calm["rain"] == 0.0
    assert storm.weather_at(8.0)["wind"] == pytest.approx(at.Weather("windy").wind)
    worst = storm.weather_at(40.0)
    assert worst == at.Weather("storm").to_dict()
    passing = storm.weather_at(52.0)
    assert 0.6 < passing["rain"] < 1.0 and passing["lightning"] < 0.6
    after = storm.weather_at(80.0)
    assert after["rain"] == 0.0 and after["lightning"] == 0.0
    # The Timeline shows the same weather as Play at every moment.
    for t in (5.0, 15.0, 26.0, 55.0, 66.0):
        assert storm.weather_at(t) != storm.weather_at(t + 2.0)


def test_the_cove_has_mist_and_the_beach_a_lamp():
    scene = at.Scene.load(LEVEL)
    found = {e.name: e for e in scene.entities()}
    assert {"Island", "Sea", "Environment", "Player", "Lamp", "Lamp Post",
            "Weather Director", "Cove Mist"} <= set(found)
    (lamp,) = [c for c in found["Lamp"].components() if isinstance(c, at.PointLight)]
    assert lamp.intensity == 0.0, "off until the rain comes"
    (mist,) = [c for c in found["Cove Mist"].components() if isinstance(c, at.FogVolume)]
    assert mist.density > 0


def test_the_lamp_burns_through_the_rain_and_the_ground_dries():
    lamp = build_level.lamp_clip()
    assert lamp.sample("point_light.intensity", 5.0) == 0.0
    assert lamp.sample("point_light.intensity", 30.0) == pytest.approx(6.0)
    assert lamp.sample("point_light.intensity", 80.0) == 0.0
    dry = build_level.drying_clip()
    assert dry.problems() == [] and dry.sample("weather.wetness", 0.0) == pytest.approx(0.8)
    assert 0.0 < dry.sample("weather.wetness", 10.0) < 0.8
    assert dry.sample("weather.wetness", 30.0) == 0.0


def test_playing_the_level_brings_the_storm():
    log = {}

    def after(ctx):
        log.update(ctx.scene["Weather Director"].attributes)

    # 30 s at 30 fps: the windy spell, the rain, and into the storm.
    frames = at.run_scene(LEVEL, headless=True, max_frames=900, update=after,
                          fixed_delta=1 / 30)
    assert frames == 900
    assert log["most_wind"] >= at.Weather("rain").wind
    assert log["most_rain"] > 0.6, "the storm is coming in"
    assert log["heading_to"] == "storm"
