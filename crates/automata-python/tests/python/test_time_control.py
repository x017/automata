"""Time control and input buffering (L1b): a world time scale, short
freezes, entities left out of them, timers that follow, and presses a
moment early or held for a while."""

import pytest

import automata as at
from automata import script_api as api


class Backend(api.Backend):
    def error(self, report):
        raise AssertionError(report["traceback"])

    def log(self, level, message):
        pass


class ClockBackend(Backend):
    """A driver that keeps the clock (as the engine and Oberon do)."""

    def __init__(self):
        self.state = (1.0, 0.0, 1 / 60)
        self.ops = []

    def time_state(self):
        return self.state

    def time_request(self, op):
        self.ops.append(op)


def _host(tmp_path, source, backend=None, keys=None):
    script = tmp_path / "s.py"
    script.write_text(source)
    host = api.ScriptHost(backend or Backend(), keys)
    rec = {"id": 1, "name": "Player", "script": str(script), "attrs": {}}
    return host, rec


CLOCK = """
seen = []
def start(entity, ctx):
    ctx.time.scale = 0.5
    seen.append(("asked", ctx.time.scale))
def update(entity, ctx):
    seen.append((ctx.time.frame, round(ctx.time.delta, 6), round(ctx.time.real_delta, 6),
                 ctx.time.frozen))
    if ctx.time.frame == 3:
        ctx.time.freeze(0.25)
"""


def _seen(host):
    return next(iter(host.scripts.values())).module.seen


def test_the_scale_and_a_freeze_shape_ctx_time_delta(tmp_path):
    host, rec = _host(tmp_path, CLOCK)
    for frame in range(1, 8):
        host.frame([rec], delta=0.1, elapsed=frame * 0.1, frame=frame)
    seen = _seen(host)
    assert seen[0] == ("asked", 0.5)  # read back straight away
    # Normal speed until the frame after; the 0.25 s freeze asked for on
    # frame 3 takes frames 4 and 5 whole and half of 6, which runs its
    # other half at half speed.
    assert seen[1:] == [
        (1, 0.1, 0.1, False), (2, 0.05, 0.1, False), (3, 0.05, 0.1, False),
        (4, 0.0, 0.1, True), (5, 0.0, 0.1, True), (6, 0.025, 0.1, False),
        (7, 0.05, 0.1, False),
    ]
    with pytest.raises(ValueError):
        host.ctx.time.scale = -1
    with pytest.raises(TypeError):
        host.ctx.time.scale = "fast"
    with pytest.raises(ValueError):
        host.ctx.time.freeze(float("nan"))
    host.ctx.time.scale = 1000
    assert host.ctx.time.scale == api.MAX_TIME_SCALE


def test_a_driver_with_a_clock_gets_the_changes_and_gives_the_game_seconds(tmp_path):
    backend = ClockBackend()
    host, rec = _host(tmp_path, CLOCK, backend)
    host.frame([rec], delta=1 / 60, frame=1)
    assert backend.ops == [["scale", 0.5]]
    backend.state = (0.5, 0.0, 1 / 120)
    host.frame([rec], delta=1 / 60, frame=2)
    host.frame([rec], delta=1 / 60, frame=3)
    assert backend.ops[-1] == ["freeze", 0.25]
    backend.state = (0.5, 0.25 - 1 / 60, 0.0)
    host.frame([rec], delta=1 / 60, frame=4)
    assert _seen(host)[2:] == [(2, round(1 / 120, 6), round(1 / 60, 6), False),
                               (3, round(1 / 120, 6), round(1 / 60, 6), False),
                               (4, 0.0, round(1 / 60, 6), True)]
    assert host.ctx.time.frozen_for == pytest.approx(0.25 - 1 / 60)


LEFT_OUT = """
def start(entity, ctx):
    entity.time_scale = 1.0
    entity.state["own"] = []
    ctx.after(0.25, lambda: entity.state.setdefault("fired", ctx.time.frame))
def update(entity, ctx):
    entity.state["own"].append(round(ctx.time.delta, 6))
"""

SLOWED = """
def start(entity, ctx):
    ctx.time.scale = 0.0
    entity.state["deltas"] = []
    ctx.after(0.05, lambda: entity.state.setdefault("fired", ctx.time.frame))
def update(entity, ctx):
    entity.state["deltas"].append(ctx.time.delta)
"""


def test_entities_left_out_keep_real_time_for_their_scripts_and_timers(tmp_path):
    hero = tmp_path / "hero.py"
    hero.write_text(LEFT_OUT)
    world = tmp_path / "world.py"
    world.write_text(SLOWED)
    host = api.ScriptHost(Backend())
    recs = [{"id": 1, "name": "Hero", "script": str(hero)},
            {"id": 2, "name": "World", "script": str(world)}]
    out = None
    for frame in range(1, 6):
        out = host.frame(recs, delta=0.1, frame=frame)
        if frame == 1:
            assert {"id": 1, "ts": 1.0} in out.writes
            recs[0] = dict(recs[0], ts=1.0)  # what the driver reports back
    hero_e, world_e = host.entities[1], host.entities[2]
    assert hero_e.time_scale == 1.0 and world_e.time_scale is None
    assert hero_e.state["own"] == [0.1] * 5
    assert world_e.state["deltas"] == [0.1, 0.0, 0.0, 0.0, 0.0]  # stopped from frame 2
    assert hero_e.state["fired"] == 4  # 0.3 s of real time by frame 4
    assert "fired" not in world_e.state  # its timer waits for game time
    assert out.writes == []
    hero_e.time_scale = None
    assert host._collect().writes == [{"id": 1, "ts": None}]
    with pytest.raises(ValueError):
        hero_e.time_scale = -2


BUFFER = """
log = []
def start(entity, ctx):
    ctx.settings.bind("jump", "space")
def update(entity, ctx):
    if entity.state.get("peek"):
        log.append(ctx.input.buffered("jump", 0.15, use=False))
    else:
        log.append((ctx.input.buffered("jump", 0.15, use=False),
                    ctx.input.buffered("jump", 0.15), ctx.input.buffered("jump", 0.15)))
"""


def test_buffered_presses_are_used_once_and_last_their_window(tmp_path):
    keys = api.KeySource()
    host, rec = _host(tmp_path, BUFFER, keys=keys)

    def frame(n, down=()):
        keys.update(down, (), (0.0, 0.0), False, None, None)
        host.frame([rec], delta=0.05, elapsed=n * 0.05, frame=n)

    frame(1)
    frame(2, ["space"])
    frame(3)
    log = next(iter(host.scripts.values())).module.log
    # Peeked, used, then gone.
    assert log == [(False, False, False), (True, True, False), (False, False, False)]
    # A press nobody used stays for the window (0.15 s), then expires;
    # one before any script asked still counts (a bound action).
    host.entities[1].state["peek"] = True
    log.clear()
    frame(4, ["space"])
    for n in range(5, 9):
        frame(n)
    assert log == [True, True, True, True, False]
    with pytest.raises(ValueError):
        host.ctx.input.buffered("jump", -1)


HOLD = """
log = []
def update(entity, ctx):
    log.append(round(ctx.input.held_for("fire"), 3))
    ctx.input.buffered("jump")
"""


def test_held_for_times_a_charge_up_in_real_seconds(tmp_path):
    keys = api.KeySource()
    host, rec = _host(tmp_path, HOLD, keys=keys)
    host.ctx.settings.bind("fire", "mouse_left")
    presses = [(), ("left",), ("left",), ("left",), (), ("left",)]
    for n, buttons in enumerate(presses, start=1):
        keys.update((), buttons, (0.0, 0.0), False, None, None)
        host.frame([rec], delta=0.1, elapsed=n * 0.1, frame=n)
    assert next(iter(host.scripts.values())).module.log == [0.0, 0.0, 0.1, 0.2, 0.0, 0.0]


def test_the_engine_slows_physics_and_animation_for_ctx_time(tmp_path):
    def heights(slow):
        scene = at.Scene().add(
            at.Entity("Ball").add(at.Transform(position=(0, 50, 0)))
            .add(at.RigidBody.dynamic()).add(at.Collider3D.ball(0.5))
        )
        game = at.Game(headless=True, fixed_delta=1 / 60, log_filter="error")
        game.load_scene(scene)
        seen = []

        def tick(ctx):
            seen.append((ctx.time.delta, ctx.time.game_delta, ctx.time.scale))
            if slow and ctx.time.frame == 1:
                ctx.time.scale = 0.25
                assert ctx.time.scale == 0.25
            if slow and ctx.time.frame == 10:
                ctx.time.freeze(0.05)
            if ctx.time.frame == 30:
                seen.append(ctx.scene.find("Ball").transform.position[1])
                ctx.quit()

        game.run(tick, max_frames=40)
        return seen

    normal, slowed = heights(False), heights(True)
    assert slowed[1][1] == pytest.approx(1 / 240)
    assert slowed[1][2] == pytest.approx(0.25)
    assert [s[1] for s in slowed[10:13]] == pytest.approx([0.0, 0.0, 0.0], abs=1e-6)
    assert slowed[-1] > normal[-1] + 1.0  # fell for a fraction of the time
