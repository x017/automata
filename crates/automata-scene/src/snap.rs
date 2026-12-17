//! Modular snapping: snap points on kit pieces, and the maths an editor
//! uses to make pieces meet (point to point, vertex to vertex, and an
//! object resting on what's under it).
//!
//! A [`SnapPoint`] marks a spot on a piece where another piece may join:
//! a doorway's edge, a wall's end, a stair's top. It sits on an entity
//! attached to the piece (one of a prefab's parts), so it moves with it.
//! When an editor drags a piece, [`snap_offset`] finds the closest pair of
//! compatible points, one on the piece and one elsewhere, and says how
//! far to move the piece so they meet. Snap points do nothing in a running
//! game.
//!
//! [`nearest_vertex_offset`] does the same for corners (vertex snapping),
//! and [`rest_offset`] for dropping an object onto the surface under it.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// How close (metres) two snap points must come before they snap.
pub const SNAP_RADIUS: f32 = 0.5;

/// A spot on a kit piece where other pieces join.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnapPoint {
    /// What joins here, like `"door"` or `"wall"`. Points snap when their
    /// kinds match or either kind is empty (joins anything).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
}

impl SnapPoint {
    /// A snap point of `kind` (`""` joins anything).
    #[must_use]
    pub fn new(kind: impl Into<String>) -> Self {
        Self {
            kind: kind.into().trim().to_string(),
        }
    }

    /// Whether this point and `other` may join.
    #[must_use]
    pub fn joins(&self, other: &Self) -> bool {
        compatible(&self.kind, &other.kind)
    }
}

/// Whether snap point kinds `a` and `b` may join: equal (ignoring case),
/// or either empty.
#[must_use]
pub fn compatible(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    a.is_empty() || b.is_empty() || a.eq_ignore_ascii_case(b)
}

/// A snap found while dragging: the moving piece's point `from` meets the
/// still point `to`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapMatch {
    /// Index of the moving point (into the list given).
    pub moving: usize,
    /// Index of the still point.
    pub still: usize,
    /// Where the moving point is now.
    pub from: Vec3,
    /// Where it lands.
    pub to: Vec3,
}

impl SnapMatch {
    /// How far to move the piece.
    #[must_use]
    pub fn offset(&self) -> Vec3 {
        self.to - self.from
    }
}

/// The closest compatible pair between a moving piece's points and the
/// still points, within `radius` metres. Points are `(where, kind)`.
#[must_use]
pub fn snap_offset(
    moving: &[(Vec3, &str)],
    still: &[(Vec3, &str)],
    radius: f32,
) -> Option<SnapMatch> {
    let mut best: Option<(f32, SnapMatch)> = None;
    for (i, &(from, a)) in moving.iter().enumerate() {
        for (j, &(to, b)) in still.iter().enumerate() {
            if !compatible(a, b) {
                continue;
            }
            let d = from.distance(to);
            if d <= radius && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((
                    d,
                    SnapMatch {
                        moving: i,
                        still: j,
                        from,
                        to,
                    },
                ));
            }
        }
    }
    best.map(|(_, m)| m)
}

/// Vertex snapping: the still vertex closest to the cursor on screen
/// (within `reach` pixels; `screen` projects a world point, `None` when
/// it's behind the camera), and the moving piece's vertex closest to it in
/// the world. The match moves that corner onto that corner.
#[must_use]
pub fn nearest_vertex_offset(
    moving: &[Vec3],
    still: &[Vec3],
    cursor: (f32, f32),
    reach: f32,
    screen: &dyn Fn(Vec3) -> Option<(f32, f32)>,
) -> Option<SnapMatch> {
    let mut target: Option<(f32, usize)> = None;
    for (j, &v) in still.iter().enumerate() {
        let Some((x, y)) = screen(v) else {
            continue;
        };
        let d = ((x - cursor.0).powi(2) + (y - cursor.1).powi(2)).sqrt();
        if d <= reach && target.is_none_or(|(bd, _)| d < bd) {
            target = Some((d, j));
        }
    }
    let (_, j) = target?;
    let to = still[j];
    let (i, from) = moving
        .iter()
        .copied()
        .enumerate()
        .min_by(|a, b| a.1.distance(to).total_cmp(&b.1.distance(to)))?;
    Some(SnapMatch {
        moving: i,
        still: j,
        from,
        to,
    })
}

/// How far to lift (positive) or lower an object whose lowest point is at
/// height `bottom` so it rests on the highest of the surface heights
/// found under it (`None` where nothing was found). `None` when nothing
/// was found anywhere.
#[must_use]
pub fn rest_offset(bottom: f32, hits: &[Option<f32>]) -> Option<f32> {
    hits.iter()
        .flatten()
        .copied()
        .filter(|h| h.is_finite())
        .reduce(f32::max)
        .map(|top| top - bottom)
}

/// Where to look for the surface under a box: its centre and the four
/// corners of its footprint pulled in a little (so a crate on a ledge
/// rests on the ledge, not the floor past its edge). `lo`/`hi` are the
/// box's world corners; points are on the XZ plane.
#[must_use]
pub fn footprint(lo: Vec3, hi: Vec3) -> [(f32, f32); 5] {
    let c = (lo + hi) * 0.5;
    let h = (hi - lo) * 0.5 * 0.9;
    [
        (c.x, c.z),
        (c.x - h.x, c.z - h.z),
        (c.x + h.x, c.z - h.z),
        (c.x - h.x, c.z + h.z),
        (c.x + h.x, c.z + h.z),
    ]
}

/// Merges points closer than `tolerance`, keeping the first of each.
#[must_use]
pub fn distinct_points(points: impl IntoIterator<Item = Vec3>, tolerance: f32) -> Vec<Vec3> {
    let mut out: Vec<Vec3> = Vec::new();
    for p in points {
        if p.is_finite() && !out.iter().any(|q| q.distance(p) < tolerance) {
            out.push(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_join_when_equal_or_either_is_open() {
        assert!(compatible("door", "Door"));
        assert!(compatible("", "wall"));
        assert!(compatible("wall", " "));
        assert!(!compatible("door", "wall"));
        assert!(SnapPoint::new(" door ").joins(&SnapPoint::new("door")));
        assert_eq!(SnapPoint::new(" door ").kind, "door");
    }

    #[test]
    fn the_closest_compatible_pair_in_reach_wins() {
        let moving = [
            (Vec3::new(1.0, 0.0, 0.0), "wall"),
            (Vec3::new(-1.0, 0.0, 0.0), "door"),
        ];
        let still = [
            (Vec3::new(1.3, 0.0, 0.0), "door"), // near the wall end, wrong kind
            (Vec3::new(1.4, 0.1, 0.0), "wall"), // a match 0.41 m away
            (Vec3::new(-1.2, 0.0, 0.0), "door"), // a closer match: 0.2 m
        ];
        let m = snap_offset(&moving, &still, SNAP_RADIUS).unwrap();
        assert_eq!((m.moving, m.still), (1, 2));
        assert!((m.offset() - Vec3::new(-0.2, 0.0, 0.0)).length() < 1e-6);
        // Out of reach: nothing.
        let far = [(Vec3::new(5.0, 0.0, 0.0), "")];
        assert!(snap_offset(&moving, &far, SNAP_RADIUS).is_none());
    }

    #[test]
    fn vertex_snapping_moves_the_nearest_corner_onto_the_one_under_the_cursor() {
        // Screen = world XY scaled by 100.
        let screen = |v: Vec3| Some((v.x * 100.0, v.y * 100.0));
        let moving = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)];
        let still = [Vec3::new(1.2, 0.0, 0.0), Vec3::new(3.0, 0.0, 0.0)];
        let m = nearest_vertex_offset(&moving, &still, (125.0, 3.0), 20.0, &screen).unwrap();
        assert_eq!((m.moving, m.still), (1, 0));
        assert!((m.offset() - Vec3::new(0.2, 0.0, 0.0)).length() < 1e-6);
        assert!(nearest_vertex_offset(&moving, &still, (200.0, 0.0), 20.0, &screen).is_none());
    }

    #[test]
    fn objects_rest_on_the_highest_support_under_them() {
        assert_eq!(rest_offset(2.0, &[Some(0.0), None, Some(0.5)]), Some(-1.5));
        assert_eq!(
            rest_offset(-0.25, &[Some(0.0)]),
            Some(0.25),
            "sunk in: lifted"
        );
        assert_eq!(rest_offset(1.0, &[None, None]), None);
        let f = footprint(Vec3::new(-1.0, 0.0, -2.0), Vec3::new(1.0, 1.0, 2.0));
        assert_eq!(f[0], (0.0, 0.0));
        assert!((f[4].0 - 0.9).abs() < 1e-6 && (f[4].1 - 1.8).abs() < 1e-6);
        let pts = distinct_points([Vec3::ZERO, Vec3::splat(1e-5), Vec3::X], 1e-3);
        assert_eq!(pts.len(), 2);
    }
}
