//! Cutscenes on the ECS world: playing `.cutscene.ron` files
//! ([`automata_assets::cutscene`]) and the [`Hidden`] marker.
//!
//! A [`CutscenePlayer`] component names a cutscene file; with Play On
//! Start it plays as the scene starts, and scripts start any file with
//! [`play_cutscene`] (`ctx.cutscene.play`). One cutscene plays at a time.
//! Each frame, before animation, [`run_cutscenes`] moves it on:
//!
//! - Camera shots become the view: [`cutscene_camera`] (the renderer looks
//!   through it instead of the scene's camera).
//! - Animation items play clips and graph states on their entities, and
//!   keyframe tracks write their values like a playing clip would.
//! - Visibility keys add and remove [`Hidden`].
//! - Sounds and videos come out as [`CutsceneCue`]s for the host, which
//!   owns the audio engine and the video playback.
//! - Events, starts, skips and ends come out as [`CutsceneNews`]
//!   (`cutscene:<event>`, `cutscene:finished`... for scripts), numbered so
//!   readers see each once.
//! - The fade colour and the subtitle showing are [`cutscene_overlay`],
//!   drawn over the frame by whoever draws the HUD, with the letterbox
//!   bars under the subtitle.
//!
//! A cutscene with Cutscene tracks plays [expanded](Cutscene::expanded):
//! each inner cutscene's items join it, moved to where the track starts,
//! so they run on its clock, and skip with it. One that contains itself
//! plays that part once (with a warning).
//!
//! Skipping ([`skip_cutscene`], or a skip key while a skippable one plays)
//! jumps to the end state: every entity lands where the cutscene leaves
//! it, the last clip of each Animation track plays from where it would be,
//! and kept sounds start; events that hadn't happened yet don't fire.

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use automata_assets::cutscene::{Cutscene, CutsceneTrack, Shot, VideoOp};
use automata_renderer::Camera3D;
use glam::Vec3;
use hecs::Entity;
use serde::{Deserialize, Serialize};

use crate::animation::{command_animation, AnimationCommand, PlayOptions};
use crate::key_anim::KeyBinding;
use crate::scene::{Name, SceneWorld};
use crate::transform::{GlobalTransform, Parent};

/// Hides an entity, and every entity under it, from the renderer (meshes,
/// sprites, lights, particles) and from physics queries (rays and shape
/// casts pass through it). It still collides and runs its scripts.
/// Scripts set it with `entity.visible`; cutscenes with Visibility tracks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Hidden;

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_true(v: &bool) -> bool {
    *v
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_false(v: &bool) -> bool {
    !*v
}

/// Plays a cutscene file: as the scene starts (Play On Start), or when a
/// script asks (`ctx.cutscene.play`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CutscenePlayer {
    /// The `.cutscene.ron` file, relative to the scene's folder.
    pub file: String,
    /// Play it as soon as the scene starts.
    #[serde(skip_serializing_if = "is_false")]
    pub play_on_start: bool,
    /// The player may skip it (Enter, Space, or a gamepad's Start or A).
    #[serde(skip_serializing_if = "is_true")]
    pub skippable: bool,
    /// Scripts see no keys, buttons or mouse movement while it plays,
    /// and the built-in player and vehicle controls rest.
    #[serde(skip_serializing_if = "is_true")]
    pub hold_input: bool,
}

impl Default for CutscenePlayer {
    fn default() -> Self {
        Self {
            file: String::new(),
            play_on_start: false,
            skippable: true,
            hold_input: true,
        }
    }
}

impl CutscenePlayer {
    /// A player for `file` that waits to be played.
    #[must_use]
    pub fn new(file: impl Into<String>) -> Self {
        Self {
            file: file.into(),
            ..Self::default()
        }
    }

    /// How it plays.
    #[must_use]
    pub fn options(&self) -> CutsceneOptions {
        CutsceneOptions {
            skippable: self.skippable,
            hold_input: self.hold_input,
        }
    }
}

/// How a cutscene plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CutsceneOptions {
    /// The player may skip it.
    pub skippable: bool,
    /// Input is held from scripts and the built-in controls while it plays.
    pub hold_input: bool,
}

impl Default for CutsceneOptions {
    fn default() -> Self {
        Self {
            skippable: true,
            hold_input: true,
        }
    }
}

/// What happened to a cutscene.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CutsceneNewsKind {
    /// It started (`cutscene:started`).
    Started,
    /// Its Events track reached an event (`cutscene:<name>`).
    Event(String),
    /// It was skipped (`cutscene:skipped`, then `cutscene:finished`).
    Skipped,
    /// It was stopped early, without its end state (`cutscene:stopped`).
    Stopped,
    /// It ended, played out or skipped (`cutscene:finished`).
    Finished,
}

impl CutsceneNewsKind {
    /// What follows `cutscene:` in the channel scripts hear it on.
    #[must_use]
    pub fn channel(&self) -> &str {
        match self {
            CutsceneNewsKind::Started => "started",
            CutsceneNewsKind::Event(name) => name,
            CutsceneNewsKind::Skipped => "skipped",
            CutsceneNewsKind::Stopped => "stopped",
            CutsceneNewsKind::Finished => "finished",
        }
    }

    /// The kind's name for scripts: `"started"`, `"event"`, `"skipped"`,
    /// `"stopped"` or `"finished"`.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            CutsceneNewsKind::Started => "started",
            CutsceneNewsKind::Event(_) => "event",
            CutsceneNewsKind::Skipped => "skipped",
            CutsceneNewsKind::Stopped => "stopped",
            CutsceneNewsKind::Finished => "finished",
        }
    }
}

/// One thing that happened to a cutscene, numbered: a reader keeps the
/// last number it saw and takes only newer news.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutsceneNews {
    /// Increases with every piece of news (across worlds).
    pub seq: u64,
    /// The cutscene file.
    pub path: String,
    /// What happened.
    pub kind: CutsceneNewsKind,
}

/// A request for the host, which owns the audio engine and the videos.
#[derive(Debug, Clone, PartialEq)]
pub enum CutsceneCue {
    /// Start a sound (not at a position).
    PlaySound {
        /// Names the sound for [`CutsceneCue::StopSound`].
        key: u64,
        /// The sound file (relative to the asset root).
        path: String,
        /// Linear volume.
        volume: f32,
        /// Speed and pitch multiplier.
        pitch: f32,
        /// Seconds to fade in.
        fade_in: f32,
        /// Start over when it ends.
        looping: bool,
    },
    /// Stop a sound [`CutsceneCue::PlaySound`] started.
    StopSound {
        /// The sound's key.
        key: u64,
        /// Seconds to fade out.
        fade_out: f32,
    },
    /// A request to an entity's Video Player.
    Video {
        /// The entity.
        entity: Entity,
        /// What to do.
        op: VideoOp,
    },
}

/// What [`run_cutscenes`] asks of the host this frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CutsceneFrame {
    /// Sounds and videos to start and stop, in order.
    pub cues: Vec<CutsceneCue>,
}

/// The cutscene playing, as scripts see it (`ctx.cutscene`).
#[derive(Debug, Clone, PartialEq)]
pub struct CutsceneStatus {
    /// The entity whose [`CutscenePlayer`] plays it.
    pub entity: Entity,
    /// The cutscene file.
    pub path: String,
    /// Seconds into it.
    pub time: f32,
    /// How long it is.
    pub length: f32,
    /// Whether the player may skip it.
    pub skippable: bool,
    /// Whether input is held while it plays.
    pub hold_input: bool,
}

/// What a playing cutscene draws over the frame (on top of the HUD).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CutsceneOverlay {
    /// A full-screen colour (its alpha says how much it covers).
    pub fade: Option<[f32; 4]>,
    /// The subtitle showing: a string-table key or plain text.
    pub subtitle: Option<String>,
    /// How far the letterbox bars are in, 0 to 1 (see
    /// [`automata_assets::letterbox_bar`] for their height); drawn under
    /// the subtitle.
    pub letterbox: f32,
}

/// News kept per player for readers that look once a frame.
const NEWS_KEPT: usize = 32;

static NEWS_SEQ: AtomicU64 = AtomicU64::new(1);
static SOUND_KEY: AtomicU64 = AtomicU64::new(1);

/// A cutscene's playback, on its [`CutscenePlayer`]'s entity.
#[derive(Debug, Default)]
pub struct CutsceneState {
    /// Play On Start was looked at.
    autoplayed: bool,
    /// The cutscene playing, if one is.
    run: Option<Box<Run>>,
    /// Recent news, oldest first.
    news: VecDeque<CutsceneNews>,
    /// Cues waiting for the host.
    pending: Vec<CutsceneCue>,
}

impl CutsceneState {
    fn tell(&mut self, path: &str, kind: CutsceneNewsKind) {
        if self.news.len() >= NEWS_KEPT {
            self.news.pop_front();
        }
        self.news.push_back(CutsceneNews {
            seq: NEWS_SEQ.fetch_add(1, Ordering::Relaxed),
            path: path.to_string(),
            kind,
        });
    }
}

/// A sound a cutscene started.
#[derive(Debug, Clone, Copy)]
struct LiveSound {
    key: u64,
    /// When the cutscene stops it (its duration ran out).
    stop_at: Option<f32>,
    fade_out: f32,
    keep: bool,
}

/// One cutscene playing.
#[derive(Debug)]
struct Run {
    path: String,
    cutscene: Arc<Cutscene>,
    time: f32,
    length: f32,
    options: CutsceneOptions,
    /// Per track: the next discrete item to happen.
    cursors: Vec<usize>,
    /// Per track: a Keyframes track's bindings.
    bindings: Vec<Option<Arc<[KeyBinding]>>>,
    /// Per track: a Video track's last request.
    video_ops: Vec<Option<VideoOp>>,
    sounds: Vec<LiveSound>,
    camera: Option<Camera3D>,
}

impl Run {
    fn new(path: &str, cutscene: Arc<Cutscene>, options: CutsceneOptions) -> Self {
        let n = cutscene.tracks.len();
        let bindings = cutscene
            .tracks
            .iter()
            .map(|t| match t {
                CutsceneTrack::Keyframes { clip, .. } => Some(
                    clip.tracks
                        .iter()
                        .enumerate()
                        .filter(|(_, tr)| !tr.keys.is_empty())
                        .map(|(i, tr)| KeyBinding {
                            node: i,
                            target: tr.target.clone(),
                            property: tr.property.clone(),
                            kind: tr.keys[0].value,
                        })
                        .collect::<Vec<_>>()
                        .into(),
                ),
                _ => None,
            })
            .collect();
        Self {
            path: path.to_string(),
            length: cutscene.duration(),
            cutscene,
            time: 0.0,
            options,
            cursors: vec![0; n],
            bindings,
            video_ops: vec![None; n],
            sounds: Vec::new(),
            camera: None,
        }
    }
}

/// The entity named `name`, if any.
fn named(world: &SceneWorld, name: &str) -> Option<Entity> {
    if name.is_empty() {
        return None;
    }
    world
        .query::<(Entity, &Name)>()
        .iter()
        .find(|(_, n)| n.0 == name)
        .map(|(e, _)| e)
}

fn same_file(a: &str, b: &str) -> bool {
    let norm = |p: &str| p.replace('\\', "/").trim_start_matches("./").to_string();
    norm(a) == norm(b)
}

/// Starts the cutscene in `path` (relative to the asset root), stopping
/// the one playing. It plays on the [`CutscenePlayer`] naming that file, or
/// on a new entity called "Cutscene" when none does. Returns that entity.
///
/// # Errors
/// The file is missing or isn't a cutscene.
pub fn play_cutscene(
    world: &mut SceneWorld,
    path: &str,
    options: CutsceneOptions,
) -> Result<Entity, String> {
    let (cutscene, problems) = automata_assets::load_expanded(path).map_err(|e| e.to_string())?;
    for problem in problems {
        tracing::warn!("{path}: {problem}");
    }
    stop_cutscene(world);
    let found = world
        .query::<(Entity, &CutscenePlayer)>()
        .iter()
        .find(|(_, p)| same_file(&p.file, path))
        .map(|(e, _)| e);
    let entity = found.unwrap_or_else(|| {
        world.spawn((
            Name::new("Cutscene"),
            CutscenePlayer {
                file: path.to_string(),
                play_on_start: false,
                skippable: options.skippable,
                hold_input: options.hold_input,
            },
        ))
    });
    if world.get::<&CutsceneState>(entity).is_err() {
        let _ = world.insert_one(
            entity,
            CutsceneState {
                autoplayed: true,
                ..CutsceneState::default()
            },
        );
    }
    if let Ok(mut state) = world.get::<&mut CutsceneState>(entity) {
        state.autoplayed = true;
        state.run = Some(Box::new(Run::new(path, cutscene, options)));
        state.tell(path, CutsceneNewsKind::Started);
    }
    Ok(entity)
}

/// The entities with a cutscene playing.
fn playing(world: &SceneWorld) -> Vec<Entity> {
    world
        .query::<(Entity, &CutsceneState)>()
        .iter()
        .filter(|(_, s)| s.run.is_some())
        .map(|(e, _)| e)
        .collect()
}

fn take_run(world: &SceneWorld, entity: Entity) -> Option<Box<Run>> {
    world.get::<&mut CutsceneState>(entity).ok()?.run.take()
}

/// Stops the cutscene playing where it is (no end state): its camera lets
/// go, its sounds stop. Returns whether one was playing.
pub fn stop_cutscene(world: &mut SceneWorld) -> bool {
    let mut any = false;
    for entity in playing(world) {
        if let Some(run) = take_run(world, entity) {
            finish(world, entity, &run, &[CutsceneNewsKind::Stopped]);
            any = true;
        }
    }
    any
}

/// Skips the cutscene playing to its end state (see the module docs),
/// skippable or not. Returns whether one was playing.
pub fn skip_cutscene(world: &mut SceneWorld) -> bool {
    let mut any = false;
    for entity in playing(world) {
        if let Some(mut run) = take_run(world, entity) {
            skip_run(world, entity, &mut run);
            any = true;
        }
    }
    any
}

/// The cutscene playing, if one is.
#[must_use]
pub fn cutscene_status(world: &SceneWorld) -> Option<CutsceneStatus> {
    world
        .query::<(Entity, &CutsceneState)>()
        .iter()
        .find_map(|(entity, s)| {
            let run = s.run.as_ref()?;
            Some(CutsceneStatus {
                entity,
                path: run.path.clone(),
                time: run.time,
                length: run.length,
                skippable: run.options.skippable,
                hold_input: run.options.hold_input,
            })
        })
}

/// Whether a playing cutscene holds the input (scripts see no keys and the
/// built-in controls rest).
#[must_use]
pub fn cutscene_holds_input(world: &SceneWorld) -> bool {
    cutscene_status(world).is_some_and(|s| s.hold_input)
}

/// Every player's recent news, oldest first (see [`CutsceneNews::seq`]).
#[must_use]
pub fn cutscene_news(world: &SceneWorld) -> Vec<CutsceneNews> {
    let mut out: Vec<CutsceneNews> = world
        .query::<&CutsceneState>()
        .iter()
        .flat_map(|s| s.news.iter().cloned())
        .collect();
    out.sort_by_key(|n| n.seq);
    out
}

/// The camera a playing cutscene looks through, if it has a shot now.
#[must_use]
pub fn cutscene_camera(world: &SceneWorld) -> Option<Camera3D> {
    world
        .query::<&CutsceneState>()
        .iter()
        .find_map(|s| s.run.as_ref().and_then(|r| r.camera))
}

/// The fade and subtitle of the cutscene playing.
#[must_use]
pub fn cutscene_overlay(world: &SceneWorld) -> CutsceneOverlay {
    world
        .query::<&CutsceneState>()
        .iter()
        .find_map(|s| {
            let run = s.run.as_ref()?;
            Some(CutsceneOverlay {
                fade: run.cutscene.fade_at(run.time),
                subtitle: run.cutscene.subtitle_at(run.time).map(str::to_string),
                letterbox: run.cutscene.letterbox_at(run.time),
            })
        })
        .unwrap_or_default()
}

/// Whether `entity`, or an entity above it, is [`Hidden`].
#[must_use]
pub fn is_hidden(world: &SceneWorld, entity: Entity) -> bool {
    let mut at = Some(entity);
    for _ in 0..64 {
        let Some(e) = at else {
            return false;
        };
        if world.get::<&Hidden>(e).is_ok() {
            return true;
        }
        at = world.get::<&Parent>(e).ok().map(|p| p.0);
    }
    false
}

/// Every entity that's [`Hidden`] or under a hidden one (empty, quickly,
/// when nothing is hidden).
#[must_use]
pub fn hidden_entities(world: &SceneWorld) -> HashSet<Entity> {
    let mut out: HashSet<Entity> = world
        .query::<(Entity, &Hidden)>()
        .iter()
        .map(|(e, _)| e)
        .collect();
    if out.is_empty() {
        return out;
    }
    let children: Vec<Entity> = world
        .query::<(Entity, &Parent)>()
        .iter()
        .map(|(e, _)| e)
        .collect();
    for e in children {
        if !out.contains(&e) && is_hidden(world, e) {
            out.insert(e);
        }
    }
    out
}

/// Shows or hides an entity (see [`Hidden`]).
pub fn set_visible(world: &mut SceneWorld, entity: Entity, visible: bool) {
    if visible {
        let _ = world.remove_one::<Hidden>(entity);
    } else if world.get::<&Hidden>(entity).is_err() {
        let _ = world.insert_one(entity, Hidden);
    }
}

/// Moves the playing cutscene on by `dt` seconds (starting Play On Start
/// ones the first time), skipping it when `skip` (a skip key went down)
/// and it's skippable. Run once per frame before animation; the host
/// plays the returned cues.
pub fn run_cutscenes(world: &mut SceneWorld, dt: f32, skip: bool) -> CutsceneFrame {
    autoplay(world);
    let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
    for entity in playing(world) {
        let Some(mut run) = take_run(world, entity) else {
            continue;
        };
        if skip && run.options.skippable {
            skip_run(world, entity, &mut run);
            continue;
        }
        if tick(world, entity, &mut run, dt) {
            finish(world, entity, &run, &[CutsceneNewsKind::Finished]);
        } else if let Ok(mut state) = world.get::<&mut CutsceneState>(entity) {
            state.run = Some(run);
        }
    }
    let mut frame = CutsceneFrame::default();
    for state in &mut world.query::<&mut CutsceneState>() {
        frame.cues.append(&mut state.pending);
    }
    frame
}

/// Starts the first Play On Start cutscene not looked at yet.
fn autoplay(world: &mut SceneWorld) {
    let fresh: Vec<(Entity, CutscenePlayer)> = world
        .query::<(Entity, &CutscenePlayer, Option<&CutsceneState>)>()
        .iter()
        .filter(|(_, _, s)| s.is_none_or(|s| !s.autoplayed))
        .map(|(e, p, _)| (e, p.clone()))
        .collect();
    if fresh.is_empty() {
        return;
    }
    for (entity, _) in &fresh {
        if world.get::<&CutsceneState>(*entity).is_err() {
            let _ = world.insert_one(*entity, CutsceneState::default());
        }
        if let Ok(mut state) = world.get::<&mut CutsceneState>(*entity) {
            state.autoplayed = true;
        }
    }
    let first = fresh
        .iter()
        .find(|(_, p)| p.play_on_start && !p.file.trim().is_empty());
    if let Some((_, player)) = first {
        if let Err(e) = play_cutscene(world, &player.file, player.options()) {
            tracing::warn!("{e}");
        }
    }
}

fn push_cue(world: &SceneWorld, entity: Entity, cue: CutsceneCue) {
    if let Ok(mut state) = world.get::<&mut CutsceneState>(entity) {
        state.pending.push(cue);
    }
}

fn tell(world: &SceneWorld, entity: Entity, path: &str, kind: CutsceneNewsKind) {
    if let Ok(mut state) = world.get::<&mut CutsceneState>(entity) {
        state.tell(path, kind);
    }
}

/// Advances `run` to `time + dt`; returns whether it reached its end.
fn tick(world: &mut SceneWorld, owner: Entity, run: &mut Run, dt: f32) -> bool {
    let to = (run.time + dt).min(run.length);
    let cutscene = Arc::clone(&run.cutscene);
    for (i, track) in cutscene.tracks.iter().enumerate() {
        fire(world, owner, run, i, track, to);
    }
    run.time = to;
    // Sounds whose time is up.
    let mut stops = Vec::new();
    run.sounds.retain(|s| {
        let due = s.stop_at.is_some_and(|t| t <= to);
        if due {
            stops.push(CutsceneCue::StopSound {
                key: s.key,
                fade_out: s.fade_out,
            });
        }
        !due
    });
    for cue in stops {
        push_cue(world, owner, cue);
    }
    write_keyframes(world, owner, run, to, false);
    run.camera = camera_at(world, &cutscene, to);
    to >= run.length
}

/// Makes `track`'s discrete items up to `to` happen.
fn fire(
    world: &mut SceneWorld,
    owner: Entity,
    run: &mut Run,
    i: usize,
    track: &CutsceneTrack,
    to: f32,
) {
    let start = run.cursors[i];
    let path = run.path.clone();
    match track {
        CutsceneTrack::Animation { entity, clips } => {
            let target = named(world, entity);
            let mut n = start;
            while n < clips.len() && clips[n].time <= to {
                if let Some(target) = target {
                    let item = &clips[n];
                    let command = if item.clip.is_empty() {
                        AnimationCommand::PlayState {
                            layer: item.layer.clone(),
                            state: item.state.clone(),
                            fade: item.fade,
                        }
                    } else {
                        AnimationCommand::Play {
                            clip: item.clip.clone(),
                            options: PlayOptions {
                                looping: item.looping,
                                speed: Some(item.speed),
                                fade: item.fade,
                                restart: true,
                            },
                        }
                    };
                    command_animation(world, target, &command);
                }
                n += 1;
            }
            run.cursors[i] = n;
        }
        CutsceneTrack::Audio { sounds } => {
            let mut n = start;
            while n < sounds.len() && sounds[n].time <= to {
                start_sound(world, owner, run, &sounds[n]);
                n += 1;
            }
            run.cursors[i] = n;
        }
        CutsceneTrack::Video { entity, cues } => {
            let target = named(world, entity);
            let mut n = start;
            while n < cues.len() && cues[n].time <= to {
                if let Some(target) = target {
                    push_cue(
                        world,
                        owner,
                        CutsceneCue::Video {
                            entity: target,
                            op: cues[n].op,
                        },
                    );
                }
                run.video_ops[i] = Some(cues[n].op);
                n += 1;
            }
            run.cursors[i] = n;
        }
        CutsceneTrack::Visibility { entity, keys } => {
            let mut n = start;
            while n < keys.len() && keys[n].time <= to {
                n += 1;
            }
            if n > start {
                if let Some(target) = named(world, entity) {
                    set_visible(world, target, keys[n - 1].visible);
                }
            }
            run.cursors[i] = n;
        }
        CutsceneTrack::Events { events } => {
            let mut n = start;
            while n < events.len() && events[n].time <= to {
                tell(
                    world,
                    owner,
                    &path,
                    CutsceneNewsKind::Event(events[n].name.clone()),
                );
                n += 1;
            }
            run.cursors[i] = n;
        }
        CutsceneTrack::Weather { cues } => run.cursors[i] = fire_weather(world, cues, start, to),
        // Inner cutscenes arrive expanded; bars are drawn from the overlay.
        CutsceneTrack::Camera { .. }
        | CutsceneTrack::Keyframes { .. }
        | CutsceneTrack::Subtitles { .. }
        | CutsceneTrack::Fade { .. }
        | CutsceneTrack::Letterbox { .. }
        | CutsceneTrack::Cutscene { .. } => {}
    }
}

/// Starts the weather cues from `start` up to `to`; returns the next one.
fn fire_weather(
    world: &mut SceneWorld,
    cues: &[automata_assets::cutscene::WeatherCue],
    start: usize,
    to: f32,
) -> usize {
    let mut n = start;
    while n < cues.len() && cues[n].time <= to {
        if let Some(target) = automata_renderer::Weather::preset(&cues[n].preset) {
            crate::weather::set_weather(world, target, cues[n].fade.max(0.0));
        }
        n += 1;
    }
    n
}

fn start_sound(
    world: &SceneWorld,
    owner: Entity,
    run: &mut Run,
    item: &automata_assets::cutscene::SoundItem,
) {
    let key = SOUND_KEY.fetch_add(1, Ordering::Relaxed);
    push_cue(
        world,
        owner,
        CutsceneCue::PlaySound {
            key,
            path: item.sound.clone(),
            volume: item.volume,
            pitch: item.pitch,
            fade_in: item.fade_in,
            looping: item.looping,
        },
    );
    run.sounds.push(LiveSound {
        key,
        stop_at: (item.duration > 0.0).then_some(item.time + item.duration),
        fade_out: item.fade_out,
        keep: item.keep,
    });
}

/// Writes every Keyframes track's values at cutscene time `to` (tracks
/// not started yet are left alone, unless `all`).
fn write_keyframes(world: &mut SceneWorld, owner: Entity, run: &Run, to: f32, all: bool) {
    let mut writes = Vec::new();
    for (i, track) in run.cutscene.tracks.iter().enumerate() {
        let CutsceneTrack::Keyframes {
            entity,
            start,
            clip,
        } = track
        else {
            continue;
        };
        let Some(bindings) = run.bindings[i].clone() else {
            continue;
        };
        if to < *start && !all {
            continue;
        }
        let duration = clip.duration();
        let mut local = (to - start).max(0.0);
        if clip.looping && duration > 0.0 && local > duration {
            local %= duration;
        } else {
            local = local.min(duration);
        }
        let values: Vec<(usize, [f32; 4], f32)> = bindings
            .iter()
            .enumerate()
            .filter_map(|(b, binding)| {
                let value = clip.tracks.get(binding.node)?.sample(local)?;
                Some((b, value, 1.0))
            })
            .collect();
        let target = named(world, entity).unwrap_or(owner);
        writes.push((target, bindings, values));
    }
    if !writes.is_empty() {
        crate::key_anim::apply_key_writes(world, writes);
    }
}

/// Where a shot looks from and at, and its field of view.
fn shot_view(world: &SceneWorld, shot: &Shot) -> Option<(Vec3, Vec3, f32)> {
    if shot.through.is_empty() {
        return Some((Vec3::from(shot.eye), Vec3::from(shot.target), shot.fov));
    }
    let entity = named(world, &shot.through)?;
    if let Ok(cam) = world.get::<&Camera3D>(entity) {
        return Some((cam.position, cam.target, cam.fov_y_degrees));
    }
    let m = world.get::<&GlobalTransform>(entity).ok()?.matrix();
    let eye = m.transform_point3(Vec3::ZERO);
    let forward = m.transform_vector3(Vec3::NEG_Z).normalize_or(Vec3::NEG_Z);
    Some((eye, eye + forward * 10.0, shot.fov))
}

/// The camera at `time`, `None` before the first shot.
fn camera_at(world: &SceneWorld, cutscene: &Cutscene, time: f32) -> Option<Camera3D> {
    let sample = cutscene.camera_at(time)?;
    let to = shot_view(world, sample.to);
    let view = match (sample.from.and_then(|s| shot_view(world, s)), to) {
        (Some(a), Some(b)) => {
            let w = sample.weight;
            (a.0.lerp(b.0, w), a.1.lerp(b.1, w), a.2 + (b.2 - a.2) * w)
        }
        (a, b) => b.or(a)?,
    };
    // Keep the scene camera's clip planes (the first camera that isn't
    // ours).
    let base = world
        .query::<&Camera3D>()
        .iter()
        .next()
        .copied()
        .unwrap_or_else(|| Camera3D::new(Vec3::ZERO, Vec3::NEG_Z));
    let mut cam = Camera3D {
        position: view.0,
        target: view.1,
        fov_y_degrees: view.2.clamp(1.0, 179.0),
        ortho: 0.0,
        ..base
    };
    if (cam.target - cam.position).length_squared() < 1e-8 {
        cam.target = cam.position + Vec3::NEG_Z;
    }
    let dir = (cam.target - cam.position).normalize();
    if dir.cross(cam.up).length_squared() < 1e-6 {
        cam.up = Vec3::Z;
    }
    Some(cam)
}

/// Ends `run`: sounds not kept stop, and the news is told. The run is
/// already off its state, so its camera lets go.
fn finish(world: &SceneWorld, owner: Entity, run: &Run, news: &[CutsceneNewsKind]) {
    for s in &run.sounds {
        if !s.keep {
            push_cue(
                world,
                owner,
                CutsceneCue::StopSound {
                    key: s.key,
                    fade_out: s.fade_out,
                },
            );
        }
    }
    for kind in news {
        tell(world, owner, &run.path, kind.clone());
    }
}

/// Jumps `run` to its end state and ends it as skipped.
fn skip_run(world: &mut SceneWorld, owner: Entity, run: &mut Run) {
    let end = run.length;
    let cutscene = Arc::clone(&run.cutscene);
    for (i, track) in cutscene.tracks.iter().enumerate() {
        match track {
            CutsceneTrack::Animation { entity, clips } => {
                let Some(target) = named(world, entity) else {
                    continue;
                };
                let Some(item) = clips.iter().rev().find(|c| c.time <= end) else {
                    continue;
                };
                if item.clip.is_empty() {
                    command_animation(
                        world,
                        target,
                        &AnimationCommand::PlayState {
                            layer: item.layer.clone(),
                            state: item.state.clone(),
                            fade: 0.0,
                        },
                    );
                } else {
                    let play = AnimationCommand::Play {
                        clip: item.clip.clone(),
                        options: PlayOptions {
                            looping: item.looping,
                            speed: Some(item.speed),
                            fade: 0.0,
                            restart: true,
                        },
                    };
                    if command_animation(world, target, &play) {
                        let at = (end - item.time) * item.speed;
                        command_animation(world, target, &AnimationCommand::Seek(at.max(0.0)));
                    }
                }
            }
            CutsceneTrack::Visibility { entity, keys } => {
                if let (Some(target), Some(key)) = (
                    named(world, entity),
                    keys.iter().rev().find(|k| k.time <= end),
                ) {
                    set_visible(world, target, key.visible);
                }
            }
            CutsceneTrack::Video { entity, cues } => {
                let Some(target) = named(world, entity) else {
                    continue;
                };
                let Some(last) = cues.iter().rev().find(|c| c.time <= end).map(|c| c.op) else {
                    continue;
                };
                let had = run.video_ops[i];
                let wanted = match last {
                    // It plays on into the game: start it if it isn't on.
                    VideoOp::Play | VideoOp::Resume => {
                        matches!(had, None | Some(VideoOp::Stop)).then_some(VideoOp::Play)
                    }
                    op => (had != Some(op)).then_some(op),
                };
                if let Some(op) = wanted {
                    push_cue(world, owner, CutsceneCue::Video { entity: target, op });
                }
            }
            CutsceneTrack::Audio { sounds } => {
                let from = run.cursors[i];
                for item in sounds.iter().skip(from).filter(|s| s.keep && s.time <= end) {
                    start_sound(world, owner, run, item);
                }
                run.cursors[i] = sounds.len();
            }
            // The weather lands on the last cue's preset at once.
            CutsceneTrack::Weather { cues } => {
                let last = cues
                    .iter()
                    .rev()
                    .filter(|c| c.time <= end)
                    .find_map(|c| automata_renderer::Weather::preset(&c.preset));
                if let Some(target) = last {
                    crate::weather::set_weather(world, target, 0.0);
                }
                run.cursors[i] = cues.len();
            }
            _ => {}
        }
    }
    write_keyframes(world, owner, run, end, true);
    run.time = end;
    finish(
        world,
        owner,
        run,
        &[CutsceneNewsKind::Skipped, CutsceneNewsKind::Finished],
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transform::Transform;
    use automata_assets::cutscene::{EventItem, LetterboxKey, SoundItem, VideoCue, VisKey};
    use automata_assets::key_clip::{Ease, KeyValue};
    use automata_assets::KeyClip;

    /// A fresh folder for one test's files.
    fn temp(test: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("automata-cutscene-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(dir: &std::path::Path, name: &str, c: &Cutscene) -> String {
        let path = dir.join(name);
        c.save(&path).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn sample() -> Cutscene {
        let mut clip = KeyClip::new();
        clip.looping = false;
        clip.key(
            "",
            "transform.position",
            0.0,
            KeyValue::Vec3([0.0, 0.0, 0.0]),
            Ease::Linear,
        );
        clip.key(
            "",
            "transform.position",
            2.0,
            KeyValue::Vec3([0.0, 4.0, 0.0]),
            Ease::Linear,
        );
        let mut music = SoundItem::new(0.0, "music.ogg");
        music.keep = true;
        let mut late = SoundItem::new(3.5, "late_theme.ogg");
        late.keep = true;
        Cutscene {
            length: 4.0,
            tracks: vec![
                CutsceneTrack::Camera {
                    shots: vec![
                        Shot::new(0.0, [0.0, 2.0, 10.0], [0.0, 0.0, 0.0]),
                        Shot {
                            blend: 2.0,
                            ..Shot::new(2.0, [10.0, 2.0, 0.0], [0.0, 0.0, 0.0])
                        },
                    ],
                },
                CutsceneTrack::Keyframes {
                    entity: "Door".into(),
                    start: 1.0,
                    clip,
                },
                CutsceneTrack::Audio {
                    sounds: vec![music, SoundItem::new(0.5, "boom.ogg"), late],
                },
                CutsceneTrack::Video {
                    entity: "Screen".into(),
                    cues: vec![VideoCue {
                        time: 1.0,
                        op: VideoOp::Play,
                    }],
                },
                CutsceneTrack::Visibility {
                    entity: "Ghost".into(),
                    keys: vec![
                        VisKey {
                            time: 0.0,
                            visible: false,
                        },
                        VisKey {
                            time: 3.0,
                            visible: true,
                        },
                    ],
                },
                CutsceneTrack::Events {
                    events: vec![
                        EventItem {
                            time: 1.5,
                            name: "boom".into(),
                        },
                        EventItem {
                            time: 3.5,
                            name: "late".into(),
                        },
                    ],
                },
            ],
        }
    }

    fn world() -> (SceneWorld, Entity, Entity, Entity) {
        let mut world = SceneWorld::new();
        let door = world.spawn((Name::new("Door"), Transform::default()));
        let screen = world.spawn((Name::new("Screen"),));
        let ghost = world.spawn((Name::new("Ghost"),));
        let child = world.spawn((Name::new("GhostHat"), Parent(ghost)));
        let _ = child;
        (world, door, screen, ghost)
    }

    fn kinds(world: &SceneWorld) -> Vec<String> {
        cutscene_news(world)
            .iter()
            .map(|n| n.kind.channel().to_string())
            .collect()
    }

    #[test]
    fn a_cutscene_plays_its_tracks_and_finishes() {
        let dir = temp("plays");
        let path = write(&dir, "intro.cutscene.ron", &sample());
        let (mut world, door, screen, ghost) = world();
        let player = play_cutscene(&mut world, &path, CutsceneOptions::default()).unwrap();
        assert_eq!(world.get::<&Name>(player).unwrap().0, "Cutscene");
        assert!(cutscene_holds_input(&world));
        // First frame: the music starts, the ghost hides (with its hat),
        // and the camera takes the first shot.
        let f = run_cutscenes(&mut world, 0.25, false);
        assert!(
            matches!(&f.cues[..], [CutsceneCue::PlaySound { path, .. }] if path == "music.ogg")
        );
        assert!(world.get::<&Hidden>(ghost).is_ok());
        assert_eq!(hidden_entities(&world).len(), 2);
        let cam = cutscene_camera(&world).unwrap();
        assert_eq!(cam.position, Vec3::new(0.0, 2.0, 10.0));
        // To 2s: boom plays (and is stopped at the end), the video starts,
        // the door is halfway up, the event fires.
        let f = run_cutscenes(&mut world, 1.75, false);
        assert!(f
            .cues
            .iter()
            .any(|c| matches!(c, CutsceneCue::PlaySound { path, .. } if path == "boom.ogg")));
        assert!(f.cues.contains(&CutsceneCue::Video {
            entity: screen,
            op: VideoOp::Play
        }));
        let y = world.get::<&Transform>(door).unwrap().position.y;
        assert!((y - 2.0).abs() < 1e-4, "{y}");
        assert_eq!(kinds(&world), ["started", "boom"]);
        // 3s: halfway through the blend to the second shot.
        run_cutscenes(&mut world, 1.0, false);
        let cam = cutscene_camera(&world).unwrap();
        assert!(
            (cam.position - Vec3::new(5.0, 2.0, 5.0)).length() < 1e-4,
            "{cam:?}"
        );
        assert!(world.get::<&Hidden>(ghost).is_err());
        assert!((cutscene_status(&world).unwrap().time - 3.0).abs() < 1e-5);
        // The end: non-kept sounds stop, the camera lets go.
        let f = run_cutscenes(&mut world, 5.0, false);
        let stops = f
            .cues
            .iter()
            .filter(|c| matches!(c, CutsceneCue::StopSound { .. }))
            .count();
        assert_eq!(stops, 1, "only boom stops: {:?}", f.cues);
        assert!(cutscene_status(&world).is_none());
        assert!(cutscene_camera(&world).is_none());
        assert_eq!(kinds(&world), ["started", "boom", "late", "finished"]);
    }

    #[test]
    fn skipping_lands_on_the_end_state() {
        let dir = temp("skip");
        let path = write(&dir, "intro.cutscene.ron", &sample());
        let (mut world, door, screen, ghost) = world();
        play_cutscene(&mut world, &path, CutsceneOptions::default()).unwrap();
        run_cutscenes(&mut world, 0.1, false);
        assert!(world.get::<&Hidden>(ghost).is_ok());
        // A skip key: the door is all the way up, the ghost shows, the
        // video starts, the kept late theme starts and boom never plays.
        let f = run_cutscenes(&mut world, 0.1, true);
        assert!((world.get::<&Transform>(door).unwrap().position.y - 4.0).abs() < 1e-4);
        assert!(world.get::<&Hidden>(ghost).is_err());
        assert!(f.cues.contains(&CutsceneCue::Video {
            entity: screen,
            op: VideoOp::Play
        }));
        let played: Vec<&str> = f
            .cues
            .iter()
            .filter_map(|c| match c {
                CutsceneCue::PlaySound { path, .. } => Some(path.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(played, ["late_theme.ogg"]);
        assert!(cutscene_status(&world).is_none());
        assert_eq!(kinds(&world), ["started", "skipped", "finished"]);
    }

    fn stormy() -> Cutscene {
        use automata_assets::cutscene::WeatherCue;
        let cue = |time: f32, preset: &str, fade: f32| WeatherCue {
            time,
            preset: preset.into(),
            fade,
        };
        Cutscene {
            length: 0.0,
            tracks: vec![CutsceneTrack::Weather {
                cues: vec![cue(0.5, "storm", 4.0), cue(6.0, "rain", 2.0)],
            }],
        }
    }

    #[test]
    fn weather_cues_turn_the_weather_as_the_cutscene_plays() {
        let dir = temp("weather");
        let path = write(&dir, "squall.cutscene.ron", &stormy());
        let (mut world, ..) = world();
        play_cutscene(&mut world, &path, CutsceneOptions::default()).unwrap();
        run_cutscenes(&mut world, 0.25, false);
        assert!(
            crate::weather_status(&world).is_none(),
            "nothing before the first cue"
        );
        run_cutscenes(&mut world, 0.5, false);
        let s = crate::weather_status(&world).expect("the storm cue made an Environment");
        assert_eq!(s.preset(), Some("storm"));
        assert!((s.fade_left - 4.0).abs() < 1e-4, "{}", s.fade_left);
        for _ in 0..30 {
            run_cutscenes(&mut world, 0.2, false);
            crate::step_weather(&mut world, 0.2);
        }
        let s = crate::weather_status(&world).unwrap();
        assert_eq!(s.preset(), Some("rain"));
    }

    /// A short cutscene that hides the Ghost, says "creak" and brings the
    /// bars in, to play inside another.
    fn door() -> Cutscene {
        Cutscene {
            length: 2.0,
            tracks: vec![
                CutsceneTrack::Events {
                    events: vec![EventItem {
                        time: 0.5,
                        name: "creak".into(),
                    }],
                },
                CutsceneTrack::Visibility {
                    entity: "Ghost".into(),
                    keys: vec![VisKey {
                        time: 1.5,
                        visible: false,
                    }],
                },
                CutsceneTrack::Letterbox {
                    keys: vec![
                        LetterboxKey {
                            time: 0.0,
                            amount: 0.0,
                            ease: Ease::Linear,
                        },
                        LetterboxKey {
                            time: 1.0,
                            amount: 1.0,
                            ease: Ease::Linear,
                        },
                    ],
                },
            ],
        }
    }

    fn outer(inner: &str) -> Cutscene {
        Cutscene {
            length: 0.0,
            tracks: vec![
                CutsceneTrack::Events {
                    events: vec![EventItem {
                        time: 0.5,
                        name: "knock".into(),
                    }],
                },
                CutsceneTrack::Cutscene {
                    start: 1.0,
                    file: inner.into(),
                    length: 0.0,
                },
            ],
        }
    }

    #[test]
    fn an_inner_cutscene_plays_on_the_outer_ones_clock() {
        let dir = temp("nested");
        let inner = write(&dir, "door.cutscene.ron", &door());
        let path = write(&dir, "intro.cutscene.ron", &outer(&inner));
        let (mut world, _, _, ghost) = world();
        play_cutscene(&mut world, &path, CutsceneOptions::default()).unwrap();
        // It lasts through the inner one: 1 s, then its 2 s.
        assert!((cutscene_status(&world).unwrap().length - 3.0).abs() < 1e-5);
        run_cutscenes(&mut world, 1.0, false);
        assert_eq!(kinds(&world), vec!["started", "knock"]);
        assert_eq!(cutscene_overlay(&world).letterbox, 0.0);
        run_cutscenes(&mut world, 0.5, false);
        assert_eq!(kinds(&world), vec!["started", "knock", "creak"]);
        assert!((cutscene_overlay(&world).letterbox - 0.5).abs() < 1e-5);
        assert!(world.get::<&Hidden>(ghost).is_err());
        run_cutscenes(&mut world, 1.0, false);
        assert!(world.get::<&Hidden>(ghost).is_ok(), "the inner key hid it");
        run_cutscenes(&mut world, 1.0, false);
        assert!(cutscene_status(&world).is_none());
        assert_eq!(kinds(&world).last().map(String::as_str), Some("finished"));
        assert_eq!(cutscene_overlay(&world).letterbox, 0.0, "bars go with it");
    }

    #[test]
    fn skipping_lands_an_inner_cutscenes_end_state_too() {
        let dir = temp("nested-skip");
        let inner = write(&dir, "door.cutscene.ron", &door());
        let path = write(&dir, "intro.cutscene.ron", &outer(&inner));
        let (mut world, _, _, ghost) = world();
        play_cutscene(&mut world, &path, CutsceneOptions::default()).unwrap();
        run_cutscenes(&mut world, 0.25, false);
        run_cutscenes(&mut world, 0.1, true);
        assert!(world.get::<&Hidden>(ghost).is_ok());
        // The inner event that hadn't happened yet doesn't fire.
        assert_eq!(kinds(&world), ["started", "skipped", "finished"]);
    }

    #[test]
    fn a_cutscene_inside_itself_still_plays_once() {
        let dir = temp("nested-loop");
        let path = dir.join("loop.cutscene.ron").to_string_lossy().into_owned();
        let mut c = outer(&path);
        c.length = 0.0;
        write(&dir, "loop.cutscene.ron", &c);
        let (mut world, ..) = world();
        play_cutscene(&mut world, &path, CutsceneOptions::default()).unwrap();
        // It names itself at 1 s: that part is left out.
        let status = cutscene_status(&world).unwrap();
        assert!((status.length - 1.0).abs() < 1e-5, "{}", status.length);
        run_cutscenes(&mut world, 2.0, false);
        assert_eq!(kinds(&world), vec!["started", "knock", "finished"]);
    }

    #[test]
    fn skipping_lands_the_weather_on_the_last_cue() {
        let dir = temp("weather-skip");
        let path = write(&dir, "squall.cutscene.ron", &stormy());
        let (mut world, ..) = world();
        play_cutscene(&mut world, &path, CutsceneOptions::default()).unwrap();
        run_cutscenes(&mut world, 1.0, false);
        run_cutscenes(&mut world, 0.1, true);
        let s = crate::weather_status(&world).unwrap();
        assert_eq!(s.preset(), Some("rain"));
        assert_eq!(s.fade_left, 0.0);
    }

    #[test]
    fn unskippable_cutscenes_ignore_the_skip_key_and_play_on_start_works() {
        let dir = temp("start");
        let path = write(&dir, "intro.cutscene.ron", &sample());
        let (mut world, ..) = world();
        world.spawn((
            Name::new("Intro"),
            CutscenePlayer {
                file: path.clone(),
                play_on_start: true,
                skippable: false,
                hold_input: false,
            },
        ));
        run_cutscenes(&mut world, 0.1, true);
        let status = cutscene_status(&world).unwrap();
        assert!(!status.skippable && !status.hold_input);
        assert!(!cutscene_holds_input(&world));
        // A script can still skip it, and stopping one ends it without
        // its end state.
        assert!(skip_cutscene(&mut world));
        assert!(cutscene_status(&world).is_none());
        play_cutscene(&mut world, &path, CutsceneOptions::default()).unwrap();
        assert!(stop_cutscene(&mut world));
        assert!(kinds(&world).ends_with(&["started".into(), "stopped".into()]));
        // The Play On Start player was reused, not a new entity made.
        assert_eq!(world.query::<&CutscenePlayer>().iter().count(), 1);
        assert!(
            play_cutscene(&mut world, "nope.cutscene.ron", CutsceneOptions::default())
                .unwrap_err()
                .contains("not found")
        );
    }

    #[test]
    fn shots_can_look_through_a_camera_or_a_marker() {
        let dir = temp("look");
        let c = Cutscene {
            length: 2.0,
            tracks: vec![CutsceneTrack::Camera {
                shots: vec![
                    Shot {
                        through: "Cam".into(),
                        ..Shot::new(0.0, [0.0; 3], [0.0; 3])
                    },
                    Shot {
                        through: "Marker".into(),
                        ..Shot::new(1.0, [0.0; 3], [0.0; 3])
                    },
                ],
            }],
        };
        let path = write(&dir, "look.cutscene.ron", &c);
        let mut world = SceneWorld::new();
        let mut cam = Camera3D::new(Vec3::new(1.0, 2.0, 3.0), Vec3::ZERO);
        cam.fov_y_degrees = 35.0;
        world.spawn((Name::new("Cam"), cam));
        world.spawn((
            Name::new("Marker"),
            GlobalTransform(glam::Mat4::from_translation(Vec3::new(0.0, 5.0, 0.0))),
        ));
        play_cutscene(&mut world, &path, CutsceneOptions::default()).unwrap();
        run_cutscenes(&mut world, 0.5, false);
        let seen = cutscene_camera(&world).unwrap();
        assert_eq!(seen.position, Vec3::new(1.0, 2.0, 3.0));
        assert!((seen.fov_y_degrees - 35.0).abs() < 1e-5);
        run_cutscenes(&mut world, 1.0, false);
        let seen = cutscene_camera(&world).unwrap();
        assert_eq!(seen.position, Vec3::new(0.0, 5.0, 0.0));
        assert!((seen.target - Vec3::new(0.0, 5.0, -10.0)).length() < 1e-4);
    }
}
