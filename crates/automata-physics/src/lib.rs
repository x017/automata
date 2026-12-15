//! Physics for AUTOMATA, built on [Rapier](https://rapier.rs).
//!
//! Phase 6: rigid bodies, colliders, collision events, raycasts, shape
//! casts, and kinematic character controllers — in both 2D and 3D.
//!
//! # Model
//!
//! The physics world mirrors the ECS scene:
//!
//! - Add a [`RigidBody`] (and optionally a [`Collider2D`]/[`Collider3D`]) to
//!   an entity to make it physical.
//! - The engine syncs the world from the scene, steps it at the fixed
//!   timestep, and writes the resulting [`automata_scene::Transform`]s back.
//! - Collision events arrive on the event bus as [`PhysicsEvent`]; contact
//!   forces as [`ContactForce`].
//! - Queries ([`PhysicsWorld3D::cast_ray`], [`PhysicsWorld3D::cast_shape`])
//!   and character controllers ([`CharacterController`] +
//!   [`CharacterVelocity`]) work in both dimensions, and a
//!   [`CharacterMotor`] walks and jumps a character as a player moves.
//!
//! The world itself is engine-side: game scripts never see Rapier types.
//!
//! # Example
//!
//! ```rust
//! use automata_physics::prelude::*;
//! use automata_scene::{SceneWorld, Transform};
//!
//! let mut scene = SceneWorld::new();
//! let floor = scene.spawn((
//!     Transform::from_position(glam::Vec3::new(0.0, 0.0, 0.0)),
//!     RigidBody::fixed(),
//!     Collider3D::cuboid(10.0, 1.0, 10.0),
//! ));
//! let ball = scene.spawn((
//!     Transform::from_position(glam::Vec3::new(0.0, 5.0, 0.0)),
//!     RigidBody::dynamic(),
//!     Collider3D::ball(0.5),
//! ));
//!
//! let mut physics = PhysicsWorld3D::new();
//! physics.sync_from_scene(&mut scene);
//! let tick = physics.step(&mut scene, 1.0 / 60.0);
//! assert!(tick.collisions.is_empty()); // ball still falling
//! ```

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod components;
pub mod debug;
pub mod det;
pub mod determinism;
pub mod events;
pub mod grass;
pub mod hit_volume;
pub mod hit_volume_draw;
pub mod joint;
pub mod layers;
pub mod model_shape;
pub mod motor;
pub mod one_way;
pub mod particles;
pub mod projectile;
pub mod ripples;
pub mod shapes2d;
pub mod smoothing;
pub mod vehicle;
pub mod world;
pub mod world2d_impl;
pub mod world3d_impl;
pub mod world_state;
pub mod zones;

pub use components::{
    set_solid, solid, standing, BodyType, CharacterController, CharacterMode, CharacterVelocity,
    Collider, Collider2D, Collider3D, Remote, RigidBody, Shape2D, Shape3D,
};
pub use debug::{record_debug_lines, DebugBody, DebugLine, DebugLines};
pub use events::{ContactForce, PhysicsEvent};
pub use grass::record_grass_pushers;
pub use hit_volume::{
    HitEvent, HitReport, HitShape, HitVolume, HitVolumeEdit, HitVolumeState, RECENT_HITS,
};
pub use hit_volume_draw::{
    add_hit_volume_lines, hit_shape_outline, HIT_ACTIVE_COLOR, HIT_RESTING_COLOR,
};
pub use joint::{Joint, JointEdit, JointKind, JointMotor, JointState};
pub use layers::{CollisionLayers, DEFAULT_LAYER, MAX_LAYERS};
pub use model_shape::{auto_model_shape, box_fill, collider_problem};
pub use motor::{CharacterMotor, MotorContact, MotorEdit};
pub use one_way::DropThrough;
pub use particles::simulate_particles;
pub use projectile::{
    clear_projectiles, fire_projectiles, fire_projectiles_with, live_counts, live_projectiles,
    live_shots, FireRequest, FlightPhase, OnContact, Projectile, ProjectileEdit, ProjectileFlight,
    ProjectileHit, ProjectileSource, ShotSpawner, MAX_PROJECTILES,
};
pub use smoothing::{MotionSmoothing, PhysicsSettings};
pub use vehicle::{
    default_inputs, pose_wheels, Vehicle, VehicleEdit, VehicleState, Wheel, WheelState,
};
pub use world::{
    CharacterMove, PhysicsTick, QueryShape, QueryShape2D, QueryShape3D, RayFilter, RayHit,
    WaterSplash,
};
pub use world2d_impl::{ColliderSnapshot2D, PhysicsState2D, PhysicsWorld2D};
pub use world3d_impl::{ColliderSnapshot, PhysicsState3D, PhysicsWorld3D, WorldShape};
pub use world_state::{combine_hashes, hash_hex, world_hash};
pub use zones::{Falloff, ForceZone, ZoneEdit, ZoneKind};

/// Everything you need to use physics: `use automata_physics::prelude::*`.
pub mod prelude {
    pub use crate::components::{
        BodyType, CharacterController, CharacterMode, CharacterVelocity, Collider, Collider2D,
        Collider3D, Remote, RigidBody, Shape2D, Shape3D,
    };
    pub use crate::events::{ContactForce, PhysicsEvent};
    pub use crate::joint::{Joint, JointEdit, JointKind, JointMotor, JointState};
    pub use crate::layers::CollisionLayers;
    pub use crate::motor::CharacterMotor;
    pub use crate::smoothing::{MotionSmoothing, PhysicsSettings};
    pub use crate::vehicle::{Vehicle, VehicleState, Wheel};
    pub use crate::world::{
        CharacterMove, PhysicsTick, QueryShape, QueryShape2D, QueryShape3D, RayFilter, RayHit,
        WaterSplash,
    };
    pub use crate::world2d_impl::{ColliderSnapshot2D, PhysicsWorld2D};
    pub use crate::world3d_impl::{ColliderSnapshot, PhysicsWorld3D, WorldShape};
}
