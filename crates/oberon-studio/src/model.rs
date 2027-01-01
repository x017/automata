//! Studio's state: the open project, the page and its camera, the
//! selection, the tool, undo history, and the edits every panel makes.

use std::collections::HashSet;
use std::path::PathBuf;

use oberon::ui::ui_images::UiImages;
use oberon::uidoc::{self, NodeKind, Placed, UiDoc, UiNode};

use crate::file::{Entry, Workspace};
use crate::menu::Popup;

/// What's selected: a node of a document on the current page, or (with an
/// empty `path`) the document's frame itself.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Sel {
    /// The document's index on the page.
    pub doc: usize,
    /// The node's path in it; empty: the screen frame.
    pub path: Vec<usize>,
}

impl Sel {
    /// A screen's frame.
    #[must_use]
    pub fn frame(doc: usize) -> Self {
        Self {
            doc,
            path: Vec::new(),
        }
    }

    /// A node.
    #[must_use]
    pub fn node(doc: usize, path: Vec<usize>) -> Self {
        Self { doc, path }
    }

    /// Whether it's a screen's frame.
    #[must_use]
    pub fn is_frame(&self) -> bool {
        self.path.is_empty()
    }

    /// Its parent (a node's parent node, or the frame), `None` for a frame.
    #[must_use]
    pub fn parent(&self) -> Option<Self> {
        let (_, up) = self.path.split_last()?;
        Some(Self::node(self.doc, up.to_vec()))
    }
}

/// The canvas tools (the floating toolbar).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    /// Select and move (V).
    Move,
    /// Pan the canvas (H, or hold Space).
    Hand,
    /// Draw a frame (F): a new screen on the empty canvas, a Frame node
    /// inside one.
    Frame,
    /// Draw a rectangle (R).
    Rect,
    /// Draw an ellipse (O).
    Ellipse,
    /// Draw a line (L).
    Line,
    /// Click points of a closed path (P).
    Pen,
    /// Click to type text (T).
    Text,
    /// Place a game widget of this kind.
    Widget(NodeKind),
}

impl Tool {
    /// Its name in tooltips and menus.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Move => "Move",
            Self::Hand => "Hand",
            Self::Frame => "Frame",
            Self::Rect => "Rectangle",
            Self::Ellipse => "Ellipse",
            Self::Line => "Line",
            Self::Pen => "Pen",
            Self::Text => "Text",
            Self::Widget(k) => k.label(),
        }
    }

    /// The node it draws (`None`: it draws nothing).
    #[must_use]
    pub fn kind(self) -> Option<NodeKind> {
        match self {
            Self::Move | Self::Hand => None,
            Self::Frame => Some(NodeKind::Frame),
            Self::Rect => Some(NodeKind::Rect),
            Self::Ellipse => Some(NodeKind::Ellipse),
            Self::Line => Some(NodeKind::Line),
            Self::Pen => Some(NodeKind::Path),
            Self::Text => Some(NodeKind::Label),
            Self::Widget(k) => Some(k),
        }
    }
}

/// The right panel's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightTab {
    /// How it looks (Figma's Design tab).
    Design,
    /// How the game uses it: names, values, bindings, where it's shown.
    Game,
}

/// The left panel's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftTab {
    /// Pages and layers.
    File,
    /// Components.
    Assets,
}

/// Where the canvas looks: the world point at its top-left, and pixels
/// per world unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cam {
    /// The world x at the canvas' left edge.
    pub x: f32,
    /// The world y at the canvas' top edge.
    pub y: f32,
    /// Screen pixels per world unit (UI unit).
    pub zoom: f32,
}

impl Default for Cam {
    fn default() -> Self {
        Self {
            x: -100.0,
            y: -100.0,
            zoom: 0.5,
        }
    }
}

/// The zoom's range (Figma's: 2% to 25600%).
pub const ZOOM_RANGE: (f32, f32) = (0.02, 256.0);

/// One laid-out document: where its frame's origin is on the canvas and
/// where its nodes are (UI units from that origin).
#[derive(Debug, Clone)]
pub struct Laid {
    /// The document's index on the page.
    pub doc: usize,
    /// Its frame's top-left (world units).
    pub origin: (f32, f32),
    /// Its frame's size (world units); `(0, 0)` for the scratch document.
    pub size: (f32, f32),
    /// Its nodes as the game lays them out.
    pub placed: Vec<Placed>,
}

impl Laid {
    /// The box of the node at `path` (world units), the frame's for an
    /// empty path.
    #[must_use]
    pub fn rect(&self, path: &[usize]) -> Option<[f32; 4]> {
        if path.is_empty() {
            return Some([self.origin.0, self.origin.1, self.size.0, self.size.1]);
        }
        let p = self.placed.iter().find(|p| p.path == path)?;
        Some([
            self.origin.0 + p.rect[0],
            self.origin.1 + p.rect[1],
            p.rect[2],
            p.rect[3],
        ])
    }
}

/// An undo step: a page's documents and the selection as they were.
#[derive(Debug, Clone)]
struct Snapshot {
    page: usize,
    docs: Vec<(PathBuf, UiDoc, bool)>,
    sel: Vec<Sel>,
}

/// Undo and redo.
#[derive(Debug, Default)]
pub struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// The last checkpoint's key and frame (edits with the same key on
    /// consecutive frames, like dragging a number, are one step).
    last: Option<(String, u64)>,
}

/// How many undo steps are kept.
const UNDO_LIMIT: usize = 200;

/// A request for the window shell or the OS (tests read them instead).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Run a program: its arguments (the first is the program).
    Spawn(Vec<String>, std::path::PathBuf),
    /// Close the window.
    Quit,
}

/// A pen path being drawn.
#[derive(Debug, Clone, Default)]
pub struct PenPath {
    /// Its points so far (world units).
    pub points: Vec<(f32, f32)>,
}

/// Studio's state.
pub struct Model {
    /// The open project.
    pub ws: Workspace,
    /// The current page.
    pub page: usize,
    /// Each page's camera.
    pub cams: Vec<Cam>,
    /// The selection (frames and nodes of the current page).
    pub sel: Vec<Sel>,
    /// The tool.
    pub tool: Tool,
    /// The right panel's tab.
    pub right_tab: RightTab,
    /// The left panel's tab.
    pub left_tab: LeftTab,
    /// Panels shown (Ctrl+\ hides them).
    pub show_ui: bool,
    /// Undo and redo.
    pub history: History,
    /// Layer rows folded shut (page, document, path).
    pub collapsed: HashSet<(usize, usize, Vec<usize>)>,
    /// The popup open (a menu, a colour picker).
    pub popup: Option<Popup>,
    /// A message shown at the bottom for a moment, and how long it stays.
    pub toast: Option<(String, f32)>,
    /// Pictures for Image widgets.
    pub images: UiImages,
    /// Nodes copied (Studio's own clipboard; the system one gets JSON).
    pub copied: Vec<UiNode>,
    /// The node whose text is being typed on the canvas.
    pub canvas_text: Option<Sel>,
    /// The layer being renamed.
    pub renaming: Option<Sel>,
    /// The pen path being drawn.
    pub pen: Option<PenPath>,
    /// What the mouse is over on the canvas.
    pub hover: Option<Sel>,
    /// Requests for the shell.
    pub requests: Vec<Request>,
    /// Save changes by itself (Figma has no Save): after `AUTOSAVE_DELAY`
    /// without edits.
    pub autosave: bool,
    /// Seconds since the last edit (for autosave).
    pub idle: f32,
    /// Seconds since files were last checked for changes made elsewhere.
    pub since_reload: f32,
    /// The frame counter.
    pub frame_no: u64,
    /// The layer list's scroll (pixels).
    pub layers_scroll: f32,
    /// The right panel's scroll (pixels).
    pub design_scroll: f32,
    /// The last save failed: why.
    pub save_error: Option<String>,
    /// Actions panels asked for, run after this frame's drawing.
    pub pending: Vec<crate::menu::Action>,
    /// A tooltip to show by the mouse this frame.
    pub tip: Option<String>,
    /// The Assets tab's search.
    pub asset_query: String,
    /// How big the interface is drawn (1 = as designed), on top of the
    /// screen's own scale; the window keeps it between runs.
    pub ui_scale: f32,
}

/// Whether a node of this kind shows text (and so has a font size).
#[must_use]
pub fn has_text(kind: NodeKind) -> bool {
    matches!(kind, NodeKind::Label | NodeKind::Button | NodeKind::Toggle)
}

/// Seconds without edits before changes are saved.
pub const AUTOSAVE_DELAY: f32 = 0.6;

impl Model {
    /// Studio on the project at `root`.
    #[must_use]
    pub fn open(root: &std::path::Path) -> Self {
        let ws = Workspace::open(root);
        let cams = vec![Cam::default(); ws.pages.len()];
        let mut m = Self {
            ws,
            page: 0,
            cams,
            sel: Vec::new(),
            tool: Tool::Move,
            right_tab: RightTab::Design,
            left_tab: LeftTab::File,
            show_ui: true,
            history: History::default(),
            collapsed: HashSet::new(),
            popup: None,
            toast: None,
            images: UiImages::default(),
            copied: Vec::new(),
            canvas_text: None,
            renaming: None,
            pen: None,
            hover: None,
            requests: Vec::new(),
            autosave: true,
            idle: 0.0,
            since_reload: 0.0,
            frame_no: 0,
            layers_scroll: 0.0,
            design_scroll: 0.0,
            save_error: None,
            pending: Vec::new(),
            tip: None,
            asset_query: String::new(),
            ui_scale: 1.0,
        };
        m.cams.resize(m.ws.pages.len(), Cam::default());
        m
    }

    /// The current page's documents.
    #[must_use]
    pub fn docs(&self) -> &[Entry] {
        &self.ws.pages[self.page].docs
    }

    /// The current page's document `i`.
    #[must_use]
    pub fn entry(&self, i: usize) -> Option<&Entry> {
        self.ws.pages[self.page].docs.get(i)
    }

    /// The current page's document `i`, to change.
    pub fn entry_mut(&mut self, i: usize) -> Option<&mut Entry> {
        self.ws.pages[self.page].docs.get_mut(i)
    }

    /// The current page's camera.
    #[must_use]
    pub fn cam(&self) -> Cam {
        self.cams.get(self.page).copied().unwrap_or_default()
    }

    /// The current page's camera, to change.
    pub fn cam_mut(&mut self) -> &mut Cam {
        if self.cams.len() < self.ws.pages.len() {
            self.cams.resize(self.ws.pages.len(), Cam::default());
        }
        &mut self.cams[self.page]
    }

    /// The node selected by `s` (`None` for a frame).
    #[must_use]
    pub fn node(&self, s: &Sel) -> Option<&UiNode> {
        self.entry(s.doc)?.doc.node(&s.path)
    }

    /// Drops selected frames and layers that no longer exist (after an
    /// undo, a reload or a change made elsewhere).
    pub fn prune_selection(&mut self) {
        let docs = &self.ws.pages[self.page].docs;
        self.sel.retain(|s| {
            docs.get(s.doc)
                .is_some_and(|e| s.path.is_empty() || e.doc.node(&s.path).is_some())
        });
    }

    /// The node selected by `s`, to change.
    pub fn node_mut(&mut self, s: &Sel) -> Option<&mut UiNode> {
        self.entry_mut(s.doc)?.doc.node_mut(&s.path)
    }

    /// The selection's nodes (frames left out).
    #[must_use]
    pub fn selected_nodes(&self) -> Vec<Sel> {
        self.sel.iter().filter(|s| !s.is_frame()).cloned().collect()
    }

    /// The one thing selected, if exactly one is.
    #[must_use]
    pub fn single(&self) -> Option<&Sel> {
        (self.sel.len() == 1).then(|| &self.sel[0])
    }

    /// Every document laid out the way the game lays it out.
    #[must_use]
    pub fn laid(&self) -> Vec<Laid> {
        self.docs()
            .iter()
            .enumerate()
            .filter(|(_, e)| e.error.is_none())
            .map(|(i, e)| {
                let size = e.doc.design_size;
                let frame = uidoc::Frame { scale: 1.0, size };
                Laid {
                    doc: i,
                    origin: e.pos(),
                    size: if e.scratch { (0.0, 0.0) } else { size },
                    placed: uidoc::layout(&e.doc, &frame),
                }
            })
            .collect()
    }

    /// Whether the node at `s` sits at its own `x, y` (top level, or in a
    /// frame) rather than where a layout puts it.
    #[must_use]
    pub fn is_free(&self, s: &Sel) -> bool {
        match s.path.split_last() {
            None => true,
            Some((_, [])) => true,
            Some((_, up)) => self
                .entry(s.doc)
                .and_then(|e| e.doc.node(up))
                .is_some_and(|n| n.kind == NodeKind::Frame),
        }
    }

    /// Takes an undo step before an edit. Edits with the same `key` on
    /// consecutive frames (a dragged number) make one step.
    pub fn checkpoint(&mut self, key: &str) {
        self.idle = 0.0;
        let now = self.frame_no;
        if let Some((k, f)) = &self.history.last {
            if k == key && !key.is_empty() && (now == *f || now == *f + 1) {
                self.history.last = Some((key.to_string(), now));
                return;
            }
        }
        self.history.last = Some((key.to_string(), now));
        let snap = self.snapshot();
        self.history.undo.push(snap);
        if self.history.undo.len() > UNDO_LIMIT {
            self.history.undo.remove(0);
        }
        self.history.redo.clear();
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            page: self.page,
            docs: self
                .docs()
                .iter()
                .map(|e| (e.path.clone(), e.doc.clone(), e.scratch))
                .collect(),
            sel: self.sel.clone(),
        }
    }

    fn restore(&mut self, snap: Snapshot) {
        self.page = snap.page.min(self.ws.pages.len().saturating_sub(1));
        let page = &mut self.ws.pages[self.page];
        let old: Vec<Entry> = std::mem::take(&mut page.docs);
        page.docs = snap
            .docs
            .into_iter()
            .map(|(path, doc, scratch)| {
                let prev = old.iter().find(|e| e.path == path);
                Entry {
                    saved: prev.map_or_else(
                        || UiDoc {
                            nodes: vec![UiNode::bare(NodeKind::Space)],
                            ..UiDoc::default()
                        },
                        |e| e.saved.clone(),
                    ),
                    error: prev.and_then(|e| e.error.clone()),
                    path,
                    doc,
                    scratch,
                }
            })
            .collect();
        self.sel = snap.sel;
        self.prune_selection();
        self.history.last = None;
        self.idle = 0.0;
        self.canvas_text = None;
    }

    /// Undoes the last edit.
    pub fn undo(&mut self) {
        if let Some(snap) = self.history.undo.pop() {
            let now = self.snapshot_of(snap.page);
            self.history.redo.push(now);
            self.restore(snap);
        }
    }

    /// Redoes the last undone edit.
    pub fn redo(&mut self) {
        if let Some(snap) = self.history.redo.pop() {
            let now = self.snapshot_of(snap.page);
            self.history.undo.push(now);
            self.restore(snap);
        }
    }

    fn snapshot_of(&self, page: usize) -> Snapshot {
        let docs = self
            .ws
            .pages
            .get(page)
            .map(|p| {
                p.docs
                    .iter()
                    .map(|e| (e.path.clone(), e.doc.clone(), e.scratch))
                    .collect()
            })
            .unwrap_or_default();
        Snapshot {
            page,
            docs,
            sel: self.sel.clone(),
        }
    }

    /// Whether there's something to undo / redo.
    #[must_use]
    pub fn can_undo(&self) -> (bool, bool) {
        (!self.history.undo.is_empty(), !self.history.redo.is_empty())
    }

    /// Changes every selected node with `f` (one undo step per `key`).
    pub fn edit_nodes(&mut self, key: &str, mut f: impl FnMut(&mut UiNode)) {
        let targets = self.selected_nodes();
        if targets.is_empty() {
            return;
        }
        self.checkpoint(key);
        for s in targets {
            if let Some(n) = self.node_mut(&s) {
                f(n);
            }
        }
    }

    /// Changes the documents of the selection (each once) with `f`.
    pub fn edit_docs(&mut self, key: &str, mut f: impl FnMut(&mut UiDoc)) {
        let mut docs: Vec<usize> = self.sel.iter().map(|s| s.doc).collect();
        docs.sort_unstable();
        docs.dedup();
        docs.retain(|&d| self.entry(d).is_some_and(|e| !e.scratch));
        if docs.is_empty() {
            return;
        }
        self.checkpoint(key);
        for d in docs {
            if let Some(e) = self.entry_mut(d) {
                f(&mut e.doc);
            }
        }
    }

    /// Changes the selected texts' font size by `by` (from the theme's
    /// size for text that has none of its own). Nodes without text are
    /// left alone.
    pub fn font_size_by(&mut self, by: f32) {
        let targets: Vec<(Sel, f32)> = self
            .selected_nodes()
            .into_iter()
            .filter(|s| self.node(s).is_some_and(|n| has_text(n.kind)))
            .map(|s| {
                let theme = self
                    .entry(s.doc)
                    .map_or(20.0, |e| e.doc.theme.resolve().text_size);
                (s, theme)
            })
            .collect();
        if targets.is_empty() {
            return;
        }
        self.checkpoint("font-size-key");
        for (s, theme) in targets {
            if let Some(n) = self.node_mut(&s) {
                n.size = Some((n.size.unwrap_or(theme) + by).clamp(1.0, 1000.0));
            }
        }
    }

    /// Shows `text` at the bottom for a moment.
    pub fn say(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), 2.5));
    }

    /// Goes to page `i`.
    pub fn set_page(&mut self, i: usize) {
        if i < self.ws.pages.len() && i != self.page {
            self.page = i;
            self.sel.clear();
            self.canvas_text = None;
            self.pen = None;
            self.cam_mut();
        }
    }

    /// Advances time by `dt` seconds: autosave, picking up files changed
    /// elsewhere, and the message's fade.
    pub fn tick(&mut self, dt: f32, dragging: bool) {
        self.frame_no += 1;
        self.idle += dt;
        self.since_reload += dt;
        if let Some((_, t)) = &mut self.toast {
            *t -= dt;
            if *t <= 0.0 {
                self.toast = None;
            }
        }
        if self.autosave && !dragging && self.idle >= AUTOSAVE_DELAY && self.ws.dirty() {
            self.save();
        }
        if self.since_reload >= 1.0 {
            self.since_reload = 0.0;
            if self.ws.reload_changed() > 0 {
                self.prune_selection();
            }
        }
    }

    /// Saves every changed document.
    pub fn save(&mut self) {
        match self.ws.save() {
            Ok(_) => self.save_error = None,
            Err(e) => {
                if self.save_error.as_deref() != Some(&e) {
                    self.say(e.clone());
                }
                self.save_error = Some(e);
            }
        }
    }

    /// Asks the shell to run Oberon (next to Studio, else on the PATH)
    /// with `args`.
    pub fn run_oberon(&mut self, args: &[&str]) {
        let exe = oberon_exe();
        let mut all = vec![exe];
        all.extend(args.iter().map(|a| (*a).to_string()));
        self.requests
            .push(Request::Spawn(all, self.ws.root.clone()));
    }
}

/// Oberon's program: beside Studio's, else `oberon` on the PATH.
#[must_use]
pub fn oberon_exe() -> String {
    let name = if cfg!(windows) {
        "oberon.exe"
    } else {
        "oberon"
    };
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(name)))
        .filter(|p| p.is_file())
        .map_or_else(|| name.to_string(), |p| p.to_string_lossy().into_owned())
}
