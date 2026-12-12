//! `at.Clip`: builds, reads and saves keyframe clips (`.clip.ron`).

use std::path::PathBuf;

use automata_assets::key_clip::{property_kind, Ease, KeyValue, ValueKind};
use automata_assets::KeyClip;
use pyo3::exceptions::{PyOSError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyTuple};

/// A keyframe clip: tracks of keys that animate an entity's properties by
/// path (`transform.position`, `mesh_visual.color`,
/// `point_light.intensity`, `attributes.hp`, …), with events. Save it in
/// `anims/` as `<name>.clip.ron` and list it in an `at.Animation`'s
/// `clip_files`; it then plays by that name like a model's clip.
///
/// Values are numbers, `(x, y, z)` vectors (rotations in degrees),
/// `(r, g, b, a)` colours or `True`/`False` (flags step). A key's `ease`
/// is how its value travels to the next key's: `"linear"` (the default),
/// `"step"`, `"smooth"`, or a tween curve such as `"out_cubic"`.
/// `target` names another entity to animate (a child, or any entity by
/// name); empty animates the entity playing the clip.
///
/// ```python
/// door = (at.Clip(looping=False)
///     .key("transform.rotation", 0.0, (0, 0, 0), ease="out_cubic", target="Panel")
///     .key("transform.rotation", 1.0, (0, 90, 0), target="Panel")
///     .event(1.0, "opened"))
/// door.save("anims/door_open.clip.ron")
/// ```
#[pyclass(name = "Clip", module = "automata._core")]
#[derive(Debug, Clone, Default)]
pub struct PyClip {
    inner: KeyClip,
}

fn ease_of(name: &str) -> PyResult<Ease> {
    Ease::from_name(name).ok_or_else(|| {
        PyValueError::new_err(format!(
            "unknown ease {name:?}; use one of: {}",
            Ease::names().join(", ")
        ))
    })
}

/// A key value from Python: a bool, a number, or 3 or 4 numbers.
fn value_of(value: &Bound<'_, PyAny>) -> PyResult<KeyValue> {
    if value.is_instance_of::<PyBool>() {
        return Ok(KeyValue::Bool(value.extract()?));
    }
    if let Ok(v) = value.extract::<f32>() {
        return Ok(KeyValue::Float(v));
    }
    if let Ok(v) = value.extract::<Vec<f32>>() {
        match v.as_slice() {
            [x, y, z] => return Ok(KeyValue::Vec3([*x, *y, *z])),
            [r, g, b, a] => return Ok(KeyValue::Color([*r, *g, *b, *a])),
            _ => {}
        }
    }
    Err(PyTypeError::new_err(
        "a key's value is a number, True/False, (x, y, z) or (r, g, b, a)",
    ))
}

/// A key value for Python.
fn py_value(py: Python<'_>, value: KeyValue) -> PyResult<Py<PyAny>> {
    Ok(match value {
        KeyValue::Bool(b) => PyBool::new(py, b).to_owned().into_any().unbind(),
        KeyValue::Float(v) => v.into_pyobject(py)?.into_any().unbind(),
        KeyValue::Vec3(v) => PyTuple::new(py, v)?.into_any().unbind(),
        KeyValue::Color(v) => PyTuple::new(py, v)?.into_any().unbind(),
    })
}

#[pymethods]
impl PyClip {
    /// An empty clip. `length` is in seconds (0: up to the last key or
    /// event); `looping=False` makes it always play once and hold its last
    /// frame.
    #[new]
    #[pyo3(signature = (length=0.0, looping=true))]
    fn new(length: f32, looping: bool) -> PyResult<Self> {
        if !length.is_finite() || length < 0.0 {
            return Err(PyValueError::new_err("length must be 0 or more seconds"));
        }
        Ok(Self {
            inner: KeyClip {
                length,
                looping,
                ..KeyClip::default()
            },
        })
    }

    /// Reads a `.clip.ron` file.
    #[staticmethod]
    #[allow(clippy::needless_pass_by_value)] // pyo3 converts paths into owned values
    fn load(path: PathBuf) -> PyResult<Self> {
        let text = std::fs::read_to_string(&path)
            .map_err(|e| PyOSError::new_err(format!("{}: {e}", path.display())))?;
        let inner = KeyClip::parse(&text).map_err(|e| {
            PyValueError::new_err(format!("{} isn't a keyframe clip: {e}", path.display()))
        })?;
        Ok(Self { inner })
    }

    /// Sets a key: `prop` (a property path) is `value` at `time` seconds,
    /// going on to the next key with `ease`. A key already at that time is
    /// replaced. Returns the clip, so calls chain.
    #[pyo3(signature = (prop, time, value, ease="linear", target=""))]
    fn key<'py>(
        slf: Bound<'py, Self>,
        prop: &str,
        time: f32,
        value: &Bound<'py, PyAny>,
        ease: &str,
        target: &str,
    ) -> PyResult<Bound<'py, Self>> {
        let Some(kind) = property_kind(prop) else {
            return Err(PyValueError::new_err(format!(
                "{prop:?} can't be keyed: use transform.position / rotation / scale, \
                 mesh_visual.color / emissive, point_light / spot_light .color / \
                 .intensity / .range, directional_light.color / .ambient, camera.position \
                 / .target / .fov, audio_source.volume, hit_volume.active, attributes.<name>, \
                 material.p0 / p1 (.x .y .z .w) or bone.<bone name>.rotation / .position"
            )));
        };
        if !time.is_finite() || time < 0.0 {
            return Err(PyValueError::new_err("a key's time is 0 or more seconds"));
        }
        let value = value_of(value)?;
        if !value.is_finite() {
            return Err(PyValueError::new_err("a key's value must be finite"));
        }
        if !kind.accepts(value) {
            return Err(PyTypeError::new_err(format!(
                "{prop} takes {}, not a {}",
                kind.describe(),
                value.type_name()
            )));
        }
        let ease = ease_of(ease)?;
        {
            let mut this = slf.borrow_mut();
            if let Some(first) = this.inner.track(target, prop).and_then(|t| t.keys.first()) {
                let same = std::mem::discriminant(&first.value) == std::mem::discriminant(&value);
                if !same && kind == ValueKind::Attribute {
                    return Err(PyTypeError::new_err(format!(
                        "{prop}'s keys are {}s, not {}s",
                        first.value.type_name(),
                        value.type_name()
                    )));
                }
            }
            this.inner.key(target, prop, time, value, ease);
        }
        Ok(slf)
    }

    /// Adds an event at `time` seconds: scripts hear
    /// `"<Entity>:animation:<name>"` as the playhead passes it. Returns
    /// the clip.
    fn event<'py>(slf: Bound<'py, Self>, time: f32, name: &str) -> PyResult<Bound<'py, Self>> {
        if !time.is_finite() || time < 0.0 {
            return Err(PyValueError::new_err(
                "an event's time is 0 or more seconds",
            ));
        }
        if name.trim().is_empty() {
            return Err(PyValueError::new_err("an event needs a name"));
        }
        slf.borrow_mut().inner.event(time, name);
        Ok(slf)
    }

    /// Writes the clip to `path` (a `.clip.ron` file; folders are made).
    /// It plays by the file's name without `.clip.ron`.
    #[allow(clippy::needless_pass_by_value)] // pyo3 converts paths into owned values
    fn save(&self, path: PathBuf) -> PyResult<()> {
        if !automata_assets::key_clip::is_key_clip_path(&path) {
            return Err(PyValueError::new_err(format!(
                "{}: a keyframe clip's file name ends in .clip.ron",
                path.display()
            )));
        }
        self.inner
            .save(&path)
            .map_err(|e| PyOSError::new_err(format!("{}: {e}", path.display())))
    }

    /// The file's text (what `save` writes).
    fn to_ron(&self) -> String {
        self.inner.to_ron("")
    }

    /// The value of `prop` (on `target`) at `time` seconds, as the engine
    /// plays it; `None` without such a track.
    #[pyo3(signature = (prop, time, target=""))]
    fn sample(&self, py: Python<'_>, prop: &str, time: f32, target: &str) -> PyResult<Py<PyAny>> {
        match self
            .inner
            .track(target, prop)
            .and_then(|t| t.value_at(time))
        {
            Some(v) => py_value(py, v),
            None => Ok(py.None()),
        }
    }

    /// The keys of `prop` (on `target`): `(time, value, ease)` tuples.
    #[pyo3(signature = (prop, target=""))]
    fn keys(
        &self,
        py: Python<'_>,
        prop: &str,
        target: &str,
    ) -> PyResult<Vec<(f32, Py<PyAny>, String)>> {
        let Some(track) = self.inner.track(target, prop) else {
            return Ok(Vec::new());
        };
        track
            .keys
            .iter()
            .map(|k| Ok((k.time, py_value(py, k.value)?, k.ease.name())))
            .collect()
    }

    /// The animated properties: `(target, property)` tuples.
    #[getter]
    fn tracks(&self) -> Vec<(String, String)> {
        self.inner
            .tracks
            .iter()
            .map(|t| (t.target.clone(), t.property.clone()))
            .collect()
    }

    /// The events: `(time, name)` tuples.
    #[getter]
    fn events(&self) -> Vec<(f32, String)> {
        self.inner
            .events
            .iter()
            .map(|e| (e.time, e.name.clone()))
            .collect()
    }

    /// The length set (0: up to the last key or event).
    #[getter]
    fn length(&self) -> f32 {
        self.inner.length
    }

    /// Whether it may loop.
    #[getter]
    fn looping(&self) -> bool {
        self.inner.looping
    }

    /// How long it plays, in seconds.
    #[getter]
    fn duration(&self) -> f32 {
        self.inner.duration()
    }

    /// What's wrong with it (what `automata check` would say), as
    /// sentences; empty when nothing is.
    fn problems(&self) -> Vec<String> {
        self.inner.problems()
    }

    /// Every ease's name.
    #[staticmethod]
    fn eases() -> Vec<String> {
        Ease::names()
    }

    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other
            .cast::<Self>()
            .is_ok_and(|o| o.borrow().inner == self.inner)
    }

    fn __repr__(&self) -> String {
        format!(
            "Clip({} tracks, {} events, {}s{})",
            self.inner.tracks.len(),
            self.inner.events.len(),
            self.inner.duration(),
            if self.inner.looping { "" } else { ", once" }
        )
    }
}

impl PyClip {
    /// The clip.
    pub(crate) fn inner(&self) -> &KeyClip {
        &self.inner
    }
}
