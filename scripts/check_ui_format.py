#!/usr/bin/env python3
"""Checks the universal UI format end to end (CI runs this).

1. ``docs/ui-format/automata-ui-1.schema.json`` is a valid JSON Schema
   (draft 2020-12).
2. Every ``.ui.json`` in the repository passes it: the examples, the
   fixtures and the spec's example.
3. With ``--oberon``, every ``.ui.ron`` written as JSON by
   ``oberon ui convert --out -`` passes it too, and converting that JSON
   back gives the same document (``oberon ui check`` is clean for all of
   them).

Needs the ``jsonschema`` package (``pip install jsonschema``).

    python scripts/check_ui_format.py --oberon target/release/oberon
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCHEMA = ROOT / "docs" / "ui-format" / "automata-ui-1.schema.json"
WHERE = ["examples", "docs/ui-format", "crates/oberon/tests/fixtures"]


def documents(suffix: str) -> list[Path]:
    out: list[Path] = []
    for folder in WHERE:
        out.extend(p for p in (ROOT / folder).rglob(f"*{suffix}") if p.is_file())
    return sorted(out)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--oberon", help="an oberon binary, to check the .ui.ron files too")
    args = parser.parse_args()
    try:
        import jsonschema
    except ImportError:
        print("check_ui_format: needs jsonschema (pip install jsonschema)", file=sys.stderr)
        return 2

    schema = json.loads(SCHEMA.read_text(encoding="utf-8"))
    jsonschema.Draft202012Validator.check_schema(schema)
    validator = jsonschema.Draft202012Validator(schema)
    failures = 0

    def validate(label: str, value: object) -> None:
        nonlocal failures
        errors = sorted(validator.iter_errors(value), key=lambda e: list(e.absolute_path))
        if errors:
            failures += 1
            print(f"FAIL {label}")
            for e in errors[:10]:
                where = "/".join(str(p) for p in e.absolute_path) or "(top)"
                print(f"     {where}: {e.message}")
        else:
            print(f"ok   {label}")

    # The schema has to refuse what it should, not only pass everything.
    for bad, why in [
        ({"nodes": [{"kind": "Blob"}]}, "an unknown kind"),
        ({"version": 2}, "a newer version"),
        ({"nodes": [{"kind": "Label", "colour": [1, 0, 0, 1]}]}, "a misspelt field"),
        ({"extensions": {"studio": {}}}, "an extension key without x-"),
        ({"nodes": [{"kind": "Label", "color": [1, 0, 0]}]}, "a colour with 3 parts"),
    ]:
        if validator.is_valid(bad):
            failures += 1
            print(f"FAIL the schema lets through {why}: {json.dumps(bad)}")

    for path in documents(".ui.json"):
        validate(str(path.relative_to(ROOT)), json.loads(path.read_text(encoding="utf-8")))

    if args.oberon:
        oberon = str(Path(args.oberon).resolve())
        rons = documents(".ui.ron")
        with tempfile.TemporaryDirectory() as tmp:
            for path in rons:
                rel = str(path.relative_to(ROOT))
                text = subprocess.run(
                    [oberon, "ui", "convert", str(path), "--to", "json", "--out", "-"],
                    check=True, capture_output=True, text=True,
                ).stdout
                validate(f"{rel} (as JSON)", json.loads(text))
                # Back again: the RON from the JSON is the RON from the file.
                as_json = Path(tmp) / (path.name[: -len(".ui.ron")] + ".ui.json")
                as_json.write_text(text, encoding="utf-8")
                back = subprocess.run(
                    [oberon, "ui", "convert", str(as_json), "--to", "ron", "--out", "-"],
                    check=True, capture_output=True, text=True,
                ).stdout
                again = subprocess.run(
                    [oberon, "ui", "convert", str(path), "--to", "ron", "--out", "-"],
                    check=True, capture_output=True, text=True,
                ).stdout
                if back != again:
                    failures += 1
                    print(f"FAIL {rel}: RON -> JSON -> RON changed the document")
        check = subprocess.run(
            # Not the fixtures: they hold both spellings of one document
            # on purpose (and a blank image for the layout test).
            [oberon, "ui", "check", str(ROOT / "examples"), str(ROOT / "docs/ui-format"), "--json"],
            capture_output=True, text=True,
        )
        report = json.loads(check.stdout)
        noisy = [f for f in report["files"] if f["problems"]]
        for f in noisy:
            failures += 1
            print(f"FAIL oberon ui check {f['file']}:")
            for p in f["problems"]:
                print(f"     {p['severity']}: {p['at']}: {p['message']}")
        if not report["ok"] or check.returncode != 0:
            failures += 1
            print(f"FAIL oberon ui check exited {check.returncode}")
        if not noisy:
            print(f"ok   oberon ui check: {len(report['files'])} documents, no problems")

    print("UI format: all good" if not failures else f"UI format: {failures} problem(s)")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
