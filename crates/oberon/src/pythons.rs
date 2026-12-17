//! Python management: which interpreters Oberon can use, and a project's
//! `.venv` (`oberon pythons`, `oberon venv`).
//!
//! The engine is a compiled wheel built for one `CPython` version (the one
//! the Oberon download brings, 3.12), so a project's `.venv` must be made
//! from a matching interpreter. `oberon pythons` says which ones are, by
//! reading the wheel's tags.
//!
//! ```text
//! oberon pythons [--json]            the interpreters found, and which can run the engine
//! oberon pythons install VERSION     get one with uv (`uv python install`)
//! oberon venv [info] [--json]        the project's .venv: Python, engine, packages
//! oberon venv rebuild [--python PATH|VERSION] [--no-uv] [--force]
//!                                    make .venv again (packages you added come back)
//! ```

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::json::Json;
use crate::pyenv::{self, Bundle, VenvState, ENGINE_PACKAGE, ENGINE_VERSION};

/// A Python version, `(major, minor, patch)`.
pub type Version = (u32, u32, u32);

/// Parses `3.12.16` (or `3.12`, or `Python 3.12.16`).
#[must_use]
pub fn parse_version(text: &str) -> Option<Version> {
    let text = text.trim();
    let text = text.strip_prefix("Python ").unwrap_or(text);
    let mut parts = text.split('.').map(|p| {
        p.chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse::<u32>()
            .ok()
    });
    let major = parts.next()??;
    let minor = parts.next()??;
    let patch = parts.next().flatten().unwrap_or(0);
    Some((major, minor, patch))
}

/// Whether the wheel called `file` installs into `CPython` `major.minor`,
/// going by its tags (`name-ver-cp312-cp312-plat.whl`; `abi3` wheels work
/// from their version up; `py3-none` everywhere).
#[must_use]
pub fn wheel_supports(file: &str, major: u32, minor: u32) -> bool {
    let stem = file.strip_suffix(".whl").unwrap_or(file);
    let parts: Vec<&str> = stem.split('-').collect();
    if parts.len() < 5 {
        return false;
    }
    let (py, abi) = (parts[parts.len() - 3], parts[parts.len() - 2]);
    py.split('.').any(|tag| {
        if let Some(v) = tag.strip_prefix("cp") {
            let Some((maj, min)) = v.split_at_checked(1) else {
                return false;
            };
            let (Ok(maj), Ok(min)) = (maj.parse::<u32>(), min.parse::<u32>()) else {
                return false;
            };
            if abi == "abi3" {
                maj == major && min <= minor
            } else {
                maj == major && min == minor
            }
        } else {
            tag == format!("py{major}") || tag == format!("py{major}{minor}")
        }
    })
}

/// The file names of this Oberon's engine wheels in the bundle.
fn engine_wheels(bundle: &Bundle) -> Vec<String> {
    let Some(dir) = &bundle.wheels else {
        return Vec::new();
    };
    let prefix = format!("{}-{ENGINE_VERSION}-", ENGINE_PACKAGE.replace('-', "_"));
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            n.starts_with(&prefix)
                && Path::new(n)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("whl"))
        })
        .collect()
}

/// The `CPython` versions the bundled engine wheel(s) install into, as
/// `3.12`-style text (`3.10+` for an abi3 wheel; empty when there are no
/// bundled wheels).
#[must_use]
pub fn engine_pythons(bundle: &Bundle) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in engine_wheels(bundle) {
        let Some(lowest) = (8..=20).find(|&minor| wheel_supports(&name, 3, minor)) else {
            continue;
        };
        let v = if name.contains("-abi3-") {
            format!("3.{lowest}+")
        } else {
            format!("3.{lowest}")
        };
        if !out.contains(&v) {
            out.push(v);
        }
    }
    out.sort();
    out
}

/// Whether the bundled engine installs into `version`; `None` when there
/// are no bundled wheels to tell by (the package index decides then).
#[must_use]
pub fn engine_supports(bundle: &Bundle, version: Version) -> Option<bool> {
    let wheels = engine_wheels(bundle);
    if wheels.is_empty() {
        return None;
    }
    Some(
        wheels
            .iter()
            .any(|w| wheel_supports(w, version.0, version.1)),
    )
}

/// One interpreter found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interpreter {
    /// Its executable.
    pub path: PathBuf,
    /// Its version, when it ran.
    pub version: Option<Version>,
    /// Where it was found: `oberon` (the bundled one), `OBERON_PYTHON`,
    /// `settings`, `PATH`, `py` (the Windows launcher) or `uv`.
    pub source: &'static str,
    /// Whether the engine installs into it (`None`: can't tell).
    pub engine: Option<bool>,
}

impl Interpreter {
    fn json(&self) -> Json {
        Json::obj([
            ("path", Json::str(self.path.display().to_string())),
            (
                "version",
                self.version
                    .map_or(Json::Null, |(a, b, c)| Json::str(format!("{a}.{b}.{c}"))),
            ),
            ("source", Json::str(self.source)),
            ("engine", self.engine.map_or(Json::Null, Json::Bool)),
        ])
    }
}

/// Asks `python` for its version (`None` when it doesn't run, like the
/// Windows Store's `python.exe` placeholder).
#[must_use]
pub fn query_version(python: &Path) -> Option<Version> {
    let out = Command::new(python)
        .args(["-c", "import sys; print('%d.%d.%d' % sys.version_info[:3])"])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_version(&String::from_utf8_lossy(&out.stdout))
}

/// Paths in the output of `py -0p` (Windows) or `uv python list
/// --only-installed`: the last whitespace-separated field that's an
/// existing file on each line.
fn paths_in(listing: &str) -> Vec<PathBuf> {
    listing
        .lines()
        .filter_map(|line| {
            // `py -0p` lines look like ` -V:3.12 *        C:\…\python.exe`.
            let at = line.find(['/', '\\']).map(|i| {
                // Back up over a drive letter.
                if i >= 2 && line.as_bytes()[i - 1] == b':' {
                    i - 2
                } else {
                    i
                }
            })?;
            let p = PathBuf::from(line[at..].trim());
            p.is_file().then_some(p)
        })
        .collect()
}

/// Every interpreter Oberon can find, the bundled one first.
#[must_use]
pub fn discover(bundle: &Bundle, prefs_python: Option<&str>) -> Vec<Interpreter> {
    let mut found: Vec<(PathBuf, &'static str)> = Vec::new();
    if let Some(p) = &bundle.python {
        found.push((p.clone(), "oberon"));
    }
    if let Some(p) = std::env::var_os("OBERON_PYTHON") {
        found.push((PathBuf::from(p), "OBERON_PYTHON"));
    }
    if let Some(p) = prefs_python.map(str::trim).filter(|p| !p.is_empty()) {
        if let Some(p) = crate::lsp::find_executable(p, &[]) {
            found.push((p, "settings"));
        }
    }
    let mut names: Vec<String> = vec!["python3".into(), "python".into()];
    names.extend((8..=15).map(|m| format!("python3.{m}")));
    for name in names {
        if let Some(p) = crate::lsp::find_executable(&name, &[]) {
            found.push((p, "PATH"));
        }
    }
    let listing = |program: &str, args: &[&str]| -> String {
        crate::lsp::find_executable(program, &[])
            .and_then(|exe| Command::new(exe).args(args).output().ok())
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    };
    if cfg!(windows) {
        for p in paths_in(&listing("py", &["-0p"])) {
            found.push((p, "py"));
        }
    }
    for p in paths_in(&listing("uv", &["python", "list", "--only-installed"])) {
        found.push((p, "uv"));
    }

    let mut out: Vec<Interpreter> = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    for (path, source) in found {
        let real = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if seen.contains(&real) {
            continue;
        }
        seen.push(real);
        let version = query_version(&path);
        out.push(Interpreter {
            engine: version.and_then(|v| engine_supports(bundle, v)),
            path,
            version,
            source,
        });
    }
    out
}

/// The interpreter `spec` means: an existing file, else a version
/// (`3.12`, `3.12.7`) matched against `found` (engine-ready ones first).
///
/// # Errors
///
/// When it's neither a file nor a version Oberon found.
pub fn resolve(spec: &str, found: &[Interpreter]) -> Result<PathBuf, String> {
    let as_path = Path::new(spec);
    if as_path.is_file() {
        return Ok(as_path.to_path_buf());
    }
    if let Some(p) = crate::lsp::find_executable(spec, &[]).filter(|_| !spec.starts_with('3')) {
        return Ok(p);
    }
    let want: Vec<u32> = spec
        .split('.')
        .map(str::parse::<u32>)
        .collect::<Result<_, _>>()
        .map_err(|_| format!("{spec:?} is neither a Python executable nor a version like 3.12"))?;
    let matches = |v: &Version| {
        let have = [v.0, v.1, v.2];
        want.iter().zip(have.iter()).all(|(a, b)| a == b)
    };
    let mut candidates: Vec<&Interpreter> = found
        .iter()
        .filter(|i| i.version.as_ref().is_some_and(matches))
        .collect();
    candidates.sort_by_key(|i| (i.engine != Some(true), i.source != "oberon"));
    candidates.first().map(|i| i.path.clone()).ok_or_else(|| {
        format!(
            "no Python {spec} found (see `oberon pythons`; `oberon pythons install {spec}` gets one with uv)"
        )
    })
}

/// What `oberon venv` says about a project's `.venv`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VenvInfo {
    /// The `.venv` folder.
    pub dir: PathBuf,
    /// Its interpreter.
    pub python: PathBuf,
    /// `version` / `version_info` from `pyvenv.cfg`.
    pub version: Option<String>,
    /// `home` from `pyvenv.cfg`: the base interpreter's folder.
    pub home: Option<String>,
    /// Made by uv (`pyvenv.cfg` has a `uv` line).
    pub uv: bool,
    /// The engine compared with this Oberon.
    pub state: VenvState,
    /// Installed distributions, `(name, version)`, sorted.
    pub packages: Vec<(String, String)>,
}

/// A `key = value` from a `pyvenv.cfg`.
#[must_use]
pub fn cfg_value(cfg: &str, key: &str) -> Option<String> {
    cfg.lines().find_map(|line| {
        let (k, v) = line.split_once('=')?;
        (k.trim().eq_ignore_ascii_case(key)).then(|| v.trim().to_string())
    })
}

/// The distributions installed in `venv`, from its `.dist-info` folders
/// (no interpreter started).
#[must_use]
pub fn packages(venv: &Path) -> Vec<(String, String)> {
    let sites: Vec<PathBuf> = if venv.join("Lib").join("site-packages").is_dir() {
        vec![venv.join("Lib").join("site-packages")]
    } else {
        std::fs::read_dir(venv.join("lib"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path().join("site-packages"))
            .collect()
    };
    let mut out: Vec<(String, String)> = sites
        .iter()
        .flat_map(|site| std::fs::read_dir(site).into_iter().flatten().flatten())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let stem = name.strip_suffix(".dist-info")?;
            let (pkg, version) = stem.rsplit_once('-')?;
            Some((pkg.replace('_', "-").to_lowercase(), version.to_string()))
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

impl VenvInfo {
    /// Reads the project's `.venv`; `None` when it has none.
    #[must_use]
    pub fn of(root: &Path) -> Option<Self> {
        let dir = pyenv::venv_dir(root);
        let python = pyenv::venv_python(&dir);
        if !python.is_file() {
            return None;
        }
        let cfg = std::fs::read_to_string(dir.join("pyvenv.cfg")).unwrap_or_default();
        Some(Self {
            version: cfg_value(&cfg, "version_info").or_else(|| cfg_value(&cfg, "version")),
            home: cfg_value(&cfg, "home"),
            uv: cfg_value(&cfg, "uv").is_some(),
            state: pyenv::venv_state(root),
            packages: packages(&dir),
            python,
            dir,
        })
    }

    fn json(&self) -> Json {
        Json::obj([
            ("dir", Json::str(self.dir.display().to_string())),
            ("python", Json::str(self.python.display().to_string())),
            (
                "version",
                self.version.clone().map_or(Json::Null, Json::str),
            ),
            ("home", self.home.clone().map_or(Json::Null, Json::str)),
            ("uv", Json::Bool(self.uv)),
            ("engine", Json::str(state_word(&self.state))),
            (
                "packages",
                Json::Arr(
                    self.packages
                        .iter()
                        .map(|(n, v)| {
                            Json::obj([
                                ("name", Json::str(n.clone())),
                                ("version", Json::str(v.clone())),
                            ])
                        })
                        .collect(),
                ),
            ),
        ])
    }
}

fn state_word(state: &VenvState) -> String {
    match state {
        VenvState::Ready => format!("{ENGINE_VERSION} (ready)"),
        VenvState::Outdated(v) => format!("{v} (this Oberon is {ENGINE_VERSION})"),
        VenvState::Behind(v) => format!("{v} (an older build than this Oberon's)"),
        VenvState::NoEngine => "not installed".into(),
        VenvState::Missing => "no .venv".into(),
    }
}

/// The packages in `before` that `after` lacks (by name), as `name==ver`.
#[must_use]
pub fn lost_packages(before: &[(String, String)], after: &[(String, String)]) -> Vec<String> {
    before
        .iter()
        .filter(|(name, _)| !after.iter().any(|(n, _)| n == name))
        .map(|(n, v)| format!("{n}=={v}"))
        .collect()
}

/// Splits `args` into positional arguments and `--flag [value]` pairs.
/// Positional arguments, and `(flag, value)` pairs.
type SplitArgs<'a> = (Vec<&'a str>, Vec<(&'a str, Option<&'a str>)>);

fn split_args<'a>(
    args: &'a [String],
    with_value: &[&str],
    command: &str,
) -> Result<SplitArgs<'a>, String> {
    let mut pos = Vec::new();
    let mut flags = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if let Some(name) = a.strip_prefix("--") {
            let (name, inline) = match name.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (name, None),
            };
            if with_value.contains(&name) {
                let value = match inline {
                    Some(v) => v,
                    None => {
                        i += 1;
                        args.get(i)
                            .map(String::as_str)
                            .ok_or_else(|| format!("{command}: --{name} needs a value"))?
                    }
                };
                flags.push((name, Some(value)));
            } else {
                flags.push((name, None));
            }
        } else {
            pos.push(a);
        }
        i += 1;
    }
    Ok((pos, flags))
}

fn reject_unknown(
    flags: &[(&str, Option<&str>)],
    ok: &[&str],
    command: &str,
) -> Result<(), String> {
    match flags.iter().find(|(f, _)| !ok.contains(f)) {
        Some((f, _)) => Err(format!("{command}: unknown option --{f}")),
        None => Ok(()),
    }
}

fn has(flags: &[(&str, Option<&str>)], name: &str) -> bool {
    flags.iter().any(|(f, _)| *f == name)
}

fn value<'a>(flags: &[(&str, Option<&'a str>)], name: &str) -> Option<&'a str> {
    flags.iter().find(|(f, _)| *f == name).and_then(|(_, v)| *v)
}

fn version_text(v: Option<Version>) -> String {
    v.map_or_else(|| "?".into(), |(a, b, c)| format!("{a}.{b}.{c}"))
}

/// `oberon pythons …`.
///
/// # Errors
///
/// The message for a failure.
pub fn pythons_command(args: &[String]) -> Result<(), String> {
    let (pos, flags) = split_args(args, &[], "oberon pythons")?;
    let bundle = Bundle::find();
    match pos.first().copied() {
        None | Some("list") => {
            reject_unknown(&flags, &["json"], "oberon pythons")?;
            let prefs = crate::project::Prefs::load();
            let found = discover(&bundle, prefs.python.as_deref());
            let wants = engine_pythons(&bundle);
            if has(&flags, "json") {
                let doc = Json::obj([
                    ("protocol", Json::Int(1)),
                    ("engine", Json::str(ENGINE_VERSION)),
                    (
                        "engine_pythons",
                        Json::Arr(wants.iter().cloned().map(Json::str).collect()),
                    ),
                    (
                        "pythons",
                        Json::Arr(found.iter().map(Interpreter::json).collect()),
                    ),
                ]);
                println!("{}", doc.dump());
                return Ok(());
            }
            if found.is_empty() {
                println!("no Python found. Oberon's download brings its own; or install one (python.org, your package manager, or `uv python install 3.12`)");
                return Ok(());
            }
            let ver_w = 8;
            let src_w = found
                .iter()
                .map(|i| i.source.len())
                .max()
                .unwrap_or(6)
                .max(6);
            println!(
                "{:<ver_w$}  {:<src_w$}  {:<7}  PATH",
                "VERSION", "FROM", "ENGINE"
            );
            for i in &found {
                let engine = match i.engine {
                    Some(true) => "yes",
                    Some(false) => "no",
                    None => "?",
                };
                println!(
                    "{:<ver_w$}  {:<src_w$}  {:<7}  {}",
                    version_text(i.version),
                    i.source,
                    engine,
                    i.path.display()
                );
            }
            if wants.is_empty() {
                println!("\nthere are no bundled engine wheels: the engine comes from the package index, for the Pythons it's published for");
            } else {
                println!(
                    "\nthe engine ({ENGINE_PACKAGE} {ENGINE_VERSION}) is built for CPython {}; a project's .venv needs one of those",
                    wants.join(", ")
                );
            }
            let example = wants.first().map_or("3.12", |v| v.trim_end_matches('+'));
            println!("change a project's Python with `oberon venv rebuild --python {example}` (or a path)");
            Ok(())
        }
        Some("install") => {
            reject_unknown(&flags, &[], "oberon pythons install")?;
            let wanted = pos
                .get(1)
                .map(|v| (*v).to_string())
                .or_else(|| {
                    engine_pythons(&bundle)
                        .first()
                        .map(|v| v.trim_end_matches('+').to_string())
                })
                .unwrap_or_else(|| "3.12".into());
            let Some(uv) = crate::lsp::find_executable("uv", &[]) else {
                let own = bundle
                    .python
                    .as_deref()
                    .and_then(query_version)
                    .map(|v| {
                        format!(
                            " Oberon's own Python is {} ({}).",
                            version_text(Some(v)),
                            bundle
                                .python
                                .as_deref()
                                .map(Path::display)
                                .map(|d| d.to_string())
                                .unwrap_or_default()
                        )
                    })
                    .unwrap_or_default();
                return Err(format!(
                    "installing Python {wanted} needs uv (https://docs.astral.sh/uv/), or install it from python.org or your package manager.{own}"
                ));
            };
            println!("uv python install {wanted}");
            let status = Command::new(uv)
                .args(["python", "install", &wanted])
                .status()
                .map_err(|e| format!("cannot run uv: {e}"))?;
            if status.success() {
                println!("done; `oberon pythons` lists it");
                Ok(())
            } else {
                Err(format!("uv python install {wanted} failed"))
            }
        }
        Some(other) => Err(format!(
            "unknown `oberon pythons` command {other:?} (list, install)"
        )),
    }
}

/// `oberon venv …`. `project` finds the project from an optional folder.
///
/// # Errors
///
/// The message for a failure.
pub fn venv_command(
    args: &[String],
    project: &dyn Fn(Option<&Path>) -> PathBuf,
) -> Result<(), String> {
    let (pos, flags) = split_args(args, &["python"], "oberon venv")?;
    let (sub, folder) = match pos.first().copied() {
        Some(s @ ("info" | "rebuild")) => (s, pos.get(1).copied()),
        Some(other) if Path::new(other).is_dir() => ("info", Some(other)),
        None => ("info", None),
        Some(other) => {
            return Err(format!(
                "unknown `oberon venv` command {other:?} (info, rebuild)"
            ))
        }
    };
    let root = project(folder.map(Path::new));
    match sub {
        "info" => {
            reject_unknown(&flags, &["json"], "oberon venv")?;
            let info = VenvInfo::of(&root);
            if has(&flags, "json") {
                let doc = Json::obj([
                    ("protocol", Json::Int(1)),
                    ("project", Json::str(root.display().to_string())),
                    ("venv", info.as_ref().map_or(Json::Null, VenvInfo::json)),
                ]);
                println!("{}", doc.dump());
                return Ok(());
            }
            let Some(info) = info else {
                println!(
                    "{} has no .venv; make it with `oberon setup`",
                    root.display()
                );
                return Ok(());
            };
            println!("project:  {}", root.display());
            println!(
                "venv:     {}{}",
                info.dir.display(),
                if info.uv { " (made by uv)" } else { "" }
            );
            println!(
                "python:   {} {}",
                info.version.as_deref().unwrap_or("?"),
                info.home
                    .as_deref()
                    .map(|h| format!("(from {h})"))
                    .unwrap_or_default()
            );
            println!("engine:   {}", state_word(&info.state));
            let extra: Vec<String> = info
                .packages
                .iter()
                .filter(|(n, _)| {
                    !matches!(n.as_str(), "pip" | "setuptools" | "wheel") && n != ENGINE_PACKAGE
                })
                .map(|(n, v)| format!("{n} {v}"))
                .collect();
            println!(
                "packages: {} ({})",
                info.packages.len(),
                if extra.is_empty() {
                    "just the engine".into()
                } else {
                    extra.join(", ")
                }
            );
            match info.state {
                VenvState::Outdated(_) => println!(
                    "\nupgrade the engine: `oberon setup --upgrade` (or `oberon projects upgrade`)"
                ),
                VenvState::Behind(_) => println!("\n{}", pyenv::behind_hint()),
                VenvState::NoEngine => println!("\ninstall the engine: `oberon setup`"),
                _ => {}
            }
            if let Some(v) = info.version.as_deref().and_then(parse_version) {
                if engine_supports(&Bundle::find(), v) == Some(false) {
                    println!(
                        "\nthis .venv's Python {} can't run this Oberon's engine (built for {}): `oberon venv rebuild`",
                        version_text(Some(v)),
                        engine_pythons(&Bundle::find()).join(", ")
                    );
                }
            }
            Ok(())
        }
        _ => {
            reject_unknown(&flags, &["python", "no-uv", "force"], "oberon venv rebuild")?;
            rebuild(
                &root,
                value(&flags, "python"),
                has(&flags, "no-uv"),
                has(&flags, "force"),
            )
        }
    }
}

/// `oberon venv rebuild`: a fresh `.venv` (from `python`, if given), with
/// the packages the old one had put back.
fn rebuild(root: &Path, python: Option<&str>, no_uv: bool, force: bool) -> Result<(), String> {
    let bundle = Bundle::find();
    let base = match python {
        Some(spec) => {
            let prefs = crate::project::Prefs::load();
            let found = discover(&bundle, prefs.python.as_deref());
            let path = resolve(spec, &found)?;
            let version =
                query_version(&path).ok_or_else(|| format!("{} doesn't run", path.display()))?;
            if engine_supports(&bundle, version) == Some(false) && !force {
                return Err(format!(
                    "Python {} can't run this Oberon's engine, which is built for CPython {} \
                     (--force tries anyway, for a wheel from the package index)",
                    version_text(Some(version)),
                    engine_pythons(&bundle).join(", ")
                ));
            }
            println!(
                "using Python {} ({})",
                version_text(Some(version)),
                path.display()
            );
            Some(path)
        }
        None => None,
    };
    let venv = pyenv::venv_dir(root);
    let before = packages(&venv);
    if venv.exists() {
        println!("removing {}", venv.display());
        std::fs::remove_dir_all(&venv).map_err(|e| {
            format!(
                "{}: {e} (is Oberon or an editor using it? close them and try again)",
                venv.display()
            )
        })?;
    }
    let options = pyenv::SetupOptions {
        base_python: base,
        upgrade: false,
        no_uv,
    };
    pyenv::setup_venv(root, &bundle, &options, &mut |m| println!("  {m}"))?;
    let lost = lost_packages(&before, &packages(&venv));
    if !lost.is_empty() {
        println!("putting back {}", lost.join(", "));
        let python = pyenv::venv_python(&venv);
        let mut cmd = Command::new(&python);
        cmd.args(["-m", "pip", "install", "--disable-pip-version-check"]);
        if let Some(dir) = &bundle.wheels {
            cmd.arg("--find-links").arg(dir);
        }
        let ok = cmd
            .args(&lost)
            .current_dir(root)
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return Err(format!(
                ".venv is made, but these didn't come back: {} (install them with `oberon pip install …`)",
                lost.join(" ")
            ));
        }
    }
    crate::projects::remember(root);
    println!("ready: {}", state_word(&pyenv::venv_state(root)));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_parse_loosely() {
        assert_eq!(parse_version("3.12.16\n"), Some((3, 12, 16)));
        assert_eq!(parse_version("Python 3.11.4"), Some((3, 11, 4)));
        assert_eq!(parse_version("3.13"), Some((3, 13, 0)));
        assert_eq!(parse_version("3.14.0rc1"), Some((3, 14, 0)));
        assert_eq!(parse_version("three"), None);
    }

    #[test]
    fn wheel_tags_say_which_pythons_they_install_into() {
        let cp312 = "automata_engine-0.1.0-cp312-cp312-manylinux_2_34_x86_64.whl";
        assert!(wheel_supports(cp312, 3, 12));
        assert!(!wheel_supports(cp312, 3, 11));
        assert!(!wheel_supports(cp312, 3, 13));
        let abi3 = "automata_engine-0.1.0-cp310-abi3-win_amd64.whl";
        assert!(wheel_supports(abi3, 3, 10) && wheel_supports(abi3, 3, 13));
        assert!(!wheel_supports(abi3, 3, 9));
        let pure = "pytest-8.3.0-py3-none-any.whl";
        assert!(wheel_supports(pure, 3, 12));
        assert!(!wheel_supports("broken.whl", 3, 12));
    }

    #[test]
    fn the_bundle_says_which_pythons_the_engine_wants() {
        let dir = std::env::temp_dir().join(format!("oberon-pythons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bundle = Bundle {
            python: None,
            wheels: Some(dir.clone()),
        };
        assert_eq!(
            engine_supports(&bundle, (3, 12, 0)),
            None,
            "no engine wheel"
        );
        std::fs::write(
            dir.join(format!(
                "automata_engine-{ENGINE_VERSION}-cp312-cp312-manylinux_2_34_x86_64.whl"
            )),
            "",
        )
        .unwrap();
        std::fs::write(
            dir.join("automata_engine-0.0.1-cp311-cp311-linux_x86_64.whl"),
            "",
        )
        .unwrap();
        assert_eq!(engine_pythons(&bundle), ["3.12"]);
        assert_eq!(engine_supports(&bundle, (3, 12, 4)), Some(true));
        assert_eq!(
            engine_supports(&bundle, (3, 11, 9)),
            Some(false),
            "an older engine's wheel doesn't count"
        );
        assert_eq!(engine_pythons(&Bundle::default()), Vec::<String>::new());
        std::fs::write(
            dir.join(format!(
                "automata_engine-{ENGINE_VERSION}-cp310-abi3-win_amd64.WHL"
            )),
            "",
        )
        .unwrap();
        assert_eq!(engine_pythons(&bundle), ["3.10+", "3.12"]);
        assert_eq!(engine_supports(&bundle, (3, 13, 0)), Some(true));
    }

    #[test]
    fn versions_resolve_to_the_engine_ready_interpreter() {
        let found = vec![
            Interpreter {
                path: "/usr/bin/python3.12".into(),
                version: Some((3, 12, 3)),
                source: "PATH",
                engine: Some(false),
            },
            Interpreter {
                path: "/opt/oberon/python/bin/python3".into(),
                version: Some((3, 12, 16)),
                source: "oberon",
                engine: Some(true),
            },
            Interpreter {
                path: "/usr/bin/python3.11".into(),
                version: Some((3, 11, 9)),
                source: "PATH",
                engine: Some(false),
            },
        ];
        assert_eq!(
            resolve("3.12", &found).unwrap(),
            PathBuf::from("/opt/oberon/python/bin/python3")
        );
        assert_eq!(
            resolve("3.12.3", &found).unwrap(),
            PathBuf::from("/usr/bin/python3.12")
        );
        assert_eq!(
            resolve("3.11", &found).unwrap(),
            PathBuf::from("/usr/bin/python3.11")
        );
        assert!(resolve("3.9", &found)
            .unwrap_err()
            .contains("no Python 3.9"));
        assert!(resolve("banana", &found).unwrap_err().contains("neither"));
    }

    #[test]
    fn venvs_are_read_without_starting_python() {
        let root = std::env::temp_dir().join(format!("oberon-venvinfo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(VenvInfo::of(&root), None);
        let venv = pyenv::venv_dir(&root);
        let python = pyenv::venv_python(&venv);
        std::fs::create_dir_all(python.parent().unwrap()).unwrap();
        std::fs::write(&python, "").unwrap();
        std::fs::write(
            venv.join("pyvenv.cfg"),
            "home = /opt/py/bin\nimplementation = CPython\nuv = 0.5.1\nversion_info = 3.12.16\n",
        )
        .unwrap();
        let site = if cfg!(windows) {
            venv.join("Lib").join("site-packages")
        } else {
            venv.join("lib").join("python3.12").join("site-packages")
        };
        for d in [
            format!("automata_engine-{ENGINE_VERSION}.dist-info"),
            "Pillow-11.0.0.dist-info".into(),
            "pytest-8.3.0.dist-info".into(),
        ] {
            std::fs::create_dir_all(site.join(d)).unwrap();
        }
        let info = VenvInfo::of(&root).unwrap();
        assert_eq!(info.version.as_deref(), Some("3.12.16"));
        assert_eq!(info.home.as_deref(), Some("/opt/py/bin"));
        assert!(info.uv);
        assert_eq!(info.state, VenvState::Ready);
        assert_eq!(
            info.packages,
            [
                ("automata-engine".to_string(), ENGINE_VERSION.to_string()),
                ("pillow".into(), "11.0.0".into()),
                ("pytest".into(), "8.3.0".into()),
            ]
        );
        // A rebuild puts back what the new .venv lacks.
        let after = vec![
            ("automata-engine".to_string(), ENGINE_VERSION.to_string()),
            ("pytest".into(), "8.3.0".into()),
        ];
        assert_eq!(lost_packages(&info.packages, &after), ["pillow==11.0.0"]);
    }

    #[test]
    fn launcher_listings_give_their_paths() {
        let dir = std::env::temp_dir().join(format!("oberon-listing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let py = dir.join("python3.12");
        std::fs::write(&py, "").unwrap();
        let listing = format!(
            "cpython-3.12.7-linux-x86_64-gnu    {}\ncpython-3.13.0-linux-x86_64-gnu    <download available>\n",
            py.display()
        );
        assert_eq!(paths_in(&listing), [py]);
    }

    #[test]
    fn arguments_split_into_positions_and_flags() {
        let args: Vec<String> = ["rebuild", "--python", "3.12", "--no-uv", "game", "--json=1"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let (pos, flags) = split_args(&args, &["python"], "x").unwrap();
        assert_eq!(pos, ["rebuild", "game"]);
        assert_eq!(value(&flags, "python"), Some("3.12"));
        assert!(has(&flags, "no-uv"));
        assert!(reject_unknown(&flags, &["python", "no-uv"], "x")
            .unwrap_err()
            .contains("--json"));
        let bad: Vec<String> = vec!["--python".into()];
        assert!(split_args(&bad, &["python"], "x").is_err());
    }
}
