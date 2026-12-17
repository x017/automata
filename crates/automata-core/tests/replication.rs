//! Replication end to end: worlds on "machines" joined by the in-memory
//! network, each with its own session and replicator.

use std::path::{Path, PathBuf};
use std::time::Duration;

use automata_core::net::Input;
use automata_core::net::{NetHost, WorldHost};
use automata_core::scene_file::spawn_entity;
use automata_core::{
    AttributeValue, Attributes, EntityData, NetIdentity, NetSpawn, NetworkObject, Replicator,
    SceneFile, TransformData, SCENE_FILE_VERSION,
};
use automata_net::{Addr, Identity, MemoryNetwork, Mode, Session, HOST_ID};
use automata_physics::{CharacterVelocity, Remote};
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
    // A competitive game's avatar: the server moves it from its owner's
    // inputs.
    let runner = SceneFile {
        version: SCENE_FILE_VERSION,
        entities: vec![EntityData {
            name: Some("Runner".into()),
            transform: Some(TransformData::default()),
            network_object: Some(NetworkObject {
                velocity: true,
                ..NetworkObject::predicted().with_attributes(["hp"])
            }),
            ..EntityData::default()
        }],
    };
    std::fs::write(root.join("runner.prefab"), runner.to_ron().unwrap()).unwrap();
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
        Self::host_with(net, port, root, &level())
    }

    fn host_with(net: &MemoryNetwork, port: u16, root: &Path, scene: &SceneFile) -> Self {
        let mut m = Self::new(root, scene);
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

    fn walk(&mut self, e: Entity, vx: f32) {
        self.world
            .insert_one(e, CharacterVelocity::new(glam::Vec3::new(vx, 0.0, 0.0)))
            .unwrap();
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
                physics: None,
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
    spawn_as(m, "avatar.prefab", "Avatar", owner, x)
}

fn spawn_as(m: &mut Machine, prefab: &str, name: &str, owner: u64, x: f32) -> Entity {
    let mut host = WorldHost {
        world: &mut m.world,
        root: m.root.clone(),
        physics: None,
    };
    let e = host.spawn_prefab(prefab).unwrap();
    m.world.get::<&mut Transform>(e).unwrap().position.x = x;
    m.world
        .insert_one(e, Name::new(format!("{name} {owner}")))
        .unwrap();
    m.world
        .insert(
            e,
            (
                NetSpawn {
                    prefab: prefab.into(),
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

/// A predicted avatar moves for its owner at once, the server moves it
/// from the owner's inputs, and everyone else sees the server's.
#[test]
fn predicted_objects_move_at_once_and_the_server_agrees() {
    let net = MemoryNetwork::new();
    let root = prefabs("predicted");
    let mut host = Machine::host(&net, 40501, &root);
    let mut ann = Machine::join(&net, 40501, &root, "Ann");
    let mut bob = Machine::join(&net, 40501, &root, "Bob");
    let mut now = 0.0;
    run(&mut [&mut host, &mut ann, &mut bob], &mut now, 30);
    let ann_id = ann.session.me();
    let on_host = spawn_as(&mut host, "runner.prefab", "Runner", ann_id, 0.0);
    run(&mut [&mut host, &mut ann, &mut bob], &mut now, 15);
    let (a, b) = (ann.find("Runner").unwrap(), bob.find("Runner").unwrap());
    // Ann's script drives it; the replicator moves it everywhere but on a
    // server that owns it.
    assert!(ann.net(a).mine && !bob.net(b).mine && !host.net(on_host).mine);
    assert_eq!(ann.net(a).authority, automata_core::Authority::Predicted);
    assert!(ann.world.get::<&Remote>(a).is_ok());
    assert!(host.world.get::<&Remote>(on_host).is_ok());
    // One frame of walking: Ann's copy has moved already.
    ann.walk(a, 2.0);
    run(&mut [&mut host, &mut ann, &mut bob], &mut now, 1);
    assert!((ann.x(a) - 2.0 / 60.0).abs() < 1e-3, "{}", ann.x(a));
    run(&mut [&mut host, &mut ann, &mut bob], &mut now, 59);
    assert!(
        (ann.x(a) - 2.0).abs() < 0.01,
        "a second at 2 m/s: {}",
        ann.x(a)
    );
    let hx = host.x(on_host);
    assert!(
        hx > 1.8 && hx <= ann.x(a) + 1e-3,
        "the server just behind: {hx}"
    );
    // The server knows the velocity it was asked for.
    assert_eq!(
        host.world
            .get::<&CharacterVelocity>(on_host)
            .unwrap()
            .velocity
            .x,
        2.0
    );
    ann.walk(a, 0.0);
    run(&mut [&mut host, &mut ann, &mut bob], &mut now, 30);
    let (ax, hx, bx) = (ann.x(a), host.x(on_host), bob.x(b));
    assert!(
        (ax - hx).abs() < 2e-3 && (bx - hx).abs() < 2e-3,
        "{ax} {hx} {bx}"
    );
    // Ann's synced attributes come from the server.
    host.world
        .get::<&mut Attributes>(on_host)
        .unwrap()
        .0
        .insert("hp".into(), AttributeValue::Int(1));
    run(&mut [&mut host, &mut ann, &mut bob], &mut now, 10);
    assert_eq!(ann.attr(a, "hp"), Some(AttributeValue::Int(1)));
    // Ann teleporting doesn't stick: the server has it.
    ann.world.get::<&mut Transform>(a).unwrap().position.x = 100.0;
    run(&mut [&mut host, &mut ann, &mut bob], &mut now, 10);
    assert!((ann.x(a) - hx).abs() < 2e-3, "back: {}", ann.x(a));
    // The server moving it (a knockback) does: Ann eases over to it.
    host.world
        .get::<&mut Transform>(on_host)
        .unwrap()
        .position
        .x += 0.5;
    let mut xs = Vec::new();
    for _ in 0..40 {
        run(&mut [&mut host, &mut ann, &mut bob], &mut now, 1);
        xs.push(ann.x(a));
    }
    let biggest = xs
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max);
    assert!(biggest < 0.2, "eased, not snapped: {xs:?}");
    assert!((ann.x(a) - (hx + 0.5)).abs() < 2e-3, "{xs:?}");
    for m in [&host, &ann, &bob] {
        assert_eq!(m.problems, Vec::<String>::new());
    }
}

/// The server moves predicted objects itself, within the speed limit and
/// the player's clock: asking for more gets you nowhere.
#[test]
fn the_server_checks_predicted_moves() {
    let net = MemoryNetwork::new();
    let root = prefabs("checked");
    let mut runner =
        SceneFile::from_ron(&std::fs::read_to_string(root.join("runner.prefab")).unwrap()).unwrap();
    runner.entities[0]
        .network_object
        .as_mut()
        .unwrap()
        .max_speed = 5.0;
    std::fs::write(root.join("runner.prefab"), runner.to_ron().unwrap()).unwrap();
    let mut host = Machine::host(&net, 40511, &root);
    let mut ann = Machine::join(&net, 40511, &root, "Ann");
    let mut now = 0.0;
    run(&mut [&mut host, &mut ann], &mut now, 30);
    let on_host = spawn_as(&mut host, "runner.prefab", "Runner", ann.session.me(), 0.0);
    run(&mut [&mut host, &mut ann], &mut now, 15);
    let a = ann.find("Runner").unwrap();
    // 50 m/s asked for a second, while falling 3 m/s: 5 m/s across, and
    // the fall isn't limited.
    ann.world
        .insert_one(a, CharacterVelocity::new(glam::Vec3::new(50.0, -3.0, 0.0)))
        .unwrap();
    run(&mut [&mut host, &mut ann], &mut now, 60);
    ann.walk(a, 0.0);
    run(&mut [&mut host, &mut ann], &mut now, 30);
    let x = host.x(on_host);
    assert!((x - 5.0).abs() < 0.2, "about a second at 5 m/s: {x}");
    let y = host.world.get::<&Transform>(on_host).unwrap().position.y;
    assert!((y + 3.0).abs() < 0.2, "fell freely: {y}");
    assert!(
        (ann.x(a) - x).abs() < 2e-3,
        "and Ann was put right: {}",
        ann.x(a)
    );
    // A sped-up clock: two seconds of inputs at once. The server takes
    // what its clock allows (a fraction of a second).
    let id = ann.net(a).id;
    let inputs = (1000..1020)
        .map(|seq| Input {
            seq,
            dt: 0.1,
            velocity: [4.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
        })
        .collect();
    let cheat = automata_net::replication::RepMsg::Input {
        ack: 0,
        time: now,
        view: -1.0,
        objects: vec![automata_net::replication::InputBatch {
            id,
            inputs,
            anim: None,
        }],
    };
    ann.session
        .send_system(&cheat.encode(), automata_net::Target::Server, false)
        .unwrap();
    run(&mut [&mut host, &mut ann], &mut now, 3);
    let moved = host.x(on_host) - x;
    assert!(moved > 0.3 && moved < 1.5, "not 8 m: {moved}");
}

/// Objects with a range only go to players with something of theirs
/// that close; players owning nothing get everything.
#[test]
fn interest_management_sends_only_what_is_near() {
    let net = MemoryNetwork::new();
    let root = prefabs("interest");
    let mut scene = level();
    scene.entities[0].network_object.as_mut().unwrap().range = 10.0; // the crate, at x = 1
    let mut host = Machine::host_with(&net, 40521, &root, &scene);
    let mut ann = Machine::join_with(&net, 40521, &root, "Ann", &scene);
    let mut bob = Machine::join_with(&net, 40521, &root, "Bob", &scene);
    let mut now = 0.0;
    run(&mut [&mut host, &mut ann, &mut bob], &mut now, 30);
    spawn_avatar(&mut host, ann.session.me(), 0.0);
    run(&mut [&mut host, &mut ann, &mut bob], &mut now, 15);
    let (hc, ac, bc) = (
        host.find("Crate").unwrap(),
        ann.find("Crate").unwrap(),
        bob.find("Crate").unwrap(),
    );
    let a = ann.find("Avatar").unwrap();
    assert!(ann.net(ac).relevant && bob.net(bc).relevant);
    // Ann walks 50 m away: the crate stops coming to her.
    ann.world.get::<&mut Transform>(a).unwrap().position.x = 50.0;
    run(&mut [&mut host, &mut ann, &mut bob], &mut now, 20);
    assert!(!ann.net(ac).relevant, "out of range");
    assert!(ann.net(a).relevant, "her own avatar always is");
    host.world.get::<&mut Transform>(hc).unwrap().position.x = 4.0;
    run(&mut [&mut host, &mut ann, &mut bob], &mut now, 20);
    assert!(
        (ann.x(ac) - 1.0).abs() < 1e-3,
        "left where it was last seen"
    );
    assert!(
        (bob.x(bc) - 4.0).abs() < 1e-3,
        "Bob owns nothing: he gets it"
    );
    assert!(
        ann.net(ann.find("Door").unwrap()).relevant,
        "no range: always"
    );
    // Back in range: it's where it is now.
    ann.world.get::<&mut Transform>(a).unwrap().position.x = 10.0;
    run(&mut [&mut host, &mut ann, &mut bob], &mut now, 20);
    assert!(ann.net(ac).relevant);
    assert!((ann.x(ac) - 4.0).abs() < 1e-3, "{}", ann.x(ac));
}

/// The server keeps the recent past and rewinds to what a player saw
/// (lag compensation): a crate moving 3 m/s is checked where it was on
/// Ann's screen, not where it is on the server.
#[test]
fn the_server_rewinds_to_what_a_player_saw() {
    let net = MemoryNetwork::new();
    let root = prefabs("rewind");
    let mut host = Machine::host(&net, 40531, &root);
    let mut ann = Machine::join(&net, 40531, &root, "Ann");
    let slow = automata_net::LinkConditions {
        latency: 0.05,
        jitter: 0.0,
        loss: 0.0,
        duplicate: 0.0,
    };
    host.session.simulate(slow);
    ann.session.simulate(slow);
    let mut now = 0.0;
    run(&mut [&mut host, &mut ann], &mut now, 60);
    let ann_id = ann.session.me();
    spawn_avatar(&mut host, ann_id, -5.0);
    let hc = host.find("Crate").unwrap();
    // A hitbox child goes with the crate.
    let hitbox = host
        .world
        .spawn((Transform::default(), automata_scene::Parent(hc)));
    for _ in 0..90 {
        host.world.get::<&mut Transform>(hc).unwrap().position.x += 0.05;
        run(&mut [&mut host, &mut ann], &mut now, 1);
    }
    let lag = host.rep.lag(ann_id).expect("Ann's lag is known");
    // Half the round trip, the interpolation delay, up to a snapshot's age.
    assert!(lag > 0.12 && lag < 0.25, "{lag}");
    assert_eq!(host.rep.lagged_players(), vec![ann_id]);
    let seen = ann.x(ann.find("Crate").unwrap());
    let rewound = host.rep.rewind(ann_id, now);
    let (_, p, _) = rewound.iter().find(|(e, ..)| *e == hc).unwrap();
    assert!(
        p.x < host.x(hc) - 0.3,
        "behind the server's: {} vs {}",
        p.x,
        host.x(hc)
    );
    assert!(
        (p.x - seen).abs() < 0.2,
        "where Ann saw it: {} vs {seen}",
        p.x
    );
    assert!(
        !rewound.iter().any(|(e, ..)| host.net(*e).owner == ann_id),
        "her own avatar isn't rewound"
    );
    let motions = host.rep.rewind_motions(&host.world, ann_id, now);
    let (t, _) = motions[&hc];
    assert!((t.x - (p.x - host.x(hc))).abs() < 1e-3, "{t}");
    assert_eq!(motions.get(&hitbox), Some(&motions[&hc]));
    assert!(
        !motions.contains_key(&host.find("Door").unwrap()),
        "it didn't move"
    );
    // Nobody to rewind for on a client, or for the host itself.
    assert_eq!(ann.rep.rewind(ann_id, now).len(), 0);
    assert_eq!(host.rep.rewind(HOST_ID, now).len(), 0);
}

/// With physics on both machines, the player's prediction and the
/// server's moves meet the same wall, over a lossy link, and agree.
#[test]
fn predicted_characters_stop_at_walls_on_both_machines() {
    use automata_physics::{CharacterController, Collider3D, PhysicsWorld3D, RigidBody};
    let net = MemoryNetwork::new();
    let root = prefabs("walls");
    let runner = SceneFile {
        version: SCENE_FILE_VERSION,
        entities: vec![EntityData {
            name: Some("Runner".into()),
            transform: Some(TransformData {
                position: [0.0, 1.4, 0.0],
                ..TransformData::default()
            }),
            rigid_body: Some(RigidBody::kinematic_position()),
            collider_3d: Some(Collider3D::capsule(0.5, 0.4)),
            character_controller: Some(CharacterController::new().snap_to_ground(0.5)),
            network_object: Some(NetworkObject::predicted()),
            ..EntityData::default()
        }],
    };
    std::fs::write(root.join("runner.prefab"), runner.to_ron().unwrap()).unwrap();
    let solid = |name: &str, at: [f32; 3], half: (f32, f32, f32)| EntityData {
        name: Some(name.into()),
        transform: Some(TransformData {
            position: at,
            ..TransformData::default()
        }),
        rigid_body: Some(RigidBody::fixed()),
        collider_3d: Some(Collider3D::cuboid(half.0, half.1, half.2)),
        ..EntityData::default()
    };
    // A floor, and a wall whose near face is at x = 3.
    let scene = SceneFile {
        version: SCENE_FILE_VERSION,
        entities: vec![
            solid("Floor", [0.0, 0.0, 0.0], (40.0, 1.0, 40.0)),
            solid("Wall", [3.5, 2.0, 0.0], (1.0, 4.0, 10.0)),
        ],
    };
    let mut host = Machine::host_with(&net, 40541, &root, &scene);
    let mut ann = Machine::join_with(&net, 40541, &root, "Ann", &scene);
    let bad = automata_net::LinkConditions {
        latency: 0.04,
        jitter: 0.01,
        loss: 0.1,
        duplicate: 0.0,
    };
    host.session.simulate(bad);
    ann.session.simulate(bad);
    let mut physics: Vec<PhysicsWorld3D> = (0..2).map(|_| PhysicsWorld3D::new()).collect();
    let mut now = 0.0;
    let mut frame = |host: &mut Machine, ann: &mut Machine, now: &mut f64| {
        *now += DT;
        for (m, p) in [&mut *host, &mut *ann].into_iter().zip(physics.iter_mut()) {
            m.session.update(Duration::from_secs_f64(DT));
            let _ = m.session.drain_events();
            let mut net_host = WorldHost {
                world: &mut m.world,
                root: m.root.clone(),
                physics: Some(p),
            };
            let problems = m.rep.update(&mut net_host, &mut m.session, *now);
            m.problems.extend(problems);
            #[allow(clippy::cast_possible_truncation)]
            let dt = DT as f32;
            p.sync_from_scene(&mut m.world);
            p.move_characters(&mut m.world, dt);
            p.step(&mut m.world, dt);
        }
    };
    for _ in 0..90 {
        frame(&mut host, &mut ann, &mut now);
    }
    let on_host = spawn_as(&mut host, "runner.prefab", "Runner", ann.session.me(), 0.0);
    host.world
        .get::<&mut Transform>(on_host)
        .unwrap()
        .position
        .y = 1.4;
    for _ in 0..60 {
        frame(&mut host, &mut ann, &mut now);
    }
    let a = ann.find("Runner").expect("the spawn got through");
    // Ann runs at the wall for two seconds (it's 3 m away).
    ann.walk(a, 4.0);
    let mut xs = Vec::new();
    for _ in 0..120 {
        frame(&mut host, &mut ann, &mut now);
        xs.push(ann.x(a));
    }
    ann.walk(a, 0.0);
    for _ in 0..60 {
        frame(&mut host, &mut ann, &mut now);
    }
    let (ax, hx) = (ann.x(a), host.x(on_host));
    assert!(
        (2.4..2.65).contains(&hx),
        "the server stopped it at the wall: {hx}"
    );
    assert!((ax - hx).abs() < 0.01, "Ann agrees: {ax} vs {hx}");
    // Her prediction never went through the wall either.
    assert!(xs.iter().all(|x| *x < 2.7), "{xs:?}");
    assert_eq!(ann.problems, Vec::<String>::new());
}

/// [`run`], with each machine's weather stepped too (as the game loop does).
fn run_weather(machines: &mut [&mut Machine], now: &mut f64, frames: usize) {
    for _ in 0..frames {
        run(machines, now, 1);
        for m in machines.iter_mut() {
            #[allow(clippy::cast_possible_truncation)]
            automata_scene::step_weather(&mut m.world, DT as f32);
        }
    }
}

fn weather_of(m: &Machine) -> automata_scene::WeatherStatus {
    automata_scene::weather_status(&m.world).unwrap()
}

#[test]
fn the_servers_weather_is_everyones() {
    use automata_renderer::Weather;
    let net = MemoryNetwork::new();
    let root = prefabs("weather");
    let mut host = Machine::host(&net, 40131, &root);
    let mut ann = Machine::join(&net, 40131, &root, "Ann");
    let mut now = 0.0;
    run_weather(&mut [&mut host, &mut ann], &mut now, 30);
    assert!(automata_scene::weather_is_remote(&ann.world));
    assert!(!automata_scene::weather_is_remote(&host.world));
    // The server turns a storm in over four seconds; a second later the
    // client is as far into the same fade.
    let storm = Weather::preset("storm").unwrap();
    assert!(automata_scene::set_weather(&mut host.world, storm, 4.0));
    run_weather(&mut [&mut host, &mut ann], &mut now, 60);
    let (h, a) = (weather_of(&host), weather_of(&ann));
    assert_eq!(a.target, storm.saved());
    assert!(
        (h.fade_left - a.fade_left).abs() < 0.2,
        "{} vs {}",
        h.fade_left,
        a.fade_left
    );
    assert!((h.current.rain - a.current.rain).abs() < 0.05);
    // The client's own changes don't take.
    assert!(!automata_scene::set_weather(
        &mut ann.world,
        Weather::preset("snow").unwrap(),
        0.0
    ));
    run_weather(&mut [&mut host, &mut ann], &mut now, 240);
    let (h, a) = (weather_of(&host), weather_of(&ann));
    assert_eq!(a.target, storm.saved());
    assert!((a.current.rain - 1.0).abs() < 1e-5 && a.current.snow.abs() < 1e-5);
    assert!(
        (h.current.gust - a.current.gust).abs() < 0.1,
        "the same gusts"
    );
    // Lightning: the client flashes when the server's strikes do, at the
    // same bearing and distance, and never on its own.
    let (start, ann_start) = (h.strikes, a.strikes);
    for _ in 0..(60 * 60) {
        run_weather(&mut [&mut host, &mut ann], &mut now, 1);
        if weather_of(&host).strikes >= start + 3 {
            break;
        }
    }
    run_weather(&mut [&mut host, &mut ann], &mut now, 10);
    let (hs, as_) = (
        automata_scene::last_strike(&host.world).unwrap(),
        automata_scene::last_strike(&ann.world).unwrap(),
    );
    assert!(hs.0 >= start + 3, "{} strikes", hs.0 - start);
    assert_eq!(as_.0 - ann_start, hs.0 - start, "every strike, once");
    assert_eq!(as_.1, hs.1);
    // A player joining mid-fade starts where the fade is.
    let fog = Weather::preset("fog").unwrap();
    automata_scene::set_weather(&mut host.world, fog, 20.0);
    run_weather(&mut [&mut host, &mut ann], &mut now, 120);
    let mut bob = Machine::join(&net, 40131, &root, "Bob");
    run_weather(&mut [&mut host, &mut ann, &mut bob], &mut now, 60);
    let (h, b) = (weather_of(&host), weather_of(&bob));
    assert_eq!(b.target, fog.saved());
    assert!(
        (h.fade_left - b.fade_left).abs() < 0.2,
        "{} vs {}",
        h.fade_left,
        b.fade_left
    );
    assert!((h.current.haze - b.current.haze).abs() < 0.02);
    // Offline again, the weather is the player's own.
    ann.session.leave();
    run_weather(&mut [&mut host, &mut ann, &mut bob], &mut now, 5);
    assert!(!automata_scene::weather_is_remote(&ann.world));
    assert!(automata_scene::set_weather(
        &mut ann.world,
        Weather::default(),
        0.0
    ));
    assert_eq!(host.problems, Vec::<String>::new());
    assert_eq!(bob.problems, Vec::<String>::new());
}
