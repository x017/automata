"""Camera targeting (L1d): keeping a target group in frame, picking what's
nearest the middle of the screen (and in sight), stepping left and right,
and where things show on screen, for plain Python games (``Camera3D``)
and behaviour scripts (``ctx.camera``), which must agree."""

import math

import pytest

import automata as at
from automata import script_api as api


SIZE = (1280, 720)


def test_where_points_show_on_screen():
    cam = at.Camera3D(position=(0, 0, 10), target=(0, 0, 0))
    assert cam.to_screen((0, 0, 0)) == pytest.approx((640, 360))
    assert cam.to_screen((0, 0, 11)) is None  # behind
    top = math.tan(math.radians(30)) * 10
    assert cam.to_screen((0, top, 0)) == pytest.approx((640, 0), abs=1e-3)
    x, y = cam.to_screen((2, -1, 0), size=(800, 800))
    assert x > 400 and y > 400  # right and down
    with pytest.raises(ValueError):
        cam.to_screen((0, 0, 0), size=(0, 10))
    with pytest.raises(TypeError):
        cam.to_screen("nowhere")


def test_framing_a_group_and_easing_towards_it():
    cam = at.Camera3D(position=(0, 5, 10), target=(0, 0, 0))
    framed = cam.frame_group([(-6, 0, 0), (6, 0, 0)])
    assert framed.target == pytest.approx((0, 0, 0), abs=1e-5)
    for p in ((-6, 0, 0), (6, 0, 0)):
        x, y = framed.to_screen(p)
        assert 0 < x < 1280 and 0 < y < 720
    # Heavier members pull the centre; a direction is kept.
    lock = cam.frame_group([(0, 0, 0), ((0, 0, -9), 0.5)], direction=(0, 0, -1))
    assert lock.target == pytest.approx((0, 0, -3), abs=1e-5)
    assert lock.position[0] == pytest.approx(0, abs=1e-5) and lock.position[2] > 0
    near = cam.frame_group([(0, 0, 0)], min_distance=4)
    assert math.dist(near.position, near.target) == pytest.approx(4)
    assert cam.frame_group([]) == cam or cam.frame_group([]).position == cam.position
    with pytest.raises(ValueError):
        cam.frame_group([((0, 0, 0), -1)])
    half = cam.eased(framed, 4.0, 0.1)
    quarter = cam.eased(cam.eased(framed, 4.0, 0.05), 4.0, 0.05).eased(framed, 0, 1)
    assert quarter.position == pytest.approx(framed.position)  # rate 0 snaps
    assert 0 < half.position[2] - cam.position[2] < framed.position[2] - cam.position[2]


def test_picking_and_stepping():
    cam = at.Camera3D(position=(0, 1, 10), target=(0, 1, 0))
    foes = [(-3, 1, 0), (0.5, 1, 0), (4, 1, 0), (0, 1, 20), (60, 1, 0)]
    assert cam.pick(foes) == 1
    assert cam.pick(foes, current=1, step="right") == 2
    assert cam.pick(foes, current=1, step="left") == 0
    assert cam.pick(foes, current=2, step="right") is None
    assert cam.pick(foes, max_distance=10.2) == 1
    assert cam.pick(foes[3:]) is None
    assert cam.pick(foes, max_angle=170) == 1
    with pytest.raises(ValueError):
        cam.pick(foes, step="up")


class Backend(api.Backend):
    def __init__(self, hit=None):
        self.hit = hit
        self.rays = []

    def error(self, report):
        raise AssertionError(report["traceback"])

    def log(self, *a):
        pass

    def raycast(self, origin, direction, max_distance, ignore_id, layers=None, at=None):
        self.rays.append((tuple(origin), tuple(direction), max_distance, ignore_id))
        return self.hit(origin, direction, max_distance) if self.hit else None


def _host(cam=(0.0, 5.0, 10.0, 0.0, 0.0, 0.0, 60.0), hit=None, others=()):
    backend = Backend(hit)
    host = api.ScriptHost(backend)
    records = [{"id": 1, "name": "Cam", "cam": list(cam)}]
    for i, (name, p) in enumerate(others, start=2):
        records.append({"id": i, "name": name, "p": list(p)})
    host.frame(records, delta=1 / 60, frame=1)
    return host, backend


def test_scripts_agree_with_the_engine():
    foes = [("A", (-3, 1, 0)), ("B", (0.5, 1, 0)), ("C", (4, 1, 0)), ("D", (0, 1, 20))]
    host, _ = _host((0.0, 1.0, 10.0, 0.0, 1.0, 0.0, 60.0), others=foes)
    cam = host.ctx.camera
    engine = at.Camera3D(position=(0, 1, 10), target=(0, 1, 0))
    for _, p in foes[:3]:
        assert cam.to_screen(p) == pytest.approx(engine.to_screen(p), abs=1e-3)
    assert cam.to_screen(host.ctx.scene.find("B")) == pytest.approx(engine.to_screen((0.5, 1, 0)))
    assert cam.to_screen((0, 1, 11)) is None
    points = [p for _, p in foes]
    for kw in ({}, {"current": 1, "step": "right"}, {"current": 1, "step": "left"},
               {"current": 2, "step": "right"}, {"max_distance": 10.2}, {"max_angle": 5}):
        script_kw = dict(kw)
        if "current" in kw:
            script_kw["current"] = points[kw["current"]]
        got = cam.pick(points, in_sight=False, **script_kw)
        want = engine.pick(points, **kw)
        assert (None if got is None else points.index(got)) == want, kw
    # Entities and names come back as given.
    b = host.ctx.scene.find("B")
    assert cam.pick([host.ctx.scene.find("A"), b], in_sight=False) is b
    assert cam.pick(["A", "C", "nobody"], in_sight=False) == "A"
    assert cam.pick(["A", "B", "C"], current="B", step="right", in_sight=False) == "C"
    with pytest.raises(ValueError):
        cam.pick(points, step="sideways")

    group = [(-6, 0, 0), ((6, 0, 0), 2.0, 1.5), "B"]
    cam.frame(group, smooth=0)
    framed = engine.frame_group([(-6, 0, 0), ((6, 0, 0), 2.0, 1.5), (0.5, 1, 0)])
    assert cam.position == pytest.approx(framed.position, abs=1e-3)
    assert cam.target == pytest.approx(framed.target, abs=1e-3)


def test_smoothing_slides_and_look_at_eases():
    host, _ = _host(others=[("P", (0, 0, 0)), ("Q", (20, 0, 0))])
    cam = host.ctx.camera
    start = cam.position
    cam.frame(["P", "Q"], smooth=6.0)
    moved = cam.position
    goal = at.Camera3D(position=(0, 5, 10), target=(0, 0, 0)).frame_group(
        [(0, 0, 0), (20, 0, 0)])
    k = 1 - math.exp(-6.0 / 60)
    for i in range(3):
        assert moved[i] == pytest.approx(start[i] + (goal.position[i] - start[i]) * k, abs=1e-4)
    cam.look_at((10, 0, 0), smooth=0)
    assert cam.target == pytest.approx((10, 0, 0))
    cam.look_at("P", smooth=6.0)
    assert 0 < cam.target[0] < 10
    cam.frame(["nobody"])  # a group that's gone leaves the camera be
    assert cam.target[0] > 0


def test_line_of_sight_and_what_to_ignore():
    # A wall at z = 5 hides everything behind it, except where the player
    # (id 2, at z = 7) stands in the way.
    def hit(origin, direction, max_distance):
        if origin[2] > 7.05:
            t = (origin[2] - 7.0) / -direction[2] if direction[2] < 0 else None
            if t is not None and t <= max_distance and abs(origin[0] + direction[0] * t) < 0.5:
                return (2, [0, 1, 7], [0, 0, 1], t)
        if origin[2] > 5 and direction[2] < 0:
            t = (origin[2] - 5.0) / -direction[2]
            x = origin[0] + direction[0] * t
            if t <= max_distance and x < 1.0:
                return (9, [x, 1, 5], [0, 0, 1], t)
        return None

    others = [("Player", (0, 1, 7)), ("Hidden", (-2, 1, 0)), ("Open", (3, 1, 0)),
              ("Front", (0, 1, 6))]
    host, backend = _host((0.0, 1.0, 10.0, 0.0, 1.0, 0.0, 60.0), hit=hit, others=others)
    cam = host.ctx.camera
    player = host.ctx.scene.find("Player")
    assert cam.pick(["Hidden", "Open"]) == "Open"
    assert cam.can_see("Open") and not cam.can_see("Hidden")
    # The player blocks the one straight ahead, unless it's ignored.
    assert not cam.can_see("Front")
    assert cam.can_see("Front", ignore=[player])
    assert cam.pick(["Front", "Open"], ignore=player) == "Front"
    assert not cam.can_see("nobody")
    assert backend.rays and all(r[3] == 1 for r in backend.rays)  # never the camera


SCENE_SCRIPT = """
def start(entity, ctx):
    entity.state["lock"] = None

def update(entity, ctx):
    cam = ctx.camera
    foes = [e for e in ("Left", "Middle", "Right", "Behind_wall")]
    if ctx.time.frame == 2:
        entity.state["lock"] = cam.pick(foes)
        entity.attributes["first"] = entity.state["lock"] or ""
    if ctx.time.frame == 3:
        entity.state["lock"] = cam.pick(foes, current=entity.state["lock"], step="right")
        entity.attributes["stepped"] = entity.state["lock"] or ""
    if ctx.time.frame == 4:
        entity.attributes["hidden_seen"] = cam.can_see("Behind_wall")
        x, y = cam.to_screen("Middle")
        entity.attributes["middle_x"] = round(x)
    if ctx.time.frame >= 5:
        cam.frame(["Left", "Right"], smooth=0)
        entity.attributes["fits"] = all(
            0 < cam.to_screen(n)[0] < ctx.hud.size[0] for n in ("Left", "Right"))
"""


def test_scene_scripts_pick_through_real_physics(tmp_path):
    (tmp_path / "aim.py").write_text(SCENE_SCRIPT)
    cam = at.Entity("Cam").add(at.Camera3D(position=(0, 1, 10), target=(0, 1, 0)))
    cam.script = "aim.py"
    scene = at.Scene().add(cam)
    for name, x, z in (("Left", -3, 0), ("Middle", 0.4, 0), ("Right", 4, 0), ("Behind_wall", -1, -6)):
        scene.add(at.Entity(name).add(at.Transform(position=(x, 1, z)))
                  .add(at.Collider3D.cuboid(0.6, 1.8, 0.6)))
    scene.add(at.Entity("Wall").add(at.Transform(position=(-1, 1, -4)))
              .add(at.Collider3D.cuboid(2, 3, 0.2)))
    scene.save(str(tmp_path / "level.ron"))
    seen = {}

    def after(ctx):
        seen.update(dict(ctx.scene["Cam"].attributes))

    at.run_scene(str(tmp_path / "level.ron"), headless=True, max_frames=8, update=after)
    assert seen["first"] == "Middle" and seen["stepped"] == "Right", seen
    assert seen["hidden_seen"] is False
    assert seen["fits"] is True
    assert abs(seen["middle_x"] - 640) < 80
