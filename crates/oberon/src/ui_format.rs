//! `oberon ui`: check, convert and describe UI documents, for people and
//! for the tools that write them.
//!
//! [`check_file`] says what's wrong with a document. Errors stop it from
//! loading. Warnings cover what the game ignores or draws oddly: unknown
//! fields, widget names used twice, an animation track whose widget is
//! missing, an image that isn't there. [`convert`] rewrites a document in
//! the other spelling, and [`SCHEMA`] is the JSON Schema of `.ui.json`
//! files.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::json::Json;
use crate::uidoc::{
    self, DocFormat, NodeKind, UiDoc, UiNode, ANIM_EASES, ANIM_PROPERTIES, FORMAT, FORMAT_VERSION,
    THEME_SLOTS,
};

/// The JSON Schema of version 1 `.ui.json` files.
pub const SCHEMA: &str = include_str!("../../../docs/ui-format/automata-ui-1.schema.json");

/// What `oberon ui check --json` prints says its shape with this.
pub const CHECK_PROTOCOL: &str = "oberon-ui-check/1";

/// A document's fields, as files spell them.
pub const DOC_FIELDS: [&str; 14] = [
    "format",
    "version",
    "design_size",
    "hud",
    "modal",
    "pause",
    "escape",
    "theme",
    "nodes",
    "animations",
    "show_animation",
    "hide_animation",
    "extensions",
    "$schema",
];

/// A node's fields.
pub const NODE_FIELDS: [&str; 28] = [
    "kind",
    "name",
    "text",
    "anchor",
    "x",
    "y",
    "width",
    "height",
    "gap",
    "padding",
    "columns",
    "panel",
    "title",
    "size",
    "color",
    "align",
    "font",
    "value",
    "min",
    "max",
    "step",
    "enabled",
    "visible",
    "fit",
    "region",
    "slice",
    "children",
    "extensions",
];

/// An animation's fields.
pub const ANIMATION_FIELDS: [&str; 4] = ["name", "looping", "length", "tracks"];
/// A track's fields.
pub const TRACK_FIELDS: [&str; 3] = ["target", "property", "keys"];
/// A key's fields.
pub const KEY_FIELDS: [&str; 3] = ["time", "value", "ease"];
/// The theme's fields besides [`THEME_SLOTS`].
pub const THEME_EXTRA_FIELDS: [&str; 2] = ["text_size", "font"];

/// One thing [`check_file`] found.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    /// Where in the document (`nodes[0].children[2].anchor`); empty: the
    /// whole file.
    pub at: String,
    /// What's wrong, and what to do.
    pub message: String,
    /// It doesn't load (otherwise it loads, and this is a warning).
    pub error: bool,
}

impl Problem {
    fn warn(at: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            at: at.into(),
            message: message.into(),
            error: false,
        }
    }

    fn error(at: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            at: at.into(),
            message: message.into(),
            error: true,
        }
    }
}

/// What a check of one file found.
#[derive(Debug, Clone)]
pub struct Checked {
    /// The file.
    pub path: PathBuf,
    /// The document, when it loads.
    pub doc: Option<UiDoc>,
    /// Errors first, then warnings, each in document order.
    pub problems: Vec<Problem>,
}

impl Checked {
    /// Whether it has errors.
    #[must_use]
    pub fn failed(&self) -> bool {
        self.problems.iter().any(|p| p.error)
    }
}

/// `ron::Value` as [`Json`], for looking at field names (enum variants
/// like `Label` come through as `null`: only the keys matter here).
fn ron_to_json(v: &ron::Value) -> Json {
    match v {
        ron::Value::Bool(b) => Json::Bool(*b),
        ron::Value::Char(c) => Json::Str(c.to_string()),
        ron::Value::Map(m) => Json::Obj(
            m.iter()
                .map(|(k, v)| {
                    let key = match k {
                        ron::Value::String(s) => s.clone(),
                        other => format!("{other:?}"),
                    };
                    (key, ron_to_json(v))
                })
                .collect(),
        ),
        ron::Value::Number(n) => match n {
            ron::Number::Integer(i) => Json::Int(*i),
            ron::Number::Float(f) => Json::Float(f.get()),
        },
        ron::Value::Option(o) => o.as_deref().map_or(Json::Null, ron_to_json),
        ron::Value::String(s) => Json::Str(s.clone()),
        ron::Value::Seq(items) => Json::Arr(items.iter().map(ron_to_json).collect()),
        ron::Value::Unit => Json::Null,
    }
}

/// Fields of the object `value` that aren't in `known`.
fn unknown_in(value: &Json, known: &[&str], at: &str, out: &mut Vec<Problem>) {
    let Json::Obj(pairs) = value else {
        return;
    };
    for (key, _) in pairs {
        if !known.contains(&key.as_str()) {
            let hint = if key.starts_with("x-") {
                format!(" — tools keep their own data in `extensions` (\"extensions\": {{\"{key}\": …}})")
            } else {
                String::new()
            };
            out.push(Problem::warn(
                join(at, key),
                format!(
                    "`{key}` isn't part of {FORMAT} version {FORMAT_VERSION}: the game ignores \
                     it and Oberon drops it when it saves{hint}"
                ),
            ));
        }
    }
}

fn join(at: &str, key: &str) -> String {
    if at.is_empty() {
        key.to_string()
    } else {
        format!("{at}.{key}")
    }
}

/// Fields nobody reads, anywhere in the document.
fn unknown_fields(value: &Json) -> Vec<Problem> {
    fn nodes(list: Option<&Json>, at: &str, out: &mut Vec<Problem>) {
        for (i, node) in list
            .and_then(Json::as_arr)
            .unwrap_or(&[])
            .iter()
            .enumerate()
        {
            let here = format!("{at}[{i}]");
            unknown_in(node, &NODE_FIELDS, &here, out);
            nodes(node.get("children"), &format!("{here}.children"), out);
        }
    }
    let mut out = Vec::new();
    unknown_in(value, &DOC_FIELDS, "", &mut out);
    if let Some(theme) = value.get("theme") {
        let known: Vec<&str> = THEME_SLOTS
            .iter()
            .chain(&THEME_EXTRA_FIELDS)
            .copied()
            .collect();
        unknown_in(theme, &known, "theme", &mut out);
    }
    nodes(value.get("nodes"), "nodes", &mut out);
    let anims = value
        .get("animations")
        .and_then(Json::as_arr)
        .unwrap_or(&[]);
    for (a, anim) in anims.iter().enumerate() {
        let at = format!("animations[{a}]");
        unknown_in(anim, &ANIMATION_FIELDS, &at, &mut out);
        let tracks = anim.get("tracks").and_then(Json::as_arr).unwrap_or(&[]);
        for (t, track) in tracks.iter().enumerate() {
            let at = format!("{at}.tracks[{t}]");
            unknown_in(track, &TRACK_FIELDS, &at, &mut out);
            let keys = track.get("keys").and_then(Json::as_arr).unwrap_or(&[]);
            for (k, key) in keys.iter().enumerate() {
                unknown_in(key, &KEY_FIELDS, &format!("{at}.keys[{k}]"), &mut out);
            }
        }
    }
    out
}

/// What the game would make of the document's contents. `root` is the
/// project folder that image and font paths start from (`None`: don't
/// look for the files).
#[must_use]
pub fn check_doc(doc: &UiDoc, root: Option<&Path>) -> Vec<Problem> {
    let mut out = Vec::new();
    let (w, h) = doc.design_size;
    if !(w > 0.0 && h > 0.0) {
        out.push(Problem::error(
            "design_size",
            format!("must be two sizes above 0, not ({w}, {h})"),
        ));
    }
    let mut theme = doc.theme.clone();
    for slot in THEME_SLOTS {
        if let Some(Some(colour)) = theme.slot_mut(slot) {
            check_colour(colour, &format!("theme.{slot}"), &mut out);
        }
    }
    if let Some(size) = doc.theme.text_size.filter(|s| *s <= 0.0) {
        out.push(Problem::warn(
            "theme.text_size",
            format!("{size} draws no text"),
        ));
    }
    if let Some(font) = &doc.theme.font {
        check_file_ref(font, root, "theme.font", "font", &mut out);
    }
    check_extensions(&doc.extensions, "", &mut out);
    let mut names: Vec<(String, String)> = Vec::new();
    for (i, node) in doc.nodes.iter().enumerate() {
        check_node(
            node,
            &format!("nodes[{i}]"),
            true,
            root,
            &mut names,
            &mut out,
        );
    }
    let mut anim_names: Vec<&str> = Vec::new();
    for (a, anim) in doc.animations.iter().enumerate() {
        let at = format!("animations[{a}]");
        if anim.name.is_empty() {
            out.push(Problem::warn(
                join(&at, "name"),
                "has no name, so scripts can't play it",
            ));
        } else if anim_names.contains(&anim.name.as_str()) {
            out.push(Problem::warn(
                join(&at, "name"),
                format!(
                    "another animation is called {:?}: play() finds the first",
                    anim.name
                ),
            ));
        }
        anim_names.push(&anim.name);
        if anim.length < 0.0 {
            out.push(Problem::warn(
                join(&at, "length"),
                "is below 0 (0 means: until the last key)",
            ));
        }
        for (t, track) in anim.tracks.iter().enumerate() {
            let at = format!("{at}.tracks[{t}]");
            if !track.target.is_empty() && !names.iter().any(|(n, _)| *n == track.target) {
                out.push(Problem::warn(
                    join(&at, "target"),
                    format!(
                        "no widget is called {:?}, so this track moves nothing",
                        track.target
                    ),
                ));
            }
            if !ANIM_PROPERTIES.contains(&track.property.as_str()) {
                out.push(Problem::warn(
                    join(&at, "property"),
                    format!(
                        "{:?} isn't a property animations move (use one of: {})",
                        track.property,
                        ANIM_PROPERTIES.join(", ")
                    ),
                ));
            }
            let colour = track.property == "color";
            let mut last = f32::NEG_INFINITY;
            for (k, key) in track.keys.iter().enumerate() {
                let at = format!("{at}.keys[{k}]");
                if key.time < 0.0 || key.time < last {
                    out.push(Problem::warn(
                        join(&at, "time"),
                        "keys go by time, from 0 up: this one is before the one above",
                    ));
                }
                last = last.max(key.time);
                match (&key.value, colour) {
                    (uidoc::AnimValue::Number(_), true) => out.push(Problem::warn(
                        join(&at, "value"),
                        "a color track's keys are colours [r, g, b, a]",
                    )),
                    (uidoc::AnimValue::Color(_), false) => out.push(Problem::warn(
                        join(&at, "value"),
                        format!("a {} track's keys are numbers", track.property),
                    )),
                    (uidoc::AnimValue::Color(c), true) => {
                        check_colour(c, &join(&at, "value"), &mut out);
                    }
                    _ => {}
                }
                if !key.ease.is_empty() && !ANIM_EASES.contains(&key.ease.as_str()) {
                    out.push(Problem::warn(
                        join(&at, "ease"),
                        format!("{:?} isn't an ease (it moves linearly)", key.ease),
                    ));
                }
            }
        }
    }
    for (field, name) in [
        ("show_animation", &doc.show_animation),
        ("hide_animation", &doc.hide_animation),
    ] {
        if !name.is_empty() && !anim_names.contains(&name.as_str()) {
            out.push(Problem::warn(
                field,
                format!("no animation is called {name:?}, so none plays"),
            ));
        }
    }
    out
}

fn check_extensions(ext: &uidoc::Extensions, at: &str, out: &mut Vec<Problem>) {
    for key in ext.keys().filter(|k| !k.starts_with("x-")) {
        out.push(Problem::warn(
            join(at, &format!("extensions.{key}")),
            format!("extension keys start with x- and name the tool (\"x-{key}\"), so tools don't clash"),
        ));
    }
}

fn check_colour(c: &[f32; 4], at: &str, out: &mut Vec<Problem>) {
    if c.iter().any(|v| !(0.0..=1.0).contains(v)) {
        out.push(Problem::warn(
            at,
            format!("colours are r, g, b, a from 0 to 1 (sRGB), not {c:?}"),
        ));
    }
}

fn check_file_ref(file: &str, root: Option<&Path>, at: &str, what: &str, out: &mut Vec<Problem>) {
    if let Some(root) = root {
        if !file.is_empty() && !root.join(file).is_file() {
            out.push(Problem::warn(
                at,
                format!(
                    "the {what} {file:?} isn't in the project ({})",
                    root.display()
                ),
            ));
        }
    }
}

fn check_node(
    node: &UiNode,
    at: &str,
    top: bool,
    root: Option<&Path>,
    names: &mut Vec<(String, String)>,
    out: &mut Vec<Problem>,
) {
    if !node.name.is_empty() {
        if let Some((_, first)) = names.iter().find(|(n, _)| *n == node.name) {
            out.push(Problem::warn(
                join(at, "name"),
                format!(
                    "{first} is called {:?} too: scripts reach the first one",
                    node.name
                ),
            ));
        } else {
            names.push((node.name.clone(), at.to_string()));
        }
    }
    if node.kind == NodeKind::Custom && node.name.is_empty() {
        out.push(Problem::warn(
            at,
            "a Custom widget needs a name: scripts draw it with screen.on_draw(name, fn)",
        ));
    }
    if !node.anchor.is_empty() {
        if !top {
            out.push(Problem::warn(
                join(at, "anchor"),
                "only top-level nodes are anchored; its layout places this one",
            ));
        } else if uidoc::anchor_fractions(&node.anchor).is_none() {
            let all: Vec<&str> = uidoc::ANCHORS.iter().map(|(n, ..)| *n).collect();
            out.push(Problem::warn(
                join(at, "anchor"),
                format!(
                    "{:?} isn't an anchor (use one of: {})",
                    node.anchor,
                    all.join(", ")
                ),
            ));
        }
    }
    if !matches!(node.align.as_str(), "left" | "center" | "right") {
        out.push(Problem::warn(
            join(at, "align"),
            format!("{:?}: use left, center or right", node.align),
        ));
    }
    for (field, v) in [
        ("width", node.width),
        ("height", node.height),
        ("size", node.size),
    ] {
        if let Some(v) = v.filter(|v| *v < 0.0) {
            out.push(Problem::warn(join(at, field), format!("{v} is below 0")));
        }
    }
    if let Some(c) = &node.color {
        check_colour(c, &join(at, "color"), out);
    }
    if node.kind.has_value() && node.max <= node.min && node.kind == NodeKind::Slider {
        out.push(Problem::warn(
            join(at, "max"),
            format!("max ({}) must be above min ({})", node.max, node.min),
        ));
    }
    if node.kind == NodeKind::Image {
        if node.text.is_empty() {
            out.push(Problem::warn(
                join(at, "text"),
                "an image's text is its file, and it's empty",
            ));
        } else {
            check_file_ref(&node.text, root, &join(at, "text"), "image", out);
        }
        if !node.fit.is_empty() && automata_renderer::ImageFit::parse(&node.fit).is_none() {
            out.push(Problem::warn(
                join(at, "fit"),
                format!(
                    "{:?} isn't a fit (use one of: {})",
                    node.fit,
                    automata_renderer::ImageFit::NAMES.join(", ")
                ),
            ));
        }
    }
    if !node.font.is_empty() {
        check_file_ref(&node.font, root, &join(at, "font"), "font", out);
    }
    if !node.children.is_empty() && !node.kind.is_layout() {
        out.push(Problem::warn(
            join(at, "children"),
            format!(
                "a {} has no children (only Column, Row and Stack do): they aren't drawn",
                node.kind.label()
            ),
        ));
    }
    check_extensions(&node.extensions, at, out);
    for (i, child) in node.children.iter().enumerate() {
        check_node(
            child,
            &format!("{at}.children[{i}]"),
            false,
            root,
            names,
            out,
        );
    }
}

/// The project folder a document's paths start from: the folder holding
/// its `ui/` folder.
#[must_use]
pub fn project_of(path: &Path) -> Option<PathBuf> {
    let path = std::fs::canonicalize(path).ok()?;
    path.ancestors()
        .find(|a| a.file_name().is_some_and(|n| n == "ui"))
        .and_then(Path::parent)
        .map(Path::to_path_buf)
}

/// Checks one document's text (`path` says its spelling and where its
/// project is).
#[must_use]
pub fn check_text(text: &str, path: &Path) -> Checked {
    let format = DocFormat::of(path).unwrap_or(DocFormat::Ron);
    let mut problems = Vec::new();
    let doc = match UiDoc::parse_as(text, format) {
        Ok(doc) => Some(doc),
        Err(e) => {
            problems.push(Problem::error("", e));
            None
        }
    };
    let value = match format {
        DocFormat::Json => Json::parse(text).ok(),
        DocFormat::Ron => ron::from_str::<ron::Value>(text)
            .ok()
            .map(|v| ron_to_json(&v)),
    };
    if let Some(value) = &value {
        problems.extend(unknown_fields(value));
        if value.get("format").is_none() && doc.is_some() {
            problems.push(Problem::warn(
                "format",
                format!(
                    "missing: add \"format\": \"{FORMAT}\" and \"version\": {FORMAT_VERSION} so \
                     tools know what the file is (Oberon adds them when it saves)"
                ),
            ));
        }
    }
    if let Some(doc) = &doc {
        problems.extend(check_doc(doc, project_of(path).as_deref()));
    }
    if let Some(ron) = uidoc::shadowed_by(path) {
        problems.push(Problem::warn(
            "",
            format!(
                "{} has the same name: the game uses that one and ignores this file",
                ron.file_name().unwrap_or_default().to_string_lossy()
            ),
        ));
    }
    problems.sort_by_key(|p| !p.error);
    Checked {
        path: path.to_path_buf(),
        doc,
        problems,
    }
}

/// Checks one document file.
#[must_use]
pub fn check_file(path: &Path) -> Checked {
    match std::fs::read_to_string(path) {
        Ok(text) => check_text(&text, path),
        Err(e) => Checked {
            path: path.to_path_buf(),
            doc: None,
            problems: vec![Problem::error("", format!("can't read it: {e}"))],
        },
    }
}

/// Every UI document under `dir`, sorted.
#[must_use]
pub fn find_docs(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        for e in read.flatten() {
            let p = e.path();
            let hidden = p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with('.') || n == "build" || n == "target");
            if p.is_dir() && !hidden && depth < 8 {
                walk(&p, depth + 1, out);
            } else if uidoc::is_ui_doc_path(&p) {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, 0, &mut out);
    out.sort();
    out
}

/// Rewrites `from` in `to`'s spelling at `out` (default: beside it, with
/// the other ending). Returns where it wrote.
///
/// # Errors
/// It doesn't load (fix what `oberon ui check` says first), or the file
/// can't be written.
pub fn convert(from: &Path, to: Option<DocFormat>, out: Option<&Path>) -> Result<PathBuf, String> {
    let source = DocFormat::of(from).ok_or_else(|| {
        format!(
            "{}: UI documents end in .ui.ron or .ui.json",
            from.display()
        )
    })?;
    let to = to
        .or_else(|| out.and_then(DocFormat::of))
        .unwrap_or(match source {
            DocFormat::Ron => DocFormat::Json,
            DocFormat::Json => DocFormat::Ron,
        });
    let doc = UiDoc::load(from)?;
    let dest = match out {
        Some(p) => p.to_path_buf(),
        None => {
            let file = from
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            let stem = &file[..file.len() - source.extension().len()];
            from.with_file_name(format!("{stem}{}", to.extension()))
        }
    };
    if DocFormat::of(&dest).is_some_and(|f| f != to) {
        return Err(format!(
            "{} ends in {}, not {}",
            dest.display(),
            DocFormat::of(&dest).map_or("", DocFormat::extension),
            to.extension()
        ));
    }
    let name = uidoc::screen_name(from);
    let text = doc.to_text(to, &name);
    if let Some(dir) = dest.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(&dest, text).map_err(|e| format!("{}: {e}", dest.display()))?;
    Ok(dest)
}

/// The help text of `oberon ui`.
pub const HELP: &str = "\
usage: oberon ui check [PATH…] [--json]
       oberon ui convert FILE… [--to json|ron] [--out PATH] [--replace]
       oberon ui schema

UI documents (ui/NAME.ui.ron or ui/NAME.ui.json) are one format in two
spellings, so any tool can write screens the game draws. See the wiki page
\"The UI format\".

check     loads each document like the game does and says what's wrong:
          errors (it doesn't load) and warnings (fields nobody reads, names
          used twice, animation tracks with no widget, missing images…).
          PATH is files or folders (default: the project's ui/ folder).
          Exits 1 when a document has errors. --json prints one JSON object
          (\"protocol\": \"oberon-ui-check/1\") with every file and problem.
convert   writes FILE in the other spelling beside it (hud.ui.ron →
          hud.ui.json), nothing lost: other tools' extensions come too.
          --to picks the spelling, --out the file (one FILE; - for stdout),
          --replace deletes FILE afterwards (otherwise the .ui.ron wins
          while both are there).
schema    prints the JSON Schema of .ui.json files.";

/// Runs `oberon ui …` (`args`: what follows `ui`).
pub fn command(args: &[String]) -> ExitCode {
    match run(args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("oberon ui: {e}");
            eprintln!("run `oberon help ui` for the options");
            ExitCode::from(crate::cli::USAGE_ERROR)
        }
    }
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    let Some((sub, rest)) = args.split_first() else {
        println!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    };
    let mut pos = Vec::new();
    let mut flags: Vec<(String, String)> = Vec::new();
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" | "--replace" => flags.push((a[2..].to_string(), String::new())),
            "--to" | "--out" => {
                let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
                flags.push((a[2..].to_string(), v.clone()));
            }
            s if s.starts_with("--") => {
                if let Some((k, v)) = s[2..]
                    .split_once('=')
                    .filter(|(k, _)| matches!(*k, "to" | "out"))
                {
                    flags.push((k.to_string(), v.to_string()));
                } else {
                    return Err(format!("unknown option {s}"));
                }
            }
            _ => pos.push(PathBuf::from(a)),
        }
    }
    let flag = |n: &str| {
        flags
            .iter()
            .rev()
            .find(|(k, _)| k == n)
            .map(|(_, v)| v.as_str())
    };
    let allow = |ok: &[&str]| -> Result<(), String> {
        match flags.iter().find(|(k, _)| !ok.contains(&k.as_str())) {
            Some((k, _)) => Err(format!("`oberon ui {sub}` has no --{k}")),
            None => Ok(()),
        }
    };
    match sub.as_str() {
        "check" => {
            allow(&["json"])?;
            Ok(check_command(&pos, flag("json").is_some()))
        }
        "convert" => {
            allow(&["to", "out", "replace"])?;
            let to = match flag("to") {
                None => None,
                Some("json") => Some(DocFormat::Json),
                Some("ron") => Some(DocFormat::Ron),
                Some(t) => return Err(format!("--to takes json or ron, not {t}")),
            };
            if pos.is_empty() {
                return Err("convert needs a FILE".into());
            }
            let out = flag("out");
            if out.is_some() && pos.len() > 1 {
                return Err("--out takes one FILE".into());
            }
            if out == Some("-") {
                let from = &pos[0];
                let doc = UiDoc::load(from)?;
                let to = to.unwrap_or(match DocFormat::of(from) {
                    Some(DocFormat::Json) => DocFormat::Ron,
                    _ => DocFormat::Json,
                });
                print!("{}", doc.to_text(to, &uidoc::screen_name(from)));
                return Ok(ExitCode::SUCCESS);
            }
            let mut failed = false;
            for from in &pos {
                match convert(from, to, out.map(Path::new)) {
                    Ok(dest) => {
                        if flag("replace").is_some() && dest != *from {
                            if let Err(e) = std::fs::remove_file(from) {
                                eprintln!(
                                    "{}: wrote {} but can't delete it: {e}",
                                    from.display(),
                                    dest.display()
                                );
                                failed = true;
                                continue;
                            }
                        }
                        println!("{} → {}", from.display(), dest.display());
                        if let Some(ron) = uidoc::shadowed_by(&dest) {
                            eprintln!(
                                "note: {} is there too, and the game uses it; delete one (or use --replace)",
                                ron.display()
                            );
                        }
                    }
                    Err(e) => {
                        eprintln!("{e}");
                        failed = true;
                    }
                }
            }
            Ok(if failed {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            })
        }
        "schema" => {
            allow(&[])?;
            print!("{SCHEMA}");
            Ok(ExitCode::SUCCESS)
        }
        other => Err(format!(
            "unknown ui command {other:?} (use check, convert or schema)"
        )),
    }
}

fn check_command(paths: &[PathBuf], json: bool) -> ExitCode {
    let mut files = Vec::new();
    if paths.is_empty() {
        let cwd = std::env::current_dir().unwrap_or_default();
        let root = crate::pyenv::project_root(&cwd).unwrap_or(cwd);
        files = find_docs(&root.join("ui"));
        if files.is_empty() && !json {
            println!("no UI documents in {}", root.join("ui").display());
        }
    }
    for p in paths {
        if p.is_dir() {
            files.extend(find_docs(p));
        } else {
            files.push(p.clone());
        }
    }
    let checked: Vec<Checked> = files.iter().map(|f| check_file(f)).collect();
    let failed = checked.iter().any(Checked::failed);
    if json {
        let report = Json::obj([
            ("protocol", Json::str(CHECK_PROTOCOL)),
            ("ok", Json::Bool(!failed)),
            (
                "files",
                Json::Arr(
                    checked
                        .iter()
                        .map(|c| {
                            Json::obj([
                                ("file", Json::str(c.path.display().to_string())),
                                ("screen", Json::str(uidoc::screen_name(&c.path))),
                                (
                                    "format",
                                    Json::str(match DocFormat::of(&c.path) {
                                        Some(DocFormat::Json) => "json",
                                        _ => "ron",
                                    }),
                                ),
                                ("loads", Json::Bool(c.doc.is_some())),
                                (
                                    "problems",
                                    Json::Arr(
                                        c.problems
                                            .iter()
                                            .map(|p| {
                                                Json::obj([
                                                    (
                                                        "severity",
                                                        Json::str(if p.error {
                                                            "error"
                                                        } else {
                                                            "warning"
                                                        }),
                                                    ),
                                                    ("at", Json::str(p.at.clone())),
                                                    ("message", Json::str(p.message.clone())),
                                                ])
                                            })
                                            .collect(),
                                    ),
                                ),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]);
        println!("{}", report.dump());
    } else {
        for c in &checked {
            if c.problems.is_empty() {
                println!("ok  {}", c.path.display());
                continue;
            }
            let label = if c.failed() { "ERR" } else { "ok " };
            println!("{label} {}", c.path.display());
            for p in &c.problems {
                let kind = if p.error { "error" } else { "warning" };
                if p.at.is_empty() {
                    println!("    {kind}: {}", p.message);
                } else {
                    println!("    {kind}: {}: {}", p.at, p.message);
                }
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(v: &Json) -> Vec<String> {
        match v {
            Json::Obj(p) => p.iter().map(|(k, _)| k.clone()).collect(),
            _ => Vec::new(),
        }
    }

    /// A node with every field away from its default, so all are written.
    fn full_node() -> UiNode {
        let mut n = UiNode::bare(NodeKind::Image);
        n.name = "n".into();
        n.text = "t".into();
        n.anchor = "top".into();
        n.x = 1.0;
        n.y = 1.0;
        n.width = Some(1.0);
        n.height = Some(1.0);
        n.gap = 1.0;
        n.padding = 1.0;
        n.columns = 1;
        n.panel = true;
        n.title = "t".into();
        n.size = Some(1.0);
        n.color = Some([1.0; 4]);
        n.align = "right".into();
        n.font = "f".into();
        n.value = 1.0;
        n.min = 1.0;
        n.max = 2.0;
        n.step = 1.0;
        n.enabled = false;
        n.visible = false;
        n.fit = "tile".into();
        n.region = Some([1.0; 4]);
        n.slice = 1.0;
        n.children = vec![UiNode::bare(NodeKind::Label)];
        n.extensions.insert("x-t".into(), Json::Bool(true));
        n
    }

    #[test]
    fn the_field_lists_match_the_types() {
        let node = crate::json::to_json(&full_node()).unwrap();
        assert_eq!(keys(&node), NODE_FIELDS.map(String::from));
        let mut doc = UiDoc {
            hud: true,
            pause: true,
            show_animation: "a".into(),
            hide_animation: "a".into(),
            ..UiDoc::default()
        };
        doc.theme.text = Some([1.0; 4]);
        doc.animations.push(uidoc::UiAnimation {
            name: "a".into(),
            looping: true,
            length: 1.0,
            tracks: vec![uidoc::UiTrack {
                target: "n".into(),
                property: "x".into(),
                keys: vec![uidoc::UiKey {
                    time: 0.0,
                    value: uidoc::AnimValue::Number(1.0),
                    ease: "step".into(),
                }],
            }],
        });
        doc.extensions.insert("x-t".into(), Json::Null);
        let value = crate::json::to_json(&doc).unwrap();
        let mut expected: Vec<String> = DOC_FIELDS.map(String::from).to_vec();
        expected.retain(|k| k != "$schema");
        assert_eq!(keys(&value), expected);
        let anim = &value.get("animations").unwrap().as_arr().unwrap()[0];
        assert_eq!(keys(anim), ANIMATION_FIELDS.map(String::from));
        let track = &anim.get("tracks").unwrap().as_arr().unwrap()[0];
        assert_eq!(keys(track), TRACK_FIELDS.map(String::from));
        let key = &track.get("keys").unwrap().as_arr().unwrap()[0];
        assert_eq!(keys(key), KEY_FIELDS.map(String::from));
    }

    /// The schema's lists of properties and kinds are the types' own.
    #[test]
    fn the_schema_matches_the_types() {
        let schema = Json::parse(SCHEMA).expect("the schema is JSON");
        let defs = schema.get("$defs").expect("$defs");
        let props = |v: &Json| keys(v.get("properties").expect("properties"));
        assert_eq!(props(&schema), DOC_FIELDS.map(String::from));
        assert_eq!(
            props(defs.get("node").unwrap()),
            NODE_FIELDS.map(String::from)
        );
        assert_eq!(
            props(defs.get("animation").unwrap()),
            ANIMATION_FIELDS.map(String::from)
        );
        assert_eq!(
            props(defs.get("track").unwrap()),
            TRACK_FIELDS.map(String::from)
        );
        assert_eq!(
            props(defs.get("key").unwrap()),
            KEY_FIELDS.map(String::from)
        );
        let theme: Vec<String> = THEME_SLOTS
            .iter()
            .chain(&THEME_EXTRA_FIELDS)
            .map(|s| (*s).to_string())
            .collect();
        assert_eq!(props(defs.get("theme").unwrap()), theme);
        let kinds = defs
            .get("node")
            .and_then(|n| n.get("properties"))
            .and_then(|p| p.get("kind"))
            .and_then(|k| k.get("enum"))
            .and_then(Json::as_arr)
            .expect("node.kind.enum");
        let kinds: Vec<&str> = kinds.iter().filter_map(Json::as_str).collect();
        for kind in NodeKind::ALL {
            assert!(
                kinds.contains(&kind.label()),
                "{} in the schema",
                kind.label()
            );
            let lower = kind.label().to_ascii_lowercase();
            assert!(kinds.contains(&lower.as_str()), "{lower} in the schema");
        }
        let eases = defs
            .get("key")
            .and_then(|n| n.get("properties"))
            .and_then(|p| p.get("ease"))
            .and_then(|k| k.get("enum"))
            .and_then(Json::as_arr)
            .expect("key.ease.enum");
        assert_eq!(eases.len(), ANIM_EASES.len());
        assert_eq!(
            schema
                .get("properties")
                .and_then(|p| p.get("version"))
                .and_then(|v| v.get("maximum")),
            Some(&Json::Int(i64::from(FORMAT_VERSION)))
        );
    }

    #[test]
    fn every_example_document_checks_clean() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut docs = find_docs(&root.join("examples"));
        docs.extend(find_docs(&root.join("docs/ui-format")));
        assert!(docs.len() >= 4, "{docs:?}");
        for path in docs {
            let c = check_file(&path);
            assert!(
                c.problems.is_empty(),
                "{}: {:?}",
                path.display(),
                c.problems
            );
        }
    }

    #[test]
    fn check_says_what_the_game_would_ignore() {
        let text = r#"{
          "format": "automata-ui", "version": 1,
          "show_animation": "intro", "x-studio": {"zoom": 2},
          "nodes": [
            {"kind": "Label", "name": "score", "anchor": "upper_left", "colour": [1, 0, 0, 1]},
            {"kind": "Column", "children": [
              {"kind": "Button", "name": "score", "anchor": "top", "align": "middle"},
              {"kind": "Custom"},
              {"kind": "Image", "fit": "wobble", "color": [2, 0, 0, 1]}
            ]}
          ],
          "animations": [{"name": "pulse", "tracks": [
            {"target": "missing", "property": "spin", "keys": [{"time": 1, "value": 1}, {"time": 0.5, "value": [1, 1, 1, 1], "ease": "wobble"}]}
          ]}]
        }"#;
        let c = check_text(text, Path::new("/nowhere/hud.ui.json"));
        assert!(!c.failed(), "{:?}", c.problems);
        let found = |at: &str, words: &str| {
            assert!(
                c.problems
                    .iter()
                    .any(|p| p.at == at && p.message.contains(words)),
                "{at}: {words} in {:#?}",
                c.problems
            );
        };
        found("x-studio", "extensions");
        found("nodes[0].colour", "isn't part of");
        found("nodes[0].anchor", "isn't an anchor");
        found(
            "nodes[1].children[0].name",
            "nodes[0] is called \"score\" too",
        );
        found("nodes[1].children[0].anchor", "only top-level");
        found("nodes[1].children[0].align", "left, center or right");
        found("nodes[1].children[1]", "needs a name");
        found("nodes[1].children[2].fit", "isn't a fit");
        found("nodes[1].children[2].color", "0 to 1");
        found("nodes[1].children[2].text", "empty");
        found("animations[0].tracks[0].target", "no widget");
        found("animations[0].tracks[0].property", "isn't a property");
        found("animations[0].tracks[0].keys[1].time", "before");
        found("animations[0].tracks[0].keys[1].value", "numbers");
        found("animations[0].tracks[0].keys[1].ease", "isn't an ease");
        found("show_animation", "no animation");
        let c = check_text(
            r#"{"format": "automata-ui", "extensions": {"studio": 1}, "nodes": [{"kind": "Label", "extensions": {"x-ok": 1}}]}"#,
            Path::new("x.ui.json"),
        );
        assert_eq!(c.problems.len(), 1, "{:?}", c.problems);
        assert_eq!(c.problems[0].at, "extensions.studio");
    }

    #[test]
    fn check_finds_unknown_fields_in_ron_too() {
        let c = check_text(
            "(nodes: [(kind: Label, txt: \"hi\")], themes: ())",
            Path::new("/nowhere/a.ui.ron"),
        );
        let ats: Vec<&str> = c.problems.iter().map(|p| p.at.as_str()).collect();
        assert!(ats.contains(&"nodes[0].txt"), "{ats:?}");
        assert!(ats.contains(&"themes"), "{ats:?}");
        assert!(
            ats.contains(&"format"),
            "old files are told to say their format: {ats:?}"
        );
    }

    #[test]
    fn broken_documents_are_errors() {
        let c = check_text(r#"{"nodes": [{"kind": "Blob"}]}"#, Path::new("x.ui.json"));
        assert!(c.failed());
        assert!(
            c.problems[0].message.contains("nodes[0].kind"),
            "{:?}",
            c.problems
        );
        let c = check_text("{\"design_size\": [0, 720]}", Path::new("x.ui.json"));
        assert!(c.failed(), "{:?}", c.problems);
    }

    #[test]
    fn convert_round_trips_files() {
        let dir = std::env::temp_dir().join(format!("oberon-uiformat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ron = dir.join("ui").join("hud.ui.ron");
        let mut doc = UiDoc::template_hud();
        doc.extensions
            .insert("x-tool".into(), Json::parse(r#"{"a": [1, 2]}"#).unwrap());
        doc.save(&ron).unwrap();
        let json = convert(&ron, None, None).unwrap();
        assert_eq!(json, dir.join("ui").join("hud.ui.json"));
        assert_eq!(UiDoc::load(&json).unwrap(), doc);
        assert_eq!(uidoc::shadowed_by(&json), Some(ron.clone()));
        let other = dir.join("copy.ui.ron");
        assert_eq!(convert(&json, None, Some(&other)).unwrap(), other);
        assert_eq!(
            std::fs::read_to_string(&other)
                .unwrap()
                .replace("copy", "hud"),
            std::fs::read_to_string(&ron).unwrap()
        );
        assert!(convert(&json, Some(DocFormat::Json), Some(&other))
            .unwrap_err()
            .contains("ends in .ui.ron"));
        assert!(convert(Path::new("a.ron"), None, None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
