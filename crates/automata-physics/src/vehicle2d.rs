//! H2b in the 2D world: top-down cars. No wheels are simulated: the
//! engine and brakes act along the body's local +Y, grip takes away
//! sideways sliding, and the car turns in proportion to its speed. The
//! shared rules are in [`crate::vehicle`].

use crate::det::Map;

use automata_scene::{Entity, SceneWorld};
use glam::Vec2;
use rapier2d as r2;

use super::PhysicsWorld2D;
use crate::vehicle::{steer_toward, Vehicle, VehicleState};

/// How quickly the car's spin follows its steering (per second): a crash
/// can still spin it, briefly.
const TURN_FOLLOW: f32 = 12.0;

/// One car as driven: its settings and steering now.
#[derive(Debug, Clone)]
pub(super) struct CarSlot {
    body: r2::dynamics::RigidBodyHandle,
    settings: Vehicle,
    steering: f32,
}

impl PhysicsWorld2D {
    /// Reads the scene's vehicles (bodies in this world). Called from
    /// `sync_from_scene`.
    pub(super) fn sync_vehicles(&mut self, scene: &SceneWorld) {
        let mut live: Map<Entity, Vehicle> = Map::new();
        for (entity, vehicle) in &mut scene.query::<(Entity, &Vehicle)>() {
            if self.entity_bodies.contains_key(&entity) {
                live.insert(entity, vehicle.clone());
            }
        }
        self.cars.retain(|e, _| live.contains_key(e));
        for (entity, settings) in live {
            let Some(&body) = self.entity_bodies.get(&entity) else {
                continue;
            };
            let steering = self.cars.get(&entity).map_or(0.0, |c| c.steering);
            self.cars.insert(
                entity,
                CarSlot {
                    body,
                    settings,
                    steering,
                },
            );
        }
    }

    /// Drives every car for a step of `dt` seconds, before the solver.
    pub(super) fn drive_cars(&mut self, dt: f32) {
        for car in self.cars.values_mut() {
            let Some(rb) = self.bodies.get_mut(car.body) else {
                continue;
            };
            if !rb.is_dynamic() {
                continue;
            }
            // Seen from above: no gravity.
            rb.set_gravity_scale(0.0, false);
            let angle = rb.rotation().angle();
            let forward = Vec2::new(-crate::det::sin(angle), crate::det::cos(angle));
            let right = Vec2::new(forward.y, -forward.x);
            let v = rb.linvel();
            let (mut speed, mut side) = (v.dot(forward), v.dot(right));
            let (throttle, steer, brake_in) = car.settings.inputs();
            let (drive, brake) = car.settings.drive(speed);
            speed += drive * dt;
            let slow = brake * dt;
            speed = if speed > 0.0 {
                (speed - slow).max(0.0)
            } else {
                (speed + slow).min(0.0)
            };
            let grip = if car.settings.grip.is_finite() {
                car.settings.grip.max(0.0)
            } else {
                0.0
            };
            side -= side.clamp(-grip * dt, grip * dt);
            rb.set_linvel(forward * speed + right * side, false);
            car.steering = steer_toward(car.steering, steer, dt);
            let base = if car.settings.wheelbase.is_finite() {
                car.settings.wheelbase.max(0.05)
            } else {
                2.0
            };
            // Right (positive steer) turns clockwise: a negative spin.
            let target = -speed * crate::det::tan(car.steering * car.settings.max_steer()) / base;
            let spin = rb.angvel();
            rb.set_angvel(spin + (target - spin) * (TURN_FOLLOW * dt).min(1.0), false);
            if throttle != 0.0 || brake_in > 0.0 || steer != 0.0 || speed.abs() > 1e-3 {
                rb.wake_up(true);
            }
        }
    }

    /// After a step: writes each car's [`VehicleState`].
    pub(super) fn report_cars(&self, scene: &mut SceneWorld) {
        for &entity in self.cars.keys() {
            let Some(state) = self.vehicle_state(entity) else {
                continue;
            };
            let had = scene.get::<&mut VehicleState>(entity).map(|mut s| {
                *s = state.clone();
            });
            if had.is_err() {
                let _ = scene.insert_one(entity, state);
            }
        }
    }

    /// What `entity`'s car did in the last step, if it's a vehicle.
    #[must_use]
    pub fn vehicle_state(&self, entity: Entity) -> Option<VehicleState> {
        let car = self.cars.get(&entity)?;
        let rb = self.bodies.get(car.body)?;
        let angle = rb.rotation().angle();
        let forward = Vec2::new(-crate::det::sin(angle), crate::det::cos(angle));
        Some(VehicleState {
            speed: rb.linvel().dot(forward),
            grounded: true,
            steering: car.steering,
            wheels: Vec::new(),
        })
    }
}
