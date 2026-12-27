//! The Timeline's drawing and pointer handling (its state and edits are
//! in `timeline`): a toolbar, the track list, the time ruler, a row of
//! items per track and the side panel for the selection.
//!
//! In the rows: click the ruler (or drag it) to scrub; click an item to
//! select it (Shift / Ctrl add); drag items to move them (they snap to
//! frames, to other items and to the playhead; hold Alt to place them
//! freely); drag a bar's handle to set its blend, crossfade or length;
//! drag the background to box select; double-click a row to add an item
//! there (or an inner cutscene's bar to open it); right-click for eases, copy and paste; the wheel scrolls rows,
//! Ctrl+wheel zooms and Shift+wheel (or the middle button) scrolls in
//! time.

use std::collections::{BTreeSet, HashMap};

use automata_assets::cutscene::{Cutscene, CutsceneTrack};
use automata_assets::key_clip::Ease;
use tiny_skia::Color;

use super::key_editor::QUICK_EASES;
use super::key_sheet::{diamond, ease_ink, ruler_step, sheet_layout, SheetLayout, PAD_X, RULER_H};
use super::menus::{MenuItem, UiAction};
use super::timeline::{
    self, CutDrag, CutField, CutProp, CutSel, CutToggle, TimeAction, FPS, KINDS,
};
use super::{ButtonStyle, CursorHint, EditTarget, PlayState, Rect, Ui};
use crate::canvas::Canvas;
use crate::doc::Document;
use crate::theme::{color, layout};

/// A track row's height.
pub(super) const ROW_H: f32 = 26.0;

/// A track kind's colour.
fn kind_ink(track: &CutsceneTrack) -> Color {
    match track {
        CutsceneTrack::Camera { .. } => color::camera_icon(),
        CutsceneTrack::Animation { .. } => color::success(),
        CutsceneTrack::Keyframes { .. } => color::snap_point(),
        CutsceneTrack::Audio { .. } => color::accent(),
        CutsceneTrack::Video { .. } => color::axis_y(),
        CutsceneTrack::Visibility { .. } => color::text_dim(),
        CutsceneTrack::Events { .. } => color::warn(),
        CutsceneTrack::Subtitles { .. } => color::entity_icon(),
        CutsceneTrack::Fade { .. } => color::light_icon(),
        CutsceneTrack::Weather { .. } => color::axis_z(),
        CutsceneTrack::Letterbox { .. } => color::text(),
        CutsceneTrack::Cutscene { .. } => color::accent_soft(),
    }
}

fn faded(mut c: Color, a: f32) -> Color {
    c.apply_opacity(a);
    c
}

/// Sound files' lengths and waveforms, by the path the cutscene names.
type Sounds = HashMap<String, (f32, Vec<f32>)>;

impl Ui {
    /// The x of time `t` on the sheet.
    fn cut_x(&self, sheet: Rect, t: f32) -> f32 {
        sheet.x + PAD_X + (t - self.timeline.start) * self.timeline.zoom
    }

    /// The time at `x` on the sheet.
    fn cut_t(&self, sheet: Rect, x: f32) -> f32 {
        (x - sheet.x - PAD_X) / self.timeline.zoom.max(1e-3) + self.timeline.start
    }

    /// The top of track row `row`.
    #[allow(clippy::cast_precision_loss)]
    fn cut_row_y(&self, rows: Rect, row: usize) -> f32 {
        rows.y + (row as f32 - self.timeline.scroll) * ROW_H
    }

    /// The row at `y`, if any.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn cut_row_at(&self, rows: Rect, y: f32) -> Option<usize> {
        if y < rows.y || y >= rows.y + rows.h {
            return None;
        }
        let r = ((y - rows.y) / ROW_H + self.timeline.scroll).floor();
        (r >= 0.0).then_some(r as usize)
    }

    /// The lengths and waveforms of the cutscene's sounds.
    fn cut_sounds(&mut self, doc: &Document, cut: &Cutscene) -> Sounds {
        let mut out = Sounds::new();
        for track in &cut.tracks {
            let CutsceneTrack::Audio { sounds } = track else {
                continue;
            };
            for s in sounds {
                if s.sound.trim().is_empty() || out.contains_key(&s.sound) {
                    continue;
                }
                let path = doc.resolve(&s.sound);
                if let Ok(info) = self.clips.get(&path) {
                    #[allow(clippy::cast_possible_truncation)]
                    out.insert(s.sound.clone(), (info.duration as f32, info.peaks.clone()));
                }
            }
        }
        out
    }

    /// The Timeline tab's body.
    pub(super) fn timeline_sheet(&mut self, canvas: &mut Canvas, doc: &Document, body: Rect) {
        self.timeline.body = Some(body);
        if self.p.pressed || self.p.right_pressed || self.p.middle_pressed {
            self.timeline.focused = self.hot(body);
        }
        if !self.raw.down {
            self.timeline_end_gesture();
        }
        let saved_clip = self.clip;
        self.clip = (body.y, body.y + body.h);
        let lay = sheet_layout(body);
        self.cut_toolbar(canvas, doc, lay.bar);
        if self.cutscene().is_none() {
            self.cut_empty(canvas, doc, body, lay);
            self.clip = saved_clip;
            return;
        }
        if std::mem::take(&mut self.timeline.refit) {
            self.cut_fit(lay.rows);
        }
        let sounds = self.cutscene().cloned().map(|c| self.cut_sounds(doc, &c));
        let sounds = sounds.unwrap_or_default();
        self.cut_drag_step(lay, &sounds);
        let Some(cut) = self.shown_cutscene(doc) else {
            self.clip = saved_clip;
            return;
        };
        self.cut_list(canvas, lay, &cut);
        self.cut_ruler(canvas, lay, &cut);
        self.cut_rows(canvas, lay, &cut, &sounds);
        self.cut_playhead(canvas, lay);
        if let Some(side) = lay.side {
            self.cut_side(canvas, doc, side, &cut);
        }
        self.cut_input(doc, lay, &cut, &sounds);
        self.clip = saved_clip;
    }

    /// Fits the cutscene's length into the sheet.
    fn cut_fit(&mut self, rows: Rect) {
        let length = self.cutscene().map_or(1.0, Cutscene::duration).max(2.0);
        self.timeline.start = 0.0;
        self.timeline.zoom = ((rows.w - PAD_X * 3.0).max(60.0) / length).clamp(10.0, 2000.0);
    }

    /// The scene's cutscenes (its Cutscene Players' files), then the one
    /// open, for the picker.
    fn cut_offer(&mut self, doc: &Document) -> Vec<std::path::PathBuf> {
        let mut offer: Vec<std::path::PathBuf> = Vec::new();
        for e in &doc.entities {
            if let Some(c) = &e.data.cutscene_player {
                let f = c.file.trim();
                if automata_assets::cutscene::is_cutscene_path(std::path::Path::new(f)) {
                    let p = doc.resolve(f);
                    if !offer.contains(&p) {
                        offer.push(p);
                    }
                }
            }
        }
        if let Some(p) = self.timeline.path.clone() {
            if !offer.contains(&p) {
                offer.push(p);
            }
        }
        self.timeline.offer.clone_from(&offer);
        offer
    }

    /// The picker's menu: the scene's cutscenes and New Cutscene.
    fn cut_picker_menu(&mut self, doc: &Document) -> Vec<MenuItem> {
        let offer = self.cut_offer(doc);
        let mut items: Vec<MenuItem> = offer
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let name = super::anim_editor::scene_path(p);
                let on = self.timeline.path.as_ref() == Some(p);
                let label = if on { format!("✓ {name}") } else { name };
                MenuItem::ui(label, "", UiAction::Time(TimeAction::Open(i)), true)
            })
            .collect();
        items.push(MenuItem::separator());
        items.push(MenuItem::ui(
            "Open or New Cutscene…",
            "",
            UiAction::Time(TimeAction::New),
            self.play == PlayState::Editing,
        ));
        items
    }

    /// What the panel says without a cutscene.
    fn cut_empty(&mut self, canvas: &mut Canvas, doc: &Document, body: Rect, lay: SheetLayout) {
        let x = body.x + layout::PAD;
        let mut y = lay.list.y + 14.0;
        let error = self
            .timeline
            .path
            .as_ref()
            .and(self.timeline.parsed.as_ref().err())
            .cloned();
        if let Some(error) = error {
            canvas.text_clipped(
                x,
                y,
                layout::FONT_SIZE,
                &format!("{} doesn't read: {error}", self.timeline.rel),
                color::danger(),
                body.w - 2.0 * layout::PAD,
            );
            y += 26.0;
            let b = Rect::new(x, y, 110.0, 24.0);
            if self.button(canvas, b, "Edit as Text", ButtonStyle::Normal) {
                self.timeline_action(TimeAction::EditText, doc);
            }
            return;
        }
        canvas.text_clipped(
            x,
            y,
            layout::FONT_SIZE,
            "A cutscene puts camera shots, characters' clips, keyframes, sounds, videos, \
             subtitles and fades on one timeline (a .cutscene.ron). Select an entity with a \
             Cutscene Player, or open one:",
            color::text_dim(),
            body.w - 2.0 * layout::PAD,
        );
        y += 26.0;
        let editing = self.play == PlayState::Editing;
        let b = Rect::new(x, y, 170.0, 24.0);
        let style = if editing {
            ButtonStyle::Accent
        } else {
            ButtonStyle::Disabled
        };
        if self.button(canvas, b, "Open or New Cutscene…", style) && editing {
            self.timeline_action(TimeAction::New, doc);
        }
        self.tip(
            b,
            "Pick a .cutscene.ron, or name a new one (it goes in cutscenes/)",
        );
        let mut bx = b.x + b.w + 8.0;
        let offer = self.cut_offer(doc);
        for (i, p) in offer.iter().enumerate().take(6) {
            let name = super::anim_editor::scene_path(p);
            let w = canvas.measure_text(layout::FONT_SIZE, &name) + 20.0;
            let r = Rect::new(bx, y, w, 24.0);
            if bx + w > body.x + body.w - 8.0 {
                break;
            }
            if self.button(canvas, r, &name, ButtonStyle::Normal) {
                self.timeline_action(TimeAction::Open(i), doc);
            }
            bx += w + 4.0;
        }
    }

    /// The toolbar: the cutscene picker, transport, Record, the
    /// playhead's time, Look Through, + Track, + Shot From View, Save and
    /// Edit as Text.
    #[allow(clippy::too_many_lines)]
    fn cut_toolbar(&mut self, canvas: &mut Canvas, doc: &Document, bar: Rect) {
        canvas.fill_rect(bar.x, bar.y + bar.h - 1.0, bar.w, 1.0, color::border());
        let have = self.cutscene().is_some();
        let editing = self.play == PlayState::Editing;
        let (y, h) = (bar.y + 4.0, bar.h - 8.0);
        let mut x = bar.x + 8.0;
        // The picker.
        if self.timeline.path.is_some() {
            let name = std::path::Path::new(&self.timeline.rel)
                .file_name()
                .map(|n| {
                    n.to_string_lossy()
                        .trim_end_matches(".cutscene.ron")
                        .to_string()
                })
                .unwrap_or_default();
            let dirty = if self.timeline_dirty() { " •" } else { "" };
            let r = Rect::new(x, y, 170.0, h);
            if self.button(canvas, r, &format!("{name}{dirty}  ▾"), ButtonStyle::Normal) {
                let items = self.cut_picker_menu(doc);
                self.open_menu(r.x, r.y + r.h + 2.0, items);
            }
            self.tip(
                r,
                &format!(
                    "{} · open another of the scene's cutscenes",
                    self.timeline.rel
                ),
            );
            x += r.w + 8.0;
        }
        if !have {
            return;
        }
        let start = Rect::new(x, y, h, h);
        if self.key_tool(
            canvas,
            start,
            false,
            "Go to the start (Home)",
            |c, r, ink| {
                c.fill_rect(r.x + 6.0, r.y + 5.0, 2.0, r.h - 10.0, ink);
                c.fill_polygon(
                    &[
                        (r.x + r.w - 6.0, r.y + 5.0),
                        (r.x + r.w - 6.0, r.y + r.h - 5.0),
                        (r.x + 9.0, r.y + r.h / 2.0),
                    ],
                    ink,
                );
            },
        ) {
            self.timeline_action(TimeAction::ToStart, doc);
        }
        x += h + 3.0;
        let playing = self.timeline.playing;
        let play = Rect::new(x, y, h, h);
        if self.key_tool(
            canvas,
            play,
            playing,
            "Preview the cutscene in the scene view (Space)",
            |c, r, ink| {
                if playing {
                    c.fill_rect(r.x + 7.0, r.y + 5.0, 3.0, r.h - 10.0, ink);
                    c.fill_rect(r.x + r.w - 10.0, r.y + 5.0, 3.0, r.h - 10.0, ink);
                } else {
                    c.fill_polygon(
                        &[
                            (r.x + 7.0, r.y + 5.0),
                            (r.x + 7.0, r.y + r.h - 5.0),
                            (r.x + r.w - 6.0, r.y + r.h / 2.0),
                        ],
                        ink,
                    );
                }
            },
        ) {
            self.timeline_action(TimeAction::PlayPause, doc);
        }
        x += h + 3.0;
        let recording = self.timeline.recording;
        let rec = Rect::new(x, y, h, h);
        if self.key_tool(
            canvas,
            rec,
            recording,
            "Record: moving or changing named entities (gizmo, Inspector) keys them in the \
             cutscene at the playhead, and ticking Hidden keys their visibility",
            |c, r, _| {
                let ink = if recording {
                    color::danger()
                } else {
                    color::text_dim()
                };
                c.fill_circle(r.x + r.w / 2.0, r.y + r.h / 2.0, 5.0, ink);
            },
        ) && editing
        {
            self.timeline_action(TimeAction::Record, doc);
        }
        x += h + 8.0;
        let field = Rect::new(x, y + 1.0, 64.0, h - 2.0);
        let shown = self.timeline.live.unwrap_or(self.timeline.time);
        self.field_box(
            canvas,
            field,
            EditTarget::CutProp(CutProp::Playhead),
            true,
            &format!("{shown:.2}"),
            "0",
        );
        self.tip(field, "The playhead, in seconds");
        x += field.w + 4.0;
        let frame = (shown * FPS).round();
        canvas.text(
            x,
            y + (h - layout::SMALL_SIZE) / 2.0 - 1.0,
            layout::SMALL_SIZE,
            &format!("s · {frame}f"),
            color::text_faint(),
        );
        x += 58.0;
        let look = Rect::new(x, y, 104.0, h);
        let style = if self.timeline.look {
            ButtonStyle::Active
        } else {
            ButtonStyle::Normal
        };
        if self.button(canvas, look, "Look Through", style) && editing {
            self.timeline_action(TimeAction::LookThrough, doc);
        }
        self.tip(
            look,
            "See the scene view through the cutscene camera at the playhead, with its fade \
             and subtitles (L). Moving the view stops it",
        );
        x += look.w + 8.0;
        let style = if editing {
            ButtonStyle::Normal
        } else {
            ButtonStyle::Disabled
        };
        let add = Rect::new(x, y, 76.0, h);
        if self.button(canvas, add, "+ Track ▾", style) && editing {
            let items = KINDS
                .iter()
                .enumerate()
                .map(|(i, k)| {
                    let label = if timeline::needs_entity(k) {
                        match doc
                            .selected_index()
                            .and_then(|i| doc.entities[i].data.name.clone())
                        {
                            Some(n) => format!("{k} · {n}"),
                            None => format!("{k} (select a named entity)"),
                        }
                    } else {
                        (*k).to_string()
                    };
                    MenuItem::ui(label, "", UiAction::Time(TimeAction::AddTrack(i)), true)
                })
                .collect();
            self.open_menu(add.x, add.y + add.h + 2.0, items);
        }
        self.tip(
            add,
            "Add a track: entity tracks (Animation, Keyframes, Video, Visibility) drive the \
             selected entity, by name",
        );
        x += add.w + 3.0;
        let shot = Rect::new(x, y, 126.0, h);
        if self.button(canvas, shot, "+ Shot From View", style) && editing {
            self.timeline_action(TimeAction::AddShotFromView, doc);
        }
        self.tip(
            shot,
            "Key the camera where the scene view is, at the playhead (K)",
        );
        let text = Rect::new(bar.x + bar.w - 100.0, y, 92.0, h);
        if self.button(canvas, text, "Edit as Text", ButtonStyle::Ghost) {
            self.timeline_action(TimeAction::EditText, doc);
        }
        let save = Rect::new(text.x - 58.0, y, 54.0, h);
        let style = if self.timeline_dirty() {
            ButtonStyle::Normal
        } else {
            ButtonStyle::Disabled
        };
        if self.button(canvas, save, "Save", style) && self.timeline_dirty() {
            self.timeline_action(TimeAction::Save, doc);
        }
        self.tip(
            save,
            "Write the cutscene (it also saves with the scene and on Play)",
        );
    }

    /// Runs a command that needs no document.
    fn cut_action_now(&mut self, a: TimeAction) {
        let doc = Document::new();
        self.timeline_action(a, &doc);
    }

    /// The track names, with × to remove one.
    fn cut_list(&mut self, canvas: &mut Canvas, lay: SheetLayout, cut: &Cutscene) {
        let list = lay.list;
        canvas.fill_rect(list.x, list.y, list.w, list.h, color::surface());
        canvas.fill_rect(list.x + list.w - 1.0, list.y, 1.0, list.h, color::border());
        let length = cut.duration();
        canvas.text_clipped(
            list.x + 8.0,
            list.y + (RULER_H - layout::SMALL_SIZE) / 2.0 - 1.0,
            layout::SMALL_SIZE,
            &format!("{} · {length:.1} s", self.timeline.rel),
            color::text_faint(),
            list.w - 16.0,
        );
        let prev = canvas.set_clip(Some((list.x, lay.rows.y, list.w, lay.rows.h)));
        let saved = self.clip;
        self.clip = (lay.rows.y, lay.rows.y + lay.rows.h);
        let editing = self.play == PlayState::Editing;
        for (t, track) in cut.tracks.iter().enumerate() {
            let y = self.cut_row_y(lay.rows, t);
            let r = Rect::new(list.x, y, list.w - 1.0, ROW_H);
            if !self.row_visible(r) {
                continue;
            }
            let selected = self.timeline.sel.iter().any(|s| s.track == t);
            let hot = self.hot(r);
            if selected {
                canvas.fill_rect(r.x, r.y, r.w, r.h, color::select());
            } else if hot {
                canvas.fill_rect(r.x, r.y, r.w, r.h, color::raised());
            }
            canvas.fill_rect(r.x + 4.0, r.y + 6.0, 3.0, ROW_H - 12.0, kind_ink(track));
            canvas.text_clipped(
                r.x + 13.0,
                r.y + (ROW_H - layout::FONT_SIZE) / 2.0 - 1.0,
                layout::FONT_SIZE,
                &timeline::track_label(track),
                color::text(),
                r.w - 38.0,
            );
            if hot {
                let x = Rect::new(r.x + r.w - 22.0, r.y + 4.0, 18.0, ROW_H - 8.0);
                if editing && self.button(canvas, x, "×", ButtonStyle::Ghost) {
                    self.cut_action_now(TimeAction::RemoveTrack(t));
                    break;
                }
                self.tip(x, "Remove the track and its items");
                if self.p.pressed && !x.contains(self.p.x, self.p.y) {
                    self.timeline.sel = (0..timeline::item_count(track))
                        .map(|i| CutSel::new(t, i))
                        .collect();
                }
            }
        }
        self.clip = saved;
        canvas.restore_clip(prev);
    }

    /// The time ruler, with the cutscene's end.
    fn cut_ruler(&mut self, canvas: &mut Canvas, lay: SheetLayout, cut: &Cutscene) {
        let r = lay.ruler;
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::raised());
        canvas.fill_rect(r.x, r.y + r.h - 1.0, r.w, 1.0, color::border());
        let prev = canvas.set_clip(Some((r.x, r.y, r.w, lay.rows.h + r.h)));
        let step = ruler_step(self.timeline.zoom);
        let mut n = (self.timeline.start / step).floor().max(0.0);
        loop {
            let t = n * step;
            let x = self.cut_x(r, t);
            if x > r.x + r.w {
                break;
            }
            canvas.fill_rect(x, r.y + r.h - 7.0, 1.0, 7.0, color::text_faint());
            canvas.fill_rect(x, lay.rows.y, 1.0, lay.rows.h, color::grid());
            let label = if step < 1.0 / FPS + 1e-4 {
                format!("{}f", (t * FPS).round())
            } else if step < 1.0 {
                format!("{t:.2}")
            } else {
                format!("{t:.0}s")
            };
            canvas.text(
                x + 3.0,
                r.y + 3.0,
                layout::SMALL_SIZE,
                &label,
                color::text_dim(),
            );
            for m in 1..5 {
                #[allow(clippy::cast_precision_loss)]
                let mx = x + step * self.timeline.zoom * m as f32 / 5.0;
                canvas.fill_rect(mx, r.y + r.h - 4.0, 1.0, 4.0, color::text_faint());
            }
            n += 1.0;
        }
        let end = self.cut_x(r, cut.duration());
        if end < r.x + r.w {
            let from = end.max(r.x);
            canvas.fill_rect(
                from,
                r.y,
                r.x + r.w - from,
                r.h + lay.rows.h,
                Color::from_rgba8(0, 0, 0, 90),
            );
            canvas.fill_rect(end, r.y, 1.0, r.h + lay.rows.h, color::text_faint());
        }
        canvas.restore_clip(prev);
    }

    /// A bar from `a` to `b` (x) in a row at `y`.
    #[allow(clippy::too_many_arguments)]
    fn cut_bar(
        canvas: &mut Canvas,
        (a, b): (f32, f32),
        y: f32,
        ink: Color,
        on: bool,
        label: &str,
        peaks: Option<&[f32]>,
    ) {
        let w = (b - a).max(6.0);
        let (top, h) = (y + 3.0, ROW_H - 6.0);
        canvas.fill_rounded(a, top, w, h, 4.0, faded(ink, if on { 0.55 } else { 0.3 }));
        if let Some(peaks) = peaks.filter(|p| !p.is_empty()) {
            #[allow(clippy::cast_precision_loss)]
            let step = w / peaks.len() as f32;
            let mid = top + h / 2.0;
            for (i, p) in peaks.iter().enumerate() {
                #[allow(clippy::cast_precision_loss)]
                let x = a + i as f32 * step;
                let ph = (p * (h - 4.0)).max(1.0);
                canvas.fill_rect(x, mid - ph / 2.0, step.max(1.0), ph, faded(ink, 0.6));
            }
        }
        if on {
            canvas.stroke_rounded(a, top, w, h, 4.0, color::accent(), 1.5);
        }
        canvas.fill_rect(a, top, 2.0, h, ink);
        if w > 24.0 {
            canvas.text_clipped(
                a + 6.0,
                top + (h - layout::SMALL_SIZE) / 2.0 - 1.0,
                layout::SMALL_SIZE,
                label,
                color::text(),
                w - 10.0,
            );
        }
    }

    /// The rows: each track's items.
    #[allow(clippy::too_many_lines)]
    fn cut_rows(&mut self, canvas: &mut Canvas, lay: SheetLayout, cut: &Cutscene, sounds: &Sounds) {
        let rows = lay.rows;
        let prev = canvas.set_clip(Some((rows.x, rows.y, rows.w, rows.h)));
        if self.timeline.recording {
            canvas.fill_rect(
                rows.x,
                rows.y,
                rows.w,
                rows.h,
                Color::from_rgba8(120, 20, 20, 40),
            );
        }
        let end = cut.duration();
        let mut sound_len = |s: &str| sounds.get(s).map(|(d, _)| *d);
        for (t, track) in cut.tracks.iter().enumerate() {
            let y = self.cut_row_y(rows, t);
            if y + ROW_H < rows.y || y > rows.y + rows.h {
                continue;
            }
            canvas.fill_rect(rows.x, y + ROW_H - 1.0, rows.w, 1.0, color::border());
            let ink = kind_ink(track);
            let cy = y + ROW_H / 2.0;
            // What runs between items.
            match track {
                CutsceneTrack::Visibility { keys, .. } => {
                    for (i, k) in keys.iter().enumerate() {
                        if !k.visible {
                            continue;
                        }
                        let to = keys.get(i + 1).map_or(end.max(k.time), |n| n.time);
                        let (a, b) = (self.cut_x(rows, k.time), self.cut_x(rows, to));
                        canvas.fill_rect(a, cy - 2.0, (b - a).max(0.0), 4.0, faded(ink, 0.5));
                    }
                }
                CutsceneTrack::Fade { keys } if !keys.is_empty() => {
                    let mut points = Vec::new();
                    let mut x = rows.x.max(self.cut_x(rows, 0.0));
                    while x <= rows.x + rows.w {
                        let at = self.cut_t(rows, x);
                        if let Some(c) = cut.fade_at(at) {
                            points.push((x, y + ROW_H - 4.0 - c[3] * (ROW_H - 8.0)));
                        }
                        x += 3.0;
                    }
                    canvas.polyline(&points, faded(ink, 0.8), 1.5);
                }
                // How far the bars are in, as a line rising to the top.
                CutsceneTrack::Letterbox { keys } if !keys.is_empty() => {
                    let mut points = Vec::new();
                    let mut x = rows.x.max(self.cut_x(rows, 0.0));
                    while x <= rows.x + rows.w {
                        let at = self.cut_t(rows, x);
                        let amount = cut.letterbox_at(at);
                        points.push((x, y + ROW_H - 4.0 - amount * (ROW_H - 8.0)));
                        x += 3.0;
                    }
                    canvas.polyline(&points, faded(ink, 0.8), 1.5);
                }
                _ => {}
            }
            for i in 0..timeline::item_count(track) {
                let on = self.timeline.sel.contains(&CutSel::new(t, i));
                let label = timeline::item_label(track, i);
                if timeline::has_bars(track) {
                    let Some((a, b)) = timeline::item_span(track, i, end, &mut sound_len) else {
                        continue;
                    };
                    let (xa, xb) = (self.cut_x(rows, a), self.cut_x(rows, b));
                    let peaks = match track {
                        CutsceneTrack::Audio { sounds: list } => list
                            .get(i)
                            .and_then(|s| sounds.get(&s.sound))
                            .map(|(_, p)| p.as_slice()),
                        _ => None,
                    };
                    Self::cut_bar(canvas, (xa, xb), y, ink, on, &label, peaks);
                    // A Keyframes clip shows its keys.
                    if let CutsceneTrack::Keyframes { start, clip, .. } = track {
                        let mut times: Vec<f32> = clip
                            .tracks
                            .iter()
                            .flat_map(|tr| tr.keys.iter().map(|k| k.time))
                            .collect();
                        times.sort_by(f32::total_cmp);
                        times.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
                        for k in times {
                            let x = self.cut_x(rows, start + k);
                            diamond(canvas, x, y + ROW_H - 6.0, 3.0, ink);
                        }
                    }
                    // The blend / crossfade / length handle.
                    if let Some(e) = timeline::trim_end(track, i, &mut sound_len) {
                        let hx = self.cut_x(rows, e);
                        let blend = matches!(
                            track,
                            CutsceneTrack::Camera { .. } | CutsceneTrack::Animation { .. }
                        );
                        if blend && e > a + 1e-4 {
                            canvas.fill_polygon(
                                &[(xa, y + ROW_H - 3.0), (hx, y + 3.0), (hx, y + ROW_H - 3.0)],
                                faded(ink, 0.35),
                            );
                        }
                        if on || blend {
                            canvas.fill_rect(hx - 1.5, y + 5.0, 3.0, ROW_H - 10.0, faded(ink, 0.9));
                        }
                    }
                    continue;
                }
                let Some(at) = timeline::item_time(track, i) else {
                    continue;
                };
                let x = self.cut_x(rows, at);
                let fill = match track {
                    CutsceneTrack::Fade { keys } => keys.get(i).map_or(ink, |k| ease_ink(k.ease)),
                    _ => ink,
                };
                if on {
                    diamond(canvas, x, cy, 7.0, color::accent());
                    diamond(canvas, x, cy, 4.5, color::on_accent());
                } else {
                    diamond(canvas, x, cy, 6.0, color::border());
                    diamond(canvas, x, cy, 5.0, fill);
                }
                // The label stops short of the next marker (or is left out).
                let next = timeline::item_time(track, i + 1)
                    .map_or(rows.x + rows.w, |n| self.cut_x(rows, n))
                    .min(rows.x + rows.w);
                let room = next - x - 17.0;
                if room > 12.0 {
                    canvas.text_clipped(
                        x + 9.0,
                        y + 6.0,
                        layout::SMALL_SIZE,
                        &label,
                        color::text_dim(),
                        room,
                    );
                }
            }
        }
        if cut.tracks.is_empty() {
            canvas.text(
                rows.x + 12.0,
                rows.y + 10.0,
                layout::FONT_SIZE,
                "Add a track (+ Track), or key the camera where the view is (+ Shot From View)",
                color::text_dim(),
            );
        }
        if let Some(CutDrag::Box { from, .. }) = self.timeline.drag {
            let (x0, y0) = from;
            let (x1, y1) = (self.raw.x, self.raw.y);
            let r = Rect::new(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs());
            canvas.fill_rect(r.x, r.y, r.w, r.h, Color::from_rgba8(242, 240, 235, 24));
            canvas.stroke_rect(r.x, r.y, r.w, r.h, color::accent_soft(), 1.0);
        }
        canvas.restore_clip(prev);
    }

    /// The playhead across the ruler and rows (green while following
    /// Play, red while recording).
    fn cut_playhead(&mut self, canvas: &mut Canvas, lay: SheetLayout) {
        let t = self.timeline.live.unwrap_or(self.timeline.time);
        let x = self.cut_x(lay.ruler, t);
        if x < lay.ruler.x || x > lay.ruler.x + lay.ruler.w {
            return;
        }
        let ink = if self.timeline.live.is_some() {
            color::success()
        } else if self.timeline.recording {
            color::danger()
        } else {
            color::accent()
        };
        canvas.fill_rect(x - 0.5, lay.ruler.y, 1.5, lay.ruler.h + lay.rows.h, ink);
        canvas.fill_polygon(
            &[
                (x - 5.0, lay.ruler.y),
                (x + 5.0, lay.ruler.y),
                (x + 5.0, lay.ruler.y + 8.0),
                (x, lay.ruler.y + 13.0),
                (x - 5.0, lay.ruler.y + 8.0),
            ],
            ink,
        );
    }

    /// What's under `(px, py)`: an item, and whether it's the item's
    /// handle.
    fn cut_hit(
        &self,
        rows: Rect,
        cut: &Cutscene,
        sounds: &Sounds,
        px: f32,
        py: f32,
    ) -> Option<(CutSel, bool)> {
        let t = self.cut_row_at(rows, py)?;
        let track = cut.tracks.get(t)?;
        let end = cut.duration();
        let mut sound_len = |s: &str| sounds.get(s).map(|(d, _)| *d);
        let n = timeline::item_count(track);
        if timeline::has_bars(track) {
            // Handles first (the selected item's, then any).
            for i in (0..n).rev() {
                if let Some(e) = timeline::trim_end(track, i, &mut sound_len) {
                    if (self.cut_x(rows, e) - px).abs() <= 4.0 {
                        return Some((CutSel::new(t, i), true));
                    }
                }
            }
            for i in (0..n).rev() {
                let Some((a, b)) = timeline::item_span(track, i, end, &mut sound_len) else {
                    continue;
                };
                let (xa, xb) = (
                    self.cut_x(rows, a),
                    self.cut_x(rows, b).max(self.cut_x(rows, a) + 6.0),
                );
                if px >= xa - 2.0 && px <= xb {
                    return Some((CutSel::new(t, i), false));
                }
            }
            return None;
        }
        (0..n)
            .rev()
            .find(|&i| {
                timeline::item_time(track, i)
                    .is_some_and(|at| (self.cut_x(rows, at) - px).abs() <= 7.0)
            })
            .map(|i| (CutSel::new(t, i), false))
    }

    /// `t` snapped: to frames unless Alt is held, and to the playhead,
    /// items' starts and ends (but `skip`'s) within 6 px.
    fn cut_snap(&self, t: f32, skip: &BTreeSet<CutSel>, sounds: &Sounds) -> f32 {
        if self.raw.alt {
            return t.max(0.0);
        }
        let mut best = timeline::snap(t);
        let mut best_px = 6.0;
        let zoom = self.timeline.zoom.max(1e-3);
        let mut consider = |c: f32| {
            let d = (c - t).abs() * zoom;
            if d < best_px {
                best_px = d;
                best = c;
            }
        };
        consider(self.timeline.time);
        if let Some(cut) = self.cutscene() {
            let end = cut.duration();
            let mut sound_len = |s: &str| sounds.get(s).map(|(d, _)| *d);
            for (ti, track) in cut.tracks.iter().enumerate() {
                for i in 0..timeline::item_count(track) {
                    if skip.contains(&CutSel::new(ti, i)) {
                        continue;
                    }
                    if let Some((a, b)) = timeline::item_span(track, i, end, &mut sound_len) {
                        consider(a);
                        consider(b);
                    }
                }
            }
        }
        best.max(0.0)
    }

    /// Presses, wheel and right-clicks in the ruler and the rows.
    #[allow(clippy::too_many_lines)]
    fn cut_input(&mut self, doc: &Document, lay: SheetLayout, cut: &Cutscene, sounds: &Sounds) {
        if self.timeline.drag.is_some() {
            return;
        }
        let sheet = Rect::new(
            lay.ruler.x,
            lay.ruler.y,
            lay.ruler.w,
            lay.ruler.h + lay.rows.h,
        );
        let in_rows = self.hot(lay.rows);
        if (in_rows || self.hot(lay.list) || self.hot(lay.ruler)) && self.p.scroll != 0.0 {
            if self.p.ctrl {
                let anchor = self.cut_t(sheet, self.p.x);
                self.timeline.zoom =
                    (self.timeline.zoom * 1.15f32.powf(self.p.scroll)).clamp(10.0, 4000.0);
                self.timeline.start =
                    (anchor - (self.p.x - sheet.x - PAD_X) / self.timeline.zoom).max(0.0);
            } else if self.p.shift {
                self.timeline.start =
                    (self.timeline.start - self.p.scroll * 60.0 / self.timeline.zoom).max(0.0);
            } else {
                #[allow(clippy::cast_precision_loss)]
                let max = (cut.tracks.len() as f32 - (lay.rows.h / ROW_H).floor()).max(0.0);
                self.timeline.scroll = (self.timeline.scroll - self.p.scroll * 2.0).clamp(0.0, max);
            }
        }
        if self.hot(sheet) && self.p.middle_pressed {
            self.timeline.drag = Some(CutDrag::Pan { last_x: self.p.x });
            return;
        }
        let editing = self.play == PlayState::Editing && self.timeline.live.is_none();
        if self.hot(lay.ruler) {
            self.cursor = CursorHint::Pointer;
            if self.p.pressed {
                if let Some(intent) = self.commit_edit() {
                    self.out.push(intent);
                }
                self.timeline.drag = Some(CutDrag::Scrub);
                self.timeline.playing = false;
                let t = self.cut_t(sheet, self.p.x);
                self.timeline.time = if self.raw.alt {
                    t.max(0.0)
                } else {
                    timeline::snap(t)
                };
            }
            return;
        }
        if !in_rows {
            return;
        }
        let (px, py) = (self.p.x, self.p.y);
        let hit = self.cut_hit(lay.rows, cut, sounds, px, py);
        if let Some((s, handle)) = hit {
            self.cursor = if handle && editing {
                CursorHint::ResizeH
            } else {
                CursorHint::Pointer
            };
            if let Some(track) = cut.tracks.get(s.track) {
                let what = if handle {
                    match track {
                        CutsceneTrack::Camera { .. } => "drag: the blend from the shot before",
                        CutsceneTrack::Animation { .. } => "drag: the crossfade",
                        _ => "drag: the length",
                    }
                } else {
                    "drag to move · double-click the row to add"
                };
                self.tip(
                    Rect::new(px - 4.0, py - 4.0, 8.0, 8.0),
                    &format!("{} · {what}", timeline::item_label(track, s.item)),
                );
            }
        }
        if self.p.pressed {
            if let Some(intent) = self.commit_edit() {
                self.out.push(intent);
            }
            let adding = self.p.shift || self.p.ctrl;
            match hit {
                Some((s, true)) if editing && !adding => {
                    self.timeline.sel = BTreeSet::from([s]);
                    let mut sound_len = |n: &str| sounds.get(n).map(|(d, _)| *d);
                    let end = cut
                        .tracks
                        .get(s.track)
                        .and_then(|t| timeline::trim_end(t, s.item, &mut sound_len))
                        .unwrap_or(0.0);
                    self.timeline.drag = Some(CutDrag::Trim {
                        sel: s,
                        end,
                        moved: false,
                    });
                }
                // Double-clicking an inner cutscene opens it.
                Some((s, _))
                    if self.p.double_click
                        && !adding
                        && matches!(
                            cut.tracks.get(s.track),
                            Some(CutsceneTrack::Cutscene { .. })
                        ) =>
                {
                    self.timeline.drag = None;
                    self.timeline_open_inner(doc, s.track);
                }
                Some((s, _)) => {
                    if adding {
                        if !self.timeline.sel.remove(&s) {
                            self.timeline.sel.insert(s);
                        }
                    } else if !self.timeline.sel.contains(&s) {
                        self.timeline.sel = BTreeSet::from([s]);
                    }
                    if editing && self.timeline.sel.contains(&s) {
                        self.timeline.drag = Some(CutDrag::Move {
                            from_x: px,
                            dt: 0.0,
                            moved: false,
                        });
                    }
                }
                None if self.p.double_click && editing => {
                    let at = self.cut_snap(self.cut_t(lay.rows, px), &BTreeSet::new(), sounds);
                    self.timeline.time = at;
                    if let Some(t) = self
                        .cut_row_at(lay.rows, py)
                        .filter(|t| *t < cut.tracks.len())
                    {
                        self.timeline_action(TimeAction::AddItem(t), doc);
                    }
                }
                None => {
                    if !adding {
                        self.timeline.sel.clear();
                    }
                    self.timeline.drag = Some(CutDrag::Box {
                        from: (px, py),
                        adding,
                    });
                }
            }
        } else if self.p.right_pressed {
            if let Some((s, _)) = hit {
                if !self.timeline.sel.contains(&s) {
                    self.timeline.sel = BTreeSet::from([s]);
                }
            }
            let at = self.cut_snap(self.cut_t(lay.rows, px), &BTreeSet::new(), sounds);
            let row = self
                .cut_row_at(lay.rows, py)
                .filter(|t| *t < cut.tracks.len());
            let items = self.cut_context_menu(hit.map(|h| h.0), at, row, cut, editing);
            self.open_menu(px, py, items);
        }
    }

    /// The right-click menu.
    fn cut_context_menu(
        &mut self,
        hit: Option<CutSel>,
        at: f32,
        row: Option<usize>,
        cut: &Cutscene,
        editing: bool,
    ) -> Vec<MenuItem> {
        let item = |label: &str, shortcut: &'static str, a: TimeAction, on: bool| {
            MenuItem::ui(label, shortcut, UiAction::Time(a), on && editing)
        };
        let mut items = Vec::new();
        if hit.is_some() || !self.timeline.sel.is_empty() {
            let eased = self.timeline.sel.iter().any(|s| {
                matches!(
                    cut.tracks.get(s.track),
                    Some(
                        CutsceneTrack::Camera { .. }
                            | CutsceneTrack::Fade { .. }
                            | CutsceneTrack::Letterbox { .. }
                    )
                )
            });
            if eased {
                for name in QUICK_EASES {
                    if let Some(ease) = Ease::from_name(name) {
                        items.push(item(
                            &format!("Ease: {name}"),
                            "",
                            TimeAction::Ease(ease),
                            true,
                        ));
                    }
                }
                items.push(MenuItem::separator());
            }
            let shots = self
                .timeline
                .sel
                .iter()
                .any(|s| matches!(cut.tracks.get(s.track), Some(CutsceneTrack::Camera { .. })));
            if shots {
                items.push(item(
                    "Set Shot From View",
                    "",
                    TimeAction::ShotFromView,
                    true,
                ));
            }
            items.push(item("Copy", "Ctrl+C", TimeAction::Copy, true));
            items.push(item("Cut", "Ctrl+X", TimeAction::Cut, true));
            items.push(item("Delete", "Del", TimeAction::Delete, true));
            return items;
        }
        self.timeline.time = at;
        self.timeline.playing = false;
        if let Some(t) = row {
            let kind = cut.tracks[t].kind();
            items.push(item(
                &format!("Add to {kind} Here"),
                "",
                TimeAction::AddItem(t),
                !matches!(cut.tracks[t], CutsceneTrack::Keyframes { .. }),
            ));
        }
        items.push(item(
            "Add Shot From View Here",
            "K",
            TimeAction::AddShotFromView,
            true,
        ));
        items.push(MenuItem::separator());
        items.push(item(
            "Paste",
            "Ctrl+V",
            TimeAction::Paste,
            !self.timeline.clipboard_is_empty(),
        ));
        items.push(item("Select All", "Ctrl+A", TimeAction::SelectAll, true));
        items
    }

    /// Follows a drag started in the sheet: scrubbing, moving items, a
    /// handle, a box selection or panning.
    fn cut_drag_step(&mut self, lay: SheetLayout, sounds: &Sounds) {
        let Some(drag) = self.timeline.drag else {
            return;
        };
        let sheet = lay.ruler;
        let held = self.raw.down;
        match drag {
            CutDrag::Scrub => {
                if held {
                    let t = self.cut_t(sheet, self.raw.x);
                    self.timeline.time = if self.raw.alt {
                        t.max(0.0)
                    } else {
                        timeline::snap(t)
                    };
                    self.cursor = CursorHint::Pointer;
                } else {
                    self.timeline.drag = None;
                }
            }
            CutDrag::Pan { last_x } => {
                if self.raw.down || self.raw.middle_down {
                    let dt = (self.raw.x - last_x) / self.timeline.zoom.max(1e-3);
                    self.timeline.start = (self.timeline.start - dt).max(0.0);
                    self.timeline.drag = Some(CutDrag::Pan { last_x: self.raw.x });
                    self.cursor = CursorHint::Grab;
                } else {
                    self.timeline.drag = None;
                }
            }
            CutDrag::Move { from_x, dt, moved } => {
                let raw = (self.raw.x - from_x) / self.timeline.zoom.max(1e-3);
                if held {
                    // Snap where the earliest selected item lands.
                    let first = self.cutscene().and_then(|c| {
                        self.timeline
                            .sel
                            .iter()
                            .filter_map(|s| timeline::item_time(c.tracks.get(s.track)?, s.item))
                            .reduce(f32::min)
                    });
                    let sel = self.timeline.sel.clone();
                    let snapped = first.map_or(raw, |f| self.cut_snap(f + raw, &sel, sounds) - f);
                    let moved = moved || (self.raw.x - from_x).abs() > 3.0;
                    self.timeline.drag = Some(CutDrag::Move {
                        from_x,
                        dt: if moved { snapped } else { 0.0 },
                        moved,
                    });
                    if moved {
                        self.cursor = CursorHint::Grab;
                    }
                    return;
                }
                self.timeline.drag = None;
                if moved && dt.abs() > 1e-6 {
                    let sel = self.timeline.sel.clone();
                    let mut out = BTreeSet::new();
                    self.edit_cutscene(false, |c| out = timeline::move_items(c, &sel, dt));
                    self.timeline.sel = out;
                }
            }
            CutDrag::Trim { sel, end, moved } => {
                if held {
                    let t = self.cut_t(sheet, self.raw.x);
                    let snapped = self.cut_snap(t, &BTreeSet::from([sel]), sounds);
                    let moved = moved || (snapped - end).abs() > 1e-6;
                    self.timeline.drag = Some(CutDrag::Trim {
                        sel,
                        end: if moved { snapped } else { end },
                        moved,
                    });
                    self.cursor = CursorHint::ResizeH;
                    return;
                }
                self.timeline.drag = None;
                if moved {
                    self.edit_cutscene(false, |c| {
                        if let Some(track) = c.tracks.get_mut(sel.track) {
                            timeline::set_trim_end(track, sel.item, end);
                        }
                    });
                }
            }
            CutDrag::Box { from, adding } => {
                if held {
                    return;
                }
                self.timeline.drag = None;
                let Some(cut) = self.cutscene().cloned() else {
                    return;
                };
                let rows = lay.rows;
                let (x0, x1) = (from.0.min(self.raw.x), from.0.max(self.raw.x));
                let (y0, y1) = (from.1.min(self.raw.y), from.1.max(self.raw.y));
                if (x1 - x0) < 3.0 && (y1 - y0) < 3.0 {
                    return;
                }
                let (t0, t1) = (self.cut_t(rows, x0), self.cut_t(rows, x1));
                let mut picked: BTreeSet<CutSel> = if adding {
                    self.timeline.sel.clone()
                } else {
                    BTreeSet::new()
                };
                for (t, track) in cut.tracks.iter().enumerate() {
                    let cy = self.cut_row_y(rows, t) + ROW_H / 2.0;
                    if cy < y0 || cy > y1 {
                        continue;
                    }
                    for i in 0..timeline::item_count(track) {
                        if timeline::item_time(track, i).is_some_and(|at| at >= t0 && at <= t1) {
                            picked.insert(CutSel::new(t, i));
                        }
                    }
                }
                self.timeline.sel = picked;
            }
        }
    }

    /// The side panel: the selected item's fields, several items, or the
    /// cutscene's settings and problems.
    #[allow(clippy::too_many_lines)]
    fn cut_side(&mut self, canvas: &mut Canvas, doc: &Document, side: Rect, cut: &Cutscene) {
        canvas.fill_rect(side.x, side.y, side.w, side.h, color::surface());
        canvas.fill_rect(side.x, side.y, 1.0, side.h, color::border());
        let x = side.x + 10.0;
        let w = side.w - 20.0;
        let mut y = side.y + 8.0;
        let label_w = 66.0;
        let field_w = w - label_w;
        let editing = self.play == PlayState::Editing && self.timeline.live.is_none();
        let prev = canvas.set_clip(Some((side.x, side.y, side.w, side.h)));
        let saved = self.clip;
        self.clip = (side.y, side.y + side.h);
        let label = |canvas: &mut Canvas, y: f32, text: &str| {
            canvas.text(
                x,
                y + (layout::FIELD_H - layout::SMALL_SIZE) / 2.0 - 1.0,
                layout::SMALL_SIZE,
                text,
                color::text_dim(),
            );
        };
        let sel: Vec<CutSel> = self.timeline.sel.iter().copied().collect();
        match sel.as_slice() {
            [s] => {
                let Some(track) = cut.tracks.get(s.track) else {
                    self.clip = saved;
                    canvas.restore_clip(prev);
                    return;
                };
                canvas.text(x, y, layout::TITLE_SIZE, track.kind(), color::text());
                y += 22.0;
                if timeline::needs_entity(track.kind()) {
                    label(canvas, y, "Entity");
                    self.field_box(
                        canvas,
                        Rect::new(x + label_w, y, field_w, layout::FIELD_H),
                        EditTarget::CutProp(CutProp::Entity(s.track)),
                        false,
                        track.entity(),
                        "name",
                    );
                    y += layout::ROW_STEP;
                }
                for (field, name, value) in timeline::fields(track, s.item) {
                    label(canvas, y, name);
                    let numeric = !matches!(
                        field,
                        CutField::Through
                            | CutField::Ease
                            | CutField::Clip
                            | CutField::State
                            | CutField::Layer
                            | CutField::Sound
                            | CutField::Op
                            | CutField::Name
                            | CutField::Text
                            | CutField::Preset
                            | CutField::File
                    );
                    let more = matches!(
                        field,
                        CutField::Ease
                            | CutField::Sound
                            | CutField::Op
                            | CutField::Preset
                            | CutField::File
                    );
                    let fw = if more { field_w - 24.0 } else { field_w };
                    let r = Rect::new(x + label_w, y, fw, layout::FIELD_H);
                    self.field_box(
                        canvas,
                        r,
                        EditTarget::CutProp(CutProp::Field(field)),
                        numeric,
                        &value,
                        "",
                    );
                    if more {
                        let b = Rect::new(r.x + r.w + 2.0, y, 22.0, layout::FIELD_H);
                        if self.button(canvas, b, "▾", ButtonStyle::Normal) && editing {
                            let items = self.cut_field_menu(doc, field);
                            self.open_menu(b.x, b.y + b.h + 2.0, items);
                        }
                    }
                    let weather = matches!(track, CutsceneTrack::Weather { .. });
                    let tip = match field {
                        CutField::Fade if weather => {
                            Some("Seconds the weather takes to turn (0: at once)")
                        }
                        CutField::Preset => Some(
                            "The weather it turns to: clear, rain, storm, snow, sandstorm, fog \
                             or windy",
                        ),
                        CutField::Through => Some(
                            "Look through an entity instead (a camera, or along its -Z): its \
                             name. Empty: the eye and look-at below",
                        ),
                        CutField::Blend => Some("Seconds to move from the shot before (0: a cut)"),
                        CutField::Fade => Some("Seconds to crossfade from the clip before"),
                        CutField::Duration => Some("Seconds it lasts (0 for a sound: to its end)"),
                        CutField::Amount => Some(
                            "How far the bars are in: 0 none, 1 a cinema-wide picture (2.39:1)",
                        ),
                        CutField::File => Some(
                            "The cutscene that plays from Start, on this one's clock (relative \
                             to the scene's folder)",
                        ),
                        _ => None,
                    };
                    if let Some(tip) = tip {
                        self.tip(r, tip);
                    }
                    y += layout::ROW_STEP;
                }
                for (which, name, on) in timeline::toggles(track, s.item) {
                    let r = Rect::new(x + label_w, y, field_w, layout::FIELD_H);
                    let style = if editing {
                        ButtonStyle::Normal
                    } else {
                        ButtonStyle::Disabled
                    };
                    let text = if on {
                        format!("✓ {name}")
                    } else {
                        name.to_string()
                    };
                    if self.button(canvas, r, &text, style) && editing {
                        self.cut_action_now(TimeAction::Toggle(which));
                    }
                    if which == CutToggle::Keep {
                        self.tip(r, "Keeps playing after the cutscene ends or is skipped");
                    }
                    y += layout::ROW_STEP;
                }
                if matches!(track, CutsceneTrack::Camera { .. }) {
                    let r = Rect::new(x, y + 2.0, w, 22.0);
                    let style = if editing {
                        ButtonStyle::Normal
                    } else {
                        ButtonStyle::Disabled
                    };
                    if self.button(canvas, r, "Set From View", style) && editing {
                        self.cut_action_now(TimeAction::ShotFromView);
                    }
                    self.tip(r, "Move the shot to where the scene view is");
                    y += 28.0;
                }
                if let CutsceneTrack::Cutscene { file, length, .. } = track {
                    let r = Rect::new(x, y + 2.0, w, 22.0);
                    let style = if file.trim().is_empty() {
                        ButtonStyle::Disabled
                    } else {
                        ButtonStyle::Normal
                    };
                    if self.button(canvas, r, "Open", style) && !file.trim().is_empty() {
                        self.cut_action_now(TimeAction::OpenInner(s.track));
                    }
                    self.tip(r, "Edit it in the Timeline (or double-click its bar)");
                    y += 28.0;
                    if *length > 0.0 {
                        label(canvas, y, "Plays for");
                        canvas.text(
                            x + label_w,
                            y + (layout::FIELD_H - layout::SMALL_SIZE) / 2.0 - 1.0,
                            layout::SMALL_SIZE,
                            &format!("{} s", timeline::num(*length)),
                            color::text(),
                        );
                        y += layout::ROW_STEP;
                    }
                }
                let hint = match track {
                    CutsceneTrack::Events { events } => events
                        .get(s.item)
                        .map(|e| format!("Scripts hear cutscene:{}", e.name)),
                    CutsceneTrack::Keyframes { .. } => Some(
                        "● Record and move the entity to key it here; Edit as Text for the keys"
                            .into(),
                    ),
                    CutsceneTrack::Animation { .. } => Some(
                        "A clip of the character's model, or a graph state (scrubbing shows clips)"
                            .into(),
                    ),
                    CutsceneTrack::Letterbox { .. } => {
                        Some("Drawn under the subtitles; a game's HUD stays on top".into())
                    }
                    CutsceneTrack::Cutscene { .. } => Some(
                        "Its shots, fades and bars join this one's; skipping lands its end too"
                            .into(),
                    ),
                    _ => None,
                };
                if let Some(hint) = hint {
                    canvas.text_clipped(
                        x,
                        y + 4.0,
                        layout::SMALL_SIZE,
                        &hint,
                        color::text_faint(),
                        w,
                    );
                }
            }
            [] => {
                canvas.text(x, y, layout::TITLE_SIZE, "Cutscene", color::text());
                y += 22.0;
                label(canvas, y, "Length");
                let length = if cut.length > 0.0 {
                    timeline::num(cut.length)
                } else {
                    String::new()
                };
                self.field_box(
                    canvas,
                    Rect::new(x + label_w, y, field_w, layout::FIELD_H),
                    EditTarget::CutProp(CutProp::Length),
                    true,
                    &length,
                    &format!("auto ({:.2})", cut.duration()),
                );
                y += layout::ROW_STEP + 4.0;
                let mut problems = cut.problems();
                if cut.has_inner() {
                    if let Some((_, inner)) = self.played_cutscene(doc) {
                        problems.extend(inner);
                    }
                }
                for p in problems.iter().take(4) {
                    canvas.text_clipped(x, y, layout::SMALL_SIZE, p, color::warn(), w);
                    y += 16.0;
                }
                if !problems.is_empty() {
                    y += 4.0;
                }
                for line in [
                    "Double-click a row: add an item",
                    "Drag to move · Alt: no snap",
                    "Drag a bar's handle: blend, length",
                    "Right-click: ease, copy, paste",
                    "● Record: edits become keys",
                    "Look Through: see the shot",
                ] {
                    canvas.text_clipped(x, y, layout::SMALL_SIZE, line, color::text_faint(), w);
                    y += 16.0;
                }
            }
            many => {
                canvas.text(
                    x,
                    y,
                    layout::TITLE_SIZE,
                    &format!("{} items", many.len()),
                    color::text(),
                );
                y += 26.0;
                let r = Rect::new(x, y, 80.0, 22.0);
                if self.button(canvas, r, "Delete", ButtonStyle::Danger) && editing {
                    self.cut_action_now(TimeAction::Delete);
                }
            }
        }
        self.clip = saved;
        canvas.restore_clip(prev);
    }

    /// The ▾ menu beside a field: eases, the project's sounds, video
    /// cues.
    fn cut_field_menu(&mut self, doc: &Document, field: CutField) -> Vec<MenuItem> {
        match field {
            CutField::Ease => QUICK_EASES
                .iter()
                .filter_map(|n| {
                    let e = Ease::from_name(n)?;
                    Some(MenuItem::ui(
                        *n,
                        "",
                        UiAction::Time(TimeAction::Ease(e)),
                        true,
                    ))
                })
                .collect(),
            CutField::Op => ["play", "pause", "resume", "stop"]
                .iter()
                .enumerate()
                .map(|(i, n)| MenuItem::ui(*n, "", UiAction::Time(TimeAction::VideoOp(i)), true))
                .collect(),
            CutField::Preset => timeline::weather_presets()
                .into_iter()
                .enumerate()
                .map(|(i, n)| {
                    MenuItem::ui(n, "", UiAction::Time(TimeAction::WeatherPreset(i)), true)
                })
                .collect(),
            CutField::File => {
                let root = self.project_root.clone();
                let open = self.timeline.path.clone();
                let files: Vec<String> = crate::models::project_files(&root, 200, |p| {
                    automata_assets::cutscene::is_cutscene_path(p)
                })
                .iter()
                .filter(|p| open.as_deref() != Some(p.as_path()))
                .map(|p| doc.relative(p))
                .collect();
                if files.is_empty() {
                    return vec![MenuItem {
                        label: "No other cutscenes in the project".into(),
                        shortcut: "",
                        action: None,
                        enabled: false,
                    }];
                }
                self.timeline.inner_offer.clone_from(&files);
                files
                    .iter()
                    .enumerate()
                    .map(|(i, f)| {
                        MenuItem::ui(
                            f.clone(),
                            "",
                            UiAction::Time(TimeAction::InnerFile(i)),
                            true,
                        )
                    })
                    .collect()
            }
            CutField::Sound => {
                let root = self.project_root.clone();
                let sounds: Vec<String> = crate::sounds::project_sounds(&root, 200)
                    .iter()
                    .map(|p| doc.relative(p))
                    .collect();
                if sounds.is_empty() {
                    return vec![MenuItem {
                        label: "No sounds in the project (Import Sound)".into(),
                        shortcut: "",
                        action: None,
                        enabled: false,
                    }];
                }
                self.timeline.sound_offer.clone_from(&sounds);
                sounds
                    .iter()
                    .enumerate()
                    .map(|(i, s)| {
                        MenuItem::ui(s.clone(), "", UiAction::Time(TimeAction::Sound(i)), true)
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// The cutscene's letterbox bars, fade and subtitle over the scene
    /// view while looking through its camera, and a badge saying so.
    pub(super) fn draw_timeline_overlay(
        &mut self,
        canvas: &mut Canvas,
        doc: &Document,
        rect: Rect,
    ) {
        let Some(overlay) = self.timeline_overlay(doc) else {
            return;
        };
        let (fade, subtitle) = (overlay.fade, overlay.subtitle);
        let bar = automata_assets::letterbox_bar(overlay.letterbox, rect.w, rect.h);
        if bar > 0.0 {
            let black = Color::from_rgba8(0, 0, 0, 255);
            canvas.fill_rect(rect.x, rect.y, rect.w, bar, black);
            canvas.fill_rect(rect.x, rect.y + rect.h - bar, rect.w, bar, black);
        }
        if fade[3] > 0.0 {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            canvas.fill_rect(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                Color::from_rgba8(c(fade[0]), c(fade[1]), c(fade[2]), c(fade[3])),
            );
        }
        if let Some(line) = subtitle.filter(|t| !t.trim().is_empty()) {
            // A line may be a key of `lang/*.csv`: the player reads the
            // player's language, so the preview reads the one it shows.
            let language = self.preview_language();
            let text = subtitle_text(&self.strings.table, language.as_deref(), &line);
            // As the game draws it: centred, near the bottom.
            let size = (rect.h / 22.0).max(14.0);
            let tw = canvas.measure_text(size, &text);
            let tx = rect.x + (rect.w - tw) / 2.0;
            let ty = rect.y + rect.h - size * 2.2;
            canvas.fill_rounded(
                tx - 10.0,
                ty - 4.0,
                tw + 20.0,
                size + 10.0,
                4.0,
                Color::from_rgba8(0, 0, 0, 150),
            );
            canvas.text(tx, ty, size, &text, Color::from_rgba8(255, 255, 255, 255));
        }
        let label = format!("Cutscene camera · {:.2} s", self.timeline.time);
        let tw = canvas.measure_text(layout::SMALL_SIZE, &label) + 16.0;
        let r = Rect::new(rect.x + (rect.w - tw) / 2.0, rect.y + 8.0, tw, 20.0);
        canvas.fill_rounded(r.x, r.y, r.w, r.h, 4.0, color::surface());
        canvas.text(
            r.x + 8.0,
            r.y + 3.0,
            layout::SMALL_SIZE,
            &label,
            color::camera_icon(),
        );
    }
}

/// A cutscene line as it is drawn: the table's text for `language` when the
/// line is one of its keys (`StringTable::get` falls back to the default
/// language, so a half-translated line still reads), else the line itself.
#[must_use]
pub(crate) fn subtitle_text(
    table: &automata_core::StringTable,
    language: Option<&str>,
    line: &str,
) -> String {
    let Some(language) = language else {
        return line.to_string();
    };
    table.get(line, language).unwrap_or(line).to_string()
}

#[cfg(test)]
mod subtitle_tests {
    use super::subtitle_text;

    fn table() -> automata_core::StringTable {
        let mut table = automata_core::StringTable::default();
        table.add_file(
            "lang/strings.csv",
            "key,en,ja\nintro.hello,Hello,こんにちは\nintro.bye,Bye,\n",
        );
        table
    }

    #[test]
    fn a_line_is_a_key_when_the_table_has_it() {
        let table = table();
        assert_eq!(
            subtitle_text(&table, Some("ja"), "intro.hello"),
            "こんにちは"
        );
        assert_eq!(subtitle_text(&table, Some("en"), "intro.hello"), "Hello");
        // A key with nothing in this language reads in the default one.
        assert_eq!(subtitle_text(&table, Some("ja"), "intro.bye"), "Bye");
        // Not a key: the line as written.
        let line = "The curtain rises.";
        assert_eq!(subtitle_text(&table, Some("ja"), line), line);
        // Previewing no language at all looks nothing up.
        assert_eq!(subtitle_text(&table, None, "intro.hello"), "intro.hello");
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use std::path::{Path, PathBuf};

    use automata_assets::cutscene::{Cutscene, CutsceneTrack};
    use automata_assets::key_clip::KeyValue;

    use super::super::timeline::{CutSel, TimeAction};
    use super::{sheet_layout, ROW_H};
    use crate::canvas::Canvas;
    use crate::doc::Document;
    use crate::ui::{BottomTab, Pointer, Ui};

    const EXAMPLE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/oberon/curtain_call"
    );

    /// Curtain Call's stage, and a copy of its opening to edit.
    fn stage(tag: &str) -> (PathBuf, Document, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("oberon-timeline-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("opening.cutscene.ron");
        std::fs::copy(
            Path::new(EXAMPLE).join("cutscenes/opening.cutscene.ron"),
            &file,
        )
        .unwrap();
        let doc = Document::load(&Path::new(EXAMPLE).join("level.ron")).unwrap();
        (dir, doc, file)
    }

    fn at(x: f32, y: f32, down: bool, pressed: bool) -> Pointer {
        Pointer {
            x,
            y,
            down,
            pressed,
            ..Pointer::default()
        }
    }

    fn open(doc: &Document, file: &Path) -> (Ui, Canvas) {
        let mut ui = Ui::new();
        let mut canvas = Canvas::new(1400, 900);
        ui.open_cutscene(file);
        for _ in 0..2 {
            ui.frame(&mut canvas, doc, Pointer::default(), None);
        }
        (ui, canvas)
    }

    fn id(doc: &Document, name: &str) -> u64 {
        doc.entities.iter().find(|e| e.name() == name).unwrap().id
    }

    fn prop(poses: &[(u64, Vec<(String, KeyValue)>)], who: u64, p: &str) -> Option<KeyValue> {
        poses
            .iter()
            .find(|(i, _)| *i == who)
            .and_then(|(_, list)| list.iter().find(|(n, _)| n == p).map(|(_, v)| *v))
    }

    #[test]
    fn scrubbing_poses_the_stage_and_look_through_sees_the_shot() {
        let (dir, doc, file) = stage("scrub");
        let (mut ui, mut canvas) = open(&doc, &file);
        assert!(ui.timeline_shown());
        assert_eq!(ui.bottom_tab, BottomTab::Timeline);
        assert!(ui.cutscene().unwrap().tracks.len() >= 8);
        // Clicking the ruler at 2 s scrubs there.
        let lay = sheet_layout(ui.timeline.body.expect("drawn"));
        let x = ui.cut_x(lay.ruler, 2.0);
        ui.frame(
            &mut canvas,
            &doc,
            at(x, lay.ruler.y + 8.0, true, true),
            None,
        );
        ui.frame(
            &mut canvas,
            &doc,
            at(x, lay.ruler.y + 8.0, false, false),
            None,
        );
        assert!(
            (ui.timeline.time - 2.0).abs() < 1e-3,
            "{}",
            ui.timeline.time
        );
        // At 2 s the Actor is on stage and the house lights are out.
        let poses = ui.timeline_poses(&doc);
        let actor = id(&doc, "Actor");
        assert_eq!(prop(&poses, actor, "visible"), Some(KeyValue::Bool(true)));
        assert_eq!(
            prop(&poses, id(&doc, "House Light L"), "visible"),
            Some(KeyValue::Bool(false))
        );
        assert!(prop(&poses, id(&doc, "Spotlight"), "point_light.intensity").is_some());
        // From 3.6 s it waves.
        ui.timeline.time = 4.0;
        assert!(ui
            .timeline_clips(&doc)
            .iter()
            .any(|(i, clip, ..)| *i == actor && !clip.is_empty()));
        ui.timeline.time = 2.0;
        // Look Through: the view is the first shot (45°), with its
        // subtitle; moving the view stops it.
        let before = ui.camera;
        ui.timeline_action(TimeAction::LookThrough, &doc);
        assert!(ui.timeline.look);
        assert_ne!(ui.camera, before);
        assert!((ui.camera.fov - 45.0).abs() < 1e-4);
        assert!((ui.camera.eye() - glam::Vec3::new(0.0, 2.4, 9.0)).length() < 1e-3);
        let overlay = ui.timeline_overlay(&doc).unwrap();
        assert!(overlay.fade[3] < 1e-3);
        assert!(overlay.subtitle.is_some(), "a subtitle at 2 s");
        assert!(
            overlay.letterbox > 0.0 && overlay.letterbox < 1.0,
            "the bars are coming in: {}",
            overlay.letterbox
        );
        // Scrubbing into the close-up follows it.
        ui.timeline.time = 5.5;
        ui.frame(&mut canvas, &doc, Pointer::default(), None);
        assert!((ui.camera.eye() - glam::Vec3::new(0.25, 2.0, 2.3)).length() < 1e-2);
        ui.camera.yaw += 0.3;
        ui.frame(&mut canvas, &doc, Pointer::default(), None);
        assert!(!ui.timeline.look, "orbiting stops looking through");
        assert_eq!(ui.camera.fov, crate::view::VIEW_FOV);
        // Turning it off puts the view back.
        let moved = ui.camera;
        ui.timeline_action(TimeAction::LookThrough, &doc);
        assert!(ui.timeline.look);
        ui.timeline_action(TimeAction::LookThrough, &doc);
        assert!(!ui.timeline.look);
        assert_eq!(ui.camera, moved);
        // Hiding the tab ends the preview.
        ui.bottom_tab = BottomTab::Console;
        assert_eq!(ui.timeline_poses(&doc), Vec::new());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_inner_cutscene_shows_as_a_bar_poses_the_stage_and_opens_on_double_click() {
        let (dir, doc, file) = stage("inner");
        // A two-second bow that hides the Spotlight and brings the bars in.
        let inner = dir.join("bow.cutscene.ron");
        std::fs::write(
            &inner,
            r#"(length: 2.0, tracks: [
                Visibility(entity: "Spotlight", keys: [(time: 0.5, visible: false)]),
                Letterbox(keys: [(time: 0.0, amount: 0.0), (time: 1.0, amount: 1.0)]),
            ])"#,
        )
        .unwrap();
        let mut cut = Cutscene::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
        // Only the bow's bars (the opening's own would join them).
        cut.tracks
            .retain(|t| !matches!(t, CutsceneTrack::Letterbox { .. }));
        cut.tracks.push(CutsceneTrack::Cutscene {
            start: 1.0,
            file: inner.to_string_lossy().into_owned(),
            length: 0.0,
        });
        cut.save(&file).unwrap();
        let (mut ui, mut canvas) = open(&doc, &file);
        let row = ui.cutscene().unwrap().tracks.len() - 1;
        // Its bar runs for the bow's two seconds.
        let shown = ui.shown_cutscene(&doc).unwrap();
        let span = super::timeline::item_span(&shown.tracks[row], 0, 8.0, &mut |_| None);
        assert_eq!(span, Some((1.0, 3.0)));
        assert_eq!(super::timeline::item_label(&shown.tracks[row], 0), "bow");
        // Scrubbing into it poses what the bow does.
        let spot = id(&doc, "Spotlight");
        ui.timeline.time = 1.25;
        assert_ne!(
            prop(&ui.timeline_poses(&doc), spot, "visible"),
            Some(KeyValue::Bool(false))
        );
        ui.timeline.time = 2.0;
        assert_eq!(
            prop(&ui.timeline_poses(&doc), spot, "visible"),
            Some(KeyValue::Bool(false))
        );
        // Looking through, its bars are half in at 1.5 s.
        ui.timeline.time = 1.5;
        ui.timeline_action(TimeAction::LookThrough, &doc);
        let overlay = ui.timeline_overlay(&doc).unwrap();
        assert!(
            (overlay.letterbox - 0.5).abs() < 1e-4,
            "{}",
            overlay.letterbox
        );
        ui.timeline_action(TimeAction::LookThrough, &doc);
        // The file keeps only the track, not the bow's items.
        assert_eq!(ui.cutscene().unwrap().tracks.len(), cut.tracks.len());
        // Double-clicking the bar opens the bow (scrolled to its row).
        #[allow(clippy::cast_precision_loss)]
        {
            ui.timeline.scroll = row as f32 - 1.0;
        }
        ui.frame(&mut canvas, &doc, Pointer::default(), None);
        let lay = sheet_layout(ui.timeline.body.unwrap());
        let y = ui.cut_row_y(lay.rows, row) + ROW_H / 2.0;
        assert!(y < lay.rows.y + lay.rows.h, "the row is on screen");
        let x = ui.cut_x(lay.rows, 2.0);
        ui.frame(&mut canvas, &doc, at(x, y, true, true), None);
        ui.frame(&mut canvas, &doc, at(x, y, false, false), None);
        assert_eq!(
            ui.timeline_path(),
            Some(file.as_path()),
            "one click selects"
        );
        let double = Pointer {
            double_click: true,
            ..at(x, y, true, true)
        };
        ui.frame(&mut canvas, &doc, double, None);
        ui.frame(&mut canvas, &doc, at(x, y, false, false), None);
        assert_eq!(ui.timeline_path(), Some(inner.as_path()));
        assert!(matches!(
            ui.cutscene().unwrap().tracks[1],
            CutsceneTrack::Letterbox { .. }
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dragging_a_shot_moves_it_in_one_step_and_saving_writes_it() {
        let (dir, doc, file) = stage("drag");
        let (mut ui, mut canvas) = open(&doc, &file);
        let lay = sheet_layout(ui.timeline.body.unwrap());
        // Row 0 is the camera; its third shot starts at 6.3 s.
        let y = ui.cut_row_y(lay.rows, 0) + ROW_H / 2.0;
        let x = ui.cut_x(lay.rows, 6.3) + 12.0;
        ui.frame(&mut canvas, &doc, at(x, y, true, true), None);
        assert_eq!(
            ui.timeline.sel.iter().copied().collect::<Vec<_>>(),
            vec![CutSel::new(0, 2)]
        );
        assert!(ui.timeline_focused());
        let step = ui.cut_x(lay.rows, 6.8) - ui.cut_x(lay.rows, 6.3);
        for k in 1..=4 {
            let dx = step * k as f32 / 4.0;
            ui.frame(&mut canvas, &doc, at(x + dx, y, true, false), None);
        }
        ui.frame(&mut canvas, &doc, at(x + step, y, false, false), None);
        let shot = |ui: &Ui| match &ui.cutscene().unwrap().tracks[0] {
            CutsceneTrack::Camera { shots } => shots[2].time,
            _ => panic!(),
        };
        assert!((shot(&ui) - 6.8).abs() < 0.02, "{}", shot(&ui));
        assert!(ui.timeline_dirty());
        assert!(ui.timeline_undo());
        assert!((shot(&ui) - 6.3).abs() < 1e-4);
        assert!(ui.timeline_redo());
        // Saving writes what the panel shows, and it reads back.
        assert!(ui.timeline_save());
        assert!(!ui.timeline_dirty());
        let saved = Cutscene::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(&saved, ui.cutscene().unwrap());
        // Delete (with the panel focused) removes the shot.
        assert!(ui.timeline_key(TimeAction::Delete, &doc));
        assert_eq!(
            super::super::timeline::item_count(&ui.cutscene().unwrap().tracks[0]),
            2
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn recording_keys_named_entities_and_hidden_at_the_playhead() {
        let (dir, doc, file) = stage("record");
        let (mut ui, _canvas) = open(&doc, &file);
        assert!(!ui.timeline_recording());
        ui.timeline_action(TimeAction::Record, &doc);
        assert!(ui.timeline_recording());
        ui.timeline.time = 4.5;
        let tracks = ui.cutscene().unwrap().tracks.len();
        let n = ui.timeline_record(
            &doc,
            &[
                (
                    id(&doc, "Moonlight"),
                    "directional_light.ambient".into(),
                    KeyValue::Float(0.4),
                ),
                (id(&doc, "Actor"), "visible".into(), KeyValue::Bool(false)),
            ],
        );
        assert_eq!(n, 2);
        let cut = ui.cutscene().unwrap();
        assert_eq!(
            cut.tracks.len(),
            tracks + 1,
            "a Keyframes track for Moonlight"
        );
        assert!(cut.tracks.iter().any(|t| matches!(
            t,
            CutsceneTrack::Keyframes { entity, start, .. } if entity == "Moonlight" && *start == 4.5
        )));
        let hidden = cut.tracks.iter().any(|t| match t {
            CutsceneTrack::Visibility { entity, keys } => {
                entity == "Actor" && keys.iter().any(|k| k.time == 4.5 && !k.visible)
            }
            _ => false,
        });
        assert!(hidden, "the Actor's Visibility track keyed");
        // One undo takes both keys back.
        assert!(ui.timeline_undo());
        assert_eq!(ui.cutscene().unwrap().tracks.len(), tracks);
        // Adding a shot from the view keys the camera at the playhead.
        ui.timeline_action(TimeAction::AddShotFromView, &doc);
        let CutsceneTrack::Camera { shots } = &ui.cutscene().unwrap().tracks[0] else {
            panic!()
        };
        assert!(shots.iter().any(|s| s.time == 4.5 && s.fov == 60.0));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn selecting_a_cutscene_player_opens_its_cutscene() {
        let doc0 = Document::load(&Path::new(EXAMPLE).join("level.ron")).unwrap();
        let mut doc = doc0;
        let mut ui = Ui::new();
        let mut canvas = Canvas::new(1400, 900);
        ui.panels.show_bottom = true;
        ui.bottom_tab = BottomTab::Timeline;
        ui.frame(&mut canvas, &doc, Pointer::default(), None);
        assert!(ui.cutscene().is_none(), "nothing selected");
        doc.select(Some(id(&doc, "Director")));
        ui.frame(&mut canvas, &doc, Pointer::default(), None);
        assert!(ui
            .timeline_path()
            .is_some_and(|p| p.ends_with("cutscenes/opening.cutscene.ron")));
        assert!((ui.cutscene().unwrap().duration() - 8.0).abs() < 1e-4);
    }
}
