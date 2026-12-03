//! Steam networking (ROADMAP F1h): a game's packets carried by Steam.
//!
//! The engine can't call Steam itself (it's bound from Python through
//! `ctypes`, see `automata.steam`), so a session hosted or joined over
//! Steam goes through a [`SteamLink`]: the session's [`SteamTransport`]
//! queues packets for Steam users ([`Addr::Steam`], by 64-bit Steam ID),
//! and the game's Steam binding takes them each frame
//! ([`SteamLink::take`]) and sends them with
//! `ISteamNetworkingMessages::SendMessageToUser`, hands back what arrived
//! ([`SteamLink::deliver`]) and the sessions Steam gave up on
//! ([`SteamLink::failed`]). Steam finds the way between the two players
//! (peer to peer, or through its relays when that fails) and encrypts it,
//! so nobody opens a port.
//!
//! The session's own handshake runs on top as on any transport: a player
//! of another game, or another version, is refused the same way.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::transport::{Addr, Transport, MAX_PACKET};

/// Packets kept for Steam that the binding hasn't taken (more are lost,
/// as on a full network).
const MAX_OUTBOX: usize = 4096;
/// Packets kept that the session hasn't read.
const MAX_INBOX: usize = 4096;

#[derive(Default)]
struct Queues {
    outbox: VecDeque<(u64, Vec<u8>)>,
    inbox: VecDeque<(u64, Vec<u8>)>,
    closed: VecDeque<(u64, String)>,
}

/// The way between a session and the game's Steam binding: clones share
/// the same queues. See the module docs.
#[derive(Clone, Default)]
pub struct SteamLink {
    me: u64,
    queues: Arc<Mutex<Queues>>,
}

impl SteamLink {
    /// A link for the Steam user `me` (this machine's Steam ID).
    #[must_use]
    pub fn new(me: u64) -> Self {
        Self {
            me,
            queues: Arc::default(),
        }
    }

    fn queues(&self) -> MutexGuard<'_, Queues> {
        self.queues.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// This machine's Steam ID.
    #[must_use]
    pub fn me(&self) -> u64 {
        self.me
    }

    /// The packets to send since the last call: `(steam_id, bytes)`, in
    /// order.
    #[must_use]
    pub fn take(&self) -> Vec<(u64, Vec<u8>)> {
        self.queues().outbox.drain(..).collect()
    }

    /// A packet arrived from the Steam user `from`. Ignored when bigger
    /// than a packet.
    pub fn deliver(&self, from: u64, packet: &[u8]) {
        if packet.len() > MAX_PACKET {
            return;
        }
        let mut q = self.queues();
        if q.inbox.len() < MAX_INBOX {
            q.inbox.push_back((from, packet.to_vec()));
        }
    }

    /// Steam gave up on the session with `user` (they went offline, or
    /// Steam couldn't reach them), for `reason`.
    pub fn failed(&self, user: u64, reason: &str) {
        let reason = match reason.trim() {
            "" => "the Steam connection failed",
            r => r,
        };
        self.queues().closed.push_back((user, reason.to_string()));
    }

    /// Forgets the sessions Steam gave up on (a new game starts).
    pub(crate) fn forget_closed(&self) {
        self.queues().closed.clear();
    }

    /// A transport that sends and receives through this link.
    #[must_use]
    pub fn transport(&self) -> SteamTransport {
        SteamTransport { link: self.clone() }
    }
}

impl std::fmt::Debug for SteamLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SteamLink({})", self.me)
    }
}

/// A [`Transport`] over Steam, through a [`SteamLink`]. Its addresses are
/// [`Addr::Steam`].
pub struct SteamTransport {
    link: SteamLink,
}

impl Transport for SteamTransport {
    fn send(&mut self, to: Addr, packet: &[u8]) {
        let Addr::Steam(user) = to else {
            return;
        };
        if packet.len() > MAX_PACKET {
            return;
        }
        let mut q = self.link.queues();
        if q.outbox.len() < MAX_OUTBOX {
            q.outbox.push_back((user, packet.to_vec()));
        }
    }

    fn recv(&mut self) -> Option<(Addr, Vec<u8>)> {
        let (from, packet) = self.link.queues().inbox.pop_front()?;
        Some((Addr::Steam(from), packet))
    }

    fn port(&self) -> u16 {
        0
    }

    fn closed(&mut self) -> Option<(Addr, String)> {
        let mut q = self.link.queues();
        if !q.inbox.is_empty() {
            return None; // what arrived first is read first
        }
        let (user, why) = q.closed.pop_front()?;
        Some((Addr::Steam(user), why))
    }
}
