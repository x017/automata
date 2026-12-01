//! H2b in the 3D world: [`Vehicle`]s on Rapier's ray-cast vehicle. The
//! shared rules are in [`crate::vehicle`].

use std::collections::HashMap;

use automata_scene::{Entity, SceneWorld};
use glam::Vec3;
use r3::control::{DynamicRayCastVehicleController, WheelTuning};
use r3::dynamics::RigidBodyHandle;
use r3::pipeline::QueryFilter;
use rapier3d as r3;

use super::PhysicsWorld3D;
use crate::vehicle::{steer_toward, Vehicle, VehicleState, WheelState};

/// One vehicle as built: Rapier's controller for its chassis, the
/// settings it was built from, and its inputs this step.
pub(super) struct VehicleSlot {
    body: RigidBodyHandle,
    controller: DynamicRayCastVehicleController,
    /// The wheels as built (rebuilt when they change).
    wheels: Vec<crate::vehicle::Wheel>,
    settings: Vehicle,
    /// The steering now (-1..1), easing toward the input.
    steering: f32,
}

impl std::fmt::Debug for VehicleSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VehicleSlot")
            .field("wheels", &self.wheels.len())
            .field("steering", &self.steering)
            .finish_non_exhaustive()
    }
}

/// Builds Rapier's controller for `wheels` on the chassis `body`.
fn build(
    body: RigidBodyHandle,
    wheels: &[crate::vehicle::Wheel],
) -> DynamicRayCastVehicleController {
    let mut controller = DynamicRayCastVehicleController::new(body);
    controller.index_up_axis = 1;
    controller.index_forward_axis = 2;
    for wheel in wheels {
        let w = wheel.sanitized();
        let tuning = WheelTuning {
            suspension_stiffness: w.stiffness,
            suspension_compression: w.damping,
            suspension_damping: w.damping,
            max_suspension_travel: w.travel,
            side_friction_stiffness: 1.0,
            friction_slip: w.grip,
            // Per wheel, in newtons: generous, the spring sets the ride.
            max_suspension_force: f32::MAX,
        };
        // Axle +X: the wheel rolls toward -Z (normal × axle).
        controller.add_wheel(
            Vec3::from_array(w.position),
            Vec3::NEG_Y,
            Vec3::X,
            w.suspension,
            w.radius,
            &tuning,
        );
    }
    controller
}

impl PhysicsWorld3D {
    /// Reads the scene's vehicles: builds a controller for each new one
    /// (or one whose wheels changed) and takes their settings and inputs.
    /// Called from `sync_from_scene`.
    pub(super) fn sync_vehicles(&mut self, scene: &SceneWorld) {
        let mut live: HashMap<Entity, Vehicle> = HashMap::new();
        for (entity, vehicle) in &mut scene.query::<(Entity, &Vehicle)>() {
            if self.entity_bodies.contains_key(&entity) {
                live.insert(entity, vehicle.clone());
            }
        }
        self.vehicles.retain(|e, _| live.contains_key(e));
        for (entity, settings) in live {
            let Some(&body) = self.entity_bodies.get(&entity) else {
                continue;
            };
            let rebuild = self
                .vehicles
                .get(&entity)
                .is_none_or(|s| s.body != body || s.wheels != settings.wheels);
            if rebuild {
                let steering = self.vehicles.get(&entity).map_or(0.0, |s| s.steering);
                self.vehicles.insert(
                    entity,
                    VehicleSlot {
                        body,
                        controller: build(body, &settings.wheels),
                        wheels: settings.wheels.clone(),
                        settings,
                        steering,
                    },
                );
            } else if let Some(slot) = self.vehicles.get_mut(&entity) {
                slot.settings = settings;
            }
        }
    }

    /// Drives every vehicle for a step of `dt` seconds: suspension, grip,
    /// engine, brakes and steering as impulses on the chassis, before the
    /// solver runs.
    pub(super) fn drive_vehicles(&mut self, dt: f32) {
        for slot in self.vehicles.values_mut() {
            let Some(chassis) = self.bodies.get(slot.body) else {
                continue;
            };
            if !chassis.is_dynamic() || slot.controller.wheels().is_empty() {
                continue;
            }
            let mass = chassis.mass();
            let forward = chassis.rotation() * Vec3::NEG_Z;
            let speed = forward.dot(chassis.linvel());
            let (throttle, steer, brake_in) = slot.settings.inputs();
            let (drive, brake) = slot.settings.drive(speed);
            slot.steering = steer_toward(slot.steering, steer, dt);
            let angle = slot.steering * slot.settings.max_steer();
            let driven = slot.wheels.iter().filter(|w| w.drives).count().max(1);
            let count = slot.wheels.len().max(1);
            #[allow(clippy::cast_precision_loss)] // a handful of wheels
            let (driven, count) = (driven as f32, count as f32);
            for (wheel, w) in slot.controller.wheels_mut().iter_mut().zip(&slot.wheels) {
                wheel.steering = if w.steers { -angle } else { 0.0 };
                wheel.engine_force = if w.drives { drive * mass / driven } else { 0.0 };
                // Rapier's brake is the most impulse per step that may
                // stop the wheel; split over the wheels on the ground.
                wheel.brake = brake * mass * dt / count;
            }
            if throttle != 0.0 || brake_in > 0.0 || steer != 0.0 {
                if let Some(b) = self.bodies.get_mut(slot.body) {
                    b.wake_up(true);
                }
            }
            let groups = self
                .bodies
                .get(slot.body)
                .and_then(|b| b.colliders().first().copied())
                .and_then(|c| self.colliders.get(c))
                .map(r3::geometry::Collider::collision_groups);
            let mut filter = QueryFilter::exclude_dynamic()
                .exclude_sensors()
                .exclude_rigid_body(slot.body);
            if let Some(groups) = groups {
                filter = filter.groups(groups);
            }
            let queries = self.broad_phase.as_query_pipeline_mut(
                self.narrow_phase.query_dispatcher(),
                &mut self.bodies,
                &mut self.colliders,
                filter,
            );
            slot.controller.update_vehicle(dt, queries);
        }
    }

    /// After a step: writes each vehicle's [`VehicleState`].
    pub(super) fn report_vehicles(&self, scene: &mut SceneWorld) {
        for &entity in self.vehicles.keys() {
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

    /// What `entity`'s vehicle did in the last step, if it's a vehicle.
    #[must_use]
    pub fn vehicle_state(&self, entity: Entity) -> Option<VehicleState> {
        let slot = self.vehicles.get(&entity)?;
        let chassis = self.bodies.get(slot.body)?;
        let forward = chassis.rotation() * Vec3::NEG_Z;
        let wheels: Vec<WheelState> = slot
            .controller
            .wheels()
            .iter()
            .map(|w| WheelState {
                contact: w.raycast_info().is_in_contact,
                spin: w.rotation,
                steer: -w.steering,
                suspension: w.raycast_info().suspension_length,
            })
            .collect();
        Some(VehicleState {
            speed: forward.dot(chassis.linvel()),
            grounded: wheels.iter().any(|w| w.contact),
            steering: slot.steering,
            wheels,
        })
    }
}
