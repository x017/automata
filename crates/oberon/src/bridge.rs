//! The Python script bridge: Play mode runs behaviour scripts out of process.
//!
//! Oberon never embeds a Python interpreter. When a scene with scripts
//! enters Play mode, it starts the project's `python3` on a small runner
//! (`bridge.py`, compiled into the editor and written to
//! `<project>/.oberon/bridge.py` next to `_automata_script_api.py`, the
//! script API shared with `automata.run_scene`) and exchanges one JSON
//! object per line:
//!
//! * Oberon → runner: `frame` (time, held keys, every entity's transform,
//!   character velocity, grounded flag, attributes and script path), and
//!   `stop`.
//! * runner → Oberon: `ready`, `log` (`print` output), `error` (with the
//!   script file and line, so the Console can jump there), `reloaded` (hot
//!   reload after a save) and `frame` (the writes scripts made).
//!
//! * runner → Oberon, mid-frame: `query` (a script's shape cast, overlap
//!   or point test). The thread reading the runner's output answers it at
//!   once (`answer` on stdin) from the colliders the frame was sent with
//!   ([`PlayQueries`]), so scripts get the same answers as in the game.
//!
//! Physics snapshots (`ctx.physics.snapshot()` / `restore`) ride the frame
//! reply (`snap`: tokens to take, one to restore, tokens to drop). Play
//! keeps the saved worlds under the runner's tokens and tells the next
//! frame which step each was taken at (`snaps`); every frame carries the
//! physics step and fingerprint (`phys`).
//!
//! Frames are pipelined, never awaited: Oberon sends the next frame only
//! after the previous reply arrived and applies replies as they come, so a
//! slow script lowers the script tick rate instead of freezing the editor.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use automata_core::scene_file::TransformData;
use automata_core::AttributeValue;

use crate::json::Json;

/// The runner script (pure standard-library Python).
pub const RUNNER: &str = include_str!("bridge.py");

/// The behaviour-script API (`entity`, `ctx`, loading, errors), the same
/// module the engine's `run_scene` uses. The runner imports it from its own
/// folder, so Play needs no installed packages.
pub const SCRIPT_API: &str = include_str!("../../automata-python/python/automata/script_api.py");

/// The file name [`SCRIPT_API`] is written under, next to the runner.
pub const SCRIPT_API_FILE: &str = "_automata_script_api.py";

/// `ctx.steam` (`automata/steam.py`). In Play there's no Steam: it works
/// offline, logging unlocked achievements to the Console.
pub const STEAM_API: &str = include_str!("../../automata-python/python/automata/steam.py");

/// The file name [`STEAM_API`] is written under, next to the runner.
pub const STEAM_API_FILE: &str = "_automata_steam.py";

/// The environment variable that hands Play the project's touch controls
/// (`build.ron`'s `touch_controls` as JSON; empty for none).
pub const TOUCH_CONTROLS_ENV: &str = "OBERON_TOUCH_CONTROLS";

/// The default interpreter when the preferences don't name one.
#[must_use]
pub fn default_python() -> &'static str {
    if cfg!(windows) {
        "python"
    } else {
        "python3"
    }
}

/// One entity's state, sent to scripts every frame.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EntityState {
    /// Document entity id (stable for the session).
    pub id: u64,
    /// Entity name.
    pub name: String,
    /// Absolute path of the attached script, if any.
    pub script: Option<PathBuf>,
    /// Local position.
    pub position: [f32; 3],
    /// Euler rotation (XYZ, radians).
    pub rotation: [f32; 3],
    /// Scale.
    pub scale: [f32; 3],
    /// Character velocity, for character-controlled entities.
    pub velocity: Option<[f32; 3]>,
    /// A moving physics body's velocity (`ctx.physics.velocity`), for
    /// entities with a dynamic or kinematic Rigid Body.
    pub body_velocity: Option<[f32; 3]>,
    /// Whether a character stands on something.
    pub grounded: bool,
    /// Custom attributes.
    pub attributes: BTreeMap<String, AttributeValue>,
    /// The entity's camera as `[eye xyz, target xyz, fov°]`, if it has one.
    pub camera: Option<[f32; 7]>,
    /// Whether the entity has an Audio Source.
    pub has_audio: bool,
    /// An animated model's playback, if the entity shows one.
    pub anim: Option<automata_scene::AnimationState>,
    /// The entity's joint and how it's holding, if it has one.
    pub joint: Option<(automata_physics::Joint, automata_physics::JointState)>,
    /// The entity's Force Zone, if it has one.
    pub zone: Option<automata_physics::ForceZone>,
    /// The entity's Character Motor (settings and how it's moving), if it
    /// has one.
    pub motor: Option<automata_physics::CharacterMotor>,
    /// The entity's hit volume and its latest hits, if it has one.
    pub hit_volume: Option<HitVolumeView>,
    /// The entity's vehicle (settings and inputs) and what it did in the
    /// last physics step, if it's one.
    pub vehicle: Option<(automata_physics::Vehicle, automata_physics::VehicleState)>,
    /// A character's push from Force Zones (m/s²; zero outside them).
    pub push: [f32; 3],
    /// A jump pad's launch velocity for a character this frame.
    pub launch: Option<[f32; 3]>,
    /// What a character stands on (its entity id).
    pub ground: Option<u64>,
    /// What the entity follows, `(entity name, bone)`, if it's attached.
    pub attached: Option<(String, String)>,
    /// The entity's Nav Agent and how it's getting on, if it has one.
    pub nav: Option<automata_nav::NavAgent>,
    /// The entity's ragdoll and whether it's limp, if it has one.
    pub rag: Option<automata_scene::RagdollStatus>,
    /// The entity's sprite (clip playing, frame, flips), if it has one.
    pub spr: Option<automata_scene::Sprite2D>,
    /// The entity's Video Player and where its video is, if it has one.
    pub vid: Option<VideoView>,
    /// Its place in a network game (`entity.net`), when it's copied.
    pub net: Option<automata_core::NetIdentity>,
    /// Kept out of the picture (`entity.visible` is False).
    pub hidden: bool,
    /// Its collider is switched off (`entity.solid` is False).
    pub unsolid: bool,
    /// Its own pace (`entity.time_scale`), or `None` on the world's clock.
    pub time_scale: Option<f32>,
}

/// An entity's hit volume as scripts see it (`entity.hit_volume`).
#[derive(Debug, Clone, PartialEq)]
pub struct HitVolumeView {
    /// The settings (and whether it's on).
    pub volume: automata_physics::HitVolume,
    /// Activations so far.
    pub activations: u32,
    /// The entity it belongs to (what it's attached to or parented
    /// under, at the top), when that isn't itself.
    pub owner: Option<u64>,
    /// The latest hits, oldest first.
    pub hits: Vec<HitView>,
}

/// One hit, with the touched entity as a document id.
#[derive(Debug, Clone, PartialEq)]
pub struct HitView {
    /// Counts up from 1 per volume.
    pub seq: u64,
    /// What it touched (`None`: something scripts can't see).
    pub other: Option<u64>,
    /// Where, in the world.
    pub point: [f32; 3],
    /// Which way the volume was moving.
    pub direction: [f32; 3],
    /// The volume's name.
    pub volume: String,
}

/// An entity's Video Player as scripts see it (`entity.video`).
#[derive(Debug, Clone, PartialEq)]
pub struct VideoView {
    /// The video file.
    pub clip: String,
    /// Full screen or on the mesh.
    pub target: automata_core::VideoTarget,
    /// Where it is, once it has been played.
    pub state: Option<automata_core::VideoState>,
}

/// What a script asked of an entity's Video Player.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VideoWrite {
    /// Start (or restart) it.
    Play,
    /// Hold it.
    Pause,
    /// Carry on after a pause.
    Resume,
    /// Stop it and take it away.
    Stop,
    /// End it as skipped.
    Skip,
    /// Jump to a time (seconds).
    Seek(f64),
}

/// A collider as the runner sees it (for `ctx.physics.raycast`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColliderShape {
    /// A box: entity id, centre, rotation `[x, y, z, w]`, half extents.
    Cuboid {
        /// Document entity id.
        id: u64,
        /// World centre.
        center: [f32; 3],
        /// World rotation quaternion.
        rotation: [f32; 4],
        /// Half extents.
        half: [f32; 3],
    },
    /// A sphere.
    Ball {
        /// Document entity id.
        id: u64,
        /// World centre.
        center: [f32; 3],
        /// Radius.
        radius: f32,
    },
    /// A capsule along its local Y axis.
    Capsule {
        /// Document entity id.
        id: u64,
        /// World centre.
        center: [f32; 3],
        /// World rotation quaternion.
        rotation: [f32; 4],
        /// Half the straight part's length.
        half_height: f32,
        /// Radius.
        radius: f32,
    },
    /// Triangles (a mesh collider or a convex hull), shared by key: the
    /// geometry itself travels once per session in [`FrameInput::meshes`].
    Mesh {
        /// Document entity id.
        id: u64,
        /// World position of the triangles' origin.
        center: [f32; 3],
        /// World rotation quaternion.
        rotation: [f32; 4],
        /// Key of the geometry in [`FrameInput::meshes`].
        mesh: u64,
    },
}

/// Collision triangles in a collider's local space.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshTris {
    /// Vertex positions.
    pub vertices: Vec<[f32; 3]>,
    /// Triangles as vertex indices.
    pub triangles: Vec<[u32; 3]>,
    /// A terrain's grid, `[columns, rows]`: the vertices are laid out row
    /// by row and `triangles` left empty, scripts walking the grid instead.
    pub grid: Option<[u32; 2]>,
}

/// How a network object goes back to where a player saw it: `(entity id,
/// translation, rotation)`.
pub type RewindMotion = (u64, [f32; 3], [f32; 4]);

/// Everything besides entities that a frame tells scripts.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrameInput {
    /// Mouse buttons held (`"left"`, `"right"`, `"middle"`).
    pub mouse_buttons: Vec<&'static str>,
    /// Mouse movement since the last frame (pixels, +y down).
    pub mouse_delta: [f32; 2],
    /// Whether the cursor is captured for mouse-look.
    pub mouse_locked: bool,
    /// The cursor in game-view pixels from its top-left (`None` outside
    /// the view or while captured).
    pub mouse_pos: Option<[f32; 2]>,
    /// The game view's size in pixels (for the HUD).
    pub screen: [u32; 2],
    /// Solid colliders, for raycasts.
    pub colliders: Vec<ColliderShape>,
    /// The collision layer bit of every collider in `colliders` that isn't
    /// on Default: `(entity id, bit)`.
    pub collider_layers: Vec<(u64, u32)>,
    /// The scene's collision layer names, Default first (empty when it has
    /// only Default), so `raycast(layers=...)` can name them.
    pub layer_names: Vec<String>,
    /// The triangles behind every [`ColliderShape::Mesh`] key in
    /// `colliders`. The bridge sends each key's geometry only once.
    pub meshes: Vec<(u64, Arc<MeshTris>)>,
    /// Entities whose Audio Source is playing.
    pub playing: Vec<u64>,
    /// Water surfaces at the last physics step, packed by
    /// [`automata_renderer::WaterSurface::pack`] (for `water_height`).
    pub water: Vec<Vec<f32>>,
    /// The graphics preset Play renders at (`"high"`), for
    /// `ctx.settings.graphics`; empty when unknown.
    pub graphics: &'static str,
    /// How much of the window Play renders at (`ctx.settings.render_scale`
    /// starts here); 0 when unknown, which reads as native.
    pub render_scale: f32,
    /// The game UI scale the editor previews (`ctx.settings.ui_scale`
    /// while set, without touching the player's saved setting); `None`
    /// leaves the game's own.
    pub ui_scale: Option<f32>,
    /// The scene's navigation mesh, for `ctx.nav`. The bridge sends it
    /// when it changes.
    pub nav: Option<Arc<automata_nav::NavMesh>>,
    /// The connected gamepads' names, for `ctx.input.controller` and
    /// `ctx.input.prompt`.
    pub pads: Vec<String>,
    /// What became of the last reply's spawns: the script side's stand-in
    /// id and the new entity's document id, or why it failed.
    pub spawned: Vec<(i64, Result<u64, String>)>,
    /// On a network game's server, per player whose screen lags: how each
    /// moved network object (and its children) goes back to where they
    /// saw it, `(entity id, translation, rotation)`, for
    /// `raycast(..., at=player)`.
    pub rewinds: Vec<(u64, Vec<RewindMotion>)>,
    /// The network session's news for `ctx.net` (state and events; see
    /// [`crate::net::PlayNet::news`]), once scripts have used it.
    pub net: Option<Json>,
    /// The colliders scripts' shape queries ask this frame.
    pub queries: Option<Arc<PlayQueries>>,
    /// The physics step number and both worlds' fingerprint
    /// (`ctx.physics.step`, `ctx.physics.hash()`); `None` outside Play.
    pub physics: Option<(u64, u64)>,
    /// The steps the last reply's snapshots were taken at: `(token, step)`.
    pub snapshots_taken: Vec<(i64, u64)>,
    /// Play's own values for this frame (its time step and the built-in
    /// controller's input), when it steps in time with the scripts: the
    /// reply sends back the ones to step with (a replay's while one plays).
    pub run: Option<RunTick>,
    /// A command for the runner's replays (`{"do": "play", "path": ...}`,
    /// `record`, `unrecord`, `save`, `stop`), from the Replay bar.
    pub replay: Option<Json>,
    /// The cutscene playing and its recent news, for `ctx.cutscene` (see
    /// [`cutscene_json`]); `None` without either.
    pub cutscene: Option<Json>,
    /// The scene's weather, for `ctx.weather` (see [`weather_json`]);
    /// `None` under clear skies.
    pub weather: Option<Json>,
    /// The world streaming, for `ctx.world` (see [`world_json`]); `None`
    /// with none.
    pub world: Option<Json>,
    /// Play's game clock before this frame's tick, for `ctx.time` (its
    /// scale and freeze left; the runner works out the frame's game
    /// seconds from the delta it settles on, a replay's when playing one);
    /// `None` outside Play.
    pub clock: Option<automata_scene::GameClock>,
    /// Projectiles for `ctx.projectiles` (see [`projectiles_json`]); `None`
    /// with none out and no hits.
    pub projectiles: Option<Json>,
    /// The physics worlds' gravity and body counts, for
    /// `ctx.physics.gravity()` and `body_count()`; `None` outside Play.
    pub bodies: Option<BodyWorld>,
}

/// What `ctx.physics` and `ctx.physics2d` read about the worlds as a
/// whole.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BodyWorld {
    /// The 3D world's gravity (m/s²).
    pub gravity: [f32; 3],
    /// Bodies in the 3D world.
    pub count: usize,
    /// Bodies in the 2D world.
    pub count_2d: usize,
}

/// A projectile hit as Play keeps it for scripts: its number (counting
/// up for the session), and its entities as document ids.
#[derive(Debug, Clone, PartialEq)]
pub struct ShotHitView {
    /// Counts up across the session (scripts hand out each once).
    pub n: u64,
    /// The shot.
    pub projectile: Option<u64>,
    /// Who fired it.
    pub owner: Option<u64>,
    /// What it struck.
    pub other: Option<u64>,
    /// The engine's hit.
    pub hit: automata_physics::ProjectileHit,
}

/// Projectiles as the script side's `Backend.projectile_state` gives them:
/// `{"hits": [[n, shot, owner, other, point, normal, direction, velocity,
/// name, seq, outcome]...], "counts": {prefab: shots out}}`, or `None`
/// with neither.
#[must_use]
pub fn projectiles_json(hits: &[ShotHitView], counts: &[(String, usize)]) -> Option<Json> {
    if hits.is_empty() && counts.is_empty() {
        return None;
    }
    #[allow(clippy::cast_possible_wrap)] // ids and counts are small
    let id = |v: Option<u64>| v.map_or(Json::Null, |v| Json::Int(v as i64));
    let hits = hits.iter().map(|h| {
        Json::Arr(vec![
            id(Some(h.n)),
            id(h.projectile),
            id(h.owner),
            id(h.other),
            Json::floats(&h.hit.point.to_array()),
            Json::floats(&h.hit.normal.to_array()),
            Json::floats(&h.hit.direction.to_array()),
            Json::floats(&h.hit.velocity.to_array()),
            Json::from(h.hit.name.as_str()),
            id(Some(h.hit.seq)),
            Json::from(h.hit.outcome),
        ])
    });
    #[allow(clippy::cast_possible_wrap)]
    let counts = counts
        .iter()
        .map(|(prefab, n)| (prefab.clone(), Json::Int(*n as i64)));
    Some(Json::obj([
        ("hits", Json::Arr(hits.collect())),
        ("counts", Json::obj(counts)),
    ]))
}

/// A script's `ctx.projectiles` request.
#[derive(Debug, Clone, PartialEq)]
pub enum ProjectileOp {
    /// `fire(...)`: entities as document ids.
    Fire {
        /// The prefab (relative to the scene's folder) and where.
        request: automata_physics::FireRequest,
        /// Who fired it.
        owner: Option<u64>,
        /// What a homing shot turns towards.
        target: Option<u64>,
    },
    /// `clear(prefab)`.
    Clear(Option<String>),
    /// `steer(shot, ...)`.
    Steer {
        /// The shot.
        shot: u64,
        /// A new velocity.
        velocity: Option<[f32; 3]>,
        /// A new target (`Some(None)`: stop homing).
        target: Option<Option<u64>>,
        /// End it.
        vanish: bool,
    },
}

impl ProjectileOp {
    /// `["fire", prefab, position, velocity, direction, owner, target,
    /// rotation]` (nulls for what wasn't given), `["clear", prefab or
    /// null]` or `["steer", id, velocity, target, vanish, stop_homing]`.
    fn parse(v: &Json) -> Option<Self> {
        let parts = v.as_arr()?;
        let vec = |i: usize| parts.get(i).and_then(Json::as_floats::<3>);
        #[allow(clippy::cast_sign_loss)]
        let id = |i: usize| {
            parts
                .get(i)
                .and_then(Json::as_i64)
                .filter(|v| *v > 0)
                .map(|v| v as u64)
        };
        let flag = |i: usize| parts.get(i).and_then(Json::as_bool).unwrap_or(false);
        match parts.first()?.as_str()? {
            "fire" => {
                let prefab = parts.get(1)?.as_str()?.trim().to_string();
                let rotation =
                    vec(7).map(|r| glam::Quat::from_euler(glam::EulerRot::XYZ, r[0], r[1], r[2]));
                Some(Self::Fire {
                    request: automata_physics::FireRequest {
                        prefab,
                        position: glam::Vec3::from_array(vec(2)?),
                        rotation,
                        velocity: vec(3).map(glam::Vec3::from_array),
                        direction: vec(4).map(glam::Vec3::from_array),
                        owner: None,
                        target: None,
                    },
                    owner: id(5),
                    target: id(6),
                })
            }
            "clear" => Some(Self::Clear(
                parts
                    .get(1)
                    .and_then(Json::as_str)
                    .map(|p| p.trim().to_string()),
            )),
            "steer" => Some(Self::Steer {
                shot: id(1)?,
                velocity: vec(2),
                target: if flag(5) { Some(None) } else { id(3).map(Some) },
                vanish: flag(4),
            }),
            _ => None,
        }
    }
}

/// A weather's fields as a JSON object: numbers, `haze_color` an array.
fn weather_fields_json(weather: &automata_renderer::Weather) -> Json {
    Json::obj(
        automata_scene::weather_fields(weather)
            .into_iter()
            .map(|(name, values)| match values.as_slice() {
                [v] => (name, Json::Float(f64::from(*v))),
                _ => (name, Json::floats(&values)),
            }),
    )
}

/// The scene's weather as the script side's `Backend.weather_state` gives
/// it: `{"cur": {fields..., "flash", "gust"}, "tgt": {fields...},
/// "preset": name or null, "fade": seconds left, "strikes": n}`, or `None`
/// when it's clear and staying so.
#[must_use]
pub fn weather_json(world: &automata_scene::SceneWorld) -> Option<Json> {
    let status = automata_scene::weather_status(world)?;
    if status.current.is_clear() && status.target.is_clear() && status.strikes == 0 {
        return None;
    }
    let mut current = weather_fields_json(&status.current);
    current.set("flash", Json::Float(f64::from(status.current.flash)));
    current.set("gust", Json::Float(f64::from(status.current.gust)));
    #[allow(clippy::cast_possible_wrap)] // strikes stay far below i64::MAX
    Some(Json::obj([
        ("cur", current),
        ("tgt", weather_fields_json(&status.target)),
        ("preset", status.preset().map_or(Json::Null, Json::from)),
        ("fade", Json::Float(f64::from(status.fade_left))),
        ("strikes", Json::Int(status.strikes as i64)),
    ]))
}

/// The world streaming as `ctx.world` reads it (`file`, `cell`, `loaded`,
/// `new`, `gone`, `ready`, `pending`, `stand`, `focus`), plus `mem`, every
/// world's memory, the frame after a script asked to save; `None` with
/// neither.
#[must_use]
pub fn world_json(
    streaming: &automata_core::world_stream::Streaming,
    memory: Option<&[(String, String)]>,
) -> Option<Json> {
    let cells = |cells: &[(i32, i32)]| {
        Json::Arr(
            cells
                .iter()
                .map(|&(x, z)| Json::Arr(vec![Json::Int(x.into()), Json::Int(z.into())]))
                .collect(),
        )
    };
    let mut out = match streaming.status() {
        Some(s) => Json::obj([
            ("file", Json::from(s.file.as_str())),
            ("cell", Json::Float(f64::from(s.cell_size))),
            ("loaded", cells(&s.loaded)),
            ("new", cells(&s.just_loaded)),
            ("gone", cells(&s.just_unloaded)),
            ("ready", Json::Bool(s.ready)),
            (
                "pending",
                Json::Int(i64::try_from(s.pending).unwrap_or(i64::MAX)),
            ),
            (
                "stand",
                Json::Int(i64::try_from(s.stand_ins).unwrap_or(i64::MAX)),
            ),
            ("focus", Json::floats(&s.focus.to_array())),
        ]),
        None if memory.is_some() => Json::obj(Vec::<(String, Json)>::new()),
        None => return None,
    };
    if let Some(memory) = memory {
        out.set(
            "mem",
            Json::obj(
                memory
                    .iter()
                    .map(|(file, text)| (file.as_str(), Json::from(text.as_str()))),
            ),
        );
    }
    Some(out)
}

/// A script's `ctx.world` request.
#[derive(Debug, Clone, PartialEq)]
pub enum WorldRequest {
    /// Load cells around an entity (by id), a point, or (None) the
    /// streamer's own focus.
    Focus(Option<WorldFocus>),
    /// Send every world's memory with the next frame.
    Save,
    /// Put back worlds' memories (their texts).
    Load(Vec<String>),
    /// Forget every world's changes.
    Forget,
}

/// Where `ctx.world.focus_on` points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WorldFocus {
    /// An entity, by its id.
    Entity(u64),
    /// A fixed point.
    Point([f32; 3]),
}

impl WorldRequest {
    /// `["focus", null | id | [x, y, z]]`, `["save"]`, `["load", {file:
    /// text}]` or `["forget"]`.
    fn parse(v: &Json) -> Option<Self> {
        let parts = v.as_arr()?;
        Some(match parts.first()?.as_str()? {
            "focus" => Self::Focus(match parts.get(1) {
                None | Some(Json::Null) => None,
                Some(Json::Int(id)) => Some(WorldFocus::Entity(u64::try_from(*id).ok()?)),
                Some(p) => {
                    let p = p.as_arr()?;
                    #[allow(clippy::cast_possible_truncation)]
                    let at = |i: usize| p.get(i).and_then(Json::as_f64).map(|f| f as f32);
                    Some(WorldFocus::Point([at(0)?, at(1)?, at(2)?]))
                }
            }),
            "save" => Self::Save,
            "load" => Self::Load(
                parts
                    .get(1)?
                    .as_obj()?
                    .iter()
                    .filter_map(|(_, text)| text.as_str().map(str::to_string))
                    .collect(),
            ),
            "forget" => Self::Forget,
            _ => return None,
        })
    }
}

/// A script's `ctx.weather.set(...)`: a preset (or none: the weather it's
/// heading to), the fade's seconds, and fields set over it.
#[derive(Debug, Clone, PartialEq)]
pub struct WeatherRequest {
    /// The preset's name, or `None` to change the weather it's heading to.
    pub preset: Option<String>,
    /// Seconds the fade takes.
    pub fade: f32,
    /// Fields set over the preset: name and values.
    pub fields: Vec<(String, Vec<f32>)>,
}

fn parse_weather_request(v: &Json) -> Option<WeatherRequest> {
    let parts = v.as_arr()?;
    #[allow(clippy::cast_possible_truncation)]
    let fade = parts.get(1).and_then(Json::as_f64).unwrap_or(0.0).max(0.0) as f32;
    let fields = parts
        .get(2)
        .and_then(Json::as_obj)
        .unwrap_or_default()
        .iter()
        .filter_map(|(name, value)| {
            #[allow(clippy::cast_possible_truncation)]
            let values = match value {
                Json::Arr(items) => items
                    .iter()
                    .map(|x| x.as_f64().map(|f| f as f32))
                    .collect::<Option<Vec<f32>>>()?,
                other => vec![other.as_f64()? as f32],
            };
            Some((name.clone(), values))
        })
        .collect();
    Some(WeatherRequest {
        preset: parts.first()?.as_str().map(str::to_string),
        fade,
        fields,
    })
}

/// The cutscene playing in `world` and its recent news, as the script
/// side's `Backend.cutscene_state` gives it: `{"path", "time", "length",
/// "skippable", "hold", "fade", "sub", "bars", "news"}` (only `news` when none
/// plays), or `None` with neither. Files inside `base` (the scene's
/// folder: Play pins paths to it) are given relative to it, as scripts
/// name them.
#[must_use]
pub fn cutscene_json(world: &automata_scene::SceneWorld, base: &Path) -> Option<Json> {
    let shown = |path: &str| -> String {
        Path::new(path).strip_prefix(base).map_or_else(
            |_| path.to_string(),
            |rel| rel.to_string_lossy().replace('\\', "/"),
        )
    };
    #[allow(clippy::cast_possible_wrap)] // news numbers stay far below i64::MAX
    let news: Vec<Json> = automata_scene::cutscene_news(world)
        .into_iter()
        .map(|n| {
            Json::Arr(vec![
                Json::Int(n.seq as i64),
                Json::from(shown(&n.path).as_str()),
                Json::from(n.kind.channel()),
            ])
        })
        .collect();
    let Some(status) = automata_scene::cutscene_status(world) else {
        return (!news.is_empty()).then(|| Json::obj([("news", Json::Arr(news))]));
    };
    let overlay = automata_scene::cutscene_overlay(world);
    Some(Json::obj([
        ("path", Json::from(shown(&status.path).as_str())),
        ("time", Json::Float(f64::from(status.time))),
        ("length", Json::Float(f64::from(status.length))),
        ("skippable", Json::Bool(status.skippable)),
        ("hold", Json::Bool(status.hold_input)),
        (
            "fade",
            overlay.fade.map_or(Json::Null, |c| Json::floats(&c)),
        ),
        (
            "sub",
            overlay.subtitle.as_deref().map_or(Json::Null, Json::from),
        ),
        ("bars", Json::Float(f64::from(overlay.letterbox))),
        ("news", Json::Arr(news)),
    ]))
}

/// A script's request to `ctx.cutscene`.
#[derive(Debug, Clone, PartialEq)]
pub enum CutsceneRequest {
    /// Play a file (relative to the scene folder).
    Play(String, automata_scene::CutsceneOptions),
    /// Jump to the end state.
    Skip,
    /// Stop where it is.
    Stop,
}

fn parse_cutscene_request(v: &Json) -> Option<CutsceneRequest> {
    let parts = v.as_arr()?;
    match parts.first()?.as_str()? {
        "play" => Some(CutsceneRequest::Play(
            parts.get(1)?.as_str()?.to_string(),
            automata_scene::CutsceneOptions {
                skippable: parts.get(2).and_then(Json::as_bool).unwrap_or(true),
                hold_input: parts.get(3).and_then(Json::as_bool).unwrap_or(true),
            },
        )),
        "skip" => Some(CutsceneRequest::Skip),
        "stop" => Some(CutsceneRequest::Stop),
        _ => None,
    }
}

/// One Play frame's own values, as replays keep them: the time step, and
/// the built-in character controller's input.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RunTick {
    /// The frame's time step in nanoseconds.
    pub dt_ns: u64,
    /// The controller's input (see [`crate::play::PlayInput::controls`]).
    pub controls: [f32; 5],
}

impl RunTick {
    /// A frame of `dt` seconds with `controls`.
    #[must_use]
    pub fn new(dt: f32, controls: [f32; 5]) -> Self {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let dt_ns = (f64::from(dt.max(0.0)) * 1e9).round() as u64;
        Self { dt_ns, controls }
    }

    /// The time step in seconds, the same on every machine.
    #[must_use]
    pub fn dt(&self) -> f32 {
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
        let secs = (self.dt_ns / 1_000_000_000) as f64 + (self.dt_ns % 1_000_000_000) as f64 / 1e9;
        #[allow(clippy::cast_possible_truncation)]
        let dt = secs as f32;
        dt
    }

    fn json(&self) -> Json {
        #[allow(clippy::cast_possible_wrap)]
        let dt = self.dt_ns as i64;
        Json::obj([("dt", Json::Int(dt)), ("c", Json::floats(&self.controls))])
    }

    fn parse(v: &Json) -> Option<Self> {
        Some(Self {
            dt_ns: u64::try_from(v.get("dt")?.as_i64()?).ok()?,
            controls: v.get("c").and_then(Json::as_floats).unwrap_or_default(),
        })
    }
}

/// Where the runner's replays stand, from each in-step reply (for the
/// Replay bar).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplayStatus {
    /// Frames into the run (or the replay playing).
    pub frame: u64,
    /// Where the run is saved when Play stops (project-relative), while
    /// recording.
    pub recording: Option<String>,
    /// The replay playing (its path) and its length in frames.
    pub playing: Option<(String, u64)>,
    /// The frame the replay playing drifted from its recording at.
    pub drift: Option<u64>,
}

impl ReplayStatus {
    fn parse(v: &Json) -> Self {
        let uint = |key: &str| {
            v.get(key)
                .and_then(Json::as_i64)
                .and_then(|n| u64::try_from(n).ok())
        };
        Self {
            frame: uint("frame").unwrap_or(0),
            recording: v.get("rec").and_then(Json::as_str).map(str::to_string),
            playing: v
                .get("path")
                .and_then(Json::as_str)
                .map(|p| (p.to_string(), uint("len").unwrap_or(0))),
            drift: uint("drift"),
        }
    }
}

/// Play's colliders as scripts' shape queries see them in one frame
/// (`ctx.physics.cast_sphere`, `overlap_box`, `point`, ...): the
/// simulation's own collider snapshots, 3D and 2D, so Play answers exactly
/// as the game's physics would.
pub struct PlayQueries {
    /// The 3D world's colliders.
    pub world3d: automata_physics::ColliderSnapshot,
    /// The 2D world's colliders.
    pub world2d: automata_physics::ColliderSnapshot2D,
    /// The document id of each simulated entity.
    pub ids: HashMap<automata_scene::Entity, u64>,
}

impl std::fmt::Debug for PlayQueries {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayQueries")
            .field("world2d", &self.world2d.len())
            .field("ids", &self.ids.len())
            .finish_non_exhaustive()
    }
}

/// Frames compare their queries by identity (snapshots are rebuilt every
/// frame).
impl PartialEq for PlayQueries {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl PlayQueries {
    /// The answer to one `query` line: a hit `[id, point, normal,
    /// distance]` or `null` for `"cast"`, a list of ids for `"overlap"`
    /// and `"point"`; `null` for a malformed question.
    #[must_use]
    pub fn answer(&self, q: &Json) -> Json {
        self.try_answer(q).unwrap_or(Json::Null)
    }

    fn try_answer(&self, q: &Json) -> Option<Json> {
        let vec3 = |key: &str| {
            q.get(key)
                .and_then(Json::as_floats::<3>)
                .map(glam::Vec3::from)
        };
        let mut filter = automata_physics::RayFilter::no_sensors();
        if let Some(ignore) = q.get("ignore").and_then(Json::as_i64) {
            #[allow(clippy::cast_sign_loss)] // document ids are positive
            let ignore = ignore as u64;
            if let Some((&entity, _)) = self.ids.iter().find(|(_, id)| **id == ignore) {
                filter = filter.excluding(entity);
            }
        }
        filter.layers = q.get("layers").and_then(Json::as_arr).map(|names| {
            names
                .iter()
                .filter_map(|n| n.as_str().map(str::to_string))
                .collect()
        });
        let id = |e: &automata_scene::Entity| self.ids.get(e).map(|&id| Json::from(id_json(id)));
        let ids =
            |found: Vec<automata_scene::Entity>| Json::Arr(found.iter().filter_map(id).collect());
        let shape = || {
            let size: Vec<f32> = q
                .get("size")?
                .as_arr()?
                .iter()
                .map(|v| {
                    v.as_f64().map(|f| {
                        #[allow(clippy::cast_possible_truncation)]
                        let f = f as f32;
                        f
                    })
                })
                .collect::<Option<_>>()?;
            let rot = q
                .get("rot")
                .and_then(Json::as_floats::<3>)
                .unwrap_or_default();
            automata_physics::QueryShape::from_parts(q.get("shape")?.as_str()?, &size, rot)
        };
        Some(match q.get("q")?.as_str()? {
            "cast" => {
                let (at, dir) = (vec3("at")?, vec3("dir")?);
                #[allow(clippy::cast_possible_truncation)]
                let max = q.get("max").and_then(Json::as_f64)? as f32;
                let hit = match &shape()? {
                    automata_physics::QueryShape::World3D(s) => {
                        self.world3d.cast_shape(s, at, dir, max, &filter)
                    }
                    automata_physics::QueryShape::World2D(s) => {
                        self.world2d.cast_shape(s, at, dir, max, &filter)
                    }
                };
                match hit.and_then(|h| Some((id(&h.entity)?, h))) {
                    Some((id, h)) => Json::Arr(vec![
                        id,
                        Json::floats(&h.point.to_array()),
                        Json::floats(&h.normal.to_array()),
                        Json::Float(f64::from(h.distance)),
                    ]),
                    None => Json::Null,
                }
            }
            "overlap" => {
                let at = vec3("at")?;
                ids(match &shape()? {
                    automata_physics::QueryShape::World3D(s) => {
                        self.world3d.overlap(s, at, &filter)
                    }
                    automata_physics::QueryShape::World2D(s) => {
                        self.world2d.overlap(s, at, &filter)
                    }
                })
            }
            "point" => {
                let at = vec3("at")?;
                let mut found = self.world3d.colliders_at(at, &filter);
                found.extend(self.world2d.colliders_at(at, &filter));
                ids(found)
            }
            _ => return None,
        })
    }
}

/// A document id as JSON (ids stay far below `i64::MAX`).
#[allow(clippy::cast_possible_wrap)]
fn id_json(id: u64) -> i64 {
    id as i64
}

/// What a script asked of an entity's Audio Source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioWrite {
    /// Start (or restart) it.
    Play,
    /// Stop it.
    Stop,
}

/// A one-shot sound requested by `ctx.audio.play`.
#[derive(Debug, Clone, PartialEq)]
pub struct OneShot {
    /// The file, relative to the scene folder.
    pub path: String,
    /// Volume (1 = as recorded).
    pub volume: f32,
    /// Pitch / speed (1 = as recorded).
    pub pitch: f32,
    /// Where it plays (fades with distance), or `None` for everywhere.
    pub position: Option<[f32; 3]>,
}

/// What a HUD item draws.
#[derive(Debug, Clone, PartialEq)]
pub enum HudKind {
    /// An image file (relative to the scene folder).
    Image(String),
    /// A filled rectangle.
    Rect,
    /// Solid quads: eight numbers a quad (four corners' `x, y`),
    /// relative to the item's `x`, `y` (lines, circles, polygons…).
    Quads(Vec<f32>),
    /// A vector shape: rounded box, ellipse, path or line with a fill or
    /// gradient, border, shadow, blur and opacity (`ctx.hud.shape`, and
    /// UI documents' styled widgets).
    Shape(Box<automata_assets::hud_shape::HudShape>),
    /// A string, anchored at the item's `x`, `y`.
    Text {
        /// The string (`\n` starts a new line).
        text: String,
        /// Line height in pixels.
        size: f32,
        /// Where `x` sits on each line.
        align: automata_renderer::TextAlign,
        /// Drop-shadow colour.
        shadow: Option<[f32; 4]>,
        /// Outline colour.
        outline: Option<[f32; 4]>,
        /// A `.ttf` / `.otf` file relative to the scene folder (`None`:
        /// the built-in font).
        font: Option<String>,
        /// A font for characters `font` lacks, tried before the built-in
        /// one: the language's (`@font` in `lang/*.csv`).
        fallback: Option<String>,
    },
}

/// One thing `ctx.hud` drew this frame (pixels, top-left origin, placed by
/// its centre).
#[derive(Debug, Clone, PartialEq)]
pub struct HudItem {
    /// Image or rectangle.
    pub kind: HudKind,
    /// Centre x.
    pub x: f32,
    /// Centre y.
    pub y: f32,
    /// Size; `None` for an image's own size.
    pub size: Option<[f32; 2]>,
    /// An image drawn at its own size is this many times bigger (the HUD
    /// scale, `ctx.settings.ui_scale`).
    pub own_scale: f32,
    /// RGBA tint.
    pub color: [f32; 4],
    /// Rotation in radians.
    pub rotation: f32,
    /// An image's region, fit and nine-slice.
    pub style: automata_renderer::ImageStyle,
    /// Only what's inside this rectangle shows (`x, y, w, h`, pixels).
    pub clip: Option<[f32; 4]>,
    /// Turned by `[radians, pivot x, pivot y]` (clockwise).
    pub turn: Option<[f32; 3]>,
    /// Then moved through this projective map (a 3×3 matrix, row by row):
    /// a UI panel placed in the 3D world, or following an entity.
    pub warp: Option<[f32; 9]>,
}

/// The runner's reply to one frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrameReply {
    /// Prefabs to spawn (before the writes, which may already change
    /// them).
    pub spawns: Vec<SpawnRequest>,
    /// Entity changes.
    pub writes: Vec<EntityWrite>,
    /// One-shot sounds to start.
    pub sounds: Vec<OneShot>,
    /// The HUD to draw until the next reply.
    pub hud: Vec<HudItem>,
    /// A cursor lock request.
    pub lock: Option<bool>,
    /// Save slots' pictures: PNGs to draw once this frame is painted
    /// (`ctx.save`, through `Backend.save_picture`).
    pub pictures: Vec<PathBuf>,
    /// Splashes in the water (`ctx.water.splash`): position and strength.
    pub splashes: Vec<([f32; 3], f32)>,
    /// One-off particle effects (`ctx.particles.burst`).
    pub bursts: Vec<BurstRequest>,
    /// Extra particles from entities' own emitters (`ctx.particles.emit`):
    /// document entity id and count.
    pub emits: Vec<(u64, u32)>,
    /// How long the scripts took to run this frame, in milliseconds (as
    /// the runner measured it, without the trip over the pipe).
    pub script_ms: Option<f32>,
    /// Player settings to apply now (`ctx.settings.volume`, `.graphics`).
    pub settings: PlayerSettings,
    /// `ctx.net` requests, in order.
    pub net: Vec<crate::net::NetOp>,
    /// `ctx.physics.debug` turned Show Colliders on or off.
    pub physics_debug: Option<bool>,
    /// `ctx.physics.snapshot()` / `restore()` requests (boxed: rarely
    /// any).
    pub snapshots: Box<SnapshotOps>,
    /// The values to step this frame with (the frame's own, or a replay's),
    /// when the frame carried [`FrameInput::run`].
    pub run: Option<RunTick>,
    /// Start Play over (a replay begins): nothing else in the reply
    /// applies, and the simulation doesn't step this frame.
    pub restart: bool,
    /// Where the replays stand (boxed: only in-step frames carry it).
    pub replay: Option<Box<ReplayStatus>>,
    /// `ctx.cutscene` requests, in order.
    pub cutscene: Vec<CutsceneRequest>,
    /// `ctx.weather` requests, in order.
    pub weather: Vec<WeatherRequest>,
    /// `ctx.world` requests, in order.
    pub world: Vec<WorldRequest>,
    /// `ctx.time` changes to the time scale and freezes, in order.
    pub clock: Vec<ClockOp>,
    /// `ctx.projectiles` requests, in order.
    pub projectiles: Vec<ProjectileOp>,
    /// `ctx.physics` pushes, velocities and gravity, in order.
    pub bodies: Vec<BodyOp>,
}

/// A script's change to a physics body or world (`ctx.physics`,
/// `ctx.physics2d`). Entities are document ids.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BodyOp {
    /// `apply_impulse(entity, impulse)` (kg·m/s).
    Impulse(u64, [f32; 3]),
    /// `apply_force(entity, force)` (N, for the next step).
    Force(u64, [f32; 3]),
    /// `set_velocity(entity, velocity)` (m/s).
    Velocity(u64, [f32; 3]),
    /// `set_gravity(gravity)` (m/s², the 3D world).
    Gravity([f32; 3]),
    /// `ctx.physics2d.apply_impulse(entity, (x, y))`.
    Impulse2D(u64, [f32; 3]),
}

impl BodyOp {
    /// `["impulse", id, x, y, z]`, `["force", ...]`, `["velocity", ...]`,
    /// `["impulse2d", id, x, y]` or `["gravity", x, y, z]`.
    fn parse(v: &Json) -> Option<Self> {
        let parts = v.as_arr()?;
        let float = |i: usize| {
            parts
                .get(i)
                .and_then(Json::as_f64)
                .map(|x| x as f32)
                .filter(|x| x.is_finite())
        };
        let id = || u64::try_from(parts.get(1)?.as_i64()?).ok();
        let vec3 = |from: usize| Some([float(from)?, float(from + 1)?, float(from + 2)?]);
        Some(match parts.first()?.as_str()? {
            "impulse" => Self::Impulse(id()?, vec3(2)?),
            "force" => Self::Force(id()?, vec3(2)?),
            "velocity" => Self::Velocity(id()?, vec3(2)?),
            "impulse2d" => Self::Impulse2D(id()?, [float(2)?, float(3)?, 0.0]),
            "gravity" => Self::Gravity(vec3(1)?),
            _ => return None,
        })
    }
}

/// A change to the world's game clock (`ctx.time`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClockOp {
    /// `ctx.time.scale = x`.
    Scale(f32),
    /// `ctx.time.freeze(seconds)`.
    Freeze(f32),
    /// `ctx.time.unfreeze()`.
    Unfreeze,
}

impl ClockOp {
    /// `["scale", x]`, `["freeze", seconds]` or `["unfreeze"]`.
    fn parse(v: &Json) -> Option<Self> {
        let parts = v.as_arr()?;
        let number = || {
            parts
                .get(1)
                .and_then(Json::as_f64)
                .map(|x| x as f32)
                .filter(|x| x.is_finite())
        };
        match parts.first()?.as_str()? {
            "scale" => number().map(Self::Scale),
            "freeze" => number().map(Self::Freeze),
            "unfreeze" => Some(Self::Unfreeze),
            _ => None,
        }
    }

    /// Applies it to `clock`.
    pub fn apply(self, clock: &mut automata_scene::GameClock) {
        match self {
            Self::Scale(x) => clock.set_scale(x),
            Self::Freeze(s) => clock.freeze(s),
            Self::Unfreeze => clock.unfreeze(),
        }
    }
}

/// A frame's physics snapshot requests, applied in this order where the
/// frame's physics changes land: take, restore, forget.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SnapshotOps {
    /// Tokens to save both physics worlds under.
    pub take: Vec<i64>,
    /// The token to rewind both physics worlds to.
    pub restore: Option<i64>,
    /// Tokens the scripts no longer hold.
    pub forget: Vec<i64>,
}

impl SnapshotOps {
    /// Whether the reply asks for nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.take.is_empty() && self.restore.is_none() && self.forget.is_empty()
    }
}

fn parse_snapshot_ops(v: Option<&Json>) -> SnapshotOps {
    let Some(v) = v else {
        return SnapshotOps::default();
    };
    let ints = |key: &str| {
        v.get(key)
            .and_then(Json::as_arr)
            .unwrap_or_default()
            .iter()
            .filter_map(Json::as_i64)
            .collect()
    };
    SnapshotOps {
        take: ints("take"),
        restore: v.get("restore").and_then(Json::as_i64),
        forget: ints("forget"),
    }
}

/// Player settings a script changed (or that were loaded from the
/// project's `.oberon/save/settings.json` at the start).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PlayerSettings {
    /// The master volume, 0 to 1.
    pub volume: Option<f32>,
    /// The graphics preset.
    pub graphics: Option<automata_renderer::GraphicsQuality>,
    /// How much of the window the scene draws at, 0.5 to 1.
    pub render_scale: Option<f32>,
}

/// A graphics preset's script name (`"high"`), as `ctx.settings.graphics`
/// spells it.
#[must_use]
pub fn quality_key(quality: automata_renderer::GraphicsQuality) -> &'static str {
    use automata_renderer::GraphicsQuality as Q;
    match quality {
        Q::Low => "low",
        Q::Medium => "medium",
        Q::High => "high",
        Q::Ultra => "ultra",
        Q::Beautiful => "beautiful",
    }
}

fn parse_settings(v: Option<&Json>) -> PlayerSettings {
    let Some(v) = v else {
        return PlayerSettings::default();
    };
    #[allow(clippy::cast_possible_truncation)]
    PlayerSettings {
        volume: v
            .get("volume")
            .and_then(Json::as_f64)
            .filter(|x| x.is_finite())
            .map(|x| x.clamp(0.0, 1.0) as f32),
        graphics: v.get("graphics").and_then(Json::as_str).and_then(|name| {
            automata_renderer::GraphicsQuality::ALL
                .into_iter()
                .find(|q| quality_key(*q) == name)
        }),
        render_scale: v
            .get("render_scale")
            .and_then(Json::as_f64)
            .filter(|x| x.is_finite())
            .map(|x| x.clamp(0.5, 1.0) as f32),
    }
}

/// A one-off particle effect a script asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct BurstRequest {
    /// The effect, preset and changed fields applied.
    pub emitter: automata_scene::ParticleEmitter,
    /// Where (world space).
    pub position: [f32; 3],
    /// Which way it flies instead of the effect's up, if given.
    pub direction: Option<[f32; 3]>,
    /// How many particles, if not the effect's own burst.
    pub count: Option<u32>,
}

/// A prefab a script spawned (`ctx.scene.spawn`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SpawnRequest {
    /// The script side's stand-in id for the new entity (negative); the
    /// reply to it ([`FrameInput::spawned`]) pairs it with the real one.
    pub id: i64,
    /// The `.prefab` file, relative to the scene's folder.
    pub prefab: String,
    /// Where the prefab's root goes (its other entities move with it).
    pub position: Option<[f32; 3]>,
    /// The root's rotation (Euler radians, XYZ).
    pub rotation: Option<[f32; 3]>,
    /// The root's scale.
    pub scale: Option<[f32; 3]>,
    /// A new name for the root.
    pub name: Option<String>,
    /// Attributes set on the root, over the prefab's own.
    pub attributes: BTreeMap<String, AttributeValue>,
    /// The player who owns it in a network game (`owner=`).
    pub owner: Option<u64>,
}

/// What a script changed on one entity.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EntityWrite {
    /// Document entity id.
    pub id: u64,
    /// New position.
    pub position: Option<[f32; 3]>,
    /// New Euler rotation (radians).
    pub rotation: Option<[f32; 3]>,
    /// New scale.
    pub scale: Option<[f32; 3]>,
    /// New character velocity.
    pub velocity: Option<[f32; 3]>,
    /// The full new attribute map.
    pub attributes: Option<BTreeMap<String, AttributeValue>>,
    /// New camera `[eye xyz, target xyz, fov°]`.
    pub camera: Option<[f32; 7]>,
    /// Play or stop the entity's Audio Source.
    pub audio: Option<AudioWrite>,
    /// Requests to the entity's animation, in call order.
    pub anim: Vec<automata_scene::AnimationCommand>,
    /// Changes to the entity's joint.
    pub joint: Option<automata_physics::JointEdit>,
    /// Changes to the entity's Force Zone.
    pub zone: Option<automata_physics::ZoneEdit>,
    /// Requests to the entity's Character Motor (`entity.motor.move`,
    /// `jump()`, settings).
    pub motor: Option<automata_physics::MotorEdit>,
    /// Switching the entity's hit volume (`entity.hit_volume.active`,
    /// `restart()`).
    pub hit_volume: Option<automata_physics::HitVolumeEdit>,
    /// The vehicle inputs a script set.
    pub vehicle: Option<automata_physics::VehicleEdit>,
    /// Attach the entity to a bone, or detach it.
    pub attach: Option<AttachWrite>,
    /// Changes to the entity's Nav Agent (`entity.nav.go`, `speed`).
    pub nav: Option<automata_nav::NavEdit>,
    /// Changes to the entity's ragdoll (`entity.ragdoll.on()`, pushes).
    pub rag: Option<automata_scene::RagdollEdit>,
    /// Changes to the entity's sprite (`entity.sprite.play("run")`, flips).
    pub spr: Option<automata_scene::SpriteEdit>,
    /// Requests to the entity's Video Player, in call order.
    pub vid: Vec<VideoWrite>,
    /// Fall through one-way colliders for this many seconds
    /// (`entity.drop_through()`).
    pub drop: Option<f32>,
    /// Hide (`true`) or show it (`entity.visible`).
    pub hidden: Option<bool>,
    /// Switch its collider on (`true`) or off (`entity.solid`).
    pub solid: Option<bool>,
    /// Give it its own pace (`Some(Some(scale))`) or put it back on the
    /// world's clock (`Some(None)`): `entity.time_scale`.
    pub time_scale: Option<Option<f32>>,
    /// Remove the entity from the running scene.
    pub despawn: bool,
}

/// A script attaching an entity to a bone (`entity.attach`) or detaching
/// it.
#[derive(Debug, Clone, PartialEq)]
pub enum AttachWrite {
    /// Follow `bone` of the entity named `to`, at `offset` in its space.
    To {
        /// The name of the entity followed.
        to: String,
        /// The bone ("" for the entity's origin).
        bone: String,
        /// Where it sits in the bone's space.
        offset: TransformData,
    },
    /// Stop following, staying put.
    Detach,
}

/// A message from the runner.
// `Frame` is big, but there is one per frame and it is moved once, so boxing
// it would only cost an allocation (and the tests' destructuring patterns).
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeMsg {
    /// The runner started.
    Ready {
        /// Interpreter version, e.g. `3.12.1`.
        python: String,
    },
    /// Script output (`print`) or a runner notice.
    Log {
        /// `info`, `warn` or `error`.
        level: String,
        /// The line.
        msg: String,
    },
    /// A script raised.
    Error {
        /// One-line summary.
        msg: String,
        /// The script file.
        file: PathBuf,
        /// 1-based line in `file` (0 when unknown).
        line: u32,
        /// The (user-frames-only) traceback.
        traceback: String,
    },
    /// A script file was hot-reloaded.
    Reloaded(PathBuf),
    /// The scripts' writes (and sounds, HUD, cursor lock) for one frame.
    Frame(FrameReply),
    /// The runner finished its stop hooks and is exiting.
    Bye,
    /// The runner exited (or could not be talked to).
    Exited(String),
}

enum Event {
    Line(String),
    Stderr(String),
    Eof,
}

/// Answers a runner's `query` line on its stdin (`{"op": "answer", "a":
/// ...}`), from the colliders the frame was sent with.
fn answer_query(
    line: &str,
    stdin: &Mutex<Option<ChildStdin>>,
    queries: &Mutex<Option<Arc<PlayQueries>>>,
) {
    let current = queries
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let a = match (Json::parse(line), current) {
        (Ok(q), Some(queries)) => queries.answer(&q),
        _ => Json::Null,
    };
    let mut reply = Json::obj([("op", Json::from("answer")), ("a", a)]).dump();
    reply.push('\n');
    if let Some(stdin) = stdin
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_mut()
    {
        let _ = stdin
            .write_all(reply.as_bytes())
            .and_then(|()| stdin.flush());
    }
}

/// A running script runner process.
pub struct ScriptBridge {
    child: Child,
    /// Shared with the output thread, which answers queries on it.
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    /// What the current frame's queries ask.
    queries: Arc<Mutex<Option<Arc<PlayQueries>>>>,
    rx: Receiver<Event>,
    in_flight: Option<Instant>,
    frame: u64,
    exited: bool,
    /// Mesh keys whose triangles the runner already has.
    sent_meshes: HashSet<u64>,
    /// The navigation mesh last sent (by address; 0 for none).
    sent_nav: usize,
    /// What the runner holds of each entity (its last record's fields)
    /// and their order: frames send only what changed ([`EntityDeltas`]).
    sent_ents: EntityDeltas,
    /// The collider rows the runner holds: frames send only the changed.
    sent_cols: Vec<Json>,
    /// Frames answered (for the status readout).
    pub answered: u64,
}

impl ScriptBridge {
    /// Writes the runner into `runtime_dir` and starts `python` on it with
    /// `cwd` as the working directory (the scene's folder, so relative
    /// paths in scripts behave as in the game).
    ///
    /// # Errors
    ///
    /// Fails when the runner can't be written or the interpreter can't be
    /// started (not installed / wrong path in preferences).
    pub fn start(python: &str, runtime_dir: &Path, cwd: &Path) -> std::io::Result<Self> {
        Self::start_with_env(python, runtime_dir, cwd, &[])
    }

    /// [`ScriptBridge::start`] with extra environment variables for the
    /// runner (Play with several players hosts through them).
    ///
    /// # Errors
    ///
    /// As [`ScriptBridge::start`].
    pub fn start_with_env(
        python: &str,
        runtime_dir: &Path,
        cwd: &Path,
        env: &[(String, String)],
    ) -> std::io::Result<Self> {
        // The interpreter runs in `cwd`, so a relative runner path would be
        // looked up from there instead of from here.
        let runtime_dir = &std::path::absolute(runtime_dir)?;
        std::fs::create_dir_all(runtime_dir)?;
        let runner = runtime_dir.join("bridge.py");
        for (path, text) in [
            (runner.clone(), RUNNER),
            (runtime_dir.join(SCRIPT_API_FILE), SCRIPT_API),
            (runtime_dir.join(STEAM_API_FILE), STEAM_API),
        ] {
            if std::fs::read_to_string(&path).ok().as_deref() != Some(text) {
                std::fs::write(&path, text)?;
            }
        }
        // The project's touch controls (build.ron), so Play shows them as
        // the game would; the runtime folder is the project's `.oberon/`.
        let touch = runtime_dir
            .parent()
            .and_then(|project| automata_cli::BuildConfig::load(project).ok())
            .and_then(|cfg| cfg.touch_controls)
            .map(|t| t.to_json())
            .unwrap_or_default();
        let mut child = Command::new(python)
            .arg("-u")
            .arg(&runner)
            .current_dir(cwd)
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env("PYTHONIOENCODING", "utf-8")
            .env(TOUCH_CONTROLS_ENV, touch)
            .env("OBERON_VERSION", env!("CARGO_PKG_VERSION"))
            .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let (tx, rx) = mpsc::channel();
        let stdin = Arc::new(Mutex::new(child.stdin.take()));
        let queries: Arc<Mutex<Option<Arc<PlayQueries>>>> = Arc::default();
        if let Some(out) = child.stdout.take() {
            let tx = tx.clone();
            let (stdin, queries) = (Arc::clone(&stdin), Arc::clone(&queries));
            std::thread::spawn(move || {
                for line in BufReader::new(out).lines() {
                    let Ok(line) = line else { break };
                    // Queries are answered here, while the script waits.
                    if line.starts_with("{\"op\":\"query\"") {
                        answer_query(&line, &stdin, &queries);
                        continue;
                    }
                    if tx.send(Event::Line(line)).is_err() {
                        return;
                    }
                }
                let _ = tx.send(Event::Eof);
            });
        }
        if let Some(err) = child.stderr.take() {
            std::thread::spawn(move || {
                for line in BufReader::new(err).lines() {
                    let Ok(line) = line else { break };
                    if tx.send(Event::Stderr(line)).is_err() {
                        return;
                    }
                }
            });
        }
        Ok(Self {
            child,
            stdin,
            queries,
            rx,
            in_flight: None,
            frame: 0,
            exited: false,
            sent_meshes: HashSet::new(),
            sent_nav: 0,
            sent_ents: EntityDeltas::default(),
            sent_cols: Vec::new(),
            answered: 0,
        })
    }

    /// Whether a frame is awaiting its reply.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.in_flight.is_some()
    }

    /// How long the current frame has been awaiting its reply.
    #[must_use]
    pub fn waiting_for(&self) -> Option<Duration> {
        self.in_flight.map(|t| t.elapsed())
    }

    /// Whether the runner process is gone.
    #[must_use]
    pub fn exited(&self) -> bool {
        self.exited
    }

    fn send(&mut self, msg: &Json) -> bool {
        let mut stdin = self.stdin.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(stdin) = stdin.as_mut() else {
            return false;
        };
        let mut line = msg.dump();
        line.push('\n');
        stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.flush())
            .is_ok()
    }

    /// Names the scene Play runs (replays name it) and a fingerprint of it
    /// as edited: a replay plays back only on the same scene, unsaved
    /// edits and all. Send it before the first frame.
    pub fn set_scene(&mut self, path: &Path, fingerprint: &str) -> bool {
        self.send(&Json::obj([
            ("op", Json::from("scene")),
            ("path", Json::from(path.to_string_lossy().as_ref())),
            ("doc", Json::from(fingerprint)),
        ]))
    }

    /// Numbers frames from 1 again (Play started over for a replay).
    pub fn restart_frames(&mut self) {
        self.frame = 0;
    }

    /// Sends a frame unless the previous one is still being processed.
    /// Returns whether it was sent.
    pub fn send_frame(
        &mut self,
        dt: f32,
        time: f32,
        keys: &[&str],
        entities: &[EntityState],
    ) -> bool {
        self.send_frame_with(dt, time, keys, entities, &FrameInput::default())
    }

    /// [`send_frame`](Self::send_frame) with mouse, colliders, playing
    /// sounds and the screen size.
    pub fn send_frame_with(
        &mut self,
        dt: f32,
        time: f32,
        keys: &[&str],
        entities: &[EntityState],
        input: &FrameInput,
    ) -> bool {
        if self.busy() || self.exited {
            return false;
        }
        self.frame += 1;
        #[allow(clippy::cast_possible_wrap)]
        let mut msg = Json::obj([
            ("op", Json::from("frame")),
            ("frame", Json::Int(self.frame as i64)),
            ("dt", Json::Float(f64::from(dt))),
            ("time", Json::Float(f64::from(time))),
            (
                "keys",
                Json::Arr(keys.iter().map(|k| Json::from(*k)).collect()),
            ),
            ("ents", self.sent_ents.frame(entities)),
        ]);
        frame_input_json(&mut msg, input);
        cols_delta(&mut msg, &mut self.sent_cols);
        if let Some(clock) = input.clock {
            // Before the frame's tick: `[scale, frozen_for]`.
            msg.set("clock", Json::floats(&[clock.scale(), clock.frozen_for()]));
        }
        if let Some(b) = input.bodies {
            #[allow(clippy::cast_possible_wrap)] // body counts are small
            msg.set(
                "bodies",
                Json::obj([
                    ("gravity", Json::floats(&b.gravity)),
                    ("n", Json::Int(b.count as i64)),
                    ("n2", Json::Int(b.count_2d as i64)),
                ]),
            );
        }
        // The frame's queries must be in place before the runner can ask.
        self.queries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone_from(&input.queries);
        let new_meshes: Vec<Json> = input
            .meshes
            .iter()
            .filter(|(key, _)| self.sent_meshes.insert(*key))
            .map(|(key, tris)| mesh_json(*key, tris))
            .collect();
        if !new_meshes.is_empty() {
            msg.set("meshes", Json::Arr(new_meshes));
        }
        let nav = input.nav.as_ref().map_or(0, |n| Arc::as_ptr(n) as usize);
        if nav != self.sent_nav {
            self.sent_nav = nav;
            msg.set("navmesh", input.nav.as_deref().map_or(Json::Null, nav_json));
        }
        if self.send(&msg) {
            self.in_flight = Some(Instant::now());
            true
        } else {
            false
        }
    }

    /// Drains the runner's messages.
    pub fn poll(&mut self) -> Vec<BridgeMsg> {
        let mut out = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(event) => self.handle(event, &mut out),
                Err(TryRecvError::Disconnected) => {
                    self.handle(Event::Eof, &mut out);
                    break;
                }
                Err(TryRecvError::Empty) => break,
            }
            if self.exited {
                break;
            }
        }
        out
    }

    /// Like [`poll`](Self::poll), but first blocks up to `timeout` for the
    /// runner to say something (for tools that run frames in lock-step).
    pub fn wait(&mut self, timeout: Duration) -> Vec<BridgeMsg> {
        let mut out = Vec::new();
        match self.rx.recv_timeout(timeout) {
            Ok(event) => self.handle(event, &mut out),
            Err(mpsc::RecvTimeoutError::Disconnected) => self.handle(Event::Eof, &mut out),
            Err(mpsc::RecvTimeoutError::Timeout) => return out,
        }
        if !self.exited {
            out.extend(self.poll());
        }
        out
    }

    fn handle(&mut self, event: Event, out: &mut Vec<BridgeMsg>) {
        match event {
            Event::Line(line) => {
                if let Some(msg) = parse_msg(&line) {
                    if matches!(msg, BridgeMsg::Frame(_)) {
                        self.in_flight = None;
                        self.answered += 1;
                    }
                    out.push(msg);
                } else if !line.trim().is_empty() {
                    // Something wrote to the real stdout (e.g. a C
                    // extension); show it rather than lose it.
                    out.push(BridgeMsg::Log {
                        level: "info".into(),
                        msg: line,
                    });
                }
            }
            Event::Stderr(line) => out.push(BridgeMsg::Log {
                level: "error".into(),
                msg: line,
            }),
            Event::Eof => {
                if !self.exited {
                    self.exited = true;
                    self.in_flight = None;
                    let status = self
                        .child
                        .try_wait()
                        .ok()
                        .flatten()
                        .map_or_else(|| "closed".to_string(), |s| s.to_string());
                    out.push(BridgeMsg::Exited(status));
                }
            }
        }
    }

    /// Asks the runner to call `stop` hooks and exit, then makes sure it
    /// is gone. Returns the messages it sent while stopping.
    #[must_use]
    pub fn stop(mut self) -> Vec<BridgeMsg> {
        let _ = self.send(&Json::obj([("op", Json::from("stop"))]));
        // EOF also ends the runner's read loop.
        *self.stdin.lock().unwrap_or_else(PoisonError::into_inner) = None;
        let deadline = Instant::now() + Duration::from_millis(400);
        while Instant::now() < deadline {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(5));
        let mut out = self.poll();
        out.retain(|m| {
            !matches!(
                m,
                BridgeMsg::Exited(_) | BridgeMsg::Frame(_) | BridgeMsg::Bye
            )
        });
        out
    }
}

impl Drop for ScriptBridge {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// An attribute value as JSON (vectors and colors become arrays).
#[must_use]
pub fn attr_json(value: &AttributeValue) -> Json {
    match value {
        AttributeValue::Bool(b) => Json::Bool(*b),
        AttributeValue::Int(i) => Json::Int(*i),
        AttributeValue::Float(f) => Json::Float(*f),
        AttributeValue::Text(s) => Json::Str(s.clone()),
        AttributeValue::Vec3(v) => Json::floats(v),
        AttributeValue::Color(c) => Json::floats(c),
    }
}

/// An attribute value from JSON (`None` for unsupported shapes).
#[must_use]
pub fn attr_from_json(value: &Json) -> Option<AttributeValue> {
    Some(match value {
        Json::Bool(b) => AttributeValue::Bool(*b),
        Json::Int(i) => AttributeValue::Int(*i),
        Json::Float(f) => AttributeValue::Float(*f),
        Json::Str(s) => AttributeValue::Text(s.clone()),
        Json::Arr(a) if a.len() == 3 => AttributeValue::Vec3(value.as_floats::<3>()?),
        Json::Arr(a) if a.len() == 4 => AttributeValue::Color(value.as_floats::<4>()?),
        _ => return None,
    })
}

#[allow(clippy::cast_possible_wrap)]
fn collider_json(c: &ColliderShape) -> Json {
    let f = |v: f32| Json::Float(f64::from(v));
    let mut out = Vec::with_capacity(12);
    match *c {
        ColliderShape::Cuboid {
            id,
            center,
            rotation,
            half,
        } => {
            out.push(Json::Int(id as i64));
            out.push(Json::from("box"));
            out.extend(center.into_iter().chain(rotation).chain(half).map(f));
        }
        ColliderShape::Ball { id, center, radius } => {
            out.push(Json::Int(id as i64));
            out.push(Json::from("ball"));
            out.extend(center.into_iter().chain([radius]).map(f));
        }
        ColliderShape::Capsule {
            id,
            center,
            rotation,
            half_height,
            radius,
        } => {
            out.push(Json::Int(id as i64));
            out.push(Json::from("capsule"));
            out.extend(
                center
                    .into_iter()
                    .chain(rotation)
                    .chain([half_height, radius])
                    .map(f),
            );
        }
        ColliderShape::Mesh {
            id,
            center,
            rotation,
            mesh,
        } => {
            out.push(Json::Int(id as i64));
            out.push(Json::from("mesh"));
            out.extend(center.into_iter().chain(rotation).map(f));
            out.push(Json::Int(mesh as i64));
        }
    }
    Json::Arr(out)
}

/// One mesh's geometry for the runner: `[key, [x, y, z, ...], [i, j, k, ...]]`.
#[allow(clippy::cast_possible_wrap)]
fn mesh_json(key: u64, tris: &MeshTris) -> Json {
    let verts: Vec<f32> = tris.vertices.iter().flatten().copied().collect();
    let mut parts = vec![
        Json::Int(key as i64),
        Json::floats(&verts),
        Json::Arr(
            tris.triangles
                .iter()
                .flatten()
                .map(|&i| Json::Int(i64::from(i)))
                .collect(),
        ),
    ];
    if let Some([columns, rows]) = tris.grid {
        parts.push(Json::Arr(vec![
            Json::Int(i64::from(columns)),
            Json::Int(i64::from(rows)),
        ]));
    }
    Json::Arr(parts)
}

#[allow(clippy::cast_possible_wrap)]
fn frame_input_json(msg: &mut Json, input: &FrameInput) {
    if !input.graphics.is_empty() {
        msg.set("gfx", Json::from(input.graphics));
    }
    if input.render_scale > 0.0 && input.render_scale.is_finite() {
        msg.set("scale", Json::Float(f64::from(input.render_scale)));
    }
    if let Some(scale) = input.ui_scale.filter(|s| s.is_finite()) {
        msg.set("uis", Json::Float(f64::from(scale)));
    }
    if let Some(cut) = &input.cutscene {
        msg.set("cut", cut.clone());
    }
    if let Some(weather) = &input.weather {
        msg.set("wx", weather.clone());
    }
    if let Some(world) = &input.world {
        msg.set("wd", world.clone());
    }
    if let Some(projectiles) = &input.projectiles {
        msg.set("pj", projectiles.clone());
    }
    let mut mouse = Json::obj([
        (
            "buttons",
            Json::Arr(input.mouse_buttons.iter().map(|b| Json::from(*b)).collect()),
        ),
        ("delta", Json::floats(&input.mouse_delta)),
        ("locked", Json::Bool(input.mouse_locked)),
    ]);
    if let Some(pos) = input.mouse_pos {
        mouse.set("pos", Json::floats(&pos));
    }
    msg.set("mouse", mouse);
    if !input.pads.is_empty() {
        msg.set(
            "pads",
            Json::Arr(input.pads.iter().map(|p| Json::from(p.as_str())).collect()),
        );
    }
    if let Some(run) = &input.run {
        msg.set("run", run.json());
    }
    if let Some(cmd) = &input.replay {
        msg.set("replay", cmd.clone());
    }
    msg.set(
        "screen",
        Json::Arr(
            input
                .screen
                .iter()
                .map(|&v| Json::Int(i64::from(v)))
                .collect(),
        ),
    );
    if !input.colliders.is_empty() {
        msg.set(
            "cols",
            Json::Arr(input.colliders.iter().map(collider_json).collect()),
        );
    }
    if !input.layer_names.is_empty() {
        msg.set(
            "layers",
            Json::Arr(
                input
                    .layer_names
                    .iter()
                    .map(|n| Json::from(n.as_str()))
                    .collect(),
            ),
        );
        msg.set(
            "col_layers",
            Json::Arr(
                input
                    .collider_layers
                    .iter()
                    .map(|&(id, bit)| {
                        #[allow(clippy::cast_possible_wrap)] // ids fit in i64
                        let id = id as i64;
                        Json::Arr(vec![Json::Int(id), Json::Int(i64::from(bit))])
                    })
                    .collect(),
            ),
        );
    }
    if !input.rewinds.is_empty() {
        // [[player, [[id, tx, ty, tz, qx, qy, qz, qw], ...]], ...]
        let int = |v: u64| Json::Int(i64::try_from(v).unwrap_or(i64::MAX));
        msg.set(
            "rewind",
            Json::Arr(
                input
                    .rewinds
                    .iter()
                    .map(|(player, moved)| {
                        let moved = moved
                            .iter()
                            .map(|(id, t, r)| {
                                let mut row = vec![int(*id)];
                                row.extend(t.iter().chain(r).map(|&v| Json::from(f64::from(v))));
                                Json::Arr(row)
                            })
                            .collect();
                        Json::Arr(vec![int(*player), Json::Arr(moved)])
                    })
                    .collect(),
            ),
        );
    }
    if !input.water.is_empty() {
        msg.set(
            "water",
            Json::Arr(input.water.iter().map(|w| Json::floats(w)).collect()),
        );
    }
    if let Some(net) = &input.net {
        msg.set("net", net.clone());
    }
    if let Some((step, hash)) = input.physics {
        #[allow(clippy::cast_possible_wrap)] // steps fit in i64
        let step = Json::Int(step as i64);
        msg.set(
            "phys",
            Json::Arr(vec![
                step,
                Json::from(automata_physics::hash_hex(hash).as_str()),
            ]),
        );
    }
    if !input.snapshots_taken.is_empty() {
        msg.set(
            "snaps",
            Json::Arr(
                input
                    .snapshots_taken
                    .iter()
                    .map(|&(token, step)| {
                        #[allow(clippy::cast_possible_wrap)] // steps fit in i64
                        let step = Json::Int(step as i64);
                        Json::Arr(vec![Json::Int(token), step])
                    })
                    .collect(),
            ),
        );
    }
    if !input.spawned.is_empty() {
        msg.set(
            "spawned",
            Json::Arr(
                input
                    .spawned
                    .iter()
                    .map(|(stand_in, result)| match result {
                        Ok(id) => Json::Arr(vec![Json::Int(*stand_in), Json::Int(*id as i64)]),
                        Err(e) => Json::Arr(vec![
                            Json::Int(*stand_in),
                            Json::Null,
                            Json::from(e.as_str()),
                        ]),
                    })
                    .collect(),
            ),
        );
    }
    if !input.playing.is_empty() {
        msg.set(
            "playing",
            Json::Arr(
                input
                    .playing
                    .iter()
                    .map(|&id| Json::Int(id as i64))
                    .collect(),
            ),
        );
    }
}

/// What the runner holds of every entity, so each frame sends only the
/// fields that changed: `"ents": {"ch": [{"id", changed fields...,
/// "-": [dropped keys]}], "ids": [the order, when it changed]}`. The
/// runner keeps the records and merges these in (`Runner._entities`), so
/// it sees exactly what [`state_json`] would have sent.
#[derive(Default)]
struct EntityDeltas {
    sent: HashMap<i64, EntityState>,
    ids: Vec<i64>,
}

impl EntityDeltas {
    fn frame(&mut self, entities: &[EntityState]) -> Json {
        let mut changed = Vec::new();
        let mut order_changed = entities.len() != self.ids.len();
        for (i, e) in entities.iter().enumerate() {
            #[allow(clippy::cast_possible_wrap)]
            let id = e.id as i64;
            order_changed |= self.ids.get(i) != Some(&id);
            match self.sent.get_mut(&id) {
                Some(old) if old == e => {}
                Some(old) => {
                    changed.push(
                        moved_delta(old, e)
                            .unwrap_or_else(|| json_delta(&state_json(old), state_json(e))),
                    );
                    old.clone_from(e);
                }
                None => {
                    changed.push(state_json(e));
                    self.sent.insert(id, e.clone());
                }
            }
        }
        let mut out = Json::obj([("ch", Json::Arr(changed))]);
        if order_changed {
            #[allow(clippy::cast_possible_wrap)]
            let ids: Vec<i64> = entities.iter().map(|e| e.id as i64).collect();
            let alive: HashSet<i64> = ids.iter().copied().collect();
            self.sent.retain(|id, _| alive.contains(id));
            out.set(
                "ids",
                Json::Arr(ids.iter().map(|&id| Json::Int(id)).collect()),
            );
            self.ids = ids;
        }
        out
    }
}

/// The record fields of `new` that differ from `old`'s (both
/// [`state_json`] objects), with `"-"` listing the keys it dropped.
fn json_delta(old: &Json, new: Json) -> Json {
    let (Json::Obj(old), Json::Obj(new)) = (old, new) else {
        return Json::Null;
    };
    let dropped: Vec<Json> = old
        .iter()
        .filter(|(k, _)| !new.iter().any(|(key, _)| key == k))
        .map(|(k, _)| Json::from(k.as_str()))
        .collect();
    let mut delta: Vec<(String, Json)> = new
        .into_iter()
        .filter(|(key, value)| {
            key == "id" || old.iter().find(|(k, _)| k == key).map(|(_, v)| v) != Some(value)
        })
        .collect();
    if !dropped.is_empty() {
        delta.push(("-".to_string(), Json::Arr(dropped)));
    }
    Json::Obj(delta)
}

/// The quick delta for an entity that only moved: when nothing but the
/// fields that change from frame to frame (place, velocities, grounding,
/// attributes, what it stands on) differs, those fields alone, written as
/// [`state_json`] writes them; `None` when anything else changed. Lists
/// every field, so a new one can't be missed.
#[allow(clippy::float_cmp)] // exactly: any change at all must reach the runner
fn moved_delta(old: &EntityState, new: &EntityState) -> Option<Json> {
    let EntityState {
        id,
        name,
        script,
        position,
        rotation,
        scale,
        velocity,
        body_velocity,
        grounded,
        attributes,
        camera,
        has_audio,
        anim,
        joint,
        zone,
        motor,
        hit_volume,
        vehicle,
        push,
        launch,
        ground,
        attached,
        nav,
        rag,
        spr,
        vid,
        net,
        hidden,
        unsolid,
        time_scale,
    } = new;
    let same = *id == old.id
        && *name == old.name
        && *script == old.script
        && *camera == old.camera
        && *has_audio == old.has_audio
        && *anim == old.anim
        && *joint == old.joint
        && *zone == old.zone
        && *motor == old.motor
        && *hit_volume == old.hit_volume
        && *vehicle == old.vehicle
        && *push == old.push
        && *launch == old.launch
        && *attached == old.attached
        && *nav == old.nav
        && *rag == old.rag
        && *spr == old.spr
        && *vid == old.vid
        && *net == old.net
        && *hidden == old.hidden
        && *unsolid == old.unsolid
        && *time_scale == old.time_scale;
    if !same {
        return None;
    }
    #[allow(clippy::cast_possible_wrap)]
    let mut delta = vec![("id".to_string(), Json::Int(*id as i64))];
    let mut dropped = Vec::new();
    let mut field = |key: &str, value: Option<Json>| match value {
        Some(v) => delta.push((key.to_string(), v)),
        None => dropped.push(Json::from(key)),
    };
    if *position != old.position {
        field("p", Some(Json::floats(position)));
    }
    if *rotation != old.rotation {
        field("r", Some(Json::floats(rotation)));
    }
    if *scale != old.scale {
        field("s", Some(Json::floats(scale)));
    }
    if *grounded != old.grounded {
        field("g", Some(Json::Bool(*grounded)));
    }
    if *attributes != old.attributes {
        field("attrs", Some(attrs_json(attributes)));
    }
    if *velocity != old.velocity {
        field("v", velocity.as_ref().map(|v| Json::floats(v)));
    }
    if *body_velocity != old.body_velocity {
        field("bv", body_velocity.as_ref().map(|v| Json::floats(v)));
    }
    if *ground != old.ground {
        #[allow(clippy::cast_possible_wrap)] // entity ids are small
        field("gnd", ground.map(|g| Json::Int(g as i64)));
    }
    if !dropped.is_empty() {
        delta.push(("-".to_string(), Json::Arr(dropped)));
    }
    Some(Json::Obj(delta))
}

fn attrs_json(attributes: &BTreeMap<String, AttributeValue>) -> Json {
    Json::Obj(
        attributes
            .iter()
            .map(|(k, v)| (k.clone(), attr_json(v)))
            .collect(),
    )
}

/// Swaps the message's full `"cols"` for the rows that changed since the
/// last frame, `"colsd": [count, [[index, row], ...]]`, when most didn't
/// (a scene's level stands still; its characters move). `sent` is what the
/// runner holds.
fn cols_delta(msg: &mut Json, sent: &mut Vec<Json>) {
    let Json::Obj(pairs) = msg else {
        return;
    };
    let cols = match pairs.iter().position(|(k, _)| k == "cols") {
        Some(at) => match pairs.remove(at).1 {
            Json::Arr(rows) => rows,
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    let changed: Vec<usize> = (0..cols.len())
        .filter(|&i| sent.get(i) != Some(&cols[i]))
        .collect();
    if cols.is_empty() || sent.is_empty() || changed.len() * 2 > cols.len() {
        if !cols.is_empty() {
            pairs.push(("cols".to_string(), Json::Arr(cols.clone())));
        }
    } else {
        #[allow(clippy::cast_possible_wrap)]
        let rows = changed
            .iter()
            .map(|&i| Json::Arr(vec![Json::Int(i as i64), cols[i].clone()]))
            .collect();
        #[allow(clippy::cast_possible_wrap)]
        let count = Json::Int(cols.len() as i64);
        pairs.push(("colsd".to_string(), Json::Arr(vec![count, Json::Arr(rows)])));
    }
    *sent = cols;
}

fn state_json(e: &EntityState) -> Json {
    #[allow(clippy::cast_possible_wrap)]
    let mut obj = Json::obj([
        ("id", Json::Int(e.id as i64)),
        ("name", Json::from(e.name.as_str())),
        ("p", Json::floats(&e.position)),
        ("r", Json::floats(&e.rotation)),
        ("s", Json::floats(&e.scale)),
        ("g", Json::Bool(e.grounded)),
        ("attrs", attrs_json(&e.attributes)),
    ]);
    if let Some(v) = e.velocity {
        obj.set("v", Json::floats(&v));
    }
    if let Some(v) = e.body_velocity {
        obj.set("bv", Json::floats(&v));
    }
    if let Some(c) = e.camera {
        obj.set("cam", Json::floats(&c));
    }
    if let Some(script) = &e.script {
        obj.set("script", Json::from(script.display().to_string()));
    }
    if e.has_audio {
        obj.set("snd", Json::Bool(true));
    }
    if let Some((to, bone)) = &e.attached {
        obj.set(
            "att",
            Json::Arr(vec![Json::from(to.as_str()), Json::from(bone.as_str())]),
        );
    }
    if let Some(a) = &e.anim {
        obj.set("anim", anim_json(a));
    }
    if let Some((joint, state)) = &e.joint {
        obj.set("joint", joint_json(joint, state));
    }
    if let Some(z) = &e.zone {
        obj.set(
            "zone",
            Json::obj([
                ("kind", Json::from(z.kind.name())),
                ("dir", Json::floats(&z.local_direction().to_array())),
                ("str", Json::Float(f64::from(z.strength))),
                ("fall", Json::from(z.falloff.name())),
                ("on", Json::Bool(z.enabled)),
            ]),
        );
    }
    if let Some(m) = &e.motor {
        obj.set("mot", motor_json(m));
    }
    if let Some(hv) = &e.hit_volume {
        obj.set("hv", hit_volume_json(hv));
    }
    if let Some((v, st)) = &e.vehicle {
        obj.set("veh", vehicle_json(v, st));
    }
    if e.push.iter().any(|v| v.abs() > 0.0) {
        obj.set("push", Json::floats(&e.push));
    }
    if let Some(l) = &e.launch {
        obj.set("launch", Json::floats(l));
    }
    if let Some(g) = e.ground {
        #[allow(clippy::cast_possible_wrap)] // entity ids are small
        obj.set("gnd", Json::Int(g as i64));
    }
    if let Some(agent) = &e.nav {
        obj.set("nav", nav_state_json(agent));
    }
    if let Some(rag) = &e.rag {
        obj.set("rag", rag_state_json(rag));
    }
    if let Some(spr) = &e.spr {
        obj.set("spr", spr_state_json(spr));
    }
    if let Some(vid) = &e.vid {
        obj.set("vid", vid_state_json(vid));
    }
    if let Some(net) = &e.net {
        obj.set("net", net_state_json(net));
    }
    if e.hidden {
        obj.set("hid", Json::Bool(true));
    }
    if e.unsolid {
        obj.set("sol", Json::Bool(false));
    }
    if let Some(scale) = e.time_scale {
        obj.set("ts", Json::Float(f64::from(scale)));
    }
    obj
}

/// A copied entity's identity: `[id, owner, authority, mine, velocity,
/// relevant]` (see the script API's `EntityNet`).
fn net_state_json(n: &automata_core::NetIdentity) -> Json {
    Json::Arr(vec![
        Json::Int(i64::from(n.id)),
        Json::Int(i64::try_from(n.owner).unwrap_or(i64::MAX)),
        n.authority.name().into(),
        n.mine.into(),
        n.velocity.map_or(Json::Null, |v| {
            Json::Arr(v.iter().map(|&x| f64::from(x).into()).collect())
        }),
        n.relevant.into(),
    ])
}

/// A Video Player's state: `{"clip", "target", "state"}`, `state` being
/// null before it's played or `{"playing", "paused", "finished",
/// "skipped", "time", "duration"}` (see the script API's `EntityVideo`).
fn vid_state_json(v: &VideoView) -> Json {
    let state = v.state.map_or(Json::Null, |s| {
        Json::obj([
            ("playing", Json::Bool(s.playing())),
            ("paused", Json::Bool(s.paused())),
            ("finished", Json::Bool(s.finished())),
            ("skipped", Json::Bool(s.skipped())),
            ("time", Json::Float(s.time)),
            ("duration", Json::Float(s.duration)),
        ])
    });
    Json::obj([
        ("clip", Json::from(v.clip.as_str())),
        ("target", Json::from(v.target.name())),
        ("state", state),
    ])
}

/// A script's video requests: `[["play"], ["seek", 1.5], …]`; unknown or
/// malformed ones are dropped.
fn parse_vid(v: &Json) -> Vec<VideoWrite> {
    let Some(ops) = v.as_arr() else {
        return Vec::new();
    };
    ops.iter()
        .filter_map(|op| {
            let op = op.as_arr()?;
            Some(match op.first()?.as_str()? {
                "play" => VideoWrite::Play,
                "pause" => VideoWrite::Pause,
                "resume" => VideoWrite::Resume,
                "stop" => VideoWrite::Stop,
                "skip" => VideoWrite::Skip,
                "seek" => VideoWrite::Seek(
                    op.get(1)?
                        .as_f64()
                        .filter(|t| t.is_finite())
                        .map(|t| t.max(0.0))?,
                ),
                _ => return None,
            })
        })
        .collect()
}

/// A sprite's state: `{"clip", "frame", "done", "clips", "fx", "fy",
/// "layer", "color", "image", "size"}` (see the script API's
/// `EntitySprite`).
fn spr_state_json(s: &automata_scene::Sprite2D) -> Json {
    Json::obj([
        (
            "clip",
            if s.playing.is_empty() {
                Json::Null
            } else {
                Json::str(s.playing.as_str())
            },
        ),
        ("frame", Json::Int(i64::from(s.frame))),
        ("done", Json::Bool(s.finished)),
        (
            "clips",
            Json::Arr(s.clips.iter().map(|c| Json::str(c.name.as_str())).collect()),
        ),
        ("fx", Json::Bool(s.flip_x)),
        ("fy", Json::Bool(s.flip_y)),
        ("layer", Json::Int(i64::from(s.layer))),
        ("color", Json::floats(&s.color)),
        ("image", Json::str(s.image.as_str())),
        ("size", Json::floats(&s.size)),
    ])
}

/// `{"play": [clip, restart], "stop", "frame", "flip_x", "flip_y",
/// "color", "layer", "image", "size"}`; anything missing or malformed is
/// left alone (non-positive sizes and negative frames too).
fn parse_spr(v: &Json) -> Option<automata_scene::SpriteEdit> {
    v.as_obj()?;
    let play = v.get("play").and_then(Json::as_arr).and_then(|p| {
        let clip = p.first()?.as_str()?.to_string();
        Some((clip, p.get(1).and_then(Json::as_bool).unwrap_or(false)))
    });
    let color = v.get("color").and_then(|c| {
        c.as_floats::<4>()
            .or_else(|| c.as_floats::<3>().map(|[r, g, b]| [r, g, b, 1.0]))
            .filter(|c| c.iter().all(|x| x.is_finite()))
    });
    let size = v
        .get("size")
        .and_then(Json::as_floats::<2>)
        .filter(|s| s.iter().all(|x| x.is_finite() && *x > 0.0));
    Some(automata_scene::SpriteEdit {
        play,
        stop: matches!(v.get("stop"), Some(Json::Bool(true))),
        flip_x: v.get("flip_x").and_then(Json::as_bool),
        flip_y: v.get("flip_y").and_then(Json::as_bool),
        frame: v
            .get("frame")
            .and_then(Json::as_i64)
            .and_then(|f| u32::try_from(f).ok()),
        color,
        layer: v
            .get("layer")
            .and_then(Json::as_i64)
            .and_then(|l| i32::try_from(l).ok()),
        image: v.get("image").and_then(Json::as_str).map(str::to_string),
        size,
    })
}

/// A ragdoll's state: `{"on", "mass", "stiff", "blend", "limp", "w",
/// "rest", "hips"}` (see the script API's `EntityRagdoll`).
fn rag_state_json(s: &automata_scene::RagdollStatus) -> Json {
    let f = |v: f32| Json::Float(f64::from(v));
    Json::obj([
        ("on", Json::Bool(s.ragdoll.active)),
        ("mass", f(s.ragdoll.mass)),
        ("stiff", f(s.ragdoll.stiffness)),
        ("blend", f(s.ragdoll.blend_time)),
        ("limp", Json::Bool(s.limp)),
        ("w", f(s.weight)),
        ("rest", Json::Bool(s.resting)),
        (
            "hips",
            s.hips.map_or(Json::Null, |h| Json::floats(&h.to_array())),
        ),
    ])
}

/// `{"on", "mass", "stiffness", "blend_time", "push": [[[x, y, z], bone or
/// null], ...]}`; anything missing is left alone, non-finite pushes are
/// dropped.
fn parse_rag(v: &Json) -> Option<automata_scene::RagdollEdit> {
    v.as_obj()?;
    let pushes = v
        .get("push")
        .and_then(Json::as_arr)
        .unwrap_or_default()
        .iter()
        .filter_map(|p| {
            let p = p.as_arr()?;
            let impulse = glam::Vec3::from(p.first()?.as_floats::<3>()?);
            impulse.is_finite().then(|| automata_scene::RagdollPush {
                bone: p.get(1).and_then(Json::as_str).map(str::to_string),
                impulse,
            })
        })
        .collect();
    let finite = |key: &str| v.get(key).and_then(num).filter(|x| x.is_finite());
    Some(automata_scene::RagdollEdit {
        active: match v.get("on") {
            Some(Json::Bool(b)) => Some(*b),
            _ => None,
        },
        mass: finite("mass"),
        stiffness: finite("stiffness"),
        blend_time: finite("blend_time"),
        pushes,
    })
}

/// A Nav Agent's state: `{"spd", "stop", "hov", "t", "arr", "jmp", "vel",
/// "path"}` (see the script API's `EntityNav`).
fn nav_state_json(agent: &automata_nav::NavAgent) -> Json {
    let s = &agent.state;
    let target = match &agent.target {
        Some(automata_nav::NavTarget::Point(p)) => Json::floats(&p.to_array()),
        Some(automata_nav::NavTarget::Entity(n)) => Json::from(n.as_str()),
        None => Json::Null,
    };
    let path = s
        .path
        .get(s.next..)
        .unwrap_or_default()
        .iter()
        .map(|p| Json::floats(&p.position.to_array()))
        .collect();
    Json::obj([
        ("spd", Json::Float(f64::from(agent.speed))),
        ("stop", Json::Float(f64::from(agent.stop_distance))),
        ("hov", Json::Float(f64::from(agent.hover))),
        ("t", target),
        ("arr", Json::Bool(s.arrived)),
        ("jmp", Json::Bool(s.jumping)),
        ("vel", Json::floats(&s.velocity.to_array())),
        ("path", Json::Arr(path)),
    ])
}

/// The navigation mesh for the runner's `NavGraph`: `{"polys": [[x0, z0,
/// x1, z1, y0, dx, dz], ...], "edges": [[[to, a xyz, b xyz, link], ...],
/// ...]}`.
fn nav_json(mesh: &automata_nav::NavMesh) -> Json {
    let (polys, edges) = mesh.export();
    Json::obj([
        (
            "polys",
            Json::Arr(polys.iter().map(|p| Json::floats(p)).collect()),
        ),
        (
            "edges",
            Json::Arr(
                edges
                    .iter()
                    .map(|es| {
                        Json::Arr(
                            es.iter()
                                .map(|(to, a, b, link)| {
                                    let mut v = vec![Json::Int(i64::from(*to))];
                                    v.extend(a.to_array().map(|x| Json::Float(f64::from(x))));
                                    v.extend(b.to_array().map(|x| Json::Float(f64::from(x))));
                                    v.push(Json::Bool(*link));
                                    Json::Arr(v)
                                })
                                .collect(),
                        )
                    })
                    .collect(),
            ),
        ),
    ])
}

/// `entity.nav` changes: `{"go": point | name | null, "speed",
/// "stop_distance"}`.
fn parse_nav(v: &Json) -> Option<automata_nav::NavEdit> {
    let mut edit = automata_nav::NavEdit::default();
    if let Some(go) = v.get("go") {
        edit.target = Some(match go {
            Json::Null => None,
            Json::Str(name) => Some(automata_nav::NavTarget::Entity(name.clone())),
            other => {
                let p = other.as_floats::<3>()?;
                if !p.iter().all(|x| x.is_finite()) {
                    return None;
                }
                Some(automata_nav::NavTarget::Point(glam::Vec3::from(p)))
            }
        });
    }
    edit.speed = v.get("speed").and_then(num);
    edit.stop_distance = v.get("stop_distance").and_then(num);
    edit.hover = v.get("hover").and_then(num);
    Some(edit)
}

/// `{"kind", "to", "on", "value", "attached", "broken", "force", "motor",
/// "limits", "bf"}` (see the script API's frame model).
fn joint_json(j: &automata_physics::Joint, st: &automata_physics::JointState) -> Json {
    let f = |v: f32| Json::Float(f64::from(v));
    Json::obj([
        ("kind", Json::from(j.kind.key())),
        ("to", j.connected.as_deref().map_or(Json::Null, Json::from)),
        ("on", Json::Bool(j.enabled)),
        ("value", f(st.value)),
        ("attached", Json::Bool(st.attached)),
        ("broken", Json::Bool(st.broken)),
        ("force", f(st.force)),
        (
            "motor",
            j.motor.map_or(Json::Null, |m| {
                Json::Arr(vec![f(m.speed), m.target.map_or(Json::Null, f)])
            }),
        ),
        ("limits", j.limits.map_or(Json::Null, |l| Json::floats(&l))),
        ("bf", f(j.break_force)),
    ])
}

/// One `entity.joint` write: only the keys a script set (`"on"`,
/// `"motor"`: `[speed, target or null]` or null, `"limits"`: `[min, max]`
/// or null, `"bf"`, `"to"`: a name or null).
fn parse_joint(v: &Json) -> Option<automata_physics::JointEdit> {
    v.as_obj()?;
    let finite = |v: &Json| num(v).filter(|x| x.is_finite());
    let edit = automata_physics::JointEdit {
        enabled: v.get("on").and_then(Json::as_bool),
        motor: v.get("motor").map(|m| {
            let a = m.as_arr()?;
            Some((a.first().and_then(finite)?, a.get(1).and_then(finite)))
        }),
        limits: v.get("limits").map(Json::as_floats::<2>),
        break_force: v.get("bf").and_then(finite),
        connected: v.get("to").map(|t| t.as_str().map(str::to_string)),
    };
    (!edit.is_empty()).then_some(edit)
}

/// `{"t", "s", "b", "ctl", "n", "speed", "gnd", "steering", "wheels":
/// [{"on", "spin", "steer" (degrees), "susp"}]}`: a vehicle as scripts
/// see it (`entity.vehicle`).
fn vehicle_json(v: &automata_physics::Vehicle, st: &automata_physics::VehicleState) -> Json {
    let (t, s, b) = v.inputs();
    let f = |x: f32| Json::Float(f64::from(x));
    Json::obj([
        ("t", f(t)),
        ("s", f(s)),
        ("b", f(b)),
        ("ctl", Json::Bool(v.controls)),
        ("n", Json::Int(i64::try_from(v.wheels.len()).unwrap_or(0))),
        ("speed", f(st.speed)),
        ("gnd", Json::Bool(st.grounded)),
        ("steering", f(st.steering)),
        (
            "wheels",
            Json::Arr(
                st.wheels
                    .iter()
                    .map(|w| {
                        Json::obj([
                            ("on", Json::Bool(w.contact)),
                            ("spin", f(w.spin)),
                            ("steer", f(w.steer.to_degrees())),
                            ("susp", f(w.suspension)),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

/// One `entity.vehicle` write: only the inputs a script set (`"t"`,
/// `"s"`, `"b"`) and `"ctl"`.
fn parse_vehicle(v: &Json) -> Option<automata_physics::VehicleEdit> {
    v.as_obj()?;
    let input = |k: &str| v.get(k).and_then(num).filter(|x| x.is_finite());
    let edit = automata_physics::VehicleEdit {
        throttle: input("t"),
        steer: input("s"),
        brake: input("b"),
        controls: v.get("ctl").and_then(Json::as_bool),
    };
    (!edit.is_empty()).then_some(edit)
}

/// `{"name", "shape", "on", "n", "own", "hits"}`: a hit volume's name
/// (its own; scripts fall back to the entity's), shape kind, whether it's
/// on, activations so far, its owner's id (null: itself) and the latest
/// hits as `[seq, other id or null, point, direction, volume]`.
fn hit_volume_json(hv: &HitVolumeView) -> Json {
    #[allow(clippy::cast_possible_wrap)] // entity ids are small
    let id = |v: u64| Json::Int(v as i64);
    let hits = hv.hits.iter().map(|h| {
        Json::Arr(vec![
            Json::Int(i64::try_from(h.seq).unwrap_or(i64::MAX)),
            h.other.map_or(Json::Null, id),
            Json::floats(&h.point),
            Json::floats(&h.direction),
            Json::from(h.volume.as_str()),
        ])
    });
    Json::obj([
        ("name", Json::from(hv.volume.name.as_str())),
        ("shape", Json::from(hv.volume.shape.name())),
        ("on", Json::Bool(hv.volume.active)),
        ("n", Json::Int(i64::from(hv.activations))),
        ("own", hv.owner.map_or(Json::Null, id)),
        ("hits", Json::Arr(hits.collect())),
    ])
}

/// One `entity.hit_volume` write: `"on"` (a bool) and `"rs"` (true:
/// restart).
fn parse_hit_volume(v: &Json) -> Option<automata_physics::HitVolumeEdit> {
    v.as_obj()?;
    let edit = automata_physics::HitVolumeEdit {
        active: v.get("on").and_then(Json::as_bool),
        restart: matches!(v.get("rs"), Some(Json::Bool(true))),
    };
    (edit != automata_physics::HitVolumeEdit::default()).then_some(edit)
}

/// `{"g" grounded, "v" velocity, "w" [x, z] asked, and each setting by
/// name}`: a Character Motor as scripts read it (`entity.motor`).
fn motor_json(m: &automata_physics::CharacterMotor) -> Json {
    let (x, z) = m.wish();
    let mut out = Json::obj([
        ("g", Json::Bool(m.grounded())),
        ("v", Json::floats(&m.velocity().to_array())),
        ("w", Json::floats(&[x, z])),
    ]);
    for name in automata_physics::CharacterMotor::SETTINGS {
        out.set(
            name,
            Json::Float(f64::from(m.setting(name).unwrap_or_default())),
        );
    }
    out
}

/// One `entity.motor` write: `"mv"` [x, z], `"j"` true, `"vel"` 3 numbers,
/// `"set"` {setting: number}.
fn parse_motor(v: &Json) -> Option<automata_physics::MotorEdit> {
    v.as_obj()?;
    let settings = v
        .get("set")
        .and_then(Json::as_obj)
        .unwrap_or_default()
        .iter()
        .filter_map(|(k, x)| Some((k.clone(), num(x).filter(|n| n.is_finite())?)))
        .collect();
    let edit = automata_physics::MotorEdit {
        wish: v.get("mv").and_then(Json::as_floats::<2>),
        jump: matches!(v.get("j"), Some(Json::Bool(true))),
        velocity: v
            .get("vel")
            .and_then(Json::as_floats::<3>)
            .map(glam::Vec3::from_array),
        settings,
    };
    (!edit.is_empty()).then_some(edit)
}

/// One `entity.zone` write: only the keys a script set (`"on"`, `"str"`,
/// `"dir"`: 3 numbers).
fn parse_zone(v: &Json) -> Option<automata_physics::ZoneEdit> {
    v.as_obj()?;
    let edit = automata_physics::ZoneEdit {
        enabled: v.get("on").and_then(Json::as_bool),
        strength: v.get("str").and_then(num).filter(|x| x.is_finite()),
        direction: v.get("dir").and_then(Json::as_floats::<3>),
    };
    (edit != automata_physics::ZoneEdit::default()).then_some(edit)
}

/// `{"clip", "time", "len", "playing", "speed", "loop", "clips", "lens",
/// "springs", "rm", "ev"}`, plus with an animation graph `"graph"` (its
/// path), `"gl"` (layers: `[name, state, time, from or null, fade,
/// weight, [states]]`) and `"gp"` (parameters: `[name, kind, value]`).
/// See the script API's frame model.
fn anim_json(a: &automata_scene::AnimationState) -> Json {
    let events = a.events.iter().map(|e| {
        let seq = Json::Int(i64::try_from(e.seq).unwrap_or(i64::MAX));
        Json::Arr(vec![
            seq,
            Json::from(e.clip.as_str()),
            Json::from(e.name.as_str()),
        ])
    });
    let mut out = Json::obj([
        ("clip", a.clip.as_deref().map_or(Json::Null, Json::from)),
        ("time", Json::Float(f64::from(a.time))),
        ("len", Json::Float(f64::from(a.duration))),
        ("playing", Json::Bool(a.playing)),
        ("speed", Json::Float(f64::from(a.speed))),
        ("loop", Json::Bool(a.looping)),
        (
            "clips",
            Json::Arr(a.clips.iter().map(|c| Json::from(c.as_str())).collect()),
        ),
        ("lens", Json::floats(&a.lengths)),
        ("springs", Json::Bool(a.springs)),
        ("rm", Json::Bool(a.root_motion)),
        // The latest events passed: [seq, clip, name], oldest first.
        ("ev", Json::Arr(events.collect())),
        // Inverse kinematics: feet on the ground, the head looking, the
        // bones reaching.
        ("fik", Json::Bool(a.foot_ik)),
        ("look", Json::Bool(a.looking)),
        (
            "reach",
            Json::Arr(a.reaching.iter().map(|b| Json::from(b.as_str())).collect()),
        ),
    ]);
    if let (Some(path), Some(graph)) = (&a.graph_path, &a.graph) {
        out.set("graph", Json::from(path.as_str()));
        out.set("gl", graph_layers_json(graph));
        let params = graph.params.iter().map(|p| {
            Json::Arr(vec![
                Json::from(p.name.as_str()),
                Json::from(p.kind),
                Json::Float(f64::from(p.value)),
            ])
        });
        out.set("gp", Json::Arr(params.collect()));
    }
    out
}

/// A graph's layers for the script API: `[name, state, time, from or
/// null, fade, weight, [states]]` each.
fn graph_layers_json(graph: &automata_scene::GraphState) -> Json {
    let layers = graph.layers.iter().map(|l| {
        Json::Arr(vec![
            Json::from(l.name.as_str()),
            Json::from(l.state.as_str()),
            Json::Float(f64::from(l.time)),
            l.from.as_deref().map_or(Json::Null, Json::from),
            Json::Float(f64::from(l.fade)),
            Json::Float(f64::from(l.weight)),
            Json::Arr(l.states.iter().map(|s| Json::from(s.as_str())).collect()),
        ])
    });
    Json::Arr(layers.collect())
}

/// One `entity.animation` request: `["play", clip, loop, fade, speed or
/// null, restart]`, `["stop", fade]`, `["seek", t]`, `["speed", s]`,
/// `["reset_springs"]`, `["root_motion", on]`, or for animation graphs
/// `["graph", path]`, `["set", name, value]`, `["trigger", name]`,
/// `["reset_trigger", name]`, `["layer_weight", layer, weight]` and
/// `["play_state", layer, state, fade]`, and for inverse kinematics
/// `["look_at", target, weight]`, `["reach", bone, target, weight]` and
/// `["foot_ik", on]`, a target being null (stop), an entity's name or a
/// point `[x, y, z]`.
fn parse_anim(v: &Json) -> Option<automata_scene::AnimationCommand> {
    use automata_scene::{AnimationCommand as C, PlayOptions};
    let a = v.as_arr()?;
    let n = |i: usize| a.get(i).and_then(num).filter(|x| x.is_finite());
    let text = |i: usize| a.get(i).and_then(Json::as_str).map(str::to_string);
    Some(match a.first()?.as_str()? {
        "play" => C::Play {
            clip: a.get(1)?.as_str()?.to_string(),
            options: PlayOptions {
                looping: a.get(2).and_then(Json::as_bool).unwrap_or(true),
                fade: n(3).unwrap_or(0.0).max(0.0),
                speed: n(4),
                restart: a.get(5).and_then(Json::as_bool).unwrap_or(false),
            },
        },
        "stop" => C::Stop(n(1).unwrap_or(0.0).max(0.0)),
        "seek" => C::Seek(n(1)?),
        "speed" => C::Speed(n(1)?),
        "reset_springs" => C::ResetSprings,
        "root_motion" => C::RootMotion(a.get(1)?.as_bool()?),
        "graph" => C::Graph(text(1)?),
        "set" => C::Set(
            text(1)?,
            match a.get(2)? {
                Json::Bool(b) => f32::from(u8::from(*b)),
                _ => n(2)?,
            },
        ),
        "trigger" => C::Trigger(text(1)?),
        "reset_trigger" => C::ResetTrigger(text(1)?),
        "layer_weight" => C::LayerWeight(text(1)?, n(2)?),
        "play_state" => C::PlayState {
            layer: text(1)?,
            state: text(2)?,
            fade: n(3).unwrap_or(0.0).max(0.0),
        },
        "look_at" => C::LookAt {
            target: ik_target(a.get(1)?)?,
            weight: n(2).unwrap_or(1.0).clamp(0.0, 1.0),
        },
        "reach" => C::Reach {
            bone: text(1)?,
            target: ik_target(a.get(2)?)?,
            weight: n(3).unwrap_or(1.0).clamp(0.0, 1.0),
        },
        "foot_ik" => C::FootIk(a.get(1)?.as_bool()?),
        _ => return None,
    })
}

/// An IK target on the wire: `Some(None)` for null (stop), else an
/// entity's name or a point; `None` when it's neither.
#[allow(clippy::option_option)]
fn ik_target(v: &Json) -> Option<Option<automata_scene::ik::IkTarget>> {
    use automata_scene::ik::IkTarget;
    match v {
        Json::Null => Some(None),
        Json::Str(name) => Some(Some(IkTarget::Entity(name.clone()))),
        _ => v
            .as_floats::<3>()
            .filter(|p| p.iter().all(|x| x.is_finite()))
            .map(|p| Some(IkTarget::Point(glam::Vec3::from(p)))),
    }
}

/// `entity.attach`: `[to, bone, position, rotation, scale]`, or `false`
/// to detach.
fn parse_attach(v: &Json) -> Option<AttachWrite> {
    if matches!(v, Json::Bool(false) | Json::Null) {
        return Some(AttachWrite::Detach);
    }
    let a = v.as_arr()?;
    let finite = |f: [f32; 3]| f.iter().all(|x| x.is_finite()).then_some(f);
    let three = |i: usize, or: [f32; 3]| match a.get(i) {
        None => Some(or),
        Some(j) => j.as_floats::<3>().and_then(finite),
    };
    Some(AttachWrite::To {
        to: a.first()?.as_str()?.to_string(),
        bone: a
            .get(1)
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_string(),
        offset: TransformData {
            position: three(2, [0.0; 3])?,
            rotation_euler: three(3, [0.0; 3])?,
            scale: three(4, [1.0; 3])?,
        },
    })
}

fn parse_write(w: &Json) -> Option<EntityWrite> {
    let id = u64::try_from(w.get("id")?.as_i64()?).ok()?;
    Some(EntityWrite {
        id,
        position: w.get("p").and_then(Json::as_floats::<3>),
        rotation: w.get("r").and_then(Json::as_floats::<3>),
        scale: w.get("s").and_then(Json::as_floats::<3>),
        velocity: w.get("v").and_then(Json::as_floats::<3>),
        camera: w.get("cam").and_then(Json::as_floats::<7>),
        attributes: w.get("attrs").and_then(Json::as_obj).map(|pairs| {
            pairs
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), attr_from_json(v)?)))
                .collect()
        }),
        audio: match w.get("audio").and_then(Json::as_str) {
            Some("play") => Some(AudioWrite::Play),
            Some("stop") => Some(AudioWrite::Stop),
            _ => None,
        },
        anim: w
            .get("anim")
            .and_then(Json::as_arr)
            .unwrap_or_default()
            .iter()
            .filter_map(parse_anim)
            .collect(),
        joint: w.get("joint").and_then(parse_joint),
        zone: w.get("zone").and_then(parse_zone),
        motor: w.get("mot").and_then(parse_motor),
        hit_volume: w.get("hv").and_then(parse_hit_volume),
        vehicle: w.get("veh").and_then(parse_vehicle),
        attach: w.get("att").and_then(parse_attach),
        nav: w.get("nav").and_then(parse_nav),
        rag: w.get("rag").and_then(parse_rag),
        spr: w.get("spr").and_then(parse_spr),
        vid: w.get("vid").map(parse_vid).unwrap_or_default(),
        drop: w
            .get("drop")
            .and_then(num)
            .filter(|s| s.is_finite() && *s > 0.0),
        hidden: w.get("hid").and_then(Json::as_bool),
        solid: w.get("sol").and_then(Json::as_bool),
        time_scale: w.get("ts").and_then(|v| match v {
            Json::Null => Some(None),
            v => v
                .as_f64()
                .map(|x| x as f32)
                .filter(|x| x.is_finite() && *x >= 0.0)
                .map(|x| Some(x.min(automata_scene::MAX_TIME_SCALE))),
        }),
        despawn: matches!(w.get("despawn"), Some(Json::Bool(true))),
    })
}

/// A HUD colour: `[r, g, b, a]`, or `[r, g, b]` (opaque).
fn rgba(v: &Json) -> Option<[f32; 4]> {
    v.as_floats::<4>()
        .or_else(|| v.as_floats::<3>().map(|[r, g, b]| [r, g, b, 1.0]))
}

#[allow(clippy::cast_possible_truncation)]
fn num(v: &Json) -> Option<f32> {
    match v {
        Json::Int(i) => Some(*i as f32),
        Json::Float(f) => Some(*f as f32),
        _ => None,
    }
}

fn parse_sound(v: &Json) -> Option<OneShot> {
    let a = v.as_arr()?;
    Some(OneShot {
        path: a.first()?.as_str()?.to_string(),
        volume: a.get(1).and_then(num).unwrap_or(1.0).max(0.0),
        pitch: a.get(2).and_then(num).unwrap_or(1.0).clamp(0.01, 16.0),
        position: a.get(3).and_then(Json::as_floats::<3>),
    })
}

/// `[x, y, z, strength]`.
fn parse_splash(v: &Json) -> Option<([f32; 3], f32)> {
    let a = v.as_arr()?;
    let n = |i: usize| a.get(i).and_then(num).filter(|v| v.is_finite());
    Some(([n(0)?, n(1)?, n(2)?], n(3)?.clamp(0.0, 10.0)))
}

/// `{"e": preset or null, "f": {field: value}, "p": [x, y, z], "d": [x, y, z] or null, "n": count or null}`.
/// Unknown presets or bad fields drop the burst.
/// A script's particle field value: arrays of numbers are `Numbers`,
/// other arrays `List`s (curve keys, sub-emitters), objects `Map`s.
fn particle_field(value: &Json) -> automata_scene::ParticleField {
    use automata_scene::ParticleField;
    match value {
        Json::Bool(b) => ParticleField::Bool(*b),
        Json::Str(s) => ParticleField::Text(s.clone()),
        Json::Null => ParticleField::Text(String::new()),
        Json::Int(_) | Json::Float(_) => ParticleField::Number(num(value).unwrap_or(f32::NAN)),
        Json::Arr(items) => match items.iter().map(num).collect::<Option<Vec<_>>>() {
            Some(numbers) => ParticleField::Numbers(numbers),
            None => ParticleField::List(items.iter().map(particle_field).collect()),
        },
        Json::Obj(pairs) => ParticleField::Map(
            pairs
                .iter()
                .map(|(k, v)| (k.clone(), particle_field(v)))
                .collect(),
        ),
    }
}

fn parse_burst(v: &Json) -> Option<BurstRequest> {
    use automata_scene::ParticleEmitter;
    let mut emitter = match v.get("e").and_then(Json::as_str) {
        // A preset or a `.particles` file (the script sends its full path).
        Some(name) => ParticleEmitter::effect(name).ok()?,
        None => ParticleEmitter::default(),
    };
    for (key, value) in v.get("f").and_then(Json::as_obj).unwrap_or_default() {
        emitter.set_field(key, &particle_field(value)).ok()?;
    }
    let finite = |a: [f32; 3]| a.iter().all(|x| x.is_finite()).then_some(a);
    Some(BurstRequest {
        emitter,
        position: finite(v.get("p")?.as_floats::<3>()?)?,
        direction: v.get("d").and_then(Json::as_floats::<3>).and_then(finite),
        count: v
            .get("n")
            .and_then(Json::as_i64)
            .map(|n| u32::try_from(n.clamp(0, 100_000)).unwrap_or(0)),
    })
}

/// `[entity id, count]`.
fn parse_spawn(v: &Json) -> Option<SpawnRequest> {
    let text = |k: &str| v.get(k).and_then(Json::as_str).map(str::to_string);
    Some(SpawnRequest {
        id: v.get("id")?.as_i64()?,
        prefab: text("prefab")?,
        position: v.get("p").and_then(Json::as_floats::<3>),
        rotation: v.get("r").and_then(Json::as_floats::<3>),
        scale: v.get("s").and_then(Json::as_floats::<3>),
        name: text("name"),
        attributes: v
            .get("attrs")
            .and_then(Json::as_obj)
            .unwrap_or_default()
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), attr_from_json(v)?)))
            .collect(),
        owner: v
            .get("owner")
            .and_then(Json::as_i64)
            .and_then(|o| u64::try_from(o).ok())
            .filter(|&o| o > 0),
    })
}

fn parse_emit(v: &Json) -> Option<(u64, u32)> {
    let a = v.as_arr()?;
    let id = u64::try_from(a.first()?.as_i64()?).ok()?;
    let n = u32::try_from(a.get(1)?.as_i64()?.clamp(0, 100_000)).ok()?;
    Some((id, n))
}

fn parse_hud(v: &Json) -> Option<HudItem> {
    let field = |k: &str| v.get(k).and_then(num);
    let kind = match v.get("k")?.as_str()? {
        "img" => HudKind::Image(v.get("path")?.as_str()?.to_string()),
        "rect" => HudKind::Rect,
        "quads" => HudKind::Quads(
            v.get("q")?
                .as_arr()?
                .iter()
                .map(num)
                .collect::<Option<Vec<f32>>>()
                .filter(|q| q.len() % 8 == 0)?,
        ),
        "shape" => HudKind::Shape(Box::new(automata_assets::hud_shape::HudShape::from_json(
            v,
        )?)),
        "text" => HudKind::Text {
            text: v.get("text")?.as_str()?.to_string(),
            size: field("size").unwrap_or(24.0),
            align: v
                .get("align")
                .and_then(Json::as_str)
                .and_then(automata_renderer::TextAlign::parse)
                .unwrap_or_default(),
            shadow: v.get("shadow").and_then(rgba),
            outline: v.get("outline").and_then(rgba),
            font: v.get("font").and_then(Json::as_str).map(str::to_string),
            fallback: v.get("fallback").and_then(Json::as_str).map(str::to_string),
        },
        _ => return None,
    };
    Some(HudItem {
        kind,
        x: field("x")?,
        y: field("y")?,
        size: field("w").zip(field("h")).map(|(w, h)| [w, h]),
        own_scale: field("s").filter(|s| *s > 0.0).unwrap_or(1.0),
        color: v.get("c").and_then(rgba).unwrap_or([1.0; 4]),
        rotation: field("rot").unwrap_or(0.0),
        style: automata_renderer::ImageStyle {
            fit: v
                .get("fit")
                .and_then(Json::as_str)
                .and_then(automata_renderer::ImageFit::parse)
                .unwrap_or_default(),
            region: v.get("region").and_then(Json::as_floats::<4>),
            slice: v
                .get("slice")
                .and_then(Json::as_floats::<4>)
                .unwrap_or([0.0; 4]),
            pixel: field("px")
                .or_else(|| field("s"))
                .filter(|s| *s > 0.0)
                .unwrap_or(1.0),
        },
        clip: v.get("clip").and_then(Json::as_floats::<4>),
        turn: v.get("turn").and_then(Json::as_floats::<3>),
        warp: v.get("warp").and_then(Json::as_floats::<9>),
    })
}

/// Parses one runner line (`None` for anything that isn't a message).
#[must_use]
pub fn parse_msg(line: &str) -> Option<BridgeMsg> {
    let v = Json::parse(line).ok()?;
    let text = |key: &str| {
        v.get(key)
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_string()
    };
    Some(match v.get("op")?.as_str()? {
        "ready" => BridgeMsg::Ready {
            python: text("python"),
        },
        "log" => BridgeMsg::Log {
            level: text("level"),
            msg: text("msg"),
        },
        "error" => BridgeMsg::Error {
            msg: text("msg"),
            file: PathBuf::from(text("file")),
            line: v
                .get("line")
                .and_then(Json::as_i64)
                .and_then(|l| u32::try_from(l).ok())
                .unwrap_or(0),
            traceback: text("traceback"),
        },
        "reloaded" => BridgeMsg::Reloaded(PathBuf::from(text("file"))),
        "frame" => {
            let list = |key: &str| v.get(key).and_then(Json::as_arr).unwrap_or_default();
            BridgeMsg::Frame(FrameReply {
                spawns: list("spawns").iter().filter_map(parse_spawn).collect(),
                writes: list("writes").iter().filter_map(parse_write).collect(),
                sounds: list("sounds").iter().filter_map(parse_sound).collect(),
                hud: list("hud").iter().filter_map(parse_hud).collect(),
                splashes: list("splashes").iter().filter_map(parse_splash).collect(),
                bursts: list("bursts").iter().filter_map(parse_burst).collect(),
                emits: list("emits").iter().filter_map(parse_emit).collect(),
                lock: match v.get("lock") {
                    Some(Json::Bool(b)) => Some(*b),
                    _ => None,
                },
                pictures: list("pictures")
                    .iter()
                    .filter_map(|p| p.as_str().map(PathBuf::from))
                    .collect(),
                #[allow(clippy::cast_possible_truncation)]
                script_ms: v.get("ms").and_then(Json::as_f64).map(|ms| ms as f32),
                settings: parse_settings(v.get("settings")),
                net: list("net")
                    .iter()
                    .filter_map(crate::net::parse_op)
                    .collect(),
                physics_debug: v.get("physics_debug").and_then(Json::as_bool),
                snapshots: Box::new(parse_snapshot_ops(v.get("snap"))),
                run: v.get("run").and_then(RunTick::parse),
                restart: v.get("restart").and_then(Json::as_bool).unwrap_or(false),
                replay: v.get("replay").map(|r| Box::new(ReplayStatus::parse(r))),
                cutscene: list("cut")
                    .iter()
                    .filter_map(parse_cutscene_request)
                    .collect(),
                weather: list("wx")
                    .iter()
                    .filter_map(parse_weather_request)
                    .collect(),
                world: list("wd").iter().filter_map(WorldRequest::parse).collect(),
                clock: list("clock").iter().filter_map(ClockOp::parse).collect(),
                projectiles: list("pj").iter().filter_map(ProjectileOp::parse).collect(),
                bodies: list("bodies").iter().filter_map(BodyOp::parse).collect(),
            })
        }
        "bye" => BridgeMsg::Bye,
        _ => return None,
    })
}

/// Gamepad buttons and the script key names they press (`ctx.input`'s
/// `"pad_*"` keys, the same in `run_scene` and exports).
const PAD_BUTTONS: &[(automata_input::GamepadButton, &str)] = {
    use automata_input::GamepadButton as B;
    &[
        (B::South, "pad_south"),
        (B::East, "pad_east"),
        (B::West, "pad_west"),
        (B::North, "pad_north"),
        (B::DPadUp, "pad_up"),
        (B::DPadDown, "pad_down"),
        (B::DPadLeft, "pad_left"),
        (B::DPadRight, "pad_right"),
        (B::Start, "pad_start"),
        (B::Select, "pad_select"),
        (B::LeftTrigger, "pad_lb"),
        (B::RightTrigger, "pad_rb"),
        (B::LeftTrigger2, "pad_lt"),
        (B::RightTrigger2, "pad_rt"),
        (B::LeftThumb, "pad_l3"),
        (B::RightThumb, "pad_r3"),
    ]
};

/// The `"pad_*"` keys one gamepad holds: its buttons, with the left
/// stick pushed past halfway counting as the d-pad (`+y` is up).
pub fn pad_keys(
    pressed: impl Fn(automata_input::GamepadButton) -> bool,
    stick: (f32, f32),
    out: &mut Vec<&'static str>,
) {
    for &(button, name) in PAD_BUTTONS {
        if pressed(button) {
            out.push(name);
        }
    }
    let (x, y) = stick;
    for (on, name) in [
        (x < -0.5, "pad_left"),
        (x > 0.5, "pad_right"),
        (y > 0.5, "pad_up"),
        (y < -0.5, "pad_down"),
    ] {
        if on {
            out.push(name);
        }
    }
}

/// The `"pad_*"` keys held on any connected gamepad, sorted, no repeats.
#[must_use]
pub fn held_pad_keys(pads: &automata_input::Gamepads) -> Vec<&'static str> {
    let mut out = Vec::new();
    for id in pads.connected_ids() {
        pad_keys(|b| pads.pressed(id, b), pads.left_stick(id), &mut out);
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The Python key name (`"a"`, `"space"`, `"arrow_left"` …) of a physical
/// key: the engine's own table (`automata_input::KeyCode::name`), so Play
/// knows the same keys as `run_scene` and exported games.
#[must_use]
pub fn key_name(code: winit::keyboard::KeyCode) -> Option<&'static str> {
    automata_core::winit_input::key_code(code).map(automata_input::KeyCode::name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the runner does with `"ents"` (`Runner._entities`): keeps the
    /// records, merges each delta in, drops keys under `"-"`.
    fn merge_ents(
        records: &mut HashMap<i64, Json>,
        order: &mut Vec<i64>,
        ents: &Json,
    ) -> Vec<Json> {
        for d in ents.get("ch").and_then(Json::as_arr).unwrap_or_default() {
            let id = d.get("id").and_then(Json::as_i64).unwrap();
            let rec = records.entry(id).or_insert_with(|| Json::Obj(Vec::new()));
            for (k, v) in d.as_obj().unwrap() {
                if k == "-" {
                    for gone in v.as_arr().unwrap() {
                        if let Json::Obj(pairs) = rec {
                            pairs.retain(|(key, _)| Some(key.as_str()) != gone.as_str());
                        }
                    }
                } else {
                    rec.set(k, v.clone());
                }
            }
        }
        if let Some(ids) = ents.get("ids").and_then(Json::as_arr) {
            *order = ids.iter().filter_map(Json::as_i64).collect();
            records.retain(|id, _| order.contains(id));
        }
        order.iter().map(|id| records[id].clone()).collect()
    }

    fn sorted(record: &Json) -> Vec<(String, Json)> {
        let mut pairs = record.as_obj().unwrap().to_vec();
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        pairs
    }

    #[test]
    fn entity_deltas_rebuild_exactly_what_full_records_say() {
        let a = EntityState {
            id: 1,
            name: "A".into(),
            position: [1.0, 2.0, 3.0],
            ..EntityState::default()
        };
        let b = EntityState {
            id: 2,
            name: "B".into(),
            velocity: Some([0.0; 3]),
            script: Some("/game/walk.py".into()),
            ..EntityState::default()
        };
        let mut frames = vec![vec![a.clone(), b.clone()]];
        let mut f = frames[0].clone();
        f[0].position[0] = 5.0; // moved
        f[1].velocity = Some([1.0, 0.0, 0.0]);
        f[1].ground = Some(1);
        frames.push(f.clone());
        frames.push(f.clone()); // nothing changed
        f[1].velocity = None; // a field dropped
        f[1].ground = None;
        f[0].attributes.insert("hp".into(), AttributeValue::Int(3));
        frames.push(f.clone());
        f[0].name = "Renamed".into(); // something besides moving
        f[0].hidden = true;
        f[0].body_velocity = Some([0.0, -1.0, 0.0]);
        frames.push(f.clone());
        f.push(EntityState {
            id: 7,
            name: "New".into(),
            ..EntityState::default()
        });
        frames.push(f.clone());
        f.swap(0, 2); // reordered
        frames.push(f.clone());
        f.remove(1); // one gone
        f[0].scale = [2.0; 3];
        frames.push(f.clone());
        f[0].hidden = false;
        frames.push(f.clone());

        let mut deltas = EntityDeltas::default();
        let (mut records, mut order) = (HashMap::new(), Vec::new());
        let mut sizes = Vec::new();
        for states in &frames {
            let ents = deltas.frame(states);
            sizes.push(
                ents.get("ch")
                    .and_then(Json::as_arr)
                    .map_or(0, <[Json]>::len),
            );
            let got = merge_ents(&mut records, &mut order, &ents);
            let want: Vec<Json> = states.iter().map(state_json).collect();
            assert_eq!(got.len(), want.len());
            for (g, w) in got.iter().zip(&want) {
                assert_eq!(sorted(g), sorted(w));
            }
        }
        assert_eq!(sizes[2], 0, "an unchanged frame sends no entities");
    }

    #[test]
    fn collider_rows_go_as_changes_when_most_stand_still() {
        let row =
            |id: i64, x: f64| Json::Arr(vec![Json::Int(id), Json::from("ball"), Json::Float(x)]);
        let mut sent = Vec::new();
        let mut held: Vec<Json> = Vec::new();
        let frames: Vec<Vec<Json>> = vec![
            (0..10).map(|i| row(i, 0.0)).collect(),
            (0..10)
                .map(|i| row(i, if i == 3 { 1.0 } else { 0.0 }))
                .collect(),
            (0..10).map(|i| row(i, 2.0)).collect(), // most moved: all of them
            (0..12).map(|i| row(i, 2.0)).collect(), // two more
            (0..4).map(|i| row(i, 2.0)).collect(),  // fewer
            Vec::new(),
        ];
        for cols in frames {
            let mut msg = Json::obj([("op", Json::from("frame"))]);
            if !cols.is_empty() {
                msg.set("cols", Json::Arr(cols.clone()));
            }
            cols_delta(&mut msg, &mut sent);
            // As BridgeBackend.set_shapes reads it.
            if let Some(full) = msg.get("cols") {
                held = full.as_arr().unwrap().to_vec();
            } else if let Some(d) = msg.get("colsd") {
                let d = d.as_arr().unwrap();
                let count = usize::try_from(d[0].as_i64().unwrap()).unwrap();
                held.resize(count, Json::Null);
                for change in d[1].as_arr().unwrap() {
                    let change = change.as_arr().unwrap();
                    held[usize::try_from(change[0].as_i64().unwrap()).unwrap()] = change[1].clone();
                }
            } else {
                held.clear();
            }
            assert_eq!(held, cols);
        }
    }

    #[test]
    fn spawns_parse_and_their_answers_go_back() {
        let Some(BridgeMsg::Frame(reply)) = parse_msg(
            r#"{"op":"frame","frame":1,"writes":[],"spawns":[{"id":-1,"prefab":"prefabs/coin.prefab","p":[1,2,3],"r":[0,1.5,0],"name":"Gold","attrs":{"value":5}},{"id":-2,"prefab":"a.prefab"},{"prefab":"no id"}]}"#,
        ) else {
            panic!("not a frame");
        };
        assert_eq!(reply.spawns.len(), 2);
        let gold = &reply.spawns[0];
        assert_eq!((gold.id, gold.prefab.as_str()), (-1, "prefabs/coin.prefab"));
        assert_eq!(gold.position, Some([1.0, 2.0, 3.0]));
        assert_eq!(gold.rotation, Some([0.0, 1.5, 0.0]));
        assert_eq!((gold.scale, gold.name.as_deref()), (None, Some("Gold")));
        assert_eq!(gold.attributes["value"], AttributeValue::Int(5));
        assert!(reply.spawns[1].attributes.is_empty());

        let mut msg = Json::Obj(Vec::new());
        let input = FrameInput {
            spawned: vec![(-1, Ok(12)), (-2, Err("a.prefab: missing".into()))],
            ..FrameInput::default()
        };
        frame_input_json(&mut msg, &input);
        assert_eq!(
            msg.get("spawned").unwrap().dump(),
            r#"[[-1,12],[-2,null,"a.prefab: missing"]]"#
        );
    }

    #[test]
    fn parses_runner_messages() {
        assert_eq!(
            parse_msg(r#"{"op":"ready","protocol":1,"python":"3.12.1"}"#),
            Some(BridgeMsg::Ready {
                python: "3.12.1".into()
            })
        );
        let frame = parse_msg(
            r#"{"op":"frame","frame":3,"writes":[{"id":7,"p":[1.0,2.0,3.0],"attrs":{"hp":2,"tint":[1.0,0.0,0.0,1.0]}}]}"#,
        );
        let Some(BridgeMsg::Frame(FrameReply { writes, .. })) = frame else {
            panic!("{frame:?}");
        };
        assert_eq!(writes[0].id, 7);
        assert_eq!(writes[0].position, Some([1.0, 2.0, 3.0]));
        assert_eq!(writes[0].velocity, None);
        let attrs = writes[0].attributes.as_ref().unwrap();
        assert_eq!(attrs["hp"], AttributeValue::Int(2));
        assert_eq!(attrs["tint"], AttributeValue::Color([1.0, 0.0, 0.0, 1.0]));
        assert!(parse_msg("not json").is_none());
        assert!(parse_msg(r#"{"op":"???"}"#).is_none());
    }

    #[test]
    fn cutscenes_and_visibility_cross_the_bridge() {
        let msg = parse_msg(
            r#"{"op":"frame","frame":1,"writes":[{"id":4,"hid":true},{"id":5,"hid":false,"sol":false},{"id":6,"sol":true}],"cut":[["play","cutscenes/a.cutscene.ron",false,true],["skip"],["stop"],["dance"],[]]}"#,
        );
        let Some(BridgeMsg::Frame(FrameReply {
            writes, cutscene, ..
        })) = msg
        else {
            panic!("{msg:?}");
        };
        let hidden: Vec<_> = writes.iter().map(|w| w.hidden).collect();
        assert_eq!(hidden, vec![Some(true), Some(false), None]);
        let solid: Vec<_> = writes.iter().map(|w| w.solid).collect();
        assert_eq!(solid, vec![None, Some(false), Some(true)]);
        assert_eq!(
            cutscene,
            vec![
                CutsceneRequest::Play(
                    "cutscenes/a.cutscene.ron".into(),
                    automata_scene::CutsceneOptions {
                        skippable: false,
                        hold_input: true,
                    }
                ),
                CutsceneRequest::Skip,
                CutsceneRequest::Stop,
            ],
            "malformed requests are dropped"
        );
        // The frame carries the cutscene's state; hidden entities say so.
        let mut msg = Json::obj::<&str>([]);
        frame_input_json(&mut msg, &FrameInput::default());
        assert!(msg.get("cut").is_none());
        let state = Json::obj([("news", Json::Arr(Vec::new()))]);
        let input = FrameInput {
            cutscene: Some(state.clone()),
            ..FrameInput::default()
        };
        frame_input_json(&mut msg, &input);
        assert_eq!(msg.get("cut"), Some(&state));
        let shown = EntityState::default();
        assert!(state_json(&shown).get("hid").is_none());
        let gone = EntityState {
            hidden: true,
            ..EntityState::default()
        };
        assert_eq!(state_json(&gone).get("hid"), Some(&Json::Bool(true)));
        assert!(state_json(&shown).get("sol").is_none());
        let open = EntityState {
            unsolid: true,
            ..EntityState::default()
        };
        assert_eq!(state_json(&open).get("sol"), Some(&Json::Bool(false)));
        // An empty world has nothing to say.
        assert!(cutscene_json(&automata_scene::SceneWorld::new(), Path::new("/")).is_none());
    }

    #[test]
    fn the_game_ui_scale_preview_and_scaled_images_cross_the_bridge() {
        let mut msg = Json::obj::<&str>([]);
        frame_input_json(&mut msg, &FrameInput::default());
        assert!(msg.get("uis").is_none(), "the game's own setting");
        let input = FrameInput {
            ui_scale: Some(1.5),
            ..FrameInput::default()
        };
        frame_input_json(&mut msg, &input);
        assert_eq!(msg.get("uis"), Some(&Json::Float(1.5)));
        // An image drawn at its own size under a HUD scale says how much
        // bigger; one with a size doesn't need to.
        let own = Json::parse(r#"{"k":"img","path":"a.png","x":1,"y":2,"s":2.0}"#).unwrap();
        let own = parse_hud(&own).unwrap();
        assert_eq!((own.size, own.own_scale), (None, 2.0));
        let sized = Json::parse(r#"{"k":"img","path":"a.png","x":1,"y":2,"w":4,"h":4}"#).unwrap();
        assert_eq!(parse_hud(&sized).unwrap().own_scale, 1.0);
    }

    #[test]
    fn hud_shapes_clips_turns_and_fitted_images_cross_the_bridge() {
        let quads = Json::parse(
            r#"{"k":"quads","x":10,"y":20,"q":[0,0,4,0,4,4,0,4],"c":[1,0,0,1],"clip":[0,0,50,60],"turn":[0.5,12,22]}"#,
        )
        .unwrap();
        let q = parse_hud(&quads).unwrap();
        assert_eq!(
            q.kind,
            HudKind::Quads(vec![0.0, 0.0, 4.0, 0.0, 4.0, 4.0, 0.0, 4.0])
        );
        assert_eq!((q.x, q.y, q.color), (10.0, 20.0, [1.0, 0.0, 0.0, 1.0]));
        assert_eq!(q.clip, Some([0.0, 0.0, 50.0, 60.0]));
        assert_eq!(q.turn, Some([0.5, 12.0, 22.0]));
        // A quad list that isn't whole quads is dropped, not half drawn.
        let bad = Json::parse(r#"{"k":"quads","x":0,"y":0,"q":[0,0,4,0,4]}"#).unwrap();
        assert!(parse_hud(&bad).is_none());

        let img = Json::parse(
            r#"{"k":"img","path":"ui/frame.png","x":60,"y":20,"w":120,"h":40,"fit":"slice","region":[0,0,24,24],"slice":[6,6,6,6],"px":2}"#,
        )
        .unwrap();
        let i = parse_hud(&img).unwrap();
        assert_eq!(i.kind, HudKind::Image("ui/frame.png".into()));
        assert_eq!(i.style.fit, automata_renderer::ImageFit::Slice);
        assert_eq!(i.style.region, Some([0.0, 0.0, 24.0, 24.0]));
        assert_eq!(i.style.slice, [6.0; 4]);
        assert!((i.style.pixel - 2.0).abs() < 1e-6);
        assert!(i.clip.is_none() && i.turn.is_none());
        // Plain images stay plain (one sprite).
        let plain = Json::parse(r#"{"k":"img","path":"a.png","x":1,"y":2}"#).unwrap();
        assert!(parse_hud(&plain).unwrap().style.is_plain());
        let text = Json::parse(r#"{"k":"text","text":"Hi","x":1,"y":2,"clip":[0,0,5,5]}"#).unwrap();
        assert_eq!(parse_hud(&text).unwrap().clip, Some([0.0, 0.0, 5.0, 5.0]));
    }

    #[test]
    fn vector_shapes_and_warps_cross_the_bridge() {
        let shape = Json::parse(
            r#"{"k":"shape","shape":"rect","x":10,"y":20,"w":100,"h":50,"r":[4,4,0,0],"c":[1,1,1,1],"grad":{"kind":"linear","angle":90,"stops":[[0,1,0,0,1],[1,0,0,1,1]]},"bw":2,"bc":[1,1,1,1],"sh":[0,3,6,0,0,0,0,0.5],"o":0.5,"srgb":true,"warp":[1,0,5,0,1,6,0,0,1]}"#,
        )
        .unwrap();
        let item = parse_hud(&shape).unwrap();
        let HudKind::Shape(s) = &item.kind else {
            panic!("{:?}", item.kind);
        };
        assert_eq!(s.rect, [10.0, 20.0, 100.0, 50.0]);
        assert!(s.srgb);
        assert_eq!(
            s.outline,
            automata_renderer::vector::Outline::Rect {
                radii: [4.0, 4.0, 0.0, 0.0]
            }
        );
        assert!((s.style.opacity - 0.5).abs() < 1e-6);
        assert!(s.style.border.is_some() && s.style.shadow.is_some());
        assert_eq!(
            item.warp,
            Some([1.0, 0.0, 5.0, 0.0, 1.0, 6.0, 0.0, 0.0, 1.0])
        );
        // A path needs three points; a bad warp is dropped, not half used.
        let path =
            Json::parse(r#"{"k":"shape","shape":"path","x":0,"y":0,"w":9,"h":9,"pts":[0,0,9,0]}"#)
                .unwrap();
        let HudKind::Shape(p) = parse_hud(&path).unwrap().kind else {
            panic!("a shape");
        };
        assert!(p.triangles().is_empty(), "two points fill nothing");
        let warped = Json::parse(r#"{"k":"rect","x":0,"y":0,"w":2,"h":2,"warp":[1,2,3]}"#).unwrap();
        assert_eq!(parse_hud(&warped).unwrap().warp, None);
    }

    #[test]
    fn projectile_requests_cross_the_bridge() {
        let msg = parse_msg(
            r#"{"op":"frame","frame":1,"writes":[],"pj":[["fire","prefabs/a.prefab",[1,2,3],null,[0,0,-1],7,null,null],["fire","b.prefab",[0,0,0],[5,0,0],null,null,9,[0,1.5,0]],["fire","c.prefab"],["clear",null],["clear","a.prefab"],["steer",4,[0,1,0],null,false,true],["steer",5,null,8,true,false],["boom"]]}"#,
        );
        let Some(BridgeMsg::Frame(FrameReply { projectiles, .. })) = msg else {
            panic!("{msg:?}");
        };
        assert_eq!(projectiles.len(), 6, "{projectiles:?}");
        let ProjectileOp::Fire {
            request,
            owner,
            target,
        } = &projectiles[0]
        else {
            panic!("{:?}", projectiles[0]);
        };
        assert_eq!(request.prefab, "prefabs/a.prefab");
        assert_eq!(request.position, glam::Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(
            (request.velocity, request.direction),
            (None, Some(glam::Vec3::NEG_Z))
        );
        assert_eq!((*owner, *target), (Some(7), None));
        let ProjectileOp::Fire {
            request, target, ..
        } = &projectiles[1]
        else {
            panic!();
        };
        assert_eq!(*target, Some(9));
        assert!(request.rotation.is_some());
        assert_eq!(projectiles[2], ProjectileOp::Clear(None));
        assert_eq!(projectiles[3], ProjectileOp::Clear(Some("a.prefab".into())));
        assert_eq!(
            projectiles[4],
            ProjectileOp::Steer {
                shot: 4,
                velocity: Some([0.0, 1.0, 0.0]),
                target: Some(None),
                vanish: false,
            }
        );
        assert_eq!(
            projectiles[5],
            ProjectileOp::Steer {
                shot: 5,
                velocity: None,
                target: Some(Some(8)),
                vanish: true,
            }
        );
        assert!(projectiles_json(&[], &[]).is_none());
        let counts = projectiles_json(&[], &[("a.prefab".into(), 3)]).unwrap();
        assert_eq!(counts.dump(), r#"{"hits":[],"counts":{"a.prefab":3}}"#);
    }

    #[test]
    fn weather_crosses_the_bridge() {
        let msg = parse_msg(
            r#"{"op":"frame","frame":1,"writes":[],"wx":[["storm",10,{"wetness":0.5,"haze_color":[1,0,0],"bad":"x"}],[null,0.5,{}],[null,-3],"rain"]}"#,
        );
        let Some(BridgeMsg::Frame(FrameReply { weather, .. })) = msg else {
            panic!("{msg:?}");
        };
        assert_eq!(
            weather,
            vec![
                WeatherRequest {
                    preset: Some("storm".into()),
                    fade: 10.0,
                    fields: vec![
                        ("wetness".into(), vec![0.5]),
                        ("haze_color".into(), vec![1.0, 0.0, 0.0]),
                    ],
                },
                WeatherRequest {
                    preset: None,
                    fade: 0.5,
                    fields: Vec::new(),
                },
                WeatherRequest {
                    preset: None,
                    fade: 0.0,
                    fields: Vec::new(),
                },
            ],
            "malformed requests and fields are dropped"
        );
        let mut world = automata_scene::SceneWorld::new();
        assert!(weather_json(&world).is_none());
        world.spawn((automata_renderer::Environment::default(),));
        assert!(weather_json(&world).is_none(), "clear skies say nothing");
        automata_scene::set_weather(
            &mut world,
            automata_renderer::Weather::preset("snow").unwrap(),
            0.0,
        );
        let state = weather_json(&world).unwrap();
        assert_eq!(state.get("preset").and_then(Json::as_str), Some("snow"));
        let input = FrameInput {
            weather: Some(state.clone()),
            ..FrameInput::default()
        };
        let mut msg = Json::obj::<&str>([]);
        frame_input_json(&mut msg, &input);
        assert_eq!(msg.get("wx"), Some(&state));
    }

    #[test]
    fn world_streaming_crosses_the_bridge() {
        let msg = parse_msg(
            r#"{"op":"frame","frame":1,"writes":[],"wd":[["focus",7],["focus",[1,2.5,-3]],["focus",null],["focus"],["save"],["load",{"a.world.ron":"text","b":5}],["forget"],["focus",[1,2]],["focus",-1],["load"],["nope"],"save"]}"#,
        );
        let Some(BridgeMsg::Frame(FrameReply { world, .. })) = msg else {
            panic!("{msg:?}");
        };
        assert_eq!(
            world,
            vec![
                WorldRequest::Focus(Some(WorldFocus::Entity(7))),
                WorldRequest::Focus(Some(WorldFocus::Point([1.0, 2.5, -3.0]))),
                WorldRequest::Focus(None),
                WorldRequest::Focus(None),
                WorldRequest::Save,
                WorldRequest::Load(vec!["text".into()]),
                WorldRequest::Forget,
            ],
            "malformed requests are dropped"
        );
        let streaming = automata_core::world_stream::Streaming::new();
        assert!(
            world_json(&streaming, None).is_none(),
            "no world says nothing"
        );
        let saved =
            world_json(&streaming, Some(&[("a.world.ron".into(), "(v: 1)".into())])).unwrap();
        assert_eq!(saved.dump(), r#"{"mem":{"a.world.ron":"(v: 1)"}}"#);
        let input = FrameInput {
            world: Some(saved.clone()),
            ..FrameInput::default()
        };
        let mut msg = Json::obj::<&str>([]);
        frame_input_json(&mut msg, &input);
        assert_eq!(msg.get("wd"), Some(&saved));
    }

    #[test]
    fn splashes_cross_the_bridge() {
        let msg = parse_msg(
            r#"{"op":"frame","frame":1,"writes":[],"splashes":[[1,0.5,-2,2.0],[0,0,0,99],["x",0,0,1]]}"#,
        );
        let Some(BridgeMsg::Frame(FrameReply { splashes, .. })) = msg else {
            panic!("{msg:?}");
        };
        // Strength is clamped to 0..10; malformed entries are skipped.
        assert_eq!(splashes, vec![([1.0, 0.5, -2.0], 2.0), ([0.0; 3], 10.0)]);
    }

    #[test]
    fn the_physics_step_and_snapshots_cross_the_bridge() {
        let mut msg = Json::obj::<&str>([]);
        frame_input_json(&mut msg, &FrameInput::default());
        assert!(msg.get("phys").is_none() && msg.get("snaps").is_none());
        let input = FrameInput {
            physics: Some((42, 0x00ab_cdef_0123_4567)),
            snapshots_taken: vec![(3, 40), (4, 40)],
            ..FrameInput::default()
        };
        frame_input_json(&mut msg, &input);
        assert_eq!(
            msg.get("phys"),
            Some(&Json::Arr(vec![
                Json::Int(42),
                Json::from("00abcdef01234567")
            ]))
        );
        assert_eq!(
            msg.get("snaps").map(Json::dump).as_deref(),
            Some("[[3,40],[4,40]]")
        );
        let msg = parse_msg(r#"{"op":"frame","writes":[],"snap":{"take":["x",5],"restore":null}}"#);
        let Some(BridgeMsg::Frame(FrameReply { snapshots, .. })) = msg else {
            panic!("{msg:?}");
        };
        assert_eq!(snapshots.take, vec![5]);
        assert!(snapshots.restore.is_none() && snapshots.forget.is_empty());
        let msg = parse_msg(r#"{"op":"frame","writes":[]}"#);
        let Some(BridgeMsg::Frame(FrameReply { snapshots, .. })) = msg else {
            panic!("{msg:?}");
        };
        assert!(snapshots.is_empty());
    }

    #[test]
    fn player_settings_cross_the_bridge() {
        use automata_renderer::GraphicsQuality as Q;
        let msg = parse_msg(
            r#"{"op":"frame","frame":1,"writes":[],"settings":{"volume":1.5,"graphics":"low","render_scale":0.2}}"#,
        );
        let Some(BridgeMsg::Frame(FrameReply { settings, .. })) = msg else {
            panic!("{msg:?}");
        };
        assert_eq!(
            settings,
            PlayerSettings {
                volume: Some(1.0),
                graphics: Some(Q::Low),
                render_scale: Some(0.5)
            }
        );
        let msg = parse_msg(r#"{"op":"frame","frame":2,"settings":{"graphics":"potato"}}"#);
        let Some(BridgeMsg::Frame(FrameReply { settings, .. })) = msg else {
            panic!("{msg:?}");
        };
        assert_eq!(settings, PlayerSettings::default());
        for q in Q::ALL {
            assert_eq!(q.label().to_lowercase(), quality_key(q));
        }
    }

    #[test]
    fn particle_bursts_cross_the_bridge() {
        let msg = parse_msg(concat!(
            r#"{"op":"frame","frame":1,"writes":[],"bursts":["#,
            r#"{"e":"sparks","f":{"color":[6,1.6,0.4,1]},"p":[1,2,3],"d":[0,0,1],"n":12},"#,
            r#"{"e":null,"f":{"rate":5,"sprite":"puff","lit":true},"p":[0,0,0],"d":null,"n":null},"#,
            r#"{"e":"lava","f":{},"p":[0,0,0]},"#,
            r#"{"e":"fire","f":{"shape":"donut"},"p":[0,0,0]},"#,
            r#"{"e":"fire","f":{},"p":[0,"x",0]}],"#,
            r#""emits":[[7,5],[-1,2],[8,"x"]]}"#
        ));
        let Some(BridgeMsg::Frame(FrameReply { bursts, emits, .. })) = msg else {
            panic!("{msg:?}");
        };
        // Unknown presets, bad fields and bad positions drop the burst.
        assert_eq!(bursts.len(), 2, "{bursts:?}");
        let mut sparks = automata_scene::ParticleEmitter::preset("sparks").unwrap();
        sparks.color = [6.0, 1.6, 0.4, 1.0];
        assert_eq!(bursts[0].emitter, sparks);
        assert_eq!(bursts[0].position, [1.0, 2.0, 3.0]);
        assert_eq!(bursts[0].direction, Some([0.0, 0.0, 1.0]));
        assert_eq!(bursts[0].count, Some(12));
        assert_eq!(
            bursts[1].emitter.sprite,
            automata_scene::ParticleSprite::Puff
        );
        assert!(bursts[1].emitter.lit);
        assert_eq!(bursts[1].direction, None);
        assert_eq!(bursts[1].count, None);
        assert_eq!(emits, vec![(7, 5)]);

        // A `.particles` file, by the full path the script sends.
        let dir = std::env::temp_dir().join(format!("oberon-burst-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("boom.particles");
        let boom = automata_scene::ParticleEmitter {
            rate: 0.0,
            burst: 9,
            ..automata_scene::ParticleEmitter::preset("spell").unwrap()
        };
        std::fs::write(&file, boom.to_ron()).unwrap();
        let path = file.to_string_lossy().replace('\\', "/");
        let msg = parse_msg(&format!(
            r#"{{"op":"frame","frame":1,"writes":[],"bursts":[{{"e":"{path}","f":{{}},"p":[0,0,0]}},{{"e":"{path}x","f":{{}},"p":[0,0,0]}}],"emits":[]}}"#
        ));
        let Some(BridgeMsg::Frame(FrameReply { bursts, .. })) = msg else {
            panic!("{msg:?}");
        };
        assert_eq!(bursts.len(), 1, "a missing file drops the burst");
        assert_eq!(bursts[0].emitter, boom);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn joint_edits_and_state_cross_the_bridge() {
        use automata_physics::{Joint, JointEdit, JointMotor, JointState};
        let msg = parse_msg(concat!(
            r#"{"op":"frame","frame":1,"writes":[{"id":3,"joint":{"on":false,"#,
            r#""motor":[0.5,1.2],"limits":null,"to":"Frame"}},"#,
            r#"{"id":4,"joint":{"motor":null,"bf":120}},{"id":5,"joint":{"nope":1}}]}"#
        ));
        let Some(BridgeMsg::Frame(FrameReply { writes, .. })) = msg else {
            panic!("{msg:?}");
        };
        assert_eq!(writes[2].joint, None, "unknown keys change nothing");
        assert_eq!(
            writes[0].joint,
            Some(JointEdit {
                enabled: Some(false),
                motor: Some(Some((0.5, Some(1.2)))),
                limits: Some(None),
                connected: Some(Some("Frame".into())),
                ..JointEdit::default()
            })
        );
        assert_eq!(
            writes[1].joint,
            Some(JointEdit {
                motor: Some(None),
                break_force: Some(120.0),
                ..JointEdit::default()
            })
        );
        let state = EntityState {
            joint: Some((
                Joint::hinge(glam::Vec3::Y)
                    .connected_to("Frame")
                    .motor(JointMotor::target(1.0)),
                JointState {
                    value: 0.25,
                    attached: true,
                    ..JointState::default()
                },
            )),
            ..EntityState::default()
        };
        let json = state_json(&state).dump();
        assert!(
            json.contains(r#""joint":{"kind":"hinge","to":"Frame","on":true,"value":0.25,"attached":true,"broken":false"#),
            "{json}"
        );
        assert!(
            json.contains(r#""motor":[0.0,1.0]"#) || json.contains(r#""motor":[0,1]"#),
            "{json}"
        );
        assert!(!state_json(&EntityState::default()).dump().contains("joint"));
    }

    #[test]
    fn animation_requests_and_state_cross_the_bridge() {
        use automata_scene::{AnimationCommand as C, AnimationState, PlayOptions};
        let msg = parse_msg(concat!(
            r#"{"op":"frame","frame":1,"writes":[{"id":3,"anim":["#,
            r#"["play","Walking",true,0.2,null,false],["play","Jump",false,0,1.5,true],"#,
            r#"["stop",0.5],["seek",1.25],["speed",-1],["seek","x"],["dance"],[],"#,
            r#"["reset_springs"],["root_motion",true],["root_motion"]]}]}"#
        ));
        let Some(BridgeMsg::Frame(FrameReply { writes, .. })) = msg else {
            panic!("{msg:?}");
        };
        assert_eq!(
            writes[0].anim,
            vec![
                C::Play {
                    clip: "Walking".into(),
                    options: PlayOptions {
                        fade: 0.2,
                        ..PlayOptions::default()
                    },
                },
                C::Play {
                    clip: "Jump".into(),
                    options: PlayOptions {
                        looping: false,
                        speed: Some(1.5),
                        fade: 0.0,
                        restart: true,
                    },
                },
                C::Stop(0.5),
                C::Seek(1.25),
                C::Speed(-1.0),
                C::ResetSprings,
                C::RootMotion(true),
            ],
            "malformed requests are skipped"
        );
        let state = EntityState {
            anim: Some(AnimationState {
                clip: Some("Idle".into()),
                time: 0.5,
                duration: 2.0,
                playing: true,
                speed: 1.0,
                looping: true,
                clips: vec!["Idle".into(), "Wave".into()],
                lengths: vec![2.0, 1.5],
                springs: false,
                root_motion: true,
                events: vec![automata_scene::FiredEvent {
                    seq: 7,
                    clip: "Idle".into(),
                    name: "blink".into(),
                }],
                graph_path: None,
                graph: None,
                foot_ik: true,
                looking: false,
                reaching: vec!["Palm2.R".into()],
            }),
            ..EntityState::default()
        };
        let json = state_json(&state).dump();
        assert!(
            json.contains(r#""anim":{"clip":"Idle","time":0.5,"len":2.0,"playing":true"#)
                && json.contains(r#""clips":["Idle","Wave"],"lens":[2.0,1.5]"#)
                && json.contains(r#""rm":true,"ev":[[7,"Idle","blink"]]"#)
                && json.contains(r#""fik":true,"look":false,"reach":["Palm2.R"]"#),
            "{json}"
        );
        assert!(!state_json(&EntityState::default()).dump().contains("anim"));
    }

    #[test]
    fn ik_requests_cross_the_bridge() {
        use automata_scene::ik::IkTarget;
        use automata_scene::AnimationCommand as C;
        let msg = parse_msg(concat!(
            r#"{"op":"frame","frame":1,"writes":[{"id":3,"anim":["#,
            r#"["look_at","Player",0.5],["look_at",[1,2,3]],["look_at",null],"#,
            r#"["reach","Palm2.R",[0,1,2],2],["reach","Palm2.R",null],"#,
            r#"["foot_ik",true],["look_at",7],["reach",null,null],["foot_ik"]]}]}"#
        ));
        let Some(BridgeMsg::Frame(FrameReply { writes, .. })) = msg else {
            panic!("{msg:?}");
        };
        assert_eq!(
            writes[0].anim,
            vec![
                C::LookAt {
                    target: Some(IkTarget::Entity("Player".into())),
                    weight: 0.5
                },
                C::LookAt {
                    target: Some(IkTarget::Point(glam::Vec3::new(1.0, 2.0, 3.0))),
                    weight: 1.0
                },
                C::LookAt {
                    target: None,
                    weight: 1.0
                },
                C::Reach {
                    bone: "Palm2.R".into(),
                    target: Some(IkTarget::Point(glam::Vec3::new(0.0, 1.0, 2.0))),
                    weight: 1.0
                },
                C::Reach {
                    bone: "Palm2.R".into(),
                    target: None,
                    weight: 1.0
                },
                C::FootIk(true),
            ]
        );
    }

    #[test]
    fn attachments_cross_the_bridge() {
        let msg = parse_msg(concat!(
            r#"{"op":"frame","frame":1,"writes":["#,
            r#"{"id":1,"att":["Robot","Head",[0,0.4,0],[0,90,0],[1,1,1]]},"#,
            r#"{"id":2,"att":["Robot"]},{"id":3,"att":null},{"id":4,"att":false},"#,
            r#"{"id":5,"att":[7]},{"id":6}]}"#
        ));
        let Some(BridgeMsg::Frame(FrameReply { writes, .. })) = msg else {
            panic!("{msg:?}");
        };
        assert_eq!(
            writes[0].attach,
            Some(AttachWrite::To {
                to: "Robot".into(),
                bone: "Head".into(),
                offset: TransformData {
                    position: [0.0, 0.4, 0.0],
                    rotation_euler: [0.0, 90.0, 0.0],
                    scale: [1.0; 3],
                },
            })
        );
        assert_eq!(
            writes[1].attach,
            Some(AttachWrite::To {
                to: "Robot".into(),
                bone: String::new(),
                offset: TransformData {
                    position: [0.0; 3],
                    rotation_euler: [0.0; 3],
                    scale: [1.0; 3],
                },
            })
        );
        assert_eq!(writes[2].attach, Some(AttachWrite::Detach));
        assert_eq!(writes[3].attach, Some(AttachWrite::Detach));
        assert_eq!(writes[4].attach, None, "a name is needed");
        assert_eq!(writes[5].attach, None);
        let state = EntityState {
            attached: Some(("Robot".into(), "Palm2.R".into())),
            ..EntityState::default()
        };
        let json = state_json(&state).dump();
        assert!(json.contains(r#""att":["Robot","Palm2.R"]"#), "{json}");
        assert!(!state_json(&EntityState::default())
            .dump()
            .contains("\"att\""));
    }

    #[test]
    fn animation_graph_requests_and_state_cross_the_bridge() {
        use automata_scene::{
            AnimationCommand as C, AnimationState, GraphLayerState, GraphParam, GraphState,
        };
        let msg = parse_msg(concat!(
            r#"{"op":"frame","frame":1,"writes":[{"id":3,"anim":["#,
            r#"["graph","anims/robot.anim.ron"],["graph",""],["set","speed",2.5],"#,
            r#"["set","grounded",false],["set","speed"],["trigger","jump"],"#,
            r#"["reset_trigger","jump"],["layer_weight","Arms",0.5],"#,
            r#"["play_state","Arms","Wave",0.2],["play_state","","Move"]]}]}"#
        ));
        let Some(BridgeMsg::Frame(FrameReply { writes, .. })) = msg else {
            panic!("{msg:?}");
        };
        assert_eq!(
            writes[0].anim,
            vec![
                C::Graph("anims/robot.anim.ron".into()),
                C::Graph(String::new()),
                C::Set("speed".into(), 2.5),
                C::Set("grounded".into(), 0.0),
                C::Trigger("jump".into()),
                C::ResetTrigger("jump".into()),
                C::LayerWeight("Arms".into(), 0.5),
                C::PlayState {
                    layer: "Arms".into(),
                    state: "Wave".into(),
                    fade: 0.2
                },
                C::PlayState {
                    layer: String::new(),
                    state: "Move".into(),
                    fade: 0.0
                },
            ]
        );
        let graph = GraphState {
            layers: vec![GraphLayerState {
                name: "Base".into(),
                state: "Jump".into(),
                time: 0.5,
                from: Some("Move".into()),
                fade: 0.25,
                weight: 1.0,
                states: vec!["Move".into(), "Jump".into()],
            }],
            params: vec![GraphParam {
                name: "jump".into(),
                kind: "trigger",
                value: 0.0,
            }],
        };
        let state = EntityState {
            anim: Some(AnimationState {
                clip: Some("Jump".into()),
                time: 0.5,
                duration: 1.0,
                playing: true,
                speed: 1.0,
                looping: true,
                clips: vec!["Jump".into()],
                lengths: vec![1.0],
                springs: false,
                root_motion: false,
                events: Vec::new(),
                graph_path: Some("anims/robot.anim.ron".into()),
                graph: Some(graph),
                foot_ik: false,
                looking: true,
                reaching: Vec::new(),
            }),
            ..EntityState::default()
        };
        let json = state_json(&state).dump();
        assert!(
            json.contains(r#""graph":"anims/robot.anim.ron""#)
                && json.contains(r#""gl":[["Base","Jump",0.5,"Move",0.25,1.0,["Move","Jump"]]]"#)
                && json.contains(r#""gp":[["jump","trigger",0.0]]"#),
            "{json}"
        );
    }

    #[test]
    fn gamepad_buttons_and_the_stick_become_pad_keys() {
        use automata_input::GamepadButton as B;
        let mut out = Vec::new();
        pad_keys(|b| matches!(b, B::South | B::Start), (0.0, 0.0), &mut out);
        assert_eq!(out, ["pad_south", "pad_start"]);
        out.clear();
        pad_keys(|b| b == B::DPadUp, (-0.8, 0.9), &mut out);
        assert_eq!(out, ["pad_up", "pad_left", "pad_up"]);
        out.clear();
        pad_keys(|_| false, (0.4, -0.6), &mut out);
        assert_eq!(out, ["pad_down"]);
        // Every name is one the script API knows (script_api.PAD_KEYS).
        let api = include_str!("../../automata-python/python/automata/script_api.py");
        for &(_, name) in PAD_BUTTONS {
            assert!(api.contains(&format!("\"{name}\"")), "{name}");
        }
    }

    #[test]
    fn hud_text_crosses_the_bridge() {
        let msg = parse_msg(
            r#"{"op":"frame","frame":1,"writes":[],"hud":[{"k":"text","text":"100%","x":10,"y":20,"size":26,"c":[1,1,1,1],"align":"center","shadow":[0,0,0,0.6]},{"k":"text","text":"x","x":0,"y":0,"size":12,"c":[1,0,0,1],"align":"sideways","font":"fonts/Pixel.ttf","fallback":"fonts/JP.otf"}]}"#,
        );
        let Some(BridgeMsg::Frame(FrameReply { hud, .. })) = msg else {
            panic!("frame expected: {msg:?}");
        };
        assert_eq!(
            hud[0].kind,
            HudKind::Text {
                text: "100%".into(),
                size: 26.0,
                align: automata_renderer::TextAlign::Center,
                shadow: Some([0.0, 0.0, 0.0, 0.6]),
                outline: None,
                font: None,
                fallback: None,
            }
        );
        assert_eq!((hud[0].x, hud[0].y), (10.0, 20.0));
        assert!(
            matches!(
                hud[1].kind,
                HudKind::Text {
                    align: automata_renderer::TextAlign::Left,
                    ..
                }
            ),
            "unknown alignments fall back to left"
        );
        assert!(
            matches!(&hud[1].kind, HudKind::Text { font: Some(f), fallback: Some(b), .. }
                if f == "fonts/Pixel.ttf" && b == "fonts/JP.otf"),
            "{:?}",
            hud[1].kind
        );
    }

    #[test]
    fn hud_colours_cross_the_bridge_with_or_without_alpha() {
        let msg = parse_msg(
            r#"{"op":"frame","frame":1,"writes":[],"hud":[{"k":"text","text":"a","x":0,"y":0,"c":[1,0,0],"shadow":[0,0,1]},{"k":"text","text":"b","x":0,"y":0,"c":[0,1,0,0.5]},{"k":"rect","x":0,"y":0,"w":4,"h":4,"c":[0.2,0.4,0.6]}]}"#,
        );
        let Some(BridgeMsg::Frame(FrameReply { hud, .. })) = msg else {
            panic!("frame expected: {msg:?}");
        };
        assert_eq!(hud[0].color, [1.0, 0.0, 0.0, 1.0], "rgb text is opaque red");
        let blue = Some([0.0, 0.0, 1.0, 1.0]);
        assert!(
            matches!(hud[0].kind, HudKind::Text { shadow, .. } if shadow == blue),
            "{:?}",
            hud[0].kind
        );
        assert_eq!(hud[1].color, [0.0, 1.0, 0.0, 0.5], "rgba is kept");
        assert_eq!(hud[2].color, [0.2, 0.4, 0.6, 1.0], "rgb rectangles too");
    }

    #[test]
    fn camera_state_and_writes_cross_the_bridge() {
        let state = EntityState {
            id: 4,
            camera: Some([0.0, 2.0, 6.0, 0.0, 0.0, 0.0, 60.0]),
            ..EntityState::default()
        };
        let json = state_json(&state);
        assert_eq!(
            json.get("cam").and_then(Json::as_floats::<7>),
            Some([0.0, 2.0, 6.0, 0.0, 0.0, 0.0, 60.0])
        );
        let msg =
            parse_msg(r#"{"op":"frame","frame":1,"writes":[{"id":4,"cam":[1,2,3,4,5,6,50]}]}"#);
        let Some(BridgeMsg::Frame(FrameReply { writes, .. })) = msg else {
            panic!("frame expected");
        };
        assert_eq!(writes[0].camera, Some([1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 50.0]));
    }

    #[test]
    fn attribute_values_round_trip_through_json() {
        for v in [
            AttributeValue::Bool(true),
            AttributeValue::Int(-4),
            AttributeValue::Float(2.0),
            AttributeValue::Text("hi \"there\"".into()),
            AttributeValue::Vec3([1.0, 2.0, 3.0]),
            AttributeValue::Color([0.5, 0.25, 0.0, 1.0]),
        ] {
            let text = attr_json(&v).dump();
            assert_eq!(attr_from_json(&Json::parse(&text).unwrap()), Some(v));
        }
    }

    fn python() -> Option<&'static str> {
        Command::new(default_python())
            .arg("--version")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|_| default_python())
    }

    fn pump(bridge: &mut ScriptBridge, until: impl Fn(&BridgeMsg) -> bool) -> Vec<BridgeMsg> {
        let mut all = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let msgs = bridge.poll();
            let done = msgs.iter().any(&until);
            all.extend(msgs);
            if done {
                return all;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("timed out; got {all:?}");
    }

    /// End to end with a real interpreter (skipped when none is installed).
    #[test]
    fn a_relative_runtime_dir_still_starts_the_runner() {
        let Some(python) = python() else {
            eprintln!("no python; skipping");
            return;
        };
        // Python runs in `cwd`; the runner path must not be relative to us.
        let cwd = std::env::temp_dir().join(format!("oberon_bridge_cwd_{}", std::process::id()));
        std::fs::create_dir_all(&cwd).unwrap();
        let runtime = PathBuf::from(format!(
            "../../target/oberon_bridge_rel_{}",
            std::process::id()
        ));
        let mut bridge = ScriptBridge::start(python, &runtime, &cwd).unwrap();
        let msgs = pump(&mut bridge, |m| matches!(m, BridgeMsg::Ready { .. }));
        assert!(
            msgs.iter().any(|m| matches!(m, BridgeMsg::Ready { .. })),
            "{msgs:?}"
        );
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&runtime);
        let _ = std::fs::remove_dir_all(&cwd);
    }

    /// `ctx.nav` answers from the mesh sent once; `entity.nav` reads the
    /// agent's state and its writes come back as a `NavEdit`.
    #[test]
    fn scripts_find_paths_and_steer_nav_agents_through_the_bridge() {
        use glam::Vec3;
        let Some(python) = python() else {
            eprintln!("no python; skipping");
            return;
        };
        let dir = std::env::temp_dir().join(format!("oberon_bridge_nav_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("guard.py");
        std::fs::write(
            &script,
            "def update(entity, ctx):\n    \
             path = ctx.nav.path((-3, 0, -3), (3, 0, -3))\n    \
             entity.attributes['ready'] = ctx.nav.ready\n    \
             entity.attributes['corners'] = len(path) if path else 0\n    \
             entity.attributes['speed'] = entity.nav.speed\n    \
             entity.nav.go('Intruder')\n    \
             entity.nav.speed = 2.0\n",
        )
        .unwrap();
        // A floor with a wall across it: the way round has corners.
        let (mut v, mut t) = (Vec::new(), Vec::new());
        let mut add_box = |lo: Vec3, hi: Vec3| {
            let base = u32::try_from(v.len()).unwrap();
            for i in 0..8u8 {
                v.push(Vec3::new(
                    if i & 1 == 0 { lo.x } else { hi.x },
                    if i & 2 == 0 { lo.y } else { hi.y },
                    if i & 4 == 0 { lo.z } else { hi.z },
                ));
            }
            for f in [
                [0, 2, 1],
                [1, 2, 3],
                [4, 5, 6],
                [5, 7, 6],
                [0, 1, 4],
                [1, 5, 4],
                [2, 6, 3],
                [3, 6, 7],
                [0, 4, 2],
                [2, 4, 6],
                [1, 3, 5],
                [3, 7, 5],
            ] {
                t.push(f.map(|k: u32| base + k));
            }
        };
        add_box(Vec3::new(-6.0, -1.0, -6.0), Vec3::new(6.0, 0.0, 6.0));
        add_box(Vec3::new(-0.5, 0.0, -6.0), Vec3::new(0.5, 2.0, 3.0));
        let mesh = automata_nav::bake(&v, &t, &[], automata_nav::NavSettings::default()).unwrap();
        let input = FrameInput {
            nav: Some(Arc::new(mesh)),
            ..FrameInput::default()
        };
        let entities = vec![EntityState {
            id: 1,
            name: "Guard".into(),
            script: Some(script.clone()),
            scale: [1.0; 3],
            nav: Some(automata_nav::NavAgent::default()),
            ..EntityState::default()
        }];
        let mut bridge = ScriptBridge::start(python, &dir.join(".oberon"), &dir).unwrap();
        pump(&mut bridge, |m| matches!(m, BridgeMsg::Ready { .. }));
        for frame in 0..2 {
            assert!(bridge.send_frame_with(0.016, 0.016, &[], &entities, &input));
            let msgs = pump(&mut bridge, |m| {
                matches!(m, BridgeMsg::Frame(_) | BridgeMsg::Error { .. })
            });
            let reply = msgs
                .iter()
                .find_map(|m| match m {
                    BridgeMsg::Frame(r) => Some(r.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{msgs:?}"));
            let w = reply.writes.iter().find(|w| w.id == 1).unwrap();
            let attrs = w.attributes.as_ref().unwrap();
            assert_eq!(attrs["ready"], AttributeValue::Bool(true), "frame {frame}");
            let AttributeValue::Int(corners) = attrs["corners"] else {
                panic!("{attrs:?}");
            };
            // Sent on the first frame only, and still known on the second.
            assert!(corners >= 3, "round the wall on frame {frame}: {corners}");
            assert_eq!(attrs["speed"], AttributeValue::Float(3.5));
            let edit = w.nav.as_ref().unwrap();
            assert_eq!(
                edit.target,
                Some(Some(automata_nav::NavTarget::Entity("Intruder".into())))
            );
            assert_eq!(edit.speed, Some(2.0));
        }
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `entity.ragdoll` reads the ragdoll's state; switching it on and
    /// pushing comes back as a `RagdollEdit`.
    #[test]
    fn scripts_knock_ragdolls_over_through_the_bridge() {
        let Some(python) = python() else {
            eprintln!("no python; skipping");
            return;
        };
        let dir = std::env::temp_dir().join(format!("oberon_bridge_rag_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("robot.py");
        std::fs::write(
            &script,
            "def update(entity, ctx):\n    \
             rag = entity.ragdoll\n    \
             entity.attributes['limp'] = rag.limp\n    \
             entity.attributes['hips'] = rag.hips[1]\n    \
             entity.attributes['mass'] = rag.mass\n    \
             rag.on(push=(0, 0, -40), bone='Chest')\n    \
             rag.stiffness = 0.5\n",
        )
        .unwrap();
        let rag = automata_scene::RagdollStatus {
            ragdoll: automata_scene::Ragdoll::default(),
            limp: true,
            weight: 1.0,
            resting: false,
            hips: Some(glam::Vec3::new(0.0, 0.25, 0.0)),
        };
        let entities = vec![EntityState {
            id: 1,
            name: "Robot".into(),
            script: Some(script.clone()),
            scale: [1.0; 3],
            rag: Some(rag),
            ..EntityState::default()
        }];
        let mut bridge = ScriptBridge::start(python, &dir.join(".oberon"), &dir).unwrap();
        pump(&mut bridge, |m| matches!(m, BridgeMsg::Ready { .. }));
        assert!(bridge.send_frame_with(0.016, 0.016, &[], &entities, &FrameInput::default()));
        let msgs = pump(&mut bridge, |m| {
            matches!(m, BridgeMsg::Frame(_) | BridgeMsg::Error { .. })
        });
        let reply = msgs
            .iter()
            .find_map(|m| match m {
                BridgeMsg::Frame(r) => Some(r.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{msgs:?}"));
        let w = reply.writes.iter().find(|w| w.id == 1).unwrap();
        let attrs = w.attributes.as_ref().unwrap();
        assert_eq!(attrs["limp"], AttributeValue::Bool(true));
        assert_eq!(attrs["hips"], AttributeValue::Float(0.25));
        assert_eq!(attrs["mass"], AttributeValue::Float(70.0));
        let edit = w.rag.as_ref().unwrap();
        assert_eq!(edit.active, Some(true));
        assert_eq!(edit.stiffness, Some(0.5));
        assert_eq!(edit.mass, None);
        assert_eq!(
            edit.pushes,
            [automata_scene::RagdollPush {
                bone: Some("Chest".into()),
                impulse: glam::Vec3::new(0.0, 0.0, -40.0),
            }]
        );
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `entity.sprite` reads the sprite's clip and flips; playing a clip
    /// and flipping it come back as a sprite edit.
    #[test]
    fn scripts_play_sprite_clips_through_the_bridge() {
        let Some(python) = python() else {
            eprintln!("no python; skipping");
            return;
        };
        let dir = std::env::temp_dir().join(format!("oberon_bridge_spr_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("hero.py");
        std::fs::write(
            &script,
            "def update(entity, ctx):\n    \
             spr = entity.sprite\n    \
             entity.attributes['was'] = spr.clip\n    \
             entity.attributes['n'] = len(spr.clips)\n    \
             entity.attributes['fx'] = spr.flip_x\n    \
             spr.play('run')\n    \
             spr.flip_x = True\n    \
             spr.color = (1, 0, 0)\n",
        )
        .unwrap();
        let mut sprite = automata_scene::Sprite2D {
            columns: 4,
            clips: vec![
                automata_scene::SpriteClip::new("idle", 0, 1, 8.0),
                automata_scene::SpriteClip::new("run", 2, 3, 8.0),
            ],
            play: "idle".into(),
            ..automata_scene::Sprite2D::default()
        };
        sprite.play_clip("idle", true);
        let entities = vec![EntityState {
            id: 1,
            name: "Hero".into(),
            script: Some(script.clone()),
            scale: [1.0; 3],
            spr: Some(sprite),
            ..EntityState::default()
        }];
        let mut bridge = ScriptBridge::start(python, &dir.join(".oberon"), &dir).unwrap();
        pump(&mut bridge, |m| matches!(m, BridgeMsg::Ready { .. }));
        assert!(bridge.send_frame_with(0.016, 0.016, &[], &entities, &FrameInput::default()));
        let msgs = pump(&mut bridge, |m| {
            matches!(m, BridgeMsg::Frame(_) | BridgeMsg::Error { .. })
        });
        let reply = msgs
            .iter()
            .find_map(|m| match m {
                BridgeMsg::Frame(r) => Some(r.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{msgs:?}"));
        let w = reply.writes.iter().find(|w| w.id == 1).unwrap();
        let attrs = w.attributes.as_ref().unwrap();
        assert_eq!(attrs["was"], AttributeValue::Text("idle".into()));
        assert_eq!(attrs["n"], AttributeValue::Int(2));
        assert_eq!(attrs["fx"], AttributeValue::Bool(false));
        let edit = w.spr.as_ref().unwrap();
        assert_eq!(edit.play, Some(("run".into(), false)));
        assert_eq!(edit.flip_x, Some(true));
        assert_eq!(edit.color, Some([1.0, 0.0, 0.0, 1.0]));
        assert!(!edit.stop);
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_sprite_writes_are_cleaned_up() {
        let w = Json::parse(
            r#"{"play": [3], "frame": -1, "size": [0, 2], "color": [1, 0, 0], "layer": 2, "flip_y": 1}"#,
        )
        .unwrap();
        let edit = super::parse_spr(&w).unwrap();
        assert_eq!(edit.play, None, "a clip is named");
        assert_eq!(edit.frame, None, "no negative frames");
        assert_eq!(edit.size, None, "sizes are positive");
        assert_eq!(edit.color, Some([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(edit.layer, Some(2));
        assert_eq!(edit.flip_y, None, "not a bool");
        assert!(super::parse_spr(&Json::Int(1)).is_none());
    }

    #[test]
    fn video_state_goes_out_and_requests_come_back() {
        let view = super::VideoView {
            clip: "intro.webm".into(),
            target: automata_core::VideoTarget::Screen,
            state: None,
        };
        let text = super::vid_state_json(&view).dump();
        assert!(text.contains("\"clip\":\"intro.webm\""), "{text}");
        assert!(text.contains("\"target\":\"screen\""), "{text}");
        assert!(text.contains("\"state\":null"), "{text}");
        let w = Json::parse(
            r#"[["pause"], ["seek", 2.5], ["seek", -1], ["seek"], ["fly"], 3, ["skip"]]"#,
        )
        .unwrap();
        assert_eq!(
            super::parse_vid(&w),
            vec![
                super::VideoWrite::Pause,
                super::VideoWrite::Seek(2.5),
                super::VideoWrite::Seek(0.0),
                super::VideoWrite::Skip,
            ]
        );
        assert_eq!(super::parse_vid(&Json::Int(1)), Vec::new());
    }

    #[test]
    fn bad_ragdoll_writes_are_cleaned_up() {
        let w =
            Json::parse(r#"{"on": 1, "mass": 80, "push": [[[1, 2, 3], null], [["x"], "Head"]]}"#)
                .unwrap();
        let edit = super::parse_rag(&w).unwrap();
        assert_eq!(edit.active, None, "not a bool");
        assert_eq!(edit.mass, Some(80.0));
        assert_eq!(edit.pushes.len(), 1);
        assert_eq!(edit.pushes[0].bone, None);
    }

    /// `ctx.ai` (the shared script API's AI helpers) sees through the
    /// frame's colliders: walls block sight, and the cone ignores what's
    /// behind. Noises are heard once, and state machines run.
    #[test]
    fn scripts_see_hear_and_think_through_the_bridge() {
        let Some(python) = python() else {
            eprintln!("no python; skipping");
            return;
        };
        let dir = std::env::temp_dir().join(format!("oberon_bridge_ai_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("guard.py");
        std::fs::write(
            &script,
            "def start(entity, ctx):\n    \
             entity.state['brain'] = ctx.ai.state_machine({\n        \
             'idle': lambda e, c: 'alert' if c.ai.can_see(e, 'Front') else None,\n        \
             'alert': lambda e, c: None}, initial='idle')\n\n\
             def update(entity, ctx):\n    \
             for name in ('Front', 'Behind', 'Walled'):\n        \
             entity.attributes[name] = ctx.ai.can_see(entity, name)\n    \
             if ctx.time.frame == 1:\n        \
             ctx.ai.noise((0, 0, -5), radius=10, kind='shot')\n    \
             entity.attributes['heard'] = len(ctx.ai.hear(entity, kinds='shot'))\n    \
             entity.attributes['state'] = entity.state['brain'].update(entity, ctx)\n",
        )
        .unwrap();
        let target = |id: u64, name: &str, position: [f32; 3]| EntityState {
            id,
            name: name.into(),
            position,
            scale: [1.0; 3],
            ..EntityState::default()
        };
        let entities = vec![
            EntityState {
                script: Some(script.clone()),
                ..target(1, "Guard", [0.0; 3])
            },
            target(2, "Front", [0.0, 0.0, -8.0]),
            target(3, "Behind", [0.0, 0.0, 8.0]),
            target(4, "Walled", [-4.0, 0.0, -6.0]),
            target(5, "Wall", [-2.0, 0.0, -3.0]),
        ];
        let ball = |id: u64, center: [f32; 3]| ColliderShape::Ball {
            id,
            center,
            radius: 0.5,
        };
        let input = FrameInput {
            colliders: vec![
                ball(2, [0.0, 1.0, -8.0]),
                ball(3, [0.0, 1.0, 8.0]),
                ball(4, [-4.0, 1.0, -6.0]),
                ColliderShape::Cuboid {
                    id: 5,
                    center: [-2.0, 1.0, -3.0],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    half: [1.0, 2.0, 0.2],
                },
            ],
            ..FrameInput::default()
        };
        let mut bridge = ScriptBridge::start(python, &dir.join(".oberon"), &dir).unwrap();
        pump(&mut bridge, |m| matches!(m, BridgeMsg::Ready { .. }));
        for (frame, heard) in [(1, 1), (2, 0)] {
            assert!(bridge.send_frame_with(0.016, 0.016, &[], &entities, &input));
            let msgs = pump(&mut bridge, |m| {
                matches!(m, BridgeMsg::Frame(_) | BridgeMsg::Error { .. })
            });
            let reply = msgs
                .iter()
                .find_map(|m| match m {
                    BridgeMsg::Frame(r) => Some(r.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{msgs:?}"));
            let w = reply.writes.iter().find(|w| w.id == 1).unwrap();
            let attrs = w.attributes.as_ref().unwrap();
            assert_eq!(attrs["Front"], AttributeValue::Bool(true), "frame {frame}");
            assert_eq!(
                attrs["Behind"],
                AttributeValue::Bool(false),
                "frame {frame}"
            );
            assert_eq!(
                attrs["Walled"],
                AttributeValue::Bool(false),
                "frame {frame}"
            );
            assert_eq!(attrs["heard"], AttributeValue::Int(heard), "frame {frame}");
            assert_eq!(attrs["state"], AttributeValue::Text("alert".into()));
        }
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn script_rays_can_be_limited_to_layers() {
        let Some(python) = python() else {
            eprintln!("no python; skipping");
            return;
        };
        let dir = std::env::temp_dir().join(format!("oberon_bridge_layers_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("eye.py");
        std::fs::write(
            &script,
            "def update(entity, ctx):\n    \
             for key, layers in (('any', None), ('world', ['World']), \
             ('default', ['Default']), ('nothing', ['Nope'])):\n        \
             hit = ctx.physics.raycast((0, 0, 0), (0, 0, -1), 50, layers=layers)\n        \
             entity.attributes[key] = hit.entity.name if hit else ''\n",
        )
        .unwrap();
        let target = |id: u64, name: &str, position: [f32; 3]| EntityState {
            id,
            name: name.into(),
            position,
            scale: [1.0; 3],
            ..EntityState::default()
        };
        let entities = vec![
            EntityState {
                script: Some(script.clone()),
                ..target(1, "Eye", [0.0, 0.0, 5.0])
            },
            target(2, "Crate", [0.0, 0.0, -3.0]),
            target(3, "Wall", [0.0, 0.0, -8.0]),
        ];
        let ball = |id: u64, center: [f32; 3]| ColliderShape::Ball {
            id,
            center,
            radius: 0.5,
        };
        let input = FrameInput {
            colliders: vec![ball(2, [0.0, 0.0, -3.0]), ball(3, [0.0, 0.0, -8.0])],
            layer_names: vec!["Default".into(), "Player".into(), "World".into()],
            collider_layers: vec![(3, 1 << 2)],
            ..FrameInput::default()
        };
        let mut bridge = ScriptBridge::start(python, &dir.join(".oberon"), &dir).unwrap();
        pump(&mut bridge, |m| matches!(m, BridgeMsg::Ready { .. }));
        assert!(bridge.send_frame_with(0.016, 0.016, &[], &entities, &input));
        let msgs = pump(&mut bridge, |m| {
            matches!(m, BridgeMsg::Frame(_) | BridgeMsg::Error { .. })
        });
        let reply = msgs
            .iter()
            .find_map(|m| match m {
                BridgeMsg::Frame(r) => Some(r.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{msgs:?}"));
        let attrs = reply.writes[0].attributes.clone().unwrap();
        let text = |k: &str| attrs[k].clone();
        assert_eq!(text("any"), AttributeValue::Text("Crate".into()));
        assert_eq!(text("world"), AttributeValue::Text("Wall".into()));
        assert_eq!(text("default"), AttributeValue::Text("Crate".into()));
        assert_eq!(text("nothing"), AttributeValue::Text(String::new()));
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn script_rays_can_see_what_a_player_saw() {
        let Some(python) = python() else {
            eprintln!("no python; skipping");
            return;
        };
        let dir = std::env::temp_dir().join(format!("oberon_bridge_rewind_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("gun.py");
        std::fs::write(
            &script,
            "def update(entity, ctx):\n    \
             for key, at in (('now', None), ('ann', 7), ('bo', 8)):\n        \
             hit = ctx.physics.raycast((0, 0, 0), (0, 0, -1), 50, at=at)\n        \
             entity.attributes[key] = hit.entity.name if hit else ''\n",
        )
        .unwrap();
        let target = |id: u64, name: &str, position: [f32; 3]| EntityState {
            id,
            name: name.into(),
            position,
            scale: [1.0; 3],
            ..EntityState::default()
        };
        let entities = vec![
            EntityState {
                script: Some(script.clone()),
                ..target(1, "Gun", [0.0, 0.0, 5.0])
            },
            target(2, "Runner", [2.0, 0.0, -3.0]),
            target(3, "Wall", [0.0, 0.0, -8.0]),
        ];
        let ball = |id: u64, center: [f32; 3]| ColliderShape::Ball {
            id,
            center,
            radius: 0.5,
        };
        // On Ann's (player 7's) screen the runner was still 2 m to the left,
        // in the line of fire; Bo's isn't rewound.
        let input = FrameInput {
            colliders: vec![ball(2, [2.0, 0.0, -3.0]), ball(3, [0.0, 0.0, -8.0])],
            rewinds: vec![(7, vec![(2, [-2.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0])])],
            ..FrameInput::default()
        };
        let mut bridge = ScriptBridge::start(python, &dir.join(".oberon"), &dir).unwrap();
        pump(&mut bridge, |m| matches!(m, BridgeMsg::Ready { .. }));
        assert!(bridge.send_frame_with(0.016, 0.016, &[], &entities, &input));
        let msgs = pump(&mut bridge, |m| {
            matches!(m, BridgeMsg::Frame(_) | BridgeMsg::Error { .. })
        });
        let reply = msgs
            .iter()
            .find_map(|m| match m {
                BridgeMsg::Frame(r) => Some(r.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{msgs:?}"));
        let attrs = reply.writes[0].attributes.clone().unwrap();
        let text = |k: &str| attrs[k].clone();
        assert_eq!(text("now"), AttributeValue::Text("Wall".into()));
        assert_eq!(text("ann"), AttributeValue::Text("Runner".into()));
        assert_eq!(text("bo"), AttributeValue::Text("Wall".into()));
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saves_and_settings_live_in_the_project() {
        let Some(python) = python() else {
            eprintln!("no python; skipping");
            return;
        };
        let dir = std::env::temp_dir().join(format!("oberon_bridge_save_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("saver.py");
        std::fs::write(
            &script,
            "def start(entity, ctx):\n    ctx.save['coins'] = ctx.save.get('coins', 0) + 12\n    \
             entity.attributes['gfx'] = ctx.settings.graphics\n    \
             ctx.settings.graphics = 'low'\n    ctx.settings.volume = 0.25\n",
        )
        .unwrap();
        let entities = vec![EntityState {
            id: 1,
            name: "Saver".into(),
            script: Some(script.clone()),
            scale: [1.0; 3],
            ..EntityState::default()
        }];
        let input = FrameInput {
            graphics: "medium",
            ..FrameInput::default()
        };
        for run in 1..=2 {
            let mut bridge = ScriptBridge::start(python, &dir.join(".oberon"), &dir).unwrap();
            pump(&mut bridge, |m| matches!(m, BridgeMsg::Ready { .. }));
            assert!(bridge.send_frame_with(0.016, 0.016, &[], &entities, &input));
            let msgs = pump(&mut bridge, |m| matches!(m, BridgeMsg::Frame(_)));
            let reply = msgs
                .iter()
                .find_map(|m| match m {
                    BridgeMsg::Frame(r) => Some(r.clone()),
                    _ => None,
                })
                .unwrap();
            assert_eq!(
                reply.settings,
                PlayerSettings {
                    volume: Some(0.25),
                    graphics: Some(automata_renderer::GraphicsQuality::Low),
                    render_scale: None,
                },
                "{msgs:?}"
            );
            // The first run sees Play's preset; the second the saved one.
            let gfx = reply.writes[0].attributes.as_ref().unwrap()["gfx"].clone();
            let want = if run == 1 { "medium" } else { "low" };
            assert_eq!(gfx, AttributeValue::Text(want.into()));
            drop(bridge.stop());
            let saved =
                std::fs::read_to_string(dir.join(".oberon/save/saves/default.json")).unwrap();
            assert!(
                saved.contains(&format!("\"coins\": {}", 12 * run)),
                "{saved}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn runs_scripts_and_reports_errors() {
        let Some(python) = python() else {
            eprintln!("no python; skipping");
            return;
        };
        let dir = std::env::temp_dir().join(format!("oberon_bridge_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mover = dir.join("mover.py");
        std::fs::write(
            &mover,
            "def start(entity, ctx):\n    print('hello', entity.name)\n\n\
             def update(entity, ctx):\n    x, y, z = entity.transform.position\n    \
             entity.transform.position = (x + 1.0, y, z)\n    \
             entity.attributes['ticks'] = entity.attributes.get('ticks', 0) + 1\n    \
             if ctx.input.pressed('space'):\n        entity.character_velocity = (0, 5, 0)\n",
        )
        .unwrap();
        let broken = dir.join("broken.py");
        std::fs::write(&broken, "def update(entity, ctx):\n    return 1 / 0\n").unwrap();

        let mut bridge = ScriptBridge::start(python, &dir.join(".oberon"), &dir).unwrap();
        let msgs = pump(&mut bridge, |m| matches!(m, BridgeMsg::Ready { .. }));
        assert!(msgs.iter().any(|m| matches!(m, BridgeMsg::Ready { .. })));

        let entities = vec![
            EntityState {
                id: 1,
                name: "Hero".into(),
                script: Some(mover.clone()),
                velocity: Some([0.0; 3]),
                scale: [1.0; 3],
                ..EntityState::default()
            },
            EntityState {
                id: 2,
                name: "Bad".into(),
                script: Some(broken.clone()),
                ..EntityState::default()
            },
        ];
        assert!(bridge.send_frame(0.016, 0.016, &["space"], &entities));
        assert!(bridge.busy());
        assert!(
            !bridge.send_frame(0.016, 0.032, &[], &entities),
            "one frame in flight"
        );
        let msgs = pump(&mut bridge, |m| matches!(m, BridgeMsg::Frame(_)));
        assert!(!bridge.busy());
        assert!(
            msgs.iter()
                .any(|m| matches!(m, BridgeMsg::Log { msg, .. } if msg == "hello Hero")),
            "{msgs:?}"
        );
        let err = msgs
            .iter()
            .find_map(|m| match m {
                BridgeMsg::Error {
                    file,
                    line,
                    traceback,
                    ..
                } => Some((file.clone(), *line, traceback.clone())),
                _ => None,
            })
            .expect("error reported");
        assert_eq!(err.0, broken);
        assert_eq!(err.1, 2);
        assert!(
            err.2.contains("ZeroDivisionError")
                && !err.2.contains("bridge.py")
                && !err.2.contains(SCRIPT_API_FILE),
            "{}",
            err.2
        );
        let writes = msgs
            .iter()
            .find_map(|m| match m {
                BridgeMsg::Frame(w) => Some(w.writes.clone()),
                _ => None,
            })
            .unwrap();
        let hero = writes.iter().find(|w| w.id == 1).unwrap();
        assert_eq!(hero.position, Some([1.0, 0.0, 0.0]));
        assert_eq!(hero.velocity, Some([0.0, 5.0, 0.0]));
        assert_eq!(
            hero.attributes.as_ref().unwrap()["ticks"],
            AttributeValue::Int(1)
        );
        assert!(
            writes.iter().all(|w| w.id != 2),
            "a broken script writes nothing"
        );

        let leftover = bridge.stop();
        assert!(leftover
            .iter()
            .all(|m| !matches!(m, BridgeMsg::Error { .. })));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
