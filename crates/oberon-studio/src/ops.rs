//! Edits to the documents: making, deleting, copying, grouping, auto
//! layout, components, order and alignment. Each is one undo step.

use oberon::uidoc::{self, NodeKind, UiComponent, UiDoc, UiNode, UiStyle};

use crate::model::{Laid, Model, Sel};

/// Where a new or moved node goes: a document and the node it goes in.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    /// The document.
    pub doc: usize,
    /// The node it goes in (empty: the screen's top level).
    pub parent: Vec<usize>,
    /// The container's top-left (world units).
    pub origin: (f32, f32),
    /// The container's size (UI units); a screen's design size.
    pub room: (f32, f32),
    /// The container lays its children out (a column, row or stack).
    pub layout: bool,
}

/// Per axis: 0 the start (left / top), 1 the middle, 2 the end.
#[must_use]
pub fn axis_modes(anchor: &str) -> (u8, u8) {
    let mode = |f: f32| {
        if f < 0.25 {
            0
        } else if f > 0.75 {
            2
        } else {
            1
        }
    };
    match uidoc::anchor_fractions(anchor) {
        Some((fx, fy)) if !anchor.is_empty() => (mode(fx), mode(fy)),
        _ => (0, 0),
    }
}

/// The anchor name for axis modes (`""` for the top-left: plain `x, y`).
#[must_use]
pub fn anchor_of(h: u8, v: u8) -> &'static str {
    match (h, v) {
        (0, 0) => "",
        (1, 0) => "top",
        (2, 0) => "top_right",
        (0, 1) => "left",
        (1, 1) => "center",
        (2, 1) => "right",
        (0, _) => "bottom_left",
        (1, _) => "bottom",
        _ => "bottom_right",
    }
}

/// Places a free node so its box's top-left is `rel` (UI units from its
/// container's top-left) at `size`, in a container of `room`: its margins
/// follow its anchor (from the right for a right anchor). An axis anchored
/// in the middle can't be moved by a margin: it's re-anchored to the start.
pub fn place(
    node: &mut UiNode,
    rel: (f32, f32),
    size: (f32, f32),
    room: (f32, f32),
    moved: (bool, bool),
) {
    let (mut h, mut v) = axis_modes(&node.anchor);
    let was_top_left = node.anchor.trim().eq_ignore_ascii_case("top_left");
    if moved.0 && h == 1 {
        h = 0;
    }
    if moved.1 && v == 1 {
        v = 0;
    }
    let name = anchor_of(h, v);
    if !(was_top_left && name.is_empty()) {
        node.anchor = name.to_string();
    }
    node.x = match h {
        0 => rel.0,
        2 => room.0 - size.0 - rel.0,
        _ => 0.0,
    }
    .round();
    node.y = match v {
        0 => rel.1,
        2 => room.1 - size.1 - rel.1,
        _ => 0.0,
    }
    .round();
}

/// Whether a node of `kind` takes a size from the file (labels and toggles
/// size themselves to their text).
#[must_use]
pub fn resizable(kind: NodeKind) -> bool {
    !matches!(kind, NodeKind::Label | NodeKind::Toggle)
}

/// The name a layer shows: its name, else its text, else its kind.
#[must_use]
pub fn layer_name(node: &UiNode) -> String {
    if !node.name.is_empty() {
        return node.name.clone();
    }
    match node.kind {
        NodeKind::Label | NodeKind::Button | NodeKind::Toggle if !node.text.trim().is_empty() => {
            node.text
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(40)
                .collect()
        }
        NodeKind::Instance if !node.component.is_empty() => node.component.clone(),
        NodeKind::Rect => "Rectangle".into(),
        NodeKind::Label => "Text".into(),
        k => k.label().to_string(),
    }
}

/// A new node of `kind` as Studio draws it: Figma's defaults (white
/// frames, grey shapes), game widgets as the game draws them.
#[must_use]
pub fn new_node(kind: NodeKind) -> UiNode {
    let mut n = UiNode::new(kind);
    n.children.clear();
    match kind {
        NodeKind::Frame => {
            n.style = Some(UiStyle {
                fill: Some([1.0, 1.0, 1.0, 1.0]),
                ..UiStyle::default()
            });
        }
        NodeKind::Rect | NodeKind::Ellipse | NodeKind::Path => {
            n.style = Some(UiStyle {
                fill: Some([0.851, 0.851, 0.851, 1.0]),
                ..UiStyle::default()
            });
        }
        NodeKind::Line => {
            n.style = Some(UiStyle {
                border: 2.0,
                border_color: Some([0.0, 0.0, 0.0, 1.0]),
                ..UiStyle::default()
            });
        }
        NodeKind::Label => {
            n.text = "Text".into();
        }
        _ => {}
    }
    n
}

/// A name for a new widget that no other node in `doc` has
/// (`"button"`, `"button-2"`…); shapes and text stay unnamed.
#[must_use]
pub fn widget_name(doc: &UiDoc, kind: NodeKind) -> String {
    let base = match kind {
        NodeKind::Button => "button",
        NodeKind::Toggle => "toggle",
        NodeKind::Slider => "slider",
        NodeKind::Progress => "progress",
        NodeKind::Image => "image",
        NodeKind::Custom => "custom",
        _ => return String::new(),
    };
    let names = doc.names();
    let mut name = base.to_string();
    let mut i = 2;
    while names.contains_key(&name) {
        name = format!("{base}-{i}");
        i += 1;
    }
    name
}

/// How light a colour is (0 to 1).
fn luma(c: [f32; 4]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

impl Model {
    /// The container under `p` (world units) a node drawn or dropped there
    /// goes into: the deepest frame, column, row or stack, else the screen,
    /// else the page's loose layers. `skip` and what's inside them don't
    /// count (what's being moved).
    #[must_use]
    pub fn target_at(&self, laid: &[Laid], p: (f32, f32), skip: &[Sel]) -> Target {
        for l in laid.iter().rev() {
            let Some(e) = self.entry(l.doc) else { continue };
            if e.scratch {
                continue;
            }
            let [fx, fy, fw, fh] = l.rect(&[]).unwrap_or_default();
            if !(p.0 >= fx && p.0 < fx + fw && p.1 >= fy && p.1 < fy + fh) {
                continue;
            }
            if skip.iter().any(|s| s.doc == l.doc && s.path.is_empty()) {
                continue;
            }
            let mut best: Option<(&uidoc::Placed, usize)> = None;
            for pl in &l.placed {
                let container = matches!(
                    pl.kind,
                    NodeKind::Frame | NodeKind::Column | NodeKind::Row | NodeKind::Stack
                );
                if !container || pl.node.is_some() {
                    continue;
                }
                if skip
                    .iter()
                    .any(|s| s.doc == l.doc && pl.path.starts_with(&s.path))
                {
                    continue;
                }
                let [x, y, w, h] = pl.rect;
                let (x, y) = (l.origin.0 + x, l.origin.1 + y);
                if p.0 >= x && p.0 < x + w && p.1 >= y && p.1 < y + h {
                    let depth = pl.path.len();
                    if best.is_none_or(|(_, d)| depth >= d) {
                        best = Some((pl, depth));
                    }
                }
            }
            return match best {
                Some((pl, _)) => Target {
                    doc: l.doc,
                    parent: pl.path.clone(),
                    origin: (l.origin.0 + pl.rect[0], l.origin.1 + pl.rect[1]),
                    room: (pl.rect[2], pl.rect[3]),
                    layout: pl.kind != NodeKind::Frame,
                },
                None => Target {
                    doc: l.doc,
                    parent: Vec::new(),
                    origin: l.origin,
                    room: e.doc.design_size,
                    layout: false,
                },
            };
        }
        Target {
            doc: self.scratch_index(),
            parent: Vec::new(),
            origin: (0.0, 0.0),
            room: (0.0, 0.0),
            layout: false,
        }
    }

    /// The page's scratch document's index.
    #[must_use]
    pub fn scratch_index(&self) -> usize {
        self.docs().iter().position(|e| e.scratch).unwrap_or(0)
    }

    /// Puts `node` into `t` with its box at `rect` (world units; `None`:
    /// where it already says) as the last child; returns where it went.
    /// No undo step (callers take one).
    pub fn put(&mut self, t: &Target, mut node: UiNode, rect: Option<[f32; 4]>) -> Option<Sel> {
        if let Some([x, y, w, h]) = rect {
            if resizable(node.kind) && w > 0.0 && h > 0.0 {
                node.width = Some(w.round().max(1.0));
                node.height = Some(h.round().max(1.0));
            }
            if !t.layout {
                node.anchor.clear();
                place(
                    &mut node,
                    (x - t.origin.0, y - t.origin.1),
                    (w, h),
                    t.room,
                    (false, false),
                );
            }
        }
        if t.layout {
            node.anchor.clear();
            node.x = 0.0;
            node.y = 0.0;
        }
        let doc = &mut self.entry_mut(t.doc)?.doc;
        let list = if t.parent.is_empty() {
            &mut doc.nodes
        } else {
            &mut doc.node_mut(&t.parent)?.children
        };
        list.push(node);
        let mut path = t.parent.clone();
        path.push(list.len() - 1);
        Some(Sel::node(t.doc, path))
    }

    /// Draws a new node of `kind` with its box at `rect` (world units)
    /// into whatever is under its top-left. A frame drawn on the empty
    /// canvas is a new screen.
    pub fn create(&mut self, kind: NodeKind, rect: [f32; 4]) -> Option<Sel> {
        let laid = self.laid();
        let t = self.target_at(&laid, (rect[0] + 1.0, rect[1] + 1.0), &[]);
        let loose = self.entry(t.doc).is_some_and(|e| e.scratch);
        self.checkpoint("");
        if kind == NodeKind::Frame && loose {
            let i = self.ws.new_screen(
                self.page,
                "Frame",
                (rect[2].round().max(1.0), rect[3].round().max(1.0)),
                Some((rect[0].round(), rect[1].round())),
            );
            let s = Sel::frame(i);
            self.sel = vec![s.clone()];
            return Some(s);
        }
        let mut node = new_node(kind);
        if let Some(e) = self.entry(t.doc) {
            node.name = widget_name(&e.doc, kind);
            // Text on a light background is black, as in Figma.
            if kind == NodeKind::Label {
                let fill = if t.parent.is_empty() {
                    None
                } else {
                    e.doc
                        .node(&t.parent)
                        .and_then(|n| n.style.as_ref())
                        .and_then(|s| s.fill)
                };
                if fill.is_some_and(|f| luma(f) > 0.6) {
                    node.color = Some([0.0, 0.0, 0.0, 1.0]);
                }
            }
        }
        let rect = if resizable(kind) {
            Some(rect)
        } else {
            Some([rect[0], rect[1], 0.0, 0.0])
        };
        let s = self.put(&t, node, rect)?;
        self.sel = vec![s.clone()];
        Some(s)
    }

    /// Deletes what's selected (frames delete their screen's file when
    /// saved; undo brings it back).
    pub fn delete_selected(&mut self) {
        if self.sel.is_empty() {
            return;
        }
        self.checkpoint("");
        let mut nodes = self.selected_nodes();
        // Deepest and last first, so earlier paths stay right.
        nodes.sort_by(|a, b| b.cmp(a));
        for s in &nodes {
            if self.sel.iter().any(|o| {
                o.doc == s.doc
                    && o.path.len() < s.path.len()
                    && s.path.starts_with(&o.path)
                    && !o.path.is_empty()
            }) {
                continue;
            }
            self.remove_node(s);
        }
        let mut frames: Vec<usize> = self
            .sel
            .iter()
            .filter(|s| s.is_frame())
            .map(|s| s.doc)
            .collect();
        frames.sort_unstable_by(|a, b| b.cmp(a));
        frames.dedup();
        for d in frames {
            let page = &mut self.ws.pages[self.page];
            if page.docs.get(d).is_some_and(|e| !e.scratch) {
                let e = page.docs.remove(d);
                self.ws.trash.push(e.path);
            }
        }
        self.sel.clear();
    }

    /// Takes the node at `s` out of its document and returns it.
    pub fn remove_node(&mut self, s: &Sel) -> Option<UiNode> {
        let (&last, up) = s.path.split_last()?;
        let doc = &mut self.entry_mut(s.doc)?.doc;
        let list = if up.is_empty() {
            &mut doc.nodes
        } else {
            &mut doc.node_mut(up)?.children
        };
        (last < list.len()).then(|| list.remove(last))
    }

    /// Copies the selected nodes (to Studio's clipboard, and as JSON to the
    /// system's).
    pub fn copy_selected(&mut self) -> Option<String> {
        let nodes: Vec<UiNode> = self
            .selected_nodes()
            .iter()
            .filter_map(|s| self.node(s).cloned())
            .collect();
        if nodes.is_empty() {
            return None;
        }
        self.copied.clone_from(&nodes);
        let doc = UiDoc {
            nodes,
            ..UiDoc::default()
        };
        Some(doc.to_json())
    }

    /// Pastes nodes (from `text`, a UI document's JSON, else Studio's own
    /// clipboard) into the selected container, or beside the selected
    /// node, or onto the canvas at `at` (world units).
    pub fn paste(&mut self, text: Option<&str>, at: Option<(f32, f32)>) {
        let nodes = text
            .and_then(|t| UiDoc::parse_as(t, uidoc::DocFormat::Json).ok())
            .map(|d| d.nodes)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| self.copied.clone());
        if nodes.is_empty() {
            return;
        }
        let laid = self.laid();
        let target = match self.single().cloned() {
            Some(s) if s.is_frame() => Some(Target {
                doc: s.doc,
                parent: Vec::new(),
                origin: self
                    .entry(s.doc)
                    .map(crate::file::Entry::pos)
                    .unwrap_or_default(),
                room: self
                    .entry(s.doc)
                    .map(|e| e.doc.design_size)
                    .unwrap_or_default(),
                layout: false,
            }),
            Some(s) => {
                let container = self.node(&s).is_some_and(|n| {
                    matches!(
                        n.kind,
                        NodeKind::Frame | NodeKind::Column | NodeKind::Row | NodeKind::Stack
                    )
                });
                let parent = if container {
                    s.clone()
                } else {
                    s.parent().unwrap_or_else(|| Sel::frame(s.doc))
                };
                laid.iter().find(|l| l.doc == parent.doc).map(|l| {
                    let r = l.rect(&parent.path).unwrap_or_default();
                    let layout = self
                        .node(&parent)
                        .is_some_and(|n| n.kind.is_layout() && n.kind != NodeKind::Frame);
                    Target {
                        doc: parent.doc,
                        parent: parent.path.clone(),
                        origin: (r[0], r[1]),
                        room: (r[2], r[3]),
                        layout,
                    }
                })
            }
            None => None,
        };
        let target = target.unwrap_or_else(|| self.target_at(&laid, at.unwrap_or_default(), &[]));
        self.checkpoint("");
        let mut new_sel = Vec::new();
        for n in nodes {
            let mut n = n;
            if target.parent.is_empty() && self.entry(target.doc).is_some_and(|e| e.scratch) {
                if let Some(p) = at {
                    n.anchor.clear();
                    n.x = p.0.round();
                    n.y = p.1.round();
                }
            }
            if let Some(s) = self.put(&target, n, None) {
                new_sel.push(s);
            }
        }
        self.sel = new_sel;
    }

    /// Duplicates the selection: nodes beside themselves (moved `by`
    /// units when free), frames as new screens right of the others (or on
    /// top of themselves when `by` is 0: Alt+drag).
    pub fn duplicate_selected(&mut self, by: f32) {
        if self.sel.is_empty() {
            return;
        }
        self.checkpoint("");
        let mut new_sel = Vec::new();
        for s in self.sel.clone() {
            if s.is_frame() {
                let Some(e) = self.entry(s.doc).cloned() else {
                    continue;
                };
                if e.scratch {
                    continue;
                }
                let i = self.ws.new_screen(
                    self.page,
                    &format!("{} copy", e.title()),
                    e.doc.design_size,
                    None,
                );
                let pos = if by == 0.0 {
                    e.pos()
                } else {
                    self.entry(i)
                        .map(crate::file::Entry::pos)
                        .unwrap_or_default()
                };
                if let Some(n) = self.entry_mut(i) {
                    n.doc = e.doc.clone();
                    crate::file::set_studio_pos(&mut n.doc, pos);
                }
                new_sel.push(Sel::frame(i));
                continue;
            }
            let free = self.is_free(&s);
            let Some(mut node) = self.node(&s).cloned() else {
                continue;
            };
            if free {
                let (h, v) = axis_modes(&node.anchor);
                node.x += if h == 2 { -by } else { by };
                node.y += if v == 2 { -by } else { by };
            }
            let Some((&last, up)) = s.path.split_last() else {
                continue;
            };
            let Some(doc) = self.entry_mut(s.doc).map(|e| &mut e.doc) else {
                continue;
            };
            let list = if up.is_empty() {
                Some(&mut doc.nodes)
            } else {
                doc.node_mut(up).map(|n| &mut n.children)
            };
            if let Some(list) = list {
                list.insert(last + 1, node);
                let mut p = up.to_vec();
                p.push(last + 1);
                new_sel.push(Sel::node(s.doc, p));
            }
        }
        self.sel = new_sel;
    }

    /// The selected nodes that share one parent and document, with that
    /// parent, sorted by index.
    fn siblings(&self) -> Option<(Sel, Vec<Sel>)> {
        let mut nodes = self.selected_nodes();
        nodes.sort();
        let first = nodes.first()?;
        let parent = first.parent()?;
        nodes
            .iter()
            .all(|s| s.parent().as_ref() == Some(&parent))
            .then_some((parent, nodes))
    }

    /// Wraps the selected siblings in a new node of `kind` (a Frame: Ctrl+G;
    /// a Column or Row: Shift+A) sized to fit them.
    pub fn wrap_selected(&mut self, kind: NodeKind) {
        let Some((parent, nodes)) = self.siblings() else {
            return;
        };
        let laid = self.laid();
        let Some(l) = laid.iter().find(|l| l.doc == parent.doc) else {
            return;
        };
        let rects: Vec<[f32; 4]> = nodes.iter().filter_map(|s| l.rect(&s.path)).collect();
        if rects.len() != nodes.len() {
            return;
        }
        let x0 = rects.iter().map(|r| r[0]).fold(f32::MAX, f32::min);
        let y0 = rects.iter().map(|r| r[1]).fold(f32::MAX, f32::min);
        let x1 = rects.iter().map(|r| r[0] + r[2]).fold(f32::MIN, f32::max);
        let y1 = rects.iter().map(|r| r[1] + r[3]).fold(f32::MIN, f32::max);
        let parent_free = self.node(&parent).is_none_or(|n| n.kind == NodeKind::Frame);
        let parent_rect = l.rect(&parent.path).unwrap_or_default();
        let room = (parent_rect[2], parent_rect[3]);
        self.checkpoint("");
        let mut taken: Vec<(UiNode, [f32; 4])> = Vec::new();
        for (s, r) in nodes.iter().zip(&rects).rev() {
            if let Some(n) = self.remove_node(s) {
                taken.push((n, *r));
            }
        }
        taken.reverse();
        let mut group = UiNode::bare(kind);
        if kind == NodeKind::Frame {
            group.width = Some((x1 - x0).round());
            group.height = Some((y1 - y0).round());
        } else {
            group.gap = 10.0;
            // Children in reading order.
            let across = kind == NodeKind::Row;
            taken.sort_by(|a, b| {
                if across {
                    a.1[0].total_cmp(&b.1[0])
                } else {
                    a.1[1].total_cmp(&b.1[1])
                }
            });
        }
        for (mut n, r) in taken {
            if kind == NodeKind::Frame {
                n.anchor.clear();
                place(
                    &mut n,
                    (r[0] - x0, r[1] - y0),
                    (r[2], r[3]),
                    (x1 - x0, y1 - y0),
                    (false, false),
                );
            } else {
                n.anchor.clear();
                n.x = 0.0;
                n.y = 0.0;
            }
            group.children.push(n);
        }
        if parent_free {
            place(
                &mut group,
                (x0 - parent_rect[0], y0 - parent_rect[1]),
                (x1 - x0, y1 - y0),
                room,
                (false, false),
            );
        }
        let at = *nodes[0].path.last().unwrap_or(&0);
        let Some(doc) = self.entry_mut(parent.doc).map(|e| &mut e.doc) else {
            return;
        };
        let list = if parent.path.is_empty() {
            Some(&mut doc.nodes)
        } else {
            doc.node_mut(&parent.path).map(|n| &mut n.children)
        };
        if let Some(list) = list {
            let at = at.min(list.len());
            list.insert(at, group);
            let mut p = parent.path.clone();
            p.push(at);
            self.sel = vec![Sel::node(parent.doc, p)];
        }
    }

    /// Ungroups the selected frame, column, row or stack: its children take
    /// its place, where they were.
    pub fn ungroup_selected(&mut self) {
        let Some(s) = self.single().cloned() else {
            return;
        };
        let Some(node) = self.node(&s).cloned() else {
            return;
        };
        if !node.kind.is_layout() || node.children.is_empty() {
            return;
        }
        let laid = self.laid();
        let Some(l) = laid.iter().find(|l| l.doc == s.doc) else {
            return;
        };
        let Some(parent) = s.parent() else { return };
        let parent_free = self.node(&parent).is_none_or(|n| n.kind == NodeKind::Frame);
        let pr = l.rect(&parent.path).unwrap_or_default();
        let kids: Vec<(UiNode, Option<[f32; 4]>)> = node
            .children
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let mut p = s.path.clone();
                p.push(i);
                (c.clone(), l.rect(&p))
            })
            .collect();
        self.checkpoint("");
        self.remove_node(&s);
        let at = *s.path.last().unwrap_or(&0);
        let Some(doc) = self.entry_mut(s.doc).map(|e| &mut e.doc) else {
            return;
        };
        let list = if parent.path.is_empty() {
            Some(&mut doc.nodes)
        } else {
            doc.node_mut(&parent.path).map(|n| &mut n.children)
        };
        let Some(list) = list else { return };
        let mut new_sel = Vec::new();
        for (k, (mut c, r)) in kids.into_iter().enumerate() {
            if let (true, Some(r)) = (parent_free, r) {
                c.anchor.clear();
                place(
                    &mut c,
                    (r[0] - pr[0], r[1] - pr[1]),
                    (r[2], r[3]),
                    (pr[2], pr[3]),
                    (false, false),
                );
            }
            list.insert(at + k, c);
            let mut p = parent.path.clone();
            p.push(at + k);
            new_sel.push(Sel::node(s.doc, p));
        }
        self.sel = new_sel;
    }

    /// Shift+A: a frame gets auto layout (becomes a column, its children
    /// in reading order), a column or row loses it (a frame, children
    /// where they were), and several nodes are wrapped in a column.
    pub fn toggle_auto_layout(&mut self) {
        if self.sel.len() > 1 {
            self.wrap_selected(NodeKind::Column);
            return;
        }
        let Some(s) = self.single().cloned() else {
            return;
        };
        let Some(node) = self.node(&s).cloned() else {
            return;
        };
        match node.kind {
            NodeKind::Frame => self.set_layout(&s, NodeKind::Column),
            NodeKind::Column | NodeKind::Row | NodeKind::Stack => {
                self.set_layout(&s, NodeKind::Frame);
            }
            _ => self.wrap_selected(NodeKind::Column),
        }
    }

    /// Changes a container's layout to `kind`: to a frame keeps every child
    /// where it is now; to a column or row orders them as they read.
    pub fn set_layout(&mut self, s: &Sel, kind: NodeKind) {
        let Some(node) = self.node(s).cloned() else {
            return;
        };
        if node.kind == kind || !node.kind.is_layout() {
            return;
        }
        let laid = self.laid();
        let Some(l) = laid.iter().find(|l| l.doc == s.doc) else {
            return;
        };
        let me = l.rect(&s.path).unwrap_or_default();
        let kids: Vec<Option<[f32; 4]>> = (0..node.children.len())
            .map(|i| {
                let mut p = s.path.clone();
                p.push(i);
                l.rect(&p)
            })
            .collect();
        self.checkpoint("");
        let Some(n) = self.node_mut(s) else { return };
        if kind == NodeKind::Frame {
            n.width = Some(me[2].round());
            n.height = Some(me[3].round());
            for (c, r) in n.children.iter_mut().zip(&kids) {
                if let Some(r) = r {
                    c.anchor.clear();
                    place(
                        c,
                        (r[0] - me[0], r[1] - me[1]),
                        (r[2], r[3]),
                        (me[2], me[3]),
                        (false, false),
                    );
                }
            }
        } else if n.kind == NodeKind::Frame {
            let across = kind == NodeKind::Row;
            let mut order: Vec<(UiNode, f32)> = n
                .children
                .drain(..)
                .zip(&kids)
                .map(|(c, r)| {
                    let key = r.map_or(0.0, |r| if across { r[0] } else { r[1] });
                    (c, key)
                })
                .collect();
            order.sort_by(|a, b| a.1.total_cmp(&b.1));
            n.children = order
                .into_iter()
                .map(|(mut c, _)| {
                    c.anchor.clear();
                    c.x = 0.0;
                    c.y = 0.0;
                    c
                })
                .collect();
            // Hug the contents (Figma's default).
            n.width = None;
            n.height = None;
            if n.padding == 0.0 {
                n.padding = 10.0;
            }
        }
        n.kind = kind;
    }

    /// Makes the selected node a component of its document and puts an
    /// instance of it in its place (Ctrl+Alt+K).
    pub fn make_component(&mut self) {
        let Some(s) = self.single().cloned().filter(|s| !s.is_frame()) else {
            return;
        };
        let Some(node) = self.node(&s).cloned() else {
            return;
        };
        if node.kind == NodeKind::Instance {
            return;
        }
        self.checkpoint("");
        let Some(doc) = self.entry_mut(s.doc).map(|e| &mut e.doc) else {
            return;
        };
        let base = if node.name.is_empty() {
            layer_name(&node)
        } else {
            let mut c = node.name.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect())
                .unwrap_or_default()
        };
        let mut name = base.clone();
        let mut i = 2;
        while doc.component(&name).is_some() {
            name = format!("{base} {i}");
            i += 1;
        }
        let mut inst = UiNode::new(NodeKind::Instance);
        inst.children.clear();
        inst.name.clone_from(&node.name);
        inst.anchor.clone_from(&node.anchor);
        inst.x = node.x;
        inst.y = node.y;
        inst.component.clone_from(&name);
        let mut root = node;
        root.anchor.clear();
        root.x = 0.0;
        root.y = 0.0;
        root.name.clear();
        doc.components.push(UiComponent { name, node: root });
        if let Some(n) = doc.node_mut(&s.path) {
            *n = inst;
        }
    }

    /// Turns the selected instance into the nodes it shows.
    pub fn detach_instance(&mut self) {
        let Some(s) = self.single().cloned() else {
            return;
        };
        let Some(e) = self.entry(s.doc) else { return };
        let Some(node) = e.doc.node(&s.path).filter(|n| n.kind == NodeKind::Instance) else {
            return;
        };
        let Some(resolved) = uidoc::resolve_instance(node, &e.doc.components) else {
            return;
        };
        self.checkpoint("");
        if let Some(n) = self.node_mut(&s) {
            *n = resolved;
        }
    }

    /// Puts an instance of component `name` (from document `from` on this
    /// page) into `t` at `at` (world units); the component is copied into
    /// the target document when it hasn't one by that name.
    pub fn place_instance(
        &mut self,
        from: usize,
        name: &str,
        t: &Target,
        at: (f32, f32),
    ) -> Option<Sel> {
        let comp = self.entry(from)?.doc.component(name)?.clone();
        self.checkpoint("");
        let doc = &mut self.entry_mut(t.doc)?.doc;
        if doc.component(name).is_none() {
            doc.components.push(comp);
        }
        let mut inst = UiNode::new(NodeKind::Instance);
        inst.children.clear();
        inst.component = name.to_string();
        let s = self.put(t, inst, Some([at.0, at.1, 0.0, 0.0]))?;
        self.sel = vec![s.clone()];
        Some(s)
    }

    /// Moves the selected nodes among their siblings: `by` -1 back, +1
    /// forward, `i32::MIN` to the back, `i32::MAX` to the front.
    pub fn restack(&mut self, by: i32) {
        let nodes = self.selected_nodes();
        if nodes.is_empty() {
            return;
        }
        self.checkpoint("");
        let mut new_sel = Vec::new();
        for s in nodes {
            let Some((&i, up)) = s.path.split_last() else {
                continue;
            };
            let Some(doc) = self.entry_mut(s.doc).map(|e| &mut e.doc) else {
                continue;
            };
            let list = if up.is_empty() {
                Some(&mut doc.nodes)
            } else {
                doc.node_mut(up).map(|n| &mut n.children)
            };
            let Some(list) = list else { continue };
            let last = list.len().saturating_sub(1);
            let to = match by {
                i32::MIN => 0,
                i32::MAX => last,
                b if b < 0 => i.saturating_sub(b.unsigned_abs() as usize),
                b => (i + b as usize).min(last),
            };
            let n = list.remove(i);
            list.insert(to, n);
            let mut p = up.to_vec();
            p.push(to);
            new_sel.push(Sel::node(s.doc, p));
        }
        self.sel = new_sel;
    }

    /// Moves the node at `from` into `to` (a container) at index `at`
    /// (clamped), keeping where it is on the canvas when `to` places freely.
    pub fn move_node(
        &mut self,
        from: &Sel,
        to: &Target,
        at: usize,
        rect: Option<[f32; 4]>,
    ) -> Option<Sel> {
        if from.doc == to.doc && to.parent.starts_with(&from.path) {
            return None; // into itself
        }
        let mut to = to.clone();
        // Taking it out shifts later siblings (and the target's path).
        if from.doc == to.doc {
            let (&i, up) = from.path.split_last()?;
            if to.parent.len() > up.len() && to.parent.starts_with(up) && to.parent[up.len()] > i {
                to.parent[up.len()] -= 1;
            }
        }
        let mut used = Vec::new();
        if let Some(n) = self.node(from) {
            n.walk(&mut |c| {
                if c.kind == NodeKind::Instance {
                    used.push(c.component.clone());
                }
            });
        }
        let comps: Vec<UiComponent> = if from.doc == to.doc {
            Vec::new()
        } else {
            let src = &self.entry(from.doc)?.doc;
            used.iter()
                .filter_map(|n| src.component(n).cloned())
                .collect()
        };
        let mut node = self.remove_node(from)?;
        if let Some([x, y, w, h]) = rect.filter(|_| !to.layout) {
            node.anchor.clear();
            place(
                &mut node,
                (x - to.origin.0, y - to.origin.1),
                (w, h),
                to.room,
                (false, false),
            );
        } else if to.layout {
            node.anchor.clear();
            node.x = 0.0;
            node.y = 0.0;
        }
        let doc = &mut self.entry_mut(to.doc)?.doc;
        for c in comps {
            if doc.component(&c.name).is_none() {
                doc.components.push(c);
            }
        }
        let list = if to.parent.is_empty() {
            &mut doc.nodes
        } else {
            &mut doc.node_mut(&to.parent)?.children
        };
        let at = at.min(list.len());
        list.insert(at, node);
        let mut p = to.parent.clone();
        p.push(at);
        Some(Sel::node(to.doc, p))
    }

    /// Moves `nodes` (siblings) into `t` at index `at`, in their order, and
    /// selects them there; `join`: part of the last undo step (the drag
    /// that moved them). False when nothing moved.
    pub fn move_many(&mut self, nodes: &[Sel], t: &Target, at: usize, join: bool) -> bool {
        let Some(parent) = nodes.first().and_then(Sel::parent) else {
            return false;
        };
        if nodes.iter().any(|s| s.parent().as_ref() != Some(&parent)) {
            return false;
        }
        if nodes
            .iter()
            .any(|s| s.doc == t.doc && t.parent.starts_with(&s.path))
        {
            return false;
        }
        let laid = self.laid();
        let rects: Vec<Option<[f32; 4]>> = nodes
            .iter()
            .map(|s| {
                laid.iter()
                    .find(|l| l.doc == s.doc)
                    .and_then(|l| l.rect(&s.path))
            })
            .collect();
        let same = t.doc == parent.doc && t.parent == parent.path;
        let mut order: Vec<usize> = (0..nodes.len()).collect();
        order.sort_by(|&a, &b| nodes[b].path.cmp(&nodes[a].path));
        if !join {
            self.checkpoint("");
        }
        let mut target = t.clone();
        let mut at = at;
        let mut last = None;
        for i in order {
            // Taking out a sibling before the slot moves the slot up.
            if same && *nodes[i].path.last().unwrap_or(&0) < at {
                at -= 1;
            }
            if let Some(s) = self.move_node(&nodes[i], &target, at, rects[i]) {
                target.parent = s.path[..s.path.len() - 1].to_vec();
                at = *s.path.last().unwrap_or(&0);
                last = Some(s);
            }
        }
        let Some(s) = last else { return false };
        let up = s.path[..s.path.len() - 1].to_vec();
        self.sel = (0..nodes.len())
            .map(|k| {
                let mut p = up.clone();
                p.push(at + k);
                Sel::node(s.doc, p)
            })
            .collect();
        true
    }

    /// Shows or hides the selected nodes (all shown if any is hidden).
    pub fn toggle_hidden(&mut self) {
        let any_hidden = self
            .selected_nodes()
            .iter()
            .any(|s| self.node(s).is_some_and(|n| !n.visible));
        self.edit_nodes("", |n| n.visible = any_hidden);
    }

    /// Locks or unlocks the selected nodes.
    pub fn toggle_locked(&mut self) {
        let any_unlocked = self
            .selected_nodes()
            .iter()
            .any(|s| self.node(s).is_some_and(|n| !crate::file::locked(n)));
        self.edit_nodes("", |n| crate::file::set_locked(n, any_unlocked));
        if any_unlocked {
            self.sel.clear();
        }
    }

    /// Selects everything beside the selection (its siblings), or every
    /// frame on the page.
    pub fn select_all(&mut self) {
        let parent = self.sel.first().and_then(Sel::parent);
        self.sel = match parent {
            Some(p) => {
                let n = if p.path.is_empty() {
                    self.entry(p.doc).map_or(0, |e| e.doc.nodes.len())
                } else {
                    self.node(&p).map_or(0, |n| n.children.len())
                };
                (0..n)
                    .map(|i| {
                        let mut q = p.path.clone();
                        q.push(i);
                        Sel::node(p.doc, q)
                    })
                    .filter(|s| self.node(s).is_some_and(|n| !crate::file::locked(n)))
                    .collect()
            }
            None => self.ws.pages[self.page]
                .screens()
                .map(|(i, _)| Sel::frame(i))
                .collect(),
        };
    }

    /// Moves the selection by `(dx, dy)` UI units (arrow keys).
    pub fn nudge(&mut self, dx: f32, dy: f32) {
        if self.sel.is_empty() {
            return;
        }
        let laid = self.laid();
        self.checkpoint("nudge");
        for s in self.sel.clone() {
            self.shift(&laid, &s, dx, dy);
        }
    }

    /// Moves one selected thing by `(dx, dy)` from where `laid` has it.
    pub fn shift(&mut self, laid: &[Laid], s: &Sel, dx: f32, dy: f32) {
        if s.is_frame() {
            if let Some(e) = self.entry_mut(s.doc) {
                let (x, y) = e.pos();
                e.set_pos((x + dx, y + dy));
            }
            return;
        }
        if !self.is_free(s) {
            return;
        }
        let Some(l) = laid.iter().find(|l| l.doc == s.doc) else {
            return;
        };
        let Some(r) = l.rect(&s.path) else { return };
        let parent = s.parent().unwrap_or_else(|| Sel::frame(s.doc));
        let pr = l.rect(&parent.path).unwrap_or_default();
        let room = if self.entry(s.doc).is_some_and(|e| e.scratch) && parent.path.is_empty() {
            (0.0, 0.0)
        } else {
            (pr[2], pr[3])
        };
        let origin = if room == (0.0, 0.0) && parent.path.is_empty() {
            (0.0, 0.0)
        } else {
            (pr[0], pr[1])
        };
        if let Some(n) = self.node_mut(s) {
            place(
                n,
                (r[0] + dx - origin.0, r[1] + dy - origin.1),
                (r[2], r[3]),
                room,
                (dx != 0.0, dy != 0.0),
            );
        }
    }

    /// Lines up the selection: `how` 0 left, 1 centre, 2 right, 3 top, 4
    /// middle, 5 bottom, 6 distribute across, 7 distribute down. One
    /// thing lines up in its parent.
    pub fn align(&mut self, how: usize) {
        let laid = self.laid();
        let boxes: Vec<(Sel, [f32; 4])> = self
            .sel
            .iter()
            .filter(|s| s.is_frame() || self.is_free(s))
            .filter_map(|s| {
                laid.iter()
                    .find(|l| l.doc == s.doc)
                    .and_then(|l| l.rect(&s.path))
                    .map(|r| (s.clone(), r))
            })
            .collect();
        if boxes.is_empty() {
            return;
        }
        let bounds = if boxes.len() == 1 {
            let s = &boxes[0].0;
            if s.is_frame() {
                return;
            }
            let p = s.parent().unwrap_or_else(|| Sel::frame(s.doc));
            match laid
                .iter()
                .find(|l| l.doc == s.doc)
                .and_then(|l| l.rect(&p.path))
            {
                Some(r) if r[2] > 0.0 => r,
                _ => return,
            }
        } else {
            let x0 = boxes.iter().map(|b| b.1[0]).fold(f32::MAX, f32::min);
            let y0 = boxes.iter().map(|b| b.1[1]).fold(f32::MAX, f32::min);
            let x1 = boxes
                .iter()
                .map(|b| b.1[0] + b.1[2])
                .fold(f32::MIN, f32::max);
            let y1 = boxes
                .iter()
                .map(|b| b.1[1] + b.1[3])
                .fold(f32::MIN, f32::max);
            [x0, y0, x1 - x0, y1 - y0]
        };
        let moves = align_moves(&boxes, bounds, how);
        if moves.is_empty() {
            return;
        }
        self.checkpoint("");
        for (s, (dx, dy)) in moves {
            self.shift(&laid, &s, dx, dy);
        }
    }

    /// Renames the screen `doc` (its file); scripts call it by its new name.
    pub fn rename_screen(&mut self, doc: usize, name: &str) {
        let Some(e) = self.entry(doc) else { return };
        if e.scratch {
            return;
        }
        let ext = if e.path.to_string_lossy().ends_with(".ui.ron") {
            "ui.ron"
        } else {
            "ui.json"
        };
        let dir = e
            .path
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default();
        let base = crate::file::slug(name);
        let file = dir.join(format!("{base}.{ext}"));
        if file == e.path {
            return;
        }
        let old = e.path.clone();
        if file.exists() || self.docs().iter().any(|o| o.path == file) {
            self.say(format!("There's already a screen called {base}"));
            return;
        }
        self.checkpoint("");
        if let Some(e) = self.entry_mut(doc) {
            e.path = file;
            // Never saved under the new name: counts as changed.
            e.saved = UiDoc {
                nodes: vec![UiNode::bare(NodeKind::Space)],
                ..UiDoc::default()
            };
        }
        self.ws.trash.push(old);
        self.say(format!(
            "Renamed: scripts now use ctx.ui.screen(\"{base}\")"
        ));
    }
}

/// How far each box moves for align operation `how` within `bounds`.
#[must_use]
pub fn align_moves(
    boxes: &[(Sel, [f32; 4])],
    bounds: [f32; 4],
    how: usize,
) -> Vec<(Sel, (f32, f32))> {
    let [bx, by, bw, bh] = bounds;
    if how >= 6 {
        let across = how == 6;
        let a = usize::from(!across);
        let mut order: Vec<&(Sel, [f32; 4])> = boxes.iter().collect();
        order.sort_by(|p, q| p.1[a].total_cmp(&q.1[a]));
        if order.len() < 3 {
            return Vec::new();
        }
        let used: f32 = order.iter().map(|b| b.1[a + 2]).sum();
        let span = if across { bw } else { bh };
        let gap = (span - used) / (order.len() - 1) as f32;
        let mut at = if across { bx } else { by };
        return order
            .into_iter()
            .map(|(p, r)| {
                let d = at - r[a];
                at += r[a + 2] + gap;
                (p.clone(), if across { (d, 0.0) } else { (0.0, d) })
            })
            .collect();
    }
    boxes
        .iter()
        .map(|(p, r)| {
            let d = match how {
                0 => (bx - r[0], 0.0),
                1 => (bx + bw / 2.0 - (r[0] + r[2] / 2.0), 0.0),
                2 => (bx + bw - (r[0] + r[2]), 0.0),
                3 => (0.0, by - r[1]),
                4 => (0.0, by + bh / 2.0 - (r[1] + r[3] / 2.0)),
                _ => (0.0, by + bh - (r[1] + r[3])),
            };
            (p.clone(), d)
        })
        .collect()
}
