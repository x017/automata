"""The shared behaviour-script layer (`automata.script_api`) on its own.

The same module runs Oberon's Play mode (as `_automata_script_api.py` next
to the bridge) and `run_scene`; these tests drive it with plain dict records,
the way the bridge does.
"""

import os
import time

import pytest

from automata import script_api as api


class Backend(api.Backend):
    def __init__(self):
        self.errors = []
        self.logs = []

    def error(self, report):
        self.errors.append(report)

    def log(self, level, message):
        self.logs.append((level, message))


def write(path, text):
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)


def test_key_aliases_and_edges():
    keys = api.KeySource()
    inp = api.Input(keys)
    keys.update(["shift_right", "arrow_left"])
    assert inp.pressed("shift") and inp.pressed("Shift")
    assert inp.just_pressed("left")
    assert inp.axis("left", "right") == -1.0
    keys.update(["shift_right"])
    assert inp.just_released("left") and not inp.just_pressed("shift")


def test_writes_are_shared_and_returned(tmp_path):
    script = tmp_path / "hit.py"
    write(script, "def update(entity, ctx):\n    ctx.scene['P'].attributes['hp'] -= 1\n")
    host = api.ScriptHost(Backend())
    records = [{"id": 1, "name": "P", "attrs": {"hp": 10}}] + [
        {"id": 10 + i, "name": f"D{i}", "script": str(script)} for i in range(3)
    ]
    out = host.frame(records, delta=0.016, frame=1)
    assert out.writes == [{"id": 1, "attrs": {"hp": 7}}]


def test_attributes_set_to_what_they_were_write_nothing(tmp_path):
    script = tmp_path / "keep.py"
    write(script, "def update(entity, ctx):\n"
                  "    a = entity.attributes\n"
                  "    a['hp'] = a['hp']\n"
                  "    a['tint'] = (1.0, 0.0, 0.0)\n"
                  "    a['n'] = ctx.time.frame and 2\n")
    host = api.ScriptHost(Backend())
    rec = {"id": 1, "name": "P", "script": str(script),
           "attrs": {"hp": 10, "tint": [1.0, 0.0, 0.0], "n": 0}}
    # Frame 0 sets n to 0, as it was: nothing goes back.
    assert host.frame([rec], frame=0).writes == []
    # Frame 1 sets n to 2: the attributes go back, all of them.
    assert host.frame([rec], frame=1).writes == [
        {"id": 1, "attrs": {"hp": 10, "tint": (1.0, 0.0, 0.0), "n": 2}}]
    # The same number as another type is a change (1 isn't 1.0 or True).
    for old in (2.0, True):
        rec = dict(rec, attrs={"hp": 10, "tint": [1.0, 0.0, 0.0], "n": old})
        assert host.frame([rec], frame=1).writes[0]["attrs"]["n"] == 2
    # So is a removed attribute.
    drop = tmp_path / "drop.py"
    write(drop, "def update(entity, ctx):\n    del entity.attributes['hp']\n")
    host = api.ScriptHost(Backend())
    rec = {"id": 1, "name": "P", "script": str(drop), "attrs": {"hp": 10}}
    assert host.frame([rec], frame=2).writes == [{"id": 1, "attrs": {}}]


def test_errors_report_once_without_runner_frames(tmp_path):
    script = tmp_path / "bad.py"
    write(script, "def update(entity, ctx):\n    1 / 0\n")
    backend = Backend()
    host = api.ScriptHost(backend, on_error="report", internal_files=[__file__])
    for f in range(3):
        host.frame([{"id": 1, "name": "E", "script": str(script)}], frame=f + 1)
    assert len(backend.errors) == 1
    report = backend.errors[0]
    assert report["line"] == 2 and report["file"] == str(script)
    assert "ZeroDivisionError" in report["traceback"]
    assert "script_api.py" not in report["traceback"]


def test_hot_reload_picks_up_edits(tmp_path):
    script = tmp_path / "s.py"
    write(script, "def update(entity, ctx):\n    entity.attributes['v'] = 1\n")
    host = api.ScriptHost(Backend(), hot_reload=True)
    rec = [{"id": 1, "name": "E", "script": str(script)}]
    assert host.frame(rec, elapsed=0.0).writes[0]["attrs"] == {"v": 1}
    write(script, "def update(entity, ctx):\n    entity.attributes['v'] = 2\n")
    later = time.time() + 5
    os.utime(script, (later, later))
    assert host.frame(rec, elapsed=1.0).writes[0]["attrs"] == {"v": 2}


def test_engine_extras_explain_themselves(tmp_path):
    script = tmp_path / "q.py"
    write(script, "def update(entity, ctx):\n    ctx.quit()\n")
    backend = Backend()
    host = api.ScriptHost(backend, on_error="report")
    host.frame([{"id": 1, "name": "E", "script": str(script)}])
    assert "ctx.quit isn't available here" in backend.errors[0]["msg"]


def test_hud_text_items_and_validation():
    hud = api.Hud()
    hud.text("100%", 10, 20, size=26, shadow=True)
    hud.text("Hi", 5, 5, align="Centre", outline=(1, 0, 0, 1), shadow=False)
    first, second = hud._items
    assert first == {"k": "text", "text": "100%", "x": 10.0, "y": 20.0, "size": 26.0,
                     "c": [1.0, 1.0, 1.0, 1.0], "align": "left", "shadow": [0.0, 0.0, 0.0, 0.6]}
    assert second["align"] == "center" and second["outline"] == [1.0, 0.0, 0.0, 1.0]
    assert "shadow" not in second
    for bad in ({"align": "middle"}, {"size": 0}, {"size": float("nan")}):
        try:
            hud.text("x", 0, 0, **bad)
        except ValueError:
            continue
        raise AssertionError(f"accepted {bad}")


def _anim(events, clip="Run"):
    return {"clip": clip, "time": 0.0, "len": 1.0, "playing": True, "speed": 1.0,
            "loop": True, "clips": [clip], "lens": [1.0], "rm": False, "ev": events}


def test_channels_match_exactly_or_with_wildcards():
    host = api.ScriptHost(Backend())
    got = []
    host.ctx.subscribe("Player:hit", lambda m: got.append(("exact", m.channel, m.data)))
    host.ctx.subscribe("*:hit", lambda m: got.append(("any", m.channel, m.data)))
    host.ctx.subscribe("Enemy_?:*", lambda m: got.append(("enemy", m.channel, m.data)))
    assert host.ctx.publish("Player:hit", 5) == 2
    assert host.ctx.publish("Enemy_1:hit", 1) == 2
    assert host.ctx.publish("player:hit") == 1, "names are case-sensitive"
    assert host.ctx.publish("Enemy_12:hit") == 1
    assert got[:2] == [("exact", "Player:hit", 5), ("any", "Player:hit", 5)]
    assert ("enemy", "Enemy_1:hit", 1) in got


def test_subscribing_again_is_harmless_and_cancel_stops_delivery(tmp_path):
    script = tmp_path / "listener.py"
    write(script, (
        "def heard(msg):\n"
        "    msg.data.append('heard')\n"
        "\n"
        "def update(entity, ctx):\n"
        "    ctx.subscribe('bell', heard)\n"
    ))
    host = api.ScriptHost(Backend())
    rec = [{"id": 1, "name": "L", "script": str(script)}]
    for f in range(3):
        host.frame(rec, frame=f)
    log = []
    assert host.ctx.publish("bell", log) == 1 and log == ["heard"]
    (sub,) = host._subs
    assert sub.owner.name == "L" and "heard" in repr(sub)
    assert host.ctx.unsubscribe(sub) == 1 and host.ctx.publish("bell", log) == 0
    # The entity leaving ends its subscriptions.
    host.frame(rec, frame=4)
    assert len(host._subs) == 1
    host.frame([], frame=5)
    assert host._subs == []


def test_subscribers_follow_hot_reloads_and_errors_blame_their_script(tmp_path):
    script = tmp_path / "s.py"
    write(script, (
        "def heard(msg):\n"
        "    msg.data.append(1)\n"
        "\n"
        "def start(entity, ctx):\n"
        "    ctx.subscribe('ping', heard)\n"
    ))
    backend = Backend()
    host = api.ScriptHost(backend, on_error="report", hot_reload=True)
    rec = [{"id": 1, "name": "E", "script": str(script)}]
    host.frame(rec, elapsed=0.0)
    log = []
    host.ctx.publish("ping", log)
    write(script, (
        "def heard(msg):\n"
        "    msg.data.append(2)\n"
        "    1 / 0\n"
        "\n"
        "def start(entity, ctx):\n"
        "    ctx.subscribe('ping', heard)\n"
    ))
    later = time.time() + 5
    os.utime(script, (later, later))
    host.frame(rec, elapsed=1.0)
    host.ctx.publish("ping", log)
    host.ctx.publish("ping", log)
    assert log == [1, 2], "the new version runs, then pauses with its script"
    (report,) = backend.errors
    assert report["file"] == str(script) and report["line"] == 3
    assert "subscriber of 'ping' (E)" in report["msg"]


def test_animation_events_reach_on_animation_event_and_channels(tmp_path):
    script = tmp_path / "steps.py"
    write(script, (
        "def start(entity, ctx):\n"
        "    entity.state['heard'] = []\n"
        "\n"
        "def on_animation_event(entity, ctx, name):\n"
        "    entity.state['heard'].append(name)\n"
    ))
    host = api.ScriptHost(Backend())
    channel = []
    host.ctx.subscribe("*:animation:*", lambda m: channel.append(
        (m.channel, m.entity.name, m.event, m.clip)))

    def frame(events, f):
        host.frame([{"id": 3, "name": "Runner", "script": str(script), "anim": _anim(events)}],
                   frame=f)

    frame([], 0)
    frame([[1, "Run", "footstep"]], 1)
    # Events stay in the record for a while; each is delivered once.
    frame([[1, "Run", "footstep"], [2, "Run", "footstep"], [3, "Run", "end"]], 2)
    frame([[1, "Run", "footstep"], [2, "Run", "footstep"], [3, "Run", "end"]], 3)
    runner = host.ctx.scene["Runner"]
    assert runner.state["heard"] == ["footstep", "footstep", "end"]
    assert channel[0] == ("Runner:animation:footstep", "Runner", "footstep", "Run")
    assert [c[0] for c in channel] == [
        "Runner:animation:footstep", "Runner:animation:footstep", "Runner:animation:end"]
    # A fresh animator (its numbers start over) is noticed.
    frame([[1, "Run", "jump"]], 4)
    assert runner.state["heard"][-1] == "jump"


def test_root_motion_reads_and_writes():
    host = api.ScriptHost(Backend())
    host.frame([{"id": 1, "name": "R", "anim": _anim([])}])
    anim = host.ctx.scene["R"].animation
    assert anim.root_motion is False
    anim.root_motion = True
    assert anim.root_motion is True
    out = host._collect()
    assert out.writes == [{"id": 1, "anim": [["root_motion", True]]}]


def _keyed_host():
    host = api.ScriptHost(Backend())
    host.frame([
        {"id": 1, "name": "Player", "p": [1, 2, 3], "attrs": {"health": 10, "team": "red"},
         "anim": _anim([], clip="Run")},
        {"id": 2, "name": "Enemy_1", "attrs": {"health": 3}, "anim": _anim([], clip="Idle")},
        {"id": 3, "name": "Enemy_2", "attrs": {"health": 5}},
        {"id": 4, "name": "Crate"},
        {"id": 5, "name": "Crate"},
    ])
    return host


def test_keys_read_and_write_engine_state():
    host = _keyed_host()
    ctx = host.ctx
    assert ctx.get("Player:animation:clip") == "Run"
    assert ctx.get("Player:attr:health") == 10
    assert ctx.get("Player:transform:position") == (1.0, 2.0, 3.0)
    assert ctx.get("Player:transform:rotation_euler") == (0.0, 0.0, 0.0)
    assert ctx.get("Player") is ctx.scene["Player"]
    assert ctx.get("Player:animation").clip == "Run"
    ctx.set("Player:animation:speed", 1.5)
    ctx.set("Player:attr:health", 7)
    ctx.set("Player:transform:position", (0, 1, 0))
    ctx.set("Player:animation:clip", "Run")  # the clip that's playing: keeps going
    # Reads see the writes, which go out like any others.
    assert ctx.get("Player:animation:speed") == 1.5 and ctx.get("Player:attr:health") == 7
    (w,) = [w for w in host._collect().writes if w["id"] == 1]
    assert w["p"] == (0.0, 1.0, 0.0) and w["attrs"]["health"] == 7
    assert ["speed", 1.5] in w["anim"] and w["anim"][-1][:2] == ["play", "Run"]


def test_scan_and_keys_take_wildcards_and_skip_what_is_missing():
    ctx = _keyed_host().ctx
    assert [a.clip for a in ctx.scan("Enemy_*:animation")] == ["Idle"]
    assert ctx.scan("Enemy_*:attr:health") == [3, 5]
    assert ctx.keys("Enemy_?:attr:*") == ["Enemy_1:attr:health", "Enemy_2:attr:health"]
    assert ctx.keys("Player:*") == ["Player:animation", "Player:transform", "Player:attr"]
    assert len(ctx.scan("Crate")) == 2, "scan returns every entity with the name"
    assert ctx.scan("Ghost_*:attr:health") == []
    for anim in ctx.scan("*:animation"):
        anim.speed = 2.0
    assert ctx.get("Enemy_1:animation:speed") == 2.0


def test_wrong_keys_explain_themselves():
    ctx = _keyed_host().ctx

    def error(fn, *args):
        with pytest.raises((KeyError, ValueError, AttributeError)) as info:
            fn(*args)
        return str(info.value)

    assert "did you mean 'Player'" in error(ctx.get, "Playr:animation:clip")
    assert "did you mean 'animation'" in error(ctx.get, "Player:animaton:clip")
    assert "did you mean 'speed'" in error(ctx.get, "Player:animation:sped")
    assert "did you mean 'health'" in error(ctx.get, "Player:attr:helth")
    assert "did you mean 'health'" in error(ctx.scan, "Enemy_*:attr:helth")
    assert "2 entities are called 'Crate'" in error(ctx.get, "Crate:transform:position")
    assert "has no Animation" in error(ctx.get, "Enemy_2:animation:clip")
    assert "read-only" in error(ctx.set, "Player:animation:duration", 3)
    assert "add new ones" in error(ctx.set, "Player:attr:mana", 3)
    assert "wildcard" in error(ctx.get, "Enemy_*:attr:health")
    assert "isn't a key" in error(ctx.get, "a:b:c:d")
    with pytest.raises(KeyError):
        ctx.get("Player:animation:nope")  # a KeyError, so `except KeyError` works


def test_refs_look_their_key_up_on_every_use():
    host = _keyed_host()
    anim = host.ctx.ref("Player:animation")
    health = host.ctx.ref("Player:attr:health")
    assert anim.clip == "Run" and health.value == 10
    host.frame([{"id": 1, "name": "Player", "attrs": {"health": 4},
                 "anim": _anim([], clip="Walk")}])
    assert anim.clip == "Walk" and health.get() == 4, "next frame's values"
    health.value = 9
    anim.speed = 0.5
    assert host.ctx.get("Player:attr:health") == 9 and anim.speed == 0.5
    host.frame([])
    with pytest.raises(KeyError, match="'Player' is gone"):
        anim.play("Run")


def test_a_despawned_twin_frees_the_name(tmp_path):
    script = tmp_path / "pop.py"
    write(script, "def update(entity, ctx):\n    entity.despawn()\n")
    host = api.ScriptHost(Backend())
    host.frame([{"id": 1, "name": "Coin", "script": str(script)},
                {"id": 2, "name": "Coin", "attrs": {"v": 1}}])
    assert host.ctx.get("Coin:attr:v") == 1


class SpawningBackend(Backend):
    """Makes spawned entities the way a driver would: ids from 100 up."""

    def __init__(self, base):
        super().__init__()
        self.base = base
        self.made = {}  # driver id -> record
        self.answers = []
        self.next_id = 100
        self.hit = None

    def base_dir(self):
        return self.base

    def run(self, out):
        self.answers = []
        for req in out.spawns:
            if req["prefab"] == "prefabs/broken.prefab":
                self.answers.append((req["id"], None, "broken.prefab: bad RON"))
                continue
            self.next_id += 1
            rec = {"id": self.next_id, "name": req.get("name", "Coin"), "p": req.get("p", (0, 0, 0)),
                   "attrs": {"value": 1, **req.get("attrs", {})}}
            self.made[self.next_id] = rec
            self.answers.append((req["id"], self.next_id, None))
        for w in out.writes:
            rec = self.made.get(w["id"])
            if rec is not None and w.get("despawn"):
                del self.made[w["id"]]
            elif rec is not None and "p" in w:
                rec["p"] = w["p"]

    def take_spawned(self):
        done, self.answers = self.answers, []
        return done

    def raycast(self, origin, direction, max_distance, ignore_id):
        return self.hit


def test_spawned_entities_keep_their_id_and_writes(tmp_path):
    (tmp_path / "prefabs").mkdir()
    for name in ("coin", "broken"):
        write(tmp_path / "prefabs" / f"{name}.prefab", "(version: 1, entities: [])")
    script = tmp_path / "s.py"
    write(script, """
def update(entity, ctx):
    n = entity.state["n"] = entity.state.get("n", 0) + 1
    if n == 1:
        c = entity.state["c"] = ctx.scene.spawn("prefabs/coin.prefab", position=(1, 2, 3),
                                                 name="Gold", attributes={"extra": 2})
        c.transform.position = (4, 2, 3)
        c.attributes["more"] = 3
        c.audio.play()
        ctx.scene.spawn("prefabs/broken.prefab", name="Bad")
    if n == 2:
        hit = ctx.physics.raycast((0, 0, 0), (1, 0, 0), ignore=entity.state["c"])
        entity.attributes["hit_gold"] = hit is not None and hit.entity is entity.state["c"]
    if n == 3:
        entity.state["c"].despawn()
""")
    backend = SpawningBackend(str(tmp_path))
    host = api.ScriptHost(backend, on_error="raise")
    me = {"id": 1, "name": "S", "script": str(script)}

    out = host.frame([me], frame=1)
    gold, bad = out.spawns
    assert gold["id"] < 0 and gold["prefab"] == "prefabs/coin.prefab"
    # Same-frame writes fold into the request; the rest wait.
    assert gold["p"] == (4.0, 2.0, 3.0) and gold["attrs"] == {"extra": 2, "more": 3}
    assert out.writes == []
    handle = host.entities[gold["id"]]
    assert handle.name == "Gold" and host.ctx.scene.find("Gold") is handle
    backend.run(out)

    backend.hit = (101, (1, 0, 0), (-1, 0, 0), 1.0)
    out = host.frame([me] + list(backend.made.values()), frame=2)
    assert host.entities[gold["id"]] is handle and handle.attributes["value"] == 1
    assert out.writes[0] == {"id": 101, "audio": "play"}
    assert host.entities[1].attributes["hit_gold"] is True
    assert ("warn", "couldn't spawn Bad: broken.prefab: bad RON") in backend.logs
    assert "Bad" not in host.ctx.scene
    backend.run(out)

    out = host.frame([me] + list(backend.made.values()), frame=3)
    assert {"id": 101, "despawn": True} in out.writes
    backend.run(out)
    host.frame([me] + list(backend.made.values()), frame=4)
    assert host._real_of == {} and host._public_of == {}
    assert not backend.errors


def test_spawn_checks_its_prefab(tmp_path):
    host = api.ScriptHost(Backend())
    host.backend.base_dir = lambda: str(tmp_path)
    with pytest.raises(FileNotFoundError, match="nope.prefab"):
        host.ctx.scene.spawn("nope.prefab")
    with pytest.raises(TypeError, match="prefab file's path"):
        host.ctx.scene.spawn(42)
    write(tmp_path / "a.prefab", "")
    with pytest.raises(ValueError, match="can't contain"):
        host.ctx.scene.spawn("a.prefab", name="a:b")
    # A spawn the driver never answers is dropped, with a warning.
    e = host.ctx.scene.spawn("a.prefab")
    assert e.name == "a" and e.id < 0
    out = host._collect()
    assert [s["prefab"] for s in out.spawns] == ["a.prefab"]
    host.frame([], frame=2)
    assert e.id not in host.entities
    assert host.backend.logs == [("warn", "couldn't spawn a: the game didn't make it")]


def test_error_overlay_shows_the_report_and_clears_when_it_reloads(tmp_path):
    script = tmp_path / "bad.py"
    write(script, "def update(entity, ctx):\n    1 / 0\n")
    backend = Backend()
    host = api.ScriptHost(backend, on_error="report", hot_reload=True)
    rec = [{"id": 1, "name": "E", "script": str(script)}]
    out = host.frame(rec, frame=1)
    texts = [i["text"] for i in out.hud if i.get("k") == "text"]
    assert any("SCRIPT ERROR" in t for t in texts)
    assert any("ZeroDivisionError" in t for t in texts)
    assert any(i.get("k") == "rect" for i in out.hud), "the dimming panel"
    # The script is paused: one report only, the overlay stays up.
    out = host.frame(rec, frame=2)
    assert len(backend.errors) == 1
    assert any("SCRIPT ERROR" in i.get("text", "") for i in out.hud)
    # Fix the file: the next reload check clears the pause and the overlay.
    write(script, "def update(entity, ctx):\n    entity.attributes['ok'] = 1\n")
    later = time.time() + 5
    os.utime(script, (later, later))
    out = host.frame(rec, elapsed=1.0, frame=3)
    assert not any("SCRIPT ERROR" in i.get("text", "") for i in out.hud)
    assert out.writes and out.writes[0]["attrs"] == {"ok": 1}


def test_error_overlay_f5_reloads_the_fixed_file(tmp_path):
    script = tmp_path / "eager.py"
    write(script, "def update(entity, ctx):\n    raise ValueError('nope')\n")
    backend = Backend()
    keys = api.KeySource()
    host = api.ScriptHost(backend, input_source=keys, on_error="report")
    rec = [{"id": 1, "name": "E", "script": str(script)}]
    host.frame(rec, frame=1)
    assert host._broken
    write(script, "def update(entity, ctx):\n    entity.attributes['ok'] = 1\n")
    later = time.time() + 5
    os.utime(script, (later, later))
    keys.update(["f5"])  # no hot_reload here: only F5 reloads
    out = host.frame(rec, frame=2)
    assert not host._broken
    assert not any("SCRIPT ERROR" in i.get("text", "") for i in out.hud)
    assert out.writes and out.writes[0]["attrs"] == {"ok": 1}


def test_error_overlay_counts_paused_scripts(tmp_path):
    for name in ("a.py", "b.py"):
        write(tmp_path / name, "def update(entity, ctx):\n    1 / 0\n")
    host = api.ScriptHost(Backend(), on_error="report")
    out = host.frame([{"id": 1, "name": "E", "script": str(tmp_path / "a.py")},
                      {"id": 2, "name": "F", "script": str(tmp_path / "b.py")}],
                     frame=1)
    texts = [i["text"] for i in out.hud if i.get("k") == "text"]
    assert any("SCRIPT ERROR — 2 scripts paused" in t for t in texts)


def test_error_overlay_never_draws_under_run_scene(tmp_path):
    script = tmp_path / "boom.py"
    write(script, "def update(entity, ctx):\n    1 / 0\n")
    host = api.ScriptHost(Backend())  # on_error="raise": run_scene's mode
    with pytest.raises(ZeroDivisionError):
        host.frame([{"id": 1, "name": "E", "script": str(script)}], frame=1)
    assert not host._broken


def test_inspector_pauses_steps_and_resumes(tmp_path):
    script = tmp_path / "tick.py"
    write(script, ("def update(entity, ctx):\n"
                   "    a = entity.attributes\n"
                   "    a['n'] = a.get('n', 0) + 1\n"
                   "    a['d'] = ctx.time.delta\n"))
    keys = api.KeySource()
    host = api.ScriptHost(Backend(), input_source=keys)
    rec = [{"id": 1, "name": "E", "script": str(script),
            "attrs": {"n": 0, "d": 0.0}}]

    def frame(n, held=()):
        keys.update(list(held))
        # A real driver echoes the applied state back each frame.
        entity = host.entities.get(1)
        if entity is not None:
            rec[0]["attrs"] = dict(entity.attributes)
        out = host.frame(rec, delta=0.016, frame=n)
        texts = [i["text"] for i in out.hud if i.get("k") == "text"]
        d = out.writes[0]["attrs"]["d"] if out.writes else None
        return out, texts, d

    # Running: no panel, a real delta.
    _, texts, d = frame(1)
    assert not any("INSPECTOR" in t for t in texts) and d > 0
    # F3 opens it; this frame already started at the old pace.
    _, texts, d = frame(2, ["f3"])
    assert host._inspect is not None and d > 0
    assert any("INSPECTOR" in t for t in texts)
    # The pause lands: the world's clock is stopped.
    _, _, d = frame(3)
    assert d == 0
    # F10 queues a step: the stepping frame itself is still frozen…
    _, _, d = frame(4, ["f10"])
    assert d == 0
    # …then exactly one frame runs at full pace…
    _, _, d = frame(5)
    assert d > 0
    # …and the frame after it is frozen again.
    _, _, d = frame(6)
    assert d == 0
    # F3 resumes with the game's own scale restored.
    out, texts, _ = frame(7, ["f3"])
    assert host._inspect is None
    assert not any("INSPECTOR" in t for t in texts)
    _, _, d = frame(8)
    assert d > 0


def test_inspector_selects_entities_with_comma_and_period():
    keys = api.KeySource()
    host = api.ScriptHost(Backend(), input_source=keys)
    recs = [{"id": 1, "name": "Beta"}, {"id": 2, "name": "Alpha"},
            {"id": 3, "name": "Gamma"}]

    def frame(n, held=()):
        keys.update(list(held))  # a press needs a release before the next
        out = host.frame(recs, frame=n)
        return [i["text"] for i in out.hud if i.get("k") == "text"]

    # The list is sorted by name, so Alpha is selected first.
    texts = frame(1, ["f3"])
    assert any(t.startswith("▶ Alpha") for t in texts)
    assert any("F10 step" in t for t in texts), "the key legend"
    frame(2)
    texts = frame(3, ["period"])
    assert any(t.startswith("▶ Beta") for t in texts)
    frame(4)
    texts = frame(5, ["period"])
    assert any(t.startswith("▶ Gamma") for t in texts)
    frame(6)
    texts = frame(7, ["period"])  # clamped at the end
    assert any(t.startswith("▶ Gamma") for t in texts)
    frame(8)
    texts = frame(9, ["comma"])
    assert any(t.startswith("▶ Beta") for t in texts)


def test_console_runs_python_and_takes_the_input(tmp_path):
    script = tmp_path / "play.py"
    write(script, ("def update(entity, ctx):\n"
                   "    entity.attributes['w'] = ctx.input.just_pressed('w')\n"))
    keys = api.KeySource()
    host = api.ScriptHost(Backend(), input_source=keys)
    rec = [{"id": 1, "name": "E", "script": str(script), "attrs": {"w": False}}]

    def step(*held):
        keys.update(list(held))
        entity = host.entities.get(1)
        if entity is not None:
            rec[0]["attrs"] = dict(entity.attributes)
        step.n += 1
        return host.frame(rec, delta=0.016, frame=step.n)

    step.n = 0

    def type_text(text):
        for ch in text:
            if ch.isalpha():
                step(ch.lower())
            elif ch.isdigit():
                step(ch)
            elif ch == "*":
                step("shift_right", "8")
            elif ch == "(":
                step("shift_right", "9")
            elif ch == ")":
                step("shift_right", "0")
            elif ch == "+":
                step("shift_right", "equal")
            else:
                step({" ": "space", "-": "minus", "=": "equal"}[ch])
            step()  # release, so repeats work too

    step()  # running: no console, w reaches the game
    step("w")
    assert host.entities[1].attributes["w"] is True
    step()  # release
    step("backquote")
    assert host._console is not None
    type_text("1-2")
    step("enter")
    out = host._console["out"]
    assert ("cmd", "1-2") in out and ("res", "-1") in out
    # The namespace keeps what a session defines, and Shift types.
    type_text("x=6")
    step("enter")
    type_text("6*7")
    step("enter")
    assert ("res", "42") in out
    # History: Up recalls the last command into the input line.
    step("arrow_up")
    assert host._console["line"] == "6*7"
    assert any("> 6*7|" in i["text"] for i in step().hud
               if i.get("k") == "text")
    step("arrow_down")
    assert host._console["line"] == ""
    # print lands in the scrollback.
    type_text("print(1+1)")
    step("enter")
    assert ("res", "2") in out
    # While the console is open the game sees no input — but the
    # console itself does (the typed w lands on its line).
    step("w")
    assert host.entities[1].attributes["w"] is False
    assert host._console["line"] == "w"
    # Closing gives the input back to the game.
    step("backquote")
    assert host._console is None
    out = step("w")
    assert out.writes[0]["attrs"]["w"] is True


def test_console_errors_stay_in_the_scrollback(tmp_path):
    script = tmp_path / "count.py"
    write(script, ("def update(entity, ctx):\n"
                   "    a = entity.attributes\n"
                   "    a['n'] = a.get('n', 0) + 1\n"))
    backend = Backend()
    keys = api.KeySource()
    host = api.ScriptHost(backend, input_source=keys, on_error="report")
    rec = [{"id": 1, "name": "E", "script": str(script), "attrs": {"n": 0}}]

    def step(*held):
        keys.update(list(held))
        entity = host.entities.get(1)
        if entity is not None:
            rec[0]["attrs"] = dict(entity.attributes)  # the driver echoes
        step.n += 1
        return host.frame(rec, delta=0.016, frame=step.n)

    step.n = 0

    def type_text(text):
        for ch in text:
            if ch.isalpha():
                step(ch.lower())
            elif ch.isdigit():
                step(ch)
            elif ch == "+":
                step("shift_right", "equal")
            else:
                step({" ": "space", "-": "minus", "/": "slash"}[ch])
            step()

    step("backquote")
    type_text("1/0")
    step("enter")
    assert ("err", "ZeroDivisionError: division by zero") in host._console["out"]
    type_text("1+")
    step("enter")
    assert any(kind == "err" and "SyntaxError" in text
               for kind, text in host._console["out"])
    # Neither pauses a script nor raises the overlay; the game keeps running.
    assert host._broken == {} and not backend.errors
    step()
    step()
    assert host.entities[1].attributes["n"] >= 2


def test_profiler_attributes_time_to_scripts(tmp_path):
    slow = tmp_path / "slow.py"
    write(slow, ("import time\n"
                 "def update(entity, ctx):\n"
                 "    time.sleep(0.003)\n"))
    quick = tmp_path / "quick.py"
    write(quick, "def update(entity, ctx):\n    pass\n")
    keys = api.KeySource()
    host = api.ScriptHost(Backend(), input_source=keys)
    rec = [{"id": 1, "name": "A", "script": str(slow), "attrs": {}},
           {"id": 2, "name": "B", "script": str(quick), "attrs": {}}]

    def step(*held):
        keys.update(list(held))
        step.n += 1
        return host.frame(rec, delta=0.016, frame=step.n)

    step.n = 0
    hud_texts = lambda out: [i["text"] for i in out.hud            # noqa: E731
                             if i.get("k") == "text"]

    # Off by default: nothing is drawn, nothing is timed.
    assert host._prof is None
    assert not any("PROFILER" in t for t in hud_texts(step()))

    step("f4")  # just_pressed: down this frame, up on the next
    step()
    assert host._prof is not None
    for _ in range(5):
        step()

    rows = host._prof_rows()
    assert [r[0] for r in rows] == [str(slow), str(quick)]  # slowest first
    assert rows[0][1] > rows[1][1] > 0.0                    # seconds
    assert rows[0][2] >= 5 and rows[1][2] >= 5              # calls
    # The console's prof() is the same table.
    assert host._console_ns["prof"]() == rows

    # The panel: header with the frame's script time, the hot script's share.
    texts = hud_texts(step())
    assert any("PROFILER" in t for t in texts)
    assert any("scripts" in t and "ms" in t for t in texts)
    assert any("slow.py" in t and "%" in t for t in texts)

    # Off again: data and panel gone; on once more: fresh totals.
    slow_total = rows[0][1]
    step("f4")
    step()
    assert host._prof is None and host._prof_rows() == []
    assert not any("PROFILER" in t for t in hud_texts(step()))
    step("f4")
    step()
    assert host._prof is not None
    fresh = dict(host._prof["total"])
    assert fresh[str(slow)] < slow_total  # restarted, one frame's worth


def test_breakpoint_pauses_with_locals_and_resumes(tmp_path):
    script = tmp_path / "play.py"
    write(script, ("def update(entity, ctx):\n"
                   "    x = entity.attributes.get('n', 0) + 1\n"
                   "    entity.attributes['n'] = x  # bp\n"
                   "    entity.attributes['done'] = x * 10\n"))
    keys = api.KeySource()
    host = api.ScriptHost(Backend(), input_source=keys)
    rec = [{"id": 1, "name": "E", "script": str(script), "attrs": {"n": 0}}]

    def step(*held):
        keys.update(list(held))
        entity = host.entities.get(1)
        if entity is not None:
            rec[0]["attrs"] = dict(entity.attributes)
        step.n += 1
        return host.frame(rec, delta=0.016, frame=step.n)

    step.n = 0
    hud_texts = lambda out: [i["text"] for i in out.hud            # noqa: E731
                             if i.get("k") == "text"]

    # The `# bp` mark registers on load; the first frame hits it.
    out = step()
    info = host._break_info
    assert info is not None
    assert info["line"] == 3 and info["src"] == "entity.attributes['n'] = x  # bp"
    assert info["locals"]["x"] == 1
    assert info["hook"] == "update" and info["entity"] == "E"
    # The inspector opened with the banner and the locals.
    texts = hud_texts(out)
    assert any("BREAK" in t and "play.py:3" in t for t in texts)
    assert any("x = 1" in t for t in texts)
    # The line event fired before the line: the assignment and the line
    # after it never ran, and paused frames run no scripts at all.
    assert host.entities[1].attributes == {"n": 0}
    step()
    step()
    assert host.entities[1].attributes == {"n": 0}
    # F10 resumes: skip-once carries the re-run past its own line.
    step("f10")
    assert host._break_info is None
    assert host.entities[1].attributes == {"n": 1, "done": 10}
    # The breakpoint persists: the next frame hits it again, further in.
    out = step()
    assert host._break_info is not None
    assert host._break_info["locals"]["x"] == 2
    assert any("BREAK" in t for t in hud_texts(out))
    # bp() lists it; clearing drops it and F3 resumes for good.
    assert host._bp() == ["play.py:3"]
    host._bp("clear")
    assert host._bp() == []
    step("f3")
    assert host._break_info is None and host._inspect is None
    for _ in range(3):
        step()
    assert host._break_info is None
    assert host.entities[1].attributes["n"] >= 2
    host._bp("clear")  # leave sys.settrace off for the other tests


def test_console_breakpoint_without_a_comment(tmp_path):
    script = tmp_path / "play.py"
    write(script, ("def update(entity, ctx):\n"
                   "    a = entity.attributes\n"
                   "    a['n'] = a.get('n', 0) + 1\n"))
    keys = api.KeySource()
    host = api.ScriptHost(Backend(), input_source=keys)
    rec = [{"id": 1, "name": "E", "script": str(script), "attrs": {"n": 0}}]

    def step(*held):
        keys.update(list(held))
        entity = host.entities.get(1)
        if entity is not None:
            rec[0]["attrs"] = dict(entity.attributes)
        step.n += 1
        return host.frame(rec, delta=0.016, frame=step.n)

    step.n = 0
    step()  # loads the script; no marks, no tracing
    assert host._bp() == [] and host._break_info is None
    # The console sets one: bp("play.py", 3) toggles it on...
    assert host._bp("play.py", 3) == ["play.py:3"]
    out = step()
    assert host._break_info is not None and host._break_info["line"] == 3
    assert host._break_info["locals"]["a"] == host.entities[1].attributes
    assert "entity" in host._break_info["locals"]
    assert any("BREAK" in i["text"] for i in out.hud if i.get("k") == "text")
    # ...and off again.
    assert host._bp("play.py", 3) == []
    step("f3")  # resume
    for _ in range(3):
        step()
    assert host._break_info is None
    assert host.entities[1].attributes["n"] >= 3  # kept running
    assert host._bp("clear") == []                # tracing off


def test_async_update_waits_until_and_wait_zero(tmp_path):
    waiter = tmp_path / "waiter.py"
    write(waiter, ("async def update(entity, ctx):\n"
                   "    while True:\n"
                   "        a = entity.attributes\n"
                   "        a['n'] = a.get('n', 0) + 1\n"
                   "        await ctx.wait(0.05)\n"))
    waker = tmp_path / "waker.py"
    write(waker, ("async def start(entity, ctx):\n"
                  "    await ctx.wait(60.0,\n"
                  "                    until=lambda: ctx.input.just_pressed('space'))\n"
                  "    entity.attributes['woke'] = True\n"))
    ticker = tmp_path / "ticker.py"
    write(ticker, ("async def update(entity, ctx):\n"
                   "    while True:\n"
                   "        a = entity.attributes\n"
                   "        a['n'] = a.get('n', 0) + 1\n"
                   "        await ctx.wait(0)  # next frame\n"))
    keys = api.KeySource()
    host = api.ScriptHost(Backend(), input_source=keys)
    rec = [{"id": 1, "name": "A", "script": str(waiter), "attrs": {}},
           {"id": 2, "name": "B", "script": str(waker), "attrs": {}},
           {"id": 3, "name": "C", "script": str(ticker), "attrs": {}}]
    frames = 0

    def step(*held):
        nonlocal frames
        keys.update(list(held))
        frames += 1
        out = host.frame(rec, delta=0.016, frame=frames)
        rec[0]["attrs"] = dict(host.entities[1].attributes)
        rec[1]["attrs"] = dict(host.entities[2].attributes)
        rec[2]["attrs"] = dict(host.entities[3].attributes)
        return out

    for _ in range(20):
        step()
    # The 0.05 s wait suspends: counted ~4 times in 0.32 s, not 20.
    n = host.entities[1].attributes["n"]
    assert 2 <= n <= 9 and n < frames
    # wait(0) resumes every frame, starting the frame after it begins.
    assert host.entities[3].attributes["n"] >= frames - 3
    # until: still asleep with no key, awake the frame space is pressed.
    assert "woke" not in host.entities[2].attributes
    step("space")
    assert host.entities[2].attributes["woke"] is True
    assert host.entities[2].attributes.get("n") is None  # never an update


def test_task_errors_pause_the_script(tmp_path):
    raiser = tmp_path / "raiser.py"
    write(raiser, ("async def update(entity, ctx):\n"
                   "    while True:\n"
                   "        await ctx.wait(0.01)\n"
                   "        raise RuntimeError('boom')\n"))
    junk = tmp_path / "junk.py"
    write(junk, ("class Yield:\n"
                 "    def __await__(self):\n"
                 "        yield 42\n"
                 "\n"
                 "async def update(entity, ctx):\n"
                 "    while True:\n"
                 "        await Yield()\n"))
    backend = Backend()
    host = api.ScriptHost(backend, on_error="report")
    rec = [{"id": 1, "name": "A", "script": str(raiser), "attrs": {}},
           {"id": 2, "name": "B", "script": str(junk), "attrs": {}}]
    frames = 0

    def step():
        nonlocal frames
        frames += 1
        return host.frame(rec, delta=0.016, frame=frames)

    for _ in range(5):
        step()
    # The raise pauses its script like a hook's — one report, overlay up.
    assert host._broken
    assert any("boom" in str(r) for r in backend.errors)
    # The junk yield is a clear error, and the other script is untouched.
    assert any("yielded 42" in str(r) for r in backend.errors)
    assert len(host._broken) == 2
    assert host._tasks == []  # both tasks are done for


def test_await_tween_and_animation(tmp_path):
    script = tmp_path / "mover.py"
    write(script, ("async def update(entity, ctx):\n"
                   "    h = ctx.tween_value(0.0, 1.0, 0.05)\n"
                   "    await h\n"
                   "    entity.attributes['landed'] = True  # re-read: per-frame\n"
                   "    await entity.animation.play('Attack', loop=False)\n"
                   "    entity.attributes['ended'] = True\n"))
    keys = api.KeySource()
    host = api.ScriptHost(Backend(), input_source=keys)
    anim = {"clip": "Idle", "playing": True, "time": 0.0, "len": 1.0,
            "clips": ["Idle", "Attack"], "lens": [1.0, 0.5]}
    rec = [{"id": 1, "name": "E", "script": str(script), "attrs": {},
            "anim": dict(anim)}]
    frames = 0

    def step():
        nonlocal frames
        frames += 1
        out = host.frame(rec, delta=0.016, frame=frames)
        rec[0]["attrs"] = dict(host.entities[1].attributes)
        return out

    for _ in range(6):  # the tween (0.05 s) finishes
        step()
    assert host.entities[1].attributes.get("landed") is True
    assert not host.entities[1].attributes.get("ended")  # the clip plays on
    # The driver echoes the play, then reports the one-shot clip done.
    rec[0]["anim"] = {"clip": "Attack", "playing": True, "time": 0.0,
                      "len": 0.5, "clips": ["Idle", "Attack"],
                      "lens": [1.0, 0.5]}
    step()
    rec[0]["anim"] = dict(rec[0]["anim"], playing=False)
    step()
    assert host.entities[1].attributes.get("ended") is True
    # The run finished; async update starts again, like sync update's
    # next frame (its new run is already registered).
    assert len(host._tasks) == 1


def test_reload_and_despawn_manage_tasks(tmp_path):
    door = tmp_path / "door.py"
    write(door, ("async def start(entity, ctx):\n"
                 "    while True:\n"
                 "        await ctx.wait(0.02)\n"
                 "        a = entity.attributes\n"
                 "        a['ticks'] = a.get('ticks', 0) + 1\n"))
    keys = api.KeySource()
    host = api.ScriptHost(Backend(), input_source=keys, hot_reload=True)
    rec = [{"id": 1, "name": "Door", "script": str(door), "attrs": {}}]
    frames = 0

    def step():
        nonlocal frames
        frames += 1
        host.frame(rec, delta=0.016, frame=frames)
        if rec and 1 in host.entities:
            rec[0]["attrs"] = dict(host.entities[1].attributes)

    for _ in range(8):
        step()
    assert len(host._tasks) == 1
    assert host.entities[1].attributes["ticks"] >= 2
    # A reload drops the task and re-runs the hook with the new code:
    # now it counts by tens.
    write(door, ("async def start(entity, ctx):\n"
                 "    while True:\n"
                 "        await ctx.wait(0.02)\n"
                 "        a = entity.attributes\n"
                 "        a['ticks'] = a.get('ticks', 0) + 10\n"))
    stat = os.stat(door)  # two writes can share an mtime tick
    os.utime(door, ns=(stat.st_atime_ns + 1_000_000,
                       stat.st_mtime_ns + 1_000_000))
    before = host.entities[1].attributes["ticks"]
    host.reload_changed()
    for _ in range(8):
        step()
    ticks = host.entities[1].attributes["ticks"]
    assert ticks >= before + 20  # the new body runs (by tens)
    # Despawning the entity takes its task with it.
    rec.clear()
    step()
    assert host._tasks == []
