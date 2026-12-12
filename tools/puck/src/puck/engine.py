"""Running the engine's `oberon` command line and reading its JSON.

Puck never imports the engine: everything goes through `oberon`'s
machine-readable commands (`--version --json`, `run --json`, `test --json`,
`export --json`, `export check --json`, `schema`, `scene`). Their JSON
carries a ``protocol`` number; Puck works with the ones in
:data:`SUPPORTED_PROTOCOLS` and refuses others with a clear message.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Sequence

#: The engine tool protocols this Puck understands.
SUPPORTED_PROTOCOLS = (1,)

#: How long a command may run before Puck gives up (seconds).
DEFAULT_TIMEOUT = 300.0


class EngineError(Exception):
    """The engine couldn't be found, refused, or answered something unreadable."""


@dataclass
class Output:
    """What a command printed."""

    code: int
    stdout: str
    stderr: str

    def tail(self, lines: int = 20) -> str:
        """The last lines of stderr (or stdout), for error messages."""
        text = (self.stderr or self.stdout).strip().splitlines()
        return "\n".join(text[-lines:])


def find_oberon(explicit: str | None = None) -> str | None:
    """The `oberon` executable: `explicit`, `$PUCK_OBERON`, then the PATH."""
    for candidate in (explicit, os.environ.get("PUCK_OBERON")):
        if candidate:
            path = shutil.which(candidate) or candidate
            return path if Path(path).exists() else None
    return shutil.which("oberon")


class Engine:
    """The `oberon` command line, checked once for a protocol Puck supports."""

    def __init__(self, oberon: str | None = None, *, timeout: float = DEFAULT_TIMEOUT) -> None:
        self.requested = oberon
        self.command = find_oberon(oberon)
        self.timeout = timeout
        self._version: dict[str, Any] | None = None

    # --- low level -----------------------------------------------------------

    def _need_command(self) -> str:
        if self.command is None:
            where = self.requested or os.environ.get("PUCK_OBERON")
            raise EngineError(
                (f"can't find the oberon program at {where}" if where else "can't find `oberon` on the PATH")
                + ". Install Oberon (the AUTOMATA editor), or point Puck at it with"
                " --oberon PATH or the PUCK_OBERON environment variable."
            )
        return self.command

    def run(
        self,
        args: Sequence[str],
        *,
        cwd: Path | None = None,
        stdin: str | None = None,
        timeout: float | None = None,
        env: dict[str, str] | None = None,
    ) -> Output:
        """Runs `oberon ARGS` and returns what it printed."""
        command = [self._need_command(), *args]
        full_env = {**os.environ, **(env or {})}
        try:
            done = subprocess.run(
                command,
                cwd=cwd,
                input=stdin,
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                timeout=timeout or self.timeout,
                env=full_env,
                check=False,
            )
        except subprocess.TimeoutExpired as e:
            raise EngineError(f"`oberon {' '.join(args)}` took longer than {e.timeout:.0f} s") from e
        except OSError as e:
            raise EngineError(f"can't run {command[0]}: {e}") from e
        return Output(done.returncode, done.stdout, done.stderr)

    def run_json(self, args: Sequence[str], **kwargs: Any) -> dict[str, Any]:
        """Runs a `--json` command (after checking the protocol) and parses its answer.

        A non-zero exit is fine when the command still answered in JSON (a
        failing test, a script error): the answer says what went wrong.
        """
        self.version()
        out = self.run(args, **kwargs)
        return parse_answer(out, args)

    # --- the handshake -------------------------------------------------------

    def version(self) -> dict[str, Any]:
        """`oberon --version --json`, checked for a supported protocol (cached)."""
        if self._version is None:
            out = self.run(["--version", "--json"], timeout=60)
            answer = parse_answer(out, ["--version", "--json"])
            protocol = answer.get("protocol")
            if protocol not in SUPPORTED_PROTOCOLS:
                supported = ", ".join(str(p) for p in SUPPORTED_PROTOCOLS)
                raise EngineError(
                    f"{self.command} speaks tool protocol {protocol}, and this Puck understands"
                    f" {supported}. Update "
                    + ("Puck (pip install -U puck-mcp)" if isinstance(protocol, int) and protocol > max(SUPPORTED_PROTOCOLS) else "Oberon")
                    + " so they match."
                )
            self._version = answer
        return self._version


def parse_answer(out: Output, args: Sequence[str]) -> dict[str, Any]:
    """The JSON object a command printed on stdout."""
    text = out.stdout.strip()
    if not text:
        raise EngineError(
            f"`oberon {' '.join(args)}` printed nothing (exit {out.code})" + (f":\n{out.tail()}" if out.tail() else "")
        )
    try:
        value = json.loads(text)
    except json.JSONDecodeError:
        # Some commands print a line or two before the JSON; take the last object.
        start = text.rfind("\n{")
        try:
            value = json.loads(text[start + 1 :]) if start >= 0 else None
        except json.JSONDecodeError:
            value = None
        if value is None:
            raise EngineError(
                f"`oberon {' '.join(args)}` didn't answer in JSON (exit {out.code}):\n{out.tail()}"
            ) from None
    if not isinstance(value, dict):
        raise EngineError(f"`oberon {' '.join(args)}` answered {type(value).__name__}, not an object")
    return value
