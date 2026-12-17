//! Text rendering for Oberon: glyph rasterization into the canvas pixmap.
//!
//! Uses `ab_glyph` with embedded fonts (Geist Regular / Medium for the
//! interface, Fira Code for code and logs; all SIL OFL, vendored into the
//! crate) so the editor renders text identically on any platform with no
//! system font lookup. Glyphs a face lacks fall back to Fira Code. Glyphs are rasterized as coverage and blended into the
//! pixmap; this is per-frame UI text, not a shaping engine.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ab_glyph::{Font, FontArc, FontRef, PxScale, ScaleFont};
use tiny_skia::{Color, Pixmap};

/// The code font: Fira Code Regular (SIL OFL, `assets/FiraCode-LICENSE.txt`).
const MONO_BYTES: &[u8] = include_bytes!("../assets/FiraCode-Regular.ttf");
/// The interface font: Geist Regular (SIL OFL, `assets/Geist-LICENSE.txt`).
const UI_BYTES: &[u8] = include_bytes!("../assets/Geist-Regular.ttf");
/// Headings and emphasis: Geist Medium.
const UI_MEDIUM_BYTES: &[u8] = automata_renderer::text::BUILTIN_FONT;

/// A type face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Face {
    /// Interface text (Geist Regular).
    #[default]
    Ui,
    /// Headings and emphasis (Geist Medium).
    Medium,
    /// Code, logs and other fixed-width text (Fira Code).
    Mono,
}

impl Face {
    fn index(self) -> usize {
        match self {
            Self::Ui => 0,
            Self::Medium => 1,
            Self::Mono => 2,
        }
    }
}

/// A rasterized glyph's coverage mask, positioned relative to the pen.
struct CachedGlyph {
    /// Offset of the mask's top-left from (pen x, baseline), in pixels.
    dx: i32,
    dy: i32,
    w: u32,
    h: u32,
    coverage: Vec<u8>,
}

/// How many system fonts are kept loaded at once.
const MAX_SYSTEM_FONTS: usize = 12;

/// Rasterizes and draws text into a pixmap.
///
/// Glyph coverage masks are cached per (glyph, size, subpixel offset), so a
/// screen of code costs a few memcpy-sized blends per glyph instead of an
/// outline rasterization each frame.
pub struct TextRenderer {
    /// The three embedded faces, then any extra fallbacks
    /// ([`set_fallbacks`](Self::set_fallbacks)).
    fonts: Vec<FontArc>,
    cache: HashMap<(u8, u16, u32, u8), Option<CachedGlyph>>,
    /// System font files to fall back on, tried only for characters no
    /// loaded face has ([`set_system_fonts`](Self::set_system_fonts)).
    system: Vec<PathBuf>,
    /// What each system font file became: its index in `fonts`, or `None`
    /// when it wouldn't parse.
    system_loaded: HashMap<PathBuf, Option<usize>>,
    /// The font that draws a character, once looked for (`None`: none).
    char_font: HashMap<char, Option<usize>>,
}

impl Default for TextRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl TextRenderer {
    /// Loads the embedded fonts. Panics only if a vendored font is corrupt.
    #[must_use]
    pub fn new() -> Self {
        let load = |b: &'static [u8]| {
            FontArc::new(FontRef::try_from_slice(b).expect("embedded font parses"))
        };
        Self {
            fonts: vec![load(UI_BYTES), load(UI_MEDIUM_BYTES), load(MONO_BYTES)],
            cache: HashMap::new(),
            system: Vec::new(),
            system_loaded: HashMap::new(),
            char_font: HashMap::new(),
        }
    }

    /// Extra fonts for characters the embedded ones lack, tried in order
    /// after Fira Code: the project's language fonts, so Japanese in a
    /// string table or a UI document shows in the editor too. At most 32.
    pub fn set_fallbacks(&mut self, fonts: Vec<FontArc>) {
        self.fonts.truncate(3);
        self.fonts.extend(fonts.into_iter().take(32));
        self.cache.clear();
        self.system_loaded.clear();
        self.char_font.clear();
    }

    /// Font files to read for characters no loaded face draws (usually the
    /// system's fonts, from [`system_font_paths`]). They're parsed lazily,
    /// only when a character needs one, and at most [`MAX_SYSTEM_FONTS`] are
    /// kept.
    pub fn set_system_fonts(&mut self, paths: Vec<PathBuf>) {
        self.system = paths;
        self.system_loaded.clear();
        self.char_font.clear();
    }

    /// How many extra fallback fonts are set.
    #[must_use]
    pub fn fallback_count(&self) -> usize {
        self.fonts.len() - 3
    }

    /// The face that draws `ch` in `face` (Fira Code when `face` lacks it,
    /// then the extra fallbacks and system fonts), with its glyph id.
    fn resolve(&mut self, face: Face, ch: char) -> (usize, ab_glyph::GlyphId) {
        let f = face.index();
        let id = self.fonts[f].glyph_id(ch);
        if id.0 == 0 {
            for (i, font) in self.fonts.iter().enumerate().skip(2) {
                if i == f {
                    continue;
                }
                let other = font.glyph_id(ch);
                if other.0 != 0 {
                    return (i, other);
                }
            }
            // No loaded face has it: look for a system font that does, once.
            if let Some(found) = self.char_font.get(&ch).copied() {
                return found.map_or((f, id), |i| (i, self.fonts[i].glyph_id(ch)));
            }
            let found = self.find_system_font(ch);
            self.char_font.insert(ch, found);
            return found.map_or((f, id), |i| (i, self.fonts[i].glyph_id(ch)));
        }
        (f, id)
    }

    /// The system font that draws `ch`, loading font files until one does
    /// (`None` when none does, or [`MAX_SYSTEM_FONTS`] are already loaded).
    fn find_system_font(&mut self, ch: char) -> Option<usize> {
        if self.fonts.len() >= 3 + MAX_SYSTEM_FONTS {
            return None;
        }
        // Taken out so the loop can push to `fonts` while reading the paths.
        let system = std::mem::take(&mut self.system);
        let mut found = None;
        for path in &system {
            if self.system_loaded.contains_key(path) {
                continue;
            }
            match automata_renderer::text::load_font_file(path) {
                Ok(font) if font.glyph_id(ch).0 != 0 => {
                    self.fonts.push(font);
                    found = Some(self.fonts.len() - 1);
                    self.system_loaded.insert(path.clone(), found);
                    break;
                }
                Ok(_) => {} // no glyph for this character: not kept
                Err(_) => {
                    self.system_loaded.insert(path.clone(), None);
                }
            }
        }
        self.system = system;
        found
    }

    /// Per-character layout: (font index, glyph, kerning before, advance).
    fn layout(
        &mut self,
        face: Face,
        size: f32,
        text: &str,
    ) -> Vec<(usize, ab_glyph::GlyphId, f32, f32)> {
        let px = PxScale::from(size);
        let mut out = Vec::with_capacity(text.len());
        let mut prev: Option<(usize, ab_glyph::GlyphId)> = None;
        for ch in text.chars() {
            let (f, id) = self.resolve(face, ch);
            let scaled = self.fonts[f].as_scaled(px);
            let kern = match prev {
                Some((pf, pid)) if pf == f => scaled.kern(pid, id),
                _ => 0.0,
            };
            out.push((f, id, kern, scaled.h_advance(id)));
            prev = Some((f, id));
        }
        out
    }

    /// Measures the advance width of `text` at `size` (pixels).
    #[must_use]
    pub fn measure(&mut self, face: Face, size: f32, text: &str) -> f32 {
        self.layout(face, size, text)
            .iter()
            .map(|g| g.2 + g.3)
            .sum()
    }

    /// The advance of one character cell at `size` in the code font.
    #[must_use]
    pub fn cell_width(&self, size: f32) -> f32 {
        let scaled = self.fonts[2].as_scaled(PxScale::from(size));
        scaled.h_advance(scaled.glyph_id('M'))
    }

    /// The line ascent of `face` at `size` (baseline offset from the top).
    #[must_use]
    pub fn ascent(&self, face: Face, size: f32) -> f32 {
        self.fonts[face.index()]
            .as_scaled(PxScale::from(size))
            .ascent()
    }

    fn glyph(
        &mut self,
        font: usize,
        id: ab_glyph::GlyphId,
        size: f32,
        sub: u8,
    ) -> Option<&CachedGlyph> {
        let key = (font as u8, id.0, (size * 4.0).round() as u32, sub);
        let font = &self.fonts[font];
        self.cache
            .entry(key)
            .or_insert_with(|| {
                let x = f32::from(sub) / 4.0;
                let glyph =
                    id.with_scale_and_position(PxScale::from(size), ab_glyph::point(x, 0.0));
                let outlined = font.outline_glyph(glyph)?;
                let b = outlined.px_bounds();
                let (w, h) = (b.width() as u32, b.height() as u32);
                let mut coverage = vec![0u8; (w * h) as usize];
                outlined.draw(|gx, gy, c| {
                    if gx < w && gy < h {
                        coverage[(gy * w + gx) as usize] = (c.clamp(0.0, 1.0) * 255.0) as u8;
                    }
                });
                Some(CachedGlyph {
                    dx: b.min.x as i32,
                    dy: b.min.y as i32,
                    w,
                    h,
                    coverage,
                })
            })
            .as_ref()
    }

    /// Draws `text` with its top-left at `(x, y)`, returning the width drawn.
    /// Pixels outside `clip` (physical `x0, y0, x1, y1`) are not touched.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        pixmap: &mut Pixmap,
        face: Face,
        x: f32,
        y: f32,
        size: f32,
        text: &str,
        color: Color,
        clip: Option<[i32; 4]>,
    ) -> f32 {
        if self.cache.len() > 8192 {
            self.cache.clear();
        }
        let (pw, ph) = (pixmap.width() as i32, pixmap.height() as i32);
        let [cx0, cy0, cx1, cy1] = clip.unwrap_or([0, 0, pw, ph]);
        let (cx0, cy0, cx1, cy1) = (cx0.max(0), cy0.max(0), cx1.min(pw), cy1.min(ph));
        // Every face shares the primary face's baseline so fallback glyphs
        // line up.
        let baseline = (y + self.ascent(face, size)).round() as i32;
        let mut pen_x = x;
        let rgba = [
            (color.red() * 255.0) as u32,
            (color.green() * 255.0) as u32,
            (color.blue() * 255.0) as u32,
            (color.alpha() * 255.0) as u32,
        ];
        for (font, id, kern, advance) in self.layout(face, size, text) {
            pen_x += kern;
            let base_x = pen_x.floor();
            let sub = ((pen_x - base_x) * 4.0).round().min(3.0) as u8;
            let gx0 = base_x as i32;
            if gx0 > cx1 {
                break;
            }
            if let Some(g) = self.glyph(font, id, size, sub) {
                let ox = gx0 + g.dx;
                let oy = baseline + g.dy;
                let data = pixmap.data_mut();
                for row in 0..g.h as i32 {
                    let py = oy + row;
                    if py < cy0 || py >= cy1 {
                        continue;
                    }
                    for col in 0..g.w as i32 {
                        let px = ox + col;
                        if px < cx0 || px >= cx1 {
                            continue;
                        }
                        let c = g.coverage[(row * g.w as i32 + col) as usize];
                        if c != 0 {
                            let idx = ((py * pw + px) * 4) as usize;
                            blend(&mut data[idx..idx + 4], rgba, u32::from(c));
                        }
                    }
                }
            }
            pen_x += advance;
        }
        pen_x - x
    }
}

/// The folders system fonts are installed in, by platform (only those that
/// exist, in the order they're searched).
#[must_use]
pub fn system_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if cfg!(target_os = "windows") {
        if let Some(windir) = std::env::var_os("WINDIR") {
            dirs.push(PathBuf::from(windir).join("Fonts"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(PathBuf::from(local).join("Microsoft/Windows/Fonts"));
        }
    } else if cfg!(target_os = "macos") {
        dirs.push(PathBuf::from("/System/Library/Fonts"));
        dirs.push(PathBuf::from("/Library/Fonts"));
        if let Some(home) = home_dir() {
            dirs.push(home.join("Library/Fonts"));
        }
    } else {
        dirs.push(PathBuf::from("/usr/share/fonts"));
        dirs.push(PathBuf::from("/usr/local/share/fonts"));
        if let Some(data) = std::env::var_os("XDG_DATA_HOME") {
            dirs.push(PathBuf::from(data).join("fonts"));
        } else if let Some(home) = home_dir() {
            dirs.push(home.join(".local/share/fonts"));
        }
        if let Some(home) = home_dir() {
            dirs.push(home.join(".fonts"));
        }
    }
    dirs.retain(|d| d.is_dir());
    dirs
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// Every font file in `dirs` (`.ttf`/`.otf`, found recursively), ordered so
/// broad-coverage families are tried first and icon/emoji fonts last.
#[must_use]
pub fn fonts_in(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for dir in dirs {
        collect_fonts(dir, &mut paths, 0);
    }
    paths.sort_by(|a, b| (font_rank(a), a).cmp(&(font_rank(b), b)));
    paths.dedup();
    paths
}

/// Every system font file (see [`system_font_dirs`]).
#[must_use]
pub fn system_font_paths() -> Vec<PathBuf> {
    fonts_in(&system_font_dirs())
}

fn collect_fonts(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 8 {
        return; // a symlink loop, or an absurd tree
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_fonts(&path, out, depth + 1);
        } else if is_font(&path) {
            out.push(path);
        }
    }
}

fn is_font(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "ttf" | "otf"))
}

/// How likely a file is to cover an unusual character: broad-coverage
/// families first, icon and emoji fonts last.
fn font_rank(path: &Path) -> u8 {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if name.contains("emoji")
        || name.contains("awesome")
        || name.contains("icon")
        || name.contains("symbol")
    {
        9
    } else if name.contains("dejavusans") {
        0
    } else if name.contains("noto") {
        1
    } else if name.contains("droid") {
        2
    } else if name.contains("unifont") {
        3
    } else if name.contains("liberation")
        || name.contains("freesans")
        || name.contains("arial")
        || name.contains("segoe")
        || name.contains("helvetica")
    {
        4
    } else {
        5
    }
}

/// Blends `rgba` at `coverage` (0..255) over one premultiplied pixel.
fn blend(px: &mut [u8], rgba: [u32; 4], coverage: u32) {
    let src_a = rgba[3] * coverage / 255;
    let inv = 255 - src_a.min(255);
    px[0] = ((rgba[0] * src_a) / 255 + (u32::from(px[0]) * inv) / 255) as u8;
    px[1] = ((rgba[1] * src_a) / 255 + (u32::from(px[1]) * inv) / 255) as u8;
    px[2] = ((rgba[2] * src_a) / 255 + (u32::from(px[2]) * inv) / 255) as u8;
    px[3] = (src_a + (u32::from(px[3]) * inv) / 255).min(255) as u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_files_are_found_recursively_and_others_ignored() {
        let dir = std::env::temp_dir().join(format!("automata-fonts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("A.ttf"), b"x").unwrap();
        std::fs::write(dir.join("sub/B.otf"), b"x").unwrap();
        std::fs::write(dir.join("note.txt"), b"x").unwrap();
        std::fs::write(dir.join("C.ttc"), b"x").unwrap();
        let found = fonts_in(std::slice::from_ref(&dir));
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().any(|p| p.ends_with("A.ttf")));
        assert!(found.iter().any(|p| p.ends_with("sub/B.otf")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn broad_families_come_first() {
        let noto = PathBuf::from("/f/NotoSansArabic-Regular.otf");
        let dejavu = PathBuf::from("/f/DejaVuSans.ttf");
        let icons = PathBuf::from("/f/FontAwesome.ttf");
        assert!(font_rank(&dejavu) < font_rank(&noto));
        assert!(font_rank(&noto) < font_rank(&icons));
    }

    #[test]
    fn a_character_no_face_has_is_harmless() {
        let mut t = TextRenderer::new();
        t.set_system_fonts(Vec::new());
        assert!(t.measure(Face::Ui, 12.0, "hello \u{10FFFD}") > 0.0);
    }

    #[test]
    fn a_missing_character_loads_a_system_font_on_demand() {
        let dir = std::env::temp_dir().join(format!("automata-fonts-use-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Mono.ttf"), MONO_BYTES).unwrap();
        let mono = FontArc::new(FontRef::try_from_slice(MONO_BYTES).unwrap());
        let mut t = TextRenderer::new();
        // No embedded face has the character: the mono fallback is the UI
        // face too, so only the system font can draw it.
        t.fonts[2] = FontArc::new(FontRef::try_from_slice(UI_BYTES).unwrap());
        // A character the interface face lacks and the mono face has.
        let candidates = "─│┌┐└┘├┤┬┴┼→←↑↓∀∂∃∅∇∈∉∏∑√∞≈≠≤≥⊂⊃∩∪∫";
        let ch = {
            let ui = &t.fonts[0];
            candidates
                .chars()
                .find(|&c| ui.glyph_id(c).0 == 0 && mono.glyph_id(c).0 != 0)
        };
        let Some(ch) = ch else {
            return; // no such character in these fonts: nothing to check
        };
        assert_eq!(t.fallback_count(), 0);
        t.set_system_fonts(vec![dir.join("Mono.ttf")]);
        let w = t.measure(Face::Ui, 12.0, &ch.to_string());
        assert!(w > 0.0);
        assert_eq!(t.fallback_count(), 1, "{ch:?} didn't load the system font");
        // Asked again, it's cached: nothing more is loaded.
        let _ = t.measure(Face::Ui, 12.0, &ch.to_string());
        assert_eq!(t.fallback_count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
