//! Editable properties of a Force Zone, and the Surface Speed of both
//! kinds of collider (conveyors).
//!
//! They hang off [`crate::fields`] as [`Field::Zone`], [`Flag::ZoneEnabled`]
//! and [`Choice::ZoneKind`] / [`Choice::ZoneFalloff`], so the Inspector,
//! scrubbing and typed edits treat them like every other number.
//!
//! [`Field::Zone`]: crate::fields::Field::Zone
//! [`Flag::ZoneEnabled`]: crate::fields::Flag::ZoneEnabled
//! [`Choice::ZoneKind`]: crate::fields::Choice::ZoneKind
//! [`Choice::ZoneFalloff`]: crate::fields::Choice::ZoneFalloff

#![forbid(unsafe_code)]

use automata_core::EntityData;
use automata_physics::{Falloff, ZoneKind};

/// One number of a Force Zone or a collider's Surface Speed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ZoneField {
    /// How hard it pushes: m/s² (directional, radial; negative radial
    /// pushes out) or m/s (impulse).
    Strength,
    /// Which way it pushes, in the entity's axes, axis 0..3 (2D: 0..2).
    Direction(u8),
    /// A 3D collider's surface speed (m/s, its own axes), axis 0..3.
    SurfaceSpeed(u8),
    /// A 2D collider's surface speed (m/s, its own axes), axis 0..2.
    SurfaceSpeed2D(u8),
}

fn axis(i: u8) -> usize {
    usize::from(i.min(2))
}

/// The field's allowed range.
#[must_use]
pub fn range(field: ZoneField) -> (f32, f32) {
    match field {
        ZoneField::Strength => (-1000.0, 1000.0),
        ZoneField::Direction(_) => (-1.0, 1.0),
        ZoneField::SurfaceSpeed(_) | ZoneField::SurfaceSpeed2D(_) => (-100.0, 100.0),
    }
}

/// How much one pixel of scrubbing changes the field.
#[must_use]
pub fn scrub_step(field: ZoneField) -> f32 {
    match field {
        ZoneField::Strength => 0.1,
        ZoneField::Direction(_) => 0.01,
        ZoneField::SurfaceSpeed(_) | ZoneField::SurfaceSpeed2D(_) => 0.05,
    }
}

/// The field's value, or `None` when the entity lacks the component (or,
/// for 2D, the axis).
#[must_use]
pub fn get(data: &EntityData, field: ZoneField) -> Option<f32> {
    Some(match field {
        ZoneField::Strength => data.force_zone.as_ref()?.strength,
        ZoneField::Direction(i) => {
            let zone = data.force_zone.as_ref()?;
            if crate::doc::is_2d(data) && i > 1 {
                return None;
            }
            zone.direction[axis(i)]
        }
        ZoneField::SurfaceSpeed(i) => data.collider_3d.as_ref()?.surface_speed[axis(i)],
        ZoneField::SurfaceSpeed2D(i) if i < 2 => data.collider_2d.as_ref()?.surface_speed[axis(i)],
        ZoneField::SurfaceSpeed2D(_) => return None,
    })
}

/// Writes a field (already clamped). Returns false without the component.
pub fn set(data: &mut EntityData, field: ZoneField, v: f32) -> bool {
    let slot = match field {
        ZoneField::Strength => data.force_zone.as_mut().map(|z| &mut z.strength),
        ZoneField::Direction(i) => data.force_zone.as_mut().map(|z| &mut z.direction[axis(i)]),
        ZoneField::SurfaceSpeed(i) => data
            .collider_3d
            .as_mut()
            .map(|c| &mut c.surface_speed[axis(i)]),
        ZoneField::SurfaceSpeed2D(i) if i < 2 => data
            .collider_2d
            .as_mut()
            .map(|c| &mut c.surface_speed[axis(i)]),
        ZoneField::SurfaceSpeed2D(_) => None,
    };
    match slot {
        Some(slot) if v.is_finite() => {
            *slot = v;
            true
        }
        _ => false,
    }
}

/// A zone kind's menu label.
#[must_use]
pub fn kind_label(kind: ZoneKind) -> &'static str {
    match kind {
        ZoneKind::Directional => "Directional",
        ZoneKind::Radial => "Radial",
        ZoneKind::Impulse => "Impulse",
    }
}

/// A falloff's menu label.
#[must_use]
pub fn falloff_label(falloff: Falloff) -> &'static str {
    match falloff {
        Falloff::None => "None",
        Falloff::Linear => "Linear",
        Falloff::Smooth => "Smooth",
    }
}

/// Moves the zone to the next kind. Returns false without a Force Zone.
pub fn cycle_kind(data: &mut EntityData) -> bool {
    let Some(zone) = &mut data.force_zone else {
        return false;
    };
    let all = ZoneKind::ALL;
    let i = all
        .iter()
        .position(|k| *k == zone.kind)
        .map_or(0, |i| i + 1);
    zone.kind = all[i % all.len()];
    true
}

/// Moves the zone to the next falloff. Returns false without a Force Zone.
pub fn cycle_falloff(data: &mut EntityData) -> bool {
    let Some(zone) = &mut data.force_zone else {
        return false;
    };
    let all = Falloff::ALL;
    let i = all
        .iter()
        .position(|f| *f == zone.falloff)
        .map_or(0, |i| i + 1);
    zone.falloff = all[i % all.len()];
    true
}

/// A line under the zone's rows saying what its strength means.
#[must_use]
pub fn hint(data: &EntityData) -> Option<&'static str> {
    let zone = data.force_zone.as_ref()?;
    let sensor = data
        .collider_3d
        .as_ref()
        .map(|c| c.sensor)
        .or_else(|| data.collider_2d.as_ref().map(|c| c.sensor));
    Some(match (sensor, zone.kind) {
        (None, _) => "Needs a collider: its shape is the zone.",
        (Some(false), _) => "Tick Is Trigger on the collider so things go in.",
        (_, ZoneKind::Directional) => "Strength: m/s² along Direction, any weight.",
        (_, ZoneKind::Radial) => "Strength: m/s² to the centre (negative: away).",
        (_, ZoneKind::Impulse) => "Strength: take-off speed (m/s) on entering.",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::ComponentKind;
    use crate::fields::{self, Choice, Field, Flag};

    #[test]
    fn adding_a_zone_makes_a_trigger_volume() {
        let mut d = EntityData::default();
        ComponentKind::ForceZone.add_to(&mut d);
        assert!(d.collider_3d.as_ref().unwrap().sensor);
        assert_eq!(
            fields::get(&d, Field::Zone(ZoneField::Strength)),
            Some(10.0)
        );
        assert_eq!(
            fields::get(&d, Field::Zone(ZoneField::Direction(1))),
            Some(1.0)
        );
        assert_eq!(
            hint(&d),
            Some("Strength: m/s² along Direction, any weight.")
        );

        let mut flat = EntityData {
            collider_2d: Some(automata_physics::Collider2D::cuboid(2.0, 1.0)),
            ..EntityData::default()
        };
        ComponentKind::ForceZone.add_to(&mut flat);
        assert!(flat.collider_2d.as_ref().unwrap().sensor && flat.collider_3d.is_none());
        assert_eq!(
            fields::get(&flat, Field::Zone(ZoneField::Direction(2))),
            None
        );
    }

    #[test]
    fn zone_rows_edit_the_zone() {
        let mut d = EntityData::default();
        ComponentKind::ForceZone.add_to(&mut d);
        assert!(fields::set(
            &mut d,
            Field::Zone(ZoneField::Strength),
            -5000.0
        ));
        assert_eq!(d.force_zone.as_ref().unwrap().strength, -1000.0);
        assert!(fields::set(
            &mut d,
            Field::Zone(ZoneField::Direction(0)),
            0.5
        ));
        assert_eq!(d.force_zone.as_ref().unwrap().direction, [0.5, 1.0, 0.0]);

        assert_eq!(
            fields::choice_label(&d, Choice::ZoneKind),
            Some("Directional")
        );
        assert_eq!(
            fields::choice_options(&d, Choice::ZoneKind),
            ["Directional", "Radial", "Impulse"]
        );
        assert!(fields::set_choice(&mut d, Choice::ZoneKind, "Impulse"));
        assert_eq!(d.force_zone.as_ref().unwrap().kind, ZoneKind::Impulse);
        assert!(fields::set_choice(&mut d, Choice::ZoneFalloff, "Smooth"));
        assert_eq!(d.force_zone.as_ref().unwrap().falloff, Falloff::Smooth);

        assert_eq!(fields::get_flag(&d, Flag::ZoneEnabled), Some(true));
        assert!(fields::toggle(&mut d, Flag::ZoneEnabled));
        assert!(!d.force_zone.as_ref().unwrap().enabled);
    }

    #[test]
    fn colliders_get_a_surface_speed() {
        let mut d = EntityData::default();
        assert_eq!(
            fields::get(&d, Field::Zone(ZoneField::SurfaceSpeed(0))),
            None
        );
        ComponentKind::Collider.add_to(&mut d);
        assert!(fields::set(
            &mut d,
            Field::Zone(ZoneField::SurfaceSpeed(0)),
            3.0
        ));
        assert_eq!(
            d.collider_3d.as_ref().unwrap().surface_speed,
            [3.0, 0.0, 0.0]
        );

        let mut flat = EntityData::default();
        ComponentKind::Collider2D.add_to(&mut flat);
        assert!(fields::set(
            &mut flat,
            Field::Zone(ZoneField::SurfaceSpeed2D(0)),
            -2.0
        ));
        assert!(!fields::set(
            &mut flat,
            Field::Zone(ZoneField::SurfaceSpeed2D(2)),
            1.0
        ));
        assert_eq!(
            flat.collider_2d.as_ref().unwrap().surface_speed,
            [-2.0, 0.0, 0.0]
        );
    }
}
