"""Tests for Crate Drop: a script spawning physics crates from prefabs.

    pytest examples/oberon/crate_drop/tests

The project rebuilds from ``build_level.py``. The tests check the committed
files match it, then run the scene headless: the Dropper spawns crates (and
gold ones, a prefab variant), each spawned crate runs its own script and
falls onto the floor, and the oldest go once there are too many.
"""

import os
import shutil

import automata as at
from automata.scripting import load_script

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")
build_level = load_script(os.path.join(GAME, "build_level.py"))


def test_the_committed_files_match_the_builder(tmp_path):
    build_level.write(str(tmp_path))
    for rel in ("level.ron", "prefabs/crate.prefab", "prefabs/gold_crate.prefab"):
        with open(os.path.join(GAME, rel), encoding="utf-8") as f:
            assert (tmp_path / rel).read_text(encoding="utf-8") == f.read(), f"run build_level.py ({rel})"


def test_the_gold_crate_is_a_variant_of_the_crate():
    at.set_asset_root(GAME)
    try:
        gold = at.Prefab.load(os.path.join(GAME, "prefabs", "gold_crate.prefab")).instantiate()
    finally:
        at.set_asset_root(None)
    assert gold.prefab == "prefabs/gold_crate.prefab"
    assert gold.attributes["value"] == 5 and gold.script == "scripts/crate.py"
    with open(os.path.join(GAME, "prefabs", "gold_crate.prefab"), encoding="utf-8") as f:
        assert 'path: "prefabs/crate.prefab"' in f.read()


def crates(ctx):
    return {e.name: e for e in ctx.scene if e.name and "Crate" in e.name}


def test_a_headless_run_drops_crates_that_land_and_score():
    seen = {}

    def after(ctx):
        if ctx.time.frame == 240:
            found = crates(ctx)
            seen["names"] = sorted(found)
            seen["dropper"] = dict(ctx.scene["Dropper"].attributes.items())
            seen["first"] = (found["Crate 1"].transform.position, found["Crate 1"].attributes.get("landed"))
            seen["gold"] = found["Gold Crate 5"].attributes["value"]

    # 4 s at 60 fps: a drop every 0.4 s, the first ones have landed.
    at.run_scene(LEVEL, headless=True, max_frames=240, update=after, fixed_delta=1 / 60)
    assert seen["dropper"]["dropped"] == 10
    assert "Crate 1" in seen["names"] and "Gold Crate 5" in seen["names"]
    position, landed = seen["first"]
    assert landed is True and 0.4 < position[1] < 0.6, "Crate 1 rests on the floor"
    assert seen["gold"] == 5
    # Crates 1-4 and the gold one (worth 5) have landed by now.
    assert seen["dropper"]["score"] >= 9


def test_the_oldest_crates_go_when_there_are_too_many(tmp_path):
    folder = tmp_path / "game"
    shutil.copytree(GAME, folder, ignore=shutil.ignore_patterns("tests", "__pycache__"))
    level = folder / "level.ron"
    text = level.read_text(encoding="utf-8")
    assert '"max_crates": Int(30)' in text
    level.write_text(text.replace('"max_crates": Int(30)', '"max_crates": Int(3)'), encoding="utf-8")
    seen = {}

    def after(ctx):
        if ctx.time.frame == 150:
            seen["names"] = sorted(crates(ctx))

    at.run_scene(str(folder / "level.ron"), headless=True, max_frames=150, update=after,
                 fixed_delta=1 / 60)
    # Six drops by 2.5 s; the last three are left.
    assert seen["names"] == ["Crate 4", "Crate 6", "Gold Crate 5"]
