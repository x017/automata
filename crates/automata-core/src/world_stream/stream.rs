//! One streaming world: which cells are loading, loaded and showing as
//! stand-ins, and what they remember.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use automata_scene::{Entity, GlobalTransform, Hidden, SceneWorld, Terrain, Transform};
use glam::{Quat, Vec3};

use crate::scene_file::{
    spawn_entity, Attributes, EntityData, MeshVisualData, PrimitiveData, SceneFile, TransformData,
};

use super::loader::{Done, Job, Loader};
use super::{
    cell_set, Cell, CellMember, CellMemory, EntityChange, FarStandIn, WorldFile, WorldMemory,
};

/// The most cell reads waiting on the loader at once.
const IN_FLIGHT: usize = 2;
/// How often (frames) loaded cells' changes are noted down.
const NOTE_EVERY: u64 = 15;

/// A cell's progress.
#[derive(Debug)]
enum Slot {
    /// Asked of the loader; `wanted` goes false when it's no longer needed.
    Requested { wanted: bool },
    /// Read and waiting to spawn (or spawning: `spawned` so far).
    Spawning {
        scene: Arc<SceneFile>,
        spawned: Vec<Option<Entity>>,
    },
    /// In the world.
    Loaded {
        scene: Arc<SceneFile>,
        spawned: Vec<Option<Entity>>,
    },
    /// It couldn't be read (not asked again this run).
    Failed,
}

/// A cell's far stand-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StandIn {
    /// Its model is loading.
    Loading,
    /// Its model is ready; shown as `entity` when there is one.
    Ready(Option<Entity>),
    /// There's no baked stand-in (or it failed).
    Missing,
}

/// How a streaming world is doing.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamStatus {
    /// The world file, as the streamer names it.
    pub file: String,
    /// The side of a cell (metres).
    pub cell_size: f32,
    /// The cells in the world now.
    pub loaded: Vec<Cell>,
    /// Cells being read or spawned.
    pub pending: usize,
    /// Every cell within load distance of the focus is in.
    pub ready: bool,
    /// Cells that finished loading this frame.
    pub just_loaded: Vec<Cell>,
    /// Cells unloaded this frame.
    pub just_unloaded: Vec<Cell>,
    /// Where cells load around.
    pub focus: Vec3,
    /// Stand-ins showing.
    pub stand_ins: usize,
}

/// A world streaming around a focus (see the [module docs](super)).
#[derive(Debug)]
pub struct WorldStream {
    path: String,
    file: WorldFile,
    exists: BTreeSet<Cell>,
    loader: Loader,
    cells: BTreeMap<Cell, Slot>,
    stand_ins: BTreeMap<Cell, StandIn>,
    memory: WorldMemory,
    focus: Vec3,
    frame: u64,
    just_loaded: Vec<Cell>,
    just_unloaded: Vec<Cell>,
    problems: Vec<String>,
    told_missing_far: bool,
    /// Cells' scene text used in place of their files.
    overrides: BTreeMap<Cell, String>,
}

impl WorldStream {
    /// Opens the world file at `path` (relative to the asset root).
    ///
    /// # Errors
    /// The file can't be read or parsed.
    pub fn open(path: &str) -> Result<Self, String> {
        Ok(Self::with_file(path, WorldFile::load(path)?))
    }

    /// Streams `file`, named `path` (its cells are found next to that).
    #[must_use]
    pub fn with_file(path: &str, file: WorldFile) -> Self {
        Self {
            path: path.to_string(),
            exists: cell_set(&file),
            file,
            loader: Loader::new(),
            cells: BTreeMap::new(),
            stand_ins: BTreeMap::new(),
            memory: WorldMemory {
                world: path.to_string(),
                cells: BTreeMap::new(),
            },
            focus: Vec3::ZERO,
            frame: 0,
            just_loaded: Vec::new(),
            just_unloaded: Vec::new(),
            problems: Vec::new(),
            told_missing_far: false,
            overrides: BTreeMap::new(),
        }
    }

    /// Uses these scene texts in place of the cells' files (an editor
    /// playing cells it hasn't saved). Cells already loaded stay as they
    /// are.
    pub fn set_overrides(&mut self, cells: BTreeMap<Cell, String>) {
        self.exists.extend(cells.keys().copied());
        self.overrides = cells;
    }

    /// The world file, as named.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The world file's settings.
    #[must_use]
    pub fn file(&self) -> &WorldFile {
        &self.file
    }

    /// Problems since the last call (a cell that won't read), for the log.
    pub fn take_problems(&mut self) -> Vec<String> {
        std::mem::take(&mut self.problems)
    }

    /// Whether `cell` is fully in the world.
    #[must_use]
    pub fn is_loaded(&self, cell: Cell) -> bool {
        matches!(self.cells.get(&cell), Some(Slot::Loaded { .. }))
    }

    /// The entities `cell` spawned that are still there (empty when it
    /// isn't loaded).
    #[must_use]
    pub fn cell_entities(&self, world: &SceneWorld, cell: Cell) -> Vec<Entity> {
        match self.cells.get(&cell) {
            Some(Slot::Loaded { spawned, .. } | Slot::Spawning { spawned, .. }) => spawned
                .iter()
                .flatten()
                .copied()
                .filter(|e| world.contains(*e))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// How it's doing.
    #[must_use]
    pub fn status(&self) -> StreamStatus {
        let load_at = self.file.load_at();
        let loaded: Vec<Cell> = self
            .cells
            .iter()
            .filter(|(_, s)| matches!(s, Slot::Loaded { .. }))
            .map(|(c, _)| *c)
            .collect();
        let pending = self
            .cells
            .values()
            .filter(|s| matches!(s, Slot::Requested { wanted: true } | Slot::Spawning { .. }))
            .count();
        let ready = self
            .exists
            .iter()
            .filter(|c| self.file.distance_to(**c, self.focus) <= load_at)
            .all(|c| matches!(self.cells.get(c), Some(Slot::Loaded { .. } | Slot::Failed)));
        StreamStatus {
            file: self.path.clone(),
            cell_size: self.file.cell_size,
            loaded,
            pending,
            ready,
            just_loaded: self.just_loaded.clone(),
            just_unloaded: self.just_unloaded.clone(),
            focus: self.focus,
            stand_ins: self
                .stand_ins
                .values()
                .filter(|s| matches!(s, StandIn::Ready(Some(_))))
                .count(),
        }
    }

    /// One frame: takes what the loader finished, unloads cells left
    /// behind, asks for the ones coming near, spawns within the budget,
    /// and shows or hides stand-ins.
    pub fn step(&mut self, world: &mut SceneWorld, focus: Vec3) {
        self.frame += 1;
        self.focus = focus;
        self.just_loaded.clear();
        self.just_unloaded.clear();
        self.receive();
        self.unload_far(world);
        self.request_near();
        self.spawn_within_budget(world);
        self.update_stand_ins(world);
        if self.frame % NOTE_EVERY == 0 {
            self.note_loaded(world);
        }
    }

    fn receive(&mut self) {
        for done in self.loader.finished() {
            match done {
                Done::Cell(cell, result) => {
                    let wanted = matches!(
                        self.cells.get(&cell),
                        Some(Slot::Requested { wanted: true })
                    );
                    match (result, wanted) {
                        (Ok(scene), true) => {
                            self.cells.insert(
                                cell,
                                Slot::Spawning {
                                    scene: Arc::new(scene),
                                    spawned: Vec::new(),
                                },
                            );
                        }
                        (Err(e), true) => {
                            self.problems.push(e);
                            self.cells.insert(cell, Slot::Failed);
                        }
                        // Not wanted any more: forget it.
                        (_, false) => {
                            if matches!(self.cells.get(&cell), Some(Slot::Requested { .. })) {
                                self.cells.remove(&cell);
                            }
                        }
                    }
                }
                Done::Far(cell, result) => {
                    let state = match result {
                        Ok(true) => StandIn::Ready(None),
                        Ok(false) => {
                            if !self.told_missing_far {
                                self.told_missing_far = true;
                                self.problems.push(format!(
                                    "{}: no far stand-ins baked (e.g. {}); bake them with \
                                     `automata world bake {}`",
                                    self.path,
                                    self.file.far_mesh(&self.path, cell),
                                    self.path
                                ));
                            }
                            StandIn::Missing
                        }
                        Err(e) => {
                            self.problems.push(e);
                            StandIn::Missing
                        }
                    };
                    if self.stand_ins.get(&cell) == Some(&StandIn::Loading) {
                        self.stand_ins.insert(cell, state);
                    }
                }
            }
        }
    }

    fn unload_far(&mut self, world: &mut SceneWorld) {
        let unload_at = self.file.unload_at();
        let leaving: Vec<Cell> = self
            .cells
            .keys()
            .copied()
            .filter(|c| self.file.distance_to(*c, self.focus) > unload_at)
            .collect();
        for cell in leaving {
            match self.cells.get_mut(&cell) {
                Some(Slot::Requested { wanted }) => *wanted = false,
                Some(Slot::Spawning { .. } | Slot::Loaded { .. }) => {
                    self.unload(world, cell);
                }
                Some(Slot::Failed) | None => {}
            }
        }
    }

    fn request_near(&mut self) {
        let load_at = self.file.load_at();
        let mut near: Vec<(f32, Cell)> = self
            .exists
            .iter()
            .map(|c| (self.file.distance_to(*c, self.focus), *c))
            .filter(|(d, _)| *d <= load_at)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut in_flight = self
            .cells
            .values()
            .filter(|s| matches!(s, Slot::Requested { .. }))
            .count();
        for (_, cell) in near {
            match self.cells.get_mut(&cell) {
                // Coming back before the loader answered: wanted again.
                Some(Slot::Requested { wanted }) => *wanted = true,
                None if in_flight < IN_FLIGHT => {
                    in_flight += 1;
                    self.cells.insert(cell, Slot::Requested { wanted: true });
                    self.loader.send(Job::Cell(
                        cell,
                        self.file.cell_scene(&self.path, cell),
                        self.overrides.get(&cell).cloned(),
                    ));
                }
                Some(_) | None => {}
            }
        }
    }

    fn spawn_within_budget(&mut self, world: &mut SceneWorld) {
        let budget = Duration::from_secs_f32(self.file.spawn_budget_ms.max(0.1) / 1000.0);
        let start = Instant::now();
        let mut order: Vec<(f32, Cell)> = self
            .cells
            .iter()
            .filter(|(_, s)| matches!(s, Slot::Spawning { .. }))
            .map(|(c, _)| (self.file.distance_to(*c, self.focus), *c))
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (_, cell) in order {
            if start.elapsed() >= budget {
                break;
            }
            let Some(Slot::Spawning { scene, mut spawned }) = self.cells.remove(&cell) else {
                continue;
            };
            let memory = self.memory.cells.get(&cell).cloned().unwrap_or_default();
            // At least one entity a frame, so a slow machine still gets there.
            let mut first = true;
            while spawned.len() < scene.entities.len() && (first || start.elapsed() < budget) {
                first = false;
                let index = spawned.len();
                spawned.push(spawn_from_memory(
                    world,
                    cell,
                    index,
                    &scene.entities[index],
                    &memory,
                ));
            }
            if spawned.len() < scene.entities.len() {
                self.cells.insert(cell, Slot::Spawning { scene, spawned });
                break;
            }
            self.finish_cell(world, cell, &spawned);
            self.cells.insert(cell, Slot::Loaded { scene, spawned });
            self.just_loaded.push(cell);
        }
    }

    /// A cell's last entity is in: blocks baked, attachments placed, its
    /// terrain joined to the neighbours', and its stand-in hidden.
    fn finish_cell(&mut self, world: &mut SceneWorld, cell: Cell, spawned: &[Option<Entity>]) {
        automata_scene::bake_blocks(world);
        automata_scene::attach_to_bones(world);
        let mine: Vec<Entity> = spawned
            .iter()
            .flatten()
            .copied()
            .filter(|e| world.get::<&Terrain>(*e).is_ok())
            .collect();
        if !mine.is_empty() {
            let (x, z) = cell;
            for neighbour in [(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)] {
                let Some(Slot::Loaded {
                    spawned: theirs, ..
                }) = self.cells.get(&neighbour)
                else {
                    continue;
                };
                let theirs: Vec<Entity> = theirs
                    .iter()
                    .flatten()
                    .copied()
                    .filter(|e| world.get::<&Terrain>(*e).is_ok())
                    .collect();
                for &a in &mine {
                    for &b in &theirs {
                        stitch_pair(world, a, b);
                    }
                }
            }
        }
        self.hide_stand_in(world, cell);
    }

    fn unload(&mut self, world: &mut SceneWorld, cell: Cell) {
        let Some(slot) = self.cells.remove(&cell) else {
            return;
        };
        if let Slot::Spawning { scene, spawned } | Slot::Loaded { scene, spawned } = slot {
            let memory = self.capture(world, cell, &scene, &spawned);
            self.remember(cell, memory);
            for e in spawned.into_iter().flatten() {
                let _ = world.despawn(e);
            }
            self.just_unloaded.push(cell);
        }
    }

    fn remember(&mut self, cell: Cell, memory: CellMemory) {
        if memory.is_empty() {
            self.memory.cells.remove(&cell);
        } else {
            self.memory.cells.insert(cell, memory);
        }
    }

    /// What changed in a loaded (or loading) cell: entities gone, moved,
    /// shown or hidden, or with other attributes. Entities not spawned yet
    /// (or skipped as gone) keep what was remembered.
    fn capture(
        &self,
        world: &SceneWorld,
        cell: Cell,
        scene: &SceneFile,
        spawned: &[Option<Entity>],
    ) -> CellMemory {
        let before = self.memory.cells.get(&cell);
        let mut out = CellMemory::default();
        for (index, data) in scene.entities.iter().enumerate() {
            let key = u32::try_from(index).unwrap_or(u32::MAX);
            let name = data.name.clone().unwrap_or_default();
            match spawned.get(index) {
                Some(Some(e)) if world.contains(*e) => {
                    if let Some(change) = entity_change(world, *e, data) {
                        out.changed.insert(key, change);
                    }
                }
                Some(Some(_)) => {
                    out.removed.insert(key, name);
                }
                // Skipped (gone before) or not spawned yet: as before.
                _ => {
                    if let Some(before) = before {
                        if let Some(n) = before.removed.get(&key) {
                            out.removed.insert(key, n.clone());
                        }
                        if let Some(c) = before.changed.get(&key) {
                            out.changed.insert(key, c.clone());
                        }
                    }
                }
            }
        }
        out
    }

    /// Notes down the loaded cells' changes (so they're kept even if the
    /// scene is swapped out from under the stream).
    fn note_loaded(&mut self, world: &SceneWorld) {
        let notes: Vec<(Cell, CellMemory)> = self
            .cells
            .iter()
            .filter_map(|(cell, slot)| match slot {
                Slot::Loaded { scene, spawned } | Slot::Spawning { scene, spawned } => {
                    Some((*cell, self.capture(world, *cell, scene, spawned)))
                }
                _ => None,
            })
            .collect();
        for (cell, memory) in notes {
            self.remember(cell, memory);
        }
    }

    /// The memory with the loaded cells' changes up to now.
    #[must_use]
    pub fn live_memory(&self, world: &SceneWorld) -> WorldMemory {
        let mut memory = self.memory.clone();
        for (cell, slot) in &self.cells {
            if let Slot::Loaded { scene, spawned } | Slot::Spawning { scene, spawned } = slot {
                let m = self.capture(world, *cell, scene, spawned);
                if m.is_empty() {
                    memory.cells.remove(cell);
                } else {
                    memory.cells.insert(*cell, m);
                }
            }
        }
        memory
    }

    /// Replaces the memory before anything loaded with it.
    pub(crate) fn set_memory_quietly(&mut self, memory: WorldMemory) {
        self.memory = memory;
        self.memory.world.clone_from(&self.path);
    }

    /// Replaces the memory; loaded cells load again with it.
    pub fn set_memory(&mut self, world: &mut SceneWorld, memory: WorldMemory) {
        self.memory = memory;
        self.memory.world.clone_from(&self.path);
        let cells: Vec<Cell> = self.cells.keys().copied().collect();
        for cell in cells {
            if let Some(Slot::Spawning { scene, spawned } | Slot::Loaded { scene, spawned }) =
                self.cells.remove(&cell)
            {
                for e in spawned.into_iter().flatten() {
                    let _ = world.despawn(e);
                }
                self.show_stand_in_if_ready(world, cell);
                self.cells.insert(
                    cell,
                    Slot::Spawning {
                        scene,
                        spawned: Vec::new(),
                    },
                );
            }
        }
    }

    /// Unloads every cell and stand-in; returns the memory.
    pub fn unload_all(&mut self, world: &mut SceneWorld) -> WorldMemory {
        let cells: Vec<Cell> = self.cells.keys().copied().collect();
        for cell in cells {
            self.unload(world, cell);
        }
        for (_, state) in std::mem::take(&mut self.stand_ins) {
            if let StandIn::Ready(Some(e)) = state {
                let _ = world.despawn(e);
            }
        }
        self.memory.clone()
    }

    /// Drops every cell without touching the world (it was replaced, and
    /// the cells went with it); returns the memory as last noted.
    pub fn forget_entities(&mut self) -> WorldMemory {
        self.cells.clear();
        self.stand_ins.clear();
        self.memory.clone()
    }

    fn update_stand_ins(&mut self, world: &mut SceneWorld) {
        let far_at = self.file.far_distance;
        if far_at <= 0.0 {
            return;
        }
        let forget_at = far_at * 1.25;
        let near: Vec<Cell> = self
            .exists
            .iter()
            .copied()
            .filter(|c| self.file.distance_to(*c, self.focus) <= far_at)
            .collect();
        for cell in near {
            if self.is_loaded(cell) {
                continue;
            }
            match self.stand_ins.get(&cell) {
                None => {
                    self.stand_ins.insert(cell, StandIn::Loading);
                    self.loader
                        .send(Job::Far(cell, self.file.far_mesh(&self.path, cell)));
                }
                Some(StandIn::Ready(None)) => self.show_stand_in_if_ready(world, cell),
                _ => {}
            }
        }
        // Past the far distance: hide; well past it: forget.
        let shown: Vec<(Cell, StandIn)> = self.stand_ins.iter().map(|(c, s)| (*c, *s)).collect();
        for (cell, state) in shown {
            let d = self.file.distance_to(cell, self.focus);
            if d > far_at {
                if let StandIn::Ready(Some(e)) = state {
                    let _ = world.despawn(e);
                    self.stand_ins.insert(cell, StandIn::Ready(None));
                }
            }
            if d > forget_at && state != StandIn::Loading {
                self.stand_ins.remove(&cell);
            }
        }
    }

    fn show_stand_in_if_ready(&mut self, world: &mut SceneWorld, cell: Cell) {
        if self.stand_ins.get(&cell) != Some(&StandIn::Ready(None)) {
            return;
        }
        if self.file.distance_to(cell, self.focus) > self.file.far_distance {
            return;
        }
        let data = EntityData {
            name: Some(format!("Far {},{}", cell.0, cell.1)),
            transform: Some(TransformData::default()),
            mesh_visual: Some(MeshVisualData {
                primitive: PrimitiveData::Model {
                    path: self.file.far_mesh(&self.path, cell),
                },
                color: [1.0; 4],
                surface: automata_scene::Surface::default(),
                draw_distance: 0.0,
                material: String::new(),
                parts: Vec::new(),
            }),
            ..EntityData::default()
        };
        let e = spawn_entity(world, &data);
        let _ = world.insert_one(e, FarStandIn(cell));
        self.stand_ins.insert(cell, StandIn::Ready(Some(e)));
    }

    fn hide_stand_in(&mut self, world: &mut SceneWorld, cell: Cell) {
        if let Some(StandIn::Ready(Some(e))) = self.stand_ins.get(&cell).copied() {
            let _ = world.despawn(e);
            self.stand_ins.insert(cell, StandIn::Ready(None));
        }
    }
}

/// Spawns entity `index` of a cell as the memory has it: not at all when
/// it's gone; moved, shown or hidden and with its attributes when it
/// changed.
fn spawn_from_memory(
    world: &mut SceneWorld,
    cell: Cell,
    index: usize,
    data: &EntityData,
    memory: &CellMemory,
) -> Option<Entity> {
    let key = u32::try_from(index).unwrap_or(u32::MAX);
    let name = data.name.as_deref().unwrap_or("");
    if memory.removed.get(&key).is_some_and(|n| n == name) {
        return None;
    }
    let entity = match memory.changed.get(&key).filter(|c| c.name == name) {
        Some(change) => {
            let mut data = data.clone();
            if let Some(t) = change.transform {
                data.transform = Some(t);
            }
            if let Some(a) = &change.attributes {
                data.attributes.clone_from(a);
            }
            if let Some(h) = change.hidden {
                data.hidden = h;
            }
            spawn_entity(world, &data)
        }
        None => spawn_entity(world, data),
    };
    let _ = world.insert_one(entity, CellMember { cell, index: key });
    Some(entity)
}

/// How a live entity differs from its file record, if at all.
fn entity_change(world: &SceneWorld, e: Entity, data: &EntityData) -> Option<EntityChange> {
    let mut change = EntityChange {
        name: data.name.clone().unwrap_or_default(),
        ..EntityChange::default()
    };
    let mut any = false;
    if let Ok(t) = world.get::<&Transform>(e) {
        let file = data.transform.map(Transform::from).unwrap_or_default();
        if moved(&t, &file) {
            change.transform = Some(TransformData::from(*t));
            any = true;
        }
    }
    let attributes = world
        .get::<&Attributes>(e)
        .map(|a| a.0.clone())
        .unwrap_or_default();
    if attributes != data.attributes {
        change.attributes = Some(attributes);
        any = true;
    }
    let hidden = world.get::<&Hidden>(e).is_ok();
    if hidden != data.hidden {
        change.hidden = Some(hidden);
        any = true;
    }
    any.then_some(change)
}

/// Whether `now` is noticeably away from `file` (a millimetre, a tenth of
/// a degree, or a thousandth of the scale).
fn moved(now: &Transform, file: &Transform) -> bool {
    let turned = |a: Quat, b: Quat| a.dot(b).abs() < (0.000_9_f32).cos();
    now.position.distance(file.position) > 1e-3
        || turned(now.rotation, file.rotation)
        || (now.scale - file.scale).abs().max_element() > 1e-3
}

/// Joins two neighbouring cells' terrains: the one just loaded (`new`)
/// takes the shown one's edge; both learn each other's heights past it.
fn stitch_pair(world: &mut SceneWorld, new: Entity, shown: Entity) {
    let at = |world: &SceneWorld, e: Entity| -> Option<(Terrain, Vec3)> {
        let terrain: Terrain = (*world.get::<&Terrain>(e).ok()?).clone();
        let g = world.get::<&GlobalTransform>(e).ok()?;
        let (scale, rotation, position) = g.0.to_scale_rotation_translation();
        let plain = (scale - Vec3::ONE).abs().max_element() < 1e-4
            && rotation.angle_between(Quat::IDENTITY) < 1e-4;
        plain.then_some((terrain, position))
    };
    let (Some((mut a, pa)), Some((mut b, pb))) = (at(world, new), at(world, shown)) else {
        return;
    };
    if a.stitch(pa, &b, pb, true).is_none() {
        return;
    }
    b.stitch(pb, &a, pa, false);
    if let Ok(mut t) = world.get::<&mut Terrain>(new) {
        *t = a;
    }
    if let Ok(mut t) = world.get::<&mut Terrain>(shown) {
        *t = b;
    }
}
