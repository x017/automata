#!/usr/bin/env python3
"""Follows a tutorial page step by step, the way a reader would, and fails
where the page and the engine disagree.

    python scripts/check_tutorial.py [--oberon PATH] [PAGE ...]

The default page is docs/wiki/tutorials/first-game.md. Steps are HTML
comments in the Markdown, so they don't show on the page or the site:

    <!-- check: new -->            the next ``sh`` block's `oberon new NAME`
                                   (made with --no-venv: the Python on the
                                   PATH, which has the engine, runs it)
    <!-- check: write PATH -->     the next code block is the whole file
    <!-- check: insert PATH before TEXT -->
                                   the next code block goes in before the
                                   file's last line that is TEXT
    <!-- check: replace PATH OLD NEW -->
                                   OLD, found exactly once, becomes NEW
    <!-- check: run -->            it plays: `oberon run --headless`
                                   (run_scene, what exported games run)
                                   and `oberon bench` (Oberon's Play)
    <!-- check: run fails -->      `oberon run --headless` fails, and every
                                   line of the next ``text`` block is in
                                   what it printed, in order
    <!-- check: test -->           `oberon test` passes
    <!-- check: same-as DIR -->    the project's files match DIR's (the
                                   finished example), so neither drifts

Arguments are split like a shell's, so quote ones with spaces. Headings
that end in "(N min)" must add up to the minutes the title promises.
"""

from __future__ import annotations

import argparse
import filecmp
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_PAGE = ROOT / "docs" / "wiki" / "tutorials" / "first-game.md"
FRAMES = 120
DIRECTIVE = re.compile(r"^<!--\s*check:\s*(.*?)\s*-->\s*$")
FENCE = re.compile(r"^```(\w*)\s*$")
MINUTES = re.compile(r"^#{2,3} .*\((\d+) min\)\s*$")
TITLE_MINUTES = re.compile(r"(\d+) minutes")
NEEDS_BLOCK = {"new", "write", "insert"}
NOT_COMPARED = {"README.md", "pyproject.toml", "pyrightconfig.json", ".gitignore"}


class Failed(Exception):
    pass


def parse(page: Path) -> list[tuple[int, list[str], str | None]]:
    """The page's steps: (line number, directive words, its code block)."""
    lines = page.read_text(encoding="utf-8").splitlines()
    steps: list[tuple[int, list[str], str | None]] = []
    pending: tuple[int, list[str]] | None = None
    i = 0
    while i < len(lines):
        m = DIRECTIVE.match(lines[i].strip())
        if m:
            if pending is not None:
                raise Failed(f"{page.name}:{pending[0]}: `{' '.join(pending[1])}` has no code block")
            words = shlex.split(m.group(1))
            if words[0] in NEEDS_BLOCK or words[:2] == ["run", "fails"]:
                pending = (i + 1, words)
            else:
                steps.append((i + 1, words, None))
            i += 1
            continue
        if FENCE.match(lines[i]) and lines[i].strip() != "```":
            body = []
            i += 1
            while i < len(lines) and lines[i].strip() != "```":
                body.append(lines[i])
                i += 1
            if pending is not None:
                steps.append((pending[0], pending[1], "\n".join(body) + "\n"))
                pending = None
        i += 1
    if pending is not None:
        raise Failed(f"{page.name}:{pending[0]}: `{' '.join(pending[1])}` has no code block")
    return steps


def check_minutes(page: Path) -> str:
    text = page.read_text(encoding="utf-8")
    title = text.splitlines()[0]
    parts = [int(m.group(1)) for line in text.splitlines() if (m := MINUTES.match(line))]
    promised = TITLE_MINUTES.search(title)
    if promised is None:
        return f"{len(parts)} timed sections"
    if sum(parts) > int(promised.group(1)):
        raise Failed(f"{page.name}: the sections take {sum(parts)} min, the title promises "
                     f"{promised.group(1)}")
    return f"sections add up to {sum(parts)} of the promised {promised.group(1)} minutes"


class Reader:
    """Does what the page says, in a scratch folder."""

    def __init__(self, page: Path, oberon: str, work: Path) -> None:
        self.page = page
        self.oberon = oberon
        self.work = work
        self.project: Path | None = None
        self.touched: set[str] = set()

    def where(self, line: int) -> str:
        return f"{self.page.relative_to(ROOT) if self.page.is_relative_to(ROOT) else self.page}:{line}"

    def oberon_cmd(self, *args: str, timeout: int = 600) -> subprocess.CompletedProcess:
        assert self.project is not None
        return subprocess.run([self.oberon, *args], cwd=self.project, capture_output=True,
                              text=True, timeout=timeout)

    def file(self, rel: str) -> Path:
        if self.project is None:
            raise Failed("a file step before `check: new`")
        self.touched.add(rel)
        path = self.project / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        return path

    def step(self, line: int, words: list[str], block: str | None) -> str:
        what, args = words[0], words[1:]
        if what == "new":
            m = re.search(r"^oberon new ([\w-]+)\s*$", block or "", re.M)
            if m is None:
                raise Failed(f"{self.where(line)}: no `oberon new NAME` in the block")
            made = subprocess.run([self.oberon, "new", m.group(1), "--no-venv"], cwd=self.work,
                                  capture_output=True, text=True, timeout=120)
            if made.returncode != 0:
                raise Failed(f"{self.where(line)}: oberon new failed\n{made.stdout}{made.stderr}")
            self.project = self.work / m.group(1)
            return f"made {m.group(1)}/"
        if what == "write":
            self.file(args[0]).write_text(block or "", encoding="utf-8")
            return f"wrote {args[0]}"
        if what == "insert":
            path, marker = self.file(args[0]), args[2]
            lines = path.read_text(encoding="utf-8").splitlines(keepends=True)
            at = max((i for i, l in enumerate(lines) if l.rstrip("\n") == marker), default=None)
            if at is None:
                raise Failed(f"{self.where(line)}: {args[0]} has no line {marker!r}")
            lines[at:at] = [block or ""]
            path.write_text("".join(lines), encoding="utf-8")
            return f"added to {args[0]}"
        if what == "replace":
            path, old, new = self.file(args[0]), args[1], args[2]
            text = path.read_text(encoding="utf-8")
            if text.count(old) != 1:
                raise Failed(f"{self.where(line)}: {args[0]} has {old!r} {text.count(old)} times, "
                             f"not once")
            path.write_text(text.replace(old, new), encoding="utf-8")
            return f"changed {args[0]}"
        if what == "run" and not args:
            ran = self.oberon_cmd("run", "--headless", "--frames", str(FRAMES))
            if ran.returncode != 0 or f"ran {FRAMES} frames" not in ran.stdout:
                raise Failed(f"{self.where(line)}: `oberon run` failed\n{ran.stdout}{ran.stderr}")
            bench = self.oberon_cmd("bench", "level.ron", "--frames", "60", "--warmup", "5")
            if bench.returncode != 0:
                raise Failed(f"{self.where(line)}: Play (`oberon bench`) failed\n{bench.stderr}")
            return "plays in run_scene and in Play"
        if what == "run" and args == ["fails"]:
            ran = self.oberon_cmd("run", "--headless", "--frames", str(FRAMES))
            if ran.returncode == 0:
                raise Failed(f"{self.where(line)}: `oberon run` was meant to fail, and didn't")
            said = (ran.stdout + ran.stderr).splitlines()
            at = 0
            for want in (l.strip() for l in (block or "").splitlines() if l.strip()):
                found = next((i for i in range(at, len(said)) if said[i].strip() == want), None)
                if found is None:
                    raise Failed(f"{self.where(line)}: the page shows {want!r}, but `oberon run` "
                                 f"printed:\n" + "\n".join(said))
                at = found + 1
            return "fails the way the page shows"
        if what == "test":
            ran = self.oberon_cmd("test", "-q", "-p", "no:cacheprovider")
            if ran.returncode != 0:
                raise Failed(f"{self.where(line)}: `oberon test` failed\n{ran.stdout}{ran.stderr}")
            return ran.stdout.strip().splitlines()[-1] if ran.stdout.strip() else "tests pass"
        if what == "same-as":
            return self.same_as(line, ROOT / args[0])
        raise Failed(f"{self.where(line)}: unknown step {' '.join(words)!r}")

    def same_as(self, line: int, finished: Path) -> str:
        assert self.project is not None
        if not finished.is_dir():
            raise Failed(f"{self.where(line)}: {finished} isn't a folder")
        theirs = {p.relative_to(finished).as_posix() for p in finished.rglob("*")
                  if p.is_file() and "__pycache__" not in p.parts}
        missing = sorted(self.touched - theirs)
        if missing:
            raise Failed(f"{self.where(line)}: {finished.relative_to(ROOT)} lacks {missing}")
        differ = []
        for rel in sorted(theirs - NOT_COMPARED):
            ours = self.project / rel
            if not ours.is_file():
                continue  # the example's own extras (its main.py, more tests)
            if not filecmp.cmp(ours, finished / rel, shallow=False):
                differ.append(rel)
        if differ:
            raise Failed(f"{self.where(line)}: these differ from {finished.relative_to(ROOT)}: "
                         f"{differ} (update the example, or the page)")
        return f"matches {finished.relative_to(ROOT)}"


def find_oberon(given: str | None) -> str:
    if given:
        # The steps run inside the new project, so a relative path is
        # taken from here, not from there.
        return str(Path(given).resolve()) if os.sep in given else given
    built = ROOT / "target" / "release" / "oberon"
    if built.is_file():
        return str(built)
    found = shutil.which("oberon")
    if found is None:
        sys.exit("check_tutorial: no oberon; build it or pass --oberon PATH")
    return found


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("pages", nargs="*", type=Path, default=[DEFAULT_PAGE])
    parser.add_argument("--oberon", help="the oberon executable (default: target/release/oberon)")
    parser.add_argument("--keep", type=Path, help="work in this folder and leave it there")
    args = parser.parse_args()
    oberon = find_oberon(args.oberon)
    failed = False
    for page in args.pages:
        page = page.resolve()
        work = args.keep or Path(tempfile.mkdtemp(prefix="tutorial-"))
        work.mkdir(parents=True, exist_ok=True)
        print(f"{page.name}:")
        try:
            print(f"  {check_minutes(page)}")
            reader = Reader(page, oberon, work)
            steps = parse(page)
            if not steps:
                raise Failed(f"{page.name} has no `<!-- check: ... -->` steps")
            for line, words, block in steps:
                started = time.monotonic()
                said = reader.step(line, words, block)
                print(f"  line {line:>4}  {' '.join(words)[:40]:<40}  {said} "
                      f"({time.monotonic() - started:.1f} s)")
            print(f"  ok: {len(steps)} steps")
        except (Failed, OSError, subprocess.SubprocessError) as e:
            print(f"FAILED: {e}", file=sys.stderr)
            if os.environ.get("GITHUB_ACTIONS"):
                # An annotation, so the reason shows on the run's page.
                text = str(e)[-3000:].replace("%", "%25").replace("\r", "").replace("\n", "%0A")
                print(f"::error file={page.relative_to(ROOT)},title=Tutorial check::{text}",
                      flush=True)
            failed = True
        finally:
            if args.keep is None:
                shutil.rmtree(work, ignore_errors=True)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
