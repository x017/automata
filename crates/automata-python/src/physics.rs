//! Python bindings for physics queries and per-frame physics operations.
//!
//! The engine steps the physics world before the update callback. Games
//! interact with physics through these views:
//!
//! - **State queries** (`velocity`, `grounded`, `body_count`, `gravity`)
//!   read a snapshot taken right after the physics step.
//! - **Raycasts** (`cast_ray`) are queued with a result key; the engine runs
//!   them after the callback and the results become readable **next frame**
//!   via [`PyPhysics::ray_result`]. This keeps the Python/Rust borrow story
//!   safe (no live world references cross into Python).
//! - **Mutations** (`apply_impulse`, `set_gravity`, ...) are queued as ops
//!   and applied right after the callback returns.
//! - **Shape queries** (`cast_shape`, `overlap`, `point`) answer at once
//!   from the frame's collider snapshots, 3D and 2D (the same snapshot code
//!   Oberon's Play answers scripts with).
//!
//! Rapier itself is never exposed.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use automata_physics::{
    PhysicsState2D, PhysicsState3D, PhysicsWorld2D, PhysicsWorld3D, QueryShape, RayFilter,
};
use automata_scene::{Entity as EntityId, SceneWorld};
use glam::Vec3;
use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;

use crate::scene::entity_from_bits;

/// A queued physics mutation, applied after the update callback.
#[derive(Debug, Clone)]
pub enum PhysicsOp {
    /// Apply an impulse to a 3D dynamic body.
    Impulse3D {
        /// Target entity.
        entity: EntityId,
        /// Impulse vector.
        impulse: Vec3,
    },
    /// Apply a force to a 3D dynamic body.
    Force3D {
        /// Target entity.
        entity: EntityId,
        /// Force vector.
        force: Vec3,
    },
    /// Set a 3D kinematic-velocity body's velocity.
    SetVelocity3D {
        /// Target entity.
        entity: EntityId,
        /// Velocity vector.
        velocity: Vec3,
    },
    /// Set 3D world gravity.
    SetGravity3D {
        /// Gravity vector.
        gravity: Vec3,
    },
    /// Apply an impulse to a 2D dynamic body.
    Impulse2D {
        /// Target entity.
        entity: EntityId,
        /// Impulse vector.
        impulse: Vec3,
    },
    /// A splash in the water (see `PhysicsWorld3D::splash`).
    Splash {
        /// Where (its X and Z).
        position: Vec3,
        /// How hard: 1 is about a crate dropped from a couple of metres.
        strength: f32,
    },
}

/// A queued raycast, resolved after the update callback.
#[derive(Debug, Clone)]
pub struct QueuedRay {
    /// Result slot key (auto-incremented).
    pub key: u64,
    /// Ray origin.
    pub origin: Vec3,
    /// Ray direction (need not be normalized).
    pub direction: Vec3,
    /// Maximum distance.
    pub max_distance: f32,
    /// Entity to exclude (if any).
    pub exclude: Option<EntityId>,
    /// Only colliders on these collision layers (`None`: all).
    pub layers: Option<Vec<String>>,
}

/// A resolved raycast result.
#[derive(Debug, Clone, Copy)]
pub struct RayResult {
    /// Hit entity (if any).
    pub entity: Option<EntityId>,
    /// Impact point.
    pub point: Vec3,
    /// Impact normal.
    pub normal: Vec3,
    /// Distance along the ray.
    pub distance: f32,
}

/// Physics ops and raycasts queued during one frame, plus the results of
/// last frame's raycasts.
#[derive(Debug, Default)]
pub struct PhysicsFrame {
    /// Mutations to apply after the callback.
    pub ops: Vec<PhysicsOp>,
    /// Raycasts to resolve after the callback.
    pub rays: Vec<QueuedRay>,
    /// Results of the previous frame's raycasts, keyed by result key.
    pub results: HashMap<u64, Option<RayResult>>,
    /// Next result key.
    pub next_key: u64,
    /// Show Colliders turned on or off this frame (`ctx.physics.debug`).
    pub debug: Option<bool>,
    /// Snapshots asked for this frame, filled after the callback.
    pub snapshots: Vec<SnapshotCell>,
    /// The snapshot to rewind to after the callback (the last asked).
    pub restore: Option<SnapshotCell>,
}

/// Both physics worlds as saved by `ctx.physics.snapshot()`.
#[derive(Debug, Clone)]
pub struct SavedWorlds {
    /// The 3D world.
    pub world3d: PhysicsState3D,
    /// The 2D world.
    pub world2d: PhysicsState2D,
}

/// Where a snapshot lands once it's taken (empty until then).
pub type SnapshotCell = Rc<RefCell<Option<SavedWorlds>>>;

/// A saved physics world (`ctx.physics.snapshot()`): give it to
/// `ctx.physics.restore` to rewind. Taken where the frame's physics changes
/// land, so `step` is `None` until the frame ends.
#[pyclass(name = "PhysicsSnapshot", module = "automata._core", unsendable)]
#[derive(Clone)]
pub struct PyPhysicsSnapshot {
    cell: SnapshotCell,
}

impl std::fmt::Debug for PyPhysicsSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhysicsSnapshot")
            .field("step", &self.step())
            .finish()
    }
}

#[pymethods]
impl PyPhysicsSnapshot {
    /// The physics step number it holds (`None` until the end of the
    /// frame that took it).
    #[getter]
    fn step(&self) -> Option<u64> {
        self.cell.borrow().as_ref().map(|s| s.world3d.step())
    }

    fn __repr__(&self) -> String {
        match self.step() {
            Some(step) => format!("PhysicsSnapshot(step={step})"),
            None => "PhysicsSnapshot(step=None)".to_string(),
        }
    }
}

/// Shared frame state between the physics views and the game loop.
pub type PhysicsQueue = Rc<RefCell<PhysicsFrame>>;

/// Applies queued mutations and resolves queued raycasts. Snapshots are
/// taken first, then a restore, then the mutations (which land on the
/// restored world): the step order every runner follows.
pub fn apply_physics_ops(
    world3d: &mut PhysicsWorld3D,
    world2d: &mut PhysicsWorld2D,
    scene: &mut SceneWorld,
    queue: &PhysicsQueue,
) {
    let (ops, rays, snapshots, restore) = {
        let mut q = queue.borrow_mut();
        (
            std::mem::take(&mut q.ops),
            std::mem::take(&mut q.rays),
            std::mem::take(&mut q.snapshots),
            q.restore.take(),
        )
    };
    if !snapshots.is_empty() {
        let saved = SavedWorlds {
            world3d: world3d.save_state(),
            world2d: world2d.save_state(),
        };
        for cell in snapshots {
            *cell.borrow_mut() = Some(saved.clone());
        }
    }
    if let Some(cell) = restore {
        if let Some(saved) = cell.borrow().as_ref() {
            world3d.restore_state(&saved.world3d, scene);
            world2d.restore_state(&saved.world2d, scene);
        }
    }
    for op in ops {
        match op {
            PhysicsOp::Impulse3D { entity, impulse } => world3d.apply_impulse(entity, impulse),
            PhysicsOp::Force3D { entity, force } => world3d.apply_force(entity, force),
            PhysicsOp::SetVelocity3D { entity, velocity } => {
                world3d.set_velocity(entity, velocity);
            }
            PhysicsOp::SetGravity3D { gravity } => world3d.set_gravity(gravity),
            PhysicsOp::Impulse2D { entity, impulse } => world2d.apply_impulse(entity, impulse),
            PhysicsOp::Splash { position, strength } => world3d.splash(position, strength),
        }
    }
    let mut results = HashMap::new();
    for ray in rays {
        let mut filter = RayFilter::everything();
        if let Some(ex) = ray.exclude {
            filter = filter.excluding(ex);
        }
        filter.layers = ray.layers;
        let hit = world3d
            .cast_ray(ray.origin, ray.direction, ray.max_distance, &filter)
            .map(|h| RayResult {
                entity: Some(h.entity),
                point: h.point,
                normal: h.normal,
                distance: h.distance,
            });
        results.insert(ray.key, hit);
    }
    queue.borrow_mut().results = results;
}

/// Extracts an entity id from an int (entity bits) or an `EntityView`.
pub(crate) fn entity_id(obj: &Bound<'_, PyAny>) -> PyResult<EntityId> {
    if let Ok(bits) = obj.extract::<u64>() {
        return entity_from_bits(bits);
    }
    if let Ok(view) = obj.cast::<crate::scene::EntityView>() {
        return entity_from_bits(view.borrow().id_bits());
    }
    Err(PyTypeError::new_err(format!(
        "expected an entity id (int) or EntityView, got {}",
        obj.get_type().name()?
    )))
}

/// What a character feels from the physics world this frame: Force
/// Zones' push, a jump pad's launch, and what it stands on.
#[derive(Debug, Clone, Copy, Default)]
struct ZoneFeel {
    push: Vec3,
    launch: Option<Vec3>,
    ground: Option<u64>,
}

impl ZoneFeel {
    /// Every character's feel (those that feel nothing left out).
    fn of_characters(
        scene: &SceneWorld,
        read: impl Fn(automata_scene::Entity) -> (Vec3, Option<Vec3>, Option<automata_scene::Entity>),
    ) -> HashMap<u64, Self> {
        let mut out = HashMap::new();
        for (entity, _) in &mut scene.query::<(
            automata_scene::Entity,
            &automata_physics::CharacterController,
        )>() {
            let (push, launch, ground) = read(entity);
            if push != Vec3::ZERO || launch.is_some() || ground.is_some() {
                let ground = ground.map(|g| g.to_bits().get());
                out.insert(
                    entity.to_bits().get(),
                    Self {
                        push,
                        launch,
                        ground,
                    },
                );
            }
        }
        out
    }

    fn find(map: &HashMap<u64, Self>, entity: &Bound<'_, PyAny>) -> PyResult<Option<Self>> {
        Ok(map.get(&entity_id(entity)?.to_bits().get()).copied())
    }
}

/// Per player, how each network object moves back to where they saw it:
/// `(translation, rotation)` (see `Replicator::rewind_motions`).
pub(crate) type Rewinds = HashMap<u64, HashMap<EntityId, (Vec3, glam::Quat)>>;

/// Per-frame 3D physics view: queries against the stepped world plus queued
/// mutations. Obtained via `ctx.physics`.
#[pyclass(name = "Physics", module = "automata._core", unsendable)]
#[derive(Clone)]
pub struct PyPhysics {
    body_count: usize,
    gravity: (f32, f32, f32),
    velocities: Rc<HashMap<u64, (f32, f32, f32)>>,
    grounded: Rc<HashSet<u64>>,
    feel: Rc<HashMap<u64, ZoneFeel>>,
    colliders: Rc<automata_physics::ColliderSnapshot>,
    colliders2d: Rc<automata_physics::ColliderSnapshot2D>,
    water: Rc<Vec<automata_renderer::WaterSurface>>,
    nav: Option<std::sync::Arc<automata_nav::NavMesh>>,
    queue: PhysicsQueue,
    /// Whether colliders are shown (as of this frame's start, or as set
    /// since).
    debug: bool,
    /// The physics step number as the frame starts.
    step: u64,
    /// The 3D and 2D worlds' fingerprints as the frame starts.
    hashes: (u64, u64),
    /// On a network game's server: per player, how the network objects
    /// move back to where that player saw them (lag compensation).
    rewinds: Rc<Rewinds>,
    /// The colliders as each player saw them, made on first use.
    rewound: Rc<RefCell<HashMap<u64, Rc<automata_physics::ColliderSnapshot>>>>,
}

impl std::fmt::Debug for PyPhysics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Physics")
            .field("body_count", &self.body_count)
            .finish_non_exhaustive()
    }
}

impl PyPhysics {
    /// Snapshots the facts game code can query this frame.
    pub(crate) fn snapshot(
        world: &PhysicsWorld3D,
        scene: &SceneWorld,
        queue: PhysicsQueue,
    ) -> Self {
        let mut velocities = HashMap::new();
        let mut grounded = HashSet::new();
        for (entity, _) in
            &mut scene.query::<(automata_scene::Entity, &automata_physics::RigidBody)>()
        {
            let v = world.velocity(entity);
            if v != Vec3::ZERO {
                velocities.insert(entity.to_bits().get(), (v.x, v.y, v.z));
            }
            // A character its script just sent upwards (a jump) has left
            // the ground, even before the next physics step moves it.
            let asked = scene
                .get::<&automata_physics::CharacterVelocity>(entity)
                .ok();
            if automata_physics::standing(world.grounded(entity), asked.as_deref()) {
                grounded.insert(entity.to_bits().get());
            }
        }
        let feel = ZoneFeel::of_characters(scene, |e| {
            (world.zone_force(e), world.launch(e), world.ground_of(e))
        });
        let g = world.gravity();
        Self {
            body_count: world.body_count(),
            gravity: (g.x, g.y, g.z),
            velocities: Rc::new(velocities),
            grounded: Rc::new(grounded),
            feel: Rc::new(feel),
            colliders: Rc::new(world.collider_snapshot()),
            colliders2d: Rc::new(automata_physics::ColliderSnapshot2D::default()),
            water: Rc::new(world.water_surfaces().to_vec()),
            nav: None,
            queue,
            debug: false,
            step: world.steps(),
            hashes: (world.state_hash(), 0),
            rewinds: Rc::default(),
            rewound: Rc::default(),
        }
    }

    /// Adds where things were on each player's screen (see
    /// `Replicator::rewind_motions`), for `raycast(..., at=player)`.
    pub(crate) fn with_rewinds(mut self, rewinds: Rewinds) -> Self {
        self.rewinds = Rc::new(rewinds);
        self
    }

    /// The colliders as `player` saw them (the present for anyone the
    /// server isn't rewinding for).
    fn colliders_at(&self, player: Option<u64>) -> Rc<automata_physics::ColliderSnapshot> {
        let Some((player, motions)) = player.and_then(|p| self.rewinds.get(&p).map(|m| (p, m)))
        else {
            return Rc::clone(&self.colliders);
        };
        Rc::clone(
            self.rewound
                .borrow_mut()
                .entry(player)
                .or_insert_with(|| Rc::new(self.colliders.moved(motions))),
        )
    }

    /// Adds the 2D world's colliders, for the 2D shape queries.
    pub(crate) fn with_2d(mut self, world: &PhysicsWorld2D) -> Self {
        self.colliders2d = Rc::new(world.collider_snapshot());
        self.hashes.1 = world.state_hash();
        self
    }

    /// Whether colliders are being shown as the frame starts.
    pub(crate) fn with_debug(mut self, on: bool) -> Self {
        self.debug = on;
        self
    }

    /// The query shape a script named.
    fn query_shape(shape: &str, size: &[f32], rotation: (f32, f32, f32)) -> PyResult<QueryShape> {
        QueryShape::from_parts(shape, size, rotation.into()).ok_or_else(|| {
            pyo3::exceptions::PyValueError::new_err(format!(
                "unknown query shape {shape:?} with {} sizes (sphere [r], box [x, y, z], \
                 circle [r] or box2d [x, y])",
                size.len()
            ))
        })
    }

    /// A query's filter: sensors skipped, `exclude` ignored, only `layers`.
    fn query_filter(
        exclude: Option<&Bound<'_, PyAny>>,
        layers: Option<Vec<String>>,
    ) -> PyResult<RayFilter> {
        let mut filter = RayFilter::no_sensors();
        if let Some(e) = exclude.map(entity_id).transpose()? {
            filter = filter.excluding(e);
        }
        filter.layers = layers;
        Ok(filter)
    }

    /// Adds the scene's navigation mesh, for the path queries.
    pub(crate) fn with_nav(mut self, nav: Option<std::sync::Arc<automata_nav::NavMesh>>) -> Self {
        self.nav = nav;
        self
    }
}

#[pymethods]
impl PyPhysics {
    /// The physics step number: how many fixed steps the world has taken
    /// (a restore rewinds it). This frame's physics changes land between
    /// this step and the next.
    #[getter]
    fn step(&self) -> u64 {
        self.step
    }

    /// A fingerprint of both physics worlds as the frame starts, as 16 hex
    /// digits: the step number and every body's pose and velocity, bit for
    /// bit. The same inputs give the same hash on every platform.
    fn hash(&self) -> String {
        automata_physics::hash_hex(automata_physics::combine_hashes(
            self.hashes.0,
            self.hashes.1,
        ))
    }

    /// Saves both physics worlds where this frame's physics changes land
    /// (after the callback, before them). Returns the snapshot at once;
    /// its `step` reads `None` until the frame ends.
    #[pyo3(name = "snapshot")]
    fn take_snapshot(&self) -> PyPhysicsSnapshot {
        let cell: SnapshotCell = Rc::default();
        self.queue.borrow_mut().snapshots.push(Rc::clone(&cell));
        PyPhysicsSnapshot { cell }
    }

    /// Rewinds both physics worlds to `snapshot` where this frame's
    /// physics changes land (they then apply on top). A snapshot taken
    /// this same frame is taken first, so restoring it changes nothing.
    fn restore(&self, snapshot: &PyPhysicsSnapshot) {
        self.queue.borrow_mut().restore = Some(Rc::clone(&snapshot.cell));
    }

    /// Whether the scene has a navigation mesh (it has once a
    /// `Navigation` or a `NavAgent` is in it and the level has floor).
    #[getter]
    fn nav_ready(&self) -> bool {
        self.nav.is_some()
    }

    /// The shortest way over the navigation mesh from `start` to `end`:
    /// the corners as `(x, y, z, link)` tuples (`link` where a jump link
    /// starts), both ends included; or `None` when there's no way (or no
    /// mesh). With `partial`, an unreachable `end` gives the way to the
    /// nearest point that can be reached.
    #[pyo3(signature = (start, end, partial=false))]
    #[allow(clippy::type_complexity)] // the documented Python shape
    fn nav_path(
        &self,
        start: (f32, f32, f32),
        end: (f32, f32, f32),
        partial: bool,
    ) -> Option<Vec<(f32, f32, f32, bool)>> {
        let mesh = self.nav.as_ref()?;
        let path = mesh.find_path(Vec3::from(start), Vec3::from(end), partial)?;
        Some(crate::nav::path_tuples(&path))
    }

    /// The nearest point on the navigation mesh to `point`, no further
    /// than `max_distance`, or `None`.
    #[pyo3(signature = (point, max_distance=5.0))]
    fn nav_nearest(&self, point: (f32, f32, f32), max_distance: f32) -> Option<(f32, f32, f32)> {
        let p = self
            .nav
            .as_ref()?
            .nearest(Vec3::from(point), max_distance)?;
        Some((p.x, p.y, p.z))
    }

    /// Casts a ray right now and returns the closest hit as `(entity,
    /// point, normal, distance)`, or `None`. Tests the colliders as they
    /// were at the start of the frame (after the physics step); sensors
    /// are skipped. `exclude` (an entity or id) ignores the caster itself.
    /// `layers` (collision layer names) only sees colliders on those layers.
    /// `at` (a player id), on a network game's server, tests the network
    /// objects where they were on that player's screen (lag compensation).
    #[pyo3(signature = (origin, direction, max_distance = 1000.0, exclude = None, layers = None, at = None))]
    #[allow(clippy::type_complexity)] // the tuple is the documented Python shape
    fn raycast(
        &self,
        origin: (f32, f32, f32),
        direction: (f32, f32, f32),
        max_distance: f32,
        exclude: Option<&Bound<'_, PyAny>>,
        layers: Option<Vec<String>>,
        at: Option<u64>,
    ) -> PyResult<Option<(u64, (f32, f32, f32), (f32, f32, f32), f32)>> {
        let mut filter = RayFilter::no_sensors();
        if let Some(e) = exclude.map(entity_id).transpose()? {
            filter = filter.excluding(e);
        }
        filter.layers = layers;
        Ok(self
            .colliders_at(at)
            .cast_ray(
                Vec3::new(origin.0, origin.1, origin.2),
                Vec3::new(direction.0, direction.1, direction.2),
                max_distance,
                &filter,
            )
            .map(|h| {
                (
                    h.entity.to_bits().get(),
                    (h.point.x, h.point.y, h.point.z),
                    (h.normal.x, h.normal.y, h.normal.z),
                    h.distance,
                )
            }))
    }

    /// Sweeps a shape and returns the first collider it touches as
    /// `(entity, point, normal, distance)`, or `None`. `shape` is
    /// `"sphere"` (`size` = `[radius]`), `"box"` (half sizes `[x, y, z]`,
    /// turned by the XYZ Euler `rotation` in radians), `"circle"` or
    /// `"box2d"` (half sizes `[x, y]`, turned by `rotation`'s Z) — the last
    /// two ask the 2D world. `point` is where it touches the collider,
    /// `normal` that collider's surface there and `distance` how far the
    /// shape moved. Sensors are skipped.
    #[pyo3(signature = (shape, size, origin, direction, max_distance = 1000.0, exclude = None, layers = None, rotation = (0.0, 0.0, 0.0)))]
    #[allow(clippy::type_complexity, clippy::too_many_arguments)] // the documented Python shape
    #[allow(clippy::needless_pass_by_value)] // pyo3 hands over owned lists
    fn cast_shape(
        &self,
        shape: &str,
        size: Vec<f32>,
        origin: (f32, f32, f32),
        direction: (f32, f32, f32),
        max_distance: f32,
        exclude: Option<&Bound<'_, PyAny>>,
        layers: Option<Vec<String>>,
        rotation: (f32, f32, f32),
    ) -> PyResult<Option<(u64, (f32, f32, f32), (f32, f32, f32), f32)>> {
        let query = Self::query_shape(shape, &size, rotation)?;
        let filter = Self::query_filter(exclude, layers)?;
        let (origin, direction) = (Vec3::from(origin), Vec3::from(direction));
        let hit = match &query {
            QueryShape::World3D(q) => {
                self.colliders
                    .cast_shape(q, origin, direction, max_distance, &filter)
            }
            QueryShape::World2D(q) => {
                self.colliders2d
                    .cast_shape(q, origin, direction, max_distance, &filter)
            }
        };
        Ok(hit.map(|h| {
            (
                h.entity.to_bits().get(),
                h.point.into(),
                h.normal.into(),
                h.distance,
            )
        }))
    }

    /// The entities (ids) whose colliders overlap a shape placed at
    /// `center`, nearest first. Shapes as for [`Self::cast_shape`].
    #[pyo3(signature = (shape, size, center, exclude = None, layers = None, rotation = (0.0, 0.0, 0.0)))]
    #[allow(clippy::needless_pass_by_value)] // pyo3 hands over owned lists
    fn overlap(
        &self,
        shape: &str,
        size: Vec<f32>,
        center: (f32, f32, f32),
        exclude: Option<&Bound<'_, PyAny>>,
        layers: Option<Vec<String>>,
        rotation: (f32, f32, f32),
    ) -> PyResult<Vec<u64>> {
        let query = Self::query_shape(shape, &size, rotation)?;
        let filter = Self::query_filter(exclude, layers)?;
        let found = match &query {
            QueryShape::World3D(q) => self.colliders.overlap(q, Vec3::from(center), &filter),
            QueryShape::World2D(q) => self.colliders2d.overlap(q, Vec3::from(center), &filter),
        };
        Ok(found.into_iter().map(|e| e.to_bits().get()).collect())
    }

    /// The entities (ids) whose colliders contain `point`: the 3D ones,
    /// then the 2D ones (which use its X and Y), each nearest first.
    #[pyo3(signature = (point, exclude = None, layers = None))]
    fn point(
        &self,
        point: (f32, f32, f32),
        exclude: Option<&Bound<'_, PyAny>>,
        layers: Option<Vec<String>>,
    ) -> PyResult<Vec<u64>> {
        let filter = Self::query_filter(exclude, layers)?;
        let p = Vec3::from(point);
        let mut found = self.colliders.colliders_at(p, &filter);
        found.extend(self.colliders2d.colliders_at(p, &filter));
        Ok(found.into_iter().map(|e| e.to_bits().get()).collect())
    }

    /// Whether the game draws its colliders over each frame (**Show
    /// Colliders**): outlines coloured by layer and body type, contact
    /// points, sleeping bodies dimmed. Setting it applies from this frame.
    #[getter]
    fn debug(&self) -> bool {
        // A change this frame wins (any copy of the view may have made it).
        self.queue.borrow().debug.unwrap_or(self.debug)
    }

    #[setter]
    fn set_debug(&mut self, on: bool) {
        self.debug = on;
        self.queue.borrow_mut().debug = Some(on);
    }

    /// The height of the water surface at world `(x, z)`, waves included
    /// (what floating bodies ride), or `None` where there's no water.
    fn water_height(&self, x: f32, z: f32) -> Option<f32> {
        self.water.iter().find_map(|s| s.height_at(x, z))
    }

    /// Make a splash in the water at `position`: rings spread from it and
    /// foam gathers. `strength` 1 is about a crate dropped from a couple of
    /// metres (0 to 10). Shows from the next physics step.
    #[pyo3(signature = (position, strength = 1.0))]
    fn splash(&mut self, position: (f32, f32, f32), strength: f32) {
        self.queue.borrow_mut().ops.push(PhysicsOp::Splash {
            position: Vec3::new(position.0, position.1, position.2),
            strength,
        });
    }

    /// Queue a raycast; returns a result key. The hit is readable **next
    /// frame** via [`ray_result`](Self::ray_result).
    ///
    /// `direction` need not be normalized; `layers` (collision layer names)
    /// only sees colliders on those layers.
    #[pyo3(signature = (origin, direction, max_distance = 1000.0, exclude = None, layers = None))]
    fn cast_ray(
        &mut self,
        origin: (f32, f32, f32),
        direction: (f32, f32, f32),
        max_distance: f32,
        exclude: Option<&Bound<'_, PyAny>>,
        layers: Option<Vec<String>>,
    ) -> PyResult<u64> {
        let exclude = exclude.map(entity_id).transpose()?;
        let mut q = self.queue.borrow_mut();
        let key = q.next_key;
        q.next_key += 1;
        q.rays.push(QueuedRay {
            key,
            origin: Vec3::new(origin.0, origin.1, origin.2),
            direction: Vec3::new(direction.0, direction.1, direction.2),
            max_distance,
            exclude,
            layers,
        });
        Ok(key)
    }

    /// The result of a raycast queued last frame: `(entity, point, normal,
    /// distance)` or `None` (miss, or the key isn't from last frame).
    #[allow(clippy::type_complexity)] // the tuple is the documented Python shape
    fn ray_result(&self, key: u64) -> Option<(u64, (f32, f32, f32), (f32, f32, f32), f32)> {
        let result = *self.queue.borrow().results.get(&key)?;
        result.map(|r| {
            (
                r.entity.map_or(0, |e| e.to_bits().get()),
                (r.point.x, r.point.y, r.point.z),
                (r.normal.x, r.normal.y, r.normal.z),
                r.distance,
            )
        })
    }

    /// Apply an impulse to a dynamic body.
    fn apply_impulse(
        &mut self,
        entity: &Bound<'_, PyAny>,
        impulse: (f32, f32, f32),
    ) -> PyResult<()> {
        let entity = entity_id(entity)?;
        self.queue.borrow_mut().ops.push(PhysicsOp::Impulse3D {
            entity,
            impulse: Vec3::new(impulse.0, impulse.1, impulse.2),
        });
        Ok(())
    }

    /// Apply a force (cleared each step) to a dynamic body.
    fn apply_force(&mut self, entity: &Bound<'_, PyAny>, force: (f32, f32, f32)) -> PyResult<()> {
        let entity = entity_id(entity)?;
        self.queue.borrow_mut().ops.push(PhysicsOp::Force3D {
            entity,
            force: Vec3::new(force.0, force.1, force.2),
        });
        Ok(())
    }

    /// Current linear velocity of an entity's body.
    fn velocity(&self, entity: &Bound<'_, PyAny>) -> PyResult<(f32, f32, f32)> {
        let entity = entity_id(entity)?;
        Ok(self
            .velocities
            .get(&entity.to_bits().get())
            .copied()
            .unwrap_or((0.0, 0.0, 0.0)))
    }

    /// Set a kinematic-velocity body's velocity.
    fn set_velocity(
        &mut self,
        entity: &Bound<'_, PyAny>,
        velocity: (f32, f32, f32),
    ) -> PyResult<()> {
        let entity = entity_id(entity)?;
        self.queue.borrow_mut().ops.push(PhysicsOp::SetVelocity3D {
            entity,
            velocity: Vec3::new(velocity.0, velocity.1, velocity.2),
        });
        Ok(())
    }

    /// Whether the entity's character controller was grounded last step.
    fn grounded(&self, entity: &Bound<'_, PyAny>) -> PyResult<bool> {
        let entity = entity_id(entity)?;
        Ok(self.grounded.contains(&entity.to_bits().get()))
    }

    /// The push (m/s²) Force Zones give a character now; `(0, 0, 0)`
    /// outside them.
    fn zone_force(&self, entity: &Bound<'_, PyAny>) -> PyResult<(f32, f32, f32)> {
        Ok(ZoneFeel::find(&self.feel, entity)?.map_or((0.0, 0.0, 0.0), |f| f.push.into()))
    }

    /// The take-off velocity a jump pad gave a character this frame, or
    /// `None`.
    fn launch(&self, entity: &Bound<'_, PyAny>) -> PyResult<Option<(f32, f32, f32)>> {
        Ok(ZoneFeel::find(&self.feel, entity)?.and_then(|f| f.launch.map(Into::into)))
    }

    /// The id of what a character stands on, or `None`.
    fn ground(&self, entity: &Bound<'_, PyAny>) -> PyResult<Option<u64>> {
        Ok(ZoneFeel::find(&self.feel, entity)?.and_then(|f| f.ground))
    }

    /// World gravity.
    fn gravity(&self) -> (f32, f32, f32) {
        self.gravity
    }

    /// Set world gravity.
    fn set_gravity(&mut self, gravity: (f32, f32, f32)) {
        self.queue.borrow_mut().ops.push(PhysicsOp::SetGravity3D {
            gravity: Vec3::new(gravity.0, gravity.1, gravity.2),
        });
    }

    /// Number of bodies in the 3D world.
    fn body_count(&self) -> usize {
        self.body_count
    }
}

/// Per-frame 2D physics view. Obtained via `ctx.physics2d`.
#[pyclass(name = "Physics2D", module = "automata._core", unsendable)]
#[derive(Clone)]
pub struct PyPhysics2D {
    body_count: usize,
    grounded: Rc<HashSet<u64>>,
    feel: Rc<HashMap<u64, ZoneFeel>>,
    queue: PhysicsQueue,
}

impl std::fmt::Debug for PyPhysics2D {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Physics2D")
            .field("body_count", &self.body_count)
            .finish_non_exhaustive()
    }
}

impl PyPhysics2D {
    /// Snapshots 2D physics facts for the frame.
    pub(crate) fn snapshot(
        world: &PhysicsWorld2D,
        scene: &SceneWorld,
        queue: PhysicsQueue,
    ) -> Self {
        let mut grounded = HashSet::new();
        for (entity, _) in
            &mut scene.query::<(automata_scene::Entity, &automata_physics::RigidBody)>()
        {
            // A character its script just sent upwards (a jump) has left
            // the ground, even before the next physics step moves it.
            let asked = scene
                .get::<&automata_physics::CharacterVelocity>(entity)
                .ok();
            if automata_physics::standing(world.grounded(entity), asked.as_deref()) {
                grounded.insert(entity.to_bits().get());
            }
        }
        let feel = ZoneFeel::of_characters(scene, |e| {
            (world.zone_force(e), world.launch(e), world.ground_of(e))
        });
        Self {
            body_count: world.body_count(),
            grounded: Rc::new(grounded),
            feel: Rc::new(feel),
            queue,
        }
    }
}

#[pymethods]
impl PyPhysics2D {
    /// Apply an impulse to a 2D dynamic body.
    fn apply_impulse(&mut self, entity: &Bound<'_, PyAny>, impulse: (f32, f32)) -> PyResult<()> {
        let entity = entity_id(entity)?;
        self.queue.borrow_mut().ops.push(PhysicsOp::Impulse2D {
            entity,
            impulse: Vec3::new(impulse.0, impulse.1, 0.0),
        });
        Ok(())
    }

    /// Whether the entity's 2D character controller was grounded last step.
    fn grounded(&self, entity: &Bound<'_, PyAny>) -> PyResult<bool> {
        let entity = entity_id(entity)?;
        Ok(self.grounded.contains(&entity.to_bits().get()))
    }

    /// The push (m/s², `z` = 0) 2D Force Zones give a character now.
    fn zone_force(&self, entity: &Bound<'_, PyAny>) -> PyResult<(f32, f32, f32)> {
        Ok(ZoneFeel::find(&self.feel, entity)?.map_or((0.0, 0.0, 0.0), |f| f.push.into()))
    }

    /// The take-off velocity a 2D jump pad gave a character this frame.
    fn launch(&self, entity: &Bound<'_, PyAny>) -> PyResult<Option<(f32, f32, f32)>> {
        Ok(ZoneFeel::find(&self.feel, entity)?.and_then(|f| f.launch.map(Into::into)))
    }

    /// The id of what a 2D character stands on, or `None`.
    fn ground(&self, entity: &Bound<'_, PyAny>) -> PyResult<Option<u64>> {
        Ok(ZoneFeel::find(&self.feel, entity)?.and_then(|f| f.ground))
    }

    /// Number of bodies in the 2D world.
    fn body_count(&self) -> usize {
        self.body_count
    }
}

/// Runs the cross-platform physics determinism check for `steps` fixed
/// steps and returns its fingerprint as 16 hex digits. Every platform the
/// engine runs on prints the same (CI compares them).
#[pyfunction]
#[pyo3(signature = (steps = automata_physics::determinism::DEFAULT_STEPS))]
pub fn determinism_check(steps: u32) -> String {
    automata_physics::hash_hex(automata_physics::determinism::run(steps).hash)
}
