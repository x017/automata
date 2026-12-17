//! The web page's WebSockets (ROADMAP F1f): how a game running in the
//! browser joins a server.
//!
//! Inside Pyodide the engine can't open sockets; the page can. So in the
//! web player a joined game's packets go through here: [`PageTransport`]
//! queues commands (open a socket to this address, send these bytes,
//! close), the page takes them between frames ([`take_commands`]) and
//! carries them out with the browser's `WebSocket`, and hands back what
//! arrived ([`deliver`]) and sockets that closed ([`closed`]). The web
//! engine (`web/engine`) exposes these to the page as
//! `automata._core.web_net_*` and turns the bridge on ([`enable`]), after
//! which [`crate::Session::join_address`] uses it for every address but
//! `memory:` ones.
//!
//! Commands are packed into one byte string, each `[kind: u8][socket:
//! u32 LE][length: u32 LE][bytes]`, so the page makes one call a frame:
//! kind 1 opens (the bytes are the address the player gave, UTF-8: the
//! page makes it a `ws://` or `wss://` URL), 2 sends a packet, 3 closes.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use crate::transport::{Addr, Transport, MAX_PACKET};

/// Command: open a socket to an address.
pub const OPEN: u8 = 1;
/// Command: send a packet.
pub const SEND: u8 = 2;
/// Command: close a socket.
pub const CLOSE: u8 = 3;

/// Bytes of commands kept for a page that isn't taking them (packets
/// past this are lost, as on a full network).
const MAX_QUEUED: usize = 4 * 1024 * 1024;
/// Packets kept per socket that the session hasn't read.
const MAX_INBOX: usize = 1024;

static ENABLED: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct Bridge {
    next: u32,
    commands: Vec<u8>,
    inbox: HashMap<u32, VecDeque<Vec<u8>>>,
    closed: HashMap<u32, String>,
}

fn bridge() -> MutexGuard<'static, Bridge> {
    static BRIDGE: LazyLock<Mutex<Bridge>> = LazyLock::new(Mutex::default);
    BRIDGE.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Bridge {
    fn command(&mut self, kind: u8, socket: u32, bytes: &[u8]) {
        if kind == SEND && self.commands.len() + bytes.len() > MAX_QUEUED {
            return;
        }
        self.commands.push(kind);
        self.commands.extend_from_slice(&socket.to_le_bytes());
        #[allow(clippy::cast_possible_truncation)] // addresses and packets are small
        self.commands
            .extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        self.commands.extend_from_slice(bytes);
    }
}

/// Turns the bridge on: from now on, joining a game opens a socket in the
/// page. The web engine calls it once at start.
pub fn enable() {
    ENABLED.store(true, Ordering::Relaxed);
}

/// Whether the page carries this process's connections.
#[must_use]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// What the page should do, packed as the module docs say (empty when
/// there's nothing).
#[must_use]
pub fn take_commands() -> Vec<u8> {
    std::mem::take(&mut bridge().commands)
}

/// A packet arrived on `socket`. Ignored for sockets nobody has open, and
/// for anything bigger than a packet.
pub fn deliver(socket: u32, packet: &[u8]) {
    if packet.len() > MAX_PACKET {
        return;
    }
    if let Some(inbox) = bridge().inbox.get_mut(&socket) {
        if inbox.len() < MAX_INBOX {
            inbox.push_back(packet.to_vec());
        }
    }
}

/// `socket` closed, or never opened, for `reason` (what the player is
/// told if it was the way to the server).
pub fn closed(socket: u32, reason: &str) {
    let mut b = bridge();
    if b.inbox.contains_key(&socket) {
        let reason = if reason.trim().is_empty() {
            "connection closed"
        } else {
            reason.trim()
        };
        b.closed.insert(socket, reason.to_string());
    }
}

/// A connection to a server through a socket the page holds. Its server
/// is [`Addr::Page`]; dropping it closes the socket.
pub struct PageTransport {
    socket: u32,
    reported: bool,
}

impl PageTransport {
    /// Asks the page to open a socket to `address` (`"ws://..."`,
    /// `"wss://..."`, or a host and port, which the page turns into a URL
    /// with its own scheme: `wss://` on HTTPS pages).
    #[must_use]
    pub fn open(address: &str) -> Self {
        let mut b = bridge();
        b.next = b.next.wrapping_add(1).max(1);
        let socket = b.next;
        b.inbox.insert(socket, VecDeque::new());
        b.command(OPEN, socket, address.trim().as_bytes());
        Self {
            socket,
            reported: false,
        }
    }

    /// Where packets go and come from.
    #[must_use]
    pub fn server(&self) -> Addr {
        Addr::Page(self.socket)
    }
}

impl Transport for PageTransport {
    fn send(&mut self, to: Addr, packet: &[u8]) {
        if to == self.server() && packet.len() <= MAX_PACKET {
            bridge().command(SEND, self.socket, packet);
        }
    }

    fn recv(&mut self) -> Option<(Addr, Vec<u8>)> {
        let packet = bridge().inbox.get_mut(&self.socket)?.pop_front()?;
        Some((self.server(), packet))
    }

    fn port(&self) -> u16 {
        0
    }

    fn closed(&mut self) -> Option<(Addr, String)> {
        if self.reported {
            return None;
        }
        let b = bridge();
        if b.inbox.get(&self.socket).is_some_and(|q| !q.is_empty()) {
            return None; // what arrived first is read first
        }
        let why = b.closed.get(&self.socket)?.clone();
        drop(b);
        self.reported = true;
        Some((self.server(), why))
    }
}

impl Drop for PageTransport {
    fn drop(&mut self) {
        let mut b = bridge();
        b.inbox.remove(&self.socket);
        b.closed.remove(&self.socket);
        b.command(CLOSE, self.socket, &[]);
    }
}

/// Splits [`take_commands`]' bytes back into `(kind, socket, bytes)`: what
/// the page does, for tests.
#[must_use]
pub fn parse_commands(mut bytes: &[u8]) -> Vec<(u8, u32, Vec<u8>)> {
    let mut out = Vec::new();
    while bytes.len() >= 9 {
        let socket = u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
        let len = u32::from_le_bytes([bytes[5], bytes[6], bytes[7], bytes[8]]) as usize;
        let Some(body) = bytes.get(9..9 + len) else {
            break;
        };
        out.push((bytes[0], socket, body.to_vec()));
        bytes = &bytes[9 + len..];
    }
    out
}
