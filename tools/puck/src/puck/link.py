"""Talking to a running Oberon editor over its AI link (the editor link).

Oberon's editor link is a WebSocket server on ``127.0.0.1`` that speaks
JSON-RPC 2.0 (see the Oberon docs, *The editor link*). When the user turns
it on (Settings → AI Link), the editor writes ``link.json`` next to its
preferences, readable only by the user::

    {"port": 7850, "token": "…", "protocol": 1, "pid": 1234, "scene": "…"}

This module finds that file, connects with the token and the
``oberon-link.1`` subprotocol, and makes calls. It uses only the standard
library: the client side of WebSockets (RFC 6455) for text messages is
small, and Puck shouldn't need another dependency for it.

It can also start an editor without a window (``oberon serve``) for
machines with no display.
"""

from __future__ import annotations

import base64
import contextlib
import hashlib
import json
import os
import socket
import struct
import shutil
import subprocess
import tempfile
import threading
from dataclasses import dataclass
from pathlib import Path
from typing import Any

#: The WebSocket subprotocol for editor link protocol 1.
SUBPROTOCOL = "oberon-link.1"

#: The biggest message Puck accepts (pictures are the big ones).
MAX_MESSAGE = 16 * 1024 * 1024

#: How long a call may take before Puck gives up (seconds).
CALL_TIMEOUT = 30.0

_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"

#: JSON-RPC error codes the editor sends, with what they mean.
ERROR_NAMES = {
    -32700: "parse error",
    -32600: "invalid request",
    -32601: "no such method",
    -32602: "invalid params",
    -32001: "not found",
    -32002: "refused while playing",
    -32003: "failed",
}

_HOW_TO_TURN_ON = (
    "In Oberon, open Settings → AI Link and turn it on (the editor then writes link.json), "
    "or use start_editor to run one without a window"
)


class LinkError(Exception):
    """The editor isn't reachable, or it answered a call with an error."""

    def __init__(self, message: str, code: int | None = None) -> None:
        super().__init__(message)
        self.code = code


def default_link_file() -> Path | None:
    """Where Oberon writes ``link.json``: ``$XDG_CONFIG_HOME/oberon`` (when
    absolute), else ``~/.config/oberon``, as the editor decides it."""
    xdg = os.environ.get("XDG_CONFIG_HOME")
    if xdg and os.path.isabs(xdg):
        base = Path(xdg)
    elif os.environ.get("HOME"):
        base = Path(os.environ["HOME"]) / ".config"
    else:
        return None
    return base / "oberon" / "link.json"


def find_link_file(explicit: str | os.PathLike[str] | None = None) -> Path | None:
    """The ``link.json`` to use: `explicit`, then ``$PUCK_LINK``, then Oberon's."""
    if explicit:
        return Path(explicit)
    env = os.environ.get("PUCK_LINK")
    if env:
        return Path(env)
    return default_link_file()


def _pid_alive(pid: int) -> bool:
    if pid <= 0:
        return False
    if os.name == "nt":  # pragma: no cover - no cheap check; trust the file
        return True
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:  # pragma: no cover - someone else's process
        return True
    return True


@dataclass(frozen=True)
class LinkInfo:
    """What ``link.json`` says: where the editor listens and its token."""

    port: int
    token: str
    protocol: int
    pid: int
    scene: str | None
    file: Path | None

    @classmethod
    def read(cls, file: Path) -> LinkInfo:
        """Reads `file`; :class:`LinkError` saying what to do when it's
        missing, unreadable or left behind by an editor that has quit."""
        try:
            text = file.read_text(encoding="utf-8")
        except FileNotFoundError:
            raise LinkError(f"Oberon isn't running with its AI link on (there's no {file}). {_HOW_TO_TURN_ON}") from None
        except OSError as e:
            raise LinkError(f"can't read {file}: {e}") from None
        try:
            data = json.loads(text)
            info = cls(
                port=int(data["port"]),
                token=str(data["token"]),
                protocol=int(data.get("protocol", 1)),
                pid=int(data.get("pid", 0)),
                scene=data.get("scene"),
                file=file,
            )
        except (ValueError, KeyError, TypeError) as e:
            raise LinkError(f"{file} isn't a link file Puck understands ({e})") from None
        if info.pid and not _pid_alive(info.pid):
            raise LinkError(
                f"{file} was left by an Oberon that isn't running any more (process {info.pid}). {_HOW_TO_TURN_ON}"
            )
        return info


class WebSocket:
    """A blocking WebSocket client for text messages (RFC 6455), enough
    for the editor link: no extensions, masked frames, pings answered."""

    def __init__(self, sock: socket.socket, subprotocol: str | None) -> None:
        self._sock = sock
        self._buf = b""
        self.subprotocol = subprotocol

    @classmethod
    def connect(
        cls,
        port: int,
        *,
        token: str,
        subprotocol: str = SUBPROTOCOL,
        host: str = "127.0.0.1",
        timeout: float = 5.0,
    ) -> WebSocket:
        """Connects and does the handshake; :class:`LinkError` with the
        server's reason when it refuses (a wrong token, a protocol it
        doesn't speak)."""
        try:
            sock = socket.create_connection((host, port), timeout=timeout)
        except OSError as e:
            raise LinkError(f"can't reach Oberon on {host}:{port} ({e.strerror or e})") from None
        key = base64.b64encode(os.urandom(16)).decode()
        request = (
            "GET / HTTP/1.1\r\n"
            f"Host: {host}:{port}\r\n"
            "Upgrade: websocket\r\n"
            "Connection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {key}\r\n"
            "Sec-WebSocket-Version: 13\r\n"
            f"Sec-WebSocket-Protocol: {subprotocol}\r\n"
            f"Authorization: Bearer {token}\r\n"
            "User-Agent: puck-mcp\r\n"
            "\r\n"
        )
        ws = cls(sock, None)
        try:
            sock.sendall(request.encode())
            head = ws._read_head()
        except OSError as e:
            sock.close()
            raise LinkError(f"Oberon's AI link didn't answer the handshake ({e})") from None
        lines = head.split("\r\n")
        status = lines[0].split(" ", 2)
        headers = {}
        for line in lines[1:]:
            name, _, value = line.partition(":")
            headers[name.strip().lower()] = value.strip()
        if len(status) < 2 or status[1] != "101":
            body = ws._buf.decode("utf-8", "replace").strip()
            sock.close()
            reason = " ".join(status[1:]) if len(status) > 1 else head
            raise LinkError(f"Oberon refused the connection: {reason}" + (f": {body}" if body else ""))
        expected = base64.b64encode(hashlib.sha1((key + _GUID).encode()).digest()).decode()
        if headers.get("sec-websocket-accept") != expected:
            sock.close()
            raise LinkError("the server on that port isn't Oberon's AI link (a bad handshake)")
        ws.subprotocol = headers.get("sec-websocket-protocol")
        return ws

    def _read_head(self) -> str:
        while b"\r\n\r\n" not in self._buf:
            chunk = self._sock.recv(4096)
            if not chunk:
                raise OSError("the connection closed")
            self._buf += chunk
            if len(self._buf) > 16384:
                raise OSError("the handshake answer is too long")
        head, _, rest = self._buf.partition(b"\r\n\r\n")
        self._buf = rest
        return head.decode("latin-1")

    def _read(self, n: int) -> bytes:
        while len(self._buf) < n:
            chunk = self._sock.recv(max(65536, n - len(self._buf)))
            if not chunk:
                raise OSError("Oberon closed the connection")
            self._buf += chunk
        out, self._buf = self._buf[:n], self._buf[n:]
        return out

    def _send_frame(self, opcode: int, payload: bytes) -> None:
        head = bytes([0x80 | opcode])
        n = len(payload)
        if n < 126:
            head += bytes([0x80 | n])
        elif n < 1 << 16:
            head += bytes([0x80 | 126]) + struct.pack("!H", n)
        else:
            head += bytes([0x80 | 127]) + struct.pack("!Q", n)
        mask = os.urandom(4)
        self._sock.sendall(head + mask + _mask(payload, mask))

    def send_text(self, text: str) -> None:
        """Sends one text message."""
        self._send_frame(0x1, text.encode("utf-8"))

    def recv_text(self) -> str:
        """The next text message (pings answered, fragments joined)."""
        parts: list[bytes] = []
        size = 0
        while True:
            b0, b1 = self._read(2)
            fin, opcode = b0 & 0x80, b0 & 0x0F
            n = b1 & 0x7F
            if n == 126:
                (n,) = struct.unpack("!H", self._read(2))
            elif n == 127:
                (n,) = struct.unpack("!Q", self._read(8))
            mask = self._read(4) if b1 & 0x80 else None
            if n > MAX_MESSAGE:
                raise OSError(f"a message of {n} bytes is more than Puck takes")
            payload = self._read(n)
            if mask:
                payload = _mask(payload, mask)
            if opcode == 0x9:  # ping
                self._send_frame(0xA, payload)
                continue
            if opcode == 0xA:  # pong
                continue
            if opcode == 0x8:  # close
                reason = payload[2:].decode("utf-8", "replace") if len(payload) > 2 else ""
                with contextlib.suppress(OSError):
                    self._send_frame(0x8, payload[:2])
                raise OSError("Oberon closed the connection" + (f": {reason}" if reason else ""))
            if opcode in (0x1, 0x2, 0x0):
                parts.append(payload)
                size += n
                if size > MAX_MESSAGE:
                    raise OSError("the message is more than Puck takes")
                if fin:
                    return b"".join(parts).decode("utf-8")
                continue
            raise OSError(f"an unknown WebSocket frame (opcode {opcode})")

    def settimeout(self, seconds: float | None) -> None:
        """How long reads may wait."""
        self._sock.settimeout(seconds)

    def close(self) -> None:
        """Says goodbye and closes the socket."""
        with contextlib.suppress(OSError):
            self._send_frame(0x8, struct.pack("!H", 1000))
        with contextlib.suppress(OSError):
            self._sock.close()


def _mask(data: bytes, mask: bytes) -> bytes:
    """`data` XORed with the 4-byte `mask`, repeated (fast for big messages)."""
    n = len(data)
    if n == 0:
        return b""
    key = int.from_bytes((mask * (n // 4 + 1))[:n], "big")
    return (int.from_bytes(data, "big") ^ key).to_bytes(n, "big")


class Editor:
    """A connection to a running Oberon, made on first use and remade
    (rereading ``link.json``) when the editor restarts."""

    def __init__(self, link_file: str | os.PathLike[str] | None = None) -> None:
        self._explicit = link_file
        self._ws: WebSocket | None = None
        self._info: LinkInfo | None = None
        self._next_id = 1
        self._lock = threading.Lock()
        #: The editor Puck started (start_editor), if any.
        self.process: subprocess.Popen[bytes] | None = None
        self._served: LinkInfo | None = None
        self._served_dir: str | None = None

    @property
    def link_file(self) -> Path | None:
        """The ``link.json`` Puck reads."""
        return find_link_file(self._explicit)

    def _info_now(self) -> LinkInfo:
        if self._served is not None and self.process is not None and self.process.poll() is None:
            return self._served
        file = self.link_file
        if file is None:
            raise LinkError(f"Puck can't tell where Oberon's link.json is (no $HOME); set $PUCK_LINK. {_HOW_TO_TURN_ON}")
        return LinkInfo.read(file)

    def _connect(self) -> WebSocket:
        info = self._info_now()
        ws = WebSocket.connect(info.port, token=info.token)
        self._ws, self._info = ws, info
        return ws

    def _drop(self) -> None:
        if self._ws is not None:
            self._ws.close()
        self._ws = None

    def call(self, method: str, params: dict[str, Any] | None = None, *, timeout: float = CALL_TIMEOUT) -> Any:
        """Calls `method` and returns its result; :class:`LinkError` with the
        editor's message (and code) when it answers with an error."""
        with self._lock:
            for attempt in (1, 2):
                fresh = self._ws is None
                ws = self._ws or self._connect()
                request_id = self._next_id
                self._next_id += 1
                message = {"jsonrpc": "2.0", "id": request_id, "method": method, "params": params or {}}
                try:
                    ws.settimeout(timeout)
                    ws.send_text(json.dumps(message))
                    while True:
                        answer = json.loads(ws.recv_text())
                        if isinstance(answer, dict) and answer.get("id") == request_id:
                            break
                except socket.timeout:
                    self._drop()
                    raise LinkError(f"Oberon didn't answer {method} within {timeout:g} s") from None
                except (OSError, ValueError) as e:
                    self._drop()
                    if fresh or attempt == 2:
                        raise LinkError(f"lost the connection to Oberon ({e})") from None
                    continue  # an old connection: the editor may have restarted
                if "error" in answer:
                    error = answer["error"] or {}
                    code = error.get("code")
                    raise LinkError(str(error.get("message", "the call failed")), code)
                return answer.get("result")
        raise AssertionError("unreachable")  # pragma: no cover

    def close(self) -> None:
        """Closes the connection (the editor keeps running)."""
        with self._lock:
            self._drop()

    # --- an editor without a window --------------------------------------------

    def serve(
        self,
        oberon: str,
        scene: str | None,
        *,
        cwd: str | os.PathLike[str] | None = None,
        timeout: float = 60.0,
        env: dict[str, str] | None = None,
    ) -> dict[str, Any]:
        """Starts ``oberon serve`` on a free port, owned by Puck (it stops
        when Puck does), and returns its ready line. Its ``link.json`` goes
        in a private temporary folder, leaving a running editor's alone."""
        if self.process is not None and self.process.poll() is None:
            raise LinkError("Puck already started an editor; stop_editor stops it")
        self._forget_dir()
        folder = tempfile.mkdtemp(prefix="puck-link-")  # mode 0700
        args = [oberon, "serve", "--port", "0", "--link-file", str(Path(folder) / "link.json"), "--until-stdin-closes"]
        if scene:
            args.insert(2, scene)
        try:
            process = subprocess.Popen(  # noqa: S603 - our own program
                args,
                cwd=cwd,
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                env=env,
            )
        except OSError as e:
            shutil.rmtree(folder, ignore_errors=True)
            raise LinkError(f"can't start {oberon}: {e}") from None
        self._served_dir = folder
        ready: dict[str, Any] = {}
        errors: list[str] = []

        def read_ready() -> None:
            assert process.stdout is not None
            for raw in process.stdout:
                line = raw.decode("utf-8", "replace").strip()
                if line.startswith("{"):
                    with contextlib.suppress(ValueError):
                        ready.update(json.loads(line))
                        return

        def drain_errors() -> None:
            assert process.stderr is not None
            for raw in process.stderr:
                errors.append(raw.decode("utf-8", "replace").rstrip())
                del errors[:-50]

        reader = threading.Thread(target=read_ready, daemon=True)
        reader.start()
        threading.Thread(target=drain_errors, daemon=True).start()
        reader.join(timeout)
        if "port" not in ready:
            with contextlib.suppress(OSError):
                process.kill()
            process.wait(5)
            reader.join(1)
            self._forget_dir()
            tail = "\n".join(errors[-8:]) or "(no output)"
            raise LinkError(f"oberon serve didn't start:\n{tail}")
        token = None
        link_file = ready.get("link_file")
        if link_file:
            with contextlib.suppress(LinkError):
                token = LinkInfo.read(Path(link_file)).token
        if token is None:
            with contextlib.suppress(OSError):
                process.kill()
            self._forget_dir()
            raise LinkError("oberon serve started but its link.json (with the token) can't be read")
        self.process = process
        self._served = LinkInfo(
            port=int(ready["port"]),
            token=token,
            protocol=int(ready.get("protocol", 1)),
            pid=process.pid,
            scene=ready.get("scene"),
            file=Path(str(link_file)),
        )
        self.close()
        return ready

    def stop_serving(self, timeout: float = 10.0) -> bool:
        """Stops the editor Puck started (closing its stdin, so it removes
        ``link.json``); False when there was none."""
        process, self.process, self._served = self.process, None, None
        self.close()
        if process is None or process.poll() is not None:
            self._forget_dir()
            return False
        with contextlib.suppress(OSError):
            assert process.stdin is not None
            process.stdin.close()
        try:
            process.wait(timeout)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(5)
        self._forget_dir()
        return True

    def _forget_dir(self) -> None:
        if self._served_dir is not None:
            shutil.rmtree(self._served_dir, ignore_errors=True)
            self._served_dir = None
