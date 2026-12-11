//! Saving and restoring the 2D world (H3a; see `world_state.rs`).

use automata_scene::{SceneWorld, Transform};
use glam::{Quat, Vec3};
use r2::pipeline::PhysicsPipeline;
use rapier2d as r2;

use super::PhysicsWorld2D;
use crate::world_state::StateHasher;

/// Declares the saved fields once (as in `state3d.rs`).
macro_rules! saved_fields {
    ($($field:ident: $ty:ty,)*) => {
        /// Everything of a [`PhysicsWorld2D`] the next steps depend on.
        #[derive(Clone)]
        pub(crate) struct Saved {
            $($field: $ty,)*
        }

        impl PhysicsWorld2D {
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
    islands: r2::dynamics::IslandManager,
    broad_phase: r2::geometry::BroadPhaseBvh,
    narrow_phase: r2::geometry::NarrowPhase,
    bodies: r2::dynamics::RigidBodySet,
    colliders: r2::geometry::ColliderSet,
    impulse_joints: r2::dynamics::ImpulseJointSet,
    multibody_joints: r2::dynamics::MultibodyJointSet,
    ccd: r2::dynamics::CCDSolver,
    soft_bodies: r2::dynamics::SoftBodySet,
    body_entities: crate::det::Map<r2::dynamics::RigidBodyHandle, automata_scene::Entity>,
    entity_bodies: crate::det::Map<automata_scene::Entity, r2::dynamics::RigidBodyHandle>,
    entity_colliders: crate::det::Map<automata_scene::Entity, r2::geometry::ColliderHandle>,
    collider_scales: crate::det::Map<automata_scene::Entity, glam::Vec2>,
    controllers: crate::det::Map<automata_scene::Entity, r2::control::KinematicCharacterController>,
    remote: crate::det::Set<automata_scene::Entity>,
    grounded: crate::det::Map<automata_scene::Entity, bool>,
    last_dt: f32,
    joints: crate::det::Map<automata_scene::Entity, super::joints::JointSlot>,
    ground: Option<r2::dynamics::RigidBodyHandle>,
    joint_warned: crate::det::Set<automata_scene::Entity>,
    statics: crate::det::Map<automata_scene::Entity, Transform>,
    tilemaps: crate::det::Map<automata_scene::Entity, u64>,
    layers: crate::CollisionLayers,
    one_way: crate::det::Map<r2::geometry::ColliderHandle, r2::math::Vector>,
    tile_one_way: crate::det::Set<r2::geometry::ColliderHandle>,
    drops: crate::det::Map<automata_scene::Entity, f32>,
    max_speeds: crate::det::Map<r2::dynamics::RigidBodyHandle, f32>,
    zones: super::zone_world::ZoneState,
    cars: crate::det::Map<automata_scene::Entity, super::cars::CarSlot>,
}

/// A saved 2D physics world: see [`PhysicsWorld2D::save_state`].
///
/// Opaque, cheap to clone (it's shared), and only good for the world it
/// came from.
#[derive(Clone)]
pub struct PhysicsState2D {
    saved: std::sync::Arc<Saved>,
}

impl std::fmt::Debug for PhysicsState2D {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhysicsState2D")
            .field("step", &self.saved.steps)
            .field("bodies", &self.saved.bodies.len())
            .finish_non_exhaustive()
    }
}

impl PhysicsState2D {
    /// The step number it was saved at.
    #[must_use]
    pub fn step(&self) -> u64 {
        self.saved.steps
    }
}

impl PhysicsWorld2D {
    /// How many times [`step`](Self::step) has run (restores rewind it).
    #[must_use]
    pub fn steps(&self) -> u64 {
        self.steps
    }

    /// A 64-bit fingerprint of the simulation, as
    /// [`PhysicsWorld3D::state_hash`](crate::PhysicsWorld3D::state_hash).
    #[must_use]
    pub fn state_hash(&self) -> u64 {
        let mut h = StateHasher::new();
        h.u64(self.steps);
        for (handle, body) in self.bodies.iter() {
            let (index, generation) = handle.into_raw_parts();
            h.word(index);
            h.word(generation);
            let (pos, rot, vel) = (body.translation(), body.rotation(), body.linvel());
            h.floats(&[pos.x, pos.y, rot.re, rot.im, vel.x, vel.y, body.angvel()]);
        }
        h.finish()
    }

    /// Saves the whole simulation (see [`crate::world_state`]).
    #[must_use]
    pub fn save_state(&self) -> PhysicsState2D {
        PhysicsState2D {
            saved: std::sync::Arc::new(self.save_fields()),
        }
    }

    /// Puts a saved simulation back and writes its poses to the scene's
    /// transforms (as [`PhysicsWorld3D::restore_state`](crate::PhysicsWorld3D::restore_state)).
    pub fn restore_state(&mut self, state: &PhysicsState2D, scene: &mut SceneWorld) {
        self.load_fields(&state.saved);
        self.pipeline = PhysicsPipeline::new();
        for (handle, entity) in &self.body_entities {
            let Some(body) = self.bodies.get(*handle) else {
                continue;
            };
            let pos = body.translation();
            let r = body.rotation();
            if let Ok(mut transform) = scene.get::<&mut Transform>(*entity) {
                transform.position = Vec3::new(pos.x, pos.y, transform.position.z);
                transform.rotation = Quat::from_rotation_z(crate::det::atan2(r.im, r.re));
            }
        }
    }
}
