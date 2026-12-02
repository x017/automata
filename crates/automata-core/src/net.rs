//! Replication (ROADMAP F1c): the objects of a network game, copied from
//! the machine in charge of each to everyone else.
//!
//! Mark an entity with a [`NetworkObject`] and, once the game is hosted or
//! joined ([`automata_net::Session`]), a [`Replicator`] keeps its copies on
//! every machine in step:
//!
//! - **Who's in charge.** [`Authority::Server`] objects (enemies, doors,
//!   crates, the score) are simulated by the server; [`Authority::Owner`]
//!   objects (a player's avatar) by the player who owns them, so they move
//!   without delay for that player, and the server passes them on (within
//!   a [`NetworkObject::max_speed`], if set). Everyone else's copy gets a
//!   [`Remote`] marker: its body follows what arrives, and character
//!   controllers leave it alone.
//! - **What's copied.** Its transform, velocity and animation (each can be
//!   turned off) and the attributes it names, ~30 times a second, each
//!   snapshot only what changed since one the receiver acknowledged.
//!   Copies are shown 100 ms in the past, blended between the states
//!   received, and keep moving briefly when packets go missing.
//! - **Which object is which.** Objects placed in the scene match by name
//!   (`"Crate#0"`, `"Crate#1"` for repeats, in load order); joining checks
//!   both machines have the same ones. Spawned objects ([`NetSpawn`], from
//!   a script's `ctx.scene.spawn(prefab, owner=...)` on the server) get ids
//!   from the server, and appear on clients from the same prefab file.
//!   Late joiners get everything as it is now. When a player leaves, the
//!   objects spawned for them go; scene objects they owned go back to the
//!   server.
//! - **Scripts.** Each copy has a [`NetIdentity`]: its id, owner, and
//!   whether it's `mine` (this machine is in charge of it).
//!
//! The runtimes (Python's `run_scene`, Oberon's Play) call
//! [`Replicator::update`] once a frame, after the scripts' writes, with a
//! [`NetHost`] that spawns prefabs their way.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use automata_net::replication::{
    AnimSync, Baselines, Clock, NetId, ObjectState, Objects, Pose, Received, RepMsg, Track, Value,
    FIRST_SPAWNED,
};
use automata_net::{Mode, Session, Target, HOST_ID};
use automata_physics::{CharacterVelocity, Remote};
use automata_scene::{AnimationCommand, Entity, Name, PlayOptions, SceneWorld, Transform};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::scene_file::{AttributeValue, Attributes};

/// Snapshots (and owners' updates) per second.
pub const SEND_RATE: f64 = 30.0;

/// How far in the past copies are shown (seconds), so there's usually a
/// newer state to blend toward.
pub const INTERPOLATION_DELAY: f64 = 0.1;

/// Who simulates a [`NetworkObject`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Authority {
    /// The server simulates it and sends it to everyone.
    #[default]
    Server,
    /// Its owner simulates it (their avatar); the server passes it on.
    Owner,
}

impl Authority {
    /// `"server"` or `"owner"`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Owner => "owner",
        }
    }

    /// The authority called `name` (`"server"` / `"owner"`).
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "server" => Some(Self::Server),
            "owner" => Some(Self::Owner),
            _ => None,
        }
    }
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_true(v: &bool) -> bool {
    *v
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_false(v: &bool) -> bool {
    !*v
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

fn yes() -> bool {
    true
}

/// Component (and scene-file field): the entity is part of the network
/// game, copied to every player. See the module docs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NetworkObject {
    /// Who simulates it.
    #[serde(default)]
    pub authority: Authority,
    /// Copy its position, rotation and scale.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub transform: bool,
    /// Copy its velocity (scripts read it as `entity.net.velocity`; copies
    /// keep moving along it over lost packets).
    #[serde(default, skip_serializing_if = "is_false")]
    pub velocity: bool,
    /// Copy what its animation plays.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub animation: bool,
    /// The attributes copied (`["health", "team"]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attributes: Vec<String>,
    /// For [`Authority::Owner`] objects: the fastest the server lets its
    /// owner move it (metres per second; 0, the default, is no limit).
    /// Faster moves, and teleports, are cut short.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub max_speed: f32,
}

impl Default for NetworkObject {
    fn default() -> Self {
        Self {
            authority: Authority::Server,
            transform: true,
            velocity: false,
            animation: true,
            attributes: Vec::new(),
            max_speed: 0.0,
        }
    }
}

impl NetworkObject {
    /// An object the server simulates.
    #[must_use]
    pub fn server() -> Self {
        Self::default()
    }

    /// An object its owner simulates.
    #[must_use]
    pub fn owned() -> Self {
        Self {
            authority: Authority::Owner,
            ..Self::default()
        }
    }

    /// The same, also copying these attributes.
    #[must_use]
    pub fn with_attributes<S: Into<String>>(mut self, names: impl IntoIterator<Item = S>) -> Self {
        self.attributes = names.into_iter().map(Into::into).collect();
        self
    }

    /// Repairs what can't work: a negative or non-finite speed limit,
    /// empty or repeated attribute names.
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        if !self.max_speed.is_finite() || self.max_speed < 0.0 {
            self.max_speed = 0.0;
        }
        let mut seen = BTreeSet::new();
        self.attributes
            .retain(|a| !a.trim().is_empty() && seen.insert(a.clone()));
        self
    }
}

/// Component the [`Replicator`] keeps on every copied entity: what scripts
/// see as `entity.net`.
#[derive(Debug, Clone, PartialEq)]
pub struct NetIdentity {
    /// Its id, the same on every machine (0 while a joining client waits
    /// to hear the server's).
    pub id: NetId,
    /// The player who owns it ([`HOST_ID`] for the server's).
    pub owner: u64,
    /// Who simulates it.
    pub authority: Authority,
    /// Whether this machine simulates it.
    pub mine: bool,
    /// Its copied velocity (with [`NetworkObject::velocity`]), on machines
    /// that receive it.
    pub velocity: Option<[f32; 3]>,
}

/// Component a runtime puts on the root of a prefab a script spawned with
/// a [`NetworkObject`]: on the server, the [`Replicator`] gives it an id
/// and makes it on every client from the same file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetSpawn {
    /// The prefab file, as the runtime's [`NetHost::spawn_prefab`] takes it.
    pub prefab: String,
    /// Its owner (0 or [`HOST_ID`]: the server).
    pub owner: u64,
}

/// What the [`Replicator`] needs from a runtime besides the world.
pub trait NetHost {
    /// The world being played.
    fn world(&mut self) -> &mut SceneWorld;
    /// Makes an instance of a prefab file (as [`NetSpawn::prefab`] names
    /// it) and returns its root.
    ///
    /// # Errors
    ///
    /// When the file can't be read or is empty.
    fn spawn_prefab(&mut self, prefab: &str) -> Result<Entity, String>;
    /// Removes an entity.
    fn despawn(&mut self, entity: Entity);
}

/// A [`NetHost`] over a bare world: prefab paths are relative to `root`,
/// spawned with [`crate::scene_file::spawn_entity`].
pub struct WorldHost<'a> {
    /// The world.
    pub world: &'a mut SceneWorld,
    /// Where prefab paths start.
    pub root: PathBuf,
}

impl NetHost for WorldHost<'_> {
    fn world(&mut self) -> &mut SceneWorld {
        self.world
    }

    fn spawn_prefab(&mut self, prefab: &str) -> Result<Entity, String> {
        let file = load_prefab(&self.root, prefab)?;
        let mut root = None;
        for data in &file.entities {
            let e = crate::scene_file::spawn_entity(self.world, data);
            root.get_or_insert(e);
        }
        root.ok_or_else(|| format!("{prefab} has no entities"))
    }

    fn despawn(&mut self, entity: Entity) {
        let _ = self.world.despawn(entity);
    }
}

/// Reads a prefab file (variants resolved against `root`).
///
/// # Errors
///
/// A missing, unreadable or empty file.
pub fn load_prefab(root: &Path, prefab: &str) -> Result<crate::SceneFile, String> {
    let path = crate::prefab::resolve_path(root, prefab);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{prefab}: {e}"))?;
    let mut file = crate::SceneFile::from_ron(&text).map_err(|e| format!("{prefab}: {e}"))?;
    let _ = file.resolve_prefabs(root);
    if file.entities.is_empty() {
        return Err(format!("{prefab} has no entities"));
    }
    Ok(file)
}

// --- the replicator ----------------------------------------------------

/// One copied object, as this machine knows it.
#[derive(Debug)]
struct Object {
    entity: Entity,
    config: NetworkObject,
    owner: u64,
    /// A scene object's key (`"Crate#0"`).
    key: Option<String>,
    /// A spawned object's prefab.
    prefab: Option<String>,
    /// States received (when another machine is in charge).
    track: Track,
    /// Where it was at the last send, for its velocity.
    last_sent: Option<(f64, Vec3)>,
    /// The server's last accepted position from its owner (speed limit).
    accepted: Option<(f64, [f32; 3])>,
}

#[derive(Debug, Default)]
struct Peer {
    baselines: Baselines,
    clock: Clock,
}

#[derive(Debug)]
struct Active {
    server: bool,
    me: u64,
    hash: u64,
    objects: BTreeMap<NetId, Object>,
    /// A client's scene objects waiting for the server's ids, by key.
    pending: HashMap<String, Entity>,
    /// States for objects not made yet (a snapshot beat its spawn).
    early: HashMap<NetId, Track>,
    next_spawn: NetId,
    tick: u32,
    since_send: f64,
    peers: BTreeMap<u64, Peer>,
    received: Received,
    clock: Clock,
}

/// What replication costs, for the editor's Profiler: sizes of the last
/// messages each way and how many objects are copied.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RepStats {
    /// Network objects this machine knows (its own and the copies).
    pub objects: usize,
    /// Snapshots (server) or updates (client) sent so far.
    pub sent: u64,
    /// The largest message of the last send, in bytes: the biggest
    /// per-player snapshot on the server, the update on a client.
    pub sent_bytes: usize,
    /// Everything the last send queued, in bytes (all players' snapshots).
    pub sent_total: usize,
    /// The size of the last replication message received, in bytes.
    pub received_bytes: usize,
}

/// Copies a world's [`NetworkObject`]s between machines. One per running
/// game; see the module docs.
#[derive(Debug, Default)]
pub struct Replicator {
    active: Option<Active>,
    stats: RepStats,
    /// Entities with a `NetworkObject` this machine can't replicate (warned
    /// about once).
    ignored: HashSet<Entity>,
    last_now: Option<f64>,
}

impl Replicator {
    /// Nothing replicated yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether it's replicating (hosting or in someone's game).
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    /// What replication costs right now (zeros when not replicating).
    #[must_use]
    pub fn stats(&self) -> RepStats {
        RepStats {
            objects: self.active.as_ref().map_or(0, |a| a.objects.len()),
            ..self.stats
        }
    }

    /// The id of an entity's object, when it has one.
    #[must_use]
    pub fn id_of(&self, entity: Entity) -> Option<NetId> {
        let a = self.active.as_ref()?;
        a.objects
            .iter()
            .find(|(_, o)| o.entity == entity)
            .map(|(id, _)| *id)
    }

    /// One frame: takes in what arrived, keeps the world's copies up to
    /// date, and sends this machine's objects when it's time. `now` is the
    /// game clock in seconds. Returns problems for the log (a mismatched
    /// scene, a prefab that wouldn't load).
    pub fn update(
        &mut self,
        host: &mut dyn NetHost,
        session: &mut Session,
        now: f64,
    ) -> Vec<String> {
        let dt = self
            .last_now
            .map_or(0.0, |last| (now - last).clamp(0.0, 0.25));
        self.last_now = Some(now);
        let mut problems = Vec::new();
        let role = match session.mode() {
            Mode::Hosting => Some((true, HOST_ID)),
            Mode::Client if session.me() != 0 => Some((false, session.me())),
            _ => None,
        };
        if self
            .active
            .as_ref()
            .is_some_and(|a| role != Some((a.server, a.me)))
        {
            self.stop(host);
        }
        let Some((server, me)) = role else {
            let _ = session.drain_system();
            return problems;
        };
        if self.active.is_none() {
            self.start(host, server, me);
        }
        for (from, data) in session.drain_system() {
            let Some(msg) = RepMsg::decode(&data) else {
                continue;
            };
            self.stats.received_bytes = data.len();
            if server {
                self.server_receive(from, msg, now);
            } else if from == HOST_ID
                && !self.client_receive(host, session, msg, now, &mut problems)
            {
                return problems; // left: the scenes differ
            }
        }
        if server {
            self.sync_peers(host, session, now);
        }
        self.discover(host, session, now, &mut problems);
        self.show_copies(host, now);
        if let Some(a) = self.active.as_mut() {
            a.since_send += dt;
        }
        if self
            .active
            .as_ref()
            .is_some_and(|a| a.since_send >= 1.0 / SEND_RATE)
        {
            if let Some(a) = self.active.as_mut() {
                a.since_send = (a.since_send - 1.0 / SEND_RATE).min(1.0 / SEND_RATE);
            }
            self.send(host, session, now);
        }
        session.flush();
        problems
    }

    /// Starts replicating: the scene's network objects get their keys (and,
    /// on the server, ids).
    fn start(&mut self, host: &mut dyn NetHost, server: bool, me: u64) {
        let world = host.world();
        let mut found: Vec<(String, Entity, NetworkObject, Option<NetSpawn>)> = world
            .query::<(Entity, &NetworkObject, Option<&Name>, Option<&NetSpawn>)>()
            .iter()
            .map(|(e, n, name, spawn)| {
                let name = name.map(|n| n.0.clone()).unwrap_or_default();
                (name, e, n.clone().sanitized(), spawn.cloned())
            })
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.id().cmp(&b.1.id())));
        let mut scene = Vec::new();
        let mut spawned = Vec::new();
        let mut counts: HashMap<String, usize> = HashMap::new();
        for (name, entity, config, spawn) in found {
            if let Some(spawn) = spawn {
                spawned.push((entity, config, spawn));
                continue;
            }
            let n = counts.entry(name.clone()).or_default();
            scene.push((format!("{name}#{n}"), entity, config));
            *n += 1;
        }
        let hash = scene_hash(scene.iter().map(|(k, _, c)| (k.as_str(), c)));
        let mut a = Active {
            server,
            me,
            hash,
            objects: BTreeMap::new(),
            pending: HashMap::new(),
            early: HashMap::new(),
            next_spawn: FIRST_SPAWNED,
            tick: 0,
            since_send: 0.0,
            peers: BTreeMap::new(),
            received: Received::new(),
            clock: Clock::new(),
        };
        for (i, (key, entity, config)) in scene.into_iter().enumerate() {
            if server {
                let id = NetId::try_from(i + 1).unwrap_or(NetId::MAX);
                let object = Object::new(entity, config, HOST_ID, Some(key), None);
                mark(world, &object, id, true);
                a.objects.insert(id, object);
            } else {
                // The server's until it says otherwise.
                let _ = world.insert(
                    entity,
                    (
                        Remote,
                        NetIdentity {
                            id: 0,
                            owner: HOST_ID,
                            authority: config.authority,
                            mine: false,
                            velocity: None,
                        },
                    ),
                );
                a.pending.insert(key, entity);
            }
        }
        // Spawned before the game went online: the server shares them;
        // a client keeps them to itself.
        for (entity, config, spawn) in spawned {
            if server {
                let id = a.next_spawn;
                a.next_spawn += 1;
                let owner = HOST_ID;
                let object = Object::new(entity, config, owner, None, Some(spawn.prefab));
                mark(world, &object, id, true);
                a.objects.insert(id, object);
            } else {
                self.ignored.insert(entity);
            }
        }
        self.active = Some(a);
        self.stats = RepStats::default();
    }

    /// Stops replicating (offline again): copies become ordinary entities,
    /// and a client drops what the server spawned.
    fn stop(&mut self, host: &mut dyn NetHost) {
        let Some(a) = self.active.take() else {
            return;
        };
        for (_, o) in a.objects {
            if !a.server && o.prefab.is_some() {
                host.despawn(o.entity);
            } else {
                let _ = host.world().remove::<(Remote, NetIdentity)>(o.entity);
            }
        }
        for (_, entity) in a.pending {
            let _ = host.world().remove::<(Remote, NetIdentity)>(entity);
        }
        self.ignored.clear();
    }

    fn server_receive(&mut self, from: u64, msg: RepMsg, now: f64) {
        let Some(a) = self.active.as_mut() else {
            return;
        };
        let RepMsg::Update { ack, time, objects } = msg else {
            return; // clients only send updates
        };
        let Some(peer) = a.peers.get_mut(&from) else {
            return;
        };
        peer.baselines.ack(ack);
        let at = peer.clock.observe(time, now);
        for (id, mut state) in objects {
            let Some(o) = a.objects.get_mut(&id) else {
                continue;
            };
            if o.config.authority != Authority::Owner || o.owner != from || !finite(&state) {
                continue;
            }
            if let Some(pose) = state.pose.as_mut() {
                if o.config.max_speed > 0.0 {
                    if let Some((t0, p0)) = o.accepted {
                        #[allow(clippy::cast_possible_truncation)]
                        let allowed = o.config.max_speed * (at - t0).max(0.0) as f32 + 0.1;
                        let (from, to) = (Vec3::from(p0), Vec3::from(pose.position));
                        let step = to - from;
                        if step.length() > allowed {
                            pose.position = (from + step.normalize_or_zero() * allowed).to_array();
                        }
                    }
                }
                o.accepted = Some((at, pose.position));
            }
            o.track.push(at, state);
        }
    }

    /// A client's message from the server. False when it left the game.
    #[allow(clippy::too_many_lines)] // one arm per message
    fn client_receive(
        &mut self,
        host: &mut dyn NetHost,
        session: &mut Session,
        msg: RepMsg,
        now: f64,
        problems: &mut Vec<String>,
    ) -> bool {
        let Some(a) = self.active.as_mut() else {
            return true;
        };
        match msg {
            RepMsg::SceneObjects { hash, objects } => {
                if hash != a.hash {
                    problems.push(
                        "the host's scene has different network objects from yours \
                         (are you both on the same version?); leaving"
                            .into(),
                    );
                    session.leave();
                    self.stop(host);
                    return false;
                }
                for (id, key, owner) in objects {
                    let Some(entity) = a.pending.remove(&key) else {
                        continue;
                    };
                    let Ok(config) = host
                        .world()
                        .get::<&NetworkObject>(entity)
                        .map(|c| (*c).clone().sanitized())
                    else {
                        continue;
                    };
                    let mut object = Object::new(entity, config, owner, Some(key), None);
                    if let Some(track) = a.early.remove(&id) {
                        object.track = track;
                    }
                    let mine = object.mine(a.server, a.me);
                    mark(host.world(), &object, id, mine);
                    a.objects.insert(id, object);
                }
                // What the server no longer has.
                for (_, entity) in a.pending.drain() {
                    host.despawn(entity);
                }
            }
            RepMsg::Spawn {
                id,
                prefab,
                name,
                owner,
                state,
            } => {
                if a.objects.contains_key(&id) {
                    return true;
                }
                let entity = match host.spawn_prefab(&prefab) {
                    Ok(e) => e,
                    Err(e) => {
                        problems.push(format!("couldn't make the server's {prefab}: {e}"));
                        return true;
                    }
                };
                let world = host.world();
                if !name.is_empty() {
                    let _ = world.insert_one(entity, Name::new(name));
                }
                let config = world
                    .get::<&NetworkObject>(entity)
                    .map(|c| (*c).clone().sanitized())
                    .unwrap_or_default();
                let _ = world.insert_one(entity, config.clone());
                let mut object = Object::new(entity, config, owner, None, Some(prefab));
                let mine = object.mine(a.server, a.me);
                mark(world, &object, id, mine);
                apply_state(world, entity, &object.config, &state);
                if let Some(track) = a.early.remove(&id) {
                    object.track = track;
                }
                a.objects.insert(id, object);
            }
            RepMsg::Despawn(id) => {
                a.early.remove(&id);
                if let Some(o) = a.objects.remove(&id) {
                    host.despawn(o.entity);
                }
            }
            RepMsg::Owner(id, owner) => {
                if let Some(o) = a.objects.get_mut(&id) {
                    o.owner = owner;
                    o.track.clear();
                    let mine = o.mine(a.server, a.me);
                    mark(host.world(), o, id, mine);
                }
            }
            RepMsg::Snapshot(snap) => {
                let Some(objects) = a.received.rebuild(&snap).cloned() else {
                    return true;
                };
                let at = a.clock.observe(snap.time, now);
                for (id, state) in objects {
                    match a.objects.get_mut(&id) {
                        Some(o) if !o.mine(a.server, a.me) => o.track.push(at, state),
                        None if a.early.len() < 4096 => {
                            a.early.entry(id).or_default().push(at, state);
                        }
                        _ => {}
                    }
                }
            }
            RepMsg::Update { .. } => {}
        }
        true
    }

    /// The server greets new players with everything there is, and tidies
    /// up after those who left.
    fn sync_peers(&mut self, host: &mut dyn NetHost, session: &mut Session, now: f64) {
        let Some(a) = self.active.as_mut() else {
            return;
        };
        let present: BTreeSet<u64> = session
            .players()
            .into_iter()
            .map(|p| p.id)
            .filter(|id| *id != HOST_ID)
            .collect();
        let joined: Vec<u64> = present
            .iter()
            .filter(|id| !a.peers.contains_key(id))
            .copied()
            .collect();
        let left: Vec<u64> = a
            .peers
            .keys()
            .filter(|id| !present.contains(id))
            .copied()
            .collect();
        for id in left {
            a.peers.remove(&id);
            let theirs: Vec<NetId> = a
                .objects
                .iter()
                .filter(|(_, o)| o.owner == id)
                .map(|(n, _)| *n)
                .collect();
            for n in theirs {
                let spawned = a.objects.get(&n).is_some_and(|o| o.prefab.is_some());
                if spawned {
                    if let Some(o) = a.objects.remove(&n) {
                        host.despawn(o.entity);
                    }
                    let _ = session.send_system(&RepMsg::Despawn(n).encode(), Target::All, true);
                } else if let Some(o) = a.objects.get_mut(&n) {
                    o.owner = HOST_ID;
                    o.track.clear();
                    mark(host.world(), o, n, true);
                    let _ =
                        session.send_system(&RepMsg::Owner(n, HOST_ID).encode(), Target::All, true);
                }
            }
        }
        for id in joined {
            a.peers.insert(id, Peer::default());
            let objects = a
                .objects
                .iter()
                .filter_map(|(n, o)| o.key.clone().map(|k| (*n, k, o.owner)))
                .collect();
            let hello = RepMsg::SceneObjects {
                hash: a.hash,
                objects,
            };
            let _ = session.send_system(&hello.encode(), Target::Player(id), true);
            let spawns: Vec<RepMsg> = a
                .objects
                .iter_mut()
                .filter_map(|(n, o)| {
                    let prefab = o.prefab.clone()?;
                    let state = o.current(host.world(), true, HOST_ID, now);
                    Some(RepMsg::Spawn {
                        id: *n,
                        prefab,
                        name: name_of(host.world(), o.entity),
                        owner: o.owner,
                        state,
                    })
                })
                .collect();
            for spawn in spawns {
                let _ = session.send_system(&spawn.encode(), Target::Player(id), true);
            }
        }
    }

    /// Objects that came and went this frame.
    fn discover(
        &mut self,
        host: &mut dyn NetHost,
        session: &mut Session,
        now: f64,
        problems: &mut Vec<String>,
    ) {
        let Some(a) = self.active.as_mut() else {
            return;
        };
        let gone: Vec<NetId> = a
            .objects
            .iter()
            .filter(|(_, o)| !host.world().contains(o.entity))
            .map(|(n, _)| *n)
            .collect();
        for n in gone {
            a.objects.remove(&n);
            if a.server {
                let _ = session.send_system(&RepMsg::Despawn(n).encode(), Target::All, true);
            }
        }
        self.ignored.retain(|e| host.world().contains(*e));
        let world = host.world();
        let fresh: Vec<(Entity, NetworkObject, Option<NetSpawn>, String)> = world
            .query::<(Entity, &NetworkObject, Option<&NetSpawn>, Option<&Name>)>()
            .iter()
            .filter(|(e, ..)| !self.ignored.contains(e) && world.get::<&NetIdentity>(*e).is_err())
            .map(|(e, c, s, n)| {
                let name = n.map_or_else(|| "an entity".to_string(), |n| format!("{:?}", n.0));
                (e, c.clone().sanitized(), s.cloned(), name)
            })
            .collect();
        for (entity, config, spawn, name) in fresh {
            match spawn {
                Some(spawn) if a.server => {
                    let id = a.next_spawn;
                    a.next_spawn += 1;
                    let owner = if spawn.owner == 0
                        || !session.players().iter().any(|p| p.id == spawn.owner)
                    {
                        HOST_ID
                    } else {
                        spawn.owner
                    };
                    let mut object =
                        Object::new(entity, config, owner, None, Some(spawn.prefab.clone()));
                    let mine = object.mine(true, HOST_ID);
                    mark(world, &object, id, mine);
                    let state = object.current(world, true, HOST_ID, now);
                    a.objects.insert(id, object);
                    let msg = RepMsg::Spawn {
                        id,
                        prefab: spawn.prefab,
                        name: name_of(world, entity),
                        owner,
                        state,
                    };
                    let _ = session.send_system(&msg.encode(), Target::All, true);
                }
                Some(_) => {
                    problems.push(format!(
                        "{name} was spawned with a NetworkObject on a client: only the server \
                         spawns network objects (ask it with a message), so it stays on this machine"
                    ));
                    self.ignored.insert(entity);
                }
                None => {
                    problems.push(format!(
                        "{name} got a NetworkObject while the game was online without coming \
                         from a prefab file, so it stays on this machine"
                    ));
                    self.ignored.insert(entity);
                }
            }
        }
    }

    /// Moves every copy this machine isn't in charge of to where it was
    /// [`INTERPOLATION_DELAY`] ago.
    fn show_copies(&mut self, host: &mut dyn NetHost, now: f64) {
        let Some(a) = self.active.as_mut() else {
            return;
        };
        let world = host.world();
        for o in a.objects.values() {
            if o.mine(a.server, a.me) {
                continue;
            }
            if let Some(state) = o.track.sample(now - INTERPOLATION_DELAY) {
                apply_state(world, o.entity, &o.config, &state);
            }
        }
    }

    fn send(&mut self, host: &mut dyn NetHost, session: &mut Session, now: f64) {
        let Some(a) = self.active.as_mut() else {
            return;
        };
        let world = host.world();
        let stats = &mut self.stats;
        stats.sent += 1;
        stats.sent_bytes = 0;
        stats.sent_total = 0;
        if a.server {
            a.tick += 1;
            let mut all = Objects::new();
            let mut owners = HashMap::new();
            for (n, o) in &mut a.objects {
                let state = if o.mine(true, HOST_ID) {
                    Some(o.current(world, true, HOST_ID, now))
                } else {
                    o.track.latest().cloned() // passed on as it came
                };
                if let Some(state) = state {
                    all.insert(*n, state);
                    if o.config.authority == Authority::Owner {
                        owners.insert(*n, o.owner);
                    }
                }
            }
            for (id, peer) in &mut a.peers {
                let mut theirs = all.clone();
                theirs.retain(|n, _| owners.get(n) != Some(id));
                let snap = peer.baselines.snapshot(a.tick, now, theirs);
                let data = RepMsg::Snapshot(snap).encode();
                stats.sent_bytes = stats.sent_bytes.max(data.len());
                stats.sent_total += data.len();
                let _ = session.send_system(&data, Target::Player(*id), false);
            }
        } else {
            let me = a.me;
            let objects = a
                .objects
                .iter_mut()
                .filter(|(_, o)| o.config.authority == Authority::Owner && o.owner == me)
                .map(|(n, o)| (*n, o.current(world, false, me, now)))
                .collect();
            let update = RepMsg::Update {
                ack: a.received.newest(),
                time: now,
                objects,
            };
            let data = update.encode();
            stats.sent_bytes = data.len();
            stats.sent_total = data.len();
            let _ = session.send_system(&data, Target::Server, false);
        }
    }
}

impl Object {
    fn new(
        entity: Entity,
        config: NetworkObject,
        owner: u64,
        key: Option<String>,
        prefab: Option<String>,
    ) -> Self {
        Self {
            entity,
            config,
            owner,
            key,
            prefab,
            track: Track::new(),
            last_sent: None,
            accepted: None,
        }
    }

    /// Whether this machine is in charge of it.
    fn mine(&self, server: bool, me: u64) -> bool {
        match self.config.authority {
            Authority::Server => server,
            Authority::Owner => self.owner == me,
        }
    }

    /// Its state in the world now (velocity measured since the last call
    /// when it has no character velocity).
    fn current(&mut self, world: &SceneWorld, server: bool, me: u64, now: f64) -> ObjectState {
        let _ = (server, me);
        let mut state = read_state(world, self.entity, &self.config);
        let position = world
            .get::<&Transform>(self.entity)
            .ok()
            .map(|t| t.position);
        if self.config.velocity {
            let measured = match (self.last_sent, position) {
                (Some((t0, p0)), Some(p)) if now > t0 => {
                    #[allow(clippy::cast_possible_truncation)]
                    let dt = (now - t0) as f32;
                    Some(((p - p0) / dt).to_array())
                }
                _ => None,
            };
            state.velocity = world
                .get::<&CharacterVelocity>(self.entity)
                .ok()
                .map(|v| v.velocity.to_array())
                .or(measured)
                .or(Some([0.0; 3]));
        }
        if let Some(p) = position {
            self.last_sent = Some((now, p));
        }
        state
    }
}

/// Puts the identity (and the [`Remote`] marker, unless it's `mine`) on an
/// object's entity.
fn mark(world: &mut SceneWorld, o: &Object, id: NetId, mine: bool) {
    let velocity = world
        .get::<&NetIdentity>(o.entity)
        .ok()
        .and_then(|n| n.velocity);
    let _ = world.insert_one(
        o.entity,
        NetIdentity {
            id,
            owner: o.owner,
            authority: o.config.authority,
            mine,
            velocity: if mine { None } else { velocity },
        },
    );
    if mine {
        let _ = world.remove_one::<Remote>(o.entity);
    } else {
        let _ = world.insert_one(o.entity, Remote);
    }
}

fn name_of(world: &SceneWorld, entity: Entity) -> String {
    world
        .get::<&Name>(entity)
        .map(|n| n.0.clone())
        .unwrap_or_default()
}

/// Hashes the scene's network objects (keys and settings), so a joining
/// client can tell whether it has the same ones as the server.
fn scene_hash<'a>(objects: impl Iterator<Item = (&'a str, &'a NetworkObject)>) -> u64 {
    // FNV-1a: stable everywhere (std's hasher isn't across builds).
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    for (key, c) in objects {
        eat(key.as_bytes());
        eat(&[
            0,
            u8::from(c.authority == Authority::Owner),
            u8::from(c.transform),
            u8::from(c.velocity),
            u8::from(c.animation),
        ]);
        for a in &c.attributes {
            eat(a.as_bytes());
            eat(&[0]);
        }
        eat(&[1]);
    }
    h
}

fn finite(state: &ObjectState) -> bool {
    let ok = |v: &[f32]| v.iter().all(|x| x.is_finite());
    state
        .pose
        .is_none_or(|p| ok(&p.position) && ok(&p.rotation) && ok(&p.scale))
        && state.velocity.is_none_or(|v| ok(&v))
}

fn to_value(v: &AttributeValue) -> Value {
    match v {
        AttributeValue::Bool(b) => Value::Bool(*b),
        AttributeValue::Int(i) => Value::Int(*i),
        AttributeValue::Float(f) => Value::Float(*f),
        AttributeValue::Text(t) => Value::Text(t.clone()),
        AttributeValue::Vec3(v) => Value::Vec3(*v),
        AttributeValue::Color(c) => Value::Color(*c),
    }
}

fn from_value(v: &Value) -> AttributeValue {
    match v {
        Value::Bool(b) => AttributeValue::Bool(*b),
        Value::Int(i) => AttributeValue::Int(*i),
        Value::Float(f) => AttributeValue::Float(*f),
        Value::Text(t) => AttributeValue::Text(t.clone()),
        Value::Vec3(v) => AttributeValue::Vec3(*v),
        Value::Color(c) => AttributeValue::Color(*c),
    }
}

/// An entity's copied state, read from the world.
#[must_use]
pub fn read_state(world: &SceneWorld, entity: Entity, config: &NetworkObject) -> ObjectState {
    let pose = config
        .transform
        .then(|| world.get::<&Transform>(entity).ok().map(|t| *t))
        .flatten()
        .map(|t| Pose {
            position: t.position.to_array(),
            rotation: t.rotation.to_array(),
            scale: t.scale.to_array(),
        });
    let anim = config
        .animation
        .then(|| automata_scene::animation_state(world, entity))
        .flatten()
        .map(|s| match s.graph {
            Some(g) => AnimSync::Graph {
                params: {
                    let mut p: Vec<(String, f32)> = g
                        .params
                        .into_iter()
                        .filter(|p| p.kind != "trigger")
                        .map(|p| (p.name, p.value))
                        .collect();
                    p.sort_by(|a, b| a.0.cmp(&b.0));
                    p
                },
            },
            None => AnimSync::Clip {
                clip: s.clip,
                time: s.time,
                speed: s.speed,
                looping: s.looping,
                playing: s.playing,
            },
        });
    let mut attrs = Vec::new();
    if !config.attributes.is_empty() {
        if let Ok(have) = world.get::<&Attributes>(entity) {
            for name in &config.attributes {
                if let Some(v) = have.0.get(name) {
                    attrs.push((name.clone(), to_value(v)));
                }
            }
        }
        attrs.sort_by(|a, b| a.0.cmp(&b.0));
    }
    ObjectState {
        pose,
        velocity: None,
        anim,
        attrs,
    }
}

/// Puts a received state on an entity: its transform, velocity (on its
/// [`NetIdentity`]), animation and attributes.
pub fn apply_state(
    world: &mut SceneWorld,
    entity: Entity,
    config: &NetworkObject,
    state: &ObjectState,
) {
    if let (true, Some(p)) = (config.transform, state.pose) {
        let to = Transform {
            position: Vec3::from(p.position),
            rotation: Quat::from_array(p.rotation).normalize(),
            scale: Vec3::from(p.scale),
        };
        let had = world
            .get::<&mut Transform>(entity)
            .map(|mut t| *t = to)
            .is_ok();
        if !had {
            let _ = world.insert_one(entity, to);
        }
    }
    if let Ok(mut id) = world.get::<&mut NetIdentity>(entity) {
        id.velocity = state.velocity;
    }
    if let (true, Some(anim)) = (config.animation, &state.anim) {
        apply_anim(world, entity, anim);
    }
    if !state.attrs.is_empty() {
        let synced = |name: &str| config.attributes.iter().any(|a| a == name);
        if let Ok(mut have) = world.get::<&mut Attributes>(entity) {
            for (name, v) in &state.attrs {
                if synced(name) {
                    have.0.insert(name.clone(), from_value(v));
                }
            }
            return;
        }
        let map = state
            .attrs
            .iter()
            .filter(|(n, _)| synced(n))
            .map(|(n, v)| (n.clone(), from_value(v)))
            .collect();
        let _ = world.insert_one(entity, Attributes(map));
    }
}

/// Makes an entity's animation play what the copied one does.
fn apply_anim(world: &mut SceneWorld, entity: Entity, anim: &AnimSync) {
    let Some(now) = automata_scene::animation_state(world, entity) else {
        return;
    };
    let mut commands = Vec::new();
    match anim {
        AnimSync::Clip {
            clip,
            time,
            speed,
            looping,
            ..
        } => match clip {
            None if now.clip.is_some() => commands.push(AnimationCommand::Stop(0.1)),
            None => {}
            Some(clip) if now.clip.as_deref() != Some(clip) => {
                commands.push(AnimationCommand::Play {
                    clip: clip.clone(),
                    options: PlayOptions {
                        looping: *looping,
                        speed: Some(*speed),
                        fade: 0.1,
                        restart: true,
                    },
                });
                commands.push(AnimationCommand::Seek(*time));
            }
            Some(_) => {
                if (now.speed - speed).abs() > 1e-3 {
                    commands.push(AnimationCommand::Speed(*speed));
                }
                let mut off = (now.time - time).abs();
                if *looping && now.duration > 0.0 {
                    off = off.min(now.duration - off);
                }
                if off > 0.2 {
                    commands.push(AnimationCommand::Seek(*time));
                }
            }
        },
        AnimSync::Graph { params } => {
            let Some(graph) = now.graph else {
                return;
            };
            for (name, value) in params {
                let differs = graph
                    .params
                    .iter()
                    .any(|p| &p.name == name && (p.value - value).abs() > 1e-4);
                if differs {
                    commands.push(AnimationCommand::Set(name.clone(), *value));
                }
            }
        }
    }
    for c in &commands {
        automata_scene::command_animation(world, entity, c);
    }
}
