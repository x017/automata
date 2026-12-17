"""Tests for Net Lobby: hosting, joining, players and messages (ctx.net).

    pytest examples/oberon/net_lobby/tests

The project rebuilds from ``build_level.py``. The tests check the committed
scene matches it, then play the lobby headless: alone, against a raw
``NetSession`` in the same process, and as two separate processes talking
over UDP on this machine (host and guest, as on a LAN).
"""

import json
import os
import socket
import subprocess
import sys
import time

import automata as at
from automata.scripting import load_script

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")
build_level = load_script(os.path.join(GAME, "build_level.py"))


def test_the_committed_scene_matches_the_builder(tmp_path):
    build_level.write(str(tmp_path))
    with open(LEVEL, encoding="utf-8") as f:
        assert (tmp_path / "level.ron").read_text(encoding="utf-8") == f.read(), "run build_level.py"


def seats(ctx):
    return [round(ctx.scene[f"Seat {i}"].transform.position[1], 2) for i in range(1, 5)]


def test_hosting_alone_raises_one_seat(monkeypatch, tmp_path):
    monkeypatch.setenv("LOBBY_HOST", "0")  # any free port
    report = tmp_path / "host.json"
    monkeypatch.setenv("LOBBY_REPORT", str(report))
    seen = {}

    def after(ctx):
        if ctx.time.frame == 60:
            seen["seats"] = seats(ctx)
            seen["lobby"] = dict(ctx.scene["Lobby"].attributes.items())

    at.run_scene(LEVEL, headless=True, max_frames=60, update=after, fixed_delta=1 / 60)
    assert seen["lobby"]["mode"] == "hosting" and seen["lobby"]["players"] == 1
    assert seen["seats"] == [0.0, -1.2, -1.2, -1.2]
    got = json.loads(report.read_text())
    assert got["seen"] == ["Host"] and got["me"] == 1


def test_a_raw_session_joins_the_lobby_and_waves(monkeypatch):
    port = 39_501
    monkeypatch.setenv("LOBBY_HOST", str(port))
    level_text = open(LEVEL, encoding="utf-8").read()
    assert '"memory": Bool(false)' in level_text
    guest = at.NetSession()
    seen = {"events": []}

    def after(ctx):
        frame = ctx.time.frame
        if frame == 5:
            guest.join(f"memory:{port}", name="Raw", game="Net Lobby", version="0.1.0")
        if frame == 40:
            guest.send("emote", b'{"kind":"cheer"}')
            guest.send("emote", b'{"kind":"moonwalk"}')  # unknown: ignored
        if frame >= 5:
            seen["events"] += guest.update(1 / 60)
            guest.flush()
        if frame == 90:
            seen["seats"] = seats(ctx)
            seen["lobby"] = dict(ctx.scene["Lobby"].attributes.items())

    # The lobby hosts in memory (its `memory` attribute, set by a copy).
    import shutil
    import tempfile

    with tempfile.TemporaryDirectory() as tmp:
        folder = os.path.join(tmp, "game")
        shutil.copytree(GAME, folder, ignore=shutil.ignore_patterns("tests", "__pycache__"))
        level = os.path.join(folder, "level.ron")
        with open(level, "w", encoding="utf-8") as f:
            f.write(level_text.replace('"memory": Bool(false)', '"memory": Bool(true)')
                    .replace('"auto_wave": Bool(false)', '"auto_wave": Bool(true)'))
        at.run_scene(level, headless=True, max_frames=90, update=after, fixed_delta=1 / 60)
    events = seen["events"]
    assert ("connected", 2) in events
    assert ("player_joined", 1, "Host") in events and ("player_joined", 2, "Raw") in events
    # The host waved once someone was there (auto_wave), to everyone.
    assert ("message", 1, "emote", b'{"kind":"wave"}') in events
    assert seen["lobby"]["players"] == 2
    assert seen["lobby"]["emotes"] == 2, "its own wave and the guest's cheer"
    assert seen["seats"][2:] == [-1.2, -1.2] and seen["seats"][0] > -0.1


def free_udp_port():
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def play(frames, env, report):
    code = ("import sys, automata as at; "
            "at.run_scene(sys.argv[1], headless=True, max_frames=int(sys.argv[2]), target_fps=60)")
    full = {**os.environ, **env, "LOBBY_REPORT": str(report), "LOBBY_WAVE": "1"}
    return subprocess.Popen([sys.executable, "-c", code, LEVEL, str(frames)], env=full,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)


def test_two_processes_play_over_udp(tmp_path):
    port = free_udp_port()
    host = play(540, {"LOBBY_HOST": str(port), "LOBBY_NAME": "Ann"}, tmp_path / "host.json")
    time.sleep(1.0)
    guest = play(240, {"LOBBY_JOIN": f"127.0.0.1:{port}", "LOBBY_NAME": "Bo"},
                 tmp_path / "guest.json")
    out_guest = guest.communicate(timeout=120)[0]
    out_host = host.communicate(timeout=120)[0]
    assert guest.returncode == 0, out_guest
    assert host.returncode == 0, out_host
    h = json.loads((tmp_path / "host.json").read_text())
    g = json.loads((tmp_path / "guest.json").read_text())
    assert g["me"] == 2 and g["mode"] == "client"
    assert g["players"] == [[1, "Ann"], [2, "Bo"]]
    assert g["seen"] == ["Ann", "Bo"] and h["seen"] == ["Ann", "Bo"]
    # Both waved once the other was there; everyone saw both waves.
    assert sorted(map(tuple, g["emotes"])) == [(1, "wave"), (2, "wave")]
    assert sorted(map(tuple, h["emotes"])) == [(1, "wave"), (2, "wave")]
    # The guest's game ended first, and it said goodbye.
    assert "Bo left (left)" in h["chat"]
    assert h["players"] == [[1, "Ann"]]


def free_lan_port():
    """The first free port a LAN search asks (7777 to 7786)."""
    for port in range(7777, 7787):
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            try:
                s.bind(("0.0.0.0", port))
            except OSError:
                continue
            return port
    raise RuntimeError("no free LAN game port")


def test_a_guest_finds_the_host_on_the_network_and_joins(tmp_path):
    port = free_lan_port()
    host = play(480, {"LOBBY_HOST": str(port), "LOBBY_NAME": "Ann"}, tmp_path / "host.json")
    time.sleep(1.0)
    guest = play(300, {"LOBBY_FIND": "1", "LOBBY_NAME": "Bo"}, tmp_path / "guest.json")
    out_guest = guest.communicate(timeout=120)[0]
    out_host = host.communicate(timeout=120)[0]
    assert guest.returncode == 0, out_guest
    assert host.returncode == 0, out_host
    g = json.loads((tmp_path / "guest.json").read_text())
    h = json.loads((tmp_path / "host.json").read_text())
    # Found by name, at the host's port, with one player in it then.
    name, address, players = g["found"]
    assert name == "Ann" and address.endswith(f":{port}") and players == 1
    assert g["players"] == [[1, "Ann"], [2, "Bo"]] and g["me"] == 2
    assert h["seen"] == ["Ann", "Bo"]


def test_a_guest_joins_over_a_websocket_as_browsers_do(tmp_path):
    # The host listens for WebSockets on its port too (TCP); a native guest
    # can use one with a ws:// address, as the web player always does.
    port = free_udp_port()
    host = play(480, {"LOBBY_HOST": str(port), "LOBBY_NAME": "Ann"}, tmp_path / "host.json")
    time.sleep(1.0)
    guest = play(200, {"LOBBY_JOIN": f"ws://127.0.0.1:{port}", "LOBBY_NAME": "Web"},
                 tmp_path / "guest.json")
    out_guest = guest.communicate(timeout=120)[0]
    out_host = host.communicate(timeout=120)[0]
    assert guest.returncode == 0, out_guest
    assert host.returncode == 0, out_host
    g = json.loads((tmp_path / "guest.json").read_text())
    h = json.loads((tmp_path / "host.json").read_text())
    assert g["players"] == [[1, "Ann"], [2, "Web"]] and g["mode"] == "client"
    assert sorted(map(tuple, h["emotes"])) == [(1, "wave"), (2, "wave")]
    assert "Web left (left)" in h["chat"]
    assert "lobby: Web joined" in out_host


def test_host_and_guest_meet_behind_a_relay_with_a_join_code(tmp_path):
    # A relay (automata-cli relay's, run here) between two processes: the
    # host gets a join code from it and the guest joins with the code, as
    # over the internet with no ports opened (ROADMAP F1g).
    import threading

    relay = at.NetRelay(free_udp_port())
    address = f"127.0.0.1:{relay.port}"
    env = {"AUTOMATA_NET_RELAY": address}
    host = play(600, {**env, "LOBBY_HOST": "relay", "LOBBY_NAME": "Ann"}, tmp_path / "host.json")
    lines = []
    reader = threading.Thread(target=lambda: lines.extend(host.stdout), daemon=True)
    reader.start()
    log, guest, code = [], None, None
    deadline = time.monotonic() + 120
    while time.monotonic() < deadline and (host.poll() is None or (guest and guest.poll() is None)):
        log += relay.update()
        if code is None:
            said = [line for line in list(lines) if "lobby: join code " in line]
            if said:
                code = said[0].split("join code ")[1].strip()
                guest = play(240, {**env, "LOBBY_JOIN": code.lower(), "LOBBY_NAME": "Bo"},
                             tmp_path / "guest.json")
        time.sleep(0.002)
    reader.join(timeout=10)
    out_guest = guest.communicate(timeout=30)[0] if guest else ""
    assert code, "".join(lines)
    assert host.wait(timeout=30) == 0, "".join(lines)
    assert guest.returncode == 0, out_guest
    h = json.loads((tmp_path / "host.json").read_text())
    g = json.loads((tmp_path / "guest.json").read_text())
    assert h["code"] == code and g["code"] is None
    assert g["players"] == [[1, "Ann"], [2, "Bo"]] and g["mode"] == "client"
    assert sorted(map(tuple, h["emotes"])) == [(1, "wave"), (2, "wave")]
    assert "Bo left (left)" in h["chat"]
    assert log[0] == f"game {code} opened; 1 open"
    assert log[-1].startswith(f"game {code} closed"), log
