"""Tests for Co-op Crates: 2 to 4 players push crates onto pads (F1d).

    pytest examples/oberon/coop_crates/tests

The project rebuilds from ``build_level.py``. The tests check the committed
files match it, solve it alone and hosting alone, then play it the way
Oberon's **Players: 3** does, as three processes on this machine over UDP:
the host started by ``AUTOMATA_NET_HOST`` and two guests by
``AUTOMATA_NET_JOIN``, every one of them sending through a simulated bad
connection (``AUTOMATA_NET_SIMULATE``: 100 ms each way, 2 % loss). Each
walks their avatar up their lane, the server pushes the crates, and
everyone sees the pads covered and the gate open.
"""

import json
import os
import socket
import subprocess
import sys
import time

import pytest

import automata as at
from automata.scripting import load_script

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")
build_level = load_script(os.path.join(GAME, "build_level.py"))
PAD_Z = build_level.PAD_Z
LANES = build_level.LANES


def test_the_committed_files_match_the_builder(tmp_path):
    build_level.write(str(tmp_path))
    for name in ("level.ron", os.path.join("prefabs", "avatar.prefab"),
                 os.path.join("prefabs", "crate.prefab")):
        with open(os.path.join(GAME, name), encoding="utf-8") as f:
            assert (tmp_path / name).read_text(encoding="utf-8") == f.read(), "run build_level.py"


def network_object(entity):
    found = [c for c in entity.components() if isinstance(c, at.NetworkObject)]
    return found[0] if found else None


def test_the_server_owns_the_shared_things_and_players_their_avatars():
    scene = at.Scene.load(LEVEL)
    game = network_object(scene.find("Game"))
    assert game.authority == "server"
    assert game.attributes == ["needed", "covered", "solved", "solve_time"]
    assert network_object(scene.find("Gate")).authority == "server"
    assert network_object(scene.find("Light 4")).authority == "server"
    assert network_object(scene.find("Pad 1")) is None, "pads never move"
    avatar = at.Prefab.load(os.path.join(GAME, "prefabs", "avatar.prefab")).entities()[0]
    assert network_object(avatar).authority == "owner"
    crate = at.Prefab.load(os.path.join(GAME, "prefabs", "crate.prefab")).entities()[0]
    assert network_object(crate).authority == "server"


def report_of(monkeypatch, tmp_path, frames, **env):
    report = tmp_path / "report.json"
    monkeypatch.setenv("COOP_REPORT", str(report))
    monkeypatch.setenv("COOP_AUTOPILOT", "push")
    for k, v in env.items():
        monkeypatch.setenv(k, v)
    at.run_scene(LEVEL, headless=True, max_frames=frames, fixed_delta=1 / 60)
    return json.loads(report.read_text())


def on_pad(position, lane):
    return abs(position[0] - LANES[lane]) < 0.45 and abs(position[2] - PAD_Z) < 0.45


def test_alone_offline_you_push_your_crate_and_the_gate_opens(monkeypatch, tmp_path):
    got = report_of(monkeypatch, tmp_path, 300)
    assert got["mode"] == "offline"
    assert list(got["avatars"]) == ["Avatar 1"] and list(got["crates"]) == ["Crate 1"]
    assert on_pad(got["crates"]["Crate 1"]["position"], 0)
    assert got["game"]["needed"] == 1 and got["game"]["covered"] == 1 and got["game"]["solved"]
    assert got["lights"]["Light 1"]["position"][1] > 1.2
    assert got["lights"]["Light 2"]["position"][1] < 0.2, "no player in lane 2"
    assert got["gate"]["position"][1] < 0.0


def test_hosting_alone_from_the_environment(monkeypatch, tmp_path):
    got = report_of(monkeypatch, tmp_path, 300, AUTOMATA_NET_HOST="0",
                    AUTOMATA_PLAYER_NAME="Ann")
    assert got["mode"] == "hosting" and got["players"] == 1
    me = got["avatars"]["Avatar 1"]
    assert me["mine"] and me["owner"] == 1 and me["authority"] == "owner"
    crate = got["crates"]["Crate 1"]
    assert crate["mine"] and crate["authority"] == "server" and crate["attributes"]["lane"] == 0
    assert got["game"]["solved"]


def free_udp_port():
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


BAD_LINE = "latency=100ms, jitter=10ms, loss=2%"


def play(frames, env, report):
    code = ("import sys, automata as at; "
            "at.run_scene(sys.argv[1], headless=True, max_frames=int(sys.argv[2]), target_fps=60)")
    full = {**os.environ, **env, "COOP_REPORT": str(report), "COOP_AUTOPILOT": "push",
            "AUTOMATA_NET_SIMULATE": BAD_LINE}
    for k in ("AUTOMATA_NET_HOST", "AUTOMATA_NET_JOIN"):
        if k not in env:
            full.pop(k, None)
    return subprocess.Popen([sys.executable, "-c", code, LEVEL, str(frames)], env=full,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)


def test_three_players_over_a_bad_connection_solve_it_together(tmp_path):
    port = free_udp_port()
    host = play(960, {"AUTOMATA_NET_HOST": str(port), "AUTOMATA_NET_MAX_PLAYERS": "3",
                      "AUTOMATA_PLAYER_NAME": "Player 1"}, tmp_path / "host.json")
    time.sleep(1.0)
    guests = [
        play(600, {"AUTOMATA_NET_JOIN": f"127.0.0.1:{port}", "AUTOMATA_PLAYER_NAME": f"Player {n}"},
             tmp_path / f"guest{n}.json")
        for n in (2, 3)
    ]
    outs = [g.communicate(timeout=180)[0] for g in guests]
    out_host = host.communicate(timeout=180)[0]
    for g, out in zip(guests, outs):
        assert g.returncode == 0, out
    assert host.returncode == 0, out_host
    h = json.loads((tmp_path / "host.json").read_text())
    reports = [json.loads((tmp_path / f"guest{n}.json").read_text()) for n in (2, 3)]
    assert h["mode"] == "hosting"
    assert h["game"]["solved"] and h["game"]["needed"] >= 1
    assert h["most_covered"] == 3, "all three pads were covered at once"
    for got, out in zip(reports, outs):
        assert got["mode"] == "client" and got["me"] in (2, 3), out
        assert got["players"] == 3, out
        assert got["rtt"] > 0.15, "both ways 100 ms late: the simulated line was on"
        # Everyone's avatar and crate arrived, under the server's names.
        assert sorted(got["avatars"]) == ["Avatar 1", "Avatar 2", "Avatar 3"], out
        assert sorted(got["crates"]) == ["Crate 1", "Crate 2", "Crate 3"], out
        mine = got["avatars"][f"Avatar {got['me']}"]
        assert mine["mine"] and mine["owner"] == got["me"]
        assert not got["avatars"]["Avatar 1"]["mine"]
        # The server pushed every crate onto its pad; this machine saw it.
        for name, crate in got["crates"].items():
            assert not crate["mine"] and crate["authority"] == "server"
            assert on_pad(crate["position"], crate["attributes"]["lane"]), (name, got)
        # The synced score, the lights and the gate.
        assert got["game"]["solved"] and got["game"]["covered"] == 3, got["game"]
        assert got["game"]["needed"] == 3
        assert got["seen_solved"] is not None
        for i in (1, 2, 3):
            assert got["lights"][f"Light {i}"]["position"][1] > 1.0, got["lights"]
        assert got["lights"]["Light 4"]["position"][1] < 0.3
        assert got["gate"]["position"][1] < 0.0, got["gate"]


def test_two_players_on_a_dedicated_server(tmp_path):
    port = free_udp_port()
    server = play(900, {"AUTOMATA_NET_HOST": str(port), "AUTOMATA_NET_DEDICATED": "1",
                        "AUTOMATA_NET_MAX_PLAYERS": "2"}, tmp_path / "server.json")
    time.sleep(1.0)
    guests = [
        play(480, {"AUTOMATA_NET_JOIN": f"127.0.0.1:{port}", "AUTOMATA_PLAYER_NAME": f"Player {n}"},
             tmp_path / f"guest{n}.json")
        for n in (1, 2)
    ]
    outs = [g.communicate(timeout=180)[0] for g in guests]
    out_server = server.communicate(timeout=180)[0]
    for g, out in zip(guests, outs):
        assert g.returncode == 0, out
    assert server.returncode == 0, out_server
    s = json.loads((tmp_path / "server.json").read_text())
    assert s["mode"] == "hosting" and s["dedicated"] and s["me"] == 1
    # Two lanes for the two who joined; none for the server.
    assert s["most_covered"] == 2 and s["seen_solved"] is not None, out_server
    for got, out in zip((json.loads((tmp_path / f"guest{n}.json").read_text()) for n in (1, 2)),
                        outs):
        assert got["mode"] == "client" and got["players"] == 2, out
        assert sorted(got["avatars"]) == ["Avatar 2", "Avatar 3"], out
        assert sorted(got["crates"]) == ["Crate 1", "Crate 2"], out
        assert got["game"]["solved"] and got["game"]["needed"] == 2, got["game"]
    # Once both left, the server started the round over.
    assert "Player 1 joined" in out_server and "Player 2 joined" in out_server
    assert "round 2 is ready" in out_server, out_server
    assert s["rounds"] == 1 and s["players"] == 0 and not s["game"]["solved"], s["game"]
    assert s["gate"]["position"][1] > 0.0, s["gate"]


@pytest.mark.skipif(sys.platform == "win32", reason="SIGTERM is how Linux stops servers")
def test_the_server_build_runs_until_sigterm_and_says_goodbye(tmp_path):
    """The game folder of `automata-cli build --target server`: game.json's
    "server" makes the player a headless dedicated server; docker stop's
    SIGTERM ends it, and its players hear it closed."""
    import shutil
    import signal

    game = tmp_path / "game"
    shutil.copytree(GAME, game, ignore=shutil.ignore_patterns("tests", "__pycache__"))
    port = free_udp_port()
    (game / "game.json").write_text(json.dumps({
        "name": "Co-op Crates", "version": "0.1.0", "start_scene": "level.ron",
        "server": {"port": port, "max_players": 2, "name": "Crates box"},
    }))
    env = {k: v for k, v in os.environ.items() if not k.startswith("AUTOMATA_NET_")}
    server = subprocess.Popen([sys.executable, "-X", "utf8", "-m", "automata.player", str(game)],
                              env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                              text=True)
    try:
        # The engine's build comes first (for bug reports), then the server.
        build = server.stdout.readline()
        assert build == f"AUTOMATA engine {at.build_label()}\n", build
        first = server.stdout.readline()
        assert f"Crates box: Co-op Crates 0.1.0, dedicated server on UDP port {port}" in first
        assert "up to 2 players" in first
        guest = at.NetSession()
        guest.join(f"127.0.0.1:{port}", name="Bo", game="Co-op Crates", version="0.1.0")
        events, deadline = [], time.monotonic() + 30
        while guest.mode != "client" and time.monotonic() < deadline:
            events += guest.update(1 / 60)
            guest.flush()
            time.sleep(1 / 60)
        assert guest.mode == "client", events
        assert guest.players == [(2, "Bo")], "the server isn't a player"
        # A second for the server's scripts to see Bo (and log it).
        until = time.monotonic() + 1.0
        while time.monotonic() < until:
            events += guest.update(1 / 60)
            guest.flush()
            time.sleep(1 / 60)
        server.send_signal(signal.SIGTERM)
        gone, deadline = None, time.monotonic() + 10
        while gone is None and time.monotonic() < deadline:
            for e in guest.update(1 / 60):
                if e[0] == "disconnected":
                    gone = e
            guest.flush()
            time.sleep(1 / 60)
        out = first + server.communicate(timeout=30)[0]
    finally:
        if server.poll() is None:
            server.kill()
    assert server.returncode == 0, out
    assert "Bo joined (1 playing)" in out, out
    assert "server stopped" in out, out
    assert "KeyboardInterrupt" not in out and "\x1b[" not in out, "a clean, plain log"
    # Told at once, rather than timing out seconds later.
    assert gone is not None and "closed" in gone[1], (gone, out)
