"""Puck and a running Oberon: the link client against a small fake server
(always), and the editor_* tools against a real editor without a window,
``oberon serve`` (when there's an `oberon`: on the PATH, or $PUCK_OBERON).
"""

from __future__ import annotations

import base64
import hashlib
import json
import os
import socket
import struct
import subprocess
import sys
import threading
from pathlib import Path
from typing import Any, Callable

import anyio
import pytest
from mcp import Client

from puck.core import Puck, ToolFailure
from puck.docs import Docs
from puck.engine import Engine, find_oberon
from puck.link import Editor, LinkError, LinkInfo, WebSocket, default_link_file
from puck.project import Workspace
from puck.server import build_server

DATA = Path(__file__).parent / "data"
OBERON = find_oberon()
GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"


@pytest.fixture
def config(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    """A config folder of our own, so no real editor's link.json is used."""
    folder = tmp_path / "config"
    folder.mkdir()
    monkeypatch.setenv("XDG_CONFIG_HOME", str(folder))
    monkeypatch.delenv("PUCK_LINK", raising=False)
    return folder / "oberon" / "link.json"


# --- a fake editor link --------------------------------------------------------


def _frame(opcode: int, payload: bytes, fin: bool = True) -> bytes:
    head = bytes([(0x80 if fin else 0) | opcode])
    n = len(payload)
    if n < 126:
        head += bytes([n])
    elif n < 1 << 16:
        head += bytes([126]) + struct.pack("!H", n)
    else:
        head += bytes([127]) + struct.pack("!Q", n)
    return head + payload


def _read_frame(conn: socket.socket) -> tuple[int, bytes]:
    def read(n: int) -> bytes:
        out = b""
        while len(out) < n:
            chunk = conn.recv(n - len(out))
            if not chunk:
                raise OSError("closed")
            out += chunk
        return out

    b0, b1 = read(2)
    n = b1 & 0x7F
    if n == 126:
        (n,) = struct.unpack("!H", read(2))
    elif n == 127:
        (n,) = struct.unpack("!Q", read(8))
    assert b1 & 0x80, "client frames must be masked"
    mask = read(4)
    data = bytes(b ^ mask[i % 4] for i, b in enumerate(read(n)))
    return b0 & 0x0F, data


class FakeLink:
    """A WebSocket server that answers JSON-RPC like the editor, with
    `handler(method, params)` making each result."""

    def __init__(self, handler: Callable[[str, dict[str, Any]], Any], token: str = "secret") -> None:
        self.handler = handler
        self.token = token
        self.sock = socket.socket()
        self.sock.bind(("127.0.0.1", 0))
        self.sock.listen()
        self.port = self.sock.getsockname()[1]
        self.connections = 0
        self.close_after_answer = False
        threading.Thread(target=self._serve, daemon=True).start()

    def write(self, file: Path, pid: int | None = None) -> None:
        file.parent.mkdir(parents=True, exist_ok=True)
        data = {"port": self.port, "token": self.token, "protocol": 1, "pid": pid or os.getpid()}
        file.write_text(json.dumps(data))

    def _serve(self) -> None:
        while True:
            try:
                conn, _ = self.sock.accept()
            except OSError:
                return
            threading.Thread(target=self._one, args=(conn,), daemon=True).start()

    def _one(self, conn: socket.socket) -> None:
        with conn:
            head = b""
            while b"\r\n\r\n" not in head:
                head += conn.recv(4096)
            lines = head.decode().split("\r\n")
            headers = {k.strip().lower(): v.strip() for k, _, v in (line.partition(":") for line in lines[1:] if line)}
            if headers.get("authorization") != f"Bearer {self.token}":
                body = b"wrong token for the fake link"
                conn.sendall(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: %d\r\n\r\n%s" % (len(body), body))
                return
            assert headers.get("sec-websocket-protocol") == "oberon-link.1"
            assert "origin" not in headers
            accept = base64.b64encode(hashlib.sha1((headers["sec-websocket-key"] + GUID).encode()).digest()).decode()
            conn.sendall(
                (
                    "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                    f"Sec-WebSocket-Accept: {accept}\r\nSec-WebSocket-Protocol: oberon-link.1\r\n\r\n"
                ).encode()
            )
            self.connections += 1
            while True:
                try:
                    opcode, data = _read_frame(conn)
                except OSError:
                    return
                if opcode == 0x8:
                    return
                if opcode == 0xA:
                    continue
                request = json.loads(data)
                try:
                    reply = {"jsonrpc": "2.0", "id": request["id"], "result": self.handler(request["method"], request["params"])}
                except LinkError as e:
                    reply = {"jsonrpc": "2.0", "id": request["id"], "error": {"code": e.code, "message": str(e)}}
                text = json.dumps(reply).encode()
                # A ping first, and the answer in two pieces: the client
                # must answer the one and join the other.
                half = len(text) // 2
                conn.sendall(_frame(0x9, b"hi") + _frame(0x1, text[:half], fin=False) + _frame(0x0, text[half:]))
                if self.close_after_answer:
                    conn.sendall(_frame(0x8, struct.pack("!H", 1001) + b"bye"))
                    return

    def close(self) -> None:
        self.sock.close()


def _echo(method: str, params: dict[str, Any]) -> Any:
    if method == "fail":
        raise LinkError("there's no entity called \"x\"", -32001)
    if method == "big":
        return {"data": "x" * 200_000}
    return {"method": method, "params": params}


def test_the_client_calls_a_link_and_joins_its_messages(config: Path) -> None:
    link = FakeLink(_echo)
    link.write(config)
    editor = Editor()
    assert editor.link_file == config == default_link_file()
    assert editor.call("scene.tree") == {"method": "scene.tree", "params": {}}
    assert editor.call("entity.inspect", {"id": "Crate"})["params"] == {"id": "Crate"}
    assert len(editor.call("big")["data"]) == 200_000
    with pytest.raises(LinkError) as caught:
        editor.call("fail")
    assert caught.value.code == -32001 and "no entity" in str(caught.value)
    assert link.connections == 1  # one connection for every call
    editor.close()
    link.close()


def test_the_client_reconnects_when_the_editor_restarts(config: Path) -> None:
    link = FakeLink(_echo)
    link.write(config)
    link.close_after_answer = True
    editor = Editor()
    assert editor.call("a")["method"] == "a"
    assert editor.call("b")["method"] == "b"
    assert link.connections == 2
    link.close()


def test_the_client_says_why_it_cant_connect(config: Path, tmp_path: Path) -> None:
    editor = Editor()
    with pytest.raises(LinkError, match="Settings → AI Link"):
        editor.call("hello")
    link = FakeLink(_echo)
    link.write(config)
    link.token = "another"
    with pytest.raises(LinkError, match="401 Unauthorized: wrong token"):
        editor.call("hello")
    # A link.json left behind by an editor that has quit.
    gone = subprocess.Popen([sys.executable, "-c", "pass"])
    gone.wait()
    link.write(config, pid=gone.pid)
    with pytest.raises(LinkError, match="isn't running any more"):
        LinkInfo.read(config)
    config.write_text("{not json")
    with pytest.raises(LinkError, match="isn't a link file"):
        editor.call("hello")
    link.close()
    # Nothing listens on the port.
    probe = socket.socket()
    probe.bind(("127.0.0.1", 0))
    free = probe.getsockname()[1]
    probe.close()
    with pytest.raises(LinkError, match="can't reach Oberon"):
        WebSocket.connect(free, token="secret", timeout=2)
    # $PUCK_LINK and an explicit file win.
    other = tmp_path / "other.json"
    os.environ["PUCK_LINK"] = str(other)
    try:
        assert Editor().link_file == other
        assert Editor(tmp_path / "x.json").link_file == tmp_path / "x.json"
    finally:
        del os.environ["PUCK_LINK"]


def test_puck_reports_link_errors_with_what_to_do(config: Path, tmp_path: Path) -> None:
    def handler(method: str, params: dict[str, Any]) -> Any:
        if method == "hello":
            return {"name": "oberon", "version": "9", "protocol": 1, "project": str(tmp_path / "elsewhere"),
                    "scene": None, "playing": True, "methods": [{"name": "hello", "params": "{}"}]}
        if method == "entity.delete":
            raise LinkError("the scene can't change while the game plays", -32002)
        if method == "edit.undo":
            return {"undone": params == {}}
        raise LinkError(f"no method {method}", -32601)

    link = FakeLink(handler)
    link.write(config)
    project = tmp_path / "game"
    project.mkdir()
    (project / "level.ron").write_text("(entities: [])")
    (project / "pyproject.toml").write_text("[project]\nname = 'game'\n")
    puck = Puck(Workspace.open(project), Engine(None), Docs(DATA / "docs"))
    status = puck.editor_status()
    assert status["running"] and status["calls"] == {"hello": "{}"}
    assert "another project open" in status["warning"]
    with pytest.raises(ToolFailure, match="stop the game first"):
        puck.editor_remove_entity("Crate")
    with pytest.raises(ToolFailure, match=r"call 1 \(tiles\.paint\).*older version.*call 0 was done"):
        puck.editor_calls([{"method": "edit.undo"}, {"method": "tiles.paint", "params": {}}])
    assert puck.editor_undo(3) == {"undone": 3}
    with pytest.raises(ToolFailure, match="never stops one you opened"):
        puck.stop_editor()
    link.close()


# --- a real editor ---------------------------------------------------------------

needs_oberon = pytest.mark.skipif(OBERON is None, reason="needs oberon (PATH or PUCK_OBERON)")


def _project(tmp_path: Path, template: str = "3d") -> Path:
    folder = tmp_path / "game"
    assert OBERON is not None
    subprocess.run([OBERON, "new", str(folder), "--template", template, "--no-venv"], check=True, capture_output=True)
    return folder


@needs_oberon
def test_puck_drives_an_editor_it_started(config: Path, tmp_path: Path) -> None:
    folder = _project(tmp_path)
    puck = Puck(Workspace.open(folder), Engine(OBERON), Docs(DATA / "docs"))
    try:
        assert puck.editor_status()["running"] is False
        status = puck.start_editor()
        assert status["running"] and status["started_by_puck"] and not status["window"]
        assert Path(status["project"]).resolve() == folder.resolve()
        assert "warning" not in status
        assert "scene.open" in status["calls"] and "view.picture" in status["calls"]
        assert not config.exists()  # its link.json is private, not the editor's

        names = [e["name"] for e in puck.editor_scene_tree()["entities"]]
        assert "Player" in names
        made = puck.editor_add_entity("Cube", "Crate9", [1.0, 2.0, 3.0])
        assert made["name"] == "Crate9"
        puck.editor_edit_entity("Crate9", {"transform": {"position": [4.0, 5.0, 6.0]}})
        assert puck.editor_inspect("Crate9")["data"]["transform"]["position"] == [4.0, 5.0, 6.0]
        assert puck.editor_select(["Crate9"])["selected"] == [made["id"]]

        done = puck.editor_calls([{"method": "entity.duplicate", "params": {"id": "Crate9"}}])
        assert len(done["results"]) == 1
        with pytest.raises(ToolFailure, match=r"call 1 \(entity\.inspect\).*no entity"):
            puck.editor_calls([{"method": "scene.tree"}, {"method": "entity.inspect", "params": {"id": "Nope"}}])
        assert puck.editor_undo() == {"undone": 1}  # the duplicate
        assert puck.editor_undo(redo=True) == {"redone": 1}
        assert puck.editor_undo() == {"undone": 1}

        played = puck.editor_play("start")
        assert played["state"] == "playing" and isinstance(played["console_since"], int)
        with pytest.raises(ToolFailure, match="stop the game first"):
            puck.editor_remove_entity("Crate9")
        info, png = puck.editor_view(160, 90)
        assert png.startswith(b"\x89PNG") and info["renderer"] in ("gpu", "wireframe")
        assert (info["width"], info["height"]) == (160, 90)
        assert puck.editor_play("stop")["state"] == "editing"
        lines = puck.editor_console(0, 500)["lines"]
        assert any("Crate9" in line["text"] or "Opened" in line["text"] for line in lines)

        info, _ = puck.editor_view(camera={"yaw": 30.0, "focus": "Crate9"})
        assert info["camera"]
        saved = puck.editor_save()
        assert "Crate9" in (folder / "level.ron").read_text()
        assert saved

        puck.editor_remove_entity("Crate9")
        with pytest.raises(ToolFailure, match="unsaved changes"):
            puck.editor_open_scene("level.ron")
        assert puck.editor_open_scene("level.ron", discard=True)["entities"] >= 1
        assert "Crate9" in [e["name"] for e in puck.editor_scene_tree()["entities"]]

        assert puck.start_editor()["note"] == "Puck already started an editor"
        assert puck.stop_editor() == {"stopped": True}
        assert puck.editor_status()["running"] is False
        with pytest.raises(ToolFailure):
            puck.stop_editor()
    finally:
        puck.editor.stop_serving()


@needs_oberon
def test_puck_uses_the_users_editor_and_never_stops_it(config: Path, tmp_path: Path) -> None:
    folder = _project(tmp_path, "2d")
    assert OBERON is not None
    user = subprocess.Popen(
        [OBERON, "serve", str(folder), "--port", "0"],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        env={**os.environ, "XDG_CONFIG_HOME": str(config.parent.parent)},
    )
    try:
        assert user.stdout is not None
        ready = json.loads(user.stdout.readline())
        assert Path(ready["link_file"]) == config and config.exists()
        assert oct(config.stat().st_mode & 0o777) == "0o600"
        puck = Puck(Workspace.open(folder), Engine(OBERON), Docs(DATA / "docs"))
        status = puck.start_editor()
        assert status["running"] and not status["started_by_puck"]
        assert status["note"] == "an editor is already running and Puck is using it"
        assert puck.editor_play("state")["state"] == "editing"
        with pytest.raises(ToolFailure, match="never stops one you opened"):
            puck.stop_editor()
        assert user.poll() is None
    finally:
        user.kill()
        user.wait()
    # Killed, it leaves link.json behind: Puck says the editor is gone.
    status = Puck(Workspace.open(folder), Engine(OBERON), Docs(DATA / "docs")).editor_status()
    assert status["running"] is False
    assert "isn't running any more" in status["why"] or "can't reach" in status["why"]


@needs_oberon
def test_the_editor_tools_over_mcp(config: Path, tmp_path: Path) -> None:
    folder = _project(tmp_path)
    puck = Puck(Workspace.open(folder), Engine(OBERON), Docs(DATA / "docs"))

    async def go() -> None:
        async with Client(build_server(puck)) as client:
            off = await client.call_tool("editor_scene_tree", {})
            assert off.is_error and "AI Link" in off.content[0].text
            started = await client.call_tool("start_editor", {})
            assert not started.is_error, started.content[0].text
            view = await client.call_tool("editor_view", {"width": 64, "height": 64, "pitch": -30})
            assert not view.is_error
            kinds = [c.type for c in view.content]
            assert kinds[-1] == "image" and view.content[-1].mime_type == "image/png"
            calls = await client.call_tool(
                "editor_calls", {"calls": [{"method": "entity.create", "params": {"kind": "Light", "name": "Lamp"}}]}
            )
            assert not calls.is_error and "Lamp" in calls.content[0].text
            stopped = await client.call_tool("stop_editor", {})
            assert not stopped.is_error

    try:
        anyio.run(go)
    finally:
        puck.editor.stop_serving()


def test_tools_return_pictures_over_mcp(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    """Pictures come back as MCP images (run_game and screenshot need a GPU
    to take one, so the engine is stood in for here)."""
    png = b"\x89PNG\r\n\x1a\n" + b"\0" * 16
    project = tmp_path / "game"
    project.mkdir()
    (project / "pyproject.toml").write_text("[project]\nname = 'game'\n")
    puck = Puck(Workspace.open(project), Engine(None), Docs(DATA / "docs"))
    monkeypatch.setattr(puck, "run_game", lambda *a, **k: ({"ok": True, "frames": 30, "error": None}, [png, png]))
    monkeypatch.setattr(puck, "editor_view", lambda *a, **k: ({"width": 16, "renderer": "gpu"}, png))

    async def go() -> None:
        async with Client(build_server(puck)) as client:
            for tool, images in (("run_game", 2), ("screenshot", 1), ("editor_view", 1)):
                result = await client.call_tool(tool, {})
                assert not result.is_error, result.content[0].text
                assert [c.type for c in result.content] == ["text"] + ["image"] * images
                assert base64.b64decode(result.content[-1].data) == png

    anyio.run(go)
