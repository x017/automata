//! AUTOMATA multiplayer connections (ROADMAP F1b, F1e, F1f, F1g).
//!
//! A [`Session`] is one machine's side of a network game: offline,
//! hosting, connecting or a client. It gives scripts players, join and
//! leave events, and named messages. Replication (F1c) is driven by
//! `automata_core::net` from the world-free parts in [`replication`].
//!
//! The layers, bottom up:
//!
//! - a [`Transport`] moves datagrams: [`UdpTransport`] on desktop and
//!   Android, [`MemoryTransport`] in one process (tests, several scenes
//!   side by side), WebSockets for browsers (F1f: a host listens for them
//!   on its port too, [`HostTransport`]; in the web player the page holds
//!   the socket, [`page`]), with [`Conditioned`] wrapped around any of
//!   them to add latency, jitter, loss and duplicates on purpose;
//! - a small handshake ([`wire`]): the server only keeps state for a client
//!   that proved it receives at its address, and refuses other games,
//!   other versions, and a full game;
//! - [renet](https://github.com/lucaspoffo/renet)'s channels (reliable
//!   ordered and unreliable), acks, fragmentation and round-trip times,
//!   which are sans-IO and so don't care what carries their bytes;
//! - the session: players, routing (`Target::All` from a client goes
//!   through the server, which stamps the real sender), events;
//! - finding games: a [`LanSearch`] asks the LAN's servers who they are
//!   (F1e), and a host can be a *dedicated* server, which isn't a player
//!   ([`Session::set_dedicated`]);
//! - playing over the internet without opening ports (F1g): a host and its
//!   players connect out to a [`Relay`] (`automata-cli relay`), which
//!   gives the host a short [`JoinCode`] (`ABCD-12`) and passes packets
//!   between them ([`relay`], [`Session::host_relay`]).
//!
//! ```
//! use automata_net::{Identity, MemoryNetwork, NetEvent, Session, Target};
//! use std::time::Duration;
//!
//! let net = MemoryNetwork::new();
//! let me = |name: &str| Identity { game: "Demo".into(), version: "1".into(), name: name.into() };
//! let mut host = Session::new();
//! host.host(Box::new(net.bind(7777).unwrap()), me("Ann"), 4).unwrap();
//! let mut guest = Session::new();
//! guest.join(Box::new(net.bind(0).unwrap()), automata_net::Addr::Memory(7777), me("Bo"));
//! for _ in 0..10 {
//!     for s in [&mut host, &mut guest] {
//!         s.update(Duration::from_millis(16));
//!         s.flush();
//!     }
//! }
//! assert_eq!(guest.players().len(), 2);
//! guest.send("hello", b"hi", Target::Server, true).unwrap();
//! guest.flush();
//! host.update(Duration::from_millis(16));
//! assert!(host.drain_events().iter().any(|e| matches!(e,
//!     NetEvent::Message { from: 2, name, .. } if name == "hello")));
//! ```

mod conditioner;
mod lan;
pub mod page;
pub mod relay;
pub mod replication;
mod session;
pub mod steam;
mod transport;
// The web build reaches servers through the page (`page`) and can't host,
// so it leaves the sockets' side of WebSockets out.
#[cfg(not(target_os = "emscripten"))]
pub mod local;
#[cfg(not(target_os = "emscripten"))]
mod websocket;
pub mod wire;

pub use conditioner::{Conditioned, LinkConditions};
pub use lan::{LanGame, LanSearch, LAN_PORTS};
#[cfg(not(target_os = "emscripten"))]
pub use local::{new_token, LocalClient, LocalConfig, LocalEvent, LocalServer};
pub use relay::{JoinCode, RelayClient, RELAY_PORT};
#[cfg(not(target_os = "emscripten"))]
pub use relay::{Relay, RelayHost};
pub use session::{
    Identity, Mode, NetError, NetEvent, Player, Session, Target, DEFAULT_PORT, HOST_ID,
    MAX_MESSAGE, MAX_MESSAGE_NAME, MAX_PLAYERS, MAX_PLAYER_NAME, MAX_SYSTEM_MESSAGE,
};
pub use steam::{SteamLink, SteamTransport};
pub use transport::{
    resolve, Addr, MemoryNetwork, MemoryTransport, Transport, UdpTransport, MAX_PACKET,
};
#[cfg(not(target_os = "emscripten"))]
pub use websocket::{base64, HostTransport, WsClient, WsListener};

#[cfg(test)]
mod tests;
