"""Tests for Kart Track: two go-karts race round an oval.

    pytest examples/oberon/kart_track/tests

The project rebuilds from ``build_level.py`` and ``make_kart.py``. The
tests check the committed files match them, then run the scene headless:
the blue Rival drives itself round and round on its wheels, and the red
Kart, steered from the test the way a player would, has its laps counted.
"""

import math
import os

import automata as at
from automata.scripting import load_script

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")
build_level = load_script(os.path.join(GAME, "build_level.py"))
make_kart = load_script(os.path.join(GAME, "make_kart.py"))
rival = load_script(os.path.join(GAME, "scripts", "rival.py"))


def test_the_committed_files_match_the_builders(tmp_path):
    build_level.write(str(tmp_path))
    with open(LEVEL, encoding="utf-8") as f:
        assert (tmp_path / "level.ron").read_text(encoding="utf-8") == f.read(), "run build_level.py"
    model = os.path.join(GAME, "models", "kart.glb")
    make_kart.write(str(tmp_path / "kart.glb"))
    with open(model, "rb") as f:
        assert (tmp_path / "kart.glb").read_bytes() == f.read(), "run make_kart.py"
    with open(model + ".import.ron", encoding="utf-8") as f:
        assert "movable_nodes: true" in f.read(), "the wheels must stay movable"


def test_the_karts_wheels_match_the_model():
    kart = at.Scene.load(LEVEL).find("Kart")
    (vehicle,) = [c for c in kart.components() if isinstance(c, at.Vehicle)]
    assert [w.node for w in vehicle.wheels] == ["wheel_fl", "wheel_fr", "wheel_rl", "wheel_rr"]
    fl = vehicle.wheels[0]
    centre = (fl.position[0], fl.position[1] - fl.suspension, fl.position[2])
    want = (-make_kart.HALF_TRACK, -make_kart.DROP, -make_kart.HALF_LENGTH)
    assert all(math.isclose(a, b, abs_tol=1e-5) for a, b in zip(centre, want)), centre
    assert vehicle.controls, "the player's kart answers the keys"
    rival_kart = at.Scene.load(LEVEL).find("Rival")
    (other,) = [c for c in rival_kart.components() if isinstance(c, at.Vehicle)]
    assert not other.controls


def test_a_headless_race():
    seen = {"rival": [], "kart": []}

    def drive_kart(ctx):
        # Steer the red kart like the rival does, as a player would.
        k = ctx.scene["Kart"]
        x, _, z = k.transform.position
        i = seen.setdefault("next", 1)
        tx, tz = rival.LINE[i]
        if math.hypot(tx - x, tz - z) < rival.REACH:
            seen["next"] = i = (i + 1) % len(rival.LINE)
            tx, tz = rival.LINE[i]
        fx, fz = rival.forward(k.transform.rotation_euler)
        dx, dz = tx - x, tz - z
        off = math.atan2(dx * -fz + dz * fx, dx * fx + dz * fz)
        fast = k.vehicle_state["speed"] > rival.CORNER_SPEED
        bend = abs(off) > 0.35 and fast
        k.vehicle_edit(throttle=0.0 if bend else 1.0, brake=0.6 if bend else 0.0,
                       steer=max(-1.0, min(1.0, off * rival.STEER)))

    def after(ctx):
        f = ctx.time.frame
        if f > 240:  # the rival is away; the kart follows
            drive_kart(ctx)
        if f % 30 == 0:
            for name in ("rival", "kart"):
                e = ctx.scene[name.capitalize()]
                seen[name].append((e.transform.position, e.vehicle_state, dict(e.attributes.items())))

    # 40 s at 60 fps.
    at.run_scene(LEVEL, headless=True, max_frames=2400, update=after, fixed_delta=1 / 60)
    for name in ("rival", "kart"):
        for (x, y, z), state, _ in seen[name][4:]:
            assert abs(x) < 23 and abs(z) < 15, f"{name} stays inside the wall: {(x, z)}"
            assert 0.2 < y < 1.0, f"{name} rides on its wheels: {y}"
    # The rival laps on its own, quickly, its wheels on the road.
    _, state, attrs = seen["rival"][-1]
    assert attrs["laps"] >= 4, attrs
    assert max(s["speed"] for _, s, _ in seen["rival"]) > 14.0
    assert sum(s["gnd"] for _, s, _ in seen["rival"]) == len(seen["rival"])
    assert len(state["wheels"]) == 4
    # The kart sat still on the grid until it set off; laps.py counts and times its laps.
    _, state, _ = seen["kart"][3]
    assert abs(state["speed"]) < 0.1 and state["ctl"]
    _, state, attrs = seen["kart"][-1]
    assert not state["ctl"], "driving it from a script took it over"
    assert attrs["laps"] >= 2 and 5.0 < attrs["best"] < 12.0, attrs
