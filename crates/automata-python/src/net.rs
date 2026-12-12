//! Multiplayer connections from Python: `automata._core.NetSession`, a thin
//! wrapper over [`automata_net::Session`]. Behaviour scripts use it
//! through `ctx.net` (the script host drives it each frame); tests and
//! tools may drive one directly.

use std::cell::{RefCell, RefMut};
use std::rc::Rc;
use std::time::Duration;

use automata_net::{Identity, LinkConditions, NetEvent, Session, Target};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyTuple};

/// One machine's side of a network game: offline, hosting, connecting or
/// a client. Call `update(dt)` at the start of a frame (it returns what
/// happened) and `flush()` at the end (it sends what the frame queued).
///
/// Events are tuples: `("connected", me)`, `("player_joined", id, name)`,
/// `("player_left", id, name, reason)`, `("disconnected", reason)` and
/// `("message", sender, name, data)`, with `data` as bytes.
#[pyclass(name = "NetSession", module = "automata._core", unsendable)]
pub struct PyNetSession {
    inner: SharedSession,
}

/// A session shared between its Python object and the game loop, which
/// replicates the scene over it (`SceneView.replicate`).
#[derive(Clone)]
pub struct SharedSession(pub Rc<RefCell<Session>>);

impl std::fmt::Debug for SharedSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SharedSession")
    }
}

impl PyNetSession {
    fn session(&self) -> RefMut<'_, Session> {
        self.inner.0.borrow_mut()
    }

    /// The session, for the game loop to replicate over.
    #[must_use]
    pub fn shared(&self) -> SharedSession {
        self.inner.clone()
    }
}

fn target(to: &Bound<'_, PyAny>) -> PyResult<Target> {
    if to.is_none() {
        return Ok(Target::All);
    }
    if let Ok(text) = to.extract::<String>() {
        return match text.as_str() {
            "server" | "host" => Ok(Target::Server),
            "all" => Ok(Target::All),
            "others" => Ok(Target::Others),
            _ => Err(PyValueError::new_err(format!(
                "unknown target {text:?}; expected \"server\", \"all\", \"others\" or a player id"
            ))),
        };
    }
    if to.is_instance_of::<pyo3::types::PyBool>() {
        return Err(PyTypeError::new_err(
            "a message's target can't be True or False",
        ));
    }
    if let Ok(id) = to.extract::<u64>() {
        return Ok(Target::Player(id));
    }
    Err(PyTypeError::new_err(
        "a message's target is \"server\", \"all\", \"others\" or a player id",
    ))
}

fn identity(name: &str, game: &str, version: &str) -> Identity {
    Identity {
        game: game.to_owned(),
        version: version.to_owned(),
        name: name.to_owned(),
    }
}

fn seconds(v: f64, what: &str) -> PyResult<Duration> {
    if v.is_finite() && v >= 0.0 {
        Ok(Duration::from_secs_f64(v.min(3600.0)))
    } else {
        Err(PyValueError::new_err(format!(
            "{what} must be a non-negative number of seconds"
        )))
    }
}

#[pymethods]
impl PyNetSession {
    /// An offline session.
    #[new]
    fn new() -> Self {
        Self {
            inner: SharedSession(Rc::new(RefCell::new(Session::new()))),
        }
    }

    /// Starts hosting on UDP `port` (0 picks a free one; see `port`), or on
    /// the in-process network when `memory` is true. Players must have the
    /// same `game` and `version`. Failure (a port in use) arrives as a
    /// `"disconnected"` event. `dedicated`: the server isn't a player (a
    /// dedicated server): it isn't in `players`, gets no `"player_joined"`
    /// for itself, and `max_players` counts only those who join.
    /// `relay`: host through the relay at that address instead
    /// (`automata-cli relay`; `port` and `memory` don't apply), which gives
    /// the game a join code (`code`).
    #[pyo3(signature = (port=7777, max_players=4, name="", game="", version="", memory=false, dedicated=false, relay=None))]
    #[allow(clippy::too_many_arguments)]
    fn host(
        &mut self,
        port: u16,
        max_players: u16,
        name: &str,
        game: &str,
        version: &str,
        memory: bool,
        dedicated: bool,
        relay: Option<&str>,
    ) -> PyResult<()> {
        let mut s = self.session();
        s.set_dedicated(dedicated);
        let who = identity(name, game, version);
        match relay {
            Some(relay) => s.host_relay(relay, who, max_players),
            None => s.host_on(port, memory, who, max_players),
        }
        .map_err(|e| PyValueError::new_err(e.to_string()))
    }

    /// The join code players give to join this game, when hosting through
    /// a relay (once the relay has answered), else None.
    #[getter]
    fn code(&self) -> Option<String> {
        self.session().join_code()
    }

    /// Starts (or with `on=False`, stops) looking for `game`'s servers on
    /// the local network: hosts on ports 7777 to 7786, here and on the
    /// LAN (`memory`: the in-process network). Each `update` advances it;
    /// `lan_games` lists what it found. Hosting or joining stops it.
    #[pyo3(signature = (on=true, game="", version="", memory=false))]
    fn search_lan(&mut self, on: bool, game: &str, version: &str, memory: bool) -> PyResult<()> {
        if on {
            self.session()
                .search_lan(game, version, memory)
                .map_err(|e| pyo3::exceptions::PyOSError::new_err(e.to_string()))
        } else {
            self.session().stop_lan_search();
            Ok(())
        }
    }

    /// Whether a LAN search is running.
    #[getter]
    fn searching_lan(&self) -> bool {
        self.session().searching_lan()
    }

    /// The games a LAN search found: `(address, name, players,
    /// max_players, dedicated, compatible, ping)` tuples, those you can
    /// join first. `compatible` is False for another version of the game.
    #[getter]
    #[allow(clippy::type_complexity)]
    fn lan_games(&self) -> Vec<(String, String, u16, u16, bool, bool, f64)> {
        self.session()
            .lan_games()
            .into_iter()
            .map(|g| {
                (
                    g.address.to_string(),
                    g.name,
                    g.players,
                    g.max_players,
                    g.dedicated,
                    g.compatible,
                    g.ping,
                )
            })
            .collect()
    }

    /// Whether this session hosts as a dedicated server.
    #[getter]
    fn dedicated(&self) -> bool {
        self.session().dedicated()
    }

    /// Joins the game at `address`: `"192.168.1.20:7777"`, a host name
    /// (port 7777 unless given), `"memory:<port>"`, or a join code
    /// (`"ABCD-12"`) on the relay at `relay` (or `"ABCD-12@relay"`).
    #[pyo3(signature = (address, name="", game="", version="", relay=None))]
    fn join(&mut self, address: &str, name: &str, game: &str, version: &str, relay: Option<&str>) {
        let mut s = self.session();
        if relay.is_some() {
            s.set_relay(relay);
        }
        s.join_address(address, identity(name, game, version));
    }

    #[cfg(not(any(target_os = "emscripten", target_os = "android")))]
    /// Hosts over Steam networking as the Steam user `me` (this machine's
    /// Steam ID; see `automata.steam`). Players join with `join_steam` and
    /// this ID. The packets go through `steam_take`, `steam_deliver` and
    /// `steam_failed`, which the game's Steam binding calls each frame.
    #[pyo3(signature = (me, max_players=4, name="", game="", version="", dedicated=false))]
    fn host_steam(
        &mut self,
        me: u64,
        max_players: u16,
        name: &str,
        game: &str,
        version: &str,
        dedicated: bool,
    ) -> PyResult<()> {
        let mut s = self.session();
        s.set_dedicated(dedicated);
        s.host_steam(me, identity(name, game, version), max_players)
            .map(|_| ())
            .map_err(|e| PyValueError::new_err(e.to_string()))
    }

    #[cfg(not(any(target_os = "emscripten", target_os = "android")))]
    /// Joins the game the Steam user `host` hosts over Steam, as the Steam
    /// user `me`.
    #[pyo3(signature = (me, host, name="", game="", version=""))]
    fn join_steam(&mut self, me: u64, host: u64, name: &str, game: &str, version: &str) {
        self.session()
            .join_steam(me, host, identity(name, game, version));
    }

    #[cfg(not(any(target_os = "emscripten", target_os = "android")))]
    /// The packets for Steam to send since the last call, as
    /// `(steam_id, bytes)` (empty when no game went over Steam).
    fn steam_take<'py>(&self, py: Python<'py>) -> Vec<(u64, Bound<'py, PyBytes>)> {
        let s = self.inner.0.borrow();
        s.steam_link().map_or_else(Vec::new, |link| {
            link.take()
                .into_iter()
                .map(|(to, p)| (to, PyBytes::new(py, &p)))
                .collect()
        })
    }

    #[cfg(not(any(target_os = "emscripten", target_os = "android")))]
    /// A packet Steam received from the Steam user `sender`.
    fn steam_deliver(&self, sender: u64, packet: &[u8]) {
        if let Some(link) = self.inner.0.borrow().steam_link() {
            link.deliver(sender, packet);
        }
    }

    #[cfg(not(any(target_os = "emscripten", target_os = "android")))]
    /// Steam gave up on the session with the Steam user `user`, for
    /// `reason`.
    #[pyo3(signature = (user, reason=""))]
    fn steam_failed(&self, user: u64, reason: &str) {
        if let Some(link) = self.inner.0.borrow().steam_link() {
            link.failed(user, reason);
        }
    }

    #[cfg(not(any(target_os = "emscripten", target_os = "android")))]
    /// The Steam ID this session's Steam game went as (None if none did).
    #[getter]
    fn steam_me(&self) -> Option<u64> {
        self.inner
            .0
            .borrow()
            .steam_link()
            .map(automata_net::SteamLink::me)
    }

    #[cfg(not(any(target_os = "emscripten", target_os = "android")))]
    /// The Steam user hosting the game this session joined over Steam.
    #[getter]
    fn steam_host(&self) -> Option<u64> {
        self.inner.0.borrow().steam_host()
    }

    /// Leaves the game (a host closes it for everyone). `quiet`: without
    /// the `"disconnected"` event.
    #[pyo3(signature = (quiet=false))]
    fn leave(&mut self, quiet: bool) {
        if quiet {
            self.session().leave_quietly();
        } else {
            self.session().leave();
        }
    }

    /// The host drops a player; whether there was one.
    fn kick(&mut self, player: u64) -> bool {
        self.session().kick(player)
    }

    /// Sends `data` (bytes) as message `name` to `to`: `"all"` (the
    /// default, you included), `"others"`, `"server"` or a player id.
    #[pyo3(signature = (name, data, to=None, reliable=true))]
    fn send(
        &mut self,
        name: &str,
        data: &[u8],
        to: Option<&Bound<'_, PyAny>>,
        reliable: bool,
    ) -> PyResult<()> {
        let to = match to {
            Some(t) => target(t)?,
            None => Target::All,
        };
        self.session()
            .send(name, data, to, reliable)
            .map_err(|e| PyValueError::new_err(e.to_string()))
    }

    /// Advances `dt` seconds, takes in what arrived, and returns the
    /// events (see the class docs).
    fn update<'py>(&mut self, py: Python<'py>, dt: f64) -> PyResult<Vec<Bound<'py, PyTuple>>> {
        self.session().update(seconds(dt, "dt")?);
        let mut out = Vec::new();
        let events = self.session().drain_events();
        for e in events {
            let t = match e {
                NetEvent::Connected { me } => ("connected", me).into_pyobject(py)?,
                NetEvent::PlayerJoined { id, name } => {
                    ("player_joined", id, name).into_pyobject(py)?
                }
                NetEvent::PlayerLeft { id, name, reason } => {
                    ("player_left", id, name, reason).into_pyobject(py)?
                }
                NetEvent::Disconnected { reason } => ("disconnected", reason).into_pyobject(py)?,
                NetEvent::Message { from, name, data } => {
                    ("message", from, name, PyBytes::new(py, &data)).into_pyobject(py)?
                }
            };
            out.push(t);
        }
        Ok(out)
    }

    /// Sends what this frame queued.
    fn flush(&mut self) {
        self.session().flush();
    }

    /// Makes what this session sends arrive late (`latency`, plus or minus
    /// `jitter` seconds), get lost (`loss`, 0 to 1) or arrive twice
    /// (`duplicate`), for trying a game over a bad connection. All zero
    /// turns it off.
    #[pyo3(signature = (latency=0.0, jitter=0.0, loss=0.0, duplicate=0.0))]
    fn simulate(&mut self, latency: f64, jitter: f64, loss: f64, duplicate: f64) {
        self.session().simulate(LinkConditions {
            latency,
            jitter,
            loss,
            duplicate,
        });
    }

    /// How many seconds of silence drop a connection (5 by default).
    fn set_timeout(&mut self, seconds_: f64) -> PyResult<()> {
        self.session()
            .set_timeout(seconds(seconds_, "the timeout")?);
        Ok(())
    }

    /// `"offline"`, `"hosting"`, `"connecting"` or `"client"`.
    #[getter]
    fn mode(&self) -> &'static str {
        self.session().mode().name()
    }

    /// Your player id (1 offline and when hosting, 0 while connecting).
    #[getter]
    fn me(&self) -> u64 {
        self.session().me()
    }

    /// `[(id, name), ...]` for everyone in the game.
    #[getter]
    fn players(&self) -> Vec<(u64, String)> {
        self.session()
            .players()
            .into_iter()
            .map(|p| (p.id, p.name))
            .collect()
    }

    /// The port hosted on (or sent from), or None offline.
    #[getter]
    fn port(&self) -> Option<u16> {
        self.session().port()
    }

    /// The round-trip time in seconds: to the server (a client) or to
    /// `player` (the host).
    #[pyo3(signature = (player=None))]
    fn rtt(&self, player: Option<u64>) -> f64 {
        self.session().rtt(player)
    }

    /// `(sent, received)` bytes per second.
    #[getter]
    fn bandwidth(&self) -> (f64, f64) {
        self.session().bandwidth()
    }

    fn __repr__(&self) -> String {
        let s = self.session();
        format!(
            "NetSession({}, me={}, players={})",
            s.mode().name(),
            s.me(),
            s.players().len()
        )
    }
}

/// Marks an entity as part of the network game, copied to every player:
/// what Oberon's Inspector calls Network. `authority` is `"server"` (the
/// server simulates it: enemies, doors, the score), `"owner"` (the
/// player who owns it does: their avatar) or `"predicted"` (the server
/// moves it from its owner's inputs and the owner predicts it: a
/// competitive game's avatar, with a Character Controller). `transform`,
/// `velocity` and `animation` choose what's copied, `attributes` names
/// the attributes copied, and `max_speed` (metres per second, 0 for none)
/// stops owners moving their objects faster, or teleporting them (for
/// predicted ones, walking faster). `range` (metres, 0 for everywhere)
/// only sends it to players with something of theirs that close.
///
/// Spawn owned objects on the server with
/// `ctx.scene.spawn("prefabs/player.prefab", owner=player)`.
///
/// ```python
/// at.Entity("Door").add(at.NetworkObject(attributes=["open"]))
/// ```
#[pyclass(name = "NetworkObject", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyNetworkObject {
    inner: automata_core::NetworkObject,
}

#[pymethods]
impl PyNetworkObject {
    /// Creates the component.
    #[new]
    #[pyo3(signature = (authority="server", transform=true, velocity=false, animation=true, attributes=Vec::new(), max_speed=0.0, range=0.0))]
    #[allow(clippy::too_many_arguments)] // the documented Python shape
    fn new(
        authority: &str,
        transform: bool,
        velocity: bool,
        animation: bool,
        attributes: Vec<String>,
        max_speed: f32,
        range: f32,
    ) -> PyResult<Self> {
        let authority = automata_core::Authority::from_name(authority).ok_or_else(|| {
            PyValueError::new_err(format!(
                "unknown authority {authority:?}; expected \"server\", \"owner\" or \"predicted\""
            ))
        })?;
        if !(max_speed.is_finite() && max_speed >= 0.0) {
            return Err(PyValueError::new_err(
                "max_speed must be a non-negative number (0 for no limit)",
            ));
        }
        if !(range.is_finite() && range >= 0.0) {
            return Err(PyValueError::new_err(
                "range must be a non-negative number of metres (0 for everywhere)",
            ));
        }
        Ok(Self {
            inner: automata_core::NetworkObject {
                authority,
                transform,
                velocity,
                animation,
                attributes,
                max_speed,
                range,
            }
            .sanitized(),
        })
    }

    /// `"server"`, `"owner"` or `"predicted"`.
    #[getter]
    fn authority(&self) -> &'static str {
        self.inner.authority.name()
    }

    /// Whether its transform is copied.
    #[getter]
    fn transform(&self) -> bool {
        self.inner.transform
    }

    /// Whether its velocity is copied.
    #[getter]
    fn velocity(&self) -> bool {
        self.inner.velocity
    }

    /// Whether its animation is copied.
    #[getter]
    fn animation(&self) -> bool {
        self.inner.animation
    }

    /// The attributes copied.
    #[getter]
    fn attributes(&self) -> Vec<String> {
        self.inner.attributes.clone()
    }

    /// The owner's speed limit (0: none).
    #[getter]
    fn max_speed(&self) -> f32 {
        self.inner.max_speed
    }

    /// How close a player's things must be for them to get it (metres;
    /// 0: everyone, always).
    #[getter]
    fn range(&self) -> f32 {
        self.inner.range
    }

    fn __repr__(&self) -> String {
        format!(
            "NetworkObject(authority={:?}, attributes={:?})",
            self.inner.authority.name(),
            self.inner.attributes
        )
    }
}

impl PyNetworkObject {
    /// Wraps an engine component.
    #[must_use]
    pub fn from_inner(inner: automata_core::NetworkObject) -> Self {
        Self { inner }
    }

    /// The engine component.
    #[must_use]
    pub fn inner(&self) -> automata_core::NetworkObject {
        self.inner.clone()
    }
}

/// A relay for join codes (`automata-cli relay` in Python): hosts get a
/// code from it and players join with the code, with no ports opened on
/// their routers. Call `update()` often (every few milliseconds); what
/// arrives waits for it. Not in the web build, which can't run servers.
#[cfg(not(target_os = "emscripten"))]
#[pyclass(name = "NetRelay", module = "automata._core", unsendable)]
pub struct PyNetRelay {
    relay: automata_net::Relay,
    started: std::time::Instant,
}

#[cfg(not(target_os = "emscripten"))]
#[pymethods]
impl PyNetRelay {
    /// A relay on UDP `port` and WebSockets on the same TCP port (`0`
    /// picks a free one; see `port`), or on the in-process network
    /// (`memory:<port>`) when `memory` is true.
    #[new]
    #[pyo3(signature = (port=automata_net::RELAY_PORT, memory=false))]
    fn new(port: u16, memory: bool) -> PyResult<Self> {
        let relay = if memory {
            automata_net::MemoryNetwork::global()
                .bind(port)
                .map(|t| automata_net::Relay::new(Box::new(t)))
        } else {
            automata_net::Relay::bind(port)
        }
        .map_err(|e| {
            pyo3::exceptions::PyOSError::new_err(format!(
                "could not run the relay on port {port}: {e}"
            ))
        })?;
        Ok(Self {
            relay,
            started: std::time::Instant::now(),
        })
    }

    /// Passes on what arrived; returns what happened since the last call
    /// (games opening and closing), as lines for a log.
    fn update(&mut self) -> Vec<String> {
        self.relay.update(self.started.elapsed());
        self.relay.take_log()
    }

    /// The port it listens on.
    #[getter]
    fn port(&self) -> u16 {
        self.relay.port()
    }

    /// Games hosted through it.
    #[getter]
    fn games(&self) -> usize {
        self.relay.games()
    }

    /// Players connected through it (hosts not counted).
    #[getter]
    fn players(&self) -> usize {
        self.relay.players()
    }

    fn __repr__(&self) -> String {
        format!(
            "NetRelay(port={}, games={}, players={})",
            self.relay.port(),
            self.relay.games(),
            self.relay.players()
        )
    }
}
