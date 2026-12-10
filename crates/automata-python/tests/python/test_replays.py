"""Replays (H3b): ``ctx.replay`` records a run's input, not its state, to a
small ``.replay`` file and plays it back exactly; ``ctx.run`` is the
engine's side (the exact clock, fed time steps and vehicle controls, and
starting the simulation over). Replays from another build are refused.
What scripts see is held to Oberon's Play by
``tests/script_conformance/replays``; Oberon's own recording and playback
are tested in ``crates/oberon/src/replay.rs``."""

import gzip
import json
import os

import automata as at
import pytest
from automata import scripting
from automata import script_api as api

BALL = """
def start(entity, ctx):
    entity.attributes["rolls"] = 0
    entity.attributes["coins"] = ctx.save.get("coins", 0)

def update(entity, ctx):
    a = entity.attributes
    if ctx.input.pressed("d"):
        ctx.physics.apply_impulse(entity, (0.3, 0, 0))
    if ctx.input.just_pressed("space"):
        ctx.physics.apply_impulse(entity, (0, 4, 0))
    if ctx.time.frame % 20 == 0:
        a["rolls"] = (a["rolls"] * 7 + ctx.random.randint(0, 99)) % 1000003
    a["clock"] = ctx.time.elapsed
    a["drift"] = ctx.replay.drift or 0
"""


def _project(tmp_path, script=BALL):
    (tmp_path / "build.ron").write_text('BuildConfig(name: "Replays")\n')
    (tmp_path / "scripts").mkdir(exist_ok=True)
    (tmp_path / "scripts" / "ball.py").write_text(script)
    ball = (at.Entity("Ball").add(at.Transform(position=(0, 1, 0))).add(at.RigidBody.dynamic())
            .add(at.Collider3D.ball(0.5)))
    ball.script = "scripts/ball.py"
    floor = at.Entity("Floor").add(at.Transform(position=(0, -0.5, 0))).add(
        at.Collider3D.cuboid(40, 1, 40))
    at.Scene().add(floor).add(ball).save(str(tmp_path / "level.ron"))
    return str(tmp_path / "level.ron")


@pytest.fixture
def keys(monkeypatch):
    """Scripted key presses for headless runs: `keys.plan(frame) -> held`.
    Held keys only count while `keys.live` is on (playback turns it off,
    to show the replay's input drives the run)."""

    class Keys:
        frame = 0
        live = True

        @staticmethod
        def plan(n):
            held = set()
            if 10 <= n <= 40:
                held.add("d")
            if n in (50, 51):
                held.add("space")
            return held

    k = Keys()

    def held(n):
        return k.plan(n) if k.live else set()

    def sample(self):
        now, before = held(k.frame), held(k.frame - 1)
        return sorted(now), sorted(now - before), sorted(before - now), [], [], []

    monkeypatch.setattr(scripting._EngineKeys, "sample_keys", sample)
    monkeypatch.setattr(scripting._EngineKeys, "key_down", lambda self, n: n in held(k.frame))
    monkeypatch.setattr(scripting._EngineKeys, "key_pressed",
                        lambda self, n: n in held(k.frame) - held(k.frame - 1))
    monkeypatch.setattr(scripting._EngineKeys, "key_released",
                        lambda self, n: n in held(k.frame - 1) - held(k.frame))
    return k


def _run(path, keys, frames, **kw):
    """Runs `path` headless; returns each frame's (frame, position, rolls,
    physics hash) after the scripts."""
    seen = []

    def after(ctx):
        keys.frame = ctx.time.frame + 1
        ball = ctx.scene["Ball"]
        seen.append((ctx.time.frame, ball.transform.position, ball.attributes.get("rolls"),
                     ctx.physics.hash()))

    keys.frame = 1
    at.run_scene(path, headless=True, fixed_delta=1 / 60, max_frames=frames, update=after,
                 log_filter="error", **kw)
    return seen


def test_a_recorded_run_plays_back_exactly(tmp_path, keys):
    path = _project(tmp_path)
    recorded = _run(path, keys, 120, record="replays/run.replay")
    file = tmp_path / "replays" / "run.replay"
    assert file.is_file()
    assert file.stat().st_size < 2000, "input, not state: a small file"
    info = at.replay_info(str(file))
    assert info["frames"] == 120 and info["scene"] == "level.ron"
    assert info["seconds"] == pytest.approx(2.0, abs=1e-6)
    assert info["runner"] == f"run_scene {at.__version__}" and info["windowed"] is False
    assert info["build"] == at.build_hash(str(tmp_path))
    assert recorded[-1][1][0] > 1.0, "the held key pushed the ball"

    keys.live = False  # the replay's input drives it, not the keyboard
    played = _run(path, keys, 121, replay=str(file))
    # The replay starts over on its first frame; its frames follow.
    assert [s[1:] for s in played[1:]] == [s[1:] for s in recorded]
    unplayed = _run(path, keys, 120)
    assert unplayed[-1][1] != recorded[-1][1], "without the replay the run differs"


def test_the_file_is_gzip_json_with_the_build_and_delta_ticks(tmp_path, keys):
    path = _project(tmp_path)
    _run(path, keys, 90, record="r.replay")
    with gzip.open(tmp_path / "r.replay", "rt", encoding="utf-8") as f:
        data = json.load(f)
    assert data["automata_replay"] == api.REPLAY_FORMAT
    assert set(data) >= {"build", "runner", "scene", "seed", "frames", "store", "checks", "ticks"}
    assert data["frames"] == 90
    assert [c[0] for c in data["checks"]] == [60]
    # Unchanged frames are stored as a count: far fewer entries than frames.
    assert len(data["ticks"]) < 20, data["ticks"]
    assert any(t.get("k") == ["d"] for t in data["ticks"] if isinstance(t, dict))


def test_another_build_is_refused_with_a_clear_message(tmp_path, keys):
    path = _project(tmp_path)
    _run(path, keys, 30, record="r.replay")
    (tmp_path / "scripts" / "ball.py").write_text(BALL + "\n# tuned\n")
    with pytest.raises(at.ReplayError, match="another build of the game") as err:
        _run(path, keys, 3, replay="r.replay")
    assert "only plays on the build that made it" in str(err.value)
    # Files that aren't part of the game don't change the build.
    (tmp_path / "scripts" / "ball.py").write_text(BALL)
    (tmp_path / "replays").mkdir(exist_ok=True)
    (tmp_path / "replays" / "other.replay").write_bytes(b"x")
    (tmp_path / ".oberon").mkdir(exist_ok=True)
    (tmp_path / ".oberon" / "cache.bin").write_bytes(b"x")
    _run(path, keys, 3, replay="r.replay")

    # Another runner's replay (Oberon's Play) is refused too.
    data = api.read_replay(str(tmp_path / "r.replay"))
    data["runner"] = "oberon 0.1.0"
    with gzip.open(tmp_path / "o.replay", "wt", encoding="utf-8") as f:
        json.dump(data, f)
    with pytest.raises(at.ReplayError, match="recorded in oberon"):
        _run(path, keys, 3, replay="o.replay")
    (tmp_path / "junk.replay").write_text("not a replay")
    with pytest.raises(at.ReplayError, match="isn't a replay"):
        _run(path, keys, 3, replay="junk.replay")
    with pytest.raises(FileNotFoundError):
        _run(path, keys, 3, replay="missing.replay")


def test_scripts_save_and_play_mid_run_and_hear_when_it_ends(tmp_path, keys):
    script = BALL + """
    if ctx.time.frame == 60 and not ctx.replay.playing and not ctx.save.get("played"):
        ctx.save["played"] = True
        ctx.replay.save("replays/mid.replay")
        ctx.replay.play("replays/mid.replay")
"""
    script = script.replace(
        'def start(entity, ctx):\n',
        'def start(entity, ctx):\n'
        '    ctx.subscribe("replay:ended",\n'
        '                  lambda m: entity.attributes.__setitem__("ended", m.data))\n',
        1,
    )
    path = _project(tmp_path, script)
    # (A save folder inside the project must be hidden: saves aren't part
    # of the build.)
    ended = []

    def after(ctx):
        keys.frame = ctx.time.frame + 1
        ball = ctx.scene["Ball"]
        seen.append((ctx.time.frame, ball.transform.position, ball.attributes.get("rolls"),
                     ctx.physics.hash()))
        ended.append(ball.attributes.get("ended"))

    seen = []
    keys.frame = 1
    at.run_scene(path, headless=True, fixed_delta=1 / 60, max_frames=140, update=after,
                 log_filter="error", save_dir=str(tmp_path / ".saves"))
    # 60 frames, then the replay of those 60 (from a fresh start), then on.
    first, replayed = seen[:59], seen[60:119]
    assert [s[1:] for s in replayed] == [s[1:] for s in first]
    assert ended[118] is None and ended[-1].endswith("mid.replay")
    saved = json.loads((tmp_path / ".saves" / "saves" / "default.json").read_text())
    assert saved["data"]["played"] is True


def test_saves_come_from_the_replay_not_the_disk(tmp_path, keys):
    path = _project(tmp_path)
    saves = tmp_path / ".saves"
    (saves / "saves").mkdir(parents=True)
    (saves / "saves" / "default.json").write_text(
        json.dumps({"format": 1, "saved_at": 0.0, "data": {"coins": 7}}))
    coins = []

    def after(ctx):
        keys.frame = ctx.time.frame + 1
        coins.append(ctx.scene["Ball"].attributes.get("coins"))

    keys.frame = 1
    at.run_scene(path, headless=True, fixed_delta=1 / 60, max_frames=5, update=after,
                 log_filter="error", save_dir=str(saves), record="r.replay")
    assert coins[-1] == 7
    data = api.read_replay(str(tmp_path / "r.replay"))
    assert "saves/default.json" in data["store"]
    (saves / "saves" / "default.json").write_text(
        json.dumps({"format": 1, "saved_at": 0.0, "data": {"coins": 99}}))
    coins.clear()
    keys.frame = 1
    at.run_scene(path, headless=True, fixed_delta=1 / 60, max_frames=6, update=after,
                 log_filter="error", save_dir=str(saves), replay="r.replay")
    assert coins[-1] == 7, "the replay starts from the saves it was recorded with"
    on_disk = json.loads((saves / "saves" / "default.json").read_text())
    assert on_disk["data"]["coins"] == 99, "playback doesn't write the player's saves"


def test_a_nondeterministic_game_reports_where_it_drifted(tmp_path, keys):
    # Something the replay can't know: how many times the game has run
    # (kept in a file beside the game, not in it). The recording pushes the
    # ball up; every playback, running a different number of times, pushes
    # it down.
    runs = tmp_path / "runs.txt"
    game = tmp_path / "game"
    game.mkdir()
    script = BALL + f"""
    if ctx.time.frame == 30:
        import pathlib as _p
        _runs = _p.Path({str(runs)!r})
        _n = int(_runs.read_text()) if _runs.exists() else 0
        _runs.write_text(str(_n + 1))
        ctx.physics.apply_impulse(entity, (0, 2, 0) if _n == 0 else (0, -1, 0))
"""
    path = _project(game, script)
    _run(path, keys, 130, record="r.replay")
    drifts = []
    for _ in range(2):
        seen = []

        def after(ctx):
            keys.frame = ctx.time.frame + 1
            seen.append(ctx.scene["Ball"].attributes.get("drift"))

        keys.frame = 1
        at.run_scene(path, headless=True, fixed_delta=1 / 60, max_frames=131, update=after,
                     log_filter="error", replay="r.replay")
        drifts.append(seen[-1])
    assert drifts == [60, 60], "off the replay's script, it drifts by the first check"


def test_ctx_run_feeds_time_steps_and_vehicle_controls_and_restarts():
    car = at.Vehicle.four_wheels(1.2, 1.8, 0.3, 0.3)
    scene = (at.Scene()
             .add(at.Entity("Ground").add(at.Transform(position=(0, -0.5, 0)))
                  .add(at.Collider3D.cuboid(400, 1, 400)))
             .add(at.Entity("Kart").add(at.Transform(position=(0, 0.7, 0)))
                  .add(at.RigidBody.dynamic()).add(at.Collider3D.cuboid(1.2, 0.4, 2.0)).add(car)))
    g = at.Game(headless=True, fixed_delta=1 / 60, log_filter="error")
    g.load_scene(scene)
    seen = []

    @g.update
    def step(ctx):
        run = ctx.run
        n = ctx.time.frame
        seen.append((n, run.delta_ns, ctx.time.delta, run.drive, ctx.physics.step,
                     ctx.scene["Kart"].transform.position[2], run.windowed, run.skipped))
        if n == 5:
            run.feed(5_000_000)
        if 10 <= n < 100:
            run.feed(None, (1.0, 0.0, 0.0), True)
        if n == 120:
            run.restart()
            ctx.scene.load(scene)

    g.run(max_frames=125)
    by = {s[0]: s for s in seen}
    assert by[3][1] == 16_666_668 and by[3][3] is None and by[3][6] is False
    assert by[6][1] == 5_000_000 and by[6][2] == pytest.approx(0.005)
    assert by[11][3] == pytest.approx((1.0, 0.0, 0.0)), "the fed controls drove it"
    assert by[100][5] < -2.0, "headless, only the feed drives the kart"
    assert by[110][3] is None
    assert by[121][4] < by[120][4], "the simulation started over"
    assert by[122][5] == pytest.approx(0.0, abs=0.2)
    assert not any(s[7] for s in seen)


def test_replays_need_a_runner_and_say_where_they_are():
    host = api.ScriptHost(api.Backend(), api.KeySource())
    r = host.ctx.replay
    assert not r.recording and not r.playing and r.frame == 0 and r.length is None
    assert repr(r) == "Replay(idle, frame=0)"
    with pytest.raises(RuntimeError, match="need a runner"):
        r.record()


def test_the_build_hash_follows_the_project_files(tmp_path):
    (tmp_path / "game.json").write_text("{}")
    (tmp_path / "a.py").write_text("x = 1\n")
    sub = tmp_path / "levels"
    sub.mkdir()
    assert api.project_root(str(sub)) == str(tmp_path)
    first = at.build_hash(str(tmp_path))
    assert len(first) == 16 and first == at.build_hash(str(tmp_path))
    (tmp_path / "__pycache__").mkdir()
    (tmp_path / "__pycache__" / "a.pyc").write_bytes(b"x")
    (tmp_path / "notes.log").write_text("x")
    assert at.build_hash(str(tmp_path)) == first
    (tmp_path / "a.py").write_text("x = 2\n")
    assert at.build_hash(str(tmp_path)) != first
    os.rename(tmp_path / "a.py", tmp_path / "b.py")
    assert at.build_hash(str(tmp_path)) not in (first,)


def test_ctx_run_works_in_stepped_runs_as_on_the_web():
    from automata import _core
    _core._use_stepped_runs(True)
    try:
        scene = at.Scene().add(at.Entity("Ball").add(at.Transform(position=(0, 5, 0)))
                               .add(at.RigidBody.dynamic()).add(at.Collider3D.ball(0.5)))
        game = at.Game(title="stepped", target_fps=None, log_filter="error")
        game.load_scene(scene)
        seen = []

        def update(ctx):
            seen.append((ctx.time.frame, ctx.run.delta_ns, ctx.run.windowed, ctx.physics.step))
            ctx.run.feed(50_000_000)
            if ctx.time.frame == 4:
                ctx.run.restart()

        game.run(update, max_frames=8)
        while _core.step_running_game():
            pass
    finally:
        _core._use_stepped_runs(False)
    by = {f: rest for f, *rest in seen}
    assert by[3][0] == 50_000_000 and by[3][1] is True
    assert by[6][2] < by[4][2], "the simulation started over"
