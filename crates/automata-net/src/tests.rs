//! Sessions talking over in-memory and UDP transports.

use std::time::Duration;

use crate::wire::{Writer, DATA, REQUEST, REQUEST_SIZE};
use crate::*;

const FRAME: Duration = Duration::from_millis(16);

fn id(name: &str) -> Identity {
    Identity {
        game: "Test Game".into(),
        version: "1.0".into(),
        name: name.into(),
    }
}

/// One frame for every session: packets in, then packets out.
fn step(sessions: &mut [&mut Session]) {
    for s in sessions.iter_mut() {
        s.update(FRAME);
    }
    for s in sessions.iter_mut() {
        s.flush();
    }
}

fn run(sessions: &mut [&mut Session], frames: usize) {
    for _ in 0..frames {
        step(sessions);
    }
}

fn host_on(net: &MemoryNetwork, port: u16, max: u16) -> Session {
    let mut s = Session::new();
    s.host(Box::new(net.bind(port).unwrap()), id("Host"), max)
        .unwrap();
    s
}

fn join_to(net: &MemoryNetwork, port: u16, name: &str) -> Session {
    let mut s = Session::new();
    s.join(Box::new(net.bind(0).unwrap()), Addr::Memory(port), id(name));
    s
}

fn messages(s: &mut Session) -> Vec<(u64, String, Vec<u8>)> {
    s.drain_events()
        .into_iter()
        .filter_map(|e| match e {
            NetEvent::Message { from, name, data } => Some((from, name, data)),
            _ => None,
        })
        .collect()
}

fn names(s: &Session) -> Vec<(u64, String)> {
    s.players().into_iter().map(|p| (p.id, p.name)).collect()
}

#[test]
fn hosting_makes_you_player_one() {
    let net = MemoryNetwork::new();
    let mut host = host_on(&net, 1, 4);
    assert_eq!(host.mode(), Mode::Hosting);
    assert_eq!(host.me(), HOST_ID);
    assert_eq!(host.port(), Some(1));
    assert_eq!(
        host.drain_events(),
        vec![
            NetEvent::Connected { me: 1 },
            NetEvent::PlayerJoined {
                id: 1,
                name: "Host".into()
            }
        ]
    );
    assert!(host
        .host(Box::new(net.bind(2).unwrap()), id("x"), 0)
        .is_err());
}

#[test]
fn players_join_and_everyone_hears_about_it() {
    let net = MemoryNetwork::new();
    let mut host = host_on(&net, 7777, 4);
    let mut ann = join_to(&net, 7777, "Ann");
    assert_eq!(ann.mode(), Mode::Connecting);
    assert_eq!(ann.me(), 0);
    run(&mut [&mut host, &mut ann], 10);
    assert_eq!(ann.mode(), Mode::Client);
    assert_eq!(ann.me(), 2);
    let ev = ann.drain_events();
    assert_eq!(
        ev,
        vec![
            NetEvent::Connected { me: 2 },
            NetEvent::PlayerJoined {
                id: 1,
                name: "Host".into()
            },
            NetEvent::PlayerJoined {
                id: 2,
                name: "Ann".into()
            },
        ]
    );
    assert!(host.drain_events().contains(&NetEvent::PlayerJoined {
        id: 2,
        name: "Ann".into()
    }));

    let mut bo = join_to(&net, 7777, "  Bo\n");
    run(&mut [&mut host, &mut ann, &mut bo], 10);
    assert_eq!(bo.me(), 3);
    let all = vec![(1, "Host".into()), (2, "Ann".into()), (3, "Bo".into())];
    assert_eq!(names(&host), all);
    assert_eq!(names(&ann), all);
    assert_eq!(names(&bo), all);
    assert_eq!(
        ann.drain_events(),
        vec![NetEvent::PlayerJoined {
            id: 3,
            name: "Bo".into()
        }]
    );
}

#[test]
fn messages_reach_who_they_are_for() {
    let net = MemoryNetwork::new();
    let mut host = host_on(&net, 7, 4);
    let mut a = join_to(&net, 7, "A");
    let mut b = join_to(&net, 7, "B");
    run(&mut [&mut host, &mut a, &mut b], 10);
    for s in [&mut host, &mut a, &mut b] {
        s.drain_events();
    }

    a.send("to_server", b"1", Target::Server, true).unwrap();
    a.send("to_all", b"2", Target::All, true).unwrap();
    a.send("to_others", b"3", Target::Others, false).unwrap();
    a.send("to_b", b"4", Target::Player(3), true).unwrap();
    a.send("to_host", b"5", Target::Player(1), true).unwrap();
    host.send("h_all", b"6", Target::All, true).unwrap();
    host.send("h_others", b"7", Target::Others, true).unwrap();
    host.send("h_a", b"8", Target::Player(2), true).unwrap();
    host.send("h_self", b"9", Target::Server, true).unwrap();
    host.send("h_nobody", b"0", Target::Player(99), true)
        .unwrap();
    run(&mut [&mut host, &mut a, &mut b], 10);

    let got = |s: &mut Session| {
        let mut m: Vec<String> = messages(s)
            .into_iter()
            .map(|(from, name, data)| format!("{from}:{name}:{}", String::from_utf8_lossy(&data)))
            .collect();
        m.sort();
        m
    };
    assert_eq!(
        got(&mut host),
        [
            "1:h_all:6",
            "1:h_self:9",
            "2:to_all:2",
            "2:to_host:5",
            "2:to_others:3",
            "2:to_server:1"
        ]
    );
    assert_eq!(
        got(&mut a),
        ["1:h_a:8", "1:h_all:6", "1:h_others:7", "2:to_all:2"]
    );
    assert_eq!(
        got(&mut b),
        [
            "1:h_all:6",
            "1:h_others:7",
            "2:to_all:2",
            "2:to_b:4",
            "2:to_others:3"
        ]
    );
}

#[test]
fn reliable_messages_arrive_in_order_over_a_bad_line() {
    let net = MemoryNetwork::new();
    let mut host = host_on(&net, 7, 4);
    let mut a = join_to(&net, 7, "A");
    let bad = LinkConditions {
        latency: 0.08,
        jitter: 0.03,
        loss: 0.2,
        duplicate: 0.05,
    };
    host.simulate(bad);
    a.simulate(bad);
    run(&mut [&mut host, &mut a], 120);
    assert_eq!(a.mode(), Mode::Client, "joins despite the losses");
    assert!(a.rtt(None) > 0.1, "rtt {}", a.rtt(None));
    for s in [&mut host, &mut a] {
        s.drain_events();
    }
    for i in 0..200u32 {
        a.send("n", &i.to_le_bytes(), Target::Server, true).unwrap();
        if i % 10 == 0 {
            step(&mut [&mut host, &mut a]);
        }
    }
    let mut got = Vec::new();
    for _ in 0..400 {
        step(&mut [&mut host, &mut a]);
        got.extend(
            messages(&mut host)
                .into_iter()
                .map(|(_, _, d)| u32::from_le_bytes(d.try_into().unwrap())),
        );
        if got.len() >= 200 {
            break;
        }
    }
    assert_eq!(got, (0..200).collect::<Vec<u32>>());
}

#[test]
fn big_messages_are_split_and_joined_and_too_big_ones_refused() {
    let net = MemoryNetwork::new();
    let mut host = host_on(&net, 7, 4);
    let mut a = join_to(&net, 7, "A");
    run(&mut [&mut host, &mut a], 10);
    host.drain_events();
    let big: Vec<u8> = (0..MAX_MESSAGE)
        .map(|i| u8::try_from(i % 251).unwrap())
        .collect();
    a.send("big", &big, Target::Server, true).unwrap();
    run(&mut [&mut host, &mut a], 30);
    let got = messages(&mut host);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].2, big);

    let err = a
        .send("big", &vec![0; MAX_MESSAGE + 1], Target::Server, true)
        .unwrap_err();
    assert!(err.to_string().contains("at most 32768 bytes"), "{err}");
    assert!(a
        .send(&"n".repeat(MAX_MESSAGE_NAME + 1), b"", Target::All, true)
        .is_err());
}

#[test]
fn offline_messages_to_yourself_still_arrive() {
    let mut s = Session::new();
    assert_eq!(s.mode(), Mode::Offline);
    assert_eq!(s.me(), HOST_ID);
    assert_eq!(s.players(), vec![]);
    s.send("a", b"1", Target::Server, true).unwrap();
    s.send("b", b"2", Target::All, false).unwrap();
    s.send("c", b"3", Target::Others, true).unwrap();
    s.send("d", b"4", Target::Player(1), true).unwrap();
    s.send("e", b"5", Target::Player(2), true).unwrap();
    s.update(FRAME);
    let got: Vec<String> = messages(&mut s).into_iter().map(|m| m.1).collect();
    assert_eq!(got, ["a", "b", "d"]);
    s.leave();
    assert!(s.drain_events().is_empty(), "leaving offline does nothing");
}

#[test]
fn a_full_game_and_other_games_are_refused() {
    let net = MemoryNetwork::new();
    let mut host = host_on(&net, 7, 2);
    let mut a = join_to(&net, 7, "A");
    run(&mut [&mut host, &mut a], 10);
    let mut b = join_to(&net, 7, "B");
    run(&mut [&mut host, &mut a, &mut b], 10);
    assert_eq!(b.mode(), Mode::Offline);
    assert_eq!(
        b.drain_events(),
        vec![NetEvent::Disconnected {
            reason: "full".into()
        }]
    );

    let mut other = Session::new();
    other.join(
        Box::new(net.bind(0).unwrap()),
        Addr::Memory(7),
        Identity {
            game: "Another Game".into(),
            ..id("C")
        },
    );
    let mut old = Session::new();
    old.join(
        Box::new(net.bind(0).unwrap()),
        Addr::Memory(7),
        Identity {
            version: "0.9".into(),
            ..id("D")
        },
    );
    run(&mut [&mut host, &mut other, &mut old], 10);
    assert_eq!(
        other.drain_events(),
        vec![NetEvent::Disconnected {
            reason: "wrong game".into()
        }]
    );
    assert_eq!(
        old.drain_events(),
        vec![NetEvent::Disconnected {
            reason: "wrong version".into()
        }]
    );
    assert_eq!(host.players().len(), 2);
}

#[test]
fn nobody_there_means_no_answer() {
    let net = MemoryNetwork::new();
    let mut a = join_to(&net, 4242, "A");
    run(&mut [&mut a], 60 * 6);
    assert_eq!(
        a.drain_events(),
        vec![NetEvent::Disconnected {
            reason: "no answer".into()
        }]
    );
    let mut b = Session::new();
    b.join_address("not an address at all:x", id("B"));
    let ev = b.drain_events();
    assert!(
        matches!(&ev[..], [NetEvent::Disconnected { reason }] if reason.starts_with("couldn't join")),
        "{ev:?}"
    );
}

#[test]
fn leaving_and_closing_tell_the_others() {
    let net = MemoryNetwork::new();
    let mut host = host_on(&net, 7, 4);
    let mut a = join_to(&net, 7, "A");
    let mut b = join_to(&net, 7, "B");
    run(&mut [&mut host, &mut a, &mut b], 10);
    for s in [&mut host, &mut a, &mut b] {
        s.drain_events();
    }
    a.leave();
    assert_eq!(a.mode(), Mode::Offline);
    assert_eq!(
        a.drain_events(),
        vec![NetEvent::Disconnected {
            reason: "left".into()
        }]
    );
    run(&mut [&mut host, &mut b], 10);
    let left = NetEvent::PlayerLeft {
        id: 2,
        name: "A".into(),
        reason: "left".into(),
    };
    assert_eq!(host.drain_events(), vec![left.clone()]);
    assert_eq!(b.drain_events(), vec![left]);

    host.leave();
    run(&mut [&mut b], 3);
    assert_eq!(
        b.drain_events(),
        vec![NetEvent::Disconnected {
            reason: "server closed".into()
        }]
    );
    assert_eq!(b.players(), vec![]);
    assert_eq!(
        b.me(),
        HOST_ID,
        "offline again: player one of your own game"
    );
}

#[test]
fn the_host_can_kick() {
    let net = MemoryNetwork::new();
    let mut host = host_on(&net, 7, 4);
    let mut a = join_to(&net, 7, "A");
    run(&mut [&mut host, &mut a], 10);
    a.drain_events();
    assert!(!a.kick(1), "only the host kicks");
    assert!(!host.kick(1), "not yourself");
    assert!(host.kick(2));
    assert!(!host.kick(2));
    run(&mut [&mut host, &mut a], 3);
    assert_eq!(
        a.drain_events(),
        vec![NetEvent::Disconnected {
            reason: "kicked".into()
        }]
    );
}

#[test]
fn silence_times_out_on_both_sides() {
    let net = MemoryNetwork::new();
    let mut host = host_on(&net, 7, 4);
    let mut a = join_to(&net, 7, "A");
    host.set_timeout(Duration::from_secs(1));
    a.set_timeout(Duration::from_secs(1));
    run(&mut [&mut host, &mut a], 10);
    host.drain_events();
    a.drain_events();
    // Quiet connections stay up: keep-alives.
    run(&mut [&mut host, &mut a], 120);
    assert_eq!(a.mode(), Mode::Client);
    // The line goes dead.
    let dead = LinkConditions {
        loss: 1.0,
        ..LinkConditions::default()
    };
    host.simulate(dead);
    a.simulate(dead);
    run(&mut [&mut host, &mut a], 90);
    assert_eq!(
        a.drain_events(),
        vec![NetEvent::Disconnected {
            reason: "timed out".into()
        }]
    );
    assert_eq!(
        host.drain_events(),
        vec![NetEvent::PlayerLeft {
            id: 2,
            name: "A".into(),
            reason: "timed out".into()
        }]
    );
}

#[test]
fn spoofed_and_stray_packets_change_nothing() {
    let net = MemoryNetwork::new();
    let mut host = host_on(&net, 7, 4);
    host.drain_events();
    let mut raw = net.bind(50).unwrap();
    // Data from a stranger, a short request, a response with a made-up
    // cookie, and junk.
    raw.send(Addr::Memory(7), &[DATA, 1, 2, 3]);
    raw.send(Addr::Memory(7), &Writer::kind(REQUEST).bytes(b"AUTM").0);
    raw.send(
        Addr::Memory(7),
        &Writer::kind(crate::wire::RESPONSE)
            .u64(0)
            .u64(0)
            .u64(1)
            .u64(12345)
            .str8("Eve")
            .0,
    );
    raw.send(Addr::Memory(7), &[200; 30]);
    raw.send(Addr::Memory(7), &[]);
    run(&mut [&mut host], 3);
    assert_eq!(host.drain_events(), vec![]);
    assert_eq!(host.players().len(), 1);
    // A padded request is answered with something smaller.
    let req = Writer::kind(REQUEST)
        .bytes(b"AUTM")
        .u16(crate::wire::PROTOCOL)
        .u64(0)
        .u64(0)
        .u64(9)
        .pad_to(REQUEST_SIZE)
        .0;
    raw.send(Addr::Memory(7), &req);
    run(&mut [&mut host], 1);
    let (_, reply) = raw.recv().expect("an answer");
    assert!(reply.len() < req.len());
}

#[test]
fn ids_are_not_reused_and_names_are_tidied() {
    let net = MemoryNetwork::new();
    let mut host = host_on(&net, 7, 8);
    let mut a = join_to(&net, 7, "");
    run(&mut [&mut host, &mut a], 10);
    a.leave();
    let mut b = join_to(&net, 7, &"é".repeat(40));
    run(&mut [&mut host, &mut b], 10);
    let players = names(&host);
    assert_eq!(players[0], (1, "Host".into()));
    assert_eq!(players[1].0, 3, "player 2 left; ids aren't reused");
    assert_eq!(players[1].1, "é".repeat(16), "cut to 32 bytes");
    assert_eq!(a.mode(), Mode::Offline);
    let mut c = join_to(&net, 7, "");
    run(&mut [&mut host, &mut c], 10);
    assert_eq!(names(&host)[2], (4, "Player 4".into()));
}

#[test]
fn hosting_on_a_taken_port_says_why() {
    let mut a = Session::new();
    a.host_on(0, false, id("A"), 4).unwrap();
    let port = a.port().unwrap();
    let mut b = Session::new();
    b.host_on(port, false, id("B"), 4).unwrap();
    let ev = b.drain_events();
    assert!(
        matches!(&ev[..], [NetEvent::Disconnected { reason }] if reason.starts_with(&format!("couldn't host on port {port}"))),
        "{ev:?}"
    );
    assert_eq!(b.mode(), Mode::Offline);
}

#[test]
fn two_sessions_play_over_real_udp() {
    let mut host = Session::new();
    host.host_on(0, false, id("Host"), 4).unwrap();
    let port = host.port().unwrap();
    let mut guest = Session::new();
    guest.join_address(&format!("127.0.0.1:{port}"), id("Guest"));
    let mut ok = false;
    for _ in 0..300 {
        step(&mut [&mut host, &mut guest]);
        if guest.mode() == Mode::Client {
            ok = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(ok, "joined over UDP");
    guest.drain_events();
    host.drain_events();
    guest.send("hi", b"there", Target::Others, true).unwrap();
    host.send("yo", b"back", Target::Player(2), false).unwrap();
    let (mut h, mut g) = (Vec::new(), Vec::new());
    for _ in 0..300 {
        step(&mut [&mut host, &mut guest]);
        h.extend(messages(&mut host));
        g.extend(messages(&mut guest));
        if !h.is_empty() && !g.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(h, vec![(2, "hi".into(), b"there".to_vec())]);
    assert_eq!(g, vec![(1, "yo".into(), b"back".to_vec())]);
}

#[test]
fn the_global_memory_network_works_by_address() {
    let mut host = Session::new();
    host.host_on(39_001, true, id("Host"), 4).unwrap();
    let mut guest = Session::new();
    guest.join_address("memory:39001", id("Guest"));
    run(&mut [&mut host, &mut guest], 10);
    assert_eq!(guest.mode(), Mode::Client);
    assert!(guest.bandwidth().0 > 0.0 || guest.bandwidth().1 > 0.0);
    host.leave();
}

fn systems(s: &mut Session) -> Vec<(u64, Vec<u8>)> {
    assert_eq!(
        messages(s),
        Vec::new(),
        "system traffic leaked into script messages"
    );
    s.drain_system()
}

#[test]
fn system_messages_go_between_server_and_clients_only() {
    let net = MemoryNetwork::new();
    let mut host = host_on(&net, 1, 4);
    let mut a = join_to(&net, 1, "A");
    let mut b = join_to(&net, 1, "B");
    run(&mut [&mut host, &mut a, &mut b], 30);
    for s in [&mut host, &mut a, &mut b] {
        s.drain_events();
    }
    let (ida, idb) = (a.me(), b.me());
    // Host to one client, then to all; never to itself.
    host.send_system(b"one", Target::Player(ida), true).unwrap();
    host.send_system(b"all", Target::All, false).unwrap();
    run(&mut [&mut host, &mut a, &mut b], 10);
    assert_eq!(systems(&mut host), Vec::new());
    assert_eq!(
        systems(&mut a),
        vec![(HOST_ID, b"one".to_vec()), (HOST_ID, b"all".to_vec())]
    );
    assert_eq!(systems(&mut b), vec![(HOST_ID, b"all".to_vec())]);
    // A client's go to the server, never on to others (whatever the target).
    b.send_system(b"up", Target::Player(ida), true).unwrap();
    run(&mut [&mut host, &mut a, &mut b], 10);
    assert_eq!(systems(&mut host), vec![(idb, b"up".to_vec())]);
    assert_eq!(systems(&mut a), Vec::new());
    assert_eq!(systems(&mut b), Vec::new());
    // Big ones are fine up to the limit; offline they go nowhere.
    let big = vec![7u8; 100_000];
    host.send_system(&big, Target::Player(idb), true).unwrap();
    run(&mut [&mut host, &mut a, &mut b], 30);
    assert_eq!(systems(&mut b), vec![(HOST_ID, big)]);
    assert!(host
        .send_system(&vec![0; MAX_SYSTEM_MESSAGE + 1], Target::All, true)
        .is_err());
    let mut offline = Session::new();
    offline.send_system(b"x", Target::All, true).unwrap();
    assert_eq!(offline.drain_system(), Vec::new());
}

// --- F1e: finding games, dedicated servers ------------------------------

fn host_as(net: &MemoryNetwork, port: u16, max: u16, who: Identity, dedicated: bool) -> Session {
    let mut s = Session::new();
    s.set_dedicated(dedicated);
    s.host(Box::new(net.bind(port).unwrap()), who, max).unwrap();
    s
}

fn search_step(search: &mut LanSearch, sessions: &mut [&mut Session]) {
    step(sessions);
    search.update(FRAME);
}

#[test]
fn a_lan_search_finds_this_games_servers_only() {
    let net = MemoryNetwork::new();
    let mut ann = host_as(&net, DEFAULT_PORT, 4, id("Ann"), false);
    let mut other = host_as(
        &net,
        DEFAULT_PORT + 1,
        4,
        Identity {
            game: "Another Game".into(),
            ..id("Zed")
        },
        false,
    );
    let mut old = host_as(
        &net,
        DEFAULT_PORT + 2,
        4,
        Identity {
            version: "0.9".into(),
            ..id("Old")
        },
        false,
    );
    let mut boxed = host_as(&net, DEFAULT_PORT + LAN_PORTS - 1, 8, id("Box"), true);
    // Off the searched ports: joined by address only.
    let mut far = host_as(&net, DEFAULT_PORT + LAN_PORTS, 4, id("Far"), false);
    let mut search = LanSearch::memory(&net, "Test Game", "1.0").unwrap();
    for _ in 0..5 {
        search_step(
            &mut search,
            &mut [&mut ann, &mut other, &mut old, &mut boxed, &mut far],
        );
    }
    let games = search.games();
    let seen: Vec<(&str, Addr, u16, u16, bool, bool)> = games
        .iter()
        .map(|g| {
            (
                g.name.as_str(),
                g.address,
                g.players,
                g.max_players,
                g.dedicated,
                g.compatible,
            )
        })
        .collect();
    assert_eq!(
        seen,
        vec![
            ("Ann", Addr::Memory(DEFAULT_PORT), 1, 4, false, true),
            ("Box", Addr::Memory(DEFAULT_PORT + 9), 0, 8, true, true),
            ("Old", Addr::Memory(DEFAULT_PORT + 2), 1, 4, false, false),
        ]
    );
    assert!(games.iter().all(|g| g.open() && g.ping < 0.1));

    // A player joins Ann's game: the next answer says so.
    let mut bo = join_to(&net, DEFAULT_PORT, "Bo");
    for _ in 0..80 {
        search_step(&mut search, &mut [&mut ann, &mut bo, &mut boxed, &mut old]);
    }
    let ann_game = search
        .games()
        .into_iter()
        .find(|g| g.name == "Ann")
        .unwrap();
    assert_eq!(ann_game.players, 2);

    // Ann stops hosting: her game drops off the list after a while.
    ann.leave();
    for _ in 0..30 {
        search_step(&mut search, &mut [&mut boxed, &mut old]);
    }
    assert!(
        search.games().iter().any(|g| g.name == "Ann"),
        "not at once"
    );
    for _ in 0..260 {
        search_step(&mut search, &mut [&mut boxed, &mut old]);
    }
    let names: Vec<String> = search.games().into_iter().map(|g| g.name).collect();
    assert_eq!(names, ["Box", "Old"]);
}

#[test]
fn a_dedicated_server_is_not_a_player() {
    let net = MemoryNetwork::new();
    let mut server = host_as(&net, 7, 2, id("Box"), true);
    assert!(server.dedicated());
    assert_eq!(server.me(), HOST_ID);
    assert_eq!(server.drain_events(), vec![NetEvent::Connected { me: 1 }]);
    assert_eq!(server.players().len(), 0);

    let mut ann = join_to(&net, 7, "Ann");
    let mut bo = join_to(&net, 7, "Bo");
    run(&mut [&mut server, &mut ann, &mut bo], 10);
    let both = vec![(2, "Ann".to_string()), (3, "Bo".to_string())];
    assert_eq!(names(&server), both);
    assert_eq!(names(&ann), both);
    assert_eq!(names(&bo), both);
    let joined: Vec<u64> = server
        .drain_events()
        .into_iter()
        .filter_map(|e| match e {
            NetEvent::PlayerJoined { id, .. } => Some(id),
            _ => None,
        })
        .collect();
    assert_eq!(joined, [2, 3]);

    // max_players counts the players only: a third is refused.
    let mut cy = join_to(&net, 7, "Cy");
    run(&mut [&mut server, &mut ann, &mut bo, &mut cy], 10);
    assert!(cy.drain_events().contains(&NetEvent::Disconnected {
        reason: "full".into()
    }));

    // Messages go to and from the server as before.
    ann.drain_events();
    bo.drain_events();
    ann.send("ready", b"", Target::Server, true).unwrap();
    server.send("go", b"", Target::All, true).unwrap();
    run(&mut [&mut server, &mut ann, &mut bo], 10);
    // (Its own message loops back at once; Ann's comes over the network.)
    assert_eq!(
        messages(&mut server),
        vec![(1, "go".into(), vec![]), (2, "ready".into(), vec![])]
    );
    assert_eq!(messages(&mut bo), vec![(1, "go".into(), vec![])]);

    // The setting applies at the next host; a game keeps what it was.
    server.set_dedicated(false);
    assert!(server.dedicated());
    server
        .host(Box::new(net.bind(8).unwrap()), id("Box"), 2)
        .unwrap();
    assert!(!server.dedicated());
    assert_eq!(names(&server), vec![(1, "Box".to_string())]);
}

#[test]
fn a_session_searches_while_offline_and_stops_when_it_joins() {
    let mut host = Session::new();
    host.host_on(DEFAULT_PORT, true, id("Ann"), 4).unwrap();
    let mut guest = Session::new();
    assert!(!guest.searching_lan());
    assert_eq!(guest.lan_games().len(), 0);
    guest.search_lan("Test Game", "1.0", true).unwrap();
    guest.search_lan("Test Game", "1.0", false).unwrap(); // another search
    guest.search_lan("Test Game", "1.0", true).unwrap(); // starts over
    guest.search_lan("Test Game", "1.0", true).unwrap(); // carries on
    run(&mut [&mut host, &mut guest], 4);
    let found = guest.lan_games();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].address, Addr::Memory(DEFAULT_PORT));
    guest.join_address(&found[0].address.to_string(), id("Bo"));
    assert!(!guest.searching_lan());
    run(&mut [&mut host, &mut guest], 10);
    assert_eq!(guest.mode(), Mode::Client);
    host.leave();
}

#[test]
fn a_lan_search_finds_a_server_over_real_udp() {
    // The first free searched port (another program may hold 7777).
    let mut host = Session::new();
    let port = (DEFAULT_PORT..DEFAULT_PORT + LAN_PORTS)
        .find(|p| {
            host.host_on(*p, false, id("Ann"), 4).unwrap();
            host.mode() == Mode::Hosting
        })
        .expect("a free game port");
    let mut search = LanSearch::udp("Test Game", "1.0").unwrap();
    let mut found = Vec::new();
    for _ in 0..300 {
        host.update(FRAME);
        host.flush();
        search.update(FRAME);
        found = search.games();
        if !found.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        found.len(),
        1,
        "found once, by whichever address answered first"
    );
    let Addr::Udp(at) = found[0].address else {
        panic!("a UDP address")
    };
    assert_eq!(at.port(), port);
    assert_eq!(found[0].name, "Ann");
    // Joining by what the search found works.
    let mut guest = Session::new();
    guest.join_address(&found[0].address.to_string(), id("Bo"));
    let mut ok = false;
    for _ in 0..300 {
        step(&mut [&mut host, &mut guest]);
        if guest.mode() == Mode::Client {
            ok = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(ok, "joined the found game");
}

// --- browsers: WebSockets (F1f) -------------------------------------------

/// Steps until `done` holds (with a little real time for the sockets).
fn until(sessions: &mut [&mut Session], done: impl Fn(&[&mut Session]) -> bool) -> bool {
    for _ in 0..400 {
        step(sessions);
        if done(sessions) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

#[test]
fn a_websocket_player_joins_a_udp_host_and_leaves_when_its_socket_closes() {
    let mut host = Session::new();
    host.host_on(40_301, false, id("Ann"), 4).unwrap();
    assert_eq!(host.mode(), Mode::Hosting);
    let mut udp = Session::new();
    udp.join_address("127.0.0.1:40301", id("Udp"));
    let mut web = Session::new();
    web.join_address("ws://127.0.0.1:40301/play", id("Web"));
    assert_eq!(web.mode(), Mode::Connecting);
    assert!(
        until(&mut [&mut host, &mut udp, &mut web], |s| {
            s.iter().all(|s| s.players().len() == 3)
        }),
        "everyone sees all three"
    );
    host.drain_events();
    udp.drain_events();
    // Messages cross between the two kinds of player, through the host.
    web.send("hi", b"from the browser", Target::All, true)
        .unwrap();
    udp.send("yo", b"from the desktop", Target::Player(3), true)
        .unwrap();
    let mut got_udp = Vec::new();
    let mut got_web = Vec::new();
    for _ in 0..200 {
        step(&mut [&mut host, &mut udp, &mut web]);
        got_udp.extend(messages(&mut udp));
        got_web.extend(messages(&mut web));
        if !got_udp.is_empty() && got_web.len() == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        got_udp,
        vec![(3, "hi".to_string(), b"from the browser".to_vec())]
    );
    got_web.sort();
    assert_eq!(
        got_web,
        vec![
            (2, "yo".to_string(), b"from the desktop".to_vec()),
            (3, "hi".to_string(), b"from the browser".to_vec()) // `All` is you too
        ]
    );
    // The tab goes away without a goodbye (dropping a session doesn't say
    // one): the host hears at once, not after the time-out.
    drop(web);
    let mut left = None;
    for _ in 0..100 {
        step(&mut [&mut host, &mut udp]);
        left = host.drain_events().into_iter().find_map(|e| match e {
            NetEvent::PlayerLeft { id, reason, .. } => Some((id, reason)),
            _ => None,
        });
        if left.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(left, Some((3, "left".to_string())));
}

/// What the web player's page does with [`page`]'s commands
/// (web/player/player.js), with native WebSockets.
#[derive(Default)]
struct FakePage {
    sockets: std::collections::HashMap<u32, WsClient>,
    refused: Vec<u32>,
}

impl FakePage {
    fn frame(&mut self) {
        for (kind, socket, bytes) in page::parse_commands(&page::take_commands()) {
            match kind {
                page::OPEN => {
                    let address = String::from_utf8(bytes).unwrap();
                    match resolve(&address, DEFAULT_PORT) {
                        Ok(Addr::Ws(a)) => match WsClient::connect(a, "localhost", "/") {
                            Ok(c) => {
                                self.sockets.insert(socket, c);
                            }
                            Err(_) => self.refused.push(socket),
                        },
                        _ => self.refused.push(socket),
                    }
                }
                page::SEND => {
                    if let Some(c) = self.sockets.get_mut(&socket) {
                        let to = c.server();
                        c.send(to, &bytes);
                    }
                }
                page::CLOSE => {
                    self.sockets.remove(&socket);
                }
                _ => panic!("unknown command {kind}"),
            }
        }
        for socket in self.refused.drain(..) {
            page::closed(socket, "the server didn't answer");
        }
        for (socket, c) in &mut self.sockets {
            c.tick(Duration::ZERO);
            while let Some((_, packet)) = c.recv() {
                page::deliver(*socket, &packet);
            }
        }
    }
}

#[test]
fn a_game_in_the_browser_joins_through_the_page_and_hears_when_it_cannot() {
    let mut host = Session::new();
    host.host_on(40_311, false, id("Ann"), 4).unwrap();
    let mut web = Session::new();
    let t = page::PageTransport::open("ws://127.0.0.1:40311");
    let server = t.server();
    assert!(server.to_string().starts_with("page:"));
    web.join(Box::new(t), server, id("Web"));
    let mut page = FakePage::default();
    let mut joined = false;
    for _ in 0..400 {
        step(&mut [&mut host, &mut web]);
        page.frame();
        if web.mode() == Mode::Client && host.players().len() == 2 {
            joined = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(joined, "the browser's game joined");
    assert_eq!(names(&web), vec![(1, "Ann".into()), (2, "Web".into())]);
    web.leave();
    for _ in 0..50 {
        page.frame();
        step(&mut [&mut host]);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(page.sockets.is_empty(), "leaving closed the page's socket");
    assert_eq!(host.players().len(), 1);

    // Nothing there: the page says so, and so does the session, at once.
    let mut lost = Session::new();
    let t = page::PageTransport::open("ws://127.0.0.1:1");
    let server = t.server();
    lost.join(Box::new(t), server, id("Lost"));
    lost.drain_events();
    page.frame();
    step(&mut [&mut lost]);
    assert_eq!(
        lost.drain_events(),
        vec![NetEvent::Disconnected {
            reason: "couldn't connect: the server didn't answer".into()
        }]
    );
    assert_eq!(page::take_commands().len(), 9, "and closes the socket");
}

// --- join codes through a relay (F1g) -------------------------------------

/// One frame for the sessions, then the relay passes on what they sent.
fn relay_run(relay: &mut Relay, clock: &mut Duration, sessions: &mut [&mut Session], n: usize) {
    for _ in 0..n {
        step(sessions);
        *clock += FRAME;
        relay.update(*clock);
    }
}

fn disconnects(s: &mut Session) -> Vec<String> {
    s.drain_events()
        .into_iter()
        .filter_map(|e| match e {
            NetEvent::Disconnected { reason } => Some(reason),
            _ => None,
        })
        .collect()
}

#[test]
fn players_join_a_host_through_a_relay_with_its_code() {
    let mut relay = Relay::new(Box::new(MemoryNetwork::global().bind(40_401).unwrap()));
    let mut clock = Duration::ZERO;
    let mut host = Session::new();
    host.host_relay("memory:40401", id("Ann"), 4).unwrap();
    assert_eq!(host.mode(), Mode::Hosting);
    assert_eq!(host.join_code(), None, "until the relay answers");
    relay_run(&mut relay, &mut clock, &mut [&mut host], 3);
    let code = host.join_code().expect("the relay gave a code");
    assert!(JoinCode::parse(&code).is_some(), "{code}");
    assert_eq!(relay.games(), 1);
    assert_eq!(
        relay.take_log(),
        vec![format!("game {code} opened; 1 open")]
    );

    // One player has the relay set (build.ron's), one gives it with the
    // code; codes read however they're typed.
    let mut bo = Session::new();
    bo.set_relay(Some("memory:40401"));
    bo.join_address(&code.to_lowercase().replace('-', ""), id("Bo"));
    let mut cy = Session::new();
    cy.join_address(&format!("{code}@memory:40401"), id("Cy"));
    relay_run(
        &mut relay,
        &mut clock,
        &mut [&mut host, &mut bo, &mut cy],
        20,
    );
    let all = vec![(1, "Ann".into()), (2, "Bo".into()), (3, "Cy".into())];
    assert_eq!(names(&host), all);
    assert_eq!(names(&bo), all);
    assert_eq!(names(&cy), all);
    assert_eq!(relay.players(), 2);
    assert_eq!(bo.join_code(), None, "only the host has one");

    // Messages go player to player through the host, as directly.
    cy.send("hi", b"psst", Target::Player(2), true).unwrap();
    bo.drain_events();
    relay_run(
        &mut relay,
        &mut clock,
        &mut [&mut host, &mut bo, &mut cy],
        10,
    );
    assert_eq!(
        messages(&mut bo),
        vec![(3, "hi".to_string(), b"psst".to_vec())]
    );

    // A player leaves; then the host stops, and the other player hears.
    cy.leave();
    relay_run(&mut relay, &mut clock, &mut [&mut host, &mut bo], 10);
    assert_eq!(names(&host), vec![(1, "Ann".into()), (2, "Bo".into())]);
    bo.drain_events();
    host.leave();
    relay_run(&mut relay, &mut clock, &mut [&mut host, &mut bo], 10);
    assert_eq!(disconnects(&mut bo), vec!["server closed".to_string()]);
    assert_eq!(relay.games(), 0);
    assert_eq!(relay.players(), 0);
}

#[test]
fn a_wrong_code_a_missing_relay_and_a_silent_relay_say_so() {
    let mut relay = Relay::new(Box::new(MemoryNetwork::global().bind(40_402).unwrap()));
    let mut clock = Duration::ZERO;
    let mut lost = Session::new();
    lost.set_relay(Some("memory:40402"));
    lost.join_address("ZZZZ-99", id("Lost"));
    assert_eq!(lost.mode(), Mode::Connecting);
    relay_run(&mut relay, &mut clock, &mut [&mut lost], 5);
    let why = disconnects(&mut lost);
    assert_eq!(why.len(), 1, "{why:?}");
    assert!(
        why[0].starts_with("couldn't connect: no game has that code")
            && why[0].ends_with("(ZZZZ-99)"),
        "{why:?}"
    );

    let mut typo = Session::new();
    typo.join_address("ABIO-12@memory:40402", id("Typo"));
    let why = disconnects(&mut typo);
    assert!(why[0].contains("isn't a join code"), "{why:?}");
    let mut no_relay = Session::new();
    no_relay.join_address("ABCD-12", id("Lone"));
    let why = disconnects(&mut no_relay);
    assert!(
        why[0].starts_with("couldn't join ABCD-12: joining with a code needs a relay"),
        "{why:?}"
    );

    // Hosting through a relay that isn't there gives up after a while.
    let mut host = Session::new();
    host.host_relay("memory:40409", id("Ann"), 4).unwrap();
    run(&mut [&mut host], 400);
    assert_eq!(host.mode(), Mode::Offline);
    let why = disconnects(&mut host);
    assert_eq!(
        why.last().map(String::as_str),
        Some("couldn't host: the relay at memory:40409 didn't answer")
    );
    let mut nowhere = Session::new();
    nowhere.host_relay("  ", id("Ann"), 4).unwrap();
    assert!(disconnects(&mut nowhere)[0].contains("no relay given"));
}

#[test]
fn a_host_that_loses_its_relay_ends_the_game() {
    let mut relay = Relay::new(Box::new(MemoryNetwork::global().bind(40_403).unwrap()));
    let mut clock = Duration::ZERO;
    let mut host = Session::new();
    host.host_relay("memory:40403", id("Ann"), 4).unwrap();
    let mut bo = Session::new();
    relay_run(&mut relay, &mut clock, &mut [&mut host], 3);
    bo.join_address(
        &format!("{}@memory:40403", host.join_code().unwrap()),
        id("Bo"),
    );
    relay_run(&mut relay, &mut clock, &mut [&mut host, &mut bo], 20);
    assert_eq!(host.players().len(), 2);
    drop(relay);
    // The relay is gone: the host notices once it's been quiet too long,
    // and the player once the host has.
    run(&mut [&mut host, &mut bo], 1100);
    assert_eq!(host.mode(), Mode::Offline);
    assert_eq!(
        disconnects(&mut host).last().map(String::as_str),
        Some("lost the relay at memory:40403")
    );
    assert_eq!(bo.mode(), Mode::Offline);
}

#[test]
fn a_relay_forgets_quiet_hosts_and_refuses_strangers() {
    let net = MemoryNetwork::new();
    let mut relay = Relay::new(Box::new(net.bind(1).unwrap()));
    let mut host = net.bind(2).unwrap();
    let mut stranger = net.bind(3).unwrap();
    let relay_addr = Addr::Memory(1);
    // Too short a hello (an amplifier's bait) gets no answer at all.
    host.send(relay_addr, &[relay::HOST, b'A', b'U', b'T', b'R', 1]);
    relay.update(Duration::ZERO);
    assert!(host.recv().is_none());
    assert_eq!(relay.games(), 0);
    // A proper hello gets a code no bigger than the hello.
    let mut hello = vec![0u8; relay::HOST_SIZE];
    hello[0] = relay::HOST;
    hello[1..5].copy_from_slice(b"AUTR");
    hello[5] = relay::RELAY_PROTOCOL;
    hello[6] = 7;
    host.send(relay_addr, &hello);
    relay.update(Duration::ZERO);
    let (_, reply) = host.recv().unwrap();
    assert!(reply.len() < hello.len());
    assert_eq!(reply[0], relay::HOSTING);
    let code = JoinCode::parse(std::str::from_utf8(&reply[9..15]).unwrap()).unwrap();
    // The same hello again is the same game (a keep-alive).
    host.send(relay_addr, &hello);
    relay.update(Duration::from_secs(1));
    assert_eq!(host.recv().unwrap().1, reply);
    assert_eq!(relay.games(), 1);
    // A host can't send to slots it doesn't have; a stranger can't pose
    // as the host.
    host.send(relay_addr, &[relay::TO, 9, 0, 0, 0, 1, 2, 3]);
    stranger.send(relay_addr, &[relay::TO, 1, 0, 0, 0, 1, 2, 3]);
    stranger.send(relay_addr, &[relay::BYE]);
    relay.update(Duration::from_secs(1));
    assert!(stranger.recv().is_none());
    assert_eq!(relay.games(), 1);
    // A player joins; nobody hears the host for a while: the game closes
    // and the player is told.
    let mut join = vec![relay::JOIN];
    join.extend_from_slice(code.to_string().replace('-', "").as_bytes());
    join.push(42);
    stranger.send(relay_addr, &join);
    relay.update(Duration::from_secs(2));
    assert_eq!(host.recv().unwrap().1, vec![relay::FROM, 1, 0, 0, 0, 42]);
    relay.update(Duration::from_secs(30));
    assert_eq!(relay.games(), 0);
    assert_eq!(stranger.recv().unwrap().1, vec![relay::ERROR, 3]);
}

#[test]
fn hosts_and_players_meet_through_a_relay_over_udp_and_websockets() {
    let mut relay = Relay::bind(40_411).unwrap();
    let start = std::time::Instant::now();
    let mut host = Session::new();
    host.host_relay("127.0.0.1:40411", id("Ann"), 4).unwrap();
    let mut players: Vec<Session> = Vec::new();
    let mut code = None;
    for _ in 0..400 {
        step(&mut [&mut host]);
        relay.update(start.elapsed());
        if let Some(c) = host.join_code() {
            code = Some(c);
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let code = code.expect("a code over UDP");
    for (address, name) in [
        (format!("{code}@127.0.0.1:40411"), "Udp"),
        (format!("{code}@ws://127.0.0.1:40411"), "Web"),
    ] {
        let mut s = Session::new();
        s.join_address(&address, id(name));
        players.push(s);
    }
    let mut everyone = false;
    for _ in 0..600 {
        let [a, b] = &mut players[..] else {
            unreachable!()
        };
        step(&mut [&mut host, a, b]);
        relay.update(start.elapsed());
        if [&host, &players[0], &players[1]]
            .iter()
            .all(|s| s.players().len() == 3)
        {
            everyone = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        everyone,
        "{:?}",
        players.iter().map(names).collect::<Vec<_>>()
    );
    // The browser player's socket closes: the relay tells the host at once.
    let web = players.pop().unwrap();
    drop(web);
    let mut left = None;
    for _ in 0..200 {
        step(&mut [&mut host, &mut players[0]]);
        relay.update(start.elapsed());
        left = host.drain_events().into_iter().find_map(|e| match e {
            NetEvent::PlayerLeft { id, reason, .. } => Some((id, reason)),
            _ => None,
        });
        if left.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(left, Some((3, "left".to_string())));
}

/// Steam, as far as these tests need it: carries every link's packets to
/// the link of the user they're for, and tells the sender when that user
/// isn't there.
fn steam_carry(links: &[SteamLink]) {
    for from in links {
        for (to, packet) in from.take() {
            match links.iter().find(|l| l.me() == to) {
                Some(link) => link.deliver(from.me(), &packet),
                None => from.failed(to, "that Steam user isn't online"),
            }
        }
    }
}

fn steam_run(links: &[SteamLink], sessions: &mut [&mut Session], frames: usize) {
    for _ in 0..frames {
        step(sessions);
        steam_carry(links);
    }
}

const ANN: u64 = 76_561_197_960_287_930;
const BO: u64 = ANN + 1;
const CY: u64 = ANN + 2;

#[test]
fn players_join_a_host_over_steam_and_trade_messages() {
    let mut host = Session::new();
    let ann = host.host_steam(ANN, id("Ann"), 4).unwrap();
    assert_eq!(host.steam_link().map(SteamLink::me), Some(ANN));
    assert_eq!(host.port(), Some(0));
    let mut bo = Session::new();
    let bo_link = bo.join_steam(BO, ANN, id("Bo"));
    assert_eq!(bo.steam_host(), Some(ANN));
    let mut cy = Session::new();
    let cy_link = cy.join_steam(CY, ANN, id("Cy"));
    let links = [ann, bo_link, cy_link];
    steam_run(&links, &mut [&mut host, &mut bo, &mut cy], 30);
    for s in [&host, &bo, &cy] {
        assert_eq!(
            names(s),
            vec![(1, "Ann".into()), (2, "Bo".into()), (3, "Cy".into())]
        );
    }
    bo.drain_events();
    cy.drain_events();
    host.send("hi", b"over steam", Target::All, true).unwrap();
    cy.send("back", b"!", Target::Server, true).unwrap();
    steam_run(&links, &mut [&mut host, &mut bo, &mut cy], 10);
    assert_eq!(
        messages(&mut bo),
        vec![(1, "hi".into(), b"over steam".to_vec())]
    );
    let got = messages(&mut host);
    assert!(got.contains(&(3, "back".into(), b"!".to_vec())), "{got:?}");
    // Bo leaves: the host and Cy see it; the host closes: Cy is told.
    bo.leave();
    steam_run(&links, &mut [&mut host, &mut bo, &mut cy], 10);
    assert_eq!(names(&cy), vec![(1, "Ann".into()), (3, "Cy".into())]);
    host.leave();
    steam_run(&links, &mut [&mut host, &mut cy], 10);
    assert_eq!(cy.mode(), Mode::Offline);
    assert!(disconnects(&mut cy).contains(&"server closed".to_string()));
}

#[test]
fn steam_giving_up_on_a_player_or_the_host_ends_their_part() {
    // Nobody hosts as that Steam user: Steam can't reach them.
    let mut lost = Session::new();
    let lost_link = lost.join_steam(BO, ANN, id("Bo"));
    steam_run(&[lost_link], &mut [&mut lost], 3);
    let why = disconnects(&mut lost);
    assert_eq!(
        why,
        vec!["couldn't connect: that Steam user isn't online".to_string()]
    );
    // In a game, Steam gives up on a player: the host drops them at once;
    // on the host: the player's game ends.
    let mut host = Session::new();
    let ann = host.host_steam(ANN, id("Ann"), 4).unwrap();
    let mut bo = Session::new();
    let bo_link = bo.join_steam(BO, ANN, id("Bo"));
    let links = [ann.clone(), bo_link.clone()];
    steam_run(&links, &mut [&mut host, &mut bo], 20);
    assert_eq!(host.players().len(), 2);
    host.drain_events();
    ann.failed(BO, "");
    step(&mut [&mut host]);
    let left = host.drain_events().into_iter().find_map(|e| match e {
        NetEvent::PlayerLeft { id, reason, .. } => Some((id, reason)),
        _ => None,
    });
    assert_eq!(left, Some((2, "left".to_string())));
    bo_link.failed(ANN, "Steam lost the connection");
    step(&mut [&mut bo]);
    assert_eq!(disconnects(&mut bo), vec!["server closed".to_string()]);
    // Hosting again over Steam ends the game, and its goodbyes still go
    // out: the new game reuses the link.
    let mut cy = Session::new();
    let cy_link = cy.join_steam(CY, ANN, id("Cy"));
    steam_run(&[ann.clone(), cy_link], &mut [&mut host, &mut cy], 20);
    assert_eq!(host.players().len(), 2);
    let again = host.host_steam(ANN, id("Ann"), 4).unwrap();
    let out = again.take();
    assert!(
        !out.is_empty() && out.iter().all(|(to, _)| *to == CY),
        "{out:?}"
    );
    assert_eq!(Addr::Steam(ANN).to_string(), "steam:76561197960287930");
    // Leaving quietly: the goodbyes, but no event.
    host.drain_events();
    host.leave_quietly();
    assert_eq!(host.mode(), Mode::Offline);
    assert_eq!(host.drain_events(), Vec::new());
    // Without Steam's binding, a Steam address can't be joined.
    let mut plain = Session::new();
    plain.join_address("steam:76561197960287930", id("Bo"));
    let why = disconnects(&mut plain);
    assert!(
        why[0].starts_with("couldn't join steam:76561197960287930: Steam players"),
        "{why:?}"
    );
}
