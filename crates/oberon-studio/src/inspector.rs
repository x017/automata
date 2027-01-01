//! The right panel: Design (how it looks) and Game (how the game uses it).

use oberon::ui::ui_editor::num;
use oberon::uidoc::{self, NodeKind, UiNode, UiOverride, UiPlacement, UiShadow, UiStyle};

use crate::app::App;
use crate::menu::{Action, Item, Popup};
use crate::model::{Laid, Model, RightTab, Sel};
use crate::ops;
use crate::theme::{self, color, size};
use crate::widgets::{draw_icon, id, idx, ColorRow, Ctx, Icon, Num, R};

/// Frame sizes offered (Figma's presets, for games).
pub const PRESETS: [(&str, f32, f32); 8] = [
    ("HD 1280×720", 1280.0, 720.0),
    ("Full HD 1920×1080", 1920.0, 1080.0),
    ("QHD 2560×1440", 2560.0, 1440.0),
    ("4:3 1024×768", 1024.0, 768.0),
    ("Steam Deck 1280×800", 1280.0, 800.0),
    ("Phone 390×844", 390.0, 844.0),
    ("Phone landscape 844×390", 844.0, 390.0),
    ("Square 1080×1080", 1080.0, 1080.0),
];

/// The right panel.
pub fn right(m: &mut Model, cx: &mut Ctx<'_>, r: R) {
    cx.canvas.fill_rect(r.x, r.y, r.w, r.h, theme::panel());
    cx.canvas.fill_rect(r.x, r.y, 1.0, r.h, color::border());
    let old = cx.canvas.set_clip(Some((r.x + 1.0, r.y, r.w - 1.0, r.h)));
    // Top bar: play, and the zoom.
    let play = R::new(r.x + size::PAD, r.y + 10.0, 96.0, 28.0);
    if cx.button(play, "", true) {
        App::act_later(m, Action::PlayGame);
    }
    draw_icon(
        cx.canvas,
        Icon::Play,
        (play.x + 16.0, play.y + 14.0),
        color::on_accent(),
    );
    cx.text(
        play.x + 28.0,
        play.y + 14.0,
        size::TEXT,
        "Play game",
        color::on_accent(),
    );
    let zoom = format!("{}%", (m.cam().zoom * 100.0).round());
    let zr = R::new(r.right() - size::PAD - 70.0, r.y + 10.0, 70.0, 28.0);
    if cx.dropdown(zr, &zoom) {
        let items = vec![
            Item::cmd("Zoom in", "Ctrl+=", Action::ZoomBy(1)),
            Item::cmd("Zoom out", "Ctrl+-", Action::ZoomBy(-1)),
            Item::Sep,
            Item::cmd("Zoom to fit", "Shift+1", Action::ZoomFit),
            Item::cmd("Zoom to selection", "Shift+2", Action::ZoomSelection),
            Item::cmd("Zoom to 100%", "Shift+0", Action::Zoom100),
        ];
        App::open_menu(m, (zr.right() - 200.0, zr.bottom() + 4.0), items);
    }
    // Tabs.
    let ty = r.y + 48.0;
    let mut tx = r.x + 8.0;
    for (label, tab) in [("Design", RightTab::Design), ("Game", RightTab::Game)] {
        let w = cx.measure(size::TEXT, label) + 16.0;
        let b = R::new(tx, ty, w, 26.0);
        let on = m.right_tab == tab;
        if on {
            cx.canvas
                .fill_rounded(b.x, b.y, b.w, b.h, 5.0, color::raised());
            cx.title(b.x + 8.0, b.y + 13.0, size::TEXT, label, color::text());
        } else {
            cx.text(b.x + 8.0, b.y + 13.0, size::TEXT, label, color::text_dim());
        }
        if cx.clicked(b) {
            m.right_tab = tab;
        }
        tx += w + 4.0;
    }
    cx.divider(r.x, ty + 34.0, r.w);
    let body = R::new(r.x + 1.0, ty + 35.0, r.w - 1.0, r.bottom() - ty - 35.0);
    if cx.hover(body) && cx.input.scroll.1 != 0.0 && !cx.input.mods.ctrl {
        m.design_scroll -= cx.input.scroll.1;
    }
    let clip = cx.canvas.set_clip(Some((body.x, body.y, body.w, body.h)));
    let mut f = Form {
        x: body.x + size::PAD,
        w: body.w - size::PAD * 2.0,
        y: body.y + 6.0 - m.design_scroll,
    };
    let laid = m.laid();
    match m.right_tab {
        RightTab::Design => design(m, cx, &mut f, &laid),
        RightTab::Game => game(m, cx, &mut f),
    }
    let total = f.y + m.design_scroll - body.y;
    m.design_scroll = m.design_scroll.clamp(0.0, (total - body.h + 40.0).max(0.0));
    cx.canvas.restore_clip(clip);
    cx.canvas.restore_clip(old);
}

/// Where the next control goes.
struct Form {
    x: f32,
    w: f32,
    y: f32,
}

impl Form {
    fn row(&mut self, h: f32) -> R {
        let r = R::new(self.x, self.y, self.w, h);
        self.y += h + 8.0;
        r
    }

    /// Two halves of a row.
    fn halves(&mut self) -> (R, R) {
        let r = self.row(size::FIELD_H);
        let w = (r.w - 8.0) / 2.0;
        (R::new(r.x, r.y, w, r.h), R::new(r.x + w + 8.0, r.y, w, r.h))
    }

    /// A section title (with a `+` or `−`); true when that's clicked.
    fn section(&mut self, cx: &mut Ctx<'_>, title: &str, button: Option<Icon>) -> bool {
        cx.divider(self.x - size::PAD, self.y, self.w + size::PAD * 2.0);
        self.y += 6.0;
        cx.title(self.x, self.y + 14.0, size::SMALL, title, color::text());
        let mut out = false;
        if let Some(icon) = button {
            let b = R::new(self.x + self.w - 24.0, self.y + 2.0, 24.0, 24.0);
            out = cx.icon_button(b, icon, false);
        }
        self.y += 32.0;
        out
    }

    /// A small grey caption.
    fn caption(&mut self, cx: &mut Ctx<'_>, text: &str) {
        for line in text.lines() {
            cx.text(self.x, self.y + 7.0, size::SMALL, line, color::text_dim());
            self.y += 16.0;
        }
        self.y += 4.0;
    }

    /// A label on the left of a row; returns the row's right part.
    fn labelled(&mut self, cx: &mut Ctx<'_>, label: &str) -> R {
        let r = self.row(size::FIELD_H);
        cx.text(r.x, r.y + r.h / 2.0, size::SMALL, label, color::text_dim());
        R::new(r.x + 84.0, r.y, r.w - 84.0, r.h)
    }
}

impl App {
    /// Runs `a` from inside a panel (after this frame's drawing).
    pub fn act_later(m: &mut Model, a: Action) {
        m.pending.push(a);
    }
}

/// A node's box relative to its parent's top-left (UI units).
fn rel(m: &Model, laid: &[Laid], s: &Sel) -> Option<[f32; 4]> {
    let l = laid.iter().find(|l| l.doc == s.doc)?;
    let r = l.rect(&s.path)?;
    let parent = s.parent().unwrap_or_else(|| Sel::frame(s.doc));
    let loose = m.entry(s.doc).is_some_and(|e| e.scratch) && parent.path.is_empty();
    let p = if loose {
        [0.0; 4]
    } else {
        l.rect(&parent.path)?
    };
    Some([r[0] - p[0], r[1] - p[1], r[2], r[3]])
}

/// A number field's edit applied as a value.
fn set_num(n: Option<Num>) -> Option<Option<f32>> {
    match n {
        Some(Num::Set(v)) => Some(Some(v)),
        Some(Num::Clear) => Some(None),
        None => None,
    }
}

/// The sizes the font size list offers (Figma's).
pub const FONT_SIZES: [u32; 17] = [
    8, 10, 11, 12, 14, 16, 18, 20, 24, 28, 32, 36, 40, 48, 64, 72, 96,
];

/// The selected text's font size: a number to type or scrub (the theme's
/// size, when the text has none of its own), and beside it a list of
/// common sizes with the theme's at the top.
fn font_size_field(m: &mut Model, cx: &mut Ctx<'_>, r: R, own: Option<f32>, theme: f32) {
    let num_r = R::new(r.x, r.y, r.w - 32.0, r.h);
    let list = R::new(r.right() - 28.0, r.y, 28.0, r.h);
    let shown = Some(own.unwrap_or(theme));
    if let Some(v) = set_num(cx.num_field(id("tsize"), num_r, "Aa", shown, 0.25)) {
        // Typing nothing goes back to the theme's size.
        m.edit_nodes("tsize", |n| n.size = v.map(|v| v.clamp(1.0, 1000.0)));
    }
    if own.is_none() && cx.hover(num_r) {
        m.tip = Some("The theme's size: type one of its own".to_string());
    }
    if cx.dropdown(list, "") {
        let theme_label = format!("Theme size ({})", num(theme));
        let pick = |value: String| Action::Choose("font-size".into(), value);
        let mut items = vec![
            Item::cmd(&theme_label, "", pick(String::new())).ticked(own.is_none()),
            Item::Sep,
        ];
        items.extend(FONT_SIZES.iter().map(|&size| {
            Item::cmd(&size.to_string(), "", pick(size.to_string()))
                .ticked(own == Some(size as f32))
        }));
        App::open_menu(m, (list.right() - 180.0, list.bottom() + 2.0), items);
    }
}

/// The Design tab.
#[allow(clippy::too_many_lines)]
fn design(m: &mut Model, cx: &mut Ctx<'_>, f: &mut Form, laid: &[Laid]) {
    let Some(first) = m.sel.first().cloned() else {
        page_info(m, cx, f);
        return;
    };
    if first.is_frame() {
        frame_design(m, cx, f, first.doc);
        return;
    }
    let Some(node) = m.node(&first).cloned() else {
        return;
    };
    let count = m.selected_nodes().len();
    // Header.
    let hr = f.row(24.0);
    let ic = crate::panels::icon_for(&node);
    let tint = if node.kind == NodeKind::Instance {
        theme::component()
    } else {
        color::text()
    };
    draw_icon(cx.canvas, ic, (hr.x + 8.0, hr.y + 12.0), tint);
    let kind = if count > 1 {
        format!("{count} layers")
    } else {
        ops::layer_name(&node)
    };
    cx.title(hr.x + 22.0, hr.y + 12.0, size::TEXT, &kind, tint);
    let kl = if node.kind == NodeKind::Rect {
        "Rectangle"
    } else {
        node.kind.label()
    };
    let kw = cx.measure(size::SMALL, kl);
    cx.text(
        hr.right() - kw,
        hr.y + 12.0,
        size::SMALL,
        kl,
        color::text_faint(),
    );

    // Alignment row (Figma's six buttons, plus distribute).
    let ar = f.row(26.0);
    let labels = ["⇤", "↔", "⇥", "⤒", "↕", "⤓"];
    let tips = [
        "Align left  Alt+A",
        "Align centre  Alt+H",
        "Align right  Alt+D",
        "Align top  Alt+W",
        "Align middle  Alt+V",
        "Align bottom  Alt+S",
    ];
    let bw = ar.w / 6.0;
    for (i, l) in labels.iter().enumerate() {
        let b = R::new(ar.x + bw * i as f32, ar.y, bw - 2.0, ar.h);
        if cx.hover(b) {
            cx.canvas
                .fill_rounded(b.x, b.y, b.w, b.h, 4.0, color::hover());
            m.tip = Some(tips[i].to_string());
        }
        align_glyph(cx, b, i);
        let _ = l;
        if cx.clicked(b) {
            m.align(i);
        }
    }

    let free = m.selected_nodes().iter().all(|s| m.is_free(s));
    let r0 = rel(m, laid, &first).unwrap_or_default();
    // Position.
    f.section(cx, "Position", None);
    if free {
        let (h, v) = ops::axis_modes(&node.anchor);
        let (a, b) = f.halves();
        let hl = ["Left", "Center", "Right"][h as usize];
        let vl = ["Top", "Center", "Bottom"][v as usize];
        if cx.dropdown(a, &format!("↔ {hl}")) {
            let items = ["Left", "Center", "Right"]
                .iter()
                .enumerate()
                .map(|(i, l)| {
                    Item::cmd(l, "", Action::Choose("anchor-h".into(), i.to_string()))
                        .ticked(i == h as usize)
                })
                .collect();
            App::open_menu(m, (a.x, a.bottom() + 2.0), items);
        }
        if cx.dropdown(b, &format!("↕ {vl}")) {
            let items = ["Top", "Center", "Bottom"]
                .iter()
                .enumerate()
                .map(|(i, l)| {
                    Item::cmd(l, "", Action::Choose("anchor-v".into(), i.to_string()))
                        .ticked(i == v as usize)
                })
                .collect();
            App::open_menu(m, (b.x, b.bottom() + 2.0), items);
        }
        let (a, b) = f.halves();
        let nx = cx.num_field(id("x"), a, "X", Some(r0[0].round()), 1.0);
        let ny = cx.num_field(id("y"), b, "Y", Some(r0[1].round()), 1.0);
        if let Some(Num::Set(v)) = nx {
            m.checkpoint("x");
            for s in m.selected_nodes() {
                if let Some(r) = rel(m, laid, &s) {
                    m.shift(laid, &s, v - r[0], 0.0);
                }
            }
        }
        if let Some(Num::Set(v)) = ny {
            m.checkpoint("y");
            for s in m.selected_nodes() {
                if let Some(r) = rel(m, laid, &s) {
                    m.shift(laid, &s, 0.0, v - r[1]);
                }
            }
        }
        f.caption(
            cx,
            "Constraints: which edge it keeps its distance\nto when the screen's size changes.",
        );
    } else {
        f.caption(
            cx,
            "Placed by its parent's auto layout.\nDrag it to reorder.",
        );
    }

    // Layout.
    f.section(cx, "Layout", None);
    if ops::resizable(node.kind) {
        let (a, b) = f.halves();
        let w = set_num(cx.num_field(id("w"), a, "W", node.width, 1.0));
        let h = set_num(cx.num_field(id("h"), b, "H", node.height, 1.0));
        if let Some(v) = w {
            m.edit_nodes("w", |n| n.width = v.map(|v| v.max(0.0).round()));
        }
        if let Some(v) = h {
            m.edit_nodes("h", |n| n.height = v.map(|v| v.max(0.0).round()));
        }
        if node.width.is_none() || node.height.is_none() {
            f.caption(cx, "Empty = hug: sized to what's inside.");
        }
    } else {
        f.caption(
            cx,
            &format!(
                "{} × {}: sized to its text.",
                num(r0[2].round()),
                num(r0[3].round())
            ),
        );
    }

    // Auto layout.
    if node.kind.is_layout() {
        let sel = matches!(
            node.kind,
            NodeKind::Column | NodeKind::Row | NodeKind::Stack
        );
        if f.section(
            cx,
            "Auto layout",
            Some(if sel { Icon::Minus } else { Icon::Plus }),
        ) {
            if let Some(s) = m.single().cloned() {
                m.set_layout(
                    &s,
                    if sel {
                        NodeKind::Frame
                    } else {
                        NodeKind::Column
                    },
                );
            }
        }
        let r = f.row(size::FIELD_H);
        let opts = ["Free", "↓ Column", "→ Row", "Stack"];
        let cur = match node.kind {
            NodeKind::Column => 1,
            NodeKind::Row => 2,
            NodeKind::Stack => 3,
            _ => 0,
        };
        if let Some(i) = cx.segmented(r, &opts, Some(cur)) {
            let k = [
                NodeKind::Frame,
                NodeKind::Column,
                NodeKind::Row,
                NodeKind::Stack,
            ][i];
            for s in m.selected_nodes() {
                if m.node(&s).is_some_and(|n| n.kind.is_layout()) {
                    m.set_layout(&s, k);
                }
            }
        }
        if sel {
            let (a, b) = f.halves();
            let g = cx.num_field(id("gap"), a, "Gap", Some(node.gap), 1.0);
            let p = cx.num_field(id("pad"), b, "Pad", Some(node.padding), 1.0);
            if let Some(Num::Set(v)) = g {
                m.edit_nodes("gap", |n| n.gap = v.max(0.0));
            }
            if let Some(Num::Set(v)) = p {
                m.edit_nodes("pad", |n| n.padding = v.max(0.0));
            }
            if node.kind == NodeKind::Column {
                let (a, _) = f.halves();
                let c = cx.num_field(
                    id("cols"),
                    a,
                    "Cols",
                    Some(node.columns.max(1) as f32),
                    0.05,
                );
                if let Some(Num::Set(v)) = c {
                    m.edit_nodes("cols", |n| n.columns = if v <= 1.0 { 0 } else { v as u32 });
                }
            }
        } else {
            f.caption(
                cx,
                "Children sit where you put them.\nShift+A arranges them in a column.",
            );
        }
        let pr = f.row(22.0);
        if cx.checkbox(pr, node.panel, "Theme panel behind it") {
            m.edit_nodes("", |n| n.panel = !node.panel);
        }
        if node.panel && sel {
            let tr = f.labelled(cx, "Panel title");
            if let Some(t) = cx.text_field(id("ptitle"), tr, &node.title, "None") {
                m.edit_nodes("", |n| n.title.clone_from(&t));
            }
        }
    }

    // Instance.
    if node.kind == NodeKind::Instance {
        instance_section(m, cx, f, &first, &node);
    }

    // Text.
    if crate::model::has_text(node.kind) {
        f.section(cx, "Text", None);
        let tr = f.row(size::FIELD_H);
        if let Some(t) = cx.text_area(id("text"), tr, &node.text, "Text") {
            m.edit_nodes("", |n| n.text.clone_from(&t));
        }
        let theme_size = doc_theme(m, &first).text_size;
        let sr = f.labelled(cx, "Font size");
        font_size_field(m, cx, sr, node.size, theme_size);
        if node.kind == NodeKind::Label {
            let cur = match node.align.as_str() {
                "center" => 1,
                "right" => 2,
                _ => 0,
            };
            let ar = f.labelled(cx, "Align");
            if let Some(i) = cx.segmented(ar, &["Left", "Mid", "Right"], Some(cur)) {
                m.edit_nodes("", |n| n.align = ["left", "center", "right"][i].to_string());
            }
        }
        let fr = f.labelled(cx, "Font file");
        if let Some(t) = cx.text_field(id("font"), fr, &node.font, "Theme font") {
            m.edit_nodes("", |n| n.font = t.trim().to_string());
        }
        if node.kind == NodeKind::Label {
            let c = node.color.unwrap_or_else(|| doc_theme(m, &first).text);
            color_field(m, cx, f, "Colour", "text", c, node.color.is_some());
        }
    }

    // Image.
    if node.kind == NodeKind::Image {
        f.section(cx, "Image", None);
        let fr = f.labelled(cx, "File");
        if let Some(t) = cx.text_field(id("img"), fr, &node.text, "images/picture.png") {
            m.edit_nodes("", |n| n.text = t.trim().replace('\\', "/"));
        }
        let fit = if node.fit.is_empty() {
            "stretch"
        } else {
            node.fit.as_str()
        };
        let dr = f.labelled(cx, "Fit");
        if cx.dropdown(dr, fit) {
            let items = ["stretch", "contain", "cover", "slice", "tile"]
                .iter()
                .map(|o| {
                    Item::cmd(o, "", Action::Choose("fit".into(), (*o).to_string()))
                        .ticked(*o == fit)
                })
                .collect();
            App::open_menu(m, (dr.x, dr.bottom() + 2.0), items);
        }
        if node.fit == "slice" {
            let (a, _) = f.halves();
            if let Some(Num::Set(v)) = cx.num_field(id("slice"), a, "Edge", Some(node.slice), 1.0) {
                m.edit_nodes("slice", |n| n.slice = v.max(0.0));
            }
        }
        let c = node.color.unwrap_or([1.0; 4]);
        color_field(m, cx, f, "Tint", "text", c, node.color.is_some());
    }
    if node.kind == NodeKind::Progress {
        f.section(cx, "Bar", None);
        let c = node.color.unwrap_or_else(|| doc_theme(m, &first).accent);
        color_field(m, cx, f, "Fill", "text", c, node.color.is_some());
    }

    // Appearance.
    let style = node.style.clone().unwrap_or_default();
    f.section(cx, "Appearance", None);
    let (a, b) = f.halves();
    let op = cx.num_field(
        id("opacity"),
        a,
        "%",
        Some((style.opacity * 100.0).round()),
        1.0,
    );
    let rad = cx.num_field(id("radius"), b, "R", Some(style.radius), 0.5);
    if let Some(Num::Set(v)) = op {
        edit_style(m, "opacity", |s| s.opacity = (v / 100.0).clamp(0.0, 1.0));
    }
    if let Some(Num::Set(v)) = rad {
        edit_style(m, "radius", |s| {
            s.radius = v.max(0.0);
            s.radii = None;
        });
    }

    // Fill.
    let has_fill = style.fill.is_some() || style.gradient.is_some();
    if f.section(
        cx,
        "Fill",
        Some(if has_fill { Icon::Minus } else { Icon::Plus }),
    ) {
        if has_fill {
            edit_style(m, "", |s| {
                s.fill = None;
                s.gradient = None;
            });
        } else {
            edit_style(m, "", |s| s.fill = Some([0.851, 0.851, 0.851, 1.0]));
        }
    }
    if let Some(g) = &style.gradient {
        let r = f.row(size::FIELD_H);
        cx.text(
            r.x,
            r.y + r.h / 2.0,
            size::TEXT,
            &format!("{} gradient, {} stops", g.kind, g.stops.len()),
            color::text(),
        );
    } else if let Some(c) = style.fill {
        let r = f.row(size::FIELD_H);
        color_row(m, cx, r, "fill", c);
    }

    // Stroke.
    let has_stroke = style.border > 0.0;
    if f.section(
        cx,
        "Stroke",
        Some(if has_stroke { Icon::Minus } else { Icon::Plus }),
    ) {
        if has_stroke {
            edit_style(m, "", |s| s.border = 0.0);
        } else {
            edit_style(m, "", |s| {
                s.border = 1.0;
                s.border_color.get_or_insert([0.0, 0.0, 0.0, 1.0]);
            });
        }
    }
    if has_stroke {
        let r = f.row(size::FIELD_H);
        let c = style
            .border_color
            .unwrap_or_else(|| doc_theme(m, &first).border);
        let cr = R::new(r.x, r.y, r.w - 78.0, r.h);
        color_row(m, cx, cr, "border", c);
        let wr = R::new(r.right() - 70.0, r.y, 70.0, r.h);
        if let Some(Num::Set(v)) = cx.num_field(id("bw"), wr, "W", Some(style.border), 0.25) {
            edit_style(m, "bw", |s| s.border = v.max(0.0));
        }
    }

    // Effects.
    let has_shadow = style.shadow.is_some();
    if f.section(
        cx,
        "Effects",
        Some(if has_shadow { Icon::Minus } else { Icon::Plus }),
    ) {
        if has_shadow {
            edit_style(m, "", |s| s.shadow = None);
        } else {
            edit_style(m, "", |s| {
                s.shadow = Some(UiShadow {
                    x: 0.0,
                    y: 4.0,
                    blur: 4.0,
                    spread: 0.0,
                    color: [0.0, 0.0, 0.0, 0.25],
                });
            });
        }
    }
    if let Some(sh) = &style.shadow {
        f.caption(cx, "Drop shadow");
        let (a, b) = f.halves();
        let x = cx.num_field(id("sx"), a, "X", Some(sh.x), 0.5);
        let y = cx.num_field(id("sy"), b, "Y", Some(sh.y), 0.5);
        let (a, b) = f.halves();
        let bl = cx.num_field(id("sblur"), a, "Blur", Some(sh.blur), 0.5);
        let sp = cx.num_field(id("sspread"), b, "Sprd", Some(sh.spread), 0.5);
        let r = f.row(size::FIELD_H);
        color_row(m, cx, r, "shadow", sh.color);
        let shadow = |m: &mut Model, key: &str, g: &dyn Fn(&mut UiShadow)| {
            edit_style(m, key, |s| {
                if let Some(sh) = s.shadow.as_mut() {
                    g(sh);
                }
            });
        };
        if let Some(Num::Set(v)) = x {
            shadow(m, "sx", &|s| s.x = v);
        }
        if let Some(Num::Set(v)) = y {
            shadow(m, "sy", &|s| s.y = v);
        }
        if let Some(Num::Set(v)) = bl {
            shadow(m, "sblur", &|s| s.blur = v.max(0.0));
        }
        if let Some(Num::Set(v)) = sp {
            shadow(m, "sspread", &|s| s.spread = v);
        }
    }
    let (a, _) = f.halves();
    if let Some(Num::Set(v)) = cx.num_field(id("blur"), a, "Blur", Some(style.blur), 0.5) {
        edit_style(m, "blur", |s| s.blur = v.max(0.0));
    }
}

/// Draws one of the align buttons' glyphs.
fn align_glyph(cx: &mut Ctx<'_>, b: R, i: usize) {
    let (cx0, cy0) = b.center();
    let c = color::text_dim();
    let horizontal = i < 3;
    let k = i % 3;
    if horizontal {
        let x = cx0 - 6.0 + 6.0 * k as f32;
        cx.canvas.fill_rect(x, cy0 - 7.0, 1.0, 14.0, c);
        let off = |w: f32| match k {
            0 => x + 1.0,
            1 => x - w / 2.0,
            _ => x - w,
        };
        cx.canvas.fill_rect(off(10.0), cy0 - 5.0, 10.0, 3.0, c);
        cx.canvas.fill_rect(off(6.0), cy0 + 1.0, 6.0, 3.0, c);
    } else {
        let y = cy0 - 6.0 + 6.0 * k as f32;
        cx.canvas.fill_rect(cx0 - 7.0, y, 14.0, 1.0, c);
        let off = |h: f32| match k {
            0 => y + 1.0,
            1 => y - h / 2.0,
            _ => y - h,
        };
        cx.canvas.fill_rect(cx0 - 5.0, off(10.0), 3.0, 10.0, c);
        cx.canvas.fill_rect(cx0 + 1.0, off(6.0), 3.0, 6.0, c);
    }
}

/// The theme colours of the document `s` is in.
fn doc_theme(m: &Model, s: &Sel) -> uidoc::ThemeColors {
    m.entry(s.doc).map_or_else(
        || uidoc::UiThemeOverrides::default().resolve(),
        |e| e.doc.theme.resolve(),
    )
}

/// Changes the selected nodes' styles (making one when they have none).
fn edit_style(m: &mut Model, key: &str, mut f: impl FnMut(&mut UiStyle)) {
    m.edit_nodes(key, |n| {
        let s = n.style.get_or_insert_with(UiStyle::default);
        f(s);
        if *s == UiStyle::default() {
            n.style = None;
        }
    });
}

/// A colour row that opens the picker for `key`.
fn color_row(m: &mut Model, cx: &mut Ctx<'_>, r: R, key: &str, c: [f32; 4]) {
    match cx.color_row(idx("color", key.len()) ^ id(key), r, c) {
        ColorRow::Open => {
            m.popup = Some(Popup::color(
                (r.x - crate::widgets::PICKER.0 - 16.0, r.y - 40.0),
                key,
                c,
            ));
        }
        ColorRow::Set(c) => set_color(m, key, c),
        ColorRow::None => {}
    }
}

/// A labelled colour row with a reset when `set`.
#[allow(clippy::too_many_arguments)]
fn color_field(
    m: &mut Model,
    cx: &mut Ctx<'_>,
    f: &mut Form,
    label: &str,
    key: &str,
    c: [f32; 4],
    set: bool,
) {
    let r = f.labelled(cx, label);
    let cr = if set {
        R::new(r.x, r.y, r.w - 28.0, r.h)
    } else {
        r
    };
    color_row(m, cx, cr, key, c);
    if set {
        let b = R::new(r.right() - 24.0, r.y + 1.0, 24.0, 24.0);
        if cx.icon_button(b, Icon::Minus, false) {
            m.edit_nodes("", |n| n.color = None);
        }
    }
}

/// Applies a colour picked for `key`.
pub fn set_color(m: &mut Model, key: &str, c: [f32; 4]) {
    let undo_key = format!("color:{key}");
    match key {
        "fill" => edit_style(m, &undo_key, |s| s.fill = Some(c)),
        "border" => edit_style(m, &undo_key, |s| s.border_color = Some(c)),
        "shadow" => edit_style(m, &undo_key, |s| {
            if let Some(sh) = s.shadow.as_mut() {
                sh.color = c;
            }
        }),
        "text" => m.edit_nodes(&undo_key, |n| n.color = Some(c)),
        k if k.starts_with("theme:") => {
            let slot = &k[6..];
            m.edit_docs(&undo_key, |d| {
                if let Some(v) = d.theme.slot_mut(slot) {
                    *v = Some(c);
                }
            });
        }
        k if k.starts_with("override:") => {
            let name = k[9..].to_string();
            m.edit_nodes(&undo_key, |n| {
                n.overrides.entry(name.clone()).or_default().color = Some(c);
            });
        }
        _ => {}
    }
}

/// Applies a dropdown's choice.
pub fn choose(m: &mut Model, key: &str, value: &str) {
    let laid = m.laid();
    match key {
        "anchor-h" | "anchor-v" => {
            let k: u8 = value.parse().unwrap_or(0);
            m.checkpoint("");
            for s in m.selected_nodes() {
                let Some(r) = rel(m, &laid, &s) else { continue };
                let parent = s.parent().unwrap_or_else(|| Sel::frame(s.doc));
                let room = laid
                    .iter()
                    .find(|l| l.doc == s.doc)
                    .and_then(|l| l.rect(&parent.path))
                    .map_or((0.0, 0.0), |p| (p[2], p[3]));
                if let Some(n) = m.node_mut(&s) {
                    let (mut h, mut v) = ops::axis_modes(&n.anchor);
                    if key == "anchor-h" {
                        h = k;
                    } else {
                        v = k;
                    }
                    n.anchor = ops::anchor_of(h, v).to_string();
                    ops::place(n, (r[0], r[1]), (r[2], r[3]), room, (false, false));
                }
            }
        }
        "font-size" => {
            let size = value.parse::<f32>().ok().filter(|v| v.is_finite());
            m.edit_nodes("", |n| n.size = size.map(|v| v.clamp(1.0, 1000.0)));
        }
        "fit" => {
            let v = if value == "stretch" {
                String::new()
            } else {
                value.to_string()
            };
            m.edit_nodes("", |n| n.fit.clone_from(&v));
        }
        "preset" => {
            if let Some((_, w, h)) = PRESETS.iter().find(|p| p.0 == value) {
                m.edit_docs("", |d| d.design_size = (*w, *h));
            }
        }
        "placement" => {
            m.edit_docs("", |d| {
                if value == "screen" {
                    d.placement = None;
                } else {
                    let p = d.placement.get_or_insert_with(UiPlacement::default);
                    p.mode = value.to_string();
                }
            });
        }
        "show-anim" | "hide-anim" => {
            let v = value.to_string();
            m.edit_docs("", |d| {
                if key == "show-anim" {
                    d.show_animation.clone_from(&v);
                } else {
                    d.hide_animation.clone_from(&v);
                }
            });
        }
        _ => {}
    }
}

/// Nothing selected: the page and how to start.
fn page_info(m: &mut Model, cx: &mut Ctx<'_>, f: &mut Form) {
    let page = m.ws.pages[m.page].name.clone();
    let hr = f.row(24.0);
    cx.title(hr.x, hr.y + 12.0, size::TEXT, &page, color::text());
    let dir = m.ws.pages[m.page]
        .dir
        .strip_prefix(&m.ws.root)
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    f.caption(cx, &format!("Folder: {dir}/"));
    f.section(cx, "Get started", None);
    f.caption(
        cx,
        "F  draw a frame: a new screen\nR O L  rectangle, ellipse, line\nP  pen     T  text     B  button\nShift+A  auto layout\nCtrl+Alt+K  make a component\nSpace+drag or middle-drag  pan\nCtrl+wheel or pinch  zoom",
    );
    f.section(cx, "Saving", None);
    f.caption(
        cx,
        "Every frame is a screen file the game\nreads (ui/<name>.ui.json). Changes save\nby themselves; Oberon and a running game\npick them up within a second.",
    );
    let r = f.row(28.0);
    if cx.button(r, "New screen", false) {
        App::act_later(m, Action::NewScreen);
    }
}

/// A frame (screen) selected.
fn frame_design(m: &mut Model, cx: &mut Ctx<'_>, f: &mut Form, doc: usize) {
    let Some(e) = m.entry(doc).cloned() else {
        return;
    };
    let hr = f.row(24.0);
    draw_icon(
        cx.canvas,
        Icon::Frame,
        (hr.x + 8.0, hr.y + 12.0),
        color::text(),
    );
    cx.title(
        hr.x + 22.0,
        hr.y + 12.0,
        size::TEXT,
        &e.title(),
        color::text(),
    );
    let size_now = e.doc.design_size;
    let preset = PRESETS
        .iter()
        .find(|p| (p.1, p.2) == size_now)
        .map_or("Custom size", |p| p.0);
    let dr = f.row(size::FIELD_H);
    if cx.dropdown(dr, preset) {
        let items = PRESETS
            .iter()
            .map(|p| {
                Item::cmd(p.0, "", Action::Choose("preset".into(), p.0.into()))
                    .ticked(p.0 == preset)
            })
            .collect();
        App::open_menu(m, (dr.x, dr.bottom() + 2.0), items);
    }
    let (x, y) = e.pos();
    let (a, b) = f.halves();
    let nx = cx.num_field(id("fx"), a, "X", Some(x), 1.0);
    let ny = cx.num_field(id("fy"), b, "Y", Some(y), 1.0);
    let (a, b) = f.halves();
    let nw = cx.num_field(id("fw"), a, "W", Some(size_now.0), 1.0);
    let nh = cx.num_field(id("fh"), b, "H", Some(size_now.1), 1.0);
    if let Some(Num::Set(v)) = nx {
        m.checkpoint("fx");
        if let Some(e) = m.entry_mut(doc) {
            e.set_pos((v.round(), y));
        }
    }
    if let Some(Num::Set(v)) = ny {
        m.checkpoint("fy");
        if let Some(e) = m.entry_mut(doc) {
            e.set_pos((x, v.round()));
        }
    }
    if let Some(Num::Set(v)) = nw {
        m.edit_docs("fw", |d| d.design_size.0 = v.round().max(1.0));
    }
    if let Some(Num::Set(v)) = nh {
        m.edit_docs("fh", |d| d.design_size.1 = v.round().max(1.0));
    }
    f.caption(
        cx,
        "The design size: the game scales the\nscreen to fit the window.",
    );

    // The widget theme (the game's colours for buttons, panels, text).
    f.section(cx, "Widget theme", None);
    let resolved = e.doc.theme.resolve();
    for slot in uidoc::THEME_SLOTS {
        let c = resolved.slot(slot).unwrap_or([1.0; 4]);
        let label = slot.replace('_', " ");
        let r = f.labelled(cx, &label);
        color_row(m, cx, r, &format!("theme:{slot}"), c);
    }
    let tr = f.labelled(cx, "Text size");
    let shown = Some(e.doc.theme.text_size.unwrap_or(resolved.text_size));
    let ts = set_num(cx.num_field(id("theme-size"), tr, "Aa", shown, 0.25));
    if let Some(v) = ts {
        m.edit_docs("theme-size", |d| d.theme.text_size = v.map(|v| v.max(1.0)));
    }
}

/// An instance: its component, overrides, detach.
fn instance_section(m: &mut Model, cx: &mut Ctx<'_>, f: &mut Form, s: &Sel, node: &UiNode) {
    f.section(cx, "Instance", None);
    let r = f.row(size::FIELD_H);
    draw_icon(
        cx.canvas,
        Icon::Component,
        (r.x + 7.0, r.y + r.h / 2.0),
        theme::component(),
    );
    cx.text(
        r.x + 20.0,
        r.y + r.h / 2.0,
        size::TEXT,
        &node.component,
        theme::component(),
    );
    let (a, b) = f.halves();
    if cx.button(a, "Detach", false) {
        App::act_later(m, Action::Detach);
    }
    if cx.button(b, "Reset", false) && !node.overrides.is_empty() {
        m.edit_nodes("", |n| n.overrides.clear());
    }
    // Text in the component, per instance.
    let Some(comp) = m
        .entry(s.doc)
        .and_then(|e| e.doc.component(&node.component))
        .cloned()
    else {
        f.caption(cx, "Its component is missing from this file.");
        return;
    };
    let mut texts: Vec<(String, String)> = Vec::new();
    let mut walk = |n: &UiNode, root: bool| {
        if matches!(
            n.kind,
            NodeKind::Label | NodeKind::Button | NodeKind::Toggle
        ) && (root || !n.name.is_empty())
        {
            texts.push((
                if root { String::new() } else { n.name.clone() },
                n.text.clone(),
            ));
        }
    };
    walk(&comp.node, true);
    comp.node.walk(&mut |n| {
        if !std::ptr::eq(n, &raw const comp.node) {
            walk(n, false);
        }
    });
    if texts.is_empty() {
        return;
    }
    f.caption(cx, "Text in this copy:");
    for (k, (name, base)) in texts.iter().enumerate() {
        let shown = node
            .overrides
            .get(name)
            .and_then(|o| o.text.clone())
            .unwrap_or_else(|| base.clone());
        let label = if name.is_empty() {
            "Text"
        } else {
            name.as_str()
        };
        let r = f.labelled(cx, label);
        if let Some(t) = cx.text_field(idx("override", k), r, &shown, base) {
            let name = name.clone();
            let base = base.clone();
            m.edit_nodes("", |n| {
                let o = n
                    .overrides
                    .entry(name.clone())
                    .or_insert_with(UiOverride::default);
                o.text = (t != base).then(|| t.clone());
                if o.is_empty() {
                    n.overrides.remove(&name);
                }
            });
        }
    }
}

/// The Game tab: names scripts use, values, where it's shown, code.
#[allow(clippy::too_many_lines)]
fn game(m: &mut Model, cx: &mut Ctx<'_>, f: &mut Form) {
    let Some(first) = m.sel.first().cloned() else {
        f.caption(
            cx,
            "Select a frame or layer to see how\nthe game and its scripts use it.",
        );
        return;
    };
    let Some(e) = m.entry(first.doc).cloned() else {
        return;
    };
    if e.scratch {
        f.caption(cx, "Loose layers aren't in a screen yet:\ndrag them into a frame for the game\nto show them.");
        return;
    }
    let screen = e.name();
    // The widget.
    if let Some(node) = m.node(&first).cloned() {
        f.section(cx, "Widget", None);
        let nr = f.labelled(cx, "Name");
        if let Some(t) = cx.text_field(id("wname"), nr, &node.name, "Unnamed") {
            let t = t.trim().to_string();
            m.edit_nodes("", |n| n.name.clone_from(&t));
        }
        let interactive = matches!(
            node.kind,
            NodeKind::Button | NodeKind::Toggle | NodeKind::Slider | NodeKind::Custom
        );
        if node.name.is_empty() && (interactive || node.kind.has_value()) {
            f.caption(cx, "Name it so scripts can reach it.");
        } else if !node.name.is_empty() {
            let dup = e.doc.names().get(&node.name).copied().unwrap_or(0) > 1;
            if dup {
                f.caption(cx, "Another layer has this name.");
            }
        }
        let (a, b) = f.halves();
        if cx.checkbox(a, node.visible, "Shown") {
            m.edit_nodes("", |n| n.visible = !node.visible);
        }
        if cx.checkbox(b, node.enabled, "Enabled") {
            m.edit_nodes("", |n| n.enabled = !node.enabled);
        }
        match node.kind {
            NodeKind::Slider | NodeKind::Progress => {
                let (a, b) = f.halves();
                let v = cx.num_field(id("val"), a, "Val", Some(node.value), 0.01);
                let mx = cx.num_field(id("max"), b, "Max", Some(node.max), 0.01);
                if let Some(Num::Set(v)) = v {
                    m.edit_nodes("val", |n| n.value = v);
                }
                if let Some(Num::Set(v)) = mx {
                    m.edit_nodes("max", |n| n.max = v);
                }
                if node.kind == NodeKind::Slider {
                    let (a, b) = f.halves();
                    let mn = cx.num_field(id("min"), a, "Min", Some(node.min), 0.01);
                    let st = cx.num_field(id("step"), b, "Step", Some(node.step), 0.01);
                    if let Some(Num::Set(v)) = mn {
                        m.edit_nodes("min", |n| n.min = v);
                    }
                    if let Some(Num::Set(v)) = st {
                        m.edit_nodes("step", |n| n.step = v.max(0.0));
                    }
                }
            }
            NodeKind::Toggle => {
                let r = f.row(22.0);
                if cx.checkbox(r, node.value != 0.0, "On at the start") {
                    m.edit_nodes("", |n| n.value = if node.value == 0.0 { 1.0 } else { 0.0 });
                }
            }
            _ => {}
        }
        let placed = e
            .doc
            .placement
            .as_ref()
            .is_some_and(|p| p.mode == "world" || p.mode == "follow");
        if placed && node.kind.has_value() {
            let br = f.labelled(cx, "Shows attribute");
            if let Some(t) = cx.text_field(id("bind"), br, &node.bind, "health, name…") {
                let t = t.trim().to_string();
                m.edit_nodes("", |n| n.bind.clone_from(&t));
            }
            f.caption(
                cx,
                "Each entity's copy shows that entity's\nattribute (\"name\": its name).",
            );
        }
        if !node.name.is_empty() {
            code_block(m, cx, f, &widget_code(&screen, &node, &e.doc));
        }
    }

    // The screen.
    f.section(cx, &format!("Screen \u{201c}{screen}\u{201d}"), None);
    let r = f.row(size::FIELD_H);
    if let Some(i) = cx.segmented(
        r,
        &["Screen (shown by scripts)", "HUD (always)"],
        Some(usize::from(e.doc.hud)),
    ) {
        let hud = i == 1;
        m.edit_docs("", |d| d.hud = hud);
    }
    if !e.doc.hud {
        let r = f.row(22.0);
        if cx.checkbox(r, e.doc.modal, "Modal: blocks clicks below it") {
            let v = !e.doc.modal;
            m.edit_docs("", |d| d.modal = v);
        }
        let r = f.row(22.0);
        if cx.checkbox(r, e.doc.pause, "Pauses the game while shown") {
            let v = !e.doc.pause;
            m.edit_docs("", |d| d.pause = v);
        }
        let r = f.row(22.0);
        if cx.checkbox(r, e.doc.escape, "Escape / Back closes it") {
            let v = !e.doc.escape;
            m.edit_docs("", |d| d.escape = v);
        }
    }
    let anims: Vec<String> = e.doc.animations.iter().map(|a| a.name.clone()).collect();
    for (key, label, cur) in [
        ("show-anim", "Show anim", e.doc.show_animation.clone()),
        ("hide-anim", "Hide anim", e.doc.hide_animation.clone()),
    ] {
        let r = f.labelled(cx, label);
        let shown = if cur.is_empty() {
            "None".to_string()
        } else {
            cur.clone()
        };
        if cx.dropdown(r, &shown) {
            let mut items = vec![
                Item::cmd("None", "", Action::Choose(key.into(), String::new()))
                    .ticked(cur.is_empty()),
            ];
            items.extend(anims.iter().map(|a| {
                Item::cmd(a, "", Action::Choose(key.into(), a.clone())).ticked(*a == cur)
            }));
            App::open_menu(m, (r.x, r.bottom() + 2.0), items);
        }
    }
    if !anims.is_empty() {
        f.caption(cx, &format!("Animations: {}", anims.join(", ")));
    }

    // Where it's shown.
    f.section(cx, "Shown on", None);
    let mode = e
        .doc
        .placement
        .as_ref()
        .map_or("screen", |p| {
            if p.mode.is_empty() {
                "screen"
            } else {
                p.mode.as_str()
            }
        })
        .to_string();
    let r = f.row(size::FIELD_H);
    let modes = ["screen", "world", "follow"];
    let cur = modes.iter().position(|x| *x == mode).unwrap_or(0);
    if let Some(i) = cx.segmented(
        r,
        &["The screen", "In the world", "Over entities"],
        Some(cur),
    ) {
        choose(m, "placement", modes[i]);
    }
    if let Some(p) = e.doc.placement.clone().filter(|_| mode != "screen") {
        let er = f.labelled(cx, "Entity");
        if let Some(t) = cx.text_field(id("pent"), er, &p.entity, "Name") {
            let t = t.trim().to_string();
            edit_placement(m, |p| p.entity.clone_from(&t));
        }
        let ar = f.labelled(cx, "Or with attribute");
        if let Some(t) = cx.text_field(id("pattr"), ar, &p.attribute, "e.g. enemy") {
            let t = t.trim().to_string();
            edit_placement(m, |p| p.attribute.clone_from(&t));
        }
        f.caption(cx, "Offset from the entity (metres)");
        let r = f.row(size::FIELD_H);
        let w3 = (r.w - 16.0) / 3.0;
        for (k, label) in ["X", "Y", "Z"].iter().enumerate() {
            let fr = R::new(r.x + (w3 + 8.0) * k as f32, r.y, w3, r.h);
            if let Some(Num::Set(v)) =
                cx.num_field(idx("poff", k), fr, label, Some(p.offset[k]), 0.01)
            {
                edit_placement(m, |p| p.offset[k] = v);
            }
        }
        let (a, b) = f.halves();
        if mode == "world" {
            let w = cx.num_field(id("pw"), a, "W m", Some(p.width), 0.01);
            let reach = cx.num_field(id("preach"), b, "Reach", Some(p.reach), 0.05);
            if let Some(Num::Set(v)) = w {
                edit_placement(m, |p| p.width = v.max(0.0));
            }
            if let Some(Num::Set(v)) = reach {
                edit_placement(m, |p| p.reach = v.max(0.0));
            }
            let r = f.row(22.0);
            if cx.checkbox(r, p.billboard, "Always faces the camera") {
                edit_placement(m, |p| p.billboard = !p.billboard);
            }
        } else {
            let sc = cx.num_field(id("pscale"), a, "Scale", Some(p.scale), 0.01);
            if let Some(Num::Set(v)) = sc {
                edit_placement(m, |p| p.scale = v.max(0.01));
            }
            let _ = b;
        }
        let (a, b) = f.halves();
        let px = cx.num_field(id("ppx"), a, "Px", Some(p.pivot.0), 0.01);
        let py = cx.num_field(id("ppy"), b, "Py", Some(p.pivot.1), 0.01);
        if let Some(Num::Set(v)) = px {
            edit_placement(m, |p| p.pivot.0 = v);
        }
        if let Some(Num::Set(v)) = py {
            edit_placement(m, |p| p.pivot.1 = v);
        }
        f.caption(
            cx,
            "Pivot: the point of the frame that sits\non the entity (0.5, 1 = bottom middle).",
        );
    }
    let code = if e.doc.hud {
        format!("hud = ctx.ui.screen(\"{screen}\")\nhud.visible = False  # hide it")
    } else if mode == "screen" {
        format!("ctx.ui.screens.show(\"{screen}\")\nctx.ui.screens.hide(\"{screen}\")")
    } else {
        format!("screen = ctx.ui.screen(\"{screen}\")\nfoe = screen.clicked_on(\"widget\")")
    };
    code_block(m, cx, f, &code);
    let r = f.row(28.0);
    if cx.button(r, "Open in Oberon to play it live", false) {
        App::act_later(m, Action::OpenInOberon);
    }
    f.caption(
        cx,
        "Press Play there: changes made here show\nin the running game within a second.",
    );
}

/// Changes the placement of the selection's documents.
fn edit_placement(m: &mut Model, mut f: impl FnMut(&mut UiPlacement)) {
    m.edit_docs("placement", |d| {
        if let Some(p) = d.placement.as_mut() {
            f(p);
        }
    });
}

/// The Python a script uses for a widget.
#[must_use]
pub fn widget_code(screen: &str, n: &UiNode, doc: &oberon::uidoc::UiDoc) -> String {
    let s = format!("screen = ctx.ui.screen(\"{screen}\")");
    // An instance's widgets are named `<instance>.<inner>`.
    let inner = (n.kind == NodeKind::Instance)
        .then(|| doc.component(&n.component))
        .flatten()
        .and_then(|c| {
            let mut found: Option<UiNode> = None;
            c.node.walk(&mut |k| {
                if found.is_none() && !k.name.is_empty() && k.kind.has_value() {
                    found = Some(k.clone());
                }
            });
            found
        });
    let (name, n) = match &inner {
        Some(k) => (format!("{}.{}", n.name, k.name), k),
        None => (n.name.clone(), n),
    };
    let placed = doc
        .placement
        .as_ref()
        .is_some_and(|p| p.mode == "world" || p.mode == "follow");
    match n.kind {
        NodeKind::Button if placed => {
            format!("{s}\nwho = screen.clicked_on(\"{name}\")\nif who:\n    ...")
        }
        NodeKind::Button => format!("{s}\nif screen.clicked(\"{name}\"):\n    ..."),
        NodeKind::Toggle | NodeKind::Slider => {
            format!("{s}\nif screen.changed(\"{name}\"):\n    value = screen.get(\"{name}\")")
        }
        NodeKind::Label => format!("{s}\nscreen.set(\"{name}\", \"New text\")"),
        NodeKind::Progress => format!("{s}\nscreen.set(\"{name}\", 0.5)"),
        NodeKind::Image => format!("{s}\nscreen.set(\"{name}\", \"images/other.png\")"),
        NodeKind::Custom => format!("{s}\n@screen.on_draw(\"{name}\")\ndef draw(canvas):\n    ..."),
        _ => format!("{s}\nscreen.set_visible(\"{name}\", False)"),
    }
}

/// Code with a Copy button.
fn code_block(m: &mut Model, cx: &mut Ctx<'_>, f: &mut Form, code: &str) {
    let lines = code.lines().count() as f32;
    let r = f.row(lines * 16.0 + 14.0);
    cx.canvas
        .fill_rounded(r.x, r.y, r.w, r.h, 5.0, color::field());
    let old = cx.canvas.set_face(oberon::canvas::Face::Mono);
    for (i, line) in code.lines().enumerate() {
        cx.text_fit(
            r.x + 8.0,
            r.y + 15.0 + i as f32 * 16.0,
            size::SMALL,
            line,
            color::accent_soft(),
            r.w - 50.0,
        );
    }
    cx.canvas.set_face(old);
    let b = R::new(r.right() - 44.0, r.y + 4.0, 40.0, 20.0);
    if cx.button(b, "Copy", false) {
        cx.w.clipboard.set(code);
        m.say("Copied");
    }
}
