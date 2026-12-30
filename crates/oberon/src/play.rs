//! Play mode: simulate the scene without touching the edited document.
//!
//! Pressing Play snapshots the document into a [`PlaySession`]: a live ECS
//! world (the same one the game runtime builds from a scene file) plus a 3D
//! physics world. Each frame the session steps physics at a fixed rate and
//! copies the simulated transforms into its own display copy of the document,
//! so the hierarchy, inspector and overlays show the running state. Stop drops
//! the session; the edited document was never modified, so nothing needs to be
//! restored.

#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use automata_audio::AudioEngine;
use automata_core::audio_source::{AudioCommand, AudioSource, AudioSourcePlayer};
use automata_core::{Attributes, TransformData};
use automata_physics::{
    BodyType, CharacterController, CharacterVelocity, PhysicsWorld3D, RigidBody, WorldShape,
};
use automata_renderer::Camera3D;
use automata_scene::{Entity, Name, Scene, Transform};
use glam::Vec3;

use crate::bridge::{
    AttachWrite, AudioWrite, ColliderShape, EntityState, EntityWrite, FrameInput, FrameReply,
    HudItem, MeshTris, SpawnRequest,
};
use crate::doc::Document;

/// The fixed physics timestep (seconds).
pub const TIMESTEP: f32 = 1.0 / 60.0;

/// The most physics steps run in one frame (avoids a spiral of death after a
/// long stall, e.g. while the window is being dragged).
const MAX_STEPS: u32 = 5;

/// How many recent projectile hits Play keeps for scripts (a frame's worth
/// even in a big volley).
const SHOT_HITS_KEPT: usize = 1024;

/// Firing projectiles in Play: new shots are spawned like a script's
/// `ctx.scene.spawn` (so they show in the scripts' view), extra parked
/// ones despawned the same way.
struct PlayShots<'a>(&'a mut PlaySession);

impl automata_physics::ShotSpawner for PlayShots<'_> {
    fn world(&mut self) -> &mut automata_scene::SceneWorld {
        self.0.scene.world_mut()
    }

    fn spawn_shot(&mut self, request: &automata_physics::FireRequest) -> Result<Entity, String> {
        let id = self.0.spawn_prefab(&SpawnRequest {
            prefab: request.prefab.clone(),
            position: Some(request.position.to_array()),
            ..SpawnRequest::default()
        })?;
        self.0
            .entity_of(id)
            .ok_or_else(|| format!("{}: its first entity has no transform", request.prefab))
    }

    fn despawn_shot(&mut self, entity: Entity) {
        self.0.despawn(entity);
    }
}

/// Player walking speed (m/s); sprinting doubles it.
const WALK_SPEED: f32 = 5.0;
/// Upward speed of a jump (m/s).
const JUMP_SPEED: f32 = 7.0;
/// Gravity applied to characters (m/s²). Kinematic characters are not
/// affected by the physics world's gravity, so the session integrates it.
const CHARACTER_GRAVITY: f32 = 20.0;
/// How fast Force-Zone drift dies away in the air (per second): a steady
/// wind of `a` m/s² carries a falling character at about `a / 1` m/s.
const ZONE_FADE_AIR: f32 = 1.0;
/// ... and on the ground, where feet grip (`a / 4` m/s).
const ZONE_FADE_GROUND: f32 = 4.0;

/// The player's controls for this frame (set by the app from the keyboard).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PlayInput {
    /// Forward (+1) / back (-1), relative to the camera.
    pub forward: f32,
    /// Right (+1) / left (-1), relative to the camera.
    pub right: f32,
    /// Jump held.
    pub jump: bool,
    /// Sprint held.
    pub sprint: bool,
    /// The view camera's yaw (radians): movement is camera-relative.
    pub camera_yaw: f32,
}

impl PlayInput {
    /// As a replay keeps it: forward, right, jump, sprint, camera yaw.
    #[must_use]
    pub fn controls(&self) -> [f32; 5] {
        [
            self.forward,
            self.right,
            if self.jump { 1.0 } else { 0.0 },
            if self.sprint { 1.0 } else { 0.0 },
            self.camera_yaw,
        ]
    }

    /// Back from [`Self::controls`].
    #[must_use]
    pub fn from_controls(c: [f32; 5]) -> Self {
        Self {
            forward: c[0],
            right: c[1],
            jump: c[2] > 0.5,
            sprint: c[3] > 0.5,
            camera_yaw: c[4],
        }
    }
}

/// A fingerprint of the document as Play runs it (16 hex digits), unsaved
/// edits and all: replays made in Play carry it in their build.
#[must_use]
pub fn doc_fingerprint(doc: &Document) -> String {
    let text = doc.to_ron().unwrap_or_default();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// A script's video request as a [`automata_core::VideoCommand`].
fn video_command(entity: Entity, op: crate::bridge::VideoWrite) -> automata_core::VideoCommand {
    use crate::bridge::VideoWrite;
    use automata_core::VideoCommand;
    match op {
        VideoWrite::Play => VideoCommand::Play(entity),
        VideoWrite::Pause => VideoCommand::Pause(entity),
        VideoWrite::Resume => VideoCommand::Resume(entity),
        VideoWrite::Stop => VideoCommand::Stop(entity),
        VideoWrite::Skip => VideoCommand::Skip(entity),
        VideoWrite::Seek(t) => VideoCommand::Seek(entity, t),
    }
}

/// A character-controlled entity and its vertical speed.
#[derive(Debug, Clone, Copy)]
struct Character {
    entity: Entity,
    vertical: f32,
    /// Sideways speed from Force Zones (wind, currents, a pad's sideways
    /// part), dying away once out of them.
    drift: Vec3,
    /// Whether this frame's jump-pad launch is already taken.
    launch_taken: bool,
    /// A launch from the last frame's final step, not taken yet (the new
    /// frame clears the physics world's).
    pending_launch: Option<Vec3>,
    /// A 2D (side-view) character: walks along X, jumps along Y in the
    /// 2D physics world.
    two_d: bool,
}

/// What Show Colliders draws: each world's outlines and contacts.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ColliderLines {
    /// The 3D world's.
    pub world3d: automata_physics::DebugLines,
    /// The 2D world's (on z = 0).
    pub world2d: automata_physics::DebugLines,
}

/// A running simulation of a document.
pub struct PlaySession {
    /// The document as simulated (shown by the UI while playing).
    pub doc: Document,
    scene: Scene,
    physics: PhysicsWorld3D,
    /// Sprites' and tilemaps' world (entities with a 2D collider).
    physics2d: automata_physics::PhysicsWorld2D,
    /// `(entity index in doc, ECS entity)` for every entity with a transform.
    map: Vec<(usize, Entity)>,
    accumulator: f32,
    /// The world's time scale and freezes (`ctx.time.scale`).
    pub clock: automata_scene::GameClock,
    /// Recent projectile hits for scripts, numbered, newest last.
    shot_hits: std::collections::VecDeque<crate::bridge::ShotHitView>,
    /// Projectile hits so far (the next one's number less one).
    shot_hit_count: u64,
    /// Firing problems already told (once each per session).
    shot_problems: HashSet<String>,
    /// Seconds per physics step: the scene's Physics Settings rate, or
    /// [`TIMESTEP`].
    pub timestep: f32,
    /// Shows bodies between physics steps; on when the editor draws Play
    /// (see [`Self::set_smoothing`]) and the scene doesn't turn it off.
    smoothing: automata_physics::MotionSmoothing,
    smooth: bool,
    /// Whether the simulation is paused.
    pub paused: bool,
    /// Simulated seconds since Play.
    pub elapsed: f32,
    /// Physics steps run since Play.
    pub steps: u64,
    /// The player's controls (applied to every character controller).
    pub input: PlayInput,
    characters: Vec<Character>,
    /// Entities with a behaviour script: Python drives them (characters
    /// with a script skip the built-in WASD controller).
    scripted: HashSet<Entity>,
    /// Plays the scene's Audio Sources.
    sources: AudioSourcePlayer,
    /// Sound commands from scripts, applied by [`Self::update_audio`].
    audio_commands: Vec<AudioCommand>,
    /// Plays the scene's Video Players.
    videos: automata_core::VideoPlayback,
    /// Video requests from scripts, applied by [`Self::update_audio`].
    video_commands: Vec<automata_core::VideoCommand>,
    /// A key or click asked to skip the full-screen video this frame.
    skip_video: bool,
    /// A skip key (Enter, Space, a pad's Start or A) asked to skip the
    /// cutscene this frame.
    skip_cutscene: bool,
    /// Plays cutscenes' sounds.
    cutscene_audio: automata_core::cutscene::CutsceneAudio,
    /// Cutscenes' sound requests, played by [`Self::update_audio`].
    cutscene_cues: Vec<automata_scene::CutsceneCue>,
    /// The weather's rain, wind and thunder.
    weather_audio: automata_core::weather::WeatherAudio,
    /// The weather's sounds since the audio last ran: the latest levels,
    /// every strike, and how much time passed.
    weather_sound: (automata_scene::WeatherFrame, f32),
    /// Problems for the Console, handed over by [`Self::update_audio`].
    problems: Vec<String>,
    /// Whether the console was told the server decides the weather.
    weather_remote_told: bool,
    /// The big world streaming in cells, if the scene has a World
    /// Streamer.
    streaming: automata_core::world_stream::Streaming,
    /// Every world's memory, for the next frame's `ctx.world` (a script
    /// asked to save).
    world_memory: Option<Vec<(String, String)>>,
    /// Cell entities that came in, in the display document and the
    /// scripts' view while their cell is loaded.
    streamed: HashSet<Entity>,
    /// [`Self::elapsed`] when videos last advanced (their clock).
    video_clock: f32,
    /// What scripts drew on the HUD in their latest frame.
    pub hud: Vec<HudItem>,
    /// A cursor lock request from a script, taken by the app.
    pub lock_request: Option<bool>,
    /// Whether a script turned on Show Colliders (`ctx.physics.debug`).
    pub script_debug: bool,
    /// Collision triangles of mesh / convex-hull colliders by shape key,
    /// read out of the physics world once (scripts raycast against them).
    mesh_tris: std::cell::RefCell<HashMap<u64, std::sync::Arc<MeshTris>>>,
    /// The graphics preset the game's settings ask for
    /// (`ctx.settings.graphics`); Play renders at it instead of the
    /// editor's preset.
    pub graphics: Option<automata_renderer::GraphicsQuality>,
    /// The render scale the game's settings ask for
    /// (`ctx.settings.render_scale`); Play renders at it instead of the
    /// editor's scale.
    pub render_scale: Option<f32>,
    /// The master volume the game's settings ask for.
    volume: Option<f32>,
    /// The master volume last given to the audio engine.
    applied_volume: Option<f32>,
    /// The scene's navigation mesh (loaded or baked at Play), if any.
    nav: Option<std::sync::Arc<automata_nav::NavMesh>>,
    /// What getting the navigation mesh ready had to say (for the
    /// Console), taken by the app.
    pub nav_warning: Option<String>,
    /// What became of the last reply's spawns, for the next frame's
    /// [`FrameInput::spawned`].
    spawned: Vec<(i64, Result<u64, String>)>,
    /// The game's network session (`ctx.net`).
    pub net: crate::net::PlayNet,
    /// Physics worlds scripts saved (`ctx.physics.snapshot()`), by the
    /// runner's token.
    snapshots: HashMap<i64, PlaySnapshot>,
    /// The steps the last reply's snapshots were taken at, for the next
    /// frame's [`FrameInput::snapshots_taken`].
    snapshots_taken: Vec<(i64, u64)>,
}

/// Both physics worlds as a script saved them.
#[derive(Clone)]
struct PlaySnapshot {
    world3d: automata_physics::PhysicsState3D,
    world2d: automata_physics::PhysicsState2D,
}

/// Network games make and remove copies of other machines' objects here.
impl automata_core::net::NetHost for PlaySession {
    fn world(&mut self) -> &mut automata_scene::SceneWorld {
        self.scene.world_mut()
    }

    fn spawn_prefab(&mut self, prefab: &str) -> Result<Entity, String> {
        let request = SpawnRequest {
            prefab: prefab.to_string(),
            ..SpawnRequest::default()
        };
        let id = PlaySession::spawn_prefab(self, &request)?;
        self.entity_of(id)
            .ok_or_else(|| format!("{prefab}: its root has no transform"))
    }

    fn despawn(&mut self, entity: Entity) {
        PlaySession::despawn(self, entity);
    }

    fn move_object(&mut self, entity: Entity, displacement: glam::Vec3) {
        let world = self.scene.world_mut();
        if self
            .physics
            .drive_character(world, entity, displacement)
            .is_none()
        {
            if let Ok(mut t) = world.get::<&mut automata_scene::Transform>(entity) {
                t.position += displacement;
            }
        }
    }

    fn place_object(&mut self, entity: Entity, position: glam::Vec3) {
        self.physics
            .place_character(self.scene.world_mut(), entity, position);
    }
}

/// The document as simulated (a play copy) and its ECS scene, with
/// model paths pinned to the document's folder.
fn simulated_scene(doc: &Document) -> (Document, Scene) {
    let display = doc.play_copy();
    let mut scene = Scene::new();
    let mut file = display.to_scene_file();
    for entity in &mut file.entities {
        pin_paths(doc, entity);
    }
    file.apply_to_world(scene.world_mut());
    (display, scene)
}

/// The scene as Play simulates it, as scene-file text, with model paths
/// pinned to the document's folder: what extra players' windows load
/// (see [`crate::players`]).
///
/// # Errors
///
/// When the scene can't be written as RON.
pub fn play_scene_ron(doc: &Document) -> Result<String, String> {
    let mut file = doc.play_copy().to_scene_file();
    for entity in &mut file.entities {
        pin_paths(doc, entity);
    }
    file.to_ron().map_err(|e| e.to_string())
}

/// Pins `entity`'s model paths (mesh / hull colliders, models) and clip
/// files to the document's folder, so play needn't rely on the global
/// asset root.
fn pin_paths(doc: &Document, entity: &mut automata_core::EntityData) {
    if let Some(
        automata_physics::Shape3D::Mesh { model } | automata_physics::Shape3D::ConvexHull { model },
    ) = entity.collider_3d.as_mut().map(|c| &mut c.shape)
    {
        *model = doc.resolve(model).to_string_lossy().into_owned();
    }
    if let Some(automata_core::PrimitiveData::Model { path }) =
        entity.mesh_visual.as_mut().map(|m| &mut m.primitive)
    {
        *path = doc.resolve(path).to_string_lossy().into_owned();
    }
    // Clip files play by their file names, which pinning keeps.
    if let Some(animation) = entity.animation.as_mut() {
        for file in &mut animation.clip_files {
            *file = doc.resolve(file).to_string_lossy().into_owned();
        }
    }
    // Scripts see it relative again (see `bridge::cutscene_json`).
    if let Some(player) = entity
        .cutscene_player
        .as_mut()
        .filter(|p| !p.file.trim().is_empty())
    {
        player.file = doc.resolve(&player.file).to_string_lossy().into_owned();
    }
}

impl PlaySession {
    /// Starts a session from the edited document.
    #[must_use]
    pub fn start(doc: &Document) -> Self {
        let (display, mut scene) = simulated_scene(doc);

        // Map document entries to ECS entities by name (the scene file keeps
        // names; duplicates are matched in order of appearance).
        let mut by_name: HashMap<String, Vec<Entity>> = HashMap::new();
        for (entity, name) in &mut scene.world().query::<(Entity, &Name)>() {
            by_name.entry(name.0.clone()).or_default().push(entity);
        }
        for list in by_name.values_mut() {
            // hecs iterates in archetype order; sort by id so duplicates map
            // in spawn order.
            list.sort_by_key(|e| e.id());
            list.reverse(); // pop() takes the earliest
        }
        let mut map = Vec::new();
        for (i, entry) in display.entities.iter().enumerate() {
            if entry.data.transform.is_none() {
                continue;
            }
            if let Some(entity) = by_name.get_mut(entry.name()).and_then(Vec::pop) {
                map.push((i, entity));
            }
        }

        let scripted = map
            .iter()
            .filter(|(i, _)| display.entities[*i].data.script.is_some())
            .map(|&(_, entity)| entity)
            .collect();

        // Nav agents with a controller walk themselves, not by the input.
        let characters = scene
            .world()
            .query::<(Entity, &CharacterController)>()
            .without::<&automata_nav::NavAgent>()
            .iter()
            .map(|(entity, _)| Character {
                entity,
                vertical: 0.0,
                drift: Vec3::ZERO,
                launch_taken: false,
                pending_launch: None,
                two_d: scene
                    .world()
                    .get::<&automata_physics::Collider2D>(entity)
                    .is_ok(),
            })
            .collect();

        let timestep = automata_physics::PhysicsSettings::find(scene.world())
            .map_or(TIMESTEP, |s| s.timestep());
        let mut physics = PhysicsWorld3D::new();
        physics.sync_from_scene(scene.world_mut());
        let mut physics2d = automata_physics::PhysicsWorld2D::new();
        physics2d.sync_from_scene(scene.world_mut());
        let prepared = automata_nav::scene::prepare(scene.world(), &physics, Some(&doc.base_dir()));
        let (nav, nav_warning) = prepared.map_or((None, None), |p| {
            (p.mesh.map(std::sync::Arc::new), p.warning)
        });
        Self {
            doc: display,
            scene,
            physics,
            physics2d,
            map,
            accumulator: 0.0,
            timestep,
            smoothing: automata_physics::MotionSmoothing::new(),
            smooth: false,
            paused: false,
            elapsed: 0.0,
            steps: 0,
            input: PlayInput::default(),
            characters,
            scripted,
            sources: AudioSourcePlayer::new(),
            audio_commands: Vec::new(),
            videos: automata_core::VideoPlayback::new(),
            video_commands: Vec::new(),
            skip_video: false,
            skip_cutscene: false,
            cutscene_audio: automata_core::cutscene::CutsceneAudio::new(),
            cutscene_cues: Vec::new(),
            weather_audio: automata_core::weather::WeatherAudio::default(),
            weather_sound: (automata_scene::WeatherFrame::default(), 0.0),
            problems: Vec::new(),
            weather_remote_told: false,
            streaming: {
                // A world open in the editor plays as edited, saved or not.
                let mut streaming = automata_core::world_stream::Streaming::new();
                streaming.set_unsaved(doc.world_unsaved());
                streaming
            },
            streamed: HashSet::new(),
            world_memory: None,
            clock: automata_scene::GameClock::default(),
            shot_hits: std::collections::VecDeque::new(),
            shot_hit_count: 0,
            shot_problems: HashSet::new(),
            video_clock: 0.0,
            hud: Vec::new(),
            lock_request: None,
            script_debug: false,
            mesh_tris: std::cell::RefCell::default(),
            graphics: None,
            render_scale: None,
            volume: None,
            applied_volume: None,
            nav,
            nav_warning,
            spawned: Vec::new(),
            snapshots: HashMap::new(),
            snapshots_taken: Vec::new(),
            net: crate::net::PlayNet::default(),
        }
    }

    /// The navigation mesh agents walk in this session, if any.
    #[must_use]
    pub fn nav(&self) -> Option<&std::sync::Arc<automata_nav::NavMesh>> {
        self.nav.as_ref()
    }

    /// Where each nav agent is heading: `(position, corners ahead)`, for
    /// the overlay.
    #[must_use]
    pub fn agent_paths(&self) -> Vec<(Vec3, Vec<Vec3>)> {
        self.scene
            .world()
            .query::<(&Transform, &automata_nav::NavAgent)>()
            .iter()
            .filter(|(_, a)| !a.state.arrived)
            .map(|(t, a)| {
                let s = &a.state;
                let ahead = s.path.get(s.next..).unwrap_or_default();
                (t.position, ahead.iter().map(|p| p.position).collect())
            })
            .collect()
    }

    /// Bakes `doc`'s navigation mesh with its Navigation's settings (the
    /// defaults without one) from its static colliders.
    ///
    /// # Errors
    ///
    /// When there's no floor to walk on, or the level is too big.
    pub fn bake_nav(doc: &Document) -> Result<automata_nav::NavMesh, automata_nav::BakeError> {
        let (_, mut scene) = simulated_scene(doc);
        let mut physics = PhysicsWorld3D::new();
        physics.sync_from_scene(scene.world_mut());
        let settings = automata_nav::scene::navigation(scene.world())
            .unwrap_or_default()
            .settings
            .sanitized();
        automata_nav::scene::bake_scene(scene.world(), &physics, settings)
    }

    /// Bakes `doc`'s navigation mesh and saves it next to the scene as
    /// `<scene>.nav.ron`, pointing entity `id`'s Navigation at it (one
    /// undo step). Returns the file and the mesh.
    ///
    /// # Errors
    ///
    /// A message for the Console: the scene isn't saved yet, there's no
    /// floor, or the file can't be written.
    pub fn bake_nav_to_file(
        doc: &mut Document,
        id: u64,
    ) -> Result<(PathBuf, automata_nav::NavMesh), String> {
        let Some(scene_path) = doc.path.clone() else {
            return Err("Save the scene first: the navigation mesh is saved next to it".into());
        };
        let mesh = Self::bake_nav(doc).map_err(|e| format!("Couldn't bake: {e}"))?;
        let stem = scene_path
            .file_stem()
            .and_then(|s| s.to_str())
            .map_or("level", |s| s.trim_end_matches(".scene"));
        let name = format!("{stem}.nav.ron");
        let path = doc.base_dir().join(&name);
        let text = mesh
            .to_ron()
            .map_err(|e| format!("Couldn't save the mesh: {e}"))?;
        std::fs::write(&path, text)
            .map_err(|e| format!("Couldn't save {}: {e}", path.display()))?;
        doc.modify(id, false, |d| {
            if let Some(n) = &mut d.navigation {
                n.file.clone_from(&name);
            }
        });
        Ok((path, mesh))
    }

    /// The document id of a simulated entity.
    fn doc_id(&self, entity: Entity) -> Option<u64> {
        self.map
            .iter()
            .find(|(_, e)| *e == entity)
            .and_then(|&(i, _)| self.doc.entities.get(i))
            .map(|e| e.id)
    }

    /// Mouse-independent frame data for scripts: solid colliders (for
    /// raycasts) and which Audio Sources are playing.
    #[must_use]
    pub fn frame_input(&self) -> FrameInput {
        let to4 = |q: glam::Quat| [q.x, q.y, q.z, q.w];
        let snapshot = self.physics.collider_snapshot();
        let mut meshes: Vec<(u64, std::sync::Arc<MeshTris>)> = Vec::new();
        let mut cache = self.mesh_tris.borrow_mut();
        let colliders = snapshot
            .shapes()
            .into_iter()
            .filter(|(_, _, sensor)| !*sensor)
            .filter_map(|(entity, shape, _)| {
                let id = self.doc_id(entity)?;
                Some(match shape {
                    WorldShape::Cuboid {
                        center,
                        rotation,
                        half_extents,
                    } => ColliderShape::Cuboid {
                        id,
                        center: center.to_array(),
                        rotation: to4(rotation),
                        half: half_extents.to_array(),
                    },
                    WorldShape::Ball { center, radius } => ColliderShape::Ball {
                        id,
                        center: center.to_array(),
                        radius,
                    },
                    WorldShape::Capsule {
                        center,
                        rotation,
                        half_height,
                        radius,
                    } => ColliderShape::Capsule {
                        id,
                        center: center.to_array(),
                        rotation: to4(rotation),
                        half_height,
                        radius,
                    },
                    WorldShape::Mesh {
                        center,
                        rotation,
                        mesh,
                    } => {
                        let tris = match cache.entry(mesh) {
                            std::collections::hash_map::Entry::Occupied(e) => e.get().clone(),
                            std::collections::hash_map::Entry::Vacant(e) => {
                                let (vertices, triangles) = snapshot.mesh_triangles(mesh)?;
                                // Terrains travel as their grid alone.
                                let grid = snapshot.mesh_grid(mesh);
                                let tris = MeshTris {
                                    vertices: vertices.iter().map(glam::Vec3::to_array).collect(),
                                    triangles: if grid.is_some() {
                                        Vec::new()
                                    } else {
                                        triangles
                                    },
                                    grid,
                                };
                                e.insert(std::sync::Arc::new(tris)).clone()
                            }
                        };
                        if !meshes.iter().any(|(k, _)| *k == mesh) {
                            meshes.push((mesh, tris));
                        }
                        ColliderShape::Mesh {
                            id,
                            center: center.to_array(),
                            rotation: to4(rotation),
                            mesh,
                        }
                    }
                })
            })
            .collect();
        drop(cache);
        let playing = self
            .map
            .iter()
            .filter(|(_, e)| self.sources.is_playing(*e))
            .filter_map(|&(i, _)| self.doc.entities.get(i).map(|e| e.id))
            .collect();
        let water = self
            .physics
            .water_surfaces()
            .iter()
            .map(|w| w.pack().to_vec())
            .collect();
        let layers = snapshot.layers();
        let (layer_names, collider_layers) = if layers.len() > 1 {
            (layers.names().iter().map(ToString::to_string).collect(), {
                let members = snapshot.memberships();
                let ids: std::collections::HashMap<Entity, u64> = if members.is_empty() {
                    std::collections::HashMap::new()
                } else {
                    self.map
                        .iter()
                        .filter_map(|&(i, e)| Some((e, self.doc.entities.get(i)?.id)))
                        .collect()
                };
                members
                    .into_iter()
                    .filter_map(|(e, bit)| Some((*ids.get(&e)?, bit)))
                    .collect()
            })
        } else {
            (Vec::new(), Vec::new())
        };
        let queries = crate::bridge::PlayQueries {
            world3d: snapshot,
            world2d: self.physics2d.collider_snapshot(),
            ids: self
                .map
                .iter()
                .filter_map(|&(i, e)| Some((e, self.doc.entities.get(i)?.id)))
                .collect(),
        };
        // On a network game's server: where things were on each player's
        // screen, for `raycast(..., at=player)`.
        let now = f64::from(self.elapsed);
        let replicator = self.net.replicator();
        let rewinds = replicator
            .lagged_players()
            .into_iter()
            .filter_map(|player| {
                let motions = replicator.rewind_motions(self.scene.world(), player, now);
                let moved: Vec<(u64, [f32; 3], [f32; 4])> = motions
                    .into_iter()
                    .filter_map(|(e, (t, r))| Some((self.doc_id(e)?, t.to_array(), to4(r))))
                    .collect();
                (!moved.is_empty()).then_some((player, moved))
            })
            .collect();
        FrameInput {
            colliders,
            collider_layers,
            layer_names,
            rewinds,
            meshes,
            playing,
            water,
            nav: self.nav.clone(),
            spawned: self.spawned.clone(),
            queries: Some(std::sync::Arc::new(queries)),
            physics: Some((
                self.physics.steps(),
                automata_physics::world_hash(&self.physics, &self.physics2d),
            )),
            snapshots_taken: self.snapshots_taken.clone(),
            cutscene: crate::bridge::cutscene_json(self.scene.world(), &self.doc.base_dir()),
            weather: crate::bridge::weather_json(self.scene.world()),
            world: crate::bridge::world_json(&self.streaming, self.world_memory.as_deref()),
            clock: Some(self.clock),
            projectiles: crate::bridge::projectiles_json(
                &self.shot_hits.iter().cloned().collect::<Vec<_>>(),
                &automata_physics::live_counts(self.scene.world()),
            ),
            bodies: Some(crate::bridge::BodyWorld {
                gravity: self.physics.gravity().to_array(),
                count: self.physics.body_count(),
                count_2d: self.physics2d.body_count(),
            }),
            ..FrameInput::default()
        }
    }

    /// The colliders' outlines and contacts right now, 3D and 2D, for Show
    /// Colliders.
    #[must_use]
    pub fn collider_lines(&self) -> ColliderLines {
        let mut world3d = self.physics.debug_lines();
        let mut world2d = self.physics2d.debug_lines();
        automata_physics::add_hit_volume_lines(self.scene.world(), &mut world3d, &mut world2d);
        ColliderLines { world3d, world2d }
    }

    /// The outlines of `doc`'s colliders where they stand (no simulation),
    /// for Show Colliders while editing.
    #[must_use]
    pub fn edit_collider_lines(doc: &Document) -> ColliderLines {
        let (_, mut scene) = simulated_scene(doc);
        let mut physics = PhysicsWorld3D::new();
        physics.sync_from_scene(scene.world_mut());
        let mut physics2d = automata_physics::PhysicsWorld2D::new();
        physics2d.sync_from_scene(scene.world_mut());
        ColliderLines {
            world3d: physics.debug_lines(),
            world2d: physics2d.debug_lines(),
        }
    }

    /// Applies a whole runner reply: physics snapshots, spawns, entity
    /// writes, sounds, splashes, HUD, cursor.
    pub fn apply_frame(&mut self, reply: &FrameReply) {
        self.apply_snapshots(&reply.snapshots);
        self.spawned = reply
            .spawns
            .iter()
            .map(|request| {
                let made = self.spawn_prefab(request);
                if let Ok(id) = made {
                    self.mark_network_spawn(id, request);
                }
                (request.id, made)
            })
            .collect();
        self.apply_script_writes(&reply.writes);
        self.apply_cutscene_requests(&reply.cutscene);
        self.apply_weather_requests(&reply.weather);
        self.apply_world_requests(&reply.world);
        for op in &reply.clock {
            op.apply(&mut self.clock);
        }
        self.apply_projectile_ops(&reply.projectiles);
        self.apply_body_ops(&reply.bodies);
        self.net.apply(&reply.net);
        self.replicate();
        for s in &reply.sounds {
            self.audio_commands.push(AudioCommand::OneShot {
                path: s.path.clone(),
                volume: s.volume,
                pitch: s.pitch,
                position: s.position.map(Vec3::from),
            });
        }
        for &(position, strength) in &reply.splashes {
            self.physics.splash(Vec3::from(position), strength);
        }
        for b in &reply.bursts {
            automata_scene::spawn_burst(
                self.scene.world_mut(),
                b.emitter.clone(),
                Vec3::from(b.position),
                b.direction.map(Vec3::from),
                b.count,
            );
        }
        for &(id, count) in &reply.emits {
            let entity = self
                .map
                .iter()
                .find(|(i, _)| self.doc.entities.get(*i).is_some_and(|e| e.id == id))
                .map(|&(_, entity)| entity);
            if let Some(entity) = entity {
                automata_scene::burst(self.scene.world_mut(), entity, count);
            }
        }
        self.hud.clone_from(&reply.hud);
        if reply.lock.is_some() {
            self.lock_request = reply.lock;
        }
        if let Some(on) = reply.physics_debug {
            self.script_debug = on;
        }
        if let Some(volume) = reply.settings.volume {
            self.volume = Some(volume);
        }
        if reply.settings.graphics.is_some() {
            self.graphics = reply.settings.graphics;
        }
        if let Some(scale) = reply.settings.render_scale {
            self.render_scale = Some(scale);
        }
    }

    /// Carries out `ctx.physics`' pushes, velocity changes and gravity
    /// (they land in the next physics step, as under `run_scene`).
    fn apply_body_ops(&mut self, ops: &[crate::bridge::BodyOp]) {
        use crate::bridge::BodyOp;
        for &op in ops {
            match op {
                BodyOp::Gravity(g) => self.physics.set_gravity(Vec3::from(g)),
                BodyOp::Impulse(id, v) => {
                    if let Some(e) = self.entity_of(id) {
                        self.physics.apply_impulse(e, Vec3::from(v));
                    }
                }
                BodyOp::Force(id, v) => {
                    if let Some(e) = self.entity_of(id) {
                        self.physics.apply_force(e, Vec3::from(v));
                    }
                }
                BodyOp::Velocity(id, v) => {
                    if let Some(e) = self.entity_of(id) {
                        self.physics.set_velocity(e, Vec3::from(v));
                    }
                }
                BodyOp::Impulse2D(id, v) => {
                    if let Some(e) = self.entity_of(id) {
                        self.physics2d.apply_impulse(e, Vec3::from(v));
                    }
                }
            }
        }
    }

    /// Carries out `ctx.world`'s requests. The memory a save asked for
    /// goes out with the next frame (the one just sent had its turn).
    fn apply_world_requests(&mut self, requests: &[crate::bridge::WorldRequest]) {
        use crate::bridge::{WorldFocus, WorldRequest};
        use automata_core::world_stream::Focus;
        self.world_memory = None;
        for request in requests {
            match request {
                WorldRequest::Focus(None) => self.streaming.set_focus(None),
                WorldRequest::Focus(Some(WorldFocus::Point(p))) => {
                    self.streaming.set_focus(Some(Focus::Point(Vec3::from(*p))));
                }
                WorldRequest::Focus(Some(WorldFocus::Entity(id))) => {
                    let focus = self.entity_of(*id).map(Focus::Entity);
                    self.streaming.set_focus(focus);
                }
                WorldRequest::Save => {
                    self.world_memory = Some(self.streaming.memories(self.scene.world()));
                }
                WorldRequest::Load(texts) => {
                    for text in texts {
                        if let Err(e) = self.streaming.set_memory(self.scene.world_mut(), text) {
                            self.problems.push(format!("ctx.world.load: {e}"));
                        }
                    }
                }
                WorldRequest::Forget => self.streaming.forget(self.scene.world_mut()),
            }
        }
    }

    /// The world streaming (its status, focus and memory).
    #[must_use]
    pub fn streaming(&self) -> &automata_core::world_stream::Streaming {
        &self.streaming
    }

    /// Changes the weather as scripts asked (`ctx.weather.set`).
    fn apply_weather_requests(&mut self, requests: &[crate::bridge::WeatherRequest]) {
        for request in requests {
            let world = self.scene.world_mut();
            let base =
                automata_scene::weather_status(world).map_or_else(Default::default, |s| s.target);
            match automata_scene::weather_with(base, request.preset.as_deref(), &request.fields) {
                Ok(target) => {
                    if !automata_scene::set_weather(world, target, request.fade)
                        && !self.weather_remote_told
                    {
                        self.weather_remote_told = true;
                        self.problems
                            .push(automata_core::REMOTE_WEATHER.to_string());
                    }
                }
                Err(e) => self.problems.push(format!("ctx.weather.set: {e}")),
            }
        }
    }

    /// Plays, skips and stops cutscenes as scripts asked (`ctx.cutscene`).
    fn apply_cutscene_requests(&mut self, requests: &[crate::bridge::CutsceneRequest]) {
        use crate::bridge::CutsceneRequest;
        for request in requests {
            let world = self.scene.world_mut();
            match request {
                CutsceneRequest::Play(path, options) => {
                    // Relative to the scene's folder, like a Cutscene
                    // Player's file (pinned the same way).
                    let file = self.doc.resolve(path).to_string_lossy().into_owned();
                    if let Err(e) = automata_scene::play_cutscene(world, &file, *options) {
                        self.problems
                            .push(format!("ctx.cutscene.play({path:?}): {e}"));
                    }
                }
                CutsceneRequest::Skip => {
                    automata_scene::skip_cutscene(world);
                }
                CutsceneRequest::Stop => {
                    automata_scene::stop_cutscene(world);
                }
            }
        }
    }

    /// Asks to skip the cutscene playing (a skip key went down);
    /// [`Self::update`] skips it if it's skippable.
    pub fn press_skip(&mut self) {
        self.skip_cutscene = true;
    }

    /// Whether a cutscene is playing.
    #[must_use]
    pub fn cutscene_playing(&self) -> bool {
        automata_scene::cutscene_status(self.scene.world()).is_some()
    }

    /// The cutscene playing (its file, as Play pinned it) and how far in
    /// it is (seconds).
    #[must_use]
    pub fn cutscene_time(&self) -> Option<(String, f32)> {
        automata_scene::cutscene_status(self.scene.world()).map(|s| (s.path, s.time))
    }

    /// Takes, restores and drops physics snapshots, before the reply's
    /// other changes (so they land on the restored world).
    fn apply_snapshots(&mut self, ops: &crate::bridge::SnapshotOps) {
        self.snapshots_taken.clear();
        if ops.is_empty() {
            return;
        }
        if !ops.take.is_empty() {
            let saved = PlaySnapshot {
                world3d: self.physics.save_state(),
                world2d: self.physics2d.save_state(),
            };
            let step = self.physics.steps();
            for &token in &ops.take {
                self.snapshots.insert(token, saved.clone());
                self.snapshots_taken.push((token, step));
            }
        }
        if let Some(saved) = ops.restore.and_then(|t| self.snapshots.get(&t)).cloned() {
            // Put the stepped poses back first: smoothing would otherwise
            // write its old ones over the restored ones next frame.
            self.smoothing.restore(self.scene.world_mut());
            self.smoothing.clear();
            self.physics
                .restore_state(&saved.world3d, self.scene.world_mut());
            self.physics2d
                .restore_state(&saved.world2d, self.scene.world_mut());
            self.write_back();
        }
        for token in &ops.forget {
            self.snapshots.remove(token);
        }
    }

    /// Runs the scene's audio for this frame: `play_on_start` sources,
    /// script requests and distance fading, all muffled while the scene
    /// camera is under water. `root` is the scene folder. Returns problems
    /// for the Console (missing clips, once each).
    pub fn update_audio(
        &mut self,
        engine: &mut AudioEngine,
        root: &std::path::Path,
    ) -> Vec<String> {
        if self.paused {
            return Vec::new();
        }
        engine.set_underwater(self.camera_under_water());
        if self.volume != self.applied_volume {
            if let Some(volume) = self.volume {
                engine.set_master_volume(f64::from(volume), 0.0);
            }
            self.applied_volume = self.volume;
        }
        let commands = std::mem::take(&mut self.audio_commands);
        let mut messages = self
            .sources
            .update(self.scene.world(), engine, Some(root), commands);
        let cues = std::mem::take(&mut self.cutscene_cues);
        messages.append(&mut self.problems);
        messages.extend(self.cutscene_audio.apply(engine, Some(root), &cues));
        let (weather, waited) = std::mem::take(&mut self.weather_sound);
        self.weather_sound.0.rain = weather.rain;
        self.weather_sound.0.wind = weather.wind;
        self.weather_audio.apply(engine, &weather, waited);
        let commands = std::mem::take(&mut self.video_commands);
        let skip = std::mem::take(&mut self.skip_video);
        let dt = f64::from((self.elapsed - self.video_clock).max(0.0));
        self.video_clock = self.elapsed;
        let videos = self
            .videos
            .update(self.scene.world(), engine, Some(root), dt, skip, commands);
        messages.extend(videos.messages);
        messages
    }

    /// Drops the one-shot sounds scripts asked for since the audio last
    /// ran (a replay running ahead to a frame doesn't play them all).
    pub fn drop_one_shots(&mut self) {
        self.audio_commands
            .retain(|c| !matches!(c, AudioCommand::OneShot { .. }));
    }

    /// Asks to skip the full-screen video (a key or click in the view);
    /// [`Self::update_audio`] skips it if it's skippable.
    pub fn skip_video(&mut self) {
        self.skip_video = true;
    }

    /// Whether a full-screen video is showing.
    #[must_use]
    pub fn video_covers_screen(&self) -> bool {
        self.videos.covers_screen()
    }

    /// Number of videos started this session.
    #[must_use]
    pub fn video_count(&self) -> usize {
        self.videos.video_count()
    }

    /// Puts this frame's video frames onto textures and meshes, and returns
    /// the full-screen videos' sprites for a `size` frame (drawn under the
    /// HUD).
    pub fn present_videos(
        &mut self,
        renderer: &automata_renderer::Renderer,
        size: (u32, u32),
    ) -> Vec<automata_renderer::Sprite> {
        self.videos.present(self.scene.world(), renderer);
        self.videos.sprites(size)
    }

    /// Whether the scene camera is below the water surface over it.
    #[must_use]
    pub fn camera_under_water(&self) -> bool {
        self.scene_camera().is_some_and(|cam| {
            let p = cam.position;
            self.physics.water_height(p.x, p.z).is_some_and(|h| p.y < h)
        })
    }

    /// Stops every sound this session started (Stop / pause), and lifts
    /// the underwater muffle.
    pub fn stop_audio(&mut self, engine: &mut AudioEngine) {
        self.audio_commands.clear();
        self.sources.stop_all(engine);
        self.video_commands.clear();
        self.videos.stop_all(engine);
        self.cutscene_cues.clear();
        self.cutscene_audio.stop_all(engine);
        self.weather_audio.stop_all(engine);
        self.weather_sound = (automata_scene::WeatherFrame::default(), 0.0);
        engine.set_underwater(false);
        if self.applied_volume.take().is_some() {
            engine.set_master_volume(1.0, 0.0);
        }
    }

    /// Pauses or resumes this session's sounds.
    pub fn pause_audio(&self, engine: &mut AudioEngine, paused: bool) {
        if paused {
            self.sources.pause_all(engine);
            self.videos.pause_all(engine);
        } else {
            self.sources.resume_all(engine);
            self.videos.resume_all(engine);
        }
        self.cutscene_audio.pause_all(engine, paused);
        self.weather_audio.pause_all(engine, paused);
    }

    /// Number of sounds this session is playing.
    #[must_use]
    pub fn voice_count(&self) -> usize {
        self.sources.voice_count()
    }

    /// Spawns a prefab a script asked for (`ctx.scene.spawn`): every entity
    /// of the file, moved together so the root lands at the requested
    /// position, the root turned, scaled, renamed and given the requested
    /// attributes. Returns the root's document id.
    ///
    /// # Errors
    ///
    /// A prefab file that can't be read or is empty.
    pub fn spawn_prefab(&mut self, request: &SpawnRequest) -> Result<u64, String> {
        let root = self.doc.base_dir();
        let path = automata_core::prefab::resolve_path(&root, &request.prefab);
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", request.prefab))?;
        let mut prefab = automata_core::SceneFile::from_ron(&text)
            .map_err(|e| format!("{}: {e}", request.prefab))?;
        // Variants follow their base prefabs (a problem keeps the copy).
        let _ = prefab.resolve_prefabs(&root);
        let origin = prefab
            .entities
            .first()
            .ok_or_else(|| format!("{} has no entities", request.prefab))?
            .transform
            .map_or([0.0; 3], |t| t.position);
        let delta = request.position.map_or([0.0; 3], |p| {
            [p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]]
        });
        let mut root_id = 0;
        for (i, mut data) in prefab.entities.into_iter().enumerate() {
            data.prefab = Some(automata_core::PrefabLink {
                path: request.prefab.clone(),
                index: u32::try_from(i).unwrap_or(0),
                overrides: Vec::new(),
            });
            if i == 0 && data.transform.is_none() {
                data.transform = Some(TransformData::default());
            }
            if let Some(t) = &mut data.transform {
                for (p, d) in t.position.iter_mut().zip(delta) {
                    *p += d;
                }
                if i == 0 {
                    if let Some(r) = request.rotation {
                        t.rotation_euler = r;
                    }
                    if let Some(s) = request.scale {
                        t.scale = s;
                    }
                }
            }
            if i == 0 {
                if let Some(name) = &request.name {
                    data.name = Some(name.clone());
                }
                data.attributes.extend(request.attributes.clone());
            }
            let id = self.add_entity(data);
            if i == 0 {
                root_id = id;
            }
        }
        Ok(root_id)
    }

    /// The simulated entity of a document id.
    fn entity_of(&self, id: u64) -> Option<Entity> {
        self.map
            .iter()
            .find(|(i, _)| self.doc.entities.get(*i).is_some_and(|e| e.id == id))
            .map(|&(_, e)| e)
    }

    /// A script's spawn of a prefab whose root has a Network Object: the
    /// server's replicator makes it on every machine (owned by `owner=`).
    fn mark_network_spawn(&mut self, id: u64, request: &SpawnRequest) {
        let Some(entity) = self.entity_of(id) else {
            return;
        };
        let world = self.scene.world_mut();
        if world.get::<&automata_core::NetworkObject>(entity).is_ok() {
            let _ = world.insert_one(
                entity,
                automata_core::NetSpawn {
                    prefab: request.prefab.clone(),
                    owner: request.owner.unwrap_or(0),
                },
            );
        }
    }

    /// Copies Network Objects to and from the other machines (once scripts
    /// use `ctx.net`). What arrives lands in the simulation; received
    /// attributes go on into the display document, where scripts read them.
    pub fn replicate(&mut self) {
        if !self.net.in_use() {
            return;
        }
        let now = f64::from(self.elapsed);
        let mut net = std::mem::take(&mut self.net);
        net.replicate(self, now);
        self.net = net;
        let world = self.scene.world();
        for &(i, entity) in &self.map {
            if world.get::<&automata_core::NetworkObject>(entity).is_err() {
                continue;
            }
            if let (Ok(have), Some(entry)) = (
                world.get::<&Attributes>(entity),
                self.doc.entities.get_mut(i),
            ) {
                if entry.data.attributes != have.0 {
                    entry.data.attributes.clone_from(&have.0);
                }
            }
        }
    }

    /// Adds an entity to the running game: the simulation, the display
    /// document and, with a transform, the scripts' view. Returns its
    /// document id.
    fn add_entity(&mut self, data: automata_core::EntityData) -> u64 {
        let mut simulated = data.clone();
        pin_paths(&self.doc, &mut simulated);
        let world = self.scene.world_mut();
        let entity = automata_core::scene_file::spawn_entity(world, &simulated);
        self.adopt(entity, data)
    }

    /// Puts entities of cells that came in into the display document and
    /// the scripts' view, and takes out those of cells that went.
    fn follow_cells(&mut self) {
        let world = self.scene.world();
        let gone: Vec<Entity> = self
            .streamed
            .iter()
            .copied()
            .filter(|&e| !world.contains(e))
            .collect();
        for entity in gone {
            self.streamed.remove(&entity);
            self.forget_entity(entity);
        }
        let world = self.scene.world();
        let mut came = Vec::new();
        for entity in &mut world
            .query::<Entity>()
            .with::<&automata_core::world_stream::CellMember>()
        {
            if !self.streamed.contains(&entity) {
                if let Some(data) = automata_core::SceneFile::entity_data(world, entity) {
                    came.push((entity, data));
                }
            }
        }
        for (entity, data) in came {
            self.streamed.insert(entity);
            // Without a transform there's nothing for scripts to see.
            if data.transform.is_some() {
                self.adopt(entity, data);
            }
        }
    }

    /// Takes an entity already in the simulation into the controls, the
    /// display document and (with a transform) the scripts' view; returns
    /// its document id.
    fn adopt(&mut self, entity: Entity, data: automata_core::EntityData) -> u64 {
        let world = self.scene.world();
        if world.get::<&CharacterController>(entity).is_ok()
            && world.get::<&automata_nav::NavAgent>(entity).is_err()
        {
            let two_d = world.get::<&automata_physics::Collider2D>(entity).is_ok();
            self.characters.push(Character {
                entity,
                vertical: 0.0,
                drift: Vec3::ZERO,
                launch_taken: false,
                pending_launch: None,
                two_d,
            });
        }
        let (mapped, scripted) = (data.transform.is_some(), data.script.is_some());
        let id = self.doc.push_spawned(data);
        if mapped {
            self.map.push((self.doc.entities.len() - 1, entity));
            if scripted {
                self.scripted.insert(entity);
            }
        }
        id
    }

    /// Removes a simulated entity (a script despawned it).
    fn despawn(&mut self, entity: Entity) {
        if self.forget_entity(entity) {
            self.streamed.remove(&entity);
            let _ = self.scene.world_mut().despawn(entity);
        }
    }

    /// Takes an entity out of the display document, the scripts' view and
    /// the controls (not the simulation); whether it was there.
    fn forget_entity(&mut self, entity: Entity) -> bool {
        let Some(pos) = self.map.iter().position(|(_, e)| *e == entity) else {
            self.characters.retain(|c| c.entity != entity);
            return false;
        };
        let (index, _) = self.map.remove(pos);
        for (i, _) in &mut self.map {
            if *i > index {
                *i -= 1;
            }
        }
        self.doc.entities.remove(index);
        self.scripted.remove(&entity);
        self.characters.retain(|c| c.entity != entity);
        true
    }

    /// Number of entities with a behaviour script.
    #[must_use]
    pub fn script_count(&self) -> usize {
        self.scripted.len()
    }

    /// Every simulated entity's state for the script runner; `resolve`
    /// turns scene-relative script paths into absolute ones.
    #[must_use]
    pub fn script_states(&self, resolve: impl Fn(&str) -> PathBuf) -> Vec<EntityState> {
        let world = self.scene.world();
        // Most entities share a few scripts: each path is resolved once.
        let paths = std::cell::RefCell::new(HashMap::<String, PathBuf>::new());
        let resolve = |rel: &str| -> PathBuf {
            let mut paths = paths.borrow_mut();
            if let Some(path) = paths.get(rel) {
                return path.clone();
            }
            let path = resolve(rel);
            paths.insert(rel.to_string(), path.clone());
            path
        };
        self.map
            .iter()
            .filter_map(|&(i, entity)| {
                let entry = self.doc.entities.get(i)?;
                let t = TransformData::from(*world.get::<&Transform>(entity).ok()?);
                let character = world.get::<&CharacterController>(entity).is_ok();
                let velocity = character.then(|| {
                    world
                        .get::<&CharacterVelocity>(entity)
                        .map_or([0.0; 3], |v| v.velocity.to_array())
                });
                let body_velocity = world
                    .get::<&RigidBody>(entity)
                    .ok()
                    .filter(|b| b.body_type != BodyType::Static)
                    .map(|_| self.physics.velocity(entity).to_array());
                Some(EntityState {
                    id: entry.id,
                    name: entry.name().to_string(),
                    body_velocity,
                    script: entry.data.script.as_ref().map(|s| resolve(s.path.as_str())),
                    position: t.position,
                    rotation: t.rotation_euler,
                    // The display document keeps the authored (or
                    // script-set) scale; physics never changes it, but a
                    // keyframe clip may.
                    scale: entry
                        .data
                        .transform
                        .map_or(t.scale, |d| same_scale(d.scale, t.scale)),
                    velocity,
                    // A character its script just sent upwards (a jump)
                    // has left the ground, even before the next physics
                    // step moves it.
                    grounded: character
                        && automata_physics::standing(
                            self.physics.grounded(entity) || self.physics2d.grounded(entity),
                            world.get::<&CharacterVelocity>(entity).ok().as_deref(),
                        ),
                    attributes: entry.data.attributes.clone(),
                    camera: world.get::<&Camera3D>(entity).ok().map(|c| {
                        let (p, t) = (c.position, c.target);
                        [p.x, p.y, p.z, t.x, t.y, t.z, c.fov_y_degrees]
                    }),
                    has_audio: world.get::<&AudioSource>(entity).is_ok(),
                    anim: automata_scene::animation_state(world, entity),
                    joint: world.get::<&automata_physics::Joint>(entity).ok().map(|j| {
                        let state = world
                            .get::<&automata_physics::JointState>(entity)
                            .map(|s| *s)
                            .unwrap_or_default();
                        ((*j).clone(), state)
                    }),
                    zone: world
                        .get::<&automata_physics::ForceZone>(entity)
                        .ok()
                        .map(|z| (*z).clone()),
                    motor: world
                        .get::<&automata_physics::CharacterMotor>(entity)
                        .ok()
                        .map(|m| (*m).clone()),
                    hit_volume: self.hit_volume_view(entity),
                    vehicle: world
                        .get::<&automata_physics::Vehicle>(entity)
                        .ok()
                        .map(|v| {
                            let state = world
                                .get::<&automata_physics::VehicleState>(entity)
                                .map_or_else(
                                    |_| automata_physics::VehicleState::resting(&v),
                                    |s| (*s).clone(),
                                );
                            ((*v).clone(), state)
                        }),
                    push: if character {
                        (self.physics.zone_force(entity) + self.physics2d.zone_force(entity))
                            .to_array()
                    } else {
                        [0.0; 3]
                    },
                    launch: self
                        .physics
                        .launch(entity)
                        .or_else(|| self.physics2d.launch(entity))
                        .map(|v| v.to_array()),
                    ground: self
                        .physics
                        .ground_of(entity)
                        .or_else(|| self.physics2d.ground_of(entity))
                        .and_then(|g| self.doc_id(g)),
                    attached: world
                        .get::<&automata_scene::Attachment>(entity)
                        .ok()
                        .map(|a| (a.to.clone(), a.bone.clone())),
                    nav: world
                        .get::<&automata_nav::NavAgent>(entity)
                        .ok()
                        .map(|a| (*a).clone()),
                    rag: automata_scene::ragdoll_status(world, entity),
                    spr: world
                        .get::<&automata_scene::Sprite2D>(entity)
                        .ok()
                        .map(|s| (*s).clone()),
                    net: world
                        .get::<&automata_core::NetIdentity>(entity)
                        .ok()
                        .map(|n| (*n).clone()),
                    vid: world
                        .get::<&automata_core::VideoPlayer>(entity)
                        .ok()
                        .map(|v| crate::bridge::VideoView {
                            clip: v.clip.clone(),
                            target: v.target,
                            state: self.videos.state(entity),
                        }),
                    hidden: world.satisfies::<&automata_scene::Hidden>(entity),
                    unsolid: !automata_physics::solid(world, entity),
                    time_scale: world
                        .get::<&automata_scene::TimeScale>(entity)
                        .ok()
                        .map(|t| t.scale),
                })
            })
            .collect()
    }

    /// An entity's hit volume for scripts, its hits' entities as
    /// document ids.
    fn hit_volume_view(&self, entity: Entity) -> Option<crate::bridge::HitVolumeView> {
        let world = self.scene.world();
        let volume = world.get::<&automata_physics::HitVolume>(entity).ok()?;
        let state = world
            .get::<&automata_physics::HitVolumeState>(entity)
            .map(|s| (*s).clone())
            .unwrap_or_default();
        let owner = automata_physics::hit_volume::owner_root(world, entity);
        Some(crate::bridge::HitVolumeView {
            volume: (*volume).clone(),
            activations: state.activations,
            owner: (owner != entity).then(|| self.doc_id(owner)).flatten(),
            hits: state
                .hits
                .iter()
                .map(|h| crate::bridge::HitView {
                    seq: h.seq,
                    other: self.doc_id(h.other),
                    point: h.point.to_array(),
                    direction: h.direction.to_array(),
                    volume: h.volume.clone(),
                })
                .collect(),
        })
    }

    /// The animation graphs running, for the graph editor: `(entity index
    /// in the document, graph path as written, its playback)` for every
    /// entity with an Animation whose graph runs.
    #[must_use]
    pub fn anim_graphs(&self) -> Vec<(usize, String, automata_scene::GraphState)> {
        let world = self.scene.world();
        self.map
            .iter()
            .filter(|&&(i, _)| {
                self.doc
                    .entities
                    .get(i)
                    .is_some_and(|e| e.data.animation.is_some())
            })
            .filter_map(|&(i, entity)| {
                let s = automata_scene::animation_state(world, entity)?;
                Some((i, s.graph_path?, s.graph?))
            })
            .collect()
    }

    /// The clip entity `id` is playing and how far into it it is (`None`
    /// when it isn't animated or the entity is gone).
    #[must_use]
    pub fn clip_time(&self, id: u64) -> Option<(String, f32)> {
        let world = self.scene.world();
        let &(_, entity) = self
            .map
            .iter()
            .find(|(i, _)| self.doc.entities.get(*i).is_some_and(|e| e.id == id))?;
        let animator = world.get::<&automata_scene::Animator>(entity).ok()?;
        let state = animator.state();
        Some((state.clip?, state.time))
    }

    /// Applies what scripts changed (transforms, character velocities,
    /// attributes) to the simulation and the display document.
    pub fn apply_script_writes(&mut self, writes: &[EntityWrite]) {
        if writes.is_empty() {
            return;
        }
        let mut despawned = Vec::new();
        for w in writes {
            let Some(&(i, entity)) = self
                .map
                .iter()
                .find(|(i, _)| self.doc.entities.get(*i).is_some_and(|e| e.id == w.id))
            else {
                continue;
            };
            match w.audio {
                Some(AudioWrite::Play) => self.audio_commands.push(AudioCommand::Play(entity)),
                Some(AudioWrite::Stop) => self.audio_commands.push(AudioCommand::Stop(entity)),
                None => {}
            }
            self.video_commands
                .extend(w.vid.iter().map(|&op| video_command(entity, op)));
            if let Some(solid) = w.solid {
                automata_physics::set_solid(self.scene.world_mut(), entity, solid);
            }
            if let Some(hidden) = w.hidden {
                automata_scene::set_visible(self.scene.world_mut(), entity, !hidden);
            }
            match w.time_scale {
                Some(Some(scale)) => {
                    let world = self.scene.world_mut();
                    let had = world
                        .get::<&mut automata_scene::TimeScale>(entity)
                        .map(|mut own| own.scale = scale)
                        .is_ok();
                    if !had {
                        let _ = world.insert_one(entity, automata_scene::TimeScale::new(scale));
                    }
                }
                Some(None) => {
                    let _ = self
                        .scene
                        .world_mut()
                        .remove_one::<automata_scene::TimeScale>(entity);
                }
                None => {}
            }
            if w.despawn {
                despawned.push(entity);
                continue;
            }
            let world = self.scene.world_mut();
            for command in &w.anim {
                automata_scene::command_animation(world, entity, command);
            }
            if let Some(edit) = &w.joint {
                if let Ok(mut joint) = world.get::<&mut automata_physics::Joint>(entity) {
                    edit.apply(&mut joint);
                }
            }
            if let Some(edit) = &w.zone {
                if let Ok(mut zone) = world.get::<&mut automata_physics::ForceZone>(entity) {
                    edit.apply(&mut zone);
                }
                // The Inspector shows what the script set.
                if let Some(z) = self
                    .map
                    .iter()
                    .find(|(_, e)| *e == entity)
                    .and_then(|&(i, _)| self.doc.entities.get_mut(i))
                    .and_then(|slot| slot.data.force_zone.as_mut())
                {
                    edit.apply(z);
                }
            }
            if let Some(edit) = &w.motor {
                if let Ok(mut motor) = world.get::<&mut automata_physics::CharacterMotor>(entity) {
                    edit.apply(&mut motor);
                }
            }
            if let Some(edit) = &w.hit_volume {
                if let Ok(mut volume) = world.get::<&mut automata_physics::HitVolume>(entity) {
                    edit.apply(&mut volume);
                }
            }
            if let Some(edit) = &w.vehicle {
                if let Ok(mut vehicle) = world.get::<&mut automata_physics::Vehicle>(entity) {
                    edit.apply(&mut vehicle);
                }
            }
            match &w.attach {
                Some(AttachWrite::To { to, bone, offset }) => {
                    let a = automata_scene::Attachment::new(to, bone, Transform::from(*offset));
                    let _ = world.insert_one(entity, a);
                }
                Some(AttachWrite::Detach) => {
                    let _ = world.remove_one::<automata_scene::Attachment>(entity);
                }
                None => {}
            }
            if let Some(edit) = &w.nav {
                if let Ok(mut agent) = world.get::<&mut automata_nav::NavAgent>(entity) {
                    edit.apply(&mut agent);
                }
            }
            if let Some(edit) = &w.rag {
                edit.clone().apply(world, entity);
            }
            if let Some(seconds) = w.drop {
                // The physics world picks this up on its next sync.
                let _ = world.insert_one(entity, automata_physics::DropThrough { seconds });
            }
            if let Some(edit) = &w.spr {
                if let Ok(mut sprite) = world.get::<&mut automata_scene::Sprite2D>(entity) {
                    edit.apply(&mut sprite);
                }
            }
            if w.position.is_some() || w.rotation.is_some() || w.scale.is_some() {
                if let Ok(mut t) = world.get::<&mut Transform>(entity) {
                    let mut data = TransformData::from(*t);
                    if let Some(p) = w.position {
                        data.position = p;
                    }
                    if let Some(r) = w.rotation {
                        data.rotation_euler = r;
                    }
                    if let Some(s) = w.scale {
                        data.scale = s;
                    }
                    *t = Transform::from(data);
                }
                if let (Some(s), Some(slot)) =
                    (w.scale, self.doc.entities[i].data.transform.as_mut())
                {
                    slot.scale = s;
                }
            }
            if let Some(v) = w.velocity {
                let _ = world.insert_one(entity, CharacterVelocity::new(Vec3::from(v)));
            }
            if let Some(attributes) = &w.attributes {
                let _ = world.insert_one(entity, Attributes(attributes.clone()));
                self.doc.entities[i].data.attributes.clone_from(attributes);
            }
            if let Some(c) = w.camera {
                if let Ok(mut cam) = world.get::<&mut Camera3D>(entity) {
                    cam.position = Vec3::new(c[0], c[1], c[2]);
                    cam.target = Vec3::new(c[3], c[4], c[5]);
                    cam.fov_y_degrees = c[6].clamp(1.0, 179.0);
                    self.doc.entities[i].data.camera_3d = Some(*cam);
                }
            }
        }
        for entity in despawned {
            self.despawn(entity);
        }
        self.write_back();
    }

    /// The clock water waves run on in this session (the physics clock).
    #[must_use]
    pub fn water_time(&self) -> f32 {
        self.physics.water_time()
    }

    /// Keeps the ripple simulation around what a camera at `eye` looking at
    /// `target` sees (the camera Play draws through).
    pub fn set_ripple_view(&mut self, eye: Vec3, target: Vec3) {
        self.physics.set_ripple_view(eye, target);
    }

    /// The ripples to draw, or `None` while the water is undisturbed.
    pub fn ripples(&mut self) -> Option<automata_renderer::RippleMap> {
        self.physics.ripples()
    }

    /// Makes a splash in the water at `position` (see
    /// `PhysicsWorld3D::splash`).
    pub fn splash(&mut self, position: Vec3, strength: f32) {
        self.physics.splash(position, strength);
    }

    /// The scene's camera (the first entity with one), as the simulation
    /// currently has it (scripts may move it). Play mode renders through it.
    #[must_use]
    pub fn scene_camera(&self) -> Option<Camera3D> {
        let world = self.scene.world();
        // A cutscene playing looks through its shots.
        if let Some(cam) = automata_scene::cutscene_camera(world) {
            return Some(cam);
        }
        let cam = world.query::<&Camera3D>().iter().next().copied();
        // A 2D scene is seen through its 2D camera (as an ortho one).
        cam.or_else(|| {
            automata_scene::scene_camera_2d(world).map(|c| automata_scene::ortho_camera_for(&c))
        })
    }

    /// Number of player-controllable characters.
    #[must_use]
    pub fn character_count(&self) -> usize {
        self.characters.len()
    }

    /// Number of dynamic (moving, gravity-affected) bodies.
    #[must_use]
    pub fn dynamic_count(&self) -> usize {
        self.scene
            .world()
            .query::<&RigidBody>()
            .iter()
            .filter(|b| b.enabled && b.body_type == BodyType::Dynamic)
            .count()
    }

    /// The first character's position (the camera follows it).
    #[must_use]
    pub fn player_position(&self) -> Option<Vec3> {
        let c = self.characters.first()?;
        let t = self.scene.world().get::<&Transform>(c.entity).ok()?;
        Some(t.position)
    }

    /// Number of simulated rigid bodies.
    #[must_use]
    pub fn body_count(&self) -> usize {
        self.physics.body_count()
    }

    /// Advances the simulation by `dt` real seconds (no-op while paused).
    pub fn update(&mut self, dt: f32) {
        if self.paused {
            return;
        }
        let skip = std::mem::take(&mut self.skip_cutscene);
        // Game seconds: real ones through the time scale, minus freezes.
        // Entities with their own pace step on real time.
        let real = dt.clamp(0.0, 0.25);
        automata_scene::begin_entity_time(self.scene.world_mut(), real);
        let dt = self.clock.tick(real);
        let frame = automata_scene::run_cutscenes(self.scene.world_mut(), dt, skip);
        for cue in frame.cues {
            if let Some(command) = automata_core::cutscene::video_command(&cue) {
                self.video_commands.push(command);
            } else {
                self.cutscene_cues.push(cue);
            }
        }
        let weather = automata_scene::step_weather(self.scene.world_mut(), dt);
        let (heard, waited) = &mut self.weather_sound;
        heard.rain = weather.rain;
        heard.wind = weather.wind;
        heard.strikes.extend(weather.strikes);
        *waited += dt;
        // Cells of a streamed world come and go around the focus.
        self.streaming.step(self.scene.world_mut());
        self.follow_cells();
        if automata_scene::cutscene_holds_input(self.scene.world()) {
            // The built-in controls rest while a cutscene holds the input.
            self.input = PlayInput {
                camera_yaw: self.input.camera_yaw,
                ..PlayInput::default()
            };
        }
        // Animation runs every frame, so it stays smooth between physics
        // steps. Feet stand on the colliders.
        let physics = &self.physics;
        let ground = |entity: Entity, from: Vec3, max: f32| {
            let filter = automata_physics::RayFilter {
                exclude_sensors: true,
                exclude_entity: Some(entity),
                ..automata_physics::RayFilter::default()
            };
            physics
                .cast_ray(from, Vec3::NEG_Y, max, &filter)
                .map(|hit| (hit.point, hit.normal))
        };
        automata_scene::animate_on(self.scene.world_mut(), dt, Some(&ground));
        // Attributes a keyframe clip animates go on into the display
        // document, where scripts read them.
        for entity in automata_core::apply_keyed_values(self.scene.world_mut()) {
            let world = self.scene.world();
            let Some(&(i, _)) = self.map.iter().find(|(_, e)| *e == entity) else {
                continue;
            };
            if let (Ok(have), Some(entry)) = (
                world.get::<&Attributes>(entity),
                self.doc.entities.get_mut(i),
            ) {
                entry.data.attributes.clone_from(&have.0);
            }
        }
        automata_scene::animate_sprites(self.scene.world_mut(), dt);
        let smooth = self.smoothing_on();
        self.smoothing.restore(self.scene.world_mut());
        if !smooth {
            self.smoothing.clear();
        }
        // A new drawn frame: last frame's launches (which scripts saw) go,
        // but the controls still get one that came in its final step.
        for c in &mut self.characters {
            c.pending_launch = if c.launch_taken {
                None
            } else if c.two_d {
                self.physics2d.launch(c.entity)
            } else {
                self.physics.launch(c.entity)
            };
            c.launch_taken = false;
        }
        self.physics.begin_frame();
        self.physics2d.begin_frame();
        self.accumulator += dt;
        let mut steps = 0;
        while self.accumulator >= self.timestep && steps < MAX_STEPS {
            self.accumulator -= self.timestep;
            steps += 1;
            if smooth {
                self.smoothing.before_step(self.scene.world());
            }
            self.physics_step();
        }
        if steps == MAX_STEPS {
            self.accumulator = 0.0;
        }
        if smooth {
            self.smoothing.after_steps(self.scene.world(), steps > 0);
            let alpha = self.accumulator / self.timestep;
            self.smoothing.show(self.scene.world_mut(), alpha);
        }
        if steps > 0 || (smooth && !self.smoothing.is_empty()) {
            self.write_back();
        }
        if steps > 0 || automata_scene::has_time_scales(self.scene.world()) {
            // Emitters keeping their own pace run even while the world's
            // frozen.
            #[allow(clippy::cast_precision_loss)] // a handful of steps
            automata_physics::simulate_particles(
                self.scene.world_mut(),
                &self.physics,
                steps as f32 * self.timestep,
            );
        }
        if steps > 0 {
            // Vehicles' wheels spin, steer and ride their suspension.
            automata_physics::pose_wheels(self.scene.world_mut());
            // The models moved: what's attached to them follows.
            automata_scene::attach_to_bones(self.scene.world_mut());
        }
        // 2D cameras chase their targets where they ended up.
        automata_scene::follow_cameras_2d(self.scene.world_mut(), dt);
        automata_scene::propagate_transforms(self.scene.world_mut());
    }

    /// Live particles in the play world (every emitter's, bursts included).
    #[must_use]
    pub fn particle_count(&self) -> usize {
        self.scene
            .world()
            .query::<&automata_scene::ParticleState>()
            .iter()
            .map(automata_scene::ParticleState::len)
            .sum()
    }

    /// Shows bodies between physics steps when `on` (the editor's view
    /// does; tests that check exact positions don't), unless the scene's
    /// Physics Settings turn smoothing off.
    pub fn set_smoothing(&mut self, on: bool) {
        self.smooth = on;
    }

    /// Whether bodies are shown between physics steps right now.
    #[must_use]
    pub fn smoothing_on(&self) -> bool {
        self.smooth
            && automata_physics::PhysicsSettings::find(self.scene.world()).is_none_or(|s| s.smooth)
    }

    /// Runs exactly one physics step (used by tests and frame stepping),
    /// showing where it left everything.
    pub fn step_once(&mut self) {
        self.smoothing.restore(self.scene.world_mut());
        self.smoothing.clear();
        self.physics_step();
    }

    /// One physics step at [`Self::timestep`].
    fn physics_step(&mut self) {
        let timestep = self.timestep;
        let world = self.scene.world_mut();
        // The default vehicle controls: the same keys as walking, Space
        // brakes.
        let input = self.input;
        automata_physics::default_inputs(
            world,
            input.forward.clamp(-1.0, 1.0),
            input.right.clamp(-1.0, 1.0),
            f32::from(u8::from(input.jump)),
        );
        self.physics.sync_from_scene(world);
        self.drive_characters();
        let world = self.scene.world_mut();
        let physics = &self.physics;
        let grounded = |e: Entity| physics.grounded(e);
        automata_nav::step_agents(
            world,
            &automata_nav::AgentWorld {
                nav: self.nav.as_deref(),
                dt: timestep,
                grounded: &grounded,
            },
        );
        self.physics.sync_from_scene(world);
        self.physics.move_characters(world, timestep);
        let tick = self.physics.step(world, timestep);
        self.physics2d.sync_from_scene(world);
        self.physics2d.move_characters(world, timestep);
        let tick2d = self.physics2d.step(world, timestep);
        for hit in tick
            .projectile_hits
            .into_iter()
            .chain(tick2d.projectile_hits)
        {
            self.keep_shot_hit(hit);
        }
        self.elapsed += timestep;
        self.steps += 1;
    }

    /// Keeps a projectile hit for scripts (the latest [`SHOT_HITS_KEPT`]).
    fn keep_shot_hit(&mut self, hit: automata_physics::ProjectileHit) {
        self.shot_hit_count += 1;
        let view = crate::bridge::ShotHitView {
            n: self.shot_hit_count,
            projectile: self.doc_id(hit.projectile),
            owner: hit.owner.and_then(|o| self.doc_id(o)),
            other: self.doc_id(hit.other),
            hit,
        };
        self.shot_hits.push_back(view);
        while self.shot_hits.len() > SHOT_HITS_KEPT {
            self.shot_hits.pop_front();
        }
    }

    /// Carries out scripts' `ctx.projectiles` requests in order: fires
    /// (parked shots reused, new ones spawned from their prefabs like
    /// `ctx.scene.spawn`), clears and steering.
    fn apply_projectile_ops(&mut self, ops: &[crate::bridge::ProjectileOp]) {
        use crate::bridge::ProjectileOp;
        let mut fires = Vec::new();
        for op in ops {
            match op {
                ProjectileOp::Fire {
                    request,
                    owner,
                    target,
                } => {
                    let mut request = request.clone();
                    request.owner = owner.and_then(|id| self.entity_of(id));
                    request.target = target.and_then(|id| self.entity_of(id));
                    fires.push(request);
                }
                ProjectileOp::Clear(prefab) => {
                    self.fire_shots(&mut fires);
                    automata_physics::clear_projectiles(self.scene.world_mut(), prefab.as_deref());
                }
                ProjectileOp::Steer {
                    shot,
                    velocity,
                    target,
                    vanish,
                } => {
                    self.fire_shots(&mut fires);
                    let Some(entity) = self.entity_of(*shot) else {
                        continue;
                    };
                    let edit = automata_physics::ProjectileEdit {
                        velocity: velocity.map(Vec3::from_array),
                        target: target.map(|t| t.and_then(|id| self.entity_of(id))),
                        vanish: *vanish,
                    };
                    edit.apply(self.scene.world_mut(), entity);
                }
            }
        }
        self.fire_shots(&mut fires);
    }

    /// Fires the queued shots (and empties the queue); problems go to the
    /// Console once each.
    fn fire_shots(&mut self, fires: &mut Vec<automata_physics::FireRequest>) {
        if fires.is_empty() {
            return;
        }
        let results = automata_physics::fire_projectiles_with(&mut PlayShots(self), fires);
        fires.clear();
        for e in results.into_iter().filter_map(Result::err) {
            let message = format!("ctx.projectiles.fire: {e}");
            if self.shot_problems.insert(message.clone()) {
                self.problems.push(message);
            }
        }
    }

    /// Turns the input into each character's desired velocity.
    fn drive_characters(&mut self) {
        let input = self.input;
        // Camera-relative axes on the ground plane (the eye sits at
        // +(sin yaw, _, cos yaw) from its target, looking back toward it).
        let (sy, cy) = input.camera_yaw.sin_cos();
        let forward = Vec3::new(-sy, 0.0, -cy);
        let right = Vec3::new(cy, 0.0, -sy);
        let mut wish = forward * input.forward + right * input.right;
        if wish.length_squared() > 1.0 {
            wish = wish.normalize();
        }
        let speed = if input.sprint {
            WALK_SPEED * 2.0
        } else {
            WALK_SPEED
        };
        let world = self.scene.world_mut();
        for c in &mut self.characters {
            if self.scripted.contains(&c.entity) {
                continue; // its script sets the velocity
            }
            if world.get::<&automata_physics::Remote>(c.entity).is_ok() {
                continue; // another machine moves it
            }
            if world
                .get::<&automata_physics::CharacterMotor>(c.entity)
                .is_ok()
            {
                continue; // its Character Motor sets the velocity
            }
            let (grounded, push, launch) = if c.two_d {
                let p = &self.physics2d;
                (
                    p.grounded(c.entity),
                    p.zone_force(c.entity),
                    p.launch(c.entity),
                )
            } else {
                let p = &self.physics;
                (
                    p.grounded(c.entity),
                    p.zone_force(c.entity),
                    p.launch(c.entity),
                )
            };
            // Force Zones: pushes build up sideways drift (fading out of
            // them, faster on the ground) and lift or press down; a pad's
            // launch sets the take-off speed once.
            let dt = self.timestep;
            let fade = if grounded {
                ZONE_FADE_GROUND
            } else {
                ZONE_FADE_AIR
            };
            c.drift =
                (c.drift + Vec3::new(push.x, 0.0, push.z) * dt) * (1.0 - (fade * dt).min(1.0));
            if c.two_d {
                c.drift.z = 0.0;
            }
            let lift = push.y * dt;
            let launch = c.pending_launch.take().or(launch);
            c.vertical = if let Some(launch) = launch.filter(|_| !c.launch_taken) {
                c.launch_taken = true;
                let v = automata_physics::zones::launched(c.drift + Vec3::Y * c.vertical, launch);
                c.drift = Vec3::new(v.x, 0.0, if c.two_d { 0.0 } else { v.z });
                v.y
            } else if grounded && input.jump {
                JUMP_SPEED
            } else if grounded && c.vertical <= 0.0 && lift <= 0.0 {
                -2.0 // keep in contact with the ground
            } else {
                (c.vertical + lift - CHARACTER_GRAVITY * self.timestep).max(-50.0)
            };
            // Side view: left/right walks along X (forward/back does
            // nothing), whichever way the camera looks.
            let along = if c.two_d {
                Vec3::X * input.right.clamp(-1.0, 1.0)
            } else {
                wish
            };
            let velocity = CharacterVelocity::new(along * speed + c.drift + Vec3::Y * c.vertical);
            let _ = world.insert_one(c.entity, velocity);
        }
    }

    /// Copies simulated transforms into the display document and refreshes
    /// the world's global transforms for rendering.
    pub fn write_back(&mut self) {
        automata_scene::propagate_transforms(self.scene.world_mut());
        let world = self.scene.world();
        for &(i, entity) in &self.map {
            // Scripts and cutscenes show and hide entities.
            let hidden = world.satisfies::<&automata_scene::Hidden>(entity);
            if let Some(e) = self.doc.entities.get_mut(i) {
                e.data.hidden = hidden;
            }
            let Ok(t) = world.get::<&Transform>(entity) else {
                continue;
            };
            let sim = TransformData::from(*t);
            let slot = self.doc.entities.get_mut(i);
            if let Some(slot) = slot.and_then(|e| e.data.transform.as_mut()) {
                // Keep the authored scale (physics never changes it) to avoid
                // float drift from the round trip.
                *slot = TransformData {
                    scale: same_scale(slot.scale, sim.scale),
                    ..sim
                };
            }
        }
    }

    /// The simulated ECS world's scene (rendered by the viewport).
    pub fn scene_mut(&mut self) -> &mut Scene {
        &mut self.scene
    }
}

/// `authored`, unless `simulated` differs from it (a keyframe clip scaled
/// the entity): the round trip through the simulation mustn't nudge an
/// authored scale.
fn same_scale(authored: [f32; 3], simulated: [f32; 3]) -> [f32; 3] {
    if authored
        .iter()
        .zip(simulated)
        .all(|(a, s)| (a - s).abs() < 1e-5)
    {
        authored
    } else {
        simulated
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::doc::CreateKind;

    /// Differences between an `expect.json` value and an observed one
    /// (numbers within 1e-3; booleans must be booleans).
    fn json_mismatches(
        expected: &crate::json::Json,
        actual: &crate::json::Json,
        path: &str,
    ) -> Vec<String> {
        use crate::json::Json;
        let differ = || {
            vec![format!(
                "{path}: expected {}, got {}",
                expected.dump(),
                actual.dump()
            )]
        };
        match (expected, actual) {
            (Json::Bool(a), Json::Bool(b)) if a == b => Vec::new(),
            (Json::Int(_) | Json::Float(_), Json::Int(_) | Json::Float(_)) => {
                let (a, b) = (expected.as_f64().unwrap(), actual.as_f64().unwrap());
                if (a - b).abs() <= 1e-3 {
                    Vec::new()
                } else {
                    differ()
                }
            }
            (Json::Str(a), Json::Str(b)) if a == b => Vec::new(),
            (Json::Arr(a), Json::Arr(b)) if a.len() == b.len() => a
                .iter()
                .zip(b)
                .enumerate()
                .flat_map(|(i, (e, g))| json_mismatches(e, g, &format!("{path}[{i}]")))
                .collect(),
            _ => differ(),
        }
    }

    /// Runs one `tests/script_conformance/` folder through Oberon's Play
    /// loop and the real bridge; returns what didn't match `expect.json`.
    fn run_conformance(python: &str, dir: &std::path::Path) -> Vec<String> {
        use crate::bridge::{attr_json, BridgeMsg, ScriptBridge};
        use crate::json::Json;
        let name = dir.file_name().unwrap().to_string_lossy().to_string();
        let expect =
            Json::parse(&std::fs::read_to_string(dir.join("expect.json")).unwrap()).unwrap();
        let frames = u64::try_from(expect.get("frames").and_then(Json::as_i64).unwrap()).unwrap();
        let doc = Document::load(&dir.join("scene.ron")).unwrap();
        let mut play = PlaySession::start(&doc);
        let runtime =
            std::env::temp_dir().join(format!("oberon_conformance_{name}_{}", std::process::id()));
        let mut bridge = ScriptBridge::start(python, &runtime, dir).unwrap();
        let mut problems = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            for msg in bridge.poll() {
                match msg {
                    BridgeMsg::Frame(w) => play.apply_frame(&w),
                    BridgeMsg::Error { msg, traceback, .. } => {
                        problems.push(format!("{name}: script error {msg}\n{traceback}"));
                    }
                    _ => {}
                }
            }
            if bridge.answered >= frames || std::time::Instant::now() > deadline {
                break;
            }
            if bridge.busy() {
                // Like the editor: no frame (nor network news) until the
                // last one's answered.
                std::thread::sleep(std::time::Duration::from_millis(1));
                continue;
            }
            let mut input = play.frame_input();
            input.screen = [1280, 720];
            input.net = play.net.news(play.elapsed);
            let states = play.script_states(|rel| doc.resolve(rel));
            if bridge.send_frame_with(TIMESTEP, play.elapsed, &[], &states, &input) {
                play.update(TIMESTEP);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        let answered = bridge.answered;
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&runtime);
        if answered < frames {
            problems.push(format!("{name}: only {answered} of {frames} frames ran"));
            return problems;
        }
        let states = play.script_states(|rel| doc.resolve(rel));
        for (entity, want) in expect.get("entities").and_then(Json::as_obj).unwrap() {
            let got = states.iter().find(|s| &s.name == entity);
            let (want, got) = match (want, got) {
                (Json::Null, None) => continue,
                (Json::Null, Some(_)) => {
                    problems.push(format!("{name}: {entity}: expected gone, still there"));
                    continue;
                }
                (_, None) => {
                    problems.push(format!("{name}: {entity}: missing"));
                    continue;
                }
                (want, Some(got)) => (want, got),
            };
            for (key, value) in want.get("attributes").and_then(Json::as_obj).unwrap_or(&[]) {
                let path = format!("{name}: {entity}.attributes[{key:?}]");
                match got.attributes.get(key) {
                    Some(v) => problems.extend(json_mismatches(value, &attr_json(v), &path)),
                    None => problems.push(format!("{path}: missing")),
                }
            }
            for key in want
                .get("attributes_absent")
                .and_then(Json::as_arr)
                .unwrap_or(&[])
            {
                let key = key.as_str().unwrap();
                if got.attributes.contains_key(key) {
                    problems.push(format!(
                        "{name}: {entity}.attributes[{key:?}]: expected absent"
                    ));
                }
            }
            let fields = [
                ("position", Some(Json::floats(&got.position))),
                ("rotation", Some(Json::floats(&got.rotation))),
                ("scale", Some(Json::floats(&got.scale))),
                ("camera", got.camera.map(|c| Json::floats(&c))),
            ];
            for (key, actual) in fields {
                if let Some(value) = want.get(key) {
                    let path = format!("{name}: {entity}.{key}");
                    match actual {
                        Some(actual) => problems.extend(json_mismatches(value, &actual, &path)),
                        None => problems.push(format!("{path}: missing")),
                    }
                }
            }
        }
        problems
    }

    /// Keyframe clips in Play (G1a): a clip file relative to the scene
    /// plays on start; keyed scale and attributes reach the display
    /// document (what the Inspector shows), the attribute keeping its type.
    #[test]
    fn keyframe_clips_play_into_the_display_document() {
        use automata_assets::key_clip::{Ease, KeyValue};
        use automata_core::AttributeValue;
        let dir = std::env::temp_dir().join(format!("oberon_keyed_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut grow = automata_assets::KeyClip::new();
        grow.looping = false;
        grow.key(
            "",
            "transform.scale",
            0.0,
            KeyValue::Vec3([1.0; 3]),
            Ease::Linear,
        );
        grow.key(
            "",
            "transform.scale",
            0.5,
            KeyValue::Vec3([3.0; 3]),
            Ease::Linear,
        );
        grow.key("", "attributes.hp", 0.0, KeyValue::Float(0.0), Ease::Linear);
        grow.key(
            "",
            "attributes.hp",
            0.5,
            KeyValue::Float(10.0),
            Ease::Linear,
        );
        grow.save(&dir.join("anims/grow.clip.ron")).unwrap();
        let mut doc = Document::new();
        let idx = doc.add_entity_named("Blob");
        let id = doc.entities[idx].id;
        doc.modify(id, false, |d| {
            d.attributes.insert("hp".into(), AttributeValue::Int(1));
            let mut a = automata_scene::Animation::new("grow");
            a.clip_files.push("anims/grow.clip.ron".into());
            d.animation = Some(a);
        });
        doc.save(Some(&dir.join("level.ron"))).unwrap();
        let doc = Document::load(&dir.join("level.ron")).unwrap();
        let mut play = PlaySession::start(&doc);
        for _ in 0..60 {
            play.update(TIMESTEP);
        }
        let blob = play
            .doc
            .entities
            .iter()
            .find(|e| e.name() == "Blob")
            .unwrap();
        let scale = blob.data.transform.as_ref().unwrap().scale;
        assert!((scale[0] - 3.0).abs() < 1e-3, "{scale:?}");
        assert_eq!(
            blob.data.attributes.get("hp"),
            Some(&AttributeValue::Int(10))
        );
        // The edited document is untouched.
        let edited = doc.entities.iter().find(|e| e.name() == "Blob").unwrap();
        assert_eq!(
            edited.data.attributes.get("hp"),
            Some(&AttributeValue::Int(1))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A streamed world's cell entities join the display document and the
    /// scripts' view as their cells come in, and leave with them.
    #[test]
    fn streamed_cells_join_and_leave_the_running_game() {
        use crate::bridge::{WorldFocus, WorldRequest};
        use automata_core::scene_file::{EntityData, SceneFile, TransformData};
        use automata_core::world_stream::WorldFile;
        let dir = std::env::temp_dir().join(format!("oberon_world_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("land")).unwrap();
        let world_file = WorldFile {
            cell_size: 32.0,
            far_distance: 0.0,
            cells: (0..6).map(|x| (x, 0)).collect(),
            ..WorldFile::default()
        };
        let path = dir.join("land.world.ron");
        std::fs::write(&path, world_file.to_ron().unwrap()).unwrap();
        for x in 0..6 {
            let at = Vec3::new((x as f32 + 0.5) * 32.0, 1.0, 16.0);
            let cell = SceneFile {
                version: 1,
                entities: vec![EntityData {
                    name: Some(format!("Crate {x}")),
                    transform: Some(TransformData::from(Transform::from_position(at))),
                    ..EntityData::default()
                }],
            };
            std::fs::write(
                dir.join(format!("land/{x}_0.cell.ron")),
                cell.to_ron().unwrap(),
            )
            .unwrap();
        }
        let mut doc = Document::starter();
        let world = doc.create(CreateKind::Empty);
        doc.entities
            .iter_mut()
            .find(|e| e.id == world)
            .unwrap()
            .data
            .world_streamer = Some(automata_core::WorldStreamer {
            file: path.to_string_lossy().into_owned(),
            focus: String::new(),
        });
        let mut play = PlaySession::start(&doc);
        let names = |play: &PlaySession| -> Vec<String> {
            play.script_states(|rel| dir.join(rel))
                .into_iter()
                .map(|s| s.name)
                .filter(|n| n.starts_with("Crate"))
                .collect()
        };
        let go = |play: &mut PlaySession, x: f32| {
            play.apply_frame(&FrameReply {
                world: vec![WorldRequest::Focus(Some(WorldFocus::Point([x, 0.0, 16.0])))],
                ..FrameReply::default()
            });
            let start = std::time::Instant::now();
            loop {
                play.update(1.0 / 60.0);
                let s = play.streaming().status().unwrap();
                if s.ready && s.pending == 0 {
                    break;
                }
                assert!(start.elapsed().as_secs() < 10, "never settled: {s:?}");
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            // Unloading behind happens once the cells ahead are in.
            for _ in 0..3 {
                play.update(1.0 / 60.0);
            }
        };
        go(&mut play, 16.0);
        let near = names(&play);
        assert!(near.contains(&"Crate 0".to_string()), "{near:?}");
        assert!(!near.contains(&"Crate 5".to_string()), "{near:?}");
        assert!(play.doc.entities.iter().any(|e| e.name() == "Crate 0"));
        go(&mut play, 176.0);
        let far = names(&play);
        assert!(far.contains(&"Crate 5".to_string()), "{far:?}");
        assert!(!far.contains(&"Crate 0".to_string()), "{far:?}");
        assert!(
            !play.doc.entities.iter().any(|e| e.name() == "Crate 0"),
            "the display document lets go too"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Playing a world with cells edited and not saved plays the edits:
    /// the open cell streams from the document, not its file, and isn't
    /// in the game twice.
    #[test]
    fn play_streams_the_cells_as_edited() {
        use automata_core::scene_file::{EntityData, SceneFile, TransformData};
        use automata_core::world_stream::WorldFile;
        let dir = std::env::temp_dir().join(format!("oberon_unsaved_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("land")).unwrap();
        let path = dir.join("land.world.ron");
        let world_file = WorldFile {
            cell_size: 32.0,
            far_distance: 0.0,
            cells: vec![(0, 0)],
            ..WorldFile::default()
        };
        std::fs::write(&path, world_file.to_ron().unwrap()).unwrap();
        let cell = SceneFile {
            version: 1,
            entities: vec![EntityData {
                name: Some("Crate".into()),
                transform: Some(TransformData::from(Transform::from_position(Vec3::new(
                    16.0, 1.0, 16.0,
                )))),
                ..EntityData::default()
            }],
        };
        std::fs::write(dir.join("land/0_0.cell.ron"), cell.to_ron().unwrap()).unwrap();
        let mut doc = Document::starter();
        let world = doc.create(CreateKind::Empty);
        doc.entities
            .iter_mut()
            .find(|e| e.id == world)
            .unwrap()
            .data
            .world_streamer = Some(automata_core::WorldStreamer {
            file: path.to_string_lossy().into_owned(),
            focus: String::new(),
        });
        doc.sync_world();
        assert_eq!(doc.open_cell((0, 0)), Ok(1));
        let id = doc
            .entities
            .iter()
            .find(|e| e.name() == "Crate")
            .map(|e| e.id)
            .unwrap();
        assert!(doc.rename_entity(id, "Edited Crate"));
        let mut play = PlaySession::start(&doc);
        let start = std::time::Instant::now();
        loop {
            play.update(1.0 / 60.0);
            let s = play.streaming().status().unwrap();
            if s.ready && s.pending == 0 && !s.loaded.is_empty() {
                break;
            }
            assert!(start.elapsed().as_secs() < 10, "never settled: {s:?}");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        play.update(1.0 / 60.0);
        let crates: Vec<String> = play
            .doc
            .entities
            .iter()
            .map(|e| e.name().to_string())
            .filter(|n| n == "Crate" || n == "Edited Crate")
            .collect();
        assert_eq!(crates, vec!["Edited Crate".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Scripts' spawns (`ctx.scene.spawn`, through the bridge's reply):
    /// the prefab's entities join the simulation, the scripts' view and
    /// the display document; a physics cube falls, a player gets the
    /// built-in controller, and a missing file is an error.
    #[test]
    fn spawned_prefabs_join_the_running_game() {
        use crate::bridge::SpawnRequest;
        let dir = std::env::temp_dir().join(format!("oberon_spawn_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("prefabs")).unwrap();
        let mut source = Document::starter();
        let cube = source.create(CreateKind::PhysicsCube);
        let file = source.prefab_of(cube).unwrap();
        std::fs::write(dir.join("prefabs/cube.prefab"), file.to_ron().unwrap()).unwrap();
        let player = source.create(CreateKind::Player);
        let file = source.prefab_of(player).unwrap();
        std::fs::write(dir.join("prefabs/player.prefab"), file.to_ron().unwrap()).unwrap();
        let mut doc = Document::starter();
        doc.save(Some(&dir.join("level.ron"))).unwrap();
        let doc = Document::load(&dir.join("level.ron")).unwrap();

        let mut play = PlaySession::start(&doc);
        let (bodies, characters) = (play.body_count(), play.character_count());
        let entities = play.doc.entities.len();
        let mut attributes = std::collections::BTreeMap::new();
        attributes.insert("hp".to_string(), automata_core::AttributeValue::Int(4));
        play.apply_frame(&FrameReply {
            spawns: vec![
                SpawnRequest {
                    id: -1,
                    prefab: "prefabs/cube.prefab".into(),
                    position: Some([0.0, 6.0, 0.0]),
                    scale: Some([0.5, 0.5, 0.5]),
                    name: Some("Dropped".into()),
                    attributes,
                    ..SpawnRequest::default()
                },
                SpawnRequest {
                    id: -2,
                    prefab: "prefabs/player.prefab".into(),
                    position: Some([4.0, 1.0, 0.0]),
                    ..SpawnRequest::default()
                },
                SpawnRequest {
                    id: -3,
                    prefab: "prefabs/missing.prefab".into(),
                    ..SpawnRequest::default()
                },
            ],
            ..FrameReply::default()
        });
        let input = play.frame_input();
        let [(-1, Ok(dropped)), (-2, Ok(_)), (-3, Err(missing))] = input.spawned.as_slice() else {
            panic!("{:?}", input.spawned);
        };
        assert!(missing.contains("missing.prefab"), "{missing}");
        assert_eq!(play.doc.entities.len(), entities + 2);
        assert_eq!(play.character_count(), characters + 1);
        let states = play.script_states(|rel| dir.join(rel));
        let state = states.iter().find(|s| s.id == *dropped).unwrap();
        assert_eq!(state.name, "Dropped");
        assert_eq!(state.position, [0.0, 6.0, 0.0]);
        assert_eq!(state.scale, [0.5, 0.5, 0.5]);
        assert_eq!(
            state.attributes["hp"],
            automata_core::AttributeValue::Int(4)
        );
        let entry = play.doc.entities.iter().find(|e| e.id == *dropped).unwrap();
        assert_eq!(
            entry.data.prefab.as_ref().unwrap().path,
            "prefabs/cube.prefab"
        );

        for _ in 0..60 {
            play.update(TIMESTEP);
        }
        assert!(play.body_count() > bodies, "the cube is simulated");
        let states = play.script_states(|rel| dir.join(rel));
        let y = states.iter().find(|s| s.id == *dropped).unwrap().position[1];
        assert!(y < 5.0, "the spawned cube falls: y = {y}");
        // The next reply's spawns replace the answers.
        play.apply_frame(&FrameReply::default());
        assert_eq!(play.frame_input().spawned.len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_physics_cube_falls_onto_the_ground_and_the_document_is_untouched() {
        let mut doc = Document::starter();
        let id = doc.create(CreateKind::PhysicsCube);
        let idx = doc.index_of(id).unwrap();
        let start_y = doc.entities[idx].data.transform.unwrap().position[1];

        let mut play = PlaySession::start(&doc);
        assert!(play.body_count() >= 2, "ground + cube are simulated");
        for _ in 0..240 {
            play.update(TIMESTEP);
        }
        let y = play.doc.entities[idx].data.transform.unwrap().position[1];
        assert!(y < start_y - 1.0, "the cube fell (from {start_y} to {y})");
        assert!(y > 0.0, "the ground stopped it (y = {y})");
        // The edited document is unchanged.
        assert_eq!(
            doc.entities[idx].data.transform.unwrap().position[1],
            start_y
        );
    }

    /// The Player after a frame: position, rotation (radians) and whether
    /// it stands on something.
    type Step = ([f32; 3], [f32; 3], bool);

    /// The Player of a fresh `template` project after each frame of Play:
    /// position, rotation (radians) and whether it stands on something.
    /// `keys(frame)` (from 1) are the keys held that frame. `None` without
    /// python3.
    fn play_template(
        template: crate::newproject::Template,
        frames: u32,
        keys: impl Fn(u32) -> Vec<&'static str>,
    ) -> Option<Vec<Step>> {
        play_template_at(template, frames, TIMESTEP, keys)
    }

    /// [`play_template`] with frames `dt` seconds apart (a 144 Hz screen:
    /// `1.0 / 144.0`).
    fn play_template_at(
        template: crate::newproject::Template,
        frames: u32,
        dt: f32,
        keys: impl Fn(u32) -> Vec<&'static str>,
    ) -> Option<Vec<Step>> {
        use crate::bridge::{BridgeMsg, ScriptBridge};
        static RUNS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let python = crate::bridge::default_python();
        std::process::Command::new(python)
            .arg("--version")
            .output()
            .ok()?;
        // A folder of its own: tests run at the same time, often on the
        // same template.
        let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "oberon_template_feel_{}_{}_{run}",
            template.name(),
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let game = root.join("game");
        crate::newproject::create(&game, template).unwrap();
        let doc = Document::load(&game.join("level.ron")).unwrap();
        let mut play = PlaySession::start(&doc);
        let mut bridge = ScriptBridge::start(python, &root.join("state"), &game).unwrap();
        let player = |play: &PlaySession| {
            let s = play
                .script_states(|p| PathBuf::from(p))
                .into_iter()
                .find(|s| s.name == "Player")
                .unwrap();
            (s.position, s.rotation, s.grounded)
        };
        let (mut steps, mut errors, mut frame) = (Vec::new(), Vec::new(), 0);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while frame < frames && std::time::Instant::now() < deadline {
            for msg in bridge.poll() {
                match msg {
                    BridgeMsg::Frame(w) => play.apply_frame(&w),
                    BridgeMsg::Error { msg, traceback, .. } => {
                        errors.push(format!("{msg}\n{traceback}"));
                    }
                    _ => {}
                }
            }
            if bridge.busy() {
                std::thread::sleep(std::time::Duration::from_millis(1));
                continue;
            }
            let held = keys(frame + 1);
            let states = play.script_states(|rel| doc.resolve(rel));
            if bridge.send_frame_with(dt, play.elapsed, &held, &states, &play.frame_input()) {
                play.update(dt);
                frame += 1;
                steps.push(player(&play));
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&root);
        assert!(errors.is_empty(), "{template:?}: {errors:?}");
        assert_eq!(steps.len(), frames as usize, "{template:?}: Play kept up");
        Some(steps)
    }

    /// Where the Player of a fresh `template` project ends up under
    /// `run_scene`, the runner exported games use (`automata.player` calls
    /// it), after `frames` frames `1/fps` s apart with D held from frame
    /// `from` for `hold` frames. `None` when the Python the tests use
    /// (`OBERON_TEST_PYTHON`, else python3) has no engine, unless
    /// `OBERON_TEST_NEEDS_ENGINE` is set (CI's engine job): then it fails.
    fn run_scene_template(
        template: crate::newproject::Template,
        fps: u32,
        frames: u32,
        from: u32,
        hold: u32,
    ) -> Option<[f32; 3]> {
        static RUNS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let python = std::env::var("OBERON_TEST_PYTHON")
            .ok()
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| crate::bridge::default_python().to_string());
        let has_engine = std::process::Command::new(&python)
            .args(["-c", "import automata"])
            .output()
            .is_ok_and(|o| o.status.success());
        if !has_engine {
            assert!(
                std::env::var_os("OBERON_TEST_NEEDS_ENGINE").is_none(),
                "{python} can't import automata"
            );
            eprintln!("skipped run_scene: {python} has no engine (set OBERON_TEST_PYTHON)");
            return None;
        }
        let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let game = std::env::temp_dir().join(format!(
            "oberon_runner_{}_{fps}_{}_{run}",
            template.name(),
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&game);
        crate::newproject::create(&game, template).unwrap();
        let code = format!(
            "import json\n\
             from automata.headless import run_report\n\
             r = run_report('level.ron', frames={frames}, fixed_delta=1 / {fps}, echo=None,\n\
             \x20              input=[{{'frame': {from}, 'hold': 'd', 'frames': {hold}}}])\n\
             assert r['ok'], r['error']\n\
             print(json.dumps(r['entities']['Player']['position']))\n"
        );
        let out = std::process::Command::new(&python)
            .args(["-c", &code])
            .current_dir(&game)
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&game);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{template:?} at {fps} fps: {}\n{stdout}",
            String::from_utf8_lossy(&out.stderr)
        );
        let line = stdout.lines().last().unwrap_or_default();
        let p: Vec<f32> = line
            .trim_matches(['[', ']'])
            .split(',')
            .map(|v| v.trim().parse().unwrap())
            .collect();
        Some([p[0], p[1], p[2]])
    }

    /// "Works in Play, broken in the build": the new-project players must
    /// walk the same in Play and under `run_scene` (what exported games
    /// run), at 60 and 144 fps. Each holds D for half a second and must
    /// cover what its SPEED says, give or take its easing in and out, and
    /// stop at the same place on every runner and frame rate (skipped
    /// without python3; `run_scene` skipped without the engine).
    #[test]
    fn template_players_walk_alike_on_every_runner_and_frame_rate() {
        use crate::newproject::Template;
        for (template, speed) in [(Template::ThreeD, 5.0_f32), (Template::TwoD, 6.0)] {
            let mut walked = Vec::new();
            for fps in [60_u32, 144] {
                // Settle for a quarter second, hold D for half a second,
                // then let it stop.
                let (from, hold, frames) = (fps / 4, fps / 2, fps * 3 / 2);
                let Some(steps) = play_template_at(template, frames, 1.0 / fps as f32, |f| {
                    if (from..from + hold).contains(&f) {
                        vec!["d"]
                    } else {
                        vec![]
                    }
                }) else {
                    return;
                };
                let start = steps[from as usize - 2].0[0];
                walked.push((
                    format!("Play {fps} fps"),
                    steps.last().unwrap().0[0] - start,
                ));
                if let Some(end) = run_scene_template(template, fps, frames, from, hold) {
                    walked.push((format!("run_scene {fps} fps"), end[0] - start));
                }
            }
            for (runner, d) in &walked {
                assert!(
                    (d - speed * 0.5).abs() < 0.12 * speed * 0.5,
                    "{template:?} walks about {} m in half a second at {speed} m/s, \
                     but {runner} walked {d} m: {walked:?}",
                    speed * 0.5
                );
            }
            let (low, high) = walked
                .iter()
                .fold((f32::MAX, f32::MIN), |(lo, hi), (_, d)| {
                    (lo.min(*d), hi.max(*d))
                });
            assert!(
                high - low < 0.1,
                "{template:?} walks alike everywhere: {walked:?}"
            );
            eprintln!("{template:?}: {walked:?}");
        }
    }

    /// The new-project players ease into and out of a walk instead of
    /// starting and stopping dead, and the 3D one turns to face where it
    /// walks (skipped without python3).
    #[test]
    fn template_players_ease_in_and_out_of_a_walk() {
        use crate::newproject::Template;
        for (template, speed) in [(Template::ThreeD, 5.0_f32), (Template::TwoD, 6.0)] {
            // Hold D (walk right) on frames 20 to 59, then let go.
            let Some(steps) = play_template(template, 90, |f| {
                if (20..60).contains(&f) {
                    vec!["d"]
                } else {
                    vec![]
                }
            }) else {
                return;
            };
            let dx: Vec<f32> = steps.windows(2).map(|w| w[1].0[0] - w[0].0[0]).collect();
            let full = speed * TIMESTEP;
            let first = dx.iter().position(|d| *d > 1e-4).expect("it walked");
            assert!(
                dx[first] < 0.5 * full,
                "{template:?}: eases in, not full speed at once: {dx:?}"
            );
            assert!(
                (dx[50] - full).abs() < 0.05 * full,
                "{template:?}: reaches full speed: {dx:?}"
            );
            let stop = dx.iter().rposition(|d| *d > 1e-4).unwrap();
            assert!(
                (62..72).contains(&stop),
                "{template:?}: slides a little after letting go, then stops: {dx:?}"
            );
            if template == Template::ThreeD {
                // Forward is -z: facing +x is a quarter turn clockwise.
                let yaw = steps[60].1[1];
                assert!(
                    (yaw + std::f32::consts::FRAC_PI_2).abs() < 0.05,
                    "faces where it walked: {yaw}"
                );
            }
        }
    }

    /// The new-project players jump when Space comes a moment after walking
    /// off a ledge (coyote time) or a moment before landing (a jump
    /// buffer), but not long after or long before (skipped without
    /// python3).
    #[test]
    fn template_players_forgive_late_and_early_jumps() {
        use crate::newproject::Template;
        // The first frame from `from` on where the player rises.
        let rises = |steps: &[Step], from: usize| {
            (from.max(1)..steps.len()).find(|&i| steps[i].0[1] > steps[i - 1].0[1] + 1e-3)
        };
        for template in [Template::ThreeD, Template::TwoD] {
            // Walk left (A) off the edge of the ground.
            let walk = |f: u32| f >= 5;
            let Some(steps) =
                play_template(template, 160, |f| if walk(f) { vec!["a"] } else { vec![] })
            else {
                return;
            };
            // (By frame 30 it has settled onto the ground and is walking.)
            let stand = steps[30].0[1];
            let off = (30..steps.len())
                .find(|&i| steps[i].0[1] < stand - 0.01)
                .expect("walked off the edge") as u32;
            for (late, jumps) in [(3, true), (15, false)] {
                let press = off + late;
                let steps = play_template(template, press + 30, |f| {
                    let mut keys = if walk(f) { vec!["a"] } else { vec![] };
                    if f == press {
                        keys.push("space");
                    }
                    keys
                })
                .unwrap();
                assert_eq!(
                    rises(&steps, off as usize).is_some(),
                    jumps,
                    "{template:?}: Space {late} frames after walking off the edge"
                );
            }

            // Jump in place, then press again just before landing.
            let hop = 20;
            let steps = play_template(
                template,
                120,
                |f| {
                    if f == hop {
                        vec!["space"]
                    } else {
                        vec![]
                    }
                },
            )
            .unwrap();
            let up = rises(&steps, hop as usize).expect("it jumped");
            let falls = (up + 1..steps.len())
                .find(|&i| steps[i].0[1] < steps[i - 1].0[1] - 1e-4)
                .expect("it came down");
            let land = (falls..steps.len())
                .find(|&i| steps[i].0[1] >= steps[i - 1].0[1] - 1e-4)
                .expect("it landed") as u32;
            for (early, jumps) in [(4, true), (15, false)] {
                let again = land - early;
                let steps = play_template(template, land + 30, |f| {
                    if f == hop || f == again {
                        vec!["space"]
                    } else {
                        vec![]
                    }
                })
                .unwrap();
                let second = rises(&steps, land as usize);
                assert_eq!(
                    second.is_some(),
                    jumps,
                    "{template:?}: Space {early} frames before landing (lands at {land}): {second:?}"
                );
                if let Some(at) = second {
                    assert!(
                        at <= land as usize + 3,
                        "{template:?}: the buffered jump goes on landing: {at} vs {land}"
                    );
                }
            }
        }
    }

    /// A scripted character that turns to face where it walks, every
    /// frame, walks at the speed it asks for in a 144 fps Play (smoothing
    /// on, so frames fall between physics steps). Turning used to count as
    /// a script moving it: the smoothed, part-way position went back to
    /// physics each frame and it crawled at about half speed (skipped
    /// without python3).
    #[test]
    fn a_character_turning_to_face_its_walk_keeps_full_speed_in_play() {
        use crate::bridge::{BridgeMsg, ScriptBridge};
        let python = crate::bridge::default_python();
        if std::process::Command::new(python)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let game = std::env::temp_dir().join(format!("oberon_turning_walk_{}", std::process::id()));
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(
            game.join("walker.py"),
            "def update(entity, ctx):\n\
             \x20   entity.character_velocity = (7.0, -3.0, 0.0)\n\
             \x20   # Face +x, wobbling a little the way a player's facing does.\n\
             \x20   yaw = 1.5708 + 0.05 * ((ctx.time.frame % 7) - 3)\n\
             \x20   entity.transform.rotation_euler = (0.0, yaw, 0.0)\n",
        )
        .unwrap();
        let mut doc = Document::starter();
        let idx = player_index(&doc);
        doc.entities[idx].data.script = Some(automata_core::Script {
            path: "walker.py".into(),
        });
        let mut play = PlaySession::start(&doc);
        play.set_smoothing(true);
        let runtime = game.join(".oberon");
        let mut bridge = ScriptBridge::start(python, &runtime, &game).unwrap();
        let dt = 1.0 / 144.0;
        let x = |play: &PlaySession| play.doc.entities[idx].data.transform.unwrap().position[0];
        let (mut start, mut errors) = (None, Vec::new());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while play.elapsed < 1.25 && std::time::Instant::now() < deadline {
            for msg in bridge.poll() {
                match msg {
                    BridgeMsg::Frame(w) => play.apply_frame(&w),
                    BridgeMsg::Error { msg, traceback, .. } => {
                        errors.push(format!("{msg}\n{traceback}"));
                    }
                    _ => {}
                }
            }
            if bridge.busy() {
                std::thread::sleep(std::time::Duration::from_millis(1));
                continue;
            }
            if start.is_none() && play.elapsed >= 0.25 {
                start = Some((play.elapsed, x(&play)));
            }
            let states = play.script_states(|rel| game.join(rel));
            let input = play.frame_input();
            if bridge.send_frame_with(dt, play.elapsed, &[], &states, &input) {
                play.update(dt);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&game);
        assert!(errors.is_empty(), "{errors:?}");
        let (t0, x0) = start.expect("Play got going");
        let speed = (x(&play) - x0) / (play.elapsed - t0);
        assert!(
            (speed - 7.0).abs() < 0.2,
            "asked for 7 m/s, walked at {speed:.2} m/s"
        );
    }

    /// The cube's drawn height each frame of a 144 fps Play.
    fn cube_heights(settings: Option<automata_physics::PhysicsSettings>) -> (f32, Vec<f32>) {
        let mut doc = Document::starter();
        let id = doc.create(CreateKind::PhysicsCube);
        let idx = doc.index_of(id).unwrap();
        if let Some(settings) = settings {
            let world = doc.create(CreateKind::Empty);
            let w = doc.index_of(world).unwrap();
            doc.entities[w].data.physics_settings = Some(settings);
        }
        let mut play = PlaySession::start(&doc);
        play.set_smoothing(true);
        let heights = (0..40)
            .map(|_| {
                play.update(1.0 / 144.0);
                play.doc.entities[idx].data.transform.unwrap().position[1]
            })
            .collect();
        (play.timestep, heights)
    }

    #[test]
    fn play_honours_collision_layers_and_tells_scripts() {
        let mut doc = Document::starter();
        let world = doc.create(CreateKind::Empty);
        let w = doc.index_of(world).unwrap();
        doc.entities[w].data.physics_settings = Some(automata_physics::PhysicsSettings {
            layers: vec!["Ghosts".into(), "World".into()],
            ignore: vec![("Ghosts".into(), "World".into())],
            ..Default::default()
        });
        let ground = doc
            .entities
            .iter()
            .position(|e| e.name() == "Ground")
            .unwrap();
        doc.entities[ground]
            .data
            .collider_3d
            .as_mut()
            .unwrap()
            .layer = "World".into();
        let solid = doc.create(CreateKind::PhysicsCube);
        let ghost = doc.create(CreateKind::PhysicsCube);
        let (s, g) = (doc.index_of(solid).unwrap(), doc.index_of(ghost).unwrap());
        doc.entities[g].data.collider_3d.as_mut().unwrap().layer = "Ghosts".into();
        let mut play = PlaySession::start(&doc);
        let input = play.frame_input();
        assert_eq!(input.layer_names, ["Default", "Ghosts", "World"]);
        let ground_id = play.doc.entities[ground].id;
        let ghost_id = play.doc.entities[g].id;
        assert!(input.collider_layers.contains(&(ground_id, 1 << 2)));
        assert!(input.collider_layers.contains(&(ghost_id, 1 << 1)));
        for _ in 0..240 {
            play.update(1.0 / 60.0);
        }
        let y = |i: usize| play.doc.entities[i].data.transform.unwrap().position[1];
        assert!(y(s) > 0.0, "the plain cube lands: {}", y(s));
        assert!(y(g) < -2.0, "the ghost falls through the World: {}", y(g));
    }

    #[test]
    fn play_shows_bodies_between_steps_at_the_scenes_rate() {
        let (timestep, smooth) = cube_heights(None);
        assert!((timestep - TIMESTEP).abs() < 1e-9);
        for pair in smooth[3..].windows(2) {
            assert!(pair[1] < pair[0], "lower every frame: {smooth:?}");
        }
        let (timestep, choppy) = cube_heights(Some(automata_physics::PhysicsSettings {
            rate: 30,
            smooth: false,
            ..Default::default()
        }));
        assert!((timestep - 1.0 / 30.0).abs() < 1e-9);
        let repeats = choppy[3..]
            .windows(2)
            .filter(|p| (p[0] - p[1]).abs() < 1e-6)
            .count();
        assert!(repeats > 20, "30 Hz unsmoothed repeats: {choppy:?}");
    }

    #[test]
    fn the_player_walks_with_the_input_and_lands_on_the_ground() {
        let doc = Document::starter();
        let idx = doc
            .entities
            .iter()
            .position(|e| e.name() == "Player")
            .unwrap();
        let start = doc.entities[idx].data.transform.unwrap().position;
        let mut play = PlaySession::start(&doc);
        assert_eq!(play.character_count(), 1);
        assert!(play.dynamic_count() >= 3, "the crates are dynamic");
        // Camera yaw 0 looks down -Z: forward is -Z.
        play.input = PlayInput {
            forward: 1.0,
            ..PlayInput::default()
        };
        for _ in 0..60 {
            play.update(TIMESTEP);
        }
        let end = play.doc.entities[idx].data.transform.unwrap().position;
        assert!(
            end[2] < start[2] - 2.0,
            "walked forward: {start:?} -> {end:?}"
        );
        assert!(end[1] > 0.5 && end[1] < 1.5, "stays on the ground: {end:?}");
        let pos = play.player_position().unwrap();
        assert!((pos.z - end[2]).abs() < 1e-4);
    }

    #[test]
    fn the_navigation_mesh_bakes_and_saves_next_to_the_scene() {
        let dir = std::env::temp_dir().join(format!("oberon_nav_bake_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut doc = Document::starter();
        let id = doc.create(CreateKind::Empty);
        assert!(doc.add_component(id, crate::doc::ComponentKind::Navigation));
        assert!(
            PlaySession::bake_nav_to_file(&mut doc, id).is_err(),
            "an unsaved scene has nowhere to keep the mesh"
        );
        doc.save(Some(&dir.join("arena.scene.ron"))).unwrap();
        let (path, mesh) = PlaySession::bake_nav_to_file(&mut doc, id).unwrap();
        assert_eq!(path, dir.join("arena.nav.ron"));
        assert!(
            mesh.area() > 50.0,
            "the ground is walkable: {} m²",
            mesh.area()
        );
        let i = doc.index_of(id).unwrap();
        assert_eq!(
            doc.entities[i].data.navigation.as_ref().unwrap().file,
            "arena.nav.ron"
        );
        let loaded = automata_nav::NavMesh::load(&path).unwrap();
        assert!((loaded.area() - mesh.area()).abs() < 1e-3);
        // Playing uses the saved mesh.
        let play = PlaySession::start(&doc);
        assert!(
            play.nav().is_some() && play.nav_warning.is_none(),
            "{:?}",
            play.nav_warning
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nav_agents_walk_to_their_targets_in_play_mode() {
        let mut doc = Document::starter();
        let id = doc.create(CreateKind::Empty);
        assert!(doc.add_component(id, crate::doc::ComponentKind::NavAgent));
        let i = doc.index_of(id).unwrap();
        doc.modify(id, false, |d| {
            d.transform.as_mut().unwrap().position = [-3.0, 0.0, 3.0];
        });
        let mut play = PlaySession::start(&doc);
        assert!(play.nav().is_some(), "baked when play starts");
        let goal = glam::Vec3::new(3.0, 0.0, 3.0);
        for agent in play
            .scene
            .world_mut()
            .query_mut::<&mut automata_nav::NavAgent>()
        {
            agent.target = Some(automata_nav::NavTarget::Point(goal));
        }
        play.update(TIMESTEP);
        assert_eq!(play.agent_paths().len(), 1, "it has somewhere to go");
        for _ in 0..240 {
            play.update(TIMESTEP);
        }
        let end = glam::Vec3::from(play.doc.entities[i].data.transform.unwrap().position);
        assert!(end.distance(goal) < 0.3, "it got there: {end}");
        assert!(play.agent_paths().is_empty(), "and stopped");
    }

    #[test]
    fn joints_hold_in_play_mode_and_scripts_can_drive_them() {
        use automata_physics::{Joint, JointMotor};
        let mut doc = Document::new();
        let i = doc.add_entity_named("Hook");
        let hook = doc.entities[i].id;
        doc.modify(hook, false, |d| {
            d.transform = Some(TransformData {
                position: [0.0, 5.0, 0.0],
                ..TransformData::default()
            });
        });
        let i = doc.add_entity_named("Lamp");
        let lamp = doc.entities[i].id;
        doc.modify(lamp, false, |d| {
            d.transform = Some(TransformData {
                position: [1.5, 5.0, 0.0],
                ..TransformData::default()
            });
            crate::doc::ComponentKind::Joint.add_to(d);
            d.joint = Some(
                Joint::ball()
                    .connected_to("Hook")
                    .anchor(glam::Vec3::new(-1.5, 0.0, 0.0)),
            );
        });
        let i = doc.add_entity_named("Wheel");
        let wheel = doc.entities[i].id;
        doc.modify(wheel, false, |d| {
            d.transform = Some(TransformData {
                position: [6.0, 1.0, 0.0],
                ..TransformData::default()
            });
            crate::doc::ComponentKind::Joint.add_to(d);
            d.joint = Some(Joint::hinge(glam::Vec3::Z).motor(JointMotor::speed(2.0)));
        });
        let mut play = PlaySession::start(&doc);
        let pos = |play: &PlaySession, id: u64| {
            let e = play.doc.entities.iter().find(|e| e.id == id).unwrap();
            glam::Vec3::from(e.data.transform.unwrap().position)
        };
        let mut lowest = f32::MAX;
        for _ in 0..90 {
            play.update(TIMESTEP);
            let lamp_pos = pos(&play, lamp);
            lowest = lowest.min(lamp_pos.y);
            assert!(
                (lamp_pos.distance(glam::Vec3::new(0.0, 5.0, 0.0)) - 1.5).abs() < 0.05,
                "the lamp swings on its 1.5 m cord: {lamp_pos}"
            );
        }
        assert!(lowest < 3.6, "and swung through the bottom ({lowest})");
        let states = play.script_states(|p| PathBuf::from(p));
        let lamp_state = states.iter().find(|s| s.id == lamp).unwrap();
        let (joint, state) = lamp_state.joint.as_ref().expect("scripts see the joint");
        assert_eq!(joint.connected.as_deref(), Some("Hook"));
        assert!(state.attached && state.force > 0.0, "{state:?}");
        // A script lets go of the lamp.
        play.apply_script_writes(&[crate::bridge::EntityWrite {
            id: lamp,
            joint: Some(automata_physics::JointEdit {
                enabled: Some(false),
                ..Default::default()
            }),
            ..Default::default()
        }]);
        let before = pos(&play, lamp).y;
        for _ in 0..30 {
            play.update(TIMESTEP);
        }
        assert!(pos(&play, lamp).y < before - 0.5, "it fell once let go");
        assert!(
            pos(&play, wheel).distance(glam::Vec3::new(6.0, 1.0, 0.0)) < 0.05,
            "axle holds"
        );
    }

    #[test]
    fn pausing_freezes_the_simulation() {
        let mut doc = Document::starter();
        doc.create(CreateKind::PhysicsCube);
        let mut play = PlaySession::start(&doc);
        play.paused = true;
        play.update(1.0);
        assert_eq!(play.steps, 0);
    }

    /// The CC0 robot from the Robot Plaza example (14 clips).
    pub(crate) const ROBOT: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/oberon/robot_plaza/models/robot.glb"
    );

    #[test]
    fn animated_models_play_on_start_and_take_script_requests() {
        let mut doc = Document::new();
        let id = doc.create_model(ROBOT, "Robot", [0.0; 3]);
        let data = &mut doc.entities[0].data;
        assert_eq!(
            data.animation.as_ref().map(|a| a.clip.as_str()),
            Some("Idle"),
            "dropped-in animated models get an Animation"
        );
        let mut play = PlaySession::start(&doc);
        play.update(0.2);
        play.update(0.2);
        let state = |play: &PlaySession| {
            let states = play.script_states(|p| PathBuf::from(p));
            states
                .into_iter()
                .find(|s| s.id == id)
                .unwrap()
                .anim
                .unwrap()
        };
        let s = state(&play);
        assert_eq!(s.clip.as_deref(), Some("Idle"));
        assert!(s.playing && (s.time - 0.4).abs() < 1e-4, "{s:?}");
        assert_eq!(s.clips.len(), 14);

        play.apply_script_writes(&[EntityWrite {
            id,
            anim: vec![automata_scene::AnimationCommand::Play {
                clip: "Wave".into(),
                options: automata_scene::PlayOptions {
                    looping: false,
                    fade: 0.25,
                    ..automata_scene::PlayOptions::default()
                },
            }],
            ..EntityWrite::default()
        }]);
        play.update(0.1);
        let s = state(&play);
        assert_eq!(s.clip.as_deref(), Some("Wave"));
        assert!(!s.looping && (s.time - 0.1).abs() < 1e-4, "{s:?}");
        for _ in 0..30 {
            play.update(0.1);
        }
        assert!(!state(&play).playing, "a one-shot ends");
    }

    /// A 2D player lands on a tilemap's floor and walks along it with
    /// the arrow keys; its sprite's clip plays, scripts switch it, and
    /// the 2D camera follows.
    #[test]
    fn a_2d_player_walks_on_a_tilemap_and_the_camera_follows() {
        let mut doc = Document::new();
        let _map = doc.create(CreateKind::Tilemap);
        let cam = doc.create(CreateKind::Camera2D);
        let player = doc.create(CreateKind::Player2D);
        {
            let i = doc.index_of(player).unwrap();
            let sprite = doc.entities[i].data.sprite.as_mut().unwrap();
            sprite.columns = 4;
            sprite.clips = vec![
                automata_scene::SpriteClip::new("idle", 0, 1, 10.0),
                automata_scene::SpriteClip::new("run", 2, 3, 10.0),
            ];
            sprite.play = "idle".into();
        }
        assert!(crate::doc::scene_is_2d(&doc));
        let mut play = PlaySession::start(&doc);
        assert!(
            play.scene_camera().is_some_and(|c| c.ortho > 0.0),
            "seen through the 2D camera"
        );
        let pos = |play: &PlaySession, id: u64| {
            let i = play.doc.index_of(id).unwrap();
            play.doc.entities[i].data.transform.unwrap().position
        };
        for _ in 0..60 {
            play.update(1.0 / 60.0);
        }
        let landed = pos(&play, player);
        // The floor row's top is at y = -1; the collider is 1 tall.
        assert!(
            (landed[1] - (-0.5)).abs() < 0.15,
            "stands on the floor: {landed:?}"
        );
        let state = |play: &PlaySession| {
            play.script_states(|p| PathBuf::from(p))
                .into_iter()
                .find(|s| s.id == player)
                .unwrap()
        };
        let s = state(&play);
        assert!(s.grounded, "grounded in the 2D world");
        assert_eq!(s.spr.as_ref().unwrap().playing, "idle");
        play.input.right = 1.0;
        for _ in 0..60 {
            play.update(1.0 / 60.0);
        }
        let walked = pos(&play, player);
        assert!(
            walked[0] > landed[0] + 2.0,
            "walks right: {landed:?} -> {walked:?}"
        );
        assert!(
            (walked[1] - landed[1]).abs() < 0.15,
            "along the floor: {walked:?}"
        );
        let cam_at = pos(&play, cam);
        assert!(cam_at[0] > 1.0, "the camera follows: {cam_at:?}");
        play.apply_script_writes(&[EntityWrite {
            id: player,
            spr: Some(automata_scene::SpriteEdit {
                play: Some(("run".into(), false)),
                flip_x: Some(true),
                ..automata_scene::SpriteEdit::default()
            }),
            ..EntityWrite::default()
        }]);
        play.update(0.25);
        let spr = state(&play).spr.unwrap();
        assert_eq!(spr.playing, "run");
        assert!(spr.flip_x);
        assert!((2..=3).contains(&spr.frame), "a run frame: {}", spr.frame);
    }

    /// The 2D platformer example plays in Oberon: holding right and
    /// hopping, the player runs along the tilemap (its clips following),
    /// the camera keeps up, and the HUD counts coins.
    #[test]
    fn the_platformer_example_plays() {
        use crate::bridge::{BridgeMsg, HudKind, ScriptBridge};
        let python = crate::bridge::default_python();
        if std::process::Command::new(python)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let game = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/oberon/platformer");
        let doc = Document::load(&game.join("level.ron")).unwrap();
        assert!(crate::doc::scene_is_2d(&doc), "opens in the 2D view");
        let state = std::env::temp_dir().join(format!("oberon_platformer_{}", std::process::id()));
        let mut play = PlaySession::start(&doc);
        play.update(TIMESTEP);
        let mut bridge = ScriptBridge::start(python, &state, &game).unwrap();
        let player = |play: &PlaySession| {
            play.script_states(|p| PathBuf::from(p))
                .into_iter()
                .find(|s| s.name == "Player")
                .unwrap()
        };
        let start = player(&play).position;
        let mut errors = Vec::new();
        let mut clips = HashSet::new();
        let mut hud = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while play.elapsed < 3.0 && std::time::Instant::now() < deadline {
            for msg in bridge.poll() {
                match msg {
                    BridgeMsg::Frame(w) => play.apply_frame(&w),
                    BridgeMsg::Error { msg, traceback, .. } => {
                        errors.push(format!("{msg}\n{traceback}"));
                    }
                    _ => {}
                }
            }
            if let Some(spr) = player(&play).spr {
                clips.insert(spr.playing.clone());
            }
            // Run right, jumping every 0.8 s (holding it 0.3 s).
            let hop = play.elapsed % 0.8 < 0.3;
            let keys: &[&str] = if hop { &["d", "space"] } else { &["d"] };
            let states = play.script_states(|rel| doc.resolve(rel));
            if bridge.send_frame_with(TIMESTEP, play.elapsed, keys, &states, &play.frame_input()) {
                play.update(TIMESTEP);
                hud.clone_from(&play.hud);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&state);
        assert!(errors.is_empty(), "{errors:?}");
        let end = player(&play).position;
        assert!(end[0] > start[0] + 8.0, "ran right: {start:?} -> {end:?}");
        assert!(end[1] > 1.5, "still on the level: {end:?}");
        for clip in ["run", "jump", "fall"] {
            assert!(clips.contains(clip), "{clip} played: {clips:?}");
        }
        let cam = play
            .doc
            .entities
            .iter()
            .find(|e| e.name() == "Camera")
            .and_then(|e| e.data.transform)
            .unwrap()
            .position;
        assert!(cam[0] > 8.8, "the camera follows: {cam:?}");
        let labels: Vec<&str> = hud
            .iter()
            .filter_map(|h| match &h.kind {
                HudKind::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            labels.iter().any(|t| t.ends_with("/ 11")),
            "the coin count: {labels:?}"
        );
    }

    /// Machine Requiem in Play: Echo's sword hits through a hit volume
    /// attached to her (scaled) model's sword bone, switched by animation
    /// events; machines and their shots use projectiles, hit volumes and
    /// messages. Tapping J (the light combo) for a few seconds of play
    /// kills machines of the first wave, without a script error.
    #[test]
    fn machine_requiems_blade_cuts_in_play_mode() {
        use crate::bridge::{BridgeMsg, ScriptBridge};
        let python = crate::bridge::default_python();
        if std::process::Command::new(python)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let game = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/oberon/machine_requiem");
        let doc = Document::load(&game.join("level.ron")).unwrap();
        let state = std::env::temp_dir().join(format!("oberon_requiem_{}", std::process::id()));
        let mut play = PlaySession::start(&doc);
        play.update(TIMESTEP);
        let mut bridge = ScriptBridge::start(python, &state, &game).unwrap();
        let score = |play: &PlaySession| {
            play.script_states(|p| PathBuf::from(p))
                .into_iter()
                .find(|s| s.name == "Rules")
                .and_then(|s| match s.attributes.get("score") {
                    Some(automata_core::AttributeValue::Int(n)) => Some(*n),
                    _ => None,
                })
                .unwrap_or(0)
        };
        let mut errors = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        while play.elapsed < 9.0 && score(&play) == 0 && std::time::Instant::now() < deadline {
            for msg in bridge.poll() {
                match msg {
                    BridgeMsg::Frame(w) => play.apply_frame(&w),
                    BridgeMsg::Error { msg, traceback, .. } => {
                        errors.push(format!("{msg}\n{traceback}"));
                    }
                    _ => {}
                }
            }
            // A light swing every quarter second, from 1.5 s on.
            let tap = play.elapsed > 1.5 && play.elapsed % 0.25 < 0.04;
            let keys: &[&str] = if tap { &["j"] } else { &[] };
            let states = play.script_states(|rel| doc.resolve(rel));
            if bridge.send_frame_with(TIMESTEP, play.elapsed, keys, &states, &play.frame_input()) {
                play.update(TIMESTEP);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&state);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(
            score(&play) > 0,
            "the blade killed nothing in {:.1} s",
            play.elapsed
        );
    }

    #[test]
    fn ragdolls_fall_in_play_mode_and_scripts_stand_them_back_up() {
        let mut doc = Document::starter();
        let id = doc.create_model(ROBOT, "Robot", [0.0, 0.0, 6.0]);
        assert!(doc.add_component(id, crate::doc::ComponentKind::Ragdoll));
        let i = doc.index_of(id).unwrap();
        let stand = doc.entities[i].data.transform.unwrap().position;
        let mut play = PlaySession::start(&doc);
        let rag = |play: &PlaySession| {
            play.script_states(|p| PathBuf::from(p))
                .into_iter()
                .find(|s| s.id == id)
                .unwrap()
                .rag
                .unwrap()
        };
        play.update(0.1);
        assert!(!rag(&play).limp, "it starts animated");
        play.apply_script_writes(&[EntityWrite {
            id,
            rag: Some(automata_scene::RagdollEdit {
                active: Some(true),
                pushes: vec![automata_scene::RagdollPush {
                    bone: None,
                    impulse: glam::Vec3::new(150.0, 0.0, 0.0),
                }],
                ..automata_scene::RagdollEdit::default()
            }),
            ..EntityWrite::default()
        }]);
        for _ in 0..100 {
            play.update(0.1);
            if rag(&play).resting {
                break;
            }
        }
        let down = rag(&play);
        assert!(down.limp && down.resting, "it fell and lay still: {down:?}");
        let hips = down.hips.unwrap();
        assert!(
            hips.y < stand[1] - 0.3,
            "on the floor: {hips} (stood at {stand:?})"
        );
        play.apply_script_writes(&[EntityWrite {
            id,
            rag: Some(automata_scene::RagdollEdit {
                active: Some(false),
                ..automata_scene::RagdollEdit::default()
            }),
            ..EntityWrite::default()
        }]);
        for _ in 0..10 {
            play.update(0.1);
        }
        let up = rag(&play);
        assert!(
            !up.limp && up.weight < 1e-3,
            "back in its animation: {up:?}"
        );
        let at = play.doc.entities[i].data.transform.unwrap().position;
        assert!(
            (at[1] - stand[1]).abs() < 0.05,
            "standing as tall as before: {at:?}"
        );
        assert!(at[0] > stand[0] + 0.3, "where it fell: {at:?}");
    }

    fn player_index(doc: &Document) -> usize {
        doc.entities
            .iter()
            .position(|e| e.name() == "Player")
            .unwrap()
    }

    #[test]
    fn scripted_entities_are_reported_and_take_script_writes() {
        let mut doc = Document::starter();
        let idx = player_index(&doc);
        let id = doc.entities[idx].id;
        doc.entities[idx].data.script = Some(automata_core::Script {
            path: "scripts/player.py".into(),
        });
        doc.entities[idx]
            .data
            .attributes
            .insert("hp".into(), automata_core::AttributeValue::Int(3));
        let mut play = PlaySession::start(&doc);
        assert_eq!(play.script_count(), 1);

        let states = play.script_states(|rel| PathBuf::from("/game").join(rel));
        let me = states.iter().find(|s| s.id == id).unwrap();
        assert_eq!(me.script, Some(PathBuf::from("/game/scripts/player.py")));
        assert_eq!(me.attributes["hp"], automata_core::AttributeValue::Int(3));
        assert!(me.velocity.is_some(), "characters report their velocity");
        assert!(
            states.iter().any(|s| s.script.is_none()),
            "other entities come along"
        );

        // A scripted character ignores the built-in WASD controller.
        play.input = PlayInput {
            forward: 1.0,
            ..PlayInput::default()
        };
        let start = play.doc.entities[idx].data.transform.unwrap().position;
        let mut attrs = std::collections::BTreeMap::new();
        attrs.insert("hp".to_string(), automata_core::AttributeValue::Int(2));
        play.apply_script_writes(&[EntityWrite {
            id,
            velocity: Some([2.0, 0.0, 0.0]),
            attributes: Some(attrs),
            scale: Some([2.0, 2.0, 2.0]),
            ..EntityWrite::default()
        }]);
        for _ in 0..30 {
            play.update(TIMESTEP);
        }
        let end = play.doc.entities[idx].data.transform.unwrap();
        assert!(
            end.position[0] > start[0] + 0.5,
            "moved along +X by the script: {end:?}"
        );
        assert!(
            (end.position[2] - start[2]).abs() < 0.1,
            "not by WASD: {end:?}"
        );
        assert_eq!(end.scale, [2.0, 2.0, 2.0]);
        assert_eq!(
            play.doc.entities[idx].data.attributes["hp"],
            automata_core::AttributeValue::Int(2)
        );
        // The edited document is untouched.
        assert_eq!(
            doc.entities[idx].data.attributes["hp"],
            automata_core::AttributeValue::Int(3)
        );
    }

    /// Force Zones in Play (H2a): the hero on the default controls drifts
    /// with the wind and a jump pad throws it far higher than a jump;
    /// scripts see the pad's zone, the launch and what the hero stands on.
    #[test]
    fn the_default_hero_feels_wind_and_jump_pads() {
        use automata_physics::{
            CharacterController, CharacterVelocity, Collider3D, ForceZone, RigidBody,
        };
        let at = |x: f32, y: f32| {
            Some(TransformData::from(Transform::from_position(Vec3::new(
                x, y, 0.0,
            ))))
        };
        let level = |zone: ForceZone, size: Vec3, centre_y: f32| {
            let mut doc = Document::new();
            let ground = doc.push_spawned(automata_core::EntityData {
                name: Some("Ground".into()),
                transform: at(0.0, -0.5),
                collider_3d: Some(Collider3D::cuboid(80.0, 1.0, 20.0)),
                ..Default::default()
            });
            let hero = doc.push_spawned(automata_core::EntityData {
                name: Some("Hero".into()),
                transform: at(0.0, 1.0),
                rigid_body: Some(RigidBody::kinematic_position()),
                collider_3d: Some(Collider3D::capsule(0.4, 0.3)),
                character_controller: Some(CharacterController::new().snap_to_ground(0.2)),
                character_velocity: Some(CharacterVelocity::default()),
                ..Default::default()
            });
            let zone = doc.push_spawned(automata_core::EntityData {
                name: Some("Zone".into()),
                transform: at(0.0, centre_y),
                collider_3d: Some(Collider3D::cuboid(size.x, size.y, size.z).sensor(true)),
                force_zone: Some(zone),
                ..Default::default()
            });
            (doc, ground, hero, zone)
        };

        // Wind along +X: the hero, standing still, is blown along.
        let (doc, ground, hero, _) = level(
            ForceZone::directional(Vec3::X, 8.0),
            Vec3::new(8.0, 4.0, 8.0),
            1.5,
        );
        let mut play = PlaySession::start(&doc);
        for _ in 0..60 {
            play.update(TIMESTEP);
        }
        let p = play.player_position().unwrap();
        assert!(p.x > 0.8 && p.x < 3.5 && p.z.abs() < 1e-3, "{p}");
        let states = play.script_states(|p| PathBuf::from(p));
        let me = states.iter().find(|s| s.id == hero).unwrap();
        assert_eq!(me.ground, Some(ground));
        assert!((me.push[0] - 8.0).abs() < 1e-3, "{:?}", me.push);

        // A jump pad under the hero: launched once, way up.
        let (doc, _, hero, pad) = level(
            ForceZone::impulse(Vec3::Y, 14.0),
            Vec3::new(2.0, 1.0, 2.0),
            0.5,
        );
        let mut play = PlaySession::start(&doc);
        let (mut top, mut launches) = (0.0_f32, 0);
        // One second: up and still in the air (landing back on the pad
        // launches it again, about 1.4 s in).
        for _ in 0..60 {
            play.update(TIMESTEP);
            let states = play.script_states(|p| PathBuf::from(p));
            let me = states.iter().find(|s| s.id == hero).unwrap();
            launches += usize::from(me.launch.is_some());
            if launches == 1 && me.launch.is_some() {
                assert_eq!(me.launch, Some([0.0, 14.0, 0.0]));
            }
            let zone = states.iter().find(|s| s.id == pad).unwrap().zone.clone();
            assert_eq!(
                zone.map(|z| z.kind),
                Some(automata_physics::ZoneKind::Impulse)
            );
            top = top.max(play.player_position().unwrap().y);
        }
        // A plain jump (7 m/s) rises about 1.2 m; the pad's 14 m/s about 4.9.
        assert!(top > 4.5, "{top}");
        assert_eq!(launches, 1, "a pad launches once on the way in");
    }

    /// The script conformance suite (`tests/script_conformance/`): every
    /// scenario runs through Oberon's Play loop and JSON bridge and must
    /// end as its `expect.json` says. The engine's runner is held to the
    /// same files by `crates/automata-python/tests/test_script_conformance.py`
    /// (skipped without python3).
    /// Kart Track in Play: the default controls drive the red kart (W
    /// forward, D steers right), its model's wheel nodes turn, and the
    /// script-driven rival waits without its script.
    #[test]
    fn the_kart_track_drives_with_the_default_controls() {
        let game = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/oberon/kart_track");
        let doc = Document::load(&game.join("level.ron")).unwrap();
        let mut play = PlaySession::start(&doc);
        let find = |play: &PlaySession, name: &str| {
            play.scene
                .world()
                .query::<(Entity, &automata_scene::Name)>()
                .iter()
                .find(|(_, n)| n.0 == name)
                .map(|(e, _)| e)
                .unwrap()
        };
        let (kart, rival) = (find(&play, "Kart"), find(&play, "Rival"));
        let at = |play: &PlaySession, e: Entity| {
            play.scene.world().get::<&Transform>(e).unwrap().position
        };
        let start = at(&play, kart);
        for _ in 0..60 {
            play.update(TIMESTEP);
        }
        let settled = at(&play, kart);
        assert!(
            (settled - start).length() < 0.5,
            "waits on the grid: {start} -> {settled}"
        );
        play.input.forward = 1.0;
        for _ in 0..60 {
            play.update(TIMESTEP);
        }
        let ran = at(&play, kart);
        assert!(
            ran.x > settled.x + 4.0,
            "drove forward (+X): {settled} -> {ran}"
        );
        play.input.right = 1.0;
        for _ in 0..60 {
            play.update(TIMESTEP);
        }
        let turned = at(&play, kart);
        assert!(
            turned.z > ran.z + 1.0,
            "turned right (+Z): {ran} -> {turned}"
        );
        let world = play.scene.world();
        let state = world.get::<&automata_physics::VehicleState>(kart).unwrap();
        assert!(state.grounded && state.speed > 3.0, "{state:?}");
        assert!(
            state.wheels[0].steer > 0.3 && state.wheels[2].spin > 10.0,
            "{state:?}"
        );
        // Movable Nodes kept the model's wheels as nodes to turn (the
        // renderer, absent here, draws them posed).
        let rig = world
            .get::<&automata_scene::MeshVisual>(kart)
            .ok()
            .and_then(|v| v.model.as_ref().and_then(|m| m.rig.clone()));
        assert!(rig.is_some_and(|r| r.node("wheel_rl").is_some()));
        let still = (at(&play, rival) - Vec3::new(-3.0, 0.6, 12.5)).length();
        assert!(still < 0.5, "the rival's controls are off: {still}");
    }

    #[test]
    fn script_conformance_scenarios_match_expectations() {
        let python = crate::bridge::default_python();
        if std::process::Command::new(python)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let root =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/script_conformance");
        let mut dirs: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.join("expect.json").is_file())
            .collect();
        dirs.sort();
        assert!(dirs.len() >= 10, "{dirs:?}");
        let problems: Vec<String> = dirs
            .iter()
            .flat_map(|d| run_conformance(python, d))
            .collect();
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// Show Colliders and shape queries in Play (H1e): the session's
    /// colliders answer scripts' questions with document ids (malformed
    /// ones get `null`), a reply's `physics_debug` turns the outlines on,
    /// and the edited document has outlines too, coloured by body type.
    #[test]
    fn play_answers_shape_queries_and_shows_colliders() {
        use crate::json::Json;
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/script_conformance/shape_queries");
        let doc = Document::load(&dir.join("scene.ron")).unwrap();
        let id = |name: &str| doc.entities.iter().find(|e| e.name() == name).unwrap().id;
        let mut play = PlaySession::start(&doc);
        play.update(TIMESTEP);
        let queries = play.frame_input().queries.unwrap();
        let ask = |text: &str| queries.answer(&Json::parse(text).unwrap());
        let hit = ask(
            r#"{"op":"query","q":"cast","shape":"sphere","size":[0.25],"rot":[0,0,0],
                "at":[0,1,0],"dir":[0,0,-1],"max":50,"ignore":null,"layers":null}"#,
        );
        let hit = hit.as_arr().unwrap();
        assert_eq!(hit[0].as_i64(), Some(i64::try_from(id("Wall")).unwrap()));
        assert!((hit[3].as_f64().unwrap() - 4.25).abs() < 1e-3);
        let ids = |j: Json| -> Vec<u64> {
            j.as_arr()
                .unwrap()
                .iter()
                .map(|v| u64::try_from(v.as_i64().unwrap()).unwrap())
                .collect()
        };
        let coin = id("Coin");
        assert_eq!(
            ids(ask(r#"{"q":"point","at":[3,1,0],"layers":["Pickups"]}"#)),
            vec![coin]
        );
        assert_eq!(
            ids(ask(&format!(
                r#"{{"q":"overlap","shape":"sphere","size":[0.5],"at":[3,1,0],"ignore":{coin}}}"#
            ))),
            Vec::<u64>::new()
        );
        assert_eq!(
            ids(ask(
                r#"{"q":"overlap","shape":"circle","size":[0.1],"at":[24,0,0]}"#
            )),
            vec![id("Ball2D")]
        );
        for bad in [
            r#"{"q":"cast","shape":"cone","size":[1],"at":[0,0,0],"dir":[1,0,0],"max":5}"#,
            r#"{"q":"overlap","shape":"box","size":[1,1],"at":[0,0,0]}"#,
            r#"{"q":"point"}"#,
            r#"{"q":"teleport"}"#,
        ] {
            assert_eq!(ask(bad), Json::Null, "{bad}");
        }

        assert!(!play.script_debug);
        play.apply_frame(&FrameReply {
            physics_debug: Some(true),
            ..FrameReply::default()
        });
        assert!(play.script_debug);
        let live = play.collider_lines();
        assert!(!live.world3d.lines.is_empty() && !live.world2d.lines.is_empty());
        assert!(live
            .world2d
            .lines
            .iter()
            .all(|l| l.a.z == 0.0 && l.b.z == 0.0));
        let edit = PlaySession::edit_collider_lines(&doc);
        assert_eq!(edit.world3d.lines.len(), live.world3d.lines.len());
        assert_eq!(edit.world2d.lines.len(), live.world2d.lines.len());
        // The reply field parses from the runner's JSON.
        let Some(crate::bridge::BridgeMsg::Frame(reply)) =
            crate::bridge::parse_msg(r#"{"op":"frame","writes":[],"physics_debug":false}"#)
        else {
            panic!("a frame reply");
        };
        assert_eq!(reply.physics_debug, Some(false));
    }

    /// Physics snapshots in Play (H3a): a reply's `snap` saves both worlds
    /// under the runner's tokens (the next frame says at which step), a
    /// later restore rewinds the step counter, the bodies and the shown
    /// document, and each frame carries the step and fingerprint.
    #[test]
    fn play_takes_and_restores_physics_snapshots() {
        use crate::bridge::{BridgeMsg, SnapshotOps};
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/script_conformance/snapshots");
        let doc = Document::load(&dir.join("scene.ron")).unwrap();
        let ball = doc
            .entities
            .iter()
            .position(|e| e.name() == "Ball")
            .unwrap();
        let height =
            |play: &PlaySession| play.doc.entities[ball].data.transform.unwrap().position[1];
        let mut play = PlaySession::start(&doc);
        for _ in 0..3 {
            play.step_once();
        }
        play.write_back();
        let (step, hash) = play.frame_input().physics.unwrap();
        let reply = |ops: SnapshotOps| FrameReply {
            snapshots: Box::new(ops),
            ..FrameReply::default()
        };
        play.apply_frame(&reply(SnapshotOps {
            take: vec![7],
            ..SnapshotOps::default()
        }));
        assert_eq!(play.frame_input().snapshots_taken, vec![(7, step)]);
        let saved_height = height(&play);
        for _ in 0..30 {
            play.step_once();
        }
        play.write_back();
        assert!(height(&play) < saved_height - 1.0);
        play.apply_frame(&reply(SnapshotOps {
            restore: Some(7),
            ..SnapshotOps::default()
        }));
        assert_eq!(play.frame_input().snapshots_taken, Vec::new());
        assert_eq!(play.frame_input().physics, Some((step, hash)));
        assert!((height(&play) - saved_height).abs() < 1e-6);
        // Dropped tokens restore nothing.
        play.apply_frame(&reply(SnapshotOps {
            forget: vec![7],
            ..SnapshotOps::default()
        }));
        play.step_once();
        let after = play.frame_input().physics.unwrap();
        play.apply_frame(&reply(SnapshotOps {
            restore: Some(7),
            ..SnapshotOps::default()
        }));
        assert_eq!(play.frame_input().physics, Some(after));
        // The reply's `snap` record parses from the runner's JSON.
        let Some(BridgeMsg::Frame(reply)) = crate::bridge::parse_msg(
            r#"{"op":"frame","writes":[],"snap":{"take":[3,4],"restore":2,"forget":[1]}}"#,
        ) else {
            panic!("a frame reply");
        };
        assert_eq!(
            *reply.snapshots,
            SnapshotOps {
                take: vec![3, 4],
                restore: Some(2),
                forget: vec![1],
            }
        );
    }

    /// Net Courtyard replicates from Play (F1c): Play hosts through the
    /// bridge on the in-process network and the engine's own replicator
    /// joins it as player 2, from the same scene file. The joiner gets the
    /// host's avatar, its own (the Game script spawns it with `owner=`), the
    /// circling Beacon with its synced `laps` and the falling Ball; it walks
    /// its avatar and Play sees it arrive (skipped without python3).
    #[test]
    #[allow(clippy::too_many_lines)]
    fn net_courtyard_replicates_from_play() {
        use crate::bridge::{BridgeMsg, ScriptBridge};
        use automata_core::net::{Replicator, WorldHost};
        use automata_core::{AttributeValue, NetIdentity, SceneFile};
        use automata_net::{Identity, Session};
        let python = crate::bridge::default_python();
        if std::process::Command::new(python)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let game = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/oberon/net_courtyard");
        let mut doc = Document::load(&game.join("level.ron")).unwrap();
        let entry = doc
            .entities
            .iter_mut()
            .find(|e| e.data.name.as_deref() == Some("Game"))
            .unwrap();
        let attrs = &mut entry.data.attributes;
        attrs.insert("auto_host".into(), AttributeValue::Bool(true));
        attrs.insert("memory".into(), AttributeValue::Bool(true));
        attrs.insert("port".into(), AttributeValue::Int(39_701));
        attrs.insert("player_name".into(), AttributeValue::Text("Oberon".into()));
        let mut play = PlaySession::start(&doc);
        let runtime = std::env::temp_dir().join(format!("oberon_courtyard_{}", std::process::id()));
        let mut bridge = ScriptBridge::start(python, &runtime, &game).unwrap();
        // The other player: a bare world from the same file.
        let text = std::fs::read_to_string(game.join("level.ron")).unwrap();
        let mut world = automata_scene::SceneWorld::new();
        SceneFile::from_ron(&text)
            .unwrap()
            .apply_to_world(&mut world);
        let mut session = Session::new();
        let mut rep = Replicator::new();
        let find = |world: &automata_scene::SceneWorld, name: &str| {
            world
                .query::<(Entity, &Name)>()
                .iter()
                .find(|(_, n)| n.0 == name)
                .map(|(e, _)| e)
        };
        let (mut joined, mut now) = (false, 0.0_f64);
        let mut errors = Vec::new();
        let mut logs = Vec::new();
        let mut connected_at = None;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
        while play.elapsed < 4.0 && std::time::Instant::now() < deadline {
            for msg in bridge.poll() {
                match msg {
                    BridgeMsg::Frame(w) => play.apply_frame(&w),
                    BridgeMsg::Error { msg, traceback, .. } => {
                        errors.push(format!("{msg}\n{traceback}"));
                    }
                    BridgeMsg::Log { level, msg } => logs.push(format!("{level}: {msg}")),
                    _ => {}
                }
            }
            if !joined && play.net.session().mode() == automata_net::Mode::Hosting {
                joined = true;
                session.join_address(
                    "memory:39701",
                    Identity {
                        game: "Net Courtyard".into(),
                        version: "0.1.0".into(),
                        name: "Engine".into(),
                    },
                );
            }
            if bridge.busy() {
                std::thread::sleep(std::time::Duration::from_millis(1));
                continue;
            }
            let states = play.script_states(|rel| doc.resolve(rel));
            let mut input = play.frame_input();
            input.net = play.net.news(play.elapsed);
            if bridge.send_frame_with(TIMESTEP, play.elapsed, &[], &states, &input) {
                play.update(TIMESTEP);
                // The joiner keeps time with Play.
                if joined {
                    session.update(std::time::Duration::from_secs_f32(TIMESTEP));
                    for e in session.drain_events() {
                        if matches!(e, automata_net::NetEvent::Connected { .. }) {
                            connected_at = Some(play.elapsed);
                        }
                    }
                    // Walk our avatar to (-3, -1) at 4 m/s once it's ours.
                    if let Some(me) = find(&world, "Avatar 2") {
                        let mine = world.get::<&NetIdentity>(me).is_ok_and(|n| n.mine);
                        if mine {
                            let mut t = world.get::<&mut Transform>(me).unwrap();
                            let to = Vec3::new(-3.0, t.position.y, -1.0) - t.position;
                            t.position += to.clamp_length_max(4.0 * TIMESTEP);
                        }
                    }
                    now += f64::from(TIMESTEP);
                    let mut host = WorldHost {
                        world: &mut world,
                        root: game.clone(),
                        physics: None,
                    };
                    let problems = rep.update(&mut host, &mut session, now);
                    assert!(problems.is_empty(), "{problems:?}");
                }
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        drop(bridge.stop());
        let host_view = play.script_states(|rel| doc.resolve(rel));
        let warnings = std::mem::take(&mut play.net.warnings);
        play.net.stop();
        let _ = std::fs::remove_dir_all(&runtime);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(play.net.replicating() || play.net.session().mode() != automata_net::Mode::Hosting);
        // The joiner has both avatars: the host's (made before it came) and
        // its own, which only it simulates.
        let net = |e: Entity| (*world.get::<&NetIdentity>(e).unwrap()).clone();
        let ann = find(&world, "Avatar 1").expect("the host's avatar arrived");
        let Some(me) = find(&world, "Avatar 2") else {
            let names: Vec<String> = world.query::<&Name>().iter().map(|n| n.0.clone()).collect();
            let host: Vec<&str> = host_view.iter().map(|s| s.name.as_str()).collect();
            panic!(
                "our avatar didn't arrive: we have {names:?} ({:?}, me {}, connected at \
                 {connected_at:?}), Play has {host:?}; logs {logs:?}",
                session.mode(),
                session.me()
            );
        };
        assert!(!net(ann).mine && net(ann).owner == 1);
        assert!(net(me).mine && net(me).owner == 2);
        assert!(world.get::<&automata_physics::Remote>(ann).is_ok());
        // Play sees our avatar where we walked it, as someone else's.
        let ours = host_view
            .iter()
            .find(|s| s.name == "Avatar 2")
            .expect("Play has our avatar");
        let n = ours.net.as_ref().expect("it's networked in Play");
        assert!(!n.mine && n.owner == 2, "{n:?}");
        let p = Vec3::from(ours.position);
        assert!(p.distance(Vec3::new(-3.0, 0.5, -1.0)) < 0.2, "{p}");
        // The server's Beacon circles here too, laps and all.
        let beacon = find(&world, "Beacon").unwrap();
        assert!(!net(beacon).mine);
        let b = world.get::<&Transform>(beacon).unwrap().position;
        assert!((Vec3::new(b.x, 0.0, b.z).length() - 4.0).abs() < 0.2, "{b}");
        assert!(
            (b - Vec3::new(4.0, 1.5, 0.0)).length() > 0.1,
            "it moved: {b}"
        );
        let laps = world
            .get::<&Attributes>(beacon)
            .unwrap()
            .0
            .get("laps")
            .cloned();
        assert_eq!(laps, Some(AttributeValue::Int(1)));
        // The Ball fell on the server; its copy here did too.
        let ball = find(&world, "Ball").unwrap();
        assert!(world.get::<&Transform>(ball).unwrap().position.y < 1.0);
    }

    /// Net Lobby plays in Oberon: the Lobby's script hosts a game through
    /// the bridge (`ctx.net.host`, on the in-process network), a session
    /// standing in for another player joins it, and messages go both ways:
    /// the Lobby waves once someone's there, and counts the guest's cheer
    /// (skipped without python3).
    #[test]
    fn net_lobby_hosts_a_game_from_play() {
        use crate::bridge::{BridgeMsg, ScriptBridge};
        use automata_core::AttributeValue;
        use automata_net::{Identity, NetEvent, Session, Target};
        let python = crate::bridge::default_python();
        if std::process::Command::new(python)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let game = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/oberon/net_lobby");
        let mut doc = Document::load(&game.join("level.ron")).unwrap();
        let lobby = doc
            .entities
            .iter_mut()
            .find(|e| e.data.name.as_deref() == Some("Lobby"))
            .unwrap();
        let attrs = &mut lobby.data.attributes;
        attrs.insert("auto_host".into(), AttributeValue::Bool(true));
        attrs.insert("auto_wave".into(), AttributeValue::Bool(true));
        attrs.insert("memory".into(), AttributeValue::Bool(true));
        attrs.insert("port".into(), AttributeValue::Int(39_601));
        attrs.insert("player_name".into(), AttributeValue::Text("Oberon".into()));
        let mut play = PlaySession::start(&doc);
        let runtime = std::env::temp_dir().join(format!("oberon_lobby_{}", std::process::id()));
        let mut bridge = ScriptBridge::start(python, &runtime, &game).unwrap();
        let mut guest = Session::new();
        let mut joined = false;
        let mut events = Vec::new();
        let mut errors = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while play.elapsed < 2.0 && std::time::Instant::now() < deadline {
            for msg in bridge.poll() {
                match msg {
                    BridgeMsg::Frame(w) => play.apply_frame(&w),
                    BridgeMsg::Error { msg, traceback, .. } => {
                        errors.push(format!("{msg}\n{traceback}"));
                    }
                    _ => {}
                }
            }
            if !joined && play.net.session().mode() == automata_net::Mode::Hosting {
                joined = true;
                guest.join_address(
                    "memory:39601",
                    Identity {
                        game: "Net Lobby".into(),
                        version: "0.1.0".into(),
                        name: "Guest".into(),
                    },
                );
            }
            guest.update(std::time::Duration::from_secs_f32(TIMESTEP));
            for e in guest.drain_events() {
                if matches!(&e, NetEvent::PlayerJoined { id: 1, .. }) {
                    guest
                        .send("emote", br#"{"kind":"cheer"}"#, Target::All, true)
                        .unwrap();
                }
                events.push(e);
            }
            guest.flush();
            if bridge.busy() {
                std::thread::sleep(std::time::Duration::from_millis(1));
                continue;
            }
            let states = play.script_states(|rel| doc.resolve(rel));
            let mut input = play.frame_input();
            input.net = play.net.news(play.elapsed);
            if bridge.send_frame_with(TIMESTEP, play.elapsed, &[], &states, &input) {
                play.update(TIMESTEP);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        drop(bridge.stop());
        play.net.stop();
        let _ = std::fs::remove_dir_all(&runtime);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(
            events.contains(&NetEvent::PlayerJoined {
                id: 1,
                name: "Oberon".into()
            }),
            "{events:?}"
        );
        assert!(
            events.contains(&NetEvent::Message {
                from: 1,
                name: "emote".into(),
                data: br#"{"kind":"wave"}"#.to_vec()
            }),
            "the Lobby waved: {events:?}"
        );
        let states = play.script_states(|rel| doc.resolve(rel));
        let lobby = states.iter().find(|s| s.name == "Lobby").unwrap();
        assert_eq!(
            lobby.attributes.get("players"),
            Some(&AttributeValue::Int(2))
        );
        assert_eq!(
            lobby.attributes.get("emotes"),
            Some(&AttributeValue::Int(2)),
            "its own wave and the guest's cheer"
        );
        let seat2 = states.iter().find(|s| s.name == "Seat 2").unwrap();
        assert!(
            seat2.position[1] > -1.0,
            "a seat rose for the guest: {:?}",
            seat2.position
        );
    }

    /// Crate Drop plays in Oberon: the Dropper's script spawns crates from
    /// prefabs through the bridge, each spawned crate runs its own script
    /// and falls onto the floor, and the score counts the landed ones
    /// (skipped without python3).
    #[test]
    fn crate_drop_spawns_crates_from_a_script() {
        use crate::bridge::{BridgeMsg, ScriptBridge};
        let python = crate::bridge::default_python();
        if std::process::Command::new(python)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let game = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/oberon/crate_drop");
        let doc = Document::load(&game.join("level.ron")).unwrap();
        let mut play = PlaySession::start(&doc);
        let entities = play.doc.entities.len();
        let runtime = std::env::temp_dir().join(format!("oberon_crates_{}", std::process::id()));
        let mut bridge = ScriptBridge::start(python, &runtime, &game).unwrap();
        let (mut errors, mut warnings) = (Vec::new(), Vec::new());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while play.elapsed < 4.0 && std::time::Instant::now() < deadline {
            for msg in bridge.poll() {
                match msg {
                    BridgeMsg::Frame(w) => play.apply_frame(&w),
                    BridgeMsg::Error { msg, .. } => errors.push(msg),
                    BridgeMsg::Log { level, msg } if level == "warn" => warnings.push(msg),
                    _ => {}
                }
            }
            let states = play.script_states(|rel| doc.resolve(rel));
            let input = play.frame_input();
            if bridge.send_frame_with(TIMESTEP, play.elapsed, &[], &states, &input) {
                play.update(TIMESTEP);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&runtime);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(warnings.is_empty(), "{warnings:?}");
        let states = play.script_states(|rel| doc.resolve(rel));
        let dropper = states.iter().find(|s| s.name == "Dropper").unwrap();
        let automata_core::AttributeValue::Int(dropped) = dropper.attributes["dropped"] else {
            panic!("{:?}", dropper.attributes);
        };
        assert_eq!(
            play.doc.entities.len(),
            entities + usize::try_from(dropped).unwrap()
        );
        assert!(dropped >= 9, "dropped {dropped}");
        let first = states.iter().find(|s| s.name == "Crate 1").unwrap();
        assert!(
            (0.4..0.6).contains(&first.position[1]),
            "Crate 1 rests on the floor: {:?}",
            first.position
        );
        assert_eq!(
            first.attributes.get("landed"),
            Some(&automata_core::AttributeValue::Bool(true))
        );
        let gold = states.iter().find(|s| s.name == "Gold Crate 5").unwrap();
        assert_eq!(
            gold.attributes["value"],
            automata_core::AttributeValue::Int(5)
        );
        let automata_core::AttributeValue::Int(score) = dropper.attributes["score"] else {
            panic!("{:?}", dropper.attributes);
        };
        assert!(score >= 9, "score {score}");
    }

    /// The finished tutorial project plays in Oberon: every script loads and
    /// runs without errors, the intro flies the camera rail, and then the
    /// Ponytail Park through the real script bridge: footsteps (animation
    /// events from the import settings) reach the player script's
    /// `*:animation:footstep` subscriber, which kicks up dust, and pressing
    /// 3 leaps her 2.4 m forward by root motion (skipped without python3).
    #[test]
    fn ponytail_park_hears_footsteps_and_leaps_by_root_motion() {
        use crate::bridge::{BridgeMsg, ScriptBridge};
        let python = crate::bridge::default_python();
        if std::process::Command::new(python)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let game = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/oberon/ponytail_park");
        let doc = Document::load(&game.join("level.ron")).unwrap();
        let mut play = PlaySession::start(&doc);
        play.update(TIMESTEP); // as the editor does before the first frame
        let runtime = std::env::temp_dir().join(format!("oberon_ponytail_{}", std::process::id()));
        let mut bridge = ScriptBridge::start(python, &runtime, &game).unwrap();
        let runner = |play: &PlaySession| {
            let states = play.script_states(|rel| doc.resolve(rel));
            states.into_iter().find(|s| s.name == "Runner").unwrap()
        };
        let start = Vec3::from(runner(&play).position);
        let (mut errors, mut most_dust, mut pressed) = (Vec::new(), 0, None);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        // The jogger sets off after 1 s; leap at 2.5 s and land by 3.8 s.
        while play.elapsed < 4.0 && std::time::Instant::now() < deadline {
            for msg in bridge.poll() {
                match msg {
                    BridgeMsg::Frame(w) => play.apply_frame(&w),
                    BridgeMsg::Error { msg, .. } => errors.push(msg),
                    _ => {}
                }
            }
            let states = play.script_states(|rel| doc.resolve(rel));
            let keys: &[&str] = if play.elapsed >= 2.5 && pressed.is_none() {
                &["3"]
            } else {
                &[]
            };
            if bridge.send_frame(TIMESTEP, play.elapsed, keys, &states) {
                if !keys.is_empty() {
                    pressed = Some(play.elapsed);
                }
                play.update(TIMESTEP);
                most_dust = most_dust.max(play.particle_count());
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&runtime);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(play.elapsed >= 4.0, "the runner kept up: {}", play.elapsed);
        assert!(most_dust > 0, "footsteps kick up dust");
        let end = runner(&play);
        let travelled = start - Vec3::from(end.position);
        // She faces -Z: the leap carries her 2.4 m that way, and no further.
        assert!(
            (travelled.z - 2.4).abs() < 0.1 && travelled.x.abs() < 0.01,
            "leapt {travelled} (pressed at {pressed:?})"
        );
        assert_eq!(end.anim.unwrap().clip.as_deref(), Some("Idle"));
        let landed = runner(&play).anim.unwrap().events;
        assert!(landed
            .iter()
            .any(|e| e.name == "land" && e.clip == "emotes:Leap"));
    }

    /// camera settles in behind the player (skipped without python3).
    #[test]
    fn the_coin_run_tutorial_project_plays() {
        use crate::bridge::{BridgeMsg, ScriptBridge};
        let python = crate::bridge::default_python();
        if std::process::Command::new(python)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let level = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/oberon/coin_run/level.ron");
        let doc = Document::load(&level).unwrap();
        let mut play = PlaySession::start(&doc);
        let runtime = std::env::temp_dir().join(format!("oberon_coin_run_{}", std::process::id()));
        let mut bridge = ScriptBridge::start(python, &runtime, &doc.base_dir()).unwrap();
        let mut errors = Vec::new();
        let mut intro_distance = 0.0_f32;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        // 7 s of play: the 5 s flyover, the 1 s blend, and a second of follow.
        while play.elapsed < 7.0 && std::time::Instant::now() < deadline {
            for msg in bridge.poll() {
                match msg {
                    BridgeMsg::Frame(w) => play.apply_frame(&w),
                    BridgeMsg::Error { msg, .. } => errors.push(msg),
                    _ => {}
                }
            }
            let states = play.script_states(|rel| doc.resolve(rel));
            if bridge.send_frame(TIMESTEP, play.elapsed, &[], &states) {
                play.update(TIMESTEP);
                if (play.elapsed - 2.5).abs() < TIMESTEP {
                    let (cam, player) = (
                        play.scene_camera().unwrap(),
                        play.player_position().unwrap(),
                    );
                    intro_distance = cam.position.distance(player);
                }
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&runtime);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(play.elapsed >= 7.0, "the runner kept up: {}", play.elapsed);
        assert!(
            intro_distance > 10.0,
            "mid-intro the camera is out on the rail: {intro_distance}"
        );
        let (cam, player) = (
            play.scene_camera().unwrap(),
            play.player_position().unwrap(),
        );
        let distance = cam.position.distance(player);
        assert!(
            (6.0..12.0).contains(&distance),
            "then it follows the player: {distance}"
        );
        assert!(
            cam.target.distance(player) < 2.0,
            "looking at them: {:?} vs {player:?}",
            cam.target
        );
    }

    /// Curtain Call through the real runner: the opening cutscene plays on
    /// start, shows the Actor, hides the house lights, holds the input,
    /// and the Stage Manager's script hears its applause and brings the
    /// lights back up (skipped without python3).
    #[test]
    fn the_curtain_call_cutscene_plays_with_its_script() {
        use crate::bridge::{BridgeMsg, ScriptBridge};
        let python = crate::bridge::default_python();
        if std::process::Command::new(python)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let level = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/oberon/curtain_call/level.ron");
        let doc = Document::load(&level).unwrap();
        let mut play = PlaySession::start(&doc);
        let runtime =
            std::env::temp_dir().join(format!("oberon_curtain_call_{}", std::process::id()));
        let mut bridge = ScriptBridge::start(python, &runtime, &doc.base_dir()).unwrap();
        let id = |name: &str| doc.entities.iter().find(|e| e.name() == name).unwrap().id;
        let (actor, house) = (id("Actor"), id("House Light L"));
        let hidden = |play: &PlaySession, who: u64| {
            play.script_states(|rel| doc.resolve(rel))
                .into_iter()
                .find(|s| s.id == who)
                .unwrap()
                .hidden
        };
        let mut errors = Vec::new();
        let mut seen_dark = false;
        let mut close_up = None;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        // 9 s: the whole 8 s opening and a second after.
        while play.elapsed < 9.0 && std::time::Instant::now() < deadline {
            for msg in bridge.poll() {
                match msg {
                    BridgeMsg::Frame(w) => play.apply_frame(&w),
                    BridgeMsg::Error { msg, traceback, .. } => {
                        errors.push(format!("{msg}\n{traceback}"));
                    }
                    _ => {}
                }
            }
            if bridge.busy() {
                std::thread::sleep(std::time::Duration::from_millis(1));
                continue;
            }
            let mut input = play.frame_input();
            input.screen = [1280, 720];
            let states = play.script_states(|rel| doc.resolve(rel));
            if bridge.send_frame_with(TIMESTEP, play.elapsed, &[], &states, &input) {
                play.update(TIMESTEP);
                if (1.5..5.0).contains(&play.elapsed) {
                    seen_dark |= hidden(&play, house);
                }
                if (play.elapsed - 5.2).abs() < TIMESTEP {
                    close_up = play.scene_camera();
                }
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&runtime);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(play.elapsed >= 9.0, "the runner kept up: {}", play.elapsed);
        assert!(seen_dark, "the cutscene put the house lights out");
        let cam = close_up.unwrap();
        assert!(
            (cam.position - Vec3::new(0.25, 2.0, 2.3)).length() < 0.05,
            "the close-up looks through its marker: {cam:?}"
        );
        assert!(!play.cutscene_playing());
        assert!(!hidden(&play, actor), "the Actor came on stage");
        assert!(!hidden(&play, house), "the script brought the lights up");
        let manager = doc
            .entities
            .iter()
            .position(|e| e.name() == "Stage Manager")
            .unwrap();
        let applause = play.doc.entities[manager]
            .data
            .attributes
            .get("applause")
            .cloned();
        assert_eq!(
            applause,
            Some(automata_core::AttributeValue::Int(1)),
            "{applause:?}"
        );
    }

    /// `ctx.ui` through the real runner: the cursor Oberon sends lands on
    /// a button, the click reaches the script and not the game, and the
    /// button is drawn into the HUD (skipped without python3).
    #[test]
    fn script_ui_buttons_click_through_the_bridge() {
        use crate::bridge::{BridgeMsg, ScriptBridge};
        use automata_core::AttributeValue as A;
        let python = crate::bridge::default_python();
        if std::process::Command::new(python)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let dir = std::env::temp_dir().join(format!("oberon_play_ui_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("menu.py"),
            "def update(entity, ctx):\n\
             \x20   a = entity.attributes\n\
             \x20   if ctx.ui.button('Play', 100, 100, 200, 50):\n\
             \x20       a['clicks'] = a.get('clicks', 0) + 1\n\
             \x20   if ctx.input.mouse_just_pressed('left'):\n\
             \x20       a['fired'] = a.get('fired', 0) + 1\n\
             \x20   a['pos'] = str(ctx.input.mouse_position)\n",
        )
        .unwrap();
        let mut doc = Document::new();
        doc.path = Some(dir.join("level.ron"));
        let i = doc.add_entity_named("Menu");
        let menu = doc.entities[i].id;
        doc.modify(menu, false, |d| {
            d.script = Some(automata_core::Script {
                path: "menu.py".into(),
            });
        });
        let mut play = PlaySession::start(&doc);
        let mut bridge = ScriptBridge::start(python, &dir.join(".oberon"), &dir).unwrap();
        let mut errors = Vec::new();
        let mut sent = 0;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while bridge.answered < 8 && std::time::Instant::now() < deadline {
            for msg in bridge.poll() {
                match msg {
                    BridgeMsg::Frame(w) => play.apply_frame(&w),
                    BridgeMsg::Error { msg, traceback, .. } => {
                        errors.push(format!("{msg}\n{traceback}"));
                    }
                    _ => {}
                }
            }
            let mut input = play.frame_input();
            input.screen = [800, 600];
            input.mouse_pos = Some([150.0, 120.0]);
            // Held on frames 3 and 4: one press, one release.
            if (3..5).contains(&sent) {
                input.mouse_buttons = vec!["left"];
            }
            let states = play.script_states(|rel| doc.resolve(rel));
            if bridge.send_frame_with(TIMESTEP, play.elapsed, &[], &states, &input) {
                sent += 1;
                play.update(TIMESTEP);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&dir);
        assert!(errors.is_empty(), "{errors:?}");
        let e = play.doc.entities.iter().find(|e| e.id == menu).unwrap();
        let attr = |k: &str| e.data.attributes.get(k).cloned();
        assert_eq!(attr("clicks"), Some(A::Int(1)));
        assert_eq!(attr("fired"), None, "the game never saw the click");
        assert_eq!(attr("pos"), Some(A::Text("(150.0, 120.0)".into())));
        assert!(
            play.hud.len() >= 2,
            "the button's box and text: {:?}",
            play.hud
        );
    }

    /// FPS building blocks through the real runner: raycasts against the
    /// session's colliders, mouse input, cursor lock, the HUD, Audio Source
    /// playback and one-shots, and despawning (skipped without python3).
    #[test]
    fn scripts_raycast_play_sounds_draw_a_hud_and_despawn() {
        use crate::bridge::{BridgeMsg, ScriptBridge};
        use crate::doc::ComponentKind;
        use automata_core::AttributeValue as A;
        let python = crate::bridge::default_python();
        if std::process::Command::new(python)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let dir = std::env::temp_dir().join(format!("oberon_play_fps_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sounds")).unwrap();
        crate::sounds::tests::write_test_wav(&dir.join("sounds/beep.wav"), 22_050, 2.0);
        std::fs::write(
            dir.join("shooter.py"),
            "def start(entity, ctx):\n\
             \x20   ctx.input.lock_mouse()\n\
             \n\
             def update(entity, ctx):\n\
             \x20   hit = ctx.physics.raycast((20, 1, 0), (0, 0, -1), 50, ignore=entity)\n\
             \x20   entity.attributes['hit'] = hit.entity.name if hit and hit.entity else 'none'\n\
             \x20   entity.attributes['dist'] = hit.distance if hit else -1.0\n\
             \x20   entity.attributes['dx'] = ctx.input.mouse_delta[0]\n\
             \x20   entity.attributes['click'] = ctx.input.mouse_pressed('left')\n\
             \x20   entity.attributes['locked'] = ctx.input.mouse_locked\n\
             \x20   ctx.hud.rect(ctx.hud.center[0], ctx.hud.center[1], 4, 4)\n\
             \x20   n = entity.attributes.get('n', 0) + 1\n\
             \x20   entity.attributes['n'] = n\n\
             \x20   if n == 3:\n\
             \x20       entity.audio.play()\n\
             \x20       ctx.audio.play('sounds/beep.wav', volume=0.5, position=entity)\n\
             \x20   if n == 6 and hit and hit.entity:\n\
             \x20       hit.entity.despawn()\n",
        )
        .unwrap();

        let mut doc = Document::starter();
        doc.path = Some(dir.join("level.ron"));
        let target = doc.create(CreateKind::Cube);
        doc.rename_entity(target, "Target");
        doc.modify(target, false, |d| {
            if let Some(t) = &mut d.transform {
                t.position = [20.0, 1.0, -5.0];
            }
        });
        doc.add_component(target, ComponentKind::Collider);
        let i = doc.add_entity_named("Shooter");
        let shooter = doc.entities[i].id;
        doc.modify(shooter, false, |d| {
            d.script = Some(automata_core::Script {
                path: "shooter.py".into(),
            });
            d.audio_source = Some(AudioSource::new("sounds/beep.wav"));
        });

        let mut play = PlaySession::start(&doc);
        play.update(TIMESTEP); // colliders exist after the first step
        let mut bridge = ScriptBridge::start(python, &dir.join(".oberon"), &dir).unwrap();
        let mut engine = AudioEngine::new();
        let mut errors = Vec::new();
        let mut most_voices = 0;
        let mut lock = None;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while bridge.answered < 12 && std::time::Instant::now() < deadline {
            for msg in bridge.poll() {
                match msg {
                    BridgeMsg::Frame(w) => {
                        play.apply_frame(&w);
                        lock = lock.or(play.lock_request.take());
                    }
                    BridgeMsg::Error { msg, traceback, .. } => {
                        errors.push(format!("{msg}\n{traceback}"));
                    }
                    _ => {}
                }
            }
            let problems = play.update_audio(&mut engine, &dir);
            assert!(problems.is_empty(), "{problems:?}");
            most_voices = most_voices.max(play.voice_count());
            let mut input = play.frame_input();
            input.mouse_delta = [3.0, 0.0];
            input.mouse_buttons = vec!["left"];
            input.mouse_locked = lock == Some(true);
            input.screen = [800, 600];
            let states = play.script_states(|rel| doc.resolve(rel));
            if bridge.send_frame_with(TIMESTEP, play.elapsed, &[], &states, &input) {
                play.update(TIMESTEP);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&dir);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(lock, Some(true), "start() captured the mouse");
        assert_eq!(most_voices, 2, "the source and the one-shot played");
        assert_eq!(play.hud.len(), 1);
        assert!((play.hud[0].x - 400.0).abs() < 1e-3, "{:?}", play.hud[0]);
        let shooter = play
            .doc
            .entities
            .iter()
            .find(|e| e.name() == "Shooter")
            .unwrap();
        let attr = |k: &str| shooter.data.attributes.get(k).cloned();
        assert_eq!(attr("dx"), Some(A::Float(3.0)));
        assert_eq!(attr("click"), Some(A::Bool(true)));
        assert_eq!(attr("locked"), Some(A::Bool(true)));
        // The target was hit at its near face (z = -4.5) until despawned.
        assert!(
            !play.doc.entities.iter().any(|e| e.name() == "Target"),
            "the hit entity was despawned: {:?} {:?}",
            shooter.data.attributes,
            play.frame_input().colliders
        );
        assert_eq!(
            attr("hit"),
            Some(A::Text("none".into())),
            "nothing left to hit"
        );
    }

    /// Scripts in Oberon Play raycast against mesh colliders' real
    /// triangles (sent once over the bridge), at the entity's scale
    /// (skipped without python3).
    #[test]
    fn scripts_raycast_against_mesh_colliders() {
        use crate::bridge::{BridgeMsg, ScriptBridge};
        use crate::doc::ComponentKind;
        use automata_core::AttributeValue as A;
        let python = crate::bridge::default_python();
        if std::process::Command::new(python)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let ramp = crate::doc::tests::ramp_model("play");
        let dir = std::env::temp_dir().join(format!("oberon_play_mesh_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("probe.py"),
            "def update(entity, ctx):\n\
             \x20   for name, x in (('a', 0.5), ('b', 1.5), ('c', 10.5)):\n\
             \x20       hit = ctx.physics.raycast((x, 10, 1), (0, -1, 0), 50)\n\
             \x20       entity.attributes[name] = hit.point[1] if hit else -1.0\n\
             \x20       entity.attributes[name + 'n'] = hit.normal[1] if hit else 0.0\n",
        )
        .unwrap();
        let mut doc = Document::starter();
        doc.path = Some(dir.join("level.ron"));
        // Two ramps sharing one model and scale: one mesh crosses the bridge.
        for (name, x) in [("Ramp", 0.0), ("Ramp 2", 10.0)] {
            let id = doc.create(CreateKind::Cube);
            doc.rename_entity(id, name);
            assert!(doc.set_model(id, &ramp));
            doc.modify(id, false, |d| {
                if let Some(t) = &mut d.transform {
                    t.position = [x, 0.0, 0.0];
                    t.scale = [2.0; 3];
                }
            });
            assert!(doc.add_component(id, ComponentKind::Collider));
        }
        let i = doc.add_entity_named("Probe");
        let probe = doc.entities[i].id;
        doc.modify(probe, false, |d| {
            d.script = Some(automata_core::Script {
                path: "probe.py".into(),
            });
        });

        let mut play = PlaySession::start(&doc);
        play.update(TIMESTEP);
        let input = play.frame_input();
        assert_eq!(input.meshes.len(), 1, "both ramps share one mesh");
        assert_eq!(input.meshes[0].1.triangles.len(), 8);
        let mut bridge = ScriptBridge::start(python, &dir.join(".oberon"), &dir).unwrap();
        let mut errors = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while bridge.answered < 4 && std::time::Instant::now() < deadline {
            for msg in bridge.poll() {
                match msg {
                    BridgeMsg::Frame(w) => play.apply_frame(&w),
                    BridgeMsg::Error { msg, traceback, .. } => {
                        errors.push(format!("{msg}\n{traceback}"));
                    }
                    _ => {}
                }
            }
            let input = play.frame_input();
            let states = play.script_states(|rel| doc.resolve(rel));
            if bridge.send_frame_with(TIMESTEP, play.elapsed, &[], &states, &input) {
                play.update(TIMESTEP);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&dir);
        assert!(errors.is_empty(), "{errors:?}");
        let probe = play
            .doc
            .entities
            .iter()
            .find(|e| e.name() == "Probe")
            .unwrap();
        let float = |k: &str| match probe.data.attributes.get(k) {
            Some(A::Float(v)) => *v,
            other => panic!("{k}: {other:?} in {:?}", probe.data.attributes),
        };
        // The slope is y = x over 0..2 (scale 2): not the box top at 2.
        assert!((float("a") - 0.5).abs() < 1e-3, "{}", float("a"));
        assert!((float("b") - 1.5).abs() < 1e-3, "{}", float("b"));
        assert!(
            (float("c") - 0.5).abs() < 1e-3,
            "second ramp: {}",
            float("c")
        );
        // The slope's normal leans 45° and faces up, toward the ray.
        assert!((float("an") - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-3);
    }

    /// A scene camera under the water muffles the sound; Stop lifts it.
    #[test]
    fn sound_is_muffled_while_the_scene_camera_is_under_water() {
        let mut doc = Document::starter();
        let i = doc.add_entity_named("Sea");
        let sea = doc.entities[i].id;
        doc.modify(sea, false, |d| {
            d.water = Some(automata_renderer::Water {
                size: [20.0, 20.0],
                wave_height: 0.0,
                ..automata_renderer::Water::default()
            });
        });
        let i = doc.add_entity_named("Eye");
        let eye = doc.entities[i].id;
        let mut engine = AudioEngine::new();
        let root = std::env::temp_dir();
        for (y, under) in [(-1.0, true), (2.0, false)] {
            doc.modify(eye, false, |d| {
                d.camera_3d = Some(Camera3D::new(Vec3::new(1.0, y, 1.0), Vec3::ZERO));
            });
            let mut play = PlaySession::start(&doc);
            play.update(TIMESTEP);
            assert_eq!(play.camera_under_water(), under, "camera at y = {y}");
            play.update_audio(&mut engine, &root);
            assert_eq!(engine.is_underwater(), under, "camera at y = {y}");
            play.stop_audio(&mut engine);
            assert!(!engine.is_underwater());
        }
    }

    /// Video Players start on Play, report to scripts, take their
    /// requests, freeze while paused, and stop with Play.
    #[test]
    fn video_players_play_report_and_take_script_requests() {
        use crate::bridge::{EntityWrite, FrameReply, VideoWrite};
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../automata-video/tests/data");
        let mut doc = Document::starter();
        let i = doc.add_entity_named("Intro");
        let intro = doc.entities[i].id;
        doc.modify(intro, false, |d| {
            d.transform = Some(TransformData::default());
            d.video_player = Some(automata_core::VideoPlayer {
                play_on_start: true,
                ..automata_core::VideoPlayer::new("tiny.webm")
            });
        });
        let mut play = PlaySession::start(&doc);
        let mut engine = AudioEngine::new();
        let state = |play: &PlaySession| {
            play.script_states(|rel| PathBuf::from(rel))
                .into_iter()
                .find(|s| s.id == intro)
                .and_then(|s| s.vid)
                .unwrap()
        };
        assert_eq!(state(&play).clip, "tiny.webm");
        assert_eq!(
            state(&play).state,
            None,
            "not started before the first frame"
        );
        let mut step = |play: &mut PlaySession| {
            play.update(TIMESTEP);
            let problems = play.update_audio(&mut engine, &root);
            assert!(problems.is_empty(), "{problems:?}");
            engine.pump_frame(f64::from(TIMESTEP));
        };
        for _ in 0..10 {
            step(&mut play);
        }
        let s = state(&play).state.unwrap();
        assert!(s.playing() && s.time > 0.0, "{s:?}");
        assert_eq!(play.video_count(), 1);

        // Paused Play holds the clock.
        play.paused = true;
        let held = state(&play).state.unwrap().time;
        for _ in 0..5 {
            step(&mut play);
        }
        assert!((state(&play).state.unwrap().time - held).abs() < 1e-9);
        play.paused = false;

        let ask = |play: &mut PlaySession, op| {
            play.apply_frame(&FrameReply {
                writes: vec![EntityWrite {
                    id: intro,
                    vid: vec![op],
                    ..EntityWrite::default()
                }],
                ..FrameReply::default()
            });
        };
        ask(&mut play, VideoWrite::Pause);
        step(&mut play);
        assert!(state(&play).state.unwrap().paused());
        ask(&mut play, VideoWrite::Skip);
        step(&mut play);
        let s = state(&play).state.unwrap();
        assert!(s.finished() && s.skipped(), "{s:?}");

        play.stop_audio(&mut engine);
        assert_eq!(play.video_count(), 0);
    }

    /// A Cutscene Player plays on start: its shot drives the scene camera,
    /// it shows a hidden entity, holds the built-in controls and tells
    /// scripts; a skip key jumps to the end and scripts can play it again.
    #[test]
    fn cutscenes_play_skip_and_take_script_requests() {
        use crate::bridge::{cutscene_json, CutsceneRequest, EntityWrite, FrameReply};
        use crate::json::Json;
        let dir = std::env::temp_dir().join(format!("oberon-cutscene-play-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("cutscenes")).unwrap();
        let mut cut = automata_assets::cutscene::Cutscene::new();
        cut.length = 1.0;
        cut.tracks
            .push(automata_assets::cutscene::CutsceneTrack::Camera {
                shots: vec![automata_assets::cutscene::Shot::new(
                    0.0,
                    [0.0, 3.0, 7.0],
                    [0.0, 0.0, 0.0],
                )],
            });
        cut.tracks
            .push(automata_assets::cutscene::CutsceneTrack::Visibility {
                entity: "Ghost".into(),
                keys: vec![automata_assets::cutscene::VisKey {
                    time: 0.5,
                    visible: true,
                }],
            });
        let file = dir.join("cutscenes/intro.cutscene.ron");
        cut.save(&file).unwrap();
        let rel = file.to_string_lossy().replace('\\', "/");

        let mut doc = Document::starter();
        let i = doc.add_entity_named("Director");
        let director = doc.entities[i].id;
        doc.modify(director, false, |d| {
            d.cutscene_player = Some(automata_scene::CutscenePlayer {
                play_on_start: true,
                ..automata_scene::CutscenePlayer::new(rel.clone())
            });
        });
        let g = doc.add_entity_named("Ghost");
        let ghost = doc.entities[g].id;
        doc.modify(ghost, false, |d| {
            d.transform = Some(TransformData::default());
            d.hidden = true;
        });
        let mut play = PlaySession::start(&doc);
        let hidden = |play: &PlaySession| {
            play.script_states(|rel| PathBuf::from(rel))
                .into_iter()
                .find(|s| s.id == ghost)
                .unwrap()
                .hidden
        };
        assert!(hidden(&play) && !play.cutscene_playing());
        play.input.forward = 1.0;
        play.update(TIMESTEP);
        assert!(play.cutscene_playing());
        assert!(play.input.forward.abs() < f32::EPSILON, "the controls rest");
        let cam = play.scene_camera().unwrap();
        assert!(
            (cam.position - Vec3::new(0.0, 3.0, 7.0)).length() < 1e-3,
            "{cam:?}"
        );
        let state = cutscene_json(play.scene.world(), &dir).unwrap();
        assert_eq!(
            state.get("path").and_then(Json::as_str),
            Some("cutscenes/intro.cutscene.ron"),
            "relative to the scene's folder, as scripts name it"
        );
        assert_eq!(state.get("hold").and_then(Json::as_bool), Some(true));
        let news = state.get("news").unwrap().dump();
        assert!(news.contains("started"), "{news}");

        // A skip key: the end state (the Ghost shows) and the news.
        play.press_skip();
        play.update(TIMESTEP);
        play.write_back();
        assert!(!play.cutscene_playing());
        assert!(
            !hidden(&play),
            "skipping applies the Visibility track's end"
        );
        let display = play.doc.entities.iter().find(|e| e.id == ghost).unwrap();
        assert!(!display.data.hidden, "the display document follows");
        let news = cutscene_json(play.scene.world(), &dir)
            .unwrap()
            .get("news")
            .unwrap()
            .dump();
        assert!(
            news.contains("skipped") && news.contains("finished"),
            "{news}"
        );

        // Scripts hide the Ghost again and play the cutscene without
        // holding the input; a missing file is a problem, not a panic.
        play.apply_frame(&FrameReply {
            writes: vec![EntityWrite {
                id: ghost,
                hidden: Some(true),
                ..EntityWrite::default()
            }],
            cutscene: vec![
                CutsceneRequest::Play(
                    rel.clone(),
                    automata_scene::CutsceneOptions {
                        skippable: true,
                        hold_input: false,
                    },
                ),
                CutsceneRequest::Play(
                    "nope.cutscene.ron".into(),
                    automata_scene::CutsceneOptions::default(),
                ),
                CutsceneRequest::Play(
                    rel.clone(),
                    automata_scene::CutsceneOptions {
                        skippable: true,
                        hold_input: false,
                    },
                ),
            ],
            ..FrameReply::default()
        });
        assert!(hidden(&play));
        play.update(TIMESTEP);
        assert!(play.cutscene_playing());
        play.input.forward = 1.0;
        play.update(TIMESTEP);
        assert!((play.input.forward - 1.0).abs() < f32::EPSILON, "not held");
        let mut engine = AudioEngine::new();
        let problems = play.update_audio(&mut engine, &dir);
        assert!(
            problems.iter().any(|p| p.contains("nope.cutscene.ron")),
            "{problems:?}"
        );
        play.apply_frame(&FrameReply {
            cutscene: vec![CutsceneRequest::Stop],
            ..FrameReply::default()
        });
        play.update(TIMESTEP);
        assert!(!play.cutscene_playing());
        play.stop_audio(&mut engine);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `ctx.weather.set` requests fade the scene's weather, the frame tells
    /// scripts where it stands, and a bad request is a problem.
    #[test]
    fn scripts_fire_projectiles_that_report_hits_and_are_reused() {
        use crate::bridge::{FrameReply, ProjectileOp};
        use crate::json::Json;
        let dir = std::env::temp_dir().join(format!("oberon_shots_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("prefabs")).unwrap();
        let bolt = automata_core::SceneFile {
            version: 1,
            entities: vec![automata_core::EntityData {
                name: Some("Bolt".into()),
                transform: Some(TransformData::default()),
                projectile: Some(automata_physics::Projectile::bullet(50.0).named("bolt")),
                ..Default::default()
            }],
        };
        std::fs::write(dir.join("prefabs/bolt.prefab"), bolt.to_ron().unwrap()).unwrap();
        let mut doc = Document::starter();
        doc.save(Some(&dir.join("level.ron"))).unwrap();
        let doc = Document::load(&dir.join("level.ron")).unwrap();
        let ground = doc
            .entities
            .iter()
            .find(|e| e.data.name.as_deref() == Some("Ground"))
            .unwrap()
            .id;
        let sun = doc
            .entities
            .iter()
            .find(|e| e.data.name.as_deref() == Some("Sun"))
            .unwrap()
            .id;
        let mut play = PlaySession::start(&doc);
        let fire = |prefab: &str| ProjectileOp::Fire {
            request: automata_physics::FireRequest {
                prefab: prefab.into(),
                position: Vec3::new(0.0, 3.0, 0.0),
                velocity: Some(Vec3::new(0.0, -50.0, 0.0)),
                ..automata_physics::FireRequest::default()
            },
            owner: Some(sun),
            target: None,
        };
        play.apply_frame(&FrameReply {
            projectiles: vec![fire("prefabs/bolt.prefab"), fire("prefabs/missing.prefab")],
            ..FrameReply::default()
        });
        let entities = play.doc.entities.len();
        let state = play.frame_input().projectiles.unwrap();
        let counts = state.get("counts").unwrap();
        assert_eq!(
            counts.get("prefabs/bolt.prefab").and_then(Json::as_i64),
            Some(1)
        );
        for _ in 0..10 {
            play.update(TIMESTEP);
        }
        let state = play.frame_input().projectiles.unwrap();
        let hits = state.get("hits").and_then(Json::as_arr).unwrap();
        assert_eq!(hits.len(), 1, "{}", state.dump());
        let hit = hits[0].as_arr().unwrap();
        assert_eq!(hit[0].as_i64(), Some(1), "numbered");
        #[allow(clippy::cast_possible_wrap)]
        let (sun, ground) = (sun as i64, ground as i64);
        assert_eq!(
            (hit[2].as_i64(), hit[3].as_i64()),
            (Some(sun), Some(ground))
        );
        assert_eq!(hit[8].as_str(), Some("bolt"));
        assert_eq!(hit[10].as_str(), Some("parked"));
        let point = hit[4].as_floats::<3>().unwrap();
        assert!(point[1].abs() < 0.05, "on the ground: {point:?}");
        // The finished shot waits, hidden, and the next firing reuses it.
        play.apply_frame(&FrameReply {
            projectiles: vec![fire("prefabs/bolt.prefab")],
            ..FrameReply::default()
        });
        assert_eq!(play.doc.entities.len(), entities, "reused");
        play.apply_frame(&FrameReply {
            projectiles: vec![ProjectileOp::Clear(None)],
            ..FrameReply::default()
        });
        assert_eq!(
            automata_physics::live_projectiles(play.scene.world(), None),
            0
        );
        let mut engine = AudioEngine::new();
        let problems = play.update_audio(&mut engine, &dir);
        assert!(
            problems.iter().any(|p| p.contains("missing.prefab")),
            "{problems:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scripts_change_the_weather() {
        use crate::bridge::{weather_json, FrameReply, WeatherRequest};
        use crate::json::Json;
        let doc = Document::starter();
        let mut play = PlaySession::start(&doc);
        assert!(weather_json(play.scene.world()).is_none(), "clear skies");
        play.apply_frame(&FrameReply {
            weather: vec![
                WeatherRequest {
                    preset: Some("storm".into()),
                    fade: 2.0,
                    fields: vec![("wetness".into(), vec![0.5])],
                },
                WeatherRequest {
                    preset: Some("hail".into()),
                    fade: 0.0,
                    fields: Vec::new(),
                },
            ],
            ..FrameReply::default()
        });
        play.update(TIMESTEP);
        let state = weather_json(play.scene.world()).unwrap();
        assert!(
            state.get("preset").is_some_and(|p| *p == Json::Null),
            "storm, but wetter"
        );
        let target = state.get("tgt").unwrap();
        assert_eq!(target.get("rain").and_then(Json::as_f64), Some(1.0));
        assert_eq!(target.get("wetness").and_then(Json::as_f64), Some(0.5));
        let fade = state.get("fade").and_then(Json::as_f64).unwrap();
        assert!(fade > 1.5 && fade < 2.0, "{fade}");
        let rain = state
            .get("cur")
            .and_then(|c| c.get("rain"))
            .and_then(Json::as_f64)
            .unwrap();
        assert!(rain > 0.0 && rain < 0.1, "fading in: {rain}");
        // No preset: fields change the weather it's heading to.
        play.apply_frame(&FrameReply {
            weather: vec![WeatherRequest {
                preset: None,
                fade: 0.0,
                fields: vec![("wetness".into(), vec![1.0])],
            }],
            ..FrameReply::default()
        });
        play.update(TIMESTEP);
        let state = weather_json(play.scene.world()).unwrap();
        assert_eq!(state.get("preset").and_then(Json::as_str), Some("storm"));
        let mut engine = AudioEngine::new();
        let problems = play.update_audio(&mut engine, &std::env::temp_dir());
        assert!(problems.iter().any(|p| p.contains("hail")), "{problems:?}");
        play.pause_audio(&mut engine, true);
        play.pause_audio(&mut engine, false);
        play.stop_audio(&mut engine);
    }

    /// `ctx.settings` volume and graphics reach the session, the master
    /// volume is set once per change, and Stop puts it back.
    #[test]
    fn player_settings_apply_while_playing() {
        use crate::bridge::{FrameReply, PlayerSettings};
        use automata_renderer::GraphicsQuality as Q;
        let doc = Document::starter();
        let mut play = PlaySession::start(&doc);
        let mut engine = AudioEngine::new();
        let root = std::env::temp_dir();
        assert_eq!((play.graphics, play.render_scale), (None, None));
        play.apply_frame(&FrameReply {
            settings: PlayerSettings {
                volume: Some(0.3),
                graphics: Some(Q::Low),
                render_scale: Some(0.75),
            },
            ..FrameReply::default()
        });
        assert_eq!(play.graphics, Some(Q::Low));
        assert_eq!(play.render_scale, Some(0.75));
        play.update_audio(&mut engine, &root);
        assert_eq!(play.applied_volume, Some(0.3));
        // A reply without settings changes nothing.
        play.apply_frame(&FrameReply::default());
        assert_eq!((play.graphics, play.volume), (Some(Q::Low), Some(0.3)));
        assert_eq!(play.render_scale, Some(0.75));
        play.stop_audio(&mut engine);
        assert_eq!(play.applied_volume, None);
    }

    /// Water in play mode: a crate floats at the surface, and scripts read
    /// the surface height and splash the water through the real bridge.
    #[test]
    fn crates_float_and_scripts_read_the_water_height() {
        use crate::bridge::{BridgeMsg, ScriptBridge};
        use crate::doc::ComponentKind;
        use automata_core::AttributeValue as A;
        let dir = std::env::temp_dir().join(format!("oberon_play_water_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("probe.py"),
            "def update(entity, ctx):\n\
             \x20   h = ctx.physics.water_height(1.0, 2.0)\n\
             \x20   entity.attributes['in'] = h if h is not None else -99.0\n\
             \x20   entity.attributes['out'] = ctx.physics.water_height(40, 0) is None\n\
             \x20   entity.attributes['same'] = ctx.water.height(1.0, 2.0) == h\n\
             \x20   if not entity.attributes.get('splashed'):\n\
             \x20       ctx.water.splash((-5.0, 0.5, -5.0), 2.0)\n\
             \x20       entity.attributes['splashed'] = True\n",
        )
        .unwrap();
        let mut doc = Document::starter();
        doc.path = Some(dir.join("level.ron"));
        let i = doc.add_entity_named("Sea");
        let sea = doc.entities[i].id;
        doc.modify(sea, false, |d| {
            if let Some(t) = &mut d.transform {
                t.position = [0.0, 0.5, 0.0];
            }
            d.water = Some(automata_renderer::Water {
                size: [20.0, 20.0],
                wave_height: 0.0,
                ..automata_renderer::Water::default()
            });
        });
        let id = doc.create(CreateKind::Cube);
        doc.rename_entity(id, "Crate");
        doc.modify(id, false, |d| {
            if let Some(t) = &mut d.transform {
                t.position = [3.0, 3.0, 3.0];
            }
        });
        assert!(doc.add_component(id, ComponentKind::RigidBody));
        assert!(doc.add_component(id, ComponentKind::Collider));
        let i = doc.add_entity_named("Probe");
        let probe = doc.entities[i].id;
        doc.modify(probe, false, |d| {
            d.script = Some(automata_core::Script {
                path: "probe.py".into(),
            });
        });

        let mut play = PlaySession::start(&doc);
        for _ in 0..600 {
            play.update(TIMESTEP);
        }
        let y = |play: &PlaySession, name: &str| {
            let e = play.doc.entities.iter().find(|e| e.name() == name).unwrap();
            e.data.transform.as_ref().unwrap().position[1]
        };
        // Collider density 1 in water of density 2: half under.
        let crate_y = y(&play, "Crate");
        assert!(
            (crate_y - 0.5).abs() < 0.08,
            "crate should float at the surface, y = {crate_y}"
        );
        assert!(
            play.water_time() > 9.9,
            "the wave clock is the physics clock"
        );
        assert_eq!(play.frame_input().water.len(), 1);

        let python = crate::bridge::default_python();
        if std::process::Command::new(python)
            .arg("--version")
            .output()
            .is_err()
        {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let mut bridge = ScriptBridge::start(python, &dir.join(".oberon"), &dir).unwrap();
        let mut errors = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while bridge.answered < 3 && std::time::Instant::now() < deadline {
            for msg in bridge.poll() {
                match msg {
                    BridgeMsg::Frame(w) => play.apply_frame(&w),
                    BridgeMsg::Error { msg, traceback, .. } => {
                        errors.push(format!("{msg}\n{traceback}"));
                    }
                    _ => {}
                }
            }
            let input = play.frame_input();
            let states = play.script_states(|rel| doc.resolve(rel));
            if bridge.send_frame_with(TIMESTEP, play.elapsed, &[], &states, &input) {
                play.update(TIMESTEP);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&dir);
        assert!(errors.is_empty(), "{errors:?}");
        let probe = play
            .doc
            .entities
            .iter()
            .find(|e| e.name() == "Probe")
            .unwrap();
        match probe.data.attributes.get("in") {
            Some(A::Float(h)) => assert!((h - 0.5).abs() < 1e-4, "water height {h}"),
            other => panic!("in: {other:?}"),
        }
        assert_eq!(probe.data.attributes.get("out"), Some(&A::Bool(true)));
        assert_eq!(probe.data.attributes.get("same"), Some(&A::Bool(true)));
        // The splash dug into the water where the script asked.
        let dip = (-8..=8)
            .flat_map(|i| (-8..=8).map(move |j| (i, j)))
            .map(|(i, j)| {
                let (dx, dz) = (i as f32 * 0.25, j as f32 * 0.25);
                play.physics.ripple_height(-5.0 + dx, -5.0 + dz).abs()
            })
            .fold(0.0, f32::max);
        assert!(dip > 0.02, "splash ripples {dip}");
        assert!(play.ripples().is_some());
    }

    /// The shipped FPS example, played through the real bridge: the player
    /// captures the mouse, turns toward a drone with the mouse, holds the
    /// trigger and hits it; the HUD, the held blaster and the blaster's
    /// sound all come through (skipped without python3).
    #[test]
    #[allow(clippy::too_many_lines)]
    fn the_fps_example_plays_in_oberon() {
        use crate::bridge::{BridgeMsg, HudKind, ScriptBridge};
        use automata_core::AttributeValue as A;
        let python = crate::bridge::default_python();
        if std::process::Command::new(python)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let game =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/oberon/fps");
        let doc = Document::load(&game.join("level.ron")).unwrap();
        let state = std::env::temp_dir().join(format!("oberon_fps_example_{}", std::process::id()));
        let mut play = PlaySession::start(&doc);
        play.update(TIMESTEP);
        let mut bridge = ScriptBridge::start(python, &state, &game).unwrap();
        let mut engine = AudioEngine::new();
        let mut errors = Vec::new();
        let mut lock = None;
        let mut most_voices = 0;
        let mut drone_health = 100;
        let mut most_sparks = 0;
        let mut frames = 0;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while bridge.answered < 40 && std::time::Instant::now() < deadline {
            for msg in bridge.poll() {
                match msg {
                    BridgeMsg::Frame(w) => {
                        play.apply_frame(&w);
                        lock = lock.or(play.lock_request.take());
                    }
                    BridgeMsg::Error { msg, traceback, .. } => {
                        errors.push(format!("{msg}\n{traceback}"));
                    }
                    _ => {}
                }
            }
            let problems = play.update_audio(&mut engine, &game);
            assert!(problems.is_empty(), "{problems:?}");
            most_voices = most_voices.max(play.voice_count());
            most_sparks = most_sparks.max(play.particle_count());
            if let Some(e) = play.doc.entities.iter().find(|e| e.name() == "Enemy 1") {
                if let Some(A::Int(h)) = e.data.attributes.get("health") {
                    drone_health = drone_health.min(*h);
                }
            } else {
                drone_health = drone_health.min(0);
            }
            let mut input = play.frame_input();
            input.screen = [1280, 720];
            input.mouse_locked = lock == Some(true);
            // One mouse move turns toward Enemy 1 at (-3.5, 2.5, -6): yaw
            // atan2(3.5, 6) left, pitch about 0.2 up (700 px per radian).
            if frames == 0 {
                input.mouse_delta = [-0.528 * 700.0, -0.2 * 700.0];
            }
            if frames >= 2 {
                input.mouse_buttons = vec!["left"];
            }
            let states = play.script_states(|rel| doc.resolve(rel));
            if bridge.send_frame_with(TIMESTEP, play.elapsed, &[], &states, &input) {
                play.update(TIMESTEP);
                frames += 1;
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&state);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(lock, Some(true), "the player captures the mouse");
        assert!(most_voices >= 1, "the blaster sounded");
        assert!(drone_health < 100, "a volley hit Enemy 1");
        let chasing = play
            .scene
            .world()
            .query::<&automata_nav::NavAgent>()
            .iter()
            .any(|a| a.target.is_some());
        assert!(chasing || drone_health <= 0, "the shot drone gives chase");
        assert!(most_sparks >= 10, "hits throw sparks: {most_sparks}");
        let images: Vec<&str> = play
            .hud
            .iter()
            .filter_map(|h| match &h.kind {
                HudKind::Image(p) => Some(p.as_str()),
                _ => None,
            })
            .collect();
        assert!(images.contains(&"sprites/crosshair.png"), "{images:?}");
        let labels: Vec<&str> = play
            .hud
            .iter()
            .filter_map(|h| match &h.kind {
                HudKind::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            labels.iter().any(|t| t.ends_with('%')),
            "the health label: {labels:?}"
        );
        let pips = play
            .hud
            .iter()
            .filter(|h| h.kind == HudKind::Rect && h.size == Some([14.0, 14.0]))
            .count();
        assert!((3..=4).contains(&pips), "a pip per drone: {pips}");
        let find = |name: &str| {
            play.doc
                .entities
                .iter()
                .find(|e| e.name() == name)
                .and_then(|e| e.data.transform)
                .map(|t| glam::Vec3::from(t.position))
                .unwrap()
        };
        let player = find("Player");
        assert!((0.5..1.3).contains(&player.y), "on the platform: {player}");
        assert!(
            find("Blaster").distance(player) < 1.5,
            "the blaster is held: {}",
            find("Blaster")
        );
    }

    /// The whole loop with a real interpreter: Oberon state → Python script
    /// → writes applied to the simulation (skipped without python3).
    #[test]
    fn a_python_script_drives_the_player_end_to_end() {
        use crate::bridge::{BridgeMsg, ScriptBridge};
        let python = crate::bridge::default_python();
        if std::process::Command::new(python)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let dir = std::env::temp_dir().join(format!("oberon_play_bridge_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("player.py");
        std::fs::write(&script, crate::project::script_template(&script)).unwrap();

        let mut doc = Document::starter();
        doc.path = Some(dir.join("level.ron"));
        let idx = player_index(&doc);
        doc.entities[idx].data.script = Some(automata_core::Script {
            path: "player.py".into(),
        });
        let start = doc.entities[idx].data.transform.unwrap().position;
        let mut play = PlaySession::start(&doc);
        let mut bridge = ScriptBridge::start(python, &dir.join(".oberon"), &dir).unwrap();
        let mut errors = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while bridge.answered < 40 && std::time::Instant::now() < deadline {
            for msg in bridge.poll() {
                match msg {
                    BridgeMsg::Frame(w) => play.apply_frame(&w),
                    BridgeMsg::Error { msg, .. } => errors.push(msg),
                    _ => {}
                }
            }
            let states = play.script_states(|rel| doc.resolve(rel));
            // Hold "d": the template walks right (+X).
            bridge.send_frame(TIMESTEP, play.elapsed, &["d"], &states);
            play.update(TIMESTEP);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&dir);
        assert!(errors.is_empty(), "{errors:?}");
        let end = play.doc.entities[idx].data.transform.unwrap().position;
        assert!(
            end[0] > start[0] + 1.0,
            "the script walked the player: {start:?} -> {end:?}"
        );
        assert!(
            end[1] > 0.5 && end[1] < 1.5,
            "and kept it on the ground: {end:?}"
        );
    }

    /// A script's jump on a 144 Hz screen: frames come faster than physics
    /// steps, and the frame after the jump used to read "grounded" again
    /// (no step had moved the player yet) and cancel it.
    #[test]
    fn a_scripted_jump_works_on_a_fast_screen() {
        use crate::bridge::{BridgeMsg, ScriptBridge};
        let python = crate::bridge::default_python();
        if std::process::Command::new(python)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let dir = std::env::temp_dir().join(format!("oberon_play_jump_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("player.py"),
            "def update(entity, ctx):\n\
             \x20   s = entity.state\n\
             \x20   s['n'] = s.get('n', 0) + 1\n\
             \x20   vy = s.get('vy', 0.0)\n\
             \x20   if ctx.physics.grounded(entity):\n\
             \x20       vy = 7.0 if s['n'] == 144 else -2.0\n\
             \x20   else:\n\
             \x20       vy -= 20.0 * ctx.time.delta\n\
             \x20   s['vy'] = vy\n\
             \x20   entity.character_velocity = (0.0, vy, 0.0)\n",
        )
        .unwrap();
        let mut doc = Document::starter();
        doc.path = Some(dir.join("level.ron"));
        let idx = player_index(&doc);
        doc.entities[idx].data.script = Some(automata_core::Script {
            path: "player.py".into(),
        });
        let mut play = PlaySession::start(&doc);
        let mut bridge = ScriptBridge::start(python, &dir.join(".oberon"), &dir).unwrap();
        let dt = 1.0 / 144.0;
        let (mut ground, mut top) = (f32::NAN, f32::MIN);
        let mut errors = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        // In step, as the editor runs Play: send a frame, wait for the
        // answer, step the simulation with it.
        for frame in 1..=288 {
            let states = play.script_states(|rel| doc.resolve(rel));
            assert!(bridge.send_frame(dt, play.elapsed, &[], &states));
            while bridge.busy() && std::time::Instant::now() < deadline {
                for msg in bridge.wait(std::time::Duration::from_millis(50)) {
                    match msg {
                        BridgeMsg::Frame(w) => play.apply_frame(&w),
                        BridgeMsg::Error { msg, .. } => errors.push(msg),
                        _ => {}
                    }
                }
            }
            play.update(dt);
            let y = play.doc.entities[idx].data.transform.unwrap().position[1];
            if frame == 144 {
                ground = y;
            } else if frame > 144 {
                top = top.max(y - ground);
            }
        }
        drop(bridge.stop());
        let _ = std::fs::remove_dir_all(&dir);
        assert!(errors.is_empty(), "{errors:?}");
        // v^2 / 2g = 49 / 40: about 1.2 m.
        assert!((1.1..1.3).contains(&top), "it jumped {top} m");
    }
}
