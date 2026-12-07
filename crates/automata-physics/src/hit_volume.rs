//! L1a: hit volumes, shapes that are only **active** for part of an
//! animation (a swing, a kick, a stomp) or while a hazard is switched on.
//!
//! A [`HitVolume`] sits on an entity, often one attached to a bone (a fist,
//! a sword in a hand). It isn't a collider: nothing bumps into it and it
//! weighs nothing. While it's active, every physics step sweeps it from
//! where it was last step to where it is now, in small enough moves that a
//! fast swing can't skip past anything, and reports each entity it touches
//! **once per activation** as a [`HitReport`]: the entity, the point, the
//! direction the volume was moving and the volume's name. A game decides
//! what a hit means (damage, a ball kicked, a switch pressed); the engine
//! only says what was touched.
//!
//! It switches on and off from:
//!
//! - its `active` flag, which scripts set (`entity.hit_volume.active`) and
//!   keyframe clips key (`hit_volume.active`);
//! - animation events: `on_event` switches it on and `off_event` off. They
//!   come from the nearest animated model: the entity's own, else the one
//!   it's attached to (or its parent's). One switched on by an event goes
//!   off by itself if that clip stops playing before `off_event`, so a
//!   swing cut short by another animation doesn't leave it on.
//!
//! Collision layers decide what it can touch, as for colliders: it sits on
//! `layer` and touches what that layer touches, narrowed by
//! `collides_with`. It never touches the entity it belongs to, or anything
//! else on the same owner: what it's attached to (or parented under), up
//! to the top, and everything attached to that. Trigger colliders are
//! skipped unless `sensors` is set.

use glam::{Mat4, Quat, Vec3};
use hecs::Entity;

use automata_scene::{bone_frame, Animator, Attachment, Parent, SceneWorld, Transform};

/// How many recent hits a volume keeps for scripts to read.
pub const RECENT_HITS: usize = 16;

/// The most sub-steps one sweep takes (a very fast, small volume gives
/// up some precision rather than a lot of time).
pub const MAX_SUBSTEPS: u32 = 24;

/// A hit volume's shape, in the entity's own axes (scaled by its scale).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum HitShape {
    /// A ball.
    Sphere {
        /// Radius in metres.
        radius: f32,
    },
    /// A box.
    Box {
        /// Full size along each axis.
        extents: [f32; 3],
    },
    /// A capsule along the entity's Y axis (a limb, a blade).
    Capsule {
        /// Half the length of the straight part.
        half_height: f32,
        /// Radius of the caps and the straight part.
        radius: f32,
    },
}

impl Default for HitShape {
    fn default() -> Self {
        Self::Sphere { radius: 0.3 }
    }
}

impl HitShape {
    /// Every kind's name, in the Inspector's order.
    pub const NAMES: [&'static str; 3] = ["sphere", "box", "capsule"];

    /// The kind's name (`"sphere"`, `"box"`, `"capsule"`).
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Sphere { .. } => "sphere",
            Self::Box { .. } => "box",
            Self::Capsule { .. } => "capsule",
        }
    }

    /// This shape as the kind called `name`, keeping its size as well as
    /// it can (`None` for an unknown name).
    #[must_use]
    pub fn as_kind(&self, name: &str) -> Option<Self> {
        let r = self.reach().max(0.01);
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "sphere" => match *self {
                Self::Sphere { radius } | Self::Capsule { radius, .. } => Self::Sphere { radius },
                Self::Box { .. } => Self::Sphere { radius: r },
            },
            "box" => match *self {
                Self::Box { extents } => Self::Box { extents },
                Self::Sphere { radius } => Self::Box {
                    extents: [radius * 2.0; 3],
                },
                Self::Capsule {
                    half_height,
                    radius,
                } => Self::Box {
                    extents: [radius * 2.0, (half_height + radius) * 2.0, radius * 2.0],
                },
            },
            "capsule" => match *self {
                Self::Capsule { .. } => *self,
                Self::Sphere { radius } => Self::Capsule {
                    half_height: radius,
                    radius,
                },
                Self::Box { extents } => Self::Capsule {
                    half_height: (extents[1] / 2.0 - extents[0].max(extents[2]) / 2.0).max(0.0),
                    radius: extents[0].max(extents[2]) / 2.0,
                },
            },
            _ => return None,
        })
    }

    /// How far the shape reaches from its centre (its bounding sphere).
    #[must_use]
    pub fn reach(&self) -> f32 {
        match *self {
            Self::Sphere { radius } => radius,
            Self::Box { extents } => Vec3::from_array(extents).length() / 2.0,
            Self::Capsule {
                half_height,
                radius,
            } => half_height + radius,
        }
    }

    /// Its thinnest part: half the smallest size (how far it can move
    /// between two checks without leaving a gap).
    #[must_use]
    pub fn thinnest(&self) -> f32 {
        match *self {
            Self::Sphere { radius } | Self::Capsule { radius, .. } => radius,
            Self::Box { extents } => extents[0].min(extents[1]).min(extents[2]) / 2.0,
        }
    }

    /// The shape scaled by `scale` (absolute values; a capsule's radius by
    /// the larger of X and Z).
    #[must_use]
    pub fn scaled(&self, scale: Vec3) -> Self {
        let s = scale.abs();
        match *self {
            Self::Sphere { radius } => Self::Sphere {
                radius: radius * s.max_element(),
            },
            Self::Box { extents } => Self::Box {
                extents: (Vec3::from_array(extents) * s).to_array(),
            },
            Self::Capsule {
                half_height,
                radius,
            } => Self::Capsule {
                half_height: half_height * s.y,
                radius: radius * s.x.max(s.z),
            },
        }
    }

    /// What's wrong with the size, if anything (for `automata check` and
    /// the Inspector).
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        let ok = |v: f32| v.is_finite() && v > 0.0;
        match *self {
            Self::Sphere { radius } if !ok(radius) => Some("its radius must be above 0"),
            Self::Box { extents } if !extents.iter().all(|v| ok(*v)) => {
                Some("every side of its box must be above 0")
            }
            Self::Capsule {
                half_height,
                radius,
            } if !ok(radius) || !half_height.is_finite() || half_height < 0.0 => {
                Some("its capsule needs a radius above 0 and a height from 0")
            }
            _ => None,
        }
    }
}

/// Component: a shape that reports what it touches while it's active
/// (see the [module docs](self)).
///
/// ```rust
/// # use automata_physics::{HitShape, HitVolume};
/// let fist = HitVolume::sphere(0.15).named("fist").events("punch_on", "punch_off");
/// assert!(!fist.active);
/// assert_eq!(fist.shape, HitShape::Sphere { radius: 0.15 });
/// ```
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct HitVolume {
    /// Reported with each hit, so a script can tell its volumes apart
    /// (empty: the entity's name).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Its shape.
    pub shape: HitShape,
    /// Where its centre is in the entity's space.
    #[serde(skip_serializing_if = "is_zero")]
    pub offset: [f32; 3],
    /// On now: scripts, keyframe clips and animation events switch it.
    /// Saved on, it starts on (a hazard that's live from the start).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub active: bool,
    /// The animation event that switches it on (empty: none).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub on_event: String,
    /// The animation event that switches it off (empty: none).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub off_event: String,
    /// The collision layer it's on (empty: Default).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub layer: String,
    /// Only touch these layers (`None`: whatever its layer touches).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collides_with: Option<Vec<String>>,
    /// Also touch trigger colliders.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sensors: bool,
    /// Bumped by [`HitVolumeEdit::restart`]: each bump starts a new
    /// activation (everything can be hit again). Not saved.
    #[serde(skip)]
    pub restarts: u32,
}

fn is_zero(v: &[f32; 3]) -> bool {
    v.iter().all(|x| *x == 0.0)
}

impl Default for HitVolume {
    fn default() -> Self {
        Self::sphere(0.3)
    }
}

impl HitVolume {
    /// An inactive ball of `radius` metres.
    #[must_use]
    pub fn sphere(radius: f32) -> Self {
        Self::with_shape(HitShape::Sphere { radius })
    }

    /// An inactive box of full size `extents`.
    #[must_use]
    pub fn cuboid(extents: [f32; 3]) -> Self {
        Self::with_shape(HitShape::Box { extents })
    }

    /// An inactive capsule along Y.
    #[must_use]
    pub fn capsule(half_height: f32, radius: f32) -> Self {
        Self::with_shape(HitShape::Capsule {
            half_height,
            radius,
        })
    }

    /// An inactive volume of `shape`.
    #[must_use]
    pub fn with_shape(shape: HitShape) -> Self {
        Self {
            name: String::new(),
            shape,
            offset: [0.0; 3],
            active: false,
            on_event: String::new(),
            off_event: String::new(),
            layer: String::new(),
            collides_with: None,
            sensors: false,
            restarts: 0,
        }
    }

    /// Builder-style name.
    #[must_use]
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// Builder-style animation events that switch it on and off.
    #[must_use]
    pub fn events(mut self, on: impl Into<String>, off: impl Into<String>) -> Self {
        self.on_event = on.into();
        self.off_event = off.into();
        self
    }

    /// Builder-style offset.
    #[must_use]
    pub fn at(mut self, offset: Vec3) -> Self {
        self.offset = offset.to_array();
        self
    }

    /// Builder-style `active`.
    #[must_use]
    pub fn active(mut self, on: bool) -> Self {
        self.active = on;
        self
    }

    /// Builder-style `layer` (a layer name; "" is Default).
    #[must_use]
    pub fn on_layer(mut self, layer: &str) -> Self {
        self.layer = layer.trim().to_string();
        self
    }

    /// Builder-style `collides_with` (layer names).
    #[must_use]
    pub fn colliding_with<S: AsRef<str>>(mut self, layers: &[S]) -> Self {
        self.collides_with = Some(layers.iter().map(|s| s.as_ref().to_string()).collect());
        self
    }
}

/// A script's change to a [`HitVolume`] while the game runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HitVolumeEdit {
    /// Switch it on or off.
    pub active: Option<bool>,
    /// Start a new activation: switch it on, and everything it already
    /// hit can be hit again (the second swing of a combo).
    pub restart: bool,
}

impl HitVolumeEdit {
    /// Applies the edit.
    pub fn apply(&self, volume: &mut HitVolume) {
        if let Some(on) = self.active {
            volume.active = on;
        }
        if self.restart {
            volume.active = true;
            volume.restarts = volume.restarts.wrapping_add(1);
        }
    }
}

/// One thing a hit volume touched.
#[derive(Debug, Clone, PartialEq)]
pub struct HitReport {
    /// Counts up from 1 per volume, so a reader can take each hit once.
    pub seq: u64,
    /// The entity touched.
    pub other: Entity,
    /// Where (on the touched collider, in the world).
    pub point: Vec3,
    /// Which way the volume was moving, unit length (from its centre
    /// toward the point when it was still; zero when both are unknown).
    pub direction: Vec3,
    /// The volume's name (its entity's name when unnamed).
    pub volume: String,
}

/// A hit from one physics step: the entity whose volume hit and the
/// report (also kept in its [`HitVolumeState`]).
#[derive(Debug, Clone, PartialEq)]
pub struct HitEvent {
    /// The entity with the [`HitVolume`].
    pub entity: Entity,
    /// What it touched.
    pub hit: HitReport,
}

/// Component the physics world keeps next to a [`HitVolume`]: how many
/// activations it has had and its latest hits. Not saved.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HitVolumeState {
    /// Activations so far (each time it switches on, or restarts).
    pub activations: u32,
    /// The latest [`RECENT_HITS`] hits, oldest first.
    pub hits: Vec<HitReport>,
    /// The last hit's `seq`.
    pub seq: u64,
    /// Whether it was active at the last step.
    pub(crate) was_active: bool,
    /// The restarts seen.
    pub(crate) restarts: u32,
    /// Where the entity was at the last step of this activation.
    pub(crate) last: Option<(Vec3, Quat)>,
    /// What this activation has hit.
    pub(crate) touched: Vec<Entity>,
    /// The animated entity whose events it follows, and the last event
    /// seen from it.
    pub(crate) events_from: Option<(Entity, u64)>,
    /// The clip playing when an event switched it on.
    pub(crate) on_clip: Option<String>,
}

impl HitVolumeState {
    /// Whether it's on now (as of the last step).
    #[must_use]
    pub fn active(&self) -> bool {
        self.was_active
    }

    /// Keeps a hit (dropping the oldest past [`RECENT_HITS`]).
    pub(crate) fn push(&mut self, mut hit: HitReport) -> HitReport {
        self.seq += 1;
        hit.seq = self.seq;
        if self.hits.len() >= RECENT_HITS {
            self.hits.remove(0);
        }
        self.hits.push(hit.clone());
        hit
    }
}

/// The entity `entity` belongs to: what it's attached to or parented
/// under, all the way up.
#[must_use]
pub fn owner_root(world: &SceneWorld, entity: Entity) -> Entity {
    let mut at = entity;
    for _ in 0..32 {
        let up = world
            .get::<&Attachment>(at)
            .ok()
            .and_then(|a| a.resolved())
            .or_else(|| world.get::<&Parent>(at).ok().map(|p| p.0));
        match up {
            Some(next) if next != at && world.contains(next) => at = next,
            _ => break,
        }
    }
    at
}

/// Where `entity` is in the world (position, rotation, scale), as fresh
/// as can be: an attached entity is placed on its bone's pose now (the
/// animation and the body it follows as of this step), a child from its
/// parents' transforms.
#[must_use]
pub fn world_pose(world: &SceneWorld, entity: Entity) -> Option<(Vec3, Quat, Vec3)> {
    let m = placed(world, entity, 0)?;
    let (s, r, p) = m.to_scale_rotation_translation();
    Some((p, r.normalize(), s))
}

fn placed(world: &SceneWorld, entity: Entity, depth: usize) -> Option<Mat4> {
    let own = world.get::<&Transform>(entity).ok()?.to_matrix();
    if depth > 16 {
        return Some(own);
    }
    if let Ok(a) = world.get::<&Attachment>(entity) {
        let offset = a.offset.to_matrix();
        let Some(target) = a.resolved().filter(|t| *t != entity) else {
            return Some(own);
        };
        let base = placed(world, target, depth + 1).unwrap_or(Mat4::IDENTITY);
        let (_, r, p) = base.to_scale_rotation_translation();
        let frame = bone_frame(world, target, &a.bone).unwrap_or(Mat4::IDENTITY);
        return Some(Mat4::from_rotation_translation(r.normalize(), p) * frame * offset);
    }
    match world.get::<&Parent>(entity).ok().map(|p| p.0) {
        Some(parent) if parent != entity => {
            Some(placed(world, parent, depth + 1).unwrap_or(Mat4::IDENTITY) * own)
        }
        _ => Some(own),
    }
}

/// Whether a volume on `entity` plays in the 2D world: it, or what it
/// belongs to ([`owner_root`]), has a 2D collider or is a sprite.
#[must_use]
pub fn is_flat(world: &SceneWorld, entity: Entity) -> bool {
    let flat = |e: Entity| {
        world.satisfies::<&crate::Collider2D>(e) || world.satisfies::<&automata_scene::Sprite2D>(e)
    };
    flat(entity) || flat(owner_root(world, entity))
}

/// The nearest animated entity whose events a volume on `entity`
/// follows: its own, else what it's attached to or parented under.
fn animated(world: &SceneWorld, entity: Entity) -> Option<Entity> {
    let mut at = entity;
    for _ in 0..32 {
        if world.satisfies::<&Animator>(at) {
            return Some(at);
        }
        let up = world
            .get::<&Attachment>(at)
            .ok()
            .and_then(|a| a.resolved())
            .or_else(|| world.get::<&Parent>(at).ok().map(|p| p.0))?;
        if up == at {
            return None;
        }
        at = up;
    }
    None
}

/// Switches volumes on and off from animation events (and off when the
/// clip that switched one on stops), and starts each activation. Returns
/// each active volume: entity, volume, whether it plays in the 2D world
/// ([`is_flat`]). Both worlds run it each step; the second run changes
/// nothing.
pub(crate) fn update_activation(world: &mut SceneWorld) -> Vec<(Entity, HitVolume, bool)> {
    let volumes: Vec<Entity> = world
        .query::<(Entity, &HitVolume)>()
        .iter()
        .map(|(e, _)| e)
        .collect();
    let mut out = Vec::new();
    for entity in volumes {
        if !world.satisfies::<&HitVolumeState>(entity) {
            let _ = world.insert_one(entity, HitVolumeState::default());
        }
        let Ok(mut volume) = world.get::<&HitVolume>(entity).map(|v| (*v).clone()) else {
            continue;
        };
        let mut state = world
            .get::<&HitVolumeState>(entity)
            .map(|s| (*s).clone())
            .unwrap_or_default();
        let before = volume.active;
        let mut on = volume.active;
        follow_events(world, entity, &volume, &mut state, &mut on);
        volume.active = on;
        let starting = volume.active && (!state.was_active || state.restarts != volume.restarts);
        if starting {
            state.activations += 1;
            state.touched.clear();
            state.last = None;
        }
        if !volume.active {
            state.last = None;
            state.on_clip = None;
        }
        state.was_active = volume.active;
        state.restarts = volume.restarts;
        if volume.active != before {
            if let Ok(mut v) = world.get::<&mut HitVolume>(entity) {
                v.active = volume.active;
            }
        }
        if let Ok(mut s) = world.get::<&mut HitVolumeState>(entity) {
            *s = state;
        }
        if volume.active {
            let flat = is_flat(world, entity);
            out.push((entity, volume, flat));
        }
    }
    out
}

/// Applies the animation events the volume's animated entity fired since
/// last time, and switches it off when the clip an event switched it on
/// in has stopped.
fn follow_events(
    world: &SceneWorld,
    entity: Entity,
    volume: &HitVolume,
    state: &mut HitVolumeState,
    active: &mut bool,
) {
    if volume.on_event.is_empty() && volume.off_event.is_empty() {
        return;
    }
    let Some(source) = animated(world, entity) else {
        state.events_from = None;
        return;
    };
    let Ok(animator) = world.get::<&Animator>(source) else {
        return;
    };
    let events = animator.recent_events();
    let latest = events.last().map_or(0, |e| e.seq);
    let seen = match state.events_from {
        // A new animator (or one that started over) counts from 1 again.
        Some((from, seen)) if from == source && seen <= latest => seen,
        Some(_) => 0,
        // First look: what already happened isn't news.
        None => latest,
    };
    for event in events.iter().filter(|e| e.seq > seen) {
        if !volume.on_event.is_empty() && event.name == volume.on_event {
            *active = true;
            state.on_clip = Some(event.clip.clone());
        } else if !volume.off_event.is_empty() && event.name == volume.off_event {
            *active = false;
            state.on_clip = None;
        }
    }
    state.events_from = Some((source, latest));
    if *active {
        if let Some(clip) = &state.on_clip {
            if !animator.playing || animator.clip() != Some(clip.as_str()) {
                *active = false;
                state.on_clip = None;
            }
        }
    }
}

/// The poses one sweep checks, from `from` (checked last step; `None`
/// at the start of an activation) to `to`: the entity's pose turned and
/// moved in steps no longer than the shape's thinnest part, each with the
/// shape's centre (`offset`, scaled) placed on it.
pub(crate) fn sweep_poses(
    from: Option<(Vec3, Quat)>,
    to: (Vec3, Quat),
    offset: Vec3,
    shape: &HitShape,
) -> Vec<(Vec3, Quat)> {
    let place = |(p, r): (Vec3, Quat)| (p + r * offset, r);
    let Some(from) = from else {
        return vec![place(to)];
    };
    let angle = from.1.angle_between(to.1);
    let arm = offset.length() + shape.reach();
    let travel = (to.0 - from.0).length() + angle * arm;
    let spacing = shape.thinnest().max(0.005);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = ((travel / spacing).ceil() as u32).clamp(1, MAX_SUBSTEPS);
    (1..=n)
        .map(|i| {
            #[allow(clippy::cast_precision_loss)]
            let t = i as f32 / n as f32;
            place((from.0.lerp(to.0, t), from.1.slerp(to.1, t)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_change_kind_and_scale() {
        let ball = HitShape::Sphere { radius: 0.5 };
        assert_eq!(
            ball.as_kind("box"),
            Some(HitShape::Box { extents: [1.0; 3] })
        );
        assert_eq!(
            ball.as_kind("Capsule"),
            Some(HitShape::Capsule {
                half_height: 0.5,
                radius: 0.5
            })
        );
        assert_eq!(ball.as_kind("cone"), None);
        assert_eq!(
            ball.scaled(Vec3::new(1.0, -3.0, 2.0)),
            HitShape::Sphere { radius: 1.5 }
        );
        let blade = HitShape::Capsule {
            half_height: 0.4,
            radius: 0.05,
        };
        assert!((blade.reach() - 0.45).abs() < 1e-6);
        assert!((blade.thinnest() - 0.05).abs() < 1e-6);
        assert!(HitShape::Sphere { radius: 0.0 }.problem().is_some());
        assert_eq!(blade.problem(), None);
    }

    #[test]
    fn volumes_round_trip_through_ron_quietly() {
        let fist = HitVolume::sphere(0.15)
            .named("fist")
            .events("punch_on", "punch_off");
        let text = ron::to_string(&fist).unwrap();
        assert!(
            !text.contains("active") && !text.contains("layer"),
            "{text}"
        );
        let back: HitVolume = ron::from_str(&text).unwrap();
        assert_eq!(back, fist);
        let short: HitVolume =
            ron::from_str("(shape: Box(extents: (1.0, 2.0, 0.5)), active: true)").unwrap();
        assert!(short.active && short.name.is_empty());
    }

    #[test]
    fn edits_switch_and_restart() {
        let mut v = HitVolume::sphere(0.2);
        HitVolumeEdit {
            active: Some(true),
            restart: false,
        }
        .apply(&mut v);
        assert!(v.active && v.restarts == 0);
        HitVolumeEdit {
            active: Some(false),
            restart: true,
        }
        .apply(&mut v);
        assert!(v.active && v.restarts == 1, "a restart switches it on");
    }

    #[test]
    fn sweeps_step_no_further_than_the_thinnest_part() {
        let shape = HitShape::Sphere { radius: 0.1 };
        let start = sweep_poses(None, (Vec3::X, Quat::IDENTITY), Vec3::ZERO, &shape);
        assert_eq!(start, vec![(Vec3::X, Quat::IDENTITY)]);
        let poses = sweep_poses(
            Some((Vec3::ZERO, Quat::IDENTITY)),
            (Vec3::new(1.0, 0.0, 0.0), Quat::IDENTITY),
            Vec3::ZERO,
            &shape,
        );
        assert_eq!(poses.len(), 10);
        assert!((poses[9].0 - Vec3::X).length() < 1e-6);
        // A swing: the offset travels the arc.
        let swing = sweep_poses(
            Some((Vec3::ZERO, Quat::IDENTITY)),
            (Vec3::ZERO, Quat::from_rotation_y(std::f32::consts::PI)),
            Vec3::new(1.0, 0.0, 0.0),
            &shape,
        );
        assert!(swing.len() > 20);
        assert!(swing.iter().all(|(p, _)| (p.length() - 1.0).abs() < 1e-4));
        // Very far: capped.
        let far = sweep_poses(
            Some((Vec3::ZERO, Quat::IDENTITY)),
            (Vec3::splat(100.0), Quat::IDENTITY),
            Vec3::ZERO,
            &shape,
        );
        assert_eq!(far.len(), MAX_SUBSTEPS as usize);
    }

    #[test]
    fn states_keep_the_latest_hits() {
        let mut s = HitVolumeState::default();
        let other = SceneWorld::new().spawn(());
        for _ in 0..20 {
            let _ = s.push(HitReport {
                seq: 0,
                other,
                point: Vec3::ZERO,
                direction: Vec3::X,
                volume: "fist".into(),
            });
        }
        assert_eq!(s.hits.len(), RECENT_HITS);
        assert_eq!(s.hits.last().unwrap().seq, 20);
        assert_eq!(s.hits[0].seq, 5);
    }
}
