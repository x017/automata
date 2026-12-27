//! The Save/Load page: the slots this project wrote, with what each one kept.
//!
//! A slot is `saves/<name>.json` beside its picture, `saves/<name>.png` — the
//! same files `ctx.save.slots()` lists inside a game, so the page shows the
//! player's view of them (name, playtime, scene, when) and can delete one. It
//! reads them off disk rather than through Python: Play need not be running
//! for a player to look at their saves.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use super::{ui_images, ButtonStyle, Rect, Ui};
use crate::canvas::Canvas;
use crate::json::Json;
use crate::theme::{color, layout};

/// How big a slot's picture is drawn in its row.
pub const PICTURE: (f32, f32) = (160.0, 90.0);

/// A row's height: the picture, the lines beside it, and the gap under them.
pub const ROW: f32 = 106.0;

/// One slot on disk.
#[derive(Debug, Clone)]
pub struct Slot {
    /// The slot's name: what `ctx.save.use(...)` called it.
    pub name: String,
    /// `saves/<name>.json`.
    pub json: PathBuf,
    /// `saves/<name>.png`, when the run that wrote it had a frame to draw.
    pub picture: Option<PathBuf>,
    /// Seconds played in it.
    pub playtime: f32,
    /// The scene it was written in, if the run knew.
    pub scene: Option<String>,
    /// When it was written (`time.time()` seconds).
    pub saved_at: Option<f64>,
    /// How many values it holds.
    pub keys: usize,
}

/// Every slot in `folder` (`saves/`), by name.
#[must_use]
pub fn slots(folder: &Path) -> Vec<Slot> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut out: Vec<Slot> = entries
        .flatten()
        .filter_map(|entry| read_slot(&entry.path()))
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// One file, if it is a slot (`<name>.json` with a save's envelope in it).
fn read_slot(path: &Path) -> Option<Slot> {
    if path.extension().and_then(|e| e.to_str()) != Some("json") {
        return None;
    }
    let name = path.file_stem()?.to_str()?.to_string();
    let json = Json::parse(&std::fs::read_to_string(path).ok()?).ok()?;
    let picture = path.with_extension("png");
    Some(Slot {
        name,
        json: path.to_path_buf(),
        picture: picture.exists().then_some(picture),
        playtime: as_f32(json.get("playtime").and_then(Json::as_f64)),
        scene: json.get("scene").and_then(Json::as_str).map(str::to_string),
        saved_at: json.get("saved_at").and_then(Json::as_f64),
        keys: json
            .get("data")
            .and_then(Json::as_obj)
            .map_or(0, <[(String, Json)]>::len),
    })
}

#[allow(clippy::cast_possible_truncation)]
fn as_f32(value: Option<f64>) -> f32 {
    value.unwrap_or(0.0) as f32
}

/// The page: what it found last time it looked, its pictures, and the slot
/// waiting for a delete's yes.
#[derive(Debug, Clone)]
pub struct SavesPage {
    /// `saves/` in the project's `.oberon` (where Play keeps them).
    pub folder: PathBuf,
    /// The slots, by name.
    pub slots: Vec<Slot>,
    /// Decoded pictures, aligned with `slots` (`None`: no picture).
    pictures: Vec<Option<Arc<ui_images::Picture>>>,
    /// The slot the user asked to delete.
    confirming: Option<String>,
    /// A line above the list: what just happened.
    note: Option<String>,
    /// Whether the page asked to close.
    pub close: bool,
}

impl SavesPage {
    /// Reads `folder` and decodes what pictures there are.
    #[must_use]
    pub fn new(folder: PathBuf) -> Self {
        let mut page = Self {
            folder,
            slots: Vec::new(),
            pictures: Vec::new(),
            confirming: None,
            note: None,
            close: false,
        };
        page.refresh();
        page
    }

    /// Looks at the folder again (a game may have saved since it opened).
    pub fn refresh(&mut self) {
        self.slots = slots(&self.folder);
        self.pictures = self
            .slots
            .iter()
            .map(|slot| {
                slot.picture
                    .as_deref()
                    .and_then(|path| ui_images::decode(path).ok())
                    .map(Arc::new)
            })
            .collect();
        self.confirming = None;
    }

    /// Deletes `name`: the slot, its backup and its picture.
    pub fn delete(&mut self, name: &str) {
        if let Some(slot) = self.slots.iter().find(|s| s.name == name) {
            let json = slot.json.clone();
            let _ = std::fs::remove_file(&json);
            let _ = std::fs::remove_file(json.with_file_name(format!("{}.bak", file_name(&json))));
            if let Some(picture) = &slot.picture {
                let _ = std::fs::remove_file(picture);
            }
            self.note = Some(format!("Deleted \"{name}\"."));
        }
        self.refresh();
    }
}

/// A path's last part, as text.
fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string()
}

/// "45 s", "12 min", "1 h 04 min" — how long a slot has been played.
#[must_use]
pub fn playtime_text(seconds: f32) -> String {
    let seconds = seconds.max(0.0).round();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let total = seconds as u64;
    if total < 60 {
        return format!("{total} s");
    }
    let (hours, minutes) = (total / 3600, (total % 3600) / 60);
    if hours == 0 {
        format!("{minutes} min")
    } else {
        format!("{hours} h {minutes:02} min")
    }
}

/// "just now", "3 h ago", "12 days ago" — when a slot was written.
#[must_use]
pub fn when_text(saved_at: Option<f64>) -> String {
    let Some(saved_at) = saved_at else {
        return "an older build".to_string();
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    let ago = (now - saved_at).max(0.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let ago = ago as u64;
    match ago {
        0..=59 => "just now".to_string(),
        60..=3599 => format!("{} min ago", ago / 60),
        3600..=86_399 => format!("{} h ago", ago / 3600),
        _ => format!("{} days ago", ago / 86_400),
    }
}

impl Ui {
    /// Opens the Save/Load page on this project's slots.
    pub fn open_saves(&mut self) {
        self.menu = None;
        self.picker = None;
        self.dialog = Some(super::dialogs::Dialog::Saves(Box::new(SavesPage::new(
            self.saves_folder(),
        ))));
    }

    /// `saves/` in the project's `.oberon`, where Play and `oberon run` keep
    /// their slots.
    #[must_use]
    pub fn saves_folder(&self) -> PathBuf {
        self.project_root.join(".oberon").join("save").join("saves")
    }

    /// Draws the page's body inside a dialog rectangle.
    pub(super) fn draw_saves_body(&mut self, canvas: &mut Canvas, r: Rect, page: &mut SavesPage) {
        canvas.text(
            r.x + 18.0,
            r.y + 16.0,
            15.0,
            "Save slots",
            color::accent_soft(),
        );
        let folder = page.folder.display().to_string();
        canvas.text_clipped(
            r.x + 18.0,
            r.y + 40.0,
            layout::FONT_SIZE,
            &folder,
            color::text(),
            r.w - 36.0,
        );
        let mut y = r.y + 64.0;
        if let Some(note) = &page.note {
            canvas.text_clipped(
                r.x + 18.0,
                y,
                layout::FONT_SIZE,
                note,
                color::accent_soft(),
                r.w - 36.0,
            );
        }
        y += 22.0;
        let bottom = r.y + r.h - 52.0;
        if page.slots.is_empty() {
            canvas.text_clipped(
                r.x + 18.0,
                y,
                layout::FONT_SIZE,
                "No slots yet: Play the game and save one.",
                color::text(),
                r.w - 36.0,
            );
        }
        for i in 0..page.slots.len() {
            if y + ROW > bottom + 20.0 {
                break;
            }
            self.draw_save_row(canvas, r, page, i, y);
            y += ROW;
        }
        if self.button(
            canvas,
            Rect::new(r.x + r.w - 130.0, r.y + r.h - 42.0, 110.0, 28.0),
            "Close",
            ButtonStyle::Normal,
        ) {
            page.close = true;
        }
        if self.button(
            canvas,
            Rect::new(r.x + r.w - 270.0, r.y + r.h - 42.0, 130.0, 28.0),
            "Look again",
            ButtonStyle::Normal,
        ) {
            page.note = None;
            page.refresh();
        }
    }

    /// One slot: its picture, what it kept, and its delete.
    fn draw_save_row(
        &mut self,
        canvas: &mut Canvas,
        r: Rect,
        page: &mut SavesPage,
        i: usize,
        y: f32,
    ) {
        let slot = page.slots[i].clone();
        let x = r.x + 18.0;
        let text_x = x + PICTURE.0 + 14.0;
        let text_w = r.x + r.w - 200.0 - text_x;
        if let Some(picture) = page.pictures[i].as_deref() {
            let style = ui_images::node_style("cover", None, 0.0, 1.0);
            let scale = canvas.scale();
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let (pw, ph) = (
                (PICTURE.0 * scale).round() as u32,
                (PICTURE.1 * scale).round() as u32,
            );
            let fitted = ui_images::fit(picture, pw, ph, &style, [1.0, 1.0, 1.0, 1.0]);
            canvas.blit_rgba(x, y, pw, ph, &fitted);
        } else {
            canvas.fill_rounded(x, y, PICTURE.0, PICTURE.1, 4.0, color::surface());
            canvas.stroke_rounded(x, y, PICTURE.0, PICTURE.1, 4.0, color::border(), 1.0);
            canvas.text_clipped(
                x + 8.0,
                y + PICTURE.1 / 2.0 - 6.0,
                layout::FONT_SIZE,
                "no picture",
                color::text(),
                PICTURE.0 - 16.0,
            );
        }
        canvas.text_clipped(
            x,
            y,
            15.0,
            &slot.name,
            color::accent_soft(),
            text_w + PICTURE.0,
        );
        let scene = match slot.scene.as_deref() {
            None => "scene unknown".to_string(),
            Some(scene) => Path::new(scene)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(scene)
                .to_string(),
        };
        let meta = format!(
            "{} played  ·  {}  ·  {}  ·  {} values",
            playtime_text(slot.playtime),
            scene,
            when_text(slot.saved_at),
            slot.keys
        );
        canvas.text_clipped(
            text_x,
            y + 24.0,
            layout::FONT_SIZE,
            &meta,
            color::text(),
            text_w,
        );
        let bx = r.x + r.w - 128.0;
        if page.confirming.as_deref() == Some(slot.name.as_str()) {
            canvas.text_clipped(
                text_x,
                y + 48.0,
                layout::FONT_SIZE,
                "Delete this slot and its picture?",
                color::accent_soft(),
                text_w,
            );
            if self.button(
                canvas,
                Rect::new(bx - 110.0, y + 44.0, 100.0, 24.0),
                "Keep",
                ButtonStyle::Normal,
            ) {
                page.confirming = None;
            }
            if self.button(
                canvas,
                Rect::new(bx, y + 44.0, 110.0, 24.0),
                "Delete",
                ButtonStyle::Accent,
            ) {
                page.delete(&slot.name);
            }
            return;
        }
        if self.button(
            canvas,
            Rect::new(bx, y + 44.0, 110.0, 24.0),
            "Delete…",
            ButtonStyle::Normal,
        ) {
            page.confirming = Some(slot.name.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playtimes_read_as_a_person_would_say_them() {
        assert_eq!(playtime_text(0.0), "0 s");
        assert_eq!(playtime_text(45.0), "45 s");
        assert_eq!(playtime_text(1500.0), "25 min");
        assert_eq!(playtime_text(3900.0), "1 h 05 min");
    }

    #[test]
    fn a_slot_is_read_off_its_envelope_and_deleted_with_its_picture() {
        let folder = std::env::temp_dir().join(format!("oberon-saves-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("temp folder");
        let json = folder.join("hard mode.json");
        std::fs::write(
            &json,
            r#"{"format":1,"engine":1,"data":{"coins":3,"best":9},
                "playtime":3900.0,"scene":"levels/one.ron","saved_at":1700000000.0}"#,
        )
        .expect("slot");
        std::fs::write(folder.join("hard mode.png"), b"png").expect("picture");

        let found = slots(&folder);
        assert_eq!(found.len(), 1);
        let slot = &found[0];
        assert_eq!(slot.name, "hard mode");
        assert_eq!(slot.keys, 2);
        assert!((slot.playtime - 3900.0).abs() < 0.01);
        assert_eq!(slot.scene.as_deref(), Some("levels/one.ron"));
        assert!(slot.picture.is_some());

        let mut page = SavesPage::new(folder.clone());
        assert_eq!(page.slots.len(), 1);
        page.delete("hard mode");
        assert!(page.slots.is_empty());
        assert!(!json.exists());
        assert!(!folder.join("hard mode.png").exists());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
