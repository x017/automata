//! The background half of streaming: reading and parsing cells, and
//! loading models into the shared cache, off the frame.
//!
//! Desktop and Android run the work on a thread of its own. Where there
//! are no threads (the web build), the same jobs run one a frame instead.

use std::path::PathBuf;

use crate::scene_file::{PrimitiveData, SceneFile};

use super::Cell;

/// Work for the loader.
#[derive(Debug, Clone)]
pub(crate) enum Job {
    /// Read, parse and prepare a cell's scene file (or, given, this text
    /// in its place: an editor's unsaved cell).
    Cell(Cell, String, Option<String>),
    /// Load a far stand-in model into the cache.
    Far(Cell, String),
}

/// What the loader finished.
#[derive(Debug)]
pub(crate) enum Done {
    /// A cell's scene, ready to spawn, or why it isn't.
    Cell(Cell, Result<SceneFile, String>),
    /// A stand-in: whether its model loaded (`Ok(false)`: there's no file).
    Far(Cell, Result<bool, String>),
}

/// Runs a job (on the loader's thread).
pub(crate) fn run(job: Job, root: Option<PathBuf>) -> Done {
    match job {
        Job::Cell(cell, path, text) => Done::Cell(cell, load_cell(&path, text, root)),
        Job::Far(cell, path) => {
            let full = automata_assets::resolve(&path);
            if !full.is_file() {
                return Done::Far(cell, Ok(false));
            }
            Done::Far(
                cell,
                automata_assets::load(&path)
                    .map(|_| true)
                    .map_err(|e| format!("{path}: {e}")),
            )
        }
    }
}

fn load_cell(path: &str, text: Option<String>, root: Option<PathBuf>) -> Result<SceneFile, String> {
    let text = if let Some(text) = text {
        text
    } else {
        let full = automata_assets::resolve(path);
        std::fs::read_to_string(&full)
            .map_err(|e| format!("can't read cell {}: {e}", full.display()))?
    };
    let mut scene = SceneFile::from_ron(&text).map_err(|e| format!("{path}: {e}"))?;
    let root = root
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default();
    for problem in scene.resolve_prefabs(&root) {
        tracing::warn!("{path}: {problem}");
    }
    // Models into the shared cache now, so spawning doesn't parse them.
    for entity in &scene.entities {
        if let Some(PrimitiveData::Model { path: model }) =
            entity.mesh_visual.as_ref().map(|m| &m.primitive)
        {
            if let Err(e) = automata_assets::load(model) {
                tracing::debug!("{path}: model {model}: {e}");
            }
        }
    }
    Ok(scene)
}

/// Hands jobs to the background and collects what's done.
#[derive(Debug)]
pub(crate) struct Loader {
    #[cfg(not(target_os = "emscripten"))]
    jobs: Option<std::sync::mpsc::Sender<Job>>,
    #[cfg(not(target_os = "emscripten"))]
    done: std::sync::mpsc::Receiver<Done>,
    #[cfg(target_os = "emscripten")]
    queue: std::collections::VecDeque<Job>,
}

#[cfg(not(target_os = "emscripten"))]
impl Loader {
    pub(crate) fn new() -> Self {
        let (job_tx, job_rx) = std::sync::mpsc::channel::<Job>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<Done>();
        let spawned = std::thread::Builder::new()
            .name("automata-world-loader".into())
            .spawn(move || {
                while let Ok(job) = job_rx.recv() {
                    let root = automata_assets::root();
                    if done_tx.send(run(job, root)).is_err() {
                        break;
                    }
                }
            });
        if let Err(e) = spawned {
            tracing::warn!("world streaming: no loader thread ({e}); cells won't load");
        }
        Self {
            jobs: Some(job_tx),
            done: done_rx,
        }
    }

    pub(crate) fn send(&mut self, job: Job) {
        if let Some(tx) = &self.jobs {
            let _ = tx.send(job);
        }
    }

    pub(crate) fn finished(&mut self) -> Vec<Done> {
        self.done.try_iter().collect()
    }
}

#[cfg(not(target_os = "emscripten"))]
impl Drop for Loader {
    fn drop(&mut self) {
        // Closing the channel ends the thread after its current job.
        self.jobs = None;
    }
}

#[cfg(target_os = "emscripten")]
impl Loader {
    pub(crate) fn new() -> Self {
        Self {
            queue: std::collections::VecDeque::new(),
        }
    }

    pub(crate) fn send(&mut self, job: Job) {
        self.queue.push_back(job);
    }

    pub(crate) fn finished(&mut self) -> Vec<Done> {
        self.queue
            .pop_front()
            .map(|job| vec![run(job, automata_assets::root())])
            .unwrap_or_default()
    }
}
