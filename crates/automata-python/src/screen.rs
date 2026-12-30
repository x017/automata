//! `ctx.screen`: the window's size, a simple HUD layer, and cursor lock.
//!
//! HUD calls (`image`, `rect`, `quads`, `shape`, `text`) are recorded during the update callback and
//! drawn on top of the 3D scene that frame, in screen pixels with the
//! origin at the top-left (`+y` down). Shapes are positioned by their
//! centre. Draw them every frame you want them visible, like any immediate
//! mode UI.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use automata_renderer::{
    shapes, Faces, FontId, ImageFit, ImageStyle, Renderer, Sprite, TextAlign, TextAtlas, TextStyle,
    Texture,
};
use glam::Vec2;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

/// What any HUD item can also have: a turn about a pivot and a clip.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ItemFx {
    /// Only what's inside this rectangle shows: `x, y, w, h` in pixels.
    pub clip: Option<[f32; 4]>,
    /// Turned by `[radians, pivot x, pivot y]` (clockwise on the screen).
    pub turn: Option<[f32; 3]>,
    /// Then moved through this projective map (3×3, row by row): a UI
    /// panel in the 3D world or following an entity.
    pub warp: Option<[f32; 9]>,
}

impl ItemFx {
    /// Turns then clips an item's sprites.
    pub fn apply(&self, mut sprites: Vec<Sprite>) -> Vec<Sprite> {
        if let Some([angle, px, py]) = self.turn {
            shapes::turn_sprites(&mut sprites, angle, Vec2::new(px, py));
        }
        let sprites = match self.clip {
            Some(clip) => shapes::clip_sprites(sprites, clip),
            None => sprites,
        };
        match &self.warp {
            Some(m) => automata_renderer::vector::warp_sprites(sprites, m),
            None => sprites,
        }
    }
}

/// One recorded HUD shape.
#[derive(Debug, Clone)]
pub enum HudItem {
    /// An image file, drawn centred at `center`.
    Image {
        /// The file.
        path: PathBuf,
        /// Centre in pixels.
        center: (f32, f32),
        /// Size in pixels (`None` = the image's own size).
        size: Option<(f32, f32)>,
        /// Times the image's own size when `size` is `None`.
        scale: f32,
        /// Tint.
        color: [f32; 4],
        /// Counter-clockwise rotation in radians.
        rotation: f32,
        /// How it's cut and fitted (its `pixel` is `scale`).
        style: ImageStyle,
        /// Clip and turn.
        fx: ItemFx,
    },
    /// A solid rectangle, centred at `center`.
    Rect {
        /// Centre in pixels.
        center: (f32, f32),
        /// Size in pixels.
        size: (f32, f32),
        /// Fill colour.
        color: [f32; 4],
        /// Clip and turn.
        fx: ItemFx,
    },
    /// Solid quads (lines, circles, polygons…): eight numbers a quad,
    /// relative to `origin`.
    Quads {
        /// Where the points are measured from, in pixels.
        origin: (f32, f32),
        /// Four corners' `x, y` a quad.
        points: Vec<f32>,
        /// Fill colour.
        color: [f32; 4],
        /// Clip and turn.
        fx: ItemFx,
    },
    /// A vector shape (see [`automata_assets::hud_shape`]).
    Shape {
        /// The shape.
        shape: Box<automata_assets::hud_shape::HudShape>,
        /// Clip, turn and warp.
        fx: ItemFx,
    },
    /// A string, anchored at `anchor` (see
    /// [`automata_renderer::text::layout`]).
    Text {
        /// The string (`\n` starts a new line).
        text: String,
        /// Anchor in pixels.
        anchor: (f32, f32),
        /// Size, colour, alignment and effects (its `font` is set when
        /// drawing, from `font` below).
        style: TextStyle,
        /// A `.ttf` / `.otf` file, or `None` for the built-in font.
        font: Option<PathBuf>,
        /// A font for characters `font` lacks, tried before the built-in
        /// one (the language's font).
        fallback: Option<PathBuf>,
        /// Clip and turn.
        fx: ItemFx,
    },
}

impl HudItem {
    /// The item's clip and turn.
    #[must_use]
    pub fn fx(&self) -> ItemFx {
        match self {
            Self::Image { fx, .. }
            | Self::Rect { fx, .. }
            | Self::Quads { fx, .. }
            | Self::Shape { fx, .. }
            | Self::Text { fx, .. } => *fx,
        }
    }
}

/// A `clip=` or `turn=` argument checked: finite numbers.
fn finite<const N: usize>(v: Option<[f32; N]>, what: &str) -> PyResult<Option<[f32; N]>> {
    match v {
        Some(a) if !a.iter().all(|x| x.is_finite()) => Err(PyValueError::new_err(format!(
            "{what} must be finite numbers"
        ))),
        _ => Ok(v),
    }
}

fn item_fx(
    clip: Option<[f32; 4]>,
    turn: Option<[f32; 3]>,
    warp: Option<[f32; 9]>,
) -> PyResult<ItemFx> {
    Ok(ItemFx {
        clip: finite(clip, "clip")?,
        turn: finite(turn, "turn")?,
        warp: finite(warp, "warp")?,
    })
}

/// What the screen view records during a frame.
#[derive(Debug, Default)]
pub struct ScreenFrame {
    /// HUD shapes, in draw order.
    pub items: Vec<HudItem>,
    /// A cursor-lock change requested this frame.
    pub lock: Option<bool>,
    /// A graphics quality change requested this frame.
    pub graphics: Option<automata_renderer::GraphicsQuality>,
    /// A render scale change requested this frame.
    pub render_scale: Option<f32>,
    /// PNGs of this frame asked for, written once the frame is drawn.
    pub pictures: Vec<PathBuf>,
}

/// Shared between the view and the game loop.
pub type ScreenQueue = Rc<RefCell<ScreenFrame>>;

/// The screen: size, HUD drawing and the cursor (`ctx.screen`).
#[pyclass(name = "Screen", module = "automata._core", unsendable)]
#[derive(Debug, Clone)]
pub struct PyScreen {
    size: (u32, u32),
    locked: bool,
    graphics: automata_renderer::GraphicsQuality,
    render_scale: f32,
    root: Option<PathBuf>,
    queue: ScreenQueue,
}

impl PyScreen {
    /// A view for one frame.
    pub(crate) fn new(
        size: (u32, u32),
        locked: bool,
        graphics: automata_renderer::GraphicsQuality,
        render_scale: f32,
        root: Option<PathBuf>,
        queue: ScreenQueue,
    ) -> Self {
        Self {
            size,
            locked,
            graphics,
            render_scale,
            root,
            queue,
        }
    }
}

fn color4(c: (f32, f32, f32, f32)) -> [f32; 4] {
    [c.0, c.1, c.2, c.3]
}

impl PyScreen {
    /// A path from a script, relative to the scene folder.
    fn resolve(&self, path: &str) -> PathBuf {
        let rel = Path::new(path);
        if path.starts_with(automata_renderer::BUILTIN_IMAGE_PREFIX) {
            return rel.to_path_buf();
        }
        match &self.root {
            Some(root) if rel.is_relative() => path
                .replace('\\', "/")
                .split('/')
                .fold(root.clone(), |p, part| p.join(part)),
            _ => rel.to_path_buf(),
        }
    }

    /// A script's `font=`: checked to be a font file by name.
    fn font_path(&self, font: Option<&str>) -> PyResult<Option<PathBuf>> {
        let Some(font) = font else {
            return Ok(None);
        };
        let path = self.resolve(font);
        if !automata_renderer::text::is_font_path(&path) {
            return Err(PyValueError::new_err(format!(
                "font must be a .ttf or .otf file, not {font:?}"
            )));
        }
        Ok(Some(path))
    }
}

thread_local! {
    /// Fonts `measure_text` has read, by path.
    static MEASURE_FONTS: RefCell<HashMap<PathBuf, automata_renderer::text::FontArc>> =
        RefCell::new(HashMap::new());
}

#[pymethods]
impl PyScreen {
    /// The drawable area in pixels, `(width, height)`.
    #[getter]
    fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The centre of the screen in pixels.
    #[getter]
    fn center(&self) -> (f32, f32) {
        #[allow(clippy::cast_precision_loss)]
        (self.size.0 as f32 / 2.0, self.size.1 as f32 / 2.0)
    }

    /// Whether the cursor is locked (hidden and captured for mouse-look).
    #[getter]
    fn cursor_locked(&self) -> bool {
        self.queue.borrow().lock.unwrap_or(self.locked)
    }

    /// Locks (hides and captures) the cursor, or releases it.
    #[pyo3(signature = (locked=true))]
    fn lock_cursor(&self, locked: bool) {
        self.queue.borrow_mut().lock = Some(locked);
    }

    /// Asks for a picture of this frame, saved to `path` once the frame is
    /// drawn: what a save slot keeps beside it (`SaveSlot.thumbnail`). The
    /// save layer calls this; a game does not have to. Returns whether one
    /// will be taken.
    ///
    /// The browser build says no: a picture there means reading the drawn
    /// frame back, and a readback is a wait on a callback the page's own
    /// event loop runs — inside a frame that loop never gets a turn, so the
    /// wait never ends and the page hangs instead of saving. A slot on the
    /// web keeps its values and no picture, which is what a driver with
    /// nothing to draw answers too.
    fn save_picture(&self, path: &str) -> bool {
        if cfg!(target_os = "emscripten") {
            return false;
        }
        let path = self.resolve(path);
        self.queue.borrow_mut().pictures.push(path);
        true
    }

    /// The graphics quality preset in use: `"low"`, `"medium"`, `"high"`,
    /// `"ultra"` or `"beautiful"` (reflects `set_graphics` immediately).
    #[getter]
    fn graphics(&self) -> &'static str {
        crate::game::quality_name(self.queue.borrow().graphics.unwrap_or(self.graphics))
    }

    /// Switches the graphics quality preset; it takes effect from the next
    /// frame. Accepts the names above (or an `at.GraphicsQuality`); unknown
    /// names raise `ValueError`. Headless runs record it but draw nothing.
    fn set_graphics(&self, quality: &str) -> PyResult<()> {
        let quality = crate::game::parse_quality(quality)?;
        self.queue.borrow_mut().graphics = Some(quality);
        Ok(())
    }

    /// How much of the window's pixels the 3D scene is drawn at: `0.5` to
    /// `1` (native, the default), stretched back by the last pass. Only
    /// the `beautiful` preset draws below native; the others ignore it
    /// (reflects `set_render_scale` immediately).
    #[getter]
    fn render_scale(&self) -> f32 {
        self.queue
            .borrow()
            .render_scale
            .unwrap_or(self.render_scale)
    }

    /// Draws the 3D scene at `scale` of the window and stretches it back
    /// with the last pass, which is where the frame time comes back on a
    /// GPU that can't fill the window; `0.5` to `1`, clamped. It takes
    /// effect from the next frame, and only the `beautiful` preset draws
    /// below native. Headless runs record it but draw nothing.
    fn set_render_scale(&self, scale: f32) -> PyResult<()> {
        if !scale.is_finite() {
            return Err(PyValueError::new_err("render_scale is 0.5 to 1"));
        }
        self.queue.borrow_mut().render_scale = Some(scale.clamp(0.5, 1.0));
        Ok(())
    }

    /// Draws an image file centred at `(x, y)` this frame. `size` defaults
    /// to the image's own, times `scale`; relative paths resolve against
    /// the scene folder. `region` is the part of the file to draw
    /// (`x, y, w, h` in its pixels); `fit` how it fills `size`
    /// (`"stretch"`, `"contain"`, `"cover"`, `"slice"` or `"tile"`);
    /// `slice` the nine-slice borders (left, top, right, bottom, in the
    /// image's pixels, drawn `scale` times as big). `clip` (`x, y, w, h`)
    /// hides what's outside it; `turn` (`radians, pivot x, pivot y`) turns
    /// it about a point.
    #[pyo3(signature = (path, x, y, size=None, color=(1.0, 1.0, 1.0, 1.0), rotation=0.0, scale=1.0, region=None, fit=None, slice=None, clip=None, turn=None, warp=None))]
    #[allow(clippy::too_many_arguments)]
    fn image(
        &self,
        path: &str,
        x: f32,
        y: f32,
        size: Option<(f32, f32)>,
        color: (f32, f32, f32, f32),
        rotation: f32,
        scale: f32,
        region: Option<[f32; 4]>,
        fit: Option<&str>,
        slice: Option<[f32; 4]>,
        clip: Option<[f32; 4]>,
        turn: Option<[f32; 3]>,
        warp: Option<[f32; 9]>,
    ) -> PyResult<()> {
        let fit = match fit {
            None => ImageFit::Stretch,
            Some(name) => ImageFit::parse(name).ok_or_else(|| {
                PyValueError::new_err(format!(
                    "fit must be one of {}, not {name:?}",
                    ImageFit::NAMES.join(", ")
                ))
            })?,
        };
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let style = ImageStyle {
            fit,
            region: finite(region, "region")?,
            slice: finite(slice, "slice")?.unwrap_or([0.0; 4]),
            pixel: scale,
        };
        let fx = item_fx(clip, turn, warp)?;
        let path = self.resolve(path);
        self.queue.borrow_mut().items.push(HudItem::Image {
            path,
            center: (x, y),
            size,
            scale,
            color: color4(color),
            rotation,
            style,
            fx,
        });
        Ok(())
    }

    /// Draws a solid rectangle centred at `(x, y)` this frame (`clip` and
    /// `turn` as for `image`).
    #[pyo3(signature = (x, y, width, height, color=(1.0, 1.0, 1.0, 1.0), clip=None, turn=None, warp=None))]
    #[allow(clippy::too_many_arguments)]
    fn rect(
        &self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: (f32, f32, f32, f32),
        clip: Option<[f32; 4]>,
        turn: Option<[f32; 3]>,
        warp: Option<[f32; 9]>,
    ) -> PyResult<()> {
        if !(width.is_finite() && height.is_finite()) {
            return Err(PyValueError::new_err("rect size must be finite"));
        }
        let fx = item_fx(clip, turn, warp)?;
        self.queue.borrow_mut().items.push(HudItem::Rect {
            center: (x, y),
            size: (width.max(0.0), height.max(0.0)),
            color: color4(color),
            fx,
        });
        Ok(())
    }

    /// Draws solid quads this frame: `points` holds eight numbers a quad
    /// (its four corners' `x, y` in order; a triangle repeats its last
    /// corner), measured from `(x, y)`. `ctx.hud.line`, `circle`, `arc`,
    /// `polygon` and `rounded_rect` come here (`clip` and `turn` as for
    /// `image`).
    #[pyo3(signature = (x, y, points, color=(1.0, 1.0, 1.0, 1.0), clip=None, turn=None, warp=None))]
    #[allow(clippy::too_many_arguments)]
    fn quads(
        &self,
        x: f32,
        y: f32,
        points: Vec<f32>,
        color: (f32, f32, f32, f32),
        clip: Option<[f32; 4]>,
        turn: Option<[f32; 3]>,
        warp: Option<[f32; 9]>,
    ) -> PyResult<()> {
        if points.len() % 8 != 0 {
            return Err(PyValueError::new_err(format!(
                "quads takes eight numbers a quad, not {}",
                points.len()
            )));
        }
        let fx = item_fx(clip, turn, warp)?;
        self.queue.borrow_mut().items.push(HudItem::Quads {
            origin: (x, y),
            points,
            color: color4(color),
            fx,
        });
        Ok(())
    }

    /// Draws a vector shape this frame: `spec` is its JSON (a rounded
    /// box, ellipse, path or line with a fill or gradient, border,
    /// shadow, blur and opacity; see `ctx.hud.shape`, which writes it).
    /// `clip`, `turn` and `warp` as for `image`.
    #[pyo3(signature = (spec, clip=None, turn=None, warp=None))]
    fn shape(
        &self,
        spec: &str,
        clip: Option<[f32; 4]>,
        turn: Option<[f32; 3]>,
        warp: Option<[f32; 9]>,
    ) -> PyResult<()> {
        let value = automata_assets::json::Json::parse(spec)
            .map_err(|e| PyValueError::new_err(format!("shape: not JSON: {e}")))?;
        let shape = automata_assets::hud_shape::HudShape::from_json(&value)
            .ok_or_else(|| PyValueError::new_err("shape: needs at least x and y"))?;
        let fx = item_fx(clip, turn, warp)?;
        self.queue.borrow_mut().items.push(HudItem::Shape {
            shape: Box::new(shape),
            fx,
        });
        Ok(())
    }

    /// Draws `text` this frame. `size` is the line height in pixels.
    /// `align` says where `x` sits on each line: `"left"` (its left edge),
    /// `"center"` or `"right"`. Lines (split on `\n`) are centred
    /// vertically on `y`. `shadow` and `outline` are colours, or `None`
    /// for no effect. `font` is a `.ttf` / `.otf` file relative to the
    /// scene folder (`None`: the built-in font); characters it lacks are
    /// drawn with `fallback` (another font file, such as the language's)
    /// and then the built-in font. A file that won't load is logged once
    /// and drawn with the built-in font. `clip` and `turn` as for `image`.
    #[pyo3(signature = (text, x, y, size=24.0, color=(1.0, 1.0, 1.0, 1.0), align="left", shadow=None, outline=None, font=None, fallback=None, clip=None, turn=None, warp=None))]
    #[allow(clippy::too_many_arguments)]
    fn text(
        &self,
        text: &str,
        x: f32,
        y: f32,
        size: f32,
        color: (f32, f32, f32, f32),
        align: &str,
        shadow: Option<(f32, f32, f32, f32)>,
        outline: Option<(f32, f32, f32, f32)>,
        font: Option<&str>,
        fallback: Option<&str>,
        clip: Option<[f32; 4]>,
        turn: Option<[f32; 3]>,
        warp: Option<[f32; 9]>,
    ) -> PyResult<()> {
        let fx = item_fx(clip, turn, warp)?;
        let align = TextAlign::parse(align).ok_or_else(|| {
            PyValueError::new_err(format!(
                "align must be \"left\", \"center\" or \"right\", not {align:?}"
            ))
        })?;
        if !size.is_finite() || size <= 0.0 {
            return Err(PyValueError::new_err("text size must be a positive number"));
        }
        let font = self.font_path(font)?;
        let fallback = self.font_path(fallback)?;
        self.queue.borrow_mut().items.push(HudItem::Text {
            text: text.to_string(),
            anchor: (x, y),
            style: TextStyle {
                size,
                color: color4(color),
                align,
                shadow: shadow.map(color4),
                outline: outline.map(color4),
                font: FontId::BUILTIN,
                fallback: None,
            },
            font,
            fallback,
            fx,
        });
        Ok(())
    }

    /// The `(width, height)` in pixels that `text(text, ..., size, font=font)`
    /// covers. Raises `ValueError` when the font file can't be read.
    #[pyo3(signature = (text, size=24.0, font=None))]
    fn measure_text(&self, text: &str, size: f32, font: Option<&str>) -> PyResult<(f32, f32)> {
        let Some(path) = self.font_path(font)? else {
            return Ok(automata_renderer::text::measure(text, size));
        };
        MEASURE_FONTS.with(|fonts| {
            let mut fonts = fonts.borrow_mut();
            if !fonts.contains_key(&path) {
                let loaded = automata_renderer::text::load_font_file(&path)
                    .map_err(PyValueError::new_err)?;
                fonts.insert(path.clone(), loaded);
            }
            Ok(automata_renderer::text::measure_font(
                &fonts[&path],
                text,
                size,
            ))
        })
    }

    fn __repr__(&self) -> String {
        format!("Screen(size={:?})", self.size)
    }
}

/// Image files decoded into textures, by path, and the text atlas.
#[derive(Default)]
pub struct HudTextures {
    loaded: HashMap<PathBuf, Option<Texture>>,
    text: Option<TextAtlas>,
}

impl std::fmt::Debug for HudTextures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HudTextures")
            .field("loaded", &self.loaded.len())
            .field("text", &self.text)
            .finish()
    }
}

impl HudTextures {
    fn get(&mut self, renderer: &Renderer, path: &Path) -> Option<Texture> {
        self.loaded
            .entry(path.to_path_buf())
            .or_insert_with(|| {
                if let Some(name) = path
                    .to_str()
                    .filter(|p| p.starts_with(automata_renderer::BUILTIN_IMAGE_PREFIX))
                {
                    let image = renderer.builtin_image(name);
                    if image.is_none() {
                        tracing::warn!("HUD image {name}: no such built-in image (circle, ring)");
                    }
                    return image;
                }
                let bytes = std::fs::read(path)
                    .map_err(|e| tracing::warn!("HUD image {}: {e}", path.display()))
                    .ok()?;
                renderer
                    .create_texture_from_bytes(&bytes)
                    .map_err(|e| tracing::warn!("HUD image {}: {e}", path.display()))
                    .ok()
            })
            .clone()
    }

    /// Turns recorded HUD items into sprites.
    pub fn sprites(&mut self, renderer: &Renderer, items: &[HudItem]) -> Vec<Sprite> {
        // Each text item's font, loading new font files.
        let mut fonts = Vec::new();
        for item in items {
            if let HudItem::Text { font, fallback, .. } = item {
                let atlas = self.text.get_or_insert_with(TextAtlas::new);
                fonts.push(Faces {
                    font: font.as_deref().map_or(FontId::BUILTIN, |f| atlas.font(f)),
                    fallback: fallback.as_deref().map(|f| atlas.font(f)),
                });
            }
        }
        if let Some(atlas) = &mut self.text {
            for e in atlas.take_font_errors() {
                tracing::warn!("HUD text: {e}; using the built-in font");
            }
            for c in atlas.take_missing_chars() {
                tracing::warn!(
                    "HUD text: {}",
                    automata_renderer::text::missing_glyph_message(c)
                );
            }
            let texts = items
                .iter()
                .filter_map(|item| match item {
                    HudItem::Text { text, style, .. } => Some((text.as_str(), style.size)),
                    _ => None,
                })
                .zip(fonts.iter().copied())
                .map(|((text, size), font)| (text, size, font));
            if !fonts.is_empty() {
                atlas.prepare(renderer, texts);
            }
        }
        let mut out = Vec::new();
        let mut fonts = fonts.into_iter();
        for item in items {
            match item {
                HudItem::Text {
                    text,
                    anchor,
                    style,
                    fx,
                    ..
                } => {
                    let faces = fonts.next().unwrap_or_default();
                    if let Some(atlas) = &self.text {
                        let style = TextStyle {
                            font: faces.font,
                            fallback: faces.fallback,
                            ..*style
                        };
                        let glyphs = atlas.sprites(text, anchor.0, anchor.1, &style);
                        out.extend(fx.apply(glyphs));
                    }
                }
                other => {
                    let sprites = self.shape_sprites(renderer, other);
                    out.extend(other.fx().apply(sprites));
                }
            }
        }
        out
    }

    /// The sprites for an image, rectangle or quads (before their clip
    /// and turn).
    fn shape_sprites(&mut self, renderer: &Renderer, item: &HudItem) -> Vec<Sprite> {
        match item {
            HudItem::Image {
                path,
                center,
                size,
                scale,
                color,
                rotation,
                style,
                ..
            } => {
                let Some(texture) = self.get(renderer, path) else {
                    return Vec::new();
                };
                let size = size.map_or_else(
                    || {
                        // Its own size (or its region's), times the HUD's
                        // scale (1 = as is).
                        let (w, h) = texture.size();
                        #[allow(clippy::cast_precision_loss)]
                        let own = style.region.map_or((w as f32, h as f32), |r| (r[2], r[3]));
                        Vec2::new(own.0, own.1) * *scale
                    },
                    |(w, h)| Vec2::new(w, h),
                );
                let center = Vec2::new(center.0, center.1);
                if style.is_plain() {
                    return vec![Sprite::new(texture)
                        .position(center)
                        .size(size)
                        .color(*color)
                        .rotation(*rotation)];
                }
                shapes::image_sprites(&texture, center, size, *rotation, *color, style)
            }
            HudItem::Rect {
                center,
                size,
                color,
                ..
            } => vec![Sprite::new(renderer.white_texture())
                .position(Vec2::new(center.0, center.1))
                .size(Vec2::new(size.0, size.1))
                .color(*color)],
            HudItem::Quads {
                origin,
                points,
                color,
                ..
            } => shapes::quad_sprites(
                &renderer.white_texture(),
                Vec2::new(origin.0, origin.1),
                points,
                *color,
            ),
            HudItem::Shape { shape, .. } => automata_renderer::vector::mesh_sprites(
                &renderer.white_texture(),
                &shape.triangles(),
            ),
            HudItem::Text { .. } => Vec::new(),
        }
    }
}
