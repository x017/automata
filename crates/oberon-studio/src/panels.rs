//! The left panel: the main menu, pages, layers and assets (components).

use oberon::ui::ui_editor::paint_document;
use oberon::uidoc::{self, NodeKind, UiDoc, UiNode};

use crate::app::{App, Drag};
use crate::input::Button;
use crate::model::{LeftTab, Model, Sel};
use crate::ops::{self, Target};
use crate::theme::{self, color, size};
use crate::widgets::{alpha, draw_icon, id, idx, Ctx, Icon, Id, R};

/// The rename field (a layer's or frame's name).
pub const RENAME_ID: Id = 0x0e7a_3e00;

/// Where a dragged layer would go.
#[derive(Debug, Clone, PartialEq)]
pub struct DropHint {
    /// The row it's dropped on.
    pub on: Sel,
    /// Above it (-1), into it (0), below it (1).
    pub side: i8,
    /// The line or box to draw (pixels).
    pub r: R,
}

/// One row of the layer list.
#[derive(Debug, Clone)]
struct Row {
    sel: Sel,
    depth: usize,
    name: String,
    icon: Icon,
    kids: bool,
    open: bool,
    visible: bool,
    locked: bool,
    component: bool,
}

/// The icon for a node.
#[must_use]
pub fn icon_for(n: &UiNode) -> Icon {
    match n.kind {
        NodeKind::Frame => Icon::Frame,
        NodeKind::Column => Icon::Column,
        NodeKind::Row => Icon::Row,
        NodeKind::Stack => Icon::Stack,
        NodeKind::Label => Icon::Text,
        NodeKind::Rect => Icon::Rect,
        NodeKind::Ellipse => Icon::Ellipse,
        NodeKind::Line => Icon::Line,
        NodeKind::Path => Icon::Pen,
        NodeKind::Image => Icon::Image,
        NodeKind::Instance => Icon::Instance,
        _ => Icon::Widget,
    }
}

/// The layer rows of the page, topmost first (as Figma lists them).
fn rows(m: &Model) -> Vec<Row> {
    let mut out = Vec::new();
    let page = m.page;
    fn walk(
        m: &Model,
        page: usize,
        doc: usize,
        path: Vec<usize>,
        nodes: &[UiNode],
        depth: usize,
        out: &mut Vec<Row>,
    ) {
        for i in (0..nodes.len()).rev() {
            let n = &nodes[i];
            let mut p = path.clone();
            p.push(i);
            let kids = !n.children.is_empty();
            let open = kids && !m.collapsed.contains(&(page, doc, p.clone()));
            out.push(Row {
                sel: Sel::node(doc, p.clone()),
                depth,
                name: ops::layer_name(n),
                icon: icon_for(n),
                kids,
                open,
                visible: n.visible,
                locked: crate::file::locked(n),
                component: n.kind == NodeKind::Instance,
            });
            if open {
                walk(m, page, doc, p, &n.children, depth + 1, out);
            }
        }
    }
    let docs = m.docs();
    // Loose layers on top, then frames newest first.
    for (d, e) in docs.iter().enumerate().filter(|(_, e)| e.scratch) {
        walk(m, page, d, Vec::new(), &e.doc.nodes, 0, &mut out);
    }
    for (d, e) in docs.iter().enumerate().rev().filter(|(_, e)| !e.scratch) {
        let open = !m.collapsed.contains(&(page, d, Vec::new()));
        out.push(Row {
            sel: Sel::frame(d),
            depth: 0,
            name: e.title(),
            icon: Icon::Frame,
            kids: !e.doc.nodes.is_empty(),
            open,
            visible: true,
            locked: false,
            component: false,
        });
        if open {
            walk(m, page, d, Vec::new(), &e.doc.nodes, 1, &mut out);
        }
    }
    out
}

/// The left panel.
pub fn left(
    m: &mut Model,
    cx: &mut Ctx<'_>,
    r: R,
    drag: &mut Option<Drag>,
    hint: &mut Option<DropHint>,
) {
    cx.canvas.fill_rect(r.x, r.y, r.w, r.h, theme::panel());
    cx.canvas
        .fill_rect(r.right() - 1.0, r.y, 1.0, r.h, color::border());
    let old = cx.canvas.set_clip(Some((r.x, r.y, r.w - 1.0, r.h)));
    // The main menu and the project's name.
    let logo = R::new(r.x + 8.0, r.y + 8.0, 32.0, 32.0);
    if cx.icon_button(logo, Icon::Logo, false) {
        let items = App::main_menu(m);
        App::open_menu(m, (logo.x, logo.bottom() + 4.0), items);
    }
    let project =
        m.ws.root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
    cx.title(
        logo.right() + 8.0,
        r.y + 18.0,
        size::TEXT,
        &project,
        color::text(),
    );
    let status = if m.save_error.is_some() {
        ("Not saved", color::danger())
    } else if m.ws.dirty() {
        ("Saving…", color::text_faint())
    } else {
        ("Saved", color::text_faint())
    };
    cx.text(
        logo.right() + 8.0,
        r.y + 33.0,
        size::SMALL,
        status.0,
        status.1,
    );
    // Tabs.
    let ty = r.y + 48.0;
    let tabs = [("File", LeftTab::File), ("Assets", LeftTab::Assets)];
    let mut tx = r.x + 8.0;
    for (label, tab) in tabs {
        let w = cx.measure(size::TEXT, label) + 16.0;
        let b = R::new(tx, ty, w, 26.0);
        let on = m.left_tab == tab;
        if on {
            cx.canvas
                .fill_rounded(b.x, b.y, b.w, b.h, 5.0, color::raised());
        }
        let c = if on { color::text() } else { color::text_dim() };
        if on {
            cx.title(b.x + 8.0, b.y + 13.0, size::TEXT, label, c);
        } else {
            cx.text(b.x + 8.0, b.y + 13.0, size::TEXT, label, c);
        }
        if cx.clicked(b) {
            m.left_tab = tab;
        }
        tx += w + 4.0;
    }
    cx.divider(r.x, ty + 34.0, r.w);
    let body = R::new(r.x, ty + 35.0, r.w, r.bottom() - ty - 35.0);
    match m.left_tab {
        LeftTab::File => {
            let pages_h = pages(m, cx, body);
            cx.divider(r.x, body.y + pages_h, r.w);
            let lr = R::new(r.x, body.y + pages_h + 1.0, r.w, body.h - pages_h - 1.0);
            layers(m, cx, lr, drag, hint);
        }
        LeftTab::Assets => assets(m, cx, body, drag),
    }
    cx.canvas.restore_clip(old);
}

/// The pages list; returns its height.
fn pages(m: &mut Model, cx: &mut Ctx<'_>, r: R) -> f32 {
    let w = r.w - size::PAD * 2.0;
    if cx.section(r.x + size::PAD, r.y + 4.0, w, "Pages", true) {
        let n = m.ws.pages.len();
        let i = m.ws.new_page(&format!("Page {n}"));
        m.cams
            .resize(m.ws.pages.len(), crate::model::Cam::default());
        m.set_page(i);
    }
    let mut y = r.y + 34.0;
    let shown = m.ws.pages.len().min(6);
    for i in 0..shown {
        let row = R::new(r.x + 6.0, y, r.w - 12.0, 26.0);
        let on = i == m.page;
        if on {
            cx.canvas
                .fill_rounded(row.x, row.y, row.w, row.h, 5.0, color::raised());
        } else if cx.hover(row) {
            cx.canvas
                .fill_rounded(row.x, row.y, row.w, row.h, 5.0, color::hover());
        }
        let name = m.ws.pages[i].name.clone();
        let count = m.ws.pages[i].screens().count();
        if on {
            cx.canvas.polyline(
                &[
                    (row.x + 9.0, row.y + 13.0),
                    (row.x + 12.0, row.y + 16.5),
                    (row.x + 17.0, row.y + 9.0),
                ],
                color::text(),
                1.4,
            );
        }
        cx.text_fit(
            row.x + 26.0,
            row.y + 13.0,
            size::TEXT,
            &name,
            color::text(),
            row.w - 60.0,
        );
        let c = format!("{count}");
        let cw = cx.measure(size::SMALL, &c);
        cx.text(
            row.right() - 10.0 - cw,
            row.y + 13.0,
            size::SMALL,
            &c,
            color::text_faint(),
        );
        if cx.clicked(row) {
            m.set_page(i);
        }
        y += 26.0;
    }
    if m.ws.pages.len() > shown {
        let row = R::new(r.x + 6.0, y, r.w - 12.0, 24.0);
        let more = format!("{} more…", m.ws.pages.len() - shown);
        cx.text(
            row.x + 26.0,
            row.y + 12.0,
            size::SMALL,
            &more,
            color::text_dim(),
        );
        if cx.clicked(row) {
            let items = (0..m.ws.pages.len())
                .map(|i| {
                    crate::menu::Item::cmd(&m.ws.pages[i].name, "", crate::menu::Action::Page(i))
                        .ticked(i == m.page)
                })
                .collect();
            App::open_menu(m, (row.x, row.bottom()), items);
        }
        y += 24.0;
    }
    y + 6.0 - r.y
}

/// The layer tree.
#[allow(clippy::too_many_lines)]
fn layers(
    m: &mut Model,
    cx: &mut Ctx<'_>,
    r: R,
    drag: &mut Option<Drag>,
    hint: &mut Option<DropHint>,
) {
    cx.section(
        r.x + size::PAD,
        r.y + 4.0,
        r.w - size::PAD * 2.0,
        "Layers",
        false,
    );
    let list = R::new(r.x, r.y + 32.0, r.w, r.h - 32.0);
    let rows = rows(m);
    let rh = size::LAYER_ROW;
    let total = rows.len() as f32 * rh;
    if cx.hover(list) && cx.input.scroll.1 != 0.0 && !cx.input.mods.ctrl {
        m.layers_scroll -= cx.input.scroll.1;
    }
    m.layers_scroll = m.layers_scroll.clamp(0.0, (total - list.h + 40.0).max(0.0));
    let old = cx
        .canvas
        .set_clip(Some((list.x, list.y, list.w - 1.0, list.h)));
    let mouse = cx.input.mouse;
    let dragging_layers = matches!(drag, Some(Drag::Layer { .. }));
    let mut new_hint = None;
    let mut y = list.y - m.layers_scroll;
    if rows.is_empty() {
        cx.text(
            list.x + size::PAD,
            list.y + 14.0,
            size::SMALL,
            "Draw a frame (F) to start a screen",
            color::text_faint(),
        );
    }
    for (i, row) in rows.iter().enumerate() {
        let rr = R::new(list.x, y, list.w, rh);
        y += rh;
        if rr.bottom() < list.y || rr.y > list.bottom() {
            continue;
        }
        let selected = m.sel.contains(&row.sel);
        let in_selected = !selected
            && m.sel.iter().any(|s| {
                s.doc == row.sel.doc
                    && row.sel.path.len() > s.path.len()
                    && row.sel.path.starts_with(&s.path)
            });
        let hot = cx.hover(rr);
        if selected {
            cx.canvas
                .fill_rect(rr.x, rr.y, rr.w, rr.h, theme::select_soft(60));
        } else if in_selected {
            cx.canvas
                .fill_rect(rr.x, rr.y, rr.w, rr.h, theme::select_soft(22));
        } else if hot || m.hover.as_ref() == Some(&row.sel) {
            cx.canvas.stroke_rect(
                rr.x + 0.5,
                rr.y + 0.5,
                rr.w - 2.0,
                rr.h - 1.0,
                theme::select(),
                1.0,
            );
        }
        let x0 = rr.x + 8.0 + row.depth as f32 * 14.0;
        // Fold caret.
        let caret = R::new(x0, rr.y, 14.0, rh);
        if row.kids {
            draw_icon(
                cx.canvas,
                if row.open {
                    Icon::Expanded
                } else {
                    Icon::Collapsed
                },
                caret.center(),
                color::text_dim(),
            );
            if cx.clicked(caret) {
                let key = (m.page, row.sel.doc, row.sel.path.clone());
                if !m.collapsed.remove(&key) {
                    m.collapsed.insert(key);
                }
                continue;
            }
        }
        let ic = if row.component {
            theme::component()
        } else if row.sel.is_frame() {
            color::text()
        } else {
            color::text_dim()
        };
        draw_icon(cx.canvas, row.icon, (x0 + 22.0, rr.y + rh / 2.0), ic);
        let faded = !row.visible;
        let tc = if row.component {
            theme::component()
        } else if faded {
            color::text_faint()
        } else {
            color::text()
        };
        let name_r = R::new(
            x0 + 32.0,
            rr.y + 2.0,
            rr.right() - x0 - 32.0 - 50.0,
            rh - 4.0,
        );
        if m.renaming.as_ref() == Some(&row.sel) {
            if let Some(t) = cx.text_field(RENAME_ID, name_r, &row.name, "Name") {
                rename(m, &row.sel, &t);
            }
            if cx.w.edit.as_ref().is_none_or(|e| e.id != RENAME_ID) {
                m.renaming = None;
            }
        } else if row.sel.is_frame() {
            cx.title(name_r.x, rr.y + rh / 2.0, size::TEXT, &row.name, tc);
        } else {
            cx.text_fit(
                name_r.x,
                rr.y + rh / 2.0,
                size::TEXT,
                &row.name,
                tc,
                name_r.w + 40.0,
            );
        }
        // Eye and lock, on hover or when set.
        if !row.sel.is_frame() {
            let eye = R::new(rr.right() - 46.0, rr.y + 1.0, 22.0, rh - 2.0);
            let lock = R::new(rr.right() - 24.0, rr.y + 1.0, 22.0, rh - 2.0);
            if hot || !row.visible {
                cx.canvas.fill_rect(
                    eye.x - 4.0,
                    rr.y,
                    50.0,
                    rh,
                    if selected {
                        alpha(theme::select(), 40)
                    } else {
                        theme::panel()
                    },
                );
                draw_icon(
                    cx.canvas,
                    if row.visible { Icon::Eye } else { Icon::EyeOff },
                    eye.center(),
                    color::text_dim(),
                );
                if cx.clicked(eye) {
                    m.checkpoint("");
                    if let Some(n) = m.node_mut(&row.sel) {
                        n.visible = !n.visible;
                    }
                    continue;
                }
            }
            if hot || row.locked {
                draw_icon(
                    cx.canvas,
                    Icon::Lock,
                    lock.center(),
                    if row.locked {
                        color::text()
                    } else {
                        color::text_faint()
                    },
                );
                if cx.clicked(lock) {
                    m.checkpoint("");
                    let on = !row.locked;
                    if let Some(n) = m.node_mut(&row.sel) {
                        crate::file::set_locked(n, on);
                    }
                    m.sel.retain(|s| *s != row.sel);
                    continue;
                }
            }
        }
        // Clicks: select (Shift adds a range, Ctrl toggles), double-click
        // renames, drag moves in the tree.
        if cx.right_clicked(rr) {
            if !m.sel.contains(&row.sel) {
                m.sel = vec![row.sel.clone()];
            }
            let items = App::context_menu(m);
            App::open_menu(m, mouse, items);
        }
        if cx.clicked(rr) {
            if cx.input.double {
                m.sel = vec![row.sel.clone()];
                m.renaming = Some(row.sel.clone());
                let name = if row.sel.is_frame() {
                    row.name.clone()
                } else {
                    m.node(&row.sel)
                        .map(|n| n.name.clone())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| row.name.clone())
                };
                cx.w.start_edit(RENAME_ID, &name);
            } else if cx.input.mods.ctrl {
                if let Some(k) = m.sel.iter().position(|s| *s == row.sel) {
                    m.sel.remove(k);
                } else {
                    m.sel.push(row.sel.clone());
                }
            } else if cx.input.mods.shift {
                let last = m
                    .sel
                    .last()
                    .and_then(|s| rows.iter().position(|r| r.sel == *s));
                if let Some(a) = last {
                    let (lo, hi) = (a.min(i), a.max(i));
                    for r in &rows[lo..=hi] {
                        if !m.sel.contains(&r.sel) && (r.sel.is_frame() == row.sel.is_frame()) {
                            m.sel.push(r.sel.clone());
                        }
                    }
                } else {
                    m.sel.push(row.sel.clone());
                }
            } else {
                if !m.sel.contains(&row.sel) {
                    m.sel = vec![row.sel.clone()];
                }
                if !row.sel.is_frame() {
                    *drag = Some(Drag::Layer {
                        what: m.selected_nodes(),
                        from: mouse,
                    });
                }
            }
        }
        // Where a dragged layer would land.
        if dragging_layers && rr.contains(mouse) {
            let container =
                row.sel.is_frame() || m.node(&row.sel).is_some_and(|n| n.kind.is_layout());
            let f = (mouse.1 - rr.y) / rh;
            let side = if container && (0.25..0.75).contains(&f) {
                0
            } else if f < 0.5 {
                -1
            } else {
                1
            };
            let side = if row.sel.is_frame() { 0 } else { side };
            let line = match side {
                -1 => R::new(x0, rr.y - 1.0, rr.right() - x0, 2.0),
                1 => R::new(x0, rr.bottom() - 1.0, rr.right() - x0, 2.0),
                _ => rr,
            };
            new_hint = Some(DropHint {
                on: row.sel.clone(),
                side,
                r: line,
            });
        }
    }
    // Drags only count once the mouse has moved a little.
    if let Some(Drag::Layer { from, .. }) = drag {
        let far = (mouse.1 - from.1).abs() > 4.0 || (mouse.0 - from.0).abs() > 4.0;
        if far {
            *hint = new_hint;
            if let Some(h) = hint {
                if h.side == 0 {
                    cx.canvas.stroke_rect(
                        h.r.x + 1.0,
                        h.r.y + 1.0,
                        h.r.w - 2.0,
                        h.r.h - 2.0,
                        theme::select(),
                        2.0,
                    );
                } else {
                    cx.canvas
                        .fill_rect(h.r.x, h.r.y, h.r.w, h.r.h, theme::select());
                }
            }
        } else {
            *hint = None;
        }
    }
    cx.canvas.restore_clip(old);
    let _ = Button::Left;
}

/// Renames a layer (its widget name) or a frame (its screen's file).
pub fn rename(m: &mut Model, s: &Sel, name: &str) {
    let name = name.trim();
    if s.is_frame() {
        if !name.is_empty() {
            m.rename_screen(s.doc, name);
        }
        return;
    }
    m.checkpoint("");
    if let Some(n) = m.node_mut(s) {
        n.name = name.to_string();
    }
}

/// Moves the dragged layers where the hint says.
pub fn apply_drop(m: &mut Model, what: &[Sel], h: &DropHint) {
    if what.is_empty() || what.contains(&h.on) {
        return;
    }
    let laid = m.laid();
    let origin_of = |s: &Sel| {
        laid.iter()
            .find(|l| l.doc == s.doc)
            .and_then(|l| l.rect(&s.path))
            .unwrap_or_default()
    };
    let (parent, at) = if h.side == 0 {
        // Into it, on top (the end of its children).
        let n = if h.on.is_frame() {
            m.entry(h.on.doc).map_or(0, |e| e.doc.nodes.len())
        } else {
            m.node(&h.on).map_or(0, |n| n.children.len())
        };
        (h.on.clone(), n)
    } else {
        let Some(p) = h.on.parent() else { return };
        let i = *h.on.path.last().unwrap_or(&0);
        // The list shows the last child first: above is after it.
        (p, if h.side < 0 { i + 1 } else { i })
    };
    let r = origin_of(&parent);
    let scratch = m.entry(parent.doc).is_some_and(|e| e.scratch) && parent.path.is_empty();
    let layout = m
        .node(&parent)
        .is_some_and(|n| n.kind.is_layout() && n.kind != NodeKind::Frame);
    let t = Target {
        doc: parent.doc,
        parent: parent.path.clone(),
        origin: if scratch { (0.0, 0.0) } else { (r[0], r[1]) },
        room: if scratch { (0.0, 0.0) } else { (r[2], r[3]) },
        layout,
    };
    let mut sorted = what.to_vec();
    sorted.sort();
    if !m.move_many(&sorted, &t, at, false) {
        m.say("Layers from different places move one group at a time");
    }
}

/// The Assets tab: the page's components, to drag onto the canvas.
fn assets(m: &mut Model, cx: &mut Ctx<'_>, r: R, drag: &mut Option<Drag>) {
    let search_r = R::new(
        r.x + size::PAD,
        r.y + 8.0,
        r.w - size::PAD * 2.0,
        size::FIELD_H,
    );
    let query = m.asset_query.clone();
    if let Some(q) = cx.text_field(id("asset-search"), search_r, &query, "Search components") {
        m.asset_query = q;
    }
    let q = m.asset_query.to_lowercase();
    let mut y = search_r.bottom() + 12.0;
    let mut any = false;
    let docs: Vec<(usize, String, UiDoc)> = m
        .docs()
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.doc.components.is_empty())
        .map(|(i, e)| {
            (
                i,
                if e.scratch {
                    "Loose layers".into()
                } else {
                    e.title()
                },
                e.doc.clone(),
            )
        })
        .collect();
    let tile = (r.w - size::PAD * 2.0 - 8.0) / 2.0;
    for (d, title, doc) in docs {
        let comps: Vec<&uidoc::UiComponent> = doc
            .components
            .iter()
            .filter(|c| q.is_empty() || c.name.to_lowercase().contains(&q))
            .collect();
        if comps.is_empty() {
            continue;
        }
        any = true;
        cx.title(
            r.x + size::PAD,
            y + 8.0,
            size::SMALL,
            &title,
            color::text_dim(),
        );
        y += 22.0;
        for (k, c) in comps.iter().enumerate() {
            let col = k % 2;
            let tr = R::new(
                r.x + size::PAD + col as f32 * (tile + 8.0),
                y,
                tile,
                tile + 22.0,
            );
            let hot = cx.hover(tr);
            cx.canvas.fill_rounded(
                tr.x,
                tr.y,
                tr.w,
                tile,
                6.0,
                if hot { color::hover() } else { color::raised() },
            );
            preview(
                m,
                cx,
                &doc,
                &c.name,
                R::new(tr.x + 6.0, tr.y + 6.0, tr.w - 12.0, tile - 12.0),
            );
            draw_icon(
                cx.canvas,
                Icon::Component,
                (tr.x + 8.0, tr.y + tile + 11.0),
                theme::component(),
            );
            cx.text_fit(
                tr.x + 18.0,
                tr.y + tile + 11.0,
                size::SMALL,
                &c.name,
                color::text(),
                tr.w - 18.0,
            );
            if cx.clicked(tr) {
                *drag = Some(Drag::Asset {
                    doc: d,
                    name: c.name.clone(),
                });
            }
            let _ = idx("asset", k);
            if col == 1 || k + 1 == comps.len() {
                y += tile + 30.0;
            }
        }
        y += 6.0;
    }
    if !any {
        let hint = if q.is_empty() {
            "No components on this page yet.\nSelect a layer and press Ctrl+Alt+K\nto make one; drag it from here to\nuse it again."
        } else {
            "No components match."
        };
        for (i, line) in hint.lines().enumerate() {
            cx.text(
                r.x + size::PAD,
                y + 8.0 + i as f32 * 17.0,
                size::SMALL,
                line,
                color::text_faint(),
            );
        }
    }
}

/// A component drawn to fit `r`.
fn preview(m: &mut Model, cx: &mut Ctx<'_>, doc: &UiDoc, name: &str, r: R) {
    let mut inst = UiNode::new(NodeKind::Instance);
    inst.children.clear();
    inst.component = name.to_string();
    let mut view = UiDoc {
        components: doc.components.clone(),
        theme: doc.theme.clone(),
        nodes: vec![inst],
        design_size: (r.w, r.h),
        ..UiDoc::default()
    };
    let placed = uidoc::layout(
        &view,
        &uidoc::Frame {
            scale: 1.0,
            size: view.design_size,
        },
    );
    let Some(p) = placed.iter().find(|p| p.path == [0]) else {
        return;
    };
    let (w, h) = (p.rect[2].max(1.0), p.rect[3].max(1.0));
    let k = (r.w / w).min(r.h / h).min(1.0);
    view.design_size = (w, h);
    let origin = (r.x + (r.w - w * k) / 2.0, r.y + (r.h - h * k) / 2.0);
    let old = cx.canvas.set_clip(Some((r.x, r.y, r.w, r.h)));
    paint_document(
        cx.canvas,
        &view,
        (w, h),
        origin,
        k,
        &m.ws.root,
        &mut m.images,
    );
    cx.canvas.restore_clip(old);
}
