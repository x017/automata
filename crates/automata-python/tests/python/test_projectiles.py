"""Projectiles from Python (L1c): the component and what it refuses, saving
it in a prefab, ``ctx.projectiles`` firing shots that never pass through
a thin wall, reuse of finished shots, and ``on_hit(entity, ctx, hit)`` on
the shooter in behaviour scripts. The engine only says what was struck; a
game decides what a hit means."""

import pytest

import automata as at
from automata import script_api as api


def test_the_component_and_what_it_refuses():
    arrow = at.Projectile(60, gravity=1, drag=0.1, on_contact="stick", name="arrow",
                          layer="Shots", collides_with=["World"])
    assert arrow.speed == pytest.approx(60)
    assert (arrow.on_contact, arrow.name, arrow.layer) == ("stick", "arrow", "Shots")
    assert arrow.collides_with == ["World"] and arrow.align
    ball = at.Projectile(12, on_contact="bounce", bounces=5, restitution=0.8, radius=0.11)
    assert (ball.bounces, ball.on_contact) == (5, "bounce")
    assert ball.restitution == pytest.approx(0.8)
    plain = at.Projectile()
    assert (plain.on_contact, plain.lifetime, plain.range) == ("vanish", 5.0, 0.0)
    assert plain == at.Projectile() and plain != ball
    assert "arrow" in repr(arrow)
    for bad in (
        lambda: at.Projectile(on_contact="explode"),
        lambda: at.Projectile(radius=-1),
        lambda: at.Projectile(lifetime=0),
        lambda: at.Projectile(restitution=2),
        lambda: at.Projectile(float("nan")),
    ):
        with pytest.raises(ValueError):
            bad()


def _bolt_prefab(path, **settings):
    shot = at.Entity("Bolt").add(at.Transform())
    shot.add(at.Projectile(**settings))
    at.Prefab(shot).save(str(path))
    return str(path)


def test_projectiles_save_in_prefabs(tmp_path):
    path = _bolt_prefab(tmp_path / "bolt.prefab", speed=80, name="bolt", on_contact="stop")
    assert "projectile" in (tmp_path / "bolt.prefab").read_text()
    shot = at.Prefab.load(path).instantiate()
    back = next(c for c in shot.components() if isinstance(c, at.Projectile))
    assert back == at.Projectile(80, name="bolt", on_contact="stop")


def _wall_scene(script=None):
    """A wall only 4 cm thick: a 120 m/s shot moves 2 m a step at 60 Hz."""
    wall = (
        at.Entity("Wall")
        .add(at.Transform(position=(0, 1, 0)))
        .add(at.Collider3D.cuboid(0.04, 4, 4))
    )
    gun = at.Entity("Gun").add(at.Transform(position=(-10, 1, 0)))
    gun.script = script
    return at.Scene().add(wall).add(gun)


def test_a_fast_shot_never_passes_through_a_thin_wall_and_is_reused(tmp_path):
    bolt = _bolt_prefab(tmp_path / "bolt.prefab", speed=120, name="bolt")
    g = at.Game(headless=True, fixed_delta=1 / 60)
    g.load_scene(_wall_scene())
    seen = {"hits": [], "counts": [], "entities": []}

    @g.update
    def shoot(ctx):
        gun = ctx.scene["Gun"]
        if ctx.time.frame in (1, 30):
            ctx.projectiles.fire(bolt, (-10, 1, 0), direction=(1, 0, 0), owner=gun)
        seen["hits"].extend(ctx.projectiles.hits)
        seen["counts"].append(ctx.projectiles.count())
        seen["entities"].append(ctx.scene.entity_count)

    g.run(max_frames=50)
    hits = seen["hits"]
    assert len(hits) == 2, hits  # once per shot, never past the wall
    for hit in hits:
        assert hit.name == "bolt" and hit.outcome == "parked"
        assert hit.point[0] == pytest.approx(-0.02, abs=0.06)
        assert hit.normal == pytest.approx((-1, 0, 0), abs=1e-3)
        assert hit.velocity[0] == pytest.approx(120, rel=1e-3)
        assert isinstance(hit.other, int) and isinstance(hit.projectile, int)
    assert hits[0].projectile == hits[1].projectile  # the finished shot flew again
    assert max(seen["counts"]) == 1 and seen["counts"][-1] == 0
    assert seen["entities"][-1] == seen["entities"][5], "no new entity for the second shot"


def test_firing_refuses_bad_requests(tmp_path):
    g = at.Game(headless=True, fixed_delta=1 / 60)
    g.load_scene(_wall_scene())
    errors = []

    @g.update
    def shoot(ctx):
        if ctx.time.frame != 1:
            return
        for bad in (
            lambda: ctx.projectiles.fire("", (0, 0, 0)),
            lambda: ctx.projectiles.fire("x.prefab", (0,)),
            lambda: ctx.projectiles.fire("x.prefab", (0, 0, 0), velocity=(1,)),
        ):
            try:
                bad()
            except ValueError as exc:
                errors.append(str(exc))

    g.run(max_frames=2)
    assert len(errors) == 3, errors


SHOOTER = """
def start(entity, ctx):
    entity.attributes["hits"] = ""
    entity.attributes["heard"] = ""
    ctx.subscribe("Gun:hit:*", lambda m: entity.attributes.__setitem__(
        "heard", entity.attributes["heard"] + m.channel + ";"))

def update(entity, ctx):
    if ctx.time.frame == 2:
        ctx.projectiles.fire("prefabs/bolt.prefab", entity.transform.position,
                             direction=(1, 0, 0), owner=entity)
    entity.attributes["out"] = ctx.projectiles.count("prefabs/bolt.prefab")

def on_hit(entity, ctx, hit):
    entity.attributes["hits"] = entity.attributes["hits"] + "%s>%s>%s>%s;" % (
        hit.volume, hit.other.name, hit.owner.name, hit.outcome)
"""


def test_the_shooter_gets_on_hit_in_scene_scripts(tmp_path):
    (tmp_path / "prefabs").mkdir()
    _bolt_prefab(tmp_path / "prefabs" / "bolt.prefab", speed=120, name="bolt",
                 on_contact="stop")
    (tmp_path / "gun.py").write_text(SHOOTER)
    scene = _wall_scene("gun.py")
    scene.save(str(tmp_path / "level.ron"))
    seen = {}

    def after(ctx):
        seen.update(dict(ctx.scene["Gun"].attributes))

    at.run_scene(str(tmp_path / "level.ron"), headless=True, max_frames=20, update=after)
    assert seen["hits"] == "bolt>Wall>Gun>resting;", seen
    assert seen["heard"] == "Gun:hit:bolt;", seen
    assert seen["out"] == 1, "a shot that stopped stays out"


class Backend(api.Backend):
    def __init__(self, folder, state):
        self.folder, self.state, self.requests = folder, state, []

    def error(self, report):
        raise AssertionError(report["traceback"])

    def log(self, *a):
        pass

    def base_dir(self):
        return str(self.folder)

    def projectile_state(self):
        return self.state.pop(0) if self.state else None

    def projectile_request(self, op):
        self.requests.append(op)


def test_the_script_host_hands_each_shot_hit_out_once(tmp_path):
    (tmp_path / "prefabs").mkdir()
    (tmp_path / "prefabs" / "bolt.prefab").write_text("()")
    (tmp_path / "gun.py").write_text(
        "def update(entity, ctx):\n"
        "    if ctx.time.frame == 1:\n"
        "        ctx.projectiles.fire('prefabs/bolt.prefab', (0, 1, 0), velocity=(9, 0, 0),\n"
        "                             owner=entity)\n"
        "        ctx.projectiles.steer(7, vanish=True)\n"
        "        ctx.projectiles.clear()\n"
        "    entity.state['out'] = ctx.projectiles.count()\n"
        "def on_hit(entity, ctx, hit):\n"
        "    entity.state.setdefault('hits', []).append(\n"
        "        (hit.volume, hit.other.name, hit.owner.name, hit.outcome, hit.normal))\n"
    )
    hit = [1, 9, 1, 2, [1, 1, 0], [-1, 0, 0], [1, 0, 0], [9, 0, 0], "bolt", 1, "parked"]
    later = [2, 9, 1, 2, [1, 1, 0], [-1, 0, 0], [1, 0, 0], [9, 0, 0], "bolt", 2, "parked"]
    state = [
        {"hits": [], "counts": {}},
        {"hits": [hit], "counts": {"x": 1}},
        {"hits": [hit, later], "counts": {}},
    ]
    backend = Backend(tmp_path, state)
    host = api.ScriptHost(backend)
    records = [
        {"id": 1, "name": "Gun", "script": str(tmp_path / "gun.py")},
        {"id": 2, "name": "Wall"},
    ]
    outs = []
    for frame in (1, 2, 3):
        host.frame(records, delta=1 / 60, frame=frame)
        outs.append(host.entities[1].state.get("out"))
    gun = host.entities[1]
    assert gun.state["hits"] == [
        ("bolt", "Wall", "Gun", "parked", (-1.0, 0.0, 0.0)),
        ("bolt", "Wall", "Gun", "parked", (-1.0, 0.0, 0.0)),
    ]
    assert outs == [0, 1, 0]
    fire, steer, clear = backend.requests
    assert fire[:2] == ["fire", "prefabs/bolt.prefab"]
    assert fire[2:6] == [[0.0, 1.0, 0.0], [9.0, 0.0, 0.0], None, 1]
    assert steer == ["steer", 7, None, None, True, False]
    assert clear == ["clear", None]
    with pytest.raises(RuntimeError):
        api.Backend().projectile_request(["clear", None])
