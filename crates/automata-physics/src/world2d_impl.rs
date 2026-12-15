//! 2D physics world implementation (`Rapier2D`).
//!
//! Positions use X/Y; rotation is the angle around Z. Everything else
//! mirrors the 3D world.

use crate::det::{Map, Set};

use automata_scene::{Entity, SceneWorld, Transform};
use glam::{Quat, Vec3};
use r2::control::{CharacterAutostep, CharacterLength, KinematicCharacterController};
use r2::dynamics::{
    CCDSolver, ImpulseJointSet, IntegrationParameters, IslandManager, MultibodyJointSet,
    RigidBodyBuilder, RigidBodySet, RigidBodyType,
};
use r2::geometry::{
    BroadPhaseBvh, ColliderBuilder, ColliderHandle, ColliderSet, CollisionEvent, NarrowPhase,
};
use r2::math::{Pose, Vector};
use r2::pipeline::ActiveEvents;
use r2::pipeline::{ChannelEventCollector, PhysicsPipeline, QueryFilter, QueryFilterFlags};
use rapier2d as r2;
// The name the shared snapshot queries know Rapier by.
use rapier2d as rp;
use tracing::trace;

// The same query code serves the 2D and the 3D world, each with its Rapier.
#[allow(clippy::duplicate_mod)]
#[path = "snapshot.rs"]
mod snapshot;
use snapshot::SnapshotCollider;

#[path = "motion2d.rs"]
mod motion;

#[path = "zones2d.rs"]
mod zone_world;

#[path = "vehicle2d.rs"]
mod cars;

#[path = "state2d.rs"]
mod state;

#[path = "hits2d.rs"]
mod hits;

#[path = "projectiles2d.rs"]
mod projectiles;
pub use state::PhysicsState2D;

use crate::components::{
    BodyType, CharacterController, CharacterVelocity, Collider2D, RigidBody, Shape2D,
};
use crate::events::{ContactForce, PhysicsEvent};
use crate::layers::{groups2d, CollisionLayers};
use crate::world::{
    entity_to_user_data, user_data_to_entity, CharacterMove, PhysicsTick, QueryShape2D, RayFilter,
    RayHit,
};

#[path = "joints2d.rs"]
mod joints;

/// A transform's place in the 2D world: X/Y and the turn about Z.
fn pose_2d(t: &Transform) -> Pose {
    let angle = t.rotation.to_euler(glam::EulerRot::XYZ).2;
    Pose::new(Vector::new(t.position.x, t.position.y), angle)
}

/// The engine shape for a [`Shape2D`]. Concave polygons become a compound
/// of convex parts; a shape that can't collide as given (see
/// [`Shape2D::problem`]) becomes a small circle.
fn shared_shape(shape: &Shape2D) -> r2::geometry::SharedShape {
    use r2::geometry::SharedShape;
    let v = |p: glam::Vec2| Vector::new(p.x, p.y);
    let fallback = || SharedShape::ball(0.05);
    match shape {
        Shape2D::Ball { radius } => SharedShape::ball(*radius),
        Shape2D::Cuboid { extents } => SharedShape::cuboid(extents.x / 2.0, extents.y / 2.0),
        Shape2D::Capsule {
            half_height,
            radius,
        } => SharedShape::capsule_y(*half_height, *radius),
        Shape2D::Polygon { points } => {
            if points.len() > crate::shapes2d::MAX_POINTS {
                return fallback();
            }
            let mut parts: Vec<SharedShape> = crate::shapes2d::convex_parts(points)
                .into_iter()
                .filter_map(|part| SharedShape::convex_polyline(part.into_iter().map(v).collect()))
                .collect();
            match parts.len() {
                0 => fallback(),
                1 => parts.remove(0),
                _ => {
                    SharedShape::compound(parts.into_iter().map(|p| (Pose::IDENTITY, p)).collect())
                }
            }
        }
        Shape2D::Segment { a, b } => {
            if a.distance_squared(*b) <= 1e-12 {
                fallback()
            } else {
                SharedShape::segment(v(*a), v(*b))
            }
        }
        Shape2D::Polyline { points, closed } => {
            if points.len() < 2 || points.len() > crate::shapes2d::MAX_POINTS {
                return fallback();
            }
            SharedShape::polyline(
                points.iter().copied().map(v).collect(),
                polyline_indices(points.len(), *closed),
            )
        }
    }
}

/// Index pairs joining `n` points in order, and back to the first when
/// `closed`.
fn polyline_indices(n: usize, closed: bool) -> Option<Vec<[u32; 2]>> {
    let n = u32::try_from(n).ok()?;
    let mut indices: Vec<[u32; 2]> = (0..n.saturating_sub(1)).map(|i| [i, i + 1]).collect();
    if closed && n > 2 {
        indices.push([n - 1, 0]);
    }
    Some(indices)
}

/// What a tilemap's colliders depend on: its solid cells, size and
/// transform.
fn tilemap_key(map: &automata_scene::Tilemap, t: &Transform) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    map.shape_key().hash(&mut h);
    for v in [t.position.x, t.position.y, t.scale.x, t.scale.y] {
        v.to_bits().hash(&mut h);
    }
    t.rotation.z.to_bits().hash(&mut h);
    h.finish()
}

/// The 2D physics world. Owns the Rapier sets; you own the ECS scene.
pub struct PhysicsWorld2D {
    gravity: Vec3,
    pipeline: PhysicsPipeline,
    islands: IslandManager,
    broad_phase: BroadPhaseBvh,
    narrow_phase: NarrowPhase,
    bodies: RigidBodySet,
    colliders: ColliderSet,
    impulse_joints: ImpulseJointSet,
    multibody_joints: MultibodyJointSet,
    ccd: CCDSolver,
    soft_bodies: r2::dynamics::SoftBodySet,
    body_entities: Map<r2::dynamics::RigidBodyHandle, Entity>,
    entity_bodies: Map<Entity, r2::dynamics::RigidBodyHandle>,
    entity_colliders: Map<Entity, ColliderHandle>,
    /// Each collider's `enabled` as last seen, to switch the physics
    /// collider when a script changes it (and only then: a ragdoll turns
    /// its owner's collider off without touching the component).
    collider_switches: Map<Entity, bool>,
    /// The scale each collider was last built at, to resize it when its
    /// entity's scale changes.
    collider_scales: Map<Entity, glam::Vec2>,
    controllers: Map<Entity, KinematicCharacterController>,
    /// Bodies made kinematic for a [`crate::Remote`] marker, to give their
    /// own type back when it goes.
    remote: Set<Entity>,
    grounded: Map<Entity, bool>,
    last_dt: f32,
    /// Every entity's [`crate::Joint`] as built (see `joints2d.rs`).
    joints: Map<Entity, joints::JointSlot>,
    /// The fixed body joints to the world hang from.
    ground: Option<r2::dynamics::RigidBodyHandle>,
    /// Joints already warned about (no body, no such partner).
    joint_warned: Set<Entity>,
    /// Colliders without a rigid body (fixed in place) and the transform
    /// they were placed at.
    statics: Map<Entity, Transform>,
    /// Solid tilemaps and what their colliders were built from (see
    /// [`tilemap_key`]).
    tilemaps: Map<Entity, u64>,
    /// The scene's collision layers (from its Physics Settings).
    layers: CollisionLayers,
    /// One-way colliders and their solid side, in local axes (H1c).
    one_way: Map<ColliderHandle, Vector>,
    /// The colliders of one-way tilemap cells.
    tile_one_way: Set<ColliderHandle>,
    /// Entities dropping through one-way colliders, and the seconds left.
    drops: Map<Entity, f32>,
    /// Bodies with a max speed (m/s).
    max_speeds: Map<r2::dynamics::RigidBodyHandle, f32>,
    /// Force Zones, surface speeds and what characters stand on (H2a).
    zones: zone_world::ZoneState,
    /// Entities hidden from queries (`automata_scene::Hidden`, and what's
    /// under it), as of the last sync.
    hidden: std::collections::HashSet<Entity>,
    /// Top-down cars (H2b).
    cars: Map<Entity, cars::CarSlot>,
    /// Steps taken (H3a: the step order scripts' changes land in).
    steps: u64,
    /// The hits hit volumes made this frame (L1a).
    frame_hits: Vec<crate::hit_volume::HitEvent>,
    /// The contacts shots made this frame (L1c).
    frame_shots: Vec<crate::projectile::ProjectileHit>,
}

impl std::fmt::Debug for PhysicsWorld2D {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhysicsWorld2D")
            .field("bodies", &self.entity_bodies.len())
            .field("colliders", &self.entity_colliders.len())
            .field("controllers", &self.controllers.len())
            .finish_non_exhaustive()
    }
}

impl Default for PhysicsWorld2D {
    fn default() -> Self {
        Self::new()
    }
}

impl PhysicsWorld2D {
    /// An empty 2D world with Earth-like gravity along -Y (`-9.81` m/s²).
    #[must_use]
    pub fn new() -> Self {
        Self::with_gravity(Vec3::new(0.0, -9.81, 0.0))
    }

    /// An empty 2D world with the given gravity (X/Y are used).
    #[must_use]
    pub fn with_gravity(gravity: Vec3) -> Self {
        Self {
            gravity,
            pipeline: PhysicsPipeline::new(),
            islands: IslandManager::new(),
            broad_phase: BroadPhaseBvh::new(),
            narrow_phase: NarrowPhase::new(),
            bodies: RigidBodySet::new(),
            colliders: ColliderSet::new(),
            impulse_joints: ImpulseJointSet::new(),
            multibody_joints: MultibodyJointSet::new(),
            ccd: CCDSolver::new(),
            soft_bodies: r2::dynamics::SoftBodySet::new(),
            body_entities: Map::new(),
            entity_bodies: Map::new(),
            entity_colliders: Map::new(),
            collider_switches: Map::new(),
            collider_scales: Map::new(),
            controllers: Map::new(),
            remote: Set::new(),
            grounded: Map::new(),
            last_dt: 1.0 / 60.0,
            joints: Map::new(),
            ground: None,
            joint_warned: Set::new(),
            statics: Map::new(),
            tilemaps: Map::new(),
            layers: CollisionLayers::default(),
            one_way: Map::new(),
            tile_one_way: Set::new(),
            drops: Map::new(),
            max_speeds: Map::new(),
            hidden: std::collections::HashSet::new(),
            zones: zone_world::ZoneState::default(),
            cars: Map::new(),
            steps: 0,
            frame_hits: Vec::new(),
            frame_shots: Vec::new(),
        }
    }

    /// The scene's collision layers as of the last sync.
    #[must_use]
    pub fn layers(&self) -> &CollisionLayers {
        &self.layers
    }

    /// Puts every collider in the groups of its layer and `collides_with`
    /// (in the scene's current table), so a changed layer, table or list
    /// takes effect at once.
    fn sync_layers(&mut self, scene: &SceneWorld) {
        self.layers = crate::PhysicsSettings::find(scene)
            .map_or_else(CollisionLayers::default, |s| s.collision_layers());
        let set = |colliders: &mut ColliderSet, handle: ColliderHandle, bits: (u32, u32)| {
            let groups = groups2d(bits);
            if colliders
                .get(handle)
                .is_some_and(|c| c.collision_groups() != groups)
            {
                if let Some(c) = colliders.get_mut(handle) {
                    c.set_collision_groups(groups);
                }
            }
        };
        for (entity, collider) in &mut scene.query::<(Entity, &Collider2D)>() {
            if let Some(&handle) = self.entity_colliders.get(&entity) {
                set(
                    &mut self.colliders,
                    handle,
                    collider.layer_bits(&self.layers),
                );
            }
        }
        for (entity, map) in &mut scene.query::<(Entity, &automata_scene::Tilemap)>() {
            if !self.tilemaps.contains_key(&entity) {
                continue;
            }
            let Some(body) = self
                .entity_bodies
                .get(&entity)
                .and_then(|h| self.bodies.get(*h))
            else {
                continue;
            };
            let bits = self.layers.bits(&map.collision_layer, None::<&[&str]>);
            for &handle in body.colliders() {
                set(&mut self.colliders, handle, bits);
            }
        }
    }

    /// The current gravity vector.
    #[must_use]
    pub fn gravity(&self) -> Vec3 {
        self.gravity
    }

    /// Change the gravity for subsequent steps.
    pub fn set_gravity(&mut self, gravity: Vec3) {
        self.gravity = gravity;
    }

    /// Number of rigid bodies currently tracked.
    #[must_use]
    pub fn body_count(&self) -> usize {
        self.entity_bodies.len()
    }

    /// Number of colliders currently tracked.
    #[must_use]
    pub fn collider_count(&self) -> usize {
        self.entity_colliders.len()
    }

    fn entity_for_collider(&self, handle: ColliderHandle) -> Option<Entity> {
        let collider = self.colliders.get(handle)?;
        user_data_to_entity(collider.user_data)
    }

    /// Synchronise the Rapier world with the ECS scene: spawn bodies for new
    /// [`RigidBody`] entities, update kinematic targets, remove despawned
    /// entities. Called each fixed tick before [`step`](Self::step).
    pub fn sync_from_scene(&mut self, scene: &mut SceneWorld) {
        self.hidden = automata_scene::hidden_entities(scene);
        self.sync_statics(scene);
        self.sync_tilemaps(scene);
        self.spawn_missing(scene);
        self.update_existing(scene);
        self.despawn_removed(scene);
        self.sync_joints(scene);
        self.sync_layers(scene);
        self.sync_motion(scene);
        self.sync_vehicles(scene);
    }

    fn spawn_missing(&mut self, scene: &mut SceneWorld) {
        let mut to_spawn = Vec::new();
        let mut bodies_query = scene.query::<(hecs::Entity, &RigidBody, Option<&Transform>)>();
        for (entity, body, transform) in &mut bodies_query {
            // 2D world only owns entities that carry a 2D collider; 3D
            // entities (Collider3D or no collider) belong to the 3D world.
            if !body.enabled
                || self.entity_bodies.contains_key(&entity)
                || scene.get::<&Collider2D>(entity).is_err()
            {
                continue;
            }
            let collider = scene.get::<&Collider2D>(entity).ok().map(|c| (*c).clone());
            let mut body = body.clone();
            if scene.get::<&crate::Remote>(entity).is_ok() {
                body.body_type = BodyType::KinematicPosition;
                self.remote.insert(entity);
            }
            to_spawn.push((entity, body, transform.copied(), collider));
        }

        for (entity, body, transform, collider) in to_spawn {
            let mut builder = match body.body_type {
                BodyType::Dynamic => RigidBodyBuilder::dynamic(),
                BodyType::Static => RigidBodyBuilder::fixed(),
                BodyType::KinematicVelocity => RigidBodyBuilder::kinematic_velocity_based(),
                BodyType::KinematicPosition => RigidBodyBuilder::kinematic_position_based(),
            }
            .gravity_scale(body.gravity_scale)
            .linear_damping(body.linear_damping)
            .angular_damping(body.angular_damping)
            .locked_axes(motion::locked_axes(&body))
            .ccd_enabled(body.fast);

            if let Some(t) = transform {
                let angle = t.rotation.to_euler(glam::EulerRot::XYZ).2;
                builder = builder
                    .translation(Vector::new(t.position.x, t.position.y))
                    .rotation(angle);
            }

            let handle = self.bodies.insert(builder.build());
            self.entity_bodies.insert(entity, handle);
            self.body_entities.insert(handle, entity);
            if body.max_speed > 0.0 {
                self.max_speeds.insert(handle, body.max_speed);
            }
            trace!(?entity, "physics: spawned 2D body");

            if let Some(c) = collider {
                let scale = transform.map_or(glam::Vec2::ONE, |t| t.scale.truncate());
                self.attach_collider(entity, handle, &c, scale);
            }
        }
    }

    fn attach_collider(
        &mut self,
        entity: Entity,
        body: r2::dynamics::RigidBodyHandle,
        collider: &Collider2D,
        scale: glam::Vec2,
    ) {
        if let Some(problem) = collider.shape.problem() {
            tracing::warn!(?entity, "physics: {problem}; it collides as a small circle");
        }
        self.collider_scales.insert(entity, scale);
        let offset = glam::Vec2::new(collider.offset[0], collider.offset[1]) * scale;
        let mut builder = ColliderBuilder::new(shared_shape(&collider.shape.scaled(scale)))
            .density(collider.density)
            .friction(collider.friction)
            .restitution(collider.restitution)
            .sensor(collider.sensor)
            .translation(Vector::new(offset.x, offset.y))
            .active_events(ActiveEvents::COLLISION_EVENTS)
            .collision_groups(groups2d(collider.layer_bits(&self.layers)))
            .user_data(entity_to_user_data(entity));

        if !collider.enabled {
            builder = builder.enabled(false);
        }
        let handle = self
            .colliders
            .insert_with_parent(builder.build(), body, &mut self.bodies);
        self.entity_colliders.insert(entity, handle);
    }

    /// Resizes colliders whose entity's scale changed since they were
    /// built (a script or a clip growing it).
    fn rescale_colliders(&mut self, scene: &SceneWorld) {
        let mut changed = Vec::new();
        for (entity, collider, t) in &mut scene.query::<(hecs::Entity, &Collider2D, &Transform)>() {
            let scale = t.scale.truncate();
            if self
                .collider_scales
                .get(&entity)
                .is_some_and(|last| *last != scale)
            {
                changed.push((entity, collider.clone(), scale));
            }
        }
        for (entity, collider, scale) in changed {
            self.collider_scales.insert(entity, scale);
            if let Some(c) = self
                .entity_colliders
                .get(&entity)
                .and_then(|h| self.colliders.get_mut(*h))
            {
                c.set_shape(shared_shape(&collider.shape.scaled(scale)));
                let o = glam::Vec2::new(collider.offset[0], collider.offset[1]) * scale;
                c.set_translation_wrt_parent(Vector::new(o.x, o.y));
            }
        }
    }

    fn update_existing(&mut self, scene: &mut SceneWorld) {
        self.rescale_colliders(scene);
        // Colliders a script switched on or off (a door that opens, a foe
        // that fell and is no longer in the way).
        for (entity, collider) in &mut scene.query::<(hecs::Entity, &Collider2D)>() {
            let on = collider.enabled;
            if self.collider_switches.insert(entity, on) == Some(!on) {
                if let Some(c) = self
                    .entity_colliders
                    .get(&entity)
                    .and_then(|h| self.colliders.get_mut(*h))
                {
                    c.set_enabled(on);
                }
            }
        }
        let mut updates = Vec::new();
        self.max_speeds.clear();
        let mut bodies_query = scene.query::<(hecs::Entity, &RigidBody, Option<&Transform>)>();
        for (entity, body, transform) in &mut bodies_query {
            if !body.enabled {
                continue;
            }
            let Some(&handle) = self.entity_bodies.get(&entity) else {
                continue;
            };
            if body.max_speed > 0.0 {
                self.max_speeds.insert(handle, body.max_speed);
            }
            let mut body = body.clone();
            let remote = scene.get::<&crate::Remote>(entity).is_ok();
            // `Some(type)` when the body's type has to change.
            let switch = if remote {
                body.body_type = BodyType::KinematicPosition;
                self.remote.insert(entity).then_some(body.body_type)
            } else if self.remote.swap_remove(&entity) {
                Some(body.body_type)
            } else {
                None
            };
            updates.push((body, transform.copied(), handle, switch));
        }

        for (body, transform, handle, switch) in updates {
            let Some(rb) = self.bodies.get_mut(handle) else {
                continue;
            };
            if let Some(kind) = switch {
                rb.set_body_type(rapier_type(kind), true);
            }
            rb.set_gravity_scale(body.gravity_scale, true);
            rb.set_linear_damping(body.linear_damping);
            rb.set_angular_damping(body.angular_damping);
            let axes = motion::locked_axes(&body);
            if rb.locked_axes() != axes {
                rb.set_locked_axes(axes, true);
            }
            if rb.is_ccd_enabled() != body.fast {
                rb.enable_ccd(body.fast);
            }
            if let (BodyType::KinematicPosition, Some(t)) = (body.body_type, transform) {
                let angle = t.rotation.to_euler(glam::EulerRot::XYZ).2;
                rb.set_next_kinematic_translation(Vector::new(t.position.x, t.position.y));
                rb.set_next_kinematic_rotation(r2::math::Rotation::new(angle));
            }
        }
    }

    fn despawn_removed(&mut self, scene: &mut SceneWorld) {
        let mut to_remove = Vec::new();
        for entity in self.entity_bodies.keys() {
            if self.statics.contains_key(entity) || self.tilemaps.contains_key(entity) {
                continue;
            }
            if scene.get::<&RigidBody>(*entity).is_err() {
                to_remove.push(*entity);
            }
        }
        for entity in to_remove {
            self.remove_entity(entity);
        }
    }

    /// Colliders without a rigid body: fixed bodies that follow their
    /// transform when it's moved.
    fn sync_statics(&mut self, scene: &mut SceneWorld) {
        let mut wanted = Vec::new();
        for (entity, collider, transform) in &mut scene
            .query::<hecs::Without<(hecs::Entity, &Collider2D, Option<&Transform>), &RigidBody>>()
        {
            wanted.push((
                entity,
                collider.clone(),
                transform.copied().unwrap_or_default(),
            ));
        }
        let gone: Vec<Entity> = self
            .statics
            .keys()
            .filter(|e| !wanted.iter().any(|(w, _, _)| w == *e))
            .copied()
            .collect();
        for entity in gone {
            self.statics.swap_remove(&entity);
            self.remove_entity(entity);
        }
        for (entity, collider, t) in wanted {
            match self.statics.get(&entity) {
                Some(last) if last.position == t.position && last.rotation == t.rotation => {}
                Some(_) => {
                    if let Some(rb) = self
                        .entity_bodies
                        .get(&entity)
                        .and_then(|h| self.bodies.get_mut(*h))
                    {
                        rb.set_position(pose_2d(&t), true);
                    }
                    self.statics.insert(entity, t);
                }
                None => {
                    let handle = self
                        .bodies
                        .insert(RigidBodyBuilder::fixed().pose(pose_2d(&t)).build());
                    self.entity_bodies.insert(entity, handle);
                    self.body_entities.insert(handle, entity);
                    self.attach_collider(entity, handle, &collider, t.scale.truncate());
                    self.statics.insert(entity, t);
                    trace!(?entity, "physics: spawned static 2D collider");
                }
            }
        }
    }

    /// Solid tilemaps: one fixed body each, a closed outline collider per
    /// shape of solid cells and a box per run of one-way cells; rebuilt
    /// whenever the cells, size or transform change.
    fn sync_tilemaps(&mut self, scene: &mut SceneWorld) {
        let mut wanted = Vec::new();
        for (entity, map, transform) in
            &mut scene.query::<(hecs::Entity, &automata_scene::Tilemap, Option<&Transform>)>()
        {
            if map.collide {
                let t = transform.copied().unwrap_or_default();
                wanted.push((entity, tilemap_key(map, &t), t));
            }
        }
        let stale: Vec<Entity> = self
            .tilemaps
            .iter()
            .filter(|(e, key)| !wanted.iter().any(|(w, k, _)| w == *e && k == *key))
            .map(|(e, _)| *e)
            .collect();
        for entity in stale {
            self.tilemaps.swap_remove(&entity);
            self.remove_entity(entity);
        }
        for (entity, key, t) in wanted {
            if self.tilemaps.contains_key(&entity) {
                continue;
            }
            let Ok(map) = scene.get::<&automata_scene::Tilemap>(entity) else {
                continue;
            };
            let outlines = crate::shapes2d::grid_outlines(map.width, map.height, |x, y| {
                let c = map.get(i64::from(x), i64::from(y));
                c != 0 && !map.is_one_way(c)
            });
            let boxes: Vec<[u32; 4]> = map.one_way_boxes();
            let size = map.tile_size;
            drop(map);
            let handle = self
                .bodies
                .insert(RigidBodyBuilder::fixed().pose(pose_2d(&t)).build());
            self.entity_bodies.insert(entity, handle);
            self.body_entities.insert(handle, entity);
            let scale = t.scale.truncate().abs() * size;
            // Solid cells: one closed outline per shape (and hole), so
            // nothing catches on the seams between cells.
            for outline in outlines {
                let points: Vec<Vector> = outline
                    .iter()
                    .map(|p| {
                        let q = p.as_vec2() * scale;
                        Vector::new(q.x, q.y)
                    })
                    .collect();
                let indices = polyline_indices(points.len(), true);
                let collider = ColliderBuilder::polyline(points, indices)
                    .active_events(ActiveEvents::COLLISION_EVENTS)
                    .user_data(entity_to_user_data(entity))
                    .build();
                let c = self
                    .colliders
                    .insert_with_parent(collider, handle, &mut self.bodies);
                self.entity_colliders.entry(entity).or_insert(c);
            }
            // One-way cells: a box per run, solid from above.
            for [x0, y0, x1, y1] in boxes {
                #[allow(clippy::cast_precision_loss)] // ≤ 1024 cells
                let (lo, hi) = (
                    glam::Vec2::new(x0 as f32, y0 as f32) * scale,
                    glam::Vec2::new(x1 as f32, y1 as f32) * scale,
                );
                let (half, centre) = ((hi - lo) * 0.5, (hi + lo) * 0.5);
                let collider = ColliderBuilder::cuboid(half.x, half.y)
                    .translation(Vector::new(centre.x, centre.y))
                    .active_events(ActiveEvents::COLLISION_EVENTS)
                    .user_data(entity_to_user_data(entity))
                    .build();
                let c = self
                    .colliders
                    .insert_with_parent(collider, handle, &mut self.bodies);
                self.tile_one_way.insert(c);
                self.entity_colliders.entry(entity).or_insert(c);
            }
            self.tilemaps.insert(entity, key);
            trace!(?entity, "physics: built a 2D tilemap's colliders");
        }
    }

    fn remove_entity(&mut self, entity: Entity) {
        if let Some(body) = self.entity_bodies.swap_remove(&entity) {
            self.body_entities.swap_remove(&body);
            self.bodies.remove(
                body,
                &mut self.islands,
                &mut self.colliders,
                &mut self.impulse_joints,
                &mut self.multibody_joints,
                &mut self.soft_bodies,
                true,
            );
        }
        self.entity_colliders.swap_remove(&entity);
        self.collider_switches.swap_remove(&entity);
        self.collider_scales.swap_remove(&entity);
        self.controllers.swap_remove(&entity);
        self.grounded.swap_remove(&entity);
        self.zones.forget(entity);
        self.cars.swap_remove(&entity);
        trace!(?entity, "physics: removed 2D body");
    }

    /// Move all character controllers by their [`CharacterVelocity`] * `dt`,
    /// resolving collisions. Call after [`sync_from_scene`](Self::sync_from_scene)
    /// and before [`step`](Self::step).
    pub fn move_characters(&mut self, scene: &mut SceneWorld, dt: f32) {
        let mut configs = Vec::new();
        for (entity, config) in &mut scene.query::<(hecs::Entity, &CharacterController)>() {
            configs.push((entity, config.clone()));
        }
        for (entity, config) in configs {
            self.controllers
                .entry(entity)
                .or_insert_with(|| controller_from_config(&config));
        }

        // Character Motors decide the velocity of the characters that have
        // one, from what their scripts asked.
        let launches = self.take_motor_launches();
        crate::motor::drive_motors(
            scene,
            dt,
            |e| {
                self.controllers.contains_key(&e)
                    && self.entity_bodies.contains_key(&e)
                    && !self.remote.contains(&e)
            },
            |e| crate::motor::MotorContact {
                grounded: self.grounded.get(&e).copied().unwrap_or(false),
                push: self.zone_force(e),
                launch: launches.get(&e).copied(),
                two_d: true,
            },
        );

        let mut moves = Vec::new();
        for (entity, velocity) in &mut scene.query::<(hecs::Entity, &CharacterVelocity)>() {
            if self.controllers.contains_key(&entity) && !self.remote.contains(&entity) {
                moves.push((entity, velocity.velocity));
            }
        }
        for (entity, velocity) in moves {
            let desired = velocity * dt;
            let mv = self.move_character(scene, entity, desired);
            self.grounded.insert(entity, mv.grounded);
        }
    }

    /// Move a character controller entity by `desired` displacement,
    /// resolving collisions. Returns the actual displacement applied.
    pub fn move_character(
        &mut self,
        scene: &mut SceneWorld,
        entity: Entity,
        desired: Vec3,
    ) -> CharacterMove {
        let Some(controller) = self.controllers.get(&entity).copied() else {
            return CharacterMove::default();
        };
        let Some(&body_handle) = self.entity_bodies.get(&entity) else {
            return CharacterMove::default();
        };
        let Some(&collider_handle) = self.entity_colliders.get(&entity) else {
            return CharacterMove::default();
        };
        let Some(collider) = self.colliders.get(collider_handle) else {
            return CharacterMove::default();
        };
        let character_shape = collider.shared_shape().clone();
        let mut character_pos = *collider.position();
        // It walks through what its layer passes through.
        let groups = collider.collision_groups();
        // The entity's Transform leads: a script that teleported the
        // character (respawning it) moves its body there first.
        let body_at = self
            .bodies
            .get(body_handle)
            .map_or(Vector::ZERO, r2::dynamics::RigidBody::translation);
        let mut start = body_at;
        if let Ok(t) = scene.get::<&Transform>(entity) {
            let at = Vector::new(t.position.x, t.position.y);
            if (at - body_at).length() > 1e-4 {
                character_pos.translation += at - body_at;
                start = at;
            }
        }

        // And through one-way colliders it isn't above.
        let skipped = self.one_way_skipped(entity, collider_handle, &character_pos);
        let skip = |h: ColliderHandle, _: &r2::geometry::Collider| !skipped.contains(&h);
        // The query sees no bodies: given them, Rapier's controller adds a
        // kinematic body's velocity to a character touching it (a step
        // late, only while it moves). Carrying is done after the step
        // instead (see `zones2d.rs`); the filter here needs only colliders.
        let no_bodies = r2::dynamics::RigidBodySet::new();
        let query = self.broad_phase.as_query_pipeline(
            self.narrow_phase.query_dispatcher(),
            &no_bodies,
            &self.colliders,
            // Characters walk through sensors (triggers, Force Zones).
            QueryFilter::default()
                .exclude_rigid_body(body_handle)
                .exclude_sensors()
                .groups(groups)
                .predicate(&skip),
        );
        let mut collisions = Vec::new();
        // Standing (grounded, not jumping), it steps up, walks level and
        // comes back down onto the ground: see `press_onto_ground`.
        let was_grounded = self.grounded.get(&entity).copied().unwrap_or(false);
        let dt = self.last_dt;
        let shape = &*character_shape;
        let mut push = |collision| collisions.push(collision);
        let desired = Vector::new(desired.x, desired.y);
        let movement = if was_grounded && desired.y <= 0.0 {
            move_standing(
                &controller,
                dt,
                &query,
                shape,
                character_pos,
                desired,
                &mut push,
            )
        } else {
            controller.move_shape(dt, &query, shape, &character_pos, desired, &mut push)
        };

        let actual = Vec3::new(movement.translation.x, movement.translation.y, 0.0);
        // What it stands on now, to carry it if that moves.
        let standing_at = Pose::from_parts(
            character_pos.translation + movement.translation,
            character_pos.rotation,
        );
        self.record_ground(
            entity,
            body_handle,
            &*character_shape,
            &standing_at,
            controller.up,
            &skipped,
        );

        if let Ok(mut transform) = scene.get::<&mut Transform>(entity) {
            transform.position += actual;
        }
        if let Some(body) = self.bodies.get_mut(body_handle) {
            // Teleport immediately: `set_next_kinematic_translation` only
            // affects KinematicPositionBased bodies, but characters may be
            // KinematicVelocityBased — those must follow the resolved move
            // too, or the collider stays behind while the scene transform
            // walks on.
            body.set_translation(Vector::new(start.x + actual.x, start.y + actual.y), false);
        }

        CharacterMove {
            translation: actual,
            grounded: movement.grounded,
            sliding: movement.is_sliding_down_slope,
            collisions: collisions
                .iter()
                .filter_map(|c| self.entity_for_collider(c.handle))
                .collect(),
        }
    }

    /// Step the simulation by `dt` seconds and write transforms back.
    pub fn step(&mut self, scene: &mut SceneWorld, dt: f32) -> PhysicsTick {
        self.last_dt = dt;
        let params = IntegrationParameters {
            dt,
            ..IntegrationParameters::default()
        };

        let (collision_send, collision_recv) = std::sync::mpsc::channel();
        let (force_send, force_recv) = std::sync::mpsc::channel();
        let (tear_send, _tear_recv) = std::sync::mpsc::channel();
        let events = ChannelEventCollector::new(collision_send, force_send, tear_send);
        self.limit_speeds();
        let dropping = self.dropping_colliders();
        self.apply_zones(dt);
        self.drive_cars(dt);
        let carry = self.carry_starts();
        let hooks = motion::OneWayHooks {
            dirs: &self.one_way,
            dropping: &dropping,
            surfaces: &self.zones.surfaces,
        };

        self.pipeline.step(
            Vector::new(self.gravity.x, self.gravity.y),
            &params,
            &mut self.islands,
            &mut self.broad_phase,
            &mut self.narrow_phase,
            &mut self.bodies,
            &mut self.colliders,
            &mut self.impulse_joints,
            &mut self.multibody_joints,
            &mut self.soft_bodies,
            &mut self.ccd,
            &hooks,
            &events,
        );
        self.steps += 1;
        // `apply_force` lasts one step (Rapier keeps forces until reset).
        for (_, body) in self.bodies.iter_mut() {
            body.reset_forces(false);
        }
        self.limit_speeds();
        self.carry_characters(scene, carry, dt);
        self.tick_drops(dt);

        let mut tick = PhysicsTick::default();
        while let Ok(event) = collision_recv.try_recv() {
            let mapped = match event {
                CollisionEvent::Started(a, b, _) => {
                    match (self.entity_for_collider(a), self.entity_for_collider(b)) {
                        (Some(entity_a), Some(entity_b)) => {
                            Some(PhysicsEvent::CollisionStarted { entity_a, entity_b })
                        }
                        _ => None,
                    }
                }
                CollisionEvent::Stopped(a, b, _) => {
                    match (self.entity_for_collider(a), self.entity_for_collider(b)) {
                        (Some(entity_a), Some(entity_b)) => {
                            Some(PhysicsEvent::CollisionStopped { entity_a, entity_b })
                        }
                        _ => None,
                    }
                }
            };
            if let Some(mapped) = mapped {
                tick.collisions.push(mapped);
            }
        }
        while let Ok(event) = force_recv.try_recv() {
            if let (Some(entity_a), Some(entity_b)) = (
                self.entity_for_collider(event.collider1),
                self.entity_for_collider(event.collider2),
            ) {
                tick.contact_forces.push(ContactForce {
                    entity_a,
                    entity_b,
                    total_force: Vec3::new(event.total_force.x, event.total_force.y, 0.0),
                    max_force_magnitude: event.max_force_magnitude,
                });
            }
        }

        tick.broken_joints = self.update_joints(scene, dt);
        self.write_back_transforms(scene);
        tick.hits = self.sweep_hit_volumes(scene);
        tick.projectile_hits = self.step_projectiles(scene, dt);
        self.report_cars(scene);
        tick
    }

    fn write_back_transforms(&mut self, scene: &mut SceneWorld) {
        for (handle, entity) in &self.body_entities {
            let Some(body) = self.bodies.get(*handle) else {
                continue;
            };
            if !body.is_dynamic() {
                continue;
            }
            let pos = body.translation();
            let angle = body.rotation().angle();
            if let Ok(mut transform) = scene.get::<&mut Transform>(*entity) {
                transform.position = Vec3::new(pos.x, pos.y, transform.position.z);
                transform.rotation = Quat::from_rotation_z(angle);
            }
        }
    }

    /// Current linear velocity of an entity's body (zero if none).
    #[must_use]
    pub fn velocity(&self, entity: Entity) -> Vec3 {
        self.entity_bodies
            .get(&entity)
            .and_then(|h| self.bodies.get(*h))
            .map_or(Vec3::ZERO, |b| Vec3::new(b.linvel().x, b.linvel().y, 0.0))
    }

    /// Apply an impulse to a dynamic body's centre of mass.
    pub fn apply_impulse(&mut self, entity: Entity, impulse: Vec3) {
        if let Some(&handle) = self.entity_bodies.get(&entity) {
            if let Some(body) = self.bodies.get_mut(handle) {
                body.apply_impulse(Vector::new(impulse.x, impulse.y), true);
            }
        }
    }

    /// Apply a force to a dynamic body for the next step only.
    pub fn apply_force(&mut self, entity: Entity, force: Vec3) {
        if let Some(&handle) = self.entity_bodies.get(&entity) {
            if let Some(body) = self.bodies.get_mut(handle) {
                body.add_force(Vector::new(force.x, force.y), true);
            }
        }
    }

    /// Set a kinematic-velocity body's velocity.
    pub fn set_velocity(&mut self, entity: Entity, velocity: Vec3) {
        if let Some(&handle) = self.entity_bodies.get(&entity) {
            if let Some(body) = self.bodies.get_mut(handle) {
                // Locked axes stay still, even against a script.
                let velocity = motion::unlocked(body.locked_axes(), velocity);
                body.set_linvel(Vector::new(velocity.x, velocity.y), true);
            }
        }
    }

    /// True if the entity's character controller was grounded after the last
    /// [`move_characters`](Self::move_characters) call.
    #[must_use]
    pub fn grounded(&self, entity: Entity) -> bool {
        self.grounded.get(&entity).copied().unwrap_or(false)
    }

    /// Cast a ray and return the closest hit, if any.
    #[must_use]
    pub fn cast_ray(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_toi: f32,
        filter: &RayFilter,
    ) -> Option<RayHit> {
        let mut query_filter = QueryFilter::default();
        if filter.exclude_sensors {
            query_filter.flags |= QueryFilterFlags::EXCLUDE_SENSORS;
        }
        if let Some(names) = &filter.layers {
            query_filter =
                query_filter.groups(groups2d((u32::MAX, self.layers.query_bits(Some(names)))));
        }
        let predicate = |handle, _: &_| {
            let entity = self.entity_for_collider(handle);
            filter.exclude_entity != entity && !entity.is_some_and(|e| self.hidden.contains(&e))
        };
        query_filter = query_filter.predicate(&predicate);
        let query = self.broad_phase.as_query_pipeline(
            self.narrow_phase.query_dispatcher(),
            &self.bodies,
            &self.colliders,
            query_filter,
        );
        let ray = r2::geometry::Ray::new(
            Vector::new(origin.x, origin.y),
            Vector::new(direction.x, direction.y),
        );
        query
            .cast_ray_and_get_normal(&ray, max_toi, filter.solid)
            .and_then(|(handle, hit)| {
                let p = ray.point_at(hit.time_of_impact);
                Some(RayHit {
                    entity: self.entity_for_collider(handle)?,
                    point: Vec3::new(p.x, p.y, 0.0),
                    normal: Vec3::new(hit.normal.x, hit.normal.y, 0.0),
                    distance: hit.time_of_impact,
                })
            })
    }

    /// Every enabled collider's shape and world pose, for answering queries
    /// later without the world (see [`ColliderSnapshot2D`]).
    #[must_use]
    pub fn collider_snapshot(&self) -> ColliderSnapshot2D {
        let colliders = self
            .colliders
            .iter()
            .filter(|(_, c)| c.is_enabled())
            .filter_map(|(_, c)| {
                let entity = user_data_to_entity(c.user_data)?;
                if self.hidden.contains(&entity) {
                    return None;
                }
                Some(SnapshotCollider {
                    entity,
                    shape: c.shared_shape().clone(),
                    pose: *c.position(),
                    sensor: c.is_sensor(),
                    memberships: c.collision_groups().memberships.bits(),
                })
            })
            .collect();
        ColliderSnapshot2D {
            colliders,
            layers: self.layers.clone(),
            tree: std::sync::OnceLock::new(),
        }
    }

    /// Every collider's outline (at `z = 0`) and the points where colliders
    /// touch, for **Show Colliders** (see [`crate::debug`]).
    #[must_use]
    pub fn debug_lines(&self) -> crate::debug::DebugLines {
        let mut out = crate::debug::DebugLines::default();
        let mut pipeline = r2::pipeline::DebugRenderPipeline::new(
            r2::pipeline::DebugRenderStyle {
                subdivisions: 24,
                ..r2::pipeline::DebugRenderStyle::default()
            },
            r2::pipeline::DebugRenderMode::COLLIDER_SHAPES,
        );
        let mut backend = DebugBackend {
            bodies: &self.bodies,
            lines: &mut out.lines,
            last: None,
        };
        pipeline.render_colliders(&mut backend, &self.bodies, &self.colliders);
        // The contacts the solver acts on (as Rapier's own debug view finds
        // them): midway between the two surfaces.
        for pair in self.narrow_phase.contact_pairs() {
            let (Some(co1), Some(co2)) = (
                self.colliders.get(pair.collider1),
                self.colliders.get(pair.collider2),
            ) else {
                continue;
            };
            for manifold in pair.manifolds() {
                let pos1 = manifold
                    .subshape_pos1()
                    .map_or(*co1.position(), |p| co1.position() * p);
                let pos2 = manifold
                    .subshape_pos2()
                    .map_or(*co2.position(), |p| co2.position() * p);
                for contact in &manifold.data.solver_contacts {
                    let id = (contact.contact_id[0] & !r2::geometry::NEW_CONTACT_BIT) as usize;
                    if let Some(pt) = manifold.points.get(id) {
                        let p = pos1
                            .transform_point(pt.local_p1)
                            .midpoint(pos2.transform_point(pt.local_p2));
                        out.contacts.push(p.extend(0.0));
                    }
                }
            }
        }
        out
    }

    /// Shape-cast: sweep a shape from `origin` along `direction` and report
    /// the first impact.
    #[must_use]
    pub fn cast_shape(
        &self,
        shape: &Shape2D,
        origin: Vec3,
        direction: Vec3,
        max_toi: f32,
        filter: &RayFilter,
    ) -> Option<RayHit> {
        let mut query_filter = QueryFilter::default();
        if filter.exclude_sensors {
            query_filter.flags |= QueryFilterFlags::EXCLUDE_SENSORS;
        }
        if let Some(names) = &filter.layers {
            query_filter =
                query_filter.groups(groups2d((u32::MAX, self.layers.query_bits(Some(names)))));
        }
        let predicate = |handle, _: &_| {
            let entity = self.entity_for_collider(handle);
            filter.exclude_entity != entity && !entity.is_some_and(|e| self.hidden.contains(&e))
        };
        query_filter = query_filter.predicate(&predicate);
        let query = self.broad_phase.as_query_pipeline(
            self.narrow_phase.query_dispatcher(),
            &self.bodies,
            &self.colliders,
            query_filter,
        );
        let shape = shared_shape(shape);
        let pos = Pose::from_translation(Vector::new(origin.x, origin.y));
        let vel = Vector::new(direction.x, direction.y);
        query
            .cast_shape(
                &pos,
                vel,
                &*shape,
                r2::parry::query::ShapeCastOptions {
                    max_time_of_impact: max_toi,
                    target_distance: 0.0,
                    stop_at_penetration: false,
                    compute_impact_geometry_on_penetration: true,
                },
            )
            .and_then(|(handle, toi)| {
                Some(RayHit {
                    entity: self.entity_for_collider(handle)?,
                    point: Vec3::new(toi.witness1.x, toi.witness1.y, 0.0),
                    normal: Vec3::new(toi.normal1.x, toi.normal1.y, 0.0),
                    distance: toi.time_of_impact,
                })
            })
    }
}

/// Collects Rapier's collider outlines in **Show Colliders** colours.
struct DebugBackend<'a> {
    bodies: &'a RigidBodySet,
    lines: &'a mut Vec<crate::debug::DebugLine>,
    /// The last collider drawn and its colour.
    last: Option<(ColliderHandle, [f32; 4])>,
}

impl r2::pipeline::DebugRenderBackend for DebugBackend<'_> {
    fn filter_object(&self, object: r2::pipeline::DebugRenderObject<'_>) -> bool {
        matches!(object, r2::pipeline::DebugRenderObject::Collider(..))
    }

    fn draw_line(
        &mut self,
        object: r2::pipeline::DebugRenderObject<'_>,
        a: Vector,
        b: Vector,
        _color: r2::pipeline::DebugColor,
    ) {
        let r2::pipeline::DebugRenderObject::Collider(handle, co) = object else {
            return;
        };
        let color = match self.last {
            Some((h, c)) if h == handle => c,
            _ => {
                let body = co.parent().and_then(|p| self.bodies.get(p));
                let kind = match body.map(r2::dynamics::RigidBody::body_type) {
                    Some(RigidBodyType::Dynamic) => crate::debug::DebugBody::Dynamic,
                    Some(
                        RigidBodyType::KinematicPositionBased
                        | RigidBodyType::KinematicVelocityBased,
                    ) => crate::debug::DebugBody::Kinematic,
                    _ => crate::debug::DebugBody::Static,
                };
                let c = crate::debug::debug_color(
                    crate::debug::layer_index(co.collision_groups().memberships.bits()),
                    kind,
                    co.is_sensor(),
                    body.is_some_and(r2::dynamics::RigidBody::is_sleeping),
                );
                self.last = Some((handle, c));
                c
            }
        };
        self.lines.push(crate::debug::DebugLine {
            a: a.extend(0.0),
            b: b.extend(0.0),
            color,
        });
    }
}

/// The colliders of a [`PhysicsWorld2D`] frozen at one moment (the 2D twin
/// of [`crate::ColliderSnapshot`]): ray and shape casts, overlaps and point
/// tests answer at once, from any thread.
#[derive(Clone, Default)]
pub struct ColliderSnapshot2D {
    colliders: Vec<SnapshotCollider>,
    /// The scene's layers, to resolve [`RayFilter::layers`].
    layers: CollisionLayers,
    /// A bounding-volume tree over `colliders`, built by the first query
    /// once there are enough colliders for it to pay off.
    tree: std::sync::OnceLock<r2::parry::partitioning::Bvh>,
}

impl std::fmt::Debug for ColliderSnapshot2D {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ColliderSnapshot2D")
            .field("colliders", &self.colliders.len())
            .field("layers", &self.layers)
            .finish_non_exhaustive()
    }
}

impl ColliderSnapshot2D {
    /// How many colliders it holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.colliders.len()
    }

    /// Whether it holds no colliders.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.colliders.is_empty()
    }

    /// Which colliders a query with `filter` sees.
    fn seen(&self, filter: &RayFilter) -> snapshot::Seen {
        snapshot::Seen {
            mask: self.layers.query_bits(filter.layers.as_deref()),
            exclude: filter.exclude_entity,
            sensors: !filter.exclude_sensors,
        }
    }

    /// The closest hit along a ray in the XY plane (`direction` need not be
    /// normalized; Z is ignored).
    #[must_use]
    pub fn cast_ray(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
        filter: &RayFilter,
    ) -> Option<RayHit> {
        let d = direction.truncate();
        let len = d.length();
        if len <= f32::EPSILON || !len.is_finite() || !origin.is_finite() {
            return None;
        }
        let dir = d / len;
        let ray = r2::geometry::Ray::new(origin.truncate(), dir);
        let seen = self.seen(filter);
        let mut best: Option<RayHit> = None;
        for c in &self.colliders {
            if !seen.sees(c) {
                continue;
            }
            let limit = best.as_ref().map_or(max_distance, |b| b.distance);
            if let Some(hit) = c
                .shape
                .cast_ray_and_get_normal(&c.pose, &ray, limit, filter.solid)
            {
                if best
                    .as_ref()
                    .is_some_and(|b| hit.time_of_impact >= b.distance)
                {
                    continue;
                }
                let p = ray.point_at(hit.time_of_impact);
                best = Some(RayHit {
                    entity: c.entity,
                    point: p.extend(0.0),
                    normal: hit.normal.extend(0.0),
                    distance: hit.time_of_impact,
                });
            }
        }
        best
    }

    /// Sweeps `shape` from `origin` along `direction` (XY; need not be
    /// normalized) for up to `max_distance`: the first collider it
    /// touches, as [`crate::ColliderSnapshot::cast_shape`] does in 3D.
    #[must_use]
    pub fn cast_shape(
        &self,
        shape: &QueryShape2D,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
        filter: &RayFilter,
    ) -> Option<RayHit> {
        let d = direction.truncate();
        let len = d.length();
        if len <= f32::EPSILON || !len.is_finite() || max_distance.is_nan() || max_distance < 0.0 {
            return None;
        }
        let (shape, pose) = query_shape(shape, origin)?;
        let tree = snapshot::tree(&self.tree, &self.colliders);
        let hit = snapshot::cast(
            &self.colliders,
            tree,
            &*shape,
            &pose,
            d / len,
            max_distance,
            &self.seen(filter),
        )?;
        Some(RayHit {
            entity: self.colliders[hit.index].entity,
            point: hit.point.extend(0.0),
            normal: hit.normal.normalize_or_zero().extend(0.0),
            distance: hit.distance,
        })
    }

    /// The entities whose colliders overlap `shape` placed at `center`
    /// (XY), nearest first, each once.
    #[must_use]
    pub fn overlap(&self, shape: &QueryShape2D, center: Vec3, filter: &RayFilter) -> Vec<Entity> {
        let Some((shape, pose)) = query_shape(shape, center) else {
            return Vec::new();
        };
        let tree = snapshot::tree(&self.tree, &self.colliders);
        snapshot::overlap(&self.colliders, tree, &*shape, &pose, &self.seen(filter))
    }

    /// The entities whose colliders contain `point` (XY; open polylines
    /// and segments only count their line), nearest first, each once.
    #[must_use]
    pub fn colliders_at(&self, point: Vec3, filter: &RayFilter) -> Vec<Entity> {
        if !point.is_finite() {
            return Vec::new();
        }
        let tree = snapshot::tree(&self.tree, &self.colliders);
        snapshot::containing(&self.colliders, tree, point.truncate(), &self.seen(filter))
    }
}

/// The engine shape and pose of a query shape at `at` (XY), or `None` for
/// a shape that can't be built (a negative or non-finite size).
fn query_shape(shape: &QueryShape2D, at: Vec3) -> Option<(r2::geometry::SharedShape, Pose)> {
    let at = at.truncate();
    if !at.is_finite() {
        return None;
    }
    match *shape {
        QueryShape2D::Circle { radius } if radius.is_finite() && radius >= 0.0 => Some((
            r2::geometry::SharedShape::ball(radius),
            Pose::from_translation(at),
        )),
        QueryShape2D::Box {
            half_extents,
            angle,
        } if half_extents.is_finite() && half_extents.min_element() >= 0.0 && angle.is_finite() => {
            Some((
                r2::geometry::SharedShape::cuboid(half_extents.x, half_extents.y),
                Pose::new(at, angle),
            ))
        }
        _ => None,
    }
}

/// The rapier body type for a [`BodyType`].
fn rapier_type(kind: BodyType) -> RigidBodyType {
    match kind {
        BodyType::Dynamic => RigidBodyType::Dynamic,
        BodyType::Static => RigidBodyType::Fixed,
        BodyType::KinematicVelocity => RigidBodyType::KinematicVelocityBased,
        BodyType::KinematicPosition => RigidBodyType::KinematicPositionBased,
    }
}

fn controller_from_config(config: &CharacterController) -> KinematicCharacterController {
    KinematicCharacterController {
        up: Vector::Y,
        offset: CharacterLength::Absolute(config.offset),
        slide: config.slide,
        autostep: config.autostep_height.map(|h| CharacterAutostep {
            max_height: CharacterLength::Absolute(h),
            min_width: CharacterLength::Absolute(0.1),
            include_dynamic_bodies: true,
        }),
        max_slope_climb_angle: config.max_slope_climb_angle,
        min_slope_slide_angle: config.min_slope_slide_angle,
        snap_to_ground: config.snap_to_ground.map(CharacterLength::Absolute),
        normal_nudge_factor: 1.0e-4,
    }
}

/// A standing character's move: up by its offset, a level walk, then down
/// onto the ground (see [`crate::components::press_onto_ground`]).
fn move_standing(
    controller: &KinematicCharacterController,
    dt: f32,
    query: &r2::pipeline::QueryPipeline<'_>,
    shape: &dyn r2::geometry::Shape,
    character_pos: Pose,
    desired: Vector,
    push: &mut impl FnMut(r2::control::CharacterCollision),
) -> r2::control::EffectiveCharacterMovement {
    let offset = match controller.offset {
        CharacterLength::Absolute(o) | CharacterLength::Relative(o) => o,
    };
    let snap = match controller.snap_to_ground {
        Some(CharacterLength::Absolute(s) | CharacterLength::Relative(s)) => Some(s),
        None => None,
    };
    let mut at = character_pos;
    let mut moved = Vector::ZERO;
    let mut sliding = false;
    let walk = Vector::new(desired.x, 0.0);
    if walk != Vector::ZERO {
        let lift = controller.up * offset * crate::components::WALK_LIFT;
        let up = controller.move_shape(dt, query, shape, &at, lift, &mut *push);
        at.translation += up.translation;
        moved += up.translation;
        let walked = controller.move_shape(dt, query, shape, &at, walk, &mut *push);
        at.translation += walked.translation;
        moved += walked.translation;
        sliding = walked.is_sliding_down_slope;
    }
    // Down by what it rose, plus the move's own drop.
    let drop = desired.y - moved.y;
    let reach = (-drop).max(snap.unwrap_or(0.0)) + offset + crate::components::GROUND_MARGIN;
    let below = query.cast_shape(
        &at,
        -controller.up,
        shape,
        r2::parry::query::ShapeCastOptions {
            target_distance: 0.0,
            stop_at_penetration: true,
            max_time_of_impact: reach,
            compute_impact_geometry_on_penetration: true,
        },
    );
    let ground = below.map(|(_, hit)| {
        (
            hit.time_of_impact,
            controller.up.angle_to(hit.normal1).abs(),
        )
    });
    if let Some((rise, grounded)) = crate::components::press_onto_ground(
        ground,
        drop,
        offset,
        snap,
        controller.max_slope_climb_angle,
    ) {
        if let (true, Some((handle, hit))) = (grounded, below) {
            push(r2::control::CharacterCollision {
                handle,
                character_pos: at,
                translation_applied: moved,
                translation_remaining: controller.up * drop,
                hit,
            });
        }
        moved += controller.up * rise;
        r2::control::EffectiveCharacterMovement {
            translation: moved,
            grounded,
            is_sliding_down_slope: sliding,
        }
    } else {
        // Too steep to stand on: Rapier slides it down.
        let mut down =
            controller.move_shape(dt, query, shape, &at, controller.up * drop, &mut *push);
        down.translation += moved;
        down.is_sliding_down_slope |= sliding;
        down
    }
}
