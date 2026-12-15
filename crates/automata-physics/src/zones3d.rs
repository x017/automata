//! H2a in the 3D world: Force Zones, surface speed and kinematic bodies
//! that carry the characters standing on them. The shared rules are in
//! [`crate::zones`].

use crate::det::{Map, Set};

use automata_scene::{Entity, SceneWorld, Transform};
use glam::{Quat, Vec3};
use r3::dynamics::RigidBodyHandle;
use r3::geometry::ColliderHandle;
use r3::math::{Pose, Vector};
use r3::parry::query::ShapeCastOptions;
use r3::pipeline::QueryFilter;
use rapier3d as r3;

use super::PhysicsWorld3D;
use crate::components::Collider3D;
use crate::zones::{launched, surface_velocity, ForceZone};

/// How far below its feet a character looks for what it stands on (m).
const GROUND_PROBE: f32 = 0.12;

/// One Force Zone as built: its entity, its sensor and its settings.
#[derive(Debug, Clone)]
struct ZoneSlot {
    entity: Entity,
    collider: ColliderHandle,
    zone: ForceZone,
}

/// The zones' and surfaces' state between steps.
#[derive(Debug, Default, Clone)]
pub(super) struct ZoneState {
    zones: Vec<ZoneSlot>,
    /// Colliders with a surface speed, in their local axes.
    pub(super) surfaces: Map<ColliderHandle, Vector>,
    /// What was inside each zone last step: (zone entity, body).
    inside: Set<(Entity, RigidBodyHandle)>,
    /// Each character's acceleration from the zones it's in this step.
    forces: Map<Entity, Vec3>,
    /// Characters launched by an impulse zone this frame.
    launches: Map<Entity, Vec3>,
    /// Launches no Character Motor has taken yet: kept across frames, as
    /// motors run at the next step (scripts read `launches` the same
    /// frame).
    motor_launches: Map<Entity, Vec3>,
    /// What each character stood on after its last move, and the up
    /// direction it stood by.
    standing: Map<Entity, (ColliderHandle, Vec3)>,
}

/// A character to carry this step: its ground and where that started.
pub(super) struct CarryStart {
    entity: Entity,
    ground: ColliderHandle,
    up: Vec3,
    from: Pose,
}

impl ZoneState {
    /// Forgets an entity (despawned or its body removed).
    pub(super) fn forget(&mut self, entity: Entity) {
        self.forces.swap_remove(&entity);
        self.launches.swap_remove(&entity);
        self.motor_launches.swap_remove(&entity);
        self.standing.swap_remove(&entity);
        self.zones.retain(|z| z.entity != entity);
        self.inside.retain(|(z, _)| *z != entity);
    }
}

impl PhysicsWorld3D {
    /// Reads the scene's Force Zones and surface speeds. Called from
    /// `sync_motion`, which turns the contact hook on for the surfaces.
    pub(super) fn sync_zones(&mut self, scene: &SceneWorld) {
        let mut zones = Vec::new();
        let mut surfaces = Map::new();
        for (entity, collider, zone) in
            &mut scene.query::<(Entity, &Collider3D, Option<&ForceZone>)>()
        {
            let Some(&handle) = self.entity_colliders.get(&entity) else {
                continue;
            };
            let s = Vec3::from_array(collider.surface_speed);
            if s.is_finite() && s != Vec3::ZERO {
                surfaces.insert(handle, s);
            }
            if let Some(zone) = zone.filter(|z| z.active()) {
                zones.push(ZoneSlot {
                    entity,
                    collider: handle,
                    zone: zone.clone(),
                });
            }
        }
        self.zones.zones = zones;
        self.zones.surfaces = surfaces;
        let live: Set<Entity> = self.zones.zones.iter().map(|z| z.entity).collect();
        self.zones.inside.retain(|(z, _)| live.contains(z));
    }

    /// Starts a drawn frame: launches already handed to scripts go. Call
    /// once per frame, before its steps.
    pub fn begin_frame(&mut self) {
        self.zones.launches.clear();
        self.frame_hits.clear();
        self.frame_shots.clear();
    }

    /// The acceleration (m/s²) the Force Zones give `entity` this step
    /// (zero outside them). Characters add it to their own velocity.
    #[must_use]
    pub fn zone_force(&self, entity: Entity) -> Vec3 {
        self.zones
            .forces
            .get(&entity)
            .copied()
            .unwrap_or(Vec3::ZERO)
    }

    /// The launch velocity an impulse zone gave the character `entity`
    /// this frame, if one did.
    #[must_use]
    pub fn launch(&self, entity: Entity) -> Option<Vec3> {
        self.zones.launches.get(&entity).copied()
    }

    /// The launches since Character Motors last took them (each taken
    /// once).
    pub(crate) fn take_motor_launches(&mut self) -> Map<Entity, Vec3> {
        std::mem::take(&mut self.zones.motor_launches)
    }

    /// What the character `entity` is standing on, if anything.
    #[must_use]
    pub fn ground_of(&self, entity: Entity) -> Option<Entity> {
        let (collider, _) = self.zones.standing.get(&entity)?;
        self.entity_for_collider(*collider)
    }

    /// Pushes what's inside each Force Zone for a step of `dt` seconds:
    /// dynamic bodies directly, characters through
    /// [`zone_force`](Self::zone_force) and [`launch`](Self::launch).
    pub(super) fn apply_zones(&mut self, dt: f32) {
        self.zones.forces.clear();
        if self.zones.zones.is_empty() {
            self.zones.inside.clear();
            return;
        }
        let mut inside = Set::new();
        // (body, entity, acceleration, launch) for each body in a zone.
        let mut pushes: Vec<(RigidBodyHandle, Option<Entity>, Vec3, Vec3)> = Vec::new();
        for slot in &self.zones.zones {
            let Some(zc) = self.colliders.get(slot.collider) else {
                continue;
            };
            if !zc.is_enabled() {
                continue;
            }
            let pose = *zc.position();
            let reach = zc.shape().compute_local_bounding_sphere().radius;
            let direction = pose.rotation * slot.zone.local_direction();
            let own_body = zc.parent();
            let query = self.broad_phase.as_query_pipeline(
                self.narrow_phase.query_dispatcher(),
                &self.bodies,
                &self.colliders,
                QueryFilter::exclude_fixed()
                    .exclude_sensors()
                    .exclude_collider(slot.collider)
                    .groups(zc.collision_groups()),
            );
            let mut seen = Set::new();
            for (_, c) in query.intersect_shape(pose, zc.shape()) {
                let Some(body) = c.parent().filter(|b| Some(*b) != own_body) else {
                    continue;
                };
                if !seen.insert(body) {
                    continue;
                }
                let Some(rb) = self.bodies.get(body) else {
                    continue;
                };
                let entity = self.body_entities.get(&body).copied();
                let character = entity.filter(|e| self.controllers.contains_key(e));
                if !rb.is_dynamic() && character.is_none() {
                    continue; // other kinematic bodies go where they're told
                }
                let at = if character.is_some() {
                    c.position().translation
                } else {
                    rb.center_of_mass()
                };
                let accel = slot
                    .zone
                    .acceleration(direction, pose.translation, reach, at);
                let entered = inside.insert((slot.entity, body))
                    && !self.zones.inside.contains(&(slot.entity, body));
                let launch = if entered {
                    slot.zone.launch(direction, pose.translation, reach, at)
                } else {
                    Vec3::ZERO
                };
                pushes.push((body, character, accel, launch));
            }
        }
        self.zones.inside = inside;
        for (body, character, accel, launch) in pushes {
            if let Some(entity) = character {
                *self.zones.forces.entry(entity).or_insert(Vec3::ZERO) += accel;
                if launch != Vec3::ZERO {
                    let had = self.zones.launches.entry(entity).or_insert(Vec3::ZERO);
                    *had = launched(*had, launch);
                    let had = self
                        .zones
                        .motor_launches
                        .entry(entity)
                        .or_insert(Vec3::ZERO);
                    *had = launched(*had, launch);
                }
                continue;
            }
            let Some(rb) = self.bodies.get_mut(body) else {
                continue;
            };
            if accel != Vec3::ZERO {
                // Mass times acceleration, as an impulse over the step: the
                // same drift for a pebble and a crate.
                rb.apply_impulse(accel * rb.mass() * dt, true);
            }
            if launch != Vec3::ZERO {
                rb.set_linvel(launched(rb.linvel(), launch), true);
            }
        }
    }

    /// Finds what a character standing at `at` rests on: a short cast of
    /// its shape down along `up`. Remembers it for carrying.
    pub(super) fn record_ground(
        &mut self,
        entity: Entity,
        body: RigidBodyHandle,
        shape: &dyn r3::parry::shape::Shape,
        at: &Pose,
        up: Vec3,
        skip: &Set<ColliderHandle>,
    ) {
        let Some(groups) = self
            .entity_colliders
            .get(&entity)
            .and_then(|h| self.colliders.get(*h))
            .map(r3::geometry::Collider::collision_groups)
        else {
            return;
        };
        let pass = |h: ColliderHandle, _: &r3::geometry::Collider| !skip.contains(&h);
        let query = self.broad_phase.as_query_pipeline(
            self.narrow_phase.query_dispatcher(),
            &self.bodies,
            &self.colliders,
            QueryFilter::default()
                .exclude_rigid_body(body)
                .exclude_sensors()
                .groups(groups)
                .predicate(&pass),
        );
        let options = ShapeCastOptions {
            max_time_of_impact: GROUND_PROBE,
            target_distance: 0.0,
            stop_at_penetration: true,
            compute_impact_geometry_on_penetration: true,
        };
        let hit = query
            .cast_shape(at, -up, shape, options)
            .filter(|(_, hit)| hit.normal1.dot(up) > 0.3 || hit.time_of_impact <= 0.0);
        match hit {
            Some((ground, _)) => {
                self.zones.standing.insert(entity, (ground, up));
            }
            None => {
                self.zones.standing.swap_remove(&entity);
            }
        }
    }

    /// Notes the characters to carry this step: those standing on a
    /// kinematic body or a moving surface, with where it is now.
    pub(super) fn carry_starts(&self) -> Vec<CarryStart> {
        self.zones
            .standing
            .iter()
            .filter_map(|(&entity, &(ground, up))| {
                let c = self.colliders.get(ground)?;
                let moving_body = c
                    .parent()
                    .and_then(|b| self.bodies.get(b))
                    .is_some_and(r3::dynamics::RigidBody::is_kinematic);
                if !moving_body && !self.zones.surfaces.contains_key(&ground) {
                    return None;
                }
                Some(CarryStart {
                    entity,
                    ground,
                    up,
                    from: self.ground_pose(ground)?,
                })
            })
            .collect()
    }

    /// Where a ground collider is: its body's pose (a kinematic body's
    /// collider can already sit at its next target between steps) times
    /// its place on the body.
    fn ground_pose(&self, ground: ColliderHandle) -> Option<Pose> {
        let c = self.colliders.get(ground)?;
        match c.parent().and_then(|b| self.bodies.get(b)) {
            Some(rb) => Some(*rb.position() * c.position_wrt_parent().copied().unwrap_or_default()),
            None => Some(*c.position()),
        }
    }

    /// Moves each carried character as its ground moved this step (and
    /// turns it as the ground turned about `up`), plus the ground's surface
    /// speed. The move collides with everything but that ground.
    pub(super) fn carry_characters(
        &mut self,
        scene: &mut SceneWorld,
        starts: Vec<CarryStart>,
        dt: f32,
    ) {
        let mut moved = false;
        for start in starts {
            let Some(c) = self.colliders.get(start.ground) else {
                continue;
            };
            let ground_body = c.parent();
            let Some(to) = self.ground_pose(start.ground) else {
                continue;
            };
            let delta = to * start.from.inverse();
            let Some(&body) = self.entity_bodies.get(&start.entity) else {
                continue;
            };
            let Some(&own) = self.entity_colliders.get(&start.entity) else {
                continue;
            };
            let Some(controller) = self.controllers.get(&start.entity).copied() else {
                continue;
            };
            let Some(me) = self.colliders.get(own) else {
                continue;
            };
            let at = *me.position();
            let mut shift = delta.transform_point(at.translation) - at.translation;
            if let Some(&local) = self.zones.surfaces.get(&start.ground) {
                shift += surface_velocity(local, to.rotation, start.up) * dt;
            }
            let twist = twist_about(delta.rotation, start.up);
            if shift.length_squared() < 1e-12 && twist.angle_between(Quat::IDENTITY) < 1e-6 {
                continue;
            }
            let shape = me.shared_shape().clone();
            let groups = me.collision_groups();
            let skip_ground = |h: ColliderHandle, co: &r3::geometry::Collider| {
                h != start.ground && (ground_body.is_none() || co.parent() != ground_body)
            };
            // No bodies, as in `move_character`: no carrying by Rapier too.
            let no_bodies = r3::dynamics::RigidBodySet::new();
            let query = self.broad_phase.as_query_pipeline(
                self.narrow_phase.query_dispatcher(),
                &no_bodies,
                &self.colliders,
                QueryFilter::default()
                    .exclude_rigid_body(body)
                    .exclude_sensors()
                    .groups(groups)
                    .predicate(&skip_ground),
            );
            let carrier = r3::control::KinematicCharacterController {
                snap_to_ground: None,
                autostep: None,
                ..controller
            };
            let movement = carrier.move_shape(dt, &query, &*shape, &at, shift, |_| {});
            let actual = movement.translation;
            if let Ok(mut t) = scene.get::<&mut Transform>(start.entity) {
                t.position += actual;
                t.rotation = (twist * t.rotation).normalize();
            }
            if let Some(rb) = self.bodies.get_mut(body) {
                let p = rb.translation();
                rb.set_translation(p + actual, false);
                moved = true;
            }
        }
        if moved {
            self.bodies
                .propagate_modified_body_positions_to_colliders(&mut self.colliders);
        }
    }
}

/// The part of `rotation` that turns about `axis` (a spinning platform's
/// spin, without its wobble).
fn twist_about(rotation: Quat, axis: Vec3) -> Quat {
    let axis = axis.normalize_or(Vec3::Y);
    let along = axis * Vec3::new(rotation.x, rotation.y, rotation.z).dot(axis);
    let twist = Quat::from_xyzw(along.x, along.y, along.z, rotation.w);
    if twist.length_squared() < 1e-12 {
        Quat::IDENTITY
    } else {
        twist.normalize()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twist_keeps_only_the_spin_about_the_axis() {
        let spin = Quat::from_rotation_y(0.4);
        let tilt = Quat::from_rotation_x(0.3);
        let t = twist_about(spin * tilt, Vec3::Y);
        let (axis, angle) = t.to_axis_angle();
        assert!(axis.dot(Vec3::Y).abs() > 0.999, "{axis}");
        assert!(angle > 0.3 && angle < 0.5, "{angle}");
        assert_eq!(
            twist_about(tilt, Vec3::Y).angle_between(Quat::IDENTITY),
            0.0
        );
    }
}
