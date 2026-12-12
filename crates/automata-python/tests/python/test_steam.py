"""automata.steam against a fake steam_api library (fake_steam/), built
with the system's C compiler: achievements, stats, batching, the overlay,
older libraries, Steam missing or failing, and scenes using ctx.steam."""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import textwrap
from pathlib import Path

import pytest

from automata import steam as steam_mod

HERE = Path(__file__).parent
CC = shutil.which("cc") or shutil.which("gcc") or shutil.which("clang")

needs_cc = pytest.mark.skipif(CC is None or sys.platform == "win32",
                              reason="needs a C compiler (Linux or macOS)")


def build(folder: Path, *flags: str) -> Path:
    folder.mkdir(parents=True, exist_ok=True)
    out = folder / steam_mod.library_names()[0]
    subprocess.run([CC, "-shared", "-fPIC", "-O1", "-o", str(out),
                    str(HERE / "fake_steam" / "fake_steam_api.c"), *flags], check=True)
    return out


@pytest.fixture(scope="module")
def fake(tmp_path_factory) -> Path:
    if CC is None or sys.platform == "win32":
        pytest.skip("needs a C compiler (Linux or macOS)")
    return build(tmp_path_factory.mktemp("steam") / "new")


@pytest.fixture(scope="module")
def fake_old(tmp_path_factory) -> Path:
    if CC is None or sys.platform == "win32":
        pytest.skip("needs a C compiler (Linux or macOS)")
    return build(tmp_path_factory.mktemp("steam") / "old", "-DOLD_SDK")


def run(code: str, tmp_path: Path, lib: Path | None, **env: str) -> tuple[list[str], str]:
    """Runs ``code`` in a fresh Python (the fake keeps its state per
    process); returns the fake's call log and the output."""
    log = tmp_path / "calls.log"
    log.unlink(missing_ok=True)
    full = {k: v for k, v in os.environ.items()
            if k not in ("SteamAppId", "SteamGameId", "SteamDeck", "AUTOMATA_STEAM_API")}
    full.update(FAKE_STEAM_LOG=str(log), FAKE_STEAM_ACHIEVEMENTS="ACH_WIN,ACH_COINS",
                FAKE_STEAM_STATS="coins:i,distance:f", **env)
    if lib is not None:
        full["AUTOMATA_STEAM_API"] = str(lib)
    proc = subprocess.run([sys.executable, "-c", textwrap.dedent(code)], env=full, cwd=tmp_path,
                          capture_output=True, text=True, timeout=120)
    assert proc.returncode == 0, proc.stdout + proc.stderr
    calls = log.read_text().splitlines() if log.exists() else []
    return calls, proc.stdout + proc.stderr


@needs_cc
def test_achievements_and_stats_reach_steam(fake, tmp_path):
    calls, out = run("""
        from automata import steam
        s = steam.init(480)
        assert s.available and s.status == "running", s.status
        assert s.app_id == 480 and s.user_name == "Fake Player" and s.language == "english"
        assert s.achievements == ["ACH_WIN", "ACH_COINS"]
        assert not s.unlocked("ACH_WIN")
        assert s.unlock("ACH_WIN") and s.unlocked("ACH_WIN")
        assert s.unlock("ACH_WIN")            # again: nothing new
        assert not s.unlock("ACH_NOPE")       # Steam doesn't know it
        assert s.set_stat("coins", 3) and s.stat("coins") == 3
        assert s.add_stat("coins", 2) == 5
        assert s.set_stat("distance", 12.5) and s.stat("distance") == 12.5
        assert s.set_stat("distance", 3) and s.stat("distance") == 3.0  # int to a float stat
        assert s.stat("missing", -1) == -1
        assert s.progress("ACH_COINS", 5, 10)
        s._flush()                            # end of frame: the unlock goes now
        s._flush()                            # nothing new
        s.set_stat("coins", 6)
        s._flush()                            # stats wait for STORE_INTERVAL
        print("stores before exit ok")
    """, tmp_path, fake)
    assert calls[0] == "InitFlat app=480"
    assert calls.count("SetAchievement ACH_WIN") == 1
    assert "SetStatInt32 coins 5" in calls and "SetStatFloat distance 12.5" in calls
    assert "IndicateAchievementProgress ACH_COINS 5" in calls
    stores = [c for c in calls if c.startswith("StoreStats")]
    # One for the unlock, one at exit for the stats changed since.
    assert stores == ["StoreStats 1", "StoreStats 2"], calls
    assert calls[-1] == "Shutdown"
    assert calls.index("StoreStats 2") < calls.index("Shutdown")
    assert "there's no achievement 'ACH_NOPE'" in out
    assert "steam: running as app 480 for Fake Player" in out


@needs_cc
def test_cloud_is_on_when_steam_says_so(fake, tmp_path):
    code = """
        from automata import steam
        print("cloud", steam.init(480).cloud)
    """
    _, out = run(code, tmp_path, fake)
    assert "cloud False" in out
    _, out = run(code, tmp_path, fake, FAKE_STEAM_CLOUD="1")
    assert "cloud True" in out
    _, out = run(code, tmp_path, None)
    assert "cloud False" in out


@needs_cc
def test_the_overlay_opens_and_closes(fake, tmp_path):
    calls, _ = run("""
        import ctypes
        from automata import steam
        s = steam.init(480)
        seen = []
        s.on_overlay(seen.append)
        assert s.overlay_enabled and not s.overlay_open
        assert s.open_overlay("achievements")
        s._frame()
        assert s.overlay_open and seen == [True]
        ctypes.CDLL(steam.find_library()).FakeSteam_SetOverlay(0)
        s._frame()
        assert not s.overlay_open and seen == [True, False]
        assert s.open_store() and s.open_url("https://example.com", modal=True)
        try:
            s.open_overlay("nope")
        except ValueError as e:
            assert "achievements" in str(e)
        else:
            raise AssertionError("no error")
    """, tmp_path, fake)
    assert "ActivateGameOverlay achievements" in calls
    assert "ActivateGameOverlayToStore 480" in calls
    assert "ActivateGameOverlayToWebPage https://example.com" in calls


@needs_cc
def test_an_older_library_waits_for_the_stats(fake_old, tmp_path):
    calls, _ = run("""
        from automata import steam
        s = steam.init(480)
        assert s.available
        # Before the stats arrive: calls wait, reads see what's waiting.
        assert s.unlock("ACH_WIN") and s.unlocked("ACH_WIN")
        assert s.set_stat("coins", 4) and s.stat("coins") == 4
        s._flush()
        s._frame()                           # UserStatsReceived_t
        assert s.unlocked("ACH_WIN") and s.stat("coins") == 4
        s._flush()
    """, tmp_path, fake_old)
    assert calls[:3] == ["Init app=480", "ManualDispatch_Init", "RequestCurrentStats"]
    assert calls.index("SetAchievement ACH_WIN") > calls.index("RequestCurrentStats")
    assert "SetStatInt32 coins 4" in calls
    assert calls.count("StoreStats 1") == 1


@needs_cc
def test_started_by_steam_or_restarting(fake, tmp_path):
    calls, _ = run("""
        from automata import steam
        s = steam.init(480, restart=True)
        assert s.available and s.app_id == 999
    """, tmp_path, fake, SteamAppId="999")
    # Steam started it: no restart, and Steam's app id wins.
    assert calls == ["InitFlat app=999", "ManualDispatch_Init", "Shutdown"]
    calls, _ = run("""
        from automata import steam
        s = steam.init(480, restart=True)
        assert not s.available and s.status == "restarting through Steam"
    """, tmp_path, fake, FAKE_STEAM_RESTART="1")
    assert calls == ["RestartAppIfNecessary 480"]


@needs_cc
def test_steam_failing_or_missing_keeps_the_game_going(fake, tmp_path):
    _, out = run("""
        from automata import steam
        s = steam.init(480)
        assert not s.available
        assert s.status == "Steam didn't start: Steam isn't running", s.status
        assert s.unlock("ACH_WIN") and s.unlocked("ACH_WIN")
        assert s.set_stat("coins", 2) and s.add_stat("coins") == 3
        assert s.user_name is None and s.achievements == [] and not s.open_overlay()
        s.clear("ACH_WIN")
        assert not s.unlocked("ACH_WIN")
    """, tmp_path, fake, FAKE_STEAM_FAIL="Steam isn't running")
    assert "steam (offline): achievement 'ACH_WIN' unlocked" in out
    _, out = run("""
        from automata import steam
        s = steam.init(480, folders=["."])
        assert not s.available and s.status.startswith("no "), s.status
        assert s.app_id == 480
    """, tmp_path, None)


def test_offline_without_init():
    steam_mod._reset_for_tests()
    try:
        s = steam_mod.client()
        logged = []
        s._log = lambda level, msg: logged.append(msg)
        assert not s.available and s.status == "not started"
        assert s.unlock("ACH_X") and s.unlocked("ACH_X")
        s.unlock("ACH_X")
        assert logged.count("steam (offline): achievement 'ACH_X' unlocked") == 1
        with pytest.raises(TypeError):
            s.set_stat("x", "3")
        with pytest.raises(ValueError):
            s.unlock("")
        s._frame()
        s._flush(final=True)
        s.shutdown()
    finally:
        steam_mod._reset_for_tests()


def test_scripts_log_through_the_game_unless_init_had_a_log():
    from automata import script_api as api

    steam_mod._reset_for_tests()
    try:
        game_log = []
        s = api._steam_client(lambda level, msg: game_log.append(msg))
        assert s is steam_mod.client()
        s.unlock("ACH_LOG")
        assert "steam (offline): achievement 'ACH_LOG' unlocked" in game_log
        steam_mod._reset_for_tests()
        own = []
        steam_mod.init(480, folders=["/nonexistent"], log=lambda level, msg: own.append(msg))
        s = api._steam_client(lambda level, msg: game_log.append(msg))
        s.unlock("ACH_OWN")
        assert any("ACH_OWN" in m for m in own)
        assert not any("ACH_OWN" in m for m in game_log)
    finally:
        steam_mod._reset_for_tests()


def test_steam_deck_from_the_environment(monkeypatch):
    monkeypatch.setenv("SteamDeck", "1")
    assert steam_mod.on_steam_deck() and steam_mod.Steam().steam_deck
    monkeypatch.setenv("SteamDeck", "0")
    assert not steam_mod.Steam().steam_deck


GAME_SCRIPT = '''
def start(entity, ctx):
    ctx.log("steam:", ctx.steam.available, ctx.steam.user_name)

def update(entity, ctx):
    if ctx.time.frame == 2:
        ctx.steam.add_stat("coins", 3)
        ctx.steam.unlock("ACH_COINS")
    if ctx.time.frame == 3:
        ctx.steam.open_overlay("achievements")
    if ctx.time.frame == 4:
        ctx.log("overlay open:", ctx.steam.overlay_open)
'''


def _game(tmp_path: Path, steam: dict | None) -> Path:
    """A game folder as an export lays it out, with the script above."""
    folder = tmp_path / "game"
    folder.mkdir()
    (folder / "game.py").write_text(GAME_SCRIPT)
    (folder / "game.json").write_text(json.dumps(
        {"name": "Steam Test", "start_scene": "level.ron", "resolution": [320, 240],
         **({"steam": steam} if steam else {})}))
    subprocess.run([sys.executable, "-c", textwrap.dedent(f"""
        import automata as at
        p = at.Entity("Player").add(at.Transform())
        p.script = "game.py"
        at.Scene().add(p).save({str(folder / "level.ron")!r})
    """)], check=True)
    return folder


PLAY = """
from automata import player
player.main([{folder!r}, "--headless", "--frames", "6"])
"""


@needs_cc
def test_an_exported_game_uses_steam(fake, tmp_path):
    folder = _game(tmp_path, {"app_id": 480})
    shutil.copy(fake, folder / fake.name)  # where the export puts it
    env = {"AUTOMATA_SAVE_DIR": str(tmp_path / "saves")}
    log = tmp_path / "calls.log"
    calls, out = run(PLAY.format(folder=str(folder)), tmp_path, None, **env)
    assert calls[0] == "InitFlat app=480", calls
    assert "SetStatInt32 coins 3" in calls and "SetAchievement ACH_COINS" in calls
    # The unlock's frame sends it; the overlay opened from a script.
    assert calls.index("StoreStats 1") > calls.index("SetAchievement ACH_COINS")
    assert "ActivateGameOverlay achievements" in calls
    assert "steam: True Fake Player" in out
    assert "overlay open: True" in out
    assert calls[-1] == "Shutdown"
    assert log.exists()


@needs_cc
def test_an_exported_game_restarts_through_steam(fake, tmp_path):
    folder = _game(tmp_path, {"app_id": 480, "restart": True})
    shutil.copy(fake, folder / fake.name)
    calls, out = run(PLAY.format(folder=str(folder)), tmp_path, None, FAKE_STEAM_RESTART="1",
                     AUTOMATA_SAVE_DIR=str(tmp_path / "saves"))
    assert calls == ["RestartAppIfNecessary 480"]
    assert "starting the game through Steam" in out
    assert "steam:" not in out.replace("steam: starting", "")


def test_a_game_without_steam_runs_offline(tmp_path):
    folder = _game(tmp_path, None)
    calls, out = run(PLAY.format(folder=str(folder)), tmp_path, None,
                     AUTOMATA_SAVE_DIR=str(tmp_path / "saves"))
    assert calls == []
    assert "steam: False None" in out
    assert "steam (offline): achievement 'ACH_COINS' unlocked" in out
    assert "overlay open: False" in out


# --- multiplayer (ROADMAP F1h): lobbies, invites and networking --------------
#
# Each process is one Steam user. The fake's users find each other through
# FAKE_STEAM_DIR and send their packets over UDP on this machine.

ANN, BO, CY = 76561197960287930, 76561197960287931, 76561197960287932


def spawn(code: str, tmp_path: Path, lib: Path, user: int, name: str, *args: str,
          **env: str) -> subprocess.Popen:
    """Starts ``code`` as Steam user ``user`` (it plays until the test
    writes ``stop`` in ``tmp_path``)."""
    full = {k: v for k, v in os.environ.items()
            if k not in ("SteamAppId", "SteamGameId", "SteamDeck", "AUTOMATA_PLAYER_NAME",
                         "AUTOMATA_NET_HOST", "AUTOMATA_NET_JOIN", "AUTOMATA_NET_RELAY")}
    full.update(AUTOMATA_STEAM_API=str(lib), FAKE_STEAM_DIR=str(tmp_path / "steam"),
                FAKE_STEAM_ID=str(user), FAKE_STEAM_NAME=name,
                FAKE_STEAM_LOG=str(tmp_path / f"{name}.log"), STOP=str(tmp_path / "stop"), **env)
    (tmp_path / "steam").mkdir(exist_ok=True)
    return subprocess.Popen([sys.executable, "-c", textwrap.dedent(code), *args], env=full,
                            cwd=tmp_path, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            text=True)


def finish(tmp_path: Path, *procs: subprocess.Popen, first: int = 1) -> list[dict]:
    """Waits for the first ``first`` processes, then stops the rest; returns
    each one's last printed line as JSON."""
    outs = [p.communicate(timeout=90)[0] for p in procs[:first]]
    (tmp_path / "stop").write_text("")
    outs += [p.communicate(timeout=60)[0] for p in procs[first:]]
    for p, out in zip(procs, outs):
        assert p.returncode == 0, out
    return [json.loads(out.strip().splitlines()[-1]) for out in outs]


STEAM_HOST = """
    import json, os, sys, time
    from automata import steam
    s = steam.init(480)
    got = {"requests": [], "packets": []}
    s.create_lobby("public", 3, lambda lobby, why: got.update(lobby=lobby, why=why))
    end = time.monotonic() + 60
    while not os.path.exists(os.environ["STOP"]) and time.monotonic() < end:
        s._frame()
        if got.get("lobby") and "data" not in got:
            got["data"] = s.set_lobby_data(got["lobby"], "automata_game", "Steam Test")
            s.set_lobby_data(got["lobby"], "automata_name", s.user_name)
        for user in s.take_session_requests():
            got["requests"].append(user)
            s.accept_session(user)
        for sender, data in s.receive_packets():
            got["packets"].append([sender, data.decode()])
            s.send_packet(sender, b"pong:" + data)
        time.sleep(0.01)
    got["members"] = s.lobby_members(got["lobby"]) if got.get("lobby") else []
    print(json.dumps(got))
"""

STEAM_GUEST = """
    import json, time
    from automata import steam
    s = steam.init(480)
    got = {"packets": []}
    s.find_lobbies({"automata_game": "Nope"}, lambda found: got.update(none=found))
    end = time.monotonic() + 30
    while time.monotonic() < end and "pong" not in got:
        s._frame()
        if "none" in got and "found" not in got and "asked" not in got:
            got["asked"] = True
            s.find_lobbies({"automata_game": "Steam Test"},
                           lambda found: got.update(found=found) if found else got.pop("asked"))
        if got.get("found") and "joined" not in got:
            got["joined"] = None
            s.join_lobby(got["found"][0], lambda ok, why: got.update(joined=[ok, why]))
        if got.get("joined") and "owner" not in got:
            lobby = got["found"][0]
            got.update(owner=s.lobby_owner(lobby), owner_name=s.friend_name(s.lobby_owner(lobby)),
                       name=s.lobby_data(lobby, "automata_name"), size=list(s.lobby_size(lobby)),
                       members=s.lobby_members(lobby))
            s.send_packet(got["owner"], b"ping")
        for sender, data in s.receive_packets():
            got["pong"] = [sender, data.decode()]
        time.sleep(0.01)
    s.send_packet(1234, b"anyone?")
    for _ in range(20):
        s._frame()
        time.sleep(0.01)
    got["failures"] = [list(f) for f in s.take_session_failures()]
    s.leave_lobby(got["found"][0])
    print(json.dumps(got))
"""


@needs_cc
def test_steam_lobbies_carry_packets_between_players(fake, tmp_path):
    host = spawn(STEAM_HOST, tmp_path, fake, ANN, "Ann")
    guest = spawn(STEAM_GUEST, tmp_path, fake, BO, "Bo")
    g, h = finish(tmp_path, guest, host)
    lobby = h["lobby"]
    assert lobby and h["why"] == "" and h["data"]
    assert g["none"] == [] and g["found"] == [lobby]
    assert g["joined"] == [True, ""]
    assert g["owner"] == ANN and g["owner_name"] == "Ann" and g["name"] == "Ann"
    assert g["size"] == [2, 3] and sorted(g["members"]) == [ANN, BO]
    # Bo's first packet asked Ann to accept him; she did and answered.
    assert h["requests"] == [BO] and h["packets"] == [[BO, "ping"]]
    assert g["pong"] == [ANN, "pong:ping"]
    assert g["failures"] == [[1234, "that Steam user isn't online"]]
    assert h["members"] == [ANN], "Bo left the lobby"


INVITES = """
    import ctypes, json, sys, time
    from automata import steam
    s = steam.init(480)
    got = {"argv": s.take_invites()}
    s.create_lobby("friends", 4, lambda lobby, why: got.update(lobby=lobby, why=why))
    for _ in range(50):
        s._frame()
        if "lobby" in got:
            break
        time.sleep(0.01)
    if got["lobby"]:
        got["invite"] = s.invite(got["lobby"])
        u64 = ctypes.c_uint64
        s._lib.FakeSteam_Invite(u64(got["lobby"]), u64(76561197960287931))
        s._frame()
        got["invites"] = s.take_invites()
    got["no_lobby"] = s.invite(0)
    print(json.dumps(got))
"""


@needs_cc
def test_invites_open_the_overlay_and_arrive_as_lobbies(fake, tmp_path):
    proc = spawn(INVITES, tmp_path, fake, ANN, "Ann", "+connect_lobby", "109775240000000077")
    got = finish(tmp_path, proc)[0]
    assert got["argv"] == [[109775240000000077, 0]], "Steam started the game for an invite"
    lobby = got["lobby"]
    assert got["invite"] and got["invites"] == [[lobby, BO]] and not got["no_lobby"]
    calls = (tmp_path / "Ann.log").read_text().splitlines()
    assert any(c.startswith("ActivateGameOverlayInviteDialog") for c in calls), calls


@needs_cc
def test_a_steam_without_lobbies_says_so(fake, tmp_path):
    proc = spawn(INVITES, tmp_path, fake, ANN, "Ann", FAKE_STEAM_NO_LOBBIES="1")
    got = finish(tmp_path, proc)[0]
    assert got["lobby"] is None and got["why"], got


# --- ctx.net over Steam --------------------------------------------------------

NET_PRELUDE = """
    import json, os, sys, time
    import automata as at
    from automata import script_api as api, steam

    class Backend(api.Backend):
        def __init__(self, base):
            self.base, self.net, self.logs = base, api.NetDriver(at.NetSession()), []
        def base_dir(self):
            return self.base
        def networking(self):
            return True
        def take_net(self):
            return self.net.take(1 / 60)
        def log(self, level, message):
            self.logs.append([level, message])
        def error(self, report):
            raise AssertionError(report["traceback"])

    SCRIPT = '''
    def start(entity, ctx):
        entity.state["log"] = log = []
        for ch in ("net:connected", "net:player_joined", "net:player_left", "net:disconnected",
                   "net:invite"):
            ctx.subscribe(ch, lambda m: log.append([m.channel, m.data]))
        ctx.subscribe("net:chat", lambda m: log.append(["chat", m.sender, m.data]))
        ctx.subscribe("net:hello", lambda m: ctx.net.send("chat", {"to_you": m.sender},
                                                                 to=m.sender))
    '''
    folder = os.path.abspath(sys.argv[1])
    os.makedirs(folder, exist_ok=True)
    with open(os.path.join(folder, "build.ron"), "w") as f:
        f.write('BuildConfig(\\n    name: "Steam Test",\\n    version: "1.0",\\n)\\n')
    with open(os.path.join(folder, "lobby.py"), "w") as f:
        f.write(SCRIPT)
    st = steam.init(480, log=lambda level, message: None)
    backend = Backend(folder)
    host = api.ScriptHost(backend, on_error="report")
    records = [{"id": 1, "name": "Game", "script": os.path.join(folder, "lobby.py")}]
    net = None

    def frame():
        st._frame()
        out = host.frame(records, delta=1 / 60)
        backend.net.apply(out.net, backend.log)
        time.sleep(0.005)

    def play(until, seconds=30):
        end = time.monotonic() + seconds
        while time.monotonic() < end and not until():
            frame()

    frame()
    net = host.ctx.net
    log = host.entities[1].state["log"]

    def report(**more):
        print(json.dumps({"log": log, "logs": backend.logs, "players":
                          [[p.id, p.name] for p in net.players], "mode": net.mode, **more}))
"""

NET_HOST = NET_PRELUDE + """
    assert net.steam, st.networking_status()
    with_relay = with_dedicated = ""
    try:
        net.host(steam=True, relay="relay.example.com")
    except ValueError as e:
        with_relay = str(e)
    try:
        net.host(steam="public", dedicated=True)
    except ValueError as e:
        with_dedicated = str(e)
    net.host(steam="public", max_players=3)
    assert net.hosting and net.port is None
    play(lambda: net.lobby)
    lobby = net.lobby
    play(lambda: len(net.players) == 3, 40)
    invited = net.invite()
    play(lambda: os.path.exists(os.environ["STOP"]), 60)
    report(lobby=lobby, invited=invited, with_relay=with_relay, with_dedicated=with_dedicated)
"""

NET_GUEST = NET_PRELUDE + """
    play(lambda: net.steam_lobbies)
    found = [[g.id, g.name, g.players, g.max_players, g.version, g.compatible, g.address]
             for g in net.steam_lobbies]
    net.join(net.steam_lobbies[0])
    assert net.connecting
    play(lambda: net.mode == "client")
    joined = [net.mode, net.me, net.lobby]
    play(lambda: len(net.players) == 3, 40)
    net.send("hello")
    play(lambda: any(e[0] == "chat" for e in log))
    play(lambda: os.path.exists(os.environ["GO"]), 40)
    net.leave()
    for _ in range(20):
        frame()
    report(found=found, joined=joined, invite=net.invite())
"""

NET_INVITED = NET_PRELUDE + """
    play(lambda: net.mode == "client", 40)
    joined = [net.mode, net.me, net.lobby]
    play(lambda: len(net.players) == 3, 40)
    open(os.environ["GO"], "w").close()
    play(lambda: any(e[0] == "net:player_left" for e in log), 40)
    report(joined=joined)
"""


@needs_cc
def test_ctx_net_hosts_and_joins_over_steam(fake, tmp_path):
    go = str(tmp_path / "go")
    host = spawn(NET_HOST, tmp_path, fake, ANN, "Ann", str(tmp_path / "a"), GO=go)
    guest = spawn(NET_GUEST, tmp_path, fake, BO, "Bo", str(tmp_path / "b"), GO=go)
    invited = spawn(NET_INVITED, tmp_path, fake, CY, "Cy", str(tmp_path / "c"), GO=go,
                    FAKE_STEAM_INVITE="1")
    b, c, a = finish(tmp_path, guest, invited, host, first=2)
    lobby = a["lobby"]
    assert lobby and a["invited"]
    assert "Steam or through a relay, not both" in a["with_relay"]
    assert "dedicated server can't host over Steam" in a["with_dedicated"]
    # Bo found the lobby (named after its host), joined it and played.
    entry = b["found"][0]
    assert entry[2] in (1, 2), "Ann, and perhaps Cy already"
    assert entry[:2] + entry[3:] == [lobby, "Ann", 3, "1.0", True, f"lobby:{lobby}"], entry
    assert b["joined"][0] == "client" and b["joined"][2] == lobby
    assert ["chat", 1, {"to_you": b["joined"][1]}] in b["log"]
    assert b["log"][-1] == ["net:disconnected", {"reason": "left"}]
    assert not b["invite"], "no lobby once Bo left"
    # Cy accepted Steam's invite and was taken into the game.
    invite = next((e for e in c["log"] if e[0] == "net:invite"), None)
    assert invite, c
    assert invite[1] == {"lobby": lobby, "friend": ANN, "name": "Ann"}
    assert c["joined"][0] == "client" and c["joined"][2] == lobby
    # Everyone plays under their Steam name.
    names = sorted(name for _, name in c["players"])
    assert names == ["Ann", "Cy"], c["players"]
    assert ["net:player_left", {"player": b["joined"][1], "name": "Bo", "reason": "left"}] in c["log"]
    joined = sorted(e[1]["name"] for e in a["log"] if e[0] == "net:player_joined")
    assert joined == ["Ann", "Bo", "Cy"] and a["players"] == [[1, "Ann"]], "Cy has gone too"
    assert a["mode"] == "hosting" and a["logs"] == []
    calls = (tmp_path / "Ann.log").read_text().splitlines()
    assert any(c.startswith("ActivateGameOverlayInviteDialog") for c in calls)


NET_SIMPLE_HOST = NET_PRELUDE + """
    net.host(steam=True, name="Captain")
    play(lambda: os.path.exists(os.environ["STOP"]) or any(
        e[0] == "net:disconnected" for e in log), 60)
    report(lobby=net.lobby)
"""

NET_DIRECT = NET_PRELUDE + """
    time.sleep(0.3)
    net.join("steam:" + os.environ["HOST_ID"])
    play(lambda: len(net.players) == 2)
    report(lobby=net.lobby)
"""


@needs_cc
def test_ctx_net_joins_a_steam_user_directly(fake, tmp_path):
    host = spawn(NET_SIMPLE_HOST, tmp_path, fake, ANN, "Ann", str(tmp_path / "a"))
    guest = spawn(NET_DIRECT, tmp_path, fake, BO, "Bo", str(tmp_path / "b"), HOST_ID=str(ANN),
                  AUTOMATA_PLAYER_NAME="Bobby")
    b, a = finish(tmp_path, guest, host)
    assert b["mode"] == "client" and b["lobby"] is None, "no lobby needed"
    assert b["players"] == [[1, "Captain"], [2, "Bobby"]], "given names win"
    assert a["lobby"], "the host still made one"


@needs_cc
def test_ctx_net_reports_a_steam_that_cant_make_lobbies(fake, tmp_path):
    proc = spawn(NET_SIMPLE_HOST, tmp_path, fake, ANN, "Ann", str(tmp_path / "a"),
                 FAKE_STEAM_NO_LOBBIES="1")
    got = finish(tmp_path, proc)[0]
    end = [e for e in got["log"] if e[0] == "net:disconnected"]
    assert end and end[0][1]["reason"].startswith("couldn't host on Steam: "), got["log"]
    assert got["mode"] == "offline" and got["lobby"] is None


def test_ctx_net_without_steam_says_why(tmp_path, monkeypatch):
    import automata as at
    from automata import script_api as api

    for name in ("AUTOMATA_NET_HOST", "AUTOMATA_NET_JOIN", "AUTOMATA_PLAYER_NAME"):
        monkeypatch.delenv(name, raising=False)
    steam_mod._reset_for_tests()
    logs = []

    class Backend(api.Backend):
        net = api.NetDriver(at.NetSession())

        def base_dir(self):
            return str(tmp_path)

        def networking(self):
            return True

        def take_net(self):
            return self.net.take(1 / 60)

        def log(self, level, message):
            logs.append((level, message))

    (tmp_path / "game.py").write_text(textwrap.dedent("""
        def start(entity, ctx):
            entity.state["log"] = log = []
            ctx.subscribe("net:disconnected", lambda m: log.append(m.data["reason"]))
    """))
    host = api.ScriptHost(Backend(), on_error="raise")
    records = [{"id": 1, "name": "Game", "script": str(tmp_path / "game.py")}]

    def frame():
        out = host.frame(records, delta=1 / 60)
        host.backend.net.apply(out.net, host.backend.log)

    frame()
    net = host.ctx.net
    assert not net.steam and net.steam_lobbies == () and net.lobby is None
    assert not net.invite()
    net.search_steam_lobbies()  # nothing to search
    with pytest.raises(ValueError, match="steam= is True or one of friends, public"):
        net.host(steam="everyone")
    with pytest.raises(ValueError, match="not both"):
        net.host(steam=True, relay="relay.example.com")
    net.host(steam=True)
    net.join("steam:76561197960287931")
    net.join(api.SteamLobby(109775240000793001, "Ann"))
    frame()
    reasons = host.entities[1].state["log"]
    why = "this game didn't start Steam"
    assert reasons[0].startswith(f"couldn't host on Steam: {why}"), reasons
    assert reasons[1].startswith(f"couldn't join steam:76561197960287931 on Steam: {why}")
    assert reasons[2].startswith(f"couldn't join lobby:109775240000793001 on Steam: {why}")
    assert net.offline and host.frame(records, delta=1 / 60).net == []
    lobby = api.SteamLobby(5, "Ann", 4, 4, "0.9", False)
    assert lobby.full and lobby.address == "lobby:5" and "another version" in repr(lobby)
    assert api._steam_address(" Lobby:12 ") == ("lobby", 12)
    assert api._steam_address("steam:x") is None and api._steam_address("1.2.3.4:5") is None
    # The environment hosting over Steam says the same.
    monkeypatch.setenv("AUTOMATA_NET_HOST", "steam")
    again = api.ScriptHost(Backend(), on_error="raise")
    for _ in range(2):
        again.frame(records, delta=1 / 60)
    assert again.entities[1].state["log"][0].startswith(f"couldn't host on Steam: {why}")
    assert again.ctx.net.offline
    # A plain session can't reach Steam addresses by itself.
    s = at.NetSession()
    s.join("steam:5")
    events = s.update(1 / 60)
    assert any(e[0] == "disconnected" and "only a game running with Steam" in e[1] for e in events)
