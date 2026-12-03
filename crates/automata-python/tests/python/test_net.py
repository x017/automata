"""Multiplayer connections: `automata.NetSession` and `ctx.net` (F1b).

Sessions here talk over the in-process network (`memory:` addresses) or
real UDP on localhost; `examples/oberon/net_lobby` runs two processes.
"""

import json
import time

import pytest

import automata as at
from automata import script_api as api


def step(*sessions, dt=1 / 60):
    """One frame for each session: events in, packets out."""
    got = [s.update(dt) for s in sessions]
    for s in sessions:
        s.flush()
    return got


def run(*sessions, frames=10):
    events = [[] for _ in sessions]
    for _ in range(frames):
        for i, ev in enumerate(step(*sessions)):
            events[i].extend(ev)
    return events


# --- NetSession -----------------------------------------------------------


def test_sessions_host_join_and_message_in_memory():
    host, guest = at.NetSession(), at.NetSession()
    assert host.mode == "offline" and host.me == 1 and host.players == []
    host.host(41001, max_players=3, name="Ann", game="G", version="1", memory=True)
    assert host.mode == "hosting" and host.port == 41001
    guest.join("memory:41001", name="Bo", game="G", version="1")
    assert guest.mode == "connecting" and guest.me == 0
    h, g = run(host, guest)
    assert h == [("connected", 1), ("player_joined", 1, "Ann"), ("player_joined", 2, "Bo")]
    assert g == [("connected", 2), ("player_joined", 1, "Ann"), ("player_joined", 2, "Bo")]
    assert guest.players == [(1, "Ann"), (2, "Bo")]
    assert "client" in repr(guest)

    guest.send("hi", b'{"x":1}', to="server")
    host.send("all", b"1")  # default: everyone, the host too
    host.send("bo", b"2", to=2, reliable=False)
    h, g = run(host, guest)
    assert sorted(h) == [("message", 1, "all", b"1"), ("message", 2, "hi", b'{"x":1}')]
    assert sorted(g) == [("message", 1, "all", b"1"), ("message", 1, "bo", b"2")]
    with pytest.raises(ValueError, match="unknown target"):
        host.send("x", b"", to="everyone")
    with pytest.raises(TypeError):
        host.send("x", b"", to=True)
    with pytest.raises(ValueError, match="at most"):
        host.send("x", bytes(40000))

    guest.leave()
    h, g = run(host, guest)
    assert g == [("disconnected", "left")]
    assert h == [("player_left", 2, "Bo", "left")]
    host.leave()


def test_sessions_refuse_other_games_and_full_ones():
    host = at.NetSession()
    host.host(41002, max_players=1, game="G", version="1", memory=True)
    a, b = at.NetSession(), at.NetSession()
    a.join("memory:41002", game="G", version="1")
    b.join("memory:41002", game="Other", version="1")
    _, ea, eb = run(host, a, b)
    assert ea == [("disconnected", "full")]
    assert eb == [("disconnected", "wrong game")]
    host.leave()


def test_sessions_play_over_udp_with_a_bad_line():
    host, guest = at.NetSession(), at.NetSession()
    host.host(0, name="Ann", game="G")
    port = host.port
    assert port and port > 0
    host.simulate(latency=0.03, jitter=0.01, loss=0.1)
    guest.simulate(latency=0.03, loss=0.1)
    guest.join(f"127.0.0.1:{port}", name="Bo", game="G")
    deadline = time.time() + 10
    while guest.mode != "client" and time.time() < deadline:
        step(host, guest)
        time.sleep(0.005)
    assert guest.mode == "client"
    for i in range(20):
        guest.send("n", str(i).encode(), to="server")
    got = []
    deadline = time.time() + 10
    while len(got) < 20 and time.time() < deadline:
        (h, _) = step(host, guest)
        got += [int(e[3]) for e in h if e[0] == "message"]
        time.sleep(0.005)
    assert got == list(range(20)), "reliable messages arrive, in order"
    for _ in range(30):  # the acks come back
        step(host, guest)
        time.sleep(0.002)
    assert guest.rtt() > 0.05
    assert host.rtt(2) > 0.0
    sent, received = guest.bandwidth
    assert sent > 0 and received > 0
    host.leave()
    time.sleep(0.05)
    deadline = time.time() + 5
    events = []
    while not events and time.time() < deadline:
        events = [e for e in step(guest)[0] if e[0] == "disconnected"]
        time.sleep(0.005)
    assert events == [("disconnected", "server closed")]


def test_hosting_on_a_taken_port_reports_it():
    a, b = at.NetSession(), at.NetSession()
    a.host(41003, memory=True)
    b.host(41003, memory=True)
    assert b.mode == "offline"
    (ev,) = step(b)
    assert len(ev) == 1 and ev[0][0] == "disconnected"
    assert ev[0][1].startswith("couldn't host on memory:41003")
    with pytest.raises(ValueError, match="max_players"):
        b.host(41004, max_players=0, memory=True)
    with pytest.raises(ValueError):
        b.update(-1)
    a.leave()


# --- ctx.net in the script host ----------------------------------------------


class NetBackend(api.Backend):
    """A driver with an in-process session, as run_scene's."""

    def __init__(self, base):
        self.base = base
        self.net = api.NetDriver(at.NetSession())
        self.logs = []

    def base_dir(self):
        return self.base

    def networking(self):
        return True

    def take_net(self):
        return self.net.take(1 / 60)

    def log(self, level, message):
        self.logs.append((level, message))

    def error(self, report):
        raise AssertionError(report["traceback"])


LOBBY = """
def start(entity, ctx):
    entity.state["log"] = log = []
    for ch in ("net:connected", "net:player_joined", "net:player_left", "net:disconnected"):
        ctx.subscribe(ch, lambda m: log.append((m.channel, m.data)))
    ctx.subscribe("net:chat", lambda m: log.append(("chat", m.sender, m.data)))
    ctx.subscribe("net:hello", lambda m: ctx.net.send("chat", {"to_you": m.sender}, to=m.sender))
"""


def make_host(tmp_path, name):
    folder = tmp_path / name
    folder.mkdir()
    (folder / "build.ron").write_text('BuildConfig(\n    name: "Lobby Test",\n    version: "2.1",\n)\n')
    (folder / "lobby.py").write_text(LOBBY)
    backend = NetBackend(str(folder))
    host = api.ScriptHost(backend, on_error="report")
    return host, [{"id": 1, "name": "Game", "script": str(folder / "lobby.py")}]


def frame(*pairs):
    for host, records in pairs:
        out = host.frame(records, delta=1 / 60)
        host.backend.net.apply(out.net, host.backend.log)


def log(host):
    return host.entities[1].state["log"]


def test_ctx_net_hosts_joins_and_messages(tmp_path):
    a, ra = make_host(tmp_path, "a")
    b, rb = make_host(tmp_path, "b")
    frame((a, ra), (b, rb))  # start() subscribes
    na, nb = a.ctx.net, b.ctx.net
    assert na.offline and na.server and not na.client and na.me == 1
    assert na.game == ("Lobby Test", "2.1")

    na.host(port=41010, max_players=4, name="Ann", memory=True)
    assert na.hosting and na.server and na.connected  # at once, before the driver answers
    nb.join("memory:41010", name="Bo")
    assert nb.connecting and nb.client and nb.me == 0 and not nb.server
    for _ in range(10):
        frame((a, ra), (b, rb))
    assert nb.mode == "client" and nb.me == 2
    assert [(p.id, p.name, p.me, p.host) for p in nb.players] == [
        (1, "Ann", False, True), (2, "Bo", True, False)]
    assert nb.player(1).name == "Ann" and nb.player(9) is None
    assert ("net:connected", {"player": 2}) in log(b)
    assert ("net:player_joined", {"player": 1, "name": "Ann"}) in log(b)
    assert ("net:player_joined", {"player": 2, "name": "Bo"}) in log(a)
    assert na.port == 41010 and nb.port and nb.port != 41010

    # Messages: data round-trips as JSON, a reply goes back to its sender.
    nb.send("hello")
    na.send("hello")
    na.send("chat", {"pos": (1, 2.5, 3), "who": "all", "ok": True, "none": None})
    for _ in range(6):
        frame((a, ra), (b, rb))
    want = ("chat", 1, {"pos": [1, 2.5, 3], "who": "all", "ok": True, "none": None})
    assert want in log(a) and want in log(b)
    assert ("chat", 1, {"to_you": 2}) in log(b)
    assert ("chat", 1, {"to_you": 1}) in log(a), "the host's own hello reaches itself"
    assert ("chat", 2, {"to_you": 1}) in log(a)

    nb.leave()
    assert nb.offline
    for _ in range(4):
        frame((a, ra), (b, rb))
    assert ("net:disconnected", {"reason": "left"}) in log(b)
    assert ("net:player_left", {"player": 2, "name": "Bo", "reason": "left"}) in log(a)
    assert [p.id for p in na.players] == [1]
    a.backend.net.close()


def test_ctx_net_checks_what_it_sends(tmp_path):
    a, ra = make_host(tmp_path, "a")
    frame((a, ra))
    net = a.ctx.net
    with pytest.raises(ValueError, match="network's own"):
        net.send("player_joined")
    with pytest.raises(ValueError, match="1 to 64 bytes"):
        net.send("x" * 65)
    with pytest.raises(ValueError, match="1 to 64 bytes"):
        net.send("a*")
    with pytest.raises(TypeError, match="can only carry"):
        net.send("x", {1: 2})
    with pytest.raises(TypeError, match="can only carry"):
        net.send("x", object())
    with pytest.raises(ValueError, match="32768"):
        net.send("x", "y" * 40000)
    with pytest.raises(ValueError, match="unknown 'to'"):
        net.send("x", to="everyone")
    with pytest.raises(ValueError, match="start at 1"):
        net.send("x", to=0)
    with pytest.raises(TypeError):
        net.send("x", to=False)
    with pytest.raises(ValueError, match="port"):
        net.host(port=70000)
    with pytest.raises(ValueError, match="max_players"):
        net.host(max_players=0)
    with pytest.raises(ValueError, match="address"):
        net.join("  ")
    with pytest.raises(RuntimeError, match="only the host"):
        net.kick(2)
    with pytest.raises(ValueError, match="non-negative"):
        net.simulate(latency=-1)
    with pytest.raises(ValueError, match="shares"):
        net.simulate(loss=2)
    net.leave()  # offline: nothing to do
    assert a.backend.net.session.mode == "offline"
    assert "offline" in repr(net)


def test_offline_messages_reach_yourself(tmp_path):
    a, ra = make_host(tmp_path, "a")
    frame((a, ra))
    a.ctx.net.send("chat", [1, 2])
    a.ctx.net.send("chat", "not me", to="others")
    a.ctx.net.send("chat", "me", to=1)
    frame((a, ra))  # the requests go to the driver
    frame((a, ra))  # its answers come back
    assert log(a) == [("chat", 1, [1, 2]), ("chat", 1, "me")]


def test_without_a_networking_driver(tmp_path):
    class Plain(api.Backend):
        def base_dir(self):
            return str(tmp_path)

    host = api.ScriptHost(Plain())
    net = host.ctx.net
    assert net.offline and net.server and net.players == ()
    assert net.game == (tmp_path.name, "")
    with pytest.raises(RuntimeError, match="can network"):
        net.host()
    with pytest.raises(RuntimeError, match="can network"):
        net.join("1.2.3.4")
    got = []
    host.subscribe("net:ping", lambda m: got.append((m.sender, m.data)))
    net.send("ping", 5)
    net.send("ping", 6, to="others")
    out = host.frame([])
    assert out.net == []
    host.frame([])
    assert got == [(1, 5)]


HOSTS_ITSELF = """
def start(entity, ctx):
    entity.state["log"] = log = []
    ctx.subscribe("net:player_joined", lambda m: log.append(m.data["name"]))
    entity.state["auto"] = (ctx.net.mode, ctx.net.started_for_you)
    ctx.net.host(port=41099, memory=True)  # skipped: the game started already
"""


def test_the_environment_hosts_and_joins_before_the_scripts(tmp_path, monkeypatch):
    a, ra = make_host(tmp_path, "a")
    b, rb = make_host(tmp_path, "b")
    (tmp_path / "a" / "lobby.py").write_text(HOSTS_ITSELF)
    (tmp_path / "b" / "lobby.py").write_text(HOSTS_ITSELF)
    monkeypatch.setenv("AUTOMATA_PLAYER_NAME", "Ann")
    monkeypatch.setenv("AUTOMATA_NET_HOST", "memory:41020")
    monkeypatch.setenv("AUTOMATA_NET_MAX_PLAYERS", "3")
    monkeypatch.setenv("AUTOMATA_NET_SIMULATE", "latency=20ms, loss=0%")
    out = a.frame(ra, delta=1 / 60)
    assert [op[0] for op in out.net] == ["simulate", "host"]
    assert out.net[0][1] == pytest.approx({"latency": 0.02, "jitter": 0.0, "loss": 0.0,
                                           "duplicate": 0.0})
    assert out.net[1][1]["max_players"] == 3 and out.net[1][1]["name"] == "Ann"
    a.backend.net.apply(out.net, a.backend.log)
    assert a.entities[1].state["auto"] == ("hosting", True)
    monkeypatch.delenv("AUTOMATA_NET_HOST")
    monkeypatch.setenv("AUTOMATA_NET_JOIN", "memory:41020")
    monkeypatch.setenv("AUTOMATA_PLAYER_NAME", "Bo")
    frame((b, rb))
    assert b.entities[1].state["auto"] == ("connecting", True)
    for _ in range(30):
        frame((a, ra), (b, rb))
    na, nb = a.ctx.net, b.ctx.net
    assert na.hosting and na.port == 41020 and nb.mode == "client" and nb.me == 2
    assert sorted(log(a)) == ["Ann", "Bo"] and sorted(log(b)) == ["Ann", "Bo"]
    skipped = [m for _, m in a.backend.logs if "skipped" in m]
    assert len(skipped) == 1 and "hosted for you" in skipped[0]
    # Left, the scripts may host again themselves.
    nb.leave()
    assert not nb._already_started("join")
    a.backend.net.close()


def test_simulated_connections_read_from_text():
    assert api.parse_net_simulate("latency=100ms, jitter=0.01, loss=2%,duplicate=0") == \
        pytest.approx({"latency": 0.1, "jitter": 0.01, "loss": 0.02, "duplicate": 0.0})
    assert api.parse_net_simulate("latency=0.25s") == {"latency": 0.25}
    assert api.parse_net_simulate("") == {}
    with pytest.raises(ValueError, match="unknown network setting"):
        api.parse_net_simulate("lag=100ms")
    with pytest.raises(ValueError, match="needs a number"):
        api.parse_net_simulate("loss=lots")


def test_the_environment_needs_a_networking_driver(tmp_path, monkeypatch):
    class Plain(api.Backend):
        def __init__(self):
            self.logs = []

        def base_dir(self):
            return str(tmp_path)

        def log(self, level, message):
            self.logs.append((level, message))

    monkeypatch.setenv("AUTOMATA_NET_JOIN", "127.0.0.1:7777")
    host = api.ScriptHost(Plain())
    host.frame([])
    assert host.ctx.net.offline and not host.ctx.net.started_for_you
    assert "can't network" in host.backend.logs[0][1]


def test_the_net_driver_reports_bad_requests(tmp_path):
    logs = []
    driver = api.NetDriver(at.NetSession())
    driver.apply([["send", "x", "1", "nobody", True], ["host", {}]],
                 lambda level, msg: logs.append(msg))
    assert len(logs) == 2 and all(m.startswith("ctx.net: ") for m in logs)
    state, events = driver.take(0.1)
    assert state["mode"] == "offline" and events == []
    assert json.dumps(state)  # plain data, for Oberon's bridge too


# --- Replication (F1c) ----------------------------------------------------


def test_network_objects_build_check_and_round_trip(tmp_path):
    no = at.NetworkObject()
    assert (no.authority, no.transform, no.velocity, no.animation) == ("server", True, False, True)
    assert no.attributes == [] and no.max_speed == 0.0
    owned = at.NetworkObject(authority="owner", velocity=True, attributes=["hp", "score"],
                             max_speed=8.0)
    assert owned.authority == "owner" and owned.attributes == ["hp", "score"]
    with pytest.raises(ValueError):
        at.NetworkObject(authority="everyone")
    with pytest.raises(ValueError):
        at.NetworkObject(max_speed=-1.0)
    scene = at.Scene()
    scene.add(at.Entity("Crate").add(at.Transform()).add(owned))
    path = str(tmp_path / "s.ron")
    scene.save(path)
    again = [c for c in at.Scene.load(path).find("Crate").components()
             if isinstance(c, at.NetworkObject)]
    assert len(again) == 1 and again[0].authority == "owner"
    assert again[0].attributes == ["hp", "score"] and again[0].max_speed == 8.0


def test_entity_net_reads_the_engines_identity():
    off = api.EntityNet(None)
    assert off.mine and not off.networked and off.id is None and off.authority is None
    on = api.EntityNet((1 << 20, 2, "owner", False, (1.0, 0.0, -2.0)))
    assert on.networked and not on.mine and on.owner == 2 and on.authority == "owner"
    assert on.id == 1 << 20 and on.velocity == (1.0, 0.0, -2.0)
    assert "owner=2" in repr(on)
    assert on.relevant and off.relevant
    far = api.EntityNet((7, 1, "predicted", False, None, False))
    assert far.authority == "predicted" and not far.relevant


def test_network_objects_take_predicted_authority_and_a_range(tmp_path):
    runner = at.NetworkObject(authority="predicted", max_speed=6.0, range=25.0)
    assert (runner.authority, runner.max_speed, runner.range) == ("predicted", 6.0, 25.0)
    with pytest.raises(ValueError, match="predicted"):
        at.NetworkObject(authority="client")
    for bad in (-1.0, float("inf"), float("nan")):
        with pytest.raises(ValueError, match="range"):
            at.NetworkObject(range=bad)
    scene = at.Scene()
    scene.add(at.Entity("Runner").add(at.Transform()).add(runner))
    path = str(tmp_path / "s.ron")
    scene.save(path)
    again = [c for c in at.Scene.load(path).find("Runner").components()
             if isinstance(c, at.NetworkObject)][0]
    assert (again.authority, again.range) == ("predicted", 25.0)


class RayBackend(NetBackend):
    def __init__(self, base):
        super().__init__(base)
        self.rays = []

    def raycast(self, origin, direction, max_distance, ignore_id, layers=None, at=None):
        self.rays.append((layers, at))
        return None


RAYS = """
def update(entity, ctx):
    ctx.physics.raycast((0, 0, 0), (0, 0, -1))
    ctx.physics.raycast((0, 0, 0), (0, 0, -1), at=3)
    ctx.physics.raycast((0, 0, 0), (0, 0, -1), layers="World", at=ctx.net.player(4) or 4)
    ctx.physics.raycast((0, 0, 0), (0, 0, -1), at=entity)
    try:
        ctx.physics.raycast((0, 0, 0), (0, 0, -1), at="Ann")
    except TypeError:
        entity.state["refused"] = True
"""


def test_raycasts_can_ask_for_what_a_player_saw(tmp_path):
    folder = tmp_path / "game"
    folder.mkdir()
    (folder / "rays.py").write_text(RAYS)
    backend = RayBackend(str(folder))
    host = api.ScriptHost(backend, on_error="report")
    host.frame([{"id": 1, "name": "Gun", "script": str(folder / "rays.py"),
                 "net": [9, 5, "predicted", False, None, True]}], delta=1 / 60)
    assert backend.rays == [(None, None), (None, 3), (["World"], 4), (None, 5)]
    assert host.entities[1].state["refused"]


SPAWNER = """
def start(entity, ctx):
    ctx.scene.spawn("avatar.prefab", name="Avatar 2", owner=ctx.net.player(2) or 2)
    ctx.scene.spawn("avatar.prefab", name="Lamp")
    for bad in (0, -3, True, "2"):
        try:
            ctx.scene.spawn("avatar.prefab", owner=bad)
        except ValueError:
            entity.state.setdefault("refused", []).append(bad)
    entity.state["net"] = entity.net
"""


def test_spawn_takes_an_owner(tmp_path):
    folder = tmp_path / "game"
    folder.mkdir()
    (folder / "spawner.py").write_text(SPAWNER)
    at.Prefab(at.Entity("Avatar").add(at.Transform())).save(str(folder / "avatar.prefab"))
    host = api.ScriptHost(NetBackend(str(folder)), on_error="report")
    out = host.frame([{"id": 1, "name": "Game", "script": str(folder / "spawner.py")}],
                     delta=1 / 60)
    requests = [s for s in out.spawns]
    assert [r.get("owner") for r in requests] == [2, None]
    assert host.entities[1].state["refused"] == [0, -3, True, "2"]
    assert host.entities[1].state["net"].mine, "offline, everything is yours"


# --- F1e: finding games on the LAN, dedicated servers ------------------------


def test_sessions_find_lan_games_and_dedicated_servers():
    ann, box, guest = at.NetSession(), at.NetSession(), at.NetSession()
    ann.host(7777, 4, "Ann", "G", "1", memory=True)
    box.host(7780, 8, "Box", "G", "1", memory=True, dedicated=True)
    assert box.dedicated and not ann.dedicated
    assert not guest.searching_lan and guest.lan_games == []
    guest.search_lan(game="G", version="1", memory=True)
    assert guest.searching_lan
    run(ann, box, guest, frames=4)
    found = guest.lan_games
    assert [g[:6] for g in found] == [("memory:7777", "Ann", 1, 4, False, True),
                                      ("memory:7780", "Box", 0, 8, True, True)]
    assert all(0 < g[6] < 0.1 for g in found)
    # Joining the dedicated server: it isn't a player.
    guest.join(found[1][0], name="Bo", game="G", version="1")
    assert not guest.searching_lan
    _, b, g = run(ann, box, guest)
    assert b == [("player_joined", 2, "Bo")]
    assert guest.players == [(2, "Bo")] and box.players == [(2, "Bo")]
    guest.search_lan(False)
    for s in (guest, ann, box):
        s.leave()


DEDICATED = """
def start(entity, ctx):
    entity.state["log"] = log = []
    ctx.subscribe("net:player_joined", lambda m: log.append(m.data["name"]))
"""


def test_ctx_net_finds_lan_games_and_hosts_a_dedicated_server(tmp_path):
    a, ra = make_host(tmp_path, "a")
    b, rb = make_host(tmp_path, "b")
    (tmp_path / "a" / "lobby.py").write_text(DEDICATED)
    (tmp_path / "b" / "lobby.py").write_text(DEDICATED)
    frame((a, ra), (b, rb))
    na, nb = a.ctx.net, b.ctx.net
    na.host(port=7782, max_players=2, memory=True, dedicated=True)
    assert na.hosting and na.dedicated and na.players == ()
    assert nb.lan_games == ()
    nb.search_lan(memory=True)
    for _ in range(4):
        frame((a, ra), (b, rb))
    games = nb.lan_games
    assert len(games) == 1
    game = games[0]
    assert isinstance(game, api.LanGame) and isinstance(game, tuple)
    assert (game.address, game.name, game.players, game.max_players, game.dedicated,
            game.compatible, game.full) == ("memory:7782", "Lobby Test server", 0, 2, True,
                                            True, False)
    assert "dedicated" in repr(game)
    nb.join(game, name="Bo")
    assert nb.connecting and nb.lan_games == ()
    for _ in range(10):
        frame((a, ra), (b, rb))
    assert nb.mode == "client" and nb.me == 2 and not nb.dedicated
    assert [(p.id, p.name) for p in na.players] == [(2, "Bo")]
    assert [(p.id, p.name) for p in nb.players] == [(2, "Bo")]
    assert log(a) == ["Bo"], "no net:player_joined for the server itself"
    assert na.dedicated and na.server and na.me == 1
    nb.leave()
    for _ in range(3):
        frame((a, ra), (b, rb))
    assert na.players == ()
    a.backend.net.close()


def test_reading_lan_games_searches_until_they_go_unread(tmp_path, monkeypatch):
    monkeypatch.setattr(api, "NET_LAN_IDLE_FRAMES", 3)
    a, ra = make_host(tmp_path, "a")
    frame((a, ra))
    net = a.ctx.net
    assert net.lan_games == ()
    out = a.frame(ra, delta=1 / 60)
    lan = [op for op in out.net if op[0] == "lan"]
    assert lan == [["lan", {"on": True, "game": "Lobby Test", "version": "2.1",
                            "memory": False}]]
    a.backend.net.apply(out.net, a.backend.log)
    assert a.backend.net.session.searching_lan
    net.lan_games  # still wanted: nothing more to ask
    assert not [op for op in a.frame(ra, delta=1 / 60).net if op[0] == "lan"]
    stops = []
    for _ in range(6):
        out = a.frame(ra, delta=1 / 60)
        a.backend.net.apply(out.net, a.backend.log)
        stops += [op for op in out.net if op[0] == "lan"]
    assert stops == [["lan", {"on": False}]]
    assert not a.backend.net.session.searching_lan
    # Hosting stops a search the scripts started themselves too.
    net.search_lan(memory=True)
    net.host(port=7783, memory=True)
    out = a.frame(ra, delta=1 / 60)
    a.backend.net.apply(out.net, a.backend.log)
    assert not a.backend.net.session.searching_lan
    a.backend.net.close()


def test_the_environment_starts_a_dedicated_server(tmp_path, monkeypatch):
    a, ra = make_host(tmp_path, "a")
    (tmp_path / "a" / "lobby.py").write_text(DEDICATED)
    monkeypatch.setenv("AUTOMATA_NET_HOST", "memory:7784")
    monkeypatch.setenv("AUTOMATA_NET_DEDICATED", "1")
    monkeypatch.setenv("AUTOMATA_NET_SERVER_NAME", "Box")
    out = a.frame(ra, delta=1 / 60)
    host = out.net[0][1]
    assert out.net[0][0] == "host" and host["dedicated"] is True and host["name"] == "Box"
    a.backend.net.apply(out.net, a.backend.log)
    for _ in range(2):
        frame((a, ra))
    assert a.ctx.net.dedicated and a.ctx.net.started_for_you and log(a) == []
    monkeypatch.setenv("AUTOMATA_NET_SERVER_NAME", "")
    b, rb = make_host(tmp_path, "b")
    monkeypatch.setenv("AUTOMATA_NET_HOST", "memory:7785")
    out = b.frame(rb, delta=1 / 60)
    assert out.net[0][1]["name"] == "Lobby Test server", "the game's name by default"
    a.backend.net.close()
    b.backend.net.close()


SERVER_ENV = ("AUTOMATA_NET_HOST", "AUTOMATA_NET_MAX_PLAYERS", "AUTOMATA_NET_SERVER_NAME",
              "AUTOMATA_NET_DEDICATED")


def clean_server_env(monkeypatch):
    for k in SERVER_ENV:
        monkeypatch.setenv(k, "x")  # restored (removed) after the test
        monkeypatch.delenv(k)


def test_the_player_runs_dedicated_servers(monkeypatch):
    import os

    from automata import player

    # --port and friends are a server's: a main script gets them otherwise.
    opts = player._options(["--port", "9", "--headless"])
    assert opts["port"] is None and opts["rest"] == ["--port", "9"] and opts["headless"]
    opts = player._options(["--server", "--port", "9", "--max-players=3", "--name", "Box"])
    assert (opts["server"], opts["port"], opts["max_players"], opts["name"]) == (
        True, 9, 3, "Box")
    assert player._options(["--port", "9"], server=True)["port"] == 9

    clean_server_env(monkeypatch)
    manifest = {"name": "Crates", "version": "1.0"}
    assert player._server_settings(manifest, player._options([])) is None
    assert "AUTOMATA_NET_HOST" not in os.environ

    # game.json's "server", the options over it, the environment over both.
    manifest["server"] = {"port": 7790, "max_players": 12, "name": "Crates server"}
    got = player._server_settings(manifest, player._options([], server=True))
    assert got == {"port": "7790", "max_players": "12", "name": "Crates server"}
    assert os.environ["AUTOMATA_NET_DEDICATED"] == "1"
    clean_server_env(monkeypatch)
    got = player._server_settings(manifest, player._options(["--port", "7791"], server=True))
    assert got["port"] == "7791" and got["max_players"] == "12"
    clean_server_env(monkeypatch)
    monkeypatch.setenv("AUTOMATA_NET_HOST", "7000")
    got = player._server_settings(manifest, player._options(["--port", "7791"], server=True))
    assert got["port"] == "7000"
    # --server on a build without settings: the defaults.
    clean_server_env(monkeypatch)
    got = player._server_settings({"name": "Crates"}, player._options(["--server"]))
    assert got == {"port": "7777", "max_players": "8", "name": "Crates server"}


def test_exported_games_match_the_project_they_came_from(tmp_path):
    # An exported game has no build.ron, only game.json (with the name and
    # version automata-cli copied from it): players of an export (desktop,
    # browser, a server build) must match players in Oberon or run_scene.
    from automata.script_api import _net_identity

    project = tmp_path / "project"
    project.mkdir()
    (project / "build.ron").write_text('BuildConfig(\n    name: "Net Lobby",\n    version: "0.1.0",\n)\n')
    exported = tmp_path / "game"
    (exported / "scenes").mkdir(parents=True)
    (exported / "game.json").write_text('{"name": "Net Lobby", "version": "0.1.0", "start_scene": "level.ron"}')
    assert _net_identity(str(project)) == ("Net Lobby", "0.1.0")
    assert _net_identity(str(exported)) == ("Net Lobby", "0.1.0")
    assert _net_identity(str(exported / "scenes")) == ("Net Lobby", "0.1.0")
    bare = tmp_path / "bare"
    bare.mkdir()
    (bare / "game.json").write_text("not json")
    assert _net_identity(str(bare)) == ("bare", "")


# --- join codes through a relay (F1g) -------------------------------------


def relay_run(relay, *sessions, frames=10):
    events = [[] for _ in sessions]
    for _ in range(frames):
        for i, ev in enumerate(step(*sessions)):
            events[i].extend(ev)
        relay.update()
    return events


def test_sessions_meet_through_a_relay_with_a_join_code():
    relay = at.NetRelay(41030, memory=True)
    assert relay.games == 0 and "NetRelay(port=41030" in repr(relay)
    host, guest = at.NetSession(), at.NetSession()
    host.host(max_players=4, name="Ann", game="G", version="1", relay="memory:41030")
    assert host.mode == "hosting" and host.code is None
    relay_run(relay, host, frames=3)
    code = host.code
    assert code and len(code) == 7 and code[4] == "-", code
    assert relay.games == 1
    guest.join(code.lower(), name="Bo", game="G", version="1", relay="memory:41030")
    h, g = relay_run(relay, host, guest, frames=20)
    assert ("player_joined", 2, "Bo") in h
    assert g[:3] == [("connected", 2), ("player_joined", 1, "Ann"), ("player_joined", 2, "Bo")]
    assert relay.players == 1 and guest.code is None
    # The code with the relay given along works too; a wrong one says so.
    other = at.NetSession()
    other.join(f"{code}@memory:41030", name="Cy", game="G", version="1")
    lost = at.NetSession()
    lost.join("ZZZZ-99@memory:41030", name="Lost", game="G", version="1")
    _, _, o, nope = relay_run(relay, host, guest, other, lost, frames=20)
    assert ("connected", 3) in o
    assert len(nope) == 1 and nope[0][0] == "disconnected"
    assert nope[0][1].startswith("couldn't connect: no game has that code"), nope
    host.leave()
    _, g, _ = relay_run(relay, host, guest, other, frames=10)
    assert ("disconnected", "server closed") in g
    assert relay.games == 0


def test_a_relay_on_a_taken_port_says_why():
    first = at.NetRelay(41031, memory=True)
    with pytest.raises(OSError, match="could not run the relay on port 41031"):
        at.NetRelay(41031, memory=True)
    del first


RELAY_LOBBY = LOBBY + """
def update(entity, ctx):
    entity.state["code"] = ctx.net.code
"""


def test_ctx_net_hosts_through_the_games_relay_and_joins_with_the_code(tmp_path, monkeypatch):
    monkeypatch.delenv("AUTOMATA_NET_RELAY", raising=False)
    relay = at.NetRelay(41032, memory=True)
    a, ra = make_host(tmp_path, "a")
    b, rb = make_host(tmp_path, "b")
    for folder in ("a", "b"):
        (tmp_path / folder / "build.ron").write_text(
            'BuildConfig(\n    name: "Lobby Test",\n    version: "2.1",\n'
            '    server: (port: 7790),\n    relay: "memory:41032",\n)\n')
        (tmp_path / folder / "lobby.py").write_text(RELAY_LOBBY)
    frame((a, ra), (b, rb))
    na, nb = a.ctx.net, b.ctx.net
    assert na.relay == "memory:41032" and na.code is None
    na.host(relay=True, name="Ann")
    assert na.hosting and na.port is None and na.code is None
    for _ in range(3):
        frame((a, ra), (b, rb))
        relay.update()
    code = na.code
    assert code and a.entities[1].state["code"] == code
    nb.join(code, name="Bo")
    for _ in range(20):
        frame((a, ra), (b, rb))
        relay.update()
    assert nb.mode == "client" and nb.me == 2 and nb.code is None
    assert ("net:player_joined", {"player": 2, "name": "Bo"}) in log(a)
    nb.send("hello")
    for _ in range(8):
        frame((a, ra), (b, rb))
        relay.update()
    assert ("chat", 1, {"to_you": 2}) in log(b)
    na.leave()
    assert na.code is None
    for _ in range(6):
        frame((a, ra), (b, rb))
        relay.update()
    assert ("net:disconnected", {"reason": "server closed"}) in log(b)
    b.backend.net.close()


def test_ctx_net_explains_a_missing_relay(tmp_path, monkeypatch):
    monkeypatch.delenv("AUTOMATA_NET_RELAY", raising=False)
    a, ra = make_host(tmp_path, "a")
    frame((a, ra))
    net = a.ctx.net
    assert net.relay == ""
    with pytest.raises(ValueError, match="needs a relay: put its address in build.ron's relay"):
        net.host(relay=True)
    with pytest.raises(ValueError, match="needs the game's relay"):
        net.join("ABCD-12")
    with pytest.raises(ValueError, match="needs the relay's address"):
        net.host(relay="  ")
    assert net.offline
    # Given along with the code, no setting is needed.
    net.join("ABCD-12@memory:41039")
    assert net.connecting
    out = a.frame(ra, delta=1 / 60)
    assert out.net == [["join", {"address": "ABCD-12@memory:41039", "name": "",
                                 "game": "Lobby Test", "version": "2.1"}]]
    net.leave()
    monkeypatch.setenv("AUTOMATA_NET_RELAY", "relay.example.com")
    b, rb = make_host(tmp_path, "b")
    frame((b, rb))
    assert b.ctx.net.relay == "relay.example.com"


def test_the_environment_hosts_through_the_relay(tmp_path, monkeypatch):
    relay = at.NetRelay(41033, memory=True)
    a, ra = make_host(tmp_path, "a")
    monkeypatch.setenv("AUTOMATA_NET_RELAY", "memory:41033")
    monkeypatch.setenv("AUTOMATA_NET_HOST", "relay")
    out = a.frame(ra, delta=1 / 60)
    assert out.net[0][0] == "host" and out.net[0][1]["relay"] == "memory:41033"
    a.backend.net.apply(out.net, a.backend.log)
    for _ in range(3):
        frame((a, ra))
        relay.update()
    assert a.ctx.net.code and a.ctx.net.started_for_you
    a.backend.net.close()


def test_exported_games_keep_their_relay(tmp_path, monkeypatch):
    from automata.script_api import _net_relay

    monkeypatch.delenv("AUTOMATA_NET_RELAY", raising=False)
    project = tmp_path / "project"
    project.mkdir()
    (project / "build.ron").write_text(
        'BuildConfig(\n    name: "Net Lobby",\n    steam: (app_id: 480),\n'
        '    relay: "relay.example.com:9000",\n)\n')
    exported = tmp_path / "game"
    (exported / "scenes").mkdir(parents=True)
    (exported / "game.json").write_text('{"name": "Net Lobby", "relay": "relay.example.com:9000"}')
    assert _net_relay(str(project)) == "relay.example.com:9000"
    assert _net_relay(str(exported)) == "relay.example.com:9000"
    assert _net_relay(str(exported / "scenes")) == "relay.example.com:9000"
    plain = tmp_path / "plain"
    plain.mkdir()
    (plain / "build.ron").write_text('BuildConfig(name: "x")')
    assert _net_relay(str(plain)) == ""
