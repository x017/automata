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
    self, DocFormat, NodeKind, ThemeColors, UiDoc, UiNode, ANIM_EASES, ANIM_PROPERTIES, FORMAT,
    FORMAT_VERSION, THEME_SLOTS,
};

/// The JSON Schema of `.ui.json` files (version 2, which takes version 1
/// files too).
pub const SCHEMA: &str = include_str!("../../../docs/ui-format/automata-ui-2.schema.json");
/// The JSON Schema of version 1 `.ui.json` files.
pub const SCHEMA_V1: &str = include_str!("../../../docs/ui-format/automata-ui-1.schema.json");

/// What `oberon ui check --json` prints says its shape with this.
pub const CHECK_PROTOCOL: &str = "oberon-ui-check/1";

/// A document's fields, as files spell them.
pub const DOC_FIELDS: [&str; 16] = [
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
    "components",
    "placement",
    "extensions",
    "$schema",
];

/// A node's fields.
pub const NODE_FIELDS: [&str; 33] = [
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
    "style",
    "points",
    "component",
    "overrides",
    "bind",
    "children",
    "extensions",
];

/// A style's fields (version 2).
pub const STYLE_FIELDS: [&str; 9] = [
    "fill",
    "gradient",
    "border",
    "border_color",
    "radius",
    "radii",
    "shadow",
    "opacity",
    "blur",
];
/// A gradient's fields.
pub const GRADIENT_FIELDS: [&str; 3] = ["kind", "angle", "stops"];
/// A gradient stop's fields.
pub const STOP_FIELDS: [&str; 2] = ["position", "color"];
/// A shadow's fields.
pub const SHADOW_FIELDS: [&str; 5] = ["x", "y", "blur", "spread", "color"];
/// An override's fields.
pub const OVERRIDE_FIELDS: [&str; 6] = ["text", "color", "value", "visible", "enabled", "style"];
/// A component's fields.
pub const COMPONENT_FIELDS: [&str; 2] = ["name", "node"];
/// A placement's fields.
pub const PLACEMENT_FIELDS: [&str; 10] = [
    "mode",
    "entity",
    "attribute",
    "offset",
    "rotation",
    "width",
    "billboard",
    "reach",
    "scale",
    "pivot",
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
    fn style(st: Option<&Json>, at: &str, out: &mut Vec<Problem>) {
        let Some(st) = st.filter(|s| !matches!(s, Json::Null)) else {
            return;
        };
        unknown_in(st, &STYLE_FIELDS, at, out);
        if let Some(g) = st.get("gradient").filter(|g| !matches!(g, Json::Null)) {
            let at = join(at, "gradient");
            unknown_in(g, &GRADIENT_FIELDS, &at, out);
            for (i, stop) in g
                .get("stops")
                .and_then(Json::as_arr)
                .unwrap_or(&[])
                .iter()
                .enumerate()
            {
                unknown_in(stop, &STOP_FIELDS, &format!("{at}.stops[{i}]"), out);
            }
        }
        if let Some(sh) = st.get("shadow").filter(|g| !matches!(g, Json::Null)) {
            unknown_in(sh, &SHADOW_FIELDS, &join(at, "shadow"), out);
        }
    }
    fn node(node: &Json, here: &str, out: &mut Vec<Problem>) {
        unknown_in(node, &NODE_FIELDS, here, out);
        style(node.get("style"), &join(here, "style"), out);
        if let Some(Json::Obj(ovs)) = node.get("overrides") {
            for (name, ov) in ovs {
                let at = format!("{here}.overrides.{name}");
                unknown_in(ov, &OVERRIDE_FIELDS, &at, out);
                style(ov.get("style"), &join(&at, "style"), out);
            }
        }
        nodes(node.get("children"), &format!("{here}.children"), out);
    }
    fn nodes(list: Option<&Json>, at: &str, out: &mut Vec<Problem>) {
        for (i, n) in list
            .and_then(Json::as_arr)
            .unwrap_or(&[])
            .iter()
            .enumerate()
        {
            node(n, &format!("{at}[{i}]"), out);
        }
    }
    let mut out = Vec::new();
    unknown_in(value, &DOC_FIELDS, "", &mut out);
    for (i, c) in value
        .get("components")
        .and_then(Json::as_arr)
        .unwrap_or(&[])
        .iter()
        .enumerate()
    {
        let at = format!("components[{i}]");
        unknown_in(c, &COMPONENT_FIELDS, &at, &mut out);
        if let Some(n) = c.get("node") {
            node(n, &join(&at, "node"), &mut out);
        }
    }
    if let Some(p) = value.get("placement").filter(|p| !matches!(p, Json::Null)) {
        unknown_in(p, &PLACEMENT_FIELDS, "placement", &mut out);
    }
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
    let resolved = theme.resolve();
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
    check_contrast(doc, &resolved, &mut out);
    check_extensions(&doc.extensions, "", &mut out);
    if doc.version < doc.written_version() {
        out.push(Problem::warn(
            "version",
            format!(
                "it uses {FORMAT} version 2 (styles, shapes, frames, components, placement or \
                 scene tracks), so say \"version\": 2 (Oberon does when it saves)"
            ),
        ));
    }
    let ctx = NodeCheck {
        root,
        components: &doc.components,
        placed: doc.placement.as_ref().is_some_and(|p| p.mode != "screen"),
    };
    let mut names: Vec<(String, String)> = Vec::new();
    for (i, node) in doc.nodes.iter().enumerate() {
        check_node(
            &ctx,
            node,
            &format!("nodes[{i}]"),
            true,
            &mut names,
            &mut out,
        );
    }
    let mut comp_names: Vec<&str> = Vec::new();
    for (i, c) in doc.components.iter().enumerate() {
        let at = format!("components[{i}]");
        if c.name.is_empty() {
            out.push(Problem::warn(
                join(&at, "name"),
                "has no name, so no instance can copy it",
            ));
        } else if comp_names.contains(&c.name.as_str()) {
            out.push(Problem::warn(
                join(&at, "name"),
                format!(
                    "another component is called {:?}: instances copy the first",
                    c.name
                ),
            ));
        }
        comp_names.push(&c.name);
        if instances_itself(&c.name, &c.node, &doc.components, 0) {
            out.push(Problem::warn(
                join(&at, "node"),
                "it has an instance of itself inside: it's drawn only a few levels deep",
            ));
        }
        // Names inside a component are the instance's (`<instance>.<name>`).
        let mut inner = Vec::new();
        check_node(
            &ctx,
            &c.node,
            &join(&at, "node"),
            true,
            &mut inner,
            &mut out,
        );
    }
    if let Some(p) = &doc.placement {
        check_placement(p, &mut out);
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
            if uidoc::is_scene_target(&track.target) {
                match uidoc::scene_track(&track.target, &track.property) {
                    None => out.push(Problem::warn(
                        join(&at, "property"),
                        format!(
                            "{:?} {:?} isn't a scene track (use @camera shot or fov, @sound play, \
                             @event emit, @entity/NAME animation or visible)",
                            track.target, track.property
                        ),
                    )),
                    Some(text) => {
                        for (k, key) in track.keys.iter().enumerate() {
                            let ok = matches!(
                                (&key.value, text),
                                (uidoc::AnimValue::Text(_), true)
                                    | (uidoc::AnimValue::Number(_), false)
                            );
                            if !ok {
                                let want = if text { "names (text)" } else { "numbers" };
                                out.push(Problem::warn(
                                    format!("{at}.keys[{k}].value"),
                                    format!("a {} track's keys are {want}", track.property),
                                ));
                            }
                        }
                    }
                }
                continue;
            }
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
                    (uidoc::AnimValue::Text(_), _) => out.push(Problem::warn(
                        join(&at, "value"),
                        "only scene tracks (@camera, @sound, @event, @entity/…) take names",
                    )),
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

/// [`luminance`] as WCAG defines it: sRGB channels linearised, then weighted.
fn linear(channel: f32) -> f32 {
    let v = channel.clamp(0.0, 1.0);
    if v <= 0.039_28 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// A colour's relative luminance: 0 (black) to 1 (white). Alpha is ignored
/// (composite first, with [`over`]).
#[must_use]
pub fn luminance(c: [f32; 4]) -> f32 {
    0.2126 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.0722 * linear(c[2])
}

/// `fg` drawn over an opaque `bg`, as the player sees it.
#[must_use]
fn over(fg: [f32; 4], bg: [f32; 4]) -> [f32; 4] {
    let a = fg[3].clamp(0.0, 1.0);
    [
        fg[0] * a + bg[0] * (1.0 - a),
        fg[1] * a + bg[1] * (1.0 - a),
        fg[2] * a + bg[2] * (1.0 - a),
        1.0,
    ]
}

/// WCAG's contrast ratio between two opaque colours: 1 (the same) to 21
/// (black on white).
#[must_use]
pub fn contrast(a: [f32; 4], b: [f32; 4]) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// The contrast WCAG asks of text `size` units tall: 3:1 for large text (24
/// units and up), else 4.5:1.
#[must_use]
pub fn contrast_floor(size: f32) -> f32 {
    if size >= 24.0 {
        3.0
    } else {
        4.5
    }
}

/// The contrast two colours have when one is drawn over the other, taking a
/// see-through background's worst case: over black and over white, whichever
/// reads worse. So a translucent panel is judged as it could look.
fn pair_contrast(fg: [f32; 4], bg: [f32; 4]) -> f32 {
    let dark = over(bg, [0.0, 0.0, 0.0, 1.0]);
    let light = over(bg, [1.0, 1.0, 1.0, 1.0]);
    contrast(over(fg, dark), dark).min(contrast(over(fg, light), light))
}

fn check_pair(
    fg_at: &str,
    fg: [f32; 4],
    bg_at: &str,
    bg: [f32; 4],
    size: f32,
    out: &mut Vec<Problem>,
) {
    let ratio = pair_contrast(fg, bg);
    let need = contrast_floor(size);
    if ratio >= need - 0.05 {
        return; // rounding: 4.49:1 is 4.5:1
    }
    out.push(Problem::warn(
        fg_at,
        format!(
            "{fg_at} on {bg_at} is {ratio:.1}:1; WCAG asks {need:.1}:1 for {}. A darker \
             panel, lighter text, or a text size of 24 and up fixes it",
            if need < 4.0 {
                "text this large"
            } else {
                "text this size"
            }
        ),
    ));
}

/// Checks the colours drawn one on another: the theme's text on its panels,
/// buttons and accent, and a label's own colour on the panel behind it. Text
/// over the game world can't be checked — the scene decides — so a label
/// outside any panel is left alone.
fn check_contrast(doc: &UiDoc, theme: &ThemeColors, out: &mut Vec<Problem>) {
    let size = theme.text_size;
    for (fg_at, fg, bg_at, bg) in [
        ("theme.text", theme.text, "theme.panel", theme.panel),
        ("theme.text", theme.text, "theme.button", theme.button),
        ("theme.text_dim", theme.text_dim, "theme.panel", theme.panel),
        (
            "theme.on_accent",
            theme.on_accent,
            "theme.accent",
            theme.accent,
        ),
    ] {
        check_pair(fg_at, fg, bg_at, bg, size, out);
    }
    for (i, node) in doc.nodes.iter().enumerate() {
        check_node_contrast(node, theme, None, &format!("nodes[{i}]"), out);
    }
}

fn check_node_contrast(
    node: &UiNode,
    theme: &ThemeColors,
    behind: Option<[f32; 4]>,
    at: &str,
    out: &mut Vec<Problem>,
) {
    let text = node.kind == NodeKind::Label && !node.text.is_empty();
    if let Some(bg) = behind.filter(|_| text) {
        let fg = node.color.unwrap_or(theme.text);
        let size = node.size.unwrap_or(theme.text_size);
        check_pair(&join(at, "color"), fg, "the panel behind it", bg, size, out);
    }
    // A panel's fill is what its children are drawn on.
    let fill = node
        .panel
        .then(|| node.color.unwrap_or(theme.panel))
        .or(behind);
    for (i, child) in node.children.iter().enumerate() {
        check_node_contrast(child, theme, fill, &format!("{at}.children[{i}]"), out);
    }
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

/// What checking a node needs besides the node.
struct NodeCheck<'a> {
    root: Option<&'a Path>,
    components: &'a [uidoc::UiComponent],
    /// The document is shown in the world or over entities.
    placed: bool,
}

/// Whether component `name`'s tree holds an instance of it, however deep.
fn instances_itself(
    name: &str,
    node: &UiNode,
    components: &[uidoc::UiComponent],
    depth: u32,
) -> bool {
    if depth > uidoc::MAX_INSTANCE_DEPTH {
        return true;
    }
    let mut found = false;
    node.walk(&mut |n| {
        if n.kind == NodeKind::Instance && !found {
            if n.component == name {
                found = true;
            } else if let Some(c) = components.iter().find(|c| c.name == n.component) {
                found = instances_itself(name, &c.node, components, depth + 1);
            }
        }
    });
    found
}

fn check_style(st: &uidoc::UiStyle, at: &str, out: &mut Vec<Problem>) {
    let at = join(at, "style");
    for (field, c) in [("fill", st.fill), ("border_color", st.border_color)] {
        if let Some(c) = c {
            check_colour(&c, &join(&at, field), out);
        }
    }
    if let Some(g) = &st.gradient {
        if !matches!(g.kind.as_str(), "" | "linear" | "radial") {
            out.push(Problem::warn(
                join(&at, "gradient.kind"),
                format!("{:?}: use linear or radial", g.kind),
            ));
        }
        if g.stops.len() < 2 {
            out.push(Problem::warn(
                join(&at, "gradient.stops"),
                "a gradient needs two stops or more",
            ));
        }
        for (i, stop) in g.stops.iter().enumerate() {
            check_colour(&stop.color, &format!("{at}.gradient.stops[{i}].color"), out);
            if !(0.0..=1.0).contains(&stop.position) {
                out.push(Problem::warn(
                    format!("{at}.gradient.stops[{i}].position"),
                    "positions go from 0 to 1",
                ));
            }
        }
    }
    if let Some(sh) = &st.shadow {
        check_colour(&sh.color, &join(&at, "shadow.color"), out);
        if sh.blur < 0.0 {
            out.push(Problem::warn(join(&at, "shadow.blur"), "is below 0"));
        }
    }
    for (field, v) in [
        ("border", st.border),
        ("radius", st.radius),
        ("blur", st.blur),
    ] {
        if v < 0.0 {
            out.push(Problem::warn(join(&at, field), format!("{v} is below 0")));
        }
    }
    if !(0.0..=1.0).contains(&st.opacity) {
        out.push(Problem::warn(join(&at, "opacity"), "goes from 0 to 1"));
    }
}

fn check_placement(p: &uidoc::UiPlacement, out: &mut Vec<Problem>) {
    if !uidoc::PLACEMENT_MODES.contains(&p.mode.as_str()) {
        out.push(Problem::warn(
            "placement.mode",
            format!(
                "{:?} isn't a placement (use one of: {}); it's shown on the screen",
                p.mode,
                uidoc::PLACEMENT_MODES.join(", ")
            ),
        ));
    }
    if p.mode == "world" && p.width <= 0.0 {
        out.push(Problem::warn(
            "placement.width",
            "a panel in the world needs a width in metres (2 is a sign; 0.6 a tablet)",
        ));
    }
    if p.mode == "follow" && p.entity.is_empty() && p.attribute.is_empty() {
        out.push(Problem::warn(
            "placement.entity",
            "say which entities it follows: a name (\"Enemy*\") or an attribute",
        ));
    }
    if p.scale <= 0.0 {
        out.push(Problem::warn("placement.scale", "must be above 0"));
    }
}

fn check_node(
    ctx: &NodeCheck<'_>,
    node: &UiNode,
    at: &str,
    top: bool,
    names: &mut Vec<(String, String)>,
    out: &mut Vec<Problem>,
) {
    let root = ctx.root;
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
    if let Some(st) = &node.style {
        check_style(st, at, out);
    }
    match node.kind {
        NodeKind::Path if node.points.len() < 3 => out.push(Problem::warn(
            join(at, "points"),
            "a path needs three points or more: it isn't drawn",
        )),
        NodeKind::Line if node.points.len() == 1 => out.push(Problem::warn(
            join(at, "points"),
            "a line needs two points (or none: across its box)",
        )),
        NodeKind::Instance => {
            if node.component.is_empty() {
                out.push(Problem::warn(
                    join(at, "component"),
                    "an instance names the component it copies",
                ));
            } else if let Some(c) = ctx.components.iter().find(|c| c.name == node.component) {
                let mut inside = Vec::new();
                c.node.walk(&mut |n| {
                    if !n.name.is_empty() {
                        inside.push(n.name.clone());
                    }
                });
                for target in node.overrides.keys() {
                    if !target.is_empty() && !inside.contains(target) {
                        out.push(Problem::warn(
                            format!("{at}.overrides.{target}"),
                            format!("{:?} has no node called {target:?}", node.component),
                        ));
                    }
                }
                if !node.name.is_empty() {
                    for n in inside.iter().filter(|n| **n != c.node.name) {
                        names.push((format!("{}.{n}", node.name), at.to_string()));
                    }
                }
            } else {
                out.push(Problem::warn(
                    join(at, "component"),
                    format!(
                        "there's no component called {:?}: nothing is drawn",
                        node.component
                    ),
                ));
            }
            for (target, ov) in &node.overrides {
                if let Some(st) = &ov.style {
                    check_style(st, &format!("{at}.overrides.{target}"), out);
                }
            }
        }
        _ => {}
    }
    if !node.bind.is_empty() && !ctx.placed {
        out.push(Problem::warn(
            join(at, "bind"),
            "bind fills widgets from an entity: it works in documents placed in the world or \
             following entities",
        ));
    }
    if !node.anchor.is_empty() {
        if !top {
            out.push(Problem::warn(
                join(at, "anchor"),
                "only top-level nodes and a frame's children are anchored; its layout places \
                 this one",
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
                "a {} has no children (only Column, Row, Stack and Frame do): they aren't drawn",
                node.kind.label()
            ),
        ));
    }
    check_extensions(&node.extensions, at, out);
    let free = node.kind == NodeKind::Frame;
    for (i, child) in node.children.iter().enumerate() {
        check_node(ctx, child, &format!("{at}.children[{i}]"), free, names, out);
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
       oberon ui schema [--v1]

UI documents (ui/NAME.ui.ron or ui/NAME.ui.json) are one format in two
spellings, so any tool can write screens the game draws. See the wiki page
\"The UI format\".

check     loads each document like the game does and says what's wrong:
          errors (it doesn't load) and warnings (fields nobody reads, names
          used twice, animation tracks with no widget, missing images…,
          and text whose colour doesn't read on what's behind it: WCAG
          asks 4.5:1, or 3:1 for text 24 units and up).
          PATH is files or folders (default: the project's ui/ folder).
          Exits 1 when a document has errors. --json prints one JSON object
          (\"protocol\": \"oberon-ui-check/1\") with every file and problem.
convert   writes FILE in the other spelling beside it (hud.ui.ron →
          hud.ui.json), nothing lost: other tools' extensions come too.
          --to picks the spelling, --out the file (one FILE; - for stdout),
          --replace deletes FILE afterwards (otherwise the .ui.ron wins
          while both are there).
schema    prints the JSON Schema of .ui.json files (version 2, which
          takes version 1 files too; --v1: version 1's).

Oberon writes version 1 while a document uses nothing of version 2
(styles, shapes, frames, components, placement, scene tracks), so older
engines keep reading it.";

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
            "--json" | "--replace" | "--v1" => flags.push((a[2..].to_string(), String::new())),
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
            allow(&["v1"])?;
            if flag("v1").is_some() {
                print!("{SCHEMA_V1}");
            } else {
                print!("{SCHEMA}");
            }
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
        n.style = Some(full_style());
        n.points = vec![(1.0, 2.0)];
        n.component = "c".into();
        n.overrides.insert("t".into(), full_override());
        n.bind = "health".into();
        n.children = vec![UiNode::bare(NodeKind::Label)];
        n.extensions.insert("x-t".into(), Json::Bool(true));
        n
    }

    fn full_style() -> uidoc::UiStyle {
        uidoc::UiStyle {
            fill: Some([1.0; 4]),
            gradient: Some(uidoc::UiGradient {
                kind: "radial".into(),
                angle: 90.0,
                stops: vec![uidoc::UiStop {
                    position: 0.5,
                    color: [1.0; 4],
                }],
            }),
            border: 1.0,
            border_color: Some([1.0; 4]),
            radius: 1.0,
            radii: Some([1.0; 4]),
            shadow: Some(uidoc::UiShadow {
                x: 1.0,
                y: 1.0,
                blur: 1.0,
                spread: 1.0,
                color: [1.0; 4],
            }),
            opacity: 0.5,
            blur: 1.0,
        }
    }

    fn full_override() -> uidoc::UiOverride {
        uidoc::UiOverride {
            text: Some("t".into()),
            color: Some([1.0; 4]),
            value: Some(1.0),
            visible: Some(false),
            enabled: Some(false),
            style: Some(uidoc::UiStyle::default()),
        }
    }

    fn full_placement() -> uidoc::UiPlacement {
        uidoc::UiPlacement {
            mode: "world".into(),
            entity: "e".into(),
            attribute: "a".into(),
            offset: [1.0; 3],
            rotation: [1.0; 3],
            width: 1.0,
            billboard: true,
            reach: 1.0,
            scale: 2.0,
            pivot: (0.0, 0.0),
        }
    }

    #[test]
    fn the_field_lists_match_the_types() {
        let node = crate::json::to_json(&full_node()).unwrap();
        assert_eq!(keys(&node), NODE_FIELDS.map(String::from));
        let style = crate::json::to_json(&full_style()).unwrap();
        assert_eq!(keys(&style), STYLE_FIELDS.map(String::from));
        assert_eq!(
            keys(style.get("gradient").unwrap()),
            GRADIENT_FIELDS.map(String::from)
        );
        let stop = &style
            .get("gradient")
            .unwrap()
            .get("stops")
            .unwrap()
            .as_arr()
            .unwrap()[0];
        assert_eq!(keys(stop), STOP_FIELDS.map(String::from));
        assert_eq!(
            keys(style.get("shadow").unwrap()),
            SHADOW_FIELDS.map(String::from)
        );
        let ov = crate::json::to_json(&full_override()).unwrap();
        assert_eq!(keys(&ov), OVERRIDE_FIELDS.map(String::from));
        let pl = crate::json::to_json(&full_placement()).unwrap();
        assert_eq!(keys(&pl), PLACEMENT_FIELDS.map(String::from));
        let mut doc = UiDoc {
            hud: true,
            pause: true,
            show_animation: "a".into(),
            hide_animation: "a".into(),
            components: vec![uidoc::UiComponent {
                name: "c".into(),
                node: UiNode::bare(NodeKind::Label),
            }],
            placement: Some(full_placement()),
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
        let comp = &value.get("components").unwrap().as_arr().unwrap()[0];
        assert_eq!(keys(comp), COMPONENT_FIELDS.map(String::from));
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
        for (def, fields) in [
            ("style", &STYLE_FIELDS[..]),
            ("gradient", &GRADIENT_FIELDS[..]),
            ("stop", &STOP_FIELDS[..]),
            ("shadow", &SHADOW_FIELDS[..]),
            ("override", &OVERRIDE_FIELDS[..]),
            ("component", &COMPONENT_FIELDS[..]),
            ("placement", &PLACEMENT_FIELDS[..]),
        ] {
            let want: Vec<String> = fields.iter().map(|s| (*s).to_string()).collect();
            assert_eq!(props(defs.get(def).unwrap()), want, "{def}");
        }
        // Scene track properties are in the track's enum.
        let track_props = defs
            .get("track")
            .and_then(|n| n.get("properties"))
            .and_then(|p| p.get("property"))
            .and_then(|k| k.get("enum"))
            .and_then(Json::as_arr)
            .expect("track.property.enum");
        for (_, p, _) in uidoc::SCENE_TRACKS {
            assert!(track_props.contains(&Json::str(p)), "{p}");
        }
        // Version 1's schema still describes version 1.
        let v1 = Json::parse(SCHEMA_V1).expect("the v1 schema is JSON");
        assert_eq!(
            v1.get("properties")
                .and_then(|p| p.get("version"))
                .and_then(|v| v.get("maximum")),
            Some(&Json::Int(1))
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
    fn contrast_says_when_text_will_not_read() {
        // White on white: 1:1, whatever the size.
        let white = r#"{
          "format": "automata-ui", "version": 1,
          "theme": {"text": [1, 1, 1, 1], "panel": [1, 1, 1, 1]},
          "nodes": []
        }"#;
        let c = check_text(white, Path::new("/nowhere/a.ui.json"));
        let about: Vec<&str> = c
            .problems
            .iter()
            .filter(|p| p.message.contains("WCAG"))
            .map(|p| p.message.as_str())
            .collect();
        // The text, and the dim text, on a white panel: 1:1 and 2.9:1.
        assert_eq!(about.len(), 2, "{:#?}", c.problems);
        assert!(
            about[0].contains("theme.text on theme.panel is 1.0:1"),
            "{about:?}"
        );
        assert!(about[0].contains("4.5:1"), "{about:?}");
        assert!(about[1].contains("theme.text_dim"), "{about:?}");
        // The same at 24 units and up asks 3:1 — and it's still 1:1.
        let big = white.replace("\"nodes\": []", "\"text_size\": 30, \"nodes\": []");
        let c = check_text(&big, Path::new("/nowhere/b.ui.json"));
        assert!(
            c.problems.iter().any(|p| p.message.contains("3.0:1")),
            "{:#?}",
            c.problems
        );
        // A label's own colour on the panel behind it, and the numbers.
        let dim = r#"{
          "format": "automata-ui", "version": 1,
          "nodes": [
            {"kind": "Column", "panel": true, "children": [
              {"kind": "Label", "text": "Score", "color": [0.25, 0.26, 0.28, 1]}
            ]}
          ]
        }"#;
        let c = check_text(dim, Path::new("/nowhere/c.ui.json"));
        let label = c
            .problems
            .iter()
            .find(|p| p.at == "nodes[0].children[0].color")
            .unwrap_or_else(|| panic!("{:#?}", c.problems));
        assert!(label.message.contains("the panel behind it"), "{label:?}");
        // A label outside any panel is over the game: nothing to measure.
        let floating = dim.replace("\"panel\": true, ", "");
        let c = check_text(&floating, Path::new("/nowhere/d.ui.json"));
        assert!(
            c.problems.iter().all(|p| !p.message.contains("WCAG")),
            "{:#?}",
            c.problems
        );
        // Defaults read: the theme's own colours pass.
        let plain = r#"{"format": "automata-ui", "version": 1, "nodes": []}"#;
        let c = check_text(plain, Path::new("/nowhere/e.ui.json"));
        assert!(c.problems.is_empty(), "{:#?}", c.problems);
        // The maths: black on white is 21:1, a colour on itself is 1:1.
        assert!((contrast([0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]) - 21.0).abs() < 0.01);
        assert!((luminance([1.0, 1.0, 1.0, 1.0]) - 1.0).abs() < 0.001);
        assert_eq!(luminance([0.0, 0.0, 0.0, 1.0]), 0.0);
        assert_eq!(contrast_floor(20.0), 4.5);
        assert_eq!(contrast_floor(30.0), 3.0);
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

    #[test]
    fn version_two_documents_check_their_new_parts() {
        let json = r#"{
          "format": "automata-ui", "version": 1,
          "placement": {"mode": "follow"},
          "components": [
            {"name": "Card", "node": {"kind": "Frame", "width": 200, "height": 80,
              "style": {"fill": [0.1, 0.1, 0.1, 1], "radius": 12, "opacity": 3,
                        "gradient": {"stops": [{"position": 0, "color": [1, 0, 0, 1]}]}},
              "children": [{"kind": "Label", "name": "title", "text": "Card", "anchor": "top"}]}},
            {"name": "Loop", "node": {"kind": "Instance", "component": "Loop"}}
          ],
          "nodes": [
            {"kind": "Instance", "name": "a", "component": "Card",
             "overrides": {"title": {"text": "Hi"}, "nope": {"text": "x"}}},
            {"kind": "Instance", "component": "Missing"},
            {"kind": "Path", "points": [[0, 0], [1, 1]]},
            {"kind": "Label", "bind": "name"}
          ],
          "animations": [{"name": "intro", "tracks": [
            {"target": "@camera", "property": "shot", "keys": [{"time": 0, "value": "Cam2"}]},
            {"target": "@camera", "property": "zoom", "keys": []},
            {"target": "@sound", "property": "play", "keys": [{"time": 0, "value": 1}]},
            {"target": "a.title", "property": "opacity", "keys": [{"time": 0, "value": 1}]}
          ]}]
        }"#;
        let c = check_text(json, Path::new("t.ui.json"));
        let at: Vec<&str> = c.problems.iter().map(|p| p.at.as_str()).collect();
        for want in [
            "version",
            "placement.entity",
            "components[0].node.style.opacity",
            "components[0].node.style.gradient.stops",
            "components[1].node",
            "nodes[0].overrides.nope",
            "nodes[1].component",
            "nodes[2].points",
            "animations[0].tracks[1].property",
            "animations[0].tracks[2].keys[0].value",
        ] {
            assert!(at.contains(&want), "{want} in {at:?}");
        }
        // The anchor inside a frame is fine; so is the instance's widget
        // in a track, and the bind (it follows entities).
        assert!(
            !at.iter().any(|a| a.contains("children[0].anchor")),
            "{at:?}"
        );
        assert!(!at.contains(&"animations[0].tracks[3].target"), "{at:?}");
        assert!(!at.contains(&"nodes[3].bind"), "{at:?}");
        assert!(!c.failed(), "{:?}", c.problems);
    }

    #[test]
    fn version_two_fields_are_known_fields() {
        let json = r#"{"format": "automata-ui", "version": 2,
          "nodes": [{"kind": "Rect", "style": {"fill": [1, 1, 1, 1], "glow": 2},
                     "overrides": {"x": {"txt": "a"}}}],
          "placement": {"mode": "world", "width": 2, "size": 3}}"#;
        let c = check_text(json, Path::new("t.ui.json"));
        let at: Vec<&str> = c.problems.iter().map(|p| p.at.as_str()).collect();
        assert!(at.contains(&"nodes[0].style.glow"), "{at:?}");
        assert!(at.contains(&"nodes[0].overrides.x.txt"), "{at:?}");
        assert!(at.contains(&"placement.size"), "{at:?}");
        assert!(!at.iter().any(|a| a.ends_with("style.fill")), "{at:?}");
    }
}
