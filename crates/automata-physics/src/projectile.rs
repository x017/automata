//! L1c: projectiles, fast movers simulated in Rust: bullets, arrows,
//! thrown things, balls, and patterns of many shots.
//!
//! A [`Projectile`] sits on the first entity of a prefab and says how its
//! shots fly: launch `speed`, `gravity` (a share of the world's), `drag`,
//! `lifetime`, `range`, `homing` towards a target, its `radius`, and what
//! happens on contact ([`OnContact`]: vanish, stop, stick or bounce).
//! [`fire_projectiles`] makes shots from it. Shots aren't rigid bodies and
//! have no colliders: every physics step moves each one and sweeps its
//! radius along the move against the world's colliders, so even a very
//! fast one never passes through a thin wall. Each contact is reported as
//! a [`ProjectileHit`] (on the event queue, and to scripts as `on_hit` on
//! the shooter), with the point, the surface normal, the direction and the
//! velocity, so a game decides what a hit means.
//!
//! A shot never touches the entity that fired it (its `owner`), nor
//! anything that belongs to the same character (see
//! [`owner_root`]), nor other shots. Collision layers decide the rest, as
//! for hit volumes.
//!
//! Finished shots aren't despawned: they're hidden and **parked**
//! ([`FlightPhase::Parked`]), and the next shot from the same prefab reuses
//! one, so firing thousands a second doesn't keep making entities.
//! Shots on a sprite (or a 2D collider) fly in the 2D world on X/Y; the
//! rest in 3D.

use glam::{Mat3, Quat, Vec3};
use hecs::Entity;

use automata_scene::{SceneWorld, Transform};

use crate::det::Map;
use crate::hit_volume::{owner_root, world_pose};

/// The most shots in flight at once (more are refused).
pub const MAX_PROJECTILES: usize = 50_000;

/// The most parked shots kept per prefab (more are despawned).
pub const MAX_PARKED: usize = 2_048;

/// The longest a shot can live, in seconds.
pub const MAX_LIFETIME: f32 = 600.0;

/// Below this speed into a surface (m/s) a bouncing shot comes to rest
/// instead of bouncing again.
pub const REST_SPEED: f32 = 0.5;

/// The most contacts one shot handles in one step (bounces in a corner).
const MAX_CONTACTS_PER_STEP: usize = 4;

/// What a shot does when it touches something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum OnContact {
    /// Disappears (a bullet, a fireball).
    #[default]
    Vanish,
    /// Stops where it touched and stays until its lifetime ends (a
    /// thrown rock that lands).
    Stop,
    /// Stops and stays stuck to what it hit, moving with it, until its
    /// lifetime ends (an arrow, a dart).
    Stick,
    /// Bounces off, keeping `restitution` of its speed into the surface,
    /// up to `bounces` times; the next contact ends it. Slow enough, it
    /// comes to rest instead (a grenade, a ball).
    Bounce,
}

impl OnContact {
    /// Every kind's name, in the Inspector's order.
    pub const NAMES: [&'static str; 4] = ["vanish", "stop", "stick", "bounce"];

    /// The kind's name (`"vanish"`, `"stop"`, `"stick"`, `"bounce"`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Vanish => "vanish",
            Self::Stop => "stop",
            Self::Stick => "stick",
            Self::Bounce => "bounce",
        }
    }

    /// The kind called `name` (any case), if there is one.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "vanish" => Self::Vanish,
            "stop" => Self::Stop,
            "stick" => Self::Stick,
            "bounce" => Self::Bounce,
            _ => return None,
        })
    }

    /// The next kind, in the Inspector's order (wrapping).
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Self::Vanish => Self::Stop,
            Self::Stop => Self::Stick,
            Self::Stick => Self::Bounce,
            Self::Bounce => Self::Vanish,
        }
    }
}

/// Component (on a prefab's first entity): how shots fired from the
/// prefab fly. See the [module docs](crate::projectile).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Projectile {
    /// The name hits report (`hit.volume`); empty: the entity's name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The radius swept along each move, in metres (0: a thin ray).
    pub radius: f32,
    /// Launch speed (m/s) for shots fired with a direction rather than a
    /// velocity.
    pub speed: f32,
    /// How much of the world's gravity pulls it: 0 flies straight, 1
    /// arcs like a thrown thing.
    pub gravity: f32,
    /// How quickly air slows it, per second (0: not at all; 1 loses about
    /// two thirds of its speed in a second).
    pub drag: f32,
    /// Seconds before it vanishes, however it's doing (flying, resting
    /// or stuck), above 0.
    pub lifetime: f32,
    /// Metres it can travel before it vanishes (0: no limit).
    pub range: f32,
    /// How fast it turns towards its target (the middle of the target's
    /// collider, or its origin without one), in degrees per second (0: it
    /// doesn't home).
    pub homing: f32,
    /// What it does on contact.
    pub on_contact: OnContact,
    /// With [`OnContact::Bounce`]: how many bounces before the next
    /// contact ends it.
    pub bounces: u32,
    /// With [`OnContact::Bounce`]: the share of its speed into the surface
    /// it keeps (0 to 1).
    pub restitution: f32,
    /// Turns to face where it's going: its -Z axis in 3D, its +X axis in
    /// 2D.
    pub align: bool,
    /// The push (impulse, N·s) it gives a dynamic body it hits, along its
    /// direction (0: none).
    pub push: f32,
    /// The collision layer it's on (empty: Default).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub layer: String,
    /// The layers it touches, narrowing its layer's (`None`: all its
    /// layer touches).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collides_with: Option<Vec<String>>,
    /// Whether trigger colliders count as contacts too.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sensors: bool,
}

impl Default for Projectile {
    fn default() -> Self {
        Self {
            name: String::new(),
            radius: 0.05,
            speed: 20.0,
            gravity: 0.0,
            drag: 0.0,
            lifetime: 5.0,
            range: 0.0,
            homing: 0.0,
            on_contact: OnContact::Vanish,
            bounces: 3,
            restitution: 0.6,
            align: true,
            push: 0.0,
            layer: String::new(),
            collides_with: None,
            sensors: false,
        }
    }
}

impl Projectile {
    /// A straight, quick shot: `speed` m/s, vanishing on contact.
    #[must_use]
    pub fn bullet(speed: f32) -> Self {
        Self {
            speed,
            ..Self::default()
        }
    }

    /// An arcing shot that sticks in what it hits (an arrow).
    #[must_use]
    pub fn arrow(speed: f32) -> Self {
        Self {
            speed,
            gravity: 1.0,
            on_contact: OnContact::Stick,
            lifetime: 10.0,
            ..Self::default()
        }
    }

    /// A thrown thing that bounces (a grenade, a ball).
    #[must_use]
    pub fn bouncy(speed: f32, radius: f32) -> Self {
        Self {
            speed,
            radius,
            gravity: 1.0,
            on_contact: OnContact::Bounce,
            align: false,
            ..Self::default()
        }
    }

    /// Named `name` in hits.
    #[must_use]
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// On collision layer `layer`.
    #[must_use]
    pub fn on_layer(mut self, layer: &str) -> Self {
        self.layer = layer.trim().to_string();
        self
    }

    /// Touching only `layers` (of what its layer touches).
    #[must_use]
    pub fn colliding_with<S: AsRef<str>>(mut self, layers: &[S]) -> Self {
        self.collides_with = Some(layers.iter().map(|s| s.as_ref().to_string()).collect());
        self
    }

    /// What's wrong with these settings, if anything (for `automata check`
    /// and the Inspector).
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        let from_zero = |v: f32| v.is_finite() && v >= 0.0;
        if !from_zero(self.radius) || self.radius > 10.0 {
            return Some("its radius must be from 0 to 10 metres");
        }
        if !from_zero(self.speed) {
            return Some("its speed must be a number from 0");
        }
        if !self.gravity.is_finite() {
            return Some("its gravity must be a number");
        }
        if !from_zero(self.drag) {
            return Some("its drag must be a number from 0");
        }
        if !self.lifetime.is_finite() || self.lifetime <= 0.0 || self.lifetime > MAX_LIFETIME {
            return Some("its lifetime must be above 0 and at most 600 seconds");
        }
        if !from_zero(self.range) {
            return Some("its range must be a number from 0 (0: no limit)");
        }
        if !from_zero(self.homing) {
            return Some("its homing must be a number of degrees a second from 0");
        }
        if !(0.0..=1.0).contains(&self.restitution) {
            return Some("its restitution must be from 0 to 1");
        }
        if !from_zero(self.push) {
            return Some("its push must be a number from 0");
        }
        None
    }
}

/// Where a shot is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum FlightPhase {
    /// Moving.
    #[default]
    Flying,
    /// Stopped where it touched something ([`OnContact::Stop`], or a
    /// bounce too slow to go on).
    Resting,
    /// Stuck to `to` ([`OnContact::Stick`]), at `offset` and `turn` in its
    /// axes.
    Stuck {
        /// What it's stuck in.
        to: Entity,
        /// Where, in `to`'s axes (unscaled).
        offset: Vec3,
        /// Its rotation relative to `to`'s.
        turn: Quat,
    },
    /// Finished: hidden and waiting to be fired again.
    Parked,
}

impl FlightPhase {
    /// Its name for scripts (`"flying"`, `"resting"`, `"stuck"`,
    /// `"parked"`).
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Flying => "flying",
            Self::Resting => "resting",
            Self::Stuck { .. } => "stuck",
            Self::Parked => "parked",
        }
    }
}

/// Component: a fired shot's state (the engine adds it when firing).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ProjectileFlight {
    /// Its velocity (m/s).
    pub velocity: Vec3,
    /// Seconds since it was fired.
    pub age: f32,
    /// Metres travelled.
    pub travelled: f32,
    /// Who fired it (never touched by it).
    pub owner: Option<Entity>,
    /// What it homes in on.
    pub target: Option<Entity>,
    /// Bounces so far.
    pub bounces: u32,
    /// Hits so far (each hit's `seq`).
    pub seq: u64,
    /// Where it is in its life.
    pub phase: FlightPhase,
    /// Whether it flies in the 2D world.
    pub flat: bool,
    /// Times this entity has been fired (each firing is a new shot).
    pub shots: u32,
}

impl ProjectileFlight {
    /// Whether it's out in the world (not parked).
    #[must_use]
    pub fn live(&self) -> bool {
        self.phase != FlightPhase::Parked
    }
}

/// Component: the prefab a shot was made from (where it's parked).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectileSource(pub String);

/// A shot touching something: on the event queue (`ProjectileHit`) and,
/// for scripts, `on_hit` on the shooter.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectileHit {
    /// The shot.
    pub projectile: Entity,
    /// Who fired it.
    pub owner: Option<Entity>,
    /// What it touched.
    pub other: Entity,
    /// Where, on the surface, in the world.
    pub point: Vec3,
    /// The surface's normal there (pointing out of it).
    pub normal: Vec3,
    /// Which way the shot was going (unit length).
    pub direction: Vec3,
    /// Its velocity as it touched (m/s).
    pub velocity: Vec3,
    /// Its name (the Projectile's `name`, else its entity's).
    pub name: String,
    /// This shot's hit number, from 1.
    pub seq: u64,
    /// Which firing of its entity this was (parked shots are reused):
    /// `(projectile, shot, seq)` names one hit for good.
    pub shot: u32,
    /// What it did: its phase after the contact (flying again after a
    /// bounce, resting, stuck or parked).
    pub outcome: &'static str,
}

/// A request to fire a shot (see [`fire_projectiles`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FireRequest {
    /// The prefab: shots from the same one share parked entities.
    pub prefab: String,
    /// Where it starts.
    pub position: Vec3,
    /// Its rotation (else it faces its velocity when aligning, or keeps
    /// the prefab's).
    pub rotation: Option<Quat>,
    /// Its starting velocity.
    pub velocity: Option<Vec3>,
    /// Or a direction, at the Projectile's `speed` (when no velocity).
    pub direction: Option<Vec3>,
    /// Who fires it.
    pub owner: Option<Entity>,
    /// What it homes in on.
    pub target: Option<Entity>,
}

/// A change to a shot in flight (scripts steering it).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ProjectileEdit {
    /// A new velocity.
    pub velocity: Option<Vec3>,
    /// A new target (`Some(None)` stops homing).
    pub target: Option<Option<Entity>>,
    /// Ends it now.
    pub vanish: bool,
}

impl ProjectileEdit {
    /// Applies it to `entity`'s shot (nothing if it isn't one, or is
    /// parked).
    pub fn apply(&self, world: &mut SceneWorld, entity: Entity) {
        let live = world
            .get::<&ProjectileFlight>(entity)
            .is_ok_and(|f| f.live());
        if !live {
            return;
        }
        if self.vanish {
            park(world, entity);
            return;
        }
        if let Ok(mut flight) = world.get::<&mut ProjectileFlight>(entity) {
            if let Some(v) = self.velocity.filter(|v| v.is_finite()) {
                flight.velocity = if flight.flat { v.with_z(0.0) } else { v };
                if flight.phase == FlightPhase::Resting {
                    flight.phase = FlightPhase::Flying;
                }
            }
            if let Some(target) = self.target {
                flight.target = target;
            }
        }
    }
}

/// What firing needs from a runtime: its world, and making (and
/// removing) instances of a prefab.
pub trait ShotSpawner {
    /// The world being played.
    fn world(&mut self) -> &mut SceneWorld;
    /// Makes an instance of `request.prefab` and returns its first entity.
    ///
    /// # Errors
    ///
    /// When the prefab can't be read.
    fn spawn_shot(&mut self, request: &FireRequest) -> Result<Entity, String>;
    /// Removes a shot entity (extra parked ones, or a prefab that isn't a
    /// projectile).
    fn despawn_shot(&mut self, entity: Entity) {
        let _ = self.world().despawn(entity);
    }
}

/// A [`ShotSpawner`] over a bare world and a closure.
struct ClosureSpawner<'a, F> {
    world: &'a mut SceneWorld,
    spawn: F,
}

impl<F> ShotSpawner for ClosureSpawner<'_, F>
where
    F: FnMut(&mut SceneWorld, &FireRequest) -> Result<Entity, String>,
{
    fn world(&mut self) -> &mut SceneWorld {
        self.world
    }

    fn spawn_shot(&mut self, request: &FireRequest) -> Result<Entity, String> {
        (self.spawn)(self.world, request)
    }
}

/// Fires shots: for each request, a parked shot from the same prefab is
/// reused, else `spawn` makes a new entity (the prefab's first entity,
/// which must have a [`Projectile`]). Returns each shot's entity, or why
/// it couldn't be fired.
pub fn fire_projectiles<F>(
    world: &mut SceneWorld,
    requests: &[FireRequest],
    spawn: F,
) -> Vec<Result<Entity, String>>
where
    F: FnMut(&mut SceneWorld, &FireRequest) -> Result<Entity, String>,
{
    fire_projectiles_with(&mut ClosureSpawner { world, spawn }, requests)
}

/// [`fire_projectiles`] through a [`ShotSpawner`] (a runtime that keeps
/// its own records of what it spawns).
pub fn fire_projectiles_with(
    host: &mut impl ShotSpawner,
    requests: &[FireRequest],
) -> Vec<Result<Entity, String>> {
    if requests.is_empty() {
        return Vec::new();
    }
    let mut parked: Map<String, Vec<Entity>> = Map::new();
    let mut live = 0usize;
    for (entity, (flight, source)) in &mut host
        .world()
        .query::<(Entity, (&ProjectileFlight, &ProjectileSource))>()
    {
        if flight.live() {
            live += 1;
        } else {
            parked.entry(source.0.clone()).or_default().push(entity);
        }
    }
    // Too many parked from one prefab (after a big burst): let some go.
    let mut extra = Vec::new();
    for list in parked.values_mut() {
        if list.len() > MAX_PARKED {
            extra.extend(list.drain(MAX_PARKED..));
        }
    }
    for entity in extra {
        host.despawn_shot(entity);
    }
    requests
        .iter()
        .map(|request| {
            if live >= MAX_PROJECTILES {
                return Err(format!(
                    "{}: too many projectiles at once (at most {MAX_PROJECTILES})",
                    request.prefab
                ));
            }
            let reused = parked.get_mut(&request.prefab).and_then(Vec::pop);
            let entity = if let Some(entity) = reused {
                entity
            } else {
                let entity = host.spawn_shot(request)?;
                if !host.world().satisfies::<&Projectile>(entity) {
                    host.despawn_shot(entity);
                    return Err(format!(
                        "{} isn't a projectile: its first entity has no Projectile",
                        request.prefab
                    ));
                }
                let _ = host
                    .world()
                    .insert_one(entity, ProjectileSource(request.prefab.clone()));
                entity
            };
            launch(host.world(), entity, request);
            live += 1;
            Ok(entity)
        })
        .collect()
}

/// Starts `entity`'s shot as `request` asks.
fn launch(world: &mut SceneWorld, entity: Entity, request: &FireRequest) {
    let Ok(settings) = world.get::<&Projectile>(entity).map(|p| (*p).clone()) else {
        return;
    };
    let flat = world.satisfies::<&crate::Collider2D>(entity)
        || world.satisfies::<&automata_scene::Sprite2D>(entity);
    let shots = world
        .get::<&ProjectileFlight>(entity)
        .map_or(0, |f| f.shots);
    let mut rotation = request
        .rotation
        .or_else(|| world.get::<&Transform>(entity).ok().map(|t| t.rotation))
        .unwrap_or(Quat::IDENTITY);
    let forward = if flat {
        rotation * Vec3::X
    } else {
        rotation * Vec3::NEG_Z
    };
    let mut velocity = request
        .velocity
        .filter(|v| v.is_finite())
        .or_else(|| {
            request
                .direction
                .filter(|d| d.is_finite())
                .map(|d| d.normalize_or_zero() * settings.speed)
        })
        .unwrap_or(forward * settings.speed);
    let position = request.position;
    if flat {
        velocity.z = 0.0;
    }
    if settings.align && velocity.length_squared() > 1e-12 && request.rotation.is_none() {
        rotation = facing(velocity, flat);
    }
    let flight = ProjectileFlight {
        velocity,
        owner: request.owner,
        target: request.target,
        flat,
        shots: shots.wrapping_add(1),
        ..ProjectileFlight::default()
    };
    let _ = world.insert_one(entity, flight);
    let placed = world
        .get::<&mut Transform>(entity)
        .map(|mut t| {
            t.position = position;
            t.rotation = rotation;
        })
        .is_ok();
    if !placed {
        let mut t = Transform::from_position(position);
        t.rotation = rotation;
        let _ = world.insert_one(entity, t);
    }
    automata_scene::set_visible(world, entity, true);
}

/// Ends `entity`'s shot: hidden and parked for the next firing.
pub fn park(world: &mut SceneWorld, entity: Entity) {
    if let Ok(mut flight) = world.get::<&mut ProjectileFlight>(entity) {
        flight.phase = FlightPhase::Parked;
        flight.velocity = Vec3::ZERO;
        flight.target = None;
    } else {
        return;
    }
    automata_scene::set_visible(world, entity, false);
}

/// Ends every shot (`ctx.projectiles.clear()`), or just `prefab`'s.
pub fn clear_projectiles(world: &mut SceneWorld, prefab: Option<&str>) {
    let live: Vec<Entity> = world
        .query::<(Entity, (&ProjectileFlight, &ProjectileSource))>()
        .iter()
        .filter(|(_, (f, s))| f.live() && prefab.is_none_or(|p| s.0 == p))
        .map(|(e, _)| e)
        .collect();
    for entity in live {
        park(world, entity);
    }
}

/// How many shots are out in the world (of `prefab`, or all).
#[must_use]
pub fn live_projectiles(world: &SceneWorld, prefab: Option<&str>) -> usize {
    world
        .query::<(&ProjectileFlight, &ProjectileSource)>()
        .iter()
        .filter(|(f, s)| f.live() && prefab.is_none_or(|p| s.0 == p))
        .count()
}

/// How many shots are out from each prefab (prefabs with none left out).
#[must_use]
pub fn live_counts(world: &SceneWorld) -> Vec<(String, usize)> {
    let mut counts: Map<String, usize> = Map::new();
    for (flight, source) in &mut world.query::<(&ProjectileFlight, &ProjectileSource)>() {
        if flight.live() {
            *counts.entry(source.0.clone()).or_default() += 1;
        }
    }
    let mut out: Vec<_> = counts.into_iter().collect();
    out.sort();
    out
}

/// The rotation that faces `velocity`: -Z along it in 3D (keeping +Y up
/// as far as it can), +X along it in 2D (turning about Z).
#[must_use]
pub fn facing(velocity: Vec3, flat: bool) -> Quat {
    if flat {
        return Quat::from_rotation_z(velocity.y.atan2(velocity.x));
    }
    let f = velocity.normalize_or_zero();
    if f == Vec3::ZERO {
        return Quat::IDENTITY;
    }
    let up = if f.y.abs() > 0.999 { Vec3::Z } else { Vec3::Y };
    let right = f.cross(up).normalize();
    let up = right.cross(f);
    Quat::from_mat3(&Mat3::from_cols(right, up, -f)).normalize()
}

/// A contact a world found along a move.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Contact {
    /// What was touched.
    pub other: Entity,
    /// How far along the move (0 to 1).
    pub toi: f32,
    /// Where, on its surface.
    pub point: Vec3,
    /// Its outward normal there.
    pub normal: Vec3,
}

/// What a world needs to move its shots: sweeping a move.
pub(crate) trait Sweeper {
    /// The first thing a shot of `settings` moving by `travel` from
    /// `from` touches, skipping what `skip` says.
    fn sweep(
        &self,
        settings: &Projectile,
        from: Vec3,
        travel: Vec3,
        skip: &dyn Fn(Entity) -> bool,
    ) -> Option<Contact>;
    /// Whether `entity` is hidden (rests from queries).
    fn hidden(&self, entity: Entity) -> bool;
}

/// One step's results.
#[derive(Debug, Default)]
pub(crate) struct ShotStep {
    /// The contacts, in order.
    pub hits: Vec<ProjectileHit>,
    /// Pushes for dynamic bodies: (entity, impulse, point).
    pub pushes: Vec<(Entity, Vec3, Vec3)>,
}

/// Turns `velocity` towards `wanted` by at most `max_angle` radians,
/// keeping its speed.
fn turn_towards(velocity: Vec3, wanted: Vec3, max_angle: f32) -> Vec3 {
    let speed = velocity.length();
    let (from, to) = (velocity.normalize_or_zero(), wanted.normalize_or_zero());
    if speed < 1e-6 || to == Vec3::ZERO || from == Vec3::ZERO {
        return velocity;
    }
    let angle = from.dot(to).clamp(-1.0, 1.0).acos();
    if angle <= max_angle {
        return to * speed;
    }
    let full = Quat::from_rotation_arc(from, to);
    let part = Quat::IDENTITY.slerp(full, max_angle / angle);
    (part * from).normalize_or_zero() * speed
}

/// Where a homing shot steers for `target`: its collider's centre (its
/// offset turned and scaled with it), or its origin without one.
fn aim_point(scene: &SceneWorld, target: Entity) -> Option<Vec3> {
    let (p, r, s) = world_pose(scene, target)?;
    let offset = scene
        .get::<&crate::components::Collider3D>(target)
        .map(|c| c.offset)
        .or_else(|_| {
            scene
                .get::<&crate::components::Collider2D>(target)
                .map(|c| c.offset)
        })
        .unwrap_or([0.0; 3]);
    Some(p + r * (Vec3::from(offset) * s))
}

/// Moves every live shot of this world (`flat`: the 2D world's) by `dt`
/// seconds: homing, gravity, drag, the swept move and its contacts,
/// following what stuck ones are stuck in, and parking finished ones.
#[allow(clippy::too_many_lines)] // one shot's life in order
pub(crate) fn step_shots(
    scene: &mut SceneWorld,
    world: &dyn Sweeper,
    gravity: Vec3,
    flat: bool,
    dt: f32,
) -> ShotStep {
    let mut out = ShotStep::default();
    let shots: Vec<(Entity, ProjectileFlight, Vec3, Quat)> = scene
        .query::<(Entity, &ProjectileFlight, &Transform)>()
        .iter()
        .filter(|(_, f, _)| f.live() && f.flat == flat)
        .map(|(e, f, t)| (e, *f, t.position, t.rotation))
        .collect();
    if shots.is_empty() || dt <= 0.0 {
        return out;
    }
    // Where targets and what shots are stuck in are (read before any
    // shot moves).
    let mut places: Map<Entity, Option<(Vec3, Quat)>> = Map::new();
    // Where homing shots steer: the middle of the target's collider, not
    // its feet (a character's origin is on the ground).
    let mut aims: Map<Entity, Option<Vec3>> = Map::new();
    for (_, f, _, _) in &shots {
        if let (FlightPhase::Flying, Some(t)) = (f.phase, f.target) {
            aims.entry(t).or_insert_with(|| aim_point(scene, t));
        }
        let wanted = match f.phase {
            FlightPhase::Stuck { to, .. } => Some(to),
            FlightPhase::Flying => f.target,
            _ => None,
        };
        if let Some(e) = wanted {
            places
                .entry(e)
                .or_insert_with(|| world_pose(scene, e).map(|(p, r, _)| (p, r)));
        }
    }
    let mut ended = Vec::new();
    let mut moved: Vec<(Entity, ProjectileFlight, Vec3, Quat)> = Vec::with_capacity(shots.len());
    {
        let scene: &SceneWorld = scene;
        for (entity, mut flight, mut position, mut rotation) in shots {
            let Ok(settings) = scene.get::<&Projectile>(entity) else {
                continue;
            };
            flight.age += dt;
            let mut finished = flight.age >= settings.lifetime;
            match flight.phase {
                FlightPhase::Stuck { to, offset, turn } => {
                    match places.get(&to).copied().flatten() {
                        Some((p, r)) if !world.hidden(to) => {
                            position = p + r * offset;
                            rotation = (r * turn).normalize();
                        }
                        _ => finished = true, // what it was in is gone
                    }
                }
                FlightPhase::Flying if !finished => {
                    // Homing, gravity and drag change the velocity first.
                    if settings.homing > 0.0 {
                        if let Some(Some(p)) =
                            flight.target.map(|t| aims.get(&t).copied().flatten())
                        {
                            let mut wanted = p - position;
                            if flat {
                                wanted.z = 0.0;
                            }
                            flight.velocity = turn_towards(
                                flight.velocity,
                                wanted,
                                settings.homing.to_radians() * dt,
                            );
                        }
                    }
                    flight.velocity += gravity * settings.gravity * dt;
                    if settings.drag > 0.0 {
                        flight.velocity *= (-settings.drag * dt).exp();
                    }
                    if flat {
                        flight.velocity.z = 0.0;
                    }
                    let owner = flight.owner.map(|o| owner_root(scene, o));
                    let skip = |other: Entity| {
                        other == entity
                            || scene.satisfies::<&ProjectileFlight>(other)
                            || owner.is_some_and(|o| owner_root(scene, other) == o)
                    };
                    let name = if settings.name.is_empty() {
                        scene
                            .get::<&automata_scene::Name>(entity)
                            .map(|n| n.0.clone())
                            .unwrap_or_default()
                    } else {
                        settings.name.clone()
                    };
                    let mut left = 1.0f32;
                    for _ in 0..MAX_CONTACTS_PER_STEP {
                        let travel = flight.velocity * dt * left;
                        let length = travel.length();
                        if length < 1e-9 {
                            break;
                        }
                        let Some(contact) = world.sweep(&settings, position, travel, &skip) else {
                            position += travel;
                            flight.travelled += length;
                            break;
                        };
                        let toi = contact.toi.clamp(0.0, 1.0);
                        position += travel * toi;
                        flight.travelled += length * toi;
                        left *= 1.0 - toi;
                        let direction = travel / length;
                        let normal = if contact.normal.length_squared() > 1e-12 {
                            contact.normal.normalize()
                        } else {
                            -direction
                        };
                        if settings.push > 0.0 {
                            out.pushes.push((
                                contact.other,
                                direction * settings.push,
                                contact.point,
                            ));
                        }
                        let velocity = flight.velocity;
                        flight.seq += 1;
                        let outcome = match settings.on_contact {
                            OnContact::Vanish => {
                                finished = true;
                                "parked"
                            }
                            OnContact::Stop => {
                                flight.phase = FlightPhase::Resting;
                                "resting"
                            }
                            OnContact::Stick => {
                                match places
                                    .entry(contact.other)
                                    .or_insert_with(|| {
                                        world_pose(scene, contact.other).map(|(p, r, _)| (p, r))
                                    })
                                    .as_ref()
                                {
                                    Some(&(p, r)) => {
                                        let inv = r.inverse();
                                        flight.phase = FlightPhase::Stuck {
                                            to: contact.other,
                                            offset: inv * (position - p),
                                            turn: (inv * rotation).normalize(),
                                        };
                                    }
                                    None => flight.phase = FlightPhase::Resting,
                                }
                                flight.phase.name()
                            }
                            OnContact::Bounce => {
                                let into = flight.velocity.dot(normal);
                                let along = flight.velocity - normal * into;
                                let back = -into * settings.restitution;
                                if flight.bounces >= settings.bounces {
                                    finished = true;
                                    "parked"
                                } else if back.abs() < REST_SPEED {
                                    flight.phase = FlightPhase::Resting;
                                    "resting"
                                } else {
                                    flight.bounces += 1;
                                    flight.velocity = along + normal * back;
                                    // Off the surface a little, so the next
                                    // sweep starts clear of it.
                                    position += normal * 1e-3;
                                    "flying"
                                }
                            }
                        };
                        out.hits.push(ProjectileHit {
                            projectile: entity,
                            owner: flight.owner,
                            other: contact.other,
                            point: contact.point,
                            normal,
                            direction,
                            velocity,
                            name: name.clone(),
                            seq: flight.seq,
                            shot: flight.shots,
                            outcome,
                        });
                        if finished || flight.phase != FlightPhase::Flying {
                            if flight.phase != FlightPhase::Flying {
                                flight.velocity = Vec3::ZERO;
                            }
                            break;
                        }
                    }
                    if settings.range > 0.0 && flight.travelled >= settings.range {
                        finished = true;
                    }
                    if settings.align
                        && flight.phase == FlightPhase::Flying
                        && flight.velocity.length_squared() > 1e-12
                    {
                        rotation = facing(flight.velocity, flat);
                    }
                }
                _ => {}
            }
            if finished {
                ended.push(entity);
            }
            moved.push((entity, flight, position, rotation));
        }
    }
    for (entity, flight, position, rotation) in moved {
        if let Ok(mut f) = scene.get::<&mut ProjectileFlight>(entity) {
            *f = flight;
        }
        if let Ok(mut t) = scene.get::<&mut Transform>(entity) {
            t.position = position;
            t.rotation = rotation;
        }
    }
    for entity in ended {
        park(scene, entity);
    }
    out
}

/// Every live shot's settings and state, for scripts: (entity, flight,
/// position).
#[must_use]
pub fn live_shots(world: &SceneWorld) -> Vec<(Entity, ProjectileFlight, Vec3)> {
    world
        .query::<(Entity, &ProjectileFlight, &Transform)>()
        .iter()
        .filter(|(_, f, _)| f.live())
        .map(|(e, f, t)| (e, *f, t.position))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contact_kinds_have_names_and_cycle() {
        for name in OnContact::NAMES {
            let kind = OnContact::from_name(name).unwrap();
            assert_eq!(kind.name(), name);
        }
        assert_eq!(OnContact::from_name(" Stick "), Some(OnContact::Stick));
        assert_eq!(OnContact::from_name("explode"), None);
        assert_eq!(OnContact::Bounce.next(), OnContact::Vanish);
    }

    #[test]
    fn settings_say_what_is_wrong() {
        assert_eq!(Projectile::default().problem(), None);
        assert_eq!(Projectile::arrow(40.0).problem(), None);
        let bad = |p: Projectile| p.problem().is_some();
        assert!(bad(Projectile {
            lifetime: 0.0,
            ..Projectile::default()
        }));
        assert!(bad(Projectile {
            radius: -1.0,
            ..Projectile::default()
        }));
        assert!(bad(Projectile {
            restitution: 1.5,
            ..Projectile::default()
        }));
        assert!(bad(Projectile {
            speed: f32::NAN,
            ..Projectile::default()
        }));
    }

    #[test]
    fn facing_points_minus_z_or_plus_x_along_the_velocity() {
        let q = facing(Vec3::new(1.0, 0.0, 0.0), false);
        assert!((q * Vec3::NEG_Z - Vec3::X).length() < 1e-5);
        assert!((q * Vec3::Y - Vec3::Y).length() < 1e-5, "stays upright");
        let up = facing(Vec3::Y, false);
        assert!((up * Vec3::NEG_Z - Vec3::Y).length() < 1e-5);
        let flat = facing(Vec3::new(0.0, 2.0, 0.0), true);
        assert!((flat * Vec3::X - Vec3::Y).length() < 1e-5);
    }

    #[test]
    fn homing_turns_at_most_its_rate_and_keeps_its_speed() {
        let v = turn_towards(Vec3::new(10.0, 0.0, 0.0), Vec3::Y, 0.1);
        assert!((v.length() - 10.0).abs() < 1e-4);
        assert!((v.normalize().dot(Vec3::X).acos() - 0.1).abs() < 1e-4);
        let all = turn_towards(Vec3::new(10.0, 0.0, 0.0), Vec3::Y, 3.0);
        assert!((all - Vec3::new(0.0, 10.0, 0.0)).length() < 1e-4);
    }
}
