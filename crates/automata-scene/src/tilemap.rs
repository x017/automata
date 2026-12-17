//! Tilemaps: a grid of tiles cut from one tileset image, painted cell by
//! cell, drawn as 2D sprites and (optionally) solid for 2D physics.
//!
//! The grid starts at the entity's position (the bottom-left corner of
//! cell `(0, 0)`) and grows right (+X) and up (+Y). A cell holds:
//!
//! - `0`: empty;
//! - `n > 0`: tile `n - 1` of the tileset, counting left to right, top to
//!   bottom;
//! - `n < 0`: auto-tile `-n - 1` ([`AutoTile`]): the tile is picked from
//!   which neighbours hold the same auto-tile, so painted ground gets its
//!   edges and corners by itself. An auto-tile with a `rules` file is a
//!   rule tile ([`crate::rule_tiles`]): 8-neighbour patterns, random
//!   variants and animation.
//!
//! A tile cell may also be flipped and turned: three high bits, see
//! [`crate::tile_pattern`]. Saved, those read `5x`, `5y`, `5r` (and
//! combinations).

use serde::{Deserialize, Serialize};

use std::sync::Arc;

use crate::rule_tiles::{load_rules, TileRules};
use crate::tile_pattern::{cell_text, parse_cell, tile_value, TileOrientation, TilePattern};

/// The most cells a tilemap side may have.
pub const MAX_TILEMAP_SIDE: u32 = 1024;

/// A set of 16 tiles painted as one: each cell picks its tile from which of
/// its four neighbours (up, right, down, left) hold the same auto-tile.
///
/// The 16 tiles follow each other in the tileset from `first`, ordered by
/// the neighbour mask `up·1 + right·2 + down·4 + left·8`: tile `first + 0`
/// stands alone, `first + 5` is a vertical middle (up and down), `first +
/// 14` a top edge (right, down and left), `first + 15` all surrounded.
///
/// With `rules` set it's a rule tile instead: its tiles come from that
/// `.rules.ron` file (see [`crate::rule_tiles`]) and `first` is unused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoTile {
    /// Shown on the painter's brush.
    pub name: String,
    /// The tileset index of the first of the 16 tiles.
    pub first: u32,
    /// A rule file (relative to the scene, like the tileset); empty for
    /// the 16-tile auto-tile.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rules: String,
}

impl AutoTile {
    /// A 16-tile auto-tile from tileset tile `first`.
    #[must_use]
    pub fn new(name: &str, first: u32) -> Self {
        Self {
            name: name.into(),
            first,
            rules: String::new(),
        }
    }

    /// A rule tile reading its rules from the file at `rules`.
    #[must_use]
    pub fn with_rules(name: &str, rules: &str) -> Self {
        Self {
            name: name.into(),
            first: 0,
            rules: rules.replace('\\', "/"),
        }
    }
}

/// A grid of tiles from one tileset image (see the module docs).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "TilemapFile", into = "TilemapFile")]
pub struct Tilemap {
    /// The tileset image (relative to the scene, like model paths).
    pub tileset: String,
    /// The tileset's tiles across.
    pub columns: u32,
    /// The tileset's tiles down.
    pub rows: u32,
    /// A cell's side in world units (before the entity's scale).
    pub tile_size: f32,
    /// Cells across.
    pub width: u32,
    /// Cells up.
    pub height: u32,
    /// The cells, `width × height`, row by row from the bottom (see the
    /// module docs). Saved as one line of numbers per row, top row first.
    pub cells: Vec<i32>,
    /// Auto-tiles: `-1` in a cell is the first, `-2` the second, …
    pub autotiles: Vec<AutoTile>,
    /// Tint multiplied with the tileset.
    pub color: [f32; 4],
    /// Hard pixel edges (pixel art) instead of smooth filtering.
    pub pixelated: bool,
    /// Drawing order among sprites: higher layers draw over lower ones.
    pub layer: i32,
    /// Filled cells are solid for 2D physics.
    pub collide: bool,
    /// The collision layer its cells are on, by name (empty: Default;
    /// see the scene's Physics Settings).
    pub collision_layer: String,
    /// Cell values that are one-way platforms (solid only from above:
    /// jump up through them, land on top): `5` for tile 4, `-1` for the
    /// first auto-tile, as in `cells`.
    pub one_way: Vec<i32>,
}

/// How long a map has played, for animated rule tiles: kept next to the
/// [`Tilemap`] at run time (see [`crate::animate_sprites`]), never saved.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TileClock(pub f32);

impl Default for Tilemap {
    fn default() -> Self {
        Self::new(16, 9)
    }
}

impl Tilemap {
    /// An empty `width × height` map of 1-unit cells, solid, with a 1×1
    /// tileset (set `tileset`, `columns` and `rows`).
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        let (width, height) = (
            width.clamp(1, MAX_TILEMAP_SIDE),
            height.clamp(1, MAX_TILEMAP_SIDE),
        );
        Self {
            tileset: String::new(),
            columns: 1,
            rows: 1,
            tile_size: 1.0,
            width,
            height,
            cells: vec![0; (width * height) as usize],
            autotiles: Vec::new(),
            color: [1.0; 4],
            pixelated: true,
            layer: 0,
            collide: true,
            collision_layer: String::new(),
            one_way: Vec::new(),
        }
    }

    /// Whether a cell value is a one-way platform (however the tile is
    /// turned: a one-way tile is solid from above).
    #[must_use]
    pub fn is_one_way(&self, cell: i32) -> bool {
        cell != 0 && self.one_way.contains(&tile_value(cell))
    }

    /// Tiles in the tileset (`columns × rows`).
    #[must_use]
    pub fn tile_count(&self) -> u32 {
        self.columns.max(1) * self.rows.max(1)
    }

    fn index(&self, x: i64, y: i64) -> Option<usize> {
        (x >= 0 && y >= 0 && x < i64::from(self.width) && y < i64::from(self.height)).then(|| {
            // In range: both fit usize.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let i = (y * i64::from(self.width) + x) as usize;
            i
        })
    }

    /// The cell at `(x, y)`; 0 outside the map.
    #[must_use]
    pub fn get(&self, x: i64, y: i64) -> i32 {
        self.index(x, y)
            .and_then(|i| self.cells.get(i).copied())
            .unwrap_or(0)
    }

    /// Sets the cell at `(x, y)`; returns whether it changed (false outside
    /// the map).
    pub fn set(&mut self, x: i64, y: i64, value: i32) -> bool {
        self.fix_len();
        match self.index(x, y) {
            Some(i) if self.cells[i] != value => {
                self.cells[i] = value;
                true
            }
            _ => false,
        }
    }

    /// Sets every cell from `(x0, y0)` to `(x1, y1)` (inclusive, either
    /// order); returns how many changed.
    pub fn fill(&mut self, from: (i64, i64), to: (i64, i64), value: i32) -> usize {
        let mut changed = 0;
        let ((x0, y0), (x1, y1)) = self.clamp_region(from, to);
        for y in y0..=y1 {
            for x in x0..=x1 {
                changed += usize::from(self.set(x, y, value));
            }
        }
        changed
    }

    /// `from`..=`to` (either order) cut to the map: the bottom-left and
    /// top-right cells (an empty range when it misses the map).
    fn clamp_region(&self, from: (i64, i64), to: (i64, i64)) -> ((i64, i64), (i64, i64)) {
        let (w, h) = (i64::from(self.width), i64::from(self.height));
        (
            (from.0.min(to.0).max(0), from.1.min(to.1).max(0)),
            (from.0.max(to.0).min(w - 1), from.1.max(to.1).min(h - 1)),
        )
    }

    /// The cells from `from` to `to` (inclusive, either order) as a
    /// pattern; cells outside the map are empty.
    #[must_use]
    pub fn region(&self, from: (i64, i64), to: (i64, i64)) -> TilePattern {
        let (x0, y0) = (from.0.min(to.0), from.1.min(to.1));
        let (x1, y1) = (from.0.max(to.0), from.1.max(to.1));
        let side = i64::from(MAX_TILEMAP_SIDE);
        let (w, h) = ((x1 - x0 + 1).min(side), (y1 - y0 + 1).min(side));
        let mut cells = Vec::new();
        for y in 0..h {
            for x in 0..w {
                cells.push(self.get(x0 + x, y0 + y));
            }
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 1..=1024
        TilePattern {
            width: w as u32,
            height: h as u32,
            cells,
        }
    }

    /// Paints `pattern` with its bottom-left cell at `at`; its empty cells
    /// leave the map's as they are. Returns how many cells changed.
    pub fn stamp(&mut self, at: (i64, i64), pattern: &TilePattern) -> usize {
        let mut changed = 0;
        for y in 0..i64::from(pattern.height) {
            for x in 0..i64::from(pattern.width) {
                let c = pattern.get(x, y);
                if c != 0 {
                    changed += usize::from(self.set(at.0 + x, at.1 + y, c));
                }
            }
        }
        changed
    }

    /// The cells joined to `at` (sharing a side) that hold the same value,
    /// turn included: what a fill there covers. Empty outside the map.
    #[must_use]
    pub fn flood_region(&self, at: (i64, i64)) -> Vec<(i64, i64)> {
        if self.index(at.0, at.1).is_none() {
            return Vec::new();
        }
        let target = self.get(at.0, at.1);
        let w = i64::from(self.width);
        let mut seen = vec![false; self.len()];
        let mut stack = vec![at];
        let mut out = Vec::new();
        while let Some((x, y)) = stack.pop() {
            let Some(i) = self.index(x, y) else { continue };
            if seen[i] || self.cells.get(i).copied().unwrap_or(0) != target {
                continue;
            }
            seen[i] = true;
            out.push((x, y));
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx >= 0 && ny >= 0 && nx < w && ny < i64::from(self.height) {
                    stack.push((nx, ny));
                }
            }
        }
        out
    }

    /// How cell `(x, y)`'s tile is flipped and turned.
    #[must_use]
    pub fn orientation_at(&self, x: i64, y: i64) -> TileOrientation {
        TileOrientation::of(self.get(x, y))
    }

    /// Empties every cell.
    pub fn clear(&mut self) {
        self.cells = vec![0; self.len()];
    }

    fn len(&self) -> usize {
        (self.width.max(1) * self.height.max(1)) as usize
    }

    /// Pads or trims `cells` to `width × height` (after hand-editing).
    pub fn fix_len(&mut self) {
        self.width = self.width.clamp(1, MAX_TILEMAP_SIDE);
        self.height = self.height.clamp(1, MAX_TILEMAP_SIDE);
        let len = self.len();
        self.cells.resize(len, 0);
    }

    /// Changes the size, keeping what's painted anchored at the
    /// bottom-left.
    pub fn resize(&mut self, width: u32, height: u32) {
        let (width, height) = (
            width.clamp(1, MAX_TILEMAP_SIDE),
            height.clamp(1, MAX_TILEMAP_SIDE),
        );
        let mut cells = vec![0; (width * height) as usize];
        for y in 0..height.min(self.height) {
            for x in 0..width.min(self.width) {
                cells[(y * width + x) as usize] = self.get(i64::from(x), i64::from(y));
            }
        }
        self.width = width;
        self.height = height;
        self.cells = cells;
    }

    /// The tileset tile cell `(x, y)` shows (auto-tiles and rule tiles
    /// resolved), if any.
    #[must_use]
    pub fn tile_at(&self, x: i64, y: i64) -> Option<u32> {
        self.resolve(x, y, &self.rule_sets(), 0.0)
            .map(|(tile, _)| tile)
    }

    /// Each auto-tile's rules (`None` for 16-tile auto-tiles and rule files
    /// that don't load), for [`resolve`](Self::resolve).
    #[must_use]
    pub fn rule_sets(&self) -> Vec<Option<Arc<TileRules>>> {
        self.autotiles
            .iter()
            .map(|a| (!a.rules.trim().is_empty()).then(|| load_rules(&a.rules).ok())?)
            .collect()
    }

    /// The tileset tile cell `(x, y)` shows and how it's turned: a tile
    /// cell as painted, an auto-tile by its neighbours, a rule tile by its
    /// `rules` (from [`rule_sets`](Self::rule_sets)), animated ones at
    /// `time` seconds.
    #[must_use]
    #[allow(clippy::many_single_char_names)] // cell, value, size
    pub fn resolve(
        &self,
        x: i64,
        y: i64,
        rules: &[Option<Arc<TileRules>>],
        time: f32,
    ) -> Option<(u32, TileOrientation)> {
        let v = self.get(x, y);
        match v {
            0 => None,
            v if v > 0 => Some((
                tile_value(v).unsigned_abs().max(1) - 1,
                TileOrientation::of(v),
            )),
            v => {
                let k = (v.unsigned_abs() - 1) as usize;
                let auto = self.autotiles.get(k)?;
                if let Some(Some(set)) = rules.get(k) {
                    let (w, h) = (i64::from(self.width), i64::from(self.height));
                    let same = |dx: i64, dy: i64| {
                        let (nx, ny) = (x + dx, y + dy);
                        if nx < 0 || ny < 0 || nx >= w || ny >= h {
                            set.edges_join
                        } else {
                            self.get(nx, ny) == v
                        }
                    };
                    return set.resolve(x, y, same, time);
                }
                if !auto.rules.trim().is_empty() {
                    // A rule file that didn't load: its first tile shows.
                    return Some((auto.first, TileOrientation::NONE));
                }
                let same = |dx: i64, dy: i64| u32::from(self.get(x + dx, y + dy) == v);
                let mask = same(0, 1) | same(1, 0) << 1 | same(0, -1) << 2 | same(-1, 0) << 3;
                Some((auto.first + mask, TileOrientation::NONE))
            }
        }
    }

    /// The cell holding local point `(x, y)` (in the map's units, before
    /// the entity's transform), even outside the map.
    #[must_use]
    pub fn cell_at(&self, x: f32, y: f32) -> (i64, i64) {
        let size = self.tile_size.max(1e-4);
        // Floors of finite values well inside i64.
        #[allow(clippy::cast_possible_truncation)]
        ((x / size).floor() as i64, (y / size).floor() as i64)
    }

    /// The map's size in its units: `(width, height) × tile_size`.
    #[must_use]
    pub fn extent(&self) -> [f32; 2] {
        #[allow(clippy::cast_precision_loss)] // ≤ 1024
        [
            self.width as f32 * self.tile_size,
            self.height as f32 * self.tile_size,
        ]
    }

    /// The tileset's texture window `(u0, v0, u1, v1)` for `tile`.
    #[must_use]
    pub fn tile_uv(&self, tile: u32) -> [f32; 4] {
        frame_uv(tile, self.columns, self.rows)
    }

    /// Solid cells merged into as few boxes as possible, each
    /// `[x0, y0, x1, y1]` in cells (end exclusive): rows are run together
    /// and runs of equal width stacked. Physics makes one box collider
    /// each, so the ground has no seams to snag on.
    #[must_use]
    pub fn solid_boxes(&self) -> Vec<[u32; 4]> {
        let (w, h) = (self.width, self.height);
        let mut used = vec![false; (w * h) as usize];
        let solid = |x: u32, y: u32, used: &[bool]| {
            let c = self.get(i64::from(x), i64::from(y));
            c != 0 && !self.is_one_way(c) && !used[(y * w + x) as usize]
        };
        let mut boxes = Vec::new();
        for y in 0..h {
            let mut x = 0;
            while x < w {
                if !solid(x, y, &used) {
                    x += 1;
                    continue;
                }
                let x0 = x;
                while x < w && solid(x, y, &used) {
                    x += 1;
                }
                // Grow the run upward while the whole row above is free.
                let mut y1 = y + 1;
                while y1 < h && (x0..x).all(|cx| solid(cx, y1, &used)) {
                    y1 += 1;
                }
                for cy in y..y1 {
                    for cx in x0..x {
                        used[(cy * w + cx) as usize] = true;
                    }
                }
                boxes.push([x0, y, x, y1]);
            }
        }
        boxes
    }

    /// One-way cells merged along rows, `[x0, y0, x1, y1]` like
    /// [`solid_boxes`](Self::solid_boxes) but one row high each, so every
    /// box has a top to land on.
    #[must_use]
    pub fn one_way_boxes(&self) -> Vec<[u32; 4]> {
        let mut boxes = Vec::new();
        if self.one_way.is_empty() {
            return boxes;
        }
        for y in 0..self.height {
            let mut x = 0;
            while x < self.width {
                let one_way = |x: u32| self.is_one_way(self.get(i64::from(x), i64::from(y)));
                if !one_way(x) {
                    x += 1;
                    continue;
                }
                let x0 = x;
                while x < self.width && one_way(x) {
                    x += 1;
                }
                boxes.push([x0, y, x, y + 1]);
            }
        }
        boxes
    }

    /// A content hash (physics rebuilds its colliders when it changes).
    #[must_use]
    pub fn shape_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.width.hash(&mut h);
        self.height.hash(&mut h);
        self.tile_size.to_bits().hash(&mut h);
        self.collide.hash(&mut h);
        self.collision_layer.hash(&mut h);
        for &c in &self.cells {
            (c != 0).hash(&mut h);
            self.is_one_way(c).hash(&mut h);
        }
        h.finish()
    }

    /// A map drawn as text, top row first: each character is looked up in
    /// `legend` (missing characters, spaces and `.` are empty).
    #[must_use]
    pub fn from_rows(rows: &[&str], legend: &[(char, i32)]) -> Self {
        let height = u32::try_from(rows.len()).unwrap_or(1).max(1);
        let width = rows
            .iter()
            .map(|r| u32::try_from(r.chars().count()).unwrap_or(1))
            .max()
            .unwrap_or(1)
            .max(1);
        let mut map = Self::new(width, height);
        for (i, row) in rows.iter().enumerate() {
            let y = i64::from(map.height) - 1 - i64::try_from(i).unwrap_or(0);
            for (x, c) in row.chars().enumerate() {
                if let Some(&(_, v)) = legend.iter().find(|(k, _)| *k == c) {
                    map.set(i64::try_from(x).unwrap_or(0), y, v);
                }
            }
        }
        map
    }
}

/// The texture window `(u0, v0, u1, v1)` of frame `index` in a sheet of
/// `columns × rows` equal cells, counting left to right, top to bottom
/// (frames past the end wrap).
#[must_use]
pub fn frame_uv(index: u32, columns: u32, rows: u32) -> [f32; 4] {
    let (columns, rows) = (columns.max(1), rows.max(1));
    let index = index % (columns * rows);
    let (c, r) = (index % columns, index / columns);
    #[allow(clippy::cast_precision_loss)] // small counts
    let (cw, ch) = (1.0 / columns as f32, 1.0 / rows as f32);
    #[allow(clippy::cast_precision_loss)]
    let (u0, v0) = (c as f32 * cw, r as f32 * ch);
    [u0, v0, u0 + cw, v0 + ch]
}

/// How a tilemap is saved: the cells as one line of numbers per row, top
/// row first (diffable, hand-editable). Loading also takes a flat list.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct TilemapFile {
    tileset: String,
    columns: u32,
    rows: u32,
    tile_size: f32,
    width: u32,
    height: u32,
    cells: Cells,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    autotiles: Vec<AutoTile>,
    color: [f32; 4],
    pixelated: bool,
    layer: i32,
    collide: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    collision_layer: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    one_way: Vec<i32>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Cells {
    Rows(Vec<String>),
    Flat(Vec<i32>),
}

impl Default for TilemapFile {
    fn default() -> Self {
        Tilemap::default().into()
    }
}

impl From<Tilemap> for TilemapFile {
    fn from(m: Tilemap) -> Self {
        let width = m.width.max(1) as usize;
        let mut rows: Vec<String> = m
            .cells
            .chunks(width)
            .map(|row| {
                row.iter()
                    .map(|&c| cell_text(c))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect();
        rows.reverse();
        Self {
            tileset: m.tileset,
            columns: m.columns,
            rows: m.rows,
            tile_size: m.tile_size,
            width: m.width,
            height: m.height,
            cells: Cells::Rows(rows),
            autotiles: m.autotiles,
            color: m.color,
            pixelated: m.pixelated,
            layer: m.layer,
            collide: m.collide,
            collision_layer: m.collision_layer,
            one_way: m.one_way,
        }
    }
}

impl From<TilemapFile> for Tilemap {
    fn from(f: TilemapFile) -> Self {
        let cells = match f.cells {
            Cells::Flat(v) => v,
            Cells::Rows(rows) => rows
                .iter()
                .rev()
                .flat_map(|row| {
                    row.split_whitespace()
                        .map(|n| parse_cell(n).unwrap_or(0))
                        .collect::<Vec<_>>()
                })
                .collect(),
        };
        let mut map = Self {
            tileset: f.tileset,
            columns: f.columns.max(1),
            rows: f.rows.max(1),
            tile_size: if f.tile_size > 0.0 { f.tile_size } else { 1.0 },
            width: f.width,
            height: f.height,
            cells,
            autotiles: f.autotiles,
            color: f.color,
            pixelated: f.pixelated,
            layer: f.layer,
            collide: f.collide,
            collision_layer: f.collision_layer,
            one_way: f.one_way,
        };
        map.fix_len();
        map
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_tiles_resolve_from_their_file_and_old_auto_tiles_keep_working() {
        let dir = std::env::temp_dir().join(format!("tilemap_rules_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ground.rules.ron");
        let mut rules = crate::TileRules::blob47("Ground", 100);
        rules.edges_join = true;
        std::fs::write(&path, rules.to_ron().unwrap()).unwrap();
        let mut map = Tilemap::from_rows(&["##.", "###"], &[('#', -1)]);
        map.autotiles = vec![AutoTile::with_rules("Ground", &path.to_string_lossy())];
        let masks = crate::TileRules::blob47_masks();
        let tile =
            |m: u8| Some(100 + u32::try_from(masks.iter().position(|&x| x == m).unwrap()).unwrap());
        // Bottom-left: the map's edges count as ground, so it's surrounded.
        assert_eq!(map.tile_at(0, 0), tile(255));
        // Top-right ground cell: the outside above joins, the empty cell to
        // its right doesn't (so neither corner on that side counts).
        assert_eq!(map.tile_at(1, 1), tile(1 | 16 | 32 | 64 | 128));
        assert_eq!(
            map.resolve(0, 0, &map.rule_sets(), 0.0).unwrap().1,
            TileOrientation::NONE
        );
        // A rule file that won't load shows its auto-tile's first tile.
        map.autotiles[0] = AutoTile::with_rules("Broken", "missing.rules.ron");
        map.autotiles[0].first = 7;
        assert_eq!(map.tile_at(0, 0), Some(7));
        // And the 16-tile auto-tile is as before.
        map.autotiles[0] = AutoTile::new("Ground", 16);
        assert_eq!(map.tile_at(0, 0), Some(16 + 1 + 2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn auto_tiles_pick_their_edges_from_the_neighbours() {
        let mut map = Tilemap::from_rows(&["....", ".##.", "####"], &[('#', -1)]);
        map.autotiles.push(AutoTile::new("Ground", 16));
        // Bottom-left: right and up neighbours (up=1, right=2).
        assert_eq!(map.tile_at(0, 0), Some(16 + 2));
        // (1, 0): up, right, left → 1 + 2 + 8.
        assert_eq!(map.tile_at(1, 0), Some(16 + 11));
        // (1, 1): right and down → 2 + 4.
        assert_eq!(map.tile_at(1, 1), Some(16 + 6));
        assert_eq!(map.tile_at(0, 2), None);
        assert_eq!(map.get(-1, 0), 0);
    }

    #[test]
    fn solid_cells_merge_into_few_boxes() {
        let map = Tilemap::from_rows(&["##..", "##..", "####"], &[('#', 1)]);
        let boxes = map.solid_boxes();
        assert_eq!(boxes, vec![[0, 0, 4, 1], [0, 1, 2, 3]]);
        let cells: u32 = boxes.iter().map(|b| (b[2] - b[0]) * (b[3] - b[1])).sum();
        assert_eq!(cells, 8);
    }

    #[test]
    fn resizing_keeps_the_bottom_left() {
        let mut map = Tilemap::from_rows(&["#.", "##"], &[('#', 3)]);
        map.resize(3, 1);
        assert_eq!(map.cells, vec![3, 3, 0]);
        map.resize(1, 2);
        assert_eq!(map.cells, vec![3, 0]);
    }

    #[test]
    fn maps_save_as_rows_of_numbers_top_first() {
        let map = Tilemap::from_rows(&["-1 .", "##"], &[('#', 3), ('-', -1)]);
        let text = ron::to_string(&map).expect("saves");
        assert!(text.contains(r#"cells:["-1 0 0 0","3 3 0 0"]"#), "{text}");
        let back: Tilemap = ron::from_str(&text).expect("loads");
        assert_eq!(back, map);
        let flat: Tilemap = ron::from_str("(width: 2, height: 1, cells: [4, 0])").expect("flat");
        assert_eq!(flat.get(0, 0), 4);
    }

    #[test]
    fn flipped_tiles_draw_their_tile_save_readably_and_stay_one_way() {
        let turned = TileOrientation::new(true, false, true).apply(5);
        let mut map = Tilemap::new(3, 1);
        map.set(0, 0, turned);
        map.set(1, 0, 5);
        map.one_way.push(5);
        assert_eq!(map.tile_at(0, 0), Some(4), "the same tile, turned");
        assert_eq!(
            map.orientation_at(0, 0),
            TileOrientation::new(true, false, true)
        );
        assert!(map.is_one_way(turned));
        assert_eq!(map.one_way_boxes(), vec![[0, 0, 2, 1]]);
        let text = ron::to_string(&map).expect("saves");
        assert!(text.contains(r#"cells:["5xr 5 0"]"#), "{text}");
        let back: Tilemap = ron::from_str(&text).expect("loads");
        assert_eq!(back, map);
    }

    #[test]
    fn regions_copy_and_stamp_and_fills_follow_matching_neighbours() {
        let mut map = Tilemap::from_rows(&["#..#", "#..#", "####"], &[('#', 2)]);
        let inside = map.flood_region((1, 1));
        assert_eq!(inside.len(), 4, "the empty pocket");
        assert_eq!(map.flood_region((0, 0)).len(), 8, "the whole U");
        assert_eq!(map.flood_region((9, 9)), Vec::new());
        let corner = map.region((0, 0), (1, 1));
        assert_eq!((corner.width, corner.height), (2, 2));
        assert_eq!(corner.cells, vec![2, 2, 2, 0]);
        // Empty cells of a pattern leave the map alone; out of the map
        // is cut off.
        let changed = map.stamp((2, 1), &corner);
        assert_eq!(changed, 2);
        assert_eq!(map.get(2, 1), 2);
        assert_eq!(map.get(3, 2), 2, "kept: the pattern's empty corner");
        assert_eq!(
            map.stamp((3, 2), &corner),
            0,
            "only (3, 2) is in the map, already 2"
        );
        assert_eq!(map.fill((-5, -5), (100, 0), 0), 4, "clamped to the map");
    }

    #[test]
    fn frames_count_left_to_right_top_to_bottom() {
        assert_eq!(frame_uv(0, 4, 2), [0.0, 0.0, 0.25, 0.5]);
        assert_eq!(frame_uv(5, 4, 2), [0.25, 0.5, 0.5, 1.0]);
        assert_eq!(frame_uv(8, 4, 2), frame_uv(0, 4, 2));
    }
}
