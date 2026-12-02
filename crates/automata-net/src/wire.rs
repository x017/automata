//! Byte layouts: the handshake packets every datagram starts with, and the
//! session's messages inside renet's channels. All numbers little-endian.
//!
//! Datagrams (first byte):
//!
//! | Kind | Layout | Sent by |
//! |---|---|---|
//! | `REQUEST` | magic, protocol `u16`, game `u64`, version `u64`, nonce `u64`, zero padding to [`REQUEST_SIZE`] | client |
//! | `CHALLENGE` | nonce `u64`, cookie `u64` | server |
//! | `RESPONSE` | game, version, nonce, cookie, name (`u8` length + UTF-8) | client |
//! | `ACCEPT` | nonce `u64`, player id `u64` | server |
//! | `DENY` | nonce `u64`, reason `u8` | server |
//! | `DATA` | a renet packet | both |
//! | `KEEPALIVE` | nothing | both |
//! | `DISCONNECT` | reason `u8` | both |
//! | `DISCOVER` | magic, protocol `u16`, game `u64`, version `u64`, nonce `u64`, zero padding to [`DISCOVER_SIZE`] | a LAN search |
//! | `INFO` | nonce `u64`, protocol `u16`, game `u64`, version `u64`, instance `u64`, players `u16`, max players `u16`, flags `u8` (1: dedicated), name (`u8` length + UTF-8) | server |
//!
//! A request is padded to be bigger than the challenge it gets, so a
//! spoofed source address can't turn the server into an amplifier, and the
//! cookie (a keyed hash of the address and nonce) proves the client can
//! receive at the address it claims before the server keeps any state.
//! A LAN search's `DISCOVER` is likewise padded past the biggest `INFO`.
//! Servers only answer searches for their own game; `instance` is random
//! per hosted game, so a search that reaches one server by two addresses
//! (its LAN address and the loopback) lists it once.

use crate::session::Target;

pub(crate) const MAGIC: &[u8; 4] = b"AUTM";
/// Bumped when these layouts change; mismatched sides refuse each other.
pub const PROTOCOL: u16 = 2;
/// The padded size of a connection request.
pub(crate) const REQUEST_SIZE: usize = 64;

pub(crate) const REQUEST: u8 = 1;
pub(crate) const CHALLENGE: u8 = 2;
pub(crate) const RESPONSE: u8 = 3;
pub(crate) const ACCEPT: u8 = 4;
pub(crate) const DENY: u8 = 5;
pub(crate) const DATA: u8 = 6;
pub(crate) const KEEPALIVE: u8 = 7;
pub(crate) const DISCONNECT: u8 = 8;
pub(crate) const DISCOVER: u8 = 9;
pub(crate) const INFO: u8 = 10;
/// The padded size of a LAN search's question: more than the largest
/// answer (`INFO` with a 32-byte name is 73 bytes).
pub(crate) const DISCOVER_SIZE: usize = 96;
/// `INFO` flag: the server isn't a player (a dedicated server).
pub(crate) const INFO_DEDICATED: u8 = 1;

/// Why a connection ended or was refused, as it travels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reason {
    Left = 0,
    Full = 1,
    WrongGame = 2,
    WrongVersion = 3,
    TimedOut = 4,
    Error = 5,
    Kicked = 6,
    Closed = 7,
}

impl Reason {
    pub(crate) fn from_byte(b: u8) -> Self {
        match b {
            0 => Self::Left,
            1 => Self::Full,
            2 => Self::WrongGame,
            3 => Self::WrongVersion,
            4 => Self::TimedOut,
            6 => Self::Kicked,
            7 => Self::Closed,
            _ => Self::Error,
        }
    }

    /// What scripts see (`net:disconnected`'s and `net:player_left`'s
    /// `reason`).
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Full => "full",
            Self::WrongGame => "wrong game",
            Self::WrongVersion => "wrong version",
            Self::TimedOut => "timed out",
            Self::Error => "connection error",
            Self::Kicked => "kicked",
            Self::Closed => "server closed",
        }
    }
}

/// FNV-1a: a hash that's the same on every machine (unlike std's), for
/// game names and versions.
pub(crate) fn stable_hash(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Builds a packet or message.
#[derive(Default)]
pub(crate) struct Writer(pub(crate) Vec<u8>);

impl Writer {
    pub(crate) fn kind(kind: u8) -> Self {
        Self(vec![kind])
    }

    pub(crate) fn u8(mut self, v: u8) -> Self {
        self.0.push(v);
        self
    }

    pub(crate) fn u16(mut self, v: u16) -> Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }

    pub(crate) fn u32(mut self, v: u32) -> Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }

    pub(crate) fn u64(mut self, v: u64) -> Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }

    pub(crate) fn bytes(mut self, v: &[u8]) -> Self {
        self.0.extend_from_slice(v);
        self
    }

    /// Text of at most 255 bytes (callers keep it shorter).
    pub(crate) fn str8(self, v: &str) -> Self {
        let b = &v.as_bytes()[..v.len().min(255)];
        #[allow(clippy::cast_possible_truncation)]
        self.u8(b.len() as u8).bytes(b)
    }

    pub(crate) fn blob(self, v: &[u8]) -> Self {
        #[allow(clippy::cast_possible_truncation)]
        self.u32(v.len() as u32).bytes(v)
    }

    pub(crate) fn pad_to(mut self, len: usize) -> Self {
        if self.0.len() < len {
            self.0.resize(len, 0);
        }
        self
    }

    pub(crate) fn target(self, t: Target) -> Self {
        match t {
            Target::Server => self.u8(0),
            Target::All => self.u8(1),
            Target::Others => self.u8(2),
            Target::Player(id) => self.u8(3).u64(id),
        }
    }
}

/// Reads a packet or message; every read is `None` past the end.
pub(crate) struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(b: &'a [u8]) -> Self {
        Self { b, at: 0 }
    }

    pub(crate) fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let s = self.b.get(self.at..end)?;
        self.at = end;
        Some(s)
    }

    pub(crate) fn rest(&mut self) -> &'a [u8] {
        let s = &self.b[self.at.min(self.b.len())..];
        self.at = self.b.len();
        s
    }

    pub(crate) fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    pub(crate) fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }

    pub(crate) fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap_or_default()))
    }

    pub(crate) fn u64(&mut self) -> Option<u64> {
        self.take(8)
            .map(|b| u64::from_le_bytes(b.try_into().unwrap_or_default()))
    }

    pub(crate) fn i64(&mut self) -> Option<i64> {
        self.take(8)
            .map(|b| i64::from_le_bytes(b.try_into().unwrap_or_default()))
    }

    pub(crate) fn f32(&mut self) -> Option<f32> {
        self.u32().map(f32::from_bits)
    }

    pub(crate) fn f64(&mut self) -> Option<f64> {
        self.u64().map(f64::from_bits)
    }

    pub(crate) fn str16(&mut self) -> Option<String> {
        let n = self.u16()?;
        let b = self.take(usize::from(n))?;
        Some(String::from_utf8_lossy(b).into_owned())
    }

    pub(crate) fn done(&self) -> bool {
        self.at >= self.b.len()
    }

    pub(crate) fn str8(&mut self) -> Option<String> {
        let n = self.u8()?;
        let b = self.take(usize::from(n))?;
        Some(String::from_utf8_lossy(b).into_owned())
    }

    pub(crate) fn blob(&mut self) -> Option<&'a [u8]> {
        let n = self.u32()?;
        self.take(usize::try_from(n).ok()?)
    }

    pub(crate) fn target(&mut self) -> Option<Target> {
        Some(match self.u8()? {
            0 => Target::Server,
            1 => Target::All,
            2 => Target::Others,
            3 => Target::Player(self.u64()?),
            _ => return None,
        })
    }
}

// --- the session's messages, inside renet channels -----------------------

const WELCOME: u8 = 1;
const JOINED: u8 = 2;
const LEFT: u8 = 3;
const USER: u8 = 4;
const SYS: u8 = 5;

/// A message between sessions (inside a renet channel).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum App {
    /// Server to a new client: its id and everyone present (itself too).
    Welcome {
        me: u64,
        players: Vec<(u64, String)>,
    },
    /// Server to clients: someone joined.
    Joined { id: u64, name: String },
    /// Server to clients: someone left, and why.
    Left { id: u64, reason: String },
    /// A script's message. `from` is overwritten by the server with the
    /// real sender, so clients can't pretend to be each other.
    User {
        from: u64,
        to: Target,
        name: String,
        data: Vec<u8>,
    },
    /// Engine traffic (replication, `automata_core::net`): between the
    /// server and one client, never forwarded or shown to scripts.
    Sys { data: Vec<u8> },
}

impl App {
    pub(crate) fn encode(&self) -> Vec<u8> {
        match self {
            App::Welcome { me, players } => {
                #[allow(clippy::cast_possible_truncation)]
                let mut w = Writer::kind(WELCOME).u64(*me).u16(players.len() as u16);
                for (id, name) in players {
                    w = w.u64(*id).str8(name);
                }
                w.0
            }
            App::Joined { id, name } => Writer::kind(JOINED).u64(*id).str8(name).0,
            App::Left { id, reason } => Writer::kind(LEFT).u64(*id).str8(reason).0,
            App::User {
                from,
                to,
                name,
                data,
            } => {
                Writer::kind(USER)
                    .u64(*from)
                    .target(*to)
                    .str8(name)
                    .blob(data)
                    .0
            }
            App::Sys { data } => Writer::kind(SYS).blob(data).0,
        }
    }

    pub(crate) fn decode(b: &[u8]) -> Option<Self> {
        let mut r = Reader::new(b);
        Some(match r.u8()? {
            WELCOME => {
                let me = r.u64()?;
                let n = r.u16()?;
                let mut players = Vec::with_capacity(usize::from(n).min(256));
                for _ in 0..n {
                    players.push((r.u64()?, r.str8()?));
                }
                App::Welcome { me, players }
            }
            JOINED => App::Joined {
                id: r.u64()?,
                name: r.str8()?,
            },
            LEFT => App::Left {
                id: r.u64()?,
                reason: r.str8()?,
            },
            USER => App::User {
                from: r.u64()?,
                to: r.target()?,
                name: r.str8()?,
                data: r.blob()?.to_vec(),
            },
            SYS => App::Sys {
                data: r.blob()?.to_vec(),
            },
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip() {
        let all = [
            App::Welcome {
                me: 3,
                players: vec![(1, "Ann".into()), (3, "Bo".into())],
            },
            App::Joined {
                id: 4,
                name: "Cy".into(),
            },
            App::Left {
                id: 4,
                reason: "timed out".into(),
            },
            App::User {
                from: 2,
                to: Target::Player(9),
                name: "chat".into(),
                data: b"{\"t\":1}".to_vec(),
            },
            App::User {
                from: 1,
                to: Target::Others,
                name: String::new(),
                data: Vec::new(),
            },
            App::Sys {
                data: vec![1, 2, 3],
            },
        ];
        for m in all {
            assert_eq!(App::decode(&m.encode()), Some(m));
        }
    }

    #[test]
    fn short_or_unknown_messages_are_refused() {
        let full = App::Joined {
            id: 1,
            name: "x".into(),
        }
        .encode();
        for n in 0..full.len() {
            assert_eq!(App::decode(&full[..n]), None, "cut at {n}");
        }
        assert_eq!(App::decode(&[99]), None);
        // A target kind that doesn't exist.
        assert_eq!(App::decode(&[USER, 0, 0, 0, 0, 0, 0, 0, 0, 7]), None);
    }

    #[test]
    fn hashes_are_stable_and_reasons_named() {
        assert_eq!(stable_hash(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(stable_hash("a"), 0xaf63_dc4c_8601_ec8c);
        assert_ne!(stable_hash("Crate Drop"), stable_hash("Crate drop"));
        for b in 0..=8u8 {
            let r = Reason::from_byte(b);
            assert_ne!(r.text(), "");
            if b != 5 && b != 8 {
                assert_eq!(r as u8, b);
            }
        }
    }
}
