//! HUD drawing shared by every runner (Oberon's Play, `run_scene` and
//! exported games): how an image fills its box (stretched, contained,
//! covering, nine-sliced or tiled, from the whole file or a region of it),
//! quads with explicit corners (what the script API turns lines, circles,
//! arcs, polygons and rounded boxes into), turning a HUD item about a
//! pivot, and clipping sprites to a rectangle.
//!
//! Everything is in screen pixels with the origin top-left, y down. Angles
//! follow [`Sprite::rotation`]: positive turns clockwise on the screen.

use glam::Vec2;

use crate::{Sprite, Texture};

/// How an image fills the box it's drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImageFit {
    /// Stretched to the box (its shape may change).
    #[default]
    Stretch,
    /// As big as fits inside the box, keeping its shape (bars around it).
    Contain,
    /// Fills the box, keeping its shape (the edges that stick out are cut).
    Cover,
    /// Nine-slice: the corners keep their size, the edges stretch one way
    /// and the middle both (a panel or button frame of any size).
    Slice,
    /// Repeated at its own size from the top-left corner.
    Tile,
}

impl ImageFit {
    /// Every fit, as scripts and UI documents name them.
    pub const NAMES: [&'static str; 5] = ["stretch", "contain", "cover", "slice", "tile"];

    /// The fit called `name` (`"stretch"`, `"contain"`, `"cover"`,
    /// `"slice"` / `"nine_slice"` or `"tile"`; empty: stretch).
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        let key = name.trim().to_ascii_lowercase().replace(['-', ' '], "_");
        Some(match key.as_str() {
            "" | "stretch" | "fill" => Self::Stretch,
            "contain" | "fit" => Self::Contain,
            "cover" => Self::Cover,
            "slice" | "nine_slice" | "9_slice" | "nineslice" => Self::Slice,
            "tile" | "repeat" => Self::Tile,
            _ => return None,
        })
    }

    /// The fit's name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Stretch => "stretch",
            Self::Contain => "contain",
            Self::Cover => "cover",
            Self::Slice => "slice",
            Self::Tile => "tile",
        }
    }
}

/// How a HUD image is cut and fitted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageStyle {
    /// How it fills its box.
    pub fit: ImageFit,
    /// The part of the file to draw, in its pixels: x, y (from the
    /// top-left), width, height. `None`: all of it.
    pub region: Option<[f32; 4]>,
    /// [`ImageFit::Slice`]: the borders that keep their size, in the
    /// image's pixels: left, top, right, bottom.
    pub slice: [f32; 4],
    /// How many screen pixels one image pixel takes for nine-slice borders
    /// and tiles (the HUD's scale).
    pub pixel: f32,
}

impl Default for ImageStyle {
    fn default() -> Self {
        Self {
            fit: ImageFit::Stretch,
            region: None,
            slice: [0.0; 4],
            pixel: 1.0,
        }
    }
}

impl ImageStyle {
    /// Whether it draws the whole image stretched (one plain sprite).
    #[must_use]
    pub fn is_plain(&self) -> bool {
        self.fit == ImageFit::Stretch && self.region.is_none()
    }
}

/// One piece of a fitted image: where it goes (`x, y, w, h`) and the part
/// of the texture it shows (`u0, v0, u1, v1`).
pub type ImagePiece = ([f32; 4], [f32; 4]);

/// The most pieces one tiled image makes.
const MAX_TILES: usize = 4096;

/// How an image `image` pixels big fills the box `dst` (`x, y, w, h`):
/// the pieces to draw. Empty when there's nothing to see.
#[must_use]
#[allow(clippy::many_single_char_names)]
pub fn image_pieces(image: (f32, f32), dst: [f32; 4], style: &ImageStyle) -> Vec<ImagePiece> {
    let (iw, ih) = (image.0.max(1.0), image.1.max(1.0));
    let [x, y, w, h] = dst;
    let drawable = w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite();
    if !drawable {
        return Vec::new();
    }
    // The region, kept inside the image.
    let [rx, ry, rw, rh] = style.region.map_or([0.0, 0.0, iw, ih], |[rx, ry, rw, rh]| {
        let rx = rx.clamp(0.0, iw);
        let ry = ry.clamp(0.0, ih);
        [rx, ry, rw.clamp(0.0, iw - rx), rh.clamp(0.0, ih - ry)]
    });
    if rw <= 0.0 || rh <= 0.0 {
        return Vec::new();
    }
    let uv =
        |sx: f32, sy: f32, sw: f32, sh: f32| [sx / iw, sy / ih, (sx + sw) / iw, (sy + sh) / ih];
    match style.fit {
        ImageFit::Stretch => vec![(dst, uv(rx, ry, rw, rh))],
        ImageFit::Contain => {
            let k = (w / rw).min(h / rh);
            let (pw, ph) = (rw * k, rh * k);
            vec![(
                [x + (w - pw) / 2.0, y + (h - ph) / 2.0, pw, ph],
                uv(rx, ry, rw, rh),
            )]
        }
        ImageFit::Cover => {
            let k = (w / rw).max(h / rh);
            let (sw, sh) = (w / k, h / k);
            vec![(dst, uv(rx + (rw - sw) / 2.0, ry + (rh - sh) / 2.0, sw, sh))]
        }
        ImageFit::Slice => {
            // Borders in image pixels, never more than the region.
            let [mut l, mut t, mut r, mut b] = style.slice.map(|v| v.max(0.0));
            if l + r > rw {
                let k = rw / (l + r);
                (l, r) = (l * k, r * k);
            }
            if t + b > rh {
                let k = rh / (t + b);
                (t, b) = (t * k, b * k);
            }
            // Drawn borders: scaled by the pixel size, shrunk to fit.
            let px = if style.pixel > 0.0 { style.pixel } else { 1.0 };
            let (mut dl, mut dr, mut dt, mut db) = (l * px, r * px, t * px, b * px);
            if dl + dr > w {
                let k = w / (dl + dr);
                (dl, dr) = (dl * k, dr * k);
            }
            if dt + db > h {
                let k = h / (dt + db);
                (dt, db) = (dt * k, db * k);
            }
            let xs = [
                (x, dl, rx, l),
                (x + dl, w - dl - dr, rx + l, rw - l - r),
                (x + w - dr, dr, rx + rw - r, r),
            ];
            let ys = [
                (y, dt, ry, t),
                (y + dt, h - dt - db, ry + t, rh - t - b),
                (y + h - db, db, ry + rh - b, b),
            ];
            let mut out = Vec::with_capacity(9);
            for &(py, ph, sy, sh) in &ys {
                for &(px, pw, sx, sw) in &xs {
                    if pw > 1e-4 && ph > 1e-4 && sw > 1e-4 && sh > 1e-4 {
                        out.push(([px, py, pw, ph], uv(sx, sy, sw, sh)));
                    }
                }
            }
            out
        }
        ImageFit::Tile => {
            let px = if style.pixel > 0.0 { style.pixel } else { 1.0 };
            let (tw, th) = (rw * px, rh * px);
            let mut out = Vec::new();
            let mut ty = 0.0;
            while ty < h - 1e-3 {
                let ph = th.min(h - ty);
                let mut tx = 0.0;
                while tx < w - 1e-3 {
                    if out.len() >= MAX_TILES {
                        return out;
                    }
                    let pw = tw.min(w - tx);
                    out.push((
                        [x + tx, y + ty, pw, ph],
                        uv(rx, ry, rw * pw / tw, rh * ph / th),
                    ));
                    tx += tw;
                }
                ty += th;
            }
            out
        }
    }
}

/// `p` turned by `angle` radians (clockwise on the screen) about `pivot`.
#[must_use]
pub fn turn_point(p: Vec2, angle: f32, pivot: Vec2) -> Vec2 {
    let (sin, cos) = angle.sin_cos();
    let d = p - pivot;
    pivot + Vec2::new(d.x * cos - d.y * sin, d.x * sin + d.y * cos)
}

/// The sprites for an image `size` big centred at `center`, turned by
/// `rotation`, cut and fitted by `style`.
#[must_use]
pub fn image_sprites(
    texture: &Texture,
    center: Vec2,
    size: Vec2,
    rotation: f32,
    color: [f32; 4],
    style: &ImageStyle,
) -> Vec<Sprite> {
    let (tw, th) = texture.size();
    #[allow(clippy::cast_precision_loss)]
    let image = (tw as f32, th as f32);
    let dst = [
        center.x - size.x / 2.0,
        center.y - size.y / 2.0,
        size.x,
        size.y,
    ];
    image_pieces(image, dst, style)
        .into_iter()
        .map(|([x, y, w, h], uv)| {
            let mid = turn_point(Vec2::new(x + w / 2.0, y + h / 2.0), rotation, center);
            Sprite::new(texture.clone())
                .position(mid)
                .size(Vec2::new(w, h))
                .rotation(rotation)
                .color(color)
                .uv(uv)
        })
        .collect()
}

/// Solid quads: `points` holds eight numbers a quad (four corners'
/// `x, y` in drawing order; a triangle repeats its last corner), offset by
/// `origin`. Drawn with `white`, the renderer's white texture.
#[must_use]
pub fn quad_sprites(white: &Texture, origin: Vec2, points: &[f32], color: [f32; 4]) -> Vec<Sprite> {
    points
        .chunks_exact(8)
        .filter(|q| q.iter().all(|v| v.is_finite()))
        .map(|q| {
            let corner = |i: usize| [origin.x + q[2 * i], origin.y + q[2 * i + 1], 0.5, 0.5];
            let mut s = Sprite::new(white.clone()).color(color);
            s.corners = Some([corner(0), corner(1), corner(2), corner(3)]);
            s
        })
        .collect()
}

/// The corners `[x, y, u, v]`, in drawing order, of a rectangle `size`
/// big centred at `position`, turned by `rotation`, showing `uv`.
#[must_use]
pub fn corners_of(position: Vec2, size: Vec2, rotation: f32, uv: [f32; 4]) -> [[f32; 4]; 4] {
    let half = size / 2.0;
    let local = [
        (Vec2::new(-half.x, -half.y), [uv[0], uv[1]]),
        (Vec2::new(half.x, -half.y), [uv[2], uv[1]]),
        (Vec2::new(half.x, half.y), [uv[2], uv[3]]),
        (Vec2::new(-half.x, half.y), [uv[0], uv[3]]),
    ];
    local.map(|(p, [u, v])| {
        let p = turn_point(position + p, rotation, position);
        [p.x, p.y, u, v]
    })
}

/// A sprite's four corners `[x, y, u, v]`, in drawing order.
#[must_use]
pub fn sprite_corners(s: &Sprite) -> [[f32; 4]; 4] {
    s.corners
        .unwrap_or_else(|| corners_of(s.position, s.size, s.rotation, s.uv))
}

/// Turns sprites by `angle` radians about `pivot` (clockwise on the
/// screen): a HUD item's `turn`.
pub fn turn_sprites(sprites: &mut [Sprite], angle: f32, pivot: Vec2) {
    if angle == 0.0 || !angle.is_finite() {
        return;
    }
    for s in sprites {
        if let Some(corners) = s.corners.as_mut() {
            turn_corners(corners, angle, pivot);
        } else {
            s.position = turn_point(s.position, angle, pivot);
            s.rotation += angle;
        }
    }
}

/// Turns corners by `angle` radians about `pivot`.
pub fn turn_corners(corners: &mut [[f32; 4]; 4], angle: f32, pivot: Vec2) {
    for c in corners.iter_mut() {
        let p = turn_point(Vec2::new(c[0], c[1]), angle, pivot);
        (c[0], c[1]) = (p.x, p.y);
    }
}

/// An upright rectangle (`position` its centre) and its texture window
/// trimmed to `clip` (`x, y, w, h`): `None` when nothing is left.
#[must_use]
pub fn upright_clip(
    position: Vec2,
    size: Vec2,
    uv: [f32; 4],
    clip: [f32; 4],
) -> Option<(Vec2, Vec2, [f32; 4])> {
    let [cx, cy, cw, ch] = clip;
    let (x0, y0, x1, y1) = (cx, cy, cx + cw.max(0.0), cy + ch.max(0.0));
    let (sx0, sy0) = (position.x - size.x / 2.0, position.y - size.y / 2.0);
    let (sx1, sy1) = (sx0 + size.x, sy0 + size.y);
    let (nx0, ny0, nx1, ny1) = (sx0.max(x0), sy0.max(y0), sx1.min(x1), sy1.min(y1));
    if nx1 <= nx0 || ny1 <= ny0 {
        return None;
    }
    if (nx0, ny0, nx1, ny1) == (sx0, sy0, sx1, sy1) {
        return Some((position, size, uv));
    }
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let fx = |x: f32| {
        if size.x > 0.0 {
            (x - sx0) / size.x
        } else {
            0.0
        }
    };
    let fy = |y: f32| {
        if size.y > 0.0 {
            (y - sy0) / size.y
        } else {
            0.0
        }
    };
    Some((
        Vec2::new(f32::midpoint(nx0, nx1), f32::midpoint(ny0, ny1)),
        Vec2::new(nx1 - nx0, ny1 - ny0),
        [
            lerp(uv[0], uv[2], fx(nx0)),
            lerp(uv[1], uv[3], fy(ny0)),
            lerp(uv[0], uv[2], fx(nx1)),
            lerp(uv[1], uv[3], fy(ny1)),
        ],
    ))
}

/// A convex quad (or triangle) cut to `clip` (`x, y, w, h`), its texture
/// coordinates with it: the quads that make up what's left (none when
/// it's all outside; itself when it's all inside).
#[must_use]
pub fn clip_corners(corners: &[[f32; 4]; 4], clip: [f32; 4]) -> Vec<[[f32; 4]; 4]> {
    clip_quad(corners, clip)
}

/// [`clip_corners`] for corners carrying any values after their `x, y`
/// (texture coordinates, colours), all cut alike.
#[must_use]
pub fn clip_quad<const N: usize>(corners: &[[f32; N]; 4], clip: [f32; 4]) -> Vec<[[f32; N]; 4]> {
    let [cx, cy, cw, ch] = clip;
    let (x0, y0, x1, y1) = (cx, cy, cx + cw.max(0.0), cy + ch.max(0.0));
    let inside = |c: &[f32; N]| c[0] >= x0 && c[0] <= x1 && c[1] >= y0 && c[1] <= y1;
    if corners.iter().all(inside) {
        return vec![*corners];
    }
    let mut poly: Vec<[f32; N]> = corners.to_vec();
    // Sutherland–Hodgman against each edge: (axis, bound, keep below).
    for (axis, bound, below) in [(0, x0, false), (0, x1, true), (1, y0, false), (1, y1, true)] {
        if poly.is_empty() {
            break;
        }
        let keep = |c: &[f32; N]| {
            if below {
                c[axis] <= bound
            } else {
                c[axis] >= bound
            }
        };
        let mut next = Vec::with_capacity(poly.len() + 2);
        for i in 0..poly.len() {
            let a = poly[i];
            let b = poly[(i + 1) % poly.len()];
            let (ka, kb) = (keep(&a), keep(&b));
            if ka {
                next.push(a);
            }
            if ka != kb {
                let t = (bound - a[axis]) / (b[axis] - a[axis]);
                next.push(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t));
            }
        }
        poly = next;
    }
    let mut out = Vec::new();
    if poly.len() < 3 {
        return out;
    }
    // A fan of quads from the first corner (the shape stays convex).
    let mut i = 1;
    while i + 1 < poly.len() {
        let d = if i + 2 < poly.len() {
            poly[i + 2]
        } else {
            poly[i + 1]
        };
        out.push([poly[0], poly[i], poly[i + 1], d]);
        i += 2;
    }
    out
}

/// Cuts sprites to the rectangle `clip` (`x, y, w, h`): what's outside
/// goes, what crosses the edge is trimmed (its texture with it).
#[must_use]
pub fn clip_sprites(sprites: Vec<Sprite>, clip: [f32; 4]) -> Vec<Sprite> {
    let mut out = Vec::with_capacity(sprites.len());
    for s in sprites {
        if s.corners.is_none() && s.rotation == 0.0 {
            if let Some((position, size, uv)) = upright_clip(s.position, s.size, s.uv, clip) {
                out.push(Sprite {
                    position,
                    size,
                    uv,
                    ..s
                });
            }
            continue;
        }
        if let Some(colors) = s.colors {
            // Colours are cut with the corners.
            let c = sprite_corners(&s);
            let both: [[f32; 8]; 4] = std::array::from_fn(|i| {
                std::array::from_fn(|k| if k < 4 { c[i][k] } else { colors[i][k - 4] })
            });
            for piece in clip_quad(&both, clip) {
                let mut part = Sprite {
                    texture: s.texture.clone(),
                    ..s
                };
                part.corners = Some(piece.map(|p| [p[0], p[1], p[2], p[3]]));
                part.colors = Some(piece.map(|p| [p[4], p[5], p[6], p[7]]));
                out.push(part);
            }
            continue;
        }
        let pieces = clip_corners(&sprite_corners(&s), clip);
        for corners in pieces {
            let mut piece = Sprite {
                texture: s.texture.clone(),
                ..s
            };
            piece.corners = Some(corners);
            out.push(piece);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(fit: ImageFit) -> ImageStyle {
        ImageStyle {
            fit,
            ..ImageStyle::default()
        }
    }

    #[test]
    fn fits_parse_and_name_each_other() {
        for name in ImageFit::NAMES {
            assert_eq!(ImageFit::parse(name).map(ImageFit::name), Some(name));
        }
        assert_eq!(ImageFit::parse("Nine-Slice"), Some(ImageFit::Slice));
        assert_eq!(ImageFit::parse(""), Some(ImageFit::Stretch));
        assert_eq!(ImageFit::parse("squash"), None);
    }

    #[test]
    fn contain_and_cover_keep_the_shape() {
        // A 200×100 image in a 100×100 box.
        let contain = image_pieces(
            (200.0, 100.0),
            [0.0, 0.0, 100.0, 100.0],
            &style(ImageFit::Contain),
        );
        assert_eq!(
            contain,
            vec![([0.0, 25.0, 100.0, 50.0], [0.0, 0.0, 1.0, 1.0])]
        );
        let cover = image_pieces(
            (200.0, 100.0),
            [0.0, 0.0, 100.0, 100.0],
            &style(ImageFit::Cover),
        );
        assert_eq!(
            cover,
            vec![([0.0, 0.0, 100.0, 100.0], [0.25, 0.0, 0.75, 1.0])]
        );
    }

    #[test]
    fn a_region_picks_part_of_the_image() {
        let s = ImageStyle {
            region: Some([32.0, 0.0, 32.0, 32.0]),
            ..ImageStyle::default()
        };
        let p = image_pieces((128.0, 32.0), [10.0, 10.0, 64.0, 64.0], &s);
        assert_eq!(p, vec![([10.0, 10.0, 64.0, 64.0], [0.25, 0.0, 0.5, 1.0])]);
    }

    #[test]
    fn nine_slice_keeps_the_corners() {
        let s = ImageStyle {
            fit: ImageFit::Slice,
            slice: [8.0; 4],
            pixel: 2.0,
            ..ImageStyle::default()
        };
        let p = image_pieces((32.0, 32.0), [0.0, 0.0, 200.0, 100.0], &s);
        assert_eq!(p.len(), 9);
        // Top-left corner: 8 image pixels drawn 16 big.
        assert_eq!(p[0], ([0.0, 0.0, 16.0, 16.0], [0.0, 0.0, 0.25, 0.25]));
        // The middle stretches.
        assert_eq!(p[4], ([16.0, 16.0, 168.0, 68.0], [0.25, 0.25, 0.75, 0.75]));
        // Bottom-right.
        assert_eq!(p[8], ([184.0, 84.0, 16.0, 16.0], [0.75, 0.75, 1.0, 1.0]));
        // Too small a box shrinks the borders instead of overlapping.
        let tiny = image_pieces((32.0, 32.0), [0.0, 0.0, 16.0, 16.0], &s);
        assert_eq!(tiny.len(), 4);
        assert!(tiny.iter().all(|(r, _)| (r[2] - 8.0).abs() < 1e-4));
    }

    #[test]
    fn tiles_repeat_and_trim_the_last() {
        let p = image_pieces((10.0, 10.0), [0.0, 0.0, 25.0, 10.0], &style(ImageFit::Tile));
        assert_eq!(p.len(), 3);
        assert_eq!(p[2], ([20.0, 0.0, 5.0, 10.0], [0.0, 0.0, 0.5, 1.0]));
    }

    #[test]
    fn nothing_to_draw_makes_no_pieces() {
        let s = ImageStyle::default();
        assert_eq!(
            image_pieces((10.0, 10.0), [0.0, 0.0, 0.0, 10.0], &s),
            vec![]
        );
        let off = ImageStyle {
            region: Some([20.0, 0.0, 5.0, 5.0]),
            ..s
        };
        assert_eq!(
            image_pieces((10.0, 10.0), [0.0, 0.0, 10.0, 10.0], &off),
            vec![]
        );
    }

    fn area(quads: &[[[f32; 4]; 4]]) -> f32 {
        quads
            .iter()
            .map(|c| {
                // Shoelace.
                let mut a = 0.0;
                for i in 0..4 {
                    let (p, q) = (c[i], c[(i + 1) % 4]);
                    a += p[0] * q[1] - q[0] * p[1];
                }
                a.abs() / 2.0
            })
            .sum()
    }

    #[test]
    fn clipping_trims_upright_rectangles_and_their_texture() {
        let (pos, size) = (Vec2::new(10.0, 10.0), Vec2::new(20.0, 20.0));
        let uv = [0.0, 0.0, 1.0, 1.0];
        let (p, s, u) = upright_clip(pos, size, uv, [10.0, 0.0, 100.0, 100.0]).unwrap();
        assert_eq!(
            (p, s, u),
            (
                Vec2::new(15.0, 10.0),
                Vec2::new(10.0, 20.0),
                [0.5, 0.0, 1.0, 1.0]
            )
        );
        assert_eq!(
            upright_clip(pos, size, uv, [-5.0, -5.0, 50.0, 50.0]),
            Some((pos, size, uv))
        );
        assert!(upright_clip(pos, size, uv, [50.0, 50.0, 10.0, 10.0]).is_none());
    }

    #[test]
    fn clipping_cuts_turned_quads_and_triangles() {
        let diamond = corners_of(
            Vec2::ZERO,
            Vec2::new(10.0, 10.0),
            std::f32::consts::FRAC_PI_4,
            [0.0, 0.0, 1.0, 1.0],
        );
        assert!((area(&[diamond]) - 100.0).abs() < 1e-3);
        // Half the diamond is left of x = 0.
        let out = clip_corners(&diamond, [0.0, -50.0, 100.0, 100.0]);
        assert!((area(&out) - 50.0).abs() < 1e-3, "{}", area(&out));
        // The texture is cut with it: the new corner on the edge is halfway
        // along the diamond's top-left side in uv too.
        assert!(out.iter().flatten().all(|c| c[0] >= -1e-4));
        // A triangle (0,0) (10,0) (0,10), clipped to x <= 5.
        let tri = [
            [0.0, 0.0, 0.0, 0.0],
            [10.0, 0.0, 1.0, 0.0],
            [0.0, 10.0, 0.0, 1.0],
            [0.0, 10.0, 0.0, 1.0],
        ];
        let cut = clip_corners(&tri, [-1.0, -1.0, 6.0, 20.0]);
        assert!((area(&cut) - 37.5).abs() < 1e-3, "{}", area(&cut));
        let edge = cut
            .iter()
            .flatten()
            .find(|c| (c[0] - 5.0).abs() < 1e-4 && c[1].abs() < 1e-4)
            .unwrap();
        assert!((edge[2] - 0.5).abs() < 1e-4);
        assert_eq!(
            clip_corners(&tri, [20.0, 20.0, 5.0, 5.0]),
            Vec::<[[f32; 4]; 4]>::new()
        );
        assert_eq!(clip_corners(&tri, [-1.0, -1.0, 20.0, 20.0]), vec![tri]);
    }

    #[test]
    fn turning_moves_points_about_the_pivot() {
        let p = turn_point(
            Vec2::new(10.0, 0.0),
            std::f32::consts::FRAC_PI_2,
            Vec2::ZERO,
        );
        // Clockwise on a y-down screen: right becomes down.
        assert!((p - Vec2::new(0.0, 10.0)).length() < 1e-4);
        let mut q = [[10.0, 0.0, 0.0, 0.0]; 4];
        turn_corners(&mut q, std::f32::consts::PI, Vec2::ZERO);
        assert!((q[0][0] + 10.0).abs() < 1e-4 && q[0][1].abs() < 1e-4);
        // A turned rectangle's corners match the sprite pipeline's.
        let c = corners_of(
            Vec2::new(5.0, 5.0),
            Vec2::new(4.0, 2.0),
            0.3,
            [0.0, 0.0, 1.0, 1.0],
        );
        let gpu = crate::pipeline::expand_sprite(
            Vec2::new(5.0, 5.0),
            Vec2::new(4.0, 2.0),
            0.3,
            [1.0; 4],
            [0.0, 0.0, 1.0, 1.0],
        );
        for (a, b) in c.iter().zip(gpu.iter()) {
            assert!((a[0] - b.position[0]).abs() < 1e-5 && (a[1] - b.position[1]).abs() < 1e-5);
            assert_eq!([a[2], a[3]], b.uv);
        }
    }

    #[test]
    fn sliced_pieces_cover_the_box() {
        let s = ImageStyle {
            fit: ImageFit::Slice,
            slice: [4.0; 4],
            ..ImageStyle::default()
        };
        let pieces = image_pieces((16.0, 16.0), [10.0, 10.0, 40.0, 20.0], &s);
        let total: f32 = pieces.iter().map(|(r, _)| r[2] * r[3]).sum();
        assert!((total - 800.0).abs() < 1e-3);
    }
}
