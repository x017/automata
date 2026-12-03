//! `ctx.net` in Play mode: Oberon runs the game's network session, so a
//! scene playing in the editor can host a game or join one (another
//! Oberon, `run_scene`, or an exported build). Scripts run in the bridge's
//! Python process, so their requests come in the frame reply
//! ([`NetOp`]s, as `script_api.FrameOutput.net` describes them) and the
//! session's news goes out with the next frame (`"net"`: state and
//! events, as `script_api.Backend.take_net` describes them).

use std::time::Duration;

use automata_net::{Identity, LinkConditions, NetEvent, Session, Target};

use crate::json::Json;

/// One `ctx.net` request.
#[derive(Debug, Clone, PartialEq)]
pub enum NetOp {
    /// `ctx.net.host(...)`.
    Host {
        /// UDP port (or memory port).
        port: u16,
        /// Players allowed, the host included.
        max_players: u16,
        /// The game, its version and the player's name.
        identity: Identity,
        /// Host on the in-process network.
        memory: bool,
        /// Host as a dedicated server (not a player).
        dedicated: bool,
        /// Host through this relay instead (`host(relay=True)`): players
        /// join with the code it gives.
        relay: Option<String>,
    },
    /// `ctx.net.join(...)`.
    Join {
        /// What the player typed.
        address: String,
        /// The game, its version and the player's name.
        identity: Identity,
        /// The relay a join code goes through.
        relay: Option<String>,
    },
    /// `ctx.net.leave()`.
    Leave,
    /// `ctx.net.kick(player)`.
    Kick(u64),
    /// `ctx.net.send(...)`: the data is JSON text.
    Send {
        /// The message's name.
        name: String,
        /// Its data, as JSON text.
        data: String,
        /// Who it's for.
        to: Target,
        /// Resent until it arrives.
        reliable: bool,
    },
    /// `ctx.net.simulate(...)`.
    Simulate(LinkConditions),
    /// A LAN search on or off (`ctx.net.lan_games`, `search_lan`).
    Lan {
        /// Search (or stop).
        on: bool,
        /// The game to look for.
        game: String,
        /// Its version (others are listed as not compatible).
        version: String,
        /// Look on the in-process network.
        memory: bool,
    },
    /// A game over Steam (`host(steam=...)`, joining a Steam lobby or
    /// user). Play doesn't run Steam (only exported games started by
    /// Steam do), so it ends at once and says why.
    Steam {
        /// Hosting (else joining).
        hosting: bool,
        /// What was joined (`"lobby:<id>"` / `"steam:<id>"`).
        address: String,
    },
}

/// Why Play can't go over Steam.
pub const NO_STEAM: &str = "Oberon's Play doesn't run Steam: try it in an exported game started \
                            with Steam running (Build › Export, with a Steam app id)";

fn identity(a: &Json) -> Identity {
    let text = |k: &str| {
        a.get(k)
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_string()
    };
    Identity {
        game: text("game"),
        version: text("version"),
        name: text("name"),
    }
}

fn relay(a: &Json) -> Option<String> {
    a.get("relay")
        .and_then(Json::as_str)
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map(String::from)
}

fn target(v: &Json) -> Option<Target> {
    match v {
        Json::Str(s) => match s.as_str() {
            "server" | "host" => Some(Target::Server),
            "all" => Some(Target::All),
            "others" => Some(Target::Others),
            _ => None,
        },
        Json::Int(id) => u64::try_from(*id).ok().map(Target::Player),
        _ => None,
    }
}

/// Parses one request; `None` for anything malformed.
#[must_use]
pub fn parse_op(v: &Json) -> Option<NetOp> {
    let a = v.as_arr()?;
    let num = |j: &Json, k: &str| j.get(k).and_then(Json::as_f64).unwrap_or(0.0);
    Some(match a.first()?.as_str()? {
        "host"
            if a.get(1)?
                .get("steam")
                .is_some_and(|k| !matches!(k, Json::Null | Json::Bool(false))) =>
        {
            NetOp::Steam {
                hosting: true,
                address: String::new(),
            }
        }
        "join" if a.get(1)?.get("lobby").is_some() || a.get(1)?.get("steam_user").is_some() => {
            NetOp::Steam {
                hosting: false,
                address: a
                    .get(1)?
                    .get("address")
                    .and_then(Json::as_str)
                    .unwrap_or_default()
                    .to_string(),
            }
        }
        "host" => {
            let o = a.get(1)?;
            NetOp::Host {
                port: u16::try_from(o.get("port")?.as_i64()?).ok()?,
                max_players: u16::try_from(o.get("max_players")?.as_i64()?).ok()?,
                identity: identity(o),
                memory: o.get("memory").and_then(Json::as_bool).unwrap_or(false),
                dedicated: o.get("dedicated").and_then(Json::as_bool).unwrap_or(false),
                relay: relay(o),
            }
        }
        "join" => {
            let o = a.get(1)?;
            NetOp::Join {
                address: o.get("address")?.as_str()?.to_string(),
                identity: identity(o),
                relay: relay(o),
            }
        }
        "leave" => NetOp::Leave,
        "kick" => NetOp::Kick(u64::try_from(a.get(1)?.as_i64()?).ok()?),
        "send" => NetOp::Send {
            name: a.get(1)?.as_str()?.to_string(),
            data: a.get(2)?.as_str()?.to_string(),
            to: target(a.get(3)?)?,
            reliable: a.get(4).and_then(Json::as_bool).unwrap_or(true),
        },
        "lan" => {
            let o = a.get(1)?;
            let text = |k: &str| {
                o.get(k)
                    .and_then(Json::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            NetOp::Lan {
                on: o.get("on").and_then(Json::as_bool).unwrap_or(false),
                game: text("game"),
                version: text("version"),
                memory: o.get("memory").and_then(Json::as_bool).unwrap_or(false),
            }
        }
        "simulate" => {
            let o = a.get(1)?;
            NetOp::Simulate(LinkConditions {
                latency: num(o, "latency"),
                jitter: num(o, "jitter"),
                loss: num(o, "loss"),
                duplicate: num(o, "duplicate"),
            })
        }
        _ => return None,
    })
}

/// One frame's network figures, for the Profiler's Network view.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NetSample {
    /// `"hosting"`, `"client"`, `"connecting"` or `"offline"`.
    pub mode: &'static str,
    /// The port hosted on (or sent from).
    pub port: Option<u16>,
    /// Round trip in milliseconds: a client's to the host; the host's to
    /// its slowest player.
    pub rtt_ms: f32,
    /// Bytes per second sent, over the last moment.
    pub sent: f32,
    /// Bytes per second received.
    pub received: f32,
    /// The largest replication message of the last send (the biggest
    /// per-player snapshot on the host), in bytes.
    pub snapshot_bytes: usize,
    /// All of the last send's replication messages, in bytes.
    pub snapshot_total: usize,
    /// The last replication message received, in bytes.
    pub received_bytes: usize,
    /// Network objects copied.
    pub objects: usize,
    /// Everyone in the game: id, name, round trip in ms (the host measures
    /// each player; a client only the host).
    pub players: Vec<(u64, String, f32)>,
    /// The simulated connection (all zeros: none).
    pub conditions: LinkConditions,
    /// The join code, when hosting through a relay.
    pub code: Option<String>,
}

/// Play's network session.
#[derive(Default)]
pub struct PlayNet {
    session: Session,
    /// Play time at the last update (the session's clock follows it).
    clock: f32,
    /// Whether scripts have used `ctx.net` (until then, frames carry no
    /// `"net"`).
    used: bool,
    /// Copies the scene's Network Objects over the session (F1c).
    replicator: automata_core::net::Replicator,
    /// Problems with requests, for the Console.
    pub warnings: Vec<String>,
    /// Games that ended before they began (over Steam), for the next
    /// frame's `net:disconnected`.
    ended: Vec<String>,
}

impl PlayNet {
    /// The session (for tests and the Profiler).
    #[must_use]
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The replicator (for rewinding to what a player saw).
    #[must_use]
    pub fn replicator(&self) -> &automata_core::net::Replicator {
        &self.replicator
    }

    /// Advances the session to Play time `elapsed`, takes in what
    /// arrived, and returns the frame's `"net"` (None until scripts use
    /// `ctx.net`).
    pub fn news(&mut self, elapsed: f32) -> Option<Json> {
        if !self.used {
            return None;
        }
        let dt = (elapsed - self.clock).max(0.0);
        self.clock = elapsed;
        self.session.update(Duration::from_secs_f32(dt.min(3600.0)));
        let ended = std::mem::take(&mut self.ended)
            .into_iter()
            .map(|reason| Json::Arr(vec!["disconnected".into(), reason.into()]));
        let events: Vec<Json> = ended
            .chain(self.session.drain_events().into_iter().map(|e| {
                Json::Arr(match e {
                    NetEvent::Connected { me } => vec!["connected".into(), id(me)],
                    NetEvent::PlayerJoined { id: p, name } => {
                        vec!["player_joined".into(), id(p), name.into()]
                    }
                    NetEvent::PlayerLeft {
                        id: p,
                        name,
                        reason,
                    } => vec!["player_left".into(), id(p), name.into(), reason.into()],
                    NetEvent::Disconnected { reason } => {
                        vec!["disconnected".into(), reason.into()]
                    }
                    NetEvent::Message { from, name, data } => vec![
                        "message".into(),
                        id(from),
                        name.into(),
                        String::from_utf8_lossy(&data).into_owned().into(),
                    ],
                })
            }))
            .collect();
        Some(Json::obj([
            ("state", self.state()),
            ("events", Json::Arr(events)),
        ]))
    }

    /// The state scripts see (`ctx.net.mode`, `.players`...).
    #[must_use]
    pub fn state(&self) -> Json {
        let s = &self.session;
        let hosting = s.mode() == automata_net::Mode::Hosting;
        let players = s
            .players()
            .into_iter()
            .map(|p| {
                let rtt = if hosting { s.rtt(Some(p.id)) } else { 0.0 };
                Json::Arr(vec![id(p.id), p.name.into(), rtt.into()])
            })
            .collect();
        let (sent, received) = s.bandwidth();
        let lan = s
            .lan_games()
            .into_iter()
            .map(|g| {
                Json::Arr(vec![
                    g.address.to_string().into(),
                    g.name.into(),
                    Json::Int(i64::from(g.players)),
                    Json::Int(i64::from(g.max_players)),
                    Json::Bool(g.dedicated),
                    Json::Bool(g.compatible),
                    g.ping.into(),
                ])
            })
            .collect();
        Json::obj([
            ("dedicated", Json::Bool(s.dedicated())),
            ("lan", Json::Arr(lan)),
            ("mode", s.mode().name().into()),
            ("me", id(s.me())),
            ("players", Json::Arr(players)),
            ("rtt", if hosting { 0.0 } else { s.rtt(None) }.into()),
            (
                "port",
                s.port().map_or(Json::Null, |p| Json::Int(i64::from(p))),
            ),
            ("bw", Json::Arr(vec![sent.into(), received.into()])),
            ("code", s.join_code().map_or(Json::Null, Json::from)),
        ])
    }

    /// Runs a reply's requests, then sends what they (and the frame)
    /// queued.
    pub fn apply(&mut self, ops: &[NetOp]) {
        if ops.is_empty() && !self.used {
            return;
        }
        self.used = true;
        for op in ops {
            let result = match op {
                NetOp::Host {
                    port,
                    max_players,
                    identity,
                    memory,
                    dedicated,
                    relay,
                } => {
                    self.session.set_dedicated(*dedicated);
                    match relay {
                        Some(relay) => {
                            self.session
                                .host_relay(relay, identity.clone(), *max_players)
                        }
                        None => {
                            self.session
                                .host_on(*port, *memory, identity.clone(), *max_players)
                        }
                    }
                }
                NetOp::Lan {
                    on: true,
                    game,
                    version,
                    memory,
                } => self
                    .session
                    .search_lan(game, version, *memory)
                    .map_err(|e| {
                        automata_net::NetError::Invalid(format!("couldn't look for LAN games: {e}"))
                    }),
                NetOp::Lan { on: false, .. } => {
                    self.session.stop_lan_search();
                    Ok(())
                }
                NetOp::Join {
                    address,
                    identity,
                    relay,
                } => {
                    if relay.is_some() {
                        self.session.set_relay(relay.as_deref());
                    }
                    self.session.join_address(address, identity.clone());
                    Ok(())
                }
                NetOp::Leave => {
                    self.session.leave();
                    Ok(())
                }
                NetOp::Kick(player) => {
                    self.session.kick(*player);
                    Ok(())
                }
                NetOp::Send {
                    name,
                    data,
                    to,
                    reliable,
                } => self.session.send(name, data.as_bytes(), *to, *reliable),
                NetOp::Simulate(c) => {
                    self.session.simulate(*c);
                    Ok(())
                }
                NetOp::Steam { hosting, address } => {
                    self.session.leave_quietly();
                    self.ended.push(if *hosting {
                        format!("couldn't host on Steam: {NO_STEAM}")
                    } else {
                        format!("couldn't join {address} on Steam: {NO_STEAM}")
                    });
                    Ok(())
                }
            };
            if let Err(e) = result {
                self.warnings.push(format!("ctx.net: {e}"));
            }
        }
        self.session.flush();
    }

    /// Copies the game's Network Objects to and from the other machines
    /// (after the frame's script writes), then sends what's queued.
    pub fn replicate(&mut self, host: &mut dyn automata_core::net::NetHost, now: f64) {
        if !self.used {
            return;
        }
        for problem in self.replicator.update(host, &mut self.session, now) {
            self.warnings.push(format!("network: {problem}"));
        }
    }

    /// This frame's figures for the Profiler.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub fn sample(&self) -> NetSample {
        let s = &self.session;
        let hosting = s.mode() == automata_net::Mode::Hosting;
        let ms = |secs: f64| (secs * 1000.0) as f32;
        let players: Vec<(u64, String, f32)> = s
            .players()
            .into_iter()
            .map(|p| {
                let rtt = if hosting {
                    s.rtt(Some(p.id))
                } else if p.id == automata_net::HOST_ID {
                    s.rtt(None)
                } else {
                    0.0
                };
                (p.id, p.name, ms(rtt))
            })
            .collect();
        let rtt_ms = if hosting {
            players.iter().map(|p| p.2).fold(0.0, f32::max)
        } else {
            ms(s.rtt(None))
        };
        let (sent, received) = s.bandwidth();
        let stats = self.replicator.stats();
        NetSample {
            mode: s.mode().name(),
            port: s.port(),
            rtt_ms,
            sent: sent as f32,
            received: received as f32,
            snapshot_bytes: stats.sent_bytes,
            snapshot_total: stats.sent_total,
            received_bytes: stats.received_bytes,
            objects: stats.objects,
            players,
            conditions: s.conditions(),
            code: s.join_code(),
        }
    }

    /// Whether scripts have used `ctx.net` this Play.
    #[must_use]
    pub fn in_use(&self) -> bool {
        self.used
    }

    /// Whether the replicator is copying objects (hosting, or joined).
    #[must_use]
    pub fn replicating(&self) -> bool {
        self.replicator.is_active()
    }

    /// Leaves any game (Play stopped): a goodbye, so the others needn't
    /// wait for a time-out.
    pub fn stop(&mut self) {
        self.session.leave();
        self.session.flush();
        self.session.drain_events();
    }
}

#[allow(clippy::cast_possible_wrap)]
fn id(v: u64) -> Json {
    Json::Int(v as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(text: &str) -> Option<NetOp> {
        parse_op(&Json::parse(text).unwrap())
    }

    #[test]
    fn steam_games_end_at_once_in_play() {
        let mut net = PlayNet::default();
        net.apply(&[NetOp::Steam {
            hosting: false,
            address: "lobby:12".into(),
        }]);
        let news = net.news(0.1).unwrap();
        let events = news.get("events").unwrap().as_arr().unwrap();
        assert_eq!(events.len(), 1);
        let ev = events[0].as_arr().unwrap();
        assert_eq!(ev[0].as_str(), Some("disconnected"));
        let reason = ev[1].as_str().unwrap();
        assert!(
            reason.starts_with("couldn't join lobby:12 on Steam: Oberon's Play doesn't run Steam")
        );
        assert_eq!(
            news.get("state").unwrap().get("mode").unwrap().as_str(),
            Some("offline")
        );
        assert_eq!(net.warnings, Vec::<String>::new());
        // Only once.
        let again = net.news(0.2).unwrap();
        assert_eq!(again.get("events").unwrap().as_arr().unwrap().len(), 0);
    }

    #[test]
    fn requests_parse() {
        assert_eq!(
            op(
                r#"["host",{"port":7777,"max_players":4,"name":"Ann","game":"G","version":"1","memory":true}]"#
            ),
            Some(NetOp::Host {
                port: 7777,
                max_players: 4,
                identity: Identity {
                    game: "G".into(),
                    version: "1".into(),
                    name: "Ann".into()
                },
                memory: true,
                dedicated: false,
                relay: None
            })
        );
        assert!(matches!(
            op(
                r#"["host",{"port":0,"max_players":4,"name":"Ann","game":"G","version":"1","relay":"relay.example.com"}]"#
            ),
            Some(NetOp::Host { relay: Some(r), .. }) if r == "relay.example.com"
        ));
        assert!(matches!(
            op(r#"["join",{"address":"ABCD-12","name":"","game":"G","version":"","relay":" r:1 "}]"#),
            Some(NetOp::Join { address, relay: Some(r), .. }) if address == "ABCD-12" && r == "r:1"
        ));
        assert!(matches!(
            op(
                r#"["host",{"port":1,"max_players":8,"name":"Box","game":"G","version":"1","dedicated":true}]"#
            ),
            Some(NetOp::Host {
                dedicated: true,
                memory: false,
                ..
            })
        ));
        assert_eq!(
            op(r#"["lan",{"on":true,"game":"G","version":"1","memory":true}]"#),
            Some(NetOp::Lan {
                on: true,
                game: "G".into(),
                version: "1".into(),
                memory: true
            })
        );
        assert!(matches!(
            op(r#"["lan",{"on":false}]"#),
            Some(NetOp::Lan { on: false, .. })
        ));
        assert!(matches!(
            op(r#"["join",{"address":"1.2.3.4","name":"","game":"G","version":""}]"#),
            Some(NetOp::Join { address, .. }) if address == "1.2.3.4"
        ));
        assert_eq!(
            op(
                r#"["host",{"port":0,"max_players":4,"name":"","game":"G","version":"1","steam":"friends"}]"#
            ),
            Some(NetOp::Steam {
                hosting: true,
                address: String::new()
            })
        );
        assert!(matches!(
            op(
                r#"["host",{"port":0,"max_players":4,"name":"","game":"G","version":"1","steam":false}]"#
            ),
            Some(NetOp::Host { .. })
        ));
        assert_eq!(
            op(r#"["join",{"address":"lobby:12","name":"","game":"G","version":"1","lobby":12}]"#),
            Some(NetOp::Steam {
                hosting: false,
                address: "lobby:12".into()
            })
        );
        assert!(matches!(
            op(
                r#"["join",{"address":"steam:5","name":"","game":"G","version":"1","steam_user":5}]"#
            ),
            Some(NetOp::Steam { hosting: false, .. })
        ));
        // Lobby searches and invites need Steam: Play has nothing to do.
        assert_eq!(
            op(r#"["steam_lobbies",{"on":true,"game":"G","version":"1"}]"#),
            None
        );
        assert_eq!(op(r#"["invite"]"#), None);
        assert_eq!(op(r#"["leave"]"#), Some(NetOp::Leave));
        assert_eq!(op(r#"["kick",3]"#), Some(NetOp::Kick(3)));
        assert_eq!(
            op(r#"["send","chat","{\"a\":1}",2,false]"#),
            Some(NetOp::Send {
                name: "chat".into(),
                data: "{\"a\":1}".into(),
                to: Target::Player(2),
                reliable: false
            })
        );
        assert!(matches!(
            op(r#"["send","x","1","others",true]"#),
            Some(NetOp::Send {
                to: Target::Others,
                ..
            })
        ));
        assert_eq!(
            op(r#"["simulate",{"latency":0.1,"jitter":0,"loss":0.5,"duplicate":0}]"#),
            Some(NetOp::Simulate(LinkConditions {
                latency: 0.1,
                jitter: 0.0,
                loss: 0.5,
                duplicate: 0.0
            }))
        );
        for bad in [
            r#"["host",{"port":70000,"max_players":4}]"#,
            r#"["send","x","1","nobody",true]"#,
            r#"["kick",-1]"#,
            r#"["dance"]"#,
            r"[]",
            r#"{"op":"host"}"#,
        ] {
            assert_eq!(op(bad), None, "{bad}");
        }
    }

    #[test]
    fn two_play_sessions_talk_through_requests_and_news() {
        let mut a = PlayNet::default();
        let mut b = PlayNet::default();
        assert_eq!(a.news(0.0), None, "no news until scripts use ctx.net");
        let ident = |n: &str| Identity {
            game: "G".into(),
            version: "1".into(),
            name: n.into(),
        };
        a.apply(&[NetOp::Host {
            port: 39_201,
            max_players: 4,
            identity: ident("Ann"),
            memory: true,
            dedicated: false,
            relay: None,
        }]);
        b.apply(&[NetOp::Join {
            address: "memory:39201".into(),
            identity: ident("Bo"),
            relay: None,
        }]);
        let mut t = 0.0;
        let mut last_b = Json::Null;
        for _ in 0..10 {
            t += 1.0 / 60.0;
            a.news(t);
            last_b = b.news(t).unwrap();
            a.apply(&[]);
            b.apply(&[]);
        }
        let state = b.state();
        assert_eq!(state.get("mode").and_then(Json::as_str), Some("client"));
        assert_eq!(state.get("me").and_then(Json::as_i64), Some(2));
        assert_eq!(
            state
                .get("players")
                .and_then(Json::as_arr)
                .map(<[Json]>::len),
            Some(2)
        );
        assert!(last_b.get("events").is_some());
        let (sa, sb) = (a.sample(), b.sample());
        assert_eq!((sa.mode, sa.port), ("hosting", Some(39_201)));
        assert_eq!(sb.mode, "client");
        let names: Vec<&str> = sa.players.iter().map(|p| p.1.as_str()).collect();
        assert_eq!(names, ["Ann", "Bo"]);
        assert_eq!(sa.objects, 0, "nothing replicated without a scene");
        assert_eq!(PlayNet::default().sample().mode, "offline");

        b.apply(&[NetOp::Send {
            name: "chat".into(),
            data: "[1,2]".into(),
            to: Target::Server,
            reliable: true,
        }]);
        let mut got = None;
        for _ in 0..10 {
            t += 1.0 / 60.0;
            let news = a.news(t).unwrap();
            for e in news
                .get("events")
                .and_then(Json::as_arr)
                .unwrap_or_default()
            {
                if e.as_arr().and_then(|a| a.first()).and_then(Json::as_str) == Some("message") {
                    got = Some(e.dump());
                }
            }
            a.apply(&[]);
            b.news(t);
            b.apply(&[]);
        }
        assert_eq!(got.as_deref(), Some(r#"["message",2,"chat","[1,2]"]"#));

        a.apply(&[NetOp::Send {
            name: "x".repeat(65),
            data: String::new(),
            to: Target::All,
            reliable: true,
        }]);
        assert_eq!(a.warnings.len(), 1);
        a.stop();
        assert_eq!(a.session().mode(), automata_net::Mode::Offline);
        b.stop();
    }

    #[test]
    fn play_finds_lan_games_and_hosts_dedicated_servers() {
        let ident = |n: &str| Identity {
            game: "G".into(),
            version: "1".into(),
            name: n.into(),
        };
        let mut server = PlayNet::default();
        let mut player = PlayNet::default();
        // The last searched port, so no other test's game is found.
        let port = automata_net::DEFAULT_PORT + automata_net::LAN_PORTS - 1;
        server.apply(&[NetOp::Host {
            port,
            max_players: 3,
            identity: ident("Box"),
            memory: true,
            dedicated: true,
            relay: None,
        }]);
        player.apply(&[NetOp::Lan {
            on: true,
            game: "G".into(),
            version: "1".into(),
            memory: true,
        }]);
        let mut t = 0.0;
        for _ in 0..4 {
            t += 1.0 / 60.0;
            server.news(t);
            player.news(t);
            server.apply(&[]);
            player.apply(&[]);
        }
        let state = player.state();
        let lan = state.get("lan").and_then(Json::as_arr).unwrap_or_default();
        let ours: Vec<String> = lan
            .iter()
            .filter(|g| {
                g.as_arr().and_then(|a| a.first()).and_then(Json::as_str)
                    == Some(&format!("memory:{port}"))
            })
            .map(Json::dump)
            .collect();
        assert_eq!(ours.len(), 1, "{lan:?}");
        assert!(ours[0].starts_with(&format!(r#"["memory:{port}","Box",0,3,true,true,"#)));
        assert_eq!(
            server.state().get("dedicated").and_then(Json::as_bool),
            Some(true)
        );
        assert_eq!(
            server.sample().players.len(),
            0,
            "the server isn't a player"
        );
        player.apply(&[NetOp::Lan {
            on: false,
            game: String::new(),
            version: String::new(),
            memory: false,
        }]);
        assert!(!player.session().searching_lan());
        server.stop();
    }

    #[test]
    fn play_hosts_through_a_relay_and_shows_the_join_code() {
        let ident = |n: &str| Identity {
            game: "G".into(),
            version: "1".into(),
            name: n.into(),
        };
        let mut relay = automata_net::Relay::new(Box::new(
            automata_net::MemoryNetwork::global().bind(39_211).unwrap(),
        ));
        let mut host = PlayNet::default();
        let mut player = PlayNet::default();
        host.apply(&[NetOp::Host {
            port: 0,
            max_players: 4,
            identity: ident("Ann"),
            memory: false,
            dedicated: false,
            relay: Some("memory:39211".into()),
        }]);
        let mut t = 0.0;
        let mut frame = |nets: &mut [&mut PlayNet], relay: &mut automata_net::Relay| {
            t += 1.0 / 60.0;
            for n in nets.iter_mut() {
                n.news(t);
                n.apply(&[]);
            }
            relay.update(Duration::from_secs_f32(t));
        };
        for _ in 0..3 {
            frame(&mut [&mut host], &mut relay);
        }
        let code = host
            .state()
            .get("code")
            .and_then(Json::as_str)
            .map(String::from)
            .expect("the relay gave a code");
        assert_eq!(player.state().get("code"), Some(&Json::Null));
        player.apply(&[NetOp::Join {
            address: code.to_lowercase(),
            identity: ident("Bo"),
            relay: Some("memory:39211".into()),
        }]);
        for _ in 0..20 {
            frame(&mut [&mut host, &mut player], &mut relay);
        }
        assert_eq!(
            player.state().get("mode").and_then(Json::as_str),
            Some("client")
        );
        let names: Vec<String> = host.sample().players.into_iter().map(|p| p.1).collect();
        assert_eq!(names, ["Ann", "Bo"]);
        host.stop();
        player.stop();
    }
}
