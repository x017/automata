//! Editable properties of a Hit Volume: its shape and size, where it sits,
//! whether it's on, the animation events that switch it, and its name.
//!
//! The numbers and checkboxes hang off [`crate::fields`] as
//! [`Field::Hit`], [`Flag::Hit`] and [`Choice::HitShape`], so the
//! Inspector, scrubbing and typed edits treat them like every other value.
//! The three words (name, on event, off event) are [`HitText`].
//!
//! [`Field::Hit`]: crate::fields::Field::Hit
//! [`Flag::Hit`]: crate::fields::Flag::Hit
//! [`Choice::HitShape`]: crate::fields::Choice::HitShape

#![forbid(unsafe_code)]

use automata_core::EntityData;
use automata_physics::HitShape;

/// One number of a Hit Volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HitField {
    /// A sphere's or capsule's radius (m).
    Radius,
    /// A box's full size along axis 0..3 (m).
    Extent(u8),
    /// Half the straight part of a capsule (m).
    HalfHeight,
    /// Where the shape sits in the entity's (or bone's) axes, axis 0..3.
    Offset(u8),
}

/// A checkbox of a Hit Volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HitFlag {
    /// It's on now (events and keyframes switch it while playing).
    Active,
    /// Trigger volumes count as things it can touch.
    Sensors,
}

/// A word of a Hit Volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HitText {
    /// The name scripts see in `hit.volume`.
    Name,
    /// The animation event that switches it on.
    OnEvent,
    /// The animation event that switches it off.
    OffEvent,
}

fn axis(i: u8) -> usize {
    usize::from(i.min(2))
}

/// The field's allowed range.
#[must_use]
pub fn range(field: HitField) -> (f32, f32) {
    match field {
        HitField::Radius | HitField::Extent(_) => (0.001, 100.0),
        HitField::HalfHeight => (0.0, 100.0),
        HitField::Offset(_) => (-100.0, 100.0),
    }
}

/// How much one pixel of scrubbing changes the field.
#[must_use]
pub fn scrub_step(_field: HitField) -> f32 {
    0.01
}

/// The field's value, or `None` when the entity lacks a Hit Volume or its
/// shape lacks that size (a sphere has no half height).
#[must_use]
pub fn get(data: &EntityData, field: HitField) -> Option<f32> {
    let hv = data.hit_volume.as_ref()?;
    match (field, hv.shape) {
        (HitField::Offset(i), _) => Some(hv.offset[axis(i)]),
        (HitField::Radius, HitShape::Sphere { radius } | HitShape::Capsule { radius, .. }) => {
            Some(radius)
        }
        (HitField::Extent(i), HitShape::Box { extents }) => Some(extents[axis(i)]),
        (HitField::HalfHeight, HitShape::Capsule { half_height, .. }) => Some(half_height),
        _ => None,
    }
}

/// Writes a field (already clamped). Returns false without the component
/// or when the shape has no such size.
pub fn set(data: &mut EntityData, field: HitField, v: f32) -> bool {
    if !v.is_finite() {
        return false;
    }
    let Some(hv) = data.hit_volume.as_mut() else {
        return false;
    };
    let slot = match (field, &mut hv.shape) {
        (HitField::Offset(i), _) => &mut hv.offset[axis(i)],
        (HitField::Radius, HitShape::Sphere { radius } | HitShape::Capsule { radius, .. }) => {
            radius
        }
        (HitField::Extent(i), HitShape::Box { extents }) => &mut extents[axis(i)],
        (HitField::HalfHeight, HitShape::Capsule { half_height, .. }) => half_height,
        _ => return false,
    };
    *slot = v;
    true
}

/// A checkbox's state, or `None` without a Hit Volume.
#[must_use]
pub fn get_flag(data: &EntityData, flag: HitFlag) -> Option<bool> {
    let hv = data.hit_volume.as_ref()?;
    Some(match flag {
        HitFlag::Active => hv.active,
        HitFlag::Sensors => hv.sensors,
    })
}

/// Flips a checkbox. Returns false without a Hit Volume.
pub fn toggle(data: &mut EntityData, flag: HitFlag) -> bool {
    let Some(hv) = data.hit_volume.as_mut() else {
        return false;
    };
    let slot = match flag {
        HitFlag::Active => &mut hv.active,
        HitFlag::Sensors => &mut hv.sensors,
    };
    *slot = !*slot;
    true
}

/// A shape's menu label.
#[must_use]
pub fn shape_label(shape: &HitShape) -> &'static str {
    match shape {
        HitShape::Sphere { .. } => "Sphere",
        HitShape::Box { .. } => "Box",
        HitShape::Capsule { .. } => "Capsule",
    }
}

/// Moves to the next shape (Sphere → Box → Capsule), keeping its size as
/// well as it can. Returns false without a Hit Volume.
pub fn cycle_shape(data: &mut EntityData) -> bool {
    let Some(hv) = data.hit_volume.as_mut() else {
        return false;
    };
    let names = HitShape::NAMES;
    let i = names
        .iter()
        .position(|n| *n == hv.shape.name())
        .map_or(0, |i| i + 1);
    if let Some(next) = hv.shape.as_kind(names[i % names.len()]) {
        hv.shape = next;
    }
    true
}

/// A word's value, or `None` without a Hit Volume.
#[must_use]
pub fn get_text(data: &EntityData, which: HitText) -> Option<&str> {
    let hv = data.hit_volume.as_ref()?;
    Some(match which {
        HitText::Name => &hv.name,
        HitText::OnEvent => &hv.on_event,
        HitText::OffEvent => &hv.off_event,
    })
}

/// Sets a word (trimmed; empty is allowed and means "none"). Returns false
/// without a Hit Volume or when nothing changed.
pub fn set_text(data: &mut EntityData, which: HitText, text: &str) -> bool {
    let Some(hv) = data.hit_volume.as_mut() else {
        return false;
    };
    let slot = match which {
        HitText::Name => &mut hv.name,
        HitText::OnEvent => &mut hv.on_event,
        HitText::OffEvent => &mut hv.off_event,
    };
    let text = text.trim();
    if slot == text {
        return false;
    }
    *slot = text.to_string();
    true
}

/// A line under the rows saying what's wrong or how it gets switched.
#[must_use]
pub fn hint(data: &EntityData) -> Option<&'static str> {
    let hv = data.hit_volume.as_ref()?;
    if let Some(problem) = hv.shape.problem() {
        return Some(match problem {
            "its radius must be above 0" => "Its radius must be above 0.",
            "every side of its box must be above 0" => "Every side of the box must be above 0.",
            _ => "The capsule needs a radius above 0.",
        });
    }
    Some(if !hv.on_event.is_empty() || !hv.off_event.is_empty() {
        "Animation events switch it; reports each thing once per swing."
    } else if hv.active {
        "Always on: reports each thing it touches once."
    } else {
        "Off: switch it with events, a key clip or a script."
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::ComponentKind;
    use crate::fields::{self, Choice, Field, Flag};

    #[test]
    fn adding_a_hit_volume_gives_an_editable_sphere() {
        let mut d = EntityData::default();
        ComponentKind::HitVolume.add_to(&mut d);
        assert!(ComponentKind::HitVolume.present_in(&d));
        let radius = fields::get(&d, Field::Hit(HitField::Radius)).unwrap();
        assert!((radius - 0.3).abs() < 1e-6);
        assert_eq!(fields::get(&d, Field::Hit(HitField::HalfHeight)), None);
        assert!(fields::set(&mut d, Field::Hit(HitField::Offset(2)), 0.8));
        assert!((d.hit_volume.as_ref().unwrap().offset[2] - 0.8).abs() < 1e-6);
        assert_eq!(fields::choice_label(&d, Choice::HitShape), Some("Sphere"));

        assert!(fields::cycle(&mut d, Choice::HitShape));
        assert_eq!(fields::choice_label(&d, Choice::HitShape), Some("Box"));
        let side = fields::get(&d, Field::Hit(HitField::Extent(0))).unwrap();
        assert!((side - 0.6).abs() < 1e-6, "keeps its size: {side}");
        assert!(fields::cycle(&mut d, Choice::HitShape));
        assert_eq!(fields::choice_label(&d, Choice::HitShape), Some("Capsule"));
        assert!(fields::cycle(&mut d, Choice::HitShape));
        assert_eq!(fields::choice_label(&d, Choice::HitShape), Some("Sphere"));

        let was = fields::get_flag(&d, Flag::Hit(HitFlag::Active)).unwrap();
        assert!(fields::toggle(&mut d, Flag::Hit(HitFlag::Active)));
        assert_eq!(fields::get_flag(&d, Flag::Hit(HitFlag::Active)), Some(!was));
    }

    #[test]
    fn words_and_hints() {
        let mut d = EntityData::default();
        assert!(!set_text(&mut d, HitText::Name, "fist"));
        ComponentKind::HitVolume.add_to(&mut d);
        d.hit_volume.as_mut().unwrap().active = false;
        assert_eq!(
            hint(&d),
            Some("Off: switch it with events, a key clip or a script.")
        );
        assert!(set_text(&mut d, HitText::Name, " fist "));
        assert!(!set_text(&mut d, HitText::Name, "fist"), "unchanged");
        assert!(set_text(&mut d, HitText::OnEvent, "swing_start"));
        assert_eq!(get_text(&d, HitText::Name), Some("fist"));
        assert_eq!(
            hint(&d),
            Some("Animation events switch it; reports each thing once per swing.")
        );
        assert!(set(&mut d, HitField::Radius, 0.0));
        assert_eq!(hint(&d), Some("Its radius must be above 0."));
    }
}
