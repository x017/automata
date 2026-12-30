//! The `Game` class: engine lifecycle and the main loop driven by a Python
//! update callback.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use automata_core::{AppContext, Application, EngineConfig, WindowConfig, WindowMode};
use pyo3::prelude::*;

use crate::context::{
    FrameContext, FrameTime, PyInput, PyResources, ResourceStore, RunControl, RunQueue,
};
use crate::error::{core_error, AutomataError};
use crate::events::{EventOutbox, PyEvents};
use crate::scene::{apply_writes, load_staged, FrameWrites, PyScene, SceneView, WriteQueue};

/// The application: owns the engine, the loaded scene, and the main loop.
///
/// ```python
/// game = at.Game(title="Demo", resolution=(1280, 720))
/// game.load_scene(scene)
/// game.run(update)   # update(ctx) runs once per frame
/// ```
///
/// A game runs once: after `run` returns, the engine is shut down and a
/// second `run` raises `automata.Error`.
/// One `Game.headless_script` input event: `(frame, kind, what, x, y)`.
type ScriptedEvent = (u64, String, String, f64, f64);

#[pyclass(name = "Game", unsendable, module = "automata._core", subclass)]
pub struct PyGame {
    app: Application,
    resources: ResourceStore,
    /// Plays the scene's `AudioSource` components.
    sources: automata_core::AudioSourcePlayer,
    /// Plays the scene's `VideoPlayer` components.
    videos: automata_core::VideoPlayback,
    /// Images drawn by `ctx.screen`.
    hud: crate::screen::HudTextures,
    /// A stepped run's per-run state (see `run` on the web).
    stepped: Option<RunQueues>,
}

#[pymethods]
impl PyGame {
    /// Creates a game. With `headless=True` no window or GPU is created —
    /// the loop is sleep-paced; useful for tests, CI, and tooling.
    ///
    /// `clear_color=(r, g, b, a)` sets the color the window is cleared to
    /// each frame (components 0.0..=1.0); the default is a very dark blue.
    /// `graphics` is a quality preset: `"low"` (no shadows), `"medium"`,
    /// `"high"` (default), `"ultra"`, or `"beautiful"`. `render_scale`
    /// (0.5 to 1, native by default) draws the 3D scene smaller than the
    /// window and stretches it back — the setting to reach for when the
    /// GPU can't fill the window; see `ctx.settings.render_scale`.
    /// `fixed_delta` (headless only)
    /// advances every frame by exactly that many seconds instead of the
    /// measured time: deterministic tests, and benchmarks where a slow frame
    /// mustn't trigger catch-up physics steps.
    #[new]
    #[pyo3(signature = (title="AUTOMATA", resolution=(1280, 720), headless=false, resizable=true, vsync=true, log_filter=None, target_fps=None, clear_color=None, graphics=None, fixed_delta=None, render_scale=None))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        title: &str,
        resolution: (u32, u32),
        headless: bool,
        resizable: bool,
        vsync: bool,
        log_filter: Option<&str>,
        target_fps: Option<u32>,
        clear_color: Option<(f64, f64, f64, f64)>,
        graphics: Option<&str>,
        fixed_delta: Option<f32>,
        render_scale: Option<f32>,
    ) -> PyResult<Self> {
        if target_fps == Some(0) {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "target_fps must be positive; omit it to disable frame pacing",
            ));
        }
        if fixed_delta.is_some_and(|d| !(d.is_finite() && d > 0.0)) {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "fixed_delta must be a positive number of seconds",
            ));
        }
        let mut config = EngineConfig {
            window_mode: if headless {
                WindowMode::Headless
            } else {
                WindowMode::Windowed(WindowConfig {
                    size: resolution,
                    resizable,
                    vsync,
                })
            },
            target_fps,
            fixed_delta,
            ..EngineConfig::new(title)
        };
        if let Some(filter) = log_filter {
            filter.clone_into(&mut config.log_filter);
        }
        if let Some((r, g, b, a)) = clear_color {
            for component in [r, g, b, a] {
                if !(0.0..=1.0).contains(&component) {
                    return Err(pyo3::exceptions::PyValueError::new_err(
                        "clear_color components must be in 0.0..=1.0",
                    ));
                }
            }
            config.clear_color = automata_renderer::Color { r, g, b, a };
        }
        if let Some(quality) = graphics {
            config.graphics_quality = parse_quality(quality)?;
        }
        if let Some(scale) = render_scale {
            if !scale.is_finite() {
                return Err(pyo3::exceptions::PyValueError::new_err(
                    "render_scale must be a number from 0.5 to 1",
                ));
            }
            config.render_scale = scale.clamp(0.5, 1.0);
        }
        Ok(Self {
            app: Application::new(config),
            resources: Rc::new(RefCell::new(HashMap::new())),
            sources: automata_core::AudioSourcePlayer::new(),
            videos: automata_core::VideoPlayback::new(),
            hud: crate::screen::HudTextures::default(),
            stepped: None,
        })
    }

    /// The engine's lifecycle state: `"created"`, `"running"`, or
    /// `"shutdown"`.
    #[getter]
    fn state(&self) -> &'static str {
        match self.app.state() {
            automata_core::AppState::Created => "created",
            automata_core::AppState::Running => "running",
            automata_core::AppState::Shutdown => "shutdown",
        }
    }

    /// Scripts a headless run, before `run`: `input` is a list of
    /// `(frame, kind, what, x, y)` events (frame 1 is the first; kind
    /// `"down"`, `"up"` or `"move"`; `what` a key name like `"w"` or
    /// `"space"`, or a mouse button like `"mouse_left"`; `x, y` the cursor
    /// for `"move"`), pressed before that frame's update as if from the
    /// keyboard. `screenshots` is a list of `(frame, path)` PNGs to save,
    /// drawn `size` pixels big by an offscreen renderer (the game's
    /// `ctx.screen.size` then reports `size` too). See `captures` for how
    /// they went: without a GPU each says so and the run goes on.
    ///
    /// This is what `oberon run --headless --input … --screenshot …` uses.
    #[pyo3(signature = (input=None, screenshots=None, size=(1280, 720)))]
    fn headless_script(
        &mut self,
        input: Option<Vec<ScriptedEvent>>,
        screenshots: Option<Vec<(u64, std::path::PathBuf)>>,
        size: (u32, u32),
    ) -> PyResult<()> {
        use automata_core::headless::{Capture, InputAction, Screenshot, ScriptedInput};
        let bad = |m: String| pyo3::exceptions::PyValueError::new_err(m);
        if self.app.state() != automata_core::AppState::Created {
            return Err(bad("headless_script must be called before run".into()));
        }
        if size.0 == 0 || size.1 == 0 {
            return Err(bad("size must be at least 1x1 pixels".into()));
        }
        let mut script = Vec::new();
        for (frame, kind, what, x, y) in input.unwrap_or_default() {
            let action = InputAction::parse(&kind, &what, Some((x, y)))
                .map_err(|e| bad(format!("input on frame {frame}: {e}")))?;
            script.push(ScriptedInput { frame, action });
        }
        let shots: Vec<_> = screenshots
            .unwrap_or_default()
            .into_iter()
            .map(|(frame, path)| Screenshot { frame, path })
            .collect();
        let config = self.app.config_mut();
        config.input_script = script;
        config.capture = (!shots.is_empty()).then_some(Capture { size, shots });
        Ok(())
    }

    /// How the screenshots asked for by `headless_script` went, once `run`
    /// returns: `(frame, path, error)` with `error` `None` when saved.
    #[getter]
    fn captures(&self) -> Vec<(u64, std::path::PathBuf, Option<String>)> {
        self.app
            .captures()
            .iter()
            .map(|c| (c.frame, c.path.clone(), c.error.clone()))
            .collect()
    }

    /// Loads a staged scene into the engine, replacing the current one.
    ///
    /// Call it before `run`. While the game is running, the Python
    /// `Game.load_scene` switches scenes through `ctx.scene.load` instead
    /// (applied when the frame's callback returns).
    fn load_scene(&mut self, scene: &PyScene) {
        load_staged(self.app.world_mut().scene_mut(), scene.staged_entities());
    }

    /// Runs the main loop, calling `update(ctx)` once per frame.
    ///
    /// The loop ends when `ctx.quit()` is called, the window is closed, or
    /// `max_frames` is reached. Returns the total number of frames run.
    /// Engine failures raise `automata.Error`; exceptions raised by
    /// `update` stop the loop and propagate unchanged.
    ///
    /// On the web the browser owns the loop: `run` starts the game and
    /// returns 0 at once, and each animation frame runs one frame (see
    /// `Game.stepping` and `Game.on_finish`).
    #[pyo3(signature = (update, max_frames=None))]
    fn run(
        slf: &Bound<'_, Self>,
        py: Python<'_>,
        update: &Bound<'_, PyAny>,
        max_frames: Option<u64>,
    ) -> PyResult<u64> {
        let mut this = slf.borrow_mut();
        if this.app.state() != automata_core::AppState::Created {
            return Err(AutomataError::new_err(
                "this game has already run (or is running); create a new Game to run again",
            ));
        }
        crate::components::default_asset_root(py);
        let windowed = !matches!(this.app.config().window_mode, WindowMode::Headless);
        let run = RunQueues::new(
            &this.resources,
            update.clone().unbind(),
            max_frames,
            windowed,
        );
        if crate::stepped::driver().is_some()
            && !matches!(this.app.config().window_mode, WindowMode::Headless)
        {
            this.app.start_stepped().map_err(|err| core_error(&err))?;
            this.stepped = Some(run);
            drop(this);
            crate::stepped::set_running(Some(slf.clone().unbind()));
            return Ok(0);
        }
        let Self {
            app,
            sources,
            videos,
            hud,
            ..
        } = &mut *this;
        let mut update_error = None;
        let run_result = app.run(|ctx| {
            run.frame(py, ctx, (sources, videos), hud, &mut update_error);
        });
        run_result.map_err(|err| core_error(&err))?;
        if let Some(err) = update_error {
            return Err(err);
        }
        Ok(this.app.time().frame_count())
    }

    /// Whether this game is in a stepped run: started by `run`, with the
    /// platform (the browser) calling each frame.
    #[getter]
    fn stepping(&self) -> bool {
        self.app.is_stepping()
    }

    /// Calls `callback()` when a stepped run ends — the cleanup that would
    /// follow `run` on desktop. Outside a stepped run it is called at once.
    fn on_finish(&mut self, callback: &Bound<'_, PyAny>) -> PyResult<()> {
        match self.stepped.as_mut() {
            Some(run) => {
                run.finish_hooks.push(callback.clone().unbind());
                Ok(())
            }
            None => callback.call0().map(drop),
        }
    }

    /// Runs one frame of a stepped run with the platform's step driver.
    /// Returns whether the game goes on; once it ends (quit, `max_frames`,
    /// or an exception from `update`, which this re-raises), the engine
    /// shuts down and the `on_finish` callbacks run.
    pub(crate) fn step(slf: &Bound<'_, Self>, py: Python<'_>) -> PyResult<bool> {
        let Some(drive) = crate::stepped::driver() else {
            return Err(AutomataError::new_err("no step driver on this platform"));
        };
        let mut this = slf.borrow_mut();
        let Self {
            app,
            sources,
            videos,
            hud,
            stepped,
            ..
        } = &mut *this;
        let Some(run) = stepped.as_mut() else {
            return Err(AutomataError::new_err("this game is not in a stepped run"));
        };
        let mut update_error = None;
        let step = app
            .step(
                |ctx| run.frame(py, ctx, (sources, videos), hud, &mut update_error),
                drive,
            )
            .map_err(|err| core_error(&err))?;
        let finished = step == automata_core::platform::FrameStep::Quit || update_error.is_some();
        if !finished {
            return Ok(true);
        }
        app.finish_stepped();
        let hooks = stepped
            .take()
            .map(|run| run.finish_hooks)
            .unwrap_or_default();
        drop(this);
        crate::stepped::clear_running(slf);
        let mut result = update_error.map_or(Ok(false), Err);
        for hook in hooks {
            if let Err(err) = hook.call0(py) {
                if result.is_ok() {
                    result = Err(err);
                }
            }
        }
        result
    }

    /// Requests shutdown from outside the update callback (for example from
    /// a signal handler thread that marshals back onto this one).
    fn quit(&mut self) {
        self.app.request_quit();
    }

    /// Serializes the live world — the scene as it currently stands, not as
    /// it was staged — to RON text. A streamed world's cells stay out:
    /// they come from their files, with what changed in the world's memory.
    ///
    /// For Oberon this is the save path: physics has run, transforms have
    /// moved, and the file captures the world as it is now.
    fn scene_to_ron(&self) -> PyResult<String> {
        let file =
            automata_core::scene_file::SceneFile::from_world(self.app.world().scene().world());
        file.to_ron()
            .map_err(|err| pyo3::exceptions::PyValueError::new_err(err.to_string()))
    }

    /// Saves the live world to `path` as a RON scene file.
    fn save_scene(&self, path: &str) -> PyResult<()> {
        let text = self.scene_to_ron()?;
        std::fs::write(path, text)
            .map_err(|err| pyo3::exceptions::PyIOError::new_err(err.to_string()))
    }
}

/// What a run keeps between frames on the Python side: the update
/// callback and the queues its frame context writes into.
struct RunQueues {
    update: Py<PyAny>,
    max_frames: Option<u64>,
    quit: crate::context::QuitFlag,
    writes: WriteQueue,
    physics_queue: crate::physics::PhysicsQueue,
    outbox: EventOutbox,
    resources: ResourceStore,
    screen: crate::screen::ScreenQueue,
    audio_commands: crate::audio::AudioCommands,
    video_commands: crate::video::VideoCommands,
    cutscene_commands: crate::cutscene::CutsceneCommands,
    weather_commands: crate::weather::WeatherCommands,
    /// `ctx.world` requests and the memory a save asked for.
    world_commands: crate::world_stream::WorldQueues,
    /// `ctx.projectiles` requests and the hits handed out.
    projectiles: crate::projectiles::ProjectileQueue,
    /// `ctx.time` changes to the time scale and freezes.
    clock_requests: crate::context::ClockQueue,
    /// `Game.on_finish` callbacks, for a stepped run.
    finish_hooks: Vec<Py<PyAny>>,
    /// Replication, once scripts host or join a game.
    net: RefCell<Option<NetRun>>,
    /// What a replay asks of the run (`ctx.run`).
    run_requests: RunQueue,
    /// Whether the last frame skipped a video (`ctx.run.skipped`).
    last_skip: Cell<bool>,
    /// Whether the run has a window.
    windowed: bool,
}

/// A network game the scene is replicated over.
struct NetRun {
    session: crate::net::SharedSession,
    replicator: automata_core::Replicator,
}

impl RunQueues {
    fn new(
        resources: &ResourceStore,
        update: Py<PyAny>,
        max_frames: Option<u64>,
        windowed: bool,
    ) -> Self {
        Self {
            update,
            max_frames,
            quit: Rc::new(Cell::new(false)),
            writes: Rc::new(RefCell::new(FrameWrites::default())),
            physics_queue: Rc::new(RefCell::new(crate::physics::PhysicsFrame::default())),
            outbox: Rc::new(RefCell::new(Vec::new())),
            resources: Rc::clone(resources),
            screen: Rc::default(),
            audio_commands: Rc::default(),
            video_commands: Rc::default(),
            cutscene_commands: Rc::default(),
            weather_commands: Rc::default(),
            world_commands: Rc::default(),
            projectiles: Rc::default(),
            clock_requests: Rc::default(),
            finish_hooks: Vec::new(),
            net: RefCell::new(None),
            run_requests: Rc::default(),
            last_skip: Cell::new(false),
            windowed,
        }
    }

    /// One frame: the Python update, then a quit request when the game
    /// quit, raised, or reached `max_frames`.
    fn frame(
        &self,
        py: Python<'_>,
        ctx: &mut AppContext<'_>,
        (sources, videos): (
            &mut automata_core::AudioSourcePlayer,
            &mut automata_core::VideoPlayback,
        ),
        hud: &mut crate::screen::HudTextures,
        update_error: &mut Option<PyErr>,
    ) {
        let mut net = self.net.borrow_mut();
        let mut extras = FrameExtras {
            sources,
            videos,
            hud,
            screen: &self.screen,
            audio_commands: &self.audio_commands,
            video_commands: &self.video_commands,
            cutscene_commands: &self.cutscene_commands,
            weather_commands: &self.weather_commands,
            world_commands: &self.world_commands,
            projectiles: &self.projectiles,
            clock: &self.clock_requests,
            net: &mut net,
            run: &self.run_requests,
            last_skip: &self.last_skip,
            windowed: self.windowed,
        };
        run_python_frame(
            ctx,
            self.update.bind(py),
            &self.quit,
            &self.writes,
            &self.physics_queue,
            &self.outbox,
            &self.resources,
            &mut extras,
            update_error,
        );
        let hit_limit = self
            .max_frames
            .is_some_and(|limit| ctx.time().frame_count() >= limit);
        if self.quit.get() || update_error.is_some() || hit_limit {
            ctx.request_quit();
        }
    }
}

/// Per-run state beyond the basic queues: audio sources, videos and the
/// screen.
struct FrameExtras<'a> {
    sources: &'a mut automata_core::AudioSourcePlayer,
    videos: &'a mut automata_core::VideoPlayback,
    hud: &'a mut crate::screen::HudTextures,
    screen: &'a crate::screen::ScreenQueue,
    audio_commands: &'a crate::audio::AudioCommands,
    video_commands: &'a crate::video::VideoCommands,
    cutscene_commands: &'a crate::cutscene::CutsceneCommands,
    weather_commands: &'a crate::weather::WeatherCommands,
    world_commands: &'a crate::world_stream::WorldQueues,
    projectiles: &'a crate::projectiles::ProjectileQueue,
    clock: &'a crate::context::ClockQueue,
    net: &'a mut Option<NetRun>,
    run: &'a RunQueue,
    last_skip: &'a Cell<bool>,
    windowed: bool,
}

/// Applies the frame's queued physics changes (and raycasts), and Show
/// Colliders if a script switched it.
fn apply_physics(ctx: &mut AppContext<'_>, physics_queue: &crate::physics::PhysicsQueue) {
    let (w3, w2, scene) = ctx.world_state_mut().physics_parts();
    crate::physics::apply_physics_ops(w3, w2, scene.world_mut(), physics_queue);
    let debug = physics_queue.borrow_mut().debug.take();
    if let Some(on) = debug {
        ctx.world_state_mut().set_physics_debug(on);
    }
}

/// A plain Game's cutscene fade, bars and subtitle (as of the frame's start,
/// like `ctx.cutscene`), unless the script host drew them.
fn cutscene_overlay(
    ctx: &mut AppContext<'_>,
    commands: &crate::cutscene::CutsceneCommands,
    size: (u32, u32),
) -> Vec<crate::screen::HudItem> {
    if commands
        .borrow()
        .contains(&crate::cutscene::CutsceneCommand::OverlayDrawn)
    {
        return Vec::new();
    }
    crate::cutscene::overlay_items(ctx.scene().world(), size)
}

/// Carries out `ctx.cutscene`'s requests, logging what went wrong.
fn apply_cutscene_queue(ctx: &mut AppContext<'_>, commands: &crate::cutscene::CutsceneCommands) {
    for problem in crate::cutscene::apply_cutscene_commands(ctx.scene().world_mut(), commands) {
        tracing::warn!("{problem}");
        eprintln!("automata: {problem}");
    }
}

/// `ctx.audio` for the frame: the engine's sounds and the Audio Sources
/// playing.
fn frame_audio(ctx: &mut AppContext<'_>, extras: &FrameExtras<'_>) -> crate::audio::PyAudio {
    let playing: std::collections::HashSet<u64> = ctx
        .scene()
        .world()
        .query::<(automata_scene::Entity, &automata_core::AudioSource)>()
        .iter()
        .map(|(e, _)| e)
        .filter(|e| extras.sources.is_playing(*e))
        .map(|e| e.to_bits().get())
        .collect();
    crate::audio::PyAudio::for_frame(ctx.audio(), Rc::clone(extras.audio_commands), playing)
}

/// Runs one frame's Python update and applies the buffered writes.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn run_python_frame(
    ctx: &mut AppContext<'_>,
    update: &Bound<'_, PyAny>,
    quit: &crate::context::QuitFlag,
    writes: &WriteQueue,
    physics_queue: &crate::physics::PhysicsQueue,
    outbox: &EventOutbox,
    resources: &ResourceStore,
    extras: &mut FrameExtras<'_>,
    update_error: &mut Option<PyErr>,
) {
    let (physics, physics2d) = frame_physics(ctx, physics_queue);
    let physics = physics.with_rewinds(rewinds(ctx, extras.net.as_ref()));
    let gamepad_events = crate::gamepads::PyGamepadEvent::convert_all(
        ctx.events().read::<automata_input::GamepadEvent>().cloned(),
    );
    let audio = frame_audio(ctx, extras);
    let root = automata_assets::root();
    // Headless runs have no surface; report the default window size.
    let size = ctx
        .renderer()
        .map_or((1280, 720), automata_renderer::Renderer::size);
    let screen = crate::screen::PyScreen::new(
        size,
        ctx.world_state().cursor_locked(),
        ctx.world_state().graphics_quality(),
        ctx.world_state().render_scale(),
        root.clone(),
        Rc::clone(extras.screen),
    );
    let frame = FrameContext::new(
        FrameTime::new(
            ctx.time(),
            *ctx.world_state().clock(),
            Rc::clone(extras.clock),
        ),
        PyInput::snapshot(ctx.input(), ctx.gamepads(), gamepad_events),
        SceneView::snapshot(ctx.scene(), Rc::clone(writes)),
        PyEvents::snapshot(ctx.events(), Rc::clone(outbox)),
        PyResources::new(Rc::clone(resources)),
        Rc::clone(quit),
        physics,
        physics2d,
        audio,
        screen,
    )
    .with_video(crate::video::PyVideo::for_frame(
        extras.videos,
        Rc::clone(extras.video_commands),
    ))
    .with_cutscene(crate::cutscene::PyFrameCutscene::for_frame(
        ctx.scene().world(),
        Rc::clone(extras.cutscene_commands),
    ))
    .with_weather(crate::weather::PyFrameWeather::for_frame(
        ctx.scene().world(),
        Rc::clone(extras.weather_commands),
    ))
    .with_world(crate::world_stream::PyFrameWorld::for_frame(
        ctx.world_state().streaming(),
        Rc::clone(extras.world_commands),
    ))
    .with_projectiles(crate::projectiles::PyFrameProjectiles::for_frame(
        ctx.world_state().scene().world(),
        ctx.world_state().events(),
        Rc::clone(extras.projectiles),
    ))
    .with_run(RunControl::new(
        u64::try_from(ctx.time().delta().as_nanos()).unwrap_or(u64::MAX),
        ctx.world_state().last_drive(),
        extras.last_skip.get(),
        extras.windowed,
        Rc::clone(extras.run),
    ));

    let call_result = update.call1((frame,));

    // Writes recorded by the callback are applied even when it raised, so
    // error-recovery paths see a consistent world.
    let session = writes.borrow_mut().net.take();
    if let Some(session) = session {
        *extras.net = Some(NetRun {
            session,
            replicator: automata_core::Replicator::new(),
        });
    }
    let overlay = cutscene_overlay(ctx, extras.cutscene_commands, size);
    apply_writes(ctx.scene(), writes);
    apply_cutscene_queue(ctx, extras.cutscene_commands);
    crate::weather::apply_weather_commands(ctx.scene().world_mut(), extras.weather_commands);
    {
        let (streaming, world) = ctx.world_state_mut().streaming_mut();
        crate::world_stream::apply_world_commands(streaming, world, extras.world_commands);
    }
    crate::projectiles::apply_projectile_commands(ctx.scene().world_mut(), extras.projectiles);
    let clock = std::mem::take(&mut *extras.clock.borrow_mut());
    clock.apply(ctx.world_state_mut().clock_mut());
    let skip = apply_run_requests(ctx, extras, physics_queue, resources);
    replicate(ctx, extras.net.as_mut());
    PyEvents::flush(ctx.events(), outbox);

    run_audio_sources(ctx, extras, root.as_deref());
    run_videos(ctx, extras, root.as_deref(), skip);
    // The screen: cursor lock and this frame's HUD.
    let mut frame = std::mem::take(&mut *extras.screen.borrow_mut());
    frame.items.extend(overlay);
    if let Some(locked) = frame.lock {
        ctx.world_state_mut().set_cursor_locked(locked);
    }
    if let Some(quality) = frame.graphics {
        ctx.world_state_mut().set_graphics_quality(quality);
    }
    if let Some(scale) = frame.render_scale {
        ctx.world_state_mut().set_render_scale(scale);
    }
    if !frame.pictures.is_empty() {
        let pictures = std::mem::take(&mut frame.pictures);
        let world = ctx.world_state_mut();
        for path in pictures {
            world.save_picture(path);
        }
    }
    if !frame.items.is_empty() {
        let sprites = ctx
            .renderer()
            .map(|r| extras.hud.sprites(r, &frame.items))
            .unwrap_or_default();
        for sprite in sprites {
            ctx.draw().screen_sprite(sprite);
        }
    }

    if let Err(err) = call_result {
        // Ctrl+C (or a dedicated server's SIGTERM) is how a run is stopped,
        // not an error; the caller still sees it.
        if !err.is_instance_of::<pyo3::exceptions::PyKeyboardInterrupt>(update.py()) {
            // Debug only: the caller gets the error and reports it (run_scene
            // shows the script's lines and a hint), so this would say it twice.
            tracing::debug!(error = %err, "python update callback raised");
        }
        *update_error = Some(err);
    }
}

/// The frame's `ctx.physics` and `ctx.physics2d`.
fn frame_physics(
    ctx: &AppContext<'_>,
    physics_queue: &crate::physics::PhysicsQueue,
) -> (crate::physics::PyPhysics, crate::physics::PyPhysics2D) {
    let world = ctx.world_state();
    let scene_world = world.scene().world();
    (
        crate::physics::PyPhysics::snapshot(
            world.physics3d_ref(),
            scene_world,
            Rc::clone(physics_queue),
        )
        .with_nav(world.nav().cloned())
        .with_2d(world.physics2d_ref())
        .with_debug(world.physics_debug()),
        crate::physics::PyPhysics2D::snapshot(
            world.physics2d_ref(),
            scene_world,
            Rc::clone(physics_queue),
        ),
    )
}

/// On a network game's server: for each player whose screen lags behind,
/// how the network objects (and their children) move back to where that
/// player saw them, for `ctx.physics.raycast(..., at=player)`.
fn rewinds(ctx: &AppContext<'_>, net: Option<&NetRun>) -> crate::physics::Rewinds {
    let Some(run) = net else {
        return crate::physics::Rewinds::new();
    };
    let now = ctx.time().elapsed_seconds();
    let world = ctx.world_state().scene().world();
    run.replicator
        .lagged_players()
        .into_iter()
        .map(|p| (p, run.replicator.rewind_motions(world, p, now)))
        .filter(|(_, m)| !m.is_empty())
        .collect()
}

/// What the frame's `ctx.run` asked (a replay playing): start over, or
/// the frame's physics changes as usual; then the next frame's feed.
/// Returns the video skip it asked for.
fn apply_run_requests(
    ctx: &mut AppContext<'_>,
    extras: &mut FrameExtras<'_>,
    physics_queue: &crate::physics::PhysicsQueue,
    resources: &ResourceStore,
) -> Option<bool> {
    let requests = std::mem::take(&mut *extras.run.borrow_mut());
    if requests.restart {
        restart_simulation(ctx, extras, physics_queue, resources);
    } else {
        apply_physics(ctx, physics_queue);
    }
    if let Some((delta, drive)) = requests.feed {
        ctx.world_state_mut()
            .feed_next_frame(automata_core::FrameFeed {
                delta: delta.map(std::time::Duration::from_nanos),
                drive,
            });
    }
    requests.skip
}

/// A replay starts the run over (`ctx.run.restart()`): fresh physics, no
/// queued physics changes, sounds and videos stopped, resources emptied.
fn restart_simulation(
    ctx: &mut AppContext<'_>,
    extras: &mut FrameExtras<'_>,
    physics_queue: &crate::physics::PhysicsQueue,
    resources: &ResourceStore,
) {
    ctx.world_state_mut().reset_simulation();
    *physics_queue.borrow_mut() = crate::physics::PhysicsFrame::default();
    resources.borrow_mut().clear();
    let audio = ctx.audio();
    let mut audio = audio.borrow_mut();
    extras.sources.stop_all(&mut audio);
    extras.videos.stop_all(&mut audio);
}

/// Keeps the scene's network objects in step with the other players'.
fn replicate(ctx: &mut AppContext<'_>, net: Option<&mut NetRun>) {
    let Some(run) = net else {
        return;
    };
    let now = ctx.time().elapsed_seconds();
    let (physics, _, scene) = ctx.world_state_mut().physics_parts();
    let mut host = automata_core::net::WorldHost {
        world: scene.world_mut(),
        root: crate::serialize::link_root(),
        physics: Some(physics),
    };
    let mut session = run.session.0.borrow_mut();
    for problem in run.replicator.update(&mut host, &mut session, now) {
        tracing::warn!("{problem}");
        eprintln!("automata: {problem}");
    }
}

/// Audio sources: play-on-start, script requests, distance fading.
fn run_audio_sources(
    ctx: &mut AppContext<'_>,
    extras: &mut FrameExtras<'_>,
    root: Option<&std::path::Path>,
) {
    let commands = std::mem::take(&mut *extras.audio_commands.borrow_mut());
    {
        let audio = ctx.audio();
        let mut audio = audio.borrow_mut();
        for message in extras
            .sources
            .update(ctx.scene().world(), &mut audio, root, commands)
        {
            tracing::warn!("{message}");
            eprintln!("automata: {message}");
        }
    }
}

/// Video players: play-on-start, script requests, skipping, the clocks;
/// then the frames onto textures and meshes, and full-screen videos
/// drawn (under the HUD, which is drawn after).
fn run_videos(
    ctx: &mut AppContext<'_>,
    extras: &mut FrameExtras<'_>,
    root: Option<&std::path::Path>,
    fed_skip: Option<bool>,
) {
    let mut commands = ctx.world_state_mut().take_cutscene_videos();
    commands.append(&mut extras.video_commands.borrow_mut());
    let dt = ctx.time().delta().as_secs_f64();
    let skip = fed_skip.unwrap_or_else(|| {
        automata_core::video::skip_pressed(
            ctx.input(),
            ctx.world_state()
                .events()
                .read::<automata_input::GamepadEvent>(),
        )
    });
    extras.last_skip.set(skip);
    let update = {
        let audio = ctx.audio();
        let mut audio = audio.borrow_mut();
        extras
            .videos
            .update(ctx.scene().world(), &mut audio, root, dt, skip, commands)
    };
    for message in update.messages {
        tracing::warn!("{message}");
        eprintln!("automata: {message}");
    }
    let Some(renderer) = ctx.renderer() else {
        return;
    };
    let size = renderer.size();
    extras
        .videos
        .present(ctx.world_state().scene().world(), renderer);
    extras.videos.draw(ctx.draw(), size);
}

/// Parses a graphics quality name (`"low"` … `"beautiful"`).
pub(crate) fn parse_quality(name: &str) -> PyResult<automata_renderer::GraphicsQuality> {
    automata_renderer::GraphicsQuality::ALL
        .into_iter()
        .find(|q| quality_name(*q) == name)
        .ok_or_else(|| {
            pyo3::exceptions::PyValueError::new_err(format!(
                "unknown graphics quality {name:?}; expected \"low\", \
                 \"medium\", \"high\", \"ultra\", or \"beautiful\""
            ))
        })
}

/// The Python name of a graphics quality (`"high"`).
pub(crate) fn quality_name(quality: automata_renderer::GraphicsQuality) -> &'static str {
    use automata_renderer::GraphicsQuality as Q;
    match quality {
        Q::Low => "low",
        Q::Medium => "medium",
        Q::High => "high",
        Q::Ultra => "ultra",
        Q::Beautiful => "beautiful",
    }
}

impl std::fmt::Debug for PyGame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Game")
            .field("state", &self.app.state())
            .finish_non_exhaustive()
    }
}
