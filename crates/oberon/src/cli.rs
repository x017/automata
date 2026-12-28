//! The `oberon` command line: the editor plus everything around a project.
//!
//! ```text
//! oberon [open] [SCENE|FOLDER]   the editor
//! oberon new NAME [--template 3d|2d|empty]
//! oberon setup | run | test | export | bench | python | pip | doctor
//! oberon projects | pythons | venv | self
//! ```
//!
//! Exit codes: 0 success, 1 failure, 2 bad usage. `run`, `test`, `python`
//! and `pip` pass on the exit code of what they ran.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::{Command as Process, ExitCode};

use crate::newproject::{self, Template};
use crate::pyenv::{self, Bundle, SetupOptions, VenvState, ENGINE_VERSION};

/// Exit code for a bad command line.
pub const USAGE_ERROR: u8 = 2;

const HELP: &str = "\
oberon — the AUTOMATA editor and command line

usage:
  oberon [open] [SCENE|FOLDER]   open the editor (a project folder opens its main scene)
  oberon new NAME [--template 3d|2d|empty]
                                 make a project, with its own Python in .venv
  oberon setup [--upgrade]       make or repair the project's .venv
  oberon run [SCENE]             play a scene in a window, without the editor
                                 (--headless --frames N --input --report
                                 --screenshot for tools and CI)
  oberon test [ARGS…] [--json]   run the project's tests/ headless
  oberon check [PROJECT] [--lang CODE] [--json]
                                 what the build needs, before building: the
                                 scene, scripts, fonts and string tables
                                 (--lang: one language's)
  oberon export [--target linux|windows|macos|android|all]
                                 build the game (also: export check|init|stage,
                                 and steampipe: the scripts that upload it)
  oberon bench SCENE [--frames N] [--out stats.json]
                                 time a scene in headless Play
  oberon schema [COMPONENT] [--list]
                                 every scene component and field, as JSON Schema
  oberon scene [FILE] [--calls JSON] [--new empty|starter] [--dry-run]
                                 read or change a scene file with editor link calls
  oberon ui [check|convert|schema]
                                 check UI documents, or turn .ui.ron into .ui.json
                                 and back (the universal UI format)
  oberon studio [FOLDER]         Oberon Studio: design the game's menus and HUDs
                                 (the project's ui/ folder) in a Figma-style tool
  oberon serve [SCENE|FOLDER] [--port N] [--link-file PATH] [--until-stdin-closes]
                                 the editor without a window, for tools (AI link on)
  oberon python [ARGS…]          the project's own Python
  oberon pip [ARGS…]             install packages into the project's Python
  oberon doctor                  check the GPU, Python, .venv and editor support

  oberon projects [list|open|path|add|forget|upgrade]
                                 the projects you've made or opened
  oberon pythons [list|install VERSION]
                                 the Pythons Oberon can use, and which run the engine
  oberon venv [info|rebuild --python VERSION]
                                 the project's .venv: what's in it, or make it again
  oberon self [update|uninstall] this Oberon: update or remove it

  oberon help [COMMAND]          this, or a command's details (also COMMAND --help)
  oberon --version [--json]

Commands that work on a project find it from the current folder: the nearest
folder upwards with a pyproject.toml, .venv or build.ron.
Exit codes: 0 success, 1 failure, 2 bad usage.
--json (run, test, export, export check, --version) prints one JSON object
on stdout for tools and AI assistants; its \"protocol\" says its shape.
`oberon scene` always answers in JSON.";

/// The help text of one command.
#[must_use]
pub fn command_help(command: &str) -> Option<&'static str> {
    Some(match command {
        "open" => {
            "\
usage: oberon open [SCENE|FOLDER]

Opens the editor. A scene file opens as is; a project folder opens its main
scene (pyproject.toml's [tool.oberon] scene, else level.ron, else its only
scene). With nothing, the editor starts with a fresh scene."
        }
        "check" => {
            "\
usage: oberon check [PROJECT] [--lang CODE] [--json]

Says what the build would need: the start scene loads, every script, model,
material, sound and font it names ships, and the string tables are readable.
Nothing is built.

--lang CODE checks one language: its @font, and the keys it has no text for
(`oberon check --lang ja`). A code the tables don't have is an error. --json
prints the same as one object."
        }
        "new" => {
            "\
usage: oberon new NAME [--template 3d|2d|empty] [--python PATH] [--no-venv]

Makes the folder NAME with a ready-to-play project:
  level.ron, scripts/player.py (typed), tests/test_level.py, models/,
  sounds/, README.md, .gitignore, build.ron, pyproject.toml (pinning
  automata-engine to this Oberon's version), pyrightconfig.json and
  .vscode/settings.json pointing at .venv.
Then makes .venv from Oberon's bundled Python and wheels, offline (with uv
when it's installed), so completions work in VS Code and PyCharm at once.

  --template   3d (default): walk and jump around a yard of crates
               2d: a side-on platformer
               empty: a sun, a sky and a camera
  --python     the interpreter to make .venv from (default: the bundled one,
               else python3 on the PATH)
  --no-venv    skip .venv (run `oberon setup` later)"
        }
        "setup" => {
            "\
usage: oberon setup [PROJECT] [--upgrade] [--python PATH] [--no-uv]

Makes the project's .venv if it's missing (after cloning, say), installs the
automata-engine wheel matching this Oberon, plus basedpyright and pytest when
Oberon carries them. Offline when Oberon has bundled wheels.

  --upgrade    reinstall the engine at this Oberon's version
  --python     the interpreter to make .venv from
  --no-uv      use python -m venv and pip even if uv is installed"
        }
        "run" => {
            "\
usage: oberon run [SCENE] [--headless] [--frames N]
       oberon run [SCENE] --headless --frames N [--input moves.json]
                  [--report out.json] [--screenshot out.png] [--size 1280x720] [--json]

Plays SCENE (default: the project's main scene) in a window with the
project's Python, like an exported game.

  --headless    no window (for CI); implies a fixed 1/60 s step
  --frames N    stop after N frames

For tools and AI assistants (these imply --headless and need --frames):
  --input F     press keys and buttons on chosen frames, and take pictures:
                a JSON list like [{\"frame\": 1, \"hold\": \"d\", \"frames\": 60},
                {\"frame\": 90, \"tap\": \"space\"}, {\"frame\": 120, \"screenshot\": \"jump.png\"}]
                (also \"down\", \"up\", and \"move\": [x, y] for the mouse)
  --report F    write what happened as JSON: frames run, the script error
                with its file and line, the log, every entity's position,
                rotation, scale and attributes, and the pictures
  --screenshot F  save the last frame as a PNG (needs a GPU; without one
                the report says so and the run still passes)
  --size WxH    the picture size, and what ctx.screen.size reports (1280x720)
  --json        print the report on stdout (the game's own output goes to
                stderr)
Exits 1 when a script raised an error."
        }
        "test" => {
            "\
usage: oberon test [ARGS…] [--json]

Runs the project's tests/ with its own Python: pytest when the project has it
(ARGS go to pytest), else Oberon's small runner, which calls every test_*
function in tests/test_*.py. Exits non-zero when a test fails.

  --json   print the results on stdout as one JSON object (every test's id,
           outcome, seconds and failure message); the usual output goes to
           stderr"
        }
        "export" => {
            "\
usage: oberon export [PROJECT] [--target linux|windows|macos|android|web|all] [--template DIR]
       oberon export check [PROJECT]
       oberon export init [PROJECT] [--scene SCENE.ron] [--name NAME]
       oberon export serve [PROJECT | FOLDER] [--port 8000]
       oberon export stage [PROJECT] [--out DIR] [--zip FILE]
       oberon export keygen FILE [--name NAME]
       oberon export templates path|list|download|install|dev|pack …

Builds the game into build/ using the project's build.ron (what
automata-cli does). `--json` (on export and export check) prints the result
as JSON: the problems found, with their file and entity, and what was built."
        }
        "bench" => {
            "\
usage: oberon bench SCENE [--frames N] [--warmup N] [--seconds S] [--python P] [--out stats.json]

Runs SCENE the way Play does, without a window, and prints frame-time
statistics as JSON."
        }
        "serve" => {
            "\
usage: oberon serve [SCENE|FOLDER] [--port N] [--link-file PATH] [--until-stdin-closes]

Runs the editor without a window, with its AI link (the editor link) on, so
tools and AI assistants can build, play and look at a scene on a machine
with no display, or in CI. Everything the link does works: edits with undo,
Play and Stop, the console, and view.picture (the wireframe without a GPU).

SCENE or FOLDER is what `oberon open` takes (default: the current project's
main scene). --port picks the port (default: the one in Settings → AI Link,
7850; 0 picks a free one). It writes link.json (port and token) where the
editor does, so tools find it the same way, or at --link-file PATH (a tool
that starts it for itself, leaving a running editor's file alone). When the
link listens it prints one JSON line: protocol, name, port, url, link_file
and scene. The console goes to stderr. It runs until stopped (Ctrl+C), or with
--until-stdin-closes until its stdin closes (how a tool that started it
stops it cleanly). It never changes your settings."
        }
        "scene" => {
            "\
usage: oberon scene [FILE] [--calls JSON] [--new empty|starter] [--dry-run]

Reads or changes a scene (or prefab) file with the editor link's calls, so a
tool edits files exactly as it would edit the open editor: entity.create,
entity.edit, component.add, tiles.paint, prefab.instantiate… The calls come
from --calls or stdin: one {\"method\": …, \"params\": {…}} object or a list of
them, run in order on one copy of the scene. Entities can be named by id or
by name. When they all succeed and changed something, the file is saved; the
first error stops the rest and nothing is saved. --new makes FILE when it is
missing (empty, or the starter scene); --dry-run never saves. Without calls
it prints the scene tree; without FILE only hello and scene.kinds work.

Prints one JSON object: protocol, ok, scene, saved, results (one per call),
and error (call, method, code, message) when one failed. Exit 0 or 1.
See the wiki page \"The editor link\" for every method."
        }
        "schema" => {
            "\
usage: oberon schema [COMPONENT] [--list]

Prints the JSON Schema of scene files: every component and field, with its
type, default, range and description, made from the engine's own types (so
it matches this Oberon). COMPONENT prints just that one (point_light,
rigid_body…); --list names them all. What automata-cli schema does."
        }
        "ui" => crate::ui_format::HELP,
        "python" => {
            "\
usage: oberon python [ARGS…]

Runs the project's Python (.venv) with ARGS: `oberon python -m pytest -x`,
`oberon python tools/make_level.py`."
        }
        "pip" => {
            "\
usage: oberon pip [ARGS…]

Runs pip for the project's Python: `oberon pip install numpy`. Uses uv's pip
when the venv was made by uv."
        }
        "studio" => {
            "\
usage: oberon studio [FOLDER|FILE] [--screenshot FILE] [--size WxH]

Opens Oberon Studio, the UI designer that comes with Oberon (also its own
program: oberon-studio). It shows the project's ui/ folder as one design
file: every screen is a frame on an infinite canvas, each subfolder of ui/ a
page. Edits save as you go, in the same universal UI format the game and
Oberon's own UI editor read, so both editors work on the same files.
FOLDER defaults to the project around the current folder. --screenshot
draws the window into a PNG without opening it (for CI and tools)."
        }
        "doctor" => {
            "\
usage: oberon doctor [PROJECT]

Checks what Oberon needs and says how to fix what's missing: the GPU, the
bundled Python and wheels, the project's .venv and engine version, and the
language server behind code completion. Exits 1 when something is broken."
        }
        "projects" => {
            "\
usage: oberon projects [list] [--json]
       oberon projects open NAME|FOLDER
       oberon projects path NAME
       oberon projects add [FOLDER]
       oberon projects forget NAME|FOLDER | --missing
       oberon projects upgrade [NAME…] [--all] [--dry-run] [--no-uv]

The projects Oberon knows: every one made with `oberon new`, set up with
`oberon setup` or opened in the editor (kept in projects.ron in Oberon's
settings folder). The list shows each one's name, its .venv's state (ready,
outdated, no-venv, no-engine, missing), the engine in it and when it was
last used. NAME is the pyproject.toml name, or a unique start of it.
open starts the editor on it; path prints its folder
(cd \"$(oberon projects path mygame)\"); forget only drops it from the list.
upgrade moves projects to this Oberon's engine: it re-pins
automata-engine in pyproject.toml and reinstalls it in .venv (the current
project, the ones named, or --all that need it)."
        }
        "pythons" => {
            "\
usage: oberon pythons [list] [--json]
       oberon pythons install [VERSION]

Lists the Python interpreters Oberon finds (its own, OBERON_PYTHON, the one
in Settings, PATH, the Windows py launcher and uv's) with their versions,
and says which can run the engine: it's a compiled wheel built for one
CPython version, so a project's .venv must come from a matching one.
install gets VERSION (default: the engine's) with `uv python install`.
Switch a project with `oberon venv rebuild --python VERSION|PATH`."
        }
        "venv" => {
            "\
usage: oberon venv [info] [FOLDER] [--json]
       oberon venv rebuild [FOLDER] [--python VERSION|PATH] [--no-uv] [--force]

info shows the project's .venv: its Python and where it came from, the
engine version against this Oberon's, and the packages installed.
rebuild deletes .venv and makes it again, from another Python with
--python (3.12, 3.12.7 or a path; checked against the engine wheel, --force
skips that), then puts back the packages the old one had. For a broken
.venv, or after moving or upgrading Python."
        }
        "self" => {
            "\
usage: oberon self [--json]
       oberon self update [--version V] [--check] [--force]
       oberon self uninstall [--purge] [-y]

This Oberon's install. With nothing, where it is and where updates come
from. update downloads the newest Oberon (or V) and switches to it, keeping
the previous version; --check only says whether there's a newer one.
uninstall removes Oberon, its command and its menu entry; --purge also its
settings. Projects are never touched. Both need an Oberon installed with
install.sh or install.ps1 (they read its install.json)."
        }
        _ => return None,
    })
}

/// A parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Open the editor, optionally on a scene or folder.
    Open(Option<PathBuf>),
    /// Make a project.
    New {
        /// The folder to make.
        dir: PathBuf,
        /// What it starts with.
        template: Template,
        /// The interpreter to make `.venv` from.
        python: Option<PathBuf>,
        /// Skip `.venv`.
        no_venv: bool,
    },
    /// Make or repair `.venv`.
    Setup {
        /// The project (default: found from the current folder).
        project: Option<PathBuf>,
        /// Reinstall the engine.
        upgrade: bool,
        /// The interpreter to make `.venv` from.
        python: Option<PathBuf>,
        /// Don't use uv.
        no_uv: bool,
    },
    /// Play a scene without the editor.
    Run {
        /// The scene (default: the project's main scene).
        scene: Option<PathBuf>,
        /// No window.
        headless: bool,
        /// Stop after this many frames.
        frames: Option<u64>,
        /// A run for tools: scripted input, a report, pictures.
        report: Option<RunReport>,
    },
    /// Run the tests.
    Test(Vec<String>),
    /// `automata-cli`'s command line.
    Export(Vec<String>),
    /// Headless Play timing.
    Bench(Vec<String>),
    /// The scene format as JSON Schema.
    Schema(Vec<String>),
    /// Editor link calls on a scene file.
    Scene(Vec<String>),
    /// `oberon ui check|convert|schema`.
    UiFormat(Vec<String>),
    /// Oberon Studio, the UI designer, with these arguments.
    Studio(Vec<String>),
    /// The editor without a window, its link on.
    Serve {
        /// The scene or project folder.
        path: Option<PathBuf>,
        /// `--port`.
        port: Option<u16>,
        /// `--link-file`.
        link_file: Option<PathBuf>,
        /// `--until-stdin-closes`.
        until_stdin_closes: bool,
    },
    /// The project's Python.
    Python(Vec<String>),
    /// The project's pip.
    Pip(Vec<String>),
    /// Diagnostics.
    Doctor(Option<PathBuf>),
    /// `oberon projects …`.
    Projects(Vec<String>),
    /// `oberon pythons …`.
    Pythons(Vec<String>),
    /// `oberon venv …`.
    Venv(Vec<String>),
    /// `oberon self …`.
    SelfCmd(Vec<String>),
    /// Help, for everything or one command.
    Help(Option<String>),
    /// The version (as JSON for tools).
    Version {
        /// Print `{"name", "version", "protocol"}`.
        json: bool,
    },
}

/// What a headless run for tools does besides running (`oberon run
/// --input/--report/--screenshot/--json`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    /// The scripted input (JSON).
    pub input: Option<PathBuf>,
    /// Where to write the report.
    pub report: Option<PathBuf>,
    /// Where to save the last frame.
    pub screenshot: Option<PathBuf>,
    /// The picture size.
    pub size: (u32, u32),
    /// Print the report on stdout.
    pub json: bool,
}

/// Parses a command line (without the program name).
///
/// # Errors
///
/// Returns the message for a bad command line.
pub fn parse(args: &[String]) -> Result<Command, String> {
    let Some(first) = args.first() else {
        return Ok(Command::Open(None));
    };
    let rest = &args[1..];
    // `oberon COMMAND --help` / `-h` (except where the arguments belong to
    // someone else).
    let passthrough = ["python", "pip", "test", "export", "studio"];
    if !passthrough.contains(&first.as_str())
        && rest.iter().any(|a| a == "--help" || a == "-h")
        && command_help(first).is_some()
    {
        return Ok(Command::Help(Some(first.clone())));
    }
    match first.as_str() {
        "-h" | "--help" | "help" => Ok(Command::Help(rest.first().cloned())),
        "-V" | "--version" | "version" => {
            let (pos, flags) = split(rest, &[], &["json"])?;
            at_most(&pos, 0, "--version")?;
            Ok(Command::Version {
                json: flag(&flags, "json").is_some(),
            })
        }
        // The old spelling.
        "--bench" | "bench" => Ok(Command::Bench(rest.to_vec())),
        "open" => {
            let (pos, _) = split(rest, &[], &[])?;
            at_most(&pos, 1, "open")?;
            Ok(Command::Open(pos.first().map(PathBuf::from)))
        }
        "new" => {
            let (pos, flags) = split(rest, &["template", "python"], &["no-venv"])?;
            at_most(&pos, 1, "new")?;
            let name = pos
                .first()
                .ok_or("oberon new needs a NAME (try `oberon new mygame`)")?;
            let template = match flag(&flags, "template") {
                None => Template::ThreeD,
                Some(t) => Template::parse(t)
                    .ok_or_else(|| format!("unknown template {t:?} (use 3d, 2d or empty)"))?,
            };
            Ok(Command::New {
                dir: PathBuf::from(name),
                template,
                python: flag(&flags, "python").map(PathBuf::from),
                no_venv: flag(&flags, "no-venv").is_some(),
            })
        }
        "setup" => {
            let (pos, flags) = split(rest, &["python"], &["upgrade", "no-uv"])?;
            at_most(&pos, 1, "setup")?;
            Ok(Command::Setup {
                project: pos.first().map(PathBuf::from),
                upgrade: flag(&flags, "upgrade").is_some(),
                python: flag(&flags, "python").map(PathBuf::from),
                no_uv: flag(&flags, "no-uv").is_some(),
            })
        }
        "run" => parse_run(rest),
        "test" => Ok(Command::Test(rest.to_vec())),
        "schema" => Ok(Command::Schema(rest.to_vec())),
        "ui" => Ok(Command::UiFormat(rest.to_vec())),
        "studio" => Ok(Command::Studio(rest.to_vec())),
        "serve" => {
            let (pos, flags) = split(rest, &["port", "link-file"], &["until-stdin-closes"])?;
            at_most(&pos, 1, "serve")?;
            let port = flag(&flags, "port")
                .map(|p| {
                    p.parse::<u16>()
                        .map_err(|_| format!("--port takes a number from 0 to 65535, not {p}"))
                })
                .transpose()?;
            Ok(Command::Serve {
                path: pos.first().map(PathBuf::from),
                port,
                link_file: flag(&flags, "link-file").map(PathBuf::from),
                until_stdin_closes: flag(&flags, "until-stdin-closes").is_some(),
            })
        }
        "scene" => {
            let (pos, flags) = split(rest, &["calls", "new"], &["dry-run"])?;
            at_most(&pos, 1, "scene")?;
            let new = flag(&flags, "new").map(str::to_string);
            if let Some(n) = new
                .as_deref()
                .filter(|n| !matches!(*n, "empty" | "starter"))
            {
                return Err(format!("--new takes empty or starter, not {n}"));
            }
            let mut out = vec![pos.first().cloned().unwrap_or_default()];
            out.push(new.unwrap_or_default());
            out.push(flag(&flags, "dry-run").map_or("", |_| "1").to_string());
            if let Some(calls) = flag(&flags, "calls") {
                out.push(calls.to_string());
            }
            Ok(Command::Scene(out))
        }
        "check" => {
            let (pos, flags) = split(rest, &["lang"], &["json"])?;
            at_most(&pos, 1, "check")?;
            let mut out = vec!["check".to_string()];
            if let Some(path) = pos.first() {
                out.push(path.clone());
            }
            if let Some(code) = flag(&flags, "lang") {
                out.push("--lang".to_string());
                out.push(code.to_string());
            }
            if flag(&flags, "json").is_some() {
                out.push("--json".to_string());
            }
            Ok(Command::Export(out))
        }
        "export" => Ok(Command::Export(rest.to_vec())),
        "python" => Ok(Command::Python(rest.to_vec())),
        "pip" => Ok(Command::Pip(rest.to_vec())),
        "projects" => Ok(Command::Projects(rest.to_vec())),
        "pythons" => Ok(Command::Pythons(rest.to_vec())),
        "venv" => Ok(Command::Venv(rest.to_vec())),
        "self" => Ok(Command::SelfCmd(rest.to_vec())),
        "doctor" => {
            let (pos, _) = split(rest, &[], &[])?;
            at_most(&pos, 1, "doctor")?;
            Ok(Command::Doctor(pos.first().map(PathBuf::from)))
        }
        other if other.starts_with('-') => Err(format!("unknown option {other}")),
        // `oberon level.ron` / `oberon mygame/`: open, as before.
        other
            if Path::new(other).exists()
                || Path::new(other)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("ron")) =>
        {
            at_most(rest, 0, "open")?;
            Ok(Command::Open(Some(PathBuf::from(other))))
        }
        other => Err(format!("unknown command {other:?}")),
    }
}

/// `oberon run …`.
fn parse_run(rest: &[String]) -> Result<Command, String> {
    let (pos, flags) = split(
        rest,
        &["frames", "input", "report", "screenshot", "size"],
        &["headless", "json"],
    )?;
    at_most(&pos, 1, "run")?;
    let frames = flag(&flags, "frames")
        .map(|n| {
            n.parse::<u64>()
                .ok()
                .filter(|n| *n > 0)
                .ok_or_else(|| format!("--frames needs a whole number from 1, not {n:?}"))
        })
        .transpose()?;
    let path = |name| flag(&flags, name).map(PathBuf::from);
    let tooling = ["input", "report", "screenshot", "size", "json"];
    let report = if tooling.iter().any(|n| flag(&flags, n).is_some()) {
        if frames.is_none() {
            return Err(
                "--input, --report, --screenshot and --json need --frames N (how long to run)"
                    .into(),
            );
        }
        let size = match flag(&flags, "size") {
            None => (1280, 720),
            Some(s) => s
                .split_once(['x', 'X'])
                .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                .filter(|&(w, h): &(u32, u32)| w > 0 && h > 0 && w <= 8192 && h <= 8192)
                .ok_or_else(|| format!("--size needs WIDTHxHEIGHT like 1280x720, not {s:?}"))?,
        };
        Some(RunReport {
            input: path("input"),
            report: path("report"),
            screenshot: path("screenshot"),
            size,
            json: flag(&flags, "json").is_some(),
        })
    } else {
        None
    };
    Ok(Command::Run {
        scene: pos.first().map(PathBuf::from),
        headless: flag(&flags, "headless").is_some() || report.is_some(),
        frames,
        report,
    })
}

type Flags = Vec<(String, Option<String>)>;

/// Splits arguments into positionals and `--flags` (`valued` take a value,
/// `switches` don't).
fn split(
    args: &[String],
    valued: &[&str],
    switches: &[&str],
) -> Result<(Vec<String>, Flags), String> {
    let mut pos = Vec::new();
    let mut flags = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let Some(name) = a.strip_prefix("--") else {
            pos.push(a.clone());
            continue;
        };
        let (name, inline) = match name.split_once('=') {
            Some((n, v)) => (n, Some(v.to_string())),
            None => (name, None),
        };
        if valued.contains(&name) {
            let value = inline
                .or_else(|| it.next().cloned())
                .ok_or_else(|| format!("--{name} needs a value"))?;
            flags.push((name.to_string(), Some(value)));
        } else if switches.contains(&name) && inline.is_none() {
            flags.push((name.to_string(), None));
        } else {
            return Err(format!("unknown option --{name}"));
        }
    }
    Ok((pos, flags))
}

fn flag<'a>(flags: &'a Flags, name: &str) -> Option<&'a str> {
    flags
        .iter()
        .rev()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_deref().unwrap_or(""))
}

fn at_most(pos: &[String], n: usize, command: &str) -> Result<(), String> {
    if pos.len() > n {
        Err(format!(
            "too many arguments for `oberon {command}`: {}",
            pos[n..].join(" ")
        ))
    } else {
        Ok(())
    }
}

/// Runs the command line; `main` just calls this.
pub fn main(args: &[String]) -> ExitCode {
    let command = match parse(args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("oberon: {e}");
            eprintln!("run `oberon help` for the commands");
            return ExitCode::from(USAGE_ERROR);
        }
    };
    let result = match command {
        Command::Help(None) => {
            println!("{HELP}");
            Ok(ExitCode::SUCCESS)
        }
        Command::Help(Some(c)) => match command_help(&c) {
            Some(text) => {
                println!("{text}");
                Ok(ExitCode::SUCCESS)
            }
            None => {
                eprintln!("oberon: no command {c:?}; run `oberon help`");
                return ExitCode::from(USAGE_ERROR);
            }
        },
        Command::Version { json: false } => {
            // Just the version: the installers and bundle_oberon.py read it.
            // The build is in --json, `oberon self info` and `oberon doctor`.
            println!("oberon {ENGINE_VERSION}");
            Ok(ExitCode::SUCCESS)
        }
        Command::Version { json: true } => {
            println!("{}", version_json());
            Ok(ExitCode::SUCCESS)
        }
        Command::Open(path) => open(path.as_deref()),
        Command::New {
            dir,
            template,
            python,
            no_venv,
        } => new(&dir, template, python, no_venv),
        Command::Setup {
            project,
            upgrade,
            python,
            no_uv,
        } => setup(project.as_deref(), upgrade, python, no_uv),
        Command::Run {
            scene,
            headless,
            frames,
            report,
        } => run(scene.as_deref(), headless, frames, report.as_ref()),
        Command::Test(args) => test(&args),
        Command::Export(args) => export(&args),
        Command::Bench(args) => Ok(bench(&args)),
        Command::Schema(args) => {
            let mut full = vec!["schema".to_string()];
            full.extend(args);
            automata_cli::cli::run(full, "oberon").map(|()| ExitCode::SUCCESS)
        }
        Command::Scene(args) => Ok(scene_command(&args)),
        Command::UiFormat(args) => Ok(crate::ui_format::command(&args)),
        Command::Studio(args) => studio(&args),
        Command::Serve {
            path,
            port,
            link_file,
            until_stdin_closes,
        } => serve(
            path.as_deref(),
            &crate::present::ServeOptions {
                port: port.unwrap_or_else(|| crate::project::Prefs::load().ai_link_port),
                link_file,
                until_stdin_closes,
            },
        ),
        Command::Python(args) => python(&args),
        Command::Pip(args) => pip(&args),
        Command::Doctor(project) => Ok(doctor(project.as_deref())),
        Command::Projects(args) => {
            crate::projects::command(&args, &|root| open(Some(root)).map(|_| ()))
                .map(|()| ExitCode::SUCCESS)
        }
        Command::Pythons(args) => {
            crate::pythons::pythons_command(&args).map(|()| ExitCode::SUCCESS)
        }
        Command::Venv(args) => {
            crate::pythons::venv_command(&args, &project).map(|()| ExitCode::SUCCESS)
        }
        Command::SelfCmd(args) => crate::selfcmd::command(&args).map(|()| ExitCode::SUCCESS),
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("oberon: {e}");
            ExitCode::FAILURE
        }
    }
}

type CliResult = Result<ExitCode, String>;

/// The project around the current folder (or `start`), else the folder
/// itself.
fn project(start: Option<&Path>) -> PathBuf {
    let start = start.map_or_else(
        || std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        Path::to_path_buf,
    );
    pyenv::project_root(&start).unwrap_or(start)
}

/// The interpreter for project commands, with a hint when it isn't the
/// project's own.
fn python_for(root: &Path) -> String {
    let prefs = crate::project::Prefs::load();
    let python = pyenv::project_python(prefs.python.as_deref(), root);
    if pyenv::venv_state(root) == VenvState::Missing && prefs.python.is_none() {
        eprintln!(
            "oberon: {} has no .venv; using {python} (run `oberon setup` to give it its own)",
            root.display()
        );
    }
    python
}

fn exit_code(status: std::process::ExitStatus) -> ExitCode {
    match status.code() {
        Some(0) => ExitCode::SUCCESS,
        Some(c) => ExitCode::from(u8::try_from(c).unwrap_or(1).max(1)),
        None => ExitCode::FAILURE,
    }
}

fn spawn(cmd: &mut Process) -> CliResult {
    let shown = cmd.get_program().to_string_lossy().into_owned();
    let status = cmd
        .status()
        .map_err(|e| format!("cannot run {shown}: {e}"))?;
    Ok(exit_code(status))
}

/// The scene `oberon open` / `oberon serve` start with: a scene file, a
/// project folder's main scene, or (no path) the current project's.
fn scene_to_open(path: Option<&Path>) -> Result<Option<PathBuf>, String> {
    let scene = match path {
        Some(p) if p.is_dir() => {
            let root = pyenv::project_root(p).unwrap_or_else(|| p.to_path_buf());
            Some(newproject::main_scene(&root).ok_or_else(|| {
                format!(
                    "{} has no scene to open (expected level.ron, or [tool.oberon] scene in pyproject.toml)",
                    p.display()
                )
            })?)
        }
        Some(p) => Some(p.to_path_buf()),
        // Inside a project: its main scene. Elsewhere: the starter scene.
        None => std::env::current_dir()
            .ok()
            .and_then(|cwd| pyenv::project_root(&cwd))
            .and_then(|root| newproject::main_scene(&root)),
    };
    if let Some(path) = &scene {
        crate::doc::Document::load(path)
            .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
        tracing::info!(path = %path.display(), "opening scene");
    }
    Ok(scene)
}

fn open(path: Option<&Path>) -> CliResult {
    let scene = scene_to_open(path)?;
    if let Some(dir) = scene.as_deref().and_then(Path::parent) {
        crate::projects::remember(dir);
    }
    crate::present::run(scene.as_deref()).map_err(|e| {
        format!(
            "{e}\na window needs a display server (X11/Wayland). On a headless machine, \
             `oberon run --headless` plays a scene and `oberon test` runs the tests"
        )
    })?;
    Ok(ExitCode::SUCCESS)
}

/// `oberon serve`: the editor without a window, its AI link on.
fn serve(path: Option<&Path>, options: &crate::present::ServeOptions) -> CliResult {
    use crate::json::Json;
    let scene = scene_to_open(path)?;
    crate::present::serve(scene.as_deref(), options, |s| {
        let path = |p: &Option<PathBuf>| {
            p.as_ref()
                .map_or(Json::Null, |p| Json::str(p.display().to_string()))
        };
        let ready = Json::obj([
            ("protocol", Json::Int(crate::editor_link::PROTOCOL.into())),
            ("name", Json::str("oberon serve")),
            ("port", Json::Int(i64::from(s.port))),
            ("url", Json::str(format!("ws://127.0.0.1:{}", s.port))),
            ("link_file", path(&s.link_file)),
            ("scene", path(&s.scene)),
        ]);
        println!("{}", ready.dump());
        let _ = std::io::Write::flush(&mut std::io::stdout());
    })?;
    Ok(ExitCode::SUCCESS)
}

fn new(dir: &Path, template: Template, python: Option<PathBuf>, no_venv: bool) -> CliResult {
    let files = newproject::create(dir, template)?;
    println!(
        "made {} ({} template, {} files)",
        dir.display(),
        template.name(),
        files.len()
    );
    if no_venv {
        println!(
            "skipped .venv; run `oberon setup` in {} to make it",
            dir.display()
        );
    } else {
        let options = SetupOptions {
            base_python: python,
            ..SetupOptions::default()
        };
        let bundle = Bundle::find();
        if let Err(e) = pyenv::setup_venv(dir, &bundle, &options, &mut |m| println!("  {m}")) {
            eprintln!("oberon: the project is made, but .venv isn't: {e}");
            eprintln!(
                "oberon: fix that, then run `oberon setup` in {}",
                dir.display()
            );
            return Ok(ExitCode::FAILURE);
        }
    }
    crate::projects::remember(dir);
    let name = dir.display();
    println!("\nnext:\n  cd {name}\n  oberon open      # the editor\n  oberon run       # play it\n  oberon test      # run tests/\n  code .           # VS Code, with completions from .venv");
    Ok(ExitCode::SUCCESS)
}

fn setup(
    project_dir: Option<&Path>,
    upgrade: bool,
    python: Option<PathBuf>,
    no_uv: bool,
) -> CliResult {
    let root = project(project_dir);
    println!("setting up {}", root.display());
    let options = SetupOptions {
        base_python: python,
        upgrade,
        no_uv,
    };
    pyenv::setup_venv(&root, &Bundle::find(), &options, &mut |m| println!("  {m}"))?;
    crate::projects::remember(&root);
    match pyenv::venv_state(&root) {
        VenvState::Ready => println!("ready: .venv has automata-engine {ENGINE_VERSION}"),
        VenvState::Outdated(v) => println!(
            "note: .venv has automata-engine {v}; this Oberon is {ENGINE_VERSION} (`oberon setup --upgrade`)"
        ),
        VenvState::Behind(v) => println!(
            "note: .venv has automata-engine {v}, an older build than this Oberon's ({}).\n  {}",
            automata_cli::build_label(),
            pyenv::behind_hint()
        ),
        VenvState::NoEngine | VenvState::Missing => {
            return Err("the venv was made but has no automata-engine".into());
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Runs a scene with the engine, with a clear message when it's missing.
const RUN_SCENE: &str = r#"
import sys
try:
    import automata
except ImportError as e:
    sys.exit(f"oberon run: this Python has no automata-engine ({e}); run `oberon setup`")
scene, frames, headless = sys.argv[1], sys.argv[2], sys.argv[3] == "1"
options = {}
if frames:
    options["max_frames"] = int(frames)
if headless:
    options["headless"] = True
    options["fixed_delta"] = 1 / 60
try:
    ran = automata.run_scene(scene, **options)
except Exception as e:
    # A script's error: its own lines, the error and a hint, not the
    # engine's frames (older engines have no script_error).
    text = getattr(automata.scripting, "script_error", lambda e: None)(e)
    if text is None:
        raise
    sys.exit(text)
if headless:
    print(f"ran {ran} frames")
"#;

/// `oberon run` for tools: [`automata.headless.run_report`] with the
/// arguments as JSON, the report printed or written, exit 1 on a script
/// error.
const RUN_REPORT: &str = r#"
import json, sys
try:
    from automata.headless import InputError, run_report, summary
except ImportError as e:
    sys.exit(f"oberon run: this Python has no automata-engine with run reports ({e}); run `oberon setup --upgrade`")
o = json.loads(sys.argv[1])
try:
    report = run_report(o["scene"], frames=o["frames"], input=o["input"], report=o["report"],
                        screenshot=o["screenshot"], size=tuple(o["size"]),
                        echo="stderr" if o["json"] else "same")
except InputError as e:
    sys.exit(f"oberon run: {e}")
if o["json"]:
    print(json.dumps(report, indent=2))
else:
    print(summary(report), file=sys.stderr)
sys.exit(0 if report["ok"] else 1)
"#;

/// `oberon --version --json`.
fn version_json() -> String {
    format!(
        "{{\"name\": \"oberon\", \"version\": {}, \"protocol\": {}, \"built\": {}, \"source\": {}}}",
        automata_cli::json_string(ENGINE_VERSION),
        automata_cli::TOOL_PROTOCOL,
        automata_cli::ENGINE_BUILT,
        automata_cli::json_string(automata_cli::ENGINE_SOURCE)
    )
}

/// `{"scene": …, "frames": …, …}` for [`RUN_REPORT`].
fn report_args(scene: &Path, frames: u64, r: &RunReport) -> String {
    let path = |p: &Option<PathBuf>| {
        p.as_ref().map_or("null".to_string(), |p| {
            automata_cli::json_string(
                &std::path::absolute(p)
                    .unwrap_or_else(|_| p.clone())
                    .to_string_lossy(),
            )
        })
    };
    format!(
        "{{\"scene\": {}, \"frames\": {frames}, \"input\": {}, \"report\": {}, \"screenshot\": {}, \"size\": [{}, {}], \"json\": {}}}",
        automata_cli::json_string(&scene.to_string_lossy()),
        path(&r.input),
        path(&r.report),
        path(&r.screenshot),
        r.size.0,
        r.size.1,
        r.json
    )
}

fn run(
    scene: Option<&Path>,
    headless: bool,
    frames: Option<u64>,
    report: Option<&RunReport>,
) -> CliResult {
    let (root, scene) = match scene {
        // `level.ron` alone has the parent "", which isn't a folder.
        Some(s) => {
            let s = std::fs::canonicalize(s).map_err(|e| format!("{}: {e}", s.display()))?;
            (project(s.parent()), s)
        }
        None => {
            let root = project(None);
            let scene = newproject::main_scene(&root).ok_or_else(|| {
                format!(
                    "no scene to run in {} (pass one, or add level.ron)",
                    root.display()
                )
            })?;
            (root, scene)
        }
    };
    let scene = std::fs::canonicalize(&scene).map_err(|e| format!("{}: {e}", scene.display()))?;
    let mut cmd = Process::new(python_for(&root));
    if let (Some(r), Some(frames)) = (report, frames) {
        cmd.arg("-c")
            .arg(RUN_REPORT)
            .arg(report_args(&scene, frames, r))
            .current_dir(&root);
        return spawn(&mut cmd);
    }
    cmd.arg("-c")
        .arg(RUN_SCENE)
        .arg(&scene)
        .arg(frames.map(|f| f.to_string()).unwrap_or_default())
        .arg(if headless { "1" } else { "0" })
        .current_dir(&root);
    spawn(&mut cmd)
}

/// pytest when it's installed, else a small runner for plain `test_*`
/// functions.
const RUN_TESTS: &str = r#"
import importlib.util, inspect, json, os, sys, time, traceback
args = sys.argv[1:]
as_json = "--json" in args
args = [a for a in args if a != "--json"]
results = []
real_stdout = sys.stdout
if as_json:
    sys.stdout = sys.stderr  # the usual output; stdout is for the JSON
def report(runner, code):
    if not as_json:
        return code
    count = lambda o: sum(1 for r in results if r["outcome"] == o)
    out = {"protocol": 1, "ok": code == 0, "runner": runner, "exit_code": code,
           "passed": count("passed"), "failed": count("failed") + count("error"),
           "skipped": count("skipped"), "tests": results}
    real_stdout.write(json.dumps(out, indent=2) + "\n")
    real_stdout.flush()
    return code
try:
    import pytest
except ImportError:
    pytest = None
if pytest is not None:
    class Collect:
        def pytest_runtest_logreport(self, report):
            if report.when == "call" or report.outcome != "passed":
                if report.when != "call" and report.outcome == "skipped":
                    outcome = "skipped"
                elif report.when != "call":
                    outcome = "error"
                else:
                    outcome = report.outcome
                entry = {"id": report.nodeid, "outcome": outcome,
                         "seconds": round(report.duration, 4)}
                if report.outcome != "passed":
                    entry["message"] = str(report.longrepr)[-4000:]
                results.append(entry)
        def pytest_collectreport(self, report):
            if report.failed:
                results.append({"id": report.nodeid, "outcome": "error", "seconds": 0,
                                "message": str(report.longrepr)[-4000:]})
    code = int(pytest.main(args or ["tests"], plugins=[Collect()] if as_json else []))
    sys.exit(report("pytest", code))
if args:
    print("oberon test: pytest isn't installed, so arguments are ignored", file=sys.stderr)
root = os.getcwd()
tests = os.path.join(root, "tests")
sys.path[:0] = [root, tests]
files = sorted(f for f in os.listdir(tests) if f.startswith("test_") and f.endswith(".py")) if os.path.isdir(tests) else []
passed = failed = skipped = 0
for name in files:
    spec = importlib.util.spec_from_file_location(name[:-3], os.path.join(tests, name))
    module = importlib.util.module_from_spec(spec)
    try:
        spec.loader.exec_module(module)
    except Exception:
        failed += 1
        print(f"ERROR {name}")
        traceback.print_exc()
        results.append({"id": f"tests/{name}", "outcome": "error", "seconds": 0,
                        "message": traceback.format_exc()[-4000:]})
        continue
    for attr, fn in list(vars(module).items()):
        if not attr.startswith("test_") or not callable(fn):
            continue
        test_id = f"tests/{name}::{attr}"
        if inspect.signature(fn).parameters:
            skipped += 1
            print(f"SKIP  {name}::{attr} (uses fixtures; install pytest)")
            results.append({"id": test_id, "outcome": "skipped", "seconds": 0,
                            "message": "uses fixtures; install pytest"})
            continue
        started = time.perf_counter()
        try:
            fn()
        except Exception:
            failed += 1
            print(f"FAIL  {name}::{attr}")
            traceback.print_exc()
            results.append({"id": test_id, "outcome": "failed",
                            "seconds": round(time.perf_counter() - started, 4),
                            "message": traceback.format_exc()[-4000:]})
        else:
            passed += 1
            print(f"PASS  {name}::{attr}")
            results.append({"id": test_id, "outcome": "passed",
                            "seconds": round(time.perf_counter() - started, 4)})
total = passed + failed
print(f"\n{passed} passed, {failed} failed" + (f", {skipped} skipped" if skipped else ""))
sys.exit(report("oberon", 1 if failed else (5 if total == 0 else 0)))
"#;

fn test(args: &[String]) -> CliResult {
    let root = project(None);
    let mut cmd = Process::new(python_for(&root));
    cmd.arg("-c").arg(RUN_TESTS).args(args).current_dir(&root);
    spawn(&mut cmd)
}

fn export(args: &[String]) -> CliResult {
    if matches!(args.first().map(String::as_str), Some("--help" | "-h")) {
        println!("{}", command_help("export").unwrap_or_default());
        return Ok(ExitCode::SUCCESS);
    }
    let full = export_args(args, &project(None).to_string_lossy());
    automata_cli::cli::run(full, "oberon export")?;
    Ok(ExitCode::SUCCESS)
}

/// `oberon export …` as `automata-cli` arguments: `build` unless a
/// subcommand is named, and the project when a project-taking command
/// names none.
fn export_args(args: &[String], project: &str) -> Vec<String> {
    let subcommands = [
        "build",
        "init",
        "check",
        "stage",
        "steampipe",
        "serve",
        "keygen",
        "templates",
        "help",
    ];
    let mut full: Vec<String> = args.to_vec();
    if !full
        .first()
        .is_some_and(|first| subcommands.contains(&first.as_str()))
    {
        full.insert(0, "build".into());
    }
    if matches!(
        full[0].as_str(),
        "build" | "init" | "check" | "stage" | "steampipe" | "serve"
    ) && full.get(1).is_none_or(|a| a.starts_with("--"))
    {
        full.insert(1, project.into());
    }
    full
}

/// `oberon bench`: times a scene in headless Play (see `crate::bench`).
fn bench(args: &[String]) -> ExitCode {
    let (scene, options, out) = match crate::bench::parse_args(args) {
        Ok(parsed) => parsed,
        Err(err) => {
            eprintln!("oberon bench: {err}");
            eprintln!("{}", command_help("bench").unwrap_or_default());
            return ExitCode::from(USAGE_ERROR);
        }
    };
    match crate::bench::run(&scene, &options) {
        Ok(stats) => {
            let json = stats.to_json();
            match out {
                Some(path) => {
                    if let Err(err) = std::fs::write(&path, json) {
                        eprintln!("oberon bench: cannot write {}: {err}", path.display());
                        return ExitCode::FAILURE;
                    }
                }
                None => println!("{json}"),
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("oberon bench: {err}");
            ExitCode::FAILURE
        }
    }
}

fn python(args: &[String]) -> CliResult {
    let root = project(None);
    let mut cmd = Process::new(python_for(&root));
    cmd.args(args);
    spawn(&mut cmd)
}

fn pip(args: &[String]) -> CliResult {
    let root = project(None);
    let venv = pyenv::venv_dir(&root);
    let python = python_for(&root);
    let has_pip = ["pip", "pip3", "pip.exe"]
        .iter()
        .any(|p| pyenv::bin_dir(&venv).join(p).is_file());
    let uv = crate::lsp::find_executable("uv", &[]);
    let mut cmd = match (has_pip, uv, args.first()) {
        // A venv made by uv has no pip of its own: uv's pip, aimed at it.
        (false, Some(uv), Some(sub)) if venv.is_dir() => {
            let mut c = Process::new(uv);
            c.arg("pip")
                .arg(sub)
                .arg("--python")
                .arg(&python)
                .args(&args[1..]);
            c
        }
        _ => {
            let mut c = Process::new(&python);
            c.args(["-m", "pip"]).args(args);
            c
        }
    };
    cmd.current_dir(&root);
    spawn(&mut cmd)
}

/// How a check went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Ok,
    Warn,
    Fail,
}

fn report(mark: Mark, what: &str, detail: &str) {
    let tag = match mark {
        Mark::Ok => "  ok  ",
        Mark::Warn => " warn ",
        Mark::Fail => " FAIL ",
    };
    println!("[{tag}] {what}: {detail}");
}

/// Asks the interpreter for its version and the engine's.
const VERSIONS: &str = r#"
import sys
try:
    from importlib.metadata import version
    engine = version("automata-engine")
except Exception:
    engine = "-"
print(sys.version.split()[0], engine)
"#;

/// The name of Oberon Studio's program on this system.
pub const STUDIO_EXE: &str = if cfg!(windows) {
    "oberon-studio.exe"
} else {
    "oberon-studio"
};

/// Where Oberon Studio is: next to this program (installed, bundled, or
/// `cargo build`), else on PATH.
#[must_use]
pub fn studio_exe() -> Option<PathBuf> {
    let here = std::env::current_exe().ok()?;
    let mut dirs: Vec<PathBuf> = here.parent().map(Path::to_path_buf).into_iter().collect();
    // `~/.local/bin/oberon` links to the install: look beside the target too.
    if let Ok(real) = std::fs::canonicalize(&here) {
        if let Some(d) = real.parent() {
            dirs.push(d.to_path_buf());
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.into_iter()
        .map(|d| d.join(STUDIO_EXE))
        .find(|p| p.is_file())
}

/// Starts Oberon Studio on `target` (a project folder or UI document) and
/// returns at once.
///
/// # Errors
///
/// Says what's missing when Oberon Studio isn't installed or won't start.
pub fn launch_studio(target: Option<&Path>) -> Result<(), String> {
    let exe = studio_exe().ok_or_else(studio_missing)?;
    let mut cmd = Process::new(&exe);
    if let Some(t) = target {
        cmd.arg(t);
    }
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("couldn't start {}: {e}", exe.display()))
}

fn studio_missing() -> String {
    format!(
        "Oberon Studio ({STUDIO_EXE}) isn't next to oberon or on PATH: reinstall Oberon \
         (it comes in the same download), or build it with `cargo build -p oberon-studio`"
    )
}

/// `oberon studio [ARGS…]`: runs Oberon Studio and waits for it.
fn studio(args: &[String]) -> CliResult {
    let exe = studio_exe().ok_or_else(studio_missing)?;
    let status = Process::new(&exe)
        .args(args)
        .status()
        .map_err(|e| format!("couldn't start {}: {e}", exe.display()))?;
    Ok(match status.code() {
        Some(0) => ExitCode::SUCCESS,
        Some(c) => ExitCode::from(u8::try_from(c).unwrap_or(1)),
        None => ExitCode::FAILURE,
    })
}

fn doctor(project_dir: Option<&Path>) -> ExitCode {
    let mut failed = false;
    let mut check = |mark: Mark, what: &str, detail: &str| {
        failed |= mark == Mark::Fail;
        report(mark, what, detail);
    };
    println!(
        "oberon {} ({} {})",
        automata_cli::build_label(),
        std::env::consts::OS,
        std::env::consts::ARCH
    );

    match pollster::block_on(automata_renderer::probe_gpu()) {
        Ok(gpu) if gpu.software => check(
            Mark::Warn,
            "GPU",
            &format!(
                "{} ({}) renders on the CPU: it works, slowly. Install your graphics driver for speed",
                gpu.name, gpu.backend
            ),
        ),
        Ok(gpu) => check(Mark::Ok, "GPU", &format!("{} ({})", gpu.name, gpu.backend)),
        Err(e) => check(
            Mark::Warn,
            "GPU",
            &format!("none found ({e}); the editor and `oberon run` need one, `oberon test` doesn't"),
        ),
    }

    let bundle = Bundle::find();
    match (&bundle.python, bundle.engine_wheel()) {
        (Some(p), Some(_)) => check(Mark::Ok, "bundled Python", &p.display().to_string()),
        (Some(p), None) => check(
            Mark::Warn,
            "bundled Python",
            &format!(
                "{} is here but there's no automata-engine {ENGINE_VERSION} wheel in wheels/",
                p.display()
            ),
        ),
        (None, _) => check(
            Mark::Warn,
            "bundled Python",
            "not in this Oberon (a source build?): new projects use python3 from the PATH; \
             set OBERON_WHEELS to offer the engine wheel",
        ),
    }

    let root = project(project_dir);
    let is_project = ["pyproject.toml", "build.ron", ".venv"]
        .iter()
        .any(|m| root.join(m).exists());
    if !is_project {
        println!("\n(no project here; run `oberon doctor` inside one to check it)");
        return if failed {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        };
    }
    println!("\nproject {}", root.display());
    match newproject::main_scene(&root) {
        Some(scene) => check(Mark::Ok, "main scene", &scene.display().to_string()),
        None => check(
            Mark::Warn,
            "main scene",
            "none (add level.ron or [tool.oberon] scene)",
        ),
    }
    match pyenv::venv_state(&root) {
        VenvState::Ready => check(
            Mark::Ok,
            ".venv",
            &format!("automata-engine {ENGINE_VERSION}"),
        ),
        VenvState::Outdated(v) => check(
            Mark::Warn,
            ".venv",
            &format!(
                "automata-engine {v}, Oberon is {ENGINE_VERSION}: run `oberon setup --upgrade`"
            ),
        ),
        VenvState::Behind(v) => check(
            Mark::Warn,
            ".venv",
            &format!(
                "automata-engine {v}, an older build than Oberon's ({}): {}",
                automata_cli::build_label(),
                pyenv::behind_hint()
            ),
        ),
        VenvState::NoEngine => check(
            Mark::Fail,
            ".venv",
            "no automata-engine: run `oberon setup`",
        ),
        VenvState::Missing => check(Mark::Fail, ".venv", "missing: run `oberon setup`"),
    }
    let prefs = crate::project::Prefs::load();
    let python = pyenv::project_python(prefs.python.as_deref(), &root);
    match Process::new(&python)
        .arg("-c")
        .arg(VERSIONS)
        .current_dir(&root)
        .output()
    {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout);
            let mut parts = text.split_whitespace();
            let version = parts.next().unwrap_or("?").to_string();
            let engine = parts.next().unwrap_or("-").to_string();
            check(Mark::Ok, "Python", &format!("{python} ({version})"));
            if engine == "-" {
                check(
                    Mark::Fail,
                    "engine",
                    &format!("{python} can't import automata: run `oberon setup`"),
                );
            } else {
                check(
                    Mark::Ok,
                    "engine",
                    &format!("automata-engine {engine} imports"),
                );
            }
        }
        Ok(out) => check(
            Mark::Fail,
            "Python",
            &format!(
                "{python} failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        ),
        Err(e) => check(Mark::Fail, "Python", &format!("cannot run {python}: {e}")),
    }
    let dirs = crate::lsp::tool_dirs(&root, prefs.python.as_deref());
    let server = crate::lsp::AUTO_SERVERS
        .iter()
        .find_map(|(name, _)| crate::lsp::find_executable(name, &dirs));
    match (prefs.language_server.as_deref().map(str::trim), server) {
        (Some("off"), _) => check(
            Mark::Warn,
            "language server",
            "turned off in the preferences",
        ),
        (Some(cmd), _) if !cmd.is_empty() && cmd != "auto" => {
            check(
                Mark::Ok,
                "language server",
                &format!("{cmd} (from the preferences)"),
            );
        }
        (_, Some(path)) => check(Mark::Ok, "language server", &path.display().to_string()),
        (_, None) => check(
            Mark::Warn,
            "language server",
            "none: completions fall back to words (`oberon pip install basedpyright`)",
        ),
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// `oberon scene`: `args` are the file (or ""), `--new` (or ""), "1" for
/// `--dry-run` (or ""), then `--calls` when given.
fn scene_command(args: &[String]) -> ExitCode {
    use std::io::{IsTerminal, Read};

    use crate::editor_link as link;
    use crate::json::Json;
    let path = args.first().filter(|p| !p.is_empty()).map(PathBuf::from);
    let new = args.get(1).filter(|n| !n.is_empty()).map(String::as_str);
    let dry_run = args.get(2).is_some_and(|d| !d.is_empty());
    let text = match args.get(3) {
        Some(calls) => Ok(calls.clone()),
        None if std::io::stdin().is_terminal() => Ok(String::new()),
        None => {
            let mut text = String::new();
            std::io::stdin()
                .read_to_string(&mut text)
                .map(|_| text)
                .map_err(|e| format!("can't read the calls: {e}"))
        }
    };
    let text = text.map(|t| {
        if t.trim().is_empty() {
            r#"{"method": "scene.tree"}"#.to_string()
        } else {
            t
        }
    });
    let answer = text
        .and_then(|t| link::parse_calls(&t))
        .and_then(|calls| link::run_scene_calls(path.as_deref(), new, &calls, dry_run));
    match answer {
        Ok(run) => {
            println!("{}", link::scene_report(path.as_deref(), &run).dump());
            if run.error.is_none() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(message) => {
            let out = Json::obj([
                ("protocol", Json::Int(link::PROTOCOL.into())),
                ("ok", Json::Bool(false)),
                (
                    "scene",
                    path.as_ref()
                        .map_or(Json::Null, |p| Json::str(p.display().to_string())),
                ),
                ("saved", Json::Bool(false)),
                ("results", Json::Arr(Vec::new())),
                ("error", Json::obj([("message", Json::str(message))])),
            ]);
            println!("{}", out.dump());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_arguments() {
        let args = |a: &[&str]| {
            export_args(
                &a.iter().map(|s| (*s).to_string()).collect::<Vec<_>>(),
                "proj",
            )
        };
        assert_eq!(args(&[]), ["build", "proj"]);
        assert_eq!(
            args(&["--target", "web"]),
            ["build", "proj", "--target", "web"]
        );
        assert_eq!(
            args(&["game", "--target", "web"]),
            ["build", "game", "--target", "web"]
        );
        assert_eq!(args(&["serve"]), ["serve", "proj"]);
        assert_eq!(
            args(&["serve", "--port", "9000"]),
            ["serve", "proj", "--port", "9000"]
        );
        assert_eq!(
            args(&["serve", "build/web/Game"]),
            ["serve", "build/web/Game"]
        );
        assert_eq!(
            args(&["stage", "--zip", "g.zip"]),
            ["stage", "proj", "--zip", "g.zip"]
        );
        assert_eq!(args(&["keygen", "k.keystore"]), ["keygen", "k.keystore"]);
        assert_eq!(args(&["templates", "list"]), ["templates", "list"]);
    }

    #[test]
    fn scene_takes_a_file_calls_and_a_template() {
        assert_eq!(
            parse(&args("scene level.ron --new starter --dry-run")).unwrap(),
            Command::Scene(vec!["level.ron".into(), "starter".into(), "1".into()])
        );
        assert_eq!(
            parse(&args("scene --calls={}")).unwrap(),
            Command::Scene(vec![
                String::new(),
                String::new(),
                String::new(),
                "{}".into()
            ])
        );
        assert!(parse(&args("scene a.ron --new bogus"))
            .unwrap_err()
            .contains("empty or starter"));
        assert!(parse(&args("scene a.ron b.ron")).is_err());
    }

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn commands_parse() {
        assert_eq!(parse(&[]).unwrap(), Command::Open(None));
        assert_eq!(
            parse(&args("serve game --port 0 --until-stdin-closes")).unwrap(),
            Command::Serve {
                path: Some(PathBuf::from("game")),
                port: Some(0),
                link_file: None,
                until_stdin_closes: true,
            }
        );
        assert_eq!(
            parse(&args("serve --link-file /tmp/l.json")).unwrap(),
            Command::Serve {
                path: None,
                port: None,
                link_file: Some(PathBuf::from("/tmp/l.json")),
                until_stdin_closes: false,
            }
        );
        assert!(parse(&args("serve --port 99999")).is_err());
        assert!(parse(&args("serve a b")).is_err());
        assert_eq!(
            parse(&args("open game/level.ron")).unwrap(),
            Command::Open(Some("game/level.ron".into()))
        );
        assert_eq!(
            parse(&args("level.ron")).unwrap(),
            Command::Open(Some("level.ron".into())),
            "the old `oberon scene.ron` still opens"
        );
        assert_eq!(
            parse(&args("new mygame --template 2d --no-venv")).unwrap(),
            Command::New {
                dir: "mygame".into(),
                template: Template::TwoD,
                python: None,
                no_venv: true
            }
        );
        assert_eq!(
            parse(&args("new mygame --python=/opt/py")).unwrap(),
            Command::New {
                dir: "mygame".into(),
                template: Template::ThreeD,
                python: Some("/opt/py".into()),
                no_venv: false
            }
        );
        assert_eq!(
            parse(&args("run --headless --frames 30")).unwrap(),
            Command::Run {
                scene: None,
                headless: true,
                frames: Some(30),
                report: None
            }
        );
        assert_eq!(
            parse(&args(
                "run lvl.ron --frames 9 --input in.json --screenshot a.png --size 64x32 --json"
            ))
            .unwrap(),
            Command::Run {
                scene: Some("lvl.ron".into()),
                headless: true,
                frames: Some(9),
                report: Some(RunReport {
                    input: Some("in.json".into()),
                    report: None,
                    screenshot: Some("a.png".into()),
                    size: (64, 32),
                    json: true
                })
            },
            "tool options imply --headless"
        );
        // `oberon check` goes through the export command, flags and all.
        assert_eq!(
            parse(&args("check --lang ja --json")).unwrap(),
            Command::Export(vec![
                "check".into(),
                "--lang".into(),
                "ja".into(),
                "--json".into()
            ])
        );
        assert_eq!(
            parse(&args("check mygame")).unwrap(),
            Command::Export(vec!["check".into(), "mygame".into()])
        );
        assert_eq!(
            parse(&args("setup --upgrade")).unwrap(),
            Command::Setup {
                project: None,
                upgrade: true,
                python: None,
                no_uv: false
            }
        );
        // Arguments after these belong to someone else, --help included.
        assert_eq!(
            parse(&args("test -x --help")).unwrap(),
            Command::Test(args("-x --help"))
        );
        assert_eq!(
            parse(&args("pip install numpy")).unwrap(),
            Command::Pip(args("install numpy"))
        );
        assert_eq!(
            parse(&args("python -m site")).unwrap(),
            Command::Python(args("-m site"))
        );
        assert_eq!(
            parse(&args("export --target windows")).unwrap(),
            Command::Export(args("--target windows"))
        );
        assert_eq!(
            parse(&args("--bench a.ron")).unwrap(),
            Command::Bench(args("a.ron"))
        );
        assert_eq!(
            parse(&args("bench a.ron")).unwrap(),
            Command::Bench(args("a.ron"))
        );
        assert_eq!(parse(&args("doctor")).unwrap(), Command::Doctor(None));
        // Oberon Studio's own options pass straight through.
        assert_eq!(
            parse(&args("studio --version")).unwrap(),
            Command::Studio(vec!["--version".into()])
        );
        assert_eq!(
            parse(&args("studio ui/title.ui.json")).unwrap(),
            Command::Studio(vec!["ui/title.ui.json".into()])
        );
        assert_eq!(parse(&args("projects")).unwrap(), Command::Projects(vec![]));
        assert_eq!(
            parse(&args("projects upgrade --all")).unwrap(),
            Command::Projects(args("upgrade --all"))
        );
        assert_eq!(
            parse(&args("pythons install 3.12")).unwrap(),
            Command::Pythons(args("install 3.12"))
        );
        assert_eq!(
            parse(&args("venv rebuild --python 3.12")).unwrap(),
            Command::Venv(args("venv rebuild --python 3.12")[1..].to_vec())
        );
        assert_eq!(
            parse(&args("self uninstall -y")).unwrap(),
            Command::SelfCmd(args("uninstall -y"))
        );
        assert_eq!(
            parse(&args("self update --help")).unwrap(),
            Command::Help(Some("self".into()))
        );
        assert_eq!(
            parse(&args("--version")).unwrap(),
            Command::Version { json: false }
        );
        assert_eq!(
            parse(&args("--version --json")).unwrap(),
            Command::Version { json: true }
        );
    }

    #[test]
    fn help_is_there_for_every_command() {
        assert_eq!(parse(&args("help")).unwrap(), Command::Help(None));
        assert_eq!(
            parse(&args("help new")).unwrap(),
            Command::Help(Some("new".into()))
        );
        assert_eq!(
            parse(&args("new --help")).unwrap(),
            Command::Help(Some("new".into()))
        );
        assert_eq!(
            parse(&args("run -h")).unwrap(),
            Command::Help(Some("run".into()))
        );
        for c in [
            "open", "new", "setup", "run", "test", "export", "bench", "schema", "python", "pip",
            "doctor", "projects", "pythons", "venv", "self", "ui", "studio",
        ] {
            let text = command_help(c).unwrap_or_else(|| panic!("no help for {c}"));
            assert!(text.starts_with(&format!("usage: oberon {c}")), "{c}");
            assert!(
                HELP.contains(&format!("oberon {c}")) || HELP.contains(&format!("oberon [{c}]")),
                "{c} is in the overview"
            );
        }
    }

    #[test]
    fn bad_command_lines_say_what_is_wrong() {
        assert!(parse(&args("new")).unwrap_err().contains("needs a NAME"));
        assert!(parse(&args("new a --template 4d"))
            .unwrap_err()
            .contains("unknown template"));
        assert!(parse(&args("new a b"))
            .unwrap_err()
            .contains("too many arguments"));
        assert!(parse(&args("run --frames many"))
            .unwrap_err()
            .contains("whole number"));
        assert!(parse(&args("run --report r.json"))
            .unwrap_err()
            .contains("need --frames"));
        assert!(parse(&args("run --frames 5 --json --size big"))
            .unwrap_err()
            .contains("WIDTHxHEIGHT"));
        assert!(parse(&args("run --fast"))
            .unwrap_err()
            .contains("unknown option --fast"));
        assert!(parse(&args("frobnicate"))
            .unwrap_err()
            .contains("unknown command"));
        assert!(parse(&args("--frobnicate"))
            .unwrap_err()
            .contains("unknown option"));
        assert!(parse(&args("setup --python"))
            .unwrap_err()
            .contains("needs a value"));
    }

    /// `oberon test --json` puts one JSON report on stdout (the usual
    /// output goes to stderr), from pytest or, without it, from Oberon's
    /// own runner, which skips tests that need fixtures.
    #[test]
    fn test_json_reports_each_test() {
        use crate::json::Json;
        let python = crate::bridge::default_python();
        if Process::new(python).arg("--version").output().is_err() {
            return;
        }
        let root = std::env::temp_dir().join(format!("oberon_test_json_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("tests")).unwrap();
        std::fs::write(
            root.join("tests/test_a.py"),
            "def test_good():\n    print('noise')\n\n\
             def test_bad():\n    assert 2 + 2 == 5, 'maths broke'\n\n\
             def test_fixture(tmp_path):\n    assert tmp_path\n",
        )
        .unwrap();
        // A `pytest` that won't import, for the fallback runner.
        let blocker = root.join("no_pytest");
        std::fs::create_dir_all(&blocker).unwrap();
        std::fs::write(blocker.join("pytest.py"), "raise ImportError('blocked')\n").unwrap();
        let command = |block: bool| {
            let mut cmd = Process::new(python);
            cmd.current_dir(&root);
            if block {
                cmd.env("PYTHONPATH", &blocker);
            }
            cmd
        };
        let has_pytest = |block: bool| {
            command(block)
                .args(["-c", "import pytest"])
                .output()
                .is_ok_and(|o| o.status.success())
        };
        let outcome = |report: &Json, name: &str| {
            let id = format!("tests/test_a.py::{name}");
            let tests = report.get("tests").and_then(Json::as_arr).unwrap();
            let test = tests
                .iter()
                .find(|t| t.get("id").and_then(Json::as_str) == Some(id.as_str()))
                .unwrap_or_else(|| panic!("{name} in {}", report.dump()));
            test.get("outcome")
                .and_then(Json::as_str)
                .unwrap()
                .to_string()
        };
        let mut runs = vec![("oberon", true)];
        if has_pytest(false) {
            runs.push(("pytest", false));
        }
        for (runner, block) in runs {
            assert_eq!(has_pytest(block), !block);
            let out = command(block)
                .args(["-c", RUN_TESTS, "--json", "-p", "no:cacheprovider"])
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(1), "a test failed");
            let text = String::from_utf8(out.stdout).unwrap();
            let report = Json::parse(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
            assert_eq!(report.get("runner").and_then(Json::as_str), Some(runner));
            assert_eq!(report.get("protocol").and_then(Json::as_i64), Some(1));
            assert_eq!(report.get("ok").and_then(Json::as_bool), Some(false));
            assert_eq!(report.get("failed").and_then(Json::as_i64), Some(1));
            assert_eq!(outcome(&report, "test_good"), "passed");
            assert_eq!(outcome(&report, "test_bad"), "failed");
            let fixture = if block { "skipped" } else { "passed" };
            assert_eq!(outcome(&report, "test_fixture"), fixture, "{runner}");
            // pytest keeps a passing test's prints to itself.
            let usual = if block { "noise" } else { "1 failed" };
            assert!(
                String::from_utf8_lossy(&out.stderr).contains(usual),
                "{runner}"
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
