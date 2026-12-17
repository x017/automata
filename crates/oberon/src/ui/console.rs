//! The Console's body: its lines, picking them out and copying them.
//!
//! Click a line to select it, drag over lines (or Shift+click) to select a
//! run of them, and copy with Ctrl+C, the Copy button or the right-click
//! menu. Ctrl+A selects every shown line. Copying takes the shown lines
//! only: the ones the level filters hide stay out. A line that names a
//! script location (a traceback's `File "x.py", line 12`) still opens the
//! script when clicked; it opens on release, so a drag that starts on one
//! selects instead.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::menus::{Action, MenuItem, UiAction};
use super::{console_location, CursorHint, Intent, LogLevel, Rect, Ui};
use crate::canvas::Canvas;
use crate::theme::{color, layout};

/// Height of one console row.
const LINE_H: f32 = 17.0;
/// How long the Copy button says "Copied".
const COPIED_FOR: Duration = Duration::from_millis(1200);

/// The Console's selection and the drag making it. Lines are numbered as
/// [`Ui::console_since`] numbers them (from 0 in the order logged), so a
/// selection stays on its lines while older ones scroll away.
#[derive(Debug, Default)]
pub(super) struct ConsoleState {
    /// The line the selection started on and the one it reaches (either
    /// way round).
    pub sel: Option<(u64, u64)>,
    /// A press on a line that's still held.
    drag: Option<Drag>,
    /// Keys go to the Console (it was clicked last).
    pub focused: bool,
    /// When the Copy button last copied (it says so for a moment).
    copied_at: Option<Instant>,
}

#[derive(Debug)]
struct Drag {
    /// The line pressed on.
    from: u64,
    /// Whether the press has moved onto another line (or extended the
    /// selection): it won't open a script link then.
    moved: bool,
    /// The script location that line names.
    link: Option<(PathBuf, u32)>,
}

/// Commands from the Console's right-click menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleCommand {
    /// Copy the selected lines.
    Copy,
    /// Copy every shown line.
    CopyAll,
    /// Select every shown line.
    SelectAll,
    /// Empty the Console.
    Clear,
}

impl Ui {
    /// The number of the oldest line still in the Console.
    fn console_first(&self) -> u64 {
        self.console_logged - self.console.len() as u64
    }

    /// Indices into `console` of the lines the level filters show.
    fn console_shown(&self) -> Vec<usize> {
        self.console
            .iter()
            .enumerate()
            .filter(|(_, l)| !self.console_hidden.contains(&l.level))
            .map(|(i, _)| i)
            .collect()
    }

    /// The shown lines from `from` to `to` (line numbers, inclusive),
    /// one per row.
    fn console_text(&self, from: u64, to: u64) -> String {
        let first = self.console_first();
        self.console_shown()
            .into_iter()
            .filter(|&i| (from..=to).contains(&(first + i as u64)))
            .map(|i| self.console[i].text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The selected lines' text (`None` when nothing is selected or the
    /// selection is all hidden).
    #[must_use]
    pub fn console_selection_text(&self) -> Option<String> {
        let (a, b) = self.console_state.sel?;
        Some(self.console_text(a.min(b), a.max(b))).filter(|t| !t.is_empty())
    }

    /// Every shown line's text.
    #[must_use]
    pub fn console_all_text(&self) -> String {
        self.console_text(0, u64::MAX)
    }

    /// Whether the Console takes the keyboard: it was clicked last, it's
    /// showing, and nothing else (a dialog, menu, field or the script
    /// editor) has the keys.
    #[must_use]
    pub fn console_focused(&self) -> bool {
        self.console_state.focused
            && self.panels.show_bottom
            && self.bottom_tab == super::BottomTab::Console
            && self.edit.is_none()
            && self.dialog.is_none()
            && self.menu.is_none()
            && !self.code.has_focus()
    }

    /// Copies the selection, or every shown line when nothing is
    /// selected, to the system clipboard. Returns whether anything was
    /// copied.
    pub fn copy_console(&mut self) -> bool {
        let text = self
            .console_selection_text()
            .unwrap_or_else(|| self.console_all_text());
        if text.is_empty() {
            return false;
        }
        self.code.clipboard.set(&text);
        self.console_state.copied_at = Some(Instant::now());
        true
    }

    /// Selects every shown line.
    pub fn select_all_console(&mut self) {
        let first = self.console_first();
        let shown = self.console_shown();
        self.console_state.sel = match (shown.first(), shown.last()) {
            (Some(&a), Some(&b)) => Some((first + a as u64, first + b as u64)),
            _ => None,
        };
    }

    /// Empties the Console.
    pub fn clear_console(&mut self) {
        self.console.clear();
        self.console_scroll = 0.0;
        self.console_state.sel = None;
        self.console_state.drag = None;
    }

    /// Runs a Console menu command.
    pub(super) fn console_command(&mut self, cmd: ConsoleCommand) {
        match cmd {
            ConsoleCommand::Copy => {
                self.copy_console();
            }
            ConsoleCommand::CopyAll => {
                let text = self.console_all_text();
                if !text.is_empty() {
                    self.code.clipboard.set(&text);
                    self.console_state.copied_at = Some(Instant::now());
                }
            }
            ConsoleCommand::SelectAll => self.select_all_console(),
            ConsoleCommand::Clear => self.clear_console(),
        }
    }

    /// The Copy button's label: "Copied" for a moment after copying.
    pub(super) fn console_copy_label(&self) -> &'static str {
        if self
            .console_state
            .copied_at
            .is_some_and(|t| t.elapsed() < COPIED_FOR)
        {
            "Copied"
        } else {
            "Copy"
        }
    }

    fn console_menu(&self) -> Vec<MenuItem> {
        let cmd = |c| Action::Ui(UiAction::Console(c));
        let any = !self.console_shown().is_empty();
        vec![
            MenuItem::new(
                "Copy",
                "Ctrl+C",
                cmd(ConsoleCommand::Copy),
                self.console_selection_text().is_some(),
            ),
            MenuItem::new("Copy All", "", cmd(ConsoleCommand::CopyAll), any),
            MenuItem::new("Select All", "Ctrl+A", cmd(ConsoleCommand::SelectAll), any),
            MenuItem::separator(),
            MenuItem::new(
                "Clear Console",
                "",
                cmd(ConsoleCommand::Clear),
                !self.console.is_empty(),
            ),
        ]
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn console_body(&mut self, canvas: &mut Canvas, rect: Rect) {
        let shown = self.console_shown();
        let first = self.console_first();
        let visible = ((rect.h - 8.0) / LINE_H).floor().max(0.0) as usize;
        let max_scroll = shown.len().saturating_sub(visible) as f32 * LINE_H;
        if self.hot(rect) && self.p.scroll != 0.0 {
            // Scrolling up moves into history; scroll = 0 follows the tail.
            self.console_scroll =
                (self.console_scroll + self.p.scroll * LINE_H * 3.0).clamp(0.0, max_scroll);
        }
        // Dragging a selection past the top or bottom scrolls.
        if self.console_state.drag.is_some() && self.p.down {
            if self.p.y < rect.y {
                self.console_scroll += LINE_H;
            } else if self.p.y > rect.y + rect.h {
                self.console_scroll -= LINE_H;
            }
        }
        self.console_scroll = self.console_scroll.clamp(0.0, max_scroll);
        let skip_from_end = (self.console_scroll / LINE_H).round() as usize;
        let end = shown.len().saturating_sub(skip_from_end);
        let start = end.saturating_sub(visible);

        // Focus follows clicks: inside takes the keyboard, outside gives
        // it back.
        if self.p.pressed || self.p.right_pressed {
            self.console_state.focused = self.hot(rect);
        }
        // The row (index into `shown`) under the pointer; `clamp` keeps a
        // drag on the first or last row when it leaves the list.
        let row_at = |y: f32, clamp: bool| -> Option<usize> {
            if start == end {
                return None;
            }
            let k = ((y - (rect.y + 3.0)) / LINE_H).floor();
            if clamp {
                Some((start as f32 + k).clamp(start as f32, (end - 1) as f32) as usize)
            } else {
                let i = start as f32 + k;
                (k >= 0.0 && i < end as f32).then_some(i as usize)
            }
        };
        let number = |i: usize| first + shown[i] as u64;
        let mut open = None;
        if self.hot(rect) && self.p.pressed {
            match row_at(self.p.y, false) {
                Some(i) => {
                    let n = number(i);
                    match self.console_state.sel {
                        Some((a, _)) if self.p.shift => {
                            self.console_state.sel = Some((a, n));
                            self.console_state.drag = Some(Drag {
                                from: a,
                                moved: true,
                                link: None,
                            });
                        }
                        _ => {
                            self.console_state.sel = Some((n, n));
                            self.console_state.drag = Some(Drag {
                                from: n,
                                moved: false,
                                link: console_location(&self.console[shown[i]].text),
                            });
                        }
                    }
                }
                // Below the last line: nothing selected.
                None => self.console_state.sel = None,
            }
        } else if self.console_state.drag.is_some() {
            if self.p.down {
                if let Some(i) = row_at(self.p.y, true) {
                    let n = number(i);
                    let drag = self.console_state.drag.as_mut().expect("checked");
                    drag.moved |= n != drag.from;
                    if drag.moved {
                        self.console_state.sel = Some((drag.from, n));
                    }
                }
            } else if let Some(drag) = self.console_state.drag.take() {
                // Released where it was pressed: a click.
                if !drag.moved {
                    open = drag.link;
                }
            }
        }
        if self.hot(rect) && self.p.right_pressed {
            if let Some(i) = row_at(self.p.y, false) {
                let n = number(i);
                let inside = self
                    .console_state
                    .sel
                    .is_some_and(|(a, b)| (a.min(b)..=a.max(b)).contains(&n));
                if !inside {
                    self.console_state.sel = Some((n, n));
                }
            }
            let items = self.console_menu();
            self.open_menu(self.p.x, self.p.y, items);
        }

        if shown.is_empty() {
            let msg = if self.console.is_empty() {
                "Messages from Oberon, print() in your scripts and Python errors appear here."
            } else {
                "All messages are hidden by the filters above."
            };
            canvas.text_clipped(
                rect.x + layout::PAD,
                rect.y + 12.0,
                layout::FONT_SIZE,
                msg,
                color::text_faint(),
                rect.w - 2.0 * layout::PAD,
            );
            return;
        }
        let selected = self.console_state.sel.map(|(a, b)| a.min(b)..=a.max(b));
        let dragging = self.console_state.drag.is_some();
        let prev = canvas.set_clip(Some((rect.x, rect.y, rect.w, rect.h)));
        let mut y = rect.y + 4.0;
        for i in start..end {
            let line = &self.console[shown[i]];
            let (c, tag) = match line.level {
                LogLevel::Info => (color::text_dim(), "•"),
                LogLevel::Warn => (color::warn(), "!"),
                LogLevel::Error => (color::danger(), "×"),
            };
            let row = Rect::new(rect.x, y - 1.0, rect.w, LINE_H);
            let link = console_location(&line.text).is_some();
            if selected.as_ref().is_some_and(|s| s.contains(&number(i))) {
                canvas.fill_rect(row.x, row.y, row.w, row.h, color::select());
            } else if self.hot(row) && !dragging {
                canvas.fill_rect(row.x, row.y, row.w, row.h, color::hover());
            }
            if link && self.hot(row) && !dragging {
                self.cursor = CursorHint::Pointer;
            }
            canvas.text(rect.x + layout::PAD, y, layout::SMALL_SIZE, tag, c);
            let face = canvas.set_face(crate::canvas::Face::Mono);
            canvas.text_clipped(
                rect.x + layout::PAD + 14.0,
                y,
                layout::SMALL_SIZE,
                &line.text,
                if link { color::accent_soft() } else { c },
                rect.w - 2.0 * layout::PAD - 14.0,
            );
            canvas.set_face(face);
            y += LINE_H;
        }
        canvas.restore_clip(prev);
        if let Some((path, line)) = open {
            self.out.push(Intent::OpenScriptAt { path, line });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Document;
    use crate::ui::Pointer;

    const W: f32 = 1600.0;
    const H: f32 = 950.0;

    struct Rig {
        ui: Ui,
        canvas: Canvas,
        doc: Document,
    }

    impl Rig {
        fn new(lines: &[(LogLevel, &str)]) -> Self {
            let mut ui = Ui::new();
            ui.show_console();
            for (level, text) in lines {
                ui.log(*level, *text);
            }
            let mut rig = Self {
                ui,
                canvas: Canvas::new(W as u32, H as u32),
                doc: Document::starter(),
            };
            rig.frame(Pointer::default());
            rig
        }

        fn frame(&mut self, p: Pointer) -> Vec<Intent> {
            self.ui.frame(&mut self.canvas, &self.doc, p, None)
        }

        /// The middle of shown row `k` (0 = the top one).
        fn row(&self, k: usize) -> (f32, f32) {
            let rect = self.ui.layout(W, H).console;
            (
                rect.x + 200.0,
                rect.y + layout::TITLEBAR_H + 4.0 + k as f32 * LINE_H + LINE_H / 2.0 - 1.0,
            )
        }

        fn press(&mut self, (x, y): (f32, f32), shift: bool) -> Vec<Intent> {
            self.frame(Pointer {
                x,
                y,
                down: true,
                pressed: true,
                shift,
                ..Pointer::default()
            })
        }

        fn hold(&mut self, (x, y): (f32, f32)) -> Vec<Intent> {
            self.frame(Pointer {
                x,
                y,
                down: true,
                ..Pointer::default()
            })
        }

        fn release(&mut self, (x, y): (f32, f32)) -> Vec<Intent> {
            self.frame(Pointer {
                x,
                y,
                ..Pointer::default()
            })
        }

        fn click(&mut self, at: (f32, f32), shift: bool) -> Vec<Intent> {
            let mut out = self.press(at, shift);
            out.extend(self.release(at));
            out
        }
    }

    fn opens_a_script(out: &[Intent]) -> bool {
        out.iter().any(|i| matches!(i, Intent::OpenScriptAt { .. }))
    }

    const FOUR: [(LogLevel, &str); 4] = [
        (LogLevel::Info, "Player ready"),
        (LogLevel::Warn, "slow frame"),
        (LogLevel::Info, "coins: 3"),
        (LogLevel::Error, "boom"),
    ];

    #[test]
    fn a_click_selects_a_line_and_a_drag_selects_a_run() {
        let mut rig = Rig::new(&FOUR);
        rig.click(rig.row(1), false);
        assert_eq!(
            rig.ui.console_selection_text().as_deref(),
            Some("slow frame")
        );
        assert!(
            rig.ui.console_focused(),
            "a click gives the Console the keys"
        );

        rig.press(rig.row(0), false);
        rig.hold(rig.row(1));
        rig.hold(rig.row(2));
        rig.release(rig.row(2));
        assert_eq!(
            rig.ui.console_selection_text().as_deref(),
            Some("Player ready\nslow frame\ncoins: 3")
        );
        // Dragging upwards selects the same way round.
        rig.press(rig.row(3), false);
        rig.hold(rig.row(2));
        rig.release(rig.row(2));
        assert_eq!(
            rig.ui.console_selection_text().as_deref(),
            Some("coins: 3\nboom")
        );
    }

    #[test]
    fn shift_click_extends_and_a_click_below_the_lines_clears() {
        let mut rig = Rig::new(&FOUR);
        rig.click(rig.row(0), false);
        rig.click(rig.row(2), true);
        assert_eq!(
            rig.ui.console_selection_text().as_deref(),
            Some("Player ready\nslow frame\ncoins: 3")
        );
        rig.click(rig.row(5), false);
        assert_eq!(rig.ui.console_selection_text(), None);
    }

    #[test]
    fn copying_takes_the_selection_else_every_shown_line() {
        let mut rig = Rig::new(&FOUR);
        let headless =
            std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none();
        assert!(rig.ui.copy_console());
        if headless {
            assert_eq!(
                rig.ui.code.clipboard.get(),
                "Player ready\nslow frame\ncoins: 3\nboom"
            );
        }
        assert_eq!(rig.ui.console_copy_label(), "Copied");
        rig.click(rig.row(3), false);
        assert!(rig.ui.copy_console());
        if headless {
            assert_eq!(rig.ui.code.clipboard.get(), "boom");
        }
    }

    #[test]
    fn hidden_levels_stay_out_of_what_is_copied() {
        let mut rig = Rig::new(&FOUR);
        rig.ui.console_hidden.insert(LogLevel::Info);
        rig.frame(Pointer::default());
        assert_eq!(rig.ui.console_all_text(), "slow frame\nboom");
        // Select all shown (two rows now), then show Info again: the
        // selection spans "slow frame" to "boom" and takes "coins: 3"
        // between them once it shows.
        rig.ui.select_all_console();
        assert_eq!(
            rig.ui.console_selection_text().as_deref(),
            Some("slow frame\nboom")
        );
        rig.ui.console_hidden.clear();
        assert_eq!(
            rig.ui.console_selection_text().as_deref(),
            Some("slow frame\ncoins: 3\nboom")
        );
    }

    #[test]
    fn a_click_on_a_traceback_line_opens_the_script_but_a_drag_selects() {
        let mut rig = Rig::new(&[
            (LogLevel::Error, "Traceback (most recent call last):"),
            (
                LogLevel::Error,
                "  File \"scripts/player.py\", line 12, in update",
            ),
            (LogLevel::Error, "NameError: name 'speed' is not defined"),
        ]);
        let pressed = rig.press(rig.row(1), false);
        assert!(!opens_a_script(&pressed), "it opens on release, not press");
        assert!(opens_a_script(&rig.release(rig.row(1))));

        let mut out = rig.press(rig.row(1), false);
        out.extend(rig.hold(rig.row(2)));
        out.extend(rig.release(rig.row(2)));
        assert!(!opens_a_script(&out), "a drag selects instead");
        assert_eq!(
            rig.ui.console_selection_text().as_deref(),
            Some("  File \"scripts/player.py\", line 12, in update\nNameError: name 'speed' is not defined")
        );
    }

    #[test]
    fn right_click_selects_the_line_and_offers_copy() {
        let mut rig = Rig::new(&FOUR);
        let (x, y) = rig.row(2);
        rig.frame(Pointer {
            x,
            y,
            right_down: true,
            right_pressed: true,
            ..Pointer::default()
        });
        assert_eq!(rig.ui.console_selection_text().as_deref(), Some("coins: 3"));
        let menu = rig.ui.menu.as_ref().expect("the Console menu");
        let labels: Vec<&str> = menu.items.iter().map(|i| i.label.as_str()).collect();
        assert!(
            labels.contains(&"Copy") && labels.contains(&"Copy All"),
            "{labels:?}"
        );
        rig.ui.console_command(ConsoleCommand::Clear);
        assert_eq!(rig.ui.console_lines().len(), 0);
        assert_eq!(rig.ui.console_selection_text(), None);
    }

    #[test]
    fn a_selection_stays_on_its_lines_as_old_ones_are_dropped() {
        let mut rig = Rig::new(&[]);
        for i in 0..400 {
            rig.ui.log(LogLevel::Info, format!("line {i}"));
        }
        rig.frame(Pointer::default());
        rig.click(rig.row(0), false);
        let picked = rig.ui.console_selection_text().unwrap();
        // The Console keeps 500 lines: these push the oldest 100 out.
        for i in 400..520 {
            rig.ui.log(LogLevel::Info, format!("line {i}"));
        }
        assert_eq!(
            rig.ui.console_selection_text().as_deref(),
            Some(picked.as_str())
        );
    }

    #[test]
    fn the_console_lets_go_of_the_keys_when_something_else_is_clicked() {
        let mut rig = Rig::new(&FOUR);
        rig.click(rig.row(0), false);
        assert!(rig.ui.console_focused());
        rig.click((W / 2.0, 200.0), false);
        assert!(!rig.ui.console_focused());
    }
}
