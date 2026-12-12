//! The Shader Graph editor's node canvas. Nodes show their inputs on the
//! left (with the number each takes when nothing is linked), their result
//! on the right of the title bar, and a picture of what they give. Drag a
//! result onto an input to link them, drag a linked input away to unlink
//! it, drag a node (or a group's title) to move it, drag the background
//! (or the middle button) to pan, Shift+drag to select several, wheel to
//! zoom, and right-click for commands.

use automata_assets::shader_graph::{
    op_named, outputs, GraphKind, GraphNode, Input, PortDefault, ShaderGraph,
};
use automata_assets::shader_graph_edit::{snap, Socket};
use tiny_skia::Color;

use super::menus::{MenuItem, UiAction};
use super::shader_graph_editor::{
    category_of, node_height, op_label, output_height, selected_nodes, GraphDrag, GraphItem,
    ShaderAction, ShaderSel, CATEGORIES, HEADER_H, NODE_W, PICTURE, PORT_H,
};
use super::{color, layout, CursorHint, Rect, Ui};
use crate::canvas::Canvas;

/// How close (screen pixels) the pointer must be to grab a socket.
const SOCKET_REACH: f32 = 9.0;

/// A category's colour (title bars).
fn category_colour(op: &str) -> Color {
    match category_of(op) {
        0 => Color::from_rgba8(40, 74, 84, 255),
        2 => Color::from_rgba8(52, 58, 86, 255),
        3 => Color::from_rgba8(74, 50, 86, 255),
        4 => Color::from_rgba8(92, 62, 34, 255),
        _ => Color::from_rgba8(44, 52, 64, 255),
    }
}

/// Numbers as a short label: `0.5`, `0.25, 0.8, 1`.
pub(super) fn numbers_label(v: &[f32]) -> String {
    v.iter()
        .map(|x| super::ui_editor::num(*x))
        .collect::<Vec<_>>()
        .join(", ")
}

/// What an input shows when nothing is linked to it.
fn unlinked_label(input: Option<&Input>, default: Option<PortDefault>) -> String {
    match (input, default) {
        (Some(Input::Number(v)), _) => numbers_label(&[*v]),
        (Some(Input::Vector(v)), _) => numbers_label(v),
        (Some(Input::Link(_)), _) => String::new(),
        (None, Some(PortDefault::Value(v))) => numbers_label(v),
        (None, Some(PortDefault::Scene(code, _))) => code
            .trim_start_matches("in.")
            .trim_start_matches("vec3<f32>(in.")
            .trim_end_matches(", 0.0)")
            .to_string(),
        (None, None) => "unchanged".into(),
    }
}

/// The points of a link's curve from `a` (a result) to `b` (an input).
fn curve(a: (f32, f32), b: (f32, f32)) -> Vec<(f32, f32)> {
    let dx = ((b.0 - a.0).abs() * 0.5).max(40.0);
    let (c1, c2) = ((a.0 + dx, a.1), (b.0 - dx, b.1));
    (0..=24)
        .map(|i| {
            #[allow(clippy::cast_precision_loss)]
            let t = i as f32 / 24.0;
            let u = 1.0 - t;
            let (w0, w1, w2, w3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            (
                w0 * a.0 + w1 * c1.0 + w2 * c2.0 + w3 * b.0,
                w0 * a.1 + w1 * c1.1 + w2 * c2.1 + w3 * b.1,
            )
        })
        .collect()
}

/// A smooth (bilinear) copy of a square RGBA picture at `size` pixels.
pub(super) fn resample_square(src: &[u8], from: u32, size: u32) -> Vec<u8> {
    let mut out = vec![0; (size * size * 4) as usize];
    if from == 0 || size == 0 || src.len() < (from * from * 4) as usize {
        return out;
    }
    #[allow(clippy::cast_precision_loss)]
    let k = from as f32 / size as f32;
    #[allow(clippy::cast_precision_loss)]
    let last = (from - 1) as f32;
    let px = |x: usize, y: usize, c: usize| f32::from(src[(y * from as usize + x) * 4 + c]);
    for y in 0..size {
        #[allow(clippy::cast_precision_loss)]
        let sy = ((y as f32 + 0.5) * k - 0.5).clamp(0.0, last);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (y0, fy) = (sy.floor() as usize, sy.fract());
        let y1 = (y0 + 1).min(from as usize - 1);
        for x in 0..size {
            #[allow(clippy::cast_precision_loss)]
            let sx = ((x as f32 + 0.5) * k - 0.5).clamp(0.0, last);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let (x0, fx) = (sx.floor() as usize, sx.fract());
            let x1 = (x0 + 1).min(from as usize - 1);
            let d = ((y * size + x) * 4) as usize;
            for c in 0..4 {
                let top = px(x0, y0, c) * (1.0 - fx) + px(x1, y0, c) * fx;
                let bottom = px(x0, y1, c) * (1.0 - fx) + px(x1, y1, c) * fx;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let v = (top * (1.0 - fy) + bottom * fy).round().clamp(0.0, 255.0) as u8;
                out[d + c] = v;
            }
        }
    }
    out
}

/// Whether the open graph has no nodes.
fn g_empty(ui: &Ui) -> bool {
    ui.shader_graph().is_none_or(|g| g.nodes.is_empty())
}

/// How a node is drawn this frame.
struct Drawn {
    rect: Rect,
    picture: bool,
}

impl Ui {
    fn shader_zoom(&self) -> f32 {
        if self.shaded.zoom > 0.0 {
            self.shaded.zoom
        } else {
            1.0
        }
    }

    /// A world point (graph units) on the canvas `c`.
    pub(super) fn shader_to_screen(&self, c: Rect, p: [f32; 2]) -> (f32, f32) {
        let z = self.shader_zoom();
        (
            c.x + c.w / 2.0 + (p[0] + self.shaded.pan[0]) * z,
            c.y + c.h / 2.0 + (p[1] + self.shaded.pan[1]) * z,
        )
    }

    /// A canvas point in world units.
    pub(super) fn shader_to_world(&self, c: Rect, x: f32, y: f32) -> [f32; 2] {
        let z = self.shader_zoom();
        [
            (x - c.x - c.w / 2.0) / z - self.shaded.pan[0],
            (y - c.y - c.h / 2.0) / z - self.shaded.pan[1],
        ]
    }

    /// How far the nodes being dragged have moved (world units, on the
    /// grid), for drawing them where they'll land.
    fn shader_drag_offset(
        &self,
        id: Option<&str>,
        output: bool,
        comment: Option<usize>,
    ) -> [f32; 2] {
        match &self.shaded.drag {
            Some(GraphDrag::Move {
                nodes,
                output: o,
                comments,
                delta,
                moved: true,
                ..
            }) => {
                let hit = id.is_some_and(|id| nodes.iter().any(|n| n == id))
                    || (output && *o)
                    || comment.is_some_and(|c| comments.contains(&c));
                if hit {
                    [snap(delta[0]), snap(delta[1])]
                } else {
                    [0.0; 2]
                }
            }
            _ => [0.0; 2],
        }
    }

    /// The node canvas for `g`.
    pub(super) fn shader_canvas(&mut self, canvas: &mut Canvas, c: Rect, g: &ShaderGraph) {
        self.shaded.canvas_rect = Some(c);
        if std::mem::take(&mut self.shaded.refit) {
            self.shader_frame_all();
        }
        canvas.fill_rect(c.x, c.y, c.w, c.h, color::viewport_bg());
        let prev = canvas.set_clip(Some((c.x, c.y, c.w, c.h)));
        self.shader_grid(canvas, c);
        let pictures_on = self.shaded.pictures_on;
        let pictures = if pictures_on {
            self.shader_pictures().cloned()
        } else {
            None
        };
        let z = self.shader_zoom();
        // Where everything goes.
        let mut drawn: Vec<(String, Drawn)> = Vec::with_capacity(g.nodes.len());
        for n in &g.nodes {
            let off = self.shader_drag_offset(Some(&n.id), false, None);
            let (x, y) = self.shader_to_screen(c, [n.at[0] + off[0], n.at[1] + off[1]]);
            let picture = pictures
                .as_ref()
                .is_some_and(|p| p.nodes.contains_key(&n.id));
            let h = node_height(n, pictures_on);
            drawn.push((
                n.id.clone(),
                Drawn {
                    rect: Rect::new(x, y, NODE_W * z, h * z),
                    picture,
                },
            ));
        }
        let out_at = g.output_position();
        let off = self.shader_drag_offset(None, true, None);
        let (ox, oy) = self.shader_to_screen(c, [out_at[0] + off[0], out_at[1] + off[1]]);
        let out_rect = Rect::new(ox, oy, NODE_W * z, output_height(g.kind) * z);
        // Sockets.
        self.shaded.sockets.clear();
        self.shaded.results.clear();
        for (n, (id, d)) in g.nodes.iter().zip(&drawn) {
            self.shaded.results.push((
                id.clone(),
                (d.rect.x + d.rect.w, d.rect.y + HEADER_H * z / 2.0),
            ));
            if let Some(op) = op_named(&n.op) {
                for (k, port) in op.ports.iter().enumerate() {
                    #[allow(clippy::cast_precision_loss)]
                    let y = d.rect.y + (HEADER_H + (k as f32 + 0.5) * PORT_H) * z;
                    self.shaded
                        .sockets
                        .push((Socket::port(id, port.name), (d.rect.x, y)));
                }
            }
        }
        for (k, (name, _)) in outputs(g.kind).iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let y = out_rect.y + (HEADER_H + (k as f32 + 0.5) * PORT_H) * z;
            self.shaded
                .sockets
                .push((Socket::Output((*name).to_string()), (out_rect.x, y)));
        }
        // Groups behind, then comments, links and nodes.
        self.shaded.items.clear();
        self.shader_draw_groups(canvas, g, &drawn);
        self.shader_draw_comments(canvas, c, g);
        self.shader_draw_links(canvas, g);
        let (problems, _) = self.shader_problems();
        for (n, (_, d)) in g.nodes.iter().zip(&drawn) {
            let picture = d
                .picture
                .then(|| {
                    pictures
                        .as_ref()
                        .and_then(|p| p.nodes.get(&n.id).map(|px| (px, p.size)))
                })
                .flatten();
            self.shader_draw_node(canvas, n, d.rect, picture, problems.get(&n.id));
            self.shaded
                .items
                .push((GraphItem::Node(n.id.clone()), d.rect));
        }
        self.shader_draw_output(canvas, g, out_rect);
        self.shaded.items.push((GraphItem::Output, out_rect));
        self.shader_draw_drag(canvas);
        if g.nodes.is_empty() {
            let hint = "Right-click to add a node";
            let tw = canvas.measure_text(layout::FONT_SIZE, hint);
            canvas.text(
                c.x + (c.w - tw) / 2.0,
                c.y + c.h / 2.0,
                layout::FONT_SIZE,
                hint,
                color::text_faint(),
            );
        }
        canvas.restore_clip(prev);
        self.shader_canvas_drag(c, g);
        self.shader_canvas_input(c, g);
    }

    fn shader_grid(&self, canvas: &mut Canvas, c: Rect) {
        let z = self.shader_zoom();
        let step = 40.0 * z;
        if step < 8.0 {
            return;
        }
        let origin = self.shader_to_screen(c, [0.0, 0.0]);
        let mut x = c.x + (origin.0 - c.x).rem_euclid(step);
        while x < c.x + c.w {
            canvas.fill_rect(x, c.y, 1.0, c.h, color::surface());
            x += step;
        }
        let mut y = c.y + (origin.1 - c.y).rem_euclid(step);
        while y < c.y + c.h {
            canvas.fill_rect(c.x, y, c.w, 1.0, color::surface());
            y += step;
        }
    }

    fn shader_draw_groups(
        &mut self,
        canvas: &mut Canvas,
        g: &ShaderGraph,
        drawn: &[(String, Drawn)],
    ) {
        let z = self.shader_zoom();
        for (i, group) in g.groups.iter().enumerate() {
            let rects: Vec<Rect> = drawn
                .iter()
                .filter(|(id, _)| group.nodes.contains(id))
                .map(|(_, d)| d.rect)
                .collect();
            if rects.is_empty() {
                continue;
            }
            let pad = 14.0 * z;
            let title_h = 24.0 * z;
            let x0 = rects.iter().map(|r| r.x).fold(f32::MAX, f32::min) - pad;
            let y0 = rects.iter().map(|r| r.y).fold(f32::MAX, f32::min) - pad - title_h;
            let x1 = rects.iter().map(|r| r.x + r.w).fold(f32::MIN, f32::max) + pad;
            let y1 = rects.iter().map(|r| r.y + r.h).fold(f32::MIN, f32::max) + pad;
            let selected = self.shaded.sel == ShaderSel::Group(i);
            canvas.fill_rounded(
                x0,
                y0,
                x1 - x0,
                y1 - y0,
                8.0,
                Color::from_rgba8(255, 255, 255, 10),
            );
            canvas.stroke_rounded(
                x0,
                y0,
                x1 - x0,
                y1 - y0,
                8.0,
                if selected {
                    color::accent()
                } else {
                    color::border()
                },
                if selected { 2.0 } else { 1.0 },
            );
            let size = (layout::FONT_SIZE * z).clamp(8.0, 16.0);
            canvas.text_clipped(
                x0 + 10.0 * z,
                y0 + (title_h - size) / 2.0,
                size,
                &group.title,
                color::text_dim(),
                x1 - x0 - 20.0 * z,
            );
            self.shaded
                .items
                .push((GraphItem::Group(i), Rect::new(x0, y0, x1 - x0, title_h)));
        }
    }

    fn shader_draw_comments(&mut self, canvas: &mut Canvas, c: Rect, g: &ShaderGraph) {
        let z = self.shader_zoom();
        let size = (layout::FONT_SIZE * z).clamp(7.0, 18.0);
        for (i, note) in g.comments.iter().enumerate() {
            let off = self.shader_drag_offset(None, false, Some(i));
            let (x, y) = self.shader_to_screen(c, [note.at[0] + off[0], note.at[1] + off[1]]);
            let w = 220.0 * z;
            let lines = super::code_view::wrap(&note.text, 32);
            #[allow(clippy::cast_precision_loss)]
            let h = (lines.len().max(1) as f32 * 18.0 + 14.0) * z;
            let r = Rect::new(x, y, w, h);
            let selected = self.shaded.sel == ShaderSel::Comment(i);
            canvas.fill_rounded(r.x, r.y, r.w, r.h, 4.0, Color::from_rgba8(70, 64, 34, 230));
            if selected {
                canvas.stroke_rounded(r.x, r.y, r.w, r.h, 4.0, color::accent(), 2.0);
            }
            let mut ty = r.y + 7.0 * z;
            for line in &lines {
                canvas.text_clipped(r.x + 8.0 * z, ty, size, line, color::text(), r.w - 16.0 * z);
                ty += 18.0 * z;
            }
            self.shaded.items.push((GraphItem::Comment(i), r));
        }
    }

    /// The socket a link picked up from is hidden while it's dragged.
    fn shader_detached(&self) -> Option<&Socket> {
        match &self.shaded.drag {
            Some(GraphDrag::Wire { detached, .. }) => detached.as_ref(),
            _ => None,
        }
    }

    fn shader_draw_links(&self, canvas: &mut Canvas, g: &ShaderGraph) {
        let selected = selected_nodes(&self.shaded.sel);
        for link in g.links() {
            if self.shader_detached() == Some(&link.to) {
                continue;
            }
            let from = self.shaded.results.iter().find(|(id, _)| *id == link.from);
            let to = self.shaded.sockets.iter().find(|(s, _)| *s == link.to);
            let (Some((_, a)), Some((_, b))) = (from, to) else {
                continue;
            };
            let lit = selected.contains(&link.from)
                || matches!(&link.to, Socket::Port { node, .. } if selected.contains(node));
            let c = if lit {
                color::accent()
            } else {
                Color::from_rgba8(150, 148, 142, 255)
            };
            canvas.polyline(&curve(*a, *b), c, if lit { 2.2 } else { 1.5 });
        }
    }

    #[allow(clippy::too_many_lines)]
    fn shader_draw_node(
        &mut self,
        canvas: &mut Canvas,
        n: &GraphNode,
        r: Rect,
        picture: Option<(&Vec<u8>, u32)>,
        problems: Option<&Vec<String>>,
    ) {
        let z = self.shader_zoom();
        let selected = selected_nodes(&self.shaded.sel).contains(&n.id);
        let radius = 6.0 * z.min(1.0);
        canvas.fill_rounded(r.x + 2.0, r.y + 4.0, r.w, r.h, radius, color::shadow());
        canvas.fill_rounded(r.x, r.y, r.w, r.h, radius, color::raised());
        let head = HEADER_H * z;
        canvas.fill_rounded(r.x, r.y, r.w, head, radius, category_colour(&n.op));
        canvas.fill_rect(
            r.x,
            r.y + head - radius,
            r.w,
            radius,
            category_colour(&n.op),
        );
        let border = if problems.is_some() {
            color::danger()
        } else if selected {
            color::accent()
        } else {
            color::border()
        };
        canvas.stroke_rounded(
            r.x,
            r.y,
            r.w,
            r.h,
            radius,
            border,
            if selected || problems.is_some() {
                2.0
            } else {
                1.0
            },
        );
        let size = (layout::FONT_SIZE * z).clamp(6.0, 18.0);
        let small = (layout::SMALL_SIZE * z).clamp(5.0, 15.0);
        let title = match n.op.as_str() {
            "param" if !n.name.trim().is_empty() => n.name.clone(),
            "input" => format!("Input: {}", n.name),
            "number" => numbers_label(&n.value),
            op => op_label(op),
        };
        let readable = z >= 0.4;
        if readable {
            let id_w = canvas.measure_text(small, &n.id).min(r.w * 0.45);
            canvas.text_clipped(
                r.x + 8.0 * z,
                r.y + (head - size) / 2.0 - 1.0,
                size,
                &title,
                color::text(),
                r.w - id_w - 26.0 * z,
            );
            if title != n.id {
                canvas.text_clipped(
                    r.x + r.w - id_w - 14.0 * z,
                    r.y + (head - small) / 2.0,
                    small,
                    &n.id,
                    color::text_dim(),
                    id_w,
                );
            }
        }
        // The result.
        let (rx, ry) = (r.x + r.w, r.y + head / 2.0);
        canvas.fill_circle(rx, ry, 5.0 * z.max(0.6), color::accent_soft());
        canvas.stroke_circle(rx, ry, 5.0 * z.max(0.6), color::background(), 1.5);
        // The inputs.
        let op = op_named(&n.op);
        let ports = op.map_or(&[][..], |o| o.ports);
        for (k, port) in ports.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let y = r.y + head + k as f32 * PORT_H * z;
            let cy = y + PORT_H * z / 2.0;
            let input = n.inputs.get(port.name);
            let linked = matches!(input, Some(Input::Link(_)))
                && self.shader_detached() != Some(&Socket::port(&n.id, port.name));
            if linked {
                canvas.fill_circle(r.x, cy, 4.5 * z.max(0.6), color::accent_soft());
            } else {
                canvas.fill_circle(r.x, cy, 4.5 * z.max(0.6), color::raised());
                canvas.stroke_circle(r.x, cy, 4.5 * z.max(0.6), color::text_dim(), 1.2);
            }
            if readable {
                canvas.text_clipped(
                    r.x + 10.0 * z,
                    cy - small / 2.0 - 1.0,
                    small,
                    port.name,
                    color::text_dim(),
                    r.w * 0.45,
                );
                if !linked {
                    let label = unlinked_label(input, Some(port.default));
                    let tw = canvas.measure_text(small, &label).min(r.w * 0.5);
                    canvas.text_clipped(
                        r.x + r.w - tw - 10.0 * z,
                        cy - small / 2.0 - 1.0,
                        small,
                        &label,
                        color::text_faint(),
                        r.w * 0.5,
                    );
                }
            }
        }
        if ports.is_empty() && readable {
            let what = match n.op.as_str() {
                "param" => format!("default {}", numbers_label(&n.value)),
                "number" => format!(
                    "{} number{}",
                    n.value.len(),
                    if n.value.len() == 1 { "" } else { "s" }
                ),
                "time" => "seconds".into(),
                "input" => "from the scene".into(),
                _ => String::new(),
            };
            canvas.text_clipped(
                r.x + 10.0 * z,
                r.y + head + (PORT_H * z - small) / 2.0 - 1.0,
                small,
                &what,
                color::text_faint(),
                r.w - 20.0 * z,
            );
        }
        // The picture of what it gives.
        if let Some((px, from)) = picture {
            let s = canvas.scale();
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let size = (PICTURE * z * s).round().max(1.0) as u32;
            #[allow(clippy::cast_precision_loss)]
            let w = size as f32 / s;
            let rows = ports.len().max(1);
            #[allow(clippy::cast_precision_loss)]
            let y = r.y + head + rows as f32 * PORT_H * z + 6.0 * z;
            let x = r.x + (r.w - w) / 2.0;
            canvas.fill_rect(x, y, w, w, Color::from_rgba8(8, 8, 9, 255));
            let img = if size == from {
                px.clone()
            } else {
                resample_square(px, from, size)
            };
            canvas.blit_rgba(x, y, size, size, &img);
        }
        if let Some(problems) = problems {
            let (cx, cy) = (r.x + r.w - 10.0 * z, r.y - 6.0 * z);
            canvas.fill_circle(cx, cy, 8.0 * z.max(0.7), color::danger());
            canvas.text(
                cx - 2.5 * z.max(0.7),
                cy - 7.0 * z.max(0.7),
                size,
                "!",
                color::on_accent(),
            );
            self.tip(r, &problems.join("\n"));
        } else if let Some(op) = op {
            self.tip(Rect::new(r.x, r.y, r.w, head), op.doc);
        }
    }

    fn shader_draw_output(&mut self, canvas: &mut Canvas, g: &ShaderGraph, r: Rect) {
        let z = self.shader_zoom();
        let selected = self.shaded.sel == ShaderSel::Output;
        let radius = 6.0 * z.min(1.0);
        let head = HEADER_H * z;
        canvas.fill_rounded(r.x + 2.0, r.y + 4.0, r.w, r.h, radius, color::shadow());
        canvas.fill_rounded(r.x, r.y, r.w, r.h, radius, color::raised());
        canvas.fill_rounded(r.x, r.y, r.w, head, radius, color::hover());
        canvas.stroke_rounded(
            r.x,
            r.y,
            r.w,
            r.h,
            radius,
            if selected {
                color::accent()
            } else {
                color::border()
            },
            if selected { 2.0 } else { 1.0 },
        );
        let size = (layout::FONT_SIZE * z).clamp(6.0, 18.0);
        let small = (layout::SMALL_SIZE * z).clamp(5.0, 15.0);
        let readable = z >= 0.4;
        if readable {
            let title = match g.kind {
                GraphKind::Material => "Material Output",
                GraphKind::Post => "Post Output",
            };
            canvas.text_clipped(
                r.x + 8.0 * z,
                r.y + (head - size) / 2.0 - 1.0,
                size,
                title,
                color::text(),
                r.w - 16.0 * z,
            );
        }
        for (k, (name, _)) in outputs(g.kind).iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let cy = r.y + head + (k as f32 + 0.5) * PORT_H * z;
            let socket = Socket::Output((*name).to_string());
            let input = g.output.get(*name);
            let linked =
                matches!(input, Some(Input::Link(_))) && self.shader_detached() != Some(&socket);
            if linked {
                canvas.fill_circle(r.x, cy, 4.5 * z.max(0.6), color::accent_soft());
            } else {
                canvas.fill_circle(r.x, cy, 4.5 * z.max(0.6), color::raised());
                canvas.stroke_circle(r.x, cy, 4.5 * z.max(0.6), color::text_dim(), 1.2);
            }
            if readable {
                canvas.text_clipped(
                    r.x + 10.0 * z,
                    cy - small / 2.0 - 1.0,
                    small,
                    name,
                    if input.is_some() {
                        color::text()
                    } else {
                        color::text_dim()
                    },
                    r.w * 0.5,
                );
                if !linked {
                    let label = unlinked_label(input, None);
                    let tw = canvas.measure_text(small, &label).min(r.w * 0.45);
                    canvas.text_clipped(
                        r.x + r.w - tw - 10.0 * z,
                        cy - small / 2.0 - 1.0,
                        small,
                        &label,
                        color::text_faint(),
                        r.w * 0.45,
                    );
                }
            }
        }
    }

    /// The link being drawn and the selection box.
    fn shader_draw_drag(&self, canvas: &mut Canvas) {
        match &self.shaded.drag {
            Some(GraphDrag::Wire { from, .. }) => {
                let id = automata_assets::shader_graph_edit::split_link(from).0;
                if let Some((_, a)) = self.shaded.results.iter().find(|(n, _)| n == id) {
                    let b = (self.raw.x, self.raw.y);
                    canvas.polyline(&curve(*a, b), color::accent(), 2.0);
                    canvas.fill_circle(b.0, b.1, 4.0, color::accent());
                }
            }
            Some(GraphDrag::Box { start }) => {
                let (x0, y0) = (start.0.min(self.raw.x), start.1.min(self.raw.y));
                let (w, h) = ((self.raw.x - start.0).abs(), (self.raw.y - start.1).abs());
                canvas.fill_rect(x0, y0, w, h, Color::from_rgba8(242, 240, 235, 18));
                canvas.stroke_rect(x0, y0, w, h, color::accent_soft(), 1.0);
            }
            _ => {}
        }
    }

    /// The input socket (or output) near screen point `(x, y)`.
    fn shader_socket_at(&self, x: f32, y: f32) -> Option<Socket> {
        self.shaded
            .sockets
            .iter()
            .map(|(s, p)| (s, (p.0 - x).hypot(p.1 - y)))
            .filter(|(_, d)| *d <= SOCKET_REACH * 1.4)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(s, _)| s.clone())
    }

    /// The node whose result socket is near `(x, y)`.
    fn shader_result_at(&self, x: f32, y: f32) -> Option<String> {
        self.shaded
            .results
            .iter()
            .find(|(_, p)| (p.0 - x).hypot(p.1 - y) <= SOCKET_REACH)
            .map(|(id, _)| id.clone())
    }

    /// Follows a drag in progress.
    fn shader_canvas_drag(&mut self, c: Rect, g: &ShaderGraph) {
        let Some(drag) = self.shaded.drag.clone() else {
            return;
        };
        let held = self.raw.down || self.raw.middle_down;
        match drag {
            GraphDrag::Move {
                nodes,
                output,
                comments,
                grab,
                moved,
                ..
            } => {
                let w = self.shader_to_world(c, self.raw.x, self.raw.y);
                let delta = [w[0] - grab[0], w[1] - grab[1]];
                let moved = moved || delta[0].abs() + delta[1].abs() > 3.0 / self.shader_zoom();
                if self.raw.down {
                    self.shaded.drag = Some(GraphDrag::Move {
                        nodes,
                        output,
                        comments,
                        grab,
                        delta,
                        moved,
                    });
                    self.cursor = CursorHint::Grab;
                    return;
                }
                self.shaded.drag = None;
                if moved {
                    let out_at = g.output_position();
                    self.edit_shader_graph(|g| {
                        g.move_nodes(&nodes, delta);
                        if output {
                            g.output_at = [snap(out_at[0] + delta[0]), snap(out_at[1] + delta[1])];
                        }
                        for i in comments {
                            if let Some(note) = g.comments.get_mut(i) {
                                note.at =
                                    [snap(note.at[0] + delta[0]), snap(note.at[1] + delta[1])];
                            }
                        }
                    });
                }
            }
            GraphDrag::Pan { last } => {
                if held {
                    let z = self.shader_zoom();
                    self.shaded.pan[0] += (self.raw.x - last.0) / z;
                    self.shaded.pan[1] += (self.raw.y - last.1) / z;
                    self.shaded.drag = Some(GraphDrag::Pan {
                        last: (self.raw.x, self.raw.y),
                    });
                    self.cursor = CursorHint::Grab;
                } else {
                    self.shaded.drag = None;
                }
            }
            GraphDrag::Wire { from, detached } => {
                if self.raw.down {
                    self.cursor = CursorHint::Grab;
                    return;
                }
                self.shaded.drag = None;
                self.shader_drop_wire(c, &from, detached);
            }
            GraphDrag::Box { start } => {
                if self.raw.down {
                    return;
                }
                self.shaded.drag = None;
                let (x0, y0) = (start.0.min(self.raw.x), start.1.min(self.raw.y));
                let (x1, y1) = (start.0.max(self.raw.x), start.1.max(self.raw.y));
                let mut picked: Vec<String> = selected_nodes(&self.shaded.sel).to_vec();
                for (item, r) in &self.shaded.items {
                    if let GraphItem::Node(id) = item {
                        let inside = r.x < x1 && r.x + r.w > x0 && r.y < y1 && r.y + r.h > y0;
                        if inside && !picked.contains(id) {
                            picked.push(id.clone());
                        }
                    }
                }
                self.shaded.sel = if picked.is_empty() {
                    ShaderSel::None
                } else {
                    ShaderSel::Nodes(picked)
                };
            }
        }
    }

    /// A link dropped: onto an input links it there; elsewhere unlinks
    /// the input it was picked up from, or (a new link) opens the Add
    /// menu, the node added being fed from it.
    fn shader_drop_wire(&mut self, c: Rect, from: &str, detached: Option<Socket>) {
        let (x, y) = (self.raw.x, self.raw.y);
        if let Some(to) = self.shader_socket_at(x, y) {
            if detached.as_ref() == Some(&to) {
                return;
            }
            let mut result = Ok(());
            self.edit_shader_graph(|g| {
                if let Some(old) = &detached {
                    g.set_input(old, None);
                }
                result = g.connect(from, &to);
            });
            if let Err(e) = result {
                self.log(super::LogLevel::Warn, e);
            }
            return;
        }
        if let Some(old) = detached {
            self.edit_shader_graph(|g| g.set_input(&old, None));
            return;
        }
        if c.contains(x, y) && !self.shaded.items.iter().any(|(_, r)| r.contains(x, y)) {
            self.shaded.pending_link = Some(from.to_string());
            let items = self.shader_root_menu(c, x, y);
            self.open_menu(x, y, items);
        }
    }

    /// Clicks, wheel and right-clicks on the canvas.
    fn shader_canvas_input(&mut self, c: Rect, g: &ShaderGraph) {
        if !self.hot(c) || self.shaded.drag.is_some() {
            return;
        }
        let (px, py) = (self.p.x, self.p.y);
        if self.p.scroll != 0.0 {
            let before = self.shader_to_world(c, px, py);
            let z = (self.shader_zoom() * 1.15f32.powf(self.p.scroll)).clamp(0.2, 2.5);
            self.shaded.zoom = z;
            let after = self.shader_to_world(c, px, py);
            self.shaded.pan[0] += after[0] - before[0];
            self.shaded.pan[1] += after[1] - before[1];
        }
        let result = self.shader_result_at(px, py);
        let socket = self.shader_socket_at(px, py);
        let hit = self
            .shaded
            .items
            .iter()
            .rev()
            .find(|(_, r)| r.contains(px, py))
            .map(|(i, _)| i.clone());
        if result.is_some() || socket.is_some() {
            self.cursor = CursorHint::Pointer;
        }
        if self.p.pressed {
            if let Some(intent) = self.commit_edit() {
                self.out.push(intent);
            }
            self.shaded.pending_link = None;
            self.shader_canvas_press(c, g, result, socket, hit);
        } else if self.p.middle_pressed {
            self.shaded.drag = Some(GraphDrag::Pan { last: (px, py) });
        } else if self.p.right_pressed {
            self.shaded.pending_link = None;
            self.shader_canvas_menu(c, g, hit);
        }
    }

    fn shader_canvas_press(
        &mut self,
        c: Rect,
        g: &ShaderGraph,
        result: Option<String>,
        socket: Option<Socket>,
        hit: Option<GraphItem>,
    ) {
        let (px, py) = (self.p.x, self.p.y);
        if let Some(from) = result {
            self.shaded.drag = Some(GraphDrag::Wire {
                from,
                detached: None,
            });
            return;
        }
        if let Some(s) = socket {
            if let Some(Input::Link(link)) = g.input_of(&s) {
                self.shaded.drag = Some(GraphDrag::Wire {
                    from: link.clone(),
                    detached: Some(s),
                });
                return;
            }
        }
        let grab = self.shader_to_world(c, px, py);
        let start_move = |nodes: Vec<String>, output: bool, comments: Vec<usize>| GraphDrag::Move {
            nodes,
            output,
            comments,
            grab,
            delta: [0.0; 2],
            moved: false,
        };
        match hit {
            Some(GraphItem::Node(id)) => {
                let mut ids = selected_nodes(&self.shaded.sel).to_vec();
                if self.p.shift {
                    if let Some(k) = ids.iter().position(|n| *n == id) {
                        ids.remove(k);
                    } else {
                        ids.push(id);
                    }
                    self.shaded.sel = if ids.is_empty() {
                        ShaderSel::None
                    } else {
                        ShaderSel::Nodes(ids)
                    };
                    return;
                }
                if !ids.contains(&id) {
                    ids = vec![id];
                }
                self.shaded.sel = ShaderSel::Nodes(ids.clone());
                self.shaded.drag = Some(start_move(ids, false, Vec::new()));
            }
            Some(GraphItem::Output) => {
                self.shaded.sel = ShaderSel::Output;
                self.shaded.drag = Some(start_move(Vec::new(), true, Vec::new()));
            }
            Some(GraphItem::Group(i)) => {
                self.shaded.sel = ShaderSel::Group(i);
                let nodes = g
                    .groups
                    .get(i)
                    .map(|gr| gr.nodes.clone())
                    .unwrap_or_default();
                self.shaded.drag = Some(start_move(nodes, false, Vec::new()));
            }
            Some(GraphItem::Comment(i)) => {
                self.shaded.sel = ShaderSel::Comment(i);
                self.shaded.drag = Some(start_move(Vec::new(), false, vec![i]));
            }
            None if self.p.double_click => {
                let items = self.shader_root_menu(c, px, py);
                self.open_menu(px, py, items);
            }
            None if self.p.shift => {
                self.shaded.drag = Some(GraphDrag::Box { start: (px, py) });
            }
            None => {
                self.shaded.sel = ShaderSel::None;
                self.shaded.drag = Some(GraphDrag::Pan { last: (px, py) });
            }
        }
    }

    /// The background's menu: the Add categories, a comment, grouping and
    /// framing.
    pub(super) fn shader_root_menu(&self, c: Rect, x: f32, y: f32) -> Vec<MenuItem> {
        let item = |label: &str, a: ShaderAction, on: bool| {
            MenuItem::ui(label, "", UiAction::Shader(a), on)
        };
        let mut items: Vec<MenuItem> = CATEGORIES
            .iter()
            .zip(0u8..)
            .map(|((name, _), i)| {
                item(
                    &format!("Add {name}\u{2026}"),
                    ShaderAction::AddMenu { category: i, x, y },
                    true,
                )
            })
            .collect();
        #[allow(clippy::cast_possible_truncation)]
        let inputs = CATEGORIES.len() as u8;
        items.push(item(
            "Add Scene Input\u{2026}",
            ShaderAction::AddMenu {
                category: inputs,
                x,
                y,
            },
            true,
        ));
        let w = self.shader_to_world(c, x, y);
        items.push(MenuItem::separator());
        items.push(item(
            "Add Comment",
            ShaderAction::AddComment { x: w[0], y: w[1] },
            true,
        ));
        items.push(item(
            "Group Selected",
            ShaderAction::GroupSelection,
            !selected_nodes(&self.shaded.sel).is_empty(),
        ));
        items.push(MenuItem::separator());
        items.push(item("Tidy Up", ShaderAction::Tidy, !g_empty(self)));
        items.push(item("Frame All", ShaderAction::FrameAll, true));
        items
    }

    fn shader_canvas_menu(&mut self, c: Rect, g: &ShaderGraph, hit: Option<GraphItem>) {
        let (px, py) = (self.p.x, self.p.y);
        let item = |label: String, a: ShaderAction, on: bool| {
            MenuItem::ui(label, "", UiAction::Shader(a), on)
        };
        let items = match hit {
            Some(GraphItem::Node(id)) => {
                if !selected_nodes(&self.shaded.sel).contains(&id) {
                    self.shaded.sel = ShaderSel::Nodes(vec![id]);
                }
                let mut items = vec![
                    MenuItem::ui(
                        "Duplicate",
                        "Ctrl+D",
                        UiAction::Shader(ShaderAction::DuplicateSelection),
                        true,
                    ),
                    MenuItem::ui(
                        "Group",
                        "Ctrl+G",
                        UiAction::Shader(ShaderAction::GroupSelection),
                        true,
                    ),
                    MenuItem::separator(),
                ];
                for (i, (name, _)) in outputs(g.kind).iter().enumerate() {
                    items.push(item(
                        format!("Use as the Output's {name}"),
                        ShaderAction::LinkToOutput(i),
                        true,
                    ));
                }
                items.push(MenuItem::separator());
                items.push(MenuItem::ui(
                    "Delete",
                    "Del",
                    UiAction::Shader(ShaderAction::DeleteSelection),
                    true,
                ));
                items
            }
            Some(GraphItem::Group(i)) => {
                self.shaded.sel = ShaderSel::Group(i);
                vec![item("Ungroup".into(), ShaderAction::Ungroup(i), true)]
            }
            Some(GraphItem::Comment(i)) => {
                self.shaded.sel = ShaderSel::Comment(i);
                vec![item(
                    "Delete Comment".into(),
                    ShaderAction::DeleteSelection,
                    true,
                )]
            }
            Some(GraphItem::Output) => {
                self.shaded.sel = ShaderSel::Output;
                vec![item("Frame All".into(), ShaderAction::FrameAll, true)]
            }
            None => self.shader_root_menu(c, px, py),
        };
        self.open_menu(px, py, items);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_labels_and_resampling() {
        let pts = curve((0.0, 0.0), (100.0, 50.0));
        assert_eq!(pts.first(), Some(&(0.0, 0.0)));
        let last = pts.last().unwrap();
        assert!((last.0 - 100.0).abs() < 1e-3 && (last.1 - 50.0).abs() < 1e-3);
        assert_eq!(numbers_label(&[0.5, 1.0]), "0.5, 1");
        assert_eq!(
            unlinked_label(None, Some(PortDefault::Scene("in.uv", "in.uv"))),
            "uv"
        );
        assert_eq!(
            unlinked_label(None, Some(PortDefault::Scene("vec3<f32>(in.uv, 0.0)", ""))),
            "uv"
        );
        assert_eq!(unlinked_label(None, None), "unchanged");
        let src = vec![
            10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 1, 2, 3, 255,
        ];
        let big = resample_square(&src, 2, 4);
        assert_eq!(&big[..4], &[10, 20, 30, 255], "corners keep their colour");
        assert_eq!(&big[(15 * 4)..], &[1, 2, 3, 255]);
        assert_eq!(big[4], 18, "blended between");
        assert_eq!(resample_square(&src, 2, 2), src);
    }
}
