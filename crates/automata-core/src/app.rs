//! Application lifecycle and the main loop.
//!
//! An [`Application`] moves through a strict lifecycle:
//!
//! ```text
//! Created ──run()──▶ Running ──quit requested / window closed──▶ Shutdown
//! ```
//!
//! Each state transition is logged. Running an application more than once is
//! an error: resources are torn down during shutdown and cannot be reused.
//!
//! The loop is driven by the winit event loop in
//! [`WindowMode::Windowed`] and by a sleep-paced headless loop in
//! [`WindowMode::Headless`]; the public API is identical either way.

use std::cell::RefCell;
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use automata_input::InputState;
use automata_scene::{Events, Resources, Scene};
use tracing::{debug, info, warn};

use crate::config::EngineConfig;
use crate::error::{Error, Result};
use crate::logging;
use crate::time::Time;
use crate::window::WindowMode;

/// Shared handle to the audio engine, cloned into per-frame views.
pub type SharedAudio = Rc<RefCell<automata_audio::AudioEngine>>;

/// Lifecycle state of an [`Application`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppState {
    /// The application has been created but its main loop has not run yet.
    Created,
    /// The main loop is currently running.
    Running,
    /// The main loop has exited and the application has shut down.
    Shutdown,
}

/// The most physics steps one frame runs (catching up after a slow frame).
const MAX_PHYSICS_STEPS: u32 = 5;

/// How a runner's frames drive physics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PhysicsClock {
    /// Steps follow the frame's real (or fixed) time, so the game runs at
    /// the same speed at any frame rate. `smooth` shows bodies between
    /// steps ([`automata_physics::MotionSmoothing`]); only frames that
    /// are drawn need it.
    RealTime { smooth: bool },
    /// One step per frame: headless runs going flat out (no frame pacing
    /// and no fixed delta), where real time has no meaning and tests count
    /// frames.
    EveryFrame,
}

/// Engine state shared with the game each frame: the ECS scene, the event
/// queue, and the resource store.
///
/// Owned by [`Application`]; borrowed by [`AppContext`] during the update
/// callback. This is a single aggregate so the frame-context constructor
/// stays small.
#[derive(Default)]
#[allow(clippy::struct_excessive_bools)] // independent switches, not a state machine
pub struct WorldState {
    scene: Scene,
    events: Events,
    resources: Resources,
    physics3d: automata_physics::PhysicsWorld3D,
    physics2d: automata_physics::PhysicsWorld2D,
    physics_accumulator: f32,
    /// Fractions of a step that headless frames going flat out
    /// ([`PhysicsClock::EveryFrame`]) owe, in slow motion.
    physics_credit: f32,
    /// The world's time scale and freezes.
    clock: automata_scene::GameClock,
    /// Shows bodies between physics steps (see [`PhysicsClock`]).
    smoothing: automata_physics::MotionSmoothing,
    audio: SharedAudio,
    cursor_locked: bool,
    graphics_quality: automata_renderer::GraphicsQuality,
    graphics_changed: bool,
    /// How much of the window the scene renders at, 0.5 to 1; 0 until
    /// [`Application`] fills it in from the config, which reads as 1 (see
    /// [`WorldState::set_render_scale`]).
    render_scale: f32,
    render_scale_changed: bool,
    /// The scene's navigation mesh, once the first physics step got it
    /// ready (see [`automata_nav::scene::prepare`]).
    nav: Option<std::sync::Arc<automata_nav::NavMesh>>,
    /// Whether the scene's navigation was got ready.
    nav_ready: bool,
    /// Whether colliders are drawn over the frame (`ctx.physics.debug`).
    physics_debug: bool,
    /// What a replay feeds the next frame (see [`FrameFeed`]).
    feed: Option<FrameFeed>,
    /// The default vehicle controls the last frame used (see
    /// [`WorldState::last_drive`]).
    last_drive: Option<[f32; 3]>,
    /// The cutscenes' sounds (see [`WorldState::run_cutscenes`]).
    cutscene_audio: crate::cutscene::CutsceneAudio,
    /// Cutscenes' video requests, for whoever plays the videos.
    cutscene_videos: Vec<crate::VideoCommand>,
    /// The weather's rain, wind and thunder (see
    /// [`WorldState::step_weather`]).
    weather_audio: crate::weather::WeatherAudio,
    /// The big world streaming in cells, if the scene has a World
    /// Streamer (see [`WorldState::step_streaming`]).
    streaming: crate::world_stream::Streaming,
    /// Save slots' pictures asked for this frame, drawn by the windowed
    /// runtime after the frame they belong to
    /// (see [`WorldState::take_pictures`]).
    pictures: Vec<std::path::PathBuf>,
}

/// What a replay feeds the next frame in place of the measured clock and
/// the live controls, so a recorded run plays back exactly
/// ([`WorldState::feed_next_frame`]).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FrameFeed {
    /// The frame's time step, instead of the measured (or fixed) one.
    pub delta: Option<Duration>,
    /// What drives vehicles' default controls this frame.
    pub drive: DriveFeed,
}

/// What drives vehicles' default controls in a frame (see [`FrameFeed`]).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum DriveFeed {
    /// The keyboard and gamepads (headless runs: nothing).
    #[default]
    Live,
    /// A replay's controls, `[throttle, steer, brake]`, or none (no
    /// vehicle was driven).
    Fed(Option<[f32; 3]>),
}

impl WorldState {
    /// Whether the game asked for the cursor to be locked (hidden and held
    /// in the window, for mouse-look). The windowed runtime applies it.
    #[must_use]
    pub fn cursor_locked(&self) -> bool {
        self.cursor_locked
    }

    /// Whether the game shows its colliders (**Show Colliders**, what
    /// scripts set with `ctx.physics.debug = True`). The windowed runtime
    /// draws them over each frame.
    #[must_use]
    pub fn physics_debug(&self) -> bool {
        self.physics_debug
    }

    /// Shows or hides the colliders over the frame.
    pub fn set_physics_debug(&mut self, on: bool) {
        self.physics_debug = on;
    }

    /// Locks (hides and captures) or releases the cursor.
    pub fn set_cursor_locked(&mut self, locked: bool) {
        self.cursor_locked = locked;
    }

    /// Asks for a picture of this frame at `path` (a PNG), written once the
    /// frame it belongs to is drawn: a save slot's thumbnail. The windowed
    /// runtime draws it; a headless run never asks.
    pub fn save_picture(&mut self, path: std::path::PathBuf) {
        self.pictures.push(path);
    }

    /// The pictures asked for since the last call, for the runtime to draw.
    pub fn take_pictures(&mut self) -> Vec<std::path::PathBuf> {
        std::mem::take(&mut self.pictures)
    }

    /// The graphics quality preset in use (starts as
    /// [`EngineConfig::graphics_quality`]).
    #[must_use]
    pub fn graphics_quality(&self) -> automata_renderer::GraphicsQuality {
        self.graphics_quality
    }

    /// Switches the graphics quality preset at runtime. The windowed
    /// runtime applies it before the next frame renders (rebuilding the
    /// shadow maps and pipelines that change); headless runs only record it.
    pub fn set_graphics_quality(&mut self, quality: automata_renderer::GraphicsQuality) {
        if quality != self.graphics_quality {
            self.graphics_quality = quality;
            self.graphics_changed = true;
        }
    }

    /// Returns the quality set since the last call, if it changed (for the
    /// runtime that owns the renderer).
    pub(crate) fn take_graphics_change(&mut self) -> Option<automata_renderer::GraphicsQuality> {
        std::mem::take(&mut self.graphics_changed).then_some(self.graphics_quality)
    }

    /// How much of the window's pixels the scene is drawn at (starts as
    /// [`EngineConfig::render_scale`]): `0.5` to `1.0`, native by default.
    #[must_use]
    pub fn render_scale(&self) -> f32 {
        if self.render_scale == 0.0 {
            1.0
        } else {
            self.render_scale
        }
    }

    /// Draws the scene at `scale` of the window and stretches the result
    /// back, which is where the frame time comes back on a GPU that can't
    /// fill the window; `0.5` to `1.0`, clamped. Only the `beautiful`
    /// preset draws below native, since it's the one with an offscreen
    /// scene to stretch. The windowed runtime applies it before the next
    /// frame renders; headless runs only record it.
    #[allow(clippy::float_cmp)] // exact compare: snapping to a step is not a change
    pub fn set_render_scale(&mut self, scale: f32) {
        let scale = if scale.is_finite() {
            scale.clamp(0.5, 1.0)
        } else {
            1.0
        };
        if scale != self.render_scale() {
            self.render_scale = scale;
            self.render_scale_changed = true;
        }
    }

    /// Returns the render scale set since the last call, if it changed (for
    /// the runtime that owns the renderer).
    pub(crate) fn take_render_scale_change(&mut self) -> Option<f32> {
        std::mem::take(&mut self.render_scale_changed).then_some(self.render_scale())
    }

    /// The active scene.
    #[must_use]
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// The active scene, mutably.
    #[must_use]
    pub fn scene_mut(&mut self) -> &mut Scene {
        &mut self.scene
    }

    /// The event queue.
    #[must_use]
    pub fn events(&self) -> &Events {
        &self.events
    }

    /// The event queue, mutably.
    #[must_use]
    pub fn events_mut(&mut self) -> &mut Events {
        &mut self.events
    }

    /// The shared resource store.
    #[must_use]
    pub fn resources(&self) -> &Resources {
        &self.resources
    }

    /// The shared resource store, mutably.
    #[must_use]
    pub fn resources_mut(&mut self) -> &mut Resources {
        &mut self.resources
    }

    /// The 3D physics world (queries and impulses; stepping is engine-side).
    #[must_use]
    pub fn physics3d(&mut self) -> &mut automata_physics::PhysicsWorld3D {
        &mut self.physics3d
    }

    /// The 2D physics world (queries and impulses; stepping is engine-side).
    #[must_use]
    pub fn physics2d(&mut self) -> &mut automata_physics::PhysicsWorld2D {
        &mut self.physics2d
    }

    /// The 3D physics world, read-only (for frame snapshots).
    #[must_use]
    pub fn physics3d_ref(&self) -> &automata_physics::PhysicsWorld3D {
        &self.physics3d
    }

    /// Runs the scene's particle emitters for `dt` seconds; particles that
    /// collide hit the 3D physics world's colliders (sensors aside) as well
    /// as their emitter's floor.
    pub fn simulate_particles(&mut self, dt: f32) {
        automata_physics::simulate_particles(self.scene.world_mut(), &self.physics3d, dt);
    }

    /// Advances the scene's animations by `dt` seconds (see
    /// [`automata_scene::animate`]; sprite clips and 2D camera follows
    /// too), feet standing on the physics
    /// colliders (or, in a world without any, on the meshes).
    pub fn animate(&mut self, dt: f32) {
        let world = self.scene.world_mut();
        automata_scene::animate_sprites(world, dt);
        automata_scene::follow_cameras_2d(world, dt);
        if self.physics3d.collider_count() == 0 {
            automata_scene::animate(world, dt);
            let _ = crate::keyed::apply_keyed_values(world);
            automata_physics::pose_wheels(world);
            return;
        }
        let physics = &self.physics3d;
        let ground = |entity: automata_scene::Entity, from: glam::Vec3, max: f32| {
            let filter = automata_physics::RayFilter {
                exclude_sensors: true,
                exclude_entity: Some(entity),
                ..automata_physics::RayFilter::default()
            };
            physics
                .cast_ray(from, glam::Vec3::NEG_Y, max, &filter)
                .map(|hit| (hit.point, hit.normal))
        };
        automata_scene::animate_on(world, dt, Some(&ground));
        let _ = crate::keyed::apply_keyed_values(world);
        automata_physics::pose_wheels(world);
    }

    /// Plays the scene's cutscenes `dt` seconds on (see
    /// [`automata_scene::run_cutscenes`]): `skip` (a skip key went down;
    /// see [`crate::cutscene::skip_pressed`]) skips a skippable one, its
    /// sounds play, and its video requests wait for
    /// [`take_cutscene_videos`](Self::take_cutscene_videos). The frame
    /// loops call it before [`animate`](Self::animate).
    pub fn run_cutscenes(&mut self, dt: f32, skip: bool) {
        let frame = automata_scene::run_cutscenes(self.scene.world_mut(), dt, skip);
        if frame.cues.is_empty() {
            return;
        }
        let root = automata_assets::root();
        let problems = {
            let mut audio = self.audio.borrow_mut();
            self.cutscene_audio
                .apply(&mut audio, root.as_deref(), &frame.cues)
        };
        for problem in problems {
            tracing::warn!("{problem}");
            eprintln!("automata: {problem}");
        }
        self.cutscene_videos
            .extend(frame.cues.iter().filter_map(crate::cutscene::video_command));
    }

    /// Moves the scene's weather `dt` seconds on (see
    /// [`automata_scene::step_weather`]: fades, gusts, lightning) and plays
    /// its sounds. The frame loops call it after
    /// [`run_cutscenes`](Self::run_cutscenes).
    pub fn step_weather(&mut self, dt: f32) {
        let frame = automata_scene::step_weather(self.scene.world_mut(), dt);
        let mut audio = self.audio.borrow_mut();
        self.weather_audio.apply(&mut audio, &frame, dt);
    }

    /// Loads and unloads the cells of the scene's streamed world around
    /// its focus (see [`crate::world_stream`]). The frame loops call it
    /// after the game's update, before the scene's systems.
    pub fn step_streaming(&mut self) {
        self.streaming.step(self.scene.world_mut());
    }

    /// The world streaming (its status, focus and memory).
    #[must_use]
    pub fn streaming(&self) -> &crate::world_stream::Streaming {
        &self.streaming
    }

    /// The world streaming, mutably, and the scene's world it streams
    /// into.
    pub fn streaming_mut(
        &mut self,
    ) -> (
        &mut crate::world_stream::Streaming,
        &mut automata_scene::SceneWorld,
    ) {
        (&mut self.streaming, self.scene.world_mut())
    }

    /// The video requests cutscenes made since the last call, for the
    /// [`crate::VideoPlayback`] that plays the scene's videos.
    pub fn take_cutscene_videos(&mut self) -> Vec<crate::VideoCommand> {
        std::mem::take(&mut self.cutscene_videos)
    }

    /// Whether a cutscene playing holds input: scripts see none and the
    /// default vehicle controls rest.
    #[must_use]
    pub fn cutscene_holds_input(&self) -> bool {
        automata_scene::cutscene_holds_input(self.scene.world())
    }

    /// The default vehicle controls: W/S or ↑/↓ (the right and left
    /// triggers, or the left stick) for the throttle, A/D or ←/→ (the left
    /// stick) to steer, Space (the south button) to brake. They drive
    /// every [`automata_physics::Vehicle`] whose `controls` are on — until
    /// a script sets one of its inputs. Called by the frame loops before
    /// the physics steps.
    /// A replay's `fed` controls (see [`FrameFeed::drive`]) take the live
    /// input's place.
    pub(crate) fn drive_vehicles(
        &mut self,
        input: &InputState,
        gamepads: &automata_input::Gamepads,
        fed: DriveFeed,
    ) {
        use automata_input::{GamepadAxis, GamepadButton, KeyCode};
        self.last_drive = None;
        let world = self.scene.world_mut();
        if world
            .query_mut::<&automata_physics::Vehicle>()
            .into_iter()
            .next()
            .is_none()
        {
            return;
        }
        if let DriveFeed::Fed(fed) = fed {
            if let Some([throttle, steer, brake]) = fed {
                automata_physics::default_inputs(world, throttle, steer, brake);
                self.last_drive = Some([throttle, steer, brake]);
            }
            return;
        }
        if automata_scene::cutscene_holds_input(world) {
            automata_physics::default_inputs(world, 0.0, 0.0, 1.0);
            self.last_drive = Some([0.0, 0.0, 1.0]);
            return;
        }
        let key = |keys: &[KeyCode]| f32::from(u8::from(keys.iter().any(|k| input.pressed(*k))));
        let pad = |b: GamepadButton| f32::from(u8::from(gamepads.pressed_any(b)));
        let stick = |a: GamepadAxis| {
            let v = gamepads.axis_any(a);
            if v.abs() > 0.15 {
                v
            } else {
                0.0
            }
        };
        let throttle = key(&[KeyCode::KeyW, KeyCode::ArrowUp])
            - key(&[KeyCode::KeyS, KeyCode::ArrowDown])
            + pad(GamepadButton::RightTrigger2)
            - pad(GamepadButton::LeftTrigger2)
            + stick(GamepadAxis::LeftStickY);
        let steer = key(&[KeyCode::KeyD, KeyCode::ArrowRight])
            - key(&[KeyCode::KeyA, KeyCode::ArrowLeft])
            + stick(GamepadAxis::LeftStickX);
        let brake = key(&[KeyCode::Space]).max(pad(GamepadButton::South));
        let (throttle, steer) = (throttle.clamp(-1.0, 1.0), steer.clamp(-1.0, 1.0));
        automata_physics::default_inputs(world, throttle, steer, brake);
        self.last_drive = Some([throttle, steer, brake]);
    }

    /// Headless runs have no live controls: only a replay's drive vehicles.
    fn drive_fed_vehicles(&mut self, fed: DriveFeed) {
        self.last_drive = None;
        if let DriveFeed::Fed(Some([throttle, steer, brake])) = fed {
            let world = self.scene.world_mut();
            if world
                .query_mut::<&automata_physics::Vehicle>()
                .into_iter()
                .next()
                .is_some()
            {
                automata_physics::default_inputs(world, throttle, steer, brake);
                self.last_drive = Some([throttle, steer, brake]);
            }
        }
    }

    /// Replays: the next frame takes its time step and default vehicle
    /// controls from `feed` instead of the clock and the live input. Only
    /// the next frame: feed every frame to keep control.
    pub fn feed_next_frame(&mut self, feed: FrameFeed) {
        self.feed = Some(feed);
    }

    /// Takes what was fed for this frame (nothing: an empty feed).
    pub(crate) fn take_feed(&mut self) -> FrameFeed {
        self.feed.take().unwrap_or_default()
    }

    /// The default vehicle controls `[throttle, steer, brake]` this frame
    /// drove vehicles with (before its physics steps), or `None` when it
    /// drove none: what a replay records.
    #[must_use]
    pub fn last_drive(&self) -> Option<[f32; 3]> {
        self.last_drive
    }

    /// The world's game clock: its time scale and any freeze.
    #[must_use]
    pub fn clock(&self) -> &automata_scene::GameClock {
        &self.clock
    }

    /// The world's game clock, to slow, speed up or freeze the game:
    /// `world.clock_mut().set_scale(0.2)` for slow motion,
    /// `freeze(0.05)` for a hit-stop. Changes take effect from the next
    /// frame. Entities with a [`TimeScale`](automata_scene::TimeScale)
    /// keep their own pace.
    pub fn clock_mut(&mut self) -> &mut automata_scene::GameClock {
        &mut self.clock
    }

    /// Ticks the game clock for a frame of `real` seconds and gives the
    /// entities that keep their own pace their steps; returns the game
    /// seconds.
    pub(crate) fn tick_clock(&mut self, real: Duration) -> f32 {
        let real = real.as_secs_f32();
        automata_scene::begin_entity_time(self.scene.world_mut(), real);
        self.clock.tick(real)
    }

    /// Starts the simulation over for a replay: fresh physics worlds (step
    /// 0, no bodies until the next step builds them from the scene), no
    /// carried-over time, smoothing, navigation mesh or queued events,
    /// and the clock back at normal speed.
    /// The scene itself, the audio engine, the cursor lock and the
    /// graphics settings stay: load the scene again first.
    pub fn reset_simulation(&mut self) {
        self.physics3d = automata_physics::PhysicsWorld3D::default();
        self.physics2d = automata_physics::PhysicsWorld2D::default();
        self.physics_accumulator = 0.0;
        self.physics_credit = 0.0;
        self.clock.reset();
        self.smoothing = automata_physics::MotionSmoothing::default();
        self.nav = None;
        self.nav_ready = false;
        self.events = Events::default();
        self.last_drive = None;
    }

    /// The scene's navigation mesh, if it has one (ready from the first
    /// physics step on).
    #[must_use]
    pub fn nav(&self) -> Option<&std::sync::Arc<automata_nav::NavMesh>> {
        self.nav.as_ref()
    }

    /// Replaces the navigation mesh (`None` drops it): a level rebuilt at
    /// run time can bake afresh with [`automata_nav::scene::bake_scene`].
    pub fn set_nav(&mut self, mesh: Option<automata_nav::NavMesh>) {
        self.nav = mesh.map(std::sync::Arc::new);
        self.nav_ready = true;
    }

    /// Gets the scene's navigation ready (once, at the first physics step):
    /// the saved mesh, or a fresh bake. Warnings go to the log and stderr.
    fn prepare_nav(&mut self) {
        if self.nav_ready {
            return;
        }
        self.nav_ready = true;
        let scene = self.scene.world_mut();
        self.physics3d.sync_from_scene(scene);
        let base = automata_assets::root();
        let Some(prepared) = automata_nav::scene::prepare(scene, &self.physics3d, base.as_deref())
        else {
            return;
        };
        if let Some(warning) = prepared.warning {
            tracing::warn!("{warning}");
            eprintln!("automata: {warning}");
        }
        self.nav = prepared.mesh.map(std::sync::Arc::new);
    }

    /// The 2D physics world, read-only.
    #[must_use]
    pub fn physics2d_ref(&self) -> &automata_physics::PhysicsWorld2D {
        &self.physics2d
    }

    /// The audio engine, read-only.
    #[must_use]
    pub fn audio(&self) -> std::cell::Ref<'_, automata_audio::AudioEngine> {
        self.audio.borrow()
    }

    /// The shared audio handle, cloned for per-frame views.
    #[must_use]
    pub fn audio_handle(&self) -> SharedAudio {
        Rc::clone(&self.audio)
    }

    /// Advances the audio engine by one frame. On the silent (default)
    /// backend this drives deterministic playback advancement; with the `cpal`
    /// feature the device backend advances itself and this is a no-op.
    pub(crate) fn pump_audio(&mut self, delta_seconds: f64) {
        self.audio.borrow_mut().pump_frame(delta_seconds);
    }

    /// Hears the world from `camera` (the 3D camera's position): muffled
    /// while it's under water. Called by the frame loops each frame.
    pub(crate) fn listen_from(&mut self, camera: glam::Vec3) {
        let under = self
            .physics3d
            .water_height(camera.x, camera.z)
            .is_some_and(|h| camera.y < h);
        self.audio.borrow_mut().set_underwater(under);
    }

    /// The physics worlds and scene, split-borrowed for frame views.
    #[doc(hidden)]
    pub fn physics_parts(
        &mut self,
    ) -> (
        &mut automata_physics::PhysicsWorld3D,
        &mut automata_physics::PhysicsWorld2D,
        &mut Scene,
    ) {
        (&mut self.physics3d, &mut self.physics2d, &mut self.scene)
    }

    /// Steps both physics worlds at the fixed timestep. With
    /// [`PhysicsClock::RealTime`], as many steps as `delta` (game) seconds
    /// of accumulated time hold (the remainder carries over to the next
    /// frame); with [`PhysicsClock::EveryFrame`], one (fewer in slow
    /// motion, none while frozen). The scene's
    /// [`PhysicsSettings`](automata_physics::PhysicsSettings) override
    /// `timestep` and can turn smoothing off. Collision, contact-force and
    /// hit-volume ([`HitEvent`](automata_physics::HitEvent)) events are
    /// pushed onto the event queue.
    pub(crate) fn step_physics(&mut self, delta: f32, timestep: f32, clock: PhysicsClock) {
        let settings = automata_physics::PhysicsSettings::find(self.scene.world());
        let timestep = settings
            .as_ref()
            .map_or(timestep, automata_physics::PhysicsSettings::timestep);
        if timestep <= 0.0 || !timestep.is_finite() {
            return;
        }
        let smooth = matches!(clock, PhysicsClock::RealTime { smooth: true })
            && settings.is_none_or(|s| s.smooth);
        // True poses back in before physics reads them.
        self.smoothing.restore(self.scene.world_mut());
        if !smooth {
            self.smoothing.clear();
        }
        let steps = match clock {
            // One step a frame at normal speed; in slow motion, one every
            // few frames.
            PhysicsClock::EveryFrame => {
                self.physics_credit += self.clock.last().ratio();
                let mut steps = 0;
                while self.physics_credit + 1e-4 >= 1.0 && steps < MAX_PHYSICS_STEPS {
                    self.physics_credit = (self.physics_credit - 1.0).max(0.0);
                    steps += 1;
                }
                steps
            }
            PhysicsClock::RealTime { .. } => {
                self.physics_accumulator += delta.max(0.0);
                // Whole steps only; a hair of slack so a frame of exactly
                // one timestep (a fixed delta) never rounds down to none.
                let slack = timestep * 1e-4;
                let mut steps = 0;
                while self.physics_accumulator + slack >= timestep && steps < MAX_PHYSICS_STEPS {
                    self.physics_accumulator = (self.physics_accumulator - timestep).max(0.0);
                    steps += 1;
                }
                if steps == MAX_PHYSICS_STEPS {
                    // Too far behind (a stall): drop the backlog rather
                    // than spiral, as Oberon Play does.
                    self.physics_accumulator = 0.0;
                }
                steps
            }
        };
        // Per-frame physics reports (launches) start over, every frame
        // even without a step, so scripts see each one once.
        self.physics3d.begin_frame();
        self.physics2d.begin_frame();
        for _ in 0..steps {
            if smooth {
                self.smoothing.before_step(self.scene.world());
            }

            self.prepare_nav();
            {
                let scene = self.scene.world_mut();
                let physics = &self.physics3d;
                let grounded = |e: automata_scene::Entity| physics.grounded(e);
                automata_nav::step_agents(
                    scene,
                    &automata_nav::AgentWorld {
                        nav: self.nav.as_deref(),
                        dt: timestep,
                        grounded: &grounded,
                    },
                );
                self.physics3d.sync_from_scene(scene);
                self.physics3d.move_characters(scene, timestep);
            }
            let tick3d = {
                let scene = self.scene.world_mut();
                self.physics3d.step(scene, timestep)
            };
            self.push_physics_events(tick3d);

            {
                let scene = self.scene.world_mut();
                self.physics2d.sync_from_scene(scene);
                self.physics2d.move_characters(scene, timestep);
            }
            let tick2d = {
                let scene = self.scene.world_mut();
                self.physics2d.step(scene, timestep)
            };
            self.push_physics_events(tick2d);
        }
        if smooth {
            self.smoothing.after_steps(self.scene.world(), steps > 0);
            let alpha = self.physics_accumulator / timestep;
            self.smoothing.show(self.scene.world_mut(), alpha);
        }
    }

    fn push_physics_events(&mut self, tick: automata_physics::PhysicsTick) {
        for event in tick.collisions {
            self.events.send(event);
        }
        for event in tick.contact_forces {
            self.events.send(event);
        }
        // What active hit volumes touched (`events.read::<HitEvent>()`).
        for event in tick.hits {
            self.events.send(event);
        }
        // What projectiles struck (`events.read::<ProjectileHit>()`).
        for event in tick.projectile_hits {
            self.events.send(event);
        }
    }
}

/// Per-frame context handed to the update callback.
///
/// Exposes read-only timing and input information, the frame's
/// [`automata_renderer::DrawList`] for recording rendering commands, the
/// engine's [`WorldState`] (scene, events, resources), plus the frame
/// controls the game is allowed to touch, such as requesting shutdown.
pub struct AppContext<'a> {
    time: &'a Time,
    input: &'a InputState,
    gamepads: &'a automata_input::Gamepads,
    draw: &'a mut automata_renderer::DrawList,
    renderer: Option<&'a automata_renderer::Renderer>,
    world: &'a mut WorldState,
    quit_requested: &'a mut bool,
}

impl<'a> AppContext<'a> {
    /// Creates a frame context. Called by the main loop implementations only.
    pub(crate) fn new(
        time: &'a Time,
        input: &'a InputState,
        gamepads: &'a automata_input::Gamepads,
        draw: &'a mut automata_renderer::DrawList,
        renderer: Option<&'a automata_renderer::Renderer>,
        world: &'a mut WorldState,
        quit_requested: &'a mut bool,
    ) -> Self {
        Self {
            time,
            input,
            gamepads,
            draw,
            renderer,
            world,
            quit_requested,
        }
    }

    /// Timing information for the current frame.
    #[must_use]
    pub fn time(&self) -> &Time {
        self.time
    }

    /// Input state for the current frame (keyboard, mouse).
    #[must_use]
    pub fn input(&self) -> &InputState {
        self.input
    }

    /// Gamepad state for the current frame.
    #[must_use]
    pub fn gamepads(&self) -> &automata_input::Gamepads {
        self.gamepads
    }

    /// The engine's world state (scene, events, resources, physics worlds).
    #[must_use]
    pub fn world_state(&self) -> &WorldState {
        self.world
    }

    /// The engine's world state, mutably.
    #[must_use]
    pub fn world_state_mut(&mut self) -> &mut WorldState {
        self.world
    }

    /// The 3D physics world: raycasts, impulses, queries. Stepping happens
    /// at the engine's fixed timestep before the update runs.
    #[must_use]
    pub fn physics3d(&mut self) -> &mut automata_physics::PhysicsWorld3D {
        self.world.physics3d()
    }

    /// The 2D physics world: raycasts, impulses, queries.
    #[must_use]
    pub fn physics2d(&mut self) -> &mut automata_physics::PhysicsWorld2D {
        self.world.physics2d()
    }

    /// The audio engine: play and control sounds.
    ///
    /// Returns the shared handle; borrow it to operate (e.g.
    /// `ctx.audio().borrow_mut().play(...)`).
    #[must_use]
    pub fn audio(&mut self) -> SharedAudio {
        self.world.audio_handle()
    }

    /// The frame's draw list: record sprites and meshes here.
    ///
    /// In headless mode the list is discarded each frame (no GPU exists to
    /// present it); recording is still allowed so game code runs identically.
    #[must_use]
    pub fn draw(&mut self) -> &mut automata_renderer::DrawList {
        self.draw
    }

    /// The renderer, when one exists.
    ///
    /// `Some` in windowed mode (where a GPU is present), `None` in headless
    /// mode. Use it to create textures, meshes, and materials.
    #[must_use]
    pub fn renderer(&self) -> Option<&automata_renderer::Renderer> {
        self.renderer
    }

    /// The active scene: spawn entities and edit components here.
    #[must_use]
    pub fn scene(&mut self) -> &mut Scene {
        &mut self.world.scene
    }

    /// The event queue: send and read frame-scoped events.
    #[must_use]
    pub fn events(&mut self) -> &mut Events {
        &mut self.world.events
    }

    /// The shared resource store.
    #[must_use]
    pub fn resources(&mut self) -> &mut Resources {
        &mut self.world.resources
    }

    /// Requests that the main loop exits after the current frame completes.
    pub fn request_quit(&mut self) {
        *self.quit_requested = true;
    }
}

/// The root of an AUTOMATA application.
///
/// `Application` owns the engine lifecycle: creation from an
/// [`EngineConfig`], exactly one run of the main loop, and a clean shutdown.
///
/// # Examples
///
/// ```
/// use automata_core::{AppState, Application, EngineConfig, WindowMode};
///
/// // Headless mode runs without a window or GPU — used here because test
/// // environments have no display.
/// let config = EngineConfig {
///     window_mode: WindowMode::Headless,
///     ..EngineConfig::new("demo")
/// };
/// let mut app = Application::new(config);
/// assert_eq!(app.state(), AppState::Created);
///
/// app.run(|ctx| ctx.request_quit()).unwrap();
///
/// assert_eq!(app.state(), AppState::Shutdown);
/// assert_eq!(app.time().frame_count(), 1);
/// ```
pub struct Application {
    config: EngineConfig,
    state: AppState,
    time: Time,
    quit_requested: bool,
    world: WorldState,
    /// A stepped run's window settings and frame-to-frame state.
    stepped: Option<(crate::window::WindowConfig, crate::runtime::RunState)>,
    /// How a headless run's screenshots went (see [`Self::captures`]).
    captures: Vec<crate::headless::CaptureResult>,
}

impl Application {
    /// Creates a new application and initializes engine-wide services
    /// (currently: logging).
    #[must_use]
    pub fn new(config: EngineConfig) -> Self {
        logging::init(&config.log_filter);
        info!(title = %config.title, version = %config.version, "automata initialized");
        let world = WorldState {
            graphics_quality: config.graphics_quality,
            render_scale: config.render_scale,
            ..WorldState::default()
        };
        Self {
            config,
            state: AppState::Created,
            time: Time::default(),
            quit_requested: false,
            world,
            stepped: None,
            captures: Vec::new(),
        }
    }

    /// How the screenshots [`EngineConfig::capture`] asked for went, in
    /// frame order, once a headless run has ended: saved, or why not (no
    /// GPU, the run ended first, the file couldn't be written).
    #[must_use]
    pub fn captures(&self) -> &[crate::headless::CaptureResult] {
        &self.captures
    }

    /// The configuration this application was created with.
    #[must_use]
    pub fn config(&self) -> &EngineConfig {
        &self.config
    }

    /// The current lifecycle state.
    #[must_use]
    pub fn state(&self) -> AppState {
        self.state
    }

    /// Timing state accumulated by the main loop.
    #[must_use]
    pub fn time(&self) -> &Time {
        &self.time
    }

    /// The engine's world state (scene, events, resources).
    #[must_use]
    pub fn world(&self) -> &WorldState {
        &self.world
    }

    /// The configuration, to change before [`Self::run`] (the headless
    /// [`EngineConfig::input_script`] and [`EngineConfig::capture`], say).
    /// Logging was set up by [`Self::new`], so the log filter is fixed.
    #[must_use]
    pub fn config_mut(&mut self) -> &mut EngineConfig {
        &mut self.config
    }

    /// The engine's world state, mutably.
    #[must_use]
    pub fn world_mut(&mut self) -> &mut WorldState {
        &mut self.world
    }

    /// Requests shutdown from outside the update callback.
    ///
    /// In windowed mode the event loop owns the thread, so this is primarily
    /// an embedding hook (and the future home of OS signal handling).
    pub fn request_quit(&mut self) {
        self.quit_requested = true;
    }

    /// Runs the main loop until shutdown is requested or the window closes.
    ///
    /// `update` is invoked once per frame with an [`AppContext`]. How the
    /// loop is driven depends on [`EngineConfig::window_mode`]:
    ///
    /// - [`WindowMode::Windowed`] — the winit event loop drives frames,
    ///   delivering OS input events and presenting rendered frames.
    /// - [`WindowMode::Headless`] — a sleep-paced loop runs frames without a
    ///   window or GPU; input state stays empty.
    ///
    /// When a quit is requested — by the callback, by closing the window, or
    /// by an embedding host — the loop finishes the current frame, shuts the
    /// application down, and returns.
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidState`] — the application has already run.
    /// - [`Error::EventLoop`], [`Error::Window`] — the OS event loop or
    ///   window could not be created (e.g. no display available).
    /// - [`Error::Renderer`] — GPU initialization or presentation failed.
    pub fn run(&mut self, update: impl FnMut(&mut AppContext<'_>)) -> Result<()> {
        if self.state != AppState::Created {
            return Err(Error::InvalidState {
                expected: format!("{:?}", AppState::Created),
                found: format!("{:?}", self.state),
            });
        }
        self.state = AppState::Running;
        info!(mode = ?self.config.window_mode, "entering main loop");

        let result = match self.config.window_mode.clone() {
            WindowMode::Headless => {
                self.run_headless(update);
                Ok(())
            }
            WindowMode::Windowed(window_config) => {
                let mut state = crate::runtime::RunState::new(&self.config);
                let mut runtime = crate::runtime::Runtime::new(
                    &self.config,
                    &window_config,
                    &mut self.time,
                    &mut self.world,
                    &mut self.quit_requested,
                    &mut state,
                    update,
                );
                run_driver(&mut runtime)
            }
        };

        self.state = AppState::Shutdown;
        info!(
            frames = self.time.frame_count(),
            elapsed_seconds = self.time.elapsed_seconds(),
            "automata shut down"
        );
        result
    }

    /// Starts a *stepped run*, for platforms whose own loop calls the game
    /// (the web: each `requestAnimationFrame`). Instead of looping until
    /// the game quits like [`run`](Application::run), this returns at
    /// once, and the platform calls [`step`](Application::step) per frame
    /// until it reports the run is over.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidState`] when the application has already run, and
    /// [`Error::Platform`] for a headless configuration (it has no frames
    /// to hand out: use [`run`](Application::run)).
    pub fn start_stepped(&mut self) -> Result<()> {
        if self.state != AppState::Created {
            return Err(Error::InvalidState {
                expected: format!("{:?}", AppState::Created),
                found: format!("{:?}", self.state),
            });
        }
        let WindowMode::Windowed(window_config) = self.config.window_mode.clone() else {
            return Err(Error::Platform(
                "a headless game runs with run(), not stepped".into(),
            ));
        };
        self.state = AppState::Running;
        info!("entering a stepped run (the platform drives frames)");
        self.stepped = Some((window_config, crate::runtime::RunState::new(&self.config)));
        Ok(())
    }

    /// Whether a stepped run is going on.
    #[must_use]
    pub fn is_stepping(&self) -> bool {
        self.stepped.is_some()
    }

    /// One step of a stepped run: `drive` gets the engine as a
    /// [`crate::platform::Host`], exactly as a driver inside
    /// [`run`](Application::run) does, and typically attaches the surface
    /// (first step), feeds the frame's input, then calls
    /// [`frame`](crate::platform::Host::frame) and
    /// [`render`](crate::platform::Host::render). `update` is the game's
    /// per-frame callback.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidState`] when no stepped run is going on.
    pub fn step<R>(
        &mut self,
        update: impl FnMut(&mut AppContext<'_>),
        drive: impl FnOnce(&mut dyn crate::platform::Host) -> R,
    ) -> Result<R> {
        let Some((window_config, state)) = self.stepped.as_mut() else {
            return Err(Error::InvalidState {
                expected: "a stepped run".into(),
                found: format!("{:?}", self.state),
            });
        };
        let mut runtime = crate::runtime::Runtime::new(
            &self.config,
            window_config,
            &mut self.time,
            &mut self.world,
            &mut self.quit_requested,
            state,
            update,
        );
        Ok(drive(&mut runtime))
    }

    /// Ends a stepped run (after a step returned
    /// [`FrameStep::Quit`](crate::platform::FrameStep::Quit), or when the
    /// page goes away): the renderer and window state are dropped and the
    /// application shuts down. Does nothing when no stepped run is going on.
    pub fn finish_stepped(&mut self) {
        if self.stepped.take().is_some() {
            self.state = AppState::Shutdown;
            info!(
                frames = self.time.frame_count(),
                elapsed_seconds = self.time.elapsed_seconds(),
                "automata shut down"
            );
        }
    }

    /// The headless main loop: frames as fast as [`EngineConfig::target_fps`]
    /// allows, without a window or input events. Draw commands are recorded
    /// into a list each frame so game code runs identically; the list is
    /// only drawn (on an offscreen GPU) for [`EngineConfig::capture`], and
    /// the only input is [`EngineConfig::input_script`].
    fn run_headless(&mut self, mut update: impl FnMut(&mut AppContext<'_>)) {
        let mut input = InputState::new();
        let mut gamepads = automata_input::Gamepads::new();
        let mut draw = automata_renderer::DrawList::new();
        draw.set_clear_color(self.config.clear_color);
        let mut frame_start = Instant::now();
        let script = std::mem::take(&mut self.config.input_script);
        let (mut shots, mut camera) = self.headless_capture();

        let fixed = self
            .config
            .fixed_delta
            .filter(|d| d.is_finite() && *d > 0.0)
            .map(Duration::from_secs_f32);
        let headless_clock = if fixed.is_none() && self.config.target_fps.is_none() {
            PhysicsClock::EveryFrame
        } else {
            PhysicsClock::RealTime { smooth: false }
        };
        while !self.quit_requested {
            let feed = self.world.take_feed();
            let delta = feed
                .delta
                .or(fixed)
                .unwrap_or_else(|| frame_start.elapsed());
            frame_start = Instant::now();
            self.time.advance(delta);
            let game = self.world.tick_clock(delta);
            self.time.set_game_delta(game);
            self.world.events.update();
            debug!(frame = self.time.frame_count(), "frame begin");

            gamepads.update();
            for event in gamepads.drain_events() {
                self.world.events.send(event);
            }
            if let Some(timestep) = self.config.physics_timestep {
                self.world.drive_fed_vehicles(feed.drive);
                self.world.step_physics(game, timestep, headless_clock);
            }
            self.world.pump_audio(delta.as_secs_f64());
            let frame = self.time.frame_count();
            for action in crate::headless::due(&script, frame) {
                action.apply(&mut input);
            }

            let renderer = camera.as_ref().and_then(HeadlessCamera::renderer);
            update(&mut AppContext::new(
                &self.time,
                &input,
                &gamepads,
                &mut draw,
                renderer, // only when taking pictures
                &mut self.world,
                &mut self.quit_requested,
            ));
            self.world.step_streaming();
            self.world.scene.update();
            if let Some(renderer) = camera.as_ref().and_then(HeadlessCamera::renderer) {
                let world = self.world.scene.world_mut();
                automata_scene::materialize_visuals(world, renderer);
                automata_scene::load_particle_textures(world, renderer);
            }
            self.world.run_cutscenes(game, false);
            self.world.step_weather(game);
            self.world.animate(game);
            self.world.simulate_particles(game);
            // Record the scene into the throwaway draw list: headless frames
            // exercise the same scene-to-renderer bridge as windowed ones.
            automata_scene::record_draw_list(self.world.scene.world(), &mut draw);
            automata_physics::record_grass_pushers(self.world.scene.world(), &mut draw);
            draw.set_time(self.world.physics3d.water_time());
            if let Some(camera) = draw.camera_3d() {
                self.world
                    .physics3d
                    .set_ripple_view(camera.position, camera.target);
                self.world.listen_from(camera.position);
            }
            if let Some(ripples) = self.world.physics3d.ripples() {
                draw.set_ripples(ripples);
            }
            self.take_screenshots(&mut shots, camera.as_mut(), &draw, frame);
            // The frame is over: nothing presents it (or it was captured).
            draw.clear();
            input.end_frame();

            if let Some(fps) = self.config.target_fps {
                let budget = Duration::from_secs_f64(1.0 / f64::from(fps));
                if let Some(remaining) = budget.checked_sub(frame_start.elapsed()) {
                    thread::sleep(remaining);
                }
            }
        }
        let last = self.time.frame_count();
        for shot in shots {
            self.captures.push(crate::headless::CaptureResult {
                frame: shot.frame,
                path: shot.path,
                error: Some(format!(
                    "the run ended at frame {last}, before frame {}",
                    shot.frame
                )),
            });
        }
    }
}

impl Application {
    /// The screenshots to take, in frame order, and the offscreen renderer
    /// for them. Pictures need a GPU: the game also draws its HUD with it,
    /// as in a window. Without one, each picture says why.
    fn headless_capture(&self) -> (Vec<crate::headless::Screenshot>, Option<HeadlessCamera>) {
        let Some(capture) = self.config.capture.as_ref().filter(|c| !c.shots.is_empty()) else {
            return (Vec::new(), None);
        };
        let mut shots = capture.shots.clone();
        shots.sort_by_key(|s| s.frame);
        let camera = HeadlessCamera::new(capture.size, self.config.graphics_quality);
        (shots, Some(camera))
    }

    /// Saves the screenshots due by `frame` (taking them off `shots`).
    fn take_screenshots(
        &mut self,
        shots: &mut Vec<crate::headless::Screenshot>,
        mut camera: Option<&mut HeadlessCamera>,
        draw: &automata_renderer::DrawList,
        frame: u64,
    ) {
        while shots.first().is_some_and(|s| s.frame <= frame) {
            let shot = shots.remove(0);
            let error = match camera.as_deref_mut() {
                Some(camera) => camera.shoot(draw, &shot.path).err(),
                None => Some("no capture was set up".into()),
            };
            if let (Some(e), true) = (&error, camera.as_deref().is_some_and(HeadlessCamera::works))
            {
                warn!(frame = shot.frame, path = %shot.path.display(), "no screenshot: {e}");
            }
            self.captures.push(crate::headless::CaptureResult {
                frame: shot.frame,
                path: shot.path,
                error,
            });
        }
    }
}

/// A headless run's offscreen renderer and target, for screenshots.
struct HeadlessCamera {
    /// The renderer and its target, or why there's none.
    gpu:
        std::result::Result<(automata_renderer::Renderer, automata_renderer::RenderTarget), String>,
    size: (u32, u32),
}

impl HeadlessCamera {
    fn new(size: (u32, u32), quality: automata_renderer::GraphicsQuality) -> Self {
        let size = (size.0.max(1), size.1.max(1));
        let gpu = pollster::block_on(automata_renderer::Renderer::new_offscreen_with_quality(
            size, quality,
        ))
        .map(|renderer| {
            let target = renderer.create_render_target(size);
            (renderer, target)
        })
        .map_err(|e| {
            warn!("no GPU for screenshots: {e}");
            "no GPU for screenshots".to_string()
        });
        if gpu.is_ok() {
            info!(
                width = size.0,
                height = size.1,
                "offscreen renderer ready for screenshots"
            );
        }
        Self { gpu, size }
    }

    /// Whether there's a GPU (if not, that was said once already).
    fn works(&self) -> bool {
        self.gpu.is_ok()
    }

    fn renderer(&self) -> Option<&automata_renderer::Renderer> {
        self.gpu.as_ref().ok().map(|(r, _)| r)
    }

    /// Draws `draw` and saves it to `path`.
    fn shoot(
        &mut self,
        draw: &automata_renderer::DrawList,
        path: &std::path::Path,
    ) -> std::result::Result<(), String> {
        let (renderer, target) = self.gpu.as_mut().map_err(|e| e.clone())?;
        renderer.render_offscreen(draw, target);
        let pixels = renderer.read_texture_rgba(target, self.size);
        crate::headless::save_png(path, &pixels, self.size)
    }
}

/// Runs a windowed game with the installed platform driver, or the
/// built-in winit one on desktop.
fn run_driver(host: &mut dyn crate::runtime::Host) -> Result<()> {
    if let Some(driver) = crate::platform::installed_driver() {
        return driver(host);
    }
    #[cfg(not(any(target_os = "android", target_os = "emscripten")))]
    {
        crate::driver::run(host)
    }
    #[cfg(any(target_os = "android", target_os = "emscripten"))]
    {
        Err(Error::Platform(
            "no window driver installed (Android installs SDL's; the web runs games stepped)"
                .into(),
        ))
    }
}

// The closures passed to `Application::run` guide lifetime inference for
// `AppContext<'_>`; clippy's suggested method-path rewrite does not typecheck.
#[cfg(test)]
#[allow(clippy::redundant_closure_for_method_calls)]
mod tests {
    use super::*;
    use crate::window::WindowMode;

    /// A headless configuration without frame pacing so tests run at full
    /// speed without a display.
    fn test_config() -> EngineConfig {
        EngineConfig {
            window_mode: WindowMode::Headless,
            target_fps: None,
            ..EngineConfig::new("test")
        }
    }

    #[test]
    fn a_headless_run_presses_scripted_keys_on_their_frames() {
        use crate::headless::{InputAction, ScriptedInput};
        use automata_input::KeyCode;
        let mut app = Application::new(EngineConfig {
            input_script: vec![
                ScriptedInput {
                    frame: 2,
                    action: InputAction::KeyDown(KeyCode::Space),
                },
                ScriptedInput {
                    frame: 4,
                    action: InputAction::KeyUp(KeyCode::Space),
                },
            ],
            ..test_config()
        });
        let mut seen = Vec::new();
        app.run(|ctx| {
            let input = ctx.input();
            seen.push((
                ctx.time().frame_count(),
                input.pressed(KeyCode::Space),
                input.just_pressed(KeyCode::Space),
            ));
            if ctx.time().frame_count() == 5 {
                ctx.request_quit();
            }
        })
        .unwrap();
        assert_eq!(
            seen,
            [
                (1, false, false),
                (2, true, true),
                (3, true, false),
                (4, false, false),
                (5, false, false)
            ]
        );
    }

    #[test]
    fn headless_screenshots_are_saved_or_say_why_not() {
        use crate::headless::{Capture, Screenshot};
        let dir = std::env::temp_dir().join(format!("automata-shots-{}", std::process::id()));
        let shot = |frame| Screenshot {
            frame,
            path: dir.join(format!("f{frame}.png")),
        };
        let mut app = Application::new(EngineConfig {
            capture: Some(Capture {
                size: (32, 16),
                shots: vec![shot(9), shot(2)],
            }),
            ..test_config()
        });
        app.run(|ctx| {
            if ctx.time().frame_count() == 3 {
                ctx.request_quit();
            }
        })
        .unwrap();
        let results = app.captures();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].frame, 2, "in frame order");
        match &results[0].error {
            None => {
                let img = image::open(&results[0].path).unwrap();
                assert_eq!((img.width(), img.height()), (32, 16));
            }
            Some(e) => assert!(e.contains("no GPU"), "{e}"),
        }
        let late = results[1].error.as_deref().unwrap();
        assert!(late.contains("ended at frame 3"), "{late}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn new_application_starts_in_created_state() {
        let app = Application::new(test_config());
        assert_eq!(app.state(), AppState::Created);
        assert_eq!(app.time().frame_count(), 0);
    }

    #[test]
    fn run_transitions_through_running_to_shutdown() {
        let mut app = Application::new(test_config());
        let mut observed_state = None;

        app.run(|ctx| {
            observed_state = Some(AppState::Running);
            ctx.request_quit();
        })
        .unwrap();

        assert_eq!(observed_state, Some(AppState::Running));
        assert_eq!(app.state(), AppState::Shutdown);
        assert_eq!(app.time().frame_count(), 1);
    }

    #[test]
    fn a_stepped_run_hands_out_frames_until_the_game_quits() {
        use crate::platform::FrameStep;
        let mut app = Application::new(EngineConfig {
            target_fps: None,
            ..EngineConfig::new("Stepped")
        });
        assert!(!app.is_stepping());
        assert!(app.step(|_| {}, |_| ()).is_err(), "no stepped run yet");
        app.start_stepped().unwrap();
        assert!(app.is_stepping());
        assert_eq!(app.state(), AppState::Running);
        assert!(app.start_stepped().is_err(), "only once");

        let mut frames = 0;
        let mut steps = 0;
        loop {
            steps += 1;
            let step = app
                .step(
                    |ctx| {
                        frames += 1;
                        assert_eq!(ctx.input().cursor_position(), Some((1.0, 2.0)));
                        if frames == 3 {
                            ctx.request_quit();
                        }
                    },
                    |host| {
                        assert_eq!(host.title(), "Stepped");
                        host.input(&automata_input::InputEvent::CursorMoved { x: 1.0, y: 2.0 });
                        let step = host.frame();
                        host.render().unwrap(); // no surface yet: nothing to draw
                        step
                    },
                )
                .unwrap();
            if step == FrameStep::Quit {
                break;
            }
        }
        assert_eq!((frames, steps), (3, 3));
        assert_eq!(app.time().frame_count(), 3);
        app.finish_stepped();
        assert!(!app.is_stepping());
        assert_eq!(app.state(), AppState::Shutdown);
        assert!(app.run(|_| {}).is_err());
    }

    /// Simulated seconds after `seconds` of frames at `fps`.
    fn simulated(world: &mut WorldState, fps: u32, seconds: f32, clock: PhysicsClock) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let dt = 1.0 / fps as f32;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let frames = (seconds * fps as f32).round() as u32;
        for _ in 0..frames {
            world.step_physics(dt, 1.0 / 60.0, clock);
        }
        f64::from(world.physics3d.water_time())
    }

    #[test]
    fn physics_runs_at_the_same_speed_at_any_frame_rate() {
        let clock = PhysicsClock::RealTime { smooth: true };
        for fps in [30, 60, 144, 165, 240] {
            let mut world = WorldState::default();
            let t = simulated(&mut world, fps, 2.0, clock);
            assert!(
                (t - 2.0).abs() <= 1.0 / 60.0 + 1e-6,
                "{fps} fps simulated {t} s in 2 s"
            );
        }
        // A stall catches up at most five steps, then drops the backlog.
        let mut world = WorldState::default();
        world.step_physics(1.0, 1.0 / 60.0, clock);
        assert!((world.physics3d.water_time() - 5.0 / 60.0).abs() < 1e-6);
    }

    #[test]
    fn flat_out_headless_frames_step_once_each() {
        let mut world = WorldState::default();
        let t = simulated(&mut world, 1000, 0.01, PhysicsClock::EveryFrame);
        assert!((t - 10.0 / 60.0).abs() < 1e-6, "{t}");
    }

    #[test]
    fn the_scenes_physics_settings_set_the_rate() {
        let mut world = WorldState::default();
        world.scene.spawn((automata_physics::PhysicsSettings {
            rate: 30,
            smooth: true,
            ..Default::default()
        },));
        let clock = PhysicsClock::RealTime { smooth: true };
        let t = simulated(&mut world, 144, 1.0, clock);
        assert!((t - 1.0).abs() <= 1.0 / 30.0 + 1e-6, "{t}");
        let mut world = WorldState::default();
        world.scene.spawn((automata_physics::PhysicsSettings {
            rate: 30,
            smooth: true,
            ..Default::default()
        },));
        let t = simulated(&mut world, 1000, 0.01, PhysicsClock::EveryFrame);
        assert!(
            (t - 10.0 / 30.0).abs() < 1e-6,
            "one 30 Hz step a frame: {t}"
        );
    }

    /// How far a character walks in `seconds` of frames `deltas` long (a
    /// repeating pattern) when its script, run after physics as in a
    /// windowed game (`runtime.rs`, exports), sets a 5 m/s walk along +x
    /// and turns it every frame, as the template players do.
    fn walked(deltas: &[f32], seconds: f32, smooth: bool) -> f32 {
        use automata_physics::{
            CharacterController, CharacterVelocity, Collider3D, PhysicsSettings, RigidBody,
        };
        use automata_scene::Transform;
        use glam::{Quat, Vec3};
        let mut world = WorldState::default();
        world.scene.spawn((PhysicsSettings {
            smooth,
            ..Default::default()
        },));
        world.scene.spawn((
            Transform::from_position(Vec3::ZERO),
            RigidBody::fixed(),
            Collider3D::cuboid(200.0, 1.0, 200.0),
        ));
        let hero = world.scene.spawn((
            Transform::from_position(Vec3::new(0.0, 1.5, 0.0)),
            RigidBody::kinematic_position(),
            Collider3D::capsule(0.5, 0.4),
            CharacterController::new().snap_to_ground(0.5),
            CharacterVelocity::default(),
        ));
        let clock = PhysicsClock::RealTime { smooth: true };
        // Settle onto the floor first.
        for _ in 0..30 {
            world.step_physics(1.0 / 60.0, 1.0 / 60.0, clock);
        }
        let x = |world: &WorldState| {
            world
                .scene
                .world()
                .get::<&Transform>(hero)
                .unwrap()
                .position
                .x
        };
        let start = x(&world);
        let (mut time, mut frame) = (0.0_f32, 0_usize);
        while time < seconds {
            let dt = deltas[frame % deltas.len()];
            world.step_physics(dt, 1.0 / 60.0, clock);
            // The script: walk, and face a little differently each frame.
            #[allow(clippy::cast_precision_loss)]
            let yaw = -std::f32::consts::FRAC_PI_2 + 0.2 * (frame as f32 * 0.7).sin();
            let scene = world.scene.world_mut();
            scene.get::<&mut Transform>(hero).unwrap().rotation = Quat::from_rotation_y(yaw);
            scene.get::<&mut CharacterVelocity>(hero).unwrap().velocity = Vec3::new(5.0, -2.0, 0.0);
            time += dt;
            frame += 1;
        }
        x(&world) - start
    }

    #[test]
    fn exported_games_walk_at_full_speed_at_any_frame_rate() {
        // An exported game (and the web player) steps physics, smooths what
        // it draws, then runs the scripts. A character whose script turns
        // it every frame once lost about half its walk there (the smoothed,
        // older position went back to physics), and only on screens faster
        // than physics. Walking must cover the same ground with smoothing
        // as without, at every frame rate, steady or uneven.
        let patterns: [(&str, &[f32]); 6] = [
            ("30 fps", &[1.0 / 30.0]),
            ("60 fps", &[1.0 / 60.0]),
            ("75 fps", &[1.0 / 75.0]),
            ("144 fps", &[1.0 / 144.0]),
            ("165 fps", &[1.0 / 165.0]),
            ("uneven 144 fps", &[0.004, 0.0099, 0.0061, 0.0078]),
        ];
        for (name, deltas) in patterns {
            let plain = walked(deltas, 2.0, false);
            let smooth = walked(deltas, 2.0, true);
            // 5 m/s for 2 s, give or take a step (shown one step behind).
            assert!(
                (plain - 10.0).abs() < 0.2,
                "{name}, unsmoothed: walked {plain} m, not 10"
            );
            assert!(
                (smooth - plain).abs() < 0.1,
                "{name}: walked {smooth} m smoothed, {plain} m unsmoothed"
            );
        }
    }

    /// The heights a falling ball is drawn at, frame by frame, at 144 fps.
    fn falling_heights(settings: Option<automata_physics::PhysicsSettings>) -> Vec<f32> {
        use automata_physics::{Collider3D, RigidBody};
        let mut world = WorldState::default();
        if let Some(settings) = settings {
            world.scene.spawn((settings,));
        }
        let ball = world.scene.spawn((
            automata_scene::Transform::from_position(glam::Vec3::new(0.0, 50.0, 0.0)),
            RigidBody::dynamic(),
            Collider3D::ball(0.5),
        ));
        (0..72)
            .map(|_| {
                world.step_physics(
                    1.0 / 144.0,
                    1.0 / 60.0,
                    PhysicsClock::RealTime { smooth: true },
                );
                world
                    .scene
                    .world()
                    .get::<&automata_scene::Transform>(ball)
                    .unwrap()
                    .position
                    .y
            })
            .collect()
    }

    #[test]
    fn smoothing_draws_a_falling_ball_lower_every_frame() {
        let smooth = falling_heights(None);
        // Past the first step, every frame shows it lower than the last
        // (without smoothing, about half the frames repeat a height).
        for pair in smooth[3..].windows(2) {
            assert!(pair[1] < pair[0], "{smooth:?}");
        }
        let choppy = falling_heights(Some(automata_physics::PhysicsSettings {
            rate: 60,
            smooth: false,
            ..Default::default()
        }));
        let repeats = choppy[3..]
            .windows(2)
            .filter(|p| (p[0] - p[1]).abs() < 1e-6)
            .count();
        assert!(repeats > 20, "{repeats} repeated heights: {choppy:?}");
        // Smoothing shows the last step's motion one step late, never
        // somewhere physics didn't go: it ends between the same two steps.
        let (s, c) = (smooth[71], choppy[71]);
        assert!(s >= c && s - c < 0.2, "{s} vs {c}");
    }

    #[test]
    fn a_headless_game_does_not_step() {
        let mut app = Application::new(test_config());
        assert!(matches!(app.start_stepped(), Err(Error::Platform(_))));
        assert_eq!(app.state(), AppState::Created);
    }

    #[test]
    fn running_twice_is_an_invalid_state_error() {
        let mut app = Application::new(test_config());
        app.run(|ctx| ctx.request_quit()).unwrap();

        let result = app.run(|_| {});
        assert!(matches!(result, Err(Error::InvalidState { .. })));
        assert_eq!(app.state(), AppState::Shutdown);
    }

    #[test]
    fn graphics_quality_starts_from_the_config_and_reports_changes_once() {
        use automata_renderer::GraphicsQuality;
        let app = Application::new(EngineConfig {
            graphics_quality: GraphicsQuality::Low,
            ..EngineConfig::default()
        });
        let mut world = app.world;
        assert_eq!(world.graphics_quality(), GraphicsQuality::Low);
        assert_eq!(world.take_graphics_change(), None);
        world.set_graphics_quality(GraphicsQuality::Low); // unchanged: no-op
        assert_eq!(world.take_graphics_change(), None);
        world.set_graphics_quality(GraphicsQuality::Beautiful);
        assert_eq!(world.graphics_quality(), GraphicsQuality::Beautiful);
        assert_eq!(
            world.take_graphics_change(),
            Some(GraphicsQuality::Beautiful)
        );
        assert_eq!(world.take_graphics_change(), None);
    }

    #[test]
    fn render_scale_starts_from_the_config_and_clamps() {
        let app = Application::new(EngineConfig {
            render_scale: 0.75,
            ..EngineConfig::default()
        });
        let mut world = app.world;
        assert!((world.render_scale() - 0.75).abs() < 1e-6);
        assert_eq!(world.take_render_scale_change(), None);
        world.set_render_scale(0.75); // unchanged: no-op
        assert_eq!(world.take_render_scale_change(), None);
        world.set_render_scale(0.25); // below the floor
        assert!((world.render_scale() - 0.5).abs() < 1e-6);
        assert_eq!(world.take_render_scale_change(), Some(0.5));
        assert_eq!(world.take_render_scale_change(), None);
        world.set_render_scale(f32::NAN); // nonsense: native
        assert!((world.render_scale() - 1.0).abs() < 1e-6);
        assert_eq!(world.take_render_scale_change(), Some(1.0));
        world.set_render_scale(3.0); // above the ceiling: no further change
        assert_eq!(world.take_render_scale_change(), None);
    }

    #[test]
    fn quit_requested_before_run_still_processes_one_frame() {
        let mut app = Application::new(test_config());
        app.request_quit();
        // A quit requested before the loop starts is honored immediately:
        // the loop body never executes.
        app.run(|ctx| ctx.request_quit()).unwrap();
        assert_eq!(app.time().frame_count(), 0);
    }

    #[test]
    fn a_fixed_delta_advances_every_headless_frame_by_the_same_amount() {
        let mut app = Application::new(EngineConfig {
            fixed_delta: Some(0.25),
            ..test_config()
        });
        let mut frames = 0;
        app.run(|ctx| {
            frames += 1;
            if frames == 8 {
                ctx.request_quit();
            }
        })
        .unwrap();
        assert_eq!(app.time().frame_count(), 8);
        assert!((app.time().elapsed_seconds() - 2.0).abs() < 1e-9);
    }

    #[test]
    fn the_clock_slows_freezes_and_leaves_entities_out() {
        use automata_physics::{Collider3D, RigidBody};
        let run = |slow: bool| {
            let mut app = Application::new(EngineConfig {
                fixed_delta: Some(0.05),
                physics_timestep: Some(1.0 / 60.0),
                ..test_config()
            });
            let ball = app.world_mut().scene.spawn((
                automata_scene::Transform::from_position(glam::Vec3::new(0.0, 50.0, 0.0)),
                RigidBody::dynamic(),
                Collider3D::ball(0.5),
            ));
            let hero = app
                .world_mut()
                .scene
                .spawn((automata_scene::TimeScale::new(1.0),));
            let mut seen = Vec::new();
            let mut frames = 0;
            app.run(|ctx| {
                frames += 1;
                let (real, game) = (ctx.time().delta_seconds(), ctx.time().game_delta_seconds());
                let step = ctx
                    .scene()
                    .world()
                    .get::<&automata_scene::TimeScale>(hero)
                    .map(|t| t.step(0.0))
                    .unwrap();
                seen.push((real, game, step));
                if slow && frames == 1 {
                    ctx.world_state_mut().clock_mut().set_scale(0.5);
                }
                if slow && frames == 4 {
                    ctx.world_state_mut().clock_mut().freeze(0.075);
                }
                if frames == 10 {
                    ctx.request_quit();
                }
            })
            .unwrap();
            let y = app
                .world()
                .scene
                .world()
                .get::<&automata_scene::Transform>(ball)
                .unwrap()
                .position
                .y;
            (seen, y)
        };
        let (normal, fell) = run(false);
        let (slowed, fell_slowly) = run(true);
        assert!(normal.iter().all(|&(r, g, _)| (r - g).abs() < 1e-6));
        // From the frame after: half speed, then 0.075 s of freeze over
        // two frames, then half speed. The hero runs on real time.
        let game: Vec<f32> = slowed.iter().map(|s| s.1).collect();
        let want = [
            0.05, 0.025, 0.025, 0.025, 0.0, 0.0125, 0.025, 0.025, 0.025, 0.025,
        ];
        for (g, w) in game.iter().zip(want) {
            assert!((g - w).abs() < 1e-5, "{game:?}");
        }
        assert!(slowed.iter().all(|&(r, _, own)| (r - own).abs() < 1e-6));
        // The ball fell for less game time.
        assert!(fell_slowly > fell + 0.5, "{fell_slowly} vs {fell}");
    }

    #[test]
    fn flat_out_frames_step_less_often_in_slow_motion() {
        let mut world = WorldState::default();
        world.clock_mut().set_scale(0.25);
        let mut steps = Vec::new();
        for _ in 0..8 {
            let game = world.tick_clock(Duration::from_millis(16));
            world.step_physics(game, 1.0 / 60.0, PhysicsClock::EveryFrame);
            steps.push(world.physics3d.steps());
        }
        assert_eq!(steps, [0, 0, 0, 1, 1, 1, 1, 2]);
    }

    #[test]
    fn update_receives_an_input_state() {
        let mut app = Application::new(test_config());
        app.run(|ctx| {
            assert!(!ctx.input().pressed(automata_input::KeyCode::Space));
            assert_eq!(ctx.input().cursor_position(), None);
            ctx.request_quit();
        })
        .unwrap();
    }

    #[test]
    fn sound_is_muffled_while_the_camera_is_under_water() {
        let mut app = Application::new(EngineConfig {
            fixed_delta: Some(1.0 / 60.0),
            ..test_config()
        });
        let mut frames = 0;
        let mut camera = None;
        let mut heard = Vec::new();
        app.run(|ctx| {
            frames += 1;
            if frames == 1 {
                ctx.scene().spawn((
                    automata_scene::Transform::default(),
                    automata_renderer::Water {
                        wave_height: 0.0,
                        ..automata_renderer::Water::default()
                    },
                ));
                let eye = glam::Vec3::new(0.0, -2.0, 4.0);
                camera = Some(ctx.scene().spawn((automata_renderer::Camera3D::new(
                    eye,
                    glam::Vec3::new(0.0, -2.0, 0.0),
                ),)));
            }
            if frames == 5 {
                let cam = camera.unwrap();
                ctx.scene()
                    .world_mut()
                    .get::<&mut automata_renderer::Camera3D>(cam)
                    .unwrap()
                    .position
                    .y = 3.0;
            }
            heard.push(ctx.audio().borrow().is_underwater());
            if frames == 8 {
                ctx.request_quit();
            }
        })
        .unwrap();
        // Frames see the previous frame's camera.
        assert!(heard[3] && heard[4], "{heard:?}");
        assert!(!heard[7], "{heard:?}");
    }
}
