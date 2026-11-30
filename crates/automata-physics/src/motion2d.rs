//! H1c in the 2D world: locked axes, fast bodies (CCD), max speed, one-way
//! colliders (and one-way tilemap cells) and dropping through them. The
//! shared rules are in [`crate::one_way`]; this mirrors `motion3d.rs`.

use std::collections::{HashMap, HashSet};

use automata_scene::{Entity, SceneWorld};
use r2::dynamics::{LockedAxes, RigidBodyHandle};
use r2::geometry::{ColliderHandle, ColliderSet};
use r2::math::{Pose, Vector};
use r2::pipeline::{ActiveHooks, ContactModificationContext, PhysicsHooks};
use rapier2d as r2;

use super::PhysicsWorld2D;
use crate::components::{Collider2D, RigidBody};
use crate::one_way::{character_meets, contact_state, DropThrough, ALLOWED_COS};

/// The rapier axes a body's locks stand for.
pub(super) fn locked_axes(body: &RigidBody) -> LockedAxes {
    // A 2D body turns only about Z.
    let flags = [
        (body.lock_position[0], LockedAxes::TRANSLATION_LOCKED_X),
        (body.lock_position[1], LockedAxes::TRANSLATION_LOCKED_Y),
        (body.lock_rotation[2], LockedAxes::ROTATION_LOCKED),
    ];
    flags
        .into_iter()
        .filter(|(on, _)| *on)
        .fold(LockedAxes::empty(), |acc, (_, f)| acc | f)
}

/// `velocity` without the parts along locked axes.
pub(super) fn unlocked(axes: LockedAxes, velocity: glam::Vec3) -> glam::Vec3 {
    let keep = |flag: LockedAxes, v: f32| if axes.contains(flag) { 0.0 } else { v };
    glam::Vec3::new(
        keep(LockedAxes::TRANSLATION_LOCKED_X, velocity.x),
        keep(LockedAxes::TRANSLATION_LOCKED_Y, velocity.y),
        keep(LockedAxes::TRANSLATION_LOCKED_Z, velocity.z),
    )
}

/// The contact hook for one-way colliders.
pub(super) struct OneWayHooks<'a> {
    /// Each one-way collider's solid side, in its local axes.
    pub dirs: &'a HashMap<ColliderHandle, Vector>,
    /// Colliders of entities dropping through right now.
    pub dropping: &'a HashSet<ColliderHandle>,
}

impl PhysicsHooks for OneWayHooks<'_> {
    fn modify_solver_contacts(&self, context: &mut ContactModificationContext<'_>) {
        let (platform, other, flip) = if self.dirs.contains_key(&context.collider1) {
            (context.collider1, context.collider2, false)
        } else if self.dirs.contains_key(&context.collider2) {
            (context.collider2, context.collider1, true)
        } else {
            return;
        };
        let Some(c) = context.colliders.get(platform) else {
            return;
        };
        let dir = c.position().rotation * self.dirs[&platform];
        let dropping = self.dropping.contains(&other);
        let Some(rigid) = context.rigid_mut() else {
            return;
        };
        // The normal points out of collider 1.
        let n = if flip { -*rigid.normal } else { *rigid.normal };
        let keep = contact_state(
            rigid.user_data,
            n.dot(dir) >= ALLOWED_COS,
            rigid.solver_contacts.iter().all(|p| p.dist > 0.0),
            rigid.manifold.local_n1.length_squared() > 0.1,
            rigid.solver_contacts.is_empty(),
            dropping,
        );
        if !keep {
            rigid.solver_contacts.clear();
        }
    }
}

/// How far along `dir` a collider reaches: the highest point when
/// `high`, else the lowest (its support point; its box's corners for
/// shapes without one).
fn reach(
    colliders: &ColliderSet,
    handle: ColliderHandle,
    pose: Option<&Pose>,
    dir: Vector,
    high: bool,
) -> Option<f32> {
    let c = colliders.get(handle)?;
    let pose = pose.unwrap_or(c.position());
    let toward = if high { dir } else { -dir };
    if let Some(sm) = c.shape().as_support_map() {
        return Some(sm.support_point(pose, toward).dot(dir));
    }
    let corners = c.shape().compute_aabb(pose).vertices();
    let dots = corners.iter().map(|p| p.dot(dir));
    Some(if high {
        dots.fold(f32::MIN, f32::max)
    } else {
        dots.fold(f32::MAX, f32::min)
    })
}

impl PhysicsWorld2D {
    /// Keeps the one-way table and hooks in step with the colliders, and
    /// takes drop-through requests off their entities.
    pub(super) fn sync_motion(&mut self, scene: &mut SceneWorld) {
        let mut wanted: HashMap<ColliderHandle, Vector> = HashMap::new();
        for (entity, collider) in &mut scene.query::<(Entity, &Collider2D)>() {
            if let (Some(&handle), Some(d)) = (
                self.entity_colliders.get(&entity),
                collider.one_way.and_then(crate::one_way::direction),
            ) {
                wanted.insert(handle, Vector::new(d.x, d.y));
            }
        }
        // One-way tilemap cells: solid from above, in the map's axes.
        self.tile_one_way.retain(|h| self.colliders.contains(*h));
        for &handle in &self.tile_one_way {
            wanted.insert(handle, Vector::new(0.0, 1.0));
        }
        for (&handle, _) in self.one_way.iter().filter(|(h, _)| !wanted.contains_key(h)) {
            if let Some(c) = self.colliders.get_mut(handle) {
                c.set_active_hooks(c.active_hooks() - ActiveHooks::MODIFY_SOLVER_CONTACTS);
            }
        }
        for &handle in wanted.keys() {
            if let Some(c) = self.colliders.get_mut(handle) {
                c.set_active_hooks(c.active_hooks() | ActiveHooks::MODIFY_SOLVER_CONTACTS);
            }
        }
        self.one_way = wanted;

        // Only requests for things in this world: the other world (2D or
        // 3D) takes its own from the same scene.
        let requests: Vec<(Entity, f32)> = scene
            .query::<(Entity, &DropThrough)>()
            .iter()
            .filter(|(e, _)| self.entity_colliders.contains_key(e))
            .map(|(e, d)| (e, d.seconds))
            .collect();
        for (entity, seconds) in requests {
            let _ = scene.remove_one::<DropThrough>(entity);
            self.drop_through(entity, seconds);
        }
        self.drops.retain(|e, _| scene.contains(*e));
    }

    /// Lets `entity` pass through every one-way collider for `seconds`
    /// (a second call while one runs keeps the longer).
    pub fn drop_through(&mut self, entity: Entity, seconds: f32) {
        if seconds.is_finite() && seconds > 0.0 {
            let left = self.drops.entry(entity).or_insert(0.0);
            *left = left.max(seconds);
            // A body resting on a platform is asleep; wake it to fall.
            if let Some(rb) = self
                .entity_bodies
                .get(&entity)
                .and_then(|h| self.bodies.get_mut(*h))
            {
                rb.wake_up(true);
            }
        }
    }

    /// Whether `entity` is dropping through one-way colliders right now.
    #[must_use]
    pub fn dropping(&self, entity: Entity) -> bool {
        self.drops.contains_key(&entity)
    }

    /// The colliders of entities dropping through, for the contact hook.
    pub(super) fn dropping_colliders(&self) -> HashSet<ColliderHandle> {
        self.drops
            .keys()
            .filter_map(|e| self.entity_colliders.get(e).copied())
            .collect()
    }

    /// Counts drops down by a step.
    pub(super) fn tick_drops(&mut self, dt: f32) {
        self.drops.retain(|_, left| {
            *left -= dt;
            *left > 0.0
        });
    }

    /// Cuts every body with a max speed down to it.
    pub(super) fn limit_speeds(&mut self) {
        for (&handle, &max) in &self.max_speeds {
            limit(&mut self.bodies, handle, max);
        }
    }

    /// The one-way colliders a character's move leaves out: those it
    /// doesn't start above, or all of them while it's dropping.
    pub(super) fn one_way_skipped(
        &self,
        entity: Entity,
        character: ColliderHandle,
        at: &Pose,
    ) -> HashSet<ColliderHandle> {
        let dropping = self.dropping(entity);
        self.one_way
            .iter()
            .filter(|(&handle, &local)| {
                let Some(c) = self.colliders.get(handle) else {
                    return false;
                };
                let dir = c.position().rotation * local;
                let low = reach(&self.colliders, character, Some(at), dir, false);
                let high = reach(&self.colliders, handle, None, dir, true);
                match (low, high) {
                    (Some(low), Some(high)) => !character_meets(low, high, dropping),
                    _ => false,
                }
            })
            .map(|(&h, _)| h)
            .collect()
    }
}

/// Cuts one body's velocity down to `max` m/s.
fn limit(bodies: &mut r2::dynamics::RigidBodySet, handle: RigidBodyHandle, max: f32) {
    let Some(rb) = bodies.get_mut(handle) else {
        return;
    };
    let v = rb.linvel();
    if v.length_squared() > max * max {
        rb.set_linvel(v.normalize_or_zero() * max, true);
    }
}
