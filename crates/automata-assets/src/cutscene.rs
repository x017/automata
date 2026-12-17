//! Cutscenes: `.cutscene.ron` files.
//!
//! A cutscene is a timeline of **tracks**, each bound to scene entities by
//! name, that play together from second 0 to the cutscene's length:
//!
//! | Track | What it does |
//! |---|---|
//! | [`CutsceneTrack::Camera`] | Shots: an eye, a target and a field of view (or "look through camera X"), cut to or blended from the previous shot. |
//! | [`CutsceneTrack::Animation`] | Plays clips (or graph states) on a character at set times, with crossfades. |
//! | [`CutsceneTrack::Keyframes`] | An inline keyframe clip ([`KeyClip`]) that moves, colours or lights entities. |
//! | [`CutsceneTrack::Audio`] | Sounds at set times, with fades; music can carry on into the game. |
//! | [`CutsceneTrack::Video`] | Starts, pauses and stops an entity's Video Player. |
//! | [`CutsceneTrack::Visibility`] | Shows and hides an entity. |
//! | [`CutsceneTrack::Events`] | Named moments, published to scripts as `cutscene:<name>`. |
//! | [`CutsceneTrack::Subtitles`] | Lines of text (string-table keys) shown for a while. |
//! | [`CutsceneTrack::Fade`] | A full-screen colour fading in and out. |
//! | [`CutsceneTrack::Weather`] | Turns the weather to a preset at set times, fading over a few seconds. |
//! | [`CutsceneTrack::Letterbox`] | Cinema bars above and below the picture, eased in and out. |
//! | [`CutsceneTrack::Cutscene`] | Another cutscene file, played from a time on this one's clock. |
//!
//! A cutscene holding others is played [expanded](Cutscene::expanded): each
//! inner cutscene's items join this one's, moved to its start, so its shots,
//! fades and bars join this one's camera, Fade and Letterbox tracks.
//!
//! `automata_scene` plays them on the ECS world (both runners share it);
//! scripts start, skip and watch them with `ctx.cutscene`.
//! [`load_cutscene`] reads one through a cache that rereads changed files;
//! [`Cutscene::problems`] lists what's wrong with one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::key_clip::{Ease, KeyClip};

/// Channel names a cutscene's own news takes (`cutscene:started`…), which
/// events can't be called.
pub const RESERVED_EVENTS: [&str; 4] = ["started", "skipped", "stopped", "finished"];

/// The file extension of cutscenes (after the name: `intro.cutscene.ron`).
pub const EXTENSION: &str = ".cutscene.ron";

/// Whether `path` names a cutscene (`*.cutscene.ron`).
#[must_use]
pub fn is_cutscene_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().ends_with(EXTENSION))
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_one(v: &f32) -> bool {
    (*v - 1.0).abs() < f32::EPSILON
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_false(v: &bool) -> bool {
    !*v
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_linear(e: &Ease) -> bool {
    *e == Ease::Linear
}

fn one() -> f32 {
    1.0
}

fn sixty() -> f32 {
    60.0
}

/// One camera shot: from `time` the cutscene looks from `eye` at
/// `target` with `fov` (or through the camera of the entity `through`),
/// arriving there from the previous shot over `blend` seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    /// When the shot starts (seconds into the cutscene).
    pub time: f32,
    /// Where the camera is.
    #[serde(default)]
    pub eye: [f32; 3],
    /// The point it looks at.
    #[serde(default)]
    pub target: [f32; 3],
    /// Vertical field of view, in degrees.
    #[serde(default = "sixty")]
    pub fov: f32,
    /// Look through this entity instead: its Camera 3D (followed as it
    /// moves), or, without one, from its position along its forward (-Z)
    /// axis. Empty: use `eye`, `target` and `fov`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub through: String,
    /// Seconds to travel from the previous shot to this one (0 cuts).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub blend: f32,
    /// How the blend travels.
    #[serde(default, skip_serializing_if = "is_linear")]
    pub ease: Ease,
}

impl Shot {
    /// A shot from `eye` looking at `target` with a 60° field of view,
    /// cut to at `time`.
    #[must_use]
    pub fn new(time: f32, eye: [f32; 3], target: [f32; 3]) -> Self {
        Self {
            time,
            eye,
            target,
            fov: 60.0,
            through: String::new(),
            blend: 0.0,
            ease: Ease::Linear,
        }
    }
}

/// One clip (or graph state) an Animation track plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnimItem {
    /// When it starts.
    pub time: f32,
    /// The clip's name (a model clip or a clip file's).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub clip: String,
    /// Or a state of the entity's animation graph to go to.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
    /// The graph layer `state` is on (empty: the first).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub layer: String,
    /// Seconds to crossfade from what was playing (0 cuts).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade: f32,
    /// Playback rate.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub speed: f32,
    /// Whether the clip starts over when it ends (off: it holds its last
    /// frame).
    #[serde(default, skip_serializing_if = "is_false")]
    pub looping: bool,
}

/// One sound an Audio track plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundItem {
    /// When it starts.
    pub time: f32,
    /// The sound file.
    pub sound: String,
    /// Linear volume (1 = as recorded).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub volume: f32,
    /// Speed and pitch multiplier.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub pitch: f32,
    /// Seconds to fade in.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_in: f32,
    /// Seconds to fade out when it's stopped.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_out: f32,
    /// Stop it after this many seconds (0: when it ends, or when the
    /// cutscene does).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub duration: f32,
    /// Start over when it ends (until stopped).
    #[serde(default, skip_serializing_if = "is_false")]
    pub looping: bool,
    /// Carry on after the cutscene ends (music into the game). Off, the
    /// cutscene's end (or a skip) stops it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub keep: bool,
}

impl SoundItem {
    /// `sound` at `time`, at full volume.
    #[must_use]
    pub fn new(time: f32, sound: &str) -> Self {
        Self {
            time,
            sound: sound.to_string(),
            volume: 1.0,
            pitch: 1.0,
            fade_in: 0.0,
            fade_out: 0.0,
            duration: 0.0,
            looping: false,
            keep: false,
        }
    }
}

/// What a Video track does to its entity's Video Player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoOp {
    /// Start (or restart) the video.
    Play,
    /// Hold it at the current frame.
    Pause,
    /// Carry on after a pause.
    Resume,
    /// Stop it.
    Stop,
}

impl VideoOp {
    /// The op's name (`"play"`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            VideoOp::Play => "play",
            VideoOp::Pause => "pause",
            VideoOp::Resume => "resume",
            VideoOp::Stop => "stop",
        }
    }

    /// The op called `name`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Play, Self::Pause, Self::Resume, Self::Stop]
            .into_iter()
            .find(|op| op.name() == name)
    }
}

/// A Video track's request at a time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VideoCue {
    /// When.
    pub time: f32,
    /// What.
    pub op: VideoOp,
}

/// A Visibility track's key: from `time` the entity is shown or hidden.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VisKey {
    /// When.
    pub time: f32,
    /// Shown (`true`) or hidden.
    pub visible: bool,
}

/// A named moment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventItem {
    /// When.
    pub time: f32,
    /// Its name: scripts hear `cutscene:<name>`.
    pub name: String,
}

/// A subtitle line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// When it appears.
    pub time: f32,
    /// How long it stays (seconds).
    pub duration: f32,
    /// A string-table key (`intro.line1`; see `ctx.tr`), or the text
    /// itself when no table has the key.
    pub text: String,
}

/// A Weather track's cue: at `time` the weather starts turning to
/// `preset` (`"clear"`, `"rain"`, `"storm"`, ...; see
/// [`automata_renderer::Weather::preset`]), taking `fade` seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeatherCue {
    /// When.
    pub time: f32,
    /// The preset it turns to.
    pub preset: String,
    /// How long the change takes (seconds; 0 changes at once).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade: f32,
}

/// A Letterbox key: how far the bars are in at a time (`0` none, `1` the
/// picture cropped to cinemascope, 2.39:1), eased toward the next key.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LetterboxKey {
    /// When (s).
    pub time: f32,
    /// How far in, 0 to 1.
    pub amount: f32,
    /// The ease toward the next key.
    #[serde(default, skip_serializing_if = "is_linear")]
    pub ease: Ease,
}

/// The picture's width over height with the bars fully in (cinemascope).
pub const LETTERBOX_ASPECT: f32 = 2.39;

/// The height of each bar, in pixels, on a `width` × `height` screen with
/// the bars `amount` (0 to 1) of the way in: at 1 the picture between them
/// is [`LETTERBOX_ASPECT`] wide, whatever the screen's shape (none on a
/// screen already wider than that).
#[must_use]
pub fn letterbox_bar(amount: f32, width: f32, height: f32) -> f32 {
    if !(amount.is_finite() && width > 0.0 && height > 0.0) {
        return 0.0;
    }
    let full = ((height - width / LETTERBOX_ASPECT) * 0.5).max(0.0);
    full * amount.clamp(0.0, 1.0)
}

/// The most levels of cutscenes inside cutscenes, counting the outermost.
pub const MAX_NESTING: usize = 8;

/// A Fade track's key: at `time` the screen is covered by `color` (its
/// alpha says how much), travelling to the next key's with `ease`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FadeKey {
    /// When.
    pub time: f32,
    /// The colour, RGBA (alpha 0: clear, 1: covered).
    pub color: [f32; 4],
    /// How it travels to the next key.
    #[serde(default, skip_serializing_if = "is_linear")]
    pub ease: Ease,
}

/// One track of a cutscene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CutsceneTrack {
    /// Camera shots (the cutscene looks through them while it plays).
    Camera {
        /// The shots, by time.
        #[serde(default)]
        shots: Vec<Shot>,
    },
    /// Clips (or graph states) played on an entity.
    Animation {
        /// The entity, by name.
        entity: String,
        /// What it plays, by time.
        #[serde(default)]
        clips: Vec<AnimItem>,
    },
    /// An inline keyframe clip.
    Keyframes {
        /// The entity its `""` tracks animate (other tracks name their
        /// own targets). Empty: every track names its target.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        entity: String,
        /// When the clip starts.
        #[serde(default, skip_serializing_if = "is_zero")]
        start: f32,
        /// The clip (a `.clip.ron` file's contents).
        clip: KeyClip,
    },
    /// Sounds.
    Audio {
        /// The sounds, by time.
        #[serde(default)]
        sounds: Vec<SoundItem>,
    },
    /// Requests to an entity's Video Player.
    Video {
        /// The entity, by name.
        entity: String,
        /// The requests, by time.
        #[serde(default)]
        cues: Vec<VideoCue>,
    },
    /// Shows and hides an entity.
    Visibility {
        /// The entity, by name.
        entity: String,
        /// The keys, by time.
        #[serde(default)]
        keys: Vec<VisKey>,
    },
    /// Named moments for scripts.
    Events {
        /// The events, by time.
        #[serde(default)]
        events: Vec<EventItem>,
    },
    /// Subtitle lines.
    Subtitles {
        /// The lines, by time.
        #[serde(default)]
        lines: Vec<Line>,
    },
    /// A full-screen colour.
    Fade {
        /// The keys, by time.
        #[serde(default)]
        keys: Vec<FadeKey>,
    },
    /// The scene's weather.
    Weather {
        /// The changes, by time.
        #[serde(default)]
        cues: Vec<WeatherCue>,
    },
    /// Cinema bars above and below the picture.
    Letterbox {
        /// The keys, by time.
        #[serde(default)]
        keys: Vec<LetterboxKey>,
    },
    /// Another cutscene, played from `start` on this one's clock.
    Cutscene {
        /// When it starts (s).
        #[serde(default)]
        start: f32,
        /// The `.cutscene.ron` file, relative to the scene's folder.
        file: String,
        /// How long it plays (s), once [expanded](Cutscene::expanded)
        /// (`0` before: unknown).
        #[serde(skip)]
        length: f32,
    },
}

impl CutsceneTrack {
    /// The track kind's name (`"Camera"`).
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            CutsceneTrack::Camera { .. } => "Camera",
            CutsceneTrack::Animation { .. } => "Animation",
            CutsceneTrack::Keyframes { .. } => "Keyframes",
            CutsceneTrack::Audio { .. } => "Audio",
            CutsceneTrack::Video { .. } => "Video",
            CutsceneTrack::Visibility { .. } => "Visibility",
            CutsceneTrack::Events { .. } => "Events",
            CutsceneTrack::Subtitles { .. } => "Subtitles",
            CutsceneTrack::Fade { .. } => "Fade",
            CutsceneTrack::Weather { .. } => "Weather",
            CutsceneTrack::Letterbox { .. } => "Letterbox",
            CutsceneTrack::Cutscene { .. } => "Cutscene",
        }
    }

    /// The entity the track is bound to (`""` for none).
    #[must_use]
    pub fn entity(&self) -> &str {
        match self {
            CutsceneTrack::Animation { entity, .. }
            | CutsceneTrack::Keyframes { entity, .. }
            | CutsceneTrack::Video { entity, .. }
            | CutsceneTrack::Visibility { entity, .. } => entity,
            _ => "",
        }
    }

    /// When the track's last item ends.
    #[must_use]
    pub fn end(&self) -> f32 {
        let max =
            |it: &mut dyn Iterator<Item = f32>| it.filter(|t| t.is_finite()).fold(0.0, f32::max);
        match self {
            CutsceneTrack::Camera { shots } => max(&mut shots.iter().map(|s| s.time)),
            CutsceneTrack::Animation { clips, .. } => max(&mut clips.iter().map(|c| c.time)),
            CutsceneTrack::Keyframes { start, clip, .. } => start + clip.duration(),
            CutsceneTrack::Audio { sounds } => max(&mut sounds.iter().map(|s| s.time + s.duration)),
            CutsceneTrack::Video { cues, .. } => max(&mut cues.iter().map(|c| c.time)),
            CutsceneTrack::Visibility { keys, .. } => max(&mut keys.iter().map(|k| k.time)),
            CutsceneTrack::Events { events } => max(&mut events.iter().map(|e| e.time)),
            CutsceneTrack::Subtitles { lines } => {
                max(&mut lines.iter().map(|l| l.time + l.duration))
            }
            CutsceneTrack::Fade { keys } => max(&mut keys.iter().map(|k| k.time)),
            CutsceneTrack::Weather { cues } => max(&mut cues.iter().map(|c| c.time + c.fade)),
            CutsceneTrack::Letterbox { keys } => max(&mut keys.iter().map(|k| k.time)),
            CutsceneTrack::Cutscene { start, length, .. } => start + length.max(0.0),
        }
    }

    /// Puts the track's items in time order.
    fn tidy(&mut self) {
        fn by<T>(items: &mut [T], time: impl Fn(&T) -> f32) {
            items.sort_by(|a, b| time(a).total_cmp(&time(b)));
        }
        match self {
            CutsceneTrack::Camera { shots } => by(shots, |s| s.time),
            CutsceneTrack::Animation { clips, .. } => by(clips, |c| c.time),
            CutsceneTrack::Keyframes { clip, .. } => clip.tidy(),
            CutsceneTrack::Audio { sounds } => by(sounds, |s| s.time),
            CutsceneTrack::Video { cues, .. } => by(cues, |c| c.time),
            CutsceneTrack::Visibility { keys, .. } => by(keys, |k| k.time),
            CutsceneTrack::Events { events } => by(events, |e| e.time),
            CutsceneTrack::Subtitles { lines } => by(lines, |l| l.time),
            CutsceneTrack::Fade { keys } => by(keys, |k| k.time),
            CutsceneTrack::Weather { cues } => by(cues, |c| c.time),
            CutsceneTrack::Letterbox { keys } => by(keys, |k| k.time),
            CutsceneTrack::Cutscene { .. } => {}
        }
    }

    /// Every item's time, for checks.
    fn times(&self) -> Vec<f32> {
        match self {
            CutsceneTrack::Camera { shots } => shots.iter().map(|s| s.time).collect(),
            CutsceneTrack::Animation { clips, .. } => clips.iter().map(|c| c.time).collect(),
            CutsceneTrack::Keyframes { start, .. } | CutsceneTrack::Cutscene { start, .. } => {
                vec![*start]
            }
            CutsceneTrack::Audio { sounds } => sounds.iter().map(|s| s.time).collect(),
            CutsceneTrack::Video { cues, .. } => cues.iter().map(|c| c.time).collect(),
            CutsceneTrack::Visibility { keys, .. } => keys.iter().map(|k| k.time).collect(),
            CutsceneTrack::Events { events } => events.iter().map(|e| e.time).collect(),
            CutsceneTrack::Subtitles { lines } => lines.iter().map(|l| l.time).collect(),
            CutsceneTrack::Fade { keys } => keys.iter().map(|k| k.time).collect(),
            CutsceneTrack::Weather { cues } => cues.iter().map(|c| c.time).collect(),
            CutsceneTrack::Letterbox { keys } => keys.iter().map(|k| k.time).collect(),
        }
    }

    /// The track moved `by` seconds later, without the items that start
    /// after `until` (before moving): an inner cutscene's track joining
    /// its parent.
    #[must_use]
    pub fn shifted(&self, by: f32, until: f32) -> Self {
        fn keep<T: Clone>(items: &[T], time: impl Fn(&T) -> f32, until: f32) -> Vec<T> {
            items
                .iter()
                .filter(|i| time(i) <= until + 1e-4)
                .cloned()
                .collect()
        }
        let mut out = match self {
            CutsceneTrack::Camera { shots } => CutsceneTrack::Camera {
                shots: keep(shots, |s| s.time, until),
            },
            CutsceneTrack::Animation { entity, clips } => CutsceneTrack::Animation {
                entity: entity.clone(),
                clips: keep(clips, |c| c.time, until),
            },
            CutsceneTrack::Audio { sounds } => CutsceneTrack::Audio {
                sounds: keep(sounds, |s| s.time, until),
            },
            CutsceneTrack::Video { entity, cues } => CutsceneTrack::Video {
                entity: entity.clone(),
                cues: keep(cues, |c| c.time, until),
            },
            CutsceneTrack::Visibility { entity, keys } => CutsceneTrack::Visibility {
                entity: entity.clone(),
                keys: keep(keys, |k| k.time, until),
            },
            CutsceneTrack::Events { events } => CutsceneTrack::Events {
                events: keep(events, |e| e.time, until),
            },
            CutsceneTrack::Subtitles { lines } => CutsceneTrack::Subtitles {
                lines: keep(lines, |l| l.time, until),
            },
            CutsceneTrack::Fade { keys } => CutsceneTrack::Fade {
                keys: keep(keys, |k| k.time, until),
            },
            CutsceneTrack::Weather { cues } => CutsceneTrack::Weather {
                cues: keep(cues, |c| c.time, until),
            },
            CutsceneTrack::Letterbox { keys } => CutsceneTrack::Letterbox {
                keys: keep(keys, |k| k.time, until),
            },
            other => other.clone(),
        };
        match &mut out {
            CutsceneTrack::Camera { shots } => shots.iter_mut().for_each(|s| s.time += by),
            CutsceneTrack::Animation { clips, .. } => clips.iter_mut().for_each(|c| c.time += by),
            CutsceneTrack::Keyframes { start, .. } | CutsceneTrack::Cutscene { start, .. } => {
                *start += by;
            }
            CutsceneTrack::Audio { sounds } => sounds.iter_mut().for_each(|s| s.time += by),
            CutsceneTrack::Video { cues, .. } => cues.iter_mut().for_each(|c| c.time += by),
            CutsceneTrack::Visibility { keys, .. } => keys.iter_mut().for_each(|k| k.time += by),
            CutsceneTrack::Events { events } => events.iter_mut().for_each(|e| e.time += by),
            CutsceneTrack::Subtitles { lines } => lines.iter_mut().for_each(|l| l.time += by),
            CutsceneTrack::Fade { keys } => keys.iter_mut().for_each(|k| k.time += by),
            CutsceneTrack::Weather { cues } => cues.iter_mut().for_each(|c| c.time += by),
            CutsceneTrack::Letterbox { keys } => keys.iter_mut().for_each(|k| k.time += by),
        }
        out
    }
}

/// A cutscene: what a `.cutscene.ron` file holds. See the module docs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cutscene {
    /// How long it plays, in seconds; 0 runs to the end of the last item.
    #[serde(skip_serializing_if = "is_zero")]
    pub length: f32,
    /// The tracks.
    pub tracks: Vec<CutsceneTrack>,
}

/// Which camera shot (or blend between two) shows at a time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraSample<'a> {
    /// The shot blended from (`None`: no blend).
    pub from: Option<&'a Shot>,
    /// The shot blended to (or shown).
    pub to: &'a Shot,
    /// How far from `from` to `to`, 0 to 1 (eased).
    pub weight: f32,
}

const HEADER: &str = "// A cutscene: tracks of shots, clips, keys, sounds, video, show/hide,\n\
// events, subtitles, fades, weather, letterbox bars and other cutscenes,\n\
// bound to scene entities by name. Played by a Cutscene Player component\n\
// or ctx.cutscene.play(path).\n";

fn ron_options() -> ron::Options {
    ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
}

/// Mixes two values (`w` 0: `a`, 1: `b`).
#[must_use]
pub fn lerp(a: f32, b: f32, w: f32) -> f32 {
    a + (b - a) * w
}

/// A cutscene path as nesting compares them (`/` separators, no `./`).
fn norm_path(path: &str) -> String {
    path.trim()
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_string()
}

/// Adds an inner cutscene's (moved) track to its parent's: shots, fade
/// keys and letterbox keys into the first track of their kind, so one
/// camera, fade and pair of bars play; anything else as a track of its own.
fn join_track(tracks: &mut Vec<CutsceneTrack>, track: CutsceneTrack) {
    let kind = track.kind();
    let host = matches!(kind, "Camera" | "Fade" | "Letterbox")
        .then(|| tracks.iter_mut().find(|t| t.kind() == kind))
        .flatten();
    match (host, track) {
        (Some(CutsceneTrack::Camera { shots }), CutsceneTrack::Camera { shots: more }) => {
            shots.extend(more);
        }
        (Some(CutsceneTrack::Fade { keys }), CutsceneTrack::Fade { keys: more }) => {
            keys.extend(more);
        }
        (Some(CutsceneTrack::Letterbox { keys }), CutsceneTrack::Letterbox { keys: more }) => {
            keys.extend(more);
        }
        (_, track) => tracks.push(track),
    }
}

impl Cutscene {
    /// An empty cutscene.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads a cutscene file's text (items are put in time order).
    ///
    /// # Errors
    /// The text isn't a cutscene (the message says where and why).
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut cutscene: Cutscene = ron_options().from_str(text).map_err(|e| e.to_string())?;
        cutscene.tidy();
        Ok(cutscene)
    }

    /// Puts every track's items in time order.
    pub fn tidy(&mut self) {
        for track in &mut self.tracks {
            track.tidy();
        }
    }

    /// The file's text, with a header.
    #[must_use]
    pub fn to_ron(&self) -> String {
        let config = ron::ser::PrettyConfig::new()
            .indentor("    ".into())
            .separate_tuple_members(false)
            .struct_names(false)
            .extensions(ron::extensions::Extensions::IMPLICIT_SOME);
        let body = ron_options()
            .to_string_pretty(self, config)
            .unwrap_or_default();
        format!("{HEADER}{body}\n")
    }

    /// Writes the file (creating its folder).
    ///
    /// # Errors
    /// The file can't be written.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.to_ron())
    }

    /// How long it plays: [`Self::length`], or the end of its last item.
    #[must_use]
    pub fn duration(&self) -> f32 {
        if self.length > 0.0 && self.length.is_finite() {
            return self.length;
        }
        self.tracks
            .iter()
            .map(CutsceneTrack::end)
            .filter(|t| t.is_finite())
            .fold(0.0, f32::max)
    }

    /// The names of the entities its tracks are bound to, camera shots look
    /// through, and keyframe tracks target, each once, in order.
    #[must_use]
    pub fn entities(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut add = |name: &str| {
            if !name.is_empty() && !out.iter().any(|n| n == name) {
                out.push(name.to_string());
            }
        };
        for track in &self.tracks {
            add(track.entity());
            match track {
                CutsceneTrack::Camera { shots } => shots.iter().for_each(|s| add(&s.through)),
                CutsceneTrack::Keyframes { clip, .. } => {
                    clip.tracks.iter().for_each(|t| add(&t.target));
                }
                _ => {}
            }
        }
        out
    }

    /// The camera at `time`: the last shot started by then, blending from
    /// the one before while its blend lasts. `None` before the first shot
    /// (the game's camera shows) or without a Camera track.
    #[must_use]
    pub fn camera_at(&self, time: f32) -> Option<CameraSample<'_>> {
        let shots = self.tracks.iter().find_map(|t| match t {
            CutsceneTrack::Camera { shots } if !shots.is_empty() => Some(shots),
            _ => None,
        })?;
        let i = shots.partition_point(|s| s.time <= time);
        if i == 0 {
            return None;
        }
        let to = &shots[i - 1];
        let into = time - to.time;
        if i >= 2 && to.blend > 0.0 && into < to.blend {
            let w = to.ease.apply((into / to.blend).clamp(0.0, 1.0));
            return Some(CameraSample {
                from: Some(&shots[i - 2]),
                to,
                weight: w,
            });
        }
        Some(CameraSample {
            from: None,
            to,
            weight: 1.0,
        })
    }

    /// The fade colour at `time` (from the first Fade track): before its
    /// first key, clear; after its last, the last key's colour. `None`
    /// when the screen is clear.
    #[must_use]
    pub fn fade_at(&self, time: f32) -> Option<[f32; 4]> {
        let keys = self.tracks.iter().find_map(|t| match t {
            CutsceneTrack::Fade { keys } if !keys.is_empty() => Some(keys),
            _ => None,
        })?;
        let i = keys.partition_point(|k| k.time <= time);
        let color = if i == 0 {
            return None;
        } else if i >= keys.len() {
            keys[keys.len() - 1].color
        } else {
            let (a, b) = (&keys[i - 1], &keys[i]);
            let span = b.time - a.time;
            let w = if span > 0.0 {
                a.ease.apply(((time - a.time) / span).clamp(0.0, 1.0))
            } else {
                1.0
            };
            std::array::from_fn(|c| lerp(a.color[c], b.color[c], w))
        };
        (color[3] > 0.001).then_some(color)
    }

    /// How far the letterbox bars are in at `time` (0 to 1, from the first
    /// Letterbox track): 0 before its first key, the last key's amount
    /// after its last, eased between.
    #[must_use]
    pub fn letterbox_at(&self, time: f32) -> f32 {
        let Some(keys) = self.tracks.iter().find_map(|t| match t {
            CutsceneTrack::Letterbox { keys } if !keys.is_empty() => Some(keys),
            _ => None,
        }) else {
            return 0.0;
        };
        let i = keys.partition_point(|k| k.time <= time);
        let amount = if i == 0 {
            0.0
        } else if i >= keys.len() {
            keys[keys.len() - 1].amount
        } else {
            let (a, b) = (&keys[i - 1], &keys[i]);
            let span = b.time - a.time;
            let w = if span > 0.0 {
                a.ease.apply(((time - a.time) / span).clamp(0.0, 1.0))
            } else {
                1.0
            };
            lerp(a.amount, b.amount, w)
        };
        if amount.is_finite() {
            amount.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// The cutscene as it plays: each Cutscene track's file read with
    /// `load` (a path relative to the scene's folder), expanded in turn,
    /// and its items moved to the track's start and added to this one's.
    /// An inner cutscene's shots, fade keys and letterbox keys join the
    /// first Camera, Fade and Letterbox tracks; its other tracks are added
    /// as they are. Items after an inner cutscene's own length are left
    /// out. The Cutscene tracks stay (with their lengths filled in), so the
    /// whole lasts as long as its inner cutscenes do; players skip them.
    ///
    /// Returns the expanded cutscene and what went wrong: files that don't
    /// load, a cutscene inside itself, more than [`MAX_NESTING`] levels,
    /// and the inner cutscenes' own problems.
    pub fn expanded(
        &self,
        load: &mut dyn FnMut(&str) -> Result<Arc<Cutscene>, String>,
    ) -> (Cutscene, Vec<String>) {
        self.expanded_from("", load)
    }

    /// [`expanded`](Self::expanded) for the cutscene read from `path`, so
    /// one that names its own file is caught at once.
    pub fn expanded_from(
        &self,
        path: &str,
        load: &mut dyn FnMut(&str) -> Result<Arc<Cutscene>, String>,
    ) -> (Cutscene, Vec<String>) {
        let mut problems = Vec::new();
        let own = norm_path(path);
        let mut stack: Vec<String> = (!own.is_empty()).then_some(own).into_iter().collect();
        let out = self.expand_in(load, &mut stack, 1, &mut problems);
        (out, problems)
    }

    /// Fills in each Cutscene track's length (how long its file plays,
    /// expanded) without joining anything, for editors drawing the bars.
    /// `path` is this cutscene's own file. Returns what went wrong, like
    /// [`expanded_from`](Self::expanded_from).
    pub fn fill_inner_lengths(
        &mut self,
        path: &str,
        load: &mut dyn FnMut(&str) -> Result<Arc<Cutscene>, String>,
    ) -> Vec<String> {
        if !self.has_inner() {
            return Vec::new();
        }
        let (full, problems) = self.expanded_from(path, load);
        let lengths = full.tracks.iter().filter_map(|t| match t {
            CutsceneTrack::Cutscene { length, .. } => Some(*length),
            _ => None,
        });
        let mine = self.tracks.iter_mut().filter_map(|t| match t {
            CutsceneTrack::Cutscene { length, .. } => Some(length),
            _ => None,
        });
        for (slot, length) in mine.zip(lengths) {
            *slot = length;
        }
        problems
    }

    /// Whether any track is a Cutscene track.
    #[must_use]
    pub fn has_inner(&self) -> bool {
        self.tracks
            .iter()
            .any(|t| matches!(t, CutsceneTrack::Cutscene { .. }))
    }

    fn expand_in(
        &self,
        load: &mut dyn FnMut(&str) -> Result<Arc<Cutscene>, String>,
        stack: &mut Vec<String>,
        depth: usize,
        problems: &mut Vec<String>,
    ) -> Cutscene {
        let mut out = Cutscene {
            length: self.length,
            tracks: Vec::with_capacity(self.tracks.len()),
        };
        let mut joining: Vec<CutsceneTrack> = Vec::new();
        for track in &self.tracks {
            let CutsceneTrack::Cutscene { start, file, .. } = track else {
                out.tracks.push(track.clone());
                continue;
            };
            let key = norm_path(file);
            let mut length = 0.0;
            if key.is_empty() {
                problems.push(format!("the Cutscene track at {start}s names no file"));
            } else if stack.contains(&key) {
                problems.push(format!(
                    "{key} is inside itself ({} → {key}); it plays once",
                    stack.join(" → ")
                ));
            } else if depth >= MAX_NESTING {
                problems.push(format!(
                    "{key} is more than {MAX_NESTING} cutscenes deep; it's left out"
                ));
            } else {
                match load(&key) {
                    Err(e) => problems.push(format!("the Cutscene track at {start}s: {e}")),
                    Ok(inner) => {
                        for p in inner.problems() {
                            problems.push(format!("in {key}: {p}"));
                        }
                        stack.push(key.clone());
                        let inner = inner.expand_in(load, stack, depth + 1, problems);
                        stack.pop();
                        length = inner.duration();
                        let begin = if start.is_finite() { *start } else { 0.0 };
                        joining.extend(
                            inner
                                .tracks
                                .iter()
                                .filter(|t| !matches!(t, CutsceneTrack::Cutscene { .. }))
                                .map(|t| t.shifted(begin, length)),
                        );
                    }
                }
            }
            out.tracks.push(CutsceneTrack::Cutscene {
                start: *start,
                file: file.clone(),
                length,
            });
        }
        for track in joining {
            join_track(&mut out.tracks, track);
        }
        out.tidy();
        out
    }

    /// The weather at `time` when it was `base` as the cutscene began:
    /// every Weather track's cues in time order, each fading from the
    /// weather at its moment to its preset (smoothly, as
    /// `ctx.weather.set` does), so scrubbing shows what playing shows
    /// (lightning and gusts aside). `None` without weather cues; unknown
    /// presets are skipped.
    #[must_use]
    pub fn weather_at(
        &self,
        base: &automata_renderer::Weather,
        time: f32,
    ) -> Option<automata_renderer::Weather> {
        let mut cues: Vec<&WeatherCue> = self
            .tracks
            .iter()
            .filter_map(|t| match t {
                CutsceneTrack::Weather { cues } => Some(cues.iter()),
                _ => None,
            })
            .flatten()
            .filter(|c| c.time.is_finite())
            .collect();
        if cues.is_empty() {
            return None;
        }
        cues.sort_by(|a, b| a.time.total_cmp(&b.time));
        let blend = |from: &automata_renderer::Weather,
                     to: &automata_renderer::Weather,
                     start: f32,
                     fade: f32,
                     at: f32| {
            if fade <= 0.0 || at >= start + fade {
                *to
            } else {
                let t = ((at - start) / fade).clamp(0.0, 1.0);
                from.lerp(to, t * t * (3.0 - 2.0 * t))
            }
        };
        let base = base.saved();
        let (mut from, mut to, mut start, mut fade) = (base, base, 0.0, 0.0);
        for cue in cues.into_iter().take_while(|c| c.time <= time) {
            let Some(target) = automata_renderer::Weather::preset(&cue.preset) else {
                continue;
            };
            from = blend(&from, &to, start, fade, cue.time);
            to = target;
            start = cue.time;
            fade = cue.fade.max(0.0);
        }
        Some(blend(&from, &to, start, fade, time))
    }

    /// The subtitle showing at `time` (the latest line still up), if any.
    #[must_use]
    pub fn subtitle_at(&self, time: f32) -> Option<&str> {
        let mut best: Option<&Line> = None;
        for track in &self.tracks {
            if let CutsceneTrack::Subtitles { lines } = track {
                for line in lines {
                    if line.time <= time
                        && time < line.time + line.duration
                        && best.is_none_or(|b| line.time >= b.time)
                    {
                        best = Some(line);
                    }
                }
            }
        }
        best.map(|l| l.text.as_str())
    }

    /// What's wrong with the cutscene, for `automata check` and editors:
    /// items at odd times, tracks missing their entity, animations with
    /// nothing to play, sounds without a file, keyframe clip problems.
    /// (Inner cutscenes aren't read: see [`Cutscene::expanded`].)
    #[must_use]
    #[allow(clippy::too_many_lines)]
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.length.is_finite() || self.length < 0.0 {
            out.push(format!("its length ({}) isn't a time", self.length));
        }
        let duration = self.duration();
        let mut cameras = 0;
        let mut fades = 0;
        let mut bars = 0;
        for (n, track) in self.tracks.iter().enumerate() {
            let who = if track.entity().is_empty() {
                format!("track {} ({})", n + 1, track.kind())
            } else {
                format!("track {} ({} of {})", n + 1, track.kind(), track.entity())
            };
            for t in track.times() {
                if !t.is_finite() || t < 0.0 {
                    out.push(format!("{who}: an item at {t} isn't a time"));
                } else if self.length > 0.0 && t > self.length + 1e-4 {
                    out.push(format!(
                        "{who}: an item at {t}s is after the end ({}s)",
                        self.length
                    ));
                }
            }
            let needs_entity = matches!(
                track,
                CutsceneTrack::Animation { .. }
                    | CutsceneTrack::Video { .. }
                    | CutsceneTrack::Visibility { .. }
            );
            if needs_entity && track.entity().trim().is_empty() {
                out.push(format!("{who} has no entity"));
            }
            match track {
                CutsceneTrack::Camera { shots } => {
                    cameras += 1;
                    for s in shots {
                        let numbers = s.eye.iter().chain(&s.target).chain([&s.fov, &s.blend]);
                        if numbers.into_iter().any(|v| !v.is_finite()) {
                            out.push(format!("{who}: the shot at {}s isn't all numbers", s.time));
                        } else if s.through.is_empty()
                            && s.eye
                                .iter()
                                .zip(&s.target)
                                .all(|(a, b)| (a - b).abs() < 1e-6)
                        {
                            out.push(format!(
                                "{who}: the shot at {}s looks at its own eye",
                                s.time
                            ));
                        } else if s.through.is_empty() && !(1.0..=179.0).contains(&s.fov) {
                            out.push(format!(
                                "{who}: the shot at {}s has a field of view of {}° (1 to 179)",
                                s.time, s.fov
                            ));
                        }
                        if s.blend < 0.0 {
                            out.push(format!(
                                "{who}: the shot at {}s blends for {}s",
                                s.time, s.blend
                            ));
                        }
                    }
                }
                CutsceneTrack::Animation { clips, .. } => {
                    for c in clips {
                        if c.clip.trim().is_empty() == c.state.trim().is_empty() {
                            out.push(format!(
                                "{who}: the item at {}s needs a clip or a state (one of them)",
                                c.time
                            ));
                        }
                        if !c.speed.is_finite() || !c.fade.is_finite() || c.fade < 0.0 {
                            out.push(format!(
                                "{who}: the item at {}s has a bad speed or fade",
                                c.time
                            ));
                        }
                    }
                }
                CutsceneTrack::Keyframes { clip, start, .. } => {
                    for p in clip.problems() {
                        out.push(format!("{who}: {p}"));
                    }
                    if clip
                        .tracks
                        .iter()
                        .any(|t| crate::key_clip::bone_property(&t.property).is_some())
                    {
                        out.push(format!(
                            "{who}: bone tracks don't play in cutscenes (key them into a clip \
                             file and play it on an Animation track)"
                        ));
                    }
                    if !start.is_finite() {
                        out.push(format!("{who}: its start isn't a time"));
                    }
                }
                CutsceneTrack::Audio { sounds } => {
                    for s in sounds {
                        if s.sound.trim().is_empty() {
                            out.push(format!("{who}: the sound at {}s has no file", s.time));
                        }
                        let numbers = [s.volume, s.pitch, s.fade_in, s.fade_out, s.duration];
                        if numbers.iter().any(|v| !v.is_finite() || *v < 0.0) {
                            out.push(format!(
                                "{who}: the sound at {}s has a bad volume, pitch, fade or \
                                 duration",
                                s.time
                            ));
                        }
                    }
                }
                CutsceneTrack::Video { .. } | CutsceneTrack::Visibility { .. } => {}
                CutsceneTrack::Events { events } => {
                    for e in events {
                        if e.name.trim().is_empty() {
                            out.push(format!("{who}: the event at {}s has no name", e.time));
                        } else if e.name.contains(':') {
                            out.push(format!(
                                "{who}: event names can't contain ':' ({:?})",
                                e.name
                            ));
                        } else if RESERVED_EVENTS.contains(&e.name.trim()) {
                            out.push(format!(
                                "{who}: {:?} is the cutscene's own news (cutscene:{}); name the \
                                 event something else",
                                e.name, e.name
                            ));
                        }
                    }
                }
                CutsceneTrack::Subtitles { lines } => {
                    for l in lines {
                        if l.text.trim().is_empty() {
                            out.push(format!("{who}: the line at {}s has no text", l.time));
                        }
                        if !(l.duration.is_finite() && l.duration > 0.0) {
                            out.push(format!(
                                "{who}: the line at {}s shows for {}s",
                                l.time, l.duration
                            ));
                        }
                    }
                }
                CutsceneTrack::Weather { cues } => {
                    for c in cues {
                        if automata_renderer::Weather::preset(&c.preset).is_none() {
                            out.push(format!(
                                "{who}: the cue at {}s turns to {:?}, which isn't a weather \
                                 preset ({})",
                                c.time,
                                c.preset,
                                automata_renderer::WEATHER_PRESETS.join(", ").to_lowercase()
                            ));
                        }
                        if !(c.fade.is_finite() && c.fade >= 0.0) {
                            out.push(format!(
                                "{who}: the cue at {}s fades for {}s",
                                c.time, c.fade
                            ));
                        }
                    }
                }
                CutsceneTrack::Letterbox { keys } => {
                    bars += 1;
                    for k in keys {
                        if !(k.amount.is_finite() && (0.0..=1.0).contains(&k.amount)) {
                            out.push(format!(
                                "{who}: the key at {}s brings the bars {} of the way in (0 to 1)",
                                k.time, k.amount
                            ));
                        }
                    }
                }
                CutsceneTrack::Cutscene { file, .. } => {
                    if file.trim().is_empty() {
                        out.push(format!("{who} names no cutscene file"));
                    } else if !file.to_ascii_lowercase().ends_with(EXTENSION) {
                        out.push(format!("{who}: {file:?} isn't a {EXTENSION} file"));
                    }
                }
                CutsceneTrack::Fade { keys } => {
                    fades += 1;
                    for k in keys {
                        if k.color
                            .iter()
                            .any(|c| !c.is_finite() || !(0.0..=1.0).contains(c))
                        {
                            out.push(format!(
                                "{who}: the key at {}s has a colour outside 0 to 1",
                                k.time
                            ));
                        }
                    }
                }
            }
        }
        if cameras > 1 {
            out.push("only the first Camera track is used".into());
        }
        if fades > 1 {
            out.push("only the first Fade track is used".into());
        }
        if bars > 1 {
            out.push("only the first Letterbox track is used".into());
        }
        if duration <= 0.0 && !self.tracks.is_empty() && !self.has_inner() {
            out.push("it lasts 0 seconds (give it a length or items later on)".into());
        }
        out
    }
}

/// Why a cutscene didn't load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CutsceneError {
    /// No file at the path.
    NotFound(String),
    /// The file isn't a cutscene.
    Invalid {
        /// The path asked for.
        path: String,
        /// What's wrong.
        message: String,
    },
}

impl std::fmt::Display for CutsceneError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CutsceneError::NotFound(p) => write!(f, "cutscene not found: {p}"),
            CutsceneError::Invalid { path, message } => {
                write!(f, "{path} isn't a cutscene: {message}")
            }
        }
    }
}

impl std::error::Error for CutsceneError {}

type Entry = (Option<SystemTime>, Result<Arc<Cutscene>, String>);

static CUTSCENES: Mutex<BTreeMap<PathBuf, Entry>> = Mutex::new(BTreeMap::new());

/// Loads a cutscene through the shared cache: relative paths resolve like
/// model paths (against the asset root, then the working directory); a
/// file that changed on disk is read again.
///
/// # Errors
/// The file is missing or isn't a cutscene.
pub fn load_cutscene(path: &str) -> Result<Arc<Cutscene>, CutsceneError> {
    let resolved = crate::resolve(path);
    let key = std::fs::canonicalize(&resolved).unwrap_or(resolved);
    let stamp = crate::modified(&key);
    if stamp.is_none() {
        return Err(CutsceneError::NotFound(path.to_string()));
    }
    let invalid = |message: String| CutsceneError::Invalid {
        path: path.to_string(),
        message,
    };
    if let Some((t, result)) = CUTSCENES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&key)
    {
        if *t == stamp {
            return result.clone().map_err(invalid);
        }
    }
    let result = std::fs::read_to_string(&key)
        .map_err(|e| e.to_string())
        .and_then(|text| Cutscene::parse(&text))
        .map(Arc::new);
    CUTSCENES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key, (stamp, result.clone()));
    result.map_err(invalid)
}

/// Loads a cutscene ([`load_cutscene`]) as it plays: with its inner
/// cutscenes [expanded](Cutscene::expanded) into it (read through the same
/// cache). Returns it with what went wrong inside (missing inner files, a
/// cutscene inside itself...), which doesn't stop it playing.
///
/// # Errors
/// The file itself is missing or isn't a cutscene.
pub fn load_expanded(path: &str) -> Result<(Arc<Cutscene>, Vec<String>), CutsceneError> {
    let cutscene = load_cutscene(path)?;
    if !cutscene.has_inner() {
        return Ok((cutscene, Vec::new()));
    }
    let (out, problems) =
        cutscene.expanded_from(path, &mut |p| load_cutscene(p).map_err(|e| e.to_string()));
    Ok((Arc::new(out), problems))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key_clip::KeyValue;

    const SAMPLE: &str = r#"(
        length: 6.0,
        tracks: [
            Camera(shots: [
                (time: 0.0, eye: (0, 2, 8), target: (0, 1, 0)),
                (time: 3.0, eye: (4, 2, 4), target: (0, 1, 0), fov: 40, blend: 2.0, ease: "in_out_sine"),
                (time: 5.0, through: "Cam"),
            ]),
            Animation(entity: "Hero", clips: [(time: 0.5, clip: "Wave", fade: 0.2), (time: 4, state: "Idle")]),
            Keyframes(entity: "Door", start: 1.0, clip: (looping: false, tracks: [
                (property: "transform.position", keys: [(time: 0, value: (0, 0, 0)), (time: 2, value: (0, 3, 0))]),
            ])),
            Audio(sounds: [(time: 0, sound: "music.ogg", fade_in: 1.0, keep: true)]),
            Video(entity: "Screen", cues: [(time: 2, op: Play), (time: 4, op: Stop)]),
            Visibility(entity: "Ghost", keys: [(time: 0, visible: false), (time: 2.5, visible: true)]),
            Events(events: [(time: 2.0, name: "boom")]),
            Subtitles(lines: [(time: 1, duration: 2, text: "intro.hello")]),
            Fade(keys: [(time: 0, color: (0, 0, 0, 1)), (time: 1, color: (0, 0, 0, 0)), (time: 5, color: (0, 0, 0, 0)), (time: 6, color: (0, 0, 0, 1))]),
        ],
    )"#;

    #[test]
    fn a_cutscene_file_parses_samples_and_round_trips() {
        let c = Cutscene::parse(SAMPLE).unwrap();
        assert_eq!(c.tracks.len(), 9);
        assert!(c.problems().is_empty(), "{:?}", c.problems());
        assert!((c.duration() - 6.0).abs() < 1e-6);
        assert_eq!(c.entities(), ["Cam", "Hero", "Door", "Screen", "Ghost"]);
        // Camera: a cut, then a blend, then a look through.
        let s = c.camera_at(1.0).unwrap();
        assert!(s.from.is_none());
        assert_eq!(
            s.to.eye.map(f32::to_bits),
            [0.0_f32, 2.0, 8.0].map(f32::to_bits)
        );
        let s = c.camera_at(4.0).unwrap();
        assert!(s.from.is_some() && (s.weight - 0.5).abs() < 1e-4);
        assert_eq!(c.camera_at(5.5).unwrap().to.through, "Cam");
        // Fades and subtitles.
        assert_eq!(c.fade_at(0.0), Some([0.0, 0.0, 0.0, 1.0]));
        assert!((c.fade_at(0.5).unwrap()[3] - 0.5).abs() < 1e-4);
        assert_eq!(c.fade_at(3.0), None);
        assert_eq!(c.subtitle_at(2.0), Some("intro.hello"));
        assert_eq!(c.subtitle_at(3.5), None);
        let text = c.to_ron();
        assert!(text.starts_with("// A cutscene"), "{text}");
        assert_eq!(Cutscene::parse(&text).unwrap(), c, "{text}");
    }

    #[test]
    fn problems_name_the_track_and_the_item() {
        let mut c = Cutscene::new();
        c.tracks.push(CutsceneTrack::Animation {
            entity: String::new(),
            clips: vec![AnimItem {
                time: -1.0,
                clip: String::new(),
                state: String::new(),
                layer: String::new(),
                fade: 0.0,
                speed: 1.0,
                looping: false,
            }],
        });
        let mut clip = KeyClip::new();
        clip.key(
            "",
            "transform.nope",
            0.0,
            KeyValue::Float(1.0),
            Ease::Linear,
        );
        c.tracks.push(CutsceneTrack::Keyframes {
            entity: "Door".into(),
            start: 0.0,
            clip,
        });
        c.tracks.push(CutsceneTrack::Events {
            events: vec![EventItem {
                time: 1.0,
                name: "a:b".into(),
            }],
        });
        let p = c.problems();
        let all = p.join("\n");
        assert!(
            all.contains("track 1 (Animation): an item at -1 isn't a time"),
            "{all}"
        );
        assert!(all.contains("track 1 (Animation) has no entity"), "{all}");
        assert!(all.contains("needs a clip or a state"), "{all}");
        assert!(all.contains("track 2 (Keyframes of Door)"), "{all}");
        assert!(all.contains("can't contain ':'"), "{all}");
    }

    fn weather_cues(cues: &[(f32, &str, f32)]) -> Cutscene {
        let mut c = Cutscene::new();
        c.tracks.push(CutsceneTrack::Weather {
            cues: cues
                .iter()
                .map(|(time, preset, fade)| WeatherCue {
                    time: *time,
                    preset: (*preset).into(),
                    fade: *fade,
                })
                .collect(),
        });
        c
    }

    #[test]
    fn a_weather_track_round_trips_and_lasts_through_its_last_fade() {
        let c = weather_cues(&[(1.0, "rain", 4.0), (8.0, "clear", 0.0)]);
        let text = c.to_ron();
        assert!(text.contains("Weather("), "{text}");
        assert!(text.contains("preset: \"rain\""), "{text}");
        assert_eq!(Cutscene::parse(&text).unwrap(), c);
        assert_eq!(weather_cues(&[(2.0, "storm", 6.0)]).duration(), 8.0);
        assert_eq!(c.tracks[0].kind(), "Weather");
        assert!(c.problems().is_empty(), "{:?}", c.problems());
    }

    #[test]
    fn weather_at_fades_smoothly_from_where_the_weather_is() {
        use automata_renderer::Weather;
        let storm = Weather::preset("storm").unwrap();
        let clear = Weather::default();
        let c = weather_cues(&[(2.0, "storm", 4.0), (5.0, "clear", 2.0)]);
        assert_eq!(Cutscene::new().weather_at(&clear, 1.0), None);
        // Before the first cue: the scene's own weather.
        assert_eq!(c.weather_at(&clear, 1.0), Some(clear));
        // Halfway through the fade, smoothstep is exactly half.
        let half = c.weather_at(&clear, 4.0).unwrap();
        assert!((half.rain - 0.5).abs() < 1e-5, "{}", half.rain);
        // A quarter in, eased: less than a straight quarter.
        let early = c.weather_at(&clear, 3.0).unwrap();
        assert!(early.rain > 0.0 && early.rain < 0.25, "{}", early.rain);
        // The second cue starts from the storm as far as it had come
        // (smoothstep(0.75) of it), not from the full storm.
        let at_cue = c.weather_at(&clear, 5.0).unwrap();
        let t: f32 = 0.75;
        let partway = t * t * (3.0 - 2.0 * t) * storm.rain;
        assert!((at_cue.rain - partway).abs() < 1e-5, "{}", at_cue.rain);
        assert_eq!(c.weather_at(&clear, 9.0), Some(clear));
        // From a rainy scene, the first fade starts from its rain.
        let rain = Weather::preset("rain").unwrap();
        assert_eq!(c.weather_at(&rain, 0.0), Some(rain));
    }

    #[test]
    fn a_cue_with_an_unknown_preset_is_a_problem_and_is_skipped() {
        let c = weather_cues(&[(1.0, "drizzle", 1.0), (2.0, "fog", -1.0)]);
        let all = c.problems().join("\n");
        assert!(
            all.contains("track 1 (Weather): the cue at 1s turns to \"drizzle\""),
            "{all}"
        );
        assert!(all.contains("fades for -1s"), "{all}");
        let clear = automata_renderer::Weather::default();
        assert_eq!(c.weather_at(&clear, 1.5), Some(clear));
    }

    #[test]
    fn letterbox_keys_ease_and_the_bars_crop_to_cinemascope() {
        let c = Cutscene::parse(
            r#"(tracks: [Letterbox(keys: [
                (time: 1.0, amount: 0.0),
                (time: 2.0, amount: 1.0),
                (time: 6.0, amount: 1.0, ease: "in_out_sine"),
                (time: 7.0, amount: 0.0),
            ])])"#,
        )
        .unwrap();
        assert_eq!(c.letterbox_at(0.0), 0.0);
        assert!((c.letterbox_at(1.5) - 0.5).abs() < 1e-5);
        assert_eq!(c.letterbox_at(4.0), 1.0);
        assert!((c.letterbox_at(6.5) - 0.5).abs() < 1e-5, "eased, half way");
        assert_eq!(c.letterbox_at(9.0), 0.0);
        assert_eq!(c.duration(), 7.0);
        // Fully in on 1920 × 1080, the picture between is 2.39:1.
        let bar = letterbox_bar(1.0, 1920.0, 1080.0);
        assert!(
            ((1080.0 - 2.0 * bar) * LETTERBOX_ASPECT - 1920.0).abs() < 0.01,
            "{bar}"
        );
        assert!((letterbox_bar(0.5, 1920.0, 1080.0) - bar / 2.0).abs() < 1e-4);
        assert_eq!(letterbox_bar(1.0, 3000.0, 1000.0), 0.0, "already wider");
        assert_eq!(letterbox_bar(f32::NAN, 1920.0, 1080.0), 0.0);
        // A key past 1 is a problem; a second Letterbox track is unused.
        let mut bad = c.clone();
        bad.tracks.push(CutsceneTrack::Letterbox {
            keys: vec![LetterboxKey {
                time: 0.0,
                amount: 1.5,
                ease: Ease::Linear,
            }],
        });
        let all = bad.problems().join("\n");
        assert!(all.contains("1.5 of the way in"), "{all}");
        assert!(all.contains("only the first Letterbox track"), "{all}");
        let back = Cutscene::parse(&c.to_ron()).unwrap();
        assert_eq!(back, c);
    }

    /// Cutscenes by file name, as a loader sees them.
    fn library(files: &[(&str, &str)]) -> BTreeMap<String, Arc<Cutscene>> {
        files
            .iter()
            .map(|(name, text)| {
                (
                    (*name).to_string(),
                    Arc::new(Cutscene::parse(text).unwrap()),
                )
            })
            .collect()
    }

    fn loader(
        lib: &BTreeMap<String, Arc<Cutscene>>,
    ) -> impl FnMut(&str) -> Result<Arc<Cutscene>, String> + '_ {
        |p| {
            lib.get(p)
                .cloned()
                .ok_or_else(|| format!("cutscene not found: {p}"))
        }
    }

    #[test]
    fn an_inner_cutscene_plays_on_the_parents_clock() {
        let lib = library(&[(
            "door.cutscene.ron",
            r#"(length: 3.0, tracks: [
                Camera(shots: [(time: 0.0, eye: (1, 1, 1)), (time: 1.0, eye: (2, 2, 2))]),
                Events(events: [(time: 0.5, name: "creak"), (time: 9.0, name: "too_late")]),
                Fade(keys: [(time: 2.0, color: (0, 0, 0, 0)), (time: 3.0, color: (0, 0, 0, 1))]),
                Letterbox(keys: [(time: 0.0, amount: 1.0)]),
                Subtitles(lines: [(time: 0.0, duration: 2.0, text: "door.creaks")]),
            ])"#,
        )]);
        let parent = Cutscene::parse(
            r#"(tracks: [
                Camera(shots: [(time: 0.0, eye: (0, 5, 0)), (time: 10.0, eye: (9, 9, 9))]),
                Cutscene(start: 2.0, file: "./door.cutscene.ron"),
            ])"#,
        )
        .unwrap();
        // Unexpanded, the inner one's length isn't known.
        assert_eq!(parent.duration(), 10.0);
        assert!(parent.problems().is_empty(), "{:?}", parent.problems());
        let (full, problems) = parent.expanded_from("intro.cutscene.ron", &mut loader(&lib));
        // The inner file's own problems come along, named.
        assert_eq!(
            problems,
            vec!["in door.cutscene.ron: track 2 (Events): an item at 9s is after the end (3s)"]
        );
        // Its shots join the parent's camera, two seconds on.
        let times: Vec<f32> = match &full.tracks[0] {
            CutsceneTrack::Camera { shots } => shots.iter().map(|s| s.time).collect(),
            other => panic!("{other:?}"),
        };
        assert_eq!(times, vec![0.0, 2.0, 3.0, 10.0]);
        assert_eq!(full.camera_at(3.5).unwrap().to.eye, [2.0, 2.0, 2.0]);
        // Its event moves on; the one after its end is left out.
        let events: Vec<(f32, String)> = full
            .tracks
            .iter()
            .filter_map(|t| match t {
                CutsceneTrack::Events { events } => Some(events.clone()),
                _ => None,
            })
            .flatten()
            .map(|e| (e.time, e.name))
            .collect();
        assert_eq!(events, vec![(2.5, "creak".to_string())]);
        // Fade, bars and subtitle, on the parent's clock.
        assert!(full.fade_at(1.0).is_none());
        assert_eq!(full.fade_at(5.0).unwrap()[3], 1.0);
        assert_eq!(full.letterbox_at(1.9), 0.0);
        assert_eq!(full.letterbox_at(2.0), 1.0);
        assert_eq!(full.subtitle_at(3.0), Some("door.creaks"));
        assert_eq!(full.subtitle_at(1.0), None);
        // The Cutscene track stays, with its length.
        let inner = full.tracks.iter().find_map(|t| match t {
            CutsceneTrack::Cutscene { start, length, .. } => Some((*start, *length)),
            _ => None,
        });
        assert_eq!(inner, Some((2.0, 3.0)));
        // Editors fill in lengths without joining anything.
        let mut shown = parent.clone();
        shown.fill_inner_lengths("intro.cutscene.ron", &mut loader(&lib));
        assert_eq!(shown.tracks.len(), 2);
        assert_eq!(shown.tracks[1].end(), 5.0);
        // The file keeps only what was written.
        assert!(!parent.to_ron().contains("length"), "{}", parent.to_ron());
        assert_eq!(Cutscene::parse(&parent.to_ron()).unwrap(), parent);
    }

    #[test]
    fn a_cutscene_inside_itself_is_caught_and_plays_once() {
        let lib = library(&[
            (
                "a.cutscene.ron",
                r#"(tracks: [Events(events: [(time: 1.0, name: "a")]), Cutscene(start: 1.0, file: "b.cutscene.ron")])"#,
            ),
            (
                "b.cutscene.ron",
                r#"(tracks: [Events(events: [(time: 0.5, name: "b")]), Cutscene(start: 1.0, file: "a.cutscene.ron")])"#,
            ),
            (
                "me.cutscene.ron",
                r#"(tracks: [Cutscene(start: 0.0, file: "me.cutscene.ron")])"#,
            ),
        ]);
        let a = &lib["a.cutscene.ron"];
        let (full, problems) = a.expanded_from("a.cutscene.ron", &mut loader(&lib));
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0].contains("a.cutscene.ron is inside itself (a.cutscene.ron → b.cutscene.ron → a.cutscene.ron)"),
            "{problems:?}"
        );
        let mut names: Vec<String> = full
            .tracks
            .iter()
            .filter_map(|t| match t {
                CutsceneTrack::Events { events } => Some(events.clone()),
                _ => None,
            })
            .flatten()
            .map(|e| format!("{}@{}", e.name, e.time))
            .collect();
        names.sort();
        assert_eq!(names, vec!["a@1", "b@1.5"]);
        let me = &lib["me.cutscene.ron"];
        let (_, problems) = me.expanded_from("me.cutscene.ron", &mut loader(&lib));
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("inside itself"), "{problems:?}");
        // Without its own path, it's caught one level down.
        let (_, problems) = me.expanded(&mut loader(&lib));
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("inside itself"), "{problems:?}");
        // A missing file and an empty one are problems too.
        let lost = Cutscene::parse(
            r#"(tracks: [Cutscene(start: 0.0, file: "gone.cutscene.ron"), Cutscene(file: "")])"#,
        )
        .unwrap();
        let (_, problems) = lost.expanded(&mut loader(&lib));
        let all = problems.join("\n");
        assert!(
            all.contains("cutscene not found: gone.cutscene.ron"),
            "{all}"
        );
        assert!(all.contains("names no file"), "{all}");
        assert!(lost
            .problems()
            .join("\n")
            .contains("names no cutscene file"));
    }

    #[test]
    fn nesting_stops_at_the_deepest_level() {
        let files: Vec<(String, String)> = (0..=MAX_NESTING + 1)
            .map(|i| {
                (
                    format!("n{i}.cutscene.ron"),
                    format!(
                        r#"(tracks: [Events(events: [(time: 1.0, name: "e{i}")]), Cutscene(start: 1.0, file: "n{}.cutscene.ron")])"#,
                        i + 1
                    ),
                )
            })
            .collect();
        let refs: Vec<(&str, &str)> = files
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        let lib = library(&refs);
        let (full, problems) =
            lib["n0.cutscene.ron"].expanded_from("n0.cutscene.ron", &mut loader(&lib));
        assert!(problems.iter().any(|p| p.contains("deep")), "{problems:?}");
        let events = full
            .tracks
            .iter()
            .filter(|t| matches!(t, CutsceneTrack::Events { .. }))
            .count();
        assert_eq!(events, MAX_NESTING, "the outermost and seven inside");
    }

    #[test]
    fn cutscene_paths_are_recognised() {
        assert!(is_cutscene_path(Path::new("cutscenes/Intro.Cutscene.ron")));
        assert!(!is_cutscene_path(Path::new("anims/door.clip.ron")));
    }
}
