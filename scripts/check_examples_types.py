#!/usr/bin/env python3
"""Type-check every example against the generated ``_core.pyi`` stubs.

The examples are what people copy; if they don't type-check against the
stub, the autocomplete surface is a lie. Runs ``basedpyright`` with the
package on ``extraPaths`` (no install needed):

    python3 scripts/check_examples_types.py            # examples/python,
                                                       # every game's scripts/,
                                                       # examples/extensions/
    python3 scripts/check_examples_types.py --all      # tests and tooling too
    python3 scripts/check_examples_types.py PATH ...   # a subset

Exits non-zero on any error. basedpyright lives in the dev bundle
(``scripts/bundle_oberon.py`` ships it) or ``pip install basedpyright``.
"""

from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PACKAGE = ROOT / "crates" / "automata-python" / "python"
EXAMPLES = ROOT / "examples"


def find_binary() -> str | None:
    for name in ("basedpyright", "pyright"):
        found = shutil.which(name)
        if found:
            return found
    venv = Path(sys.executable)
    for candidate in (venv.parent / name,):
        if candidate.exists():
            return str(candidate)
    return None


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("paths", nargs="*", type=Path,
                    help="files/dirs to check")
    ap.add_argument("--all", action="store_true",
                    help="check all of examples/ (tests, tooling too)")
    args = ap.parse_args(argv)

    binary = find_binary()
    if not binary:
        sys.stderr.write(
            "basedpyright not found: pip install basedpyright "
            "(or use scripts/bundle_oberon.py)\n")
        return 2

    # The default scope is the code written against the stubs: the
    # Python-API examples, the Play-mode scripts and the editor
    # extensions. Tests and build tooling (mocks, asset generators)
    # are checked with --all.
    if args.paths:
        targets = [p.resolve() for p in args.paths]
    elif args.all:
        targets = [EXAMPLES.resolve()]
    else:
        targets = [EXAMPLES.resolve() / "python"]
        targets += sorted(p.parent.resolve()
                          for p in EXAMPLES.glob("oberon/*/scripts/*.py"))
        targets += [EXAMPLES.resolve() / "extensions"]
    missing = [p for p in targets if not p.exists()]
    if missing:
        sys.stderr.write(f"no such path: {missing[0]}\n")
        return 2

    config = {
        "typeCheckingMode": "standard",
        "extraPaths": [str(PACKAGE), str(EXAMPLES / "python")],
        "include": [str(p) for p in targets],
        "exclude": ["**/node_modules", "**/__pycache__", "**/build",
                    "**/dist", "**/.git"],
        "reportMissingTypeStubs": False,
        "reportMissingModuleSource": False,
    }
    with tempfile.TemporaryDirectory(prefix="automata-pyright-") as tmp:
        cfg = Path(tmp) / "pyrightconfig.json"
        cfg.write_text(json.dumps(config, indent=2), encoding="utf-8")
        proc = subprocess.run([binary, "--project", str(cfg)],
                              cwd=ROOT, capture_output=True, text=True)
    sys.stdout.write(proc.stdout)
    sys.stderr.write(proc.stderr)
    return proc.returncode


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
