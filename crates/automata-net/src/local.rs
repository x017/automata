//! WebSockets for local tools: a text-message server on this computer
//! only, for programs that drive an application while it runs (Oberon's
//! editor link, ROADMAP J1b), and a blocking client for them.
//!
//! It reuses the game WebSockets' frames and handshake (see
//! [`WsListener`](crate::WsListener)), with what a local control channel needs instead
//! of what a game needs:
//!
//! - It listens on `127.0.0.1` only, so nothing on the network can reach
//!   it.
//! - Every connection must carry the **token** the application made, as
//!   `Authorization: Bearer <token>` or `?token=<token>` in the path.
//! - Requests with an `Origin` header are refused. Browsers always send
//!   one, so a web page the user happens to visit can't use the channel,
//!   even if it guessed the port and token. A `Host` other than this
//!   computer is refused too (DNS rebinding).
//! - A client may ask for the application's protocol version as a
//!   WebSocket subprotocol (`Sec-WebSocket-Protocol`). One the server
//!   doesn't speak is refused with a message saying which it does.
//! - Messages are text (UTF-8) and can be large (pictures), up to limits
//!   the application sets.
//!
//! Like the rest of this crate it never blocks the server: [`LocalServer`]
//! is polled once per frame.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

use crate::websocket::{
    accept_key, base64, head_end, random_u64, Conn, Head, HANDSHAKE_TIME, MAX_HEADER, OP_TEXT,
};

/// How a [`LocalServer`] listens and whom it lets in.
#[derive(Debug, Clone)]
pub struct LocalConfig {
    /// The TCP port (`0`: a free one).
    pub port: u16,
    /// What every connection must present.
    pub token: String,
    /// The protocol version a client may ask for as a WebSocket
    /// subprotocol (`"oberon-link.1"`); clients that ask for none get in
    /// too.
    pub subprotocol: String,
    /// What the server is called in its refusals ("Oberon's editor link").
    pub name: String,
    /// The biggest message a client may send, in bytes.
    pub max_message: usize,
    /// Connections at once.
    pub max_connections: usize,
}

impl Default for LocalConfig {
    fn default() -> Self {
        Self {
            port: 0,
            token: String::new(),
            subprotocol: String::new(),
            name: "this application".into(),
            max_message: 8 * 1024 * 1024,
            max_connections: 8,
        }
    }
}

/// The most a server queues for one client before giving up on it.
const MAX_SEND_BACKLOG: usize = 256 * 1024 * 1024;
/// The biggest message a [`LocalClient`] takes.
const CLIENT_MAX_MESSAGE: usize = 256 * 1024 * 1024;

/// What happened on a [`LocalServer`] since the last poll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalEvent {
    /// A client connected (token checked).
    Opened(u64),
    /// A client sent a message.
    Message(u64, String),
    /// A client went away, and why.
    Closed(u64, String),
    /// A connection was turned away, and why (a wrong token, a browser).
    Refused(String),
}

/// One connection, and where it is in its life.
struct Client {
    conn: Conn,
}

/// A WebSocket server for tools on this computer (see the module docs).
pub struct LocalServer {
    listener: TcpListener,
    port: u16,
    config: LocalConfig,
    clients: HashMap<u64, Client>,
    next_id: u64,
    events: VecDeque<LocalEvent>,
    started: Instant,
}

impl LocalServer {
    /// Listens on `127.0.0.1` at `config.port`.
    ///
    /// # Errors
    ///
    /// The socket error, such as the port being in use, or an empty
    /// token.
    pub fn bind(config: LocalConfig) -> io::Result<Self> {
        if config.token.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a local server needs a token",
            ));
        }
        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], config.port)))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        Ok(Self {
            listener,
            port,
            config,
            clients: HashMap::new(),
            next_id: 1,
            events: VecDeque::new(),
            started: Instant::now(),
        })
    }

    /// The TCP port it listens on.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Clients connected (token checked).
    #[must_use]
    pub fn connections(&self) -> usize {
        self.clients.values().filter(|c| c.conn.open).count()
    }

    /// Takes new connections, answers handshakes, reads and sends; returns
    /// what happened.
    pub fn poll(&mut self) -> Vec<LocalEvent> {
        let now = self.started.elapsed();
        loop {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if self.clients.len() >= self.config.max_connections
                        || stream.set_nonblocking(true).is_err()
                    {
                        self.events
                            .push_back(LocalEvent::Refused("too many connections".into()));
                        continue;
                    }
                    let mut conn = Conn::new(stream, now, false);
                    conn.max_message = self.config.max_message;
                    conn.max_backlog = MAX_SEND_BACKLOG;
                    conn.text = true;
                    self.clients.insert(self.next_id, Client { conn });
                    self.next_id += 1;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let mut gone = Vec::new();
        for (&id, client) in &mut self.clients {
            let conn = &mut client.conn;
            conn.read();
            if !conn.open && conn.dead.is_none() && !conn.closing {
                if now.saturating_sub(conn.since) > HANDSHAKE_TIME {
                    conn.die("no handshake");
                } else {
                    match local_handshake(conn, &self.config) {
                        Handshake::Waiting => {}
                        Handshake::Opened => self.events.push_back(LocalEvent::Opened(id)),
                        Handshake::Refused(why) => self.events.push_back(LocalEvent::Refused(why)),
                    }
                }
            }
            if conn.open {
                let events = &mut self.events;
                conn.messages(&mut |m| {
                    events.push_back(LocalEvent::Message(
                        id,
                        String::from_utf8_lossy(&m).into_owned(),
                    ));
                });
            }
            conn.flush();
            if let Some(why) = &conn.dead {
                gone.push((id, conn.open, why.clone()));
            }
        }
        for (id, was_open, why) in gone {
            self.clients.remove(&id);
            if was_open {
                self.events.push_back(LocalEvent::Closed(id, why));
            }
        }
        self.events.drain(..).collect()
    }

    /// Sends `text` to client `id` (dropped if it's gone).
    pub fn send(&mut self, id: u64, text: &str) {
        if let Some(client) = self.clients.get_mut(&id) {
            if client.conn.open {
                client.conn.frame(OP_TEXT, text.as_bytes());
                client.conn.flush();
            }
        }
    }

    /// Sends `text` to every client.
    pub fn broadcast(&mut self, text: &str) {
        let ids: Vec<u64> = self.clients.keys().copied().collect();
        for id in ids {
            self.send(id, text);
        }
    }

    /// Closes client `id` (normal closure).
    pub fn close(&mut self, id: u64) {
        if let Some(client) = self.clients.get_mut(&id) {
            client.conn.close(1000);
            client.conn.flush();
        }
    }
}

enum Handshake {
    Waiting,
    Opened,
    Refused(String),
}

/// Answers a client's opening request: switching protocols, or a refusal
/// that says why.
fn local_handshake(conn: &mut Conn, config: &LocalConfig) -> Handshake {
    let Some(end) = head_end(&conn.inbuf) else {
        if conn.inbuf.len() > MAX_HEADER {
            conn.die("request too big");
        }
        return Handshake::Waiting;
    };
    let head = Head::parse(&String::from_utf8_lossy(&conn.inbuf[..end]));
    conn.inbuf.drain(..end);
    match check_request(&head, config) {
        Err((status, why)) => {
            let body = format!("{why}\n");
            let answer = format!(
                "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            conn.outbuf.extend_from_slice(answer.as_bytes());
            conn.closing = true;
            Handshake::Refused(why)
        }
        Ok(chosen) => {
            let protocol = chosen
                .map(|p| format!("Sec-WebSocket-Protocol: {p}\r\n"))
                .unwrap_or_default();
            let answer = format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
                 Sec-WebSocket-Accept: {}\r\n{protocol}\r\n",
                accept_key(head.get("sec-websocket-key"))
            );
            conn.outbuf.extend_from_slice(answer.as_bytes());
            conn.open = true;
            Handshake::Opened
        }
    }
}

/// Whether an opening request may connect: the subprotocol to agree to
/// (`None`: none was asked for), or the HTTP status and why not.
fn check_request(
    head: &Head,
    config: &LocalConfig,
) -> Result<Option<String>, (&'static str, String)> {
    let name = &config.name;
    let mut parts = head.first.split(' ');
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    if method != "GET"
        || !head.has_token("upgrade", "websocket")
        || head.get("sec-websocket-key").is_empty()
    {
        return Err((
            "426 Upgrade Required",
            format!("{name} speaks WebSocket only"),
        ));
    }
    if head.get("sec-websocket-version") != "13" {
        return Err((
            "426 Upgrade Required",
            "only WebSocket version 13 is spoken".into(),
        ));
    }
    if !head.get("origin").is_empty() {
        return Err((
            "403 Forbidden",
            format!("web pages can't connect to {name}"),
        ));
    }
    let host = head.get("host");
    let host_name = host
        .strip_prefix('[')
        .and_then(|h| h.split_once(']').map(|(h, _)| h))
        .unwrap_or_else(|| host.rsplit_once(':').map_or(host, |(h, _)| h));
    if !matches!(host_name, "127.0.0.1" | "localhost" | "::1" | "") {
        return Err((
            "403 Forbidden",
            format!("{name} only answers to this computer (Host: {host})"),
        ));
    }
    let given = head
        .get("authorization")
        .strip_prefix("Bearer ")
        .map(|t| t.trim().to_string())
        .or_else(|| query_value(path, "token"))
        .unwrap_or_default();
    if given.is_empty() {
        return Err((
            "401 Unauthorized",
            format!("{name} needs its token (Authorization: Bearer <token>, or ?token=)"),
        ));
    }
    if !same_secret(given.as_bytes(), config.token.as_bytes()) {
        return Err(("401 Unauthorized", format!("wrong token for {name}")));
    }
    let asked = head.get("sec-websocket-protocol");
    if asked.is_empty() {
        return Ok(None);
    }
    let speaks =
        !config.subprotocol.is_empty() && asked.split(',').any(|p| p.trim() == config.subprotocol);
    if speaks {
        Ok(Some(config.subprotocol.clone()))
    } else {
        Err((
            "400 Bad Request",
            format!(
                "{name} doesn't speak {asked}; it speaks {}",
                config.subprotocol
            ),
        ))
    }
}

/// `name`'s value in a request path's query (`/link?token=abc`).
fn query_value(path: &str, name: &str) -> Option<String> {
    let (_, query) = path.split_once('?')?;
    query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_string())
}

/// Compares secrets in time that doesn't depend on where they differ.
fn same_secret(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A new random token: 32 hex digits (128 bits) from the system's random
/// seed.
#[must_use]
pub fn new_token() -> String {
    let a = random_u64(0x5eed);
    let b = random_u64(a ^ 0x0b5e_c0de);
    format!("{a:016x}{b:016x}")
}

// --- the client side ------------------------------------------------------

/// A blocking WebSocket client for a [`LocalServer`]: what a tool or a
/// test uses to talk to the application.
pub struct LocalClient {
    conn: Conn,
    arrived: VecDeque<String>,
    protocol: Option<String>,
}

impl LocalClient {
    /// Connects to `127.0.0.1:port` with `token`, asking for
    /// `subprotocol` when given, and waits up to `timeout` for the
    /// handshake.
    ///
    /// # Errors
    ///
    /// The connection's error, or the server's refusal (its status and
    /// message, such as `401 Unauthorized: wrong token for …`).
    pub fn connect(
        port: u16,
        token: &str,
        subprotocol: Option<&str>,
        timeout: Duration,
    ) -> io::Result<Self> {
        let server = SocketAddr::from(([127, 0, 0, 1], port));
        let stream = TcpStream::connect_timeout(&server, timeout)?;
        stream.set_nonblocking(true)?;
        let local = stream.local_addr()?.port();
        let key = base64(&random_u64(u64::from(local)).to_le_bytes().repeat(2));
        let mut conn = Conn::new(stream, Duration::ZERO, true);
        conn.max_message = CLIENT_MAX_MESSAGE;
        conn.max_backlog = MAX_SEND_BACKLOG;
        conn.text = true;
        let protocol = subprotocol
            .map(|p| format!("Sec-WebSocket-Protocol: {p}\r\n"))
            .unwrap_or_default();
        let request = format!(
            "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\n\
             Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\
             Authorization: Bearer {token}\r\n{protocol}\r\n"
        );
        conn.outbuf.extend_from_slice(request.as_bytes());
        let expect = accept_key(&key);
        let deadline = Instant::now() + timeout;
        loop {
            conn.flush();
            conn.read();
            if let Some(end) = head_end(&conn.inbuf) {
                let text = String::from_utf8_lossy(&conn.inbuf[..end]).into_owned();
                let head = Head::parse(&text);
                conn.inbuf.drain(..end);
                let status = head.first.split_once(' ').map_or("", |s| s.1).to_string();
                if head.first.split(' ').nth(1) == Some("101")
                    && head.get("sec-websocket-accept") == expect
                {
                    let protocol = Some(head.get("sec-websocket-protocol").to_string())
                        .filter(|p| !p.is_empty());
                    conn.open = true;
                    return Ok(Self {
                        conn,
                        arrived: VecDeque::new(),
                        protocol,
                    });
                }
                // The refusal's body says why.
                let body_end = Instant::now() + Duration::from_millis(500);
                while Instant::now() < body_end && conn.dead.is_none() {
                    conn.read();
                    std::thread::sleep(Duration::from_millis(2));
                }
                let why = String::from_utf8_lossy(&conn.inbuf).trim().to_string();
                let message = if why.is_empty() {
                    status
                } else {
                    format!("{status}: {why}")
                };
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, message));
            }
            if let Some(why) = &conn.dead {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    why.clone(),
                ));
            }
            if conn.inbuf.len() > MAX_HEADER {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "answer too big"));
            }
            if Instant::now() > deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "no answer to the WebSocket handshake",
                ));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The subprotocol the server agreed to, if one was asked for.
    #[must_use]
    pub fn protocol(&self) -> Option<&str> {
        self.protocol.as_deref()
    }

    /// Sends a text message.
    ///
    /// # Errors
    ///
    /// The connection is gone.
    pub fn send(&mut self, text: &str) -> io::Result<()> {
        if let Some(why) = &self.conn.dead {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, why.clone()));
        }
        self.conn.frame(OP_TEXT, text.as_bytes());
        // Everything goes out, however big (a blocking client).
        while !self.conn.outbuf.is_empty() && self.conn.dead.is_none() {
            self.conn.flush();
            if !self.conn.outbuf.is_empty() {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        match &self.conn.dead {
            Some(why) => Err(io::Error::new(io::ErrorKind::BrokenPipe, why.clone())),
            None => Ok(()),
        }
    }

    /// The next message, waiting up to `timeout` (`Ok(None)`: none came).
    ///
    /// # Errors
    ///
    /// The connection closed.
    pub fn recv(&mut self, timeout: Duration) -> io::Result<Option<String>> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(m) = self.arrived.pop_front() {
                return Ok(Some(m));
            }
            self.conn.read();
            let arrived = &mut self.arrived;
            self.conn
                .messages(&mut |m| arrived.push_back(String::from_utf8_lossy(&m).into_owned()));
            self.conn.flush();
            if let Some(m) = self.arrived.pop_front() {
                return Ok(Some(m));
            }
            if let Some(why) = &self.conn.dead {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    why.clone(),
                ));
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Reads what a plain HTTP request to `port` gets back (tests).
#[cfg(test)]
fn http_answer(port: u16, request: &str) -> String {
    use std::io::{Read, Write};
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    s.write_all(request.as_bytes()).unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAIT: Duration = Duration::from_secs(3);

    fn server() -> LocalServer {
        LocalServer::bind(LocalConfig {
            token: "s3cret".into(),
            subprotocol: "demo.1".into(),
            name: "the demo".into(),
            ..LocalConfig::default()
        })
        .unwrap()
    }

    /// Runs the server on its own thread until `done` says stop, echoing
    /// messages back (upper-cased) and collecting events.
    fn echo(
        mut server: LocalServer,
    ) -> (
        u16,
        std::sync::mpsc::Sender<()>,
        std::thread::JoinHandle<Vec<LocalEvent>>,
    ) {
        let port = server.port();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            while rx.try_recv().is_err() {
                for event in server.poll() {
                    if let LocalEvent::Message(id, text) = &event {
                        let reply = if text.len() > 100 {
                            format!("{}", text.len())
                        } else {
                            text.to_uppercase()
                        };
                        server.send(*id, &reply);
                        if text == "big please" {
                            server.send(*id, &"x".repeat(3_000_000));
                        }
                    }
                    seen.push(event);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            seen
        });
        (port, tx, handle)
    }

    #[test]
    fn a_client_with_the_token_talks_both_ways_even_in_big_messages() {
        let (port, stop, handle) = echo(server());
        let mut client = LocalClient::connect(port, "s3cret", Some("demo.1"), WAIT).unwrap();
        assert_eq!(client.protocol(), Some("demo.1"));
        client.send("hello").unwrap();
        assert_eq!(client.recv(WAIT).unwrap().as_deref(), Some("HELLO"));
        // Bigger than any game packet, both ways.
        client.send(&"y".repeat(2_000_000)).unwrap();
        assert_eq!(client.recv(WAIT).unwrap().as_deref(), Some("2000000"));
        client.send("big please").unwrap();
        assert_eq!(client.recv(WAIT).unwrap().as_deref(), Some("BIG PLEASE"));
        assert_eq!(client.recv(WAIT).unwrap().map(|m| m.len()), Some(3_000_000));
        // No subprotocol asked for is fine too.
        let mut plain = LocalClient::connect(port, "s3cret", None, WAIT).unwrap();
        assert_eq!(plain.protocol(), None);
        plain.send("hi").unwrap();
        assert_eq!(plain.recv(WAIT).unwrap().as_deref(), Some("HI"));
        drop(client);
        drop(plain);
        std::thread::sleep(Duration::from_millis(100));
        stop.send(()).unwrap();
        let events = handle.join().unwrap();
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, LocalEvent::Opened(_)))
                .count(),
            2
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, LocalEvent::Closed(..)))
                .count(),
            2,
            "{events:?}"
        );
    }

    #[test]
    fn wrong_tokens_browsers_and_other_versions_are_refused_and_told_why() {
        let (port, stop, handle) = echo(server());
        let err = |r: io::Result<LocalClient>| r.err().unwrap().to_string();
        let e = err(LocalClient::connect(port, "guess", None, WAIT));
        assert!(
            e.contains("401") && e.contains("wrong token for the demo"),
            "{e}"
        );
        let e = err(LocalClient::connect(port, "s3cret", Some("demo.2"), WAIT));
        assert!(e.contains("400") && e.contains("it speaks demo.1"), "{e}");
        // What a web page's WebSocket sends: an Origin.
        let key = base64(b"0123456789abcdef");
        let answer = http_answer(
            port,
            &format!(
                "GET /?token=s3cret HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\n\
                 Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\
                 Origin: https://example.com\r\n\r\n"
            ),
        );
        assert!(answer.starts_with("HTTP/1.1 403"), "{answer}");
        assert!(answer.contains("web pages can't connect to the demo"));
        // A name that isn't this computer (DNS rebinding).
        let answer = http_answer(
            port,
            &format!(
                "GET /?token=s3cret HTTP/1.1\r\nHost: evil.example:{port}\r\nUpgrade: websocket\r\n\
                 Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
            ),
        );
        assert!(answer.starts_with("HTTP/1.1 403"), "{answer}");
        // The token works in the path too.
        let answer = http_answer(
            port,
            &format!(
                "GET /?token=s3cret HTTP/1.1\r\nHost: localhost:{port}\r\nUpgrade: websocket\r\n\
                 Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
            ),
        );
        assert!(answer.starts_with("HTTP/1.1 101"), "{answer}");
        // A plain web request.
        let answer = http_answer(port, "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
        assert!(answer.starts_with("HTTP/1.1 426") && answer.contains("WebSocket only"));
        stop.send(()).unwrap();
        let events = handle.join().unwrap();
        let refused: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                LocalEvent::Refused(why) => Some(why.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(refused.len(), 5, "{refused:?}");
        assert!(refused.iter().any(|w| w.contains("web pages")));
    }

    #[test]
    fn it_listens_on_this_computer_only_and_needs_a_token() {
        let server = server();
        let addr = server.listener.local_addr().unwrap();
        assert!(addr.ip().is_loopback(), "{addr}");
        assert!(LocalServer::bind(LocalConfig::default()).is_err());
        let a = new_token();
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, new_token());
        assert!(same_secret(b"abc", b"abc"));
        assert!(!same_secret(b"abc", b"abd"));
        assert!(!same_secret(b"abc", b"abcd"));
        assert_eq!(query_value("/x?a=1&token=t", "token").as_deref(), Some("t"));
        assert_eq!(query_value("/x", "token"), None);
    }
}
