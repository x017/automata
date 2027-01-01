//! The `automata-cli` command line, shared by the `automata-cli`
//! binary and `oberon export`.
//!
//! ```text
//! automata-cli build [PROJECT] [--target linux|windows|macos|android|web|server|all]
//!                    [--template DIR] [--key FILE] [--abis arm64-v8a,x86_64] [--json]
//! automata-cli serve [PROJECT | FOLDER] [--port 8000] [--host 127.0.0.1]
//! automata-cli relay [--port 7778]
//! automata-cli init [PROJECT] [--scene level.ron | --main main.py] [--package ID]
//! automata-cli keygen FILE [--name NAME]
//! automata-cli check [PROJECT] [--lang CODE] [--json]
//! automata-cli schema [COMPONENT] [--list]
//! automata-cli world bake WORLD.world.ron [--force]
//! automata-cli texture IMAGE|FOLDER... [--format auto|bc1|bc3|etc2|etc2-rgba] [--linear]
//! automata-cli --version [--json]
//! automata-cli stage [PROJECT] [--out DIR]
//! automata-cli templates path | list
//! automata-cli templates download [--target T]
//! automata-cli templates install ARCHIVE --target T
//! automata-cli templates dev PLAYER [--target T]
//! automata-cli templates pack DIR --target T --out ARCHIVE
//! ```

use std::path::{Path, PathBuf};

use automata_assets::Image;
use automata_renderer::BlockFormat;

use crate::{BuildConfig, Level, Message, Target};

/// The usage text, as printed by `automata-cli help`.
pub const USAGE: &str = "\
automata-cli — the AUTOMATA command line: export games to Windows, Linux,
macOS, Android and the web

usage:
  automata-cli build [PROJECT] [--target linux|windows|macos|android|web|server|all]
                     [--template DIR] [--key FILE] [--abis arm64-v8a,x86_64] [--json]
  automata-cli serve [PROJECT | FOLDER] [--port 8000] [--host 127.0.0.1]
  automata-cli relay [--port 7778]
  automata-cli init [PROJECT] [--scene SCENE.ron | --main MAIN.py] [--name NAME]
                    [--package com.you.game] [--bundle-id com.you.game]
  automata-cli keygen FILE [--name \"Your Name\"]
  automata-cli check [PROJECT] [--lang CODE] [--json]
  automata-cli schema [COMPONENT] [--list]
  automata-cli world bake WORLD.world.ron [--force]
  automata-cli texture IMAGE|FOLDER... [--format auto|bc1|bc3|etc2|etc2-rgba] [--linear]
  automata-cli --version [--json]
  automata-cli stage [PROJECT] [--out DIR] [--zip FILE]
  automata-cli steampipe [PROJECT] [--depot N] [--branch B] [--content DIR]
                         [--out DIR] [--preview]
  automata-cli templates path|list
  automata-cli templates download [--target linux|windows|macos|android|web|all]
  automata-cli templates install ARCHIVE --target linux|windows|macos|android|web
  automata-cli templates dev PLAYER [--target linux|windows|macos]
  automata-cli templates pack DIR --target linux|windows|macos|web --out ARCHIVE

PROJECT defaults to the current folder; settings come from PROJECT/build.ron.
`--target android` writes PROJECT/<output>/android/NAME-VERSION.apk. It's
signed with your release key when build.ron's android.key, --key or
$AUTOMATA_ANDROID_RELEASE_KEY names one (a PEM file; `keygen` makes one), and
otherwise with this machine's debug key, for testing: android-debug.key in
~/.config/automata (%APPDATA%\\automata on Windows) or $AUTOMATA_ANDROID_KEY,
made on first use. `--abis` picks the processors to include (android.abis:
arm64-v8a for phones, x86_64 for emulators; default: both).
`--package` sets the Android app ID (build.ron's android.package).
`--target macos` writes PROJECT/<output>/macos/NAME.app, one app for Apple
Silicon and Intel Macs; `--bundle-id` sets its bundle ID (macos.bundle_id).
`--target web` writes PROJECT/<output>/web/NAME/, a folder for any static web
host (index.html, the engine, the game), and NAME-VERSION-web.zip beside it,
ready to upload to itch.io as an HTML game. Browsers won't run it from a file:
`serve` plays it on this computer (PROJECT: its web build; FOLDER: any folder),
at http://127.0.0.1:8000/ until Ctrl+C; `--host 0.0.0.0` lets phones on your
network play too.
`--target server` writes PROJECT/<output>/server/NAME/, a dedicated server for
64-bit Linux made from the Linux template: the game run headless, hosting on
build.ron's server.port (7777) for up to server.max_players players (8), with
a Dockerfile, a systemd unit and a README beside it (`all` leaves it out).
`stage` writes only the game folder a build ships (game files and game.json),
by default to PROJECT/<output>/game; `--zip` also zips it (the game.zip the
web player loads; the same files always give the same bytes).
`relay` runs a relay for your games until Ctrl+C: hosts get a short join code
from it (ctx.net.host(relay=True)) and players join with the code
(ctx.net.join(\"ABCD-12\")), with no ports opened on their routers. Run it on
a machine everyone can reach, open UDP and TCP --port (7778) there, and put
its address in build.ron's relay (\"relay.example.com\").
`world bake` bakes the far stand-ins of a streamed world: for each cell, its
terrain on a coarse grid and its big shapes simplified, written next to the
cell as X_Z.far.obj (skipping cells whose stand-in is newer, unless --force).
`schema` prints the JSON Schema of scene files: every component and field,
with types, defaults, ranges and descriptions (COMPONENT: just that one, like
point_light; `--list`: the component names). `--json` (check, build,
--version) prints one JSON object on stdout for tools and AI assistants,
with a \"protocol\" number saying its shape.";

/// Flags that never take a value (so `check --json PROJECT` keeps PROJECT).
const SWITCHES: [&str; 6] = ["json", "list", "help", "version", "force", "linear"];

struct Args {
    positional: Vec<String>,
    flags: Vec<(String, String)>,
}

impl Args {
    fn parse(raw: impl Iterator<Item = String>) -> Self {
        let mut positional = Vec::new();
        let mut flags = Vec::new();
        let mut it = raw.peekable();
        while let Some(a) = it.next() {
            if let Some(name) = a.strip_prefix("--") {
                if let Some((k, v)) = name.split_once('=') {
                    flags.push((k.to_string(), v.to_string()));
                } else if SWITCHES.contains(&name) {
                    flags.push((name.to_string(), String::new()));
                } else {
                    let value = it.next_if(|n| !n.starts_with("--")).unwrap_or_default();
                    flags.push((name.to_string(), value));
                }
            } else {
                positional.push(a);
            }
        }
        Self { positional, flags }
    }

    fn flag(&self, name: &str) -> Option<&str> {
        self.flags
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    fn targets(&self, default: &[Target]) -> Result<Vec<Target>, String> {
        match self.flag("target") {
            None => Ok(default.to_vec()),
            Some("all") => Ok(Target::ALL.to_vec()),
            Some(t) => Target::parse(t)
                .map(|t| vec![t])
                .ok_or_else(|| format!("unknown target: {t}")),
        }
    }
}

fn print(m: &Message) {
    match m.level {
        Level::Info => println!("  {}", m.text),
        Level::Warning => eprintln!("warning: {}", m.text),
        Level::Error => eprintln!("error: {}", m.text),
    }
}

fn project(args: &Args, index: usize) -> PathBuf {
    args.positional
        .get(index)
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
}

fn absolute(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).map_or_else(|_| p.to_path_buf(), crate::plain_path)
}

/// [`USAGE`] with `program` (`"oberon export"`, say) in place of
/// `automata-cli`.
#[must_use]
pub fn usage(program: &str) -> String {
    USAGE.replace("automata-cli", program)
}

/// Runs a command line (without the program name): `build`, `init`,
/// `check`, `templates …` or `help`. `program` names the command in
/// messages.
///
/// # Errors
///
/// Returns the message to print when the command fails.
pub fn run(args: impl IntoIterator<Item = String>, program: &str) -> Result<(), String> {
    let args = Args::parse(args.into_iter());
    let json = args.flag("json").is_some();
    let Some(cmd) = args.positional.first().cloned() else {
        if args.flag("version").is_some() {
            version(json);
        } else {
            println!("{}", usage(program));
        }
        return Ok(());
    };
    match cmd.as_str() {
        "build" if json => build_json(&args, program)?,
        "build" => {
            let project = absolute(&project(&args, 1));
            let mut cfg = BuildConfig::for_project(&project, None);
            if let Some(key) = args.flag("key") {
                let path = std::path::absolute(key).unwrap_or_else(|_| PathBuf::from(key));
                cfg.android.key = path.to_string_lossy().into_owned();
            }
            if let Some(abis) = args.flag("abis") {
                cfg.android.abis = crate::parse_android_abis(abis)?;
            }
            let targets = args.targets(&cfg.targets)?;
            let mut failed = 0;
            for target in targets {
                let template = match args.flag("template") {
                    Some(dir) => PathBuf::from(dir),
                    None => crate::current_template(target, &mut |m| print(&m)).ok_or_else(|| {
                        format!(
                            "no {} template installed in {} (run: {program} templates download --target {})",
                            target.label(),
                            crate::templates_dir().display(),
                            target.name()
                        )
                    })?,
                };
                println!("{} → {}", cfg.name, target.label());
                match crate::export(&project, &cfg, target, &template, &mut |m| print(&m)) {
                    Ok(out) => println!("built {}", out.executable.display()),
                    Err(e) => {
                        eprintln!("error: {e}");
                        failed += 1;
                    }
                }
            }
            if failed > 0 {
                return Err(format!("{failed} build(s) failed"));
            }
        }
        "init" => {
            let project = absolute(&project(&args, 1));
            let scene = args.flag("scene").map(|s| project.join(s));
            let mut cfg = BuildConfig::for_project(&project, scene.as_deref());
            if let Some(main) = args.flag("main") {
                cfg.main_script = Some(main.to_string());
                cfg.start_scene = None;
            }
            if let Some(name) = args.flag("name") {
                cfg.name = name.to_string();
            }
            if let Some(package) = args.flag("package") {
                crate::check_android_package(package)?;
                cfg.android.package = package.to_string();
            }
            if let Some(id) = args.flag("bundle-id") {
                crate::check_bundle_id(id)?;
                cfg.macos.bundle_id = id.to_string();
            }
            cfg.save(&project)?;
            println!("wrote {}", project.join(crate::CONFIG_FILE).display());
        }
        "check" => check(&args, json)?,
        "stage" => {
            let project = absolute(&project(&args, 1));
            let cfg = BuildConfig::for_project(&project, None);
            let out = args.flag("out").map_or_else(
                || project.join(&cfg.output).join("game"),
                |dir| std::path::absolute(dir).unwrap_or_else(|_| PathBuf::from(dir)),
            );
            let n = crate::stage_game(&project, &cfg, &out, &mut |m| print(&m))?;
            println!("staged {} ({n} files) in {}", cfg.name, out.display());
            if let Some(zip) = args.flag("zip") {
                let zip = std::path::absolute(zip).unwrap_or_else(|_| PathBuf::from(zip));
                let n = crate::zip_staged(&out, &zip)?;
                println!("zipped it ({n} files) to {}", zip.display());
            }
        }
        "steampipe" => steampipe(&args)?,
        "schema" => schema(&args)?,
        "world" => world(&args)?,
        "texture" => texture(&args)?,
        "version" => version(json),
        "serve" => serve(&args)?,
        "relay" => relay(&args)?,
        "keygen" => keygen(&args, program)?,
        "templates" => templates(&args, program)?,
        "help" | "-h" | "--help" => println!("{}", usage(program)),
        other => return Err(format!("unknown command: {other}\n\n{}", usage(program))),
    }
    Ok(())
}

/// `texture IMAGE|FOLDER... [--format auto|bc1|bc3|etc2|etc2-rgba] [--linear]`:
/// writes each image's compressed variants beside it (`NAME.bc.ktx2` and
/// `NAME.etc2.ktx2`), which is what a shipping build uploads to the GPU
/// instead of the pixels ([`automata_assets::ktx2`]). Folders are walked for
/// PNG and JPEG images.
///
/// `auto` writes both families — BC for desktop GPUs, ETC2 for WebGL2 and
/// Android — and picks the format inside each: the one with an alpha channel
/// (BC3, ETC2 RGBA) for an image with any transparency, the opaque one
/// otherwise. A named format writes that variant alone. `--linear` marks the
/// blocks as data (normal, roughness and metalness maps) rather than colour.
/// The engine still chooses the curve from the slot a texture goes in, so one
/// variant serves a colour map and a data map.
fn texture(args: &Args) -> Result<(), String> {
    let forced = match args.flag("format").unwrap_or("auto") {
        "auto" => None,
        "bc1" => Some(BlockFormat::Bc1),
        "bc3" => Some(BlockFormat::Bc3),
        "etc2" => Some(BlockFormat::Etc2Rgb),
        "etc2-rgba" => Some(BlockFormat::Etc2Rgba),
        other => {
            return Err(format!(
                "unknown --format {other}: auto writes both families, and bc1, bc3, etc2 \
                 and etc2-rgba force one"
            ))
        }
    };
    let srgb = args.flag("linear").is_none();
    let mut images: Vec<PathBuf> = Vec::new();
    for path in args.positional.iter().skip(1) {
        let path = absolute(Path::new(path));
        if path.is_dir() {
            folder_images(&path, &mut images).map_err(|e| format!("{}: {e}", path.display()))?;
        } else {
            images.push(path);
        }
    }
    if images.is_empty() {
        return Err("no images to compress (usage: texture IMAGE|FOLDER...)".into());
    }
    images.sort();
    let (mut written, mut sources, mut blocks) = (0_u32, 0_u64, 0_u64);
    for image in &images {
        let bytes = std::fs::read(image).map_err(|e| format!("{}: {e}", image.display()))?;
        let decoded = Image::decode(&bytes).map_err(|e| format!("{}: {e}", image.display()))?;
        // Any texel that isn't opaque needs the alpha-carrying format of each
        // family; without one, both families' opaque formats do.
        let transparent = decoded.rgba.chunks_exact(4).any(|px| px[3] != 255);
        let formats: Vec<BlockFormat> = match forced {
            Some(format) => vec![format],
            None if transparent => vec![BlockFormat::Bc3, BlockFormat::Etc2Rgba],
            None => vec![BlockFormat::Bc1, BlockFormat::Etc2Rgb],
        };
        let source = std::fs::metadata(image).map_or(0, |m| m.len());
        for format in formats {
            let level = automata_renderer::encode(
                format,
                decoded.width,
                decoded.height,
                srgb,
                &decoded.rgba,
            );
            // The variant's own file, beside the image, named for its family.
            let variant = automata_assets::ktx2::variant_path(image, format.family());
            std::fs::write(&variant, automata_assets::ktx2::write(&level))
                .map_err(|e| format!("{}: {e}", variant.display()))?;
            println!(
                "wrote {} ({}x{}, {}, {} KiB for {} KiB of image)",
                variant.display(),
                decoded.width,
                decoded.height,
                format.name(),
                level.gpu_bytes() / 1024,
                source / 1024
            );
            written += 1;
            blocks += level.gpu_bytes() as u64;
        }
        sources += source;
    }
    println!(
        "{written} compressed variant(s): {blocks} bytes of blocks for {sources} bytes of image"
    );
    Ok(())
}

/// Whether `path` names a PNG or JPEG image.
fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            let extension = extension.to_ascii_lowercase();
            extension == "png" || extension == "jpg" || extension == "jpeg"
        })
}

/// Every PNG or JPEG in `folder` and its subfolders, added to `out`.
fn folder_images(folder: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for item in std::fs::read_dir(folder)? {
        let path = item?.path();
        if path.is_dir() {
            folder_images(&path, out)?;
        } else if is_image_path(&path) {
            out.push(path);
        }
    }
    Ok(())
}

/// `check [PROJECT] [--lang CODE] [--json]`.
fn check(args: &Args, json: bool) -> Result<(), String> {
    let project = absolute(&project(args, 1));
    let cfg = BuildConfig::for_project(&project, None);
    let problems = crate::validate_language(&project, &cfg, args.flag("lang"));
    let ok = !problems.iter().any(|m| m.level == Level::Error);
    if json {
        println!("{}", check_json(&project, &cfg, &problems).to_json());
    } else {
        problems.iter().for_each(print);
        if ok {
            println!("{} is ready to export", cfg.name);
        }
    }
    if ok {
        Ok(())
    } else {
        Err("the project has errors".into())
    }
}

/// `world bake WORLD.world.ron [--force]`.
fn world(args: &Args) -> Result<(), String> {
    match args.positional.get(1).map(String::as_str) {
        Some("bake") => {}
        Some(other) => return Err(format!("unknown world command: {other} (try `world bake`)")),
        None => return Err("usage: world bake WORLD.world.ron [--force]".into()),
    }
    let path = args
        .positional
        .get(2)
        .ok_or("usage: world bake WORLD.world.ron [--force]")?;
    let full = absolute(Path::new(path));
    let folder = full.parent().map(Path::to_path_buf).unwrap_or_default();
    let name = full
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("not a world file: {path}"))?
        .to_string();
    automata_assets::set_root(Some(&folder));
    let report =
        automata_core::world_stream::bake::bake_world(&name, args.flag("force").is_some())?;
    for written in &report.written {
        println!("wrote {}", folder.join(written).display());
    }
    for problem in &report.problems {
        eprintln!("error: {problem}");
    }
    println!(
        "{} stand-in(s) baked, {} already up to date",
        report.written.len(),
        report.up_to_date
    );
    if report.problems.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} cell(s) couldn't be baked",
            report.problems.len()
        ))
    }
}

/// `--version [--json]`.
fn version(json: bool) {
    if json {
        println!(
            "{{\"name\": \"automata-cli\", \"version\": {}, \"protocol\": {}, \"built\": {}, \"source\": {}}}",
            crate::json_string(crate::VERSION),
            crate::TOOL_PROTOCOL,
            crate::ENGINE_BUILT,
            crate::json_string(crate::ENGINE_SOURCE)
        );
    } else {
        // Just the version (scripts read it); the build is in --json and
        // `templates list`.
        println!("automata-cli {}", crate::VERSION);
    }
}

/// `schema [COMPONENT] [--list]`.
fn schema(args: &Args) -> Result<(), String> {
    if args.flag("list").is_some() {
        for c in crate::schema::components() {
            println!("{:<22} {}", c.name, c.description);
        }
        return Ok(());
    }
    let component = args.positional.get(1).map(String::as_str);
    let text = crate::schema::schema(component).ok_or_else(|| {
        format!(
            "no component {:?} (`schema --list` names them)",
            component.unwrap_or_default()
        )
    })?;
    println!("{text}");
    Ok(())
}

/// A check result as JSON: `{"level", "text", "file"?, "entity"?}`.
fn problem_json(m: &Message) -> crate::schema::Value {
    use crate::schema::Value;
    let level = match m.level {
        Level::Info => "info",
        Level::Warning => "warning",
        Level::Error => "error",
    };
    let mut fields = vec![
        ("level".to_string(), Value::Str(level.into())),
        ("text".into(), Value::Str(m.text.clone())),
    ];
    if let Some(f) = &m.file {
        fields.push(("file".into(), Value::Str(f.clone())));
    }
    if let Some(e) = &m.entity {
        fields.push(("entity".into(), Value::Str(e.clone())));
    }
    Value::Obj(fields)
}

/// `check --json`: `{"protocol", "ok", "project", "name", "errors",
/// "warnings", "problems": [...]}`.
fn check_json(project: &Path, cfg: &BuildConfig, problems: &[Message]) -> crate::schema::Value {
    use crate::schema::{obj, Value};
    let count = |level| {
        Value::Int(
            i128::try_from(problems.iter().filter(|m| m.level == level).count()).unwrap_or(0),
        )
    };
    obj([
        ("protocol", Value::Int(i128::from(crate::TOOL_PROTOCOL))),
        (
            "ok",
            Value::Bool(!problems.iter().any(|m| m.level == Level::Error)),
        ),
        (
            "project",
            Value::Str(project.to_string_lossy().into_owned()),
        ),
        ("name", Value::Str(cfg.name.clone())),
        ("errors", count(Level::Error)),
        ("warnings", count(Level::Warning)),
        (
            "problems",
            Value::Arr(problems.iter().map(problem_json).collect()),
        ),
    ])
}

/// `build --json`: builds like `build`, printing one JSON object at the
/// end instead of progress (`{"protocol", "ok", "project", "name",
/// "builds": [{"target", "ok", "folder"?, "executable"?, "archive"?,
/// "error"?}], "problems": [...], "log": [...]}`).
fn build_json(args: &Args, program: &str) -> Result<(), String> {
    use crate::schema::{obj, Value};
    let project = absolute(&project(args, 1));
    let mut cfg = BuildConfig::for_project(&project, None);
    if let Some(key) = args.flag("key") {
        let path = std::path::absolute(key).unwrap_or_else(|_| PathBuf::from(key));
        cfg.android.key = path.to_string_lossy().into_owned();
    }
    if let Some(abis) = args.flag("abis") {
        cfg.android.abis = crate::parse_android_abis(abis)?;
    }
    let targets = args.targets(&cfg.targets)?;
    let mut builds = Vec::new();
    let mut problems: Vec<Message> = Vec::new();
    let mut log = Vec::new();
    let path = |p: &Path| Value::Str(p.to_string_lossy().into_owned());
    for target in targets {
        let mut fields = vec![("target".to_string(), Value::Str(target.name().into()))];
        let template = match args.flag("template") {
            Some(dir) => Some(PathBuf::from(dir)),
            None => crate::current_template(target, &mut |m| {
                if m.level == Level::Info {
                    log.push(Value::Str(m.text));
                } else if !problems.contains(&m) {
                    problems.push(m);
                }
            }),
        };
        let result = match template {
            None => Err(format!(
                "no {} template installed in {} (run: {program} templates download --target {})",
                target.label(),
                crate::templates_dir().display(),
                target.name()
            )),
            Some(template) => crate::export(&project, &cfg, target, &template, &mut |m| {
                if m.level == Level::Info {
                    log.push(Value::Str(m.text));
                } else if !problems.contains(&m) {
                    problems.push(m);
                }
            }),
        };
        match result {
            Ok(out) => {
                fields.push(("ok".into(), Value::Bool(true)));
                fields.push(("folder".into(), path(&out.folder)));
                fields.push(("executable".into(), path(&out.executable)));
                if let Some(a) = &out.archive {
                    fields.push(("archive".into(), path(a)));
                }
            }
            Err(e) => {
                fields.push(("ok".into(), Value::Bool(false)));
                fields.push(("error".into(), Value::Str(e)));
            }
        }
        builds.push(Value::Obj(fields));
    }
    let failed = builds
        .iter()
        .filter(|b| matches!(b, Value::Obj(f) if f.iter().any(|(k, v)| k == "ok" && *v == Value::Bool(false))))
        .count();
    let report = obj([
        ("protocol", Value::Int(i128::from(crate::TOOL_PROTOCOL))),
        ("ok", Value::Bool(failed == 0)),
        ("project", path(&project)),
        ("name", Value::Str(cfg.name.clone())),
        ("builds", Value::Arr(builds)),
        (
            "problems",
            Value::Arr(problems.iter().map(problem_json).collect()),
        ),
        ("log", Value::Arr(log)),
    ]);
    println!("{}", report.to_json());
    if failed > 0 {
        return Err(format!("{failed} build(s) failed"));
    }
    Ok(())
}

/// `serve [PROJECT | FOLDER]`: a project (it has a build.ron) means its
/// web build.
fn serve(args: &Args) -> Result<(), String> {
    let given = absolute(&project(args, 1));
    let root = if given.join(crate::CONFIG_FILE).is_file() {
        let cfg = BuildConfig::for_project(&given, None);
        let folder = crate::web::build_folder(&given, &cfg);
        if !folder.join(crate::web::PAGE).is_file() {
            return Err(format!(
                "{} has no web build yet (run: automata-cli build \"{}\" --target web)",
                cfg.name,
                given.display()
            ));
        }
        folder
    } else if given.is_dir() {
        given
    } else {
        return Err(format!("{} is not a folder", given.display()));
    };
    let port = match args.flag("port") {
        Some(p) => p
            .parse::<u16>()
            .map_err(|_| format!("--port {p}: not a port number"))?,
        None => 8000,
    };
    let host = args.flag("host").unwrap_or("127.0.0.1");
    let server = crate::serve::Server::start_on(&root, host, port)
        .map_err(|e| format!("could not serve on {host}:{port}: {e}"))?;
    println!("serving {}", root.display());
    println!("play: {}  (Ctrl+C stops)", server.url());
    server.wait();
    Ok(())
}

/// `relay [--port N]`: a relay for join codes, until the process stops.
fn relay(args: &Args) -> Result<(), String> {
    let port = match args.flag("port") {
        Some(p) => p
            .parse::<u16>()
            .map_err(|_| format!("--port {p}: not a port number"))?,
        None => automata_net::RELAY_PORT,
    };
    let mut relay = automata_net::Relay::bind(port)
        .map_err(|e| format!("could not run the relay on port {port}: {e}"))?;
    println!("relay on UDP and TCP port {} (Ctrl+C stops)", relay.port());
    println!(
        "games reach it with relay: \"<this machine's address>:{}\" in build.ron",
        relay.port()
    );
    let stop = std::sync::atomic::AtomicBool::new(false);
    relay.run(&stop, &mut |line| println!("{line}"));
    Ok(())
}

/// `steampipe [PROJECT] [--depot N] [--branch B] [--content DIR] [--out DIR]
/// [--preview]`: the two `SteamPipe` build scripts that upload a staged
/// build, written beside the project.
fn steampipe(args: &Args) -> Result<(), String> {
    let project = absolute(&project(args, 1));
    let cfg = BuildConfig::for_project(&project, None);
    let mut steam = cfg.steam.clone();
    if let Some(depot) = args.flag("depot") {
        steam.depot_id = depot
            .trim()
            .parse()
            .map_err(|_| format!("--depot takes the depot's number, not {depot:?}"))?;
    }
    if let Some(branch) = args.flag("branch") {
        steam.branch = branch.trim().to_string();
    }
    let content = args.flag("content").map_or_else(
        || project.join(&cfg.output).join("game"),
        |dir| std::path::absolute(dir).unwrap_or_else(|_| PathBuf::from(dir)),
    );
    let out = args.flag("out").map_or_else(
        || project.join("steam"),
        |dir| std::path::absolute(dir).unwrap_or_else(|_| PathBuf::from(dir)),
    );
    let (app, depot) = crate::steam::steampipe(
        &steam,
        &cfg.name,
        &cfg.version,
        &content,
        &out,
        args.flag("preview").is_some(),
    )?;
    println!("app build:   {}", app.display());
    println!("depot build: {}", depot.display());
    println!(
        "upload with: steamcmd +login <your account> +run_app_build {} +quit",
        app.display()
    );
    Ok(())
}

fn keygen(args: &Args, program: &str) -> Result<(), String> {
    let file = args
        .positional
        .get(1)
        .ok_or_else(|| format!("usage: {program} keygen FILE [--name NAME]"))?;
    let name = args
        .flag("name")
        .filter(|n| !n.trim().is_empty())
        .unwrap_or("AUTOMATA developer");
    println!("making a release key (RSA 2048)…");
    let key = crate::android::pem::create_release_key(Path::new(file), name.trim())?;
    println!("made {file}");
    println!(
        "  certificate: CN={}, SHA-256 {}",
        name.trim(),
        crate::android::sign::certificate_fingerprint(&key)
    );
    println!("Keep it private and back it up: every update of your game must be signed");
    println!("with this key. Keep it outside the project folder and out of version control.");
    println!(
        "Use it: android.key in build.ron (or --key FILE, or ${}).",
        crate::android::pem::RELEASE_KEY_ENV
    );
    Ok(())
}

fn templates(args: &Args, program: &str) -> Result<(), String> {
    let sub = args.positional.get(1).map_or("list", String::as_str);
    let host = Target::host().map_or_else(Vec::new, |t| vec![t]);
    match sub {
        "path" => println!("{}", crate::templates_dir().display()),
        "list" => {
            println!(
                "templates in {} (this engine: {})",
                crate::templates_dir().display(),
                crate::build_label()
            );
            for t in Target::ALL {
                match crate::find_template(t) {
                    Some(dir) if crate::template_outdated(&dir, t).is_some() => println!(
                        "  {:<8} outdated (older than this engine: run {program} templates download --target {})",
                        t.name(),
                        t.name()
                    ),
                    Some(dir) => {
                        let kind = if crate::template_has_runtime(&dir) {
                            "installed"
                        } else {
                            "installed (development: uses the Python on PATH)"
                        };
                        println!(
                            "  {:<8} {kind}, engine {}",
                            t.name(),
                            crate::template_build_label(&dir)
                        );
                        if crate::template_behind_ignoring_checks(&dir) {
                            println!(
                                "           from an older engine build than this one ({}): the next build downloads the current one, or run {program} templates download --target {}",
                                crate::build_label(),
                                t.name()
                            );
                        }
                    }
                    None => println!("  {:<8} missing", t.name()),
                }
            }
        }
        "download" => {
            for t in args.targets(&Target::ALL)? {
                println!("downloading the {} template…", t.label());
                let dir = crate::download_template(t)?;
                println!("installed {}", dir.display());
                if let Some(why) = crate::template_outdated(&dir, t) {
                    eprintln!(
                        "warning: {why}; the published template hasn't caught up with this engine yet"
                    );
                }
            }
        }
        "install" => {
            let archive = args
                .positional
                .get(2)
                .ok_or("templates install ARCHIVE --target T")?;
            for t in args.targets(&host)? {
                let dir = crate::install_template(Path::new(archive), t)?;
                println!("installed {}", dir.display());
            }
        }
        "dev" => {
            let player = args.positional.get(2).ok_or("templates dev PLAYER")?;
            for t in args.targets(&host)? {
                let dir = crate::install_dev_template(Path::new(player), t)?;
                println!("installed a development template in {}", dir.display());
            }
        }
        "pack" => {
            let dir = args
                .positional
                .get(2)
                .ok_or("templates pack DIR --target T --out ARCHIVE")?;
            let target = args
                .targets(&host)?
                .into_iter()
                .next()
                .ok_or("--target is required")?;
            let out = args.flag("out").ok_or("--out is required")?;
            crate::pack_template(Path::new(dir), target, Path::new(out))?;
            println!("packed {out}");
        }
        other => {
            return Err(format!(
                "unknown templates command: {other} (see `{program} help`)"
            ))
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_args(args: &[&str]) -> Result<(), String> {
        run(args.iter().map(ToString::to_string), "automata-cli")
    }

    /// A 2x2 PNG of one opaque colour.
    const OPAQUE_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 2, 8, 6,
        0, 0, 0, 114, 182, 13, 36, 0, 0, 0, 17, 73, 68, 65, 84, 120, 218, 99, 56, 97, 163, 241, 31,
        132, 25, 96, 12, 0, 76, 252, 8, 173, 179, 181, 125, 209, 0, 0, 0, 0, 73, 69, 78, 68, 174,
        66, 96, 130,
    ];

    /// The same 2x2 with one translucent texel.
    const ALPHA_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 2, 8, 6,
        0, 0, 0, 114, 182, 13, 36, 0, 0, 0, 19, 73, 68, 65, 84, 120, 218, 99, 56, 97, 163, 241, 31,
        136, 27, 24, 160, 140, 255, 0, 72, 6, 8, 46, 75, 34, 184, 27, 0, 0, 0, 0, 73, 69, 78, 68,
        174, 66, 96, 130,
    ];

    #[test]
    fn texture_writes_a_variant_beside_each_image() {
        let dir = std::env::temp_dir().join(format!("automata-texture-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("maps")).unwrap();
        std::fs::write(dir.join("rock.png"), OPAQUE_PNG).unwrap();
        std::fs::write(dir.join("maps/leaf.png"), ALPHA_PNG).unwrap();
        run_args(&["texture", dir.to_str().unwrap()]).unwrap();
        let read = |name: &str| {
            let path = dir.join(name);
            assert!(path.is_file(), "{} was not written", path.display());
            automata_assets::ktx2::read(&std::fs::read(path).unwrap()).unwrap()
        };
        // Opaque goes to BC1, transparent to BC3, and each carries its mips.
        let rock = read("rock.bc.ktx2");
        assert_eq!((rock.width, rock.height), (2, 2));
        assert_eq!(rock.format, BlockFormat::Bc1);
        assert!(rock.srgb);
        assert_eq!(rock.level_count(), 2);
        let leaf = read("maps/leaf.bc.ktx2");
        assert_eq!(leaf.format, BlockFormat::Bc3);
        // The same image again for the devices without BC, in the family's
        // own formats and with the same mips.
        let rock_etc2 = read("rock.etc2.ktx2");
        assert_eq!(rock_etc2.format, BlockFormat::Etc2Rgb);
        assert_eq!((rock_etc2.width, rock_etc2.height), (2, 2));
        assert_eq!(rock_etc2.level_count(), 2);
        assert_eq!(read("maps/leaf.etc2.ktx2").format, BlockFormat::Etc2Rgba);
        // Both variants stand for the same picture, whichever a device reads.
        let average = |image: &automata_renderer::CompressedImage| {
            let pixels = image.pixels();
            let count = u32::try_from(pixels.len() / 4).unwrap_or(1).max(1);
            let mut total = [0_u32; 3];
            for px in pixels.chunks_exact(4) {
                for (channel, sum) in total.iter_mut().enumerate() {
                    *sum += u32::from(px[channel]);
                }
            }
            total.map(|sum| sum / count)
        };
        let (bc, etc2) = (average(&rock), average(&rock_etc2));
        for (left, right) in bc.iter().zip(etc2) {
            assert!(
                left.abs_diff(right) <= 16,
                "BC {bc:?} against ETC2 {etc2:?}"
            );
        }
        // A named format writes that variant alone, and --linear a data map.
        let rock = dir.join("rock.png");
        let rock = rock.to_str().unwrap();
        run_args(&["texture", rock, "--format", "etc2-rgba", "--linear"]).unwrap();
        let rock_etc2 = read("rock.etc2.ktx2");
        assert_eq!(rock_etc2.format, BlockFormat::Etc2Rgba);
        assert!(!rock_etc2.srgb);
        run_args(&["texture", rock, "--format", "bc3", "--linear"]).unwrap();
        let rock = read("rock.bc.ktx2");
        assert_eq!(rock.format, BlockFormat::Bc3);
        assert!(!rock.srgb);
        // Nothing to compress, and a format no GPU here samples.
        assert!(run_args(&["texture"]).is_err());
        assert!(run_args(&["texture", "--format", "astc", dir.to_str().unwrap()]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn world_bake_writes_each_cells_stand_in() {
        let dir = std::env::temp_dir().join(format!("automata-world-bake-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("big")).unwrap();
        let world = automata_core::WorldFile {
            cell_size: 16.0,
            cells: vec![(0, 0), (1, 0)],
            ..automata_core::WorldFile::default()
        };
        std::fs::write(dir.join("big.world.ron"), world.to_ron().unwrap()).unwrap();
        let cell = automata_core::scene_file::SceneFile {
            version: 1,
            entities: vec![automata_core::scene_file::EntityData {
                name: Some("Ground".into()),
                transform: Some(automata_core::scene_file::TransformData::default()),
                terrain: Some(automata_scene::Terrain::new(16.0, 9)),
                ..Default::default()
            }],
        };
        std::fs::write(dir.join("big/0_0.cell.ron"), cell.to_ron().unwrap()).unwrap();
        // Cell (1, 0) is missing: the other still bakes, and it says so.
        let file = dir.join("big.world.ron");
        let err = run_args(&["world", "bake", file.to_str().unwrap()]).unwrap_err();
        assert!(err.contains("1 cell"), "{err}");
        let obj = std::fs::read_to_string(dir.join("big/0_0.far.obj")).unwrap();
        assert!(obj.contains("mtllib 0_0.far.mtl") && obj.contains("\nf "));
        std::fs::write(dir.join("big/1_0.cell.ron"), cell.to_ron().unwrap()).unwrap();
        run_args(&["world", "bake", "--force", file.to_str().unwrap()]).unwrap();
        assert!(dir.join("big/1_0.far.obj").is_file());
        assert!(run_args(&["world", "melt"]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn switches_take_no_value() {
        let args = Args::parse(["check", "--json", "game"].map(String::from).into_iter());
        assert_eq!(args.positional, ["check", "game"]);
        assert_eq!(args.flag("json"), Some(""));
        // Valued flags still take the next word.
        let args = Args::parse(
            ["build", "--target", "web", "game"]
                .map(String::from)
                .into_iter(),
        );
        assert_eq!(args.flag("target"), Some("web"));
        assert_eq!(args.positional, ["build", "game"]);
    }

    #[test]
    fn check_json_names_the_file_and_entity_of_each_problem() {
        let dir = std::env::temp_dir().join(format!("automata-check-json-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let scene = automata_core::scene_file::SceneFile {
            version: 1,
            entities: vec![automata_core::scene_file::EntityData {
                name: Some("Hero \"1\"".into()),
                script: Some(automata_core::scene_file::Script {
                    path: "scripts/missing.py".into(),
                }),
                ..Default::default()
            }],
        };
        std::fs::write(dir.join("level.ron"), scene.to_ron().unwrap()).unwrap();
        BuildConfig::for_project(&dir, Some(&dir.join("level.ron")))
            .save(&dir)
            .unwrap();
        let cfg = BuildConfig::for_project(&dir, None);
        let problems = crate::validate(&dir, &cfg);
        let missing = problems
            .iter()
            .find(|m| m.text.contains("missing.py"))
            .expect("the missing script is reported");
        assert_eq!(missing.file.as_deref(), Some("level.ron"));
        assert_eq!(missing.entity.as_deref(), Some("Hero \"1\""));
        let json = check_json(&dir, &cfg, &problems).to_json();
        assert!(json.contains("\"protocol\": 1"), "{json}");
        assert!(json.contains("\"ok\": false"), "{json}");
        assert!(
            json.contains("\"entity\": \"Hero \\\"1\\\"\""),
            "escaped: {json}"
        );
        assert!(json.contains("\"file\": \"level.ron\""), "{json}");
        assert_eq!(
            run_args(&["check", "--json", dir.to_str().unwrap()]),
            Err("the project has errors".into())
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn schema_and_version_commands() {
        assert_eq!(run_args(&["schema", "point_light"]), Ok(()));
        assert!(run_args(&["schema", "warp_drive"])
            .unwrap_err()
            .contains("no component"));
        assert_eq!(run_args(&["schema", "--list"]), Ok(()));
        assert_eq!(run_args(&["--version", "--json"]), Ok(()));
        assert!(USAGE.contains("automata-cli schema [COMPONENT] [--list]"));
    }

    #[test]
    fn the_relay_command_says_what_is_wrong() {
        assert!(USAGE.contains("automata-cli relay [--port 7778]"));
        assert_eq!(
            run_args(&["relay", "--port", "lots"]),
            Err("--port lots: not a port number".into())
        );
        // A port someone else has.
        let taken = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
        let port = taken.local_addr().unwrap().port();
        let err = run_args(&["relay", "--port", &port.to_string()]).unwrap_err();
        assert!(
            err.starts_with(&format!("could not run the relay on port {port}:")),
            "{err}"
        );
    }
}
