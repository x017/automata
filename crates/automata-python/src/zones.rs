//! Python bindings for Force Zones.
//!
//! ```python
//! updraft = (
//!     Entity("Updraft")
//!     .add(Transform(position=(0, 2, 0)))
//!     .add(Collider3D.cuboid(1, 2, 1).sensor(True))  # the zone's shape
//!     .add(ForceZone.directional((0, 1, 0), 15.0))
//! )
//! pad = Entity("Pad").add(Collider2D.cuboid(1, 0.2).sensor(True)).add(ForceZone.impulse((0, 1), 12))
//! ```

use automata_physics::{Falloff, ForceZone, ZoneKind};
use glam::Vec3;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyType;

/// Pushes what's inside the sensor collider on the same entity: a steady
/// push along a direction (`ForceZone.directional`: wind, a current), a
/// pull toward the centre (`ForceZone.radial`; negative strength pushes
/// away) or a launch on entering (`ForceZone.impulse`: a jump pad).
///
/// The collider's layers pick what it pushes. Physics bodies are pushed
/// the same whatever they weigh; characters read `entity.zone_force` and
/// `entity.launched` in their scripts.
#[pyclass(name = "ForceZone", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyForceZone {
    inner: ForceZone,
}

impl PyForceZone {
    /// The engine component value.
    pub(crate) fn inner(&self) -> ForceZone {
        self.inner.clone()
    }

    /// Wraps an engine Force Zone for Python.
    pub fn from_inner(inner: ForceZone) -> Self {
        Self { inner }
    }
}

/// A direction of 2 (2D) or 3 numbers, not zero.
#[allow(clippy::needless_pass_by_value)] // pyo3 extracts owned values
fn direction(d: Vec<f32>) -> PyResult<Vec3> {
    let v = match d.as_slice() {
        [x, y] => Vec3::new(*x, *y, 0.0),
        [x, y, z] => Vec3::new(*x, *y, *z),
        _ => {
            return Err(PyValueError::new_err(format!(
                "a zone direction is 2 or 3 numbers, got {d:?}"
            )))
        }
    };
    v.is_finite()
        .then(|| v.try_normalize())
        .flatten()
        .ok_or_else(|| PyValueError::new_err("a zone direction can't be zero"))
}

fn finish(zone: &ForceZone, strength: f32, falloff: &str, enabled: bool) -> PyResult<PyForceZone> {
    if !strength.is_finite() {
        return Err(PyValueError::new_err("strength must be a number"));
    }
    let falloff = Falloff::from_name(falloff).ok_or_else(|| {
        PyValueError::new_err(format!(
            "falloff is \"none\", \"linear\" or \"smooth\", got {falloff:?}"
        ))
    })?;
    Ok(PyForceZone {
        inner: ForceZone {
            strength,
            ..zone.clone()
        }
        .falloff(falloff)
        .enabled(enabled),
    })
}

#[pymethods]
impl PyForceZone {
    /// A steady push of `strength` m/s² along `direction` (the entity's
    /// own axes): wind, a water current, an updraft.
    #[classmethod]
    #[pyo3(signature = (direction = vec![0.0, 1.0, 0.0], strength = 10.0, *, falloff = "none", enabled = true))]
    fn directional(
        _cls: &Bound<'_, PyType>,
        direction: Vec<f32>,
        strength: f32,
        falloff: &str,
        enabled: bool,
    ) -> PyResult<Self> {
        finish(
            &ForceZone::directional(self::direction(direction)?, 1.0),
            strength,
            falloff,
            enabled,
        )
    }

    /// A pull of `strength` m/s² toward the zone's centre (a gravity well);
    /// a negative strength pushes away.
    #[classmethod]
    #[pyo3(signature = (strength = 10.0, *, falloff = "none", enabled = true))]
    fn radial(
        _cls: &Bound<'_, PyType>,
        strength: f32,
        falloff: &str,
        enabled: bool,
    ) -> PyResult<Self> {
        finish(&ForceZone::radial(1.0), strength, falloff, enabled)
    }

    /// A launch along `direction` at `strength` m/s, once, as something
    /// enters: a jump pad. It tops speed up rather than adding to it.
    #[classmethod]
    #[pyo3(signature = (direction = vec![0.0, 1.0, 0.0], strength = 10.0, *, falloff = "none", enabled = true))]
    fn impulse(
        _cls: &Bound<'_, PyType>,
        direction: Vec<f32>,
        strength: f32,
        falloff: &str,
        enabled: bool,
    ) -> PyResult<Self> {
        finish(
            &ForceZone::impulse(self::direction(direction)?, 1.0),
            strength,
            falloff,
            enabled,
        )
    }

    /// ``"directional"``, ``"radial"`` or ``"impulse"``.
    #[getter]
    fn kind(&self) -> &'static str {
        self.inner.kind.name()
    }

    /// Which way it pushes (unit length, the entity's own axes).
    #[getter]
    fn direction(&self) -> (f32, f32, f32) {
        self.inner.local_direction().into()
    }

    /// m/s² (directional, radial) or m/s (impulse).
    #[getter]
    fn strength(&self) -> f32 {
        self.inner.strength
    }

    /// ``"none"``, ``"linear"`` or ``"smooth"``.
    #[getter]
    fn falloff(&self) -> &'static str {
        self.inner.falloff.name()
    }

    /// Whether it pushes.
    #[getter]
    fn enabled(&self) -> bool {
        self.inner.enabled
    }

    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other
            .cast::<Self>()
            .is_ok_and(|o| o.get().inner == self.inner)
    }

    fn __repr__(&self) -> String {
        let z = &self.inner;
        let mut s = match z.kind {
            ZoneKind::Radial => format!("ForceZone.radial({:?}", z.strength),
            kind => {
                let d = z.local_direction();
                format!(
                    "ForceZone.{}(({:?}, {:?}, {:?}), {:?}",
                    kind.name(),
                    d.x,
                    d.y,
                    d.z,
                    z.strength
                )
            }
        };
        if z.falloff != Falloff::None {
            let _ = std::fmt::Write::write_fmt(
                &mut s,
                format_args!(", falloff={:?}", z.falloff.name()),
            );
        }
        if !z.enabled {
            s.push_str(", enabled=False");
        }
        s + ")"
    }
}

/// `{"kind", "dir", "str", "fall", "on"}`: a Force Zone as the script
/// API's frame record has it (`entity.zone`).
pub(crate) fn zone_dict<'py>(
    py: Python<'py>,
    z: &ForceZone,
) -> PyResult<Bound<'py, pyo3::types::PyDict>> {
    let d = pyo3::types::PyDict::new(py);
    d.set_item("kind", z.kind.name())?;
    d.set_item("dir", z.local_direction().to_array().to_vec())?;
    d.set_item("str", z.strength)?;
    d.set_item("fall", z.falloff.name())?;
    d.set_item("on", z.enabled)?;
    Ok(d)
}
