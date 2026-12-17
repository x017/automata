"""Tests for Net Arena: predicted avatars, lag-compensated shots and a
lantern only sent to players nearby (F1i).

    pytest examples/oberon/net_arena/tests

The project rebuilds from ``build_level.py``. The tests check the committed
files match it, play offline and hosting alone, then play as two separate
processes over UDP on this machine, the guest sending through a simulated
bad connection: it walks into the pillar (and stops there on both
machines), then shoots at the sweeping drone where it sees it, and the
server scores what it saw hit.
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
    assert network_object(scene.find("Drone")).authority == "server"
    assert network_object(scene.find("Lantern")).range == 6.0
    assert network_object(scene.find("Drone")).range == 0.0
    avatar = at.Prefab.load(os.path.join(GAME, "prefabs", "avatar.prefab")).entities()[0]
    assert network_object(avatar).authority == "predicted"
    assert network_object(avatar).max_speed == 5.0


def report_of(monkeypatch, tmp_path, frames, **env):
    report = tmp_path / "report.json"
    monkeypatch.setenv("ARENA_REPORT", str(report))
    for k, v in env.items():
        monkeypatch.setenv(k, v)
    at.run_scene(LEVEL, headless=True, max_frames=frames, fixed_delta=1 / 60)
    return json.loads(report.read_text())


def test_hosting_alone_walks_and_scores(monkeypatch, tmp_path):
    got = report_of(monkeypatch, tmp_path, 300, ARENA_HOST="0", ARENA_WALK_TO="0,2",
                    ARENA_AUTOFIRE="0.25")
    me = got["avatars"]["Avatar 1"]
    assert me["mine"] and me["authority"] == "predicted"
    assert me["position"][0] == pytest.approx(0.0, abs=0.1)
    assert me["position"][2] == pytest.approx(2.0, abs=0.1)
    shots = got["shots"]
    # The host's own shots see the present: every one it aimed hits.
    assert shots["checked"] >= 5 and shots["refused"] == 0, shots
    assert shots["hits"] >= shots["checked"] - 1, shots
    assert me["attributes"]["score"] == shots["hits"]


def free_udp_port():
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def play(frames, env, report):
    code = ("import sys, automata as at; "
            "at.run_scene(sys.argv[1], headless=True, max_frames=int(sys.argv[2]), target_fps=60)")
    full = {**os.environ, **env, "ARENA_REPORT": str(report)}
    return subprocess.Popen([sys.executable, "-c", code, LEVEL, str(frames)], env=full,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)


def test_two_processes_predict_and_judge_shots_fairly(tmp_path):
    port = free_udp_port()
    host = play(780, {"ARENA_HOST": str(port), "ARENA_NAME": "Ann"}, tmp_path / "host.json")
    time.sleep(1.0)
    # Bo walks right, into the pillar (its near face at x = 3.5; he stops
    # with his middle at about 3.1), shooting all the while.
    guest = play(480, {"ARENA_JOIN": f"127.0.0.1:{port}", "ARENA_NAME": "Bo",
                       "ARENA_WALK_TO": "7,4", "ARENA_AUTOFIRE": "0.2",
                       "AUTOMATA_NET_SIMULATE": "latency=60ms, jitter=5ms"},
                 tmp_path / "guest.json")
    out_guest = guest.communicate(timeout=180)[0]
    out_host = host.communicate(timeout=180)[0]
    assert guest.returncode == 0, out_guest
    assert host.returncode == 0, out_host
    h = json.loads((tmp_path / "host.json").read_text())
    g = json.loads((tmp_path / "guest.json").read_text())
    assert g["me"] == 2 and g["mode"] == "client", out_guest
    bo = g["avatars"]["Avatar 2"]
    assert bo["mine"] and bo["authority"] == "predicted", g
    # The pillar stopped him on his own screen (prediction) and the
    # server's (authority), at the same place.
    assert 2.9 < bo["position"][0] < 3.2, g
    assert abs(bo["position"][2] - 4.0) < 0.3, g
    assert abs(h["seen"]["Avatar 2"][0] - bo["position"][0]) < 0.05, (h, g)
    # The server's shots tally: he fired from where he was, and what he
    # saw hit, hit. Checked against the drone's present position instead,
    # most would have missed.
    shots = h["shots"]
    assert shots["refused"] == 0 and shots["checked"] >= 20, (shots, out_host)
    assert shots["hits"] >= 0.75 * shots["checked"], shots
    assert shots["hits_unrewound"] < shots["hits"], shots
    # Scores are the server's: Bo sees his.
    assert bo["attributes"]["score"] >= shots["hits"] - 3, (bo, shots)
    # The lantern, far across the arena, isn't sent to Bo by the pillar.
    assert not g["lantern"]["relevant"], g
    assert h["lantern"]["relevant"]
    # He left first: his avatar went with him.
    assert sorted(h["avatars"]) == ["Avatar 1"], h
