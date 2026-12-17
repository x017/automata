//! L1a in the 2D world: sweeping the active [`HitVolume`]s of 2D entities
//! each step (X/Y and the turn about Z). The shared rules are in
//! [`crate::hit_volume`]; the 3D twin is `hits3d.rs`.

use automata_scene::{Entity, SceneWorld};
use glam::{Quat, Vec3};
use r2::geometry::{Collider, SharedShape};
use r2::math::{Pose, Vector};
use r2::parry::query;
use r2::pipeline::QueryFilter;
use rapier2d as r2;

use super::PhysicsWorld2D;
use crate::det::Set;
use crate::hit_volume::{
    owner_root, sweep_poses, update_activation, world_pose, HitEvent, HitReport, HitShape,
    HitVolume, HitVolumeState,
};
use crate::layers::groups2d;

/// A hit volume's shape for queries.
fn shared(shape: &HitShape) -> SharedShape {
    match *shape {
        HitShape::Sphere { radius } => SharedShape::ball(radius.max(0.001)),
        HitShape::Box { extents } => {
            SharedShape::cuboid((extents[0] / 2.0).max(0.001), (extents[1] / 2.0).max(0.001))
        }
        HitShape::Capsule {
            half_height,
            radius,
        } => SharedShape::capsule_y(half_height.max(0.0), radius.max(0.001)),
    }
}

/// Where a volume moving by `travel` from `from` first touches
/// `collider` (on the collider, in the world): `None` when it doesn't
/// move, or already touched it at `from`.
fn first_touch(
    shape: &SharedShape,
    from: Pose,
    travel: Vector,
    collider: &Collider,
) -> Option<Vector> {
    if travel.length_squared() < 1e-10 {
        return None;
    }
    let hit = query::cast_shapes(
        collider.position(),
        Vector::ZERO,
        collider.shape(),
        &from,
        travel,
        &**shape,
        query::ShapeCastOptions {
            max_time_of_impact: 1.0,
            target_distance: 0.0,
            stop_at_penetration: true,
            compute_impact_geometry_on_penetration: false,
        },
    )
    .ok()
    .flatten()?;
    (hit.time_of_impact > 0.0).then(|| collider.position().transform_point(hit.witness1))
}

impl PhysicsWorld2D {
    /// The hits the active volumes made in this frame's steps (since
    /// [`begin_frame`](Self::begin_frame)), in the order they happened.
    #[must_use]
    pub fn hits(&self) -> &[HitEvent] {
        &self.frame_hits
    }

    /// Switches hit volumes on and off (animation events) and sweeps the
    /// active ones from their last pose to where they are now. Each new
    /// touch is kept in the volume's [`HitVolumeState`] and returned.
    pub(super) fn sweep_hit_volumes(&mut self, scene: &mut SceneWorld) -> Vec<HitEvent> {
        let active = update_activation(scene);
        let mut events = Vec::new();
        for (entity, volume, flat) in active {
            if !flat {
                continue;
            }
            // Hidden volumes (and ones under something hidden) rest.
            if self.hidden.contains(&entity) {
                continue;
            }
            let Some((position, rotation, scale)) = world_pose(scene, entity) else {
                continue;
            };
            let Ok(mut state) = scene.get::<&HitVolumeState>(entity).map(|s| (*s).clone()) else {
                continue;
            };
            let shape = volume.shape.scaled(scale);
            let offset = Vec3::from_array(volume.offset) * scale;
            let poses = sweep_poses(state.last, (position, rotation), offset, &shape);
            let start = state.last.map_or(poses[0].0, |(p, r)| p + r * offset);
            let name = if volume.name.is_empty() {
                scene
                    .get::<&automata_scene::Name>(entity)
                    .map(|n| n.0.clone())
                    .unwrap_or_default()
            } else {
                volume.name.clone()
            };
            let owner = owner_root(scene, entity);
            let found = self.touches(scene, &volume, &shape, &poses, start, owner, &state.touched);
            for (other, point, direction) in found {
                state.touched.push(other);
                let hit = state.push(HitReport {
                    seq: 0,
                    other,
                    point,
                    direction,
                    volume: name.clone(),
                });
                events.push(HitEvent { entity, hit });
            }
            state.last = Some((position, rotation));
            if let Ok(mut s) = scene.get::<&mut HitVolumeState>(entity) {
                *s = state;
            }
        }
        self.frame_hits.extend(events.iter().cloned());
        events
    }

    /// What a volume of `shape` touches new along `poses` (in order),
    /// skipping its own owner's things and what it already `touched`:
    /// (entity, point, direction) for each.
    #[allow(clippy::too_many_arguments)]
    fn touches(
        &self,
        scene: &SceneWorld,
        volume: &HitVolume,
        shape: &HitShape,
        poses: &[(Vec3, Quat)],
        start: Vec3,
        owner: Entity,
        touched: &[Entity],
    ) -> Vec<(Entity, Vec3, Vec3)> {
        let shape = shared(shape);
        let bits = self
            .layers
            .bits(&volume.layer, volume.collides_with.as_deref());
        let mut filter = QueryFilter::default().groups(groups2d(bits));
        if !volume.sensors {
            filter = filter.exclude_sensors();
        }
        let query = self.broad_phase.as_query_pipeline(
            self.narrow_phase.query_dispatcher(),
            &self.bodies,
            &self.colliders,
            filter,
        );
        let mut found: Vec<(Entity, Vec3, Vec3)> = Vec::new();
        let mut skipped: Set<Entity> = Set::new();
        let mut previous = start;
        for &(at, rotation) in poses {
            let angle = rotation.to_euler(glam::EulerRot::XYZ).2;
            let pose = Pose::new(Vector::new(at.x, at.y), angle);
            let at = Vec3::new(at.x, at.y, 0.0);
            let previous_2d = Vec3::new(previous.x, previous.y, 0.0);
            let travel = at - previous_2d;
            let last_pose = Pose::new(Vector::new(previous_2d.x, previous_2d.y), angle);
            previous = at;
            for (handle, collider) in query.intersect_shape(pose, &*shape) {
                let Some(other) = self.entity_for_collider(handle) else {
                    continue;
                };
                if touched.contains(&other)
                    || skipped.contains(&other)
                    || found.iter().any(|f| f.0 == other)
                {
                    continue;
                }
                if self.hidden.contains(&other) || owner_root(scene, other) == owner {
                    skipped.insert(other);
                    continue;
                }
                let p = first_touch(&shape, last_pose, Vector::new(travel.x, travel.y), collider)
                    .or_else(|| {
                        query::contact(&pose, &*shape, collider.position(), collider.shape(), 0.0)
                            .ok()
                            .flatten()
                            .map(|c| c.point2)
                    })
                    .unwrap_or_else(|| {
                        let centre = Vector::new(at.x, at.y);
                        collider
                            .shape()
                            .project_point(collider.position(), centre, true)
                            .point
                    });
                let point = Vec3::new(p.x, p.y, 0.0);
                let direction = if travel.length_squared() > 1e-10 {
                    travel.normalize()
                } else {
                    (point - at).normalize_or_zero()
                };
                found.push((other, point, direction));
            }
        }
        found
    }
}
