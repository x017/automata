//! The Shader Graph editor: a `.shader.ron` file opens in a tab with a
//! node canvas (`shader_graph_canvas`), a live preview of the finished
//! look on a sphere, cube, plane or the selected object, the selection's
//! settings, and the generated code (`shader_graph_panels`).
//!
//! Like the other document editors, the tab's text stays the truth: every
//! edit rewrites it (one undo step), Edit as Text shows it, and unsaved
//! edits show on every object using the graph straight away.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use automata_assets::shader_graph::{
    self, inputs, op_named, outputs, CompiledGraph, GraphKind, GraphNode, GraphProblem, Input,
    PortDefault, PortType, ShaderGraph, OPS,
};
use automata_assets::shader_graph_edit::{snap, Socket};
use automata_assets::shader_graph_preview::{self, PreviewSettings, Previews};
use automata_core::scene_file::MeshVisualData;

use super::{LogLevel, Ui};
use crate::code::{Key, Mods};

/// What the live preview shows the material on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewShape {
    /// A sphere.
    #[default]
    Sphere,
    /// A tilted cube.
    Cube,
    /// A flat square.
    Plane,
    /// The selected object's mesh.
    Selected,
}

impl PreviewShape {
    /// Every shape, in toolbar order.
    pub const ALL: [Self; 4] = [Self::Sphere, Self::Cube, Self::Plane, Self::Selected];

    /// The toolbar label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Sphere => "Sphere",
            Self::Cube => "Cube",
            Self::Plane => "Plane",
            Self::Selected => "Selected",
        }
    }
}

/// What's selected on the canvas.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum ShaderSel {
    /// Nothing: the panel shows the graph's params and outputs.
    #[default]
    None,
    /// Some nodes, by id (the panel shows the first).
    Nodes(Vec<String>),
    /// The outputs' node.
    Output,
    /// A group.
    Group(usize),
    /// A comment.
    Comment(usize),
}

/// Something drawn on the canvas.
#[derive(Debug, Clone, PartialEq)]
pub enum GraphItem {
    /// A node, by id.
    Node(String),
    /// The outputs' node.
    Output,
    /// A group's title bar.
    Group(usize),
    /// A comment.
    Comment(usize),
}

/// A drag in progress on the canvas.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum GraphDrag {
    /// Nodes (and maybe the outputs' node and comments) moving together:
    /// where the drag started (world) and how far it's gone. Written on
    /// release.
    Move {
        nodes: Vec<String>,
        output: bool,
        comments: Vec<usize>,
        grab: [f32; 2],
        delta: [f32; 2],
        moved: bool,
    },
    /// The view panning.
    Pan { last: (f32, f32) },
    /// A link being drawn from node `from`'s result; `detached` is the
    /// input it was picked up from (unlinked unless dropped back).
    Wire {
        from: String,
        detached: Option<Socket>,
    },
    /// A selection box from this screen point.
    Box { start: (f32, f32) },
}

/// A text field of the Shader Graph editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShaderProp {
    /// The selected node's id.
    Id,
    /// The selected param's name.
    Name,
    /// Part of the selected `number` or `param` node's value.
    Value(u8),
    /// Part (second) of the number in the selected node's input (first).
    Port(u8, u8),
    /// Part (second) of the number in output (first).
    Output(u8, u8),
    /// The selected group's title.
    GroupTitle,
    /// The selected comment's text.
    CommentText,
}

/// A Shader Graph editor command (from its menus and buttons).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShaderAction {
    /// Open the list of a category's operations ([`CATEGORIES`]) at a
    /// screen point.
    AddMenu {
        /// The category.
        category: u8,
        /// Where, across (screen).
        x: f32,
        /// Where, down (screen).
        y: f32,
    },
    /// Add a node running operation `op` (index in [`OPS`]) at a canvas
    /// point (world units).
    AddNode {
        /// The operation.
        op: usize,
        /// Where, across.
        x: f32,
        /// Where, down.
        y: f32,
    },
    /// Add an `input` node reading scene input `input` (index in
    /// [`inputs`]) at a canvas point.
    AddInput {
        /// The scene input.
        input: usize,
        /// Where, across.
        x: f32,
        /// Where, down.
        y: f32,
    },
    /// Add a comment at a canvas point.
    AddComment {
        /// Where, across.
        x: f32,
        /// Where, down.
        y: f32,
    },
    /// Remove what's selected.
    DeleteSelection,
    /// Copy the selected nodes.
    DuplicateSelection,
    /// Put the selected nodes in a group.
    GroupSelection,
    /// Dissolve a group (its nodes stay).
    Ungroup(usize),
    /// Unlink input `port` (index in its operation's ports) of the
    /// selected node.
    Disconnect(usize),
    /// Unlink output `i` (index in [`outputs`]).
    DisconnectOutput(usize),
    /// Feed output `output` from the selected node.
    LinkToOutput(usize),
    /// Change the selected node's operation (index in [`OPS`]).
    SetOp(usize),
    /// Make the selected `input` node read scene input `i`.
    SetInput(usize),
    /// How many numbers the selected node's value (`None`) or a port's
    /// number holds.
    SetWidth(Option<usize>, u8),
    /// Lay the nodes out in columns (one undo step) and fit them in view.
    Tidy,
    /// Fit everything in view.
    FrameAll,
    /// Show or hide the generated code.
    ToggleCode,
    /// Show or hide the pictures on the nodes.
    TogglePictures,
    /// Pick what the preview shows the material on.
    Shape(PreviewShape),
    /// Write the generated code to a `.wgsl` file and switch the
    /// materials using the graph to it.
    ConvertToWgsl,
    /// Show the graph as text.
    EditAsText,
}

/// The operation categories of the Add menu.
pub const CATEGORIES: [(&str, &[&str]); 5] = [
    (
        "Values",
        &["number", "param", "time", "uv", "combine", "input"],
    ),
    (
        "Arithmetic",
        &[
            "add",
            "subtract",
            "multiply",
            "divide",
            "power",
            "min",
            "max",
            "modulo",
            "abs",
            "negate",
            "one_minus",
        ],
    ),
    (
        "Shaping",
        &[
            "floor",
            "ceil",
            "fract",
            "sqrt",
            "sin",
            "cos",
            "saturate",
            "clamp",
            "step",
            "smoothstep",
            "mix",
            "remap",
        ],
    ),
    (
        "Vectors",
        &[
            "length",
            "distance",
            "dot",
            "cross",
            "normalize",
            "luminance",
        ],
    ),
    (
        "Patterns and Textures",
        &["texture", "noise", "fresnel", "random", "panner"],
    ),
];

/// The category an operation is in (for its colour), by index.
#[must_use]
pub fn category_of(op: &str) -> usize {
    CATEGORIES
        .iter()
        .position(|(_, ops)| ops.contains(&op))
        .unwrap_or(1)
}

/// An operation's name as the editor shows it: `one_minus` → "One Minus".
#[must_use]
pub fn op_label(name: &str) -> String {
    name.split('_')
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect::<String>())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Node width on the canvas (world units).
pub(super) const NODE_W: f32 = 180.0;
/// A node's title bar.
pub(super) const HEADER_H: f32 = 26.0;
/// One input row.
pub(super) const PORT_H: f32 = 20.0;
/// The picture on a node.
pub(super) const PICTURE: f32 = 96.0;
/// The picture's size in pixels (scaled to fit when drawn).
pub(super) const PICTURE_PX: u32 = 96;

/// How tall node `n` is drawn (world units).
#[must_use]
pub(super) fn node_height(n: &GraphNode, pictures: bool) -> f32 {
    let rows = op_named(&n.op).map_or(1, |op| op.ports.len().max(1));
    #[allow(clippy::cast_precision_loss)]
    let body = HEADER_H + rows as f32 * PORT_H + 6.0;
    if pictures {
        body + PICTURE + 8.0
    } else {
        body
    }
}

/// How tall the outputs' node is drawn.
#[must_use]
pub(super) fn output_height(kind: GraphKind) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    let rows = outputs(kind).len() as f32;
    HEADER_H + rows * PORT_H + 6.0
}

/// The box around everything (world units), for framing.
#[must_use]
pub(super) fn graph_bounds(g: &ShaderGraph, pictures: bool) -> ([f32; 2], [f32; 2]) {
    let mut lo = [f32::MAX; 2];
    let mut hi = [f32::MIN; 2];
    let mut grow = |at: [f32; 2], w: f32, h: f32| {
        lo = [lo[0].min(at[0]), lo[1].min(at[1])];
        hi = [hi[0].max(at[0] + w), hi[1].max(at[1] + h)];
    };
    for n in &g.nodes {
        grow(n.at, NODE_W, node_height(n, pictures));
    }
    grow(g.output_position(), NODE_W, output_height(g.kind));
    for c in &g.comments {
        grow(c.at, 200.0, 60.0);
    }
    (lo, hi)
}

/// A port's number as its fields show it: the input's numbers, else the
/// default's (`None`: linked, or a scene input by default).
#[must_use]
pub(super) fn port_numbers(
    input: Option<&Input>,
    default: Option<PortDefault>,
) -> Option<Vec<f32>> {
    match input {
        Some(Input::Number(v)) => Some(vec![*v]),
        Some(Input::Vector(v)) => Some(v.clone()),
        Some(Input::Link(_)) => None,
        None => match default {
            Some(PortDefault::Value(v)) => Some(v.to_vec()),
            Some(PortDefault::Scene(..)) | None => None,
        },
    }
}

/// `values` as an input: one number or a vector.
pub(super) fn numbers_input(values: Vec<f32>) -> Input {
    if values.len() == 1 {
        Input::Number(values[0])
    } else {
        Input::Vector(values)
    }
}

/// `values` with `width` numbers: cut short, or filled with the last one.
fn with_width(values: &[f32], width: usize) -> Vec<f32> {
    let fill = values.last().copied().unwrap_or(0.0);
    (0..width.clamp(1, 4))
        .map(|i| values.get(i).copied().unwrap_or(fill))
        .collect()
}

/// The materials under `root` whose shader is the graph at `graph`
/// (sorted, at most 64 looked at per folder level).
#[must_use]
pub fn materials_using(root: &Path, graph: &Path) -> Vec<PathBuf> {
    let canonical = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let me = canonical(graph);
    let mut found = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten().take(512) {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || matches!(name.as_str(), "target" | "node_modules" | "build")
            {
                continue;
            }
            if path.is_dir() {
                if depth < 6 {
                    stack.push((path, depth + 1));
                }
            } else if automata_assets::is_material_path(&path) {
                let uses = std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|t| automata_assets::MaterialFile::parse(&t).ok())
                    .is_some_and(|m| {
                        let shader = m.shader.trim();
                        !shader.is_empty()
                            && path
                                .parent()
                                .is_some_and(|d| canonical(&d.join(shader)) == me)
                    });
                if uses {
                    found.push(path);
                }
            }
        }
    }
    found.sort();
    found
}

/// What the app renders for the live preview.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphPreviewRequest {
    /// The graph file.
    pub graph: PathBuf,
    /// What it shapes.
    pub kind: GraphKind,
    /// What the material is shown on.
    pub shape: PreviewShape,
    /// The selected object's mesh (for [`PreviewShape::Selected`]).
    pub mesh: Option<MeshVisualData>,
    /// A material using the graph, worn by the preview (its textures and
    /// numbers); `None`: a plain white one.
    pub material: Option<PathBuf>,
    /// Size in physical pixels.
    pub width: u32,
    /// Size in physical pixels.
    pub height: u32,
    /// The preview's clock, in seconds.
    pub time: f32,
    /// Whether the look moves over time (so it's drawn every frame).
    pub animated: bool,
}

/// The node pictures as last worked out, and for what.
pub(super) struct Pictures {
    text: String,
    time: f32,
    pub(super) previews: Previews,
}

/// The editor's state (one editor, following the active tab).
pub struct ShaderGraphEditor {
    /// The last text parsed and what it gave.
    pub(super) parsed: Option<(String, Result<ShaderGraph, String>)>,
    /// The last text checked and what the engine's checks said.
    pub(super) checked: Option<(String, Result<CompiledGraph, Vec<GraphProblem>>)>,
    /// Graph files shown as text instead.
    source: HashSet<PathBuf>,
    /// What's selected.
    pub(super) sel: ShaderSel,
    /// The view: world point at the canvas centre (negated) and zoom.
    pub(super) pan: [f32; 2],
    pub(super) zoom: f32,
    framed: Option<PathBuf>,
    /// Fit the view again once the canvas has been measured.
    pub(super) refit: bool,
    pub(super) drag: Option<GraphDrag>,
    /// A node a link was dropped from onto empty canvas: the node added
    /// next is fed from it.
    pub(super) pending_link: Option<String>,
    /// Where each item was drawn last frame (screen).
    pub(super) items: Vec<(GraphItem, super::Rect)>,
    /// Where each input socket was drawn last frame (screen).
    pub(super) sockets: Vec<(Socket, (f32, f32))>,
    /// Where each node's result socket was drawn last frame (screen).
    pub(super) results: Vec<(String, (f32, f32))>,
    pub(super) canvas_rect: Option<super::Rect>,
    pub(super) right_scroll: f32,
    pub(super) code_scroll: f32,
    /// The generated code is showing.
    pub(super) show_code: bool,
    /// Nodes show pictures of their results.
    pub(super) pictures_on: bool,
    pub(super) shape: PreviewShape,
    /// The rendered preview (pixels, physical width, height).
    pub(super) preview: Option<(Vec<u8>, u32, u32)>,
    pub(super) preview_rect: Option<super::Rect>,
    pub(super) pictures: Option<Pictures>,
    /// The selected object's mesh, for the Selected preview shape.
    pub(super) mesh: Option<(String, MeshVisualData)>,
    /// The materials using the open graph (the first one is previewed).
    pub(super) materials: Vec<PathBuf>,
    /// The preview's clock.
    started: Instant,
    /// The clock stands still at this time (tests).
    pub(super) frozen: Option<f32>,
}

impl Default for ShaderGraphEditor {
    fn default() -> Self {
        Self {
            parsed: None,
            checked: None,
            source: HashSet::new(),
            sel: ShaderSel::None,
            pan: [0.0; 2],
            zoom: 1.0,
            framed: None,
            refit: false,
            drag: None,
            pending_link: None,
            items: Vec::new(),
            sockets: Vec::new(),
            results: Vec::new(),
            canvas_rect: None,
            right_scroll: 0.0,
            code_scroll: 0.0,
            show_code: false,
            pictures_on: true,
            shape: PreviewShape::Sphere,
            preview: None,
            preview_rect: None,
            pictures: None,
            mesh: None,
            materials: Vec::new(),
            started: Instant::now(),
            frozen: None,
        }
    }
}

/// The selected node ids (empty unless nodes are selected).
#[must_use]
pub(super) fn selected_nodes(sel: &ShaderSel) -> &[String] {
    match sel {
        ShaderSel::Nodes(ids) => ids,
        _ => &[],
    }
}

impl Ui {
    /// The path of the visible tab when it's a shader graph.
    #[must_use]
    pub fn shader_graph_path(&self) -> Option<PathBuf> {
        self.code
            .current()
            .filter(|t| shader_graph::is_shader_graph_path(&t.path))
            .map(|t| t.path.clone())
    }

    /// Whether the Shader Graph editor is the visible center tab.
    #[must_use]
    pub fn shader_graph_shown(&self) -> bool {
        self.shader_graph_path()
            .is_some_and(|p| !self.shaded.source.contains(&p))
    }

    /// Shows the active graph as text (`true`) or in the editor.
    pub fn set_shader_graph_source(&mut self, text: bool) {
        let Some(path) = self.shader_graph_path() else {
            return;
        };
        if text {
            self.shaded.source.insert(path);
        } else {
            self.shaded.source.remove(&path);
        }
        self.shaded.drag = None;
    }

    /// The graph the editor shows, as last parsed (`None` while it doesn't
    /// parse or isn't shown).
    #[must_use]
    pub fn shader_graph(&self) -> Option<&ShaderGraph> {
        self.shader_graph_path()?;
        match &self.shaded.parsed {
            Some((_, Ok(g))) => Some(g),
            _ => None,
        }
    }

    /// What's selected in the Shader Graph editor.
    #[must_use]
    pub fn shader_graph_selection(&self) -> &ShaderSel {
        &self.shaded.sel
    }

    /// Every open graph tab with its text when that differs from the file
    /// (`None`: saved). The app hands these to
    /// [`automata_assets::shader::set_shader_preview`] so unsaved edits
    /// show everywhere.
    #[must_use]
    pub fn shader_graph_tab_previews(&self) -> Vec<(PathBuf, Option<String>)> {
        self.code
            .tabs
            .iter()
            .filter(|t| shader_graph::is_shader_graph_path(&t.path))
            .map(|t| (t.path.clone(), t.buf.dirty().then(|| t.buf.text())))
            .collect()
    }

    /// The preview clock, in seconds.
    pub(super) fn shader_clock(&self) -> f32 {
        self.shaded
            .frozen
            .unwrap_or_else(|| self.shaded.started.elapsed().as_secs_f32())
    }

    /// The live preview the editor wants drawn (`None` when it isn't
    /// showing).
    #[must_use]
    pub fn shader_graph_preview_request(&self, scale: f32) -> Option<GraphPreviewRequest> {
        if !self.shader_graph_shown() {
            return None;
        }
        let r = self.shaded.preview_rect?;
        let graph = self.shader_graph()?;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let px = |v: f32| (v * scale).round().clamp(16.0, 4096.0) as u32;
        Some(GraphPreviewRequest {
            graph: self.shader_graph_path()?,
            kind: graph.kind,
            shape: self.shaded.shape,
            mesh: self
                .shaded
                .mesh
                .as_ref()
                .filter(|_| self.shaded.shape == PreviewShape::Selected)
                .map(|(_, m)| m.clone()),
            material: self.shaded.materials.first().cloned(),
            width: px(r.w),
            height: px(r.h),
            time: self.shader_clock(),
            animated: shader_graph_preview::animates(graph),
        })
    }

    /// Hands the editor the rendered preview (`None` clears it).
    pub fn set_shader_graph_preview_image(&mut self, image: Option<(&[u8], u32, u32)>) {
        match image {
            Some((rgba, w, h)) => {
                let slot = self
                    .shaded
                    .preview
                    .get_or_insert_with(|| (Vec::new(), 0, 0));
                slot.0.clear();
                slot.0.extend_from_slice(rgba);
                slot.1 = w;
                slot.2 = h;
            }
            None => self.shaded.preview = None,
        }
    }

    /// Notes the selected object's mesh for the Selected preview shape.
    pub(super) fn shader_find_mesh(&mut self, doc: &crate::doc::Document) {
        self.shaded.mesh = doc.selected_index().and_then(|i| {
            let e = &doc.entities[i];
            e.data
                .mesh_visual
                .clone()
                .map(|m| (e.name().to_string(), m))
        });
    }

    /// Re-parses (and re-checks) the tab's text when it changed; a new
    /// file gets fitted into view.
    pub(super) fn refresh_shader_graph(&mut self, idx: usize) {
        let text = self.code.tabs[idx].buf.text();
        if self.shaded.parsed.as_ref().map(|(t, _)| t) != Some(&text) {
            let graph = ShaderGraph::parse(&text).map_err(|e| e.to_string());
            self.shaded.parsed = Some((text.clone(), graph));
        }
        let path = self.code.tabs[idx].path.clone();
        if self.shaded.checked.as_ref().map(|(t, _)| t) != Some(&text) {
            let name = self.project_name(&path);
            let checked = match &self.shaded.parsed {
                Some((_, Ok(g))) => g.check(&name),
                _ => Err(Vec::new()),
            };
            self.shaded.checked = Some((text, checked));
        }
        if self.shaded.framed.as_ref() != Some(&path) {
            self.shaded.materials = materials_using(&self.project_root, &path);
            self.shaded.framed = Some(path);
            self.shaded.sel = ShaderSel::None;
            self.shaded.drag = None;
            self.shaded.pending_link = None;
            self.shaded.preview = None;
            self.shaded.pictures = None;
            self.shaded.refit = true;
            self.shader_frame_all();
        }
        // Undo can take away what was selected.
        let Some((_, Ok(g))) = &self.shaded.parsed else {
            return;
        };
        let sel = match std::mem::take(&mut self.shaded.sel) {
            ShaderSel::Nodes(ids) => {
                let ids: Vec<String> = ids.into_iter().filter(|id| g.node(id).is_some()).collect();
                if ids.is_empty() {
                    ShaderSel::None
                } else {
                    ShaderSel::Nodes(ids)
                }
            }
            ShaderSel::Group(i) if i >= g.groups.len() => ShaderSel::None,
            ShaderSel::Comment(i) if i >= g.comments.len() => ShaderSel::None,
            s => s,
        };
        self.shaded.sel = sel;
    }

    /// `path` as messages name it: relative to the project, `/`-separated.
    fn project_name(&self, path: &Path) -> String {
        path.strip_prefix(&self.project_root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    }

    /// What's wrong with the open graph: by node, and about the graph.
    pub(super) fn shader_problems(&self) -> (BTreeMap<String, Vec<String>>, Vec<String>) {
        let mut by_node: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut general = Vec::new();
        if let Some((_, Err(problems))) = &self.shaded.checked {
            for p in problems {
                match &p.node {
                    Some(id) => by_node
                        .entry(id.clone())
                        .or_default()
                        .push(p.message.clone()),
                    None => general.push(p.message.clone()),
                }
            }
        }
        (by_node, general)
    }

    /// The node pictures for the open graph, worked out again when the
    /// graph changed (or, for a graph that moves, ~30 times a second).
    pub(super) fn shader_pictures(&mut self) -> Option<&Previews> {
        let Some((text, Ok(graph))) = &self.shaded.parsed else {
            return None;
        };
        let time = self.shader_clock();
        let animated = shader_graph_preview::animates(graph);
        let fresh =
            self.shaded.pictures.as_ref().is_some_and(|p| {
                p.text == *text && (!animated || (time - p.time).abs() < 1.0 / 30.0)
            });
        if !fresh {
            let previews = shader_graph_preview::previews(
                graph,
                &PreviewSettings {
                    size: PICTURE_PX,
                    time,
                    texture: None,
                },
            );
            self.shaded.pictures = Some(Pictures {
                text: text.clone(),
                time,
                previews,
            });
        }
        self.shaded.pictures.as_ref().map(|p| &p.previews)
    }

    /// Fits everything in view.
    pub(super) fn shader_frame_all(&mut self) {
        let Some((_, Ok(g))) = &self.shaded.parsed else {
            return;
        };
        let (lo, hi) = graph_bounds(g, self.shaded.pictures_on);
        self.shaded.pan = [-(lo[0] + hi[0]) / 2.0, -(lo[1] + hi[1]) / 2.0];
        let zoom = self.shaded.canvas_rect.map_or(1.0, |c| {
            let fit_w = (c.w - 60.0) / (hi[0] - lo[0]).max(1.0);
            let fit_h = (c.h - 60.0) / (hi[1] - lo[1]).max(1.0);
            fit_w.min(fit_h)
        });
        self.shaded.zoom = zoom.clamp(0.3, 1.0);
    }

    /// Changes the visible graph: `f` edits a copy; a real change rewrites
    /// the tab's text as one undo step.
    pub(super) fn edit_shader_graph(&mut self, f: impl FnOnce(&mut ShaderGraph)) {
        let Some(idx) = self.code.active.filter(|_| self.shader_graph_shown()) else {
            return;
        };
        self.refresh_shader_graph(idx);
        let Some((_, Ok(before))) = &self.shaded.parsed else {
            return;
        };
        let mut graph = before.clone();
        f(&mut graph);
        if graph == *before {
            return;
        }
        let text = graph.to_ron();
        self.code.tabs[idx].buf.set_text(&text);
        self.shaded.parsed = Some((text, Ok(graph)));
        self.refresh_shader_graph(idx);
    }

    /// The selected node (the first, with several).
    pub(super) fn shader_selected_node(&self) -> Option<GraphNode> {
        let id = selected_nodes(&self.shaded.sel).first()?;
        self.shader_graph()?.node(id).cloned()
    }

    /// Runs a Shader Graph editor command.
    #[allow(clippy::too_many_lines)] // one arm per command
    pub(super) fn shader_action(&mut self, a: ShaderAction) {
        let selected: Vec<String> = selected_nodes(&self.shaded.sel).to_vec();
        match a {
            ShaderAction::AddMenu { category, x, y } => {
                let Some(c) = self.shaded.canvas_rect else {
                    return;
                };
                let items = self.shader_add_items(c, category, x, y);
                self.open_menu(x, y, items);
            }
            ShaderAction::AddNode { op, x, y } => {
                let Some(op) = OPS.get(op) else {
                    return;
                };
                let pending = self.shaded.pending_link.take();
                let mut added = None;
                self.edit_shader_graph(|g| {
                    let at = [snap(x), snap(y)];
                    added = g.add_node(op.name, at);
                    if let (Some(id), Some(from), Some(port)) = (&added, &pending, op.ports.first())
                    {
                        let _ = g.connect(from, &Socket::port(id, port.name));
                    }
                });
                if let Some(id) = added {
                    self.shaded.sel = ShaderSel::Nodes(vec![id]);
                }
            }
            ShaderAction::AddInput { input, x, y } => {
                let mut added = None;
                self.edit_shader_graph(|g| {
                    let Some((name, _)) = inputs(g.kind).get(input) else {
                        return;
                    };
                    let id = g.unique_id(name);
                    g.nodes.push(GraphNode {
                        at: [snap(x), snap(y)],
                        ..GraphNode::new(id.clone(), "input").named(name)
                    });
                    added = Some(id);
                });
                if let Some(id) = added {
                    self.shaded.sel = ShaderSel::Nodes(vec![id]);
                }
            }
            ShaderAction::AddComment { x, y } => {
                let mut added = None;
                self.edit_shader_graph(|g| {
                    added = Some(g.add_comment("A note", [snap(x), snap(y)]));
                });
                if let Some(i) = added {
                    self.shaded.sel = ShaderSel::Comment(i);
                }
            }
            ShaderAction::DeleteSelection => {
                let sel = std::mem::take(&mut self.shaded.sel);
                self.edit_shader_graph(|g| match sel {
                    ShaderSel::Nodes(ids) => g.remove_nodes(&ids),
                    ShaderSel::Group(i) if i < g.groups.len() => {
                        g.groups.remove(i);
                    }
                    ShaderSel::Comment(i) if i < g.comments.len() => {
                        g.comments.remove(i);
                    }
                    _ => {}
                });
            }
            ShaderAction::DuplicateSelection => {
                let mut copies = Vec::new();
                self.edit_shader_graph(|g| copies = g.duplicate(&selected, [40.0, 40.0]));
                if !copies.is_empty() {
                    self.shaded.sel = ShaderSel::Nodes(copies);
                }
            }
            ShaderAction::GroupSelection => {
                let mut made = None;
                self.edit_shader_graph(|g| made = g.group_nodes(&selected, "Group"));
                if let Some(i) = made {
                    self.shaded.sel = ShaderSel::Group(i);
                }
            }
            ShaderAction::Ungroup(i) => {
                self.edit_shader_graph(|g| {
                    if i < g.groups.len() {
                        g.groups.remove(i);
                    }
                });
                self.shaded.sel = ShaderSel::None;
            }
            ShaderAction::Disconnect(port) => {
                let Some(node) = self.shader_selected_node() else {
                    return;
                };
                let Some(p) = op_named(&node.op).and_then(|op| op.ports.get(port)) else {
                    return;
                };
                self.edit_shader_graph(|g| g.set_input(&Socket::port(&node.id, p.name), None));
            }
            ShaderAction::DisconnectOutput(i) => self.edit_shader_graph(|g| {
                if let Some((name, _)) = outputs(g.kind).get(i) {
                    g.set_input(&Socket::Output((*name).to_string()), None);
                }
            }),
            ShaderAction::LinkToOutput(i) => {
                let Some(id) = selected.first().cloned() else {
                    return;
                };
                self.edit_shader_graph(|g| {
                    if let Some((name, _)) = outputs(g.kind).get(i) {
                        let _ = g.connect(&id, &Socket::Output((*name).to_string()));
                    }
                });
            }
            ShaderAction::SetOp(op) => {
                let (Some(id), Some(op)) = (selected.first().cloned(), OPS.get(op)) else {
                    return;
                };
                self.edit_shader_graph(|g| g.set_op(&id, op.name));
            }
            ShaderAction::SetInput(i) => {
                let Some(id) = selected.first().cloned() else {
                    return;
                };
                self.edit_shader_graph(|g| {
                    let Some((name, _)) = inputs(g.kind).get(i) else {
                        return;
                    };
                    if let Some(n) = g.nodes.iter_mut().find(|n| n.id == id) {
                        n.name = (*name).to_string();
                    }
                });
            }
            ShaderAction::SetWidth(port, width) => {
                self.shader_set_width(port, usize::from(width));
            }
            ShaderAction::Tidy => {
                self.edit_shader_graph(ShaderGraph::tidy);
                self.shader_frame_all();
            }
            ShaderAction::FrameAll => self.shader_frame_all(),
            ShaderAction::ToggleCode => self.shaded.show_code = !self.shaded.show_code,
            ShaderAction::TogglePictures => self.shaded.pictures_on = !self.shaded.pictures_on,
            ShaderAction::Shape(s) => {
                self.shaded.shape = s;
                self.shaded.preview = None;
            }
            ShaderAction::ConvertToWgsl => self.shader_convert_to_wgsl(),
            ShaderAction::EditAsText => self.set_shader_graph_source(true),
        }
    }

    /// The Add menu's items for `category` (the scene inputs after the
    /// last), placing nodes at screen point `(x, y)` on canvas `c`.
    fn shader_add_items(
        &self,
        c: super::Rect,
        category: u8,
        x: f32,
        y: f32,
    ) -> Vec<super::menus::MenuItem> {
        use super::menus::{MenuItem, UiAction};
        let Some(kind) = self.shader_graph().map(|g| g.kind) else {
            return Vec::new();
        };
        let w = self.shader_to_world(c, x, y);
        let (wx, wy) = (w[0] - NODE_W / 2.0, w[1] - HEADER_H / 2.0);
        let item = |label: String, a: ShaderAction, on: bool| {
            MenuItem::ui(label, "", UiAction::Shader(a), on)
        };
        if let Some((_, ops)) = CATEGORIES.get(usize::from(category)) {
            ops.iter()
                .filter_map(|name| {
                    let i = OPS.iter().position(|o| o.name == *name)?;
                    let on = OPS[i].works_in(kind);
                    Some(item(
                        op_label(name),
                        ShaderAction::AddNode {
                            op: i,
                            x: wx,
                            y: wy,
                        },
                        on,
                    ))
                })
                .collect()
        } else {
            inputs(kind)
                .iter()
                .enumerate()
                .map(|(i, (name, _))| {
                    item(
                        op_label(name),
                        ShaderAction::AddInput {
                            input: i,
                            x: wx,
                            y: wy,
                        },
                        true,
                    )
                })
                .collect()
        }
    }

    /// Sets how many numbers the selected node's value (`port: None`) or
    /// one of its ports' numbers holds.
    fn shader_set_width(&mut self, port: Option<usize>, width: usize) {
        let Some(node) = self.shader_selected_node() else {
            return;
        };
        match port {
            None => self.edit_shader_graph(|g| {
                if let Some(n) = g.nodes.iter_mut().find(|n| n.id == node.id) {
                    n.value = with_width(&n.value, width);
                }
            }),
            Some(p) => {
                let Some(port) = op_named(&node.op).and_then(|op| op.ports.get(p)) else {
                    return;
                };
                let now = port_numbers(node.inputs.get(port.name), Some(port.default))
                    .unwrap_or_else(|| vec![0.0]);
                let input = numbers_input(with_width(&now, width));
                self.edit_shader_graph(|g| {
                    g.set_input(&Socket::port(&node.id, port.name), Some(input));
                });
            }
        }
    }

    /// Commits a text field of the editor.
    pub(super) fn commit_shader_prop(&mut self, prop: ShaderProp, text: &str) {
        let text = text.trim();
        let number = text.parse::<f32>().ok().filter(|v| v.is_finite());
        let needs_number = matches!(
            prop,
            ShaderProp::Value(_) | ShaderProp::Port(..) | ShaderProp::Output(..)
        );
        if needs_number && number.is_none() {
            self.log(
                LogLevel::Warn,
                format!("\u{201c}{text}\u{201d} isn't a number"),
            );
            return;
        }
        let v = number.unwrap_or(0.0);
        let node = self.shader_selected_node();
        match prop {
            ShaderProp::Id => {
                let Some(node) = node else { return };
                let mut result = Ok(());
                self.edit_shader_graph(|g| result = g.rename_node(&node.id, text));
                match result {
                    Ok(()) => self.shaded.sel = ShaderSel::Nodes(vec![text.to_string()]),
                    Err(e) => self.log(LogLevel::Warn, e),
                }
            }
            ShaderProp::Name => {
                let Some(node) = node else { return };
                self.edit_shader_graph(|g| {
                    if let Some(n) = g.nodes.iter_mut().find(|n| n.id == node.id) {
                        n.name = text.to_string();
                    }
                });
            }
            ShaderProp::Value(i) => {
                let Some(node) = node else { return };
                self.edit_shader_graph(|g| {
                    if let Some(slot) = g
                        .nodes
                        .iter_mut()
                        .find(|n| n.id == node.id)
                        .and_then(|n| n.value.get_mut(usize::from(i)))
                    {
                        *slot = v;
                    }
                });
            }
            ShaderProp::Port(p, i) => {
                let Some(node) = node else { return };
                let Some(port) = op_named(&node.op).and_then(|op| op.ports.get(usize::from(p)))
                else {
                    return;
                };
                let mut values = port_numbers(node.inputs.get(port.name), Some(port.default))
                    .unwrap_or_else(|| match port.ty {
                        PortType::Is(t) => vec![0.0; t.width()],
                        PortType::Any => vec![0.0],
                    });
                if let Some(slot) = values.get_mut(usize::from(i)) {
                    *slot = v;
                }
                let input = numbers_input(values);
                self.edit_shader_graph(|g| {
                    g.set_input(&Socket::port(&node.id, port.name), Some(input));
                });
            }
            ShaderProp::Output(o, i) => self.edit_shader_graph(|g| {
                let Some((name, ty)) = outputs(g.kind).get(usize::from(o)) else {
                    return;
                };
                let socket = Socket::Output((*name).to_string());
                let mut values = port_numbers(g.input_of(&socket), None)
                    .unwrap_or_else(|| vec![0.0; ty.width()]);
                if let Some(slot) = values.get_mut(usize::from(i)) {
                    *slot = v;
                }
                g.set_input(&socket, Some(numbers_input(values)));
            }),
            ShaderProp::GroupTitle => {
                let ShaderSel::Group(i) = self.shaded.sel else {
                    return;
                };
                self.edit_shader_graph(|g| {
                    if let Some(group) = g.groups.get_mut(i) {
                        group.title = text.to_string();
                    }
                });
            }
            ShaderProp::CommentText => {
                let ShaderSel::Comment(i) = self.shaded.sel else {
                    return;
                };
                self.edit_shader_graph(|g| {
                    if let Some(c) = g.comments.get_mut(i) {
                        c.text = text.to_string();
                    }
                });
            }
        }
    }

    /// Writes the generated code to a `.wgsl` file beside the graph,
    /// switches the materials using the graph to it (writing the graph's
    /// defaults into numbers they leave unset), and opens it.
    pub(super) fn shader_convert_to_wgsl(&mut self) {
        let Some(path) = self.shader_graph_path() else {
            return;
        };
        let Some((_, Ok(compiled))) = &self.shaded.checked else {
            self.log(
                LogLevel::Warn,
                "The graph has problems: fix them before turning it into code",
            );
            return;
        };
        let compiled = compiled.clone();
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let stem = file_name
            .strip_suffix(shader_graph::EXTENSION)
            .unwrap_or(&file_name)
            .to_string();
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        #[allow(clippy::maybe_infinite_iter)] // a free name always turns up
        let target = (1..)
            .map(|n| {
                if n == 1 {
                    dir.join(format!("{stem}.wgsl"))
                } else {
                    dir.join(format!("{stem}_{n}.wgsl"))
                }
            })
            .find(|p| !p.exists())
            .unwrap_or_else(|| dir.join(format!("{stem}.wgsl")));
        let graph_name = self.project_name(&path);
        let mut code = format!(
            "// Turned into code from the shader graph {graph_name}: change it here\n// now (the graph no longer affects it).\n"
        );
        for line in compiled.wgsl.lines().skip(2) {
            code.push_str(line);
            code.push('\n');
        }
        if let Err(e) = std::fs::write(&target, &code) {
            self.log(
                LogLevel::Error,
                format!("Couldn't write {}: {e}", target.display()),
            );
            return;
        }
        let target_name = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let defaults = compiled.defaults();
        let mut switched = Vec::new();
        for mat in materials_using(&self.project_root, &path) {
            let Ok(mut file) = std::fs::read_to_string(&mat)
                .map_err(|e| e.to_string())
                .and_then(|t| automata_assets::MaterialFile::parse(&t))
            else {
                continue;
            };
            let shader = file.shader.trim().to_string();
            let rel = match shader.rsplit_once('/') {
                Some((folder, _)) => format!("{folder}/{target_name}"),
                None => target_name.clone(),
            };
            file.shader = rel;
            let used = compiled
                .params
                .iter()
                .map(|p| p.slot + p.default.len())
                .max()
                .unwrap_or(0);
            for (i, d) in defaults.iter().enumerate().take(used) {
                if file.shader_params.len() <= i {
                    file.shader_params.push(*d);
                }
            }
            let name = self.project_name(&mat);
            if file.save(&mat).is_ok() {
                switched.push(name);
            }
        }
        let made = self.project_name(&target);
        let message = if switched.is_empty() {
            format!("Made {made} from the graph. Choose it in a material's Shader row to use it")
        } else {
            format!(
                "Made {made} from the graph and switched {} to it",
                switched.join(", ")
            )
        };
        self.log(LogLevel::Info, message);
        self.shaded.materials = materials_using(&self.project_root, &path);
        self.files_changed(None);
        self.open_code(&target, None);
    }

    /// Keys while the editor has the keyboard: saving, undo and closing
    /// work on the file's text; Delete removes the selection, Ctrl+D
    /// copies it, Ctrl+G groups it, F frames everything and Escape stops a
    /// link.
    pub(super) fn shader_graph_key(&mut self, key: Key, m: Mods) -> bool {
        match (key, m.ctrl) {
            (Key::Char('s' | 'z' | 'y' | 'w'), true) => self.code.key(key, m),
            (Key::Char('d'), true) => {
                self.shader_action(ShaderAction::DuplicateSelection);
                true
            }
            (Key::Char('g'), true) => {
                self.shader_action(ShaderAction::GroupSelection);
                true
            }
            (_, true) => false,
            (Key::Delete | Key::Backspace, false) => {
                self.shader_action(ShaderAction::DeleteSelection);
                true
            }
            (Key::Char('f'), false) => {
                self.shader_frame_all();
                true
            }
            (Key::Escape, _) => {
                self.shaded.drag = None;
                self.shaded.pending_link = None;
                true
            }
            _ => !matches!(key, Key::F3 | Key::F4 | Key::F12),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Canvas;
    use crate::doc::Document;
    use crate::ui::Pointer;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oberon-shaded-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("shaders")).unwrap();
        std::fs::create_dir_all(dir.join("materials")).unwrap();
        dir
    }

    /// An editor with `g` saved and open in its tab.
    fn open(tag: &str, g: &ShaderGraph) -> (PathBuf, PathBuf, Ui, Canvas) {
        let dir = temp(tag);
        let path = dir.join("shaders/glow.shader.ron");
        g.save(&path).unwrap();
        let mut ui = Ui::new();
        ui.project_root.clone_from(&dir);
        ui.shaded.frozen = Some(0.0);
        let mut canvas = Canvas::new(1400, 900);
        ui.open_code(&path, None);
        for _ in 0..2 {
            ui.frame(&mut canvas, &Document::new(), Pointer::default(), None);
        }
        (dir, path, ui, canvas)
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

    fn item(ui: &Ui, it: &GraphItem) -> super::super::Rect {
        ui.shaded
            .items
            .iter()
            .find(|(i, _)| i == it)
            .map_or_else(|| panic!("{it:?} is drawn"), |(_, r)| *r)
    }

    fn graph(ui: &Ui) -> ShaderGraph {
        ui.shader_graph().cloned().expect("the graph reads")
    }

    fn template() -> ShaderGraph {
        ShaderGraph::template(GraphKind::Material)
    }

    #[test]
    fn labels_categories_and_widths() {
        assert_eq!(op_label("one_minus"), "One Minus");
        assert_eq!(op_label("noise"), "Noise");
        // Every operation is in exactly one category.
        for op in OPS {
            let n = CATEGORIES
                .iter()
                .filter(|(_, ops)| ops.contains(&op.name))
                .count();
            assert_eq!(n, 1, "{}", op.name);
        }
        assert_eq!(with_width(&[1.0, 2.0], 4), vec![1.0, 2.0, 2.0, 2.0]);
        assert_eq!(with_width(&[1.0, 2.0, 3.0], 1), vec![1.0]);
        assert_eq!(
            port_numbers(None, Some(PortDefault::Value(&[0.5, 0.5]))),
            Some(vec![0.5, 0.5])
        );
        assert_eq!(port_numbers(Some(&Input::Link("x".into())), None), None);
    }

    #[test]
    fn a_graph_opens_framed_and_dragging_a_node_moves_it_in_one_step() {
        let (dir, _path, mut ui, mut canvas) = open("drag", &template());
        let doc = Document::new();
        assert!(ui.shader_graph_shown());
        assert_eq!(ui.shader_graph(), Some(&template()));
        assert_eq!(ui.shader_graph_tab_previews()[0].1, None, "nothing unsaved");
        let c = ui.shaded.canvas_rect.unwrap();
        // Every node and the outputs' node are on screen after framing.
        assert_eq!(ui.shaded.items.len(), 6);
        for (it, r) in &ui.shaded.items {
            assert!(
                c.contains(r.x, r.y) && c.contains(r.x + r.w, r.y + r.h),
                "{it:?} {r:?} in {c:?}"
            );
        }
        // Each node got a picture, and the graph checks.
        assert_eq!(ui.shaded.pictures.as_ref().unwrap().previews.nodes.len(), 5);
        assert!(matches!(ui.shaded.checked, Some((_, Ok(_)))));
        let r = item(&ui, &GraphItem::Node("glow".into()));
        let start = graph(&ui).node("glow").unwrap().at;
        let undo = ui.code.tabs[0].buf.undo_depth();
        let (x, y) = (r.x + 40.0, r.y + 8.0);
        ui.frame(&mut canvas, &doc, at(x, y, true, true), None);
        assert_eq!(
            ui.shader_graph_selection(),
            &ShaderSel::Nodes(vec!["glow".into()])
        );
        let z = ui.shaded.zoom;
        for k in 1..=4 {
            #[allow(clippy::cast_precision_loss)]
            let k = k as f32;
            ui.frame(
                &mut canvas,
                &doc,
                at(x + 25.0 * z * k, y + 15.0 * z * k, true, false),
                None,
            );
        }
        assert_eq!(
            ui.code.tabs[0].buf.undo_depth(),
            undo,
            "not written while dragging"
        );
        ui.frame(
            &mut canvas,
            &doc,
            at(x + 100.0 * z, y + 60.0 * z, false, false),
            None,
        );
        ui.frame(&mut canvas, &doc, Pointer::default(), None);
        let moved = graph(&ui).node("glow").unwrap().at;
        assert_eq!(moved, [start[0] + 100.0, start[1] + 60.0]);
        assert_eq!(ui.code.tabs[0].buf.undo_depth(), undo + 1, "one step");
        assert!(
            ui.shader_graph_tab_previews()[0].1.is_some(),
            "unsaved text is shown everywhere"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dragging_from_a_result_to_an_input_links_them_and_back_off_unlinks() {
        let (dir, _path, mut ui, mut canvas) = open("wire", &template());
        let doc = Document::new();
        let result = |ui: &Ui, id: &str| {
            ui.shaded
                .results
                .iter()
                .find(|(n, _)| n == id)
                .map(|(_, p)| *p)
                .unwrap()
        };
        let socket = |ui: &Ui, s: &Socket| {
            ui.shaded
                .sockets
                .iter()
                .find(|(t, _)| t == s)
                .map(|(_, p)| *p)
                .unwrap()
        };
        // rim (fresnel) into the output's alpha.
        let from = result(&ui, "rim");
        let to = socket(&ui, &Socket::Output("alpha".into()));
        ui.frame(&mut canvas, &doc, at(from.0, from.1, true, true), None);
        assert!(matches!(ui.shaded.drag, Some(GraphDrag::Wire { .. })));
        ui.frame(&mut canvas, &doc, at(to.0, to.1, true, false), None);
        ui.frame(&mut canvas, &doc, at(to.0, to.1, false, false), None);
        assert_eq!(
            graph(&ui).output.get("alpha"),
            Some(&Input::Link("rim".into()))
        );
        // A loop is refused (glow into rim_colour, which glow reads).
        let from = result(&ui, "glow");
        ui.frame(&mut canvas, &doc, Pointer::default(), None);
        let to = socket(&ui, &Socket::port("edge_glow", "a"));
        let before = graph(&ui);
        ui.frame(&mut canvas, &doc, at(from.0, from.1, true, true), None);
        ui.frame(&mut canvas, &doc, at(to.0, to.1, false, false), None);
        assert_eq!(graph(&ui), before, "it was linked already");
        // Pick the alpha link up and drop it on nothing: unlinked.
        ui.frame(&mut canvas, &doc, Pointer::default(), None);
        let to = socket(&ui, &Socket::Output("alpha".into()));
        ui.frame(&mut canvas, &doc, at(to.0, to.1, true, true), None);
        assert!(matches!(
            ui.shaded.drag,
            Some(GraphDrag::Wire {
                detached: Some(_),
                ..
            })
        ));
        let c = ui.shaded.canvas_rect.unwrap();
        ui.frame(
            &mut canvas,
            &doc,
            at(c.x + 30.0, c.y + c.h - 30.0, true, false),
            None,
        );
        ui.frame(
            &mut canvas,
            &doc,
            at(c.x + 30.0, c.y + c.h - 30.0, false, false),
            None,
        );
        assert!(!graph(&ui).output.contains_key("alpha"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn nodes_are_added_edited_grouped_and_deleted_with_undo() {
        let (dir, _path, mut ui, mut canvas) = open("edit", &template());
        let doc = Document::new();
        let noise = OPS.iter().position(|o| o.name == "noise").unwrap();
        ui.shader_action(ShaderAction::AddNode {
            op: noise,
            x: 0.0,
            y: 400.0,
        });
        assert_eq!(
            ui.shader_graph_selection(),
            &ShaderSel::Nodes(vec!["noise".into()])
        );
        assert_eq!(graph(&ui).node("noise").unwrap().at, [0.0, 400.0]);
        // Its scale is a number field.
        ui.commit_shader_prop(ShaderProp::Port(1, 0), "4");
        assert_eq!(
            graph(&ui).node("noise").unwrap().inputs["scale"],
            Input::Number(4.0)
        );
        ui.commit_shader_prop(ShaderProp::Port(1, 0), "lots");
        assert_eq!(
            graph(&ui).node("noise").unwrap().inputs["scale"],
            Input::Number(4.0)
        );
        // Renamed, then fed into the roughness.
        ui.commit_shader_prop(ShaderProp::Id, "bumps");
        assert_eq!(
            ui.shader_graph_selection(),
            &ShaderSel::Nodes(vec!["bumps".into()])
        );
        let roughness = outputs(GraphKind::Material)
            .iter()
            .position(|(n, _)| *n == "roughness")
            .unwrap();
        ui.shader_action(ShaderAction::LinkToOutput(roughness));
        assert_eq!(graph(&ui).output["roughness"], Input::Link("bumps".into()));
        // A number output.
        let metallic = outputs(GraphKind::Material)
            .iter()
            .position(|(n, _)| *n == "metallic")
            .unwrap();
        #[allow(clippy::cast_possible_truncation)]
        ui.commit_shader_prop(ShaderProp::Output(metallic as u8, 0), "0.8");
        assert_eq!(graph(&ui).output["metallic"], Input::Number(0.8));
        // A param's value grows to a colour.
        ui.shaded.sel = ShaderSel::Nodes(vec!["rim_brightness".into()]);
        ui.shader_action(ShaderAction::SetWidth(None, 3));
        assert_eq!(
            graph(&ui).node("rim_brightness").unwrap().value,
            vec![2.0; 3]
        );
        ui.commit_shader_prop(ShaderProp::Value(1), "0.5");
        ui.commit_shader_prop(ShaderProp::Name, "Glow Colour");
        let n = graph(&ui).node("rim_brightness").cloned().unwrap();
        assert_eq!(
            (n.value, n.name.as_str()),
            (vec![2.0, 0.5, 2.0], "Glow Colour")
        );
        // Grouped, titled and commented.
        ui.shaded.sel = ShaderSel::Nodes(vec!["rim".into(), "glow".into()]);
        ui.shader_action(ShaderAction::GroupSelection);
        assert_eq!(ui.shader_graph_selection(), &ShaderSel::Group(0));
        ui.commit_shader_prop(ShaderProp::GroupTitle, "The rim");
        assert_eq!(graph(&ui).groups[0].title, "The rim");
        ui.shader_action(ShaderAction::AddComment { x: 0.0, y: -100.0 });
        ui.commit_shader_prop(ShaderProp::CommentText, "Glows at the edges");
        assert_eq!(graph(&ui).comments[0].text, "Glows at the edges");
        for _ in 0..2 {
            ui.frame(&mut canvas, &doc, Pointer::default(), None);
        }
        assert!(ui
            .shaded
            .items
            .contains(&(GraphItem::Group(0), item(&ui, &GraphItem::Group(0)))));
        assert!(ui
            .shaded
            .items
            .iter()
            .any(|(i, _)| *i == GraphItem::Comment(0)));
        // Copies and deletes; undo brings a deleted node back.
        ui.shaded.sel = ShaderSel::Nodes(vec!["bumps".into()]);
        ui.shader_action(ShaderAction::DuplicateSelection);
        assert_eq!(
            ui.shader_graph_selection(),
            &ShaderSel::Nodes(vec!["bumps_2".into()])
        );
        ui.shaded.sel = ShaderSel::Nodes(vec!["bumps".into()]);
        ui.code_key(Key::Delete, Mods::default());
        assert!(graph(&ui).node("bumps").is_none());
        assert!(!graph(&ui).output.contains_key("roughness"));
        ui.code_key(
            Key::Char('z'),
            Mods {
                ctrl: true,
                ..Mods::default()
            },
        );
        ui.frame(&mut canvas, &doc, Pointer::default(), None);
        assert!(graph(&ui).node("bumps").is_some(), "undo");
        assert!(
            matches!(ui.shaded.checked, Some((_, Ok(_)))),
            "{:?}",
            ui.shader_problems()
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn problems_show_on_their_node_and_broken_text_offers_the_text() {
        let mut g = template();
        g.nodes[3].inputs.insert("q".into(), Input::Number(1.0));
        let (dir, path, mut ui, mut canvas) = open("problems", &g);
        let doc = Document::new();
        let (by_node, general) = ui.shader_problems();
        assert!(by_node["glow"][0].contains("no input \"q\""), "{by_node:?}");
        assert_eq!(general.len(), 0);
        // The text view and back.
        ui.shader_action(ShaderAction::EditAsText);
        assert!(!ui.shader_graph_shown());
        ui.set_shader_graph_source(false);
        assert!(ui.shader_graph_shown());
        // Text that doesn't read shows the reading error.
        std::fs::write(&path, "(kind: material, nodes: [").unwrap();
        ui.code.tabs[0].buf.set_text("(kind: material, nodes: [");
        ui.frame(&mut canvas, &doc, Pointer::default(), None);
        assert!(ui.shader_graph().is_none());
        assert!(matches!(ui.shaded.parsed, Some((_, Err(_)))));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_code_view_shows_the_wgsl_and_converting_switches_the_materials() {
        let (dir, path, mut ui, mut canvas) = open("convert", &template());
        let doc = Document::new();
        let mat = dir.join("materials/glow.mat.ron");
        let file = automata_assets::MaterialFile {
            shader: "../shaders/glow.shader.ron".into(),
            shader_params: vec![1.0, 0.0, 0.0],
            ..automata_assets::MaterialFile::default()
        };
        file.save(&mat).unwrap();
        assert_eq!(materials_using(&dir, &path), vec![mat.clone()]);
        // Reopened, the editor finds the material for its preview.
        ui.shaded.framed = None;
        ui.shader_action(ShaderAction::ToggleCode);
        ui.frame(&mut canvas, &doc, Pointer::default(), None);
        assert_eq!(ui.shaded.materials, vec![mat.clone()]);
        let req = ui
            .shader_graph_preview_request(1.0)
            .expect("a preview is wanted");
        assert_eq!(req.material, Some(mat.clone()));
        assert_eq!(req.kind, GraphKind::Material);
        assert!(!req.animated);
        ui.shader_action(ShaderAction::ConvertToWgsl);
        let wgsl = dir.join("shaders/glow.wgsl");
        let code = std::fs::read_to_string(&wgsl).unwrap();
        assert!(
            code.starts_with("// Turned into code from the shader graph shaders/glow.shader.ron"),
            "{code}"
        );
        assert!(code.contains("fn material(in: MaterialInput)"));
        assert!(automata_renderer::check_shader(
            automata_renderer::ShaderKind::Material,
            "glow",
            &code
        )
        .is_ok());
        let switched =
            automata_assets::MaterialFile::parse(&std::fs::read_to_string(&mat).unwrap()).unwrap();
        assert_eq!(switched.shader, "../shaders/glow.wgsl");
        // Its own numbers kept, the graph's default filled in after them.
        assert_eq!(switched.shader_params, vec![1.0, 0.0, 0.0, 2.0]);
        assert!(ui.code.tabs.iter().any(|t| t.path == wgsl), "opened");
        let _ = std::fs::remove_dir_all(dir);
    }
}
