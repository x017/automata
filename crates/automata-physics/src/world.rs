//! Shared physics-world types: ray hits, filters, character moves, ticks.

use automata_scene::Entity;
use glam::{Quat, Vec2, Vec3};

use crate::events::{ContactForce, PhysicsEvent};

/// A ray hit: which entity was hit, where, and with what normal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit {
    /// The entity whose collider was hit.
    pub entity: Entity,
    /// World-space point of impact.
    pub point: Vec3,
    /// World-space surface normal at the impact point.
    pub normal: Vec3,
    /// Distance from the ray origin to the impact point.
    pub distance: f32,
}

/// A shape that sweeps or overlaps the 3D world in a query (see
/// [`ColliderSnapshot::cast_shape`](crate::ColliderSnapshot::cast_shape)).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum QueryShape3D {
    /// A ball.
    Sphere {
        /// Radius.
        radius: f32,
    },
    /// A box, turned by `rotation`.
    Box {
        /// Half the size along each local axis.
        half_extents: Vec3,
        /// Its turn in the world.
        rotation: Quat,
    },
}

/// A shape that sweeps or overlaps the 2D world in a query (see
/// [`ColliderSnapshot2D::cast_shape`](crate::ColliderSnapshot2D::cast_shape)).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum QueryShape2D {
    /// A circle.
    Circle {
        /// Radius.
        radius: f32,
    },
    /// A rectangle, turned by `angle`.
    Box {
        /// Half the width and height.
        half_extents: Vec2,
        /// Counter-clockwise turn in radians.
        angle: f32,
    },
}

/// A query shape for either world, as scripts name them: `"sphere"`
/// (`size` = `[radius]`), `"box"` (`[x, y, z]` half sizes, turned by the
/// XYZ Euler `rotation` in radians), `"circle"` (`[radius]`) or `"box2d"`
/// (`[x, y]` half sizes, turned by `rotation`'s Z).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum QueryShape {
    /// Asks the 3D world.
    World3D(QueryShape3D),
    /// Asks the 2D world.
    World2D(QueryShape2D),
}

impl QueryShape {
    /// The shape a script named, or `None` for an unknown kind or the
    /// wrong number of sizes.
    #[must_use]
    pub fn from_parts(kind: &str, size: &[f32], rotation: [f32; 3]) -> Option<Self> {
        let [rx, ry, rz] = rotation;
        Some(match (kind, size) {
            ("sphere", &[radius]) => Self::World3D(QueryShape3D::Sphere { radius }),
            ("box", &[x, y, z]) => Self::World3D(QueryShape3D::Box {
                half_extents: Vec3::new(x, y, z),
                rotation: Quat::from_euler(glam::EulerRot::XYZ, rx, ry, rz),
            }),
            ("circle", &[radius]) => Self::World2D(QueryShape2D::Circle { radius }),
            ("box2d", &[x, y]) => Self::World2D(QueryShape2D::Box {
                half_extents: Vec2::new(x, y),
                angle: rz,
            }),
            _ => return None,
        })
    }
}

/// What to include/exclude in a raycast or shape cast.
#[derive(Debug, Clone, Default)]
pub struct RayFilter {
    /// Skip colliders flagged as sensors.
    pub exclude_sensors: bool,
    /// Skip the colliders of this entity (e.g. the shooter).
    pub exclude_entity: Option<Entity>,
    /// Only report "solid" contacts (not sensors, not back-faces).
    pub solid: bool,
    /// Only see colliders on these layers, by name (`None`: every layer).
    pub layers: Option<Vec<String>>,
}

impl RayFilter {
    /// A filter that hits everything.
    #[must_use]
    pub fn everything() -> Self {
        Self::default()
    }

    /// A filter that skips sensors.
    #[must_use]
    pub fn no_sensors() -> Self {
        Self {
            exclude_sensors: true,
            ..Self::default()
        }
    }

    /// Skip the given entity (e.g. the character casting the ray).
    #[must_use]
    pub fn excluding(mut self, entity: Entity) -> Self {
        self.exclude_entity = Some(entity);
        self
    }

    /// Only see colliders on these layers.
    #[must_use]
    pub fn on_layers<S: AsRef<str>>(mut self, layers: &[S]) -> Self {
        self.layers = Some(layers.iter().map(|s| s.as_ref().to_string()).collect());
        self
    }
}

/// The outcome of moving a character controller one step.
#[derive(Debug, Default)]
pub struct CharacterMove {
    /// The displacement actually applied (collision-resolved).
    pub translation: Vec3,
    /// Whether the character is standing on the ground.
    pub grounded: bool,
    /// Whether the character is sliding down a too-steep slope.
    pub sliding: bool,
    /// Entities the character collided with during the move.
    pub collisions: Vec<Entity>,
}

/// The result of stepping the world for one fixed tick.
#[derive(Debug, Default)]
pub struct PhysicsTick {
    /// Collision start/stop events.
    pub collisions: Vec<PhysicsEvent>,
    /// Contact-force events (forces over the configured threshold).
    pub contact_forces: Vec<ContactForce>,
    /// Bodies that hit water hard enough to splash this step.
    pub splashes: Vec<WaterSplash>,
    /// Entities whose [`crate::Joint`] snapped this step (past its
    /// `break_force`).
    pub broken_joints: Vec<Entity>,
    /// What active hit volumes touched this step (L1a).
    pub hits: Vec<crate::hit_volume::HitEvent>,
    /// What shots touched this step (L1c).
    pub projectile_hits: Vec<crate::projectile::ProjectileHit>,
}

/// Something hitting water hard enough to splash.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaterSplash {
    /// Where, on the surface.
    pub position: glam::Vec3,
    /// How fast it was going down (m/s).
    pub speed: f32,
    /// The radius of its footprint in the water (m).
    pub radius: f32,
}

pub(crate) fn entity_to_user_data(entity: Entity) -> u128 {
    u128::from(entity.to_bits().get())
}

pub(crate) fn user_data_to_entity(bits: u128) -> Option<Entity> {
    Entity::from_bits(u64::try_from(bits).ok()?)
}
