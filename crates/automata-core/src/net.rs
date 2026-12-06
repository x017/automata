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
//! - **Competitive games** (ROADMAP F1i). [`Authority::Predicted`]
//!   objects are moved by the server from their owner's inputs (the
//!   velocity its script asks for each frame, [`Input`]), so a player
//!   can't walk through walls or faster than allowed; the owner moves its
//!   copy the same way at once (prediction) and, when the server's answer
//!   arrives, starts from it and redoes the inputs the server hasn't done
//!   yet, easing out any difference. The server keeps a second of where
//!   everything was, so a shot can be checked against what the shooter
//!   saw ([`Replicator::rewind`], `ctx.physics.raycast(..., at=player)`).
//!   Objects with a [`NetworkObject::range`] are only sent to players
//!   with something of theirs that close ([`NetIdentity::relevant`]).
//!
//! The runtimes (Python's `run_scene`, Oberon's Play) call
//! [`Replicator::update`] once a frame, after the scripts' writes, with a
//! [`NetHost`] that spawns prefabs their way.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use std::collections::VecDeque;

pub use automata_net::replication::Input;
use automata_net::replication::{
    AnimSync, Baselines, Clock, InputBatch, NetId, ObjectState, Objects, Pose, Received, RepMsg,
    Track, Value, FIRST_SPAWNED, MAX_INPUTS,
};
use automata_net::{Mode, Session, Target, HOST_ID};
use automata_physics::{CharacterVelocity, PhysicsWorld3D, Remote};
use automata_scene::{AnimationCommand, Entity, Name, Parent, PlayOptions, SceneWorld, Transform};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::scene_file::{AttributeValue, Attributes};

/// Snapshots (and owners' updates) per second.
pub const SEND_RATE: f64 = 30.0;

/// How far in the past copies are shown (seconds), so there's usually a
/// newer state to blend toward.
pub const INTERPOLATION_DELAY: f64 = 0.1;

/// The furthest back the server rewinds to check a shot (seconds): a
/// player with a slower connection than this is checked against a little
/// later than what they saw.
pub const MAX_REWIND: f64 = 0.5;

/// How much of the past the server keeps for rewinding (seconds).
const HISTORY_SECONDS: f64 = 1.0;

/// The longest frame one input stands for (seconds).
const MAX_INPUT_DT: f32 = 0.1;

/// How far ahead of the server's clock a player's inputs may run
/// (seconds): bursts after a stall are fine, a sped-up clock isn't.
const MAX_INPUT_BUDGET: f64 = 0.3;

/// The most inputs a player keeps waiting for the server's answer.
const MAX_PENDING: usize = 256;

/// Inputs go out at most this often (seconds).
const INPUT_INTERVAL: f64 = 1.0 / 60.0 * 0.9;

/// How quickly a predicted object eases out a correction (seconds, the
/// time to cover about two thirds of it).
const CORRECTION_SMOOTHING: f32 = 0.1;

/// Corrections bigger than this (metres) snap instead of easing.
const SNAP_DISTANCE: f32 = 1.5;

/// Who simulates a [`NetworkObject`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Authority {
    /// The server simulates it and sends it to everyone.
    #[default]
    Server,
    /// Its owner simulates it (their avatar); the server passes it on.
    Owner,
    /// The server simulates it from its owner's inputs, and the owner
    /// predicts it (a competitive game's avatar, with a Character
    /// Controller): no walking through walls or faster than allowed.
    Predicted,
}

impl Authority {
    /// Every authority, in menu order.
    pub const ALL: [Self; 3] = [Self::Server, Self::Owner, Self::Predicted];

    /// `"server"`, `"owner"` or `"predicted"`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Owner => "owner",
            Self::Predicted => "predicted",
        }
    }

    /// The authority called `name` (`"server"` / `"owner"` /
    /// `"predicted"`).
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "server" => Some(Self::Server),
            "owner" => Some(Self::Owner),
            "predicted" => Some(Self::Predicted),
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
    /// Faster moves, and teleports, are cut short. For
    /// [`Authority::Predicted`] ones: the fastest its owner may ask it to
    /// walk (across the ground; falling and jumping aren't limited).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub max_speed: f32,
    /// How close (metres) something a player owns must be for them to get
    /// this object (0, the default: everyone, always). Players who own
    /// nothing get everything. Out of range, their copy stays where it
    /// was last seen, with [`NetIdentity::relevant`] false.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub range: f32,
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
            range: 0.0,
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

    /// An object the server moves from its owner's inputs, predicted by
    /// the owner.
    #[must_use]
    pub fn predicted() -> Self {
        Self {
            authority: Authority::Predicted,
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
        if !self.range.is_finite() || self.range < 0.0 {
            self.range = 0.0;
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
    /// Whether this machine simulates it (for a predicted object: its
    /// owner, whose script drives it).
    pub mine: bool,
    /// Its copied velocity (with [`NetworkObject::velocity`]), on machines
    /// that receive it.
    pub velocity: Option<[f32; 3]>,
    /// False while the server isn't sending it here (it's out of this
    /// player's [`NetworkObject::range`]): the copy waits where it was
    /// last seen.
    pub relevant: bool,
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
    /// Moves a predicted object by `displacement` now, as its Character
    /// Controller would (collisions resolved), several times a frame if
    /// need be. Without physics, it just moves.
    fn move_object(&mut self, entity: Entity, displacement: Vec3) {
        if let Ok(mut t) = self.world().get::<&mut Transform>(entity) {
            t.position += displacement;
        }
    }
    /// Puts a predicted object at `position` now (its body too).
    fn place_object(&mut self, entity: Entity, position: Vec3) {
        if let Ok(mut t) = self.world().get::<&mut Transform>(entity) {
            t.position = position;
        }
    }
}

/// A [`NetHost`] over a bare world: prefab paths are relative to `root`,
/// spawned with [`crate::scene_file::spawn_entity`]; predicted objects
/// move through `physics` when there is one.
pub struct WorldHost<'a> {
    /// The world.
    pub world: &'a mut SceneWorld,
    /// Where prefab paths start.
    pub root: PathBuf,
    /// The 3D physics world, for predicted objects' Character Controllers.
    pub physics: Option<&'a mut PhysicsWorld3D>,
}

impl NetHost for WorldHost<'_> {
    fn world(&mut self) -> &mut SceneWorld {
        self.world
    }

    fn move_object(&mut self, entity: Entity, displacement: Vec3) {
        if let Some(p) = self.physics.as_deref_mut() {
            if p.drive_character(self.world, entity, displacement)
                .is_some()
            {
                return;
            }
        }
        if let Ok(mut t) = self.world.get::<&mut Transform>(entity) {
            t.position += displacement;
        }
    }

    fn place_object(&mut self, entity: Entity, position: Vec3) {
        if let Some(p) = self.physics.as_deref_mut() {
            p.place_character(self.world, entity, position);
        } else if let Ok(mut t) = self.world.get::<&mut Transform>(entity) {
            t.position = position;
        }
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
    /// A predicted object's inputs and corrections.
    pred: Prediction,
    /// Whether the newest snapshot had it (a client's copies).
    relevant: bool,
}

/// A predicted object's bookkeeping: on its owner, the inputs the server
/// hasn't done and the correction being eased out; on the server, the
/// newest input done and how far ahead the owner's clock may run.
#[derive(Debug)]
struct Prediction {
    /// The owner's newest input number.
    seq: u32,
    /// The owner's inputs the server hasn't acknowledged, oldest first.
    pending: VecDeque<Input>,
    /// Where the owner's simulation has it (its transform shows it eased).
    sim: Option<Vec3>,
    /// What's left of the last correction, added to `sim` for show.
    offset: Vec3,
    /// The server's position and the newest input it had done, from the
    /// newest snapshot, to start again from.
    correction: Option<([f32; 3], u32)>,
    /// The server's newest input done.
    last: u32,
    /// The server's allowance of input time (seconds).
    budget: f64,
}

impl Default for Prediction {
    fn default() -> Self {
        Self {
            seq: 0,
            pending: VecDeque::new(),
            sim: None,
            offset: Vec3::ZERO,
            correction: None,
            last: 0,
            budget: MAX_INPUT_BUDGET,
        }
    }
}

#[derive(Debug, Default)]
struct Peer {
    baselines: Baselines,
    clock: Clock,
    /// How far behind the server the player's screen is (seconds, at most
    /// [`MAX_REWIND`]), from their newest message.
    lag: Option<f64>,
}

/// Where the objects were at one moment, for rewinding: `(id, entity,
/// position, rotation)`.
type Moment = (f64, Vec<(NetId, Entity, Vec3, Quat)>);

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
    /// The server's past, newest last ([`HISTORY_SECONDS`] of it).
    history: VecDeque<Moment>,
    since_input: f64,
    /// The server's weather fade as last sent to everyone.
    weather_sent: Option<automata_scene::WeatherSync>,
    /// The server's lightning strikes told so far.
    strikes_told: u64,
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

    /// How far behind the server `player`'s screen is (seconds, at most
    /// [`MAX_REWIND`]), on the server once they've sent their first
    /// message after seeing the game.
    #[must_use]
    pub fn lag(&self, player: u64) -> Option<f64> {
        let a = self.active.as_ref()?;
        a.peers.get(&player)?.lag
    }

    /// The players a server can rewind for (see [`Replicator::rewind`]).
    #[must_use]
    pub fn lagged_players(&self) -> Vec<u64> {
        self.active.as_ref().map_or_else(Vec::new, |a| {
            a.peers
                .iter()
                .filter(|(_, p)| p.lag.is_some())
                .map(|(id, _)| *id)
                .collect()
        })
    }

    /// On the server: where every network object was on `player`'s screen
    /// when they last sent (their [`lag`](Self::lag) before `now`), blended
    /// from the server's recent past, as `(entity, position, rotation)`.
    /// Their own objects are left out. Empty on clients, offline, or before
    /// the player's lag is known.
    #[must_use]
    pub fn rewind(&self, player: u64, now: f64) -> Vec<(Entity, Vec3, Quat)> {
        let Some(a) = self.active.as_ref().filter(|a| a.server) else {
            return Vec::new();
        };
        let Some(lag) = a.peers.get(&player).and_then(|p| p.lag) else {
            return Vec::new();
        };
        let at = now - lag;
        let Some(after) = a.history.iter().position(|(t, _)| *t >= at) else {
            // Nothing that recent: the newest there is.
            return a.history.back().map_or_else(Vec::new, |(_, m)| {
                m.iter()
                    .filter(|(id, ..)| a.objects.get(id).is_none_or(|o| o.owner != player))
                    .map(|(_, e, p, r)| (*e, *p, *r))
                    .collect()
            });
        };
        let (t1, newer) = &a.history[after];
        let (t0, older) = if after == 0 {
            (t1, newer)
        } else {
            let (t, m) = &a.history[after - 1];
            (t, m)
        };
        #[allow(clippy::cast_possible_truncation)]
        let k = if t1 > t0 {
            ((at - t0) / (t1 - t0)).clamp(0.0, 1.0) as f32
        } else {
            1.0
        };
        older
            .iter()
            .filter(|(id, ..)| a.objects.get(id).is_none_or(|o| o.owner != player))
            .map(
                |(id, e, p0, r0)| match newer.iter().find(|(n, ..)| n == id) {
                    Some((_, _, p1, r1)) => (*e, p0.lerp(*p1, k), r0.slerp(*r1, k)),
                    None => (*e, *p0, *r0),
                },
            )
            .collect()
    }

    /// [`rewind`](Self::rewind) as motions for the colliders: for every
    /// network object that was somewhere else on `player`'s screen, and
    /// each of its descendants, the rigid motion from where it is now to
    /// where it was (`(translation, rotation)`, applied after its pose),
    /// what [`automata_physics::ColliderSnapshot::moved`] takes.
    #[must_use]
    pub fn rewind_motions(
        &self,
        world: &SceneWorld,
        player: u64,
        now: f64,
    ) -> HashMap<Entity, (Vec3, Quat)> {
        let mut motions = HashMap::new();
        for (entity, past_p, past_r) in self.rewind(player, now) {
            let Ok(t) = world.get::<&Transform>(entity) else {
                continue;
            };
            let rotation = (past_r * t.rotation.inverse()).normalize();
            let translation = past_p - rotation * t.position;
            if translation.length() < 1e-4 && rotation.abs_diff_eq(Quat::IDENTITY, 1e-5) {
                continue;
            }
            motions.insert(entity, (translation, rotation));
        }
        if motions.is_empty() {
            return motions;
        }
        // Their children's colliders go with them.
        let mut children: HashMap<Entity, Vec<Entity>> = HashMap::new();
        for (e, parent) in &mut world.query::<(Entity, &Parent)>() {
            children.entry(parent.0).or_default().push(e);
        }
        let mut todo: Vec<(Entity, (Vec3, Quat))> = motions.iter().map(|(e, m)| (*e, *m)).collect();
        while let Some((e, m)) = todo.pop() {
            for child in children.get(&e).into_iter().flatten() {
                if !motions.contains_key(child) {
                    motions.insert(*child, m);
                    todo.push((*child, m));
                }
            }
        }
        motions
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
                self.server_receive(host, from, msg, now);
            } else if from == HOST_ID
                && !self.client_receive(host, session, msg, now, &mut problems)
            {
                return problems; // left: the scenes differ
            }
        }
        if server {
            self.sync_peers(host, session, now);
            self.refill_budgets(dt);
        }
        let due = self
            .active
            .as_ref()
            .is_some_and(|a| a.since_send + dt >= 1.0 / SEND_RATE);
        if server {
            self.share_weather(host, session, due);
        }
        self.discover(host, session, now, &mut problems);
        self.show_copies(host, now);
        if server {
            self.remember(host, now);
        } else {
            self.predict(host, session, dt, now);
        }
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
            history: VecDeque::new(),
            since_input: 0.0,
            weather_sent: None,
            strikes_told: automata_scene::last_strike(world).map_or(0, |(n, _)| n),
        };
        // The server's weather is everyone's: a client's follows it.
        if !server {
            automata_scene::set_weather_remote(world, true);
        }
        for (i, (key, entity, config)) in scene.into_iter().enumerate() {
            if server {
                let id = NetId::try_from(i + 1).unwrap_or(NetId::MAX);
                let object = Object::new(entity, config, HOST_ID, Some(key), None);
                mark(world, &object, id, true, me);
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
                            relevant: true,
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
                mark(world, &object, id, true, me);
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
        if !a.server {
            automata_scene::set_weather_remote(host.world(), false);
        }
        self.ignored.clear();
    }

    fn server_receive(&mut self, host: &mut dyn NetHost, from: u64, msg: RepMsg, now: f64) {
        let Some(a) = self.active.as_mut() else {
            return;
        };
        let (ack, time, view, objects) = match msg {
            RepMsg::Update {
                ack,
                time,
                view,
                objects,
            } => (ack, time, view, objects),
            RepMsg::Input {
                ack,
                time,
                view,
                objects,
            } => {
                let Some(peer) = a.peers.get_mut(&from) else {
                    return;
                };
                peer.baselines.ack(ack);
                peer.clock.observe(time, now);
                peer.lag = lag_of(view, now).or(peer.lag);
                for batch in objects {
                    if let Some(o) = a.objects.get_mut(&batch.id) {
                        if o.config.authority == Authority::Predicted && o.owner == from {
                            o.take_inputs(host, batch);
                        }
                    }
                }
                return;
            }
            _ => return, // clients only send updates and inputs
        };
        let Some(peer) = a.peers.get_mut(&from) else {
            return;
        };
        peer.baselines.ack(ack);
        peer.lag = lag_of(view, now).or(peer.lag);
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
                    mark(host.world(), &object, id, a.server, a.me);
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
                mark(world, &object, id, a.server, a.me);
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
                    o.pred = Prediction::default();
                    mark(host.world(), o, id, a.server, a.me);
                }
            }
            RepMsg::Snapshot(snap) => {
                let Some(objects) = a.received.rebuild(&snap).cloned() else {
                    return true;
                };
                let at = a.clock.observe(snap.time, now);
                let (server, me) = (a.server, a.me);
                for (id, o) in &mut a.objects {
                    let relevant = (o.controlled(server, me)
                        && o.config.authority == Authority::Owner)
                        || objects.contains_key(id);
                    if relevant != o.relevant {
                        o.relevant = relevant;
                        if relevant {
                            o.track.clear(); // don't slide over from where it was left
                        }
                        if let Ok(mut n) = host.world().get::<&mut NetIdentity>(o.entity) {
                            n.relevant = relevant;
                        }
                    }
                }
                for (id, state) in objects {
                    match a.objects.get_mut(&id) {
                        Some(o)
                            if o.config.authority == Authority::Predicted
                                && o.controlled(server, me) =>
                        {
                            // Ours, as the server has it: start again from there.
                            if let (true, Some(pose)) = (o.config.transform, state.pose) {
                                let done = snap
                                    .acks
                                    .iter()
                                    .find(|(n, _)| *n == id)
                                    .map_or(0, |(_, seq)| *seq);
                                o.pred.correction = Some((pose.position, done));
                            }
                            apply_attrs(host.world(), o.entity, &o.config, &state.attrs);
                        }
                        Some(o) if !o.authoritative(server, me) && !o.controlled(server, me) => {
                            o.track.push(at, state);
                        }
                        None if a.early.len() < 4096 => {
                            a.early.entry(id).or_default().push(at, state);
                        }
                        _ => {}
                    }
                }
            }
            RepMsg::Weather(w) => {
                if let Some(sync) = weather_from_message(&w) {
                    automata_scene::apply_weather_sync(host.world(), &sync);
                }
            }
            RepMsg::Strike {
                angle,
                distance,
                seed,
            } => automata_scene::strike_remote(host.world(), angle, distance, seed),
            RepMsg::Update { .. } | RepMsg::Input { .. } => {}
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
                    if o.config.authority == Authority::Predicted {
                        // It stops where its last input left it.
                        let _ = host.world().remove_one::<CharacterVelocity>(o.entity);
                    }
                    o.pred = Prediction::default();
                    mark(host.world(), o, n, true, HOST_ID);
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
            if let Some(sync) = automata_scene::weather_sync(host.world()) {
                let msg = RepMsg::Weather(weather_message(&sync));
                let _ = session.send_system(&msg.encode(), Target::Player(id), true);
            }
        }
    }

    /// The server tells everyone its lightning strikes as they happen and,
    /// with `fade` (at the send rate), a weather fade that changed.
    fn share_weather(&mut self, host: &mut dyn NetHost, session: &mut Session, fade: bool) {
        let Some(a) = self.active.as_mut() else {
            return;
        };
        if let Some((strikes, [angle, distance, seed])) = automata_scene::last_strike(host.world())
        {
            if strikes > a.strikes_told {
                a.strikes_told = strikes;
                let msg = RepMsg::Strike {
                    angle,
                    distance,
                    seed,
                };
                let _ = session.send_system(&msg.encode(), Target::All, true);
            }
        }
        if !fade {
            return;
        }
        let Some(sync) = automata_scene::weather_sync(host.world()) else {
            return;
        };
        if a.weather_sent.is_some_and(|sent| sent.same_fade(&sync)) {
            return;
        }
        a.weather_sent = Some(sync);
        let msg = RepMsg::Weather(weather_message(&sync));
        let _ = session.send_system(&msg.encode(), Target::All, true);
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
                    mark(world, &object, id, true, HOST_ID);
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
            if o.authoritative(a.server, a.me) || o.controlled(a.server, a.me) {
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
                let state = if o.authoritative(true, HOST_ID) {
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
            // Interest: where each object is, and what each player owns.
            let place = |o: &Object| world.get::<&Transform>(o.entity).ok().map(|t| t.position);
            let mut viewpoints: HashMap<u64, Vec<Vec3>> = HashMap::new();
            for o in a.objects.values() {
                if let Some(p) = place(o) {
                    viewpoints.entry(o.owner).or_default().push(p);
                }
            }
            for (id, peer) in &mut a.peers {
                let mut theirs = all.clone();
                theirs.retain(|n, _| owners.get(n) != Some(id));
                if let Some(eyes) = viewpoints.get(id) {
                    theirs.retain(|n, _| {
                        a.objects.get(n).is_none_or(|o| {
                            o.config.range <= 0.0
                                || o.owner == *id
                                || place(o).is_none_or(|p| {
                                    eyes.iter().any(|e| e.distance(p) <= o.config.range)
                                })
                        })
                    });
                }
                let mut snap = peer.baselines.snapshot(a.tick, now, theirs);
                snap.acks = a
                    .objects
                    .iter()
                    .filter(|(_, o)| {
                        o.config.authority == Authority::Predicted
                            && o.owner == *id
                            && o.pred.last > 0
                    })
                    .map(|(n, o)| (*n, o.pred.last))
                    .collect();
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
                view: a.view(now),
                objects,
            };
            let data = update.encode();
            stats.sent_bytes = data.len();
            stats.sent_total = data.len();
            let _ = session.send_system(&data, Target::Server, false);
        }
    }
}

impl Replicator {
    /// The server lets each player's inputs run ahead of its clock by at
    /// most [`MAX_INPUT_BUDGET`].
    fn refill_budgets(&mut self, dt: f64) {
        let Some(a) = self.active.as_mut() else {
            return;
        };
        for o in a.objects.values_mut() {
            if o.config.authority == Authority::Predicted {
                o.pred.budget = (o.pred.budget + dt).min(MAX_INPUT_BUDGET);
            }
        }
    }

    /// The server notes where everything is (as the players get it), to
    /// rewind to.
    fn remember(&mut self, host: &mut dyn NetHost, now: f64) {
        let Some(a) = self.active.as_mut() else {
            return;
        };
        if a.peers.is_empty() {
            a.history.clear();
            return;
        }
        let world = host.world();
        let moment = a
            .objects
            .iter()
            .filter_map(|(id, o)| {
                let (p, r) = if o.authoritative(true, HOST_ID) {
                    let t = world.get::<&Transform>(o.entity).ok()?;
                    (t.position, t.rotation)
                } else {
                    // Players see the newest state passed on.
                    let pose = o.track.latest()?.pose?;
                    (
                        Vec3::from(pose.position),
                        Quat::from_array(pose.rotation).normalize(),
                    )
                };
                Some((*id, o.entity, p, r))
            })
            .collect();
        if a.history.back().is_some_and(|(t, _)| *t >= now) {
            a.history.pop_back();
        }
        a.history.push_back((now, moment));
        while a
            .history
            .front()
            .is_some_and(|(t, _)| *t < now - HISTORY_SECONDS)
        {
            a.history.pop_front();
        }
    }

    /// A client moves its predicted objects: from the server's newest
    /// answer, the inputs it hasn't done yet again, then this frame's, and
    /// sends the inputs the server hasn't acknowledged.
    fn predict(&mut self, host: &mut dyn NetHost, session: &mut Session, dt: f64, now: f64) {
        let Some(a) = self.active.as_mut() else {
            return;
        };
        let me = a.me;
        #[allow(clippy::cast_possible_truncation)]
        let frame = (dt as f32).min(MAX_INPUT_DT);
        let mut batches = Vec::new();
        for (id, object) in &mut a.objects {
            if object.config.authority != Authority::Predicted || object.owner != me {
                continue;
            }
            let e = object.entity;
            let p = &mut object.pred;
            if let (Some(sim), true) = (p.sim, p.offset != Vec3::ZERO) {
                host.place_object(e, sim); // the eased look off, for physics
            }
            if let Some((at, done)) = p.correction.take() {
                let shown = p.sim.map(|s| s + p.offset);
                p.pending.retain(|i| i.seq > done);
                host.place_object(e, Vec3::from(at));
                for i in &p.pending {
                    host.move_object(e, Vec3::from(i.velocity) * i.dt);
                }
                let redone = position(host.world(), e);
                p.offset = match (shown, redone) {
                    (Some(was), Some(now_at)) if was.distance(now_at) < SNAP_DISTANCE => {
                        was - now_at
                    }
                    _ => Vec3::ZERO,
                };
                p.sim = redone;
            }
            if frame > 0.0 {
                let world = host.world();
                let velocity = world
                    .get::<&CharacterVelocity>(e)
                    .map_or(Vec3::ZERO, |v| v.velocity);
                let rotation = world
                    .get::<&Transform>(e)
                    .map_or(Quat::IDENTITY, |t| t.rotation);
                p.seq += 1;
                let input = Input {
                    seq: p.seq,
                    dt: frame,
                    velocity: velocity.to_array(),
                    rotation: rotation.to_array(),
                }
                .quantized();
                host.move_object(e, Vec3::from(input.velocity) * input.dt);
                p.pending.push_back(input);
                while p.pending.len() > MAX_PENDING {
                    p.pending.pop_front();
                }
                p.sim = position(host.world(), e);
                p.offset *= (-frame / CORRECTION_SMOOTHING).exp();
                if p.offset.length() < 1e-4 {
                    p.offset = Vec3::ZERO;
                }
                if let (Some(sim), true) = (p.sim, p.offset != Vec3::ZERO) {
                    if let Ok(mut t) = host.world().get::<&mut Transform>(e) {
                        t.position = sim + p.offset; // just for show
                    }
                }
            }
            if !p.pending.is_empty() {
                let from = p.pending.len().saturating_sub(MAX_INPUTS);
                let anim = if object.config.animation {
                    read_state(host.world(), e, &object.config).anim
                } else {
                    None
                };
                batches.push(InputBatch {
                    id: *id,
                    inputs: p.pending.iter().skip(from).copied().collect(),
                    anim,
                });
            }
        }
        a.since_input += dt;
        if batches.is_empty() || a.since_input < INPUT_INTERVAL {
            return;
        }
        a.since_input = 0.0;
        let msg = RepMsg::Input {
            ack: a.received.newest(),
            time: now,
            view: a.view(now),
            objects: batches,
        };
        let _ = session.send_system(&msg.encode(), Target::Server, false);
    }
}

impl Active {
    /// The moment of the server's game this client shows at `now`, on the
    /// server's clock (-1 before it's heard from the server).
    fn view(&self, now: f64) -> f64 {
        self.clock
            .remote(now - INTERPOLATION_DELAY)
            .filter(|_| self.received.newest() > 0)
            .unwrap_or(-1.0)
    }
}

/// How far behind `now` a player's screen showing `view` (on the server's
/// clock) is, at most [`MAX_REWIND`]; `None` when they've seen nothing.
/// What a player is told when their game asks for weather in someone
/// else's network game.
pub const REMOTE_WEATHER: &str = "ctx.weather.set: in a network game the server decides the \
     weather, so this player's changes are ignored (change it on the server)";

/// A weather fade as numbers for the wire: each weather's fields in
/// [`automata_renderer::WEATHER_FIELDS`] order.
fn weather_message(sync: &automata_scene::WeatherSync) -> automata_net::replication::WeatherSync {
    let numbers = |w: &automata_renderer::Weather| -> Vec<f32> {
        automata_scene::weather_fields(w)
            .into_iter()
            .flat_map(|(_, values)| values)
            .collect()
    };
    automata_net::replication::WeatherSync {
        from: numbers(&sync.from),
        to: numbers(&sync.to),
        fade: sync.fade,
        elapsed: sync.elapsed,
        time: sync.time,
    }
}

/// The fade [`weather_message`] sent, or `None` when the numbers don't fit
/// this build's weather (a different engine version).
fn weather_from_message(
    msg: &automata_net::replication::WeatherSync,
) -> Option<automata_scene::WeatherSync> {
    let weather = |numbers: &[f32]| -> Option<automata_renderer::Weather> {
        let mut w = automata_renderer::Weather::default();
        let mut rest = numbers;
        for (name, values) in automata_scene::weather_fields(&w.clone()) {
            if rest.len() < values.len() {
                return None;
            }
            let (these, more) = rest.split_at(values.len());
            w.set_field(name, these).ok()?;
            rest = more;
        }
        rest.is_empty().then_some(w)
    };
    Some(automata_scene::WeatherSync {
        from: weather(&msg.from)?,
        to: weather(&msg.to)?,
        fade: msg.fade,
        elapsed: msg.elapsed,
        time: msg.time,
    })
}

fn lag_of(view: f64, now: f64) -> Option<f64> {
    (view.is_finite() && view >= 0.0).then(|| (now - view).clamp(0.0, MAX_REWIND))
}

fn position(world: &SceneWorld, entity: Entity) -> Option<Vec3> {
    world.get::<&Transform>(entity).ok().map(|t| t.position)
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
            pred: Prediction::default(),
            relevant: true,
        }
    }

    /// Whether this machine decides its state (the server, for a predicted
    /// object).
    fn authoritative(&self, server: bool, me: u64) -> bool {
        match self.config.authority {
            Authority::Server | Authority::Predicted => server,
            Authority::Owner => self.owner == me,
        }
    }

    /// Whether this machine's scripts drive it (its owner, for a predicted
    /// object): [`NetIdentity::mine`].
    fn controlled(&self, server: bool, me: u64) -> bool {
        match self.config.authority {
            Authority::Server => server,
            Authority::Owner | Authority::Predicted => self.owner == me,
        }
    }

    /// Whether physics moves it here as usual (no [`Remote`] marker): a
    /// predicted object only on a server that owns it; elsewhere the
    /// replicator moves it.
    fn local(&self, server: bool, me: u64) -> bool {
        match self.config.authority {
            Authority::Server => server,
            Authority::Owner => self.owner == me,
            Authority::Predicted => server && self.owner == me,
        }
    }

    /// The server does a player's inputs for this predicted object: each
    /// new one in order, its frame within the player's time allowance and
    /// its walking speed within [`NetworkObject::max_speed`].
    fn take_inputs(&mut self, host: &mut dyn NetHost, batch: InputBatch) {
        for input in batch.inputs {
            if input.seq <= self.pred.last {
                continue;
            }
            self.pred.last = input.seq;
            let dt = if input.dt.is_finite() {
                #[allow(clippy::cast_possible_truncation)]
                let budget = self.pred.budget.max(0.0) as f32;
                input.dt.clamp(0.0, MAX_INPUT_DT).min(budget)
            } else {
                0.0
            };
            self.pred.budget -= f64::from(dt);
            let mut v = Vec3::from(input.velocity);
            if !v.is_finite() {
                v = Vec3::ZERO;
            }
            let max = self.config.max_speed;
            let across = Vec3::new(v.x, 0.0, v.z);
            if max > 0.0 && across.length() > max {
                let capped = across.normalize_or_zero() * max;
                v = Vec3::new(capped.x, v.y, capped.z);
            }
            let r = Quat::from_array(input.rotation);
            if r.is_finite() && r.length() > 1e-3 {
                if let Ok(mut t) = host.world().get::<&mut Transform>(self.entity) {
                    t.rotation = r.normalize();
                }
            }
            host.move_object(self.entity, v * dt);
            let _ = host
                .world()
                .insert_one(self.entity, CharacterVelocity::new(v));
        }
        if let (true, Some(anim)) = (self.config.animation, &batch.anim) {
            apply_anim(host.world(), self.entity, anim);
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

/// Puts the identity (and the [`Remote`] marker, unless physics moves it
/// here) on an object's entity.
fn mark(world: &mut SceneWorld, o: &Object, id: NetId, server: bool, me: u64) {
    let mine = o.controlled(server, me);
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
            relevant: o.relevant,
        },
    );
    if o.local(server, me) {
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
            match c.authority {
                Authority::Server => 0,
                Authority::Owner => 1,
                Authority::Predicted => 2,
            },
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
    apply_attrs(world, entity, config, &state.attrs);
}

/// Puts received synced attributes on an entity.
fn apply_attrs(
    world: &mut SceneWorld,
    entity: Entity,
    config: &NetworkObject,
    attrs: &[(String, Value)],
) {
    if attrs.is_empty() {
        return;
    }
    let synced = |name: &str| config.attributes.iter().any(|a| a == name);
    if let Ok(mut have) = world.get::<&mut Attributes>(entity) {
        for (name, v) in attrs {
            if synced(name) {
                have.0.insert(name.clone(), from_value(v));
            }
        }
        return;
    }
    let map = attrs
        .iter()
        .filter(|(n, _)| synced(n))
        .map(|(n, v)| (n.clone(), from_value(v)))
        .collect();
    let _ = world.insert_one(entity, Attributes(map));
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
