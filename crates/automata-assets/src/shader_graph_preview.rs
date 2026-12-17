//! Little pictures of what each node of a shader graph gives, worked out
//! on the CPU (so they need no GPU and are the same everywhere): material
//! graphs on a sphere seen from the front, post graphs on a test picture.
//! Oberon's Shader Graph editor shows one on every node, and the finished
//! look when there's no GPU for the real preview.
//!
//! The maths follows the WGSL the graph compiles to (the same conversions
//! between widths, the same noise), so a node's picture is what the shader
//! computes there, without the lighting.

use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};

use crate::shader_graph::{
    inputs, op_named, GraphKind, Input, Op, OpOutput, PortDefault, PortType, ShaderGraph, ValueType,
};
use crate::shader_graph_edit::split_link;

/// A value as the shader holds it: up to four numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Value {
    /// The numbers (unused ones 0).
    pub v: [f32; 4],
    /// Its type (how many numbers count).
    pub ty: ValueType,
}

impl Value {
    fn number(x: f32) -> Self {
        Self {
            v: [x, 0.0, 0.0, 0.0],
            ty: ValueType::Number,
        }
    }

    fn of(values: &[f32]) -> Option<Self> {
        let ty = ValueType::of_width(values.len())?;
        let mut v = [0.0; 4];
        v[..values.len()].copy_from_slice(values);
        Some(Self { v, ty })
    }

    fn v2(x: [f32; 2]) -> Self {
        Self {
            v: [x[0], x[1], 0.0, 0.0],
            ty: ValueType::Vec2,
        }
    }

    fn v3(x: [f32; 3]) -> Self {
        Self {
            v: [x[0], x[1], x[2], 0.0],
            ty: ValueType::Vec3,
        }
    }

    fn v4(x: [f32; 4]) -> Self {
        Self {
            v: x,
            ty: ValueType::Vec4,
        }
    }

    fn xyz(self) -> [f32; 3] {
        [self.v[0], self.v[1], self.v[2]]
    }

    /// As type `to`, by the compiler's rules: numbers spread to every
    /// part, vectors are cut short or filled out (0, then 1 for alpha).
    #[must_use]
    pub fn convert(self, to: ValueType) -> Self {
        use ValueType::{Number, Vec2, Vec3, Vec4};
        let v = self.v;
        let out = match (self.ty, to) {
            (a, b) if a == b => v,
            (Number, _) => [v[0]; 4],
            (_, Number) => [v[0], 0.0, 0.0, 0.0],
            (_, Vec2) | (Vec2, Vec3) => [v[0], v[1], 0.0, 0.0],
            (Vec4, Vec3) => [v[0], v[1], v[2], 0.0],
            (Vec2, Vec4) => [v[0], v[1], 0.0, 1.0],
            (Vec3 | Vec4, Vec4) => [v[0], v[1], v[2], 1.0],
            (Vec3, Vec3) => v,
        };
        let mut out = Self { v: out, ty: to };
        // Unused parts stay 0 so pictures don't show leftovers.
        for x in out.v.iter_mut().skip(to.width()) {
            *x = 0.0;
        }
        out
    }

    fn map(self, f: impl Fn(f32) -> f32) -> Self {
        let mut out = self;
        for x in out.v.iter_mut().take(self.ty.width()) {
            *x = f(*x);
        }
        out
    }

    fn zip(self, b: Self, f: impl Fn(f32, f32) -> f32) -> Self {
        let mut out = self;
        for (i, x) in out.v.iter_mut().take(self.ty.width()).enumerate() {
            *x = f(*x, b.v[i]);
        }
        out
    }

    fn zip3(self, b: Self, c: Self, f: impl Fn(f32, f32, f32) -> f32) -> Self {
        let mut out = self;
        for (i, x) in out.v.iter_mut().take(self.ty.width()).enumerate() {
            *x = f(*x, b.v[i], c.v[i]);
        }
        out
    }
}

/// What the shader is handed at one pixel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// World position (material graphs; metres).
    pub position: [f32; 3],
    /// Surface normal (unit length).
    pub normal: [f32; 3],
    /// Toward the camera (unit length).
    pub view: [f32; 3],
    /// Texture coordinates (post graphs: the screen, 0..1).
    pub uv: [f32; 2],
    /// Window position in pixels.
    pub pixel: [f32; 2],
    /// The standard surface's colour (post graphs: the frame's, alpha 1).
    pub color: [f32; 4],
    /// The standard surface's roughness.
    pub roughness: f32,
    /// The standard surface's metalness.
    pub metallic: f32,
    /// The standard surface's glow.
    pub emissive: [f32; 3],
    /// Seconds since the scene started.
    pub time: f32,
    /// The window size in pixels.
    pub resolution: [f32; 2],
}

/// A picture the base colour map (material graphs) is read from.
pub trait Texture {
    /// The (linear) colour at `uv`, wrapping around.
    fn sample(&self, uv: [f32; 2]) -> [f32; 4];
}

/// No texture: white, as the engine's default map is.
struct White;

impl Texture for White {
    fn sample(&self, _: [f32; 2]) -> [f32; 4] {
        [1.0; 4]
    }
}

fn srgb_to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> u8 {
    let c = if c.is_finite() {
        c.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    to_byte(s)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn to_byte(v: f32) -> u8 {
    let v = if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    };
    (v * 255.0 + 0.5) as u8
}

impl Texture for crate::Image {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    fn sample(&self, uv: [f32; 2]) -> [f32; 4] {
        if self.width == 0 || self.height == 0 {
            return [1.0; 4];
        }
        let wrap = |t: f32| t - t.floor();
        let x = ((wrap(uv[0]) * self.width as f32) as u32).min(self.width - 1);
        let y = ((wrap(uv[1]) * self.height as f32) as u32).min(self.height - 1);
        let i = ((y * self.width + x) * 4) as usize;
        match self.rgba.get(i..i + 4) {
            Some(p) => [
                srgb_to_linear(p[0]),
                srgb_to_linear(p[1]),
                srgb_to_linear(p[2]),
                f32::from(p[3]) / 255.0,
            ],
            None => [1.0; 4],
        }
    }
}

/// The test picture post graphs work on: sky, sun, hills and a checked
/// floor (linear colours).
#[must_use]
pub fn test_picture(uv: [f32; 2]) -> [f32; 3] {
    let [u, v] = [uv[0].clamp(0.0, 1.0), uv[1].clamp(0.0, 1.0)];
    let hill = 0.62 + 0.06 * (u * 7.0).sin() + 0.03 * (u * 17.0 + 1.0).sin();
    if v > hill {
        let checker = ((u * 8.0).floor() + (v * 12.0).floor()).rem_euclid(2.0);
        let depth = (v - hill) / (1.0 - hill).max(0.01);
        let base = if checker < 0.5 {
            [0.08, 0.2, 0.06]
        } else {
            [0.18, 0.36, 0.1]
        };
        return base.map(|c| c * (0.5 + 0.5 * depth));
    }
    let sun = ((u - 0.7).powi(2) + (v - 0.3).powi(2)).sqrt();
    if sun < 0.09 {
        return [1.0, 0.75, 0.35];
    }
    let t = v / hill;
    let sky = [0.12 + 0.5 * t, 0.25 + 0.45 * t, 0.65 + 0.2 * t];
    let halo = (1.0 - sun / 0.3).max(0.0).powi(2) * 0.4;
    [sky[0] + halo, sky[1] + halo * 0.7, sky[2] + halo * 0.3]
}

fn hash1(n: f32) -> f32 {
    let x = n.sin() * 43_758.545;
    x - x.floor()
}

/// The engine's `noise3`: smooth value noise in 0..1.
#[must_use]
#[allow(clippy::many_single_char_names)] // the WGSL's names
pub fn noise3(p: [f32; 3]) -> f32 {
    let i = p.map(f32::floor);
    let f = [p[0] - i[0], p[1] - i[1], p[2] - i[2]];
    let u = f.map(|f| f * f * (3.0 - 2.0 * f));
    let n = i[0] + i[1] * 57.0 + i[2] * 113.0;
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let a = mix(
        mix(hash1(n), hash1(n + 1.0), u[0]),
        mix(hash1(n + 57.0), hash1(n + 58.0), u[0]),
        u[1],
    );
    let b = mix(
        mix(hash1(n + 113.0), hash1(n + 114.0), u[0]),
        mix(hash1(n + 170.0), hash1(n + 171.0), u[0]),
        u[1],
    );
    mix(a, b, u[2])
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalize3(a: [f32; 3]) -> [f32; 3] {
    let len = dot3(a, a).sqrt();
    if len > 0.0 {
        a.map(|x| x / len)
    } else {
        [f32::NAN; 3]
    }
}

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The scene input `name` of `kind` graphs at `s`.
fn scene_input(kind: GraphKind, name: &str, s: &Sample) -> Option<Value> {
    Some(match (kind, name) {
        (GraphKind::Material, "position") => Value::v3(s.position),
        (GraphKind::Material, "normal") => Value::v3(s.normal),
        (GraphKind::Material, "view") => Value::v3(s.view),
        (_, "uv") => Value::v2(s.uv),
        (_, "pixel") => Value::v2(s.pixel),
        (GraphKind::Material, "color") => Value::v4(s.color),
        (GraphKind::Post, "color") => Value::v3([s.color[0], s.color[1], s.color[2]]),
        (GraphKind::Material, "roughness") => Value::number(s.roughness),
        (GraphKind::Material, "metallic") => Value::number(s.metallic),
        (GraphKind::Material, "emissive") => Value::v3(s.emissive),
        (GraphKind::Post, "resolution") => Value::v2(s.resolution),
        (_, "time") => Value::number(s.time),
        _ => return None,
    })
}

/// A port's scene default (the WGSL in [`PortDefault::Scene`]) at `s`.
fn scene_default(code: &str, s: &Sample) -> Option<Value> {
    Some(match code {
        "in.color.rgb" | "in.color" => Value::v3([s.color[0], s.color[1], s.color[2]]),
        "in.position" => Value::v3(s.position),
        "vec3<f32>(in.uv, 0.0)" => Value::v3([s.uv[0], s.uv[1], 0.0]),
        "in.uv" => Value::v2(s.uv),
        "in.time" => Value::number(s.time),
        "in.normal" => Value::v3(s.normal),
        "in.view" => Value::v3(s.view),
        _ => return None,
    })
}

/// A graph ready to run at many pixels: its nodes in an order where each
/// comes after what it reads.
struct Plan<'g> {
    graph: &'g ShaderGraph,
    index: BTreeMap<&'g str, usize>,
    order: Vec<usize>,
}

impl<'g> Plan<'g> {
    fn new(graph: &'g ShaderGraph) -> Self {
        let mut index = BTreeMap::new();
        for (i, n) in graph.nodes.iter().enumerate() {
            index.entry(n.id.as_str()).or_insert(i);
        }
        // 0 new, 1 visiting, 2 done.
        let mut marks = vec![0_u8; graph.nodes.len()];
        let mut order = Vec::with_capacity(graph.nodes.len());
        for start in 0..graph.nodes.len() {
            let mut stack = vec![(start, false)];
            while let Some((i, expanded)) = stack.pop() {
                if expanded {
                    marks[i] = 2;
                    order.push(i);
                    continue;
                }
                if marks[i] != 0 {
                    continue;
                }
                marks[i] = 1;
                stack.push((i, true));
                for input in graph.nodes[i].inputs.values() {
                    if let Input::Link(link) = input {
                        if let Some(&j) = index.get(split_link(link).0) {
                            if marks[j] == 0 {
                                stack.push((j, false));
                            }
                        }
                    }
                }
            }
        }
        Self {
            graph,
            index,
            order,
        }
    }

    /// What `input` reads, given the values so far.
    fn input(&self, input: &Input, vals: &[Option<Value>]) -> Option<Value> {
        match input {
            Input::Number(x) => x.is_finite().then(|| Value::number(*x)),
            Input::Vector(v) => Value::of(v).filter(|_| v.iter().all(|x| x.is_finite())),
            Input::Link(link) => {
                let (id, parts) = split_link(link);
                let value = (*vals.get(*self.index.get(id)?)?)?;
                let Some(parts) = parts else {
                    return Some(value);
                };
                let out = ValueType::of_width(parts.len())?;
                if value.ty == ValueType::Number {
                    return Some(value.convert(out));
                }
                let mut v = [0.0; 4];
                for (k, c) in parts.chars().enumerate() {
                    let i = match c {
                        'x' | 'r' => 0,
                        'y' | 'g' => 1,
                        'z' | 'b' => 2,
                        'w' | 'a' => 3,
                        _ => return None,
                    };
                    if i >= value.ty.width() {
                        return None;
                    }
                    v[k] = value.v[i];
                }
                Some(Value { v, ty: out })
            }
        }
    }

    /// Node `i`'s value at `s` (`None`: it has a problem).
    fn node(
        &self,
        i: usize,
        vals: &[Option<Value>],
        s: &Sample,
        tex: &dyn Texture,
    ) -> Option<Value> {
        let kind = self.graph.kind;
        let node = &self.graph.nodes[i];
        let op = op_named(&node.op)?;
        if !op.works_in(kind) {
            return None;
        }
        match op.output {
            OpOutput::Value => return Value::of(&node.value),
            OpOutput::Scene => return scene_input(kind, &node.name, s),
            OpOutput::Same | OpOutput::Is(_) => {}
        }
        let mut args = Vec::with_capacity(op.ports.len());
        for port in op.ports {
            let v = match node.inputs.get(port.name) {
                Some(input) => self.input(input, vals)?,
                None => match port.default {
                    PortDefault::Value(v) => Value::of(v)?,
                    PortDefault::Scene(material, post) => scene_default(
                        match kind {
                            GraphKind::Material => material,
                            GraphKind::Post => post,
                        },
                        s,
                    )?,
                },
            };
            args.push(v);
        }
        let same = op
            .ports
            .iter()
            .zip(&args)
            .filter(|(p, _)| p.ty == PortType::Any)
            .map(|(_, v)| v.ty)
            .max()
            .unwrap_or(ValueType::Number);
        for (port, v) in op.ports.iter().zip(args.iter_mut()) {
            let want = match port.ty {
                PortType::Any => same,
                PortType::Is(t) => t,
            };
            *v = v.convert(want);
        }
        run(op, &args, s, tex, kind)
    }

    /// Every node's value at `s`.
    fn run(&self, s: &Sample, tex: &dyn Texture, vals: &mut Vec<Option<Value>>) {
        vals.clear();
        vals.resize(self.graph.nodes.len(), None);
        for &i in &self.order {
            vals[i] = self.node(i, vals, s, tex);
        }
    }

    /// What output `name` is set to (`None`: left as the scene has it).
    fn output(&self, name: &str, vals: &[Option<Value>]) -> Option<Value> {
        let input = self.graph.output.get(name)?;
        let (_, ty) = crate::shader_graph::outputs(self.graph.kind)
            .iter()
            .find(|(n, _)| *n == name)?;
        Some(self.input(input, vals)?.convert(*ty))
    }
}

/// What operation `op` gives for `args` (already converted to its ports'
/// types).
#[allow(clippy::too_many_lines)] // one arm per operation
#[allow(clippy::many_single_char_names)] // the maths' names
fn run(op: &Op, a: &[Value], s: &Sample, tex: &dyn Texture, kind: GraphKind) -> Option<Value> {
    let arg = |i: usize| a.get(i).copied();
    let x = arg(0);
    Some(match op.name {
        "time" => Value::number(s.time),
        "uv" => {
            let (scale, offset) = (arg(0)?, arg(1)?);
            Value::v2([
                s.uv[0] * scale.v[0] + offset.v[0],
                s.uv[1] * scale.v[1] + offset.v[1],
            ])
        }
        "combine" => Value::v4([x?.v[0], arg(1)?.v[0], arg(2)?.v[0], arg(3)?.v[0]]),
        "add" => x?.zip(arg(1)?, |a, b| a + b),
        "subtract" => x?.zip(arg(1)?, |a, b| a - b),
        "multiply" => x?.zip(arg(1)?, |a, b| a * b),
        "divide" => x?.zip(arg(1)?, |a, b| a / b),
        "power" => x?.zip(arg(1)?, f32::powf),
        "min" => x?.zip(arg(1)?, f32::min),
        "max" => x?.zip(arg(1)?, f32::max),
        "modulo" => x?.zip(arg(1)?, |a, b| a - b * (a / b).floor()),
        "abs" => x?.map(f32::abs),
        "negate" => x?.map(|v| -v),
        "one_minus" => x?.map(|v| 1.0 - v),
        "floor" => x?.map(f32::floor),
        "ceil" => x?.map(f32::ceil),
        "fract" => x?.map(|v| v - v.floor()),
        "sqrt" => x?.map(f32::sqrt),
        "sin" => x?.map(f32::sin),
        "cos" => x?.map(f32::cos),
        "saturate" => x?.map(|v| v.clamp(0.0, 1.0)),
        "clamp" => x?.zip3(arg(1)?, arg(2)?, |v, lo, hi| v.max(lo).min(hi)),
        "step" => x?.zip(arg(1)?, |edge, v| if v < edge { 0.0 } else { 1.0 }),
        "smoothstep" => x?.zip3(arg(1)?, arg(2)?, smoothstep),
        "mix" => x?.zip3(arg(1)?, arg(2)?, |a, b, t| a + (b - a) * t),
        "remap" => {
            let (v, fmin, fmax, tmin, tmax) = (x?, arg(1)?, arg(2)?, arg(3)?, arg(4)?);
            let mut out = v;
            for i in 0..v.ty.width() {
                out.v[i] = tmin.v[i]
                    + (v.v[i] - fmin.v[i]) / (fmax.v[i] - fmin.v[i]) * (tmax.v[i] - tmin.v[i]);
            }
            out
        }
        "length" => {
            let v = x?;
            Value::number(v.v.iter().map(|c| c * c).sum::<f32>().sqrt())
        }
        "distance" => {
            let (p, q) = (x?, arg(1)?);
            Value::number(
                p.v.iter()
                    .zip(q.v)
                    .map(|(a, b)| (a - b) * (a - b))
                    .sum::<f32>()
                    .sqrt(),
            )
        }
        "dot" => Value::number(dot3(x?.xyz(), arg(1)?.xyz())),
        "cross" => {
            let (p, q) = (x?.xyz(), arg(1)?.xyz());
            Value::v3([
                p[1] * q[2] - p[2] * q[1],
                p[2] * q[0] - p[0] * q[2],
                p[0] * q[1] - p[1] * q[0],
            ])
        }
        "normalize" => Value::v3(normalize3(x?.xyz())),
        "luminance" => Value::number(dot3(x?.xyz(), [0.2126, 0.7152, 0.0722])),
        "texture" => {
            let uv = x?;
            let uv = [uv.v[0], uv.v[1]];
            match kind {
                GraphKind::Material => Value::v4(tex.sample(uv)),
                GraphKind::Post => {
                    let c = test_picture(uv);
                    Value::v4([c[0], c[1], c[2], 1.0])
                }
            }
        }
        "noise" => {
            let (p, scale) = (x?.xyz(), arg(1)?.v[0]);
            Value::number(noise3(p.map(|c| c * scale)))
        }
        "fresnel" => {
            let (power, n) = (x?.v[0], arg(1)?.xyz());
            Value::number((1.0 - dot3(n, s.view).abs().clamp(0.0, 1.0)).powf(power))
        }
        "random" => Value::number(hash1(x?.v[0])),
        "panner" => {
            let (uv, speed, time) = (x?, arg(1)?, arg(2)?.v[0]);
            Value::v2([uv.v[0] + speed.v[0] * time, uv.v[1] + speed.v[1] * time])
        }
        _ => return None,
    })
}

/// How a picture is made.
#[derive(Clone, Copy)]
pub struct PreviewSettings<'a> {
    /// Its width and height in pixels.
    pub size: u32,
    /// The scene time, in seconds.
    pub time: f32,
    /// The base colour map material graphs read (`None`: white).
    pub texture: Option<&'a dyn Texture>,
}

/// Every node's picture and the finished look, `size`×`size` RGBA each.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Previews {
    /// Width and height of each picture, in pixels.
    pub size: u32,
    /// Each node's picture (left out: the node has a problem).
    pub nodes: BTreeMap<String, Vec<u8>>,
    /// The finished look: material graphs lit by a light from the upper
    /// left, post graphs as the frame would show.
    pub result: Vec<u8>,
}

/// What a material graph's preview sphere hands the shader at pixel
/// `(px, py)` of a `size`-pixel picture (`None`: off the sphere).
#[allow(clippy::cast_precision_loss)]
#[allow(clippy::many_single_char_names)]
fn sphere_sample(px: u32, py: u32, size: u32, time: f32) -> Option<Sample> {
    let half = size as f32 / 2.0;
    let x = (px as f32 + 0.5 - half) / (half * 0.94);
    let y = (py as f32 + 0.5 - half) / (half * 0.94);
    let r2 = x * x + y * y;
    if r2 > 1.0 {
        return None;
    }
    let normal = [x, -y, (1.0 - r2).sqrt()];
    // The engine's sphere (v down from the top, u around from +z), turned
    // like the editors' previews so the seam is at the back.
    let u = (normal[0].atan2(normal[2]) / TAU + 0.5).rem_euclid(1.0);
    let v = normal[1].clamp(-1.0, 1.0).acos() / PI;
    let k = 256.0 / size as f32;
    Some(Sample {
        position: normal.map(|c| c * 0.85),
        normal,
        view: [0.0, 0.0, 1.0],
        uv: [u, v],
        pixel: [(px as f32 + 0.5) * k, (py as f32 + 0.5) * k],
        color: [0.8, 0.8, 0.8, 1.0],
        roughness: 0.5,
        metallic: 0.0,
        emissive: [0.0; 3],
        time,
        resolution: [256.0, 256.0],
    })
}

/// What a post graph is handed at pixel `(px, py)`.
#[allow(clippy::cast_precision_loss)]
fn screen_sample(px: u32, py: u32, size: u32, time: f32) -> Sample {
    let uv = [
        (px as f32 + 0.5) / size as f32,
        (py as f32 + 0.5) / size as f32,
    ];
    let c = test_picture(uv);
    Sample {
        position: [0.0; 3],
        normal: [0.0, 0.0, 1.0],
        view: [0.0, 0.0, 1.0],
        uv,
        pixel: [uv[0] * 256.0, uv[1] * 256.0],
        color: [c[0], c[1], c[2], 1.0],
        roughness: 0.5,
        metallic: 0.0,
        emissive: [0.0; 3],
        time,
        resolution: [256.0, 256.0],
    }
}

/// A node's value as a pixel: numbers and pairs as they are (grey, or red
/// and green), colours made sRGB.
fn pixel_of(v: Value) -> [u8; 4] {
    match v.ty {
        ValueType::Number => {
            let g = to_byte(v.v[0]);
            [g, g, g, 255]
        }
        ValueType::Vec2 => [to_byte(v.v[0]), to_byte(v.v[1]), 0, 255],
        ValueType::Vec3 | ValueType::Vec4 => [
            linear_to_srgb(v.v[0]),
            linear_to_srgb(v.v[1]),
            linear_to_srgb(v.v[2]),
            255,
        ],
    }
}

/// The finished material at a pixel, lit simply (linear RGB and alpha).
fn lit(plan: &Plan<'_>, vals: &[Option<Value>], s: &Sample) -> Option<([f32; 3], f32)> {
    let out = |name: &str| plan.output(name, vals);
    if out("cutout").is_some_and(|c| c.v[0] < 0.5) {
        return None;
    }
    let mut color = out("color").map_or(s.color, |c| c.v);
    if let Some(a) = out("alpha") {
        color[3] = a.v[0];
    }
    let n = out("normal").map_or(s.normal, |n| normalize3(n.xyz()));
    let n = if n.iter().all(|c| c.is_finite()) {
        n
    } else {
        s.normal
    };
    let emissive = out("emissive").map_or(s.emissive, Value::xyz);
    let light = normalize3([-0.6, 0.55, 0.6]);
    let diffuse = 0.35 + 0.9 * dot3(n, light).max(0.0);
    let rgb = [0, 1, 2].map(|i| color[i].clamp(0.0, 64.0) * diffuse + emissive[i].max(0.0));
    Some((rgb, color[3].clamp(0.0, 1.0)))
}

/// The pictures of `graph`'s nodes and its finished look.
#[must_use]
pub fn previews(graph: &ShaderGraph, settings: &PreviewSettings<'_>) -> Previews {
    let size = settings.size.clamp(1, 512);
    let plan = Plan::new(graph);
    let tex: &dyn Texture = settings.texture.unwrap_or(&White);
    let pixels = (size * size * 4) as usize;
    let mut nodes: Vec<Vec<u8>> = vec![vec![0; pixels]; graph.nodes.len()];
    let mut ok = vec![false; graph.nodes.len()];
    let mut result = vec![0; pixels];
    let background = [0.035_f32, 0.037, 0.042];
    let mut vals = Vec::new();
    for py in 0..size {
        for px in 0..size {
            let at = ((py * size + px) * 4) as usize;
            let sample = match graph.kind {
                GraphKind::Material => sphere_sample(px, py, size, settings.time),
                GraphKind::Post => Some(screen_sample(px, py, size, settings.time)),
            };
            let Some(s) = sample else {
                let bg = background.map(linear_to_srgb);
                result[at..at + 4].copy_from_slice(&[bg[0], bg[1], bg[2], 255]);
                continue;
            };
            plan.run(&s, tex, &mut vals);
            for (i, v) in vals.iter().enumerate() {
                if let Some(v) = v {
                    ok[i] = true;
                    nodes[i][at..at + 4].copy_from_slice(&pixel_of(*v));
                }
            }
            let rgb = match graph.kind {
                GraphKind::Material => match lit(&plan, &vals, &s) {
                    Some((rgb, a)) => [0, 1, 2].map(|i| rgb[i] * a + background[i] * (1.0 - a)),
                    None => background,
                },
                GraphKind::Post => plan
                    .output("color", &vals)
                    .map_or([s.color[0], s.color[1], s.color[2]], Value::xyz),
            };
            let c = rgb.map(linear_to_srgb);
            result[at..at + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    Previews {
        size,
        nodes: graph
            .nodes
            .iter()
            .zip(nodes)
            .zip(ok)
            .filter(|(_, ok)| *ok)
            .map(|((n, px), _)| (n.id.clone(), px))
            .collect(),
        result,
    }
}

/// Whether `graph`'s look changes over time (it reads the time, or pans
/// by it), so its previews need redrawing as it runs.
#[must_use]
pub fn animates(graph: &ShaderGraph) -> bool {
    graph.nodes.iter().any(|n| match n.op.as_str() {
        "time" => true,
        "input" => n.name == "time",
        "panner" => !n.inputs.contains_key("time"),
        _ => false,
    })
}

/// The value node `id` gives at the middle of the preview (for the
/// editor's tooltips and tests).
#[must_use]
pub fn value_at_centre(graph: &ShaderGraph, id: &str, time: f32) -> Option<Value> {
    let plan = Plan::new(graph);
    let s = match graph.kind {
        GraphKind::Material => sphere_sample(32, 32, 64, time)?,
        GraphKind::Post => screen_sample(32, 32, 64, time),
    };
    let mut vals = Vec::new();
    plan.run(&s, &White, &mut vals);
    let i = graph.nodes.iter().position(|n| n.id == id)?;
    vals[i]
}

/// Whether every scene input `kind` graphs read has a preview value
/// (checked by the tests against [`inputs`]).
#[must_use]
pub fn covers_inputs(kind: GraphKind) -> bool {
    let s = screen_sample(0, 0, 4, 0.0);
    inputs(kind)
        .iter()
        .all(|(name, ty)| scene_input(kind, name, &s).is_some_and(|v| v.ty == *ty))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shader_graph::{GraphNode, OPS};

    #[test]
    fn every_operation_and_scene_input_has_a_preview() {
        for kind in [GraphKind::Material, GraphKind::Post] {
            assert!(covers_inputs(kind), "{kind:?}");
            for op in OPS.iter().filter(|o| o.works_in(kind)) {
                let mut g = ShaderGraph::new(kind);
                let mut node = GraphNode::new("n", op.name);
                match op.name {
                    "number" | "param" => node.value = vec![0.5, 0.25],
                    "input" => node.name = "uv".into(),
                    _ => {}
                }
                g.nodes.push(node);
                let v = value_at_centre(&g, "n", 1.0);
                assert!(v.is_some(), "{} in {kind:?} graphs", op.name);
            }
        }
    }

    #[test]
    fn values_follow_the_compilers_widths_and_parts() {
        let text = r#"(
            kind: material,
            nodes: [
                (id: "c", op: "number", value: [0.2, 0.4, 0.6]),
                (id: "half", op: "multiply", inputs: {"a": "c", "b": 0.5}),
                (id: "g", op: "add", inputs: {"a": "c.g", "b": [1.0, 2.0]}),
                (id: "w", op: "combine", inputs: {"x": "c.b"}),
                (id: "r", op: "remap", inputs: {"x": 0.5, "to_min": 10.0, "to_max": 20.0}),
            ],
        )"#;
        let g = ShaderGraph::parse(text).unwrap();
        let v = |id| value_at_centre(&g, id, 0.0).unwrap();
        let half = v("half");
        assert_eq!(half.ty, ValueType::Vec3);
        assert!((half.v[2] - 0.3).abs() < 1e-6);
        // A number spreads to the widest input.
        let sum = v("g");
        assert_eq!(sum.ty, ValueType::Vec2);
        assert!((sum.v[0] - 1.4).abs() < 1e-6 && (sum.v[1] - 2.4).abs() < 1e-6);
        assert_eq!(v("w").v, [0.6, 0.0, 0.0, 1.0]);
        assert!((v("r").v[0] - 15.0).abs() < 1e-5);
    }

    #[test]
    fn the_noise_matches_the_engines_and_stays_in_range() {
        for i in 0..200 {
            #[allow(clippy::cast_precision_loss)]
            let t = i as f32 * 0.137;
            let n = noise3([t, t * 0.7, -t * 1.3]);
            assert!((0.0..=1.0).contains(&n), "{n}");
        }
        // At a lattice point it's the hash there.
        assert!((noise3([0.0; 3]) - hash1(0.0)).abs() < 1e-6);
    }

    #[test]
    fn pictures_show_each_node_and_the_lit_result() {
        let g = ShaderGraph::template(GraphKind::Material);
        let p = previews(
            &g,
            &PreviewSettings {
                size: 32,
                time: 0.0,
                texture: None,
            },
        );
        assert_eq!(p.size, 32);
        assert_eq!(p.nodes.len(), g.nodes.len());
        let at = |img: &[u8], x: u32, y: u32| {
            let i = ((y * 32 + x) * 4) as usize;
            [img[i], img[i + 1], img[i + 2], img[i + 3]]
        };
        // Off the sphere: see-through on nodes, the background in the result.
        assert_eq!(at(&p.nodes["rim"], 0, 0)[3], 0);
        assert_eq!(at(&p.result, 0, 0)[3], 255);
        // The rim is dark face on and bright at the edge.
        assert!(at(&p.nodes["rim"], 16, 16)[0] < 10);
        assert!(at(&p.nodes["rim"], 2, 16)[0] > 30);
        // The result glows blue at the edge.
        let edge = at(&p.result, 2, 16);
        assert!(edge[2] > edge[0], "{edge:?}");
        // A broken node has no picture.
        let mut broken = g.clone();
        broken.nodes[2].op = "teleport".into();
        let p = previews(
            &broken,
            &PreviewSettings {
                size: 8,
                time: 0.0,
                texture: None,
            },
        );
        assert!(!p.nodes.contains_key("rim"));
        assert!(
            !p.nodes.contains_key("edge_glow"),
            "it reads the broken one"
        );
        assert!(p.nodes.contains_key("glow"));
    }

    #[test]
    fn post_graphs_work_on_the_test_picture_and_cutouts_cut() {
        let g = ShaderGraph::template(GraphKind::Post);
        let p = previews(
            &g,
            &PreviewSettings {
                size: 16,
                time: 0.0,
                texture: None,
            },
        );
        assert_eq!(p.result.len(), 16 * 16 * 4);
        assert!(p.nodes.contains_key("frame"));
        let mut cut = ShaderGraph::new(GraphKind::Material);
        cut.output.insert("cutout".into(), Input::Number(0.0));
        let p = previews(
            &cut,
            &PreviewSettings {
                size: 8,
                time: 0.0,
                texture: None,
            },
        );
        // All cut away: the background shows through the middle.
        let i = ((4 * 8 + 4) * 4) as usize;
        let bg = [0.035_f32, 0.037, 0.042].map(linear_to_srgb);
        assert_eq!(&p.result[i..i + 3], &bg[..]);
        assert!(!animates(&g));
        assert!(animates(
            &ShaderGraph::parse(r#"(nodes: [(id: "t", op: "time")])"#).unwrap()
        ));
    }
}
