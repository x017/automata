//! The Shader Graph editor's tab: a toolbar, the node canvas
//! (`shader_graph_canvas`) with the generated code under it when shown,
//! a panel on the right with the live preview and the selection's
//! settings, and a status line with the graph's problems.

use std::path::Path;

use automata_assets::shader_graph::{
    inputs, op_named, outputs, GraphKind, GraphNode, Input, PortDefault, PortType, ShaderGraph, OPS,
};
use automata_assets::shader_graph_edit::{split_link, Socket};

use super::menus::{MenuItem, UiAction};
use super::shader_graph_canvas::numbers_label;
use super::shader_graph_editor::{
    numbers_input, op_label, port_numbers, PreviewShape, ShaderAction, ShaderProp, ShaderSel,
    CATEGORIES,
};
use super::ui_editor::{num, LABEL_W, ROW_H, STATUS_H, TOOLBAR_H};
use super::{color, layout, ButtonStyle, CursorHint, EditTarget, Rect, Ui};
use crate::canvas::Canvas;

/// The right panel's width.
const RIGHT_W: f32 = 300.0;

fn item(label: impl Into<String>, a: ShaderAction, on: bool) -> MenuItem {
    MenuItem::ui(label, "", UiAction::Shader(a), on)
}

/// The value a newly set output starts with.
fn output_start(name: &str) -> f32 {
    match name {
        "color" | "alpha" => 1.0,
        "roughness" => 0.5,
        _ => 0.0,
    }
}

impl Ui {
    /// The Shader Graph editor in the center area.
    pub(super) fn shader_graph_doc_view(&mut self, canvas: &mut Canvas, rect: Rect, idx: usize) {
        self.code.check_disk();
        self.drain_code_events();
        canvas.fill_rect(rect.x, rect.y, rect.w, rect.h, color::background());
        if self.p.pressed {
            self.code.focused = rect.contains(self.p.x, self.p.y);
        }
        if idx >= self.code.tabs.len() {
            return;
        }
        self.refresh_shader_graph(idx);
        let path = self.code.tabs[idx].path.clone();
        let toolbar = Rect::new(rect.x, rect.y, rect.w, TOOLBAR_H);
        let status = Rect::new(rect.x, rect.y + rect.h - STATUS_H, rect.w, STATUS_H);
        let body = Rect::new(
            rect.x,
            toolbar.y + toolbar.h,
            rect.w,
            (status.y - toolbar.y - toolbar.h).max(0.0),
        );
        let parsed = self.shaded.parsed.as_ref().map(|(_, g)| g.clone());
        match parsed {
            Some(Ok(graph)) => {
                let rw = RIGHT_W.min(body.w * 0.45);
                let right = Rect::new(body.x + body.w - rw, body.y, rw, body.h);
                let mut center = Rect::new(body.x, body.y, (body.w - rw).max(0.0), body.h);
                if self.shaded.show_code && center.h > 200.0 {
                    let ch = (center.h * 0.4).round();
                    let code = Rect::new(center.x, center.y + center.h - ch, center.w, ch);
                    center.h -= ch;
                    self.shader_code_view(canvas, code);
                }
                self.shader_canvas(canvas, center, &graph);
                self.shader_right_panel(canvas, right, &graph);
                self.shader_toolbar(canvas, toolbar, &graph);
                self.shader_status(canvas, status, &path, idx);
            }
            Some(Err(e)) => {
                self.shaded.preview_rect = None;
                self.shaded.canvas_rect = None;
                self.shader_broken(canvas, body, &e);
                canvas.fill_rect(status.x, status.y, status.w, status.h, color::surface());
            }
            None => {}
        }
    }

    fn shader_toolbar(&mut self, canvas: &mut Canvas, r: Rect, g: &ShaderGraph) {
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::surface());
        canvas.fill_rect(r.x, r.y + r.h - 1.0, r.w, 1.0, color::border());
        let y = r.y + 5.0;
        let h = r.h - 10.0;
        let mut x = r.x + 8.0;
        let add = Rect::new(x, y, 64.0, h);
        if self.button(canvas, add, "Add \u{25be}", ButtonStyle::Normal) {
            if let Some(c) = self.shaded.canvas_rect {
                let (cx, cy) = (c.x + c.w / 2.0, c.y + c.h / 2.0);
                let mut items = self.shader_root_menu(c, cx, cy);
                // Placed in the middle of the view; the menu opens here.
                items.truncate(CATEGORIES.len() + 1);
                self.open_menu(add.x, add.y + add.h + 2.0, items);
            }
        }
        self.tip(
            add,
            "Add a node in the middle of the view (or right-click the canvas)",
        );
        x += add.w + 12.0;
        if g.kind == GraphKind::Material {
            for shape in PreviewShape::ALL {
                let b = Rect::new(x, y, 62.0, h);
                let style = if self.shaded.shape == shape {
                    ButtonStyle::Active
                } else {
                    ButtonStyle::Ghost
                };
                if self.button(canvas, b, shape.label(), style) {
                    self.shader_action(ShaderAction::Shape(shape));
                }
                if shape == PreviewShape::Selected {
                    let tip = match &self.shaded.mesh {
                        Some((name, _)) => format!("Preview on {name}, the selected object"),
                        None => "Select an object with a mesh in the scene to preview on it".into(),
                    };
                    self.tip(b, &tip);
                }
                x += b.w + 2.0;
            }
            x += 10.0;
        }
        let toggles = [
            (
                "Pictures",
                self.shaded.pictures_on,
                ShaderAction::TogglePictures,
                "Show what each node gives on it",
            ),
            (
                "View Code",
                self.shaded.show_code,
                ShaderAction::ToggleCode,
                "Show the shader code the graph makes",
            ),
        ];
        for (label, on, action, tip) in toggles {
            let b = Rect::new(x, y, 78.0, h);
            let style = if on {
                ButtonStyle::Active
            } else {
                ButtonStyle::Ghost
            };
            if self.button(canvas, b, label, style) {
                self.shader_action(action);
            }
            self.tip(b, tip);
            x += b.w + 2.0;
        }
        let frame = Rect::new(x, y, 56.0, h);
        if self.button(canvas, frame, "Frame", ButtonStyle::Ghost) {
            self.shader_action(ShaderAction::FrameAll);
        }
        self.tip(frame, "Fit everything in view (F)");
        let tidy = Rect::new(frame.x + frame.w + 2.0, y, 56.0, h);
        if self.button(canvas, tidy, "Tidy", ButtonStyle::Ghost) {
            self.shader_action(ShaderAction::Tidy);
        }
        self.tip(
            tidy,
            "Lay the nodes out in columns, each left of what it feeds",
        );
        let text = Rect::new(r.x + r.w - 104.0, y, 96.0, h);
        if self.button(canvas, text, "Edit as Text", ButtonStyle::Ghost) {
            self.shader_action(ShaderAction::EditAsText);
        }
        let convert = Rect::new(text.x - 128.0, y, 124.0, h);
        if convert.x > tidy.x + tidy.w + 8.0 {
            let ok = matches!(self.shaded.checked, Some((_, Ok(_))));
            let style = if ok {
                ButtonStyle::Ghost
            } else {
                ButtonStyle::Disabled
            };
            if self.button(canvas, convert, "Convert to Code", style) {
                self.shader_action(ShaderAction::ConvertToWgsl);
            }
            self.tip(
                convert,
                "Write the generated code to a .wgsl file next to the graph and switch the materials using the graph to it",
            );
        }
    }

    fn shader_status(&mut self, canvas: &mut Canvas, r: Rect, path: &Path, idx: usize) {
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::surface());
        canvas.fill_rect(r.x, r.y, r.w, 1.0, color::border());
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut parts = vec![format!("graph \u{201c}{name}\u{201d}")];
        match self.shaded.materials.len() {
            0 => parts.push("no material uses it yet".into()),
            1 => parts.push("used by 1 material".into()),
            n => parts.push(format!("used by {n} materials")),
        }
        if self.code.tabs.get(idx).is_some_and(|t| t.buf.dirty()) {
            parts.push("unsaved: shown everywhere already (Ctrl+S)".into());
        }
        let text = parts.join(" \u{b7} ");
        let tw = canvas.measure_text(layout::SMALL_SIZE, &text);
        canvas.text_clipped(
            r.x + 10.0,
            r.y + 4.0,
            layout::SMALL_SIZE,
            &text,
            color::text_dim(),
            r.w * 0.6,
        );
        let (by_node, general) = self.shader_problems();
        let mut problems = general;
        for (id, list) in by_node {
            problems.extend(list.into_iter().map(|m| format!("{id}: {m}")));
        }
        let (note, c) = match problems.as_slice() {
            [] => ("No problems".to_string(), color::success()),
            [one] => (one.clone(), color::warn()),
            [first, rest @ ..] => (format!("{first} (and {} more)", rest.len()), color::warn()),
        };
        let x = r.x + 20.0 + tw.min(r.w * 0.6);
        canvas.text_clipped(
            x,
            r.y + 4.0,
            layout::SMALL_SIZE,
            &note,
            c,
            (r.x + r.w - x - 10.0).max(0.0),
        );
        if problems.len() > 1 {
            self.tip(Rect::new(x, r.y, r.x + r.w - x, r.h), &problems.join("\n"));
        }
    }

    fn shader_broken(&mut self, canvas: &mut Canvas, r: Rect, error: &str) {
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::viewport_bg());
        let w = (r.w - 80.0).clamp(200.0, 640.0);
        let x = r.x + (r.w - w) / 2.0;
        let mut y = r.y + 60.0;
        canvas.text_in(
            crate::canvas::Face::Medium,
            x,
            y,
            16.0,
            "This shader graph doesn't read",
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
            self.set_shader_graph_source(true);
        }
    }

    /// The bar above a graph shown as text.
    pub(super) fn shader_source_bar(&mut self, canvas: &mut Canvas, r: Rect) {
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::surface());
        canvas.fill_rect(r.x, r.y + r.h - 1.0, r.w, 1.0, color::border());
        canvas.text(
            r.x + 12.0,
            r.y + (r.h - layout::SMALL_SIZE) / 2.0 - 1.0,
            layout::SMALL_SIZE,
            "The shader graph as text",
            color::text_dim(),
        );
        if self.button(
            canvas,
            Rect::new(r.x + r.w - 128.0, r.y + 4.0, 120.0, r.h - 8.0),
            "Back to the Graph",
            ButtonStyle::Ghost,
        ) {
            self.set_shader_graph_source(false);
        }
    }

    // ----- the generated code ---------------------------------------------

    /// The generated WGSL, the selected nodes' lines lit; clicking a
    /// node's line selects it.
    fn shader_code_view(&mut self, canvas: &mut Canvas, r: Rect) {
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::background());
        canvas.fill_rect(r.x, r.y, r.w, 1.0, color::border());
        let Some((_, Ok(compiled))) = &self.shaded.checked else {
            canvas.text(
                r.x + 12.0,
                r.y + 12.0,
                layout::FONT_SIZE,
                "No code while the graph has problems (see the status line)",
                color::warn(),
            );
            return;
        };
        let compiled = compiled.clone();
        let line_h = 18.0;
        let size = layout::SMALL_SIZE;
        let lines: Vec<&str> = compiled.wgsl.lines().collect();
        if self.hot(r) && self.p.scroll != 0.0 {
            self.shaded.code_scroll -= self.p.scroll * line_h * 3.0;
        }
        #[allow(clippy::cast_precision_loss)]
        let max = (lines.len() as f32 * line_h + 16.0 - r.h).max(0.0);
        self.shaded.code_scroll = self.shaded.code_scroll.clamp(0.0, max);
        let selected = super::shader_graph_editor::selected_nodes(&self.shaded.sel).to_vec();
        let prev = canvas.set_clip(Some((r.x, r.y + 1.0, r.w, r.h - 1.0)));
        let gutter = 44.0;
        let mut y = r.y + 8.0 - self.shaded.code_scroll;
        for (i, line) in lines.iter().enumerate() {
            if y + line_h >= r.y && y <= r.y + r.h {
                #[allow(clippy::cast_possible_truncation)]
                let n = (i + 1) as u32;
                let node = compiled.node_at_line(n).map(str::to_string);
                let row = Rect::new(r.x, y, r.w, line_h);
                let lit = node.as_ref().is_some_and(|id| selected.contains(id));
                if lit {
                    canvas.fill_rect(row.x, row.y, row.w, row.h, color::select());
                }
                if let Some(id) = &node {
                    if self.hot(row) {
                        self.cursor = CursorHint::Pointer;
                        if !lit {
                            canvas.fill_rect(row.x, row.y, row.w, row.h, color::surface());
                        }
                        if self.p.pressed {
                            self.shaded.sel = ShaderSel::Nodes(vec![id.clone()]);
                        }
                    }
                }
                let label = n.to_string();
                let lw = canvas.measure_text(size, &label);
                canvas.text(
                    r.x + gutter - lw - 10.0,
                    y + 2.0,
                    size,
                    &label,
                    color::text_faint(),
                );
                let c = if line.trim_start().starts_with("//") {
                    color::text_dim()
                } else {
                    color::text()
                };
                canvas.text_in(
                    crate::canvas::Face::Mono,
                    r.x + gutter,
                    y + 1.0,
                    size,
                    line,
                    c,
                );
            }
            y += line_h;
        }
        canvas.restore_clip(prev);
    }

    // ----- the right panel ------------------------------------------------

    /// The preview on top; the selection's settings (or the graph's)
    /// under it, scrolling.
    fn shader_right_panel(&mut self, canvas: &mut Canvas, r: Rect, g: &ShaderGraph) {
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::surface());
        canvas.fill_rect(r.x, r.y, 1.0, r.h, color::border());
        let side = (r.w - 24.0).min(r.h * 0.42).max(0.0);
        let preview = Rect::new(r.x + (r.w - side) / 2.0, r.y + 12.0, side, side);
        self.shader_preview(canvas, preview, g);
        let list = Rect::new(
            r.x,
            preview.y + side + 10.0,
            r.w,
            (r.y + r.h - preview.y - side - 10.0).max(0.0),
        );
        canvas.fill_rect(list.x, list.y, list.w, 1.0, color::border());
        if list.contains(self.p.x, self.p.y) && self.p.scroll != 0.0 {
            self.shaded.right_scroll =
                (self.shaded.right_scroll - self.p.scroll * ROW_H * 3.0).max(0.0);
        }
        let prev = canvas.set_clip(Some((list.x, list.y + 1.0, list.w, list.h)));
        let clip = self.clip;
        self.clip = (list.y.max(clip.0), (list.y + list.h).min(clip.1));
        let top = list.y + 10.0 - self.shaded.right_scroll;
        let at = (r.x + 12.0, top, r.w - 24.0);
        let y = match self.shaded.sel.clone() {
            ShaderSel::Nodes(ids) => match ids.first().and_then(|id| g.node(id)).cloned() {
                Some(n) => self.shader_node_panel(canvas, at, g, &n, ids.len()),
                None => self.shader_graph_panel(canvas, at, g),
            },
            ShaderSel::Output => self.shader_output_panel(canvas, at, g),
            ShaderSel::Group(i) => self.shader_group_panel(canvas, at, i),
            ShaderSel::Comment(_) => self.shader_comment_panel(canvas, at),
            ShaderSel::None => self.shader_graph_panel(canvas, at, g),
        };
        let max = (y - top + 20.0 - list.h).max(0.0);
        self.shaded.right_scroll = self.shaded.right_scroll.min(max);
        self.clip = clip;
        canvas.restore_clip(prev);
    }

    /// The live preview: the GPU's picture, else the editor's own.
    fn shader_preview(&mut self, canvas: &mut Canvas, r: Rect, g: &ShaderGraph) {
        if r.w < 40.0 {
            self.shaded.preview_rect = None;
            return;
        }
        self.shaded.preview_rect = Some(r);
        canvas.fill_rounded(
            r.x - 1.0,
            r.y - 1.0,
            r.w + 2.0,
            r.h + 2.0,
            layout::RADIUS,
            color::border(),
        );
        canvas.fill_rect(r.x, r.y, r.w, r.h, color::viewport_bg());
        let s = canvas.scale();
        if let Some((rgba, w, h)) = &self.shaded.preview {
            #[allow(clippy::cast_precision_loss)]
            let (lw, lh) = (*w as f32 / s, *h as f32 / s);
            canvas.blit_rgba(r.x + (r.w - lw) / 2.0, r.y + (r.h - lh) / 2.0, *w, *h, rgba);
            return;
        }
        // Without a GPU: the editor's own picture of the result, scaled.
        let picture = self.shader_pictures().map(|p| (p.result.clone(), p.size));
        if let Some((px, from)) = picture {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let size = (r.w * s).floor().max(1.0) as u32;
            #[allow(clippy::cast_precision_loss)]
            let lw = size as f32 / s;
            let img = super::shader_graph_canvas::resample_square(&px, from, size);
            canvas.blit_rgba(
                r.x + (r.w - lw) / 2.0,
                r.y + (r.w - lw) / 2.0,
                size,
                size,
                &img,
            );
        }
        let note = match g.kind {
            GraphKind::Material => "A quick preview: the real one needs a GPU",
            GraphKind::Post => "A quick preview over a test picture",
        };
        if self.shaded.preview.is_none() && self.hot(r) {
            self.tip(r, note);
        }
    }

    fn shader_label(canvas: &mut Canvas, x: f32, y: f32, label: &str) {
        canvas.text_clipped(
            x,
            y + 5.0,
            layout::FONT_SIZE,
            label,
            color::text_dim(),
            LABEL_W - 6.0,
        );
    }

    fn shader_note(
        canvas: &mut Canvas,
        (x, y, w): (f32, f32, f32),
        text: &str,
        c: tiny_skia::Color,
    ) -> f32 {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let width = ((w / 7.0) as usize).max(12);
        let mut y = y;
        let text = text.replace('`', "");
        for line in super::code_view::wrap(&text, width) {
            canvas.text_clipped(x, y + 2.0, layout::SMALL_SIZE, &line, c, w);
            y += 17.0;
        }
        y + 6.0
    }

    /// A labelled text field. Returns the next row's y.
    fn shader_field(
        &mut self,
        canvas: &mut Canvas,
        (x, y, w): (f32, f32, f32),
        label: &str,
        prop: ShaderProp,
        value: &str,
    ) -> f32 {
        Self::shader_label(canvas, x, y, label);
        let field = Rect::new(x + LABEL_W, y, w - LABEL_W, ROW_H - 4.0);
        self.field_box(canvas, field, EditTarget::Shader(prop), false, value, "");
        y + ROW_H
    }

    /// A row of number fields (`make(i)` names each).
    fn shader_numbers(
        &mut self,
        canvas: &mut Canvas,
        (x, y, w): (f32, f32, f32),
        values: &[f32],
        make: impl Fn(u8) -> ShaderProp,
    ) {
        let n = values.len().max(1);
        #[allow(clippy::cast_precision_loss)]
        let fw = (w - 4.0 * (n as f32 - 1.0)) / n as f32;
        for (i, v) in values.iter().enumerate() {
            #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
            let field = Rect::new(x + i as f32 * (fw + 4.0), y, fw, ROW_H - 4.0);
            #[allow(clippy::cast_possible_truncation)]
            self.field_box(
                canvas,
                field,
                EditTarget::Shader(make(i as u8)),
                true,
                &num(*v),
                "",
            );
        }
    }

    /// Buttons 1–4 picking how many numbers something holds.
    fn shader_width_buttons(
        &mut self,
        canvas: &mut Canvas,
        (x, y): (f32, f32),
        now: usize,
        port: Option<usize>,
    ) {
        for k in 1..=4u8 {
            let b = Rect::new(x + f32::from(k - 1) * 24.0, y, 22.0, ROW_H - 4.0);
            let style = if usize::from(k) == now {
                ButtonStyle::Active
            } else {
                ButtonStyle::Ghost
            };
            if self.button(canvas, b, &k.to_string(), style) {
                self.shader_action(ShaderAction::SetWidth(port, k));
            }
        }
    }

    /// A drop-down: shows `text`; a click opens `items`.
    fn shader_pick(
        &mut self,
        canvas: &mut Canvas,
        r: Rect,
        text: &str,
        items: impl FnOnce(&Self) -> Vec<MenuItem>,
    ) {
        if !self.row_visible(r) {
            return;
        }
        if self.button(canvas, r, &format!("{text} \u{25be}"), ButtonStyle::Normal) {
            if let Some(intent) = self.commit_edit() {
                self.out.push(intent);
            }
            let list = items(self);
            self.open_menu(r.x, r.y + r.h + 2.0, list);
        }
    }

    #[allow(clippy::too_many_lines)]
    fn shader_node_panel(
        &mut self,
        canvas: &mut Canvas,
        (x, y, w): (f32, f32, f32),
        g: &ShaderGraph,
        n: &GraphNode,
        count: usize,
    ) -> f32 {
        let title = if count > 1 {
            format!("{count} nodes selected (showing {})", n.id)
        } else {
            op_label(&n.op)
        };
        let mut y = self.section_head(canvas, x, y, &title);
        let op = op_named(&n.op);
        if let Some(op) = op {
            y = Self::shader_note(canvas, (x, y, w), op.doc, color::text_dim());
        }
        y = self.shader_field(canvas, (x, y, w), "Id", ShaderProp::Id, &n.id);
        Self::shader_label(canvas, x, y, "Operation");
        let kind = g.kind;
        self.shader_pick(
            canvas,
            Rect::new(x + LABEL_W, y, w - LABEL_W, ROW_H - 4.0),
            &op_label(&n.op),
            |_| {
                let mut items = Vec::new();
                for (k, (_, names)) in CATEGORIES.iter().enumerate() {
                    if k > 0 {
                        items.push(MenuItem::separator());
                    }
                    for name in *names {
                        if let Some(i) = OPS.iter().position(|o| o.name == *name) {
                            items.push(item(
                                op_label(name),
                                ShaderAction::SetOp(i),
                                OPS[i].works_in(kind),
                            ));
                        }
                    }
                }
                items
            },
        );
        y += ROW_H;
        match n.op.as_str() {
            "input" => {
                Self::shader_label(canvas, x, y, "Reads");
                self.shader_pick(
                    canvas,
                    Rect::new(x + LABEL_W, y, w - LABEL_W, ROW_H - 4.0),
                    &op_label(&n.name),
                    |_| {
                        inputs(kind)
                            .iter()
                            .enumerate()
                            .map(|(i, (name, _))| {
                                item(op_label(name), ShaderAction::SetInput(i), true)
                            })
                            .collect()
                    },
                );
                y += ROW_H;
            }
            "param" | "number" => {
                if n.op == "param" {
                    y = self.shader_field(canvas, (x, y, w), "Name", ShaderProp::Name, &n.name);
                }
                Self::shader_label(canvas, x, y, "Numbers");
                self.shader_width_buttons(canvas, (x + LABEL_W, y), n.value.len(), None);
                y += ROW_H;
                Self::shader_label(
                    canvas,
                    x,
                    y,
                    if n.op == "param" { "Default" } else { "Value" },
                );
                self.shader_numbers(
                    canvas,
                    (x + LABEL_W, y, w - LABEL_W),
                    &n.value,
                    ShaderProp::Value,
                );
                y += ROW_H;
                if n.op == "param" {
                    y = Self::shader_note(
                        canvas,
                        (x, y, w),
                        "Materials using the graph can change this number (and animations can key it)",
                        color::text_faint(),
                    );
                }
            }
            _ => {}
        }
        // Its inputs.
        let ports = op.map_or(&[][..], |o| o.ports);
        if !ports.is_empty() {
            y = self.section_head(canvas, x, y, "Inputs");
        }
        for (p, port) in ports.iter().enumerate() {
            Self::shader_label(canvas, x, y, port.name);
            let fx = x + LABEL_W;
            let fw = w - LABEL_W;
            let input = n.inputs.get(port.name);
            if let Some(Input::Link(link)) = input {
                let from = split_link(link).0.to_string();
                let b = Rect::new(fx, y, fw - 28.0, ROW_H - 4.0);
                if self.button(canvas, b, &format!("from {link}"), ButtonStyle::Normal) {
                    self.shaded.sel = ShaderSel::Nodes(vec![from]);
                }
                self.tip(b, "Linked: click to select the node it comes from");
                let x_btn = Rect::new(fx + fw - 24.0, y, 24.0, ROW_H - 4.0);
                if self.button(canvas, x_btn, "\u{d7}", ButtonStyle::Ghost) {
                    self.shader_action(ShaderAction::Disconnect(p));
                }
                self.tip(x_btn, "Disconnect");
                y += ROW_H;
                continue;
            }
            match port_numbers(input, Some(port.default)) {
                Some(values) => {
                    if port.ty == PortType::Any {
                        self.shader_width_buttons(canvas, (fx, y), values.len(), Some(p));
                        y += ROW_H;
                    }
                    #[allow(clippy::cast_possible_truncation)]
                    let pi = p as u8;
                    self.shader_numbers(canvas, (fx, y, fw), &values, |i| ShaderProp::Port(pi, i));
                    y += ROW_H;
                }
                None => {
                    let scene = match port.default {
                        PortDefault::Scene(m, _) => m.trim_start_matches("in."),
                        PortDefault::Value(_) => "",
                    };
                    let b = Rect::new(fx, y, fw, ROW_H - 4.0);
                    let width = match port.ty {
                        PortType::Is(t) => t.width(),
                        PortType::Any => 1,
                    };
                    #[allow(clippy::cast_possible_truncation)]
                    let wb = width as u8;
                    if self.button(
                        canvas,
                        b,
                        &format!("scene {scene} (set numbers)"),
                        ButtonStyle::Ghost,
                    ) {
                        self.shader_action(ShaderAction::SetWidth(Some(p), wb));
                    }
                    self.tip(
                        b,
                        "Reads the scene unless linked; click to type numbers instead",
                    );
                    y += ROW_H;
                }
            }
        }
        // Where it goes.
        y = self.section_head(canvas, x, y, "Use");
        Self::shader_label(canvas, x, y, "Output");
        let feeds: Vec<&str> = outputs(kind)
            .iter()
            .filter(|(name, _)| {
                matches!(g.output.get(*name), Some(Input::Link(l)) if split_link(l).0 == n.id)
            })
            .map(|(name, _)| *name)
            .collect();
        let shown = if feeds.is_empty() {
            "Link to\u{2026}".to_string()
        } else {
            feeds.join(", ")
        };
        self.shader_pick(
            canvas,
            Rect::new(x + LABEL_W, y, w - LABEL_W, ROW_H - 4.0),
            &shown,
            |_| {
                outputs(kind)
                    .iter()
                    .enumerate()
                    .map(|(i, (name, _))| item(op_label(name), ShaderAction::LinkToOutput(i), true))
                    .collect()
            },
        );
        y += ROW_H + 4.0;
        let (by_node, _) = self.shader_problems();
        if let Some(problems) = by_node.get(&n.id) {
            y = self.section_head(canvas, x, y, "Problems");
            for p in problems {
                y = Self::shader_note(canvas, (x, y, w), p, color::danger());
            }
        }
        let b = Rect::new(x, y, 90.0, ROW_H - 2.0);
        if self.button(canvas, b, "Duplicate", ButtonStyle::Ghost) {
            self.shader_action(ShaderAction::DuplicateSelection);
        }
        let d = Rect::new(x + 96.0, y, 80.0, ROW_H - 2.0);
        if self.button(canvas, d, "Delete", ButtonStyle::Danger) {
            self.shader_action(ShaderAction::DeleteSelection);
        }
        y + ROW_H + 10.0
    }

    fn shader_output_panel(
        &mut self,
        canvas: &mut Canvas,
        (x, y, w): (f32, f32, f32),
        g: &ShaderGraph,
    ) -> f32 {
        let mut y = self.section_head(canvas, x, y, "Output");
        y = Self::shader_note(
            canvas,
            (x, y, w),
            "What the graph sets. Anything left unset keeps the scene's own value.",
            color::text_dim(),
        );
        for (o, (name, ty)) in outputs(g.kind).iter().enumerate() {
            Self::shader_label(canvas, x, y, name);
            let (fx, fw) = (x + LABEL_W, w - LABEL_W);
            let socket = Socket::Output((*name).to_string());
            match g.output.get(*name) {
                Some(Input::Link(link)) => {
                    let from = split_link(link).0.to_string();
                    let b = Rect::new(fx, y, fw - 28.0, ROW_H - 4.0);
                    if self.button(canvas, b, &format!("from {link}"), ButtonStyle::Normal) {
                        self.shaded.sel = ShaderSel::Nodes(vec![from]);
                    }
                    let x_btn = Rect::new(fx + fw - 24.0, y, 24.0, ROW_H - 4.0);
                    if self.button(canvas, x_btn, "\u{d7}", ButtonStyle::Ghost) {
                        self.shader_action(ShaderAction::DisconnectOutput(o));
                    }
                    self.tip(x_btn, "Disconnect");
                }
                Some(input) => {
                    let values = port_numbers(Some(input), None).unwrap_or_default();
                    #[allow(clippy::cast_possible_truncation)]
                    let oi = o as u8;
                    self.shader_numbers(canvas, (fx, y, fw - 28.0), &values, |i| {
                        ShaderProp::Output(oi, i)
                    });
                    let x_btn = Rect::new(fx + fw - 24.0, y, 24.0, ROW_H - 4.0);
                    if self.button(canvas, x_btn, "\u{d7}", ButtonStyle::Ghost) {
                        self.shader_action(ShaderAction::DisconnectOutput(o));
                    }
                    self.tip(x_btn, "Leave it unset");
                }
                None => {
                    let b = Rect::new(fx, y, fw, ROW_H - 4.0);
                    if self.button(canvas, b, "unset (set numbers)", ButtonStyle::Ghost) {
                        let input = numbers_input(vec![output_start(name); ty.width()]);
                        self.edit_shader_graph(|g| g.set_input(&socket, Some(input)));
                    }
                }
            }
            y += ROW_H;
        }
        y
    }

    fn shader_group_panel(
        &mut self,
        canvas: &mut Canvas,
        (x, y, w): (f32, f32, f32),
        i: usize,
    ) -> f32 {
        let title = self
            .shader_graph()
            .and_then(|g| g.groups.get(i))
            .map(|gr| gr.title.clone())
            .unwrap_or_default();
        let mut y = self.section_head(canvas, x, y, "Group");
        y = self.shader_field(canvas, (x, y, w), "Title", ShaderProp::GroupTitle, &title);
        y = Self::shader_note(
            canvas,
            (x, y, w),
            "Drag the title to move the group's nodes together. Groups only tidy the canvas: they don't change the look.",
            color::text_dim(),
        );
        let b = Rect::new(x, y, 90.0, ROW_H - 2.0);
        if self.button(canvas, b, "Ungroup", ButtonStyle::Ghost) {
            self.shader_action(ShaderAction::Ungroup(i));
        }
        y + ROW_H + 10.0
    }

    fn shader_comment_panel(&mut self, canvas: &mut Canvas, (x, y, w): (f32, f32, f32)) -> f32 {
        let text = match (&self.shaded.sel, self.shader_graph()) {
            (ShaderSel::Comment(i), Some(g)) => g
                .comments
                .get(*i)
                .map(|c| c.text.clone())
                .unwrap_or_default(),
            _ => String::new(),
        };
        let mut y = self.section_head(canvas, x, y, "Comment");
        y = self.shader_field(canvas, (x, y, w), "Text", ShaderProp::CommentText, &text);
        let b = Rect::new(x, y, 80.0, ROW_H - 2.0);
        if self.button(canvas, b, "Delete", ButtonStyle::Danger) {
            self.shader_action(ShaderAction::DeleteSelection);
        }
        y + ROW_H + 10.0
    }

    /// Nothing selected: the graph's params, outputs and materials.
    fn shader_graph_panel(
        &mut self,
        canvas: &mut Canvas,
        (x, y, w): (f32, f32, f32),
        g: &ShaderGraph,
    ) -> f32 {
        let kind = match g.kind {
            GraphKind::Material => "Material graph",
            GraphKind::Post => "Post graph",
        };
        let mut y = self.section_head(canvas, x, y, kind);
        y = Self::shader_note(
            canvas,
            (x, y, w),
            "Right-click the canvas to add nodes. Drag from a node's right edge onto an input to link them; drag a linked input away to unlink it.",
            color::text_dim(),
        );
        y = self.section_head(canvas, x, y, "Params");
        let params = match &self.shaded.checked {
            Some((_, Ok(c))) => c.params.clone(),
            _ => Vec::new(),
        };
        if params.is_empty() {
            y = Self::shader_note(
                canvas,
                (x, y, w),
                "None yet: add a Param node for a number materials can change.",
                color::text_faint(),
            );
        }
        for p in params {
            let row = Rect::new(x, y, w, ROW_H - 4.0);
            let hot = self.hot(row);
            if hot {
                canvas.fill_rect(row.x - 4.0, row.y, row.w + 8.0, row.h, color::hover());
                self.cursor = CursorHint::Pointer;
                if self.p.pressed {
                    self.shaded.sel = ShaderSel::Nodes(vec![p.node.clone()]);
                }
            }
            let name = if p.name.is_empty() {
                p.node.clone()
            } else {
                p.name.clone()
            };
            canvas.text_clipped(
                x,
                y + 4.0,
                layout::FONT_SIZE,
                &name,
                color::text(),
                w * 0.45,
            );
            let right = format!("{}  {}", p.slots_label(), numbers_label(&p.default));
            let tw = canvas
                .measure_text(layout::SMALL_SIZE, &right)
                .min(w * 0.55);
            canvas.text_clipped(
                x + w - tw,
                y + 5.0,
                layout::SMALL_SIZE,
                &right,
                color::text_dim(),
                w * 0.55,
            );
            y += ROW_H;
        }
        y = self.section_head(canvas, x, y, "Output");
        for (name, _) in outputs(g.kind) {
            let what = match g.output.get(*name) {
                Some(Input::Link(l)) => format!("from {l}"),
                Some(Input::Number(v)) => num(*v),
                Some(Input::Vector(v)) => numbers_label(v),
                None => "unset".into(),
            };
            canvas.text_clipped(
                x,
                y + 4.0,
                layout::FONT_SIZE,
                name,
                color::text_dim(),
                LABEL_W,
            );
            canvas.text_clipped(
                x + LABEL_W,
                y + 4.0,
                layout::FONT_SIZE,
                &what,
                color::text(),
                w - LABEL_W,
            );
            y += ROW_H - 4.0;
        }
        y = self.section_head(canvas, x, y + 4.0, "Used by");
        if self.shaded.materials.is_empty() {
            y = Self::shader_note(
                canvas,
                (x, y, w),
                "No material yet: choose this graph in a material's Shader row.",
                color::text_faint(),
            );
        }
        for m in self.shaded.materials.clone() {
            let name = m
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let b = Rect::new(x, y, w, ROW_H - 4.0);
            if self.button(canvas, b, &name, ButtonStyle::Ghost) {
                self.open_code(&m, None);
            }
            self.tip(b, "Open the material");
            y += ROW_H;
        }
        y
    }
}
