//! What Studio has open: a game project's UI documents, laid out on pages.
//!
//! Studio's "file" is the project's `ui/` folder, as a Figma file:
//!
//! - **Pages** are its folders: `ui/` itself is the first page
//!   ("Screens"), and each folder under it another (`ui/menus/` is
//!   "menus", its screens `"menus/pause"` to scripts).
//! - **Frames** on a page are its documents, one top-level frame per
//!   screen, sized to the document's design size. Where a frame sits on
//!   the canvas is kept in the document's `extensions.studio` (`x`, `y`),
//!   which the game and Oberon keep and ignore.
//! - **Loose layers**, drawn outside every frame, aren't part of the game:
//!   they live on a page's scratch document in `.oberon/studio/`, like
//!   Figma's scratch space around frames.
//!
//! Nothing else is invented: every document is a plain `.ui.json` or
//! `.ui.ron` file the game loads as it is.

use std::path::{Path, PathBuf};

use oberon::json::Json;
use oberon::uidoc::{self, UiDoc, UiNode};

/// The gap between frames placed side by side.
pub const FRAME_GAP: f32 = 160.0;

/// One document on a page.
#[derive(Debug, Clone)]
pub struct Entry {
    /// Its file.
    pub path: PathBuf,
    /// The document as edited.
    pub doc: UiDoc,
    /// The document as last read or saved (to tell whether it's changed).
    pub saved: UiDoc,
    /// The page's scratch document (loose layers), not a game screen.
    pub scratch: bool,
    /// Couldn't be read: why (it's shown, and never saved over).
    pub error: Option<String>,
}

impl Entry {
    /// Whether it differs from its file.
    #[must_use]
    pub fn dirty(&self) -> bool {
        self.error.is_none() && self.doc != self.saved
    }

    /// Its frame's top-left on the canvas (world units).
    #[must_use]
    pub fn pos(&self) -> (f32, f32) {
        if self.scratch {
            return (0.0, 0.0);
        }
        studio_pos(&self.doc).unwrap_or((0.0, 0.0))
    }

    /// Moves its frame to `p` on the canvas.
    pub fn set_pos(&mut self, p: (f32, f32)) {
        if !self.scratch {
            set_studio_pos(&mut self.doc, p);
        }
    }

    /// Its frame on the canvas: x, y, width, height (world units).
    #[must_use]
    pub fn frame(&self) -> [f32; 4] {
        let (x, y) = self.pos();
        let (w, h) = self.doc.design_size;
        [x, y, w, h]
    }

    /// The screen's name, as scripts call it (`"menus/pause"`).
    #[must_use]
    pub fn name(&self) -> String {
        if self.scratch {
            return String::new();
        }
        uidoc::screen_name(&self.path)
    }

    /// The frame's title: its file's name without the extension.
    #[must_use]
    pub fn title(&self) -> String {
        let name = self.name();
        name.rsplit('/').next().unwrap_or(&name).to_string()
    }
}

/// Where the frame sits, from the document's `extensions.studio`.
#[must_use]
pub fn studio_pos(doc: &UiDoc) -> Option<(f32, f32)> {
    let s = doc.extensions.get("studio")?;
    let x = s.get("x")?.as_f64()?;
    let y = s.get("y")?.as_f64()?;
    Some((x as f32, y as f32))
}

/// Keeps where the frame sits in the document's `extensions.studio`.
pub fn set_studio_pos(doc: &mut UiDoc, (x, y): (f32, f32)) {
    let mut s = doc
        .extensions
        .get("studio")
        .cloned()
        .filter(|s| matches!(s, Json::Obj(_)))
        .unwrap_or_else(|| Json::obj(Vec::<(String, Json)>::new()));
    s.set("x", Json::Int(x.round() as i64));
    s.set("y", Json::Int(y.round() as i64));
    doc.extensions.insert("studio".into(), s);
}

/// Whether a node is locked in Studio (it can't be picked on the canvas).
#[must_use]
pub fn locked(node: &UiNode) -> bool {
    node.extensions
        .get("studio")
        .and_then(|s| s.get("locked"))
        .and_then(Json::as_bool)
        .unwrap_or(false)
}

/// Locks or unlocks a node.
pub fn set_locked(node: &mut UiNode, on: bool) {
    if on {
        let mut s = node
            .extensions
            .get("studio")
            .cloned()
            .filter(|s| matches!(s, Json::Obj(_)))
            .unwrap_or_else(|| Json::obj(Vec::<(String, Json)>::new()));
        s.set("locked", Json::Bool(true));
        node.extensions.insert("studio".into(), s);
    } else if let Some(Json::Obj(pairs)) = node.extensions.get_mut("studio") {
        pairs.retain(|(k, _)| k != "locked");
        if pairs.is_empty() {
            node.extensions.remove("studio");
        }
    }
}

/// A page: a folder of documents.
#[derive(Debug, Clone)]
pub struct Page {
    /// Its name ("Screens" for `ui/` itself, else the folder's path under
    /// `ui/`).
    pub name: String,
    /// Its folder.
    pub dir: PathBuf,
    /// Its documents; the first is the scratch document.
    pub docs: Vec<Entry>,
}

impl Page {
    /// The screens (every entry but the scratch document), with their
    /// indices.
    pub fn screens(&self) -> impl Iterator<Item = (usize, &Entry)> {
        self.docs.iter().enumerate().filter(|(_, e)| !e.scratch)
    }

    /// Where a new frame of width `w` goes: right of the others, top-aligned
    /// with the first.
    #[must_use]
    pub fn next_spot(&self) -> (f32, f32) {
        let mut right: Option<f32> = None;
        let mut top: Option<f32> = None;
        for (_, e) in self.screens() {
            let [x, y, w, _] = e.frame();
            right = Some(right.map_or(x + w, |r: f32| r.max(x + w)));
            top = Some(top.map_or(y, |t: f32| t.min(y)));
        }
        match (right, top) {
            (Some(r), Some(t)) => (r + FRAME_GAP, t),
            _ => (0.0, 0.0),
        }
    }
}

/// The open project.
#[derive(Debug, Clone)]
pub struct Workspace {
    /// The project's folder.
    pub root: PathBuf,
    /// Its `ui/` folder.
    pub ui_dir: PathBuf,
    /// The pages, `ui/` first.
    pub pages: Vec<Page>,
    /// Files of screens deleted or renamed: removed on the next save
    /// unless undo brought them back (kept in `.oberon/studio/trash/`).
    pub trash: Vec<PathBuf>,
}

/// Finds the project around `start` (a folder, a UI document or a scene
/// file): the nearest folder upwards with a `ui/` folder, `pyproject.toml`,
/// `build.ron` or a scene; else `start`'s folder.
#[must_use]
pub fn find_root(start: &Path) -> PathBuf {
    let start = if start.is_file() || start.extension().is_some() {
        start.parent().unwrap_or(start).to_path_buf()
    } else {
        start.to_path_buf()
    };
    // A document inside ui/: the project is above ui/.
    let mut at = Some(start.as_path());
    while let Some(dir) = at {
        if dir.file_name().is_some_and(|n| n == "ui") {
            if let Some(up) = dir.parent() {
                return up.to_path_buf();
            }
        }
        at = dir.parent();
    }
    let mut at = Some(start.as_path());
    while let Some(dir) = at {
        let marks = ["ui", "pyproject.toml", "build.ron", "level.ron"];
        if marks.iter().any(|m| dir.join(m).exists()) {
            return dir.to_path_buf();
        }
        at = dir.parent();
    }
    start
}

/// A page's scratch document's file.
fn scratch_path(root: &Path, page: &str) -> PathBuf {
    let safe: String = page
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    root.join(".oberon")
        .join("studio")
        .join(format!("{safe}.scratch.ui.json"))
}

/// An empty scratch document (loose layers sit at their own `x, y`).
fn scratch_doc() -> UiDoc {
    UiDoc {
        design_size: (0.0, 0.0),
        hud: true,
        modal: false,
        escape: false,
        ..UiDoc::default()
    }
}

fn read(path: &Path, scratch: bool) -> Entry {
    let (doc, error) = match UiDoc::load(path) {
        Ok(d) => (d, None),
        Err(e) if scratch && !path.exists() => {
            let _ = e;
            (scratch_doc(), None)
        }
        Err(e) => (UiDoc::default(), Some(e)),
    };
    Entry {
        path: path.to_path_buf(),
        saved: doc.clone(),
        doc,
        scratch,
        error,
    }
}

impl Workspace {
    /// Opens the project at `root`, reading every UI document under
    /// `ui/`. Frames without a place yet are put side by side.
    #[must_use]
    pub fn open(root: &Path) -> Self {
        let ui_dir = root.join("ui");
        let mut folders = vec![ui_dir.clone()];
        collect_dirs(&ui_dir, &mut folders);
        let mut pages = Vec::new();
        for dir in folders {
            let name = if dir == ui_dir {
                "Screens".to_string()
            } else {
                dir.strip_prefix(&ui_dir)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default()
            };
            let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
                .map(|rd| {
                    rd.filter_map(Result::ok)
                        .map(|e| e.path())
                        .filter(|p| p.is_file() && uidoc::is_ui_doc_path(p))
                        .filter(|p| uidoc::shadowed_by(p).is_none())
                        .collect()
                })
                .unwrap_or_default();
            files.sort();
            if files.is_empty() && dir != ui_dir {
                continue;
            }
            let mut docs = vec![read(&scratch_path(root, &name), true)];
            docs.extend(files.iter().map(|f| read(f, false)));
            let mut page = Page { name, dir, docs };
            place_new_frames(&mut page);
            pages.push(page);
        }
        Self {
            root: root.to_path_buf(),
            ui_dir,
            pages,
            trash: Vec::new(),
        }
    }

    /// Whether anything is unsaved.
    #[must_use]
    pub fn dirty(&self) -> bool {
        self.pages.iter().any(|p| p.docs.iter().any(Entry::dirty)) || !self.trash.is_empty()
    }

    /// Writes every changed document; returns how many were written, or
    /// the first error.
    ///
    /// # Errors
    /// A file couldn't be written.
    pub fn save(&mut self) -> Result<usize, String> {
        let mut n = 0;
        for page in &mut self.pages {
            for e in &mut page.docs {
                if !e.dirty() {
                    continue;
                }
                if e.scratch && e.doc.nodes.is_empty() && !e.path.exists() {
                    e.saved = e.doc.clone();
                    continue;
                }
                e.doc
                    .save(&e.path)
                    .map_err(|err| format!("couldn't write {}: {err}", e.path.display()))?;
                e.saved = e.doc.clone();
                n += 1;
            }
        }
        for old in std::mem::take(&mut self.trash) {
            let kept = self
                .pages
                .iter()
                .any(|p| p.docs.iter().any(|e| e.path == old));
            if kept || !old.is_file() {
                continue;
            }
            let bin = self.root.join(".oberon").join("studio").join("trash");
            let _ = std::fs::create_dir_all(&bin);
            let name = old
                .file_name()
                .map(std::ffi::OsStr::to_os_string)
                .unwrap_or_default();
            if std::fs::rename(&old, bin.join(&name)).is_err() {
                let _ = std::fs::remove_file(&old);
            }
            n += 1;
        }
        Ok(n)
    }

    /// Reads documents changed on disk by something else (Oberon, an
    /// editor, git) that Studio hasn't changed itself. Returns how many.
    pub fn reload_changed(&mut self) -> usize {
        let mut n = 0;
        for page in &mut self.pages {
            for e in &mut page.docs {
                if e.dirty() || e.scratch {
                    continue;
                }
                let Ok(doc) = UiDoc::load(&e.path) else {
                    continue;
                };
                if doc != e.saved {
                    let pos = e.pos();
                    e.doc = doc.clone();
                    e.saved = doc;
                    if studio_pos(&e.doc).is_none() {
                        set_studio_pos(&mut e.doc, pos);
                        e.saved = e.doc.clone();
                    }
                    n += 1;
                }
            }
        }
        n
    }

    /// A new screen document on page `page`, called `name` (a file name
    /// without extension; made unique), of `size`, at `pos` (or right of
    /// the others). Returns its index on the page.
    pub fn new_screen(
        &mut self,
        page: usize,
        name: &str,
        size: (f32, f32),
        pos: Option<(f32, f32)>,
    ) -> usize {
        let p = &mut self.pages[page];
        let base = slug(name);
        let mut file = p.dir.join(format!("{base}.ui.json"));
        let mut i = 2;
        while file.exists() || p.docs.iter().any(|e| e.path == file) {
            file = p.dir.join(format!("{base}-{i}.ui.json"));
            i += 1;
        }
        let spot = pos.unwrap_or_else(|| p.next_spot());
        let mut doc = UiDoc {
            design_size: size,
            ..UiDoc::default()
        };
        set_studio_pos(&mut doc, spot);
        p.docs.push(Entry {
            path: file,
            doc,
            // Never saved: an empty default, so it counts as changed.
            saved: UiDoc {
                nodes: vec![UiNode::bare(uidoc::NodeKind::Space)],
                ..UiDoc::default()
            },
            scratch: false,
            error: None,
        });
        p.docs.len() - 1
    }

    /// A new, empty page (folder `ui/<name>`); returns its index.
    pub fn new_page(&mut self, name: &str) -> usize {
        let base = slug(name);
        let mut name = base.clone();
        let mut i = 2;
        while self.pages.iter().any(|p| p.name == name) {
            name = format!("{base}-{i}");
            i += 1;
        }
        let dir = self.ui_dir.join(&name);
        self.pages.push(Page {
            docs: vec![read(&scratch_path(&self.root, &name), true)],
            name,
            dir,
        });
        self.pages.len() - 1
    }
}

/// Folders under `dir`, depth first, sorted, skipping hidden ones.
fn collect_dirs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut dirs: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && !p
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with('.'))
        })
        .collect();
    dirs.sort();
    for d in dirs {
        out.push(d.clone());
        collect_dirs(&d, out);
    }
}

/// Puts frames that have no place yet in a row right of those that do.
/// Only the edited copy changes, so a file isn't rewritten for it unless
/// it's saved for something else.
fn place_new_frames(page: &mut Page) {
    let unplaced: Vec<usize> = page
        .screens()
        .filter(|(_, e)| studio_pos(&e.doc).is_none())
        .map(|(i, _)| i)
        .collect();
    for i in unplaced {
        let spot = page.next_spot_excluding(i);
        let e = &mut page.docs[i];
        set_studio_pos(&mut e.doc, spot);
        // Not a change worth saving on its own.
        set_studio_pos(&mut e.saved, spot);
    }
}

impl Page {
    fn next_spot_excluding(&self, skip: usize) -> (f32, f32) {
        let mut right: Option<f32> = None;
        let mut top: Option<f32> = None;
        for (i, e) in self.screens() {
            if i == skip || studio_pos(&e.doc).is_none() {
                continue;
            }
            let [x, y, w, _] = e.frame();
            right = Some(right.map_or(x + w, |r: f32| r.max(x + w)));
            top = Some(top.map_or(y, |t: f32| t.min(y)));
        }
        match (right, top) {
            (Some(r), Some(t)) => (r + FRAME_GAP, t),
            _ => (0.0, 0.0),
        }
    }
}

/// A file-name-safe version of `name`: lower case, `-` for spaces.
#[must_use]
pub fn slug(name: &str) -> String {
    let s: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() {
        "screen".into()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("studio-file-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("ui/menus")).unwrap();
        d
    }

    #[test]
    fn folders_are_pages_and_documents_frames() {
        let root = temp("pages");
        UiDoc::template_menu()
            .save(&root.join("ui/title.ui.json"))
            .unwrap();
        UiDoc::template_hud()
            .save(&root.join("ui/hud.ui.ron"))
            .unwrap();
        UiDoc::template_menu()
            .save(&root.join("ui/menus/pause.ui.json"))
            .unwrap();
        let ws = Workspace::open(&root);
        let names: Vec<&str> = ws.pages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Screens", "menus"]);
        let screens: Vec<String> = ws.pages[0].screens().map(|(_, e)| e.name()).collect();
        assert_eq!(screens, ["hud", "title"]);
        assert_eq!(
            ws.pages[1].screens().next().unwrap().1.name(),
            "menus/pause"
        );
        // Placed side by side, without counting as a change.
        let a = ws.pages[0].docs[1].frame();
        let b = ws.pages[0].docs[2].frame();
        assert_eq!(a[0], 0.0);
        assert_eq!(b[0], a[2] + FRAME_GAP);
        assert!(!ws.dirty());
        assert_eq!(find_root(&root.join("ui/menus/pause.ui.json")), root);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_new_screen_is_saved_where_the_game_finds_it() {
        let root = temp("new");
        let mut ws = Workspace::open(&root);
        let i = ws.new_screen(0, "Main Menu", (1280.0, 720.0), None);
        assert!(ws.dirty());
        assert_eq!(ws.save().unwrap(), 1);
        let file = root.join("ui/main-menu.ui.json");
        assert!(file.is_file());
        let back = UiDoc::load(&file).unwrap();
        assert_eq!(studio_pos(&back), Some((0.0, 0.0)));
        assert_eq!(ws.pages[0].docs[i].name(), "main-menu");
        // Moved and saved: the place is kept in the file.
        ws.pages[0].docs[i].set_pos((300.0, -40.0));
        ws.save().unwrap();
        let again = Workspace::open(&root);
        assert_eq!(again.pages[0].docs[1].pos(), (300.0, -40.0));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn locks_live_in_the_node_extensions() {
        let mut n = UiNode::new(uidoc::NodeKind::Rect);
        assert!(!locked(&n));
        set_locked(&mut n, true);
        assert!(locked(&n));
        set_locked(&mut n, false);
        assert!(!locked(&n));
        assert!(n.extensions.is_empty());
    }
}
