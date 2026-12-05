//! Where packets go: the [`Transport`] trait, real UDP sockets, and an
//! in-memory network for tests and for several sessions in one process.
//! WebSockets, for browsers, are in [`crate::websocket`] and
//! [`crate::page`].

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::io;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

/// The largest datagram sent or accepted. renet keeps its packets under
/// 1200 bytes; this leaves room for our one-byte header and stays under
/// the usual 1500-byte Ethernet MTU.
pub const MAX_PACKET: usize = 1400;

/// Where a packet came from or goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Addr {
    /// A UDP address (IPv4 or IPv6).
    Udp(SocketAddr),
    /// A port on an in-memory network ([`MemoryNetwork`]).
    Memory(u16),
    /// A WebSocket over TCP: on a host, a browser player connected from
    /// this address; for a native client, the server ([`crate::WsClient`]).
    Ws(SocketAddr),
    /// A WebSocket the web page holds, by number: the server, for a game
    /// running in the browser ([`crate::page`]).
    Page(u32),
    /// A slot on a relay ([`crate::relay`]): on a host, a player who
    /// joined with its code; for a player, `0`, the host.
    Relay(u32),
    /// A Steam user, by 64-bit Steam ID ([`crate::steam`]).
    Steam(u64),
}

impl fmt::Display for Addr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Addr::Udp(a) => write!(f, "{a}"),
            Addr::Memory(p) => write!(f, "memory:{p}"),
            Addr::Ws(a) => write!(f, "ws://{a}"),
            Addr::Page(n) => write!(f, "page:{n}"),
            Addr::Relay(n) => write!(f, "relay:{n}"),
            Addr::Steam(id) => write!(f, "steam:{id}"),
        }
    }
}

/// Turns what a player typed into an address: `"192.168.1.20:7777"`,
/// `"example.com"` (on `default_port`), `"[::1]:7777"`, `"memory:7777"`
/// for the in-process network, or `"ws://example.com:7777"` for a
/// WebSocket (any path after the port is dropped; `wss://` needs the web
/// player, which has TLS). Host names are looked up (which may take a
/// moment).
///
/// # Errors
///
/// A description of what's wrong with `address`, or why the look-up
/// failed.
pub fn resolve(address: &str, default_port: u16) -> Result<Addr, String> {
    let text = address.trim();
    if text.is_empty() {
        return Err("no address given".into());
    }
    if let Some((scheme, rest)) = split_scheme(text) {
        if scheme == "wss" {
            return Err(format!(
                "{text:?}: wss:// is for the web player; join the server's UDP address instead"
            ));
        }
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        return match resolve(host, default_port)? {
            Addr::Udp(a) => Ok(Addr::Ws(a)),
            _ => Err(format!(
                "{text:?}: a WebSocket needs a host name or IP address"
            )),
        };
    }
    if let Some(port) = text.strip_prefix("memory:") {
        return port
            .parse::<u16>()
            .map(Addr::Memory)
            .map_err(|_| format!("{text:?}: the port must be a number from 0 to 65535"));
    }
    if let Ok(a) = text.parse::<SocketAddr>() {
        return Ok(Addr::Udp(a));
    }
    if let Ok(ip) = text.parse::<std::net::IpAddr>() {
        return Ok(Addr::Udp(SocketAddr::new(ip, default_port)));
    }
    let looked_up = if text.contains(':') {
        text.to_socket_addrs()
    } else {
        (text, default_port).to_socket_addrs()
    };
    let mut found = looked_up.map_err(|e| format!("couldn't find {text:?}: {e}"))?;
    let all: Vec<SocketAddr> = found.by_ref().collect();
    // IPv4 first: a LAN or home router is far more likely to forward it.
    all.iter()
        .find(|a| a.is_ipv4())
        .or_else(|| all.first())
        .map(|a| Addr::Udp(*a))
        .ok_or_else(|| format!("couldn't find {text:?}: no addresses"))
}

/// `ws://rest` and `wss://rest` (any case) as the scheme and the rest.
pub(crate) fn split_scheme(text: &str) -> Option<(&'static str, &str)> {
    let (scheme, rest) = text.split_once("://")?;
    ["ws", "wss"]
        .into_iter()
        .find(|s| s.eq_ignore_ascii_case(scheme))
        .map(|s| (s, rest))
}

/// Something that carries datagrams: unreliable, unordered, each at most
/// [`MAX_PACKET`] bytes. The session layers a handshake and renet's
/// channels on top, so a transport only moves bytes.
pub trait Transport: Send {
    /// Sends one packet. Failures are dropped, like a lost packet.
    fn send(&mut self, to: Addr, packet: &[u8]);

    /// The next packet that arrived, if any (never blocks).
    fn recv(&mut self) -> Option<(Addr, Vec<u8>)>;

    /// The session's clock, once per update (for transports that delay
    /// packets, such as [`crate::Conditioned`]).
    fn tick(&mut self, now: Duration) {
        let _ = now;
    }

    /// The local port packets arrive on.
    fn port(&self) -> u16;

    /// A connection this transport carried that has closed, and why: a
    /// browser player's WebSocket (its tab went away), or the way to the
    /// server. The session acts on it at once rather than waiting for a
    /// time-out. Datagram transports have no connections, so none.
    fn closed(&mut self) -> Option<(Addr, String)> {
        None
    }

    /// Why this transport can't go on, if it can't: a host's relay
    /// stopped answering ([`crate::relay`]). The session ends with it.
    fn failed(&mut self) -> Option<String> {
        None
    }

    /// The join code players give to reach this host, for a host on a
    /// relay once the relay has given it one.
    fn join_code(&self) -> Option<String> {
        None
    }
}

/// A non-blocking UDP socket.
pub struct UdpTransport {
    socket: UdpSocket,
    port: u16,
    buf: Vec<u8>,
}

impl UdpTransport {
    /// Listens on `port` on every IPv4 interface (`0` picks a free port;
    /// see [`Transport::port`]).
    ///
    /// # Errors
    ///
    /// The socket error, such as the port being in use.
    pub fn bind(port: u16) -> io::Result<Self> {
        Self::bind_addr(SocketAddr::from(([0, 0, 0, 0], port)))
    }

    /// A socket on a free port that can reach `server` (IPv4 or IPv6, to
    /// match it).
    ///
    /// # Errors
    ///
    /// The socket error.
    pub fn bind_for(server: SocketAddr) -> io::Result<Self> {
        let any: SocketAddr = if server.is_ipv4() {
            SocketAddr::from(([0, 0, 0, 0], 0))
        } else {
            SocketAddr::from(([0u16; 8], 0))
        };
        Self::bind_addr(any)
    }

    /// A socket on a free IPv4 port that may send to broadcast addresses
    /// (`255.255.255.255`), for a LAN search.
    ///
    /// # Errors
    ///
    /// The socket error.
    pub fn broadcast() -> io::Result<Self> {
        let t = Self::bind(0)?;
        t.socket.set_broadcast(true)?;
        Ok(t)
    }

    /// Listens on `addr`.
    ///
    /// # Errors
    ///
    /// The socket error.
    pub fn bind_addr(addr: SocketAddr) -> io::Result<Self> {
        let socket = UdpSocket::bind(addr)?;
        socket.set_nonblocking(true)?;
        let port = socket.local_addr()?.port();
        Ok(Self {
            socket,
            port,
            buf: vec![0; MAX_PACKET + 1],
        })
    }
}

impl Transport for UdpTransport {
    fn send(&mut self, to: Addr, packet: &[u8]) {
        if let Addr::Udp(a) = to {
            // A full send buffer or an unreachable host is a lost packet.
            let _ = self.socket.send_to(packet, a);
        }
    }

    fn recv(&mut self) -> Option<(Addr, Vec<u8>)> {
        loop {
            match self.socket.recv_from(&mut self.buf) {
                Ok((n, from)) if n <= MAX_PACKET => {
                    return Some((Addr::Udp(from), self.buf[..n].to_vec()));
                }
                Ok(_) => {} // too big for us: not ours
                // Windows reports an earlier send's ICMP "port unreachable"
                // here; it says nothing about this socket.
                Err(e) if e.kind() == io::ErrorKind::ConnectionReset => {}
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return None,
            }
        }
    }

    fn port(&self) -> u16 {
        self.port
    }
}

#[derive(Default)]
struct Mailboxes {
    boxes: HashMap<u16, VecDeque<(Addr, Vec<u8>)>>,
    /// The last automatic port handed out: they go round rather than
    /// reusing one just freed, as an operating system's do.
    last_auto: u16,
}

/// An in-process network: transports bound to it reach each other by port
/// (`memory:7777`), with no sockets. Tests use their own; scripts share
/// [`MemoryNetwork::global`], so two scenes in one process can play
/// together.
#[derive(Clone, Default)]
pub struct MemoryNetwork(Arc<Mutex<Mailboxes>>);

impl MemoryNetwork {
    /// An empty network.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The process-wide network that `memory:` addresses use.
    pub fn global() -> Self {
        static GLOBAL: OnceLock<MemoryNetwork> = OnceLock::new();
        GLOBAL.get_or_init(MemoryNetwork::new).clone()
    }

    /// A transport on `port` (`0` picks a free one, from 49152 up).
    ///
    /// # Errors
    ///
    /// `AddrInUse` if the port is taken, or every automatic one is.
    pub fn bind(&self, port: u16) -> io::Result<MemoryTransport> {
        let mut hub = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let port = if port == 0 {
            let start = hub.last_auto.max(49151);
            let free = (start + 1..=u16::MAX)
                .chain(49152..=start)
                .find(|p| !hub.boxes.contains_key(p))
                .ok_or_else(|| io::Error::from(io::ErrorKind::AddrInUse))?;
            hub.last_auto = free;
            free
        } else if hub.boxes.contains_key(&port) {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                format!("memory port {port} is in use"),
            ));
        } else {
            port
        };
        hub.boxes.insert(port, VecDeque::new());
        Ok(MemoryTransport {
            net: self.clone(),
            port,
        })
    }
}

/// A transport on a [`MemoryNetwork`]. Dropping it frees the port.
pub struct MemoryTransport {
    net: MemoryNetwork,
    port: u16,
}

impl MemoryTransport {
    fn boxes(&self) -> std::sync::MutexGuard<'_, Mailboxes> {
        self.net.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Transport for MemoryTransport {
    fn send(&mut self, to: Addr, packet: &[u8]) {
        let Addr::Memory(port) = to else { return };
        if packet.len() > MAX_PACKET {
            return;
        }
        let from = Addr::Memory(self.port);
        if let Some(inbox) = self.boxes().boxes.get_mut(&port) {
            inbox.push_back((from, packet.to_vec()));
        }
    }

    fn recv(&mut self) -> Option<(Addr, Vec<u8>)> {
        let port = self.port;
        self.boxes()
            .boxes
            .get_mut(&port)
            .and_then(VecDeque::pop_front)
    }

    fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for MemoryTransport {
    fn drop(&mut self) {
        let port = self.port;
        self.boxes().boxes.remove(&port);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_resolve() {
        assert_eq!(resolve("memory:7777", 1), Ok(Addr::Memory(7777)));
        assert!(resolve("memory:x", 1).is_err());
        assert_eq!(
            resolve("127.0.0.1:9000", 1),
            Ok(Addr::Udp("127.0.0.1:9000".parse().unwrap()))
        );
        assert_eq!(
            resolve(" 10.0.0.2 ", 7777),
            Ok(Addr::Udp("10.0.0.2:7777".parse().unwrap()))
        );
        assert_eq!(
            resolve("[::1]:5", 1),
            Ok(Addr::Udp("[::1]:5".parse().unwrap()))
        );
        assert_eq!(resolve("::1", 6), Ok(Addr::Udp("[::1]:6".parse().unwrap())));
        assert!(resolve("", 1).is_err());
        assert_eq!(
            resolve("localhost:7000", 1).map(|a| a.to_string()),
            Ok("127.0.0.1:7000".into())
        );
        assert_eq!(Addr::Memory(3).to_string(), "memory:3");
        assert_eq!(
            resolve("ws://127.0.0.1:7000/game?x=1", 1),
            Ok(Addr::Ws("127.0.0.1:7000".parse().unwrap()))
        );
        assert_eq!(
            resolve("WS://localhost", 7777).map(|a| a.to_string()),
            Ok("ws://127.0.0.1:7777".into())
        );
        assert!(resolve("wss://example.com", 1)
            .unwrap_err()
            .contains("web player"));
        assert!(resolve("ws://", 1).is_err());
        assert_eq!(Addr::Page(2).to_string(), "page:2");
    }

    #[test]
    fn memory_transports_reach_each_other_by_port() {
        let net = MemoryNetwork::new();
        let mut a = net.bind(10).unwrap();
        let mut b = net.bind(0).unwrap();
        assert!(b.port() >= 49152);
        assert!(net.bind(10).is_err());
        a.send(Addr::Memory(b.port()), b"hi");
        a.send(Addr::Memory(999), b"nobody");
        a.send(Addr::Memory(b.port()), &[0; MAX_PACKET + 1]);
        assert_eq!(b.recv(), Some((Addr::Memory(10), b"hi".to_vec())));
        assert_eq!(b.recv(), None);
        drop(a);
        assert!(net.bind(10).is_ok(), "a dropped transport frees its port");
    }

    #[test]
    fn udp_sockets_talk_on_localhost() {
        let mut server = UdpTransport::bind(0).unwrap();
        let to = Addr::Udp(SocketAddr::from(([127, 0, 0, 1], server.port())));
        let Addr::Udp(sa) = to else { unreachable!() };
        let mut client = UdpTransport::bind_for(sa).unwrap();
        client.send(to, b"ping");
        let mut got = None;
        for _ in 0..200 {
            got = server.recv();
            if got.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let (from, bytes) = got.expect("the packet arrives");
        assert_eq!(bytes, b"ping");
        assert_eq!(
            from,
            Addr::Udp(SocketAddr::from(([127, 0, 0, 1], client.port())))
        );
    }
}
