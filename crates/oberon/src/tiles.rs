//! The tile tools' edits (I1a): what a rectangle, line, fill, pattern
//! stroke, paste, clear or move does to a tilemap's cells, and stamps,
//! saved selections painted as one (`stamps/*.stamp.ron` in the project).
//!
//! The UI works out which cells a tool covers ([`rect_cells`],
//! [`line_cells`], [`footprint`], a map's
//! [`flood_region`](automata_scene::Tilemap::flood_region)) and sends one
//! [`TileEdit`]; the document applies it as one undo step (a pattern
//! brush's dabs coalesce into one per stroke).

use std::path::{Path, PathBuf};

use automata_scene::{TilePattern, TileStamp, Tilemap};

/// Where a project keeps its stamps.
pub const STAMP_DIR: &str = "stamps";
/// A stamp file's ending.
pub const STAMP_EXT: &str = ".stamp.ron";

/// What a tool paints with: one value everywhere (`0` erases), or a
/// pattern repeated from an anchor cell (its empty cells leave the map's).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TilePaint {
    /// A cell value (orientation bits included).
    Value(i32),
    /// A stamp or the clipboard.
    Pattern(TilePattern),
}

impl TilePaint {
    /// What goes in the cell `(dx, dy)` from the anchor (`None`: leave it).
    #[must_use]
    pub fn at(&self, dx: i64, dy: i64) -> Option<i32> {
        match self {
            Self::Value(v) => Some(*v),
            Self::Pattern(p) => {
                let c = p.get_wrapped(dx, dy);
                (c != 0).then_some(c)
            }
        }
    }
}

/// One tile tool action on a map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TileEdit {
    /// Paint `cells` with `paint`, whose cell `(0, 0)` sits at `anchor`.
    Paint {
        /// The cells to paint (map cells; outside ones are skipped).
        cells: Vec<(i64, i64)>,
        /// What to paint them with.
        paint: TilePaint,
        /// Where a pattern's bottom-left cell goes (it repeats from there).
        anchor: (i64, i64),
    },
    /// Move what's painted in the region `from`..=`to` by `by` cells: the
    /// region empties and its painted cells land there (over what's there).
    Move {
        /// One corner of the region.
        from: (i64, i64),
        /// The other corner.
        to: (i64, i64),
        /// How far to move it.
        by: (i64, i64),
    },
}

impl TileEdit {
    /// Applies it; returns how many cells changed.
    pub fn apply(&self, map: &mut Tilemap) -> usize {
        match self {
            Self::Paint {
                cells,
                paint,
                anchor,
            } => cells
                .iter()
                .filter_map(|&(x, y)| Some((x, y, paint.at(x - anchor.0, y - anchor.1)?)))
                .map(|(x, y, v)| usize::from(map.set(x, y, v)))
                .sum(),
            Self::Move { from, to, by } => {
                if *by == (0, 0) {
                    return 0;
                }
                let pattern = map.region(*from, *to);
                let cleared = map.fill(*from, *to, 0);
                let corner = (from.0.min(to.0) + by.0, from.1.min(to.1) + by.1);
                cleared + map.stamp(corner, &pattern)
            }
        }
    }
}

/// The cells of the rectangle `a`..=`b` (either order) inside `map`.
#[must_use]
pub fn rect_cells(map: &Tilemap, a: (i64, i64), b: (i64, i64)) -> Vec<(i64, i64)> {
    let (w, h) = (i64::from(map.width), i64::from(map.height));
    let (x0, x1) = (a.0.min(b.0).max(0), a.0.max(b.0).min(w - 1));
    let (y0, y1) = (a.1.min(b.1).max(0), a.1.max(b.1).min(h - 1));
    let mut out = Vec::new();
    for y in y0..=y1 {
        for x in x0..=x1 {
            out.push((x, y));
        }
    }
    out
}

/// The cells a straight line from `a` to `b` crosses (Bresenham: each
/// step moves to a neighbour, corners included), both ends included.
#[must_use]
pub fn line_cells(a: (i64, i64), b: (i64, i64)) -> Vec<(i64, i64)> {
    let (dx, dy) = ((b.0 - a.0).abs(), -(b.1 - a.1).abs());
    let (sx, sy) = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
    let (mut x, mut y) = a;
    let mut err = dx + dy;
    let mut out = Vec::new();
    // At most a map's diagonal: the loop ends at `b`.
    for _ in 0..=(dx - dy).min(4096) {
        out.push((x, y));
        if (x, y) == b {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
    out
}

/// The cells a pattern covers when held at `at` (its handle cell there),
/// and its bottom-left corner.
#[must_use]
pub fn footprint(at: (i64, i64), pattern: &TilePattern) -> (Vec<(i64, i64)>, (i64, i64)) {
    let (hx, hy) = pattern.handle();
    let corner = (at.0 - hx, at.1 - hy);
    let mut cells = Vec::new();
    for y in 0..i64::from(pattern.height) {
        for x in 0..i64::from(pattern.width) {
            if pattern.get(x, y) != 0 {
                cells.push((corner.0 + x, corner.1 + y));
            }
        }
    }
    (cells, corner)
}

/// A stamp in the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StampFile {
    /// Its name (the file name without `.stamp.ron`).
    pub name: String,
    /// Where it is.
    pub path: PathBuf,
    /// What it holds.
    pub stamp: TileStamp,
}

/// A tileset path as stamps keep it: relative to the project root, with
/// `/` (`tileset` is relative to `scene_dir`, as a map holds it).
#[must_use]
pub fn project_tileset(root: &Path, scene_dir: &Path, tileset: &str) -> String {
    let full = scene_dir.join(tileset);
    let rel = full.strip_prefix(root).unwrap_or(&full);
    let mut parts: Vec<String> = Vec::new();
    for c in rel.components() {
        match c {
            std::path::Component::ParentDir => {
                if parts.pop().is_none() {
                    parts.push("..".into());
                }
            }
            std::path::Component::Normal(s) => parts.push(s.to_string_lossy().into_owned()),
            _ => {}
        }
    }
    parts.join("/")
}

/// The project's stamps (unreadable files are skipped), by name.
#[must_use]
pub fn list_stamps(root: &Path) -> Vec<StampFile> {
    let Ok(dir) = std::fs::read_dir(root.join(STAMP_DIR)) else {
        return Vec::new();
    };
    let mut out: Vec<StampFile> = dir
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let file = path.file_name()?.to_str()?.to_string();
            let name = file.strip_suffix(STAMP_EXT)?.to_string();
            let text = std::fs::read_to_string(&path).ok()?;
            let stamp: TileStamp = ron::from_str(&text).ok()?;
            Some(StampFile { name, path, stamp })
        })
        .collect();
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// Saves `pattern` (cut from `tileset`, project-relative) as a new stamp
/// named after the tileset (`grass-1`, `grass-2`, …) or `name`; returns
/// its path.
///
/// # Errors
/// When the folder or file can't be written.
pub fn save_stamp(
    root: &Path,
    tileset: &str,
    pattern: &TilePattern,
    name: Option<&str>,
) -> std::io::Result<PathBuf> {
    let dir = root.join(STAMP_DIR);
    std::fs::create_dir_all(&dir)?;
    let stem = name.map_or_else(
        || {
            let base = Path::new(tileset)
                .file_stem()
                .map_or_else(|| "stamp".to_string(), |s| s.to_string_lossy().into_owned());
            (1..=9999)
                .map(|n| format!("{base}-{n}"))
                .find(|n| !dir.join(format!("{n}{STAMP_EXT}")).exists())
                .unwrap_or(base)
        },
        str::to_string,
    );
    let path = dir.join(format!("{stem}{STAMP_EXT}"));
    let text = ron::ser::to_string_pretty(
        &TileStamp::new(tileset, pattern),
        ron::ser::PrettyConfig::default(),
    )
    .map_err(std::io::Error::other)?;
    let tmp = path.with_extension("ron.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, &path)?;
    Ok(path)
}

/// The starter rules for a small tileset: a top edge and the fill, with
/// comments explaining the format. `{name}`, `{top}` and `{fill}` are
/// filled in.
const RULES_STARTER: &str = r#"// Rule tile for {tileset}. Rules are tried top to bottom; the first whose
// pattern matches a cell's 8 neighbours picks the cell's tile.
//   #  that neighbour holds this rule tile
//   .  it doesn't
//   ?  either
// The pattern's middle (*) is the cell itself. Tiles count from 0, left to
// right, top to bottom.
//   weights: [3, 1]   how likely each tile is (random, but fixed per cell)
//   fps: 6            play the tiles as an animation instead
//   turns: true       also match the pattern turned (the tile turns too)
//   mirror: true      also match it mirrored left to right
// Saving this file updates the scene view.
TileRules(
    name: "{name}",
    rules: [
        // The top edge: nothing above.
        TileRule(pattern: ["?.?", "?*?", "???"], tiles: [{top}]),
        // Everything else.
        TileRule(pattern: ["???", "?*?", "???"], tiles: [{fill}]),
    ],
)
"#;

/// Writes a new rule file next to `tileset` (relative to `scene_dir`, as
/// a map holds it): the 47-tile blob set when the tileset has that many
/// tiles, else a commented starter. Returns its path relative to
/// `scene_dir`.
///
/// # Errors
/// When the file can't be written.
pub fn new_rule_file(scene_dir: &Path, tileset: &str, tiles: u32) -> std::io::Result<String> {
    let tileset_path = Path::new(tileset);
    let rel_dir = tileset_path.parent().unwrap_or_else(|| Path::new(""));
    let base = tileset_path
        .file_stem()
        .map_or_else(|| "tiles".to_string(), |s| s.to_string_lossy().into_owned());
    let dir = scene_dir.join(rel_dir);
    std::fs::create_dir_all(&dir)?;
    let ext = automata_scene::RULES_EXT;
    let stem = std::iter::once(base.clone())
        .chain((2..=999).map(|n| format!("{base}-{n}")))
        .find(|n| !dir.join(format!("{n}{ext}")).exists())
        .unwrap_or_else(|| base.clone());
    let file = format!("{stem}{ext}");
    let mut name: String = base.replace(['-', '_'], " ");
    if let Some(first) = name.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    let text = if tiles >= 47 {
        automata_scene::TileRules::blob47(&name, 0)
            .to_ron()
            .map_err(std::io::Error::other)?
            + "\n"
    } else {
        RULES_STARTER
            .replace("{tileset}", tileset)
            .replace("{name}", &name)
            .replace("{top}", "0")
            .replace("{fill}", &tiles.saturating_sub(1).min(1).to_string())
    };
    std::fs::write(dir.join(&file), text)?;
    let rel = rel_dir.join(&file);
    Ok(rel.to_string_lossy().replace('\\', "/"))
}

/// The project's rule files (relative to `scene_dir` where they're inside
/// it), sorted.
#[must_use]
pub fn project_rule_files(root: &Path, scene_dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || matches!(name.as_str(), "target" | "dist" | "build") {
                continue;
            }
            if path.is_dir() {
                if depth < 6 {
                    walk(&path, depth + 1, out);
                }
            } else if name.ends_with(automata_scene::RULES_EXT) {
                out.push(path);
            }
        }
    }
    let mut found = Vec::new();
    walk(root, 0, &mut found);
    let mut out: Vec<String> = found
        .iter()
        .map(|p| {
            p.strip_prefix(scene_dir)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use automata_scene::TileOrientation;

    #[test]
    fn new_rule_files_are_the_blob_set_or_a_starter_and_load() {
        let dir = std::env::temp_dir().join(format!("oberon_rules_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let big = new_rule_file(&dir, "sprites/ground.png", 48).unwrap();
        assert_eq!(big, "sprites/ground.rules.ron");
        let text = std::fs::read_to_string(dir.join(&big)).unwrap();
        let rules = automata_scene::TileRules::from_ron(&text).unwrap();
        assert_eq!((rules.name.as_str(), rules.rules.len()), ("Ground", 47));
        let small = new_rule_file(&dir, "sprites/ground.png", 8).unwrap();
        assert_eq!(small, "sprites/ground-2.rules.ron");
        let text = std::fs::read_to_string(dir.join(&small)).unwrap();
        assert!(text.contains("// Rule tile for sprites/ground.png"));
        let rules = automata_scene::TileRules::from_ron(&text).unwrap();
        assert_eq!(rules.rules.len(), 2);
        assert_eq!(
            rules.resolve(0, 0, |_, dy| dy < 1, 0.0).unwrap().0,
            0,
            "top"
        );
        assert_eq!(rules.resolve(0, 0, |_, _| true, 0.0).unwrap().0, 1, "fill");
        assert_eq!(
            project_rule_files(&dir, &dir),
            ["sprites/ground-2.rules.ron", "sprites/ground.rules.ron"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lines_step_through_neighbouring_cells() {
        assert_eq!(
            line_cells((0, 0), (3, 0)),
            vec![(0, 0), (1, 0), (2, 0), (3, 0)]
        );
        assert_eq!(line_cells((0, 0), (2, 2)), vec![(0, 0), (1, 1), (2, 2)]);
        let steep = line_cells((0, 0), (1, 4));
        assert_eq!(steep.len(), 5);
        assert_eq!(steep.first(), Some(&(0, 0)));
        assert_eq!(steep.last(), Some(&(1, 4)));
        assert_eq!(line_cells((5, 5), (5, 5)), vec![(5, 5)]);
        assert_eq!(line_cells((3, 1), (0, 1)).len(), 4, "backwards too");
    }

    #[test]
    fn patterns_repeat_from_their_anchor_and_skip_their_empty_cells() {
        let mut map = Tilemap::new(6, 2);
        let stripes = TilePattern::from_rows(&[vec![1, 0, 2]]);
        let edit = TileEdit::Paint {
            cells: rect_cells(&map, (0, 0), (5, 0)),
            paint: TilePaint::Pattern(stripes),
            anchor: (0, 0),
        };
        assert_eq!(edit.apply(&mut map), 4);
        assert_eq!(&map.cells[..6], &[1, 0, 2, 1, 0, 2]);
        let turned = TileOrientation::FLIP_X.apply(3);
        let fill = TileEdit::Paint {
            cells: map.flood_region((0, 1)),
            paint: TilePaint::Value(turned),
            anchor: (0, 0),
        };
        assert_eq!(
            fill.apply(&mut map),
            8,
            "the empty top row and the gaps under it"
        );
        assert_eq!(map.get(5, 1), turned);
    }

    #[test]
    fn moving_a_region_empties_it_and_lands_its_tiles() {
        let mut map = Tilemap::from_rows(&["....", "##.."], &[('#', 4)]);
        let edit = TileEdit::Move {
            from: (0, 0),
            to: (1, 0),
            by: (2, 1),
        };
        assert!(edit.apply(&mut map) > 0);
        assert_eq!(map.get(0, 0), 0);
        assert_eq!((map.get(2, 1), map.get(3, 1)), (4, 4));
    }

    #[test]
    fn footprints_hold_patterns_by_their_middle() {
        let p = TilePattern::from_rows(&[vec![1, 1, 1], vec![1, 0, 1]]);
        let (cells, corner) = footprint((10, 10), &p);
        assert_eq!(corner, (9, 10));
        assert_eq!(cells.len(), 5, "the empty cell isn't covered");
    }

    #[test]
    fn stamps_save_with_fresh_names_and_list_back() {
        let root = std::env::temp_dir().join(format!("oberon_stamps_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let p = TilePattern::from_rows(&[vec![2, TileOrientation::ROTATE_CW.apply(3)]]);
        let a = save_stamp(&root, "art/grass.png", &p, None).unwrap();
        let b = save_stamp(&root, "art/grass.png", &p, None).unwrap();
        assert!(a.ends_with("stamps/grass-1.stamp.ron"), "{}", a.display());
        assert!(b.ends_with("stamps/grass-2.stamp.ron"));
        save_stamp(&root, "art/rock.png", &p, Some("Arch")).unwrap();
        std::fs::write(root.join("stamps/broken.stamp.ron"), "not ron").unwrap();
        let list = list_stamps(&root);
        let names: Vec<&str> = list.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Arch", "grass-1", "grass-2"]);
        assert_eq!(list[1].stamp.pattern(), p);
        assert_eq!(list[1].stamp.tileset, "art/grass.png");
        assert_eq!(
            project_tileset(&root, &root.join("levels"), "../art/grass.png"),
            "art/grass.png"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
