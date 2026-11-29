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
