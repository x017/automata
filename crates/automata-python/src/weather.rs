//! `ctx.weather` in the update callback: the weather now and where it's
//! heading, and requests to change it (applied after the callback).
//!
//! ```python
//! def update(ctx):
//!     if ctx.input.key_pressed("r"):
//!         ctx.weather.set("storm", fade=10)
//!     if ctx.weather.current["rain"] > 0.5:
//!         ...
//! ```
//!
//! Weathers are `at.Weather` values (`at.Weather("storm", lightning=0.2)`)
//! or dicts: each field (see `Weather.fields()`) is a number, `haze_color`
//! an `(r, g, b)`.

use std::cell::RefCell;
use std::rc::Rc;

use automata_renderer::{Weather, WEATHER_FIELDS, WEATHER_PRESETS};
use automata_scene::{SceneWorld, WeatherStatus};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;

/// A weather change asked for: the weather and how long the fade takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherCommand {
    /// The weather to fade to.
    pub target: Weather,
    /// Seconds the fade takes.
    pub fade: f32,
}

/// Shared between `ctx.weather` and the game loop.
pub type WeatherCommands = Rc<RefCell<Vec<WeatherCommand>>>;

/// Carries out queued weather changes. In someone else's network game
/// the server decides the weather: the changes are dropped, and the log
/// says so once.
pub fn apply_weather_commands(world: &mut SceneWorld, commands: &WeatherCommands) {
    static TOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    for c in std::mem::take(&mut *commands.borrow_mut()) {
        if !automata_scene::set_weather(world, c.target, c.fade)
            && !TOLD.swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            tracing::warn!("{}", automata_core::REMOTE_WEATHER);
            eprintln!("automata: {}", automata_core::REMOTE_WEATHER);
        }
    }
}

/// A weather as a dict: each field's value (a number, or `(r, g, b)` for
/// `haze_color`).
pub(crate) fn weather_dict<'py>(
    py: Python<'py>,
    weather: &Weather,
) -> PyResult<Bound<'py, PyDict>> {
    let dict = PyDict::new(py);
    for (name, values) in automata_scene::weather_fields(weather) {
        match values.as_slice() {
            [v] => dict.set_item(name, *v)?,
            [r, g, b] => dict.set_item(name, (*r, *g, *b))?,
            _ => {}
        }
    }
    Ok(dict)
}

/// The fields a Python dict (or keyword arguments) sets: numbers, or
/// three numbers for `haze_color`.
pub(crate) fn weather_overrides(
    fields: Option<&Bound<'_, PyDict>>,
) -> PyResult<Vec<(String, Vec<f32>)>> {
    let Some(fields) = fields else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (key, value) in fields.iter() {
        let name: String = key.extract()?;
        let values = if let Ok(v) = value.extract::<f32>() {
            vec![v]
        } else if let Ok(v) = value.extract::<Vec<f32>>() {
            v
        } else {
            return Err(PyValueError::new_err(format!(
                "weather {name} takes a number (or (r, g, b) for haze_color), not {value}"
            )));
        };
        out.push((name, values));
    }
    Ok(out)
}

/// `ctx.weather`: the scene's weather now (as of the start of the frame)
/// and where it's heading, and changes to it (applied after the
/// callback).
#[pyclass(name = "FrameWeather", module = "automata._core", unsendable)]
#[derive(Debug, Clone)]
pub struct PyFrameWeather {
    status: Option<WeatherStatus>,
    commands: WeatherCommands,
}

impl PyFrameWeather {
    /// The view of `world`'s weather for this frame.
    pub fn for_frame(world: &SceneWorld, commands: WeatherCommands) -> Self {
        Self {
            status: automata_scene::weather_status(world),
            commands,
        }
    }

    /// Clear weather, and changes go nowhere (tests, frames without a
    /// world).
    pub fn empty() -> Self {
        Self {
            status: None,
            commands: Rc::default(),
        }
    }

    fn target_now(&self) -> Weather {
        self.commands
            .borrow()
            .last()
            .map(|c| c.target)
            .or_else(|| self.status.map(|s| s.target))
            .unwrap_or_default()
    }
}

#[pymethods]
impl PyFrameWeather {
    /// Fades the weather to the preset `preset` (``"clear"``, ``"rain"``,
    /// ``"storm"``, ``"snow"``, ``"sandstorm"``, ``"fog"``, ``"windy"``)
    /// over `fade` seconds, with any fields given as keywords set over it
    /// (``ctx.weather.set("rain", fade=5, wetness=0.3)``). Without a
    /// preset, the fields change the weather it's heading to.
    /// `preset` may also be an `at.Weather`.
    #[pyo3(signature = (preset=None, fade=0.0, **fields))]
    fn set(
        &self,
        preset: Option<&Bound<'_, PyAny>>,
        fade: f32,
        fields: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<()> {
        let overrides = weather_overrides(fields)?;
        let base = match preset.filter(|p| !p.is_none()) {
            Some(p) => {
                if let Ok(w) = p.cast::<PyWeather>() {
                    w.get().inner
                } else {
                    let name: String = p.extract().map_err(|_| {
                        pyo3::exceptions::PyTypeError::new_err(
                            "weather.set takes a preset name or an at.Weather",
                        )
                    })?;
                    Weather::preset(&name).ok_or_else(|| {
                        PyValueError::new_err(format!(
                            "no weather preset {name:?}; the presets are {}",
                            WEATHER_PRESETS.map(str::to_lowercase).join(", ")
                        ))
                    })?
                }
            }
            None => self.target_now(),
        };
        let target =
            automata_scene::weather_with(base, None, &overrides).map_err(PyValueError::new_err)?;
        if !fade.is_finite() || fade < 0.0 {
            return Err(PyValueError::new_err("fade is seconds, 0 or more"));
        }
        self.commands
            .borrow_mut()
            .push(WeatherCommand { target, fade });
        Ok(())
    }

    /// Fades to clear skies over `fade` seconds.
    #[pyo3(signature = (fade=0.0))]
    fn clear(&self, fade: f32) -> PyResult<()> {
        if !fade.is_finite() || fade < 0.0 {
            return Err(PyValueError::new_err("fade is seconds, 0 or more"));
        }
        self.commands.borrow_mut().push(WeatherCommand {
            target: Weather::default(),
            fade,
        });
        Ok(())
    }

    /// The weather right now, as a dict (with ``flash``, the lightning
    /// lighting the scene, and ``gust``, the wind's current gust).
    #[getter]
    fn current<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let w = self.status.map(|s| s.current).unwrap_or_default();
        let dict = weather_dict(py, &w)?;
        dict.set_item("flash", w.flash)?;
        dict.set_item("gust", w.gust)?;
        Ok(dict)
    }

    /// The weather it's fading to (or is, once there), as a dict.
    #[getter]
    fn target<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        weather_dict(py, &self.status.map(|s| s.target).unwrap_or_default())
    }

    /// The preset it's heading to, or ``None`` when it's not exactly one.
    #[getter]
    fn preset(&self) -> Option<&'static str> {
        self.status.map_or(Some("clear"), |s| s.preset())
    }

    /// Seconds of fade left (0 once there).
    #[getter]
    fn fade_left(&self) -> f32 {
        self.status.map_or(0.0, |s| s.fade_left)
    }

    /// Whether it's fading from one weather to another.
    #[getter]
    fn fading(&self) -> bool {
        self.fade_left() > 0.0
    }

    /// Lightning strikes so far.
    #[getter]
    fn strikes(&self) -> u64 {
        self.status.map_or(0, |s| s.strikes)
    }

    /// The preset names.
    #[staticmethod]
    fn presets() -> Vec<String> {
        WEATHER_PRESETS.iter().map(|p| p.to_lowercase()).collect()
    }

    /// The field names a weather has.
    #[staticmethod]
    fn fields() -> Vec<&'static str> {
        WEATHER_FIELDS.to_vec()
    }

    fn __repr__(&self) -> String {
        match self.status {
            Some(s) if s.fade_left > 0.0 => format!(
                "FrameWeather(fading to {} for {:.1}s)",
                s.preset().unwrap_or("custom"),
                s.fade_left
            ),
            Some(s) => format!("FrameWeather({})", s.preset().unwrap_or("custom")),
            None => "FrameWeather(clear)".to_string(),
        }
    }
}

/// A weather: how much rain, snow, dust, wetness, snow cover, wind,
/// gusts, clouds, haze (and its colour), fog banks, dimming and lightning
/// there is, each 0 (none) to 1. Made from a preset with fields set over
/// it, or from a dict; immutable (`replace` makes a changed copy). Taken
/// wherever a weather is: `at.Environment(weather=...)`,
/// `ctx.weather.set(...)`, `Cutscene.weather_at(base=...)`.
///
/// ```python
/// squall = at.Weather("storm", lightning=0.2, haze=0.3)
/// squall.rain            # 1.0
/// squall.preset          # None: it isn't exactly a preset any more
/// ctx.weather.set(squall, fade=8)
/// ```
#[pyclass(name = "Weather", module = "automata._core", frozen, eq)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PyWeather {
    pub(crate) inner: Weather,
}

impl PyWeather {
    /// Wraps a weather (its flash and gust dropped).
    #[must_use]
    pub fn from_inner(inner: Weather) -> Self {
        Self {
            inner: inner.saved(),
        }
    }
}

#[pymethods]
impl PyWeather {
    /// `preset` is a preset's name, a dict of fields, another `Weather`,
    /// or `None` (clear skies); keywords set fields over it.
    #[new]
    #[pyo3(signature = (preset=None, **fields))]
    fn new(
        preset: Option<&Bound<'_, PyAny>>,
        fields: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Self> {
        let base = crate::components::weather_of(preset, Weather::default())?;
        let overrides = weather_overrides(fields)?;
        automata_scene::weather_with(base, None, &overrides)
            .map(Self::from_inner)
            .map_err(PyValueError::new_err)
    }

    /// A field by name: `w.rain`, `w.haze_color` (an `(r, g, b)`).
    fn __getattr__(&self, py: Python<'_>, name: &str) -> PyResult<Py<PyAny>> {
        match self.inner.field(name).as_deref() {
            Some([v]) => Ok(v.into_pyobject(py)?.into_any().unbind()),
            Some([r, g, b]) => Ok((*r, *g, *b).into_pyobject(py)?.into_any().unbind()),
            _ => Err(pyo3::exceptions::PyAttributeError::new_err(format!(
                "Weather has no {name:?}; its fields are {}",
                WEATHER_FIELDS.join(", ")
            ))),
        }
    }

    /// The preset it is exactly (lowercase), or `None`.
    #[getter]
    fn preset(&self) -> Option<&'static str> {
        self.inner.preset_name()
    }

    /// Whether it's clear skies (every field at its default).
    #[getter]
    fn is_clear(&self) -> bool {
        self.inner.is_clear()
    }

    /// A copy with the fields given as keywords changed.
    #[pyo3(signature = (**fields))]
    fn replace(&self, fields: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        let overrides = weather_overrides(fields)?;
        automata_scene::weather_with(self.inner, None, &overrides)
            .map(Self::from_inner)
            .map_err(PyValueError::new_err)
    }

    /// The weather `t` (0 to 1) of the way to `other` (straight, not
    /// eased; a haze colour fades in from nothing).
    fn lerp(&self, other: &Self, t: f32) -> Self {
        Self::from_inner(self.inner.lerp(&other.inner, t))
    }

    /// Its fields as a dict.
    #[allow(clippy::wrong_self_convention)] // Python methods take `&self`
    fn to_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        weather_dict(py, &self.inner)
    }

    /// The preset names.
    #[staticmethod]
    fn presets() -> Vec<String> {
        WEATHER_PRESETS.iter().map(|p| p.to_lowercase()).collect()
    }

    /// The field names.
    #[staticmethod]
    fn fields() -> Vec<&'static str> {
        WEATHER_FIELDS.to_vec()
    }

    fn __repr__(&self) -> String {
        if let Some(name) = self.inner.preset_name() {
            return format!("Weather({name:?})");
        }
        let clear = Weather::default();
        let parts: Vec<String> = automata_scene::weather_fields(&self.inner)
            .into_iter()
            .filter(|(name, v)| clear.field(name).as_ref() != Some(v))
            .map(|(name, v)| match v.as_slice() {
                [x] => format!("{name}={x}"),
                _ => format!(
                    "{name}=({})",
                    v.iter().map(f32::to_string).collect::<Vec<_>>().join(", ")
                ),
            })
            .collect();
        format!("Weather({})", parts.join(", "))
    }
}

/// A box of fog placed in the scene (a misty hollow, steam over a pool, a
/// smoky room): `size` metres across, centred on the entity (scaled by its
/// transform), `density` fog per metre inside, lit by the scene's ambient
/// light, thinning toward its top by `falloff` (0 even, 1 gone at the top).
///
/// ```python
/// at.Entity("Hollow mist").add(at.Transform(position=(0, 1, 0))).add(
///     at.FogVolume(size=(20, 3, 20), density=0.2))
/// ```
#[pyclass(name = "FogVolume", module = "automata._core", frozen)]
#[derive(Debug, Clone, Copy)]
pub struct PyFogVolume {
    inner: automata_scene::FogVolume,
}

impl PyFogVolume {
    /// The engine component value.
    pub(crate) fn inner(&self) -> automata_scene::FogVolume {
        self.inner
    }

    /// Wraps an engine fog volume for Python.
    pub fn from_inner(inner: automata_scene::FogVolume) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyFogVolume {
    #[new]
    #[pyo3(signature = (size=(10.0, 3.0, 10.0), density=0.15, color=(0.75, 0.78, 0.82), falloff=0.5, enabled=true))]
    fn new(
        size: (f32, f32, f32),
        density: f32,
        color: (f32, f32, f32),
        falloff: f32,
        enabled: bool,
    ) -> PyResult<Self> {
        let size = [size.0, size.1, size.2];
        if size.iter().any(|v| !v.is_finite() || *v <= 0.0) {
            return Err(PyValueError::new_err(
                "a fog volume's size is three lengths above 0",
            ));
        }
        if !density.is_finite() || density < 0.0 {
            return Err(PyValueError::new_err("density is fog per metre, 0 or more"));
        }
        Ok(Self {
            inner: automata_scene::FogVolume {
                size,
                density,
                color: [color.0, color.1, color.2],
                falloff: falloff.clamp(0.0, 1.0),
                enabled,
            },
        })
    }

    /// Width, height and depth (m).
    #[getter]
    fn size(&self) -> (f32, f32, f32) {
        let [x, y, z] = self.inner.size;
        (x, y, z)
    }

    /// Fog per metre inside.
    #[getter]
    fn density(&self) -> f32 {
        self.inner.density
    }

    /// Its colour (linear RGB).
    #[getter]
    fn color(&self) -> (f32, f32, f32) {
        let [r, g, b] = self.inner.color;
        (r, g, b)
    }

    /// How much it thins toward its top.
    #[getter]
    fn falloff(&self) -> f32 {
        self.inner.falloff
    }

    /// Whether it's shown.
    #[getter]
    fn enabled(&self) -> bool {
        self.inner.enabled
    }

    fn __repr__(&self) -> String {
        let [x, y, z] = self.inner.size;
        format!(
            "FogVolume(size=({x}, {y}, {z}), density={})",
            self.inner.density
        )
    }
}
