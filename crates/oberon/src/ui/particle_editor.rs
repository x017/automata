//! The Particle editor: `.particles` effect files open here instead of as
//! text.
//!
//! The left side is a live preview that loops (the engine's own
//! simulation in a world of its own, see [`crate::particle_preview`]) over
//! a gallery of the built-in presets; the right side edits every setting,
//! with curve editors for size, opacity and speed over a particle's life,
//! a gradient editor for its colour, and the sub-emitters. A debug overlay
//! outlines the emitter's shape, the box its particles fill and its floor,
//! and counts what's alive. Like the material editor, every edit rewrites
//! the tab's text (so Ctrl+Z, Ctrl+S and "Edit as Text" all work on the
//! real file).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use automata_scene::{
    EmitterShape, ParticleCollision, ParticleEmitter, ParticleField, ParticleSimulation,
    ParticleSprite, SubEmitter, SubEmitterEvent, MAX_CURVE_KEYS, MAX_SUB_EMITTERS,
};

use super::ui_editor::{hex, num, rgba, LABEL_W, ROW_H, STATUS_H, TOOLBAR_H};
use super::{color, layout, ButtonStyle, CursorHint, EditTarget, LogLevel, Rect, Ui};
use crate::canvas::Canvas;
use crate::code::{Key, Mods};
use crate::particle_preview::{overlay_lines, OverlayKind, PreviewDot, PreviewStats};

/// Where new particle effects go, under the project folder.
pub const EFFECTS_DIR: &str = "effects";

/// Whether `path` is a particle effect file (`.particles`).
#[must_use]
pub fn is_particles_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(automata_scene::EFFECT_EXTENSION))
}

/// Writes a new particle effect file (folders made as needed): the Fire
/// preset, to start from.
///
/// # Errors
/// The I/O error, as text.
pub fn create_effect(path: &Path) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let fire = ParticleEmitter::preset("fire").unwrap_or_default();
    std::fs::write(path, fire.to_ron()).map_err(|e| format!("{}: {e}", path.display()))
}

/// A curve over a particle's life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Curve {
    /// How size goes from its start to its end.
    Size,
    /// What opacity is multiplied by.
    Opacity,
    /// What speed is multiplied by.
    Speed,
}

impl Curve {
    /// Every curve, in panel order.
    pub const ALL: [Self; 3] = [Self::Size, Self::Opacity, Self::Speed];

    /// Its section title.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Size => "Size over Life",
            Self::Opacity => "Opacity over Life",
            Self::Speed => "Speed over Life",
        }
    }

    /// The keys.
    #[must_use]
    pub fn keys(self, e: &ParticleEmitter) -> &[[f32; 2]] {
        match self {
            Self::Size => &e.size_curve,
            Self::Opacity => &e.opacity_curve,
            Self::Speed => &e.speed_curve,
        }
    }

    fn keys_mut(self, e: &mut ParticleEmitter) -> &mut Vec<[f32; 2]> {
        match self {
            Self::Size => &mut e.size_curve,
            Self::Opacity => &mut e.opacity_curve,
            Self::Speed => &mut e.speed_curve,
        }
    }

    /// The values the editor shows, bottom to top.
    #[must_use]
    pub fn range(self) -> (f32, f32) {
        match self {
            Self::Size | Self::Opacity => (0.0, 1.0),
            Self::Speed => (0.0, 2.0),
        }
    }

    /// Its value at `t` (with no keys: a straight line for size, 1 for
    /// the others).
    #[must_use]
    pub fn value(self, e: &ParticleEmitter, t: f32) -> f32 {
        let empty = if self == Self::Size { t } else { 1.0 };
        automata_scene::sample_curve(self.keys(e), t, empty)
    }

    /// What the value means, for the tooltip.
    fn hint(self) -> &'static str {
        match self {
            Self::Size => "0 = the start size, 1 = the end size",
            Self::Opacity => "multiplies opacity (after the fades)",
            Self::Speed => "multiplies speed: 0 hangs, 2 is twice as fast",
        }
    }
}

/// A sub-emitter's text field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubProp {
    /// The effect: a preset or a `.particles` file.
    Effect,
    /// Particles per burst.
    Count,
    /// The chance each event fires it.
    Chance,
}

/// A text field of the effect being edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartProp {
    /// A number, by field name (see [`ParticleEmitter::FIELDS`]); the
    /// second is which of a pair or triple.
    Number(&'static str, u8),
    /// A colour field (`color`, `color_end`), as `#rrggbb[aa]`.
    Colour(&'static str),
    /// A name or path field (`texture`, `mesh`).
    Text(&'static str),
    /// The collision floor's height (empty: none).
    Floor,
    /// The selected gradient key's colour.
    GradientColour,
    /// A sub-emitter's field.
    Sub(u8, SubProp),
}

/// The names a choice field cycles through.
fn choice_options(name: &str) -> Vec<&'static str> {
    match name {
        "shape" => EmitterShape::ALL.iter().map(|s| s.label()).collect(),
        "blend" => vec!["Alpha", "Additive"],
        "sprite" => ParticleSprite::ALL.iter().map(|s| s.label()).collect(),
        "collision" => ParticleCollision::ALL.iter().map(|s| s.label()).collect(),
        "simulation" => ParticleSimulation::ALL.iter().map(|s| s.label()).collect(),
        _ => Vec::new(),
    }
}

/// The Particle editor's state (one editor, following the active tab).
pub struct ParticleEditor {
    /// The last text parsed and what it gave.
    parsed: Option<(String, Result<ParticleEmitter, String>)>,
    /// Effect files shown as text instead.
    source: HashSet<PathBuf>,
    props_scroll: f32,
    /// Whether the preview plays.
    playing: bool,
    /// Play the preview from the start next frame.
    restart: bool,
    /// Whether the debug overlay shows.
    overlay: bool,
    /// The rendered preview (pixels, physical width, height).
    preview: Option<(Vec<u8>, u32, u32)>,
    /// Without a GPU, the particles to draw as dots.
    dots: Vec<PreviewDot>,
    /// What the preview's emitter is doing.
    stats: PreviewStats,
    /// The preview camera, for the overlay.
    view_proj: glam::Mat4,
    /// The physical size the preview was drawn at.
    preview_size: (u32, u32),
    /// Where the preview goes (logical), from the last frame.
    preview_rect: Option<Rect>,
    /// A curve key being dragged, with its live place.
    key_drag: Option<(Curve, usize, [f32; 2])>,
    /// A gradient key being dragged, with its live time.
    stop_drag: Option<(usize, f32)>,
    /// The selected gradient key.
    stop: Option<usize>,
    /// Where each curve editor was drawn last frame.
    curve_rects: Vec<(Curve, Rect)>,
    /// Where the gradient bar was drawn last frame.
    gradient_rect: Option<Rect>,
    /// Where each preset's gallery button was drawn last frame.
    gallery_rects: Vec<(&'static str, Rect)>,
}

impl Default for ParticleEditor {
    fn default() -> Self {
        Self {
            parsed: None,
            source: HashSet::new(),
            props_scroll: 0.0,
            playing: true,
            restart: false,
            overlay: false,
            preview: None,
            dots: Vec::new(),
            stats: PreviewStats::default(),
            view_proj: glam::Mat4::IDENTITY,
            preview_size: (1, 1),
            preview_rect: None,
            key_drag: None,
            stop_drag: None,
            stop: None,
            curve_rects: Vec::new(),
            gradient_rect: None,
            gallery_rects: Vec::new(),
        }
    }
}

/// What the Particle editor wants previewed this frame.
#[derive(Debug, Clone)]
pub struct ParticlePreviewRequest {
    /// The effect (a key being dragged included).
    pub emitter: ParticleEmitter,
    /// Physical pixels.
    pub width: u32,
    /// Physical pixels.
    pub height: u32,
    /// Whether it plays (else it holds).
    pub playing: bool,
    /// Play it from the start.
    pub restart: bool,
}

/// The effect with a dragged curve or gradient key moved.
fn with_drags(
    mut e: ParticleEmitter,
    key: Option<(Curve, usize, [f32; 2])>,
    stop: Option<(usize, f32)>,
) -> ParticleEmitter {
    if let Some((curve, i, at)) = key {
        if let Some(k) = curve.keys_mut(&mut e).get_mut(i) {
            *k = at;
        }
    }
    if let Some((i, t)) = stop {
        if let Some(k) = e.gradient.get_mut(i) {
            k.0 = t;
        }
    }
    e
}

/// The range a key at `i` of `times` may move in: between its neighbours.
fn between(times: &[f32], i: usize) -> (f32, f32) {
    let lo = if i == 0 { 0.0 } else { times[i - 1] };
    let hi = times.get(i + 1).copied().unwrap_or(1.0);
    (lo, hi.max(lo))
}

impl Ui {
    /// The path of the visible tab when it's a particle effect.
    #[must_use]
    pub fn particle_editor_path(&self) -> Option<PathBuf> {
        self.code
            .current()
            .filter(|t| is_particles_path(&t.path))
            .map(|t| t.path.clone())
    }

    /// Whether the Particle editor is the visible center tab.
    #[must_use]
    pub fn particle_editor_shown(&self) -> bool {
        self.particle_editor_path()
            .is_some_and(|p| !self.parted.source.contains(&p))
    }

    /// The effect the editor shows (a key being dragged included), as
    /// last parsed; `None` while it doesn't parse or isn't shown.
    #[must_use]
    pub fn particle_editor_emitter(&self) -> Option<ParticleEmitter> {
        self.particle_editor_path()?;
        let Some((_, Ok(e))) = &self.parted.parsed else {
            return None;
        };
        Some(with_drags(
            e.clone(),
            self.parted.key_drag,
            self.parted.stop_drag,
        ))
    }

    /// Shows the active effect as text (`true`) or in the editor.
    pub fn set_particle_source(&mut self, text: bool) {
        let Some(path) = self.particle_editor_path() else {
            return;
        };
        if text {
            self.parted.source.insert(path);
        } else {
            self.parted.source.remove(&path);
        }
        self.parted.key_drag = None;
        self.parted.stop_drag = None;
    }

    /// Plays or holds the preview.
    pub fn set_particle_playing(&mut self, playing: bool) {
        self.parted.playing = playing;
    }

    /// Plays the preview from the start.
    pub fn restart_particle_preview(&mut self) {
        self.parted.restart = true;
    }

    /// Shows or hides the debug overlay.
    pub fn set_particle_overlay(&mut self, on: bool) {
        self.parted.overlay = on;
    }

    /// What the preview's emitter is doing (from the last frame drawn).
    #[must_use]
    pub fn particle_preview_stats(&self) -> PreviewStats {
        self.parted.stats
    }

    /// The preview the editor wants drawn this frame; `None` when the
    /// editor isn't showing. Takes the restart request.
    pub fn take_particle_preview_request(&mut self, scale: f32) -> Option<ParticlePreviewRequest> {
        if !self.particle_editor_shown() {
            return None;
        }
        let r = self.parted.preview_rect?;
        let emitter = self.particle_editor_emitter()?;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let px = |v: f32| (v * scale).round().clamp(16.0, 4096.0) as u32;
        let (width, height) = (px(r.w), px(r.h));
        self.parted.preview_size = (width, height);
        Some(ParticlePreviewRequest {
            emitter,
            width,
            height,
            playing: self.parted.playing,
            restart: std::mem::take(&mut self.parted.restart),
        })
    }

    /// Hands the editor this frame's preview (`None` clears it).
    pub fn set_particle_preview(&mut self, frame: Option<crate::render::ParticlePreviewFrame<'_>>) {
        let Some(frame) = frame else {
            self.parted.preview = None;
            self.parted.dots.clear();
            return;
        };
        self.parted.stats = frame.stats;
        self.parted.view_proj = frame.view_proj;
        self.parted.dots = frame.dots;
        match frame.image {
            Some((rgba, w, h)) => {
                let slot = self
                    .parted
                    .preview
                    .get_or_insert_with(|| (Vec::new(), 0, 0));
                slot.0.clear();
                slot.0.extend_from_slice(rgba);
                slot.1 = w;
                slot.2 = h;
                self.parted.preview_size = (w, h);
            }
            None => self.parted.preview = None,
        }
    }

    /// Re-parses the tab's text when it changed.
    fn refresh_particles(&mut self, idx: usize) {
        let text = self.code.tabs[idx].buf.text();
        if self.parted.parsed.as_ref().map(|(t, _)| t) != Some(&text) {
            let parsed = ParticleEmitter::from_ron(&text);
            if let Ok(e) = &parsed {
                if self.parted.stop.is_some_and(|i| i >= e.gradient.len()) {
                    self.parted.stop = None;
                }
            }
            self.parted.parsed = Some((text, parsed));
        }
    }

    /// Changes the visible effect: `f` edits a copy; a real change
    /// rewrites the tab's text as one undo step.
    pub fn edit_particles(&mut self, f: impl FnOnce(&mut ParticleEmitter)) {
        let Some(idx) = self.code.active.filter(|_| self.particle_editor_shown()) else {
            return;
        };
        self.refresh_particles(idx);
        let Some((_, Ok(before))) = &self.parted.parsed else {
            return;
        };
        let mut e = before.clone();
        f(&mut e);
        if e == *before {
            return;
        }
        let text = e.to_ron();
        self.code.tabs[idx].buf.set_text(&text);
        self.parted.parsed = Some((text, Ok(e)));
    }

    /// Sets a field by name; a refused value is logged.
    fn set_particle_field(&mut self, name: &str, value: &ParticleField) {
        let mut problem = None;
        self.edit_particles(|e| {
            if let Err(err) = e.set_field(name, value) {
                problem = Some(err);
            }
        });
        if let Some(err) = problem {
            self.log(LogLevel::Warn, err);
        }
    }

    /// Replaces the effect with a built-in preset (see
    /// [`automata_scene::PARTICLE_PRESETS`]) and plays it from the start.
    pub fn apply_particle_preset(&mut self, name: &str) {
        let Some(preset) = ParticleEmitter::preset(name) else {
            return;
        };
        self.edit_particles(|e| *e = preset);
        self.parted.stop = None;
        self.parted.restart = true;
    }

    /// Moves a choice field (`shape`, `blend`, `sprite`, `collision`,
    /// `simulation`) to its next option.
    pub fn cycle_particle_choice(&mut self, name: &str) {
        let options = choice_options(name);
        let Some(current) = self.particle_editor_emitter().and_then(|e| e.field(name)) else {
            return;
        };
        let ParticleField::Text(current) = current else {
            return;
        };
        let i = options
            .iter()
            .position(|o| o.eq_ignore_ascii_case(&current))
            .map_or(0, |i| (i + 1) % options.len().max(1));
        if let Some(next) = options.get(i) {
            self.set_particle_field(name, &ParticleField::Text((*next).to_string()));
        }
    }

    /// Flips an on/off field (`one_shot`, `lit`, …).
    pub fn toggle_particle_flag(&mut self, name: &str) {
        if let Some(ParticleField::Bool(on)) =
            self.particle_editor_emitter().and_then(|e| e.field(name))
        {
            self.set_particle_field(name, &ParticleField::Bool(!on));
        }
    }

    /// Adds a key to `curve` at time `t` with `value` (in order; at most
    /// [`MAX_CURVE_KEYS`]). Returns its index.
    pub fn add_curve_key(&mut self, curve: Curve, t: f32, value: f32) -> Option<usize> {
        if !t.is_finite() || !value.is_finite() {
            return None;
        }
        let e = self.particle_editor_emitter()?;
        let keys = curve.keys(&e);
        if keys.len() >= MAX_CURVE_KEYS {
            self.log(
                LogLevel::Warn,
                format!("A curve keeps at most {MAX_CURVE_KEYS} keys"),
            );
            return None;
        }
        let t = t.clamp(0.0, 1.0);
        let i = keys.iter().position(|k| k[0] > t).unwrap_or(keys.len());
        self.edit_particles(|e| curve.keys_mut(e).insert(i, [t, value]));
        Some(i)
    }

    /// Moves key `i` of `curve` to `(t, value)`, its time kept between its
    /// neighbours'.
    pub fn move_curve_key(&mut self, curve: Curve, i: usize, t: f32, value: f32) {
        if !t.is_finite() || !value.is_finite() {
            return;
        }
        self.edit_particles(|e| {
            let keys = curve.keys_mut(e);
            let times: Vec<f32> = keys.iter().map(|k| k[0]).collect();
            if let Some(k) = keys.get_mut(i) {
                let (lo, hi) = between(&times, i);
                *k = [t.clamp(lo, hi), value];
            }
        });
    }

    /// Removes key `i` of `curve`.
    pub fn remove_curve_key(&mut self, curve: Curve, i: usize) {
        self.edit_particles(|e| {
            let keys = curve.keys_mut(e);
            if i < keys.len() {
                keys.remove(i);
            }
        });
    }

    /// Removes every key of `curve` (back to its default).
    pub fn clear_curve(&mut self, curve: Curve) {
        self.edit_particles(|e| curve.keys_mut(e).clear());
    }

    /// Adds a gradient key at `t` with the colour the effect has there
    /// (the first key starts from `color` and `color_end`), and selects
    /// it. Returns its index.
    pub fn add_gradient_key(&mut self, t: f32) -> Option<usize> {
        let e = self.particle_editor_emitter()?;
        if !t.is_finite() || e.gradient.len() >= MAX_CURVE_KEYS {
            return None;
        }
        let t = t.clamp(0.0, 1.0);
        let plain = ParticleEmitter {
            fade_in: 0.0,
            fade_out: 0.0,
            opacity_curve: Vec::new(),
            ..e.clone()
        };
        let i = e
            .gradient
            .iter()
            .position(|k| k.0 > t)
            .unwrap_or(e.gradient.len());
        self.edit_particles(|e| {
            if e.gradient.is_empty() && t > 0.0 && t < 1.0 {
                // Keep the look it had: its start and end colours too.
                e.gradient = vec![(0.0, e.color), (1.0, e.color_end)];
            }
            let i = e
                .gradient
                .iter()
                .position(|k| k.0 > t)
                .unwrap_or(e.gradient.len());
            e.gradient.insert(i, (t, plain.color_over_life(t)));
        });
        let i = self
            .particle_editor_emitter()
            .and_then(|e| e.gradient.iter().position(|k| (k.0 - t).abs() < 1e-6))
            .unwrap_or(i);
        self.parted.stop = Some(i);
        Some(i)
    }

    /// Moves gradient key `i` to time `t` (kept between its neighbours).
    pub fn move_gradient_key(&mut self, i: usize, t: f32) {
        if !t.is_finite() {
            return;
        }
        self.edit_particles(|e| {
            let times: Vec<f32> = e.gradient.iter().map(|k| k.0).collect();
            if let Some(k) = e.gradient.get_mut(i) {
                let (lo, hi) = between(&times, i);
                k.0 = t.clamp(lo, hi);
            }
        });
    }

    /// Sets gradient key `i`'s colour.
    pub fn set_gradient_color(&mut self, i: usize, rgba: [f32; 4]) {
        self.edit_particles(|e| {
            if let Some(k) = e.gradient.get_mut(i) {
                k.1 = rgba.map(|v| v.clamp(0.0, 64.0));
            }
        });
    }

    /// Removes gradient key `i`.
    pub fn remove_gradient_key(&mut self, i: usize) {
        self.edit_particles(|e| {
            if i < e.gradient.len() {
                e.gradient.remove(i);
            }
        });
        self.parted.stop = None;
    }

    /// Selects gradient key `i` (its colour shows in a field).
    pub fn select_gradient_key(&mut self, i: Option<usize>) {
        self.parted.stop = i;
    }

    /// Adds a sub-emitter (smoke when particles die, to start); at most
    /// [`MAX_SUB_EMITTERS`].
    pub fn add_sub_emitter(&mut self) {
        if self
            .particle_editor_emitter()
            .is_some_and(|e| e.sub_emitters.len() >= MAX_SUB_EMITTERS)
        {
            self.log(
                LogLevel::Warn,
                format!("An effect has at most {MAX_SUB_EMITTERS} sub-emitters"),
            );
            return;
        }
        self.edit_particles(|e| {
            e.sub_emitters.push(SubEmitter {
                on: SubEmitterEvent::Death,
                effect: "smoke".into(),
                count: 3,
                chance: 0.3,
                align: false,
            });
        });
    }

    /// Removes sub-emitter `i`.
    pub fn remove_sub_emitter(&mut self, i: usize) {
        self.edit_particles(|e| {
            if i < e.sub_emitters.len() {
                e.sub_emitters.remove(i);
            }
        });
    }

    /// Moves sub-emitter `i` to the next event (birth, death, collision).
    pub fn cycle_sub_event(&mut self, i: usize) {
        self.edit_particles(|e| {
            if let Some(sub) = e.sub_emitters.get_mut(i) {
                let all = SubEmitterEvent::ALL;
                let at = all.iter().position(|x| *x == sub.on).unwrap_or(0);
                sub.on = all[(at + 1) % all.len()];
            }
        });
    }

    /// Flips whether sub-emitter `i` follows the particle's motion.
    pub fn toggle_sub_align(&mut self, i: usize) {
        self.edit_particles(|e| {
            if let Some(sub) = e.sub_emitters.get_mut(i) {
                sub.align = !sub.align;
            }
        });
    }

    /// Commits a typed value.
    pub(super) fn commit_particle_prop(&mut self, prop: PartProp, text: &str) {
        let trimmed = text.trim();
        let number = |ui: &mut Self| {
            let v = super::eval_number(trimmed);
            if v.is_none() {
                ui.log(
                    LogLevel::Warn,
                    format!("\u{201c}{trimmed}\u{201d} isn't a number"),
                );
            }
            v
        };
        let colour = |ui: &mut Self| {
            let c = super::picker::parse_hex(trimmed);
            if c.is_none() {
                ui.log(
                    LogLevel::Warn,
                    format!("\u{201c}{trimmed}\u{201d} isn't a colour: try #ff8800"),
                );
            }
            c
        };
        match prop {
            PartProp::Number(name, i) => {
                let Some(v) = number(self) else {
                    return;
                };
                let current = self.particle_editor_emitter().and_then(|e| e.field(name));
                let value = match current {
                    Some(ParticleField::Numbers(mut all)) => {
                        if let Some(slot) = all.get_mut(usize::from(i)) {
                            *slot = v;
                        }
                        ParticleField::Numbers(all)
                    }
                    _ => ParticleField::Number(v),
                };
                self.set_particle_field(name, &value);
            }
            PartProp::Colour(name) => {
                if let Some(c) = colour(self) {
                    self.set_particle_field(name, &ParticleField::Numbers(c.to_vec()));
                }
            }
            PartProp::Text(name) => {
                self.set_particle_field(name, &ParticleField::Text(trimmed.to_string()));
            }
            PartProp::Floor => {
                if trimmed.is_empty() {
                    self.edit_particles(|e| e.floor = None);
                } else if let Some(v) = number(self) {
                    self.edit_particles(|e| e.floor = Some(v));
                }
            }
            PartProp::GradientColour => {
                if let (Some(i), Some(c)) = (self.parted.stop, colour(self)) {
                    self.set_gradient_color(i, c);
                }
            }
            PartProp::Sub(i, field) => {
                let i = usize::from(i);
                match field {
                    SubProp::Effect => {
                        if let Err(e) = ParticleEmitter::effect(trimmed) {
                            self.log(LogLevel::Warn, e);
                        }
                        let effect = trimmed.to_string();
                        self.edit_particles(|e| {
                            if let Some(sub) = e.sub_emitters.get_mut(i) {
                                sub.effect = effect;
                            }
                        });
                    }
                    SubProp::Count => {
                        if let Some(v) = number(self) {
                            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                            let n = v.round().clamp(0.0, 10_000.0) as u32;
                            self.edit_particles(|e| {
                                if let Some(sub) = e.sub_emitters.get_mut(i) {
                                    sub.count = n;
                                }
                            });
                        }
                    }
                    SubProp::Chance => {
                        if let Some(v) = number(self) {
                            self.edit_particles(|e| {
                                if let Some(sub) = e.sub_emitters.get_mut(i) {
                                    sub.chance = v.clamp(0.0, 1.0);
                                }
                            });
                        }
                    }
                }
            }
        }
    }

    /// Keys while the Particle editor has the keyboard: saving, undo and
    /// closing work on the file's text; Space plays or holds the preview;
    /// everything else is swallowed.
    pub(super) fn particle_editor_key(&mut self, key: Key, m: Mods) -> bool {
        match (key, m.ctrl) {
            (Key::Char('s' | 'z' | 'y' | 'w'), true) => self.code.key(key, m),
            (_, true) => false,
            (Key::Char(' '), false) => {
                self.parted.playing = !self.parted.playing;
                true
            }
            _ => !matches!(key, Key::F3 | Key::F4 | Key::F12),
        }
    }

    // ----- drawing ---------------------------------------------------------

    /// The Particle editor in the center area.
    pub(super) fn particle_doc_view(&mut self, canvas: &mut Canvas, rect: Rect, idx: usize) {
        self.code.check_disk();
        self.drain_code_events();
        canvas.fill_rect(rect.x, rect.y, rect.w, rect.h, color::background());
        if self.p.pressed {
            self.code.focused = rect.contains(self.p.x, self.p.y);
        }
        if idx >= self.code.tabs.len() {
            return;
        }
        self.refresh_particles(idx);
        let path = self.code.tabs[idx].path.clone();
        let toolbar = Rect::new(rect.x, rect.y, rect.w, TOOLBAR_H);
        let status = Rect::new(rect.x, rect.y + rect.h - STATUS_H, rect.w, STATUS_H);
        let body = Rect::new(
            rect.x,
            toolbar.y + toolbar.h,
            rect.w,
            (status.y - toolbar.y - toolbar.h).max(0.0),
        );
        self.particle_drags();
        let parsed = self.parted.parsed.as_ref().map(|(_, e)| e.clone());
        match parsed {
            Some(Ok(_)) => {
                let Some(e) = self.particle_editor_emitter() else {
                    return;
                };
                self.particle_toolbar(canvas, toolbar);
                let pw = if body.w < 980.0 { 320.0 } else { 360.0 };
                let props = Rect::new(body.x + body.w - pw, body.y, pw, body.h);
                let area = Rect::new(body.x, body.y, (body.w - pw).max(0.0), body.h);
                self.particle_preview_area(canvas, area, &e);
                self.particle_props(canvas, props, &e);
                self.particle_status(canvas, status, &path, idx);
            }
            Some(Err(err)) => {
                self.parted.preview_rect = None;
                self.particle_broken(canvas, body, &err);
                canvas.fill_rect(status.x, status.y, status.w, status.h, color::surface());
            }
            None => {}
        }
    }

    /// Follows a dragged key; on release its place goes to the file.
    fn particle_drags(&mut self) {
        if self.raw.down {
            return;
        }
        if let Some((curve, i, [t, v])) = self.parted.key_drag.take() {
            self.move_curve_key(curve, i, t, v);
        }
        if let Some((i, t)) = self.parted.stop_drag.take() {
            self.move_gradient_key(i, t);
        }
    }

    fn particle_toolbar(&mut self, canvas: &mut Canvas, r: Rect) {
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::surface());
        canvas.fill_rect(r.x, r.y + r.h - 1.0, r.w, 1.0, color::border());
        let y = r.y + 5.0;
        let h = r.h - 10.0;
        let mut x = r.x + 8.0;
        let play = Rect::new(x, y, 64.0, h);
        let label = if self.parted.playing { "Pause" } else { "Play" };
        if self.button(canvas, play, label, ButtonStyle::Ghost) {
            self.parted.playing = !self.parted.playing;
        }
        self.tip(play, "Play or hold the preview (Space)");
        x += play.w + 4.0;
        let restart = Rect::new(x, y, 64.0, h);
        if self.button(canvas, restart, "Restart", ButtonStyle::Ghost) {
            self.parted.restart = true;
        }
        self.tip(restart, "Play the effect from the start");
        x += restart.w + 4.0;
        let debug = Rect::new(x, y, 64.0, h);
        let style = if self.parted.overlay {
            ButtonStyle::Active
        } else {
            ButtonStyle::Ghost
        };
        if self.button(canvas, debug, "Debug", style) {
            self.parted.overlay = !self.parted.overlay;
        }
        self.tip(
            debug,
            "The debug overlay: the emitter's shape, the box its particles fill, its \
             floor, and how many are alive",
        );
        x += debug.w + 4.0;
        let tb = Rect::new(r.x + r.w - 104.0, y, 96.0, h);
        if self.button(canvas, tb, "Edit as Text", ButtonStyle::Ghost) {
            self.set_particle_source(true);
        }
        let hint = "Use it as a sub-emitter, or burst(\"effects/….particles\") from a script";
        let hw = canvas.measure_text(layout::SMALL_SIZE, hint);
        if tb.x - hw - 16.0 > x {
            canvas.text(
                tb.x - hw - 12.0,
                r.y + (r.h - layout::SMALL_SIZE) / 2.0 - 1.0,
                layout::SMALL_SIZE,
                hint,
                color::text_dim(),
            );
        }
    }

    /// The preview over the preset gallery.
    fn particle_preview_area(&mut self, canvas: &mut Canvas, area: Rect, e: &ParticleEmitter) {
        canvas.fill_rect(area.x, area.y, area.w, area.h, color::viewport_bg());
        // The gallery: as many rows as the presets need.
        let presets = automata_scene::PARTICLE_PRESETS;
        let bw = 104.0;
        let per_row = ((area.w - 24.0) / (bw + 6.0)).floor().max(1.0);
        #[allow(clippy::cast_precision_loss)]
        let rows = (presets.len() as f32 / per_row).ceil();
        let gallery_h = 30.0 + rows * 32.0;
        let pv = Rect::new(
            area.x + 16.0,
            area.y + 16.0,
            (area.w - 32.0).max(0.0),
            (area.h - gallery_h - 28.0).max(0.0),
        );
        if pv.w < 60.0 || pv.h < 60.0 {
            self.parted.preview_rect = None;
        } else {
            self.parted.preview_rect = Some(pv);
            self.particle_picture(canvas, pv, e);
        }
        let gy = area.y + area.h - gallery_h;
        canvas.text_in(
            crate::canvas::Face::Medium,
            area.x + 16.0,
            gy + 4.0,
            layout::FONT_SIZE,
            "Presets",
            color::text(),
        );
        let current = e.preset_name();
        self.parted.gallery_rects.clear();
        for (i, name) in presets.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let (col, row) = ((i as f32) % per_row, (i as f32 / per_row).floor());
            let b = Rect::new(
                area.x + 16.0 + col * (bw + 6.0),
                gy + 28.0 + row * 32.0,
                bw,
                26.0,
            );
            self.parted.gallery_rects.push((name, b));
            let style = if current == Some(*name) {
                ButtonStyle::Active
            } else {
                ButtonStyle::Normal
            };
            if self.button(canvas, b, &format!("   {name}"), style) {
                self.apply_particle_preset(name);
            }
            // A swatch of the preset's colour.
            if let Some(p) = ParticleEmitter::preset(name) {
                let c = p.color_over_life(0.3);
                canvas.fill_circle(
                    b.x + 10.0,
                    b.y + b.h / 2.0,
                    4.5,
                    rgba([c[0], c[1], c[2], 1.0]),
                );
            }
            self.tip(b, "Start from this preset (Ctrl+Z goes back)");
        }
    }

    /// The preview picture (or, without a GPU, its dots) and the overlay.
    fn particle_picture(&mut self, canvas: &mut Canvas, r: Rect, e: &ParticleEmitter) {
        canvas.fill_rounded(
            r.x - 1.0,
            r.y - 1.0,
            r.w + 2.0,
            r.h + 2.0,
            layout::RADIUS,
            color::border(),
        );
        canvas.fill_rect(r.x, r.y, r.w, r.h, rgba([0.03, 0.032, 0.038, 1.0]));
        let s = canvas.scale().max(0.1);
        let prev = canvas.set_clip(Some((r.x, r.y, r.w, r.h)));
        match &self.parted.preview {
            Some((pixels, w, h)) => {
                #[allow(clippy::cast_precision_loss)]
                let (lw, lh) = (*w as f32 / s, *h as f32 / s);
                canvas.blit_rgba(
                    r.x + (r.w - lw) / 2.0,
                    r.y + (r.h - lh) / 2.0,
                    *w,
                    *h,
                    pixels,
                );
            }
            None => {
                for d in &self.parted.dots {
                    canvas.fill_circle(
                        r.x + d.x / s,
                        r.y + d.y / s,
                        (d.radius / s).max(0.6),
                        rgba(d.color),
                    );
                }
                let note = "Software preview: the GPU draws the real thing";
                canvas.text(
                    r.x + 10.0,
                    r.y + r.h - 22.0,
                    layout::SMALL_SIZE,
                    note,
                    color::text_faint(),
                );
            }
        }
        if self.parted.overlay {
            self.particle_overlay(canvas, r, e);
        }
        canvas.restore_clip(prev);
    }

    /// The debug overlay: shape, bounds and floor lines, and the counts.
    fn particle_overlay(&mut self, canvas: &mut Canvas, r: Rect, e: &ParticleEmitter) {
        let s = canvas.scale().max(0.1);
        let stats = self.parted.stats;
        for ((x0, y0), (x1, y1), kind) in overlay_lines(
            e,
            stats.bounds,
            self.parted.view_proj,
            self.parted.preview_size,
        ) {
            let c = match kind {
                OverlayKind::Shape => color::accent(),
                OverlayKind::Bounds => color::warn(),
                OverlayKind::Floor => color::text_faint(),
            };
            canvas.line(
                r.x + x0 / s,
                r.y + y0 / s,
                r.x + x1 / s,
                r.y + y1 / s,
                c,
                1.0,
            );
        }
        let mut lines = vec![
            format!("alive {} / {}", stats.alive, stats.max),
            format!(
                "{} · age {:.1} s{}",
                if stats.on_gpu {
                    "simulated on the GPU"
                } else {
                    "simulated on the CPU"
                },
                stats.age,
                if stats.loops > 0 {
                    format!(" · replay {}", stats.loops)
                } else {
                    String::new()
                }
            ),
        ];
        if stats.bursts > 0 || !e.sub_emitters.is_empty() {
            lines.push(format!(
                "sub-emitter bursts {} · {} particles in all",
                stats.bursts, stats.total
            ));
        }
        if let Some((lo, hi)) = stats.bounds {
            let size = hi - lo;
            lines.push(format!(
                "box {} × {} × {} m (reach about {} m)",
                num((size.x * 10.0).round() / 10.0),
                num((size.y * 10.0).round() / 10.0),
                num((size.z * 10.0).round() / 10.0),
                num((e.reach() * 10.0).round() / 10.0),
            ));
        }
        let mut far = Vec::new();
        if e.lod_distance > 0.0 {
            far.push(format!("fewer past {} m", num(e.lod_distance)));
        }
        if e.cull_distance > 0.0 {
            far.push(format!("none past {} m", num(e.cull_distance)));
        }
        if !far.is_empty() {
            lines.push(far.join(" · "));
        }
        if e.simulation == ParticleSimulation::Gpu && !e.can_simulate_on_gpu() {
            lines.push("asks for the GPU but needs the CPU (collisions, trails…)".into());
        }
        let w = lines
            .iter()
            .map(|l| canvas.measure_text(layout::SMALL_SIZE, l))
            .fold(0.0, f32::max)
            + 16.0;
        #[allow(clippy::cast_precision_loss)]
        let h = lines.len() as f32 * 17.0 + 10.0;
        canvas.fill_rounded(r.x + 8.0, r.y + 8.0, w, h, 4.0, rgba([0.0, 0.0, 0.0, 0.6]));
        for (i, l) in lines.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let y = r.y + 13.0 + i as f32 * 17.0;
            canvas.text(r.x + 16.0, y, layout::SMALL_SIZE, l, color::text());
        }
    }

    #[allow(clippy::too_many_lines)]
    fn particle_props(&mut self, canvas: &mut Canvas, r: Rect, e: &ParticleEmitter) {
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::surface());
        canvas.fill_rect(r.x, r.y, 1.0, r.h, color::border());
        let x = r.x + 12.0;
        let w = r.w - 24.0;
        if self.hot(r) && self.p.scroll != 0.0 {
            self.parted.props_scroll =
                (self.parted.props_scroll - self.p.scroll * ROW_H * 3.0).max(0.0);
        }
        let prev = canvas.set_clip(Some((r.x, r.y, r.w, r.h)));
        let clip = self.clip;
        self.clip = (r.y.max(clip.0), (r.y + r.h).min(clip.1));
        let top = r.y + 10.0 - self.parted.props_scroll;
        let mut y = top;
        let xyw = (x, w);

        y = self.section_head(canvas, x, y, "Emission");
        y = self.pe_numbers(canvas, xyw, y, "Rate /s", "rate", 1, e);
        y = self.pe_numbers(canvas, xyw, y, "Burst", "burst", 1, e);
        y = self.pe_numbers(canvas, xyw, y, "Duration", "duration", 1, e);
        y = self.pe_check(canvas, xyw, y, "One Shot", "one_shot", e.one_shot);
        y = self.pe_numbers(canvas, xyw, y, "Max", "max_particles", 1, e);
        y = self.pe_numbers(canvas, xyw, y, "Lifetime", "lifetime", 2, e);
        y = self.pe_check(canvas, xyw, y, "World Space", "world_space", e.world_space);

        y = self.section_head(canvas, x, y, "Shape");
        y = self.pe_choice(canvas, xyw, y, "Shape", "shape", e);
        if e.shape != EmitterShape::Point {
            y = self.pe_numbers(canvas, xyw, y, "Size", "shape_size", 3, e);
        }
        if e.shape == EmitterShape::Cone {
            y = self.pe_numbers(canvas, xyw, y, "Cone Angle", "cone_angle", 1, e);
        }

        y = self.section_head(canvas, x, y, "Motion");
        y = self.pe_numbers(canvas, xyw, y, "Speed", "speed", 2, e);
        y = self.pe_numbers(canvas, xyw, y, "Gravity", "gravity", 1, e);
        y = self.pe_numbers(canvas, xyw, y, "Drag", "drag", 1, e);
        y = self.pe_numbers(canvas, xyw, y, "Wind", "wind", 1, e);
        y = self.pe_numbers(canvas, xyw, y, "Turbulence", "turbulence", 1, e);
        y = self.pe_numbers(canvas, xyw, y, "Vortex", "vortex", 1, e);
        y = self.pe_numbers(canvas, xyw, y, "Attract", "attract", 1, e);

        y = self.section_head(canvas, x, y, "Look");
        y = self.pe_numbers(canvas, xyw, y, "Size", "size", 2, e);
        y = self.pe_numbers(canvas, xyw, y, "Size Spread", "size_spread", 1, e);
        if e.gradient.is_empty() {
            y = self.pe_colour(canvas, xyw, y, "Start Color", "color", e.color);
            y = self.pe_colour(canvas, xyw, y, "End Color", "color_end", e.color_end);
        }
        y = self.pe_numbers(canvas, xyw, y, "Fade In", "fade_in", 1, e);
        y = self.pe_numbers(canvas, xyw, y, "Fade Out", "fade_out", 1, e);
        y = self.pe_choice(canvas, xyw, y, "Blend", "blend", e);
        y = self.pe_choice(canvas, xyw, y, "Sprite", "sprite", e);
        y = self.pe_text(
            canvas,
            xyw,
            y,
            "Texture",
            "texture",
            &e.texture,
            "the sprite",
        );
        y = self.pe_numbers(canvas, xyw, y, "Spin", "spin", 1, e);
        y = self.pe_numbers(canvas, xyw, y, "Stretch", "stretch", 1, e);
        y = self.pe_numbers(canvas, xyw, y, "Soft", "soft", 1, e);
        y = self.pe_check(canvas, xyw, y, "Lit", "lit", e.lit);

        y = self.section_head(canvas, x, y, "Color over Life");
        y = self.gradient_editor(canvas, xyw, y, e);
        for curve in Curve::ALL {
            y = self.section_head(canvas, x, y, curve.label());
            y = self.curve_editor(canvas, xyw, y, curve, e);
        }

        y = self.section_head(canvas, x, y, "Collisions");
        y = self.pe_choice(canvas, xyw, y, "Collision", "collision", e);
        if e.collision == ParticleCollision::Bounce {
            y = self.pe_numbers(canvas, xyw, y, "Bounce", "bounce", 1, e);
            y = self.pe_numbers(canvas, xyw, y, "Friction", "friction", 1, e);
        }
        if e.collision != ParticleCollision::None {
            let floor = e.floor.map(num).unwrap_or_default();
            y = self.pe_field(canvas, xyw, y, "Floor", PartProp::Floor, &floor, "none");
        }

        y = self.section_head(canvas, x, y, "Sub-emitters");
        y = self.sub_emitter_rows(canvas, xyw, y, e);

        y = self.section_head(canvas, x, y, "Trails, Meshes and Lights");
        y = self.pe_numbers(canvas, xyw, y, "Trail", "trail", 1, e);
        y = self.pe_check(canvas, xyw, y, "Ribbon", "ribbon", e.ribbon);
        if e.trail > 0.0 || e.ribbon {
            y = self.pe_numbers(canvas, xyw, y, "Trail Width", "trail_width", 1, e);
        }
        y = self.pe_text(canvas, xyw, y, "Mesh", "mesh", &e.mesh, "none (sprites)");
        y = self.pe_numbers(canvas, xyw, y, "Lights", "lights", 1, e);
        if e.lights > 0 {
            y = self.pe_numbers(canvas, xyw, y, "Light Power", "light_intensity", 1, e);
            y = self.pe_numbers(canvas, xyw, y, "Light Range", "light_range", 1, e);
        }

        y = self.section_head(canvas, x, y, "Performance");
        y = self.pe_choice(canvas, xyw, y, "Simulation", "simulation", e);
        y = self.pe_numbers(canvas, xyw, y, "LOD Distance", "lod_distance", 1, e);
        y = self.pe_numbers(canvas, xyw, y, "Cull Distance", "cull_distance", 1, e);
        let gpu_note = if e.can_simulate_on_gpu() {
            if e.wants_gpu() {
                "Runs on the GPU where the device can"
            } else {
                "Runs on the CPU (GPU-ready: set Simulation to GPU, or 2048+ Max)"
            }
        } else {
            "Runs on the CPU: collisions, sub-emitters, trails, meshes and lights need it"
        };
        canvas.text_clipped(
            x,
            y + 2.0,
            layout::SMALL_SIZE,
            gpu_note,
            color::text_faint(),
            w,
        );
        y += 22.0;

        let content = y - top + 20.0;
        let max = (content - r.h).max(0.0);
        self.parted.props_scroll = self.parted.props_scroll.min(max);
        self.clip = clip;
        canvas.restore_clip(prev);
    }

    fn pe_label(canvas: &mut Canvas, x: f32, y: f32, label: &str) {
        canvas.text_clipped(
            x,
            y + 5.0,
            layout::FONT_SIZE,
            label,
            color::text_dim(),
            LABEL_W - 6.0,
        );
    }

    /// One to three numbers of field `name` side by side.
    #[allow(clippy::too_many_arguments)]
    fn pe_numbers(
        &mut self,
        canvas: &mut Canvas,
        (x, w): (f32, f32),
        y: f32,
        label: &str,
        name: &'static str,
        count: u8,
        e: &ParticleEmitter,
    ) -> f32 {
        if self.row_visible(Rect::new(x, y, w, ROW_H)) {
            Self::pe_label(canvas, x, y, label);
            let values = match e.field(name) {
                Some(ParticleField::Number(v)) => vec![v],
                Some(ParticleField::Numbers(v)) => v,
                _ => Vec::new(),
            };
            let n = f32::from(count.max(1));
            let fw = (w - LABEL_W - 4.0 * (n - 1.0)) / n;
            for i in 0..count {
                let field = Rect::new(x + LABEL_W + f32::from(i) * (fw + 4.0), y, fw, ROW_H - 4.0);
                let v = values.get(usize::from(i)).copied().unwrap_or(0.0);
                self.field_box(
                    canvas,
                    field,
                    EditTarget::PartProp(PartProp::Number(name, i)),
                    true,
                    &num(v),
                    "",
                );
            }
        }
        y + ROW_H
    }

    /// A free text field.
    #[allow(clippy::too_many_arguments)]
    fn pe_field(
        &mut self,
        canvas: &mut Canvas,
        (x, w): (f32, f32),
        y: f32,
        label: &str,
        prop: PartProp,
        value: &str,
        placeholder: &str,
    ) -> f32 {
        if self.row_visible(Rect::new(x, y, w, ROW_H)) {
            Self::pe_label(canvas, x, y, label);
            let field = Rect::new(x + LABEL_W, y, w - LABEL_W, ROW_H - 4.0);
            let numeric = matches!(prop, PartProp::Floor);
            self.field_box(
                canvas,
                field,
                EditTarget::PartProp(prop),
                numeric,
                value,
                placeholder,
            );
        }
        y + ROW_H
    }

    #[allow(clippy::too_many_arguments)]
    fn pe_text(
        &mut self,
        canvas: &mut Canvas,
        xw: (f32, f32),
        y: f32,
        label: &str,
        name: &'static str,
        value: &str,
        placeholder: &str,
    ) -> f32 {
        self.pe_field(
            canvas,
            xw,
            y,
            label,
            PartProp::Text(name),
            value,
            placeholder,
        )
    }

    fn pe_colour(
        &mut self,
        canvas: &mut Canvas,
        (x, w): (f32, f32),
        y: f32,
        label: &str,
        name: &'static str,
        c: [f32; 4],
    ) -> f32 {
        if self.row_visible(Rect::new(x, y, w, ROW_H)) {
            Self::pe_label(canvas, x, y, label);
            let sw = Rect::new(x + LABEL_W, y + 2.0, ROW_H - 8.0, ROW_H - 8.0);
            canvas.fill_rounded(sw.x, sw.y, sw.w, sw.h, 3.0, rgba(c));
            canvas.stroke_rounded(sw.x, sw.y, sw.w, sw.h, 3.0, color::border(), 1.0);
            let field = Rect::new(sw.x + sw.w + 6.0, y, w - LABEL_W - sw.w - 6.0, ROW_H - 4.0);
            self.field_box(
                canvas,
                field,
                EditTarget::PartProp(PartProp::Colour(name)),
                false,
                &hex(c),
                "",
            );
        }
        y + ROW_H
    }

    /// A choice: a button showing the option, cycling on click.
    fn pe_choice(
        &mut self,
        canvas: &mut Canvas,
        (x, w): (f32, f32),
        y: f32,
        label: &str,
        name: &'static str,
        e: &ParticleEmitter,
    ) -> f32 {
        if self.row_visible(Rect::new(x, y, w, ROW_H)) {
            Self::pe_label(canvas, x, y, label);
            let current = match e.field(name) {
                Some(ParticleField::Text(t)) => choice_options(name)
                    .into_iter()
                    .find(|o| o.eq_ignore_ascii_case(&t))
                    .unwrap_or_default()
                    .to_string(),
                _ => String::new(),
            };
            let b = Rect::new(x + LABEL_W, y, w - LABEL_W, ROW_H - 4.0);
            if self.button(canvas, b, &current, ButtonStyle::Normal) {
                self.cycle_particle_choice(name);
            }
            self.tip(
                b,
                &format!("Click for the next: {}", choice_options(name).join(", ")),
            );
        }
        y + ROW_H
    }

    fn pe_check(
        &mut self,
        canvas: &mut Canvas,
        (x, w): (f32, f32),
        y: f32,
        label: &str,
        name: &'static str,
        on: bool,
    ) -> f32 {
        let (ny, clicked) = self.prop_check(canvas, x, y, w, label, on);
        if clicked {
            self.toggle_particle_flag(name);
        }
        ny
    }

    /// A curve over a particle's life: click to add a key, drag one to
    /// move it, double-click one to remove it.
    #[allow(clippy::too_many_lines)]
    fn curve_editor(
        &mut self,
        canvas: &mut Canvas,
        (x, w): (f32, f32),
        y: f32,
        curve: Curve,
        e: &ParticleEmitter,
    ) -> f32 {
        let h = 84.0;
        let box_r = Rect::new(x, y, w, h);
        self.parted.curve_rects.retain(|(c, _)| *c != curve);
        self.parted.curve_rects.push((curve, box_r));
        let keys = curve.keys(e).to_vec();
        let (lo, hi) = curve.range();
        let to_px = |t: f32, v: f32| {
            (
                box_r.x + t.clamp(0.0, 1.0) * box_r.w,
                box_r.y + box_r.h - ((v - lo) / (hi - lo)).clamp(0.0, 1.0) * box_r.h,
            )
        };
        let from_px = |px: f32, py: f32| {
            let t = ((px - box_r.x) / box_r.w.max(1.0)).clamp(0.0, 1.0);
            let v = lo + (1.0 - (py - box_r.y) / box_r.h.max(1.0)).clamp(0.0, 1.0) * (hi - lo);
            let snap = |v: f32| (v * 100.0).round() / 100.0;
            (snap(t), snap(v))
        };
        if self.row_visible(box_r) {
            canvas.fill_rounded(box_r.x, box_r.y, box_r.w, box_r.h, 3.0, color::field());
            for k in 1..4 {
                let f = f32::from(k as u8) / 4.0;
                canvas.line(
                    box_r.x + f * box_r.w,
                    box_r.y,
                    box_r.x + f * box_r.w,
                    box_r.y + box_r.h,
                    color::border(),
                    1.0,
                );
                canvas.line(
                    box_r.x,
                    box_r.y + f * box_r.h,
                    box_r.x + box_r.w,
                    box_r.y + f * box_r.h,
                    color::border(),
                    1.0,
                );
            }
            canvas.stroke_rounded(
                box_r.x,
                box_r.y,
                box_r.w,
                box_r.h,
                3.0,
                color::border(),
                1.0,
            );
            let line_c = if keys.is_empty() {
                color::text_faint()
            } else {
                color::accent()
            };
            let steps = 48;
            let mut last = to_px(0.0, curve.value(e, 0.0));
            for i in 1..=steps {
                let t = f32::from(i as u8) / f32::from(steps as u8);
                let p = to_px(t, curve.value(e, t));
                canvas.line(last.0, last.1, p.0, p.1, line_c, 1.5);
                last = p;
            }
            canvas.text(
                box_r.x + 4.0,
                box_r.y + 2.0,
                layout::SMALL_SIZE,
                &num(hi),
                color::text_faint(),
            );
            canvas.text(
                box_r.x + 4.0,
                box_r.y + box_r.h - 16.0,
                layout::SMALL_SIZE,
                &num(lo),
                color::text_faint(),
            );
        }
        let dragging = self.parted.key_drag.filter(|(c, _, _)| *c == curve);
        let near = |px: f32, py: f32| {
            keys.iter().position(|k| {
                let (kx, ky) = to_px(k[0], k[1]);
                (kx - px).abs() < 7.0 && (ky - py).abs() < 7.0
            })
        };
        let hover_key = near(self.p.x, self.p.y).filter(|_| self.hot(box_r));
        for (i, k) in keys.iter().enumerate() {
            let (kx, ky) = to_px(k[0], k[1]);
            let active = hover_key == Some(i) || dragging.is_some_and(|(_, d, _)| d == i);
            canvas.fill_circle(
                kx,
                ky,
                if active { 5.5 } else { 4.0 },
                if active {
                    color::text()
                } else {
                    color::accent_soft()
                },
            );
        }
        if self.hot(box_r) {
            self.cursor = CursorHint::Pointer;
            self.tip(
                box_r,
                &format!(
                    "{} · click to add a key, drag to move, double-click to remove",
                    curve.hint()
                ),
            );
            if self.p.pressed {
                if let Some(intent) = self.commit_edit() {
                    self.out.push(intent);
                }
                match hover_key {
                    Some(i) if self.p.double_click => self.remove_curve_key(curve, i),
                    Some(i) => self.parted.key_drag = Some((curve, i, keys[i])),
                    None => {
                        let (t, v) = from_px(self.p.x, self.p.y);
                        if let Some(i) = self.add_curve_key(curve, t, v) {
                            self.parted.key_drag = Some((curve, i, [t, v]));
                        }
                    }
                }
            }
        }
        if let Some((_, i, _)) = self.parted.key_drag.filter(|(c, _, _)| *c == curve) {
            if self.raw.down {
                let times: Vec<f32> = keys.iter().map(|k| k[0]).collect();
                if i < times.len() {
                    let (t, v) = from_px(self.raw.x, self.raw.y);
                    let (tlo, thi) = between(&times, i);
                    self.parted.key_drag = Some((curve, i, [t.clamp(tlo, thi), v]));
                }
            }
        }
        let mut y = y + h + 4.0;
        if !keys.is_empty() {
            let clear = Rect::new(x + w - 60.0, y, 60.0, 20.0);
            if self.button(canvas, clear, "Clear", ButtonStyle::Ghost) {
                self.clear_curve(curve);
            }
            canvas.text(
                x,
                y + 3.0,
                layout::SMALL_SIZE,
                &format!("{} keys", keys.len()),
                color::text_faint(),
            );
            y += 22.0;
        }
        y + 2.0
    }

    /// The colour over a particle's life: a bar with its keys under it.
    /// Click the bar to add a key, a key to pick it (its colour shows
    /// below), drag one to move it, double-click to remove it.
    #[allow(clippy::too_many_lines)]
    fn gradient_editor(
        &mut self,
        canvas: &mut Canvas,
        (x, w): (f32, f32),
        y: f32,
        e: &ParticleEmitter,
    ) -> f32 {
        let bar = Rect::new(x, y, w, 22.0);
        let marks = Rect::new(x - 6.0, y + 22.0, w + 12.0, 14.0);
        self.parted.gradient_rect = Some(bar);
        let plain = ParticleEmitter {
            fade_in: 0.0,
            fade_out: 0.0,
            opacity_curve: Vec::new(),
            ..e.clone()
        };
        if self.row_visible(bar) {
            // A checker under it, so alpha shows.
            let cells = (bar.w / 8.0).ceil() as usize;
            for i in 0..cells {
                #[allow(clippy::cast_precision_loss)]
                let cx = bar.x + i as f32 * 8.0;
                for row in 0..3u8 {
                    let dark = (i + usize::from(row)) % 2 == 0;
                    let c = if dark { 0.18 } else { 0.28 };
                    canvas.fill_rect(
                        cx,
                        bar.y + f32::from(row) * 8.0,
                        8.0_f32.min(bar.x + bar.w - cx),
                        8.0_f32.min(bar.h - f32::from(row) * 8.0),
                        rgba([c, c, c, 1.0]),
                    );
                }
            }
            let steps = 64;
            for i in 0..steps {
                let t = f32::from(i as u8) / f32::from(steps as u8);
                let c = plain.color_over_life(t + 0.5 / f32::from(steps as u8));
                canvas.fill_rect(
                    bar.x + t * bar.w,
                    bar.y,
                    bar.w / f32::from(steps as u8) + 0.5,
                    bar.h,
                    rgba(c),
                );
            }
            canvas.stroke_rounded(bar.x, bar.y, bar.w, bar.h, 2.0, color::border(), 1.0);
        }
        let to_x = |t: f32| bar.x + t.clamp(0.0, 1.0) * bar.w;
        let to_t =
            |px: f32| (((px - bar.x) / bar.w.max(1.0)).clamp(0.0, 1.0) * 100.0).round() / 100.0;
        let hover = if self.hot(marks) {
            e.gradient
                .iter()
                .position(|k| (to_x(k.0) - self.p.x).abs() < 6.0)
        } else {
            None
        };
        for (i, (t, c)) in e.gradient.iter().enumerate() {
            let kx = to_x(*t);
            let picked = self.parted.stop == Some(i);
            let edge = if picked || hover == Some(i) {
                color::text()
            } else {
                color::border()
            };
            canvas.fill_polygon(
                &[
                    (kx, marks.y),
                    (kx - 5.0, marks.y + 6.0),
                    (kx + 5.0, marks.y + 6.0),
                ],
                edge,
            );
            canvas.fill_rect(
                kx - 5.0,
                marks.y + 6.0,
                10.0,
                7.0,
                rgba([c[0], c[1], c[2], 1.0]),
            );
            if picked {
                canvas.stroke_rounded(
                    kx - 6.0,
                    marks.y + 5.0,
                    12.0,
                    9.0,
                    1.0,
                    color::accent(),
                    1.5,
                );
            }
        }
        if self.hot(bar) || self.hot(marks) {
            self.cursor = CursorHint::Pointer;
            self.tip(
                bar,
                "Click to add a colour key · drag a key to move it · double-click to remove",
            );
            if self.p.pressed {
                if let Some(intent) = self.commit_edit() {
                    self.out.push(intent);
                }
                match hover {
                    Some(i) if self.p.double_click => self.remove_gradient_key(i),
                    Some(i) => {
                        self.parted.stop = Some(i);
                        self.parted.stop_drag = Some((i, e.gradient[i].0));
                    }
                    None if self.hot(bar) => {
                        self.add_gradient_key(to_t(self.p.x));
                    }
                    None => {}
                }
            }
        }
        if let Some((i, _)) = self.parted.stop_drag {
            if self.raw.down {
                let times: Vec<f32> = e.gradient.iter().map(|k| k.0).collect();
                if i < times.len() {
                    let (lo, hi) = between(&times, i);
                    self.parted.stop_drag = Some((i, to_t(self.raw.x).clamp(lo, hi)));
                }
            }
        }
        let mut y = marks.y + marks.h + 6.0;
        match self
            .parted
            .stop
            .and_then(|i| e.gradient.get(i).map(|k| (i, *k)))
        {
            Some((i, (t, c))) => {
                Self::pe_label(canvas, x, y, &format!("Key at {}", num(t)));
                let sw = Rect::new(x + LABEL_W, y + 2.0, ROW_H - 8.0, ROW_H - 8.0);
                canvas.fill_rounded(sw.x, sw.y, sw.w, sw.h, 3.0, rgba(c));
                canvas.stroke_rounded(sw.x, sw.y, sw.w, sw.h, 3.0, color::border(), 1.0);
                let rw = 64.0;
                let field = Rect::new(
                    sw.x + sw.w + 6.0,
                    y,
                    w - LABEL_W - sw.w - 6.0 - rw - 4.0,
                    ROW_H - 4.0,
                );
                self.field_box(
                    canvas,
                    field,
                    EditTarget::PartProp(PartProp::GradientColour),
                    false,
                    &hex(c),
                    "",
                );
                let remove = Rect::new(x + w - rw, y, rw, ROW_H - 4.0);
                if self.button(canvas, remove, "Remove", ButtonStyle::Ghost) {
                    self.remove_gradient_key(i);
                }
                y += ROW_H;
            }
            None => {
                let note = if e.gradient.is_empty() {
                    "Start to End Color · click the bar to add keys"
                } else {
                    "Click a key to change its colour"
                };
                canvas.text_clipped(x, y, layout::SMALL_SIZE, note, color::text_faint(), w);
                y += 20.0;
            }
        }
        if !e.gradient.is_empty() {
            let clear = Rect::new(x + w - 60.0, y, 60.0, 20.0);
            if self.button(canvas, clear, "Clear", ButtonStyle::Ghost) {
                self.edit_particles(|e| e.gradient.clear());
                self.parted.stop = None;
            }
            y += 22.0;
        }
        y
    }

    /// The sub-emitters, two rows each, and Add.
    fn sub_emitter_rows(
        &mut self,
        canvas: &mut Canvas,
        (x, w): (f32, f32),
        y: f32,
        e: &ParticleEmitter,
    ) -> f32 {
        let mut y = y;
        for (i, sub) in e.sub_emitters.iter().enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            let i8 = i as u8;
            let card = Rect::new(x - 4.0, y - 2.0, w + 8.0, ROW_H * 2.0 + 4.0);
            if self.row_visible(card) {
                canvas.fill_rounded(card.x, card.y, card.w, card.h, 4.0, color::raised());
            }
            let on = Rect::new(x, y, 96.0, ROW_H - 4.0);
            if self.button(
                canvas,
                on,
                &format!("On {}", sub.on.label()),
                ButtonStyle::Normal,
            ) {
                self.cycle_sub_event(i);
            }
            self.tip(
                on,
                "When it fires: Birth, Death or Collision (click for the next)",
            );
            let remove = Rect::new(x + w - 24.0, y, 24.0, ROW_H - 4.0);
            let field = Rect::new(
                on.x + on.w + 4.0,
                y,
                remove.x - on.x - on.w - 8.0,
                ROW_H - 4.0,
            );
            self.field_box(
                canvas,
                field,
                EditTarget::PartProp(PartProp::Sub(i8, SubProp::Effect)),
                false,
                &sub.effect,
                "a preset or .particles file",
            );
            if let Err(err) = ParticleEmitter::effect(&sub.effect) {
                if self.row_visible(field) {
                    canvas.stroke_rounded(
                        field.x,
                        field.y,
                        field.w,
                        field.h,
                        layout::RADIUS,
                        color::danger(),
                        1.0,
                    );
                }
                self.tip(field, &err);
            }
            if self.button(canvas, remove, "×", ButtonStyle::Ghost) {
                self.remove_sub_emitter(i);
            }
            self.tip(remove, "Remove the sub-emitter");
            y += ROW_H;
            let third = (w - 8.0) / 3.0;
            Self::pe_label(canvas, x, y, "Count");
            let count = Rect::new(x + 46.0, y, third - 46.0, ROW_H - 4.0);
            self.field_box(
                canvas,
                count,
                EditTarget::PartProp(PartProp::Sub(i8, SubProp::Count)),
                true,
                &sub.count.to_string(),
                "",
            );
            self.tip(count, "Particles per burst (0: the effect's own)");
            let cx = x + third + 4.0;
            Self::pe_label(canvas, cx, y, "Chance");
            let chance = Rect::new(cx + 52.0, y, third - 52.0, ROW_H - 4.0);
            self.field_box(
                canvas,
                chance,
                EditTarget::PartProp(PartProp::Sub(i8, SubProp::Chance)),
                true,
                &num(sub.chance),
                "",
            );
            self.tip(chance, "The chance each event fires it, 0 to 1");
            let align = Rect::new(x + 2.0 * (third + 4.0), y, third, ROW_H - 4.0);
            let style = if sub.align {
                ButtonStyle::Active
            } else {
                ButtonStyle::Ghost
            };
            if self.button(canvas, align, "Align", style) {
                self.toggle_sub_align(i);
            }
            self.tip(align, "Fly along the particle's motion instead of up");
            y += ROW_H + 8.0;
        }
        let full = e.sub_emitters.len() >= MAX_SUB_EMITTERS;
        let add = Rect::new(x, y, 150.0, ROW_H - 4.0);
        let style = if full {
            ButtonStyle::Disabled
        } else {
            ButtonStyle::Normal
        };
        if self.button(canvas, add, "+ Add Sub-emitter", style) {
            self.add_sub_emitter();
        }
        self.tip(
            add,
            "A burst of another effect when a particle is born, dies or hits something",
        );
        y + ROW_H
    }

    fn particle_status(&mut self, canvas: &mut Canvas, r: Rect, path: &Path, idx: usize) {
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::surface());
        canvas.fill_rect(r.x, r.y, r.w, 1.0, color::border());
        let name = crate::files::display_name(path);
        let mut text = format!("particle effect \u{201c}{name}\u{201d}");
        if self.code.tabs.get(idx).is_some_and(|t| t.buf.dirty()) {
            text.push_str(" · unsaved (Ctrl+S)");
        }
        canvas.text_clipped(
            r.x + 10.0,
            r.y + 4.0,
            layout::SMALL_SIZE,
            &text,
            color::text_dim(),
            r.w - 20.0,
        );
    }

    fn particle_broken(&mut self, canvas: &mut Canvas, r: Rect, error: &str) {
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::viewport_bg());
        let w = (r.w - 80.0).clamp(200.0, 640.0);
        let x = r.x + (r.w - w) / 2.0;
        let mut y = r.y + 60.0;
        canvas.text_in(
            crate::canvas::Face::Medium,
            x,
            y,
            16.0,
            "This particle effect doesn't read",
            color::text(),
        );
        y += 30.0;
        for line in super::code_view::wrap(error, 80).iter().take(8) {
            canvas.text_clipped(x, y, layout::FONT_SIZE, line, color::danger(), w);
            y += 20.0;
        }
        y += 14.0;
        if self.button(
            canvas,
            Rect::new(x, y, 140.0, 30.0),
            "Fix it as Text",
            ButtonStyle::Accent,
        ) {
            self.set_particle_source(true);
        }
    }

    /// The bar above an effect shown as text.
    pub(super) fn particle_source_bar(&mut self, canvas: &mut Canvas, r: Rect) {
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::surface());
        canvas.fill_rect(r.x, r.y + r.h - 1.0, r.w, 1.0, color::border());
        canvas.text(
            r.x + 12.0,
            r.y + (r.h - layout::SMALL_SIZE) / 2.0 - 1.0,
            layout::SMALL_SIZE,
            "The particle effect as text",
            color::text_dim(),
        );
        if self.button(
            canvas,
            Rect::new(r.x + r.w - 128.0, r.y + 4.0, 120.0, r.h - 8.0),
            "Back to the Editor",
            ButtonStyle::Ghost,
        ) {
            self.set_particle_source(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Document;
    use crate::ui::{Intent, Pointer};

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oberon-parted-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(EFFECTS_DIR)).unwrap();
        dir
    }

    fn frame(ui: &mut Ui, canvas: &mut Canvas, doc: &Document, p: Pointer) -> Vec<Intent> {
        ui.frame(canvas, doc, p, None)
    }

    fn open(tag: &str) -> (PathBuf, Ui, Document, Canvas) {
        let dir = temp(tag);
        let path = dir.join("effects/boom.particles");
        create_effect(&path).unwrap();
        let mut ui = Ui::new();
        let doc = Document::new();
        let mut canvas = Canvas::new(1500, 1000);
        ui.open_code(&path, None);
        frame(&mut ui, &mut canvas, &doc, Pointer::default());
        (path, ui, doc, canvas)
    }

    #[test]
    fn an_effect_opens_in_the_editor_and_edits_round_trip_through_the_file() {
        let (path, mut ui, doc, mut canvas) = open("edit");
        assert!(is_particles_path(&path));
        assert!(ui.particle_editor_shown());
        let fire = ParticleEmitter::preset("fire").unwrap();
        assert_eq!(ui.particle_editor_emitter(), Some(fire.clone()));

        ui.commit_particle_prop(PartProp::Number("rate", 0), "12");
        ui.commit_particle_prop(PartProp::Number("lifetime", 1), "3");
        ui.commit_particle_prop(PartProp::Number("speed", 0), "lots");
        ui.commit_particle_prop(PartProp::Colour("color"), "#00ff00");
        ui.commit_particle_prop(PartProp::Number("cull_distance", 0), "90");
        ui.cycle_particle_choice("shape");
        ui.cycle_particle_choice("simulation");
        ui.toggle_particle_flag("lit");
        let e = ui.particle_editor_emitter().unwrap();
        assert!((e.rate - 12.0).abs() < 1e-6);
        assert!((e.lifetime[1] - 3.0).abs() < 1e-6);
        assert!(
            (e.lifetime[0] - fire.lifetime[0]).abs() < 1e-6,
            "the pair's other half"
        );
        assert_eq!(e.speed, fire.speed, "not a number: unchanged");
        assert_eq!(e.color, [0.0, 1.0, 0.0, 1.0]);
        assert!((e.cull_distance - 90.0).abs() < 1e-6);
        assert_ne!(e.shape, fire.shape);
        assert_eq!(e.simulation, ParticleSimulation::Cpu);
        assert_eq!(e.lit, !fire.lit);
        // The tab's text is the file's format.
        let text = ui.code.tabs[0].buf.text();
        assert_eq!(ParticleEmitter::from_ron(&text).unwrap(), e);
        // Undo goes back a step through the text.
        ui.code.tabs[0].buf.undo();
        frame(&mut ui, &mut canvas, &doc, Pointer::default());
        assert_eq!(ui.particle_editor_emitter().unwrap().lit, fire.lit);

        // A preset from the gallery replaces it, and the preview restarts.
        ui.apply_particle_preset("Waterfall");
        let e = ui.particle_editor_emitter().unwrap();
        assert_eq!(e.preset_name(), Some("Waterfall"));
        let req = ui.take_particle_preview_request(1.0).unwrap();
        assert!(req.restart && req.playing && req.width > 16);
        assert!(
            !ui.take_particle_preview_request(1.0).unwrap().restart,
            "once"
        );

        // The text view and back.
        ui.set_particle_source(true);
        assert!(!ui.particle_editor_shown());
        assert!(ui.take_particle_preview_request(1.0).is_none());
        ui.set_particle_source(false);
        assert!(ui.particle_editor_shown());
    }

    #[test]
    fn curves_gradients_and_sub_emitters_edit() {
        let (_, mut ui, doc, mut canvas) = open("curves");
        // Curves: keys stay in order and in their neighbours' span.
        ui.clear_curve(Curve::Size);
        assert_eq!(ui.add_curve_key(Curve::Size, 0.0, 0.0), Some(0));
        assert_eq!(ui.add_curve_key(Curve::Size, 1.0, 0.0), Some(1));
        assert_eq!(ui.add_curve_key(Curve::Size, 0.5, 1.0), Some(1));
        ui.move_curve_key(Curve::Size, 1, 2.0, 0.8);
        let e = ui.particle_editor_emitter().unwrap();
        assert_eq!(e.size_curve, vec![[0.0, 0.0], [1.0, 0.8], [1.0, 0.0]]);
        assert!(automata_scene::curve_problem(&e.size_curve).is_none());
        assert!((Curve::Size.value(&e, 1.0) - 0.0).abs() < 1e-6);
        ui.remove_curve_key(Curve::Size, 2);
        assert_eq!(ui.particle_editor_emitter().unwrap().size_curve.len(), 2);
        assert!(
            (Curve::Opacity.value(&e, 0.3) - 1.0).abs() < 1e-6,
            "no keys: 1"
        );
        for i in 0..40 {
            #[allow(clippy::cast_precision_loss)]
            ui.add_curve_key(Curve::Speed, i as f32 / 40.0, 1.0);
        }
        assert_eq!(
            ui.particle_editor_emitter().unwrap().speed_curve.len(),
            MAX_CURVE_KEYS
        );

        // Gradients: the first key in the middle keeps the start and end.
        let before = ui.particle_editor_emitter().unwrap();
        let mid = ui.add_gradient_key(0.5).unwrap();
        let e = ui.particle_editor_emitter().unwrap();
        assert_eq!(e.gradient.len(), 3);
        assert_eq!(mid, 1);
        assert_eq!(e.gradient[0], (0.0, before.color));
        assert_eq!(e.gradient[2], (1.0, before.color_end));
        ui.commit_particle_prop(PartProp::GradientColour, "#0000ff");
        assert_eq!(
            ui.particle_editor_emitter().unwrap().gradient[1].1,
            [0.0, 0.0, 1.0, 1.0]
        );
        ui.move_gradient_key(1, -3.0);
        assert!(ui.particle_editor_emitter().unwrap().gradient[1].0.abs() < 1e-6);
        ui.remove_gradient_key(0);
        let e = ui.particle_editor_emitter().unwrap();
        assert_eq!(e.gradient.len(), 2);
        assert!(automata_scene::gradient_problem(&e.gradient).is_none());

        // Sub-emitters.
        ui.add_sub_emitter();
        ui.commit_particle_prop(PartProp::Sub(0, SubProp::Effect), "sparks");
        ui.commit_particle_prop(PartProp::Sub(0, SubProp::Chance), "4");
        ui.commit_particle_prop(PartProp::Sub(0, SubProp::Count), "7");
        ui.cycle_sub_event(0);
        ui.toggle_sub_align(0);
        let sub = &ui.particle_editor_emitter().unwrap().sub_emitters[0];
        assert_eq!(sub.effect, "sparks");
        assert!((sub.chance - 1.0).abs() < 1e-6);
        assert_eq!(sub.count, 7);
        assert_ne!(sub.on, SubEmitterEvent::Death);
        assert!(sub.align);
        for _ in 0..12 {
            ui.add_sub_emitter();
        }
        assert_eq!(
            ui.particle_editor_emitter().unwrap().sub_emitters.len(),
            MAX_SUB_EMITTERS
        );
        ui.remove_sub_emitter(0);
        assert_eq!(
            ui.particle_editor_emitter().unwrap().sub_emitters.len(),
            MAX_SUB_EMITTERS - 1
        );
        // The floor: a height or none.
        ui.commit_particle_prop(PartProp::Floor, "0.5");
        assert_eq!(ui.particle_editor_emitter().unwrap().floor, Some(0.5));
        ui.commit_particle_prop(PartProp::Floor, "");
        assert_eq!(ui.particle_editor_emitter().unwrap().floor, None);
        // It all draws, overlay included.
        ui.set_particle_overlay(true);
        frame(&mut ui, &mut canvas, &doc, Pointer::default());
        assert_eq!(ui.parted.curve_rects.len(), 3);
        assert!(ui.parted.gradient_rect.is_some());
    }

    #[test]
    fn dragging_a_curve_key_previews_live_and_commits_once() {
        let (_, mut ui, doc, mut canvas) = open("drag");
        ui.clear_curve(Curve::Opacity);
        ui.add_curve_key(Curve::Opacity, 0.5, 0.5);
        // Scroll the props so the curve is in view: draw, find it.
        for _ in 0..3 {
            frame(&mut ui, &mut canvas, &doc, Pointer::default());
        }
        let r = ui
            .parted
            .curve_rects
            .iter()
            .find(|(c, _)| *c == Curve::Opacity)
            .map(|(_, r)| *r)
            .unwrap();
        // Bring it into view.
        ui.parted.props_scroll = (r.y - 200.0).max(0.0);
        frame(&mut ui, &mut canvas, &doc, Pointer::default());
        let r = ui
            .parted
            .curve_rects
            .iter()
            .find(|(c, _)| *c == Curve::Opacity)
            .map(|(_, r)| *r)
            .unwrap();
        let undo_before = ui.code.tabs[0].buf.undo_depth();
        let key = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        let press = Pointer {
            x: key.0,
            y: key.1,
            down: true,
            pressed: true,
            ..Pointer::default()
        };
        frame(&mut ui, &mut canvas, &doc, press);
        let hold = |x: f32, y: f32| Pointer {
            x,
            y,
            down: true,
            ..Pointer::default()
        };
        frame(&mut ui, &mut canvas, &doc, hold(key.0, r.y));
        frame(&mut ui, &mut canvas, &doc, hold(key.0, r.y));
        let live = ui.particle_editor_emitter().unwrap();
        assert!(
            (live.opacity_curve[0][1] - 1.0).abs() < 0.02,
            "{:?}",
            live.opacity_curve
        );
        assert_eq!(
            ui.code.tabs[0].buf.undo_depth(),
            undo_before,
            "not yet written"
        );
        frame(
            &mut ui,
            &mut canvas,
            &doc,
            Pointer {
                x: key.0,
                y: r.y,
                ..Pointer::default()
            },
        );
        frame(&mut ui, &mut canvas, &doc, Pointer::default());
        assert_eq!(
            ui.code.tabs[0].buf.undo_depth(),
            undo_before + 1,
            "one step"
        );
        let e = ui.particle_editor_emitter().unwrap();
        assert_eq!(e.opacity_curve.len(), 1);
        assert!((e.opacity_curve[0][1] - 1.0).abs() < 0.02);
    }

    #[test]
    fn the_preview_loops_without_a_gpu_and_feeds_the_overlay() {
        let (_, mut ui, _doc, _canvas) = open("preview");
        let mut viewport = crate::render::ViewportRenderer::new();
        let mut stats = PreviewStats::default();
        for _ in 0..30 {
            let req = ui.take_particle_preview_request(1.0).unwrap();
            let f = viewport.render_particles(
                None,
                &req.emitter,
                (req.width, req.height),
                1.0 / 30.0,
                (req.playing, req.restart),
            );
            assert!(f.image.is_none());
            ui.set_particle_preview(Some(f));
            stats = ui.particle_preview_stats();
        }
        assert!(stats.alive > 0 && !stats.on_gpu, "{stats:?}");
        assert_ne!(ui.parted.dots.len(), 0);
        // Held: the age stays.
        ui.set_particle_playing(false);
        let req = ui.take_particle_preview_request(1.0).unwrap();
        let f = viewport.render_particles(None, &req.emitter, (64, 64), 0.1, (req.playing, false));
        assert!((f.stats.age - stats.age).abs() < 1e-6);
        // Restart: from the beginning.
        ui.set_particle_playing(true);
        ui.restart_particle_preview();
        let req = ui.take_particle_preview_request(1.0).unwrap();
        let f = viewport.render_particles(None, &req.emitter, (64, 64), 0.02, (true, req.restart));
        assert!(f.stats.age < 0.05, "{}", f.stats.age);
    }
}
