//! Flipped and rotated tiles, and tile patterns (a copied region or a
//! saved stamp) painted as one.
//!
//! A tile cell (`n > 0`) keeps its meaning in its low bits; three high bits
//! say how the tile is turned in the cell: mirrored left to right
//! ([`TILE_FLIP_X`]), top to bottom ([`TILE_FLIP_Y`]), then a quarter turn
//! clockwise ([`TILE_ROTATE`]). Between them they give all eight ways a
//! square tile can lie. Maps without the bits read as before; auto-tile
//! cells (`n < 0`) pick their own tiles and aren't turned.

use serde::{Deserialize, Serialize};

/// Cell bit: the tile is mirrored left to right.
pub const TILE_FLIP_X: i32 = 1 << 28;
/// Cell bit: the tile is mirrored top to bottom.
pub const TILE_FLIP_Y: i32 = 1 << 29;
/// Cell bit: the tile is turned a quarter turn clockwise (after the flips).
pub const TILE_ROTATE: i32 = 1 << 30;
/// The orientation bits together.
pub const TILE_ORIENTATION: i32 = TILE_FLIP_X | TILE_FLIP_Y | TILE_ROTATE;

/// A cell's value without its orientation: `0` empty, `n > 0` tile
/// `n - 1`, `n < 0` an auto-tile.
#[must_use]
pub const fn tile_value(cell: i32) -> i32 {
    if cell > 0 {
        cell & !TILE_ORIENTATION
    } else {
        cell
    }
}

/// How a tile lies in its cell: mirrored (`flip_x`, `flip_y`), then turned
/// a quarter turn clockwise (`rotate`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TileOrientation {
    /// Mirrored left to right.
    pub flip_x: bool,
    /// Mirrored top to bottom.
    pub flip_y: bool,
    /// A quarter turn clockwise, after the flips.
    pub rotate: bool,
}

/// A 2×2 integer matrix `[a, b, c, d]` acting on `(x, y)` (Y up):
/// `(a·x + b·y, c·x + d·y)`.
type M2 = [i32; 4];

const fn mul(p: M2, q: M2) -> M2 {
    [
        p[0] * q[0] + p[1] * q[2],
        p[0] * q[1] + p[1] * q[3],
        p[2] * q[0] + p[3] * q[2],
        p[2] * q[1] + p[3] * q[3],
    ]
}

impl TileOrientation {
    /// As painted: not turned.
    pub const NONE: Self = Self::new(false, false, false);
    /// Mirrored left to right.
    pub const FLIP_X: Self = Self::new(true, false, false);
    /// Mirrored top to bottom.
    pub const FLIP_Y: Self = Self::new(false, true, false);
    /// A quarter turn clockwise.
    pub const ROTATE_CW: Self = Self::new(false, false, true);

    /// From its parts.
    #[must_use]
    pub const fn new(flip_x: bool, flip_y: bool, rotate: bool) -> Self {
        Self {
            flip_x,
            flip_y,
            rotate,
        }
    }

    /// A cell's orientation (none for empty and auto-tile cells).
    #[must_use]
    pub const fn of(cell: i32) -> Self {
        if cell <= 0 {
            return Self::NONE;
        }
        Self::new(
            cell & TILE_FLIP_X != 0,
            cell & TILE_FLIP_Y != 0,
            cell & TILE_ROTATE != 0,
        )
    }

    /// Its cell bits.
    #[must_use]
    pub const fn bits(self) -> i32 {
        (if self.flip_x { TILE_FLIP_X } else { 0 })
            | (if self.flip_y { TILE_FLIP_Y } else { 0 })
            | (if self.rotate { TILE_ROTATE } else { 0 })
    }

    /// `cell` lying this way (empty and auto-tile cells are returned as
    /// they are).
    #[must_use]
    pub const fn apply(self, cell: i32) -> i32 {
        if cell > 0 {
            tile_value(cell) | self.bits()
        } else {
            cell
        }
    }

    /// Whether the tile isn't turned at all.
    #[must_use]
    pub const fn is_none(self) -> bool {
        !self.flip_x && !self.flip_y && !self.rotate
    }

    /// The turn as a matrix on cell offsets: rotate · flip Y · flip X
    /// (`[a, b, c, d]`: `(x, y)` → `(a·x + b·y, c·x + d·y)`, Y up).
    #[must_use]
    pub const fn matrix(self) -> [i32; 4] {
        let fx: M2 = if self.flip_x {
            [-1, 0, 0, 1]
        } else {
            [1, 0, 0, 1]
        };
        let fy: M2 = if self.flip_y {
            [1, 0, 0, -1]
        } else {
            [1, 0, 0, 1]
        };
        // Clockwise with Y up: (x, y) → (y, −x).
        let r: M2 = if self.rotate {
            [0, 1, -1, 0]
        } else {
            [1, 0, 0, 1]
        };
        mul(r, mul(fy, fx))
    }

    fn from_matrix(m: M2) -> Self {
        for bits in 0..8u8 {
            let o = Self::new(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
            if o.matrix() == m {
                return o;
            }
        }
        Self::NONE
    }

    /// This turn followed by `next` (pressing Rotate on a flipped tile
    /// turns the flipped tile).
    #[must_use]
    pub fn then(self, next: Self) -> Self {
        Self::from_matrix(mul(next.matrix(), self.matrix()))
    }

    /// Whether it swaps a pattern's width and height.
    #[must_use]
    pub const fn swaps_sides(self) -> bool {
        self.rotate
    }

    /// The drawn tile's texture window and turn: `uv` (`[u0, v0, u1, v1]`)
    /// with the flips applied, and the extra rotation in radians
    /// (counter-clockwise, as sprites turn).
    #[must_use]
    pub fn draw(self, uv: [f32; 4]) -> ([f32; 4], f32) {
        let [mut u0, mut v0, mut u1, mut v1] = uv;
        if self.flip_x {
            std::mem::swap(&mut u0, &mut u1);
        }
        if self.flip_y {
            std::mem::swap(&mut v0, &mut v1);
        }
        let turn = if self.rotate {
            -std::f32::consts::FRAC_PI_2
        } else {
            0.0
        };
        ([u0, v0, u1, v1], turn)
    }
}

/// A rectangle of cells painted as one: a copied region or a stamp. Its
/// cells are like a map's (row by row from the bottom); `0` leaves the
/// map's cell as it is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TilePattern {
    /// Cells across.
    pub width: u32,
    /// Cells up.
    pub height: u32,
    /// `width × height` cells, bottom row first.
    pub cells: Vec<i32>,
}

impl TilePattern {
    /// A 1×1 pattern of `value`.
    #[must_use]
    pub fn single(value: i32) -> Self {
        Self {
            width: 1,
            height: 1,
            cells: vec![value],
        }
    }

    /// From rows of cells, top row first (as saved and as read).
    #[must_use]
    pub fn from_rows(rows: &[Vec<i32>]) -> Self {
        let height = u32::try_from(rows.len()).unwrap_or(0);
        let width = rows
            .iter()
            .map(|r| u32::try_from(r.len()).unwrap_or(0))
            .max()
            .unwrap_or(0);
        let mut cells = vec![0; (width * height) as usize];
        for (i, row) in rows.iter().rev().enumerate() {
            for (x, &c) in row.iter().enumerate() {
                cells[i * width as usize + x] = c;
            }
        }
        Self {
            width,
            height,
            cells,
        }
    }

    /// The cell at `(x, y)` (0 outside).
    #[must_use]
    pub fn get(&self, x: i64, y: i64) -> i32 {
        if x < 0 || y < 0 || x >= i64::from(self.width) || y >= i64::from(self.height) {
            return 0;
        }
        // In range: both fit usize.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let i = (y * i64::from(self.width) + x) as usize;
        self.cells.get(i).copied().unwrap_or(0)
    }

    /// The cell at `(x, y)`, repeating the pattern in both directions.
    #[must_use]
    pub fn get_wrapped(&self, x: i64, y: i64) -> i32 {
        if self.width == 0 || self.height == 0 {
            return 0;
        }
        self.get(
            x.rem_euclid(i64::from(self.width)),
            y.rem_euclid(i64::from(self.height)),
        )
    }

    /// Whether nothing in it paints.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cells.iter().all(|&c| c == 0)
    }

    /// The cell a brush is held by: the middle (left and down of it for
    /// even sides), as a square brush is.
    #[must_use]
    pub fn handle(&self) -> (i64, i64) {
        (
            (i64::from(self.width) - 1).max(0) / 2,
            (i64::from(self.height) - 1).max(0) / 2,
        )
    }

    /// The pattern turned as a whole by `turn`: cells move and each tile
    /// turns with them (auto-tile cells move without turning).
    #[must_use]
    pub fn turned(&self, turn: TileOrientation) -> Self {
        let m = turn.matrix();
        let (w, h) = (i64::from(self.width), i64::from(self.height));
        let (nw, nh) = if turn.swaps_sides() { (h, w) } else { (w, h) };
        let mut cells = vec![0; self.cells.len()];
        for y in 0..h {
            for x in 0..w {
                let c = self.get(x, y);
                if c == 0 {
                    continue;
                }
                // Doubled offsets from the middle stay whole numbers.
                let (dx, dy) = (2 * x + 1 - w, 2 * y + 1 - h);
                let (ex, ey) = (
                    i64::from(m[0]) * dx + i64::from(m[1]) * dy,
                    i64::from(m[2]) * dx + i64::from(m[3]) * dy,
                );
                let (nx, ny) = ((ex + nw - 1) / 2, (ey + nh - 1) / 2);
                let turned = if c > 0 {
                    TileOrientation::of(c).then(turn).apply(c)
                } else {
                    c
                };
                // In range by construction.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                {
                    cells[(ny * nw + nx) as usize] = turned;
                }
            }
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // ≤ MAX side
        Self {
            width: nw as u32,
            height: nh as u32,
            cells,
        }
    }

    /// Rows of cells, top row first, as saved: `"3 0 5x"`.
    #[must_use]
    pub fn to_rows(&self) -> Vec<String> {
        let w = self.width.max(1) as usize;
        let mut rows: Vec<String> = self
            .cells
            .chunks(w)
            .map(|row| {
                row.iter()
                    .map(|&c| cell_text(c))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect();
        rows.reverse();
        rows
    }

    /// Reads [`to_rows`](Self::to_rows)' rows (unreadable cells are empty).
    #[must_use]
    pub fn parse_rows(rows: &[String]) -> Self {
        let rows: Vec<Vec<i32>> = rows
            .iter()
            .map(|r| {
                r.split_whitespace()
                    .map(|c| parse_cell(c).unwrap_or(0))
                    .collect()
            })
            .collect();
        Self::from_rows(&rows)
    }
}

/// A cell as saved: the number, then `x`, `y` and `r` for its flips and
/// turn (`5`, `5x`, `12yr`).
#[must_use]
pub fn cell_text(cell: i32) -> String {
    let o = TileOrientation::of(cell);
    let mut s = tile_value(cell).to_string();
    if o.flip_x {
        s.push('x');
    }
    if o.flip_y {
        s.push('y');
    }
    if o.rotate {
        s.push('r');
    }
    s
}

/// Reads [`cell_text`]'s form (and plain numbers, with or without the
/// orientation bits).
#[must_use]
pub fn parse_cell(text: &str) -> Option<i32> {
    let digits = text.trim_end_matches(['x', 'y', 'r']);
    let value: i32 = digits.parse().ok()?;
    let flags = &text[digits.len()..];
    if flags.is_empty() {
        return Some(value);
    }
    let o = TileOrientation::new(
        flags.contains('x'),
        flags.contains('y'),
        flags.contains('r'),
    );
    Some(o.apply(value))
}

/// A stamp file (`stamps/<name>.stamp.ron`): a pattern saved from a
/// tilemap, with the tileset it was cut from.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TileStamp {
    /// The tileset image the cells index (relative to the project).
    pub tileset: String,
    /// Cells across.
    pub width: u32,
    /// Cells up.
    pub height: u32,
    /// One line per row, top row first, like a tilemap's.
    pub cells: Vec<String>,
}

impl TileStamp {
    /// A stamp of `pattern` cut from `tileset`.
    #[must_use]
    pub fn new(tileset: &str, pattern: &TilePattern) -> Self {
        Self {
            tileset: tileset.to_string(),
            width: pattern.width,
            height: pattern.height,
            cells: pattern.to_rows(),
        }
    }

    /// Its pattern.
    #[must_use]
    pub fn pattern(&self) -> TilePattern {
        let mut p = TilePattern::parse_rows(&self.cells);
        // The saved sides win over ragged rows.
        if self.width > 0 && self.height > 0 && (p.width, p.height) != (self.width, self.height) {
            let mut cells = vec![0; (self.width * self.height) as usize];
            for y in 0..self.height.min(p.height) {
                for x in 0..self.width.min(p.width) {
                    cells[(y * self.width + x) as usize] = p.get(i64::from(x), i64::from(y));
                }
            }
            p = TilePattern {
                width: self.width,
                height: self.height,
                cells,
            };
        }
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orientation_bits_round_trip_and_keep_the_value() {
        for bits in 0..8u8 {
            let o = TileOrientation::new(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
            let cell = o.apply(17);
            assert!(cell > 0);
            assert_eq!(tile_value(cell), 17);
            assert_eq!(TileOrientation::of(cell), o);
            assert_eq!(parse_cell(&cell_text(cell)), Some(cell));
        }
        assert_eq!(
            TileOrientation::NONE.apply(-2),
            -2,
            "auto-tiles aren't turned"
        );
        assert_eq!(TileOrientation::FLIP_X.apply(0), 0);
        assert_eq!(
            cell_text(TileOrientation::new(true, false, true).apply(5)),
            "5xr"
        );
        assert_eq!(parse_cell("-3"), Some(-3));
        assert_eq!(parse_cell("nope"), None);
    }

    #[test]
    fn turns_compose_like_the_squares_symmetries() {
        let r = TileOrientation::ROTATE_CW;
        let four = r.then(r).then(r).then(r);
        assert_eq!(four, TileOrientation::NONE);
        let half = r.then(r);
        assert_eq!(
            half,
            TileOrientation::new(true, true, false),
            "180° = both flips"
        );
        assert_eq!(
            TileOrientation::FLIP_X.then(TileOrientation::FLIP_X),
            TileOrientation::NONE
        );
        // Flipping a turned tile left to right turns it the other way.
        let three = r.then(r).then(r);
        assert_eq!(
            r.then(TileOrientation::FLIP_X),
            TileOrientation::FLIP_X.then(three)
        );
    }

    #[test]
    fn patterns_turn_as_a_whole() {
        // 2 wide, 1 high: [1 2] (bottom row).
        let p = TilePattern {
            width: 2,
            height: 1,
            cells: vec![1, 2],
        };
        let r = p.turned(TileOrientation::ROTATE_CW);
        assert_eq!((r.width, r.height), (1, 2));
        // Clockwise: the left cell ends up on top.
        assert_eq!(tile_value(r.get(0, 1)), 1);
        assert_eq!(tile_value(r.get(0, 0)), 2);
        assert!(TileOrientation::of(r.get(0, 0)).rotate);
        let f = p.turned(TileOrientation::FLIP_X);
        assert_eq!(
            f.cells,
            vec![
                TileOrientation::FLIP_X.apply(2),
                TileOrientation::FLIP_X.apply(1)
            ]
        );
        let back = r
            .turned(TileOrientation::ROTATE_CW)
            .turned(TileOrientation::ROTATE_CW)
            .turned(TileOrientation::ROTATE_CW);
        assert_eq!(back, p);
    }

    #[test]
    fn stamps_save_as_rows_and_load_back() {
        let p = TilePattern::from_rows(&[vec![0, 3], vec![TileOrientation::FLIP_Y.apply(4), -1]]);
        assert_eq!(
            p.get(0, 0),
            TileOrientation::FLIP_Y.apply(4),
            "bottom row first"
        );
        let stamp = TileStamp::new("tiles.png", &p);
        assert_eq!(stamp.cells, vec!["0 3".to_string(), "4y -1".to_string()]);
        let text = ron::to_string(&stamp).unwrap();
        let back: TileStamp = ron::from_str(&text).unwrap();
        assert_eq!(back.pattern(), p);
        assert_eq!(p.get_wrapped(2, -1), p.get(0, 1));
        assert_eq!(p.handle(), (0, 0));
    }

    #[test]
    fn drawing_flips_the_window_and_turns_the_quad() {
        let (uv, turn) = TileOrientation::new(true, false, true).draw([0.0, 0.0, 0.5, 0.5]);
        assert_eq!(uv, [0.5, 0.0, 0.0, 0.5]);
        assert!((turn + std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    }
}
