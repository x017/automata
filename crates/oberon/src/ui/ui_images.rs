//! Pictures in the UI editor's canvas: Image widgets show the real file,
//! fitted the way the game draws it (`automata_renderer::image_pieces`,
//! the same pieces the HUD renders).
//!
//! Files are decoded once and re-read when they change on disk (checked
//! twice a second); the fitted pixels are kept per widget size so a still
//! canvas costs a copy.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use automata_renderer::{image_pieces, ImageFit, ImageStyle};

use crate::canvas::Canvas;

/// How often a file's time stamp is looked at again.
const RECHECK: Duration = Duration::from_millis(500);
/// The biggest preview made (physical pixels a side).
const MAX_SIDE: u32 = 4096;
/// Fitted previews kept before the cache starts over.
const MAX_FITTED: usize = 64;

/// A decoded picture: RGBA8, straight alpha, rows top to bottom.
#[derive(Debug)]
pub struct Picture {
    /// Pixels across.
    pub width: u32,
    /// Pixels down.
    pub height: u32,
    /// `width × height × 4` bytes.
    pub rgba: Vec<u8>,
}

#[derive(Debug)]
struct File {
    stamp: Option<(SystemTime, u64)>,
    checked: Instant,
    picture: Result<Arc<Picture>, String>,
}

/// What a fitted preview was made from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct FitKey {
    path: PathBuf,
    size: (u32, u32),
    /// The style and tint, as bits (floats don't hash).
    style: Vec<u32>,
    stamp: Option<(SystemTime, u64)>,
}

/// The editor's picture cache.
#[derive(Debug, Default)]
pub struct UiImages {
    files: HashMap<PathBuf, File>,
    fitted: HashMap<FitKey, Arc<Vec<u8>>>,
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Reads and decodes a picture file.
///
/// # Errors
/// When it can't be read or isn't a picture the `image` crate knows.
pub fn decode(path: &Path) -> Result<Picture, String> {
    let img = image::open(path).map_err(|e| e.to_string())?.to_rgba8();
    let (width, height) = img.dimensions();
    Ok(Picture {
        width,
        height,
        rgba: img.into_raw(),
    })
}

/// The picture fitted into a `width × height` box (physical pixels):
/// `width × height × 4` bytes, straight alpha, tinted by `tint` (sRGB,
/// multiplied). `style.pixel` is physical pixels per image pixel.
#[must_use]
pub fn fit(pic: &Picture, width: u32, height: u32, style: &ImageStyle, tint: [f32; 4]) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let mut out = vec![0u8; w * h * 4];
    if pic.width == 0 || pic.height == 0 || pic.rgba.len() < (pic.width * pic.height * 4) as usize {
        return out;
    }
    #[allow(clippy::cast_precision_loss)]
    let (iw, ih) = (pic.width as f32, pic.height as f32);
    #[allow(clippy::cast_precision_loss)]
    let pieces = image_pieces((iw, ih), [0.0, 0.0, w as f32, h as f32], style);
    let tint = tint.map(|c| c.clamp(0.0, 1.0));
    for ([px, py, pw, ph], [u0, v0, u1, v1]) in pieces {
        // Every output pixel whose middle is inside the piece.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        let span = |from: f32, size: f32, limit: usize| {
            let a = (from - 0.5).ceil().max(0.0) as usize;
            let b = ((from + size - 0.5).ceil().max(0.0) as usize).min(limit);
            a..b
        };
        for oy in span(py, ph, h) {
            #[allow(clippy::cast_precision_loss)]
            let fy = (oy as f32 + 0.5 - py) / ph;
            let sy = ((v0 + (v1 - v0) * fy) * ih).floor();
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let sy = (sy.max(0.0) as u32).min(pic.height - 1);
            for ox in span(px, pw, w) {
                #[allow(clippy::cast_precision_loss)]
                let fx = (ox as f32 + 0.5 - px) / pw;
                let sx = ((u0 + (u1 - u0) * fx) * iw).floor();
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let sx = (sx.max(0.0) as u32).min(pic.width - 1);
                let si = ((sy * pic.width + sx) * 4) as usize;
                let di = (oy * w + ox) * 4;
                for c in 0..4 {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let v = (f32::from(pic.rgba[si + c]) * tint[c]).round() as u8;
                    out[di + c] = v;
                }
            }
        }
    }
    out
}

/// The style a UI document's Image widget asks for (its `fit`, `region`
/// and `slice`, as the script API reads them), with `pixel` physical
/// pixels per image pixel.
#[must_use]
pub fn node_style(fit: &str, region: Option<[f32; 4]>, slice: f32, pixel: f32) -> ImageStyle {
    let fit = if fit.trim().is_empty() {
        if slice > 0.0 {
            ImageFit::Slice
        } else {
            ImageFit::Stretch
        }
    } else {
        ImageFit::parse(fit).unwrap_or(ImageFit::Stretch)
    };
    ImageStyle {
        fit,
        region,
        slice: [slice.max(0.0); 4],
        pixel,
    }
}

impl UiImages {
    /// The picture at `path` (decoded once; again when the file changes).
    ///
    /// # Errors
    /// Why it can't be shown (missing, not a picture).
    pub fn picture(&mut self, path: &Path) -> Result<Arc<Picture>, String> {
        let now = Instant::now();
        if let Some(file) = self.files.get_mut(path) {
            if now.duration_since(file.checked) < RECHECK {
                return file.picture.clone();
            }
            file.checked = now;
            let st = stamp(path);
            if st == file.stamp {
                return file.picture.clone();
            }
        }
        let st = stamp(path);
        let picture = if st.is_none() {
            Err("no such file".to_string())
        } else {
            decode(path).map(Arc::new)
        };
        self.files.insert(
            path.to_path_buf(),
            File {
                stamp: st,
                checked: now,
                picture: picture.clone(),
            },
        );
        picture
    }

    /// Draws `path` fitted into the logical rectangle `(x, y, w, h)` on
    /// `canvas`, inside the canvas's clip. `ui_scale` is logical pixels
    /// per UI unit (one image pixel is one UI unit, as in the game).
    ///
    /// # Errors
    /// Why the picture can't be shown; nothing is drawn then.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        path: &Path,
        rect: (f32, f32, f32, f32),
        ui_scale: f32,
        (fit_name, region, slice): (&str, Option<[f32; 4]>, f32),
        tint: [f32; 4],
    ) -> Result<(), String> {
        let pic = self.picture(path)?;
        let s = canvas.scale();
        let (x, y, w, h) = rect;
        #[allow(clippy::cast_possible_truncation)]
        let (px, py) = ((x * s).round() as i32, (y * s).round() as i32);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (pw, ph) = (
            ((w * s).round().max(0.0) as u32).min(MAX_SIDE),
            ((h * s).round().max(0.0) as u32).min(MAX_SIDE),
        );
        if pw == 0 || ph == 0 {
            return Ok(());
        }
        let style = node_style(fit_name, region, slice, ui_scale * s);
        let mut bits: Vec<u32> = vec![
            style.fit as u32,
            style.pixel.to_bits(),
            style.slice[0].to_bits(),
        ];
        bits.extend(style.region.unwrap_or([-1.0; 4]).map(f32::to_bits));
        bits.extend(tint.map(f32::to_bits));
        let key = FitKey {
            path: path.to_path_buf(),
            size: (pw, ph),
            style: bits,
            stamp: self.files.get(path).and_then(|f| f.stamp),
        };
        if self.fitted.len() >= MAX_FITTED && !self.fitted.contains_key(&key) {
            self.fitted.clear();
        }
        let pixels = self
            .fitted
            .entry(key)
            .or_insert_with(|| Arc::new(fit(&pic, pw, ph, &style, tint)))
            .clone();
        // Only the part inside the clip (blits ignore it).
        let [cx0, cy0, cx1, cy1] =
            canvas
                .clip_px()
                .unwrap_or([i32::MIN, i32::MIN, i32::MAX, i32::MAX]);
        #[allow(clippy::cast_possible_wrap)]
        let (x0, y0, x1, y1) = (
            px.max(cx0),
            py.max(cy0),
            (px + pw as i32).min(cx1),
            (py + ph as i32).min(cy1),
        );
        if x1 <= x0 || y1 <= y0 {
            return Ok(());
        }
        #[allow(clippy::cast_sign_loss)]
        let (sub_w, sub_h) = ((x1 - x0) as u32, (y1 - y0) as u32);
        #[allow(clippy::cast_precision_loss)]
        let (lx, ly) = (x0 as f32 / s, y0 as f32 / s);
        if sub_w == pw && sub_h == ph {
            canvas.blit_rgba(lx, ly, pw, ph, &pixels);
            return Ok(());
        }
        let mut sub = Vec::with_capacity((sub_w * sub_h * 4) as usize);
        #[allow(clippy::cast_sign_loss)]
        for row in (y0 - py) as u32..(y1 - py) as u32 {
            let start = ((row * pw + (x0 - px) as u32) * 4) as usize;
            sub.extend_from_slice(&pixels[start..start + (sub_w * 4) as usize]);
        }
        canvas.blit_rgba(lx, ly, sub_w, sub_h, &sub);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 4 × 2: red, green, blue, white on top; black, black, black, clear below.
    fn sample() -> Picture {
        let mut rgba = Vec::new();
        for p in [
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
            [255, 255, 255, 255],
            [0, 0, 0, 255],
            [0, 0, 0, 255],
            [0, 0, 0, 255],
            [0, 0, 0, 0],
        ] {
            rgba.extend_from_slice(&p);
        }
        Picture {
            width: 4,
            height: 2,
            rgba,
        }
    }

    fn px(out: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        [out[i], out[i + 1], out[i + 2], out[i + 3]]
    }

    #[test]
    fn stretch_and_region_pick_the_right_pixels() {
        let pic = sample();
        let out = fit(&pic, 8, 4, &ImageStyle::default(), [1.0; 4]);
        assert_eq!(px(&out, 8, 0, 0), [255, 0, 0, 255]);
        assert_eq!(px(&out, 8, 7, 0), [255, 255, 255, 255]);
        assert_eq!(px(&out, 8, 7, 3), [0, 0, 0, 0]);
        // One cell of a sheet: the blue pixel fills the box.
        let style = node_style("", Some([2.0, 0.0, 1.0, 1.0]), 0.0, 1.0);
        let out = fit(&pic, 3, 3, &style, [1.0, 1.0, 1.0, 0.5]);
        assert!(out.chunks(4).all(|p| p == [0, 0, 255, 128]));
    }

    #[test]
    fn contain_letterboxes_and_tile_repeats() {
        let pic = sample();
        let style = node_style("contain", None, 0.0, 1.0);
        let out = fit(&pic, 4, 4, &style, [1.0; 4]);
        // 4 × 2 in a 4 × 4 box: a row of clear above and below.
        assert_eq!(px(&out, 4, 0, 0)[3], 0);
        assert_eq!(px(&out, 4, 0, 1), [255, 0, 0, 255]);
        assert_eq!(px(&out, 4, 0, 3)[3], 0);
        let style = node_style("tile", Some([0.0, 0.0, 2.0, 1.0]), 0.0, 1.0);
        let out = fit(&pic, 6, 2, &style, [1.0; 4]);
        for x in 0..6 {
            let want = if x % 2 == 0 {
                [255, 0, 0, 255]
            } else {
                [0, 255, 0, 255]
            };
            assert_eq!(px(&out, 6, x, 1), want, "tile column {x}");
        }
    }

    #[test]
    fn slices_keep_their_corners() {
        let pic = sample();
        // A 1 px border on a 4 × 2 picture, drawn 10 × 6 at 1:1.
        let style = node_style("", None, 1.0, 1.0);
        assert_eq!(style.fit, ImageFit::Slice);
        let out = fit(&pic, 10, 6, &style, [1.0; 4]);
        assert_eq!(px(&out, 10, 0, 0), [255, 0, 0, 255], "top-left corner");
        assert_eq!(px(&out, 10, 9, 0), [255, 255, 255, 255], "top-right corner");
        assert_eq!(px(&out, 10, 9, 5), [0, 0, 0, 0], "bottom-right corner");
        assert_eq!(px(&out, 10, 0, 5), [0, 0, 0, 255], "bottom-left corner");
    }

    #[test]
    fn pictures_reload_when_the_file_changes() {
        let dir = std::env::temp_dir().join(format!("oberon_ui_images_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.png");
        image::RgbaImage::from_pixel(2, 3, image::Rgba([1, 2, 3, 255]))
            .save(&path)
            .unwrap();
        let mut cache = UiImages::default();
        let a = cache.picture(&path).unwrap();
        assert_eq!((a.width, a.height), (2, 3));
        image::RgbaImage::from_pixel(5, 1, image::Rgba([9, 9, 9, 255]))
            .save(&path)
            .unwrap();
        // Within the recheck time it's the same picture…
        assert_eq!(cache.picture(&path).unwrap().width, 2);
        // …then the new one.
        cache.files.get_mut(&path).unwrap().checked -= RECHECK * 2;
        assert_eq!(cache.picture(&path).unwrap().width, 5);
        assert!(cache.picture(&dir.join("missing.png")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
