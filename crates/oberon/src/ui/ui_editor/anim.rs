//! The UI editor's Animation section: a document's named animations,
//! their keys for the selected widget (or the whole screen), a playhead,
//! and a canvas preview.
//!
//! Keys are made by typing: pick a property and an ease, move the
//! playhead, type the value. The file is the source of truth, as for the
//! rest of the editor; every change is one undoable edit.

use std::collections::HashMap;
use std::time::Instant;

use super::super::menus::{MenuItem, UiAction};
use super::super::{ButtonStyle, LogLevel, Rect, Ui};
use super::{num, UiAnimAction, UiDocAction, UiProp, LABEL_W, ROW_H};
use crate::canvas::Canvas;
use crate::theme::{color, layout};
use crate::uidoc::{
    self, AnimValue, UiAnimation, UiDoc, UiKey, UiTrack, ANIM_EASES, ANIM_PROPERTIES, SCENE_TRACKS,
};

/// How many properties the Property menu lists: the widgets', then the
/// scene's.
const PROPERTY_COUNT: usize = ANIM_PROPERTIES.len() + SCENE_TRACKS.len();

/// The Property menu's `i`th entry: `(target prefix, property, takes a
/// name)`; a widget property's prefix is `""`.
fn property_entry(i: usize) -> (&'static str, &'static str, bool) {
    let i = i.min(PROPERTY_COUNT - 1);
    match i.checked_sub(ANIM_PROPERTIES.len()) {
        None => ("", ANIM_PROPERTIES[i], false),
        Some(j) => SCENE_TRACKS[j],
    }
}

/// How a key's value reads in the section.
fn shown_value(v: &AnimValue) -> String {
    match v {
        AnimValue::Number(n) => num(*n),
        AnimValue::Color(c) => super::hex(*c),
        AnimValue::Text(t) => format!("\u{201c}{t}\u{201d}"),
    }
}

/// How a widget is moved by the animation at the playhead (the script
/// API's animated props: offset, scale about its middle, opacity).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Fx {
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
    pub opacity: f32,
}

impl Default for Fx {
    fn default() -> Self {
        Self {
            dx: 0.0,
            dy: 0.0,
            scale: 1.0,
            opacity: 1.0,
        }
    }
}

/// Puts `anim` at `t` seconds on `view`: widgets' values and colours are
/// set; offsets, scale and opacity come back by widget name (`""`: the
/// whole screen) for [`place_fx`]. Rotation only shows in the game.
pub(super) fn apply_values(view: &mut UiDoc, anim: &UiAnimation, t: f32) -> HashMap<String, Fx> {
    let mut fx: HashMap<String, Fx> = HashMap::new();
    for (i, track) in anim.tracks.iter().enumerate() {
        let Some(value) = anim.sample_value(i, t) else {
            continue;
        };
        match track.property.as_str() {
            "value" | "color" => {
                let Some(path) = view.find(&track.target) else {
                    continue;
                };
                if let Some(n) = view.node_mut(&path) {
                    match value {
                        AnimValue::Color(c) => n.color = Some(c),
                        AnimValue::Number(v) if track.property == "value" => n.value = v,
                        AnimValue::Number(_) | AnimValue::Text(_) => {}
                    }
                }
            }
            _ if uidoc::is_scene_target(&track.target) => {}
            prop => {
                let e = fx.entry(track.target.clone()).or_default();
                let v = value.number();
                match prop {
                    "x" => e.dx = v,
                    "y" => e.dy = v,
                    "scale" => e.scale = v,
                    "opacity" => e.opacity = v.clamp(0.0, 1.0),
                    _ => {}
                }
            }
        }
    }
    fx
}

/// Moves laid-out widgets by the effects of [`apply_values`] (each
/// widget by its own and its layouts'), and gives each one's opacity by
/// path. `middle` is the screen's middle, what the whole screen scales
/// about.
pub(super) fn place_fx(
    placed: &mut [uidoc::Placed],
    view: &UiDoc,
    fx: &HashMap<String, Fx>,
    middle: (f32, f32),
) -> HashMap<Vec<usize>, f32> {
    let mut alpha = HashMap::new();
    if fx.is_empty() {
        return alpha;
    }
    let before: HashMap<Vec<usize>, [f32; 4]> =
        placed.iter().map(|p| (p.path.clone(), p.rect)).collect();
    for p in placed.iter_mut() {
        // The whole screen first, then the outermost layout in.
        let mut chain: Vec<(Fx, (f32, f32))> = Vec::new();
        if let Some(f) = fx.get("") {
            chain.push((*f, middle));
        }
        for depth in 1..=p.path.len() {
            let path = &p.path[..depth];
            let Some(node) = view.node(path) else {
                continue;
            };
            if node.name.is_empty() {
                continue;
            }
            if let (Some(f), Some(r)) = (fx.get(&node.name), before.get(path)) {
                chain.push((*f, (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)));
            }
        }
        let mut a = 1.0;
        for (f, (cx, cy)) in chain.iter().rev() {
            let [x, y, w, h] = p.rect;
            p.rect = [
                cx + (x - cx) * f.scale + f.dx,
                cy + (y - cy) * f.scale + f.dy,
                w * f.scale,
                h * f.scale,
            ];
            if let Some((tx, ty)) = p.text_at {
                p.text_at = Some((
                    cx + (tx - cx) * f.scale + f.dx,
                    cy + (ty - cy) * f.scale + f.dy,
                ));
            }
            p.text_size *= f.scale;
            a *= f.opacity;
        }
        if (a - 1.0).abs() > 1e-6 {
            alpha.insert(p.path.clone(), a);
        }
    }
    alpha
}

impl Ui {
    /// The animation the section shows, if the document has any.
    fn shown_anim<'a>(&self, doc: &'a UiDoc) -> Option<&'a UiAnimation> {
        doc.animations.get(
            self.uied
                .anim
                .shown
                .min(doc.animations.len().saturating_sub(1)),
        )
    }

    /// What keys go on: the selected widget's name, or `""` for the
    /// whole screen. `Err`: the selected widget has no name.
    fn anim_target(&self, doc: &UiDoc) -> Result<String, String> {
        match self.uied.selected.as_deref().and_then(|p| doc.node(p)) {
            None => Ok(String::new()),
            Some(n) if n.name.is_empty() => Err(format!(
                "Name this {} to animate it: animations find widgets by name",
                n.kind.label()
            )),
            Some(n) => Ok(n.name.clone()),
        }
    }

    /// Where a new key goes: its track's target and property, and whether
    /// its value is a name. Scene properties go on `@camera`, `@sound`,
    /// `@event` or `@entity/<the entity field>`, whatever is selected.
    fn key_track(&self, doc: &UiDoc) -> Result<(String, &'static str, bool), String> {
        let (prefix, prop, text) = property_entry(self.uied.anim.property);
        if prefix.is_empty() {
            return self.anim_target(doc).map(|t| (t, prop, false));
        }
        if prefix.ends_with('/') {
            let e = self.uied.anim.entity.trim();
            if e.is_empty() {
                return Err("Type the entity this key moves (Entity, above)".to_string());
            }
            return Ok((format!("{prefix}{e}"), prop, text));
        }
        Ok((prefix.to_string(), prop, text))
    }

    /// Moves the playhead while playing.
    pub(super) fn anim_tick(&mut self, doc: &UiDoc) {
        let Some((start, from)) = self.uied.anim.playing else {
            return;
        };
        let Some(anim) = self.shown_anim(doc) else {
            self.uied.anim.playing = None;
            return;
        };
        let dur = anim.duration();
        let mut t = from + start.elapsed().as_secs_f32();
        if dur <= 0.0 {
            t = 0.0;
            self.uied.anim.playing = None;
        } else if t >= dur {
            if anim.looping {
                t %= dur;
            } else {
                t = dur;
                self.uied.anim.playing = None;
            }
        }
        self.uied.anim.time = t;
    }

    /// The canvas preview: `view` at the playhead (values and colours),
    /// with the offsets to place afterwards. `None`: no preview.
    pub(super) fn anim_preview(&mut self, view: &mut UiDoc) -> Option<HashMap<String, Fx>> {
        self.anim_tick(view);
        if !self.uied.anim.preview {
            return None;
        }
        let anim = self.shown_anim(view)?.clone();
        Some(apply_values(view, &anim, self.uied.anim.time))
    }

    pub(super) fn ui_anim_action(&mut self, action: UiAnimAction) {
        match action {
            UiAnimAction::Select(i) => {
                self.uied.anim.shown = i;
                self.uied.anim.time = 0.0;
                self.uied.anim.playing = None;
            }
            UiAnimAction::New => {
                let mut shown = 0;
                self.edit_ui_doc(|doc, _| {
                    let mut n = doc.animations.len() + 1;
                    let mut name = if doc.animations.is_empty() {
                        "intro".to_string()
                    } else {
                        format!("anim{n}")
                    };
                    while doc.animations.iter().any(|a| a.name == name) {
                        n += 1;
                        name = format!("anim{n}");
                    }
                    doc.animations.push(UiAnimation {
                        name,
                        looping: false,
                        length: 0.0,
                        tracks: Vec::new(),
                    });
                    shown = doc.animations.len() - 1;
                });
                self.ui_anim_action(UiAnimAction::Select(shown));
            }
            UiAnimAction::Delete => {
                let i = self.uied.anim.shown;
                self.edit_ui_doc(|doc, _| {
                    if i < doc.animations.len() {
                        let gone = doc.animations.remove(i);
                        if doc.show_animation == gone.name {
                            doc.show_animation.clear();
                        }
                        if doc.hide_animation == gone.name {
                            doc.hide_animation.clear();
                        }
                    }
                });
                self.ui_anim_action(UiAnimAction::Select(i.saturating_sub(1)));
            }
            UiAnimAction::Property(i) => self.uied.anim.property = i.min(PROPERTY_COUNT - 1),
            UiAnimAction::Ease(i) => {
                let i = i.min(ANIM_EASES.len() - 1);
                self.uied.anim.ease = i;
                // The key at the playhead takes it too.
                let Some(doc) = self.ui_editor_doc().cloned() else {
                    return;
                };
                let Ok((target, prop, _)) = self.key_track(&doc) else {
                    return;
                };
                let (shown, t) = (self.uied.anim.shown, self.uied.anim.time);
                self.edit_ui_doc(|doc, _| {
                    let Some(anim) = doc.animations.get_mut(shown) else {
                        return;
                    };
                    let Some(ti) = anim.track(&target, prop) else {
                        return;
                    };
                    if let Some(key) = anim.tracks[ti]
                        .keys
                        .iter_mut()
                        .find(|k| (k.time - t).abs() < 1e-3)
                    {
                        key.ease = ease_field(i);
                    }
                });
            }
        }
    }

    pub(super) fn commit_ui_anim_prop(&mut self, prop: UiProp, text: &str) {
        let Some(doc) = self.ui_editor_doc().cloned() else {
            return;
        };
        let shown = self
            .uied
            .anim
            .shown
            .min(doc.animations.len().saturating_sub(1));
        match prop {
            UiProp::AnimTime => {
                let Some(t) = super::super::eval_number(text) else {
                    self.log(
                        LogLevel::Warn,
                        format!("\u{201c}{text}\u{201d} isn't a number"),
                    );
                    return;
                };
                self.uied.anim.time = t.max(0.0);
                self.uied.anim.playing = None;
                self.uied.anim.preview = true;
            }
            UiProp::AnimName => {
                let name = text.trim().to_string();
                if name.is_empty() {
                    return;
                }
                if doc
                    .animations
                    .iter()
                    .enumerate()
                    .any(|(i, a)| i != shown && a.name == name)
                {
                    self.log(
                        LogLevel::Warn,
                        format!("There's already an animation called {name}"),
                    );
                    return;
                }
                self.edit_ui_doc(|doc, _| {
                    let Some(anim) = doc.animations.get_mut(shown) else {
                        return;
                    };
                    let old = std::mem::replace(&mut anim.name, name.clone());
                    for slot in [&mut doc.show_animation, &mut doc.hide_animation] {
                        if *slot == old {
                            slot.clone_from(&name);
                        }
                    }
                });
            }
            UiProp::AnimLength => {
                let length = if text.trim().is_empty() {
                    Some(0.0)
                } else {
                    super::super::eval_number(text)
                };
                let Some(length) = length else {
                    self.log(
                        LogLevel::Warn,
                        format!("\u{201c}{text}\u{201d} isn't a number"),
                    );
                    return;
                };
                self.edit_ui_doc(|doc, _| {
                    if let Some(anim) = doc.animations.get_mut(shown) {
                        anim.length = length.max(0.0);
                    }
                });
            }
            UiProp::KeyValue => self.add_key(&doc, text),
            UiProp::SceneEntity => self.uied.anim.entity = text.trim().to_string(),
            _ => {}
        }
    }

    /// Types a key: the chosen property of the target at the playhead.
    fn add_key(&mut self, doc: &UiDoc, text: &str) {
        let (target, prop, takes_name) = match self.key_track(doc) {
            Ok(t) => t,
            Err(e) => {
                self.log(LogLevel::Warn, e);
                return;
            }
        };
        if text.trim().is_empty() {
            return;
        }
        let value = if takes_name {
            AnimValue::Text(text.trim().to_string())
        } else if prop == "visible" {
            match text.trim().to_ascii_lowercase().as_str() {
                "1" | "on" | "yes" | "true" | "shown" => AnimValue::Number(1.0),
                "0" | "off" | "no" | "false" | "hidden" => AnimValue::Number(0.0),
                other => match super::super::eval_number(other) {
                    Some(v) => AnimValue::Number(if v > 0.5 { 1.0 } else { 0.0 }),
                    None => {
                        self.log(
                            LogLevel::Warn,
                            format!("\u{201c}{text}\u{201d}: type 1 (shown) or 0 (hidden)"),
                        );
                        return;
                    }
                },
            }
        } else if prop == "color" {
            match super::super::picker::parse_hex(text.trim()) {
                Some(c) => AnimValue::Color(c),
                None => {
                    self.log(
                        LogLevel::Warn,
                        format!("\u{201c}{text}\u{201d} isn't a colour: try #ff8800"),
                    );
                    return;
                }
            }
        } else {
            match super::super::eval_number(text.trim()) {
                Some(v) => AnimValue::Number(v),
                None => {
                    self.log(
                        LogLevel::Warn,
                        format!("\u{201c}{text}\u{201d} isn't a number"),
                    );
                    return;
                }
            }
        };
        if doc.animations.is_empty() {
            self.ui_anim_action(UiAnimAction::New);
        }
        let shown = self.uied.anim.shown;
        let t = (self.uied.anim.time * 1000.0).round() / 1000.0;
        let ease = ease_field(self.uied.anim.ease);
        self.edit_ui_doc(|doc, _| {
            let Some(anim) = doc.animations.get_mut(shown) else {
                return;
            };
            let ti = anim.track(&target, prop).unwrap_or_else(|| {
                anim.tracks.push(UiTrack {
                    target: target.clone(),
                    property: prop.to_string(),
                    keys: Vec::new(),
                });
                anim.tracks.len() - 1
            });
            let keys = &mut anim.tracks[ti].keys;
            if let Some(key) = keys.iter_mut().find(|k| (k.time - t).abs() < 1e-3) {
                key.value = value;
                key.ease = ease;
            } else {
                keys.push(UiKey {
                    time: t,
                    value,
                    ease,
                });
                keys.sort_by(|a, b| a.time.total_cmp(&b.time));
            }
        });
        self.uied.anim.preview = true;
    }

    fn delete_key(&mut self, track: usize, key: usize) {
        let shown = self.uied.anim.shown;
        self.edit_ui_doc(|doc, _| {
            let Some(anim) = doc.animations.get_mut(shown) else {
                return;
            };
            let Some(t) = anim.tracks.get_mut(track) else {
                return;
            };
            if key < t.keys.len() {
                t.keys.remove(key);
            }
            if t.keys.is_empty() {
                anim.tracks.remove(track);
            }
        });
    }

    /// The Animation section at the bottom of the properties panel.
    #[allow(clippy::too_many_lines)]
    pub(super) fn anim_section(
        &mut self,
        canvas: &mut Canvas,
        x: f32,
        y: f32,
        w: f32,
        doc: &UiDoc,
    ) -> f32 {
        let mut y = self.section_head(canvas, x, y, "Animation");
        if doc.animations.is_empty() {
            for line in [
                "Animations move widgets: offsets, scale,",
                "rotation, opacity, values and colours.",
            ] {
                canvas.text_clipped(x, y + 2.0, layout::SMALL_SIZE, line, color::text_faint(), w);
                y += 16.0;
            }
            let b = Rect::new(x, y + 4.0, w, ROW_H - 4.0);
            if self.button(canvas, b, "+ New animation", ButtonStyle::Normal) {
                self.ui_anim_action(UiAnimAction::New);
            }
            return y + ROW_H + 4.0;
        }
        let shown = self.uied.anim.shown.min(doc.animations.len() - 1);
        self.uied.anim.shown = shown;
        let anim = doc.animations[shown].clone();
        let (ny, clicked) = self.prop_menu(canvas, x, y, w, "Animation", &anim.name);
        if clicked {
            let mut items: Vec<MenuItem> = doc
                .animations
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    MenuItem::ui(
                        format!("{}  ({}s)", a.name, num(a.duration())),
                        "",
                        UiAction::UiDoc(UiDocAction::Anim(UiAnimAction::Select(i))),
                        true,
                    )
                })
                .collect();
            items.push(MenuItem::ui(
                "+ New animation",
                "",
                UiAction::UiDoc(UiDocAction::Anim(UiAnimAction::New)),
                true,
            ));
            items.push(MenuItem::ui(
                format!("Delete {}", anim.name),
                "",
                UiAction::UiDoc(UiDocAction::Anim(UiAnimAction::Delete)),
                true,
            ));
            self.open_menu(x + LABEL_W, ny, items);
        }
        y = ny;
        y = self.prop_field(canvas, x, y, w, "Name", UiProp::AnimName, &anim.name, "");
        let length = if anim.length > 0.0 {
            num(anim.length)
        } else {
            String::new()
        };
        y = self.prop_field(
            canvas,
            x,
            y,
            w,
            "Length",
            UiProp::AnimLength,
            &length,
            &format!("{}s (last key)", num(anim.duration())),
        );
        let (ny, clicked) = self.prop_check(canvas, x, y, w, "Loops", anim.looping);
        y = ny;
        if clicked {
            self.edit_ui_doc(|d, _| {
                if let Some(a) = d.animations.get_mut(shown) {
                    a.looping = !a.looping;
                }
            });
        }
        let on_show = doc.show_animation == anim.name;
        let (ny, clicked) = self.prop_check(canvas, x, y, w, "On show", on_show);
        y = ny;
        if clicked {
            let name = if on_show {
                String::new()
            } else {
                anim.name.clone()
            };
            self.edit_ui_doc(|d, _| d.show_animation = name);
        }
        let on_hide = doc.hide_animation == anim.name;
        let (ny, clicked) = self.prop_check(canvas, x, y, w, "On hide", on_hide);
        y = ny;
        if clicked {
            let name = if on_hide {
                String::new()
            } else {
                anim.name.clone()
            };
            self.edit_ui_doc(|d, _| d.hide_animation = name);
        }

        // Playhead.
        let playing = self.uied.anim.playing.is_some();
        let b = Rect::new(x, y, LABEL_W - 8.0, ROW_H - 4.0);
        let label = if playing { "■ Stop" } else { "▶ Play" };
        if self.button(canvas, b, label, ButtonStyle::Normal) {
            if playing {
                self.uied.anim.playing = None;
            } else {
                let from = if self.uied.anim.time >= anim.duration() - 1e-4 {
                    0.0
                } else {
                    self.uied.anim.time
                };
                self.uied.anim.playing = Some((Instant::now(), from));
                self.uied.anim.preview = true;
            }
        }
        let field = Rect::new(x + LABEL_W, y, w - LABEL_W, ROW_H - 4.0);
        self.text_box(
            canvas,
            field,
            UiProp::AnimTime,
            &format!("{:.2}", self.uied.anim.time),
            "",
        );
        y += ROW_H;
        // The timeline: keys of every track, the target's bright.
        let target = self.key_track(doc).map(|t| t.0);
        let bar = Rect::new(x, y + 2.0, w, 14.0);
        canvas.fill_rounded(bar.x, bar.y, bar.w, bar.h, 3.0, color::field());
        let dur = anim.duration().max(0.001);
        for track in &anim.tracks {
            let mine = target.as_deref().is_ok_and(|t| *t == track.target);
            for key in &track.keys {
                let kx = bar.x + 4.0 + (bar.w - 8.0) * (key.time / dur).clamp(0.0, 1.0);
                let c = if mine {
                    color::accent()
                } else {
                    color::text_faint()
                };
                canvas.fill_polygon(
                    &[
                        (kx, bar.y + 2.0),
                        (kx + 4.0, bar.y + 7.0),
                        (kx, bar.y + 12.0),
                        (kx - 4.0, bar.y + 7.0),
                    ],
                    c,
                );
            }
        }
        let hx = bar.x + 4.0 + (bar.w - 8.0) * (self.uied.anim.time / dur).clamp(0.0, 1.0);
        canvas.fill_rect(hx - 1.0, bar.y - 2.0, 2.0, bar.h + 4.0, color::warn());
        if self.hot(bar) && self.p.down && self.menu.is_none() {
            self.uied.anim.time = ((self.p.x - bar.x - 4.0) / (bar.w - 8.0)).clamp(0.0, 1.0) * dur;
            self.uied.anim.playing = None;
            self.uied.anim.preview = true;
        }
        y += 22.0;
        let (ny, clicked) = self.prop_check(canvas, x, y, w, "Preview", self.uied.anim.preview);
        y = ny;
        if clicked {
            self.uied.anim.preview = !self.uied.anim.preview;
            self.uied.anim.playing = None;
        }

        // Keys of the target.
        let target = match target {
            Ok(t) => t,
            Err(e) => {
                canvas.text_clipped(x, y + 4.0, layout::SMALL_SIZE, &e, color::warn(), w);
                return y + ROW_H;
            }
        };
        let who = if target.is_empty() {
            "Keys: the whole screen".to_string()
        } else if uidoc::is_scene_target(&target) {
            format!("Scene keys: {target}")
        } else {
            format!("Keys: {target}")
        };
        canvas.text_clipped(x, y + 4.0, layout::SMALL_SIZE, &who, color::text_dim(), w);
        y += 20.0;
        let mut delete = None;
        for (ti, track) in anim.tracks.iter().enumerate() {
            if track.target != target {
                continue;
            }
            for (ki, key) in track.keys.iter().enumerate() {
                let row = Rect::new(x, y, w - 26.0, ROW_H - 6.0);
                let at = (key.time - self.uied.anim.time).abs() < 1e-3;
                if at {
                    canvas.fill_rounded(row.x, row.y, row.w, row.h, 3.0, color::select());
                } else if self.hot(row) {
                    canvas.fill_rounded(row.x, row.y, row.w, row.h, 3.0, color::hover());
                }
                let value = shown_value(&key.value);
                let ease = if key.ease.is_empty() {
                    "linear"
                } else {
                    key.ease.as_str()
                };
                canvas.text_clipped(
                    row.x + 6.0,
                    row.y + 3.0,
                    layout::SMALL_SIZE,
                    &format!("{:.2}s  {}  {value}  · {ease}", key.time, track.property),
                    color::text(),
                    row.w - 8.0,
                );
                if self.hot(row) && self.p.pressed && self.menu.is_none() {
                    self.uied.anim.time = key.time;
                    self.uied.anim.playing = None;
                    self.uied.anim.preview = true;
                    if let Some(p) = (0..PROPERTY_COUNT).find(|&i| {
                        let (prefix, prop, _) = property_entry(i);
                        prop == track.property
                            && (prefix.is_empty() != uidoc::is_scene_target(&track.target))
                            && track.target.starts_with(prefix)
                    }) {
                        self.uied.anim.property = p;
                    }
                }
                let del = Rect::new(x + w - 22.0, y, 22.0, ROW_H - 6.0);
                if self.button(canvas, del, "✕", ButtonStyle::Ghost) {
                    delete = Some((ti, ki));
                }
                y += ROW_H - 4.0;
            }
        }
        if let Some((ti, ki)) = delete {
            self.delete_key(ti, ki);
        }

        // A new key.
        y += 4.0;
        let (prefix, prop, _) = property_entry(self.uied.anim.property);
        let label = if prefix.is_empty() {
            prop.to_string()
        } else {
            format!("{} {prop}", prefix.trim_end_matches('/'))
        };
        let (ny, clicked) = self.prop_menu(canvas, x, y, w, "Property", &label);
        if clicked {
            let hints = [
                "offset right",
                "offset down",
                "about its middle",
                "degrees, clockwise",
                "0 to 1",
                "the widget's value",
                "#rrggbb",
                "cut to an entity's view",
                "degrees",
                "a sound file",
                "screen.fired(name)",
                "an entity's clip",
                "1 shown, 0 hidden",
            ];
            let items = (0..PROPERTY_COUNT)
                .zip(hints)
                .map(|(i, h)| {
                    let (prefix, p, _) = property_entry(i);
                    let name = if prefix.is_empty() {
                        p.to_string()
                    } else {
                        format!("{} {p}", prefix.trim_end_matches('/'))
                    };
                    MenuItem::ui(
                        name,
                        h,
                        UiAction::UiDoc(UiDocAction::Anim(UiAnimAction::Property(i))),
                        true,
                    )
                })
                .collect();
            self.open_menu(x + LABEL_W, ny, items);
        }
        y = ny;
        if prefix.ends_with('/') {
            let entity = self.uied.anim.entity.clone();
            y = self.prop_field(
                canvas,
                x,
                y,
                w,
                "Entity",
                UiProp::SceneEntity,
                &entity,
                "its name",
            );
        }
        let ease = ANIM_EASES[self.uied.anim.ease.min(ANIM_EASES.len() - 1)];
        let (ny, clicked) = self.prop_menu(canvas, x, y, w, "Ease", ease);
        if clicked {
            let items = ANIM_EASES
                .iter()
                .enumerate()
                .map(|(i, e)| {
                    MenuItem::ui(
                        *e,
                        "",
                        UiAction::UiDoc(UiDocAction::Anim(UiAnimAction::Ease(i))),
                        true,
                    )
                })
                .collect();
            self.open_menu(x + LABEL_W, ny, items);
        }
        y = ny;
        let ti = anim.track(&target, prop);
        let at_key = ti.and_then(|ti| {
            anim.tracks[ti]
                .keys
                .iter()
                .find(|k| (k.time - self.uied.anim.time).abs() < 1e-3)
        });
        let current = at_key.map(|k| shown_value(&k.value)).unwrap_or_default();
        let hint = ti
            .and_then(|ti| anim.sample_value(ti, self.uied.anim.time))
            .map_or_else(|| "type a value".to_string(), |v| shown_value(&v));
        y = self.prop_field(
            canvas,
            x,
            y,
            w,
            &format!("At {:.2}s", self.uied.anim.time),
            UiProp::KeyValue,
            &current,
            &hint,
        );
        canvas.text_clipped(
            x,
            y,
            layout::SMALL_SIZE,
            &format!("ctx.ui.screen(name).play(\"{}\")", anim.name),
            color::accent_soft(),
            w,
        );
        y + ROW_H
    }
}

/// How a key stores ease `i` (linear is left out of the file).
fn ease_field(i: usize) -> String {
    match ANIM_EASES.get(i) {
        None | Some(&"linear") => String::new(),
        Some(e) => (*e).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uidoc::{Frame, NodeKind, UiNode};

    fn doc() -> UiDoc {
        UiDoc::parse(
            r#"(nodes: [
                (kind: Column, name: "menu", x: 100.0, y: 100.0, width: Some(200.0), children: [
                    (kind: Button, name: "play", text: "Play", height: Some(40.0)),
                    (kind: Progress, name: "bar", value: 0.2),
                ]),
            ], animations: [
                (name: "intro", tracks: [
                    (target: "menu", property: "y", keys: [(time: 0.0, value: -50.0), (time: 1.0, value: 0.0)]),
                    (target: "play", property: "opacity", keys: [(time: 0.0, value: 0.0), (time: 1.0, value: 1.0)]),
                    (target: "bar", property: "value", keys: [(time: 0.0, value: 0.0), (time: 1.0, value: 1.0)]),
                    (target: "bar", property: "color", keys: [(time: 0.0, value: (1.0, 0.0, 0.0, 1.0)), (time: 1.0, value: (0.0, 0.0, 1.0, 1.0))]),
                    (property: "scale", keys: [(time: 0.0, value: 2.0)]),
                ]),
            ])"#,
        )
        .unwrap()
    }

    #[test]
    fn the_preview_moves_fades_and_sets_values_like_the_game() {
        let base = doc();
        let mut view = base.clone();
        let anim = base.animations[0].clone();
        let fx = apply_values(&mut view, &anim, 0.5);
        let bar = view.node(&[0, 1]).unwrap();
        assert!((bar.value - 0.5).abs() < 1e-6);
        assert_eq!(bar.color, Some([0.5, 0.0, 0.5, 1.0]));
        assert!((fx["menu"].dy + 25.0).abs() < 1e-4);
        assert!((fx["play"].opacity - 0.5).abs() < 1e-4);
        assert!((fx[""].scale - 2.0).abs() < 1e-6);

        // Without the whole-screen scale: the column and what's in it move
        // 25 up; only the button fades.
        let mut fx = fx;
        fx.remove("");
        let frame = Frame::new(&view, (1280.0, 720.0));
        let still = uidoc::layout(&view, &frame);
        let mut moved = still.clone();
        let alpha = place_fx(&mut moved, &view, &fx, (640.0, 360.0));
        for (a, b) in still.iter().zip(&moved) {
            assert!(
                (b.rect[1] - (a.rect[1] - 25.0)).abs() < 1e-3,
                "{:?}",
                b.path
            );
            assert!((b.rect[0] - a.rect[0]).abs() < 1e-3);
        }
        assert_eq!(alpha.get(&vec![0, 0]).copied(), Some(0.5));
        assert!(!alpha.contains_key(&vec![0, 1]));

        // The whole screen at twice the size, about its middle.
        let mut big = still.clone();
        let only: HashMap<String, Fx> = [(
            String::new(),
            Fx {
                scale: 2.0,
                ..Fx::default()
            },
        )]
        .into();
        place_fx(&mut big, &view, &only, (640.0, 360.0));
        let (a, b) = (&still[0].rect, &big[0].rect);
        assert!((b[2] - a[2] * 2.0).abs() < 1e-3);
        assert!((b[0] - (640.0 + (a[0] - 640.0) * 2.0)).abs() < 1e-3);
        let _ = UiNode::new(NodeKind::Custom);
    }

    #[test]
    fn eases_are_stored_without_linear() {
        assert_eq!(ease_field(0), "");
        assert_eq!(
            ease_field(ANIM_EASES.iter().position(|e| *e == "out_cubic").unwrap()),
            "out_cubic"
        );
        assert_eq!(ease_field(999), "");
    }
}
