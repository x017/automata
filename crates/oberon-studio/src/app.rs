//! One frame of Studio: the panels around the canvas, shortcuts, menus,
//! and the actions they run.

use oberon::canvas::Canvas;
use oberon::uidoc::NodeKind;

use crate::input::{Button, Input, Key};
use crate::menu::{self, Action, Item, Popup, PopupResult};
use crate::model::{Model, Request, Sel, Tool, ZOOM_RANGE};
use crate::theme::{self, color, size};
use crate::widgets::{Ctx, Widgets, R};

/// What the mouse is doing across frames.
#[derive(Debug, Clone)]
pub enum Drag {
    /// Panning the canvas: where the mouse and camera were.
    Pan {
        /// The mouse at the start (pixels).
        mouse: (f32, f32),
        /// The camera at the start.
        cam: (f32, f32),
    },
    /// Moving the selection.
    Move(crate::canvas::MoveDrag),
    /// Resizing one thing by a handle.
    Resize(crate::canvas::ResizeDrag),
    /// Drawing a box to select what it touches.
    Marquee {
        /// Where it started (world units).
        start: (f32, f32),
        /// The selection before (Shift adds to it).
        before: Vec<Sel>,
    },
    /// Drawing a new node.
    Create {
        /// What it makes.
        kind: NodeKind,
        /// Where it started (world units).
        start: (f32, f32),
    },
    /// Dragging a layer row to move it in the tree.
    Layer {
        /// The layers being moved.
        what: Vec<Sel>,
        /// The mouse at the start (pixels).
        from: (f32, f32),
    },
    /// Dragging a component from Assets onto the canvas.
    Asset {
        /// The document it's in.
        doc: usize,
        /// Its name.
        name: String,
    },
}

/// Studio: the model and what the window needs to draw it.
pub struct App {
    /// The documents, selection, tools and history.
    pub m: Model,
    /// The controls' state.
    pub w: Widgets,
    /// What the mouse is dragging.
    pub drag: Option<Drag>,
    /// The window's size (logical pixels).
    pub win: (f32, f32),
    /// The canvas' area this frame.
    pub view: R,
    /// Smart guides to draw this frame (world units): vertical lines at x
    /// (`true`) or horizontal at y, with their extent.
    pub guides: Vec<crate::canvas::Guide>,
    /// Where a dragged layer would go (drawn in the layer list).
    pub drop_hint: Option<crate::panels::DropHint>,
}

impl App {
    /// Studio on the project at `root`.
    #[must_use]
    pub fn open(root: &std::path::Path) -> Self {
        let mut app = Self {
            m: Model::open(root),
            w: Widgets::default(),
            drag: None,
            win: (1440.0, 900.0),
            view: R::new(0.0, 0.0, 1440.0, 900.0),
            guides: Vec::new(),
            drop_hint: None,
        };
        app.layout_rects();
        app.zoom_fit();
        app
    }

    /// Works out the canvas' area from the window and panels.
    fn layout_rects(&mut self) {
        let (w, h) = self.win;
        self.view = if self.m.show_ui {
            R::new(
                size::LEFT_W,
                0.0,
                (w - size::LEFT_W - size::RIGHT_W).max(50.0),
                h,
            )
        } else {
            R::new(0.0, 0.0, w, h)
        };
    }

    /// Draws one frame into `canvas` and reacts to `input`; `dt` is the
    /// time since the last frame in seconds.
    pub fn frame(&mut self, canvas: &mut Canvas, input: &Input, dt: f32) {
        self.win = canvas.logical_size();
        self.layout_rects();
        self.w.begin_frame();
        self.m.prune_selection();
        canvas.clear(theme::canvas_bg());
        let popup_open = self.m.popup.is_some();
        if popup_open {
            // The popup owns the mouse: a click outside only closes it.
            self.w.blocked = true;
        }
        if !self.w.typing() && self.m.canvas_text.is_none() && !popup_open {
            self.shortcuts(input);
        }
        {
            let mut cx = Ctx {
                canvas,
                input,
                w: &mut self.w,
            };
            crate::canvas::run(
                &mut self.m,
                &mut cx,
                &mut self.drag,
                self.view,
                &mut self.guides,
            );
            if self.m.show_ui {
                crate::toolbar::run(&mut self.m, &mut cx, self.view);
                let left = R::new(0.0, 0.0, size::LEFT_W, self.win.1);
                let right = R::new(self.win.0 - size::RIGHT_W, 0.0, size::RIGHT_W, self.win.1);
                crate::panels::left(
                    &mut self.m,
                    &mut cx,
                    left,
                    &mut self.drag,
                    &mut self.drop_hint,
                );
                crate::inspector::right(&mut self.m, &mut cx, right);
            } else {
                crate::toolbar::run(&mut self.m, &mut cx, self.view);
            }
            crate::canvas::finish_drags(
                &mut self.m,
                &mut cx,
                &mut self.drag,
                self.view,
                &mut self.drop_hint,
            );
            toast(&mut self.m, &mut cx, self.view);
        }
        // The popup last, on top.
        if let Some(mut popup) = self.m.popup.take() {
            self.w.blocked = false;
            let mut cx = Ctx {
                canvas,
                input,
                w: &mut self.w,
            };
            match menu::run(&mut cx, &mut popup, self.win) {
                PopupResult::Open => self.m.popup = Some(popup),
                PopupResult::Closed => {}
                PopupResult::Picked(a) => self.act(a),
                PopupResult::Color(key, c) => {
                    crate::inspector::set_color(&mut self.m, &key, c);
                    self.m.popup = Some(popup);
                }
            }
        }
        for a in std::mem::take(&mut self.m.pending) {
            self.act(a);
        }
        if let Some(tip) = self.m.tip.take() {
            let mut cx = Ctx {
                canvas,
                input,
                w: &mut self.w,
            };
            let w = cx.measure(size::SMALL, &tip) + 14.0;
            let (x, y) = (
                input.mouse.0.min(self.win.0 - w - 4.0),
                input.mouse.1 + 22.0,
            );
            cx.canvas.fill_rounded(x, y, w, 22.0, 5.0, color::raised());
            cx.canvas
                .stroke_rounded(x, y, w, 22.0, 5.0, color::border(), 1.0);
            cx.text(x + 7.0, y + 11.0, size::SMALL, &tip, color::text());
        }
        let dragging = self.drag.is_some() || input.down(Button::Left);
        self.m.tick(dt, dragging);
    }

    /// Keyboard shortcuts (Figma's).
    #[allow(clippy::too_many_lines)]
    fn shortcuts(&mut self, input: &Input) {
        let mods = input.mods;
        let (ctrl, shift, alt) = (mods.ctrl, mods.shift, mods.alt);
        let keys = input.keys.clone();
        for key in keys {
            let action = match key {
                Key::Char('z') if ctrl && shift => Some(Action::Redo),
                Key::Char('z') if ctrl => Some(Action::Undo),
                Key::Char('y') if ctrl => Some(Action::Redo),
                Key::Char('c') if ctrl => Some(Action::Copy),
                Key::Char('x') if ctrl => Some(Action::Cut),
                Key::Char('v') if ctrl => Some(Action::Paste),
                Key::Char('d') if ctrl => Some(Action::Duplicate),
                Key::Char('a') if ctrl => Some(Action::SelectAll),
                Key::Char('s') if ctrl => Some(Action::Save),
                Key::Char('g') if ctrl && shift => Some(Action::Ungroup),
                Key::Char('g') if ctrl => Some(Action::Group),
                Key::Char('k') if ctrl && alt => Some(Action::MakeComponent),
                Key::Char('b') if ctrl && alt => Some(Action::Detach),
                Key::Char('h') if ctrl && shift => Some(Action::ToggleHidden),
                Key::Char('l') if ctrl && shift => Some(Action::ToggleLocked),
                Key::Char('r') if ctrl => Some(Action::Rename),
                Key::Char(']') if ctrl && shift => Some(Action::Restack(i32::MAX)),
                Key::Char('[') if ctrl && shift => Some(Action::Restack(i32::MIN)),
                Key::Char(']') if ctrl => Some(Action::Restack(1)),
                Key::Char('[') if ctrl => Some(Action::Restack(-1)),
                Key::Char('\\') if ctrl => Some(Action::ToggleUi),
                Key::Char('=' | '+') if ctrl && alt => Some(Action::InterfaceSize(1)),
                Key::Char('-') if ctrl && alt => Some(Action::InterfaceSize(-1)),
                Key::Char('0') if ctrl && alt => Some(Action::InterfaceSize(0)),
                Key::Char('.') if ctrl && shift => Some(Action::FontSizeBy(1)),
                Key::Char(',') if ctrl && shift => Some(Action::FontSizeBy(-1)),
                Key::Char('=' | '+') if ctrl => Some(Action::ZoomBy(1)),
                Key::Char('-') if ctrl => Some(Action::ZoomBy(-1)),
                Key::Char('0') if ctrl => Some(Action::Zoom100),
                Key::Char('q') if ctrl => Some(Action::Quit),
                Key::Char('1') if shift => Some(Action::ZoomFit),
                Key::Char('2') if shift => Some(Action::ZoomSelection),
                Key::Char('0') if shift => Some(Action::Zoom100),
                Key::Char('a') if shift && !ctrl => Some(Action::AutoLayout),
                Key::Char('a') if alt => Some(Action::Align(0)),
                Key::Char('h') if alt => Some(Action::Align(1)),
                Key::Char('d') if alt => Some(Action::Align(2)),
                Key::Char('w') if alt => Some(Action::Align(3)),
                Key::Char('v') if alt => Some(Action::Align(4)),
                Key::Char('s') if alt => Some(Action::Align(5)),
                Key::Char('v') if !ctrl => Some(Action::Tool(Tool::Move)),
                Key::Char('h') if !ctrl => Some(Action::Tool(Tool::Hand)),
                Key::Char('f' | 'a') if !ctrl => Some(Action::Tool(Tool::Frame)),
                Key::Char('r') if !ctrl => Some(Action::Tool(Tool::Rect)),
                Key::Char('o') if !ctrl => Some(Action::Tool(Tool::Ellipse)),
                Key::Char('l') if !ctrl => Some(Action::Tool(Tool::Line)),
                Key::Char('p') if !ctrl => Some(Action::Tool(Tool::Pen)),
                Key::Char('t') if !ctrl => Some(Action::Tool(Tool::Text)),
                Key::Char('b') if !ctrl => Some(Action::Tool(Tool::Widget(NodeKind::Button))),
                Key::F2 => Some(Action::Rename),
                Key::Delete | Key::Backspace => Some(Action::Delete),
                _ => None,
            };
            if let Some(a) = action {
                self.act(a);
                continue;
            }
            match key {
                Key::Escape => self.escape(),
                Key::Enter if self.m.pen.is_some() => crate::canvas::finish_pen(&mut self.m),
                Key::Enter if shift => self.select_parent(),
                Key::Enter => self.select_children(),
                Key::Tab => self.select_sibling(if shift { -1 } else { 1 }),
                Key::Left | Key::Right | Key::Up | Key::Down => {
                    let d = if shift { 10.0 } else { 1.0 };
                    let (dx, dy) = match key {
                        Key::Left => (-d, 0.0),
                        Key::Right => (d, 0.0),
                        Key::Up => (0.0, -d),
                        _ => (0.0, d),
                    };
                    self.m.nudge(dx, dy);
                }
                _ => {}
            }
        }
    }

    /// Escape: stop drawing, else go up from the selection, else clear it.
    fn escape(&mut self) {
        if self.m.pen.is_some() {
            crate::canvas::finish_pen(&mut self.m);
        } else if self.m.tool != Tool::Move {
            self.m.tool = Tool::Move;
        } else if self.m.sel.iter().any(|s| s.path.len() > 1) {
            self.select_parent();
        } else {
            self.m.sel.clear();
        }
    }

    fn select_parent(&mut self) {
        let mut out: Vec<Sel> = self
            .m
            .sel
            .iter()
            .filter_map(|s| {
                s.parent()
                    .or_else(|| (!s.is_frame()).then(|| Sel::frame(s.doc)))
            })
            .filter(|s| !(s.is_frame() && self.m.entry(s.doc).is_some_and(|e| e.scratch)))
            .collect();
        out.sort();
        out.dedup();
        self.m.sel = out;
    }

    fn select_children(&mut self) {
        let mut out = Vec::new();
        for s in &self.m.sel {
            let n = if s.is_frame() {
                self.m.entry(s.doc).map_or(0, |e| e.doc.nodes.len())
            } else {
                self.m.node(s).map_or(0, |n| n.children.len())
            };
            for i in 0..n {
                let mut p = s.path.clone();
                p.push(i);
                out.push(Sel::node(s.doc, p));
            }
        }
        if !out.is_empty() {
            self.m.sel = out;
        }
    }

    fn select_sibling(&mut self, by: i32) {
        let Some(s) = self.m.single().cloned() else {
            return;
        };
        if s.is_frame() {
            let screens: Vec<usize> = self.m.ws.pages[self.m.page]
                .screens()
                .map(|(i, _)| i)
                .collect();
            if let Some(at) = screens.iter().position(|&i| i == s.doc) {
                let n = screens.len() as i32;
                self.m.sel = vec![Sel::frame(screens[(at as i32 + by).rem_euclid(n) as usize])];
            }
            return;
        }
        let Some(p) = s.parent() else { return };
        let n = if p.path.is_empty() {
            self.m.entry(p.doc).map_or(0, |e| e.doc.nodes.len())
        } else {
            self.m.node(&p).map_or(0, |n| n.children.len())
        } as i32;
        if n == 0 {
            return;
        }
        let i = *s.path.last().unwrap_or(&0) as i32;
        let mut q = p.path;
        q.push((i + by).rem_euclid(n) as usize);
        self.m.sel = vec![Sel::node(s.doc, q)];
    }

    /// Runs a menu entry or shortcut.
    #[allow(clippy::too_many_lines)]
    pub fn act(&mut self, a: Action) {
        let m = &mut self.m;
        match a {
            Action::Undo => m.undo(),
            Action::Redo => m.redo(),
            Action::Copy => {
                if let Some(json) = m.copy_selected() {
                    self.w.clipboard.set(&json);
                }
            }
            Action::Cut => {
                if let Some(json) = m.copy_selected() {
                    self.w.clipboard.set(&json);
                    m.delete_selected();
                }
            }
            Action::Paste => {
                let text = self.w.clipboard.get();
                let at = crate::canvas::view_center(m, self.view);
                m.paste(Some(&text), Some(at));
            }
            Action::Duplicate => m.duplicate_selected(20.0),
            Action::Delete => m.delete_selected(),
            Action::SelectAll => m.select_all(),
            Action::Group => m.wrap_selected(NodeKind::Frame),
            Action::Ungroup => m.ungroup_selected(),
            Action::AutoLayout => m.toggle_auto_layout(),
            Action::MakeComponent => m.make_component(),
            Action::Detach => m.detach_instance(),
            Action::GoToComponent => {
                m.left_tab = crate::model::LeftTab::Assets;
            }
            Action::Restack(by) => m.restack(by),
            Action::ToggleHidden => m.toggle_hidden(),
            Action::ToggleLocked => m.toggle_locked(),
            Action::Rename => {
                if let Some(s) = m.single().cloned() {
                    let name = if s.is_frame() {
                        m.entry(s.doc)
                            .map(crate::file::Entry::title)
                            .unwrap_or_default()
                    } else {
                        m.node(&s).map(crate::ops::layer_name).unwrap_or_default()
                    };
                    m.renaming = Some(s);
                    self.w.start_edit(crate::panels::RENAME_ID, &name);
                }
            }
            Action::Align(how) => m.align(how),
            Action::ZoomFit => self.zoom_fit(),
            Action::ZoomSelection => self.zoom_selection(),
            Action::Zoom100 => self.zoom_to(1.0),
            Action::ZoomBy(d) => {
                let z = m.cam().zoom;
                self.zoom_to(if d > 0 { z * 2.0 } else { z / 2.0 });
            }
            Action::ToggleUi => m.show_ui = !m.show_ui,
            Action::InterfaceSize(step) => {
                m.ui_scale = crate::prefs::step_size(m.ui_scale, step);
                m.say(format!("Interface size {}%", (m.ui_scale * 100.0).round()));
            }
            Action::FontSizeBy(by) => m.font_size_by(by as f32),
            Action::NewScreen => {
                m.checkpoint("");
                let page = m.page;
                let i = m.ws.new_screen(page, "Screen", (1280.0, 720.0), None);
                m.sel = vec![Sel::frame(i)];
                self.zoom_selection();
            }
            Action::NewPage => {
                let n = self.m.ws.pages.len();
                let i = self.m.ws.new_page(&format!("Page {n}"));
                self.m
                    .cams
                    .resize(self.m.ws.pages.len(), crate::model::Cam::default());
                self.m.set_page(i);
            }
            Action::Page(i) => {
                m.set_page(i);
            }
            Action::ToggleAutosave => {
                m.autosave = !m.autosave;
                let on = m.autosave;
                m.say(if on {
                    "Changes save by themselves"
                } else {
                    "Autosave off: Ctrl+S saves"
                });
            }
            Action::Save => {
                m.save();
                if m.save_error.is_none() {
                    m.say("Saved");
                }
            }
            Action::OpenInOberon => {
                m.save();
                let root = m.ws.root.to_string_lossy().into_owned();
                m.run_oberon(&["open", &root]);
                m.say("Opening the project in Oberon: press Play there; edits here show in the running game");
            }
            Action::PlayGame => {
                m.save();
                // `oberon run` plays the project of the folder it runs in.
                m.run_oberon(&["run"]);
                m.say("Starting the game: screens you edit here reload in it within a second");
            }
            Action::OpenInUiEditor => {
                m.save();
                let file = m
                    .single()
                    .and_then(|s| m.entry(s.doc))
                    .filter(|e| !e.scratch)
                    .map(|e| e.path.to_string_lossy().into_owned());
                let root = m.ws.root.to_string_lossy().into_owned();
                m.run_oberon(&["open", &file.unwrap_or(root)]);
            }
            Action::Tool(t) => {
                m.tool = t;
                m.pen = None;
            }
            Action::Choose(key, value) => crate::inspector::choose(m, &key, &value),
            Action::Quit => {
                m.save();
                m.requests.push(Request::Quit);
            }
        }
    }

    /// Zooms to `z` about the canvas' middle.
    pub fn zoom_to(&mut self, z: f32) {
        let v = self.view;
        let c = self.m.cam();
        let mid = (c.x + v.w / 2.0 / c.zoom, c.y + v.h / 2.0 / c.zoom);
        let z = z.clamp(ZOOM_RANGE.0, ZOOM_RANGE.1);
        let cam = self.m.cam_mut();
        cam.zoom = z;
        cam.x = mid.0 - v.w / 2.0 / z;
        cam.y = mid.1 - v.h / 2.0 / z;
    }

    /// Shows the box `b` (world units) whole in the canvas.
    pub fn show_box(&mut self, b: [f32; 4], max_zoom: f32) {
        let v = self.view;
        let pad = 60.0;
        let z = ((v.w - pad * 2.0) / b[2].max(1.0))
            .min((v.h - pad * 2.0 - size::TOOLBAR_H) / b[3].max(1.0))
            .clamp(ZOOM_RANGE.0, max_zoom);
        let cam = self.m.cam_mut();
        cam.zoom = z;
        cam.x = b[0] + b[2] / 2.0 - v.w / 2.0 / z;
        cam.y = b[1] + b[3] / 2.0 - (v.h - size::TOOLBAR_H) / 2.0 / z;
    }

    /// Shift+1: everything on the page.
    pub fn zoom_fit(&mut self) {
        let laid = self.m.laid();
        let boxes: Vec<[f32; 4]> = laid.iter().flat_map(crate::canvas::content_boxes).collect();
        match union(&boxes) {
            Some(b) => self.show_box(b, 1.0),
            None => {
                let cam = self.m.cam_mut();
                *cam = crate::model::Cam::default();
            }
        }
    }

    /// Shift+2: the selection.
    pub fn zoom_selection(&mut self) {
        let laid = self.m.laid();
        let boxes: Vec<[f32; 4]> = self
            .m
            .sel
            .iter()
            .filter_map(|s| {
                laid.iter()
                    .find(|l| l.doc == s.doc)
                    .and_then(|l| l.rect(&s.path))
            })
            .collect();
        if let Some(b) = union(&boxes) {
            self.show_box(b, 4.0);
        } else {
            self.zoom_fit();
        }
    }

    /// The main menu (the logo button).
    #[must_use]
    pub fn main_menu(m: &Model) -> Vec<Item> {
        let (u, r) = m.can_undo();
        let any = !m.sel.is_empty();
        let mut items = vec![
            Item::cmd("New screen", "", Action::NewScreen),
            Item::cmd("New page", "", Action::NewPage),
            Item::Sep,
            Item::cmd("Save now", "Ctrl+S", Action::Save),
            Item::cmd("Save changes by themselves", "", Action::ToggleAutosave).ticked(m.autosave),
            Item::Sep,
            Item::cmd("Undo", "Ctrl+Z", Action::Undo).when(u),
            Item::cmd("Redo", "Ctrl+Shift+Z", Action::Redo).when(r),
            Item::cmd("Copy", "Ctrl+C", Action::Copy).when(any),
            Item::cmd("Paste", "Ctrl+V", Action::Paste),
            Item::cmd("Select all", "Ctrl+A", Action::SelectAll),
            Item::Sep,
            Item::cmd("Zoom to fit", "Shift+1", Action::ZoomFit),
            Item::cmd("Zoom to selection", "Shift+2", Action::ZoomSelection).when(any),
            Item::cmd("Zoom to 100%", "Shift+0", Action::Zoom100),
            Item::cmd("Show panels", "Ctrl+\\", Action::ToggleUi).ticked(m.show_ui),
            Item::cmd("Bigger interface", "Ctrl+Alt+=", Action::InterfaceSize(1)),
            Item::cmd("Smaller interface", "Ctrl+Alt+-", Action::InterfaceSize(-1)),
            Item::cmd(
                &format!("Interface at 100% (now {}%)", (m.ui_scale * 100.0).round()),
                "Ctrl+Alt+0",
                Action::InterfaceSize(0),
            )
            .when((m.ui_scale - 1.0).abs() > 1e-3),
            Item::Sep,
            Item::cmd("Open project in Oberon", "", Action::OpenInOberon),
            Item::cmd(
                "Open screen in Oberon's UI editor",
                "",
                Action::OpenInUiEditor,
            )
            .when(m.single().is_some()),
            Item::Sep,
        ];
        items.push(Item::cmd("Quit", "Ctrl+Q", Action::Quit));
        items
    }

    /// The right-click menu for the selection.
    #[must_use]
    pub fn context_menu(m: &Model) -> Vec<Item> {
        let any = !m.sel.is_empty();
        let nodes = !m.selected_nodes().is_empty();
        let single = m.single().cloned();
        let one_node = single.as_ref().is_some_and(|s| !s.is_frame());
        let kind = single.as_ref().and_then(|s| m.node(s)).map(|n| n.kind);
        let container = kind.is_some_and(NodeKind::is_layout);
        let instance = kind == Some(NodeKind::Instance);
        let mut items = vec![
            Item::cmd("Copy", "Ctrl+C", Action::Copy).when(nodes),
            Item::cmd("Cut", "Ctrl+X", Action::Cut).when(nodes),
            Item::cmd("Paste here", "Ctrl+V", Action::Paste),
            Item::cmd("Duplicate", "Ctrl+D", Action::Duplicate).when(any),
            Item::cmd("Delete", "Del", Action::Delete).when(any),
            Item::Sep,
            Item::cmd("Bring to front", "Ctrl+Shift+]", Action::Restack(i32::MAX)).when(nodes),
            Item::cmd("Bring forward", "Ctrl+]", Action::Restack(1)).when(nodes),
            Item::cmd("Send backward", "Ctrl+[", Action::Restack(-1)).when(nodes),
            Item::cmd("Send to back", "Ctrl+Shift+[", Action::Restack(i32::MIN)).when(nodes),
            Item::Sep,
            Item::cmd("Group selection", "Ctrl+G", Action::Group).when(nodes),
            Item::cmd("Ungroup", "Ctrl+Shift+G", Action::Ungroup).when(container),
            Item::cmd(
                if container && kind != Some(NodeKind::Frame) {
                    "Remove auto layout"
                } else {
                    "Add auto layout"
                },
                "Shift+A",
                Action::AutoLayout,
            )
            .when(nodes),
            Item::Sep,
        ];
        if instance {
            items.push(Item::cmd("Go to main component", "", Action::GoToComponent));
            items.push(Item::cmd("Detach instance", "Ctrl+Alt+B", Action::Detach));
        } else {
            items.push(
                Item::cmd("Create component", "Ctrl+Alt+K", Action::MakeComponent).when(one_node),
            );
        }
        items.extend([
            Item::Sep,
            Item::cmd("Show/Hide", "Ctrl+Shift+H", Action::ToggleHidden).when(nodes),
            Item::cmd("Lock/Unlock", "Ctrl+Shift+L", Action::ToggleLocked).when(nodes),
            Item::cmd("Rename", "Ctrl+R", Action::Rename).when(single.is_some()),
        ]);
        if single.as_ref().is_some_and(Sel::is_frame) {
            items.push(Item::Sep);
            items.push(Item::cmd(
                "Open in Oberon's UI editor",
                "",
                Action::OpenInUiEditor,
            ));
        }
        items
    }

    /// Opens `items` as a menu at the mouse.
    pub fn open_menu(m: &mut Model, at: (f32, f32), items: Vec<Item>) {
        m.popup = Some(Popup::menu(at, items));
    }
}

/// The box around `boxes`.
#[must_use]
pub fn union(boxes: &[[f32; 4]]) -> Option<[f32; 4]> {
    if boxes.is_empty() {
        return None;
    }
    let x0 = boxes.iter().map(|b| b[0]).fold(f32::MAX, f32::min);
    let y0 = boxes.iter().map(|b| b[1]).fold(f32::MAX, f32::min);
    let x1 = boxes.iter().map(|b| b[0] + b[2]).fold(f32::MIN, f32::max);
    let y1 = boxes.iter().map(|b| b[1] + b[3]).fold(f32::MIN, f32::max);
    Some([x0, y0, x1 - x0, y1 - y0])
}

/// The message at the bottom of the canvas.
fn toast(m: &mut Model, cx: &mut Ctx<'_>, view: R) {
    let Some((text, t)) = m.toast.clone() else {
        return;
    };
    let a = (t.min(0.4) / 0.4 * 255.0) as u8;
    let w = cx.measure(size::TEXT, &text) + 28.0;
    let r = R::new(
        view.x + (view.w - w) / 2.0,
        view.bottom() - size::TOOLBAR_H - 64.0,
        w,
        32.0,
    );
    cx.canvas.fill_rounded(
        r.x,
        r.y,
        r.w,
        r.h,
        8.0,
        crate::widgets::alpha(color::raised(), a),
    );
    cx.canvas.stroke_rounded(
        r.x,
        r.y,
        r.w,
        r.h,
        8.0,
        crate::widgets::alpha(color::border(), a),
        1.0,
    );
    cx.text(
        r.x + 14.0,
        r.y + 16.0,
        size::TEXT,
        &text,
        crate::widgets::alpha(color::text(), a),
    );
}
