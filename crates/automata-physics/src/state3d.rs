//! Saving and restoring the 3D world (H3a; see `world_state.rs`).

use automata_scene::{SceneWorld, Transform};
use glam::{Quat, Vec3};
use r3::pipeline::PhysicsPipeline;
use rapier3d as r3;

use super::PhysicsWorld3D;
use crate::world_state::StateHasher;

/// Declares the saved fields once: the struct that holds them, and the
/// copies out of and back into the world.
macro_rules! saved_fields {
    ($($field:ident: $ty:ty,)*) => {
        /// Everything of a [`PhysicsWorld3D`] the next steps depend on.
        #[derive(Clone)]
        pub(crate) struct Saved {
            $($field: $ty,)*
        }

        impl PhysicsWorld3D {
            fn save_fields(&self) -> Saved {
                Saved { $($field: self.$field.clone(),)* }
            }

            fn load_fields(&mut self, saved: &Saved) {
                $(self.$field = saved.$field.clone();)*
            }
        }
    };
}

saved_fields! {
    steps: u64,
    gravity: Vec3,
    islands: r3::dynamics::IslandManager,
    broad_phase: r3::geometry::BroadPhaseBvh,
    narrow_phase: r3::geometry::NarrowPhase,
    bodies: r3::dynamics::RigidBodySet,
    colliders: r3::geometry::ColliderSet,
    impulse_joints: r3::dynamics::ImpulseJointSet,
    multibody_joints: r3::dynamics::MultibodyJointSet,
    ccd: r3::dynamics::CCDSolver,
    soft_bodies: r3::dynamics::SoftBodySet,
    body_entities: crate::det::Map<r3::dynamics::RigidBodyHandle, automata_scene::Entity>,
    entity_bodies: crate::det::Map<automata_scene::Entity, r3::dynamics::RigidBodyHandle>,
    entity_colliders: crate::det::Map<automata_scene::Entity, r3::geometry::ColliderHandle>,
    static_colliders: crate::det::Map<automata_scene::Entity, Transform>,
    collider_scales: crate::det::Map<automata_scene::Entity, Vec3>,
    controllers: crate::det::Map<automata_scene::Entity, r3::control::KinematicCharacterController>,
    remote: crate::det::Set<automata_scene::Entity>,
    grounded: crate::det::Map<automata_scene::Entity, bool>,
    last_dt: f32,
    sim_time: f64,
    water: Vec<automata_renderer::WaterSurface>,
    dents: crate::det::Map<r3::dynamics::RigidBodyHandle, crate::ripples::Dent>,
    winds: Vec<(f32, f32)>,
    splashes: Vec<crate::world::WaterSplash>,
    spray_carry: f32,
    spray_rng: u64,
    character_sinking: crate::det::Map<r3::dynamics::RigidBodyHandle, f32>,
    joints: crate::det::Map<automata_scene::Entity, super::joints::JointSlot>,
    ground: Option<r3::dynamics::RigidBodyHandle>,
    joint_warned: crate::det::Set<automata_scene::Entity>,
    terrains: crate::det::Map<automata_scene::Entity, super::terrain::TerrainBody>,
    ragdolls: crate::det::Map<automata_scene::Entity, super::ragdoll::RagdollBodies>,
    layers: crate::CollisionLayers,
    one_way: crate::det::Map<r3::geometry::ColliderHandle, r3::math::Vector>,
    drops: crate::det::Map<automata_scene::Entity, f32>,
    max_speeds: crate::det::Map<r3::dynamics::RigidBodyHandle, f32>,
    zones: super::zone_world::ZoneState,
    vehicles: crate::det::Map<automata_scene::Entity, super::vehicles::VehicleSlot>,
}

/// A saved 3D physics world: see [`PhysicsWorld3D::save_state`].
///
/// Opaque, cheap to clone (it's shared), and only good for the world it
/// came from.
#[derive(Clone)]
pub struct PhysicsState3D {
    saved: std::sync::Arc<Saved>,
    /// The water ripples (none without water: they never step then).
    ripples: Option<std::sync::Arc<crate::ripples::RippleField>>,
}

impl std::fmt::Debug for PhysicsState3D {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhysicsState3D")
            .field("step", &self.saved.steps)
            .field("bodies", &self.saved.bodies.len())
            .finish_non_exhaustive()
    }
}

impl PhysicsState3D {
    /// The step number it was saved at.
    #[must_use]
    pub fn step(&self) -> u64 {
        self.saved.steps
    }
}

impl PhysicsWorld3D {
    /// How many times [`step`](Self::step) has run (restores rewind it).
    #[must_use]
    pub fn steps(&self) -> u64 {
        self.steps
    }

    /// A 64-bit fingerprint of the simulation: the step number and every
    /// body's handle, pose and velocities, bit for bit, in handle order.
    /// Two runs fed the same inputs agree on every platform.
    #[must_use]
    pub fn state_hash(&self) -> u64 {
        let mut h = StateHasher::new();
        h.u64(self.steps);
        for (handle, body) in self.bodies.iter() {
            let (index, generation) = handle.into_raw_parts();
            h.word(index);
            h.word(generation);
            let (pos, rot) = (body.translation(), body.rotation());
            let (vel, spin) = (body.linvel(), body.angvel());
            h.floats(&[pos.x, pos.y, pos.z, rot.x, rot.y, rot.z, rot.w]);
            h.floats(&[vel.x, vel.y, vel.z, spin.x, spin.y, spin.z]);
        }
        h.finish()
    }

    /// Saves the whole simulation (see [`crate::world_state`]): restore it
    /// with [`restore_state`](Self::restore_state) to rewind.
    #[must_use]
    pub fn save_state(&self) -> PhysicsState3D {
        PhysicsState3D {
            saved: std::sync::Arc::new(self.save_fields()),
            ripples: (!self.water.is_empty() || !self.ripples.is_calm())
                .then(|| std::sync::Arc::new(self.ripples.clone())),
        }
    }

    /// Puts a saved simulation back and writes its poses to the scene's
    /// transforms. Stepping on from here gives the same bits as stepping
    /// on from where it was saved.
    pub fn restore_state(&mut self, state: &PhysicsState3D, scene: &mut SceneWorld) {
        self.load_fields(&state.saved);
        match &state.ripples {
            Some(ripples) => self.ripples.restore_from(ripples),
            None => self.ripples.calm(),
        }
        // The pipeline is scratch space, but it remembers which joints it
        // picked last step; a fresh one picks again.
        self.pipeline = PhysicsPipeline::new();
        self.write_back_all(scene);
    }

    /// Every body's pose to its entity's transform (dynamic ones are
    /// written each step anyway; kinematic ones and characters follow
    /// their transforms, so those must agree too).
    fn write_back_all(&mut self, scene: &mut SceneWorld) {
        for (handle, entity) in &self.body_entities {
            let Some(body) = self.bodies.get(*handle) else {
                continue;
            };
            if self.terrains.contains_key(entity) {
                continue;
            }
            let (pos, rot) = (body.translation(), body.rotation());
            if let Ok(mut transform) = scene.get::<&mut Transform>(*entity) {
                transform.position = Vec3::new(pos.x, pos.y, pos.z);
                transform.rotation = Quat::from_xyzw(rot.x, rot.y, rot.z, rot.w);
            }
        }
    }
}
