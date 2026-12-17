"""Collision layers (ROADMAP H1b): named layers in Physics Settings, what
touches what, colliders / tilemaps / terrain on layers, and rays limited to
layers (headless)."""

import pytest

import automata as at


def test_settings_name_layers_and_what_passes_through():
    s = at.PhysicsSettings(layers=["Player", "Coins"], ignore=[("Coins", "Coins")])
    assert s.layers == ["Player", "Coins"]
    assert s.ignore == [("Coins", "Coins")]
    assert s.collides("Player", "Coins")
    assert s.collides("Default", "Coins")
    assert not s.collides("Coins", "Coins")
    assert repr(s) == (
        'PhysicsSettings(rate=60, smooth=True, layers=["Player", "Coins"], '
        'ignore=[("Coins", "Coins")])'
    )
    assert repr(at.PhysicsSettings()) == "PhysicsSettings(rate=60, smooth=True)"


@pytest.mark.parametrize(
    "kwargs, message",
    [
        ({"layers": ["Default"]}, "always layer 0"),
        ({"layers": ["A", "A"]}, "two collision layers"),
        ({"layers": ["L%d" % i for i in range(16)]}, "at most 15"),
        ({"layers": ["A"], "ignore": [("A", "B")]}, "isn't one of the layers"),
        ({"layers": ["x" * 33]}, "up to 32 characters"),
    ],
)
def test_bad_layer_tables_are_refused(kwargs, message):
    with pytest.raises(ValueError, match=message):
        at.PhysicsSettings(**kwargs)


def test_colliders_tilemaps_and_terrain_go_on_layers(tmp_path):
    c = at.Collider3D.ball(0.5).layer("Coins").collides_with(["Player"])
    assert 'layer="Coins"' in repr(c) and 'collides_with=["Player"]' in repr(c)
    assert "layer" not in repr(c.layer("").collides_with(None))
    c2 = at.Collider2D.cuboid(1, 1).layer(" Enemies ")
    assert 'layer="Enemies"' in repr(c2)
    with pytest.raises(ValueError):
        at.Collider3D.ball(1).layer("a\nb")
    tiles = at.Tilemap(4, 2, collision_layer="World")
    assert tiles.collision_layer == "World"
    ground = at.Terrain(size=8, resolution=9, collision_layer="World")
    assert ground.collision_layer == "World"

    scene = (
        at.Scene()
        .add(at.Entity("Physics").add(at.PhysicsSettings(layers=["Coins", "World"])))
        .add(at.Entity("Coin").add(at.Transform()).add(c))
        .add(at.Entity("Tiles").add(at.Transform()).add(tiles))
        .add(at.Entity("Ground").add(at.Transform()).add(ground))
    )
    path = tmp_path / "level.ron"
    scene.save(str(path))
    text = path.read_text()
    flat = " ".join(text.split())
    assert 'layers: [ "Coins", "World", ]' in flat or 'layers: ["Coins", "World"]' in flat
    assert 'layer: "Coins"' in flat and 'collision_layer: "World"' in flat
    back = at.Scene.load(str(path))
    coin = next(x for x in back.find("Coin").components() if isinstance(x, at.Collider3D))
    assert 'layer="Coins"' in repr(coin)
    settings = next(
        x for x in back.find("Physics").components() if isinstance(x, at.PhysicsSettings)
    )
    assert settings.layers == ["Coins", "World"]
    t = next(x for x in back.find("Tiles").components() if isinstance(x, at.Tilemap))
    assert t.collision_layer == "World"


def _drop(ghost_layer, settings, two_d=False):
    """Where a plain body and one on `ghost_layer` end up after falling
    onto a floor on layer "World"."""
    if two_d:
        floor = at.Collider2D.cuboid(20, 0.5).layer("World")
        body = lambda: at.Collider2D.ball(0.5)  # noqa: E731
        rigid = at.RigidBody.dynamic
    else:
        floor = at.Collider3D.cuboid(20, 0.5, 20).layer("World")
        body = lambda: at.Collider3D.ball(0.5)  # noqa: E731
        rigid = at.RigidBody.dynamic
    scene = (
        at.Scene()
        .add(at.Entity("Physics").add(settings))
        .add(at.Entity("Floor").add(at.Transform()).add(floor))
        .add(
            at.Entity("Solid")
            .add(at.Transform(position=(-2.0, 3.0, 0.0)))
            .add(rigid())
            .add(body())
        )
        .add(
            at.Entity("Ghost")
            .add(at.Transform(position=(2.0, 3.0, 0.0)))
            .add(rigid())
            .add(body().layer(ghost_layer))
        )
    )
    g = at.Game(headless=True, fixed_delta=1 / 60)
    g.load_scene(scene)
    seen = {}

    @g.update
    def track(ctx):
        for name in ("Solid", "Ghost"):
            seen[name] = ctx.scene[name].transform.position[1]

    g.run(max_frames=150)
    return seen["Solid"], seen["Ghost"]


@pytest.mark.parametrize("two_d", [False, True])
def test_ignored_layers_pass_through_each_other(two_d):
    settings = at.PhysicsSettings(layers=["Ghosts", "World"], ignore=[("Ghosts", "World")])
    solid, ghost = _drop("Ghosts", settings, two_d)
    assert solid > 0.5, solid
    assert ghost < -2.0, ghost
    # A collider can also opt out itself.
    plain = at.PhysicsSettings(layers=["Ghosts", "World"])
    solid, ghost = _drop("Ghosts", plain, two_d)
    assert solid > 0.5 and ghost > 0.5, (solid, ghost)


def test_a_collider_can_choose_what_it_collides_with():
    settings = at.PhysicsSettings(layers=["Ghosts", "World"])
    scene = (
        at.Scene()
        .add(at.Entity("Physics").add(settings))
        .add(
            at.Entity("Floor")
            .add(at.Transform())
            .add(at.Collider3D.cuboid(20, 0.5, 20).layer("World"))
        )
        .add(
            at.Entity("Picky")
            .add(at.Transform(position=(0.0, 3.0, 0.0)))
            .add(at.RigidBody.dynamic())
            .add(at.Collider3D.ball(0.5).collides_with(["Ghosts"]))
        )
    )
    g = at.Game(headless=True, fixed_delta=1 / 60)
    g.load_scene(scene)
    seen = []

    @g.update
    def track(ctx):
        seen.append(ctx.scene["Picky"].transform.position[1])

    g.run(max_frames=150)
    assert seen[-1] < -2.0, seen[-1]


EYE = """
def update(entity, ctx):
    for key, layers in (("any", None), ("world", ["World"]), ("one", "World"),
                        ("default", ["Default"]), ("nothing", ["Nope"])):
        hit = ctx.physics.raycast((0, 1, 5), (0, 0, -1), 50, ignore=entity, layers=layers)
        entity.attributes[key] = hit.entity.name if hit else ""
"""


def test_script_rays_only_see_the_layers_they_name(tmp_path):
    (tmp_path / "eye.py").write_text(EYE)
    eye = at.Entity("Eye").add(at.Transform(position=(0, 1, 5)))
    eye.script = "eye.py"
    scene = (
        at.Scene()
        .add(at.Entity("Physics").add(at.PhysicsSettings(layers=["Player", "World"])))
        .add(eye)
        .add(
            at.Entity("Crate")
            .add(at.Transform(position=(0, 1, 0)))
            .add(at.RigidBody.fixed())
            .add(at.Collider3D.cuboid(0.5, 0.5, 0.5))
        )
        .add(
            at.Entity("Wall")
            .add(at.Transform(position=(0, 1, -6)))
            .add(at.RigidBody.fixed())
            .add(at.Collider3D.cuboid(2, 2, 0.5).layer("World"))
        )
    )
    scene.save(str(tmp_path / "level.ron"))
    seen = {}

    def after(ctx):
        seen.update(dict(ctx.scene["Eye"].attributes))

    at.run_scene(str(tmp_path / "level.ron"), headless=True, max_frames=4, update=after)
    assert seen == {
        "any": "Crate",
        "world": "Wall",
        "one": "Wall",
        "default": "Crate",
        "nothing": "",
    }


def test_colliders_switch_off_and_on_from_scripts():
    """`entity.solid = False` lets rays (and everything else) through until
    it's switched back on; it's True for an entity with no collider."""
    seen = []

    def update(ctx):
        wall = ctx.scene["Wall"]
        hit = ctx.physics.raycast((0, 1, 5), (0, 0, -1), 20.0)
        seen.append((hit is not None, wall.solid, ctx.scene["Marker"].solid))
        if ctx.time.frame == 2:
            wall.solid = False
        elif ctx.time.frame == 4:
            wall.solid = True

    game = at.Game(headless=True, fixed_delta=1 / 60)
    game.load_scene(at.Scene()
                    .add(at.Entity("Wall").add(at.Transform(position=(0, 1, 0)))
                         .add(at.Collider3D.cuboid(4, 2, 0.4)))
                    .add(at.Entity("Marker").add(at.Transform())))
    game.run(update, max_frames=7)
    assert seen[0] == (True, True, True)
    assert seen[3] == (False, False, True), seen
    assert seen[-1] == (True, True, True), seen


def test_behaviour_scripts_queue_solid_and_read_it_back(tmp_path):
    from automata import script_api as api

    class Back(api.Backend):
        def error(self, report):
            raise AssertionError(report["traceback"])

    script = tmp_path / "door.py"
    script.write_text(
        "def update(entity, ctx):\n"
        "    entity.state['seen'] = entity.solid\n"
        "    if ctx.time.frame == 2:\n"
        "        entity.solid = False\n")
    host = api.ScriptHost(Back(), api.KeySource())
    rec = {"id": 1, "name": "Door", "script": str(script)}
    out = host.frame([rec], delta=1 / 60, frame=1, screen=(800, 600))
    door = host.entities[1]
    assert door.state["seen"] is True and out.writes == []
    out = host.frame([rec], delta=1 / 60, frame=2, screen=(800, 600))
    assert out.writes == [{"id": 1, "sol": False}]
    host.frame([dict(rec, sol=False)], delta=1 / 60, frame=3, screen=(800, 600))
    assert door.state["seen"] is False
