//! The projects Oberon knows, and `oberon projects`.
//!
//! Every project made with `oberon new`, set up with `oberon setup` or
//! opened in the editor is remembered in `projects.ron` in Oberon's
//! settings folder (see [`crate::project::config_dir`]), most recent first.
//! Scenes in the editor's recent list count too, so projects opened before
//! this list existed show up.
//!
//! ```text
//! oberon projects [list] [--json]       name, folder, engine and .venv state
//! oberon projects add [FOLDER]           remember a project
//! oberon projects forget NAME|FOLDER     forget one (--missing: every one that's gone)
//! oberon projects open NAME|FOLDER       open it in the editor
//! oberon projects path NAME              print its folder (cd "$(oberon projects path mygame)")
//! oberon projects upgrade [NAME…] [--all] [--dry-run]
//!                                        move projects to this Oberon's engine
//! ```

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::pyenv::{self, VenvState, ENGINE_PACKAGE, ENGINE_VERSION};

/// The most projects remembered.
pub const LIMIT: usize = 200;

/// One remembered project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The project folder.
    pub path: PathBuf,
    /// When it was last used, in seconds since 1970.
    pub last_used: u64,
}

/// The remembered projects, most recent first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Registry {
    /// The projects.
    pub projects: Vec<Entry>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// `path` with `..` and symlinks resolved when it exists.
fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).map_or_else(|_| path.to_path_buf(), automata_cli::plain_path)
}

impl Registry {
    /// The file the list is kept in.
    #[must_use]
    pub fn path() -> Option<PathBuf> {
        Some(crate::project::config_dir()?.join("projects.ron"))
    }

    /// Loads the list from `file` (empty when missing or unreadable).
    #[must_use]
    pub fn load_from(file: &Path) -> Self {
        std::fs::read_to_string(file)
            .ok()
            .and_then(|text| ron::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Loads the list.
    #[must_use]
    pub fn load() -> Self {
        Self::path()
            .map(|p| Self::load_from(&p))
            .unwrap_or_default()
    }

    /// Saves the list to `file`.
    ///
    /// # Errors
    ///
    /// When the file can't be written.
    pub fn save_to(&self, file: &Path) -> Result<(), String> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|e| e.to_string())?;
        std::fs::write(file, text).map_err(|e| format!("{}: {e}", file.display()))
    }

    /// Saves the list.
    ///
    /// # Errors
    ///
    /// When there's no settings folder or the file can't be written.
    pub fn save(&self) -> Result<(), String> {
        let file = Self::path().ok_or("there's no settings folder (HOME isn't set)")?;
        self.save_to(&file)
    }

    /// Moves `root` to the front, marked as used now.
    pub fn touch(&mut self, root: &Path) {
        self.touch_at(root, now());
    }

    fn touch_at(&mut self, root: &Path, when: u64) {
        let root = canonical(root);
        self.projects.retain(|e| canonical(&e.path) != root);
        self.projects.insert(
            0,
            Entry {
                path: root,
                last_used: when,
            },
        );
        self.projects.truncate(LIMIT);
    }

    /// Forgets `root`; true when it was there.
    pub fn forget(&mut self, root: &Path) -> bool {
        let root = canonical(root);
        let before = self.projects.len();
        self.projects.retain(|e| canonical(&e.path) != root);
        self.projects.len() != before
    }

    /// The remembered projects plus the projects of the editor's recent
    /// scenes (`recent`), without duplicates, most recent first.
    #[must_use]
    pub fn with_recent(&self, recent: &[PathBuf]) -> Vec<Entry> {
        let mut out = self.projects.clone();
        for scene in recent {
            let Some(root) = scene.parent().and_then(pyenv::project_root) else {
                continue;
            };
            if !out.iter().any(|e| canonical(&e.path) == root) {
                // Older than anything remembered, in recent-list order.
                out.push(Entry {
                    path: root,
                    last_used: 0,
                });
            }
        }
        out
    }
}

/// Remembers the project around `start` (a folder or scene inside it).
/// Never fails: the list is a convenience. Does nothing in tests, so they
/// don't write to the real settings folder.
pub fn remember(start: &Path) {
    if cfg!(test) {
        return;
    }
    let Some(root) = pyenv::project_root(start) else {
        return;
    };
    let mut registry = Registry::load();
    registry.touch(&root);
    if let Err(e) = registry.save() {
        tracing::debug!("could not save the project list: {e}");
    }
}

/// What `oberon projects` shows about one project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    /// Its name: `[project] name` in `pyproject.toml`, else the folder's.
    pub name: String,
    /// The folder.
    pub path: PathBuf,
    /// Whether the folder is still there.
    pub exists: bool,
    /// Its `.venv` compared with this Oberon.
    pub venv: VenvState,
    /// The engine version `pyproject.toml` asks for (`automata-engine==…`).
    pub pinned: Option<String>,
    /// When it was last used (seconds since 1970; 0 = unknown).
    pub last_used: u64,
}

impl Info {
    /// Reads what there is to know about the project in `entry`.
    #[must_use]
    pub fn of(entry: &Entry) -> Self {
        let path = entry.path.clone();
        let exists = path.is_dir();
        let pyproject = std::fs::read_to_string(path.join("pyproject.toml")).unwrap_or_default();
        let name = project_name(&pyproject).unwrap_or_else(|| {
            path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            )
        });
        Self {
            name,
            exists,
            venv: if exists {
                pyenv::venv_state(&path)
            } else {
                VenvState::Missing
            },
            pinned: engine_pin(&pyproject),
            last_used: entry.last_used,
            path,
        }
    }

    /// One word for the state: `ready`, `outdated`, `no-venv`, `no-engine`
    /// or `missing` (the folder is gone).
    #[must_use]
    pub fn status(&self) -> &'static str {
        if !self.exists {
            return "missing";
        }
        match self.venv {
            VenvState::Ready => "ready",
            VenvState::Outdated(_) => "outdated",
            VenvState::Behind(_) => "older-build",
            VenvState::Missing => "no-venv",
            VenvState::NoEngine => "no-engine",
        }
    }

    /// The engine in `.venv`, if any.
    #[must_use]
    pub fn engine(&self) -> Option<String> {
        match &self.venv {
            VenvState::Ready => Some(ENGINE_VERSION.to_string()),
            VenvState::Outdated(v) | VenvState::Behind(v) => Some(v.clone()),
            _ => None,
        }
    }

    /// Whether `oberon projects upgrade` has something to do.
    #[must_use]
    pub fn needs_upgrade(&self) -> bool {
        self.exists
            && (self.venv != VenvState::Ready
                || self.pinned.as_deref().is_some_and(|p| p != ENGINE_VERSION))
    }

    fn json(&self) -> crate::json::Json {
        use crate::json::Json;
        let opt = |v: Option<String>| v.map_or(Json::Null, Json::str);
        Json::obj([
            ("name", Json::str(self.name.clone())),
            ("path", Json::str(self.path.display().to_string())),
            ("exists", Json::Bool(self.exists)),
            ("status", Json::str(self.status())),
            ("engine", opt(self.engine())),
            ("pinned", opt(self.pinned.clone())),
            (
                "last_used",
                Json::Int(i64::try_from(self.last_used).unwrap_or(i64::MAX)),
            ),
        ])
    }
}

/// `name = "…"` in the `[project]` table of a `pyproject.toml`.
#[must_use]
pub fn project_name(pyproject: &str) -> Option<String> {
    table_value(pyproject, "project", "name")
}

/// The version in `automata-engine==X` in a `pyproject.toml`.
#[must_use]
pub fn engine_pin(pyproject: &str) -> Option<String> {
    let key = format!("{ENGINE_PACKAGE}==");
    let start = pyproject.find(&key)? + key.len();
    let rest = &pyproject[start..];
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '+'))
        .unwrap_or(rest.len());
    Some(rest[..end].to_string()).filter(|v| !v.is_empty())
}

/// `pyproject` with its engine pin moved to `version`; `None` when it has
/// no pin (nothing to change).
#[must_use]
pub fn with_engine_pin(pyproject: &str, version: &str) -> Option<String> {
    let old = engine_pin(pyproject)?;
    Some(pyproject.replacen(
        &format!("{ENGINE_PACKAGE}=={old}"),
        &format!("{ENGINE_PACKAGE}=={version}"),
        1,
    ))
}

/// A `key = "value"` line under `[table]` in a TOML file.
fn table_value(toml: &str, table: &str, key: &str) -> Option<String> {
    let header = format!("[{table}]");
    let mut inside = false;
    for line in toml.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == header;
            continue;
        }
        if !inside {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if k.trim() == key {
            let v = v.trim();
            let v = v.strip_prefix('"')?;
            return Some(v[..v.find('"')?].to_string());
        }
    }
    None
}

/// The project `query` names: a folder, else a name (or a unique start of
/// one), case-insensitively.
///
/// # Errors
///
/// When nothing matches, or several names do.
pub fn find(query: &str, known: &[Info]) -> Result<PathBuf, String> {
    let as_path = Path::new(query);
    if as_path.is_dir() {
        return Ok(pyenv::project_root(as_path).unwrap_or_else(|| canonical(as_path)));
    }
    let q = query.to_lowercase();
    let exact: Vec<&Info> = known
        .iter()
        .filter(|i| i.name.to_lowercase() == q)
        .collect();
    let candidates = if exact.is_empty() {
        known
            .iter()
            .filter(|i| i.name.to_lowercase().starts_with(&q))
            .collect()
    } else {
        exact
    };
    match candidates.as_slice() {
        [one] => Ok(one.path.clone()),
        [] => Err(format!(
            "no project called {query:?} (see `oberon projects`, or `oberon projects add FOLDER`)"
        )),
        many => Err(format!(
            "{query:?} could be {}; say which",
            many.iter()
                .map(|i| format!("{} ({})", i.name, i.path.display()))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// Every known project, read now.
#[must_use]
pub fn known() -> Vec<Info> {
    let prefs = crate::project::Prefs::load();
    Registry::load()
        .with_recent(&prefs.recent)
        .iter()
        .map(Info::of)
        .collect()
}

/// How long ago `then` was, briefly (`3d ago`).
#[must_use]
pub fn ago(then: u64, now: u64) -> String {
    if then == 0 {
        return "—".into();
    }
    let s = now.saturating_sub(then);
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{}m ago", s / 60),
        3600..=86_399 => format!("{}h ago", s / 3600),
        86_400..=2_591_999 => format!("{}d ago", s / 86_400),
        _ => format!("{}mo ago", s / 2_592_000),
    }
}

/// The `oberon projects` table.
#[must_use]
pub fn table(infos: &[Info], now: u64) -> String {
    if infos.is_empty() {
        return "no projects yet: make one with `oberon new mygame`, or add a folder with \
                `oberon projects add FOLDER`"
            .into();
    }
    let name_w = infos
        .iter()
        .map(|i| i.name.chars().count())
        .max()
        .unwrap_or(4)
        .max(4);
    let mut out = format!(
        "{:<name_w$}  {:<10}  {:<8}  {:<9}  FOLDER\n",
        "NAME", "STATUS", "ENGINE", "USED"
    );
    for i in infos {
        let _ = writeln!(
            out,
            "{:<name_w$}  {:<10}  {:<8}  {:<9}  {}",
            i.name,
            i.status(),
            i.engine().unwrap_or_else(|| "—".into()),
            ago(i.last_used, now),
            i.path.display()
        );
    }
    let outdated = infos.iter().filter(|i| i.needs_upgrade()).count();
    if outdated > 0 {
        let _ = write!(
            out,
            "\n{outdated} project(s) need a .venv or this Oberon's engine ({ENGINE_VERSION}): \
             `oberon projects upgrade --all`"
        );
    }
    let missing = infos.iter().filter(|i| !i.exists).count();
    if missing > 0 {
        let _ = write!(
            out,
            "\n{missing} folder(s) are gone: `oberon projects forget --missing`"
        );
    }
    out.trim_end().to_string()
}

/// `oberon projects …`: the command line after `projects`.
///
/// # Errors
///
/// The message for a failure (exit 1); bad usage is reported the same way.
pub fn command(args: &[String], open: &dyn Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    let (sub, rest) = match args.split_first() {
        None => ("list", &[][..]),
        Some((s, rest)) if !s.starts_with('-') => (s.as_str(), rest),
        Some(_) => ("list", args),
    };
    let flags: Vec<&str> = rest
        .iter()
        .map(String::as_str)
        .filter(|a| a.starts_with("--"))
        .collect();
    let pos: Vec<&str> = rest
        .iter()
        .map(String::as_str)
        .filter(|a| !a.starts_with("--"))
        .collect();
    let allow = |ok: &[&str]| -> Result<(), String> {
        match flags.iter().find(|f| !ok.contains(f)) {
            Some(f) => Err(format!("oberon projects {sub}: unknown option {f}")),
            None => Ok(()),
        }
    };
    match sub {
        "list" | "ls" => {
            allow(&["--json"])?;
            let infos = known();
            if flags.contains(&"--json") {
                use crate::json::Json;
                let doc = Json::obj([
                    ("protocol", Json::Int(1)),
                    ("engine", Json::str(ENGINE_VERSION)),
                    (
                        "projects",
                        Json::Arr(infos.iter().map(Info::json).collect()),
                    ),
                ]);
                println!("{}", doc.dump());
            } else {
                println!("{}", table(&infos, now()));
            }
            Ok(())
        }
        "add" => {
            allow(&[])?;
            let start = pos.first().map_or_else(
                || std::env::current_dir().unwrap_or_default(),
                PathBuf::from,
            );
            let root = pyenv::project_root(&start).ok_or_else(|| {
                format!(
                    "{} isn't a project (no pyproject.toml, .venv or build.ron); make one with `oberon new`",
                    start.display()
                )
            })?;
            let mut r = Registry::load();
            r.touch(&root);
            r.save()?;
            println!("remembered {}", root.display());
            Ok(())
        }
        "forget" | "rm" => {
            allow(&["--missing"])?;
            let mut r = Registry::load();
            if flags.contains(&"--missing") {
                let gone: Vec<PathBuf> = r
                    .projects
                    .iter()
                    .filter(|e| !e.path.is_dir())
                    .map(|e| e.path.clone())
                    .collect();
                for p in &gone {
                    r.forget(p);
                    println!("forgot {}", p.display());
                }
                if gone.is_empty() {
                    println!("every project's folder is still there");
                }
                return r.save();
            }
            let query = pos
                .first()
                .ok_or("oberon projects forget needs a NAME or FOLDER (or --missing)")?;
            let infos = known();
            // A gone folder can still be forgotten by its path.
            let path = find(query, &infos).or_else(|e| {
                let p = PathBuf::from(query);
                if r.projects.iter().any(|x| x.path == p) {
                    Ok(p)
                } else {
                    Err(e)
                }
            })?;
            if r.forget(&path) {
                r.save()?;
                println!("forgot {} (its files are untouched)", path.display());
            } else {
                println!(
                    "{} is only in the editor's recent scenes; open another project to push it out",
                    path.display()
                );
            }
            Ok(())
        }
        "open" => {
            allow(&[])?;
            let query = pos
                .first()
                .ok_or("oberon projects open needs a NAME or FOLDER")?;
            let path = find(query, &known())?;
            open(&path)
        }
        "path" => {
            allow(&[])?;
            let query = pos.first().ok_or("oberon projects path needs a NAME")?;
            println!("{}", find(query, &known())?.display());
            Ok(())
        }
        "upgrade" => {
            allow(&["--all", "--dry-run", "--no-uv"])?;
            upgrade(
                &pos,
                flags.contains(&"--all"),
                flags.contains(&"--dry-run"),
                flags.contains(&"--no-uv"),
            )
        }
        other => Err(format!(
            "unknown `oberon projects` command {other:?} (list, add, forget, open, path, upgrade)"
        )),
    }
}

/// `oberon projects upgrade`: re-pins each project to this Oberon's engine
/// and reinstalls it into its `.venv`.
/// The project's `pyproject.toml` asking for this Oberon's engine, when
/// it asks for another.
fn new_pyproject(root: &Path) -> Option<String> {
    std::fs::read_to_string(root.join("pyproject.toml"))
        .ok()
        .and_then(|t| with_engine_pin(&t, ENGINE_VERSION).filter(|n| *n != t))
}

/// What upgrading the project would do, in words (`--dry-run` prints it).
fn plan(root: &Path) -> Vec<String> {
    let mut steps = Vec::new();
    if new_pyproject(root).is_some() {
        steps.push(format!(
            "change pyproject.toml to ask for {ENGINE_PACKAGE}=={ENGINE_VERSION}"
        ));
    }
    steps.push(match pyenv::venv_state(root) {
        VenvState::Missing => format!("make .venv and install engine {ENGINE_VERSION} into it"),
        VenvState::Ready => format!("reinstall engine {ENGINE_VERSION} into .venv (it has it)"),
        _ => format!("install engine {ENGINE_VERSION} into .venv"),
    });
    steps
}

fn upgrade(names: &[&str], all: bool, dry_run: bool, no_uv: bool) -> Result<(), String> {
    let infos = known();
    let targets: Vec<PathBuf> = if all {
        infos
            .iter()
            .filter(|i| i.needs_upgrade())
            .map(|i| i.path.clone())
            .collect()
    } else if names.is_empty() {
        let cwd = std::env::current_dir().unwrap_or_default();
        vec![pyenv::project_root(&cwd).ok_or(
            "not inside a project: name one (`oberon projects upgrade mygame`) or pass --all",
        )?]
    } else {
        names
            .iter()
            .map(|n| find(n, &infos))
            .collect::<Result<_, _>>()?
    };
    if targets.is_empty() {
        println!("every project is on engine {ENGINE_VERSION}");
        return Ok(());
    }
    let bundle = pyenv::Bundle::find();
    let mut failed = Vec::new();
    for root in &targets {
        let info = Info::of(&Entry {
            path: root.clone(),
            last_used: 0,
        });
        println!(
            "{} ({}): {} → {ENGINE_VERSION}",
            info.name,
            root.display(),
            match (&info.venv, info.engine()) {
                (_, Some(v)) => v,
                (VenvState::Missing, None) => "no .venv".into(),
                _ => "no engine".into(),
            }
        );
        if dry_run {
            for step in plan(root) {
                println!("  would {step}");
            }
            continue;
        }
        let pyproject = root.join("pyproject.toml");
        if let Some(text) = new_pyproject(root) {
            std::fs::write(&pyproject, text)
                .map_err(|e| format!("{}: {e}", pyproject.display()))?;
            println!("  pyproject.toml now asks for {ENGINE_PACKAGE}=={ENGINE_VERSION}");
        }
        let options = pyenv::SetupOptions {
            upgrade: true,
            no_uv,
            ..pyenv::SetupOptions::default()
        };
        match pyenv::setup_venv(root, &bundle, &options, &mut |m| println!("  {m}")) {
            Ok(()) => {
                remember(root);
                println!("  ready");
            }
            Err(e) => {
                println!("  failed: {e}");
                failed.push(info.name);
            }
        }
    }
    if dry_run {
        println!("(dry run: nothing changed)");
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("couldn't upgrade {}", failed.join(", ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("oberon-projects-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        canonical(&dir)
    }

    fn project(parent: &Path, name: &str, pyproject: &str) -> PathBuf {
        let dir = parent.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pyproject.toml"), pyproject).unwrap();
        std::fs::write(dir.join("level.ron"), "").unwrap();
        canonical(&dir)
    }

    #[test]
    fn the_list_keeps_the_most_recent_first_without_duplicates() {
        let dir = temp("registry");
        let a = project(&dir, "a", "");
        let b = project(&dir, "b", "");
        let mut r = Registry::default();
        r.touch_at(&a, 10);
        r.touch_at(&b, 20);
        r.touch_at(&a.join("..").join("a"), 30);
        let paths: Vec<&Path> = r.projects.iter().map(|e| e.path.as_path()).collect();
        assert_eq!(paths, [a.as_path(), b.as_path()]);
        assert_eq!(r.projects[0].last_used, 30);
        // Saved and loaded back.
        let file = dir.join("cfg").join("projects.ron");
        r.save_to(&file).unwrap();
        assert_eq!(Registry::load_from(&file), r);
        assert!(r.forget(&b));
        assert!(!r.forget(&b));
        assert_eq!(r.projects.len(), 1);
        // Recent scenes add their projects, after the remembered ones.
        let all = r.with_recent(&[b.join("level.ron"), a.join("level.ron")]);
        let paths: Vec<&Path> = all.iter().map(|e| e.path.as_path()).collect();
        assert_eq!(paths, [a.as_path(), b.as_path()]);
        assert_eq!(all[1].last_used, 0);
    }

    #[test]
    fn names_and_engine_pins_come_from_pyproject() {
        let text = "[project]\nname = \"my-game\"\nversion = \"0.1.0\"\n\
                    dependencies = [\"automata-engine==0.0.9\", \"numpy\"]\n\n\
                    [tool.oberon]\nname = \"not this\"\n";
        assert_eq!(project_name(text).as_deref(), Some("my-game"));
        assert_eq!(engine_pin(text).as_deref(), Some("0.0.9"));
        let moved = with_engine_pin(text, "0.1.1").unwrap();
        assert!(
            moved.contains("\"automata-engine==0.1.1\", \"numpy\""),
            "{moved}"
        );
        assert_eq!(engine_pin(&moved).as_deref(), Some("0.1.1"));
        assert_eq!(with_engine_pin("[project]\nname = \"x\"\n", "1"), None);
        assert_eq!(project_name("name = \"top level\"\n"), None);
    }

    #[test]
    fn projects_are_found_by_folder_name_or_a_unique_start() {
        let dir = temp("find");
        let pin = format!("[project]\nname = \"coin-run\"\ndependencies = [\"automata-engine=={ENGINE_VERSION}\"]\n");
        let coin = project(&dir, "coin", &pin);
        let cave = project(&dir, "cave", "[project]\nname = \"cave-diver\"\n");
        let infos: Vec<Info> = [&coin, &cave]
            .iter()
            .map(|p| {
                Info::of(&Entry {
                    path: (*p).clone(),
                    last_used: 5,
                })
            })
            .collect();
        assert_eq!(infos[0].name, "coin-run");
        assert_eq!(infos[0].pinned.as_deref(), Some(ENGINE_VERSION));
        assert_eq!(infos[0].status(), "no-venv");
        assert!(infos[0].needs_upgrade(), "no .venv yet");
        assert_eq!(find("Coin-Run", &infos).unwrap(), coin);
        assert_eq!(find("cave", &infos).unwrap(), cave);
        assert_eq!(find(coin.to_str().unwrap(), &infos).unwrap(), coin);
        assert!(find("c", &infos).unwrap_err().contains("could be"));
        assert!(find("zzz", &infos).unwrap_err().contains("no project"));
        // A gone folder.
        let gone = Info::of(&Entry {
            path: dir.join("gone"),
            last_used: 0,
        });
        assert_eq!((gone.status(), gone.needs_upgrade()), ("missing", false));
        let table = table(&[infos[0].clone(), gone], 100);
        assert!(table.contains("coin-run  no-venv"), "{table}");
        assert!(
            table.contains("upgrade --all") && table.contains("forget --missing"),
            "{table}"
        );
    }

    #[test]
    fn a_dry_run_says_what_upgrading_would_do_and_changes_nothing() {
        let dir = temp("dry-run");
        let old = "[project]\nname = \"old\"\ndependencies = [\"automata-engine==0.0.9\"]\n";
        let root = project(&dir, "old", old);
        let steps = plan(&root);
        assert_eq!(
            steps,
            [
                format!("change pyproject.toml to ask for {ENGINE_PACKAGE}=={ENGINE_VERSION}"),
                format!("make .venv and install engine {ENGINE_VERSION} into it"),
            ]
        );
        // Named by its folder, a dry run leaves it as it was.
        upgrade(&[root.to_str().unwrap()], false, true, true).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("pyproject.toml")).unwrap(),
            old
        );
        assert!(!root.join(".venv").exists());
        // Already asking for this engine: only the .venv is left to do.
        let pin = format!(
            "[project]\nname = \"new\"\ndependencies = [\"automata-engine=={ENGINE_VERSION}\"]\n"
        );
        let current = project(&dir, "new", &pin);
        assert_eq!(plan(&current).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ages_read_briefly() {
        assert_eq!(ago(0, 100), "—");
        assert_eq!(ago(100, 130), "just now");
        assert_eq!(ago(1, 1 + 7200), "2h ago");
        assert_eq!(ago(1, 1 + 3 * 86_400), "3d ago");
    }
}
