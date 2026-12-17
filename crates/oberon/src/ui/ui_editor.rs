//! The UI editor: a `ui/<name>.ui.ron` (or `.ui.json`) document opens as a canvas showing
//! the screen the way the game draws it, its widget tree, and the selected
//! widget's properties, instead of as text.
//!
//! The tab's text stays the source of truth: every change rewrites it as
//! one undoable edit, so Ctrl+Z, the unsaved dot, Ctrl+S, reloading after
//! an outside change and "Edit as Text" all work as they do for scripts.

use std::collections::HashSet;
use std::path::PathBuf;

use tiny_skia::Color;

use super::menus::{MenuItem, UiAction};
use super::{ButtonStyle, CursorHint, EditTarget, LogLevel, Rect, TextEdit, Ui};
use crate::canvas::Canvas;
use crate::code::{Key, Mods};
use crate::theme::{color, layout};
use crate::uidoc::{self, NodeKind, ThemeColors, UiDoc, UiNode, THEME_SLOTS};

mod anim;

/// Screen sizes the canvas can preview.
pub const PREVIEWS: [(f32, f32, &str); 4] = [
    (1280.0, 720.0, "1280 × 720"),
    (1920.0, 1080.0, "1920 × 1080"),
    (800.0, 600.0, "800 × 600"),
    (720.0, 1280.0, "720 × 1280 portrait"),
];

const ALIGNS: [&str; 3] = ["left", "center", "right"];
pub(super) const TOOLBAR_H: f32 = 36.0;
pub(super) const STATUS_H: f32 = 22.0;
pub(super) const ROW_H: f32 = 26.0;
pub(super) const LABEL_W: f32 = 92.0;

/// A screen option's check box: its label, whether it's on, and how to flip it.
type ScreenFlag = (&'static str, bool, fn(&mut UiDoc));

/// The UI editor's state (shared by every UI document tab).
#[derive(Debug, Default)]
pub struct UiEditor {
    /// Documents shown as text instead.
    source: HashSet<PathBuf>,
    /// The last text parsed and what it gave.
    parsed: Option<(String, Result<UiDoc, String>)>,
    /// The selected node (`None`: the screen itself).
    pub selected: Option<Vec<usize>>,
    /// Which document `selected` belongs to.
    selected_for: Option<PathBuf>,
    /// Index into [`PREVIEWS`].
    pub preview: usize,
    /// The language the canvas shows string-table keys in (`None`: the
    /// tables' first language; `Some("")`: the keys themselves).
    pub language: Option<String>,
    drag: Option<NodeDrag>,
    clipboard: Option<UiNode>,
    /// Pictures for Image widgets.
    images: super::ui_images::UiImages,
    /// What the image picker listed last (project-relative).
    image_choices: Vec<String>,
    /// The Animation section's state.
    pub anim: AnimEdit,
    tree_scroll: f32,
    props_scroll: f32,
    /// More selected nodes besides `selected` (Shift+click, a marquee).
    pub multi: Vec<Vec<usize>>,
    /// The canvas zoom (1: the preview fits; 0 reads as 1).
    pub zoom: f32,
    /// The canvas pan, in canvas pixels.
    pub pan: (f32, f32),
    /// Panning: where the pointer and the pan were when it began.
    panning: Option<((f32, f32), (f32, f32))>,
    /// A marquee selection's first corner (canvas pixels).
    marquee: Option<(f32, f32)>,
    /// A copied style (Ctrl+Alt+C), pasted with Ctrl+Alt+V: `Some(None)`
    /// is a copied lack of style, which pastes as clearing it.
    #[allow(clippy::option_option)]
    style_clipboard: Option<Option<uidoc::UiStyle>>,
}

/// The Animation section: which animation is shown, the playhead, and
/// what new keys get.
#[derive(Debug, Default)]
pub struct AnimEdit {
    /// The animation shown (index into `UiDoc::animations`).
    pub shown: usize,
    /// The playhead, seconds.
    pub time: f32,
    /// Playing: when it started and from where.
    pub playing: Option<(std::time::Instant, f32)>,
    /// The canvas shows the animation at the playhead.
    pub preview: bool,
    /// New keys' property: an `ANIM_PROPERTIES` index, or past them a
    /// `SCENE_TRACKS` one.
    pub property: usize,
    /// The entity `@entity/` scene keys go on.
    pub entity: String,
    /// New keys' ease (`ANIM_EASES` index).
    pub ease: usize,
}

/// What a canvas drag does.
#[derive(Debug, Clone, Copy, PartialEq)]
enum DragMode {
    /// A freely placed node (top level, or in a frame) moves by its
    /// margin, with the rest of the selection, snapping to other nodes.
    Move,
    /// A path's or line's point moves.
    Point(usize),
    /// A node inside a layout changes places with its siblings.
    Reorder,
    /// A handle of the selected node sets its width (`right`) and / or
    /// height (`bottom`); `from` is its size when the drag began.
    Resize {
        right: bool,
        bottom: bool,
        from: (f32, f32),
    },
}

/// Dragging a node on the canvas: written once, on release.
#[derive(Debug, Clone)]
struct NodeDrag {
    path: Vec<usize>,
    start: (f32, f32),
    from: (f32, f32),
    /// Canvas pixels per UI unit.
    k: f32,
    /// How the margin moves the node: +1, -1 or 0 per axis (by anchor).
    sign: (f32, f32),
    moved: bool,
    mode: DragMode,
    /// Others moving with it: path, margin when the drag began, signs.
    #[allow(clippy::type_complexity)]
    others: Vec<(Vec<usize>, (f32, f32), (f32, f32))>,
    /// Its box (UI units) when the drag began, for snapping.
    box0: [f32; 4],
    /// Lines it snaps to (UI units): x positions, then y positions.
    snap: (Vec<f32>, Vec<f32>),
}

/// How near (canvas pixels) a dragged box's edge or middle snaps.
const SNAP: f32 = 6.0;

/// The canvas zoom's range.
const ZOOM: (f32, f32) = (0.1, 16.0);

/// How far (canvas pixels) from a resize handle still grabs it.
const HANDLE: f32 = 5.0;

/// The resize handles of a node's box on the canvas: right edge, bottom
/// edge and the corner, as `(right, bottom, x, y)`.
fn resize_handles(r: Rect) -> [(bool, bool, f32, f32); 3] {
    [
        (true, false, r.x + r.w, r.y + r.h / 2.0),
        (false, true, r.x + r.w / 2.0, r.y + r.h),
        (true, true, r.x + r.w, r.y + r.h),
    ]
}

/// Whether a widget of `kind` takes a width and height from the file
/// (labels and toggles size themselves to their text).
fn resizable(kind: NodeKind) -> bool {
    !matches!(kind, NodeKind::Label | NodeKind::Toggle)
}

/// Where the node at `path` lands if dropped at `at` (UI units) among its
/// siblings: the index it gets in its parent once taken out, and the line
/// (`x, y, w, h`, UI units) that shows the spot. `None`: it has no
/// siblings on screen to move past.
fn reorder_target(
    placed: &[uidoc::Placed],
    path: &[usize],
    parent: NodeKind,
    at: (f32, f32),
) -> Option<(usize, [f32; 4])> {
    let (&me, up) = path.split_last()?;
    let across = parent == NodeKind::Row;
    let mut siblings: Vec<&uidoc::Placed> = placed
        .iter()
        .filter(|p| p.path.len() == path.len() && p.path[..up.len()] == *up && p.path != path)
        .collect();
    siblings.sort_by_key(|p| p.path[up.len()]);
    let last = *siblings.last()?;
    let mid = |p: &uidoc::Placed| {
        if across {
            p.rect[0] + p.rect[2] / 2.0
        } else {
            p.rect[1] + p.rect[3] / 2.0
        }
    };
    let pos = if across { at.0 } else { at.1 };
    let (index, line) = match siblings.iter().find(|p| mid(p) > pos) {
        Some(before) => {
            let [x, y, w, h] = before.rect;
            let line = if across {
                [x - 2.0, y, 2.0, h]
            } else {
                [x, y - 2.0, w, 2.0]
            };
            (before.path[up.len()], line)
        }
        None => {
            let [x, y, w, h] = last.rect;
            let line = if across {
                [x + w, y, 2.0, h]
            } else {
                [x, y + h, w, 2.0]
            };
            (last.path[up.len()] + 1, line)
        }
    };
    Some((if index > me { index - 1 } else { index }, line))
}

impl NodeDrag {
    /// The size a resize drag gives, in UI units (at least 1).
    fn size(&self, p: (f32, f32)) -> (f32, f32) {
        let DragMode::Resize { from, .. } = self.mode else {
            return (0.0, 0.0);
        };
        let dx = ((p.0 - self.start.0) / self.k).round();
        let dy = ((p.1 - self.start.1) / self.k).round();
        ((from.0 + dx).max(1.0), (from.1 + dy).max(1.0))
    }

    fn margin(&self, p: (f32, f32), free: bool) -> (f32, f32) {
        let (dx, dy) = self.delta(p, free).0;
        (
            self.from.0 + dx * self.sign.0,
            self.from.1 + dy * self.sign.1,
        )
    }

    /// How far the drag has moved things (UI units, whole), snapped to the
    /// nearest guide unless `free`, and the guides it snapped to (an x
    /// line, a y line).
    fn delta(&self, p: (f32, f32), free: bool) -> ((f32, f32), (Option<f32>, Option<f32>)) {
        let mut dx = (p.0 - self.start.0) / self.k;
        let mut dy = (p.1 - self.start.1) / self.k;
        let mut guides = (None, None);
        if !free && self.mode == DragMode::Move {
            let reach = SNAP / self.k;
            let [x, y, w, h] = self.box0;
            let best = |edges: [f32; 3], lines: &[f32]| {
                let mut found: Option<(f32, f32)> = None;
                for e in edges {
                    for &l in lines {
                        let d = l - e;
                        if d.abs() <= reach && found.is_none_or(|f| d.abs() < f.0.abs()) {
                            found = Some((d, l));
                        }
                    }
                }
                found
            };
            if self.sign.0 != 0.0 {
                if let Some((d, l)) = best([x + dx, x + dx + w / 2.0, x + dx + w], &self.snap.0) {
                    dx += d;
                    guides.0 = Some(l);
                }
            }
            if self.sign.1 != 0.0 {
                if let Some((d, l)) = best([y + dy, y + dy + h / 2.0, y + dy + h], &self.snap.1) {
                    dy += d;
                    guides.1 = Some(l);
                }
            }
        }
        if guides.0.is_none() {
            dx = dx.round();
        }
        if guides.1.is_none() {
            dy = dy.round();
        }
        ((dx, dy), guides)
    }
}

/// A property typed into a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiProp {
    /// The widget's name (what scripts use).
    Name,
    /// Label / button text, a progress bar's format, an image's file.
    Text,
    /// Margin from the anchor (or position), x.
    X,
    /// Margin from the anchor (or position), y.
    Y,
    /// Width (empty: automatic).
    Width,
    /// Height (empty: automatic).
    Height,
    /// Space between a layout's children.
    Gap,
    /// Space inside a layout's edge.
    Padding,
    /// A row's equal columns.
    Columns,
    /// A layout's panel title.
    Title,
    /// Text size (empty: the theme's).
    Size,
    /// A label's colour (empty: the theme's).
    Color,
    /// A label's font file.
    Font,
    /// Toggle / slider / progress value.
    Value,
    /// Slider / progress minimum.
    Min,
    /// Slider / progress maximum.
    Max,
    /// Slider step (0: smooth).
    Step,
    /// The document's design width.
    DesignW,
    /// The document's design height.
    DesignH,
    /// The theme's text size.
    TextSize,
    /// The theme's font.
    ThemeFont,
    /// A theme colour ([`THEME_SLOTS`] index).
    Theme(usize),
    /// An image's part of the file: `x, y, w, h` (empty: all of it).
    Region,
    /// An image's nine-slice border (0: none).
    Slice,
    /// The selected animation's name.
    AnimName,
    /// The selected animation's length (empty: to its last key).
    AnimLength,
    /// The animation playhead (seconds).
    AnimTime,
    /// A key's value at the playhead for the chosen property.
    KeyValue,
    /// The entity scene keys go on (`@entity/<name>`).
    SceneEntity,
    /// Style: the fill colour.
    Fill,
    /// Style: the gradient's angle.
    GradientAngle,
    /// Style: the gradient's first colour.
    GradientFrom,
    /// Style: the gradient's last colour.
    GradientTo,
    /// Style: the border's width.
    Border,
    /// Style: the border's colour.
    BorderColor,
    /// Style: the corner radius (one number, or four).
    Radius,
    /// Style: the shadow's offset `x, y`.
    ShadowOffset,
    /// Style: the shadow's blur.
    ShadowBlur,
    /// Style: the shadow's spread.
    ShadowSpread,
    /// Style: the shadow's colour.
    ShadowColor,
    /// Style: the opacity.
    Opacity,
    /// Style: the layer blur.
    Blur,
    /// A path's or line's points: `x,y x,y …`.
    Points,
    /// The entity attribute a widget shows (world and follow placements).
    Bind,
    /// An instance's text override for the `i`th named node of its
    /// component that has text.
    OverrideText(usize),
    /// Placement: the entity (pattern).
    PlaceEntity,
    /// Placement: the attribute entities need.
    PlaceAttribute,
    /// Placement: the offset `x, y, z`.
    PlaceOffset,
    /// Placement: the panel's rotation `x, y, z`.
    PlaceRotation,
    /// Placement: the panel's width in metres.
    PlaceWidth,
    /// Placement: the reach in metres.
    PlaceReach,
    /// Placement: the size over followed entities.
    PlaceScale,
    /// Placement: the pivot `x, y`.
    PlacePivot,
}

/// A UI editor command (from its menus and toolbar).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UiDocAction {
    /// Add a node: into the selected layout, after the selected widget, or
    /// at the top level.
    Add(NodeKind),
    /// Set the selected node's anchor (0: none, else `ANCHORS[i - 1]`).
    Anchor(usize),
    /// Set the selected label's alignment.
    Align(usize),
    /// Preview on `PREVIEWS[i]`.
    Preview(usize),
    /// Show string-table keys as written (0) or in language `i - 1`.
    Language(usize),
    /// Set the selected image's fit (`ImageFit::NAMES[i - 1]`; 0: auto).
    Fit(usize),
    /// Set the selected image's file to the `i`th picture listed.
    PickImage(usize),
    /// Animation commands (the Animation section).
    Anim(UiAnimAction),
    /// Line the selection up (`ALIGN_OPS[i]`).
    AlignNodes(usize),
    /// The selected node's gradient: 0 none, 1 linear, 2 radial.
    Gradient(usize),
    /// Where the document is shown (`PLACEMENT_MODES[i]`).
    Placement(usize),
    /// Insert an instance of component `i`.
    InsertComponent(usize),
    /// The selected instance copies component `i`.
    SetComponent(usize),
    /// Group the selection in a frame.
    Group,
    /// Make the selected node a component (and put an instance there).
    MakeComponent,
    /// Turn the selected instance back into plain nodes.
    Detach,
}

/// What the Animation section's buttons and menus do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UiAnimAction {
    /// Show animation `i`.
    Select(usize),
    /// Add an animation and show it.
    New,
    /// Delete the shown animation.
    Delete,
    /// The property new keys go on (`ANIM_PROPERTIES[i]`).
    Property(usize),
    /// The ease new keys get, and the key at the playhead (`ANIM_EASES[i]`).
    Ease(usize),
}

/// One row of the widget tree.
struct TreeRow {
    path: Vec<usize>,
    depth: usize,
    title: String,
    shown: bool,
    kind: NodeKind,
}

fn tree_rows(doc: &UiDoc) -> Vec<TreeRow> {
    fn walk(nodes: &[UiNode], path: &[usize], shown: bool, out: &mut Vec<TreeRow>) {
        for (i, n) in nodes.iter().enumerate() {
            let mut p = path.to_vec();
            p.push(i);
            let shown = shown && n.visible;
            out.push(TreeRow {
                path: p.clone(),
                depth: path.len(),
                title: n.title_text(),
                shown,
                kind: n.kind,
            });
            walk(&n.children, &p, shown, out);
        }
    }
    let mut out = Vec::new();
    walk(&doc.nodes, &[], true, &mut out);
    out
}

pub(super) fn rgba(c: [f32; 4]) -> Color {
    let f = |v: f32| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    Color::from_rgba(f(c[0]), f(c[1]), f(c[2]), f(c[3])).unwrap_or(Color::BLACK)
}

fn dim(c: [f32; 4]) -> [f32; 4] {
    [c[0] * 0.6, c[1] * 0.6, c[2] * 0.6, c[3]]
}

/// `#rrggbb` (with alpha when it isn't opaque).
#[must_use]
pub fn hex(c: [f32; 4]) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    if c[3] < 0.999 {
        format!(
            "#{:02x}{:02x}{:02x}{:02x}",
            b(c[0]),
            b(c[1]),
            b(c[2]),
            b(c[3])
        )
    } else {
        format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
    }
}

/// A number without trailing zeros.
#[must_use]
pub fn num(v: f32) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.to_string()
    }
}

/// Gives every name in `node` (and below) a `_2`, `_3`… suffix where `doc`
/// already uses it, so a pasted copy doesn't clash.
fn rename_clashes(doc: &UiDoc, node: &mut UiNode) {
    fn walk(n: &mut UiNode, used: &mut std::collections::BTreeMap<String, usize>) {
        if !n.name.is_empty() && used.contains_key(&n.name) {
            let base = n.name.trim_end_matches(|c: char| c.is_ascii_digit());
            let base = base.strip_suffix('_').unwrap_or(base).to_string();
            let mut i = 2;
            while used.contains_key(&format!("{base}_{i}")) {
                i += 1;
            }
            n.name = format!("{base}_{i}");
        }
        if !n.name.is_empty() {
            used.insert(n.name.clone(), 1);
        }
        for c in &mut n.children {
            walk(c, used);
        }
    }
    let mut used = doc.names();
    walk(node, &mut used);
}

/// A widget and theme drawn see-through (an animation's opacity).
fn faded(node: &UiNode, theme: &ThemeColors, a: f32) -> (UiNode, ThemeColors) {
    let fade = |c: [f32; 4]| [c[0], c[1], c[2], c[3] * a];
    let mut n = node.clone();
    let rest = if n.kind == NodeKind::Image {
        [1.0; 4]
    } else {
        theme.text
    };
    n.color = Some(fade(n.color.unwrap_or(rest)));
    if n.kind == NodeKind::Progress && node.color.is_none() {
        n.color = Some(fade(theme.accent));
    }
    let t = ThemeColors {
        text: fade(theme.text),
        text_dim: fade(theme.text_dim),
        panel: fade(theme.panel),
        button: fade(theme.button),
        hover: fade(theme.hover),
        press: fade(theme.press),
        accent: fade(theme.accent),
        on_accent: fade(theme.on_accent),
        track: fade(theme.track),
        border: fade(theme.border),
        focus: fade(theme.focus),
        text_size: theme.text_size,
    };
    (n, t)
}

/// Where Image widgets' files are and the pictures read from them.
struct Pictures<'a> {
    root: &'a std::path::Path,
    cache: &'a mut super::ui_images::UiImages,
}

/// Paints a node's style (version 2) in its box: `default` fills it when
/// the style names no fill (widgets keep their theme colour). `a` is the
/// opacity everything is drawn at; `theme` is already faded by it.
/// Returns whether anything was painted.
#[allow(clippy::too_many_arguments)]
fn paint_style(
    canvas: &mut Canvas,
    node: &UiNode,
    rect: (f32, f32, f32, f32),
    k: f32,
    default: Option<[f32; 4]>,
    theme: &ThemeColors,
    a: f32,
) -> bool {
    let style = node.style.clone().unwrap_or_default();
    if !style.paints() && default.is_none() {
        return false;
    }
    let unfade = |c: [f32; 4]| [c[0], c[1], c[2], (c[3] / a.max(1e-3)).min(1.0)];
    let vs = style.vector(k, default.map(unfade), unfade(theme.border), a);
    let (x, y, w, h) = rect;
    let tris = automata_renderer::vector::tessellate(
        [x, y, w, h],
        &uidoc::node_outline(node, w, h, k),
        &vs,
    );
    canvas.fill_triangles(&tris);
    true
}

/// Draws a whole document at rest (no animations playing), laid out in
/// `size` UI units of `k` pixels each with its top-left at `origin`: the
/// scene view's panels in the world and over entities, and Oberon
/// Studio's canvas. Image widgets' files are found under `root`.
pub fn paint_document(
    canvas: &mut Canvas,
    doc: &UiDoc,
    size: (f32, f32),
    origin: (f32, f32),
    k: f32,
    root: &std::path::Path,
    images: &mut super::ui_images::UiImages,
) {
    let mut view = doc.clone();
    uidoc::for_display(&mut view);
    let frame = uidoc::Frame { scale: k, size };
    let placed = uidoc::layout(&view, &frame);
    let theme = view.theme.resolve();
    let mut pictures = Pictures {
        root,
        cache: images,
    };
    for p in &placed {
        let Some(node) = p.node.as_deref().or_else(|| view.node(&p.path)) else {
            continue;
        };
        let a = p.opacity;
        if a <= 0.004 {
            continue;
        }
        if (a - 1.0).abs() > 1e-6 {
            let (faded, theme) = faded(node, &theme, a);
            draw_node(canvas, p, &faded, &theme, origin, k, &mut pictures, a);
        } else {
            draw_node(canvas, p, node, &theme, origin, k, &mut pictures, 1.0);
        }
    }
}

/// Draws one laid-out node the way the script API does; `a` is its
/// opacity (an animation's times its styles').
#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
fn draw_node(
    canvas: &mut Canvas,
    p: &uidoc::Placed,
    node: &UiNode,
    theme: &ThemeColors,
    origin: (f32, f32),
    k: f32,
    pictures: &mut Pictures<'_>,
    a: f32,
) {
    let [x, y, w, h] = p.rect;
    let (x, y, w, h) = (origin.0 + x * k, origin.1 + y * k, w * k, h * k);
    let styled = node.style.is_some();
    let paint = |canvas: &mut Canvas, default: Option<[f32; 4]>| {
        paint_style(canvas, node, (x, y, w, h), k, default, theme, a)
    };
    let boxed = |canvas: &mut Canvas, x: f32, y: f32, w: f32, h: f32, fill: [f32; 4]| {
        canvas.fill_rect(x, y, w, h, rgba(theme.border));
        canvas.fill_rect(
            x + k,
            y + k,
            (w - 2.0 * k).max(0.0),
            (h - 2.0 * k).max(0.0),
            rgba(fill),
        );
    };
    let center_text =
        |canvas: &mut Canvas, cx: f32, cy: f32, size: f32, text: &str, c: [f32; 4]| {
            let tw = canvas.measure_text(size, text);
            canvas.text(cx - tw / 2.0, cy - size * 0.62, size, text, rgba(c));
        };
    let text_c = if node.enabled {
        theme.text
    } else {
        theme.text_dim
    };
    if !matches!(
        p.kind,
        NodeKind::Column
            | NodeKind::Row
            | NodeKind::Stack
            | NodeKind::Button
            | NodeKind::Progress
            | NodeKind::Frame
            | NodeKind::Rect
            | NodeKind::Ellipse
            | NodeKind::Line
            | NodeKind::Path
    ) && styled
    {
        paint(canvas, None);
    }
    match p.kind {
        NodeKind::Frame => {
            paint(canvas, None);
        }
        NodeKind::Rect | NodeKind::Ellipse | NodeKind::Path => {
            paint(canvas, Some(theme.accent));
        }
        NodeKind::Line => {
            paint(canvas, Some(theme.text));
        }
        NodeKind::Instance => {
            // Missing component: a dashed warning box.
            canvas.fill_rect(
                x,
                y,
                w.max(60.0 * k),
                h.max(30.0 * k),
                rgba([0.6, 0.2, 0.2, 0.25]),
            );
        }
        NodeKind::Column | NodeKind::Row | NodeKind::Stack => {
            let painted = styled && paint(canvas, node.panel.then_some(theme.panel));
            if node.panel && !painted {
                boxed(canvas, x, y, w, h, theme.panel);
            }
            if node.kind != NodeKind::Stack && !node.title.is_empty() {
                let size = theme.text_size * k;
                canvas.text(
                    x + 14.0 * k,
                    y + 10.0 * k - size * 0.12,
                    size,
                    &node.title,
                    rgba(theme.text_dim),
                );
            }
        }
        NodeKind::Label => {
            let size = p.text_size * k;
            let (ax, ay) = p.text_at.unwrap_or((p.rect[0], p.rect[1]));
            let (ax, ay) = (origin.0 + ax * k, origin.1 + ay * k);
            let lines: Vec<&str> = node.text.split('\n').collect();
            #[allow(clippy::cast_precision_loss)]
            let top = ay - size * lines.len() as f32 / 2.0;
            let c = node.color.unwrap_or(theme.text);
            for (i, line) in lines.iter().enumerate() {
                let tw = canvas.measure_text(size, line);
                let lx = match node.align.as_str() {
                    "center" => ax - tw / 2.0,
                    "right" => ax - tw,
                    _ => ax,
                };
                #[allow(clippy::cast_precision_loss)]
                canvas.text(lx, top + i as f32 * size - size * 0.12, size, line, rgba(c));
            }
        }
        NodeKind::Button => {
            let fill = if node.enabled {
                theme.button
            } else {
                dim(theme.button)
            };
            if !(styled && paint(canvas, Some(fill))) {
                boxed(canvas, x, y, w, h, fill);
            }
            let size = node
                .size
                .unwrap_or_else(|| theme.text_size.min(p.rect[3] * 0.5))
                * k;
            center_text(canvas, x + w / 2.0, y + h / 2.0, size, &node.text, text_c);
        }
        NodeKind::Toggle => {
            let size = p.text_size * k;
            let b = size * 1.2;
            canvas.fill_rect(x, y, b, b, rgba(theme.border));
            canvas.fill_rect(x + k, y + k, b - 2.0 * k, b - 2.0 * k, rgba(theme.track));
            if node.value > 0.5 {
                let inner = b * 0.6;
                let accent = if node.enabled {
                    theme.accent
                } else {
                    dim(theme.accent)
                };
                canvas.fill_rect(
                    x + (b - inner) / 2.0,
                    y + (b - inner) / 2.0,
                    inner,
                    inner,
                    rgba(accent),
                );
            }
            canvas.text(
                x + b + size * 0.5,
                y + b / 2.0 - size * 0.62,
                size,
                &node.text,
                rgba(text_c),
            );
        }
        NodeKind::Slider => {
            let span = node.max - node.min;
            let v = node
                .value
                .clamp(node.min.min(node.max), node.max.max(node.min));
            let t = if span.abs() > f32::EPSILON {
                (v - node.min) / span
            } else {
                0.0
            };
            let knob = h * 0.6;
            let cy = y + h / 2.0;
            let track = h / 4.0;
            canvas.fill_rect(x, cy - track / 2.0, w, track, rgba(theme.track));
            let accent = if node.enabled {
                theme.accent
            } else {
                dim(theme.accent)
            };
            let fill = (w - knob) * t + knob / 2.0;
            canvas.fill_rect(x, cy - track / 2.0, fill, track, rgba(accent));
            let kx = x + (w - knob) * t;
            canvas.fill_rect(kx, y, knob, h, rgba(theme.border));
            canvas.fill_rect(kx + k, y + k, knob - 2.0 * k, h - 2.0 * k, rgba(accent));
        }
        NodeKind::Progress => {
            let painted = styled && paint(canvas, Some(theme.track));
            if !painted {
                boxed(canvas, x, y, w, h, theme.track);
            }
            let t = if node.max > 0.0 {
                (node.value / node.max).clamp(0.0, 1.0)
            } else {
                0.0
            };
            if t > 0.0 && painted {
                let st = node.style.clone().unwrap_or_default();
                let inset = 2.0 * k + st.border * k;
                let radii = st.corner_radii().map(|r| (r * k - inset).max(0.0));
                let fill = node.color.unwrap_or(theme.accent);
                let unfaded = [fill[0], fill[1], fill[2], (fill[3] / a.max(1e-3)).min(1.0)];
                let tris = automata_renderer::vector::tessellate(
                    [
                        x + inset,
                        y + inset,
                        ((w - 2.0 * inset) * t).max(0.0),
                        (h - 2.0 * inset).max(0.0),
                    ],
                    &automata_renderer::vector::Outline::Rect { radii },
                    &automata_renderer::vector::VectorStyle {
                        fill: Some(automata_renderer::vector::Paint::Solid(unfaded)),
                        opacity: a,
                        ..Default::default()
                    },
                );
                canvas.fill_triangles(&tris);
            } else if t > 0.0 {
                let fw = (w - 4.0 * k) * t;
                canvas.fill_rect(
                    x + 2.0 * k,
                    y + 2.0 * k,
                    fw,
                    h - 4.0 * k,
                    rgba(node.color.unwrap_or(theme.accent)),
                );
            }
            let text = uidoc::progress_text(&node.text, node.value, node.max);
            if !text.is_empty() {
                let size = node
                    .size
                    .unwrap_or_else(|| theme.text_size.min(p.rect[3] * 0.75))
                    * k;
                center_text(
                    canvas,
                    x + w / 2.0 + k,
                    y + h / 2.0 + k,
                    size,
                    &text,
                    [0.0, 0.0, 0.0, 0.85],
                );
                center_text(canvas, x + w / 2.0, y + h / 2.0, size, &text, theme.text);
            }
        }
        NodeKind::Image => {
            let shown = !node.text.is_empty()
                && pictures
                    .cache
                    .draw(
                        canvas,
                        &pictures.root.join(&node.text),
                        (x, y, w, h),
                        k,
                        (&node.fit, node.region, node.slice),
                        node.color.unwrap_or([1.0; 4]),
                    )
                    .is_ok();
            if !shown {
                let c = rgba([theme.border[0], theme.border[1], theme.border[2], 0.9]);
                canvas.fill_rect(x, y, w, h, rgba([0.0, 0.0, 0.0, 0.25]));
                canvas.stroke_rect(x, y, w, h, c, 1.0);
                canvas.line(x, y, x + w, y + h, c, 1.0);
                canvas.line(x + w, y, x, y + h, c, 1.0);
                if !node.text.is_empty() {
                    let name = node.text.rsplit(['/', '\\']).next().unwrap_or(&node.text);
                    canvas.text_clipped(
                        x + 4.0,
                        y + 4.0,
                        layout::SMALL_SIZE,
                        &format!("{name} (not found)"),
                        color::warn(),
                        w - 8.0,
                    );
                }
            }
        }
        NodeKind::Custom => {
            // The game draws it (on_draw); show its box and who draws it.
            let c = rgba(node.color.unwrap_or(theme.accent));
            canvas.fill_rect(x, y, w, h, rgba([0.0, 0.0, 0.0, 0.2]));
            let dash: f32 = 6.0;
            let mut t = 0.0;
            while t < w {
                let len = dash.min(w - t);
                canvas.fill_rect(x + t, y, len, 1.0, c);
                canvas.fill_rect(x + t, y + h - 1.0, len, 1.0, c);
                t += dash * 2.0;
            }
            let mut t = 0.0;
            while t < h {
                let len = dash.min(h - t);
                canvas.fill_rect(x, y + t, 1.0, len, c);
                canvas.fill_rect(x + w - 1.0, y + t, 1.0, len, c);
                t += dash * 2.0;
            }
            let r = (w.min(h) * 0.22).clamp(4.0, 28.0);
            let (cx, cy) = (x + w / 2.0, y + h / 2.0 - layout::SMALL_SIZE * 0.6);
            canvas.stroke_circle(cx, cy, r, c, 1.5);
            canvas.line(cx, cy, cx + r * 0.7, cy - r * 0.7, c, 1.5);
            let label = if node.name.is_empty() {
                "Custom (name it to draw)".to_string()
            } else {
                format!("on_draw(\"{}\")", node.name)
            };
            let tw = canvas.measure_text(layout::SMALL_SIZE, &label).min(w - 8.0);
            canvas.text_clipped(
                cx - tw / 2.0,
                cy + r + 4.0,
                layout::SMALL_SIZE,
                &label,
                rgba(theme.text_dim),
                w - 8.0,
            );
        }
        NodeKind::Space => {}
    }
}

impl Ui {
    /// Whether the active tab is a UI document shown in the UI editor.
    #[must_use]
    pub fn ui_editor_shown(&self) -> bool {
        self.code
            .current()
            .is_some_and(|t| uidoc::is_ui_doc_path(&t.path) && !self.uied.source.contains(&t.path))
    }

    /// The UI document the editor shows, as last parsed (None while it
    /// doesn't parse or no UI tab is visible).
    #[must_use]
    pub fn ui_editor_doc(&self) -> Option<&UiDoc> {
        if !self.ui_editor_shown() {
            return None;
        }
        match &self.uied.parsed {
            Some((_, Ok(doc))) => Some(doc),
            _ => None,
        }
    }

    /// Selects a node of the visible UI document (`None`: the screen).
    pub fn select_ui_node(&mut self, path: Option<Vec<usize>>) {
        self.uied.selected = path;
    }

    /// Previews the UI document on `PREVIEWS[i]`.
    pub fn set_ui_preview(&mut self, i: usize) {
        self.ui_doc_action(UiDocAction::Preview(i));
    }

    /// Shows string-table keys on the canvas in `language` (`""`: the keys
    /// as written; `None`: the tables' first language).
    pub fn set_ui_language(&mut self, language: Option<&str>) {
        self.uied.language = language.map(str::to_string);
    }

    /// The language the canvas shows keys in (`None`: the keys).
    #[must_use]
    pub fn ui_language(&self) -> Option<String> {
        self.ui_preview_language()
    }

    /// Shows the active UI document as text (`true`) or in the editor.
    pub fn set_ui_source(&mut self, text: bool) {
        let Some(path) = self.code.current().map(|t| t.path.clone()) else {
            return;
        };
        if text {
            self.uied.source.insert(path);
        } else {
            self.uied.source.remove(&path);
        }
        self.uied.drag = None;
    }

    /// Re-parses the tab's text when it changed and keeps the selection
    /// valid.
    fn refresh_ui_doc(&mut self, idx: usize) {
        let tab = &self.code.tabs[idx];
        let text = tab.buf.text();
        if self.uied.parsed.as_ref().map(|(t, _)| t) != Some(&text) {
            let doc = UiDoc::parse_for(&text, &tab.path);
            self.uied.parsed = Some((text, doc));
        }
        if self.uied.selected_for.as_ref() != Some(&tab.path) {
            self.uied.selected_for = Some(tab.path.clone());
            self.uied.selected = None;
            self.uied.tree_scroll = 0.0;
            self.uied.props_scroll = 0.0;
        }
        let valid = match (&self.uied.parsed, &self.uied.selected) {
            (Some((_, Ok(doc))), Some(sel)) => doc.node(sel).is_some(),
            _ => true,
        };
        if !valid {
            self.uied.selected = None;
        }
    }

    /// Changes the visible UI document: `f` edits a copy (and may move the
    /// selection); a real change rewrites the tab's text as one undo step.
    pub fn edit_ui_doc(&mut self, f: impl FnOnce(&mut UiDoc, &mut Option<Vec<usize>>)) {
        let Some(idx) = self.code.active.filter(|_| self.ui_editor_shown()) else {
            return;
        };
        self.refresh_ui_doc(idx);
        let Some((_, Ok(before))) = &self.uied.parsed else {
            return;
        };
        let mut doc = before.clone();
        let mut sel = self.uied.selected.clone();
        f(&mut doc, &mut sel);
        self.uied.selected = sel;
        if doc == *before {
            return;
        }
        let tab = &mut self.code.tabs[idx];
        let text = doc.to_text_for(&tab.path);
        tab.buf.set_text(&text);
        self.uied.parsed = Some((text, Ok(doc)));
    }

    /// Runs a UI editor menu command.
    pub(super) fn ui_doc_action(&mut self, action: UiDocAction) {
        match action {
            UiDocAction::Add(kind) => self.add_ui_node(UiNode::new(kind)),
            UiDocAction::Anchor(i) => {
                let anchor = i
                    .checked_sub(1)
                    .and_then(|i| uidoc::ANCHORS.get(i))
                    .map_or("", |a| a.0)
                    .to_string();
                self.edit_ui_doc(|doc, sel| {
                    if let Some(n) = sel.as_deref().and_then(|p| doc.node_mut(p)) {
                        n.anchor = anchor;
                    }
                });
            }
            UiDocAction::Align(i) => {
                let align = ALIGNS.get(i).copied().unwrap_or("left").to_string();
                self.edit_ui_doc(|doc, sel| {
                    if let Some(n) = sel.as_deref().and_then(|p| doc.node_mut(p)) {
                        n.align = align;
                    }
                });
            }
            UiDocAction::Preview(i) => self.uied.preview = i.min(PREVIEWS.len() - 1),
            UiDocAction::Fit(i) => {
                let fit = i
                    .checked_sub(1)
                    .and_then(|i| automata_renderer::ImageFit::NAMES.get(i))
                    .copied()
                    .unwrap_or("")
                    .to_string();
                self.edit_selected(|n| n.fit = fit);
            }
            UiDocAction::PickImage(i) => {
                if let Some(path) = self.uied.image_choices.get(i).cloned() {
                    self.edit_selected(|n| n.text = path);
                }
            }
            UiDocAction::Anim(a) => self.ui_anim_action(a),
            UiDocAction::AlignNodes(i) => self.align_ui_nodes(i),
            UiDocAction::Group => self.group_ui_nodes(),
            UiDocAction::Gradient(i) => self.edit_selected(|n| {
                let st = n.style.get_or_insert_with(Default::default);
                st.gradient = match i {
                    0 => None,
                    _ => {
                        let mut g = st.gradient.clone().unwrap_or_else(|| uidoc::UiGradient {
                            kind: String::new(),
                            angle: 180.0,
                            stops: vec![
                                uidoc::UiStop {
                                    position: 0.0,
                                    color: st.fill.unwrap_or([0.36, 0.55, 1.0, 1.0]),
                                },
                                uidoc::UiStop {
                                    position: 1.0,
                                    color: [0.6, 0.3, 0.95, 1.0],
                                },
                            ],
                        });
                        g.kind = if i == 2 {
                            "radial".into()
                        } else {
                            String::new()
                        };
                        Some(g)
                    }
                };
            }),
            UiDocAction::Placement(i) => {
                let mode = uidoc::PLACEMENT_MODES.get(i).copied().unwrap_or("screen");
                self.edit_ui_doc(|doc, _| {
                    if mode == "screen" {
                        doc.placement = None;
                    } else {
                        let p = doc.placement.get_or_insert_with(Default::default);
                        p.mode = mode.to_string();
                        if mode == "world" && p.width <= 0.0 {
                            p.width = 2.0;
                        }
                        if mode == "follow" && p.offset.iter().all(|v| *v == 0.0) {
                            p.offset = [0.0, 2.2, 0.0];
                        }
                    }
                });
            }
            UiDocAction::InsertComponent(i) => {
                let Some(name) = self
                    .ui_editor_doc()
                    .and_then(|d| d.components.get(i))
                    .map(|c| c.name.clone())
                else {
                    return;
                };
                let mut n = UiNode::new(NodeKind::Instance);
                n.name = name.to_lowercase().replace(' ', "_");
                n.component = name;
                self.add_ui_node(n);
            }
            UiDocAction::SetComponent(i) => {
                let Some(name) = self
                    .ui_editor_doc()
                    .and_then(|d| d.components.get(i))
                    .map(|c| c.name.clone())
                else {
                    return;
                };
                self.edit_selected(|n| n.component = name);
            }
            UiDocAction::MakeComponent => self.make_ui_component(),
            UiDocAction::Detach => self.detach_ui_instance(),
            UiDocAction::Language(i) => {
                self.uied.language = Some(
                    i.checked_sub(1)
                        .and_then(|l| self.strings.table.languages.get(l).cloned())
                        .unwrap_or_default(),
                );
            }
        }
    }

    /// Adds `node` into the selected layout, after the selected widget, or
    /// (nothing selected) at the top level, centred; selects it.
    fn add_ui_node(&mut self, mut node: UiNode) {
        self.uied.multi.clear();
        self.edit_ui_doc(|doc, sel| {
            rename_clashes(doc, &mut node);
            let into_layout = sel
                .as_deref()
                .and_then(|p| doc.node(p))
                .is_some_and(|n| n.kind.is_layout());
            let path = match sel.clone() {
                Some(p) if into_layout => {
                    let parent = doc.node_mut(&p).expect("checked");
                    parent.children.push(node);
                    let mut p = p;
                    p.push(parent.children.len() - 1);
                    p
                }
                Some(p) => {
                    if p.len() == 1 && node.anchor.is_empty() {
                        node.anchor = "center".into();
                    }
                    let Some((list, i)) = doc.siblings_mut(&p) else {
                        return;
                    };
                    list.insert(i + 1, node);
                    let mut p = p;
                    *p.last_mut().expect("non-empty") += 1;
                    p
                }
                None => {
                    if node.anchor.is_empty() {
                        node.anchor = "center".into();
                    }
                    doc.nodes.push(node);
                    vec![doc.nodes.len() - 1]
                }
            };
            *sel = Some(path);
        });
    }

    fn delete_ui_node(&mut self) {
        if !self.uied.multi.is_empty() {
            let Some(doc) = self.ui_editor_doc() else {
                return;
            };
            let mut paths = self.ui_selection(doc);
            // Deepest and last first, so earlier paths stay right; skip
            // nodes inside other selected ones.
            paths.sort();
            paths.dedup();
            let all = paths.clone();
            paths.retain(|p| !all.iter().any(|q| q != p && p.starts_with(q)));
            paths.reverse();
            self.uied.multi.clear();
            self.edit_ui_doc(|doc, sel| {
                for p in &paths {
                    if let Some((list, i)) = doc.siblings_mut(p) {
                        list.remove(i);
                    }
                }
                *sel = None;
            });
            return;
        }
        self.edit_ui_doc(|doc, sel| {
            let Some(p) = sel.clone() else {
                return;
            };
            let Some((list, i)) = doc.siblings_mut(&p) else {
                return;
            };
            list.remove(i);
            // Select the next sibling, else the previous, else the parent.
            *sel = if i < list.len() {
                Some(p)
            } else if i > 0 {
                let mut p = p;
                *p.last_mut().expect("non-empty") -= 1;
                Some(p)
            } else {
                Some(p[..p.len() - 1].to_vec()).filter(|p| !p.is_empty())
            };
        });
    }

    fn move_ui_node(&mut self, down: bool) {
        self.uied.multi.clear();
        self.edit_ui_doc(|doc, sel| {
            let Some(p) = sel.clone() else {
                return;
            };
            let Some((list, i)) = doc.siblings_mut(&p) else {
                return;
            };
            let j = if down { i + 1 } else { i.wrapping_sub(1) };
            if j >= list.len() {
                return;
            }
            list.swap(i, j);
            let mut p = p;
            *p.last_mut().expect("non-empty") = j;
            *sel = Some(p);
        });
    }

    fn selected_ui_node(&self) -> Option<UiNode> {
        let doc = self.ui_editor_doc()?;
        doc.node(self.uied.selected.as_deref()?).cloned()
    }

    /// Moves the selected freely placed nodes (top level, or in a frame)
    /// by their margins (arrow keys).
    fn nudge_ui_node(&mut self, dx: f32, dy: f32) {
        let Some(doc) = self.ui_editor_doc() else {
            return;
        };
        let paths: Vec<Vec<usize>> = self
            .ui_selection(doc)
            .into_iter()
            .filter(|p| is_free(doc, p))
            .collect();
        self.edit_ui_doc(|doc, _| {
            for p in &paths {
                let Some(n) = doc.node_mut(p) else {
                    continue;
                };
                let (sx, sy) = margin_signs(&n.anchor);
                n.x += dx * sx;
                n.y += dy * sy;
            }
        });
    }

    /// Copies the selected node's style (Ctrl+Alt+C).
    fn copy_ui_style(&mut self) {
        if let Some(n) = self.selected_ui_node() {
            self.uied.style_clipboard = Some(n.style);
        }
    }

    /// Gives every selected node the copied style (Ctrl+Alt+V).
    fn paste_ui_style(&mut self) {
        let Some(style) = self.uied.style_clipboard.clone() else {
            return;
        };
        let Some(doc) = self.ui_editor_doc() else {
            return;
        };
        let paths = self.ui_selection(doc);
        self.edit_ui_doc(|doc, _| {
            for p in &paths {
                if let Some(n) = doc.node_mut(p) {
                    n.style.clone_from(&style);
                }
            }
        });
    }

    /// Selects every node at the selected one's level (Ctrl+A): the top
    /// level, or the children of its parent.
    fn select_all_ui(&mut self) {
        let Some(doc) = self.ui_editor_doc() else {
            return;
        };
        let parent: Vec<usize> = self
            .uied
            .selected
            .as_deref()
            .and_then(|p| p.split_last())
            .map(|(_, up)| up.to_vec())
            .unwrap_or_default();
        let count = if parent.is_empty() {
            doc.nodes.len()
        } else {
            doc.node(&parent).map_or(0, |n| n.children.len())
        };
        let mut all = (0..count).map(|i| {
            let mut p = parent.clone();
            p.push(i);
            p
        });
        self.uied.selected = all.next();
        self.uied.multi = all.collect();
    }

    /// Wraps the selected nodes of one level in a new frame (Ctrl+G): the
    /// frame takes their bounds and they keep their places inside it.
    fn group_ui_nodes(&mut self) {
        let Some(doc) = self.ui_editor_doc() else {
            return;
        };
        let (pw, ph, _) = PREVIEWS[self.uied.preview.min(PREVIEWS.len() - 1)];
        let frame = uidoc::Frame::new(doc, (pw, ph));
        let placed = uidoc::layout(doc, &frame);
        let mut paths: Vec<Vec<usize>> = self
            .ui_selection(doc)
            .into_iter()
            .filter(|p| is_free(doc, p))
            .collect();
        let Some(first) = paths.first().cloned() else {
            return;
        };
        let parent = first[..first.len() - 1].to_vec();
        paths.retain(|p| p[..p.len() - 1] == parent[..]);
        paths.sort();
        let rects: Vec<[f32; 4]> = paths
            .iter()
            .filter_map(|p| placed.iter().find(|q| &q.path == p).map(|q| q.rect))
            .collect();
        if rects.len() != paths.len() {
            return;
        }
        let x0 = rects.iter().map(|r| r[0]).fold(f32::MAX, f32::min);
        let y0 = rects.iter().map(|r| r[1]).fold(f32::MAX, f32::min);
        let x1 = rects.iter().map(|r| r[0] + r[2]).fold(f32::MIN, f32::max);
        let y1 = rects.iter().map(|r| r[1] + r[3]).fold(f32::MIN, f32::max);
        // Where the parent's box starts (a frame's top-left), to keep the
        // group where its nodes were.
        let origin = if parent.is_empty() {
            (0.0, 0.0)
        } else {
            placed
                .iter()
                .find(|q| q.path == parent)
                .map_or((0.0, 0.0), |q| (q.rect[0], q.rect[1]))
        };
        self.uied.multi.clear();
        self.edit_ui_doc(|doc, sel| {
            let mut group = UiNode::new(NodeKind::Frame);
            group.style = None;
            group.x = (x0 - origin.0).round();
            group.y = (y0 - origin.1).round();
            group.width = Some((x1 - x0).round().max(1.0));
            group.height = Some((y1 - y0).round().max(1.0));
            let mut taken = Vec::new();
            for (p, r) in paths.iter().zip(&rects).rev() {
                let Some((list, i)) = doc.siblings_mut(p) else {
                    return;
                };
                let mut n = list.remove(i);
                n.anchor.clear();
                n.x = (r[0] - x0).round();
                n.y = (r[1] - y0).round();
                taken.push(n);
            }
            taken.reverse();
            group.children = taken;
            rename_clashes(doc, &mut group);
            let at = paths[0][paths[0].len() - 1];
            let list = if parent.is_empty() {
                &mut doc.nodes
            } else {
                match doc.node_mut(&parent) {
                    Some(n) => &mut n.children,
                    None => return,
                }
            };
            let at = at.min(list.len());
            list.insert(at, group);
            let mut p = parent.clone();
            p.push(at);
            *sel = Some(p);
        });
    }

    /// Turns the selected node into a component named after it, and puts
    /// an instance of it where it was.
    fn make_ui_component(&mut self) {
        self.uied.multi.clear();
        self.edit_ui_doc(|doc, sel| {
            let Some(path) = sel.clone() else {
                return;
            };
            let Some(node) = doc.node(&path).cloned() else {
                return;
            };
            if node.kind == NodeKind::Instance {
                return;
            }
            let base = if node.name.is_empty() {
                node.kind.label().to_string()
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
            doc.components.push(uidoc::UiComponent { name, node: root });
            if let Some(n) = doc.node_mut(&path) {
                *n = inst;
            }
        });
    }

    /// Turns the selected instance into the nodes it shows.
    fn detach_ui_instance(&mut self) {
        self.edit_ui_doc(|doc, sel| {
            let Some(path) = sel.clone() else {
                return;
            };
            let Some(node) = doc.node(&path).filter(|n| n.kind == NodeKind::Instance) else {
                return;
            };
            let Some(resolved) = uidoc::resolve_instance(node, &doc.components) else {
                return;
            };
            if let Some(n) = doc.node_mut(&path) {
                *n = resolved;
            }
        });
    }

    /// Lines the selected nodes up (`how`: an [`ALIGN_OPS`] index): with
    /// two or more, by their bounds; with one, in its parent's box (the
    /// screen, or a frame).
    fn align_ui_nodes(&mut self, how: usize) {
        let Some(doc) = self.ui_editor_doc() else {
            return;
        };
        let (pw, ph, _) = PREVIEWS[self.uied.preview.min(PREVIEWS.len() - 1)];
        let frame = uidoc::Frame::new(doc, (pw, ph));
        let placed = uidoc::layout(doc, &frame);
        let paths: Vec<Vec<usize>> = self
            .ui_selection(doc)
            .into_iter()
            .filter(|p| is_free(doc, p))
            .collect();
        let boxes: Vec<(Vec<usize>, [f32; 4])> = paths
            .iter()
            .filter_map(|p| {
                placed
                    .iter()
                    .find(|q| &q.path == p)
                    .map(|q| (p.clone(), q.rect))
            })
            .collect();
        if boxes.is_empty() {
            return;
        }
        let bounds = if boxes.len() == 1 {
            let p = &boxes[0].0;
            let up = &p[..p.len() - 1];
            if up.is_empty() {
                [0.0, 0.0, frame.size.0, frame.size.1]
            } else {
                placed
                    .iter()
                    .find(|q| q.path == up)
                    .map_or([0.0, 0.0, frame.size.0, frame.size.1], |q| q.rect)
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
        self.edit_ui_doc(|doc, _| {
            for (p, (dx, dy)) in &moves {
                if let Some(n) = doc.node_mut(p) {
                    let (sx, sy) = margin_signs(&n.anchor);
                    n.x = (n.x + dx * sx).round();
                    n.y = (n.y + dy * sy).round();
                }
            }
        });
    }

    /// A key while the UI editor has the keyboard; false for keys it
    /// leaves to the app (Ctrl+P, F1, …).
    pub(super) fn ui_editor_key(&mut self, key: Key, m: Mods) -> bool {
        let step = if m.shift { 10.0 } else { 1.0 };
        match (key, m.ctrl) {
            // Saving, undo and closing work on the file's text.
            (Key::Char('s' | 'z' | 'y' | 'w'), true) => self.code.key(key, m),
            (Key::Char('c'), true) if m.alt => {
                self.copy_ui_style();
                true
            }
            (Key::Char('v'), true) if m.alt => {
                self.paste_ui_style();
                true
            }
            (Key::Char('a'), true) => {
                self.select_all_ui();
                true
            }
            (Key::Char('g'), true) => {
                self.group_ui_nodes();
                true
            }
            (Key::Char('0'), true) => {
                self.uied.zoom = 1.0;
                self.uied.pan = (0.0, 0.0);
                true
            }
            (Key::Char('=' | '+'), true) => {
                self.uied.zoom = (self.uied.zoom.max(0.1) * 1.25).min(ZOOM.1);
                true
            }
            (Key::Char('-'), true) => {
                self.uied.zoom = (self.uied.zoom.max(0.1) / 1.25).max(ZOOM.0);
                true
            }
            (Key::Char('d'), true) => {
                if let Some(n) = self.selected_ui_node() {
                    if self.uied.selected.as_ref().is_some_and(|p| !p.is_empty()) {
                        self.add_ui_node(n);
                    }
                }
                true
            }
            (Key::Char('c' | 'x'), true) => {
                if let Some(n) = self.selected_ui_node() {
                    self.uied.clipboard = Some(n);
                    if key == Key::Char('x') {
                        self.delete_ui_node();
                    }
                }
                true
            }
            (Key::Char('v'), true) => {
                if let Some(n) = self.uied.clipboard.clone() {
                    self.add_ui_node(n);
                }
                true
            }
            (Key::Delete | Key::Backspace, false) => {
                self.delete_ui_node();
                true
            }
            (Key::Escape, false) => {
                self.uied.selected = None;
                self.uied.multi.clear();
                true
            }
            (Key::Up | Key::Down, false) if m.alt => {
                self.move_ui_node(key == Key::Down);
                true
            }
            (Key::Left, false) => {
                self.nudge_ui_node(-step, 0.0);
                true
            }
            (Key::Right, false) => {
                self.nudge_ui_node(step, 0.0);
                true
            }
            (Key::Up, false) => {
                self.nudge_ui_node(0.0, -step);
                true
            }
            (Key::Down, false) => {
                self.nudge_ui_node(0.0, step);
                true
            }
            (Key::Tab, false) => {
                self.cycle_ui_selection(!m.shift);
                true
            }
            (_, true) => false,
            _ => !matches!(key, Key::F3 | Key::F4 | Key::F12),
        }
    }

    /// Tab / Shift+Tab: the next or previous widget in the tree.
    fn cycle_ui_selection(&mut self, forward: bool) {
        let Some(doc) = self.ui_editor_doc() else {
            return;
        };
        let rows = tree_rows(doc);
        if rows.is_empty() {
            return;
        }
        let at = self
            .uied
            .selected
            .as_ref()
            .and_then(|s| rows.iter().position(|r| &r.path == s));
        let n = rows.len();
        let i = match (at, forward) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
        };
        self.uied.selected = Some(rows[i].path.clone());
    }

    /// Applies a typed property.
    pub(super) fn commit_ui_prop(&mut self, prop: UiProp, text: &str) {
        let raw = text.to_string();
        let trimmed = text.trim().to_string();
        let number = super::eval_number(&trimmed);
        if matches!(
            prop,
            UiProp::AnimName
                | UiProp::AnimLength
                | UiProp::AnimTime
                | UiProp::KeyValue
                | UiProp::SceneEntity
        ) {
            self.commit_ui_anim_prop(prop, &trimmed);
            return;
        }
        if is_v2_prop(prop) {
            self.commit_v2_prop(prop, &trimmed);
            return;
        }
        let region = if prop == UiProp::Region && !trimmed.is_empty() {
            let parts: Vec<Option<f32>> = trimmed
                .split([',', ' '])
                .filter(|p| !p.is_empty())
                .map(super::eval_number)
                .collect();
            match parts.as_slice() {
                [Some(a), Some(b), Some(c), Some(d)] if *c > 0.0 && *d > 0.0 => {
                    Some([*a, *b, *c, *d])
                }
                _ => {
                    self.log(
                        LogLevel::Warn,
                        format!(
                            "\u{201c}{trimmed}\u{201d} isn't a region: x, y, width, height in the picture's pixels"
                        ),
                    );
                    return;
                }
            }
        } else {
            None
        };
        let wants_number = !matches!(
            prop,
            UiProp::Name
                | UiProp::Text
                | UiProp::Title
                | UiProp::Font
                | UiProp::ThemeFont
                | UiProp::Region
        ) && !matches!(prop, UiProp::Color | UiProp::Theme(_));
        let optional = matches!(
            prop,
            UiProp::Width | UiProp::Height | UiProp::Size | UiProp::TextSize
        );
        if wants_number && number.is_none() && !(optional && trimmed.is_empty()) {
            self.log(
                LogLevel::Warn,
                format!("\u{201c}{trimmed}\u{201d} isn't a number"),
            );
            return;
        }
        let colour = match prop {
            UiProp::Color | UiProp::Theme(_) if !trimmed.is_empty() => {
                let Some(c) = super::picker::parse_hex(&trimmed) else {
                    self.log(
                        LogLevel::Warn,
                        format!("\u{201c}{trimmed}\u{201d} isn't a colour: try #ff8800"),
                    );
                    return;
                };
                Some(c)
            }
            _ => None,
        };
        let v = number.unwrap_or(0.0);
        let opt = number.filter(|v| *v > 0.0);
        self.edit_ui_doc(|doc, sel| {
            match prop {
                UiProp::DesignW => doc.design_size.0 = v.max(1.0),
                UiProp::DesignH => doc.design_size.1 = v.max(1.0),
                UiProp::TextSize => doc.theme.text_size = opt,
                UiProp::ThemeFont => {
                    doc.theme.font = Some(trimmed.clone()).filter(|f| !f.is_empty());
                }
                UiProp::Theme(i) => {
                    if let Some(slot) = THEME_SLOTS.get(i).and_then(|s| doc.theme.slot_mut(s)) {
                        *slot = colour;
                    }
                }
                _ => {}
            }
            let Some(n) = sel.as_deref().and_then(|p| doc.node_mut(p)) else {
                return;
            };
            match prop {
                UiProp::Name => n.name.clone_from(&trimmed),
                UiProp::Text => n.text = raw.replace("\\n", "\n"),
                UiProp::Title => n.title.clone_from(&raw),
                UiProp::Font => n.font.clone_from(&trimmed),
                UiProp::X => n.x = v,
                UiProp::Y => n.y = v,
                UiProp::Width => n.width = opt,
                UiProp::Height => n.height = opt,
                UiProp::Gap => n.gap = v.max(0.0),
                UiProp::Padding => n.padding = v.max(0.0),
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                UiProp::Columns => n.columns = v.clamp(0.0, 64.0).round() as u32,
                UiProp::Size => n.size = opt,
                UiProp::Color => n.color = colour,
                UiProp::Value => n.value = v,
                UiProp::Min => n.min = v,
                UiProp::Max => n.max = v,
                UiProp::Step => n.step = v.max(0.0),
                UiProp::Region => n.region = region,
                UiProp::Slice => n.slice = v.max(0.0),
                // The screen's, the theme's, the animations' and the
                // style's are set elsewhere.
                _ => {}
            }
        });
    }

    // ----- drawing ---------------------------------------------------------

    /// The UI editor in the center area.
    pub(super) fn ui_doc_view(&mut self, canvas: &mut Canvas, rect: Rect, idx: usize) {
        self.code.check_disk();
        self.drain_code_events();
        canvas.fill_rect(rect.x, rect.y, rect.w, rect.h, color::background());
        if self.p.pressed {
            self.code.focused = rect.contains(self.p.x, self.p.y);
        }
        if idx >= self.code.tabs.len() {
            return;
        }
        self.refresh_ui_doc(idx);
        let path = self.code.tabs[idx].path.clone();
        let parsed = self.uied.parsed.as_ref().map(|(_, d)| d.clone());
        let toolbar = Rect::new(rect.x, rect.y, rect.w, TOOLBAR_H);
        let status = Rect::new(rect.x, rect.y + rect.h - STATUS_H, rect.w, STATUS_H);
        let body = Rect::new(
            rect.x,
            toolbar.y + toolbar.h,
            rect.w,
            (status.y - toolbar.y - toolbar.h).max(0.0),
        );
        let screen = uidoc::screen_name(&path);
        match parsed {
            Some(Ok(doc)) => {
                self.ui_toolbar(canvas, toolbar, &doc, &screen);
                let (tw, pw) = if body.w < 980.0 {
                    (170.0, 250.0)
                } else {
                    (210.0, 280.0)
                };
                let tree = Rect::new(body.x, body.y, tw, body.h);
                let props = Rect::new(body.x + body.w - pw, body.y, pw, body.h);
                let area = Rect::new(tree.x + tw, body.y, (body.w - tw - pw).max(0.0), body.h);
                self.ui_canvas(canvas, area, &doc);
                self.ui_tree(canvas, tree, &doc);
                self.ui_props(canvas, props, &doc, &screen);
                self.ui_status(canvas, status, &doc, &screen, idx);
            }
            Some(Err(e)) => {
                self.ui_broken(canvas, body, &e);
                canvas.fill_rect(status.x, status.y, status.w, status.h, color::surface());
            }
            None => {}
        }
    }

    fn ui_toolbar(&mut self, canvas: &mut Canvas, r: Rect, doc: &UiDoc, screen: &str) {
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::surface());
        canvas.fill_rect(r.x, r.y + r.h - 1.0, r.w, 1.0, color::border());
        let y = r.y + 5.0;
        let h = r.h - 10.0;
        let mut x = r.x + 8.0;
        let add = Rect::new(x, y, 80.0, h);
        let clicked = self.button(canvas, add, "+ Add     ", ButtonStyle::Accent);
        menu_caret(canvas, add, color::on_accent());
        if clicked {
            let items = NodeKind::ALL
                .iter()
                .map(|&k| MenuItem::ui(k.label(), "", UiAction::UiDoc(UiDocAction::Add(k)), true))
                .collect();
            self.open_menu(add.x, add.y + add.h + 2.0, items);
        }
        x += add.w + 6.0;
        let has = self.uied.selected.is_some();
        // Quick shape tools.
        for (glyph, kind) in [
            ("▢", NodeKind::Frame),
            ("■", NodeKind::Rect),
            ("●", NodeKind::Ellipse),
            ("╱", NodeKind::Line),
            ("▲", NodeKind::Path),
            ("T", NodeKind::Label),
        ] {
            let b = Rect::new(x, y, 26.0, h);
            if self.button(canvas, b, glyph, ButtonStyle::Ghost) {
                let mut n = UiNode::new(kind);
                if kind == NodeKind::Label {
                    n.text = "Text".into();
                }
                // Shapes go on the screen (or into the selected frame),
                // not into a layout's flow.
                let into_frame = self
                    .uied
                    .selected
                    .as_deref()
                    .and_then(|p| doc.node(p))
                    .is_some_and(|s| s.kind == NodeKind::Frame);
                if !into_frame {
                    self.uied.selected = None;
                }
                self.add_ui_node(n);
            }
            x += 27.0;
        }
        x += 6.0;
        let ab = Rect::new(x, y, 62.0, h);
        let style = if has {
            ButtonStyle::Normal
        } else {
            ButtonStyle::Disabled
        };
        let clicked = self.button(canvas, ab, "Align     ", style);
        menu_caret(canvas, ab, color::text_dim());
        if clicked && has {
            let mut items: Vec<MenuItem> = ALIGN_OPS
                .iter()
                .enumerate()
                .map(|(i, (l, hint))| {
                    MenuItem::ui(*l, hint, UiAction::UiDoc(UiDocAction::AlignNodes(i)), true)
                })
                .collect();
            items.push(MenuItem::ui(
                "Group in a frame",
                "Ctrl+G",
                UiAction::UiDoc(UiDocAction::Group),
                true,
            ));
            self.open_menu(ab.x, ab.y + ab.h + 2.0, items);
        }
        x += ab.w + 4.0;
        for (label, w) in [
            ("Duplicate", 78.0),
            ("Delete", 62.0),
            ("Up", 36.0),
            ("Down", 48.0),
        ] {
            let b = Rect::new(x, y, w, h);
            if self.button(canvas, b, label, style) {
                match label {
                    "Duplicate" => {
                        if let Some(n) = self.selected_ui_node() {
                            self.add_ui_node(n);
                        }
                    }
                    "Delete" => self.delete_ui_node(),
                    "Up" => self.move_ui_node(false),
                    _ => self.move_ui_node(true),
                }
            }
            x += w + 4.0;
        }
        x += 10.0;
        let preview = PREVIEWS[self.uied.preview.min(PREVIEWS.len() - 1)];
        let label = format!("Preview {}", preview.2);
        let pwid = canvas.measure_text(layout::FONT_SIZE, &label) + 40.0;
        let pb = Rect::new(x, y, pwid, h);
        let clicked = self.button(canvas, pb, &format!("{label}     "), ButtonStyle::Ghost);
        menu_caret(canvas, pb, color::text_dim());
        if clicked {
            let items = PREVIEWS
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let mark = if i == self.uied.preview {
                        "✓ "
                    } else {
                        "   "
                    };
                    MenuItem::ui(
                        format!("{mark}{}", p.2),
                        "",
                        UiAction::UiDoc(UiDocAction::Preview(i)),
                        true,
                    )
                })
                .collect();
            self.open_menu(pb.x, pb.y + pb.h + 2.0, items);
        }
        // The language keys show in, when the project has string tables.
        let mut left_end = pb.x + pb.w;
        if !self.strings.table.languages.is_empty() {
            let shown = self.ui_preview_language();
            // Language names in their own script: Persian or Arabic ones
            // are joined and put in drawing order.
            let name = match &shown {
                Some(l) => automata_renderer::bidi::visual(self.strings.table.name(l)),
                None => "Keys".to_string(),
            };
            let label = format!("Text {name}");
            let lw = canvas.measure_text(layout::FONT_SIZE, &label) + 40.0;
            let lb = Rect::new(left_end + 6.0, y, lw, h);
            let clicked = self.button(canvas, lb, &format!("{label}     "), ButtonStyle::Ghost);
            menu_caret(canvas, lb, color::text_dim());
            if clicked {
                let mark = |on: bool| if on { "✓ " } else { "   " };
                let table = &self.strings.table;
                let mut items = vec![MenuItem::ui(
                    format!("{}Keys (as written)", mark(shown.is_none())),
                    "",
                    UiAction::UiDoc(UiDocAction::Language(0)),
                    true,
                )];
                for (i, code) in table.languages.iter().enumerate() {
                    let on = shown.as_deref() == Some(code.as_str());
                    items.push(MenuItem::ui(
                        format!(
                            "{}{} ({code})",
                            mark(on),
                            automata_renderer::bidi::visual(table.name(code))
                        ),
                        "",
                        UiAction::UiDoc(UiDocAction::Language(i + 1)),
                        true,
                    ));
                }
                self.open_menu(lb.x, lb.y + lb.h + 2.0, items);
            }
            left_end = lb.x + lb.w;
        }
        // Right: how scripts reach it, and the text view.
        let tb = Rect::new(r.x + r.w - 104.0, y, 96.0, h);
        if self.button(canvas, tb, "Edit as Text", ButtonStyle::Ghost) {
            self.set_ui_source(true);
        }
        let kind = if doc.hud { "HUD" } else { "screen" };
        let hint = format!("{kind} · ctx.ui.screen(\"{screen}\")");
        let hw = canvas.measure_text(layout::SMALL_SIZE, &hint);
        if tb.x - hw - 16.0 > left_end {
            canvas.text(
                tb.x - hw - 12.0,
                r.y + (r.h - layout::SMALL_SIZE) / 2.0 - 1.0,
                layout::SMALL_SIZE,
                &hint,
                color::text_dim(),
            );
        }
    }

    /// The language the canvas shows string-table keys in, or `None` for
    /// the keys as written (also when the project has no string tables).
    fn ui_preview_language(&self) -> Option<String> {
        let languages = &self.strings.table.languages;
        match self.uied.language.as_deref() {
            Some("") => None,
            Some(l) if self.strings.table.language_index(l).is_some() => Some(l.to_string()),
            _ => languages.first().cloned(),
        }
    }

    /// The canvas: the preview screen with the document drawn on it; click
    /// selects, dragging a top-level node moves it.
    #[allow(clippy::too_many_lines)]
    fn ui_canvas(&mut self, canvas: &mut Canvas, area: Rect, doc: &UiDoc) {
        canvas.fill_rect(area.x, area.y, area.w, area.h, color::viewport_bg());
        let (pw, ph, label) = PREVIEWS[self.uied.preview.min(PREVIEWS.len() - 1)];
        let fit = ((area.w - 40.0) / pw).min((area.h - 56.0) / ph).max(0.01);
        let zoom = if self.uied.zoom > 0.0 {
            self.uied.zoom
        } else {
            1.0
        };
        let view_k = fit * zoom;
        let centre = (area.x + area.w / 2.0, area.y + 14.0 + area.h / 2.0);
        let screen = Rect::new(
            (centre.0 - pw * view_k / 2.0 + self.uied.pan.0).round(),
            (centre.1 - ph * view_k / 2.0 + self.uied.pan.1).round(),
            pw * view_k,
            ph * view_k,
        );
        let frame = uidoc::Frame::new(doc, (pw, ph));
        let k = view_k * frame.scale;
        let free_drag = self.p.alt;

        // A live drag shows the nodes where they will land.
        let mut view = doc.clone();
        if let Some(d) = &self.uied.drag {
            if d.moved {
                let pointer = (self.p.x, self.p.y);
                match d.mode {
                    DragMode::Move => {
                        let (dx, dy) = d.delta(pointer, free_drag).0;
                        let (mx, my) = d.margin(pointer, free_drag);
                        if let Some(n) = view.node_mut(&d.path) {
                            n.x = mx;
                            n.y = my;
                        }
                        for (path, from, sign) in &d.others {
                            if let Some(n) = view.node_mut(path) {
                                n.x = from.0 + dx * sign.0;
                                n.y = from.1 + dy * sign.1;
                            }
                        }
                    }
                    DragMode::Resize { right, bottom, .. } => {
                        let (sw, sh) = d.size(pointer);
                        if let Some(n) = view.node_mut(&d.path) {
                            if right {
                                n.width = Some(sw);
                            }
                            if bottom {
                                n.height = Some(sh);
                            }
                        }
                    }
                    DragMode::Point(i) => {
                        let (dx, dy) = d.delta(pointer, true).0;
                        if let Some(pt) = view.node_mut(&d.path).and_then(|n| n.points.get_mut(i)) {
                            *pt = (d.from.0 + dx, d.from.1 + dy);
                        }
                    }
                    DragMode::Reorder => {}
                }
            }
        }
        if let Some(lang) = self.ui_preview_language() {
            uidoc::translate(&mut view, &self.strings.table, &lang);
        }
        uidoc::for_display(&mut view);
        let moves = self.anim_preview(&mut view);
        let mut placed = uidoc::layout(&view, &frame);
        let alpha = moves.map_or_else(Default::default, |fx| {
            let middle = (frame.size.0 / 2.0, frame.size.1 / 2.0);
            anim::place_fx(&mut placed, &view, &fx, middle)
        });
        let theme = view.theme.resolve();

        let area_clip = canvas.set_clip(Some((area.x, area.y, area.w, area.h)));
        // The game's backdrop: a dim gradient so panels read as overlays.
        canvas.fill_rect(
            screen.x,
            screen.y,
            screen.w,
            screen.h,
            Color::from_rgba8(44, 52, 62, 255),
        );
        canvas.fill_rect(
            screen.x,
            screen.y + screen.h * 0.62,
            screen.w,
            screen.h * 0.38,
            Color::from_rgba8(36, 40, 44, 255),
        );
        let sx0 = screen.x.max(area.x);
        let sy0 = screen.y.max(area.y);
        let sx1 = (screen.x + screen.w).min(area.x + area.w);
        let sy1 = (screen.y + screen.h).min(area.y + area.h);
        let screen_clip = Rect::new(sx0, sy0, (sx1 - sx0).max(0.0), (sy1 - sy0).max(0.0));
        canvas.set_clip(Some((
            screen_clip.x,
            screen_clip.y,
            screen_clip.w,
            screen_clip.h,
        )));
        let mut pictures = Pictures {
            root: &self.project_root,
            cache: &mut self.uied.images,
        };
        for p in &placed {
            let Some(node) = p.node.as_deref().or_else(|| view.node(&p.path)) else {
                continue;
            };
            let a = alpha.get(&p.path).copied().unwrap_or(1.0) * p.opacity;
            if a <= 0.004 {
                continue;
            }
            if (a - 1.0).abs() > 1e-6 {
                let (faded, theme) = faded(node, &theme, a);
                draw_node(
                    canvas,
                    p,
                    &faded,
                    &theme,
                    (screen.x, screen.y),
                    k,
                    &mut pictures,
                    a,
                );
            } else {
                draw_node(
                    canvas,
                    p,
                    node,
                    &theme,
                    (screen.x, screen.y),
                    k,
                    &mut pictures,
                    1.0,
                );
            }
        }
        let rect_of = |p: &uidoc::Placed| {
            Rect::new(
                screen.x + p.rect[0] * k,
                screen.y + p.rect[1] * k,
                p.rect[2] * k,
                p.rect[3] * k,
            )
        };
        // Hover and selection outlines.
        let inside = self.hot(screen_clip) && self.hot(area);
        let hit = inside
            .then(|| {
                placed.iter().rev().find(|p| {
                    p.rect[2] > 0.0 && p.rect[3] > 0.0 && rect_of(p).contains(self.p.x, self.p.y)
                })
            })
            .flatten();
        let selection = self.ui_selection(doc);
        if let Some(h) = hit {
            if !selection.contains(&h.path) && self.uied.drag.is_none() {
                let r = rect_of(h);
                canvas.stroke_rect(r.x, r.y, r.w, r.h, color::accent_soft(), 1.0);
            }
        }
        for sel in &selection {
            if Some(sel) == self.uied.selected.as_ref() {
                continue;
            }
            if let Some(p) = placed.iter().find(|p| &p.path == sel) {
                let r = rect_of(p);
                canvas.stroke_rect(
                    r.x - 1.0,
                    r.y - 1.0,
                    r.w + 2.0,
                    r.h + 2.0,
                    color::accent(),
                    1.0,
                );
            }
        }
        let mut grab = None;
        let mut point_grab = None;
        if let Some(sel) = &self.uied.selected {
            if let Some(p) = placed.iter().find(|p| &p.path == sel) {
                let r = rect_of(p);
                canvas.stroke_rect(
                    r.x - 1.0,
                    r.y - 1.0,
                    r.w + 2.0,
                    r.h + 2.0,
                    color::accent(),
                    2.0,
                );
                let node = p.node.as_deref().or_else(|| view.node(&p.path));
                let points = node
                    .filter(|n| matches!(n.kind, NodeKind::Path | NodeKind::Line))
                    .filter(|_| selection.len() == 1)
                    .map(|n| n.points.clone())
                    .unwrap_or_default();
                if !points.is_empty() {
                    for (i, (px, py)) in points.iter().enumerate() {
                        let (hx, hy) = (r.x + px * k, r.y + py * k);
                        let near =
                            (self.p.x - hx).abs() <= HANDLE && (self.p.y - hy).abs() <= HANDLE;
                        canvas.fill_circle(hx, hy, 4.5, color::accent());
                        canvas.fill_circle(hx, hy, 2.5, color::surface());
                        if near && inside {
                            point_grab = Some((i, (*px, *py)));
                            self.cursor = CursorHint::Grab;
                        }
                    }
                } else if resizable(p.kind) && r.w > 0.0 && r.h > 0.0 && selection.len() == 1 {
                    for (right, bottom, hx, hy) in resize_handles(r) {
                        let near =
                            (self.p.x - hx).abs() <= HANDLE && (self.p.y - hy).abs() <= HANDLE;
                        canvas.fill_rect(hx - 3.5, hy - 3.5, 7.0, 7.0, color::accent());
                        canvas.fill_rect(hx - 2.0, hy - 2.0, 4.0, 4.0, color::surface());
                        if near && inside {
                            grab = Some((right, bottom, (p.rect[2], p.rect[3])));
                            self.cursor = CursorHint::Move;
                        }
                    }
                }
            }
        }
        // Where a dragged widget would land among its siblings, and the
        // guides a moved one snapped to.
        let to_ui = |x: f32, y: f32| ((x - screen.x) / k, (y - screen.y) / k);
        let drop = self
            .uied
            .drag
            .as_ref()
            .filter(|d| d.moved && d.mode == DragMode::Reorder)
            .and_then(|d| {
                let parent = view.node(&d.path[..d.path.len() - 1])?.kind;
                reorder_target(&placed, &d.path, parent, to_ui(self.p.x, self.p.y))
            });
        if let Some((_, [lx, ly, lw, lh])) = drop {
            canvas.fill_rect(
                screen.x + lx * k,
                screen.y + ly * k,
                (lw * k).max(2.0),
                (lh * k).max(2.0),
                color::accent(),
            );
        }
        if let Some(d) = self
            .uied
            .drag
            .as_ref()
            .filter(|d| d.moved && d.mode == DragMode::Move)
        {
            let guide = Color::from_rgba8(255, 72, 170, 255);
            let (gx, gy) = d.delta((self.p.x, self.p.y), free_drag).1;
            if let Some(gx) = gx {
                canvas.fill_rect(screen.x + gx * k - 0.5, screen.y, 1.0, screen.h, guide);
            }
            if let Some(gy) = gy {
                canvas.fill_rect(screen.x, screen.y + gy * k - 0.5, screen.w, 1.0, guide);
            }
        }
        canvas.set_clip(Some((area.x, area.y, area.w, area.h)));
        canvas.stroke_rect(
            screen.x - 0.5,
            screen.y - 0.5,
            screen.w + 1.0,
            screen.h + 1.0,
            color::border(),
            1.0,
        );
        // A marquee being dragged.
        if let Some((mx, my)) = self.uied.marquee {
            let (x0, y0) = (mx.min(self.p.x), my.min(self.p.y));
            let (w, h) = ((mx - self.p.x).abs(), (my - self.p.y).abs());
            canvas.fill_rect(x0, y0, w, h, rgba([0.36, 0.55, 1.0, 0.12]));
            canvas.stroke_rect(x0, y0, w, h, color::accent(), 1.0);
        }
        // What it shows, and the zoom (click it to fit).
        canvas.fill_rect(area.x, area.y, area.w, 24.0, color::viewport_bg());
        canvas.text(
            area.x + 10.0,
            area.y + 5.0,
            layout::SMALL_SIZE,
            &format!(
                "{label} · designed for {} × {} · {}%",
                num(doc.design_size.0),
                num(doc.design_size.1),
                (frame.scale * 100.0).round()
            ),
            color::text_faint(),
        );
        let zl = format!("{}%", (zoom * 100.0).round());
        let zb = Rect::new(area.x + area.w - 62.0, area.y + 2.0, 54.0, 20.0);
        if self.button(canvas, zb, &zl, ButtonStyle::Ghost) {
            self.uied.zoom = 1.0;
            self.uied.pan = (0.0, 0.0);
        }
        canvas.restore_clip(area_clip);

        // Zoom (wheel, about the pointer) and pan (middle or right drag).
        if self.hot(area) && self.p.scroll != 0.0 && self.menu.is_none() {
            let nz = (zoom * 1.15_f32.powf(self.p.scroll)).clamp(ZOOM.0, ZOOM.1);
            let u = (
                (self.p.x - screen.x) / view_k,
                (self.p.y - screen.y) / view_k,
            );
            let nk = fit * nz;
            self.uied.pan = (
                self.p.x - u.0 * nk - centre.0 + pw * nk / 2.0,
                self.p.y - u.1 * nk - centre.1 + ph * nk / 2.0,
            );
            self.uied.zoom = nz;
        }
        if (self.p.middle_pressed || self.p.right_pressed) && self.hot(area) && self.menu.is_none()
        {
            self.uied.panning = Some(((self.p.x, self.p.y), self.uied.pan));
        }
        if let Some((start, from)) = self.uied.panning {
            if self.p.middle_down || self.p.right_down {
                self.uied.pan = (from.0 + self.p.x - start.0, from.1 + self.p.y - start.1);
                self.cursor = CursorHint::Grabbing;
            } else {
                self.uied.panning = None;
            }
        }

        // Mouse.
        if self.p.pressed
            && self.hot(area)
            && self.menu.is_none()
            && !zb.contains(self.p.x, self.p.y)
        {
            let path = self.uied.selected.clone();
            if let (Some((i, from)), Some(path)) = (point_grab, path.clone()) {
                self.uied.drag = Some(NodeDrag {
                    sign: (1.0, 1.0),
                    from,
                    path,
                    start: (self.p.x, self.p.y),
                    k,
                    moved: false,
                    mode: DragMode::Point(i),
                    others: Vec::new(),
                    box0: [0.0; 4],
                    snap: (Vec::new(), Vec::new()),
                });
            } else if let (Some((right, bottom, from)), Some(path)) = (grab, path) {
                self.uied.drag = Some(NodeDrag {
                    sign: (1.0, 1.0),
                    from: (0.0, 0.0),
                    path,
                    start: (self.p.x, self.p.y),
                    k,
                    moved: false,
                    mode: DragMode::Resize {
                        right,
                        bottom,
                        from,
                    },
                    others: Vec::new(),
                    box0: [0.0; 4],
                    snap: (Vec::new(), Vec::new()),
                });
            } else if let Some(h) = hit {
                let target = h.path.clone();
                if self.p.shift {
                    self.toggle_ui_selection(&target);
                    self.uied.drag = None;
                } else {
                    if !selection.contains(&target) {
                        self.uied.selected = Some(target.clone());
                        self.uied.multi.clear();
                    } else if self.uied.selected.as_ref() != Some(&target) {
                        // Grab a node of the selection: it leads.
                        let old = self.uied.selected.replace(target.clone());
                        self.uied.multi.retain(|p| *p != target);
                        if let Some(old) = old {
                            self.uied.multi.push(old);
                        }
                    }
                    let selection = self.ui_selection(doc);
                    self.uied.drag = doc.node(&target).map(|n| {
                        let free = is_free(doc, &target);
                        let others = if free {
                            selection
                                .iter()
                                .filter(|p| **p != target && is_free(doc, p))
                                .filter_map(|p| {
                                    let n = doc.node(p)?;
                                    Some((p.clone(), (n.x, n.y), margin_signs(&n.anchor)))
                                })
                                .collect()
                        } else {
                            Vec::new()
                        };
                        let moving: Vec<&Vec<usize>> = std::iter::once(&target)
                            .chain(others.iter().map(|o: &(Vec<usize>, _, _)| &o.0))
                            .collect();
                        let box0 = placed
                            .iter()
                            .find(|p| p.path == target)
                            .map_or([0.0; 4], |p| p.rect);
                        let snap = snap_lines(&placed, &moving, &target, frame.size);
                        NodeDrag {
                            sign: margin_signs(&n.anchor),
                            from: (n.x, n.y),
                            mode: if free {
                                DragMode::Move
                            } else {
                                DragMode::Reorder
                            },
                            path: target.clone(),
                            start: (self.p.x, self.p.y),
                            k,
                            moved: false,
                            others,
                            box0,
                            snap,
                        }
                    });
                }
            } else {
                if !self.p.shift {
                    self.uied.selected = None;
                    self.uied.multi.clear();
                }
                self.uied.drag = None;
                self.uied.marquee = Some((self.p.x, self.p.y));
            }
        }
        let pointer = (self.p.x, self.p.y);
        if let Some(d) = self.uied.drag.as_mut() {
            if (pointer.0 - d.start.0).abs() + (pointer.1 - d.start.1).abs() > 3.0 {
                d.moved = true;
            }
            if d.moved {
                self.cursor = CursorHint::Move;
            }
        }
        if !self.p.down {
            if let Some((mx, my)) = self.uied.marquee.take() {
                let (x0, y0) = to_ui(mx.min(pointer.0), my.min(pointer.1));
                let (x1, y1) = to_ui(mx.max(pointer.0), my.max(pointer.1));
                if (x1 - x0) * k + (y1 - y0) * k > 4.0 {
                    let mut picked: Vec<Vec<usize>> = Vec::new();
                    for p in &placed {
                        let [px, py, pw, ph] = p.rect;
                        let touches = px < x1 && px + pw > x0 && py < y1 && py + ph > y0;
                        if touches && is_free(doc, &p.path) && !picked.contains(&p.path) {
                            picked.push(p.path.clone());
                        }
                    }
                    for p in picked {
                        if !self.ui_selection(doc).contains(&p) {
                            self.toggle_ui_selection(&p);
                        }
                    }
                }
            }
            if let Some(d) = self.uied.drag.take() {
                if d.moved {
                    match d.mode {
                        DragMode::Move => {
                            let (dx, dy) = d.delta(pointer, free_drag).0;
                            let (mx, my) = d.margin(pointer, free_drag);
                            self.edit_ui_doc(|doc, _| {
                                if let Some(n) = doc.node_mut(&d.path) {
                                    n.x = mx;
                                    n.y = my;
                                }
                                for (path, from, sign) in &d.others {
                                    if let Some(n) = doc.node_mut(path) {
                                        n.x = from.0 + dx * sign.0;
                                        n.y = from.1 + dy * sign.1;
                                    }
                                }
                            });
                        }
                        DragMode::Resize { right, bottom, .. } => {
                            let (sw, sh) = d.size(pointer);
                            self.edit_ui_doc(|doc, _| {
                                if let Some(n) = doc.node_mut(&d.path) {
                                    if right {
                                        n.width = Some(sw);
                                    }
                                    if bottom {
                                        n.height = Some(sh);
                                    }
                                }
                            });
                        }
                        DragMode::Point(i) => {
                            let (dx, dy) = d.delta(pointer, true).0;
                            self.edit_ui_doc(|doc, _| {
                                if let Some(pt) =
                                    doc.node_mut(&d.path).and_then(|n| n.points.get_mut(i))
                                {
                                    *pt = (d.from.0 + dx, d.from.1 + dy);
                                }
                            });
                        }
                        DragMode::Reorder => {
                            if let Some((index, _)) = drop {
                                self.reorder_ui_node(&d.path, index);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Every selected node: the one the panel shows first, then the rest
    /// (those still in `doc`).
    fn ui_selection(&self, doc: &UiDoc) -> Vec<Vec<usize>> {
        let mut out: Vec<Vec<usize>> = self.uied.selected.iter().cloned().collect();
        for p in &self.uied.multi {
            if !out.contains(p) && doc.node(p).is_some() {
                out.push(p.clone());
            }
        }
        out
    }

    /// Shift+click: adds a node to the selection or takes it out.
    fn toggle_ui_selection(&mut self, path: &[usize]) {
        if self.uied.selected.as_deref() == Some(path) {
            self.uied.selected = if self.uied.multi.is_empty() {
                None
            } else {
                Some(self.uied.multi.remove(0))
            };
        } else if let Some(i) = self.uied.multi.iter().position(|p| p == path) {
            self.uied.multi.remove(i);
        } else if self.uied.selected.is_none() {
            self.uied.selected = Some(path.to_vec());
        } else {
            self.uied.multi.push(path.to_vec());
        }
    }

    fn ui_tree(&mut self, canvas: &mut Canvas, r: Rect, doc: &UiDoc) {
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::surface());
        canvas.fill_rect(r.x + r.w - 1.0, r.y, 1.0, r.h, color::border());
        canvas.text(
            r.x + 12.0,
            r.y + 9.0,
            layout::SMALL_SIZE,
            "WIDGETS",
            color::text_faint(),
        );
        let list = Rect::new(r.x, r.y + 30.0, r.w - 1.0, r.h - 30.0);
        let rows = tree_rows(doc);
        let total = (rows.len() + 1) as f32 * ROW_H;
        if self.hot(list) && self.p.scroll != 0.0 {
            self.uied.tree_scroll -= self.p.scroll * ROW_H * 3.0;
        }
        self.uied.tree_scroll = self.uied.tree_scroll.clamp(0.0, (total - list.h).max(0.0));
        let prev = canvas.set_clip(Some((list.x, list.y, list.w, list.h)));
        let clip = self.clip;
        self.clip = (list.y.max(clip.0), (list.y + list.h).min(clip.1));
        let mut y = list.y - self.uied.tree_scroll;
        // The screen itself, then every node.
        let entries = std::iter::once(None).chain(rows.iter().map(Some));
        for row in entries {
            let rr = Rect::new(list.x + 4.0, y, list.w - 8.0, ROW_H - 2.0);
            y += ROW_H;
            if !self.row_visible(rr) {
                continue;
            }
            let path = row.map(|r| r.path.clone());
            let selected = self.uied.selected == path;
            let hot = self.hot(rr);
            if selected {
                canvas.fill_rounded(rr.x, rr.y, rr.w, rr.h, 4.0, color::select());
            } else if hot {
                canvas.fill_rounded(rr.x, rr.y, rr.w, rr.h, 4.0, color::hover());
            }
            let (indent, title, c, kind) = match row {
                None => (0.0, "Screen".to_string(), color::text(), None),
                Some(t) => {
                    #[allow(clippy::cast_precision_loss)]
                    let indent = (t.depth + 1) as f32 * 14.0;
                    let c = if t.shown {
                        color::text()
                    } else {
                        color::text_faint()
                    };
                    (indent, t.title.clone(), c, Some(t.kind))
                }
            };
            let ix = rr.x + 8.0 + indent;
            draw_kind_glyph(canvas, kind, ix + 6.0, rr.y + rr.h / 2.0);
            canvas.text_clipped(
                ix + 18.0,
                rr.y + 4.0,
                layout::FONT_SIZE,
                &title,
                c,
                rr.x + rr.w - ix - 22.0,
            );
            if hot && self.p.pressed {
                self.uied.selected = path;
            }
        }
        self.clip = clip;
        canvas.restore_clip(prev);
    }

    #[allow(clippy::too_many_lines)]
    fn ui_props(&mut self, canvas: &mut Canvas, r: Rect, doc: &UiDoc, screen: &str) {
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::surface());
        canvas.fill_rect(r.x, r.y, 1.0, r.h, color::border());
        let x = r.x + 12.0;
        let w = r.w - 24.0;
        if self.hot(r) && self.p.scroll != 0.0 {
            self.uied.props_scroll =
                (self.uied.props_scroll - self.p.scroll * ROW_H * 3.0).max(0.0);
        }
        let prev = canvas.set_clip(Some((r.x, r.y, r.w, r.h)));
        let clip = self.clip;
        self.clip = (r.y.max(clip.0), (r.y + r.h).min(clip.1));
        let top = r.y + 10.0 - self.uied.props_scroll;
        let mut y = top;
        let node = self
            .uied
            .selected
            .as_deref()
            .and_then(|p| doc.node(p).map(|n| (is_free(doc, p), n.clone())));
        match node {
            None => {
                y = self.section_head(canvas, x, y, "Screen");
                canvas.text_clipped(
                    x,
                    y + 4.0,
                    layout::SMALL_SIZE,
                    &format!("ctx.ui.screen(\"{screen}\")"),
                    color::accent_soft(),
                    w,
                );
                y += ROW_H;
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "Design W",
                    UiProp::DesignW,
                    &num(doc.design_size.0),
                    "",
                );
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "Design H",
                    UiProp::DesignH,
                    &num(doc.design_size.1),
                    "",
                );
                let flags: [ScreenFlag; 4] = [
                    ("HUD", doc.hud, |d| d.hud = !d.hud),
                    ("Modal", doc.modal, |d| d.modal = !d.modal),
                    ("Pause", doc.pause, |d| d.pause = !d.pause),
                    ("Escape", doc.escape, |d| d.escape = !d.escape),
                ];
                for (label, on, flip) in flags {
                    let (ny, clicked) = self.prop_check(canvas, x, y, w, label, on);
                    y = ny;
                    if clicked {
                        self.edit_ui_doc(|d, _| flip(d));
                    }
                }
                let hint = if doc.hud {
                    "Shown from the start, under every screen."
                } else {
                    "Shown with ctx.ui.screens.show(name)."
                };
                canvas.text_clipped(x, y + 2.0, layout::SMALL_SIZE, hint, color::text_faint(), w);
                y += ROW_H;
                y = self.section_head(canvas, x, y, "Theme");
                let defaults = ThemeColors::default();
                let size = doc.theme.text_size.map(num).unwrap_or_default();
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "Text size",
                    UiProp::TextSize,
                    &size,
                    &num(defaults.text_size),
                );
                let font = doc.theme.font.clone().unwrap_or_default();
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "Font",
                    UiProp::ThemeFont,
                    &font,
                    "built-in",
                );
                let resolved = doc.theme.resolve();
                for (i, slot) in THEME_SLOTS.iter().enumerate() {
                    let set = doc.theme.clone().slot_mut(slot).and_then(|s| *s);
                    let shown = resolved.slot(slot).unwrap_or([0.0; 4]);
                    let default = defaults.slot(slot).unwrap_or([0.0; 4]);
                    let label = slot.replace('_', " ");
                    y = self.prop_colour(
                        canvas,
                        x,
                        y,
                        w,
                        &label,
                        UiProp::Theme(i),
                        set,
                        shown,
                        &hex(default),
                    );
                }
                y = self.placement_props(canvas, x, y, w, doc);
                y = self.components_list(canvas, x, y, w, doc);
            }
            Some((free, n)) => {
                y = self.section_head(canvas, x, y, n.kind.label());
                let dup = !n.name.is_empty() && doc.names().get(&n.name).copied().unwrap_or(0) > 1;
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "Name",
                    UiProp::Name,
                    &n.name,
                    "for scripts",
                );
                if dup {
                    canvas.text_clipped(
                        x + LABEL_W,
                        y - 4.0,
                        layout::SMALL_SIZE,
                        "Used twice: scripts need it unique",
                        color::warn(),
                        w - LABEL_W,
                    );
                    y += 16.0;
                }
                let text_label = match n.kind {
                    NodeKind::Image => Some("Image file"),
                    NodeKind::Label | NodeKind::Button | NodeKind::Toggle | NodeKind::Progress => {
                        Some("Text")
                    }
                    _ => None,
                };
                if let Some(label) = text_label {
                    let hint = if n.kind == NodeKind::Progress {
                        "{value} / {max}"
                    } else {
                        ""
                    };
                    y = self.prop_field(
                        canvas,
                        x,
                        y,
                        w,
                        label,
                        UiProp::Text,
                        &n.text.replace('\n', "\\n"),
                        hint,
                    );
                }
                if n.kind == NodeKind::Image {
                    y = self.image_props(canvas, x, y, w, &n);
                }
                if free {
                    y = self.section_head(canvas, x, y, "Place");
                    let anchor = if n.anchor.is_empty() {
                        "none"
                    } else {
                        n.anchor.as_str()
                    };
                    let (ny, clicked) = self.prop_menu(canvas, x, y, w, "Anchor", anchor);
                    if clicked {
                        let mut items = vec![MenuItem::ui(
                            "none",
                            "",
                            UiAction::UiDoc(UiDocAction::Anchor(0)),
                            true,
                        )];
                        items.extend(uidoc::ANCHORS.iter().enumerate().map(|(i, a)| {
                            MenuItem::ui(a.0, "", UiAction::UiDoc(UiDocAction::Anchor(i + 1)), true)
                        }));
                        self.open_menu(x + LABEL_W, ny, items);
                    }
                    y = ny;
                    let (xl, yl) = if n.anchor.is_empty() {
                        ("X", "Y")
                    } else {
                        ("Margin X", "Margin Y")
                    };
                    y = self.prop_field(canvas, x, y, w, xl, UiProp::X, &num(n.x), "");
                    y = self.prop_field(canvas, x, y, w, yl, UiProp::Y, &num(n.y), "");
                }
                y = self.section_head(canvas, x, y, "Size");
                let opt = |v: Option<f32>| v.map(num).unwrap_or_default();
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "Width",
                    UiProp::Width,
                    &opt(n.width),
                    "auto",
                );
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "Height",
                    UiProp::Height,
                    &opt(n.height),
                    "auto",
                );
                if matches!(n.kind, NodeKind::Path | NodeKind::Line) {
                    let pts = n
                        .points
                        .iter()
                        .map(|(px, py)| format!("{},{}", num(*px), num(*py)))
                        .collect::<Vec<_>>()
                        .join(" ");
                    y = self.prop_field(
                        canvas,
                        x,
                        y,
                        w,
                        "Points",
                        UiProp::Points,
                        &pts,
                        "x,y x,y …",
                    );
                }
                if n.kind == NodeKind::Instance {
                    y = self.instance_props(canvas, x, y, w, doc, &n);
                }
                y = self.style_props(canvas, x, y, w, &n, &doc.theme.resolve());
                if doc.placement.as_ref().is_some_and(|p| p.mode != "screen") && n.kind.has_value()
                {
                    y = self.prop_field(
                        canvas,
                        x,
                        y,
                        w,
                        "Bind",
                        UiProp::Bind,
                        &n.bind,
                        "entity attribute",
                    );
                }
                if n.kind.is_layout() && n.kind != NodeKind::Frame {
                    y = self.section_head(canvas, x, y, "Layout");
                    if n.kind != NodeKind::Stack {
                        y = self.prop_field(canvas, x, y, w, "Gap", UiProp::Gap, &num(n.gap), "");
                    }
                    y = self.prop_field(
                        canvas,
                        x,
                        y,
                        w,
                        "Padding",
                        UiProp::Padding,
                        &num(n.padding),
                        "",
                    );
                    if n.kind == NodeKind::Row {
                        let cols = if n.columns == 0 {
                            String::new()
                        } else {
                            n.columns.to_string()
                        };
                        y = self.prop_field(
                            canvas,
                            x,
                            y,
                            w,
                            "Columns",
                            UiProp::Columns,
                            &cols,
                            "by content",
                        );
                    }
                    let (ny, clicked) = self.prop_check(canvas, x, y, w, "Panel", n.panel);
                    y = ny;
                    if clicked {
                        self.edit_selected(|n| n.panel = !n.panel);
                    }
                    if n.kind != NodeKind::Stack {
                        y = self.prop_field(canvas, x, y, w, "Title", UiProp::Title, &n.title, "");
                    }
                }
                if matches!(
                    n.kind,
                    NodeKind::Label | NodeKind::Button | NodeKind::Toggle | NodeKind::Progress
                ) {
                    y = self.section_head(canvas, x, y, "Text");
                    let theme = doc.theme.resolve();
                    y = self.prop_field(
                        canvas,
                        x,
                        y,
                        w,
                        "Size",
                        UiProp::Size,
                        &opt(n.size),
                        &num(theme.text_size),
                    );
                    if n.kind == NodeKind::Label {
                        let (ny, clicked) = self.prop_menu(canvas, x, y, w, "Align", &n.align);
                        if clicked {
                            let items = ALIGNS
                                .iter()
                                .enumerate()
                                .map(|(i, a)| {
                                    MenuItem::ui(
                                        *a,
                                        "",
                                        UiAction::UiDoc(UiDocAction::Align(i)),
                                        true,
                                    )
                                })
                                .collect();
                            self.open_menu(x + LABEL_W, ny, items);
                        }
                        y = ny;
                        y = self.prop_colour(
                            canvas,
                            x,
                            y,
                            w,
                            "Colour",
                            UiProp::Color,
                            n.color,
                            n.color.unwrap_or(theme.text),
                            "theme",
                        );
                        y = self.prop_field(
                            canvas,
                            x,
                            y,
                            w,
                            "Font",
                            UiProp::Font,
                            &n.font,
                            "theme",
                        );
                    }
                    if n.kind == NodeKind::Progress {
                        y = self.prop_colour(
                            canvas,
                            x,
                            y,
                            w,
                            "Colour",
                            UiProp::Color,
                            n.color,
                            n.color.unwrap_or(theme.accent),
                            "accent",
                        );
                    }
                }
                if n.kind == NodeKind::Custom {
                    y = self.section_head(canvas, x, y, "Drawn by the game");
                    y = self.prop_field(canvas, x, y, w, "Value", UiProp::Value, &num(n.value), "");
                    y = self.prop_colour(
                        canvas,
                        x,
                        y,
                        w,
                        "Colour",
                        UiProp::Color,
                        n.color,
                        n.color.unwrap_or(doc.theme.resolve().accent),
                        "accent",
                    );
                    for line in [
                        "A script draws it each frame:",
                        "screen.on_draw(name, fn) gets a canvas",
                        "(rect, circle, arc, line, image, text).",
                    ] {
                        canvas.text_clipped(
                            x,
                            y + 2.0,
                            layout::SMALL_SIZE,
                            line,
                            color::text_faint(),
                            w,
                        );
                        y += 16.0;
                    }
                    y += 4.0;
                }
                if matches!(
                    n.kind,
                    NodeKind::Toggle | NodeKind::Slider | NodeKind::Progress
                ) {
                    y = self.section_head(canvas, x, y, "Value");
                    if n.kind == NodeKind::Toggle {
                        let (ny, clicked) = self.prop_check(canvas, x, y, w, "On", n.value > 0.5);
                        y = ny;
                        if clicked {
                            self.edit_selected(|n| n.value = if n.value > 0.5 { 0.0 } else { 1.0 });
                        }
                    } else {
                        y = self.prop_field(
                            canvas,
                            x,
                            y,
                            w,
                            "Value",
                            UiProp::Value,
                            &num(n.value),
                            "",
                        );
                        if n.kind == NodeKind::Slider {
                            y = self.prop_field(
                                canvas,
                                x,
                                y,
                                w,
                                "Min",
                                UiProp::Min,
                                &num(n.min),
                                "",
                            );
                        }
                        y = self.prop_field(canvas, x, y, w, "Max", UiProp::Max, &num(n.max), "");
                        if n.kind == NodeKind::Slider {
                            y = self.prop_field(
                                canvas,
                                x,
                                y,
                                w,
                                "Step",
                                UiProp::Step,
                                &num(n.step),
                                "smooth",
                            );
                        }
                    }
                }
                y = self.section_head(canvas, x, y, "State");
                let (ny, clicked) = self.prop_check(canvas, x, y, w, "Visible", n.visible);
                y = ny;
                if clicked {
                    self.edit_selected(|n| n.visible = !n.visible);
                }
                if matches!(
                    n.kind,
                    NodeKind::Button | NodeKind::Toggle | NodeKind::Slider | NodeKind::Custom
                ) {
                    let (ny, clicked) = self.prop_check(canvas, x, y, w, "Enabled", n.enabled);
                    y = ny;
                    if clicked {
                        self.edit_selected(|n| n.enabled = !n.enabled);
                    }
                }
                if n.kind != NodeKind::Instance {
                    let b = Rect::new(x, y + 2.0, w, ROW_H - 4.0);
                    if self.button(canvas, b, "Make component", ButtonStyle::Normal) {
                        self.ui_doc_action(UiDocAction::MakeComponent);
                    }
                    y += ROW_H;
                }
                if !n.name.is_empty() {
                    y += 6.0;
                    let call = match n.kind {
                        NodeKind::Button => format!(".clicked(\"{}\")", n.name),
                        NodeKind::Toggle | NodeKind::Slider => format!(".get(\"{}\")", n.name),
                        NodeKind::Progress => format!(".set(\"{}\", 50)", n.name),
                        NodeKind::Column
                        | NodeKind::Row
                        | NodeKind::Stack
                        | NodeKind::Space
                        | NodeKind::Image
                        | NodeKind::Frame
                        | NodeKind::Rect
                        | NodeKind::Ellipse
                        | NodeKind::Line
                        | NodeKind::Path
                        | NodeKind::Instance => {
                            format!(".set_visible(\"{}\", False)", n.name)
                        }
                        NodeKind::Label => format!(".set(\"{}\", \"…\")", n.name),
                        NodeKind::Custom => format!(".on_draw(\"{}\", draw)", n.name),
                    };
                    canvas.text_clipped(
                        x,
                        y,
                        layout::SMALL_SIZE,
                        &format!("ctx.ui.screen(\"{screen}\"){call}"),
                        color::accent_soft(),
                        w,
                    );
                    y += ROW_H;
                }
            }
        }
        y = self.anim_section(canvas, x, y + 6.0, w, doc);
        let used = y - top + 20.0;
        self.uied.props_scroll = self.uied.props_scroll.min((used - r.h).max(0.0));
        self.clip = clip;
        canvas.restore_clip(prev);
    }

    /// The Style section (version 2): fill or gradient, border, radius,
    /// shadow, opacity and blur, and copying styles between nodes.
    #[allow(clippy::too_many_lines)]
    fn style_props(
        &mut self,
        canvas: &mut Canvas,
        x: f32,
        y: f32,
        w: f32,
        n: &UiNode,
        theme: &ThemeColors,
    ) -> f32 {
        let mut y = self.section_head(canvas, x, y, "Style");
        let st = n.style.clone().unwrap_or_default();
        let half = (w - 4.0) / 2.0;
        if self.button(
            canvas,
            Rect::new(x, y, half, ROW_H - 4.0),
            "Copy style",
            ButtonStyle::Ghost,
        ) {
            self.copy_ui_style();
        }
        let paste = if self.uied.style_clipboard.is_some() {
            ButtonStyle::Ghost
        } else {
            ButtonStyle::Disabled
        };
        if self.button(
            canvas,
            Rect::new(x + half + 4.0, y, half, ROW_H - 4.0),
            "Paste style",
            paste,
        ) {
            self.paste_ui_style();
        }
        y += ROW_H;
        let shown_fill = st.fill.unwrap_or(match n.kind {
            NodeKind::Rect | NodeKind::Ellipse | NodeKind::Path => theme.accent,
            NodeKind::Button => theme.button,
            NodeKind::Progress => theme.track,
            _ => [0.0; 4],
        });
        let fill_hint = match n.kind {
            NodeKind::Rect | NodeKind::Ellipse | NodeKind::Path => "accent",
            NodeKind::Button | NodeKind::Progress => "theme",
            _ => "none",
        };
        y = self.prop_colour(
            canvas,
            x,
            y,
            w,
            "Fill",
            UiProp::Fill,
            st.fill,
            shown_fill,
            fill_hint,
        );
        let gkind = match &st.gradient {
            None => "none",
            Some(g) if g.kind == "radial" => "radial",
            Some(_) => "linear",
        };
        let (ny, clicked) = self.prop_menu(canvas, x, y, w, "Gradient", gkind);
        if clicked {
            let items = ["none", "linear", "radial"]
                .iter()
                .enumerate()
                .map(|(i, l)| MenuItem::ui(*l, "", UiAction::UiDoc(UiDocAction::Gradient(i)), true))
                .collect();
            self.open_menu(x + LABEL_W, ny, items);
        }
        y = ny;
        if let Some(g) = &st.gradient {
            if g.kind != "radial" {
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "Angle",
                    UiProp::GradientAngle,
                    &num(g.angle),
                    "180",
                );
            }
            let first = g.stops.first().map_or([1.0; 4], |s| s.color);
            let last = g.stops.last().map_or([1.0; 4], |s| s.color);
            y = self.prop_colour(
                canvas,
                x,
                y,
                w,
                "From",
                UiProp::GradientFrom,
                Some(first),
                first,
                "",
            );
            y = self.prop_colour(
                canvas,
                x,
                y,
                w,
                "To",
                UiProp::GradientTo,
                Some(last),
                last,
                "",
            );
        }
        y = self.prop_field(
            canvas,
            x,
            y,
            w,
            "Border",
            UiProp::Border,
            &num(st.border),
            "0",
        );
        if st.border > 0.0 {
            y = self.prop_colour(
                canvas,
                x,
                y,
                w,
                "Border col.",
                UiProp::BorderColor,
                st.border_color,
                st.border_color.unwrap_or(theme.border),
                "theme",
            );
        }
        if !matches!(n.kind, NodeKind::Ellipse | NodeKind::Line | NodeKind::Path) {
            let radius = match st.radii {
                Some(r) => r.iter().map(|v| num(*v)).collect::<Vec<_>>().join(", "),
                None => num(st.radius),
            };
            y = self.prop_field(canvas, x, y, w, "Radius", UiProp::Radius, &radius, "0");
        }
        let (ny, clicked) = self.prop_check(canvas, x, y, w, "Shadow", st.shadow.is_some());
        y = ny;
        if clicked {
            self.edit_selected(|n| {
                let st = n.style.get_or_insert_with(Default::default);
                st.shadow = match st.shadow {
                    Some(_) => None,
                    None => Some(uidoc::UiShadow::default()),
                };
            });
        }
        if let Some(sh) = st.shadow {
            y = self.prop_field(
                canvas,
                x,
                y,
                w,
                "Offset",
                UiProp::ShadowOffset,
                &format!("{}, {}", num(sh.x), num(sh.y)),
                "x, y",
            );
            y = self.prop_field(
                canvas,
                x,
                y,
                w,
                "Soft",
                UiProp::ShadowBlur,
                &num(sh.blur),
                "0",
            );
            y = self.prop_field(
                canvas,
                x,
                y,
                w,
                "Spread",
                UiProp::ShadowSpread,
                &num(sh.spread),
                "0",
            );
            y = self.prop_colour(
                canvas,
                x,
                y,
                w,
                "Shadow col.",
                UiProp::ShadowColor,
                Some(sh.color),
                sh.color,
                "",
            );
        }
        y = self.prop_field(
            canvas,
            x,
            y,
            w,
            "Opacity",
            UiProp::Opacity,
            &num(st.opacity),
            "1",
        );
        self.prop_field(canvas, x, y, w, "Blur", UiProp::Blur, &num(st.blur), "0")
    }

    /// An instance's component, its text overrides and Detach.
    fn instance_props(
        &mut self,
        canvas: &mut Canvas,
        x: f32,
        y: f32,
        w: f32,
        doc: &UiDoc,
        n: &UiNode,
    ) -> f32 {
        let mut y = self.section_head(canvas, x, y, "Component");
        let shown = if n.component.is_empty() {
            "choose…"
        } else {
            n.component.as_str()
        };
        let (ny, clicked) = self.prop_menu(canvas, x, y, w, "Copies", shown);
        if clicked && !doc.components.is_empty() {
            let items = doc
                .components
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    MenuItem::ui(
                        c.name.clone(),
                        "",
                        UiAction::UiDoc(UiDocAction::SetComponent(i)),
                        true,
                    )
                })
                .collect();
            self.open_menu(x + LABEL_W, ny, items);
        }
        y = ny;
        let Some(comp) = doc.component(&n.component) else {
            canvas.text_clipped(
                x,
                y + 2.0,
                layout::SMALL_SIZE,
                "No such component: make one from a node (Make component)",
                color::warn(),
                w,
            );
            return y + ROW_H;
        };
        for (i, (name, text)) in override_targets(&comp.node).iter().enumerate() {
            let set = n
                .overrides
                .get(name)
                .and_then(|o| o.text.clone())
                .unwrap_or_default();
            let label = if name.is_empty() {
                "Text"
            } else {
                name.as_str()
            };
            y = self.prop_field(canvas, x, y, w, label, UiProp::OverrideText(i), &set, text);
        }
        let b = Rect::new(x, y + 2.0, w, ROW_H - 4.0);
        if self.button(canvas, b, "Detach (plain nodes)", ButtonStyle::Ghost) {
            self.ui_doc_action(UiDocAction::Detach);
        }
        y + ROW_H
    }

    /// Where the document is shown: on the screen, on a panel in the
    /// world, or over entities.
    #[allow(clippy::too_many_lines)]
    fn placement_props(&mut self, canvas: &mut Canvas, x: f32, y: f32, w: f32, doc: &UiDoc) -> f32 {
        let mut y = self.section_head(canvas, x, y, "Show on");
        let pl = doc.placement.clone().unwrap_or_default();
        let label = match pl.mode.as_str() {
            "world" => "a panel in the world",
            "follow" => "entities (follow)",
            _ => "the screen",
        };
        let (ny, clicked) = self.prop_menu(canvas, x, y, w, "Place", label);
        if clicked {
            let hints = [
                "menus and HUDs",
                "click it in 3D",
                "nameplates, health bars",
            ];
            let items = uidoc::PLACEMENT_MODES
                .iter()
                .zip(hints)
                .enumerate()
                .map(|(i, (m, h))| {
                    MenuItem::ui(*m, h, UiAction::UiDoc(UiDocAction::Placement(i)), true)
                })
                .collect();
            self.open_menu(x + LABEL_W, ny, items);
        }
        y = ny;
        let three = |v: [f32; 3]| format!("{}, {}, {}", num(v[0]), num(v[1]), num(v[2]));
        match pl.mode.as_str() {
            "world" => {
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "On entity",
                    UiProp::PlaceEntity,
                    &pl.entity,
                    "the world",
                );
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "Offset",
                    UiProp::PlaceOffset,
                    &three(pl.offset),
                    "x, y, z (m)",
                );
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "Rotation",
                    UiProp::PlaceRotation,
                    &three(pl.rotation),
                    "x, y, z (°)",
                );
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "Width",
                    UiProp::PlaceWidth,
                    &num(pl.width),
                    "metres",
                );
                let (ny, clicked) = self.prop_check(canvas, x, y, w, "Face camera", pl.billboard);
                y = ny;
                if clicked {
                    self.edit_ui_doc(|d, _| {
                        if let Some(p) = d.placement.as_mut() {
                            p.billboard = !p.billboard;
                        }
                    });
                }
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "Reach",
                    UiProp::PlaceReach,
                    &num(pl.reach),
                    "anywhere",
                );
            }
            "follow" => {
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "Entities",
                    UiProp::PlaceEntity,
                    &pl.entity,
                    "Enemy*",
                );
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "With attr.",
                    UiProp::PlaceAttribute,
                    &pl.attribute,
                    "health",
                );
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "Offset",
                    UiProp::PlaceOffset,
                    &three(pl.offset),
                    "x, y, z (m)",
                );
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "Scale",
                    UiProp::PlaceScale,
                    &num(pl.scale),
                    "1",
                );
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "Pivot",
                    UiProp::PlacePivot,
                    &format!("{}, {}", num(pl.pivot.0), num(pl.pivot.1)),
                    "0.5, 1",
                );
                y = self.prop_field(
                    canvas,
                    x,
                    y,
                    w,
                    "Hide past",
                    UiProp::PlaceReach,
                    &num(pl.reach),
                    "never",
                );
            }
            _ => {}
        }
        y
    }

    /// The document's components, each with Insert.
    fn components_list(&mut self, canvas: &mut Canvas, x: f32, y: f32, w: f32, doc: &UiDoc) -> f32 {
        let mut y = self.section_head(canvas, x, y, "Components");
        if doc.components.is_empty() {
            canvas.text_clipped(
                x,
                y + 2.0,
                layout::SMALL_SIZE,
                "Select a node, then Make component",
                color::text_faint(),
                w,
            );
            return y + ROW_H;
        }
        for (i, c) in doc.components.iter().enumerate() {
            let used = {
                let mut count = 0;
                for n in &doc.nodes {
                    n.walk(&mut |n| {
                        if n.kind == NodeKind::Instance && n.component == c.name {
                            count += 1;
                        }
                    });
                }
                count
            };
            canvas.text_clipped(
                x,
                y + 5.0,
                layout::FONT_SIZE,
                &format!("{} · {used}×", c.name),
                color::text(),
                w - 70.0,
            );
            let b = Rect::new(x + w - 64.0, y, 64.0, ROW_H - 4.0);
            if self.button(canvas, b, "Insert", ButtonStyle::Ghost) {
                self.ui_doc_action(UiDocAction::InsertComponent(i));
            }
            y += ROW_H;
        }
        y
    }

    /// Applies a typed style, shape, component or placement property.
    #[allow(clippy::too_many_lines)]
    fn commit_v2_prop(&mut self, prop: UiProp, trimmed: &str) {
        let nums: Vec<Option<f32>> = trimmed
            .split([',', ' '])
            .filter(|p| !p.is_empty())
            .map(super::eval_number)
            .collect();
        let number = super::eval_number(trimmed);
        let colour = super::picker::parse_hex(trimmed);
        let wants_colour = matches!(
            prop,
            UiProp::Fill
                | UiProp::BorderColor
                | UiProp::ShadowColor
                | UiProp::GradientFrom
                | UiProp::GradientTo
        );
        let wants_text = matches!(
            prop,
            UiProp::Bind | UiProp::OverrideText(_) | UiProp::PlaceEntity | UiProp::PlaceAttribute
        );
        let wants_list = matches!(
            prop,
            UiProp::Points
                | UiProp::Radius
                | UiProp::ShadowOffset
                | UiProp::PlaceOffset
                | UiProp::PlaceRotation
                | UiProp::PlacePivot
        );
        if wants_colour && !trimmed.is_empty() && colour.is_none() {
            self.log(
                LogLevel::Warn,
                format!("\u{201c}{trimmed}\u{201d} isn't a colour: try #ff8800"),
            );
            return;
        }
        if wants_list && nums.iter().any(Option::is_none) {
            self.log(
                LogLevel::Warn,
                format!("\u{201c}{trimmed}\u{201d}: type numbers split by commas"),
            );
            return;
        }
        let nums: Vec<f32> = nums.into_iter().flatten().collect();
        let n_ok = |want: &[usize]| want.contains(&nums.len());
        let fail = |ui: &mut Self, what: &str| {
            ui.log(LogLevel::Warn, format!("\u{201c}{trimmed}\u{201d}: {what}"));
        };
        match prop {
            UiProp::Radius if !n_ok(&[1, 4]) => return fail(self, "one radius, or four (↖ ↗ ↘ ↙)"),
            UiProp::ShadowOffset | UiProp::PlacePivot if !n_ok(&[2]) => {
                return fail(self, "two numbers: x, y")
            }
            UiProp::PlaceOffset | UiProp::PlaceRotation if !n_ok(&[3]) => {
                return fail(self, "three numbers: x, y, z")
            }
            UiProp::Points if nums.len() % 2 == 1 => return fail(self, "pairs of x,y"),
            _ => {}
        }
        if !wants_colour && !wants_text && !wants_list && number.is_none() && !trimmed.is_empty() {
            return fail(self, "isn't a number");
        }
        let v = number.unwrap_or(0.0);
        let text = trimmed.to_string();
        if let UiProp::OverrideText(i) = prop {
            let Some(doc) = self.ui_editor_doc() else {
                return;
            };
            let Some(target) = self
                .selected_ui_node()
                .and_then(|n| doc.component(&n.component).cloned())
                .and_then(|c| override_targets(&c.node).get(i).map(|t| t.0.clone()))
            else {
                return;
            };
            self.edit_selected(|n| {
                let ov = n.overrides.entry(target.clone()).or_default();
                ov.text = (!text.is_empty()).then(|| text.replace("\\n", "\n"));
                if ov.is_empty() {
                    n.overrides.remove(&target);
                }
            });
            return;
        }
        if matches!(
            prop,
            UiProp::PlaceEntity
                | UiProp::PlaceAttribute
                | UiProp::PlaceOffset
                | UiProp::PlaceRotation
                | UiProp::PlaceWidth
                | UiProp::PlaceReach
                | UiProp::PlaceScale
                | UiProp::PlacePivot
        ) {
            self.edit_ui_doc(|doc, _| {
                let p = doc.placement.get_or_insert_with(Default::default);
                match prop {
                    UiProp::PlaceEntity => p.entity = text,
                    UiProp::PlaceAttribute => p.attribute = text,
                    UiProp::PlaceOffset => p.offset = [nums[0], nums[1], nums[2]],
                    UiProp::PlaceRotation => p.rotation = [nums[0], nums[1], nums[2]],
                    UiProp::PlaceWidth => p.width = v.max(0.0),
                    UiProp::PlaceReach => p.reach = v.max(0.0),
                    UiProp::PlaceScale => p.scale = if v > 0.0 { v } else { 1.0 },
                    UiProp::PlacePivot => p.pivot = (nums[0], nums[1]),
                    _ => {}
                }
            });
            return;
        }
        self.edit_selected(|n| {
            match prop {
                UiProp::Points => {
                    n.points = nums.chunks(2).map(|c| (c[0], c[1])).collect();
                    return;
                }
                UiProp::Bind => {
                    n.bind = text;
                    return;
                }
                _ => {}
            }
            let st = n.style.get_or_insert_with(Default::default);
            match prop {
                UiProp::Fill => st.fill = colour,
                UiProp::GradientAngle => {
                    if let Some(g) = st.gradient.as_mut() {
                        g.angle = v;
                    }
                }
                UiProp::GradientFrom | UiProp::GradientTo => {
                    if let (Some(g), Some(c)) = (st.gradient.as_mut(), colour) {
                        let stop = if prop == UiProp::GradientFrom {
                            g.stops.first_mut()
                        } else {
                            g.stops.last_mut()
                        };
                        if let Some(s) = stop {
                            s.color = c;
                        }
                    }
                }
                UiProp::Border => st.border = v.max(0.0),
                UiProp::BorderColor => st.border_color = colour,
                UiProp::Radius => {
                    if nums.len() == 4 {
                        st.radii = Some([nums[0], nums[1], nums[2], nums[3]].map(|r| r.max(0.0)));
                        st.radius = 0.0;
                    } else {
                        st.radii = None;
                        st.radius = nums.first().copied().unwrap_or(0.0).max(0.0);
                    }
                }
                UiProp::ShadowOffset => {
                    let sh = st.shadow.get_or_insert_with(Default::default);
                    sh.x = nums[0];
                    sh.y = nums[1];
                }
                UiProp::ShadowBlur => {
                    st.shadow.get_or_insert_with(Default::default).blur = v.max(0.0);
                }
                UiProp::ShadowSpread => st.shadow.get_or_insert_with(Default::default).spread = v,
                UiProp::ShadowColor => {
                    if let Some(c) = colour {
                        st.shadow.get_or_insert_with(Default::default).color = c;
                    }
                }
                UiProp::Opacity => {
                    st.opacity = if trimmed.is_empty() {
                        1.0
                    } else {
                        v.clamp(0.0, 1.0)
                    };
                }
                UiProp::Blur => st.blur = v.max(0.0),
                _ => {}
            }
            if *st == uidoc::UiStyle::default() {
                n.style = None;
            }
        });
    }

    /// Moves the node at `path` to `index` among its siblings (counted
    /// with it taken out) and keeps it selected.
    fn reorder_ui_node(&mut self, path: &[usize], index: usize) {
        let Some((&me, up)) = path.split_last() else {
            return;
        };
        if index == me {
            return;
        }
        let up = up.to_vec();
        self.edit_ui_doc(|doc, sel| {
            let Some(parent) = doc.node_mut(&up) else {
                return;
            };
            if me >= parent.children.len() {
                return;
            }
            let node = parent.children.remove(me);
            let at = index.min(parent.children.len());
            parent.children.insert(at, node);
            let mut moved = up.clone();
            moved.push(at);
            *sel = Some(moved);
        });
    }

    /// An Image widget's picture settings: a picker for the file, how it
    /// fits, the part of the file and a nine-slice border.
    fn image_props(&mut self, canvas: &mut Canvas, x: f32, y: f32, w: f32, n: &UiNode) -> f32 {
        let mut y = y;
        let (ny, clicked) = self.prop_menu(canvas, x, y, w, "", "Pick a picture…");
        if clicked {
            self.uied.image_choices = super::sprite2d::project_images(&self.project_root);
            let items: Vec<MenuItem> = if self.uied.image_choices.is_empty() {
                vec![MenuItem::ui(
                    "No .png or .jpg in the project",
                    "",
                    UiAction::UiDoc(UiDocAction::PickImage(usize::MAX)),
                    false,
                )]
            } else {
                self.uied
                    .image_choices
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        MenuItem::ui(p, "", UiAction::UiDoc(UiDocAction::PickImage(i)), true)
                    })
                    .collect()
            };
            self.open_menu(x + LABEL_W, ny, items);
        }
        y = ny;
        if !n.text.is_empty() {
            let info = match self.uied.images.picture(&self.project_root.join(&n.text)) {
                Ok(p) => format!("{} × {} px", p.width, p.height),
                Err(e) => format!("Can't show it: {e}"),
            };
            canvas.text_clipped(
                x + LABEL_W,
                y,
                layout::SMALL_SIZE,
                &info,
                color::text_faint(),
                w - LABEL_W,
            );
            y += 18.0;
        }
        y = self.section_head(canvas, x, y, "Picture");
        let fit = if n.fit.is_empty() {
            if n.slice > 0.0 {
                "auto (slice)"
            } else {
                "auto (stretch)"
            }
        } else {
            n.fit.as_str()
        };
        let (ny, clicked) = self.prop_menu(canvas, x, y, w, "Fit", fit);
        if clicked {
            let mut items = vec![MenuItem::ui(
                "auto",
                "",
                UiAction::UiDoc(UiDocAction::Fit(0)),
                true,
            )];
            let hints = [
                "fill the box",
                "keep its shape, fit inside",
                "keep its shape, fill and crop",
                "corners keep their size",
                "repeat",
            ];
            items.extend(
                automata_renderer::ImageFit::NAMES
                    .iter()
                    .zip(hints)
                    .enumerate()
                    .map(|(i, (f, h))| {
                        MenuItem::ui(*f, h, UiAction::UiDoc(UiDocAction::Fit(i + 1)), true)
                    }),
            );
            self.open_menu(x + LABEL_W, ny, items);
        }
        y = ny;
        let region = n.region.map(|r| r.map(num).join(", ")).unwrap_or_default();
        y = self.prop_field(
            canvas,
            x,
            y,
            w,
            "Region",
            UiProp::Region,
            &region,
            "whole picture",
        );
        y = self.prop_field(
            canvas,
            x,
            y,
            w,
            "Slice",
            UiProp::Slice,
            &num(n.slice),
            "0: none",
        );
        self.prop_colour(
            canvas,
            x,
            y,
            w,
            "Tint",
            UiProp::Color,
            n.color,
            n.color.unwrap_or([1.0; 4]),
            "none",
        )
    }

    fn edit_selected(&mut self, f: impl FnOnce(&mut UiNode)) {
        self.edit_ui_doc(|doc, sel| {
            if let Some(n) = sel.as_deref().and_then(|p| doc.node_mut(p)) {
                f(n);
            }
        });
    }

    pub(super) fn section_head(&self, canvas: &mut Canvas, x: f32, y: f32, title: &str) -> f32 {
        let y = if y > 0.0 { y + 6.0 } else { y };
        canvas.text_in(
            crate::canvas::Face::Medium,
            x,
            y + 2.0,
            layout::FONT_SIZE,
            title,
            color::text(),
        );
        y + 24.0
    }

    #[allow(clippy::too_many_arguments)]
    fn prop_field(
        &mut self,
        canvas: &mut Canvas,
        x: f32,
        y: f32,
        w: f32,
        label: &str,
        prop: UiProp,
        value: &str,
        placeholder: &str,
    ) -> f32 {
        canvas.text_clipped(
            x,
            y + 5.0,
            layout::FONT_SIZE,
            label,
            color::text_dim(),
            LABEL_W - 6.0,
        );
        let field = Rect::new(x + LABEL_W, y, w - LABEL_W, ROW_H - 4.0);
        self.text_box(canvas, field, prop, value, placeholder);
        y + ROW_H
    }

    fn text_box(
        &mut self,
        canvas: &mut Canvas,
        field: Rect,
        prop: UiProp,
        value: &str,
        placeholder: &str,
    ) {
        let numeric = !matches!(
            prop,
            UiProp::Name
                | UiProp::Text
                | UiProp::Title
                | UiProp::Font
                | UiProp::ThemeFont
                | UiProp::SceneEntity
                | UiProp::Bind
                | UiProp::OverrideText(_)
                | UiProp::PlaceEntity
                | UiProp::PlaceAttribute
                | UiProp::Points
        );
        self.field_box(
            canvas,
            field,
            EditTarget::UiProp(prop),
            numeric,
            value,
            placeholder,
        );
    }

    /// A text field editing `target` (committed through
    /// [`Ui::commit_edit`]); a click on a `numeric` one selects it all.
    pub(super) fn field_box(
        &mut self,
        canvas: &mut Canvas,
        field: Rect,
        target: EditTarget,
        numeric: bool,
        value: &str,
        placeholder: &str,
    ) {
        if !self.row_visible(field) {
            return;
        }
        let editing = self.edit.as_ref().is_some_and(|e| e.target == target);
        canvas.fill_rounded(
            field.x,
            field.y,
            field.w,
            field.h,
            layout::RADIUS,
            color::field(),
        );
        let border = if editing {
            color::accent()
        } else {
            color::border()
        };
        canvas.stroke_rounded(
            field.x,
            field.y,
            field.w,
            field.h,
            layout::RADIUS,
            border,
            1.0,
        );
        if editing {
            self.draw_edit_text(canvas, field, field.x + 6.0);
            return;
        }
        let (text, c) = if value.is_empty() {
            (placeholder, color::text_faint())
        } else {
            (value, color::text())
        };
        canvas.text_clipped(
            field.x + 6.0,
            field.y + (field.h - layout::FONT_SIZE) / 2.0 - 1.0,
            layout::FONT_SIZE,
            text,
            c,
            field.w - 12.0,
        );
        if self.hot(field) {
            self.cursor = CursorHint::Text;
            if self.p.pressed {
                if let Some(intent) = self.commit_edit() {
                    self.out.push(intent);
                }
                self.edit = Some(TextEdit {
                    id: 0,
                    target,
                    buffer: value.to_string(),
                    rect: field,
                    fresh: numeric,
                    attr: None,
                });
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn prop_colour(
        &mut self,
        canvas: &mut Canvas,
        x: f32,
        y: f32,
        w: f32,
        label: &str,
        prop: UiProp,
        set: Option<[f32; 4]>,
        shown: [f32; 4],
        placeholder: &str,
    ) -> f32 {
        canvas.text_clipped(
            x,
            y + 5.0,
            layout::FONT_SIZE,
            label,
            color::text_dim(),
            LABEL_W - 6.0,
        );
        let sw = Rect::new(x + LABEL_W, y + 2.0, ROW_H - 8.0, ROW_H - 8.0);
        canvas.fill_rounded(sw.x, sw.y, sw.w, sw.h, 3.0, rgba(shown));
        canvas.stroke_rounded(sw.x, sw.y, sw.w, sw.h, 3.0, color::border(), 1.0);
        let field = Rect::new(sw.x + sw.w + 6.0, y, w - LABEL_W - sw.w - 6.0, ROW_H - 4.0);
        self.text_box(
            canvas,
            field,
            prop,
            &set.map(hex).unwrap_or_default(),
            placeholder,
        );
        y + ROW_H
    }

    pub(super) fn prop_check(
        &mut self,
        canvas: &mut Canvas,
        x: f32,
        y: f32,
        w: f32,
        label: &str,
        on: bool,
    ) -> (f32, bool) {
        let row = Rect::new(x, y, w, ROW_H - 4.0);
        let hot = self.hot(row);
        canvas.text_clipped(
            x,
            y + 5.0,
            layout::FONT_SIZE,
            label,
            color::text_dim(),
            LABEL_W - 6.0,
        );
        let b = Rect::new(x + LABEL_W, y + 3.0, 16.0, 16.0);
        canvas.fill_rounded(
            b.x,
            b.y,
            b.w,
            b.h,
            3.0,
            if on { color::accent() } else { color::field() },
        );
        canvas.stroke_rounded(
            b.x,
            b.y,
            b.w,
            b.h,
            3.0,
            if hot {
                color::accent_soft()
            } else {
                color::border()
            },
            1.0,
        );
        if on {
            canvas.polyline(
                &[
                    (b.x + 4.0, b.y + 8.5),
                    (b.x + 7.0, b.y + 11.5),
                    (b.x + 12.5, b.y + 5.0),
                ],
                color::on_accent(),
                2.0,
            );
        }
        if hot {
            self.cursor = CursorHint::Pointer;
        }
        (y + ROW_H, hot && self.p.pressed)
    }

    pub(super) fn prop_menu(
        &mut self,
        canvas: &mut Canvas,
        x: f32,
        y: f32,
        w: f32,
        label: &str,
        value: &str,
    ) -> (f32, bool) {
        canvas.text_clipped(
            x,
            y + 5.0,
            layout::FONT_SIZE,
            label,
            color::text_dim(),
            LABEL_W - 6.0,
        );
        let b = Rect::new(x + LABEL_W, y, w - LABEL_W, ROW_H - 4.0);
        let hot = self.hot(b);
        canvas.fill_rounded(
            b.x,
            b.y,
            b.w,
            b.h,
            3.0,
            if hot { color::hover() } else { color::raised() },
        );
        canvas.text_clipped(
            b.x + 6.0,
            b.y + (b.h - layout::FONT_SIZE) / 2.0 - 1.0,
            layout::FONT_SIZE,
            value,
            color::text(),
            b.w - 24.0,
        );
        let (cx, cy) = (b.x + b.w - 11.0, b.y + b.h / 2.0);
        canvas.fill_polygon(
            &[(cx - 4.0, cy - 2.0), (cx + 4.0, cy - 2.0), (cx, cy + 3.0)],
            color::text_dim(),
        );
        if hot {
            self.cursor = CursorHint::Pointer;
        }
        (y + ROW_H, hot && self.p.pressed)
    }

    fn ui_status(&mut self, canvas: &mut Canvas, r: Rect, doc: &UiDoc, screen: &str, idx: usize) {
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::surface());
        canvas.fill_rect(r.x, r.y, r.w, 1.0, color::border());
        let names = doc.names();
        let twice: Vec<&str> = names
            .iter()
            .filter(|(_, n)| **n > 1)
            .map(|(k, _)| k.as_str())
            .collect();
        let count = tree_rows(doc).len();
        let dirty = self.code.tabs.get(idx).is_some_and(|t| t.buf.dirty());
        let mut text = format!(
            "ui \u{201c}{screen}\u{201d} · {count} node{} · {} named",
            if count == 1 { "" } else { "s" },
            names.len()
        );
        if dirty {
            text.push_str(" · unsaved (Ctrl+S)");
        }
        let c = if twice.is_empty() {
            color::text_dim()
        } else {
            text.push_str(" · names used twice: ");
            text.push_str(&twice.join(", "));
            color::warn()
        };
        if self
            .uied
            .drag
            .as_ref()
            .is_some_and(|d| d.moved && d.sign == (0.0, 0.0))
        {
            text = "A centred node stays centred: pick another anchor to move it".into();
        }
        canvas.text_clipped(
            r.x + 10.0,
            r.y + 4.0,
            layout::SMALL_SIZE,
            &text,
            c,
            r.w - 20.0,
        );
    }

    fn ui_broken(&mut self, canvas: &mut Canvas, r: Rect, error: &str) {
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::viewport_bg());
        let w = (r.w - 80.0).clamp(200.0, 640.0);
        let x = r.x + (r.w - w) / 2.0;
        let mut y = r.y + 60.0;
        canvas.text_in(
            crate::canvas::Face::Medium,
            x,
            y,
            16.0,
            "This UI document doesn't read",
            color::text(),
        );
        y += 30.0;
        for line in super::code_view::wrap(error, 80).iter().take(8) {
            canvas.text_clipped(x, y, layout::FONT_SIZE, line, color::danger(), w);
            y += 20.0;
        }
        y += 14.0;
        if self.button(
            canvas,
            Rect::new(x, y, 140.0, 30.0),
            "Fix it as Text",
            ButtonStyle::Accent,
        ) {
            self.set_ui_source(true);
        }
    }

    /// The bar above a UI document shown as text.
    pub(super) fn ui_source_bar(&mut self, canvas: &mut Canvas, r: Rect) {
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::surface());
        canvas.fill_rect(r.x, r.y + r.h - 1.0, r.w, 1.0, color::border());
        canvas.text(
            r.x + 12.0,
            r.y + (r.h - layout::SMALL_SIZE) / 2.0 - 1.0,
            layout::SMALL_SIZE,
            "The UI document as text",
            color::text_dim(),
        );
        if self.button(
            canvas,
            Rect::new(r.x + r.w - 128.0, r.y + 4.0, 120.0, r.h - 8.0),
            "Back to the Editor",
            ButtonStyle::Ghost,
        ) {
            self.set_ui_source(false);
        }
    }
}

/// The small ▾ at the right of a button that opens a menu.
pub(super) fn menu_caret(canvas: &mut Canvas, r: Rect, c: Color) {
    let (cx, cy) = (r.x + r.w - 13.0, r.y + r.h / 2.0);
    canvas.fill_polygon(
        &[(cx - 4.0, cy - 2.0), (cx + 4.0, cy - 2.0), (cx, cy + 3.0)],
        c,
    );
}

/// How a node's margin moves it per axis for its anchor: +1 (towards the
/// right / bottom), -1, or 0 (centred: the margin doesn't move it).
/// Whether the node at `path` is placed by its own `x, y` (top level, or
/// inside a frame) rather than by a layout.
fn is_free(doc: &UiDoc, path: &[usize]) -> bool {
    match path.split_last() {
        Some((_, [])) => true,
        Some((_, up)) => doc.node(up).is_some_and(|n| n.kind == NodeKind::Frame),
        None => false,
    }
}

/// The lines a moved node snaps to (UI units): the screen's edges and
/// middle, and the edges and middles of every other node placed beside it.
fn snap_lines(
    placed: &[uidoc::Placed],
    moving: &[&Vec<usize>],
    lead: &[usize],
    size: (f32, f32),
) -> (Vec<f32>, Vec<f32>) {
    let mut xs = vec![0.0, size.0 / 2.0, size.0];
    let mut ys = vec![0.0, size.1 / 2.0, size.1];
    let parent = &lead[..lead.len().saturating_sub(1)];
    for p in placed {
        let inside_moving = moving.iter().any(|m| p.path.starts_with(m));
        if inside_moving || p.rect[2] <= 0.0 || p.rect[3] <= 0.0 {
            continue;
        }
        // Siblings and the parent frame (not what's deep in other trees).
        let sibling = p.path.len() == lead.len() && p.path.starts_with(parent);
        if !(sibling || p.path == parent) {
            continue;
        }
        let [x, y, w, h] = p.rect;
        xs.extend([x, x + w / 2.0, x + w]);
        ys.extend([y, y + h / 2.0, y + h]);
    }
    (xs, ys)
}

/// Whether a property is one of version 2's (style, shapes, components,
/// placement).
fn is_v2_prop(prop: UiProp) -> bool {
    matches!(
        prop,
        UiProp::Fill
            | UiProp::GradientAngle
            | UiProp::GradientFrom
            | UiProp::GradientTo
            | UiProp::Border
            | UiProp::BorderColor
            | UiProp::Radius
            | UiProp::ShadowOffset
            | UiProp::ShadowBlur
            | UiProp::ShadowSpread
            | UiProp::ShadowColor
            | UiProp::Opacity
            | UiProp::Blur
            | UiProp::Points
            | UiProp::Bind
            | UiProp::OverrideText(_)
            | UiProp::PlaceEntity
            | UiProp::PlaceAttribute
            | UiProp::PlaceOffset
            | UiProp::PlaceRotation
            | UiProp::PlaceWidth
            | UiProp::PlaceReach
            | UiProp::PlaceScale
            | UiProp::PlacePivot
    )
}

/// The nodes of a component an instance can give other text: `(name
/// (empty: the root), its text)`, for those with text.
fn override_targets(root: &UiNode) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut first = true;
    root.walk(&mut |n| {
        let has_text = matches!(
            n.kind,
            NodeKind::Label
                | NodeKind::Button
                | NodeKind::Toggle
                | NodeKind::Progress
                | NodeKind::Image
        );
        if has_text && (first || !n.name.is_empty()) {
            out.push((
                if first { String::new() } else { n.name.clone() },
                n.text.clone(),
            ));
        }
        first = false;
    });
    out
}

/// The Align menu: label, hint.
const ALIGN_OPS: [(&str, &str); 8] = [
    ("Align left", "left edges"),
    ("Align centre", "middles, across"),
    ("Align right", "right edges"),
    ("Align top", "top edges"),
    ("Align middle", "middles, up and down"),
    ("Align bottom", "bottom edges"),
    ("Distribute across", "equal gaps, left to right"),
    ("Distribute down", "equal gaps, top to bottom"),
];

/// How far each box moves (UI units) for align operation `how` within
/// `bounds`.
fn align_moves(
    boxes: &[(Vec<usize>, [f32; 4])],
    bounds: [f32; 4],
    how: usize,
) -> Vec<(Vec<usize>, (f32, f32))> {
    let [bx, by, bw, bh] = bounds;
    if how >= 6 {
        let across = how == 6;
        let a = usize::from(!across);
        let mut order: Vec<&(Vec<usize>, [f32; 4])> = boxes.iter().collect();
        order.sort_by(|p, q| p.1[a].total_cmp(&q.1[a]));
        if order.len() < 3 {
            return Vec::new();
        }
        let used: f32 = order.iter().map(|b| b.1[a + 2]).sum();
        let span = if across { bw } else { bh };
        #[allow(clippy::cast_precision_loss)]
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

fn margin_signs(anchor: &str) -> (f32, f32) {
    let sign = |f: f32| {
        if f < 0.25 {
            1.0
        } else if f > 0.75 {
            -1.0
        } else {
            0.0
        }
    };
    match uidoc::anchor_fractions(anchor) {
        Some((fx, fy)) if !anchor.is_empty() => (sign(fx), sign(fy)),
        _ => (1.0, 1.0),
    }
}

/// A small glyph for the node kind in the tree (`None`: the screen).
fn draw_kind_glyph(canvas: &mut Canvas, kind: Option<NodeKind>, cx: f32, cy: f32) {
    let c = color::text_dim();
    let a = color::accent_soft();
    match kind {
        None => canvas.stroke_rect(cx - 6.0, cy - 4.5, 12.0, 9.0, a, 1.2),
        Some(NodeKind::Column) => {
            canvas.stroke_rect(cx - 5.0, cy - 6.0, 10.0, 12.0, c, 1.0);
            canvas.line(cx - 5.0, cy, cx + 5.0, cy, c, 1.0);
        }
        Some(NodeKind::Row) => {
            canvas.stroke_rect(cx - 6.0, cy - 5.0, 12.0, 10.0, c, 1.0);
            canvas.line(cx, cy - 5.0, cx, cy + 5.0, c, 1.0);
        }
        Some(NodeKind::Stack) => {
            canvas.stroke_rect(cx - 6.0, cy - 5.0, 9.0, 8.0, c, 1.0);
            canvas.stroke_rect(cx - 3.0, cy - 2.0, 9.0, 8.0, c, 1.0);
        }
        Some(NodeKind::Label) => {
            canvas.text(cx - 4.0, cy - 7.0, 11.0, "T", c);
        }
        Some(NodeKind::Button) => canvas.fill_rounded(cx - 6.0, cy - 4.0, 12.0, 8.0, 2.0, a),
        Some(NodeKind::Toggle) => {
            canvas.stroke_rect(cx - 4.5, cy - 4.5, 9.0, 9.0, c, 1.0);
            canvas.fill_rect(cx - 2.0, cy - 2.0, 4.0, 4.0, a);
        }
        Some(NodeKind::Slider) => {
            canvas.line(cx - 6.0, cy, cx + 6.0, cy, c, 1.5);
            canvas.fill_rect(cx - 1.0, cy - 4.0, 3.0, 8.0, a);
        }
        Some(NodeKind::Progress) => {
            canvas.stroke_rect(cx - 6.0, cy - 3.0, 12.0, 6.0, c, 1.0);
            canvas.fill_rect(cx - 5.0, cy - 2.0, 6.0, 4.0, a);
        }
        Some(NodeKind::Image) => {
            canvas.stroke_rect(cx - 6.0, cy - 5.0, 12.0, 10.0, c, 1.0);
            canvas.fill_polygon(
                &[
                    (cx - 5.0, cy + 4.0),
                    (cx - 1.0, cy - 1.0),
                    (cx + 2.0, cy + 2.0),
                    (cx + 5.0, cy + 4.0),
                ],
                a,
            );
        }
        Some(NodeKind::Space) => {
            canvas.line(cx - 5.0, cy - 4.0, cx + 5.0, cy - 4.0, c, 1.0);
            canvas.line(cx - 5.0, cy + 4.0, cx + 5.0, cy + 4.0, c, 1.0);
        }
        Some(NodeKind::Custom) => {
            canvas.stroke_circle(cx, cy, 5.5, c, 1.0);
            canvas.line(cx, cy, cx + 3.5, cy - 3.5, a, 1.5);
        }
        Some(NodeKind::Frame) => {
            canvas.stroke_rect(cx - 6.0, cy - 5.0, 12.0, 10.0, c, 1.0);
            canvas.line(cx - 6.0, cy - 2.0, cx + 6.0, cy - 2.0, c, 1.0);
        }
        Some(NodeKind::Rect) => canvas.fill_rounded(cx - 5.0, cy - 5.0, 10.0, 10.0, 2.0, a),
        Some(NodeKind::Ellipse) => canvas.fill_circle(cx, cy, 5.0, a),
        Some(NodeKind::Line) => canvas.line(cx - 5.0, cy + 5.0, cx + 5.0, cy - 5.0, a, 1.6),
        Some(NodeKind::Path) => canvas.fill_polygon(
            &[(cx, cy - 6.0), (cx + 6.0, cy + 5.0), (cx - 6.0, cy + 5.0)],
            a,
        ),
        Some(NodeKind::Instance) => {
            canvas.fill_polygon(
                &[
                    (cx, cy - 6.0),
                    (cx + 6.0, cy),
                    (cx, cy + 6.0),
                    (cx - 6.0, cy),
                ],
                Color::from_rgba8(180, 120, 255, 255),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Document;
    use crate::ui::Pointer;

    fn ctrl() -> Mods {
        Mods {
            ctrl: true,
            ..Mods::default()
        }
    }

    fn open_hud(tag: &str) -> (Ui, std::path::PathBuf, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("oberon-uied-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("ui").join("hud.ui.ron");
        UiDoc::template_hud().save(&path).unwrap();
        let mut ui = Ui::new();
        ui.open_code(&path, None);
        (ui, dir, path)
    }

    fn frame(ui: &mut Ui, canvas: &mut Canvas, p: Pointer) {
        let _ = ui.frame(canvas, &Document::starter(), p, None);
    }

    fn click(ui: &mut Ui, canvas: &mut Canvas, x: f32, y: f32) {
        let down = Pointer {
            x,
            y,
            pressed: true,
            down: true,
            ..Pointer::default()
        };
        frame(ui, canvas, down);
        frame(
            ui,
            canvas,
            Pointer {
                x,
                y,
                ..Pointer::default()
            },
        );
    }

    #[test]
    fn the_canvas_shows_string_table_keys_in_a_chosen_language() {
        let dir = std::env::temp_dir().join(format!("oberon-uied-{}-lang", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("ui").join("hud.ui.ron");
        let mut hud = UiDoc::template_hud();
        hud.nodes[0].children[0].text = "hud.score".into();
        hud.save(&path).unwrap();
        let mut ui = Ui::new();
        ui.open_code(&path, None);
        std::fs::create_dir_all(dir.join("lang")).unwrap();
        let font = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/oberon/shape_signal/fonts/MPLUSRounded1c-ShapeSignal.ttf");
        std::fs::create_dir_all(dir.join("fonts")).unwrap();
        std::fs::copy(font, dir.join("fonts/JP.ttf")).unwrap();
        std::fs::write(
            dir.join("lang/strings.csv"),
            "key,en,ja\n@name,English,日本語\n@font,,fonts/JP.ttf\nhud.score,SCORE,スコア\n",
        )
        .unwrap();
        let mut doc = Document::starter();
        doc.path = Some(dir.join("level.ron"));
        let mut canvas = Canvas::new(1600, 950);
        let _ = ui.frame(&mut canvas, &doc, Pointer::default(), None);
        assert_eq!(ui.strings.table.languages, ["en", "ja"]);
        assert_eq!(
            ui.ui_language().as_deref(),
            Some("en"),
            "the first language"
        );
        assert_eq!(canvas.fallback_font_count(), 1, "the ja font is loaded");

        // The menu lists the keys and each language; picking one shows it.
        ui.ui_doc_action(UiDocAction::Language(2));
        assert_eq!(ui.ui_language().as_deref(), Some("ja"));
        let mut shown = ui.ui_editor_doc().unwrap().clone();
        assert_eq!(
            shown.nodes[0].children[0].text, "hud.score",
            "the file keeps the key"
        );
        uidoc::translate(&mut shown, &ui.strings.table, "ja");
        assert_eq!(shown.nodes[0].children[0].text, "スコア");
        assert!(
            canvas.measure_text(14.0, "スコア") > 30.0,
            "drawn with the ja font"
        );
        ui.ui_doc_action(UiDocAction::Language(0));
        assert_eq!(ui.ui_language(), None, "the keys as written");
        let _ = ui.frame(&mut canvas, &doc, Pointer::default(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_ui_document_opens_in_the_editor_and_edits_round_trip_through_the_file() {
        let (mut ui, dir, path) = open_hud("edit");
        let mut canvas = Canvas::new(1600, 950);
        frame(&mut ui, &mut canvas, Pointer::default());
        assert!(ui.ui_editor_shown());
        assert_eq!(ui.ui_editor_doc().unwrap().nodes.len(), 1);

        // Select the health bar from the tree (row 3: Screen, Column, score, health).
        ui.uied.selected = Some(vec![0, 1]);
        ui.commit_ui_prop(UiProp::Value, "40");
        assert!((ui.ui_editor_doc().unwrap().node(&[0, 1]).unwrap().value - 40.0).abs() < 1e-6);
        ui.commit_ui_prop(UiProp::Name, " hp ");
        ui.commit_ui_prop(UiProp::Width, "");
        ui.commit_ui_prop(UiProp::Value, "lots");
        let n = ui.ui_editor_doc().unwrap().node(&[0, 1]).unwrap().clone();
        assert_eq!(n.name, "hp");
        assert!(n.width.is_none());
        assert!(
            (n.value - 40.0).abs() < 1e-6,
            "a bad number changes nothing"
        );

        // Add a button after it, then undo it with Ctrl+Z.
        ui.ui_doc_action(UiDocAction::Add(NodeKind::Button));
        assert_eq!(ui.uied.selected, Some(vec![0, 2]));
        assert_eq!(ui.ui_editor_doc().unwrap().nodes[0].children.len(), 3);
        ui.code.focused = true;
        assert!(ui.code_key(Key::Char('z'), ctrl()));
        frame(&mut ui, &mut canvas, Pointer::default());
        assert_eq!(ui.ui_editor_doc().unwrap().nodes[0].children.len(), 2);

        // Typing doesn't touch the text; Ctrl+S saves what the editor shows.
        ui.code_text("garbage");
        assert!(ui.code_key(Key::Char('s'), ctrl()));
        let saved = UiDoc::load(&path).unwrap();
        assert_eq!(saved.node(&[0, 1]).unwrap().name, "hp");
        assert!(std::fs::read_to_string(&path)
            .unwrap()
            .starts_with("// A UI screen"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keys_delete_copy_paste_and_nudge() {
        let (mut ui, dir, _) = open_hud("keys");
        let mut canvas = Canvas::new(1600, 950);
        frame(&mut ui, &mut canvas, Pointer::default());
        ui.code.focused = true;
        ui.uied.selected = Some(vec![0, 0]);
        assert!(ui.code_key(Key::Char('c'), ctrl()));
        assert!(ui.code_key(Key::Char('v'), ctrl()));
        let doc = ui.ui_editor_doc().unwrap().clone();
        assert_eq!(
            doc.nodes[0].children[1].name, "score_2",
            "a pasted copy gets a fresh name"
        );
        assert!(ui.code_key(Key::Delete, Mods::default()));
        assert_eq!(ui.ui_editor_doc().unwrap().nodes[0].children.len(), 2);

        // Arrows move the top-level column by its margin (Shift: by 10).
        ui.uied.selected = Some(vec![0]);
        let shift = Mods {
            shift: true,
            ..Mods::default()
        };
        assert!(ui.code_key(Key::Right, shift));
        assert!(ui.code_key(Key::Down, Mods::default()));
        let col = &ui.ui_editor_doc().unwrap().nodes[0];
        assert_eq!((col.x, col.y), (34.0, 25.0));
        // Tab walks the tree; Escape selects the screen.
        assert!(ui.code_key(Key::Tab, Mods::default()));
        assert_eq!(ui.uied.selected, Some(vec![0, 0]));
        assert!(ui.code_key(Key::Escape, Mods::default()));
        assert_eq!(ui.uied.selected, None);
        // Shortcuts the editor doesn't use go to the app.
        assert!(!ui.code_key(Key::Char('p'), ctrl()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clicking_the_canvas_selects_and_dragging_moves_by_the_margin() {
        let (mut ui, dir, _) = open_hud("canvas");
        let mut canvas = Canvas::new(1600, 950);
        frame(&mut ui, &mut canvas, Pointer::default());
        // Find the health bar on screen from the same layout the canvas uses.
        let v = ui.layout(1600.0, 950.0).viewport;
        let body = Rect::new(v.x, v.y + TOOLBAR_H, v.w, v.h - TOOLBAR_H - STATUS_H);
        let (tw, pw) = if body.w < 980.0 {
            (170.0, 250.0)
        } else {
            (210.0, 280.0)
        };
        let area = Rect::new(body.x + tw, body.y, body.w - tw - pw, body.h);
        let fit = ((area.w - 40.0) / 1280.0).min((area.h - 56.0) / 720.0);
        let sx = (area.x + (area.w - 1280.0 * fit) / 2.0).round();
        let sy = (area.y + 28.0 + (area.h - 28.0 - 720.0 * fit) / 2.0).round();
        let doc = ui.ui_editor_doc().unwrap().clone();
        let placed = uidoc::layout(&doc, &uidoc::Frame::new(&doc, (1280.0, 720.0)));
        let bar = placed.iter().find(|p| p.path == vec![0, 1]).unwrap();
        let (bx, by) = (
            sx + (bar.rect[0] + 10.0) * fit,
            sy + (bar.rect[1] + 5.0) * fit,
        );
        click(&mut ui, &mut canvas, bx, by);
        assert_eq!(ui.uied.selected, Some(vec![0, 1]));

        // Drag the column (by its bar) 100 units right: written once.
        let down = |x, y, pressed| Pointer {
            x,
            y,
            down: true,
            pressed,
            ..Pointer::default()
        };
        ui.uied.selected = None;
        // Press the column itself: in the gap between its label and bar.
        let col = placed.iter().find(|p| p.path == vec![0]).unwrap();
        let score = placed.iter().find(|p| p.path == vec![0, 0]).unwrap();
        let gap_y = score.rect[1] + score.rect[3] + 4.0;
        let (cx, cy) = (sx + (col.rect[0] + 2.0) * fit, sy + gap_y * fit);
        frame(&mut ui, &mut canvas, down(cx, cy, true));
        assert_eq!(ui.uied.selected, Some(vec![0]));
        frame(&mut ui, &mut canvas, down(cx + 50.0 * fit, cy, false));
        frame(&mut ui, &mut canvas, down(cx + 100.0 * fit, cy, false));
        assert!(
            (ui.ui_editor_doc().unwrap().nodes[0].x - 24.0).abs() < 1e-3,
            "not written mid-drag"
        );
        frame(
            &mut ui,
            &mut canvas,
            Pointer {
                x: cx + 100.0 * fit,
                y: cy,
                ..Pointer::default()
            },
        );
        assert!((ui.ui_editor_doc().unwrap().nodes[0].x - 124.0).abs() < 1.01);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Where the canvas draws the design screen: its corner and scale.
    fn screen_of(ui: &Ui) -> (f32, f32, f32) {
        let v = ui.layout(1600.0, 950.0).viewport;
        let body = Rect::new(v.x, v.y + TOOLBAR_H, v.w, v.h - TOOLBAR_H - STATUS_H);
        let (tw, pw) = if body.w < 980.0 {
            (170.0, 250.0)
        } else {
            (210.0, 280.0)
        };
        let area = Rect::new(body.x + tw, body.y, body.w - tw - pw, body.h);
        let fit = ((area.w - 40.0) / 1280.0).min((area.h - 56.0) / 720.0);
        let sx = (area.x + (area.w - 1280.0 * fit) / 2.0).round();
        let sy = (area.y + 28.0 + (area.h - 28.0 - 720.0 * fit) / 2.0).round();
        (sx, sy, fit)
    }

    fn drag(ui: &mut Ui, canvas: &mut Canvas, from: (f32, f32), to: (f32, f32)) {
        let down = |x, y, pressed| Pointer {
            x,
            y,
            down: true,
            pressed,
            ..Pointer::default()
        };
        frame(ui, canvas, down(from.0, from.1, true));
        let mid = (f32::midpoint(from.0, to.0), f32::midpoint(from.1, to.1));
        frame(ui, canvas, down(mid.0, mid.1, false));
        frame(ui, canvas, down(to.0, to.1, false));
        frame(
            ui,
            canvas,
            Pointer {
                x: to.0,
                y: to.1,
                ..Pointer::default()
            },
        );
    }

    #[test]
    fn handles_resize_and_nested_widgets_reorder() {
        let (mut ui, dir, _) = open_hud("resize");
        let mut canvas = Canvas::new(1600, 950);
        frame(&mut ui, &mut canvas, Pointer::default());
        let (sx, sy, fit) = screen_of(&ui);
        let doc = ui.ui_editor_doc().unwrap().clone();
        let placed = uidoc::layout(&doc, &uidoc::Frame::new(&doc, (1280.0, 720.0)));
        let bar = placed.iter().find(|p| p.path == vec![0, 1]).unwrap().rect;

        // The health bar's bottom handle: 30 units taller.
        ui.uied.selected = Some(vec![0, 1]);
        frame(&mut ui, &mut canvas, Pointer::default());
        let hx = sx + (bar[0] + bar[2] / 2.0) * fit;
        let hy = sy + (bar[1] + bar[3]) * fit;
        drag(&mut ui, &mut canvas, (hx, hy), (hx, hy + 30.0 * fit));
        let n = ui.ui_editor_doc().unwrap().node(&[0, 1]).unwrap().clone();
        assert!(
            (n.height.unwrap() - (bar[3] + 30.0)).abs() < 1.01,
            "{:?}",
            n.height
        );
        assert!(n.width.is_none(), "the bottom handle leaves the width");
        assert_eq!(ui.uied.selected, Some(vec![0, 1]));

        // Drag the score label below the bar: they change places.
        let doc = ui.ui_editor_doc().unwrap().clone();
        let placed = uidoc::layout(&doc, &uidoc::Frame::new(&doc, (1280.0, 720.0)));
        let score = placed.iter().find(|p| p.path == vec![0, 0]).unwrap().rect;
        let bar = placed.iter().find(|p| p.path == vec![0, 1]).unwrap().rect;
        ui.uied.selected = None;
        let from = (
            sx + (score[0] + 4.0) * fit,
            sy + (score[1] + score[3] / 2.0) * fit,
        );
        let to = (from.0, sy + (bar[1] + bar[3] + 6.0) * fit);
        drag(&mut ui, &mut canvas, from, to);
        let doc = ui.ui_editor_doc().unwrap();
        assert_eq!(doc.nodes[0].children[0].name, "health");
        assert_eq!(doc.nodes[0].children[1].name, "score");
        assert_eq!(ui.uied.selected, Some(vec![0, 1]), "it stays selected");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn completions_read_the_projects_ui_documents() {
        let (_, dir, path) = open_hud("names");
        let mut doc = UiDoc::load(&path).unwrap();
        doc.animations.push(uidoc::UiAnimation {
            name: "intro".into(),
            looping: false,
            length: 0.0,
            tracks: Vec::new(),
        });
        doc.save(&path).unwrap();
        std::fs::create_dir_all(dir.join("ui/menus")).unwrap();
        UiDoc::template_menu()
            .save(&dir.join("ui/menus/pause.ui.ron"))
            .unwrap();
        std::fs::write(dir.join("ui/broken.ui.ron"), "(nodes: [(kind: Nope)])").unwrap();
        let names = super::super::read_screen_names(&dir);
        let got: Vec<&str> = names.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(got, ["hud", "menus/pause"], "broken files are left out");
        assert_eq!(
            names[0].widgets,
            [
                ("score".to_string(), "label".to_string()),
                ("health".into(), "progress".into())
            ]
        );
        assert_eq!(names[0].animations, ["intro"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reorder_targets_follow_the_layout_axis() {
        let doc = UiDoc::parse(
            "(nodes: [(kind: Row, children: [(kind: Button), (kind: Button), (kind: Button)])])",
        )
        .unwrap();
        let placed = uidoc::layout(&doc, &uidoc::Frame::new(&doc, (1280.0, 720.0)));
        let r = |i: usize| placed.iter().find(|p| p.path == vec![0, i]).unwrap().rect;
        // The first button dropped past the last one's middle: last.
        let far = (r(2)[0] + r(2)[2] - 1.0, r(2)[1]);
        assert_eq!(
            reorder_target(&placed, &[0, 0], NodeKind::Row, far)
                .unwrap()
                .0,
            2
        );
        // Between the second and third: the middle.
        let mid = (r(1)[0] + r(1)[2] * 0.75, r(1)[1]);
        assert_eq!(
            reorder_target(&placed, &[0, 0], NodeKind::Row, mid)
                .unwrap()
                .0,
            1
        );
        // The last one dropped at the start: first.
        assert_eq!(
            reorder_target(&placed, &[0, 2], NodeKind::Row, (-5.0, 0.0))
                .unwrap()
                .0,
            0
        );
        assert!(reorder_target(&placed[..2], &[0, 0], NodeKind::Row, far).is_none());
    }

    #[test]
    fn image_widgets_pick_files_and_fit() {
        let (mut ui, dir, _) = open_hud("image");
        ui.project_root.clone_from(&dir);
        std::fs::create_dir_all(dir.join("art")).unwrap();
        image::RgbaImage::from_pixel(16, 8, image::Rgba([200, 30, 30, 255]))
            .save(dir.join("art/frame.png"))
            .unwrap();
        let mut canvas = Canvas::new(1600, 950);
        frame(&mut ui, &mut canvas, Pointer::default());
        ui.uied.selected = Some(vec![0, 1]);
        ui.ui_doc_action(UiDocAction::Add(NodeKind::Image));
        let path = ui.uied.selected.clone().unwrap();
        ui.uied.image_choices = super::super::sprite2d::project_images(&dir);
        assert_eq!(ui.uied.image_choices, ["art/frame.png"]);
        ui.ui_doc_action(UiDocAction::PickImage(0));
        ui.ui_doc_action(UiDocAction::Fit(2));
        ui.commit_ui_prop(UiProp::Region, "0, 0, 8, 8");
        ui.commit_ui_prop(UiProp::Slice, "3");
        ui.commit_ui_prop(UiProp::Region, "8, 8");
        let n = ui.ui_editor_doc().unwrap().node(&path).unwrap().clone();
        assert_eq!(n.text, "art/frame.png");
        assert_eq!(n.fit, "contain");
        assert_eq!(
            n.region,
            Some([0.0, 0.0, 8.0, 8.0]),
            "a bad region changes nothing"
        );
        assert!((n.slice - 3.0).abs() < 1e-6);
        ui.commit_ui_prop(UiProp::Region, "");
        ui.ui_doc_action(UiDocAction::Fit(0));
        let n = ui.ui_editor_doc().unwrap().node(&path).unwrap().clone();
        assert_eq!((n.region, n.fit.as_str()), (None, ""));
        // The canvas draws the picture (and the props read its size).
        frame(&mut ui, &mut canvas, Pointer::default());
        let pic = ui.uied.images.picture(&dir.join("art/frame.png")).unwrap();
        assert_eq!((pic.width, pic.height), (16, 8));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn animations_are_made_by_typing_keys() {
        let (mut ui, dir, _) = open_hud("anim");
        let mut canvas = Canvas::new(1600, 950);
        frame(&mut ui, &mut canvas, Pointer::default());
        let prop = |p: &str| uidoc::ANIM_PROPERTIES.iter().position(|x| *x == p).unwrap();
        let ease = |e: &str| uidoc::ANIM_EASES.iter().position(|x| *x == e).unwrap();

        // An unnamed widget can't be animated.
        ui.uied.selected = Some(vec![0]);
        ui.commit_ui_prop(UiProp::KeyValue, "5");
        assert_eq!(ui.ui_editor_doc().unwrap().animations, vec![]);

        // The score slides in: a key at 0 makes the first animation.
        ui.uied.selected = Some(vec![0, 0]);
        ui.ui_anim_action(UiAnimAction::Property(prop("y")));
        ui.ui_anim_action(UiAnimAction::Ease(ease("out_cubic")));
        ui.commit_ui_prop(UiProp::KeyValue, "-40");
        ui.commit_ui_prop(UiProp::AnimTime, "0.5");
        ui.ui_anim_action(UiAnimAction::Ease(ease("linear")));
        ui.commit_ui_prop(UiProp::KeyValue, "0");
        ui.commit_ui_prop(UiProp::AnimTime, "0");
        ui.ui_anim_action(UiAnimAction::Ease(ease("in_back")));
        let doc = ui.ui_editor_doc().unwrap().clone();
        let anim = &doc.animations[0];
        assert_eq!(anim.name, "intro");
        assert_eq!(anim.tracks.len(), 1);
        let keys = &anim.tracks[0].keys;
        assert_eq!(
            (
                anim.tracks[0].target.as_str(),
                anim.tracks[0].property.as_str()
            ),
            ("score", "y")
        );
        assert_eq!(keys.len(), 2);
        assert_eq!(
            keys[0].ease, "in_back",
            "the ease menu changes the key at the playhead"
        );
        assert_eq!(keys[1].ease, "", "linear stays out of the file");
        assert_eq!(keys[1].value, uidoc::AnimValue::Number(0.0));

        // Colours as hex; the whole screen when nothing is selected.
        ui.ui_anim_action(UiAnimAction::Property(prop("color")));
        ui.commit_ui_prop(UiProp::KeyValue, "#ff0000");
        ui.commit_ui_prop(UiProp::KeyValue, "red-ish");
        ui.uied.selected = None;
        ui.ui_anim_action(UiAnimAction::Property(prop("opacity")));
        ui.commit_ui_prop(UiProp::KeyValue, "0");
        let doc = ui.ui_editor_doc().unwrap().clone();
        let tracks = &doc.animations[0].tracks;
        assert!(
            matches!(tracks[1].keys[0].value, uidoc::AnimValue::Color(c) if c[0] > 0.99 && c[1] < 0.01)
        );
        assert_eq!(tracks[2].target, "");

        // Name, length, show / hide, a second animation and deleting.
        ui.edit_ui_doc(|d, _| d.show_animation = "intro".into());
        ui.commit_ui_prop(UiProp::AnimName, "enter");
        ui.commit_ui_prop(UiProp::AnimLength, "2");
        let doc = ui.ui_editor_doc().unwrap().clone();
        assert_eq!(doc.show_animation, "enter", "renaming follows");
        assert!((doc.animations[0].duration() - 2.0).abs() < 1e-6);
        ui.ui_anim_action(UiAnimAction::New);
        assert_eq!(ui.uied.anim.shown, 1);
        ui.commit_ui_prop(UiProp::AnimName, "enter");
        assert_eq!(
            ui.ui_editor_doc().unwrap().animations[1].name,
            "anim2",
            "names stay unique"
        );
        ui.ui_anim_action(UiAnimAction::Delete);
        assert_eq!(ui.ui_editor_doc().unwrap().animations.len(), 1);

        // Playing previews it on the canvas, and the file reads back.
        ui.uied.anim.playing = Some((std::time::Instant::now(), 0.3));
        ui.uied.anim.preview = true;
        frame(&mut ui, &mut canvas, Pointer::default());
        assert!(ui.uied.anim.time >= 0.3);
        let text = ui.code.tabs[ui.code.active.unwrap()].buf.text();
        let back = UiDoc::parse(&text).unwrap();
        assert_eq!(&back, ui.ui_editor_doc().unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_documents_edit_as_json_and_keep_other_tools_data() {
        let dir = std::env::temp_dir().join(format!("oberon-uied-{}-json", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("ui").join("hud.ui.json");
        let mut hud = UiDoc::template_hud();
        let studio = crate::json::Json::parse(r#"{"guides": [640, 360]}"#).unwrap();
        hud.extensions.insert("x-studio".into(), studio.clone());
        hud.nodes[0].children[1]
            .extensions
            .insert("x-studio".into(), crate::json::Json::Bool(true));
        hud.save(&path).unwrap();
        let mut ui = Ui::new();
        ui.open_code(&path, None);
        let mut canvas = Canvas::new(1600, 950);
        frame(&mut ui, &mut canvas, Pointer::default());
        assert!(ui.ui_editor_shown(), "a .ui.json opens in the UI editor");
        assert_eq!(ui.ui_editor_doc().unwrap(), &hud);

        ui.uied.selected = Some(vec![0, 1]);
        ui.commit_ui_prop(UiProp::Value, "40");
        ui.ui_doc_action(UiDocAction::Add(NodeKind::Button));
        let text = ui.code.tabs[ui.code.active.unwrap()].buf.text();
        assert!(text.starts_with("{\n  \"$schema\""), "still JSON: {text}");
        ui.code.focused = true;
        assert!(ui.code_key(Key::Char('s'), ctrl()));
        let saved = UiDoc::load(&path).unwrap();
        assert!((saved.node(&[0, 1]).unwrap().value - 40.0).abs() < 1e-6);
        assert_eq!(saved.nodes[0].children.len(), 3);
        assert_eq!(
            saved.extensions["x-studio"], studio,
            "the document's extensions stay"
        );
        assert_eq!(
            saved.node(&[0, 1]).unwrap().extensions["x-studio"],
            crate::json::Json::Bool(true),
            "and the node's"
        );
        assert!(!dir.join("ui").join("hud.ui.ron").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_document_offers_the_text_view() {
        let dir = std::env::temp_dir().join(format!("oberon-uied-{}-broken", std::process::id()));
        let path = dir.join("ui").join("bad.ui.ron");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "(nodes: [(kind: Buton)])").unwrap();
        let mut ui = Ui::new();
        ui.open_code(&path, None);
        let mut canvas = Canvas::new(1280, 800);
        frame(&mut ui, &mut canvas, Pointer::default());
        assert!(ui.ui_editor_shown());
        assert!(ui.ui_editor_doc().is_none());
        ui.set_ui_source(true);
        assert!(!ui.ui_editor_shown());
        frame(&mut ui, &mut canvas, Pointer::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn open_doc(tag: &str, doc: &UiDoc) -> (Ui, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("oberon-uied-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("ui").join("menu.ui.json");
        doc.save(&path).unwrap();
        let mut ui = Ui::new();
        ui.open_code(&path, None);
        (ui, dir)
    }

    /// Two rects at the top left and one at (600, 300), no anchors.
    fn shapes_doc() -> UiDoc {
        let rect = |x: f32, y: f32, name: &str| {
            let mut n = UiNode::new(NodeKind::Rect);
            n.name = name.into();
            n.x = x;
            n.y = y;
            n.width = Some(100.0);
            n.height = Some(50.0);
            n
        };
        UiDoc {
            nodes: vec![
                rect(100.0, 100.0, "a"),
                rect(300.0, 160.0, "b"),
                rect(600.0, 300.0, "c"),
            ],
            ..UiDoc::default()
        }
    }

    #[test]
    fn shift_click_and_marquee_select_several_and_they_move_together() {
        let (mut ui, dir) = open_doc("multi", &shapes_doc());
        let mut canvas = Canvas::new(1600, 950);
        frame(&mut ui, &mut canvas, Pointer::default());
        let (sx, sy, fit) = screen_of(&ui);
        let at = |x: f32, y: f32| (sx + x * fit, sy + y * fit);
        let (ax, ay) = at(120.0, 120.0);
        click(&mut ui, &mut canvas, ax, ay);
        assert_eq!(ui.uied.selected, Some(vec![0]));
        let (bx, by) = at(320.0, 180.0);
        let shift_click = |ui: &mut Ui, canvas: &mut Canvas, x: f32, y: f32| {
            let p = Pointer {
                x,
                y,
                pressed: true,
                down: true,
                shift: true,
                ..Pointer::default()
            };
            frame(ui, canvas, p);
            frame(
                ui,
                canvas,
                Pointer {
                    x,
                    y,
                    shift: true,
                    ..Pointer::default()
                },
            );
        };
        shift_click(&mut ui, &mut canvas, bx, by);
        let doc = ui.ui_editor_doc().unwrap().clone();
        assert_eq!(ui.ui_selection(&doc), vec![vec![0], vec![1]]);
        // Arrow keys nudge both.
        ui.code.focused = true;
        assert!(ui.ui_editor_key(Key::Right, Mods::default()));
        let doc = ui.ui_editor_doc().unwrap().clone();
        assert_eq!(
            (doc.nodes[0].x, doc.nodes[1].x, doc.nodes[2].x),
            (101.0, 301.0, 600.0)
        );
        // Dragging one moves the other too (Alt: no snapping).
        let (fx, fy) = at(140.0, 120.0);
        let alt = |x, y, pressed, down| Pointer {
            x,
            y,
            pressed,
            down,
            alt: true,
            ..Pointer::default()
        };
        frame(&mut ui, &mut canvas, alt(fx, fy, true, true));
        frame(&mut ui, &mut canvas, alt(fx + 20.0 * fit, fy, false, true));
        frame(
            &mut ui,
            &mut canvas,
            alt(fx + 40.0 * fit, fy + 10.0 * fit, false, true),
        );
        frame(
            &mut ui,
            &mut canvas,
            alt(fx + 40.0 * fit, fy + 10.0 * fit, false, false),
        );
        let doc = ui.ui_editor_doc().unwrap().clone();
        assert!((doc.nodes[0].x - 141.0).abs() < 1.01, "{}", doc.nodes[0].x);
        assert!((doc.nodes[1].x - 341.0).abs() < 1.01, "{}", doc.nodes[1].x);
        assert!((doc.nodes[1].y - 170.0).abs() < 1.01, "{}", doc.nodes[1].y);
        assert_eq!(doc.nodes[2].x, 600.0);
        // A marquee from empty space picks what it touches.
        let (m0x, m0y) = at(560.0, 280.0);
        let (m1x, m1y) = at(1000.0, 600.0);
        drag(&mut ui, &mut canvas, (m0x, m0y), (m1x, m1y));
        let doc = ui.ui_editor_doc().unwrap().clone();
        assert_eq!(ui.ui_selection(&doc), vec![vec![2]]);
        // Ctrl+A: everything at that level; Delete removes them all.
        assert!(ui.ui_editor_key(Key::Char('a'), ctrl()));
        assert_eq!(ui.ui_selection(&doc).len(), 3);
        assert!(ui.ui_editor_key(Key::Delete, Mods::default()));
        assert_eq!(ui.ui_editor_doc().unwrap().nodes.len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_moved_node_snaps_to_others_and_the_screen() {
        let (mut ui, dir) = open_doc("snap", &shapes_doc());
        let mut canvas = Canvas::new(1600, 950);
        frame(&mut ui, &mut canvas, Pointer::default());
        let (sx, sy, fit) = screen_of(&ui);
        let at = |x: f32, y: f32| (sx + x * fit, sy + y * fit);
        // Drag b so its left edge lands 3 units right of a's: it snaps.
        let from = at(320.0, 180.0);
        let to = at(320.0 - 197.0, 180.0 + 37.0);
        drag(&mut ui, &mut canvas, from, to);
        let doc = ui.ui_editor_doc().unwrap();
        assert_eq!(doc.nodes[1].x, 100.0, "snapped to a's left edge");
        assert!((doc.nodes[1].y - 197.0).abs() < 1.01, "{}", doc.nodes[1].y);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_wheel_zooms_about_the_pointer_and_the_badge_fits_again() {
        let (mut ui, dir) = open_doc("zoom", &shapes_doc());
        let mut canvas = Canvas::new(1600, 950);
        frame(&mut ui, &mut canvas, Pointer::default());
        let (sx, sy, fit) = screen_of(&ui);
        let (px, py) = (sx + 600.0 * fit, sy + 300.0 * fit);
        frame(
            &mut ui,
            &mut canvas,
            Pointer {
                x: px,
                y: py,
                scroll: 2.0,
                ..Pointer::default()
            },
        );
        let zoom = ui.uied.zoom;
        assert!((zoom - 1.15_f32.powi(2)).abs() < 1e-3, "{zoom}");
        // The point under the pointer stays: c is still there.
        frame(&mut ui, &mut canvas, Pointer::default());
        click(&mut ui, &mut canvas, px + 2.0, py + 2.0);
        assert_eq!(ui.uied.selected, Some(vec![2]));
        assert!(ui.ui_editor_key(Key::Char('0'), ctrl()));
        assert!((ui.uied.zoom - 1.0).abs() < 1e-6);
        assert_eq!(ui.uied.pan, (0.0, 0.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn align_distribute_and_group() {
        let (mut ui, dir) = open_doc("align", &shapes_doc());
        let mut canvas = Canvas::new(1600, 950);
        frame(&mut ui, &mut canvas, Pointer::default());
        ui.uied.selected = Some(vec![0]);
        ui.uied.multi = vec![vec![1], vec![2]];
        ui.ui_doc_action(UiDocAction::AlignNodes(0));
        let doc = ui.ui_editor_doc().unwrap().clone();
        assert!(
            doc.nodes.iter().all(|n| (n.x - 100.0).abs() < 1e-3),
            "left edges"
        );
        ui.ui_doc_action(UiDocAction::AlignNodes(5));
        let doc = ui.ui_editor_doc().unwrap().clone();
        assert!(
            doc.nodes.iter().all(|n| (n.y - 300.0).abs() < 1e-3),
            "bottom edges"
        );
        // Spread them across 100..900 with equal gaps.
        ui.edit_ui_doc(|d, _| {
            d.nodes[1].x = 200.0;
            d.nodes[2].x = 800.0;
        });
        ui.ui_doc_action(UiDocAction::AlignNodes(6));
        let doc = ui.ui_editor_doc().unwrap().clone();
        assert_eq!(doc.nodes[1].x, 450.0);
        // One node aligns in the screen.
        ui.uied.multi.clear();
        ui.ui_doc_action(UiDocAction::AlignNodes(1));
        assert_eq!(ui.ui_editor_doc().unwrap().nodes[0].x, 590.0);
        // Ctrl+G puts the selection in a frame that keeps them in place.
        ui.uied.selected = Some(vec![1]);
        ui.uied.multi = vec![vec![2]];
        ui.code.focused = true;
        assert!(ui.ui_editor_key(Key::Char('g'), ctrl()));
        let doc = ui.ui_editor_doc().unwrap().clone();
        assert_eq!(doc.nodes.len(), 2);
        let group = &doc.nodes[1];
        assert_eq!(group.kind, NodeKind::Frame);
        assert_eq!((group.x, group.y, group.width), (450.0, 300.0, Some(450.0)));
        assert_eq!((group.children[0].x, group.children[1].x), (0.0, 350.0));
        assert_eq!(ui.uied.selected, Some(vec![1]));
        let placed = uidoc::layout(&doc, &uidoc::Frame::new(&doc, (1280.0, 720.0)));
        let c = placed.iter().find(|p| p.path == vec![1, 1]).unwrap();
        assert_eq!((c.rect[0], c.rect[1]), (800.0, 300.0), "where it was");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn styles_are_typed_copied_and_pasted() {
        let (mut ui, dir) = open_doc("style", &shapes_doc());
        let mut canvas = Canvas::new(1600, 950);
        frame(&mut ui, &mut canvas, Pointer::default());
        ui.uied.selected = Some(vec![0]);
        ui.commit_ui_prop(UiProp::Fill, "#ff0000");
        ui.commit_ui_prop(UiProp::Radius, "4, 8, 0, 0");
        ui.commit_ui_prop(UiProp::Border, "2");
        ui.commit_ui_prop(UiProp::ShadowOffset, "0, 6");
        ui.commit_ui_prop(UiProp::Opacity, "0.5");
        ui.commit_ui_prop(UiProp::Radius, "lots");
        ui.ui_doc_action(UiDocAction::Gradient(2));
        ui.commit_ui_prop(UiProp::GradientTo, "#0000ff");
        let st = ui.selected_ui_node().unwrap().style.unwrap();
        assert_eq!(st.fill, Some([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(st.radii, Some([4.0, 8.0, 0.0, 0.0]));
        assert_eq!(st.border, 2.0);
        assert_eq!(st.shadow.map(|s| (s.x, s.y)), Some((0.0, 6.0)));
        assert_eq!(st.opacity, 0.5);
        let g = st.gradient.clone().unwrap();
        assert_eq!(g.kind, "radial");
        assert_eq!(g.stops[0].color, [1.0, 0.0, 0.0, 1.0], "from the fill");
        assert_eq!(g.stops[1].color, [0.0, 0.0, 1.0, 1.0]);
        // Ctrl+Alt+C / Ctrl+Alt+V copy it onto the others.
        ui.code.focused = true;
        let ctrl_alt = Mods {
            ctrl: true,
            alt: true,
            ..Mods::default()
        };
        assert!(ui.ui_editor_key(Key::Char('c'), ctrl_alt));
        ui.uied.selected = Some(vec![1]);
        ui.uied.multi = vec![vec![2]];
        assert!(ui.ui_editor_key(Key::Char('v'), ctrl_alt));
        let doc = ui.ui_editor_doc().unwrap().clone();
        assert_eq!(doc.nodes[1].style.as_ref(), Some(&st));
        assert_eq!(doc.nodes[2].style.as_ref(), Some(&st));
        assert_eq!(doc.written_version(), 2);
        // Points: typed as pairs.
        ui.ui_doc_action(UiDocAction::Add(NodeKind::Path));
        ui.commit_ui_prop(UiProp::Points, "0,0 10,0 5,8");
        assert_eq!(
            ui.selected_ui_node().unwrap().points,
            [(0.0, 0.0), (10.0, 0.0), (5.0, 8.0)]
        );
        ui.commit_ui_prop(UiProp::Points, "1,2 3");
        assert_eq!(
            ui.selected_ui_node().unwrap().points.len(),
            3,
            "odd numbers change nothing"
        );
        // It draws (the triangles reach the canvas).
        frame(&mut ui, &mut canvas, Pointer::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn components_are_made_used_overridden_and_detached() {
        let mut doc = UiDoc::template_hud();
        doc.nodes[0].name = "stats".into();
        let (mut ui, dir) = open_doc("comp", &doc);
        let mut canvas = Canvas::new(1600, 950);
        frame(&mut ui, &mut canvas, Pointer::default());
        ui.uied.selected = Some(vec![0]);
        ui.ui_doc_action(UiDocAction::MakeComponent);
        let doc = ui.ui_editor_doc().unwrap().clone();
        assert_eq!(doc.components.len(), 1);
        assert_eq!(doc.components[0].name, "Stats");
        assert_eq!(doc.nodes[0].kind, NodeKind::Instance);
        assert_eq!(doc.nodes[0].name, "stats");
        assert_eq!(doc.nodes[0].anchor, "top_left");
        // Insert another from the Components list and give it other text.
        ui.uied.selected = None;
        ui.ui_doc_action(UiDocAction::InsertComponent(0));
        let path = ui.uied.selected.clone().unwrap();
        assert_eq!(path, vec![1]);
        let targets = override_targets(&doc.components[0].node);
        let score = targets.iter().position(|t| t.0 == "score").unwrap();
        ui.commit_ui_prop(UiProp::OverrideText(score), "Lives 3");
        let doc = ui.ui_editor_doc().unwrap().clone();
        let inst = &doc.nodes[1];
        assert_eq!(inst.overrides["score"].text.as_deref(), Some("Lives 3"));
        let placed = uidoc::layout(&doc, &uidoc::Frame::new(&doc, (1280.0, 720.0)));
        assert!(placed
            .iter()
            .any(|p| p.path == vec![1] && p.node.as_ref().is_some_and(|n| n.text == "Lives 3")));
        // The canvas draws instances; clicking one selects the instance.
        frame(&mut ui, &mut canvas, Pointer::default());
        // Detach: plain nodes again, the override kept.
        ui.ui_doc_action(UiDocAction::Detach);
        let doc = ui.ui_editor_doc().unwrap().clone();
        assert_eq!(doc.nodes[1].kind, NodeKind::Column);
        assert!(doc.nodes[1].children.iter().any(|c| c.text == "Lives 3"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn placement_and_scene_keys_are_set_from_the_panel() {
        let (mut ui, dir) = open_doc("place", &shapes_doc());
        let mut canvas = Canvas::new(1600, 950);
        frame(&mut ui, &mut canvas, Pointer::default());
        ui.ui_doc_action(UiDocAction::Placement(2));
        ui.commit_ui_prop(UiProp::PlaceEntity, "Enemy*");
        ui.commit_ui_prop(UiProp::PlacePivot, "0.5, 0.5");
        ui.commit_ui_prop(UiProp::PlaceOffset, "0, 2");
        let p = ui.ui_editor_doc().unwrap().placement.clone().unwrap();
        assert_eq!(p.mode, "follow");
        assert_eq!(p.entity, "Enemy*");
        assert_eq!(p.pivot, (0.5, 0.5));
        assert_eq!(p.offset, [0.0, 2.2, 0.0], "a bad offset changes nothing");
        frame(&mut ui, &mut canvas, Pointer::default());
        ui.ui_doc_action(UiDocAction::Placement(0));
        assert!(ui.ui_editor_doc().unwrap().placement.is_none());
        // Scene keys: a camera shot at 0 s, an entity's clip at 0.5 s.
        ui.uied.selected = None;
        let shot = uidoc::ANIM_PROPERTIES.len();
        ui.ui_doc_action(UiDocAction::Anim(UiAnimAction::Property(shot)));
        ui.commit_ui_prop(UiProp::KeyValue, "MenuCam");
        let clip = shot + 4;
        ui.ui_doc_action(UiDocAction::Anim(UiAnimAction::Property(clip)));
        ui.commit_ui_prop(UiProp::AnimTime, "0.5");
        ui.commit_ui_prop(UiProp::KeyValue, "wave");
        assert_eq!(
            ui.ui_editor_doc().unwrap().animations[0].tracks.len(),
            1,
            "needs an entity"
        );
        ui.commit_ui_prop(UiProp::SceneEntity, "Hero");
        ui.commit_ui_prop(UiProp::KeyValue, "wave");
        let doc = ui.ui_editor_doc().unwrap().clone();
        let tracks = &doc.animations[0].tracks;
        assert_eq!(
            (tracks[0].target.as_str(), tracks[0].property.as_str()),
            ("@camera", "shot")
        );
        assert_eq!(
            tracks[0].keys[0].value,
            uidoc::AnimValue::Text("MenuCam".into())
        );
        assert_eq!(tracks[1].target, "@entity/Hero");
        assert_eq!(tracks[1].keys[0].time, 0.5);
        assert_eq!(doc.written_version(), 2);
        frame(&mut ui, &mut canvas, Pointer::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn coloured_triangles_reach_the_canvas() {
        use automata_renderer::vector::{tessellate, Outline, Paint, VectorStyle};
        let mut canvas = Canvas::new(64, 64);
        let tris = tessellate(
            [8.0, 8.0, 48.0, 48.0],
            &Outline::Rect { radii: [8.0; 4] },
            &VectorStyle {
                fill: Some(Paint::Linear {
                    angle: 90.0,
                    stops: vec![(0.0, [1.0, 0.0, 0.0, 1.0]), (1.0, [0.0, 0.0, 1.0, 1.0])],
                }),
                ..VectorStyle::default()
            },
        );
        canvas.fill_triangles(&tris);
        let px = |x: u32, y: u32| {
            let p = canvas.pixmap.pixel(x, y).unwrap();
            (p.red(), p.green(), p.blue(), p.alpha())
        };
        let left = px(12, 32);
        let right = px(52, 32);
        assert!(left.0 > 200 && left.2 < 60, "{left:?}");
        assert!(right.2 > 200 && right.0 < 60, "{right:?}");
        assert_eq!(px(2, 2).3, 0, "outside");
        assert_eq!(px(9, 9).3, 0, "the rounded corner is cut");
        // The clip holds.
        let mut clipped = Canvas::new(64, 64);
        clipped.set_clip(Some((0.0, 0.0, 32.0, 64.0)));
        clipped.fill_triangles(&tris);
        assert_eq!(clipped.pixmap.pixel(52, 32).unwrap().alpha(), 0);
        assert!(clipped.pixmap.pixel(20, 32).unwrap().alpha() > 0);
    }

    #[test]
    fn helpers() {
        assert_eq!(num(24.0), "24");
        assert_eq!(num(0.25), "0.25");
        assert_eq!(num(-0.0001), "0");
        assert_eq!(hex([1.0, 0.5, 0.0, 1.0]), "#ff8000");
        assert_eq!(hex([0.0, 0.0, 0.0, 0.5]), "#00000080");
        assert_eq!(margin_signs(""), (1.0, 1.0));
        assert_eq!(margin_signs("bottom_right"), (-1.0, -1.0));
        assert_eq!(margin_signs("top"), (0.0, 1.0));
    }
}
