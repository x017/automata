//! Cutscenes from Python: `at.Cutscene` (builds, reads and saves
//! `.cutscene.ron` files), the `CutscenePlayer` and `Hidden` components,
//! and `ctx.cutscene` in the update callback.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use automata_assets::cutscene::{
    AnimItem, Cutscene, CutsceneTrack, EventItem, FadeKey, LetterboxKey, Line, Shot, SoundItem,
    VideoCue, VideoOp, VisKey, WeatherCue,
};
use automata_assets::key_clip::Ease;
use automata_scene::{CutsceneOptions, CutscenePlayer, SceneWorld};
use pyo3::exceptions::{PyOSError, PyValueError};
use pyo3::prelude::*;

fn ease_of(name: &str) -> PyResult<Ease> {
    Ease::from_name(name).ok_or_else(|| {
        PyValueError::new_err(format!(
            "unknown ease {name:?}; use one of: {}",
            Ease::names().join(", ")
        ))
    })
}

fn time_of(time: f32, what: &str) -> PyResult<f32> {
    if time.is_finite() && time >= 0.0 {
        Ok(time)
    } else {
        Err(PyValueError::new_err(format!(
            "{what}'s time is 0 or more seconds, not {time}"
        )))
    }
}

fn entity_of(entity: &str, what: &str) -> PyResult<String> {
    let entity = entity.trim();
    if entity.is_empty() {
        return Err(PyValueError::new_err(format!(
            "{what} needs an entity's name"
        )));
    }
    Ok(entity.to_string())
}

/// A cutscene: tracks of camera shots, animation clips, keyframes,
/// sounds, video requests, show/hide keys, events, subtitles, fades,
/// weather, letterbox bars and other cutscenes, bound to scene entities by
/// name. Save it as `<name>.cutscene.ron` and
/// play it with a `CutscenePlayer` component or
/// `ctx.cutscene.play(path)`. Oberon's Timeline edits the same files.
///
/// Each method adds an item to its track (making the track the first
/// time) and returns the cutscene, so calls chain:
///
/// ```python
/// intro = (at.Cutscene()
///     .fade(0.0, (0, 0, 0, 1)).fade(1.0, (0, 0, 0, 0), ease="out_quad")
///     .shot(0.0, eye=(0, 2, 8), target=(0, 1, 0))
///     .shot(3.0, eye=(4, 1.6, 3), target=(0, 1.4, 0), blend=1.5, ease="in_out_sine")
///     .play(0.5, "Hero", "Wave", fade=0.3)
///     .sound(0.0, "music/theme.ogg", fade_in=1.0, keep=True)
///     .subtitle(1.0, "intro.hello", 2.5)
///     .show(2.0, "Ghost")
///     .event(4.0, "door_slam")
///     .weather(2.0, "storm", fade=6.0)
///     .letterbox(0.0, 0.0).letterbox(1.0, 1.0, ease="in_out_sine")
///     .cutscene(5.0, "cutscenes/door_opens.cutscene.ron"))
/// intro.save("cutscenes/intro.cutscene.ron")
/// ```
#[pyclass(name = "Cutscene", module = "automata._core")]
#[derive(Debug, Clone, Default)]
pub struct PyCutscene {
    inner: Cutscene,
}

impl PyCutscene {
    /// The track of `kind` (bound to `entity`), made if there's none.
    fn track(
        &mut self,
        matches: impl Fn(&CutsceneTrack) -> bool,
        make: impl FnOnce() -> CutsceneTrack,
    ) -> &mut CutsceneTrack {
        let index = if let Some(i) = self.inner.tracks.iter().position(matches) {
            i
        } else {
            self.inner.tracks.push(make());
            self.inner.tracks.len() - 1
        };
        &mut self.inner.tracks[index]
    }
}

#[pymethods]
impl PyCutscene {
    /// An empty cutscene. `length` is in seconds (0: up to its last
    /// item).
    #[new]
    #[pyo3(signature = (length=0.0))]
    fn new(length: f32) -> PyResult<Self> {
        if !length.is_finite() || length < 0.0 {
            return Err(PyValueError::new_err("length must be 0 or more seconds"));
        }
        Ok(Self {
            inner: Cutscene {
                length,
                tracks: Vec::new(),
            },
        })
    }

    /// Reads a `.cutscene.ron` file.
    #[staticmethod]
    #[allow(clippy::needless_pass_by_value)] // pyo3 converts paths into owned values
    fn load(path: PathBuf) -> PyResult<Self> {
        let text = std::fs::read_to_string(&path)
            .map_err(|e| PyOSError::new_err(format!("{}: {e}", path.display())))?;
        let inner = Cutscene::parse(&text).map_err(|e| {
            PyValueError::new_err(format!("{} isn't a cutscene: {e}", path.display()))
        })?;
        Ok(Self { inner })
    }

    /// A camera shot from `time`: from `eye` looking at `target` with a
    /// `fov`° field of view, or through the entity `through` (its Camera
    /// 3D, or from it along its -Z axis). `blend` seconds travel from the
    /// previous shot along `ease` (0 cuts).
    #[pyo3(signature = (time, eye=(0.0, 0.0, 0.0), target=(0.0, 0.0, -1.0), fov=60.0, through="", blend=0.0, ease="linear"))]
    #[allow(clippy::too_many_arguments)]
    fn shot<'py>(
        slf: Bound<'py, Self>,
        time: f32,
        eye: (f32, f32, f32),
        target: (f32, f32, f32),
        fov: f32,
        through: &str,
        blend: f32,
        ease: &str,
    ) -> PyResult<Bound<'py, Self>> {
        let time = time_of(time, "a shot")?;
        if !(blend.is_finite() && blend >= 0.0) {
            return Err(PyValueError::new_err("blend is 0 or more seconds"));
        }
        let through = through.trim().to_string();
        if through.is_empty() && !(1.0..=179.0).contains(&fov) {
            return Err(PyValueError::new_err("fov is 1 to 179 degrees"));
        }
        let shot = Shot {
            time,
            eye: eye.into(),
            target: target.into(),
            fov,
            through,
            blend,
            ease: ease_of(ease)?,
        };
        {
            let mut this = slf.borrow_mut();
            if let CutsceneTrack::Camera { shots } = this.track(
                |t| matches!(t, CutsceneTrack::Camera { .. }),
                || CutsceneTrack::Camera { shots: Vec::new() },
            ) {
                shots.push(shot);
            }
            this.inner.tidy();
        }
        Ok(slf)
    }

    /// `entity` plays `clip` from `time` (or goes to its animation
    /// graph's `state`, on `layer`), crossfading over `fade` seconds.
    #[pyo3(signature = (time, entity, clip="", state="", layer="", fade=0.0, speed=1.0, looping=false))]
    #[allow(clippy::too_many_arguments)]
    fn play<'py>(
        slf: Bound<'py, Self>,
        time: f32,
        entity: &str,
        clip: &str,
        state: &str,
        layer: &str,
        fade: f32,
        speed: f32,
        looping: bool,
    ) -> PyResult<Bound<'py, Self>> {
        let time = time_of(time, "a clip")?;
        let entity = entity_of(entity, "play")?;
        if clip.trim().is_empty() == state.trim().is_empty() {
            return Err(PyValueError::new_err(
                "play takes a clip or a state (one of them)",
            ));
        }
        if !(fade.is_finite() && fade >= 0.0 && speed.is_finite()) {
            return Err(PyValueError::new_err(
                "fade is 0 or more seconds and speed a number",
            ));
        }
        let item = AnimItem {
            time,
            clip: clip.trim().to_string(),
            state: state.trim().to_string(),
            layer: layer.trim().to_string(),
            fade,
            speed,
            looping,
        };
        {
            let mut this = slf.borrow_mut();
            let name = entity.clone();
            if let CutsceneTrack::Animation { clips, .. } = this.track(
                |t| matches!(t, CutsceneTrack::Animation { entity: e, .. } if *e == name),
                || CutsceneTrack::Animation {
                    entity,
                    clips: Vec::new(),
                },
            ) {
                clips.push(item);
            }
            this.inner.tidy();
        }
        Ok(slf)
    }

    /// A keyframe clip (`at.Clip`) played from `start` seconds: its tracks
    /// with an empty target animate `entity`, the others name their own
    /// (bone tracks don't play in cutscenes).
    #[pyo3(signature = (clip, entity="", start=0.0))]
    fn keyframes<'py>(
        slf: Bound<'py, Self>,
        clip: &Bound<'py, crate::key_clip::PyClip>,
        entity: &str,
        start: f32,
    ) -> PyResult<Bound<'py, Self>> {
        let start = time_of(start, "a keyframe clip")?;
        let clip = clip.borrow().inner().clone();
        slf.borrow_mut()
            .inner
            .tracks
            .push(CutsceneTrack::Keyframes {
                entity: entity.trim().to_string(),
                start,
                clip,
            });
        Ok(slf)
    }

    /// A sound from `time` (relative to the scene's folder). `duration`
    /// stops it after that many seconds (0: when it ends, or the cutscene
    /// does); `keep=True` lets it carry on after the cutscene (music).
    #[pyo3(signature = (time, sound, volume=1.0, pitch=1.0, fade_in=0.0, fade_out=0.0, duration=0.0, looping=false, keep=false))]
    #[allow(clippy::too_many_arguments)]
    fn sound<'py>(
        slf: Bound<'py, Self>,
        time: f32,
        sound: &str,
        volume: f32,
        pitch: f32,
        fade_in: f32,
        fade_out: f32,
        duration: f32,
        looping: bool,
        keep: bool,
    ) -> PyResult<Bound<'py, Self>> {
        let time = time_of(time, "a sound")?;
        if sound.trim().is_empty() {
            return Err(PyValueError::new_err("sound needs a file"));
        }
        if [volume, pitch, fade_in, fade_out, duration]
            .iter()
            .any(|v| !v.is_finite() || *v < 0.0)
        {
            return Err(PyValueError::new_err(
                "volume, pitch, fades and duration are 0 or more",
            ));
        }
        let item = SoundItem {
            volume,
            pitch,
            fade_in,
            fade_out,
            duration,
            looping,
            keep,
            ..SoundItem::new(time, &sound.replace('\\', "/"))
        };
        {
            let mut this = slf.borrow_mut();
            if let CutsceneTrack::Audio { sounds } = this.track(
                |t| matches!(t, CutsceneTrack::Audio { .. }),
                || CutsceneTrack::Audio { sounds: Vec::new() },
            ) {
                sounds.push(item);
            }
            this.inner.tidy();
        }
        Ok(slf)
    }

    /// At `time`, `entity`'s Video Player does `op`: `"play"`, `"pause"`,
    /// `"resume"` or `"stop"`.
    #[pyo3(signature = (time, entity, op="play"))]
    fn video<'py>(
        slf: Bound<'py, Self>,
        time: f32,
        entity: &str,
        op: &str,
    ) -> PyResult<Bound<'py, Self>> {
        let time = time_of(time, "a video request")?;
        let entity = entity_of(entity, "video")?;
        let op = VideoOp::from_name(op).ok_or_else(|| {
            PyValueError::new_err(format!(
                "unknown video op {op:?}; use \"play\", \"pause\", \"resume\" or \"stop\""
            ))
        })?;
        {
            let mut this = slf.borrow_mut();
            let name = entity.clone();
            if let CutsceneTrack::Video { cues, .. } = this.track(
                |t| matches!(t, CutsceneTrack::Video { entity: e, .. } if *e == name),
                || CutsceneTrack::Video {
                    entity,
                    cues: Vec::new(),
                },
            ) {
                cues.push(VideoCue { time, op });
            }
            this.inner.tidy();
        }
        Ok(slf)
    }

    /// Shows `entity` from `time`.
    fn show<'py>(slf: Bound<'py, Self>, time: f32, entity: &str) -> PyResult<Bound<'py, Self>> {
        Self::visibility(slf, time, entity, true)
    }

    /// Hides `entity` (and what's attached under it) from `time`.
    fn hide<'py>(slf: Bound<'py, Self>, time: f32, entity: &str) -> PyResult<Bound<'py, Self>> {
        Self::visibility(slf, time, entity, false)
    }

    /// An event at `time`: scripts hear `cutscene:<name>`.
    fn event<'py>(slf: Bound<'py, Self>, time: f32, name: &str) -> PyResult<Bound<'py, Self>> {
        let time = time_of(time, "an event")?;
        let name = name.trim();
        if name.is_empty() || name.contains(':') {
            return Err(PyValueError::new_err("an event needs a name without ':'"));
        }
        {
            let mut this = slf.borrow_mut();
            if let CutsceneTrack::Events { events } = this.track(
                |t| matches!(t, CutsceneTrack::Events { .. }),
                || CutsceneTrack::Events { events: Vec::new() },
            ) {
                events.push(EventItem {
                    time,
                    name: name.to_string(),
                });
            }
            this.inner.tidy();
        }
        Ok(slf)
    }

    /// A subtitle from `time` for `duration` seconds: a key of the
    /// project's string tables (`ctx.tr`), or the text itself.
    fn subtitle<'py>(
        slf: Bound<'py, Self>,
        time: f32,
        text: &str,
        duration: f32,
    ) -> PyResult<Bound<'py, Self>> {
        let time = time_of(time, "a subtitle")?;
        if text.trim().is_empty() {
            return Err(PyValueError::new_err("a subtitle needs text"));
        }
        if !(duration.is_finite() && duration > 0.0) {
            return Err(PyValueError::new_err(
                "a subtitle shows for more than 0 seconds",
            ));
        }
        {
            let mut this = slf.borrow_mut();
            if let CutsceneTrack::Subtitles { lines } = this.track(
                |t| matches!(t, CutsceneTrack::Subtitles { .. }),
                || CutsceneTrack::Subtitles { lines: Vec::new() },
            ) {
                lines.push(Line {
                    time,
                    duration,
                    text: text.to_string(),
                });
            }
            this.inner.tidy();
        }
        Ok(slf)
    }

    /// A fade key: at `time` the screen is covered by `color` (RGBA; alpha
    /// 0 is clear, 1 covered), travelling to the next key along `ease`.
    #[pyo3(signature = (time, color, ease="linear"))]
    fn fade<'py>(
        slf: Bound<'py, Self>,
        time: f32,
        color: (f32, f32, f32, f32),
        ease: &str,
    ) -> PyResult<Bound<'py, Self>> {
        let time = time_of(time, "a fade key")?;
        let color: [f32; 4] = color.into();
        if color.iter().any(|c| !(0.0..=1.0).contains(c)) {
            return Err(PyValueError::new_err("a fade colour's parts are 0 to 1"));
        }
        let key = FadeKey {
            time,
            color,
            ease: ease_of(ease)?,
        };
        {
            let mut this = slf.borrow_mut();
            if let CutsceneTrack::Fade { keys } = this.track(
                |t| matches!(t, CutsceneTrack::Fade { .. }),
                || CutsceneTrack::Fade { keys: Vec::new() },
            ) {
                keys.retain(|k| (k.time - time).abs() > 1e-6);
                keys.push(key);
            }
            this.inner.tidy();
        }
        Ok(slf)
    }

    /// A weather cue: at `time` the scene's weather starts turning to
    /// `preset` (`"clear"`, `"rain"`, `"storm"`, `"snow"`, `"sandstorm"`,
    /// `"fog"` or `"windy"`), taking `fade` seconds.
    #[pyo3(signature = (time, preset, fade=0.0))]
    fn weather<'py>(
        slf: Bound<'py, Self>,
        time: f32,
        preset: &str,
        fade: f32,
    ) -> PyResult<Bound<'py, Self>> {
        let time = time_of(time, "a weather cue")?;
        let preset = preset.trim().to_ascii_lowercase();
        if automata_renderer::Weather::preset(&preset).is_none() {
            return Err(PyValueError::new_err(format!(
                "unknown weather preset {preset:?}; use one of: {}",
                automata_renderer::WEATHER_PRESETS.join(", ").to_lowercase()
            )));
        }
        if !(fade.is_finite() && fade >= 0.0) {
            return Err(PyValueError::new_err("a weather fade is 0 or more seconds"));
        }
        {
            let mut this = slf.borrow_mut();
            if let CutsceneTrack::Weather { cues } = this.track(
                |t| matches!(t, CutsceneTrack::Weather { .. }),
                || CutsceneTrack::Weather { cues: Vec::new() },
            ) {
                cues.retain(|c| (c.time - time).abs() > 1e-6);
                cues.push(WeatherCue { time, preset, fade });
            }
            this.inner.tidy();
        }
        Ok(slf)
    }

    /// A letterbox key: at `time` the cinema bars are `amount` of the way
    /// in (0 none, 1 a 2.39:1 picture), travelling to the next key along
    /// `ease`. They're drawn under the subtitles.
    #[pyo3(signature = (time, amount, ease="linear"))]
    fn letterbox<'py>(
        slf: Bound<'py, Self>,
        time: f32,
        amount: f32,
        ease: &str,
    ) -> PyResult<Bound<'py, Self>> {
        let time = time_of(time, "a letterbox key")?;
        if !(amount.is_finite() && (0.0..=1.0).contains(&amount)) {
            return Err(PyValueError::new_err("a letterbox amount is 0 to 1"));
        }
        let key = LetterboxKey {
            time,
            amount,
            ease: ease_of(ease)?,
        };
        {
            let mut this = slf.borrow_mut();
            if let CutsceneTrack::Letterbox { keys } = this.track(
                |t| matches!(t, CutsceneTrack::Letterbox { .. }),
                || CutsceneTrack::Letterbox { keys: Vec::new() },
            ) {
                keys.retain(|k| (k.time - time).abs() > 1e-6);
                keys.push(key);
            }
            this.inner.tidy();
        }
        Ok(slf)
    }

    /// Another cutscene, played from `start` on this one's clock: its
    /// shots, sounds, events and the rest happen as if they were this
    /// one's, moved `start` seconds on; skipping lands its end too.
    /// `file` is relative to the scene's folder, like a Cutscene Player's.
    fn cutscene<'py>(slf: Bound<'py, Self>, start: f32, file: &str) -> PyResult<Bound<'py, Self>> {
        let start = time_of(start, "an inner cutscene")?;
        let file = file.trim().replace('\\', "/");
        if !automata_assets::cutscene::is_cutscene_path(std::path::Path::new(&file)) {
            return Err(PyValueError::new_err(format!(
                "{file:?}: a cutscene's file name ends in .cutscene.ron"
            )));
        }
        slf.borrow_mut().inner.tracks.push(CutsceneTrack::Cutscene {
            start,
            file,
            length: 0.0,
        });
        Ok(slf)
    }

    /// How far the letterbox bars are in at `time` (0 to 1).
    fn letterbox_at(&self, time: f32) -> f32 {
        self.inner.letterbox_at(time)
    }

    /// The cutscene as it plays, with its inner cutscenes read and joined
    /// in (their files relative to `folder`; the asset root when omitted),
    /// and a list of what went wrong (missing files, a cutscene inside
    /// itself...). Its `fade_at`, `letterbox_at`, `subtitle_at` and
    /// `duration` are what a player sees.
    #[pyo3(signature = (folder=None))]
    #[allow(clippy::needless_pass_by_value)] // pyo3 converts paths into owned values
    fn expanded(&self, folder: Option<PathBuf>) -> (Self, Vec<String>) {
        let (inner, problems) = self.inner.expanded(&mut |file| {
            let path = folder.as_ref().map_or_else(
                || file.to_string(),
                |f| f.join(file).to_string_lossy().into_owned(),
            );
            automata_assets::load_cutscene(&path).map_err(|e| e.to_string())
        });
        (Self { inner }, problems)
    }

    /// The weather its cues make at `time` (a dict of weather fields),
    /// starting from `base` (a preset name or fields dict; clear when
    /// omitted). `None` without weather cues.
    #[pyo3(signature = (time, base=None))]
    fn weather_at<'py>(
        &self,
        py: Python<'py>,
        time: f32,
        base: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Option<Bound<'py, pyo3::types::PyDict>>> {
        let base = crate::components::weather_of(base, automata_renderer::Weather::default())?;
        self.inner
            .weather_at(&base, time)
            .map(|w| crate::weather::weather_dict(py, &w))
            .transpose()
    }

    /// Writes the cutscene to `path` (a `.cutscene.ron` file; folders are
    /// made).
    #[allow(clippy::needless_pass_by_value)] // pyo3 converts paths into owned values
    fn save(&self, path: PathBuf) -> PyResult<()> {
        if !automata_assets::cutscene::is_cutscene_path(&path) {
            return Err(PyValueError::new_err(format!(
                "{}: a cutscene's file name ends in .cutscene.ron",
                path.display()
            )));
        }
        self.inner
            .save(&path)
            .map_err(|e| PyOSError::new_err(format!("{}: {e}", path.display())))
    }

    /// The file's text (what `save` writes).
    fn to_ron(&self) -> String {
        self.inner.to_ron()
    }

    /// Its length setting in seconds (0: up to its last item).
    #[getter]
    fn length(&self) -> f32 {
        self.inner.length
    }

    #[setter]
    fn set_length(&mut self, length: f32) -> PyResult<()> {
        if !length.is_finite() || length < 0.0 {
            return Err(PyValueError::new_err("length must be 0 or more seconds"));
        }
        self.inner.length = length;
        Ok(())
    }

    /// How long it plays, in seconds.
    #[getter]
    fn duration(&self) -> f32 {
        self.inner.duration()
    }

    /// Its tracks as `(kind, entity)` pairs (`("Camera", "")`,
    /// `("Animation", "Hero")`…; a Cutscene track's second part is its
    /// file).
    #[getter]
    fn tracks(&self) -> Vec<(String, String)> {
        self.inner
            .tracks
            .iter()
            .map(|t| match t {
                CutsceneTrack::Cutscene { file, .. } => (t.kind().to_string(), file.clone()),
                _ => (t.kind().to_string(), t.entity().to_string()),
            })
            .collect()
    }

    /// The entities it names (to check a scene has them).
    #[getter]
    fn entities(&self) -> Vec<String> {
        self.inner.entities()
    }

    /// The fade covering the screen at `time` (RGBA), or `None`.
    fn fade_at(&self, time: f32) -> Option<(f32, f32, f32, f32)> {
        self.inner.fade_at(time).map(|[r, g, b, a]| (r, g, b, a))
    }

    /// The subtitle showing at `time`, or `None`.
    fn subtitle_at(&self, time: f32) -> Option<String> {
        self.inner.subtitle_at(time).map(str::to_string)
    }

    /// What's wrong with it (what `automata check` would say), as
    /// sentences; empty when nothing is.
    fn problems(&self) -> Vec<String> {
        self.inner.problems()
    }

    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other
            .cast::<Self>()
            .is_ok_and(|o| o.borrow().inner == self.inner)
    }

    fn __repr__(&self) -> String {
        format!(
            "Cutscene({} tracks, {}s)",
            self.inner.tracks.len(),
            self.inner.duration()
        )
    }
}

impl PyCutscene {
    fn visibility<'py>(
        slf: Bound<'py, Self>,
        time: f32,
        entity: &str,
        visible: bool,
    ) -> PyResult<Bound<'py, Self>> {
        let time = time_of(time, "a show/hide key")?;
        let entity = entity_of(entity, if visible { "show" } else { "hide" })?;
        {
            let mut this = slf.borrow_mut();
            let name = entity.clone();
            if let CutsceneTrack::Visibility { keys, .. } = this.track(
                |t| matches!(t, CutsceneTrack::Visibility { entity: e, .. } if *e == name),
                || CutsceneTrack::Visibility {
                    entity,
                    keys: Vec::new(),
                },
            ) {
                keys.retain(|k| (k.time - time).abs() > 1e-6);
                keys.push(VisKey { time, visible });
            }
            this.inner.tidy();
        }
        Ok(slf)
    }
}

/// Plays a cutscene file: with the scene (`play_on_start=True`) or when a
/// script asks (`ctx.cutscene.play(file)` plays it on this entity). The
/// player can skip it (Enter, Space, a gamepad's Start or A) while
/// `skippable`; while it plays, `hold_input` keeps the input from scripts
/// and the built-in controls.
///
/// ```python
/// at.Entity("Intro").add(at.CutscenePlayer("cutscenes/intro.cutscene.ron", play_on_start=True))
/// ```
#[pyclass(name = "CutscenePlayer", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyCutscenePlayer {
    inner: CutscenePlayer,
}

#[pymethods]
impl PyCutscenePlayer {
    /// Creates a cutscene player.
    #[new]
    #[pyo3(signature = (file, play_on_start=false, skippable=true, hold_input=true))]
    fn new(file: &str, play_on_start: bool, skippable: bool, hold_input: bool) -> PyResult<Self> {
        let file = file.trim().replace('\\', "/");
        if file.is_empty() {
            return Err(PyValueError::new_err(
                "a CutscenePlayer needs a cutscene file",
            ));
        }
        Ok(Self {
            inner: CutscenePlayer {
                file,
                play_on_start,
                skippable,
                hold_input,
            },
        })
    }

    /// The cutscene file.
    #[getter]
    fn file(&self) -> String {
        self.inner.file.clone()
    }

    /// Whether it plays with the scene.
    #[getter]
    fn play_on_start(&self) -> bool {
        self.inner.play_on_start
    }

    /// Whether the player may skip it.
    #[getter]
    fn skippable(&self) -> bool {
        self.inner.skippable
    }

    /// Whether input is held while it plays.
    #[getter]
    fn hold_input(&self) -> bool {
        self.inner.hold_input
    }

    fn __repr__(&self) -> String {
        let py_bool = |b: bool| if b { "True" } else { "False" };
        format!(
            "CutscenePlayer({:?}, play_on_start={}, skippable={}, hold_input={})",
            self.inner.file,
            py_bool(self.inner.play_on_start),
            py_bool(self.inner.skippable),
            py_bool(self.inner.hold_input),
        )
    }
}

impl PyCutscenePlayer {
    /// Wraps an engine component.
    pub fn from_inner(inner: CutscenePlayer) -> Self {
        Self { inner }
    }

    /// The engine component.
    pub fn inner(&self) -> CutscenePlayer {
        self.inner.clone()
    }
}

/// Keeps an entity (and what's attached under it) out of the picture and
/// out of raycasts and other physics queries; its colliders still block.
/// Scripts show it with `entity.visible = True`, cutscenes with a
/// Visibility track.
///
/// ```python
/// at.Entity("Ghost").add(at.MeshRenderer.cube()).add(at.Hidden())
/// ```
#[pyclass(name = "Hidden", module = "automata._core", frozen)]
#[derive(Debug, Clone, Default)]
pub struct PyHidden;

#[pymethods]
impl PyHidden {
    /// The marker.
    #[new]
    fn new() -> Self {
        Self
    }

    #[allow(clippy::unused_self)] // a Python method
    fn __repr__(&self) -> &'static str {
        "Hidden()"
    }
}

/// A request `ctx.cutscene` queued for after the callback.
#[derive(Debug, Clone, PartialEq)]
pub enum CutsceneCommand {
    /// Play a file.
    Play(String, CutsceneOptions),
    /// Jump to the end state.
    Skip,
    /// Stop where it is.
    Stop,
    /// The script host drew this frame's fade and subtitle itself
    /// (translating the subtitle), so the game loop doesn't.
    OverlayDrawn,
}

/// The letterbox bars, fade and subtitle of the cutscene playing in `world` as HUD shapes
/// over a `size` screen: what the game loop draws for a plain
/// `Game` (behaviour scripts' host draws its own, translated).
#[must_use]
pub fn overlay_items(world: &SceneWorld, size: (u32, u32)) -> Vec<crate::screen::HudItem> {
    #[allow(clippy::cast_precision_loss)] // screen sizes are small
    let (w, h) = (size.0 as f32, size.1 as f32);
    let overlay = automata_scene::cutscene_overlay(world);
    let mut items = Vec::new();
    let bar = automata_assets::letterbox_bar(overlay.letterbox, w, h);
    if bar > 0.0 {
        for y in [bar / 2.0, h - bar / 2.0] {
            items.push(crate::screen::HudItem::Rect {
                center: (w / 2.0, y),
                size: (w, bar),
                color: [0.0, 0.0, 0.0, 1.0],
                fx: crate::screen::ItemFx::default(),
            });
        }
    }
    if let Some(color) = overlay.fade.filter(|c| c[3] > 0.0) {
        items.push(crate::screen::HudItem::Rect {
            center: (w / 2.0, h / 2.0),
            size: (w, h),
            color,
            fx: crate::screen::ItemFx::default(),
        });
    }
    if let Some(text) = overlay.subtitle {
        let size = (h / 22.0).max(18.0);
        items.push(crate::screen::HudItem::Text {
            text,
            anchor: (w / 2.0, h - size * 2.2),
            style: automata_renderer::TextStyle {
                size,
                color: [1.0; 4],
                align: automata_renderer::TextAlign::Center,
                shadow: None,
                outline: Some([0.0, 0.0, 0.0, 1.0]),
                font: automata_renderer::FontId::BUILTIN,
                fallback: None,
            },
            font: None,
            fallback: None,
            fx: crate::screen::ItemFx::default(),
        });
    }
    items
}

/// Shared between `ctx.cutscene` and the game loop.
pub type CutsceneCommands = Rc<RefCell<Vec<CutsceneCommand>>>;

/// Carries out queued cutscene requests; returns problems for the log.
pub fn apply_cutscene_commands(world: &mut SceneWorld, commands: &CutsceneCommands) -> Vec<String> {
    let mut problems = Vec::new();
    for command in std::mem::take(&mut *commands.borrow_mut()) {
        match command {
            CutsceneCommand::Play(path, options) => {
                if let Err(e) = automata_scene::play_cutscene(world, &path, options) {
                    problems.push(format!("ctx.cutscene.play({path:?}): {e}"));
                }
            }
            CutsceneCommand::Skip => {
                automata_scene::skip_cutscene(world);
            }
            CutsceneCommand::Stop => {
                automata_scene::stop_cutscene(world);
            }
            CutsceneCommand::OverlayDrawn => {}
        }
    }
    problems
}

/// `ctx.cutscene` in the update callback: the cutscene playing (as of the
/// start of the frame), its fade and subtitle, recent news, and requests
/// to play, skip or stop (applied after the callback).
///
/// News is `(seq, path, channel)`: `channel` is `"started"`, an event's
/// name, `"skipped"`, `"stopped"` or `"finished"`; `seq` grows, so keep the
/// last one you handled.
#[pyclass(name = "FrameCutscene", module = "automata._core", unsendable)]
#[derive(Debug, Clone)]
pub struct PyFrameCutscene {
    status: Option<automata_scene::CutsceneStatus>,
    overlay: automata_scene::CutsceneOverlay,
    news: Vec<(u64, String, String)>,
    commands: CutsceneCommands,
}

impl PyFrameCutscene {
    /// The view of `world`'s cutscene for this frame.
    pub fn for_frame(world: &SceneWorld, commands: CutsceneCommands) -> Self {
        Self {
            status: automata_scene::cutscene_status(world),
            overlay: automata_scene::cutscene_overlay(world),
            news: automata_scene::cutscene_news(world)
                .into_iter()
                .map(|n| (n.seq, n.path, n.kind.channel().to_string()))
                .collect(),
            commands,
        }
    }

    /// No cutscene, and requests go nowhere (tests, frames without a world).
    pub fn empty() -> Self {
        Self {
            status: None,
            overlay: automata_scene::CutsceneOverlay::default(),
            news: Vec::new(),
            commands: Rc::default(),
        }
    }
}

#[pymethods]
impl PyFrameCutscene {
    /// Plays the cutscene file `path` (stopping any playing). Raises when
    /// the file is missing or isn't a cutscene.
    #[pyo3(signature = (path, skippable=true, hold_input=true))]
    fn play(&self, path: &str, skippable: bool, hold_input: bool) -> PyResult<()> {
        let path = path.replace('\\', "/");
        automata_assets::load_cutscene(&path).map_err(|e| PyValueError::new_err(e.to_string()))?;
        self.commands.borrow_mut().push(CutsceneCommand::Play(
            path,
            CutsceneOptions {
                skippable,
                hold_input,
            },
        ));
        Ok(())
    }

    /// Tells the game loop the caller draws this frame's fade and
    /// subtitle (behaviour scripts' host does, translating subtitles).
    #[pyo3(name = "_overlay_drawn")]
    fn overlay_drawn(&self) {
        self.commands
            .borrow_mut()
            .push(CutsceneCommand::OverlayDrawn);
    }

    /// Jumps the playing cutscene to its end state.
    fn skip(&self) {
        self.commands.borrow_mut().push(CutsceneCommand::Skip);
    }

    /// Stops the playing cutscene where it is.
    fn stop(&self) {
        self.commands.borrow_mut().push(CutsceneCommand::Stop);
    }

    /// Whether a cutscene is playing.
    #[getter]
    fn playing(&self) -> bool {
        self.status.is_some()
    }

    /// The file playing, or `None`.
    #[getter]
    fn path(&self) -> Option<String> {
        self.status.as_ref().map(|s| s.path.clone())
    }

    /// Seconds into it (0 when none plays).
    #[getter]
    fn time(&self) -> f32 {
        self.status.as_ref().map_or(0.0, |s| s.time)
    }

    /// How long it is (0 when none plays).
    #[getter]
    fn length(&self) -> f32 {
        self.status.as_ref().map_or(0.0, |s| s.length)
    }

    /// Whether the player may skip it.
    #[getter]
    fn skippable(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.skippable)
    }

    /// Whether it holds the input.
    #[getter]
    fn holds_input(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.hold_input)
    }

    /// The colour covering the screen (RGBA), or `None`.
    #[getter]
    fn fade(&self) -> Option<(f32, f32, f32, f32)> {
        self.overlay.fade.map(|[r, g, b, a]| (r, g, b, a))
    }

    /// The subtitle showing (a string-table key or text), or `None`.
    #[getter]
    fn subtitle(&self) -> Option<String> {
        self.overlay.subtitle.clone()
    }

    /// How far the letterbox bars are in (0 to 1; 0 when none is playing).
    #[getter]
    fn letterbox(&self) -> f32 {
        self.overlay.letterbox
    }

    /// Recent news, oldest first: `(seq, path, channel)`.
    #[getter]
    fn news(&self) -> Vec<(u64, String, String)> {
        self.news.clone()
    }

    fn __repr__(&self) -> String {
        match &self.status {
            Some(s) => format!("FrameCutscene({:?} at {:.2}s)", s.path, s.time),
            None => "FrameCutscene(none playing)".into(),
        }
    }
}

/// The staged component when `obj` is a `CutscenePlayer` or `Hidden`.
pub(crate) fn extract(obj: &Bound<'_, PyAny>) -> Option<crate::components::StagedComponent> {
    if let Ok(p) = obj.cast::<PyCutscenePlayer>() {
        return Some(crate::components::StagedComponent::CutscenePlayer(
            p.get().inner(),
        ));
    }
    if obj.cast::<PyHidden>().is_ok() {
        return Some(crate::components::StagedComponent::Hidden);
    }
    None
}
