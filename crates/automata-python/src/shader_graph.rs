//! Shader graphs from Python: `at.ShaderGraph` builds, reads, checks and
//! saves `.shader.ron` files, and shows the WGSL they compile to.

use std::path::PathBuf;

use automata_assets::shader_graph::{
    is_shader_graph_path, op_named, GraphKind, GraphNode, Input, ShaderGraph, OPS,
};
use pyo3::exceptions::{PyOSError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyString};

fn kind_of(name: &str) -> PyResult<GraphKind> {
    match name {
        "material" => Ok(GraphKind::Material),
        "post" => Ok(GraphKind::Post),
        other => Err(PyValueError::new_err(format!(
            "a shader graph is \"material\" or \"post\", not {other:?}"
        ))),
    }
}

/// A Python value as a node input: a string links to a node (`"noise"`,
/// `"tint.rgb"`), a number or 1 to 4 numbers are values.
fn input_of(value: &Bound<'_, PyAny>, what: &str) -> PyResult<Input> {
    if let Ok(s) = value.cast::<PyString>() {
        return Ok(Input::Link(s.to_str()?.to_string()));
    }
    if let Ok(v) = value.extract::<f32>() {
        return Ok(Input::Number(v));
    }
    if let Ok(v) = value.extract::<Vec<f32>>() {
        if (1..=4).contains(&v.len()) {
            return Ok(Input::Vector(v));
        }
    }
    Err(PyValueError::new_err(format!(
        "{what}: give a node's id (\"noise\", \"tint.rgb\"), a number or 1 to 4 numbers"
    )))
}

fn numbers_of(value: &Bound<'_, PyAny>, what: &str) -> PyResult<Vec<f32>> {
    let v = match value.extract::<f32>() {
        Ok(n) => vec![n],
        Err(_) => value.extract::<Vec<f32>>().unwrap_or_default(),
    };
    if (1..=4).contains(&v.len()) && v.iter().all(|n| n.is_finite()) {
        Ok(v)
    } else {
        Err(PyValueError::new_err(format!(
            "{what} is a number or 1 to 4 numbers"
        )))
    }
}

/// A shader graph: nodes wired together that compile to a material shader
/// or a post effect. Save it as `<name>.shader.ron` and name it where a
/// `.wgsl` goes: a material file's `shader`, or a `PostShader`.
///
/// Each method adds a node (or sets an output) and returns the graph, so
/// calls chain. Node inputs are keyword arguments: a string links to
/// another node by id (or parts of one: `"tex.a"`, `"tint.rgb"`), a
/// number or tuple of 1 to 4 numbers is a value. Inputs left out take
/// their defaults. `ShaderGraph.ops()` lists the operations.
///
/// ```python
/// shield = (at.ShaderGraph("material")
///     .param("tint", (0.3, 0.8, 1.0), name="Tint")
///     .node("rim", "fresnel", power=2.5)
///     .node("flow", "panner", speed=(0.0, 0.4))
///     .node("bands", "noise", p="flow", scale=6.0)
///     .node("glow", "multiply", a="tint", b="rim")
///     .output("emissive", "glow"))
/// shield.save("shaders/shield.shader.ron")
/// print(shield.wgsl())
/// ```
#[pyclass(name = "ShaderGraph", module = "automata._core")]
#[derive(Debug, Clone, Default)]
pub struct PyShaderGraph {
    inner: ShaderGraph,
}

impl PyShaderGraph {
    fn push(&mut self, node: GraphNode) -> PyResult<()> {
        if self.inner.node(&node.id).is_some() {
            return Err(PyValueError::new_err(format!(
                "the graph already has a node {:?}",
                node.id
            )));
        }
        if !automata_assets::shader_graph::valid_id(&node.id) {
            return Err(PyValueError::new_err(format!(
                "{:?}: a node's id is letters, digits and _ (up to 64)",
                node.id
            )));
        }
        self.inner.nodes.push(node);
        Ok(())
    }
}

#[pymethods]
impl PyShaderGraph {
    /// An empty graph: `"material"` (a surface) or `"post"` (the frame).
    #[new]
    #[pyo3(signature = (kind="material"))]
    fn new(kind: &str) -> PyResult<Self> {
        Ok(Self {
            inner: ShaderGraph::new(kind_of(kind)?),
        })
    }

    /// The starting graph Oberon makes: a material whose edges glow, or a
    /// post effect that tints the frame.
    #[staticmethod]
    #[pyo3(signature = (kind="material"))]
    fn template(kind: &str) -> PyResult<Self> {
        Ok(Self {
            inner: ShaderGraph::template(kind_of(kind)?),
        })
    }

    /// Reads a `.shader.ron` file.
    #[staticmethod]
    #[allow(clippy::needless_pass_by_value)] // pyo3 converts paths into owned values
    fn load(path: PathBuf) -> PyResult<Self> {
        let text = std::fs::read_to_string(&path)
            .map_err(|e| PyOSError::new_err(format!("{}: {e}", path.display())))?;
        let inner = ShaderGraph::parse(&text).map_err(|e| {
            PyValueError::new_err(format!("{} isn't a shader graph: {e}", path.display()))
        })?;
        Ok(Self { inner })
    }

    /// The operation names nodes can run (`kind`: just those working in
    /// `"material"` or `"post"` graphs).
    #[staticmethod]
    #[pyo3(signature = (kind=None))]
    fn ops(kind: Option<&str>) -> PyResult<Vec<&'static str>> {
        let kind = kind.map(kind_of).transpose()?;
        Ok(OPS
            .iter()
            .filter(|o| kind.is_none_or(|k| o.works_in(k)))
            .map(|o| o.name)
            .collect())
    }

    /// What operation `op` does, and its inputs with their defaults.
    #[staticmethod]
    fn describe(op: &str) -> PyResult<String> {
        let o = op_named(op).ok_or_else(|| unknown_op(op))?;
        let ports: Vec<String> = o.ports.iter().map(|p| p.name.to_string()).collect();
        Ok(if ports.is_empty() {
            format!("{}: {}", o.name, o.doc)
        } else {
            format!("{}({}): {}", o.name, ports.join(", "), o.doc)
        })
    }

    /// Adds node `id` running `op`; keyword arguments feed its inputs.
    /// `at` places it on the editor's canvas.
    #[pyo3(signature = (id, op, at=None, **inputs))]
    fn node<'py>(
        mut slf: PyRefMut<'py, Self>,
        id: &str,
        op: &str,
        at: Option<(f32, f32)>,
        inputs: Option<&Bound<'py, PyDict>>,
    ) -> PyResult<PyRefMut<'py, Self>> {
        let o = op_named(op).ok_or_else(|| unknown_op(op))?;
        if matches!(op, "param" | "number" | "input") {
            return Err(PyValueError::new_err(format!("use .{op}() for {op} nodes")));
        }
        let mut node = GraphNode::new(id, op);
        if let Some(inputs) = inputs {
            for (k, v) in inputs.iter() {
                let port: String = k.extract()?;
                if !o.ports.iter().any(|p| p.name == port) {
                    let names: Vec<&str> = o.ports.iter().map(|p| p.name).collect();
                    return Err(PyValueError::new_err(format!(
                        "{op} has no input {port:?} (its inputs: {})",
                        names.join(", ")
                    )));
                }
                let input = input_of(&v, &format!("{id}.{port}"))?;
                node.inputs.insert(port, input);
            }
        }
        if let Some((x, y)) = at {
            node.at = [x, y];
        }
        slf.push(node)?;
        Ok(slf)
    }

    /// Adds an exposed number `id`: `default` is 1 to 4 numbers (a colour
    /// is 3 or 4), `name` the label the material editor shows (the id when
    /// omitted). Params take the shader numbers p0, p1 in the order added.
    #[pyo3(signature = (id, default, name="", at=None))]
    fn param<'py>(
        mut slf: PyRefMut<'py, Self>,
        id: &str,
        default: &Bound<'py, PyAny>,
        name: &str,
        at: Option<(f32, f32)>,
    ) -> PyResult<PyRefMut<'py, Self>> {
        let value = numbers_of(default, &format!("param {id:?}'s default"))?;
        let mut node = GraphNode::new(id, "param").named(name);
        node.value = value;
        node.at = at.map_or([0.0; 2], |(x, y)| [x, y]);
        slf.push(node)?;
        Ok(slf)
    }

    /// Adds a constant `id`: a number or 1 to 4 numbers.
    #[pyo3(signature = (id, value, at=None))]
    fn number<'py>(
        mut slf: PyRefMut<'py, Self>,
        id: &str,
        value: &Bound<'py, PyAny>,
        at: Option<(f32, f32)>,
    ) -> PyResult<PyRefMut<'py, Self>> {
        let value = numbers_of(value, &format!("number {id:?}"))?;
        let mut node = GraphNode::new(id, "number");
        node.value = value;
        node.at = at.map_or([0.0; 2], |(x, y)| [x, y]);
        slf.push(node)?;
        Ok(slf)
    }

    /// Adds a scene input `id` reading `name` (`"normal"`, `"uv"`,
    /// `"color"`, `"time"`…).
    #[pyo3(signature = (id, name, at=None))]
    fn input<'py>(
        mut slf: PyRefMut<'py, Self>,
        id: &str,
        name: &str,
        at: Option<(f32, f32)>,
    ) -> PyResult<PyRefMut<'py, Self>> {
        let kind = slf.inner.kind;
        let names = automata_assets::shader_graph::inputs(kind);
        if !names.iter().any(|(n, _)| *n == name) {
            let all: Vec<&str> = names.iter().map(|(n, _)| *n).collect();
            return Err(PyValueError::new_err(format!(
                "{name:?} isn't a scene input of {} graphs ({})",
                kind.name(),
                all.join(", ")
            )));
        }
        let mut node = GraphNode::new(id, "input").named(name);
        node.at = at.map_or([0.0; 2], |(x, y)| [x, y]);
        slf.push(node)?;
        Ok(slf)
    }

    /// Sets output `name` (material graphs: color, alpha, normal,
    /// roughness, metallic, emissive, cutout; post graphs: color) from a
    /// node or a value.
    fn output<'py>(
        mut slf: PyRefMut<'py, Self>,
        name: &str,
        value: &Bound<'py, PyAny>,
    ) -> PyResult<PyRefMut<'py, Self>> {
        let kind = slf.inner.kind;
        let outs = automata_assets::shader_graph::outputs(kind);
        if !outs.iter().any(|(n, _)| *n == name) {
            let all: Vec<&str> = outs.iter().map(|(n, _)| *n).collect();
            return Err(PyValueError::new_err(format!(
                "{} graphs have no output {name:?} ({})",
                kind.name(),
                all.join(", ")
            )));
        }
        let input = input_of(value, &format!("output {name:?}"))?;
        slf.inner.output.insert(name.to_string(), input);
        Ok(slf)
    }

    /// Boxes nodes (by id) under a title on the editor's canvas. Groups
    /// only tidy the canvas: they don't change the shader. Raises
    /// `ValueError` for an unknown id.
    #[allow(clippy::needless_pass_by_value)] // pyo3 hands lists over owned
    fn group<'py>(
        mut slf: PyRefMut<'py, Self>,
        title: &str,
        nodes: Vec<String>,
    ) -> PyResult<PyRefMut<'py, Self>> {
        if let Some(id) = nodes.iter().find(|id| slf.inner.node(id).is_none()) {
            return Err(PyValueError::new_err(format!("no node {id:?} to group")));
        }
        slf.inner.group_nodes(&nodes, title);
        Ok(slf)
    }

    /// A note on the editor's canvas at `at`.
    #[pyo3(signature = (text, at=(0.0, 0.0)))]
    fn comment<'py>(
        mut slf: PyRefMut<'py, Self>,
        text: &str,
        at: (f32, f32),
    ) -> PyRefMut<'py, Self> {
        slf.inner.add_comment(text, [at.0, at.1]);
        slf
    }

    /// Lays the nodes out in columns, each left of what reads it (like
    /// the editor's Tidy), so a graph built without places reads well.
    fn tidy(mut slf: PyRefMut<'_, Self>) -> PyRefMut<'_, Self> {
        slf.inner.tidy();
        slf
    }

    /// Its groups as `(title, node ids)`.
    #[getter]
    fn groups(&self) -> Vec<(String, Vec<String>)> {
        self.inner
            .groups
            .iter()
            .map(|g| (g.title.clone(), g.nodes.clone()))
            .collect()
    }

    /// Its comments as `(text, (x, y))`.
    #[getter]
    fn comments(&self) -> Vec<(String, (f32, f32))> {
        self.inner
            .comments
            .iter()
            .map(|c| (c.text.clone(), (c.at[0], c.at[1])))
            .collect()
    }

    /// `"material"` or `"post"`.
    #[getter]
    fn kind(&self) -> &'static str {
        self.inner.kind.name()
    }

    /// Its nodes as `(id, op)` pairs.
    #[getter]
    fn nodes(&self) -> Vec<(String, String)> {
        self.inner
            .nodes
            .iter()
            .map(|n| (n.id.clone(), n.op.clone()))
            .collect()
    }

    /// Its exposed numbers as `(name, slots, default)`: `slots` is where
    /// they go (`"p0.xyz"`, `"p0.w"`), which is also how to key them
    /// (`material.p0.w`). Empty while the graph has problems.
    #[getter]
    fn params(&self) -> Vec<(String, String, Vec<f32>)> {
        self.inner
            .compile("graph")
            .map(|c| {
                c.params
                    .iter()
                    .map(|p| (p.name.clone(), p.slots_label(), p.default.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The eight shader numbers it runs with when a material sets none
    /// (its params' defaults).
    fn defaults(&self) -> Vec<f32> {
        self.inner.compile("graph").map_or_else(
            |_| vec![0.0; automata_renderer::SHADER_PARAMS],
            |c| c.defaults().to_vec(),
        )
    }

    /// The WGSL it compiles to (`name` goes in the header comment).
    /// Raises `ValueError` listing its problems when it doesn't.
    #[pyo3(signature = (name="graph"))]
    fn wgsl(&self, name: &str) -> PyResult<String> {
        self.inner.check(name).map(|c| c.wgsl).map_err(|problems| {
            let lines: Vec<String> = problems.iter().map(ToString::to_string).collect();
            PyValueError::new_err(lines.join("\n"))
        })
    }

    /// What's wrong with it (by node), including the engine's checks on
    /// the code it makes; empty when it loads.
    fn problems(&self) -> Vec<String> {
        self.inner.problems()
    }

    /// Writes the graph to `path` (a `.shader.ron` file; folders are made).
    #[allow(clippy::needless_pass_by_value)] // pyo3 converts paths into owned values
    fn save(&self, path: PathBuf) -> PyResult<()> {
        if !is_shader_graph_path(&path) {
            return Err(PyValueError::new_err(format!(
                "{}: a shader graph's file name ends in .shader.ron",
                path.display()
            )));
        }
        self.inner
            .save(&path)
            .map_err(|e| PyOSError::new_err(format!("{}: {e}", path.display())))
    }

    /// The file's text (what `save` writes).
    fn to_ron(&self) -> String {
        self.inner.to_ron()
    }

    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other
            .cast::<Self>()
            .is_ok_and(|o| o.borrow().inner == self.inner)
    }

    fn __repr__(&self) -> String {
        format!(
            "ShaderGraph({}, {} nodes)",
            self.inner.kind.name(),
            self.inner.nodes.len()
        )
    }
}

fn unknown_op(op: &str) -> PyErr {
    let names: Vec<&str> = OPS.iter().map(|o| o.name).collect();
    PyValueError::new_err(format!(
        "there's no operation {op:?}; use one of: {}",
        names.join(", ")
    ))
}
