//! Studio's controls, immediate mode: each call draws a control and says
//! what the user did with it this frame.
//!
//! Text fields keep their editing state in [`Widgets`] between frames;
//! everything else is redrawn from the document every frame.

use oberon::canvas::{Canvas, Face};
use oberon::code::clipboard::Clipboard;
use tiny_skia::Color;

use crate::input::{Button, Input, Key};
use crate::theme::{self, color, size};

/// A rectangle in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct R {
    /// Left.
    pub x: f32,
    /// Top.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl R {
    /// A rectangle.
    #[must_use]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Whether `p` is inside.
    #[must_use]
    pub fn contains(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.0 < self.x + self.w && p.1 >= self.y && p.1 < self.y + self.h
    }

    /// Smaller by `d` on every side.
    #[must_use]
    pub fn inset(&self, d: f32) -> Self {
        Self::new(
            self.x + d,
            self.y + d,
            (self.w - 2.0 * d).max(0.0),
            (self.h - 2.0 * d).max(0.0),
        )
    }

    /// The right edge.
    #[must_use]
    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    /// The bottom edge.
    #[must_use]
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    /// The middle.
    #[must_use]
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// The box spanning two corners, in any order.
    #[must_use]
    pub fn from_corners(a: (f32, f32), b: (f32, f32)) -> Self {
        Self::new(
            a.0.min(b.0),
            a.1.min(b.1),
            (a.0 - b.0).abs(),
            (a.1 - b.1).abs(),
        )
    }

    /// Whether the two overlap.
    #[must_use]
    pub fn overlaps(&self, o: &Self) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
}

/// A control's identity across frames.
pub type Id = u64;

/// The id of the control called `name`.
#[must_use]
pub fn id(name: &str) -> Id {
    // FNV-1a.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// The id of the `i`th control called `name`.
#[must_use]
pub fn idx(name: &str, i: usize) -> Id {
    id(name) ^ (i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

/// A text field being typed in.
#[derive(Debug, Clone)]
pub struct TextEdit {
    /// The field.
    pub id: Id,
    /// What's typed so far.
    pub text: String,
    /// The caret, in characters.
    pub cursor: usize,
    /// The other end of the selection, in characters.
    pub anchor: usize,
}

impl TextEdit {
    fn new(id: Id, text: &str) -> Self {
        let n = text.chars().count();
        Self {
            id,
            text: text.to_string(),
            cursor: n,
            anchor: 0,
        }
    }

    fn byte(&self, ch: usize) -> usize {
        self.text
            .char_indices()
            .nth(ch)
            .map_or(self.text.len(), |(b, _)| b)
    }

    fn selection(&self) -> (usize, usize) {
        (self.cursor.min(self.anchor), self.cursor.max(self.anchor))
    }

    fn delete_selection(&mut self) -> bool {
        let (a, b) = self.selection();
        if a == b {
            return false;
        }
        let (ba, bb) = (self.byte(a), self.byte(b));
        self.text.replace_range(ba..bb, "");
        self.cursor = a;
        self.anchor = a;
        true
    }

    fn insert(&mut self, s: &str) {
        self.delete_selection();
        let b = self.byte(self.cursor);
        self.text.insert_str(b, s);
        self.cursor += s.chars().count();
        self.anchor = self.cursor;
    }

    /// Applies this frame's typing; returns what ended the edit, if
    /// anything did.
    fn type_in(&mut self, input: &Input, clip: &mut Clipboard, multiline: bool) -> Option<End> {
        for key in &input.keys {
            match key {
                Key::Enter if multiline && input.mods.shift => self.insert("\n"),
                Key::Enter => return Some(End::Commit),
                Key::Tab => return Some(End::Commit),
                Key::Escape => return Some(End::Cancel),
                Key::Backspace => {
                    if !self.delete_selection() && self.cursor > 0 {
                        self.anchor = self.cursor - 1;
                        self.delete_selection();
                    }
                }
                Key::Delete => {
                    if !self.delete_selection() && self.cursor < self.text.chars().count() {
                        self.anchor = self.cursor + 1;
                        self.delete_selection();
                    }
                }
                Key::Left => {
                    self.cursor = self.cursor.saturating_sub(1);
                    if !input.mods.shift {
                        self.anchor = self.cursor;
                    }
                }
                Key::Right => {
                    self.cursor = (self.cursor + 1).min(self.text.chars().count());
                    if !input.mods.shift {
                        self.anchor = self.cursor;
                    }
                }
                Key::Home => {
                    self.cursor = 0;
                    if !input.mods.shift {
                        self.anchor = 0;
                    }
                }
                Key::End => {
                    self.cursor = self.text.chars().count();
                    if !input.mods.shift {
                        self.anchor = self.cursor;
                    }
                }
                Key::Char('a') if input.mods.ctrl => {
                    self.anchor = 0;
                    self.cursor = self.text.chars().count();
                }
                Key::Char('c' | 'x') if input.mods.ctrl => {
                    let (a, b) = self.selection();
                    let picked: String = self.text.chars().skip(a).take(b - a).collect();
                    if !picked.is_empty() {
                        clip.set(&picked);
                    }
                    if *key == Key::Char('x') {
                        self.delete_selection();
                    }
                }
                Key::Char('v') if input.mods.ctrl => {
                    let pasted = clip.get();
                    let pasted = if multiline {
                        pasted
                    } else {
                        pasted.replace(['\n', '\r'], " ")
                    };
                    self.insert(&pasted);
                }
                _ => {}
            }
        }
        if !input.mods.ctrl {
            let typed: String = input.text.chars().filter(|c| !c.is_control()).collect();
            if !typed.is_empty() {
                self.insert(&typed);
            }
        }
        None
    }
}

/// How a text edit ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Commit,
    Cancel,
}

/// A number dragged on a field's label.
#[derive(Debug, Clone, Copy)]
struct Scrub {
    id: Id,
    x0: f32,
    v0: f32,
    moved: bool,
}

/// Controls' state kept between frames.
#[derive(Default)]
pub struct Widgets {
    /// The text field being typed in.
    pub edit: Option<TextEdit>,
    scrub: Option<Scrub>,
    /// A slider-like control holding the mouse.
    pub active: Option<Id>,
    /// The mouse belongs to something drawn on top (a popup): controls
    /// underneath neither hover nor click.
    pub blocked: bool,
    /// A control took this frame's click.
    pub took_click: bool,
    /// The system clipboard.
    pub clipboard: Clipboard,
}

impl Widgets {
    /// Starts typing in field `fid` (its text all selected).
    pub fn start_edit(&mut self, fid: Id, text: &str) {
        self.edit = Some(TextEdit::new(fid, text));
    }

    /// Whether a text field is being typed in (shortcuts wait).
    #[must_use]
    pub fn typing(&self) -> bool {
        self.edit.is_some()
    }

    /// Starts a frame: nothing has taken the click yet.
    pub fn begin_frame(&mut self) {
        self.took_click = false;
        self.blocked = false;
    }
}

impl std::fmt::Debug for Widgets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Widgets")
            .field("edit", &self.edit)
            .finish_non_exhaustive()
    }
}

/// What a number field did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Num {
    /// A new value (typed, or dragged on the label).
    Set(f32),
    /// Emptied: back to automatic.
    Clear,
}

/// The canvas, this frame's input and the controls' state.
pub struct Ctx<'a> {
    /// Where everything is drawn.
    pub canvas: &'a mut Canvas,
    /// This frame's input.
    pub input: &'a Input,
    /// The controls' state.
    pub w: &'a mut Widgets,
}

/// `c` with alpha `a` (0 to 255).
#[must_use]
pub fn alpha(c: Color, a: u8) -> Color {
    let c = c.to_color_u8();
    Color::from_rgba8(c.red(), c.green(), c.blue(), a)
}

/// A colour from sRGB floats.
#[must_use]
pub fn rgba(c: [f32; 4]) -> Color {
    Color::from_rgba(
        c[0].clamp(0.0, 1.0),
        c[1].clamp(0.0, 1.0),
        c[2].clamp(0.0, 1.0),
        c[3].clamp(0.0, 1.0),
    )
    .unwrap_or(Color::BLACK)
}

impl Ctx<'_> {
    /// Whether the mouse is over `r` (and nothing on top has it).
    #[must_use]
    pub fn hover(&self, r: R) -> bool {
        !self.w.blocked && self.w.active.is_none() && r.contains(self.input.mouse)
    }

    /// Whether `r` was clicked this frame (left press over it).
    pub fn clicked(&mut self, r: R) -> bool {
        if self.hover(r) && self.input.pressed(Button::Left) && !self.w.took_click {
            self.w.took_click = true;
            return true;
        }
        false
    }

    /// Whether `r` was right-clicked this frame.
    pub fn right_clicked(&mut self, r: R) -> bool {
        self.hover(r) && self.input.pressed(Button::Right)
    }

    /// Text with its middle at `cy`.
    pub fn text(&mut self, x: f32, cy: f32, size: f32, text: &str, c: Color) -> f32 {
        self.canvas.text(x, cy - size * 0.62, size, text, c)
    }

    /// Text cut to `max_w` with an ellipsis.
    pub fn text_fit(&mut self, x: f32, cy: f32, size: f32, text: &str, c: Color, max_w: f32) {
        if max_w > 4.0 {
            self.canvas
                .text_clipped(x, cy - size * 0.62, size, text, c, max_w);
        }
    }

    /// Medium-weight text (titles).
    pub fn title(&mut self, x: f32, cy: f32, size: f32, text: &str, c: Color) -> f32 {
        let old = self.canvas.set_face(Face::Medium);
        let w = self.text(x, cy, size, text, c);
        self.canvas.set_face(old);
        w
    }

    /// The width of `text` at `size`.
    pub fn measure(&mut self, size: f32, text: &str) -> f32 {
        self.canvas.measure_text(size, text)
    }

    /// A flat button with a label; true when clicked.
    pub fn button(&mut self, r: R, label: &str, primary: bool) -> bool {
        let hot = self.hover(r);
        let (fill, text) = if primary {
            (
                if hot {
                    color::accent_soft()
                } else {
                    color::accent()
                },
                color::on_accent(),
            )
        } else {
            (
                if hot { color::hover() } else { color::raised() },
                color::text(),
            )
        };
        self.canvas.fill_rounded(r.x, r.y, r.w, r.h, 5.0, fill);
        let tw = self.measure(size::TEXT, label);
        self.text(
            r.x + (r.w - tw) / 2.0,
            r.y + r.h / 2.0,
            size::TEXT,
            label,
            text,
        );
        self.clicked(r)
    }

    /// A square icon button; `on` draws it pressed.
    pub fn icon_button(&mut self, r: R, icon: Icon, on: bool) -> bool {
        let hot = self.hover(r);
        if on {
            self.canvas
                .fill_rounded(r.x, r.y, r.w, r.h, 5.0, color::accent());
        } else if hot {
            self.canvas
                .fill_rounded(r.x, r.y, r.w, r.h, 5.0, color::hover());
        }
        let c = if on {
            color::on_accent()
        } else {
            color::text()
        };
        draw_icon(self.canvas, icon, r.center(), c);
        self.clicked(r)
    }

    /// A one-line text field. Returns the new text when an edit is
    /// committed (Enter, Tab, or a click elsewhere).
    pub fn text_field(&mut self, fid: Id, r: R, value: &str, placeholder: &str) -> Option<String> {
        self.edit_box(fid, r, value, placeholder, false, true)
    }

    /// A text field's editing and drawing; `framed` draws its box.
    fn edit_box(
        &mut self,
        fid: Id,
        r: R,
        value: &str,
        placeholder: &str,
        multiline: bool,
        framed: bool,
    ) -> Option<String> {
        let editing = self.w.edit.as_ref().is_some_and(|e| e.id == fid);
        let hot = self.hover(r);
        let mut out = None;
        if editing {
            // A click outside commits.
            if self.input.pressed(Button::Left) && !r.contains(self.input.mouse) {
                out = self.w.edit.take().map(|e| e.text);
            } else {
                let Widgets {
                    edit, clipboard, ..
                } = &mut *self.w;
                if let Some(e) = edit.as_mut() {
                    match e.type_in(self.input, clipboard, multiline) {
                        Some(End::Commit) => out = self.w.edit.take().map(|e| e.text),
                        Some(End::Cancel) => self.w.edit = None,
                        None => {}
                    }
                }
            }
        } else if self.clicked(r) {
            self.w.edit = Some(TextEdit::new(fid, value));
        }
        let editing = self.w.edit.as_ref().is_some_and(|e| e.id == fid);
        if framed {
            let border = if editing {
                theme::select()
            } else if hot {
                color::border()
            } else {
                color::field()
            };
            self.canvas
                .fill_rounded(r.x, r.y, r.w, r.h, 4.0, color::field());
            self.canvas.stroke_rounded(
                r.x + 0.5,
                r.y + 0.5,
                r.w - 1.0,
                r.h - 1.0,
                4.0,
                border,
                1.0,
            );
        }
        let tx = r.x + 7.0;
        let cy = r.y + r.h / 2.0;
        let clip = self
            .canvas
            .set_clip(Some((r.x + 2.0, r.y, (r.w - 4.0).max(1.0), r.h)));
        if let Some(e) = self.w.edit.as_ref().filter(|e| e.id == fid).cloned() {
            let (a, b) = e.selection();
            let pre: String = e.text.chars().take(a).collect();
            let mid: String = e.text.chars().skip(a).take(b - a).collect();
            let before_caret: String = e.text.chars().take(e.cursor).collect();
            let xa = tx + self.measure(size::TEXT, &pre);
            let xb = xa + self.measure(size::TEXT, &mid);
            if b > a {
                self.canvas
                    .fill_rect(xa, r.y + 5.0, xb - xa, r.h - 10.0, theme::select_soft(110));
            }
            self.text(
                tx,
                cy,
                size::TEXT,
                &e.text.replace('\n', " ⏎ "),
                color::text(),
            );
            let xc = tx + self.measure(size::TEXT, &before_caret);
            self.canvas
                .fill_rect(xc, r.y + 6.0, 1.0, r.h - 12.0, color::text());
        } else if value.is_empty() {
            self.text(tx, cy, size::TEXT, placeholder, color::text_faint());
        } else {
            let shown = value.replace('\n', " ⏎ ");
            self.text_fit(tx, cy, size::TEXT, &shown, color::text(), r.w - 14.0);
        }
        self.canvas.restore_clip(clip);
        out.filter(|t| t != value)
    }

    /// A text field for longer text (Shift+Enter breaks the line).
    pub fn text_area(&mut self, fid: Id, r: R, value: &str, placeholder: &str) -> Option<String> {
        self.edit_box(fid, r, value, placeholder, true, true)
    }

    /// A number field with a short `label` (drag the label to change the
    /// number by `step` per pixel). `value` `None` shows "Auto" (or
    /// "Mixed").
    pub fn num_field(
        &mut self,
        fid: Id,
        r: R,
        label: &str,
        value: Option<f32>,
        step: f32,
    ) -> Option<Num> {
        let lw = if label.is_empty() { 0.0 } else { 22.0 };
        let lab = R::new(r.x, r.y, lw, r.h);
        let mut out = None;
        // Scrubbing.
        if let Some(s) = self.w.scrub {
            if s.id == fid {
                if self.input.down(Button::Left) {
                    let dx = self.input.mouse.0 - s.x0;
                    if dx.abs() >= 1.0 || s.moved {
                        let fine = if self.input.mods.shift { 10.0 } else { 1.0 };
                        let v = s.v0 + (dx * step * fine).round();
                        self.w.scrub = Some(Scrub { moved: true, ..s });
                        if Some(v) != value {
                            out = Some(Num::Set(v));
                        }
                    }
                } else {
                    self.w.scrub = None;
                    self.w.active = None;
                }
            }
        } else if lw > 0.0 && self.hover(lab) && self.input.pressed(Button::Left) {
            self.w.took_click = true;
            self.w.scrub = Some(Scrub {
                id: fid,
                x0: self.input.mouse.0,
                v0: value.unwrap_or(0.0),
                moved: false,
            });
            self.w.active = Some(fid);
        }
        let shown = value.map(oberon::ui::ui_editor::num).unwrap_or_default();
        let editing = self.w.edit.as_ref().is_some_and(|e| e.id == fid);
        let scrubbing = self.w.scrub.is_some_and(|s| s.id == fid);
        let border = if editing {
            theme::select()
        } else if self.hover(r) || scrubbing {
            color::border()
        } else {
            color::field()
        };
        self.canvas
            .fill_rounded(r.x, r.y, r.w, r.h, 4.0, color::field());
        self.canvas
            .stroke_rounded(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0, 4.0, border, 1.0);
        let inner = R::new(r.x + lw, r.y, r.w - lw, r.h);
        let typed = self.edit_box(
            fid,
            inner,
            &shown,
            if value.is_none() { "Auto" } else { "" },
            false,
            false,
        );
        if lw > 0.0 {
            let hot = self.hover(lab) || scrubbing;
            let c = if hot {
                color::text()
            } else {
                color::text_faint()
            };
            let tw = self.measure(size::SMALL, label);
            self.text(
                lab.x + (lw - tw) / 2.0 + 2.0,
                lab.y + lab.h / 2.0,
                size::SMALL,
                label,
                c,
            );
        }
        if let Some(t) = typed {
            let t = t.trim();
            if t.is_empty() {
                out = Some(Num::Clear);
            } else if let Some(v) = eval(t) {
                out = Some(Num::Set(v));
            }
        }
        out
    }

    /// A checkbox; true when clicked.
    pub fn checkbox(&mut self, r: R, on: bool, label: &str) -> bool {
        let b = R::new(r.x, r.y + (r.h - 14.0) / 2.0, 14.0, 14.0);
        let hot = self.hover(r);
        if on {
            self.canvas
                .fill_rounded(b.x, b.y, b.w, b.h, 3.0, color::accent());
            let c = color::on_accent();
            self.canvas.polyline(
                &[
                    (b.x + 3.0, b.y + 7.5),
                    (b.x + 6.0, b.y + 10.5),
                    (b.x + 11.0, b.y + 4.0),
                ],
                c,
                1.6,
            );
        } else {
            self.canvas.stroke_rounded(
                b.x + 0.5,
                b.y + 0.5,
                b.w - 1.0,
                b.h - 1.0,
                3.0,
                if hot {
                    color::text_dim()
                } else {
                    color::border()
                },
                1.0,
            );
        }
        self.text(
            b.right() + 8.0,
            r.y + r.h / 2.0,
            size::TEXT,
            label,
            color::text(),
        );
        self.clicked(r)
    }

    /// A row of choices; returns the one clicked.
    pub fn segmented(&mut self, r: R, options: &[&str], selected: Option<usize>) -> Option<usize> {
        self.canvas
            .fill_rounded(r.x, r.y, r.w, r.h, 5.0, color::field());
        let n = options.len().max(1) as f32;
        let cw = r.w / n;
        let mut out = None;
        for (i, label) in options.iter().enumerate() {
            let c = R::new(r.x + cw * i as f32, r.y, cw, r.h);
            let on = selected == Some(i);
            if on {
                let k = c.inset(2.0);
                self.canvas
                    .fill_rounded(k.x, k.y, k.w, k.h, 4.0, color::hover());
            } else if self.hover(c) {
                let k = c.inset(2.0);
                self.canvas
                    .fill_rounded(k.x, k.y, k.w, k.h, 4.0, color::raised());
            }
            let tw = self.measure(size::SMALL, label);
            let tc = if on { color::text() } else { color::text_dim() };
            self.text(
                c.x + (c.w - tw) / 2.0,
                c.y + c.h / 2.0,
                size::SMALL,
                label,
                tc,
            );
            if self.clicked(c) {
                out = Some(i);
            }
        }
        out
    }

    /// A colour swatch with its hex and opacity; true when the swatch is
    /// clicked (to open the picker).
    pub fn color_row(&mut self, fid: Id, r: R, c: [f32; 4]) -> ColorRow {
        let sw = R::new(r.x + 5.0, r.y + 5.0, r.h - 10.0, r.h - 10.0);
        self.canvas
            .fill_rounded(r.x, r.y, r.w, r.h, 4.0, color::field());
        checker(self.canvas, sw);
        self.canvas.fill_rect(sw.x, sw.y, sw.w, sw.h, rgba(c));
        self.canvas
            .stroke_rect(sw.x, sw.y, sw.w, sw.h, color::border(), 1.0);
        let mut out = ColorRow::None;
        if self.clicked(sw) {
            out = ColorRow::Open;
        }
        let hex_r = R::new(sw.right() + 4.0, r.y, r.w * 0.55, r.h);
        let hex = oberon::ui::ui_editor::hex([c[0], c[1], c[2], 1.0]);
        let hex = hex
            .trim_start_matches('#')
            .chars()
            .take(6)
            .collect::<String>()
            .to_uppercase();
        if let Some(t) = self.plain_field(fid, hex_r, &hex) {
            if let Some(rgb) = parse_hex(&t) {
                out = ColorRow::Set([rgb[0], rgb[1], rgb[2], c[3]]);
            }
        }
        let pr = R::new(hex_r.right(), r.y, r.right() - hex_r.right(), r.h);
        let pct = format!("{}%", (c[3] * 100.0).round());
        if let Some(t) = self.plain_field(fid ^ 7, pr, &pct) {
            if let Some(v) = eval(t.trim_end_matches('%').trim()) {
                out = ColorRow::Set([c[0], c[1], c[2], (v / 100.0).clamp(0.0, 1.0)]);
            }
        }
        out
    }

    /// A borderless field (inside a row that draws its own frame).
    fn plain_field(&mut self, fid: Id, r: R, value: &str) -> Option<String> {
        let editing = self.w.edit.as_ref().is_some_and(|e| e.id == fid);
        if editing {
            return self.text_field(fid, r, value, "");
        }
        let hot = self.hover(r);
        if hot {
            self.canvas.stroke_rounded(
                r.x + 0.5,
                r.y + 0.5,
                r.w - 1.0,
                r.h - 1.0,
                4.0,
                color::border(),
                1.0,
            );
        }
        self.text_fit(
            r.x + 6.0,
            r.y + r.h / 2.0,
            size::TEXT,
            value,
            color::text(),
            r.w - 8.0,
        );
        if self.clicked(r) {
            self.w.edit = Some(TextEdit::new(fid, value));
        }
        None
    }

    /// A dropdown showing `label`; true when clicked (the caller opens its
    /// menu).
    pub fn dropdown(&mut self, r: R, label: &str) -> bool {
        let hot = self.hover(r);
        self.canvas
            .fill_rounded(r.x, r.y, r.w, r.h, 4.0, color::field());
        if hot {
            self.canvas.stroke_rounded(
                r.x + 0.5,
                r.y + 0.5,
                r.w - 1.0,
                r.h - 1.0,
                4.0,
                color::border(),
                1.0,
            );
        }
        self.text_fit(
            r.x + 7.0,
            r.y + r.h / 2.0,
            size::TEXT,
            label,
            color::text(),
            r.w - 26.0,
        );
        caret(
            self.canvas,
            r.right() - 12.0,
            r.y + r.h / 2.0,
            color::text_dim(),
        );
        self.clicked(r)
    }

    /// A section title with an optional `+` button at the right; true when
    /// the `+` is clicked.
    pub fn section(&mut self, x: f32, y: f32, w: f32, title: &str, plus: bool) -> bool {
        self.title(x, y + 14.0, size::SMALL, title, color::text());
        if plus {
            let b = R::new(x + w - 24.0, y + 2.0, 24.0, 24.0);
            return self.icon_button(b, Icon::Plus, false);
        }
        false
    }

    /// A thin line across a panel.
    pub fn divider(&mut self, x: f32, y: f32, w: f32) {
        self.canvas.fill_rect(x, y, w, 1.0, color::border());
    }
}

/// What a colour row did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColorRow {
    /// Nothing.
    None,
    /// The swatch was clicked: open the picker.
    Open,
    /// A new colour was typed.
    Set([f32; 4]),
}

/// A small down caret.
pub fn caret(canvas: &mut Canvas, cx: f32, cy: f32, c: Color) {
    canvas.fill_polygon(
        &[(cx - 3.5, cy - 1.5), (cx + 3.5, cy - 1.5), (cx, cy + 2.5)],
        c,
    );
}

/// A transparency checkerboard in `r`.
pub fn checker(canvas: &mut Canvas, r: R) {
    canvas.fill_rect(r.x, r.y, r.w, r.h, Color::from_rgba8(200, 200, 200, 255));
    let s = 4.0;
    let mut y = r.y;
    let mut row = 0;
    while y < r.bottom() {
        let mut x = r.x + if row % 2 == 0 { 0.0 } else { s };
        while x < r.right() {
            canvas.fill_rect(
                x,
                y,
                s.min(r.right() - x),
                s.min(r.bottom() - y),
                Color::from_rgba8(150, 150, 150, 255),
            );
            x += 2.0 * s;
        }
        y += s;
        row += 1;
    }
}

/// `"FFAA00"` (with or without `#`, 3 or 6 digits) as sRGB floats.
#[must_use]
pub fn parse_hex(t: &str) -> Option<[f32; 3]> {
    let t = t.trim().trim_start_matches('#');
    let digits: Vec<u32> = t.chars().map(|c| c.to_digit(16)).collect::<Option<_>>()?;
    let (r, g, b) = match digits.len() {
        3 => (digits[0] * 17, digits[1] * 17, digits[2] * 17),
        6 | 8 => (
            digits[0] * 16 + digits[1],
            digits[2] * 16 + digits[3],
            digits[4] * 16 + digits[5],
        ),
        _ => return None,
    };
    Some([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0])
}

/// Evaluates a number typed in a field: plain numbers and `+ - * /` with
/// brackets, as Figma's fields take (`100+20`, `1280/2`).
#[must_use]
pub fn eval(text: &str) -> Option<f32> {
    struct P<'a> {
        s: &'a [u8],
        i: usize,
    }
    impl P<'_> {
        fn ws(&mut self) {
            while self.i < self.s.len() && self.s[self.i] == b' ' {
                self.i += 1;
            }
        }
        fn expr(&mut self) -> Option<f64> {
            let mut v = self.term()?;
            loop {
                self.ws();
                match self.s.get(self.i) {
                    Some(b'+') => {
                        self.i += 1;
                        v += self.term()?;
                    }
                    Some(b'-') => {
                        self.i += 1;
                        v -= self.term()?;
                    }
                    _ => return Some(v),
                }
            }
        }
        fn term(&mut self) -> Option<f64> {
            let mut v = self.atom()?;
            loop {
                self.ws();
                match self.s.get(self.i) {
                    Some(b'*') => {
                        self.i += 1;
                        v *= self.atom()?;
                    }
                    Some(b'/') => {
                        self.i += 1;
                        let d = self.atom()?;
                        if d == 0.0 {
                            return None;
                        }
                        v /= d;
                    }
                    _ => return Some(v),
                }
            }
        }
        fn atom(&mut self) -> Option<f64> {
            self.ws();
            match self.s.get(self.i)? {
                b'(' => {
                    self.i += 1;
                    let v = self.expr()?;
                    self.ws();
                    (self.s.get(self.i) == Some(&b')')).then(|| {
                        self.i += 1;
                        v
                    })
                }
                b'-' => {
                    self.i += 1;
                    Some(-self.atom()?)
                }
                _ => {
                    let start = self.i;
                    while self.i < self.s.len()
                        && (self.s[self.i].is_ascii_digit() || self.s[self.i] == b'.')
                    {
                        self.i += 1;
                    }
                    std::str::from_utf8(&self.s[start..self.i])
                        .ok()?
                        .parse()
                        .ok()
                }
            }
        }
    }
    let mut p = P {
        s: text.as_bytes(),
        i: 0,
    };
    let v = p.expr()?;
    p.ws();
    (p.i == p.s.len() && v.is_finite()).then_some(v as f32)
}

/// The icons Studio draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    /// The move tool's arrow.
    Move,
    /// The hand tool.
    Hand,
    /// The frame tool's `#`.
    Frame,
    /// A rectangle.
    Rect,
    /// An ellipse.
    Ellipse,
    /// A line.
    Line,
    /// The pen.
    Pen,
    /// The text tool's T.
    Text,
    /// Game widgets (a button).
    Widget,
    /// `+`.
    Plus,
    /// `−`.
    Minus,
    /// An open eye (shown).
    Eye,
    /// A closed eye (hidden).
    EyeOff,
    /// A padlock.
    Lock,
    /// The main menu's mark.
    Logo,
    /// Play (a triangle).
    Play,
    /// A component (four diamonds).
    Component,
    /// An instance (one diamond).
    Instance,
    /// Children top to bottom.
    Column,
    /// Children left to right.
    Row,
    /// Children on top of each other.
    Stack,
    /// An image.
    Image,
    /// A caret pointing right (collapsed).
    Collapsed,
    /// A caret pointing down (expanded).
    Expanded,
}

/// Draws `icon` centred at `c`.
#[allow(clippy::too_many_lines)]
pub fn draw_icon(canvas: &mut Canvas, icon: Icon, (x, y): (f32, f32), c: Color) {
    let lw = 1.3;
    match icon {
        Icon::Move => canvas.fill_polygon(
            &[
                (x - 4.0, y - 7.0),
                (x + 5.0, y + 1.5),
                (x + 0.8, y + 2.0),
                (x + 3.0, y + 6.5),
                (x + 1.0, y + 7.3),
                (x - 1.2, y + 2.8),
                (x - 4.0, y + 5.5),
            ],
            c,
        ),
        Icon::Hand => {
            for i in 0..4 {
                let fx = x - 4.5 + i as f32 * 3.0;
                canvas.fill_rounded(fx - 1.0, y - 6.0 + (i as f32 - 1.5).abs(), 2.2, 8.0, 1.1, c);
            }
            canvas.fill_rounded(x - 5.5, y - 1.0, 11.0, 7.5, 3.0, c);
        }
        Icon::Frame => {
            canvas.line(x - 3.0, y - 7.0, x - 3.0, y + 7.0, c, lw);
            canvas.line(x + 3.0, y - 7.0, x + 3.0, y + 7.0, c, lw);
            canvas.line(x - 7.0, y - 3.0, x + 7.0, y - 3.0, c, lw);
            canvas.line(x - 7.0, y + 3.0, x + 7.0, y + 3.0, c, lw);
        }
        Icon::Rect => canvas.stroke_rect(x - 6.0, y - 6.0, 12.0, 12.0, c, lw),
        Icon::Ellipse => canvas.stroke_circle(x, y, 6.5, c, lw),
        Icon::Line => canvas.line(x - 6.0, y + 6.0, x + 6.0, y - 6.0, c, lw),
        Icon::Pen => {
            canvas.fill_polygon(
                &[
                    (x, y - 7.0),
                    (x + 5.0, y + 1.0),
                    (x, y + 4.0),
                    (x - 5.0, y + 1.0),
                ],
                c,
            );
            canvas.fill_rect(x - 3.0, y + 5.0, 6.0, 2.0, c);
        }
        Icon::Text => {
            canvas.fill_rect(x - 6.0, y - 6.5, 12.0, 2.0, c);
            canvas.fill_rect(x - 1.0, y - 6.5, 2.0, 13.0, c);
        }
        Icon::Widget => {
            canvas.stroke_rounded(x - 7.0, y - 4.5, 14.0, 9.0, 3.0, c, lw);
            canvas.fill_rect(x - 3.5, y - 0.6, 7.0, 1.3, c);
        }
        Icon::Plus => {
            canvas.fill_rect(x - 5.0, y - 0.6, 10.0, 1.3, c);
            canvas.fill_rect(x - 0.6, y - 5.0, 1.3, 10.0, c);
        }
        Icon::Minus => canvas.fill_rect(x - 5.0, y - 0.6, 10.0, 1.3, c),
        Icon::Eye | Icon::EyeOff => {
            let pts: Vec<(f32, f32)> = (0..=16)
                .map(|i| {
                    let t = i as f32 / 16.0 * std::f32::consts::PI;
                    (x - 6.5 * t.cos(), y - 3.8 * t.sin())
                })
                .collect();
            canvas.polyline(&pts, c, lw);
            if icon == Icon::Eye {
                let low: Vec<(f32, f32)> = pts.iter().map(|&(px, py)| (px, 2.0 * y - py)).collect();
                canvas.polyline(&low, c, lw);
                canvas.fill_circle(x, y, 1.8, c);
            } else {
                for i in [-4.0_f32, 0.0, 4.0] {
                    canvas.line(x + i, y + 1.5, x + i * 1.2, y + 3.8, c, lw);
                }
            }
        }
        Icon::Lock => {
            canvas.fill_rounded(x - 4.5, y - 1.0, 9.0, 7.0, 1.5, c);
            canvas.stroke_rounded(x - 3.0, y - 6.0, 6.0, 7.0, 3.0, c, lw);
        }
        Icon::Logo => {
            canvas.fill_polygon(&[(x, y - 7.0), (x + 7.0, y), (x, y + 7.0), (x - 7.0, y)], c);
            canvas.fill_polygon(
                &[(x, y - 3.0), (x + 3.0, y), (x, y + 3.0), (x - 3.0, y)],
                color::surface(),
            );
        }
        Icon::Play => {
            canvas.fill_polygon(&[(x - 4.0, y - 6.0), (x + 6.0, y), (x - 4.0, y + 6.0)], c);
        }
        Icon::Component => {
            for (dx, dy) in [(0.0, -4.0), (4.0, 0.0), (0.0, 4.0), (-4.0, 0.0)] {
                let (cx, cy) = (x + dx, y + dy);
                canvas.fill_polygon(
                    &[
                        (cx, cy - 2.6),
                        (cx + 2.6, cy),
                        (cx, cy + 2.6),
                        (cx - 2.6, cy),
                    ],
                    c,
                );
            }
        }
        Icon::Instance => {
            let pts = [
                (x, y - 6.0),
                (x + 6.0, y),
                (x, y + 6.0),
                (x - 6.0, y),
                (x, y - 6.0),
            ];
            canvas.polyline(&pts, c, lw);
        }
        Icon::Column => {
            canvas.stroke_rect(x - 5.0, y - 6.0, 10.0, 5.0, c, lw);
            canvas.stroke_rect(x - 5.0, y + 1.0, 10.0, 5.0, c, lw);
        }
        Icon::Row => {
            canvas.stroke_rect(x - 6.0, y - 5.0, 5.0, 10.0, c, lw);
            canvas.stroke_rect(x + 1.0, y - 5.0, 5.0, 10.0, c, lw);
        }
        Icon::Stack => {
            canvas.stroke_rect(x - 6.0, y - 6.0, 9.0, 9.0, c, lw);
            canvas.stroke_rect(x - 3.0, y - 3.0, 9.0, 9.0, c, lw);
        }
        Icon::Image => {
            canvas.stroke_rect(x - 6.5, y - 5.5, 13.0, 11.0, c, lw);
            canvas.fill_polygon(
                &[
                    (x - 5.0, y + 4.0),
                    (x - 1.0, y - 1.0),
                    (x + 2.0, y + 2.0),
                    (x + 5.0, y + 4.0),
                ],
                c,
            );
        }
        Icon::Collapsed => {
            canvas.fill_polygon(&[(x - 2.0, y - 3.5), (x + 2.5, y), (x - 2.0, y + 3.5)], c);
        }
        Icon::Expanded => {
            canvas.fill_polygon(&[(x - 3.5, y - 2.0), (x + 3.5, y - 2.0), (x, y + 2.5)], c);
        }
    }
}

/// HSV (0 to 1 each) to sRGB.
#[must_use]
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = (h.rem_euclid(1.0)) * 6.0;
    let i = h.floor();
    let f = h - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i as i32 % 6 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

/// sRGB to HSV (0 to 1 each).
#[must_use]
pub fn rgb_to_hsv(c: [f32; 3]) -> [f32; 3] {
    let max = c[0].max(c[1]).max(c[2]);
    let min = c[0].min(c[1]).min(c[2]);
    let d = max - min;
    let h = if d <= 1e-6 {
        0.0
    } else if (max - c[0]).abs() < 1e-6 {
        ((c[1] - c[2]) / d).rem_euclid(6.0) / 6.0
    } else if (max - c[1]).abs() < 1e-6 {
        ((c[2] - c[0]) / d + 2.0) / 6.0
    } else {
        ((c[0] - c[1]) / d + 4.0) / 6.0
    };
    let s = if max <= 1e-6 { 0.0 } else { d / max };
    [h, s, max]
}

/// A colour picker's state: hue, saturation, value, alpha.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hsva(pub [f32; 4]);

impl Hsva {
    /// From sRGB RGBA.
    #[must_use]
    pub fn from_rgba(c: [f32; 4]) -> Self {
        let [h, s, v] = rgb_to_hsv([c[0], c[1], c[2]]);
        Self([h, s, v, c[3]])
    }

    /// As sRGB RGBA.
    #[must_use]
    pub fn rgba(&self) -> [f32; 4] {
        let [r, g, b] = hsv_to_rgb(self.0[0], self.0[1], self.0[2]);
        [r, g, b, self.0[3]]
    }
}

/// The colour picker's size.
pub const PICKER: (f32, f32) = (240.0, 300.0);

/// Draws a colour picker in `r` (a saturation/value square, a hue strip,
/// an alpha strip and the hex) and returns the colour while it changes.
pub fn color_picker(
    cx: &mut Ctx<'_>,
    r: R,
    hsva: &mut Hsva,
    drag: &mut Option<u8>,
) -> Option<[f32; 4]> {
    let pad = 12.0;
    let sq = R::new(r.x + pad, r.y + pad, r.w - 2.0 * pad, 150.0);
    let hue = R::new(sq.x, sq.bottom() + 12.0, sq.w, 10.0);
    let alp = R::new(sq.x, hue.bottom() + 10.0, sq.w, 10.0);
    let m = cx.input.mouse;
    if cx.input.pressed(Button::Left) {
        *drag = if sq.inset(-4.0).contains(m) {
            Some(0)
        } else if hue.inset(-4.0).contains(m) {
            Some(1)
        } else if alp.inset(-4.0).contains(m) {
            Some(2)
        } else {
            None
        };
    }
    if !cx.input.down(Button::Left) {
        *drag = None;
    }
    let mut changed = false;
    let fx = |x: f32, b: R| ((x - b.x) / b.w).clamp(0.0, 1.0);
    match *drag {
        Some(0) => {
            hsva.0[1] = fx(m.0, sq);
            hsva.0[2] = 1.0 - ((m.1 - sq.y) / sq.h).clamp(0.0, 1.0);
            changed = true;
        }
        Some(1) => {
            hsva.0[0] = fx(m.0, hue).min(0.9999);
            changed = true;
        }
        Some(2) => {
            hsva.0[3] = fx(m.0, alp);
            changed = true;
        }
        _ => {}
    }
    // The square: white to the hue across, black down.
    let steps = 24;
    let (cw, ch) = (sq.w / steps as f32, sq.h / steps as f32);
    for i in 0..steps {
        for j in 0..steps {
            let s = (i as f32 + 0.5) / steps as f32;
            let v = 1.0 - (j as f32 + 0.5) / steps as f32;
            let [r_, g, b] = hsv_to_rgb(hsva.0[0], s, v);
            cx.canvas.fill_rect(
                sq.x + i as f32 * cw,
                sq.y + j as f32 * ch,
                cw + 0.5,
                ch + 0.5,
                rgba([r_, g, b, 1.0]),
            );
        }
    }
    let (px, py) = (sq.x + hsva.0[1] * sq.w, sq.y + (1.0 - hsva.0[2]) * sq.h);
    cx.canvas.stroke_circle(px, py, 5.0, Color::WHITE, 2.0);
    cx.canvas
        .stroke_circle(px, py, 6.5, Color::from_rgba8(0, 0, 0, 120), 1.0);
    // The hue strip.
    let n = 36;
    for i in 0..n {
        let [r_, g, b] = hsv_to_rgb(i as f32 / n as f32, 1.0, 1.0);
        cx.canvas.fill_rect(
            hue.x + hue.w * i as f32 / n as f32,
            hue.y,
            hue.w / n as f32 + 0.5,
            hue.h,
            rgba([r_, g, b, 1.0]),
        );
    }
    let hx = hue.x + hsva.0[0] * hue.w;
    cx.canvas
        .stroke_circle(hx, hue.y + hue.h / 2.0, 6.0, Color::WHITE, 2.0);
    // The alpha strip.
    checker(cx.canvas, alp);
    let c = hsva.rgba();
    for i in 0..n {
        let a = i as f32 / n as f32;
        cx.canvas.fill_rect(
            alp.x + alp.w * a,
            alp.y,
            alp.w / n as f32 + 0.5,
            alp.h,
            rgba([c[0], c[1], c[2], a]),
        );
    }
    let ax = alp.x + hsva.0[3] * alp.w;
    cx.canvas
        .stroke_circle(ax, alp.y + alp.h / 2.0, 6.0, Color::WHITE, 2.0);
    // Hex and opacity.
    let row = R::new(sq.x, alp.bottom() + 14.0, sq.w, size::FIELD_H);
    match cx.color_row(id("picker.hex"), row, c) {
        ColorRow::Set(n) => {
            *hsva = Hsva::from_rgba(n);
            changed = true;
        }
        ColorRow::None | ColorRow::Open => {}
    }
    changed.then(|| hsva.rgba())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_take_sums_as_figma_does() {
        assert_eq!(eval("100+20"), Some(120.0));
        assert_eq!(eval("1280 / 2"), Some(640.0));
        assert_eq!(eval("(2+3)*4"), Some(20.0));
        assert_eq!(eval("-5"), Some(-5.0));
        assert_eq!(eval("2.5"), Some(2.5));
        assert_eq!(eval("1/0"), None);
        assert_eq!(eval("abc"), None);
    }

    #[test]
    fn colours_round_trip_through_hsv() {
        for c in [
            [1.0, 0.5, 0.0],
            [0.2, 0.4, 0.9],
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
        ] {
            let [h, s, v] = rgb_to_hsv(c);
            let back = hsv_to_rgb(h, s, v);
            for i in 0..3 {
                assert!((back[i] - c[i]).abs() < 1e-4, "{c:?} → {back:?}");
            }
        }
        assert_eq!(parse_hex("#FF8000"), Some([1.0, 128.0 / 255.0, 0.0]));
        assert_eq!(parse_hex("fff"), Some([1.0, 1.0, 1.0]));
        assert_eq!(parse_hex("xyz"), None);
    }
}
