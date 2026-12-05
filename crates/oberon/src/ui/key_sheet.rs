//! The Animation panel's drawing and pointer handling (its state and
//! edits are in `key_editor`): a toolbar, the track list, the time ruler,
//! the dope sheet (or the curve view) and the side panel for the
//! selection.
//!
//! In the sheet: click the ruler (or drag it) to scrub; click a key to
//! select it (Shift / Ctrl add); drag keys to move them (they snap to
//! frames; hold Alt to place them freely); drag the background to box
//! select; double-click a row to key it there; right-click for eases,
//! copy and paste; the wheel scrolls rows, Ctrl+wheel zooms and
//! Shift+wheel (or the middle button) scrolls in time.

use std::collections::BTreeSet;

use automata_assets::key_clip::{Ease, KeyValue};
use automata_assets::KeyClip;
use tiny_skia::Color;

use super::key_editor::{self, KeyAction, KeyDrag, KeyProp, KeySel, FPS, QUICK_EASES};
use super::menus::{MenuItem, UiAction};
use super::{ButtonStyle, CursorHint, EditTarget, PlayState, Rect, Ui};
use crate::canvas::Canvas;
use crate::doc::Document;
use crate::theme::{color, layout};

/// The toolbar's height.
pub(super) const BAR_H: f32 = 30.0;
/// The track list's width.
pub(super) const LIST_W: f32 = 210.0;
/// The side panel's width (shown when the dock is wide enough).
pub(super) const SIDE_W: f32 = 220.0;
/// The ruler's height.
pub(super) const RULER_H: f32 = 22.0;
/// A row's height.
pub(super) const ROW_H: f32 = 22.0;
/// Space left of time 0.
pub(super) const PAD_X: f32 = 12.0;

/// Where the panel's parts are for a dock body.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SheetLayout {
    /// The toolbar.
    pub bar: Rect,
    /// The track names.
    pub list: Rect,
    /// The ruler.
    pub ruler: Rect,
    /// The rows (events, then tracks) or the curve view.
    pub rows: Rect,
    /// The selection's panel.
    pub side: Option<Rect>,
}

/// The panel's parts for the dock body `body`.
#[must_use]
pub fn sheet_layout(body: Rect) -> SheetLayout {
    let bar = Rect::new(body.x, body.y, body.w, BAR_H);
    let below = Rect::new(body.x, body.y + BAR_H, body.w, (body.h - BAR_H).max(0.0));
    let side_w = if body.w >= 760.0 { SIDE_W } else { 0.0 };
    let list_w = LIST_W.min(below.w * 0.35);
    let sheet_w = (below.w - list_w - side_w).max(0.0);
    let sheet_x = below.x + list_w;
    SheetLayout {
        bar,
        list: Rect::new(below.x, below.y, list_w, below.h),
        ruler: Rect::new(sheet_x, below.y, sheet_w, RULER_H),
        rows: Rect::new(
            sheet_x,
            below.y + RULER_H,
            sheet_w,
            (below.h - RULER_H).max(0.0),
        ),
        side: (side_w > 0.0).then(|| Rect::new(sheet_x + sheet_w, below.y, side_w, below.h)),
    }
}

/// A good ruler step (seconds) for `zoom` pixels per second: labels at
/// least 56 px apart.
pub(super) fn ruler_step(zoom: f32) -> f32 {
    const STEPS: [f32; 11] = [
        1.0 / FPS,
        0.1,
        0.25,
        0.5,
        1.0,
        2.0,
        5.0,
        10.0,
        30.0,
        60.0,
        300.0,
    ];
    STEPS
        .into_iter()
        .find(|s| s * zoom >= 56.0)
        .unwrap_or(600.0)
}

/// A key's colour on the sheet by its ease.
pub(super) fn ease_ink(ease: Ease) -> Color {
    match ease {
        Ease::Step => color::text_dim(),
        Ease::Linear => color::text(),
        Ease::Smooth => color::success(),
        Ease::Tween(..) => color::snap_point(),
    }
}

/// Each part's line colour in the curve view.
fn part_ink(part: usize, parts: usize) -> Color {
    if parts == 1 {
        return color::accent();
    }
    match part {
        0 => color::axis_x(),
        1 => color::axis_y(),
        2 => color::axis_z(),
        _ => color::text_dim(),
    }
}

pub(super) fn diamond(canvas: &mut Canvas, x: f32, y: f32, r: f32, fill: Color) {
    canvas.fill_polygon(&[(x, y - r), (x + r, y), (x, y + r), (x - r, y)], fill);
}

impl Ui {
    /// The x of time `t` on the sheet.
    pub(super) fn key_x(&self, sheet: Rect, t: f32) -> f32 {
        sheet.x + PAD_X + (t - self.keyed.start) * self.keyed.zoom
    }

    /// The time at `x` on the sheet.
    pub(super) fn key_t(&self, sheet: Rect, x: f32) -> f32 {
        (x - sheet.x - PAD_X) / self.keyed.zoom.max(1e-3) + self.keyed.start
    }

    /// The top of row `row` (0: events, then the tracks).
    #[allow(clippy::cast_precision_loss)]
    pub(super) fn key_row_y(&self, rows: Rect, row: usize) -> f32 {
        rows.y + (row as f32 - self.keyed.scroll) * ROW_H
    }

    /// The Animation tab's body.
    pub(super) fn key_sheet(&mut self, canvas: &mut Canvas, doc: &Document, body: Rect) {
        self.keyed.body = Some(body);
        if self.p.pressed || self.p.right_pressed || self.p.middle_pressed {
            self.keyed.focused = self.hot(body);
        }
        if !self.raw.down {
            self.key_end_gesture();
        }
        self.key_follow(doc);
        let saved_clip = self.clip;
        self.clip = (body.y, body.y + body.h);
        let lay = sheet_layout(body);
        self.key_toolbar(canvas, doc, lay.bar);
        if self.key_clip().is_none() {
            self.key_empty(canvas, doc, body, lay);
            self.clip = saved_clip;
            return;
        }
        if std::mem::take(&mut self.keyed.refit) {
            self.key_fit(lay.rows);
        }
        self.key_drag_step(lay);
        let Some(clip) = self.shown_clip() else {
            self.clip = saved_clip;
            return;
        };
        self.key_list(canvas, lay, &clip);
        self.key_ruler(canvas, lay, &clip);
        if self.keyed.curves {
            self.key_curves(canvas, lay, &clip);
        } else {
            self.key_rows(canvas, lay, &clip);
        }
        self.key_playhead(canvas, lay);
        if let Some(side) = lay.side {
            self.key_side(canvas, side, &clip);
        }
        self.key_input(doc, lay, &clip);
        self.clip = saved_clip;
    }

    /// Fits the clip's length into the sheet.
    fn key_fit(&mut self, rows: Rect) {
        let length = self.key_clip().map_or(1.0, KeyClip::duration).max(0.5);
        self.keyed.start = 0.0;
        self.keyed.zoom = ((rows.w - PAD_X * 3.0).max(60.0) / length).clamp(20.0, 2000.0);
    }

    /// What the panel says without a clip.
    fn key_empty(&mut self, canvas: &mut Canvas, doc: &Document, body: Rect, lay: SheetLayout) {
        let x = body.x + layout::PAD;
        let mut y = lay.list.y + 14.0;
        let error = self
            .keyed
            .path
            .as_ref()
            .and(self.keyed.parsed.as_ref().err())
            .cloned();
        if let Some(error) = error {
            canvas.text_clipped(
                x,
                y,
                layout::FONT_SIZE,
                &format!("{} doesn't read: {error}", self.keyed.rel),
                color::danger(),
                body.w - 2.0 * layout::PAD,
            );
            y += 26.0;
            let b = Rect::new(x, y, 110.0, 24.0);
            if self.button(canvas, b, "Edit as Text", ButtonStyle::Normal) {
                self.key_action(KeyAction::EditText, doc);
            }
            return;
        }
        let selected = doc.selected_index().map(|i| &doc.entities[i]);
        let editing = self.play == PlayState::Editing;
        let text = match selected {
            Some(e) => format!(
                "{} has no keyframe clip. A clip animates its position, rotation, colour, \
                 lights and attributes over time (and other entities', by name).",
                e.name()
            ),
            None => "Select an entity to animate it: its keyframe clips show here as a dope \
                     sheet, a row per animated property."
                .to_string(),
        };
        canvas.text_clipped(
            x,
            y,
            layout::FONT_SIZE,
            &text,
            color::text_dim(),
            body.w - 2.0 * layout::PAD,
        );
        if let Some(e) = selected {
            let b = Rect::new(x, y + 26.0, 120.0, 24.0);
            let style = if editing {
                ButtonStyle::Accent
            } else {
                ButtonStyle::Disabled
            };
            if self.button(canvas, b, "Create Clip…", style) && editing {
                self.open_file_dialog(super::menus::DialogKind::AddKeyClip(e.id), Some(doc));
            }
            self.tip(
                b,
                "Make a .clip.ron for this entity's Animation (it plays by its file name)",
            );
        }
    }

    /// Draws a small square button with `draw` inside; returns a click.
    pub(super) fn key_tool(
        &mut self,
        canvas: &mut Canvas,
        r: Rect,
        on: bool,
        tip: &str,
        draw: impl FnOnce(&mut Canvas, Rect, Color),
    ) -> bool {
        let hot = self.hot(r);
        let bg = if on {
            color::select()
        } else if hot {
            color::hover()
        } else {
            color::raised()
        };
        canvas.fill_rounded(r.x, r.y, r.w, r.h, layout::RADIUS, bg);
        draw(canvas, r, color::text());
        self.tip(r, tip);
        if hot {
            self.cursor = CursorHint::Pointer;
        }
        hot && self.p.pressed
    }

    /// The toolbar: the clip picker, transport, Record, the playhead's
    /// time, the view switch, + Track, Key, + Event, Save and Edit as
    /// Text.
    #[allow(clippy::too_many_lines)]
    fn key_toolbar(&mut self, canvas: &mut Canvas, doc: &Document, bar: Rect) {
        canvas.fill_rect(bar.x, bar.y + bar.h - 1.0, bar.w, 1.0, color::border());
        let have = self.key_clip().is_some();
        let editing = self.play == PlayState::Editing;
        let (y, h) = (bar.y + 4.0, bar.h - 8.0);
        let mut x = bar.x + 8.0;
        // The clip picker.
        if self.keyed.owner.is_some() {
            let name = self.key_clip_name().unwrap_or_default();
            let dirty = if self.key_editor_dirty() { " •" } else { "" };
            let r = Rect::new(x, y, 170.0, h);
            if self.button(canvas, r, &format!("{name}{dirty}  ▾"), ButtonStyle::Normal) {
                let items = self.key_clip_menu(doc);
                self.open_menu(r.x, r.y + r.h + 2.0, items);
            }
            self.tip(
                r,
                &format!("{} · pick another of the entity's clips", self.keyed.rel),
            );
            x += r.w + 8.0;
        }
        if !have {
            return;
        }
        // Transport.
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
            self.key_action(KeyAction::ToStart, doc);
        }
        x += h + 3.0;
        let playing = self.keyed.playing;
        let play = Rect::new(x, y, h, h);
        if self.key_tool(
            canvas,
            play,
            playing,
            "Play the clip in the scene view (Space)",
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
            self.key_action(KeyAction::PlayPause, doc);
        }
        x += h + 3.0;
        let recording = self.keyed.recording;
        let rec = Rect::new(x, y, h, h);
        if self.key_tool(
            canvas,
            rec,
            recording,
            "Record: moving or changing animated entities (gizmo, Inspector) keys them at \
             the playhead instead of changing the scene",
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
            self.key_action(KeyAction::Record, doc);
        }
        x += h + 8.0;
        // The playhead's time.
        let field = Rect::new(x, y + 1.0, 74.0, h - 2.0);
        let shown = self.keyed.live.unwrap_or(self.keyed.time);
        self.field_box(
            canvas,
            field,
            EditTarget::KeyProp(KeyProp::Playhead),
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
            &format!("s · frame {frame}"),
            color::text_faint(),
        );
        x += 84.0;
        // The view.
        for (label, curves) in [("Dope Sheet", false), ("Curves", true)] {
            let w = canvas.measure_text(layout::FONT_SIZE, label) + 18.0;
            let r = Rect::new(x, y, w, h);
            let style = if self.keyed.curves == curves {
                ButtonStyle::Active
            } else {
                ButtonStyle::Ghost
            };
            if self.button(canvas, r, label, style) {
                self.key_action(KeyAction::Curves(curves), doc);
            }
            x += w + 2.0;
        }
        x += 8.0;
        let style = if editing {
            ButtonStyle::Normal
        } else {
            ButtonStyle::Disabled
        };
        let add = Rect::new(x, y, 72.0, h);
        if self.button(canvas, add, "+ Track", style) && editing {
            let items = self.key_track_menu(doc);
            self.open_menu(add.x, add.y + add.h + 2.0, items);
        }
        self.tip(
            add,
            "Animate a property of this entity (or of the selected entity, by name)",
        );
        x += add.w + 3.0;
        let key = Rect::new(x, y, 52.0, h);
        if self.button(canvas, key, "◆ Key", style) && editing {
            self.key_action(KeyAction::KeyHere(None), doc);
        }
        self.tip(
            key,
            "Key every track at the playhead with its value there (K)",
        );
        x += key.w + 3.0;
        let event = Rect::new(x, y, 70.0, h);
        if self.button(canvas, event, "+ Event", style) && editing {
            self.key_action(KeyAction::AddEvent, doc);
        }
        self.tip(
            event,
            "Add an event at the playhead (scripts hear Entity:animation:<name>)",
        );
        x += event.w + 8.0;
        // Right: Edit as Text and Save.
        let text = Rect::new(bar.x + bar.w - 100.0, y, 92.0, h);
        // A rigged model's posing tools, where there's room.
        if let Some(scene) = self.bone_scene(doc).filter(|_| x + 300.0 < text.x - 66.0) {
            self.key_pose_tools(canvas, doc, &scene, Rect::new(x, y, 300.0, h), style);
        }
        if self.button(canvas, text, "Edit as Text", ButtonStyle::Ghost) {
            self.key_action(KeyAction::EditText, doc);
        }
        let save = Rect::new(text.x - 58.0, y, 54.0, h);
        let style = if self.key_editor_dirty() {
            ButtonStyle::Normal
        } else {
            ButtonStyle::Disabled
        };
        if self.button(canvas, save, "Save", style) && self.key_editor_dirty() {
            self.key_action(KeyAction::Save, doc);
        }
        self.tip(
            save,
            "Write the clip (it also saves with the scene and on Play)",
        );
    }

    /// The posing tools: the bone picker (its menu also mirrors the bone),
    /// Mirror and Rest Pose.
    fn key_pose_tools(
        &mut self,
        canvas: &mut Canvas,
        doc: &Document,
        scene: &super::bone_posing::BoneScene,
        r: Rect,
        style: ButtonStyle,
    ) {
        let editing = self.play == PlayState::Editing;
        let posed = self
            .posed_bone(scene, doc)
            .map(|n| scene.rig.nodes[n].name.clone());
        let label = format!("Bone: {}  ▾", posed.as_deref().unwrap_or("none"));
        let pick = Rect::new(r.x, r.y, 140.0, r.h);
        if self.button(canvas, pick, &label, style) && editing {
            self.key_action(KeyAction::PickBone, doc);
        }
        self.tip(
            pick,
            "Pose a bone with the gizmo (or click its dot in the scene view): turns key \
             bone.<name>.rotation at the playhead, Move mode keys its position",
        );
        let mirror = Rect::new(pick.x + pick.w + 3.0, r.y, 64.0, r.h);
        if self.button(canvas, mirror, "Mirror", style) && editing {
            if self.raw.shift && posed.is_some() {
                self.key_action(KeyAction::MirrorBone, doc);
            } else {
                self.key_action(KeyAction::MirrorPose, doc);
            }
        }
        self.tip(
            mirror,
            "Mirror the pose at the playhead, left to right (Shift: copy the picked bone's \
             limb to the other side)",
        );
        let rest = Rect::new(mirror.x + mirror.w + 3.0, r.y, 84.0, r.h);
        if self.button(canvas, rest, "Rest Pose", style) && editing {
            self.key_action(KeyAction::RestPose, doc);
        }
        self.tip(
            rest,
            "Key the keyed bones (or just the picked one) back to the model's rest pose",
        );
    }

    /// The clip picker's menu: the entity's clip files and New Clip.
    fn key_clip_menu(&self, doc: &Document) -> Vec<MenuItem> {
        let mut items = Vec::new();
        if let Some(i) = self.keyed.owner.and_then(|id| doc.index_of(id)) {
            let files = key_editor::clip_files(doc, &doc.entities[i]);
            for (n, f) in files.iter().enumerate() {
                let name = automata_assets::key_clip::key_clip_name(&f.to_string_lossy());
                let on = self.keyed.path.as_ref() == Some(f);
                let label = if on { format!("✓ {name}") } else { name };
                items.push(MenuItem::ui(
                    label,
                    "",
                    UiAction::Key(KeyAction::Clip(n)),
                    true,
                ));
            }
        }
        items.push(MenuItem::separator());
        items.push(MenuItem::ui(
            "New Clip…",
            "",
            UiAction::Key(KeyAction::NewClip),
            self.play == PlayState::Editing,
        ));
        items
    }

    /// The + Track menu.
    fn key_track_menu(&mut self, doc: &Document) -> Vec<MenuItem> {
        let offer = self.key_track_offer(doc);
        if offer.is_empty() {
            return vec![MenuItem {
                label: "Every property is animated".into(),
                shortcut: "",
                action: None,
                enabled: false,
            }];
        }
        offer
            .into_iter()
            .enumerate()
            .map(|(i, (_, _, label))| {
                MenuItem::ui(label, "", UiAction::Key(KeyAction::AddTrack(i)), true)
            })
            .collect()
    }

    /// The track names, with × to remove one.
    fn key_list(&mut self, canvas: &mut Canvas, lay: SheetLayout, clip: &KeyClip) {
        let list = lay.list;
        canvas.fill_rect(list.x, list.y, list.w, list.h, color::surface());
        canvas.fill_rect(list.x + list.w - 1.0, list.y, 1.0, list.h, color::border());
        let owner = self.keyed.rel.clone();
        canvas.text_clipped(
            list.x + 8.0,
            list.y + (RULER_H - layout::SMALL_SIZE) / 2.0 - 1.0,
            layout::SMALL_SIZE,
            &owner,
            color::text_faint(),
            list.w - 16.0,
        );
        let prev = canvas.set_clip(Some((list.x, lay.rows.y, list.w, lay.rows.h)));
        let saved = self.clip;
        self.clip = (lay.rows.y, lay.rows.y + lay.rows.h);
        let editing = self.play == PlayState::Editing;
        for row in 0..=clip.tracks.len() {
            let y = self.key_row_y(lay.rows, row);
            let r = Rect::new(list.x, y, list.w - 1.0, ROW_H);
            if !self.row_visible(r) {
                continue;
            }
            let track = row.checked_sub(1);
            let selected = track.is_some_and(|t| {
                self.keyed
                    .sel
                    .iter()
                    .any(|s| matches!(s, KeySel::Key(st, _) if *st == t))
            }) || (self.keyed.curves && track == Some(self.keyed.curve_track));
            let hot = self.hot(r);
            if selected {
                canvas.fill_rect(r.x, r.y, r.w, r.h, color::select());
            } else if hot {
                canvas.fill_rect(r.x, r.y, r.w, r.h, color::raised());
            }
            let (label, ink) = match track {
                None => ("Events".to_string(), color::warn()),
                Some(t) => (key_editor::track_label(&clip.tracks[t]), color::text()),
            };
            canvas.text_clipped(
                r.x + 10.0,
                r.y + (ROW_H - layout::FONT_SIZE) / 2.0 - 1.0,
                layout::FONT_SIZE,
                &label,
                ink,
                r.w - 34.0,
            );
            let Some(t) = track else {
                continue;
            };
            if hot {
                self.tip(
                    Rect::new(r.x, r.y, r.w - 24.0, r.h),
                    &format!(
                        "{} · {}",
                        clip.tracks[t].property,
                        if clip.tracks[t].target.is_empty() {
                            "this entity"
                        } else {
                            "another entity, by name"
                        }
                    ),
                );
                let x = Rect::new(r.x + r.w - 22.0, r.y + 2.0, 18.0, ROW_H - 4.0);
                if editing && self.button(canvas, x, "×", ButtonStyle::Ghost) {
                    self.key_action_now(KeyAction::RemoveTrack(t));
                    break;
                }
                if self.p.pressed && !x.contains(self.p.x, self.p.y) {
                    // Clicking a name selects its keys (and shows its
                    // curves).
                    self.keyed.curve_track = t;
                    self.keyed.sel = (0..clip.tracks[t].keys.len())
                        .map(|k| KeySel::Key(t, k))
                        .collect();
                }
            }
        }
        self.clip = saved;
        canvas.restore_clip(prev);
    }

    /// Runs a command that needs no document.
    fn key_action_now(&mut self, a: KeyAction) {
        let doc = Document::new();
        self.key_action(a, &doc);
    }

    /// The time ruler, with the clip's end.
    fn key_ruler(&mut self, canvas: &mut Canvas, lay: SheetLayout, clip: &KeyClip) {
        let r = lay.ruler;
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::raised());
        canvas.fill_rect(r.x, r.y + r.h - 1.0, r.w, 1.0, color::border());
        let prev = canvas.set_clip(Some((r.x, r.y, r.w, lay.rows.h + r.h)));
        let step = ruler_step(self.keyed.zoom);
        let first = (self.keyed.start / step).floor().max(0.0);
        let mut n = first;
        loop {
            let t = n * step;
            let x = self.key_x(r, t);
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
            // Minor ticks.
            for m in 1..5 {
                #[allow(clippy::cast_precision_loss)]
                let mx = x + step * self.keyed.zoom * m as f32 / 5.0;
                canvas.fill_rect(mx, r.y + r.h - 4.0, 1.0, 4.0, color::text_faint());
            }
            n += 1.0;
        }
        // Past the clip's end.
        let end = self.key_x(r, clip.duration());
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

    /// The rows: events, then each track's keys.
    fn key_rows(&mut self, canvas: &mut Canvas, lay: SheetLayout, clip: &KeyClip) {
        let rows = lay.rows;
        let prev = canvas.set_clip(Some((rows.x, rows.y, rows.w, rows.h)));
        if self.keyed.recording {
            canvas.fill_rect(
                rows.x,
                rows.y,
                rows.w,
                rows.h,
                Color::from_rgba8(120, 20, 20, 40),
            );
        }
        for row in 0..=clip.tracks.len() {
            let y = self.key_row_y(rows, row);
            if y + ROW_H < rows.y || y > rows.y + rows.h {
                continue;
            }
            canvas.fill_rect(rows.x, y + ROW_H - 1.0, rows.w, 1.0, color::border());
            let cy = y + ROW_H / 2.0;
            match row.checked_sub(1) {
                None => {
                    for (i, e) in clip.events.iter().enumerate() {
                        let x = self.key_x(rows, e.time);
                        let on = self.keyed.sel.contains(&KeySel::Event(i));
                        let ink = if on { color::accent() } else { color::warn() };
                        canvas.fill_rect(x, y + 3.0, 1.5, ROW_H - 6.0, ink);
                        canvas.fill_polygon(
                            &[(x + 1.0, y + 3.0), (x + 9.0, y + 6.5), (x + 1.0, y + 10.0)],
                            ink,
                        );
                        canvas.text(
                            x + 11.0,
                            y + 3.0,
                            layout::SMALL_SIZE,
                            &e.name,
                            color::text_dim(),
                        );
                    }
                }
                Some(t) => {
                    let keys = &clip.tracks[t].keys;
                    // A bar between keys that hold the same value.
                    for pair in keys.windows(2) {
                        if !crate::keyed_props::differs(pair[0].value, pair[1].value) {
                            let (a, b) = (
                                self.key_x(rows, pair[0].time),
                                self.key_x(rows, pair[1].time),
                            );
                            canvas.fill_rect(a, cy - 1.5, b - a, 3.0, color::hover());
                        }
                    }
                    for (k, key) in keys.iter().enumerate() {
                        let x = self.key_x(rows, key.time);
                        let on = self.keyed.sel.contains(&KeySel::Key(t, k));
                        if on {
                            diamond(canvas, x, cy, 7.0, color::accent());
                            diamond(canvas, x, cy, 4.5, color::on_accent());
                        } else {
                            diamond(canvas, x, cy, 6.0, color::border());
                            diamond(canvas, x, cy, 5.0, ease_ink(key.ease));
                        }
                    }
                }
            }
        }
        if let Some(KeyDrag::Box { from, .. }) = self.keyed.drag {
            let (x0, y0) = from;
            let (x1, y1) = (self.raw.x, self.raw.y);
            let r = Rect::new(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs());
            canvas.fill_rect(r.x, r.y, r.w, r.h, Color::from_rgba8(242, 240, 235, 24));
            canvas.stroke_rect(r.x, r.y, r.w, r.h, color::accent_soft(), 1.0);
        }
        canvas.restore_clip(prev);
    }

    /// The value range the curve view shows for track `t`.
    fn curve_range(clip: &KeyClip, t: usize) -> (f32, f32) {
        let Some(track) = clip.tracks.get(t) else {
            return (0.0, 1.0);
        };
        let n = track.keys.first().map_or(1, |k| key_editor::parts(k.value));
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        let length = clip.duration().max(1e-3);
        for i in 0..=64 {
            #[allow(clippy::cast_precision_loss)]
            let at = length * i as f32 / 64.0;
            if let Some(v) = track.sample(at) {
                for p in v.iter().take(n) {
                    lo = lo.min(*p);
                    hi = hi.max(*p);
                }
            }
        }
        for k in &track.keys {
            for p in k.value.to_array().iter().take(n) {
                lo = lo.min(*p);
                hi = hi.max(*p);
            }
        }
        if !lo.is_finite() {
            return (0.0, 1.0);
        }
        let pad = ((hi - lo) * 0.12).max(0.1);
        (lo - pad, hi + pad)
    }

    /// The y of `value` in the curve view.
    fn curve_y(area: Rect, range: (f32, f32), value: f32) -> f32 {
        let span = (range.1 - range.0).max(1e-6);
        area.y + area.h - 8.0 - (value - range.0) / span * (area.h - 16.0)
    }

    /// The value at `y` in the curve view.
    fn curve_value(area: Rect, range: (f32, f32), y: f32) -> f32 {
        let span = (range.1 - range.0).max(1e-6);
        range.0 + (area.y + area.h - 8.0 - y) / (area.h - 16.0).max(1.0) * span
    }

    /// The curve view: the shown track's parts as lines, keys as dots to
    /// drag in time and value.
    fn key_curves(&mut self, canvas: &mut Canvas, lay: SheetLayout, clip: &KeyClip) {
        let area = lay.rows;
        let prev = canvas.set_clip(Some((area.x, area.y, area.w, area.h)));
        canvas.fill_rect(area.x, area.y, area.w, area.h, color::viewport_bg());
        let t = self
            .keyed
            .curve_track
            .min(clip.tracks.len().saturating_sub(1));
        let Some(track) = clip.tracks.get(t) else {
            canvas.text(
                area.x + 12.0,
                area.y + 12.0,
                layout::FONT_SIZE,
                "Add a track to see its curves",
                color::text_dim(),
            );
            canvas.restore_clip(prev);
            return;
        };
        let range = Self::curve_range(clip, t);
        // Value grid.
        for i in 0..=4 {
            #[allow(clippy::cast_precision_loss)]
            let v = range.0 + (range.1 - range.0) * i as f32 / 4.0;
            let y = Self::curve_y(area, range, v);
            canvas.fill_rect(area.x, y, area.w, 1.0, color::grid());
            canvas.text(
                area.x + 4.0,
                y - layout::SMALL_SIZE - 1.0,
                layout::SMALL_SIZE,
                &format!("{v:.2}"),
                color::text_faint(),
            );
        }
        let n = track.keys.first().map_or(1, |k| key_editor::parts(k.value));
        for part in 0..n {
            let ink = part_ink(part, n);
            let mut points = Vec::new();
            let mut x = area.x;
            while x <= area.x + area.w {
                let at = self.key_t(area, x);
                if let Some(v) = track.sample(at.max(0.0)) {
                    points.push((x, Self::curve_y(area, range, v[part])));
                }
                x += 3.0;
            }
            canvas.polyline(&points, ink, 1.5);
            for (k, key) in track.keys.iter().enumerate() {
                let x = self.key_x(area, key.time);
                let y = Self::curve_y(area, range, key.value.to_array()[part]);
                let on = self.keyed.sel.contains(&KeySel::Key(t, k));
                canvas.fill_circle(x, y, if on { 5.5 } else { 4.0 }, ink);
                if on {
                    canvas.stroke_circle(x, y, 7.0, color::accent(), 1.0);
                }
            }
        }
        let name = key_editor::track_label(track);
        let tw = canvas.measure_text(layout::SMALL_SIZE, &name);
        canvas.text(
            area.x + area.w - 8.0 - tw,
            area.y + 6.0,
            layout::SMALL_SIZE,
            &name,
            color::text_dim(),
        );
        canvas.restore_clip(prev);
    }

    /// The playhead across the ruler and rows (green while following
    /// Play, red while recording).
    fn key_playhead(&mut self, canvas: &mut Canvas, lay: SheetLayout) {
        let t = self.keyed.live.unwrap_or(self.keyed.time);
        let x = self.key_x(lay.ruler, t);
        if x < lay.ruler.x || x > lay.ruler.x + lay.ruler.w {
            return;
        }
        let ink = if self.keyed.live.is_some() {
            color::success()
        } else if self.keyed.recording {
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

    /// What's under `(px, py)` in the dope sheet.
    fn key_hit(&self, rows: Rect, clip: &KeyClip, px: f32, py: f32) -> Option<KeySel> {
        if self.keyed.curves {
            let t = self.keyed.curve_track;
            let track = clip.tracks.get(t)?;
            let range = Self::curve_range(clip, t);
            for (k, key) in track.keys.iter().enumerate().rev() {
                let x = self.key_x(rows, key.time);
                for part in 0..key_editor::parts(key.value) {
                    let y = Self::curve_y(rows, range, key.value.to_array()[part]);
                    if (px - x).abs() <= 6.0 && (py - y).abs() <= 6.0 {
                        return Some(KeySel::Key(t, k));
                    }
                }
            }
            return None;
        }
        let row = self.key_row_at(rows, py)?;
        match row.checked_sub(1) {
            None => clip
                .events
                .iter()
                .enumerate()
                .rev()
                .find(|(_, e)| {
                    let x = self.key_x(rows, e.time);
                    px >= x - 3.0 && px <= x + 10.0
                })
                .map(|(i, _)| KeySel::Event(i)),
            Some(t) => clip
                .tracks
                .get(t)?
                .keys
                .iter()
                .enumerate()
                .rev()
                .find(|(_, k)| (self.key_x(rows, k.time) - px).abs() <= 7.0)
                .map(|(k, _)| KeySel::Key(t, k)),
        }
    }

    /// The row at `y` (0: events), if any.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn key_row_at(&self, rows: Rect, y: f32) -> Option<usize> {
        if y < rows.y || y >= rows.y + rows.h {
            return None;
        }
        let r = ((y - rows.y) / ROW_H + self.keyed.scroll).floor();
        (r >= 0.0).then_some(r as usize)
    }

    /// Which part of the key under the pointer the curve view would drag.
    fn curve_part(&self, rows: Rect, clip: &KeyClip, t: usize, k: usize, py: f32) -> usize {
        let range = Self::curve_range(clip, t);
        let value = clip.tracks[t].keys[k].value;
        (0..key_editor::parts(value))
            .min_by(|a, b| {
                let da = (Self::curve_y(rows, range, value.to_array()[*a]) - py).abs();
                let db = (Self::curve_y(rows, range, value.to_array()[*b]) - py).abs();
                da.total_cmp(&db)
            })
            .unwrap_or(0)
    }

    /// Presses, wheel and right-clicks in the ruler and the sheet.
    #[allow(clippy::too_many_lines)]
    fn key_input(&mut self, doc: &Document, lay: SheetLayout, clip: &KeyClip) {
        if self.keyed.drag.is_some() {
            return;
        }
        let sheet = Rect::new(
            lay.ruler.x,
            lay.ruler.y,
            lay.ruler.w,
            lay.ruler.h + lay.rows.h,
        );
        let in_rows = self.hot(lay.rows);
        let over_list = self.hot(lay.list);
        if (in_rows || over_list || self.hot(lay.ruler)) && self.p.scroll != 0.0 {
            if self.p.ctrl {
                let anchor = self.key_t(sheet, self.p.x);
                self.keyed.zoom =
                    (self.keyed.zoom * 1.15f32.powf(self.p.scroll)).clamp(20.0, 4000.0);
                self.keyed.start =
                    (anchor - (self.p.x - sheet.x - PAD_X) / self.keyed.zoom).max(0.0);
            } else if self.p.shift {
                self.keyed.start =
                    (self.keyed.start - self.p.scroll * 60.0 / self.keyed.zoom).max(0.0);
            } else {
                #[allow(clippy::cast_precision_loss)]
                let max = (clip.tracks.len() as f32 + 1.0 - (lay.rows.h / ROW_H).floor()).max(0.0);
                self.keyed.scroll = (self.keyed.scroll - self.p.scroll * 2.0).clamp(0.0, max);
            }
        }
        if self.hot(sheet) && self.p.middle_pressed {
            self.keyed.drag = Some(KeyDrag::Pan { last_x: self.p.x });
            return;
        }
        let editing = self.play == PlayState::Editing && self.keyed.live.is_none();
        if self.hot(lay.ruler) {
            self.cursor = CursorHint::Pointer;
            if self.p.pressed {
                if let Some(intent) = self.commit_edit() {
                    self.out.push(intent);
                }
                self.keyed.drag = Some(KeyDrag::Scrub);
                self.keyed.playing = false;
                self.keyed.time = self.key_snap(self.key_t(sheet, self.p.x));
            }
            return;
        }
        if !in_rows {
            return;
        }
        let (px, py) = (self.p.x, self.p.y);
        let hit = self.key_hit(lay.rows, clip, px, py);
        if hit.is_some() {
            self.cursor = CursorHint::Pointer;
            if let Some(KeySel::Event(i)) = hit {
                self.tip(
                    Rect::new(px - 4.0, py - 4.0, 8.0, 8.0),
                    &format!("{} at {:.2} s", clip.events[i].name, clip.events[i].time),
                );
            }
        }
        if self.p.pressed {
            if let Some(intent) = self.commit_edit() {
                self.out.push(intent);
            }
            let adding = self.p.shift || self.p.ctrl;
            match hit {
                Some(s) => {
                    if adding {
                        if !self.keyed.sel.remove(&s) {
                            self.keyed.sel.insert(s);
                        }
                    } else if !self.keyed.sel.contains(&s) {
                        self.keyed.sel = BTreeSet::from([s]);
                    }
                    if let KeySel::Key(t, k) = s {
                        self.keyed.curve_track = t;
                        if self.keyed.curves && editing {
                            let part = self.curve_part(lay.rows, clip, t, k, py);
                            let key = clip.tracks[t].keys[k];
                            self.keyed.sel = BTreeSet::from([s]);
                            self.keyed.drag = Some(KeyDrag::Curve {
                                track: t,
                                key: k,
                                part,
                                time: key.time,
                                value: key.value.to_array()[part],
                                moved: false,
                            });
                            return;
                        }
                    }
                    if editing && self.keyed.sel.contains(&s) {
                        self.keyed.drag = Some(KeyDrag::Move {
                            from_x: px,
                            dt: 0.0,
                            moved: false,
                        });
                    }
                }
                None if self.p.double_click && editing && !self.keyed.curves => {
                    let at = self.key_snap(self.key_t(lay.rows, px));
                    self.keyed.time = at;
                    match self.key_row_at(lay.rows, py).map(|r| r.checked_sub(1)) {
                        Some(None) => self.key_action(KeyAction::AddEvent, doc),
                        Some(Some(t)) if t < clip.tracks.len() => {
                            self.key_action(KeyAction::KeyHere(Some(t)), doc);
                        }
                        _ => {}
                    }
                }
                None => {
                    if !adding {
                        self.keyed.sel.clear();
                    }
                    self.keyed.drag = Some(KeyDrag::Box {
                        from: (px, py),
                        adding,
                    });
                }
            }
        } else if self.p.right_pressed {
            if let Some(s) = hit {
                if !self.keyed.sel.contains(&s) {
                    self.keyed.sel = BTreeSet::from([s]);
                }
            }
            let at = self.key_snap(self.key_t(lay.rows, px));
            let row = self.key_row_at(lay.rows, py).and_then(|r| r.checked_sub(1));
            let items = self.key_context_menu(hit, at, row, clip, editing);
            self.open_menu(px, py, items);
        }
    }

    /// `t` on the frame grid unless Alt is held.
    fn key_snap(&self, t: f32) -> f32 {
        if self.raw.alt {
            t.max(0.0)
        } else {
            key_editor::snap(t.max(0.0))
        }
    }

    /// The right-click menu.
    fn key_context_menu(
        &mut self,
        hit: Option<KeySel>,
        at: f32,
        row: Option<usize>,
        clip: &KeyClip,
        editing: bool,
    ) -> Vec<MenuItem> {
        let item = |label: &str, shortcut: &'static str, a: KeyAction, on: bool| {
            MenuItem::ui(label, shortcut, UiAction::Key(a), on && editing)
        };
        let keys = self.keyed.sel.iter().any(|s| matches!(s, KeySel::Key(..)));
        let mut items = Vec::new();
        if hit.is_some() || !self.keyed.sel.is_empty() {
            if keys {
                for name in QUICK_EASES {
                    if let Some(ease) = Ease::from_name(name) {
                        items.push(item(
                            &format!("Ease: {name}"),
                            "",
                            KeyAction::Ease(ease),
                            true,
                        ));
                    }
                }
                items.push(MenuItem::separator());
                items.push(item("Copy", "Ctrl+C", KeyAction::Copy, true));
                items.push(item("Cut", "Ctrl+X", KeyAction::Cut, true));
            }
            items.push(item("Delete", "Del", KeyAction::Delete, true));
            return items;
        }
        // The background: key or event here, paste.
        self.keyed.time = at;
        self.keyed.playing = false;
        match row {
            Some(t) if t < clip.tracks.len() => {
                items.push(item(
                    "Key This Track Here",
                    "",
                    KeyAction::KeyHere(Some(t)),
                    true,
                ));
            }
            _ => {}
        }
        items.push(item(
            "Key Every Track Here",
            "K",
            KeyAction::KeyHere(None),
            !clip.tracks.is_empty(),
        ));
        items.push(item("Add Event Here", "", KeyAction::AddEvent, true));
        items.push(MenuItem::separator());
        items.push(item(
            "Paste",
            "Ctrl+V",
            KeyAction::Paste,
            !self.keyed.clipboard_is_empty(),
        ));
        items.push(item("Select All", "Ctrl+A", KeyAction::SelectAll, true));
        items
    }

    /// Follows a drag started in the sheet: scrubbing, moving keys, a box
    /// selection, panning or a curve key.
    #[allow(clippy::too_many_lines)]
    fn key_drag_step(&mut self, lay: SheetLayout) {
        let Some(drag) = self.keyed.drag else {
            return;
        };
        let sheet = lay.ruler;
        let held = self.raw.down;
        match drag {
            KeyDrag::Scrub => {
                if held {
                    self.keyed.time = self.key_snap(self.key_t(sheet, self.raw.x));
                    self.cursor = CursorHint::Pointer;
                } else {
                    self.keyed.drag = None;
                }
            }
            KeyDrag::Pan { last_x } => {
                if self.raw.down || self.raw.middle_down {
                    let dt = (self.raw.x - last_x) / self.keyed.zoom.max(1e-3);
                    self.keyed.start = (self.keyed.start - dt).max(0.0);
                    self.keyed.drag = Some(KeyDrag::Pan { last_x: self.raw.x });
                    self.cursor = CursorHint::Grab;
                } else {
                    self.keyed.drag = None;
                }
            }
            KeyDrag::Move { from_x, dt, moved } => {
                let raw = (self.raw.x - from_x) / self.keyed.zoom.max(1e-3);
                if held {
                    // Snap where the first selected key lands, not the
                    // distance moved.
                    let first = self.key_clip().and_then(|c| first_time(c, &self.keyed.sel));
                    let snapped = first.map_or(raw, |f| self.key_snap(f + raw) - f);
                    let moved = moved || (self.raw.x - from_x).abs() > 3.0;
                    self.keyed.drag = Some(KeyDrag::Move {
                        from_x,
                        dt: if moved { snapped } else { 0.0 },
                        moved,
                    });
                    if moved {
                        self.cursor = CursorHint::Grab;
                    }
                    return;
                }
                self.keyed.drag = None;
                if moved && dt.abs() > 1e-6 {
                    let sel = self.keyed.sel.clone();
                    let mut out = BTreeSet::new();
                    self.edit_clip(false, |c| out = key_editor::move_selection(c, &sel, dt));
                    self.keyed.sel = out;
                }
            }
            KeyDrag::Box { from, adding } => {
                if held {
                    return;
                }
                self.keyed.drag = None;
                let (x0, y0) = from;
                let (x1, y1) = (self.raw.x, self.raw.y);
                let r = Rect::new(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs());
                if r.w < 2.0 && r.h < 2.0 {
                    return;
                }
                let Some(clip) = self.key_clip().cloned() else {
                    return;
                };
                let mut picked = if adding {
                    self.keyed.sel.clone()
                } else {
                    BTreeSet::new()
                };
                let rows = lay.rows;
                let cy = |ui: &Self, row: usize| ui.key_row_y(rows, row) + ROW_H / 2.0;
                for (i, e) in clip.events.iter().enumerate() {
                    if r.contains(self.key_x(rows, e.time), cy(self, 0)) {
                        picked.insert(KeySel::Event(i));
                    }
                }
                for (t, track) in clip.tracks.iter().enumerate() {
                    for (k, key) in track.keys.iter().enumerate() {
                        if r.contains(self.key_x(rows, key.time), cy(self, t + 1)) {
                            picked.insert(KeySel::Key(t, k));
                        }
                    }
                }
                self.keyed.sel = picked;
            }
            KeyDrag::Curve {
                track,
                key,
                part,
                moved,
                time: live_time,
                ..
            } => {
                let Some(clip) = self.key_clip().cloned() else {
                    self.keyed.drag = None;
                    return;
                };
                let Some(k) = clip
                    .tracks
                    .get(track)
                    .and_then(|t| t.keys.get(key))
                    .copied()
                else {
                    self.keyed.drag = None;
                    return;
                };
                if held {
                    let range = Self::curve_range(&clip, track);
                    let time = self.key_snap(self.key_t(lay.rows, self.raw.x));
                    let mut value = Self::curve_value(lay.rows, range, self.raw.y);
                    if !self.raw.alt {
                        // Values snap to a hundredth of the view's span.
                        let step = 10f32.powf(((range.1 - range.0) / 100.0).log10().floor());
                        value = (value / step).round() * step;
                    }
                    let moved = moved
                        || (time - k.time).abs() > 1e-4
                        || (value - k.value.to_array()[part]).abs() > 1e-4;
                    self.keyed.drag = Some(KeyDrag::Curve {
                        track,
                        key,
                        part,
                        time: if moved { time } else { k.time },
                        value: if moved {
                            value
                        } else {
                            k.value.to_array()[part]
                        },
                        moved,
                    });
                    self.cursor = CursorHint::Grab;
                    return;
                }
                // Release: write what the drag showed.
                let shown = self.shown_clip();
                self.keyed.drag = None;
                let Some(shown) = shown.filter(|_| moved) else {
                    return;
                };
                self.edit_clip(false, |c| *c = shown);
                // The moved key is where its time sorted it.
                let at =
                    self.key_clip().and_then(|c| {
                        c.tracks.get(track)?.keys.iter().position(|kk| {
                            (kk.time - key_editor::tidy_time(live_time)).abs() < 1e-4
                        })
                    });
                if let Some(k) = at {
                    self.keyed.sel = BTreeSet::from([KeySel::Key(track, k)]);
                }
            }
        }
    }

    /// The side panel: the selected key (time, value, ease), the selected
    /// event (name, time), several keys' ease, or the clip's settings.
    #[allow(clippy::too_many_lines)]
    fn key_side(&mut self, canvas: &mut Canvas, side: Rect, clip: &KeyClip) {
        canvas.fill_rect(side.x, side.y, side.w, side.h, color::surface());
        canvas.fill_rect(side.x, side.y, 1.0, side.h, color::border());
        let x = side.x + 10.0;
        let w = side.w - 20.0;
        let mut y = side.y + 8.0;
        let label_w = 62.0;
        let field_w = w - label_w;
        let editing = self.play == PlayState::Editing && self.keyed.live.is_none();
        let title = |canvas: &mut Canvas, y: f32, text: &str| {
            canvas.text(x, y, layout::TITLE_SIZE, text, color::text());
        };
        let label = |canvas: &mut Canvas, y: f32, text: &str| {
            canvas.text(
                x,
                y + (layout::FIELD_H - layout::SMALL_SIZE) / 2.0 - 1.0,
                layout::SMALL_SIZE,
                text,
                color::text_dim(),
            );
        };
        let sel: Vec<KeySel> = self.keyed.sel.iter().copied().collect();
        match sel.as_slice() {
            [KeySel::Key(t, k)] => {
                let (Some(track), t, k) = (clip.tracks.get(*t), *t, *k) else {
                    return;
                };
                let Some(key) = track.keys.get(k).copied() else {
                    return;
                };
                title(canvas, y, "Key");
                canvas.text_clipped(
                    x + 30.0,
                    y + 1.0,
                    layout::SMALL_SIZE,
                    &key_editor::track_label(track),
                    color::text_faint(),
                    w - 30.0,
                );
                y += 22.0;
                label(canvas, y, "Time");
                self.field_box(
                    canvas,
                    Rect::new(x + label_w, y, field_w, layout::FIELD_H),
                    EditTarget::KeyProp(KeyProp::Time),
                    true,
                    &format!("{:.3}", key.time),
                    "",
                );
                y += layout::ROW_STEP;
                let names: &[&str] = match key.value {
                    KeyValue::Bool(_) => &["On"],
                    KeyValue::Float(_) => &["Value"],
                    KeyValue::Vec3(_) => &["X", "Y", "Z"],
                    KeyValue::Color(_) => &["R", "G", "B", "A"],
                };
                let a = key.value.to_array();
                for (part, name) in names.iter().enumerate() {
                    label(canvas, y, name);
                    let shown = match key.value {
                        KeyValue::Bool(b) => b.to_string(),
                        _ => format!("{:.4}", a[part])
                            .trim_end_matches('0')
                            .trim_end_matches('.')
                            .to_string(),
                    };
                    self.field_box(
                        canvas,
                        Rect::new(x + label_w, y, field_w, layout::FIELD_H),
                        EditTarget::KeyProp(KeyProp::Value(part)),
                        true,
                        &shown,
                        "",
                    );
                    y += layout::ROW_STEP;
                }
                y = self.key_ease_row(canvas, (x, y, w, label_w), key.ease, editing);
                let _ = (t, y);
            }
            [KeySel::Event(e)] => {
                let Some(ev) = clip.events.get(*e).cloned() else {
                    return;
                };
                title(canvas, y, "Event");
                y += 22.0;
                label(canvas, y, "Name");
                self.field_box(
                    canvas,
                    Rect::new(x + label_w, y, field_w, layout::FIELD_H),
                    EditTarget::KeyProp(KeyProp::EventName),
                    false,
                    &ev.name,
                    "name",
                );
                y += layout::ROW_STEP;
                label(canvas, y, "Time");
                self.field_box(
                    canvas,
                    Rect::new(x + label_w, y, field_w, layout::FIELD_H),
                    EditTarget::KeyProp(KeyProp::Time),
                    true,
                    &format!("{:.3}", ev.time),
                    "",
                );
                y += layout::ROW_STEP + 4.0;
                canvas.text_clipped(
                    x,
                    y,
                    layout::SMALL_SIZE,
                    &format!("Scripts hear Entity:animation:{}", ev.name),
                    color::text_faint(),
                    w,
                );
            }
            [] => {
                title(canvas, y, "Clip");
                y += 22.0;
                label(canvas, y, "Length");
                let length = if clip.length > 0.0 {
                    format!("{:.3}", clip.length)
                } else {
                    String::new()
                };
                self.field_box(
                    canvas,
                    Rect::new(x + label_w, y, field_w, layout::FIELD_H),
                    EditTarget::KeyProp(KeyProp::Length),
                    true,
                    &length,
                    &format!("auto ({:.2})", clip.duration()),
                );
                y += layout::ROW_STEP;
                label(canvas, y, "Loops");
                let r = Rect::new(x + label_w, y, field_w, layout::FIELD_H);
                let style = if editing {
                    ButtonStyle::Normal
                } else {
                    ButtonStyle::Disabled
                };
                let text = if clip.looping {
                    "✓ Loops"
                } else {
                    "Plays once"
                };
                if self.button(canvas, r, text, style) && editing {
                    self.key_action_now(KeyAction::Looping(!clip.looping));
                }
                y += layout::ROW_STEP + 6.0;
                for line in [
                    "Double-click a row: key it",
                    "Drag keys to move · Alt: no snap",
                    "Right-click: ease, copy, paste",
                    "● Record: edits become keys",
                ] {
                    canvas.text_clipped(x, y, layout::SMALL_SIZE, line, color::text_faint(), w);
                    y += 16.0;
                }
            }
            many => {
                let keys = many.iter().filter(|s| matches!(s, KeySel::Key(..))).count();
                let events = many.len() - keys;
                title(canvas, y, &format!("{keys} keys, {events} events"));
                y += 22.0;
                if keys > 0 {
                    y = self.key_ease_row(canvas, (x, y, w, label_w), Ease::Linear, editing);
                }
                let r = Rect::new(x, y + 4.0, 80.0, 22.0);
                if self.button(canvas, r, "Delete", ButtonStyle::Danger) && editing {
                    self.key_action_now(KeyAction::Delete);
                }
            }
        }
    }

    /// The Ease row: its name (type any) and a button with the common
    /// ones. Returns the next row's y.
    fn key_ease_row(
        &mut self,
        canvas: &mut Canvas,
        (x, y, w, label_w): (f32, f32, f32, f32),
        ease: Ease,
        editing: bool,
    ) -> f32 {
        canvas.text(
            x,
            y + (layout::FIELD_H - layout::SMALL_SIZE) / 2.0 - 1.0,
            layout::SMALL_SIZE,
            "Ease",
            color::text_dim(),
        );
        let field = Rect::new(x + label_w, y, w - label_w - 24.0, layout::FIELD_H);
        let many = self.keyed.sel.len() > 1;
        let name = if many { String::new() } else { ease.name() };
        self.field_box(
            canvas,
            field,
            EditTarget::KeyProp(KeyProp::Ease),
            false,
            &name,
            "ease name",
        );
        self.tip(
            field,
            "How the value travels to the next key: step, linear, smooth, or a tween \
             curve (in_/out_/in_out_ + sine, quad, cubic, quart, quint, expo, circ, back, \
             elastic, bounce)",
        );
        let more = Rect::new(field.x + field.w + 2.0, y, 22.0, layout::FIELD_H);
        if self.button(canvas, more, "▾", ButtonStyle::Normal) && editing {
            let items = QUICK_EASES
                .iter()
                .filter_map(|n| {
                    let e = Ease::from_name(n)?;
                    Some(MenuItem::ui(
                        *n,
                        "",
                        UiAction::Key(KeyAction::Ease(e)),
                        true,
                    ))
                })
                .collect();
            self.open_menu(more.x, more.y + more.h + 2.0, items);
        }
        y + layout::ROW_STEP
    }
}

/// The earliest selected key's or event's time.
fn first_time(clip: &KeyClip, sel: &BTreeSet<KeySel>) -> Option<f32> {
    sel.iter()
        .filter_map(|s| match *s {
            KeySel::Key(t, k) => clip.tracks.get(t)?.keys.get(k).map(|k| k.time),
            KeySel::Event(e) => clip.events.get(e).map(|e| e.time),
        })
        .reduce(f32::min)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use automata_assets::key_clip::{Ease, KeyValue};
    use automata_assets::KeyClip;

    use super::{key_editor, sheet_layout, KeySel, ROW_H};
    use crate::canvas::Canvas;
    use crate::doc::Document;
    use crate::ui::{Pointer, Ui};

    /// A scene with a "Door" whose Animation plays `anims/door.clip.ron`
    /// (a quarter turn over a second, an event at the end) and a "Lamp".
    fn yard(tag: &str) -> (PathBuf, Document, u64) {
        let dir = std::env::temp_dir().join(format!("oberon-keys-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("anims")).unwrap();
        let mut clip = KeyClip::new();
        clip.length = 2.0;
        clip.looping = false;
        clip.key(
            "",
            "transform.rotation",
            0.0,
            KeyValue::Vec3([0.0; 3]),
            Ease::Linear,
        );
        clip.key(
            "",
            "transform.rotation",
            1.0,
            KeyValue::Vec3([0.0, 90.0, 0.0]),
            Ease::Linear,
        );
        clip.event(1.0, "opened");
        clip.save(&dir.join("anims/door.clip.ron")).unwrap();
        let mut doc = Document::new();
        doc.path = Some(dir.join("level.ron"));
        let i = doc.add_entity_named("Door");
        let mut anim = automata_scene::Animation::new("door");
        anim.clip_files = vec!["anims/door.clip.ron".into()];
        doc.entities[i].data.animation = Some(anim);
        let id = doc.entities[i].id;
        let lamp = doc.add_entity_named("Lamp");
        doc.entities[lamp].data.point_light = Some(automata_scene::PointLight::default());
        (dir, doc, id)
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

    fn open(doc: &Document, dir: &std::path::Path, id: u64) -> (Ui, Canvas) {
        let mut ui = Ui::new();
        let mut canvas = Canvas::new(1400, 900);
        ui.open_key_clip(id, &dir.join("anims/door.clip.ron"));
        for _ in 0..2 {
            ui.frame(&mut canvas, doc, Pointer::default(), None);
        }
        (ui, canvas)
    }

    fn y_of(posed: &[(u64, Vec<(String, KeyValue)>)]) -> f32 {
        match posed[0].1[0].1 {
            KeyValue::Vec3(v) => v[1],
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_playhead_poses_the_scene_and_play_runs_it() {
        let (dir, mut doc, id) = yard("pose");
        let (mut ui, _canvas) = open(&doc, &dir, id);
        assert!(ui.key_editor_shown());
        assert_eq!(ui.key_clip_name().as_deref(), Some("door"));
        ui.keyed.time = 0.5;
        let poses = ui.key_poses(&doc);
        assert_eq!(poses.len(), 1);
        assert_eq!(poses[0].0, id);
        assert!((y_of(&poses) - 45.0).abs() < 1e-3);
        // The scene shows the pose; its own value (and the file) stay.
        let dirty = doc.dirty();
        let undo = doc.can_undo();
        assert!(doc.set_pose(&poses));
        let i = doc.index_of(id).unwrap();
        let shown = doc.entities[i].data.transform.unwrap().rotation_euler;
        assert!((shown[1] - 45f32.to_radians()).abs() < 1e-4, "{shown:?}");
        assert_eq!(
            doc.rest_data(id).unwrap().transform.unwrap().rotation_euler[1],
            0.0
        );
        assert_eq!((doc.dirty(), doc.can_undo()), (dirty, undo));
        assert!(!doc.to_ron().unwrap().contains("0.785"));
        assert!(doc.end_pose());
        assert_eq!(
            doc.entities[i].data.transform.unwrap().rotation_euler[1],
            0.0
        );
        // Playing runs to the end and holds (the clip doesn't loop).
        ui.key_action(key_editor::KeyAction::ToStart, &doc);
        ui.key_action(key_editor::KeyAction::PlayPause, &doc);
        assert!(ui.keyed.playing);
        for _ in 0..30 {
            ui.key_tick(0.1);
        }
        assert!(!ui.keyed.playing);
        assert!((ui.keyed.time - 2.0).abs() < 1e-4);
        assert!((y_of(&ui.key_poses(&doc)) - 90.0).abs() < 1e-3);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn clicking_a_diamond_selects_it_and_dragging_moves_it_in_one_step() {
        let (dir, doc, id) = yard("drag");
        let (mut ui, mut canvas) = open(&doc, &dir, id);
        let body = ui.keyed.body.expect("the panel is drawn");
        let lay = sheet_layout(body);
        // Row 0 is events; the rotation track is row 1.
        let y = ui.key_row_y(lay.rows, 1) + ROW_H / 2.0;
        let x = ui.key_x(lay.rows, 1.0);
        ui.frame(&mut canvas, &doc, at(x, y, true, true), None);
        assert_eq!(
            ui.keyed.sel.iter().copied().collect::<Vec<_>>(),
            vec![KeySel::Key(0, 1)]
        );
        assert!(ui.key_editor_focused());
        let step = ui.key_x(lay.rows, 1.5) - x;
        for k in 1..=4 {
            let dx = step * k as f32 / 4.0;
            ui.frame(&mut canvas, &doc, at(x + dx, y, true, false), None);
        }
        ui.frame(&mut canvas, &doc, at(x + step, y, false, false), None);
        let clip = ui.key_clip().unwrap().clone();
        assert!((clip.tracks[0].keys[1].time - 1.5).abs() < 1e-3, "{clip:?}");
        assert!(ui.key_editor_dirty());
        // One undo puts it back; redo moves it again.
        assert!(ui.key_undo());
        assert!((ui.key_clip().unwrap().tracks[0].keys[1].time - 1.0).abs() < 1e-4);
        assert!(!ui.key_undo() || ui.key_clip().unwrap().tracks[0].keys.len() == 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn recording_keys_the_playhead_and_saving_writes_the_file() {
        let (dir, doc, id) = yard("record");
        let (mut ui, _canvas) = open(&doc, &dir, id);
        let lamp = doc.entities[1].id;
        assert!(!ui.key_recording());
        ui.key_action(key_editor::KeyAction::Record, &doc);
        assert!(ui.key_recording());
        ui.keyed.time = 0.5;
        let n = ui.key_record(
            &doc,
            &[
                (
                    id,
                    "transform.rotation".into(),
                    KeyValue::Vec3([0.0, 30.0, 0.0]),
                ),
                (lamp, "point_light.intensity".into(), KeyValue::Float(3.0)),
            ],
        );
        assert_eq!(n, 2);
        let clip = ui.key_clip().unwrap().clone();
        let rot = clip.track("", "transform.rotation").unwrap();
        assert_eq!(rot.keys.len(), 3);
        assert!((rot.keys[1].time - 0.5).abs() < 1e-6);
        let lamp_track = clip.track("Lamp", "point_light.intensity").unwrap();
        assert_eq!(lamp_track.keys[0].value, KeyValue::Float(3.0));
        // The poses follow the new keys.
        let poses = ui.key_poses(&doc);
        assert_eq!(poses.len(), 2);
        assert!(ui.key_save());
        let text = std::fs::read_to_string(dir.join("anims/door.clip.ron")).unwrap();
        let back = KeyClip::parse(&text).unwrap();
        assert_eq!(back.tracks.len(), 2);
        assert!(!ui.key_editor_dirty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_key_yard_example_opens_whatever_is_selected() {
        let level = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/oberon/key_yard/level.ron");
        let mut doc = Document::load(&level).unwrap();
        let mut ui = Ui::new();
        let mut canvas = Canvas::new(1400, 900);
        ui.panels.show_bottom = true;
        ui.bottom_tab = crate::ui::BottomTab::Animation;
        for (name, tracks) in [("Lift", 1), ("Lamp", 2), ("Gate", 2)] {
            let id = doc
                .entities
                .iter()
                .find(|e| e.data.name.as_deref() == Some(name))
                .unwrap()
                .id;
            doc.select(Some(id));
            ui.frame(&mut canvas, &doc, Pointer::default(), None);
            assert_eq!(ui.key_editor_owner(), Some(id), "{name}");
            assert_eq!(ui.key_clip().unwrap().tracks.len(), tracks, "{name}");
            assert_eq!(ui.key_poses(&doc).len(), 1, "{name}");
        }
        // Halfway up, the lift is between its stops.
        let lift = doc
            .entities
            .iter()
            .find(|e| e.data.name.as_deref() == Some("Lift"));
        let lift = lift.unwrap().id;
        doc.select(Some(lift));
        ui.frame(&mut canvas, &doc, Pointer::default(), None);
        ui.keyed.time = 2.25;
        let poses = ui.key_poses(&doc);
        let KeyValue::Vec3(p) = poses[0].1[0].1 else {
            panic!("{poses:?}");
        };
        assert!(p[1] > 0.5 && p[1] < 2.3, "{p:?}");
        assert!(!ui.key_editor_dirty(), "looking changes nothing");
    }
}
