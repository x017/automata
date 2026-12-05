//! H2a: Force Zones, surface speed and carrying, the parts the 2D and 3D
//! worlds share.
//!
//! A [`ForceZone`] sits next to a sensor [`crate::Collider`] on the same
//! entity. Every step it pushes the dynamic bodies inside it:
//!
//! - **Directional** (wind, a current, an air vent): an acceleration of
//!   `strength` m/s² along `direction` (the entity's local axes).
//! - **Radial** (a gravity well, a blast): `strength` m/s² toward the
//!   zone's centre; a negative strength pushes away.
//! - **Impulse** (a jump pad, a booster): once, on entering, it sets the
//!   speed along `direction` to at least `strength` m/s.
//!
//! The push doesn't depend on mass: a crate and a pebble drift alike.
//! `falloff` fades it from full strength at the centre to nothing at the
//! zone's edge. The zone's collider layers choose what it affects.
//!
//! Characters move as their scripts say, so zones don't move them; each
//! character instead reads what the zones would do (`zone_force`: the
//! summed acceleration, `launch`: the launch velocity the step it entered
//! an impulse zone) and adds it to its own velocity.

use glam::Vec3;

/// How a [`ForceZone`] pushes.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum ZoneKind {
    /// A steady push along its direction (wind, a current).
    #[default]
    Directional,
    /// A steady pull toward its centre (negative strength: away).
    Radial,
    /// A launch along its direction, once on entering (a jump pad).
    Impulse,
}

impl ZoneKind {
    /// Every kind, in the Inspector's order.
    pub const ALL: [Self; 3] = [Self::Directional, Self::Radial, Self::Impulse];

    /// The kind's name, as scenes and scripts write it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Directional => "directional",
            Self::Radial => "radial",
            Self::Impulse => "impulse",
        }
    }

    /// The kind called `name` (any case), if there's one.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|k| k.name().eq_ignore_ascii_case(name.trim()))
    }
}

/// How a [`ForceZone`]'s push fades toward its edge.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum Falloff {
    /// Full strength everywhere inside.
    #[default]
    None,
    /// Full at the centre, nothing at the edge, straight in between.
    Linear,
    /// Full at the centre, fading with the square of the distance.
    Smooth,
}

impl Falloff {
    /// Every falloff, in the Inspector's order.
    pub const ALL: [Self; 3] = [Self::None, Self::Linear, Self::Smooth];

    /// The falloff's name, as scenes and scripts write it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Linear => "linear",
            Self::Smooth => "smooth",
        }
    }

    /// The falloff called `name` (any case), if there's one.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|k| k.name().eq_ignore_ascii_case(name.trim()))
    }

    /// The share of the strength left `distance` from the centre of a zone
    /// reaching `reach` from it (0 outside).
    #[must_use]
    pub fn factor(self, distance: f32, reach: f32) -> f32 {
        if reach <= 1e-6 {
            return if distance <= 1e-6 { 1.0 } else { 0.0 };
        }
        let t = (distance / reach).clamp(0.0, 1.0);
        match self {
            Self::None => 1.0,
            Self::Linear => 1.0 - t,
            Self::Smooth => 1.0 - t * t,
        }
    }
}

/// Component: pushes what's inside the sensor collider on the same entity
/// (see the [module docs](self)).
///
/// ```rust
/// # use automata_physics::{ForceZone, ZoneKind};
/// # use glam::Vec3;
/// let fan = ForceZone::directional(Vec3::Y, 15.0);
/// let pad = ForceZone::impulse(Vec3::Y, 12.0);
/// assert_eq!(pad.kind, ZoneKind::Impulse);
/// ```
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ForceZone {
    /// How it pushes.
    pub kind: ZoneKind,
    /// Which way (directional and impulse), in the entity's local axes;
    /// 2D zones use `x` and `y`.
    #[serde(default = "up")]
    pub direction: [f32; 3],
    /// m/s² for directional and radial zones, m/s for impulse ones.
    pub strength: f32,
    /// How the push fades toward the zone's edge.
    #[serde(default, skip_serializing_if = "is_no_falloff")]
    pub falloff: Falloff,
    /// Set to `false` to switch it off (a fan that stops).
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub enabled: bool,
}

fn up() -> [f32; 3] {
    [0.0, 1.0, 0.0]
}

fn yes() -> bool {
    true
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's skip_serializing_if signature
fn is_no_falloff(f: &Falloff) -> bool {
    *f == Falloff::None
}

impl Default for ForceZone {
    fn default() -> Self {
        Self::directional(Vec3::Y, 10.0)
    }
}

impl ForceZone {
    /// A steady push of `strength` m/s² along `direction`.
    #[must_use]
    pub fn directional(direction: Vec3, strength: f32) -> Self {
        Self {
            kind: ZoneKind::Directional,
            direction: direction.normalize_or(Vec3::Y).to_array(),
            strength,
            falloff: Falloff::None,
            enabled: true,
        }
    }

    /// A steady pull of `strength` m/s² toward the centre.
    #[must_use]
    pub fn radial(strength: f32) -> Self {
        Self {
            kind: ZoneKind::Radial,
            ..Self::directional(Vec3::Y, strength)
        }
    }

    /// A launch to `strength` m/s along `direction`, once on entering.
    #[must_use]
    pub fn impulse(direction: Vec3, strength: f32) -> Self {
        Self {
            kind: ZoneKind::Impulse,
            ..Self::directional(direction, strength)
        }
    }

    /// Builder-style `falloff` setter.
    #[must_use]
    pub fn falloff(mut self, falloff: Falloff) -> Self {
        self.falloff = falloff;
        self
    }

    /// Builder-style `enabled` setter.
    #[must_use]
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// The local direction, unit length (up when unset or zero).
    #[must_use]
    pub fn local_direction(&self) -> Vec3 {
        Vec3::from_array(self.direction).normalize_or(Vec3::Y)
    }

    /// Whether it does anything.
    #[must_use]
    pub fn active(&self) -> bool {
        self.enabled && self.strength.is_finite() && self.strength != 0.0
    }

    /// The acceleration (m/s²) a directional or radial zone gives at
    /// `point`: `direction` is the world direction, `centre` the zone's
    /// centre, `reach` how far its edge is from the centre. Zero for
    /// impulse zones.
    #[must_use]
    pub fn acceleration(&self, direction: Vec3, centre: Vec3, reach: f32, point: Vec3) -> Vec3 {
        let offset = point - centre;
        let share = self.falloff.factor(offset.length(), reach) * self.strength;
        match self.kind {
            ZoneKind::Directional => direction * share,
            // Right at the centre there's no "toward"; nothing then.
            ZoneKind::Radial => -offset.normalize_or_zero() * share,
            ZoneKind::Impulse => Vec3::ZERO,
        }
    }

    /// The launch velocity an impulse zone gives at `point` (zero for the
    /// other kinds).
    #[must_use]
    pub fn launch(&self, direction: Vec3, centre: Vec3, reach: f32, point: Vec3) -> Vec3 {
        if self.kind != ZoneKind::Impulse {
            return Vec3::ZERO;
        }
        direction * self.strength * self.falloff.factor((point - centre).length(), reach)
    }
}

/// A script's change to a [`ForceZone`] while the game runs (switching a
/// fan off, turning a current around). `None` fields stay as they are.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ZoneEdit {
    /// Switch it on or off.
    pub enabled: Option<bool>,
    /// A new strength (m/s² or, for impulse zones, m/s).
    pub strength: Option<f32>,
    /// A new direction in the entity's local axes (ignored when zero).
    pub direction: Option<[f32; 3]>,
}

impl ZoneEdit {
    /// Applies the edit (non-finite numbers and zero directions are left
    /// out).
    pub fn apply(&self, zone: &mut ForceZone) {
        if let Some(on) = self.enabled {
            zone.enabled = on;
        }
        if let Some(s) = self.strength.filter(|s| s.is_finite()) {
            zone.strength = s;
        }
        if let Some(d) = self
            .direction
            .map(Vec3::from_array)
            .filter(|d| d.is_finite())
            .and_then(Vec3::try_normalize)
        {
            zone.direction = d.to_array();
        }
    }
}

/// `velocity` after a launch: its speed along the launch at least the
/// launch's, the rest untouched (a pad tops a body up rather than adding
/// to a fall or a previous launch).
#[must_use]
pub fn launched(velocity: Vec3, launch: Vec3) -> Vec3 {
    let speed = launch.length();
    if speed <= 1e-6 {
        return velocity;
    }
    let dir = launch / speed;
    let along = velocity.dot(dir);
    if along >= speed {
        velocity
    } else {
        velocity + dir * (speed - along)
    }
}

/// A surface speed (local axes) as a world velocity along the surface it
/// moves: turned by `rotation`, without the part along `normal` (a belt
/// carries along itself, never into or off what stands on it).
#[must_use]
pub fn surface_velocity(local: Vec3, rotation: glam::Quat, normal: Vec3) -> Vec3 {
    let v = rotation * local;
    let n = normal.normalize_or_zero();
    v - n * v.dot(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falloff_fades_to_the_edge() {
        assert!((Falloff::None.factor(0.9, 1.0) - 1.0).abs() < 1e-6);
        assert!((Falloff::Linear.factor(0.5, 2.0) - 0.75).abs() < 1e-6);
        assert!((Falloff::Smooth.factor(1.0, 2.0) - 0.75).abs() < 1e-6);
        assert_eq!(Falloff::Linear.factor(3.0, 2.0), 0.0);
        assert_eq!(Falloff::from_name(" Linear "), Some(Falloff::Linear));
        assert_eq!(ZoneKind::from_name("IMPULSE"), Some(ZoneKind::Impulse));
        assert_eq!(ZoneKind::from_name("vortex"), None);
    }

    #[test]
    fn zones_push_pull_and_launch() {
        let wind = ForceZone::directional(Vec3::X * 3.0, 4.0);
        assert_eq!(wind.local_direction(), Vec3::X);
        let a = wind.acceleration(Vec3::X, Vec3::ZERO, 5.0, Vec3::new(1.0, 2.0, 0.0));
        assert!((a - Vec3::new(4.0, 0.0, 0.0)).length() < 1e-6);
        let well = ForceZone::radial(2.0).falloff(Falloff::Linear);
        let a = well.acceleration(Vec3::Y, Vec3::ZERO, 4.0, Vec3::new(2.0, 0.0, 0.0));
        assert!((a - Vec3::new(-1.0, 0.0, 0.0)).length() < 1e-6);
        assert_eq!(
            well.acceleration(Vec3::Y, Vec3::ZERO, 4.0, Vec3::ZERO),
            Vec3::ZERO
        );
        let pad = ForceZone::impulse(Vec3::Y, 10.0);
        assert_eq!(
            pad.acceleration(Vec3::Y, Vec3::ZERO, 1.0, Vec3::ZERO),
            Vec3::ZERO
        );
        assert_eq!(
            pad.launch(Vec3::Y, Vec3::ZERO, 1.0, Vec3::ZERO),
            Vec3::Y * 10.0
        );
        assert!(!ForceZone::radial(0.0).active());
        assert!(!pad.clone().enabled(false).active());
    }

    #[test]
    fn launches_top_up_the_speed_along_them() {
        let falling = Vec3::new(2.0, -5.0, 0.0);
        assert_eq!(launched(falling, Vec3::Y * 10.0), Vec3::new(2.0, 10.0, 0.0));
        let rising = Vec3::new(0.0, 12.0, 0.0);
        assert_eq!(launched(rising, Vec3::Y * 10.0), rising);
        assert_eq!(launched(falling, Vec3::ZERO), falling);
    }

    #[test]
    fn surface_velocity_runs_along_the_surface() {
        let turned = glam::Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let v = surface_velocity(Vec3::X * 2.0, turned, Vec3::Y);
        assert!((v - Vec3::new(0.0, 0.0, -2.0)).length() < 1e-5);
        // Up into a ramp's surface: only the along-the-ramp part stays.
        let v = surface_velocity(Vec3::Y, glam::Quat::IDENTITY, Vec3::new(0.0, 1.0, 1.0));
        assert!(v.dot(Vec3::new(0.0, 1.0, 1.0)).abs() < 1e-5);
    }

    #[test]
    fn edits_change_only_what_they_name() {
        let mut fan = ForceZone::directional(Vec3::X, 5.0);
        ZoneEdit {
            enabled: Some(false),
            ..ZoneEdit::default()
        }
        .apply(&mut fan);
        assert!(!fan.enabled);
        assert_eq!(fan.strength, 5.0);
        ZoneEdit {
            strength: Some(f32::NAN),
            direction: Some([0.0, 0.0, -2.0]),
            ..ZoneEdit::default()
        }
        .apply(&mut fan);
        assert_eq!((fan.strength, fan.direction), (5.0, [0.0, 0.0, -1.0]));
        ZoneEdit {
            direction: Some([0.0; 3]),
            strength: Some(-1.0),
            ..ZoneEdit::default()
        }
        .apply(&mut fan);
        assert_eq!((fan.strength, fan.direction), (-1.0, [0.0, 0.0, -1.0]));
    }

    #[test]
    fn zones_round_trip_through_ron() {
        let zone = ForceZone::impulse(Vec3::Y, 12.0).falloff(Falloff::Smooth);
        let text = ron::to_string(&zone).unwrap();
        assert!(!text.contains("enabled"), "{text}");
        let back: ForceZone = ron::from_str(&text).unwrap();
        assert_eq!(back, zone);
        let off: ForceZone =
            ron::from_str("(kind: Radial, strength: -3.0, enabled: false)").unwrap();
        assert_eq!(off.direction, [0.0, 1.0, 0.0]);
        assert!(!off.enabled);
    }
}
