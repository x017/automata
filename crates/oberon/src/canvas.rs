//! The 2D drawing surface Oberon renders the editor UI into.
//!
//! A thin immediate-mode wrapper over a [`tiny_skia::Pixmap`]: filled and
//! stroked rects, lines, circles, polygons, text (via `ab_glyph`), and
//! blitting RGBA images (the viewport's engine frames).
//!
//! All coordinates are **logical** pixels. The canvas carries a DPI scale
//! factor (the window's `scale_factor`) and maps logical coordinates to the
//! physical pixmap, so the editor is crisp and correctly sized on `HiDPI`
//! displays.

#![forbid(unsafe_code)]

use tiny_skia::{
    Color, FillRule, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform,
};

pub use crate::text::Face;
use crate::text::TextRenderer;

/// A 2D canvas Oberon draws the editor into each frame.
pub struct Canvas {
    /// The pixel buffer, RGBA premultiplied, row-major (physical pixels).
    pub pixmap: Pixmap,
    text: TextRenderer,
    /// Logical → physical scale (the window's DPI scale factor).
    scale: f32,
    /// Scratch buffer for premultiplying blitted images (reused per frame).
    blit_scratch: Vec<u8>,
    /// Physical clip rectangle `x0, y0, x1, y1` for text and rectangles.
    clip: Option<[i32; 4]>,
    /// The face `text` / `measure_text` use.
    face: Face,
}

impl Canvas {
    /// Creates a canvas of `width`×`height` **physical** pixels at scale 1.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            pixmap: Pixmap::new(width.max(1), height.max(1)).expect("pixmap allocation"),
            text: TextRenderer::new(),
            scale: 1.0,
            blit_scratch: Vec::new(),
            clip: None,
            face: Face::Ui,
        }
    }

    /// Extra fonts for characters the interface fonts lack (see
    /// [`TextRenderer::set_fallbacks`]).
    pub fn set_fallback_fonts(&mut self, fonts: Vec<ab_glyph::FontArc>) {
        self.text.set_fallbacks(fonts);
    }

    /// How many extra fallback fonts are set.
    #[must_use]
    pub fn fallback_font_count(&self) -> usize {
        self.text.fallback_count()
    }

    /// Reads the system's fonts for characters the embedded fonts lack
    /// (other scripts: Persian, Japanese, …). Fonts are loaded lazily, only
    /// when a character needs one.
    pub fn use_system_fonts(&mut self) {
        self.text.set_system_fonts(crate::text::system_font_paths());
    }

    /// Sets the face for following text calls; returns the previous one.
    pub fn set_face(&mut self, face: Face) -> Face {
        std::mem::replace(&mut self.face, face)
    }

    /// Draws text in `face` (restoring the current face afterwards).
    pub fn text_in(
        &mut self,
        face: Face,
        x: f32,
        y: f32,
        size: f32,
        text: &str,
        color: Color,
    ) -> f32 {
        let prev = self.set_face(face);
        let w = self.text(x, y, size, text, color);
        self.face = prev;
        w
    }

    /// Measures text in `face`.
    pub fn measure_in(&mut self, face: Face, size: f32, text: &str) -> f32 {
        let prev = self.set_face(face);
        let w = self.measure_text(size, text);
        self.face = prev;
        w
    }

    /// The canvas size in physical pixels.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.pixmap.width(), self.pixmap.height())
    }

    /// The canvas size in logical pixels.
    #[must_use]
    pub fn logical_size(&self) -> (f32, f32) {
        (
            self.pixmap.width() as f32 / self.scale,
            self.pixmap.height() as f32 / self.scale,
        )
    }

    /// The logical → physical scale factor.
    #[must_use]
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Sets the logical → physical scale factor (clamped to a sane range).
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = if scale.is_finite() {
            scale.clamp(0.5, 4.0)
        } else {
            1.0
        };
    }

    /// Resizes the pixel buffer (contents are not preserved).
    pub fn resize(&mut self, width: u32, height: u32) {
        self.pixmap = Pixmap::new(width.max(1), height.max(1)).expect("pixmap allocation");
    }

    fn transform(&self) -> Transform {
        Transform::from_scale(self.scale, self.scale)
    }

    /// Restricts text and rectangle drawing to a logical rectangle (`None`
    /// lifts the restriction). Returns the previous clip so callers can
    /// restore it.
    pub fn set_clip(&mut self, clip: Option<(f32, f32, f32, f32)>) -> Option<[i32; 4]> {
        let s = self.scale;
        let prev = self.clip;
        self.clip = clip.map(|(x, y, w, h)| {
            [
                (x * s).floor() as i32,
                (y * s).floor() as i32,
                ((x + w) * s).ceil() as i32,
                ((y + h) * s).ceil() as i32,
            ]
        });
        prev
    }

    /// The clip in physical pixels (`x0, y0, x1, y1`), if any: blits
    /// ([`Canvas::blit_rgba`]) don't apply it, so their callers do.
    #[must_use]
    pub fn clip_px(&self) -> Option<[i32; 4]> {
        self.clip
    }

    /// Restores a clip returned by [`Canvas::set_clip`].
    pub fn restore_clip(&mut self, clip: Option<[i32; 4]>) {
        self.clip = clip;
    }

    /// The width of one character cell at `size` (logical; monospaced font).
    pub fn cell_width(&mut self, size: f32) -> f32 {
        let s = self.scale;
        self.text.cell_width(size * s) / s
    }

    /// Clears the whole canvas to `color`.
    pub fn clear(&mut self, color: Color) {
        self.pixmap.fill(color);
    }

    /// Fills a rectangle.
    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        let (mut x, mut y, mut w, mut h) = (x, y, w, h);
        if let Some([x0, y0, x1, y1]) = self.clip {
            let s = self.scale;
            let (cx0, cy0, cx1, cy1) = (x0 as f32 / s, y0 as f32 / s, x1 as f32 / s, y1 as f32 / s);
            let (nx0, ny0) = (x.max(cx0), y.max(cy0));
            let (nx1, ny1) = ((x + w).min(cx1), (y + h).min(cy1));
            if nx1 <= nx0 || ny1 <= ny0 {
                return;
            }
            (x, y, w, h) = (nx0, ny0, nx1 - nx0, ny1 - ny0);
        }
        let Some(rect) = Rect::from_xywh(x, y, w, h) else {
            return;
        };
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = false;
        let transform = self.transform();
        self.pixmap.fill_rect(rect, &paint, transform, None);
    }

    /// Strokes a rectangle outline.
    pub fn stroke_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color, width: f32) {
        let Some(rect) = Rect::from_xywh(x, y, w, h) else {
            return;
        };
        let mut pb = PathBuilder::new();
        pb.push_rect(rect);
        let Some(path) = pb.finish() else { return };
        self.stroke_path(&path, color, width);
    }

    /// Fills a rounded rectangle.
    pub fn fill_rounded(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: Color) {
        let Some(rect) = Rect::from_xywh(x, y, w, h) else {
            return;
        };
        let Some(path) = rounded_rect_path(rect, radius) else {
            return;
        };
        self.fill_path(&path, color);
    }

    /// Strokes a rounded rectangle outline.
    pub fn stroke_rounded(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: Color,
        width: f32,
    ) {
        let Some(rect) = Rect::from_xywh(x, y, w, h) else {
            return;
        };
        let Some(path) = rounded_rect_path(rect, radius) else {
            return;
        };
        self.stroke_path(&path, color, width);
    }

    /// Draws a straight line from `(x0, y0)` to `(x1, y1)`.
    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, color: Color, width: f32) {
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        let Some(path) = pb.finish() else { return };
        self.stroke_path(&path, color, width);
    }

    /// Draws an open polyline through `points`.
    pub fn polyline(&mut self, points: &[(f32, f32)], color: Color, width: f32) {
        if points.len() < 2 {
            return;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(points[0].0, points[0].1);
        for p in &points[1..] {
            pb.line_to(p.0, p.1);
        }
        let Some(path) = pb.finish() else { return };
        self.stroke_path(&path, color, width);
    }

    /// Fills a closed polygon through `points`.
    pub fn fill_polygon(&mut self, points: &[(f32, f32)], color: Color) {
        if points.len() < 3 {
            return;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(points[0].0, points[0].1);
        for p in &points[1..] {
            pb.line_to(p.0, p.1);
        }
        pb.close();
        let Some(path) = pb.finish() else { return };
        self.fill_path(&path, color);
    }

    /// Fills triangles with a colour per corner (sRGB RGBA, blended
    /// across each triangle): the UI editor draws styled widgets and
    /// shapes with the same triangles the game does
    /// ([`automata_renderer::vector`]). Respects the clip.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::many_single_char_names
    )]
    pub fn fill_triangles(&mut self, tris: &[automata_renderer::vector::ColorTri]) {
        let s = self.scale;
        let (pw, ph) = (self.pixmap.width() as i32, self.pixmap.height() as i32);
        let [cx0, cy0, cx1, cy1] = self.clip.unwrap_or([0, 0, pw, ph]);
        let (cx0, cy0, cx1, cy1) = (cx0.max(0), cy0.max(0), cx1.min(pw), cy1.min(ph));
        if cx1 <= cx0 || cy1 <= cy0 {
            return;
        }
        let width = pw as usize;
        let data = self.pixmap.data_mut();
        let edge = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| {
            (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
        };
        for t in tris {
            let mut p = [0; 3].map(|_| (0.0_f32, 0.0_f32));
            let mut c = [[0.0_f32; 4]; 3];
            for i in 0..3 {
                p[i] = (t[i].pos[0] * s, t[i].pos[1] * s);
                c[i] = t[i].color;
            }
            if !p.iter().all(|q| q.0.is_finite() && q.1.is_finite()) {
                continue;
            }
            let mut area = edge(p[0], p[1], p[2]);
            if area.abs() < 1e-6 {
                continue;
            }
            if area < 0.0 {
                p.swap(1, 2);
                c.swap(1, 2);
                area = -area;
            }
            let x0 = (p.iter().map(|q| q.0).fold(f32::MAX, f32::min).floor() as i32).max(cx0);
            let x1 = (p.iter().map(|q| q.0).fold(f32::MIN, f32::max).ceil() as i32).min(cx1);
            let y0 = (p.iter().map(|q| q.1).fold(f32::MAX, f32::min).floor() as i32).max(cy0);
            let y1 = (p.iter().map(|q| q.1).fold(f32::MIN, f32::max).ceil() as i32).min(cy1);
            // A pixel on a shared edge belongs to one triangle only.
            let owns = |a: (f32, f32), b: (f32, f32)| {
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                dy < 0.0 || (dy == 0.0 && dx > 0.0)
            };
            let tl = [owns(p[1], p[2]), owns(p[2], p[0]), owns(p[0], p[1])];
            for y in y0..y1 {
                let py = y as f32 + 0.5;
                for x in x0..x1 {
                    let q = (x as f32 + 0.5, py);
                    let w = [
                        edge(p[1], p[2], q),
                        edge(p[2], p[0], q),
                        edge(p[0], p[1], q),
                    ];
                    if !(0..3).all(|i| w[i] > 0.0 || (w[i] == 0.0 && tl[i])) {
                        continue;
                    }
                    let col: [f32; 4] = std::array::from_fn(|k| {
                        (w[0] * c[0][k] + w[1] * c[1][k] + w[2] * c[2][k]) / area
                    });
                    let a = col[3].clamp(0.0, 1.0);
                    if a <= 0.0 {
                        continue;
                    }
                    let i = (y as usize * width + x as usize) * 4;
                    let keep = 1.0 - a;
                    for k in 0..3 {
                        let src = col[k].clamp(0.0, 1.0) * a * 255.0;
                        let dst = f32::from(data[i + k]);
                        data[i + k] = (src + dst * keep).round().clamp(0.0, 255.0) as u8;
                    }
                    let dst = f32::from(data[i + 3]);
                    data[i + 3] = (a * 255.0 + dst * keep).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    /// Draws `src` (premultiplied RGBA, like a canvas's own pixmap) with
    /// its corners on `quad` (logical pixels: top-left, top-right,
    /// bottom-right, bottom-left) in perspective: a UI panel standing in
    /// the 3D scene view. Every covered pixel is looked up through the
    /// inverse map and sampled bilinearly. Respects the clip.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    pub fn draw_warped(&mut self, src: &Pixmap, quad: [(f32, f32); 4]) {
        let s = self.scale;
        let (sw, sh) = (src.width() as f32, src.height() as f32);
        let to = quad.map(|(x, y)| [x * s, y * s]);
        if !to.iter().flatten().all(|v| v.is_finite()) {
            return;
        }
        let Some(m) = automata_renderer::vector::warp_from_rect([0.0, 0.0, sw, sh], to) else {
            return;
        };
        let Some(inv) = invert3(&m) else {
            return;
        };
        let (pw, ph) = (self.pixmap.width() as i32, self.pixmap.height() as i32);
        let [cx0, cy0, cx1, cy1] = self.clip.unwrap_or([0, 0, pw, ph]);
        let xs = to.map(|p| p[0]);
        let ys = to.map(|p| p[1]);
        let x0 = (xs.iter().copied().fold(f32::MAX, f32::min).floor() as i32).max(cx0.max(0));
        let x1 = (xs.iter().copied().fold(f32::MIN, f32::max).ceil() as i32).min(cx1.min(pw));
        let y0 = (ys.iter().copied().fold(f32::MAX, f32::min).floor() as i32).max(cy0.max(0));
        let y1 = (ys.iter().copied().fold(f32::MIN, f32::max).ceil() as i32).min(cy1.min(ph));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let (iw, ih) = (src.width() as usize, src.height() as usize);
        let from = src.data();
        let texel = |x: usize, y: usize| {
            let i = (y * iw + x) * 4;
            [
                f32::from(from[i]),
                f32::from(from[i + 1]),
                f32::from(from[i + 2]),
                f32::from(from[i + 3]),
            ]
        };
        let width = pw as usize;
        let data = self.pixmap.data_mut();
        for y in y0..y1 {
            let qy = y as f32 + 0.5;
            for x in x0..x1 {
                let qx = x as f32 + 0.5;
                let w = inv[6] * qx + inv[7] * qy + inv[8];
                if w.abs() < 1e-9 {
                    continue;
                }
                let u = (inv[0] * qx + inv[1] * qy + inv[2]) / w;
                let v = (inv[3] * qx + inv[4] * qy + inv[5]) / w;
                if !(0.0..sw).contains(&u) || !(0.0..sh).contains(&v) {
                    continue;
                }
                // Bilinear between the four nearest texel centres.
                let (fu, fv) = ((u - 0.5).max(0.0), (v - 0.5).max(0.0));
                let (ux, vy) = (fu as usize, fv as usize);
                let (ux1, vy1) = ((ux + 1).min(iw - 1), (vy + 1).min(ih - 1));
                let (tx, ty) = (fu - ux as f32, fv - vy as f32);
                let (a, b, c, d) = (
                    texel(ux, vy),
                    texel(ux1, vy),
                    texel(ux, vy1),
                    texel(ux1, vy1),
                );
                let px: [f32; 4] = std::array::from_fn(|k| {
                    let top = a[k] + (b[k] - a[k]) * tx;
                    let bottom = c[k] + (d[k] - c[k]) * tx;
                    top + (bottom - top) * ty
                });
                if px[3] <= 0.5 {
                    continue;
                }
                let keep = 1.0 - px[3] / 255.0;
                let i = (y as usize * width + x as usize) * 4;
                for k in 0..4 {
                    let dst = f32::from(data[i + k]);
                    data[i + k] = (px[k] + dst * keep).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    /// Fills a circle.
    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, color: Color) {
        let Some(path) = PathBuilder::from_circle(cx, cy, r.max(0.1)) else {
            return;
        };
        self.fill_path(&path, color);
    }

    /// Strokes a circle outline.
    pub fn stroke_circle(&mut self, cx: f32, cy: f32, r: f32, color: Color, width: f32) {
        let Some(path) = PathBuilder::from_circle(cx, cy, r.max(0.1)) else {
            return;
        };
        self.stroke_path(&path, color, width);
    }

    /// Whether a path (logical units, `pad` = stroke allowance) lies wholly
    /// outside the clip; such paths are skipped. Paths straddling the clip
    /// edge still draw in full.
    fn clipped_out(&self, path: &tiny_skia::Path, pad: f32) -> bool {
        let Some([x0, y0, x1, y1]) = self.clip else {
            return false;
        };
        let s = self.scale;
        let b = path.bounds();
        b.right() + pad < x0 as f32 / s
            || b.left() - pad > x1 as f32 / s
            || b.bottom() + pad < y0 as f32 / s
            || b.top() - pad > y1 as f32 / s
    }

    fn fill_path(&mut self, path: &tiny_skia::Path, color: Color) {
        if self.clipped_out(path, 0.0) {
            return;
        }
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        let transform = self.transform();
        self.pixmap
            .fill_path(path, &paint, FillRule::Winding, transform, None);
    }

    fn stroke_path(&mut self, path: &tiny_skia::Path, color: Color, width: f32) {
        if self.clipped_out(path, width) {
            return;
        }
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        let stroke = Stroke {
            width,
            ..Stroke::default()
        };
        let transform = self.transform();
        self.pixmap
            .stroke_path(path, &paint, &stroke, transform, None);
    }

    /// Draws text at `(x, y)` (top-left), returning the advance width.
    pub fn text(&mut self, x: f32, y: f32, size: f32, text: &str, color: Color) -> f32 {
        let s = self.scale;
        self.text.draw(
            &mut self.pixmap,
            self.face,
            x * s,
            y * s,
            size * s,
            text,
            color,
            self.clip,
        ) / s
    }

    /// Draws text truncated with an ellipsis so it fits in `max_w`.
    pub fn text_clipped(
        &mut self,
        x: f32,
        y: f32,
        size: f32,
        text: &str,
        color: Color,
        max_w: f32,
    ) -> f32 {
        if self.measure_text(size, text) <= max_w {
            return self.text(x, y, size, text, color);
        }
        let ellipsis = "…";
        let budget = max_w - self.measure_text(size, ellipsis);
        // The longest character prefix that fits, by binary search: one
        // measure per probe instead of one per character.
        let mut lo = 0;
        let mut hi = text.chars().count();
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let end = text.char_indices().nth(mid).map_or(text.len(), |(i, _)| i);
            if self.measure_text(size, &text[..end]) <= budget {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let end = text.char_indices().nth(lo).map_or(text.len(), |(i, _)| i);
        let fitted = format!("{}…", &text[..end]);
        self.text(x, y, size, &fitted, color)
    }

    /// Measures text width at `size` (logical pixels) without drawing.
    pub fn measure_text(&mut self, size: f32, text: &str) -> f32 {
        let s = self.scale;
        self.text.measure(self.face, size * s, text) / s
    }

    /// Blits an RGBA8 image (row-major, straight alpha) with its top-left
    /// corner at logical `(x, y)`. The image is copied 1:1 in **physical**
    /// pixels (the viewport is rendered at physical resolution).
    pub fn blit_rgba(&mut self, x: f32, y: f32, width: u32, height: u32, rgba: &[u8]) {
        let len = (width * height * 4) as usize;
        if width == 0 || height == 0 || rgba.len() < len {
            return;
        }
        let (px, py) = (
            (x * self.scale).round() as i32,
            (y * self.scale).round() as i32,
        );
        // Opaque images (rendered views, most thumbnails) replace what's
        // under them: copy rows instead of blending pixel by pixel.
        if rgba[..len].chunks_exact(4).all(|p| p[3] == 255) {
            self.write_rect(px, py, width, height, Some(&rgba[..len]));
            return;
        }
        // tiny-skia pixmaps are premultiplied; premultiply into a reused
        // scratch buffer (opaque pixels pass through unchanged).
        let mut premul = std::mem::take(&mut self.blit_scratch);
        premul.clear();
        premul.extend_from_slice(&rgba[..len]);
        for px in premul.chunks_exact_mut(4) {
            let a = u32::from(px[3]);
            if a != 255 {
                px[0] = ((u32::from(px[0]) * a + 127) / 255) as u8;
                px[1] = ((u32::from(px[1]) * a + 127) / 255) as u8;
                px[2] = ((u32::from(px[2]) * a + 127) / 255) as u8;
            }
        }
        let Some(size) = tiny_skia::IntSize::from_wh(width, height) else {
            self.blit_scratch = premul;
            return;
        };
        let Some(src) = Pixmap::from_vec(premul, size) else {
            return;
        };
        let paint = PixmapPaint::default();
        self.pixmap
            .draw_pixmap(px, py, src.as_ref(), &paint, Transform::identity(), None);
        // Recover the allocation for the next frame.
        self.blit_scratch = src.take();
    }

    /// Makes a rectangle fully transparent, `width`×`height` **physical**
    /// pixels with its top-left corner at logical `(x, y)` (where a
    /// GPU-composited view shows through). Returns that corner in physical
    /// pixels.
    pub fn clear_physical(&mut self, x: f32, y: f32, width: u32, height: u32) -> (i32, i32) {
        let (px, py) = (
            (x * self.scale).round() as i32,
            (y * self.scale).round() as i32,
        );
        self.write_rect(px, py, width, height, None);
        (px, py)
    }

    /// Overwrites a physical-pixel rectangle (clipped to the canvas) with
    /// rows of `src` (`width`×`height` RGBA8, opaque), or zeros.
    fn write_rect(&mut self, px: i32, py: i32, width: u32, height: u32, src: Option<&[u8]>) {
        let (cw, ch) = (
            i64::from(self.pixmap.width()),
            i64::from(self.pixmap.height()),
        );
        let (px, py) = (i64::from(px), i64::from(py));
        let x0 = px.max(0);
        let x1 = (px + i64::from(width)).min(cw);
        let y0 = py.max(0);
        let y1 = (py + i64::from(height)).min(ch);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let idx = |v: i64| v as usize;
        let stride = idx(cw) * 4;
        let data = self.pixmap.data_mut();
        for y in y0..y1 {
            let row = idx(y) * stride;
            let dst = &mut data[row + idx(x0) * 4..row + idx(x1) * 4];
            match src {
                Some(src) => {
                    let start = (idx(y - py) * width as usize + idx(x0 - px)) * 4;
                    dst.copy_from_slice(&src[start..start + dst.len()]);
                }
                None => dst.fill(0),
            }
        }
    }

    /// The raw premultiplied RGBA pixels (for the window upload).
    #[must_use]
    pub fn pixels(&self) -> &[u8] {
        self.pixmap.data()
    }
}

/// Builds a rounded-rectangle path for `rect` with corner `radius`.
/// The inverse of a 3×3 matrix (row by row), or None when it's singular.
fn invert3(m: &[f32; 9]) -> Option<[f32; 9]> {
    let [a, b, c, d, e, f, g, h, i] = m.map(f64::from);
    let co = [
        e * i - f * h,
        c * h - b * i,
        b * f - c * e,
        f * g - d * i,
        a * i - c * g,
        c * d - a * f,
        d * h - e * g,
        b * g - a * h,
        a * e - b * d,
    ];
    let det = a * co[0] + b * co[3] + c * co[6];
    if det.abs() < 1e-12 || !det.is_finite() {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    Some(co.map(|v| (v / det) as f32))
}

fn rounded_rect_path(rect: Rect, radius: f32) -> Option<tiny_skia::Path> {
    let r = radius
        .min(rect.width() / 2.0)
        .min(rect.height() / 2.0)
        .max(0.0);
    let (x0, y0, x1, y1) = (rect.x(), rect.y(), rect.right(), rect.bottom());
    let mut pb = PathBuilder::new();
    pb.move_to(x0 + r, y0);
    pb.line_to(x1 - r, y0);
    pb.quad_to(x1, y0, x1, y0 + r);
    pb.line_to(x1, y1 - r);
    pb.quad_to(x1, y1, x1 - r, y1);
    pb.line_to(x0 + r, y1);
    pb.quad_to(x0, y1, x0, y1 - r);
    pb.line_to(x0, y0 + r);
    pb.quad_to(x0, y0, x0 + r, y0);
    pb.close();
    pb.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_size_follows_scale() {
        let mut c = Canvas::new(200, 100);
        c.set_scale(2.0);
        assert_eq!(c.logical_size(), (100.0, 50.0));
    }

    #[test]
    fn scaled_fill_covers_physical_pixels() {
        let mut c = Canvas::new(40, 40);
        c.set_scale(2.0);
        c.clear(Color::BLACK);
        c.fill_rect(0.0, 0.0, 10.0, 10.0, Color::WHITE);
        // Logical (5,5) → physical (10,10): inside the white square.
        let px = c.pixmap.pixel(10, 10).unwrap();
        assert_eq!(px.red(), 255);
        // Physical (30,30) is outside it.
        assert_eq!(c.pixmap.pixel(30, 30).unwrap().red(), 0);
    }

    #[test]
    fn clipped_text_fits_its_width() {
        let mut c = Canvas::new(400, 40);
        let long = "a fairly long label that will not fit";
        let max = c.measure_text(14.0, long) / 2.0;
        let drawn = c.text_clipped(0.0, 0.0, 14.0, long, Color::WHITE, max);
        assert!(drawn <= max + 0.01, "{drawn} is wider than {max}");
        assert!(drawn > 0.0, "nothing was drawn");
        // Text that fits is drawn whole.
        let short = c.measure_text(14.0, "ok");
        let drawn = c.text_clipped(0.0, 0.0, 14.0, "ok", Color::WHITE, 100.0);
        assert!((drawn - short).abs() < 1e-3);
    }

    #[test]
    fn opaque_blits_copy_and_clears_punch_holes() {
        let mut c = Canvas::new(8, 8);
        c.set_scale(2.0);
        // An opaque 4x4 image at logical (1, 1) = physical (2, 2), with a
        // part hanging off nothing; plus clipping at the far edge.
        let img: Vec<u8> = (0..16).flat_map(|i| [i as u8, 7, 9, 255]).collect();
        c.blit_rgba(1.0, 1.0, 4, 4, &img);
        let px = |c: &Canvas, x: usize, y: usize| {
            let i = (y * 8 + x) * 4;
            c.pixels()[i..i + 4].to_vec()
        };
        assert_eq!(px(&c, 2, 2), [0, 7, 9, 255]);
        assert_eq!(px(&c, 5, 5), [15, 7, 9, 255]);
        assert_eq!(px(&c, 1, 1)[3], 0, "untouched");
        c.blit_rgba(3.0, 3.0, 4, 4, &img); // physical (6, 6): clipped
        assert_eq!(px(&c, 7, 7), [5, 7, 9, 255]);
        assert_eq!(c.clear_physical(1.0, 1.0, 2, 2), (2, 2));
        assert_eq!(px(&c, 3, 3), [0, 0, 0, 0]);
        assert_eq!(px(&c, 4, 4), [10, 7, 9, 255]);
    }

    #[test]
    fn blit_reuses_its_scratch_buffer() {
        let mut c = Canvas::new(8, 8);
        // Translucent, so the premultiplying path runs.
        let img = vec![200u8; 4 * 4 * 4];
        c.blit_rgba(0.0, 0.0, 4, 4, &img);
        c.blit_rgba(0.0, 0.0, 4, 4, &img);
        assert!(c.blit_scratch.capacity() >= img.len());
    }
}
