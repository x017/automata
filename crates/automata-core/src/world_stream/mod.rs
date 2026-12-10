//! World streaming: a big world cut into a grid of cells, each one a scene
//! file, loaded around the player and unloaded behind them.
//!
//! A **world file** (`.world.ron`, see [`WorldFile`]) says how big a cell
//! is, which cells exist, and how far around the focus they load. Cell
//! `(x, z)` covers `x * cell_size ..= (x + 1) * cell_size` along X (and
//! the same along Z) and is the scene file `<folder>/<x>_<z>.cell.ron`
//! next to the world file. Entities in a cell are placed in world space,
//! so a cell opens on its own like any scene; asset paths inside it are
//! relative to the world file's folder (normally the project's), as in the
//! main scene.
//!
//! A scene streams a world with a [`WorldStreamer`] component on any
//! entity. Each frame the game loop's [`Streaming`] host:
//!
//! - asks a background thread for the cells within `load_distance` of the
//!   focus (the camera, or the entity the streamer names), nearest first.
//!   The thread reads and parses each cell, follows its prefabs, and loads
//!   its models into the shared cache, so the frame only spawns entities;
//! - spawns parsed cells within a time budget a frame (`spawn_budget_ms`),
//!   joining their terrain to the neighbours' (heights, paint and normals
//!   across the edge; see [`automata_scene::Terrain::stitch`]);
//! - unloads cells beyond `unload_distance` (a little farther than they
//!   load, so a cell on the edge doesn't flicker in and out);
//! - shows the cells that aren't loaded but are within `far_distance` as
//!   cheap stand-in meshes (`<x>_<z>.far.obj`, baked by [`bake`]), so the
//!   skyline is always there.
//!
//! Each cell **remembers** what changed in it (see [`WorldMemory`]):
//! entities removed, moved, shown or hidden, and their attributes. The
//! memory is taken when a cell unloads and every few frames while it's
//! loaded, and put back when it loads again. Games keep it between runs
//! through their save (`ctx.save` writes it with the slot); the memory
//! itself is plain RON text.

mod bake_impl;
mod loader;
mod stream;

pub use stream::{StreamStatus, WorldStream};

/// Baking far stand-ins (see [`bake::bake_world`]).
pub mod bake {
    pub use super::bake_impl::{bake_cell, bake_world, BakeReport, FarMesh};
}

use std::collections::{BTreeMap, BTreeSet};

use automata_scene::{Entity, SceneWorld};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::scene_file::{AttributeValue, TransformData};

/// The current world file format version.
pub const WORLD_FILE_VERSION: u32 = 1;

/// A cell's grid coordinates `(x, z)`.
pub type Cell = (i32, i32);

/// A world file (`.world.ron`): the grid and how it streams.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldFile {
    /// Format version; loading rejects files newer than the engine.
    pub version: u32,
    /// The side of a cell (metres).
    pub cell_size: f32,
    /// Cells whose nearest edge is within this many metres of the focus
    /// load. 0: one and a quarter cells.
    pub load_distance: f32,
    /// Loaded cells farther than this unload. 0: half a cell past
    /// `load_distance`.
    pub unload_distance: f32,
    /// Cells within this distance that aren't loaded show their far
    /// stand-in (when it's baked). 0: no stand-ins.
    pub far_distance: f32,
    /// The longest a frame spends spawning cells (milliseconds); what's
    /// left waits for the next frame.
    pub spawn_budget_ms: f32,
    /// The folder holding the cells, relative to the world file. Empty:
    /// the world file's name without `.world.ron`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub folder: String,
    /// The cells there are, as `(x, z)`.
    pub cells: Vec<Cell>,
}

impl Default for WorldFile {
    fn default() -> Self {
        Self {
            version: WORLD_FILE_VERSION,
            cell_size: 128.0,
            load_distance: 0.0,
            unload_distance: 0.0,
            far_distance: 1000.0,
            spawn_budget_ms: 2.0,
            folder: String::new(),
            cells: Vec::new(),
        }
    }
}

impl WorldFile {
    /// Parses a world file.
    ///
    /// # Errors
    /// Malformed RON, a newer version, a cell size that isn't positive, or
    /// a cell listed twice.
    pub fn from_ron(text: &str) -> Result<Self, String> {
        let file: Self = ron::de::from_str(text).map_err(|e| format!("invalid world file: {e}"))?;
        if file.version > WORLD_FILE_VERSION {
            return Err(format!(
                "world file version {} is newer than supported version {WORLD_FILE_VERSION}",
                file.version
            ));
        }
        if !(file.cell_size.is_finite() && file.cell_size > 0.0) {
            return Err(format!(
                "world file: cell_size must be above 0 (it's {})",
                file.cell_size
            ));
        }
        let mut seen = BTreeSet::new();
        if let Some((x, z)) = file.cells.iter().find(|c| !seen.insert(**c)) {
            return Err(format!("world file: cell ({x}, {z}) is listed twice"));
        }
        Ok(file)
    }

    /// Pretty RON for the file.
    ///
    /// # Errors
    /// Not reachable with this schema.
    pub fn to_ron(&self) -> Result<String, String> {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|e| e.to_string())
    }

    /// Reads the world file at `path` (relative to the asset root, or
    /// absolute).
    ///
    /// # Errors
    /// It can't be read or parsed.
    pub fn load(path: &str) -> Result<Self, String> {
        let full = automata_assets::resolve(path);
        let text = std::fs::read_to_string(&full)
            .map_err(|e| format!("can't read world file {}: {e}", full.display()))?;
        Self::from_ron(&text).map_err(|e| format!("{path}: {e}"))
    }

    /// How far cells load from the focus (metres).
    #[must_use]
    pub fn load_at(&self) -> f32 {
        if self.load_distance > 0.0 {
            self.load_distance
        } else {
            self.cell_size * 1.25
        }
    }

    /// How far loaded cells unload from the focus (metres); never nearer
    /// than they load.
    #[must_use]
    pub fn unload_at(&self) -> f32 {
        let load = self.load_at();
        if self.unload_distance > 0.0 {
            self.unload_distance.max(load)
        } else {
            load + self.cell_size * 0.5
        }
    }

    /// The cells' folder, relative to the asset root (`/`-separated), for
    /// a world file at `world_path`.
    #[must_use]
    pub fn folder_for(&self, world_path: &str) -> String {
        let norm = world_path.replace('\\', "/");
        let (dir, name) = match norm.rfind('/') {
            Some(i) => (&norm[..=i], &norm[i + 1..]),
            None => ("", norm.as_str()),
        };
        let folder = if self.folder.is_empty() {
            name.strip_suffix(".world.ron")
                .or_else(|| name.strip_suffix(".ron"))
                .unwrap_or(name)
                .to_string()
        } else {
            self.folder.trim_end_matches('/').to_string()
        };
        format!("{dir}{folder}")
    }

    /// Cell `cell`'s scene file, relative to the asset root.
    #[must_use]
    pub fn cell_scene(&self, world_path: &str, cell: Cell) -> String {
        format!(
            "{}/{}_{}.cell.ron",
            self.folder_for(world_path),
            cell.0,
            cell.1
        )
    }

    /// Cell `cell`'s far stand-in mesh, relative to the asset root.
    #[must_use]
    pub fn far_mesh(&self, world_path: &str, cell: Cell) -> String {
        format!(
            "{}/{}_{}.far.obj",
            self.folder_for(world_path),
            cell.0,
            cell.1
        )
    }

    /// The cell holding `point` (world space).
    #[must_use]
    pub fn cell_at(&self, point: Vec3) -> Cell {
        let s = self.cell_size;
        #[allow(clippy::cast_possible_truncation)]
        let at = |v: f32| (v / s).floor() as i32;
        (at(point.x), at(point.z))
    }

    /// A cell's corners in X/Z: `(min, max)`.
    #[must_use]
    pub fn cell_bounds(&self, cell: Cell) -> (Vec2, Vec2) {
        #[allow(clippy::cast_precision_loss)]
        let min = Vec2::new(cell.0 as f32, cell.1 as f32) * self.cell_size;
        (min, min + Vec2::splat(self.cell_size))
    }

    /// A cell's centre (at height 0).
    #[must_use]
    pub fn cell_centre(&self, cell: Cell) -> Vec3 {
        let (min, max) = self.cell_bounds(cell);
        let c = (min + max) * 0.5;
        Vec3::new(c.x, 0.0, c.y)
    }

    /// How far `point` is from the cell's nearest edge across X/Z (0
    /// inside it).
    #[must_use]
    pub fn distance_to(&self, cell: Cell, point: Vec3) -> f32 {
        let (min, max) = self.cell_bounds(cell);
        let p = Vec2::new(point.x, point.z);
        let d = (min - p).max(p - max).max(Vec2::ZERO);
        d.length()
    }
}

/// Streams a world around the camera: put it on any entity of the main
/// scene (the one with the player, the camera and the sky).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldStreamer {
    /// The world file (`.world.ron`), relative to the asset root.
    pub file: String,
    /// The entity cells load around, by name. Empty: the camera.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub focus: String,
}

/// Marks an entity a streamed cell spawned: the cell and the entity's
/// place in the cell's file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellMember {
    /// The cell.
    pub cell: Cell,
    /// The entity's index in the cell's scene file.
    pub index: u32,
}

/// Marks a cell's far stand-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FarStandIn(pub Cell);

/// What changed in one world's cells since their files: kept while the
/// game runs and through its saves.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldMemory {
    /// The world file it's for (as the streamer names it).
    pub world: String,
    /// Each cell's changes.
    pub cells: BTreeMap<Cell, CellMemory>,
}

/// What changed in one cell, by each entity's index in the cell's file
/// (with its name, so changes to an edited file are dropped instead of
/// landing on the wrong entity).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CellMemory {
    /// Entities that are gone: index and name.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub removed: BTreeMap<u32, String>,
    /// Entities that moved, were shown or hidden, or whose attributes
    /// changed.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub changed: BTreeMap<u32, EntityChange>,
}

impl CellMemory {
    /// Nothing changed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.removed.is_empty() && self.changed.is_empty()
    }
}

/// How one entity differs from its cell file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EntityChange {
    /// The entity's name in the file (empty when it has none).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Where it is now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transform: Option<TransformData>,
    /// All its attributes now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attributes: Option<BTreeMap<String, AttributeValue>>,
    /// Whether it's hidden now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
}

impl WorldMemory {
    /// The memory as RON text (what saves keep).
    #[must_use]
    pub fn to_ron(&self) -> String {
        ron::ser::to_string(self).unwrap_or_default()
    }

    /// Parses memory saved by [`Self::to_ron`].
    ///
    /// # Errors
    /// The text isn't world memory.
    pub fn from_ron(text: &str) -> Result<Self, String> {
        ron::de::from_str(text).map_err(|e| format!("unreadable world memory: {e}"))
    }
}

/// Where cells load around, when a script says.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Focus {
    /// A fixed point.
    Point(Vec3),
    /// An entity, wherever it goes.
    Entity(Entity),
}

/// The game loop's streaming host: finds the scene's [`WorldStreamer`],
/// runs its [`WorldStream`], and keeps each world's memory when the scene
/// changes (into a house and back out, the world remembers).
#[derive(Debug, Default)]
pub struct Streaming {
    stream: Option<WorldStream>,
    /// The streamer entity the stream belongs to.
    owner: Option<Entity>,
    /// Memory of worlds not streaming now, by world file.
    parked: BTreeMap<String, WorldMemory>,
    /// A world file that failed to open (not retried every frame).
    failed: Option<String>,
    focus: Option<Focus>,
    /// An editor's unsaved world: used in place of the files.
    unsaved: Option<Unsaved>,
}

/// A world an editor has open and hasn't saved: its file and the cells
/// edited, as scene text (see [`Streaming::set_unsaved`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Unsaved {
    /// The world file's name, as the streamer names it.
    pub path: String,
    /// The world file as edited.
    pub file: WorldFile,
    /// Cells as edited (scene text), in place of their files.
    pub cells: BTreeMap<Cell, String>,
}

impl Streaming {
    /// Nothing streaming.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Streams `unsaved` in place of its files from the next world opened
    /// (an editor playing a world it hasn't saved).
    pub fn set_unsaved(&mut self, unsaved: Option<Unsaved>) {
        self.unsaved = unsaved;
    }

    /// Runs a frame of streaming over `world` (after the frame's scripts,
    /// before drawing).
    pub fn step(&mut self, world: &mut SceneWorld) {
        let found = world
            .query::<(Entity, &WorldStreamer)>()
            .iter()
            .find(|(_, s)| !s.file.trim().is_empty())
            .map(|(e, s)| (e, s.clone()));
        let Some((owner, streamer)) = found else {
            self.close(world, None);
            return;
        };
        let same = self.owner == Some(owner)
            && self
                .stream
                .as_ref()
                .is_some_and(|s| s.path() == streamer.file);
        if !same {
            // A new scene (the old one's entities are gone) or another
            // world: keep the old world's memory and start this one.
            self.close(world, Some(owner));
            if self.failed.as_deref() == Some(streamer.file.as_str()) {
                return;
            }
            let opened = match self.unsaved.as_ref().filter(|u| u.path == streamer.file) {
                Some(unsaved) => {
                    let mut stream = WorldStream::with_file(&unsaved.path, unsaved.file.clone());
                    stream.set_overrides(unsaved.cells.clone());
                    Ok(stream)
                }
                None => WorldStream::open(&streamer.file),
            };
            match opened {
                Ok(mut stream) => {
                    if let Some(memory) = self.parked.remove(&streamer.file) {
                        stream.set_memory_quietly(memory);
                    }
                    self.stream = Some(stream);
                    self.owner = Some(owner);
                    self.failed = None;
                }
                Err(e) => {
                    tracing::warn!("world streaming: {e}");
                    self.failed = Some(streamer.file.clone());
                    return;
                }
            }
        }
        let focus = self.focus_point(world, &streamer);
        if let Some(stream) = &mut self.stream {
            stream.step(world, focus);
            for problem in stream.take_problems() {
                tracing::warn!("world streaming: {problem}");
            }
        }
    }

    /// Stops streaming: when the scene is the same one (`owner` still
    /// there), its cells unload as usual; either way the memory is kept.
    fn close(&mut self, world: &mut SceneWorld, next_owner: Option<Entity>) {
        let Some(mut stream) = self.stream.take() else {
            return;
        };
        let alive = self
            .owner
            .is_some_and(|o| world.contains(o) && next_owner == Some(o));
        let memory = if alive {
            stream.unload_all(world)
        } else {
            // The scene was replaced: the cells went with it. What they
            // remembered last time is what's kept.
            stream.forget_entities()
        };
        self.parked.insert(memory.world.clone(), memory);
        self.owner = None;
    }

    fn focus_point(&self, world: &SceneWorld, streamer: &WorldStreamer) -> Vec3 {
        let position = |e: Entity| {
            world
                .get::<&automata_scene::GlobalTransform>(e)
                .map(|g| g.position())
                .ok()
                .or_else(|| {
                    world
                        .get::<&automata_scene::Transform>(e)
                        .ok()
                        .map(|t| t.position)
                })
        };
        match self.focus {
            Some(Focus::Point(p)) => return p,
            Some(Focus::Entity(e)) => {
                if let Some(p) = position(e) {
                    return p;
                }
            }
            None => {}
        }
        if !streamer.focus.is_empty() {
            let named = world
                .query::<(Entity, &automata_scene::Name)>()
                .iter()
                .find(|(_, n)| n.0 == streamer.focus)
                .map(|(e, _)| e);
            if let Some(p) = named.and_then(position) {
                return p;
            }
        }
        // What's on screen: a playing cutscene's shot, else the camera.
        automata_scene::cutscene_camera(world)
            .or_else(|| {
                world
                    .query::<&automata_renderer::Camera3D>()
                    .iter()
                    .next()
                    .copied()
            })
            .map_or(Vec3::ZERO, |c| c.position)
    }

    /// The world streaming now, if any.
    #[must_use]
    pub fn stream(&self) -> Option<&WorldStream> {
        self.stream.as_ref()
    }

    /// How the world streaming now is doing, if any.
    #[must_use]
    pub fn status(&self) -> Option<StreamStatus> {
        self.stream.as_ref().map(WorldStream::status)
    }

    /// Makes cells load around `focus` instead of the streamer's choice
    /// (`None` goes back to it).
    pub fn set_focus(&mut self, focus: Option<Focus>) {
        self.focus = focus;
    }

    /// The script-set focus, if any.
    #[must_use]
    pub fn focus(&self) -> Option<Focus> {
        self.focus
    }

    /// Every world's memory as RON text, by world file: the one streaming
    /// (with what its loaded cells changed up to now) and the parked ones.
    #[must_use]
    pub fn memories(&self, world: &SceneWorld) -> Vec<(String, String)> {
        let mut out: BTreeMap<String, WorldMemory> = self.parked.clone();
        if let Some(stream) = &self.stream {
            let live = stream.live_memory(world);
            out.insert(live.world.clone(), live);
        }
        out.into_iter()
            .filter(|(_, m)| m.cells.values().any(|c| !c.is_empty()))
            .map(|(k, m)| (k, m.to_ron()))
            .collect()
    }

    /// Puts back a world's memory (RON from [`Self::memories`]): for the
    /// world streaming now, its loaded cells load again with it; for
    /// another, it waits until that world streams.
    ///
    /// # Errors
    /// The text isn't world memory.
    pub fn set_memory(&mut self, world: &mut SceneWorld, ron: &str) -> Result<(), String> {
        let memory = WorldMemory::from_ron(ron)?;
        match &mut self.stream {
            Some(stream) if stream.path() == memory.world => stream.set_memory(world, memory),
            _ => {
                self.parked.insert(memory.world.clone(), memory);
            }
        }
        Ok(())
    }

    /// Forgets what changed in every world (a new game); the loaded cells
    /// load again as their files have them.
    pub fn forget(&mut self, world: &mut SceneWorld) {
        self.parked.clear();
        if let Some(stream) = &mut self.stream {
            let path = stream.path().to_string();
            stream.set_memory(
                world,
                WorldMemory {
                    world: path,
                    cells: BTreeMap::new(),
                },
            );
        }
    }
}

/// The folder a cell scene's asset paths are relative to: the nearest
/// folder above it holding a `.world.ron` (cells sit in a folder next to
/// their world file). `None` when `path` isn't a cell (`.cell.ron`) or no
/// world file is found.
#[must_use]
pub fn cell_asset_root(path: &std::path::Path) -> Option<std::path::PathBuf> {
    let name = path.file_name()?.to_str()?;
    if !name.ends_with(".cell.ron") {
        return None;
    }
    let mut dir = path.parent()?.to_path_buf();
    for _ in 0..4 {
        dir = dir.parent()?.to_path_buf();
        let has_world = std::fs::read_dir(&dir).ok()?.flatten().any(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.ends_with(".world.ron"))
        });
        if has_world {
            return Some(dir);
        }
    }
    None
}

/// The cells of `file` that exist, as a set (for quick lookups).
pub(crate) fn cell_set(file: &WorldFile) -> BTreeSet<Cell> {
    file.cells.iter().copied().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_files_read_with_defaults_and_place_cells_on_the_grid() {
        let file = WorldFile::from_ron("(cell_size: 100.0, cells: [(0, 0), (-1, 2)])").unwrap();
        assert_eq!(file.cells, vec![(0, 0), (-1, 2)]);
        assert!((file.load_at() - 125.0).abs() < 1e-4);
        assert!((file.unload_at() - 175.0).abs() < 1e-4);
        assert_eq!(file.cell_at(Vec3::new(-0.5, 9.0, 250.0)), (-1, 2));
        assert_eq!(file.cell_centre((-1, 2)), Vec3::new(-50.0, 0.0, 250.0));
        assert!(
            file.distance_to((-1, 2), Vec3::new(-50.0, 0.0, 250.0))
                .abs()
                < 1e-6
        );
        assert!((file.distance_to((0, 0), Vec3::new(130.0, 0.0, 50.0)) - 30.0).abs() < 1e-4);
        assert!((file.distance_to((0, 0), Vec3::new(103.0, 0.0, 104.0)) - 5.0).abs() < 1e-4);
        assert_eq!(
            file.cell_scene("worlds/forest.world.ron", (-1, 2)),
            "worlds/forest/-1_2.cell.ron"
        );
        assert_eq!(
            file.far_mesh("forest.world.ron", (3, 4)),
            "forest/3_4.far.obj"
        );
        let custom = WorldFile {
            folder: "cells/".into(),
            ..file.clone()
        };
        assert_eq!(
            custom.cell_scene("a/b.world.ron", (0, 0)),
            "a/cells/0_0.cell.ron"
        );
        assert!(WorldFile::from_ron("(cell_size: 0.0)").is_err());
        assert!(WorldFile::from_ron("(version: 99)").is_err());
        let twice = WorldFile::from_ron("(cells: [(1, 2), (0, 0), (1, 2)])").unwrap_err();
        assert!(twice.contains("(1, 2)"), "{twice}");
        assert_eq!(WorldFile::from_ron(&file.to_ron().unwrap()).unwrap(), file);
    }

    #[test]
    fn the_focus_is_the_set_point_the_named_entity_or_the_camera() {
        let mut world = SceneWorld::new();
        let mut streaming = Streaming::new();
        let streamer = WorldStreamer {
            file: "w.world.ron".into(),
            focus: "Hero".into(),
        };
        assert_eq!(streaming.focus_point(&world, &streamer), Vec3::ZERO);
        world.spawn((automata_renderer::Camera3D {
            position: Vec3::new(5.0, 2.0, 1.0),
            ..automata_renderer::Camera3D::default()
        },));
        assert_eq!(
            streaming.focus_point(&world, &streamer),
            Vec3::new(5.0, 2.0, 1.0),
            "no Hero yet: what the camera sees"
        );
        let hero = world.spawn((
            automata_scene::Name::new("Hero"),
            automata_scene::Transform::from_position(Vec3::new(40.0, 0.0, 3.0)),
        ));
        assert_eq!(
            streaming.focus_point(&world, &streamer),
            Vec3::new(40.0, 0.0, 3.0)
        );
        streaming.set_focus(Some(Focus::Point(Vec3::new(-9.0, 0.0, 9.0))));
        assert_eq!(
            streaming.focus_point(&world, &streamer),
            Vec3::new(-9.0, 0.0, 9.0)
        );
        world.despawn(hero).unwrap();
        streaming.set_focus(Some(Focus::Entity(hero)));
        assert_eq!(
            streaming.focus_point(&world, &streamer),
            Vec3::new(5.0, 2.0, 1.0),
            "a focus entity that's gone falls back"
        );
    }

    #[test]
    fn an_editors_unsaved_cells_stream_in_place_of_their_files() {
        use crate::scene_file::{EntityData, SceneFile, TransformData};
        let dir = std::env::temp_dir().join(format!("automata-unsaved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("w")).unwrap();
        let path = dir.join("w.world.ron").to_string_lossy().into_owned();
        let scene = |name: &str, x: f32| {
            SceneFile {
                version: 1,
                entities: vec![EntityData {
                    name: Some(name.into()),
                    transform: Some(TransformData::from(
                        automata_scene::Transform::from_position(Vec3::new(x, 0.0, 5.0)),
                    )),
                    ..EntityData::default()
                }],
            }
            .to_ron()
            .unwrap()
        };
        // On disk: one cell, with "Saved" in it.
        let on_disk = WorldFile {
            cell_size: 10.0,
            far_distance: 0.0,
            cells: vec![(0, 0)],
            ..WorldFile::default()
        };
        std::fs::write(&path, on_disk.to_ron().unwrap()).unwrap();
        std::fs::write(dir.join("w/0_0.cell.ron"), scene("Saved", 5.0)).unwrap();
        // In the editor: that cell changed, and a new one beside it.
        let edited = WorldFile {
            cells: vec![(0, 0), (1, 0)],
            ..on_disk.clone()
        };
        let mut cells = BTreeMap::new();
        cells.insert((0, 0), scene("Edited", 5.0));
        cells.insert((1, 0), scene("New", 15.0));
        let mut world = SceneWorld::new();
        world.spawn((WorldStreamer {
            file: path.clone(),
            focus: String::new(),
        },));
        let mut streaming = Streaming::new();
        streaming.set_unsaved(Some(Unsaved {
            path: path.clone(),
            file: edited,
            cells,
        }));
        streaming.set_focus(Some(Focus::Point(Vec3::new(10.0, 0.0, 5.0))));
        let start = std::time::Instant::now();
        loop {
            streaming.step(&mut world);
            let s = streaming.status().unwrap();
            if s.ready && s.pending == 0 {
                break;
            }
            assert!(start.elapsed().as_secs() < 10, "never settled: {s:?}");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let mut names: Vec<String> = world
            .query::<&automata_scene::Name>()
            .iter()
            .map(|n| n.0.clone())
            .collect();
        names.sort();
        assert_eq!(names, ["Edited", "New"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn memory_round_trips_as_text() {
        let mut memory = WorldMemory {
            world: "w.world.ron".into(),
            ..WorldMemory::default()
        };
        let cell = memory.cells.entry((1, -2)).or_default();
        cell.removed.insert(3, "Crate".into());
        cell.changed.insert(
            5,
            EntityChange {
                name: "Door".into(),
                hidden: Some(true),
                ..EntityChange::default()
            },
        );
        let text = memory.to_ron();
        assert_eq!(WorldMemory::from_ron(&text).unwrap(), memory);
        assert!(WorldMemory::from_ron("nope").is_err());
    }

    #[test]
    fn cells_find_their_world_files_folder() {
        let dir = std::env::temp_dir().join(format!("automata-cellroot-{}", std::process::id()));
        let cells = dir.join("forest");
        std::fs::create_dir_all(&cells).unwrap();
        std::fs::write(dir.join("forest.world.ron"), "()").unwrap();
        let cell = cells.join("0_0.cell.ron");
        assert_eq!(cell_asset_root(&cell).as_deref(), Some(dir.as_path()));
        assert_eq!(cell_asset_root(&dir.join("main.ron")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
