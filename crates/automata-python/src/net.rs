//! Multiplayer connections from Python: `automata._core.NetSession`, a thin
//! wrapper over [`automata_net::Session`]. Behaviour scripts use it
//! through `ctx.net` (the script host drives it each frame); tests and
//! tools may drive one directly.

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
    inner: Session,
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
            inner: Session::new(),
        }
    }

    /// Starts hosting on UDP `port` (0 picks a free one; see `port`), or on
    /// the in-process network when `memory` is true. Players must have the
    /// same `game` and `version`. Failure (a port in use) arrives as a
    /// `"disconnected"` event.
    #[pyo3(signature = (port=7777, max_players=4, name="", game="", version="", memory=false))]
    fn host(
        &mut self,
        port: u16,
        max_players: u16,
        name: &str,
        game: &str,
        version: &str,
        memory: bool,
    ) -> PyResult<()> {
        self.inner
            .host_on(port, memory, identity(name, game, version), max_players)
            .map_err(|e| PyValueError::new_err(e.to_string()))
    }

    /// Joins the game at `address`: `"192.168.1.20:7777"`, a host name
    /// (port 7777 unless given), or `"memory:<port>"`.
    #[pyo3(signature = (address, name="", game="", version=""))]
    fn join(&mut self, address: &str, name: &str, game: &str, version: &str) {
        self.inner
            .join_address(address, identity(name, game, version));
    }

    /// Leaves the game (a host closes it for everyone).
    fn leave(&mut self) {
        self.inner.leave();
    }

    /// The host drops a player; whether there was one.
    fn kick(&mut self, player: u64) -> bool {
        self.inner.kick(player)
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
        self.inner
            .send(name, data, to, reliable)
            .map_err(|e| PyValueError::new_err(e.to_string()))
    }

    /// Advances `dt` seconds, takes in what arrived, and returns the
    /// events (see the class docs).
    fn update<'py>(&mut self, py: Python<'py>, dt: f64) -> PyResult<Vec<Bound<'py, PyTuple>>> {
        self.inner.update(seconds(dt, "dt")?);
        let mut out = Vec::new();
        for e in self.inner.drain_events() {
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
        self.inner.flush();
    }

    /// Makes what this session sends arrive late (`latency`, plus or minus
    /// `jitter` seconds), get lost (`loss`, 0 to 1) or arrive twice
    /// (`duplicate`), for trying a game over a bad connection. All zero
    /// turns it off.
    #[pyo3(signature = (latency=0.0, jitter=0.0, loss=0.0, duplicate=0.0))]
    fn simulate(&mut self, latency: f64, jitter: f64, loss: f64, duplicate: f64) {
        self.inner.simulate(LinkConditions {
            latency,
            jitter,
            loss,
            duplicate,
        });
    }

    /// How many seconds of silence drop a connection (5 by default).
    fn set_timeout(&mut self, seconds_: f64) -> PyResult<()> {
        self.inner.set_timeout(seconds(seconds_, "the timeout")?);
        Ok(())
    }

    /// `"offline"`, `"hosting"`, `"connecting"` or `"client"`.
    #[getter]
    fn mode(&self) -> &'static str {
        self.inner.mode().name()
    }

    /// Your player id (1 offline and when hosting, 0 while connecting).
    #[getter]
    fn me(&self) -> u64 {
        self.inner.me()
    }

    /// `[(id, name), ...]` for everyone in the game.
    #[getter]
    fn players(&self) -> Vec<(u64, String)> {
        self.inner
            .players()
            .into_iter()
            .map(|p| (p.id, p.name))
            .collect()
    }

    /// The port hosted on (or sent from), or None offline.
    #[getter]
    fn port(&self) -> Option<u16> {
        self.inner.port()
    }

    /// The round-trip time in seconds: to the server (a client) or to
    /// `player` (the host).
    #[pyo3(signature = (player=None))]
    fn rtt(&self, player: Option<u64>) -> f64 {
        self.inner.rtt(player)
    }

    /// `(sent, received)` bytes per second.
    #[getter]
    fn bandwidth(&self) -> (f64, f64) {
        self.inner.bandwidth()
    }

    fn __repr__(&self) -> String {
        format!(
            "NetSession({}, me={}, players={})",
            self.inner.mode().name(),
            self.inner.me(),
            self.inner.players().len()
        )
    }
}
