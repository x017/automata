//! The tile tools (I1a): Brush, Rectangle, Line, Fill and Select in the
//! 2D view, the picker (Alt-click), flipped and rotated tiles, and copying,
//! moving and pasting regions, and stamps (saved selections painted as
//! one).
//!
//! They're on while a tile (or Erase) is picked in the Tilemap section's
//! palette and the map is selected. The single-tile Brush paints through
//! the shared brush ([`super::brush`]); every other tool, and the Brush
//! holding a pattern, works on cells here and sends one
//! [`Intent::EditTiles`] per action (a pattern stroke's dabs coalesce into
//! one undo step).

use std::time::{Duration, Instant};

use automata_scene::{tile_value, TileOrientation, TilePattern};
use glam::Vec3;

use super::{ButtonStyle, CursorHint, Intent, Rect, Ui};
use crate::canvas::Canvas;
use crate::doc::{BrushTool, Document, EntityEntry};
use crate::theme::{color, layout};
use crate::tiles::{self, StampFile, TileEdit, TilePaint};
use crate::view::Projector;

/// How often the stamp list is read from the project again.
const STAMPS_EVERY: Duration = Duration::from_secs(2);

/// The most cells a preview outlines one by one.
const PREVIEW_CELLS: usize = 512;

/// A tile tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TileTool {
    /// Paints where you drag (the picked tile, or a stamp).
    #[default]
    Brush,
    /// Fills the rectangle you drag out.
    Rect,
    /// Paints a straight line of cells.
    Line,
    /// Fills the cells joined to the one clicked that hold the same tile.
    Fill,
    /// Selects a region to copy, cut, move, clear or save as a stamp.
    Select,
}

impl TileTool {
    /// In toolbar order.
    pub const ALL: [Self; 5] = [
        Self::Brush,
        Self::Rect,
        Self::Line,
        Self::Fill,
        Self::Select,
    ];

    /// Its button label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Brush => "Brush",
            Self::Rect => "Rect",
            Self::Line => "Line",
            Self::Fill => "Fill",
            Self::Select => "Select",
        }
    }

    /// Its tooltip (with the shortcut).
    #[must_use]
    pub fn tip(self) -> &'static str {
        match self {
            Self::Brush => "Brush: paint where you drag  (B)",
            Self::Rect => "Rectangle: drag out a filled rectangle  (R)",
            Self::Line => "Line: drag a straight line of cells  (L)",
            Self::Fill => "Fill: click to fill the cells joined to it that hold the same tile  (F)",
            Self::Select => {
                "Select: drag a region, then copy (Ctrl+C), cut (Ctrl+X), clear (Delete), \
                 drag it to move it, or save it as a stamp  (S)"
            }
        }
    }
}

/// A selected region of a map, `lo`..=`hi` in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileSelection {
    /// The map's entity.
    pub id: u64,
    /// The bottom-left cell.
    pub lo: (i64, i64),
    /// The top-right cell.
    pub hi: (i64, i64),
}

impl TileSelection {
    /// The region between two corner cells (either order).
    #[must_use]
    pub fn new(id: u64, a: (i64, i64), b: (i64, i64)) -> Self {
        Self {
            id,
            lo: (a.0.min(b.0), a.1.min(b.1)),
            hi: (a.0.max(b.0), a.1.max(b.1)),
        }
    }

    /// Whether `cell` is in it.
    #[must_use]
    pub fn contains(&self, cell: (i64, i64)) -> bool {
        (self.lo.0..=self.hi.0).contains(&cell.0) && (self.lo.1..=self.hi.1).contains(&cell.1)
    }

    /// Moved by `by` cells.
    #[must_use]
    pub fn moved(self, by: (i64, i64)) -> Self {
        Self {
            id: self.id,
            lo: (self.lo.0 + by.0, self.lo.1 + by.1),
            hi: (self.hi.0 + by.0, self.hi.1 + by.1),
        }
    }

    /// Its size in cells.
    #[must_use]
    pub fn size(&self) -> (i64, i64) {
        (self.hi.0 - self.lo.0 + 1, self.hi.1 - self.lo.1 + 1)
    }
}

/// A pattern the Brush paints instead of one tile: a stamp or what was
/// copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternBrush {
    /// What it's called (a stamp's name, or "Clipboard").
    pub name: String,
    /// The cells.
    pub pattern: TilePattern,
}

/// What a press in the view is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TileDrag {
    /// Rectangle, Line or Select: from the pressed cell.
    Span { id: u64, start: (i64, i64) },
    /// Moving the selected tiles, grabbed at `grab`.
    Move {
        grab: (i64, i64),
        sel: TileSelection,
    },
    /// A pattern stroke: the pattern repeats from `anchor`.
    Stroke {
        id: u64,
        anchor: (i64, i64),
        last: (i64, i64),
    },
}

/// A tile tool shortcut (see [`Ui::tile_key`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileKey {
    /// Switch tools (B, R, L, F, S).
    Tool(TileTool),
    /// Turn what's painted: rotate (Z), flip left-right (X) or top-bottom (Y).
    Turn(TileOrientation),
    /// Copy the selection (Ctrl+C).
    Copy,
    /// Cut it (Ctrl+X).
    Cut,
    /// Paint what was copied (Ctrl+V).
    Paste,
    /// Empty the selection (Delete).
    Delete,
    /// Drop the pattern, else the selection, else the tool (Escape).
    Escape,
}

/// The tile tools' state.
#[derive(Debug, Clone, Default)]
pub struct TileTools {
    /// The tool in use.
    pub tool: TileTool,
    /// How the picked tile is turned when painted.
    pub turn: TileOrientation,
    /// A stamp or the clipboard the Brush paints instead of one tile.
    pub pattern: Option<PatternBrush>,
    /// The selected region.
    pub selection: Option<TileSelection>,
    /// What Copy and Cut took.
    pub clipboard: Option<TilePattern>,
    drag: Option<TileDrag>,
    /// The project's stamps.
    pub stamps: Vec<StampFile>,
    stamps_read: Option<Instant>,
}

impl TileTools {
    /// Reads the stamp list again on next use (after saving one).
    pub fn reread_stamps(&mut self) {
        self.stamps_read = None;
    }
}

impl Ui {
    /// The tilemap the tile tools work on: when a tile (or Erase) is
    /// picked and the map is selected in the scene being edited.
    #[must_use]
    pub fn tile_target(&self, doc: &Document) -> Option<u64> {
        self.brush.tool.filter(|t| t.is_tile())?;
        self.brush_target(doc)
    }

    /// Whether the press is the tile tools' own (anything but the plain
    /// one-tile Brush, which paints through the shared brush).
    #[must_use]
    pub fn tile_drag_owns(&self) -> bool {
        self.tiles.tool != TileTool::Brush || self.tiles.pattern.is_some()
    }

    /// The picked cell value, turned (auto-tiles and Erase aren't).
    #[must_use]
    pub fn tile_value(&self) -> i32 {
        match self.brush.tool {
            Some(BrushTool::Tile(v)) => self.tiles.turn.apply(v),
            _ => 0,
        }
    }

    /// What the tools paint with.
    #[must_use]
    pub fn tile_paint(&self) -> TilePaint {
        match &self.tiles.pattern {
            Some(p) => TilePaint::Pattern(p.pattern.clone()),
            None => TilePaint::Value(self.tile_value()),
        }
    }

    /// Switches tools.
    pub fn set_tile_tool(&mut self, tool: TileTool) {
        self.tiles.tool = tool;
        self.tiles.drag = None;
        if tool == TileTool::Select {
            self.tiles.pattern = None;
        }
    }

    /// Turns what's painted: the picked tile, or the whole pattern.
    pub fn turn_tiles(&mut self, turn: TileOrientation) {
        if let Some(p) = &mut self.tiles.pattern {
            p.pattern = p.pattern.turned(turn);
        } else {
            self.tiles.turn = self.tiles.turn.then(turn);
        }
    }

    /// The picker: picks the tile in `cell` of map `id` (turned as it
    /// is there), or Erase for an empty cell.
    pub fn pick_tile_from(&mut self, doc: &Document, id: u64, cell: (i64, i64)) {
        let Some(map) = doc
            .index_of(id)
            .and_then(|i| doc.entities[i].data.tilemap.as_ref())
        else {
            return;
        };
        let v = map.get(cell.0, cell.1);
        self.brush.tool = Some(BrushTool::Tile(tile_value(v)));
        self.tiles.turn = TileOrientation::of(v);
        self.tiles.pattern = None;
        if self.tiles.tool == TileTool::Select {
            self.tiles.tool = TileTool::Brush;
        }
    }

    /// The selection on map `id`, if it has one.
    fn selection_on(&self, id: u64) -> Option<TileSelection> {
        self.tiles.selection.filter(|s| s.id == id)
    }

    /// A tile tool shortcut on map `id`; returns the edit it makes.
    pub fn tile_key(&mut self, doc: &Document, id: u64, key: TileKey) -> Option<Intent> {
        match key {
            TileKey::Tool(tool) => {
                self.set_tile_tool(tool);
                None
            }
            TileKey::Turn(turn) => {
                self.turn_tiles(turn);
                None
            }
            TileKey::Copy => {
                self.copy_tiles(doc, id);
                None
            }
            TileKey::Cut => {
                self.copy_tiles(doc, id);
                self.clear_tiles(id)
            }
            TileKey::Delete => self.clear_tiles(id),
            TileKey::Paste => {
                self.paste_tiles();
                None
            }
            TileKey::Escape => {
                if self.tiles.pattern.take().is_none() && self.tiles.selection.take().is_none() {
                    self.brush.tool = None;
                }
                None
            }
        }
    }

    /// Copies the selection on map `id` to the tile clipboard.
    fn copy_tiles(&mut self, doc: &Document, id: u64) {
        let Some(sel) = self.selection_on(id) else {
            return;
        };
        let Some(map) = doc
            .index_of(id)
            .and_then(|i| doc.entities[i].data.tilemap.as_ref())
        else {
            return;
        };
        let pattern = map.region(sel.lo, sel.hi);
        let (w, h) = sel.size();
        self.log(
            super::LogLevel::Info,
            format!("Copied {w} × {h} cells: Ctrl+V paints them"),
        );
        self.tiles.clipboard = Some(pattern);
    }

    /// Empties the selection on map `id`.
    fn clear_tiles(&mut self, id: u64) -> Option<Intent> {
        let sel = self.selection_on(id)?;
        let mut cells = Vec::new();
        for y in sel.lo.1..=sel.hi.1 {
            for x in sel.lo.0..=sel.hi.0 {
                cells.push((x, y));
            }
        }
        Some(Intent::EditTiles {
            id,
            edit: TileEdit::Paint {
                cells,
                paint: TilePaint::Value(0),
                anchor: sel.lo,
            },
            gesture: false,
        })
    }

    /// The Brush takes what was copied (click to paint it).
    fn paste_tiles(&mut self) {
        let Some(pattern) = self.tiles.clipboard.clone() else {
            self.log(
                super::LogLevel::Info,
                "Nothing copied yet: select cells (S) and press Ctrl+C",
            );
            return;
        };
        self.tiles.pattern = Some(PatternBrush {
            name: "Clipboard".into(),
            pattern,
        });
        self.tiles.tool = TileTool::Brush;
    }

    /// Paints with a stamp (or stops, if it's the one in use).
    fn pick_stamp(&mut self, stamp: &StampFile) {
        if self
            .tiles
            .pattern
            .as_ref()
            .is_some_and(|p| p.name == stamp.name)
        {
            self.tiles.pattern = None;
            return;
        }
        self.tiles.pattern = Some(PatternBrush {
            name: stamp.name.clone(),
            pattern: stamp.stamp.pattern(),
        });
        if matches!(self.tiles.tool, TileTool::Select | TileTool::Fill) {
            self.tiles.tool = TileTool::Brush;
        }
    }

    /// A press in the view on map `id` (the cell under the cursor is
    /// `self.brush.tile_cell`): starts the tool's action.
    pub(super) fn tile_press(&mut self, doc: &Document, id: u64) {
        let Some(cell) = self.brush.tile_cell else {
            return;
        };
        self.tiles.drag = None;
        match self.tiles.tool {
            TileTool::Brush => {
                let Some(p) = self.tiles.pattern.as_ref().map(|p| p.pattern.clone()) else {
                    return;
                };
                let (cells, corner) = tiles::footprint(cell, &p);
                self.out.push(Intent::EditTiles {
                    id,
                    edit: TileEdit::Paint {
                        cells,
                        paint: TilePaint::Pattern(p),
                        anchor: corner,
                    },
                    gesture: true,
                });
                self.tiles.drag = Some(TileDrag::Stroke {
                    id,
                    anchor: corner,
                    last: cell,
                });
            }
            TileTool::Rect | TileTool::Line => {
                self.tiles.drag = Some(TileDrag::Span { id, start: cell });
            }
            TileTool::Fill => {
                let Some(map) = doc
                    .index_of(id)
                    .and_then(|i| doc.entities[i].data.tilemap.as_ref())
                else {
                    return;
                };
                let cells = map.flood_region(cell);
                if !cells.is_empty() {
                    self.out.push(Intent::EditTiles {
                        id,
                        edit: TileEdit::Paint {
                            cells,
                            paint: self.tile_paint(),
                            anchor: cell,
                        },
                        gesture: false,
                    });
                }
            }
            TileTool::Select => {
                if let Some(sel) = self.selection_on(id).filter(|s| s.contains(cell)) {
                    self.tiles.drag = Some(TileDrag::Move { grab: cell, sel });
                } else {
                    self.tiles.selection = Some(TileSelection::new(id, cell, cell));
                    self.tiles.drag = Some(TileDrag::Span { id, start: cell });
                }
            }
        }
    }

    /// The press held (and maybe moved): a stroke paints on, a selection
    /// grows.
    pub(super) fn tile_hold(&mut self) {
        let Some(cell) = self.brush.tile_cell else {
            return;
        };
        match self.tiles.drag {
            Some(TileDrag::Stroke { id, anchor, last }) if last != cell => {
                let Some(p) = self.tiles.pattern.as_ref().map(|p| p.pattern.clone()) else {
                    return;
                };
                // Every cell between, so a quick drag leaves no gaps.
                let mut cells = Vec::new();
                for c in tiles::line_cells(last, cell).into_iter().skip(1) {
                    cells.extend(tiles::footprint(c, &p).0);
                }
                cells.sort_unstable();
                cells.dedup();
                self.out.push(Intent::EditTiles {
                    id,
                    edit: TileEdit::Paint {
                        cells,
                        paint: TilePaint::Pattern(p),
                        anchor,
                    },
                    gesture: true,
                });
                self.tiles.drag = Some(TileDrag::Stroke {
                    id,
                    anchor,
                    last: cell,
                });
            }
            Some(TileDrag::Span { id, start }) if self.tiles.tool == TileTool::Select => {
                self.tiles.selection = Some(TileSelection::new(id, start, cell));
            }
            Some(TileDrag::Move { .. }) => self.cursor = CursorHint::Grabbing,
            _ => {}
        }
    }

    /// The press let go: a rectangle or line is painted, a move lands.
    pub(super) fn tile_release(&mut self, doc: &Document) {
        let drag = self.tiles.drag.take();
        let cell = self.brush.tile_cell;
        match (drag, cell) {
            (Some(TileDrag::Stroke { .. }), _) => self.out.push(Intent::EndGesture),
            (Some(TileDrag::Span { id, start }), Some(end)) => {
                let Some(map) = doc
                    .index_of(id)
                    .and_then(|i| doc.entities[i].data.tilemap.as_ref())
                else {
                    return;
                };
                let (cells, anchor) = match self.tiles.tool {
                    TileTool::Rect => (
                        tiles::rect_cells(map, start, end),
                        (start.0.min(end.0), start.1.min(end.1)),
                    ),
                    TileTool::Line => (tiles::line_cells(start, end), start),
                    _ => return,
                };
                self.out.push(Intent::EditTiles {
                    id,
                    edit: TileEdit::Paint {
                        cells,
                        paint: self.tile_paint(),
                        anchor,
                    },
                    gesture: false,
                });
            }
            (Some(TileDrag::Move { grab, sel }), Some(end)) => {
                let by = (end.0 - grab.0, end.1 - grab.1);
                if by != (0, 0) {
                    self.out.push(Intent::EditTiles {
                        id: sel.id,
                        edit: TileEdit::Move {
                            from: sel.lo,
                            to: sel.hi,
                            by,
                        },
                        gesture: false,
                    });
                    self.tiles.selection = Some(sel.moved(by));
                }
            }
            _ => {}
        }
    }

    /// Whether a tile tool press is under way.
    #[must_use]
    pub fn tile_dragging(&self) -> bool {
        self.tiles.drag.is_some()
    }

    /// Outlines what the tool will do and the selection, on map `id`.
    pub(super) fn draw_tile_overlay(
        &self,
        canvas: &mut Canvas,
        proj: &Projector,
        doc: &Document,
        id: u64,
        hovering: bool,
    ) {
        let Some(e) = doc.index_of(id).map(|i| &doc.entities[i]) else {
            return;
        };
        let accent = color::accent();
        let erase = self.tiles.pattern.is_none() && self.tile_value() == 0;
        let paint = if erase { color::danger() } else { accent };
        if let Some(sel) = self.selection_on(id) {
            let shown = match (self.tiles.drag, self.brush.tile_cell) {
                (Some(TileDrag::Move { grab, sel }), Some(c)) => {
                    sel.moved((c.0 - grab.0, c.1 - grab.1))
                }
                _ => sel,
            };
            outline_cells(canvas, proj, doc, e, shown.lo, shown.hi, accent, true);
        }
        let Some(cell) = self.brush.tile_cell else {
            return;
        };
        match (self.tiles.drag, self.tiles.tool) {
            (Some(TileDrag::Span { start, .. }), TileTool::Rect) => {
                outline_cells(canvas, proj, doc, e, start, cell, paint, true);
            }
            (Some(TileDrag::Span { start, .. }), TileTool::Line) => {
                for c in tiles::line_cells(start, cell)
                    .into_iter()
                    .take(PREVIEW_CELLS)
                {
                    outline_cells(canvas, proj, doc, e, c, c, paint, false);
                }
            }
            (None | Some(TileDrag::Stroke { .. }), _) if hovering => {
                if let (Some(p), TileTool::Brush) = (&self.tiles.pattern, self.tiles.tool) {
                    let (hx, hy) = p.pattern.handle();
                    let lo = (cell.0 - hx, cell.1 - hy);
                    let hi = (
                        lo.0 + i64::from(p.pattern.width) - 1,
                        lo.1 + i64::from(p.pattern.height) - 1,
                    );
                    outline_cells(canvas, proj, doc, e, lo, hi, paint, false);
                } else if self.tiles.tool != TileTool::Brush {
                    outline_cells(canvas, proj, doc, e, cell, cell, paint, false);
                }
            }
            _ => {}
        }
    }

    /// The Tilemap section's tool rows: the tools, the turn, the
    /// selection's actions and the project's stamps for this tileset.
    pub(super) fn tile_tool_rows(
        &mut self,
        canvas: &mut Canvas,
        doc: &Document,
        x: f32,
        mut y: f32,
        w: f32,
        e: &EntityEntry,
    ) -> f32 {
        let Some(map) = e.data.tilemap.as_ref() else {
            return y;
        };
        let editing = self.play == super::PlayState::Editing;
        let on = self.brush.tool.is_some_and(BrushTool::is_tile);
        // The tools.
        let r = Rect::new(x, y, w, layout::FIELD_H);
        if self.row_visible(r) {
            self.row_label(canvas, x, y, "Tool");
            let bx = x + layout::LABEL_W;
            let n = TileTool::ALL.len() as f32;
            let bw = (w - layout::LABEL_W - 3.0 * (n - 1.0)) / n;
            for (i, tool) in TileTool::ALL.into_iter().enumerate() {
                let b = Rect::new(bx + i as f32 * (bw + 3.0), y, bw, layout::FIELD_H);
                let style = if on && self.tiles.tool == tool {
                    ButtonStyle::Active
                } else {
                    self.editable_style(ButtonStyle::Normal)
                };
                self.tip(b, tool.tip());
                if self.button(canvas, b, tool.label(), style) && editing {
                    if !on {
                        // A tool without a tile picked starts with the first.
                        self.brush.tool = Some(BrushTool::Tile(1));
                    }
                    self.set_tile_tool(tool);
                }
            }
        }
        y += layout::ROW_STEP;
        // The turn of what's painted.
        let r = Rect::new(x, y, w, layout::FIELD_H);
        if self.row_visible(r) {
            self.row_label(canvas, x, y, "Turn");
            let bx = x + layout::LABEL_W;
            let bw = (w - layout::LABEL_W - 6.0) / 3.0;
            let turn = self.tiles.turn;
            for (i, (label, t, lit, tip)) in [
                (
                    "↻ 90°",
                    TileOrientation::ROTATE_CW,
                    turn.rotate,
                    "Turn the tile (or stamp) a quarter turn clockwise  (Z)",
                ),
                (
                    "⇆ Flip X",
                    TileOrientation::FLIP_X,
                    turn.flip_x,
                    "Mirror it left to right  (X)",
                ),
                (
                    "⇅ Flip Y",
                    TileOrientation::FLIP_Y,
                    turn.flip_y,
                    "Mirror it top to bottom  (Y)",
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let b = Rect::new(bx + i as f32 * (bw + 3.0), y, bw, layout::FIELD_H);
                let style = if lit && self.tiles.pattern.is_none() {
                    ButtonStyle::Active
                } else {
                    self.editable_style(ButtonStyle::Normal)
                };
                self.tip(b, tip);
                if self.button(canvas, b, label, style) && editing {
                    self.turn_tiles(t);
                }
            }
        }
        y += layout::ROW_STEP;
        if matches!(self.brush.tool, Some(BrushTool::Tile(v)) if v < 0)
            && self.tiles.pattern.is_none()
            && !self.tiles.turn.is_none()
        {
            y = self.dim_lines(
                canvas,
                x,
                y,
                w,
                &["Auto-tiles pick their own tiles: they aren't turned."],
            );
        }
        // The selection.
        if let Some(sel) = self.selection_on(e.id) {
            let (sw, sh) = sel.size();
            let r = Rect::new(x, y, w, layout::FIELD_H);
            if self.row_visible(r) {
                self.row_label(canvas, x, y, &format!("{sw} × {sh}"));
                let bx = x + layout::LABEL_W;
                let bw = (w - layout::LABEL_W - 9.0) / 4.0;
                let style = self.editable_style(ButtonStyle::Normal);
                let buttons = [
                    ("Copy", "Copy the selected cells  (Ctrl+C)", TileKey::Copy),
                    ("Cut", "Copy them and empty them  (Ctrl+X)", TileKey::Cut),
                    (
                        "Clear",
                        "Empty the selected cells  (Delete)",
                        TileKey::Delete,
                    ),
                ];
                for (i, (label, tip, key)) in buttons.into_iter().enumerate() {
                    let b = Rect::new(bx + i as f32 * (bw + 3.0), y, bw, layout::FIELD_H);
                    self.tip(b, tip);
                    if self.button(canvas, b, label, style) && editing {
                        if let Some(intent) = self.tile_key(doc, e.id, key) {
                            self.out.push(intent);
                        }
                    }
                }
                let b = Rect::new(bx + 3.0 * (bw + 3.0), y, bw, layout::FIELD_H);
                self.tip(
                    b,
                    "Save the selected cells as a stamp (stamps/ in the project) to paint as one",
                );
                if self.button(canvas, b, "Stamp", style) && editing {
                    self.out.push(Intent::SaveStamp { id: e.id });
                }
            }
            y += layout::ROW_STEP;
        }
        // The pattern in use.
        if let Some(p) = &self.tiles.pattern {
            let line = format!(
                "Painting \"{}\" ({} × {}) · Esc to go back to one tile",
                p.name, p.pattern.width, p.pattern.height
            );
            y = self.dim_lines(canvas, x, y, w, &[line.as_str()]);
        }
        // The project's stamps for this tileset.
        self.refresh_stamps();
        let tileset = tiles::project_tileset(&self.project_root, &doc.base_dir(), &map.tileset);
        let stamps: Vec<StampFile> = self
            .tiles
            .stamps
            .iter()
            .filter(|s| s.stamp.tileset == tileset)
            .cloned()
            .collect();
        if !stamps.is_empty() {
            let r = Rect::new(x, y, w, 18.0);
            if self.row_visible(r) {
                canvas.text_in(
                    crate::canvas::Face::Medium,
                    x,
                    y + 2.0,
                    layout::FONT_SIZE,
                    "Stamps",
                    color::text(),
                );
            }
            y += 22.0;
            let per_row = 2usize;
            let bw = (w - 4.0) / per_row as f32;
            for (i, stamp) in stamps.iter().enumerate() {
                let (col, row) = (i % per_row, i / per_row);
                let b = Rect::new(
                    x + col as f32 * (bw + 4.0),
                    y + row as f32 * (layout::FIELD_H + 4.0),
                    bw,
                    layout::FIELD_H,
                );
                if !self.row_visible(b) {
                    continue;
                }
                let active = self
                    .tiles
                    .pattern
                    .as_ref()
                    .is_some_and(|p| p.name == stamp.name);
                let style = if active {
                    ButtonStyle::Active
                } else {
                    self.editable_style(ButtonStyle::Normal)
                };
                let label = format!(
                    "{} {}×{}",
                    stamp.name, stamp.stamp.width, stamp.stamp.height
                );
                self.tip(b, "Paint with this stamp (Z, X and Y turn it)");
                if self.button(canvas, b, &label, style) && editing {
                    if !on {
                        self.brush.tool = Some(BrushTool::Tile(1));
                    }
                    self.pick_stamp(stamp);
                }
            }
            y += stamps.len().div_ceil(per_row) as f32 * (layout::FIELD_H + 4.0) + 2.0;
        }
        y
    }

    /// Reads the project's stamps again when it's been a while.
    fn refresh_stamps(&mut self) {
        if self
            .tiles
            .stamps_read
            .is_some_and(|t| t.elapsed() < STAMPS_EVERY)
        {
            return;
        }
        self.tiles.stamps = tiles::list_stamps(&self.project_root);
        self.tiles.stamps_read = Some(Instant::now());
    }

    /// The floating toolbar's tile tools (in place of Move, Rotate and
    /// Scale while they're on).
    pub(super) fn tile_tool_group(&mut self, canvas: &mut Canvas, g: Rect) {
        let mut x = g.x + 2.0;
        for tool in TileTool::ALL {
            let bw = canvas.measure_text(layout::FONT_SIZE, tool.label()) + 24.0;
            let r = Rect::new(x, g.y + 2.0, bw, g.h - 4.0);
            let on = self.tiles.tool == tool;
            if on || self.hot(r) {
                let bg = if on { color::select() } else { color::hover() };
                canvas.fill_rounded(r.x, r.y, r.w, r.h, layout::RADIUS, bg);
            }
            if !on && self.hot(r) {
                self.cursor = CursorHint::Pointer;
            }
            canvas.text(
                r.x + 12.0,
                r.y + (r.h - layout::FONT_SIZE) / 2.0 - 1.0,
                layout::FONT_SIZE,
                tool.label(),
                if on { color::text() } else { color::text_dim() },
            );
            if self.hot(r) && self.p.pressed {
                self.set_tile_tool(tool);
            }
            self.tip(r, tool.tip());
            x += bw;
        }
    }

    /// The floating toolbar's width with the tile tools in it.
    pub(super) fn tile_tool_group_width(canvas: &mut Canvas) -> f32 {
        TileTool::ALL
            .iter()
            .map(|t| canvas.measure_text(layout::FONT_SIZE, t.label()) + 24.0)
            .sum::<f32>()
            + 4.0
    }
}

/// Outlines cells `a`..=`b` of entity `e`'s map (filled faintly with
/// `fill`).
#[allow(clippy::too_many_arguments)]
fn outline_cells(
    canvas: &mut Canvas,
    proj: &Projector,
    doc: &Document,
    e: &EntityEntry,
    a: (i64, i64),
    b: (i64, i64),
    c: tiny_skia::Color,
    fill: bool,
) {
    let Some(map) = e.data.tilemap.as_ref() else {
        return;
    };
    let Some(model) = doc.world_matrix(e) else {
        return;
    };
    let s = map.tile_size;
    #[allow(clippy::cast_precision_loss)] // cell indices are small
    let (x0, y0, x1, y1) = (
        a.0.min(b.0) as f32 * s,
        a.1.min(b.1) as f32 * s,
        (a.0.max(b.0) + 1) as f32 * s,
        (a.1.max(b.1) + 1) as f32 * s,
    );
    let pts: Vec<(f32, f32)> = [(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]
        .iter()
        .filter_map(|&(x, y)| proj.project(model.transform_point3(Vec3::new(x, y, 0.0))))
        .collect();
    if pts.len() < 5 {
        return;
    }
    if fill {
        let mut f = c;
        f.apply_opacity(0.12);
        canvas.fill_polygon(&pts[..4], f);
    }
    canvas.polyline(&pts, c, 1.5);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::CreateKind;

    fn map_ui() -> (Ui, Document, u64) {
        let mut ui = Ui::new();
        let mut doc = Document::new();
        let id = doc.create(CreateKind::Tilemap);
        doc.selected = Some(id);
        // An empty map (a new one has a floor).
        let i = doc.index_of(id).unwrap();
        doc.entities[i].data.tilemap.as_mut().unwrap().cells.fill(0);
        ui.pick_tile(BrushTool::Tile(3));
        (ui, doc, id)
    }

    fn apply(doc: &mut Document, ui: &mut Ui) {
        for intent in std::mem::take(&mut ui.out) {
            match intent {
                Intent::EditTiles { id, edit, gesture } => {
                    doc.edit_tiles(id, &edit, gesture);
                }
                Intent::EndGesture => doc.end_gesture(),
                _ => {}
            }
        }
    }

    fn cells(doc: &Document, id: u64) -> automata_scene::Tilemap {
        doc.entities[doc.index_of(id).unwrap()]
            .data
            .tilemap
            .clone()
            .unwrap()
    }

    fn drag(ui: &mut Ui, doc: &mut Document, id: u64, path: &[(i64, i64)]) {
        ui.brush.tile_cell = path.first().copied();
        ui.tile_press(doc, id);
        for &c in &path[1..] {
            ui.brush.tile_cell = Some(c);
            ui.tile_hold();
        }
        ui.tile_release(doc);
        apply(doc, ui);
    }

    #[test]
    fn rectangles_and_lines_paint_the_turned_tile_in_one_undo_step() {
        let (mut ui, mut doc, id) = map_ui();
        assert_eq!(ui.tile_target(&doc), Some(id));
        ui.tile_key(&doc, id, TileKey::Tool(TileTool::Rect));
        ui.tile_key(&doc, id, TileKey::Turn(TileOrientation::FLIP_X));
        drag(&mut ui, &mut doc, id, &[(1, 1), (2, 1), (3, 2)]);
        let m = cells(&doc, id);
        let turned = TileOrientation::FLIP_X.apply(3);
        assert_eq!(m.cells.iter().filter(|&&c| c == turned).count(), 6, "3 × 2");
        assert_eq!(m.tile_at(3, 2), Some(2));
        doc.undo();
        assert!(cells(&doc, id).cells.iter().all(|&c| c == 0), "one step");
        ui.set_tile_tool(TileTool::Line);
        drag(&mut ui, &mut doc, id, &[(0, 0), (4, 4)]);
        assert_eq!(cells(&doc, id).cells.iter().filter(|&&c| c != 0).count(), 5);
    }

    #[test]
    fn fill_covers_the_matching_region_and_the_picker_takes_the_turned_tile() {
        let (mut ui, mut doc, id) = map_ui();
        ui.set_tile_tool(TileTool::Fill);
        ui.turn_tiles(TileOrientation::ROTATE_CW);
        drag(&mut ui, &mut doc, id, &[(0, 0)]);
        let m = cells(&doc, id);
        assert!(m
            .cells
            .iter()
            .all(|&c| c == TileOrientation::ROTATE_CW.apply(3)));
        ui.brush.tool = Some(BrushTool::Tile(0));
        ui.turn_tiles(TileOrientation::ROTATE_CW);
        ui.pick_tile_from(&doc, id, (5, 5));
        assert_eq!(ui.brush.tool, Some(BrushTool::Tile(3)));
        assert_eq!(ui.tiles.turn, TileOrientation::ROTATE_CW);
        assert_eq!(ui.tile_value(), TileOrientation::ROTATE_CW.apply(3));
    }

    #[test]
    fn selections_copy_paste_move_and_clear() {
        let (mut ui, mut doc, id) = map_ui();
        ui.set_tile_tool(TileTool::Rect);
        drag(&mut ui, &mut doc, id, &[(0, 0), (1, 0)]);
        ui.set_tile_tool(TileTool::Select);
        drag(&mut ui, &mut doc, id, &[(0, 0), (1, 1)]);
        assert_eq!(
            ui.tiles.selection,
            Some(TileSelection::new(id, (0, 0), (1, 1)))
        );
        // Copy, paste: the Brush paints the 2 × 2 (its empty top row
        // leaves cells alone), held by its bottom-left middle.
        ui.tile_key(&doc, id, TileKey::Copy);
        ui.tile_key(&doc, id, TileKey::Paste);
        assert_eq!(ui.tiles.tool, TileTool::Brush);
        assert!(ui.tile_drag_owns());
        drag(&mut ui, &mut doc, id, &[(5, 5)]);
        let m = cells(&doc, id);
        assert_eq!((m.get(5, 5), m.get(6, 5), m.get(5, 6)), (3, 3, 0));
        // Move the selection's tiles up three rows.
        ui.set_tile_tool(TileTool::Select);
        drag(&mut ui, &mut doc, id, &[(0, 0), (0, 3)]);
        let m = cells(&doc, id);
        assert_eq!((m.get(0, 0), m.get(0, 3), m.get(1, 3)), (0, 3, 3));
        assert_eq!(
            ui.tiles.selection.unwrap().lo,
            (0, 3),
            "the selection moved along"
        );
        // Cut empties it.
        if let Some(i) = ui.tile_key(&doc, id, TileKey::Cut) {
            ui.out.push(i);
        }
        apply(&mut doc, &mut ui);
        assert_eq!(cells(&doc, id).get(0, 3), 0);
        assert!(ui.tiles.clipboard.is_some());
        // Escape drops the selection, then the tool.
        ui.tile_key(&doc, id, TileKey::Escape);
        assert_eq!(ui.tiles.selection, None);
        ui.tile_key(&doc, id, TileKey::Escape);
        assert_eq!(ui.brush.tool, None);
    }

    #[test]
    fn pattern_strokes_repeat_seamlessly_and_undo_as_one() {
        let (mut ui, mut doc, id) = map_ui();
        ui.tiles.pattern = Some(PatternBrush {
            name: "stripes".into(),
            pattern: TilePattern::from_rows(&[vec![1, 2]]),
        });
        drag(&mut ui, &mut doc, id, &[(0, 0), (3, 0)]);
        let m = cells(&doc, id);
        assert_eq!(&m.cells[..5], &[1, 2, 1, 2, 1]);
        ui.turn_tiles(TileOrientation::ROTATE_CW);
        let p = &ui.tiles.pattern.as_ref().unwrap().pattern;
        assert_eq!((p.width, p.height), (1, 2), "the pattern turned as a whole");
        doc.undo();
        assert!(
            cells(&doc, id).cells.iter().all(|&c| c == 0),
            "the stroke is one step"
        );
    }
}
