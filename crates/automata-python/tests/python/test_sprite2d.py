"""2D from Python: ``at.Sprite`` (clips), ``at.Tilemap`` (auto-tiles,
physics), ``at.CameraFollow2D`` and ``entity.sprite`` in ``run_scene``,
plus the shared script API's bookkeeping."""

import pytest

import automata as at
from automata import script_api as api

LEGEND = {"#": -1, "B": 3}


def hero(script=None):
    e = (
        at.Entity("Player")
        .add(at.Transform(position=(1.5, 3.0, 0.0)))
        .add(
            at.Sprite(
                "hero.png",
                columns=4,
                rows=2,
                clips=[at.SpriteClip("idle", 0, 1, fps=4), at.SpriteClip("run", 4, 7, fps=12)],
                play="idle",
            )
        )
        .add(at.RigidBody.kinematic_position())
        .add(at.Collider2D.cuboid(0.8, 0.9))
        .add(at.CharacterController())
        .add(at.CharacterVelocity((0.0, -5.0, 0.0)))
    )
    e.script = script
    return e


def level(script=None):
    ground = at.Tilemap.from_rows(
        ["..............................",
         "..........BB..................",
         "##############################"],
        legend=LEGEND, tileset="tiles.png", columns=8, rows=4,
        autotiles=[at.AutoTile("Ground", first=16)],
    )
    return (
        at.Scene()
        .add(at.Entity("Level").add(at.Transform()).add(ground))
        .add(hero(script))
        .add(
            at.Entity("Camera")
            .add(at.Transform())
            .add(at.Camera2D(half_height=5.0))
            .add(at.CameraFollow2D("Player", offset=(0.0, 0.0), smoothing=0.0, dead_zone=(0.0, 0.0)))
        )
    )


def test_sprites_and_clips_check_their_values():
    clip = at.SpriteClip("run", 4, 7, fps=12)
    assert (clip.name, clip.first, clip.last, clip.fps, clip.looping) == ("run", 4, 7, 12.0, True)
    assert at.SpriteClip("hit", 3).last == 3
    with pytest.raises(ValueError):
        at.SpriteClip("bad", 5, 2)
    s = at.Sprite("a.png", size=(2, 1), columns=4, rows=2, clips=[clip], play="run", layer=2)
    assert s.size == (2.0, 1.0) and s.layer == 2 and s.clips == [clip] and s.play == "run"
    assert "Sprite(\"a.png\"" in repr(s)
    with pytest.raises(ValueError):
        at.Sprite(play="walk")  # no such clip
    with pytest.raises(ValueError):
        at.Sprite(size=(0, 1))


def test_tilemaps_paint_and_pick_auto_tiles():
    m = at.Tilemap.from_rows(["#.", "##"], legend={"#": -1}, autotiles=[at.AutoTile("G", 16)])
    assert (m.width, m.height, m.filled) == (2, 2, 3)
    # Bottom-left has a neighbour above (1) and right (2).
    assert m.tile_at(0, 0) == 16 + 3
    assert m.tile_at(1, 1) is None
    m2 = m.set(1, 1, 5)
    assert m.get(1, 1) == 0 and m2.get(1, 1) == 5 and m2.tile_at(1, 1) == 4
    assert m2.fill((0, 0), (1, 1), 0).filled == 0
    assert m.resize(3, 1).get(2, 0) == 0
    assert m.cell_at(1.5, 0.2) == (1, 0)


def test_tiles_flip_and_turn_and_regions_copy_and_stamp():
    m = at.Tilemap(4, 3).set(1, 0, 5, flip_x=True, rotate=True)
    # A turned tile reads as its tile; orientation_at says how it lies.
    assert m.get(1, 0) == 5 and m.tile_at(1, 0) == 4
    assert m.orientation_at(1, 0) == (True, False, True)
    assert m.orientation_at(0, 0) == (False, False, False)
    m = m.fill((0, 1), (1, 1), 2, flip_y=True)
    assert m.orientation_at(1, 1) == (False, True, False)
    rows = m.region((0, 0), (1, 1))
    assert len(rows) == 2 and len(rows[0]) == 2
    # Stamped elsewhere, the cells keep their turn (0 leaves a cell be).
    s = m.stamp((2, 1), rows)
    assert s.get(3, 1) == 5 and s.orientation_at(3, 1) == (True, False, True)
    assert s.get(2, 2) == 2 and s.orientation_at(2, 2) == (False, True, False)
    assert s.filled == m.filled + 3
    # A rotated tile saves readably and loads back the same.
    text = at.Scene().add(at.Entity("Map").add(at.Transform()).add(s)).to_ron()
    assert "5xr" in text
    loaded = at.Scene.from_ron(text)
    maps = [c for e in loaded.entities() for c in e.components() if isinstance(c, at.Tilemap)]
    assert maps[0].orientation_at(3, 1) == (True, False, True)


def test_2d_components_are_saved_and_loaded():
    text = level().to_ron()
    for key in ("sprite:", "tilemap:", "camera_follow_2d:", 'cells:'):
        assert key in text
    loaded = at.Scene.from_ron(text)
    comps = [c for e in loaded.entities() for c in e.components()]
    maps = [c for c in comps if isinstance(c, at.Tilemap)]
    assert len(maps) == 1 and maps[0].filled == 32 and maps[0].autotiles[0].first == 16
    sprites = [c for c in comps if isinstance(c, at.Sprite)]
    assert [c.name for c in sprites[0].clips] == ["idle", "run"]
    follows = [c for c in comps if isinstance(c, at.CameraFollow2D)]
    assert follows[0].target == "Player" and follows[0].bounds is None


def test_rule_tiles_match_patterns_vary_animate_and_round_trip(tmp_path):
    masks = at.TileRules.blob47_masks()
    assert len(masks) == 47 and masks[0] == 0 and masks[-1] == 255
    assert all(isinstance(m, int) for m in masks)
    blob = at.TileRules.blob47("Rock", first=8)
    assert len(blob.rules) == 47 and blob.tiles() == list(range(8, 55))
    # Neighbours in pattern order: top row, middle left/right, bottom row.
    alone = [False] * 8
    assert blob.resolve(alone)[0] == 8
    assert blob.resolve([True] * 8)[0] == 8 + 46
    edge = at.TileRule(["?.?", "?*?", "???"], [3], turns=True)
    rules = at.TileRules("Edge", [edge], fallback=7)
    # Nothing to the right matches the rule turned a quarter clockwise.
    right_open = [True] * 8
    right_open[4] = False
    tile, flip_x, flip_y, turned = rules.resolve(right_open)
    assert tile == 3 and (flip_x or flip_y or turned), "drawn turned"
    assert rules.resolve([True] * 8)[0] == 7, "no match: the fallback"
    grass = at.TileRules.random("Grass", [1, 2], [3.0, 1.0])
    picks = [grass.resolve(alone, at=(x, 0))[0] for x in range(200)]
    assert set(picks) == {1, 2} and picks.count(1) > picks.count(2)
    water = at.TileRules.animated("Water", [4, 5, 6], fps=3.0)
    assert [water.resolve(alone, time=(t + 0.5) / 3)[0] for t in range(4)] == [4, 5, 6, 4]
    path = tmp_path / "rock.rules.ron"
    blob.save(str(path))
    again = at.TileRules.load(str(path))
    assert again.name == "Rock" and [r.tiles for r in again.rules] == [r.tiles for r in blob.rules]
    with pytest.raises(ValueError):
        at.TileRule(["?.?"], [])


def test_layers_and_rule_tiles_are_saved_in_the_scene():
    layers = at.Layers2D(
        [
            at.Layer2D("Sky", -10, parallax=(0.25, 0.5), origin=(0.0, 8.0), repeat_x=True),
            at.Layer2D("Water", 3, opacity=0.5, hidden=True, locked=True),
        ]
    )
    m = at.Tilemap.from_rows(
        ["##"], legend={"#": -1}, autotiles=[at.AutoTile("Rock", rules="rock.rules.ron")]
    )
    text = (
        at.Scene()
        .add(at.Entity("Layers").add(layers))
        .add(at.Entity("Map").add(at.Transform()).add(m))
        .to_ron()
    )
    assert "layers_2d:" in text and "rock.rules.ron" in text
    loaded = at.Scene.from_ron(text)
    comps = [c for e in loaded.entities() for c in e.components()]
    (again,) = [c for c in comps if isinstance(c, at.Layers2D)]
    assert len(again) == 2
    sky, water = again.get("Sky"), again.get("Water")
    assert sky.parallax == (0.25, 0.5) and sky.origin == (0.0, 8.0) and sky.repeat_x
    assert water.opacity == 0.5 and water.hidden and water.locked and water.order == 3
    assert again.get("nope") is None
    (tm,) = [c for c in comps if isinstance(c, at.Tilemap)]
    assert tm.autotiles[0].rules == "rock.rules.ron" and tm.autotiles[0].name == "Rock"


def test_a_script_runs_its_sprite_on_painted_ground_and_the_camera_follows(tmp_path):
    (tmp_path / "hero.py").write_text(
        "def update(entity, ctx):\n"
        "    s = entity.sprite\n"
        "    f = ctx.time.frame\n"
        "    if f < 30:\n"
        "        entity.character_velocity = (0.0, -5.0, 0.0)\n"
        "        if s.clip:\n"
        "            entity.attributes['idle_clip'] = s.clip\n"
        "    else:\n"
        "        entity.character_velocity = (4.0, -5.0, 0.0)\n"
        "        s.play('run')\n"
        "        s.flip_x = True\n"
        "        entity.attributes['run_frame'] = s.frame\n"
        "        entity.attributes['clips'] = ','.join(s.clips)\n"
        "    entity.attributes['grounded'] = entity.grounded\n"
    )
    (tmp_path / "level.ron").write_text(level("hero.py").to_ron())
    seen = {}

    def after(ctx):
        p = ctx.scene["Player"]
        seen.update(p.attributes)
        seen["player"] = p.transform.position
        seen["camera"] = ctx.scene["Camera"].transform.position
        seen["sprite"] = p.sprite_state

    at.run_scene(str(tmp_path / "level.ron"), headless=True, max_frames=90, update=after, fixed_delta=1 / 60)
    assert seen["idle_clip"] == "idle"
    assert seen["grounded"], "stands on the tilemap"
    x, y, _ = seen["player"]
    assert y == pytest.approx(1.45, abs=0.1) and x > 3.0
    assert 4 <= seen["run_frame"] <= 7
    assert seen["clips"] == "idle,run"
    assert seen["sprite"]["clip"] == "run" and seen["sprite"]["fx"] is True
    cx, cy, _ = seen["camera"]
    assert cx == pytest.approx(x, abs=0.2) and cy == pytest.approx(y, abs=0.2)


def test_the_shared_api_queues_sprite_changes():
    e = api.Entity(None, 7)
    e._begin({"name": "Hero", "spr": {"clip": "idle", "frame": 1, "clips": ["idle", "run"], "fx": False}})
    s = e.sprite
    assert s.clip == "idle" and s.frame == 1 and not s.flip_x
    s.play("run")
    s.flip_x = True
    assert s.clip == "run" and s.flip_x
    with pytest.raises(ValueError):
        s.play("swim")
    s.frame = 3
    assert s.clip is None and s.frame == 3
    s.color = (1, 0, 0)
    w = e._writes()
    assert w["spr"] == {"flip_x": True, "frame": 3, "color": [1.0, 0.0, 0.0, 1.0]}
    e._begin({"name": "Rock"})
    assert e.sprite is None
