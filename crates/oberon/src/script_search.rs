//! Finding Python scripts: every `.py` file in the project, text search
//! inside them (Search in Scripts, Ctrl+Shift+F), and the scripts that
//! look an entity up by name (`ctx.scene["Crate"]`) for the Inspector.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

/// Files bigger than this are skipped by text search (generated data, not
/// scripts anyone edits by hand).
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;

/// Python files under `root` (skipping hidden, virtualenv and build
/// directories), sorted, at most `limit`.
#[must_use]
pub fn project_scripts(root: &Path, limit: usize) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>, limit: usize) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for path in entries {
            if out.len() >= limit {
                return;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name.starts_with('.')
                || matches!(
                    name.as_str(),
                    "venv" | "target" | "node_modules" | "__pycache__" | "vendor"
                )
            {
                continue;
            }
            if path.is_dir() {
                if depth < 5 {
                    walk(&path, depth + 1, out, limit);
                }
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("py"))
            {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, 0, &mut out, limit);
    out
}

/// The text of every project script, for searching: `open` (the script
/// editor's tabs, with unsaved edits) wins over the file on disk.
#[must_use]
pub fn load_scripts(
    root: &Path,
    open: &[(PathBuf, String)],
    limit: usize,
) -> Vec<(PathBuf, String)> {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let open: Vec<(PathBuf, &String)> = open.iter().map(|(p, t)| (canon(p), t)).collect();
    project_scripts(root, limit)
        .into_iter()
        .filter_map(|path| {
            let c = canon(&path);
            if let Some((_, text)) = open.iter().find(|(p, _)| *p == c) {
                return Some((path, (*text).clone()));
            }
            let small = std::fs::metadata(&path).is_ok_and(|m| m.len() <= MAX_FILE_BYTES);
            small
                .then(|| std::fs::read_to_string(&path).ok())
                .flatten()
                .map(|text| (path, text))
        })
        .collect()
}

/// One line that matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// The script.
    pub path: PathBuf,
    /// 1-based line number.
    pub line: u32,
    /// The match's byte range in `text`.
    pub range: (usize, usize),
    /// The line, without its indentation.
    pub text: String,
}

/// Lines of `files` containing `query`, in file then line order, at most
/// `limit`. Smart case: a query with a capital letter matches case
/// exactly, otherwise case is ignored.
#[must_use]
pub fn search(files: &[(PathBuf, String)], query: &str, limit: usize) -> Vec<Hit> {
    let mut out = Vec::new();
    if query.is_empty() {
        return out;
    }
    for (path, text) in files {
        for (i, line) in text.lines().enumerate() {
            if out.len() >= limit {
                return out;
            }
            let Some(at) = find_in_line(line, query) else {
                continue;
            };
            let trimmed = line.trim_start();
            let cut = line.len() - trimmed.len();
            let text = trimmed.trim_end().to_string();
            let start = at.saturating_sub(cut).min(text.len());
            out.push(Hit {
                path: path.clone(),
                line: u32::try_from(i + 1).unwrap_or(u32::MAX),
                range: (start, (start + query.len()).min(text.len())),
                text,
            });
        }
    }
    out
}

/// Where `query` first appears in `line` (a byte offset), smart case.
#[must_use]
pub fn find_in_line(line: &str, query: &str) -> Option<usize> {
    if query.is_empty() {
        return None;
    }
    if query.chars().any(char::is_uppercase) {
        return line.find(query);
    }
    // ASCII lowering keeps byte offsets; other letters compare as they are.
    let lower = line.to_ascii_lowercase();
    lower.find(&query.to_ascii_lowercase())
}

/// A script line that names an entity in a string (`ctx.scene["Crate"]`,
/// `scene.find('Crate')`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameRef {
    /// The script.
    pub path: PathBuf,
    /// 1-based line number.
    pub line: u32,
    /// The line, trimmed.
    pub text: String,
}

/// Lines of `files` that quote `name` exactly (`"Crate"` or `'Crate'`),
/// skipping comments, at most `limit`. Empty for an empty name.
#[must_use]
pub fn name_refs(files: &[(PathBuf, String)], name: &str, limit: usize) -> Vec<NameRef> {
    let mut out = Vec::new();
    let name = name.trim();
    if name.is_empty() {
        return out;
    }
    let double = format!("\"{name}\"");
    let single = format!("'{name}'");
    for (path, text) in files {
        for (i, line) in text.lines().enumerate() {
            if out.len() >= limit {
                return out;
            }
            let code = line.trim();
            if code.starts_with('#') {
                continue;
            }
            if code.contains(&double) || code.contains(&single) {
                out.push(NameRef {
                    path: path.clone(),
                    line: u32::try_from(i + 1).unwrap_or(u32::MAX),
                    text: code.to_string(),
                });
            }
        }
    }
    out
}

/// The file name for a new script for an entity called `name`:
/// `"Red Crate"` → `red_crate.py`.
#[must_use]
pub fn script_file_name(name: &str) -> String {
    let mut s = String::new();
    for c in name.trim().chars() {
        if c.is_alphanumeric() {
            s.extend(c.to_lowercase());
        } else if !s.ends_with('_') {
            s.push('_');
        }
    }
    let s = s.trim_matches('_');
    let s = if s.is_empty() || s == "unnamed" {
        "entity"
    } else {
        s
    };
    // A module name can't start with a digit.
    if s.starts_with(|c: char| c.is_ascii_digit()) {
        format!("e_{s}.py")
    } else {
        format!("{s}.py")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> Vec<(PathBuf, String)> {
        vec![
            (
                PathBuf::from("scripts/player.py"),
                "def update(entity, ctx):\n    door = ctx.scene[\"Door\"]\n    # ctx.scene[\"Crate\"] is gone\n    Speed = 4\n".into(),
            ),
            (
                PathBuf::from("scripts/door.py"),
                "def start(entity, ctx):\n    ctx.scene.find('Crate').visible = False\n".into(),
            ),
        ]
    }

    #[test]
    fn search_is_smart_case_and_reports_lines() {
        let f = files();
        let hits = search(&f, "speed", 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].line, 4);
        assert_eq!(hits[0].text, "Speed = 4");
        assert_eq!(&hits[0].text[hits[0].range.0..hits[0].range.1], "Speed");
        // A capital makes it exact.
        assert!(search(&f, "SPEED", 10).is_empty(), "a capital matches case");
        assert_eq!(search(&f, "ctx", 10).len(), 5);
        assert_eq!(search(&f, "ctx", 2).len(), 2, "the limit holds");
        assert!(search(&f, "", 10).is_empty(), "nothing to find");
        let door = search(&f, "find(", 10);
        assert_eq!(door[0].path, PathBuf::from("scripts/door.py"));
        assert_eq!(door[0].line, 2);
    }

    #[test]
    fn name_refs_find_quoted_names_but_not_comments_or_substrings() {
        let f = files();
        let door = name_refs(&f, "Door", 10);
        assert_eq!(door.len(), 1);
        assert_eq!(door[0].path, PathBuf::from("scripts/player.py"));
        assert_eq!(door[0].line, 2);
        // Single quotes count; the commented-out line doesn't.
        let crate_refs = name_refs(&f, "Crate", 10);
        assert_eq!(crate_refs.len(), 1);
        assert_eq!(crate_refs[0].path, PathBuf::from("scripts/door.py"));
        // "Doo" isn't "Door".
        assert!(name_refs(&f, "Doo", 10).is_empty(), "whole names only");
        assert!(name_refs(&f, " ", 10).is_empty(), "no name");
    }

    #[test]
    fn script_names_are_python_module_names() {
        assert_eq!(script_file_name("Red Crate"), "red_crate.py");
        assert_eq!(script_file_name("Player"), "player.py");
        assert_eq!(script_file_name("  Boss (Phase 2)!"), "boss_phase_2.py");
        assert_eq!(script_file_name("2nd Door"), "e_2nd_door.py");
        assert_eq!(script_file_name("(unnamed)"), "entity.py");
        assert_eq!(script_file_name("---"), "entity.py");
    }

    #[test]
    fn project_scripts_skip_hidden_and_build_folders_and_open_tabs_win() {
        let dir = std::env::temp_dir().join(format!("oberon_script_search_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["scripts", ".venv", "__pycache__", "target"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
            std::fs::write(dir.join(sub).join("a.py"), "x = 1\n").unwrap();
        }
        std::fs::write(dir.join("notes.txt"), "x = 1\n").unwrap();
        let found = project_scripts(&dir, 100);
        assert_eq!(found, vec![dir.join("scripts/a.py")]);
        let open = vec![(dir.join("scripts/a.py"), "x = 2  # unsaved\n".to_string())];
        let loaded = load_scripts(&dir, &open, 100);
        assert_eq!(loaded.len(), 1);
        assert!(loaded[0].1.contains("unsaved"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
