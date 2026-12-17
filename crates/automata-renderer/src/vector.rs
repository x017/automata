//! Vector shapes for the UI: rounded rectangles, ellipses, lines and paths
//! with a fill (one colour or a linear / radial gradient), an inside
//! border, a soft drop shadow, a layer blur (soft edges) and an opacity,
//! turned into coloured triangles.
//!
//! The same triangles feed every runner's HUD (as sprites with a colour
//! per corner, [`mesh_sprites`]) and Oberon's UI editor (which rasterises
//! them on its canvas), so a styled widget looks the same in the editor and
//! in the game. Everything is in pixels with the origin top-left, y down.

// Geometry reads best with the usual one-letter names (x, y, w, h, a, b…).
#![allow(clippy::many_single_char_names)]

use glam::Vec2;

use crate::{Sprite, Texture};

/// An RGBA colour (0 to 1).
pub type Rgba = [f32; 4];

/// What fills a shape.
#[derive(Debug, Clone, PartialEq)]
pub enum Paint {
    /// One colour.
    Solid(Rgba),
    /// Colours along a line through the box's middle: `angle` in degrees as
    /// CSS has it (0: bottom to top, 90: left to right, 180: top to
    /// bottom), `stops` as `(position 0 to 1, colour)`.
    Linear {
        /// Degrees, clockwise from "towards the top".
        angle: f32,
        /// `(position, colour)`, in any order.
        stops: Vec<(f32, Rgba)>,
    },
    /// Colours from the box's middle (0) out to its edges (1).
    Radial {
        /// `(position, colour)`, in any order.
        stops: Vec<(f32, Rgba)>,
    },
}

impl Paint {
    /// The colour at gradient position `t` (stops sorted).
    fn stop_color(stops: &[(f32, Rgba)], t: f32) -> Rgba {
        let Some(first) = stops.first() else {
            return [0.0; 4];
        };
        if t <= first.0 {
            return first.1;
        }
        for pair in stops.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if t <= b.0 {
                let span = b.0 - a.0;
                let f = if span > 1e-6 { (t - a.0) / span } else { 1.0 };
                return std::array::from_fn(|i| a.1[i] + (b.1[i] - a.1[i]) * f);
            }
        }
        stops[stops.len() - 1].1
    }

    fn sorted(stops: &[(f32, Rgba)]) -> Vec<(f32, Rgba)> {
        let mut s: Vec<(f32, Rgba)> = stops
            .iter()
            .copied()
            .filter(|(t, c)| t.is_finite() && c.iter().all(|v| v.is_finite()))
            .collect();
        s.sort_by(|a, b| a.0.total_cmp(&b.0));
        s
    }

    /// The paint with every colour's alpha times `k`.
    #[must_use]
    pub fn faded(&self, k: f32) -> Self {
        let fade = |c: Rgba| [c[0], c[1], c[2], c[3] * k];
        match self {
            Self::Solid(c) => Self::Solid(fade(*c)),
            Self::Linear { angle, stops } => Self::Linear {
                angle: *angle,
                stops: stops.iter().map(|&(t, c)| (t, fade(c))).collect(),
            },
            Self::Radial { stops } => Self::Radial {
                stops: stops.iter().map(|&(t, c)| (t, fade(c))).collect(),
            },
        }
    }
}

/// A paint ready to sample over one box.
struct Sampler {
    kind: SamplerKind,
    stops: Vec<(f32, Rgba)>,
}

enum SamplerKind {
    Solid(Rgba),
    /// Position of a point: `0.5 + (p - centre) · dir`.
    Linear {
        centre: Vec2,
        dir: Vec2,
    },
    /// Position: the length of `(p - centre) / half`.
    Radial {
        centre: Vec2,
        half: Vec2,
    },
}

impl Sampler {
    fn new(paint: &Paint, rect: [f32; 4]) -> Self {
        let [x, y, w, h] = rect;
        let centre = Vec2::new(x + w / 2.0, y + h / 2.0);
        match paint {
            Paint::Solid(c) => Self {
                kind: SamplerKind::Solid(*c),
                stops: Vec::new(),
            },
            Paint::Linear { angle, stops } => {
                let a = angle.to_radians();
                let d = Vec2::new(a.sin(), -a.cos());
                // CSS: the gradient line spans the box's far corners.
                let len = (w * a.sin()).abs() + (h * a.cos()).abs();
                Self {
                    kind: SamplerKind::Linear {
                        centre,
                        dir: if len > 1e-6 { d / len } else { Vec2::ZERO },
                    },
                    stops: Paint::sorted(stops),
                }
            }
            Paint::Radial { stops } => Self {
                kind: SamplerKind::Radial {
                    centre,
                    half: Vec2::new((w / 2.0).max(1e-3), (h / 2.0).max(1e-3)),
                },
                stops: Paint::sorted(stops),
            },
        }
    }

    fn t(&self, p: Vec2) -> f32 {
        match self.kind {
            SamplerKind::Solid(_) => 0.0,
            SamplerKind::Linear { centre, dir } => 0.5 + (p - centre).dot(dir),
            SamplerKind::Radial { centre, half } => ((p - centre) / half).length(),
        }
    }

    fn at(&self, p: Vec2) -> Rgba {
        match self.kind {
            SamplerKind::Solid(c) => c,
            _ => Paint::stop_color(&self.stops, self.t(p)),
        }
    }
}

/// The outline of a shape, inside its box.
#[derive(Debug, Clone, PartialEq)]
pub enum Outline {
    /// A rectangle with rounded corners: radii top-left, top-right,
    /// bottom-right, bottom-left (each at most half the shorter side).
    Rect {
        /// Corner radii in pixels.
        radii: [f32; 4],
    },
    /// The ellipse that fills the box.
    Ellipse,
    /// A closed path: its points relative to the box's top-left (any
    /// simple polygon, convex or not).
    Polygon(Vec<[f32; 2]>),
    /// An open line through its points (relative to the box's top-left),
    /// drawn with the style's border (or its fill colour).
    Polyline(Vec<[f32; 2]>),
}

/// A drop shadow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    /// How far it's moved from the shape.
    pub offset: [f32; 2],
    /// How soft its edge is (pixels the edge fades over).
    pub blur: f32,
    /// How much bigger than the shape it is.
    pub spread: f32,
    /// Its colour.
    pub color: Rgba,
}

/// How a shape is painted.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorStyle {
    /// The inside (`None`: none).
    pub fill: Option<Paint>,
    /// An inside border: width and colour (a line's stroke).
    pub border: Option<(f32, Rgba)>,
    /// A shadow under it.
    pub shadow: Option<Shadow>,
    /// Layer blur: the fill's edge fades over this many pixels.
    pub blur: f32,
    /// Everything's alpha is multiplied by this.
    pub opacity: f32,
}

impl Default for VectorStyle {
    fn default() -> Self {
        Self {
            fill: None,
            border: None,
            shadow: None,
            blur: 0.0,
            opacity: 1.0,
        }
    }
}

/// One corner of a coloured triangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorVertex {
    /// Where, in pixels.
    pub pos: [f32; 2],
    /// Its colour; the triangle blends between its corners.
    pub color: Rgba,
}

/// A coloured triangle.
pub type ColorTri = [ColorVertex; 3];

fn v(p: Vec2, color: Rgba) -> ColorVertex {
    ColorVertex {
        pos: [p.x, p.y],
        color,
    }
}

/// Segments per rounded corner of radius `r`.
fn corner_segments(r: f32) -> usize {
    // 2 for tiny corners, up to 16 for big ones.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = (r.max(0.0).sqrt() * 1.6).ceil() as usize;
    n.clamp(2, 16)
}

fn ellipse_segments(w: f32, h: f32) -> usize {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = ((w.abs() + h.abs()).max(0.0).sqrt() * 3.0).ceil() as usize;
    n.clamp(16, 128)
}

/// Twice the signed area (positive: clockwise on the screen).
fn area2(points: &[Vec2]) -> f32 {
    let n = points.len();
    (0..n)
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            a.x * b.y - b.x * a.y
        })
        .sum()
}

/// Points moved out (`d > 0`) or in along their mitred normals; `closed`
/// for a polygon (positive area), else an open line.
fn offset_points(points: &[Vec2], d: f32, closed: bool) -> Vec<Vec2> {
    let n = points.len();
    if d == 0.0 || n < 2 {
        return points.to_vec();
    }
    let normal = |a: Vec2, b: Vec2| {
        let e = (b - a).normalize_or_zero();
        Vec2::new(e.y, -e.x)
    };
    (0..n)
        .map(|i| {
            let prev = if i > 0 {
                Some(points[i - 1])
            } else if closed {
                Some(points[n - 1])
            } else {
                None
            };
            let next = if i + 1 < n {
                Some(points[i + 1])
            } else if closed {
                Some(points[0])
            } else {
                None
            };
            let p = points[i];
            let n1 = prev.map(|a| normal(a, p));
            let n2 = next.map(|b| normal(p, b));
            let m = match (n1, n2) {
                (Some(a), Some(b)) => {
                    let sum = (a + b).normalize_or_zero();
                    let cos = sum.dot(a).max(0.25);
                    sum / cos
                }
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => Vec2::ZERO,
            };
            p + m * d
        })
        .collect()
}

/// The closed outline of `shape` in `rect`, grown by `grow` pixels (in
/// when negative): always the same number of points for one shape, so two
/// rings can be joined point to point. Clockwise on the screen.
fn ring(shape: &Outline, rect: [f32; 4], grow: f32) -> Vec<Vec2> {
    let [x, y, w, h] = rect;
    match shape {
        Outline::Rect { radii } => {
            let limit = (w.min(h) / 2.0).max(0.0);
            let base: [f32; 4] = radii.map(|r| r.clamp(0.0, limit));
            let (mut x0, mut y0) = (x - grow, y - grow);
            let (mut x1, mut y1) = (x + w + grow, y + h + grow);
            if x1 < x0 {
                let m = f32::midpoint(x0, x1);
                (x0, x1) = (m, m);
            }
            if y1 < y0 {
                let m = f32::midpoint(y0, y1);
                (y0, y1) = (m, m);
            }
            let limit = ((x1 - x0).min(y1 - y0) / 2.0).max(0.0);
            let r = base.map(|r| {
                if r > 0.0 {
                    (r + grow).clamp(0.0, limit)
                } else {
                    0.0
                }
            });
            // Square corners grown out round off (as CSS box shadows do).
            let r = std::array::from_fn::<f32, 4, _>(|i| {
                if base[i] == 0.0 && grow > 0.0 {
                    grow.min(limit)
                } else {
                    r[i]
                }
            });
            let seg = corner_segments(base.iter().copied().fold(grow.abs(), f32::max));
            let centres = [
                (Vec2::new(x0 + r[0], y0 + r[0]), r[0], 180.0_f32),
                (Vec2::new(x1 - r[1], y0 + r[1]), r[1], 270.0),
                (Vec2::new(x1 - r[2], y1 - r[2]), r[2], 0.0),
                (Vec2::new(x0 + r[3], y1 - r[3]), r[3], 90.0),
            ];
            let mut out = Vec::with_capacity(4 * (seg + 1));
            for (c, r, from) in centres {
                for k in 0..=seg {
                    #[allow(clippy::cast_precision_loss)]
                    let a = (from + 90.0 * k as f32 / seg as f32).to_radians();
                    out.push(c + Vec2::new(a.cos(), a.sin()) * r);
                }
            }
            out
        }
        Outline::Ellipse => {
            let c = Vec2::new(x + w / 2.0, y + h / 2.0);
            let (a, b) = ((w / 2.0 + grow).max(0.0), (h / 2.0 + grow).max(0.0));
            let n = ellipse_segments(w, h);
            (0..n)
                .map(|k| {
                    #[allow(clippy::cast_precision_loss)]
                    let t = std::f32::consts::TAU * k as f32 / n as f32;
                    c + Vec2::new(t.cos() * a, t.sin() * b)
                })
                .collect()
        }
        Outline::Polygon(points) | Outline::Polyline(points) => {
            let mut pts: Vec<Vec2> = points
                .iter()
                .filter(|p| p[0].is_finite() && p[1].is_finite())
                .map(|p| Vec2::new(x + p[0], y + p[1]))
                .collect();
            if area2(&pts) < 0.0 {
                pts.reverse();
            }
            offset_points(&pts, grow, true)
        }
    }
}

/// Triangles covering a simple polygon (clockwise on the screen), by ear
/// clipping; convex ones are fanned.
fn triangulate(points: &[Vec2]) -> Vec<[Vec2; 3]> {
    let n = points.len();
    if n < 3 {
        return Vec::new();
    }
    let cross = |a: Vec2, b: Vec2, c: Vec2| (b - a).perp_dot(c - a);
    let convex =
        (0..n).all(|i| cross(points[i], points[(i + 1) % n], points[(i + 2) % n]) >= -1e-4);
    if convex {
        let centre = points.iter().copied().sum::<Vec2>() / {
            #[allow(clippy::cast_precision_loss)]
            let k = n as f32;
            k
        };
        return (0..n)
            .map(|i| [centre, points[i], points[(i + 1) % n]])
            .collect();
    }
    let mut idx: Vec<usize> = (0..n).collect();
    let mut out = Vec::with_capacity(n - 2);
    let mut guard = 0;
    while idx.len() > 3 && guard < n * n {
        guard += 1;
        let m = idx.len();
        let mut clipped = false;
        for i in 0..m {
            let (ia, ib, ic) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            let (a, b, c) = (points[ia], points[ib], points[ic]);
            if cross(a, b, c) <= 1e-6 {
                continue; // a reflex (or flat) corner
            }
            let inside = idx.iter().any(|&j| {
                if j == ia || j == ib || j == ic {
                    return false;
                }
                let p = points[j];
                cross(a, b, p) >= 0.0 && cross(b, c, p) >= 0.0 && cross(c, a, p) >= 0.0
            });
            if inside {
                continue;
            }
            out.push([a, b, c]);
            idx.remove(i);
            clipped = true;
            break;
        }
        if !clipped {
            break; // not simple: give up on the rest
        }
    }
    if idx.len() == 3 {
        out.push([points[idx[0]], points[idx[1]], points[idx[2]]]);
    }
    out
}

/// Splits a convex polygon by the line where `t(p) = s`.
fn split_poly(poly: &[Vec2], s: f32, t: &dyn Fn(Vec2) -> f32) -> (Vec<Vec2>, Vec<Vec2>) {
    let (mut below, mut above) = (Vec::new(), Vec::new());
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let (ta, tb) = (t(a) - s, t(b) - s);
        if ta <= 0.0 {
            below.push(a);
        }
        if ta >= 0.0 {
            above.push(a);
        }
        if (ta < 0.0 && tb > 0.0) || (ta > 0.0 && tb < 0.0) {
            let p = a + (b - a) * (ta / (ta - tb));
            below.push(p);
            above.push(p);
        }
    }
    (below, above)
}

/// Fill triangles coloured by `paint`: exact for one colour and linear
/// gradients (cut along every stop), subdivided for radial ones.
fn paint_tris(out: &mut Vec<ColorTri>, tris: &[[Vec2; 3]], sampler: &Sampler, rect: [f32; 4]) {
    match sampler.kind {
        SamplerKind::Solid(c) => {
            out.extend(tris.iter().map(|t| [v(t[0], c), v(t[1], c), v(t[2], c)]));
        }
        SamplerKind::Linear { .. } => {
            let t = |p: Vec2| sampler.t(p);
            for tri in tris {
                let mut pieces = vec![tri.to_vec()];
                for &(s, _) in &sampler.stops {
                    let mut next = Vec::with_capacity(pieces.len() + 1);
                    for piece in pieces {
                        let (a, b) = split_poly(&piece, s, &t);
                        for part in [a, b] {
                            if part.len() >= 3 {
                                next.push(part);
                            }
                        }
                    }
                    pieces = next;
                }
                for piece in pieces {
                    for i in 1..piece.len() - 1 {
                        let (a, b, c) = (piece[0], piece[i], piece[i + 1]);
                        out.push([
                            v(a, sampler.at(a)),
                            v(b, sampler.at(b)),
                            v(c, sampler.at(c)),
                        ]);
                    }
                }
            }
        }
        SamplerKind::Radial { .. } => {
            fn split(
                out: &mut Vec<ColorTri>,
                t: [Vec2; 3],
                sampler: &Sampler,
                step: f32,
                depth: u32,
            ) {
                let longest = (t[0] - t[1])
                    .length()
                    .max((t[1] - t[2]).length())
                    .max((t[2] - t[0]).length());
                if longest <= step || depth >= 5 {
                    out.push([
                        v(t[0], sampler.at(t[0])),
                        v(t[1], sampler.at(t[1])),
                        v(t[2], sampler.at(t[2])),
                    ]);
                    return;
                }
                let (ab, bc, ca) = (
                    (t[0] + t[1]) / 2.0,
                    (t[1] + t[2]) / 2.0,
                    (t[2] + t[0]) / 2.0,
                );
                for sub in [[t[0], ab, ca], [ab, t[1], bc], [ca, bc, t[2]], [ab, bc, ca]] {
                    split(out, sub, sampler, step, depth + 1);
                }
            }
            let step = (rect[2].max(rect[3]) / 16.0).max(2.0);
            for tri in tris {
                split(out, *tri, sampler, step, 0);
            }
        }
    }
}

/// The band between two rings of equal length: `inner` coloured by
/// `inner_color`, `outer` by `outer_color` (per point).
fn band(
    out: &mut Vec<ColorTri>,
    inner: &[Vec2],
    outer: &[Vec2],
    inner_color: &dyn Fn(Vec2) -> Rgba,
    outer_color: &dyn Fn(Vec2) -> Rgba,
    closed: bool,
) {
    let n = inner.len().min(outer.len());
    let edges = if closed { n } else { n.saturating_sub(1) };
    for i in 0..edges {
        let j = (i + 1) % n;
        let (a, b) = (inner[i], inner[j]);
        let (c, d) = (outer[j], outer[i]);
        let (ca, cb) = (inner_color(a), inner_color(b));
        let (cc, cd) = (outer_color(c), outer_color(d));
        out.push([v(a, ca), v(b, cb), v(c, cc)]);
        out.push([v(a, ca), v(c, cc), v(d, cd)]);
    }
}

fn clear(c: Rgba) -> Rgba {
    [c[0], c[1], c[2], 0.0]
}

/// A soft-edged filled shape: solid out to `grow - soft / 2`, fading to
/// nothing at `grow + soft / 2`.
fn soft_fill(
    out: &mut Vec<ColorTri>,
    shape: &Outline,
    rect: [f32; 4],
    grow: f32,
    soft: f32,
    sampler: &Sampler,
) {
    let soft = soft.max(0.0);
    let core = ring(shape, rect, grow - soft / 2.0);
    let tris = if matches!(shape, Outline::Polygon(_)) {
        triangulate(&core)
    } else {
        // Rectangles and ellipses are convex: a fan from the middle.
        let c = Vec2::new(rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
        (0..core.len())
            .map(|i| [c, core[i], core[(i + 1) % core.len()]])
            .collect()
    };
    paint_tris(out, &tris, sampler, rect);
    if soft > 0.0 {
        let edge = ring(shape, rect, grow + soft / 2.0);
        band(
            out,
            &core,
            &edge,
            &|p| sampler.at(p),
            &|p| clear(sampler.at(p)),
            true,
        );
    }
}

/// An open line's two sides, `width` apart.
fn stroke_line(out: &mut Vec<ColorTri>, points: &[Vec2], width: f32, color: Rgba) {
    if points.len() < 2 || width <= 0.0 {
        return;
    }
    let left = offset_points(points, width / 2.0, false);
    let right = offset_points(points, -width / 2.0, false);
    band(out, &right, &left, &|_| color, &|_| color, false);
}

/// The triangles for `shape` in `rect` (`x, y, w, h`) painted with
/// `style`, back to front: shadow, fill, border.
#[must_use]
pub fn tessellate(rect: [f32; 4], shape: &Outline, style: &VectorStyle) -> Vec<ColorTri> {
    let mut out = Vec::new();
    if !rect.iter().all(|v| v.is_finite()) || rect[2] < 0.0 || rect[3] < 0.0 {
        return out;
    }
    let opacity = style.opacity.clamp(0.0, 1.0);
    if opacity <= 0.0 {
        return out;
    }
    if let Outline::Polyline(points) = shape {
        let pts: Vec<Vec2> = points
            .iter()
            .filter(|p| p[0].is_finite() && p[1].is_finite())
            .map(|p| Vec2::new(rect[0] + p[0], rect[1] + p[1]))
            .collect();
        let (width, color) = style.border.unwrap_or_else(|| {
            let c = match &style.fill {
                Some(Paint::Solid(c)) => *c,
                Some(Paint::Linear { stops, .. } | Paint::Radial { stops }) => {
                    Paint::sorted(stops).first().map_or([1.0; 4], |s| s.1)
                }
                None => [1.0; 4],
            };
            (2.0, c)
        });
        if let Some(sh) = style.shadow {
            let moved: Vec<Vec2> = pts
                .iter()
                .map(|p| *p + Vec2::new(sh.offset[0], sh.offset[1]))
                .collect();
            stroke_line(&mut out, &moved, width + 2.0 * sh.spread.max(0.0), sh.color);
        }
        stroke_line(&mut out, &pts, width, color);
    } else {
        if let Some(sh) = style.shadow {
            let moved = [
                rect[0] + sh.offset[0],
                rect[1] + sh.offset[1],
                rect[2],
                rect[3],
            ];
            let sampler = Sampler::new(&Paint::Solid(sh.color), moved);
            soft_fill(&mut out, shape, moved, sh.spread, sh.blur, &sampler);
        }
        if let Some(fill) = &style.fill {
            let sampler = Sampler::new(fill, rect);
            soft_fill(&mut out, shape, rect, 0.0, style.blur, &sampler);
        }
        if let Some((width, color)) = style.border {
            if width > 0.0 {
                let outer = ring(shape, rect, 0.0);
                let inner = ring(shape, rect, -width);
                band(&mut out, &inner, &outer, &|_| color, &|_| color, true);
            }
        }
    }
    if opacity < 1.0 {
        for tri in &mut out {
            for c in tri.iter_mut() {
                c.color[3] *= opacity;
            }
        }
    }
    out
}

/// Coloured triangles as sprites (each a quad with its last corner
/// repeated, drawn with `white`, the renderer's white texture).
#[must_use]
pub fn mesh_sprites(white: &Texture, tris: &[ColorTri]) -> Vec<Sprite> {
    tris.iter()
        .map(|t| {
            let corner = |c: &ColorVertex| [c.pos[0], c.pos[1], 0.5, 0.5];
            let mut s = Sprite::new(white.clone());
            s.corners = Some([corner(&t[0]), corner(&t[1]), corner(&t[2]), corner(&t[2])]);
            s.colors = Some([t[0].color, t[1].color, t[2].color, t[2].color]);
            s
        })
        .collect()
}

/// Turns every colour of `tris` from sRGB to linear (UI documents give
/// sRGB colours and blend gradients in sRGB, as design tools do; the HUD
/// draws linear ones).
pub fn tris_to_linear(tris: &mut [ColorTri]) {
    let lin = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    for tri in tris {
        for p in tri.iter_mut() {
            p.color = [
                lin(p.color[0]),
                lin(p.color[1]),
                lin(p.color[2]),
                p.color[3],
            ];
        }
    }
}

/// A projective map of the plane (a 3×3 matrix, row by row): how a flat UI
/// panel placed in the 3D world lands on the screen. Maps `(x, y)` to
/// `((a x + b y + c) / w, (d x + e y + f) / w)` with `w = g x + h y + i`.
#[must_use]
pub fn warp_point(m: &[f32; 9], p: Vec2) -> Option<Vec2> {
    let w = m[6] * p.x + m[7] * p.y + m[8];
    if w.abs() < 1e-9 || !w.is_finite() {
        return None;
    }
    Some(Vec2::new(
        (m[0] * p.x + m[1] * p.y + m[2]) / w,
        (m[3] * p.x + m[4] * p.y + m[5]) / w,
    ))
}

/// Moves every sprite's corners through the projective map `m` (see
/// [`warp_point`]); sprites whose corners don't map are dropped.
#[must_use]
pub fn warp_sprites(sprites: Vec<Sprite>, m: &[f32; 9]) -> Vec<Sprite> {
    sprites
        .into_iter()
        .filter_map(|mut s| {
            let mut corners = crate::shapes::sprite_corners(&s);
            for c in &mut corners {
                let p = warp_point(m, Vec2::new(c[0], c[1]))?;
                (c[0], c[1]) = (p.x, p.y);
            }
            s.corners = Some(corners);
            Some(s)
        })
        .collect()
}

/// The projective map taking the corners of `rect` (`x, y, w, h`:
/// top-left, top-right, bottom-right, bottom-left) to the four points
/// `to`. `None` when the points are degenerate.
#[must_use]
pub fn warp_from_rect(rect: [f32; 4], to: [[f32; 2]; 4]) -> Option<[f32; 9]> {
    let [x, y, w, h] = rect;
    let from = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    // Solve the 8 unknowns (i = 1) with Gaussian elimination, in f64.
    let mut a = [[0.0_f64; 9]; 8];
    for k in 0..4 {
        let (sx, sy) = (f64::from(from[k][0]), f64::from(from[k][1]));
        let (dx, dy) = (f64::from(to[k][0]), f64::from(to[k][1]));
        a[2 * k] = [sx, sy, 1.0, 0.0, 0.0, 0.0, -dx * sx, -dx * sy, dx];
        a[2 * k + 1] = [0.0, 0.0, 0.0, sx, sy, 1.0, -dy * sx, -dy * sy, dy];
    }
    for col in 0..8 {
        let pivot = (col..8).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[pivot][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        for row in 0..8 {
            if row != col {
                let f = a[row][col] / a[col][col];
                if f != 0.0 {
                    for k in col..9 {
                        a[row][k] -= f * a[col][k];
                    }
                }
            }
        }
    }
    let mut m = [0.0_f32; 9];
    for (k, slot) in m.iter_mut().enumerate().take(8) {
        #[allow(clippy::cast_possible_truncation)]
        let value = (a[k][8] / a[k][k]) as f32;
        *slot = value;
    }
    m[8] = 1.0;
    m.iter().all(|v| v.is_finite()).then_some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(tris: &[ColorTri]) -> f32 {
        tris.iter()
            .map(|t| {
                let (a, b, c) = (
                    Vec2::from(t[0].pos),
                    Vec2::from(t[1].pos),
                    Vec2::from(t[2].pos),
                );
                (b - a).perp_dot(c - a).abs() / 2.0
            })
            .sum()
    }

    fn fill(c: Rgba) -> VectorStyle {
        VectorStyle {
            fill: Some(Paint::Solid(c)),
            ..VectorStyle::default()
        }
    }

    #[test]
    fn a_plain_rectangle_covers_its_box() {
        let tris = tessellate(
            [10.0, 20.0, 100.0, 50.0],
            &Outline::Rect { radii: [0.0; 4] },
            &fill([1.0; 4]),
        );
        assert!((area(&tris) - 5000.0).abs() < 0.5, "{}", area(&tris));
    }

    #[test]
    fn rounded_corners_cut_their_area() {
        let r = 10.0_f32;
        let tris = tessellate(
            [0.0, 0.0, 100.0, 50.0],
            &Outline::Rect { radii: [r; 4] },
            &fill([1.0; 4]),
        );
        let want = 5000.0 - (4.0 - std::f32::consts::PI) * r * r;
        assert!(
            (area(&tris) - want).abs() < 5.0,
            "{} vs {want}",
            area(&tris)
        );
        // Radii larger than the box are clamped to half its short side.
        let pill = tessellate(
            [0.0, 0.0, 100.0, 20.0],
            &Outline::Rect { radii: [99.0; 4] },
            &fill([1.0; 4]),
        );
        let want = 80.0 * 20.0 + std::f32::consts::PI * 100.0;
        assert!((area(&pill) - want).abs() < 4.0, "{}", area(&pill));
    }

    #[test]
    fn an_ellipse_has_an_ellipses_area() {
        let tris = tessellate([0.0, 0.0, 80.0, 40.0], &Outline::Ellipse, &fill([1.0; 4]));
        let want = std::f32::consts::PI * 40.0 * 20.0;
        assert!((area(&tris) - want).abs() / want < 0.01);
    }

    #[test]
    fn concave_paths_are_filled_without_spilling() {
        // An L: 3 of the 4 squares of a 2×2 block.
        let l = Outline::Polygon(vec![
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 10.0],
            [20.0, 10.0],
            [20.0, 20.0],
            [0.0, 20.0],
        ]);
        let tris = tessellate([0.0, 0.0, 20.0, 20.0], &l, &fill([1.0; 4]));
        assert!((area(&tris) - 300.0).abs() < 0.01, "{}", area(&tris));
        // Counter-clockwise points give the same.
        let Outline::Polygon(mut pts) = l else {
            unreachable!()
        };
        pts.reverse();
        let tris = tessellate(
            [0.0, 0.0, 20.0, 20.0],
            &Outline::Polygon(pts),
            &fill([1.0; 4]),
        );
        assert!((area(&tris) - 300.0).abs() < 0.01);
    }

    #[test]
    fn linear_gradients_hit_every_stop_exactly() {
        let style = VectorStyle {
            fill: Some(Paint::Linear {
                angle: 90.0,
                stops: vec![
                    (0.0, [1.0, 0.0, 0.0, 1.0]),
                    (0.5, [0.0, 1.0, 0.0, 1.0]),
                    (1.0, [0.0, 0.0, 1.0, 1.0]),
                ],
            }),
            ..VectorStyle::default()
        };
        let tris = tessellate(
            [0.0, 0.0, 100.0, 10.0],
            &Outline::Rect { radii: [0.0; 4] },
            &style,
        );
        // Every corner's colour is the gradient at its x.
        for c in tris.iter().flatten() {
            let t = c.pos[0] / 100.0;
            let want = Paint::stop_color(
                &[
                    (0.0, [1.0, 0.0, 0.0, 1.0]),
                    (0.5, [0.0, 1.0, 0.0, 1.0]),
                    (1.0, [0.0, 0.0, 1.0, 1.0]),
                ],
                t,
            );
            for i in 0..4 {
                assert!((c.color[i] - want[i]).abs() < 1e-4);
            }
        }
        // Cut at the middle stop: some corner sits on x = 50.
        assert!(tris
            .iter()
            .flatten()
            .any(|c| (c.pos[0] - 50.0).abs() < 1e-3));
        assert!((area(&tris) - 1000.0).abs() < 0.1);
    }

    #[test]
    fn radial_gradients_run_from_the_middle_out() {
        let style = VectorStyle {
            fill: Some(Paint::Radial {
                stops: vec![(0.0, [1.0; 4]), (1.0, [0.0, 0.0, 0.0, 1.0])],
            }),
            ..VectorStyle::default()
        };
        let tris = tessellate([0.0, 0.0, 100.0, 100.0], &Outline::Ellipse, &style);
        let centre = tris
            .iter()
            .flatten()
            .find(|c| (Vec2::from(c.pos) - Vec2::splat(50.0)).length() < 1e-3)
            .expect("a corner in the middle");
        assert!((centre.color[0] - 1.0).abs() < 1e-4);
        for c in tris.iter().flatten() {
            let d = (Vec2::from(c.pos) - Vec2::splat(50.0)).length() / 50.0;
            assert!((c.color[0] - (1.0 - d.min(1.0))).abs() < 1e-3);
        }
    }

    #[test]
    fn shadows_borders_blur_and_opacity() {
        let style = VectorStyle {
            fill: Some(Paint::Solid([1.0; 4])),
            border: Some((2.0, [0.0, 0.0, 0.0, 1.0])),
            shadow: Some(Shadow {
                offset: [0.0, 4.0],
                blur: 8.0,
                spread: 0.0,
                color: [0.0, 0.0, 0.0, 0.5],
            }),
            blur: 0.0,
            opacity: 0.5,
        };
        let tris = tessellate(
            [0.0, 0.0, 40.0, 20.0],
            &Outline::Rect { radii: [6.0; 4] },
            &style,
        );
        let corners: Vec<ColorVertex> = tris.iter().flatten().copied().collect();
        // The shadow reaches below the shape and fades out there.
        let lowest = corners.iter().map(|c| c.pos[1]).fold(f32::MIN, f32::max);
        assert!((lowest - 28.0).abs() < 1e-3, "{lowest}");
        assert!(corners
            .iter()
            .filter(|c| (c.pos[1] - lowest).abs() < 1e-3)
            .all(|c| c.color[3] == 0.0));
        // Opacity halves everything: nothing is above half alpha.
        assert!(corners.iter().all(|c| c.color[3] <= 0.5 + 1e-6));
        // The border's black is there, at half alpha.
        assert!(corners
            .iter()
            .any(|c| c.color[0] == 0.0 && (c.color[3] - 0.5).abs() < 1e-6));
        // Layer blur fades the fill's edge out past the box.
        let soft = VectorStyle {
            blur: 6.0,
            ..fill([1.0; 4])
        };
        let tris = tessellate([0.0, 0.0, 40.0, 20.0], &Outline::Ellipse, &soft);
        let far = tris
            .iter()
            .flatten()
            .map(|c| c.pos[0])
            .fold(f32::MIN, f32::max);
        assert!((far - 43.0).abs() < 1e-3);
        // Zero opacity draws nothing.
        let gone = VectorStyle {
            opacity: 0.0,
            ..fill([1.0; 4])
        };
        assert_eq!(
            tessellate([0.0, 0.0, 4.0, 4.0], &Outline::Ellipse, &gone).len(),
            0
        );
    }

    #[test]
    fn lines_are_stroked_at_their_width() {
        let style = VectorStyle {
            border: Some((4.0, [1.0; 4])),
            ..VectorStyle::default()
        };
        let tris = tessellate(
            [0.0, 0.0, 100.0, 0.0],
            &Outline::Polyline(vec![[0.0, 0.0], [100.0, 0.0]]),
            &style,
        );
        assert!((area(&tris) - 400.0).abs() < 0.01);
    }

    #[test]
    fn warps_map_a_rectangle_onto_any_four_points() {
        let to = [[10.0, 10.0], [90.0, 20.0], [80.0, 70.0], [5.0, 60.0]];
        let m = warp_from_rect([0.0, 0.0, 200.0, 100.0], to).unwrap();
        for (p, want) in [
            (Vec2::new(0.0, 0.0), to[0]),
            (Vec2::new(200.0, 0.0), to[1]),
            (Vec2::new(200.0, 100.0), to[2]),
            (Vec2::new(0.0, 100.0), to[3]),
        ] {
            let got = warp_point(&m, p).unwrap();
            assert!(
                (got - Vec2::from(want)).length() < 1e-3,
                "{got:?} vs {want:?}"
            );
        }
        assert!(warp_from_rect([0.0, 0.0, 1.0, 1.0], [[0.0, 0.0]; 4]).is_none());
    }
}
