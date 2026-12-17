//! The floating toolbar at the bottom of the canvas (Figma's UI3 layout).

use oberon::uidoc::NodeKind;

use crate::menu::{Action, Item, Popup};
use crate::model::{Model, Tool};
use crate::theme::{color, size};
use crate::widgets::{alpha, Ctx, Icon, R};

/// The tools in order, with their icons and keys; `None` is a gap.
const TOOLS: [Option<(Tool, Icon, &str)>; 11] = [
    Some((Tool::Move, Icon::Move, "V")),
    Some((Tool::Hand, Icon::Hand, "H")),
    None,
    Some((Tool::Frame, Icon::Frame, "F")),
    Some((Tool::Rect, Icon::Rect, "R")),
    Some((Tool::Ellipse, Icon::Ellipse, "O")),
    Some((Tool::Line, Icon::Line, "L")),
    Some((Tool::Pen, Icon::Pen, "P")),
    Some((Tool::Text, Icon::Text, "T")),
    None,
    Some((Tool::Widget(NodeKind::Button), Icon::Widget, "B")),
];

/// A button's size.
const B: f32 = 32.0;

/// The toolbar's box in a canvas `view`.
#[must_use]
pub fn rect(view: R) -> R {
    let n = TOOLS.iter().filter(|t| t.is_some()).count() as f32;
    let gaps = TOOLS.iter().filter(|t| t.is_none()).count() as f32;
    let w = n * (B + 2.0) + gaps * 9.0 + 12.0;
    let h = size::TOOLBAR_H;
    R::new(view.x + (view.w - w) / 2.0, view.bottom() - h - 14.0, w, h)
}

/// The game widgets the widget button offers.
pub const WIDGETS: [NodeKind; 9] = [
    NodeKind::Button,
    NodeKind::Toggle,
    NodeKind::Slider,
    NodeKind::Progress,
    NodeKind::Image,
    NodeKind::Custom,
    NodeKind::Column,
    NodeKind::Row,
    NodeKind::Stack,
];

/// Draws the toolbar and picks tools.
pub fn run(m: &mut Model, cx: &mut Ctx<'_>, view: R) {
    let r = rect(view);
    cx.canvas.fill_rounded(
        r.x + 1.0,
        r.y + 3.0,
        r.w,
        r.h,
        12.0,
        alpha(tiny_skia::Color::BLACK, 90),
    );
    cx.canvas
        .fill_rounded(r.x, r.y, r.w, r.h, 12.0, color::surface());
    cx.canvas
        .stroke_rounded(r.x, r.y, r.w, r.h, 12.0, color::border(), 1.0);
    let mut x = r.x + 6.0;
    let y = r.y + (r.h - B) / 2.0;
    let mut tip = None;
    for t in TOOLS {
        let Some((tool, icon, key)) = t else {
            cx.canvas
                .fill_rect(x + 3.0, y + 6.0, 1.0, B - 12.0, color::border());
            x += 9.0;
            continue;
        };
        let b = R::new(x, y, B, B);
        let on = match (m.tool, tool) {
            (Tool::Widget(_), Tool::Widget(_)) => true,
            (a, b) => a == b,
        };
        let is_widget = matches!(tool, Tool::Widget(_));
        if cx.icon_button(b, icon, on) {
            if is_widget {
                let items = WIDGETS
                    .iter()
                    .map(|k| {
                        Item::cmd(
                            k.label(),
                            if *k == NodeKind::Button { "B" } else { "" },
                            Action::Tool(Tool::Widget(*k)),
                        )
                        .ticked(m.tool == Tool::Widget(*k))
                    })
                    .collect();
                m.popup = Some(Popup::menu(
                    (b.x, b.y - 8.0 - 26.0 * WIDGETS.len() as f32 - 8.0),
                    items,
                ));
            } else {
                m.tool = tool;
                m.pen = None;
            }
        }
        if cx.hover(b) {
            let label = if is_widget {
                "Game widgets".to_string()
            } else {
                tool.label().to_string()
            };
            tip = Some((b, format!("{label}  {key}")));
        }
        x += B + 2.0;
    }
    if let Some((b, text)) = tip {
        let w = cx.measure(size::SMALL, &text) + 14.0;
        let tr = R::new(b.center().0 - w / 2.0, r.y - 30.0, w, 22.0);
        cx.canvas
            .fill_rounded(tr.x, tr.y, tr.w, tr.h, 5.0, color::raised());
        cx.text(tr.x + 7.0, tr.y + 11.0, size::SMALL, &text, color::text());
    }
}
