//! Finding games on the local network (ROADMAP F1e).
//!
//! A [`LanSearch`] asks every game server on the LAN to say who it is: it
//! broadcasts a small question (`DISCOVER`, see [`crate::wire`]) to the
//! game ports [`DEFAULT_PORT`] to `DEFAULT_PORT + LAN_PORTS - 1`, about
//! once a second, and to the same ports on this machine. A hosting
//! [`crate::Session`] answers on its game socket (no second socket, no
//! extra port to open) when the question is for its game, with its name,
//! players and whether it's a dedicated server. Games that stop answering
//! drop off the list after a few seconds.
//!
//! Only games hosted on one of those ports can be found: `ctx.net.host()`
//! uses [`DEFAULT_PORT`] unless told otherwise. A game on another port is
//! still joined by its address.

use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::hash::BuildHasher;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use crate::session::DEFAULT_PORT;
use crate::transport::{Addr, MemoryNetwork, Transport, UdpTransport};
use crate::wire::{
    stable_hash, Reader, Writer, DISCOVER, DISCOVER_SIZE, INFO, INFO_DEDICATED, MAGIC, PROTOCOL,
};

/// How many game ports a LAN search asks, from [`DEFAULT_PORT`] up.
pub const LAN_PORTS: u16 = 10;

/// How often a search asks again.
const ASK_EVERY: Duration = Duration::from_secs(1);

/// A game that hasn't answered for this long is off the list.
const FORGET_AFTER: Duration = Duration::from_millis(3500);

/// A game found on the local network.
#[derive(Clone, Debug, PartialEq)]
pub struct LanGame {
    /// Where to join it (pass it to `Session::join_address` as text).
    pub address: Addr,
    /// The server's name: the host's player name, or a dedicated server's
    /// name.
    pub name: String,
    /// Players in it now.
    pub players: u16,
    /// The most it takes.
    pub max_players: u16,
    /// Whether the server is a dedicated server (not a player itself).
    pub dedicated: bool,
    /// Whether it runs the same version as you (otherwise joining is
    /// refused with "wrong version").
    pub compatible: bool,
    /// The time it took to answer, in seconds.
    pub ping: f64,
}

impl LanGame {
    /// Whether there's room for one more player.
    #[must_use]
    pub fn open(&self) -> bool {
        self.players < self.max_players
    }
}

struct Found {
    game: LanGame,
    seen: Duration,
}

/// See the module docs.
pub struct LanSearch {
    link: Box<dyn Transport>,
    targets: Vec<Addr>,
    game: u64,
    version: u64,
    keys: RandomState,
    now: Duration,
    /// The current question: its nonce and when it was sent.
    asked: Option<(u64, Duration)>,
    /// The one before it (answers can arrive after the next question).
    before: Option<(u64, Duration)>,
    found: HashMap<u64, Found>,
}

impl LanSearch {
    /// A search for `game` (`build.ron`'s name) that sends its questions
    /// through `transport` to `targets`.
    #[must_use]
    pub fn new(
        transport: Box<dyn Transport>,
        targets: Vec<Addr>,
        game: &str,
        version: &str,
    ) -> Self {
        Self {
            link: transport,
            targets,
            game: stable_hash(game),
            version: stable_hash(version),
            keys: RandomState::new(),
            now: Duration::ZERO,
            asked: None,
            before: None,
            found: HashMap::new(),
        }
    }

    /// A search over UDP: a broadcast to the LAN, plus this machine, on
    /// the [`LAN_PORTS`] game ports.
    ///
    /// # Errors
    ///
    /// The socket error.
    pub fn udp(game: &str, version: &str) -> io::Result<Self> {
        let link = UdpTransport::broadcast()?;
        let mut targets = Vec::new();
        for port in lan_ports() {
            targets.push(Addr::Udp(SocketAddr::from((Ipv4Addr::BROADCAST, port))));
            targets.push(Addr::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, port))));
        }
        Ok(Self::new(Box::new(link), targets, game, version))
    }

    /// A search of the in-process network `net` (tests), on the
    /// [`LAN_PORTS`] game ports.
    ///
    /// # Errors
    ///
    /// When `net` has no free port for the search.
    pub fn memory(net: &MemoryNetwork, game: &str, version: &str) -> io::Result<Self> {
        let link = net.bind(0)?;
        let targets = lan_ports().map(Addr::Memory).collect();
        Ok(Self::new(Box::new(link), targets, game, version))
    }

    /// Advances the clock by `dt`, takes in answers, forgets games that
    /// went quiet, and asks again when it's time.
    pub fn update(&mut self, dt: Duration) {
        self.now += dt;
        let now = self.now;
        self.link.tick(now);
        while let Some((from, packet)) = self.link.recv() {
            self.answer(from, &packet);
        }
        self.found
            .retain(|_, f| now.saturating_sub(f.seen) <= FORGET_AFTER);
        let due = self
            .asked
            .is_none_or(|(_, at)| now.saturating_sub(at) >= ASK_EVERY);
        if due {
            let nonce = self.keys.hash_one(now) | 1;
            let question = Writer::kind(DISCOVER)
                .bytes(MAGIC)
                .u16(PROTOCOL)
                .u64(self.game)
                .u64(self.version)
                .u64(nonce)
                .pad_to(DISCOVER_SIZE)
                .0;
            for to in &self.targets {
                self.link.send(*to, &question);
            }
            self.before = self.asked.replace((nonce, now));
        }
    }

    fn answer(&mut self, from: Addr, packet: &[u8]) {
        let mut r = Reader::new(packet);
        if r.u8() != Some(INFO) {
            return;
        }
        let (
            Some(nonce),
            Some(protocol),
            Some(game),
            Some(version),
            Some(instance),
            Some(players),
            Some(max_players),
            Some(flags),
            Some(name),
        ) = (
            r.u64(),
            r.u16(),
            r.u64(),
            r.u64(),
            r.u64(),
            r.u16(),
            r.u16(),
            r.u8(),
            r.str8(),
        )
        else {
            return;
        };
        let Some(asked_at) = [self.asked, self.before]
            .into_iter()
            .flatten()
            .find(|(n, _)| *n == nonce)
            .map(|(_, at)| at)
        else {
            return; // not an answer to us
        };
        if game != self.game {
            return;
        }
        let ping = self.now.saturating_sub(asked_at).as_secs_f64();
        let game = LanGame {
            address: from,
            name,
            players,
            max_players,
            dedicated: flags & INFO_DEDICATED != 0,
            compatible: protocol == PROTOCOL && version == self.version,
            ping,
        };
        match self.found.get_mut(&instance) {
            // The same server by another address: keep the first, update
            // the rest.
            Some(f) => {
                let address = f.game.address;
                f.game = LanGame { address, ..game };
                f.seen = self.now;
            }
            None => {
                self.found.insert(
                    instance,
                    Found {
                        game,
                        seen: self.now,
                    },
                );
            }
        }
    }

    /// The games found, those you can join first, then by name.
    #[must_use]
    pub fn games(&self) -> Vec<LanGame> {
        let mut out: Vec<LanGame> = self.found.values().map(|f| f.game.clone()).collect();
        out.sort_by(|a, b| {
            (!a.compatible, &a.name, a.address.to_string()).cmp(&(
                !b.compatible,
                &b.name,
                b.address.to_string(),
            ))
        });
        out
    }
}

/// The game ports a LAN search asks.
fn lan_ports() -> impl Iterator<Item = u16> {
    (0..LAN_PORTS).filter_map(|i| DEFAULT_PORT.checked_add(i))
}
