//! The Timeline: an editor for cutscenes (`.cutscene.ron`, see
//! [`automata_assets::cutscene`]) in the bottom dock. A row per track
//! (Camera, Animation, Keyframes, Audio, Video, Visibility, Events,
//! Subtitles, Fade, Weather, Letterbox, Cutscene) shows its items under a
//! time ruler: shots, clips, sounds and inner cutscenes as bars, keys and
//! cues as diamonds. Bars move and trim by dragging, snapping to frames,
//! to other items and to the playhead. Double-clicking an inner
//! cutscene's bar opens it.
//!
//! Scrubbing poses the scene view without pressing Play: keyframed
//! properties, visibility and the weather through [`Document::set_pose`], characters'
//! clips through the viewport, and with **Look Through** the editor view
//! is the cutscene camera, with its fade, letterbox bars and subtitle drawn
//! over it. Inner cutscenes pose the scene too (the preview plays the
//! cutscene [expanded](Cutscene::expanded)).
//! **Add Shot From View** keys the camera where the view is. With
//! **Record** on, moving or changing named entities (gizmo, Inspector)
//! keys them in a Keyframes track at the playhead, and ticking Hidden
//! keys a Visibility track.
//!
//! Like the Animation panel, the file's text stays the truth: every edit
//! rewrites it as one undo step (a drag is one step), Edit as Text opens
//! it in a tab, and it saves with the scene, on Play, when another
//! cutscene opens, or with Ctrl+S in the panel. During Play the playhead
//! follows the cutscene that's playing.
//!
//! The drawing is in `timeline_sheet`; the edits below work on a
//! [`Cutscene`] alone and are tested on their own.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use automata_assets::cutscene::{
    AnimItem, Cutscene, CutsceneTrack, EventItem, FadeKey, LetterboxKey, Line, Shot, SoundItem,
    VideoCue, VideoOp, VisKey, WeatherCue, EXTENSION, RESERVED_EVENTS,
};
use automata_assets::key_clip::{Ease, KeyClip, KeyValue};
use glam::Vec3;

use super::{BottomTab, LogLevel, PlayState, Rect, Ui, ViewCamera};
use crate::doc::Document;

pub use super::key_editor::FPS;

/// Where new cutscenes go, under the project.
pub const CUTSCENES_DIR: &str = "cutscenes";

/// The track kinds, in the order the + Track menu lists them.
pub const KINDS: [&str; 12] = [
    "Camera",
    "Animation",
    "Keyframes",
    "Audio",
    "Video",
    "Visibility",
    "Events",
    "Subtitles",
    "Fade",
    "Weather",
    "Letterbox",
    "Cutscene",
];

/// The weather presets a Weather cue turns to (lowercase, in the
/// Environment's order).
#[must_use]
pub fn weather_presets() -> Vec<String> {
    automata_renderer::WEATHER_PRESETS
        .iter()
        .map(|p| p.to_ascii_lowercase())
        .collect()
}

/// Whether a track of `kind` is bound to an entity.
#[must_use]
pub fn needs_entity(kind: &str) -> bool {
    matches!(kind, "Animation" | "Keyframes" | "Video" | "Visibility")
}

/// An empty track of `kind` (bound to `entity` when it takes one).
#[must_use]
pub fn new_track(kind: &str, entity: &str) -> Option<CutsceneTrack> {
    let entity = entity.to_string();
    Some(match kind {
        "Camera" => CutsceneTrack::Camera { shots: Vec::new() },
        "Animation" => CutsceneTrack::Animation {
            entity,
            clips: Vec::new(),
        },
        "Keyframes" => CutsceneTrack::Keyframes {
            entity,
            start: 0.0,
            clip: KeyClip {
                looping: false,
                ..KeyClip::default()
            },
        },
        "Audio" => CutsceneTrack::Audio { sounds: Vec::new() },
        "Video" => CutsceneTrack::Video {
            entity,
            cues: Vec::new(),
        },
        "Visibility" => CutsceneTrack::Visibility {
            entity,
            keys: Vec::new(),
        },
        "Events" => CutsceneTrack::Events { events: Vec::new() },
        "Subtitles" => CutsceneTrack::Subtitles { lines: Vec::new() },
        "Fade" => CutsceneTrack::Fade { keys: Vec::new() },
        "Weather" => CutsceneTrack::Weather { cues: Vec::new() },
        "Letterbox" => CutsceneTrack::Letterbox { keys: Vec::new() },
        "Cutscene" => CutsceneTrack::Cutscene {
            start: 0.0,
            file: String::new(),
            length: 0.0,
        },
        _ => return None,
    })
}

/// What a track's row says: `"Camera"`, `"Animation · Actor"`.
#[must_use]
pub fn track_label(track: &CutsceneTrack) -> String {
    if let CutsceneTrack::Cutscene { file, .. } = track {
        return if file.trim().is_empty() {
            "Cutscene".into()
        } else {
            format!("Cutscene · {}", inner_name(file))
        };
    }
    let entity = track.entity();
    if entity.is_empty() {
        track.kind().to_string()
    } else {
        format!("{} · {entity}", track.kind())
    }
}

/// An inner cutscene's short name: its file name without `.cutscene.ron`.
#[must_use]
pub fn inner_name(file: &str) -> String {
    let name = Path::new(file.trim())
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    match name.len().checked_sub(EXTENSION.len()) {
        Some(cut) if name.to_ascii_lowercase().ends_with(EXTENSION) => name[..cut].to_string(),
        _ => name,
    }
}

/// Whether the track's items show as bars (from a time to an end) rather
/// than diamonds.
#[must_use]
pub fn has_bars(track: &CutsceneTrack) -> bool {
    matches!(
        track,
        CutsceneTrack::Camera { .. }
            | CutsceneTrack::Animation { .. }
            | CutsceneTrack::Keyframes { .. }
            | CutsceneTrack::Audio { .. }
            | CutsceneTrack::Subtitles { .. }
            | CutsceneTrack::Weather { .. }
            | CutsceneTrack::Cutscene { .. }
    )
}

/// An item of a track, selected in the Timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CutSel {
    /// The track, by index.
    pub track: usize,
    /// The item in it, by index (a Keyframes track has one: its clip).
    pub item: usize,
}

impl CutSel {
    /// Item `item` of track `track`.
    #[must_use]
    pub fn new(track: usize, item: usize) -> Self {
        Self { track, item }
    }
}

/// One item of a track, copied out of it.
#[derive(Debug, Clone, PartialEq)]
pub enum CutItem {
    /// A camera shot.
    Shot(Shot),
    /// A clip or state to play.
    Anim(AnimItem),
    /// A Keyframes track's clip and where it starts.
    Keys {
        /// When it starts.
        start: f32,
        /// The clip.
        clip: KeyClip,
    },
    /// A sound.
    Sound(SoundItem),
    /// A video cue.
    Video(VideoCue),
    /// A show/hide key.
    Vis(VisKey),
    /// An event.
    Event(EventItem),
    /// A subtitle line.
    Line(Line),
    /// A fade key.
    Fade(FadeKey),
    /// A weather cue.
    Weather(WeatherCue),
    /// A letterbox key.
    Bars(LetterboxKey),
    /// A Cutscene track's inner cutscene.
    Inner {
        /// When it starts.
        start: f32,
        /// Its file.
        file: String,
        /// How long it plays (0: not known).
        length: f32,
    },
}

impl CutItem {
    /// When the item starts.
    #[must_use]
    pub fn time(&self) -> f32 {
        match self {
            CutItem::Shot(s) => s.time,
            CutItem::Anim(a) => a.time,
            CutItem::Keys { start, .. } | CutItem::Inner { start, .. } => *start,
            CutItem::Sound(s) => s.time,
            CutItem::Video(v) => v.time,
            CutItem::Vis(k) => k.time,
            CutItem::Event(e) => e.time,
            CutItem::Line(l) => l.time,
            CutItem::Fade(k) => k.time,
            CutItem::Weather(c) => c.time,
            CutItem::Bars(k) => k.time,
        }
    }

    fn set_time(&mut self, t: f32) {
        match self {
            CutItem::Shot(s) => s.time = t,
            CutItem::Anim(a) => a.time = t,
            CutItem::Keys { start, .. } | CutItem::Inner { start, .. } => *start = t,
            CutItem::Sound(s) => s.time = t,
            CutItem::Video(v) => v.time = t,
            CutItem::Vis(k) => k.time = t,
            CutItem::Event(e) => e.time = t,
            CutItem::Line(l) => l.time = t,
            CutItem::Fade(k) => k.time = t,
            CutItem::Weather(c) => c.time = t,
            CutItem::Bars(k) => k.time = t,
        }
    }
}

/// How many items `track` has.
#[must_use]
pub fn item_count(track: &CutsceneTrack) -> usize {
    match track {
        CutsceneTrack::Camera { shots } => shots.len(),
        CutsceneTrack::Animation { clips, .. } => clips.len(),
        CutsceneTrack::Keyframes { .. } | CutsceneTrack::Cutscene { .. } => 1,
        CutsceneTrack::Audio { sounds } => sounds.len(),
        CutsceneTrack::Video { cues, .. } => cues.len(),
        CutsceneTrack::Visibility { keys, .. } => keys.len(),
        CutsceneTrack::Events { events } => events.len(),
        CutsceneTrack::Subtitles { lines } => lines.len(),
        CutsceneTrack::Fade { keys } => keys.len(),
        CutsceneTrack::Weather { cues } => cues.len(),
        CutsceneTrack::Letterbox { keys } => keys.len(),
    }
}

/// A copy of item `i` of `track`.
#[must_use]
pub fn item(track: &CutsceneTrack, i: usize) -> Option<CutItem> {
    Some(match track {
        CutsceneTrack::Camera { shots } => CutItem::Shot(shots.get(i)?.clone()),
        CutsceneTrack::Animation { clips, .. } => CutItem::Anim(clips.get(i)?.clone()),
        CutsceneTrack::Keyframes { start, clip, .. } if i == 0 => CutItem::Keys {
            start: *start,
            clip: clip.clone(),
        },
        CutsceneTrack::Audio { sounds } => CutItem::Sound(sounds.get(i)?.clone()),
        CutsceneTrack::Video { cues, .. } => CutItem::Video(*cues.get(i)?),
        CutsceneTrack::Visibility { keys, .. } => CutItem::Vis(*keys.get(i)?),
        CutsceneTrack::Events { events } => CutItem::Event(events.get(i)?.clone()),
        CutsceneTrack::Subtitles { lines } => CutItem::Line(lines.get(i)?.clone()),
        CutsceneTrack::Fade { keys } => CutItem::Fade(*keys.get(i)?),
        CutsceneTrack::Weather { cues } => CutItem::Weather(cues.get(i)?.clone()),
        CutsceneTrack::Letterbox { keys } => CutItem::Bars(*keys.get(i)?),
        CutsceneTrack::Cutscene {
            start,
            file,
            length,
        } if i == 0 => CutItem::Inner {
            start: *start,
            file: file.clone(),
            length: *length,
        },
        CutsceneTrack::Keyframes { .. } | CutsceneTrack::Cutscene { .. } => return None,
    })
}

/// When item `i` of `track` starts.
#[must_use]
pub fn item_time(track: &CutsceneTrack, i: usize) -> Option<f32> {
    item(track, i).map(|it| it.time())
}

/// Puts `it` back as item `i` of `track` (kinds must match).
fn put_item(track: &mut CutsceneTrack, i: usize, it: CutItem) -> bool {
    match (track, it) {
        (CutsceneTrack::Camera { shots }, CutItem::Shot(s)) if i < shots.len() => shots[i] = s,
        (CutsceneTrack::Animation { clips, .. }, CutItem::Anim(a)) if i < clips.len() => {
            clips[i] = a;
        }
        (
            CutsceneTrack::Keyframes {
                start: s, clip: c, ..
            },
            CutItem::Keys { start, clip },
        ) if i == 0 => {
            *s = start;
            *c = clip;
        }
        (CutsceneTrack::Audio { sounds }, CutItem::Sound(s)) if i < sounds.len() => sounds[i] = s,
        (CutsceneTrack::Video { cues, .. }, CutItem::Video(v)) if i < cues.len() => cues[i] = v,
        (CutsceneTrack::Visibility { keys, .. }, CutItem::Vis(k)) if i < keys.len() => keys[i] = k,
        (CutsceneTrack::Events { events }, CutItem::Event(e)) if i < events.len() => events[i] = e,
        (CutsceneTrack::Subtitles { lines }, CutItem::Line(l)) if i < lines.len() => lines[i] = l,
        (CutsceneTrack::Fade { keys }, CutItem::Fade(k)) if i < keys.len() => keys[i] = k,
        (CutsceneTrack::Weather { cues }, CutItem::Weather(c)) if i < cues.len() => cues[i] = c,
        (CutsceneTrack::Letterbox { keys }, CutItem::Bars(k)) if i < keys.len() => keys[i] = k,
        (
            CutsceneTrack::Cutscene {
                start: s,
                file: f,
                length: l,
            },
            CutItem::Inner {
                start,
                file,
                length,
            },
        ) if i == 0 => {
            *s = start;
            *f = file;
            *l = length;
        }
        _ => return false,
    }
    true
}

/// Adds `it` to `track` (kinds must match; a Keyframes track has room
/// for one clip). Returns whether it went in.
fn push_item(track: &mut CutsceneTrack, it: CutItem) -> bool {
    match (track, it) {
        (CutsceneTrack::Camera { shots }, CutItem::Shot(s)) => shots.push(s),
        (CutsceneTrack::Animation { clips, .. }, CutItem::Anim(a)) => clips.push(a),
        (CutsceneTrack::Audio { sounds }, CutItem::Sound(s)) => sounds.push(s),
        (CutsceneTrack::Video { cues, .. }, CutItem::Video(v)) => cues.push(v),
        (CutsceneTrack::Visibility { keys, .. }, CutItem::Vis(k)) => keys.push(k),
        (CutsceneTrack::Events { events }, CutItem::Event(e)) => events.push(e),
        (CutsceneTrack::Subtitles { lines }, CutItem::Line(l)) => lines.push(l),
        (CutsceneTrack::Fade { keys }, CutItem::Fade(k)) => keys.push(k),
        (CutsceneTrack::Weather { cues }, CutItem::Weather(c)) => cues.push(c),
        (CutsceneTrack::Letterbox { keys }, CutItem::Bars(k)) => keys.push(k),
        _ => return false,
    }
    true
}

/// Removes item `i` of `track` (not a Keyframes track's clip).
fn remove_item(track: &mut CutsceneTrack, i: usize) {
    fn take<T>(v: &mut Vec<T>, i: usize) {
        if i < v.len() {
            v.remove(i);
        }
    }
    match track {
        CutsceneTrack::Camera { shots } => take(shots, i),
        CutsceneTrack::Animation { clips, .. } => take(clips, i),
        CutsceneTrack::Keyframes { .. } | CutsceneTrack::Cutscene { .. } => {}
        CutsceneTrack::Audio { sounds } => take(sounds, i),
        CutsceneTrack::Video { cues, .. } => take(cues, i),
        CutsceneTrack::Visibility { keys, .. } => take(keys, i),
        CutsceneTrack::Events { events } => take(events, i),
        CutsceneTrack::Subtitles { lines } => take(lines, i),
        CutsceneTrack::Fade { keys } => take(keys, i),
        CutsceneTrack::Weather { cues } => take(cues, i),
        CutsceneTrack::Letterbox { keys } => take(keys, i),
    }
}

/// Where item `i` of `track` is drawn, from its time to its end: shots
/// and clips run until the next one (or `end`, the cutscene's length),
/// sounds for their duration (`sound_len` gives a file's length), lines
/// for theirs, a Keyframes clip for its length. Diamonds end where they
/// start.
pub fn item_span(
    track: &CutsceneTrack,
    i: usize,
    end: f32,
    sound_len: &mut dyn FnMut(&str) -> Option<f32>,
) -> Option<(f32, f32)> {
    let next = |times: &mut dyn Iterator<Item = f32>| times.nth(i + 1).unwrap_or(end);
    Some(match track {
        CutsceneTrack::Camera { shots } => {
            let t = shots.get(i)?.time;
            (t, next(&mut shots.iter().map(|s| s.time)).max(t))
        }
        CutsceneTrack::Animation { clips, .. } => {
            let t = clips.get(i)?.time;
            (t, next(&mut clips.iter().map(|c| c.time)).max(t))
        }
        CutsceneTrack::Keyframes { start, clip, .. } if i == 0 => {
            (*start, start + clip.duration().max(0.0))
        }
        CutsceneTrack::Audio { sounds } => {
            let s = sounds.get(i)?;
            let length = if s.duration > 0.0 {
                s.duration
            } else {
                sound_len(&s.sound).map_or(1.0, |l| l / s.pitch.max(0.01))
            };
            (s.time, s.time + length)
        }
        CutsceneTrack::Subtitles { lines } => {
            let l = lines.get(i)?;
            (l.time, l.time + l.duration.max(0.0))
        }
        // A cue's bar is its fade (a sliver when it changes at once).
        CutsceneTrack::Weather { cues } => {
            let c = cues.get(i)?;
            (c.time, c.time + c.fade.max(1.0 / FPS))
        }
        // An inner cutscene runs for its length (a second until known).
        CutsceneTrack::Cutscene { start, length, .. } if i == 0 => {
            let shown = if *length > 0.0 { *length } else { 1.0 };
            (*start, start + shown)
        }
        _ => {
            let t = item_time(track, i)?;
            (t, t)
        }
    })
}

/// The time a drag on item `i`'s right edge sets, if it has one: a shot's
/// blend, a clip's crossfade, a Keyframes clip's length, a sound's
/// duration (`sound_len` gives a file's length when it plays to its end),
/// a line's duration.
pub fn trim_end(
    track: &CutsceneTrack,
    i: usize,
    sound_len: &mut dyn FnMut(&str) -> Option<f32>,
) -> Option<f32> {
    match track {
        CutsceneTrack::Camera { shots } => shots.get(i).map(|s| s.time + s.blend),
        CutsceneTrack::Animation { clips, .. } => clips.get(i).map(|c| c.time + c.fade),
        CutsceneTrack::Keyframes { start, clip, .. } if i == 0 => Some(start + clip.duration()),
        CutsceneTrack::Audio { sounds } => {
            let s = sounds.get(i)?;
            let length = if s.duration > 0.0 {
                s.duration
            } else {
                sound_len(&s.sound)? / s.pitch.max(0.01)
            };
            Some(s.time + length)
        }
        CutsceneTrack::Subtitles { lines } => lines.get(i).map(|l| l.time + l.duration),
        CutsceneTrack::Weather { cues } => cues.get(i).map(|c| c.time + c.fade),
        _ => None,
    }
}

/// Sets what [`trim_end`] reads to `end` (never before the item starts).
pub fn set_trim_end(track: &mut CutsceneTrack, i: usize, end: f32) {
    let d = |t: f32, min: f32| tidy(end - t).max(min);
    match track {
        CutsceneTrack::Camera { shots } => {
            if let Some(s) = shots.get_mut(i) {
                s.blend = d(s.time, 0.0);
            }
        }
        CutsceneTrack::Animation { clips, .. } => {
            if let Some(c) = clips.get_mut(i) {
                c.fade = d(c.time, 0.0);
            }
        }
        CutsceneTrack::Keyframes { start, clip, .. } if i == 0 => {
            clip.length = d(*start, 1.0 / FPS);
        }
        CutsceneTrack::Audio { sounds } => {
            if let Some(s) = sounds.get_mut(i) {
                s.duration = d(s.time, 1.0 / FPS);
            }
        }
        CutsceneTrack::Subtitles { lines } => {
            if let Some(l) = lines.get_mut(i) {
                l.duration = d(l.time, 1.0 / FPS);
            }
        }
        CutsceneTrack::Weather { cues } => {
            if let Some(c) = cues.get_mut(i) {
                c.fade = d(c.time, 0.0);
            }
        }
        _ => {}
    }
}

/// A short name for item `i` on its bar or diamond.
#[must_use]
pub fn item_label(track: &CutsceneTrack, i: usize) -> String {
    let Some(it) = item(track, i) else {
        return String::new();
    };
    match it {
        CutItem::Shot(s) if !s.through.is_empty() => format!("Through {}", s.through),
        CutItem::Shot(s) => format!("Shot {} · {:.0}°", i + 1, s.fov),
        CutItem::Anim(a) if !a.clip.is_empty() => a.clip,
        CutItem::Anim(a) => format!("State {}", a.state),
        CutItem::Keys { clip, .. } => {
            let n = clip.tracks.len();
            let keys: usize = clip.tracks.iter().map(|t| t.keys.len()).sum();
            format!(
                "{n} propert{} · {keys} key{}",
                if n == 1 { "y" } else { "ies" },
                if keys == 1 { "" } else { "s" }
            )
        }
        CutItem::Sound(s) => Path::new(&s.sound)
            .file_name()
            .map_or_else(|| "(no sound)".into(), |n| n.to_string_lossy().into_owned()),
        CutItem::Video(v) => v.op.name().to_string(),
        CutItem::Vis(k) => if k.visible { "Show" } else { "Hide" }.to_string(),
        CutItem::Event(e) => e.name,
        CutItem::Line(l) => l.text,
        #[allow(clippy::cast_possible_truncation)]
        CutItem::Fade(k) => format!("{:.0}%", k.color[3] * 100.0),
        CutItem::Weather(c) => {
            let mut name = c.preset.clone();
            if let Some(first) = name.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            name
        }
        #[allow(clippy::cast_possible_truncation)]
        CutItem::Bars(k) => format!("{:.0}%", k.amount * 100.0),
        CutItem::Inner { file, .. } if file.trim().is_empty() => "(no cutscene)".into(),
        CutItem::Inner { file, .. } => inner_name(&file),
    }
}

/// `t` rounded to a ten-thousandth, not below 0.
#[must_use]
pub fn tidy(t: f32) -> f32 {
    ((t * 10_000.0).round() / 10_000.0).max(0.0)
}

/// `t` on the frame grid.
#[must_use]
pub fn snap(t: f32) -> f32 {
    tidy((t.max(0.0) * FPS).round() / FPS)
}

/// The selection without what `cut` doesn't have (after an undo).
#[must_use]
pub fn valid_selection(cut: &Cutscene, sel: &BTreeSet<CutSel>) -> BTreeSet<CutSel> {
    sel.iter()
        .copied()
        .filter(|s| {
            cut.tracks
                .get(s.track)
                .is_some_and(|t| s.item < item_count(t))
        })
        .collect()
}

/// Every item.
#[must_use]
pub fn select_all(cut: &Cutscene) -> BTreeSet<CutSel> {
    cut.tracks
        .iter()
        .enumerate()
        .flat_map(|(t, track)| (0..item_count(track)).map(move |i| CutSel::new(t, i)))
        .collect()
}

/// Finds where `placed` items (track and a copy) sit after the tracks
/// were put in time order.
fn find_items(cut: &Cutscene, placed: &[(usize, CutItem)]) -> BTreeSet<CutSel> {
    let mut out = BTreeSet::new();
    for (t, want) in placed {
        let Some(track) = cut.tracks.get(*t) else {
            continue;
        };
        if let Some(i) = (0..item_count(track))
            .find(|&i| !out.contains(&CutSel::new(*t, i)) && item(track, i).as_ref() == Some(want))
        {
            out.insert(CutSel::new(*t, i));
        }
    }
    out
}

/// Moves the selected items `dt` seconds (not before 0). Returns the
/// selection where the items ended up.
pub fn move_items(cut: &mut Cutscene, sel: &BTreeSet<CutSel>, dt: f32) -> BTreeSet<CutSel> {
    let mut placed = Vec::new();
    for s in sel {
        let Some(track) = cut.tracks.get_mut(s.track) else {
            continue;
        };
        let Some(mut it) = item(track, s.item) else {
            continue;
        };
        it.set_time(tidy(it.time() + dt));
        if put_item(track, s.item, it.clone()) {
            placed.push((s.track, it));
        }
    }
    cut.tidy();
    find_items(cut, &placed)
}

/// Removes the selected items; a selected Keyframes clip or inner
/// cutscene removes its track.
pub fn delete_items(cut: &mut Cutscene, sel: &BTreeSet<CutSel>) {
    let mut whole: Vec<usize> = Vec::new();
    for s in sel.iter().rev() {
        let Some(track) = cut.tracks.get_mut(s.track) else {
            continue;
        };
        if matches!(
            track,
            CutsceneTrack::Keyframes { .. } | CutsceneTrack::Cutscene { .. }
        ) {
            if !whole.contains(&s.track) {
                whole.push(s.track);
            }
        } else {
            remove_item(track, s.item);
        }
    }
    whole.sort_unstable();
    for t in whole.into_iter().rev() {
        cut.tracks.remove(t);
    }
}

/// An item on the Timeline's clipboard: its track, seconds after the
/// earliest copied item, and the item.
pub type Copied = (usize, f32, CutItem);

/// Copies the selected items (not Keyframes clips).
#[must_use]
pub fn copy_items(cut: &Cutscene, sel: &BTreeSet<CutSel>) -> Vec<Copied> {
    let items: Vec<(usize, CutItem)> = sel
        .iter()
        .filter_map(|s| Some((s.track, item(cut.tracks.get(s.track)?, s.item)?)))
        .filter(|(_, it)| !matches!(it, CutItem::Keys { .. }))
        .collect();
    let first = items
        .iter()
        .map(|(_, it)| it.time())
        .fold(f32::INFINITY, f32::min);
    items
        .into_iter()
        .map(|(t, it)| (t, it.time() - first, it))
        .collect()
}

/// Pastes copied items at `at` into the tracks they came from (when
/// those still take them). Returns them.
pub fn paste_items(cut: &mut Cutscene, copied: &[Copied], at: f32) -> BTreeSet<CutSel> {
    let mut placed = Vec::new();
    for (t, offset, it) in copied {
        let mut it = it.clone();
        it.set_time(tidy(at + offset));
        if let Some(track) = cut.tracks.get_mut(*t) {
            if push_item(track, it.clone()) {
                placed.push((*t, it));
            }
        }
    }
    cut.tidy();
    find_items(cut, &placed)
}

/// What a new item can borrow from the editor.
#[derive(Debug, Clone, Default)]
pub struct AddContext {
    /// The editor view: eye, target and field of view.
    pub view: ([f32; 3], [f32; 3], f32),
    /// The clip the track's entity plays by default (Animation tracks).
    pub clip: Option<String>,
    /// Whether the track's entity is hidden in the scene (Visibility
    /// tracks: the first key shows it).
    pub hidden: bool,
}

/// An event name based on `base` that `cut` doesn't use (and that isn't
/// one the cutscene's own news takes).
#[must_use]
pub fn unique_event(cut: &Cutscene, base: &str) -> String {
    let taken = |n: &str| {
        RESERVED_EVENTS.contains(&n)
            || cut.tracks.iter().any(|t| match t {
                CutsceneTrack::Events { events } => events.iter().any(|e| e.name == n),
                _ => false,
            })
    };
    if !taken(base) {
        return base.to_string();
    }
    (2..1000)
        .map(|i| format!("{base}_{i}"))
        .find(|n| !taken(n))
        .unwrap_or_else(|| base.to_string())
}

/// Adds an item to track `t` at `time`: a shot from the view, the
/// previous clip again (or the entity's), the previous sound, a Play cue,
/// the opposite of the previous visibility, a new event, a two-second
/// line, a fade key with the colour the fade has there, or a weather cue
/// (rain, or storm after rain, fading over five seconds), or a letterbox
/// key (bars in, or out when they're in). A Keyframes track takes keys by
/// recording instead, and a Cutscene track has its one inner cutscene.
/// Returns the new item.
pub fn add_item(cut: &mut Cutscene, t: usize, time: f32, ctx: &AddContext) -> Option<CutSel> {
    let time = tidy(time);
    let fade_now = cut.fade_at(time).unwrap_or([0.0, 0.0, 0.0, 0.0]);
    let bars_now = cut.letterbox_at(time);
    let event = unique_event(cut, "event");
    let track = cut.tracks.get_mut(t)?;
    let before = |times: &[f32]| times.iter().rposition(|x| *x <= time);
    let it = match track {
        CutsceneTrack::Camera { .. } => {
            let (eye, target, fov) = ctx.view;
            let mut s = Shot::new(time, eye, target);
            s.fov = fov;
            CutItem::Shot(s)
        }
        CutsceneTrack::Animation { clips, .. } => {
            let times: Vec<f32> = clips.iter().map(|c| c.time).collect();
            let mut a = before(&times)
                .or_else(|| (!clips.is_empty()).then_some(0))
                .map_or_else(
                    || AnimItem {
                        time,
                        clip: ctx.clip.clone().unwrap_or_default(),
                        state: String::new(),
                        layer: String::new(),
                        fade: 0.2,
                        speed: 1.0,
                        looping: false,
                    },
                    |i| clips[i].clone(),
                );
            a.time = time;
            CutItem::Anim(a)
        }
        CutsceneTrack::Keyframes { .. } | CutsceneTrack::Cutscene { .. } => return None,
        CutsceneTrack::Letterbox { keys } => CutItem::Bars(LetterboxKey {
            time,
            amount: if keys.is_empty() || bars_now < 0.5 {
                1.0
            } else {
                0.0
            },
            ease: Ease::Linear,
        }),
        CutsceneTrack::Audio { sounds } => {
            let times: Vec<f32> = sounds.iter().map(|s| s.time).collect();
            let mut s =
                before(&times).map_or_else(|| SoundItem::new(time, ""), |i| sounds[i].clone());
            s.time = time;
            CutItem::Sound(s)
        }
        CutsceneTrack::Video { .. } => CutItem::Video(VideoCue {
            time,
            op: VideoOp::Play,
        }),
        CutsceneTrack::Visibility { keys, .. } => {
            let times: Vec<f32> = keys.iter().map(|k| k.time).collect();
            let shown = before(&times).map_or(!ctx.hidden, |i| keys[i].visible);
            CutItem::Vis(VisKey {
                time,
                visible: !shown,
            })
        }
        CutsceneTrack::Events { .. } => CutItem::Event(EventItem { time, name: event }),
        CutsceneTrack::Subtitles { .. } => CutItem::Line(Line {
            time,
            duration: 2.0,
            text: "New line".into(),
        }),
        CutsceneTrack::Fade { keys } => {
            let color = if keys.is_empty() {
                [0.0, 0.0, 0.0, 1.0]
            } else {
                fade_now
            };
            CutItem::Fade(FadeKey {
                time,
                color,
                ease: Ease::Linear,
            })
        }
        CutsceneTrack::Weather { cues } => {
            // Rain, then storm, then clear again: the usual way it goes.
            let times: Vec<f32> = cues.iter().map(|c| c.time).collect();
            let preset = match before(&times).map(|i| cues[i].preset.as_str()) {
                None | Some("clear") => "rain",
                Some("rain") => "storm",
                Some(_) => "clear",
            };
            CutItem::Weather(WeatherCue {
                time,
                preset: preset.into(),
                fade: 5.0,
            })
        }
    };
    // An item already at that time is replaced.
    let same = (0..item_count(track)).find(|&i| {
        item_time(track, i).is_some_and(|x| (x - time).abs() < 1e-4)
            && !matches!(
                track,
                CutsceneTrack::Audio { .. } | CutsceneTrack::Events { .. }
            )
    });
    match same {
        Some(i) => {
            put_item(track, i, it.clone());
        }
        None => {
            push_item(track, it.clone());
        }
    }
    cut.tidy();
    find_items(cut, &[(t, it)]).into_iter().next()
}

/// Sets the ease of the selected shots, fade keys and letterbox keys.
pub fn set_ease(cut: &mut Cutscene, sel: &BTreeSet<CutSel>, ease: Ease) {
    for s in sel {
        match cut.tracks.get_mut(s.track) {
            Some(CutsceneTrack::Camera { shots }) => {
                if let Some(shot) = shots.get_mut(s.item) {
                    shot.ease = ease;
                }
            }
            Some(CutsceneTrack::Fade { keys }) => {
                if let Some(k) = keys.get_mut(s.item) {
                    k.ease = ease;
                }
            }
            Some(CutsceneTrack::Letterbox { keys }) => {
                if let Some(k) = keys.get_mut(s.item) {
                    k.ease = ease;
                }
            }
            _ => {}
        }
    }
}

/// A field of the selected item in the side panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutField {
    /// When it starts.
    Time,
    /// A shot's eye (x, y, z).
    Eye(u8),
    /// A shot's target (x, y, z).
    Target(u8),
    /// A shot's field of view.
    Fov,
    /// The entity a shot looks through.
    Through,
    /// A shot's blend from the previous one.
    Blend,
    /// A shot's or fade key's ease.
    Ease,
    /// A clip to play.
    Clip,
    /// A graph state to play.
    State,
    /// The graph layer of a state.
    Layer,
    /// A clip's crossfade.
    Fade,
    /// A clip's playback speed.
    Speed,
    /// A sound file.
    Sound,
    /// A sound's volume.
    Volume,
    /// A sound's pitch.
    Pitch,
    /// A sound's fade in.
    FadeIn,
    /// A sound's fade out.
    FadeOut,
    /// A sound's or line's duration.
    Duration,
    /// A video cue's op.
    Op,
    /// An event's name.
    Name,
    /// A line's text.
    Text,
    /// A fade key's colour (r, g, b, a).
    Color(u8),
    /// The preset a weather cue turns to.
    Preset,
    /// How far a letterbox key brings the bars in.
    Amount,
    /// An inner cutscene's file.
    File,
}

/// An on/off setting of the selected item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutToggle {
    /// A clip or sound loops.
    Looping,
    /// A sound keeps playing after the cutscene.
    Keep,
    /// A visibility key shows (or hides).
    Visible,
}

/// A number as the side panel shows it: up to 4 decimals, no trailing
/// zeros.
#[must_use]
pub fn num(v: f32) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.to_string()
    }
}

/// The side panel's fields for item `i` of `track`: what, its label and
/// its value as text.
#[must_use]
pub fn fields(track: &CutsceneTrack, i: usize) -> Vec<(CutField, &'static str, String)> {
    let Some(it) = item(track, i) else {
        return Vec::new();
    };
    let label = if matches!(it, CutItem::Keys { .. } | CutItem::Inner { .. }) {
        "Start"
    } else {
        "Time"
    };
    let mut out = vec![(CutField::Time, label, num(it.time()))];
    match it {
        CutItem::Shot(s) => {
            out.push((CutField::Through, "Through", s.through.clone()));
            if s.through.is_empty() {
                for (a, v) in s.eye.iter().enumerate() {
                    #[allow(clippy::cast_possible_truncation)]
                    out.push((
                        CutField::Eye(a as u8),
                        ["Eye X", "Eye Y", "Eye Z"][a],
                        num(*v),
                    ));
                }
                for (a, v) in s.target.iter().enumerate() {
                    #[allow(clippy::cast_possible_truncation)]
                    out.push((
                        CutField::Target(a as u8),
                        ["Look X", "Look Y", "Look Z"][a],
                        num(*v),
                    ));
                }
            }
            out.push((CutField::Fov, "FOV", num(s.fov)));
            out.push((CutField::Blend, "Blend", num(s.blend)));
            out.push((CutField::Ease, "Ease", s.ease.name()));
        }
        CutItem::Anim(a) => {
            out.push((CutField::Clip, "Clip", a.clip.clone()));
            out.push((CutField::State, "State", a.state.clone()));
            if !a.state.is_empty() {
                out.push((CutField::Layer, "Layer", a.layer.clone()));
            }
            out.push((CutField::Fade, "Crossfade", num(a.fade)));
            out.push((CutField::Speed, "Speed", num(a.speed)));
        }
        CutItem::Keys { clip, .. } => {
            out.push((CutField::Duration, "Length", num(clip.duration())));
        }
        CutItem::Sound(s) => {
            out.push((CutField::Sound, "Sound", s.sound.clone()));
            out.push((CutField::Volume, "Volume", num(s.volume)));
            out.push((CutField::Pitch, "Pitch", num(s.pitch)));
            out.push((CutField::FadeIn, "Fade In", num(s.fade_in)));
            out.push((CutField::FadeOut, "Fade Out", num(s.fade_out)));
            out.push((CutField::Duration, "Duration", num(s.duration)));
        }
        CutItem::Video(v) => out.push((CutField::Op, "Do", v.op.name().to_string())),
        CutItem::Vis(_) => {}
        CutItem::Event(e) => out.push((CutField::Name, "Name", e.name.clone())),
        CutItem::Line(l) => {
            out.push((CutField::Text, "Text", l.text.clone()));
            out.push((CutField::Duration, "Duration", num(l.duration)));
        }
        CutItem::Fade(k) => {
            for (c, v) in k.color.iter().enumerate() {
                #[allow(clippy::cast_possible_truncation)]
                out.push((
                    CutField::Color(c as u8),
                    ["R", "G", "B", "Alpha"][c],
                    num(*v),
                ));
            }
            out.push((CutField::Ease, "Ease", k.ease.name()));
        }
        CutItem::Weather(c) => {
            out.push((CutField::Preset, "Preset", c.preset.clone()));
            out.push((CutField::Fade, "Fade", num(c.fade)));
        }
        CutItem::Bars(k) => {
            out.push((CutField::Amount, "Bars", num(k.amount)));
            out.push((CutField::Ease, "Ease", k.ease.name()));
        }
        CutItem::Inner { file, .. } => out.push((CutField::File, "File", file)),
    }
    out
}

/// The on/off settings item `i` of `track` has, with their state.
#[must_use]
pub fn toggles(track: &CutsceneTrack, i: usize) -> Vec<(CutToggle, &'static str, bool)> {
    match item(track, i) {
        Some(CutItem::Anim(a)) => vec![(CutToggle::Looping, "Loops", a.looping)],
        Some(CutItem::Sound(s)) => vec![
            (CutToggle::Looping, "Loops", s.looping),
            (CutToggle::Keep, "Keeps playing after", s.keep),
        ],
        Some(CutItem::Vis(k)) => vec![(CutToggle::Visible, "Shows (off: hides)", k.visible)],
        _ => Vec::new(),
    }
}

/// Flips an on/off setting of item `i` of track `t`.
pub fn toggle(cut: &mut Cutscene, t: usize, i: usize, which: CutToggle) {
    let Some(track) = cut.tracks.get_mut(t) else {
        return;
    };
    let Some(mut it) = item(track, i) else {
        return;
    };
    match (&mut it, which) {
        (CutItem::Anim(a), CutToggle::Looping) => a.looping = !a.looping,
        (CutItem::Sound(s), CutToggle::Looping) => s.looping = !s.looping,
        (CutItem::Sound(s), CutToggle::Keep) => s.keep = !s.keep,
        (CutItem::Vis(k), CutToggle::Visible) => k.visible = !k.visible,
        _ => return,
    }
    put_item(track, i, it);
}

/// The ease called `name`.
///
/// # Errors
/// There's no ease called that.
pub fn ease_named(name: &str) -> Result<Ease, String> {
    Ease::from_name(name.trim()).ok_or_else(|| {
        format!(
            "\"{}\" isn't an ease: try linear, smooth, in_out_sine, out_cubic, step",
            name.trim()
        )
    })
}

/// Sets a field of item `i` of track `t` from the side panel's text.
///
/// # Errors
/// The text doesn't fit the field (the message says what would).
#[allow(clippy::too_many_lines)]
pub fn set_field(
    cut: &mut Cutscene,
    t: usize,
    i: usize,
    field: CutField,
    text: &str,
) -> Result<(), String> {
    let number = || {
        super::eval_number(text)
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("\"{}\" isn't a number", text.trim()))
    };
    let track = cut.tracks.get_mut(t).ok_or("no such track")?;
    let mut it = item(track, i).ok_or("no such item")?;
    let word = text.trim().to_string();
    match (&mut it, field) {
        (_, CutField::Time) => it.set_time(tidy(number()?)),
        (CutItem::Shot(s), CutField::Eye(a)) => s.eye[usize::from(a).min(2)] = number()?,
        (CutItem::Shot(s), CutField::Target(a)) => s.target[usize::from(a).min(2)] = number()?,
        (CutItem::Shot(s), CutField::Fov) => s.fov = number()?.clamp(1.0, 179.0),
        (CutItem::Shot(s), CutField::Through) => s.through = word,
        (CutItem::Shot(s), CutField::Blend) => s.blend = tidy(number()?),
        (CutItem::Shot(s), CutField::Ease) => s.ease = ease_named(&word)?,
        (CutItem::Fade(k), CutField::Ease) => k.ease = ease_named(&word)?,
        (CutItem::Bars(k), CutField::Ease) => k.ease = ease_named(&word)?,
        (CutItem::Bars(k), CutField::Amount) => k.amount = number()?.clamp(0.0, 1.0),
        (CutItem::Inner { file, length, .. }, CutField::File) => {
            let path = word.replace('\\', "/");
            if !path.is_empty() && !path.to_ascii_lowercase().ends_with(EXTENSION) {
                return Err(format!("\"{word}\" isn't a cutscene (a {EXTENSION} file)"));
            }
            *file = path;
            *length = 0.0;
        }
        (CutItem::Anim(a), CutField::Clip) => {
            a.clip = word;
            if !a.clip.is_empty() {
                a.state.clear();
                a.layer.clear();
            }
        }
        (CutItem::Anim(a), CutField::State) => {
            a.state = word;
            if !a.state.is_empty() {
                a.clip.clear();
            }
        }
        (CutItem::Anim(a), CutField::Layer) => a.layer = word,
        (CutItem::Anim(a), CutField::Fade) => a.fade = tidy(number()?),
        (CutItem::Anim(a), CutField::Speed) => a.speed = number()?,
        (CutItem::Keys { clip, start }, CutField::Duration) => {
            let _ = start;
            clip.length = tidy(number()?);
        }
        (CutItem::Sound(s), CutField::Sound) => s.sound = word.replace('\\', "/"),
        (CutItem::Sound(s), CutField::Volume) => s.volume = number()?.max(0.0),
        (CutItem::Sound(s), CutField::Pitch) => s.pitch = number()?.max(0.01),
        (CutItem::Sound(s), CutField::FadeIn) => s.fade_in = tidy(number()?),
        (CutItem::Sound(s), CutField::FadeOut) => s.fade_out = tidy(number()?),
        (CutItem::Sound(s), CutField::Duration) => s.duration = tidy(number()?),
        (CutItem::Video(v), CutField::Op) => {
            v.op = VideoOp::from_name(&word.to_ascii_lowercase()).ok_or_else(|| {
                format!("\"{word}\" isn't a video cue: play, pause, resume, stop")
            })?;
        }
        (CutItem::Event(e), CutField::Name) => {
            if word.is_empty() || word.contains(char::is_whitespace) {
                return Err("An event's name is one word (scripts hear cutscene:<name>)".into());
            }
            if RESERVED_EVENTS.contains(&word.as_str()) {
                return Err(format!(
                    "\"{word}\" is taken by the cutscene's own news (started, skipped, stopped, \
                     finished)"
                ));
            }
            e.name = word;
        }
        (CutItem::Line(l), CutField::Text) => l.text = text.to_string(),
        (CutItem::Line(l), CutField::Duration) => l.duration = tidy(number()?),
        (CutItem::Fade(k), CutField::Color(c)) => {
            k.color[usize::from(c).min(3)] = number()?.clamp(0.0, 1.0);
        }
        (CutItem::Weather(c), CutField::Preset) => {
            let name = word.to_ascii_lowercase();
            if automata_renderer::Weather::preset(&name).is_none() {
                return Err(format!(
                    "\"{word}\" isn't a weather preset: {}",
                    weather_presets().join(", ")
                ));
            }
            c.preset = name;
        }
        (CutItem::Weather(c), CutField::Fade) => c.fade = tidy(number()?),
        _ => return Err("that field doesn't belong to this item".into()),
    }
    put_item(track, i, it);
    cut.tidy();
    Ok(())
}

/// Renames the entity track `t` is bound to.
pub fn set_track_entity(cut: &mut Cutscene, t: usize, name: &str) -> bool {
    let name = name.trim().to_string();
    match cut.tracks.get_mut(t) {
        Some(
            CutsceneTrack::Animation { entity, .. }
            | CutsceneTrack::Keyframes { entity, .. }
            | CutsceneTrack::Video { entity, .. }
            | CutsceneTrack::Visibility { entity, .. },
        ) if !name.is_empty() => {
            *entity = name;
            true
        }
        _ => false,
    }
}

/// Keys `property` of the entity `name` at cutscene time `time`: in the
/// first Keyframes track bound to it (made when there's none), or, for
/// `"visible"`, in its Visibility track. Returns the item keyed.
pub fn record_key(
    cut: &mut Cutscene,
    name: &str,
    property: &str,
    time: f32,
    value: KeyValue,
) -> Option<CutSel> {
    let time = tidy(time);
    if property == "visible" {
        let visible = value.to_array()[0] > 0.5;
        let t =
            match cut.tracks.iter().position(
                |tr| matches!(tr, CutsceneTrack::Visibility { entity, .. } if entity == name),
            ) {
                Some(t) => t,
                None => {
                    cut.tracks.push(new_track("Visibility", name)?);
                    cut.tracks.len() - 1
                }
            };
        let CutsceneTrack::Visibility { keys, .. } = &mut cut.tracks[t] else {
            return None;
        };
        let key = VisKey { time, visible };
        match keys.iter_mut().find(|k| (k.time - time).abs() < 1e-4) {
            Some(k) => *k = key,
            None => keys.push(key),
        }
        cut.tidy();
        return find_items(cut, &[(t, CutItem::Vis(key))])
            .into_iter()
            .next();
    }
    let t = match cut
        .tracks
        .iter()
        .position(|tr| matches!(tr, CutsceneTrack::Keyframes { entity, .. } if entity == name))
    {
        Some(t) => t,
        None => {
            // A new track starts at its first key.
            let mut track = new_track("Keyframes", name)?;
            if let CutsceneTrack::Keyframes { start, .. } = &mut track {
                *start = time;
            }
            cut.tracks.push(track);
            cut.tracks.len() - 1
        }
    };
    let CutsceneTrack::Keyframes { start, clip, .. } = &mut cut.tracks[t] else {
        return None;
    };
    if time < *start {
        // Keys before the clip starts move its start back.
        let shift = *start - time;
        for track in &mut clip.tracks {
            for k in &mut track.keys {
                k.time = tidy(k.time + shift);
            }
        }
        for e in &mut clip.events {
            e.time = tidy(e.time + shift);
        }
        if clip.length > 0.0 {
            clip.length = tidy(clip.length + shift);
        }
        *start = time;
    }
    let local = tidy(time - *start);
    super::key_editor::set_key(clip, "", property, local, value);
    if clip.length > 0.0 && local > clip.length {
        clip.length = local;
    }
    Some(CutSel::new(t, 0))
}

// ---------------------------------------------------------------------------
// The preview: what the scene shows at a time, from the document.

/// The first entity called `name`.
fn named(doc: &Document, name: &str) -> Option<u64> {
    if name.is_empty() {
        return None;
    }
    doc.entities
        .iter()
        .find(|e| e.data.name.as_deref() == Some(name))
        .map(|e| e.id)
}

/// Per entity, the keyframed properties and visibility the cutscene
/// gives it at `time` (see [`Document::set_pose`]). Keyframes tracks
/// that haven't started leave their entities alone; after their clip
/// ends they hold its end. Entities before their first visibility key
/// keep their own.
#[must_use]
pub fn poses_at(cut: &Cutscene, doc: &Document, time: f32) -> Vec<(u64, Vec<(String, KeyValue)>)> {
    let mut out: Vec<(u64, Vec<(String, KeyValue)>)> = Vec::new();
    let mut push = |id: u64, prop: &str, value: KeyValue| {
        let entry = (prop.to_string(), value);
        match out.iter_mut().find(|(i, _)| *i == id) {
            Some((_, list)) => {
                list.retain(|(p, _)| p != prop);
                list.push(entry);
            }
            None => out.push((id, vec![entry])),
        }
    };
    for track in &cut.tracks {
        match track {
            CutsceneTrack::Keyframes {
                entity,
                start,
                clip,
            } => {
                if time < *start {
                    continue;
                }
                let duration = clip.duration();
                let mut local = time - start;
                if clip.looping && duration > 0.0 && local > duration {
                    local %= duration;
                } else {
                    local = local.min(duration);
                }
                for ct in &clip.tracks {
                    if ct.property.starts_with("bone.") {
                        continue;
                    }
                    let who = if ct.target.is_empty() {
                        entity
                    } else {
                        &ct.target
                    };
                    let (Some(id), Some(value)) = (named(doc, who), ct.value_at(local)) else {
                        continue;
                    };
                    push(id, &ct.property, value);
                }
            }
            CutsceneTrack::Visibility { entity, keys } => {
                let Some(key) = keys.iter().rev().find(|k| k.time <= time) else {
                    continue;
                };
                if let Some(id) = named(doc, entity) {
                    push(id, "visible", KeyValue::Bool(key.visible));
                }
            }
            _ => {}
        }
    }
    // The weather the cues have made by now, from the scene's own (as it
    // is without the pose) on its Environment.
    if let Some((id, rest)) = doc
        .entities
        .iter()
        .find(|e| e.data.environment.is_some())
        .and_then(|e| Some((e.id, doc.rest_data(e.id)?.environment?.weather)))
    {
        if let Some(weather) = cut.weather_at(&rest, time) {
            for (name, values) in automata_scene::weather_fields(&weather) {
                let value = match values.as_slice() {
                    [v] => KeyValue::Float(*v),
                    [r, g, b] => KeyValue::Vec3([*r, *g, *b]),
                    _ => continue,
                };
                push(id, &format!("weather.{name}"), value);
            }
        }
    }
    out
}

/// A clip the preview shows on a character: entity id, clip name, seconds
/// into it and whether it loops.
pub type ClipPose = (u64, String, f32, bool);

/// The clip each Animation track's character is in at `time` (graph
/// states aren't previewed).
#[must_use]
pub fn clips_at(cut: &Cutscene, doc: &Document, time: f32) -> Vec<ClipPose> {
    let mut out: Vec<ClipPose> = Vec::new();
    for track in &cut.tracks {
        let CutsceneTrack::Animation { entity, clips } = track else {
            continue;
        };
        let Some(item) = clips
            .iter()
            .rev()
            .find(|c| c.time <= time && !c.clip.is_empty())
        else {
            continue;
        };
        let Some(id) = named(doc, entity) else {
            continue;
        };
        out.retain(|(i, ..)| *i != id);
        out.push((
            id,
            item.clip.clone(),
            (time - item.time) * item.speed,
            item.looping,
        ));
    }
    out
}

/// Where a shot looks from and at, and its field of view: its own eye and
/// target, or through an entity (its camera, or along its −Z axis).
fn shot_view(doc: &Document, shot: &Shot) -> Option<(Vec3, Vec3, f32)> {
    if shot.through.is_empty() {
        return Some((Vec3::from(shot.eye), Vec3::from(shot.target), shot.fov));
    }
    let id = named(doc, &shot.through)?;
    let e = &doc.entities[doc.index_of(id)?];
    if let Some(cam) = e.data.camera_3d {
        return Some((cam.position, cam.target, cam.fov_y_degrees));
    }
    let m = doc.world_matrix(e)?;
    let eye = m.transform_point3(Vec3::ZERO);
    let forward = m.transform_vector3(Vec3::NEG_Z).normalize_or(Vec3::NEG_Z);
    Some((eye, eye + forward * 10.0, shot.fov))
}

/// The cutscene camera at `time` (`None` before its first shot), as the
/// game would see it.
#[must_use]
pub fn camera_at(cut: &Cutscene, doc: &Document, time: f32) -> Option<automata_renderer::Camera3D> {
    let sample = cut.camera_at(time)?;
    let to = shot_view(doc, sample.to);
    let (eye, target, fov) = match (sample.from.and_then(|s| shot_view(doc, s)), to) {
        (Some(a), Some(b)) => {
            let w = sample.weight;
            (a.0.lerp(b.0, w), a.1.lerp(b.1, w), a.2 + (b.2 - a.2) * w)
        }
        (a, b) => b.or(a)?,
    };
    let mut cam = automata_renderer::Camera3D::new(eye, target);
    cam.fov_y_degrees = fov.clamp(1.0, 179.0);
    if (cam.target - cam.position).length_squared() < 1e-8 {
        cam.target = cam.position + Vec3::NEG_Z;
    }
    Some(cam)
}

// ---------------------------------------------------------------------------
// The panel's state.

/// A pointer drag in the Timeline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum CutDrag {
    /// The playhead follows the pointer.
    Scrub,
    /// The selection moves in time by `dt` (written on release).
    Move {
        /// Where the press was (x).
        from_x: f32,
        /// Seconds moved so far.
        dt: f32,
        /// Whether it has moved at all.
        moved: bool,
    },
    /// An item's right edge follows the pointer (written on release).
    Trim {
        /// The item.
        sel: CutSel,
        /// The live end.
        end: f32,
        /// Whether it has moved at all.
        moved: bool,
    },
    /// A box selects what it covers.
    Box {
        /// Where it started.
        from: (f32, f32),
        /// Whether the press added to the selection.
        adding: bool,
    },
    /// The view scrolls in time.
    Pan {
        /// The pointer's last x.
        last_x: f32,
    },
}

/// A text field of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutProp {
    /// Where the playhead is (seconds).
    Playhead,
    /// The cutscene's length (0: until its last item).
    Length,
    /// The entity a track is bound to.
    Entity(usize),
    /// A field of the selected item.
    Field(CutField),
}

/// A panel command (from its buttons, menus and keys).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TimeAction {
    /// Play or pause the preview.
    PlayPause,
    /// Put the playhead at the start.
    ToStart,
    /// Put the playhead at the end.
    ToEnd,
    /// Step one frame back (-1) or forward (1).
    Step(i8),
    /// Turn recording on or off.
    Record,
    /// Look through the cutscene camera in the scene view, or stop.
    LookThrough,
    /// Add a track of [`KINDS`]`[n]` (bound to the selected entity when
    /// it takes one).
    AddTrack(usize),
    /// Remove a track and its items.
    RemoveTrack(usize),
    /// Add an item to a track at the playhead.
    AddItem(usize),
    /// Add a camera shot where the editor view is, at the playhead.
    AddShotFromView,
    /// Move the selected shot to where the editor view is.
    ShotFromView,
    /// Give the selected shots and fade keys an ease.
    Ease(Ease),
    /// Flip an on/off setting of the selected item.
    Toggle(CutToggle),
    /// Set the selected video cue's op: play, pause, resume, stop.
    VideoOp(usize),
    /// Set the selected sound's file (from the ▾ menu's list).
    Sound(usize),
    /// Set the selected weather cue's preset, by index in
    /// [`weather_presets`].
    WeatherPreset(usize),
    /// Remove the selection.
    Delete,
    /// Copy the selected items.
    Copy,
    /// Copy and remove the selected items.
    Cut,
    /// Paste copied items at the playhead.
    Paste,
    /// Select every item.
    SelectAll,
    /// Open another of the scene's cutscenes, by index in the picker.
    Open(usize),
    /// Set the selected inner cutscene's file (from the ▾ menu's list).
    InnerFile(usize),
    /// Open track `n`'s inner cutscene.
    OpenInner(usize),
    /// Make a new cutscene file.
    New,
    /// Write the cutscene to its file.
    Save,
    /// Open the cutscene's file in a text tab.
    EditText,
    /// Undo the last edit.
    Undo,
    /// Redo the last undone edit.
    Redo,
}

/// What the Timeline draws over the scene view while looking through.
#[derive(Debug, Clone, PartialEq)]
pub struct TimelineOverlay {
    /// The fade colour (alpha 0: clear).
    pub fade: [f32; 4],
    /// The subtitle showing.
    pub subtitle: Option<String>,
    /// How far the letterbox bars are in, 0 to 1.
    pub letterbox: f32,
}

/// The panel's state.
pub struct Timeline {
    /// The cutscene file (absolute) and how the scene writes it.
    pub(super) path: Option<PathBuf>,
    pub(super) rel: String,
    /// The file's text: the truth.
    pub(super) text: String,
    /// The text as last saved or loaded.
    saved: String,
    /// What the text reads as.
    pub(super) parsed: Result<Cutscene, String>,
    undo: Vec<String>,
    redo: Vec<String>,
    /// The last edit was part of a gesture: edits continuing it share
    /// its undo step.
    gesture: bool,
    disk: Option<SystemTime>,
    checked: Option<Instant>,
    /// The playhead (seconds).
    pub time: f32,
    /// Whether the preview plays.
    pub playing: bool,
    /// Whether edits to named entities become keys.
    pub recording: bool,
    /// Whether the scene view looks through the cutscene camera.
    pub look: bool,
    /// The editor view before looking through (put back after).
    look_view: Option<ViewCamera>,
    /// The view looking through set last (moving the view stops it).
    look_set: Option<ViewCamera>,
    /// What's selected.
    pub(super) sel: BTreeSet<CutSel>,
    /// The time at the sheet's left edge and pixels per second.
    pub(super) start: f32,
    pub(super) zoom: f32,
    /// Fit the cutscene into view on the next draw.
    pub(super) refit: bool,
    /// Rows scrolled off the top.
    pub(super) scroll: f32,
    pub(super) drag: Option<CutDrag>,
    clipboard: Vec<Copied>,
    /// Whether the panel has the keyboard (after a click in it).
    pub(super) focused: bool,
    /// The playing cutscene's time during Play (when it's this one).
    pub(super) live: Option<f32>,
    /// The scene's cutscenes the picker offered.
    pub(super) offer: Vec<PathBuf>,
    /// The project's sounds the ▾ menu offered.
    pub(super) sound_offer: Vec<String>,
    /// The project's cutscenes an inner cutscene's ▾ menu offered.
    pub(super) inner_offer: Vec<String>,
    /// The selected Cutscene Player's file last opened by selecting it.
    followed: Option<PathBuf>,
    /// Whether the "turn on Record" hint was shown.
    hinted: bool,
    /// Where the panel was drawn last.
    pub(super) body: Option<Rect>,
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            path: None,
            rel: String::new(),
            text: String::new(),
            saved: String::new(),
            parsed: Err(String::new()),
            undo: Vec::new(),
            redo: Vec::new(),
            gesture: false,
            disk: None,
            checked: None,
            time: 0.0,
            playing: false,
            recording: false,
            look: false,
            look_view: None,
            look_set: None,
            sel: BTreeSet::new(),
            start: 0.0,
            zoom: 80.0,
            refit: true,
            scroll: 0.0,
            drag: None,
            clipboard: Vec::new(),
            focused: false,
            live: None,
            offer: Vec::new(),
            sound_offer: Vec::new(),
            inner_offer: Vec::new(),
            followed: None,
            hinted: false,
            body: None,
        }
    }
}

impl Timeline {
    /// Whether nothing was copied.
    pub(super) fn clipboard_is_empty(&self) -> bool {
        self.clipboard.is_empty()
    }
}

// ---------------------------------------------------------------------------
// The panel's plumbing on `Ui`.

impl Ui {
    /// Whether the Timeline tab is showing.
    #[must_use]
    pub fn timeline_shown(&self) -> bool {
        self.panels.show_bottom && self.bottom_tab == BottomTab::Timeline
    }

    /// The cutscene the Timeline edits, as it reads (`None` without one
    /// or when it doesn't read).
    #[must_use]
    pub fn cutscene(&self) -> Option<&Cutscene> {
        self.timeline.path.as_ref()?;
        self.timeline.parsed.as_ref().ok()
    }

    /// The cutscene file the Timeline edits.
    #[must_use]
    pub fn timeline_path(&self) -> Option<&Path> {
        self.timeline.path.as_deref()
    }

    /// Whether the cutscene has unsaved edits.
    #[must_use]
    pub fn timeline_dirty(&self) -> bool {
        self.timeline.path.is_some() && self.timeline.text != self.timeline.saved
    }

    /// Whether the Timeline has the keyboard.
    #[must_use]
    pub fn timeline_focused(&self) -> bool {
        self.timeline.focused && self.timeline_shown()
    }

    /// The playhead (seconds) and selection.
    #[must_use]
    pub fn timeline_state(&self) -> (f32, Vec<CutSel>) {
        (
            self.timeline.time,
            self.timeline.sel.iter().copied().collect(),
        )
    }

    /// Whether edits to named entities become keys in the cutscene now.
    #[must_use]
    pub fn timeline_recording(&self) -> bool {
        self.timeline.recording
            && self.timeline_shown()
            && self.play == PlayState::Editing
            && self.cutscene().is_some()
    }

    /// Opens cutscene file `path` in the Timeline (saving the one shown
    /// before) and shows the panel.
    pub fn open_cutscene(&mut self, path: &Path) {
        self.panels.show_bottom = true;
        self.bottom_tab = BottomTab::Timeline;
        if self.timeline.path.as_deref() == Some(path) {
            return;
        }
        self.timeline_save_if_dirty();
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                self.log(
                    LogLevel::Error,
                    format!("Couldn't read {}: {e}", path.display()),
                );
                return;
            }
        };
        let k = &mut self.timeline;
        k.path = Some(path.to_path_buf());
        k.rel = super::anim_editor::scene_path(path);
        k.parsed = Cutscene::parse(&text);
        k.saved.clone_from(&text);
        k.text = text;
        k.undo.clear();
        k.redo.clear();
        k.gesture = false;
        k.disk = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        k.time = 0.0;
        k.playing = false;
        k.sel.clear();
        k.drag = None;
        k.refit = true;
        k.scroll = 0.0;
    }

    /// Writes the cutscene to its file. Returns false when it couldn't.
    pub fn timeline_save(&mut self) -> bool {
        let Some(path) = self.timeline.path.clone() else {
            return false;
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match std::fs::write(&path, &self.timeline.text) {
            Ok(()) => {
                self.timeline.saved.clone_from(&self.timeline.text);
                self.timeline.disk = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                self.files_changed(None);
                true
            }
            Err(e) => {
                self.log(
                    LogLevel::Error,
                    format!("Couldn't save {}: {e}", path.display()),
                );
                false
            }
        }
    }

    /// Saves the cutscene if it has unsaved edits (before Play, with the
    /// scene, when another opens).
    pub fn timeline_save_if_dirty(&mut self) {
        if self.timeline_dirty() && self.timeline_save() {
            let rel = self.timeline.rel.clone();
            self.log(LogLevel::Info, format!("Saved {rel}"));
        }
    }

    /// Once a frame: selecting an entity with a Cutscene Player opens its
    /// cutscene (while the tab shows), a saved file changed on disk is
    /// read again, and Look Through keeps the view on the cutscene camera.
    pub(super) fn timeline_frame(&mut self, doc: &Document) {
        if self.play == PlayState::Editing && self.timeline_shown() {
            let file = doc
                .selected_index()
                .and_then(|i| doc.entities[i].data.cutscene_player.as_ref())
                .map(|c| c.file.trim().to_string())
                .filter(|f| automata_assets::cutscene::is_cutscene_path(Path::new(f)));
            if let Some(file) = file {
                // Only when the selection's cutscene changes (the picker
                // can show another while it stays selected).
                let path = doc.resolve(&file);
                if self.timeline.followed.as_ref() != Some(&path) {
                    if path.is_file() {
                        self.open_cutscene(&path);
                    }
                    self.timeline.followed = Some(path);
                }
            }
            self.timeline_check_disk();
        }
        self.timeline_look(doc);
    }

    /// Reads the cutscene again when its saved file changed on disk
    /// (checked twice a second).
    fn timeline_check_disk(&mut self) {
        let Some(path) = self.timeline.path.clone() else {
            return;
        };
        if self
            .timeline
            .checked
            .is_some_and(|t| t.elapsed().as_millis() < 500)
        {
            return;
        }
        self.timeline.checked = Some(Instant::now());
        let stamp = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if stamp == self.timeline.disk || self.timeline_dirty() {
            return;
        }
        self.timeline.disk = stamp;
        if let Ok(text) = std::fs::read_to_string(&path) {
            if text != self.timeline.text {
                let k = &mut self.timeline;
                k.undo.push(std::mem::take(&mut k.text));
                k.redo.clear();
                k.parsed = Cutscene::parse(&text);
                k.saved.clone_from(&text);
                k.text = text;
                k.gesture = false;
                if let Ok(cut) = &k.parsed {
                    k.sel = valid_selection(cut, &k.sel);
                }
            }
        }
    }

    /// Look Through: the editor view follows the cutscene camera at the
    /// playhead (or during Play, where it's at). Orbiting or panning the
    /// view, hiding the panel or closing the cutscene stops it.
    fn timeline_look(&mut self, doc: &Document) {
        if !self.timeline.look {
            return;
        }
        if let Some(set) = self.timeline.look_set {
            if self.camera != set {
                // The view was moved: stop following, keep the view.
                self.timeline.look = false;
                self.timeline.look_set = None;
                self.timeline.look_view = None;
                self.camera.fov = crate::view::VIEW_FOV;
                return;
            }
        }
        let editing = self.play == PlayState::Editing;
        let cam = if editing && self.timeline_shown() {
            self.played_cutscene(doc)
                .map(|(cut, _)| (camera_at(&cut, doc, self.timeline.time), true))
        } else {
            None
        };
        match cam {
            Some((Some(c), _)) => {
                let mut view = ViewCamera::from_camera3d(&c);
                view.fov = c.fov_y_degrees;
                self.camera = view;
                self.timeline.look_set = Some(view);
            }
            Some((None, _)) => {
                // Before the first shot: the view stays where it is.
                self.timeline.look_set = Some(self.camera);
            }
            None => self.timeline_stop_look(),
        }
    }

    /// Stops looking through the cutscene camera (the view goes back to
    /// where it was).
    pub(super) fn timeline_stop_look(&mut self) {
        self.timeline.look = false;
        self.timeline.look_set = None;
        if let Some(view) = self.timeline.look_view.take() {
            self.camera = view;
        }
        self.camera.fov = crate::view::VIEW_FOV;
    }

    /// Opens track `t`'s inner cutscene in the Timeline (saving this one
    /// first): double-clicking its bar, or its Open button.
    pub(super) fn timeline_open_inner(&mut self, doc: &Document, t: usize) {
        let file = match self.cutscene().and_then(|c| c.tracks.get(t)) {
            Some(CutsceneTrack::Cutscene { file, .. }) => file.trim().to_string(),
            _ => return,
        };
        if file.is_empty() {
            self.log(
                LogLevel::Warn,
                "This Cutscene track names no file yet: pick one in the side panel",
            );
            return;
        }
        let path = doc.resolve(&file);
        if path.is_file() {
            self.open_cutscene(&path);
        } else {
            self.log(LogLevel::Warn, format!("There's no cutscene at {file}"));
        }
    }

    /// Reads an inner cutscene for the previews: `file` relative to the
    /// scene's folder, through the shared cache.
    fn inner_loader(
        doc: &Document,
    ) -> impl FnMut(&str) -> Result<std::sync::Arc<Cutscene>, String> + '_ {
        move |file: &str| {
            automata_assets::load_cutscene(&doc.resolve(file).to_string_lossy())
                .map_err(|e| e.to_string())
        }
    }

    /// The cutscene with a drag in progress applied, and its inner
    /// cutscenes' lengths filled in (what the sheet shows).
    pub(super) fn shown_cutscene(&self, doc: &Document) -> Option<Cutscene> {
        let mut cut = self.raw_shown_cutscene()?;
        let rel = self.timeline.rel.clone();
        let _ = cut.fill_inner_lengths(&rel, &mut Self::inner_loader(doc));
        Some(cut)
    }

    /// The cutscene as it plays, inner cutscenes [expanded](Cutscene::expanded)
    /// into it (what the scene view shows), and what went wrong inside.
    pub(super) fn played_cutscene(&self, doc: &Document) -> Option<(Cutscene, Vec<String>)> {
        let cut = self.raw_shown_cutscene()?;
        if !cut.has_inner() {
            return Some((cut, Vec::new()));
        }
        let rel = self.timeline.rel.clone();
        Some(cut.expanded_from(&rel, &mut Self::inner_loader(doc)))
    }

    /// The cutscene with a drag in progress applied.
    fn raw_shown_cutscene(&self) -> Option<Cutscene> {
        let mut cut = self.cutscene()?.clone();
        match self.timeline.drag {
            Some(CutDrag::Move {
                dt, moved: true, ..
            }) => {
                move_items(&mut cut, &self.timeline.sel, dt);
            }
            Some(CutDrag::Trim {
                sel,
                end,
                moved: true,
            }) => {
                if let Some(track) = cut.tracks.get_mut(sel.track) {
                    set_trim_end(track, sel.item, end);
                }
            }
            _ => {}
        }
        Some(cut)
    }

    /// The keyframed properties and visibility the scene view shows while
    /// the Timeline is open (see [`Document::set_pose`]). Empty when it's
    /// hidden, has no cutscene, or during Play.
    #[must_use]
    pub fn timeline_poses(&self, doc: &Document) -> Vec<(u64, Vec<(String, KeyValue)>)> {
        if !self.timeline_shown() || self.play != PlayState::Editing {
            return Vec::new();
        }
        self.played_cutscene(doc)
            .map(|(cut, _)| poses_at(&cut, doc, self.timeline.time))
            .unwrap_or_default()
    }

    /// The clips the scene view shows characters in (see
    /// [`clips_at`]); empty like [`Self::timeline_poses`].
    #[must_use]
    pub fn timeline_clips(&self, doc: &Document) -> Vec<ClipPose> {
        if !self.timeline_shown() || self.play != PlayState::Editing {
            return Vec::new();
        }
        self.played_cutscene(doc)
            .map(|(cut, _)| clips_at(&cut, doc, self.timeline.time))
            .unwrap_or_default()
    }

    /// The fade colour, subtitle and letterbox bars (0 to 1) drawn over
    /// the scene view while looking through the cutscene camera.
    #[must_use]
    pub fn timeline_overlay(&self, doc: &Document) -> Option<TimelineOverlay> {
        if !self.timeline.look || !self.timeline_shown() || self.play != PlayState::Editing {
            return None;
        }
        let (cut, _) = self.played_cutscene(doc)?;
        let t = self.timeline.time;
        Some(TimelineOverlay {
            fade: cut.fade_at(t).unwrap_or([0.0; 4]),
            subtitle: cut.subtitle_at(t).map(str::to_string),
            letterbox: cut.letterbox_at(t),
        })
    }

    /// Records edits as keys at the playhead: `edits` lists entity ids,
    /// properties (`"visible"` for Hidden) and their new values. Entities
    /// are keyed by name (unnamed ones can't be). A drag's edits share one
    /// undo step. Returns how many keys were set.
    pub fn timeline_record(&mut self, doc: &Document, edits: &[(u64, String, KeyValue)]) -> usize {
        let time = self.timeline.time;
        let mut keyed: Vec<(String, String, KeyValue)> = Vec::new();
        let mut unnamed = false;
        for (id, prop, value) in edits {
            match doc
                .index_of(*id)
                .and_then(|i| doc.entities[i].data.name.clone())
            {
                Some(name) => keyed.push((name, prop.clone(), crate::keyed_props::tidy(*value))),
                None => unnamed = true,
            }
        }
        if unnamed && keyed.is_empty() {
            self.log(
                LogLevel::Warn,
                "The Timeline keys entities by name: give this one a name to record it",
            );
        }
        if keyed.is_empty() {
            return 0;
        }
        let merge = self.raw.down;
        let mut placed = BTreeSet::new();
        self.edit_cutscene(merge, |cut| {
            for (name, prop, value) in &keyed {
                placed.extend(record_key(cut, name, prop, time, *value));
            }
        });
        if !placed.is_empty() {
            self.timeline.sel = placed;
        }
        keyed.len()
    }

    /// A one-time hint when an entity the cutscene poses is edited
    /// without recording (the cutscene's value stays on screen).
    pub fn timeline_hint_record(&mut self) {
        if !self.timeline.hinted {
            self.timeline.hinted = true;
            self.log(
                LogLevel::Info,
                "That entity is posed by the cutscene in the Timeline: turn on Record (●) \
                 there to key it, or hide the panel to edit the scene's value",
            );
        }
    }

    /// Advances a playing preview by `dt` seconds (it stops at the end).
    pub fn timeline_tick(&mut self, dt: f32) {
        if !self.timeline.playing || self.play != PlayState::Editing {
            return;
        }
        let Some(length) = self.cutscene().map(Cutscene::duration) else {
            self.timeline.playing = false;
            return;
        };
        let t = self.timeline.time + dt.clamp(0.0, 0.1);
        if t >= length {
            self.timeline.time = length;
            self.timeline.playing = false;
        } else {
            self.timeline.time = t;
        }
    }

    /// Puts the playhead at `t` seconds (stopping a preview).
    pub fn timeline_seek(&mut self, t: f32) {
        self.timeline.time = t.max(0.0);
        self.timeline.playing = false;
    }

    /// Shows where the playing cutscene is during Play (`None`: this one
    /// isn't playing).
    pub fn set_timeline_live(&mut self, live: Option<f32>) {
        self.timeline.live = live;
    }

    /// Changes the cutscene: `f` edits a copy; a real change rewrites the
    /// text as one undo step (or, with `merge`, joins the gesture's).
    /// Returns whether it changed.
    pub(super) fn edit_cutscene(&mut self, merge: bool, f: impl FnOnce(&mut Cutscene)) -> bool {
        if self.play != PlayState::Editing {
            return false;
        }
        let Ok(before) = &self.timeline.parsed else {
            return false;
        };
        let mut cut = before.clone();
        f(&mut cut);
        cut.tidy();
        if cut == *before {
            return false;
        }
        let text = cut.to_ron();
        let k = &mut self.timeline;
        if !(merge && k.gesture) {
            k.undo.push(std::mem::take(&mut k.text));
            k.redo.clear();
        }
        k.gesture = merge;
        k.text = text;
        k.sel = valid_selection(&cut, &k.sel);
        k.parsed = Ok(cut);
        true
    }

    /// Ends a gesture: the next edit takes its own undo step.
    pub(super) fn timeline_end_gesture(&mut self) {
        self.timeline.gesture = false;
    }

    fn timeline_set_text(&mut self, text: String) {
        let k = &mut self.timeline;
        k.parsed = Cutscene::parse(&text);
        k.text = text;
        k.gesture = false;
        if let Ok(cut) = &k.parsed {
            k.sel = valid_selection(cut, &k.sel);
        }
    }

    /// Undoes the last cutscene edit.
    pub fn timeline_undo(&mut self) -> bool {
        let Some(text) = self.timeline.undo.pop() else {
            return false;
        };
        let now = std::mem::take(&mut self.timeline.text);
        self.timeline.redo.push(now);
        self.timeline_set_text(text);
        true
    }

    /// Redoes the last undone cutscene edit.
    pub fn timeline_redo(&mut self) -> bool {
        let Some(text) = self.timeline.redo.pop() else {
            return false;
        };
        let now = std::mem::take(&mut self.timeline.text);
        self.timeline.undo.push(now);
        self.timeline_set_text(text);
        true
    }

    /// The selected entity's name, when it has one.
    fn selected_name(doc: &Document) -> Option<String> {
        doc.selected_index()
            .and_then(|i| doc.entities[i].data.name.clone())
    }

    /// What a new item borrows: the view, the entity's clip, whether it's
    /// hidden.
    fn add_context(&self, doc: &Document, track: Option<&CutsceneTrack>) -> AddContext {
        let cam = self.camera.to_camera3d();
        let entity = track
            .map(CutsceneTrack::entity)
            .filter(|e| !e.is_empty())
            .and_then(|name| {
                doc.entities
                    .iter()
                    .find(|e| e.data.name.as_deref() == Some(name))
            });
        AddContext {
            view: (
                cam.position.to_array().map(tidy_signed),
                cam.target.to_array().map(tidy_signed),
                self.camera.fov,
            ),
            clip: entity
                .and_then(|e| e.data.animation.as_ref())
                .map(|a| a.clip.clone())
                .filter(|c| !c.is_empty()),
            hidden: entity.is_some_and(|e| doc.rest_data(e.id).is_some_and(|d| d.hidden)),
        }
    }

    /// Runs a panel command.
    #[allow(clippy::too_many_lines)]
    pub fn timeline_action(&mut self, a: TimeAction, doc: &Document) {
        let time = self.timeline.time;
        let sel = self.timeline.sel.clone();
        match a {
            TimeAction::PlayPause => {
                let length = self.cutscene().map_or(0.0, Cutscene::duration);
                if !self.timeline.playing && self.timeline.time >= length - 1e-4 {
                    self.timeline.time = 0.0;
                }
                self.timeline.playing = !self.timeline.playing && self.cutscene().is_some();
            }
            TimeAction::ToStart => {
                self.timeline.time = 0.0;
                self.timeline.playing = false;
            }
            TimeAction::ToEnd => {
                self.timeline.time = self.cutscene().map_or(0.0, Cutscene::duration);
                self.timeline.playing = false;
            }
            TimeAction::Step(dir) => {
                let frame = (self.timeline.time * FPS).round() + f32::from(dir);
                self.timeline.time = (frame / FPS).max(0.0);
                self.timeline.playing = false;
            }
            TimeAction::Record => {
                self.timeline.recording = !self.timeline.recording;
                self.timeline.playing = false;
            }
            TimeAction::LookThrough => {
                if self.timeline.look {
                    self.timeline_stop_look();
                } else if self.cutscene().is_some() {
                    self.timeline.look = true;
                    self.timeline.look_view = Some(self.camera);
                    self.timeline.look_set = None;
                    if self.camera.two_d {
                        self.camera.set_two_d(false);
                    }
                    self.timeline_look(doc);
                }
            }
            TimeAction::AddTrack(n) => {
                let Some(kind) = KINDS.get(n) else {
                    return;
                };
                let entity = if needs_entity(kind) {
                    match Self::selected_name(doc) {
                        Some(name) => name,
                        None => {
                            self.log(
                                LogLevel::Warn,
                                format!(
                                    "Select a named entity first: a {kind} track drives it by name"
                                ),
                            );
                            return;
                        }
                    }
                } else {
                    String::new()
                };
                let Some(track) = new_track(kind, &entity) else {
                    return;
                };
                let mut at = None;
                self.edit_cutscene(false, |c| {
                    c.tracks.push(track);
                    at = Some(c.tracks.len() - 1);
                });
                if let Some(t) = at {
                    // A new track starts with an item where it makes sense.
                    if !matches!(kind, &"Keyframes" | &"Events" | &"Subtitles") {
                        self.timeline_action(TimeAction::AddItem(t), doc);
                    }
                }
            }
            TimeAction::RemoveTrack(t) => {
                self.edit_cutscene(false, |c| {
                    if t < c.tracks.len() {
                        c.tracks.remove(t);
                    }
                });
                self.timeline.sel.clear();
            }
            TimeAction::AddItem(t) => {
                let ctx = self.add_context(doc, self.cutscene().and_then(|c| c.tracks.get(t)));
                if matches!(
                    self.cutscene().and_then(|c| c.tracks.get(t)),
                    Some(CutsceneTrack::Keyframes { .. })
                ) {
                    self.log(
                        LogLevel::Info,
                        "Keyframes tracks take keys by recording: turn on Record (●) and move \
                         or change the entity at the playhead",
                    );
                    return;
                }
                let mut placed = None;
                self.edit_cutscene(false, |c| placed = add_item(c, t, time, &ctx));
                if let Some(s) = placed {
                    self.timeline.sel = BTreeSet::from([s]);
                }
            }
            TimeAction::AddShotFromView => {
                let ctx = self.add_context(doc, None);
                let mut placed = None;
                self.edit_cutscene(false, |c| {
                    let t = match c
                        .tracks
                        .iter()
                        .position(|t| matches!(t, CutsceneTrack::Camera { .. }))
                    {
                        Some(t) => t,
                        None => {
                            c.tracks
                                .insert(0, CutsceneTrack::Camera { shots: Vec::new() });
                            0
                        }
                    };
                    placed = add_item(c, t, time, &ctx);
                });
                if let Some(s) = placed {
                    self.timeline.sel = BTreeSet::from([s]);
                }
            }
            TimeAction::ShotFromView => {
                let ctx = self.add_context(doc, None);
                let (eye, target, fov) = ctx.view;
                self.edit_cutscene(false, |c| {
                    for s in &sel {
                        if let Some(CutsceneTrack::Camera { shots }) = c.tracks.get_mut(s.track) {
                            if let Some(shot) = shots.get_mut(s.item) {
                                shot.eye = eye;
                                shot.target = target;
                                shot.fov = fov;
                                shot.through.clear();
                            }
                        }
                    }
                });
            }
            TimeAction::Ease(ease) => {
                self.edit_cutscene(false, |c| set_ease(c, &sel, ease));
            }
            TimeAction::Toggle(which) => {
                if let Some(s) = sel.iter().next().copied().filter(|_| sel.len() == 1) {
                    self.edit_cutscene(false, |c| toggle(c, s.track, s.item, which));
                }
            }
            TimeAction::VideoOp(i) => {
                let name = ["play", "pause", "resume", "stop"].get(i).copied();
                if let (Some(name), Some(_)) = (name, sel.iter().next()) {
                    self.commit_cut_prop(CutProp::Field(CutField::Op), name);
                }
            }
            TimeAction::Sound(i) => {
                if let Some(path) = self.timeline.sound_offer.get(i).cloned() {
                    self.commit_cut_prop(CutProp::Field(CutField::Sound), &path);
                }
            }
            TimeAction::WeatherPreset(i) => {
                if let (Some(name), Some(_)) = (weather_presets().get(i), sel.iter().next()) {
                    self.commit_cut_prop(CutProp::Field(CutField::Preset), name);
                }
            }
            TimeAction::Delete => {
                self.edit_cutscene(false, |c| delete_items(c, &sel));
                self.timeline.sel.clear();
            }
            TimeAction::Copy | TimeAction::Cut => {
                if let Some(cut) = self.cutscene() {
                    let copied = copy_items(cut, &sel);
                    if !copied.is_empty() {
                        self.timeline.clipboard = copied;
                    }
                }
                if a == TimeAction::Cut {
                    self.edit_cutscene(false, |c| {
                        let items: BTreeSet<CutSel> = sel
                            .iter()
                            .copied()
                            .filter(|s| {
                                !matches!(
                                    c.tracks.get(s.track),
                                    Some(
                                        CutsceneTrack::Keyframes { .. }
                                            | CutsceneTrack::Cutscene { .. }
                                    )
                                )
                            })
                            .collect();
                        delete_items(c, &items);
                    });
                    self.timeline.sel.clear();
                }
            }
            TimeAction::Paste => {
                let copied = self.timeline.clipboard.clone();
                let mut placed = BTreeSet::new();
                if self.edit_cutscene(false, |c| placed = paste_items(c, &copied, time)) {
                    self.timeline.sel = placed;
                }
            }
            TimeAction::SelectAll => {
                if let Some(cut) = self.cutscene() {
                    self.timeline.sel = select_all(cut);
                }
            }
            TimeAction::Open(i) => {
                if let Some(path) = self.timeline.offer.get(i).cloned() {
                    self.open_cutscene(&path);
                }
            }
            TimeAction::InnerFile(i) => {
                if let Some(file) = self.timeline.inner_offer.get(i).cloned() {
                    self.commit_cut_prop(CutProp::Field(CutField::File), &file);
                }
            }
            TimeAction::OpenInner(t) => self.timeline_open_inner(doc, t),
            TimeAction::New => {
                self.open_file_dialog(super::menus::DialogKind::ChooseCutscene, Some(doc));
            }
            TimeAction::Save => {
                if self.timeline_save() {
                    let rel = self.timeline.rel.clone();
                    self.log(LogLevel::Info, format!("Saved {rel}"));
                }
            }
            TimeAction::EditText => {
                self.timeline_save_if_dirty();
                if let Some(path) = self.timeline.path.clone() {
                    self.out.push(super::Intent::OpenScript(path));
                }
            }
            TimeAction::Undo => {
                self.timeline_undo();
            }
            TimeAction::Redo => {
                self.timeline_redo();
            }
        }
    }

    /// A key while the Timeline has the keyboard. Returns whether it used
    /// it.
    pub fn timeline_key(&mut self, a: TimeAction, doc: &Document) -> bool {
        if !self.timeline_focused() {
            return false;
        }
        self.timeline_action(a, doc);
        true
    }

    /// Applies a panel text field.
    pub(super) fn commit_cut_prop(&mut self, prop: CutProp, text: &str) {
        let number = super::eval_number(text);
        let sel = self.timeline.sel.clone();
        let one = (sel.len() == 1)
            .then(|| sel.iter().next().copied())
            .flatten();
        match prop {
            CutProp::Playhead => {
                if let Some(t) = number {
                    self.timeline.time = t.max(0.0);
                    self.timeline.playing = false;
                }
            }
            CutProp::Length => {
                let v = if text.trim().is_empty() {
                    Some(0.0)
                } else {
                    number
                };
                if let Some(v) = v {
                    self.edit_cutscene(false, |c| c.length = tidy(v));
                }
            }
            CutProp::Entity(t) => {
                let name = text.trim().to_string();
                self.edit_cutscene(false, |c| {
                    set_track_entity(c, t, &name);
                });
            }
            CutProp::Field(field) => {
                let Some(s) = one else {
                    return;
                };
                if field == CutField::Time {
                    // Moving it keeps it selected where time sorts it.
                    let (Some(t), Some(now)) = (
                        number,
                        self.cutscene()
                            .and_then(|c| item_time(c.tracks.get(s.track)?, s.item)),
                    ) else {
                        return;
                    };
                    let mut moved = BTreeSet::new();
                    self.edit_cutscene(false, |c| {
                        moved = move_items(c, &sel, t.max(0.0) - now);
                    });
                    self.timeline.sel = moved;
                    return;
                }
                let mut error = None;
                self.edit_cutscene(false, |c| {
                    if let Err(e) = set_field(c, s.track, s.item, field, text) {
                        error = Some(e);
                    }
                });
                if let Some(e) = error {
                    self.log(LogLevel::Warn, e);
                }
            }
        }
    }
}

/// `v` rounded to a thousandth (shots keep tidy numbers).
fn tidy_signed(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;
    use automata_assets::cutscene::{AnimItem, SoundItem};

    #[test]
    fn letterbox_keys_bring_the_bars_in_then_out() {
        let mut cut = Cutscene::new();
        cut.tracks.push(new_track("Letterbox", "").unwrap());
        let ctx = AddContext::default();
        let first = add_item(&mut cut, 0, 1.0, &ctx).unwrap();
        assert_eq!(item_label(&cut.tracks[0], first.item), "100%");
        // In: the next key takes them out, and the one after brings them in.
        add_item(&mut cut, 0, 5.0, &ctx).unwrap();
        add_item(&mut cut, 0, 7.0, &ctx).unwrap();
        let amounts: Vec<f32> = match &cut.tracks[0] {
            CutsceneTrack::Letterbox { keys } => keys.iter().map(|k| k.amount).collect(),
            _ => panic!(),
        };
        assert_eq!(amounts, vec![1.0, 0.0, 1.0]);
        assert!(!has_bars(&cut.tracks[0]), "keys are diamonds");
        set_field(&mut cut, 0, 1, CutField::Amount, "0.25").unwrap();
        set_field(&mut cut, 0, 2, CutField::Amount, "4").unwrap();
        set_ease(&mut cut, &BTreeSet::from([CutSel::new(0, 0)]), Ease::Smooth);
        let names: Vec<_> = fields(&cut.tracks[0], 0).into_iter().map(|f| f.1).collect();
        assert_eq!(names, vec!["Time", "Bars", "Ease"]);
        match &cut.tracks[0] {
            CutsceneTrack::Letterbox { keys } => {
                assert_eq!(keys[0].ease, Ease::Smooth);
                assert_eq!(keys[1].amount, 0.25);
                assert_eq!(keys[2].amount, 1.0, "clamped");
            }
            _ => panic!(),
        }
        assert!(KINDS.contains(&"Letterbox") && KINDS.contains(&"Cutscene"));
    }

    #[test]
    fn a_cutscene_track_holds_one_inner_cutscene() {
        let mut cut = Cutscene::new();
        cut.tracks.push(new_track("Camera", "").unwrap());
        cut.tracks.push(new_track("Cutscene", "").unwrap());
        assert_eq!(track_label(&cut.tracks[1]), "Cutscene");
        assert_eq!(item_count(&cut.tracks[1]), 1);
        assert!(has_bars(&cut.tracks[1]));
        assert_eq!(add_item(&mut cut, 1, 2.0, &AddContext::default()), None);
        assert_eq!(item_label(&cut.tracks[1], 0), "(no cutscene)");
        let err = set_field(&mut cut, 1, 0, CutField::File, "door.clip.ron").unwrap_err();
        assert!(err.contains("isn't a cutscene"), "{err}");
        set_field(
            &mut cut,
            1,
            0,
            CutField::File,
            "cutscenes\\Door.cutscene.ron",
        )
        .unwrap();
        set_field(&mut cut, 1, 0, CutField::Time, "2.5").unwrap();
        assert_eq!(track_label(&cut.tracks[1]), "Cutscene · Door");
        assert_eq!(
            fields(&cut.tracks[1], 0),
            vec![
                (CutField::Time, "Start", "2.5".to_string()),
                (
                    CutField::File,
                    "File",
                    "cutscenes/Door.cutscene.ron".to_string()
                ),
            ]
        );
        // Unknown length: a one-second bar; known: its length.
        assert_eq!(
            item_span(&cut.tracks[1], 0, 9.0, &mut |_| None),
            Some((2.5, 3.5))
        );
        if let CutsceneTrack::Cutscene { length, .. } = &mut cut.tracks[1] {
            *length = 4.0;
        }
        assert_eq!(
            item_span(&cut.tracks[1], 0, 9.0, &mut |_| None),
            Some((2.5, 6.5))
        );
        // Moving it moves its start; deleting it removes the track.
        let sel = move_items(&mut cut, &BTreeSet::from([CutSel::new(1, 0)]), 0.5);
        assert_eq!(item_time(&cut.tracks[1], 0), Some(3.0));
        delete_items(&mut cut, &sel);
        assert_eq!(cut.tracks.len(), 1);
        assert_eq!(inner_name("a/b/Intro.Cutscene.ron"), "Intro");
        assert_eq!(inner_name("odd.ron"), "odd.ron");
    }

    /// Two shots, a sound, an event, a line and a fade.
    fn scene() -> Cutscene {
        let mut cut = Cutscene::new();
        let mut far = Shot::new(0.0, [0.0, 2.0, 9.0], [0.0, 1.0, 0.0]);
        far.fov = 45.0;
        let mut near = Shot::new(2.0, [0.0, 1.5, 3.0], [0.0, 1.5, 0.0]);
        near.blend = 1.0;
        cut.tracks.push(CutsceneTrack::Camera {
            shots: vec![far, near],
        });
        let mut thump = SoundItem::new(1.0, "sounds/thump.ogg");
        thump.duration = 0.5;
        cut.tracks.push(CutsceneTrack::Audio {
            sounds: vec![thump],
        });
        cut.tracks.push(CutsceneTrack::Events {
            events: vec![EventItem {
                time: 3.0,
                name: "applause".into(),
            }],
        });
        cut.tracks.push(CutsceneTrack::Subtitles {
            lines: vec![Line {
                time: 0.5,
                duration: 2.0,
                text: "Hello".into(),
            }],
        });
        cut.tidy();
        cut
    }

    fn no_sounds(_: &str) -> Option<f32> {
        None
    }

    #[test]
    fn items_move_trim_copy_paste_and_delete() {
        let mut cut = scene();
        // Moving the second shot before the first re-sorts the track and
        // the selection follows it.
        let sel = BTreeSet::from([CutSel::new(0, 1)]);
        let moved = move_items(&mut cut, &sel, -2.5);
        assert_eq!(
            moved,
            BTreeSet::from([CutSel::new(0, 1)]),
            "after the one at 0"
        );
        let CutsceneTrack::Camera { shots } = &cut.tracks[0] else {
            panic!()
        };
        assert_eq!(shots[1].time, 0.0, "clamped at 0");
        let moved = move_items(&mut cut, &BTreeSet::from([CutSel::new(0, 0)]), 1.25);
        assert_eq!(moved, BTreeSet::from([CutSel::new(0, 1)]));
        let CutsceneTrack::Camera { shots } = &cut.tracks[0] else {
            panic!()
        };
        assert_eq!(shots[0].eye, [0.0, 1.5, 3.0]);
        // Shots run until the next one; the last until the end.
        assert_eq!(
            item_span(&cut.tracks[0], 0, 4.0, &mut no_sounds),
            Some((0.0, 1.25))
        );
        assert_eq!(
            item_span(&cut.tracks[0], 1, 4.0, &mut no_sounds),
            Some((1.25, 4.0))
        );
        // Trimming: a shot's handle is its blend, a line's its duration.
        set_trim_end(&mut cut.tracks[0], 1, 2.0);
        assert_eq!(trim_end(&cut.tracks[0], 1, &mut no_sounds), Some(2.0));
        let CutsceneTrack::Camera { shots } = &cut.tracks[0] else {
            panic!()
        };
        assert_eq!(shots[1].blend, 0.75);
        set_trim_end(&mut cut.tracks[0], 1, 0.5);
        assert_eq!(
            trim_end(&cut.tracks[0], 1, &mut no_sounds),
            Some(1.25),
            "never before it"
        );
        set_trim_end(&mut cut.tracks[3], 0, 3.0);
        assert_eq!(
            item_span(&cut.tracks[3], 0, 9.0, &mut no_sounds),
            Some((0.5, 3.0))
        );
        // A sound with a duration is a bar that long; one without asks.
        assert_eq!(
            item_span(&cut.tracks[1], 0, 9.0, &mut no_sounds),
            Some((1.0, 1.5))
        );
        let mut lengths = |_: &str| Some(4.0);
        set_trim_end(&mut cut.tracks[1], 0, 1.0); // never shorter than a frame
        let CutsceneTrack::Audio { sounds } = &cut.tracks[1] else {
            panic!()
        };
        assert!((sounds[0].duration - 1.0 / FPS).abs() < 1e-3);
        let mut playing_out = sounds[0].clone();
        playing_out.duration = 0.0;
        let track = CutsceneTrack::Audio {
            sounds: vec![playing_out],
        };
        assert_eq!(item_span(&track, 0, 9.0, &mut lengths), Some((1.0, 5.0)));
        // Copy and paste keep spacing, into the tracks they came from.
        let both = BTreeSet::from([CutSel::new(2, 0), CutSel::new(3, 0)]);
        let copied = copy_items(&cut, &both);
        assert_eq!(copied.len(), 2);
        let pasted = paste_items(&mut cut, &copied, 10.0);
        assert_eq!(pasted.len(), 2);
        let times: Vec<f32> = pasted
            .iter()
            .map(|s| item_time(&cut.tracks[s.track], s.item).unwrap())
            .collect();
        assert!(times.contains(&10.0) && times.contains(&12.5), "{times:?}");
        // Deleting a Keyframes clip removes its track.
        cut.tracks.push(new_track("Keyframes", "Lamp").unwrap());
        let last = cut.tracks.len() - 1;
        delete_items(
            &mut cut,
            &BTreeSet::from([CutSel::new(last, 0), CutSel::new(2, 0)]),
        );
        assert!(!cut
            .tracks
            .iter()
            .any(|t| matches!(t, CutsceneTrack::Keyframes { .. })));
        assert_eq!(item_count(&cut.tracks[2]), 1, "one of the two events went");
        assert_eq!(select_all(&cut).len(), 2 + 1 + 1 + 2);
    }

    #[test]
    fn new_items_borrow_from_the_editor() {
        let mut cut = scene();
        let ctx = AddContext {
            view: ([1.0, 2.0, 3.0], [0.0, 1.0, 0.0], 35.0),
            clip: Some("idle".into()),
            hidden: true,
        };
        // A shot where the view is.
        let s = add_item(&mut cut, 0, 4.0, &ctx).unwrap();
        let Some(CutItem::Shot(shot)) = item(&cut.tracks[s.track], s.item) else {
            panic!()
        };
        assert_eq!((shot.eye, shot.fov), ([1.0, 2.0, 3.0], 35.0));
        // An item at the same time replaces the one there.
        add_item(&mut cut, 0, 4.0, &ctx).unwrap();
        assert_eq!(item_count(&cut.tracks[0]), 3);
        // Events get names of their own (never the cutscene's news).
        let e = add_item(&mut cut, 2, 1.0, &ctx).unwrap();
        assert_eq!(timeline_label(&cut, e), "event");
        cut.tracks.push(CutsceneTrack::Events {
            events: vec![EventItem {
                time: 0.0,
                name: "finished".into(),
            }],
        });
        assert_eq!(unique_event(&cut, "finished"), "finished_2");
        // Visibility flips: a hidden entity's first key shows it.
        cut.tracks.push(new_track("Visibility", "Actor").unwrap());
        let v = cut.tracks.len() - 1;
        add_item(&mut cut, v, 1.0, &ctx).unwrap();
        add_item(&mut cut, v, 2.0, &ctx).unwrap();
        let CutsceneTrack::Visibility { keys, .. } = &cut.tracks[v] else {
            panic!()
        };
        assert_eq!(
            keys.iter().map(|k| k.visible).collect::<Vec<_>>(),
            [true, false]
        );
        // Animation starts from the entity's own clip.
        cut.tracks.push(new_track("Animation", "Actor").unwrap());
        let a = cut.tracks.len() - 1;
        let s = add_item(&mut cut, a, 0.5, &ctx).unwrap();
        assert_eq!(timeline_label(&cut, s), "idle");
        // A fade starts black, then keys the colour it has there.
        cut.tracks.push(new_track("Fade", "").unwrap());
        let f = cut.tracks.len() - 1;
        add_item(&mut cut, f, 0.0, &ctx).unwrap();
        let s = add_item(&mut cut, f, 1.0, &ctx).unwrap();
        let Some(CutItem::Fade(k)) = item(&cut.tracks[s.track], s.item) else {
            panic!()
        };
        assert_eq!(k.color, [0.0, 0.0, 0.0, 1.0]);
        // Keyframes tracks take keys by recording instead.
        cut.tracks.push(new_track("Keyframes", "Lamp").unwrap());
        let k = cut.tracks.len() - 1;
        assert!(add_item(&mut cut, k, 1.0, &ctx).is_none());
    }

    fn timeline_label(cut: &Cutscene, s: CutSel) -> String {
        item_label(&cut.tracks[s.track], s.item)
    }

    #[test]
    fn fields_read_and_write_with_checks() {
        let mut cut = scene();
        let f = fields(&cut.tracks[0], 1);
        assert!(f.iter().any(|(k, _, v)| *k == CutField::Blend && v == "1"));
        assert!(f.iter().any(|(k, _, _)| *k == CutField::Eye(2)));
        set_field(&mut cut, 0, 1, CutField::Eye(2), "2 + 2").unwrap();
        set_field(&mut cut, 0, 1, CutField::Fov, "500").unwrap();
        set_field(&mut cut, 0, 1, CutField::Ease, "out_cubic").unwrap();
        let Some(CutItem::Shot(s)) = item(&cut.tracks[0], 1) else {
            panic!()
        };
        assert_eq!(
            (s.eye[2], s.fov, s.ease.name()),
            (4.0, 179.0, "out_cubic".into())
        );
        assert!(set_field(&mut cut, 0, 1, CutField::Ease, "wobbly").is_err());
        assert!(set_field(&mut cut, 0, 1, CutField::Fov, "wide").is_err());
        // Looking through an entity hides the eye fields.
        set_field(&mut cut, 0, 1, CutField::Through, "Close Up").unwrap();
        assert!(!fields(&cut.tracks[0], 1)
            .iter()
            .any(|(k, _, _)| matches!(k, CutField::Eye(_))));
        // Event names: one word, not the cutscene's own news.
        assert!(set_field(&mut cut, 2, 0, CutField::Name, "stopped").is_err());
        assert!(set_field(&mut cut, 2, 0, CutField::Name, "two words").is_err());
        set_field(&mut cut, 2, 0, CutField::Name, "bow").unwrap();
        // A clip and a state exclude each other.
        cut.tracks.push(CutsceneTrack::Animation {
            entity: "Actor".into(),
            clips: vec![AnimItem {
                time: 0.0,
                clip: "wave".into(),
                state: String::new(),
                layer: String::new(),
                fade: 0.2,
                speed: 1.0,
                looping: false,
            }],
        });
        let a = cut.tracks.len() - 1;
        set_field(&mut cut, a, 0, CutField::State, "dance").unwrap();
        let Some(CutItem::Anim(item_now)) = item(&cut.tracks[a], 0) else {
            panic!()
        };
        assert_eq!(
            (item_now.clip.as_str(), item_now.state.as_str()),
            ("", "dance")
        );
        toggle(&mut cut, a, 0, CutToggle::Looping);
        assert!(toggles(&cut.tracks[a], 0)[0].2);
        // A field that isn't the item's is refused.
        assert!(set_field(&mut cut, a, 0, CutField::Volume, "1").is_err());
        assert!(set_track_entity(&mut cut, a, "Hero"));
        assert_eq!(cut.tracks[a].entity(), "Hero");
        assert!(
            !set_track_entity(&mut cut, 0, "Hero"),
            "the camera has none"
        );
    }

    #[test]
    fn recording_keys_by_name_in_cutscene_time() {
        let mut cut = Cutscene::new();
        // The first key makes a Keyframes track starting there.
        record_key(
            &mut cut,
            "Lamp",
            "point_light.intensity",
            2.0,
            KeyValue::Float(5.0),
        )
        .unwrap();
        record_key(
            &mut cut,
            "Lamp",
            "point_light.intensity",
            3.0,
            KeyValue::Float(1.0),
        )
        .unwrap();
        // A key before it moves the start back, keeping keys in place.
        record_key(
            &mut cut,
            "Lamp",
            "point_light.intensity",
            1.0,
            KeyValue::Float(0.0),
        )
        .unwrap();
        let CutsceneTrack::Keyframes {
            start,
            clip,
            entity,
        } = &cut.tracks[0]
        else {
            panic!()
        };
        assert_eq!((entity.as_str(), *start), ("Lamp", 1.0));
        let times: Vec<f32> = clip.tracks[0].keys.iter().map(|k| k.time).collect();
        assert_eq!(times, [0.0, 1.0, 2.0]);
        assert!(!clip.looping, "a cutscene's keys play once");
        // Hidden keys a Visibility track.
        record_key(&mut cut, "Actor", "visible", 1.5, KeyValue::Bool(true)).unwrap();
        record_key(&mut cut, "Actor", "visible", 1.5, KeyValue::Bool(false)).unwrap();
        let CutsceneTrack::Visibility { keys, .. } = &cut.tracks[1] else {
            panic!()
        };
        assert_eq!(keys.len(), 1, "the same time is replaced");
        assert!(!keys[0].visible);
        // It reads back the same.
        let again = Cutscene::parse(&cut.to_ron()).unwrap();
        assert_eq!(again, cut);
    }

    /// A stage: a Lamp, an Actor and a camera called Close Up.
    fn stage() -> Document {
        let mut doc = Document::new();
        let lamp = doc.add_entity_named("Lamp");
        doc.entities[lamp].data.point_light = Some(automata_scene::PointLight::default());
        doc.add_entity_named("Actor");
        let cam = doc.add_entity_named("Close Up");
        doc.entities[cam].data.camera_3d = Some(automata_renderer::Camera3D {
            fov_y_degrees: 30.0,
            ..automata_renderer::Camera3D::new(Vec3::new(0.0, 1.6, 2.0), Vec3::new(0.0, 1.6, 0.0))
        });
        doc
    }

    #[test]
    fn the_preview_poses_keys_visibility_clips_and_the_camera() {
        let mut doc = stage();
        let mut cut = Cutscene::new();
        for (t, v) in [(1.0, 0.0), (2.0, 10.0)] {
            record_key(
                &mut cut,
                "Lamp",
                "point_light.intensity",
                t,
                KeyValue::Float(v),
            );
        }
        record_key(&mut cut, "Actor", "visible", 0.5, KeyValue::Bool(false));
        cut.tracks.push(CutsceneTrack::Animation {
            entity: "Actor".into(),
            clips: vec![AnimItem {
                time: 1.0,
                clip: "wave".into(),
                state: String::new(),
                layer: String::new(),
                fade: 0.2,
                speed: 2.0,
                looping: false,
            }],
        });
        let mut near = Shot::new(2.0, [0.0; 3], [0.0, 0.0, -1.0]);
        near.through = "Close Up".into();
        near.blend = 1.0;
        cut.tracks.push(CutsceneTrack::Camera {
            shots: vec![Shot::new(0.0, [0.0, 2.0, 10.0], [0.0, 2.0, 0.0]), near],
        });
        let lamp = doc.entities[0].id;
        let actor = doc.entities[1].id;
        // Before the keys start: the Lamp is left alone.
        let poses = poses_at(&cut, &doc, 0.25);
        assert!(!poses.iter().any(|(id, _)| *id == lamp));
        assert!(!poses.iter().any(|(id, _)| *id == actor), "not hidden yet");
        // Half way between the keys, and hidden.
        let poses = poses_at(&cut, &doc, 1.5);
        let (_, lamp_props) = poses.iter().find(|(id, _)| *id == lamp).unwrap();
        assert_eq!(lamp_props[0].1, KeyValue::Float(5.0));
        let (_, actor_props) = poses.iter().find(|(id, _)| *id == actor).unwrap();
        assert_eq!(actor_props[0], ("visible".into(), KeyValue::Bool(false)));
        // After the clip ends it holds its last value.
        let poses = poses_at(&cut, &doc, 9.0);
        let (_, lamp_props) = poses.iter().find(|(id, _)| *id == lamp).unwrap();
        assert_eq!(lamp_props[0].1, KeyValue::Float(10.0));
        // The posed Hidden reaches the entity's data.
        let poses = poses_at(&cut, &doc, 1.5);
        doc.set_pose(&poses);
        assert!(doc.entities[1].data.hidden);
        assert!(!doc.rest_data(actor).unwrap().hidden);
        doc.end_pose();
        // The Actor waves from 1 s, at double speed.
        assert_eq!(clips_at(&cut, &doc, 0.5), Vec::new());
        assert_eq!(
            clips_at(&cut, &doc, 1.5),
            vec![(actor, "wave".to_string(), 1.0, false)]
        );
        // The camera: the first shot, then half way to the Close Up
        // camera (its own field of view), then through it.
        let cam = camera_at(&cut, &doc, 1.0).unwrap();
        assert_eq!(
            (cam.position, cam.fov_y_degrees),
            (Vec3::new(0.0, 2.0, 10.0), 60.0)
        );
        let cam = camera_at(&cut, &doc, 2.5).unwrap();
        assert!((cam.position.z - 6.0).abs() < 1e-4, "{:?}", cam.position);
        assert!((cam.fov_y_degrees - 45.0).abs() < 1e-4);
        let cam = camera_at(&cut, &doc, 5.0).unwrap();
        assert_eq!(
            (cam.position, cam.fov_y_degrees),
            (Vec3::new(0.0, 1.6, 2.0), 30.0)
        );
    }

    #[test]
    fn weather_cues_add_edit_and_pose_the_environment_while_scrubbing() {
        let mut doc = stage();
        let sky = doc.add_entity_named("Sky");
        doc.entities[sky].data.environment = Some(automata_renderer::Environment::default());
        let sky = doc.entities[sky].id;
        let mut cut = Cutscene::new();
        assert!(KINDS.contains(&"Weather") && !needs_entity("Weather"));
        cut.tracks.push(new_track("Weather", "").unwrap());
        let ctx = AddContext {
            view: ([0.0; 3], [0.0, 0.0, -1.0], 60.0),
            clip: None,
            hidden: false,
        };
        // Rain first, then a storm after rain, each fading over 5 s.
        let a = add_item(&mut cut, 0, 1.0, &ctx).unwrap();
        let b = add_item(&mut cut, 0, 8.0, &ctx).unwrap();
        assert_eq!(timeline_label(&cut, a), "Rain");
        assert_eq!(timeline_label(&cut, b), "Storm");
        assert!(has_bars(&cut.tracks[0]));
        assert_eq!(
            item_span(&cut.tracks[0], 0, 20.0, &mut |_| None),
            Some((1.0, 6.0))
        );
        // The side panel: a preset (checked) and a fade.
        let f = fields(&cut.tracks[0], 1);
        assert!(f
            .iter()
            .any(|(k, _, v)| *k == CutField::Preset && v == "storm"));
        assert!(set_field(&mut cut, 0, 1, CutField::Preset, "Drizzle").is_err());
        set_field(&mut cut, 0, 1, CutField::Preset, "Snow").unwrap();
        set_field(&mut cut, 0, 1, CutField::Fade, "2").unwrap();
        // Trimming the bar's end sets the fade.
        set_trim_end(&mut cut.tracks[0], 0, 3.0);
        let CutsceneTrack::Weather { cues } = &cut.tracks[0] else {
            panic!()
        };
        assert_eq!(
            (cues[0].fade, cues[1].preset.as_str(), cues[1].fade),
            (2.0, "snow", 2.0)
        );
        assert_eq!(Cutscene::parse(&cut.to_ron()).unwrap(), cut);
        // Scrubbing poses the Environment's weather: nothing before the
        // first cue changes it, half way through the fade is half rain.
        let rain = automata_renderer::Weather::preset("rain").unwrap();
        let at = |cut: &Cutscene, doc: &Document, t: f32, prop: &str| {
            poses_at(cut, doc, t)
                .into_iter()
                .find(|(id, _)| *id == sky)
                .and_then(|(_, props)| props.into_iter().find(|(p, _)| p == prop))
                .map(|(_, v)| v)
        };
        assert_eq!(
            at(&cut, &doc, 0.5, "weather.rain"),
            Some(KeyValue::Float(0.0))
        );
        assert_eq!(
            at(&cut, &doc, 2.0, "weather.rain"),
            Some(KeyValue::Float(rain.rain * 0.5))
        );
        assert_eq!(
            at(&cut, &doc, 12.0, "weather.snow_cover"),
            Some(KeyValue::Float(0.8))
        );
        // The pose reaches the scene view; the scene's own weather stays.
        let poses = poses_at(&cut, &doc, 5.0);
        doc.set_pose(&poses);
        let i = doc.entities.iter().position(|e| e.id == sky).unwrap();
        assert_eq!(doc.entities[i].data.environment.unwrap().weather, rain);
        assert!(doc
            .rest_data(sky)
            .unwrap()
            .environment
            .unwrap()
            .weather
            .is_clear());
        // While posed, the cues still start from the scene's own weather.
        assert_eq!(
            at(&cut, &doc, 0.5, "weather.rain"),
            Some(KeyValue::Float(0.0))
        );
        doc.end_pose();
    }
}
