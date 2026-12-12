"""How to add Puck to each MCP client: ``puck-mcp --client-config CLIENT``.

It prints the snippet for that client, with this computer's paths filled in
(how to start Puck, the project folder, the ``oberon`` program when it isn't
on the PATH), and where the snippet goes.
"""

from __future__ import annotations

import json
import os
import shlex
import shutil
import sys
from pathlib import Path

#: The clients Puck has a snippet for.
CLIENTS = ("claude-code", "cursor", "vscode", "codex", "claude-desktop")


def launch_command(*, absolute: bool = False) -> list[str]:
    """How to start Puck here: ``puck-mcp`` when it's installed, else
    ``uvx puck-mcp``, else this Python with ``-m puck``. `absolute` gives
    full paths, for apps started without your shell's PATH."""
    installed = shutil.which("puck-mcp")
    if installed:
        return [installed if absolute else "puck-mcp"]
    uvx = shutil.which("uvx")
    if uvx:
        return [uvx if absolute else "uvx", "puck-mcp"]
    return [sys.executable, "-m", "puck"]


def desktop_config_file() -> str:
    """Where Claude Desktop keeps its settings on this system."""
    if sys.platform == "darwin":
        return "~/Library/Application Support/Claude/claude_desktop_config.json"
    if os.name == "nt":
        return r"%APPDATA%\Claude\claude_desktop_config.json"
    return "~/.config/Claude/claude_desktop_config.json"


def client_config(client: str, project: Path, oberon: str | None = None) -> str:
    """The setup text for `client`: where it goes and what to put there.
    `oberon` is added as ``--oberon`` (give it when the program isn't on
    the PATH)."""
    if client not in CLIENTS:
        raise ValueError(f"no setup for {client!r}; Puck knows {', '.join(CLIENTS)}")
    command = launch_command(absolute=client == "claude-desktop")
    args = [*command[1:], "--project", str(project.resolve())]
    if oberon:
        args += ["--oberon", str(Path(oberon).resolve())]
    program = command[0]
    server = {"command": program, "args": args}
    if client == "claude-code":
        return (
            "Run this in the project folder (add --scope project to share it in .mcp.json):\n\n"
            f"  claude mcp add puck -- {shlex.join([program, *args])}\n\n"
            "Then /mcp in Claude Code shows Puck and its tools.\n"
        )
    if client == "cursor":
        return (
            "Put this in .cursor/mcp.json in the project (or ~/.cursor/mcp.json for every project):\n\n"
            + json.dumps({"mcpServers": {"puck": server}}, indent=2)
            + "\n\nThen Settings → MCP shows Puck; turn it on.\n"
        )
    if client == "vscode":
        return (
            "Put this in .vscode/mcp.json in the project (or run 'MCP: Add Server'):\n\n"
            + json.dumps({"servers": {"puck": {"type": "stdio", **server}}}, indent=2)
            + "\n\nThen start it from the file's Start button, and pick its tools in Copilot Chat's agent mode.\n"
        )
    if client == "codex":
        toml_args = ", ".join(json.dumps(a) for a in args)
        return (
            "Run:\n\n"
            f"  codex mcp add puck -- {shlex.join([program, *args])}\n\n"
            "or put this in ~/.codex/config.toml:\n\n"
            f"[mcp_servers.puck]\ncommand = {json.dumps(program)}\nargs = [{toml_args}]\n"
            "startup_timeout_sec = 30\ntool_timeout_sec = 600\n\n"
            "Then /mcp in Codex shows Puck. (Headless runs and tests can take a while,\n"
            "hence the longer tool timeout.)\n"
        )
    return (
        f"Put this in {desktop_config_file()}\n"
        "(Settings → Developer → Edit Config), merged with what's there, then restart Claude Desktop:\n\n"
        + json.dumps({"mcpServers": {"puck": server}}, indent=2)
        + "\n\nClaude Desktop doesn't use your shell's PATH, so the paths are absolute.\n"
    )
