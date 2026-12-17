//! The scripts behind an entity, for the Inspector's Script section and
//! Settings ▸ Script Editor ▸ Open script on select:
//!
//! - its own script (Edit / Detach), or a one-click **Add Script** that
//!   creates `scripts/<name>.py` from the template and attaches it;
//! - the scripts on what it's attached to (its parents, following
//!   `Attach To` up the chain);
//! - the scripts that look it up by name (`ctx.scene["Crate"]`).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::menus::DialogKind;
use super::{ButtonStyle, CursorHint, Intent, PlayState, Rect, Ui};
use crate::canvas::Canvas;
use crate::code::ScriptOnSelect;
use crate::doc::{Document, EntityEntry};
use crate::script_search::{self, NameRef};
use crate::theme::{color, layout};

/// How long scanned name references stay fresh (scripts change on disk).
const REFS_TTL: Duration = Duration::from_secs(3);

/// Most name references the Inspector lists.
const MAX_REFS_SHOWN: usize = 5;

/// A script on an entity that `entity` is attached to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParentScript {
    /// The parent's name.
    pub parent: String,
    /// The script's scene-relative path as written.
    pub rel: String,
    /// The script, resolved.
    pub path: PathBuf,
}

/// The scripts on `e`'s parents: following `Attach To` (by name) up the
/// chain, nearest first, stopping at loops.
#[must_use]
pub fn parent_scripts(doc: &Document, e: &EntityEntry) -> Vec<ParentScript> {
    let mut out = Vec::new();
    let mut seen = vec![e.id];
    let mut next = e.data.attach.as_ref().map(|a| a.to.clone());
    while let Some(name) = next.take() {
        let Some(p) = doc
            .entities
            .iter()
            .find(|p| p.data.name.as_deref() == Some(name.as_str()))
        else {
            break;
        };
        if seen.contains(&p.id) {
            break;
        }
        seen.push(p.id);
        if let Some(s) = &p.data.script {
            out.push(ParentScript {
                parent: name.clone(),
                rel: s.path.clone(),
                path: doc.resolve(&s.path),
            });
        }
        next = p.data.attach.as_ref().map(|a| a.to.clone());
    }
    out
}

/// The script file Add Script makes for `e`: `scripts/<name>.py` beside
/// the scene.
#[must_use]
pub fn starter_script(doc: &Document, e: &EntityEntry) -> PathBuf {
    let name = e.data.name.as_deref().unwrap_or_default();
    doc.base_dir()
        .join("scripts")
        .join(script_search::script_file_name(name))
}

/// The Inspector's cached scan of scripts naming an entity.
#[derive(Debug, Clone, Default)]
pub struct ScriptLinkState {
    refs: Option<(String, Instant, Vec<NameRef>)>,
    /// The selection last seen by Open script on select.
    seen: Option<u64>,
    /// Whether a frame has run yet: the first selection (loading a scene)
    /// doesn't open anything.
    started: bool,
}

impl Ui {
    /// The project scripts that quote `name` (cached for a few seconds).
    fn name_refs(&mut self, name: &str) -> Vec<NameRef> {
        if let Some((n, at, refs)) = &self.script_links.refs {
            if n == name && at.elapsed() < REFS_TTL {
                return refs.clone();
            }
        }
        let open: Vec<(PathBuf, String)> = self
            .code
            .tabs
            .iter()
            .map(|t| (t.path.clone(), t.buf.text()))
            .collect();
        let files = script_search::load_scripts(&self.project_root, &open, 2000);
        let refs = script_search::name_refs(&files, name, 200);
        self.script_links.refs = Some((name.to_string(), Instant::now(), refs.clone()));
        refs
    }

    /// Forgets scanned name references (files changed).
    pub(super) fn forget_script_refs(&mut self) {
        self.script_links.refs = None;
    }

    /// The script that best explains entity `id`, and the line to open it
    /// at: its own, else its nearest parent's, else the first that looks
    /// it up by name.
    pub fn script_for(&mut self, doc: &Document, id: u64) -> Option<(PathBuf, Option<u32>)> {
        let e = doc.entities.iter().find(|e| e.id == id)?;
        if let Some(s) = &e.data.script {
            return Some((doc.resolve(&s.path), None));
        }
        if let Some(p) = parent_scripts(doc, e).into_iter().next() {
            return Some((p.path, None));
        }
        let name = e.data.name.clone()?;
        self.name_refs(&name)
            .into_iter()
            .next()
            .map(|r| (r.path, Some(r.line)))
    }

    /// Open script on select: when the selection changes while editing,
    /// opens the selected entity's script as Settings ▸ Script Editor
    /// says.
    pub(super) fn follow_selection_script(&mut self, doc: &Document) {
        let now = doc.selected;
        let changed = self.script_links.started && self.script_links.seen != now;
        self.script_links.started = true;
        self.script_links.seen = now;
        let mode = self.prefs.editor.script_on_select;
        if !changed || mode == ScriptOnSelect::Off || self.play != PlayState::Editing {
            return;
        }
        let Some((path, line)) = now.and_then(|id| self.script_for(doc, id)) else {
            return;
        };
        if !path.is_file() {
            return;
        }
        // "Open tab" keeps the Scene in front, but a script already in
        // front gives way to the selection's.
        if mode == ScriptOnSelect::Switch || self.code.current().is_some() {
            self.open_code(&path, line);
        } else if let Err(e) = self.code.open_in_background(&path, line) {
            self.log(super::LogLevel::Error, e);
        }
    }

    /// The Script section: the entity's own script, or Add Script; then
    /// the scripts on its parents and the ones that use its name. Returns
    /// the y after it.
    #[allow(clippy::too_many_lines)]
    pub(super) fn script_section(
        &mut self,
        canvas: &mut Canvas,
        doc: &Document,
        e: &EntityEntry,
        x: f32,
        y: f32,
        w: f32,
    ) -> f32 {
        let (mut y, open) = self.section(canvas, x, y, w, "Script", e.id, None, false);
        if !open {
            return y;
        }
        let editing = self.play == PlayState::Editing;
        let style = |on: bool, s: ButtonStyle| if on { s } else { ButtonStyle::Disabled };
        let bw = (w - layout::LABEL_W - 6.0) / 2.0;
        if let Some(script) = &e.data.script {
            let path = doc.resolve(&script.path);
            let exists = path.is_file();
            if self.row_visible(Rect::new(x, y, w, layout::FIELD_H)) {
                self.row_label(canvas, x, y, "File");
                let r = Rect::new(x + layout::LABEL_W, y, w - layout::LABEL_W, layout::FIELD_H);
                canvas.fill_rounded(r.x, r.y, r.w, r.h, 3.0, color::field());
                canvas.stroke_rounded(r.x, r.y, r.w, r.h, 3.0, color::border(), 1.0);
                canvas.text_clipped(
                    r.x + 6.0,
                    r.y + 3.0,
                    layout::FONT_SIZE,
                    &script.path,
                    if exists {
                        color::accent_soft()
                    } else {
                        color::danger()
                    },
                    r.w - 12.0,
                );
                if self.hot(r) {
                    self.cursor = CursorHint::Pointer;
                    if self.p.double_click {
                        self.out.push(Intent::OpenScript(path.clone()));
                    }
                }
            }
            y += layout::ROW_STEP;
            if !exists && self.row_visible(Rect::new(x, y, w, 16.0)) {
                canvas.text(
                    x,
                    y,
                    layout::SMALL_SIZE,
                    "File not found (Edit creates it)",
                    color::danger(),
                );
                y += 18.0;
            }
            let edit_r = Rect::new(x + layout::LABEL_W, y, bw, 22.0);
            if self.row_visible(edit_r) {
                if self.button(canvas, edit_r, "Edit Script", ButtonStyle::Accent) {
                    self.out.push(if exists {
                        Intent::OpenScript(path)
                    } else {
                        Intent::NewScript(path)
                    });
                }
                let detach = Rect::new(edit_r.x + bw + 6.0, y, bw, 22.0);
                if self.button(
                    canvas,
                    detach,
                    "Detach",
                    style(editing, ButtonStyle::Normal),
                ) {
                    self.out.push(Intent::DetachScript(e.id));
                }
            }
            y += 28.0;
            for line in [
                "update(entity, ctx) runs every frame in Play;",
                "start(entity, ctx) once.",
            ] {
                if self.row_visible(Rect::new(x, y, w, 16.0)) {
                    canvas.text(x, y, layout::SMALL_SIZE, line, color::text_dim());
                }
                y += 16.0;
            }
        } else {
            // No script: make one named after the entity in one click.
            let starter = starter_script(doc, e);
            let rel = doc.relative(&starter);
            let exists = starter.is_file();
            let add_r = Rect::new(x + layout::LABEL_W, y, bw, 22.0);
            if self.row_visible(add_r) {
                self.row_label(canvas, x, y + 2.0, "None");
                let label = if exists {
                    "Attach Script"
                } else {
                    "Add Script"
                };
                if self.button(canvas, add_r, label, style(editing, ButtonStyle::Accent)) {
                    self.out.push(Intent::AttachScript {
                        id: e.id,
                        path: starter.clone(),
                    });
                }
                let choose = Rect::new(add_r.x + bw + 6.0, y, bw, 22.0);
                if self.button(
                    canvas,
                    choose,
                    "Choose…",
                    style(editing, ButtonStyle::Normal),
                ) {
                    self.open_dialog_kind(DialogKind::AttachScript(e.id), doc);
                }
            }
            y += 26.0;
            if self.row_visible(Rect::new(x, y, w, 16.0)) {
                let what = if exists {
                    format!("Attaches the existing {rel}")
                } else {
                    format!("Creates {rel} and attaches it")
                };
                canvas.text_clipped(
                    x + layout::LABEL_W,
                    y,
                    layout::SMALL_SIZE,
                    &what,
                    color::text_dim(),
                    w - layout::LABEL_W,
                );
            }
            y += 18.0;
        }

        // Scripts on what it's attached to.
        let parents = parent_scripts(doc, e);
        if !parents.is_empty() {
            y += 4.0;
            if self.row_visible(Rect::new(x, y, w, 16.0)) {
                canvas.text(
                    x,
                    y,
                    layout::SMALL_SIZE,
                    "On its parents",
                    color::text_dim(),
                );
            }
            y += 18.0;
            for p in parents {
                let exists = p.path.is_file();
                let open = if exists {
                    Intent::OpenScript(p.path)
                } else {
                    Intent::NewScript(p.path)
                };
                y = self.link_row(canvas, x, y, w, &p.parent, &p.rel, open);
            }
        }

        // Scripts that look it up by name.
        if let Some(name) = e.data.name.clone().filter(|n| !n.trim().is_empty()) {
            let refs = self.name_refs(&name);
            if !refs.is_empty() {
                y += 4.0;
                if self.row_visible(Rect::new(x, y, w, 16.0)) {
                    canvas.text(
                        x,
                        y,
                        layout::SMALL_SIZE,
                        &format!("Used by name (\"{name}\")"),
                        color::text_dim(),
                    );
                }
                y += 18.0;
                let root = self.project_root.clone();
                for r in refs.iter().take(MAX_REFS_SHOWN) {
                    let file = r.path.strip_prefix(&root).unwrap_or(&r.path).display();
                    let label = format!("{file}:{}", r.line);
                    let open = Intent::OpenScriptAt {
                        path: r.path.clone(),
                        line: r.line,
                    };
                    y = self.link_row(canvas, x, y, w, &label, &r.text, open);
                }
                if refs.len() > MAX_REFS_SHOWN {
                    let more = Rect::new(x + layout::LABEL_W, y, w - layout::LABEL_W, 20.0);
                    if self.row_visible(more) {
                        let label =
                            format!("{} more: Search in Scripts", refs.len() - MAX_REFS_SHOWN);
                        if self.button(canvas, more, &label, ButtonStyle::Ghost) {
                            self.open_script_search(Some(&name));
                        }
                    }
                    y += 24.0;
                }
            }
        }
        y + 8.0
    }

    /// One script link: `label` (bright) and `detail` (dim) with an Edit
    /// button; double-clicking the row opens it too.
    #[allow(clippy::too_many_arguments)]
    fn link_row(
        &mut self,
        canvas: &mut Canvas,
        x: f32,
        y: f32,
        w: f32,
        label: &str,
        detail: &str,
        open: Intent,
    ) -> f32 {
        let row = Rect::new(x, y, w, 22.0);
        if self.row_visible(row) {
            let edit = Rect::new(x + w - 46.0, y, 46.0, 22.0);
            let text_w = w - 54.0;
            let lw = canvas
                .measure_text(layout::FONT_SIZE, label)
                .min(text_w * 0.6);
            canvas.text_clipped(
                x + 2.0,
                y + 3.0,
                layout::FONT_SIZE,
                label,
                color::accent_soft(),
                lw,
            );
            canvas.text_clipped(
                x + lw + 10.0,
                y + 5.0,
                layout::SMALL_SIZE,
                detail,
                color::text_faint(),
                text_w - lw - 10.0,
            );
            let clicked = self.button(canvas, edit, "Edit", ButtonStyle::Normal);
            let text_r = Rect::new(x, y, text_w, 22.0);
            if self.hot(text_r) {
                self.cursor = CursorHint::Pointer;
            }
            if clicked || (self.hot(text_r) && self.p.double_click) {
                self.out.push(open);
            }
        }
        y + 24.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use automata_core::scene_file::AttachData;
    use automata_core::Script;

    fn named(doc: &mut Document, name: &str) -> u64 {
        let id = doc.entities[0].id;
        let mut e = doc.entities[0].clone();
        e.data = automata_core::EntityData {
            name: Some(name.into()),
            ..Default::default()
        };
        e.id = doc.entities.iter().map(|e| e.id).max().unwrap_or(id) + 1;
        let id = e.id;
        doc.entities.push(e);
        id
    }

    #[test]
    fn parent_scripts_follow_attach_to_up_the_chain_and_stop_at_loops() {
        let mut doc = Document::starter();
        let ship = named(&mut doc, "Ship");
        let turret = named(&mut doc, "Turret");
        let barrel = named(&mut doc, "Barrel");
        let set = |doc: &mut Document, id: u64, f: &dyn Fn(&mut automata_core::EntityData)| {
            let i = doc.index_of(id).unwrap();
            f(&mut doc.entities[i].data);
        };
        set(&mut doc, ship, &|d| {
            d.script = Some(Script {
                path: "scripts/ship.py".into(),
            });
        });
        set(&mut doc, turret, &|d| {
            d.attach = Some(AttachData {
                to: "Ship".into(),
                bone: String::new(),
            });
            d.script = Some(Script {
                path: "scripts/turret.py".into(),
            });
        });
        set(&mut doc, barrel, &|d| {
            d.attach = Some(AttachData {
                to: "Turret".into(),
                bone: String::new(),
            });
        });
        let e = &doc.entities[doc.index_of(barrel).unwrap()];
        let found: Vec<(String, String)> = parent_scripts(&doc, e)
            .into_iter()
            .map(|p| (p.parent, p.rel))
            .collect();
        assert_eq!(
            found,
            vec![
                ("Turret".into(), "scripts/turret.py".into()),
                ("Ship".into(), "scripts/ship.py".into()),
            ]
        );
        // A loop (Ship attached to Barrel) ends the walk.
        set(&mut doc, ship, &|d| {
            d.attach = Some(AttachData {
                to: "Barrel".into(),
                bone: String::new(),
            });
        });
        let e = &doc.entities[doc.index_of(barrel).unwrap()];
        assert_eq!(parent_scripts(&doc, e).len(), 2);

        // The best script for the barrel is its nearest parent's.
        let mut ui = Ui::new();
        let (path, line) = ui.script_for(&doc, barrel).unwrap();
        assert!(path.ends_with("scripts/turret.py"), "{path:?}");
        assert_eq!(line, None);
    }

    /// Draws the Script section for `id` at (10, 10), clicking `at`
    /// (relative to the section's first row) when given; returns the
    /// intents.
    fn section(ui: &mut Ui, doc: &Document, id: u64, at: Option<(f32, f32)>) -> Vec<Intent> {
        let mut canvas = Canvas::new(600, 900);
        ui.clip = (0.0, 900.0);
        ui.out.clear();
        let (x, y, w) = (10.0, 10.0, 320.0);
        // The rows start under the header, wherever the header ends.
        ui.p = super::super::Pointer::default();
        let e = doc.entities[doc.index_of(id).unwrap()].clone();
        let (top, _) = ui.section(&mut canvas, x, y, w, "Script", id, None, false);
        if let Some((dx, dy)) = at {
            ui.p = super::super::Pointer {
                x: x + dx,
                y: top + dy,
                pressed: true,
                down: true,
                ..Default::default()
            };
        }
        ui.script_section(&mut canvas, doc, &e, x, y, w);
        std::mem::take(&mut ui.out)
    }

    #[test]
    fn add_script_creates_one_named_after_the_entity_and_attaches_it() {
        let mut doc = Document::starter();
        let id = named(&mut doc, "Red Crate");
        let mut ui = Ui::new();
        // Add Script is the first button of the first row.
        let out = section(&mut ui, &doc, id, Some((layout::LABEL_W + 10.0, 8.0)));
        let want = doc.base_dir().join("scripts/red_crate.py");
        assert_eq!(out, vec![Intent::AttachScript { id, path: want }]);
        // Not while playing.
        ui.play = PlayState::Playing;
        let out = section(&mut ui, &doc, id, Some((layout::LABEL_W + 10.0, 8.0)));
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn the_section_links_scripts_that_use_the_name() {
        let dir = std::env::temp_dir().join(format!("oberon_links_ui_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::write(
            dir.join("scripts/gate.py"),
            "def update(entity, ctx):\n    pass\n    ctx.scene['Lever'].visible = True\n",
        )
        .unwrap();
        let mut doc = Document::starter();
        let lever = named(&mut doc, "Lever");
        let mut ui = Ui::new();
        ui.project_root.clone_from(&dir);
        // Rows: Add Script (26) and its note (18), the heading (4 + 18),
        // then the link, whose Edit button is at the right.
        let out = section(
            &mut ui,
            &doc,
            lever,
            Some((320.0 - 20.0, 26.0 + 18.0 + 22.0 + 8.0)),
        );
        assert_eq!(
            out,
            vec![Intent::OpenScriptAt {
                path: dir.join("scripts/gate.py"),
                line: 3
            }]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_entity_menu_offers_the_parents_script_and_add_script() {
        let mut doc = Document::starter();
        let ship = named(&mut doc, "Ship");
        let gun = named(&mut doc, "Gun");
        let i = doc.index_of(ship).unwrap();
        doc.entities[i].data.script = Some(Script {
            path: "scripts/ship.py".into(),
        });
        let i = doc.index_of(gun).unwrap();
        doc.entities[i].data.attach = Some(AttachData {
            to: "Ship".into(),
            bone: String::new(),
        });
        let ui = Ui::new();
        let menu = ui.entity_menu(&doc, gun);
        let find = |label: &str| menu.iter().find(|m| m.label == label).cloned();
        assert_eq!(
            find("Edit Ship's Script").and_then(|m| m.action),
            Some(super::super::menus::Action::Intent(Intent::OpenScript(
                doc.resolve("scripts/ship.py")
            )))
        );
        assert_eq!(
            find("Add Script").and_then(|m| m.action),
            Some(super::super::menus::Action::Intent(Intent::AttachScript {
                id: gun,
                path: doc.base_dir().join("scripts/gun.py"),
            }))
        );
        assert!(find("Attach Script…").is_some());
        // Its own script is simply Edit Script.
        let menu = ui.entity_menu(&doc, ship);
        assert!(menu.iter().any(|m| m.label == "Edit Script"));
        assert!(!menu.iter().any(|m| m.label == "Add Script"));
    }

    #[test]
    fn starter_scripts_are_named_after_the_entity() {
        let mut doc = Document::starter();
        let id = named(&mut doc, "Red Crate");
        let e = &doc.entities[doc.index_of(id).unwrap()];
        let path = starter_script(&doc, e);
        assert!(path.ends_with("scripts/red_crate.py"), "{path:?}");
        assert_eq!(doc.relative(&path), "scripts/red_crate.py");
    }

    #[test]
    fn name_references_and_open_on_select() {
        let dir = std::env::temp_dir().join(format!("oberon_links_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::write(
            dir.join("scripts/door.py"),
            "def update(entity, ctx):\n    ctx.scene[\"Lever\"].visible = True\n",
        )
        .unwrap();
        let mut doc = Document::starter();
        let lever = named(&mut doc, "Lever");
        let mut ui = Ui::new();
        ui.project_root.clone_from(&dir);
        let (path, line) = ui.script_for(&doc, lever).unwrap();
        assert_eq!(path, dir.join("scripts/door.py"));
        assert_eq!(line, Some(2));

        // Off by default: selecting opens nothing.
        doc.selected = None;
        ui.follow_selection_script(&doc);
        doc.selected = Some(lever);
        ui.follow_selection_script(&doc);
        assert!(ui.code.tabs.is_empty());

        // Open tab: a tab opens at the line, the Scene stays in front.
        ui.prefs.editor.script_on_select = ScriptOnSelect::Tab;
        doc.selected = None;
        ui.follow_selection_script(&doc);
        doc.selected = Some(lever);
        ui.follow_selection_script(&doc);
        assert_eq!(ui.code.tabs.len(), 1);
        assert!(ui.code.current().is_none(), "the Scene stays in front");
        assert_eq!(ui.code.tabs[0].buf.cursor.line, 1);

        // Switch to it: the script comes to the front.
        ui.prefs.editor.script_on_select = ScriptOnSelect::Switch;
        doc.selected = None;
        ui.follow_selection_script(&doc);
        doc.selected = Some(lever);
        ui.follow_selection_script(&doc);
        assert_eq!(ui.code.tabs.len(), 1, "the same tab");
        assert!(ui.code.current().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
