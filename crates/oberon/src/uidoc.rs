//! UI documents: `ui/<name>.ui.ron` and `ui/<name>.ui.json` screens composed
//! in Oberon's UI editor, or in any tool that writes the format.
//!
//! **The format is universal** ([`FORMAT`], version [`FORMAT_VERSION`],
//! specified in `docs/wiki/oberon/ui-format.md` with a JSON Schema in
//! `docs/ui-format/`). One model has two spellings: RON, which Oberon has
//! always written, and JSON, which every language reads. They convert into
//! each other without loss ([`DocFormat`]). Other editors keep their own
//! data in `extensions` (on the document and on every node), which Oberon
//! carries through every edit and save.
//!
//! The shared script API (`script_api.py`) reads these files and draws them
//! with `ctx.ui` in Play, under `run_scene` and in exported games; scripts
//! reach their widgets by name through `ctx.ui.screen("<name>")`. This
//! module is the editor's side: the data, reading and writing it, and a
//! copy of the script API's layout rules ([`layout`]) so the canvas shows
//! widgets exactly where the game will. A test keeps both copies in step
//! (`tests/fixtures/ui_layout.json`).

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::json::Json;

/// What a UI document's `format` field says.
pub const FORMAT: &str = "automata-ui";
/// The newest version of the format this build reads and writes.
pub const FORMAT_VERSION: u32 = 1;
/// Where `.ui.json` files point their `$schema` (editors that know JSON
/// Schema validate and complete them from it).
pub const SCHEMA_URL: &str =
    "https://raw.githubusercontent.com/x017/automata/main/docs/ui-format/automata-ui-1.schema.json";

/// Other tools' data: keyed by the tool (`"x-mytool"`), anything inside.
/// The engine ignores it; Oberon keeps it.
pub type Extensions = BTreeMap<String, Json>;

/// How a document is spelled on disk. Both hold the same model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocFormat {
    /// `.ui.ron`: Rusty Object Notation, with a comment header.
    Ron,
    /// `.ui.json`: plain JSON with a `$schema` link.
    Json,
}

impl DocFormat {
    /// The format a document's file name says (`None`: not a UI document).
    #[must_use]
    pub fn of(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?.to_ascii_lowercase();
        if name.ends_with(".ui.ron") {
            Some(Self::Ron)
        } else if name.ends_with(".ui.json") {
            Some(Self::Json)
        } else {
            None
        }
    }

    /// The file name ending (`.ui.ron` / `.ui.json`).
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Ron => ".ui.ron",
            Self::Json => ".ui.json",
        }
    }
}

/// What a node is. Files spell it `Column`; tools may write `column`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum NodeKind {
    /// Children top to bottom.
    #[default]
    #[serde(alias = "column")]
    Column,
    /// Children left to right.
    #[serde(alias = "row")]
    Row,
    /// Children on top of each other.
    #[serde(alias = "stack")]
    Stack,
    /// Text.
    #[serde(alias = "label")]
    Label,
    /// A button.
    #[serde(alias = "button")]
    Button,
    /// A checkbox with its text.
    #[serde(alias = "toggle")]
    Toggle,
    /// A horizontal slider.
    #[serde(alias = "slider")]
    Slider,
    /// A progress bar.
    #[serde(alias = "progress")]
    Progress,
    /// An image from the project.
    #[serde(alias = "image")]
    Image,
    /// Empty room in a layout.
    #[serde(alias = "space")]
    Space,
    /// A widget the game draws itself: `screen.on_draw(name, fn)` gets a
    /// canvas to draw on, and it clicks like a button.
    #[serde(alias = "custom")]
    Custom,
}

impl NodeKind {
    /// Every kind, in the editor's Add order.
    pub const ALL: [Self; 11] = [
        Self::Column,
        Self::Row,
        Self::Stack,
        Self::Label,
        Self::Button,
        Self::Toggle,
        Self::Slider,
        Self::Progress,
        Self::Image,
        Self::Space,
        Self::Custom,
    ];

    /// The kind's display name.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Column => "Column",
            Self::Row => "Row",
            Self::Stack => "Stack",
            Self::Label => "Label",
            Self::Button => "Button",
            Self::Toggle => "Toggle",
            Self::Slider => "Slider",
            Self::Progress => "Progress",
            Self::Image => "Image",
            Self::Space => "Space",
            Self::Custom => "Custom",
        }
    }

    /// Whether it holds other nodes.
    #[must_use]
    pub fn is_layout(self) -> bool {
        matches!(self, Self::Column | Self::Row | Self::Stack)
    }

    /// Whether `screen.set(name, value)` gives it a value.
    #[must_use]
    pub fn has_value(self) -> bool {
        !matches!(self, Self::Column | Self::Row | Self::Stack | Self::Space)
    }
}

// serde's `skip_serializing_if` passes a reference.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_false(v: &bool) -> bool {
    !*v
}
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_true(v: &bool) -> bool {
    *v
}
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_ten(v: &f32) -> bool {
    (*v - 10.0).abs() < 1e-6
}
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_one(v: &f32) -> bool {
    (*v - 1.0).abs() < 1e-6
}
fn is_left(v: &String) -> bool {
    v == "left"
}
fn ten() -> f32 {
    10.0
}
fn one() -> f32 {
    1.0
}
fn yes() -> bool {
    true
}
fn left() -> String {
    "left".into()
}
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

/// One widget or layout. Fields that don't apply to its kind are ignored;
/// the file only holds those that differ from the defaults.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiNode {
    /// What it is.
    pub kind: NodeKind,
    /// The name scripts use: `ctx.ui.screen("hud").set(name, value)`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// A label's, button's or toggle's text; a progress bar's text
    /// (`{value}`, `{max}`, `{percent}` filled in); an image's path.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Top-level nodes only: where on the screen (`"top_left"` …
    /// `"bottom_right"`); empty: at `x, y`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub anchor: String,
    /// Top-level nodes: the position, or the margin from the anchor.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub x: f32,
    /// See [`Self::x`].
    #[serde(default, skip_serializing_if = "is_zero")]
    pub y: f32,
    /// Size in UI units; `None`: the kind's own, or from its layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    /// See [`Self::width`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    /// Layouts: space between children.
    #[serde(default = "ten", skip_serializing_if = "is_ten")]
    pub gap: f32,
    /// Layouts: space inside the edges.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub padding: f32,
    /// Rows: equal cells (0: each child its own width).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub columns: u32,
    /// Layouts: draw a panel behind the children.
    #[serde(default, skip_serializing_if = "is_false")]
    pub panel: bool,
    /// Columns and rows with a panel: its title.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Text size; `None`: the theme's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    /// A label's text, a progress bar's fill, an image's tint, a panel's
    /// fill (sRGB RGBA, 0 to 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[f32; 4]>,
    /// Labels: `"left"`, `"center"` or `"right"`.
    #[serde(default = "left", skip_serializing_if = "is_left")]
    pub align: String,
    /// Labels: a `.ttf` / `.otf` in the project; empty: the theme's.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub font: String,
    /// Sliders and progress bars: the value; toggles: on when not 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub value: f32,
    /// Sliders: the smallest value.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub min: f32,
    /// Sliders and progress bars: the largest value.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub max: f32,
    /// Sliders: values snap to this (0: no snapping).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub step: f32,
    /// Off: dimmed, and it never clicks.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
    /// Off: not drawn (scripts can show it with `set_visible`).
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub visible: bool,
    /// Images: how the picture fills the box (`"stretch"`, `"contain"`,
    /// `"cover"`, `"slice"`, `"tile"`); empty: stretch, or slice when
    /// [`Self::slice`] is set.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fit: String,
    /// Images: the part of the file to show, `(x, y, width, height)` in
    /// its pixels (a sprite sheet's cell); `None`: all of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<[f32; 4]>,
    /// Images: a nine-slice border in the file's pixels; the corners keep
    /// their size and the edges stretch (0: none).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub slice: f32,
    /// Layouts: what's inside.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<UiNode>,
    /// Other tools' data for this node, kept as it is.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: Extensions,
}

impl Default for UiNode {
    fn default() -> Self {
        Self::bare(NodeKind::Column)
    }
}

impl UiNode {
    /// A node of `kind` with every field at its default.
    #[must_use]
    pub fn bare(kind: NodeKind) -> Self {
        Self {
            kind,
            name: String::new(),
            text: String::new(),
            anchor: String::new(),
            x: 0.0,
            y: 0.0,
            width: None,
            height: None,
            gap: 10.0,
            padding: 0.0,
            columns: 0,
            panel: false,
            title: String::new(),
            size: None,
            color: None,
            align: left(),
            font: String::new(),
            value: 0.0,
            min: 0.0,
            max: 1.0,
            step: 0.0,
            enabled: true,
            visible: true,
            fit: String::new(),
            region: None,
            slice: 0.0,
            children: Vec::new(),
            extensions: Extensions::new(),
        }
    }

    /// A fresh node of `kind` as the editor's Add makes it: with text to
    /// see and a value to show.
    #[must_use]
    pub fn new(kind: NodeKind) -> Self {
        let mut n = Self::bare(kind);
        match kind {
            NodeKind::Column => {
                n.width = Some(320.0);
                n.padding = 20.0;
                n.panel = true;
            }
            NodeKind::Row => n.columns = 2,
            NodeKind::Stack | NodeKind::Image => {}
            NodeKind::Label => n.text = "Label".into(),
            NodeKind::Button => n.text = "Button".into(),
            NodeKind::Toggle => {
                n.text = "Toggle".into();
                n.value = 1.0;
            }
            NodeKind::Slider => n.value = 0.5,
            NodeKind::Progress => n.value = 0.6,
            NodeKind::Space => n.height = Some(20.0),
            NodeKind::Custom => {
                n.width = Some(100.0);
                n.height = Some(100.0);
            }
        }
        n
    }

    /// The node at `path` below this one (empty path: itself).
    #[must_use]
    pub fn at(&self, path: &[usize]) -> Option<&Self> {
        match path.split_first() {
            None => Some(self),
            Some((&i, rest)) => self.children.get(i)?.at(rest),
        }
    }

    /// What the tree shows for it: its name, else its text, else its kind.
    #[must_use]
    pub fn title_text(&self) -> String {
        if !self.name.is_empty() {
            format!("{} {}", self.kind.label(), self.name)
        } else if !self.text.is_empty() && self.kind != NodeKind::Image {
            format!("{} \u{201c}{}\u{201d}", self.kind.label(), self.text)
        } else {
            self.kind.label().to_string()
        }
    }
}

/// Theme colours and text the document overrides (the rest are the
/// script API's defaults, [`ThemeColors::default`]).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiThemeOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Labels and button text.
    pub text: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Disabled text and hints.
    pub text_dim: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Panel backgrounds.
    pub panel: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Buttons at rest.
    pub button: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Buttons under the cursor.
    pub hover: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Buttons held down.
    pub press: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Filled parts: progress, sliders, toggles that are on.
    pub accent: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Text on the accent.
    pub on_accent: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Empty bars, slider tracks and toggle boxes.
    pub track: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// The thin edge around buttons and panels.
    pub border: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// The keyboard focus ring.
    pub focus: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Text height when a widget has no size.
    pub text_size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// A `.ttf` / `.otf` for every widget's text.
    pub font: Option<String>,
}

/// The colours widgets are drawn with: the script API's `UiTheme`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeColors {
    /// Labels and button text.
    pub text: [f32; 4],
    /// Disabled text and hints.
    pub text_dim: [f32; 4],
    /// Panel backgrounds.
    pub panel: [f32; 4],
    /// Buttons at rest.
    pub button: [f32; 4],
    /// Buttons under the cursor.
    pub hover: [f32; 4],
    /// Buttons held down.
    pub press: [f32; 4],
    /// Filled parts: progress, sliders, toggles that are on.
    pub accent: [f32; 4],
    /// Text on the accent.
    pub on_accent: [f32; 4],
    /// Empty bars, slider tracks and toggle boxes.
    pub track: [f32; 4],
    /// The thin edge around buttons and panels.
    pub border: [f32; 4],
    /// The keyboard focus ring.
    pub focus: [f32; 4],
    /// Text height when a widget has no size.
    pub text_size: f32,
}

impl Default for ThemeColors {
    fn default() -> Self {
        Self {
            text: [0.95, 0.94, 0.92, 1.0],
            text_dim: [0.6, 0.6, 0.6, 1.0],
            panel: [0.05, 0.05, 0.06, 0.9],
            button: [0.15, 0.15, 0.17, 0.94],
            hover: [0.24, 0.24, 0.27, 0.96],
            press: [0.09, 0.09, 0.1, 0.98],
            accent: [0.95, 0.94, 0.92, 1.0],
            on_accent: [0.03, 0.03, 0.03, 1.0],
            track: [0.0, 0.0, 0.0, 0.6],
            border: [1.0, 1.0, 1.0, 0.16],
            focus: [1.0, 0.78, 0.3, 1.0],
            text_size: 20.0,
        }
    }
}

impl ThemeColors {
    /// The colour in slot `name` ([`THEME_SLOTS`]).
    #[must_use]
    pub fn slot(&self, name: &str) -> Option<[f32; 4]> {
        Some(match name {
            "text" => self.text,
            "text_dim" => self.text_dim,
            "panel" => self.panel,
            "button" => self.button,
            "hover" => self.hover,
            "press" => self.press,
            "accent" => self.accent,
            "on_accent" => self.on_accent,
            "track" => self.track,
            "border" => self.border,
            "focus" => self.focus,
            _ => return None,
        })
    }
}

/// The theme colour slots, for the editor's Theme section.
pub const THEME_SLOTS: [&str; 11] = [
    "text",
    "text_dim",
    "panel",
    "button",
    "hover",
    "press",
    "accent",
    "on_accent",
    "track",
    "border",
    "focus",
];

impl UiThemeOverrides {
    /// The colour slot `name` ([`THEME_SLOTS`]).
    pub fn slot_mut(&mut self, name: &str) -> Option<&mut Option<[f32; 4]>> {
        Some(match name {
            "text" => &mut self.text,
            "text_dim" => &mut self.text_dim,
            "panel" => &mut self.panel,
            "button" => &mut self.button,
            "hover" => &mut self.hover,
            "press" => &mut self.press,
            "accent" => &mut self.accent,
            "on_accent" => &mut self.on_accent,
            "track" => &mut self.track,
            "border" => &mut self.border,
            "focus" => &mut self.focus,
            _ => return None,
        })
    }

    /// The colours with these overrides applied.
    #[must_use]
    pub fn resolve(&self) -> ThemeColors {
        let d = ThemeColors::default();
        ThemeColors {
            text: self.text.unwrap_or(d.text),
            text_dim: self.text_dim.unwrap_or(d.text_dim),
            panel: self.panel.unwrap_or(d.panel),
            button: self.button.unwrap_or(d.button),
            hover: self.hover.unwrap_or(d.hover),
            press: self.press.unwrap_or(d.press),
            accent: self.accent.unwrap_or(d.accent),
            on_accent: self.on_accent.unwrap_or(d.on_accent),
            track: self.track.unwrap_or(d.track),
            border: self.border.unwrap_or(d.border),
            focus: self.focus.unwrap_or(d.focus),
            text_size: self.text_size.unwrap_or(d.text_size),
        }
    }
}

/// What a UI animation track can move: an offset (`x`, `y`, UI units),
/// `scale` (about the widget's middle), `rotation` (degrees, clockwise),
/// `opacity`, and the widget's own `value` and `color`.
pub const ANIM_PROPERTIES: [&str; 7] = ["x", "y", "scale", "rotation", "opacity", "value", "color"];

/// The eases a key can have: the script API's `EASINGS` (the Penner set),
/// plus `step` (jumps at the next key) and `smooth` (eases through keys).
pub const ANIM_EASES: [&str; 33] = [
    "linear",
    "step",
    "smooth",
    "in_sine",
    "out_sine",
    "in_out_sine",
    "in_quad",
    "out_quad",
    "in_out_quad",
    "in_cubic",
    "out_cubic",
    "in_out_cubic",
    "in_quart",
    "out_quart",
    "in_out_quart",
    "in_quint",
    "out_quint",
    "in_out_quint",
    "in_expo",
    "out_expo",
    "in_out_expo",
    "in_circ",
    "out_circ",
    "in_out_circ",
    "in_back",
    "out_back",
    "in_out_back",
    "in_elastic",
    "out_elastic",
    "in_out_elastic",
    "in_bounce",
    "out_bounce",
    "in_out_bounce",
];

/// A key's value: a number, or a colour `(r, g, b, a)` for `color` tracks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AnimValue {
    /// Offsets, scale, degrees, opacity, a widget's value.
    Number(f32),
    /// A `color` track's colour.
    Color([f32; 4]),
}

impl AnimValue {
    /// The number (a colour's alpha for colours).
    #[must_use]
    pub fn number(&self) -> f32 {
        match self {
            Self::Number(v) => *v,
            Self::Color(c) => c[3],
        }
    }
}

fn is_linear(v: &String) -> bool {
    v.is_empty() || v == "linear"
}

/// One key of a track: at `time` seconds the property is `value`; `ease`
/// is how it moves on to the next key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiKey {
    /// Seconds from the animation's start.
    pub time: f32,
    /// The value there.
    pub value: AnimValue,
    /// How it moves on to the next key ([`ANIM_EASES`]); empty: linear.
    #[serde(default, skip_serializing_if = "is_linear")]
    pub ease: String,
}

/// One property of one widget, over time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiTrack {
    /// The widget's name; empty: the whole screen.
    #[serde(default)]
    pub target: String,
    /// What moves ([`ANIM_PROPERTIES`]).
    pub property: String,
    /// Its keys, by time.
    #[serde(default)]
    pub keys: Vec<UiKey>,
}

/// A named animation of the document's widgets: scripts play it with
/// `ctx.ui.screen(name).play("intro")`, and [`UiDoc::show_animation`] /
/// [`UiDoc::hide_animation`] play by themselves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiAnimation {
    /// What scripts call it.
    pub name: String,
    /// Starts over when it ends.
    #[serde(default, skip_serializing_if = "is_false")]
    pub looping: bool,
    /// Seconds; 0: until the last key.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub length: f32,
    /// What it moves.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<UiTrack>,
}

impl UiAnimation {
    /// How long one play takes.
    #[must_use]
    pub fn duration(&self) -> f32 {
        if self.length > 0.0 {
            return self.length;
        }
        self.tracks
            .iter()
            .filter_map(|t| t.keys.iter().map(|k| k.time).reduce(f32::max))
            .fold(0.0, f32::max)
    }

    /// Track `track`'s value at `t` seconds as a number (a colour's
    /// alpha): the editor's preview.
    #[must_use]
    pub fn sample(&self, track: usize, t: f32) -> Option<f32> {
        self.sample_value(track, t).map(|v| v.number())
    }

    /// Track `track`'s value at `t` seconds (the script API's
    /// `_sample_keys`, with `smooth` as smoothstep between keys: the
    /// editor's preview).
    #[must_use]
    pub fn sample_value(&self, track: usize, t: f32) -> Option<AnimValue> {
        let keys = &self.tracks.get(track)?.keys;
        let mut sorted: Vec<&UiKey> = keys.iter().collect();
        sorted.sort_by(|a, b| a.time.total_cmp(&b.time));
        let first = sorted.first()?;
        let last = sorted.last()?;
        if sorted.len() == 1 || t <= first.time {
            return Some(first.value.clone());
        }
        if t >= last.time {
            return Some(last.value.clone());
        }
        let k = sorted.iter().rposition(|key| key.time <= t)?;
        let (a, b) = (sorted[k], sorted[k + 1]);
        let span = b.time - a.time;
        let f = if span > 1e-9 {
            (t - a.time) / span
        } else {
            1.0
        };
        let w = match a.ease.as_str() {
            "step" | "constant" => 0.0,
            "smooth" | "auto" => f * f * (3.0 - 2.0 * f),
            _ => ease(&a.ease, f),
        };
        Some(match (&a.value, &b.value) {
            (AnimValue::Color(x), AnimValue::Color(y)) => {
                AnimValue::Color(std::array::from_fn(|i| x[i] + (y[i] - x[i]) * w))
            }
            (x, y) => AnimValue::Number(x.number() + (y.number() - x.number()) * w),
        })
    }

    /// The track moving `property` of `target`, if there is one.
    #[must_use]
    pub fn track(&self, target: &str, property: &str) -> Option<usize> {
        self.tracks
            .iter()
            .position(|t| t.target == target && t.property == property)
    }
}

/// An ease curve by name at `f` (0 to 1), as the script API's `EASINGS`;
/// unknown names are linear.
#[must_use]
pub fn ease(name: &str, f: f32) -> f32 {
    let (dir, family) = if let Some(rest) = name.strip_prefix("in_out_") {
        (2, rest)
    } else if let Some(rest) = name.strip_prefix("in_") {
        (0, rest)
    } else if let Some(rest) = name.strip_prefix("out_") {
        (1, rest)
    } else {
        return f;
    };
    let ease_in = |t: f32| ease_in(family, t);
    match dir {
        0 => ease_in(f),
        1 => 1.0 - ease_in(1.0 - f),
        _ if f < 0.5 => ease_in(2.0 * f) / 2.0,
        _ => 1.0 - ease_in(2.0 - 2.0 * f) / 2.0,
    }
}

/// The `in_` half of an ease family; the others mirror it.
fn ease_in(family: &str, t: f32) -> f32 {
    use std::f32::consts::PI;
    match family {
        "sine" => 1.0 - (t * PI / 2.0).cos(),
        "quad" => t.powi(2),
        "cubic" => t.powi(3),
        "quart" => t.powi(4),
        "quint" => t.powi(5),
        "expo" => {
            if t <= 0.0 {
                0.0
            } else {
                2f32.powf(10.0 * t - 10.0)
            }
        }
        "circ" => 1.0 - (1.0 - t * t).max(0.0).sqrt(),
        "back" => {
            let c = 1.70158_f32;
            (c + 1.0) * t * t * t - c * t * t
        }
        "elastic" => {
            if t <= 0.0 || t >= 1.0 {
                t
            } else {
                -(2f32.powf(10.0 * t - 10.0)) * ((t * 10.0 - 10.75) * (2.0 * PI / 3.0)).sin()
            }
        }
        "bounce" => 1.0 - bounce_out(1.0 - t),
        _ => t,
    }
}

fn bounce_out(t: f32) -> f32 {
    let (n, d) = (7.5625_f32, 2.75_f32);
    if t < 1.0 / d {
        n * t * t
    } else if t < 2.0 / d {
        let t = t - 1.5 / d;
        n * t * t + 0.75
    } else if t < 2.5 / d {
        let t = t - 2.25 / d;
        n * t * t + 0.9375
    } else {
        let t = t - 2.625 / d;
        n * t * t + 0.984_375
    }
}

/// A UI document: one screen (or HUD) and its widgets.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiDoc {
    /// [`FORMAT`] (files without one are read as it).
    pub format: String,
    /// The format's version it was written in ([`FORMAT_VERSION`]; files
    /// without one are version 1).
    pub version: u32,
    /// The screen size it's laid out for; scaled to fit any screen.
    pub design_size: (f32, f32),
    /// A HUD: shown from the start, under every screen. Otherwise a
    /// screen, shown with `ctx.ui.screens.show(name)`.
    pub hud: bool,
    /// As a screen: blocks what's under it.
    pub modal: bool,
    /// As a screen: sets `ctx.ui.screens.paused` while shown.
    pub pause: bool,
    /// As a screen: Escape / the pad's B closes it.
    pub escape: bool,
    /// Theme overrides.
    #[serde(skip_serializing_if = "is_default_theme")]
    pub theme: UiThemeOverrides,
    /// The top-level nodes, drawn in order.
    pub nodes: Vec<UiNode>,
    /// Animations scripts (and the two below) can play.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub animations: Vec<UiAnimation>,
    /// Plays each time the screen shows (empty: none).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub show_animation: String,
    /// Plays as the screen hides; it stays up, taking no clicks, until
    /// the animation ends (empty: none).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hide_animation: String,
    /// Other tools' data for the whole document, kept as it is.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: Extensions,
}

fn is_default_theme(t: &UiThemeOverrides) -> bool {
    *t == UiThemeOverrides::default()
}

impl Default for UiDoc {
    fn default() -> Self {
        Self {
            format: FORMAT.to_string(),
            version: FORMAT_VERSION,
            design_size: (1280.0, 720.0),
            hud: false,
            modal: true,
            pause: false,
            escape: true,
            theme: UiThemeOverrides::default(),
            nodes: Vec::new(),
            animations: Vec::new(),
            show_animation: String::new(),
            hide_animation: String::new(),
            extensions: Extensions::new(),
        }
    }
}

/// The file's first lines: what it is and how scripts use it.
const HEADER: &str = "// A UI screen made in Oberon's UI editor. Scripts reach its widgets by\n\
                      // name: ctx.ui.screen(\"NAME\").set(\"score\", 10)\n";

impl UiDoc {
    /// A new screen: a centred panel with a title and two buttons.
    #[must_use]
    pub fn template_menu() -> Self {
        let mut panel = UiNode::new(NodeKind::Column);
        panel.anchor = "center".into();
        panel.width = Some(360.0);
        panel.padding = 32.0;
        panel.gap = 12.0;
        let mut title = UiNode::new(NodeKind::Label);
        title.text = "MENU".into();
        title.size = Some(32.0);
        title.align = "center".into();
        let mut play = UiNode::new(NodeKind::Button);
        play.name = "play".into();
        play.text = "Play".into();
        play.height = Some(52.0);
        let mut quit = UiNode::new(NodeKind::Button);
        quit.name = "quit".into();
        quit.text = "Quit".into();
        quit.height = Some(52.0);
        panel.children = vec![title, play, quit];
        Self {
            pause: true,
            nodes: vec![panel],
            ..Self::default()
        }
    }

    /// A new HUD: a score and a health bar in the top-left corner.
    #[must_use]
    pub fn template_hud() -> Self {
        let mut col = UiNode::bare(NodeKind::Column);
        col.anchor = "top_left".into();
        col.x = 24.0;
        col.y = 24.0;
        col.width = Some(280.0);
        col.gap = 8.0;
        let mut score = UiNode::new(NodeKind::Label);
        score.name = "score".into();
        score.text = "Score 0".into();
        score.size = Some(24.0);
        let mut health = UiNode::new(NodeKind::Progress);
        health.name = "health".into();
        health.value = 100.0;
        health.max = 100.0;
        health.text = "{value} / {max}".into();
        col.children = vec![score, health];
        Self {
            hud: true,
            modal: false,
            nodes: vec![col],
            ..Self::default()
        }
    }

    /// Reads a document.
    ///
    /// # Errors
    /// The file can't be read or isn't a UI document.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse_as(&text, DocFormat::of(path).unwrap_or(DocFormat::Ron))
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Parses a document's RON text.
    ///
    /// # Errors
    /// It isn't a UI document.
    pub fn parse(text: &str) -> Result<Self, String> {
        Self::parse_as(text, DocFormat::Ron)
    }

    /// Parses a document's text in either spelling.
    ///
    /// # Errors
    /// It isn't a UI document, or it's a newer version of the format.
    pub fn parse_as(text: &str, format: DocFormat) -> Result<Self, String> {
        let doc: Self = match format {
            DocFormat::Ron => ron::from_str(text).map_err(|e| e.to_string())?,
            DocFormat::Json => {
                let mut value = Json::parse(text).map_err(|e| format!("not JSON: {e}"))?;
                if let Json::Obj(pairs) = &mut value {
                    pairs.retain(|(k, _)| k != "$schema");
                } else {
                    return Err("a UI document is a JSON object ({ ... })".into());
                }
                crate::json::from_json(&value).map_err(|e| e.to_string())?
            }
        };
        doc.check_version()?;
        Ok(doc)
    }

    /// Refuses documents of another format or a newer version.
    fn check_version(&self) -> Result<(), String> {
        if !self.format.is_empty() && self.format != FORMAT {
            return Err(format!(
                "format is {:?}: this reads \"{FORMAT}\" documents",
                self.format
            ));
        }
        if self.version > FORMAT_VERSION {
            return Err(format!(
                "written in version {} of the UI format; this Oberon reads up to version \
                 {FORMAT_VERSION} (update Oberon to open it)",
                self.version
            ));
        }
        Ok(())
    }

    /// What's written: the current format and version, whatever was read.
    fn current(&self) -> std::borrow::Cow<'_, Self> {
        if self.format == FORMAT && self.version == FORMAT_VERSION {
            std::borrow::Cow::Borrowed(self)
        } else {
            let mut doc = self.clone();
            doc.format = FORMAT.to_string();
            doc.version = FORMAT_VERSION;
            std::borrow::Cow::Owned(doc)
        }
    }

    /// The document as a `.ui.ron` file holds it, with a header naming
    /// the screen.
    #[must_use]
    pub fn to_ron(&self, name: &str) -> String {
        let config = ron::ser::PrettyConfig::new()
            .indentor("    ".into())
            .separate_tuple_members(false);
        let body = ron::ser::to_string_pretty(&*self.current(), config).unwrap_or_default();
        format!("{}{body}\n", HEADER.replace("NAME", name))
    }

    /// The document as a `.ui.json` file holds it: `$schema` first, then
    /// the same fields as the RON file.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut value = crate::json::to_json(&*self.current()).unwrap_or_default();
        if let Json::Obj(pairs) = &mut value {
            pairs.insert(0, ("$schema".to_string(), Json::str(SCHEMA_URL)));
        }
        value.pretty()
    }

    /// The document in either spelling (`name`: the screen, for RON's
    /// header).
    #[must_use]
    pub fn to_text(&self, format: DocFormat, name: &str) -> String {
        match format {
            DocFormat::Ron => self.to_ron(name),
            DocFormat::Json => self.to_json(),
        }
    }

    /// The document as the file at `path` should hold it.
    #[must_use]
    pub fn to_text_for(&self, path: &Path) -> String {
        self.to_text(
            DocFormat::of(path).unwrap_or(DocFormat::Ron),
            &screen_name(path),
        )
    }

    /// Parses the text of the file at `path` (its name says the format).
    ///
    /// # Errors
    /// See [`UiDoc::parse_as`].
    pub fn parse_for(text: &str, path: &Path) -> Result<Self, String> {
        Self::parse_as(text, DocFormat::of(path).unwrap_or(DocFormat::Ron))
    }

    /// Writes the document, in the format its file name says.
    ///
    /// # Errors
    /// The file can't be written.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.to_text_for(path))
    }

    /// The node at `path` (indices from the top level down).
    #[must_use]
    pub fn node(&self, path: &[usize]) -> Option<&UiNode> {
        let (&first, rest) = path.split_first()?;
        self.nodes.get(first)?.at(rest)
    }

    /// The node at `path`, to change.
    pub fn node_mut(&mut self, path: &[usize]) -> Option<&mut UiNode> {
        let (&first, rest) = path.split_first()?;
        let mut node = self.nodes.get_mut(first)?;
        for &i in rest {
            node = node.children.get_mut(i)?;
        }
        Some(node)
    }

    /// The list `path`'s node lives in, and its index there.
    pub fn siblings_mut(&mut self, path: &[usize]) -> Option<(&mut Vec<UiNode>, usize)> {
        let (&last, parent) = path.split_last()?;
        if parent.is_empty() {
            return Some((&mut self.nodes, last));
        }
        Some((&mut self.node_mut(parent)?.children, last))
    }

    /// The path of the first widget called `name` (`None`: none, or an
    /// empty name).
    #[must_use]
    pub fn find(&self, name: &str) -> Option<Vec<usize>> {
        fn walk(nodes: &[UiNode], name: &str, path: &mut Vec<usize>) -> bool {
            for (i, n) in nodes.iter().enumerate() {
                path.push(i);
                if n.name == name || walk(&n.children, name, path) {
                    return true;
                }
                path.pop();
            }
            false
        }
        if name.is_empty() {
            return None;
        }
        let mut path = Vec::new();
        walk(&self.nodes, name, &mut path).then_some(path)
    }

    /// Every widget name and how often it's used (scripts need them unique).
    #[must_use]
    pub fn names(&self) -> std::collections::BTreeMap<String, usize> {
        fn walk(nodes: &[UiNode], out: &mut std::collections::BTreeMap<String, usize>) {
            for n in nodes {
                if !n.name.is_empty() {
                    *out.entry(n.name.clone()).or_insert(0) += 1;
                }
                walk(&n.children, out);
            }
        }
        let mut out = std::collections::BTreeMap::new();
        walk(&self.nodes, &mut out);
        out
    }
}

/// Whether `path` is a UI document (`*.ui.ron` or `*.ui.json`).
#[must_use]
pub fn is_ui_doc_path(path: &Path) -> bool {
    DocFormat::of(path).is_some()
}

/// For a `.ui.json` document with a `.ui.ron` beside it of the same
/// name: that `.ui.ron`, which is the one the game uses (the JSON file is
/// ignored, with a warning).
#[must_use]
pub fn shadowed_by(path: &Path) -> Option<std::path::PathBuf> {
    if DocFormat::of(path) != Some(DocFormat::Json) {
        return None;
    }
    let file = path.file_name()?.to_str()?;
    let stem = &file[..file.len() - DocFormat::Json.extension().len()];
    let ron = path.with_file_name(format!("{stem}{}", DocFormat::Ron.extension()));
    ron.is_file().then_some(ron)
}

/// The screen name scripts use for the document at `path`: its path
/// under the `ui/` folder without `.ui.ron` / `.ui.json`
/// (`ui/menus/main.ui.ron` → `menus/main`), or just its file name outside
/// one.
#[must_use]
pub fn screen_name(path: &Path) -> String {
    let file = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("screen");
    let stem = match DocFormat::of(path) {
        Some(f) => &file[..file.len() - f.extension().len()],
        None => file,
    };
    let mut parts = vec![stem.to_string()];
    let mut dir = path.parent();
    while let Some(d) = dir {
        let Some(name) = d.file_name().and_then(|n| n.to_str()) else {
            break;
        };
        if name == "ui" {
            parts.reverse();
            return parts.join("/");
        }
        parts.push(name.to_string());
        dir = d.parent();
    }
    stem.to_string()
}

/// The nine anchors, as fractions of the free space (the script API's
/// `ANCHORS`).
pub const ANCHORS: [(&str, f32, f32); 9] = [
    ("top_left", 0.0, 0.0),
    ("top", 0.5, 0.0),
    ("top_right", 1.0, 0.0),
    ("left", 0.0, 0.5),
    ("center", 0.5, 0.5),
    ("right", 1.0, 0.5),
    ("bottom_left", 0.0, 1.0),
    ("bottom", 0.5, 1.0),
    ("bottom_right", 1.0, 1.0),
];

/// An anchor's fractions, accepting the script API's aliases.
#[must_use]
pub fn anchor_fractions(name: &str) -> Option<(f32, f32)> {
    let key = name.trim().to_ascii_lowercase().replace(['-', ' '], "_");
    let key = match key.as_str() {
        "centre" | "middle" => "center",
        "top_center" => "top",
        "bottom_center" => "bottom",
        "center_left" => "left",
        "center_right" => "right",
        k => k,
    };
    ANCHORS
        .iter()
        .find(|(n, ..)| *n == key)
        .map(|&(_, fx, fy)| (fx, fy))
}

/// A box in UI units: x, y (top-left), width, height.
pub type UiRect = [f32; 4];

/// Where [`layout`] put one node.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    /// The node's path in the document.
    pub path: Vec<usize>,
    /// What it is.
    pub kind: NodeKind,
    /// Its box in UI units (a label: its slot).
    pub rect: UiRect,
    /// Labels: where the text's anchor point is (x by `align`, y at the
    /// middle of the text), like the `ctx.hud.text` call the game makes.
    pub text_at: Option<(f32, f32)>,
    /// The text size it's drawn with.
    pub text_size: f32,
}

/// The screen a document is laid out on: UI scale and size in UI units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// Screen pixels per UI unit.
    pub scale: f32,
    /// The screen in UI units.
    pub size: (f32, f32),
}

impl Frame {
    /// The frame for a `screen` in pixels (`ctx.ui.scale` / `ctx.ui.size`
    /// with the player's UI scale at 1).
    #[must_use]
    pub fn new(doc: &UiDoc, screen: (f32, f32)) -> Self {
        let (dw, dh) = doc.design_size;
        let mut s = 1.0;
        if dw > 0.0 && dh > 0.0 {
            s = (screen.0 / dw).min(screen.1 / dh);
        }
        let s = s.max(0.05);
        Self {
            scale: s,
            size: (screen.0 / s, screen.1 / s),
        }
    }

    /// `ctx.ui.place`: the top-left of a `w`×`h` box at `anchor`.
    #[must_use]
    pub fn place(&self, (fx, fy): (f32, f32), w: f32, h: f32, (mx, my): (f32, f32)) -> (f32, f32) {
        (
            mx + (self.size.0 - 2.0 * mx - w) * fx,
            my + (self.size.1 - 2.0 * my - h) * fy,
        )
    }
}

/// The script API's `_Layout`, step for step.
struct Lay {
    kind: NodeKind,
    x: f32,
    y: f32,
    w: Option<f32>,
    h: Option<f32>,
    gap: f32,
    pad: f32,
    columns: Option<u32>,
    top: f32,
    used_w: f32,
    used_h: f32,
    count: u32,
}

impl Lay {
    fn inner_w(&self) -> Option<f32> {
        self.w.map(|w| (w - 2.0 * self.pad).max(0.0))
    }

    fn inner_h(&self) -> Option<f32> {
        self.h.map(|h| (h - 2.0 * self.pad - self.top).max(0.0))
    }

    fn cell_w(&self) -> Option<f32> {
        let n = self.columns.filter(|&c| c > 0)?;
        #[allow(clippy::cast_precision_loss)]
        let n = n as f32;
        self.inner_w().map(|iw| (iw - self.gap * (n - 1.0)) / n)
    }

    fn peek(&self, w: Option<f32>, h: Option<f32>) -> (f32, f32, Option<f32>, Option<f32>) {
        let gap = if self.count > 0 { self.gap } else { 0.0 };
        let (x0, y0) = (self.x + self.pad, self.y + self.pad + self.top);
        match self.kind {
            NodeKind::Column => (x0, y0 + self.used_h + gap, w.or(self.inner_w()), h),
            NodeKind::Row => (
                x0 + self.used_w + gap,
                y0,
                w.or(self.cell_w()),
                h.or(self.inner_h()),
            ),
            _ => (x0, y0, w.or(self.inner_w()), h.or(self.inner_h())),
        }
    }

    fn next(&mut self, w: Option<f32>, h: Option<f32>, dw: f32, dh: f32) -> UiRect {
        let gap = if self.count > 0 { self.gap } else { 0.0 };
        self.count += 1;
        let (x0, y0) = (self.x + self.pad, self.y + self.pad + self.top);
        match self.kind {
            NodeKind::Column => {
                let cw = w.or(self.inner_w()).unwrap_or(dw);
                let ch = h.unwrap_or(dh);
                let r = [x0, y0 + self.used_h + gap, cw, ch];
                self.used_h += gap + ch;
                self.used_w = self.used_w.max(cw);
                r
            }
            NodeKind::Row => {
                let cw = w.or(self.cell_w()).unwrap_or(dw);
                let ch = h.or(self.inner_h()).unwrap_or(dh);
                let r = [x0 + self.used_w + gap, y0, cw, ch];
                self.used_w += gap + cw;
                self.used_h = self.used_h.max(ch);
                r
            }
            _ => {
                let cw = w.or(self.inner_w()).unwrap_or(dw);
                let ch = h.or(self.inner_h()).unwrap_or(dh);
                self.used_w = self.used_w.max(cw);
                self.used_h = self.used_h.max(ch);
                [x0, y0, cw, ch]
            }
        }
    }

    fn size(&self) -> (f32, f32) {
        (
            self.w.unwrap_or(self.used_w + 2.0 * self.pad),
            self.h.unwrap_or(self.used_h + 2.0 * self.pad + self.top),
        )
    }
}

/// About how wide `line` draws, in multiples of the text size, as the
/// script API estimates it: full-width characters (Chinese, Japanese,
/// Korean, full-width forms) take 1, everything else 0.55.
#[must_use]
pub fn text_ems(line: &str) -> f32 {
    line.chars()
        .map(|c| if is_wide(c) { 1.0 } else { 0.55 })
        .sum()
}

/// Whether `c` is East Asian wide or full-width (Unicode's `W` / `F`), for
/// the scripts and blocks that matter here.
fn is_wide(c: char) -> bool {
    matches!(u32::from(c),
        0x1100..=0x115F
        | 0x2E80..=0x303E
        | 0x3041..=0x33FF
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xA000..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1F64F
        | 0x1F900..=0x1F9FF
        | 0x20000..=0x3FFFD)
}

/// Replaces every text and title that's a key of `table` with its text in
/// `language`, as the game shows the document (`ctx.tr`). Returns how many
/// were replaced.
pub fn translate(doc: &mut UiDoc, table: &automata_core::StringTable, language: &str) -> usize {
    fn walk(
        nodes: &mut [UiNode],
        table: &automata_core::StringTable,
        language: &str,
        n: &mut usize,
    ) {
        for node in nodes {
            for field in [&mut node.text, &mut node.title] {
                if let Some(t) = table.get(field, language) {
                    *field = t.to_string();
                    *n += 1;
                }
            }
            walk(&mut node.children, table, language, n);
        }
    }
    let mut n = 0;
    walk(&mut doc.nodes, table, language, &mut n);
    n
}

/// Puts right-to-left text (Persian, Arabic, Hebrew) in drawing order with
/// its letters joined, as the game's renderer draws it
/// ([`automata_renderer::bidi`]), for the editor's canvas, which draws
/// characters as given.
pub fn for_display(doc: &mut UiDoc) {
    fn walk(nodes: &mut [UiNode]) {
        for node in nodes {
            for field in [&mut node.text, &mut node.title] {
                if field.chars().any(automata_renderer::bidi::is_rtl) {
                    *field = automata_renderer::bidi::visual(field);
                }
            }
            walk(&mut node.children);
        }
    }
    walk(&mut doc.nodes);
}

/// A label's estimated width (the script API can't measure text on every
/// runner, so neither do we).
#[allow(clippy::cast_precision_loss)]
fn estimate(text: &str, size: f32) -> (f32, f32) {
    let lines: Vec<&str> = text.split('\n').collect();
    let longest = lines.iter().map(|l| text_ems(l)).fold(0.0, f32::max);
    (longest * size, size * lines.len() as f32)
}

/// A widget's own size outside a layout, or what it asks a layout for:
/// `(width, height, default width, default height)`.
#[allow(clippy::cast_precision_loss)]
fn wants(node: &UiNode, text_size: f32) -> (Option<f32>, Option<f32>, f32, f32) {
    let size = node.size.unwrap_or(text_size);
    match node.kind {
        NodeKind::Label => {
            let (w, h) = estimate(&node.text, size);
            (None, None, w, h)
        }
        NodeKind::Toggle => {
            let bx = size * 1.2;
            let est = bx + size * 0.5 + text_ems(&node.text) * size;
            (None, None, est, bx)
        }
        NodeKind::Button => (node.width, node.height, 160.0, 44.0),
        NodeKind::Slider => (node.width, node.height, 200.0, 24.0),
        NodeKind::Progress => (node.width, node.height, 200.0, 18.0),
        NodeKind::Image => (node.width, node.height, 64.0, 64.0),
        NodeKind::Custom => (node.width, node.height, 100.0, 100.0),
        NodeKind::Space | NodeKind::Column | NodeKind::Row | NodeKind::Stack => {
            (node.width, node.height, 0.0, 0.0)
        }
    }
}

fn label_x(node: &UiNode, x: f32, w: f32) -> f32 {
    match node.align.to_ascii_lowercase().as_str() {
        "center" | "centre" => x + w / 2.0,
        "right" => x + w,
        _ => x,
    }
}

/// Lays `doc` out on `frame` the way the script API draws it: every
/// visible node's box in UI units, parents before their children.
#[must_use]
pub fn layout(doc: &UiDoc, frame: &Frame) -> Vec<Placed> {
    let text_size = doc.theme.text_size.unwrap_or(20.0);
    let mut out = Vec::new();
    for (i, node) in doc.nodes.iter().enumerate() {
        if !node.visible {
            continue;
        }
        let anchor = (!node.anchor.is_empty())
            .then(|| anchor_fractions(&node.anchor))
            .flatten();
        let margin = (node.x, node.y);
        if node.kind.is_layout() {
            let start = out.len();
            let (w, h) = lay_out(
                node,
                &[i],
                0.0,
                0.0,
                node.width,
                node.height,
                text_size,
                &mut out,
            );
            if let Some(a) = anchor {
                let (x, y) = frame.place(a, w, h, margin);
                shift(&mut out[start..], x, y);
            } else {
                shift(&mut out[start..], node.x, node.y);
            }
            continue;
        }
        let (ww, wh, dw, dh) = wants(node, text_size);
        let (bw, bh) = (ww.unwrap_or(dw), wh.unwrap_or(dh));
        let (x, y) = match anchor {
            Some(a) => frame.place(a, bw, bh, margin),
            None => margin,
        };
        out.push(widget(node, vec![i], [x, y, bw, bh], text_size));
    }
    out
}

fn shift(placed: &mut [Placed], dx: f32, dy: f32) {
    for p in placed {
        p.rect[0] += dx;
        p.rect[1] += dy;
        if let Some((x, y)) = p.text_at.as_mut() {
            *x += dx;
            *y += dy;
        }
    }
}

fn widget(node: &UiNode, path: Vec<usize>, rect: UiRect, text_size: f32) -> Placed {
    let size = node.size.unwrap_or(text_size);
    let text_at = (node.kind == NodeKind::Label).then(|| {
        let lines = node.text.split('\n').count().max(1);
        #[allow(clippy::cast_precision_loss)]
        let h = size * lines as f32;
        (label_x(node, rect[0], rect[2]), rect[1] + h / 2.0)
    });
    Placed {
        path,
        kind: node.kind,
        rect,
        text_at,
        text_size: size,
    }
}

/// Lays a layout node out with its top-left at `(x, y)`; returns its size.
#[allow(clippy::too_many_arguments)]
fn lay_out(
    node: &UiNode,
    path: &[usize],
    x: f32,
    y: f32,
    w: Option<f32>,
    h: Option<f32>,
    text_size: f32,
    out: &mut Vec<Placed>,
) -> (f32, f32) {
    let me = out.len();
    out.push(Placed {
        path: path.to_vec(),
        kind: node.kind,
        rect: [x, y, 0.0, 0.0],
        text_at: None,
        text_size,
    });
    let titled = node.kind != NodeKind::Stack && !node.title.is_empty();
    let mut lay = Lay {
        kind: node.kind,
        x,
        y,
        w,
        h,
        gap: if node.kind == NodeKind::Stack {
            0.0
        } else {
            node.gap
        },
        pad: node.padding,
        columns: (node.kind == NodeKind::Row && node.columns > 0).then_some(node.columns),
        top: if titled { text_size + 12.0 } else { 0.0 },
        used_w: 0.0,
        used_h: 0.0,
        count: 0,
    };
    for (i, child) in node.children.iter().enumerate() {
        if !child.visible {
            continue;
        }
        let mut cpath = path.to_vec();
        cpath.push(i);
        if child.kind.is_layout() {
            let (cx, cy, cw, ch) = lay.peek(child.width, child.height);
            let (sw, sh) = lay_out(child, &cpath, cx, cy, cw, ch, text_size, out);
            lay.next(Some(sw), Some(sh), sw, sh);
            continue;
        }
        let rect = match child.kind {
            NodeKind::Space => {
                if lay.kind == NodeKind::Row {
                    lay.next(Some(child.width.unwrap_or(0.0)), child.height, 0.0, 0.0)
                } else {
                    lay.next(child.width, Some(child.height.unwrap_or(0.0)), 0.0, 0.0)
                }
            }
            NodeKind::Image if child.text.is_empty() => {
                // The game leaves the room an image would take.
                let (w, h) = (child.width.unwrap_or(64.0), child.height.unwrap_or(64.0));
                lay.next(Some(w), Some(h), 0.0, 0.0)
            }
            _ => {
                let (ww, wh, dw, dh) = wants(child, text_size);
                lay.next(ww, wh, dw, dh)
            }
        };
        out.push(widget(child, cpath, rect, text_size));
    }
    let (sw, sh) = lay.size();
    out[me].rect = [x, y, sw, sh];
    (sw, sh)
}

/// A progress bar's text with `{value}`, `{max}` and `{percent}` filled
/// in (the script API's `_ui_format`).
#[must_use]
pub fn progress_text(text: &str, value: f32, max: f32) -> String {
    if !text.contains('{') {
        return text.to_string();
    }
    let num = |v: f32| {
        if v.fract() == 0.0 {
            format!("{v:.0}")
        } else {
            format!("{v:.1}")
        }
    };
    let k = if max <= 0.0 {
        0.0
    } else {
        (value / max).clamp(0.0, 1.0)
    };
    text.replace("{value}", &num(value))
        .replace("{max}", &num(max))
        .replace("{percent}", &format!("{:.0}", (k * 100.0).round()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write as _;

    #[test]
    fn full_width_text_is_estimated_twice_as_wide() {
        // The same numbers as script_api._text_ems.
        assert!((text_ems("Play") - 2.2).abs() < 1e-5);
        assert!((text_ems("プレイ") - 3.0).abs() < 1e-5);
        assert!((text_ems("コイン: 3") - 4.65).abs() < 1e-5);
        assert!((text_ems("한국어") - 3.0).abs() < 1e-5);
        assert!((text_ems("Привет") - 3.3).abs() < 1e-5);
    }

    #[test]
    fn keys_in_a_document_show_in_the_chosen_language() {
        let mut table = automata_core::StringTable::default();
        table.add_file(
            "lang/strings.csv",
            "key,en,ja\nmenu.play,Play,プレイ\nmenu.title,Options,設定\n",
        );
        let mut doc = UiDoc::template_menu();
        doc.nodes[0].title = "menu.title".into();
        doc.nodes[0].children[1].text = "menu.play".into();
        let mut ja = doc.clone();
        assert_eq!(translate(&mut ja, &table, "ja"), 2);
        assert_eq!(ja.nodes[0].title, "設定");
        assert_eq!(ja.nodes[0].children[1].text, "プレイ");
        // Text that isn't a key stays as written.
        assert_eq!(ja.nodes[0].children[0].text, "MENU");
        assert_eq!(ja.nodes[0].children[2].text, "Quit");
        let mut en = doc;
        translate(&mut en, &table, "en");
        assert_eq!(en.nodes[0].children[1].text, "Play");
        // Persian is put in drawing order for the editor's canvas.
        en.nodes[0].children[2].text = "سلام".into();
        for_display(&mut en);
        assert_eq!(en.nodes[0].children[2].text, "\u{FEE1}\u{FEFC}\u{FEB3}");
        assert_eq!(en.nodes[0].children[1].text, "Play");
    }

    #[test]
    fn documents_round_trip_and_leave_defaults_out() {
        let doc = UiDoc::template_menu();
        let text = doc.to_ron("menu");
        assert!(text.starts_with("// A UI screen made in Oberon's UI editor"));
        assert!(text.contains("ctx.ui.screen(\"menu\")"));
        assert!(text.contains("kind: Button"));
        assert!(!text.contains("enabled"), "defaults stay out: {text}");
        assert_eq!(UiDoc::parse(&text).unwrap(), doc);
        // A hand-written minimal file fills in the rest.
        let min = UiDoc::parse("(nodes: [(kind: Label, text: \"Hi\")])").unwrap();
        assert_eq!(min.design_size, (1280.0, 720.0));
        assert!(min.modal && min.escape && !min.hud);
        assert_eq!(min.nodes[0].max, 1.0);
        assert!(UiDoc::parse("(nodes: [(kind: Buton)])").is_err());
    }

    #[test]
    fn screen_names_come_from_the_ui_folder() {
        assert_eq!(screen_name(Path::new("/g/ui/hud.ui.ron")), "hud");
        assert_eq!(
            screen_name(Path::new("/g/ui/menus/Main.ui.ron")),
            "menus/Main"
        );
        assert_eq!(screen_name(Path::new("/g/other/x.ui.ron")), "x");
        assert!(is_ui_doc_path(Path::new("a/HUD.UI.RON")));
        assert!(!is_ui_doc_path(Path::new("a/level.ron")));
    }

    #[test]
    fn anchored_columns_land_like_the_script_api() {
        let doc = UiDoc::template_menu();
        let frame = Frame::new(&doc, (800.0, 600.0));
        assert!((frame.scale - 0.625).abs() < 1e-6);
        assert!((frame.size.1 - 960.0).abs() < 1e-3);
        let placed = layout(&doc, &frame);
        let panel = &placed[0];
        // 360 wide, 32 padding; a 32 px title, then two 52 px buttons.
        let h = 32.0 * 2.0 + 32.0 + 12.0 + 52.0 + 12.0 + 52.0;
        assert_eq!(
            panel.rect,
            [(1280.0 - 360.0) / 2.0, (960.0 - h) / 2.0, 360.0, h]
        );
        let play = &placed[2];
        assert_eq!(play.rect[2], 296.0, "buttons fill the column");
        assert_eq!(placed[1].text_at.unwrap().0, 640.0, "centred title");
    }

    /// What the script API would report for every named widget of the
    /// cross-check fixture: buttons, toggles and sliders by the rect they
    /// take clicks in (pixels), labels by their text's point and size.
    fn fixture_positions(doc: &UiDoc) -> String {
        let mut out = String::from("{\n");
        let screens = [(800.0, 600.0), (1920.0, 1080.0), (720.0, 1280.0)];
        for (si, &(w, h)) in screens.iter().enumerate() {
            let frame = Frame::new(doc, (w, h));
            let s = frame.scale;
            let mut rows = Vec::new();
            for p in layout(doc, &frame) {
                let node = doc.node(&p.path).unwrap();
                if node.name.is_empty() {
                    continue;
                }
                let nums: Vec<f32> = match p.kind {
                    NodeKind::Button | NodeKind::Slider | NodeKind::Custom => {
                        p.rect.iter().map(|v| v * s).collect()
                    }
                    NodeKind::Toggle => {
                        let [x, y, rw, _] = p.rect;
                        vec![x * s, y * s, rw * s, p.text_size * 1.2 * s]
                    }
                    NodeKind::Label => {
                        let (x, y) = p.text_at.unwrap();
                        vec![x * s, y * s, p.text_size * s]
                    }
                    _ => continue,
                };
                let nums: Vec<String> = nums.iter().map(|v| format!("{v:.2}")).collect();
                rows.push(format!("    \"{}\": [{}]", node.name, nums.join(", ")));
            }
            rows.sort();
            let _ = writeln!(out, "  \"{w:.0}x{h:.0}\": {{");
            out += &rows.join(",\n");
            out += "\n  }";
            out.push_str(if si + 1 < screens.len() { ",\n" } else { "\n" });
        }
        out.push_str("}\n");
        out
    }

    #[test]
    fn layout_matches_the_shared_fixture() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let doc = UiDoc::load(&dir.join("ui_layout.ui.ron")).unwrap();
        let got = fixture_positions(&doc);
        let path = dir.join("ui_layout.json");
        if std::env::var_os("OBERON_UPDATE_FIXTURES").is_some() {
            std::fs::write(&path, &got).unwrap();
        }
        let want = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(
            got, want,
            "the layout moved; if that's intended, rerun with OBERON_UPDATE_FIXTURES=1 \
             and check the script API agrees (test_ui_documents.py)"
        );
        assert!(!got.contains("hidden"), "invisible nodes take no room");
    }

    #[test]
    fn animations_custom_widgets_and_image_fields_round_trip() {
        let text = r#"(
            show_animation: "intro",
            hide_animation: "outro",
            nodes: [
                (kind: Custom, name: "dial", width: Some(80.0), height: Some(80.0), value: 0.25),
                (kind: Image, text: "frame.png", fit: "slice", slice: 6.0,
                 region: Some((0.0, 0.0, 24.0, 24.0))),
            ],
            animations: [
                (name: "intro", tracks: [
                    (target: "dial", property: "y", keys: [
                        (time: 0.0, value: -60.0, ease: "out_cubic"),
                        (time: 0.5, value: 0.0),
                    ]),
                    (target: "dial", property: "color", keys: [
                        (time: 0.0, value: (1.0, 0.0, 0.0, 1.0), ease: "step"),
                    ]),
                ]),
                (name: "outro", looping: true, length: 2.0, tracks: [
                    (property: "opacity", keys: [(time: 0.0, value: 1.0), (time: 0.4, value: 0.0)]),
                ]),
            ],
        )"#;
        let doc = UiDoc::parse(text).unwrap();
        assert_eq!(doc.nodes[0].kind, NodeKind::Custom);
        assert_eq!(doc.nodes[1].region, Some([0.0, 0.0, 24.0, 24.0]));
        assert_eq!(doc.nodes[1].fit, "slice");
        let intro = &doc.animations[0];
        assert_eq!(
            intro.tracks[1].keys[0].value,
            AnimValue::Color([1.0, 0.0, 0.0, 1.0])
        );
        assert!((intro.duration() - 0.5).abs() < 1e-6);
        assert!(
            (doc.animations[1].duration() - 2.0).abs() < 1e-6,
            "length wins"
        );
        assert_eq!(doc.animations[1].tracks[0].target, "", "the whole screen");
        // out_cubic halfway: 1 - 0.5^3 of the way.
        let half = intro.sample(0, 0.25).unwrap();
        assert!((half - (-60.0 + 60.0 * 0.875)).abs() < 1e-4, "{half}");
        assert_eq!(intro.sample(0, -1.0), Some(-60.0));
        assert_eq!(intro.sample(0, 9.0), Some(0.0));
        // Written back the same, linear eases and defaults left out.
        let out = doc.to_ron("hud");
        assert!(!out.contains("\"linear\""), "{out}");
        assert!(!out.contains("looping: false"), "{out}");
        assert_eq!(UiDoc::parse(&out).unwrap(), doc);
        // Custom widgets lay out at 100 × 100 when nothing says otherwise.
        let free = UiDoc::parse("(nodes: [(kind: Custom, x: 5.0, y: 6.0)])").unwrap();
        let placed = layout(&free, &Frame::new(&free, (1280.0, 720.0)));
        assert_eq!(placed[0].rect, [5.0, 6.0, 100.0, 100.0]);
    }

    #[test]
    fn eases_mirror_and_end_where_they_should() {
        for name in ANIM_EASES {
            if matches!(name, "step" | "smooth") {
                continue;
            }
            assert!(ease(name, 0.0).abs() < 1e-4, "{name} at 0");
            assert!((ease(name, 1.0) - 1.0).abs() < 1e-4, "{name} at 1");
        }
        assert!((ease("in_quad", 0.5) - 0.25).abs() < 1e-6);
        assert!((ease("out_quad", 0.5) - 0.75).abs() < 1e-6);
        assert!((ease("in_out_cubic", 0.25) - 0.0625).abs() < 1e-6);
        assert!(ease("out_back", 0.6) > 1.0, "back overshoots");
        assert!((ease("nope", 0.3) - 0.3).abs() < 1e-6);
    }

    #[test]
    fn progress_text_fills_in_numbers() {
        assert_eq!(progress_text("{value} / {max}", 80.0, 100.0), "80 / 100");
        assert_eq!(progress_text("{percent}%", 0.333, 1.0), "33%");
        assert_eq!(progress_text("HP {value}", 2.5, 10.0), "HP 2.5");
    }

    #[test]
    fn the_examples_documents_load_and_round_trip() {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/oberon");
        let mut seen = 0;
        for game in std::fs::read_dir(&examples).unwrap().flatten() {
            let Ok(files) = std::fs::read_dir(game.path().join("ui")) else {
                continue;
            };
            for file in files.flatten() {
                let path = file.path();
                if !is_ui_doc_path(&path) {
                    continue;
                }
                let doc = UiDoc::load(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                let again = UiDoc::parse(&doc.to_ron("x")).unwrap();
                assert_eq!(again, doc, "{}", path.display());
                seen += 1;
            }
        }
        assert!(seen >= 4, "found {seen}");
        let room = UiDoc::load(&examples.join("control_room/ui/hud.ui.ron")).unwrap();
        let frame = &room.nodes[0].children[0];
        assert_eq!(
            (frame.kind, frame.fit.as_str(), frame.slice),
            (NodeKind::Image, "slice", 8.0)
        );
        assert_eq!(room.nodes[0].children[1].children[1].kind, NodeKind::Custom);
        let pulse = room.animations.iter().find(|a| a.name == "pulse").unwrap();
        assert!(pulse.looping);
        assert_eq!(room.show_animation, "intro");
        assert!(room.animations.iter().all(|a| a
            .tracks
            .iter()
            .all(|t| t.target.is_empty() || room.find(&t.target).is_some())));
    }

    /// Every UI document in the repository: the fixture and the examples.
    fn every_doc() -> Vec<std::path::PathBuf> {
        fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
            let Ok(read) = std::fs::read_dir(dir) else {
                return;
            };
            for e in read.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if is_ui_doc_path(&p) {
                    out.push(p);
                }
            }
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut out = Vec::new();
        walk(&root.join("tests/fixtures"), &mut out);
        walk(&root.join("../../examples"), &mut out);
        walk(&root.join("../../docs/ui-format"), &mut out);
        out.sort();
        out
    }

    #[test]
    fn ron_and_json_hold_the_same_document() {
        let docs = every_doc();
        assert!(docs.len() >= 4, "{docs:?}");
        for path in docs {
            let doc = UiDoc::load(&path).unwrap_or_else(|e| panic!("{e}"));
            let json = doc.to_json();
            let from_json = UiDoc::parse_as(&json, DocFormat::Json)
                .unwrap_or_else(|e| panic!("{}: {e}\n{json}", path.display()));
            assert_eq!(from_json, doc, "{} through JSON", path.display());
            let ron = from_json.to_ron("x");
            let back = UiDoc::parse(&ron).unwrap();
            assert_eq!(back, doc, "{} through JSON and back to RON", path.display());
            // The text is stable too: writing it again changes nothing.
            assert_eq!(back.to_json(), json, "{}", path.display());
            assert_eq!(UiDoc::parse(&doc.to_ron("x")).unwrap().to_ron("x"), ron);
        }
    }

    /// The script API's layout test reads the fixture in both spellings.
    #[test]
    fn the_json_fixture_is_the_ron_fixture() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let ron = UiDoc::load(&dir.join("ui_layout.ui.ron")).unwrap();
        let json = std::fs::read_to_string(dir.join("ui_layout.ui.json")).unwrap();
        assert!(
            json == ron.to_json(),
            "tests/fixtures/ui_layout.ui.json is behind ui_layout.ui.ron: run \
             oberon ui convert crates/oberon/tests/fixtures/ui_layout.ui.ron"
        );
    }

    #[test]
    fn json_documents_say_what_they_are() {
        let json = UiDoc::template_hud().to_json();
        let value = Json::parse(&json).unwrap();
        let keys: Vec<&str> = match &value {
            Json::Obj(pairs) => pairs.iter().map(|(k, _)| k.as_str()).collect(),
            _ => panic!("{json}"),
        };
        assert_eq!(keys[..3], ["$schema", "format", "version"], "{json}");
        assert_eq!(value.get("format"), Some(&Json::str(FORMAT)));
        assert_eq!(
            value.get("version"),
            Some(&Json::Int(i64::from(FORMAT_VERSION)))
        );
        assert!(json.contains("\"design_size\": [1280.0, 720.0]"), "{json}");
        // RON files say it too.
        let ron = UiDoc::template_hud().to_ron("hud");
        assert!(ron.contains("format: \"automata-ui\""), "{ron}");
        assert!(ron.contains("version: 1"), "{ron}");
    }

    #[test]
    fn a_minimal_json_document_is_enough() {
        let doc = UiDoc::parse_as(
            r#"{"nodes": [{"kind": "button", "name": "play", "text": "Play"}]}"#,
            DocFormat::Json,
        )
        .unwrap();
        assert_eq!(doc.format, FORMAT);
        assert_eq!(doc.version, FORMAT_VERSION);
        assert_eq!(doc.nodes[0].kind, NodeKind::Button);
        assert_eq!(doc.nodes[0].gap, 10.0);
        assert!(doc.modal && doc.escape);
        // Files from before the format had a name read as version 1.
        let old = UiDoc::parse("(hud: true, nodes: [(kind: Label, text: \"hi\")])").unwrap();
        assert_eq!((old.format.as_str(), old.version), (FORMAT, 1));
    }

    #[test]
    fn other_tools_data_survives_every_trip() {
        let json = r#"{
          "format": "automata-ui", "version": 1,
          "extensions": {"x-studio": {"guides": [100, 200.5], "grid": {"on": true}, "note": null}},
          "nodes": [{"kind": "Label", "name": "title", "text": "Hi",
                     "extensions": {"x-studio": {"locked": true, "tags": ["a", "b"]}}}]
        }"#;
        let doc = UiDoc::parse_as(json, DocFormat::Json).unwrap();
        let studio = &doc.extensions["x-studio"];
        assert_eq!(studio.get("guides").unwrap().as_arr().unwrap().len(), 2);
        assert_eq!(
            doc.nodes[0].extensions["x-studio"].get("locked"),
            Some(&Json::Bool(true))
        );
        let ron = doc.to_ron("t");
        assert!(ron.contains("x-studio"), "{ron}");
        let again = UiDoc::parse(&ron).unwrap();
        assert_eq!(again, doc, "{ron}");
        let back = UiDoc::parse_as(&again.to_json(), DocFormat::Json).unwrap();
        assert_eq!(back, doc);
        // An edit elsewhere leaves it alone.
        let mut edited = back;
        edited.nodes[0].text = "Hello".into();
        let saved = UiDoc::parse_as(&edited.to_json(), DocFormat::Json).unwrap();
        assert_eq!(saved.nodes[0].extensions, doc.nodes[0].extensions);
        assert_eq!(saved.extensions, doc.extensions);
    }

    #[test]
    fn newer_or_foreign_documents_are_refused_plainly() {
        let newer = UiDoc::parse_as(r#"{"version": 2, "nodes": []}"#, DocFormat::Json);
        assert!(newer.unwrap_err().contains("update Oberon"));
        let other = UiDoc::parse("(format: \"figma\", nodes: [])");
        assert!(other.unwrap_err().contains("automata-ui"));
        assert!(UiDoc::parse_as("[1, 2]", DocFormat::Json)
            .unwrap_err()
            .contains("object"));
        let bad = UiDoc::parse_as(r#"{"nodes": [{"kind": "Blob"}]}"#, DocFormat::Json);
        assert!(
            bad.unwrap_err().contains("nodes[0].kind"),
            "error has the path"
        );
    }

    #[test]
    fn json_files_are_ui_documents_too() {
        let dir = std::env::temp_dir().join(format!("oberon-uidoc-json-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ui = dir.join("ui");
        let path = ui.join("menus").join("main.ui.json");
        assert!(is_ui_doc_path(&path));
        assert_eq!(screen_name(&path), "menus/main");
        UiDoc::template_menu().save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("{\n  \"$schema\""), "{text}");
        assert_eq!(UiDoc::load(&path).unwrap(), UiDoc::template_menu());
        assert_eq!(shadowed_by(&path), None);
        UiDoc::template_hud()
            .save(&ui.join("menus").join("main.ui.ron"))
            .unwrap();
        assert_eq!(
            shadowed_by(&path),
            Some(ui.join("menus").join("main.ui.ron"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
