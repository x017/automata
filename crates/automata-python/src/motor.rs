//! Python bindings for the Character Motor.
//!
//! ```python
//! hero = (
//!     Entity("Hero")
//!     .add(Transform(position=(0, 1, 0)))
//!     .add(Collider3D.capsule(0.5, 0.4))
//!     .add(RigidBody.kinematic())
//!     .add(CharacterController())
//!     .add(CharacterMotor(speed=6.0))  # or CharacterMotor.platformer() side-on
//! )
//! ```

use automata_physics::{CharacterMotor, MotorEdit};
use glam::Vec3;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyType};

/// Walks and jumps the character on the same entity (it needs a
/// `CharacterController`), as a player character moves: easing up to
/// speed and back down, steering less in the air, turning to face where
/// it walks, jumping with a little forgiveness (coyote time, a jump
/// buffer) and falling under its own gravity. Every physics step, so it
/// moves the same at any frame rate.
///
/// Its script only says what it wants: `entity.motor.move(x, z)` and
/// `entity.motor.jump()`; `entity.motor.grounded` and
/// `entity.motor.velocity` tell how it's going.
#[pyclass(name = "CharacterMotor", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyCharacterMotor {
    inner: CharacterMotor,
}

impl PyCharacterMotor {
    /// The engine component value.
    pub(crate) fn inner(&self) -> CharacterMotor {
        self.inner.clone()
    }

    /// Wraps an engine Character Motor for Python.
    pub fn from_inner(mut inner: CharacterMotor) -> Self {
        inner.reset();
        Self { inner }
    }
}

/// `base` with the settings in `kwargs` (by name) set.
fn with_settings(
    mut base: CharacterMotor,
    kwargs: Option<&Bound<'_, PyDict>>,
) -> PyResult<PyCharacterMotor> {
    if let Some(kwargs) = kwargs {
        for (key, value) in kwargs.iter() {
            let name = key.extract::<String>()?;
            let value: f32 = value.extract()?;
            if !CharacterMotor::SETTINGS.contains(&name.as_str()) {
                return Err(pyo3::exceptions::PyTypeError::new_err(format!(
                    "CharacterMotor has no setting {name:?}; it has {}",
                    CharacterMotor::SETTINGS.join(", ")
                )));
            }
            if !value.is_finite() || value < 0.0 {
                return Err(PyValueError::new_err(format!(
                    "{name} must be a number, 0 or more (got {value})"
                )));
            }
            base.set_setting(&name, value);
        }
    }
    Ok(PyCharacterMotor { inner: base })
}

#[pymethods]
impl PyCharacterMotor {
    /// A motor with the `3d` new-project feel; any setting can be given by
    /// name: `speed`, `acceleration`, `deceleration`, `air_control` (0 to
    /// 1), `turn_speed` (0: never turns), `jump_speed`, `gravity`,
    /// `max_fall_speed`, `coyote_time`, `jump_buffer`.
    #[new]
    #[pyo3(signature = (**settings))]
    fn new(settings: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        with_settings(CharacterMotor::default(), settings)
    }

    /// The `2d` new-project feel: a side-on platformer (quicker, higher
    /// jumps, harder falls, no turning). Settings by name as for the
    /// constructor.
    #[classmethod]
    #[pyo3(signature = (**settings))]
    fn platformer(
        _cls: &Bound<'_, PyType>,
        settings: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Self> {
        with_settings(CharacterMotor::platformer(), settings)
    }

    /// Top walking speed (m/s).
    #[getter]
    fn speed(&self) -> f32 {
        self.inner.speed
    }

    /// How quickly it gets up to speed (m/s²).
    #[getter]
    fn acceleration(&self) -> f32 {
        self.inner.acceleration
    }

    /// How quickly it stops when no longer asked to walk (m/s²).
    #[getter]
    fn deceleration(&self) -> f32 {
        self.inner.deceleration
    }

    /// How much steering it keeps in the air (0 to 1).
    #[getter]
    fn air_control(&self) -> f32 {
        self.inner.air_control
    }

    /// How quickly it turns to face where it walks (0: never; 3D only).
    #[getter]
    fn turn_speed(&self) -> f32 {
        self.inner.turn_speed
    }

    /// Take-off speed of a jump (m/s upwards).
    #[getter]
    fn jump_speed(&self) -> f32 {
        self.inner.jump_speed
    }

    /// How quickly it falls (m/s²).
    #[getter]
    fn gravity(&self) -> f32 {
        self.inner.gravity
    }

    /// The fastest it falls (m/s).
    #[getter]
    fn max_fall_speed(&self) -> f32 {
        self.inner.max_fall_speed
    }

    /// Seconds after walking off a ledge it can still jump.
    #[getter]
    fn coyote_time(&self) -> f32 {
        self.inner.coyote_time
    }

    /// Seconds a jump asked for just before landing still counts.
    #[getter]
    fn jump_buffer(&self) -> f32 {
        self.inner.jump_buffer
    }

    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other
            .cast::<Self>()
            .is_ok_and(|o| o.get().inner == self.inner)
    }

    fn __repr__(&self) -> String {
        let base = CharacterMotor::default();
        let changed: Vec<String> = CharacterMotor::SETTINGS
            .iter()
            .filter(|n| self.inner.setting(n) != base.setting(n))
            .map(|n| format!("{n}={:?}", self.inner.setting(n).unwrap_or_default()))
            .collect();
        format!("CharacterMotor({})", changed.join(", "))
    }
}

/// A Character Motor as scripts read it: `{"g" grounded, "v" velocity,
/// "w" where it's asked to walk, and each setting by name}`.
pub(crate) fn motor_dict<'py>(
    py: Python<'py>,
    m: &CharacterMotor,
) -> PyResult<Bound<'py, pyo3::types::PyDict>> {
    let d = pyo3::types::PyDict::new(py);
    d.set_item("g", m.grounded())?;
    d.set_item("v", m.velocity().to_array().to_vec())?;
    let (x, z) = m.wish();
    d.set_item("w", vec![x, z])?;
    for name in CharacterMotor::SETTINGS {
        d.set_item(name, m.setting(name))?;
    }
    Ok(d)
}

/// `motor_edit(**changes)`: `move` (x, z), `jump`, `velocity` (3 numbers)
/// and settings by name.
pub(crate) fn motor_edit(changes: Option<&Bound<'_, pyo3::types::PyDict>>) -> PyResult<MotorEdit> {
    let mut edit = MotorEdit::default();
    let Some(changes) = changes else {
        return Ok(edit);
    };
    for (key, value) in changes.iter() {
        let key = key.extract::<String>()?;
        match key.as_str() {
            "move" => {
                let (x, z): (f32, f32) = value.extract()?;
                edit.wish = Some([x, z]);
            }
            "jump" => edit.jump = value.extract()?,
            "velocity" => {
                let (x, y, z): (f32, f32, f32) = value.extract()?;
                edit.velocity = Some(Vec3::new(x, y, z));
            }
            name if CharacterMotor::SETTINGS.contains(&name) => {
                edit.settings.push((key.clone(), value.extract()?));
            }
            other => {
                return Err(pyo3::exceptions::PyTypeError::new_err(format!(
                    "motor_edit() got an unexpected keyword {other:?}"
                )))
            }
        }
    }
    Ok(edit)
}
