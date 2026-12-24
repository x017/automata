//! The command palette (Ctrl+Shift+P): one search box over every menu
//! command, every entity in the scene, every script in the project and the
//! Settings pages. The same box is the script finder: Find Script (Ctrl+E)
//! by name, and Search in Scripts (Ctrl+Shift+F) inside them; Tab switches
//! between the two.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::script_search::{self, project_scripts};

use super::menus::{Action, BAR};
use super::settings::SettingsPage;
use super::{CursorHint, Intent, Rect, Ui};
use crate::canvas::Canvas;
use crate::doc::Document;
use crate::theme::{color, layout};

/// Rows shown at once.
const ROWS: usize = 11;
const ROW_H: f32 = 30.0;
const WIDTH: f32 = 640.0;

/// What choosing a palette entry does.
#[derive(Debug, Clone, PartialEq)]
pub enum PaletteAction {
    /// A menu command.
    Menu(Action),
    /// Select (and frame) an entity.
    Entity(u64),
    /// Open a script in the editor.
    Script(PathBuf),
    /// Open a script at a 1-based line.
    ScriptAt {
        /// The script.
        path: PathBuf,
        /// 1-based line.
        line: u32,
    },
    /// Open a Settings page.
    Settings(SettingsPage),
    /// Add a model to the scene (`target: None`) or show it on an entity.
    Model {
        /// The model file.
        path: PathBuf,
        /// The entity to show it on.
        target: Option<u64>,
    },
    /// Add a sound to the scene (`target: None`) or play it from an entity.
    Sound {
        /// The sound file.
        path: PathBuf,
        /// The entity whose Audio Source gets it.
        target: Option<u64>,
    },
    /// Start a spring chain at a bone of a model, or put a collider on it.
    SpringBone {
        /// The model file (its import settings get the chain).
        model: PathBuf,
        /// The bone's name.
        bone: String,
        /// Chain or collider.
        pick: super::springs::SpringPick,
    },
    /// Pose a bone of the Animation panel's model with the gizmo (`None`:
    /// move the entity again).
    PoseBone(Option<String>),
    /// Add a glTF file's animations to a model's clips.
    ClipFile {
        /// The model file (its import settings get the clip file).
        model: PathBuf,
        /// The glTF file with the animations.
        file: PathBuf,
    },
}

/// One searchable entry.
#[derive(Debug, Clone, PartialEq)]
pub struct PaletteItem {
    /// Main text.
    pub label: String,
    /// Category tag ("File", "Entity", "Script", …).
    pub group: &'static str,
    /// Right-aligned hint (shortcut or path).
    pub hint: String,
    /// What it does.
    pub action: PaletteAction,
}

/// Keys the palette understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteKey {
    /// Previous entry.
    Up,
    /// Next entry.
    Down,
    /// Run the selected entry.
    Enter,
    /// Delete the last query character.
    Backspace,
    /// Close.
    Escape,
    /// Switch the script finder between names and text inside scripts.
    Tab,
}

/// Most lines Search in Scripts lists.
pub const MAX_TEXT_HITS: usize = 500;

/// Search in Scripts: the project's script texts, loaded once when the
/// mode starts (shared, so the palette stays cheap to clone).
#[derive(Debug, Clone, Default)]
pub struct TextSearch {
    files: Arc<Vec<(PathBuf, String)>>,
    /// The lines found hit [`MAX_TEXT_HITS`].
    pub truncated: bool,
}

/// The open palette.
#[derive(Debug, Clone, Default)]
pub struct Palette {
    /// The search text.
    pub query: String,
    selected: usize,
    items: Vec<PaletteItem>,
    /// Scripts (or other files) only: Find Script and the pickers.
    pub files_only: bool,
    /// Search box hint replacing the default one (file pickers).
    pub placeholder: Option<&'static str>,
    /// The script finder (Find Script / Search in Scripts): Tab switches
    /// mode.
    pub finder: bool,
    /// Searching inside scripts (results are lines, in file order).
    pub text: Option<TextSearch>,
}

impl Palette {
    /// Entries matching the query, best first.
    #[must_use]
    pub fn matches(&self) -> Vec<&PaletteItem> {
        if self.text.is_some() {
            // Already the lines containing the query, in file order.
            return self.items.iter().collect();
        }
        let mut scored: Vec<(i32, usize, &PaletteItem)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                // The label matters most ("sa" → Save, not "Script app.py");
                // the group only helps queries like "file save".
                let label = fuzzy_score(&self.query, &item.label).map(|s| {
                    let prefix = item
                        .label
                        .to_lowercase()
                        .starts_with(&self.query.trim().to_lowercase());
                    s + if prefix { 20 } else { 0 }
                });
                let grouped = || {
                    fuzzy_score(&self.query, &format!("{} {}", item.group, item.label))
                        .map(|s| s - 12)
                };
                // The finder also matches folders ("enemies/boss").
                let hinted = || {
                    self.finder
                        .then(|| fuzzy_score(&self.query, &item.hint).map(|s| s - 16))
                        .flatten()
                };
                label.or_else(grouped).or_else(hinted).map(|s| (s, i, item))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        scored.into_iter().map(|(_, _, item)| item).collect()
    }
}

/// Subsequence fuzzy match: higher is better; `None` when `query` doesn't
/// match. Consecutive runs, word starts and early matches score higher.
#[must_use]
pub fn fuzzy_score(query: &str, text: &str) -> Option<i32> {
    let q: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if q.is_empty() {
        return Some(0);
    }
    let t: Vec<char> = text.chars().collect();
    let mut score = 0;
    let mut qi = 0;
    let mut prev_match = false;
    for (i, &c) in t.iter().enumerate() {
        if qi < q.len() && c.to_lowercase().eq(std::iter::once(q[qi])) {
            let word_start = i == 0 || !t[i - 1].is_alphanumeric();
            score += 1 + if prev_match { 5 } else { 0 } + if word_start { 8 } else { 0 };
            score -= i32::try_from(i.min(40)).unwrap_or(40) / 8;
            qi += 1;
            prev_match = true;
        } else {
            prev_match = false;
        }
    }
    (qi == q.len()).then_some(score)
}

impl Ui {
    /// Whether the command palette is open.
    #[must_use]
    pub fn palette_open(&self) -> bool {
        self.palette.is_some()
    }

    /// Opens the command palette.
    pub fn open_palette(&mut self, doc: &Document) {
        let mut items = Vec::new();
        for (i, title) in BAR.iter().enumerate() {
            for item in self.bar_items(i, doc) {
                let Some(action) = item.action.clone() else {
                    continue;
                };
                if !item.enabled || item.label == "-" {
                    continue;
                }
                items.push(PaletteItem {
                    label: item.label.trim_end_matches('…').to_string(),
                    group: title,
                    hint: item.shortcut.to_string(),
                    action: PaletteAction::Menu(action),
                });
            }
        }
        for page in [
            SettingsPage::Appearance,
            SettingsPage::Editor,
            SettingsPage::Python,
            SettingsPage::Files,
            SettingsPage::AiLink,
            SettingsPage::Assistant,
        ] {
            items.push(PaletteItem {
                label: format!("Settings: {}", settings_title(page)),
                group: "Settings",
                hint: if page == SettingsPage::Appearance {
                    "Ctrl+,".into()
                } else {
                    String::new()
                },
                action: PaletteAction::Settings(page),
            });
        }
        // Scale presets (the Window menu has the steps).
        for pct in super::scale::INTERFACE_PRESETS {
            items.push(PaletteItem {
                label: format!("Interface Scale {pct}%"),
                group: "Scale",
                hint: String::new(),
                action: PaletteAction::Menu(Action::Ui(super::menus::UiAction::InterfaceScale(
                    super::scale::ScaleStep::To(pct),
                ))),
            });
        }
        for pct in super::scale::GAME_UI_PRESETS {
            items.push(PaletteItem {
                label: format!("Game UI Scale {pct}%"),
                group: "Scale",
                hint: "in Play".into(),
                action: PaletteAction::Menu(Action::Ui(super::menus::UiAction::GameUiScale(
                    super::scale::ScaleStep::To(pct),
                ))),
            });
        }
        for e in &doc.entities {
            items.push(PaletteItem {
                label: e.name().to_string(),
                group: "Entity",
                hint: format!("#{}", e.id),
                action: PaletteAction::Entity(e.id),
            });
        }
        let root = self.project_root.clone();
        for path in project_scripts(&root, 400) {
            let rel = path
                .strip_prefix(&root)
                .unwrap_or(&path)
                .display()
                .to_string();
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            items.push(PaletteItem {
                label: name,
                group: "Script",
                hint: rel,
                action: PaletteAction::Script(path),
            });
        }
        self.menu = None;
        self.picker = None;
        items.push(PaletteItem {
            label: format!("Settings: {}", settings_title(SettingsPage::Build)),
            group: "Settings",
            hint: String::new(),
            action: PaletteAction::Menu(Action::Ui(super::menus::UiAction::BuildSettings)),
        });
        self.palette = Some(Palette {
            query: String::new(),
            selected: 0,
            items,
            files_only: false,
            placeholder: None,
            ..Palette::default()
        });
    }

    /// Find Script (Ctrl+E, VS Code's Quick Open): open scripts first in
    /// most-recently-used order, then every script in the project, each
    /// with the entities it's attached to. Tab searches inside them.
    pub fn open_quick_open(&mut self, doc: &Document) {
        let root = self.project_root.clone();
        let rel = |p: &Path| p.strip_prefix(&root).unwrap_or(p).display().to_string();
        let name = |p: &Path| {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let users = script_users(doc);
        let hint = |p: &Path| {
            let canon = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
            let on: Vec<&str> = users
                .iter()
                .filter(|(s, _)| *s == canon)
                .map(|(_, n)| n.as_str())
                .collect();
            match on.len() {
                0 => rel(p),
                1..=2 => format!("{}  · on {}", rel(p), on.join(", ")),
                n => format!("{}  · on {} +{}", rel(p), on[..2].join(", "), n - 2),
            }
        };
        let mut items: Vec<PaletteItem> = Vec::new();
        let active = self.code.active;
        for i in self.code.mru_order().into_iter().flatten() {
            // The active file is last in VS Code's list; skip it here.
            if Some(i) == active {
                continue;
            }
            if let Some(t) = self.code.tabs.get(i) {
                items.push(PaletteItem {
                    label: name(&t.path),
                    group: "Open",
                    hint: hint(&t.path),
                    action: PaletteAction::Script(t.path.clone()),
                });
            }
        }
        let open: std::collections::HashSet<PathBuf> =
            self.code.tabs.iter().map(|t| t.path.clone()).collect();
        for path in project_scripts(&root, 2000) {
            if open.contains(&path) && Some(&path) != self.code.current().map(|t| &t.path) {
                continue;
            }
            items.push(PaletteItem {
                label: name(&path),
                group: "Script",
                hint: hint(&path),
                action: PaletteAction::Script(path),
            });
        }
        self.menu = None;
        self.picker = None;
        self.palette = Some(Palette {
            query: String::new(),
            selected: 0,
            items,
            files_only: true,
            placeholder: None,
            finder: true,
            text: None,
        });
    }

    /// Search in Scripts (Ctrl+Shift+F): every line of the project's
    /// scripts containing the query (smart case), opening at the line.
    /// `query` starts the search (the script editor's selection).
    pub fn open_script_search(&mut self, query: Option<&str>) {
        self.menu = None;
        self.picker = None;
        self.palette = Some(Palette {
            query: query
                .and_then(|q| q.lines().next())
                .unwrap_or_default()
                .to_string(),
            files_only: true,
            finder: true,
            ..Palette::default()
        });
        self.start_text_search();
    }

    /// Loads the scripts' text (unsaved edits included) and searches.
    fn start_text_search(&mut self) {
        let open: Vec<(PathBuf, String)> = self
            .code
            .tabs
            .iter()
            .map(|t| (t.path.clone(), t.buf.text()))
            .collect();
        let files = script_search::load_scripts(&self.project_root, &open, 2000);
        if let Some(p) = &mut self.palette {
            p.text = Some(TextSearch {
                files: Arc::new(files),
                truncated: false,
            });
        }
        self.refresh_text_search();
    }

    /// Re-runs Search in Scripts for the current query.
    fn refresh_text_search(&mut self) {
        let root = self.project_root.clone();
        let Some(p) = &mut self.palette else { return };
        let Some(t) = &mut p.text else { return };
        let q = p.query.trim();
        let hits = if q.chars().count() >= 2 {
            script_search::search(&t.files, q, MAX_TEXT_HITS + 1)
        } else {
            Vec::new()
        };
        t.truncated = hits.len() > MAX_TEXT_HITS;
        p.items = hits
            .into_iter()
            .take(MAX_TEXT_HITS)
            .map(|h| PaletteItem {
                hint: format!(
                    "{}:{}",
                    h.path.strip_prefix(&root).unwrap_or(&h.path).display(),
                    h.line
                ),
                label: h.text,
                group: "Line",
                action: PaletteAction::ScriptAt {
                    path: h.path,
                    line: h.line,
                },
            })
            .collect();
        p.selected = 0;
    }

    /// The script finder's other mode (Tab), keeping the query.
    fn toggle_finder_mode(&mut self, doc: &Document) {
        let Some(p) = &self.palette else { return };
        if !p.finder {
            return;
        }
        let query = p.query.clone();
        if p.text.is_some() {
            self.open_quick_open(doc);
            if let Some(p) = &mut self.palette {
                p.query = query;
            }
        } else {
            self.open_script_search(Some(&query));
        }
    }

    /// The script editor's selected text, when it's on one line (to start
    /// Search in Scripts with).
    #[must_use]
    pub fn code_selection(&self) -> Option<String> {
        let tab = self.code.current()?;
        let (a, b) = tab.buf.selection()?;
        let text = tab.buf.text_range(a, b);
        (!text.trim().is_empty() && !text.contains('\n')).then_some(text)
    }

    /// Types into the palette's search box.
    pub fn palette_text(&mut self, text: &str) {
        if let Some(p) = &mut self.palette {
            p.query.extend(text.chars().filter(|c| !c.is_control()));
            p.selected = 0;
        }
        self.refresh_text_search();
    }

    /// Handles a palette key.
    pub fn palette_key(&mut self, key: PaletteKey, doc: &Document) {
        let Some(p) = &mut self.palette else { return };
        let n = p.matches().len();
        match key {
            PaletteKey::Up if n > 0 => p.selected = (p.selected + n - 1) % n,
            PaletteKey::Down if n > 0 => p.selected = (p.selected + 1) % n,
            PaletteKey::Backspace => {
                p.query.pop();
                p.selected = 0;
                self.refresh_text_search();
            }
            PaletteKey::Tab => self.toggle_finder_mode(doc),
            PaletteKey::Escape => self.palette = None,
            PaletteKey::Enter => {
                let chosen = p.matches().get(p.selected).map(|i| i.action.clone());
                self.palette = None;
                if let Some(action) = chosen {
                    self.run_palette(action, doc);
                }
            }
            PaletteKey::Up | PaletteKey::Down => {}
        }
    }

    pub(super) fn run_palette(&mut self, action: PaletteAction, doc: &Document) {
        match action {
            PaletteAction::Menu(Action::Intent(i)) => self.out.push(i),
            PaletteAction::Menu(Action::Ui(a)) => self.run_action(a, doc),
            PaletteAction::Entity(id) => {
                self.code.show_scene();
                self.out.push(Intent::Select(Some(id)));
                self.run_action(super::menus::UiAction::Focus(id), doc);
            }
            PaletteAction::Script(path) => self.out.push(Intent::OpenScript(path)),
            PaletteAction::ScriptAt { path, line } => {
                self.out.push(Intent::OpenScriptAt { path, line });
            }
            PaletteAction::Settings(page) => {
                self.settings_page = page;
                self.open_settings();
            }
            PaletteAction::Model { path, target } => self.out.push(match target {
                Some(id) => Intent::SetModel { id, path },
                None => Intent::AddModel { path, at: None },
            }),
            PaletteAction::Sound { path, target } => self.out.push(match target {
                Some(id) => Intent::SetAudioClip { id, path },
                None => Intent::AddSound { path, at: None },
            }),
            PaletteAction::SpringBone { model, bone, pick } => {
                self.out.push(super::springs::add_bone(model, bone, pick));
            }
            PaletteAction::PoseBone(bone) => self.pose_bone(bone),
            PaletteAction::ClipFile { model, file } => {
                self.out.push(super::clip_files::add_file(model, &file));
            }
        }
    }

    /// A picker over `items` (searchable, like the palette) with
    /// `placeholder` in its search box.
    pub(super) fn open_item_picker(&mut self, items: Vec<PaletteItem>, placeholder: &'static str) {
        self.menu = None;
        self.picker = None;
        self.palette = Some(Palette {
            query: String::new(),
            selected: 0,
            items,
            files_only: true,
            placeholder: Some(placeholder),
            ..Palette::default()
        });
    }

    /// The bone picker: `rig`'s bones, likely ones first, to start a
    /// spring chain at one or put a collider on one (`pick`).
    pub fn open_bone_picker(
        &mut self,
        model: &Path,
        rig: &automata_assets::Rig,
        pick: super::springs::SpringPick,
    ) {
        use super::springs::SpringPick;
        self.menu = None;
        self.picker = None;
        self.palette = Some(Palette {
            query: String::new(),
            selected: 0,
            items: super::springs::bone_items(model, rig, pick),
            files_only: true,
            placeholder: Some(match pick {
                SpringPick::Chain => "Choose the first bone of the chain…",
                SpringPick::Collider => "Choose a body bone for the collider…",
            }),
            ..Palette::default()
        });
    }

    /// The clip file picker: the project's other glTF files, whose
    /// animations `model` can borrow.
    pub fn open_clip_file_picker(&mut self, model: &Path) {
        let items = super::clip_files::file_items(&self.project_root, model);
        let placeholder = if items.is_empty() {
            "No other glTF files here: put animation files in the project first"
        } else {
            "Choose a glTF with animations for this skeleton…"
        };
        self.menu = None;
        self.picker = None;
        self.palette = Some(Palette {
            query: String::new(),
            selected: 0,
            items,
            files_only: true,
            placeholder: Some(placeholder),
            ..Palette::default()
        });
    }

    /// The sound picker: the project's sound files by name, plus "Import
    /// from file…". Picks a clip for a new entity (`target: None`) or for
    /// entity `target`'s Audio Source.
    pub fn open_sound_picker(&mut self, target: Option<u64>) {
        let root = self.project_root.clone();
        let rel = |p: &Path| p.strip_prefix(&root).unwrap_or(p).display().to_string();
        let mut items: Vec<PaletteItem> = crate::sounds::project_sounds(&root, 2000)
            .into_iter()
            .map(|path| PaletteItem {
                label: path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                group: "Sound",
                hint: rel(&path),
                action: PaletteAction::Sound { path, target },
            })
            .collect();
        items.push(PaletteItem {
            label: "Import from file…".into(),
            group: "Import",
            hint: "copies it into sounds/".into(),
            action: PaletteAction::Menu(Action::Ui(super::menus::UiAction::Dialog(
                super::menus::DialogKind::ImportSound(target),
            ))),
        });
        self.menu = None;
        self.picker = None;
        self.palette = Some(Palette {
            query: String::new(),
            selected: 0,
            items,
            files_only: true,
            placeholder: Some(if target.is_some() {
                "Choose a sound for this entity…"
            } else {
                "Add a sound to the scene…"
            }),
            ..Palette::default()
        });
    }

    /// The model picker: the project's models (`.glb`, `.gltf`, `.obj`) by
    /// name, plus "Import from file…" for one outside the project. Picks a
    /// model for a new entity (`target: None`) or for entity `target`.
    pub fn open_model_picker(&mut self, target: Option<u64>) {
        let root = self.project_root.clone();
        let rel = |p: &Path| p.strip_prefix(&root).unwrap_or(p).display().to_string();
        let mut items: Vec<PaletteItem> = crate::models::project_models(&root, 2000)
            .into_iter()
            .map(|path| PaletteItem {
                label: path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                group: "Model",
                hint: rel(&path),
                action: PaletteAction::Model { path, target },
            })
            .collect();
        items.push(PaletteItem {
            label: "Import from file…".into(),
            group: "Import",
            hint: "copies it into models/".into(),
            action: PaletteAction::Menu(Action::Ui(super::menus::UiAction::Dialog(
                super::menus::DialogKind::ImportModel(target),
            ))),
        });
        self.menu = None;
        self.picker = None;
        self.palette = Some(Palette {
            query: String::new(),
            selected: 0,
            items,
            files_only: true,
            placeholder: Some(if target.is_some() {
                "Choose a model for this entity…"
            } else {
                "Add a model to the scene…"
            }),
            ..Palette::default()
        });
    }

    /// The palette's rectangle for a `w`-wide window.
    pub(super) fn palette_rect(&self, w: f32) -> Option<Rect> {
        let p = self.palette.as_ref()?;
        let rows = p.matches().len().clamp(1, ROWS);
        let width = WIDTH.min(w - 40.0);
        Some(Rect::new(
            (w - width) / 2.0,
            56.0,
            width,
            52.0 + rows as f32 * ROW_H + 30.0,
        ))
    }

    /// Draws the palette (and handles its mouse input).
    pub(super) fn draw_palette(&mut self, canvas: &mut Canvas, doc: &Document, w: f32) {
        let Some(r) = self.palette_rect(w) else {
            return;
        };
        let Some(p) = self.palette.clone() else {
            return;
        };
        canvas.fill_rounded(r.x + 3.0, r.y + 8.0, r.w, r.h, 10.0, color::shadow());
        canvas.fill_rounded(r.x, r.y, r.w, r.h, 10.0, color::surface());
        canvas.stroke_rounded(r.x, r.y, r.w, r.h, 10.0, color::border(), 1.0);

        // Search row.
        let sx = r.x + 22.0;
        let sy = r.y + 26.0;
        canvas.stroke_circle(sx, sy - 1.0, 5.5, color::text_dim(), 1.4);
        canvas.line(
            sx + 4.0,
            sy + 3.0,
            sx + 8.0,
            sy + 7.0,
            color::text_dim(),
            1.4,
        );
        let tx = r.x + 40.0;
        if p.query.is_empty() {
            canvas.text(
                tx,
                r.y + 17.0,
                14.0,
                if let Some(hint) = p.placeholder {
                    hint
                } else if p.text.is_some() {
                    "Search inside scripts…"
                } else if p.files_only {
                    "Go to script by name…"
                } else {
                    "Search commands, entities, scripts, settings…"
                },
                color::text_faint(),
            );
        }
        let qw = canvas.text(tx, r.y + 17.0, 14.0, &p.query, color::text());
        canvas.fill_rect(tx + qw + 1.0, r.y + 16.0, 1.5, 19.0, color::accent());
        canvas.line(r.x, r.y + 50.0, r.x + r.w, r.y + 50.0, color::border(), 1.0);

        // Results.
        let matches = p.matches();
        let raw = self.raw;
        if matches.is_empty() {
            let short = p.text.is_some() && p.query.trim().chars().count() < 2;
            canvas.text(
                r.x + 22.0,
                r.y + 60.0,
                layout::FONT_SIZE,
                if short {
                    "Type at least 2 characters (a capital letter matches case)"
                } else {
                    "No matches"
                },
                color::text_dim(),
            );
        }
        let start = p.selected.saturating_sub(ROWS - 1);
        let mut run = None;
        for (k, item) in matches.iter().enumerate().skip(start).take(ROWS) {
            let row = Rect::new(
                r.x + 6.0,
                r.y + 54.0 + (k - start) as f32 * ROW_H,
                r.w - 12.0,
                ROW_H - 2.0,
            );
            let hot = row.contains(raw.x, raw.y);
            if k == p.selected {
                canvas.fill_rounded(row.x, row.y, row.w, row.h, 6.0, color::select());
            } else if hot {
                canvas.fill_rounded(row.x, row.y, row.w, row.h, 6.0, color::hover());
            }
            let tag_w = canvas.measure_text(layout::SMALL_SIZE, item.group) + 14.0;
            canvas.fill_rounded(
                row.x + 12.0,
                row.y + 6.0,
                tag_w,
                row.h - 12.0,
                4.0,
                color::raised(),
            );
            canvas.text(
                row.x + 19.0,
                row.y + 7.5,
                layout::SMALL_SIZE,
                item.group,
                color::text_dim(),
            );
            // Labels share one column whatever the tag's width.
            let col = canvas.measure_text(layout::SMALL_SIZE, "Settings") + 14.0;
            let lx = row.x + 12.0 + col + 12.0;
            let hint_w = canvas
                .measure_text(layout::SMALL_SIZE, &item.hint)
                .min(row.w * 0.4);
            // Search in Scripts marks the match in the line.
            if p.text.is_some() {
                let q = p.query.trim();
                if let Some(at) = script_search::find_in_line(&item.label, q) {
                    if let (Some(before), Some(hit)) =
                        (item.label.get(..at), item.label.get(at..at + q.len()))
                    {
                        let hx = lx + canvas.measure_text(layout::FONT_SIZE, before);
                        let hw = canvas.measure_text(layout::FONT_SIZE, hit);
                        let room = row.x + row.w - hint_w - 20.0;
                        if hx < room {
                            canvas.fill_rounded(
                                hx - 1.0,
                                row.y + 5.0,
                                (hw + 2.0).min(room - hx),
                                row.h - 10.0,
                                3.0,
                                tiny_skia::Color::from_rgba8(232, 186, 92, 70),
                            );
                        }
                    }
                }
            }
            canvas.text_clipped(
                lx,
                row.y + 6.0,
                layout::FONT_SIZE,
                &item.label,
                color::text(),
                row.x + row.w - hint_w - lx - 20.0,
            );
            canvas.text_clipped(
                row.x + row.w - hint_w - 12.0,
                row.y + 8.0,
                layout::SMALL_SIZE,
                &item.hint,
                color::text_faint(),
                hint_w,
            );
            if hot {
                self.cursor = CursorHint::Pointer;
                if raw.pressed {
                    run = Some(item.action.clone());
                }
            }
        }
        let footer = if p.text.is_some() {
            "↑↓ navigate   Enter open at line   Tab find by name   Esc close"
        } else if p.finder {
            "↑↓ navigate   Enter open   Tab search inside scripts   Esc close"
        } else {
            "↑↓ navigate   Enter run   Esc close"
        };
        canvas.text(
            r.x + 22.0,
            r.y + r.h - 22.0,
            layout::SMALL_SIZE,
            footer,
            color::text_faint(),
        );
        let count = match &p.text {
            Some(t) if t.truncated => format!("first {MAX_TEXT_HITS} lines"),
            Some(_) => format!("{} lines", matches.len()),
            None => format!("{} results", matches.len()),
        };
        let cw = canvas.measure_text(layout::SMALL_SIZE, &count);
        canvas.text(
            r.x + r.w - cw - 22.0,
            r.y + r.h - 22.0,
            layout::SMALL_SIZE,
            &count,
            color::text_faint(),
        );
        if let Some(action) = run {
            self.palette = None;
            self.run_palette(action, doc);
        }
    }
}

/// `(script, entity name)` for every entity with a script, the script's
/// path canonical (so it compares with files found on disk).
fn script_users(doc: &Document) -> Vec<(PathBuf, String)> {
    doc.entities
        .iter()
        .filter_map(|e| {
            let path = doc.resolve(&e.data.script.as_ref()?.path);
            let path = std::fs::canonicalize(&path).unwrap_or(path);
            Some((path, e.name().to_string()))
        })
        .collect()
}

fn settings_title(page: SettingsPage) -> &'static str {
    match page {
        SettingsPage::Appearance => "Appearance",
        SettingsPage::Editor => "Script Editor",
        SettingsPage::Python => "Python",
        SettingsPage::Files => "Files",
        SettingsPage::Build => "Build",
        SettingsPage::AiLink => "AI Link",
        SettingsPage::Assistant => "Assistant",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_prefers_word_starts_and_runs() {
        assert!(fuzzy_score("ns", "File New Scene").is_some());
        assert!(fuzzy_score("xyz", "File New Scene").is_none());
        let a = fuzzy_score("save", "File Save Scene").unwrap();
        let b = fuzzy_score("save", "Settings: Files and autosave").unwrap();
        assert!(a > b, "{a} vs {b}");
        assert_eq!(fuzzy_score("", "anything"), Some(0));
    }

    #[test]
    fn the_script_finder_searches_names_folders_and_text_inside() {
        let dir = std::env::temp_dir().join(format!("oberon_finder_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("enemies")).unwrap();
        std::fs::write(
            dir.join("enemies/boss.py"),
            "def update(entity, ctx):\n    Rage = 3\n",
        )
        .unwrap();
        std::fs::write(dir.join("player.py"), "rage = 1\n").unwrap();
        let mut doc = Document::starter();
        doc.entities[0].data.script = Some(automata_core::Script {
            path: dir.join("player.py").display().to_string(),
        });
        let name = doc.entities[0].name().to_string();
        let mut ui = Ui::new();
        ui.project_root.clone_from(&dir);

        // By name, with the entities each script is on.
        ui.open_quick_open(&doc);
        let p = ui.palette.as_ref().unwrap();
        let player = p.items.iter().find(|i| i.label == "player.py").unwrap();
        assert!(
            player.hint.contains(&format!("on {name}")),
            "{}",
            player.hint
        );
        // A folder finds the scripts in it.
        ui.palette_text("enemies");
        let m = ui.palette.as_ref().unwrap().matches();
        assert_eq!(m[0].label, "boss.py");

        // Tab: the same query searches inside the scripts instead.
        ui.palette_key(PaletteKey::Tab, &doc);
        let p = ui.palette.as_ref().unwrap();
        assert!(p.text.is_some());
        assert_eq!(p.query, "enemies");
        assert!(p.matches().is_empty(), "no line says enemies");
        ui.palette.as_mut().unwrap().query.clear();
        ui.palette_text("rage");
        let m = ui.palette.as_ref().unwrap().matches();
        let hints: Vec<&str> = m.iter().map(|i| i.hint.as_str()).collect();
        assert_eq!(hints.len(), 2, "smart case: both lines: {hints:?}");
        assert!(hints[0].ends_with("boss.py:2"), "{hints:?}");
        // A capital matches case exactly.
        ui.palette_key(PaletteKey::Backspace, &doc);
        ui.palette_key(PaletteKey::Backspace, &doc);
        ui.palette_key(PaletteKey::Backspace, &doc);
        ui.palette_key(PaletteKey::Backspace, &doc);
        ui.palette_text("Rage");
        assert_eq!(ui.palette.as_ref().unwrap().matches().len(), 1);
        // Enter opens the script at the line.
        ui.palette_key(PaletteKey::Enter, &doc);
        assert!(!ui.palette_open());
        assert!(ui.out.contains(&Intent::OpenScriptAt {
            path: dir.join("enemies/boss.py"),
            line: 2
        }));

        // Search in Scripts starts with the given text; Tab goes back to names.
        ui.open_script_search(Some("rage\nmore"));
        assert_eq!(ui.palette.as_ref().unwrap().query, "rage");
        assert_eq!(ui.palette.as_ref().unwrap().matches().len(), 2);
        ui.palette_key(PaletteKey::Tab, &doc);
        assert!(ui.palette.as_ref().unwrap().text.is_none());
        // The command palette doesn't switch modes.
        ui.open_palette(&doc);
        ui.palette_key(PaletteKey::Tab, &doc);
        assert!(ui.palette.as_ref().unwrap().text.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn palette_filters_and_runs_commands() {
        let doc = Document::starter();
        let mut ui = Ui::new();
        ui.open_palette(&doc);
        assert!(ui.palette_open());
        let all = ui.palette.as_ref().unwrap().matches().len();
        assert!(all > 10, "{all}");

        // Entities are listed and selecting one selects it in the scene.
        ui.palette_text("crate 2");
        let first = ui.palette.as_ref().unwrap().matches()[0].label.clone();
        assert!(first.contains("Crate 2"), "{first}");
        ui.palette_key(PaletteKey::Enter, &doc);
        assert!(!ui.palette_open());
        let id = doc
            .entities
            .iter()
            .find(|e| e.name() == "Crate 2")
            .unwrap()
            .id;
        assert!(ui.out.contains(&Intent::Select(Some(id))), "{:?}", ui.out);

        // Settings pages open the Settings dialog.
        ui.open_palette(&doc);
        ui.palette_text("script editor");
        ui.palette_key(PaletteKey::Enter, &doc);
        assert!(matches!(
            ui.dialog,
            Some(super::super::dialogs::Dialog::Settings(
                SettingsPage::Editor
            ))
        ));

        // Escape and Backspace.
        ui.dialog = None;
        ui.open_palette(&doc);
        ui.palette_text("zz");
        ui.palette_key(PaletteKey::Backspace, &doc);
        assert_eq!(ui.palette.as_ref().unwrap().query, "z");
        ui.palette_key(PaletteKey::Escape, &doc);
        assert!(!ui.palette_open());

        // Labels outrank group-name matches; groups still work.
        ui.open_palette(&doc);
        ui.palette_text("sa");
        assert_eq!(ui.palette.as_ref().unwrap().matches()[0].label, "Save");
        ui.palette_key(PaletteKey::Escape, &doc);
        ui.open_palette(&doc);
        ui.palette_text("file save as");
        assert_eq!(ui.palette.as_ref().unwrap().matches()[0].label, "Save As");
    }
}
