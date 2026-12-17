//! Videos attached to entities: the [`VideoPlayer`] component and the
//! [`VideoPlayback`] that plays them.
//!
//! A `VideoPlayer` names a video file (AV1 in `.webm`/`.mkv`/`.ivf`, see
//! [`automata_video`]) and where it shows:
//!
//! - [`VideoTarget::Screen`]: over the whole screen, under the HUD: intro
//!   videos and cutscenes. Any key, click, tap or gamepad button skips it
//!   while it's `skippable`.
//! - [`VideoTarget::Mesh`]: on the entity's mesh, as its base colour map
//!   (a TV, a cinema screen, a billboard). The rest of the material stays.
//!
//! A `WebM`'s Vorbis sound track plays with it, and the picture follows the
//! sound's clock, so they stay together. One `VideoPlayback` per running
//! scene, ticked every frame in three steps:
//!
//! 1. [`VideoPlayback::update`] starts `play_on_start` videos (first call),
//!    applies [`VideoCommand`]s (what scripts' `entity.video.play()` turns
//!    into), advances every video and its sound, and reports
//!    [`VideoEvent`]s: finished or skipped;
//! 2. [`VideoPlayback::present`] puts the newest frames into textures and
//!    onto meshes (only with a renderer: headless runs skip it, and the
//!    clocks, events and sound still run);
//! 3. [`VideoPlayback::draw`] draws full-screen videos (before the HUD).
//!
//! Relative clip paths resolve against a root folder (the scene's folder).

use std::collections::HashSet;
use std::path::Path;

use automata_audio::{AudioEngine, Samples, SoundStatus};
use automata_renderer::{DrawList, Material, Renderer, Sprite, Texture};
use automata_scene::{Entity, MeshRenderer, SceneWorld};
use automata_video::{Frame, VideoStream};
use glam::Vec2;
use serde::{Deserialize, Serialize};

pub use automata_video::{is_video_path, probe as probe_video, VideoInfo, VIDEO_EXTENSIONS};

use crate::audio_source::resolve_clip;

/// Where a [`VideoPlayer`] shows its video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum VideoTarget {
    /// Over the whole screen, under the HUD (intros, cutscenes).
    #[default]
    Screen,
    /// On the entity's mesh, as the base colour map of its material.
    Mesh,
}

impl VideoTarget {
    /// Every target, in menu order.
    pub const ALL: [Self; 2] = [Self::Screen, Self::Mesh];

    /// Its name in scripts and the Inspector (`"screen"`, `"mesh"`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Screen => "screen",
            Self::Mesh => "mesh",
        }
    }

    /// The target called `name`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.name() == name)
    }
}

/// How a full-screen video fits a screen of another shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum VideoFit {
    /// All of it shows, with black bars where the shapes differ.
    #[default]
    Contain,
    /// It fills the screen; edges that don't fit are cut off.
    Cover,
    /// It's stretched to the screen's shape.
    Stretch,
}

impl VideoFit {
    /// Every fit, in menu order.
    pub const ALL: [Self; 3] = [Self::Contain, Self::Cover, Self::Stretch];

    /// Its name in scripts and the Inspector (`"contain"`, …).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Contain => "contain",
            Self::Cover => "cover",
            Self::Stretch => "stretch",
        }
    }

    /// The fit called `name`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.name() == name)
    }

    /// The `(centre, size)` of a `video`-sized picture on a `screen`.
    #[must_use]
    pub fn place(self, video: (u32, u32), screen: (u32, u32)) -> (Vec2, Vec2) {
        let screen = Vec2::new(screen.0 as f32, screen.1 as f32);
        let video = Vec2::new(video.0.max(1) as f32, video.1.max(1) as f32);
        let size = match self {
            Self::Stretch => screen,
            Self::Contain => video * (screen / video).min_element(),
            Self::Cover => video * (screen / video).max_element(),
        };
        (screen * 0.5, size)
    }
}

/// A video attached to an entity (also its ECS component).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoPlayer {
    /// The video file, `/`-separated and relative to the scene's folder.
    pub clip: String,
    /// Where it shows.
    pub target: VideoTarget,
    /// Start playing as soon as the scene runs.
    pub play_on_start: bool,
    /// Start over when the end is reached.
    pub looping: bool,
    /// Linear volume of its sound track (`1.0` = as recorded).
    pub volume: f32,
    /// Full-screen videos: any key, click, tap or gamepad button skips it.
    pub skippable: bool,
    /// Full-screen videos: how it fits a screen of another shape.
    pub fit: VideoFit,
}

impl Default for VideoPlayer {
    fn default() -> Self {
        Self {
            clip: String::new(),
            target: VideoTarget::Screen,
            play_on_start: false,
            looping: false,
            volume: 1.0,
            skippable: true,
            fit: VideoFit::Contain,
        }
    }
}

impl VideoPlayer {
    /// A full-screen player of `clip` with default settings.
    #[must_use]
    pub fn new(clip: impl Into<String>) -> Self {
        Self {
            clip: clip.into(),
            ..Self::default()
        }
    }
}

/// A request to the [`VideoPlayback`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VideoCommand {
    /// Start (or restart) an entity's video.
    Play(Entity),
    /// Hold it at the current frame.
    Pause(Entity),
    /// Carry on after a pause.
    Resume(Entity),
    /// Stop it and take it off the screen or mesh.
    Stop(Entity),
    /// End it now, as if it had played to the end ([`VideoEvent::Skipped`]).
    Skip(Entity),
    /// Jump to a time (seconds).
    Seek(Entity, f64),
}

/// Something that happened to a video this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoEvent {
    /// It played to the end (not looping).
    Finished(Entity),
    /// It was skipped (a key press, or [`VideoCommand::Skip`]).
    Skipped(Entity),
}

/// Whether a video is going.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoStatus {
    /// Playing.
    Playing,
    /// Held at a frame.
    Paused,
    /// It played to the end (not looping).
    Finished,
    /// It was skipped.
    Skipped,
}

/// Where a video is, for scripts and the editor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoState {
    /// Playing, paused, finished or skipped.
    pub status: VideoStatus,
    /// Its position in seconds.
    pub time: f64,
    /// Its length in seconds.
    pub duration: f64,
}

impl VideoState {
    /// Playing (not paused or done).
    #[must_use]
    pub fn playing(&self) -> bool {
        self.status == VideoStatus::Playing
    }

    /// Paused.
    #[must_use]
    pub fn paused(&self) -> bool {
        self.status == VideoStatus::Paused
    }

    /// It reached the end or was skipped (and isn't playing again).
    #[must_use]
    pub fn finished(&self) -> bool {
        matches!(self.status, VideoStatus::Finished | VideoStatus::Skipped)
    }

    /// It finished by being skipped.
    #[must_use]
    pub fn skipped(&self) -> bool {
        self.status == VideoStatus::Skipped
    }
}

/// What [`VideoPlayback::update`] reports.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct VideoUpdate {
    /// Problems for the log (clips that failed, once each).
    pub messages: Vec<String>,
    /// Videos that finished or were skipped this frame.
    pub events: Vec<VideoEvent>,
}

/// One video.
struct Playing {
    entity: Entity,
    settings: VideoPlayer,
    stream: VideoStream,
    duration: f64,
    time: f64,
    status: VideoStatus,
    /// Its sound track, once decoded (`None` before, and for silent ones).
    samples: Option<Samples>,
    sound_ready: bool,
    sound: Option<u64>,
    /// The newest decoded frame, waiting for [`VideoPlayback::present`].
    frame: Option<Frame>,
    texture: Option<Texture>,
    /// For mesh targets: (the material before, the one showing the video).
    material: Option<(Material, Material)>,
}

impl std::fmt::Debug for Playing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Playing")
            .field("entity", &self.entity)
            .field("clip", &self.settings.clip)
            .field("time", &self.time)
            .finish_non_exhaustive()
    }
}

impl Playing {
    fn state(&self) -> VideoState {
        VideoState {
            status: self.status,
            time: self.time,
            duration: self.duration,
        }
    }

    fn stop_sound(&mut self, audio: &mut AudioEngine) {
        if let Some(id) = self.sound.take() {
            audio.stop(id, 0.05);
        }
    }

    /// (Re)starts the sound at the video's time, when it has one there.
    fn start_sound(&mut self, audio: &mut AudioEngine) {
        self.stop_sound(audio);
        let Some(samples) = &self.samples else {
            return;
        };
        if self.time >= samples.duration() {
            return;
        }
        let volume = f64::from(self.settings.volume.max(0.0));
        self.sound = audio.play_samples(samples, volume, self.time).ok();
        if self.status == VideoStatus::Paused {
            self.pause_sound(audio, true);
        }
    }

    fn pause_sound(&self, audio: &mut AudioEngine, paused: bool) {
        if let Some(mut sound) = self.sound.and_then(|id| audio.sound(id).ok()) {
            if paused {
                sound.pause(0.02);
            } else {
                sound.resume(0.02);
            }
        }
    }

    fn seek(&mut self, audio: &mut AudioEngine, time: f64) {
        self.time = time.clamp(0.0, self.duration);
        if self.done() {
            self.status = VideoStatus::Playing;
        }
        self.stream.seek(self.time);
        self.start_sound(audio);
    }

    /// Ends it: [`VideoStatus::Finished`] or [`VideoStatus::Skipped`].
    fn finish(&mut self, audio: &mut AudioEngine, how: VideoStatus) {
        self.status = how;
        self.stop_sound(audio);
    }

    fn done(&self) -> bool {
        matches!(self.status, VideoStatus::Finished | VideoStatus::Skipped)
    }

    /// Advances one frame: the clock, the sound, the next frame, the end.
    fn advance(&mut self, audio: &mut AudioEngine, dt: f64, messages: &mut Vec<String>) -> bool {
        if !self.sound_ready {
            if let Some(sound) = self.stream.take_sound() {
                self.sound_ready = true;
                match sound {
                    Ok(Some(s)) => {
                        self.samples = Some(Samples::new(s.sample_rate, &s.frames));
                        self.start_sound(audio);
                    }
                    Ok(None) => {}
                    Err(e) => {
                        messages.push(format!("{} plays without sound: {e}", self.settings.clip));
                    }
                }
            }
        }
        if self.status != VideoStatus::Playing {
            return false;
        }
        // The sound is the clock while it plays; otherwise frame time.
        self.time = match self.sound.and_then(|id| Some((audio.status(id)?, id))) {
            Some((SoundStatus::Playing, id)) => audio.position(id).unwrap_or(self.time + dt),
            _ => self.time + dt,
        };
        if let Some(frame) = self.stream.frame_at(self.time) {
            self.frame = Some(frame);
        }
        if let Some(e) = self.stream.error() {
            messages.push(format!("{} stopped: {e}", self.settings.clip));
            self.finish(audio, VideoStatus::Finished);
            return true;
        }
        if self.stream.finished(self.time) {
            if self.settings.looping {
                self.seek(audio, 0.0);
            } else {
                self.finish(audio, VideoStatus::Finished);
                return true;
            }
        }
        false
    }
}

/// Plays the [`VideoPlayer`]s of one running scene. See the module docs.
#[derive(Debug, Default)]
pub struct VideoPlayback {
    started: bool,
    videos: Vec<Playing>,
    /// Mesh materials to put back (the video stopped): entity, before,
    /// and the video's material (only swapped back if still showing).
    restore: Vec<(Entity, Material, Material)>,
    /// Clips that failed to open, reported once each.
    failed: HashSet<String>,
    /// For the black bars behind full-screen videos.
    white: Option<Texture>,
}

impl VideoPlayback {
    /// A playback that hasn't started yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs one frame: starts `play_on_start` videos (first call only),
    /// applies `commands`, skips skippable full-screen videos when `skip`
    /// (any key, click, tap or button went down), then advances every
    /// video by `dt` seconds (or along its sound).
    pub fn update(
        &mut self,
        world: &SceneWorld,
        audio: &mut AudioEngine,
        root: Option<&Path>,
        dt: f64,
        skip: bool,
        commands: impl IntoIterator<Item = VideoCommand>,
    ) -> VideoUpdate {
        let mut out = VideoUpdate::default();
        if !self.started {
            self.started = true;
            let autoplay: Vec<Entity> = world
                .query::<(Entity, &VideoPlayer)>()
                .iter()
                .filter(|(_, v)| v.play_on_start)
                .map(|(e, _)| e)
                .collect();
            for entity in autoplay {
                self.play(world, audio, root, entity, &mut out.messages);
            }
        }
        for command in commands {
            self.apply(world, audio, root, command, &mut out);
        }
        // Skippable full-screen videos end on any press (the press that
        // started one this frame doesn't count: it's not showing yet).
        if skip {
            for v in &mut self.videos {
                let showing = v.frame.is_some() || v.texture.is_some();
                if v.settings.target == VideoTarget::Screen
                    && v.settings.skippable
                    && !v.done()
                    && showing
                {
                    v.finish(audio, VideoStatus::Skipped);
                    out.events.push(VideoEvent::Skipped(v.entity));
                }
            }
        }
        // Videos whose entity is gone stop.
        let gone: Vec<Entity> = self
            .videos
            .iter()
            .map(|v| v.entity)
            .filter(|e| !world.contains(*e))
            .collect();
        for entity in gone {
            self.stop(audio, entity);
        }
        for v in &mut self.videos {
            if v.advance(audio, dt, &mut out.messages) {
                out.events.push(VideoEvent::Finished(v.entity));
            }
        }
        out
    }

    fn apply(
        &mut self,
        world: &SceneWorld,
        audio: &mut AudioEngine,
        root: Option<&Path>,
        command: VideoCommand,
        out: &mut VideoUpdate,
    ) {
        let find = |videos: &mut Vec<Playing>, entity: Entity| {
            videos.iter_mut().position(|v| v.entity == entity)
        };
        match command {
            VideoCommand::Play(entity) => self.play(world, audio, root, entity, &mut out.messages),
            VideoCommand::Stop(entity) => self.stop(audio, entity),
            VideoCommand::Pause(entity) | VideoCommand::Resume(entity) => {
                let pause = matches!(command, VideoCommand::Pause(_));
                if let Some(i) = find(&mut self.videos, entity) {
                    let v = &mut self.videos[i];
                    let (from, to) = if pause {
                        (VideoStatus::Playing, VideoStatus::Paused)
                    } else {
                        (VideoStatus::Paused, VideoStatus::Playing)
                    };
                    if v.status == from {
                        v.status = to;
                        v.pause_sound(audio, pause);
                    }
                }
            }
            VideoCommand::Skip(entity) => {
                if let Some(i) = find(&mut self.videos, entity) {
                    if !self.videos[i].done() {
                        self.videos[i].finish(audio, VideoStatus::Skipped);
                        out.events.push(VideoEvent::Skipped(entity));
                    }
                }
            }
            VideoCommand::Seek(entity, time) => {
                if let Some(i) = find(&mut self.videos, entity) {
                    self.videos[i].seek(audio, time);
                }
            }
        }
    }

    fn play(
        &mut self,
        world: &SceneWorld,
        audio: &mut AudioEngine,
        root: Option<&Path>,
        entity: Entity,
        messages: &mut Vec<String>,
    ) {
        let Some(settings) = world.get::<&VideoPlayer>(entity).ok().map(|v| (*v).clone()) else {
            return;
        };
        if settings.clip.is_empty() {
            return;
        }
        // Restart rather than layer: play() on a playing video starts over
        // (keeping the decoded sound when it's the same clip).
        let mut samples = None;
        if let Some(i) = self.videos.iter().position(|v| v.entity == entity) {
            let mut old = self.videos.remove(i);
            old.stop_sound(audio);
            if old.settings.clip == settings.clip {
                samples = old.samples.take();
            }
            if let Some((before, showing)) = old.material.take() {
                self.restore.push((entity, before, showing));
            }
        }
        let file = resolve_clip(root, &settings.clip);
        let stream = match VideoStream::open(&file) {
            Ok(s) => s,
            Err(e) => {
                if self.failed.insert(settings.clip.clone()) {
                    messages.push(format!("Couldn't play {}: {e}", settings.clip));
                }
                return;
            }
        };
        if let Some(problem) = stream.info().sound_problem() {
            if self.failed.insert(format!("{}#sound", settings.clip)) {
                messages.push(format!("{}: {problem}", settings.clip));
            }
        }
        let mut v = Playing {
            entity,
            duration: stream.info().duration,
            stream,
            settings,
            time: 0.0,
            status: VideoStatus::Playing,
            sound_ready: samples.is_some(),
            samples,
            sound: None,
            frame: None,
            texture: None,
            material: None,
        };
        v.start_sound(audio);
        self.videos.push(v);
    }

    fn stop(&mut self, audio: &mut AudioEngine, entity: Entity) {
        self.videos.retain_mut(|v| {
            if v.entity != entity {
                return true;
            }
            v.stop_sound(audio);
            if let Some((before, showing)) = v.material.take() {
                self.restore.push((entity, before, showing));
            }
            false
        });
    }

    /// Puts the newest frames into textures and the textures onto meshes
    /// (and stopped videos' materials back). Call it after
    /// [`Self::update`], once a frame, when there's a renderer.
    pub fn present(&mut self, world: &SceneWorld, renderer: &Renderer) {
        if self.white.is_none() {
            self.white = Some(renderer.white_texture());
        }
        for (entity, before, showing) in self.restore.drain(..) {
            if let Ok(mut mesh) = world.get::<&mut MeshRenderer>(entity) {
                if mesh.material.shares_with(&showing) {
                    mesh.material = before;
                }
            }
        }
        for v in &mut self.videos {
            if let Some(frame) = v.frame.take() {
                let size = (frame.width, frame.height);
                match &v.texture {
                    Some(t) if t.size() == size => renderer.update_texture_rgba(t, &frame.rgba),
                    _ => {
                        v.texture = Some(renderer.create_texture_rgba(size.0, size.1, &frame.rgba));
                        // A new texture: the mesh's material is remade.
                        if let Some((before, _)) = &v.material {
                            v.material = Some((before.clone(), before.clone()));
                        }
                    }
                }
            }
            if v.settings.target != VideoTarget::Mesh {
                continue;
            }
            let (Some(texture), Ok(mut mesh)) =
                (&v.texture, world.get::<&mut MeshRenderer>(v.entity))
            else {
                continue;
            };
            let showing = v
                .material
                .as_ref()
                .is_some_and(|(_, m)| mesh.material.shares_with(m));
            if !showing {
                // First frame, a new texture, or the material changed
                // underneath (a hot-reloaded material file).
                let before = match &v.material {
                    Some((before, applied))
                        if !mesh.material.shares_with(applied)
                            && !mesh.material.shares_with(before) =>
                    {
                        mesh.material.clone()
                    }
                    Some((before, _)) => before.clone(),
                    None => mesh.material.clone(),
                };
                let applied = renderer.with_base_texture(&before, texture);
                mesh.material = applied.clone();
                v.material = Some((before, applied));
            }
        }
    }

    /// Draws full-screen videos on a `screen`-sized frame (pixels), over
    /// black: call it before the HUD's screen sprites.
    pub fn draw(&self, draw: &mut DrawList, screen: (u32, u32)) {
        for sprite in self.sprites(screen) {
            draw.screen_sprite(sprite);
        }
    }

    /// The screen sprites [`Self::draw`] draws: for each full-screen
    /// video, a black backdrop and the fitted frame.
    #[must_use]
    pub fn sprites(&self, screen: (u32, u32)) -> Vec<Sprite> {
        let mut out = Vec::new();
        for v in &self.videos {
            if v.settings.target != VideoTarget::Screen || v.done() {
                continue;
            }
            let Some(texture) = &v.texture else {
                continue;
            };
            let full = Vec2::new(screen.0 as f32, screen.1 as f32);
            if let Some(white) = &self.white {
                out.push(
                    Sprite::new(white.clone())
                        .position(full * 0.5)
                        .size(full)
                        .color([0.0, 0.0, 0.0, 1.0]),
                );
            }
            let (centre, size) = v.settings.fit.place(texture.size(), screen);
            out.push(Sprite::new(texture.clone()).position(centre).size(size));
        }
        out
    }

    /// Whether a full-screen video is on (a cutscene): playing or paused,
    /// with or without a renderer, so game logic reads the same headless.
    #[must_use]
    pub fn covers_screen(&self) -> bool {
        self.videos
            .iter()
            .any(|v| v.settings.target == VideoTarget::Screen && !v.done())
    }

    /// Where an entity's video is, if it has been played.
    #[must_use]
    pub fn state(&self, entity: Entity) -> Option<VideoState> {
        self.videos
            .iter()
            .find(|v| v.entity == entity)
            .map(Playing::state)
    }

    /// Every played video's state.
    pub fn states(&self) -> impl Iterator<Item = (Entity, VideoState)> + '_ {
        self.videos.iter().map(|v| (v.entity, v.state()))
    }

    /// Whether an entity's video is playing (started, not paused or done).
    #[must_use]
    pub fn is_playing(&self, entity: Entity) -> bool {
        self.state(entity).is_some_and(|s| s.playing())
    }

    /// Number of videos started (playing, paused or finished).
    #[must_use]
    pub fn video_count(&self) -> usize {
        self.videos.len()
    }

    /// Pauses every video's sound (the game is paused; [`Self::update`]
    /// isn't called meanwhile, so the pictures hold too).
    pub fn pause_all(&self, audio: &mut AudioEngine) {
        for v in &self.videos {
            v.pause_sound(audio, true);
        }
    }

    /// Resumes what [`Self::pause_all`] paused (not videos paused on their
    /// own).
    pub fn resume_all(&self, audio: &mut AudioEngine) {
        for v in self
            .videos
            .iter()
            .filter(|v| v.status == VideoStatus::Playing)
        {
            v.pause_sound(audio, false);
        }
    }

    /// Stops everything (the scene is ending).
    pub fn stop_all(&mut self, audio: &mut AudioEngine) {
        for mut v in self.videos.drain(..) {
            v.stop_sound(audio);
        }
        self.restore.clear();
    }
}

/// Whether any key, mouse button, finger or gamepad button went down this
/// frame: what skips a skippable full-screen video.
#[must_use]
pub fn skip_pressed<'a>(
    input: &automata_input::InputState,
    gamepad_events: impl IntoIterator<Item = &'a automata_input::GamepadEvent>,
) -> bool {
    input.any_just_pressed()
        || gamepad_events.into_iter().any(|e| {
            matches!(
                e,
                automata_input::GamepadEvent::Button { pressed: true, .. }
            )
        })
}

/// What's wrong with a video file for the engine, if anything: unreadable,
/// not a video, not AV1 (an error), or sound it can't play (a warning:
/// `Ok(Some(..))`).
///
/// # Errors
///
/// The file doesn't play: why, and what to do.
pub fn check_video(path: &Path) -> Result<Option<String>, String> {
    let info = automata_video::probe(path).map_err(|e| e.to_string())?;
    info.playable().map_err(|e| e.to_string())?;
    Ok(info.sound_problem())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn clips() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../automata-video/tests/data")
    }

    /// Ticks until `done` or 20 s of wall time (the decoder thread).
    fn tick_until(
        playback: &mut VideoPlayback,
        world: &SceneWorld,
        audio: &mut AudioEngine,
        mut done: impl FnMut(&VideoPlayback, &VideoUpdate) -> bool,
    ) -> Vec<VideoEvent> {
        let mut events = Vec::new();
        let start = std::time::Instant::now();
        loop {
            audio.pump_frame(0.02);
            let up = playback.update(world, audio, Some(&clips()), 0.02, false, []);
            assert!(up.messages.is_empty(), "{:?}", up.messages);
            events.extend(up.events.iter().copied());
            if done(playback, &up) {
                return events;
            }
            assert!(start.elapsed().as_secs() < 20, "timed out");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn names_and_fits() {
        for t in VideoTarget::ALL {
            assert_eq!(VideoTarget::from_name(t.name()), Some(t));
        }
        for f in VideoFit::ALL {
            assert_eq!(VideoFit::from_name(f.name()), Some(f));
        }
        assert!(is_video_path(Path::new("intro.WEBM")));
        assert!(!is_video_path(Path::new("intro.mp4")));
        // A 4:3 video on a 16:9 screen.
        let (centre, size) = VideoFit::Contain.place((640, 480), (1280, 720));
        assert_eq!(centre, Vec2::new(640.0, 360.0));
        assert_eq!(size, Vec2::new(960.0, 720.0));
        assert_eq!(
            VideoFit::Cover.place((640, 480), (1280, 720)).1,
            Vec2::new(1280.0, 960.0)
        );
        assert_eq!(
            VideoFit::Stretch.place((640, 480), (1280, 720)).1,
            Vec2::new(1280.0, 720.0)
        );
    }

    #[test]
    fn play_on_start_runs_to_the_end_and_reports_it() {
        let mut world = SceneWorld::new();
        let intro = world.spawn((VideoPlayer {
            play_on_start: true,
            skippable: false,
            ..VideoPlayer::new("tiny.webm")
        },));
        let mut audio = AudioEngine::new();
        let mut playback = VideoPlayback::new();
        let events = tick_until(&mut playback, &world, &mut audio, |p, _| {
            p.state(intro).is_some_and(|s| s.finished())
        });
        assert_eq!(events, [VideoEvent::Finished(intro)]);
        let state = playback.state(intro).unwrap();
        assert_eq!(state.status, VideoStatus::Finished);
        assert!(!state.playing() && state.finished() && !state.skipped());
        assert!((1.0..1.3).contains(&state.time), "{}", state.time);
        assert!((state.duration - 1.0).abs() < 0.1);
        // The sound track played (and has ended with the picture).
        assert_eq!(audio.sound_count(), 0);
    }

    #[test]
    fn skipping_pausing_seeking_and_looping() {
        let mut world = SceneWorld::new();
        let cutscene = world.spawn((VideoPlayer::new("tiny.webm"),));
        let tv = world.spawn((VideoPlayer {
            target: VideoTarget::Mesh,
            looping: true,
            ..VideoPlayer::new("tiny.ivf")
        },));
        let mut audio = AudioEngine::new();
        let mut playback = VideoPlayback::new();
        let root = clips();
        let up = playback.update(
            &world,
            &mut audio,
            Some(&root),
            0.0,
            false,
            [VideoCommand::Play(cutscene), VideoCommand::Play(tv)],
        );
        assert!(up.messages.is_empty(), "{:?}", up.messages);
        assert_eq!(playback.video_count(), 2);
        // Wait for the first picture, then press a key: only the
        // full-screen one skips.
        tick_until(&mut playback, &world, &mut audio, |p, _| {
            p.videos.iter().all(|v| v.frame.is_some())
        });
        let up = playback.update(&world, &mut audio, Some(&root), 0.02, true, []);
        assert_eq!(up.events, [VideoEvent::Skipped(cutscene)]);
        let skipped = playback.state(cutscene).unwrap();
        assert!(skipped.finished() && skipped.skipped());
        assert!(playback.is_playing(tv));
        // Pause holds the clock; resume carries on.
        playback.update(
            &world,
            &mut audio,
            Some(&root),
            0.0,
            false,
            [VideoCommand::Pause(tv)],
        );
        let held = playback.state(tv).unwrap();
        assert!(held.paused() && !held.playing());
        playback.update(&world, &mut audio, Some(&root), 0.5, false, []);
        assert!((playback.state(tv).unwrap().time - held.time).abs() < 1e-9);
        playback.update(
            &world,
            &mut audio,
            Some(&root),
            0.0,
            false,
            [VideoCommand::Resume(tv)],
        );
        assert!(playback.is_playing(tv));
        // Seek near the end; looping takes it back round without an event.
        playback.update(
            &world,
            &mut audio,
            Some(&root),
            0.0,
            false,
            [VideoCommand::Seek(tv, 0.95)],
        );
        let events = tick_until(&mut playback, &world, &mut audio, |p, _| {
            p.state(tv).is_some_and(|s| s.time < 0.5)
        });
        assert!(events.is_empty(), "{events:?}");
        assert!(playback.is_playing(tv));
        // Skip by command, stop, and despawning.
        let up = playback.update(
            &world,
            &mut audio,
            Some(&root),
            0.0,
            false,
            [VideoCommand::Skip(tv)],
        );
        assert_eq!(up.events, [VideoEvent::Skipped(tv)]);
        playback.update(
            &world,
            &mut audio,
            Some(&root),
            0.0,
            false,
            [VideoCommand::Stop(tv)],
        );
        assert!(playback.state(tv).is_none());
        world.despawn(cutscene).unwrap();
        playback.update(&world, &mut audio, Some(&root), 0.0, false, []);
        assert_eq!(playback.video_count(), 0);
    }

    #[test]
    fn missing_and_wrong_clips_are_reported_once() {
        let dir = std::env::temp_dir().join(format!("video-check-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("notes.webm"), b"not a video").unwrap();
        let mut world = SceneWorld::new();
        let a = world.spawn((VideoPlayer::new("nope.webm"),));
        let b = world.spawn((VideoPlayer::new("notes.webm"),));
        let mut audio = AudioEngine::new();
        let mut playback = VideoPlayback::new();
        let up = playback.update(
            &world,
            &mut audio,
            Some(&dir),
            0.0,
            false,
            [VideoCommand::Play(a), VideoCommand::Play(b)],
        );
        assert_eq!(up.messages.len(), 2, "{:?}", up.messages);
        assert!(up.messages[0].contains("nope.webm"));
        assert!(up.messages[1].contains("notes.webm"));
        let up = playback.update(
            &world,
            &mut audio,
            Some(&dir),
            0.0,
            false,
            [VideoCommand::Play(a)],
        );
        assert!(up.messages.is_empty(), "reported once");
        assert_eq!(playback.video_count(), 0);

        assert_eq!(check_video(&clips().join("tiny.webm")), Ok(None));
        assert!(check_video(&dir.join("notes.webm")).is_err());
        assert!(check_video(&dir.join("gone.webm")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
