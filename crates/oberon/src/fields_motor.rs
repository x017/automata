//! Editable properties of a Character Motor.
//!
//! They hang off [`crate::fields`] as [`Field::Motor`], so the Inspector,
//! scrubbing and typed edits treat them like every other number.
//!
//! [`Field::Motor`]: crate::fields::Field::Motor

#![forbid(unsafe_code)]

use automata_core::EntityData;
use automata_physics::CharacterMotor;

/// One setting of a Character Motor: an index into
/// [`CharacterMotor::SETTINGS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MotorField(pub u8);

impl MotorField {
    /// Every setting, in the Inspector's order.
    pub fn all() -> impl Iterator<Item = Self> {
        (0..CharacterMotor::SETTINGS.len()).filter_map(|i| u8::try_from(i).ok().map(Self))
    }

    /// The setting's name, as scenes and scripts call it (`jump_speed`).
    #[must_use]
    pub fn name(self) -> &'static str {
        CharacterMotor::SETTINGS
            .get(usize::from(self.0))
            .copied()
            .unwrap_or("speed")
    }

    /// The Inspector's label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self.name() {
            "acceleration" => "Acceleration",
            "deceleration" => "Deceleration",
            "air_control" => "Air Control",
            "turn_speed" => "Turn Speed",
            "jump_speed" => "Jump Speed",
            "gravity" => "Gravity",
            "max_fall_speed" => "Max Fall Speed",
            "coyote_time" => "Coyote Time",
            "jump_buffer" => "Jump Buffer",
            _ => "Speed",
        }
    }

    /// Whether a side-on (2D) character uses it (it never turns).
    #[must_use]
    pub fn in_2d(self) -> bool {
        self.name() != "turn_speed"
    }
}

/// The field's allowed range.
#[must_use]
pub fn range(field: MotorField) -> (f32, f32) {
    match field.name() {
        "air_control" => (0.0, 1.0),
        "coyote_time" | "jump_buffer" => (0.0, 2.0),
        "turn_speed" => (0.0, 100.0),
        "acceleration" | "deceleration" | "gravity" => (0.0, 1000.0),
        _ => (0.0, 200.0),
    }
}

/// How much one pixel of scrubbing changes the field.
#[must_use]
pub fn scrub_step(field: MotorField) -> f32 {
    match field.name() {
        "air_control" | "coyote_time" | "jump_buffer" => 0.005,
        "acceleration" | "deceleration" | "gravity" => 0.5,
        _ => 0.05,
    }
}

/// The field's value, or `None` without a Character Motor.
#[must_use]
pub fn get(data: &EntityData, field: MotorField) -> Option<f32> {
    data.character_motor.as_ref()?.setting(field.name())
}

/// Writes a field (already clamped). Returns false without the component.
pub fn set(data: &mut EntityData, field: MotorField, v: f32) -> bool {
    data.character_motor
        .as_mut()
        .is_some_and(|m| m.set_setting(field.name(), v))
}

/// A line under the settings: what a script says to it.
#[must_use]
pub fn hint(data: &EntityData) -> Option<&'static str> {
    data.character_motor.as_ref()?;
    Some(if data.character_controller.is_none() {
        "Needs a Character Controller to move."
    } else {
        "Scripts: entity.motor.move(x, z), entity.motor.jump()"
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::ComponentKind;

    #[test]
    fn every_setting_reads_and_writes() {
        let mut d = EntityData::default();
        assert_eq!(get(&d, MotorField(0)), None);
        ComponentKind::Motor.add_to(&mut d);
        assert!(d.character_controller.is_some() && d.rigid_body.is_some());
        assert_eq!(MotorField::all().count(), CharacterMotor::SETTINGS.len());
        for f in MotorField::all() {
            let (lo, hi) = range(f);
            assert!(
                lo <= get(&d, f).unwrap() && get(&d, f).unwrap() <= hi,
                "{f:?}"
            );
            assert!(set(&mut d, f, hi));
            assert!((get(&d, f).unwrap() - hi).abs() < 1e-6, "{}", f.label());
        }
        assert_eq!(MotorField(5).name(), "jump_speed");
        assert!(!MotorField(4).in_2d());
        assert!(hint(&d).unwrap().contains("entity.motor"));
    }

    #[test]
    fn a_2d_character_gets_the_platformer_feel() {
        let mut d = EntityData {
            sprite: Some(automata_scene::Sprite2D::default()),
            ..EntityData::default()
        };
        ComponentKind::Motor.add_to(&mut d);
        assert!(d.collider_2d.is_some() && d.collider_3d.is_none());
        assert_eq!(d.character_motor, Some(CharacterMotor::platformer()));
        ComponentKind::Character.remove_from(&mut d);
        assert!(d.character_motor.is_none());
    }
}
