//! A game's network session: offline, hosting (a listen server, or a
//! dedicated one when nobody plays on it), connecting, or a client.
//!
//! The driver calls [`Session::update`] at the start of a frame (packets
//! in, events out) and [`Session::flush`] at the end (packets out), and
//! scripts call [`Session::host`], [`Session::join`], [`Session::send`]
//! and so on in between.

use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fmt;
use std::hash::BuildHasher;
use std::time::Duration;

use renet::{ConnectionConfig, RenetClient, RenetServer};

use crate::conditioner::{Conditioned, LinkConditions};
use crate::lan::{LanGame, LanSearch};
use crate::relay::{JoinCode, RelayClient, RELAY_PORT};
use crate::steam::SteamLink;
use crate::transport::{resolve, Addr, MemoryNetwork, Transport, UdpTransport, MAX_PACKET};
use crate::wire::{
    stable_hash, App, Reader, Reason, Writer, ACCEPT, CHALLENGE, DATA, DENY, DISCONNECT, DISCOVER,
    DISCOVER_SIZE, INFO, INFO_DEDICATED, KEEPALIVE, MAGIC, PROTOCOL, REQUEST, REQUEST_SIZE,
    RESPONSE,
};

/// The port games host on unless they say otherwise.
pub const DEFAULT_PORT: u16 = 7777;
/// The player id of whoever hosts (the server). Offline, you're player 1
/// too, so code that asks "is this mine?" works in single player.
pub const HOST_ID: u64 = 1;
/// The most data one message may carry.
pub const MAX_MESSAGE: usize = 32 * 1024;
/// The most bytes one system message ([`Session::send_system`]) carries.
pub const MAX_SYSTEM_MESSAGE: usize = 512 * 1024;
/// The longest message name, in bytes.
pub const MAX_MESSAGE_NAME: usize = 64;
/// The longest player name, in bytes (longer ones are cut).
pub const MAX_PLAYER_NAME: usize = 32;
/// The most players a game can have (the host included).
pub const MAX_PLAYERS: u16 = 64;

/// How often an unanswered handshake packet is sent again, and how long a
/// quiet connection waits before saying it's still there.
const RESEND: Duration = Duration::from_millis(250);
/// How long joining waits for the server to answer at all.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Goodbyes are sent this many times, since a lost one would leave the
/// other side waiting for a time-out.
const GOODBYES: usize = 3;

const UNRELIABLE: u8 = 0;
const RELIABLE: u8 = 2;

/// Who a message is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// The server (the host). On the host, that's itself.
    Server,
    /// Every player, the sender too.
    All,
    /// Every player but the sender.
    Others,
    /// One player, by id.
    Player(u64),
}

/// What the session is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Not in a network game.
    Offline,
    /// Running the game for others to join (the server).
    Hosting,
    /// Joining: waiting for the server to answer.
    Connecting,
    /// In someone else's game.
    Client,
}

impl Mode {
    /// `"offline"`, `"hosting"`, `"connecting"` or `"client"`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Mode::Offline => "offline",
            Mode::Hosting => "hosting",
            Mode::Connecting => "connecting",
            Mode::Client => "client",
        }
    }
}

/// A player in the game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Player {
    /// The id, unique for the game's life (the host is [`HOST_ID`]; ids
    /// aren't reused when players leave).
    pub id: u64,
    /// The name they gave.
    pub name: String,
}

/// Something that happened, for the driver to hand to scripts (as the
/// `net:*` channels).
#[derive(Clone, Debug, PartialEq)]
pub enum NetEvent {
    /// You're in: hosting started, or the server accepted you. `me` is your
    /// player id. `net:player_joined` follows for everyone present, you
    /// included.
    Connected {
        /// Your player id.
        me: u64,
    },
    /// A player joined (or was already there when you did).
    PlayerJoined {
        /// Their id.
        id: u64,
        /// Their name.
        name: String,
    },
    /// A player left: `"left"`, `"timed out"`, `"kicked"` or `"connection
    /// error"`.
    PlayerLeft {
        /// Their id.
        id: u64,
        /// Their name.
        name: String,
        /// Why.
        reason: String,
    },
    /// You're offline again: `"left"` (you called leave), `"server
    /// closed"`, `"kicked"`, `"timed out"`, `"no answer"`, `"full"`,
    /// `"wrong game"`, `"wrong version"`, `"connection error"`, or a
    /// sentence starting `"couldn't"` when hosting or joining failed.
    Disconnected {
        /// Why.
        reason: String,
    },
    /// A message from a script (`ctx.net.send`).
    Message {
        /// The sender's player id.
        from: u64,
        /// The message's name.
        name: String,
        /// What it carries.
        data: Vec<u8>,
    },
}

/// A mistake in a call (the network itself never raises: its troubles
/// arrive as [`NetEvent::Disconnected`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetError {
    /// The message's data or name is too long.
    TooBig(String),
    /// A value out of range (a port, a player count).
    Invalid(String),
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NetError::TooBig(s) | NetError::Invalid(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for NetError {}

/// Which game this is, so sessions of other games (or other versions of
/// this one) refuse each other, and the player's name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    /// The game's name (`build.ron`'s `name`).
    pub game: String,
    /// The game's version. Players must match the host's exactly.
    pub version: String,
    /// This player's name.
    pub name: String,
}

struct Peer {
    id: u64,
    last_recv: Duration,
    last_send: Duration,
}

struct Host {
    link: Conditioned,
    server: RenetServer,
    keys: RandomState,
    peers: HashMap<Addr, Peer>,
    addr_of: HashMap<u64, Addr>,
    next_id: u64,
    max_players: u16,
    game: u64,
    version: u64,
    /// Random per hosted game: a LAN search that reaches this server by
    /// two addresses lists it once.
    instance: u64,
    /// Not a player: a dedicated server.
    dedicated: bool,
}

struct Client {
    link: Conditioned,
    server: Addr,
    renet: RenetClient,
    nonce: u64,
    cookie: Option<u64>,
    accepted: bool,
    started: Duration,
    last_send: Duration,
    last_recv: Duration,
}

enum Role {
    Offline,
    Host(Box<Host>),
    Client(Box<Client>),
}

/// See the module docs.
pub struct Session {
    identity: Identity,
    role: Role,
    now: Duration,
    timeout: Duration,
    conditions: LinkConditions,
    events: VecDeque<NetEvent>,
    /// System messages received: `(sender, data)`.
    system: VecDeque<(u64, Vec<u8>)>,
    players: BTreeMap<u64, String>,
    me: u64,
    welcomed: bool,
    /// Host as a dedicated server (see [`Session::set_dedicated`]).
    dedicated: bool,
    lan: Option<LanSearch>,
    /// What the LAN search looks for: in memory, game, version.
    lan_for: (bool, String, String),
    /// The relay join codes go through ([`Session::set_relay`]).
    relay: Option<String>,
    /// The way to Steam, for a game hosted or joined over it
    /// ([`Session::host_steam`]). Kept after the game ends, so the
    /// goodbyes still go out.
    steam: Option<SteamLink>,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

fn config() -> ConnectionConfig {
    ConnectionConfig::default()
}

/// A player name without control characters or surrounding spaces, cut
/// to [`MAX_PLAYER_NAME`] bytes.
fn cut_name(name: &str) -> String {
    let mut s: String = name.trim().chars().filter(|c| !c.is_control()).collect();
    if s.len() > MAX_PLAYER_NAME {
        let mut cut = MAX_PLAYER_NAME;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
    }
    s
}

/// [`cut_name`], or `"Player <id>"` for no name.
fn clean_name(name: &str, id: u64) -> String {
    let s = cut_name(name);
    if s.is_empty() {
        format!("Player {id}")
    } else {
        s
    }
}

impl Session {
    /// An offline session.
    #[must_use]
    pub fn new() -> Self {
        Self {
            identity: Identity::default(),
            role: Role::Offline,
            now: Duration::ZERO,
            timeout: Duration::from_secs(5),
            conditions: LinkConditions::default(),
            events: VecDeque::new(),
            system: VecDeque::new(),
            players: BTreeMap::new(),
            me: HOST_ID,
            welcomed: false,
            dedicated: false,
            lan: None,
            lan_for: (false, String::new(), String::new()),
            relay: None,
            steam: None,
        }
    }

    // --- state ---------------------------------------------------------

    /// What the session is doing.
    #[must_use]
    pub fn mode(&self) -> Mode {
        match &self.role {
            Role::Offline => Mode::Offline,
            Role::Host(_) => Mode::Hosting,
            Role::Client(_) if self.welcomed => Mode::Client,
            Role::Client(_) => Mode::Connecting,
        }
    }

    /// Your player id ([`HOST_ID`] offline and when hosting; 0 while
    /// connecting).
    #[must_use]
    pub fn me(&self) -> u64 {
        match &self.role {
            Role::Client(_) if !self.welcomed => 0,
            _ => self.me,
        }
    }

    /// Whether this session hosts as a dedicated server: the server isn't
    /// a player, so [`Session::players`] are those who joined, it gets no
    /// [`NetEvent::PlayerJoined`] for itself, and `max_players` counts
    /// only them. It's still the server, with id [`HOST_ID`] (what it
    /// sends comes from 1).
    #[must_use]
    pub fn dedicated(&self) -> bool {
        matches!(&self.role, Role::Host(h) if h.dedicated)
    }

    /// Makes the next [`Session::host`] a dedicated server (or a player's
    /// game again, with `false`). A game being hosted keeps what it was.
    pub fn set_dedicated(&mut self, on: bool) {
        self.dedicated = on;
    }

    /// Everyone in the game, by id (empty offline). A dedicated server
    /// isn't among them.
    #[must_use]
    pub fn players(&self) -> Vec<Player> {
        self.players
            .iter()
            .map(|(id, name)| Player {
                id: *id,
                name: name.clone(),
            })
            .collect()
    }

    /// The join code players give to join this game, when hosting through
    /// a relay ([`Session::host_relay`]) and the relay has answered.
    #[must_use]
    pub fn join_code(&self) -> Option<String> {
        match &self.role {
            Role::Host(h) => h.link.join_code(),
            _ => None,
        }
    }

    /// The relay that join codes go through (`build.ron`'s `relay`):
    /// [`Session::join_address`] with a code like `"ABCD-12"` asks it for
    /// that game. `None`: codes need the relay given with them
    /// (`"ABCD-12@relay.example.com"`).
    pub fn set_relay(&mut self, relay: Option<&str>) {
        self.relay = relay
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .map(String::from);
    }

    /// See [`Session::set_relay`].
    #[must_use]
    pub fn relay(&self) -> Option<&str> {
        self.relay.as_deref()
    }

    /// The port this session listens on when hosting (or sends from).
    #[must_use]
    pub fn port(&self) -> Option<u16> {
        match &self.role {
            Role::Offline => None,
            Role::Host(h) => Some(h.link.port()),
            Role::Client(c) => Some(c.link.port()),
        }
    }

    /// The round-trip time to the server in seconds (a client), or to
    /// `player` (the host). 0 when there's nothing to measure.
    #[must_use]
    pub fn rtt(&self, player: Option<u64>) -> f64 {
        match &self.role {
            Role::Client(c) => c.renet.rtt(),
            Role::Host(h) => player
                .filter(|id| *id != HOST_ID)
                .map_or(0.0, |id| h.server.rtt(id)),
            Role::Offline => 0.0,
        }
    }

    /// Bytes per second sent and received, over the last moment.
    #[must_use]
    pub fn bandwidth(&self) -> (f64, f64) {
        match &self.role {
            Role::Client(c) => (
                c.renet.bytes_sent_per_sec(),
                c.renet.bytes_received_per_sec(),
            ),
            Role::Host(h) => h.server.clients_id_iter().fold((0.0, 0.0), |(s, r), id| {
                (
                    s + h.server.bytes_sent_per_sec(id),
                    r + h.server.bytes_received_per_sec(id),
                )
            }),
            Role::Offline => (0.0, 0.0),
        }
    }

    /// How long a silent connection lasts before it's dropped (5 seconds
    /// by default).
    pub fn set_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout.max(Duration::from_millis(500));
    }

    /// Makes the connection worse on purpose, for testing (see
    /// [`LinkConditions`]). Applies to what this session sends, now and
    /// after hosting or joining again.
    pub fn simulate(&mut self, conditions: LinkConditions) {
        self.conditions = conditions.clamped();
        match &mut self.role {
            Role::Host(h) => h.link.set_conditions(self.conditions),
            Role::Client(c) => c.link.set_conditions(self.conditions),
            Role::Offline => {}
        }
    }

    /// The conditions [`Session::simulate`] set.
    #[must_use]
    pub fn conditions(&self) -> LinkConditions {
        self.conditions
    }

    /// The next event, oldest first.
    pub fn poll_event(&mut self) -> Option<NetEvent> {
        self.events.pop_front()
    }

    /// Every waiting event.
    pub fn drain_events(&mut self) -> Vec<NetEvent> {
        self.events.drain(..).collect()
    }

    /// Takes the system messages received ([`Session::send_system`]) as
    /// `(sender, data)`, oldest first. They never appear among
    /// [`Session::drain_events`], so scripts don't see them.
    pub fn drain_system(&mut self) -> Vec<(u64, Vec<u8>)> {
        self.system.drain(..).collect()
    }

    // --- finding games -------------------------------------------------

    /// Starts looking for `game`'s servers on the local network (see
    /// [`LanSearch`]), or the in-process network with `memory`; each
    /// [`Session::update`] advances it, and [`Session::lan_games`] lists
    /// what it found. Hosting or joining stops it. Already searching for
    /// the same, it carries on; for something else, it starts over.
    ///
    /// # Errors
    ///
    /// The socket error, or `Unsupported` in the web player (browsers
    /// can't send UDP).
    pub fn search_lan(&mut self, game: &str, version: &str, memory: bool) -> std::io::Result<()> {
        let wanted = (memory, game.to_owned(), version.to_owned());
        if self.lan_for != wanted {
            self.lan = None;
            self.lan_for = wanted;
        }
        if !memory && crate::page::enabled() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "a web browser can't look for games on the local network; join by address",
            ));
        }
        if self.lan.is_none() {
            self.lan = Some(if memory {
                LanSearch::memory(&MemoryNetwork::global(), game, version)?
            } else {
                LanSearch::udp(game, version)?
            });
        }
        Ok(())
    }

    /// Stops a LAN search (and forgets what it found).
    pub fn stop_lan_search(&mut self) {
        self.lan = None;
    }

    /// Whether a LAN search is running.
    #[must_use]
    pub fn searching_lan(&self) -> bool {
        self.lan.is_some()
    }

    /// The games a LAN search found (empty when not searching).
    #[must_use]
    pub fn lan_games(&self) -> Vec<LanGame> {
        self.lan.as_ref().map_or_else(Vec::new, LanSearch::games)
    }

    // --- starting and stopping -----------------------------------------

    fn wrap(&self, transport: Box<dyn Transport>, seed: u64) -> Conditioned {
        let mut link = Conditioned::new(transport);
        link.set_conditions(self.conditions);
        link.seed(seed);
        link
    }

    /// Starts hosting on `transport` for up to `max_players` players (you
    /// included). Leaves any game first. [`NetEvent::Connected`] and your
    /// own [`NetEvent::PlayerJoined`] follow.
    ///
    /// # Errors
    ///
    /// A `max_players` of 0 or above [`MAX_PLAYERS`].
    pub fn host(
        &mut self,
        transport: Box<dyn Transport>,
        identity: Identity,
        max_players: u16,
    ) -> Result<(), NetError> {
        if max_players == 0 || max_players > MAX_PLAYERS {
            return Err(NetError::Invalid(format!(
                "max_players must be 1 to {MAX_PLAYERS}, not {max_players}"
            )));
        }
        self.end_quietly();
        self.lan = None;
        let me_name = clean_name(&identity.name, HOST_ID);
        let keys = RandomState::new();
        let instance = keys.hash_one(("instance", transport.port()));
        let host = Host {
            link: self.wrap(transport, 0x5EED_0001),
            server: RenetServer::new(config()),
            keys,
            peers: HashMap::new(),
            addr_of: HashMap::new(),
            next_id: HOST_ID + 1,
            max_players,
            game: stable_hash(&identity.game),
            version: stable_hash(&identity.version),
            instance,
            dedicated: self.dedicated,
        };
        self.identity = identity;
        self.role = Role::Host(Box::new(host));
        self.me = HOST_ID;
        self.welcomed = true;
        self.events.push_back(NetEvent::Connected { me: HOST_ID });
        if !self.dedicated {
            self.players.insert(HOST_ID, me_name.clone());
            self.events.push_back(NetEvent::PlayerJoined {
                id: HOST_ID,
                name: me_name,
            });
        }
        Ok(())
    }

    /// Joins the game at `server` through `transport`. Leaves any game
    /// first. The session is [`Mode::Connecting`] until the server answers;
    /// then [`NetEvent::Connected`] follows, or [`NetEvent::Disconnected`]
    /// if it refuses or never answers.
    pub fn join(&mut self, transport: Box<dyn Transport>, server: Addr, identity: Identity) {
        self.end_quietly();
        self.lan = None;
        let keys = RandomState::new();
        let nonce = keys.hash_one((server, self.now, transport.port())) | 1;
        let mut client = Client {
            link: self.wrap(transport, nonce),
            server,
            renet: RenetClient::new(config()),
            nonce,
            cookie: None,
            accepted: false,
            started: self.now,
            last_send: self.now,
            last_recv: self.now,
        };
        client.renet.set_connecting();
        self.identity = identity;
        let request = self.request_packet(nonce);
        client.link.send(server, &request);
        self.role = Role::Client(Box::new(client));
        self.welcomed = false;
        self.me = 0;
    }

    /// Hosts on a UDP `port` (`0`: a free one; see [`Session::port`]), with
    /// browsers joining over WebSockets on the same TCP port when it's free
    /// ([`HostTransport`]), or on the in-process network when `memory` is
    /// set. Failure (the port
    /// is in use) arrives as [`NetEvent::Disconnected`] with a reason
    /// starting `"couldn't host"`.
    ///
    /// # Errors
    ///
    /// As [`Session::host`].
    pub fn host_on(
        &mut self,
        port: u16,
        memory: bool,
        identity: Identity,
        max_players: u16,
    ) -> Result<(), NetError> {
        if max_players == 0 || max_players > MAX_PLAYERS {
            return Err(NetError::Invalid(format!(
                "max_players must be 1 to {MAX_PLAYERS}, not {max_players}"
            )));
        }
        let bound: std::io::Result<Box<dyn Transport>> = if memory {
            MemoryNetwork::global()
                .bind(port)
                .map(|t| Box::new(t) as Box<dyn Transport>)
        } else {
            bind_host(port)
        };
        match bound {
            Ok(t) => self.host(t, identity, max_players),
            Err(e) => {
                self.end_quietly();
                let place = if memory { "memory:" } else { "port " };
                self.events.push_back(NetEvent::Disconnected {
                    reason: format!("couldn't host on {place}{port}: {e}"),
                });
                Ok(())
            }
        }
    }

    /// Hosts through the relay at `relay` (`"relay.example.com"`, port
    /// [`RELAY_PORT`] unless given, `"ws://..."`, or `"memory:<port>"`):
    /// players join with the code it gives ([`Session::join_code`]), with
    /// no port opened on this machine's router. If the relay can't be
    /// reached, [`NetEvent::Disconnected`] follows with a reason starting
    /// `"couldn't host"`.
    ///
    /// # Errors
    ///
    /// As [`Session::host`].
    pub fn host_relay(
        &mut self,
        relay: &str,
        identity: Identity,
        max_players: u16,
    ) -> Result<(), NetError> {
        if max_players == 0 || max_players > MAX_PLAYERS {
            return Err(NetError::Invalid(format!(
                "max_players must be 1 to {MAX_PLAYERS}, not {max_players}"
            )));
        }
        let opened = if relay.trim().is_empty() {
            Err("no relay given (build.ron's relay)".to_string())
        } else {
            relay_host(&crate::relay::with_relay_port(relay))
        };
        match opened {
            Ok(t) => self.host(t, identity, max_players),
            Err(e) => {
                self.end_quietly();
                self.events.push_back(NetEvent::Disconnected {
                    reason: format!("couldn't host through the relay {}: {e}", relay.trim()),
                });
                Ok(())
            }
        }
    }

    /// Hosts over Steam networking as the Steam user `me` (this machine's
    /// Steam ID): players join with [`Session::join_steam`] and this ID,
    /// usually found through a Steam lobby. The packets go through the
    /// returned [`SteamLink`] (also [`Session::steam_link`]), which the
    /// game's Steam binding carries each frame.
    ///
    /// # Errors
    ///
    /// As [`Session::host`].
    pub fn host_steam(
        &mut self,
        me: u64,
        identity: Identity,
        max_players: u16,
    ) -> Result<SteamLink, NetError> {
        let link = self.reuse_steam(me);
        self.host(Box::new(link.transport()), identity, max_players)?;
        self.steam = Some(link.clone());
        Ok(link)
    }

    /// Joins the game hosted over Steam by the Steam user `host` (see
    /// [`Session::host_steam`]), as the Steam user `me`.
    pub fn join_steam(&mut self, me: u64, host: u64, identity: Identity) -> SteamLink {
        let link = self.reuse_steam(me);
        self.join(Box::new(link.transport()), Addr::Steam(host), identity);
        self.steam = Some(link.clone());
        link
    }

    /// The link of the last Steam game, if it was `me`'s, so the goodbyes
    /// leaving it causes still go out; else a new one.
    fn reuse_steam(&self, me: u64) -> SteamLink {
        match &self.steam {
            Some(link) if link.me() == me => {
                link.forget_closed();
                link.clone()
            }
            _ => SteamLink::new(me),
        }
    }

    /// The way to Steam of the game hosted or joined over it (and, after
    /// it ended, until another starts: its last goodbyes).
    #[must_use]
    pub fn steam_link(&self) -> Option<&SteamLink> {
        self.steam.as_ref()
    }

    /// The Steam user hosting the game this session joined over Steam.
    #[must_use]
    pub fn steam_host(&self) -> Option<u64> {
        match &self.role {
            Role::Client(c) => match c.server {
                Addr::Steam(id) => Some(id),
                _ => None,
            },
            _ => None,
        }
    }

    /// Joins the game at `address` (see [`resolve`]: an IP address or host
    /// name, with or without `:port`, `memory:<port>`, or a `ws://` URL),
    /// or the game with a join code (`"ABCD-12"`) on the relay set with
    /// [`Session::set_relay`] (or given: `"ABCD-12@relay.example.com"`).
    /// In the web player ([`crate::page`]) every address but `memory:`
    /// ones is reached through a WebSocket the page opens. Failure arrives
    /// as [`NetEvent::Disconnected`] with a reason starting `"couldn't
    /// join"`.
    pub fn join_address(&mut self, address: &str, identity: Identity) {
        let text = address.trim();
        let by_code = match text.split_once('@') {
            Some((code, relay)) if JoinCode::looks_like(code) => {
                Some((code, Some(relay.trim().to_string())))
            }
            _ if JoinCode::looks_like(text) => Some((text, self.relay.clone())),
            _ => None,
        };
        let steam = ["steam:", "lobby:"]
            .iter()
            .any(|p| text.len() > p.len() && text[..p.len()].eq_ignore_ascii_case(p));
        let opened = match by_code {
            Some((code, relay)) => relay_client(code, relay),
            None if steam => Err("Steam players and lobbies are reached through Steam, \
                 which only a game running with Steam has"
                .to_string()),
            None => open_link(text, DEFAULT_PORT),
        };
        match opened {
            Ok((addr, t)) => self.join(t, addr, identity),
            Err(e) => {
                self.end_quietly();
                self.events.push_back(NetEvent::Disconnected {
                    reason: format!("couldn't join {}: {e}", address.trim()),
                });
            }
        }
    }

    /// Ends the game as [`Session::leave`] does (goodbyes included), but
    /// without [`NetEvent::Disconnected`]: for a game about to start
    /// another, or to report its own reason.
    pub fn leave_quietly(&mut self) {
        self.end_quietly();
        self.lan = None;
    }

    /// Leaves the game: a client says goodbye to the server, a host closes
    /// the game for everyone. [`NetEvent::Disconnected`] (`"left"`)
    /// follows. Does nothing offline.
    pub fn leave(&mut self) {
        if matches!(self.role, Role::Offline) {
            return;
        }
        self.end_quietly();
        self.events.push_back(NetEvent::Disconnected {
            reason: Reason::Left.text().into(),
        });
    }

    /// Sends goodbyes and goes offline, without an event.
    fn end_quietly(&mut self) {
        match std::mem::replace(&mut self.role, Role::Offline) {
            Role::Offline => {}
            Role::Host(mut h) => {
                let bye = Writer::kind(DISCONNECT).u8(Reason::Closed as u8).0;
                for addr in h.peers.keys() {
                    for _ in 0..GOODBYES {
                        h.link.send_now(*addr, &bye);
                    }
                }
            }
            Role::Client(mut c) => {
                if c.cookie.is_some() {
                    let bye = Writer::kind(DISCONNECT).u8(Reason::Left as u8).0;
                    for _ in 0..GOODBYES {
                        c.link.send_now(c.server, &bye);
                    }
                }
            }
        }
        self.players.clear();
        self.me = HOST_ID;
        self.welcomed = false;
    }

    /// The host drops `player` (they see `"kicked"`). Returns whether
    /// there was such a player to drop.
    pub fn kick(&mut self, player: u64) -> bool {
        if !matches!(self.role, Role::Host(_)) || player == HOST_ID {
            return false;
        }
        self.drop_peer(player, Reason::Kicked, true)
    }

    fn fail(&mut self, reason: &str) {
        self.role = Role::Offline;
        self.players.clear();
        self.me = HOST_ID;
        self.welcomed = false;
        self.events.push_back(NetEvent::Disconnected {
            reason: reason.into(),
        });
    }

    // --- messages ------------------------------------------------------

    /// Sends engine traffic (replication) between the server and clients,
    /// read with [`Session::drain_system`]. From a client it always goes to
    /// the server; from the host, to `Target::Player(id)` or every client
    /// (`All` / `Others`). Never forwarded, never looped back; offline it
    /// goes nowhere.
    ///
    /// # Errors
    ///
    /// [`NetError::TooBig`] past [`MAX_SYSTEM_MESSAGE`] bytes.
    pub fn send_system(&mut self, data: &[u8], to: Target, reliable: bool) -> Result<(), NetError> {
        if data.len() > MAX_SYSTEM_MESSAGE {
            return Err(NetError::TooBig(format!(
                "a system message can carry at most {MAX_SYSTEM_MESSAGE} bytes (this one has {})",
                data.len()
            )));
        }
        let channel = if reliable { RELIABLE } else { UNRELIABLE };
        let msg = App::Sys {
            data: data.to_vec(),
        }
        .encode();
        match &mut self.role {
            Role::Offline => {}
            Role::Host(h) => match to {
                Target::All | Target::Others => h.server.broadcast_message(channel, msg),
                Target::Player(id) if id != HOST_ID && h.addr_of.contains_key(&id) => {
                    h.server.send_message(id, channel, msg);
                }
                _ => {}
            },
            Role::Client(c) => {
                if c.accepted {
                    c.renet.send_message(channel, msg);
                }
            }
        }
        Ok(())
    }

    /// Sends a script message: reliable (arrives, in order) or not (may be
    /// lost, but never late behind a lost one; for things sent every
    /// frame). Offline, messages to yourself or the server (you) still
    /// arrive, so single player runs the same code. Messages arrive as
    /// [`NetEvent::Message`] on the next update. A message to a player who
    /// isn't there is dropped.
    ///
    /// # Errors
    ///
    /// The name or data is too long.
    pub fn send(
        &mut self,
        name: &str,
        data: &[u8],
        to: Target,
        reliable: bool,
    ) -> Result<(), NetError> {
        if name.len() > MAX_MESSAGE_NAME {
            return Err(NetError::TooBig(format!(
                "message names can be at most {MAX_MESSAGE_NAME} bytes ({name:?} is {})",
                name.len()
            )));
        }
        if data.len() > MAX_MESSAGE {
            return Err(NetError::TooBig(format!(
                "a message can carry at most {MAX_MESSAGE} bytes ({name:?} has {})",
                data.len()
            )));
        }
        let channel = if reliable { RELIABLE } else { UNRELIABLE };
        let me = self.me;
        let local = match to {
            Target::Server | Target::All => true,
            Target::Player(id) => id == me,
            Target::Others => false,
        };
        match &mut self.role {
            Role::Offline => {}
            Role::Host(h) => {
                let msg = App::User {
                    from: HOST_ID,
                    to,
                    name: name.into(),
                    data: data.to_vec(),
                }
                .encode();
                match to {
                    Target::All | Target::Others => h.server.broadcast_message(channel, msg),
                    Target::Player(id) if id != HOST_ID && h.addr_of.contains_key(&id) => {
                        h.server.send_message(id, channel, msg);
                    }
                    _ => {}
                }
            }
            Role::Client(c) => {
                let msg = App::User {
                    from: me,
                    to,
                    name: name.into(),
                    data: data.to_vec(),
                }
                .encode();
                c.renet.send_message(channel, msg);
                // The server sends "All" back to us, like to everyone.
                return Ok(());
            }
        }
        if local {
            self.events.push_back(NetEvent::Message {
                from: me,
                name: name.into(),
                data: data.to_vec(),
            });
        }
        Ok(())
    }

    // --- the frame -----------------------------------------------------

    /// Advances the clock by `dt`, takes in what arrived, and queues the
    /// resulting events. Call once at the start of each frame.
    pub fn update(&mut self, dt: Duration) {
        self.now += dt;
        if let Some(lan) = &mut self.lan {
            lan.update(dt);
        }
        match &self.role {
            Role::Offline => {}
            Role::Host(_) => self.update_host(dt),
            Role::Client(_) => self.update_client(dt),
        }
    }

    /// Sends what this frame queued (messages, acks, resends, keep-alives).
    /// Call once at the end of each frame.
    pub fn flush(&mut self) {
        let now = self.now;
        match &mut self.role {
            Role::Offline => {}
            Role::Host(h) => {
                let Host {
                    link,
                    server,
                    peers,
                    ..
                } = &mut **h;
                for (addr, peer) in peers.iter_mut() {
                    let packets = server.get_packets_to_send(peer.id).unwrap_or_default();
                    let mut sent = false;
                    for p in packets {
                        send_data(link, *addr, &p);
                        sent = true;
                    }
                    if !sent && now.saturating_sub(peer.last_send) >= RESEND {
                        link.send(*addr, &[KEEPALIVE]);
                        sent = true;
                    }
                    if sent {
                        peer.last_send = now;
                    }
                }
                link.tick(now);
            }
            Role::Client(c) => {
                if c.cookie.is_some() {
                    let mut sent = false;
                    for p in c.renet.get_packets_to_send() {
                        send_data(&mut c.link, c.server, &p);
                        sent = true;
                    }
                    if c.accepted && !sent && now.saturating_sub(c.last_send) >= RESEND {
                        c.link.send(c.server, &[KEEPALIVE]);
                        sent = true;
                    }
                    if sent {
                        c.last_send = now;
                    }
                }
                c.link.tick(now);
            }
        }
    }

    fn request_packet(&self, nonce: u64) -> Vec<u8> {
        Writer::kind(REQUEST)
            .bytes(MAGIC)
            .u16(PROTOCOL)
            .u64(stable_hash(&self.identity.game))
            .u64(stable_hash(&self.identity.version))
            .u64(nonce)
            .pad_to(REQUEST_SIZE)
            .0
    }

    fn response_packet(&self, nonce: u64, cookie: u64) -> Vec<u8> {
        Writer::kind(RESPONSE)
            .u64(stable_hash(&self.identity.game))
            .u64(stable_hash(&self.identity.version))
            .u64(nonce)
            .u64(cookie)
            .str8(&cut_name(&self.identity.name))
            .0
    }

    #[allow(clippy::too_many_lines)]
    fn update_host(&mut self, dt: Duration) {
        let now = self.now;
        let Role::Host(h) = &mut self.role else {
            return;
        };
        h.link.tick(now);
        let mut joined: Vec<(u64, String)> = Vec::new();
        let mut gone: Vec<(u64, Reason, bool)> = Vec::new();
        while let Some((from, packet)) = h.link.recv() {
            let mut r = Reader::new(&packet);
            match r.u8() {
                Some(REQUEST) => {
                    if packet.len() < REQUEST_SIZE || r.take(4) != Some(MAGIC.as_slice()) {
                        continue;
                    }
                    let (Some(proto), Some(game), Some(version), Some(nonce)) =
                        (r.u16(), r.u64(), r.u64(), r.u64())
                    else {
                        continue;
                    };
                    let deny = if game != h.game {
                        Some(Reason::WrongGame)
                    } else if proto != PROTOCOL || version != h.version {
                        Some(Reason::WrongVersion)
                    } else if !h.peers.contains_key(&from)
                        && self.players.len() + joined.len() >= usize::from(h.max_players)
                    {
                        Some(Reason::Full)
                    } else {
                        None
                    };
                    if let Some(why) = deny {
                        h.link
                            .send(from, &Writer::kind(DENY).u64(nonce).u8(why as u8).0);
                    } else if let Some(peer) = h.peers.get(&from) {
                        h.link
                            .send(from, &Writer::kind(ACCEPT).u64(nonce).u64(peer.id).0);
                    } else {
                        let cookie = h.keys.hash_one((from, nonce));
                        h.link
                            .send(from, &Writer::kind(CHALLENGE).u64(nonce).u64(cookie).0);
                    }
                }
                Some(DISCOVER) => {
                    if packet.len() < DISCOVER_SIZE || r.take(4) != Some(MAGIC.as_slice()) {
                        continue;
                    }
                    let (Some(_proto), Some(game), Some(_version), Some(nonce)) =
                        (r.u16(), r.u64(), r.u64(), r.u64())
                    else {
                        continue;
                    };
                    if game != h.game {
                        continue; // another game's search
                    }
                    let players = u16::try_from(self.players.len()).unwrap_or(u16::MAX);
                    let flags = if h.dedicated { INFO_DEDICATED } else { 0 };
                    let info = Writer::kind(INFO)
                        .u64(nonce)
                        .u16(PROTOCOL)
                        .u64(h.game)
                        .u64(h.version)
                        .u64(h.instance)
                        .u16(players)
                        .u16(h.max_players)
                        .u8(flags)
                        .str8(&cut_name(&self.identity.name))
                        .0;
                    h.link.send(from, &info);
                }
                Some(RESPONSE) => {
                    let (Some(game), Some(version), Some(nonce), Some(cookie), Some(name)) =
                        (r.u64(), r.u64(), r.u64(), r.u64(), r.str8())
                    else {
                        continue;
                    };
                    if cookie != h.keys.hash_one((from, nonce)) {
                        continue; // not the address we challenged
                    }
                    if let Some(peer) = h.peers.get(&from) {
                        h.link
                            .send(from, &Writer::kind(ACCEPT).u64(nonce).u64(peer.id).0);
                        continue;
                    }
                    let deny = if game != h.game {
                        Some(Reason::WrongGame)
                    } else if version != h.version {
                        Some(Reason::WrongVersion)
                    } else if self.players.len() + joined.len() >= usize::from(h.max_players) {
                        Some(Reason::Full)
                    } else {
                        None
                    };
                    if let Some(why) = deny {
                        h.link
                            .send(from, &Writer::kind(DENY).u64(nonce).u8(why as u8).0);
                        continue;
                    }
                    let id = h.next_id;
                    h.next_id += 1;
                    h.peers.insert(
                        from,
                        Peer {
                            id,
                            last_recv: now,
                            last_send: now,
                        },
                    );
                    h.addr_of.insert(id, from);
                    h.server.add_connection(id);
                    h.link
                        .send(from, &Writer::kind(ACCEPT).u64(nonce).u64(id).0);
                    joined.push((id, clean_name(&name, id)));
                }
                Some(DATA) => {
                    if let Some(peer) = h.peers.get_mut(&from) {
                        peer.last_recv = now;
                        let _ = h.server.process_packet_from(r.rest(), peer.id);
                    }
                }
                Some(KEEPALIVE) => {
                    if let Some(peer) = h.peers.get_mut(&from) {
                        peer.last_recv = now;
                    }
                }
                Some(DISCONNECT) => {
                    if let Some(peer) = h.peers.get(&from) {
                        gone.push((peer.id, Reason::Left, false));
                    }
                }
                _ => {}
            }
        }
        for (id, name) in joined {
            let Role::Host(h) = &mut self.role else {
                return;
            };
            let mut everyone: Vec<(u64, String)> =
                self.players.iter().map(|(i, n)| (*i, n.clone())).collect();
            everyone.push((id, name.clone()));
            h.server.send_message(
                id,
                RELIABLE,
                App::Welcome {
                    me: id,
                    players: everyone,
                }
                .encode(),
            );
            h.server.broadcast_message_except(
                id,
                RELIABLE,
                App::Joined {
                    id,
                    name: name.clone(),
                }
                .encode(),
            );
            self.players.insert(id, name.clone());
            self.events.push_back(NetEvent::PlayerJoined { id, name });
        }
        let Role::Host(h) = &mut self.role else {
            return;
        };
        h.server.update(dt);
        while h.server.get_event().is_some() {}
        // Script messages from clients, routed.
        let ids: Vec<u64> = h.server.clients_id();
        for sender in ids {
            for channel in [RELIABLE, UNRELIABLE] {
                while let Some(bytes) = h.server.receive_message(sender, channel) {
                    let (to, name, data) = match App::decode(&bytes) {
                        Some(App::User { to, name, data, .. }) => (to, name, data),
                        Some(App::Sys { data }) => {
                            self.system.push_back((sender, data));
                            continue;
                        }
                        _ => continue, // clients only send these two
                    };
                    let local = matches!(to, Target::Server | Target::All | Target::Others)
                        || to == Target::Player(HOST_ID);
                    let forward = App::User {
                        from: sender,
                        to,
                        name: name.clone(),
                        data: data.clone(),
                    }
                    .encode();
                    match to {
                        Target::All => h.server.broadcast_message(channel, forward),
                        Target::Others => {
                            h.server.broadcast_message_except(sender, channel, forward);
                        }
                        Target::Player(id) if id != HOST_ID && h.addr_of.contains_key(&id) => {
                            h.server.send_message(id, channel, forward);
                        }
                        _ => {}
                    }
                    if local {
                        self.events.push_back(NetEvent::Message {
                            from: sender,
                            name,
                            data,
                        });
                    }
                }
            }
        }
        // A browser's WebSocket closed (the tab went away), or a relay
        // says a player's connection did: they left.
        while let Some((addr, _why)) = h.link.closed() {
            if let Some(peer) = h.peers.get(&addr) {
                gone.push((peer.id, Reason::Left, false));
            }
        }
        // The relay hosting goes through is gone: so is the game.
        if let Some(why) = h.link.failed() {
            self.end_quietly();
            self.fail(&why);
            return;
        }
        for id in h.server.disconnections_id() {
            gone.push((id, Reason::Error, true));
        }
        for peer in h.peers.values() {
            if now.saturating_sub(peer.last_recv) > self.timeout {
                gone.push((peer.id, Reason::TimedOut, true));
            }
        }
        for (id, why, tell) in gone {
            self.drop_peer(id, why, tell);
        }
    }

    /// Removes a client: tells it why (if `tell`), tells the others it
    /// left, and queues [`NetEvent::PlayerLeft`].
    fn drop_peer(&mut self, id: u64, why: Reason, tell: bool) -> bool {
        let Role::Host(h) = &mut self.role else {
            return false;
        };
        let Some(addr) = h.addr_of.remove(&id) else {
            return false;
        };
        h.peers.remove(&addr);
        h.server.remove_connection(id);
        while h.server.get_event().is_some() {}
        if tell {
            let bye = Writer::kind(DISCONNECT).u8(why as u8).0;
            for _ in 0..GOODBYES {
                h.link.send_now(addr, &bye);
            }
        }
        let reason = why.text().to_string();
        h.server.broadcast_message(
            RELIABLE,
            App::Left {
                id,
                reason: reason.clone(),
            }
            .encode(),
        );
        if let Some(name) = self.players.remove(&id) {
            self.events
                .push_back(NetEvent::PlayerLeft { id, name, reason });
        }
        true
    }

    #[allow(clippy::too_many_lines)]
    fn update_client(&mut self, dt: Duration) {
        let now = self.now;
        let timeout = self.timeout;
        let (request, response) = match &self.role {
            Role::Client(c) => (
                self.request_packet(c.nonce),
                c.cookie.map(|k| self.response_packet(c.nonce, k)),
            ),
            _ => return,
        };
        let Role::Client(c) = &mut self.role else {
            return;
        };
        c.link.tick(now);
        let mut ended: Option<String> = None;
        let mut response = response;
        while let Some((from, packet)) = c.link.recv() {
            if from != c.server {
                continue;
            }
            let mut r = Reader::new(&packet);
            match r.u8() {
                Some(CHALLENGE) => {
                    let (Some(nonce), Some(cookie)) = (r.u64(), r.u64()) else {
                        continue;
                    };
                    if nonce != c.nonce || c.accepted {
                        continue;
                    }
                    if c.cookie.is_none() {
                        c.cookie = Some(cookie);
                        let packet = Writer::kind(RESPONSE)
                            .u64(stable_hash(&self.identity.game))
                            .u64(stable_hash(&self.identity.version))
                            .u64(nonce)
                            .u64(cookie)
                            .str8(&cut_name(&self.identity.name))
                            .0;
                        c.link.send(c.server, &packet);
                        c.last_send = now;
                        response = Some(packet);
                    }
                }
                Some(ACCEPT) => {
                    let (Some(nonce), Some(_id)) = (r.u64(), r.u64()) else {
                        continue;
                    };
                    if nonce == c.nonce && c.cookie.is_some() && !c.accepted {
                        c.accepted = true;
                        c.last_recv = now;
                        c.renet.set_connected();
                    }
                }
                Some(DENY) => {
                    let (Some(nonce), Some(why)) = (r.u64(), r.u8()) else {
                        continue;
                    };
                    if nonce == c.nonce && !c.accepted {
                        ended = Some(Reason::from_byte(why).text().into());
                        break;
                    }
                }
                Some(DATA) => {
                    if c.cookie.is_some() {
                        c.last_recv = now;
                        if !c.accepted {
                            // The accept was lost, but data only comes
                            // after it.
                            c.accepted = true;
                            c.renet.set_connected();
                        }
                        c.renet.process_packet(r.rest());
                    }
                }
                Some(KEEPALIVE) => c.last_recv = now,
                Some(DISCONNECT) if c.cookie.is_some() => {
                    let why = r.u8().map_or(Reason::Closed, Reason::from_byte);
                    let why = if why == Reason::Left {
                        Reason::Closed
                    } else {
                        why
                    };
                    ended = Some(why.text().into());
                    break;
                }
                _ => {}
            }
        }
        if ended.is_none() {
            // The WebSocket to the server closed, or never opened.
            while let Some((addr, why)) = c.link.closed() {
                if addr == c.server {
                    ended = Some(if c.accepted {
                        Reason::Closed.text().into()
                    } else {
                        format!("couldn't connect: {why}")
                    });
                }
            }
        }
        if let Some(why) = ended {
            self.fail(&why);
            return;
        }
        let Role::Client(c) = &mut self.role else {
            return;
        };
        if c.accepted {
            c.renet.update(dt);
            if c.renet.is_disconnected() {
                self.fail(Reason::Error.text());
                return;
            }
        } else if now.saturating_sub(c.started) > CONNECT_TIMEOUT {
            self.fail("no answer");
            return;
        } else if now.saturating_sub(c.last_send) >= RESEND {
            let packet = response.unwrap_or(request);
            c.link.send(c.server, &packet);
            c.last_send = now;
        }
        let mut incoming = Vec::new();
        for channel in [RELIABLE, UNRELIABLE] {
            while let Some(bytes) = c.renet.receive_message(channel) {
                if let Some(m) = App::decode(&bytes) {
                    incoming.push(m);
                }
            }
        }
        let quiet = c.accepted && now.saturating_sub(c.last_recv) > timeout;
        for m in incoming {
            match m {
                App::Welcome { me, players } => {
                    if self.welcomed {
                        continue;
                    }
                    self.welcomed = true;
                    self.me = me;
                    self.events.push_back(NetEvent::Connected { me });
                    for (id, name) in players {
                        self.players.insert(id, name.clone());
                        self.events.push_back(NetEvent::PlayerJoined { id, name });
                    }
                }
                App::Joined { id, name } => {
                    if self.players.insert(id, name.clone()).is_none() {
                        self.events.push_back(NetEvent::PlayerJoined { id, name });
                    }
                }
                App::Left { id, reason } => {
                    if let Some(name) = self.players.remove(&id) {
                        self.events
                            .push_back(NetEvent::PlayerLeft { id, name, reason });
                    }
                }
                App::User {
                    from, name, data, ..
                } => {
                    self.events
                        .push_back(NetEvent::Message { from, name, data });
                }
                App::Sys { data } => self.system.push_back((HOST_ID, data)),
            }
        }
        if quiet {
            self.fail(Reason::TimedOut.text());
        }
    }
}

/// A transport to `text` (see [`resolve`]; in the web player, a socket
/// the page opens) and the address it reaches.
fn open_link(text: &str, default_port: u16) -> Result<(Addr, Box<dyn Transport>), String> {
    if text.is_empty() {
        return Err("no address given".into());
    }
    if crate::page::enabled() && !text.starts_with("memory:") {
        let t = crate::page::PageTransport::open(text);
        return Ok((t.server(), Box::new(t)));
    }
    let addr = resolve(text, default_port)?;
    let t: Box<dyn Transport> = match addr {
        Addr::Memory(_) => Box::new(MemoryNetwork::global().bind(0).map_err(|e| e.to_string())?),
        Addr::Udp(a) => Box::new(UdpTransport::bind_for(a).map_err(|e| e.to_string())?),
        Addr::Ws(a) => connect_ws(a, text)?,
        Addr::Page(_) | Addr::Relay(_) | Addr::Steam(_) => {
            return Err("that address is the engine's own".into())
        }
    };
    Ok((addr, t))
}

/// The way to the game with join code `code` on `relay`.
fn relay_client(code: &str, relay: Option<String>) -> Result<(Addr, Box<dyn Transport>), String> {
    let parsed = JoinCode::parse(code).ok_or_else(|| {
        format!(
            "{:?} isn't a join code (four letters and two numbers, like ABCD-12; no I or O)",
            code.trim()
        )
    })?;
    let relay = relay.filter(|r| !r.is_empty()).ok_or(
        "joining with a code needs a relay: build.ron's relay, or the code and the relay \
         (\"ABCD-12@relay.example.com\")",
    )?;
    let (addr, t) = open_link(&crate::relay::with_relay_port(&relay), RELAY_PORT)?;
    let client = RelayClient::new(t, addr, parsed);
    Ok((client.server(), Box::new(client)))
}

/// A host's way to players through the relay at `address`. Not in a web
/// browser, which can't host.
#[cfg(not(target_os = "emscripten"))]
fn relay_host(address: &str) -> Result<Box<dyn Transport>, String> {
    let (addr, t) = open_link(address, RELAY_PORT)?;
    Ok(Box::new(crate::relay::RelayHost::new(t, addr, address)))
}

#[cfg(target_os = "emscripten")]
fn relay_host(_address: &str) -> Result<Box<dyn Transport>, String> {
    Err("a game in a web browser can't host".into())
}

/// What [`Session::host_on`] listens on: UDP, and WebSockets on the same
/// port ([`crate::HostTransport`]). The web build can't host at all (no
/// sockets in a browser), so it only tries UDP, which says why.
fn bind_host(port: u16) -> std::io::Result<Box<dyn Transport>> {
    #[cfg(not(target_os = "emscripten"))]
    let t = crate::websocket::HostTransport::bind(port)?;
    #[cfg(target_os = "emscripten")]
    let t = UdpTransport::bind(port)?;
    Ok(Box::new(t))
}

/// A native WebSocket to `server`, for a `ws://` address (`text`, as the
/// player gave it: its host name and path go in the request).
#[cfg(not(target_os = "emscripten"))]
fn connect_ws(server: std::net::SocketAddr, text: &str) -> Result<Box<dyn Transport>, String> {
    let rest = crate::transport::split_scheme(text).map_or(text, |(_, r)| r);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let client = crate::websocket::WsClient::connect(server, host, &format!("/{path}"))
        .map_err(|e| e.to_string())?;
    Ok(Box::new(client))
}

/// In the browser the page opens WebSockets (see [`crate::page`]).
#[cfg(target_os = "emscripten")]
fn connect_ws(_server: std::net::SocketAddr, _text: &str) -> Result<Box<dyn Transport>, String> {
    Err("in a browser, the page opens WebSockets".into())
}

fn send_data(link: &mut Conditioned, to: Addr, payload: &[u8]) {
    if payload.len() + 1 > MAX_PACKET {
        return; // renet keeps under 1200 bytes; never happens
    }
    let mut packet = Vec::with_capacity(payload.len() + 1);
    packet.push(DATA);
    packet.extend_from_slice(payload);
    link.send(to, &packet);
}
