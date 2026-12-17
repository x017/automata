//! The infinite canvas: frames (screens) drawn by the game's own painter,
//! loose layers, selection, handles, smart guides, and the drawing tools.

use oberon::ui::ui_editor::paint_document;
use oberon::uidoc::{NodeKind, UiNode};

use crate::app::Drag;
use crate::input::Button;
use crate::model::{Cam, Laid, Model, PenPath, Sel, Tool, ZOOM_RANGE};
use crate::ops::{self, Target};
use crate::theme::{self, color, size};
use crate::widgets::{alpha, Ctx, Id, R};

/// A smart guide (world units): a vertical line at `at` from `from` to
/// `to` in y, or a horizontal one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Guide {
    /// Vertical (an x) or horizontal (a y).
    pub vertical: bool,
    /// Where across.
    pub at: f32,
    /// Its extent along.
    pub from: f32,
    /// See `from`.
    pub to: f32,
}

/// Moving the selection.
#[derive(Debug, Clone)]
pub struct MoveDrag {
    /// The mouse at the start (world units).
    pub start: (f32, f32),
    /// The mouse at the start (pixels).
    pub start_px: (f32, f32),
    /// What's moving.
    pub items: Vec<Sel>,
    /// Where everything was at the start.
    pub laid: Vec<Laid>,
    /// It has moved past the threshold.
    pub moved: bool,
}

/// Resizing one thing by a handle.
#[derive(Debug, Clone)]
pub struct ResizeDrag {
    /// What's resized.
    pub s: Sel,
    /// The handle: -1 left/top, 0 middle, 1 right/bottom.
    pub hx: i8,
    /// See `hx`.
    pub hy: i8,
    /// Its box at the start (world units).
    pub rect: [f32; 4],
    /// The mouse at the start (world units).
    pub start: (f32, f32),
    /// Where everything was at the start.
    pub laid: Vec<Laid>,
}

/// The canvas text editor's field.
pub const TEXT_ID: Id = 0x7e57_c0de;

/// A world point on screen.
#[must_use]
pub fn to_screen(cam: Cam, view: R, p: (f32, f32)) -> (f32, f32) {
    (
        view.x + (p.0 - cam.x) * cam.zoom,
        view.y + (p.1 - cam.y) * cam.zoom,
    )
}

/// A screen point in the world.
#[must_use]
pub fn to_world(cam: Cam, view: R, p: (f32, f32)) -> (f32, f32) {
    (
        (p.0 - view.x) / cam.zoom + cam.x,
        (p.1 - view.y) / cam.zoom + cam.y,
    )
}

/// A world box on screen.
#[must_use]
pub fn box_on_screen(cam: Cam, view: R, b: [f32; 4]) -> R {
    let (x, y) = to_screen(cam, view, (b[0], b[1]));
    R::new(x, y, b[2] * cam.zoom, b[3] * cam.zoom)
}

/// The world point at the canvas' middle.
#[must_use]
pub fn view_center(m: &Model, view: R) -> (f32, f32) {
    to_world(m.cam(), view, view.center())
}

/// What a laid-out document shows on the canvas: its frame, or (the
/// loose layers) each top-level node.
#[must_use]
pub fn content_boxes(l: &Laid) -> Vec<[f32; 4]> {
    if l.size != (0.0, 0.0) {
        return vec![[l.origin.0, l.origin.1, l.size.0, l.size.1]];
    }
    l.placed
        .iter()
        .filter(|p| p.path.len() == 1 && p.node.is_none())
        .map(|p| {
            [
                l.origin.0 + p.rect[0],
                l.origin.1 + p.rect[1],
                p.rect[2],
                p.rect[3],
            ]
        })
        .collect()
}

/// Sets the canvas' clip to `r` inside `view`; returns the old clip.
fn clip_in(cx: &mut Ctx<'_>, r: R, view: R) -> Option<[i32; 4]> {
    let x0 = r.x.max(view.x);
    let y0 = r.y.max(view.y);
    let x1 = r.right().min(view.right());
    let y1 = r.bottom().min(view.bottom());
    cx.canvas
        .set_clip(Some((x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))))
}

/// A frame's title strip above it (pixels).
fn title_rect(cx: &mut Ctx<'_>, m: &Model, view: R, doc: usize) -> Option<R> {
    let e = m.entry(doc)?;
    if e.scratch {
        return None;
    }
    let r = box_on_screen(m.cam(), view, e.frame());
    let w = (cx.measure(size::SMALL, &e.title()) + 4.0).min(r.w.max(40.0));
    Some(R::new(r.x, r.y - 20.0, w, 18.0))
}

/// Whether every node down to `path` shows and isn't locked.
fn reachable(m: &Model, doc: usize, path: &[usize]) -> bool {
    let Some(e) = m.entry(doc) else { return false };
    (1..=path.len()).all(|k| {
        e.doc
            .node(&path[..k])
            .is_some_and(|n| n.visible && !crate::file::locked(n))
    })
}

/// The deepest thing under `wp` (world units): a node, or an empty frame.
#[must_use]
pub fn hit_deep(m: &Model, laid: &[Laid], wp: (f32, f32)) -> Option<Sel> {
    // Loose layers sit on top of the frames.
    let order = laid
        .iter()
        .filter(|l| l.size == (0.0, 0.0))
        .chain(laid.iter().filter(|l| l.size != (0.0, 0.0)).rev());
    for l in order {
        let screen = l.size != (0.0, 0.0);
        let [fx, fy, fw, fh] = l.rect(&[]).unwrap_or_default();
        let inside_frame = wp.0 >= fx && wp.0 < fx + fw && wp.1 >= fy && wp.1 < fy + fh;
        if screen && !inside_frame {
            continue;
        }
        for p in l.placed.iter().rev() {
            if p.node.is_some() {
                continue;
            }
            let [x, y, w, h] = p.rect;
            let (x, y) = (l.origin.0 + x, l.origin.1 + y);
            let slack = if w < 4.0 || h < 4.0 { 3.0 } else { 0.0 };
            if wp.0 >= x - slack
                && wp.0 < x + w + slack
                && wp.1 >= y - slack
                && wp.1 < y + h + slack
                && reachable(m, l.doc, &p.path)
            {
                return Some(Sel::node(l.doc, p.path.clone()));
            }
        }
        if screen {
            let empty = m.entry(l.doc).is_some_and(|e| e.doc.nodes.is_empty());
            return empty.then(|| Sel::frame(l.doc));
        }
    }
    None
}

/// What a click on `deep` selects: the top-level layer, or the sibling
/// level of what's selected (to drill in, double-click); `deepest` (Ctrl)
/// takes it as it is.
#[must_use]
pub fn pick(m: &Model, deep: &Sel, deepest: bool) -> Sel {
    if deepest || deep.is_frame() {
        return deep.clone();
    }
    // The deepest selected level that shares a parent with it.
    let mut depth = 1;
    for s in &m.sel {
        if s.doc != deep.doc || s.path.is_empty() {
            continue;
        }
        let up = &s.path[..s.path.len() - 1];
        if deep.path.len() >= s.path.len() && deep.path.starts_with(up) {
            depth = depth.max(s.path.len());
        }
    }
    Sel::node(deep.doc, deep.path[..depth.min(deep.path.len())].to_vec())
}

/// The canvas: input, then drawing.
#[allow(clippy::too_many_lines)]
pub fn run(
    m: &mut Model,
    cx: &mut Ctx<'_>,
    drag: &mut Option<Drag>,
    view: R,
    guides: &mut Vec<crate::canvas::Guide>,
) {
    let input = cx.input;
    let mouse = input.mouse;
    let toolbar = crate::toolbar::rect(view);
    let over =
        view.contains(mouse) && !toolbar.contains(mouse) && !cx.w.blocked && cx.w.active.is_none();
    let cam = m.cam();
    let wm = to_world(cam, view, mouse);
    guides.clear();

    // Zoom (Ctrl+wheel, pinch) about the mouse; the wheel pans.
    if over && (input.scroll != (0.0, 0.0) || input.pinch != 0.0) {
        let c = m.cam_mut();
        if input.mods.ctrl || input.pinch != 0.0 {
            let f = (input.scroll.1 * 0.0025 + input.pinch).exp();
            let z = (c.zoom * f).clamp(ZOOM_RANGE.0, ZOOM_RANGE.1);
            c.x = wm.0 - (mouse.0 - view.x) / z;
            c.y = wm.1 - (mouse.1 - view.y) / z;
            c.zoom = z;
        } else {
            let (sx, sy) = if input.mods.shift {
                (input.scroll.1, 0.0)
            } else {
                input.scroll
            };
            c.x -= sx / c.zoom;
            c.y -= sy / c.zoom;
        }
    }
    let cam = m.cam();
    let laid = m.laid();

    // Typing text on the canvas.
    let typing_here = m.canvas_text.is_some();

    // Presses.
    let hand = m.tool == Tool::Hand || input.space;
    if over && drag.is_none() && !typing_here {
        if input.pressed(Button::Middle) || (input.pressed(Button::Left) && hand) {
            *drag = Some(Drag::Pan {
                mouse,
                cam: (cam.x, cam.y),
            });
            cx.w.took_click = true;
        } else if input.pressed(Button::Right) {
            let hit = hit_deep(m, &laid, wm).map(|d| pick(m, &d, input.mods.ctrl));
            let title = (0..m.docs().len())
                .find(|&d| title_rect(cx, m, view, d).is_some_and(|r| r.contains(mouse)));
            let hit = title.map(Sel::frame).or(hit);
            if let Some(h) = hit {
                if !m.sel.contains(&h) {
                    m.sel = vec![h];
                }
            }
            let items = crate::app::App::context_menu(m);
            crate::app::App::open_menu(m, mouse, items);
        } else if input.pressed(Button::Left) && !cx.w.took_click {
            cx.w.took_click = true;
            press(m, cx, drag, view, &laid, wm);
        }
    }

    // Drags.
    match drag.clone() {
        Some(Drag::Pan { mouse: m0, cam: c0 }) => {
            let c = m.cam_mut();
            c.x = c0.0 - (mouse.0 - m0.0) / c.zoom;
            c.y = c0.1 - (mouse.1 - m0.1) / c.zoom;
            if !input.down(Button::Left) && !input.down(Button::Middle) {
                *drag = None;
            }
        }
        Some(Drag::Move(mut d)) => {
            let far = (mouse.0 - d.start_px.0)
                .abs()
                .max((mouse.1 - d.start_px.1).abs())
                >= 3.0;
            if far && !d.moved {
                d.moved = true;
                if input.mods.alt {
                    m.duplicate_selected(0.0);
                    d.items.clone_from(&m.sel);
                    d.laid = m.laid();
                } else {
                    m.checkpoint("");
                }
            }
            if d.moved {
                drag_move(m, &d, wm, guides, cam, input.mods.shift);
            }
            if input.released(Button::Left) || !input.down(Button::Left) {
                if d.moved {
                    drop_moved(m, &d, wm);
                }
                *drag = None;
            } else {
                *drag = Some(Drag::Move(d));
            }
        }
        Some(Drag::Resize(d)) => {
            drag_resize(m, &d, wm, input.mods.shift, input.mods.alt);
            if !input.down(Button::Left) {
                *drag = None;
            }
        }
        Some(Drag::Marquee { start, before }) => {
            let b = R::from_corners(start, wm);
            let mut sel = if input.mods.shift {
                before.clone()
            } else {
                Vec::new()
            };
            for s in marquee(m, &laid, [b.x, b.y, b.w, b.h]) {
                if !sel.contains(&s) {
                    sel.push(s);
                }
            }
            m.sel = sel;
            if !input.down(Button::Left) {
                *drag = None;
            }
        }
        Some(Drag::Create { kind, start }) => {
            if !input.down(Button::Left) {
                *drag = None;
                create(m, cx, kind, start, wm, input.mods.shift);
            }
        }
        _ => {}
    }

    // Hover.
    m.hover = if over && drag.is_none() {
        hit_deep(m, &laid, wm).map(|d| pick(m, &d, input.mods.ctrl))
    } else {
        None
    };

    // Drawing.
    let cam = m.cam();
    let laid = m.laid();
    let old = clip_in(cx, view, view);
    draw_grid(cx, cam, view);
    draw_docs(m, cx, view, &laid);
    draw_overlays(m, cx, view, &laid, drag.as_ref(), guides);
    if let Some(Drag::Marquee { start, .. }) = drag {
        let a = to_screen(cam, view, *start);
        let r = R::from_corners(a, mouse);
        cx.canvas
            .fill_rect(r.x, r.y, r.w, r.h, theme::select_soft(28));
        cx.canvas
            .stroke_rect(r.x, r.y, r.w, r.h, theme::select(), 1.0);
    }
    if let Some(Drag::Create { kind, start }) = drag {
        let a = to_screen(cam, view, *start);
        let b = constrain(a, mouse, input.mods.shift);
        if *kind == NodeKind::Line {
            cx.canvas.line(a.0, a.1, b.0, b.1, theme::select(), 1.5);
        } else {
            let r = R::from_corners(a, b);
            if *kind == NodeKind::Ellipse {
                cx.canvas.stroke_circle(
                    r.center().0,
                    r.center().1,
                    r.w.min(r.h) / 2.0,
                    theme::select(),
                    1.0,
                );
            }
            cx.canvas
                .stroke_rect(r.x, r.y, r.w, r.h, theme::select(), 1.0);
            size_pill(cx, r, r.w / cam.zoom, r.h / cam.zoom);
        }
    }
    draw_pen(m, cx, view, mouse);
    canvas_text(m, cx, view, &laid);
    cx.canvas.restore_clip(old);
}

/// A left press on the canvas: select, start moving / resizing / drawing.
fn press(
    m: &mut Model,
    cx: &mut Ctx<'_>,
    drag: &mut Option<Drag>,
    view: R,
    laid: &[Laid],
    wm: (f32, f32),
) {
    let input = cx.input;
    let mouse = input.mouse;
    let cam = m.cam();
    // Drawing tools.
    if m.tool == Tool::Pen {
        pen_click(m, laid, wm, mouse, input.double);
        return;
    }
    if let Some(kind) = m.tool.kind() {
        if m.tool == Tool::Text {
            // A click on existing text edits it.
            if let Some(d) = hit_deep(m, laid, wm) {
                if m.node(&d).is_some_and(|n| n.kind == NodeKind::Label) {
                    m.sel = vec![d.clone()];
                    start_text(m, cx, &d);
                    m.tool = Tool::Move;
                    return;
                }
            }
        }
        *drag = Some(Drag::Create { kind, start: wm });
        return;
    }
    // Resize handles of the one selected thing.
    if let Some(s) = m.single().cloned() {
        if let Some(r) = laid
            .iter()
            .find(|l| l.doc == s.doc)
            .and_then(|l| l.rect(&s.path))
        {
            let resizable = s.is_frame() && m.entry(s.doc).is_some_and(|e| !e.scratch)
                || m.node(&s).is_some_and(|n| ops::resizable(n.kind));
            if resizable {
                let sr = box_on_screen(cam, view, r);
                for (hx, hy, p) in handles(sr) {
                    if (mouse.0 - p.0).abs() <= size::HANDLE
                        && (mouse.1 - p.1).abs() <= size::HANDLE
                    {
                        m.checkpoint("");
                        *drag = Some(Drag::Resize(ResizeDrag {
                            s,
                            hx,
                            hy,
                            rect: r,
                            start: wm,
                            laid: laid.to_vec(),
                        }));
                        return;
                    }
                }
            }
        }
    }
    // Frame titles.
    let title = (0..m.docs().len())
        .rev()
        .find(|&d| title_rect(cx, m, view, d).is_some_and(|r| r.contains(mouse)));
    let hit = match title {
        Some(d) => Some(Sel::frame(d)),
        None => hit_deep(m, laid, wm).map(|d| {
            if input.double {
                d
            } else {
                pick(m, &d, input.mods.ctrl)
            }
        }),
    };
    // Double-click: type into text, or go a level deeper.
    if input.double {
        if let Some(s) = m.single().cloned() {
            if let Some(Sel { path, .. }) = &hit {
                let deeper =
                    path.len() > s.path.len() && path.starts_with(&s.path) && !s.is_frame();
                if deeper {
                    let next = Sel::node(s.doc, path[..=s.path.len()].to_vec());
                    m.sel = vec![next];
                    return;
                }
            }
            if m.node(&s).is_some_and(|n| {
                matches!(
                    n.kind,
                    NodeKind::Label | NodeKind::Button | NodeKind::Toggle
                )
            }) && hit.as_ref() == Some(&s)
            {
                start_text(m, cx, &s);
                return;
            }
            if title.is_some() && s.is_frame() {
                m.renaming = Some(s.clone());
                let t = m
                    .entry(s.doc)
                    .map(crate::file::Entry::title)
                    .unwrap_or_default();
                cx.w.start_edit(crate::panels::RENAME_ID, &t);
                return;
            }
        }
        if let Some(h) = &hit {
            m.sel = vec![pick(m, h, false)];
        }
        return;
    }
    match hit {
        Some(h) => {
            if input.mods.shift {
                if let Some(i) = m.sel.iter().position(|s| *s == h) {
                    m.sel.remove(i);
                    return;
                }
                m.sel.push(h);
            } else if !m.sel.contains(&h) {
                m.sel = vec![h];
            }
            *drag = Some(Drag::Move(MoveDrag {
                start: wm,
                start_px: mouse,
                items: m.sel.clone(),
                laid: laid.to_vec(),
                moved: false,
            }));
        }
        None => {
            *drag = Some(Drag::Marquee {
                start: wm,
                before: m.sel.clone(),
            });
            if !input.mods.shift {
                m.sel.clear();
            }
        }
    }
}

/// The eight resize handles of a box on screen: their side and centre.
fn handles(r: R) -> Vec<(i8, i8, (f32, f32))> {
    let mut out = Vec::new();
    for hy in -1..=1i8 {
        for hx in -1..=1i8 {
            if hx == 0 && hy == 0 {
                continue;
            }
            // Edge handles only when there's room.
            if (hx == 0 && r.w < 24.0) || (hy == 0 && r.h < 24.0) {
                continue;
            }
            let x = r.x + r.w * (f32::from(hx) + 1.0) / 2.0;
            let y = r.y + r.h * (f32::from(hy) + 1.0) / 2.0;
            out.push((hx, hy, (x, y)));
        }
    }
    out
}

/// Shift draws squares and 45° lines.
fn constrain(a: (f32, f32), b: (f32, f32), shift: bool) -> (f32, f32) {
    if !shift {
        return b;
    }
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let s = dx.abs().max(dy.abs());
    (a.0 + s * dx.signum(), a.1 + s * dy.signum())
}

/// Moves the dragged things by the mouse's travel, snapped to guides.
fn drag_move(
    m: &mut Model,
    d: &MoveDrag,
    wm: (f32, f32),
    guides: &mut Vec<Guide>,
    cam: Cam,
    shift: bool,
) {
    let mut dx = wm.0 - d.start.0;
    let mut dy = wm.1 - d.start.1;
    if shift {
        if dx.abs() > dy.abs() {
            dy = 0.0;
        } else {
            dx = 0.0;
        }
    }
    let rects: Vec<[f32; 4]> = d
        .items
        .iter()
        .filter_map(|s| {
            d.laid
                .iter()
                .find(|l| l.doc == s.doc)
                .and_then(|l| l.rect(&s.path))
        })
        .collect();
    let Some(b) = crate::app::union(&rects) else {
        return;
    };
    // Snap to what's around.
    let others = snap_targets(d);
    let tol = size::SNAP / cam.zoom;
    let (sx, gx) = snap_axis(
        [b[0] + dx, b[0] + dx + b[2] / 2.0, b[0] + dx + b[2]],
        &others,
        true,
        tol,
    );
    let (sy, gy) = snap_axis(
        [b[1] + dy, b[1] + dy + b[3] / 2.0, b[1] + dy + b[3]],
        &others,
        false,
        tol,
    );
    dx += sx;
    dy += sy;
    let moved = [b[0] + dx, b[1] + dy, b[2], b[3]];
    if let Some((at, o)) = gx {
        guides.push(Guide {
            vertical: true,
            at,
            from: o[1].min(moved[1]),
            to: (o[1] + o[3]).max(moved[1] + moved[3]),
        });
    }
    if let Some((at, o)) = gy {
        guides.push(Guide {
            vertical: false,
            at,
            from: o[0].min(moved[0]),
            to: (o[0] + o[2]).max(moved[0] + moved[2]),
        });
    }
    let (dx, dy) = (dx.round(), dy.round());
    // From where they started, so it doesn't drift.
    for (s, start) in d.items.iter().zip(&rects) {
        if s.is_frame() {
            if let Some(e) = m.entry_mut(s.doc) {
                e.set_pos((start[0] + dx, start[1] + dy));
            }
        } else {
            m.shift(&d.laid, s, dx, dy);
        }
    }
}

/// Boxes a dragged selection snaps to: its parent and siblings (for
/// frames: the other frames).
fn snap_targets(d: &MoveDrag) -> Vec<[f32; 4]> {
    let mut out = Vec::new();
    let Some(first) = d.items.first() else {
        return out;
    };
    if first.is_frame() {
        for l in &d.laid {
            if l.size != (0.0, 0.0) && !d.items.iter().any(|s| s.is_frame() && s.doc == l.doc) {
                out.push([l.origin.0, l.origin.1, l.size.0, l.size.1]);
            }
        }
        return out;
    }
    let Some(parent) = first.parent() else {
        return out;
    };
    let Some(l) = d.laid.iter().find(|l| l.doc == first.doc) else {
        return out;
    };
    if l.size != (0.0, 0.0) || !parent.path.is_empty() {
        if let Some(r) = l.rect(&parent.path) {
            out.push(r);
        }
    }
    for p in &l.placed {
        if p.node.is_some() || p.path.len() != first.path.len() || !p.path.starts_with(&parent.path)
        {
            continue;
        }
        if d.items
            .iter()
            .any(|s| s.doc == first.doc && s.path == p.path)
        {
            continue;
        }
        out.push([
            l.origin.0 + p.rect[0],
            l.origin.1 + p.rect[1],
            p.rect[2],
            p.rect[3],
        ]);
    }
    out
}

/// The nudge that lines one of `edges` (start, middle, end) up with an
/// edge or middle of one of `others`, and the guide it makes.
fn snap_axis(
    edges: [f32; 3],
    others: &[[f32; 4]],
    x: bool,
    tol: f32,
) -> (f32, Option<(f32, [f32; 4])>) {
    let mut best: Option<(f32, f32, [f32; 4])> = None;
    for o in others {
        let (a, len) = if x { (o[0], o[2]) } else { (o[1], o[3]) };
        for line in [a, a + len / 2.0, a + len] {
            for e in edges {
                let d = line - e;
                if d.abs() <= tol && best.is_none_or(|(bd, _, _)| d.abs() < bd.abs()) {
                    best = Some((d, line, *o));
                }
            }
        }
    }
    match best {
        Some((d, line, o)) => (d, Some((line, o))),
        None => (0.0, None),
    }
}

/// Where a dragged selection ends up when let go: into the frame or
/// layout under the mouse, or reordered in its own layout.
fn drop_moved(m: &mut Model, d: &MoveDrag, wm: (f32, f32)) {
    let nodes: Vec<Sel> = d.items.iter().filter(|s| !s.is_frame()).cloned().collect();
    if nodes.is_empty() || nodes.len() != d.items.len() {
        return;
    }
    let Some(parent) = nodes[0].parent() else {
        return;
    };
    if nodes.iter().any(|s| s.parent().as_ref() != Some(&parent)) {
        return;
    }
    let laid = m.laid();
    let t = m.target_at(&laid, wm, &nodes);
    let same = t.doc == parent.doc && t.parent == parent.path;
    let free = m.is_free(&nodes[0]);
    if same && free {
        return;
    }
    let at = if t.layout {
        layout_index(m, &laid, &t, wm, &nodes)
    } else {
        child_count(m, &t)
    };
    // The move itself was one undo step already; this joins it.
    m.move_many(&nodes, &t, at, true);
}

fn child_count(m: &Model, t: &Target) -> usize {
    let Some(e) = m.entry(t.doc) else { return 0 };
    if t.parent.is_empty() {
        e.doc.nodes.len()
    } else {
        e.doc.node(&t.parent).map_or(0, |n| n.children.len())
    }
}

/// Where in layout `t` a node dropped at `wm` goes: before the first child
/// whose middle is past the mouse.
fn layout_index(m: &Model, laid: &[Laid], t: &Target, wm: (f32, f32), skip: &[Sel]) -> usize {
    let across = m
        .entry(t.doc)
        .and_then(|e| e.doc.node(&t.parent))
        .is_some_and(|n| n.kind == NodeKind::Row);
    let Some(l) = laid.iter().find(|l| l.doc == t.doc) else {
        return 0;
    };
    let n = child_count(m, t);
    let mut at = 0;
    for i in 0..n {
        let mut p = t.parent.clone();
        p.push(i);
        if skip.iter().any(|s| s.doc == t.doc && s.path == p) {
            continue;
        }
        if let Some(r) = l.rect(&p) {
            let mid = if across {
                r[0] + r[2] / 2.0
            } else {
                r[1] + r[3] / 2.0
            };
            if (if across { wm.0 } else { wm.1 }) > mid {
                at = i + 1;
            }
        }
    }
    at
}

/// Resizes by a handle.
fn drag_resize(m: &mut Model, d: &ResizeDrag, wm: (f32, f32), shift: bool, alt: bool) {
    let [x, y, w, h] = d.rect;
    let (dx, dy) = (wm.0 - d.start.0, wm.1 - d.start.1);
    let k = if alt { 2.0 } else { 1.0 };
    let mut nw = (w + f32::from(d.hx) * dx * k).max(1.0);
    let mut nh = (h + f32::from(d.hy) * dy * k).max(1.0);
    if shift && w > 0.0 && h > 0.0 {
        let ratio = w / h;
        if d.hy == 0 || (d.hx != 0 && (nw / w) > (nh / h)) {
            nh = nw / ratio;
        } else {
            nw = nh * ratio;
        }
    }
    let (nw, nh) = (nw.round(), nh.round());
    let nx = if alt {
        x + (w - nw) / 2.0
    } else if d.hx < 0 {
        x + w - nw
    } else {
        x
    };
    let ny = if alt {
        y + (h - nh) / 2.0
    } else if d.hy < 0 {
        y + h - nh
    } else {
        y
    };
    let s = &d.s;
    if s.is_frame() {
        if let Some(e) = m.entry_mut(s.doc) {
            e.doc.design_size = (nw, nh);
            e.set_pos((nx.round(), ny.round()));
        }
        return;
    }
    let free = m.is_free(s);
    let parent = s.parent().unwrap_or_else(|| Sel::frame(s.doc));
    let l = d.laid.iter().find(|l| l.doc == s.doc);
    let pr = l.and_then(|l| l.rect(&parent.path)).unwrap_or_default();
    let loose = m.entry(s.doc).is_some_and(|e| e.scratch) && parent.path.is_empty();
    let (origin, room) = if loose {
        ((0.0, 0.0), (0.0, 0.0))
    } else {
        ((pr[0], pr[1]), (pr[2], pr[3]))
    };
    let Some(n) = m.node_mut(s) else { return };
    if d.hx != 0 || alt {
        n.width = Some(nw);
    }
    if d.hy != 0 || alt {
        n.height = Some(nh);
    }
    if free {
        ops::place(
            n,
            (nx - origin.0, ny - origin.1),
            (nw, nh),
            room,
            (false, false),
        );
    }
}

/// What a marquee box `b` (world units) selects: frames inside it whole,
/// else the top-level layers it touches.
fn marquee(m: &Model, laid: &[Laid], b: [f32; 4]) -> Vec<Sel> {
    let mut out = Vec::new();
    let mr = R::new(b[0], b[1], b[2], b[3]);
    for l in laid {
        let screen = l.size != (0.0, 0.0);
        if screen {
            let f = R::new(l.origin.0, l.origin.1, l.size.0, l.size.1);
            if f.x >= mr.x && f.y >= mr.y && f.right() <= mr.right() && f.bottom() <= mr.bottom() {
                out.push(Sel::frame(l.doc));
                continue;
            }
            if !f.overlaps(&mr) {
                continue;
            }
        }
        for p in &l.placed {
            if p.path.len() != 1 || p.node.is_some() || !reachable(m, l.doc, &p.path) {
                continue;
            }
            let r = R::new(
                l.origin.0 + p.rect[0],
                l.origin.1 + p.rect[1],
                p.rect[2].max(1.0),
                p.rect[3].max(1.0),
            );
            if r.overlaps(&mr) {
                out.push(Sel::node(l.doc, p.path.clone()));
            }
        }
    }
    out
}

/// Makes the node a drawing tool drew from `a` to `b` (world units).
fn create(
    m: &mut Model,
    cx: &mut Ctx<'_>,
    kind: NodeKind,
    a: (f32, f32),
    b: (f32, f32),
    shift: bool,
) {
    let zoom = m.cam().zoom;
    let b = constrain(a, b, shift);
    let clicked = (b.0 - a.0).abs() * zoom < 4.0 && (b.1 - a.1).abs() * zoom < 4.0;
    let laid = m.laid();
    let empty_canvas = m
        .entry(m.target_at(&laid, (a.0 + 1.0, a.1 + 1.0), &[]).doc)
        .is_some_and(|e| e.scratch);
    let rect = if clicked {
        let (w, h) = match kind {
            NodeKind::Frame if empty_canvas => (1280.0, 720.0),
            NodeKind::Line => (100.0, 0.0),
            NodeKind::Label
            | NodeKind::Button
            | NodeKind::Toggle
            | NodeKind::Slider
            | NodeKind::Progress
            | NodeKind::Image
            | NodeKind::Custom => (0.0, 0.0),
            _ => (100.0, 100.0),
        };
        [a.0, a.1, w, h]
    } else {
        let r = R::from_corners(a, b);
        [r.x, r.y, r.w, r.h]
    };
    if kind == NodeKind::Line {
        let end = if clicked { (a.0 + 100.0, a.1) } else { b };
        line_node(m, a, end);
    } else {
        let s = m.create(kind, rect);
        if kind == NodeKind::Label {
            if let Some(s) = s {
                start_text(m, cx, &s);
            }
        }
    }
    m.tool = Tool::Move;
}

/// A line from `a` to `b` (world units).
fn line_node(m: &mut Model, a: (f32, f32), b: (f32, f32)) {
    let x0 = a.0.min(b.0);
    let y0 = a.1.min(b.1);
    let mut n = ops::new_node(NodeKind::Line);
    n.points = vec![(a.0 - x0, a.1 - y0), (b.0 - x0, b.1 - y0)];
    put_shape(
        m,
        n,
        [
            x0,
            y0,
            (a.0 - b.0).abs().max(1.0),
            (a.1 - b.1).abs().max(1.0),
        ],
    );
}

/// Puts a drawn shape where its top-left is.
fn put_shape(m: &mut Model, mut n: UiNode, rect: [f32; 4]) {
    let laid = m.laid();
    let t = m.target_at(&laid, (rect[0] + 0.5, rect[1] + 0.5), &[]);
    m.checkpoint("");
    n.width = Some(rect[2].round().max(1.0));
    n.height = Some(rect[3].round().max(1.0));
    if let Some(s) = m.put(&t, n, Some(rect)) {
        m.sel = vec![s];
    }
}

/// A click with the pen: adds a point, or closes the path.
fn pen_click(m: &mut Model, laid: &[Laid], wm: (f32, f32), mouse: (f32, f32), double: bool) {
    let cam = m.cam();
    let pen = m.pen.get_or_insert_with(PenPath::default);
    if let Some(&first) = pen.points.first() {
        let fp = (first.0 - cam.x) * cam.zoom;
        let fy = (first.1 - cam.y) * cam.zoom;
        let mp = (wm.0 - cam.x) * cam.zoom;
        let my = (wm.1 - cam.y) * cam.zoom;
        if pen.points.len() >= 3 && (fp - mp).abs() < 8.0 && (fy - my).abs() < 8.0 {
            finish_pen(m);
            return;
        }
    }
    let _ = (laid, mouse);
    pen.points.push((wm.0.round(), wm.1.round()));
    if double {
        finish_pen(m);
    }
}

/// Ends the pen path: a closed shape (3+ points) or a line (2).
pub fn finish_pen(m: &mut Model) {
    let Some(pen) = m.pen.take() else { return };
    let mut pts = pen.points;
    pts.dedup();
    m.tool = Tool::Move;
    match pts.len() {
        0 | 1 => {}
        2 => line_node(m, pts[0], pts[1]),
        _ => {
            let x0 = pts.iter().map(|p| p.0).fold(f32::MAX, f32::min);
            let y0 = pts.iter().map(|p| p.1).fold(f32::MAX, f32::min);
            let x1 = pts.iter().map(|p| p.0).fold(f32::MIN, f32::max);
            let y1 = pts.iter().map(|p| p.1).fold(f32::MIN, f32::max);
            let mut n = ops::new_node(NodeKind::Path);
            n.points = pts.iter().map(|p| (p.0 - x0, p.1 - y0)).collect();
            put_shape(m, n, [x0, y0, (x1 - x0).max(1.0), (y1 - y0).max(1.0)]);
        }
    }
}

/// Starts typing into a text node on the canvas.
pub fn start_text(m: &mut Model, cx: &mut Ctx<'_>, s: &Sel) {
    let text = m.node(s).map(|n| n.text.clone()).unwrap_or_default();
    m.canvas_text = Some(s.clone());
    cx.w.start_edit(TEXT_ID, &text);
}

/// The text being typed on the canvas: a field over the node.
fn canvas_text(m: &mut Model, cx: &mut Ctx<'_>, view: R, laid: &[Laid]) {
    let Some(s) = m.canvas_text.clone() else {
        return;
    };
    let Some(r) = laid
        .iter()
        .find(|l| l.doc == s.doc)
        .and_then(|l| l.rect(&s.path))
    else {
        m.canvas_text = None;
        return;
    };
    let sr = box_on_screen(m.cam(), view, r);
    let fr = R::new(
        sr.x - 4.0,
        sr.y + (sr.h - 28.0).min(0.0) / 2.0,
        sr.w.max(160.0) + 8.0,
        sr.h.max(28.0),
    );
    let value = m.node(&s).map(|n| n.text.clone()).unwrap_or_default();
    let out = cx.text_area(TEXT_ID, fr, &value, "Type something");
    if let Some(t) = out {
        if t.trim().is_empty() && m.node(&s).is_some_and(|n| n.kind == NodeKind::Label) {
            m.checkpoint("");
            m.remove_node(&s);
            m.sel.clear();
        } else {
            m.checkpoint("");
            if let Some(n) = m.node_mut(&s) {
                n.text = t;
            }
        }
    }
    if cx.w.edit.as_ref().is_none_or(|e| e.id != TEXT_ID) {
        m.canvas_text = None;
    }
}

/// A faint dot grid when zoomed in far enough to place by pixel.
fn draw_grid(cx: &mut Ctx<'_>, cam: Cam, view: R) {
    if cam.zoom < 8.0 {
        return;
    }
    let c = alpha(color::text_faint(), 40);
    let x0 = cam.x.floor();
    let y0 = cam.y.floor();
    let cols = (view.w / cam.zoom).ceil() as i32 + 1;
    let rows = (view.h / cam.zoom).ceil() as i32 + 1;
    for i in 0..cols {
        let x = view.x + (x0 + i as f32 - cam.x) * cam.zoom;
        cx.canvas.fill_rect(x, view.y, 1.0, view.h, c);
    }
    for j in 0..rows {
        let y = view.y + (y0 + j as f32 - cam.y) * cam.zoom;
        cx.canvas.fill_rect(view.x, y, view.w, 1.0, c);
    }
}

/// Every frame and the loose layers, as the game draws them.
fn draw_docs(m: &mut Model, cx: &mut Ctx<'_>, view: R, laid: &[Laid]) {
    let cam = m.cam();
    let page = m.page;
    let n = m.ws.pages[page].docs.len();
    // Screens first, then loose layers on top.
    let mut order: Vec<usize> = (0..n)
        .filter(|&i| !m.ws.pages[page].docs[i].scratch)
        .collect();
    order.extend((0..n).filter(|&i| m.ws.pages[page].docs[i].scratch));
    for i in order {
        let e = &m.ws.pages[page].docs[i];
        let r = box_on_screen(cam, view, e.frame());
        if !e.scratch {
            if r.right() < view.x
                || r.x > view.right()
                || r.bottom() < view.y - 24.0
                || r.y > view.bottom()
            {
                continue;
            }
            // Title.
            let selected = m.sel.iter().any(|s| s.doc == i && s.is_frame());
            let hovered = m.hover.as_ref().is_some_and(|s| s.doc == i && s.is_frame());
            let tc = if selected || hovered {
                theme::select()
            } else {
                color::text_dim()
            };
            let mut title = e.title();
            if e.doc.hud {
                title.push_str("  · HUD");
            }
            if let Some(p) = &e.doc.placement {
                if p.mode != "screen" && !p.mode.is_empty() {
                    title.push_str(if p.mode == "world" {
                        "  · World"
                    } else {
                        "  · Follow"
                    });
                }
            }
            cx.text_fit(r.x, r.y - 11.0, size::SMALL, &title, tc, r.w.max(60.0));
            cx.canvas.fill_rect(r.x, r.y, r.w, r.h, theme::screen_bg());
        }
        if let Some(err) = &e.error {
            let old = clip_in(cx, r, view);
            cx.text_fit(
                r.x + 10.0,
                r.y + 20.0,
                size::TEXT,
                &format!("Can't read this file: {err}"),
                color::danger(),
                r.w - 20.0,
            );
            cx.canvas.restore_clip(old);
            continue;
        }
        let old = if e.scratch {
            None
        } else {
            Some(clip_in(cx, r, view))
        };
        let origin = (r.x, r.y);
        let size = e.doc.design_size;
        paint_document(
            cx.canvas,
            &e.doc,
            size,
            origin,
            cam.zoom,
            &m.ws.root,
            &mut m.images,
        );
        if let Some(old) = old {
            cx.canvas.restore_clip(old);
        }
    }
    let _ = laid;
}

/// Hover and selection outlines, handles, sizes, guides, drop hints.
#[allow(clippy::too_many_lines)]
fn draw_overlays(
    m: &Model,
    cx: &mut Ctx<'_>,
    view: R,
    laid: &[Laid],
    drag: Option<&Drag>,
    guides: &[Guide],
) {
    let cam = m.cam();
    let rect_of = |s: &Sel| {
        laid.iter()
            .find(|l| l.doc == s.doc)
            .and_then(|l| l.rect(&s.path))
    };
    let is_component = |s: &Sel| m.node(s).is_some_and(|n| n.kind == NodeKind::Instance);
    let tint = |s: &Sel| {
        if is_component(s) {
            theme::component()
        } else {
            theme::select()
        }
    };
    // Hover.
    if let Some(h) = &m.hover {
        if !m.sel.contains(h) {
            if let Some(r) = rect_of(h) {
                let sr = box_on_screen(cam, view, r);
                cx.canvas.stroke_rect(sr.x, sr.y, sr.w, sr.h, tint(h), 1.5);
            }
        }
    }
    // Selection.
    let rects: Vec<(Sel, [f32; 4])> = m
        .sel
        .iter()
        .filter_map(|s| rect_of(s).map(|r| (s.clone(), r)))
        .collect();
    for (s, r) in &rects {
        let sr = box_on_screen(cam, view, *r);
        cx.canvas.stroke_rect(sr.x, sr.y, sr.w, sr.h, tint(s), 1.0);
    }
    let moving = matches!(drag, Some(Drag::Move(d)) if d.moved);
    if let Some(b) = crate::app::union(&rects.iter().map(|r| r.1).collect::<Vec<_>>()) {
        let sr = box_on_screen(cam, view, b);
        if rects.len() > 1 {
            cx.canvas
                .stroke_rect(sr.x, sr.y, sr.w, sr.h, theme::select(), 1.0);
        }
        let one = m.single().cloned();
        let resizable = one.as_ref().is_some_and(|s| {
            s.is_frame() && m.entry(s.doc).is_some_and(|e| !e.scratch)
                || m.node(s).is_some_and(|n| ops::resizable(n.kind))
        });
        if resizable && !moving && m.canvas_text.is_none() {
            for (_, _, p) in handles(sr) {
                let hs = size::HANDLE;
                cx.canvas.fill_rect(
                    p.0 - hs / 2.0,
                    p.1 - hs / 2.0,
                    hs,
                    hs,
                    tiny_skia::Color::WHITE,
                );
                cx.canvas
                    .stroke_rect(p.0 - hs / 2.0, p.1 - hs / 2.0, hs, hs, theme::select(), 1.0);
            }
        }
        if m.canvas_text.is_none() {
            size_pill(cx, sr, b[2], b[3]);
        }
    }
    // Spacing to the parent while one thing is selected and Alt is held
    // (Figma's measurements).
    if cx.input.mods.alt && drag.is_none() {
        if let (Some(s), Some(h)) = (m.single(), m.hover.as_ref()) {
            if let (Some(a), Some(b)) = (rect_of(s), rect_of(h)) {
                measure(cx, cam, view, a, b);
            }
        } else if let Some(s) = m.single().filter(|s| !s.is_frame()) {
            let p = s.parent().unwrap_or_else(|| Sel::frame(s.doc));
            if let (Some(a), Some(b)) = (rect_of(s), rect_of(&p)) {
                if b[2] > 0.0 {
                    measure(cx, cam, view, a, b);
                }
            }
        }
    }
    // Guides.
    for g in guides {
        if g.vertical {
            let (x, y0) = to_screen(cam, view, (g.at, g.from));
            let (_, y1) = to_screen(cam, view, (g.at, g.to));
            cx.canvas.line(x, y0, x, y1, theme::guide(), 1.0);
        } else {
            let (x0, y) = to_screen(cam, view, (g.from, g.at));
            let (x1, _) = to_screen(cam, view, (g.to, g.at));
            cx.canvas.line(x0, y, x1, y, theme::guide(), 1.0);
        }
    }
    // Where a move would drop into a layout.
    if let Some(Drag::Move(d)) = drag {
        if d.moved {
            let wm = to_world(cam, view, cx.input.mouse);
            let nodes: Vec<Sel> = d.items.iter().filter(|s| !s.is_frame()).cloned().collect();
            if !nodes.is_empty() {
                let t = m.target_at(laid, wm, &nodes);
                if let Some(r) = laid
                    .iter()
                    .find(|l| l.doc == t.doc)
                    .and_then(|l| l.rect(&t.parent))
                {
                    let into_new = nodes[0]
                        .parent()
                        .is_none_or(|p| p.doc != t.doc || p.path != t.parent);
                    if t.layout || into_new {
                        let sr = box_on_screen(cam, view, r);
                        if t.layout {
                            let at = layout_index(m, laid, &t, wm, &nodes);
                            insertion_line(cx, m, laid, &t, at, cam, view);
                        }
                        if into_new && (sr.w > 0.0) {
                            cx.canvas
                                .stroke_rect(sr.x, sr.y, sr.w, sr.h, theme::select(), 2.0);
                        }
                    }
                }
            }
        }
    }
}

/// The line a dropped node would land on in a column or row.
fn insertion_line(
    cx: &mut Ctx<'_>,
    m: &Model,
    laid: &[Laid],
    t: &Target,
    at: usize,
    cam: Cam,
    view: R,
) {
    let Some(l) = laid.iter().find(|l| l.doc == t.doc) else {
        return;
    };
    let across = m
        .entry(t.doc)
        .and_then(|e| e.doc.node(&t.parent))
        .is_some_and(|n| n.kind == NodeKind::Row);
    let Some(pr) = l.rect(&t.parent) else { return };
    let n = child_count(m, t);
    let child = |i: usize| {
        let mut p = t.parent.clone();
        p.push(i);
        l.rect(&p)
    };
    let pos = if at < n {
        child(at).map(|r| if across { r[0] - 2.0 } else { r[1] - 2.0 })
    } else {
        n.checked_sub(1).and_then(child).map(|r| {
            if across {
                r[0] + r[2] + 2.0
            } else {
                r[1] + r[3] + 2.0
            }
        })
    };
    let Some(pos) = pos else { return };
    if across {
        let (x, y0) = to_screen(cam, view, (pos, pr[1]));
        let (_, y1) = to_screen(cam, view, (pos, pr[1] + pr[3]));
        cx.canvas.line(x, y0, x, y1, theme::select(), 2.0);
    } else {
        let (x0, y) = to_screen(cam, view, (pr[0], pos));
        let (x1, _) = to_screen(cam, view, (pr[0] + pr[2], pos));
        cx.canvas.line(x0, y, x1, y, theme::select(), 2.0);
    }
}

/// Red distance lines between box `a` and box `b` (world units).
fn measure(cx: &mut Ctx<'_>, cam: Cam, view: R, a: [f32; 4], b: [f32; 4]) {
    let inside =
        a[0] >= b[0] && a[1] >= b[1] && a[0] + a[2] <= b[0] + b[2] && a[1] + a[3] <= b[1] + b[3];
    let my = a[1] + a[3] / 2.0;
    let mx = a[0] + a[2] / 2.0;
    let mut spans: Vec<((f32, f32), (f32, f32))> = Vec::new();
    if inside {
        spans.push(((b[0], my), (a[0], my)));
        spans.push(((a[0] + a[2], my), (b[0] + b[2], my)));
        spans.push(((mx, b[1]), (mx, a[1])));
        spans.push(((mx, a[1] + a[3]), (mx, b[1] + b[3])));
    } else {
        if b[0] >= a[0] + a[2] {
            spans.push(((a[0] + a[2], my), (b[0], my)));
        } else if b[0] + b[2] <= a[0] {
            spans.push(((b[0] + b[2], my), (a[0], my)));
        }
        if b[1] >= a[1] + a[3] {
            spans.push(((mx, a[1] + a[3]), (mx, b[1])));
        } else if b[1] + b[3] <= a[1] {
            spans.push(((mx, b[1] + b[3]), (mx, a[1])));
        }
    }
    for (p, q) in spans {
        let d = ((q.0 - p.0) + (q.1 - p.1)).abs().round();
        if d < 0.5 {
            continue;
        }
        let ps = to_screen(cam, view, p);
        let qs = to_screen(cam, view, q);
        cx.canvas.line(ps.0, ps.1, qs.0, qs.1, theme::guide(), 1.0);
        let label = format!("{d}");
        let w = cx.measure(size::SMALL, &label) + 8.0;
        let c = (f32::midpoint(ps.0, qs.0), f32::midpoint(ps.1, qs.1));
        cx.canvas
            .fill_rounded(c.0 - w / 2.0, c.1 - 8.0, w, 16.0, 3.0, theme::guide());
        cx.text(
            c.0 - w / 2.0 + 4.0,
            c.1,
            size::SMALL,
            &label,
            tiny_skia::Color::WHITE,
        );
    }
}

/// The blue `W × H` label under a selection.
fn size_pill(cx: &mut Ctx<'_>, sr: R, w: f32, h: f32) {
    let label = format!(
        "{} × {}",
        oberon::ui::ui_editor::num(w.round()),
        oberon::ui::ui_editor::num(h.round())
    );
    let tw = cx.measure(size::SMALL, &label) + 10.0;
    let x = sr.x + (sr.w - tw) / 2.0;
    let y = sr.bottom() + 6.0;
    cx.canvas.fill_rounded(x, y, tw, 16.0, 3.0, theme::select());
    cx.text(x + 5.0, y + 8.0, size::SMALL, &label, color::on_accent());
}

/// The pen path being drawn.
fn draw_pen(m: &Model, cx: &mut Ctx<'_>, view: R, mouse: (f32, f32)) {
    let Some(pen) = &m.pen else { return };
    let cam = m.cam();
    let mut pts: Vec<(f32, f32)> = pen
        .points
        .iter()
        .map(|p| to_screen(cam, view, *p))
        .collect();
    if pts.is_empty() {
        return;
    }
    pts.push(mouse);
    cx.canvas.polyline(&pts, theme::select(), 1.5);
    for (i, p) in pts.iter().enumerate().take(pts.len() - 1) {
        let r = if i == 0 { 4.5 } else { 3.5 };
        cx.canvas.fill_circle(p.0, p.1, r, tiny_skia::Color::WHITE);
        cx.canvas.stroke_circle(p.0, p.1, r, theme::select(), 1.0);
    }
}

/// Drags that started in a panel and end anywhere: a layer moved in the
/// tree, a component dropped on the canvas.
pub fn finish_drags(
    m: &mut Model,
    cx: &mut Ctx<'_>,
    drag: &mut Option<Drag>,
    view: R,
    hint: &mut Option<crate::panels::DropHint>,
) {
    let input = cx.input;
    match drag.clone() {
        Some(Drag::Asset { doc, name }) => {
            let mouse = input.mouse;
            // The component under the mouse while it's dragged.
            let w = cx.measure(size::TEXT, &name) + 20.0;
            cx.canvas.fill_rounded(
                mouse.0 + 10.0,
                mouse.1 + 10.0,
                w,
                24.0,
                5.0,
                alpha(theme::component(), 220),
            );
            cx.text(
                mouse.0 + 20.0,
                mouse.1 + 22.0,
                size::TEXT,
                &name,
                color::on_accent(),
            );
            if !input.down(Button::Left) {
                *drag = None;
                if view.contains(mouse) {
                    let laid = m.laid();
                    let wm = to_world(m.cam(), view, mouse);
                    let t = m.target_at(&laid, wm, &[]);
                    if m.place_instance(doc, &name, &t, wm).is_none() {
                        m.say("Couldn't place that component here");
                    }
                }
            }
        }
        Some(Drag::Layer { what, .. }) => {
            if !input.down(Button::Left) {
                *drag = None;
                if let Some(h) = hint.take() {
                    crate::panels::apply_drop(m, &what, &h);
                }
            }
        }
        _ => {}
    }
    if drag.is_none() {
        *hint = None;
    }
}
