//! WebSockets (RFC 6455) for browser players (ROADMAP F1f).
//!
//! A web page can't send UDP, so browsers reach a game over a WebSocket
//! instead: one binary message per packet, the same packets UDP carries.
//! A host listens for both on the same port number: UDP for desktop and
//! Android players, TCP for WebSockets ([`HostTransport`]). The session
//! above can't tell the two apart: a browser player is an [`Addr::Ws`].
//!
//! [`WsClient`] is the other end, for native programs (tests, tools); in
//! the browser the page itself holds the socket (see [`crate::page`]).
//!
//! The protocol is small enough to keep here rather than pull in a
//! WebSocket library: the opening handshake (SHA-1 and Base64, both
//! below), and frames, with control frames (ping, pong, close) answered
//! and messages split into fragments put back together. TLS (`wss://`) is
//! left to a reverse proxy in front of the server, as the multiplayer
//! guide explains: browsers on HTTPS pages (itch.io) need it.
//!
//! Everything is non-blocking and runs on the session's thread, from
//! [`Transport::recv`] and [`Transport::tick`].

use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

use crate::transport::{Addr, Transport, UdpTransport, MAX_PACKET};

/// Appended to the client's key before hashing (RFC 6455, section 1.3).
pub(crate) const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
/// The longest opening request or response accepted.
pub(crate) const MAX_HEADER: usize = 8 * 1024;
/// Bytes waiting to go to one peer before it's given up on: a browser
/// that stopped reading (a frozen tab) mustn't use up the server's memory.
pub(crate) const MAX_BACKLOG: usize = 512 * 1024;
/// How long a connection may take to finish its opening handshake.
pub(crate) const HANDSHAKE_TIME: Duration = Duration::from_secs(5);
/// Connections a host keeps at once (players and those still opening).
const MAX_CONNECTIONS: usize = 512;
/// How long a native client waits for the server's TCP connection.
pub(crate) const CONNECT_TIME: Duration = Duration::from_secs(3);

pub(crate) const OP_CONTINUATION: u8 = 0x0;
pub(crate) const OP_TEXT: u8 = 0x1;
pub(crate) const OP_BINARY: u8 = 0x2;
pub(crate) const OP_CLOSE: u8 = 0x8;
pub(crate) const OP_PING: u8 = 0x9;
pub(crate) const OP_PONG: u8 = 0xA;

// --- SHA-1 and Base64, for the handshake --------------------------------

/// SHA-1 of `data` (FIPS 180-4). Only the handshake uses it: it proves
/// the server read the request, it isn't there for security.
#[allow(clippy::many_single_char_names)] // the standard's names
pub(crate) fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&((data.len() as u64).wrapping_mul(8)).to_be_bytes());
    for block in message.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, word) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (chunk, word) in out.chunks_exact_mut(4).zip(h) {
        chunk.copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// Standard Base64 with padding.
#[must_use]
pub fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The `Sec-WebSocket-Accept` answer to a `Sec-WebSocket-Key`.
pub(crate) fn accept_key(key: &str) -> String {
    base64(&sha1(format!("{}{GUID}", key.trim()).as_bytes()))
}

/// Random bits (std's hasher keys are random per process), for masks and
/// handshake keys.
pub(crate) fn random_u64(salt: u64) -> u64 {
    RandomState::new().hash_one(salt)
}

// --- frames ---------------------------------------------------------------

/// One frame read from the wire.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Frame {
    pub(crate) fin: bool,
    pub(crate) opcode: u8,
    pub(crate) payload: Vec<u8>,
}

/// Reads the frame at the start of `buf`: the frame and the bytes it took,
/// `Ok(None)` if it hasn't all arrived yet, or what's wrong with it.
/// Clients must mask what they send and servers mustn't (`masked`); no
/// frame may carry more than a packet.
#[cfg(test)]
pub(crate) fn parse_frame(
    buf: &[u8],
    masked: bool,
) -> Result<Option<(Frame, usize)>, &'static str> {
    parse_frame_up_to(buf, masked, MAX_PACKET)
}

/// [`parse_frame`] for frames of up to `max` bytes.
pub(crate) fn parse_frame_up_to(
    buf: &[u8],
    masked: bool,
    max: usize,
) -> Result<Option<(Frame, usize)>, &'static str> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let fin = buf[0] & 0x80 != 0;
    if buf[0] & 0x70 != 0 {
        return Err("reserved bits set (no extensions were agreed)");
    }
    let opcode = buf[0] & 0x0F;
    if buf[1] & 0x80 != 0 && !masked {
        return Err("a server's frames are never masked");
    }
    if buf[1] & 0x80 == 0 && masked {
        return Err("a client's frames must be masked");
    }
    let mut at = 2;
    let len = match buf[1] & 0x7F {
        126 => {
            if buf.len() < 4 {
                return Ok(None);
            }
            at = 4;
            u64::from(u16::from_be_bytes([buf[2], buf[3]]))
        }
        127 => {
            if buf.len() < 10 {
                return Ok(None);
            }
            at = 10;
            let mut b = [0u8; 8];
            b.copy_from_slice(&buf[2..10]);
            u64::from_be_bytes(b)
        }
        n => u64::from(n),
    };
    if len > max as u64 {
        return Err("message too big");
    }
    if opcode >= 0x8 && (len > 125 || !fin) {
        return Err("bad control frame");
    }
    #[allow(clippy::cast_possible_truncation)] // at most `max`
    let len = len as usize;
    let mask = if masked {
        if buf.len() < at + 4 {
            return Ok(None);
        }
        let m = [buf[at], buf[at + 1], buf[at + 2], buf[at + 3]];
        at += 4;
        Some(m)
    } else {
        None
    };
    if buf.len() < at + len {
        return Ok(None);
    }
    let mut payload = buf[at..at + len].to_vec();
    if let Some(m) = mask {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= m[i % 4];
        }
    }
    Ok(Some((
        Frame {
            fin,
            opcode,
            payload,
        },
        at + len,
    )))
}

/// Appends a whole frame to `out`, masked when `mask` is given (clients).
pub(crate) fn write_frame(out: &mut Vec<u8>, opcode: u8, payload: &[u8], mask: Option<[u8; 4]>) {
    out.push(0x80 | opcode);
    let bit = if mask.is_some() { 0x80 } else { 0 };
    match payload.len() {
        #[allow(clippy::cast_possible_truncation)]
        n if n < 126 => out.push(bit | n as u8),
        #[allow(clippy::cast_possible_truncation)]
        n if n <= 0xFFFF => {
            out.push(bit | 0x7E);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(bit | 0x7F);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    match mask {
        Some(m) => {
            out.extend_from_slice(&m);
            out.extend(payload.iter().enumerate().map(|(i, b)| b ^ m[i % 4]));
        }
        None => out.extend_from_slice(payload),
    }
}

// --- a connection ---------------------------------------------------------

/// The headers of an HTTP request or response: the first line, and the
/// fields with lower-case names.
pub(crate) struct Head {
    pub(crate) first: String,
    fields: HashMap<String, String>,
}

impl Head {
    pub(crate) fn parse(text: &str) -> Self {
        let mut lines = text.split("\r\n");
        let first = lines.next().unwrap_or_default().to_string();
        let fields = lines
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
            .collect();
        Self { first, fields }
    }

    pub(crate) fn get(&self, name: &str) -> &str {
        self.fields.get(name).map_or("", String::as_str)
    }

    pub(crate) fn has_token(&self, name: &str, token: &str) -> bool {
        self.get(name)
            .split(',')
            .any(|t| t.trim().eq_ignore_ascii_case(token))
    }
}

/// Where `\r\n\r\n` ends, if the head has all arrived.
pub(crate) fn head_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
}

/// One TCP connection carrying a WebSocket, either end.
#[allow(clippy::struct_excessive_bools)] // states, each its own
pub(crate) struct Conn {
    stream: TcpStream,
    /// The opening handshake is done: frames flow.
    pub(crate) open: bool,
    /// Finish sending what's queued, then hang up.
    pub(crate) closing: bool,
    /// Gone: it can be forgotten.
    pub(crate) dead: Option<String>,
    pub(crate) inbuf: Vec<u8>,
    pub(crate) outbuf: Vec<u8>,
    /// The fragments of a message so far.
    message: Vec<u8>,
    in_message: bool,
    /// When it connected, on the session's clock.
    pub(crate) since: Duration,
    /// Masks what it sends (a client), and expects unmasked frames back.
    client: bool,
    /// The biggest message taken (a packet, for games).
    pub(crate) max_message: usize,
    /// Bytes waiting to go out before the peer is given up on.
    pub(crate) max_backlog: usize,
    /// Text messages count too (games skip them).
    pub(crate) text: bool,
}

impl Conn {
    pub(crate) fn new(stream: TcpStream, since: Duration, client: bool) -> Self {
        let _ = stream.set_nodelay(true);
        Self {
            stream,
            open: false,
            closing: false,
            dead: None,
            inbuf: Vec::new(),
            outbuf: Vec::new(),
            message: Vec::new(),
            in_message: false,
            since,
            client,
            max_message: MAX_PACKET,
            max_backlog: MAX_BACKLOG,
            text: false,
        }
    }

    pub(crate) fn die(&mut self, why: impl Into<String>) {
        if self.dead.is_none() {
            self.dead = Some(why.into());
            let _ = self.stream.shutdown(Shutdown::Both);
        }
    }

    /// Reads what has arrived (never blocks).
    pub(crate) fn read(&mut self) {
        let mut chunk = [0u8; 16 * 1024];
        while self.dead.is_none() {
            match self.stream.read(&mut chunk) {
                Ok(0) => self.die("closed"),
                Ok(n) => {
                    self.inbuf.extend_from_slice(&chunk[..n]);
                    if self.inbuf.len() > 4 * (MAX_HEADER + self.max_message) {
                        break; // the rest after these are handled
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => self.die(e.to_string()),
            }
        }
    }

    /// Sends what's queued, as far as the socket takes it.
    pub(crate) fn flush(&mut self) {
        while self.dead.is_none() && !self.outbuf.is_empty() {
            match self.stream.write(&self.outbuf) {
                Ok(0) => self.die("closed"),
                Ok(n) => {
                    self.outbuf.drain(..n);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => self.die(e.to_string()),
            }
        }
        if self.closing && self.outbuf.is_empty() {
            self.die("closed");
        }
    }

    pub(crate) fn frame(&mut self, opcode: u8, payload: &[u8]) {
        if self.dead.is_some() || self.closing {
            return;
        }
        if self.outbuf.len() > self.max_backlog {
            self.die("not reading what it's sent");
            return;
        }
        let mask = self
            .client
            .then(|| random_u64(self.outbuf.len() as u64).to_le_bytes())
            .map(|b| [b[0], b[1], b[2], b[3]]);
        write_frame(&mut self.outbuf, opcode, payload, mask);
    }

    /// Starts closing: a close frame, then hanging up once it's sent.
    pub(crate) fn close(&mut self, code: u16) {
        self.frame(OP_CLOSE, &code.to_be_bytes());
        self.closing = true;
    }

    /// The complete binary messages (and text ones, with [`Self::text`])
    /// in what has arrived; answers pings and closes.
    pub(crate) fn messages(&mut self, out: &mut impl FnMut(Vec<u8>)) {
        let mut used = 0;
        while self.dead.is_none() && !self.closing {
            match parse_frame_up_to(&self.inbuf[used..], !self.client, self.max_message) {
                Ok(None) => break,
                Err(why) => {
                    // A close frame says why, then the line is cut.
                    self.close(1002);
                    self.closing = false;
                    self.flush();
                    self.die(why);
                    break;
                }
                Ok(Some((frame, n))) => {
                    used += n;
                    self.on_frame(&frame, out);
                }
            }
        }
        self.inbuf.drain(..used);
    }

    fn on_frame(&mut self, frame: &Frame, out: &mut impl FnMut(Vec<u8>)) {
        match frame.opcode {
            OP_PING => self.frame(OP_PONG, &frame.payload),
            OP_PONG => {}
            OP_CLOSE => {
                // Answer with the same code, then hang up.
                let code = frame
                    .payload
                    .get(..2)
                    .map_or(1000, |b| u16::from_be_bytes([b[0], b[1]]));
                self.close(code);
            }
            OP_BINARY | OP_TEXT | OP_CONTINUATION => {
                let starts = frame.opcode != OP_CONTINUATION;
                if starts == self.in_message {
                    self.close(1002); // a new message inside one, or a stray piece
                    return;
                }
                if starts {
                    self.message.clear();
                    self.in_message = true;
                    // Games skip text: kept only to skip it whole.
                    self.message
                        .push(u8::from(frame.opcode == OP_BINARY || self.text));
                }
                if self.message.len() + frame.payload.len() > self.max_message + 1 {
                    self.close(1009);
                    return;
                }
                self.message.extend_from_slice(&frame.payload);
                if frame.fin {
                    self.in_message = false;
                    let message = std::mem::take(&mut self.message);
                    if message[0] == 1 {
                        out(message[1..].to_vec());
                    }
                }
            }
            _ => self.close(1002),
        }
    }
}

impl Drop for Conn {
    /// Says goodbye: whatever was queued (a session's last packets), then
    /// a close frame, as far as the socket takes them without waiting.
    fn drop(&mut self) {
        if self.dead.is_none() {
            if self.open {
                self.close(1001);
            }
            self.flush();
            let _ = self.stream.shutdown(Shutdown::Both);
        }
    }
}

// --- the server side ------------------------------------------------------

/// What a plain web browser (or a health check) sees at a game server's
/// port.
const PLAIN_PAGE: &str = "This is an AUTOMATA game server. Players join it from the game: \
                          desktop and phones over UDP on this port, web browsers over a \
                          WebSocket on this port.\n";

/// Accepts WebSocket connections on a TCP port: each one becomes an
/// [`Addr::Ws`] that packets come from and go to.
pub struct WsListener {
    listener: TcpListener,
    port: u16,
    conns: HashMap<SocketAddr, Conn>,
    arrived: VecDeque<(Addr, Vec<u8>)>,
    closed: VecDeque<(Addr, String)>,
    now: Duration,
}

impl WsListener {
    /// Listens on TCP `port` on every IPv4 interface (`0`: a free one).
    ///
    /// # Errors
    ///
    /// The socket error, such as the port being in use.
    pub fn bind(port: u16) -> io::Result<Self> {
        let listener = TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], port)))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        Ok(Self {
            listener,
            port,
            conns: HashMap::new(),
            arrived: VecDeque::new(),
            closed: VecDeque::new(),
            now: Duration::ZERO,
        })
    }

    /// The TCP port it listens on.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Players connected (handshake done).
    #[must_use]
    pub fn connections(&self) -> usize {
        self.conns.values().filter(|c| c.open).count()
    }

    /// Takes new connections, reads, answers handshakes, sends, and
    /// forgets the connections that are gone.
    fn poll(&mut self) {
        loop {
            match self.listener.accept() {
                Ok((stream, from)) => {
                    if self.conns.len() >= MAX_CONNECTIONS || stream.set_nonblocking(true).is_err()
                    {
                        continue; // dropped: the stream closes
                    }
                    self.conns.insert(from, Conn::new(stream, self.now, false));
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break, // WouldBlock, or a connection reset before accept
            }
        }
        let now = self.now;
        let mut gone = Vec::new();
        for (from, conn) in &mut self.conns {
            conn.read();
            if !conn.open && conn.dead.is_none() && !conn.closing {
                if now.saturating_sub(conn.since) > HANDSHAKE_TIME {
                    conn.die("no handshake");
                } else {
                    server_handshake(conn);
                }
            }
            if conn.open {
                let addr = Addr::Ws(*from);
                let arrived = &mut self.arrived;
                conn.messages(&mut |m| arrived.push_back((addr, m)));
            }
            conn.flush();
            if let Some(why) = &conn.dead {
                gone.push((*from, conn.open, why.clone()));
            }
        }
        for (from, was_open, why) in gone {
            self.conns.remove(&from);
            if was_open {
                self.closed.push_back((Addr::Ws(from), why));
            }
        }
    }
}

/// Reads a browser's opening request and answers it: switching to the
/// WebSocket protocol, or a short page for anything else.
fn server_handshake(conn: &mut Conn) {
    let Some(end) = head_end(&conn.inbuf) else {
        if conn.inbuf.len() > MAX_HEADER {
            conn.die("request too big");
        }
        return;
    };
    let head = Head::parse(&String::from_utf8_lossy(&conn.inbuf[..end]));
    conn.inbuf.drain(..end);
    let get = head.first.starts_with("GET ");
    let key = head.get("sec-websocket-key").to_string();
    if get && head.has_token("upgrade", "websocket") && !key.is_empty() {
        if head.get("sec-websocket-version") != "13" {
            conn.outbuf.extend_from_slice(
                b"HTTP/1.1 426 Upgrade Required\r\nSec-WebSocket-Version: 13\r\n\
                  Content-Length: 0\r\nConnection: close\r\n\r\n",
            );
            conn.closing = true;
            return;
        }
        let answer = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Accept: {}\r\n\r\n",
            accept_key(&key)
        );
        conn.outbuf.extend_from_slice(answer.as_bytes());
        conn.open = true;
    } else {
        let status = if get {
            "200 OK"
        } else {
            "405 Method Not Allowed"
        };
        let page = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{PLAIN_PAGE}",
            PLAIN_PAGE.len()
        );
        conn.outbuf.extend_from_slice(page.as_bytes());
        conn.closing = true;
    }
}

impl Transport for WsListener {
    fn send(&mut self, to: Addr, packet: &[u8]) {
        let Addr::Ws(a) = to else { return };
        if packet.len() > MAX_PACKET {
            return;
        }
        if let Some(conn) = self.conns.get_mut(&a) {
            if conn.open {
                conn.frame(OP_BINARY, packet);
                conn.flush();
            }
        }
    }

    fn recv(&mut self) -> Option<(Addr, Vec<u8>)> {
        if self.arrived.is_empty() {
            self.poll();
        }
        self.arrived.pop_front()
    }

    fn tick(&mut self, now: Duration) {
        self.now = now;
        self.poll();
    }

    fn port(&self) -> u16 {
        self.port
    }

    fn closed(&mut self) -> Option<(Addr, String)> {
        self.closed.pop_front()
    }
}

/// What a host listens on: UDP for desktop and Android players and, on
/// the same port number, TCP for browsers' WebSockets.
pub struct HostTransport {
    udp: UdpTransport,
    ws: Option<WsListener>,
}

impl HostTransport {
    /// UDP on `port` (`0`: a free one), and WebSockets on the same port
    /// number when TCP has it free too ([`HostTransport::websockets`]).
    ///
    /// # Errors
    ///
    /// The UDP socket's error, such as the port being in use.
    pub fn bind(port: u16) -> io::Result<Self> {
        let udp = UdpTransport::bind(port)?;
        let ws = WsListener::bind(udp.port()).ok();
        Ok(Self { udp, ws })
    }

    /// UDP only, as before browsers could join.
    ///
    /// # Errors
    ///
    /// The socket error.
    pub fn udp_only(port: u16) -> io::Result<Self> {
        Ok(Self {
            udp: UdpTransport::bind(port)?,
            ws: None,
        })
    }

    /// Whether browsers can join (the TCP port was free).
    #[must_use]
    pub fn websockets(&self) -> bool {
        self.ws.is_some()
    }
}

impl Transport for HostTransport {
    fn send(&mut self, to: Addr, packet: &[u8]) {
        match (to, &mut self.ws) {
            (Addr::Ws(_), Some(ws)) => ws.send(to, packet),
            (Addr::Udp(_), _) => self.udp.send(to, packet),
            _ => {}
        }
    }

    fn recv(&mut self) -> Option<(Addr, Vec<u8>)> {
        self.udp
            .recv()
            .or_else(|| self.ws.as_mut().and_then(WsListener::recv))
    }

    fn tick(&mut self, now: Duration) {
        if let Some(ws) = &mut self.ws {
            ws.tick(now);
        }
    }

    fn port(&self) -> u16 {
        self.udp.port()
    }

    fn closed(&mut self) -> Option<(Addr, String)> {
        self.ws.as_mut().and_then(WsListener::closed)
    }
}

// --- the client side ------------------------------------------------------

/// A WebSocket to a game server, from a native program: what a browser
/// does, for tests and tools (`ws://` addresses). Packets sent before the
/// handshake finishes wait for it.
pub struct WsClient {
    conn: Conn,
    server: Addr,
    expect: String,
    waiting: Vec<Vec<u8>>,
    arrived: VecDeque<Vec<u8>>,
    reported: bool,
    port: u16,
}

impl WsClient {
    /// Connects to the server at `server` (waiting up to 3 seconds for TCP)
    /// and starts the handshake; `host` is the `Host` header (the name the
    /// player typed) and `path` the request's path.
    ///
    /// # Errors
    ///
    /// The connection's error, such as nothing listening there.
    pub fn connect(server: SocketAddr, host: &str, path: &str) -> io::Result<Self> {
        let stream = TcpStream::connect_timeout(&server, CONNECT_TIME)?;
        stream.set_nonblocking(true)?;
        let port = stream.local_addr()?.port();
        let key = base64(&random_u64(u64::from(port)).to_le_bytes().repeat(2));
        let mut conn = Conn::new(stream, Duration::ZERO, true);
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        conn.outbuf.extend_from_slice(request.as_bytes());
        conn.flush();
        Ok(Self {
            conn,
            server: Addr::Ws(server),
            expect: accept_key(&key),
            waiting: Vec::new(),
            arrived: VecDeque::new(),
            reported: false,
            port,
        })
    }

    /// The server's address, which packets come from.
    #[must_use]
    pub fn server(&self) -> Addr {
        self.server
    }

    fn poll(&mut self) {
        self.conn.read();
        if !self.conn.open && self.conn.dead.is_none() {
            if let Some(end) = head_end(&self.conn.inbuf) {
                let head = Head::parse(&String::from_utf8_lossy(&self.conn.inbuf[..end]));
                self.conn.inbuf.drain(..end);
                let switched = head.first.split(' ').nth(1) == Some("101")
                    && head.get("sec-websocket-accept") == self.expect;
                if switched {
                    self.conn.open = true;
                    for packet in std::mem::take(&mut self.waiting) {
                        self.conn.frame(OP_BINARY, &packet);
                    }
                } else {
                    let status = head.first.split_once(' ').map_or("", |s| s.1).to_string();
                    self.conn
                        .die(format!("not a game server's WebSocket ({status})"));
                }
            } else if self.conn.inbuf.len() > MAX_HEADER {
                self.conn.die("answer too big");
            }
        }
        if self.conn.open {
            let arrived = &mut self.arrived;
            self.conn.messages(&mut |m| arrived.push_back(m));
        }
        self.conn.flush();
    }
}

impl Transport for WsClient {
    fn send(&mut self, to: Addr, packet: &[u8]) {
        if to != self.server || packet.len() > MAX_PACKET {
            return;
        }
        if self.conn.open {
            self.conn.frame(OP_BINARY, packet);
            self.conn.flush();
        } else if self.waiting.len() < 64 {
            self.waiting.push(packet.to_vec());
        }
    }

    fn recv(&mut self) -> Option<(Addr, Vec<u8>)> {
        if self.arrived.is_empty() {
            self.poll();
        }
        self.arrived.pop_front().map(|m| (self.server, m))
    }

    fn tick(&mut self, _now: Duration) {
        self.poll();
    }

    fn port(&self) -> u16 {
        self.port
    }

    fn closed(&mut self) -> Option<(Addr, String)> {
        if self.reported || !self.arrived.is_empty() {
            return None;
        }
        let why = self.conn.dead.clone()?;
        self.reported = true;
        Some((self.server, why))
    }
}

#[cfg(test)]
#[allow(clippy::cast_possible_truncation)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().fold(String::new(), |mut s, b| {
            use std::fmt::Write as _;
            let _ = write!(s, "{b:02x}");
            s
        })
    }

    #[test]
    fn sha1_and_base64_match_their_standards() {
        assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(
            hex(&sha1(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex(&sha1(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
        assert_eq!(
            hex(&sha1(&[b'a'; 1000])),
            "291e9a6c66994949b57ba5e650361e98fc36b1ba"
        );
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        // RFC 6455, section 1.3's example.
        assert_eq!(
            accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn frames_round_trip_masked_and_not() {
        for len in [0, 5, 125, 126, 1000, MAX_PACKET] {
            let payload: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
            for mask in [None, Some([1, 2, 3, 4])] {
                let mut wire = Vec::new();
                write_frame(&mut wire, OP_BINARY, &payload, mask);
                wire.extend_from_slice(b"next");
                let (frame, used) = parse_frame(&wire, mask.is_some()).unwrap().unwrap();
                assert_eq!(used, wire.len() - 4);
                assert_eq!(frame.payload, payload);
                assert!(frame.fin);
                assert_eq!(frame.opcode, OP_BINARY);
                for cut in 0..used {
                    assert_eq!(parse_frame(&wire[..cut], mask.is_some()), Ok(None));
                }
                assert!(
                    parse_frame(&wire, mask.is_none()).is_err(),
                    "masking is checked"
                );
            }
        }
        let mut big = Vec::new();
        write_frame(&mut big, OP_BINARY, &[0; MAX_PACKET + 1], None);
        assert!(parse_frame(&big, false).is_err());
        // RFC 6455, section 5.7: a masked "Hello".
        let hello = [
            0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58,
        ];
        let (frame, _) = parse_frame(&hello, true).unwrap().unwrap();
        assert_eq!(
            (frame.opcode, frame.payload.as_slice()),
            (OP_TEXT, &b"Hello"[..])
        );
    }

    fn wait_for(t: &mut impl Transport, other: &mut impl Transport) -> Option<(Addr, Vec<u8>)> {
        for _ in 0..200 {
            if let Some(got) = t.recv() {
                return Some(got);
            }
            other.tick(Duration::ZERO);
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    #[test]
    fn a_client_and_a_host_trade_packets_both_ways() {
        let mut host = HostTransport::bind(0).unwrap();
        assert!(host.websockets());
        let at = SocketAddr::from(([127, 0, 0, 1], host.port()));
        let mut client = WsClient::connect(at, "localhost", "/").unwrap();
        client.send(client.server(), b"early"); // before the handshake: waits
        let (from, got) = wait_for(&mut host, &mut client).expect("the packet arrives");
        assert_eq!(got, b"early");
        assert!(matches!(from, Addr::Ws(a) if a.port() == client.port()));
        let packet: Vec<u8> = (0..MAX_PACKET).map(|i| (i % 7) as u8).collect();
        host.send(from, &packet);
        host.send(from, b"second");
        let (back_from, back) = wait_for(&mut client, &mut host).expect("the answer arrives");
        assert_eq!((back_from, back), (client.server(), packet));
        assert_eq!(wait_for(&mut client, &mut host).unwrap().1, b"second");
        // UDP on the same port still works.
        let mut udp = UdpTransport::bind_for(at).unwrap();
        udp.send(Addr::Udp(at), b"udp");
        assert_eq!(wait_for(&mut host, &mut client).unwrap().1, b"udp");
        // The client goes: the host hears it closed.
        drop(client);
        let mut closed = None;
        for i in 0..200 {
            host.tick(Duration::from_millis(i));
            closed = host.closed();
            if closed.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(closed.map(|c| c.0), Some(from));
    }

    fn raw(port: u16, request: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
        s.write_all(request.as_bytes()).unwrap();
        let mut answer = Vec::new();
        for _ in 0..100 {
            let mut buf = [0u8; 4096];
            match s.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => answer.extend_from_slice(&buf[..n]),
                Err(_) => {}
            }
            if head_end(&answer).is_some() && answer.ends_with(b"\n") {
                break;
            }
        }
        String::from_utf8_lossy(&answer).into_owned()
    }

    #[test]
    fn plain_requests_get_a_page_and_bad_frames_a_hang_up() {
        let mut ws = WsListener::bind(0).unwrap();
        let port = ws.port();
        let t = std::thread::spawn(move || {
            for i in 0..300 {
                ws.tick(Duration::from_millis(i));
                while ws.recv().is_some() {}
                std::thread::sleep(Duration::from_millis(3));
            }
        });
        let page = raw(port, "GET / HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(page.starts_with("HTTP/1.1 200 OK"), "{page}");
        assert!(page.contains("AUTOMATA game server"));
        let old = raw(
            port,
            "GET / HTTP/1.1\r\nUpgrade: websocket\r\nSec-WebSocket-Key: a\r\n\
             Sec-WebSocket-Version: 8\r\n\r\n",
        );
        assert!(old.starts_with("HTTP/1.1 426"), "{old}");
        let switched = raw(
            port,
            "GET /game HTTP/1.1\r\nUpgrade: WebSocket\r\nConnection: keep-alive, Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
        );
        assert!(switched.starts_with("HTTP/1.1 101"), "{switched}");
        assert!(switched.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="));
        t.join().unwrap();
    }

    #[test]
    fn fragments_join_pings_get_pongs_and_text_is_skipped() {
        let mut out = Vec::new();
        let (a, _b) = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let c = TcpStream::connect(l.local_addr().unwrap()).unwrap();
            (l.accept().unwrap().0, c)
        };
        a.set_nonblocking(true).unwrap();
        let mut conn = Conn::new(a, Duration::ZERO, false);
        conn.open = true;
        let m = Some([9, 8, 7, 6]);
        let mut wire = Vec::new();
        write_frame(&mut wire, OP_TEXT, b"ignored", m);
        // "pac" + "ket", with a ping between the pieces.
        wire.extend_from_slice(&[0x02, 0x83, 0, 0, 0, 0]);
        wire.extend_from_slice(b"pac");
        write_frame(&mut wire, OP_PING, b"hi", m);
        wire.extend_from_slice(&[0x80, 0x83, 0, 0, 0, 0]);
        wire.extend_from_slice(b"ket");
        conn.inbuf = wire;
        conn.messages(&mut |p| out.push(p));
        assert_eq!(out, vec![b"packet".to_vec()]);
        let (pong, _) = parse_frame(&conn.outbuf, false).unwrap().unwrap();
        assert_eq!(
            (pong.opcode, pong.payload.as_slice()),
            (OP_PONG, &b"hi"[..])
        );
        // An unmasked frame from a client: it's hung up on.
        let mut bad = Vec::new();
        write_frame(&mut bad, OP_BINARY, b"x", None);
        conn.inbuf = bad;
        conn.messages(&mut |p| out.push(p));
        assert_eq!(out.len(), 1);
        assert_eq!(
            conn.dead.as_deref(),
            Some("a client's frames must be masked")
        );
    }
}
