//! Constructive solid geometry on closed polygon meshes: what Blocks use to
//! cut doors and windows (subtract blocks).
//!
//! A port of the BSP-tree approach of Evan Wallace's csg.js: each solid is
//! a list of convex polygons facing outwards, built into a binary space
//! partition, and each tree clips away the parts of the other that lie
//! inside it. Work is done in `f64`, so long thin cuts stay clean.

use glam::DVec3;

/// How close to a plane counts as on it.
const EPS: f64 = 1e-6;

/// A corner of a polygon: where it is and its shading normal (smooth
/// surfaces interpolate it; flat ones copy the plane's).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CsgVertex {
    /// Position.
    pub pos: DVec3,
    /// Shading normal (normalized when the mesh is built).
    pub normal: DVec3,
}

impl CsgVertex {
    fn lerp(self, other: Self, t: f64) -> Self {
        Self {
            pos: self.pos.lerp(other.pos, t),
            normal: self.normal.lerp(other.normal, t),
        }
    }
}

/// A plane: points `p` with `normal · p == w`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plane {
    /// Unit normal.
    pub normal: DVec3,
    /// Distance from the origin along the normal.
    pub w: f64,
}

impl Plane {
    /// The plane through three points (counter-clockwise faces the normal),
    /// or `None` when they're in a line.
    #[must_use]
    pub fn from_points(a: DVec3, b: DVec3, c: DVec3) -> Option<Self> {
        let normal = (b - a).cross(c - a).try_normalize()?;
        Some(Self {
            normal,
            w: normal.dot(a),
        })
    }

    fn flip(&mut self) {
        self.normal = -self.normal;
        self.w = -self.w;
    }
}

/// A convex polygon, counter-clockwise seen from the side its plane faces.
#[derive(Debug, Clone, PartialEq)]
pub struct Polygon {
    /// The corners, at least three.
    pub vertices: Vec<CsgVertex>,
    /// The plane they lie in.
    pub plane: Plane,
}

impl Polygon {
    /// A polygon through `vertices`, its plane from its first corners
    /// that aren't in a line. `None` for degenerate polygons.
    #[must_use]
    pub fn new(vertices: Vec<CsgVertex>) -> Option<Self> {
        if vertices.len() < 3 {
            return None;
        }
        let a = vertices[0].pos;
        let plane = vertices
            .windows(2)
            .skip(1)
            .find_map(|w| Plane::from_points(a, w[0].pos, w[1].pos))?;
        Some(Self { vertices, plane })
    }

    fn flip(&mut self) {
        self.vertices.reverse();
        for v in &mut self.vertices {
            v.normal = -v.normal;
        }
        self.plane.flip();
    }
}

const COPLANAR: u8 = 0;
const FRONT: u8 = 1;
const BACK: u8 = 2;
const SPANNING: u8 = 3;

/// Where the pieces of one polygon split by a plane go.
#[derive(Default)]
struct Split {
    coplanar_front: Vec<Polygon>,
    coplanar_back: Vec<Polygon>,
    front: Vec<Polygon>,
    back: Vec<Polygon>,
}

impl Plane {
    /// Splits `polygon` by this plane into `out`.
    #[allow(clippy::many_single_char_names)] // the classic algorithm's names
    fn split(&self, polygon: Polygon, out: &mut Split) {
        let mut kind = 0u8;
        let types: Vec<u8> = polygon
            .vertices
            .iter()
            .map(|v| {
                let t = self.normal.dot(v.pos) - self.w;
                let k = if t < -EPS {
                    BACK
                } else if t > EPS {
                    FRONT
                } else {
                    COPLANAR
                };
                kind |= k;
                k
            })
            .collect();
        match kind {
            COPLANAR => {
                if self.normal.dot(polygon.plane.normal) > 0.0 {
                    out.coplanar_front.push(polygon);
                } else {
                    out.coplanar_back.push(polygon);
                }
            }
            FRONT => out.front.push(polygon),
            BACK => out.back.push(polygon),
            _ => {
                let n = polygon.vertices.len();
                let (mut f, mut b) = (Vec::with_capacity(n + 1), Vec::with_capacity(n + 1));
                for i in 0..n {
                    let j = (i + 1) % n;
                    let (ti, tj) = (types[i], types[j]);
                    let (vi, vj) = (polygon.vertices[i], polygon.vertices[j]);
                    if ti != BACK {
                        f.push(vi);
                    }
                    if ti != FRONT {
                        b.push(vi);
                    }
                    if (ti | tj) == SPANNING {
                        let t =
                            (self.w - self.normal.dot(vi.pos)) / self.normal.dot(vj.pos - vi.pos);
                        let v = vi.lerp(vj, t);
                        f.push(v);
                        b.push(v);
                    }
                }
                // The pieces keep the original's plane, so slivers don't
                // tilt from rounding.
                if f.len() >= 3 {
                    out.front.push(Polygon {
                        vertices: f,
                        plane: polygon.plane,
                    });
                }
                if b.len() >= 3 {
                    out.back.push(Polygon {
                        vertices: b,
                        plane: polygon.plane,
                    });
                }
            }
        }
    }
}

/// A node of the BSP tree.
#[derive(Debug, Default)]
struct Node {
    plane: Option<Plane>,
    front: Option<Box<Node>>,
    back: Option<Box<Node>>,
    polygons: Vec<Polygon>,
}

impl Node {
    fn new(polygons: Vec<Polygon>) -> Self {
        let mut node = Self::default();
        node.build(polygons);
        node
    }

    /// Turns solid space into empty space and back.
    fn invert(&mut self) {
        for p in &mut self.polygons {
            p.flip();
        }
        if let Some(plane) = &mut self.plane {
            plane.flip();
        }
        if let Some(front) = &mut self.front {
            front.invert();
        }
        if let Some(back) = &mut self.back {
            back.invert();
        }
        std::mem::swap(&mut self.front, &mut self.back);
    }

    /// The parts of `polygons` outside this tree's solid.
    fn clip_polygons(&self, polygons: Vec<Polygon>) -> Vec<Polygon> {
        let Some(plane) = self.plane else {
            return polygons;
        };
        let mut split = Split::default();
        for p in polygons {
            plane.split(p, &mut split);
        }
        let mut front = split.front;
        front.append(&mut split.coplanar_front);
        let mut back = split.back;
        back.append(&mut split.coplanar_back);
        let mut front = match &self.front {
            Some(node) => node.clip_polygons(front),
            None => front,
        };
        let back = match &self.back {
            Some(node) => node.clip_polygons(back),
            None => Vec::new(),
        };
        front.extend(back);
        front
    }

    /// Removes the parts of this tree's polygons inside `other`'s solid.
    fn clip_to(&mut self, other: &Node) {
        self.polygons = other.clip_polygons(std::mem::take(&mut self.polygons));
        if let Some(front) = &mut self.front {
            front.clip_to(other);
        }
        if let Some(back) = &mut self.back {
            back.clip_to(other);
        }
    }

    fn all_polygons(&self) -> Vec<Polygon> {
        let mut out = self.polygons.clone();
        if let Some(front) = &self.front {
            out.extend(front.all_polygons());
        }
        if let Some(back) = &self.back {
            out.extend(back.all_polygons());
        }
        out
    }

    fn into_polygons(self, out: &mut Vec<Polygon>) {
        out.extend(self.polygons);
        if let Some(front) = self.front {
            front.into_polygons(out);
        }
        if let Some(back) = self.back {
            back.into_polygons(out);
        }
    }

    /// Adds `polygons` to the tree, splitting them by its planes.
    /// Recursion is as deep as the tree, which for blockout shapes (tens to
    /// a few hundred faces) stays shallow.
    fn build(&mut self, polygons: Vec<Polygon>) {
        if polygons.is_empty() {
            return;
        }
        let plane = *self.plane.get_or_insert(polygons[0].plane);
        let mut split = Split::default();
        for p in polygons {
            plane.split(p, &mut split);
        }
        self.polygons.append(&mut split.coplanar_front);
        self.polygons.append(&mut split.coplanar_back);
        if !split.front.is_empty() {
            self.front
                .get_or_insert_with(Box::default)
                .build(split.front);
        }
        if !split.back.is_empty() {
            self.back.get_or_insert_with(Box::default).build(split.back);
        }
    }
}

/// `solid` with `cutter` taken away. Both must be closed and face
/// outwards; the cut's new faces come from `cutter`, turned inside out.
#[must_use]
pub fn subtract(solid: Vec<Polygon>, cutter: Vec<Polygon>) -> Vec<Polygon> {
    if solid.is_empty() || cutter.is_empty() {
        return solid;
    }
    let mut a = Node::new(solid);
    let mut b = Node::new(cutter);
    a.invert();
    a.clip_to(&b);
    b.clip_to(&a);
    b.invert();
    b.clip_to(&a);
    b.invert();
    a.build(b.all_polygons());
    a.invert();
    let mut out = Vec::new();
    a.into_polygons(&mut out);
    out
}

/// Adds the corners of neighbouring polygons that lie along each
/// polygon's edges (splitting leaves T-junctions there: an edge one side
/// splits and the other doesn't, which renders as hairline cracks). The
/// surface becomes closed edge to edge again; polygons stay convex since
/// the new corners are on their edges.
#[allow(clippy::many_single_char_names, clippy::cast_possible_truncation)] // rounded keys
pub fn weld_t_junctions(polygons: &mut [Polygon]) {
    // Every distinct corner, rounded so near-identical ones count once.
    let key = |p: DVec3| (p * 1e7).round().to_array().map(|c| c as i64);
    let mut seen = std::collections::HashSet::new();
    let corners: Vec<DVec3> = polygons
        .iter()
        .flat_map(|p| p.vertices.iter().map(|v| v.pos))
        .filter(|p| seen.insert(key(*p)))
        .collect();
    for polygon in polygons.iter_mut() {
        let n = polygon.vertices.len();
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let a = polygon.vertices[i];
            let b = polygon.vertices[(i + 1) % n];
            out.push(a);
            let d = b.pos - a.pos;
            let len2 = d.length_squared();
            if len2 < EPS * EPS {
                continue;
            }
            let (lo, hi) = (a.pos.min(b.pos) - EPS, a.pos.max(b.pos) + EPS);
            let mut inside: Vec<f64> = corners
                .iter()
                .filter(|c| c.cmpge(lo).all() && c.cmple(hi).all())
                .filter_map(|c| {
                    let t = (*c - a.pos).dot(d) / len2;
                    let off = (a.pos + d * t).distance_squared(*c);
                    (t > 1e-7 && t < 1.0 - 1e-7 && off < EPS * EPS).then_some(t)
                })
                .collect();
            inside.sort_by(f64::total_cmp);
            out.extend(inside.into_iter().map(|t| a.lerp(b, t)));
        }
        polygon.vertices = out;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An axis-aligned box from `lo` to `hi`, faces outwards.
    fn cube(lo: DVec3, hi: DVec3) -> Vec<Polygon> {
        let c = |i: usize| {
            DVec3::new(
                if i & 1 == 0 { lo.x } else { hi.x },
                if i & 2 == 0 { lo.y } else { hi.y },
                if i & 4 == 0 { lo.z } else { hi.z },
            )
        };
        // Corner indices of each face, counter-clockwise from outside.
        let faces = [
            ([0, 4, 6, 2], DVec3::NEG_X),
            ([1, 3, 7, 5], DVec3::X),
            ([0, 1, 5, 4], DVec3::NEG_Y),
            ([2, 6, 7, 3], DVec3::Y),
            ([0, 2, 3, 1], DVec3::NEG_Z),
            ([4, 5, 7, 6], DVec3::Z),
        ];
        faces
            .iter()
            .map(|(idx, n)| {
                let p = Polygon::new(
                    idx.iter()
                        .map(|&i| CsgVertex {
                            pos: c(i),
                            normal: *n,
                        })
                        .collect(),
                )
                .unwrap();
                assert!(p.plane.normal.dot(*n) > 0.99, "face {idx:?} faces out");
                p
            })
            .collect()
    }

    /// The volume enclosed by closed polygons (divergence theorem).
    fn volume(polygons: &[Polygon]) -> f64 {
        polygons
            .iter()
            .map(|p| {
                let a = p.vertices[0].pos;
                p.vertices
                    .windows(2)
                    .skip(1)
                    .map(|w| a.dot(w[0].pos.cross(w[1].pos)) / 6.0)
                    .sum::<f64>()
            })
            .sum()
    }

    #[test]
    fn cutting_a_hole_through_a_wall_removes_its_volume() {
        // A 4 x 3 x 0.5 wall and a 1 x 2 door through it.
        let wall = cube(DVec3::new(-2.0, 0.0, -0.25), DVec3::new(2.0, 3.0, 0.25));
        assert!((volume(&wall) - 6.0).abs() < 1e-9);
        let door = cube(DVec3::new(-0.5, -1.0, -1.0), DVec3::new(0.5, 2.0, 1.0));
        let cut = subtract(wall.clone(), door);
        assert!((volume(&cut) - (6.0 - 1.0 * 2.0 * 0.5)).abs() < 1e-9);
        // Every corner stays on the wall's outside or the door's sides.
        for p in &cut {
            for v in &p.vertices {
                assert!(v.pos.x.abs() <= 2.0 + 1e-9 && (-1e-9..=3.0 + 1e-9).contains(&v.pos.y));
            }
        }
        // A cutter that misses changes nothing.
        let away = cube(DVec3::splat(10.0), DVec3::splat(11.0));
        assert!((volume(&subtract(wall.clone(), away)) - 6.0).abs() < 1e-9);
        // One that swallows the wall leaves nothing.
        let all = cube(DVec3::splat(-10.0), DVec3::splat(10.0));
        assert!(volume(&subtract(wall, all)).abs() < 1e-9);
    }

    #[test]
    fn a_corner_notch_keeps_the_rest_and_flat_faces_keep_their_normals() {
        let block = cube(DVec3::ZERO, DVec3::splat(2.0));
        let notch = cube(DVec3::splat(1.0), DVec3::splat(3.0));
        let cut = subtract(block, notch);
        assert!((volume(&cut) - 7.0).abs() < 1e-9);
        for p in &cut {
            for v in &p.vertices {
                // Shading normals follow the faces, the cut's turned inward
                // faces included.
                assert!(v.normal.dot(p.plane.normal) > 0.99);
            }
        }
    }
}
