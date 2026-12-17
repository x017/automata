//! Python bindings for vehicles.
//!
//! ```python
//! kart = (
//!     Entity("Kart")
//!     .add(Transform(position=(0, 1, 0)))
//!     .add(RigidBody.dynamic())
//!     .add(Collider3D.cuboid(1.2, 0.3, 1.8))
//!     .add(Vehicle.four_wheels(track=1.2, length=1.6, drop=0.2, radius=0.3))
//! )
//! car = Entity("Car").add(RigidBody.dynamic()).add(Collider2D.cuboid(1, 2)).add(Vehicle())
//! ```

use automata_physics::{Vehicle, VehicleState, Wheel};
use glam::Vec3;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyType;

/// One wheel of a 3D `Vehicle`: where its suspension hangs from (the
/// chassis' own axes, forward is -Z), its radius, spring and grip, whether
/// it steers or is driven, and the `node` it turns: a node of the chassis'
/// model or the name of an entity attached to the chassis.
#[pyclass(name = "Wheel", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyWheel {
    inner: Wheel,
}

fn vec3(v: &[f32], what: &str) -> PyResult<Vec3> {
    match v {
        [x, y, z] if x.is_finite() && y.is_finite() && z.is_finite() => Ok(Vec3::new(*x, *y, *z)),
        _ => Err(PyValueError::new_err(format!(
            "{what} is 3 numbers, got {v:?}"
        ))),
    }
}

fn positive(v: f32, what: &str) -> PyResult<f32> {
    if v.is_finite() && v >= 0.0 {
        Ok(v)
    } else {
        Err(PyValueError::new_err(format!(
            "{what} must be a number of at least 0, got {v}"
        )))
    }
}

#[pymethods]
impl PyWheel {
    #[new]
    #[pyo3(signature = (position = vec![0.0, 0.0, 0.0], radius = 0.35, *, suspension = 0.3, travel = 0.2, stiffness = 40.0, damping = 4.0, grip = 2.0, steers = false, drives = true, node = String::new()))]
    #[allow(clippy::too_many_arguments, clippy::needless_pass_by_value)]
    fn new(
        position: Vec<f32>,
        radius: f32,
        suspension: f32,
        travel: f32,
        stiffness: f32,
        damping: f32,
        grip: f32,
        steers: bool,
        drives: bool,
        node: String,
    ) -> PyResult<Self> {
        let radius = positive(radius, "radius")?;
        if radius <= 0.0 {
            return Err(PyValueError::new_err("radius must be more than 0"));
        }
        Ok(Self {
            inner: Wheel {
                position: vec3(&position, "position")?.to_array(),
                radius,
                suspension: positive(suspension, "suspension")?,
                travel: positive(travel, "travel")?,
                stiffness: positive(stiffness, "stiffness")?,
                damping: positive(damping, "damping")?,
                grip: positive(grip, "grip")?,
                steers,
                drives,
                node,
            },
        })
    }

    /// Where its suspension hangs from, in the chassis' axes.
    #[getter]
    fn position(&self) -> (f32, f32, f32) {
        self.inner.position.into()
    }
    /// Radius (m).
    #[getter]
    fn radius(&self) -> f32 {
        self.inner.radius
    }
    /// The suspension's length at rest (m).
    #[getter]
    fn suspension(&self) -> f32 {
        self.inner.suspension
    }
    /// How far the suspension moves from rest (m).
    #[getter]
    fn travel(&self) -> f32 {
        self.inner.travel
    }
    /// Spring strength per unit of chassis mass.
    #[getter]
    fn stiffness(&self) -> f32 {
        self.inner.stiffness
    }
    /// How quickly bouncing dies down.
    #[getter]
    fn damping(&self) -> f32 {
        self.inner.damping
    }
    /// Tyre grip (a friction coefficient).
    #[getter]
    fn grip(&self) -> f32 {
        self.inner.grip
    }
    /// Whether it turns with the steering.
    #[getter]
    fn steers(&self) -> bool {
        self.inner.steers
    }
    /// Whether the engine drives it.
    #[getter]
    fn drives(&self) -> bool {
        self.inner.drives
    }
    /// The visual it turns ("" for none).
    #[getter]
    fn node(&self) -> String {
        self.inner.node.clone()
    }

    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other
            .cast::<Self>()
            .is_ok_and(|o| o.get().inner == self.inner)
    }

    fn __repr__(&self) -> String {
        let wheel = &self.inner;
        let [px, py, pz] = wheel.position;
        let mut text = format!("Wheel(({px:?}, {py:?}, {pz:?}), {:?}", wheel.radius);
        if wheel.steers {
            text.push_str(", steers=True");
        }
        if !wheel.drives {
            text.push_str(", drives=False");
        }
        if !wheel.node.is_empty() {
            let _ = std::fmt::Write::write_fmt(&mut text, format_args!(", node={:?}", wheel.node));
        }
        text + ")"
    }
}

/// Drives the entity's dynamic body like a car. In 3D it rides on its
/// `wheels` (Rapier's ray-cast vehicle: suspension, grip, engine, brakes,
/// steering); in 2D it's a top-down car that needs no wheels. Scripts
/// drive it through `entity.vehicle.throttle`, `.steer` and `.brake`;
/// with `controls` on, the default keys and gamepad drive it until then.
#[pyclass(name = "Vehicle", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyVehicle {
    inner: Vehicle,
}

impl PyVehicle {
    /// The engine component value.
    pub(crate) fn inner(&self) -> Vehicle {
        self.inner.clone()
    }

    /// Wraps an engine vehicle for Python.
    pub fn from_inner(inner: Vehicle) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyVehicle {
    #[new]
    #[pyo3(signature = (wheels = Vec::new(), *, acceleration = 12.0, braking = 25.0, top_speed = 20.0, reverse_speed = 6.0, steer_angle = 30.0, grip = 30.0, wheelbase = 2.0, controls = true))]
    #[allow(clippy::too_many_arguments, clippy::needless_pass_by_value)]
    fn new(
        wheels: Vec<PyRef<'_, PyWheel>>,
        acceleration: f32,
        braking: f32,
        top_speed: f32,
        reverse_speed: f32,
        steer_angle: f32,
        grip: f32,
        wheelbase: f32,
        controls: bool,
    ) -> PyResult<Self> {
        Ok(Self {
            inner: Vehicle {
                wheels: wheels.iter().map(|w| w.inner.clone()).collect(),
                acceleration: positive(acceleration, "acceleration")?,
                braking: positive(braking, "braking")?,
                top_speed: positive(top_speed, "top_speed")?,
                reverse_speed: positive(reverse_speed, "reverse_speed")?,
                steer_angle: positive(steer_angle, "steer_angle")?.min(89.0),
                grip: positive(grip, "grip")?,
                wheelbase: positive(wheelbase, "wheelbase")?.max(0.05),
                controls,
                ..Vehicle::default()
            },
        })
    }

    /// Four wheels at the corners of a `track` × `length` rectangle, their
    /// centres `drop` below the chassis' centre: the front pair (toward -Z)
    /// steers, the rear pair drives. Their nodes are `wheel_fl`,
    /// `wheel_fr`, `wheel_rl` and `wheel_rr`. Other settings as `Vehicle()`.
    #[classmethod]
    #[pyo3(signature = (track = 1.6, length = 2.6, drop = 0.3, radius = 0.35, **settings))]
    fn four_wheels(
        _cls: &Bound<'_, PyType>,
        track: f32,
        length: f32,
        drop: f32,
        radius: f32,
        settings: Option<&Bound<'_, pyo3::types::PyDict>>,
    ) -> PyResult<Self> {
        for (what, v) in [("track", track), ("length", length), ("radius", radius)] {
            if !v.is_finite() || v <= 0.0 {
                return Err(PyValueError::new_err(format!("{what} must be more than 0")));
            }
        }
        if !drop.is_finite() {
            return Err(PyValueError::new_err("drop must be a number"));
        }
        let mut base = Self {
            inner: Vehicle::default(),
        };
        if let Some(settings) = settings {
            let py = settings.py();
            let made = py
                .get_type::<Self>()
                .call((Vec::<Py<PyWheel>>::new(),), Some(settings))?;
            base = made.cast::<Self>()?.get().clone();
        }
        Ok(Self {
            inner: Vehicle {
                wheels: Vehicle::four_wheels(track, length, drop, radius).wheels,
                ..base.inner
            },
        })
    }

    /// The wheels (3D).
    #[getter]
    fn wheels(&self) -> Vec<PyWheel> {
        self.inner
            .wheels
            .iter()
            .map(|w| PyWheel { inner: w.clone() })
            .collect()
    }
    /// How hard the engine pulls at full throttle (m/s²).
    #[getter]
    fn acceleration(&self) -> f32 {
        self.inner.acceleration
    }
    /// How hard full brakes slow it (m/s²).
    #[getter]
    fn braking(&self) -> f32 {
        self.inner.braking
    }
    /// Top speed forward (m/s; 0: no limit).
    #[getter]
    fn top_speed(&self) -> f32 {
        self.inner.top_speed
    }
    /// Top speed in reverse (m/s; 0: no reverse).
    #[getter]
    fn reverse_speed(&self) -> f32 {
        self.inner.reverse_speed
    }
    /// How far the wheels turn at full lock (degrees).
    #[getter]
    fn steer_angle(&self) -> f32 {
        self.inner.steer_angle
    }
    /// 2D: how quickly sideways sliding stops (m/s²).
    #[getter]
    fn grip(&self) -> f32 {
        self.inner.grip
    }
    /// 2D: the distance between the axles.
    #[getter]
    fn wheelbase(&self) -> f32 {
        self.inner.wheelbase
    }
    /// Whether the default keys and gamepad drive it.
    #[getter]
    fn controls(&self) -> bool {
        self.inner.controls
    }

    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other
            .cast::<Self>()
            .is_ok_and(|o| o.get().inner == self.inner)
    }

    fn __repr__(&self) -> String {
        let v = &self.inner;
        let mut s = format!(
            "Vehicle({} wheels, acceleration={:?}, top_speed={:?}",
            v.wheels.len(),
            v.acceleration,
            v.top_speed
        );
        if !v.controls {
            s.push_str(", controls=False");
        }
        s + ")"
    }
}

/// `{"t", "s", "b", "speed", "gnd", "steering", "ctl", "wheels": [{"on",
/// "spin", "steer", "susp"}], "n"}`: a vehicle as the script API's frame
/// record has it (`entity.vehicle`).
pub(crate) fn vehicle_dict<'py>(
    py: Python<'py>,
    v: &Vehicle,
    state: Option<&VehicleState>,
) -> PyResult<Bound<'py, pyo3::types::PyDict>> {
    let d = pyo3::types::PyDict::new(py);
    let (throttle, steer, brake) = v.inputs();
    d.set_item("t", throttle)?;
    d.set_item("s", steer)?;
    d.set_item("b", brake)?;
    d.set_item("ctl", v.controls)?;
    d.set_item("n", v.wheels.len())?;
    let st = state.cloned().unwrap_or_default();
    d.set_item("speed", st.speed)?;
    d.set_item("gnd", st.grounded)?;
    d.set_item("steering", st.steering)?;
    let wheels = pyo3::types::PyList::empty(py);
    for w in &st.wheels {
        let wd = pyo3::types::PyDict::new(py);
        wd.set_item("on", w.contact)?;
        wd.set_item("spin", w.spin)?;
        wd.set_item("steer", w.steer.to_degrees())?;
        wd.set_item("susp", w.suspension)?;
        wheels.append(wd)?;
    }
    d.set_item("wheels", wheels)?;
    Ok(d)
}
