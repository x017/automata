//! Questions a frozen set of colliders answers: shape casts, overlaps and
//! point tests. Included by both worlds (`rp` is Rapier 2D or 3D there),
//! so the 2D and 3D snapshots answer alike, and both script runners ask
//! the same snapshot code (the engine's runner and Oberon's Play).

use automata_scene::Entity;

use super::rp;
use rp::geometry::{Shape, SharedShape};
use rp::math::{Pose, Vector};
use rp::parry::bounding_volume::{Aabb, BoundingVolume};
use rp::parry::partitioning::{Bvh, BvhBuildStrategy};
use rp::parry::query::{self, ShapeCastOptions};

/// One collider as it was when the snapshot was taken.
#[derive(Clone)]
pub(crate) struct SnapshotCollider {
    pub(crate) entity: Entity,
    pub(crate) shape: SharedShape,
    pub(crate) pose: Pose,
    pub(crate) sensor: bool,
    /// Its layer's bit.
    pub(crate) memberships: u32,
}

/// Colliders below this count are simply all tested.
pub(crate) const TREE_FROM: usize = 32;

/// Which colliders a query sees.
pub(crate) struct Seen {
    /// Layer bits a collider must share.
    pub(crate) mask: u32,
    pub(crate) exclude: Option<Entity>,
    pub(crate) sensors: bool,
}

impl Seen {
    pub(crate) fn sees(&self, c: &SnapshotCollider) -> bool {
        (self.sensors || !c.sensor)
            && self.exclude != Some(c.entity)
            && c.memberships & self.mask != 0
    }
}

/// The bounding-volume tree over `colliders`, built the first time a big
/// snapshot is asked something.
pub(crate) fn tree<'a>(
    cell: &'a std::sync::OnceLock<Bvh>,
    colliders: &[SnapshotCollider],
) -> Option<&'a Bvh> {
    if colliders.len() < TREE_FROM {
        return None;
    }
    Some(cell.get_or_init(|| {
        let leaves: Vec<_> = colliders
            .iter()
            .map(|c| c.shape.compute_aabb(&c.pose))
            .collect();
        Bvh::from_leaves(BvhBuildStrategy::default(), &leaves)
    }))
}

/// The indices of the colliders whose bounds touch `aabb` (all of them
/// for a small snapshot).
fn near(colliders: &[SnapshotCollider], tree: Option<&Bvh>, aabb: &Aabb) -> Vec<usize> {
    match tree {
        Some(t) => {
            let mut v: Vec<usize> = t.intersect_aabb(aabb).map(|i| i as usize).collect();
            v.sort_unstable();
            v
        }
        None => (0..colliders.len()).collect(),
    }
}

/// A cast's first impact: the collider's index, the touching point on it
/// and its outward normal there (world space), and the distance travelled.
pub(crate) struct Impact {
    pub(crate) index: usize,
    pub(crate) point: Vector,
    pub(crate) normal: Vector,
    pub(crate) distance: f32,
}

/// Sweeps `shape` from `pose` along the unit `dir` for up to `max`; the
/// first collider it touches. Ties go to the earlier collider.
pub(crate) fn cast(
    colliders: &[SnapshotCollider],
    tree: Option<&Bvh>,
    shape: &dyn Shape,
    pose: &Pose,
    dir: Vector,
    max: f32,
    seen: &Seen,
) -> Option<Impact> {
    let start = shape.compute_aabb(pose);
    let mut end_pose = *pose;
    end_pose.translation += dir * max;
    let swept = start.merged(&shape.compute_aabb(&end_pose));
    let options = ShapeCastOptions {
        max_time_of_impact: max,
        target_distance: 0.0,
        stop_at_penetration: false,
        compute_impact_geometry_on_penetration: true,
    };
    let mut best: Option<Impact> = None;
    for i in near(colliders, tree, &swept) {
        let c = &colliders[i];
        if !seen.sees(c) {
            continue;
        }
        let Some((distance, point, normal)) = cast_one(c, shape, pose, dir, options) else {
            continue;
        };
        if best.as_ref().is_some_and(|b| distance >= b.distance) {
            continue;
        }
        best = Some(Impact {
            index: i,
            point,
            normal,
            distance,
        });
    }
    best
}

/// Casts `shape` at one collider: `(distance, point, normal)` in world
/// space, the point and normal on the collider.
///
/// GJK's directional distance can miss in a degenerate frame (a thin box
/// turned exactly a quarter turn, swept flat into a ball, comes back
/// empty in the ball's frame), so a miss is asked again the other way
/// round: in the query shape's frame, the collider moving back along
/// `dir`. A hit either way is a real hit.
fn cast_one(
    c: &SnapshotCollider,
    shape: &dyn Shape,
    pose: &Pose,
    dir: Vector,
    options: ShapeCastOptions,
) -> Option<(f32, Vector, Vector)> {
    if let Ok(Some(hit)) =
        query::cast_shapes(&c.pose, Vector::ZERO, &*c.shape, pose, dir, shape, options)
    {
        return Some((
            hit.time_of_impact,
            c.pose.transform_point(hit.witness1),
            c.pose.transform_vector(hit.normal1),
        ));
    }
    let hit = query::cast_shapes(pose, Vector::ZERO, shape, &c.pose, -dir, &*c.shape, options)
        .ok()
        .flatten()?;
    Some((
        hit.time_of_impact,
        c.pose.transform_point(hit.witness2),
        c.pose.transform_vector(hit.normal2),
    ))
}

/// The entities whose colliders `matches`, nearest first (by how far
/// `from` is from each collider), each once.
fn nearest_first(
    colliders: &[SnapshotCollider],
    candidates: Vec<usize>,
    from: Vector,
    mut matches: impl FnMut(&SnapshotCollider) -> bool,
) -> Vec<Entity> {
    let mut found: Vec<(f32, usize, Entity)> = Vec::new();
    for i in candidates {
        let c = &colliders[i];
        if !matches(c) {
            continue;
        }
        let d = c.shape.distance_to_point(&c.pose, from, true);
        match found.iter_mut().find(|f| f.2 == c.entity) {
            Some(f) if d < f.0 => *f = (d, i, c.entity),
            Some(_) => {}
            None => found.push((d, i, c.entity)),
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    found.into_iter().map(|f| f.2).collect()
}

/// The entities whose colliders overlap `shape` at `pose`.
pub(crate) fn overlap(
    colliders: &[SnapshotCollider],
    tree: Option<&Bvh>,
    shape: &dyn Shape,
    pose: &Pose,
    seen: &Seen,
) -> Vec<Entity> {
    let aabb = shape.compute_aabb(pose);
    let candidates = near(colliders, tree, &aabb);
    nearest_first(colliders, candidates, pose.translation, |c| {
        seen.sees(c)
            && query::intersection_test(&c.pose, &*c.shape, pose, shape)
                .is_ok_and(|r| r.intersecting)
    })
}

/// The entities whose colliders contain `point`.
pub(crate) fn containing(
    colliders: &[SnapshotCollider],
    tree: Option<&Bvh>,
    point: Vector,
    seen: &Seen,
) -> Vec<Entity> {
    let aabb = Aabb::new(point, point);
    let candidates = near(colliders, tree, &aabb);
    nearest_first(colliders, candidates, point, |c| {
        seen.sees(c) && c.shape.contains_point(&c.pose, point)
    })
}
