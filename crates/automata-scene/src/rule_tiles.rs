//! Rule tiles: an auto-tile whose tiles are picked by rules in a
//! `.rules.ron` file, beyond the 16-tile [`AutoTile`](crate::AutoTile).
//!
//! Each rule is a pattern over a cell's 8 neighbours: `#` means the
//! neighbour holds the same rule tile, `.` that it doesn't and `?` that it
//! doesn't matter. The first rule that matches picks the tile. A rule can
//! list several tiles, picked at random by weight but always the same for a
//! cell. With `fps` they play as an animation instead. With `turns` or
//! `mirror` a rule also matches turned or mirrored, and its tile is drawn
//! turned to match. One rule then covers all four corners.
//!
//! ```ron
//! TileRules(
//!     name: "Ground",
//!     rules: [
//!         // Grass on top: nothing above, ground left, right and below.
//!         (pattern: ["?.?", "#*#", "?#?"], tiles: [1, 2, 3], weights: [6, 1, 1]),
//!         (pattern: ["???", "?*?", "???"], tiles: [9]),
//!     ],
//! )
//! ```
//!
//! [`TileRules::blob47`] makes the rules of the common 47-tile "blob" set:
//! every combination of edges and inner corners.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::tile_pattern::TileOrientation;

/// A rule file's ending.
pub const RULES_EXT: &str = ".rules.ron";

/// The 8 neighbours as `(dx, dy)` (Y up), in pattern order: top row left
/// to right, the middle row's left and right, the bottom row left to right.
pub const NEIGHBOURS: [(i64, i64); 8] = [
    (-1, 1),
    (0, 1),
    (1, 1),
    (-1, 0),
    (1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];

/// What a rule asks of one neighbour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NeighbourMatch {
    /// It holds the same rule tile (`#`).
    Same,
    /// It doesn't (`.`).
    Other,
    /// Either (`?`).
    Any,
}

impl NeighbourMatch {
    fn of(c: char) -> Self {
        match c {
            '#' | 'X' | 'x' | '1' => Self::Same,
            '.' | '0' | '-' => Self::Other,
            _ => Self::Any,
        }
    }

    const fn accepts(self, same: bool) -> bool {
        match self {
            Self::Same => same,
            Self::Other => !same,
            Self::Any => true,
        }
    }
}

/// One rule: a neighbour pattern and the tiles it picks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TileRule {
    /// The neighbours as three rows of three, top row first: `#` same,
    /// `.` not the same, `?` either. The middle character is the cell
    /// itself and is ignored; missing rows and characters are `?`.
    pub pattern: Vec<String>,
    /// Tileset tiles (counting from 0); one is picked per cell.
    pub tiles: Vec<u32>,
    /// How likely each tile is (missing weights count as 1).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub weights: Vec<f32>,
    /// Above 0, the tiles play in order at this many frames a second
    /// instead of being picked at random.
    #[serde(skip_serializing_if = "is_zero")]
    pub fps: f32,
    /// Also matches turned a quarter, a half and three quarters clockwise
    /// (the tile is drawn turned the same way).
    #[serde(skip_serializing_if = "is_false")]
    pub turns: bool,
    /// Also matches mirrored left to right (the tile is drawn mirrored).
    #[serde(skip_serializing_if = "is_false")]
    pub mirror: bool,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_false(v: &bool) -> bool {
    !*v
}

impl Default for TileRule {
    fn default() -> Self {
        Self {
            pattern: vec!["???".into(), "?*?".into(), "???".into()],
            tiles: Vec::new(),
            weights: Vec::new(),
            fps: 0.0,
            turns: false,
            mirror: false,
        }
    }
}

impl TileRule {
    /// A rule for `pattern` (three rows, top first) picking `tiles`.
    #[must_use]
    pub fn new(pattern: [&str; 3], tiles: &[u32]) -> Self {
        Self {
            pattern: pattern.iter().map(|r| (*r).to_string()).collect(),
            tiles: tiles.to_vec(),
            ..Self::default()
        }
    }

    /// The 8 neighbour matches, in [`NEIGHBOURS`] order.
    #[must_use]
    pub fn matches(&self) -> [NeighbourMatch; 8] {
        let at = |row: usize, col: usize| {
            self.pattern
                .get(row)
                .and_then(|r| r.chars().nth(col))
                .map_or(NeighbourMatch::Any, NeighbourMatch::of)
        };
        [
            at(0, 0),
            at(0, 1),
            at(0, 2),
            at(1, 0),
            at(1, 2),
            at(2, 0),
            at(2, 1),
            at(2, 2),
        ]
    }

    /// The ways the rule is tried: as written, then turned and mirrored.
    fn orientations(&self) -> Vec<TileOrientation> {
        let mut out = vec![TileOrientation::NONE];
        let quarter = TileOrientation::ROTATE_CW;
        if self.turns {
            let mut o = TileOrientation::NONE;
            for _ in 0..3 {
                o = o.then(quarter);
                out.push(o);
            }
        }
        if self.mirror {
            let mirrored: Vec<TileOrientation> = out
                .iter()
                .map(|o| TileOrientation::FLIP_X.then(*o))
                .collect();
            for o in mirrored {
                if !out.contains(&o) {
                    out.push(o);
                }
            }
        }
        out
    }

    /// The tile it shows in cell `(x, y)` at `time` seconds.
    fn pick(&self, x: i64, y: i64, salt: u64, time: f32) -> Option<u32> {
        let n = self.tiles.len();
        if n <= 1 {
            return self.tiles.first().copied();
        }
        if self.fps > 0.0 {
            // Whole frames since the start; the clock is small and finite.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let frame = (time.max(0.0) * self.fps).floor() as u64;
            #[allow(clippy::cast_possible_truncation)] // n ≥ 2, the result < n
            return self.tiles.get((frame % n as u64) as usize).copied();
        }
        let weight = |i: usize| self.weights.get(i).copied().unwrap_or(1.0).max(0.0);
        let total: f32 = (0..n).map(weight).sum();
        if total <= 0.0 {
            return self.tiles.first().copied();
        }
        #[allow(clippy::cast_precision_loss)] // 24 bits of the hash
        let mut roll = (cell_hash(x, y, salt) >> 40) as f32 / (1u64 << 24) as f32 * total;
        for (i, &tile) in self.tiles.iter().enumerate() {
            roll -= weight(i);
            if roll < 0.0 {
                return Some(tile);
            }
        }
        self.tiles.last().copied()
    }
}

/// A stable pseudo-random number for a cell (splitmix64).
fn cell_hash(x: i64, y: i64, salt: u64) -> u64 {
    #[allow(clippy::cast_sign_loss)] // bit patterns
    let mut z = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ salt.wrapping_mul(0x1656_67B1_9E37_79F9);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A rule tile: its rules, tried in order (see the module docs).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TileRules {
    /// Shown in the editor.
    pub name: String,
    /// Neighbours outside the map count as the same tile, so ground that
    /// reaches the map's edge has no border there.
    #[serde(skip_serializing_if = "is_false")]
    pub edges_join: bool,
    /// The rules, first match wins.
    pub rules: Vec<TileRule>,
    /// The tile when no rule matches (none: the cell is left empty).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback: Option<u32>,
}

impl Default for TileRules {
    fn default() -> Self {
        Self {
            name: "Rule tile".into(),
            edges_join: false,
            rules: Vec::new(),
            fallback: None,
        }
    }
}

/// The 8-neighbour bits of a blob mask: N, NE, E, SE, S, SW, W, NW.
const BLOB_BITS: [(i64, i64); 8] = [
    (0, 1),
    (1, 1),
    (1, 0),
    (1, -1),
    (0, -1),
    (-1, -1),
    (-1, 0),
    (-1, 1),
];

impl TileRules {
    /// Rules named `name`.
    #[must_use]
    pub fn new(name: &str, rules: Vec<TileRule>) -> Self {
        Self {
            name: name.into(),
            rules,
            ..Self::default()
        }
    }

    /// One rule that always matches and picks among `tiles` by `weights`
    /// (for grass, cracks and other variety).
    #[must_use]
    pub fn random(name: &str, tiles: &[u32], weights: &[f32]) -> Self {
        let mut rule = TileRule::new(["???", "?*?", "???"], tiles);
        rule.weights = weights.to_vec();
        Self::new(name, vec![rule])
    }

    /// One rule that always matches and plays `tiles` at `fps` (water,
    /// lava, torches).
    #[must_use]
    pub fn animated(name: &str, tiles: &[u32], fps: f32) -> Self {
        let mut rule = TileRule::new(["???", "?*?", "???"], tiles);
        rule.fps = fps;
        Self::new(name, vec![rule])
    }

    /// The 47 neighbour masks of the blob set, in tile order. Bits: N 1,
    /// NE 2, E 4, SE 8, S 16, SW 32, W 64, NW 128. A corner counts only
    /// when both of its sides do, which leaves 47 masks from 0 (alone) to
    /// 255 (surrounded).
    #[must_use]
    pub fn blob47_masks() -> Vec<u8> {
        (0..=255u8)
            .filter(|&m| {
                // Each corner (odd bit) needs the sides on either side of it.
                [1usize, 3, 5, 7].iter().all(|&c| {
                    m & (1 << c) == 0 || (m & (1 << (c - 1)) != 0 && m & (1 << ((c + 1) % 8)) != 0)
                })
            })
            .collect()
    }

    /// The 47-tile blob set: tile `first + i` is drawn for the `i`-th of
    /// [`blob47_masks`](Self::blob47_masks), so each cell gets the right
    /// edges and inner corners.
    #[must_use]
    pub fn blob47(name: &str, first: u32) -> Self {
        let rules = Self::blob47_masks()
            .into_iter()
            .zip(first..)
            .map(|(mask, tile)| {
                let mut grid = [['?'; 3]; 3];
                grid[1][1] = '*';
                for (bit, (dx, dy)) in BLOB_BITS.iter().enumerate() {
                    let side = bit % 2 == 0;
                    let set = mask & (1 << bit) != 0;
                    let counts = side
                        || (mask & (1 << (bit - 1)) != 0 && mask & (1 << ((bit + 1) % 8)) != 0);
                    if counts {
                        // Rows are top first, so dy = 1 is row 0.
                        #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
                        let (row, col) = ((1 - dy) as usize, (dx + 1) as usize);
                        grid[row][col] = if set { '#' } else { '.' };
                    }
                }
                let rows = grid.iter().map(|r| r.iter().collect::<String>()).collect();
                TileRule {
                    pattern: rows,
                    tiles: vec![tile],
                    ..TileRule::default()
                }
            })
            .collect();
        Self::new(name, rules)
    }

    /// Every tile the rules can show (for the palette and checks).
    #[must_use]
    pub fn tiles(&self) -> Vec<u32> {
        let mut out: Vec<u32> = self
            .rules
            .iter()
            .flat_map(|r| r.tiles.iter().copied())
            .chain(self.fallback)
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The tile shown in the editor's palette: the last rule's first tile
    /// (usually the "surrounded" one), else the fallback.
    #[must_use]
    pub fn icon(&self) -> Option<u32> {
        self.rules
            .iter()
            .rev()
            .find_map(|r| r.tiles.first().copied())
            .or(self.fallback)
    }

    /// The tile and its turn for cell `(x, y)`: `same(dx, dy)` says whether
    /// the neighbour that far away holds the same rule tile; `time` drives
    /// animated rules.
    #[must_use]
    #[allow(clippy::many_single_char_names)] // cell and matrix
    pub fn resolve(
        &self,
        x: i64,
        y: i64,
        same: impl Fn(i64, i64) -> bool,
        time: f32,
    ) -> Option<(u32, TileOrientation)> {
        let around: [bool; 8] = NEIGHBOURS.map(|(dx, dy)| same(dx, dy));
        let at = |dx: i64, dy: i64| {
            NEIGHBOURS
                .iter()
                .position(|&d| d == (dx, dy))
                .is_some_and(|i| around[i])
        };
        for (index, rule) in self.rules.iter().enumerate() {
            let wants = rule.matches();
            for turn in rule.orientations() {
                let [a, b, c, d] = turn.matrix();
                let fits = NEIGHBOURS.iter().zip(wants).all(|(&(dx, dy), want)| {
                    let (mx, my) = (
                        i64::from(a) * dx + i64::from(b) * dy,
                        i64::from(c) * dx + i64::from(d) * dy,
                    );
                    want.accepts(at(mx, my))
                });
                if fits {
                    let tile = rule.pick(x, y, index as u64, time)?;
                    return Some((tile, turn));
                }
            }
        }
        self.fallback.map(|t| (t, TileOrientation::NONE))
    }

    /// Reads rules from RON.
    ///
    /// # Errors
    /// When the text isn't valid rules.
    pub fn from_ron(text: &str) -> Result<Self, String> {
        ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str(text)
            .map_err(|e| e.to_string())
    }

    /// The rules as RON, one rule per line.
    ///
    /// # Errors
    /// Never in practice (every field is plain data).
    pub fn to_ron(&self) -> Result<String, String> {
        let pretty = ron::ser::PrettyConfig::default()
            .depth_limit(2)
            .struct_names(true);
        ron::ser::to_string_pretty(self, pretty).map_err(|e| e.to_string())
    }
}

/// A loaded rule file and when it was changed.
struct Cached {
    modified: Option<SystemTime>,
    rules: Result<Arc<TileRules>, String>,
}

static CACHE: Mutex<Option<HashMap<PathBuf, Cached>>> = Mutex::new(None);

fn modified(path: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// The rules in the file at `path` (relative to the asset root, like
/// images), read once and shared until the file changes (see
/// [`refresh_rule_tiles`]).
///
/// # Errors
/// When the file can't be read or isn't valid rules (reported once).
pub fn load_rules(path: &str) -> Result<Arc<TileRules>, String> {
    let full = automata_assets::resolve(path);
    let mut guard = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    let cache = guard.get_or_insert_with(HashMap::new);
    if let Some(c) = cache.get(&full) {
        return c.rules.clone();
    }
    let rules = std::fs::read_to_string(&full)
        .map_err(|e| e.to_string())
        .and_then(|text| TileRules::from_ron(&text))
        .map(Arc::new)
        .map_err(|e| {
            let message = format!("rule tile {path}: {e}");
            tracing::warn!("{message}");
            message
        });
    cache.insert(
        full.clone(),
        Cached {
            modified: modified(&full),
            rules: rules.clone(),
        },
    );
    rules
}

/// Forgets rule files changed on disk since they were read; returns
/// whether any were (the editor redraws).
pub fn refresh_rule_tiles() -> bool {
    let mut guard = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(cache) = guard.as_mut() else {
        return false;
    };
    let before = cache.len();
    cache.retain(|path, c| modified(path) == c.modified);
    cache.len() != before
}

#[cfg(test)]
#[allow(
    clippy::cast_possible_wrap,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::float_cmp
)]
mod tests {
    use super::*;

    /// A 5×5 grid as rows (top first): `#` holds the rule tile.
    fn same_in<'a>(rows: &'a [&'a str]) -> impl Fn(i64, i64, i64, i64) -> bool + 'a {
        move |x, y, dx, dy| {
            let (nx, ny) = (x + dx, y + dy);
            let h = rows.len() as i64;
            if ny < 0 || ny >= h || nx < 0 {
                return false;
            }
            rows[(h - 1 - ny) as usize].chars().nth(nx as usize) == Some('#')
        }
    }

    #[test]
    fn the_blob_set_has_47_tiles_and_finds_edges_and_inner_corners() {
        let masks = TileRules::blob47_masks();
        assert_eq!(masks.len(), 47);
        assert_eq!((masks[0], masks[46]), (0, 255));
        let blob = TileRules::blob47("Blob", 100);
        assert_eq!(blob.rules.len(), 47);
        let tile = |m: u8| 100 + masks.iter().position(|&x| x == m).unwrap() as u32;
        let rows = ["....", ".###", ".###", ".##.", "...."];
        let same = same_in(&rows);
        let at = |x, y| {
            blob.resolve(x, y, |dx, dy| same(x, y, dx, dy), 0.0)
                .unwrap()
        };
        // The top-left corner: E, SE and S.
        assert_eq!(at(1, 3), (tile(4 | 8 | 16), TileOrientation::NONE));
        // The middle: all but SE (an inner corner there).
        assert_eq!(at(2, 2).0, tile(!8));
        // The bottom-right end: N, W and NW (NE has no E beside it, so it
        // doesn't count).
        assert_eq!(at(2, 1).0, tile(1 | 64 | 128));
        let blob_alone = blob.resolve(0, 0, |_, _| false, 0.0).unwrap();
        assert_eq!(blob_alone.0, 100);
    }

    #[test]
    fn turned_and_mirrored_rules_draw_their_tile_turned() {
        // One rule: ground below only (a top edge), turned to fit.
        let mut rule = TileRule::new(["?.?", ".*.", "?#?"], &[7]);
        rule.turns = true;
        let rules = TileRules::new("Edge", vec![rule]);
        let below = rules.resolve(0, 0, |dx, dy| (dx, dy) == (0, -1), 0.0);
        assert_eq!(below, Some((7, TileOrientation::NONE)));
        // Ground to the left: the pattern turned a quarter clockwise.
        let left = rules.resolve(0, 0, |dx, dy| (dx, dy) == (-1, 0), 0.0);
        assert_eq!(left, Some((7, TileOrientation::ROTATE_CW)));
        let above = rules
            .resolve(0, 0, |dx, dy| (dx, dy) == (0, 1), 0.0)
            .unwrap();
        assert_eq!(
            above.1,
            TileOrientation::ROTATE_CW.then(TileOrientation::ROTATE_CW)
        );
        assert_eq!(rules.resolve(0, 0, |_, _| false, 0.0), None, "no fallback");
        // Mirrored: a corner rule for the left matches on the right too.
        let mut corner = TileRule::new(["?.?", ".*#", "?#?"], &[3]);
        corner.mirror = true;
        let rules = TileRules::new("Corner", vec![corner]);
        let right = rules.resolve(0, 0, |dx, dy| matches!((dx, dy), (-1, 0) | (0, -1)), 0.0);
        assert_eq!(right, Some((3, TileOrientation::FLIP_X)));
    }

    #[test]
    fn variants_are_weighted_but_stable_and_animations_play() {
        let rules = TileRules::random("Grass", &[1, 2, 3], &[8.0, 1.0, 1.0]);
        let mut counts = [0; 4];
        for x in 0..400 {
            let (t, _) = rules.resolve(x, 7, |_, _| true, 0.0).unwrap();
            counts[t as usize] += 1;
            assert_eq!(
                rules.resolve(x, 7, |_, _| false, 9.0).unwrap().0,
                t,
                "stable"
            );
        }
        assert!(
            counts[1] > 250 && counts[2] > 10 && counts[3] > 10,
            "{counts:?}"
        );
        let water = TileRules::animated("Water", &[10, 11, 12], 4.0);
        let frame = |t: f32| water.resolve(3, 3, |_, _| true, t).unwrap().0;
        assert_eq!(
            (frame(0.0), frame(0.26), frame(0.6), frame(0.8)),
            (10, 11, 12, 10)
        );
    }

    #[test]
    fn rules_save_as_readable_ron_and_load_back_and_files_are_cached() {
        let mut rules = TileRules::blob47("Ground", 0);
        rules.edges_join = true;
        rules.fallback = Some(46);
        let text = rules.to_ron().unwrap();
        assert!(
            text.contains("TileRule(pattern: [\"?.?\", \".*.\", \"?.?\"], tiles: [0])"),
            "{text}"
        );
        assert_eq!(TileRules::from_ron(&text).unwrap(), rules);
        let short = "(rules: [(pattern: [\"???\", \"?*?\", \"???\"], tiles: [4])])";
        assert_eq!(TileRules::from_ron(short).unwrap().icon(), Some(4));
        assert!(TileRules::from_ron("(rules: 5)").is_err());

        let dir = std::env::temp_dir().join(format!("rule_tiles_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("grass.rules.ron");
        std::fs::write(&path, TileRules::random("A", &[1], &[]).to_ron().unwrap()).unwrap();
        let p = path.to_string_lossy().into_owned();
        assert_eq!(load_rules(&p).unwrap().name, "A");
        std::fs::write(&path, TileRules::random("B", &[1], &[]).to_ron().unwrap()).unwrap();
        assert_eq!(load_rules(&p).unwrap().name, "A", "cached");
        // Make sure the change time moves on coarse clocks too.
        let later = SystemTime::now() + std::time::Duration::from_secs(5);
        let f = std::fs::File::options().write(true).open(&path).unwrap();
        f.set_modified(later).unwrap();
        assert!(refresh_rule_tiles());
        assert_eq!(load_rules(&p).unwrap().name, "B");
        assert!(load_rules(&dir.join("missing.rules.ron").to_string_lossy()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
