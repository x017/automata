//! L1c in the 3D world: moving shots and sweeping them against colliders.
//! The shared rules are in [`crate::projectile`].

use automata_scene::{Entity, SceneWorld};
use glam::Vec3;
use r3::geometry::{Ball, ColliderHandle};
use r3::math::{Pose, Vector};
use r3::parry::query::{Ray, ShapeCastOptions};
use r3::pipeline::QueryFilter;
use rapier3d as r3;

use super::PhysicsWorld3D;
use crate::layers::groups3d;
use crate::projectile::{step_shots, Contact, Projectile, ProjectileHit, Sweeper};

impl Sweeper for PhysicsWorld3D {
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
        let keep = |handle: ColliderHandle, _: &r3::geometry::Collider| {
            self.entity_for_collider(handle)
                .is_some_and(|e| !self.hidden.contains(&e) && !skip(e))
        };
        let mut filter = QueryFilter::default()
            .groups(groups3d(bits))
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
            let ray = Ray::new(from, travel);
            let (handle, hit) = query.cast_ray_and_get_normal(&ray, 1.0, true)?;
            (
                handle,
                hit.time_of_impact,
                from + travel * hit.time_of_impact,
                hit.normal,
            )
        } else {
            let ball = Ball::new(settings.radius);
            let (handle, hit) = query.cast_shape(
                &Pose::from_translation(from),
                Vector::from(travel),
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
            point,
            normal,
        })
    }

    fn hidden(&self, entity: Entity) -> bool {
        self.hidden.contains(&entity)
    }
}

impl PhysicsWorld3D {
    /// The contacts shots made in this frame's steps (since
    /// [`begin_frame`](Self::begin_frame)), in the order they happened.
    #[must_use]
    pub fn projectile_hits(&self) -> &[ProjectileHit] {
        &self.frame_shots
    }

    /// Moves the 3D world's shots one step and pushes what they hit.
    pub(super) fn step_projectiles(
        &mut self,
        scene: &mut SceneWorld,
        dt: f32,
    ) -> Vec<ProjectileHit> {
        let step = step_shots(scene, &*self, self.gravity, false, dt);
        for (entity, impulse, point) in step.pushes {
            let Some(&handle) = self.entity_bodies.get(&entity) else {
                continue;
            };
            if let Some(body) = self.bodies.get_mut(handle) {
                if body.is_dynamic() {
                    body.apply_impulse_at_point(Vector::from(impulse), point, true);
                }
            }
        }
        self.frame_shots.extend(step.hits.iter().cloned());
        step.hits
    }
}
