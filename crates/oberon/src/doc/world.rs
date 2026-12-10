//! Editing a streamed world: the main scene's World Streamer names a
//! `.world.ron`, and its cells (scene files of their own) open into the
//! document beside the main scene's entities, so neighbours are edited
//! side by side.
//!
//! Every entity belongs to the main scene or to one cell. Entities that
//! came from a cell stay in it until they're moved into another open cell
//! (dragging across the edge does it); saving also moves an entity into a
//! closed or new cell under it, opening it. New entities join the open
//! cell under them, or else the main scene. Opening and closing cells are
//! undo steps; a cell closed with changes keeps them until the next save.
//! Saving writes the main scene without the cells, the world file, and
//! each cell whose text changed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use automata_core::world_stream::{Cell, Unsaved, WorldFile};
use automata_core::{EntityData, SceneFile, TransformData};
use glam::Vec3;

use super::{Document, EntityEntry};

/// Who an entity belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// The main scene (the player, the camera, the sky, the streamer).
    Main,
    /// A cell of the world.
    Cell(Cell),
}

/// A streamed world open in the document. Every entity belongs to the
/// main scene or one cell: a cell's entities follow their position into
/// other open cells (and into closed ones when saving), and new entities
/// join the open cell under them, else the main scene.
#[derive(Debug, Clone, PartialEq)]
pub struct WorldEdit {
    /// The world file, as the streamer names it (relative to the scene's
    /// folder).
    pub path: String,
    /// The world file as edited.
    pub file: WorldFile,
    /// The cells open in the document.
    pub open: BTreeSet<Cell>,
    /// Entities from cells, by id, and the cell each is in.
    members: BTreeMap<u64, Cell>,
    /// Entities of the main scene, by id.
    main: BTreeSet<u64>,
    /// Cell entities that came without a transform (never moved by
    /// position).
    unplaced: BTreeSet<u64>,
    /// Cells closed with changes not saved yet: their scene text.
    pending: BTreeMap<Cell, String>,
    /// Each cell's text as the files have it (when read or written).
    disk_cells: BTreeMap<Cell, String>,
    /// The world file's text as on disk.
    disk_file: String,
}

/// What undo keeps of a [`WorldEdit`] (not what's on disk).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct WorldSnap {
    file: WorldFile,
    open: BTreeSet<Cell>,
    members: BTreeMap<u64, Cell>,
    main: BTreeSet<u64>,
    unplaced: BTreeSet<u64>,
    pending: BTreeMap<Cell, String>,
}

/// What the World tab asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum WorldAction {
    /// Make a world for this scene: a world file and a "World" entity
    /// streaming it.
    Make,
    /// Write a fresh world file where the streamer looks for one.
    CreateFile,
    /// Open a cell into the document.
    Open(Cell),
    /// Close a cell (its changes are kept until saving).
    Close(Cell),
    /// Open every cell within `n` cells of this one.
    OpenAround(Cell, i32),
    /// Close every open cell.
    CloseAll,
    /// Add a cell to the grid (with a flat terrain the size of the cell,
    /// its edges matching the neighbours'), and open it.
    Add {
        /// The new cell.
        cell: Cell,
        /// Whether it starts with a terrain.
        terrain: bool,
    },
    /// Take a cell off the grid (its file stays on disk).
    Remove(Cell),
    /// Change the world's numbers.
    Settings(WorldSettings),
    /// Move entities into the main scene.
    ToMain(Vec<u64>),
    /// Move main-scene entities into the cell under each.
    ToWorld(Vec<u64>),
    /// Save, then bake the far stand-ins (`force`: every cell, not only
    /// the changed ones).
    Bake(bool),
}

/// The world file's numbers, as the World tab sets them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldSettings {
    /// A cell's side (metres).
    pub cell_size: f32,
    /// How near cells load (0: 1.25 cells).
    pub load_distance: f32,
    /// How far stand-ins show (0: none).
    pub far_distance: f32,
    /// Time a frame for placing a cell's entities (ms).
    pub spawn_budget_ms: f32,
}

impl WorldSettings {
    /// The numbers `file` has.
    #[must_use]
    pub fn of(file: &WorldFile) -> Self {
        Self {
            cell_size: file.cell_size,
            load_distance: file.load_distance,
            far_distance: file.far_distance,
            spawn_budget_ms: file.spawn_budget_ms,
        }
    }
}

impl WorldEdit {
    /// The cells that have changes waiting for a save after closing.
    #[must_use]
    pub fn pending_cells(&self) -> Vec<Cell> {
        self.pending.keys().copied().collect()
    }

    /// Whether `cell` is on the grid.
    #[must_use]
    pub fn has_cell(&self, cell: Cell) -> bool {
        self.file.cells.contains(&cell)
    }

    fn snap(&self) -> WorldSnap {
        WorldSnap {
            file: self.file.clone(),
            open: self.open.clone(),
            members: self.members.clone(),
            main: self.main.clone(),
            unplaced: self.unplaced.clone(),
            pending: self.pending.clone(),
        }
    }

    fn put_back(&mut self, snap: WorldSnap) {
        self.file = snap.file;
        self.open = snap.open;
        self.members = snap.members;
        self.main = snap.main;
        self.unplaced = snap.unplaced;
        self.pending = snap.pending;
    }
}

/// A unique `<stem>.world.ron` in `dir` (`world`, `world 2`, ...).
fn fresh_world_name(dir: &Path, stem: &str) -> String {
    let mut name = format!("{stem}.world.ron");
    let mut n = 2;
    while dir.join(&name).exists() || dir.join(name.trim_end_matches(".world.ron")).exists() {
        name = format!("{stem}_{n}.world.ron");
        n += 1;
    }
    name
}

impl Document {
    /// The streamed world open for editing, if the scene has one.
    #[must_use]
    pub fn world(&self) -> Option<&WorldEdit> {
        self.world.as_ref()
    }

    /// Why the scene's world can't be edited (its file is missing or
    /// broken), if so.
    #[must_use]
    pub fn world_problem(&self) -> Option<&str> {
        self.world_problem.as_ref().map(|(_, e)| e.as_str())
    }

    /// The world file the scene's World Streamer names, if any.
    #[must_use]
    pub fn streamer_file(&self) -> Option<String> {
        self.entities.iter().find_map(|e| {
            e.data
                .world_streamer
                .as_ref()
                .map(|s| s.file.trim().to_string())
                .filter(|f| !f.is_empty())
        })
    }

    /// Follows the scene's World Streamer: reads its world file when it
    /// first appears or names another one (while no cells are open), and
    /// lets go when it's gone. Cheap when nothing changed; the app calls
    /// it every frame.
    pub fn sync_world(&mut self) {
        let wanted = self.streamer_file();
        let busy = self
            .world
            .as_ref()
            .is_some_and(|w| !w.open.is_empty() || !w.pending.is_empty());
        match wanted {
            None => {
                if !busy {
                    self.world = None;
                }
                self.world_problem = None;
            }
            Some(path) => {
                if self.world.as_ref().is_some_and(|w| w.path == path) || busy {
                    return;
                }
                if self.world_problem.as_ref().is_some_and(|(p, _)| *p == path) {
                    return;
                }
                self.world = None;
                match self.read_world_file(&path) {
                    Ok((file, text)) => {
                        self.world = Some(WorldEdit {
                            path,
                            file,
                            open: BTreeSet::new(),
                            members: BTreeMap::new(),
                            main: self.entities.iter().map(|e| e.id).collect(),
                            unplaced: BTreeSet::new(),
                            pending: BTreeMap::new(),
                            disk_cells: BTreeMap::new(),
                            disk_file: text,
                        });
                        self.world_problem = None;
                    }
                    Err(e) => self.world_problem = Some((path, e)),
                }
            }
        }
    }

    fn read_world_file(&self, path: &str) -> Result<(WorldFile, String), String> {
        let full = self.resolve(path);
        let text = std::fs::read_to_string(&full)
            .map_err(|e| format!("can't read {}: {e}", full.display()))?;
        let file = WorldFile::from_ron(&text).map_err(|e| format!("{path}: {e}"))?;
        Ok((file, text))
    }

    /// Makes a world for this scene: a new world file next to it (no cells
    /// yet, 128 m each) and a "World" entity streaming it, which is
    /// selected. One undo step. Returns the world file's name.
    ///
    /// # Errors
    /// The scene isn't saved yet, already has a World Streamer, or the
    /// file can't be written.
    pub fn make_world(&mut self) -> Result<String, String> {
        if self.path.is_none() {
            return Err("Save the scene first: the world's files go next to it".into());
        }
        if self.streamer_file().is_some() {
            return Err("This scene already streams a world".into());
        }
        let dir = self.base_dir();
        let stem = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .map(|s| s.trim_end_matches(".ron").trim_end_matches(".scene"))
            .filter(|s| !s.is_empty())
            .unwrap_or("world")
            .to_string();
        let name = fresh_world_name(&dir, &stem);
        let file = WorldFile::default();
        let text = file.to_ron()?;
        std::fs::write(dir.join(&name), &text).map_err(|e| format!("{name}: {e}"))?;
        let index = self.add_entity_named(&self.unique_name("World"));
        self.entities[index].data.world_streamer = Some(automata_core::WorldStreamer {
            file: name.clone(),
            focus: String::new(),
        });
        self.world_problem = None;
        self.sync_world();
        Ok(name)
    }

    /// Writes a fresh world file (no cells) where the streamer looks.
    ///
    /// # Errors
    /// There's no streamer, or the file can't be written.
    pub fn create_world_file(&mut self) -> Result<String, String> {
        let path = self
            .streamer_file()
            .ok_or("No World Streamer in this scene")?;
        let full = self.resolve(&path);
        if full.exists() {
            return Err(format!("{path} is already there (fix or delete it)"));
        }
        if let Some(dir) = full.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&full, WorldFile::default().to_ron()?)
            .map_err(|e| format!("{path}: {e}"))?;
        self.world_problem = None;
        self.sync_world();
        Ok(path)
    }

    /// The cell the world puts `point` in.
    fn cell_of_point(&self, point: [f32; 3]) -> Option<Cell> {
        self.world
            .as_ref()
            .map(|w| w.file.cell_at(Vec3::from(point)))
    }

    /// Who entity `id` belongs to (`None` without a world): see the
    /// rules on [`WorldEdit`].
    #[must_use]
    pub fn owner_of(&self, id: u64) -> Option<Owner> {
        let transform = self
            .index_of(id)
            .and_then(|i| self.entities[i].data.transform);
        self.owner_with(id, transform.as_ref())
    }

    /// [`Document::owner_of`] for an entity with this transform.
    fn owner_with(&self, id: u64, transform: Option<&TransformData>) -> Option<Owner> {
        let w = self.world.as_ref()?;
        let at = transform.map(|t| w.file.cell_at(Vec3::from(t.position)));
        if let Some(&home) = w.members.get(&id) {
            if w.unplaced.contains(&id) {
                return Some(Owner::Cell(home));
            }
            return Some(Owner::Cell(match at {
                Some(c) if w.open.contains(&c) => c,
                _ => home,
            }));
        }
        if w.main.contains(&id) {
            return Some(Owner::Main);
        }
        Some(match at {
            Some(c) if w.open.contains(&c) => Owner::Cell(c),
            _ => Owner::Main,
        })
    }

    /// Ids of the entities in `cell` now, in scene order.
    fn cell_ids(&self, cell: Cell) -> Vec<u64> {
        self.entities
            .iter()
            .filter(|e| self.owner_with(e.id, e.data.transform.as_ref()) == Some(Owner::Cell(cell)))
            .map(|e| e.id)
            .collect()
    }

    /// Cell `cell`'s scene text as it stands in the document.
    fn cell_text(&self, cell: Cell) -> String {
        let ids: BTreeSet<u64> = self.cell_ids(cell).into_iter().collect();
        let datas: Vec<EntityData> = self
            .entities
            .iter()
            .filter(|e| ids.contains(&e.id))
            .map(|e| self.saved_data(e))
            .collect();
        self.scene_file_from(datas.into_iter())
            .to_ron()
            .unwrap_or_default()
    }

    /// The main scene's entities (not the cells'), own values.
    pub(super) fn main_entities(&self) -> Vec<EntityEntry> {
        self.saved_entities()
            .into_iter()
            .filter(|e| {
                !matches!(
                    self.owner_with(e.id, e.data.transform.as_ref()),
                    Some(Owner::Cell(_))
                )
            })
            .collect()
    }

    fn cell_path(&self, cell: Cell) -> Option<PathBuf> {
        let w = self.world.as_ref()?;
        Some(self.resolve(&w.file.cell_scene(&w.path, cell)))
    }

    /// Reads a cell (its unsaved text, else its file; a missing file is
    /// an empty cell) and adds its entities to the end, without an undo
    /// step. Returns how many came in.
    fn load_cell(&mut self, cell: Cell) -> Result<usize, String> {
        let Some(path) = self.cell_path(cell) else {
            return Err("no world".into());
        };
        let pending = self
            .world
            .as_ref()
            .and_then(|w| w.pending.get(&cell).cloned());
        let text = match pending {
            Some(text) => Some(text),
            None if path.is_file() => Some(
                std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?,
            ),
            None => None,
        };
        let file = match &text {
            Some(text) => {
                SceneFile::from_ron(text).map_err(|e| format!("{}: {e}", path.display()))?
            }
            None => SceneFile {
                version: automata_core::SCENE_FILE_VERSION,
                entities: Vec::new(),
            },
        };
        let mut ids = Vec::new();
        let mut unplaced = Vec::new();
        for mut data in file.entities {
            let id = self.alloc_id();
            if data.transform.is_none() {
                data.transform = Some(TransformData::default());
                unplaced.push(id);
            }
            self.entities.push(EntityEntry { id, data });
            ids.push(id);
        }
        if ids.iter().any(|&id| {
            self.index_of(id)
                .is_some_and(|i| self.entities[i].data.prefab.is_some())
        }) {
            self.sync_prefabs_from_files();
        }
        let disk_known = self
            .world
            .as_ref()
            .is_some_and(|w| w.disk_cells.contains_key(&cell));
        if let Some(w) = &mut self.world {
            w.open.insert(cell);
            w.members.extend(ids.iter().map(|&id| (id, cell)));
            w.unplaced.extend(unplaced);
            w.pending.remove(&cell);
        }
        // What the file holds, in this document's words (so an untouched
        // cell isn't rewritten); a cell that isn't on disk has nothing.
        if !disk_known && path.is_file() {
            let on_disk = match std::fs::read_to_string(&path) {
                Ok(t) if Some(&t) == text.as_ref() => self.cell_text(cell),
                _ => String::new(),
            };
            if let Some(w) = &mut self.world {
                w.disk_cells.insert(cell, on_disk);
            }
        }
        Ok(ids.len())
    }

    /// Opens a cell into the document (one undo step, not a change to
    /// save). Returns how many entities came in.
    ///
    /// # Errors
    /// No world, the cell isn't on the grid, or its file is broken.
    pub fn open_cell(&mut self, cell: Cell) -> Result<usize, String> {
        let w = self.world.as_ref().ok_or("No world open")?;
        if !w.has_cell(cell) {
            return Err(format!("Cell ({}, {}) isn't on the grid", cell.0, cell.1));
        }
        if w.open.contains(&cell) {
            return Ok(0);
        }
        self.push_undo();
        let was_dirty = self.dirty;
        match self.load_cell(cell) {
            Ok(n) => {
                self.touch();
                self.dirty = was_dirty;
                Ok(n)
            }
            Err(e) => {
                self.undo.pop();
                Err(e)
            }
        }
    }

    /// Opens every cell on the grid within `n` cells of `centre` (one undo
    /// step). Returns how many cells opened.
    pub fn open_around(&mut self, centre: Cell, n: i32) -> usize {
        let Some(w) = &self.world else {
            return 0;
        };
        let mut todo: Vec<Cell> = w
            .file
            .cells
            .iter()
            .copied()
            .filter(|c| (c.0 - centre.0).abs() <= n && (c.1 - centre.1).abs() <= n)
            .filter(|c| !w.open.contains(c))
            .collect();
        todo.sort_by_key(|c| ((c.0 - centre.0).pow(2) + (c.1 - centre.1).pow(2), *c));
        if todo.is_empty() {
            return 0;
        }
        self.begin_batch();
        let mut opened = 0;
        for cell in todo {
            match self.open_cell(cell) {
                Ok(_) => opened += 1,
                Err(e) => self.notes.push(e),
            }
        }
        self.end_batch();
        opened
    }

    /// Closes a cell: its entities leave the document, and changes to it
    /// are kept until the next save. One undo step.
    pub fn close_cell(&mut self, cell: Cell) -> bool {
        if !self.world.as_ref().is_some_and(|w| w.open.contains(&cell)) {
            return false;
        }
        let ids = self.cell_ids(cell);
        let text = self.cell_text(cell);
        self.push_undo();
        let was_dirty = self.dirty;
        let mut changed = false;
        if let Some(w) = &mut self.world {
            w.open.remove(&cell);
            let on_disk = w.disk_cells.get(&cell).filter(|t| !t.is_empty());
            if on_disk != Some(&text) {
                w.pending.insert(cell, text);
                changed = true;
            }
            for id in &ids {
                w.members.remove(id);
                w.main.remove(id);
            }
        }
        self.entities.retain(|e| !ids.contains(&e.id));
        if self.selected.is_some_and(|id| ids.contains(&id)) {
            self.selected = None;
        }
        self.also_selected.retain(|id| !ids.contains(id));
        self.touch();
        self.dirty = was_dirty || changed;
        true
    }

    /// Closes every open cell (one undo step).
    pub fn close_all_cells(&mut self) -> usize {
        let open: Vec<Cell> = self
            .world
            .as_ref()
            .map(|w| w.open.iter().copied().collect())
            .unwrap_or_default();
        self.begin_batch();
        for &cell in &open {
            self.close_cell(cell);
        }
        self.end_batch();
        open.len()
    }

    /// Adds a cell to the grid and opens it; with `terrain`, it starts with
    /// a flat terrain the size of the cell whose edges match the open
    /// neighbours'. One undo step.
    ///
    /// # Errors
    /// No world, or the cell is already on the grid.
    pub fn add_cell(&mut self, cell: Cell, terrain: bool) -> Result<(), String> {
        let w = self.world.as_ref().ok_or("No world open")?;
        if w.has_cell(cell) {
            return Err(format!("Cell ({}, {}) is already there", cell.0, cell.1));
        }
        let size = w.file.cell_size;
        let centre = w.file.cell_centre(cell);
        self.push_undo();
        if let Some(w) = &mut self.world {
            w.file.cells.push(cell);
        }
        let opened = self.load_cell(cell);
        if let Err(e) = opened {
            self.notes.push(e);
        }
        if terrain {
            let mut ground = automata_scene::Terrain::new(size, ground_resolution(size));
            // Match the open neighbours' edges, so the new ground meets them.
            for e in &self.entities {
                if let (Some(t), Some(tr)) = (&e.data.terrain, e.data.transform) {
                    ground.stitch(centre, t, Vec3::from(tr.position), true);
                }
            }
            let name = self.unique_name(&format!("Ground {} {}", cell.0, cell.1));
            let id = self.alloc_id();
            self.entities.push(EntityEntry {
                id,
                data: EntityData {
                    name: Some(name),
                    transform: Some(TransformData {
                        position: centre.to_array(),
                        ..TransformData::default()
                    }),
                    terrain: Some(ground),
                    ..EntityData::default()
                },
            });
            if let Some(w) = &mut self.world {
                w.members.insert(id, cell);
            }
            self.select(Some(id));
        }
        self.touch();
        Ok(())
    }

    /// Takes a cell off the grid (closing it; its file stays on disk).
    /// One undo step.
    pub fn remove_cell(&mut self, cell: Cell) -> bool {
        if !self.world.as_ref().is_some_and(|w| w.has_cell(cell)) {
            return false;
        }
        self.begin_batch();
        self.close_cell(cell);
        self.push_undo();
        if let Some(w) = &mut self.world {
            w.file.cells.retain(|c| *c != cell);
            w.pending.remove(&cell);
        }
        self.end_batch();
        self.touch();
        true
    }

    /// Changes the world's numbers (one undo step). The cell size only
    /// changes while the grid is empty: cells already made keep theirs.
    pub fn set_world_settings(&mut self, s: WorldSettings) -> bool {
        let Some(w) = &self.world else {
            return false;
        };
        let mut file = w.file.clone();
        if file.cells.is_empty() && s.cell_size.is_finite() && s.cell_size > 0.0 {
            file.cell_size = s.cell_size;
        }
        file.load_distance = s.load_distance.max(0.0);
        file.far_distance = s.far_distance.max(0.0);
        file.spawn_budget_ms = s.spawn_budget_ms.clamp(0.1, 50.0);
        if file == w.file {
            return false;
        }
        self.push_undo();
        if let Some(w) = &mut self.world {
            w.file = file;
        }
        self.touch();
        true
    }

    /// Moves entities into the main scene (one undo step). Returns how
    /// many moved.
    pub fn move_to_main(&mut self, ids: &[u64]) -> usize {
        let moving: Vec<u64> = ids
            .iter()
            .copied()
            .filter(|&id| matches!(self.owner_of(id), Some(Owner::Cell(_))))
            .collect();
        if moving.is_empty() {
            return 0;
        }
        self.push_undo();
        if let Some(w) = &mut self.world {
            for id in &moving {
                w.members.remove(id);
                w.unplaced.remove(id);
                w.main.insert(*id);
            }
        }
        self.touch();
        moving.len()
    }

    /// Moves main-scene entities into the cell under each, adding and
    /// opening cells as needed (one undo step). Returns how many moved.
    pub fn move_to_world(&mut self, ids: &[u64]) -> usize {
        let moving: Vec<(u64, Cell)> = ids
            .iter()
            .copied()
            .filter(|&id| self.owner_of(id) == Some(Owner::Main))
            .filter(|&id| {
                // The streamer stays with the main scene.
                self.index_of(id)
                    .is_some_and(|i| self.entities[i].data.world_streamer.is_none())
            })
            .filter_map(|id| {
                let t = self.entities[self.index_of(id)?].data.transform?;
                Some((id, self.cell_of_point(t.position)?))
            })
            .collect();
        if moving.is_empty() {
            return 0;
        }
        self.begin_batch();
        self.push_undo();
        for &(_, cell) in &moving {
            self.ensure_open(cell);
        }
        if let Some(w) = &mut self.world {
            for &(id, cell) in &moving {
                w.main.remove(&id);
                w.members.insert(id, cell);
            }
        }
        self.end_batch();
        self.touch();
        moving.len()
    }

    /// Puts `cell` on the grid and opens it, if it isn't (no undo step of
    /// its own).
    fn ensure_open(&mut self, cell: Cell) {
        let Some(w) = &mut self.world else {
            return;
        };
        if !w.file.cells.contains(&cell) {
            w.file.cells.push(cell);
            self.notes
                .push(format!("Added cell ({}, {}) to the world", cell.0, cell.1));
        }
        if !self.world.as_ref().is_some_and(|w| w.open.contains(&cell)) {
            if let Err(e) = self.load_cell(cell) {
                self.notes.push(e);
            }
        }
    }

    /// Before saving: entities settle where they are. A cell entity that
    /// went past its cell's edge into a closed or new cell moves there
    /// (which opens), and new entities join the main scene or their cell
    /// for good.
    fn settle_world(&mut self) {
        let Some(w) = &self.world else {
            return;
        };
        let live: BTreeSet<u64> = self.entities.iter().map(|e| e.id).collect();
        let mut moves: Vec<(u64, Cell)> = Vec::new();
        let mut owners: Vec<(u64, Owner)> = Vec::new();
        for e in &self.entities {
            let owner = self
                .owner_with(e.id, e.data.transform.as_ref())
                .unwrap_or(Owner::Main);
            let at = e
                .data
                .transform
                .map(|t| w.file.cell_at(Vec3::from(t.position)));
            match (w.members.get(&e.id), owner, at) {
                (Some(_), Owner::Cell(c), Some(at)) if at != c && !w.unplaced.contains(&e.id) => {
                    moves.push((e.id, at));
                }
                _ => owners.push((e.id, owner)),
            }
        }
        for &(_, cell) in &moves {
            self.ensure_open(cell);
        }
        if let Some(w) = &mut self.world {
            for (id, cell) in moves {
                w.members.insert(id, cell);
            }
            for (id, owner) in owners {
                match owner {
                    Owner::Main => {
                        w.members.remove(&id);
                        w.main.insert(id);
                    }
                    Owner::Cell(c) => {
                        w.main.remove(&id);
                        w.members.insert(id, c);
                    }
                }
            }
            w.members.retain(|id, _| live.contains(id));
            w.main.retain(|id| live.contains(id));
            w.unplaced.retain(|id| live.contains(id));
        }
    }

    /// Writes the world file and every cell that changed (called by
    /// [`Document::save`] after the main scene). Returns problems.
    pub(super) fn save_world(&mut self) -> Vec<String> {
        let mut problems = Vec::new();
        let Some(w) = &self.world else {
            return problems;
        };
        let mut writes: Vec<(PathBuf, String, Option<Cell>)> = Vec::new();
        let file_text = w.file.to_ron().unwrap_or_default();
        if file_text != w.disk_file {
            writes.push((self.resolve(&w.path), file_text, None));
        }
        let open: Vec<Cell> = w.open.iter().copied().collect();
        let pending: Vec<(Cell, String)> = w.pending.iter().map(|(c, t)| (*c, t.clone())).collect();
        for cell in open {
            let text = self.cell_text(cell);
            let on_disk = self.world.as_ref().and_then(|w| w.disk_cells.get(&cell));
            let missing = self.cell_path(cell).is_some_and(|p| !p.is_file());
            if on_disk != Some(&text) || missing {
                if let Some(path) = self.cell_path(cell) {
                    writes.push((path, text, Some(cell)));
                }
            }
        }
        for (cell, text) in pending {
            if let Some(path) = self.cell_path(cell) {
                writes.push((path, text, Some(cell)));
            }
        }
        for (path, text, cell) in writes {
            let written = path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&path, &text));
            match written {
                Ok(()) => {
                    if let Some(w) = &mut self.world {
                        match cell {
                            Some(c) => {
                                w.pending.remove(&c);
                                w.disk_cells.insert(c, text);
                            }
                            None => w.disk_file = text,
                        }
                    }
                }
                Err(e) => problems.push(format!("{}: {e}", path.display())),
            }
        }
        problems
    }

    /// Before saving: settles entities into their cells.
    pub(super) fn prepare_world_save(&mut self) {
        self.settle_world();
    }

    /// The world as edited, for Play to stream in place of the files:
    /// the world file and every open or unsaved cell.
    #[must_use]
    pub fn world_unsaved(&self) -> Option<Unsaved> {
        let w = self.world.as_ref()?;
        let mut cells = w.pending.clone();
        for &cell in &w.open {
            cells.insert(cell, self.cell_text(cell));
        }
        Some(Unsaved {
            path: w.path.clone(),
            file: w.file.clone(),
            cells,
        })
    }

    pub(super) fn world_snap(&self) -> Option<WorldSnap> {
        self.world.as_ref().map(WorldEdit::snap)
    }

    pub(super) fn put_world_back(&mut self, snap: Option<&WorldSnap>) {
        match (snap, &mut self.world) {
            (Some(snap), Some(w)) => w.put_back(snap.clone()),
            (None, Some(w)) => {
                // Before the world was open: no cells in the document.
                w.open.clear();
                w.members.clear();
                w.pending.clear();
                w.main = self.entities.iter().map(|e| e.id).collect();
            }
            _ => {}
        }
    }
}

/// A new cell terrain's resolution: about a sample every 2 m, 17 to 129.
fn ground_resolution(size: f32) -> u32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = (size / 2.0).round().clamp(16.0, 128.0) as u32;
    n + 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::BrushTool;

    /// A fresh folder for one test.
    fn folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oberon-world-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn rock(name: &str, at: [f32; 3]) -> EntityData {
        EntityData {
            name: Some(name.into()),
            transform: Some(TransformData {
                position: at,
                ..TransformData::default()
            }),
            ..EntityData::default()
        }
    }

    fn scene(entities: Vec<EntityData>) -> String {
        SceneFile {
            version: automata_core::SCENE_FILE_VERSION,
            entities,
        }
        .to_ron()
        .unwrap()
    }

    /// A main scene streaming `w.world.ron` with cells (0,0) (a Rock) and
    /// (1,0) (empty, no file), 128 m each; returns the loaded document.
    fn world_doc(tag: &str) -> (Document, PathBuf) {
        let dir = folder(tag);
        let mut streamer = rock("World", [0.0; 3]);
        streamer.world_streamer = Some(automata_core::WorldStreamer {
            file: "w.world.ron".into(),
            focus: String::new(),
        });
        std::fs::write(dir.join("main.scene.ron"), scene(vec![streamer])).unwrap();
        let file = WorldFile {
            cells: vec![(0, 0), (1, 0)],
            ..WorldFile::default()
        };
        std::fs::write(dir.join("w.world.ron"), file.to_ron().unwrap()).unwrap();
        std::fs::create_dir_all(dir.join("w")).unwrap();
        std::fs::write(
            dir.join("w/0_0.cell.ron"),
            scene(vec![rock("Rock", [10.0, 0.0, 10.0])]),
        )
        .unwrap();
        let doc = Document::load(&dir.join("main.scene.ron")).unwrap();
        (doc, dir)
    }

    fn id_of(doc: &Document, name: &str) -> u64 {
        doc.entities
            .iter()
            .find(|e| e.name() == name)
            .map(|e| e.id)
            .unwrap()
    }

    fn move_to(doc: &mut Document, id: u64, at: [f32; 3]) {
        doc.modify(id, false, |d| {
            if let Some(t) = &mut d.transform {
                t.position = at;
            }
        });
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap_or_default()
    }

    #[test]
    fn a_world_opens_with_the_scene_and_cells_open_beside_it() {
        let (mut doc, _dir) = world_doc("open");
        let w = doc.world().expect("the streamer's world is read");
        assert_eq!(w.file.cells.len(), 2);
        assert!(w.open.is_empty());
        assert_eq!(doc.entities.len(), 1);
        assert_eq!(doc.open_cell((0, 0)), Ok(1));
        let rock = id_of(&doc, "Rock");
        assert_eq!(doc.owner_of(rock), Some(Owner::Cell((0, 0))));
        assert_eq!(doc.owner_of(id_of(&doc, "World")), Some(Owner::Main));
        // Opening is a view of the files, not a change to save.
        assert!(!doc.dirty());
        assert!(doc.open_cell((5, 5)).is_err(), "not on the grid");
    }

    #[test]
    fn a_closed_cell_keeps_its_changes_until_saving_writes_them() {
        let (mut doc, dir) = world_doc("close");
        doc.open_cell((0, 0)).unwrap();
        let rock = id_of(&doc, "Rock");
        move_to(&mut doc, rock, [20.0, 3.0, 20.0]);
        assert!(doc.close_cell((0, 0)));
        assert_eq!(doc.entities.len(), 1, "the cell's things left");
        assert_eq!(doc.world().unwrap().pending_cells(), vec![(0, 0)]);
        assert!(doc.dirty());
        // Reopening shows the change, not the file.
        doc.open_cell((0, 0)).unwrap();
        let rock = id_of(&doc, "Rock");
        let at = doc.entities[doc.index_of(rock).unwrap()]
            .data
            .transform
            .unwrap();
        assert_eq!(at.position, [20.0, 3.0, 20.0]);
        doc.close_cell((0, 0));
        doc.save(None).unwrap();
        let cell = read(&dir.join("w/0_0.cell.ron"));
        assert!(cell.contains("20.0") && cell.contains("Rock"), "{cell}");
        let main = read(&dir.join("main.scene.ron"));
        assert!(!main.contains("Rock"), "cells stay out of the main scene");
        assert_eq!(doc.world().unwrap().pending_cells(), Vec::<Cell>::new());
        assert!(!doc.dirty());
    }

    #[test]
    fn an_untouched_cell_is_not_rewritten() {
        let (mut doc, dir) = world_doc("untouched");
        let before = read(&dir.join("w/0_0.cell.ron"));
        doc.open_cell((0, 0)).unwrap();
        doc.close_cell((0, 0));
        assert_eq!(doc.world().unwrap().pending_cells(), Vec::<Cell>::new());
        doc.open_cell((0, 0)).unwrap();
        doc.add_entity_named("Marker"); // a change to the main scene
        let marker = id_of(&doc, "Marker");
        move_to(&mut doc, marker, [-500.0, 0.0, 0.0]);
        doc.save(None).unwrap();
        assert_eq!(read(&dir.join("w/0_0.cell.ron")), before);
        assert!(read(&dir.join("main.scene.ron")).contains("Marker"));
    }

    #[test]
    fn opening_and_closing_cells_undo() {
        let (mut doc, _dir) = world_doc("undo");
        doc.open_cell((0, 0)).unwrap();
        assert_eq!(doc.entities.len(), 2);
        assert!(doc.undo());
        assert_eq!(doc.entities.len(), 1);
        assert!(doc.world().unwrap().open.is_empty());
        assert!(doc.redo());
        assert_eq!(doc.entities.len(), 2);
        assert!(doc.world().unwrap().open.contains(&(0, 0)));
        let rock = id_of(&doc, "Rock");
        move_to(&mut doc, rock, [30.0, 0.0, 30.0]);
        doc.close_cell((0, 0));
        assert!(doc.undo());
        assert_eq!(doc.owner_of(rock), Some(Owner::Cell((0, 0))));
        assert_eq!(doc.world().unwrap().pending_cells(), Vec::<Cell>::new());
    }

    #[test]
    fn things_follow_their_position_into_cells() {
        let (mut doc, dir) = world_doc("follow");
        doc.open_cell((0, 0)).unwrap();
        let rock = id_of(&doc, "Rock");
        // New things join the open cell under them, else the main scene.
        let i = doc.add_entity_named("Tree");
        let tree = doc.entities[i].id;
        move_to(&mut doc, tree, [40.0, 0.0, 40.0]);
        assert_eq!(doc.owner_of(tree), Some(Owner::Cell((0, 0))));
        move_to(&mut doc, tree, [-40.0, 0.0, 40.0]);
        assert_eq!(doc.owner_of(tree), Some(Owner::Main));
        // A cell's thing dragged into the closed neighbour moves there on
        // saving, which opens it.
        move_to(&mut doc, rock, [140.0, 0.0, 10.0]);
        assert_eq!(doc.owner_of(rock), Some(Owner::Cell((0, 0))));
        doc.save(None).unwrap();
        assert_eq!(doc.owner_of(rock), Some(Owner::Cell((1, 0))));
        assert!(doc.world().unwrap().open.contains(&(1, 0)));
        assert!(read(&dir.join("w/1_0.cell.ron")).contains("Rock"));
        assert!(!read(&dir.join("w/0_0.cell.ron")).contains("Rock"));
        assert!(read(&dir.join("main.scene.ron")).contains("Tree"));
        // Main-scene things move in by hand, and back.
        assert_eq!(doc.move_to_world(&[tree]), 1);
        assert!(doc.world().unwrap().has_cell((-1, 0)), "a cell was added");
        assert_eq!(doc.owner_of(tree), Some(Owner::Cell((-1, 0))));
        assert_eq!(doc.move_to_main(&[tree]), 1);
        assert_eq!(doc.owner_of(tree), Some(Owner::Main));
        // The streamer always stays.
        assert_eq!(doc.move_to_world(&[id_of(&doc, "World")]), 0);
    }

    fn ground(doc: &Document, cell: Cell) -> (automata_scene::Terrain, Vec3) {
        let e = doc
            .entities
            .iter()
            .find(|e| e.name() == format!("Ground {} {}", cell.0, cell.1))
            .unwrap();
        (
            e.data.terrain.clone().unwrap(),
            Vec3::from(e.data.transform.unwrap().position),
        )
    }

    #[test]
    fn a_new_cells_ground_meets_its_neighbours_and_brushes_cross_the_seam() {
        let dir = folder("ground");
        let mut doc = Document::new();
        doc.save(Some(&dir.join("land.scene.ron"))).unwrap();
        let name = doc.make_world().unwrap();
        assert_eq!(name, "land.world.ron");
        assert!(dir.join(&name).is_file());
        assert!(doc.world().is_some());
        doc.add_cell((0, 0), true).unwrap();
        // A hill on (0,0)'s east edge.
        let id = id_of(&doc, "Ground 0 0");
        doc.modify(id, false, |d| {
            if let Some(t) = &mut d.terrain {
                t.set_heights_with(|x, z| (x + z * 0.5).max(0.0) * 0.1);
            }
        });
        doc.add_cell((1, 0), true).unwrap();
        let (a, pa) = ground(&doc, (0, 0));
        let (b, pb) = ground(&doc, (1, 0));
        assert!((pb.x - pa.x - 128.0).abs() < 1e-4);
        for z in [-60.0, -20.0, 0.0, 33.0, 60.0] {
            let ha = a.height_at(64.0, z);
            let hb = b.height_at(-64.0, z);
            assert!((ha - hb).abs() < 1e-3, "seam at z={z}: {ha} vs {hb}");
        }
        assert!(a.height_at(64.0, 60.0) > 1.0, "the hill reached the edge");
        // Raising across the seam changes both, and they still meet.
        let before = b.height_at(-60.0, -40.0);
        // On the seam, in world space (cell (0,0) spans 0..128).
        let at = [pa.x + 64.0, 0.0, pa.z - 40.0];
        assert!(doc.brush(id, BrushTool::Raise, at, [0.0, 1.0, 0.0], 8.0, 1.0, at));
        let (a, _) = ground(&doc, (0, 0));
        let (b, _) = ground(&doc, (1, 0));
        assert!(
            b.height_at(-60.0, -40.0) > before,
            "the neighbour was raised"
        );
        for z in [-46.0, -40.0, -35.0] {
            let (ha, hb) = (a.height_at(64.0, z), b.height_at(-64.0, z));
            assert!((ha - hb).abs() < 1e-3, "seam at z={z}: {ha} vs {hb}");
        }
        // Saved as cells, not in the main scene.
        doc.save(None).unwrap();
        assert!(read(&dir.join("land/0_0.cell.ron")).contains("Ground 0 0"));
        assert!(read(&dir.join("land/1_0.cell.ron")).contains("Ground 1 0"));
        assert!(!read(&dir.join("land.scene.ron")).contains("Ground"));
        let file = WorldFile::from_ron(&read(&dir.join("land.world.ron"))).unwrap();
        assert_eq!(file.cells, vec![(0, 0), (1, 0)]);
        // Undo takes the second cell off again.
        assert!(doc.undo());
        assert!(doc.undo());
        assert!(!doc.world().unwrap().has_cell((1, 0)));
    }

    #[test]
    fn settings_and_the_unsaved_world_for_play() {
        let (mut doc, _dir) = world_doc("settings");
        let mut s = WorldSettings::of(&doc.world().unwrap().file);
        s.cell_size = 64.0; // cells exist: stays
        s.far_distance = 2000.0;
        assert!(doc.set_world_settings(s));
        let w = doc.world().unwrap();
        assert!((w.file.cell_size - 128.0).abs() < 1e-6);
        assert!((w.file.far_distance - 2000.0).abs() < 1e-6);
        doc.open_cell((0, 0)).unwrap();
        let rock = id_of(&doc, "Rock");
        move_to(&mut doc, rock, [50.0, 0.0, 50.0]);
        let unsaved = doc.world_unsaved().unwrap();
        assert_eq!(unsaved.path, "w.world.ron");
        assert!((unsaved.file.far_distance - 2000.0).abs() < 1e-6);
        assert!(unsaved.cells[&(0, 0)].contains("50.0"));
        // Play copies the main scene only; it streams the cells.
        assert!(doc.play_copy().entities.iter().all(|e| e.name() != "Rock"));
    }
}
