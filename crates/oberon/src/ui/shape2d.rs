//! The 2D view's collider overlay: the selected entity's 2D collider drawn
//! as it collides (box, circle, capsule, polygon, segment, polyline), with
//! a handle on every point of a polygon, segment or polyline to drag.
//! Double-clicking an edge adds a point there; right-clicking a handle
//! removes it.

use automata_core::{EntityData, TransformData};
use automata_physics::Shape2D;
use glam::{Vec2, Vec3};

use crate::canvas::Canvas;
use crate::theme::color;
use crate::view::{self, Projector};

/// How near (logical pixels) the pointer has to be to grab a handle.
pub const HANDLE_REACH: f32 = 8.0;
/// How near it has to be to an edge to add a point there.
pub const EDGE_REACH: f32 = 6.0;

/// Where a 2D collider sits: its body's position and turn (the z angle)
/// and its offset. Colliders don't scale, so the scale plays no part.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapePose {
    origin: Vec2,
    angle: f32,
    offset: Vec2,
    scale: Vec2,
    z: f32,
}

impl ShapePose {
    /// The pose of `d`'s 2D collider when its (world) transform is `t`.
    #[must_use]
    pub fn new(d: &EntityData, t: &TransformData) -> Option<Self> {
        let c = d.collider_2d.as_ref()?;
        Some(Self {
            origin: Vec2::new(t.position[0], t.position[1]),
            angle: t.rotation_euler[2],
            offset: Vec2::new(c.offset[0], c.offset[1]),
            scale: Vec2::new(t.scale[0], t.scale[1]),
            z: t.position[2],
        })
    }

    /// A point in the collider's axes, in the world (the collider follows
    /// its entity's scale).
    #[must_use]
    pub fn to_world(&self, p: Vec2) -> Vec3 {
        let w = self.origin + Vec2::from_angle(self.angle).rotate((p + self.offset) * self.scale);
        w.extend(self.z)
    }

    /// A world point in the collider's axes.
    #[must_use]
    pub fn to_local(&self, w: Vec3) -> Vec2 {
        let inverse = |x: f32| if x.abs() > 1e-6 { 1.0 / x } else { 1.0 };
        let unscale = Vec2::new(inverse(self.scale.x), inverse(self.scale.y));
        Vec2::from_angle(-self.angle).rotate(w.truncate() - self.origin) * unscale - self.offset
    }
}

/// The outline of a shape in its own axes: the loop (or line) to draw and
/// whether it closes. Round shapes come out as 32-sided loops.
#[must_use]
pub fn outline(shape: &Shape2D) -> (Vec<Vec2>, bool) {
    const SIDES: usize = 32;
    let arc = |centre: Vec2, r: f32, from: f32, n: usize| -> Vec<Vec2> {
        (0..=n)
            .map(|i| {
                let a = from + std::f32::consts::PI * i as f32 / n as f32;
                centre + Vec2::from_angle(a) * r
            })
            .collect()
    };
    match shape {
        Shape2D::Cuboid { extents } => {
            let h = *extents * 0.5;
            (
                vec![
                    Vec2::new(-h.x, -h.y),
                    Vec2::new(h.x, -h.y),
                    Vec2::new(h.x, h.y),
                    Vec2::new(-h.x, h.y),
                ],
                true,
            )
        }
        Shape2D::Ball { radius } => {
            let mut pts = arc(Vec2::ZERO, *radius, 0.0, SIDES / 2);
            pts.extend(arc(Vec2::ZERO, *radius, std::f32::consts::PI, SIDES / 2));
            (pts, true)
        }
        Shape2D::Capsule {
            half_height,
            radius,
        } => {
            let mut pts = arc(Vec2::new(0.0, *half_height), *radius, 0.0, SIDES / 2);
            pts.extend(arc(
                Vec2::new(0.0, -*half_height),
                *radius,
                std::f32::consts::PI,
                SIDES / 2,
            ));
            (pts, true)
        }
        Shape2D::Polygon { points } => (points.clone(), true),
        Shape2D::Segment { a, b } => (vec![*a, *b], false),
        Shape2D::Polyline { points, closed } => (points.clone(), *closed),
    }
}

/// The point handles of `d`'s collider on screen (index order), if it is
/// a polygon, segment or polyline.
#[must_use]
pub fn handles(d: &EntityData, t: &TransformData, proj: &Projector) -> Vec<Option<(f32, f32)>> {
    let (Some(pose), Some(points)) = (
        ShapePose::new(d, t),
        d.collider_2d.as_ref().and_then(|c| c.shape.points()),
    ) else {
        return Vec::new();
    };
    points
        .iter()
        .map(|p| proj.project(pose.to_world(*p)))
        .collect()
}

/// The handle under `(sx, sy)`, the nearest within [`HANDLE_REACH`].
#[must_use]
pub fn hit_handle(
    d: &EntityData,
    t: &TransformData,
    proj: &Projector,
    (sx, sy): (f32, f32),
) -> Option<usize> {
    handles(d, t, proj)
        .into_iter()
        .enumerate()
        .filter_map(|(i, h)| {
            let (x, y) = h?;
            let dist = ((x - sx).powi(2) + (y - sy).powi(2)).sqrt();
            (dist <= HANDLE_REACH).then_some((i, dist))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// The edge under `(sx, sy)` (within [`EDGE_REACH`]): the index a new
/// point there goes in at, and the point in the collider's axes.
#[must_use]
pub fn hit_edge(
    d: &EntityData,
    t: &TransformData,
    proj: &Projector,
    (sx, sy): (f32, f32),
) -> Option<(usize, Vec2)> {
    let pose = ShapePose::new(d, t)?;
    let shape = &d.collider_2d.as_ref()?.shape;
    let points = shape.points()?;
    let closed = !matches!(shape, Shape2D::Segment { .. }) && matches!(outline(shape), (_, true));
    let screen: Vec<(f32, f32)> = points
        .iter()
        .map(|p| proj.project(pose.to_world(*p)))
        .collect::<Option<_>>()?;
    let n = points.len();
    let edges = if closed { n } else { n.saturating_sub(1) };
    let (i, dist) = (0..edges)
        .map(|i| {
            (
                i,
                view::dist_to_segment((sx, sy), screen[i], screen[(i + 1) % n]),
            )
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    if dist > EDGE_REACH {
        return None;
    }
    let world = proj.ground_point(sx, sy, pose.z);
    Some((i + 1, pose.to_local(world)))
}

/// Draws `d`'s 2D collider over the view, with its point handles when it
/// is the lead selection (`hot`: the handle under the pointer or dragged).
pub fn draw_collider(
    canvas: &mut Canvas,
    d: &EntityData,
    t: &TransformData,
    proj: &Projector,
    lead: bool,
    hot: Option<usize>,
) {
    let (Some(pose), Some(c)) = (ShapePose::new(d, t), d.collider_2d.as_ref()) else {
        return;
    };
    let mut edge = if c.shape.problem().is_some() {
        color::warn()
    } else {
        color::success()
    };
    if !lead {
        edge.apply_opacity(0.6);
    }
    let (pts, closed) = outline(&c.shape);
    let mut screen: Vec<(f32, f32)> = pts
        .iter()
        .filter_map(|p| proj.project(pose.to_world(*p)))
        .collect();
    if closed && screen.len() > 2 {
        screen.push(screen[0]);
    }
    canvas.polyline(&screen, edge, 1.5);
    if !lead {
        return;
    }
    for (i, h) in handles(d, t, proj).into_iter().enumerate() {
        let Some((x, y)) = h else { continue };
        let fill = if hot == Some(i) {
            color::gizmo_hot()
        } else {
            color::success()
        };
        canvas.fill_circle(x, y, 4.5, color::shadow());
        canvas.fill_circle(x, y, 3.5, fill);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::ViewCamera;
    use automata_physics::Collider2D;

    fn entity(shape: Collider2D, x: f32, angle: f32) -> (EntityData, TransformData) {
        let t = TransformData {
            position: [x, 0.0, 0.0],
            rotation_euler: [0.0, 0.0, angle],
            scale: [1.0; 3],
        };
        let d = EntityData {
            transform: Some(t),
            collider_2d: Some(shape),
            ..EntityData::default()
        };
        (d, t)
    }

    fn flat_proj() -> Projector {
        let mut cam = ViewCamera::default();
        cam.set_two_d(true);
        cam.target = [0.0, 0.0, 0.0];
        Projector::new(&cam, crate::ui::Rect::new(0.0, 0.0, 800.0, 600.0))
    }

    #[test]
    fn poses_turn_and_shift_points_and_come_back() {
        let (d, t) = entity(Collider2D::segment(Vec2::ZERO, Vec2::X), 3.0, 1.0);
        let pose = ShapePose::new(&d, &t).unwrap();
        let w = pose.to_world(Vec2::new(1.0, 0.0));
        assert!((w.truncate() - Vec2::new(3.0 + 1f32.cos(), 1f32.sin())).length() < 1e-5);
        assert!((pose.to_local(w) - Vec2::new(1.0, 0.0)).length() < 1e-5);
    }

    #[test]
    fn poses_follow_the_entity_scale_like_physics() {
        let (d, mut t) = entity(Collider2D::segment(Vec2::ZERO, Vec2::X), 3.0, 0.0);
        t.scale = [2.0, 3.0, 1.0];
        let pose = ShapePose::new(&d, &t).unwrap();
        let w = pose.to_world(Vec2::new(1.0, 1.0));
        assert!((w.truncate() - Vec2::new(5.0, 3.0)).length() < 1e-5);
        assert!((pose.to_local(w) - Vec2::new(1.0, 1.0)).length() < 1e-5);
    }

    #[test]
    fn handles_are_grabbed_and_edges_take_new_points() {
        let square = vec![
            Vec2::new(-1.0, -1.0),
            Vec2::new(1.0, -1.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(-1.0, 1.0),
        ];
        let (d, t) = entity(Collider2D::polygon(square.clone()), 0.0, 0.0);
        let proj = flat_proj();
        let pose = ShapePose::new(&d, &t).unwrap();
        let corner = proj.project(pose.to_world(Vec2::new(1.0, 1.0))).unwrap();
        assert_eq!(hit_handle(&d, &t, &proj, corner), Some(2));
        assert_eq!(hit_handle(&d, &t, &proj, (corner.0 + 40.0, corner.1)), None);
        // The middle of the left edge (from point 3 back to point 0) puts
        // a point in at the end.
        let left = proj.project(pose.to_world(Vec2::new(-1.0, 0.0))).unwrap();
        let (at, p) = hit_edge(&d, &t, &proj, left).unwrap();
        assert_eq!(at, 4);
        assert!((p - Vec2::new(-1.0, 0.0)).length() < 0.05, "{p}");
        // An open polyline has no closing edge.
        let (d, t) = entity(Collider2D::polyline(square, false), 0.0, 0.0);
        assert!(hit_edge(&d, &t, &proj, left).is_none());
    }

    #[test]
    fn every_shape_has_an_outline() {
        for (shape, n, closed) in [
            (Collider2D::cuboid(1.0, 1.0).shape, 4, true),
            (Collider2D::ball(0.5).shape, 34, true),
            (Collider2D::capsule(0.5, 0.25).shape, 34, true),
            (Collider2D::segment(Vec2::ZERO, Vec2::X).shape, 2, false),
        ] {
            let (pts, c) = outline(&shape);
            assert_eq!((pts.len(), c), (n, closed), "{shape:?}");
        }
    }
}
