#!/usr/bin/env python3
"""Writes Storm Island: a storm rolling over the Island example.

    python examples/oberon/storm_island/build_level.py   # then open it in Oberon
    cargo run -p oberon --release examples/oberon/storm_island/level.ron

The level is ``examples/oberon/island`` (terrain, sea, meadow, a player on
the beach) with a lamp post on the beach, mist over the cove, and a
**Weather Director** whose Cutscene Player plays
``cutscenes/storm.cutscene.ron`` when the game starts. The cutscene has no
camera track and doesn't hold the input, so you walk about while the
weather turns:

* 0 s, **windy**: the wind gets up and the meadow starts to toss;
* 10 s, **rain**: cloud rolls in over ten seconds, the light dims and the
  rain starts; the lamp comes on;
* 22 s, **storm**: heavy rain, gusts, fog banks, and lightning with thunder
  rolling in after each flash (further strikes are fainter and later);
* 48 s, **rain** again, then 60 s **clear** over fourteen seconds;
* from 62 s a keyframe clip on the Environment's ``weather.wetness`` dries
  the ground slowly after the rain has gone, and the lamp goes off.

Every change is a Weather track cue (a preset and a fade), so scrubbing the
Timeline in Oberon shows the sky at that moment without pressing Play.
"""

import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))
ISLAND = os.path.join(HERE, "..", "island", "level.ron")
STORM = os.path.join("cutscenes", "storm.cutscene.ron")

POST = (0.18, 0.16, 0.15, 1.0)
GLASS = (1.0, 0.86, 0.6, 1.0)
LAMP = (3.0, 2.2, 18.0)  # on the beach, beside where the player starts


def lamp_clip():
    """The lamp comes on as the rain sets in and goes off once it clears."""
    return (
        at.Clip(looping=False)
        .key("point_light.intensity", 0.0, 0.0)
        .key("point_light.intensity", 12.0, 0.0, ease="in_out_sine")
        .key("point_light.intensity", 24.0, 6.0)
        .key("point_light.intensity", 62.0, 6.0, ease="in_out_sine")
        .key("point_light.intensity", 72.0, 0.0)
    )


def drying_clip():
    """After the rain has gone the ground stays wet a while, then dries."""
    return (
        at.Clip(looping=False)
        .key("weather.wetness", 0.0, 0.8, ease="out_quad")
        .key("weather.wetness", 30.0, 0.0)
    )


def storm():
    """The storm: weather cues, the lamp's light and the ground drying."""
    return (
        at.Cutscene()
        .weather(0.0, "windy", fade=6.0)
        .weather(10.0, "rain", fade=10.0)
        .weather(22.0, "storm", fade=8.0)
        .weather(48.0, "rain", fade=8.0)
        .weather(60.0, "clear", fade=14.0)
        .keyframes(lamp_clip(), entity="Lamp")
        .keyframes(drying_clip(), entity="Environment", start=62.0)
    )


def build():
    scene = at.Scene.load(ISLAND)
    director = at.Entity("Weather Director").add(
        at.CutscenePlayer(STORM.replace(os.sep, "/"), play_on_start=True, skippable=False)
    )
    director.script = "scripts/storm_log.py"
    scene.add(director)
    x, y, z = LAMP
    scene.add(
        at.Entity("Lamp Post")
        .add(at.Transform(position=(x, y + 1.25, z), scale=(0.14, 2.7, 0.14)))
        .add(at.MeshRenderer.cube(size=1.0, color=POST, roughness=0.6, metallic=0.8))
    )
    scene.add(
        at.Entity("Lamp")
        .add(at.Transform(position=(x, y + 2.75, z)))
        .add(at.MeshRenderer.sphere(size=0.36, color=GLASS, emissive=(1.0, 0.75, 0.4)))
        .add(at.PointLight(color=(1.0, 0.78, 0.5), intensity=0.0, range=14.0, radius=0.15))
    )
    # Mist lying over the cove below the beach.
    scene.add(
        at.Entity("Cove Mist")
        .add(at.Transform(position=(0.0, 2.0, 32.0)))
        .add(at.FogVolume(size=(44.0, 3.0, 18.0), density=0.08, falloff=0.7))
    )
    return scene


if __name__ == "__main__":
    storm().save(os.path.join(HERE, STORM))
    path = os.path.join(HERE, "level.ron")
    build().save(path)
    print(f"wrote {path}")
