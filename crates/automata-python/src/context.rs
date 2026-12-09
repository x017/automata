//! The per-frame context handed to the Python update callback.
//!
//! Everything here is an owned snapshot taken at the start of the frame —
//! no references into the engine cross the FFI boundary. Writes (scene
//! commands, outgoing events, the quit flag) are buffered through shared
//! cells and applied by the game loop right after the callback returns.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use automata_input::{Gamepads, InputState};
use pyo3::exceptions::PyKeyError;
use pyo3::prelude::*;

use crate::gamepads::{PyGamepadEvent, PyGamepads};
use crate::keys;
use crate::scene::SceneView;

/// Changes to the world's game clock asked for during a frame, applied
/// after the callback returns.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ClockRequests {
    /// The new time scale.
    pub scale: Option<f32>,
    /// A freeze to start, in real seconds.
    pub freeze: Option<f32>,
    /// End the freeze running (before any new one).
    pub unfreeze: bool,
}

impl ClockRequests {
    /// Applies the requests to `clock`.
    pub fn apply(&self, clock: &mut automata_scene::GameClock) {
        if let Some(scale) = self.scale {
            clock.set_scale(scale);
        }
        if self.unfreeze {
            clock.unfreeze();
        }
        if let Some(seconds) = self.freeze {
            clock.freeze(seconds);
        }
    }
}

/// Shared clock requests between the frame's `ctx.time` and the game loop.
pub type ClockQueue = Rc<RefCell<ClockRequests>>;

/// Frame timing information, and the world's time scale.
#[pyclass(name = "FrameTime", unsendable, module = "automata._core")]
#[derive(Debug, Clone)]
pub struct FrameTime {
    /// Real seconds since the previous frame.
    #[pyo3(get)]
    pub delta: f64,
    /// Real seconds since the game started.
    #[pyo3(get)]
    pub elapsed: f64,
    /// Number of frames since the game started (the current frame included).
    #[pyo3(get)]
    pub frame: u64,
    /// Game seconds this frame: `delta` through the time scale, minus any
    /// freeze. Animation, particles, cutscenes, weather and physics ran on
    /// it.
    #[pyo3(get)]
    pub game_delta: f64,
    clock: automata_scene::GameClock,
    requests: ClockQueue,
}

impl FrameTime {
    /// The frame's timing; `clock` is the world's (already ticked) and
    /// `requests` collects changes to it.
    #[must_use]
    pub fn new(
        time: &automata_core::Time,
        clock: automata_scene::GameClock,
        requests: ClockQueue,
    ) -> Self {
        Self {
            delta: time.delta().as_secs_f64(),
            elapsed: time.elapsed_seconds(),
            frame: time.frame_count(),
            game_delta: f64::from(time.game_delta_seconds()),
            clock,
            requests,
        }
    }
}

#[pymethods]
impl FrameTime {
    /// The world's time scale: 1 is normal speed, 0.2 slow motion, 0
    /// stopped, 2 twice as fast (up to 20). Setting it takes effect from
    /// the next frame.
    #[getter]
    fn scale(&self) -> f32 {
        self.requests.borrow().scale.unwrap_or(self.clock.scale())
    }

    #[setter]
    fn set_scale(&self, scale: f32) -> PyResult<()> {
        if !scale.is_finite() || scale < 0.0 {
            return Err(pyo3::exceptions::PyValueError::new_err(format!(
                "the time scale is a number from 0, not {scale}"
            )));
        }
        self.requests.borrow_mut().scale = Some(scale.min(automata_scene::MAX_TIME_SCALE));
        Ok(())
    }

    /// Stops game time for `seconds` of real time (a hit-stop, a photo
    /// mode), from the next frame. A longer freeze already running stays.
    fn freeze(&self, seconds: f32) -> PyResult<()> {
        if !seconds.is_finite() || seconds < 0.0 {
            return Err(pyo3::exceptions::PyValueError::new_err(format!(
                "freeze takes a number of seconds from 0, not {seconds}"
            )));
        }
        let mut requests = self.requests.borrow_mut();
        requests.freeze = Some(requests.freeze.unwrap_or(0.0).max(seconds));
        Ok(())
    }

    /// Ends a freeze (from the next frame).
    fn unfreeze(&self) {
        let mut requests = self.requests.borrow_mut();
        requests.unfreeze = true;
        requests.freeze = None;
    }

    /// Real seconds of freeze left as the frame started (0: not frozen).
    #[getter]
    fn frozen_for(&self) -> f32 {
        self.clock.frozen_for()
    }

    fn __repr__(&self) -> String {
        format!(
            "FrameTime(frame={}, delta={:.4}, game_delta={:.4}, scale={})",
            self.frame,
            self.delta,
            self.game_delta,
            self.scale()
        )
    }
}

/// Modifier key state at the start of the frame.
///
/// Four independent flags are the natural representation here.
#[allow(clippy::struct_excessive_bools)]
#[pyclass(name = "Modifiers", module = "automata._core", frozen)]
#[derive(Debug, Clone, Copy, Default)]
pub struct PyModifiers {
    /// Whether any shift key is held.
    #[pyo3(get)]
    pub shift: bool,
    /// Whether any control key is held.
    #[pyo3(get)]
    pub ctrl: bool,
    /// Whether any alt key is held.
    #[pyo3(get)]
    pub alt: bool,
    /// Whether any super (logo) key is held.
    #[pyo3(get)]
    pub super_key: bool,
}

/// Keyboard, mouse, and gamepad state at the start of the frame.
///
/// Keys are addressed by lowercase `snake_case` names (`"w"`, `"arrow_left"`,
/// `"f1"`, `"space"`, `"escape"`, ...); mouse buttons by `"left"`,
/// `"right"`, `"middle"`, `"back"`, `"forward"`. Gamepads live under
/// [`gamepads`](PyInput::gamepads).
#[pyclass(name = "Input", module = "automata._core", frozen)]
#[derive(Debug, Clone, Default)]
pub struct PyInput {
    pub(crate) pressed: HashSet<&'static str>,
    pub(crate) just_pressed: HashSet<&'static str>,
    pub(crate) just_released: HashSet<&'static str>,
    pub(crate) buttons_pressed: HashSet<&'static str>,
    pub(crate) buttons_just_pressed: HashSet<&'static str>,
    pub(crate) buttons_just_released: HashSet<&'static str>,
    /// Cursor position in physical pixels from the window's top-left, or
    /// `None` when the cursor is outside the window (or in headless mode).
    #[pyo3(get)]
    pub cursor: Option<(f64, f64)>,
    /// Scroll wheel delta accumulated during the frame.
    #[pyo3(get)]
    pub scroll: (f64, f64),
    /// Raw mouse movement since the previous frame, `(dx, dy)` (`+y` is
    /// down). Keeps reporting while the cursor is locked: use it for
    /// mouse-look.
    #[pyo3(get)]
    pub mouse_delta: (f64, f64),
    /// Modifier key state.
    #[pyo3(get)]
    pub modifiers: PyModifiers,
    /// Gamepad state and events.
    #[pyo3(get)]
    pub gamepads: PyGamepads,
    /// Fingers on the screen this frame, plus those that lifted this frame,
    /// in the order they landed. Without a touch screen the held left mouse
    /// button is finger 0.
    #[pyo3(get)]
    pub touches: Vec<PyTouch>,
}

/// One finger on the screen, from `ctx.input.touches`.
///
/// Three flags for one moment of a finger's life read best as flags.
#[allow(clippy::struct_excessive_bools)]
#[pyclass(name = "Touch", module = "automata._core", frozen)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PyTouch {
    /// A small number that stays the same while the finger is down: 0 for
    /// the first, the lowest free number for the next.
    #[pyo3(get)]
    pub finger: u32,
    /// Where it is, in pixels from the window's top-left (like `cursor`).
    #[pyo3(get)]
    pub position: (f64, f64),
    /// Where it landed.
    #[pyo3(get)]
    pub start: (f64, f64),
    /// It landed this frame.
    #[pyo3(get)]
    pub just_started: bool,
    /// It lifted this frame (its last frame in the list).
    #[pyo3(get)]
    pub just_ended: bool,
    /// It's the finger that also works as the left mouse button.
    #[pyo3(get)]
    pub primary: bool,
}

#[pymethods]
impl PyTouch {
    /// How far it has moved since it landed, `(dx, dy)`; `+y` is down.
    #[getter]
    fn moved(&self) -> (f64, f64) {
        (
            self.position.0 - self.start.0,
            self.position.1 - self.start.1,
        )
    }

    fn __repr__(&self) -> String {
        let state = if self.just_started {
            " started"
        } else if self.just_ended {
            " ended"
        } else {
            ""
        };
        format!(
            "Touch(finger={}, position=({}, {}){state})",
            self.finger, self.position.0, self.position.1
        )
    }
}

impl PyInput {
    /// Snapshots an engine input state and the gamepad state.
    pub fn snapshot(
        input: &InputState,
        gamepads: &Gamepads,
        gamepad_events: Vec<PyGamepadEvent>,
    ) -> Self {
        let modifiers = input.modifiers();
        let mut snapshot = Self {
            cursor: input.cursor_position(),
            scroll: input.scroll_delta(),
            mouse_delta: input.mouse_delta(),
            modifiers: PyModifiers {
                shift: modifiers.shift_key(),
                ctrl: modifiers.control_key(),
                alt: modifiers.alt_key(),
                super_key: modifiers.super_key(),
            },
            gamepads: PyGamepads::snapshot(gamepads, gamepad_events),
            touches: input
                .touches()
                .iter()
                .map(|t| PyTouch {
                    finger: t.finger,
                    position: t.position,
                    start: t.start,
                    just_started: t.just_started,
                    just_ended: t.ended,
                    primary: t.primary,
                })
                .collect(),
            ..Self::default()
        };
        for (name, code) in keys::all_keys() {
            if input.pressed(code) {
                snapshot.pressed.insert(name);
            }
            if input.just_pressed(code) {
                snapshot.just_pressed.insert(name);
            }
            if input.just_released(code) {
                snapshot.just_released.insert(name);
            }
        }
        for (name, button) in keys::all_buttons() {
            if input.button_pressed(button) {
                snapshot.buttons_pressed.insert(name);
            }
            if input.button_just_pressed(button) {
                snapshot.buttons_just_pressed.insert(name);
            }
            if input.button_just_released(button) {
                snapshot.buttons_just_released.insert(name);
            }
        }
        snapshot
    }
}

/// Sorted names, for the key-set getters.
fn sorted(set: &HashSet<&'static str>) -> Vec<&'static str> {
    let mut names: Vec<&'static str> = set.iter().copied().collect();
    names.sort_unstable();
    names
}

impl PyInput {
    /// Whether a key is held, by name. Internal: action-map evaluation.
    pub(crate) fn has_key_pressed(&self, name: &str) -> bool {
        self.pressed.contains(name)
    }

    /// Whether a key was pressed this frame, by name. Internal.
    pub(crate) fn has_key_just_pressed(&self, name: &str) -> bool {
        self.just_pressed.contains(name)
    }

    /// Whether a mouse button is held, by name. Internal.
    pub(crate) fn has_button_pressed(&self, name: &str) -> bool {
        self.buttons_pressed.contains(name)
    }

    /// Whether a mouse button was pressed this frame, by name. Internal.
    pub(crate) fn has_button_just_pressed(&self, name: &str) -> bool {
        self.buttons_just_pressed.contains(name)
    }

    /// Marks a key as held. Test-only: snapshot construction for unit tests.
    #[cfg(test)]
    pub(crate) fn press_key_for_test(&mut self, name: &'static str) {
        self.pressed.insert(name);
    }

    /// Marks a key as newly pressed this frame. Test-only.
    #[cfg(test)]
    pub(crate) fn press_key_just_for_test(&mut self, name: &'static str) {
        self.just_pressed.insert(name);
    }
}

/// Validates a key name, raising `KeyError` for unknown names.
fn check_key(name: &str) -> PyResult<()> {
    if keys::key_from_name(name).is_none() {
        return Err(PyKeyError::new_err(format!("unknown key {name:?}")));
    }
    Ok(())
}

/// Validates a mouse button name, raising `KeyError` for unknown names.
fn check_button(name: &str) -> PyResult<()> {
    if keys::button_from_name(name).is_none() {
        return Err(PyKeyError::new_err(format!(
            "unknown mouse button {name:?}"
        )));
    }
    Ok(())
}

#[pymethods]
impl PyInput {
    /// The names of the keys held, sorted (what a replay records).
    #[getter]
    fn keys_down(&self) -> Vec<&'static str> {
        sorted(&self.pressed)
    }

    /// The keys that went down this frame, sorted.
    #[getter]
    fn keys_just_pressed(&self) -> Vec<&'static str> {
        sorted(&self.just_pressed)
    }

    /// The keys that came up this frame, sorted.
    #[getter]
    fn keys_just_released(&self) -> Vec<&'static str> {
        sorted(&self.just_released)
    }

    /// The mouse buttons held, sorted.
    #[getter]
    fn buttons_down(&self) -> Vec<&'static str> {
        sorted(&self.buttons_pressed)
    }

    /// The mouse buttons that went down this frame, sorted.
    #[getter]
    fn buttons_just_pressed(&self) -> Vec<&'static str> {
        sorted(&self.buttons_just_pressed)
    }

    /// The mouse buttons that came up this frame, sorted.
    #[getter]
    fn buttons_just_released(&self) -> Vec<&'static str> {
        sorted(&self.buttons_just_released)
    }

    /// Whether the key is currently held.
    fn pressed(&self, key: &str) -> PyResult<bool> {
        check_key(key)?;
        Ok(self.pressed.contains(key))
    }

    /// Whether the key was pressed during this frame.
    fn just_pressed(&self, key: &str) -> PyResult<bool> {
        check_key(key)?;
        Ok(self.just_pressed.contains(key))
    }

    /// Whether the key was released during this frame.
    fn just_released(&self, key: &str) -> PyResult<bool> {
        check_key(key)?;
        Ok(self.just_released.contains(key))
    }

    /// Whether the mouse button is currently held.
    fn mouse_pressed(&self, button: &str) -> PyResult<bool> {
        check_button(button)?;
        Ok(self.buttons_pressed.contains(button))
    }

    /// Whether the mouse button was pressed during this frame.
    fn mouse_just_pressed(&self, button: &str) -> PyResult<bool> {
        check_button(button)?;
        Ok(self.buttons_just_pressed.contains(button))
    }

    /// Whether the mouse button was released during this frame.
    fn mouse_just_released(&self, button: &str) -> PyResult<bool> {
        check_button(button)?;
        Ok(self.buttons_just_released.contains(button))
    }
}

/// Shared store for Python-level resources (arbitrary Python objects,
/// keyed by name). Owned by the game; the per-frame view clones the handle.
pub type ResourceStore = Rc<RefCell<HashMap<String, Py<PyAny>>>>;

/// Named, game-owned storage for arbitrary Python objects.
///
/// Resources persist across frames and are destroyed with the game. Unlike
/// the scene view, reads and writes take effect immediately.
#[pyclass(name = "Resources", unsendable, module = "automata._core")]
#[derive(Debug, Clone)]
pub struct PyResources {
    store: ResourceStore,
}

impl PyResources {
    /// Wraps the game's resource store.
    pub fn new(store: ResourceStore) -> Self {
        Self { store }
    }
}

#[pymethods]
impl PyResources {
    /// Stores a value under `name`, replacing any previous value.
    fn set(&self, name: &str, value: Py<PyAny>) {
        self.store.borrow_mut().insert(name.to_owned(), value);
    }

    /// The value stored under `name`, or `None`.
    fn get(&self, py: Python<'_>, name: &str) -> Option<Py<PyAny>> {
        self.store
            .borrow()
            .get(name)
            .map(|value| value.clone_ref(py))
    }

    /// Removes and returns the value stored under `name`, or `None`.
    fn remove(&self, py: Python<'_>, name: &str) -> Option<Py<PyAny>> {
        let _ = py;
        self.store.borrow_mut().remove(name)
    }

    /// Removes all resources.
    fn clear(&self) {
        self.store.borrow_mut().clear();
    }

    /// The names of all stored resources.
    fn names(&self) -> Vec<String> {
        self.store.borrow().keys().cloned().collect()
    }

    fn __contains__(&self, name: &str) -> bool {
        self.store.borrow().contains_key(name)
    }

    fn __len__(&self) -> usize {
        self.store.borrow().len()
    }
}

/// Shared quit flag between the context and the game loop.
pub type QuitFlag = Rc<Cell<bool>>;

/// What a replay asked of the run during a frame (see [`RunControl`]).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct RunRequests {
    /// The next frame's time step (nanoseconds) and what drives the
    /// default vehicle controls.
    pub feed: Option<(Option<u64>, automata_core::DriveFeed)>,
    /// Whether this frame skips a skippable video, instead of the live
    /// input deciding.
    pub skip: Option<bool>,
    /// Start the simulation over after this frame.
    pub restart: bool,
}

/// Shared replay requests between the context and the game loop.
pub type RunQueue = Rc<RefCell<RunRequests>>;

/// `ctx.run`: the frame's exact clock and controls, and the levers a replay
/// pulls (see `automata.script_api.Replay`). Games use `ctx.replay`
/// instead.
#[pyclass(name = "RunControl", unsendable, module = "automata._core")]
#[derive(Debug, Clone)]
pub struct RunControl {
    /// This frame's time step in nanoseconds (`ctx.time.delta`, exactly).
    #[pyo3(get)]
    pub delta_ns: u64,
    /// The default vehicle controls `(throttle, steer, brake)` this frame
    /// drove vehicles with, or None.
    #[pyo3(get)]
    pub drive: Option<(f32, f32, f32)>,
    /// Whether the last frame skipped a skippable video.
    #[pyo3(get)]
    pub skipped: bool,
    /// Whether the run has a window (False: headless).
    #[pyo3(get)]
    pub windowed: bool,
    requests: RunQueue,
}

impl RunControl {
    /// The frame's run control.
    #[must_use]
    pub fn new(
        delta_ns: u64,
        drive: Option<[f32; 3]>,
        skipped: bool,
        windowed: bool,
        requests: RunQueue,
    ) -> Self {
        Self {
            delta_ns,
            drive: drive.map(|[t, s, b]| (t, s, b)),
            skipped,
            windowed,
            requests,
        }
    }
}

#[pymethods]
impl RunControl {
    /// Feeds the next frame: its time step in nanoseconds (None: the
    /// clock's) and, with `feed_drive`, the default vehicle controls
    /// (`drive` None: drive none).
    #[pyo3(signature = (delta_ns=None, drive=None, feed_drive=false))]
    fn feed(&self, delta_ns: Option<u64>, drive: Option<(f32, f32, f32)>, feed_drive: bool) {
        let drive = if feed_drive {
            automata_core::DriveFeed::Fed(drive.map(|(t, s, b)| [t, s, b]))
        } else {
            automata_core::DriveFeed::Live
        };
        self.requests.borrow_mut().feed = Some((delta_ns, drive));
    }

    /// Whether this frame skips a skippable full-screen video (instead of
    /// the live input deciding); None gives it back to the input.
    #[pyo3(signature = (skip=None))]
    fn skip_video(&self, skip: Option<bool>) {
        self.requests.borrow_mut().skip = skip;
    }

    /// Starts the simulation over once this frame's writes are applied:
    /// fresh physics worlds, no carried-over time, sounds and videos
    /// stopped, `ctx.resources` emptied. Load the scene again in the same
    /// frame (`ctx.scene.load`).
    fn restart(&self) {
        self.requests.borrow_mut().restart = true;
    }
}

/// The per-frame update context: timing, input, scene, events, resources,
/// and quit control.
///
/// Valid only inside the update callback; reads observe start-of-frame
/// state and writes are applied right after the callback returns.
#[pyclass(name = "FrameContext", unsendable, module = "automata._core")]
#[derive(Debug, Clone)]
pub struct FrameContext {
    /// Frame timing.
    #[pyo3(get)]
    pub time: FrameTime,
    /// Keyboard and mouse state.
    #[pyo3(get)]
    pub input: PyInput,
    /// Scene read view and write buffer.
    #[pyo3(get)]
    pub scene: SceneView,
    /// Event read view and send buffer.
    #[pyo3(get)]
    pub events: crate::events::PyEvents,
    /// 3D physics queries (raycasts, impulses, grounded).
    #[pyo3(get)]
    pub physics: crate::physics::PyPhysics,
    /// 2D physics queries.
    #[pyo3(get)]
    pub physics2d: crate::physics::PyPhysics2D,
    /// Audio playback and control.
    #[pyo3(get)]
    pub audio: crate::audio::PyAudio,
    /// Window size, HUD drawing and cursor lock.
    #[pyo3(get)]
    pub screen: crate::screen::PyScreen,
    /// Video Players: play, pause, skip, and where each video is.
    #[pyo3(get)]
    pub video: crate::video::PyVideo,
    /// The cutscene playing; play, skip and stop requests.
    #[pyo3(get)]
    pub cutscene: crate::cutscene::PyFrameCutscene,
    /// The weather now and where it's heading; changes to it.
    #[pyo3(get)]
    pub weather: crate::weather::PyFrameWeather,
    /// Projectiles: fire, steer, clear, count, and what they struck.
    #[pyo3(get)]
    pub projectiles: crate::projectiles::PyFrameProjectiles,
    /// The big world streaming: cells in, focus, memory for saves.
    #[pyo3(get)]
    pub world: crate::world_stream::PyFrameWorld,
    /// Named Python-object storage.
    #[pyo3(get)]
    pub resources: PyResources,
    /// The exact clock and the replay levers (see [`RunControl`]).
    #[pyo3(get)]
    pub run: Option<RunControl>,
    quit: QuitFlag,
}

impl FrameContext {
    /// Assembles the frame context from its parts.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        time: FrameTime,
        input: PyInput,
        scene: SceneView,
        events: crate::events::PyEvents,
        resources: PyResources,
        quit: QuitFlag,
        physics: crate::physics::PyPhysics,
        physics2d: crate::physics::PyPhysics2D,
        audio: crate::audio::PyAudio,
        screen: crate::screen::PyScreen,
    ) -> Self {
        Self {
            time,
            input,
            scene,
            events,
            physics,
            physics2d,
            audio,
            screen,
            video: crate::video::PyVideo::empty(),
            cutscene: crate::cutscene::PyFrameCutscene::empty(),
            weather: crate::weather::PyFrameWeather::empty(),
            projectiles: crate::projectiles::PyFrameProjectiles::empty(),
            world: crate::world_stream::PyFrameWorld::empty(),
            resources,
            run: None,
            quit,
        }
    }

    /// Gives the frame its `ctx.run`.
    #[must_use]
    pub fn with_run(mut self, run: RunControl) -> Self {
        self.run = Some(run);
        self
    }

    /// Gives the frame its `ctx.cutscene`.
    #[must_use]
    pub fn with_cutscene(mut self, cutscene: crate::cutscene::PyFrameCutscene) -> Self {
        self.cutscene = cutscene;
        self
    }

    /// Gives the frame its `ctx.weather`.
    #[must_use]
    pub fn with_weather(mut self, weather: crate::weather::PyFrameWeather) -> Self {
        self.weather = weather;
        self
    }

    /// Gives the frame its `ctx.projectiles`.
    #[must_use]
    pub fn with_projectiles(mut self, projectiles: crate::projectiles::PyFrameProjectiles) -> Self {
        self.projectiles = projectiles;
        self
    }

    /// Gives the frame its `ctx.world`.
    #[must_use]
    pub fn with_world(mut self, world: crate::world_stream::PyFrameWorld) -> Self {
        self.world = world;
        self
    }

    /// Gives the frame its `ctx.video`.
    #[must_use]
    pub fn with_video(mut self, video: crate::video::PyVideo) -> Self {
        self.video = video;
        self
    }
}

#[pymethods]
impl FrameContext {
    /// Requests game shutdown; the loop stops after this frame.
    fn quit(&self) {
        self.quit.set(true);
    }
}
