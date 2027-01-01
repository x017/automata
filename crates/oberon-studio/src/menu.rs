//! Popups: menus (the main menu, right-click menus, dropdowns) and the
//! colour picker. One is open at a time; it takes the mouse while open.

use crate::input::{Button, Key};
use crate::theme::{self, color, size};
use crate::widgets::{alpha, Ctx, Hsva, R};

/// A menu entry.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// A command: its label, shortcut text, whether it can be used now, and
    /// the action it runs.
    Cmd {
        /// What it says.
        label: String,
        /// Its shortcut, shown on the right (`"Ctrl+G"`).
        keys: String,
        /// Whether it can be picked.
        enabled: bool,
        /// Whether it's ticked (a setting that's on).
        checked: bool,
        /// What picking it does.
        action: Action,
    },
    /// A line between groups.
    Sep,
}

impl Item {
    /// A command that can be picked.
    #[must_use]
    pub fn cmd(label: &str, keys: &str, action: Action) -> Self {
        Self::Cmd {
            label: label.into(),
            keys: keys.into(),
            enabled: true,
            checked: false,
            action,
        }
    }

    /// The same command, greyed out unless `on`.
    #[must_use]
    pub fn when(mut self, on: bool) -> Self {
        if let Self::Cmd { enabled, .. } = &mut self {
            *enabled = on;
        }
        self
    }

    /// The same command, ticked when `on`.
    #[must_use]
    pub fn ticked(mut self, on: bool) -> Self {
        if let Self::Cmd { checked, .. } = &mut self {
            *checked = on;
        }
        self
    }
}

/// What a menu entry does (the app runs it; menus only pick).
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Undo.
    Undo,
    /// Redo.
    Redo,
    /// Copy.
    Copy,
    /// Cut.
    Cut,
    /// Paste.
    Paste,
    /// Duplicate.
    Duplicate,
    /// Delete.
    Delete,
    /// Select every sibling (or frame).
    SelectAll,
    /// Group in a frame.
    Group,
    /// Ungroup.
    Ungroup,
    /// Add or remove auto layout.
    AutoLayout,
    /// Make a component.
    MakeComponent,
    /// Detach an instance.
    Detach,
    /// Go to an instance's component.
    GoToComponent,
    /// Bring forward (+1), send backward (-1), to front / back.
    Restack(i32),
    /// Show or hide.
    ToggleHidden,
    /// Lock or unlock.
    ToggleLocked,
    /// Rename the layer.
    Rename,
    /// Align (see `Model::align`).
    Align(usize),
    /// Zoom to fit everything.
    ZoomFit,
    /// Zoom to the selection.
    ZoomSelection,
    /// Zoom to 100%.
    Zoom100,
    /// Zoom in / out.
    ZoomBy(i32),
    /// Show or hide the panels.
    ToggleUi,
    /// The interface one size bigger (+1), smaller (-1), or back to 100% (0).
    InterfaceSize(i32),
    /// The selected text's font size up or down by this many.
    FontSizeBy(i32),
    /// A new screen.
    NewScreen,
    /// A new page.
    NewPage,
    /// Go to a page.
    Page(usize),
    /// Turn autosave on or off.
    ToggleAutosave,
    /// Save now.
    Save,
    /// Open the project in Oberon.
    OpenInOberon,
    /// Play the game from Oberon.
    PlayGame,
    /// Open Oberon's UI editor on the selected screen.
    OpenInUiEditor,
    /// Pick a tool.
    Tool(crate::model::Tool),
    /// Set a dropdown's value: the dropdown's key and the choice.
    Choose(String, String),
    /// Close the window.
    Quit,
}

/// A popup's body.
#[derive(Debug, Clone, PartialEq)]
pub enum PopupKind {
    /// A menu.
    Menu(Vec<Item>),
    /// The colour picker for a colour field: the field's key, the colour
    /// being edited, and which part the mouse is dragging.
    Color {
        /// Which colour it edits (the app knows what that means).
        key: String,
        /// The colour, as hue, saturation, value and alpha.
        hsva: Hsva,
        /// The part being dragged (0 the square, 1 hue, 2 alpha).
        drag: Option<u8>,
    },
}

/// An open popup.
#[derive(Debug, Clone, PartialEq)]
pub struct Popup {
    /// Its top-left (logical pixels); kept on screen when drawn.
    pub at: (f32, f32),
    /// What's in it.
    pub kind: PopupKind,
    /// The menu entry under the keyboard (arrow keys).
    pub focus: Option<usize>,
    /// Frames it has been open (the click that opened it doesn't close it).
    pub age: u32,
}

impl Popup {
    /// A menu at `at`.
    #[must_use]
    pub fn menu(at: (f32, f32), items: Vec<Item>) -> Self {
        Self {
            at,
            kind: PopupKind::Menu(items),
            focus: None,
            age: 0,
        }
    }

    /// A colour picker at `at` for colour `key`, starting at `c`.
    #[must_use]
    pub fn color(at: (f32, f32), key: &str, c: [f32; 4]) -> Self {
        Self {
            at,
            kind: PopupKind::Color {
                key: key.into(),
                hsva: Hsva::from_rgba(c),
                drag: None,
            },
            focus: None,
            age: 0,
        }
    }

    /// Its box, kept inside a window of `win` size.
    #[must_use]
    pub fn rect(&self, ctx_measure: &mut dyn FnMut(&str) -> f32, win: (f32, f32)) -> R {
        let (w, h) = match &self.kind {
            PopupKind::Menu(items) => {
                let mut w: f32 = 160.0;
                let mut h = 8.0;
                for it in items {
                    match it {
                        Item::Cmd { label, keys, .. } => {
                            w = w.max(ctx_measure(label) + ctx_measure(keys) + 72.0);
                            h += MENU_ROW;
                        }
                        Item::Sep => h += 9.0,
                    }
                }
                (w, h)
            }
            PopupKind::Color { .. } => crate::widgets::PICKER,
        };
        let x = self.at.0.min(win.0 - w - 4.0).max(4.0);
        let y = self.at.1.min(win.1 - h - 4.0).max(4.0);
        R::new(x, y, w, h)
    }
}

/// A menu row's height.
const MENU_ROW: f32 = 26.0;

/// What a popup did this frame.
#[derive(Debug, Clone, PartialEq)]
pub enum PopupResult {
    /// Still open, nothing picked.
    Open,
    /// Closed without a pick (Escape, a click outside).
    Closed,
    /// A menu entry was picked; the popup closed.
    Picked(Action),
    /// The colour picker changed the colour: its key and the new colour.
    Color(String, [f32; 4]),
}

/// Draws the popup and handles its input. Call last, on top of everything,
/// after setting `cx.w.blocked = false`.
pub fn run(cx: &mut Ctx<'_>, popup: &mut Popup, win: (f32, f32)) -> PopupResult {
    popup.age += 1;
    let r = {
        let canvas = &mut *cx.canvas;
        let mut m = |t: &str| canvas.measure_text(size::TEXT, t);
        popup.rect(&mut m, win)
    };
    let fresh = popup.age <= 1;
    let outside_click = !fresh
        && (cx.input.pressed(Button::Left) || cx.input.pressed(Button::Right))
        && !r.contains(cx.input.mouse);
    if cx.input.key(Key::Escape) || outside_click {
        return PopupResult::Closed;
    }
    // Shadow, then the body.
    cx.canvas.fill_rounded(
        r.x + 1.0,
        r.y + 3.0,
        r.w,
        r.h,
        8.0,
        alpha(tiny_skia::Color::BLACK, 110),
    );
    cx.canvas
        .fill_rounded(r.x, r.y, r.w, r.h, 8.0, color::raised());
    cx.canvas
        .stroke_rounded(r.x, r.y, r.w, r.h, 8.0, color::border(), 1.0);
    match &mut popup.kind {
        PopupKind::Menu(items) => {
            let n = items.len();
            // Keyboard: arrows move, Enter picks.
            let enabled: Vec<usize> = (0..n)
                .filter(|&i| matches!(items[i], Item::Cmd { enabled: true, .. }))
                .collect();
            if !enabled.is_empty() {
                let at = popup
                    .focus
                    .and_then(|f| enabled.iter().position(|&e| e == f));
                if cx.input.key(Key::Down) {
                    popup.focus = Some(enabled[at.map_or(0, |a| (a + 1) % enabled.len())]);
                }
                if cx.input.key(Key::Up) {
                    popup.focus = Some(
                        enabled[at.map_or(enabled.len() - 1, |a| {
                            (a + enabled.len() - 1) % enabled.len()
                        })],
                    );
                }
                if cx.input.key(Key::Enter) {
                    if let Some(Item::Cmd { action, .. }) = popup.focus.and_then(|f| items.get(f)) {
                        return PopupResult::Picked(action.clone());
                    }
                }
            }
            let mut y = r.y + 4.0;
            let mut picked = None;
            for (i, it) in items.iter().enumerate() {
                match it {
                    Item::Sep => {
                        cx.canvas.line(
                            r.x + 8.0,
                            y + 4.5,
                            r.right() - 8.0,
                            y + 4.5,
                            color::border(),
                            1.0,
                        );
                        y += 9.0;
                    }
                    Item::Cmd {
                        label,
                        keys,
                        enabled,
                        checked,
                        action,
                    } => {
                        let row = R::new(r.x + 4.0, y, r.w - 8.0, MENU_ROW);
                        let over = row.contains(cx.input.mouse);
                        if over && cx.input.mouse_moved() {
                            popup.focus = Some(i);
                        }
                        let lit = *enabled && popup.focus == Some(i);
                        if lit {
                            cx.canvas.fill_rounded(
                                row.x,
                                row.y,
                                row.w,
                                row.h,
                                5.0,
                                theme::select_soft(70),
                            );
                        }
                        let c = if *enabled {
                            color::text()
                        } else {
                            color::text_faint()
                        };
                        if *checked {
                            cx.canvas.polyline(
                                &[
                                    (row.x + 8.0, row.y + 13.0),
                                    (row.x + 11.0, row.y + 16.5),
                                    (row.x + 17.0, row.y + 9.0),
                                ],
                                c,
                                1.5,
                            );
                        }
                        cx.text(row.x + 24.0, row.y + MENU_ROW / 2.0, size::TEXT, label, c);
                        if !keys.is_empty() {
                            let kw = cx.measure(size::TEXT, keys);
                            cx.text(
                                row.right() - 10.0 - kw,
                                row.y + MENU_ROW / 2.0,
                                size::TEXT,
                                keys,
                                color::text_dim(),
                            );
                        }
                        if *enabled && over && cx.input.released(Button::Left) && !fresh {
                            picked = Some(action.clone());
                        }
                        y += MENU_ROW;
                    }
                }
            }
            if let Some(a) = picked {
                return PopupResult::Picked(a);
            }
            PopupResult::Open
        }
        PopupKind::Color { key, hsva, drag } => {
            let was = cx.w.blocked;
            cx.w.blocked = false;
            let out = crate::widgets::color_picker(cx, r, hsva, drag);
            cx.w.blocked = was;
            match out {
                Some(c) => PopupResult::Color(key.clone(), c),
                None => PopupResult::Open,
            }
        }
    }
}
