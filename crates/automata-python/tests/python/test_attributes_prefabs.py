"""Custom attributes and prefabs — the Python side of Oberon's inspector.

Run with:  pytest crates/automata-python/tests/python
"""

import pytest

import automata as at


def make_game():
    return at.Game(title="tests", headless=True)


def test_staged_attributes_behave_like_a_dict():
    e = at.Entity("crate")
    attrs = e.attributes
    assert len(attrs) == 0 and "hp" not in attrs
    attrs["hp"] = 3
    attrs["speed"] = 2.5
    attrs["alive"] = True
    attrs["label"] = "box"
    attrs["spawn"] = (1, 2, 3)
    attrs["tint"] = (1.0, 0.5, 0.25, 1.0)
    # Every access sees the same underlying entity.
    assert e.attributes["hp"] == 3 and isinstance(e.attributes["hp"], int)
    assert e.attributes["alive"] is True
    assert e.attributes["spawn"] == (1.0, 2.0, 3.0)
    assert e.attributes["tint"] == (1.0, 0.5, 0.25, 1.0)
    assert sorted(e.attributes) == ["alive", "hp", "label", "spawn", "speed", "tint"]
    assert e.attributes.get("missing", 7) == 7
    assert e.attributes.to_dict()["label"] == "box"
    del e.attributes["label"]
    assert "label" not in e.attributes
    with pytest.raises(KeyError):
        e.attributes["label"]
    with pytest.raises(TypeError):
        e.attributes["bad"] = [1, 2]
    with pytest.raises(TypeError):
        e.attributes["bad"] = object()
    e.attributes = {"only": 1}
    assert e.attributes.keys() == ["only"]
    assert "only" in repr(e.attributes)


def test_attributes_and_scripts_round_trip_through_scene_files(tmp_path):
    e = at.Entity("enemy").add(at.Transform(position=(1.0, 0.0, 0.0)))
    e.attributes.update({"hp": 10, "team": "red", "color": (1.0, 0.0, 0.0, 1.0)})
    e.script = "scripts/enemy.py"
    path = tmp_path / "level.ron"
    at.Scene().add(e).save(str(path))
    text = path.read_text()
    assert "attributes" in text and "scripts/enemy.py" in text

    loaded = at.Scene.load(str(path)).find("enemy")
    assert loaded is not None
    assert loaded.attributes.to_dict() == {
        "color": (1.0, 0.0, 0.0, 1.0),
        "hp": 10,
        "team": "red",
    }
    assert loaded.script == "scripts/enemy.py"


def test_live_attributes_read_and_buffer_writes():
    game = make_game()
    e = at.Entity("player")
    e.attributes["hp"] = 5
    e.script = "player.py"
    game.load_scene(at.Scene().add(e))
    seen = []

    def update(ctx):
        player = ctx.scene["player"]
        seen.append(player.attributes["hp"])
        assert player.script == "player.py"
        player.attributes["hp"] = player.attributes["hp"] - 1
        # Writes are visible to later reads in the same frame…
        assert ctx.scene["player"].attributes["hp"] == seen[-1] - 1
        if ctx.time.frame == 2:
            player.attributes["shield"] = True

    game.run(update, max_frames=4)
    assert seen == [5, 4, 3, 2]


def test_prefabs_instantiate_and_save(tmp_path):
    template = at.Entity("crate").add(at.Transform(position=(0.0, 0.5, 0.0)))
    template.attributes["hp"] = 2
    prefab = at.Prefab(template)
    assert len(prefab) == 1 and "crate" in repr(prefab)

    path = tmp_path / "crate.prefab"
    prefab.save(str(path))
    loaded = at.Prefab.load(str(path))

    a = loaded.instantiate(position=(3.0, 0.5, -1.0), name="crate_a")
    assert a.name == "crate_a"
    assert a.attributes["hp"] == 2
    transform = next(c for c in a.components() if isinstance(c, at.Transform))
    assert transform.position == (3.0, 0.5, -1.0)
    # Instances are independent copies.
    a.attributes["hp"] = 99
    assert loaded.instantiate().attributes["hp"] == 2

    scene = at.Scene().add(loaded).add(a)
    assert len(scene) == 2

    with pytest.raises(ValueError):
        at.Prefab().instantiate()
    with pytest.raises(TypeError):
        at.Prefab(42)


def test_prefab_instances_stay_linked_and_list_their_overrides(tmp_path):
    """Instances of a loaded prefab link to its file, as Oberon's do: a
    saved scene lists only what each instance changes, and loading it
    again follows the (edited) prefab file."""
    at.set_asset_root(str(tmp_path))
    try:
        (tmp_path / "prefabs").mkdir()
        template = at.Entity("Crate").add(at.Transform(position=(0.0, 0.5, 0.0)))
        template.add(at.MeshRenderer.cube(1.0, color=(0.6, 0.4, 0.2, 1.0)))
        template.attributes["hp"] = 3
        at.Prefab(template).save(str(tmp_path / "prefabs" / "crate.prefab"))
        assert at.Prefab(template).path is None

        crate = at.Prefab.load(str(tmp_path / "prefabs" / "crate.prefab"))
        assert crate.path == "prefabs/crate.prefab"
        plain = crate.instantiate(position=(2.0, 0.5, 0.0), name="Plain")
        tough = crate.instantiate(position=(4.0, 0.5, 0.0), name="Tough")
        tough.attributes["hp"] = 9
        assert plain.prefab == tough.prefab == "prefabs/crate.prefab"
        loose = crate.instantiate(name="Loose")
        loose.prefab = None
        assert loose.prefab is None

        scene_path = tmp_path / "level.ron"
        at.Scene().add(plain).add(tough).add(loose).save(str(scene_path))
        text = scene_path.read_text()
        assert text.count('path: "prefabs/crate.prefab"') == 2
        # Only Tough lists an override; where an instance stands and its
        # name never count.
        assert text.count("overrides:") == 1
        listed = text.split("overrides:")[1].split("]")[0]
        assert '"attributes.hp"' in listed and "position" not in listed

        # The prefab changes: the linked instances follow on load, the
        # override survives, the unlinked copy keeps its old values.
        template.attributes["hp"] = 5
        template.attributes["armour"] = 1
        at.Prefab(template).save(str(tmp_path / "prefabs" / "crate.prefab"))
        loaded = at.Scene.load(str(scene_path))
        by_name = {e.name: e for e in loaded.entities()}
        assert by_name["Plain"].attributes["hp"] == 5
        assert by_name["Plain"].attributes["armour"] == 1
        assert by_name["Tough"].attributes["hp"] == 9
        assert by_name["Tough"].attributes["armour"] == 1
        assert "armour" not in by_name["Loose"].attributes
        assert by_name["Plain"].prefab == "prefabs/crate.prefab"
    finally:
        at.set_asset_root(None)


def test_prefabs_spawn_at_runtime():
    game = make_game()
    bullet = at.Entity("bullet").add(at.Transform())
    bullet.attributes["damage"] = 4
    prefab = at.Prefab(bullet)
    seen = []

    def update(ctx):
        if ctx.time.frame == 1:
            ctx.scene.spawn(prefab, position=(0.0, 5.0, 0.0))
        elif ctx.time.frame == 2:
            b = ctx.scene["bullet"]
            seen.append((b.transform.position, b.attributes["damage"]))

    game.run(update, max_frames=3)
    assert seen == [((0.0, 5.0, 0.0), 4)]


def test_spawn_returns_a_ticket_to_the_new_entitys_id():
    game = make_game()
    crate = at.Entity("crate").add(at.Transform(position=(0.0, 1.0, 0.0)))
    crate.attributes["hp"] = 3
    lid = at.Entity("lid").add(at.Transform(position=(0.0, 2.0, 0.0)))
    prefab = at.Prefab([crate, lid])
    seen = {}

    def update(ctx):
        if ctx.time.frame == 1:
            assert ctx.scene.spawned == []
            seen["tickets"] = (
                ctx.scene.spawn(prefab, position=(5.0, 0.0, 0.0), rotation=(0.0, 1.0, 0.0),
                                scale=(2.0, 2.0, 2.0), name="Big", attributes={"tag": "x"}),
                ctx.scene.spawn(at.Entity("solo")),
            )
            with pytest.raises(ValueError, match="empty"):
                ctx.scene.spawn(at.Prefab([]))
        elif ctx.time.frame == 2:
            first, second = seen["tickets"]
            assert (first, second) == (0, 2)  # the crate's prefab made two
            ids = ctx.scene.spawned
            big = ctx.scene["Big"]
            assert ids[first] == big.id and ids[second] == ctx.scene["solo"].id
            assert ctx.scene["lid"].id == ids[1]
            t = big.transform
            seen["big"] = (t.position, t.scale, round(t.rotation_euler[1], 4),
                           big.attributes["hp"], big.attributes["tag"],
                           ctx.scene["lid"].transform.position)
        else:
            seen["later"] = ctx.scene.spawned

    game.run(update, max_frames=3)
    assert seen["big"] == ((5.0, 0.0, 0.0), (2.0, 2.0, 2.0), 1.0, 3, "x", (5.0, 1.0, 0.0))
    assert seen["later"] == []


SPAWNER = """
import automata as at

def update(entity, ctx):
    n = entity.state["n"] = entity.state.get("n", 0) + 1
    if n == 1:
        crate = at.Entity("Made").add(at.Transform())
        crate.script = "made.py"
        entity.state["made"] = ctx.scene.spawn(at.Prefab(crate), position=(3, 0, 0))
        entity.state["coin"] = ctx.scene.spawn("prefabs/coin.prefab", name="Coin 2")
    elif n == 3:
        made = entity.state["made"]
        entity.attributes["made_id_kept"] = ctx.scene.find("Made") is made
        entity.attributes["made_ran"] = made.attributes.get("ran", 0)
        entity.attributes["coin_hp"] = entity.state["coin"].attributes.get("hp", 0)
"""


def test_run_scene_scripts_spawn_prefab_objects_and_files(tmp_path):
    (tmp_path / "spawner.py").write_text(SPAWNER)
    (tmp_path / "made.py").write_text(
        "def update(entity, ctx):\n    entity.attributes['ran'] = entity.attributes.get('ran', 0) + 1\n"
    )
    (tmp_path / "prefabs").mkdir()
    coin = at.Entity("Coin").add(at.Transform())
    coin.attributes["hp"] = 9
    at.Prefab(coin).save(str(tmp_path / "prefabs" / "coin.prefab"))
    spawner = at.Entity("Spawner").add(at.Transform())
    spawner.script = "spawner.py"
    at.Scene().add(spawner).save(str(tmp_path / "level.ron"))
    seen = {}

    def after(ctx):
        if ctx.time.frame == 3:
            seen.update(ctx.scene["Spawner"].attributes.items())
            seen["coin_at"] = ctx.scene["Coin 2"].transform.position

    at.run_scene(str(tmp_path / "level.ron"), headless=True, max_frames=3, update=after)
    assert seen == {"made_id_kept": True, "made_ran": 1, "coin_hp": 9, "coin_at": (0.0, 0.0, 0.0)}


SCRIPT = '''
def start(entity, ctx):
    entity.state["ticks"] = 0
    print("started", entity.name)


def update(entity, ctx):
    entity.state["ticks"] += 1
    entity.attributes["ticks"] = entity.state["ticks"]
    x, y, z = entity.transform.position
    entity.transform.position = (x + 1.0, y, z)
    assert ctx.scene["Hero"] is entity
    assert ctx.physics.grounded(entity) is False
'''


def test_run_scene_runs_behaviour_scripts(tmp_path, capsys):
    (tmp_path / "scripts").mkdir()
    (tmp_path / "scripts" / "hero.py").write_text(SCRIPT)
    hero = at.Entity("Hero").add(at.Transform())
    hero.script = "scripts/hero.py"
    at.Scene().add(hero).add(at.Entity("Prop").add(at.Transform())).save(
        str(tmp_path / "level.ron")
    )
    seen = []

    def after(ctx):
        h = ctx.scene["Hero"]
        seen.append((h.attributes.get("ticks"), h.transform.position[0]))

    frames = at.run_scene(str(tmp_path / "level.ron"), headless=True, max_frames=3, update=after)
    assert frames == 3
    # Later reads in the same frame already see the scripts' writes.
    assert seen == [(1, 1.0), (2, 2.0), (3, 3.0)]
    assert "started Hero" in capsys.readouterr().out


def test_run_scene_propagates_script_errors(tmp_path):
    (tmp_path / "bad.py").write_text("def update(entity, ctx):\n    raise RuntimeError('boom')\n")
    e = at.Entity("E").add(at.Transform())
    e.script = "bad.py"
    at.Scene().add(e).save(str(tmp_path / "s.ron"))
    with pytest.raises(RuntimeError, match="boom"):
        at.run_scene(str(tmp_path / "s.ron"), headless=True, max_frames=2)


CAMERA_SCRIPT = """
def update(entity, ctx):
    assert entity.camera is not None
    assert ctx.camera is not None
    ctx.camera.follow(ctx.scene["Hero"], offset=(0, 2, 5), smooth=0)
    ctx.camera.fov = 45
"""


def test_run_scene_scripts_drive_the_camera(tmp_path):
    (tmp_path / "cam.py").write_text(CAMERA_SCRIPT)
    cam = at.Entity("Main Camera").add(at.Camera3D(position=(0, 2, 6), target=(0, 0, 0)))
    cam.script = "cam.py"
    hero = at.Entity("Hero").add(at.Transform(position=(3, 1, 0)))
    at.Scene().add(cam).add(hero).save(str(tmp_path / "level.ron"))
    seen = []

    def after(ctx):
        c = ctx.scene["Main Camera"].camera_3d
        seen.append((c.position, c.target, c.fov))

    at.run_scene(str(tmp_path / "level.ron"), headless=True, max_frames=3, update=after)
    position, target, fov = seen[-1]
    assert position == pytest.approx((3.0, 3.0, 5.0))
    assert target == pytest.approx((3.0, 1.6, 0.0))
    assert fov == pytest.approx(45.0)


def test_coin_run_example_plays_headless(tmp_path):
    """The tutorial project (examples/oberon/coin_run) runs end to end."""
    import importlib.util
    import pathlib
    import shutil

    src = pathlib.Path(__file__).resolve().parents[4] / "examples" / "oberon" / "coin_run"
    shutil.copytree(src / "scripts", tmp_path / "scripts")
    spec = importlib.util.spec_from_file_location("coin_run_build", src / "build_level.py")
    build = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(build)
    build.COINS[0] = (0, 1.0, 0)  # a coin right where the player starts
    build.build().save(str(tmp_path / "level.ron"))
    scores = []

    def after(ctx):
        scores.append(ctx.scene["Rules"].attributes.get("score"))

    at.run_scene(str(tmp_path / "level.ron"), headless=True, max_frames=20, update=after)
    assert scores[-1] == 1


def _level(name, floor):
    scene = at.Scene().add(at.Entity(name))
    if floor:
        scene.add(
            at.Entity("floor")
            .add(at.Transform(position=(0, 0, 0)))
            .add(at.RigidBody.fixed())
            .add(at.Collider3D.cuboid(20.0, 1.0, 20.0))
        )
    scene.add(
        at.Entity("ball")
        .add(at.Transform(position=(0, 2, 0)))
        .add(at.RigidBody.dynamic())
        .add(at.Collider3D.ball(0.5))
    )
    return scene


def test_load_scene_switches_levels_while_running():
    """`Game.load_scene` from an event handler mid-run (the Cookbook's level switch)."""
    seen = {}

    class Levels(at.Game):
        headless = True
        target_fps = 60  # headless time is real time; give physics real seconds

        def on_start(self):
            self.load_scene(_level("level 1", floor=True))

        def on_update(self, ctx):
            frame = ctx.time.frame
            if frame == 45:
                seen["rest_y"] = ctx.scene["ball"].transform.position[1]
                ctx.events.send("level_complete")
            if frame == 46:
                seen["old_names"] = sorted(ctx.scene.names())
            if frame == 47:
                seen["new_names"] = sorted(ctx.scene.names())
            if frame == 105:
                seen["fell_to"] = ctx.scene["ball"].transform.position[1]
                ctx.quit()

        def on_level_complete(self, _payload):
            self.load_scene(_level("level 2", floor=False))  # no floor this time

    game = Levels()
    game.run(max_frames=400)
    assert seen["rest_y"] == pytest.approx(1.0, abs=0.1)  # resting on level 1's floor
    assert seen["old_names"] == ["ball", "floor", "level 1"]
    assert seen["new_names"] == ["ball", "level 2"]
    assert seen["fell_to"] < -1.0, "level 1's floor collider must be gone"
    # Outside the loop, load_scene applies at once again.
    game2 = at.Game(headless=True)
    game2.load_scene(_level("solo", floor=False))


def test_the_script_runners_fast_reads_match_the_views():
    # `automata.scripting` reads every entity through `SceneView._rows` and
    # the views' `_attrs_dict`, `_position` and `_set_position`: they must
    # answer what the public views do.
    game = make_game()
    mover = at.Entity("mover").add(at.Transform(position=(1.0, 2.0, 3.0)))
    mover.attributes["hp"] = 5
    mover.attributes["aim"] = (0.0, 1.0, 0.0)
    mover.script = "mover.py"
    bare = at.Entity("bare")
    game.load_scene(at.Scene().add(mover).add(bare))
    frames = []

    def update(ctx):
        rows = ctx.scene._rows()
        views = list(ctx.scene)
        assert [r[1] for r in rows] == [v.id for v in views]
        by_name = {r[2]: r for r in rows}
        view, eid, name, script, time_scale, flags = by_name["mover"]
        assert (eid, script, time_scale, flags) == (view.id, "mover.py", None, 0)
        assert view._attrs_dict() == dict(view.attributes.items())
        assert view._attrs_dict()["aim"] == (0.0, 1.0, 0.0)
        assert view._position() == view.transform.position
        assert view._set_position((4.0, 5.0, 6.0))
        # Writes show in later reads that frame, through either door.
        assert view._position() == view.transform.position == (4.0, 5.0, 6.0)
        bare_view = by_name["bare"][0]
        assert bare_view._position() is None and not bare_view._set_position((1.0, 1.0, 1.0))
        frames.append(ctx.time.frame)

    game.run(update, max_frames=2)
    assert len(frames) == 2


def test_a_view_edit_stays_with_that_view():
    # Views share the frame's snapshot; one that edits it gets its own copy.
    game = make_game()
    e = at.Entity("slow").add(at.Transform())
    game.load_scene(at.Scene().add(e))

    def update(ctx):
        first, second = ctx.scene["slow"], ctx.scene["slow"]
        first.time_scale = 0.5
        assert first.time_scale == 0.5
        assert second.time_scale is None

    game.run(update, max_frames=1)
