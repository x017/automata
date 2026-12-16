"""Headless runs that tools can read: scripted input, pictures and a report.

``oberon run SCENE --headless --frames N --input moves.json --report out.json
--screenshot out.png`` calls :func:`run_report`, and so can tests::

    from automata.headless import run_report

    report = run_report("level.ron", frames=120,
                        input=[{"frame": 1, "hold": "d", "frames": 60}])
    assert report["ok"]
    player = report["entities"]["Player"]
    assert player["position"][0] > 2.0

The input is a list of events (or ``{"events": [...]}``), each with the
``frame`` it happens on (1 is the first) and one of:

- ``"down": KEY`` / ``"up": KEY`` — a key or mouse button goes down or up.
  Keys are spelled as scripts spell them (``"w"``, ``"space"``,
  ``"arrow_left"``); mouse buttons as ``"mouse_left"``, ``"mouse_right"``.
- ``"tap": KEY`` — down on ``frame``, up on the next.
- ``"hold": KEY, "frames": N`` — down on ``frame``, up ``N`` frames later.
- ``"move": [X, Y]`` — the cursor moves there (pixels from the top left).
- ``"screenshot": PATH`` — save that frame as a PNG.

The report (``PROTOCOL`` 1) is a JSON object::

    {"protocol": 1, "ok": true, "scene": "level.ron", "frames": 120,
     "frames_asked": 120, "seconds": 2.0, "ended": "frames",
     "error": null,
     "log": [{"stream": "stdout", "level": "info", "text": "..."}],
     "entities": {"Player": {"position": [x, y, z], "rotation": [...],
                             "scale": [...], "visible": true,
                             "script": "scripts/player.py",
                             "attributes": {"health": 3}}, ...},
     "entities_frame": 120,
     "screenshots": [{"frame": 120, "path": "out.png", "ok": true}]}

``ended`` is ``"frames"`` (ran them all), ``"quit"`` (the game quit first)
or ``"error"`` (a script raised: ``error`` has its ``type``, ``message``,
the ``file`` and ``line`` in the project, the ``frame``, the
``traceback`` and a ``hint`` in plain words, or null). Pictures need a
GPU; without one each screenshot has
``"ok": false`` and an ``error`` saying so, and the run still counts.
Entities are as of ``entities_frame``: the last frame, or the last good
frame before an error.
"""

from __future__ import annotations

import io
import json
import os
import sys
import tempfile
import time
import traceback
from typing import Any, Iterable, Optional, Union

PROTOCOL = 1
"""The version of the report's shape (and of ``--json`` outputs)."""

_MAX_LOG_LINES = 2000
_SNAPSHOT_EVERY = 30

InputEvents = Union[str, "os.PathLike[str]", list, dict, None]


class InputError(ValueError):
    """A scripted input file or event that doesn't make sense."""


def load_input(source: InputEvents) -> tuple[list[tuple[int, str, str, float, float]],
                                             list[tuple[int, str]]]:
    """Reads scripted input (a JSON file's path, or the parsed events) into
    the engine's ``(frame, kind, what, x, y)`` events and ``(frame, path)``
    screenshots. Raises :class:`InputError` saying what's wrong."""
    if source is None:
        return [], []
    base = ""
    if isinstance(source, (str, os.PathLike)):
        path = os.fspath(source)
        try:
            with open(path, encoding="utf-8") as f:
                source = json.load(f)
        except OSError as e:
            raise InputError(f"cannot read {path}: {e.strerror or e}") from None
        except json.JSONDecodeError as e:
            raise InputError(f"{path} isn't JSON: {e}") from None
        base = os.path.dirname(os.path.abspath(path))
    events = source.get("events") if isinstance(source, dict) else source
    if not isinstance(events, list):
        raise InputError('the input must be a list of events, or {"events": [...]}')
    inputs: list[tuple[int, str, str, float, float]] = []
    shots: list[tuple[int, str]] = []
    for n, event in enumerate(events, 1):
        where = f"input event {n}"
        if not isinstance(event, dict):
            raise InputError(f"{where} must be an object like {{\"frame\": 1, \"tap\": \"space\"}}")
        frame = event.get("frame")
        if isinstance(frame, bool) or not isinstance(frame, int) or frame < 1:
            raise InputError(f"{where} needs a \"frame\": a whole number from 1")
        actions = [k for k in ("down", "up", "tap", "hold", "move", "screenshot") if k in event]
        if len(actions) != 1:
            raise InputError(f"{where} needs exactly one of down, up, tap, hold, move or screenshot")
        kind = actions[0]
        value = event[kind]
        if kind == "move":
            if (not isinstance(value, list) or len(value) != 2
                    or not all(isinstance(v, (int, float)) for v in value)):
                raise InputError(f"{where}: \"move\" takes [x, y]")
            inputs.append((frame, "move", "", float(value[0]), float(value[1])))
            continue
        if not isinstance(value, str) or not value:
            raise InputError(f"{where}: \"{kind}\" takes a name")
        if kind == "screenshot":
            shots.append((frame, value if os.path.isabs(value) or not base
                          else os.path.join(base, value)))
        elif kind in ("down", "up"):
            inputs.append((frame, kind, value, 0.0, 0.0))
        else:
            length = 1 if kind == "tap" else event.get("frames")
            if isinstance(length, bool) or not isinstance(length, int) or length < 1:
                raise InputError(f"{where}: \"hold\" needs \"frames\": how many to hold it for")
            inputs.append((frame, "down", value, 0.0, 0.0))
            inputs.append((frame + length, "up", value, 0.0, 0.0))
    return inputs, shots


def _plain(value: Any) -> Any:
    """A JSON-friendly copy of an attribute value."""
    if isinstance(value, (bool, int, str)) or value is None:
        return value
    if isinstance(value, float):
        return round(value, 6) if value == value and abs(value) != float("inf") else str(value)
    if isinstance(value, (tuple, list)):
        return [_plain(v) for v in value]
    if isinstance(value, dict):
        return {str(k): _plain(v) for k, v in value.items()}
    return str(value)


def snapshot(scene: Iterable[Any]) -> dict[str, dict[str, Any]]:
    """Every named entity in a live ``ctx.scene``: transform, visibility,
    script and attributes (unnamed ones as ``"#<id>"``)."""
    out: dict[str, dict[str, Any]] = {}
    for e in scene:
        info: dict[str, Any] = {"id": e.id}
        t = e.transform
        if t is not None:
            info["position"] = _plain(tuple(t.position))
            info["rotation"] = _plain(tuple(t.rotation_euler))
            info["scale"] = _plain(tuple(t.scale))
        info["visible"] = bool(e.visible)
        if e.script:
            info["script"] = e.script
        attrs = e.attributes
        if len(attrs):
            info["attributes"] = {k: _plain(attrs[k]) for k in attrs.keys()}
        name = e.name or f"#{e.id}"
        if name in out:
            name = f"{name}#{e.id}"
        out[name] = info
    return out


def _error_info(exc: BaseException, base: str, frame: int) -> dict[str, Any]:
    """What a tool needs to fix a script error: where in the project."""
    tb = traceback.extract_tb(exc.__traceback__)
    file = line = None
    package = os.path.dirname(os.path.abspath(__file__))
    for entry in reversed(tb):
        path = os.path.abspath(entry.filename)
        if path.startswith(base + os.sep) and not path.startswith(package):
            file, line = os.path.relpath(path, base), entry.lineno
            break
    script = getattr(exc, "automata_error", None)
    script = script if isinstance(script, dict) else {}
    return {
        "type": type(exc).__name__,
        "message": str(exc),
        "file": file,
        "line": line,
        "frame": frame,
        "traceback": "".join(traceback.format_exception(type(exc), exc, exc.__traceback__)),
        "hint": script.get("hint"),
    }


_LEVELS = {"TRACE": "debug", "DEBUG": "debug", "INFO": "info", "WARN": "warning",
           "ERROR": "error"}


def _level(text: str, stream: str) -> str:
    """The level of a log line: the engine's own say so (``... WARN ...``);
    other lines are ``info`` on stdout and ``warning`` on stderr."""
    words = text.split(maxsplit=2)
    if len(words) >= 2 and words[1] in _LEVELS:
        return _LEVELS[words[1]]
    if text.startswith("automata: "):
        return "warning"
    return "info" if stream == "stdout" else "warning"


class _Capture:
    """Copies everything written to stdout and stderr, Python's and the
    engine's alike (file descriptors 1 and 2), into the report's log, and
    passes it on when the run ends."""

    def __init__(self, echo: Optional[str]) -> None:
        self.files: list[tuple[str, int, Any, int]] = []
        self.streams: list[tuple[str, Any]] = []
        self.echo = echo

    def __enter__(self) -> "_Capture":
        for name, fd in (("stdout", 1), ("stderr", 2)):
            stream = getattr(sys, name)
            try:
                stream.flush()
                saved = os.dup(fd)
            except (OSError, ValueError):
                continue
            tmp = tempfile.TemporaryFile(mode="w+b")
            os.dup2(tmp.fileno(), fd)
            self.files.append((name, fd, tmp, saved))
            # Python's own stream too, wherever it pointed (pytest swaps it).
            self.streams.append((name, stream))
            setattr(sys, name, io.TextIOWrapper(open(tmp.fileno(), "wb", closefd=False),
                                                encoding="utf-8", errors="replace",
                                                line_buffering=True))
        return self

    def __exit__(self, *_exc: Any) -> None:
        self.lines: list[dict[str, str]] = []
        for name, stream in self.streams:
            try:
                getattr(sys, name).flush()
            except (OSError, ValueError):
                pass
            setattr(sys, name, stream)
        for name, fd, tmp, saved in self.files:
            os.dup2(saved, fd)
            os.close(saved)
            tmp.seek(0)
            data = tmp.read()
            tmp.close()
            if data and self.echo is not None:
                # Where it was going: Python's stream (pytest's, say).
                target = sys.stderr if self.echo == "stderr" else getattr(sys, name)
                try:
                    target.write(data.decode("utf-8", "replace"))
                    target.flush()
                except (OSError, ValueError):
                    pass
            for text in data.decode("utf-8", "replace").splitlines():
                if text.strip():
                    self.lines.append({"stream": name, "level": _level(text, name), "text": text})


def run_report(
    scene: str,
    *,
    frames: int,
    input: InputEvents = None,
    report: Optional[str] = None,
    screenshot: Optional[str] = None,
    size: tuple[int, int] = (1280, 720),
    capture_log: bool = True,
    echo: Optional[str] = "same",
    **run_options: Any,
) -> dict[str, Any]:
    """Runs ``scene`` headless for ``frames`` frames (1/60 s each) with its
    scripts, pressing the scripted ``input`` (see the module docs) and
    saving ``screenshot`` (a PNG of the last frame) plus any screenshots in
    the input, then returns the report and writes it to ``report`` as JSON.

    Script errors don't raise: they end the run and land in the report's
    ``error`` (``ok`` is then false). Bad input raises :class:`InputError`
    before anything runs. ``capture_log`` copies stdout and stderr into the
    report's ``log``, then passes it on to where it was going (``echo``
    ``"same"``), all to stderr (``"stderr"``: keeps stdout for JSON) or
    nowhere (``None``). Other options go to ``run_scene``.
    """
    from .scripting import run_scene

    if frames < 1:
        raise InputError("frames must be at least 1")
    inputs, shots = load_input(input)
    if screenshot:
        shots.append((frames, screenshot))
    base = os.path.abspath(run_options.get("base_dir") or os.path.dirname(os.path.abspath(scene)))
    state: dict[str, Any] = {"frame": 0, "entities": {}, "entities_frame": 0, "game": None}

    def before(game: Any) -> None:
        state["game"] = game
        try:
            game.headless_script(input=inputs, screenshots=shots, size=size)
        except ValueError as exc:  # a misspelt key: the input file is wrong
            state["bad_input"] = InputError(str(exc))
            raise

    def after(ctx: Any) -> None:
        frame = ctx.time.frame
        state["frame"] = frame
        if frame == frames or frame % _SNAPSHOT_EVERY == 0 or frame == 1:
            state["entities"] = snapshot(ctx.scene)
            state["entities_frame"] = frame

    run_options.setdefault("fixed_delta", 1 / 60)
    error = None
    started = time.perf_counter()
    capture = _Capture(echo) if capture_log else None
    try:
        if capture is not None:
            capture.__enter__()
        try:
            run_scene(scene, max_frames=frames, update=after, before_run=before,
                      headless=True, **run_options)
        except Exception as exc:  # noqa: BLE001 - reported, not raised
            error = _error_info(exc, base, state["frame"] + 1)
    finally:
        if capture is not None:
            capture.__exit__(None, None, None)
    if "bad_input" in state:
        raise state["bad_input"]
    seconds = time.perf_counter() - started
    game = state["game"]
    captures = list(game.captures) if game is not None else []
    if game is None and shots:  # failed before running (a bad scene file)
        captures = [(f, p, "the run didn't start") for f, p in sorted(shots)]
    ran = state["frame"]
    out: dict[str, Any] = {
        "protocol": PROTOCOL,
        "ok": error is None,
        "scene": scene,
        "frames": ran,
        "frames_asked": frames,
        "seconds": round(seconds, 3),
        "ended": "error" if error else ("frames" if ran >= frames else "quit"),
        "error": error,
        "log": capture.lines[-_MAX_LOG_LINES:] if capture is not None else [],
        "log_truncated": capture is not None and len(capture.lines) > _MAX_LOG_LINES,
        "entities": state["entities"],
        "entities_frame": state["entities_frame"],
        "screenshots": [
            {"frame": f, "path": os.fspath(p), "ok": e is None, **({"error": e} if e else {})}
            for f, p, e in captures
        ],
    }
    if report:
        folder = os.path.dirname(os.path.abspath(report))
        os.makedirs(folder, exist_ok=True)
        with open(report, "w", encoding="utf-8") as f:
            json.dump(out, f, indent=2)
            f.write("\n")
    return out


def summary(report: dict[str, Any]) -> str:
    """A few lines for people: how the run went."""
    lines = [f"{report['scene']}: {report['frames']}/{report['frames_asked']} frames, "
             f"ended by {report['ended']}"]
    err = report.get("error")
    if err:
        where = f" ({err['file']}:{err['line']})" if err.get("file") else ""
        lines.append(f"  error on frame {err['frame']}: {err['type']}: {err['message']}{where}")
        if err.get("hint"):
            lines.append(f"  hint: {err['hint']}")
    for s in report["screenshots"]:
        lines.append(f"  screenshot {s['path']}" + ("" if s["ok"] else f": {s['error']}"))
    lines.append(f"  {len(report['entities'])} entities as of frame {report['entities_frame']}")
    return "\n".join(lines)
