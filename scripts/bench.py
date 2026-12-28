#!/usr/bin/env python3
"""Per-subsystem benchmarks, and the checked-in baseline they are compared to.

    python scripts/bench.py measure                  # the numbers, as a table
    python scripts/bench.py compare                  # measure, compare, exit 1 on a regression
    python scripts/bench.py record                   # rewrite benchmarks/baseline.json

Each metric is measured in its own process, so what it reports is that
subsystem's own cost and not the previous run's leftovers:

| Metric | What it is |
|---|---|
| ``calibration`` | a fixed pure-Python loop, in ms: how fast this machine is |
| ``memory.peak_frame`` | peak memory (MB) of a 1,000-entity frame loop |
| ``frame.<kind>.<n>`` | median frame (ms) of a bench scene at ``n`` entities |
| ``frame.example.<name>`` | median frame (ms) of four real examples |
| ``startup.import`` | ``import automata``, wall clock, including the interpreter |
| ``startup.first_frame`` | process start to one simulated frame of a scene |

The scenes come from ``examples/bench/build_scenes.py`` (the same ones the
speed check plays); the examples are Coin Run, the FPS, Lagoon and the
Platformer, which CI already runs headless.

**The baseline** (``benchmarks/baseline.json``) holds every metric as
measured on one machine, plus that machine's calibration. ``compare``
measures again and divides the machine-speed difference out of the
timings, then fails when one is more than ``--tolerance`` (10%) slower —
with a floor of half a millisecond (or 5 MB) so that a 2 ms metric isn't
watched to the last microsecond. A suspected regression is measured once
more before it counts, because CI machines have busy neighbours.

The 10% is where the calibration models the metric; ``CLASSES`` widens it
where it can't (physics is Rust, a level is mostly still crates, start-up
is the loader's work), and the wiki's Performance guide has the table with
the numbers behind each one.

The calibration loop is pure Python and the metrics are not (physics is
Rust, scripts are not), so the division is an approximation: the baseline
is recorded on the kind of machine CI uses, and the tolerance is 10%
rather than 2% for that reason. A metric that comes out well *faster*
than the baseline is reported as ``faster`` and wants ``record``, not a
failure.

Run it with the Python that has ``automata`` installed (``pip install
automata-engine``, or a wheel from CI). Nothing is built here: build the
engine first if it isn't.
"""

import argparse
import datetime
import json
import os
import platform
import re
import statistics
import subprocess
import sys
import tempfile
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BENCH = os.path.join(ROOT, "examples", "bench")
BASELINE = os.path.join(ROOT, "benchmarks", "baseline.json")
sys.path.insert(0, BENCH)

KINDS = ("scripts", "physics", "level", "static")
SIZES = (100, 1000)
# The four examples CI already runs headless (they need no window and no
# input), so they double as a check that a real game still starts.
EXAMPLES = ("coin_run", "fps", "lagoon", "platformer")
PARTS = ("memory", "frames", "examples", "startup")
FRAMES = 90
WARMUP = 30
TOLERANCE = 0.10
# Below this a difference is noise, not a regression: ms for timings, MB for
# memory, which doesn't follow the machine's speed at all.
FLOOR_MS = 0.5
FLOOR_MB = 5.0
# Per class: is it divided by the calibration at all, how much slack does
# the model deserve, what counts as noise, and what is it measured in. The
# calibration is a tight Python loop, the most interpreter-bound thing there
# is, while a frame mixes that work with C and Rust: across three runner CPUs
# the same code came out 0.86 to 1.19 times the calibrated expectation for
# the scripts scenes and 0.73 to 1.19 for physics. The slack is what that
# measured spread needs. 10% stays where the numbers are machine-independent
# (memory, the module count) and for a machine you recorded yourself.
CLASSES = (
    # prefix, scaled?, slack ×, floor, unit
    # Two runners with the same calibration loop (287.1 ms and 291.3 ms)
    # measured frame.scripts.1000 at 15.9 ms and 18.3 ms on the same code:
    # the loop is memory-hot Python, the frame is Python mixed with the
    # bridge. 20% is what that spread needs.
    ("frame.scripts.", True, 2.0, FLOOR_MS, "ms"),
    ("frame.level.", True, 1.5, FLOOR_MS, "ms"),
    # The static scenes are the engine floor: Rust-bound work next to a
    # calibration loop that is pure Python. The two scales come apart
    # (measured on one runner, modelled for the rest), so the class keeps
    # half again until two machines have measured it.
    ("frame.static.", True, 5.0, FLOOR_MS, "ms"),
    ("frame.physics.", True, 3.0, FLOOR_MS, "ms"),
    ("frame.example.", True, 1.5, FLOOR_MS, "ms"),
    ("memory.", False, 1.0, FLOOR_MB, "MB"),
    ("startup.modules", False, 0.10, 3.0, "modules"),
    # Start-up measured raw, and only failing at double: interpreter start is
    # the loader's work, and two runner CPUs with the same OS and Python
    # differ by half (44 ms against 65 ms) while running the same code.
    ("startup.", False, 10.0, 1.0, "ms"),
)
DEFAULT_CLASS = (True, 1.0, FLOOR_MS, "ms")


def kind(name):
    """``(scaled?, slack ×, floor, unit)`` for a metric."""
    for prefix, scaled, slack, floor, unit in CLASSES:
        if name.startswith(prefix):
            return scaled, slack, floor, unit
    return DEFAULT_CLASS


# The calibration loop is small enough to run on every measure and big
# enough that a slow start doesn't set it: four million iterations, seven
# times, keeping the fastest (a busy machine only ever adds time).
CALIBRATION_LOOPS = 4_000_000
CALIBRATION_ROUNDS = 7


def log(*parts):
    print(*parts, file=sys.stderr, flush=True)


def python():
    return sys.executable


def machine():
    import run as bench  # examples/bench/run.py: the same machine description

    return bench.machine()


def calibrate(rounds=CALIBRATION_ROUNDS, loops=CALIBRATION_LOOPS):
    """Milliseconds for a fixed loop of pure Python: this machine's speed."""
    best = None
    for _ in range(rounds):
        started = time.perf_counter()
        total = 0
        for i in range(loops):
            total += (i * i) % 7
        ms = (time.perf_counter() - started) * 1000.0
        best = ms if best is None else min(best, ms)
    return best


def child(cmd, cwd=None, env=None):
    """Runs ``cmd``, quietly, and gives back what it printed."""
    done = subprocess.run(cmd, cwd=cwd or ROOT, env=env, capture_output=True, text=True)
    if done.returncode != 0:
        tail = (done.stdout + done.stderr).strip().splitlines()[-15:]
        raise SystemExit(f"failed ({done.returncode}): {' '.join(cmd)}\n" + "\n".join(tail))
    return done


def stats_env(path, warmup=WARMUP):
    env = dict(os.environ)
    env["AUTOMATA_FRAME_STATS"] = path
    env["AUTOMATA_FRAME_STATS_WARMUP"] = str(warmup)
    env["AUTOMATA_FRAME_STATS_SECONDS"] = "20"
    return env


def frame_median(scene, work, cwd=None, frames=FRAMES, warmup=WARMUP):
    """The median frame time (ms) of ``scene`` under ``run_scene``."""
    out = os.path.join(work, "stats.json")
    if os.path.exists(out):
        os.remove(out)
    # One tick more than warm-up plus frames: a frame is timed at the next.
    code = (
        "import automata as at, sys; "
        f"at.run_scene(sys.argv[1], headless=True, max_frames={frames + warmup + 1}, "
        "fixed_delta=1 / 60)"
    )
    child([python(), "-c", code, scene], cwd=cwd, env=stats_env(out, warmup))
    with open(out, encoding="utf-8") as f:
        frames_ms = json.load(f)["frame_ms"]
    if not frames_ms:
        raise SystemExit(f"{scene}: no frames were measured")
    return statistics.median(frames_ms)


def peak_mb():
    """Peak memory (MB) of the children this process has run so far."""
    try:
        import resource
    except ImportError:  # Windows has no resource module
        return None
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    # Linux reports KiB, macOS bytes: one division, or two.
    mb = usage.ru_maxrss / 1024.0
    if platform.system() == "Darwin":
        mb /= 1024.0
    return mb


def wall_ms(cmd, rounds=5):
    """The best wall clock (ms) of ``rounds`` runs of ``cmd``."""
    best = None
    for _ in range(rounds):
        started = time.perf_counter()
        child(cmd)
        ms = (time.perf_counter() - started) * 1000.0
        best = ms if best is None else min(best, ms)
    return best


def example_scene(name):
    """The folder and start scene of ``examples/oberon/<name>``."""
    folder = os.path.join(ROOT, "examples", "oberon", name)
    scene = "level.ron"
    config = os.path.join(folder, "build.ron")
    if os.path.exists(config):
        with open(config, encoding="utf-8") as f:
            found = re.search(r'start_scene:\s*Some\("([^"]+)"\)', f.read())
        if found:
            scene = found.group(1)
    path = os.path.join(folder, scene)
    if not os.path.exists(path):
        raise SystemExit(f"{name}: no {scene} in {folder}")
    return folder, path


def todo(work, parts):
    """``[(name, measure)]``, in the order they run.

    Memory comes first: ``RUSAGE_CHILDREN`` is the biggest child so far, so
    the first child this process spawns is the only one it can be read for
    exactly.
    """
    import build_scenes

    built = {
        (kind, size): folder
        for kind, size, folder in build_scenes.write(
            os.path.join(work, "scenes"), kinds=KINDS, sizes=SIZES
        )
    }

    def scene(kind, size):
        return os.path.join(built[(kind, size)], "bench.ron")

    found = []
    if "memory" in parts:

        def take_memory():
            # A few frames of the heaviest bench scene: scene load and the
            # per-frame allocations, without waiting for a whole run.
            frame_median(scene("level", 1000), work, frames=10, warmup=0)
            return peak_mb()

        found.append(("memory.peak_frame", take_memory))
    if "frames" in parts:
        for kind in KINDS:
            for size in SIZES:
                found.append(
                    (
                        f"frame.{kind}.{size}",
                        lambda kind=kind, size=size: frame_median(scene(kind, size), work),
                    )
                )
    if "examples" in parts:
        for name in EXAMPLES:
            # A real game's own start scene, the way CI plays it: from the
            # repository root, with the scene's absolute path.
            _folder, path = example_scene(name)
            found.append((f"frame.example.{name}", lambda path=path: frame_median(path, work)))
    if "startup" in parts:
        found.append(("startup.import", lambda: wall_ms([python(), "-c", "import automata"])))
        # Modules loaded by `import automata`: exact, and the same on every
        # machine, so a heavy new import is caught however fast the runner is.
        loaded = (
            "import sys; import automata; print(len(sys.modules))"
        )
        found.append(
            (
                "startup.modules",
                lambda: float(child([python(), "-c", loaded]).stdout.strip().splitlines()[-1]),
            )
        )
        first = (
            "import automata as at; "
            f"at.run_scene({scene('level', 100)!r}, headless=True, max_frames=1, "
            "fixed_delta=1 / 60)"
        )
        found.append(("startup.first_frame", lambda: wall_ms([python(), "-c", first], rounds=3)))
    return found


def collect(parts, names=None):
    """Measures every metric in ``parts`` (or just ``names``) and returns them."""
    with tempfile.TemporaryDirectory(prefix="automata-bench-") as work:
        runs = todo(work, parts)
        if names is not None:
            runs = [(name, measure) for name, measure in runs if name in names]
        metrics = {}
        for name, measure in runs:
            log(f"== {name}")
            value = measure()
            if value is None:
                log("   (not on this platform)")
                continue
            metrics[name] = value
            log(f"   {value:.2f}")
    return metrics


def take(parts, calibration=None):
    """A whole run: the calibration, the metrics, and the machine."""
    if calibration is None:
        calibration = calibrate()
        log(f"calibration: {calibration:.2f} ms")
    return {
        "format": "automata-bench",
        "version": 1,
        "date": datetime.date.today().isoformat(),
        "machine": machine(),
        "calibration_ms": calibration,
        "calibration_loops": CALIBRATION_LOOPS,
        "calibration_rounds": CALIBRATION_ROUNDS,
        "parts": list(parts),
        "metrics": collect(parts),
    }


def is_memory(name):
    return name.startswith("memory.")


def number(name, value):
    """``value`` with the unit its class is measured in."""
    unit = kind(name)[3]
    if unit == "MB":
        return f"{value:.1f} MB"
    if unit == "modules":
        return f"{value:.0f} modules"
    return f"{value:.2f} ms"


def comparable(baseline):
    """Whether the baseline's calibration is this build's calibration."""
    loops = baseline.get("calibration_loops", CALIBRATION_LOOPS)
    if loops != CALIBRATION_LOOPS:
        print(
            f"The baseline's calibration ran {loops:,} loop iterations and this one runs "
            f"{CALIBRATION_LOOPS:,}, so its numbers can't be scaled to this machine. "
            "Record a new baseline with `python scripts/bench.py record`.",
            file=sys.stderr,
        )
        return False
    return True


def compare(baseline, measured, tolerance=TOLERANCE):
    """``[(name, expected, actual, ratio, verdict)]``, machine divided out."""
    base_cal = baseline.get("calibration_ms") or 0.0
    factor = measured["calibration_ms"] / base_cal if base_cal else 1.0
    rows = []
    for name, base in baseline["metrics"].items():
        scaled, times, floor, _ = kind(name)
        expected = base * factor if scaled else base
        actual = measured["metrics"].get(name)
        if actual is None:
            rows.append((name, expected, None, None, "missing"))
            continue
        ratio = actual / expected if expected > 0 else 1.0
        allowed = tolerance * times
        slower = ratio > 1 + allowed and actual - expected > floor
        faster = ratio < 1 - allowed and expected - actual > floor
        verdict = "fail" if slower else "faster" if faster else "ok"
        rows.append((name, expected, actual, ratio, verdict))
    for name in measured["metrics"]:
        if name not in baseline["metrics"]:
            rows.append((name, None, measured["metrics"][name], None, "new"))
    return rows, factor


def describe(run):
    """The line under a table: what was measured, where, when."""
    info = run["machine"]
    parts = run.get("parts")
    what = f" Parts: {', '.join(parts)}." if parts else ""
    return (
        f"Measured {run['date']} on {info['cpu']} ({info['cores']} threads), {info['os']}, "
        f"Python {info['python']}. Headless, median of {FRAMES} frames after {WARMUP} "
        f"warm-up frames.{what}"
    )


def plain_table(run):
    lines = ["| Metric | Value |", "|---|---:|"]
    for name, value in run["metrics"].items():
        lines.append(f"| `{name}` | {number(name, value)} |")
    lines += ["", f"Calibration: {run['calibration_ms']:.2f} ms.", describe(run)]
    return "\n".join(lines)


def compared_table(rows, factor, baseline, measured):
    lines = ["| Metric | Baseline, this machine | Measured | Ratio | |", "|---|---:|---:|---:|---|"]
    for name, expected, actual, ratio, verdict in rows:
        if actual is None:
            lines.append(f"| `{name}` | {number(name, expected)} | — | — | **missing** |")
            continue
        mark = {"fail": "**FAIL**", "faster": "faster", "ok": "ok", "new": "new"}[verdict]
        seen = number(name, actual)
        want = "—" if expected is None else number(name, expected)
        ratio_text = f"{ratio:.2f}×" if ratio is not None else "—"
        lines.append(f"| `{name}` | {want} | {seen} | {ratio_text} | {mark} |")
    lines += [
        "",
        describe(measured),
        f"Baseline: {baseline['date']}, {baseline['machine']['cpu']} "
        f"({baseline['machine']['cores']} threads), {baseline['machine']['os']}, "
        f"Python {baseline['machine']['python']}; this machine's calibration is "
        f"{factor:.2f}× the baseline's.",
    ]
    return "\n".join(lines)


def escape(text):
    """A workflow command's payload: %, CR and LF are all it needs."""
    return text.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")


def publish(text, title, run=None):
    print(text)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as f:
            f.write(f"## {title}\n\n{text}\n")
    # On GitHub the run itself goes out as one annotation: a step only gets a
    # handful, and the log and the artifact are both unreachable from a
    # sandbox, while the API serves annotations. One line of JSON is enough
    # to rebuild a baseline from a run.
    if run is not None and os.environ.get("GITHUB_ACTIONS") == "true":
        one_line = json.dumps(run, sort_keys=True, separators=(",", ":"))
        print(f"::notice title=bench::{escape(one_line)}")


def write_json(path, data):
    folder = os.path.dirname(os.path.abspath(path))
    os.makedirs(folder, exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        json.dump(data, f, indent=1, sort_keys=True)
        f.write("\n")
    log(f"wrote {path}")


def read_json(path):
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def parts_of(text):
    parts = [p.strip() for p in text.split(",") if p.strip()]
    for part in parts:
        if part not in PARTS:
            raise SystemExit(f"unknown part {part!r} (choose from {', '.join(PARTS)})")
    return parts


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="what", required=True)

    def add_common(one):
        one.add_argument(
            "--parts", default=",".join(PARTS), help=f"what to measure: {', '.join(PARTS)}"
        )
        one.add_argument("--out", help="also write this run's numbers to this JSON file")

    measure = sub.add_parser("measure", help="measure and print the numbers")
    add_common(measure)

    record = sub.add_parser("record", help="measure and write the baseline")
    add_common(record)
    record.add_argument("--baseline", default=BASELINE, help="where to write it")

    check = sub.add_parser("compare", help="measure and compare with the baseline")
    add_common(check)
    check.add_argument("--baseline", default=BASELINE)
    check.add_argument("--measured", help="compare this JSON file instead of measuring now")
    check.add_argument(
        "--tolerance",
        type=float,
        default=float(os.environ.get("BENCH_TOLERANCE", TOLERANCE)),
        help="how much slower than the baseline is a regression (default 10%%)",
    )
    opts = parser.parse_args()
    parts = parts_of(opts.parts)
    baseline_path = getattr(opts, "baseline", BASELINE)

    if opts.what == "measure":
        run = take(parts)
        if opts.out:
            write_json(opts.out, run)
        publish(plain_table(run), "Benchmarks", run)
        return 0

    if opts.what == "record":
        run = take(parts)
        write_json(baseline_path, run)
        if opts.out:
            write_json(opts.out, run)
        publish(plain_table(run), "Benchmarks (recorded as the baseline)", run)
        return 0

    if opts.measured:
        measured = read_json(opts.measured)
        baseline = read_json(baseline_path)
        if not comparable(baseline):
            return 0
        rows, factor = compare(baseline, measured, opts.tolerance)
    elif not os.path.exists(baseline_path):
        run = take(parts)
        if opts.out:
            write_json(opts.out, run)
        publish(plain_table(run), "Benchmarks (no baseline yet)", run)
        print(
            f"\nNo baseline at {os.path.relpath(baseline_path, ROOT)}: measured and printed "
            "it instead. Record one with `python scripts/bench.py record`.",
            file=sys.stderr,
        )
        return 0
    else:
        baseline = read_json(baseline_path)
        if not comparable(baseline):
            return 0
        measured = take(parts)
        rows, factor = compare(baseline, measured, opts.tolerance)
        suspects = [row[0] for row in rows if row[4] == "fail"]
        if suspects:
            # Busy neighbours: measure the suspects again, and the machine
            # with them, keeping the better of the two runs.
            log(f"re-measuring {', '.join(suspects)}")
            measured["calibration_ms"] = min(measured["calibration_ms"], calibrate())
            for name, value in collect(parts, suspects).items():
                if value < measured["metrics"][name]:
                    measured["metrics"][name] = value
            rows, factor = compare(baseline, measured, opts.tolerance)
        if opts.out:
            write_json(opts.out, measured)

    publish(compared_table(rows, factor, baseline, measured), "Benchmarks", measured)
    failed = [name for name, _, _, _, verdict in rows if verdict in ("fail", "missing")]
    if failed:
        print("\nSlower than the baseline: " + "; ".join(failed), file=sys.stderr)
        print("If the change is wanted, record it: python scripts/bench.py record", file=sys.stderr)
        return 1
    if any(verdict == "faster" for _, _, _, _, verdict in rows):
        print(
            "\nFaster than the baseline: record it (python scripts/bench.py record) so the "
            "next change is measured against this run.",
            file=sys.stderr,
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
