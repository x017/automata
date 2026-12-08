//! L1c in the 2D world: moving shots on X/Y and sweeping them against 2D
//! colliders. The shared rules are in [`crate::projectile`]; the 3D twin
//! is `projectiles3d.rs`.

use automata_scene::{Entity, SceneWorld};
use glam::Vec3;
use r2::geometry::{Ball, ColliderHandle};
use r2::math::{Pose, Vector};
use r2::parry::query::{Ray, ShapeCastOptions};
use r2::pipeline::QueryFilter;
use rapier2d as r2;

use super::PhysicsWorld2D;
use crate::layers::groups2d;
use crate::projectile::{step_shots, Contact, Projectile, ProjectileHit, Sweeper};

/// A point or move on X/Y.
fn flat(v: Vec3) -> Vector {
    Vector::new(v.x, v.y)
}

impl Sweeper for PhysicsWorld2D {
    fn sweep(
        &self,
        settings: &Projectile,
        from: Vec3,
        travel: Vec3,
        skip: &dyn Fn(Entity) -> bool,
    ) -> Option<Contact> {
        let bits = self
            .layers
            .bits(&settings.layer, settings.collides_with.as_deref());
        let keep = |handle: ColliderHandle, _: &r2::geometry::Collider| {
            self.entity_for_collider(handle)
                .is_some_and(|e| !self.hidden.contains(&e) && !skip(e))
        };
        let mut filter = QueryFilter::default()
            .groups(groups2d(bits))
            .predicate(&keep);
        if !settings.sensors {
            filter = filter.exclude_sensors();
        }
        let query = self.broad_phase.as_query_pipeline(
            self.narrow_phase.query_dispatcher(),
            &self.bodies,
            &self.colliders,
            filter,
        );
        let (handle, toi, point, normal) = if settings.radius <= 0.0 {
            let ray = Ray::new(flat(from), flat(travel));
            let (handle, hit) = query.cast_ray_and_get_normal(&ray, 1.0, true)?;
            let p = flat(from) + flat(travel) * hit.time_of_impact;
            (handle, hit.time_of_impact, p, hit.normal)
        } else {
            let ball = Ball::new(settings.radius);
            let (handle, hit) = query.cast_shape(
                &Pose::new(flat(from), 0.0),
                flat(travel),
                &ball,
                ShapeCastOptions {
                    max_time_of_impact: 1.0,
                    target_distance: 0.0,
                    stop_at_penetration: false,
                    compute_impact_geometry_on_penetration: true,
                },
            )?;
            (handle, hit.time_of_impact, hit.witness1, hit.normal1)
        };
        Some(Contact {
            other: self.entity_for_collider(handle)?,
            toi,
            point: Vec3::new(point.x, point.y, from.z),
            normal: Vec3::new(normal.x, normal.y, 0.0),
        })
    }

    fn hidden(&self, entity: Entity) -> bool {
        self.hidden.contains(&entity)
    }
}

impl PhysicsWorld2D {
    /// The contacts shots made in this frame's steps (since
    /// [`begin_frame`](Self::begin_frame)), in the order they happened.
    #[must_use]
    pub fn projectile_hits(&self) -> &[ProjectileHit] {
        &self.frame_shots
    }

    /// Moves the 2D world's shots one step and pushes what they hit.
    pub(super) fn step_projectiles(
        &mut self,
        scene: &mut SceneWorld,
        dt: f32,
    ) -> Vec<ProjectileHit> {
        let gravity = Vec3::new(self.gravity.x, self.gravity.y, 0.0);
        let step = step_shots(scene, &*self, gravity, true, dt);
        for (entity, impulse, point) in step.pushes {
            let Some(&handle) = self.entity_bodies.get(&entity) else {
                continue;
            };
            if let Some(body) = self.bodies.get_mut(handle) {
                if body.is_dynamic() {
                    body.apply_impulse_at_point(flat(impulse), flat(point), true);
                }
            }
        }
        self.frame_shots.extend(step.hits.iter().cloned());
        step.hits
    }
}
