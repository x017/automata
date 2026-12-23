"""The extension API, the runner CLI and the editor-link client.

Everything here runs without the engine (the package imports under the
test shim) and without an editor: the WebSocket tests speak the
handshake to a fake server on localhost.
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

import pytest

from automata import ext
from automata.ext import _link
from automata.ext import __main__ as runner

WS_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"

SCENE = {
    "scene": "/game/scenes/main.ron",
    "dirty": False,
    "playing": False,
    "selected": [3],
    "entities": [
        {
            "id": 3,
            "name": "crate",
            "components": ["Transform"],
            "position": [1.0, 0.0, 2.0],
        }
    ],
}


@pytest.fixture(autouse=True)
def fresh_registry():
    ext._reset()
    yield
    ext._reset()


@pytest.fixture
def ext_dir(tmp_path):
    directory = tmp_path / "extensions"
    directory.mkdir()
    return directory


def _write(directory, name, source):
    path = directory / f"{name}.py"
    path.write_text(source, encoding="utf-8")
    return path


class FakeClient:
    """Stands in for the editor link: records calls, plays canned answers."""

    def __init__(self, answers=None):
        self.calls = []
        self.answers = answers or {}

    def call(self, method, **params):
        self.calls.append((method, params))
        answer = self.answers.get(method)
        if callable(answer):
            return answer(**params)
        if answer is not None:
            return answer
        return {}

    def close(self):
        pass

    def __enter__(self):
        return self

    def __exit__(self, *_exc):
        pass


# --- declarations -------------------------------------------------------


def test_tool_registers_label_doc_and_params():
    @ext.tool("Scatter rocks", help="Drop rocks.")
    def scatter(ctx, density: float = 0.1, name: str = "rock", count: int = 3):
        """Ignored when help is given."""

    (decl,) = ext.declarations()
    assert decl.kind == "tool"
    assert decl.name == "scatter"
    assert decl.label == "Scatter rocks"
    assert decl.help == "Drop rocks."
    assert decl.takes_ctx is True
    assert [p.name for p in decl.params] == ["density", "name", "count"]
    density, name, count = decl.params
    assert density.type is float and density.default == 0.1 and not density.required
    assert name.type is str and name.default == "rock"
    assert count.type is int and count.default == 3
    assert decl.signature == "density: float = 0.1, name: str = 'rock', count: int = 3"
    assert decl.runnable is True


def test_help_falls_back_to_the_docstring_first_line():
    @ext.tool("T")
    def thing(ctx):
        """First line here.
        Rest of it.
        """

    (decl,) = ext.declarations()
    assert decl.help == "First line here."


def test_required_param_and_string_annotations(ext_dir):
    _write(
        ext_dir,
        "req",
        "from __future__ import annotations\n"
        "from automata import ext\n"
        "@ext.tool('T')\n"
        "def load(ctx, path: str, level: int = 1): ...\n",
    )
    ext.load_dir(ext_dir)
    (decl,) = ext.declarations()
    path, level = decl.params
    assert path.required and path.type is str
    assert not level.required and level.type is int
    assert decl.signature == "path: str, level: int = 1"


def test_menu_panel_importer_declarations():
    @ext.menu("Level", "Import CSV…")
    def import_menu(path: str, ctx):
        ...

    @ext.panel("Stats")
    def stats(ctx):
        ...

    @ext.importer("*.csv", "*.tsv", name="CSV level")
    def import_csv(path, ctx):
        ...

    menu, panel, importer = ext.declarations()
    assert menu.kind == "menu" and menu.label == "Level ▸ Import CSV…"
    assert menu.menu_path == ("Level", "Import CSV…")
    assert menu.runnable is False
    assert panel.kind == "panel" and panel.label == "Stats" and panel.runnable is False
    assert importer.kind == "importer"
    assert importer.patterns == ("*.csv", "*.tsv")
    assert importer.label == "CSV level"


def test_menu_needs_a_path():
    with pytest.raises(TypeError):
        ext.menu()


def test_ctx_is_detected_in_either_position():
    @ext.tool("A")
    def first(ctx, x=1):
        ...

    @ext.tool("B")
    def second(x=1, ctx=None):
        ...

    a, b = ext.declarations()
    assert a.takes_ctx and [p.name for p in a.params] == ["x"]
    assert b.takes_ctx and [p.name for p in b.params] == ["x"]


def test_optional_annotation_unwraps_to_the_scalar():
    @ext.tool("T")
    def maybe(ctx, density: float | None = None):
        ...

    (decl,) = ext.declarations()
    (param,) = decl.params
    assert param.type is float  # float | None → float


# --- loading ------------------------------------------------------------


def test_load_dir_imports_every_file(ext_dir):
    _write(
        ext_dir,
        "a",
        "from automata import ext\n"
        "@ext.tool('A')\n"
        "def alpha(ctx): ...\n",
    )
    _write(
        ext_dir,
        "b",
        "from automata import ext\n"
        "@ext.panel('B')\n"
        "def beta(ctx): ...\n",
    )
    added = ext.load_dir(ext_dir)
    assert [d.name for d in added] == ["alpha", "beta"]
    assert {Path(d.file).name for d in ext.declarations()} == {"a.py", "b.py"}


def test_load_dir_on_missing_folder_declares_nothing(tmp_path):
    assert ext.load_dir(tmp_path / "nope") == []


def test_broken_file_is_named_in_the_error(ext_dir):
    _write(ext_dir, "broken", "def oops(:\n")
    with pytest.raises(ext.ExtensionError) as err:
        ext.load_dir(ext_dir)
    assert "broken.py" in str(err.value)


def test_a_broken_file_leaves_no_partial_declarations(ext_dir):
    _write(
        ext_dir,
        "half",
        "from automata import ext\n"
        "@ext.tool('X')\n"
        "def fine(ctx): ...\n"
        "raise RuntimeError('boom')\n",
    )
    with pytest.raises(ext.ExtensionError):
        ext.load_dir(ext_dir)
    assert ext.declarations() == ()


# --- Context ------------------------------------------------------------


def test_context_reads_scene_and_selection():
    client = FakeClient(
        {"scene.tree": SCENE, "entity.inspect": dict(SCENE["entities"][0])}
    )
    ctx = ext.Context(client, {})
    assert ctx.scene["playing"] is False
    assert ctx.selection == [3]
    assert ctx.entity(3)["name"] == "crate"
    assert client.calls[0] == ("scene.tree", {})


def test_context_mutations_go_through_the_link():
    client = FakeClient({"entity.create": {"id": 7, "name": "cube"}})
    ctx = ext.Context(client, {"name": "t"})
    made = ctx.create(kind="Cube", name="cube", position=(0, 1, 0))
    assert made == 7
    ctx.edit(7, hidden=True)
    ctx.delete(7)
    ctx.select("cube")
    ctx.save()
    assert client.calls == [
        ("entity.create", {"kind": "Cube", "name": "cube", "position": (0, 1, 0)}),
        ("entity.edit", {"id": 7, "set": {"hidden": True}}),
        ("entity.delete", {"id": 7}),
        ("scene.select", {"ids": ["cube"]}),
        ("scene.save", {}),
    ]


def test_context_project_root_walks_up_to_build_ron(tmp_path):
    (tmp_path / "build.ron").write_text("[tool.oberon]\n", encoding="utf-8")
    scene = tmp_path / "scenes" / "main.ron"
    scene.parent.mkdir()
    scene.write_text("", encoding="utf-8")
    ctx = ext.Context(FakeClient(), {"scene": str(scene)})
    assert ctx.project_root == tmp_path
    assert ctx.scene_path == scene


def test_context_project_root_without_build_ron_is_the_scenes_folder(tmp_path):
    scene = tmp_path / "main.ron"
    scene.write_text("", encoding="utf-8")
    ctx = ext.Context(FakeClient(), {"scene": str(scene)})
    assert ctx.project_root == tmp_path


def test_context_log_says_which_extension(capsys):
    ext.Context(FakeClient(), {}, name="scatter").log("hello", 1)
    assert capsys.readouterr().out.strip() == "[scatter] hello 1"


# --- the runner CLI -----------------------------------------------------


def _stub_link(monkeypatch, answers=None):
    fake = FakeClient(answers if answers is not None else {})
    monkeypatch.setattr(runner, "Client", lambda info: fake)
    monkeypatch.setattr(runner, "link_info", lambda: {"scene": "/nowhere/x.ron"})
    return fake


def test_list_prints_declarations_and_ui_hints(ext_dir, capsys):
    _write(
        ext_dir,
        "things",
        "from automata import ext\n"
        "@ext.tool('Scatter rocks')\n"
        "def scatter(ctx, density: float = 0.1): ...\n"
        "@ext.menu('Level', 'Import…')\n"
        "def menu_item(path, ctx): ...\n"
        "@ext.panel('Stats')\n"
        "def stats(ctx): ...\n",
    )
    assert runner.main(["list", "--dir", str(ext_dir)]) == 0
    out = capsys.readouterr().out
    assert "things.py" in out
    assert "tool" in out and "scatter" in out and "Scatter rocks" in out
    assert "density: float = 0.1" in out
    assert out.count("needs the editor UI") == 2  # menu + panel


def test_list_on_an_empty_folder(ext_dir, capsys):
    assert runner.main(["list", "--dir", str(ext_dir)]) == 0
    assert "no extensions" in capsys.readouterr().out


def test_list_reports_a_broken_file(ext_dir, capsys):
    _write(ext_dir, "bad", "def oops(:\n")
    assert runner.main(["list", "--dir", str(ext_dir)]) == 1
    assert "bad.py" in capsys.readouterr().err


def test_run_sets_and_converts(ext_dir, monkeypatch):
    _write(
        ext_dir,
        "t",
        "from automata import ext\n"
        "seen = []\n"
        "@ext.tool('T')\n"
        "def tool(ctx, density: float = 1.0):\n"
        "    seen.append(density)\n",
    )
    _stub_link(monkeypatch, {"scene.tree": SCENE})
    code = runner.main(["run", "tool", "--dir", str(ext_dir), "--set", "density=0.5"])
    assert code == 0
    (decl,) = ext.declarations()
    assert decl.func.__globals__["seen"] == [0.5]


def test_run_asks_for_parameters(ext_dir, monkeypatch):
    _write(
        ext_dir,
        "t",
        "from automata import ext\n"
        "seen = []\n"
        "@ext.tool('T')\n"
        "def tool(ctx, density: float = 1.0):\n"
        "    seen.append(density)\n",
    )
    _stub_link(monkeypatch, {"scene.tree": SCENE})
    answers = iter(["0.25"])
    monkeypatch.setattr("builtins.input", lambda _prompt: next(answers))
    assert runner.main(["run", "tool", "--dir", str(ext_dir), "--ask"]) == 0
    (decl,) = ext.declarations()
    assert decl.func.__globals__["seen"] == [0.25]


def test_run_fills_required_values_positionally(ext_dir, monkeypatch):
    _write(
        ext_dir,
        "t",
        "from automata import ext\n"
        "seen = []\n"
        "@ext.tool('T')\n"
        "def tool(ctx, path: str, level: int = 1):\n"
        "    seen.append((path, level))\n",
    )
    _stub_link(monkeypatch)
    code = runner.main(
        ["run", "tool", "--dir", str(ext_dir), "levels/one.csv", "--set", "level=3"]
    )
    assert code == 0
    (decl,) = ext.declarations()
    assert decl.func.__globals__["seen"] == [("levels/one.csv", 3)]


def test_run_rejects_bad_values(ext_dir, monkeypatch, capsys):
    _write(
        ext_dir,
        "t",
        "from automata import ext\n"
        "@ext.tool('T')\n"
        "def tool(ctx, density: float = 1.0): ...\n",
    )
    _stub_link(monkeypatch)
    code = runner.main(["run", "tool", "--dir", str(ext_dir), "--set", "density=abc"])
    assert code == 1
    assert "isn't a float" in capsys.readouterr().err


def test_run_needs_missing_required_values(ext_dir, monkeypatch, capsys):
    _write(
        ext_dir,
        "t",
        "from automata import ext\n"
        "@ext.tool('T')\n"
        "def tool(ctx, path: str): ...\n",
    )
    _stub_link(monkeypatch)
    code = runner.main(["run", "tool", "--dir", str(ext_dir)])
    assert code == 1
    assert "needs path" in capsys.readouterr().err


def test_run_refuses_menus_and_panels(ext_dir, capsys):
    _write(
        ext_dir,
        "t",
        "from automata import ext\n"
        "@ext.menu('Level', 'Go')\n"
        "def menu_item(ctx): ...\n",
    )
    assert runner.main(["run", "menu_item", "--dir", str(ext_dir)]) == 1
    assert "editor UI" in capsys.readouterr().err


def test_run_unknown_name_suggests_list(ext_dir, capsys):
    assert runner.main(["run", "ghost", "--dir", str(ext_dir)]) == 1
    err = capsys.readouterr().err
    assert "no extension named 'ghost'" in err
    assert "automata.ext list" in err


def test_run_without_the_link_is_a_clear_error(ext_dir, monkeypatch, capsys):
    _write(
        ext_dir,
        "t",
        "from automata import ext\n"
        "@ext.tool('T')\n"
        "def tool(ctx): ...\n",
    )
    monkeypatch.delenv("OBERON_LINK_JSON", raising=False)
    monkeypatch.setenv("XDG_CONFIG_HOME", str(ext_dir))
    monkeypatch.setenv("HOME", str(ext_dir))
    assert runner.main(["run", "tool", "--dir", str(ext_dir)]) == 1
    assert "AI Link" in capsys.readouterr().err


# --- link.json discovery ------------------------------------------------


def test_link_info_reads_the_env_file(tmp_path, monkeypatch):
    link = tmp_path / "link.json"
    link.write_text(
        json.dumps({"port": 7851, "token": "t", "pid": os.getpid()}), encoding="utf-8"
    )
    monkeypatch.setenv("OBERON_LINK_JSON", str(link))
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path / "xdg"))
    info = _link.link_info()
    assert info["port"] == 7851


def test_link_info_says_how_to_turn_it_on(tmp_path, monkeypatch):
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path))
    monkeypatch.setenv("HOME", str(tmp_path))
    with pytest.raises(_link.LinkError, match="AI Link"):
        _link.link_info()


@pytest.mark.skipif(os.name != "posix", reason="needs a real dead pid")
def test_link_info_notices_a_dead_editor(tmp_path, monkeypatch):
    proc = subprocess.Popen([sys.executable, "-c", "pass"])
    proc.wait()
    link = tmp_path / "link.json"
    link.write_text(json.dumps({"port": 7851, "pid": proc.pid}), encoding="utf-8")
    monkeypatch.setenv("OBERON_LINK_JSON", str(link))
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path / "xdg"))
    with pytest.raises(_link.LinkError, match="no longer running"):
        _link.link_info()


# --- the WebSocket client ----------------------------------------------


def _handshake_server(conn):
    """Complete the server side of RFC 6455's handshake; return leftovers."""
    buf = b""
    while b"\r\n\r\n" not in buf:
        chunk = conn.recv(4096)
        if not chunk:
            raise AssertionError("client hung up during the handshake")
        buf += chunk
    head, _, rest = buf.partition(b"\r\n\r\n")
    key = ""
    for line in head.split(b"\r\n"):
        if line.lower().startswith(b"sec-websocket-key:"):
            key = line.split(b":", 1)[1].strip().decode("ascii")
    accept = base64.b64encode(
        hashlib.sha1((key + WS_GUID).encode("ascii")).digest()
    ).decode("ascii")
    conn.sendall(
        (
            "HTTP/1.1 101 Switching Protocols\r\n"
            "Upgrade: websocket\r\n"
            "Connection: Upgrade\r\n"
            f"Sec-WebSocket-Accept: {accept}\r\n"
            "\r\n"
        ).encode("ascii")
    )
    return rest


def _read_client_frame(conn, buf):
    """One frame from a (masked) client; returns (opcode, payload, rest)."""

    def need(n):
        nonlocal buf
        while len(buf) < n:
            chunk = conn.recv(4096)
            if not chunk:
                raise AssertionError("client hung up mid-frame")
            buf += chunk
        out, buf = buf[:n], buf[n:]
        return out

    first, second = need(2)
    opcode = first & 0x0F
    masked = bool(second & 0x80)
    length = second & 0x7F
    if length == 126:
        length = struct.unpack("!H", need(2))[0]
    elif length == 127:
        length = struct.unpack("!Q", need(8))[0]
    mask = need(4) if masked else b""
    payload = need(length) if length else b""
    if masked:
        payload = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
    return opcode, payload, buf


def _server_text(payload: bytes) -> bytes:
    """One unmasked server frame carrying `payload` as text."""
    header = bytearray([0x81])
    length = len(payload)
    if length < 126:
        header.append(length)
    elif length < 65536:
        header.append(126)
        header += struct.pack("!H", length)
    else:
        header.append(127)
        header += struct.pack("!Q", length)
    return bytes(header) + payload


def _serve(handler):
    """Run `handler(conn)` once on a fresh localhost port; return (port, thread)."""
    listener = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    listener.bind(("127.0.0.1", 0))
    listener.listen(1)
    port = listener.getsockname()[1]

    def run():
        conn, _ = listener.accept()
        try:
            handler(conn)
        finally:
            conn.close()
            listener.close()

    thread = threading.Thread(target=run, daemon=True)
    thread.start()
    return port, thread


def test_client_completes_a_round_trip():
    seen = {}

    def handler(conn):
        rest = _handshake_server(conn)
        opcode, payload, _rest = _read_client_frame(conn, rest)
        assert opcode == 0x1
        request = json.loads(payload)
        seen["request"] = request
        answer = json.dumps(
            {"jsonrpc": "2.0", "id": request["id"], "result": {"name": "oberon"}}
        )
        conn.sendall(_server_text(answer.encode("utf-8")))

    port, thread = _serve(handler)
    info = {"url": f"ws://127.0.0.1:{port}/", "token": "t", "subprotocol": "oberon-link.1"}
    with _link.Client(info) as client:
        assert client.call("hello") == {"name": "oberon"}
    thread.join(timeout=5)
    request = seen["request"]
    assert request["method"] == "hello"
    assert request["jsonrpc"] == "2.0"
    assert request["params"] == {}


def test_client_surfaces_a_refusal():
    def handler(conn):
        buf = b""
        while b"\r\n\r\n" not in buf:
            buf += conn.recv(4096)
        conn.sendall(b"HTTP/1.1 401 Wrong token for Oberon\r\nContent-Length: 0\r\n\r\n")

    port, thread = _serve(handler)
    info = {"url": f"ws://127.0.0.1:{port}/", "token": "wrong"}
    with pytest.raises(_link.LinkError, match="401"):
        _link.Client(info)
    thread.join(timeout=5)


def test_client_reports_a_link_error_from_the_editor():
    def handler(conn):
        rest = _handshake_server(conn)
        _opcode, payload, _rest = _read_client_frame(conn, rest)
        request = json.loads(payload)
        answer = json.dumps(
            {
                "jsonrpc": "2.0",
                "id": request["id"],
                "error": {"code": -32601, "message": "call play.stop first"},
            }
        )
        conn.sendall(_server_text(answer.encode("utf-8")))

    port, thread = _serve(handler)
    info = {"url": f"ws://127.0.0.1:{port}/", "token": "t"}
    with _link.Client(info) as client:
        with pytest.raises(_link.LinkError, match="play.stop"):
            client.call("entity.edit", id=1, set={})
    thread.join(timeout=5)
