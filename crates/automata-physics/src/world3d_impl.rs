//! 3D physics world implementation (`Rapier3D`).

use crate::det::{Map, Set};

use automata_scene::{CharacterMotion, Entity, SceneWorld, Transform};
use glam::{Quat, Vec3};
use r3::control::{CharacterAutostep, CharacterLength, KinematicCharacterController};
use r3::dynamics::{
    CCDSolver, ImpulseJointSet, IntegrationParameters, IslandManager, MultibodyJointSet,
    RigidBodyBuilder, RigidBodySet, RigidBodyType,
};
use r3::geometry::{
    BroadPhaseBvh, ColliderBuilder, ColliderHandle, ColliderSet, CollisionEvent, NarrowPhase,
};
use r3::math::{Pose, Vector};
use r3::pipeline::{
    ActiveEvents, ChannelEventCollector, PhysicsPipeline, QueryFilter, QueryFilterFlags,
};
use rapier3d as r3;
// The name the shared snapshot queries know Rapier by.
use rapier3d as rp;
use tracing::trace;

// The same query code serves the 2D and the 3D world, each with its Rapier.
#[allow(clippy::duplicate_mod)]
#[path = "snapshot.rs"]
mod snapshot;
use snapshot::SnapshotCollider;

#[path = "water.rs"]
mod water;

#[path = "joints3d.rs"]
mod joints;

#[path = "terrain3d.rs"]
mod terrain;

#[path = "ragdoll3d.rs"]
mod ragdoll;

#[path = "motion3d.rs"]
mod motion;

#[path = "zones3d.rs"]
mod zone_world;

#[path = "vehicle3d.rs"]
mod vehicles;

#[path = "state3d.rs"]
mod state;

#[path = "hits3d.rs"]
mod hits;

#[path = "projectiles3d.rs"]
mod projectiles;
pub use state::PhysicsState3D;

use crate::components::{
    BodyType, CharacterController, CharacterVelocity, Collider3D, RigidBody, Shape3D,
};
use crate::events::{ContactForce, PhysicsEvent};
use crate::layers::{groups3d, CollisionLayers};
use crate::model_shape::build_model_shape;
use crate::world::{
    entity_to_user_data, user_data_to_entity, CharacterMove, PhysicsTick, QueryShape3D, RayFilter,
    RayHit,
};

/// The 3D physics world. Owns the Rapier sets; you own the ECS scene.
///
/// The world is deliberately *not* exposed raw to game scripts: scripts
/// interact with it through context methods (`ctx.physics.cast_ray(...)`,
/// `ctx.physics.apply_impulse(...)`) instead.
pub struct PhysicsWorld3D {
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
    soft_bodies: r3::dynamics::SoftBodySet,
    body_entities: Map<r3::dynamics::RigidBodyHandle, Entity>,
    entity_bodies: Map<Entity, r3::dynamics::RigidBodyHandle>,
    entity_colliders: Map<Entity, ColliderHandle>,
    /// Each collider's `enabled` as last seen, to switch the physics
    /// collider when a script changes it (and only then: a ragdoll turns
    /// its owner's collider off without touching the component).
    collider_switches: Map<Entity, bool>,
    /// The scale each box, ball and capsule collider was last built at, to
    /// resize it when its entity's scale changes.
    collider_scales: Map<Entity, Vec3>,
    /// Entities with a collider but no [`RigidBody`]: simulated as fixed
    /// bodies that follow their [`Transform`] (scripts may move them).
    static_colliders: Map<Entity, Transform>,
    controllers: Map<Entity, KinematicCharacterController>,
    /// Bodies made kinematic for a [`crate::Remote`] marker, to give their
    /// own type back when it goes.
    remote: Set<Entity>,
    grounded: Map<Entity, bool>,
    last_dt: f32,
    /// Built mesh / convex-hull shapes, shared by every collider that uses
    /// the same model at the same scale.
    model_shapes: Map<ModelShapeKey, r3::geometry::SharedShape>,
    /// Simulated time (sum of steps): the clock the water's waves run on.
    sim_time: f64,
    /// The scene's water surfaces at `sim_time` (see `water.rs`).
    water: Vec<automata_renderer::WaterSurface>,
    /// Ripples around the camera (see `ripples.rs`).
    ripples: crate::ripples::RippleField,
    /// Each body's dent in the ripples, as last dug.
    dents: Map<r3::dynamics::RigidBodyHandle, crate::ripples::Dent>,
    /// Each water surface's wind: strength 0..1 and the direction it
    /// blows (radians around +Y, as `Water::wave_direction`).
    winds: Vec<(f32, f32)>,
    /// Bodies that hit the water this step (see `water.rs`).
    splashes: Vec<crate::world::WaterSplash>,
    /// Crest spray owed so far (fractional bursts) and its random state.
    spray_carry: f32,
    spray_rng: u64,
    /// Splash and spray particles on (the default).
    water_particles: bool,
    /// Each character's last move straight down (m/s): characters are
    /// teleported, so their bodies carry no velocity for the water.
    character_sinking: Map<r3::dynamics::RigidBodyHandle, f32>,
    /// Every entity's [`crate::Joint`] as built (see `joints3d.rs`).
    joints: Map<Entity, joints::JointSlot>,
    /// The fixed body joints to the world hang from.
    ground: Option<r3::dynamics::RigidBodyHandle>,
    /// Joints already warned about (no body, no such partner).
    joint_warned: Set<Entity>,
    /// Each colliding terrain's heightfield body.
    terrains: Map<Entity, terrain::TerrainBody>,
    /// Each limp entity's ragdoll bodies (see `ragdoll3d.rs`).
    ragdolls: Map<Entity, ragdoll::RagdollBodies>,
    /// Ragdoll layouts by model (`None`: the model can't have one).
    ragdoll_layouts: Map<usize, Option<std::sync::Arc<automata_scene::RagdollLayout>>>,
    /// The scene's collision layers (from its Physics Settings).
    layers: CollisionLayers,
    /// One-way colliders and their solid side, in local axes (H1c).
    one_way: Map<ColliderHandle, Vector>,
    /// Entities dropping through one-way colliders, and the seconds left.
    drops: Map<Entity, f32>,
    /// Bodies with a max speed (m/s).
    max_speeds: Map<r3::dynamics::RigidBodyHandle, f32>,
    /// Force Zones, surface speeds and what characters stand on (H2a).
    zones: zone_world::ZoneState,
    /// Entities hidden from queries (`automata_scene::Hidden`, and what's
    /// under it), as of the last sync.
    hidden: std::collections::HashSet<Entity>,
    /// Each vehicle's ray-cast controller (H2b).
    vehicles: Map<Entity, vehicles::VehicleSlot>,
    /// Steps taken (H3a: the step order scripts' changes land in).
    steps: u64,
    /// The hits hit volumes made this frame (L1a).
    frame_hits: Vec<crate::hit_volume::HitEvent>,
    /// The contacts shots made this frame (L1c).
    frame_shots: Vec<crate::projectile::ProjectileHit>,
}

/// What a built model shape depends on: the loaded model (by identity, so
/// a reloaded file builds afresh), hull or triangles, and the scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ModelShapeKey {
    model: usize,
    hull: bool,
    scale: [u32; 3],
}

impl std::fmt::Debug for PhysicsWorld3D {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhysicsWorld3D")
            .field("bodies", &self.entity_bodies.len())
            .field("colliders", &self.entity_colliders.len())
            .field("controllers", &self.controllers.len())
            .finish_non_exhaustive()
    }
}

impl Default for PhysicsWorld3D {
    fn default() -> Self {
        Self::new()
    }
}

/// Gives every character a [`CharacterMotion`], so root motion reaches
/// its controller (and collides) instead of moving its transform.
fn mark_characters(scene: &mut SceneWorld) {
    let unmarked: Vec<Entity> = scene
        .query::<hecs::Without<(hecs::Entity, &CharacterController), &CharacterMotion>>()
        .iter()
        .map(|(e, _)| e)
        .collect();
    for entity in unmarked {
        let _ = scene.insert_one(entity, CharacterMotion::default());
    }
}

impl PhysicsWorld3D {
    /// An empty 3D world with Earth-like gravity along -Y (`-9.81` m/s²).
    #[must_use]
    pub fn new() -> Self {
        Self::with_gravity(Vec3::new(0.0, -9.81, 0.0))
    }

    /// An empty 3D world with the given gravity (in m/s²).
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
            soft_bodies: r3::dynamics::SoftBodySet::new(),
            body_entities: Map::new(),
            entity_bodies: Map::new(),
            entity_colliders: Map::new(),
            collider_switches: Map::new(),
            collider_scales: Map::new(),
            static_colliders: Map::new(),
            controllers: Map::new(),
            remote: Set::new(),
            grounded: Map::new(),
            last_dt: 1.0 / 60.0,
            model_shapes: Map::new(),
            sim_time: 0.0,
            water: Vec::new(),
            ripples: crate::ripples::RippleField::new(),
            dents: Map::new(),
            winds: Vec::new(),
            splashes: Vec::new(),
            spray_carry: 0.0,
            spray_rng: 0x9e37_79b9_7f4a_7c15,
            water_particles: true,
            character_sinking: Map::new(),
            joints: Map::new(),
            ground: None,
            joint_warned: Set::new(),
            terrains: Map::new(),
            ragdolls: Map::new(),
            ragdoll_layouts: Map::new(),
            layers: CollisionLayers::default(),
            one_way: Map::new(),
            drops: Map::new(),
            max_speeds: Map::new(),
            hidden: std::collections::HashSet::new(),
            zones: zone_world::ZoneState::default(),
            vehicles: Map::new(),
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
            let groups = groups3d(bits);
            if colliders
                .get(handle)
                .is_some_and(|c| c.collision_groups() != groups)
            {
                if let Some(c) = colliders.get_mut(handle) {
                    c.set_collision_groups(groups);
                }
            }
        };
        for (entity, collider) in &mut scene.query::<(Entity, &Collider3D)>() {
            if let Some(&handle) = self.entity_colliders.get(&entity) {
                set(
                    &mut self.colliders,
                    handle,
                    collider.layer_bits(&self.layers),
                );
            }
        }
        for (entity, terrain) in &mut scene.query::<(Entity, &automata_scene::Terrain)>() {
            let Some(body) = self
                .terrains
                .get(&entity)
                .and_then(|t| self.bodies.get(t.body))
            else {
                continue;
            };
            let bits = self.layers.bits(&terrain.collision_layer, None::<&[&str]>);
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
    ///
    /// An entity with a [`Collider3D`] but no [`RigidBody`] is static
    /// scenery (walls, floors, props): it blocks bodies and characters and
    /// is hit by ray casts, and it follows its [`Transform`] when a script
    /// moves it.
    ///
    /// Blocks are baked first (see [`automata_scene::bake_blocks`]); a
    /// block without its own [`Collider3D`] collides with its baked
    /// triangles.
    pub fn sync_from_scene(&mut self, scene: &mut SceneWorld) {
        self.hidden = automata_scene::hidden_entities(scene);
        automata_scene::bake_blocks(scene);
        self.spawn_missing(scene);
        self.update_existing(scene);
        self.despawn_removed(scene);
        self.sync_terrains(scene);
        mark_characters(scene);
        self.sync_joints(scene);
        self.sync_ragdolls(scene);
        self.sync_layers(scene);
        self.sync_motion(scene);
        self.sync_vehicles(scene);
    }

    fn spawn_missing(&mut self, scene: &mut SceneWorld) {
        let mut to_spawn = Vec::new();
        let mut bodies_query = scene.query::<(hecs::Entity, &RigidBody, Option<&Transform>)>();
        for (entity, body, transform) in &mut bodies_query {
            // 3D owns entities with a 3D collider or none; a 2D collider
            // routes the entity to the 2D world instead.
            if !body.enabled
                || self.entity_bodies.contains_key(&entity)
                || scene.get::<&crate::Collider2D>(entity).is_ok()
            {
                continue;
            }
            let mut collider = scene.get::<&Collider3D>(entity).ok().map(|c| (*c).clone());
            // A block body with no collider of its own uses its shape, and
            // a mesh collider without a model the entity's own mesh.
            let block = match &mut collider {
                Some(c) => own_mesh(scene, entity, c),
                None => scene
                    .get::<&automata_scene::BakedBlock>(entity)
                    .ok()
                    .filter(|b| b.collider)
                    .map(|b| (*b).clone()),
            };
            let mut body = body.clone();
            if scene.get::<&crate::Remote>(entity).is_ok() {
                body.body_type = BodyType::KinematicPosition;
                self.remote.insert(entity);
            }
            to_spawn.push((entity, body, transform.copied(), collider, block));
        }

        let mut statics = Vec::new();
        let mut static_query = scene
            .query::<hecs::Without<(hecs::Entity, &Collider3D, Option<&Transform>), &RigidBody>>();
        for (entity, collider, transform) in &mut static_query {
            if !self.entity_bodies.contains_key(&entity) {
                let mut collider = collider.clone();
                let own = own_mesh(scene, entity, &mut collider);
                statics.push((entity, collider, transform.copied(), own));
            }
        }
        drop(static_query);
        drop(bodies_query);
        self.spawn_blocks(scene);
        for (entity, collider, transform, own) in statics {
            let t = transform.unwrap_or_default();
            let builder = RigidBodyBuilder::fixed()
                .translation(Vector::new(t.position.x, t.position.y, t.position.z))
                .rotation(t.rotation.to_scaled_axis());
            let handle = self.bodies.insert(builder.build());
            self.entity_bodies.insert(entity, handle);
            self.body_entities.insert(handle, entity);
            self.static_colliders.insert(entity, t);
            if let Some(own) = own {
                let hull = matches!(collider.shape, Shape3D::ConvexHull { .. });
                if let Some(shape) = block_shape(&own, t.scale, hull) {
                    self.finish_collider(entity, handle, ColliderBuilder::new(shape), &collider);
                }
            } else {
                self.attach_collider(entity, handle, &collider, t.scale, false);
            }
            trace!(?entity, "physics: spawned static collider");
        }

        for (entity, body, transform, collider, block) in to_spawn {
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
                // The builder takes a scaled axis (axis × angle), not the
                // quaternion's vector part.
                builder = builder
                    .translation(Vector::new(t.position.x, t.position.y, t.position.z))
                    .rotation(t.rotation.to_scaled_axis());
            }

            let handle = self.bodies.insert(builder.build());
            self.entity_bodies.insert(entity, handle);
            self.body_entities.insert(handle, entity);
            if body.max_speed > 0.0 {
                self.max_speeds.insert(handle, body.max_speed);
            }
            trace!(?entity, "physics: spawned 3D body");

            let scale = transform.map_or(Vec3::ONE, |t| t.scale);
            let moving = body.body_type == BodyType::Dynamic;
            match (collider, block) {
                (settings, Some(own)) => {
                    // A block's own collider takes the default settings.
                    let settings = settings.unwrap_or_else(|| Collider3D::cuboid(1.0, 1.0, 1.0));
                    let hull = moving || matches!(settings.shape, Shape3D::ConvexHull { .. });
                    if let Some(shape) = block_shape(&own, scale, hull) {
                        self.finish_collider(
                            entity,
                            handle,
                            ColliderBuilder::new(shape),
                            &settings,
                        );
                    }
                }
                (Some(c), None) => self.attach_collider(entity, handle, &c, scale, moving),
                (None, None) => {}
            }
        }
    }

    /// Static colliders for baked blocks without a body or collider of
    /// their own.
    fn spawn_blocks(&mut self, scene: &SceneWorld) {
        // Blocks without a collider of their own collide with their shape.
        let mut block_query = scene.query::<hecs::Without<
            (
                hecs::Entity,
                &automata_scene::BakedBlock,
                Option<&Transform>,
            ),
            hecs::Or<&RigidBody, &Collider3D>,
        >>();
        let blocks: Vec<_> = block_query
            .iter()
            .filter(|(e, b, _)| b.collider && !self.entity_bodies.contains_key(e))
            .map(|(e, b, t)| (e, b.clone(), t.copied()))
            .collect();
        drop(block_query);
        for (entity, block, transform) in blocks {
            let t = transform.unwrap_or_default();
            let Some(shape) = block_shape(&block, t.scale, false) else {
                continue;
            };
            let builder = RigidBodyBuilder::fixed()
                .translation(Vector::new(t.position.x, t.position.y, t.position.z))
                .rotation(t.rotation.to_scaled_axis());
            let handle = self.bodies.insert(builder.build());
            self.entity_bodies.insert(entity, handle);
            self.body_entities.insert(handle, entity);
            self.static_colliders.insert(entity, t);
            let settings = Collider3D::cuboid(1.0, 1.0, 1.0);
            self.finish_collider(entity, handle, ColliderBuilder::new(shape), &settings);
            trace!(?entity, "physics: spawned block collider");
        }
    }

    /// Builds (or reuses) the shape for a mesh or convex-hull collider.
    /// `moving` (a dynamic body) turns a triangle mesh into its hull: a
    /// triangle soup has no volume, so the body would get no mass or
    /// inertia. Kinematic bodies keep their triangles (moving platforms).
    fn model_shape(
        &mut self,
        shape: &Shape3D,
        scale: Vec3,
        moving: bool,
    ) -> Option<r3::geometry::SharedShape> {
        let (path, hull) = match shape {
            Shape3D::Mesh { model } => (model, moving),
            Shape3D::ConvexHull { model } => (model, true),
            _ => return None,
        };
        if moving && matches!(shape, Shape3D::Mesh { .. }) {
            tracing::warn!(
                "mesh collider '{path}' is on a dynamic body; using its convex hull \
                 (mesh colliders are for static and kinematic bodies)"
            );
        }
        let model = match automata_assets::load(path) {
            Ok(model) => model,
            Err(e) => {
                tracing::warn!("collider: {e}");
                return None;
            }
        };
        let key = ModelShapeKey {
            model: std::sync::Arc::as_ptr(&model) as usize,
            hull,
            scale: scale.to_array().map(f32::to_bits),
        };
        if let Some(shape) = self.model_shapes.get(&key) {
            return Some(shape.clone());
        }
        let built = build_model_shape(&model, scale, hull);
        if built.is_none() {
            tracing::warn!("collider: '{path}' has no usable triangles");
        }
        let built = built?;
        self.model_shapes.insert(key, built.clone());
        Some(built)
    }

    fn attach_collider(
        &mut self,
        entity: Entity,
        body: r3::dynamics::RigidBodyHandle,
        collider: &Collider3D,
        scale: Vec3,
        moving: bool,
    ) {
        let builder = if let Some(shape) = scaled_primitive(&collider.shape, scale) {
            self.collider_scales.insert(entity, scale);
            ColliderBuilder::new(shape)
        } else {
            let Some(built) = self.model_shape(&collider.shape, scale, moving) else {
                return;
            };
            ColliderBuilder::new(built)
        };
        let mut collider = collider.clone();
        collider.offset = (Vec3::from(collider.offset) * scale).to_array();
        self.finish_collider(entity, body, builder, &collider);
    }

    /// Resizes box, ball and capsule colliders whose entity's scale changed
    /// since they were built (a script or a clip growing it).
    fn rescale_colliders(&mut self, scene: &SceneWorld) {
        let mut changed = Vec::new();
        for (entity, collider, t) in &mut scene.query::<(hecs::Entity, &Collider3D, &Transform)>() {
            if let Some(last) = self.collider_scales.get(&entity) {
                if *last != t.scale {
                    changed.push((entity, collider.clone(), t.scale));
                }
            }
        }
        for (entity, collider, scale) in changed {
            let Some(shape) = scaled_primitive(&collider.shape, scale) else {
                continue;
            };
            self.collider_scales.insert(entity, scale);
            if let Some(c) = self
                .entity_colliders
                .get(&entity)
                .and_then(|h| self.colliders.get_mut(*h))
            {
                c.set_shape(shape);
                let o = Vec3::from(collider.offset) * scale;
                c.set_translation_wrt_parent(Vector::new(o.x, o.y, o.z));
            }
        }
    }

    /// Adds a collider of `builder`'s shape with `collider`'s settings to
    /// `body`.
    fn finish_collider(
        &mut self,
        entity: Entity,
        body: r3::dynamics::RigidBodyHandle,
        builder: ColliderBuilder,
        collider: &Collider3D,
    ) {
        let mut builder = builder
            .density(collider.density)
            .friction(collider.friction)
            .restitution(collider.restitution)
            .sensor(collider.sensor)
            .translation(Vector::new(
                collider.offset[0],
                collider.offset[1],
                collider.offset[2],
            ))
            .active_events(ActiveEvents::COLLISION_EVENTS)
            .collision_groups(groups3d(collider.layer_bits(&self.layers)))
            .user_data(entity_to_user_data(entity));

        if !collider.enabled {
            builder = builder.enabled(false);
        }
        let handle = self
            .colliders
            .insert_with_parent(builder.build(), body, &mut self.bodies);
        self.entity_colliders.insert(entity, handle);
    }

    fn update_existing(&mut self, scene: &mut SceneWorld) {
        self.rescale_colliders(scene);
        // Colliders a script switched on or off (a door that opens, a foe
        // that fell and is no longer in the way).
        for (entity, collider) in &mut scene.query::<(hecs::Entity, &Collider3D)>() {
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
        // Static colliders follow their transform when it changes.
        let mut moved = Vec::new();
        for (entity, last) in &self.static_colliders {
            if let Ok(t) = scene.get::<&Transform>(*entity) {
                if t.position != last.position || t.rotation != last.rotation {
                    moved.push((*entity, *t));
                }
            }
        }
        for (entity, t) in moved {
            self.static_colliders.insert(entity, t);
            if let Some(rb) = self
                .entity_bodies
                .get(&entity)
                .and_then(|h| self.bodies.get_mut(*h))
            {
                rb.set_position(
                    Pose::from_parts(
                        Vector::new(t.position.x, t.position.y, t.position.z),
                        t.rotation,
                    ),
                    true,
                );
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
                rb.set_next_kinematic_translation(Vector::new(
                    t.position.x,
                    t.position.y,
                    t.position.z,
                ));
                rb.set_next_kinematic_rotation(Quat::from_xyzw(
                    t.rotation.x,
                    t.rotation.y,
                    t.rotation.z,
                    t.rotation.w,
                ));
            }
        }
    }

    fn despawn_removed(&mut self, scene: &mut SceneWorld) {
        let mut to_remove = Vec::new();
        for entity in self.entity_bodies.keys() {
            let has_body = scene.get::<&RigidBody>(*entity).is_ok();
            let keep = if self.static_colliders.contains_key(entity) {
                // Gone, lost its collider, or became a real body (respawned
                // as one next sync).
                !has_body
                    && (scene.get::<&Collider3D>(*entity).is_ok()
                        || scene
                            .get::<&automata_scene::BakedBlock>(*entity)
                            .is_ok_and(|b| b.collider))
            } else {
                has_body
            };
            if !keep {
                to_remove.push(*entity);
            }
        }
        for entity in to_remove {
            self.remove_entity(entity);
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
        self.static_colliders.swap_remove(&entity);
        self.controllers.swap_remove(&entity);
        self.grounded.swap_remove(&entity);
        self.zones.forget(entity);
        self.vehicles.swap_remove(&entity);
        trace!(?entity, "physics: removed 3D body");
    }

    /// Move all character controllers by their [`CharacterVelocity`] * `dt`,
    /// resolving collisions. Call after [`sync_from_scene`](Self::sync_from_scene)
    /// and before [`step`](Self::step).
    pub fn move_characters(&mut self, scene: &mut SceneWorld, dt: f32) {
        // Sync controller configs.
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
                    && !self.ragdolls.contains_key(&e)
            },
            |e| crate::motor::MotorContact {
                grounded: self.grounded.get(&e).copied().unwrap_or(false),
                push: self.zone_force(e),
                launch: launches.get(&e).copied(),
                two_d: false,
            },
        );

        // Velocity for this step, plus any root motion from the animator.
        mark_characters(scene);
        let mut moves = Vec::new();
        for (entity, velocity, motion) in &mut scene.query::<(
            hecs::Entity,
            Option<&CharacterVelocity>,
            Option<&mut CharacterMotion>,
        )>() {
            if !self.controllers.contains_key(&entity) {
                continue;
            }
            let root = motion.map_or(Vec3::ZERO, CharacterMotion::take);
            if self.remote.contains(&entity) {
                continue; // a network copy goes where it's told
            }
            // A limp character lies where its ragdoll fell.
            if self.ragdolls.contains_key(&entity) {
                continue;
            }
            if velocity.is_some() || root != Vec3::ZERO {
                moves.push((
                    entity,
                    velocity.map_or(Vec3::ZERO, |v| v.velocity) * dt + root,
                ));
            }
        }
        for (entity, desired) in moves {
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
        // character (respawning it, or moving it to a checkpoint) moves its
        // body there first, or it would go on from where it was.
        let body_at = self
            .bodies
            .get(body_handle)
            .map_or(Vector::ZERO, rp::dynamics::RigidBody::translation);
        let mut start = body_at;
        if let Ok(t) = scene.get::<&Transform>(entity) {
            let at = Vector::new(t.position.x, t.position.y, t.position.z);
            if (at - body_at).length() > 1e-4 {
                character_pos.translation += at - body_at;
                start = at;
            }
        }
        // And through one-way colliders it isn't above.
        let skipped = self.one_way_skipped(entity, collider_handle, &character_pos);
        let skip = |h: ColliderHandle, _: &r3::geometry::Collider| !skipped.contains(&h);

        // The query sees no bodies: given them, Rapier's controller adds a
        // kinematic body's velocity to a character touching it (a step
        // late, only while it moves, never turning it). Carrying is done
        // after the step instead (see `zones3d.rs`); the filter here needs
        // only colliders.
        let no_bodies = r3::dynamics::RigidBodySet::new();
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
        let dt = self.integration_dt();
        let shape = &*character_shape;
        let mut push = |collision| collisions.push(collision);
        let desired = Vector::new(desired.x, desired.y, desired.z);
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

        let actual = Vec3::new(
            movement.translation.x,
            movement.translation.y,
            movement.translation.z,
        );
        // What it stands on now, to carry it if that moves.
        let standing_at =
            Pose::from_parts(character_pos.translation + actual, character_pos.rotation);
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
        self.character_sinking
            .insert(body_handle, -actual.y / self.integration_dt().max(1e-6));
        if let Some(body) = self.bodies.get_mut(body_handle) {
            // Teleport immediately: `set_next_kinematic_translation` only
            // affects KinematicPositionBased bodies, but characters may be
            // KinematicVelocityBased — those must follow the resolved move
            // too, or the collider stays behind while the scene transform
            // walks on.
            body.set_translation(
                Vector::new(start.x + actual.x, start.y + actual.y, start.z + actual.z),
                false,
            );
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

    /// Moves a character controller entity by `desired` the way
    /// [`move_characters`](Self::move_characters) would (collisions
    /// resolved, grounded state recorded), for code that moves characters
    /// itself, several times a frame if need be: a network game replaying
    /// a player's inputs (`automata_core::net`). Its collider follows at
    /// once, so the next move starts where this one ended. `None` when it
    /// has no controller or no body yet (before the first step).
    pub fn drive_character(
        &mut self,
        scene: &mut SceneWorld,
        entity: Entity,
        desired: Vec3,
    ) -> Option<CharacterMove> {
        if !self.controllers.contains_key(&entity) {
            let config = scene.get::<&CharacterController>(entity).ok()?.clone();
            self.controllers
                .insert(entity, controller_from_config(&config));
        }
        let collider = *self.entity_colliders.get(&entity)?;
        if !self.entity_bodies.contains_key(&entity) {
            return None;
        }
        let mv = self.move_character(scene, entity, desired);
        self.grounded.insert(entity, mv.grounded);
        self.shift_collider(collider, mv.translation);
        Some(mv)
    }

    /// Puts a character (or any entity with a body) at `position` at once:
    /// its transform, body and collider, for the next
    /// [`drive_character`](Self::drive_character) to start there. False
    /// when it has no body yet (only the transform moves).
    pub fn place_character(
        &mut self,
        scene: &mut SceneWorld,
        entity: Entity,
        position: Vec3,
    ) -> bool {
        let Ok(mut transform) = scene.get::<&mut Transform>(entity) else {
            return false;
        };
        let shift = position - transform.position;
        transform.position = position;
        drop(transform);
        let Some(&body_handle) = self.entity_bodies.get(&entity) else {
            return false;
        };
        if let Some(body) = self.bodies.get_mut(body_handle) {
            let pos = body.translation();
            body.set_translation(
                Vector::new(pos.x + shift.x, pos.y + shift.y, pos.z + shift.z),
                false,
            );
        }
        if let Some(&collider) = self.entity_colliders.get(&entity) {
            self.shift_collider(collider, shift);
        }
        true
    }

    /// Moves a collider's world pose by `shift` now (its body's move only
    /// reaches it at the next step).
    fn shift_collider(&mut self, handle: ColliderHandle, shift: Vec3) {
        if shift == Vec3::ZERO {
            return;
        }
        if let Some(c) = self.colliders.get_mut(handle) {
            let pose = *c.position();
            c.set_position(Pose::from_parts(
                pose.translation + Vector::new(shift.x, shift.y, shift.z),
                pose.rotation,
            ));
        }
    }

    fn integration_dt(&self) -> f32 {
        // move_character runs between sync and step; use the last dt the
        // world was stepped with (default 1/60 before the first step).
        self.last_dt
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

        // Water: buoyancy and drag as impulses, before integration.
        self.collect_water(scene);
        self.apply_water(dt);
        self.step_ripples(dt);
        self.drive_ragdolls(dt);
        let splashes = self.water_effects(scene, dt);
        self.sim_time += f64::from(dt);
        self.limit_speeds();
        let dropping = self.dropping_colliders();
        self.apply_zones(dt);
        self.drive_vehicles(dt);
        let carry = self.carry_starts();
        let hooks = motion::OneWayHooks {
            dirs: &self.one_way,
            dropping: &dropping,
            surfaces: &self.zones.surfaces,
        };

        self.pipeline.step(
            Vector::new(self.gravity.x, self.gravity.y, self.gravity.z),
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

        let mut tick = PhysicsTick {
            splashes,
            ..PhysicsTick::default()
        };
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
                    total_force: Vec3::new(
                        event.total_force.x,
                        event.total_force.y,
                        event.total_force.z,
                    ),
                    max_force_magnitude: event.max_force_magnitude,
                });
            }
        }

        tick.broken_joints = self.update_joints(scene, dt);
        self.write_back_transforms(scene);
        tick.hits = self.sweep_hit_volumes(scene);
        tick.projectile_hits = self.step_projectiles(scene, dt);
        self.report_ragdolls(scene);
        self.report_vehicles(scene);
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
            if let Ok(mut transform) = scene.get::<&mut Transform>(*entity) {
                transform.position = Vec3::new(pos.x, pos.y, pos.z);
                let rot = body.rotation();
                transform.rotation = Quat::from_xyzw(rot.x, rot.y, rot.z, rot.w);
            }
        }
    }

    /// Whether `entity`'s body is asleep: at rest, skipped by the solver
    /// (and by water) until something touches or pushes it. False for
    /// entities without a body.
    #[must_use]
    pub fn is_sleeping(&self, entity: Entity) -> bool {
        self.entity_bodies
            .get(&entity)
            .and_then(|h| self.bodies.get(*h))
            .is_some_and(r3::dynamics::RigidBody::is_sleeping)
    }

    /// Current linear velocity of an entity's body (zero if none).
    #[must_use]
    pub fn velocity(&self, entity: Entity) -> Vec3 {
        self.entity_bodies
            .get(&entity)
            .and_then(|h| self.bodies.get(*h))
            .map_or(Vec3::ZERO, |b| {
                Vec3::new(b.linvel().x, b.linvel().y, b.linvel().z)
            })
    }

    /// Apply an impulse to a dynamic body's centre of mass.
    pub fn apply_impulse(&mut self, entity: Entity, impulse: Vec3) {
        if let Some(&handle) = self.entity_bodies.get(&entity) {
            if let Some(body) = self.bodies.get_mut(handle) {
                body.apply_impulse(Vector::new(impulse.x, impulse.y, impulse.z), true);
            }
        }
    }

    /// Apply an impulse at a world `point` (off-centre pushes also spin
    /// the body: shoving a door's free edge, kicking a crate's corner).
    pub fn apply_impulse_at(&mut self, entity: Entity, impulse: Vec3, point: Vec3) {
        if let Some(&handle) = self.entity_bodies.get(&entity) {
            if let Some(body) = self.bodies.get_mut(handle) {
                body.apply_impulse_at_point(impulse, point, true);
            }
        }
    }

    /// Current angular velocity of an entity's body in radians per second
    /// around each world axis (zero if none).
    #[must_use]
    pub fn angular_velocity(&self, entity: Entity) -> Vec3 {
        self.entity_bodies
            .get(&entity)
            .and_then(|h| self.bodies.get(*h))
            .map_or(Vec3::ZERO, rapier3d::dynamics::RigidBody::angvel)
    }

    /// Apply a force to a dynamic body for the next step only.
    pub fn apply_force(&mut self, entity: Entity, force: Vec3) {
        if let Some(&handle) = self.entity_bodies.get(&entity) {
            if let Some(body) = self.bodies.get_mut(handle) {
                body.add_force(Vector::new(force.x, force.y, force.z), true);
            }
        }
    }

    /// Set a kinematic-velocity body's velocity.
    pub fn set_velocity(&mut self, entity: Entity, velocity: Vec3) {
        if let Some(&handle) = self.entity_bodies.get(&entity) {
            if let Some(body) = self.bodies.get_mut(handle) {
                // Locked axes stay still, even against a script.
                let velocity = motion::unlocked(body.locked_axes(), velocity);
                body.set_linvel(Vector::new(velocity.x, velocity.y, velocity.z), true);
            }
        }
    }

    /// True if the entity's character controller was grounded after the last
    /// [`move_characters`](Self::move_characters) call.
    #[must_use]
    pub fn grounded(&self, entity: Entity) -> bool {
        self.grounded.get(&entity).copied().unwrap_or(false)
    }

    /// The world-space triangles of every solid collider that doesn't move
    /// on its own: colliders without a body and on fixed bodies, sensors
    /// left out, as `(vertices, triangles)`. What a navigation mesh is
    /// baked from; `skip` leaves out more entities (the agents
    /// themselves). Balls and capsules become coarse triangle shells.
    #[must_use]
    pub fn static_geometry(&self, skip: &dyn Fn(Entity) -> bool) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let mut vertices = Vec::new();
        let mut triangles = Vec::new();
        for (_, c) in self.colliders.iter() {
            if !c.is_enabled() || c.is_sensor() {
                continue;
            }
            let fixed = c
                .parent()
                .and_then(|h| self.bodies.get(h))
                .is_none_or(r3::dynamics::RigidBody::is_fixed);
            if !fixed || user_data_to_entity(c.user_data).is_some_and(skip) {
                continue;
            }
            shape_triangles(c.shape(), c.position(), &mut vertices, &mut triangles);
        }
        (vertices, triangles)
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
                query_filter.groups(groups3d((u32::MAX, self.layers.query_bits(Some(names)))));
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
        let ray = r3::geometry::Ray::new(
            Vector::new(origin.x, origin.y, origin.z),
            Vector::new(direction.x, direction.y, direction.z),
        );
        query
            .cast_ray_and_get_normal(&ray, max_toi, filter.solid)
            .and_then(|(handle, hit)| {
                let p = ray.point_at(hit.time_of_impact);
                Some(RayHit {
                    entity: self.entity_for_collider(handle)?,
                    point: Vec3::new(p.x, p.y, p.z),
                    normal: Vec3::new(hit.normal.x, hit.normal.y, hit.normal.z),
                    distance: hit.time_of_impact,
                })
            })
    }

    /// Every collider's outline and the points where colliders touch, for
    /// **Show Colliders** (see [`crate::debug`]).
    #[must_use]
    pub fn debug_lines(&self) -> crate::debug::DebugLines {
        let mut out = crate::debug::DebugLines::default();
        let mut pipeline = r3::pipeline::DebugRenderPipeline::new(
            r3::pipeline::DebugRenderStyle {
                subdivisions: 16,
                ..r3::pipeline::DebugRenderStyle::default()
            },
            r3::pipeline::DebugRenderMode::COLLIDER_SHAPES,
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
                    let id = (contact.contact_id[0] & !r3::geometry::NEW_CONTACT_BIT) as usize;
                    if let Some(pt) = manifold.points.get(id) {
                        let p = pos1
                            .transform_point(pt.local_p1)
                            .midpoint(pos2.transform_point(pt.local_p2));
                        out.contacts.push(p);
                    }
                }
            }
        }
        out
    }

    /// Every enabled collider's shape and world pose, for answering raycasts
    /// later without the world (see [`ColliderSnapshot`]).
    #[must_use]
    pub fn collider_snapshot(&self) -> ColliderSnapshot {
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
        ColliderSnapshot {
            colliders,
            layers: self.layers.clone(),
            tree: std::sync::OnceLock::new(),
        }
    }

    /// Shape-cast: sweep a shape from `origin` along `direction` and report
    /// the first impact.
    #[must_use]
    pub fn cast_shape(
        &self,
        shape: Shape3D,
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
                query_filter.groups(groups3d((u32::MAX, self.layers.query_bits(Some(names)))));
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
        let shape: r3::geometry::SharedShape = match shape {
            Shape3D::Ball { radius } => r3::geometry::SharedShape::ball(radius),
            Shape3D::Cuboid { extents } => {
                r3::geometry::SharedShape::cuboid(extents.x / 2.0, extents.y / 2.0, extents.z / 2.0)
            }
            Shape3D::Capsule {
                half_height,
                radius,
            } => r3::geometry::SharedShape::capsule_y(half_height, radius),
            // Sweeping a triangle soup is ill-defined; sweep its hull.
            Shape3D::Mesh { model } | Shape3D::ConvexHull { model } => {
                let model = automata_assets::load(&model).ok()?;
                build_model_shape(&model, Vec3::ONE, true)?
            }
        };
        let pos = Pose::from_translation(Vector::new(origin.x, origin.y, origin.z));
        let vel = Vector::new(direction.x, direction.y, direction.z);
        query
            .cast_shape(
                &pos,
                vel,
                &*shape,
                r3::parry::query::ShapeCastOptions {
                    max_time_of_impact: max_toi,
                    target_distance: 0.0,
                    stop_at_penetration: false,
                    compute_impact_geometry_on_penetration: true,
                },
            )
            .and_then(|(handle, toi)| {
                Some(RayHit {
                    entity: self.entity_for_collider(handle)?,
                    point: Vec3::new(toi.witness1.x, toi.witness1.y, toi.witness1.z),
                    normal: Vec3::new(toi.normal1.x, toi.normal1.y, toi.normal1.z),
                    distance: toi.time_of_impact,
                })
            })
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

/// The colliders of a [`PhysicsWorld3D`] frozen at one moment: their
/// shapes and world poses. Raycasts against it answer immediately, so
/// game code can ask "what's under the crosshair?" in the middle of a
/// frame without touching the live world.
#[derive(Clone, Default)]
pub struct ColliderSnapshot {
    colliders: Vec<SnapshotCollider>,
    /// The scene's layers, to resolve [`RayFilter::layers`].
    layers: CollisionLayers,
    /// A bounding-volume tree over `colliders`, built by the first ray cast
    /// once there are enough colliders for it to pay off (scripts in big
    /// scenes cast thousands of rays a frame).
    tree: std::sync::OnceLock<r3::parry::partitioning::Bvh>,
}

impl std::fmt::Debug for ColliderSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ColliderSnapshot")
            .field("colliders", &self.colliders.len())
            .field("tree", &self.tree.get().is_some())
            .field("layers", &self.layers)
            .finish()
    }
}

/// A collider's shape in world space, as plain numbers (for tools and
/// script runners that do their own ray tests).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WorldShape {
    /// A box: centre, rotation, half extents.
    Cuboid {
        /// World-space centre.
        center: Vec3,
        /// World rotation.
        rotation: Quat,
        /// Half the size along each local axis.
        half_extents: Vec3,
    },
    /// A sphere.
    Ball {
        /// World-space centre.
        center: Vec3,
        /// Radius.
        radius: f32,
    },
    /// A capsule along its local Y axis.
    Capsule {
        /// World-space centre.
        center: Vec3,
        /// World rotation.
        rotation: Quat,
        /// Half the length of the straight part.
        half_height: f32,
        /// Radius.
        radius: f32,
    },
    /// Triangles (a mesh collider, or a convex hull's faces), in the
    /// collider's local space; fetch them once per `mesh` key with
    /// [`ColliderSnapshot::mesh_triangles`].
    Mesh {
        /// World-space origin of the triangles.
        center: Vec3,
        /// World rotation.
        rotation: Quat,
        /// Identifies the shared geometry: colliders built from the same
        /// model at the same scale share a key.
        mesh: u64,
    },
}

/// Appends `shape`'s surface at `pose` as world-space triangles (see
/// [`PhysicsWorld3D::static_geometry`]).
fn shape_triangles(
    shape: &dyn r3::geometry::Shape,
    pose: &Pose,
    vertices: &mut Vec<Vec3>,
    triangles: &mut Vec<[u32; 3]>,
) {
    let (local, tris) = if let Some(compound) = shape.as_compound() {
        for (sub, part) in compound.shapes() {
            shape_triangles(part.as_ref(), &(*pose * *sub), vertices, triangles);
        }
        return;
    } else if let Some(b) = shape.as_cuboid() {
        b.to_trimesh()
    } else if let Some(b) = shape.as_round_cuboid() {
        r3::geometry::Cuboid::new(b.inner_shape.half_extents + Vec3::splat(b.border_radius))
            .to_trimesh()
    } else if let Some(t) = shape.as_trimesh() {
        (t.vertices().to_vec(), t.indices().to_vec())
    } else if let Some(h) = shape.as_convex_polyhedron() {
        h.to_trimesh()
    } else if let Some(h) = shape.as_heightfield() {
        h.to_trimesh()
    } else if let Some(b) = shape.as_ball() {
        b.to_trimesh(12, 6)
    } else if let Some(c) = shape.as_capsule() {
        c.to_trimesh(12, 4)
    } else if let Some(c) = shape.as_cylinder() {
        c.to_trimesh(12)
    } else if let Some(c) = shape.as_cone() {
        c.to_trimesh(12)
    } else {
        return;
    };
    let Ok(base) = u32::try_from(vertices.len()) else {
        return;
    };
    vertices.extend(local.into_iter().map(|v| pose.transform_point(v)));
    triangles.extend(tris.into_iter().map(|t| t.map(|i| i + base)));
}

/// A heightfield's triangles in its local space, vertices row by row
/// (rows along Z, columns along X), each cell split the way parry splits
/// it (see [`ColliderSnapshot::mesh_grid`]).
fn grid_triangles(h: &r3::parry::shape::HeightField) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let heights = h.heights();
    let (rows, cols) = (heights.nrows(), heights.ncols());
    let scale = h.scale();
    let step = |n: usize| 1.0 / (n.max(2) - 1) as f32;
    let (sx, sz) = (step(cols), step(rows));
    let mut vertices = Vec::with_capacity(rows * cols);
    for z in 0..rows {
        for x in 0..cols {
            vertices.push(Vec3::new(
                (x as f32 * sx - 0.5) * scale.x,
                heights[(z, x)] * scale.y,
                (z as f32 * sz - 0.5) * scale.z,
            ));
        }
    }
    let at = |x: usize, z: usize| u32::try_from(z * cols + x).unwrap_or(u32::MAX);
    let mut triangles = Vec::with_capacity(2 * rows.saturating_sub(1) * cols.saturating_sub(1));
    for z in 0..rows.saturating_sub(1) {
        for x in 0..cols.saturating_sub(1) {
            let (p00, p01, p10, p11) = (at(x, z), at(x, z + 1), at(x + 1, z), at(x + 1, z + 1));
            triangles.push([p00, p01, p11]);
            triangles.push([p00, p11, p10]);
        }
    }
    (vertices, triangles)
}

/// Collects Rapier's collider outlines in **Show Colliders** colours.
struct DebugBackend<'a> {
    bodies: &'a RigidBodySet,
    lines: &'a mut Vec<crate::debug::DebugLine>,
    /// The last collider drawn and its colour (outlines come many lines
    /// at a time).
    last: Option<(ColliderHandle, [f32; 4])>,
}

impl r3::pipeline::DebugRenderBackend for DebugBackend<'_> {
    fn filter_object(&self, object: r3::pipeline::DebugRenderObject<'_>) -> bool {
        matches!(object, r3::pipeline::DebugRenderObject::Collider(..))
    }

    fn draw_line(
        &mut self,
        object: r3::pipeline::DebugRenderObject<'_>,
        a: Vector,
        b: Vector,
        _color: r3::pipeline::DebugColor,
    ) {
        let r3::pipeline::DebugRenderObject::Collider(handle, co) = object else {
            return;
        };
        let color = match self.last {
            Some((h, c)) if h == handle => c,
            _ => {
                let body = co.parent().and_then(|p| self.bodies.get(p));
                let kind = match body.map(r3::dynamics::RigidBody::body_type) {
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
                    body.is_some_and(r3::dynamics::RigidBody::is_sleeping),
                );
                self.last = Some((handle, c));
                c
            }
        };
        self.lines.push(crate::debug::DebugLine { a, b, color });
    }
}

/// The engine shape and pose of a query shape at `at`, or `None` for a
/// shape that can't be built (a negative or non-finite size).
fn query_shape(shape: &QueryShape3D, at: Vec3) -> Option<(r3::geometry::SharedShape, Pose)> {
    if !at.is_finite() {
        return None;
    }
    match *shape {
        QueryShape3D::Sphere { radius } if radius.is_finite() && radius >= 0.0 => Some((
            r3::geometry::SharedShape::ball(radius),
            Pose::from_translation(at),
        )),
        QueryShape3D::Box {
            half_extents,
            rotation,
        } if half_extents.is_finite() && half_extents.min_element() >= 0.0 => Some((
            r3::geometry::SharedShape::cuboid(half_extents.x, half_extents.y, half_extents.z),
            Pose::from_parts(at, rotation.normalize()),
        )),
        _ => None,
    }
}

/// The key of a shape's shared geometry (its allocation address, stable
/// for as long as any collider holds the shape).
fn shape_key(shape: &r3::geometry::SharedShape) -> u64 {
    std::sync::Arc::as_ptr(&shape.0).cast::<u8>() as usize as u64
}

impl ColliderSnapshot {
    /// The scene's collision layers when the snapshot was taken.
    #[must_use]
    pub fn layers(&self) -> &CollisionLayers {
        &self.layers
    }

    /// The same colliders with some moved: each collider of an entity in
    /// `moves` gets that rigid motion (`(translation, rotation)`, applied
    /// after its pose: rotated about the world origin, then shifted). How
    /// a server checks a shot against where things were on the shooter's
    /// screen (lag compensation, `automata_core::net`).
    #[must_use]
    pub fn moved(&self, moves: &std::collections::HashMap<Entity, (Vec3, Quat)>) -> Self {
        let colliders = self
            .colliders
            .iter()
            .map(|c| {
                let mut c = c.clone();
                if let Some((t, r)) = moves.get(&c.entity) {
                    let motion = Pose::from_parts(Vector::new(t.x, t.y, t.z), *r);
                    c.pose = motion * c.pose;
                }
                c
            })
            .collect();
        Self {
            colliders,
            layers: self.layers.clone(),
            tree: std::sync::OnceLock::new(),
        }
    }

    /// The layer bit of every collider that isn't on Default.
    #[must_use]
    pub fn memberships(&self) -> Vec<(Entity, u32)> {
        self.colliders
            .iter()
            .filter(|c| c.memberships != 1)
            .map(|c| (c.entity, c.memberships))
            .collect()
    }

    /// The closest hit along a ray (`direction` need not be normalized),
    /// honouring the filter's excluded entity and sensor setting.
    #[must_use]
    pub fn cast_ray(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
        filter: &RayFilter,
    ) -> Option<RayHit> {
        let len = direction.length();
        if len <= f32::EPSILON || !len.is_finite() {
            return None;
        }
        let dir = direction / len;
        let ray = r3::geometry::Ray::new(origin, dir);
        let mask = self.layers.query_bits(filter.layers.as_deref());
        let skip = |c: &SnapshotCollider| {
            (filter.exclude_sensors && c.sensor)
                || filter.exclude_entity == Some(c.entity)
                || c.memberships & mask == 0
        };
        let hit_at = |c: &SnapshotCollider, limit: f32| {
            c.shape
                .cast_ray_and_get_normal(&c.pose, &ray, limit, filter.solid)
                .map(|hit| RayHit {
                    entity: c.entity,
                    point: origin + dir * hit.time_of_impact,
                    normal: hit.normal,
                    distance: hit.time_of_impact,
                })
        };
        if let Some(tree) = snapshot::tree(&self.tree, &self.colliders) {
            let (index, toi) = tree.cast_ray(&ray, max_distance, |i, limit| {
                let c = &self.colliders[i as usize];
                if skip(c) {
                    return None;
                }
                c.shape.cast_ray(&c.pose, &ray, limit, filter.solid)
            })?;
            // The tree reports the distance; ask the winner for its normal.
            let c = &self.colliders[index as usize];
            return hit_at(c, toi + 1e-4);
        }
        let mut best: Option<RayHit> = None;
        for c in &self.colliders {
            if skip(c) {
                continue;
            }
            let limit = best.as_ref().map_or(max_distance, |b| b.distance);
            if let Some(hit) = hit_at(c, limit) {
                best = Some(hit);
            }
        }
        best
    }

    /// Which colliders a query with `filter` sees.
    fn seen(&self, filter: &RayFilter) -> snapshot::Seen {
        snapshot::Seen {
            mask: self.layers.query_bits(filter.layers.as_deref()),
            exclude: filter.exclude_entity,
            sensors: !filter.exclude_sensors,
        }
    }

    /// Sweeps `shape` from `origin` along `direction` (need not be
    /// normalized) for up to `max_distance`; the first collider it touches.
    /// The hit's point is where it touches that collider, its normal that
    /// collider's surface there, and its distance how far the shape moved.
    /// A shape already touching something hits it at distance 0.
    #[must_use]
    pub fn cast_shape(
        &self,
        shape: &QueryShape3D,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
        filter: &RayFilter,
    ) -> Option<RayHit> {
        let len = direction.length();
        if len <= f32::EPSILON || !len.is_finite() || max_distance.is_nan() || max_distance < 0.0 {
            return None;
        }
        let (shape, pose) = query_shape(shape, origin)?;
        let tree = snapshot::tree(&self.tree, &self.colliders);
        let seen = self.seen(filter);
        let hit = snapshot::cast(
            &self.colliders,
            tree,
            &*shape,
            &pose,
            direction / len,
            max_distance,
            &seen,
        )?;
        Some(RayHit {
            entity: self.colliders[hit.index].entity,
            point: hit.point,
            normal: hit.normal.normalize_or_zero(),
            distance: hit.distance,
        })
    }

    /// The entities whose colliders overlap `shape` placed at `center`,
    /// nearest first, each once.
    #[must_use]
    pub fn overlap(&self, shape: &QueryShape3D, center: Vec3, filter: &RayFilter) -> Vec<Entity> {
        let Some((shape, pose)) = query_shape(shape, center) else {
            return Vec::new();
        };
        let tree = snapshot::tree(&self.tree, &self.colliders);
        snapshot::overlap(&self.colliders, tree, &*shape, &pose, &self.seen(filter))
    }

    /// The entities whose colliders contain `point` (meshes only count
    /// their surface), nearest first, each once.
    #[must_use]
    pub fn colliders_at(&self, point: Vec3, filter: &RayFilter) -> Vec<Entity> {
        if !point.is_finite() {
            return Vec::new();
        }
        let tree = snapshot::tree(&self.tree, &self.colliders);
        snapshot::containing(&self.colliders, tree, point, &self.seen(filter))
    }

    /// The triangles behind a [`WorldShape::Mesh`] key, in the collider's
    /// local space: `(vertices, triangles)`.
    #[must_use]
    pub fn mesh_triangles(&self, mesh: u64) -> Option<(Vec<Vec3>, Vec<[u32; 3]>)> {
        let shape = &self
            .colliders
            .iter()
            .find(|c| shape_key(&c.shape) == mesh)?
            .shape;
        if let Some(t) = shape.as_trimesh() {
            Some((t.vertices().to_vec(), t.indices().to_vec()))
        } else if let Some(h) = shape.as_heightfield() {
            Some(grid_triangles(h))
        } else {
            Some(shape.as_convex_polyhedron()?.to_trimesh())
        }
    }

    /// For a [`WorldShape::Mesh`] that is a heightfield (a terrain): its
    /// grid's `[columns, rows]`. Its [`Self::mesh_triangles`] vertices are
    /// then laid out row by row (rows along Z, columns along X), so ray
    /// tests can walk the grid instead of testing every triangle.
    #[must_use]
    pub fn mesh_grid(&self, mesh: u64) -> Option<[u32; 2]> {
        let h = self
            .colliders
            .iter()
            .find(|c| shape_key(&c.shape) == mesh)?
            .shape
            .as_heightfield()?;
        let heights = h.heights();
        Some([
            u32::try_from(heights.ncols()).ok()?,
            u32::try_from(heights.nrows()).ok()?,
        ])
    }

    /// Every collider as `(entity, world shape, sensor)`. Shapes other
    /// than boxes, balls, capsules, meshes, convex hulls and heightfields
    /// (terrains, as meshes) are skipped.
    #[must_use]
    pub fn shapes(&self) -> Vec<(Entity, WorldShape, bool)> {
        self.colliders
            .iter()
            .filter_map(|c| {
                let center = c.pose.translation;
                let rotation = c.pose.rotation;
                let shape = if let Some(b) = c.shape.as_cuboid() {
                    WorldShape::Cuboid {
                        center,
                        rotation,
                        half_extents: b.half_extents,
                    }
                } else if let Some(b) = c.shape.as_ball() {
                    WorldShape::Ball {
                        center,
                        radius: b.radius,
                    }
                } else if let Some(cap) = c.shape.as_capsule() {
                    WorldShape::Capsule {
                        center,
                        rotation,
                        half_height: cap.half_height(),
                        radius: cap.radius,
                    }
                } else if c.shape.as_trimesh().is_some()
                    || c.shape.as_convex_polyhedron().is_some()
                    || c.shape.as_heightfield().is_some()
                {
                    WorldShape::Mesh {
                        center,
                        rotation,
                        mesh: shape_key(&c.shape),
                    }
                } else {
                    return None;
                };
                Some((c.entity, shape, c.sensor))
            })
            .collect()
    }

    /// Number of colliders.
    #[must_use]
    pub fn len(&self) -> usize {
        self.colliders.len()
    }

    /// Whether there are no colliders.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.colliders.is_empty()
    }
}

/// A box, ball or capsule collider's engine shape at its entity's `scale`
/// (see [`Shape3D::scaled`]); `None` for model shapes, which are built
/// from the model at the scale.
#[must_use]
pub fn scaled_primitive(shape: &Shape3D, scale: Vec3) -> Option<r3::geometry::SharedShape> {
    Some(match shape.scaled(scale) {
        Shape3D::Ball { radius } => r3::geometry::SharedShape::ball(radius),
        Shape3D::Cuboid { extents } => {
            r3::geometry::SharedShape::cuboid(extents.x / 2.0, extents.y / 2.0, extents.z / 2.0)
        }
        Shape3D::Capsule {
            half_height,
            radius,
        } => r3::geometry::SharedShape::capsule_y(half_height, radius),
        Shape3D::Mesh { .. } | Shape3D::ConvexHull { .. } => return None,
    })
}

/// A baked block's collision shape at `scale`: its triangles, or their
/// convex hull for a `moving` (dynamic) body, which needs volume for mass.
fn block_shape(
    block: &automata_scene::BakedBlock,
    scale: Vec3,
    moving: bool,
) -> Option<r3::geometry::SharedShape> {
    let points: Vec<Vector> = block
        .points
        .iter()
        .map(|p| {
            let p = *p * scale;
            Vector::new(p.x, p.y, p.z)
        })
        .collect();
    if moving {
        return r3::geometry::SharedShape::convex_hull(&points);
    }
    if block.triangles.is_empty() {
        return None;
    }
    let flags = r3::geometry::TriMeshFlags::MERGE_DUPLICATE_VERTICES
        | r3::geometry::TriMeshFlags::FIX_INTERNAL_EDGES;
    r3::geometry::SharedShape::trimesh_with_flags(points, block.triangles.to_vec(), flags).ok()
}

/// For a mesh or convex-hull collider without a model: the entity's own
/// mesh. A model visual lends its file (filled into `collider`); a
/// primitive, custom mesh or baked block lends its triangles (returned).
fn own_mesh(
    scene: &SceneWorld,
    entity: Entity,
    collider: &mut Collider3D,
) -> Option<automata_scene::BakedBlock> {
    let (Shape3D::Mesh { model } | Shape3D::ConvexHull { model }) = &mut collider.shape else {
        return None;
    };
    if !model.trim().is_empty() {
        return None;
    }
    let visual = scene.get::<&automata_scene::MeshVisual>(entity).ok()?;
    if let automata_scene::MeshVisualKind::Model { path } = &visual.kind {
        model.clone_from(path);
        return None;
    }
    let mut points = Vec::new();
    let mut triangles = Vec::new();
    for data in std::iter::once(&visual.data).chain(visual.parts.iter().map(|p| &p.data)) {
        let base = u32::try_from(points.len()).unwrap_or(u32::MAX);
        points.extend(data.vertices.iter().map(|v| Vec3::from(v.position)));
        triangles.extend(
            data.indices
                .chunks_exact(3)
                .map(|t| [base + t[0], base + t[1], base + t[2]]),
        );
    }
    if triangles.is_empty() {
        tracing::warn!("collider: the entity has no mesh to take its shape from");
        return None;
    }
    Some(automata_scene::BakedBlock {
        collider: true,
        points: points.into(),
        triangles: triangles.into(),
    })
}

/// A standing character's move: up by its offset, a level walk, then down
/// onto the ground (see [`crate::components::press_onto_ground`]).
fn move_standing(
    controller: &KinematicCharacterController,
    dt: f32,
    query: &r3::pipeline::QueryPipeline<'_>,
    shape: &dyn r3::geometry::Shape,
    character_pos: Pose,
    desired: Vector,
    push: &mut impl FnMut(r3::control::CharacterCollision),
) -> r3::control::EffectiveCharacterMovement {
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
    let walk = Vector::new(desired.x, 0.0, desired.z);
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
        r3::parry::query::ShapeCastOptions {
            target_distance: 0.0,
            stop_at_penetration: true,
            max_time_of_impact: reach,
            compute_impact_geometry_on_penetration: true,
        },
    );
    let ground =
        below.map(|(_, hit)| (hit.time_of_impact, controller.up.angle_between(hit.normal1)));
    if let Some((rise, grounded)) = crate::components::press_onto_ground(
        ground,
        drop,
        offset,
        snap,
        controller.max_slope_climb_angle,
    ) {
        if let (true, Some((handle, hit))) = (grounded, below) {
            push(r3::control::CharacterCollision {
                handle,
                character_pos: at,
                translation_applied: moved,
                translation_remaining: controller.up * drop,
                hit,
            });
        }
        moved += controller.up * rise;
        r3::control::EffectiveCharacterMovement {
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
