//! Editable properties of a Projectile: how the shots fired from its
//! prefab fly (speed, gravity, drag, lifetime, range, homing, radius),
//! what they do on contact, and their name.
//!
//! The numbers and checkboxes hang off [`crate::fields`] as
//! [`Field::Projectile`], [`Flag::Projectile`] and
//! [`Choice::ProjectileContact`], so the Inspector, scrubbing and typed
//! edits treat them like every other value.
//!
//! [`Field::Projectile`]: crate::fields::Field::Projectile
//! [`Flag::Projectile`]: crate::fields::Flag::Projectile
//! [`Choice::ProjectileContact`]: crate::fields::Choice::ProjectileContact

#![forbid(unsafe_code)]

use automata_core::EntityData;
use automata_physics::projectile::MAX_LIFETIME;
use automata_physics::OnContact;

/// One number of a Projectile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProjectileField {
    /// Launch speed when fired with a direction (m/s).
    Speed,
    /// The radius swept along each move (m; 0 is a thin ray).
    Radius,
    /// Its share of the world's gravity.
    Gravity,
    /// How quickly it slows (per second).
    Drag,
    /// Seconds before it ends.
    Lifetime,
    /// Metres before it ends (0: no limit).
    Range,
    /// Degrees a second it turns towards its target.
    Homing,
    /// Bounces before it ends.
    Bounces,
    /// The share of its speed into a surface a bounce keeps.
    Restitution,
    /// The impulse it gives dynamic bodies it strikes (N·s).
    Push,
}

/// A checkbox of a Projectile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProjectileFlag {
    /// It turns to face where it's going.
    Align,
    /// Trigger colliders count as things it strikes.
    Sensors,
}

/// The field's allowed range.
#[must_use]
pub fn range(field: ProjectileField) -> (f32, f32) {
    use ProjectileField as F;
    match field {
        F::Speed => (0.0, 5000.0),
        F::Radius => (0.0, 10.0),
        F::Gravity => (-10.0, 10.0),
        F::Drag => (0.0, 100.0),
        F::Lifetime => (0.01, MAX_LIFETIME),
        F::Range => (0.0, 100_000.0),
        F::Homing => (0.0, 3600.0),
        F::Bounces => (0.0, 1000.0),
        F::Restitution => (0.0, 1.0),
        F::Push => (0.0, 10_000.0),
    }
}

/// How much one pixel of scrubbing changes the field.
#[must_use]
pub fn scrub_step(field: ProjectileField) -> f32 {
    use ProjectileField as F;
    match field {
        F::Speed | F::Range | F::Homing => 0.5,
        F::Bounces => 0.1,
        F::Lifetime | F::Push => 0.05,
        F::Radius | F::Gravity | F::Drag | F::Restitution => 0.01,
    }
}

/// The field's value, or `None` when the entity has no Projectile.
#[must_use]
#[allow(clippy::cast_precision_loss)] // bounce counts are small
pub fn get(data: &EntityData, field: ProjectileField) -> Option<f32> {
    use ProjectileField as F;
    let p = data.projectile.as_ref()?;
    Some(match field {
        F::Speed => p.speed,
        F::Radius => p.radius,
        F::Gravity => p.gravity,
        F::Drag => p.drag,
        F::Lifetime => p.lifetime,
        F::Range => p.range,
        F::Homing => p.homing,
        F::Bounces => p.bounces as f32,
        F::Restitution => p.restitution,
        F::Push => p.push,
    })
}

/// Writes a field (already clamped). Returns false without the component.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped first
pub fn set(data: &mut EntityData, field: ProjectileField, v: f32) -> bool {
    use ProjectileField as F;
    if !v.is_finite() {
        return false;
    }
    let Some(p) = data.projectile.as_mut() else {
        return false;
    };
    let slot = match field {
        F::Speed => &mut p.speed,
        F::Radius => &mut p.radius,
        F::Gravity => &mut p.gravity,
        F::Drag => &mut p.drag,
        F::Lifetime => &mut p.lifetime,
        F::Range => &mut p.range,
        F::Homing => &mut p.homing,
        F::Bounces => {
            p.bounces = v.round().max(0.0) as u32;
            return true;
        }
        F::Restitution => &mut p.restitution,
        F::Push => &mut p.push,
    };
    *slot = v;
    true
}

/// A checkbox's state, or `None` without a Projectile.
#[must_use]
pub fn get_flag(data: &EntityData, flag: ProjectileFlag) -> Option<bool> {
    let p = data.projectile.as_ref()?;
    Some(match flag {
        ProjectileFlag::Align => p.align,
        ProjectileFlag::Sensors => p.sensors,
    })
}

/// Flips a checkbox. Returns false without a Projectile.
pub fn toggle(data: &mut EntityData, flag: ProjectileFlag) -> bool {
    let Some(p) = data.projectile.as_mut() else {
        return false;
    };
    let slot = match flag {
        ProjectileFlag::Align => &mut p.align,
        ProjectileFlag::Sensors => &mut p.sensors,
    };
    *slot = !*slot;
    true
}

/// What it does on contact, as the menu shows it.
#[must_use]
pub fn contact_label(on_contact: OnContact) -> &'static str {
    match on_contact {
        OnContact::Vanish => "Vanish",
        OnContact::Stop => "Stop",
        OnContact::Stick => "Stick",
        OnContact::Bounce => "Bounce",
    }
}

/// Moves to the next contact kind (Vanish → Stop → Stick → Bounce).
/// Returns false without a Projectile.
pub fn cycle_contact(data: &mut EntityData) -> bool {
    let Some(p) = data.projectile.as_mut() else {
        return false;
    };
    p.on_contact = p.on_contact.next();
    true
}

/// The name scripts see in `hit.volume`, or `None` without a Projectile.
#[must_use]
pub fn get_name(data: &EntityData) -> Option<&str> {
    data.projectile.as_ref().map(|p| p.name.as_str())
}

/// Sets the name (trimmed; empty means the entity's). Returns false
/// without a Projectile or when nothing changed.
pub fn set_name(data: &mut EntityData, text: &str) -> bool {
    let Some(p) = data.projectile.as_mut() else {
        return false;
    };
    let text = text.trim();
    if p.name == text {
        return false;
    }
    p.name = text.to_string();
    true
}

/// A line under the rows: what's wrong, else what it does.
#[must_use]
pub fn hint(data: &EntityData) -> Option<&'static str> {
    let p = data.projectile.as_ref()?;
    if let Some(problem) = p.problem() {
        return Some(match problem {
            "its radius must be from 0 to 10 metres" => "The radius must be from 0 to 10 m.",
            "its restitution must be from 0 to 1" => "Restitution must be from 0 to 1.",
            "its lifetime must be above 0 and at most 600 seconds" => {
                "The lifetime must be above 0 and at most 600 s."
            }
            _ => "A number here isn't valid.",
        });
    }
    Some(match p.on_contact {
        OnContact::Vanish => "Fire it with ctx.projectiles.fire; it vanishes when it hits.",
        OnContact::Stop => "Fire it with ctx.projectiles.fire; it stops where it lands.",
        OnContact::Stick => "Fire it with ctx.projectiles.fire; it sticks in what it hits.",
        OnContact::Bounce => "Fire it with ctx.projectiles.fire; it bounces off surfaces.",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::ComponentKind;
    use crate::fields::{self, Choice, Field, Flag};

    #[test]
    fn adding_a_projectile_gives_editable_settings() {
        let mut d = EntityData::default();
        ComponentKind::Projectile.add_to(&mut d);
        assert!(ComponentKind::Projectile.present_in(&d));
        let speed = fields::get(&d, Field::Projectile(ProjectileField::Speed)).unwrap();
        assert!((speed - 20.0).abs() < 1e-6);
        assert!(fields::set(
            &mut d,
            Field::Projectile(ProjectileField::Gravity),
            1.0
        ));
        assert!((d.projectile.as_ref().unwrap().gravity - 1.0).abs() < 1e-6);
        assert!(fields::set(
            &mut d,
            Field::Projectile(ProjectileField::Bounces),
            2.6
        ));
        assert_eq!(d.projectile.as_ref().unwrap().bounces, 3);
        assert!(fields::set(
            &mut d,
            Field::Projectile(ProjectileField::Restitution),
            7.0
        ));
        assert!(
            (d.projectile.as_ref().unwrap().restitution - 1.0).abs() < 1e-6,
            "clamped"
        );

        assert_eq!(
            fields::choice_label(&d, Choice::ProjectileContact),
            Some("Vanish")
        );
        for want in ["Stop", "Stick", "Bounce", "Vanish"] {
            assert!(fields::cycle(&mut d, Choice::ProjectileContact));
            assert_eq!(
                fields::choice_label(&d, Choice::ProjectileContact),
                Some(want)
            );
        }
        let was = fields::get_flag(&d, Flag::Projectile(ProjectileFlag::Align)).unwrap();
        assert!(fields::toggle(
            &mut d,
            Flag::Projectile(ProjectileFlag::Align)
        ));
        assert_eq!(
            fields::get_flag(&d, Flag::Projectile(ProjectileFlag::Align)),
            Some(!was)
        );
    }

    #[test]
    fn names_and_hints() {
        let mut d = EntityData::default();
        assert!(!set_name(&mut d, "arrow"));
        ComponentKind::Projectile.add_to(&mut d);
        assert!(set_name(&mut d, " arrow "));
        assert!(!set_name(&mut d, "arrow"), "unchanged");
        assert_eq!(get_name(&d), Some("arrow"));
        assert_eq!(
            hint(&d),
            Some("Fire it with ctx.projectiles.fire; it vanishes when it hits.")
        );
        d.projectile.as_mut().unwrap().radius = 20.0;
        assert_eq!(hint(&d), Some("The radius must be from 0 to 10 m."));
    }
}
