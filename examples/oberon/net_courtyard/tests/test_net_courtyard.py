"""Tests for Net Courtyard: replicated avatars, a beacon and a ball (F1c).

    pytest examples/oberon/net_courtyard/tests

The project rebuilds from ``build_level.py``. The tests check the committed
files match it, play offline and hosting alone, then play as two separate
processes over UDP on this machine: the host and a guest each walk their
own avatar somewhere, and each sees the other's arrive.
"""

import json
import math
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


def test_the_committed_files_match_the_builder(tmp_path):
    build_level.write(str(tmp_path))
    for name in ("level.ron", os.path.join("prefabs", "avatar.prefab")):
        with open(os.path.join(GAME, name), encoding="utf-8") as f:
            assert (tmp_path / name).read_text(encoding="utf-8") == f.read(), "run build_level.py"


def network_object(entity):
    found = [c for c in entity.components() if isinstance(c, at.NetworkObject)]
    return found[0] if found else None


def test_the_scene_and_prefab_carry_network_objects():
    scene = at.Scene.load(LEVEL)
    beacon, ball = scene.find("Beacon"), scene.find("Ball")
    assert network_object(beacon).authority == "server"
    assert network_object(beacon).attributes == ["laps"]
    assert network_object(ball).velocity
    assert network_object(scene.find("Floor")) is None
    avatar = at.Prefab.load(os.path.join(GAME, "prefabs", "avatar.prefab")).entities()[0]
    assert network_object(avatar).authority == "owner"
    assert network_object(avatar).max_speed == 6.0


def report_of(monkeypatch, tmp_path, frames, **env):
    report = tmp_path / "report.json"
    monkeypatch.setenv("COURTYARD_REPORT", str(report))
    for k, v in env.items():
        monkeypatch.setenv(k, v)
    at.run_scene(LEVEL, headless=True, max_frames=frames, fixed_delta=1 / 60)
    return json.loads(report.read_text())


def test_offline_everything_is_mine_and_nothing_spawns(monkeypatch, tmp_path):
    got = report_of(monkeypatch, tmp_path, 120)
    assert got["mode"] == "offline" and got["avatars"] == {}
    assert got["beacon"]["mine"] and got["beacon"]["authority"] is None
    assert got["beacon"]["attributes"]["laps"] == 0
    assert math.hypot(got["beacon"]["position"][0], got["beacon"]["position"][2]) == \
        pytest.approx(4.0, abs=0.05)


def test_hosting_alone_spawns_your_avatar(monkeypatch, tmp_path):
    got = report_of(monkeypatch, tmp_path, 240, COURTYARD_HOST="0", COURTYARD_WALK_TO="1,0")
    me = got["avatars"]["Avatar 1"]
    assert me["mine"] and me["owner"] == 1 and me["authority"] == "owner"
    assert me["id"] >= 1 << 20, "spawned objects get ids after the scene's"
    assert me["position"] == [1.0, 0.5, 0.0] and me["attributes"]["steps"] > 0
    assert got["beacon"]["mine"] and got["beacon"]["attributes"]["laps"] == 1
    assert got["ball"]["position"][1] == pytest.approx(0.5, abs=0.05)


def free_udp_port():
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def play(frames, env, report):
    code = ("import sys, automata as at; "
            "at.run_scene(sys.argv[1], headless=True, max_frames=int(sys.argv[2]), target_fps=60)")
    full = {**os.environ, **env, "COURTYARD_REPORT": str(report)}
    return subprocess.Popen([sys.executable, "-c", code, LEVEL, str(frames)], env=full,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)


def near(a, b, tol=0.15):
    return all(abs(x - y) <= tol for x, y in zip(a, b))


def test_two_processes_see_each_others_avatars(tmp_path):
    port = free_udp_port()
    host = play(600, {"COURTYARD_HOST": str(port), "COURTYARD_NAME": "Ann",
                      "COURTYARD_WALK_TO": "3,0"}, tmp_path / "host.json")
    time.sleep(1.0)
    guest = play(330, {"COURTYARD_JOIN": f"127.0.0.1:{port}", "COURTYARD_NAME": "Bo",
                       "COURTYARD_WALK_TO": "-3,-2"}, tmp_path / "guest.json")
    out_guest = guest.communicate(timeout=120)[0]
    out_host = host.communicate(timeout=120)[0]
    assert guest.returncode == 0, out_guest
    assert host.returncode == 0, out_host
    h = json.loads((tmp_path / "host.json").read_text())
    g = json.loads((tmp_path / "guest.json").read_text())
    assert g["me"] == 2 and g["mode"] == "client", out_guest
    # The guest got the host's avatar (made before it joined) and its own,
    # under the names the server gave them.
    assert sorted(g["avatars"]) == ["Avatar 1", "Avatar 2"], out_guest
    ann, bo = g["avatars"]["Avatar 1"], g["avatars"]["Avatar 2"]
    assert bo["mine"] and bo["owner"] == 2 and not ann["mine"] and ann["owner"] == 1
    assert ann["id"] != bo["id"]
    # Each walked their own; the other machine saw them arrive.
    assert near(ann["position"], [3.0, 0.5, 0.0]), g
    assert near(bo["position"], [-3.0, 0.5, -2.0]), g
    assert near(h["seen"]["Avatar 2"], [-3.0, 0.5, -2.0]), h
    assert bo["attributes"]["steps"] > 0 and ann["attributes"]["steps"] > 0
    # The server's objects: the guest's copies aren't its own, but they move.
    assert not g["beacon"]["mine"] and g["beacon"]["authority"] == "server"
    assert g["beacon"]["attributes"]["laps"] >= 1, "synced attributes arrive"
    radius = math.hypot(g["beacon"]["position"][0], g["beacon"]["position"][2])
    assert abs(radius - 4.0) < 0.2, g["beacon"]
    assert not g["ball"]["mine"]
    assert abs(g["ball"]["position"][1] - 0.5) < 0.1, "it fell on the server, and here"
    # The guest left first: its avatar went with it, everywhere.
    assert sorted(h["avatars"]) == ["Avatar 1"], h
