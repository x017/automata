//! Physics components: rigid bodies, colliders, and character controllers.
//!
//! Components describe *intent*: [`RigidBody`] marks an entity for the
//! physics world, [`Collider`] gives it a shape, and
//! [`CharacterController`] makes the engine move a kinematic body with
//! slide/slope/autostep logic. The [`PhysicsWorld3D`](crate::PhysicsWorld3D)
//! synchronises them with Rapier at the start of every fixed step.
//!
//! Units are metres and seconds; positions come straight from the entity's
//! [`automata_scene::Transform`], so everything scales with the fixed timestep.

use glam::{Vec2, Vec3};

/// How a rigid body responds to forces and collisions.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum BodyType {
    /// Affected by gravity and collisions; moves freely.
    #[default]
    Dynamic,
    /// Immovable and infinite-mass; dynamic bodies bounce off it.
    Static,
    /// Moved by the game (via velocity); pushes dynamic bodies but is not
    /// itself affected by forces.
    KinematicVelocity,
    /// Moved by the game (via transform); pushes dynamic bodies.
    KinematicPosition,
}

/// How a [`CharacterController`] interacts with the world.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum CharacterMode {
    /// Collides with the world and receives collision events.
    #[default]
    Normal,
    /// Collides with the world but does not report the collisions.
    NoEvents,
    /// Passes through the world (ghost mode).
    Ghost,
}

/// Component: attach a rigid body to an entity.
///
/// The body's pose is driven from (dynamic) or by (kinematic) the entity's
/// [`automata_scene::Transform`]. Pair with a [`Collider`] on the same entity to make it
/// collide; a body without a collider still exists but cannot be hit.
///
/// ```rust
/// # use automata_physics::prelude::*;
/// let body = RigidBody::dynamic()
///     .gravity_scale(0.5)
///     .linear_damping(0.2);
/// ```
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RigidBody {
    /// How the body moves.
    pub body_type: BodyType,
    /// Multiplies world gravity. `0.0` = floating, negative = rises.
    pub gravity_scale: f32,
    /// Velocity lost per second, `0.0` disables damping.
    pub linear_damping: f32,
    /// Angular velocity lost per second.
    pub angular_damping: f32,
    /// Set to `false` to exclude this body from the simulation.
    pub enabled: bool,
    /// Keeps it from moving along world X, Y, Z (2D uses X and Y). Forces
    /// and collisions can't push it that way; a script still can.
    #[serde(default, skip_serializing_if = "none_locked")]
    pub lock_position: [bool; 3],
    /// Keeps it from turning about world X, Y, Z (2D turns only about Z):
    /// upright characters, top-down games.
    #[serde(default, skip_serializing_if = "none_locked")]
    pub lock_rotation: [bool; 3],
    /// Continuous collision detection: a fast, small body (a bullet) can't
    /// pass through a thin wall between two steps. Costs a little per body.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fast: bool,
    /// The fastest it may move (m/s); `0.0`: no limit.
    #[serde(default, skip_serializing_if = "is_zero_speed")]
    pub max_speed: f32,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's skip_serializing_if signature
fn none_locked(v: &[bool; 3]) -> bool {
    !v.iter().any(|&b| b)
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's skip_serializing_if signature
fn is_zero_speed(v: &f32) -> bool {
    *v <= 0.0
}

impl Default for RigidBody {
    fn default() -> Self {
        Self {
            body_type: BodyType::default(),
            gravity_scale: 1.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            enabled: true,
            lock_position: [false; 3],
            lock_rotation: [false; 3],
            fast: false,
            max_speed: 0.0,
        }
    }
}

impl RigidBody {
    /// A free-moving body (affected by gravity).
    #[must_use]
    pub fn dynamic() -> Self {
        Self::default()
    }

    /// An immovable body (floors, walls).
    #[must_use]
    pub fn fixed() -> Self {
        Self {
            body_type: BodyType::Static,
            ..Self::default()
        }
    }

    /// A kinematic body driven by velocity (moving platforms).
    #[must_use]
    pub fn kinematic_velocity() -> Self {
        Self {
            body_type: BodyType::KinematicVelocity,
            ..Self::default()
        }
    }

    /// A kinematic body driven by its transform.
    #[must_use]
    pub fn kinematic_position() -> Self {
        Self {
            body_type: BodyType::KinematicPosition,
            ..Self::default()
        }
    }

    /// Builder-style `gravity_scale` setter.
    #[must_use]
    pub fn gravity_scale(mut self, scale: f32) -> Self {
        self.gravity_scale = scale;
        self
    }

    /// Builder-style `linear_damping` setter.
    #[must_use]
    pub fn linear_damping(mut self, damping: f32) -> Self {
        self.linear_damping = damping;
        self
    }

    /// Builder-style `angular_damping` setter.
    #[must_use]
    pub fn angular_damping(mut self, damping: f32) -> Self {
        self.angular_damping = damping;
        self
    }

    /// Builder-style `enabled` setter.
    #[must_use]
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Builder-style `lock_position` setter (world X, Y, Z).
    #[must_use]
    pub fn locking_position(mut self, x: bool, y: bool, z: bool) -> Self {
        self.lock_position = [x, y, z];
        self
    }

    /// Builder-style `lock_rotation` setter (about world X, Y, Z).
    #[must_use]
    pub fn locking_rotation(mut self, x: bool, y: bool, z: bool) -> Self {
        self.lock_rotation = [x, y, z];
        self
    }

    /// Builder-style `fast` setter (continuous collision).
    #[must_use]
    pub fn fast(mut self, fast: bool) -> Self {
        self.fast = fast;
        self
    }

    /// Builder-style `max_speed` setter (m/s, `0.0`: no limit).
    #[must_use]
    pub fn max_speed(mut self, speed: f32) -> Self {
        self.max_speed = speed.max(0.0);
        self
    }

    /// `velocity` cut down to `max_speed` (unchanged without a limit).
    #[must_use]
    pub fn limit_speed(&self, velocity: Vec3) -> Vec3 {
        if self.max_speed > 0.0 && velocity.length_squared() > self.max_speed * self.max_speed {
            velocity.normalize_or_zero() * self.max_speed
        } else {
            velocity
        }
    }
}

/// A 2D collision shape (used by [`Collider2D`]).
///
/// Points are in the collider's own axes (around the entity's origin plus
/// the collider's offset), like a box's centre.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Shape2D {
    /// Circle with the given radius.
    Ball {
        /// Radius in metres.
        radius: f32,
    },
    /// Box with the given full extents (width, height).
    Cuboid {
        /// Full size along X and Y.
        extents: Vec2,
    },
    /// Capsule aligned with Y: rectangle of `half_height` with round caps.
    Capsule {
        /// Half the height of the rectangular part.
        half_height: f32,
        /// Radius of the caps.
        radius: f32,
    },
    /// A solid polygon through `points`, in order. Any simple outline
    /// works: a concave one is split into convex parts (see
    /// [`crate::shapes2d::convex_parts`]).
    Polygon {
        /// The corners, at least 3 (at most [`crate::shapes2d::MAX_POINTS`]).
        points: Vec<Vec2>,
    },
    /// A thin line from `a` to `b`: a slope, a ledge, a wall. It has no
    /// inside, so it's for things that don't fall (no Rigidbody, fixed or
    /// kinematic); on a dynamic body it weighs nothing.
    Segment {
        /// One end.
        a: Vec2,
        /// The other end.
        b: Vec2,
    },
    /// Thin lines joining `points`, and the last back to the first when
    /// `closed`: hills, cave walls, a race track's edge. Hollow, like
    /// [`Segment`](Self::Segment).
    Polyline {
        /// The points, at least 2.
        points: Vec<Vec2>,
        /// Joins the last point to the first.
        #[serde(default)]
        closed: bool,
    },
}

/// `1 / x`, or 1 for a scale too close to 0 to divide by.
fn inverse(x: f32) -> f32 {
    if x.abs() > 1e-6 {
        1.0 / x
    } else {
        1.0
    }
}

impl Shape2D {
    /// The shape at its entity's `scale` (X and Y), the way physics builds
    /// it: boxes and outlines stretch along each axis (a negative scale
    /// mirrors them), a circle takes the larger axis, a capsule its length
    /// from Y and its radius from X.
    #[must_use]
    pub fn scaled(&self, scale: Vec2) -> Self {
        let s = scale.abs();
        // (A mirrored outline winds the other way; physics doesn't mind.)
        let points = |points: &[Vec2]| points.iter().map(|p| *p * scale).collect::<Vec<_>>();
        match self {
            Self::Ball { radius } => Self::Ball {
                radius: radius * s.max_element(),
            },
            Self::Cuboid { extents } => Self::Cuboid {
                extents: *extents * s,
            },
            Self::Capsule {
                half_height,
                radius,
            } => Self::Capsule {
                half_height: half_height * s.y,
                radius: radius * s.x,
            },
            Self::Polygon { points: p } => Self::Polygon { points: points(p) },
            Self::Segment { a, b } => Self::Segment {
                a: *a * scale,
                b: *b * scale,
            },
            Self::Polyline { points: p, closed } => Self::Polyline {
                points: points(p),
                closed: *closed,
            },
        }
    }

    /// The shape that [`scaled`](Self::scaled) by `scale` gives this one:
    /// how a scene saved before colliders followed their entity's scale
    /// (scene files before version 2) keeps its colliders' size.
    #[must_use]
    pub fn unscaled(&self, scale: Vec2) -> Self {
        let inv = Vec2::new(inverse(scale.x), inverse(scale.y));
        match self {
            Self::Ball { radius } => Self::Ball {
                radius: radius * inverse(scale.abs().max_element()),
            },
            Self::Capsule {
                half_height,
                radius,
            } => Self::Capsule {
                half_height: half_height * inv.y.abs(),
                radius: radius * inv.x.abs(),
            },
            other => other.scaled(inv),
        }
    }

    /// The shape's display name ("Box", "Circle", "Capsule",
    /// "Polygon", "Segment", "Polyline").
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::Ball { .. } => "Circle",
            Self::Cuboid { .. } => "Box",
            Self::Capsule { .. } => "Capsule",
            Self::Polygon { .. } => "Polygon",
            Self::Segment { .. } => "Segment",
            Self::Polyline { .. } => "Polyline",
        }
    }

    /// The points of a polygon, segment (both ends) or polyline.
    #[must_use]
    pub fn points(&self) -> Option<Vec<Vec2>> {
        match self {
            Self::Polygon { points } | Self::Polyline { points, .. } => Some(points.clone()),
            Self::Segment { a, b } => Some(vec![*a, *b]),
            _ => None,
        }
    }

    /// Thin shapes (segments and polylines) have no inside and no mass.
    #[must_use]
    pub fn is_hollow(&self) -> bool {
        matches!(self, Self::Segment { .. } | Self::Polyline { .. })
    }

    /// A short reason the shape can't collide as given, if so: too few
    /// points, no area, both ends of a segment in one place.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let max = crate::shapes2d::MAX_POINTS;
        match self {
            Self::Polygon { points } => {
                if points.len() < 3 {
                    Some(format!(
                        "a polygon needs at least 3 points (it has {})",
                        points.len()
                    ))
                } else if points.len() > max {
                    Some(format!(
                        "a polygon has at most {max} points (it has {})",
                        points.len()
                    ))
                } else if crate::shapes2d::convex_parts(points).is_empty() {
                    Some("the polygon's points are all on one line".into())
                } else {
                    None
                }
            }
            Self::Segment { a, b } => (a.distance_squared(*b) <= 1e-12)
                .then(|| "the segment's ends are in the same place".into()),
            Self::Polyline { points, .. } => {
                if points.len() < 2 {
                    Some(format!(
                        "a polyline needs at least 2 points (it has {})",
                        points.len()
                    ))
                } else if points.len() > max {
                    Some(format!(
                        "a polyline has at most {max} points (it has {})",
                        points.len()
                    ))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// The smallest box around the shape, as (min, max) in its own axes.
    #[must_use]
    pub fn bounds(&self) -> (Vec2, Vec2) {
        match self {
            Self::Ball { radius } => (Vec2::splat(-radius), Vec2::splat(*radius)),
            Self::Cuboid { extents } => (-*extents * 0.5, *extents * 0.5),
            Self::Capsule {
                half_height,
                radius,
            } => {
                let h = Vec2::new(*radius, half_height + radius);
                (-h, h)
            }
            _ => {
                let points = self.points().unwrap_or_default();
                if points.is_empty() {
                    return (Vec2::ZERO, Vec2::ZERO);
                }
                points.iter().fold((points[0], points[0]), |(lo, hi), p| {
                    (lo.min(*p), hi.max(*p))
                })
            }
        }
    }
}

/// A 3D collision shape (used by [`Collider3D`]).
///
/// Every shape is in the entity's own units and follows its
/// [`Transform`](automata_scene::Transform) scale, like its mesh (see
/// [`scaled`](Self::scaled)). [`Mesh`](Self::Mesh) and
/// [`ConvexHull`](Self::ConvexHull) keep a model path, not triangles: the
/// shape is built from the model (with its import settings) when the
/// collider spawns, at the entity's scale.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Shape3D {
    /// Sphere with the given radius.
    Ball {
        /// Radius in metres.
        radius: f32,
    },
    /// Box with the given full extents (width, height, depth).
    Cuboid {
        /// Full size along each axis.
        extents: Vec3,
    },
    /// Capsule aligned with Y: cylinder of `half_height` with round caps.
    Capsule {
        /// Half the height of the cylindrical part.
        half_height: f32,
        /// Radius of the caps and cylinder.
        radius: f32,
    },
    /// A model's exact triangles. For static scenery only (no
    /// [`RigidBody`], or a static one): rays and characters hit the real
    /// surface. A moving body with a mesh collider falls back to its convex
    /// hull, since a triangle soup has no volume to give it mass.
    Mesh {
        /// Model file, relative to the asset root (like a mesh renderer's).
        /// Empty: the entity's own mesh (its model, primitive or custom
        /// triangles, such as a block converted to a mesh).
        model: String,
    },
    /// The smallest convex shape around a model's vertices: the shape to
    /// give moving bodies that a box or capsule fits badly.
    ConvexHull {
        /// Model file, relative to the asset root. Empty: the entity's
        /// own mesh.
        model: String,
    },
}

impl Shape3D {
    /// A box, ball or capsule at its entity's `scale`, the way physics
    /// builds it: a box stretches along each axis, a ball takes the largest
    /// axis, a capsule its length from Y and its radius from the larger of
    /// X and Z. Model shapes are built from the model at the scale, so they
    /// come back as they are.
    #[must_use]
    pub fn scaled(&self, scale: Vec3) -> Self {
        let s = scale.abs();
        match self {
            Self::Ball { radius } => Self::Ball {
                radius: radius * s.max_element(),
            },
            Self::Cuboid { extents } => Self::Cuboid {
                extents: *extents * s,
            },
            Self::Capsule {
                half_height,
                radius,
            } => Self::Capsule {
                half_height: half_height * s.y,
                radius: radius * s.x.max(s.z),
            },
            other => other.clone(),
        }
    }

    /// The shape that [`scaled`](Self::scaled) by `scale` gives this one:
    /// how a scene saved before colliders followed their entity's scale
    /// (scene files before version 2) keeps its colliders' size.
    #[must_use]
    pub fn unscaled(&self, scale: Vec3) -> Self {
        let s = scale.abs();
        match self {
            Self::Ball { radius } => Self::Ball {
                radius: radius * inverse(s.max_element()),
            },
            Self::Cuboid { extents } => Self::Cuboid {
                extents: *extents * Vec3::new(inverse(s.x), inverse(s.y), inverse(s.z)),
            },
            Self::Capsule {
                half_height,
                radius,
            } => Self::Capsule {
                half_height: half_height * inverse(s.y),
                radius: radius * inverse(s.x.max(s.z)),
            },
            other => other.clone(),
        }
    }

    /// The shape's display name ("Box", "Sphere", "Capsule", "Mesh",
    /// "Convex Hull").
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::Ball { .. } => "Sphere",
            Self::Cuboid { .. } => "Box",
            Self::Capsule { .. } => "Capsule",
            Self::Mesh { .. } => "Mesh",
            Self::ConvexHull { .. } => "Convex Hull",
        }
    }

    /// The model a mesh or convex-hull shape is built from.
    #[must_use]
    pub fn model(&self) -> Option<&str> {
        match self {
            Self::Mesh { model } | Self::ConvexHull { model } => Some(model),
            _ => None,
        }
    }
}

/// Component: a collider shape. Generic over [`Shape2D`]/[`Shape3D`]; use the
/// [`Collider2D`] / [`Collider3D`] aliases.
///
/// Requires a [`RigidBody`] on the same entity. Shapes are centred on the
/// entity's origin plus `offset`; use `density` to control mass and
/// `friction`/`restitution` for contact response.
///
/// ```rust
/// # use automata_physics::prelude::*;
/// let trigger = Collider3D::ball(1.0).sensor(true).density(0.0);
/// ```
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Collider<S> {
    /// The collider's shape.
    pub shape: S,
    /// Kg/m³. Sets the collider's mass via its volume.
    pub density: f32,
    /// Coulomb friction, `0.0` (ice) to `1.0+`.
    pub friction: f32,
    /// Bounciness, `0.0` (no bounce) to `1.0` (perfect).
    pub restitution: f32,
    /// Sensors detect overlaps but produce no contact response.
    pub sensor: bool,
    /// Set to `false` to disable collisions for this collider.
    pub enabled: bool,
    /// The shape's centre relative to the entity's origin, in the entity's
    /// local axes and world units (2D colliders use `x` and `y`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: [f32; 3],
    /// The collision layer it's on, by name (empty: Default). See
    /// [`crate::layers`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub layer: String,
    /// Narrows the layers it touches to these (`None`: whatever its layer
    /// touches in the scene's table).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collides_with: Option<Vec<String>>,
    /// One-way: things pass through it except when they come from this
    /// side, the direction in the entity's local axes (`[0, 1, 0]`: land
    /// on top, jump up through from below). `None`: solid from every side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub one_way: Option<[f32; 3]>,
    /// Surface speed (m/s) in the entity's local axes: what touches it is
    /// dragged along as if it moved that fast while staying put
    /// (conveyor belts, treadmills, an escalator). 2D uses `x` and `y`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub surface_speed: [f32; 3],
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's skip_serializing_if signature
fn is_zero(v: &[f32; 3]) -> bool {
    v.iter().all(|c| c.abs() <= f32::EPSILON)
}

/// Collider with a 2D shape.
pub type Collider2D = Collider<Shape2D>;
/// Collider with a 3D shape.
pub type Collider3D = Collider<Shape3D>;

/// Whether `entity`'s collider (2D or 3D) is on: it blocks, is struck by
/// shots and hit volumes, and is seen by rays. `true` for an entity with
/// no collider.
#[must_use]
pub fn solid(world: &automata_scene::SceneWorld, entity: hecs::Entity) -> bool {
    if let Ok(c) = world.get::<&Collider3D>(entity) {
        return c.enabled;
    }
    world.get::<&Collider2D>(entity).map_or(true, |c| c.enabled)
}

/// Switches `entity`'s collider (2D or 3D) on or off: a door that opens, a
/// foe that fell and is no longer in the way (`entity.solid` in scripts).
/// Physics picks the change up at its next sync. False when it has no
/// collider.
pub fn set_solid(world: &mut automata_scene::SceneWorld, entity: hecs::Entity, on: bool) -> bool {
    if let Ok(mut c) = world.get::<&mut Collider3D>(entity) {
        c.enabled = on;
        return true;
    }
    if let Ok(mut c) = world.get::<&mut Collider2D>(entity) {
        c.enabled = on;
        return true;
    }
    false
}

impl<S> Collider<S> {
    /// A collider of the given shape with default material properties.
    pub fn new(shape: S) -> Self {
        Self {
            shape,
            density: 1.0,
            friction: 0.5,
            restitution: 0.0,
            sensor: false,
            enabled: true,
            offset: [0.0; 3],
            layer: String::new(),
            collides_with: None,
            one_way: None,
            surface_speed: [0.0; 3],
        }
    }

    /// Builder-style `surface_speed` setter (m/s, local axes).
    #[must_use]
    pub fn surface_speed(mut self, speed: Vec3) -> Self {
        self.surface_speed = if speed.is_finite() {
            speed.to_array()
        } else {
            [0.0; 3]
        };
        self
    }

    /// Builder-style `one_way` setter: solid only from `direction`'s side
    /// (local axes; `None` for solid all round). A zero direction is
    /// `None`.
    #[must_use]
    pub fn one_way(mut self, direction: Option<Vec3>) -> Self {
        self.one_way = direction
            .and_then(Vec3::try_normalize)
            .map(|d| d.to_array());
        self
    }

    /// Builder-style `layer` setter (a layer name; "" is Default).
    #[must_use]
    pub fn on_layer(mut self, layer: &str) -> Self {
        self.layer = layer.trim().to_string();
        self
    }

    /// Builder-style `collides_with` setter (layer names).
    #[must_use]
    pub fn colliding_with<N: AsRef<str>>(mut self, layers: &[N]) -> Self {
        self.collides_with = Some(layers.iter().map(|s| s.as_ref().to_string()).collect());
        self
    }

    /// `(memberships, filter)` group bits in this layer table.
    #[must_use]
    pub fn layer_bits(&self, table: &crate::layers::CollisionLayers) -> (u32, u32) {
        table.bits(&self.layer, self.collides_with.as_deref())
    }

    /// Builder-style `density` setter.
    #[must_use]
    pub fn density(mut self, density: f32) -> Self {
        self.density = density;
        self
    }

    /// Builder-style `friction` setter.
    #[must_use]
    pub fn friction(mut self, friction: f32) -> Self {
        self.friction = friction;
        self
    }

    /// Builder-style `restitution` setter.
    #[must_use]
    pub fn restitution(mut self, restitution: f32) -> Self {
        self.restitution = restitution;
        self
    }

    /// Builder-style `sensor` setter.
    #[must_use]
    pub fn sensor(mut self, sensor: bool) -> Self {
        self.sensor = sensor;
        self
    }

    /// Builder-style `enabled` setter.
    #[must_use]
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Builder-style `offset` setter: moves the shape's centre away from
    /// the entity's origin.
    #[must_use]
    pub fn offset(mut self, offset: [f32; 3]) -> Self {
        self.offset = offset;
        self
    }
}

impl Collider2D {
    /// A circular collider.
    #[must_use]
    pub fn ball(radius: f32) -> Self {
        Self::new(Shape2D::Ball { radius })
    }

    /// A box collider with the given full extents.
    #[must_use]
    pub fn cuboid(x: f32, y: f32) -> Self {
        Self::new(Shape2D::Cuboid {
            extents: Vec2::new(x, y),
        })
    }

    /// A capsule collider with the given half-height and radius.
    #[must_use]
    pub fn capsule(half_height: f32, radius: f32) -> Self {
        Self::new(Shape2D::Capsule {
            half_height,
            radius,
        })
    }

    /// A polygon collider through `points` (convex or not).
    #[must_use]
    pub fn polygon(points: Vec<Vec2>) -> Self {
        Self::new(Shape2D::Polygon { points })
    }

    /// A thin line collider from `a` to `b`.
    #[must_use]
    pub fn segment(a: Vec2, b: Vec2) -> Self {
        Self::new(Shape2D::Segment { a, b })
    }

    /// Thin lines through `points`, closed into a loop or not.
    #[must_use]
    pub fn polyline(points: Vec<Vec2>, closed: bool) -> Self {
        Self::new(Shape2D::Polyline { points, closed })
    }
}

impl Collider3D {
    /// A spherical collider.
    #[must_use]
    pub fn ball(radius: f32) -> Self {
        Self::new(Shape3D::Ball { radius })
    }

    /// A box collider with the given full extents.
    #[must_use]
    pub fn cuboid(x: f32, y: f32, z: f32) -> Self {
        Self::new(Shape3D::Cuboid {
            extents: Vec3::new(x, y, z),
        })
    }

    /// A capsule collider with the given half-height and radius.
    #[must_use]
    pub fn capsule(half_height: f32, radius: f32) -> Self {
        Self::new(Shape3D::Capsule {
            half_height,
            radius,
        })
    }

    /// A collider made of a model's triangles (static scenery only; see
    /// [`Shape3D::Mesh`]).
    #[must_use]
    pub fn mesh(model: &str) -> Self {
        Self::new(Shape3D::Mesh {
            model: model.replace('\\', "/"),
        })
    }

    /// A collider shaped like the convex hull of a model's vertices.
    #[must_use]
    pub fn convex_hull(model: &str) -> Self {
        Self::new(Shape3D::ConvexHull {
            model: model.replace('\\', "/"),
        })
    }
}

/// Component: a kinematic character controller.
///
/// Every physics step the controller computes a collision-resolved movement
/// from the [`CharacterVelocity`] you set and writes the result back into the
/// entity's [`automata_scene::Transform`]. Requires a [`RigidBody`] of type
/// [`BodyType::KinematicVelocity`] (or [`BodyType::KinematicPosition`]) and
/// a [`Collider`] on the same entity.
///
/// ```rust
/// # use automata_physics::prelude::*;
/// let controller = CharacterController::new()
///     .max_slope_climb_angle(0.8)
///     .snap_to_ground(0.4);
/// ```
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CharacterController {
    /// Whether the character collides and/or reports events.
    pub mode: CharacterMode,
    /// Maximum slope angle (radians) the character can climb.
    pub max_slope_climb_angle: f32,
    /// Minimum slope angle (radians) at which the character starts sliding.
    pub min_slope_slide_angle: f32,
    /// Automatically step over obstacles up to this height (None = off).
    pub autostep_height: Option<f32>,
    /// Snap to the ground when within this distance (None = off).
    pub snap_to_ground: Option<f32>,
    /// Small gap kept between the character and its surroundings.
    pub offset: f32,
    /// Slide along surfaces when hitting them.
    pub slide: bool,
}

impl Default for CharacterController {
    fn default() -> Self {
        Self {
            mode: CharacterMode::default(),
            max_slope_climb_angle: 45.0_f32.to_radians(),
            min_slope_slide_angle: 30.0_f32.to_radians(),
            autostep_height: None,
            snap_to_ground: None,
            offset: 0.05,
            slide: true,
        }
    }
}

impl CharacterController {
    /// A controller with sensible humanoid defaults.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Builder-style `mode` setter.
    #[must_use]
    pub fn mode(mut self, mode: CharacterMode) -> Self {
        self.mode = mode;
        self
    }

    /// Builder-style `max_slope_climb_angle` setter (radians).
    #[must_use]
    pub fn max_slope_climb_angle(mut self, angle: f32) -> Self {
        self.max_slope_climb_angle = angle;
        self
    }

    /// Builder-style `min_slope_slide_angle` setter (radians).
    #[must_use]
    pub fn min_slope_slide_angle(mut self, angle: f32) -> Self {
        self.min_slope_slide_angle = angle;
        self
    }

    /// Builder-style `autostep_height` setter.
    #[must_use]
    pub fn autostep(mut self, height: f32) -> Self {
        self.autostep_height = Some(height);
        self
    }

    /// Builder-style `snap_to_ground` setter.
    #[must_use]
    pub fn snap_to_ground(mut self, distance: f32) -> Self {
        self.snap_to_ground = Some(distance);
        self
    }

    /// Builder-style `offset` setter.
    #[must_use]
    pub fn offset(mut self, offset: f32) -> Self {
        self.offset = offset;
        self
    }

    /// Builder-style `slide` setter.
    #[must_use]
    pub fn slide(mut self, slide: bool) -> Self {
        self.slide = slide;
        self
    }
}

/// Component: something outside this machine moves the entity (it's a
/// network copy of another player's object, see `automata_core::net`).
/// Its body follows its [`automata_scene::Transform`] like a
/// [`BodyType::KinematicPosition`] body whatever its own type, and a
/// character controller doesn't move it. Removing the marker gives the
/// body its own type back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Remote;

/// Component: velocity applied to a kinematic character controller.
///
/// Set this from your game logic; the physics world consumes it, resolves
/// collisions, and writes the result to the [`automata_scene::Transform`]. The value is
/// *not* cleared automatically — set it every frame.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct CharacterVelocity {
    /// Desired velocity in metres per second.
    pub velocity: Vec3,
}

impl CharacterVelocity {
    /// Velocity of `v` metres per second.
    #[must_use]
    pub fn new(velocity: Vec3) -> Self {
        Self { velocity }
    }
}

/// Whether game code should see a character as standing, given whether
/// the last physics step found it `grounded` and the velocity its script
/// has asked for since.
///
/// Physics steps at a fixed rate, but scripts run every drawn frame, so on
/// a screen faster than the physics rate (120, 144, 240 Hz) several frames
/// can pass between two steps. A script that jumps (`vy = JUMP` while
/// grounded) would read the old "grounded" again on the next frame, before
/// any step has moved the character, and put it back on the ground
/// (`vy = -2`): the jump was lost. A character asked to move up has left the
/// ground, so it isn't standing, whatever the last step found.
#[must_use]
pub fn standing(grounded: bool, velocity: Option<&CharacterVelocity>) -> bool {
    grounded && velocity.is_none_or(|v| v.velocity.y <= 0.0)
}

/// How far above the ground a standing character walks, as a share of its
/// controller's offset (the gap it keeps from what it touches): see
/// [`press_onto_ground`].
pub(crate) const WALK_LIFT: f32 = 1.0;

/// The extra distance below the offset at which a character still counts
/// as standing (Rapier's own "ground prediction").
pub(crate) const GROUND_MARGIN: f32 = 0.05;

/// Where a standing character's press down ends: `(rise, grounded)`, or
/// `None` to leave it to Rapier's controller (the ground below is too
/// steep to stand on: it slides).
///
/// A standing character (grounded, not jumping) moves in three parts: up
/// by its offset, a level walk, then down onto the ground, here. Scripts
/// keep it down with a downward speed (`vy = -2`), and given that in one
/// move, Rapier's controller lost speed three ways. On level ground it has
/// no sideways direction to split the move along, so rounding decided
/// whether the walk survived, and on many steps it was dropped. It counts
/// anything within its offset as a hit, so where two floor pieces meet
/// (tiles, blocks, modular kits) the next one's edge read as a wall. And
/// walking up gentle slopes cost a third of the speed. The character crept
/// along in fits: it felt like heavy friction. Pressing straight down had
/// its own fault: a character a hair inside its offset was swept straight
/// through the floor, a step at a time.
///
/// So the walk happens a little higher, out of reach of the floor and its
/// seams, while walls and slopes still stop or lift it (the old "step up,
/// move, step down"). And instead of sweeping down, the press measures how
/// far the ground is below (`ground`: its distance and slope angle) and
/// puts the character its `offset` above it, lifting it out if it had
/// sunk in. It comes down by `drop` (negative) at most, or by `snap` when
/// the controller snaps to the ground.
#[must_use]
pub(crate) fn press_onto_ground(
    ground: Option<(f32, f32)>,
    drop: f32,
    offset: f32,
    snap: Option<f32>,
    max_climb: f32,
) -> Option<(f32, bool)> {
    match ground {
        Some((_, angle)) if angle > max_climb => None,
        Some((distance, _)) if distance - offset <= (-drop).max(snap.unwrap_or(0.0)) => {
            Some((offset - distance, true))
        }
        Some((distance, _)) => Some((drop, distance + drop <= offset + GROUND_MARGIN)),
        None => Some((drop, false)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_standing_character_is_put_its_offset_above_the_ground() {
        let flat = 0.0;
        let steep = 1.0;
        // Ground 0.08 below, offset 0.05: down 0.03, standing.
        let (rise, grounded) =
            press_onto_ground(Some((0.08, flat)), -0.1, 0.05, None, 0.78).unwrap();
        assert!((rise + 0.03).abs() < 1e-6 && grounded);
        // Sunk into it: lifted out.
        let (rise, grounded) =
            press_onto_ground(Some((0.0, flat)), -0.1, 0.05, None, 0.78).unwrap();
        assert!((rise - 0.05).abs() < 1e-6 && grounded);
        // Further than its drop: it falls by the drop, unless it snaps.
        let (rise, grounded) =
            press_onto_ground(Some((0.25, flat)), -0.1, 0.05, None, 0.78).unwrap();
        assert!((rise + 0.1).abs() < 1e-6 && !grounded);
        let (rise, grounded) =
            press_onto_ground(Some((0.25, flat)), -0.1, 0.05, Some(0.3), 0.78).unwrap();
        assert!((rise + 0.2).abs() < 1e-6 && grounded);
        // Nothing below: it falls.
        assert_eq!(
            press_onto_ground(None, -0.1, 0.05, Some(0.3), 0.78),
            Some((-0.1, false))
        );
        // Too steep to stand on: left to Rapier.
        assert_eq!(
            press_onto_ground(Some((0.05, steep)), -0.1, 0.05, None, 0.78),
            None
        );
    }

    #[test]
    fn rigid_body_builders() {
        let body = RigidBody::dynamic().gravity_scale(0.5).linear_damping(0.1);
        assert_eq!(body.body_type, BodyType::Dynamic);
        assert!((body.gravity_scale - 0.5).abs() < f32::EPSILON);
        assert_eq!(RigidBody::fixed().body_type, BodyType::Static);
        assert_eq!(
            RigidBody::kinematic_position().body_type,
            BodyType::KinematicPosition
        );
    }

    #[test]
    fn collider_builders() {
        let collider = Collider3D::ball(0.5).density(2.0).sensor(true);
        assert_eq!(collider.shape, Shape3D::Ball { radius: 0.5 });
        assert!((collider.density - 2.0).abs() < f32::EPSILON);
        assert!(collider.sensor);

        let cuboid = Collider2D::cuboid(1.0, 2.0);
        assert_eq!(
            cuboid.shape,
            Shape2D::Cuboid {
                extents: Vec2::new(1.0, 2.0)
            }
        );
    }

    #[test]
    fn character_controller_builders() {
        let controller = CharacterController::new()
            .max_slope_climb_angle(0.8)
            .snap_to_ground(0.4)
            .autostep(0.3);
        assert!((controller.max_slope_climb_angle - 0.8).abs() < f32::EPSILON);
        assert_eq!(controller.snap_to_ground, Some(0.4));
        assert_eq!(controller.autostep_height, Some(0.3));
        assert_eq!(controller.mode, CharacterMode::Normal);
    }

    #[test]
    fn shapes_scale_and_unscale_back() {
        let scale = Vec3::new(2.0, -3.0, 0.5);
        for shape in [
            Shape3D::Cuboid {
                extents: Vec3::new(1.0, 2.0, 3.0),
            },
            Shape3D::Ball { radius: 0.5 },
            Shape3D::Capsule {
                half_height: 0.6,
                radius: 0.3,
            },
        ] {
            let back = shape.scaled(scale).unscaled(scale);
            assert_eq!(format!("{back:.4?}"), format!("{shape:.4?}"));
        }
        assert_eq!(
            Shape3D::Capsule {
                half_height: 1.0,
                radius: 1.0
            }
            .scaled(scale),
            Shape3D::Capsule {
                half_height: 3.0,
                radius: 2.0
            }
        );
        let mesh = Shape3D::Mesh {
            model: "a.glb".into(),
        };
        assert_eq!(mesh.scaled(scale), mesh);
        let flat = Vec2::new(-2.0, 4.0);
        let poly = Shape2D::Polygon {
            points: vec![Vec2::ZERO, Vec2::X, Vec2::Y],
        };
        assert_eq!(
            poly.scaled(flat),
            Shape2D::Polygon {
                points: vec![Vec2::ZERO, Vec2::new(-2.0, 0.0), Vec2::new(0.0, 4.0)]
            }
        );
        assert_eq!(poly.scaled(flat).unscaled(flat), poly);
        assert_eq!(
            Shape2D::Ball { radius: 1.0 }.scaled(flat),
            Shape2D::Ball { radius: 4.0 }
        );
    }
}
