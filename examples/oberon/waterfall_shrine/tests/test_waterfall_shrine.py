"""Tests for the Waterfall Shrine scene (a waterfall, a brazier and a spell).

    pytest examples/oberon/waterfall_shrine/tests
"""

import os

import automata as at
from automata.scripting import load_script

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")
build_level = load_script(os.path.join(GAME, "build_level.py"))


def emitters(scene):
    return {
        e.name: c
        for e in scene.entities()
        for c in e.components()
        if isinstance(c, at.ParticleEmitter)
    }


def test_saved_files_match_the_build_script():
    with open(LEVEL, encoding="utf-8") as f:
        assert f.read().strip() == build_level.build().to_ron().strip()
    flare = at.ParticleEmitter.load(os.path.join(GAME, build_level.FLARE))
    assert flare == build_level.flare()


def test_the_waterfall_is_big_enough_for_the_gpu():
    found = emitters(at.Scene.load(LEVEL))
    assert set(found) == {"Waterfall", "Mist", "Spray", "Brazier Fire", "Ward"}
    falls = found["Waterfall"]
    assert falls == at.ParticleEmitter.preset("waterfall")
    # Auto, with thousands of particles: Auto picks the GPU for it.
    assert falls.simulation == "auto" and falls.max_particles >= 2048
    assert 0 < falls.lod_distance < falls.cull_distance
    # Nothing it does needs the CPU (no collisions, trails, lights, ...).
    assert falls.collision == "none" and not falls.sub_emitters and falls.lights == 0
    # The small effects stay on the CPU.
    for name in ("Mist", "Spray", "Brazier Fire", "Ward"):
        assert found[name].max_particles < 2048, name
    assert found["Spray"].rate > 0 and not found["Spray"].one_shot
    assert found["Ward"].sprite == "star" and found["Ward"].blend == "additive"


def test_the_ward_casts_flares_from_its_effect_file():
    casts = []
    counts = []

    def after(ctx):
        casts.append(ctx.scene["Ward"].attributes.get("casts", 0))
        counts.append(ctx.scene.entity_count)

    frames = at.run_scene(LEVEL, headless=True, max_frames=300, update=after,
                          fixed_delta=1 / 60)
    assert frames == 300
    assert casts[-1] >= 1, "a flare in five seconds"
    # Each flare is a one-off effect that comes and goes.
    assert max(counts) > min(counts), counts
