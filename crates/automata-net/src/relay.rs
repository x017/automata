//! Join codes through a relay (ROADMAP F1g): playing over the internet
//! without opening a port on anyone's router.
//!
//! A *relay* is a small server a game's makers run somewhere reachable
//! (`automata-cli relay`). A host connects out to it and gets a short
//! **join code** (`ABCD-12`); players connect out to it too and give the
//! code; the relay passes packets between them. Neither side accepts a
//! connection, so home routers and firewalls don't get in the way. The
//! session's handshake (game, version, the cookie) runs end to end through
//! the relay exactly as it does directly, so a relay can't make players of
//! another game join, and it never looks inside what it forwards.
//!
//! Relays carry UDP (desktop and Android) and WebSockets on the same port
//! number (browsers), like a host does ([`crate::HostTransport`]). A host
//! on UDP and a player in a browser meet through it.
//!
//! The relay's datagrams (first byte; numbers little-endian):
//!
//! | Kind | Layout | Sent by |
//! |---|---|---|
//! | `HOST` | magic `AUTR`, protocol `u8`, nonce `u64`, zero padding to [`HOST_SIZE`] | a host, every second or two |
//! | `TO` | slot `u32`, a session packet | a host |
//! | `BYE` | nothing | a host that stops |
//! | `JOIN` | code (6 ASCII bytes), a session packet | a player |
//! | `HOSTING` | nonce `u64`, code (6 ASCII bytes) | the relay, to a host |
//! | `FROM` | slot `u32`, a session packet | the relay, to a host |
//! | `DATA` | a session packet | the relay, to a player |
//! | `GONE` | slot `u32` | the relay, to a host: that player's connection closed |
//! | `ERROR` | reason `u8` | the relay |
//!
//! A host's players are *slots* on the relay: to the host's session each
//! is an [`Addr::Relay`] address, and to a player's session the host is
//! `Addr::Relay(0)`. Every `JOIN` carries the code, so a lost packet never
//! leaves a player half-joined. Replies are never bigger than what asked
//! for them (`HOST` is padded past `HOSTING`), so a spoofed address can't
//! turn a relay into an amplifier.

use std::fmt;
use std::time::Duration;

use crate::transport::{Addr, Transport, MAX_PACKET};

/// The port a relay listens on unless told otherwise (UDP, and TCP for
/// browsers' WebSockets).
pub const RELAY_PORT: u16 = 7778;
/// Bumped when the relay's layouts change.
pub const RELAY_PROTOCOL: u8 = 1;
/// The padded size of a host's `HOST`: more than the relay's answer.
pub const HOST_SIZE: usize = 32;
/// The most a relay adds to a session packet (`TO` / `FROM`'s header).
pub const RELAY_OVERHEAD: usize = 7;

/// What a `HOST` starts with, after its kind.
pub const MAGIC: &[u8; 4] = b"AUTR";
/// Kind: a host asks for (or keeps) its code.
pub const HOST: u8 = 0xA1;
/// Kind: a host's packet for one of its players.
pub const TO: u8 = 0xA2;
/// Kind: a player's packet for the game with a code.
pub const JOIN: u8 = 0xA3;
/// Kind: a host stops.
pub const BYE: u8 = 0xA4;
/// Kind: the relay gives a host its code.
pub const HOSTING: u8 = 0xB1;
/// Kind: a player's packet, for its host.
pub const FROM: u8 = 0xB2;
/// Kind: the host's packet, for a player.
pub const DATA: u8 = 0xB3;
/// Kind: a player's connection to the relay closed.
pub const GONE: u8 = 0xB4;
/// Kind: the relay refuses ([`RelayError`]).
pub const ERROR: u8 = 0xB5;

/// The letters codes use: no `I` or `O`, which look like `1` and `0`.
const LETTERS: &[u8; 24] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";

/// Why a relay refused something, as it travels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelayError {
    /// No game has that code (a typo, or the host stopped).
    NoGame = 1,
    /// The relay has as many games or players as it takes.
    Full = 2,
    /// The host's game closed.
    Closed = 3,
    /// The relay speaks another version of its protocol.
    Protocol = 4,
}

impl RelayError {
    fn from_u8(b: u8) -> Self {
        match b {
            1 => Self::NoGame,
            2 => Self::Full,
            3 => Self::Closed,
            _ => Self::Protocol,
        }
    }
}

impl fmt::Display for RelayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoGame => "no game has that code (check it, or ask the host for theirs)",
            Self::Full => "the relay is full; try again later",
            Self::Closed => "the host's game closed",
            Self::Protocol => "the relay runs another version of AUTOMATA",
        })
    }
}

/// A join code: four letters and two digits, shown `ABCD-12`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct JoinCode(pub(crate) [u8; 6]);

impl JoinCode {
    /// Reads what a player typed: `"ABCD-12"`, `"abcd12"` or `"abcd 12"`.
    /// `None` if it isn't a code.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let chars: Vec<u8> = text
            .trim()
            .bytes()
            .filter(|b| !matches!(b, b'-' | b' '))
            .map(|b| b.to_ascii_uppercase())
            .collect();
        let code: [u8; 6] = chars.try_into().ok()?;
        let ok = code[..4].iter().all(|b| LETTERS.contains(b))
            && code[4..].iter().all(u8::is_ascii_digit);
        ok.then_some(Self(code))
    }

    /// Whether `text` has a code's shape (`ABCD-12`), letters that codes
    /// never use (`I`, `O`) included: [`crate::Session::join_address`]
    /// treats such addresses as codes rather than host names.
    #[must_use]
    pub fn looks_like(text: &str) -> bool {
        let b = text.trim().as_bytes();
        let (letters, digits) = match b.len() {
            6 => (&b[..4], &b[4..]),
            7 if matches!(b[4], b'-' | b' ') => (&b[..4], &b[5..]),
            _ => return false,
        };
        letters.iter().all(u8::is_ascii_alphabetic) && digits.iter().all(u8::is_ascii_digit)
    }

    /// The code for a random number.
    #[cfg_attr(target_os = "emscripten", allow(dead_code))]
    fn from_number(mut n: u64) -> Self {
        let mut code = [0u8; 6];
        for c in &mut code[..4] {
            *c = LETTERS[(n % 24) as usize];
            n /= 24;
        }
        for c in &mut code[4..] {
            *c = b'0' + (n % 10) as u8;
            n /= 10;
        }
        Self(code)
    }
}

impl fmt::Display for JoinCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = String::from_utf8_lossy(&self.0);
        write!(f, "{}-{}", &s[..4], &s[4..])
    }
}

/// `address` with the relay's port when it names none (`"relay.example.com"`
/// becomes `"relay.example.com:7778"`); `ws://` URLs and `memory:` addresses
/// are left as they are.
#[must_use]
pub fn with_relay_port(address: &str) -> String {
    let a = address.trim();
    if a.contains("://") || a.starts_with("memory:") {
        return a.to_string();
    }
    let has_port = if let Some(rest) = a.strip_prefix('[') {
        rest.split_once("]:").is_some()
    } else {
        a.matches(':').count() == 1
    };
    if has_port {
        a.to_string()
    } else if a.contains(':') {
        format!("[{a}]:{RELAY_PORT}") // a bare IPv6 address
    } else {
        format!("{a}:{RELAY_PORT}")
    }
}

/// A player's way to a host through a relay: wraps the transport to the
/// relay. The host is [`Addr::Relay`]`(0)`.
pub struct RelayClient {
    inner: Box<dyn Transport>,
    relay: Addr,
    code: JoinCode,
    refused: Option<RelayError>,
    reported: bool,
}

impl RelayClient {
    /// Packets for the game with `code` go to `relay` through `inner`.
    #[must_use]
    pub fn new(inner: Box<dyn Transport>, relay: Addr, code: JoinCode) -> Self {
        Self {
            inner,
            relay,
            code,
            refused: None,
            reported: false,
        }
    }

    /// Where the host is, to the session.
    #[must_use]
    pub fn server(&self) -> Addr {
        Addr::Relay(0)
    }
}

impl Transport for RelayClient {
    fn send(&mut self, to: Addr, packet: &[u8]) {
        if to != Addr::Relay(0) || packet.len() + RELAY_OVERHEAD > MAX_PACKET {
            return;
        }
        let mut out = Vec::with_capacity(packet.len() + 7);
        out.push(JOIN);
        out.extend_from_slice(&self.code.0);
        out.extend_from_slice(packet);
        self.inner.send(self.relay, &out);
    }

    fn recv(&mut self) -> Option<(Addr, Vec<u8>)> {
        while let Some((from, packet)) = self.inner.recv() {
            if from != self.relay {
                continue;
            }
            match packet.first() {
                Some(&DATA) => return Some((Addr::Relay(0), packet[1..].to_vec())),
                Some(&ERROR) if packet.len() >= 2 => {
                    self.refused.get_or_insert(RelayError::from_u8(packet[1]));
                }
                _ => {}
            }
        }
        None
    }

    fn tick(&mut self, now: Duration) {
        self.inner.tick(now);
    }

    fn port(&self) -> u16 {
        self.inner.port()
    }

    fn closed(&mut self) -> Option<(Addr, String)> {
        if self.reported {
            return None;
        }
        let why = match (self.refused, self.inner.closed()) {
            (Some(e), _) => format!("{} ({})", e, self.code),
            (None, Some((addr, why))) if addr == self.relay => {
                format!("the relay closed the connection ({why})")
            }
            _ => return None,
        };
        self.reported = true;
        Some((Addr::Relay(0), why))
    }
}

#[cfg(not(target_os = "emscripten"))]
pub use server::{Relay, RelayHost};

#[cfg(not(target_os = "emscripten"))]
mod server {
    use std::collections::{HashMap, VecDeque};
    use std::hash::BuildHasher;

    use super::{
        Addr, Duration, JoinCode, RelayError, Transport, BYE, DATA, ERROR, FROM, GONE, HOST,
        HOSTING, HOST_SIZE, JOIN, MAGIC, MAX_PACKET, RELAY_OVERHEAD, RELAY_PROTOCOL, TO,
    };

    /// How often a host says it's still there before it has a code, and
    /// after.
    const HELLO_SOON: Duration = Duration::from_millis(500);
    const HELLO: Duration = Duration::from_secs(2);
    /// How long a host waits for the relay to answer at all.
    const ANSWER: Duration = Duration::from_secs(5);
    /// A host that hears nothing from its relay for this long has lost it.
    const LOST: Duration = Duration::from_secs(15);
    /// A relay forgets a host it hasn't heard from in this long, and a
    /// player slot idle that long.
    const GAME_TIMEOUT: Duration = Duration::from_secs(15);
    const SLOT_TIMEOUT: Duration = Duration::from_secs(30);
    /// What one relay takes at most.
    pub(crate) const MAX_GAMES: usize = 4096;
    pub(crate) const MAX_SLOTS: usize = 256;

    /// A host's side of a relay: wraps the transport to the relay, gets a
    /// [`JoinCode`] ([`Transport::join_code`]) and gives each player who
    /// joins with it an [`Addr::Relay`] address.
    pub struct RelayHost {
        inner: Box<dyn Transport>,
        relay: Addr,
        name: String,
        nonce: u64,
        code: Option<JoinCode>,
        now: Duration,
        started: Option<Duration>,
        last_hello: Option<Duration>,
        last_heard: Duration,
        gone: VecDeque<(Addr, String)>,
        failed: Option<String>,
    }

    impl RelayHost {
        /// Hosts through `relay` (`name`: how to say which relay, in
        /// errors) over `inner`.
        #[must_use]
        pub fn new(inner: Box<dyn Transport>, relay: Addr, name: &str) -> Self {
            let nonce =
                std::collections::hash_map::RandomState::new().hash_one((relay, inner.port())) | 1;
            Self {
                inner,
                relay,
                name: name.to_string(),
                nonce,
                code: None,
                now: Duration::ZERO,
                started: None,
                last_hello: None,
                last_heard: Duration::ZERO,
                gone: VecDeque::new(),
                failed: None,
            }
        }

        fn hello(&mut self) {
            let mut p = vec![0u8; HOST_SIZE];
            p[0] = HOST;
            p[1..5].copy_from_slice(MAGIC);
            p[5] = RELAY_PROTOCOL;
            p[6..14].copy_from_slice(&self.nonce.to_le_bytes());
            self.inner.send(self.relay, &p);
            self.last_hello = Some(self.now);
        }
    }

    impl Transport for RelayHost {
        fn send(&mut self, to: Addr, packet: &[u8]) {
            let Addr::Relay(slot) = to else { return };
            if slot == 0 || packet.len() + RELAY_OVERHEAD > MAX_PACKET {
                return;
            }
            let mut out = Vec::with_capacity(packet.len() + 5);
            out.push(TO);
            out.extend_from_slice(&slot.to_le_bytes());
            out.extend_from_slice(packet);
            self.inner.send(self.relay, &out);
        }

        fn recv(&mut self) -> Option<(Addr, Vec<u8>)> {
            while let Some((from, p)) = self.inner.recv() {
                if from != self.relay || p.is_empty() {
                    continue;
                }
                let slot = || u32::from_le_bytes([p[1], p[2], p[3], p[4]]);
                match p[0] {
                    FROM if p.len() >= 5 => {
                        self.last_heard = self.now;
                        return Some((Addr::Relay(slot()), p[5..].to_vec()));
                    }
                    HOSTING if p.len() >= 15 && p[1..9] == self.nonce.to_le_bytes() => {
                        self.last_heard = self.now;
                        let code = JoinCode(p[9..15].try_into().unwrap_or_default());
                        if self.code.is_some_and(|c| c != code) {
                            // The relay restarted and forgot us: the old
                            // code no longer works, so the game is over.
                            self.failed.get_or_insert_with(|| {
                                format!("lost the relay at {} (it restarted)", self.name)
                            });
                        }
                        self.code.get_or_insert(code);
                    }
                    GONE if p.len() >= 5 => {
                        self.gone.push_back((Addr::Relay(slot()), "left".into()));
                    }
                    ERROR if p.len() >= 2 => {
                        let e = RelayError::from_u8(p[1]);
                        self.failed.get_or_insert_with(|| match e {
                            RelayError::Full => {
                                format!("the relay at {} is full; try again later", self.name)
                            }
                            e => format!("the relay at {} refused: {e}", self.name),
                        });
                    }
                    _ => {}
                }
            }
            None
        }

        fn tick(&mut self, now: Duration) {
            self.now = now;
            self.inner.tick(now);
            let started = *self.started.get_or_insert(now);
            if self.failed.is_some() {
                return;
            }
            let every = if self.code.is_some() {
                HELLO
            } else {
                HELLO_SOON
            };
            if self
                .last_hello
                .is_none_or(|t| now.saturating_sub(t) >= every)
            {
                self.hello();
            }
            if self.code.is_none() && now.saturating_sub(started) > ANSWER {
                self.failed = Some(format!("the relay at {} didn't answer", self.name));
            } else if self.code.is_some() && now.saturating_sub(self.last_heard) > LOST {
                self.failed = Some(format!("lost the relay at {}", self.name));
            }
        }

        fn port(&self) -> u16 {
            self.inner.port()
        }

        fn closed(&mut self) -> Option<(Addr, String)> {
            if let Some((addr, why)) = self.inner.closed() {
                if addr == self.relay {
                    self.failed.get_or_insert_with(|| {
                        format!("the relay at {} closed the connection ({why})", self.name)
                    });
                }
            }
            self.gone.pop_front()
        }

        fn failed(&mut self) -> Option<String> {
            let why = self.failed.clone()?;
            Some(if self.code.is_none() {
                format!("couldn't host: {why}")
            } else {
                why
            })
        }

        fn join_code(&self) -> Option<String> {
            self.code.map(|c| c.to_string())
        }
    }

    impl Drop for RelayHost {
        fn drop(&mut self) {
            for _ in 0..3 {
                self.inner.send(self.relay, &[BYE]);
            }
        }
    }

    struct Slot {
        addr: Addr,
        last: Duration,
    }

    struct Game {
        host: Addr,
        nonce: u64,
        last: Duration,
        next_slot: u32,
        slots: HashMap<u32, Slot>,
    }

    /// The relay server (`automata-cli relay`): hands out join codes and
    /// passes packets between hosts and their players. Call
    /// [`Relay::update`] often (every millisecond or so: what arrives
    /// waits for it).
    pub struct Relay {
        link: Box<dyn Transport>,
        keys: std::collections::hash_map::RandomState,
        games: HashMap<JoinCode, Game>,
        host_of: HashMap<Addr, JoinCode>,
        players: HashMap<Addr, (JoinCode, u32)>,
        now: Duration,
        made: u64,
        log: Vec<String>,
    }

    impl Relay {
        /// A relay on `link`.
        #[must_use]
        pub fn new(link: Box<dyn Transport>) -> Self {
            Self {
                link,
                keys: std::collections::hash_map::RandomState::new(),
                games: HashMap::new(),
                host_of: HashMap::new(),
                players: HashMap::new(),
                now: Duration::ZERO,
                made: 0,
                log: Vec::new(),
            }
        }

        /// A relay on UDP `port` and WebSockets on the same TCP port
        /// (every interface; `0`: a free port).
        ///
        /// # Errors
        ///
        /// The UDP socket's error, such as the port being in use.
        pub fn bind(port: u16) -> std::io::Result<Self> {
            Ok(Self::new(Box::new(crate::HostTransport::bind(port)?)))
        }

        /// The port it listens on.
        #[must_use]
        pub fn port(&self) -> u16 {
            self.link.port()
        }

        /// Games being hosted through it.
        #[must_use]
        pub fn games(&self) -> usize {
            self.games.len()
        }

        /// Players connected through it (hosts not counted).
        #[must_use]
        pub fn players(&self) -> usize {
            self.players.len()
        }

        /// What happened since the last call, for a log: games opening and
        /// closing.
        pub fn take_log(&mut self) -> Vec<String> {
            std::mem::take(&mut self.log)
        }

        fn error(&mut self, to: Addr, e: RelayError) {
            self.link.send(to, &[ERROR, e as u8]);
        }

        fn new_code(&mut self) -> JoinCode {
            loop {
                self.made += 1;
                let code = JoinCode::from_number(self.keys.hash_one((self.made, self.now)));
                if !self.games.contains_key(&code) {
                    return code;
                }
            }
        }

        fn close(&mut self, code: JoinCode, why: &str) {
            let Some(game) = self.games.remove(&code) else {
                return;
            };
            self.host_of.remove(&game.host);
            for slot in game.slots.values() {
                self.players.remove(&slot.addr);
                self.link
                    .send(slot.addr, &[ERROR, RelayError::Closed as u8]);
            }
            self.log.push(format!(
                "game {code} closed ({why}); {} open",
                self.games.len()
            ));
        }

        fn on_host(&mut self, from: Addr, p: &[u8]) {
            if p.len() < HOST_SIZE || &p[1..5] != MAGIC {
                return;
            }
            if p[5] != RELAY_PROTOCOL {
                self.error(from, RelayError::Protocol);
                return;
            }
            let nonce = u64::from_le_bytes(p[6..14].try_into().unwrap_or_default());
            let code = match self.host_of.get(&from).copied() {
                Some(code) if self.games.get(&code).is_some_and(|g| g.nonce == nonce) => code,
                old => {
                    if let Some(old) = old {
                        self.close(old, "the host started again");
                    }
                    if self.games.len() >= MAX_GAMES {
                        self.error(from, RelayError::Full);
                        return;
                    }
                    let code = self.new_code();
                    self.games.insert(
                        code,
                        Game {
                            host: from,
                            nonce,
                            last: self.now,
                            next_slot: 1,
                            slots: HashMap::new(),
                        },
                    );
                    self.host_of.insert(from, code);
                    self.log
                        .push(format!("game {code} opened; {} open", self.games.len()));
                    code
                }
            };
            if let Some(g) = self.games.get_mut(&code) {
                g.last = self.now;
            }
            let mut reply = Vec::with_capacity(15);
            reply.push(HOSTING);
            reply.extend_from_slice(&nonce.to_le_bytes());
            reply.extend_from_slice(&code.0);
            self.link.send(from, &reply);
        }

        fn on_to(&mut self, from: Addr, p: &[u8]) {
            if p.len() < 5 {
                return;
            }
            let Some(game) = self.host_of.get(&from).and_then(|c| self.games.get_mut(c)) else {
                return;
            };
            game.last = self.now;
            let slot = u32::from_le_bytes([p[1], p[2], p[3], p[4]]);
            if let Some(s) = game.slots.get(&slot) {
                let to = s.addr;
                let mut out = Vec::with_capacity(p.len() - 4);
                out.push(DATA);
                out.extend_from_slice(&p[5..]);
                self.link.send(to, &out);
            }
        }

        fn on_join(&mut self, from: Addr, p: &[u8]) {
            let Some(code) = p.get(1..7).and_then(|c| <[u8; 6]>::try_from(c).ok()) else {
                return;
            };
            let code = JoinCode(code);
            let slot = match self.players.get(&from).copied() {
                Some((c, slot)) if c == code => slot,
                old => {
                    if let Some((c, slot)) = old {
                        self.leave(from, c, slot);
                    }
                    let Some(game) = self.games.get_mut(&code) else {
                        self.error(from, RelayError::NoGame);
                        return;
                    };
                    if game.slots.len() >= MAX_SLOTS {
                        self.error(from, RelayError::Full);
                        return;
                    }
                    let slot = game.next_slot;
                    game.next_slot = game.next_slot.wrapping_add(1).max(1);
                    game.slots.insert(
                        slot,
                        Slot {
                            addr: from,
                            last: self.now,
                        },
                    );
                    self.players.insert(from, (code, slot));
                    slot
                }
            };
            let Some(game) = self.games.get_mut(&code) else {
                return;
            };
            if let Some(s) = game.slots.get_mut(&slot) {
                s.last = self.now;
            }
            if p.len() > 7 {
                let mut out = Vec::with_capacity(p.len() - 2);
                out.push(FROM);
                out.extend_from_slice(&slot.to_le_bytes());
                out.extend_from_slice(&p[7..]);
                let host = game.host;
                self.link.send(host, &out);
            }
        }

        /// A player's connection is gone: frees its slot and tells the
        /// host.
        fn leave(&mut self, addr: Addr, code: JoinCode, slot: u32) {
            self.players.remove(&addr);
            if let Some(game) = self.games.get_mut(&code) {
                game.slots.remove(&slot);
                let host = game.host;
                let mut out = vec![GONE];
                out.extend_from_slice(&slot.to_le_bytes());
                self.link.send(host, &out);
            }
        }

        /// Passes on what arrived and forgets the silent, at time `now`.
        pub fn update(&mut self, now: Duration) {
            self.now = now;
            self.link.tick(now);
            let mut budget = 4096; // then let the caller breathe
            while budget > 0 {
                let Some((from, p)) = self.link.recv() else {
                    break;
                };
                budget -= 1;
                match p.first() {
                    Some(&HOST) => self.on_host(from, &p),
                    Some(&TO) => self.on_to(from, &p),
                    Some(&JOIN) => self.on_join(from, &p),
                    Some(&BYE) => {
                        if let Some(code) = self.host_of.get(&from).copied() {
                            self.close(code, "the host stopped");
                        }
                    }
                    _ => {}
                }
            }
            while let Some((addr, _why)) = self.link.closed() {
                if let Some(code) = self.host_of.get(&addr).copied() {
                    self.close(code, "the host's connection closed");
                } else if let Some((code, slot)) = self.players.get(&addr).copied() {
                    self.leave(addr, code, slot);
                }
            }
            let quiet: Vec<JoinCode> = self
                .games
                .iter()
                .filter(|(_, g)| now.saturating_sub(g.last) > GAME_TIMEOUT)
                .map(|(c, _)| *c)
                .collect();
            for code in quiet {
                self.close(code, "the host went quiet");
            }
            let idle: Vec<(Addr, JoinCode, u32)> = self
                .games
                .iter()
                .flat_map(|(c, g)| {
                    g.slots
                        .iter()
                        .filter(|(_, s)| now.saturating_sub(s.last) > SLOT_TIMEOUT)
                        .map(|(n, s)| (s.addr, *c, *n))
                })
                .collect();
            for (addr, code, slot) in idle {
                self.leave(addr, code, slot);
            }
        }

        /// Runs until `stop` is set, printing what [`Relay::take_log`]
        /// says with `log`.
        pub fn run(&mut self, stop: &std::sync::atomic::AtomicBool, log: &mut dyn FnMut(&str)) {
            let start = std::time::Instant::now();
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                self.update(start.elapsed());
                for line in self.take_log() {
                    log(&line);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_read_the_way_people_type_them() {
        let c = JoinCode::parse("abcd-12").unwrap();
        assert_eq!(c.to_string(), "ABCD-12");
        assert_eq!(JoinCode::parse(" ABCD12 "), Some(c));
        assert_eq!(JoinCode::parse("abcd 12"), Some(c));
        assert_eq!(JoinCode::parse("ABIO-12"), None, "I and O are never used");
        assert!(JoinCode::looks_like("ABIO-12"));
        assert_eq!(JoinCode::parse("ABC-123"), None);
        assert!(!JoinCode::looks_like("example.com"));
        assert!(!JoinCode::looks_like("abcd-12.example.com"));
        assert!(!JoinCode::looks_like("ABCD-123"));
        for n in [0, 1, u64::MAX, 0x1234_5678_9ABC] {
            let code = JoinCode::from_number(n);
            assert_eq!(JoinCode::parse(&code.to_string()), Some(code));
        }
    }

    #[test]
    fn relay_addresses_get_the_relay_port() {
        assert_eq!(
            with_relay_port("relay.example.com"),
            "relay.example.com:7778"
        );
        assert_eq!(
            with_relay_port("relay.example.com:9000"),
            "relay.example.com:9000"
        );
        assert_eq!(with_relay_port("10.0.0.2"), "10.0.0.2:7778");
        assert_eq!(with_relay_port("::1"), "[::1]:7778");
        assert_eq!(with_relay_port("[::1]:9000"), "[::1]:9000");
        assert_eq!(with_relay_port("memory:7790"), "memory:7790");
        assert_eq!(
            with_relay_port("wss://relay.example.com"),
            "wss://relay.example.com"
        );
    }
}
