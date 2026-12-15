#!/usr/bin/env python3
"""A quick speed check for CI: the bench scenes (``examples/bench``) under
``run_scene`` (what exported games run) and, when an Oberon binary is
given, Play mode, with generous limits that only a real slowdown breaks.

    python scripts/check_speed.py [--oberon target/release/oberon]

It checks three things, each with plenty of room for a slow or busy
machine:

* **Budgets**: the median frame at 1,000 entities, per scene, stays under
  a fixed number of milliseconds (several times what a laptop takes).
* **Play keeps up**: Play's median frame is at most ``PLAY_RATIO`` times
  ``run_scene``'s on the same scene. Both run on the same machine, so this
  holds on fast and slow ones alike; it's what catches the bridge between
  Oberon and the scripts getting slower.
* **Scaling**: going from 100 to 1,000 entities costs at most
  ``SCALING`` times as much (linear would be 10; fixed costs make it less).
  Something that grows with the square of the entity count fails this.

A failed check is measured once more before it counts (CI machines have
noisy neighbours). Prints a Markdown table, also to
``$GITHUB_STEP_SUMMARY`` when set, and exits 1 when a check fails.
"""

import argparse
import os
import statistics
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BENCH = os.path.join(ROOT, "examples", "bench")
sys.path.insert(0, BENCH)

import build_scenes  # noqa: E402
import run as bench  # noqa: E402

KINDS = ("scripts", "physics", "level")
SIZES = (100, 1000)
# Median frame budgets at 1,000 entities (ms), about three times what a
# 2.6 GHz two-thread cloud machine measures (docs/wiki/guides/performance.md).
BUDGET = {
    "run_scene": {"scripts": 50.0, "physics": 100.0, "level": 30.0},
    "oberon": {"scripts": 80.0, "physics": 180.0, "level": 45.0},
}
PLAY_RATIO = 2.5
SCALING = 15.0


class Options:
    frames = 90
    warmup = 20
    seconds = 20.0


def measure(runner, scene, work, oberon):
    """The median frame time (ms) of ``scene`` under ``runner``."""
    out = os.path.join(work, "stats.json")
    if os.path.exists(out):
        os.remove(out)
    if runner == "oberon":
        bench.binary = lambda name: oberon
        bench.run_oberon(scene, out, Options)
    else:
        bench.run_run_scene(scene, out, Options)
    return statistics.median(bench.read_stats(out)["frame_ms"])


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    default = bench.binary("oberon")
    parser.add_argument(
        "--oberon",
        default=default if os.path.exists(default) else None,
        help="an Oberon binary for Play mode (default: target/release/oberon, if built)",
    )
    opts = parser.parse_args()
    runners = ["run_scene"] + (["oberon"] if opts.oberon else [])

    with tempfile.TemporaryDirectory(prefix="automata-speed-") as work:
        scenes = {
            (kind, size): os.path.join(folder, "bench.ron")
            for kind, size, folder in build_scenes.write(
                os.path.join(work, "scenes"), kinds=KINDS, sizes=SIZES
            )
        }
        times = {}

        def take(runner, kind, size):
            key = (runner, kind, size)
            bench.log(f"== {kind}-{size} · {runner}")
            ms = measure(runner, scenes[(kind, size)], work, opts.oberon)
            times[key] = min(ms, times.get(key, ms))
            bench.log(f"   {ms:.2f} ms median")
            return times[key]

        for kind in KINDS:
            for size in SIZES:
                for runner in runners:
                    take(runner, kind, size)

        def checks():
            out = []
            for kind in KINDS:
                for runner in runners:
                    ms = times[(runner, kind, 1000)]
                    limit = BUDGET[runner][kind]
                    out.append((f"{kind}-1000 {runner} under {limit:.0f} ms", ms <= limit,
                                f"{ms:.2f} ms", [(runner, kind, 1000)]))
                rs = times[("run_scene", kind, 1000)]
                if "oberon" in runners:
                    ratio = times[("oberon", kind, 1000)] / rs
                    out.append((f"{kind}-1000 Play within {PLAY_RATIO}× run_scene",
                                ratio <= PLAY_RATIO, f"{ratio:.2f}×",
                                [("oberon", kind, 1000), ("run_scene", kind, 1000)]))
                growth = rs / times[("run_scene", kind, 100)]
                out.append((f"{kind} 100 → 1,000 under {SCALING:.0f}×", growth <= SCALING,
                            f"{growth:.2f}×", [("run_scene", kind, 100), ("run_scene", kind, 1000)]))
            return out

        # Measure what failed once more, keeping each run's better time.
        for _, ok, _, keys in checks():
            if not ok:
                for key in keys:
                    take(*key)
        results = checks()

    lines = ["| Scene | Entities | " + " | ".join(runners) + " |",
             "|---|---:|" + "---:|" * len(runners)]
    for kind in KINDS:
        for size in SIZES:
            cells = " | ".join(f"{times[(r, kind, size)]:.2f} ms" for r in runners)
            lines.append(f"| {kind} | {size:,} | {cells} |")
    lines += ["", "| Check | Result | |", "|---|---|---|"]
    for name, ok, value, _ in results:
        lines.append(f"| {name} | {value} | {'ok' if ok else '**FAIL**'} |")
    info = bench.machine()
    lines += ["", f"Median frame, headless. {info['cpu']} ({info['cores']} threads), "
                  f"{info['os']}, Python {info['python']}."]
    text = "\n".join(lines)
    print(text)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as f:
            f.write("## Speed check\n\n" + text + "\n")
    failed = [name for name, ok, _, _ in results if not ok]
    if failed:
        print("\nSlower than allowed: " + "; ".join(failed), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
