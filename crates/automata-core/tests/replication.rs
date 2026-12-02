//! Replication end to end: worlds on "machines" joined by the in-memory
//! network, each with its own session and replicator.

use std::path::{Path, PathBuf};
use std::time::Duration;

use automata_core::net::{NetHost, WorldHost};
use automata_core::scene_file::spawn_entity;
use automata_core::{
    AttributeValue, Attributes, EntityData, NetIdentity, NetSpawn, NetworkObject, Replicator,
    SceneFile, TransformData, SCENE_FILE_VERSION,
};
use automata_net::{Addr, Identity, MemoryNetwork, Mode, Session, HOST_ID};
use automata_physics::Remote;
use automata_scene::{Entity, Name, SceneWorld, Transform};

const DT: f64 = 1.0 / 60.0;

struct Machine {
    world: SceneWorld,
    session: Session,
    rep: Replicator,
    root: PathBuf,
    problems: Vec<String>,
}

fn identity(name: &str) -> Identity {
    Identity {
        game: "Replication".into(),
        version: "1".into(),
        name: name.into(),
    }
}

/// A folder with a player prefab (owner-simulated, copying `hp`).
fn prefabs(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("automata-rep-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let prefab = SceneFile {
        version: SCENE_FILE_VERSION,
        entities: vec![EntityData {
            name: Some("Avatar".into()),
            transform: Some(TransformData::default()),
            network_object: Some(NetworkObject {
                velocity: true,
                ..NetworkObject::owned().with_attributes(["hp"])
            }),
            ..EntityData::default()
        }],
    };
    std::fs::write(root.join("avatar.prefab"), prefab.to_ron().unwrap()).unwrap();
    root
}

/// The level every machine loads: a crate the server moves, a door with
/// a synced attribute, and a plain lamp.
fn level() -> SceneFile {
    let at = |x: f32| {
        Some(TransformData {
            position: [x, 0.0, 0.0],
            ..TransformData::default()
        })
    };
    SceneFile {
        version: SCENE_FILE_VERSION,
        entities: vec![
            EntityData {
                name: Some("Crate".into()),
                transform: at(1.0),
                network_object: Some(NetworkObject::server()),
                ..EntityData::default()
            },
            EntityData {
                name: Some("Door".into()),
                transform: at(2.0),
                attributes: [("open".to_string(), AttributeValue::Bool(false))].into(),
                network_object: Some(NetworkObject::server().with_attributes(["open"])),
                ..EntityData::default()
            },
            EntityData {
                name: Some("Lamp".into()),
                transform: at(3.0),
                ..EntityData::default()
            },
        ],
    }
}

impl Machine {
    fn new(root: &Path, scene: &SceneFile) -> Self {
        let mut world = SceneWorld::new();
        scene.apply_to_world(&mut world);
        Self {
            world,
            session: Session::new(),
            rep: Replicator::new(),
            root: root.to_path_buf(),
            problems: Vec::new(),
        }
    }

    fn host(net: &MemoryNetwork, port: u16, root: &Path) -> Self {
        let mut m = Self::new(root, &level());
        m.session
            .host(Box::new(net.bind(port).unwrap()), identity("Host"), 8)
            .unwrap();
        m
    }

    fn join(net: &MemoryNetwork, port: u16, root: &Path, name: &str) -> Self {
        Self::join_with(net, port, root, name, &level())
    }

    fn join_with(
        net: &MemoryNetwork,
        port: u16,
        root: &Path,
        name: &str,
        scene: &SceneFile,
    ) -> Self {
        let mut m = Self::new(root, scene);
        m.session.join(
            Box::new(net.bind(0).unwrap()),
            Addr::Memory(port),
            identity(name),
        );
        m
    }

    fn find(&self, name: &str) -> Option<Entity> {
        self.world
            .query::<(Entity, &Name)>()
            .iter()
            .find(|(_, n)| n.0.starts_with(name))
            .map(|(e, _)| e)
    }

    fn all(&self, name: &str) -> Vec<Entity> {
        self.world
            .query::<(Entity, &Name)>()
            .iter()
            .filter(|(_, n)| n.0.starts_with(name))
            .map(|(e, _)| e)
            .collect()
    }

    fn x(&self, e: Entity) -> f32 {
        self.world.get::<&Transform>(e).unwrap().position.x
    }

    fn net(&self, e: Entity) -> NetIdentity {
        (*self.world.get::<&NetIdentity>(e).unwrap()).clone()
    }

    fn attr(&self, e: Entity, name: &str) -> Option<AttributeValue> {
        self.world
            .get::<&Attributes>(e)
            .ok()
            .and_then(|a| a.0.get(name).cloned())
    }
}

/// Runs `frames` frames on every machine, starting at `*now`.
fn run(machines: &mut [&mut Machine], now: &mut f64, frames: usize) {
    for _ in 0..frames {
        *now += DT;
        for m in machines.iter_mut() {
            m.session.update(Duration::from_secs_f64(DT));
            let _ = m.session.drain_events();
            let mut host = WorldHost {
                world: &mut m.world,
                root: m.root.clone(),
            };
            let problems = m.rep.update(&mut host, &mut m.session, *now);
            m.problems.extend(problems);
        }
    }
}

#[test]
fn scene_objects_follow_the_server_and_attributes_too() {
    let net = MemoryNetwork::new();
    let root = prefabs("scene");
    let mut host = Machine::host(&net, 40101, &root);
    let mut client = Machine::join(&net, 40101, &root, "Ann");
    let mut now = 0.0;
    run(&mut [&mut host, &mut client], &mut now, 30);
    assert_eq!(client.session.mode(), Mode::Client);
    let (hc, cc) = (host.find("Crate").unwrap(), client.find("Crate").unwrap());
    // The server's copy is its own; the client's is a remote one.
    assert!(host.net(hc).mine);
    assert!(host.world.get::<&Remote>(hc).is_err());
    let theirs = client.net(cc);
    assert!(!theirs.mine);
    assert_eq!(theirs.owner, HOST_ID);
    assert_eq!(theirs.id, host.net(hc).id);
    assert!(client.world.get::<&Remote>(cc).is_ok());
    // A plain entity isn't touched.
    let lamp = client.find("Lamp").unwrap();
    assert!(client.world.get::<&NetIdentity>(lamp).is_err());
    // The server moves the crate steadily; the client's copy follows,
    // a little behind.
    for _ in 0..60 {
        host.world.get::<&mut Transform>(hc).unwrap().position.x += 0.05;
        run(&mut [&mut host, &mut client], &mut now, 1);
    }
    let (hx, cx) = (host.x(hc), client.x(cc));
    assert!((hx - 4.0).abs() < 1e-3);
    assert!(cx > 3.0 && cx < hx, "behind but close: {cx} vs {hx}");
    run(&mut [&mut host, &mut client], &mut now, 20);
    assert!((client.x(cc) - hx).abs() < 1e-3, "caught up");
    // Scripts on the client moving it don't stick.
    client.world.get::<&mut Transform>(cc).unwrap().position.x = -50.0;
    run(&mut [&mut host, &mut client], &mut now, 5);
    assert!((client.x(cc) - hx).abs() < 1e-3);
    // A synced attribute.
    let (hd, cd) = (host.find("Door").unwrap(), client.find("Door").unwrap());
    host.world
        .get::<&mut Attributes>(hd)
        .unwrap()
        .0
        .insert("open".into(), AttributeValue::Bool(true));
    run(&mut [&mut host, &mut client], &mut now, 15);
    assert_eq!(client.attr(cd, "open"), Some(AttributeValue::Bool(true)));
    // Despawned on the server: gone on the client.
    host.world.despawn(hd).unwrap();
    run(&mut [&mut host, &mut client], &mut now, 10);
    assert!(client.find("Door").is_none());
    assert_eq!(host.problems, Vec::<String>::new());
    assert_eq!(client.problems, Vec::<String>::new());
    // Back offline: the copy is an ordinary entity again.
    client.session.leave();
    run(&mut [&mut host, &mut client], &mut now, 5);
    assert!(client.world.get::<&Remote>(cc).is_err());
    assert!(client.world.get::<&NetIdentity>(cc).is_err());
    assert!(!client.rep.is_active());
}

/// Spawns an avatar on the server for `owner`, as a script's
/// `ctx.scene.spawn(prefab, owner=...)` would.
fn spawn_avatar(m: &mut Machine, owner: u64, x: f32) -> Entity {
    let mut host = WorldHost {
        world: &mut m.world,
        root: m.root.clone(),
    };
    let e = host.spawn_prefab("avatar.prefab").unwrap();
    m.world.get::<&mut Transform>(e).unwrap().position.x = x;
    m.world
        .insert_one(e, Name::new(format!("Avatar {owner}")))
        .unwrap();
    m.world
        .insert(
            e,
            (
                NetSpawn {
                    prefab: "avatar.prefab".into(),
                    owner,
                },
                Attributes([("hp".to_string(), AttributeValue::Int(3))].into()),
            ),
        )
        .unwrap();
    e
}

#[test]
fn owners_move_their_objects_and_everyone_sees() {
    let net = MemoryNetwork::new();
    let root = prefabs("owner");
    let mut host = Machine::host(&net, 40201, &root);
    let mut ann = Machine::join(&net, 40201, &root, "Ann");
    let mut bob = Machine::join(&net, 40201, &root, "Bob");
    let mut now = 0.0;
    run(&mut [&mut host, &mut ann, &mut bob], &mut now, 30);
    let ann_id = ann.session.me();
    let mine = spawn_avatar(&mut host, ann_id, 5.0);
    run(&mut [&mut host, &mut ann, &mut bob], &mut now, 15);
    // Everyone has it; only Ann simulates it.
    let (a, b) = (ann.find("Avatar").unwrap(), bob.find("Avatar").unwrap());
    // Under the name the server gave it, on every machine.
    let name = format!("Avatar {ann_id}");
    assert_eq!(ann.world.get::<&Name>(a).unwrap().0, name);
    assert_eq!(bob.world.get::<&Name>(b).unwrap().0, name);
    assert!(ann.net(a).mine && !bob.net(b).mine && !host.net(mine).mine);
    assert_eq!(ann.net(a).owner, ann_id);
    assert!(ann.world.get::<&Remote>(a).is_err());
    assert!(host.world.get::<&Remote>(mine).is_ok());
    assert!(
        (ann.x(a) - 5.0).abs() < 1e-4,
        "made where the server put it"
    );
    assert_eq!(bob.attr(b, "hp"), Some(AttributeValue::Int(3)));
    // Ann walks; the server and Bob follow.
    for _ in 0..60 {
        ann.world.get::<&mut Transform>(a).unwrap().position.x += 0.05;
        run(&mut [&mut host, &mut ann, &mut bob], &mut now, 1);
    }
    ann.world
        .get::<&mut Attributes>(a)
        .unwrap()
        .0
        .insert("hp".into(), AttributeValue::Int(2));
    run(&mut [&mut host, &mut ann, &mut bob], &mut now, 30);
    assert!((ann.x(a) - 8.0).abs() < 1e-3);
    assert!(
        (host.x(mine) - 8.0).abs() < 1e-3,
        "server: {}",
        host.x(mine)
    );
    assert!((bob.x(b) - 8.0).abs() < 1e-3, "bob: {}", bob.x(b));
    assert_eq!(bob.attr(b, "hp"), Some(AttributeValue::Int(2)));
    // The velocity came along.
    assert!(bob.net(b).velocity.is_some());
    // The server moving Ann's avatar doesn't stick: Ann is in charge.
    host.world.get::<&mut Transform>(mine).unwrap().position.x = 0.0;
    run(&mut [&mut host, &mut ann, &mut bob], &mut now, 10);
    assert!((ann.x(a) - 8.0).abs() < 1e-3);
    assert!((host.x(mine) - 8.0).abs() < 1e-3);
    // A late joiner gets everything as it is.
    let mut cat = Machine::join(&net, 40201, &root, "Cat");
    run(&mut [&mut host, &mut ann, &mut bob, &mut cat], &mut now, 30);
    let c = cat.find("Avatar").unwrap();
    assert!((cat.x(c) - 8.0).abs() < 1e-3);
    assert_eq!(cat.attr(c, "hp"), Some(AttributeValue::Int(2)));
    assert!((cat.x(cat.find("Crate").unwrap()) - 1.0).abs() < 1e-4);
    // Ann leaves: her avatar goes everywhere.
    ann.session.leave();
    run(&mut [&mut host, &mut ann, &mut bob, &mut cat], &mut now, 30);
    assert!(host.find("Avatar").is_none());
    assert!(bob.find("Avatar").is_none());
    assert!(cat.find("Avatar").is_none());
    assert!(
        ann.find("Avatar").is_none(),
        "the server's spawns go when you leave"
    );
    for m in [&host, &ann, &bob, &cat] {
        assert_eq!(m.problems, Vec::<String>::new());
    }
}

#[test]
fn the_server_limits_how_fast_owners_move() {
    let net = MemoryNetwork::new();
    let root = prefabs("speed");
    // The same prefab with a speed limit.
    let mut prefab =
        SceneFile::from_ron(&std::fs::read_to_string(root.join("avatar.prefab")).unwrap()).unwrap();
    prefab.entities[0]
        .network_object
        .as_mut()
        .unwrap()
        .max_speed = 5.0;
    std::fs::write(root.join("avatar.prefab"), prefab.to_ron().unwrap()).unwrap();
    let mut host = Machine::host(&net, 40301, &root);
    let mut ann = Machine::join(&net, 40301, &root, "Ann");
    let mut now = 0.0;
    run(&mut [&mut host, &mut ann], &mut now, 30);
    let on_host = spawn_avatar(&mut host, ann.session.me(), 0.0);
    run(&mut [&mut host, &mut ann], &mut now, 15);
    let a = ann.find("Avatar").unwrap();
    // A cheat teleports 100 m: the server lets it move 5 m/s.
    ann.world.get::<&mut Transform>(a).unwrap().position.x = 100.0;
    run(&mut [&mut host, &mut ann], &mut now, 60);
    let x = host.x(on_host);
    assert!(x > 3.0 && x < 7.5, "about a second at 5 m/s: {x}");
}

#[test]
fn a_different_scene_is_refused() {
    let net = MemoryNetwork::new();
    let root = prefabs("mismatch");
    let mut host = Machine::host(&net, 40401, &root);
    let mut other = level();
    other.entities[0].name = Some("Barrel".into());
    let mut odd = Machine::join_with(&net, 40401, &root, "Odd", &other);
    let mut now = 0.0;
    run(&mut [&mut host, &mut odd], &mut now, 40);
    assert_eq!(odd.session.mode(), Mode::Offline);
    assert_eq!(odd.problems.len(), 1, "{:?}", odd.problems);
    assert!(odd.problems[0].contains("different network objects"));
    assert!(odd
        .world
        .get::<&Remote>(odd.find("Barrel").unwrap())
        .is_err());
}

#[test]
fn only_the_server_spawns_network_objects() {
    let net = MemoryNetwork::new();
    let root = prefabs("clientspawn");
    let mut host = Machine::host(&net, 40501, &root);
    let mut ann = Machine::join(&net, 40501, &root, "Ann");
    let mut now = 0.0;
    run(&mut [&mut host, &mut ann], &mut now, 30);
    let _local = spawn_avatar(&mut ann, 0, 1.0);
    // Made in code (no prefab) on the server: stays there.
    let lone = spawn_entity(
        &mut host.world,
        &EntityData {
            name: Some("Ghost".into()),
            transform: Some(TransformData::default()),
            network_object: Some(NetworkObject::server()),
            ..EntityData::default()
        },
    );
    run(&mut [&mut host, &mut ann], &mut now, 15);
    assert!(host.find("Avatar").is_none());
    assert!(ann.find("Ghost").is_none());
    assert!(host.world.get::<&NetIdentity>(lone).is_err());
    assert_eq!(ann.problems.len(), 1);
    assert!(
        ann.problems[0].contains("only the server"),
        "{:?}",
        ann.problems
    );
    assert_eq!(host.problems.len(), 1);
    assert!(host.problems[0].contains("prefab"), "{:?}", host.problems);
}

#[test]
fn repeated_names_match_in_load_order() {
    let net = MemoryNetwork::new();
    let root = prefabs("repeats");
    let mut scene = level();
    let mut second = scene.entities[0].clone();
    second.transform.as_mut().unwrap().position[0] = 9.0;
    scene.entities.push(second);
    let mut host = Machine::new(&root, &scene);
    host.session
        .host(Box::new(net.bind(40601).unwrap()), identity("Host"), 4)
        .unwrap();
    let mut ann = Machine::join_with(&net, 40601, &root, "Ann", &scene);
    let mut now = 0.0;
    run(&mut [&mut host, &mut ann], &mut now, 40);
    let (hs, cs) = (host.all("Crate"), ann.all("Crate"));
    assert_eq!(hs.len(), 2);
    for &h in &hs {
        let id = host.net(h).id;
        let c = cs.iter().copied().find(|c| ann.net(*c).id == id).unwrap();
        assert!((host.x(h) - ann.x(c)).abs() < 1e-4, "same crate");
    }
}

/// Over a bad link (lag, jitter, a fifth of packets lost both ways) the
/// copies still arrive and settle where the server's are.
#[test]
fn copies_settle_over_a_lossy_link() {
    let net = MemoryNetwork::new();
    let root = prefabs("lossy");
    let mut host = Machine::host(&net, 40701, &root);
    let mut ann = Machine::join(&net, 40701, &root, "Ann");
    let bad = automata_net::LinkConditions {
        latency: 0.08,
        jitter: 0.03,
        loss: 0.2,
        duplicate: 0.05,
    };
    host.session.simulate(bad);
    ann.session.simulate(bad);
    let mut now = 0.0;
    run(&mut [&mut host, &mut ann], &mut now, 120);
    assert_eq!(ann.session.mode(), Mode::Client);
    let mine = spawn_avatar(&mut host, ann.session.me(), 0.0);
    let hc = host.find("Crate").unwrap();
    for _ in 0..120 {
        host.world.get::<&mut Transform>(hc).unwrap().position.x += 0.05;
        run(&mut [&mut host, &mut ann], &mut now, 1);
    }
    let a = ann.find("Avatar").expect("the spawn got through");
    for _ in 0..60 {
        ann.world.get::<&mut Transform>(a).unwrap().position.z += 0.05;
        run(&mut [&mut host, &mut ann], &mut now, 1);
    }
    run(&mut [&mut host, &mut ann], &mut now, 90);
    let cc = ann.find("Crate").unwrap();
    assert!(
        (ann.x(cc) - host.x(hc)).abs() < 1e-3,
        "{} vs {}",
        ann.x(cc),
        host.x(hc)
    );
    let z = host.world.get::<&Transform>(mine).unwrap().position.z;
    assert!((z - 3.0).abs() < 1e-3, "{z}");
}

#[test]
fn stats_count_objects_and_message_sizes() {
    let net = MemoryNetwork::new();
    let root = prefabs("stats");
    let mut host = Machine::host(&net, 40191, &root);
    assert_eq!(host.rep.stats(), automata_core::RepStats::default());
    let mut a = Machine::join(&net, 40191, &root, "Ann");
    let mut b = Machine::join(&net, 40191, &root, "Bo");
    let mut now = 0.0;
    run(&mut [&mut host, &mut a, &mut b], &mut now, 40);
    let hs = host.rep.stats();
    assert_eq!(hs.objects, 2, "the crate and the door");
    assert!(hs.sent > 10, "30 snapshots a second: {hs:?}");
    assert!(
        hs.sent_bytes > 0 && hs.sent_total >= 2 * hs.sent_bytes - 1,
        "{hs:?}"
    );
    let cs = a.rep.stats();
    assert_eq!(cs.objects, 2);
    assert!(cs.received_bytes > 0, "{cs:?}");
    assert!(cs.sent > 10 && cs.sent_bytes == cs.sent_total, "{cs:?}");
    // Offline again: nothing left to count.
    a.session.leave();
    run(&mut [&mut host, &mut a, &mut b], &mut now, 3);
    assert_eq!(a.rep.stats().objects, 0);
}
