//! Shader graphs (`.shader.ron`): nodes wired together that compile to the
//! WGSL a custom shader is written in (`fn material` or `fn post`), so a
//! graph shader gets every check, the hot reload, the error reporting and
//! the web and Android export a hand-written one does.
//!
//! A graph is a list of [`GraphNode`]s, each an operation from [`OPS`]
//! whose inputs link to other nodes (`"noise"`, or parts of one:
//! `"tex.a"`, `"tint.rgb"`) or hold numbers, and the outputs the shader
//! sets from them ([`outputs`]). `param` nodes are the graph's exposed
//! numbers: in order, they take the material's (or Post Shader's) eight
//! shader numbers, so they show in the material editor under their names
//! and are keyed like any shader number (`material.p0.x`…).
//!
//! [`ShaderGraph::compile`] writes one `let` per node, so a problem the
//! engine's checks find in the generated code is reported against the node
//! that made it.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub use automata_renderer::ShaderKind;

/// The file name ending of shader graphs.
pub const EXTENSION: &str = ".shader.ron";

/// The most nodes a graph may have.
pub const MAX_NODES: usize = 1024;

const HEADER: &str = "// A shader graph: nodes that compile to a material shader (fn material)\n\
// or a post effect (fn post). Inputs link to other nodes by id (\"noise\",\n\
// \"tint.rgb\") or hold numbers; param nodes are the shader numbers (p0, p1)\n\
// a material or Post Shader sets.\n";

/// Whether `path` names a shader graph (`.shader.ron`).
#[must_use]
pub fn is_shader_graph_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().ends_with(EXTENSION))
}

/// What a graph shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphKind {
    /// A material's surface (`fn material`).
    #[default]
    Material,
    /// The finished frame (`fn post`).
    Post,
}

impl GraphKind {
    /// The custom shader kind it compiles to.
    #[must_use]
    pub fn shader_kind(self) -> ShaderKind {
        match self {
            Self::Material => ShaderKind::Material,
            Self::Post => ShaderKind::Post,
        }
    }

    /// Its name in files (`material`, `post`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Material => "material",
            Self::Post => "post",
        }
    }
}

impl From<ShaderKind> for GraphKind {
    fn from(kind: ShaderKind) -> Self {
        match kind {
            ShaderKind::Material => Self::Material,
            ShaderKind::Post => Self::Post,
        }
    }
}

/// What feeds a node's input or one of the graph's outputs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Input {
    /// Another node's result by id, or parts of it (`"tex.a"`,
    /// `"tint.rgb"`; `xyzw` or `rgba`).
    Link(String),
    /// A number.
    Number(f32),
    /// 1 to 4 numbers (a vector or colour).
    Vector(Vec<f32>),
}

impl From<&str> for Input {
    fn from(link: &str) -> Self {
        Self::Link(link.to_string())
    }
}

impl From<f32> for Input {
    fn from(v: f32) -> Self {
        Self::Number(v)
    }
}

/// One node of a graph.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GraphNode {
    /// Its id: letters, digits and `_`, unique in the graph. Links name it.
    pub id: String,
    /// The operation (see [`OPS`]).
    pub op: String,
    /// `input` nodes: which scene input ([`inputs`]); `param` nodes: the
    /// name the material editor shows.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// `number` nodes: the constant; `param` nodes: the default (1 to 4
    /// numbers).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub value: Vec<f32>,
    /// Its inputs by port name; ports left out take their defaults.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub inputs: BTreeMap<String, Input>,
    /// Where it sits on the editor's canvas.
    #[serde(skip_serializing_if = "is_origin")]
    pub at: [f32; 2],
}

#[allow(clippy::trivially_copy_pass_by_ref, clippy::float_cmp)] // serde's signature
fn is_origin(v: &[f32; 2]) -> bool {
    *v == [0.0; 2]
}

impl GraphNode {
    /// A node running `op`.
    #[must_use]
    pub fn new(id: impl Into<String>, op: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            op: op.into(),
            ..Self::default()
        }
    }

    /// With `input` fed by `from`.
    #[must_use]
    pub fn with(mut self, input: &str, from: impl Into<Input>) -> Self {
        self.inputs.insert(input.to_string(), from.into());
        self
    }
}

/// A shader graph: the contents of a `.shader.ron` file.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShaderGraph {
    /// What it shapes.
    pub kind: GraphKind,
    /// Its nodes (any order: links decide what runs first).
    pub nodes: Vec<GraphNode>,
    /// The shader's outputs by name ([`outputs`]); left out, they stay as
    /// the standard surface (or the frame) has them.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub output: BTreeMap<String, Input>,
    /// Where the editor draws the outputs' node (left out: right of the
    /// other nodes).
    #[serde(skip_serializing_if = "is_origin")]
    pub output_at: [f32; 2],
    /// Boxes around nodes that belong together (the editor's groups).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<GraphGroup>,
    /// Notes on the editor's canvas.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<GraphComment>,
}

/// A titled box around some nodes; the editor moves them together. It
/// changes nothing in the shader.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GraphGroup {
    /// The title over the box.
    pub title: String,
    /// The ids of the nodes in it.
    pub nodes: Vec<String>,
}

/// A note on the editor's canvas. It changes nothing in the shader.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GraphComment {
    /// What it says.
    pub text: String,
    /// Where it sits (its top-left corner).
    pub at: [f32; 2],
}

/// A graph's value types, by how many numbers they hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ValueType {
    /// One number (`f32`).
    Number,
    /// Two (`vec2<f32>`).
    Vec2,
    /// Three (`vec3<f32>`: positions, directions, colours).
    Vec3,
    /// Four (`vec4<f32>`: colours with alpha).
    Vec4,
}

impl ValueType {
    /// How many numbers it holds.
    #[must_use]
    pub fn width(self) -> usize {
        match self {
            Self::Number => 1,
            Self::Vec2 => 2,
            Self::Vec3 => 3,
            Self::Vec4 => 4,
        }
    }

    /// The type holding `n` numbers (1 to 4).
    #[must_use]
    pub fn of_width(n: usize) -> Option<Self> {
        match n {
            1 => Some(Self::Number),
            2 => Some(Self::Vec2),
            3 => Some(Self::Vec3),
            4 => Some(Self::Vec4),
            _ => None,
        }
    }

    /// Its WGSL type.
    #[must_use]
    pub fn wgsl(self) -> &'static str {
        match self {
            Self::Number => "f32",
            Self::Vec2 => "vec2<f32>",
            Self::Vec3 => "vec3<f32>",
            Self::Vec4 => "vec4<f32>",
        }
    }
}

/// The type a port takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortType {
    /// Any width: the op works on the widest of its `Any` inputs, and
    /// narrower ones are widened to it.
    Any,
    /// Exactly this type (other widths are converted).
    Is(ValueType),
}

/// What a port reads when nothing is connected.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PortDefault {
    /// These numbers.
    Value(&'static [f32]),
    /// A scene input: the WGSL in material graphs, then in post graphs.
    Scene(&'static str, &'static str),
}

/// One input of an operation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Port {
    /// Its name in files.
    pub name: &'static str,
    /// What it takes.
    pub ty: PortType,
    /// What it reads when nothing is connected.
    pub default: PortDefault,
}

/// What an operation gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpOutput {
    /// The type its `Any` inputs work at.
    Same,
    /// Always this type.
    Is(ValueType),
    /// As many numbers as the node's `value` (`number`, `param`).
    Value,
    /// The named scene input's type (`input`).
    Scene,
}

/// An operation a node can run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Op {
    /// Its name in files.
    pub name: &'static str,
    /// What it does, for the editor and docs.
    pub doc: &'static str,
    /// Its inputs.
    pub ports: &'static [Port],
    /// What it gives.
    pub output: OpOutput,
    /// Its WGSL in material graphs, with `{port}` for each input.
    pub material: &'static str,
    /// Its WGSL in post graphs; empty when it only works in materials.
    pub post: &'static str,
}

const fn any(name: &'static str, default: &'static [f32]) -> Port {
    Port {
        name,
        ty: PortType::Any,
        default: PortDefault::Value(default),
    }
}

const fn of(name: &'static str, ty: ValueType, default: &'static [f32]) -> Port {
    Port {
        name,
        ty: PortType::Is(ty),
        default: PortDefault::Value(default),
    }
}

const fn scene(
    name: &'static str,
    ty: ValueType,
    material: &'static str,
    post: &'static str,
) -> Port {
    Port {
        name,
        ty: PortType::Is(ty),
        default: PortDefault::Scene(material, post),
    }
}

const fn op(
    name: &'static str,
    doc: &'static str,
    ports: &'static [Port],
    output: OpOutput,
    code: &'static str,
) -> Op {
    Op {
        name,
        doc,
        ports,
        output,
        material: code,
        post: code,
    }
}

use OpOutput::{Same, Value};
use ValueType::{Number, Vec2, Vec3, Vec4};

const A: &[Port] = &[any("a", &[0.0])];
const AB: &[Port] = &[any("a", &[0.0]), any("b", &[0.0])];
const AB1: &[Port] = &[any("a", &[1.0]), any("b", &[1.0])];
const V3AB: &[Port] = &[
    of("a", Vec3, &[0.0, 0.0, 1.0]),
    of("b", Vec3, &[0.0, 0.0, 1.0]),
];

/// Every operation, in the editor's order.
pub const OPS: &[Op] = &[
    // Values.
    op("number", "A constant: `value` holds 1 to 4 numbers.", &[], Value, ""),
    op(
        "param",
        "An exposed number: `name` is shown on the material, `value` is the default (1 to 4 numbers). Params take the shader numbers p0, p1 in order.",
        &[],
        Value,
        "",
    ),
    Op {
        name: "input",
        doc: "A scene input, by `name` (position, normal, view, uv, pixel, color, roughness, metallic, emissive, time; post graphs: uv, pixel, color, resolution, time).",
        ports: &[],
        output: OpOutput::Scene,
        material: "",
        post: "",
    },
    op("time", "Seconds since the scene started.", &[], OpOutput::Is(Number), "in.time"),
    op(
        "uv",
        "Texture coordinates (with the material's tiling; post graphs: the screen, 0..1), times `scale` plus `offset`.",
        &[of("scale", Vec2, &[1.0, 1.0]), of("offset", Vec2, &[0.0, 0.0])],
        OpOutput::Is(Vec2),
        "(in.uv * {scale} + {offset})",
    ),
    op(
        "combine",
        "Four numbers made one vector (take parts with a link like \"c.xy\").",
        &[
            of("x", Number, &[0.0]),
            of("y", Number, &[0.0]),
            of("z", Number, &[0.0]),
            of("w", Number, &[1.0]),
        ],
        OpOutput::Is(Vec4),
        "vec4<f32>({x}, {y}, {z}, {w})",
    ),
    // Maths.
    op("add", "a + b.", AB, Same, "({a} + {b})"),
    op("subtract", "a − b.", AB, Same, "({a} - {b})"),
    op("multiply", "a × b.", AB1, Same, "({a} * {b})"),
    op("divide", "a ÷ b.", AB1, Same, "({a} / {b})"),
    op("power", "a to the power b.", AB1, Same, "pow({a}, {b})"),
    op("min", "The smaller of a and b.", AB, Same, "min({a}, {b})"),
    op("max", "The larger of a and b.", AB, Same, "max({a}, {b})"),
    op(
        "modulo",
        "The remainder of a ÷ b (always with b's sign).",
        &[any("a", &[0.0]), any("b", &[1.0])],
        Same,
        "({a} - {b} * floor({a} / {b}))",
    ),
    op("abs", "a without its sign.", A, Same, "abs({a})"),
    op("negate", "−a.", A, Same, "(-{a})"),
    op("one_minus", "1 − a.", A, Same, "(1.0 - {a})"),
    op("floor", "a rounded down.", A, Same, "floor({a})"),
    op("ceil", "a rounded up.", A, Same, "ceil({a})"),
    op("fract", "The part of a after the point.", A, Same, "fract({a})"),
    op("sqrt", "The square root of a.", A, Same, "sqrt({a})"),
    op("sin", "The sine of a (radians).", A, Same, "sin({a})"),
    op("cos", "The cosine of a (radians).", A, Same, "cos({a})"),
    op("saturate", "a kept within 0..1.", A, Same, "clamp({a}, {a} * 0.0, {a} * 0.0 + 1.0)"),
    op(
        "clamp",
        "x kept within min..max.",
        &[any("x", &[0.0]), any("min", &[0.0]), any("max", &[1.0])],
        Same,
        "clamp({x}, {min}, {max})",
    ),
    op(
        "step",
        "0 where x is below edge, else 1.",
        &[any("edge", &[0.5]), any("x", &[0.0])],
        Same,
        "step({edge}, {x})",
    ),
    op(
        "smoothstep",
        "0 at from, 1 at to, smooth in between.",
        &[any("from", &[0.0]), any("to", &[1.0]), any("x", &[0.0])],
        Same,
        "smoothstep({from}, {to}, {x})",
    ),
    op(
        "mix",
        "a when t is 0, b when t is 1, in between otherwise.",
        &[any("a", &[0.0]), any("b", &[1.0]), any("t", &[0.5])],
        Same,
        "mix({a}, {b}, {t})",
    ),
    op(
        "remap",
        "x moved from the range from_min..from_max to to_min..to_max.",
        &[
            any("x", &[0.0]),
            any("from_min", &[0.0]),
            any("from_max", &[1.0]),
            any("to_min", &[0.0]),
            any("to_max", &[1.0]),
        ],
        Same,
        "({to_min} + ({x} - {from_min}) / ({from_max} - {from_min}) * ({to_max} - {to_min}))",
    ),
    // Vectors.
    op("length", "How long a is.", A, OpOutput::Is(Number), "length({a})"),
    op(
        "distance",
        "How far a is from b.",
        AB,
        OpOutput::Is(Number),
        "distance({a}, {b})",
    ),
    op("dot", "The dot product of a and b.", V3AB, OpOutput::Is(Number), "dot({a}, {b})"),
    op("cross", "The cross product of a and b.", V3AB, OpOutput::Is(Vec3), "cross({a}, {b})"),
    op(
        "normalize",
        "a made 1 long.",
        &[of("a", Vec3, &[0.0, 0.0, 1.0])],
        OpOutput::Is(Vec3),
        "normalize({a})",
    ),
    op(
        "luminance",
        "How bright a colour looks (0..1 for 0..1 colours).",
        &[scene("color", Vec3, "in.color.rgb", "in.color")],
        OpOutput::Is(Number),
        "dot({color}, vec3<f32>(0.2126, 0.7152, 0.0722))",
    ),
    // Textures and patterns.
    Op {
        name: "texture",
        doc: "Material graphs: the material's base colour map at `uv` (untinted). Post graphs: the finished frame at `uv`.",
        ports: &[scene("uv", Vec2, "in.uv", "in.uv")],
        output: OpOutput::Is(Vec4),
        material: "base_map({uv})",
        post: "vec4<f32>(image({uv}), 1.0)",
    },
    op(
        "noise",
        "Smooth value noise in 0..1 at `p` × `scale` (material graphs: the world position, in metres; post graphs: the screen position, 0..1, so give it a scale like 10).",
        &[
            scene("p", Vec3, "in.position", "vec3<f32>(in.uv, 0.0)"),
            of("scale", Number, &[1.0]),
        ],
        OpOutput::Is(Number),
        "noise3({p} * {scale})",
    ),
    Op {
        name: "fresnel",
        doc: "Material graphs: 1 at the edges as seen from the camera, 0 face on; a higher `power` thins the rim.",
        ports: &[
            of("power", Number, &[5.0]),
            scene("normal", Vec3, "in.normal", ""),
        ],
        output: OpOutput::Is(Number),
        material: "pow(1.0 - clamp(abs(dot({normal}, in.view)), 0.0, 1.0), {power})",
        post: "",
    },
    op(
        "random",
        "A pseudo-random number in 0..1 from a: the same a always gives the same number (floor a moving value, like time × 24, for flicker).",
        &[of("a", Number, &[0.0])],
        OpOutput::Is(Number),
        "hash1({a})",
    ),
    op(
        "panner",
        "`uv` sliding by `speed` per second (or per `time`).",
        &[
            scene("uv", Vec2, "in.uv", "in.uv"),
            of("speed", Vec2, &[0.1, 0.0]),
            scene("time", Number, "in.time", "in.time"),
        ],
        OpOutput::Is(Vec2),
        "({uv} + {speed} * {time})",
    ),
];

/// The operation called `name`.
#[must_use]
pub fn op_named(name: &str) -> Option<&'static Op> {
    OPS.iter().find(|o| o.name == name)
}

impl Op {
    /// Its WGSL template in `kind` graphs, or `None` when it doesn't work
    /// there.
    #[must_use]
    pub fn code(&self, kind: GraphKind) -> Option<&'static str> {
        let code = match kind {
            GraphKind::Material => self.material,
            GraphKind::Post => self.post,
        };
        (!code.is_empty() || self.ports.is_empty()).then_some(code)
    }

    /// Whether it works in `kind` graphs.
    #[must_use]
    pub fn works_in(&self, kind: GraphKind) -> bool {
        self.code(kind).is_some()
    }
}

const MATERIAL_INPUTS: &[(&str, ValueType)] = &[
    ("position", Vec3),
    ("normal", Vec3),
    ("view", Vec3),
    ("uv", Vec2),
    ("pixel", Vec2),
    ("color", Vec4),
    ("roughness", Number),
    ("metallic", Number),
    ("emissive", Vec3),
    ("time", Number),
];

const POST_INPUTS: &[(&str, ValueType)] = &[
    ("uv", Vec2),
    ("pixel", Vec2),
    ("color", Vec3),
    ("resolution", Vec2),
    ("time", Number),
];

const MATERIAL_OUTPUTS: &[(&str, ValueType)] = &[
    ("color", Vec4),
    ("alpha", Number),
    ("normal", Vec3),
    ("roughness", Number),
    ("metallic", Number),
    ("emissive", Vec3),
    ("cutout", Number),
];

const POST_OUTPUTS: &[(&str, ValueType)] = &[("color", Vec3)];

/// The scene inputs `kind` graphs can read (`input` nodes), with their
/// types.
#[must_use]
pub fn inputs(kind: GraphKind) -> &'static [(&'static str, ValueType)] {
    match kind {
        GraphKind::Material => MATERIAL_INPUTS,
        GraphKind::Post => POST_INPUTS,
    }
}

/// The outputs `kind` graphs set, in the order they're applied: material
/// graphs `color`, `alpha` (the colour's alpha alone), `normal`,
/// `roughness`, `metallic`, `emissive` and `cutout` (pixels where it's
/// below 0.5 are cut out); post graphs `color`.
#[must_use]
pub fn outputs(kind: GraphKind) -> &'static [(&'static str, ValueType)] {
    match kind {
        GraphKind::Material => MATERIAL_OUTPUTS,
        GraphKind::Post => POST_OUTPUTS,
    }
}

/// Something wrong with a graph: the node it's about (if any) and what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphProblem {
    /// The node's id, when it's about one.
    pub node: Option<String>,
    /// What's wrong.
    pub message: String,
}

impl std::fmt::Display for GraphProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.node {
            Some(id) => write!(f, "node \"{id}\": {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

/// One of a graph's exposed numbers.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphParam {
    /// The name the material editor shows.
    pub name: String,
    /// The `param` node's id.
    pub node: String,
    /// The first shader number it takes (0..8: `p0.x` … `p1.w`).
    pub slot: usize,
    /// Its default numbers (1 to 4: how many slots it takes).
    pub default: Vec<f32>,
}

impl GraphParam {
    /// The shader numbers it takes, as written in WGSL and keyframe paths
    /// (`p0.x`, `p0.yzw`, `p1.x…p1.y` across both).
    #[must_use]
    pub fn slots_label(&self) -> String {
        let at = |k: usize| format!("p{}.{}", k / 4, ['x', 'y', 'z', 'w'][k % 4]);
        let last = self.slot + self.default.len() - 1;
        if self.default.len() == 1 {
            at(self.slot)
        } else if self.slot / 4 == last / 4 {
            let parts: String = (self.slot..=last)
                .map(|k| ['x', 'y', 'z', 'w'][k % 4])
                .collect();
            format!("p{}.{parts}", self.slot / 4)
        } else {
            format!("{}…{}", at(self.slot), at(last))
        }
    }
}

/// A graph compiled to WGSL.
#[derive(Debug, Clone, PartialEq)]
pub struct CompiledGraph {
    /// What it shapes.
    pub kind: ShaderKind,
    /// The custom shader (`fn material` or `fn post`).
    pub wgsl: String,
    /// The exposed numbers, in slot order.
    pub params: Vec<GraphParam>,
    /// The 1-based WGSL line of each node's `let`.
    lines: Vec<(u32, String)>,
}

impl CompiledGraph {
    /// The node whose code is on WGSL `line` (1-based).
    #[must_use]
    pub fn node_at_line(&self, line: u32) -> Option<&str> {
        self.lines
            .iter()
            .find(|(l, _)| *l == line)
            .map(|(_, id)| id.as_str())
    }

    /// The eight shader numbers with nothing set: the params' defaults,
    /// 0 elsewhere.
    #[must_use]
    pub fn defaults(&self) -> [f32; automata_renderer::SHADER_PARAMS] {
        let mut out = [0.0; automata_renderer::SHADER_PARAMS];
        for p in &self.params {
            for (i, v) in p.default.iter().enumerate() {
                if let Some(o) = out.get_mut(p.slot + i) {
                    *o = *v;
                }
            }
        }
        out
    }
}

/// Why a graph file didn't read: where in the text, and what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphReadError {
    /// 1-based line, when known.
    pub line: Option<u32>,
    /// 1-based column, when known.
    pub column: Option<u32>,
    /// What's wrong.
    pub message: String,
}

impl std::fmt::Display for GraphReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.line, self.column) {
            (Some(l), Some(c)) => write!(f, "{l}:{c}: {}", self.message),
            _ => f.write_str(&self.message),
        }
    }
}

fn ron_options() -> ron::Options {
    ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
}

impl ShaderGraph {
    /// An empty graph of `kind`.
    #[must_use]
    pub fn new(kind: GraphKind) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }

    /// The starting point of a new graph (Oberon's "New Shader Graph"): a
    /// material whose edges glow in a colour you can set, or a post effect
    /// that tints the frame.
    #[must_use]
    pub fn template(kind: GraphKind) -> Self {
        let mut g = Self::new(kind);
        match kind {
            GraphKind::Material => {
                g.nodes = vec![
                    GraphNode {
                        name: "Rim Colour".into(),
                        value: vec![0.25, 0.85, 1.0],
                        at: [0.0, 0.0],
                        ..GraphNode::new("rim_colour", "param")
                    },
                    GraphNode {
                        name: "Rim Brightness".into(),
                        value: vec![2.0],
                        at: [0.0, 120.0],
                        ..GraphNode::new("rim_brightness", "param")
                    },
                    GraphNode {
                        at: [0.0, 240.0],
                        ..GraphNode::new("rim", "fresnel").with("power", 3.0)
                    },
                    GraphNode {
                        at: [240.0, 60.0],
                        ..GraphNode::new("glow", "multiply")
                            .with("a", "rim_colour")
                            .with("b", "rim_brightness")
                    },
                    GraphNode {
                        at: [480.0, 120.0],
                        ..GraphNode::new("edge_glow", "multiply")
                            .with("a", "glow")
                            .with("b", "rim")
                    },
                ];
                g.output.insert("emissive".into(), "edge_glow".into());
            }
            GraphKind::Post => {
                g.nodes = vec![
                    GraphNode {
                        name: "Tint".into(),
                        value: vec![1.0, 0.9, 0.75],
                        ..GraphNode::new("tint", "param")
                    },
                    GraphNode {
                        at: [0.0, 120.0],
                        ..GraphNode::new("frame", "input")
                    }
                    .named("color"),
                    GraphNode {
                        at: [240.0, 60.0],
                        ..GraphNode::new("tinted", "multiply")
                            .with("a", "frame")
                            .with("b", "tint")
                    },
                ];
                g.output.insert("color".into(), "tinted".into());
            }
        }
        g
    }

    /// Reads a graph file's text.
    ///
    /// # Errors
    /// The text isn't a graph (with where).
    pub fn parse(text: &str) -> Result<Self, GraphReadError> {
        ron_options()
            .from_str(text)
            .map_err(|e: ron::error::SpannedError| GraphReadError {
                line: u32::try_from(e.position.line).ok(),
                column: u32::try_from(e.position.col).ok(),
                message: e.code.to_string(),
            })
    }

    /// The file's text, with a header.
    #[must_use]
    pub fn to_ron(&self) -> String {
        let config = ron::ser::PrettyConfig::new()
            .indentor("    ".into())
            .separate_tuple_members(false)
            .struct_names(false)
            // One node per line.
            .depth_limit(2)
            .extensions(ron::extensions::Extensions::IMPLICIT_SOME);
        let body = ron_options()
            .to_string_pretty(self, config)
            .unwrap_or_default();
        format!("{HEADER}{body}\n")
    }

    /// Writes the file (creating its folder).
    ///
    /// # Errors
    /// The file can't be written.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.to_ron())
    }

    /// The node with id `id`.
    #[must_use]
    pub fn node(&self, id: &str) -> Option<&GraphNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// The 1-based line of node `id` in `text` (a graph file's), for
    /// messages and editor diagnostics.
    #[must_use]
    pub fn line_of(text: &str, id: &str) -> Option<u32> {
        let wanted = format!("\"{id}\"");
        let i = text.lines().position(|l| {
            l.match_indices("id:").any(|(at, _)| {
                let before = l[..at].chars().next_back();
                !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
                    && l[at + 3..].trim_start().starts_with(&wanted)
            })
        })?;
        u32::try_from(i + 1).ok()
    }

    /// Compiles the graph to its custom shader, named `name` in the
    /// generated code's header.
    ///
    /// # Errors
    /// Everything wrong with it, by node.
    pub fn compile(&self, name: &str) -> Result<CompiledGraph, Vec<GraphProblem>> {
        Compiler::new(self).run(name)
    }

    /// Compiles the graph and runs the engine's checks on the result (the
    /// interface, naga's validation, the WebGL2 translation), so what
    /// passes loads everywhere.
    ///
    /// # Errors
    /// Everything wrong with it, by node where the problem is in one.
    pub fn check(&self, name: &str) -> Result<CompiledGraph, Vec<GraphProblem>> {
        let compiled = self.compile(name)?;
        match automata_renderer::check_shader(compiled.kind, name, &compiled.wgsl) {
            Ok(_) => Ok(compiled),
            Err(e) => {
                let node = e
                    .line
                    .and_then(|l| compiled.node_at_line(l))
                    .map(str::to_string);
                let message = if node.is_some() {
                    e.message
                } else {
                    format!("its code: {}", e.message)
                };
                Err(vec![GraphProblem { node, message }])
            }
        }
    }

    /// Everything wrong with it ([`Self::check`]), as sentences; empty
    /// when it loads.
    #[must_use]
    pub fn problems(&self) -> Vec<String> {
        self.check("graph")
            .err()
            .unwrap_or_default()
            .iter()
            .map(ToString::to_string)
            .collect()
    }
}

impl GraphNode {
    /// With `name` set (an `input` node's scene input, a `param`'s label).
    #[must_use]
    pub fn named(mut self, name: &str) -> Self {
        self.name = name.to_string();
        self
    }
}

/// Whether `id` can name a node.
#[must_use]
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A WGSL float literal for `v` (finite).
fn literal(v: f32) -> String {
    let s = format!("{v:?}");
    if v < 0.0 {
        format!("({s})")
    } else {
        s
    }
}

/// A WGSL value holding `values` (1 to 4 finite numbers).
fn vector_literal(values: &[f32]) -> Option<(String, ValueType)> {
    let ty = ValueType::of_width(values.len())?;
    if values.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let parts: Vec<String> = values.iter().map(|v| literal(*v)).collect();
    let code = if ty == Number {
        parts[0].clone()
    } else {
        format!("{}({})", ty.wgsl(), parts.join(", "))
    };
    Some((code, ty))
}

/// `code` (of type `from`) as `to`: numbers spread to every part, vectors
/// cut short or filled out (0, then 1 for alpha).
fn convert(code: &str, from: ValueType, to: ValueType) -> String {
    match (from, to) {
        _ if from == to => code.to_string(),
        (Number, _) => format!("{}({code})", to.wgsl()),
        (_, Number) => format!("({code}).x"),
        (_, Vec2) => format!("({code}).xy"),
        (Vec4, Vec3) => format!("({code}).xyz"),
        (Vec2, Vec3) => format!("vec3<f32>({code}, 0.0)"),
        (Vec2, Vec4) => format!("vec4<f32>({code}, 0.0, 1.0)"),
        (Vec3 | Vec4, Vec4) => format!("vec4<f32>({code}, 1.0)"),
        (Vec3, Vec3) => code.to_string(),
    }
}

/// The WGSL reading the shader numbers `slot..slot + width`.
fn param_code(slot: usize, width: usize) -> String {
    const PARTS: [char; 4] = ['x', 'y', 'z', 'w'];
    let last = slot + width - 1;
    if width == 4 && slot % 4 == 0 {
        return format!("in.p{}", slot / 4);
    }
    if slot / 4 == last / 4 {
        let parts: String = (slot..=last).map(|k| PARTS[k % 4]).collect();
        return format!("in.p{}.{parts}", slot / 4);
    }
    let parts: Vec<String> = (slot..=last)
        .map(|k| format!("in.p{}.{}", k / 4, PARTS[k % 4]))
        .collect();
    format!("vec{width}<f32>({})", parts.join(", "))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    New,
    Visiting,
    Done,
}

struct Compiler<'g> {
    graph: &'g ShaderGraph,
    index: BTreeMap<&'g str, usize>,
    problems: Vec<GraphProblem>,
    /// Each node's result type, once compiled (`None`: it had problems).
    types: Vec<Option<ValueType>>,
    params: Vec<GraphParam>,
}

impl<'g> Compiler<'g> {
    fn new(graph: &'g ShaderGraph) -> Self {
        Self {
            graph,
            index: BTreeMap::new(),
            problems: Vec::new(),
            types: vec![None; graph.nodes.len()],
            params: Vec::new(),
        }
    }

    fn problem(&mut self, node: Option<&str>, message: impl Into<String>) {
        self.problems.push(GraphProblem {
            node: node.map(str::to_string),
            message: message.into(),
        });
    }

    fn run(mut self, name: &str) -> Result<CompiledGraph, Vec<GraphProblem>> {
        if self.graph.nodes.len() > MAX_NODES {
            self.problem(None, format!("it has more than {MAX_NODES} nodes"));
            return Err(self.problems);
        }
        self.index_nodes();
        self.assign_params();
        let order = self.order();
        let mut body = String::new();
        let mut lines = Vec::new();
        // The header's lines come before the body's (counted below).
        let header = self.header(name);
        let first_line = u32::try_from(header.lines().count() + 3).unwrap_or(u32::MAX);
        for i in &order {
            if let Some(code) = self.node_code(*i) {
                let node = &self.graph.nodes[*i];
                let ty = self.types[*i].map_or("f32", ValueType::wgsl);
                let _ = writeln!(body, "    let node_{}: {ty} = {code};", node.id);
                let line = first_line + u32::try_from(lines.len()).unwrap_or(0);
                lines.push((line, node.id.clone()));
            }
        }
        let tail = self.output_code();
        if !self.problems.is_empty() {
            return Err(self.problems);
        }
        let kind = self.graph.kind.shader_kind();
        let wgsl = match self.graph.kind {
            GraphKind::Material => format!(
                "{header}fn material(in: MaterialInput) -> MaterialOutput {{\n    var out = material_defaults(in);\n{body}{tail}    return out;\n}}\n"
            ),
            GraphKind::Post => format!(
                "{header}fn post(in: PostInput) -> vec3<f32> {{\n    var out = in.color;\n{body}{tail}    return out;\n}}\n"
            ),
        };
        Ok(CompiledGraph {
            kind,
            wgsl,
            params: self.params,
            lines,
        })
    }

    /// The generated code's header comment (ends in a newline).
    fn header(&self, name: &str) -> String {
        let mut h = format!(
            "// Made from the shader graph {name}. Change the graph, not this: copy\n// it into a .wgsl file to keep working on it as code.\n"
        );
        for p in &self.params {
            let _ = writeln!(
                h,
                "//   {} = {}",
                p.slots_label(),
                p.name.replace('\n', " ")
            );
        }
        h
    }

    fn index_nodes(&mut self) {
        let graph = self.graph;
        for (i, node) in graph.nodes.iter().enumerate() {
            if !valid_id(&node.id) {
                let shown = node.id.replace('\n', " ");
                self.problem(
                    Some(&shown),
                    "a node's id needs letters, digits or _ only (up to 64)",
                );
            } else if self.index.insert(node.id.as_str(), i).is_some() {
                self.problem(Some(&node.id), "two nodes have this id");
            }
        }
    }

    fn assign_params(&mut self) {
        let graph = self.graph;
        let mut slot = 0;
        let mut names: Vec<&str> = Vec::new();
        for node in graph.nodes.iter().filter(|n| n.op == "param") {
            let width = node.value.len();
            if !(1..=4).contains(&width) || node.value.iter().any(|v| !v.is_finite()) {
                self.problem(
                    Some(&node.id),
                    "a param's value is its default: 1 to 4 numbers",
                );
                continue;
            }
            let label = if node.name.trim().is_empty() {
                node.id.as_str()
            } else {
                node.name.trim()
            };
            if names.contains(&label) {
                self.problem(Some(&node.id), format!("two params are called \"{label}\""));
            }
            names.push(label);
            if slot + width > automata_renderer::SHADER_PARAMS {
                self.problem(
                    Some(&node.id),
                    format!(
                        "the params need more than {} shader numbers",
                        automata_renderer::SHADER_PARAMS
                    ),
                );
                continue;
            }
            self.params.push(GraphParam {
                name: label.to_string(),
                node: node.id.clone(),
                slot,
                default: node.value.clone(),
            });
            slot += width;
        }
    }

    /// The node an input links to, and the parts it takes (`None`: all).
    fn split_link(link: &str) -> (&str, Option<&str>) {
        match link.split_once('.') {
            Some((id, parts)) => (id.trim(), Some(parts.trim())),
            None => (link.trim(), None),
        }
    }

    /// The nodes in an order where each comes after what it reads.
    fn order(&mut self) -> Vec<usize> {
        let mut marks = vec![Mark::New; self.graph.nodes.len()];
        let mut order = Vec::with_capacity(self.graph.nodes.len());
        for i in 0..self.graph.nodes.len() {
            self.visit(i, &mut marks, &mut order);
        }
        order
    }

    fn visit(&mut self, i: usize, marks: &mut [Mark], order: &mut Vec<usize>) {
        match marks[i] {
            Mark::Done => return,
            Mark::Visiting => {
                let id = self.graph.nodes[i].id.clone();
                self.problem(Some(&id), "its inputs lead back to it (a loop)");
                return;
            }
            Mark::New => {}
        }
        marks[i] = Mark::Visiting;
        let graph = self.graph;
        for input in graph.nodes[i].inputs.values() {
            if let Input::Link(link) = input {
                let (id, _) = Self::split_link(link);
                if let Some(&j) = self.index.get(id) {
                    self.visit(j, marks, order);
                }
            }
        }
        marks[i] = Mark::Done;
        order.push(i);
    }

    /// An input's WGSL and type; `Err(None)` when it reads a node that
    /// already has a problem (so it isn't reported twice).
    fn input_code(&self, input: &Input) -> Result<(String, ValueType), Option<String>> {
        match input {
            Input::Number(v) => {
                if v.is_finite() {
                    Ok((literal(*v), Number))
                } else {
                    Err(Some("a number isn't finite".into()))
                }
            }
            Input::Vector(values) => vector_literal(values)
                .ok_or_else(|| Some("a value needs 1 to 4 finite numbers".into())),
            Input::Link(link) => {
                let (id, parts) = Self::split_link(link);
                let Some(&j) = self.index.get(id) else {
                    return Err(Some(format!("links to \"{id}\", which isn't a node")));
                };
                let Some(ty) = self.types[j] else {
                    return Err(None);
                };
                let code = format!("node_{id}");
                let Some(parts) = parts else {
                    return Ok((code, ty));
                };
                let picked: Option<String> = parts
                    .chars()
                    .map(|c| match c {
                        'x' | 'r' => Some((0, 'x')),
                        'y' | 'g' => Some((1, 'y')),
                        'z' | 'b' => Some((2, 'z')),
                        'w' | 'a' => Some((3, 'w')),
                        _ => None,
                    })
                    .map(|p| p.filter(|(i, _)| *i < ty.width()).map(|(_, c)| c))
                    .collect();
                match (picked, ValueType::of_width(parts.len())) {
                    (Some(swizzle), Some(out)) => {
                        if ty == Number {
                            // A number's only part is itself.
                            Ok((convert(&code, Number, out), out))
                        } else {
                            Ok((format!("{code}.{swizzle}"), out))
                        }
                    }
                    _ => Err(Some(format!(
                        "\"{link}\" takes parts {id} doesn't have (it holds {} number{})",
                        ty.width(),
                        if ty.width() == 1 { "" } else { "s" }
                    ))),
                }
            }
        }
    }

    /// Node `i`'s expression (its type goes in `types`); `None` when it
    /// has problems (reported).
    fn node_code(&mut self, i: usize) -> Option<String> {
        let graph = self.graph;
        let node = &graph.nodes[i];
        let id = node.id.as_str();
        if !valid_id(id) {
            return None;
        }
        let Some(op) = op_named(&node.op) else {
            self.problem(Some(id), format!("there's no operation \"{}\"", node.op));
            return None;
        };
        let Some(template) = op.code(graph.kind) else {
            self.problem(
                Some(id),
                format!("{} works only in material graphs", op.name),
            );
            return None;
        };
        if let Some(bad) = node
            .inputs
            .keys()
            .find(|k| !op.ports.iter().any(|p| p.name == *k))
        {
            let names: Vec<&str> = op.ports.iter().map(|p| p.name).collect();
            let has = if names.is_empty() {
                "it has no inputs".to_string()
            } else {
                format!("its inputs: {}", names.join(", "))
            };
            self.problem(
                Some(id),
                format!("{} has no input \"{bad}\" ({has})", op.name),
            );
            return None;
        }
        let (code, ty) = match op.output {
            OpOutput::Value if op.name == "param" => {
                let p = self.params.iter().find(|p| p.node == id)?;
                let width = p.default.len();
                (param_code(p.slot, width), ValueType::of_width(width)?)
            }
            OpOutput::Value => {
                let Some(v) = vector_literal(&node.value) else {
                    self.problem(Some(id), "a number node's value is 1 to 4 finite numbers");
                    return None;
                };
                v
            }
            OpOutput::Scene => {
                let Some((_, ty)) = inputs(graph.kind).iter().find(|(n, _)| *n == node.name) else {
                    let names: Vec<&str> = inputs(graph.kind).iter().map(|(n, _)| *n).collect();
                    self.problem(
                        Some(id),
                        format!(
                            "\"{}\" isn't a scene input of {} graphs ({})",
                            node.name,
                            graph.kind.name(),
                            names.join(", ")
                        ),
                    );
                    return None;
                };
                (format!("in.{}", node.name), *ty)
            }
            OpOutput::Same | OpOutput::Is(_) => self.op_code(i, op, template)?,
        };
        self.types[i] = Some(ty);
        Some(code)
    }

    /// An operation's expression from its template.
    fn op_code(&mut self, i: usize, op: &Op, template: &str) -> Option<(String, ValueType)> {
        let graph = self.graph;
        let node = &graph.nodes[i];
        let mut args = Vec::with_capacity(op.ports.len());
        let mut failed = false;
        for port in op.ports {
            let arg = match node.inputs.get(port.name) {
                Some(input) => match self.input_code(input) {
                    Ok(a) => a,
                    Err(why) => {
                        if let Some(why) = why {
                            self.problem(Some(&node.id), format!("input \"{}\": {why}", port.name));
                        }
                        failed = true;
                        continue;
                    }
                },
                None => match port.default {
                    PortDefault::Value(v) => vector_literal(v)?,
                    PortDefault::Scene(material, post) => {
                        let code = match graph.kind {
                            GraphKind::Material => material,
                            GraphKind::Post => post,
                        };
                        let PortType::Is(ty) = port.ty else {
                            return None;
                        };
                        (code.to_string(), ty)
                    }
                },
            };
            args.push((port, arg));
        }
        if failed {
            return None;
        }
        let same = args
            .iter()
            .filter(|(p, _)| p.ty == PortType::Any)
            .map(|(_, (_, ty))| *ty)
            .max()
            .unwrap_or(Number);
        let mut code = template.to_string();
        for (port, (arg, ty)) in &args {
            let want = match port.ty {
                PortType::Any => same,
                PortType::Is(t) => t,
            };
            code = code.replace(&format!("{{{}}}", port.name), &convert(arg, *ty, want));
        }
        let ty = match op.output {
            OpOutput::Is(t) => t,
            _ => same,
        };
        Some((code, ty))
    }

    /// The statements setting the outputs.
    fn output_code(&mut self) -> String {
        let graph = self.graph;
        let kind = graph.kind;
        let mut out = String::new();
        for name in graph.output.keys() {
            if !outputs(kind).iter().any(|(n, _)| n == name) {
                let names: Vec<&str> = outputs(kind).iter().map(|(n, _)| *n).collect();
                self.problem(
                    None,
                    format!(
                        "{} graphs have no output \"{name}\" ({})",
                        kind.name(),
                        names.join(", ")
                    ),
                );
            }
        }
        for (name, ty) in outputs(kind) {
            let Some(input) = graph.output.get(*name) else {
                continue;
            };
            let (code, from) = match self.input_code(input) {
                Ok(c) => c,
                Err(why) => {
                    if let Some(why) = why {
                        self.problem(None, format!("output \"{name}\": {why}"));
                    }
                    continue;
                }
            };
            let code = convert(&code, from, *ty);
            let _ = match (kind, *name) {
                (GraphKind::Post, _) => writeln!(out, "    out = {code};"),
                (GraphKind::Material, "alpha") => writeln!(out, "    out.color.a = {code};"),
                (GraphKind::Material, "cutout") => {
                    writeln!(out, "    if {code} < 0.5 {{\n        discard;\n    }}")
                }
                (GraphKind::Material, field) => writeln!(out, "    out.{field} = {code};"),
            };
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checks(graph: &ShaderGraph) -> CompiledGraph {
        let compiled = graph.compile("test.shader.ron").expect("compiles");
        if let Err(e) = automata_renderer::check_shader(compiled.kind, "test", &compiled.wgsl) {
            panic!("{e}\n{}", compiled.wgsl);
        }
        compiled
    }

    #[test]
    fn the_templates_compile_and_pass_the_engine_checks() {
        for kind in [GraphKind::Material, GraphKind::Post] {
            let g = ShaderGraph::template(kind);
            let c = checks(&g);
            assert_eq!(c.kind, kind.shader_kind());
            let back = ShaderGraph::parse(&g.to_ron()).unwrap();
            assert_eq!(back, g, "{}", g.to_ron());
        }
        let c = ShaderGraph::template(GraphKind::Material)
            .compile("glow")
            .unwrap();
        assert_eq!(c.params.len(), 2);
        assert_eq!(c.params[0].slots_label(), "p0.xyz");
        assert_eq!(c.params[1].slots_label(), "p0.w");
        assert_eq!(c.defaults()[..4], [0.25, 0.85, 1.0, 2.0]);
        assert!(c.wgsl.contains("//   p0.xyz = Rim Colour"), "{}", c.wgsl);
    }

    #[test]
    fn every_operation_compiles_in_the_graphs_it_works_in() {
        for kind in [GraphKind::Material, GraphKind::Post] {
            let mut g = ShaderGraph::new(kind);
            let mut last = None;
            for op in OPS.iter().filter(|o| o.works_in(kind)) {
                let mut node = GraphNode::new(op.name, op.name);
                match op.name {
                    "number" | "param" => node.value = vec![0.5, 0.25],
                    "input" => node.name = "uv".into(),
                    _ => {}
                }
                // Feed the first port from the node before, to exercise
                // links and conversions.
                if let (Some(port), Some(prev)) = (op.ports.first(), &last) {
                    node.inputs
                        .insert(port.name.to_string(), Input::Link(String::clone(prev)));
                }
                last = Some(node.id.clone());
                g.nodes.push(node);
            }
            g.output.insert("color".into(), Input::Link(last.unwrap()));
            checks(&g);
        }
    }

    #[test]
    fn parts_conversions_and_outputs() {
        let text = r#"(
            kind: material,
            nodes: [
                (id: "tex", op: "texture"),
                (id: "tint", op: "param", name: "Tint", value: [1.0, 0.5, 0.25, 1.0]),
                (id: "speed", op: "param", name: "Speed", value: [2.0, 0.5]),
                (id: "cut", op: "param", name: "Cut", value: [0.4, 0.1]),
                (id: "flow", op: "panner", inputs: {"speed": "speed"}),
                (id: "n", op: "noise", inputs: {"p": "flow", "scale": 3}),
                (id: "lit", op: "multiply", inputs: {"a": "tex.rgb", "b": "tint"}),
                (id: "edge", op: "step", inputs: {"edge": "cut.x", "x": "n"}),
            ],
            output: {
                "color": "lit",
                "alpha": "tex.a",
                "emissive": [0.0, 0.1, 0.2],
                "roughness": 0.3,
                "cutout": "edge",
            },
        )"#;
        let g = ShaderGraph::parse(text).unwrap();
        let c = checks(&g);
        // Params past p0 straddle into p1.
        assert_eq!(c.params[1].slots_label(), "p1.xy");
        assert_eq!(c.params[2].slots_label(), "p1.zw");
        assert!(
            c.wgsl
                .contains("(vec4<f32>(node_tex.xyz, 1.0) * node_tint)"),
            "{}",
            c.wgsl
        );
        assert!(
            c.wgsl.contains("let node_tint: vec4<f32> = in.p0;"),
            "{}",
            c.wgsl
        );
        assert!(c.wgsl.contains("out.color.a = node_tex.w;"), "{}", c.wgsl);
        assert!(c.wgsl.contains("discard;"));
        assert!(c.wgsl.contains("in.p1.xy"), "{}", c.wgsl);
        // Each node's line is known.
        let line = c
            .wgsl
            .lines()
            .position(|l| l.contains("let node_edge"))
            .unwrap();
        assert_eq!(
            c.node_at_line(u32::try_from(line + 1).unwrap()),
            Some("edge")
        );
        assert_eq!(ShaderGraph::line_of(text, "edge"), Some(11));
    }

    #[test]
    fn a_param_straddling_p0_and_p1_reads_both() {
        let mut g = ShaderGraph::new(GraphKind::Post);
        g.nodes.push(GraphNode {
            value: vec![1.0, 2.0, 3.0],
            ..GraphNode::new("a", "param")
        });
        g.nodes.push(GraphNode {
            value: vec![4.0, 5.0, 6.0],
            ..GraphNode::new("b", "param")
        });
        g.output.insert("color".into(), "b".into());
        let c = checks(&g);
        assert_eq!(c.params[1].slots_label(), "p0.w…p1.y");
        assert!(
            c.wgsl.contains("vec3<f32>(in.p0.w, in.p1.x, in.p1.y)"),
            "{}",
            c.wgsl
        );
        assert_eq!(c.defaults()[..6], [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    }

    fn problems_of(text: &str) -> Vec<String> {
        ShaderGraph::parse(text).unwrap().problems()
    }

    #[test]
    fn problems_name_their_node() {
        let p = problems_of(
            r#"(kind: post, nodes: [
                (id: "a", op: "add", inputs: {"a": "b"}),
                (id: "b", op: "add", inputs: {"a": "a"}),
                (id: "c", op: "wobble"),
                (id: "d", op: "add", inputs: {"q": 1.0}),
                (id: "e", op: "fresnel"),
                (id: "f", op: "add", inputs: {"a": "zz"}),
                (id: "g", op: "input", name: "normal"),
                (id: "h", op: "number", value: [1.0, 2.0]),
                (id: "i", op: "add", inputs: {"a": "h.z"}),
                (id: "j", op: "param", value: []),
                (id: "j", op: "number", value: [1.0]),
                (id: "bad id", op: "time"),
            ], output: {"colour": "a"})"#,
        );
        let has = |s: &str| assert!(p.iter().any(|m| m.contains(s)), "{s} not in {p:#?}");
        has("node \"a\": its inputs lead back to it");
        has("node \"c\": there's no operation \"wobble\"");
        has("node \"d\": add has no input \"q\" (its inputs: a, b)");
        has("node \"e\": fresnel works only in material graphs");
        has("node \"f\": input \"a\": links to \"zz\", which isn't a node");
        has("node \"g\": \"normal\" isn't a scene input of post graphs");
        has("node \"i\": input \"a\": \"h.z\" takes parts h doesn't have (it holds 2 numbers)");
        has("node \"j\": a param's value is its default");
        has("node \"j\": two nodes have this id");
        has("node \"bad id\": a node's id needs letters");
        has("post graphs have no output \"colour\" (color)");
    }

    #[test]
    fn too_many_param_numbers_is_a_problem() {
        let mut g = ShaderGraph::new(GraphKind::Material);
        for i in 0..3 {
            g.nodes.push(GraphNode {
                value: vec![1.0; 4],
                ..GraphNode::new(format!("p{i}"), "param")
            });
        }
        let p = g.problems();
        assert_eq!(
            p,
            ["node \"p2\": the params need more than 8 shader numbers"]
        );
    }

    #[test]
    fn reading_errors_say_where() {
        let e = ShaderGraph::parse("(kind: material,\n nodes: [(id: \"a\", opp: \"add\")])")
            .unwrap_err();
        assert_eq!(e.line, Some(2));
        assert!(e.to_string().starts_with("2:"), "{e}");
        assert!(ShaderGraph::parse("(kind: sound)").is_err());
    }

    #[test]
    fn graph_paths() {
        assert!(is_shader_graph_path(Path::new("shaders/a.shader.ron")));
        assert!(is_shader_graph_path(Path::new("A.SHADER.RON")));
        assert!(!is_shader_graph_path(Path::new("a.ron")));
        assert!(!is_shader_graph_path(Path::new("a.wgsl")));
    }
}
