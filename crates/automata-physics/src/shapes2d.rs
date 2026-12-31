//! 2D shape helpers: outlines traced from grids (tilemap cells, an image's
//! alpha), simplifying them, and splitting any simple polygon into the
//! convex parts the physics engine collides with.
//!
//! Points are in the y-up world convention. Outer outlines go round
//! counter-clockwise (solid on the left), holes clockwise.

use glam::{IVec2, Vec2};

/// The most points a polygon or polyline may have. Traced outlines are
/// simplified until they fit.
pub const MAX_POINTS: usize = 256;

/// Points closer than this are the same point.
const EPS: f32 = 1e-6;

/// Twice-signed area: positive for counter-clockwise outlines.
#[must_use]
pub fn signed_area(points: &[Vec2]) -> f32 {
    let n = points.len();
    let mut sum = 0.0;
    for i in 0..n {
        let (a, b) = (points[i], points[(i + 1) % n]);
        sum += a.perp_dot(b);
    }
    sum * 0.5
}

/// `points` without repeated and collinear points, as a closed outline.
#[must_use]
pub fn clean(points: &[Vec2]) -> Vec<Vec2> {
    let mut out: Vec<Vec2> = Vec::with_capacity(points.len());
    for &p in points {
        if out.last().is_none_or(|q| q.distance_squared(p) > EPS * EPS) {
            out.push(p);
        }
    }
    while out.len() > 1 && out[0].distance_squared(out[out.len() - 1]) <= EPS * EPS {
        out.pop();
    }
    // Drop points on a straight line between their neighbours (repeat:
    // removing one can straighten another).
    loop {
        let n = out.len();
        if n < 3 {
            return out;
        }
        let scale = bounds_size(&out).max(EPS);
        let flat = (0..n).find(|&i| {
            let (p, c, q) = (out[(i + n - 1) % n], out[i], out[(i + 1) % n]);
            ((c - p).perp_dot(q - c) / scale).abs() <= 1e-5 * scale && (c - p).dot(q - c) >= 0.0
        });
        match flat {
            Some(i) => {
                out.remove(i);
            }
            None => return out,
        }
    }
}

fn bounds_size(points: &[Vec2]) -> f32 {
    let (lo, hi) = points.iter().fold(
        (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    );
    (hi - lo).max_element()
}

/// Whether a counter-clockwise outline is convex.
#[must_use]
pub fn is_convex(points: &[Vec2]) -> bool {
    let n = points.len();
    n >= 3
        && (0..n).all(|i| {
            let (p, c, q) = (points[i], points[(i + 1) % n], points[(i + 2) % n]);
            (c - p).perp_dot(q - c) >= -EPS
        })
}

/// The convex hull, counter-clockwise (Andrew's monotone chain).
#[must_use]
pub fn convex_hull(points: &[Vec2]) -> Vec<Vec2> {
    let mut pts: Vec<Vec2> = points.to_vec();
    pts.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    pts.dedup_by(|a, b| a.distance_squared(*b) <= EPS * EPS);
    if pts.len() < 3 {
        return pts;
    }
    let mut hull: Vec<Vec2> = Vec::with_capacity(pts.len() * 2);
    for pass in 0..2 {
        let start = hull.len();
        let iter: Box<dyn Iterator<Item = &Vec2>> = if pass == 0 {
            Box::new(pts.iter())
        } else {
            Box::new(pts.iter().rev())
        };
        for &p in iter {
            while hull.len() >= start + 2 {
                let (a, b) = (hull[hull.len() - 2], hull[hull.len() - 1]);
                if (b - a).perp_dot(p - b) <= EPS {
                    hull.pop();
                } else {
                    break;
                }
            }
            hull.push(p);
        }
        hull.pop();
    }
    hull
}

/// Splits a simple polygon (any winding, convex or not) into convex
/// counter-clockwise parts: ear-clipped into triangles, then neighbouring
/// pieces merged while the result stays convex (Hertel–Mehlhorn), so an
/// L becomes two boxes rather than four triangles. Empty when there's no
/// area; a self-crossing outline gives its convex hull.
#[must_use]
pub fn convex_parts(points: &[Vec2]) -> Vec<Vec<Vec2>> {
    let mut pts = clean(points);
    if pts.len() < 3 {
        return Vec::new();
    }
    if signed_area(&pts).abs() <= EPS {
        // No area at all (a line), or lobes that cancel (a crossed outline).
        let hull = convex_hull(&pts);
        return if hull.len() >= 3 && signed_area(&hull) > EPS {
            vec![hull]
        } else {
            Vec::new()
        };
    }
    if signed_area(&pts) < 0.0 {
        pts.reverse();
    }
    if is_convex(&pts) {
        return vec![pts];
    }
    let Some(triangles) = ear_clip(&pts) else {
        return vec![convex_hull(&pts)];
    };
    let mut parts: Vec<Vec<usize>> = triangles.into_iter().map(|t| t.to_vec()).collect();
    // Merge pieces across shared edges while they stay convex.
    'merging: loop {
        for a in 0..parts.len() {
            for b in (a + 1)..parts.len() {
                if let Some(merged) = merge(&parts[a], &parts[b], &pts) {
                    parts[a] = merged;
                    parts.swap_remove(b);
                    continue 'merging;
                }
            }
        }
        break;
    }
    parts
        .into_iter()
        .map(|p| clean(&p.iter().map(|&i| pts[i]).collect::<Vec<_>>()))
        .filter(|p| p.len() >= 3)
        .collect()
}

/// `a` and `b` joined along an edge they share (`i → j` in `a`, `j → i`
/// in `b`), if the result is convex.
fn merge(a: &[usize], b: &[usize], pts: &[Vec2]) -> Option<Vec<usize>> {
    let (na, nb) = (a.len(), b.len());
    for ai in 0..na {
        let (i, j) = (a[ai], a[(ai + 1) % na]);
        let Some(bj) = (0..nb).find(|&k| b[k] == j && b[(k + 1) % nb] == i) else {
            continue;
        };
        // a from j round to i, then b's points between i and j.
        let mut out: Vec<usize> = (0..na).map(|k| a[(ai + 1 + k) % na]).collect();
        out.extend((2..nb).map(|k| b[(bj + k) % nb]));
        let poly: Vec<Vec2> = out.iter().map(|&k| pts[k]).collect();
        return is_convex(&poly).then_some(out);
    }
    None
}

/// Ear clipping of a counter-clockwise simple polygon into triangles
/// (indices). `None` if it gets stuck (a self-crossing outline).
#[allow(clippy::many_single_char_names)] // triangle corners
fn ear_clip(pts: &[Vec2]) -> Option<Vec<[usize; 3]>> {
    let mut remaining: Vec<usize> = (0..pts.len()).collect();
    let mut out = Vec::with_capacity(pts.len().saturating_sub(2));
    while remaining.len() > 3 {
        let n = remaining.len();
        let ear = (0..n).find(|&k| {
            let (p, c, q) = (
                remaining[(k + n - 1) % n],
                remaining[k],
                remaining[(k + 1) % n],
            );
            let (a, b, d) = (pts[p], pts[c], pts[q]);
            if (b - a).perp_dot(d - b) <= EPS {
                return false; // reflex or flat
            }
            !remaining.iter().any(|&r| {
                r != p
                    && r != c
                    && r != q
                    && pts[r].distance_squared(a) > EPS * EPS
                    && pts[r].distance_squared(b) > EPS * EPS
                    && pts[r].distance_squared(d) > EPS * EPS
                    && in_triangle(pts[r], a, b, d)
            })
        })?;
        out.push([
            remaining[(ear + n - 1) % n],
            remaining[ear],
            remaining[(ear + 1) % n],
        ]);
        remaining.remove(ear);
    }
    out.push([remaining[0], remaining[1], remaining[2]]);
    Some(out)
}

/// Inside or on the edge of the counter-clockwise triangle `a b c`.
fn in_triangle(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    (b - a).perp_dot(p - a) >= -EPS
        && (c - b).perp_dot(p - b) >= -EPS
        && (a - c).perp_dot(p - c) >= -EPS
}

/// The outlines of the solid cells of a `width × height` grid (cell `x, y`
/// spans `x..x+1`, `y..y+1`, y up), in cell corners: one closed loop per
/// boundary, outer ones counter-clockwise and holes clockwise, with only
/// the corners kept. Cells touching only at a corner are separate shapes.
#[must_use]
pub fn grid_outlines(width: u32, height: u32, solid: impl Fn(u32, u32) -> bool) -> Vec<Vec<IVec2>> {
    let is = |x: i64, y: i64| {
        x >= 0
            && y >= 0
            && x < i64::from(width)
            && y < i64::from(height)
            && solid(u32::try_from(x).unwrap_or(0), u32::try_from(y).unwrap_or(0))
    };
    // Boundary edges with the solid side on the left.
    let mut edges: Vec<(IVec2, IVec2)> = Vec::new();
    for y in 0..i64::from(height) {
        for x in 0..i64::from(width) {
            if !is(x, y) {
                continue;
            }
            let (x0, y0) = (i32::try_from(x).unwrap_or(0), i32::try_from(y).unwrap_or(0));
            let (bl, br) = (IVec2::new(x0, y0), IVec2::new(x0 + 1, y0));
            let (tl, tr) = (IVec2::new(x0, y0 + 1), IVec2::new(x0 + 1, y0 + 1));
            if !is(x, y - 1) {
                edges.push((bl, br));
            }
            if !is(x + 1, y) {
                edges.push((br, tr));
            }
            if !is(x, y + 1) {
                edges.push((tr, tl));
            }
            if !is(x - 1, y) {
                edges.push((tl, bl));
            }
        }
    }
    let mut from: std::collections::HashMap<IVec2, Vec<usize>> = std::collections::HashMap::new();
    for (i, (a, _)) in edges.iter().enumerate() {
        from.entry(*a).or_default().push(i);
    }
    let mut used = vec![false; edges.len()];
    let mut loops = Vec::new();
    for first in 0..edges.len() {
        if used[first] {
            continue;
        }
        let mut corners: Vec<IVec2> = Vec::new();
        let mut e = first;
        loop {
            used[e] = true;
            let (a, b) = edges[e];
            let dir = b - a;
            // At a corner two shapes share, turn left: that keeps to this
            // shape (4-connected).
            let next = from[&b]
                .iter()
                .copied()
                .filter(|&k| !used[k] || k == first)
                .max_by_key(|&k| {
                    let d = edges[k].1 - edges[k].0;
                    match dir.perp_dot(d).signum() {
                        1 => 2,             // left
                        0 if d == dir => 1, // straight on
                        _ => 0,             // right
                    }
                });
            let Some(next) = next else { break };
            let d = edges[next].1 - edges[next].0;
            if d != dir {
                corners.push(b);
            }
            if next == first {
                break;
            }
            e = next;
        }
        if corners.len() >= 3 {
            loops.push(corners);
        }
    }
    loops
}

/// Douglas–Peucker for a closed outline: drops points within `tolerance`
/// of the line through their neighbours. Keeps at least 3 points.
#[must_use]
pub fn simplify(points: &[Vec2], tolerance: f32) -> Vec<Vec2> {
    let n = points.len();
    if n <= 3 || tolerance <= 0.0 {
        return points.to_vec();
    }
    // Split the loop at two far-apart points and simplify each half.
    let a = 0;
    let b = (0..n)
        .max_by(|&i, &j| {
            points[i]
                .distance_squared(points[a])
                .total_cmp(&points[j].distance_squared(points[a]))
        })
        .unwrap_or(n / 2);
    let mut keep = vec![false; n];
    keep[a] = true;
    keep[b] = true;
    let first: Vec<usize> = (a..=b).collect();
    let second: Vec<usize> = (b..n).chain(std::iter::once(a)).collect();
    for run in [first, second] {
        mark(points, &run, tolerance, &mut keep);
    }
    let out: Vec<Vec2> = (0..n).filter(|&i| keep[i]).map(|i| points[i]).collect();
    if out.len() >= 3 {
        out
    } else {
        points.to_vec()
    }
}

fn mark(points: &[Vec2], run: &[usize], tolerance: f32, keep: &mut [bool]) {
    if run.len() < 3 {
        return;
    }
    let (a, b) = (points[run[0]], points[run[run.len() - 1]]);
    let (far, dist) = run[1..run.len() - 1]
        .iter()
        .map(|&i| (i, distance_to_segment(points[i], a, b)))
        .fold(
            (run[1], -1.0),
            |best, x| if x.1 > best.1 { x } else { best },
        );
    if dist > tolerance {
        keep[far] = true;
        let split = run.iter().position(|&i| i == far).unwrap_or(run.len() / 2);
        mark(points, &run[..=split], tolerance, keep);
        mark(points, &run[split..], tolerance, keep);
    }
}

fn distance_to_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len = ab.length_squared();
    if len <= EPS * EPS {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// What [`outline_from_image`] traces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageOutline {
    /// Sheet frames across and down.
    pub columns: u32,
    /// Sheet frames down.
    pub rows: u32,
    /// The frame, left to right, top to bottom.
    pub frame: u32,
    /// The sprite's size in world units; the outline is centred like the
    /// sprite.
    pub size: Vec2,
    /// Mirrored left to right.
    pub flip_x: bool,
    /// Mirrored top to bottom.
    pub flip_y: bool,
    /// Pixels at least this opaque (0 to 1) are solid.
    pub alpha: f32,
    /// How far, in pixels, the outline may cut corners.
    pub tolerance: f32,
}

impl Default for ImageOutline {
    fn default() -> Self {
        Self {
            columns: 1,
            rows: 1,
            frame: 0,
            size: Vec2::ONE,
            flip_x: false,
            flip_y: false,
            alpha: 0.5,
            tolerance: 1.0,
        }
    }
}

/// The outline of the biggest opaque shape in one frame of `image` (RGBA,
/// rows from the top), as polygon points in world units around the
/// sprite's centre, counter-clockwise and at most [`MAX_POINTS`] long.
/// `None` if the frame has no opaque pixels.
#[must_use]
pub fn outline_from_image(
    image: &automata_assets::Image,
    opts: &ImageOutline,
) -> Option<Vec<Vec2>> {
    let (columns, rows) = (opts.columns.max(1), opts.rows.max(1));
    let (fw, fh) = (image.width / columns, image.height / rows);
    if fw == 0 || fh == 0 {
        return None;
    }
    let index = opts.frame % (columns * rows);
    let (left, top) = ((index % columns) * fw, (index / columns) * fh);
    let threshold = (opts.alpha.clamp(0.0, 1.0) * 255.0).round().max(1.0);
    let solid = |x: u32, y: u32| {
        let (px, py) = (left + x, top + (fh - 1 - y));
        let i = ((py * image.width + px) * 4 + 3) as usize;
        image
            .rgba
            .get(i)
            .is_some_and(|a| f32::from(*a) >= threshold)
    };
    let outer = grid_outlines(fw, fh, solid)
        .into_iter()
        .map(|l| {
            l.into_iter()
                .map(glam::IVec2::as_vec2)
                .collect::<Vec<Vec2>>()
        })
        .filter(|l| signed_area(l) > 0.0)
        .max_by(|a, b| signed_area(a).total_cmp(&signed_area(b)))?;
    let mut tolerance = opts.tolerance.max(0.0);
    let mut points = simplify(&outer, tolerance);
    while points.len() > MAX_POINTS {
        tolerance = (tolerance * 1.5).max(0.5);
        points = simplify(&outer, tolerance);
    }
    #[allow(clippy::cast_precision_loss)] // image sizes
    let frame = Vec2::new(fw as f32, fh as f32);
    let mut out: Vec<Vec2> = points
        .into_iter()
        .map(|p| {
            let mut q = (p / frame - 0.5) * opts.size;
            if opts.flip_x {
                q.x = -q.x;
            }
            if opts.flip_y {
                q.y = -q.y;
            }
            q
        })
        .collect();
    if opts.flip_x != opts.flip_y {
        out.reverse(); // one mirror turns the winding round
    }
    Some(clean(&out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }

    fn area_of(parts: &[Vec<Vec2>]) -> f32 {
        parts.iter().map(|p| signed_area(p)).sum()
    }

    #[test]
    fn convex_outlines_stay_one_part_and_turn_counter_clockwise() {
        let square = [v(0.0, 0.0), v(0.0, 1.0), v(1.0, 1.0), v(1.0, 0.0)]; // clockwise
        let parts = convex_parts(&square);
        assert_eq!(parts.len(), 1);
        assert!((signed_area(&parts[0]) - 1.0).abs() < 1e-5);
        // A point on an edge and a repeated point are dropped.
        let messy = [
            v(0.0, 0.0),
            v(0.5, 0.0),
            v(1.0, 0.0),
            v(1.0, 0.0),
            v(1.0, 1.0),
            v(0.0, 1.0),
        ];
        assert_eq!(convex_parts(&messy)[0].len(), 4);
        assert_eq!(
            convex_parts(&[v(0.0, 0.0), v(1.0, 1.0), v(2.0, 2.0)]),
            Vec::<Vec<Vec2>>::new()
        );
    }

    #[test]
    fn concave_outlines_split_into_few_convex_parts() {
        // An L: two boxes, not four triangles.
        let l = [
            v(0.0, 0.0),
            v(2.0, 0.0),
            v(2.0, 1.0),
            v(1.0, 1.0),
            v(1.0, 2.0),
            v(0.0, 2.0),
        ];
        let parts = convex_parts(&l);
        assert_eq!(parts.len(), 2, "{parts:?}");
        assert!(parts.iter().all(|p| is_convex(p)));
        assert!((area_of(&parts) - 3.0).abs() < 1e-4);
        // A star: every part convex, the area kept.
        let star: Vec<Vec2> = (0..10)
            .map(|i| {
                let a = std::f32::consts::TAU * i as f32 / 10.0;
                let r = if i % 2 == 0 { 2.0 } else { 0.8 };
                v(crate::det::cos(a) * r, crate::det::sin(a) * r)
            })
            .collect();
        let parts = convex_parts(&star);
        assert!(parts.len() >= 2 && parts.len() <= 8, "{}", parts.len());
        assert!(parts.iter().all(|p| is_convex(p)));
        assert!((area_of(&parts) - signed_area(&star)).abs() < 1e-3);
        // A bow tie crosses itself: its hull instead.
        let tie = [v(0.0, 0.0), v(1.0, 1.0), v(1.0, 0.0), v(0.0, 1.0)];
        let parts = convex_parts(&tie);
        assert_eq!(parts.len(), 1);
        assert!(is_convex(&parts[0]));
    }

    #[test]
    fn grid_outlines_follow_shapes_and_holes() {
        let cells = |rows: &[&str]| {
            let h = u32::try_from(rows.len()).unwrap();
            let w = u32::try_from(rows[0].len()).unwrap();
            let grid: Vec<Vec<bool>> = rows
                .iter()
                .rev()
                .map(|r| r.chars().map(|c| c == '#').collect())
                .collect();
            (w, h, move |x: u32, y: u32| grid[y as usize][x as usize])
        };
        // A block is one loop of 4 corners, counter-clockwise.
        let (w, h, f) = cells(&["##", "##"]);
        let loops = grid_outlines(w, h, f);
        assert_eq!(loops.len(), 1);
        assert_eq!(loops[0].len(), 4);
        // An overhang (what boxes split with a seam on top) is 6 corners.
        let (w, h, f) = cells(&["####", "##.."]);
        let loops = grid_outlines(w, h, f);
        assert_eq!(loops.len(), 1);
        assert_eq!(loops[0].len(), 6);
        let pts: Vec<Vec2> = loops[0].iter().map(|p| p.as_vec2()).collect();
        assert!((signed_area(&pts) - 6.0).abs() < 1e-5);
        // A ring: an outer loop and a clockwise hole.
        let (w, h, f) = cells(&["###", "#.#", "###"]);
        let loops = grid_outlines(w, h, f);
        assert_eq!(loops.len(), 2);
        let areas: Vec<f32> = loops
            .iter()
            .map(|l| signed_area(&l.iter().map(|p| p.as_vec2()).collect::<Vec<_>>()))
            .collect();
        assert!(areas.contains(&9.0) && areas.contains(&-1.0), "{areas:?}");
        // Corner to corner: two separate squares.
        let (w, h, f) = cells(&[".#", "#."]);
        let loops = grid_outlines(w, h, f);
        assert_eq!(loops.len(), 2);
        assert!(loops.iter().all(|l| l.len() == 4));
    }

    #[test]
    fn simplify_cuts_stair_steps_but_keeps_corners() {
        // A staircase from (0,0) to (8,8) over a square's corner.
        let mut pts = vec![v(0.0, 0.0), v(9.0, 0.0)];
        for i in (1..=8).rev() {
            pts.push(v(i as f32 + 1.0, (9 - i) as f32));
            pts.push(v(i as f32, (9 - i) as f32));
        }
        pts.push(v(1.0, 9.0));
        pts.push(v(0.0, 9.0));
        let simple = simplify(&clean(&pts), 1.0);
        assert!(simple.len() <= 6, "{simple:?}");
        assert!(simple.contains(&v(0.0, 0.0)));
    }

    #[test]
    fn an_images_alpha_traces_to_a_polygon() {
        // A 32×32 frame with an opaque disc of radius 12, next to an empty
        // frame.
        let (w, h) = (64u32, 32u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..32 {
                let (dx, dy) = (x as f32 + 0.5 - 16.0, y as f32 + 0.5 - 16.0);
                if dx * dx + dy * dy <= 144.0 {
                    rgba[((y * w + x) * 4 + 3) as usize] = 255;
                }
            }
        }
        let image = automata_assets::Image {
            width: w,
            height: h,
            rgba,
            blocks: Vec::new(),
        };
        let opts = ImageOutline {
            columns: 2,
            size: Vec2::splat(2.0),
            ..ImageOutline::default()
        };
        let points = outline_from_image(&image, &opts).unwrap();
        assert!(points.len() >= 8 && points.len() <= 40, "{}", points.len());
        // A disc of radius 0.75 world units (12 of 16 pixels on a 2-unit sprite).
        let area = signed_area(&points);
        let expect = std::f32::consts::PI * 0.75 * 0.75;
        assert!((area - expect).abs() < 0.12, "{area} vs {expect}");
        assert!(points.iter().all(|p| p.length() < 0.85));
        let empty = ImageOutline { frame: 1, ..opts };
        assert!(outline_from_image(&image, &empty).is_none());
        // Mirrored, it still winds counter-clockwise.
        let flipped = ImageOutline {
            flip_x: true,
            ..opts
        };
        assert!(signed_area(&outline_from_image(&image, &flipped).unwrap()) > 0.0);
    }
}
