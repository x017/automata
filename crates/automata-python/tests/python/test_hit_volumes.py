"""Hit volumes from Python (L1a): the builders and what they refuse, saving
and loading, a fast swing that still reports what it passed through once,
switching from scripts, and ``on_hit(entity, ctx, hit)`` in behaviour
scripts. The engine only says what was touched; a game decides what a hit
means."""

import pytest

import automata as at
from automata import script_api as api


def test_builders_and_what_they_refuse():
    fist = at.HitVolume.sphere(0.2, name="fist", on_event="swing", off_event="recover")
    assert (fist.shape, fist.name) == ("sphere", "fist")
    assert fist.size == pytest.approx([0.2])
    assert (fist.on_event, fist.off_event, fist.active) == ("swing", "recover", False)
    boot = at.HitVolume.box((0.3, 0.2, 0.5), offset=(0, 0, 0.4), active=True,
                            layer="Feet", collides_with=["Ball"])
    assert boot.shape == "box" and boot.size == pytest.approx([0.3, 0.2, 0.5])
    assert boot.offset == pytest.approx((0.0, 0.0, 0.4)) and boot.active
    assert boot.layer == "Feet" and boot.collides_with == ["Ball"]
    blade = at.HitVolume.capsule(0.5, 0.05, sensors=True)
    assert blade.shape == "capsule" and blade.sensors
    assert fist == at.HitVolume.sphere(0.2, name="fist", on_event="swing", off_event="recover")
    assert fist != blade
    assert "fist" in repr(fist)
    for bad in (
        lambda: at.HitVolume.sphere(0),
        lambda: at.HitVolume.sphere(float("nan")),
        lambda: at.HitVolume.box((1, 1, 1, 1)),
        lambda: at.HitVolume.box((1, 0)),
        lambda: at.HitVolume.sphere(0.2, offset=(1,)),
        lambda: at.HitVolume.capsule(-1, 0.1),
    ):
        with pytest.raises(ValueError):
            bad()


def test_hit_volumes_save_and_load(tmp_path):
    scene = at.Scene().add(
        at.Entity("Spikes").add(at.Transform())
        .add(at.HitVolume.box((2, 0.2, 2), active=True, name="spikes"))
    )
    path = str(tmp_path / "level.ron")
    scene.save(path)
    assert "hit_volume" in (tmp_path / "level.ron").read_text()
    back = at.Scene.load(path)
    spikes = next(e for e in back.entities() if e.name == "Spikes")
    volume = next(c for c in spikes.components() if isinstance(c, at.HitVolume))
    assert volume == at.HitVolume.box((2, 0.2, 2), active=True, name="spikes")


def _swing_scene(script=None, speed=60.0, active=True):
    """A small ball flying through a thin post far faster than its own size
    per step (60 m/s: a metre a step at 60 Hz)."""
    ball = (
        at.Entity("Ball")
        .add(at.Transform(position=(-5, 0, 0)))
        .add(at.HitVolume.sphere(0.1, name="ball", active=active))
    )
    ball.script = script
    post = (
        at.Entity("Post")
        .add(at.Transform(position=(0, 0, 0)))
        .add(at.Collider3D.cuboid(0.05, 2, 2))
    )
    return at.Scene().add(post).add(ball), speed


def test_a_fast_swing_reports_what_it_passed_through_once():
    scene, speed = _swing_scene()
    g = at.Game(headless=True, fixed_delta=1 / 60)
    g.load_scene(scene)
    seen = []

    @g.update
    def fly(ctx):
        ball = ctx.scene["Ball"]
        x = ball.transform.position[0]
        ball.transform.position = (x + speed / 60, 0, 0)
        hv = ball.hit_volume_state
        seen.append([h[0] for h in hv["hits"]])

    g.run(max_frames=20)
    hits = seen[-1]
    assert hits == [1], seen  # once, though it never rested inside the post


BALL = """
def start(entity, ctx):
    entity.attributes["heard"] = ""
    entity.attributes["hits"] = ""
    ctx.subscribe("*:hit:*", lambda m: entity.attributes.__setitem__(
        "heard", entity.attributes["heard"] + m.channel + ";"))

def update(entity, ctx):
    x, y, z = entity.transform.position
    entity.transform.position = (x + 1.0, y, z)
    if x > -3.5 and not entity.hit_volume.active:
        entity.hit_volume.active = True

def on_hit(entity, ctx, hit):
    entity.attributes["hits"] = entity.attributes["hits"] + "%s>%s>%.0f;" % (
        hit.volume, hit.other.name, hit.direction[0])
"""


def test_scripts_get_on_hit_and_switch_volumes(tmp_path):
    (tmp_path / "ball.py").write_text(BALL)
    scene, _ = _swing_scene("ball.py", active=False)
    scene.save(str(tmp_path / "level.ron"))
    seen = {}

    def after(ctx):
        seen.update(dict(ctx.scene["Ball"].attributes))

    at.run_scene(str(tmp_path / "level.ron"), headless=True, max_frames=20, update=after)
    assert seen["hits"] == "ball>Post>1;", seen
    assert seen["heard"] == "Ball:hit:ball;", seen


class Backend(api.Backend):
    def error(self, report):
        raise AssertionError(report["traceback"])


def hv_record(hits=(), on=True, n=1, own=None):
    return {"name": "fist", "shape": "sphere", "on": on, "n": n, "own": own,
            "hits": [list(h) for h in hits]}


def test_the_script_host_delivers_each_hit_once_to_the_volume_and_its_owner(tmp_path):
    hero = tmp_path / "hero.py"
    hero.write_text(
        "def on_hit(entity, ctx, hit):\n"
        "    assert hit.projectile is None  # how a script tells it from a shot's\n"
        "    entity.state.setdefault('hits', []).append((hit.volume, hit.entity.name,"
        " hit.other.name, hit.point))\n"
    )
    fist = tmp_path / "fist.py"
    fist.write_text(
        "def on_hit(entity, ctx, hit):\n"
        "    entity.state.setdefault('hits', []).append(hit.seq)\n"
        "    if hit.seq == 2:\n"
        "        entity.hit_volume.restart()\n"
    )
    host = api.ScriptHost(Backend())
    recs = [
        {"id": 1, "name": "Hero", "script": str(hero)},
        {"id": 2, "name": "Fist", "script": str(fist), "hv": hv_record(own=1)},
        {"id": 3, "name": "Dummy"},
    ]
    host.frame(recs, delta=1 / 60, frame=1)
    one = [1, 3, [0.0, 1.0, 0.5], [1.0, 0.0, 0.0], "fist"]
    recs[1] = dict(recs[1], hv=hv_record([one], own=1))
    out = host.frame(recs, delta=1 / 60, frame=2)
    assert host.entities[1].state["hits"] == [("fist", "Fist", "Dummy", (0.0, 1.0, 0.5))]
    assert host.entities[2].state["hits"] == [1]
    assert out.writes == []
    host.frame(recs, delta=1 / 60, frame=3)
    assert host.entities[2].state["hits"] == [1], "delivered once"
    two = [2, 3, [0.0, 1.0, 0.6], [1.0, 0.0, 0.0], "fist"]
    recs[1] = dict(recs[1], hv=hv_record([one, two], own=1))
    out = host.frame(recs, delta=1 / 60, frame=4)
    assert host.entities[2].state["hits"] == [1, 2]
    assert len(host.entities[1].state["hits"]) == 2
    assert out.writes == [{"id": 2, "hv": {"rs": True}}]
    view = host.entities[2].hit_volume
    assert view.active and view.name == "fist" and len(view.hits) == 2
    assert view.hits[1].other is host.entities[3]
    # No volume: None, and switching one says so.
    assert host.entities[3].hit_volume is None


SPIKES = """
def start(entity, ctx):
    entity.attributes["hits"] = ""
    ctx.scene.spawn("crate.prefab", position=(0, 0, 0))

def on_hit(entity, ctx, hit):
    entity.attributes["hits"] = entity.attributes["hits"] + "%s;" % (
        None if hit.other is None else hit.other.name)
"""


def test_hits_on_spawned_entities_name_them(tmp_path):
    # A spawned entity's engine id isn't the id scripts know it by; a hit
    # on one still names it (this used to give ``hit.other`` None).
    crate = (
        at.Entity("Crate")
        .add(at.Transform())
        .add(at.RigidBody.fixed())
        .add(at.Collider3D.cuboid(1, 1, 1))
    )
    at.Prefab(crate).save(str(tmp_path / "crate.prefab"))
    (tmp_path / "spikes.py").write_text(SPIKES)
    spikes = (
        at.Entity("Spikes")
        .add(at.Transform())
        .add(at.HitVolume.box((2, 2, 2), name="spikes", active=True))
    )
    spikes.script = "spikes.py"
    at.Scene().add(spikes).save(str(tmp_path / "level.ron"))
    seen = {}

    def after(ctx):
        seen.update(dict(ctx.scene["Spikes"].attributes))

    at.run_scene(str(tmp_path / "level.ron"), headless=True, max_frames=12, update=after)
    assert seen["hits"] == "Crate;", seen
