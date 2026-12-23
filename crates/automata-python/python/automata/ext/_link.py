"""Finding and talking to the open editor over the editor link.

While the link is on (Settings ▸ AI Link), Oberon writes ``link.json``
next to its preferences; this module finds that file, opens the
WebSocket it points at, and speaks the JSON-RPC 2.0 dialect the
`editor link <../../oberon/editor-link>` page documents. Every request
is one round trip: send, wait for that id's answer, raise
:class:`LinkError` on a refusal.

Standard-library only — a few hundred lines instead of a dependency.
"""

from __future__ import annotations

import base64
import hashlib
import json
import os
import socket
import struct
from pathlib import Path
from typing import Any, Optional
from urllib.parse import urlsplit

__all__ = ["Client", "LinkError", "link_info"]

# The fixed GUID of RFC 6455, in the handshake's Accept header.
_WS_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"


class LinkError(RuntimeError):
    """The link is off, refused the connection, or answered with an error."""


def _read_link(path: Path) -> dict:
    try:
        info = json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        raise
    except (OSError, ValueError) as err:
        raise LinkError(f"can't read {path}: {err}") from err
    if not isinstance(info, dict):
        raise LinkError(f"{path} doesn't describe a link")
    pid = info.get("pid")
    if isinstance(pid, int) and not _alive(pid):
        raise LinkError(
            f"the editor that wrote {path} is no longer running — "
            "turn Settings ▸ AI Link off and on again"
        )
    return info


def link_info(path: Optional[Path | str] = None) -> dict:
    """Where the open editor's link is — ``link.json``'s contents.

    Looks at ``OBERON_LINK_JSON``, then ``$XDG_CONFIG_HOME/oberon/``,
    then ``~/.config/oberon/``; ``path`` (when given) is authoritative.
    """
    if path is not None:
        target = Path(path)
        if not target.is_file():
            raise LinkError(f"no link file at {target}")
        return _read_link(target)
    candidates: list[Path] = []
    env = os.environ.get("OBERON_LINK_JSON")
    if env:
        candidates.append(Path(env))
    xdg = os.environ.get("XDG_CONFIG_HOME")
    if xdg:
        candidates.append(Path(xdg) / "oberon" / "link.json")
    candidates.append(Path.home() / ".config" / "oberon" / "link.json")
    for candidate in candidates:
        try:
            return _read_link(candidate)
        except FileNotFoundError:
            continue
    raise LinkError(
        "the editor link isn't on — open Settings ▸ AI Link and turn on "
        "Editor link"
    )


def _alive(pid: int) -> bool:
    """Whether a process with this pid is still running (best effort)."""
    if os.name != "posix":
        return True
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except (OverflowError, PermissionError, OSError):
        return True  # out of range, or not ours to signal: assume alive
    return True


class Client:
    """A synchronous JSON-RPC client over the editor link's WebSocket.

    >>> with Client() as client:
    ...     client.call("hello")["name"]
    'oberon'
    """

    def __init__(self, info: Optional[dict] = None, *, timeout: float = 30.0) -> None:
        self.info = dict(info) if info else link_info()
        self._id = 0
        self._buf = b""
        self._sock, self._buf = self._handshake(timeout)

    # -- the handshake ----------------------------------------------------

    def _handshake(self, timeout: float) -> tuple[socket.socket, bytes]:
        url = self.info.get("url")
        if not url:
            host = self.info.get("host", "127.0.0.1")
            port = self.info.get("port", 7850)
            url = f"ws://{host}:{port}/"
        parts = urlsplit(str(url))
        host = parts.hostname or "127.0.0.1"
        port = parts.port or 80
        target = parts.path or "/"
        if parts.query:
            target = f"{target}?{parts.query}"
        key = base64.b64encode(os.urandom(16)).decode("ascii")
        token = self.info.get("token", "")
        subprotocol = self.info.get("subprotocol", "oberon-link.1")
        request = (
            f"GET {target} HTTP/1.1\r\n"
            f"Host: {host}:{port}\r\n"
            "Upgrade: websocket\r\n"
            "Connection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {key}\r\n"
            "Sec-WebSocket-Version: 13\r\n"
            f"Authorization: Bearer {token}\r\n"
            f"Sec-WebSocket-Protocol: {subprotocol}\r\n"
            "\r\n"
        )
        try:
            sock = socket.create_connection((host, port), timeout=timeout)
        except OSError as err:
            raise LinkError(
                f"can't reach the editor link at {host}:{port} — is "
                f"Settings ▸ AI Link on? ({err})"
            ) from err
        try:
            sock.sendall(request.encode("ascii"))
            head, buf = _read_head(sock, timeout)
        except LinkError:
            sock.close()
            raise
        status = head.split(b"\r\n", 1)[0].decode("latin-1", "replace")
        fields = status.split(" ", 2)
        code = fields[1] if len(fields) > 1 else "?"
        if code != "101":
            reason = fields[2] if len(fields) > 2 else ""
            sock.close()
            raise LinkError(f"the editor refused the connection: {code} {reason}")
        expect = base64.b64encode(
            hashlib.sha1((key + _WS_GUID).encode("ascii")).digest()
        ).decode("ascii")
        if _header(head, "sec-websocket-accept") != expect:
            sock.close()
            raise LinkError("the editor's WebSocket handshake didn't make sense")
        sock.settimeout(timeout)
        return sock, buf

    # -- frames -----------------------------------------------------------

    def _recv_exact(self, n: int) -> bytes:
        while len(self._buf) < n:
            chunk = self._sock.recv(max(4096, n - len(self._buf)))
            if not chunk:
                raise LinkError("the editor closed the connection")
            self._buf += chunk
        out, self._buf = self._buf[:n], self._buf[n:]
        return out

    def _read_frame(self) -> tuple[bool, int, bytes]:
        first, second = self._recv_exact(2)
        fin, opcode = bool(first & 0x80), first & 0x0F
        masked, length = bool(second & 0x80), second & 0x7F
        if length == 126:
            length = struct.unpack("!H", self._recv_exact(2))[0]
        elif length == 127:
            length = struct.unpack("!Q", self._recv_exact(8))[0]
        mask = self._recv_exact(4) if masked else b""
        payload = self._recv_exact(length) if length else b""
        if masked:
            payload = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
        return fin, opcode, payload

    def _send_frame(self, opcode: int, payload: bytes) -> None:
        mask = os.urandom(4)
        masked = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
        header = bytearray([0x80 | opcode])
        length = len(payload)
        if length < 126:
            header.append(0x80 | length)
        elif length < 65536:
            header.append(0x80 | 126)
            header += struct.pack("!H", length)
        else:
            header.append(0x80 | 127)
            header += struct.pack("!Q", length)
        header += mask
        self._sock.sendall(bytes(header) + masked)

    def _recv_message(self) -> bytes:
        chunks: Optional[list[bytes]] = None
        while True:
            fin, opcode, payload = self._read_frame()
            if opcode in (0x1, 0x2):  # text or binary
                chunks = [payload]
                if fin:
                    return b"".join(chunks)
            elif opcode == 0x0:  # continuation
                if chunks is None:
                    raise LinkError("the editor sent a stray continuation frame")
                chunks.append(payload)
                if fin:
                    return b"".join(chunks)
            elif opcode == 0x9:  # ping → pong
                self._send_frame(0xA, payload)
            elif opcode == 0xA:  # pong
                continue
            elif opcode == 0x8:  # close
                reason = payload[:120].decode("utf-8", "replace")
                if reason:
                    raise LinkError(f"the editor closed the connection: {reason}")
                raise LinkError("the editor closed the connection")
            else:
                raise LinkError(f"unexpected WebSocket frame {opcode}")

    # -- requests ---------------------------------------------------------

    def call(self, method: str, **params: Any) -> Any:
        """One JSON-RPC request: its result, or :class:`LinkError`."""
        self._id += 1
        rid = self._id
        message = json.dumps(
            {"jsonrpc": "2.0", "id": rid, "method": method, "params": params}
        )
        self._send_frame(0x1, message.encode("utf-8"))
        while True:
            raw = self._recv_message()
            try:
                answer = json.loads(raw)
            except ValueError as err:
                raise LinkError(f"the editor sent something that isn't JSON ({err})") from err
            if not isinstance(answer, dict) or answer.get("id") != rid:
                continue  # a notification, or an answer to an earlier id
            if "error" in answer:
                error = answer["error"]
                text = (
                    error.get("message", str(error))
                    if isinstance(error, dict)
                    else str(error)
                )
                raise LinkError(f"{method}: {text}")
            return answer.get("result")

    def close(self) -> None:
        """Say goodbye and hang up (ignoring a dead socket)."""
        try:
            self._send_frame(0x8, b"")
        except OSError:
            pass
        try:
            self._sock.close()
        except OSError:
            pass

    def __enter__(self) -> "Client":
        return self

    def __exit__(self, *_exc: Any) -> None:
        self.close()


def _read_head(sock: socket.socket, timeout: float) -> tuple[bytes, bytes]:
    """The handshake reply's headers and everything after them."""
    sock.settimeout(timeout)
    buf = b""
    while b"\r\n\r\n" not in buf:
        chunk = sock.recv(4096)
        if not chunk:
            raise LinkError("the editor closed the connection during the handshake")
        buf += chunk
        if len(buf) > 65536:
            raise LinkError("the handshake reply was too large")
    head, _, rest = buf.partition(b"\r\n\r\n")
    return head, rest


def _header(head: bytes, name: str) -> str:
    for line in head.split(b"\r\n")[1:]:
        key, _, value = line.partition(b":")
        if key.decode("latin-1").strip().lower() == name:
            return value.decode("latin-1").strip()
    return ""
