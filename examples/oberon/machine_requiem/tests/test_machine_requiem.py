"""Tests for Machine Requiem: the arena, the machines, the boss.

    pytest examples/oberon/machine_requiem/tests

The level rebuilds from ``build_level.py``; the tests check the committed
file matches, then play the scene headless with scripted input (the
engine's own ``run_report``), so the blade's hit volume, the shots
(engine projectiles), waves, the pause and the boss are exercised for
real.
"""

import os
import re
import shutil
import subprocess
import sys

import automata as at
from automata.headless import run_report

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")


def test_the_committed_level_matches_its_builder(tmp_path):
    build = os.path.join(GAME, "build_level.py")
    subprocess.run([sys.executable, build, str(tmp_path)], check=True,
                   capture_output=True)
    with open(LEVEL, encoding="utf-8") as f:
        assert (tmp_path / "level.ron").read_text(encoding="utf-8") == f.read(), \
            "run build_level.py"


def test_every_prefab_loads():
    prefabs = os.path.join(GAME, "prefabs")
    names = sorted(os.listdir(prefabs))
    assert names, "no prefabs"
    for name in names:
        prefab = at.Prefab.load(os.path.join(prefabs, name))
        assert prefab.entities(), name


#: Extras that exist under `run_scene` but not in Oberon's Play mode or an
#: exported game. A script using one plays in CI and breaks on the player's
#: machine (the bug this catches: ctx.physics.velocity in Play).
RUN_SCENE_ONLY = (
    "ctx.physics.velocity", "ctx.physics.set_velocity",
    "ctx.physics.apply_impulse", "ctx.physics.apply_force",
    "ctx.physics.set_gravity", "ctx.events", "ctx.resources", "ctx.raw",
)


def test_scripts_stick_to_what_play_mode_has():
    scripts = os.path.join(GAME, "scripts")
    for name in sorted(os.listdir(scripts)):
        if not name.endswith(".py"):
            continue
        with open(os.path.join(scripts, name), encoding="utf-8") as f:
            text = f.read()
        for extra in RUN_SCENE_ONLY:
            assert extra not in text, (
                f"{name} uses {extra}, which Oberon's Play mode and exported "
                "games don't have")


def test_the_first_wave_spawns_and_machines_chase_the_player():
    closest = {"value": 99.0}
    seen = {"machines": 0}

    def watch(ctx):
        player = ctx.scene.find("Player")
        if player is None:
            return
        px, py, pz = player.transform.position
        for other in ctx.scene:
            if other.attributes.get("kind") not in ("stubby", "gunner"):
                continue
            seen["machines"] += 1
            x, y, z = other.transform.position
            d = ((x - px) ** 2 + (y - py) ** 2 + (z - pz) ** 2) ** 0.5
            closest["value"] = min(closest["value"], d)

    at.run_scene(LEVEL, headless=True, max_frames=480, update=watch,
                 fixed_delta=1 / 60)
    assert seen["machines"] > 0, "no machine spawned"
    assert closest["value"] < 4.0, f"machines stayed back: {closest['value']:.1f} m"


def swing(stop, pod=True):
    events = [{"frame": 5, "hold": "w", "frames": min(stop, 400)}]
    for frame in range(20, stop, 12):
        events.append({"frame": frame, "tap": "mouse_left"})
    if pod:
        for frame in range(25, stop, 18):
            events.append({"frame": frame, "tap": "e"})
    return events


def boss_only(tmp_path):
    """A copy of the game whose only wave is the Garden Engine."""
    game = tmp_path / "game"
    shutil.copytree(GAME, game, ignore=shutil.ignore_patterns("tests", "__pycache__"))
    rules = game / "scripts" / "rules.py"
    source = rules.read_text(encoding="utf-8")
    source = re.sub(r"WAVES = \[.*?\n\]", 'WAVES = [\n    [("boss", 1)],\n]',
                    source, count=1, flags=re.S)
    rules.write_text(source, encoding="utf-8")
    return str(game / "level.ron")


def test_combat_kills_machines_and_scores():
    report = run_report(LEVEL, frames=1800, input=swing(1800))
    assert report["ok"], report["error"]
    rules = report["entities"]["Rules"]
    assert rules["attributes"]["score"] > 0, "nothing was killed"
    assert "health" in report["entities"]["Player"]["attributes"]


def test_the_blade_alone_cuts_machines_down():
    # No pod: every kill here is the Blade's hit volume, riding Echo's
    # sword bone and switched on by the slash's animation events.
    report = run_report(LEVEL, frames=900, input=swing(900, pod=False))
    assert report["ok"], report["error"]
    assert report["entities"]["Rules"]["attributes"]["score"] > 0, "the blade hit nothing"


def test_the_boss_takes_damage(tmp_path):
    report = run_report(boss_only(tmp_path), frames=3600, input=swing(3600))
    assert report["ok"], report["error"]
    boss = report["entities"].get("Garden Engine")
    if boss is not None:  # gone means the fight was already won
        assert boss["attributes"]["health"] < boss["attributes"]["max_health"], \
            "the boss was never hit"


def test_the_garden_engine_is_a_fair_fight(tmp_path):
    # Standing still in front of the boss for ten seconds hurts (its shots
    # are engine projectiles that strike Echo) but doesn't kill: its aimed
    # volleys are fans, not five shots down one line.
    report = run_report(boss_only(tmp_path), frames=600, input=[])
    assert report["ok"], report["error"]
    health = report["entities"]["Player"]["attributes"]["health"]
    assert 40 <= health < 100, health


def test_esc_pauses_the_world():
    taps = [(300, "down", "escape", 0.0, 0.0), (302, "up", "escape", 0.0, 0.0),
            (420, "down", "escape", 0.0, 0.0), (422, "up", "escape", 0.0, 0.0)]
    seen = {}

    def watch(ctx):
        if ctx.time.frame in (320, 400, 480):
            seen[ctx.time.frame] = sorted(
                tuple(round(c, 4) for c in e.transform.position)
                for e in ctx.scene if e.attributes.get("kind") is not None)

    def before(game):
        game.headless_script(input=taps)

    at.run_scene(LEVEL, headless=True, max_frames=490, fixed_delta=1 / 60,
                 before_run=before, update=watch)
    assert seen[320], "no machines to watch"
    assert seen[320] == seen[400], "machines moved while paused"
    assert seen[480] != seen[400], "machines stayed frozen after Esc again"


def test_shots_are_engine_projectiles():
    # The engine flies, sweeps and pools them; bullet.py only says what a
    # hit means. They fly on the attack layers, so a machine's shot can't
    # strike a machine and the pod's can't strike Echo.
    for name, layer, target in (("enemy_bullet", "EnemyHits", "Player"),
                                ("pod_bullet", "PlayerHits", "Enemies")):
        text = open(os.path.join(GAME, "prefabs", f"{name}.prefab"), encoding="utf-8").read()
        assert "projectile: Some(" in text, name
        assert f'layer: "{layer}"' in text and f'"{target}"' in text, name
    scripts = os.path.join(GAME, "scripts")
    for script in os.listdir(scripts):
        if script.endswith(".py"):
            with open(os.path.join(scripts, script), encoding="utf-8") as f:
                text = f.read()
            assert not re.search(r"scene\.spawn\([^)]*bullet", text), (
                f"{script} spawns a bullet entity; fire it with ctx.projectiles")
