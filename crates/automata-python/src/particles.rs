//! `at.ParticleEmitter`: the particle emitter component for Python.

use automata_scene::{blend_label, ParticleEmitter, ParticleField};
use pyo3::exceptions::{PyAttributeError, PyKeyError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyList, PyTuple};

/// Makes particles: fire, smoke, sparks, dust, splashes, magic, motes.
///
/// Start from a preset and change what you like, or set fields from
/// scratch (any field below, by keyword):
///
/// ```python
/// fire = at.ParticleEmitter.preset("fire")
/// embers = at.ParticleEmitter.preset("sparks", rate=6.0, one_shot=False)
/// mist = at.ParticleEmitter(rate=4, sprite="puff", lit=True, size=(1, 3),
///                           color=(1, 1, 1, 0.3), color_end=(1, 1, 1, 0))
/// scene.add(at.Entity("campfire").add(at.Transform()).add(fire))
/// ```
///
/// Fields: `emitting`, `rate` (per second), `burst` (at start),
/// `duration` (s, 0 = forever), `one_shot` (despawn when done),
/// `max_particles`, `lifetime` (min, max s), `shape` ("point", "sphere",
/// "box", "cone"), `shape_size` (radius or half extents, m), `cone_angle`
/// (degrees from up), `speed` (min, max m/s), `gravity` (m/s² down;
/// negative rises), `drag`, `size` (at birth, at death, m), `size_spread`,
/// `color` and `color_end` (RGBA; over 1 glows), `fade_in` and `fade_out`
/// (shares of life), `spin` (rad/s), `stretch` (s of travel), `blend`
/// ("alpha", "additive"), `lit`, `soft` (m), `sprite` ("dot", "spark",
/// "star", "flame", "puff"), `texture` (image file), `sheet` (columns,
/// rows), `world_space`, `follow_camera` (fill the air around the camera:
/// the emitter's box repeats through space, for dust motes or snow).
///
/// Over a particle's life: `size_curve`, `opacity_curve` and `speed_curve`
/// (lists of `(time, value)` keys, time 0..1), `gradient` (`(time, (r, g,
/// b, a))` keys), `sheet_fps` (frames a second, 0 = once over its life),
/// `sheet_random`. Forces: `wind` (how much the Environment's wind pushes),
/// `turbulence` (m/s²) and `turbulence_scale` (m), `vortex`, `attract`.
/// Collisions: `collision` ("none", "bounce", "die", "stick"), `bounce`,
/// `friction`, `floor` (world Y, or None for colliders only).
/// `sub_emitters`: a list of dicts with `on` ("birth", "death",
/// "collision"), `effect` (a preset or `.particles` file), `count`,
/// `chance`, `align`. Trails: `trail` (s), `trail_width`, `ribbon`. `mesh`
/// ("cube", "sphere" or a model file). Light: `lights` (how many particles
/// light their surroundings), `light_intensity`, `light_range` (m).
/// Performance: `simulation` ("auto", "cpu", "gpu": big emitters run on
/// the GPU where they can), `lod_distance` (m; fewer particles past it),
/// `cull_distance` (m; none past it).
///
/// ```python
/// rockets = at.ParticleEmitter.preset("fireworks")
/// sparks = at.ParticleEmitter.preset("sparks", collision="bounce", lights=4,
///     sub_emitters=[{"on": "collision", "effect": "smoke", "chance": 0.2}])
/// ```
#[pyclass(name = "ParticleEmitter", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyParticleEmitter {
    inner: ParticleEmitter,
}

/// A Python value as a [`ParticleField`]: lists and tuples of numbers
/// become `Numbers`, other lists `List`s (curve and gradient keys,
/// sub-emitters), dicts `Map`s (one sub-emitter).
fn field_value(v: &Bound<'_, PyAny>) -> PyResult<ParticleField> {
    if let Ok(b) = v.cast::<PyBool>() {
        return Ok(ParticleField::Bool(b.is_true()));
    }
    if v.is_none() {
        return Ok(ParticleField::Text(String::new()));
    }
    if let Ok(s) = v.extract::<String>() {
        return Ok(ParticleField::Text(s));
    }
    if let Ok(x) = v.extract::<f32>() {
        return Ok(ParticleField::Number(x));
    }
    if let Ok(xs) = v.extract::<Vec<f32>>() {
        return Ok(ParticleField::Numbers(xs));
    }
    if let Ok(d) = v.cast::<PyDict>() {
        return d
            .iter()
            .map(|(k, v)| Ok((k.extract::<String>()?, field_value(&v)?)))
            .collect::<PyResult<_>>()
            .map(ParticleField::Map);
    }
    if v.cast::<PyList>().is_ok() || v.cast::<PyTuple>().is_ok() {
        return v
            .try_iter()?
            .map(|item| field_value(&item?))
            .collect::<PyResult<_>>()
            .map(ParticleField::List);
    }
    Err(PyTypeError::new_err(format!(
        "expected a number, tuple, list, dict, bool or name, got {}",
        v.get_type().name()?
    )))
}

/// Fields (and sub-emitter keys) that hold whole numbers.
const COUNTS: [&str; 5] = ["burst", "max_particles", "lights", "sheet", "count"];

/// A [`ParticleField`] as Python reads it: tuples for numbers and keys,
/// lists for lists of keys and sub-emitters, dicts for one sub-emitter;
/// counts as ints and no `floor` as None.
fn py_value(py: Python<'_>, name: &str, value: &ParticleField) -> PyResult<Py<PyAny>> {
    let whole = COUNTS.contains(&name);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // counts
    let int = |x: f32| x as u32;
    Ok(match value {
        ParticleField::Bool(b) => b.into_pyobject(py)?.to_owned().into_any().unbind(),
        ParticleField::Number(x) if whole => int(*x).into_pyobject(py)?.into_any().unbind(),
        ParticleField::Number(x) => x.into_pyobject(py)?.into_any().unbind(),
        ParticleField::Numbers(xs) if whole => PyTuple::new(py, xs.iter().map(|&x| int(x)))?
            .into_any()
            .unbind(),
        ParticleField::Numbers(xs) => PyTuple::new(py, xs)?.into_any().unbind(),
        ParticleField::Text(t) if t.is_empty() && name == "floor" => py.None(),
        ParticleField::Text(t) => t.into_pyobject(py)?.into_any().unbind(),
        ParticleField::List(items) => {
            let items = items
                .iter()
                .map(|item| {
                    // Curve and gradient keys read as tuples.
                    if let ParticleField::List(pair) = item {
                        let pair = pair
                            .iter()
                            .map(|x| py_value(py, name, x))
                            .collect::<PyResult<Vec<_>>>()?;
                        return Ok(PyTuple::new(py, pair)?.into_any().unbind());
                    }
                    py_value(py, name, item)
                })
                .collect::<PyResult<Vec<_>>>()?;
            PyList::new(py, items)?.into_any().unbind()
        }
        ParticleField::Map(pairs) => {
            let d = PyDict::new(py);
            for (k, v) in pairs {
                d.set_item(k, py_value(py, k, v)?)?;
            }
            d.into_any().unbind()
        }
    })
}

/// Sets field `name` of `e` from a Python value.
fn set_field(e: &mut ParticleEmitter, name: &str, v: &Bound<'_, PyAny>) -> PyResult<()> {
    if !ParticleEmitter::FIELDS.contains(&name) {
        return Err(PyKeyError::new_err(format!(
            "ParticleEmitter has no field {name:?}"
        )));
    }
    e.set_field(name, &field_value(v)?)
        .map_err(PyValueError::new_err)
}

fn apply(e: &mut ParticleEmitter, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
    if let Some(kwargs) = kwargs {
        for (k, v) in kwargs.iter() {
            set_field(e, &k.extract::<String>()?, &v)?;
        }
    }
    Ok(())
}

#[pymethods]
impl PyParticleEmitter {
    /// An emitter with the given fields (the rest default: 20 white dots a
    /// second rising in a 25° cone).
    #[new]
    #[pyo3(signature = (**fields))]
    fn new(fields: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        let mut inner = ParticleEmitter::default();
        apply(&mut inner, fields)?;
        Ok(Self { inner })
    }

    /// A built-in look (any case; see `presets()`): "fire", "smoke",
    /// "sparks", "dust", "splash", "magic", "motes", "embers", "fireworks",
    /// "starburst", "debris", "swirl", "waterfall" or "spell", with
    /// `fields` changed.
    #[staticmethod]
    #[pyo3(signature = (name, **fields))]
    fn preset(name: &str, fields: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        let mut inner = ParticleEmitter::preset(name).ok_or_else(|| {
            PyValueError::new_err(format!(
                "unknown particle preset {name:?}; expected one of {}",
                automata_scene::PARTICLE_PRESETS.join(", ").to_lowercase()
            ))
        })?;
        apply(&mut inner, fields)?;
        Ok(Self { inner })
    }

    /// An effect from a `.particles` file (as the Particle editor saves
    /// it), with `fields` changed.
    #[staticmethod]
    #[pyo3(signature = (path, **fields))]
    fn load(path: &str, fields: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| pyo3::exceptions::PyOSError::new_err(format!("{path}: {e}")))?;
        let mut inner = ParticleEmitter::from_ron(&text)
            .map_err(|e| PyValueError::new_err(format!("{path}: {e}")))?;
        apply(&mut inner, fields)?;
        Ok(Self { inner })
    }

    /// Writes the effect to a `.particles` file, for the Particle editor,
    /// sub-emitters and `ctx.particles.burst`.
    fn save(&self, path: &str) -> PyResult<()> {
        std::fs::write(path, self.inner.to_ron())
            .map_err(|e| pyo3::exceptions::PyOSError::new_err(format!("{path}: {e}")))
    }

    /// An effect by name: a preset (as `preset`) or a `.particles` file
    /// (relative to the scene's folder), with `fields` changed.
    #[staticmethod]
    #[pyo3(signature = (name, **fields))]
    fn effect(name: &str, fields: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        let mut inner = ParticleEmitter::effect(name).map_err(PyValueError::new_err)?;
        apply(&mut inner, fields)?;
        Ok(Self { inner })
    }

    /// The built-in presets' names.
    #[staticmethod]
    fn presets() -> Vec<String> {
        automata_scene::PARTICLE_PRESETS
            .iter()
            .map(|n| n.to_lowercase())
            .collect()
    }

    /// A copy with `fields` changed.
    #[pyo3(signature = (**fields))]
    fn replace(&self, fields: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        let mut inner = self.inner.clone();
        apply(&mut inner, fields)?;
        Ok(Self { inner })
    }

    /// The preset this is exactly (lowercase), or None.
    #[getter(preset_name)]
    fn preset_name(&self) -> Option<String> {
        self.inner.preset_name().map(str::to_lowercase)
    }

    fn __getattr__(&self, py: Python<'_>, name: &str) -> PyResult<Py<PyAny>> {
        match self.inner.field(name) {
            Some(value) => py_value(py, name, &value),
            None => Err(PyAttributeError::new_err(format!(
                "'ParticleEmitter' object has no attribute {name:?}"
            ))),
        }
    }

    #[allow(clippy::unused_self)] // Python calls it on the instance
    fn __dir__(&self) -> Vec<&'static str> {
        let mut names = ParticleEmitter::FIELDS.to_vec();
        names.extend(["replace", "preset_name", "preset", "presets"]);
        names
    }

    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other
            .cast::<Self>()
            .is_ok_and(|o| o.get().inner == self.inner)
    }

    fn __repr__(&self) -> String {
        match self.inner.preset_name() {
            Some(name) => format!("ParticleEmitter.preset({:?})", name.to_lowercase()),
            None => format!(
                "ParticleEmitter(rate={}, sprite={:?}, blend={:?})",
                self.inner.rate,
                self.inner.sprite.label().to_lowercase(),
                blend_label(self.inner.blend).to_lowercase()
            ),
        }
    }
}

impl PyParticleEmitter {
    /// The engine component value.
    pub fn inner(&self) -> ParticleEmitter {
        self.inner.clone()
    }

    /// Wraps an engine emitter for Python (used by scene enumeration).
    pub fn from_inner(inner: ParticleEmitter) -> Self {
        Self { inner }
    }
}

/// An emitter from a preset name, a `.particles` file or an
/// `at.ParticleEmitter`.
pub fn emitter_from(obj: &Bound<'_, PyAny>) -> PyResult<ParticleEmitter> {
    if let Ok(e) = obj.cast::<PyParticleEmitter>() {
        return Ok(e.get().inner());
    }
    let name: String = obj.extract()?;
    ParticleEmitter::effect(&name).map_err(PyValueError::new_err)
}
