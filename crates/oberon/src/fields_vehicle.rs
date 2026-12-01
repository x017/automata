//! Editable properties of a Vehicle and its wheels.
//!
//! They hang off [`crate::fields`] as [`Field::Vehicle`] and
//! [`Flag::Vehicle`], so the Inspector, scrubbing and typed edits treat
//! them like every other number.
//!
//! [`Field::Vehicle`]: crate::fields::Field::Vehicle
//! [`Flag::Vehicle`]: crate::fields::Flag::Vehicle

#![forbid(unsafe_code)]

use automata_core::EntityData;
use automata_physics::{Vehicle, Wheel};

/// One number of a Vehicle, or of one of its wheels (by index).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VehicleField {
    /// Engine pull at full throttle (m/s²).
    Acceleration,
    /// Full brakes (m/s²).
    Braking,
    /// Top speed forward (m/s; 0: no limit).
    TopSpeed,
    /// Top speed in reverse (m/s; 0: no reverse).
    ReverseSpeed,
    /// Full lock (degrees).
    SteerAngle,
    /// 2D: how quickly sideways sliding stops (m/s²).
    Grip,
    /// 2D: distance between the axles.
    Wheelbase,
    /// A wheel's suspension top in the chassis' axes: wheel, axis 0..3.
    WheelPosition(u8, u8),
    /// A wheel's radius (m).
    WheelRadius(u8),
    /// A wheel's suspension length at rest (m).
    WheelSuspension(u8),
    /// How far a wheel's suspension moves from rest (m).
    WheelTravel(u8),
    /// A wheel's spring, per unit of chassis mass.
    WheelStiffness(u8),
    /// A wheel's damper, per unit of chassis mass.
    WheelDamping(u8),
    /// A wheel's tyre grip.
    WheelGrip(u8),
}

/// A Vehicle's checkbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VehicleFlag {
    /// The default keys and gamepad drive it.
    Controls,
    /// A wheel turns with the steering.
    WheelSteers(u8),
    /// The engine turns a wheel.
    WheelDrives(u8),
}

/// The field's allowed range.
#[must_use]
pub fn range(field: VehicleField) -> (f32, f32) {
    use VehicleField as V;
    match field {
        V::Acceleration | V::Braking | V::Grip => (0.0, 500.0),
        V::TopSpeed | V::ReverseSpeed => (0.0, 300.0),
        V::SteerAngle => (0.0, 89.0),
        V::Wheelbase => (0.01, 100.0),
        V::WheelPosition(..) => (-100.0, 100.0),
        V::WheelRadius(_) => (0.01, 10.0),
        V::WheelSuspension(_) | V::WheelTravel(_) => (0.0, 10.0),
        V::WheelStiffness(_) | V::WheelDamping(_) => (0.0, 1000.0),
        V::WheelGrip(_) => (0.0, 100.0),
    }
}

/// How much one pixel of scrubbing changes the field.
#[must_use]
pub fn scrub_step(field: VehicleField) -> f32 {
    use VehicleField as V;
    match field {
        V::Acceleration | V::Braking | V::Grip | V::TopSpeed | V::ReverseSpeed => 0.1,
        V::SteerAngle | V::WheelStiffness(_) => 0.25,
        V::Wheelbase | V::WheelPosition(..) | V::WheelDamping(_) | V::WheelGrip(_) => 0.02,
        V::WheelRadius(_) | V::WheelSuspension(_) | V::WheelTravel(_) => 0.005,
    }
}

fn wheel(vehicle: &Vehicle, i: u8) -> Option<&Wheel> {
    vehicle.wheels.get(usize::from(i))
}

fn wheel_mut(vehicle: &mut Vehicle, i: u8) -> Option<&mut Wheel> {
    vehicle.wheels.get_mut(usize::from(i))
}

/// The field's value, or `None` when the entity lacks the Vehicle (or
/// the wheel).
#[must_use]
pub fn get(data: &EntityData, field: VehicleField) -> Option<f32> {
    use VehicleField as V;
    let v = data.vehicle.as_ref()?;
    Some(match field {
        V::Acceleration => v.acceleration,
        V::Braking => v.braking,
        V::TopSpeed => v.top_speed,
        V::ReverseSpeed => v.reverse_speed,
        V::SteerAngle => v.steer_angle,
        V::Grip => v.grip,
        V::Wheelbase => v.wheelbase,
        V::WheelPosition(i, a) => wheel(v, i)?.position[usize::from(a.min(2))],
        V::WheelRadius(i) => wheel(v, i)?.radius,
        V::WheelSuspension(i) => wheel(v, i)?.suspension,
        V::WheelTravel(i) => wheel(v, i)?.travel,
        V::WheelStiffness(i) => wheel(v, i)?.stiffness,
        V::WheelDamping(i) => wheel(v, i)?.damping,
        V::WheelGrip(i) => wheel(v, i)?.grip,
    })
}

/// Writes a field (already clamped). Returns false without the Vehicle
/// or the wheel.
pub fn set(data: &mut EntityData, field: VehicleField, value: f32) -> bool {
    use VehicleField as V;
    let Some(v) = data.vehicle.as_mut() else {
        return false;
    };
    let slot = match field {
        V::Acceleration => Some(&mut v.acceleration),
        V::Braking => Some(&mut v.braking),
        V::TopSpeed => Some(&mut v.top_speed),
        V::ReverseSpeed => Some(&mut v.reverse_speed),
        V::SteerAngle => Some(&mut v.steer_angle),
        V::Grip => Some(&mut v.grip),
        V::Wheelbase => Some(&mut v.wheelbase),
        V::WheelPosition(i, a) => wheel_mut(v, i).map(|w| &mut w.position[usize::from(a.min(2))]),
        V::WheelRadius(i) => wheel_mut(v, i).map(|w| &mut w.radius),
        V::WheelSuspension(i) => wheel_mut(v, i).map(|w| &mut w.suspension),
        V::WheelTravel(i) => wheel_mut(v, i).map(|w| &mut w.travel),
        V::WheelStiffness(i) => wheel_mut(v, i).map(|w| &mut w.stiffness),
        V::WheelDamping(i) => wheel_mut(v, i).map(|w| &mut w.damping),
        V::WheelGrip(i) => wheel_mut(v, i).map(|w| &mut w.grip),
    };
    match slot {
        Some(slot) if value.is_finite() => {
            *slot = value;
            true
        }
        _ => false,
    }
}

/// The checkbox's state, or `None` without the Vehicle (or the wheel).
#[must_use]
pub fn get_flag(data: &EntityData, flag: VehicleFlag) -> Option<bool> {
    let v = data.vehicle.as_ref()?;
    Some(match flag {
        VehicleFlag::Controls => v.controls,
        VehicleFlag::WheelSteers(i) => wheel(v, i)?.steers,
        VehicleFlag::WheelDrives(i) => wheel(v, i)?.drives,
    })
}

/// Flips the checkbox. Returns false without the Vehicle (or the wheel).
pub fn toggle(data: &mut EntityData, flag: VehicleFlag) -> bool {
    let Some(v) = data.vehicle.as_mut() else {
        return false;
    };
    let slot = match flag {
        VehicleFlag::Controls => Some(&mut v.controls),
        VehicleFlag::WheelSteers(i) => wheel_mut(v, i).map(|w| &mut w.steers),
        VehicleFlag::WheelDrives(i) => wheel_mut(v, i).map(|w| &mut w.drives),
    };
    match slot {
        Some(b) => {
            *b = !*b;
            true
        }
        None => false,
    }
}

/// Adds a wheel copied from the last one (mirrored across the chassis,
/// so pairs come quickly), or a default wheel. Returns false without a
/// Vehicle or past 16 wheels.
pub fn add_wheel(data: &mut EntityData) -> bool {
    let Some(v) = data.vehicle.as_mut() else {
        return false;
    };
    if v.wheels.len() >= 16 {
        return false;
    }
    let mut w = v.wheels.last().cloned().unwrap_or_default();
    w.position[0] = -w.position[0];
    w.node = format!("wheel_{}", v.wheels.len() + 1);
    v.wheels.push(w);
    true
}

/// Removes the last wheel. Returns false without one.
pub fn remove_wheel(data: &mut EntityData) -> bool {
    data.vehicle.as_mut().and_then(|v| v.wheels.pop()).is_some()
}

/// A line under the Vehicle's rows when something keeps it from driving.
#[must_use]
pub fn hint(data: &EntityData) -> Option<&'static str> {
    let v = data.vehicle.as_ref()?;
    let dynamic = data
        .rigid_body
        .as_ref()
        .is_some_and(|b| b.body_type == automata_physics::BodyType::Dynamic);
    let flat = crate::doc::is_2d(data);
    Some(if !dynamic {
        "Needs a dynamic Rigidbody: it's the chassis."
    } else if data.collider_3d.is_none() && data.collider_2d.is_none() {
        "Needs a collider: it gives the chassis its weight."
    } else if flat {
        "Top-down car: drives along its +Y; wheels are ignored."
    } else if v.wheels.is_empty() {
        "Add wheels: a 3D vehicle rides on them."
    } else if !v.wheels.iter().any(|w| w.drives) {
        "No wheel drives: tick Drives on some."
    } else if v.controls {
        "W/S or triggers drive, A/D or the stick steer, Space brakes."
    } else {
        "Scripts drive it: entity.vehicle.throttle / steer / brake."
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::ComponentKind;
    use crate::fields::{self, Field, Flag};

    #[test]
    fn adding_a_vehicle_makes_a_four_wheeled_car() {
        let mut d = EntityData::default();
        ComponentKind::Vehicle.add_to(&mut d);
        assert!(d.collider_3d.is_some());
        assert_eq!(d.vehicle.as_ref().unwrap().wheels.len(), 4);
        assert_eq!(
            fields::get(&d, Field::Vehicle(VehicleField::TopSpeed)),
            Some(20.0)
        );
        assert_eq!(
            fields::get(&d, Field::Vehicle(VehicleField::WheelRadius(3))),
            Some(0.35)
        );
        assert_eq!(
            fields::get(&d, Field::Vehicle(VehicleField::WheelRadius(4))),
            None
        );
        assert_eq!(
            hint(&d),
            Some("W/S or triggers drive, A/D or the stick steer, Space brakes.")
        );

        let mut flat = EntityData {
            collider_2d: Some(automata_physics::Collider2D::cuboid(1.0, 2.0)),
            ..EntityData::default()
        };
        ComponentKind::Vehicle.add_to(&mut flat);
        assert!(flat.collider_3d.is_none());
        assert_eq!(flat.vehicle.as_ref().unwrap().wheels.len(), 0);
        assert_eq!(
            hint(&flat),
            Some("Top-down car: drives along its +Y; wheels are ignored.")
        );
    }

    #[test]
    fn vehicle_rows_edit_the_vehicle_and_its_wheels() {
        let mut d = EntityData::default();
        ComponentKind::Vehicle.add_to(&mut d);
        assert!(fields::set(
            &mut d,
            Field::Vehicle(VehicleField::SteerAngle),
            120.0
        ));
        assert_eq!(d.vehicle.as_ref().unwrap().steer_angle, 89.0);
        assert!(fields::set(
            &mut d,
            Field::Vehicle(VehicleField::WheelPosition(1, 1)),
            0.5
        ));
        assert_eq!(d.vehicle.as_ref().unwrap().wheels[1].position[1], 0.5);

        assert_eq!(
            fields::get_flag(&d, Flag::Vehicle(VehicleFlag::WheelSteers(0))),
            Some(true)
        );
        assert!(fields::toggle(
            &mut d,
            Flag::Vehicle(VehicleFlag::WheelDrives(0))
        ));
        assert!(
            d.vehicle.as_ref().unwrap().wheels[0].drives,
            "front wheels now drive too"
        );
        assert!(fields::toggle(&mut d, Flag::Vehicle(VehicleFlag::Controls)));
        assert_eq!(
            hint(&d),
            Some("Scripts drive it: entity.vehicle.throttle / steer / brake.")
        );

        assert!(add_wheel(&mut d));
        let v = d.vehicle.as_ref().unwrap();
        assert_eq!(v.wheels.len(), 5);
        assert_eq!(v.wheels[4].position[0], -v.wheels[3].position[0]);
        assert!(remove_wheel(&mut d) && remove_wheel(&mut d));
        assert_eq!(d.vehicle.as_ref().unwrap().wheels.len(), 3);
    }
}
