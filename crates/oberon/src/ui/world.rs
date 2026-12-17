//! The World tab (right dock): a streamed world's grid of cells. Click a
//! cell to open it into the scene beside the others (or close it), click
//! an empty square to add a cell, and set how far cells load and how far
//! their stand-ins show. Baking the stand-ins is a button. The model is
//! [`crate::doc::WorldEdit`]; changes go through [`Intent::World`].

use super::menus::{Action, MenuItem, UiAction};
use super::{ButtonStyle, CursorHint, Intent, PlayState, Rect, Ui};
use crate::canvas::Canvas;
use crate::doc::{Document, EntityEntry, Owner, WorldAction, WorldSettings};
use crate::theme::{color, layout};
use automata_core::world_stream::Cell;
use glam::Vec3;

/// Largest square a cell is drawn as (px).
const MAX_SQUARE: f32 = 34.0;
/// Smallest (px): a bigger grid scrolls the panel.
const MIN_SQUARE: f32 = 6.0;

impl Ui {
    /// The World tab's content. Returns the y after the last row.
    #[allow(clippy::too_many_lines)]
    pub(super) fn world_body(
        &mut self,
        canvas: &mut Canvas,
        doc: &Document,
        x: f32,
        mut y: f32,
        w: f32,
    ) -> f32 {
        let editing = self.play == PlayState::Editing;
        let Some(world) = doc.world() else {
            if let Some(problem) = doc.world_problem() {
                y = self.gfx_note(canvas, x, y, w, "The World Streamer's file can't be read:");
                for line in wrap(canvas, problem, w) {
                    y = self.gfx_note(canvas, x, y, w, &line);
                }
                let r = Rect::new(x, y + 6.0, w, 26.0);
                if self.row_visible(r) {
                    let style = self.editable_style(ButtonStyle::Normal);
                    self.tip(
                        r,
                        "Writes an empty world file (no cells) where the streamer looks",
                    );
                    if self.button(canvas, r, "Write a New World File", style) && editing {
                        self.out.push(Intent::World(WorldAction::CreateFile));
                    }
                }
                return y + 44.0;
            }
            for line in [
                "A big world is split into square cells, each a scene",
                "file of its own. In the game, cells near the player",
                "load as they come near; far ones show as simple",
                "stand-ins. Here you open cells side by side to edit them.",
            ] {
                y = self.gfx_note(canvas, x, y, w, line);
            }
            let r = Rect::new(x, y + 8.0, w, 26.0);
            if self.row_visible(r) {
                let style = self.editable_style(ButtonStyle::Accent);
                self.tip(
                    r,
                    "Adds a world file next to the scene and a \"World\" entity that streams it",
                );
                if self.button(canvas, r, "Make a World", style) && editing {
                    self.out.push(Intent::World(WorldAction::Make));
                }
            }
            return y + 46.0;
        };

        // The grid: every cell on it, the open ones, and where the view is,
        // with a free square around them to grow into.
        let size = world.file.cell_size;
        let view_cell = world.file.cell_at(Vec3::from(self.camera.target));
        let mut lo = view_cell;
        let mut hi = view_cell;
        for &(cx, cz) in world.file.cells.iter().chain(world.open.iter()) {
            lo = (lo.0.min(cx), lo.1.min(cz));
            hi = (hi.0.max(cx), hi.1.max(cz));
        }
        let (lo, hi) = ((lo.0 - 1, lo.1 - 1), (hi.0 + 1, hi.1 + 1));
        #[allow(clippy::cast_precision_loss)]
        let (cols, rows) = ((hi.0 - lo.0 + 1) as f32, (hi.1 - lo.1 + 1) as f32);
        let square = (w / cols).clamp(MIN_SQUARE, MAX_SQUARE);
        let grid_w = square * cols;
        let left = x + ((w - grid_w) / 2.0).max(0.0);
        y = self.gfx_note(
            canvas,
            x,
            y,
            w,
            &format!(
                "{} cells of {} m · {} open · X across, Z down",
                world.file.cells.len(),
                crate::fields::format_value(size),
                world.open.len()
            ),
        ) + 4.0;
        let top = y;
        let pending = world.pending_cells();
        let mut hovered: Option<Cell> = None;
        for cz in lo.1..=hi.1 {
            for cx in lo.0..=hi.0 {
                let cell = (cx, cz);
                #[allow(clippy::cast_precision_loss)]
                let r = Rect::new(
                    left + (cx - lo.0) as f32 * square,
                    top + (cz - lo.1) as f32 * square,
                    square - 2.0,
                    square - 2.0,
                );
                if !self.row_visible(r) {
                    continue;
                }
                let on_grid = world.has_cell(cell);
                let open = world.open.contains(&cell);
                let hot = self.hot(r);
                if hot {
                    hovered = Some(cell);
                }
                // Open: light; on the grid: grey; an empty square: an outline.
                if open {
                    canvas.fill_rounded(r.x, r.y, r.w, r.h, 2.0, color::accent_soft());
                } else if on_grid {
                    canvas.fill_rounded(r.x, r.y, r.w, r.h, 2.0, color::text_faint());
                } else {
                    canvas.stroke_rounded(r.x, r.y, r.w, r.h, 2.0, color::border(), 1.0);
                }
                if hot {
                    canvas.stroke_rounded(r.x, r.y, r.w, r.h, 2.0, color::accent(), 1.5);
                }
                if pending.contains(&cell) {
                    canvas.fill_circle(r.x + r.w - 4.0, r.y + 4.0, 2.5, color::warn());
                }
            }
        }
        // Where the scene view looks.
        let t = self.camera.target;
        let gx = left + (t[0] / size - lo.0 as f32) * square;
        let gz = top + (t[2] / size - lo.1 as f32) * square;
        if self.row_visible(Rect::new(gx - 4.0, gz - 4.0, 8.0, 8.0)) {
            canvas.stroke_circle(gx, gz, 4.0, color::danger(), 1.5);
        }
        if let Some(cell) = hovered {
            let on_grid = world.has_cell(cell);
            let open = world.open.contains(&cell);
            let tip = if !on_grid {
                format!("({}, {}): click to add a cell here", cell.0, cell.1)
            } else if open {
                format!(
                    "Cell ({}, {}), open: click to close · right-click for more",
                    cell.0, cell.1
                )
            } else {
                format!(
                    "Cell ({}, {}): click to open · right-click for more",
                    cell.0, cell.1
                )
            };
            #[allow(clippy::cast_precision_loss)]
            let r = Rect::new(
                left + (cell.0 - lo.0) as f32 * square,
                top + (cell.1 - lo.1) as f32 * square,
                square,
                square,
            );
            self.tip(r, &tip);
            self.cursor = CursorHint::Pointer;
            if editing && self.p.pressed {
                if !on_grid {
                    self.open_menu(self.p.x, self.p.y, add_items(cell));
                } else if open {
                    self.out.push(Intent::World(WorldAction::Close(cell)));
                } else {
                    self.out.push(Intent::World(WorldAction::Open(cell)));
                }
            } else if editing && self.p.right_pressed {
                let items = if on_grid {
                    cell_items(cell, open)
                } else {
                    add_items(cell)
                };
                self.open_menu(self.p.x, self.p.y, items);
            }
        }
        y = top + rows * square + 8.0;

        // Open and close many at once.
        let half = (w - 6.0) / 2.0;
        let around = Rect::new(x, y, half, 24.0);
        let close = Rect::new(x + half + 6.0, y, half, 24.0);
        if self.row_visible(around) {
            let style = self.editable_style(ButtonStyle::Normal);
            self.tip(
                around,
                "Opens the cell the scene view looks at and the eight around it",
            );
            if self.button(canvas, around, "Open Around View", style) && editing {
                self.out
                    .push(Intent::World(WorldAction::OpenAround(view_cell, 1)));
            }
            let style = if world.open.is_empty() {
                ButtonStyle::Disabled
            } else {
                self.editable_style(ButtonStyle::Normal)
            };
            self.tip(close, "Closes every cell (changes are kept until you save)");
            if self.button(canvas, close, "Close All", style) && editing {
                self.out.push(Intent::World(WorldAction::CloseAll));
            }
        }
        y += 32.0;
        y = self.gfx_note(
            canvas,
            x,
            y,
            w,
            "Light: open · grey: closed · ● unsaved changes",
        );
        y = self.gfx_note(
            canvas,
            x,
            y,
            w,
            "Things you add go into the open cell under them.",
        );

        // How far cells load and their stand-ins show.
        y = self.gfx_heading(canvas, x, y + 6.0, w, "Streaming");
        let now = WorldSettings::of(&world.file);
        if world.file.cells.is_empty() {
            let sizes = [32.0, 64.0, 128.0, 256.0, 512.0].map(|v| (format_m(v), v));
            if let Some(v) = self.world_segments(canvas, x, y, w, "Cell Size", &sizes, size) {
                self.out
                    .push(Intent::World(WorldAction::Settings(WorldSettings {
                        cell_size: v,
                        ..now
                    })));
            }
            y += layout::ROW_STEP;
        }
        let loads = [
            ("Auto".to_string(), 0.0),
            ("1 cell".to_string(), size),
            ("2".to_string(), size * 2.0),
            ("3".to_string(), size * 3.0),
        ];
        if let Some(v) = self.world_segments(
            canvas,
            x,
            y,
            w,
            "Load Within",
            &loads,
            world.file.load_distance,
        ) {
            self.out
                .push(Intent::World(WorldAction::Settings(WorldSettings {
                    load_distance: v,
                    ..now
                })));
        }
        y += layout::ROW_STEP;
        let fars = [
            ("Off".to_string(), 0.0),
            ("500 m".to_string(), 500.0),
            ("1 km".to_string(), 1000.0),
            ("2 km".to_string(), 2000.0),
            ("4 km".to_string(), 4000.0),
        ];
        if let Some(v) = self.world_segments(
            canvas,
            x,
            y,
            w,
            "Stand-ins To",
            &fars,
            world.file.far_distance,
        ) {
            self.out
                .push(Intent::World(WorldAction::Settings(WorldSettings {
                    far_distance: v,
                    ..now
                })));
        }
        y += layout::ROW_STEP;
        let budgets = [1.0, 2.0, 4.0, 8.0].map(|v| (format!("{v} ms"), v));
        if let Some(v) = self.world_segments(
            canvas,
            x,
            y,
            w,
            "Placing",
            &budgets,
            world.file.spawn_budget_ms,
        ) {
            self.out
                .push(Intent::World(WorldAction::Settings(WorldSettings {
                    spawn_budget_ms: v,
                    ..now
                })));
        }
        y += layout::ROW_STEP;
        y = self.gfx_note(
            canvas,
            x,
            y,
            w,
            "Auto loads within 1¼ cells. Placing: time per frame",
        );
        y = self.gfx_note(canvas, x, y, w, "for putting a loading cell's things in.");

        // The far stand-ins.
        y = self.gfx_heading(canvas, x, y + 6.0, w, "Stand-ins");
        let bake = Rect::new(x, y, half, 24.0);
        let all = Rect::new(x + half + 6.0, y, half, 24.0);
        if self.row_visible(bake) {
            let style = self.editable_style(ButtonStyle::Normal);
            self.tip(
                bake,
                "Saves, then makes simple far versions of the cells changed since the last bake",
            );
            if self.button(canvas, bake, "Bake Changed", style) && editing {
                self.out.push(Intent::World(WorldAction::Bake(false)));
            }
            self.tip(all, "Saves, then bakes every cell's far version again");
            if self.button(canvas, all, "Bake All", style) && editing {
                self.out.push(Intent::World(WorldAction::Bake(true)));
            }
        }
        y += 32.0;
        y = self.gfx_note(
            canvas,
            x,
            y,
            w,
            "Far cells show these in the game: low-detail ground",
        );
        self.gfx_note(canvas, x, y, w, "and simplified shapes in flat colours.") + 8.0
    }

    /// A labelled row of choices; returns the one clicked (if not the
    /// current one).
    #[allow(clippy::too_many_arguments)]
    fn world_segments(
        &mut self,
        canvas: &mut Canvas,
        x: f32,
        y: f32,
        w: f32,
        label: &str,
        options: &[(String, f32)],
        current: f32,
    ) -> Option<f32> {
        let r = Rect::new(x, y, w, layout::FIELD_H);
        if !self.row_visible(r) {
            return None;
        }
        self.row_label(canvas, x, y, label);
        let area = w - layout::LABEL_W;
        #[allow(clippy::cast_precision_loss)]
        let seg = area / options.len() as f32;
        canvas.fill_rounded(
            x + layout::LABEL_W,
            y,
            area,
            layout::FIELD_H,
            layout::RADIUS,
            color::field(),
        );
        let mut picked = None;
        for (i, (name, value)) in options.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let b = Rect::new(
                x + layout::LABEL_W + seg * i as f32 + 1.0,
                y + 1.0,
                seg - 2.0,
                layout::FIELD_H - 2.0,
            );
            let active = (current - value).abs() < 1e-3;
            let style = if active {
                ButtonStyle::Active
            } else {
                self.editable_style(ButtonStyle::Ghost)
            };
            if self.button(canvas, b, name, style) && !active && self.play == PlayState::Editing {
                picked = Some(*value);
            }
        }
        picked
    }

    /// The Inspector's line on which part of the world an entity is in,
    /// with a button to move it between the main scene and the cells.
    pub(super) fn world_owner_row(
        &mut self,
        canvas: &mut Canvas,
        doc: &Document,
        e: &EntityEntry,
        x: f32,
        y: f32,
        w: f32,
    ) -> f32 {
        let Some(owner) = doc.owner_of(e.id) else {
            return y;
        };
        let r = Rect::new(x, y, w, 22.0);
        if !self.row_visible(r) {
            return y + 28.0;
        }
        let (text, button, tip, action) = match owner {
            Owner::Main => (
                "In the main scene".to_string(),
                "Move Into World",
                "Moves it into the world's cell under it (it then streams with that cell)",
                WorldAction::ToWorld(selection(doc, e.id)),
            ),
            Owner::Cell(c) => (
                format!("In world cell ({}, {})", c.0, c.1),
                "Move to Main Scene",
                "Moves it out of the world into the main scene (always loaded)",
                WorldAction::ToMain(selection(doc, e.id)),
            ),
        };
        canvas.text(x, y + 4.0, layout::SMALL_SIZE, &text, color::text_dim());
        let bw = canvas.measure_text(layout::SMALL_SIZE, button) + 20.0;
        let b = Rect::new(x + w - bw, y, bw, 22.0);
        let hide = owner == Owner::Main && e.data.world_streamer.is_some();
        if !hide {
            let style = self.editable_style(ButtonStyle::Ghost);
            self.tip(b, tip);
            if self.button(canvas, b, button, style) && self.play == PlayState::Editing {
                self.out.push(Intent::World(action));
            }
        }
        y + 28.0
    }
}

/// The scene view's outlines of a world's open cells (bright) and the
/// other cells on the grid beside them (faint), with each open cell's
/// coordinates at its corner.
pub(super) fn draw_cells(canvas: &mut Canvas, doc: &Document, proj: &crate::view::Projector) {
    let Some(world) = doc.world() else {
        return;
    };
    let size = world.file.cell_size;
    let near: Vec<Cell> = world
        .file
        .cells
        .iter()
        .copied()
        .filter(|c| {
            !world.open.contains(c)
                && world
                    .open
                    .iter()
                    .any(|o| (o.0 - c.0).abs() <= 1 && (o.1 - c.1).abs() <= 1)
        })
        .collect();
    let mut faint = color::text_faint();
    faint.apply_opacity(0.6);
    let bright = color::snap_point();
    for (cells, c, width) in [
        (near, faint, 1.0),
        (world.open.iter().copied().collect(), bright, 1.5),
    ] {
        for cell in cells {
            let (lo, hi) = world.file.cell_bounds(cell);
            let corners = [
                Vec3::new(lo.x, 0.05, lo.y),
                Vec3::new(hi.x, 0.05, lo.y),
                Vec3::new(hi.x, 0.05, hi.y),
                Vec3::new(lo.x, 0.05, hi.y),
            ];
            // Short steps, so an edge passing behind the camera still
            // shows the part in front.
            let mut points = Vec::with_capacity(4 * 32 + 1);
            for k in 0..4 {
                let (a, b) = (corners[k], corners[(k + 1) % 4]);
                for s in 0..32 {
                    #[allow(clippy::cast_precision_loss)]
                    points.push(a.lerp(b, s as f32 / 32.0));
                }
            }
            points.push(corners[0]);
            super::world_polyline(canvas, proj, &points, c, width);
            if world.open.contains(&cell) {
                let label = Vec3::new(lo.x + size * 0.02, 0.05, lo.y + size * 0.02);
                if let Some((x, y)) = proj.project(label) {
                    canvas.text(
                        x + 4.0,
                        y + 2.0,
                        layout::SMALL_SIZE,
                        &format!("{}, {}", cell.0, cell.1),
                        bright,
                    );
                }
            }
        }
    }
}

/// The entity and the rest of the selection.
fn selection(doc: &Document, id: u64) -> Vec<u64> {
    let mut ids = doc.selection();
    if !ids.contains(&id) {
        ids.push(id);
    }
    ids
}

fn add_items(cell: Cell) -> Vec<MenuItem> {
    vec![
        MenuItem::new(
            format!("Add Cell ({}, {}) with Ground", cell.0, cell.1),
            "",
            Action::Intent(Intent::World(WorldAction::Add {
                cell,
                terrain: true,
            })),
            true,
        ),
        MenuItem::new(
            "Add Empty Cell",
            "",
            Action::Intent(Intent::World(WorldAction::Add {
                cell,
                terrain: false,
            })),
            true,
        ),
    ]
}

fn cell_items(cell: Cell, open: bool) -> Vec<MenuItem> {
    let toggle = if open {
        MenuItem::new(
            "Close",
            "",
            Action::Intent(Intent::World(WorldAction::Close(cell))),
            true,
        )
    } else {
        MenuItem::new(
            "Open",
            "",
            Action::Intent(Intent::World(WorldAction::Open(cell))),
            true,
        )
    };
    vec![
        toggle,
        MenuItem::new(
            "Open with Neighbours",
            "",
            Action::Intent(Intent::World(WorldAction::OpenAround(cell, 1))),
            true,
        ),
        MenuItem::new(
            "Look at It",
            "",
            Action::Ui(UiAction::FrameCell(cell)),
            true,
        ),
        MenuItem::new(
            "Take Off the Grid",
            "",
            Action::Intent(Intent::World(WorldAction::Remove(cell))),
            true,
        ),
    ]
}

/// `v` metres, short.
fn format_m(v: f32) -> String {
    format!("{v}")
}

/// `text` broken into lines that fit `w`.
fn wrap(canvas: &mut Canvas, text: &str, w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let next = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        if canvas.measure_text(layout::SMALL_SIZE, &next) > w && !line.is_empty() {
            lines.push(std::mem::take(&mut line));
            line = word.to_string();
        } else {
            line = next;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::super::{Layout, Pointer, RightTab};
    use super::*;

    fn click(ui: &mut Ui, c: &mut Canvas, doc: &Document, x: f32, y: f32) -> Vec<Intent> {
        ui.menu = None;
        ui.dialog = None;
        ui.edit = None;
        let press = Pointer {
            x,
            y,
            down: true,
            pressed: true,
            ..Pointer::default()
        };
        let mut out = ui.frame(c, doc, press, None);
        out.extend(ui.frame(
            c,
            doc,
            Pointer {
                x,
                y,
                ..Pointer::default()
            },
            None,
        ));
        out
    }

    /// Clicks down the panel `across` of its width in, from `from` px
    /// below its top for 100 px, until one gives an intent `want` accepts.
    fn find(
        ui: &mut Ui,
        c: &mut Canvas,
        doc: &Document,
        from: f32,
        across: f32,
        want: impl Fn(&Intent) -> bool,
    ) -> Option<Intent> {
        let insp = Layout::compute(1600.0, 950.0).inspector;
        let x = insp.x + insp.w * across;
        for y in ((insp.y + from) as i32..(insp.y + from + 100.0) as i32).step_by(5) {
            #[allow(clippy::cast_precision_loss)]
            let out = click(ui, c, doc, x, y as f32);
            if let Some(i) = out.into_iter().find(|i| want(i)) {
                return Some(i);
            }
        }
        None
    }

    #[test]
    fn the_world_tab_makes_a_world_and_opens_its_cells() {
        let dir = std::env::temp_dir().join(format!("oberon-world-tab-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut c = Canvas::new(1600, 950);
        let mut doc = Document::new();
        doc.save(Some(&dir.join("land.scene.ron"))).unwrap();
        let mut ui = Ui::new();
        ui.right_tab = RightTab::World;
        ui.frame(&mut c, &doc, Pointer::default(), None);
        let make = find(&mut ui, &mut c, &doc, 60.0, 0.5, |i| {
            *i == Intent::World(WorldAction::Make)
        });
        assert!(make.is_some(), "the Make a World button");
        doc.make_world().unwrap();
        doc.add_cell((0, 0), true).unwrap();
        // The open cell closes on a click; then it opens again.
        let close = find(&mut ui, &mut c, &doc, 40.0, 0.5, |i| {
            *i == Intent::World(WorldAction::Close((0, 0)))
        });
        assert!(close.is_some(), "a click closes the open cell");
        doc.close_cell((0, 0));
        let open = find(&mut ui, &mut c, &doc, 40.0, 0.5, |i| {
            *i == Intent::World(WorldAction::Open((0, 0)))
        });
        assert!(open.is_some(), "a click opens it");
        let settings = find(
            &mut ui,
            &mut c,
            &doc,
            240.0,
            0.75,
            |i| matches!(i, Intent::World(WorldAction::Settings(s)) if (s.far_distance - 2000.0).abs() < 1e-3),
        );
        assert!(settings.is_some(), "the stand-in distance choices");
        assert!(find(&mut ui, &mut c, &doc, 360.0, 0.25, |i| {
            *i == Intent::World(WorldAction::Bake(false))
        })
        .is_some());
        // The Inspector says where an entity is and moves it.
        doc.open_cell((0, 0)).unwrap();
        let ground = doc
            .entities
            .iter()
            .find(|e| e.name() == "Ground 0 0")
            .unwrap()
            .id;
        doc.select(Some(ground));
        ui.right_tab = RightTab::Inspector;
        let out = find(&mut ui, &mut c, &doc, 40.0, 0.75, |i| {
            matches!(i, Intent::World(WorldAction::ToMain(_)))
        });
        assert_eq!(out, Some(Intent::World(WorldAction::ToMain(vec![ground]))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
