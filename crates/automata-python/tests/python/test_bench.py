"""The performance baseline's moving parts (``examples/bench``): fixed
frame deltas, the frame-stats hook in ``run_scene``, and the bench scenes
themselves running under it."""

import json
import math
import os
import sys

import pytest

import automata as at

ROOT = os.path.join(os.path.dirname(__file__), "..", "..", "..", "..")
BENCH = os.path.join(ROOT, "examples", "bench")


def test_fixed_delta_advances_every_frame_by_the_same_amount():
    game = at.Game(headless=True, fixed_delta=0.25)
    seen = []
    game.run(lambda ctx: seen.append((ctx.time.delta, ctx.time.elapsed)), max_frames=4)
    assert [round(d, 6) for d, _ in seen] == [0.25] * 4
    assert math.isclose(seen[-1][1], 1.0, abs_tol=1e-6)
    with pytest.raises(ValueError):
        at.Game(headless=True, fixed_delta=0.0)


def test_the_bench_scenes_run_and_record_frame_stats(tmp_path, monkeypatch):
    sys.path.insert(0, BENCH)
    try:
        import build_scenes
    finally:
        sys.path.remove(BENCH)
    written = build_scenes.write(str(tmp_path), kinds=("scripts", "physics", "level"), sizes=(20,))
    assert [(k, n) for k, n, _ in written] == [("scripts", 20), ("physics", 20), ("level", 20)]
    for kind, _, folder in written:
        stats = tmp_path / f"{kind}.json"
        monkeypatch.setenv("AUTOMATA_FRAME_STATS", str(stats))
        monkeypatch.setenv("AUTOMATA_FRAME_STATS_WARMUP", "2")
        heights = []

        def watch(ctx):
            unit = ctx.scene["Unit 0"]
            heights.append((unit.attributes["height"], unit.transform.position))

        frames = at.run_scene(
            os.path.join(folder, "bench.ron"),
            headless=True,
            max_frames=13,
            fixed_delta=1 / 60,
            update=watch,
        )
        assert frames == 13
        data = json.loads(stats.read_text())
        assert data["runner"] == "run_scene"
        assert len(data["frame_ms"]) == len(data["script_ms"]) == 10
        assert all(f >= s > 0 for f, s in zip(data["frame_ms"], data["script_ms"]))
        # The ray hit the ground, and the entity moved.
        height, position = heights[-1]
        assert 0.0 < height < 1.0
        assert position != heights[0][1]


def test_the_streaming_bench_flies_over_every_cell(tmp_path, monkeypatch):
    sys.path.insert(0, BENCH)
    try:
        import stream
    finally:
        sys.path.remove(BENCH)
    flying, standing = stream.build(str(tmp_path / "w"), side=3, cell=32.0, props=4, speed=60.0)
    frames, most, cells = stream.fly(flying, 3, warmup=2)
    assert cells == {(x, z) for x in range(3) for z in range(3)}, "every cell came in"
    assert 0 < most <= 9
    s = stream.summary(frames)
    assert s["frames"] == len(frames) > 0 and s["median"] <= s["p99"] <= s["worst"]
    frames, _, cells = stream.fly(standing, 3, warmup=2, max_frames=20)
    assert 15 <= len(frames) <= 18 and (0, 0) in cells
