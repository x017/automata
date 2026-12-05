//! Videos from Python: the `VideoPlayer` component and `ctx.video`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use automata_core::{VideoCommand, VideoFit, VideoState, VideoTarget};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;

/// Video requests made during a frame, applied after it.
pub(crate) type VideoCommands = Rc<RefCell<Vec<VideoCommand>>>;

/// A video attached to an entity: what Oberon's Inspector calls a Video
/// Player. `clip` is an AV1 video (`.webm`, `.mkv` or `.ivf`) relative to
/// the scene's folder; a `WebM`'s Vorbis sound plays with it. `target` is
/// `"screen"` (full screen, under the HUD: intros and cutscenes) or
/// `"mesh"` (on the entity's mesh: a TV, a cinema screen). Full-screen
/// videos are skipped by any key, click, tap or gamepad button while
/// `skippable`, and fit the screen by `fit`: `"contain"` (black bars),
/// `"cover"` (cropped) or `"stretch"`.
///
/// ```python
/// at.Entity("Intro").add(at.VideoPlayer("videos/intro.webm", play_on_start=True))
/// ```
#[pyclass(name = "VideoPlayer", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyVideoPlayer {
    inner: automata_core::VideoPlayer,
}

#[pymethods]
impl PyVideoPlayer {
    /// Creates a video player.
    #[new]
    #[pyo3(signature = (clip, target="screen", play_on_start=false, looping=false, volume=1.0, skippable=true, fit="contain"))]
    fn new(
        clip: &str,
        target: &str,
        play_on_start: bool,
        looping: bool,
        volume: f32,
        skippable: bool,
        fit: &str,
    ) -> PyResult<Self> {
        let target = VideoTarget::from_name(target).ok_or_else(|| {
            PyValueError::new_err(format!(
                "unknown video target {target:?}; expected \"screen\" or \"mesh\""
            ))
        })?;
        let fit = VideoFit::from_name(fit).ok_or_else(|| {
            PyValueError::new_err(format!(
                "unknown fit {fit:?}; expected \"contain\", \"cover\" or \"stretch\""
            ))
        })?;
        if !(volume.is_finite() && volume >= 0.0) {
            return Err(PyValueError::new_err(
                "volume must be a non-negative number",
            ));
        }
        Ok(Self {
            inner: automata_core::VideoPlayer {
                clip: clip.replace('\\', "/"),
                target,
                play_on_start,
                looping,
                volume,
                skippable,
                fit,
            },
        })
    }

    /// The video file.
    #[getter]
    fn clip(&self) -> String {
        self.inner.clip.clone()
    }

    /// Where it shows: `"screen"` or `"mesh"`.
    #[getter]
    fn target(&self) -> &'static str {
        self.inner.target.name()
    }

    /// Whether it starts with the scene.
    #[getter]
    fn play_on_start(&self) -> bool {
        self.inner.play_on_start
    }

    /// Whether it starts over at the end.
    #[getter]
    fn looping(&self) -> bool {
        self.inner.looping
    }

    /// Linear volume of its sound (1.0 = as recorded).
    #[getter]
    fn volume(&self) -> f32 {
        self.inner.volume
    }

    /// Whether any key or button skips it (full-screen videos).
    #[getter]
    fn skippable(&self) -> bool {
        self.inner.skippable
    }

    /// How a full-screen video fits: `"contain"`, `"cover"` or `"stretch"`.
    #[getter]
    fn fit(&self) -> &'static str {
        self.inner.fit.name()
    }

    fn __repr__(&self) -> String {
        let py_bool = |b: bool| if b { "True" } else { "False" };
        format!(
            "VideoPlayer({:?}, target={:?}, play_on_start={}, looping={})",
            self.inner.clip,
            self.inner.target.name(),
            py_bool(self.inner.play_on_start),
            py_bool(self.inner.looping),
        )
    }
}

impl PyVideoPlayer {
    /// Wraps an engine component.
    #[must_use]
    pub fn from_inner(inner: automata_core::VideoPlayer) -> Self {
        Self { inner }
    }

    /// The engine component.
    #[must_use]
    pub fn inner(&self) -> automata_core::VideoPlayer {
        self.inner.clone()
    }
}

/// Plays entities' Video Players (`ctx.video`). States are from the start
/// of the frame; requests apply after it.
///
/// ```python
/// def update(ctx):
///     intro = ctx.scene.find("Intro")
///     state = ctx.video.state(intro)
///     if state and state["finished"]:
///         ...  # on to the menu
/// ```
#[pyclass(name = "Video", module = "automata._core", unsendable)]
#[derive(Clone)]
pub struct PyVideo {
    states: HashMap<u64, VideoState>,
    covering: bool,
    commands: VideoCommands,
}

impl std::fmt::Debug for PyVideo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Video")
            .field("videos", &self.states.len())
            .finish_non_exhaustive()
    }
}

impl PyVideo {
    /// No videos (frames run outside a game, e.g. stepped tests).
    pub(crate) fn empty() -> Self {
        Self {
            states: HashMap::new(),
            covering: false,
            commands: VideoCommands::default(),
        }
    }

    /// The frame's view of `playback`, queueing requests into `commands`.
    pub(crate) fn for_frame(
        playback: &automata_core::VideoPlayback,
        commands: VideoCommands,
    ) -> Self {
        Self {
            states: playback
                .states()
                .map(|(e, s)| (e.to_bits().get(), s))
                .collect(),
            covering: playback.covers_screen(),
            commands,
        }
    }

    fn push(&self, command: VideoCommand) {
        self.commands.borrow_mut().push(command);
    }
}

/// Checks a video file by the engine's rules: ``None`` when it plays,
/// else what's wrong (not found, not AV1, a broken file). A sound track
/// the engine can't play isn't an error (the video runs silent); see
/// ``automata check``. Relative paths resolve like model paths.
#[pyfunction]
pub fn check_video(path: &str) -> Option<String> {
    let file = automata_assets::resolve(path);
    if !file.is_file() {
        return Some(format!("{path}: not found"));
    }
    automata_core::video::check_video(&file).err()
}

/// The entity behind an id or `EntityView`.
fn entity_of(obj: &Bound<'_, PyAny>) -> PyResult<automata_scene::Entity> {
    if let Ok(bits) = obj.extract::<u64>() {
        return crate::scene::entity_from_bits(bits);
    }
    if let Ok(view) = obj.cast::<crate::scene::EntityView>() {
        return crate::scene::entity_from_bits(view.borrow().id_bits());
    }
    Err(pyo3::exceptions::PyTypeError::new_err(format!(
        "expected an entity id (int) or EntityView, got {}",
        obj.get_type().name()?
    )))
}

#[pymethods]
impl PyVideo {
    /// Starts (or restarts) an entity's Video Player.
    fn play(&self, entity: &Bound<'_, PyAny>) -> PyResult<()> {
        self.push(VideoCommand::Play(entity_of(entity)?));
        Ok(())
    }

    /// Holds it at the current frame.
    fn pause(&self, entity: &Bound<'_, PyAny>) -> PyResult<()> {
        self.push(VideoCommand::Pause(entity_of(entity)?));
        Ok(())
    }

    /// Carries on after a pause.
    fn resume(&self, entity: &Bound<'_, PyAny>) -> PyResult<()> {
        self.push(VideoCommand::Resume(entity_of(entity)?));
        Ok(())
    }

    /// Stops it and takes it off the screen (or mesh).
    fn stop(&self, entity: &Bound<'_, PyAny>) -> PyResult<()> {
        self.push(VideoCommand::Stop(entity_of(entity)?));
        Ok(())
    }

    /// Ends it now, as if it had played to the end (`skipped` is set).
    fn skip(&self, entity: &Bound<'_, PyAny>) -> PyResult<()> {
        self.push(VideoCommand::Skip(entity_of(entity)?));
        Ok(())
    }

    /// Jumps to `time` seconds.
    fn seek(&self, entity: &Bound<'_, PyAny>, time: f64) -> PyResult<()> {
        if !time.is_finite() {
            return Err(PyValueError::new_err("time must be a number of seconds"));
        }
        self.push(VideoCommand::Seek(entity_of(entity)?, time.max(0.0)));
        Ok(())
    }

    /// Where an entity's video is: a dict with `playing`, `paused`,
    /// `finished`, `skipped`, `time` and `duration`, or None if it hasn't
    /// been played.
    fn state<'py>(
        &self,
        py: Python<'py>,
        entity: &Bound<'py, PyAny>,
    ) -> PyResult<Option<Bound<'py, PyDict>>> {
        let bits = entity_of(entity)?.to_bits().get();
        let Some(s) = self.states.get(&bits) else {
            return Ok(None);
        };
        let d = PyDict::new(py);
        d.set_item("playing", s.playing())?;
        d.set_item("paused", s.paused())?;
        d.set_item("finished", s.finished())?;
        d.set_item("skipped", s.skipped())?;
        d.set_item("time", s.time)?;
        d.set_item("duration", s.duration)?;
        Ok(Some(d))
    }

    /// Whether an entity's video is playing.
    fn playing(&self, entity: &Bound<'_, PyAny>) -> PyResult<bool> {
        let bits = entity_of(entity)?.to_bits().get();
        Ok(self.states.get(&bits).is_some_and(VideoState::playing))
    }

    /// Whether a full-screen video is showing (a cutscene is on).
    #[getter]
    fn covering(&self) -> bool {
        self.covering
    }
}
