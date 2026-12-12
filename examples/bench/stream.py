#!/usr/bin/env python3
"""Times world streaming: a camera flying fast across a big streamed world.

    python examples/bench/stream.py                   # 12 x 12 cells of 128 m, 60 m/s
    python examples/bench/stream.py --quick           # 6 x 6 cells, for a quick look
    python examples/bench/stream.py --side 16 --speed 120 --props 400

Writes ``scenes/stream-N/``: a world file, one cell scene per cell (a
65 x 65 terrain shaped across cell edges, ``--props`` solid boxes of all
sizes, a few big buildings), their baked far stand-ins, and ``main.ron``,
where a camera flies a lawnmower path over every row of cells at
``--speed`` metres a second with a World Streamer loading cells around
it. It runs headless and unpaced with ``automata.run_scene`` (fixed 1/60 s
frames), so each frame costs what scripts, physics and streaming take,
and prints the frame times: median, 99th percentile, worst, and how many
frames took over twice the median ("hitches"). The baseline is the same
world with the camera standing still in its first cell (the cells around
it loaded, nothing streaming) for as many frames. Steady means the flight's
99th percentile stays near the standing median: cells are read on a
background thread, and placing a cell's entities is spread over frames
(``spawn_budget_ms``, 2 ms).
Run it with the Python that has ``automata`` installed.
"""

import argparse
import json
import math
import os
import platform
import random
import shutil
import statistics
import sys
import tempfile

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))

FLY = """
SPEED = {speed}
ROWS = {rows}
CELL = {cell}
HEIGHT = 40.0


def start(entity, ctx):
    entity.state["leg"] = 0
    entity.state["x"] = 8.0


def update(entity, ctx):
    # A lawnmower path: along row 0, across, back along row 1, ...
    leg = entity.state["leg"]
    if leg >= ROWS:
        return
    x = entity.state["x"]
    step = SPEED * ctx.time.delta * (1 if leg % 2 == 0 else -1)
    x += step
    end = ROWS * CELL - 8.0
    if x > end or x < 8.0:
        x = min(max(x, 8.0), end)
        entity.state["leg"] = leg + 1
    entity.state["x"] = x
    z = (leg + 0.5) * CELL
    entity.transform.position = (x, HEIGHT, z)
    entity.attributes["leg"] = entity.state["leg"]
"""


def height(x, z):
    """The ground's height anywhere: the same on both sides of a cell edge."""
    return 6.0 * math.sin(x * 0.013) * math.cos(z * 0.017) + 2.0 * math.sin(x * 0.07 + z * 0.05)


def build(folder, side=12, cell=128.0, props=200, speed=60.0, seed=7):
    """Writes the world and its main scene (``main.ron``, flying at
    ``speed``) into ``folder``, and ``stand.ron`` (the camera standing
    still); returns their paths."""
    if os.path.isdir(folder):
        shutil.rmtree(folder)
    os.makedirs(folder)
    rng = random.Random(seed)
    main = at.Scene()
    flyer = at.Entity("Flyer").add(at.Transform(position=(8.0, 40.0, cell * 0.5)))
    flyer.add(at.Camera3D())
    flyer.script = "fly.py"
    main.add(flyer)
    main.add(at.Entity("Sun").add(at.DirectionalLight(direction=(-0.4, -0.8, 0.3))))
    for name, s in (("fly.py", speed), ("stand.py", 0.0)):
        with open(os.path.join(folder, name), "w") as f:
            f.write(FLY.format(speed=s, rows=side, cell=cell))
    world = at.WorldFile(cell_size=cell, cells=[(x, z) for z in range(side) for x in range(side)])
    world.save(os.path.join(folder, "world.world.ron"))
    os.makedirs(os.path.join(folder, "world"), exist_ok=True)
    for (cx, cz) in world.cells:
        scene = at.Scene()
        mid = world.cell_centre((cx, cz))
        ox, oz = cx * cell, cz * cell
        res = 65
        step = cell / (res - 1)
        terrain = at.Terrain(size=cell, resolution=res).shape(
            # The terrain's own coordinates are centred on the entity.
            lambda u, v, ox=ox, oz=oz: height(ox + cell / 2 + u, oz + cell / 2 + v))
        del step
        scene.add(at.Entity(f"Ground {cx},{cz}").add(at.Transform(position=mid)).add(terrain))
        for i in range(props):
            x, z = ox + rng.uniform(2, cell - 2), oz + rng.uniform(2, cell - 2)
            size = rng.choice((0.5, 0.8, 1.2, 2.0))
            box = at.Entity(f"Rock {i}").add(
                at.Transform(position=(x, height(x, z) + size / 2, z)))
            box.add(at.MeshRenderer.cube(size=size, color=(0.45, 0.42, 0.4, 1.0)))
            box.add(at.Collider3D.cuboid(size, size, size))
            scene.add(box)
        for i in range(3):
            x, z = ox + rng.uniform(16, cell - 16), oz + rng.uniform(16, cell - 16)
            w, h = rng.uniform(8, 16), rng.uniform(10, 30)
            house = at.Entity(f"Building {i}").add(
                at.Transform(position=(x, height(x, z) + h / 2, z), scale=(w, h, w)))
            house.add(at.MeshRenderer.cube(size=1.0, color=(0.7, 0.66, 0.6, 1.0)))
            house.add(at.Collider3D.cuboid(1.0, 1.0, 1.0))
            scene.add(house)
        scene.save(os.path.join(folder, world.cell_scene("world.world.ron", (cx, cz))))
    report = at.bake_world(os.path.join(folder, "world.world.ron"))
    if report["problems"]:
        raise SystemExit("baking failed: " + "; ".join(report["problems"]))
    main.add(at.Entity("World").add(at.WorldStreamer("world.world.ron", focus="Flyer")))
    main.save(os.path.join(folder, "main.ron"))
    flyer.script = "stand.py"
    main.save(os.path.join(folder, "stand.ron"))
    return os.path.join(folder, "main.ron"), os.path.join(folder, "stand.ron")


def fly(level, side, warmup=30, max_frames=200_000):
    """Flies the path (or stands for ``max_frames``); returns (frame times
    in ms, the most cells loaded at once, every cell that came in)."""
    stats = tempfile.mktemp(suffix=".json")
    os.environ["AUTOMATA_FRAME_STATS"] = stats
    os.environ["AUTOMATA_FRAME_STATS_WARMUP"] = str(warmup)
    seen = {"most": 0, "cells": set(), "done": False}

    def watch(ctx):
        w = ctx.world
        seen["most"] = max(seen["most"], len(w.loaded))
        seen["cells"].update(w.loaded)
        if ctx.scene["Flyer"].attributes.get("leg", 0) >= side:
            seen["done"] = True
            ctx.quit()

    at.set_asset_root(os.path.dirname(level))
    try:
        at.run_scene(level, headless=True, fixed_delta=1 / 60, max_frames=max_frames,
                     update=watch)
    finally:
        del os.environ["AUTOMATA_FRAME_STATS"]
        del os.environ["AUTOMATA_FRAME_STATS_WARMUP"]
    with open(stats) as f:
        frames = json.load(f)["frame_ms"]
    os.remove(stats)
    return frames, seen["most"], seen["cells"]


def summary(frames):
    ordered = sorted(frames)
    median = statistics.median(ordered)
    p99 = ordered[min(len(ordered) - 1, int(len(ordered) * 0.99))]
    return {
        "frames": len(frames),
        "median": median,
        "p99": p99,
        "worst": ordered[-1],
        "hitches": sum(1 for f in frames if f > 2 * median),
    }


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--side", type=int, default=12, help="cells a side (default 12)")
    ap.add_argument("--cell", type=float, default=128.0, help="cell size, metres")
    ap.add_argument("--props", type=int, default=200, help="boxes per cell")
    ap.add_argument("--speed", type=float, default=60.0, help="flying speed, m/s")
    ap.add_argument("--quick", action="store_true", help="6 x 6 cells")
    ap.add_argument("--out", help="also save the numbers as JSON here")
    args = ap.parse_args(argv)
    if args.quick:
        args.side = 6
    folder = os.path.join(HERE, "scenes", f"stream-{args.side}")
    print(f"building {args.side} x {args.side} cells…", file=sys.stderr)
    flying, standing = build(folder, args.side, args.cell, args.props, args.speed)
    print("flying…", file=sys.stderr)
    frames, most, cells = fly(flying, args.side)
    flown = dict(summary(frames), name="flying", most=most, cells=len(cells))
    print("standing…", file=sys.stderr)
    frames, most, cells = fly(standing, args.side, max_frames=flown["frames"] + 30)
    stood = dict(summary(frames), name="standing", most=most, cells=len(cells))
    rows = [stood, flown]
    print(f"World streaming, {args.side} x {args.side} cells of {args.cell:g} m, "
          f"{args.props} boxes a cell, flying at {args.speed:g} m/s "
          f"({platform.platform()}, Python {platform.python_version()})\n")
    print("| run | frames | median ms | p99 ms | worst ms | hitches | most cells in |")
    print("|---|---|---|---|---|---|---|")
    for r in rows:
        print(f"| {r['name']} | {r['frames']} | {r['median']:.2f} | {r['p99']:.2f} | "
              f"{r['worst']:.2f} | {r['hitches']} | {r['most']} |")
    print(f"\nEvery cell came in on the way: {flown['cells'] == args.side * args.side}")
    if args.out:
        with open(args.out, "w") as f:
            json.dump(rows, f, indent=2)
    return rows


if __name__ == "__main__":
    main()
