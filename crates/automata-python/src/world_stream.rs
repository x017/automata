//! Big worlds streamed in cells: the `at.WorldStreamer` component, world
//! files (`at.WorldFile`), baking far stand-ins (`at.bake_world`), and
//! `ctx.world` in the update callback.
//!
//! ```python
//! world = at.WorldFile(cell_size=128, cells=[(x, z) for x in range(8) for z in range(8)])
//! world.save("land.world.ron")
//! for (x, z) in world.cells:
//!     cell_scene(x, z).save(world.cell_scene("land.world.ron", (x, z)))
//! at.bake_world("land.world.ron")
//! scene.add(at.Entity("World").add(at.WorldStreamer("land.world.ron")))
//! ```

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use automata_core::world_stream::{bake, Focus, StreamStatus, Streaming, WorldFile};
use automata_core::WorldStreamer;
use automata_scene::{Entity, SceneWorld};
use glam::Vec3;
use pyo3::exceptions::{PyIOError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};

/// Streams a big world around the camera: a grid of cells, each its own
/// scene file, listed in a world file (`.world.ron`). Cells near the
/// camera (or the entity named `focus`) load in the background as it
/// comes near and unload behind it; their terrains join at the edges;
/// far cells show baked stand-ins (`at.bake_world`). What the player
/// changes in a cell (an entity moved, destroyed, hidden, or with other
/// attributes) is kept when it unloads, and in saves: a script's
/// `ctx.world.save()` puts it in `ctx.save`; a game callback's
/// `ctx.world.request_save()` hands it over the next frame. Put it on one entity of the main scene, the one
/// with the player, the camera and the sky.
#[pyclass(name = "WorldStreamer", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyWorldStreamer {
    pub(crate) inner: WorldStreamer,
}

#[pymethods]
impl PyWorldStreamer {
    #[new]
    #[pyo3(signature = (file, focus=String::new()))]
    fn new(file: &str, focus: String) -> PyResult<Self> {
        if file.trim().is_empty() {
            return Err(PyValueError::new_err("a WorldStreamer needs a world file"));
        }
        Ok(Self {
            inner: WorldStreamer {
                file: file.replace('\\', "/"),
                focus,
            },
        })
    }

    /// The world file (`.world.ron`), relative to the scene's folder.
    #[getter]
    fn file(&self) -> String {
        self.inner.file.clone()
    }

    /// The entity cells load around, by name (``""``: the camera).
    #[getter]
    fn focus(&self) -> String {
        self.inner.focus.clone()
    }

    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other
            .cast::<Self>()
            .is_ok_and(|o| o.get().inner == self.inner)
    }

    fn __repr__(&self) -> String {
        format!(
            "WorldStreamer({:?}, focus={:?})",
            self.inner.file, self.inner.focus
        )
    }
}

impl PyWorldStreamer {
    /// Wraps a streamer.
    #[must_use]
    pub fn from_inner(inner: WorldStreamer) -> Self {
        Self { inner }
    }
}

/// A world file (`.world.ron`): the grid of cells a big world is made of
/// and how they stream. Cell ``(x, z)`` covers ``x * cell_size`` to
/// ``(x + 1) * cell_size`` along X (and the same along Z); its scene is
/// ``<folder>/<x>_<z>.cell.ron`` next to the world file (`folder`
/// defaults to the world file's name without ``.world.ron``). Entities in
/// cells are placed in world coordinates.
///
/// ``load_distance`` (0: 1.25 cells) is how near a cell's edge the focus
/// comes before it loads; ``unload_distance`` (0: half a cell more) when
/// it unloads; ``far_distance`` how far baked stand-ins show (0: none);
/// ``spawn_budget_ms`` how long a frame may spend placing a loaded cell's
/// entities.
#[pyclass(name = "WorldFile", module = "automata._core")]
#[derive(Debug, Clone)]
pub struct PyWorldFile {
    inner: WorldFile,
}

#[pymethods]
impl PyWorldFile {
    #[new]
    #[allow(clippy::needless_pass_by_value)]
    #[pyo3(signature = (cell_size=128.0, cells=Vec::new(), load_distance=0.0, unload_distance=0.0, far_distance=1000.0, spawn_budget_ms=2.0, folder=String::new()))]
    fn new(
        cell_size: f32,
        cells: Vec<(i32, i32)>,
        load_distance: f32,
        unload_distance: f32,
        far_distance: f32,
        spawn_budget_ms: f32,
        folder: String,
    ) -> PyResult<Self> {
        let inner = WorldFile {
            cell_size,
            cells,
            load_distance,
            unload_distance,
            far_distance,
            spawn_budget_ms,
            folder: folder.replace('\\', "/"),
            ..WorldFile::default()
        };
        let text = inner.to_ron().map_err(PyValueError::new_err)?;
        // The same checks as reading one.
        WorldFile::from_ron(&text).map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    /// Reads a world file.
    #[staticmethod]
    fn load(path: &str) -> PyResult<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| PyIOError::new_err(format!("{path}: {e}")))?;
        Ok(Self {
            inner: WorldFile::from_ron(&text).map_err(PyValueError::new_err)?,
        })
    }

    /// Writes it to `path` (making its folder if needed).
    fn save(&self, path: &str) -> PyResult<()> {
        let text = self.inner.to_ron().map_err(PyValueError::new_err)?;
        if let Some(parent) = Path::new(path)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent).map_err(|e| PyIOError::new_err(e.to_string()))?;
        }
        std::fs::write(path, text).map_err(|e| PyIOError::new_err(format!("{path}: {e}")))
    }

    /// The side of a cell, in metres.
    #[getter]
    fn cell_size(&self) -> f32 {
        self.inner.cell_size
    }

    /// The cells, as ``(x, z)`` pairs.
    #[getter]
    fn cells(&self) -> Vec<(i32, i32)> {
        self.inner.cells.clone()
    }

    /// How near a cell's edge the focus comes before it loads (metres).
    #[getter]
    fn load_distance(&self) -> f32 {
        self.inner.load_at()
    }

    /// How far from the focus loaded cells unload (metres).
    #[getter]
    fn unload_distance(&self) -> f32 {
        self.inner.unload_at()
    }

    /// How far baked stand-ins show (metres; 0: none).
    #[getter]
    fn far_distance(&self) -> f32 {
        self.inner.far_distance
    }

    /// The scene file of `cell` for a world file at `world_path`
    /// (relative paths stay relative).
    fn cell_scene(&self, world_path: &str, cell: (i32, i32)) -> String {
        self.inner.cell_scene(&world_path.replace('\\', "/"), cell)
    }

    /// The far stand-in model of `cell` for a world file at `world_path`.
    fn far_mesh(&self, world_path: &str, cell: (i32, i32)) -> String {
        self.inner.far_mesh(&world_path.replace('\\', "/"), cell)
    }

    /// The cell `point` is in.
    fn cell_at(&self, point: (f32, f32, f32)) -> (i32, i32) {
        self.inner.cell_at(Vec3::from(point))
    }

    /// A cell's corners in the XZ plane: ``((min_x, min_z), (max_x, max_z))``.
    fn cell_bounds(&self, cell: (i32, i32)) -> ((f32, f32), (f32, f32)) {
        let (a, b) = self.inner.cell_bounds(cell);
        ((a.x, a.y), (b.x, b.y))
    }

    /// The middle of a cell (at height 0).
    fn cell_centre(&self, cell: (i32, i32)) -> (f32, f32, f32) {
        self.inner.cell_centre(cell).into()
    }

    fn __repr__(&self) -> String {
        format!(
            "WorldFile(cell_size={}, {} cells)",
            self.inner.cell_size,
            self.inner.cells.len()
        )
    }
}

/// Bakes the far stand-ins of the world file at `path`: each cell's
/// terrain on a coarse grid and its big shapes simplified, written next
/// to the cell as ``<x>_<z>.far.obj``. Cells whose stand-in is newer than
/// the cell are skipped unless `force`. Returns a dict: ``written`` (the
/// stand-ins written), ``up_to_date`` (how many were skipped) and
/// ``problems``.
#[pyfunction]
#[pyo3(signature = (path, force=false))]
pub fn bake_world<'py>(py: Python<'py>, path: &str, force: bool) -> PyResult<Bound<'py, PyDict>> {
    let full = std::path::absolute(path).map_err(|e| PyIOError::new_err(e.to_string()))?;
    let folder = full.parent().map(Path::to_path_buf).unwrap_or_default();
    let name = full
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| PyValueError::new_err(format!("not a world file: {path}")))?
        .to_string();
    // Cells' models resolve against the world file's folder while baking.
    let before = automata_assets::root();
    automata_assets::set_root(Some(&folder));
    let report = bake::bake_world(&name, force);
    automata_assets::set_root(before.as_deref());
    let report = report.map_err(PyValueError::new_err)?;
    let out = PyDict::new(py);
    let written: Vec<String> = report
        .written
        .iter()
        .map(|w| folder.join(w).to_string_lossy().into_owned())
        .collect();
    out.set_item("written", written)?;
    out.set_item("up_to_date", report.up_to_date)?;
    out.set_item("problems", report.problems)?;
    Ok(out)
}

/// What `ctx.world` asked for, applied after the update callback.
#[derive(Debug, Clone, PartialEq)]
pub enum WorldOp {
    /// Load cells around an entity (by id bits) or a point; `None` goes
    /// back to the streamer's focus.
    Focus(Option<FocusAt>),
    /// Note every world's memory for the next frame (`ctx.world.save`).
    Save,
    /// Put back worlds' memories (RON text each).
    Load(Vec<String>),
    /// Forget every world's changes.
    Forget,
}

/// Where `ctx.world.focus_on` points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FocusAt {
    /// An entity, by its id bits.
    Entity(u64),
    /// A fixed point.
    Point(Vec3),
}

/// `ctx.world`'s requests, and the memory a save request got.
#[derive(Debug, Default)]
pub struct WorldQueue {
    /// This frame's requests.
    pub ops: Vec<WorldOp>,
    /// Every world's memory (world file, RON), noted after a frame that
    /// asked; handed to the next frame's `ctx.world.memory()`.
    pub memory: Option<Vec<(String, String)>>,
    /// Problems for the log.
    pub problems: Vec<String>,
}

/// Shared between `ctx.world` and the game loop.
pub type WorldQueues = Rc<RefCell<WorldQueue>>;

/// Carries out `ctx.world`'s requests on the game's streaming.
pub fn apply_world_commands(
    streaming: &mut Streaming,
    world: &mut SceneWorld,
    queue: &WorldQueues,
) {
    let ops = std::mem::take(&mut queue.borrow_mut().ops);
    for op in ops {
        match op {
            WorldOp::Focus(None) => streaming.set_focus(None),
            WorldOp::Focus(Some(FocusAt::Point(p))) => streaming.set_focus(Some(Focus::Point(p))),
            WorldOp::Focus(Some(FocusAt::Entity(bits))) => {
                streaming.set_focus(Entity::from_bits(bits).map(Focus::Entity));
            }
            WorldOp::Save => queue.borrow_mut().memory = Some(streaming.memories(world)),
            WorldOp::Load(texts) => {
                for text in texts {
                    if let Err(e) = streaming.set_memory(world, &text) {
                        tracing::warn!("ctx.world.load: {e}");
                        queue
                            .borrow_mut()
                            .problems
                            .push(format!("ctx.world.load: {e}"));
                    }
                }
            }
            WorldOp::Forget => streaming.forget(world),
        }
    }
}

/// `ctx.world`: the big world streaming (if the scene has a World
/// Streamer): which cells are in, where they load around, and its memory
/// for saves.
#[pyclass(name = "FrameWorld", module = "automata._core", unsendable)]
#[derive(Debug, Clone)]
pub struct PyFrameWorld {
    status: Option<StreamStatus>,
    memory: Option<Vec<(String, String)>>,
    queue: WorldQueues,
}

impl PyFrameWorld {
    /// The view of `streaming` for this frame (taking the memory a save
    /// asked for last frame).
    pub fn for_frame(streaming: &Streaming, queue: WorldQueues) -> Self {
        let memory = queue.borrow_mut().memory.take();
        Self {
            status: streaming.status(),
            memory,
            queue,
        }
    }

    /// No world, and requests go nowhere.
    pub fn empty() -> Self {
        Self {
            status: None,
            memory: None,
            queue: Rc::default(),
        }
    }

    fn cells(cells: &[(i32, i32)]) -> Vec<(i32, i32)> {
        cells.to_vec()
    }
}

#[pymethods]
impl PyFrameWorld {
    /// Whether a world is streaming.
    #[getter]
    fn active(&self) -> bool {
        self.status.is_some()
    }

    /// The world file streaming (``""``: none).
    #[getter]
    fn file(&self) -> String {
        self.status
            .as_ref()
            .map(|s| s.file.clone())
            .unwrap_or_default()
    }

    /// The side of a cell, in metres (0 with no world).
    #[getter]
    fn cell_size(&self) -> f32 {
        self.status.as_ref().map_or(0.0, |s| s.cell_size)
    }

    /// The cells in the world now, as ``(x, z)``.
    #[getter]
    fn loaded(&self) -> Vec<(i32, i32)> {
        self.status
            .as_ref()
            .map(|s| Self::cells(&s.loaded))
            .unwrap_or_default()
    }

    /// Whether every cell near the focus is in.
    #[getter]
    fn ready(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.ready)
    }

    /// Cells being read or placed.
    #[getter]
    fn pending(&self) -> usize {
        self.status.as_ref().map_or(0, |s| s.pending)
    }

    /// Cells that came in last frame.
    #[getter]
    fn just_loaded(&self) -> Vec<(i32, i32)> {
        self.status
            .as_ref()
            .map(|s| Self::cells(&s.just_loaded))
            .unwrap_or_default()
    }

    /// Cells that went last frame.
    #[getter]
    fn just_unloaded(&self) -> Vec<(i32, i32)> {
        self.status
            .as_ref()
            .map(|s| Self::cells(&s.just_unloaded))
            .unwrap_or_default()
    }

    /// Where cells load around.
    #[getter]
    fn focus(&self) -> (f32, f32, f32) {
        self.status
            .as_ref()
            .map_or((0.0, 0.0, 0.0), |s| s.focus.into())
    }

    /// Far stand-ins showing.
    #[getter]
    fn stand_ins(&self) -> usize {
        self.status.as_ref().map_or(0, |s| s.stand_ins)
    }

    /// Loads cells around `target` from the next frame: an entity id, a
    /// point ``(x, y, z)``, or None for the streamer's own focus.
    #[pyo3(signature = (target=None))]
    fn focus_on(&self, target: Option<&Bound<'_, PyAny>>) -> PyResult<()> {
        let at = match target.filter(|t| !t.is_none()) {
            None => None,
            Some(t) => {
                if let Ok(bits) = t.extract::<u64>() {
                    Some(FocusAt::Entity(bits))
                } else if let Ok(p) = t.extract::<(f32, f32, f32)>() {
                    Some(FocusAt::Point(Vec3::from(p)))
                } else {
                    return Err(pyo3::exceptions::PyTypeError::new_err(
                        "focus_on takes an entity id, an (x, y, z) point or None",
                    ));
                }
            }
        };
        self.queue.borrow_mut().ops.push(WorldOp::Focus(at));
        Ok(())
    }

    /// Asks for every world's memory: :meth:`memory` has it next frame.
    fn request_save(&self) {
        self.queue.borrow_mut().ops.push(WorldOp::Save);
    }

    /// The memory a save asked for last frame, a dict of world file →
    /// text, or None.
    fn memory<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyDict>>> {
        let Some(memory) = &self.memory else {
            return Ok(None);
        };
        let out = PyDict::new(py);
        for (file, text) in memory {
            out.set_item(file, text)?;
        }
        Ok(Some(out))
    }

    /// Puts back memories from :meth:`memory` (a dict of world file →
    /// text), after this frame.
    fn load(&self, memory: &Bound<'_, PyAny>) -> PyResult<()> {
        let texts: Vec<String> = if let Ok(d) = memory.cast::<PyDict>() {
            d.values().extract()?
        } else if let Ok(l) = memory.cast::<PyList>() {
            l.extract()?
        } else {
            return Err(pyo3::exceptions::PyTypeError::new_err(
                "load takes the dict memory() gave",
            ));
        };
        self.queue.borrow_mut().ops.push(WorldOp::Load(texts));
        Ok(())
    }

    /// Forgets every change the player made in every world, after this
    /// frame (a new game).
    fn forget(&self) {
        self.queue.borrow_mut().ops.push(WorldOp::Forget);
    }

    fn __repr__(&self) -> String {
        match &self.status {
            Some(s) => format!("FrameWorld({:?}, {} cells in)", s.file, s.loaded.len()),
            None => "FrameWorld(none)".to_string(),
        }
    }
}
