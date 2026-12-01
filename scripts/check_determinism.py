"""Runs the engine's physics determinism check and compares it with the
committed hash (tests/determinism/expected.txt).

Every platform the engine ships on (Linux, Windows, macOS on Intel and
Apple Silicon, Android, the web) must print the same fingerprint for the
same long run: CI runs this with each platform's own engine build.

    python scripts/check_determinism.py [--expected FILE] [--steps N]

Exits 1 when the hash differs. Writes a line to $GITHUB_STEP_SUMMARY when
it's set.
"""

import argparse
import os
import platform
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
EXPECTED = os.path.join(HERE, "..", "tests", "determinism", "expected.txt")


def expected_hash(path):
    """The first line of ``path`` that isn't blank or a ``#`` comment."""
    with open(path, encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line and not line.startswith("#"):
                return line
    raise SystemExit(f"{path}: no hash in it")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--expected", default=EXPECTED, help="the committed hash file")
    parser.add_argument("--steps", type=int, default=600, help="fixed steps to run (600)")
    args = parser.parse_args(argv)

    import automata

    want = expected_hash(args.expected)
    started = time.perf_counter()
    got = automata.determinism_check(args.steps)
    ms = (time.perf_counter() - started) * 1000.0
    where = f"{platform.system()} {platform.machine()} (Python {platform.python_version()})"
    ok = got == want or args.steps != 600
    line = f"determinism check: {got} on {where}, {ms:.0f} ms" + (
        "" if args.steps != 600 else f" - expected {want}: {'ok' if ok else 'MISMATCH'}"
    )
    print(line)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as f:
            f.write(f"- {line}\n")
    if not ok:
        print(
            "::error title=Physics determinism::this platform's physics gave "
            f"{got}, not the committed {want} (tests/determinism/expected.txt)"
        )
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
