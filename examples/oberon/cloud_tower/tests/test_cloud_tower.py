"""Tests for Cloud Tower: one-way platforms, drop-through, Fast bodies,
locked rotation and Max Speed.

    pytest examples/oberon/cloud_tower/tests

The project rebuilds from ``build_level.py`` and ``build_art.py``; the
tests check the committed files match, then play the scene headless.
"""

import os
import shutil
from types import SimpleNamespace

import automata as at
from automata.scripting import load_script

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")
build_level = load_script(os.path.join(GAME, "build_level.py"))
build_art = load_script(os.path.join(GAME, "build_art.py"))
player_script = load_script(os.path.join(GAME, "scripts", "player.py"))


def test_the_committed_files_match_the_builders(tmp_path):
    build_level.write(str(tmp_path))
    for rel in ("level.ron", "prefabs/pellet.prefab", "prefabs/fast_pellet.prefab"):
        with open(os.path.join(GAME, rel), encoding="utf-8") as f:
            assert (tmp_path / rel).read_text(encoding="utf-8") == f.read(), f"run build_level.py ({rel})"
    build_art.main(str(tmp_path / "sprites"))
    for name in build_art.images():
        with open(os.path.join(GAME, "sprites", name), "rb") as f:
            assert (tmp_path / "sprites" / name).read_bytes() == f.read(), f"run build_art.py ({name})"


def part(entity, kind):
    return next(c for c in entity.components() if isinstance(c, kind))


def test_the_scene_uses_one_way_platforms_and_body_settings():
    scene = at.Scene.load(LEVEL)
    assert part(scene.find("Ledges"), at.Tilemap).one_way == [build_level.LEDGE]
    assert part(scene.find("Walls"), at.Tilemap).one_way == []
    clouds = [e for e in scene.entities() if e.name.startswith("Cloud")]
    assert len(clouds) == 3
    for cloud in clouds:
        assert part(cloud, at.Collider2D).one_way_direction == [0.0, 1.0]
    for name in ("Crate 1", "Crate 2"):
        body = part(scene.find(name), at.RigidBody)
        assert body.lock_rotation == "z" and body.max_speed == build_level.CRATE_MAX_SPEED
    assert part(scene.find("Gate"), at.RigidBody).body_type == "kinematic_position"
    plain = at.Prefab.load(os.path.join(GAME, "prefabs", "pellet.prefab"))
    fast = at.Prefab.load(os.path.join(GAME, "prefabs", "fast_pellet.prefab"))
    assert "fast=True" not in repr(part(plain.entities()[0], at.RigidBody))
    assert part(fast.entities()[0], at.RigidBody).fast


def test_a_headless_run_shows_fast_pellets_and_settled_crates():
    seen = {}

    def after(ctx):
        frame = ctx.time.frame
        if frame in (60, 120, 600):
            seen[frame] = {
                e.name: (e.transform.position, e.transform.rotation_euler)
                for e in ctx.scene
                if e.name.startswith("Crate")
            }
        if frame == 600:
            for name in ("Plain Hopper", "Fast Hopper"):
                seen[name] = dict(ctx.scene[name].attributes.items())
        # Where the first plain pellet and the gate were, for the failure
        # message. (Runs used to differ now and then, because the order the
        # physics bodies were made in changed from run to run; they repeat
        # exactly now.)
        pellet = ctx.scene.find("Plain Hopper Pellet 1")
        if pellet is not None and frame < 80:
            seen.setdefault("trace", []).append(
                (frame, round(pellet.transform.position[1], 3),
                 round(ctx.scene["Gate"].transform.position[0], 3),
                 ctx.physics2d.body_count()))

    at.run_scene(LEVEL, headless=True, max_frames=600, update=after, fixed_delta=1 / 60)
    plain, fast = seen["Plain Hopper"], seen["Fast Hopper"]
    assert plain["dropped"] >= 30 and fast["dropped"] >= 30
    # Plain pellets mostly skip through the moving gate; Fast ones never do.
    assert plain["passed"] > plain["dropped"] // 2, (plain, seen.get("trace"))
    assert fast["passed"] == 0, fast

    # Crate 1 hangs over a ledge's edge without tipping (locked rotation).
    (x, y, _), (_, _, turn) = seen[600]["Crate 1"]
    assert abs(x - 10.9) < 0.01 and abs(y - 19.475) < 0.02 and abs(turn) < 1e-3
    # Crate 2 falls no faster than its Max Speed, then rests on the floor.
    y60, y120 = seen[60]["Crate 2"][0][1], seen[120]["Crate 2"][0][1]
    assert 3.8 < y60 - y120 < 4.3, (y60, y120)
    assert abs(seen[600]["Crate 2"][0][1] - 1.475) < 0.02


PILOT = '''
"""A test pilot: up through a plank, a rest on it, then down through it."""

def update(entity, ctx):
    s = entity.state
    s["t"] = s.get("t", 0) + 1
    t = s["t"]
    if t == 2:
        entity.transform.position = (3.5, 7.6, 0.0)   # under the planks at y 9
    if t == 3:
        s["vy"] = 13.5
    vy = s.get("vy", 0.0)
    if t >= 3:
        vy = -2.0 if entity.grounded and vy <= 0 else max(vy - 28.0 * ctx.time.delta, -18.0)
    s["vy"] = vy
    entity.character_velocity = (0.0, vy if t >= 3 else 0.0, 0.0)
    if t == 90:
        entity.drop_through(0.25)
        s["vy"] = -2.0
    entity.attributes["y"] = entity.transform.position[1]
    entity.attributes["grounded"] = entity.grounded
'''


def test_the_player_jumps_up_through_planks_and_drops_back_down(tmp_path):
    game = tmp_path / "game"
    shutil.copytree(GAME, game, ignore=shutil.ignore_patterns("tests", "__pycache__", "build"))
    (game / "scripts" / "player.py").write_text(PILOT)
    heights = {}

    def after(ctx):
        a = ctx.scene["Player"].attributes
        if "y" in a:
            heights[ctx.time.frame] = (a["y"], a["grounded"])

    at.run_scene(str(game / "level.ron"), headless=True, max_frames=170, update=after,
                 fixed_delta=1 / 60)
    top = max(y for y, _ in heights.values())
    assert top > 10.6, f"rose up through the planks: {top}"
    y, grounded = heights[85]
    assert grounded and 10.4 < y < 10.6, f"standing on the planks: {y}"
    y, grounded = heights[169]
    assert grounded and 1.4 < y < 1.6, f"dropped through to the floor: {y}"


class Keys:
    def __init__(self, down=(), just=()):
        self.down, self.just = set(down), set(just)

    def axis(self, neg, pos):
        return float(pos in self.down) - float(neg in self.down)

    def pressed(self, k):
        return k in self.down

    def just_pressed(self, k):
        return k in self.just


class Player(SimpleNamespace):
    def drop_through(self, seconds=0.3):
        self.dropped = seconds


def test_down_on_the_ground_drops_through_and_jump_still_jumps():
    hud = SimpleNamespace(text=lambda *a, **k: None)

    def frame(entity, keys):
        ctx = SimpleNamespace(input=keys, time=SimpleNamespace(delta=1 / 60), hud=hud)
        player_script.update(entity, ctx)

    e = Player(state={}, attributes={}, grounded=True, sprite=None, dropped=None,
               character_velocity=(0, 0, 0), transform=SimpleNamespace(position=(3.0, 10.5, 0.0)))
    player_script.start(e, None)
    frame(e, Keys())
    assert e.dropped is None and e.character_velocity[1] == -2.0
    frame(e, Keys(down={"s"}, just={"s"}))
    assert e.dropped == player_script.DROP_SECONDS and e.attributes["drops"] == 1
    assert e.character_velocity[1] < 0, "falls, no jump off a drop"
    e.grounded, e.dropped = True, None
    frame(e, Keys(down={"space"}, just={"space"}))
    assert e.dropped is None and e.character_velocity[1] > 10.0
