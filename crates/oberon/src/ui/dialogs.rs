//! Modal dialogs: the in-app file browser (Open / Save As / prefabs /
//! scripts), the unsaved-changes prompt, and the help screens.

use std::path::{Path, PathBuf};

use super::menus::DialogKind;
use super::{ButtonStyle, EditTarget, Intent, Rect, Ui};
use crate::canvas::Canvas;
use crate::doc::Document;
use crate::theme::{color, layout};

/// An open modal dialog.
#[derive(Debug, Clone)]
pub enum Dialog {
    /// A file browser.
    File(Box<super::file_browser::FileDialog>),
    /// "Save changes?" before an action that discards the scene.
    Unsaved {
        /// What to do after saving or discarding.
        then: Box<Intent>,
        /// Whether the scene has unsaved changes (else only scripts do).
        scene: bool,
    },
    /// "Move this to the Trash?" before deleting a file or folder.
    ConfirmDelete(PathBuf),
    /// The Settings dialog.
    Settings(super::settings::SettingsPage),
    /// The Save/Load page: the project's slots, with their pictures.
    Saves(Box<super::saves::SavesPage>),
    /// The Strings page: the project's `lang/*.csv`, edited in a grid.
    Strings(Box<super::strings_page::StringsPage>),
    /// Read-only text (shortcuts, about).
    Message {
        /// Title line.
        title: &'static str,
        /// Body lines.
        lines: Vec<String>,
    },
    /// Array: how many copies, how far apart, how turned, in how many
    /// rows.
    DuplicateAlong(DuplicateAlong),
}

/// The Array dialog's settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DuplicateAlong {
    /// The entity to copy.
    pub id: u64,
    /// How many copies along the line.
    pub count: usize,
    /// Offset from one copy to the next (metres, world space).
    pub step: [f32; 3],
    /// Turn from one copy to the next about Y (degrees).
    pub turn: f32,
    /// Rows, counting the first (1: a line).
    pub rows: usize,
    /// Offset from one row to the next (metres, world space).
    pub row_step: [f32; 3],
}

impl DuplicateAlong {
    /// Most copies one go makes.
    pub const MAX_COUNT: usize = 500;

    /// Settings for copying `e`: five copies in a line along X, each its
    /// own width (rounded up to a quarter metre) plus half a metre apart,
    /// in one row; more rows go along Z, as far apart as it's deep.
    #[must_use]
    pub fn for_entity(e: &crate::doc::EntityEntry) -> Self {
        let size = e.data.transform.map_or(glam::Vec3::ONE, |t| {
            if crate::view::has_visual(&e.data) {
                let half =
                    crate::view::local_half_extents(&e.data) * glam::Vec3::from(t.scale).abs();
                (2.0 * half / 0.25).ceil() * 0.25 + 0.5
            } else {
                glam::Vec3::ONE
            }
        });
        Self {
            id: e.id,
            count: 5,
            step: [size.x, 0.0, 0.0],
            turn: 0.0,
            rows: 1,
            row_step: [0.0, 0.0, size.z],
        }
    }

    /// How many copies it makes.
    #[must_use]
    pub fn copies(&self) -> usize {
        self.spec().copies()
    }

    /// The array it describes.
    #[must_use]
    pub fn spec(&self) -> crate::doc::ArraySpec {
        crate::doc::ArraySpec {
            count: self.count,
            step: self.step,
            turn_y: self.turn.to_radians(),
            rows: self.rows.max(1),
            row_step: self.row_step,
        }
    }

    /// The intent that makes the copies.
    #[must_use]
    pub fn intent(&self) -> Intent {
        Intent::Array {
            id: self.id,
            spec: self.spec(),
        }
    }
}

/// The keyboard shortcut reference.
#[must_use]
pub fn shortcut_lines() -> Vec<String> {
    [
        "Scene view",
        "  Click select · Drag / RMB orbit · MMB pan · Wheel zoom",
        "  F / double-click frame selection · Right-click context menu",
        "  W / E / R  move / rotate / scale tool · Arrows, PgUp/PgDn nudge",
        "Editing",
        "  Ctrl+Z / Ctrl+Y undo / redo · Ctrl+C / Ctrl+V copy / paste entity",
        "  Ctrl+D duplicate · Del delete · F2 rename · Esc deselect",
        "  Ctrl+click add/remove · Shift+click range · Shift+drag box select (edits apply to all)",
        "  Snap (scene view toolbar) grid / angle / scale steps · hold Ctrl while dragging to flip",
        "  Moving a kit piece snaps its snap points together (hold Shift: don't) · hold V: corners",
        "  End drop to floor · Ctrl+Shift+D array (a line or grid of copies)",
        "  Inspector numbers: drag to scrub (Shift fine, Ctrl coarse), click to type",
        "  Number fields accept math: 2*pi, 90/4, 1.5+2",
        "Files",
        "  Ctrl+N new · Ctrl+O open · Ctrl+S save · Ctrl+Shift+S save as · Ctrl+Q quit",
        "  File browser: type to filter · ↑↓ select · Enter choose · Tab complete",
        "  Backspace (empty name) up a folder · Alt+← / Alt+→ back / forward · F5 refresh",
        "  Files panel: F2 rename · Del delete · Ctrl+D duplicate · Enter open · drag into folders",
        "Scripts and scale",
        "  Ctrl+E find script (Tab: search inside) · Ctrl+Shift+F search in scripts",
        "  Ctrl+= / - / 0 interface scale · Ctrl+Alt+= / - / 0 game UI scale in Play",
        "Play mode",
        "  Ctrl+P play / stop · WASD / arrows move · Space jump · Shift sprint",
        "Build",
        "  Ctrl+Shift+B build the game (Build ▸ Build Settings picks platforms)",
        "Code editor",
        "  Ctrl+S save · Ctrl+F find · Ctrl+H replace · Ctrl+G go to line",
        "  Ctrl+/ comment · Tab / Shift+Tab indent · Ctrl+Space complete",
        "  F12 go to definition · Shift+Alt+F format · Ctrl+E find script",
        "  Ctrl+D add next match · Ctrl+Shift+L all matches · Alt+click add caret",
        "  Ctrl+Alt+↑/↓ caret above / below · Alt+↑/↓ move line · Shift+Alt+↑/↓ copy line",
        "Tabs",
        "  Ctrl+Tab recent tabs (hold Ctrl) · Ctrl+PgUp/PgDn previous / next · Alt+1…9 go to tab",
        "  Ctrl+Shift+PgUp/PgDn move tab · Ctrl+W / Ctrl+F4 close · Ctrl+Shift+T reopen",
        "  Ctrl+K W close all · Ctrl+K U close saved · Middle-click close · Drag to reorder",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect()
}

impl Ui {
    /// Opens a dialog of `kind`.
    pub(super) fn open_dialog(&mut self, kind: DialogKind, doc: &Document) {
        self.menu = None;
        self.picker = None;
        self.edit = None;
        match kind {
            DialogKind::Shortcuts => {
                self.dialog = Some(Dialog::Message {
                    title: "Keyboard Shortcuts",
                    lines: shortcut_lines(),
                });
            }
            DialogKind::About => {
                self.dialog = Some(Dialog::Message {
                    title: "About Oberon",
                    lines: vec![
                        "Oberon — the AUTOMATA scene editor and IDE.".into(),
                        format!("Engine {}", automata_cli::build_label()),
                        "Native Rust: winit + tiny-skia UI, wgpu viewport, rapier physics.".into(),
                        "Python gameplay scripts run in a bridged interpreter during Play.".into(),
                        String::new(),
                        "Font: Fira Code (SIL Open Font License 1.1).".into(),
                    ],
                });
            }
            _ => self.open_file_dialog(kind, Some(doc)),
        }
    }

    /// Asks whether to save before running `then` (which discards the scene).
    pub fn ask_unsaved(&mut self, then: Intent, scene: bool) {
        self.menu = None;
        self.picker = None;
        self.dialog = Some(Dialog::Unsaved {
            then: Box::new(then),
            scene,
        });
    }

    /// Asks before deleting `path` (Delete in the Files panel).
    pub fn ask_delete(&mut self, path: PathBuf) {
        self.menu = None;
        self.picker = None;
        self.edit = None;
        self.dialog = Some(Dialog::ConfirmDelete(path));
    }

    /// Enter in a dialog without a text field: confirms a deletion,
    /// otherwise closes the dialog.
    pub fn dialog_enter(&mut self) {
        match self.dialog.take() {
            Some(Dialog::ConfirmDelete(path)) => {
                self.out.push(Intent::DeleteFile(path));
                return;
            }
            Some(Dialog::DuplicateAlong(d)) => {
                self.out.push(d.intent());
                return;
            }
            other => self.dialog = other,
        }
        self.close_dialog();
    }

    /// Opens the Array dialog for entity `id`.
    pub fn open_duplicate_along(&mut self, doc: &Document, id: u64) {
        let Some(i) = doc.index_of(id) else {
            return;
        };
        self.menu = None;
        self.picker = None;
        self.edit = None;
        self.dialog = Some(Dialog::DuplicateAlong(DuplicateAlong::for_entity(
            &doc.entities[i],
        )));
    }

    /// Whether a modal dialog is open.
    #[must_use]
    pub fn dialog_open(&self) -> bool {
        self.dialog.is_some()
    }

    /// Closes the open dialog (Escape).
    pub fn close_dialog(&mut self) {
        if self.close_file_dialog() {
            return;
        }
        self.dialog = None;
        if self
            .edit
            .as_ref()
            .is_some_and(|e| e.target == EditTarget::DialogName)
        {
            self.edit = None;
        }
    }

    /// The dialog's rectangle for a `w`×`h` window.
    pub(super) fn dialog_rect(&self, w: f32, h: f32) -> Option<Rect> {
        let (dw, dh): (f32, f32) = match self.dialog.as_ref()? {
            Dialog::File(_) => (880.0, 600.0),
            Dialog::Unsaved { .. } => (440.0, 150.0),
            Dialog::ConfirmDelete(_) => (480.0, 160.0),
            // 900: the Build page's rows, from the game's name down to the
            // templates and the Build button, with the footer under them.
            Dialog::Settings(_) => (820.0, 900.0),
            Dialog::Saves(_) => (780.0, 620.0),
            Dialog::Strings(_) => (860.0, 640.0),
            Dialog::Message { lines, .. } => (640.0, 90.0 + lines.len() as f32 * 19.0),
            Dialog::DuplicateAlong(_) => (420.0, 412.0),
        };
        let dw = dw.min(w - 20.0);
        let dh = dh.min(h - 20.0);
        Some(Rect::new((w - dw) / 2.0, (h - dh) / 2.0, dw, dh))
    }

    /// Draws the modal dialog over everything and handles its input.
    #[allow(clippy::too_many_lines)]
    pub(super) fn draw_dialog(&mut self, canvas: &mut Canvas, w: f32, h: f32) {
        let Some(r) = self.dialog_rect(w, h) else {
            return;
        };
        // The Save/Load page keeps its state (pictures, the delete being
        // confirmed), so it is drawn in place rather than off a clone.
        if matches!(self.dialog, Some(Dialog::Saves(_))) {
            self.draw_saves_dialog(canvas, r, w, h);
            return;
        }
        // The Strings page edits a document, so it keeps its own state too.
        if matches!(self.dialog, Some(Dialog::Strings(_))) {
            self.draw_strings_dialog(canvas, r, w, h);
            return;
        }
        let Some(dialog) = self.dialog.clone() else {
            return;
        };
        canvas.fill_rect(0.0, 0.0, w, h, tiny_skia::Color::from_rgba8(0, 0, 0, 110));
        canvas.fill_rounded(r.x + 4.0, r.y + 6.0, r.w, r.h, 10.0, color::shadow());
        canvas.fill_rounded(r.x, r.y, r.w, r.h, 10.0, color::surface());
        canvas.stroke_rounded(r.x, r.y, r.w, r.h, 10.0, color::border(), 1.0);
        let raw = self.raw;
        // Dialog widgets read the raw pointer (everything else is masked).
        let saved_p = self.p;
        self.p = raw;
        let saved_clip = self.clip;
        self.clip = (0.0, f32::INFINITY);
        match dialog {
            Dialog::Settings(page) => self.draw_settings(canvas, r, page),
            Dialog::Saves(_) | Dialog::Strings(_) => {}
            Dialog::Message { title, lines } => {
                canvas.text(r.x + 18.0, r.y + 16.0, 15.0, title, color::accent_soft());
                let mut y = r.y + 46.0;
                for line in &lines {
                    let c = if line.starts_with("  ") {
                        color::text()
                    } else {
                        color::accent_soft()
                    };
                    canvas.text_clipped(r.x + 18.0, y, layout::FONT_SIZE, line, c, r.w - 36.0);
                    y += 19.0;
                }
                let ok = Rect::new(r.x + r.w - 96.0, r.y + r.h - 38.0, 80.0, 26.0);
                if self.button(canvas, ok, "Close", ButtonStyle::Accent) {
                    self.dialog = None;
                }
            }
            Dialog::Unsaved { then, scene } => {
                let scripts = if matches!(*then, Intent::Quit) {
                    self.code.dirty_count()
                } else {
                    0
                };
                let what = match (scene, scripts) {
                    (true, 0) => "Save the scene before continuing?".to_string(),
                    (true, n) => format!("Save the scene and {n} script(s) before quitting?"),
                    (false, n) => format!("Save {n} modified script(s) before quitting?"),
                };
                canvas.text(
                    r.x + 18.0,
                    r.y + 18.0,
                    15.0,
                    "Unsaved changes",
                    color::accent_soft(),
                );
                canvas.text(
                    r.x + 18.0,
                    r.y + 50.0,
                    layout::FONT_SIZE,
                    &what,
                    color::text(),
                );
                let by = r.y + r.h - 42.0;
                if self.button(
                    canvas,
                    Rect::new(r.x + 18.0, by, 90.0, 28.0),
                    "Cancel",
                    ButtonStyle::Normal,
                ) {
                    self.dialog = None;
                }
                if self.button(
                    canvas,
                    Rect::new(r.x + r.w - 236.0, by, 110.0, 28.0),
                    "Don't Save",
                    ButtonStyle::Normal,
                ) {
                    self.dialog = None;
                    self.out.push(Intent::Force(then.clone()));
                }
                if self.button(
                    canvas,
                    Rect::new(r.x + r.w - 118.0, by, 100.0, 28.0),
                    "Save",
                    ButtonStyle::Accent,
                ) {
                    self.dialog = None;
                    if scripts > 0 {
                        self.code.save_all();
                        self.drain_code_events();
                    }
                    if scene {
                        self.out.push(Intent::Save);
                    }
                    if self.code.dirty_count() == 0 || scripts == 0 {
                        self.out.push(Intent::Force(then));
                    }
                }
            }
            Dialog::File(_) => self.draw_file_dialog(canvas, r),
            Dialog::ConfirmDelete(path) => self.draw_confirm_delete(canvas, r, &path),
            Dialog::DuplicateAlong(d) => self.draw_duplicate_along(canvas, r, d),
        }
        self.p = saved_p;
        self.clip = saved_clip;
    }
}

impl Ui {
    /// Array: a stepper per setting (Shift for bigger steps).
    fn draw_duplicate_along(&mut self, canvas: &mut Canvas, r: Rect, mut d: DuplicateAlong) {
        canvas.text(r.x + 18.0, r.y + 16.0, 15.0, "Array", color::accent_soft());
        let big = self.p.shift;
        let fmt = crate::fields::format_value;
        let metres = if big { 1.0 } else { 0.25 };
        let rows: [(&str, String, f32); 9] = [
            ("Copies", d.count.to_string(), if big { 5.0 } else { 1.0 }),
            ("Offset X", format!("{} m", fmt(d.step[0])), metres),
            ("Offset Y", format!("{} m", fmt(d.step[1])), metres),
            ("Offset Z", format!("{} m", fmt(d.step[2])), metres),
            (
                "Turn",
                format!("{}°", fmt(d.turn)),
                if big { 45.0 } else { 15.0 },
            ),
            ("Rows", d.rows.to_string(), if big { 5.0 } else { 1.0 }),
            ("Row Offset X", format!("{} m", fmt(d.row_step[0])), metres),
            ("Row Offset Y", format!("{} m", fmt(d.row_step[1])), metres),
            ("Row Offset Z", format!("{} m", fmt(d.row_step[2])), metres),
        ];
        let mut y = r.y + 50.0;
        for (i, (label, value, step)) in rows.iter().enumerate() {
            canvas.text(
                r.x + 18.0,
                y + 5.0,
                layout::FONT_SIZE,
                label,
                color::text_dim(),
            );
            let minus = Rect::new(r.x + 150.0, y, 28.0, 24.0);
            let field = Rect::new(minus.x + 32.0, y, 130.0, 24.0);
            let plus = Rect::new(field.x + field.w + 4.0, y, 28.0, 24.0);
            canvas.fill_rounded(
                field.x,
                field.y,
                field.w,
                field.h,
                layout::RADIUS,
                color::field(),
            );
            let tw = canvas.measure_text(layout::FONT_SIZE, value);
            canvas.text(
                field.x + (field.w - tw) / 2.0,
                y + 5.0,
                layout::FONT_SIZE,
                value,
                color::text(),
            );
            let mut delta = 0.0;
            if self.button(canvas, minus, "−", ButtonStyle::Normal) {
                delta = -step;
            }
            if self.button(canvas, plus, "+", ButtonStyle::Normal) {
                delta = *step;
            }
            if delta != 0.0 {
                let snap = |v: f32| (v / step).round() * step;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let count = |n: usize, lo: f32| (n as f32 + delta).round().max(lo) as usize;
                match i {
                    0 => d.count = count(d.count, 0.0).min(DuplicateAlong::MAX_COUNT),
                    1..=3 => d.step[i - 1] = snap(d.step[i - 1] + delta),
                    4 => d.turn = snap(d.turn + delta),
                    5 => d.rows = count(d.rows, 1.0).min(DuplicateAlong::MAX_COUNT),
                    _ => d.row_step[i - 6] = snap(d.row_step[i - 6] + delta),
                }
                // Keep the whole grid within the limit.
                while d.copies() > DuplicateAlong::MAX_COUNT && d.rows > 1 {
                    d.rows -= 1;
                }
            }
            y += 30.0;
        }
        #[allow(clippy::cast_precision_loss)]
        let reach = glam::Vec3::from(d.step).length() * d.count as f32;
        let copies = d.copies();
        canvas.text_clipped(
            r.x + 18.0,
            y + 4.0,
            layout::SMALL_SIZE,
            &format!(
                "{copies} cop{} ({} × {}), each line {} m · Shift for bigger steps",
                if copies == 1 { "y" } else { "ies" },
                d.count + 1,
                d.rows.max(1),
                fmt(reach)
            ),
            color::text_faint(),
            r.w - 36.0,
        );
        self.dialog = Some(Dialog::DuplicateAlong(d));
        let by = r.y + r.h - 42.0;
        if self.button(
            canvas,
            Rect::new(r.x + 18.0, by, 90.0, 28.0),
            "Cancel",
            ButtonStyle::Normal,
        ) {
            self.dialog = None;
        }
        if self.button(
            canvas,
            Rect::new(r.x + r.w - 128.0, by, 110.0, 28.0),
            "Make Copies",
            ButtonStyle::Accent,
        ) {
            self.dialog = None;
            self.out.push(d.intent());
        }
    }

    /// Draws the Save/Load page, keeping it (it owns what it read).
    fn draw_saves_dialog(&mut self, canvas: &mut Canvas, r: Rect, w: f32, h: f32) {
        let Some(Dialog::Saves(page)) = self.dialog.take() else {
            return;
        };
        let mut page = page;
        canvas.fill_rect(0.0, 0.0, w, h, tiny_skia::Color::from_rgba8(0, 0, 0, 110));
        canvas.fill_rounded(r.x + 4.0, r.y + 6.0, r.w, r.h, 10.0, color::shadow());
        canvas.fill_rounded(r.x, r.y, r.w, r.h, 10.0, color::surface());
        canvas.stroke_rounded(r.x, r.y, r.w, r.h, 10.0, color::border(), 1.0);
        // Dialog widgets read the raw pointer (everything else is masked).
        let raw = self.raw;
        let saved_p = self.p;
        self.p = raw;
        let saved_clip = self.clip;
        self.clip = (0.0, f32::INFINITY);
        self.draw_saves_body(canvas, r, &mut page);
        self.p = saved_p;
        self.clip = saved_clip;
        if !page.close {
            self.dialog = Some(Dialog::Saves(page));
        }
    }

    /// Draws the Strings page, keeping it (it owns the tables it edits).
    fn draw_strings_dialog(&mut self, canvas: &mut Canvas, r: Rect, w: f32, h: f32) {
        let Some(Dialog::Strings(page)) = self.dialog.take() else {
            return;
        };
        let mut page = page;
        canvas.fill_rect(0.0, 0.0, w, h, tiny_skia::Color::from_rgba8(0, 0, 0, 110));
        canvas.fill_rounded(r.x + 4.0, r.y + 6.0, r.w, r.h, 10.0, color::shadow());
        canvas.fill_rounded(r.x, r.y, r.w, r.h, 10.0, color::surface());
        canvas.stroke_rounded(r.x, r.y, r.w, r.h, 10.0, color::border(), 1.0);
        // Dialog widgets read the raw pointer (everything else is masked).
        let raw = self.raw;
        let saved_p = self.p;
        self.p = raw;
        let saved_clip = self.clip;
        self.clip = (0.0, f32::INFINITY);
        self.draw_strings_body(canvas, r, &mut page);
        self.p = saved_p;
        self.clip = saved_clip;
        if page.close {
            self.edit = None;
        } else {
            self.dialog = Some(Dialog::Strings(page));
        }
    }

    fn draw_confirm_delete(&mut self, canvas: &mut Canvas, r: Rect, path: &Path) {
        let name = crate::files::display_name(path);
        let what = if path.is_dir() { "folder" } else { "file" };
        let title = if crate::files::deletes_to_trash() {
            format!("Move the {what} \"{name}\" to the Trash?")
        } else {
            format!("Delete the {what} \"{name}\"?")
        };
        canvas.text_clipped(
            r.x + 18.0,
            r.y + 18.0,
            15.0,
            &title,
            color::accent_soft(),
            r.w - 36.0,
        );
        let mut body = if crate::files::deletes_to_trash() {
            "You can restore it from the Trash later.".to_string()
        } else {
            "This can't be undone.".to_string()
        };
        if path.is_dir() {
            body = format!("Everything inside goes too. {body}");
        }
        canvas.text_clipped(
            r.x + 18.0,
            r.y + 52.0,
            layout::FONT_SIZE,
            &body,
            color::text(),
            r.w - 36.0,
        );
        let by = r.y + r.h - 42.0;
        if self.button(
            canvas,
            Rect::new(r.x + r.w - 290.0, by, 100.0, 28.0),
            "Cancel",
            ButtonStyle::Normal,
        ) {
            self.dialog = None;
        }
        let label = crate::files::delete_label();
        if self.button(
            canvas,
            Rect::new(r.x + r.w - 182.0, by, 164.0, 28.0),
            label,
            ButtonStyle::Accent,
        ) {
            self.dialog = None;
            self.out.push(Intent::DeleteFile(path.to_path_buf()));
        }
    }
}

/// A file-name-safe version of an entity name.
#[must_use]
pub fn sanitize(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let s = s.trim_matches('_').to_string();
    if s.is_empty() {
        "object".into()
    } else {
        s
    }
}
