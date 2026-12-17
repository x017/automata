//! Python bindings for hit volumes.
//!
//! ```python
//! fist = (
//!     Entity("Fist")
//!     .add(Transform())
//!     .add(Attach("Hero", "hand_r"))
//!     .add(HitVolume.sphere(0.15, name="punch", on_event="punch_on", off_event="punch_off"))
//! )
//! spikes = Entity("Spikes").add(HitVolume.box((2, 0.5, 2), active=True))
//! ```

use automata_physics::{HitShape, HitVolume};
use glam::Vec3;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyType;

/// A shape that reports what it touches while it's **active**: a fist
/// mid-punch, a kick, a stomp, a hazard switched on. It isn't a
/// collider: nothing bumps into it.
///
/// While active, each physics step it sweeps from where it was to where
/// it is now (fast swings don't skip past anything) and reports each
/// entity it touches once per activation to `on_hit(entity, ctx, hit)`.
/// Animation events (`on_event`, `off_event`), keyframe clips
/// (`hit_volume.active`) and scripts (`entity.hit_volume.active`) switch
/// it. Collision layers decide what it can touch.
#[pyclass(name = "HitVolume", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyHitVolume {
    inner: HitVolume,
}

impl PyHitVolume {
    /// The engine component value.
    pub(crate) fn inner(&self) -> HitVolume {
        self.inner.clone()
    }

    /// Wraps an engine hit volume for Python.
    pub fn from_inner(inner: HitVolume) -> Self {
        Self { inner }
    }
}

/// The options every constructor takes.
#[allow(clippy::too_many_arguments, clippy::needless_pass_by_value)] // pyo3 extracts owned values
fn finish(
    shape: HitShape,
    name: String,
    offset: Option<Vec<f32>>,
    active: bool,
    on_event: String,
    off_event: String,
    layer: String,
    collides_with: Option<Vec<String>>,
    sensors: bool,
) -> PyResult<PyHitVolume> {
    if let Some(problem) = shape.problem() {
        return Err(PyValueError::new_err(format!(
            "a hit volume's {}",
            &problem[4..]
        )));
    }
    let offset = match offset.as_deref() {
        None => [0.0; 3],
        Some([x, y]) => [*x, *y, 0.0],
        Some([x, y, z]) => [*x, *y, *z],
        Some(o) => {
            return Err(PyValueError::new_err(format!(
                "offset is 2 or 3 numbers, got {o:?}"
            )))
        }
    };
    if !Vec3::from_array(offset).is_finite() {
        return Err(PyValueError::new_err("offset must be numbers"));
    }
    let mut v = HitVolume::with_shape(shape)
        .named(name)
        .events(on_event, off_event)
        .at(Vec3::from_array(offset))
        .active(active)
        .on_layer(&layer);
    v.collides_with = collides_with;
    v.sensors = sensors;
    Ok(PyHitVolume { inner: v })
}

#[pymethods]
impl PyHitVolume {
    /// A ball of `radius` metres.
    #[classmethod]
    #[pyo3(signature = (radius = 0.3, *, name = String::new(), offset = None, active = false, on_event = String::new(), off_event = String::new(), layer = String::new(), collides_with = None, sensors = false))]
    #[allow(clippy::too_many_arguments)]
    fn sphere(
        _cls: &Bound<'_, PyType>,
        radius: f32,
        name: String,
        offset: Option<Vec<f32>>,
        active: bool,
        on_event: String,
        off_event: String,
        layer: String,
        collides_with: Option<Vec<String>>,
        sensors: bool,
    ) -> PyResult<Self> {
        finish(
            HitShape::Sphere { radius },
            name,
            offset,
            active,
            on_event,
            off_event,
            layer,
            collides_with,
            sensors,
        )
    }

    /// A box of full size `size` (2 numbers for 2D, or 3).
    #[classmethod]
    #[pyo3(name = "box", signature = (size = vec![1.0, 1.0, 1.0], *, name = String::new(), offset = None, active = false, on_event = String::new(), off_event = String::new(), layer = String::new(), collides_with = None, sensors = false))]
    #[allow(clippy::too_many_arguments, clippy::needless_pass_by_value)]
    fn cuboid(
        _cls: &Bound<'_, PyType>,
        size: Vec<f32>,
        name: String,
        offset: Option<Vec<f32>>,
        active: bool,
        on_event: String,
        off_event: String,
        layer: String,
        collides_with: Option<Vec<String>>,
        sensors: bool,
    ) -> PyResult<Self> {
        let extents = match size.as_slice() {
            [x, y] => [*x, *y, 1.0],
            [x, y, z] => [*x, *y, *z],
            _ => {
                return Err(PyValueError::new_err(format!(
                    "a box's size is 2 or 3 numbers, got {size:?}"
                )))
            }
        };
        finish(
            HitShape::Box { extents },
            name,
            offset,
            active,
            on_event,
            off_event,
            layer,
            collides_with,
            sensors,
        )
    }

    /// A capsule along the entity's Y axis (a limb, a blade): a straight
    /// part of `half_height` each way with round ends of `radius`.
    #[classmethod]
    #[pyo3(signature = (half_height = 0.5, radius = 0.1, *, name = String::new(), offset = None, active = false, on_event = String::new(), off_event = String::new(), layer = String::new(), collides_with = None, sensors = false))]
    #[allow(clippy::too_many_arguments)]
    fn capsule(
        _cls: &Bound<'_, PyType>,
        half_height: f32,
        radius: f32,
        name: String,
        offset: Option<Vec<f32>>,
        active: bool,
        on_event: String,
        off_event: String,
        layer: String,
        collides_with: Option<Vec<String>>,
        sensors: bool,
    ) -> PyResult<Self> {
        finish(
            HitShape::Capsule {
                half_height,
                radius,
            },
            name,
            offset,
            active,
            on_event,
            off_event,
            layer,
            collides_with,
            sensors,
        )
    }

    /// ``"sphere"``, ``"box"`` or ``"capsule"``.
    #[getter]
    fn shape(&self) -> &'static str {
        self.inner.shape.name()
    }

    /// The shape's size: ``(radius,)``, ``(w, h, d)`` or
    /// ``(half_height, radius)``.
    #[getter]
    fn size(&self) -> Vec<f32> {
        match self.inner.shape {
            HitShape::Sphere { radius } => vec![radius],
            HitShape::Box { extents } => extents.to_vec(),
            HitShape::Capsule {
                half_height,
                radius,
            } => vec![half_height, radius],
        }
    }

    /// Reported with each hit ("" : the entity's name).
    #[getter]
    fn name(&self) -> &str {
        &self.inner.name
    }

    /// Where its centre is in the entity's space.
    #[getter]
    fn offset(&self) -> (f32, f32, f32) {
        self.inner.offset.into()
    }

    /// Whether it starts on.
    #[getter]
    fn active(&self) -> bool {
        self.inner.active
    }

    /// The animation event that switches it on.
    #[getter]
    fn on_event(&self) -> &str {
        &self.inner.on_event
    }

    /// The animation event that switches it off.
    #[getter]
    fn off_event(&self) -> &str {
        &self.inner.off_event
    }

    /// The collision layer it's on ("" : Default).
    #[getter]
    fn layer(&self) -> &str {
        &self.inner.layer
    }

    /// Only these layers, or None for whatever its layer touches.
    #[getter]
    fn collides_with(&self) -> Option<Vec<String>> {
        self.inner.collides_with.clone()
    }

    /// Whether it touches trigger colliders too.
    #[getter]
    fn sensors(&self) -> bool {
        self.inner.sensors
    }

    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other
            .cast::<Self>()
            .is_ok_and(|o| o.get().inner == self.inner)
    }

    fn __repr__(&self) -> String {
        let v = &self.inner;
        let size = self
            .size()
            .iter()
            .map(|x| format!("{x:?}"))
            .collect::<Vec<_>>()
            .join(", ");
        let mut s = match v.shape {
            HitShape::Box { .. } => format!("HitVolume.box(({size})"),
            _ => format!("HitVolume.{}({size}", v.shape.name()),
        };
        let mut opt = |k: &str, val: &str| {
            if !val.is_empty() {
                let _ = std::fmt::Write::write_fmt(&mut s, format_args!(", {k}={val:?}"));
            }
        };
        opt("name", &v.name);
        opt("on_event", &v.on_event);
        opt("off_event", &v.off_event);
        opt("layer", &v.layer);
        if v.active {
            s.push_str(", active=True");
        }
        s + ")"
    }
}

/// `{"name", "shape", "on", "n", "own", "hits"}`: a hit volume as the
/// script runner reads it (see the Oberon bridge's frame model); hits are
/// `[seq, other id, point, direction, volume]`.
pub(crate) fn hit_volume_dict<'py>(
    py: Python<'py>,
    volume: &HitVolume,
    state: &automata_physics::HitVolumeState,
    owner: Option<u64>,
) -> PyResult<Bound<'py, pyo3::types::PyDict>> {
    let d = pyo3::types::PyDict::new(py);
    d.set_item("name", &volume.name)?;
    d.set_item("shape", volume.shape.name())?;
    d.set_item("on", volume.active)?;
    d.set_item("n", state.activations)?;
    d.set_item("own", owner)?;
    let hits = pyo3::types::PyList::empty(py);
    for h in &state.hits {
        hits.append((
            h.seq,
            h.other.to_bits().get(),
            h.point.to_array().to_vec(),
            h.direction.to_array().to_vec(),
            h.volume.as_str(),
        ))?;
    }
    d.set_item("hits", hits)?;
    Ok(d)
}
