//! The Animation panel: a dope sheet for keyframe clips (`.clip.ron`, see
//! [`automata_assets::key_clip`]) in the bottom dock. It edits a clip of
//! the selected entity's Animation: a row per track with its keys as
//! diamonds under a time ruler, an events row, a curve view, and a side
//! panel for the selected key. Scrubbing the playhead poses the scene
//! view ([`crate::doc::Document::set_pose`]); with Record on, moving or
//! changing an animated entity (gizmo, Inspector) keys it at the playhead
//! instead of changing the scene. During Play the playhead follows the
//! running clip.
//!
//! Like the graph editor, the clip's text stays the truth: every edit
//! rewrites it (one undo step; a drag or a recorded gesture is one step),
//! and Edit as Text opens it in a tab. The clip saves with the scene, on
//! Play, when the panel switches clips, or with Ctrl+S in the panel.
//!
//! The drawing is in `key_sheet`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use automata_assets::key_clip::{key_clip_name, Ease, Key, KeyEvent, KeyValue, Track};
use automata_assets::KeyClip;

use super::{BottomTab, LogLevel, PlayState, Ui};
use crate::doc::Document;

/// Keys snap to frames of this rate (hold Alt while dragging to place
/// them freely).
pub const FPS: f32 = 30.0;

/// Something selected in the dope sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KeySel {
    /// Key `1` of track `0`.
    Key(usize, usize),
    /// An event, by index.
    Event(usize),
}

/// A key on the panel's clipboard.
#[derive(Debug, Clone, PartialEq)]
pub struct CopiedKey {
    /// The track's target (`""`: the animated entity).
    pub target: String,
    /// The track's property.
    pub property: String,
    /// Seconds after the earliest copied key.
    pub offset: f32,
    /// The value.
    pub value: KeyValue,
    /// Its ease.
    pub ease: Ease,
}

/// A pointer drag in the dope sheet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum KeyDrag {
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
    /// A box selects what it covers.
    Box {
        /// Where it started.
        from: (f32, f32),
        /// Whether the press added to the selection (Shift / Ctrl).
        adding: bool,
    },
    /// The view scrolls in time.
    Pan {
        /// The pointer's last x.
        last_x: f32,
    },
    /// A key on the curve view moves in time and value (written on
    /// release).
    Curve {
        /// Its track.
        track: usize,
        /// Its index.
        key: usize,
        /// Which part of the value (0 to 3).
        part: usize,
        /// The live time.
        time: f32,
        /// The live value of that part.
        value: f32,
        /// Whether it has moved at all.
        moved: bool,
    },
}

/// A text field of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyProp {
    /// Where the playhead is (seconds).
    Playhead,
    /// The selected key's or event's time.
    Time,
    /// A part of the selected key's value (0 to 3).
    Value(usize),
    /// The selection's ease, by name.
    Ease,
    /// The selected event's name.
    EventName,
    /// The clip's length (0: until its last key).
    Length,
}

/// A panel command (from its buttons, menus and keys).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum KeyAction {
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
    /// Show the curve view (`true`) or the dope sheet.
    Curves(bool),
    /// Give the selected keys an ease.
    Ease(Ease),
    /// Remove the selection.
    Delete,
    /// Copy the selected keys.
    Copy,
    /// Copy and remove the selected keys.
    Cut,
    /// Paste copied keys at the playhead.
    Paste,
    /// Select every key and event.
    SelectAll,
    /// Add a track from the list offered by the + Track menu.
    AddTrack(usize),
    /// Remove a track and its keys.
    RemoveTrack(usize),
    /// Key a track (or, `None`, every track) at the playhead with the
    /// value it has there.
    KeyHere(Option<usize>),
    /// Add an event at the playhead.
    AddEvent,
    /// Loop the clip or play it once.
    Looping(bool),
    /// Edit another of the entity's clip files, by index.
    Clip(usize),
    /// Make a new clip file for the entity.
    NewClip,
    /// Write the clip to its file.
    Save,
    /// Open the clip's file in a text tab.
    EditText,
    /// Undo the last clip edit.
    Undo,
    /// Redo the last undone clip edit.
    Redo,
    /// Choose a bone of the entity's model to pose with the gizmo.
    PickBone,
    /// Mirror the whole pose at the playhead.
    MirrorPose,
    /// Copy the picked bone's limb, mirrored, to the other side.
    MirrorBone,
    /// Key the keyed bones (or the picked one) back to their rest.
    RestPose,
}

/// The panel's state.
pub struct KeyEditor {
    /// The entity whose Animation plays the clip.
    pub(super) owner: Option<u64>,
    /// The clip file (absolute) and how the scene writes it.
    pub(super) path: Option<PathBuf>,
    pub(super) rel: String,
    /// The clip's text: the truth.
    pub(super) text: String,
    /// The text as last saved or loaded.
    saved: String,
    /// What the text reads as.
    pub(super) parsed: Result<KeyClip, String>,
    undo: Vec<String>,
    redo: Vec<String>,
    /// The last edit was part of a gesture (a drag, a recorded move):
    /// edits continuing it share its undo step.
    gesture: bool,
    disk: Option<SystemTime>,
    checked: Option<Instant>,
    /// The playhead (seconds).
    pub time: f32,
    /// Whether the preview plays.
    pub playing: bool,
    /// Whether edits to animated entities become keys.
    pub recording: bool,
    /// What's selected.
    pub(super) sel: BTreeSet<KeySel>,
    /// The time at the sheet's left edge and pixels per second.
    pub(super) start: f32,
    pub(super) zoom: f32,
    /// Fit the clip into view on the next draw.
    pub(super) refit: bool,
    /// Rows scrolled off the top.
    pub(super) scroll: f32,
    /// Whether the curve view shows instead of the dope sheet.
    pub(super) curves: bool,
    /// The track the curve view shows.
    pub(super) curve_track: usize,
    pub(super) drag: Option<KeyDrag>,
    clipboard: Vec<CopiedKey>,
    /// Whether the panel has the keyboard (after a click in it).
    pub(super) focused: bool,
    /// The running clip's time during Play (when it's this clip).
    pub(super) live: Option<f32>,
    /// What the + Track menu offered: target and property.
    pub(super) offer: Vec<(String, String)>,
    /// Whether the "turn on Record" hint was shown.
    hinted: bool,
    /// Where the panel was drawn last.
    pub(super) body: Option<super::Rect>,
}

impl KeyEditor {
    /// Whether nothing was copied.
    pub(super) fn clipboard_is_empty(&self) -> bool {
        self.clipboard.is_empty()
    }
}

impl Default for KeyEditor {
    fn default() -> Self {
        Self {
            owner: None,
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
            sel: BTreeSet::new(),
            start: 0.0,
            zoom: 120.0,
            refit: true,
            scroll: 0.0,
            curves: false,
            curve_track: 0,
            drag: None,
            clipboard: Vec::new(),
            focused: false,
            live: None,
            offer: Vec::new(),
            hinted: false,
            body: None,
        }
    }
}

// ---------------------------------------------------------------------------
// Clip edits, free of the interface (and tested on their own).

/// A key and where it was in its track.
type IndexedKey = (usize, Key);

/// `t` on the frame grid.
#[must_use]
pub fn snap(t: f32) -> f32 {
    (t * FPS).round() / FPS
}

/// `t` rounded to a ten-thousandth (files stay readable).
pub(super) fn tidy_time(t: f32) -> f32 {
    ((t * 10_000.0).round() / 10_000.0).max(0.0)
}

/// The selection without what `clip` doesn't have (after an undo).
#[must_use]
pub fn valid_selection(clip: &KeyClip, sel: &BTreeSet<KeySel>) -> BTreeSet<KeySel> {
    sel.iter()
        .copied()
        .filter(|s| match *s {
            KeySel::Key(t, k) => clip.tracks.get(t).is_some_and(|t| k < t.keys.len()),
            KeySel::Event(e) => e < clip.events.len(),
        })
        .collect()
}

/// Every key and event of `clip`.
#[must_use]
pub fn select_all(clip: &KeyClip) -> BTreeSet<KeySel> {
    let keys = clip
        .tracks
        .iter()
        .enumerate()
        .flat_map(|(t, track)| (0..track.keys.len()).map(move |k| KeySel::Key(t, k)));
    let events = (0..clip.events.len()).map(KeySel::Event);
    keys.chain(events).collect()
}

/// Moves the selected keys and events `dt` seconds (not before 0). A key
/// landing on another key of its track replaces it. Returns where the
/// selection went.
pub fn move_selection(clip: &mut KeyClip, sel: &BTreeSet<KeySel>, dt: f32) -> BTreeSet<KeySel> {
    let mut out = BTreeSet::new();
    for (t, track) in clip.tracks.iter_mut().enumerate() {
        if !sel
            .iter()
            .any(|s| matches!(s, KeySel::Key(st, _) if *st == t))
        {
            continue;
        }
        let (mut moved, stay): (Vec<IndexedKey>, Vec<IndexedKey>) = track
            .keys
            .iter()
            .copied()
            .enumerate()
            .partition(|(k, _)| sel.contains(&KeySel::Key(t, *k)));
        for (_, key) in &mut moved {
            key.time = tidy_time(key.time + dt);
        }
        let mut keys: Vec<(Key, bool)> = stay
            .into_iter()
            .filter(|(_, s)| !moved.iter().any(|(_, m)| (m.time - s.time).abs() < 1e-4))
            .map(|(_, k)| (k, false))
            .collect();
        keys.extend(moved.into_iter().map(|(_, k)| (k, true)));
        keys.sort_by(|a, b| a.0.time.total_cmp(&b.0.time));
        for (k, (_, was)) in keys.iter().enumerate() {
            if *was {
                out.insert(KeySel::Key(t, k));
            }
        }
        track.keys = keys.into_iter().map(|(k, _)| k).collect();
    }
    let mut events: Vec<(KeyEvent, bool)> = clip
        .events
        .drain(..)
        .enumerate()
        .map(|(i, mut e)| {
            let picked = sel.contains(&KeySel::Event(i));
            if picked {
                e.time = tidy_time(e.time + dt);
            }
            (e, picked)
        })
        .collect();
    events.sort_by(|a, b| a.0.time.total_cmp(&b.0.time));
    for (i, (_, picked)) in events.iter().enumerate() {
        if *picked {
            out.insert(KeySel::Event(i));
        }
    }
    clip.events = events.into_iter().map(|(e, _)| e).collect();
    out
}

/// Removes the selected keys and events (tracks stay, even empty).
pub fn delete_selection(clip: &mut KeyClip, sel: &BTreeSet<KeySel>) {
    for (t, track) in clip.tracks.iter_mut().enumerate() {
        let mut k = 0;
        track.keys.retain(|_| {
            let keep = !sel.contains(&KeySel::Key(t, k));
            k += 1;
            keep
        });
    }
    let mut i = 0;
    clip.events.retain(|_| {
        let keep = !sel.contains(&KeySel::Event(i));
        i += 1;
        keep
    });
}

/// The selected keys, timed from the earliest.
#[must_use]
pub fn copy_selection(clip: &KeyClip, sel: &BTreeSet<KeySel>) -> Vec<CopiedKey> {
    let keys: Vec<(&Track, Key)> = sel
        .iter()
        .filter_map(|s| match *s {
            KeySel::Key(t, k) => {
                let track = clip.tracks.get(t)?;
                Some((track, *track.keys.get(k)?))
            }
            KeySel::Event(_) => None,
        })
        .collect();
    let first = keys
        .iter()
        .map(|(_, k)| k.time)
        .fold(f32::INFINITY, f32::min);
    keys.into_iter()
        .map(|(track, k)| CopiedKey {
            target: track.target.clone(),
            property: track.property.clone(),
            offset: k.time - first,
            value: k.value,
            ease: k.ease,
        })
        .collect()
}

/// Puts copied keys on their tracks from `at` seconds (making missing
/// tracks). Returns the pasted keys.
pub fn paste(clip: &mut KeyClip, copied: &[CopiedKey], at: f32) -> BTreeSet<KeySel> {
    let placed: Vec<(String, String, f32)> = copied
        .iter()
        .map(|c| {
            let time = tidy_time(at + c.offset);
            clip.key(&c.target, &c.property, time, c.value, c.ease);
            (c.target.clone(), c.property.clone(), time)
        })
        .collect();
    find_keys(clip, &placed)
}

/// The keys at these tracks and times.
fn find_keys(clip: &KeyClip, at: &[(String, String, f32)]) -> BTreeSet<KeySel> {
    at.iter()
        .filter_map(|(target, property, time)| {
            let t = clip
                .tracks
                .iter()
                .position(|tr| tr.target == *target && tr.property == *property)?;
            let k = clip.tracks[t]
                .keys
                .iter()
                .position(|k| (k.time - time).abs() < 1e-4)?;
            Some(KeySel::Key(t, k))
        })
        .collect()
}

/// Gives the selected keys an ease.
pub fn set_ease(clip: &mut KeyClip, sel: &BTreeSet<KeySel>, ease: Ease) {
    for s in sel {
        if let KeySel::Key(t, k) = *s {
            if let Some(key) = clip.tracks.get_mut(t).and_then(|tr| tr.keys.get_mut(k)) {
                key.ease = ease;
            }
        }
    }
}

/// Keys `property` of `target` at `time` with `value`, keeping the ease
/// of a key already there. Returns the key.
pub fn set_key(
    clip: &mut KeyClip,
    target: &str,
    property: &str,
    time: f32,
    value: KeyValue,
) -> Option<KeySel> {
    let time = tidy_time(time);
    let ease = clip
        .track(target, property)
        .and_then(|t| t.keys.iter().find(|k| (k.time - time).abs() < 1e-4))
        .map_or(Ease::Linear, |k| k.ease);
    clip.key(target, property, time, value, ease);
    find_keys(clip, &[(target.to_string(), property.to_string(), time)])
        .into_iter()
        .next()
}

/// Adds an event at `time` named `base` (or `base 2`, … when taken).
/// Returns it.
pub fn add_event(clip: &mut KeyClip, time: f32, base: &str) -> KeySel {
    let name = super::anim_editor::unique(base, |n| clip.events.iter().any(|e| e.name == n));
    let time = tidy_time(time);
    clip.event(time, &name);
    let i = clip
        .events
        .iter()
        .position(|e| e.name == name)
        .unwrap_or_default();
    KeySel::Event(i)
}

/// A value with part `part` set to `v` (a flag is on above 0.5).
#[must_use]
pub fn with_part(value: KeyValue, part: usize, v: f32) -> KeyValue {
    let mut a = value.to_array();
    if let Some(slot) = a.get_mut(part) {
        *slot = v;
    }
    value.like(a)
}

/// How many parts a value has (a flag and a number have one).
#[must_use]
pub fn parts(value: KeyValue) -> usize {
    match value {
        KeyValue::Bool(_) | KeyValue::Float(_) => 1,
        KeyValue::Vec3(_) => 3,
        KeyValue::Color(_) => 4,
    }
}

/// The eases the right-click menu offers (any other by name in the side
/// panel).
pub const QUICK_EASES: [&str; 12] = [
    "step",
    "linear",
    "smooth",
    "in_sine",
    "out_sine",
    "in_out_sine",
    "in_cubic",
    "out_cubic",
    "in_out_cubic",
    "out_back",
    "out_elastic",
    "out_bounce",
];

/// What a track's row says: `"Position"`, or `"Lamp · Point Light
/// Intensity"` for another entity.
#[must_use]
pub fn track_label(track: &Track) -> String {
    let prop = crate::keyed_props::label(&track.property);
    if track.target.is_empty() {
        prop
    } else {
        format!("{} · {prop}", track.target)
    }
}

// ---------------------------------------------------------------------------
// The panel's plumbing on `Ui`.

impl Ui {
    /// Whether the Animation tab is showing.
    #[must_use]
    pub fn key_editor_shown(&self) -> bool {
        self.panels.show_bottom && self.bottom_tab == BottomTab::Animation
    }

    /// The clip the panel edits, as it reads (`None` without one or when
    /// it doesn't read).
    #[must_use]
    pub fn key_clip(&self) -> Option<&KeyClip> {
        self.keyed.path.as_ref()?;
        self.keyed.parsed.as_ref().ok()
    }

    /// The clip file the panel edits.
    #[must_use]
    pub fn key_editor_path(&self) -> Option<&Path> {
        self.keyed.path.as_deref()
    }

    /// The entity whose clip the panel edits.
    #[must_use]
    pub fn key_editor_owner(&self) -> Option<u64> {
        self.keyed.owner
    }

    /// Whether the clip has unsaved edits.
    #[must_use]
    pub fn key_editor_dirty(&self) -> bool {
        self.keyed.path.is_some() && self.keyed.text != self.keyed.saved
    }

    /// Whether the panel has the keyboard.
    #[must_use]
    pub fn key_editor_focused(&self) -> bool {
        self.keyed.focused && self.key_editor_shown()
    }

    /// The panel's playhead (seconds) and selection.
    #[must_use]
    pub fn key_editor_state(&self) -> (f32, Vec<KeySel>) {
        (self.keyed.time, self.keyed.sel.iter().copied().collect())
    }

    /// Whether edits to animated entities become keys now.
    #[must_use]
    pub fn key_recording(&self) -> bool {
        self.keyed.recording
            && self.key_editor_shown()
            && self.play == PlayState::Editing
            && self.key_clip().is_some()
    }

    /// Opens entity `owner`'s clip file `path` in the Animation panel
    /// (saving the clip shown before) and shows the panel.
    pub fn open_key_clip(&mut self, owner: u64, path: &Path) {
        let same = self.keyed.path.as_deref() == Some(path) && self.keyed.owner == Some(owner);
        self.panels.show_bottom = true;
        self.bottom_tab = BottomTab::Animation;
        if same {
            return;
        }
        self.key_save_if_dirty();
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
        let k = &mut self.keyed;
        k.owner = Some(owner);
        k.path = Some(path.to_path_buf());
        k.rel = super::anim_editor::scene_path(path);
        k.parsed = KeyClip::parse(&text);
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
        k.curve_track = 0;
    }

    /// Closes the clip (saving it first).
    pub(super) fn close_key_clip(&mut self) {
        self.key_save_if_dirty();
        self.keyed.owner = None;
        self.keyed.path = None;
        self.keyed.parsed = Err(String::new());
        self.keyed.sel.clear();
        self.keyed.drag = None;
        self.keyed.playing = false;
    }

    /// Writes the clip to its file. Returns false when it couldn't.
    pub fn key_save(&mut self) -> bool {
        let Some(path) = self.keyed.path.clone() else {
            return false;
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match std::fs::write(&path, &self.keyed.text) {
            Ok(()) => {
                self.keyed.saved.clone_from(&self.keyed.text);
                self.keyed.disk = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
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

    /// Saves the clip if it has unsaved edits (before Play, with the
    /// scene, when switching clips).
    pub fn key_save_if_dirty(&mut self) {
        if self.key_editor_dirty() && self.key_save() {
            let rel = self.keyed.rel.clone();
            self.log(LogLevel::Info, format!("Saved {rel}"));
        }
    }

    /// Follows the selection: selecting another entity with clip files
    /// opens its first clip; selecting one without keeps the clip (so its
    /// other targets can be selected and recorded). A clip whose entity
    /// is gone, or that its Animation no longer lists, closes. A saved
    /// clip changed on disk (Edit as Text) is read again.
    pub(super) fn key_follow(&mut self, doc: &Document) {
        if self.play != PlayState::Editing {
            return;
        }
        if let Some(owner) = self.keyed.owner {
            let listed = doc.index_of(owner).is_some_and(|i| {
                let files = clip_files(doc, &doc.entities[i]);
                self.keyed.path.as_ref().is_some_and(|p| files.contains(p))
            });
            if !listed {
                self.close_key_clip();
            }
        }
        if let Some(i) = doc.selected_index() {
            let e = &doc.entities[i];
            if Some(e.id) != self.keyed.owner {
                if let Some(first) = clip_files(doc, e).into_iter().next() {
                    self.open_key_clip(e.id, &first);
                }
            }
        }
        self.key_check_disk();
    }

    /// Reads the clip again when its saved file changed on disk (checked
    /// twice a second).
    fn key_check_disk(&mut self) {
        let Some(path) = self.keyed.path.clone() else {
            return;
        };
        if self
            .keyed
            .checked
            .is_some_and(|t| t.elapsed().as_millis() < 500)
        {
            return;
        }
        self.keyed.checked = Some(Instant::now());
        let stamp = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if stamp == self.keyed.disk || self.key_editor_dirty() {
            return;
        }
        self.keyed.disk = stamp;
        if let Ok(text) = std::fs::read_to_string(&path) {
            if text != self.keyed.text {
                let k = &mut self.keyed;
                k.undo.push(std::mem::take(&mut k.text));
                k.redo.clear();
                k.parsed = KeyClip::parse(&text);
                k.saved.clone_from(&text);
                k.text = text;
                k.gesture = false;
                if let Ok(clip) = &k.parsed {
                    k.sel = valid_selection(clip, &k.sel);
                }
            }
        }
    }

    /// The clip with a drag in progress applied (what the sheet and the
    /// scene show).
    pub(super) fn shown_clip(&self) -> Option<KeyClip> {
        let mut clip = self.key_clip()?.clone();
        match self.keyed.drag {
            Some(KeyDrag::Move {
                dt, moved: true, ..
            }) => {
                move_selection(&mut clip, &self.keyed.sel, dt);
            }
            Some(KeyDrag::Curve {
                track,
                key,
                part,
                time,
                value,
                moved: true,
            }) => {
                if let Some(k) = clip.tracks.get_mut(track).and_then(|t| t.keys.get_mut(key)) {
                    k.value = with_part(k.value, part, value);
                }
                let one = BTreeSet::from([KeySel::Key(track, key)]);
                let dt = clip.tracks[track].keys[key].time;
                move_selection(&mut clip, &one, time - dt);
            }
            _ => {}
        }
        Some(clip)
    }

    /// The pose the scene view shows while the panel is open: per entity
    /// id, each track's value at the playhead (see
    /// [`Document::set_pose`]). Empty when the panel is hidden, has no
    /// clip, or during Play.
    #[must_use]
    pub fn key_poses(&self, doc: &Document) -> Vec<(u64, Vec<(String, KeyValue)>)> {
        if !self.key_editor_shown() || self.play != PlayState::Editing {
            return Vec::new();
        }
        let (Some(owner), Some(clip)) = (self.keyed.owner, self.shown_clip()) else {
            return Vec::new();
        };
        let mut out: Vec<(u64, Vec<(String, KeyValue)>)> = Vec::new();
        for track in &clip.tracks {
            let Some(id) = track_entity(doc, owner, &track.target) else {
                continue;
            };
            let Some(value) = track.value_at(self.keyed.time) else {
                continue;
            };
            let entry = (track.property.clone(), value);
            if let Some((_, list)) = out.iter_mut().find(|(i, _)| *i == id) {
                list.push(entry);
            } else {
                out.push((id, vec![entry]));
            }
        }
        out
    }

    /// Records edits as keys at the playhead: `edits` lists entity ids,
    /// properties and their new values. Entities other than the clip's get
    /// tracks by name (unnamed ones can't be targeted). A drag's edits
    /// share one undo step. Returns how many keys were set.
    pub fn key_record(&mut self, doc: &Document, edits: &[(u64, String, KeyValue)]) -> usize {
        let Some(owner) = self.keyed.owner else {
            return 0;
        };
        let time = self.keyed.time;
        let mut keyed: Vec<(String, String, KeyValue)> = Vec::new();
        for (id, prop, value) in edits {
            let target = if *id == owner {
                String::new()
            } else {
                match doc
                    .index_of(*id)
                    .and_then(|i| doc.entities[i].data.name.clone())
                {
                    Some(name) => name,
                    None => continue,
                }
            };
            keyed.push((target, prop.clone(), crate::keyed_props::tidy(*value)));
        }
        if keyed.is_empty() {
            return 0;
        }
        let merge = self.raw.down;
        let mut placed = BTreeSet::new();
        self.edit_clip(merge, |clip| {
            for (target, prop, value) in &keyed {
                placed.extend(set_key(clip, target, prop, time, *value));
            }
        });
        if !placed.is_empty() {
            self.keyed.sel = placed;
        }
        keyed.len()
    }

    /// A one-time hint when an animated property is edited without
    /// recording (the clip shows its own value there).
    pub fn key_hint_record(&mut self) {
        if !self.keyed.hinted {
            self.keyed.hinted = true;
            self.log(
                LogLevel::Info,
                "That property is animated by the clip in the Animation panel: turn on \
                 Record (●) there to key it, or close the panel to edit the scene's value",
            );
        }
    }

    /// Advances a playing preview by `dt` seconds (looping clips wrap,
    /// others stop at their end).
    pub fn key_tick(&mut self, dt: f32) {
        if !self.keyed.playing || self.play != PlayState::Editing {
            return;
        }
        let Some((length, looping)) = self.key_clip().map(|c| (c.duration(), c.looping)) else {
            self.keyed.playing = false;
            return;
        };
        let t = self.keyed.time + dt.clamp(0.0, 0.1);
        if looping && length > 0.0 {
            self.keyed.time = t.rem_euclid(length);
        } else if t >= length {
            self.keyed.time = length;
            self.keyed.playing = false;
        } else {
            self.keyed.time = t;
        }
    }

    /// Shows where the running clip is during Play (`None`: it isn't
    /// running).
    pub fn set_key_live(&mut self, live: Option<f32>) {
        self.keyed.live = live;
    }

    /// The clip's name (what Animation plays it as).
    #[must_use]
    pub fn key_clip_name(&self) -> Option<String> {
        self.keyed.path.as_ref()?;
        Some(key_clip_name(&self.keyed.rel))
    }

    /// Changes the clip: `f` edits a copy; a real change rewrites the
    /// text as one undo step (or, with `merge`, joins the gesture's).
    /// Returns whether it changed.
    pub(super) fn edit_clip(&mut self, merge: bool, f: impl FnOnce(&mut KeyClip)) -> bool {
        if self.play != PlayState::Editing {
            return false;
        }
        let Ok(before) = &self.keyed.parsed else {
            return false;
        };
        let mut clip = before.clone();
        f(&mut clip);
        clip.tidy();
        if clip == *before {
            return false;
        }
        let text = clip.to_ron(&key_clip_name(&self.keyed.rel));
        let k = &mut self.keyed;
        if !(merge && k.gesture) {
            k.undo.push(std::mem::take(&mut k.text));
            k.redo.clear();
        }
        k.gesture = merge;
        k.text = text;
        k.sel = valid_selection(&clip, &k.sel);
        k.parsed = Ok(clip);
        true
    }

    /// Ends a gesture: the next edit takes its own undo step.
    pub(super) fn key_end_gesture(&mut self) {
        self.keyed.gesture = false;
    }

    fn key_set_text(&mut self, text: String) {
        let k = &mut self.keyed;
        k.parsed = KeyClip::parse(&text);
        k.text = text;
        k.gesture = false;
        if let Ok(clip) = &k.parsed {
            k.sel = valid_selection(clip, &k.sel);
        }
    }

    /// Undoes the last clip edit.
    pub fn key_undo(&mut self) -> bool {
        let Some(text) = self.keyed.undo.pop() else {
            return false;
        };
        let now = std::mem::take(&mut self.keyed.text);
        self.keyed.redo.push(now);
        self.key_set_text(text);
        true
    }

    /// Redoes the last undone clip edit.
    pub fn key_redo(&mut self) -> bool {
        let Some(text) = self.keyed.redo.pop() else {
            return false;
        };
        let now = std::mem::take(&mut self.keyed.text);
        self.keyed.undo.push(now);
        self.key_set_text(text);
        true
    }

    /// Runs a panel command.
    #[allow(clippy::too_many_lines)]
    pub fn key_action(&mut self, a: KeyAction, doc: &Document) {
        let time = self.keyed.time;
        let sel = self.keyed.sel.clone();
        match a {
            KeyAction::PlayPause => {
                let length = self.key_clip().map_or(0.0, KeyClip::duration);
                if !self.keyed.playing && self.keyed.time >= length - 1e-4 {
                    self.keyed.time = 0.0;
                }
                self.keyed.playing = !self.keyed.playing && self.key_clip().is_some();
            }
            KeyAction::ToStart => {
                self.keyed.time = 0.0;
                self.keyed.playing = false;
            }
            KeyAction::ToEnd => {
                self.keyed.time = self.key_clip().map_or(0.0, KeyClip::duration);
                self.keyed.playing = false;
            }
            KeyAction::Step(dir) => {
                let frame = (self.keyed.time * FPS).round() + f32::from(dir);
                self.keyed.time = (frame / FPS).max(0.0);
                self.keyed.playing = false;
            }
            KeyAction::Record => {
                self.keyed.recording = !self.keyed.recording;
                self.keyed.playing = false;
            }
            KeyAction::Curves(on) => {
                self.keyed.curves = on;
                if let Some(KeySel::Key(t, _)) = sel.iter().next() {
                    self.keyed.curve_track = *t;
                }
            }
            KeyAction::Ease(ease) => {
                self.edit_clip(false, |c| set_ease(c, &sel, ease));
            }
            KeyAction::Delete => {
                self.edit_clip(false, |c| delete_selection(c, &sel));
                self.keyed.sel.clear();
            }
            KeyAction::Copy | KeyAction::Cut => {
                if let Some(clip) = self.key_clip() {
                    let copied = copy_selection(clip, &sel);
                    if !copied.is_empty() {
                        self.keyed.clipboard = copied;
                    }
                }
                if a == KeyAction::Cut {
                    self.edit_clip(false, |c| {
                        let keys = sel
                            .iter()
                            .copied()
                            .filter(|s| matches!(s, KeySel::Key(..)))
                            .collect();
                        delete_selection(c, &keys);
                    });
                    self.keyed.sel.clear();
                }
            }
            KeyAction::Paste => {
                let copied = self.keyed.clipboard.clone();
                let mut placed = BTreeSet::new();
                if self.edit_clip(false, |c| placed = paste(c, &copied, time)) {
                    self.keyed.sel = placed;
                }
            }
            KeyAction::SelectAll => {
                if let Some(clip) = self.key_clip() {
                    self.keyed.sel = select_all(clip);
                }
            }
            KeyAction::AddTrack(i) => {
                let Some((target, property)) = self.keyed.offer.get(i).cloned() else {
                    return;
                };
                let value = self.keyed.owner.and_then(|owner| {
                    let id = track_entity(doc, owner, &target)?;
                    crate::keyed_props::read(&doc.rest_data(id)?, &property)
                });
                let Some(value) = value else {
                    return;
                };
                let mut placed = None;
                self.edit_clip(false, |c| {
                    placed = set_key(c, &target, &property, time, value);
                });
                if let Some(s) = placed {
                    self.keyed.sel = BTreeSet::from([s]);
                    if let KeySel::Key(t, _) = s {
                        self.keyed.curve_track = t;
                    }
                }
            }
            KeyAction::RemoveTrack(t) => {
                self.edit_clip(false, |c| {
                    if t < c.tracks.len() {
                        c.tracks.remove(t);
                    }
                });
                self.keyed.sel.clear();
            }
            KeyAction::KeyHere(track) => {
                let Some(clip) = self.shown_clip() else {
                    return;
                };
                let keys: Vec<(String, String, KeyValue)> = clip
                    .tracks
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| track.is_none_or(|t| t == *i))
                    .filter_map(|(_, tr)| {
                        Some((tr.target.clone(), tr.property.clone(), tr.value_at(time)?))
                    })
                    .collect();
                let mut placed = BTreeSet::new();
                self.edit_clip(false, |c| {
                    for (target, prop, value) in &keys {
                        placed.extend(set_key(c, target, prop, time, *value));
                    }
                });
                if !placed.is_empty() {
                    self.keyed.sel = placed;
                }
            }
            KeyAction::AddEvent => {
                let mut placed = None;
                self.edit_clip(false, |c| placed = Some(add_event(c, time, "event")));
                if let Some(s) = placed {
                    self.keyed.sel = BTreeSet::from([s]);
                }
            }
            KeyAction::Looping(on) => {
                self.edit_clip(false, |c| c.looping = on);
            }
            KeyAction::Clip(i) => {
                let Some(owner) = self.keyed.owner else {
                    return;
                };
                let Some(index) = doc.index_of(owner) else {
                    return;
                };
                if let Some(path) = clip_files(doc, &doc.entities[index]).get(i) {
                    let path = path.clone();
                    self.key_save_if_dirty();
                    self.keyed.path = None;
                    self.open_key_clip(owner, &path);
                }
            }
            KeyAction::NewClip => {
                let who = self.keyed.owner.or(doc.selected);
                if let Some(id) = who {
                    self.open_file_dialog(super::menus::DialogKind::AddKeyClip(id), Some(doc));
                }
            }
            KeyAction::Save => {
                if self.key_save() {
                    let rel = self.keyed.rel.clone();
                    self.log(LogLevel::Info, format!("Saved {rel}"));
                }
            }
            KeyAction::EditText => {
                self.key_save_if_dirty();
                if let Some(path) = self.keyed.path.clone() {
                    self.out.push(super::Intent::OpenScript(path));
                }
            }
            KeyAction::Undo => {
                self.key_undo();
            }
            KeyAction::Redo => {
                self.key_redo();
            }
            KeyAction::PickBone => self.open_pose_bone_picker(doc),
            KeyAction::MirrorPose => self.mirror_pose(doc, true),
            KeyAction::MirrorBone => self.mirror_pose(doc, false),
            KeyAction::RestPose => self.rest_pose(doc),
        }
    }

    /// A key while the panel has the keyboard. Returns whether it used
    /// it.
    pub fn key_editor_key(&mut self, a: KeyAction, doc: &Document) -> bool {
        if !self.key_editor_focused() {
            return false;
        }
        self.key_action(a, doc);
        true
    }

    /// Applies a panel text field.
    pub(super) fn commit_key_prop(&mut self, prop: KeyProp, text: &str) {
        let number = super::eval_number(text);
        let sel = self.keyed.sel.clone();
        let one = (sel.len() == 1)
            .then(|| sel.iter().next().copied())
            .flatten();
        match prop {
            KeyProp::Playhead => {
                if let Some(t) = number {
                    self.keyed.time = t.max(0.0);
                    self.keyed.playing = false;
                }
            }
            KeyProp::Length => {
                if let Some(v) = number {
                    self.edit_clip(false, |c| c.length = tidy_time(v));
                }
            }
            KeyProp::Time => {
                let (Some(t), Some(s)) = (number, one) else {
                    return;
                };
                let now = match (s, self.key_clip()) {
                    (KeySel::Key(tr, k), Some(c)) => c.tracks[tr].keys[k].time,
                    (KeySel::Event(e), Some(c)) => c.events[e].time,
                    _ => return,
                };
                let mut moved = BTreeSet::new();
                self.edit_clip(false, |c| moved = move_selection(c, &sel, t.max(0.0) - now));
                self.keyed.sel = moved;
            }
            KeyProp::Value(part) => {
                let Some(KeySel::Key(t, k)) = one else {
                    return;
                };
                let v = match text.trim() {
                    "true" | "on" | "yes" => Some(1.0),
                    "false" | "off" | "no" => Some(0.0),
                    _ => number,
                };
                if let Some(v) = v {
                    self.edit_clip(false, |c| {
                        if let Some(key) = c.tracks.get_mut(t).and_then(|tr| tr.keys.get_mut(k)) {
                            key.value = with_part(key.value, part, v);
                        }
                    });
                }
            }
            KeyProp::Ease => match Ease::from_name(text) {
                Some(ease) => {
                    self.edit_clip(false, |c| set_ease(c, &sel, ease));
                }
                None => self.log(
                    LogLevel::Warn,
                    format!(
                        "\"{}\" isn't an ease: try step, linear, smooth, out_cubic, \
                         in_out_back, out_bounce (see the Keyframe Clips page)",
                        text.trim()
                    ),
                ),
            },
            KeyProp::EventName => {
                let Some(KeySel::Event(e)) = one else {
                    return;
                };
                let name = text.trim().to_string();
                if !name.is_empty() {
                    self.edit_clip(false, |c| {
                        if let Some(ev) = c.events.get_mut(e) {
                            ev.name = name;
                        }
                    });
                }
            }
        }
    }

    /// The + Track menu's choices: the clip entity's keyable properties,
    /// then the selected entity's (when it's another, named one), less
    /// the tracks the clip has.
    pub(super) fn key_track_offer(&mut self, doc: &Document) -> Vec<(String, String, String)> {
        let mut offer: Vec<(String, String, String)> = Vec::new();
        let Some(owner) = self.keyed.owner else {
            self.keyed.offer.clear();
            return offer;
        };
        let have = |t: &str, p: &str| self.key_clip().is_some_and(|c| c.track(t, p).is_some());
        let add = |id: u64, target: &str, offer: &mut Vec<(String, String, String)>| {
            let Some(data) = doc.rest_data(id) else {
                return;
            };
            for prop in crate::keyed_props::keyable(&data) {
                if !have(target, &prop) {
                    let label = if target.is_empty() {
                        crate::keyed_props::label(&prop)
                    } else {
                        format!("{target} · {}", crate::keyed_props::label(&prop))
                    };
                    offer.push((target.to_string(), prop, label));
                }
            }
        };
        add(owner, "", &mut offer);
        if let Some(i) = doc.selected_index() {
            let e = &doc.entities[i];
            if e.id != owner {
                if let Some(name) = e.data.name.clone() {
                    add(e.id, &name, &mut offer);
                }
            }
        }
        self.keyed.offer = offer
            .iter()
            .map(|(t, p, _)| (t.clone(), p.clone()))
            .collect();
        offer
    }
}

/// An entity's clip files, resolved against the scene's folder.
pub(super) fn clip_files(doc: &Document, e: &crate::doc::EntityEntry) -> Vec<PathBuf> {
    e.data
        .animation
        .as_ref()
        .map(|a| {
            a.clip_files
                .iter()
                .filter(|f| !f.trim().is_empty())
                .map(|f| doc.resolve(f))
                .collect()
        })
        .unwrap_or_default()
}

/// The entity a track animates: the clip's own for `""`, else the first
/// entity with that name.
#[must_use]
pub fn track_entity(doc: &Document, owner: u64, target: &str) -> Option<u64> {
    if target.is_empty() {
        return doc.index_of(owner).map(|_| owner);
    }
    doc.entities
        .iter()
        .find(|e| e.data.name.as_deref() == Some(target))
        .map(|e| e.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn door() -> KeyClip {
        let mut c = KeyClip::new();
        c.length = 2.0;
        c.key(
            "",
            "transform.rotation",
            0.0,
            KeyValue::Vec3([0.0; 3]),
            Ease::Linear,
        );
        c.key(
            "",
            "transform.rotation",
            1.0,
            KeyValue::Vec3([0.0, 90.0, 0.0]),
            Ease::Linear,
        );
        c.key(
            "Lamp",
            "point_light.intensity",
            0.5,
            KeyValue::Float(1.0),
            Ease::Smooth,
        );
        c.event(1.0, "opened");
        c
    }

    #[test]
    fn moving_keys_keeps_them_in_order_and_replaces_what_they_land_on() {
        let mut c = door();
        // The first rotation key moves past the second, onto it.
        let sel = BTreeSet::from([KeySel::Key(0, 0)]);
        let out = move_selection(&mut c, &sel, 1.0);
        assert_eq!(c.tracks[0].keys.len(), 1, "landing on a key replaces it");
        assert_eq!(c.tracks[0].keys[0].value, KeyValue::Vec3([0.0; 3]));
        assert_eq!(out, BTreeSet::from([KeySel::Key(0, 0)]));
        // Keys can't go before 0; events move with them.
        let mut c = door();
        let sel = BTreeSet::from([KeySel::Key(1, 0), KeySel::Event(0)]);
        let out = move_selection(&mut c, &sel, -3.0);
        assert_eq!(c.tracks[1].keys[0].time, 0.0);
        assert_eq!(c.events[0].time, 0.0);
        assert_eq!(out, sel);
        assert_eq!(snap(0.51), 0.5);
        assert!((snap(0.04) - 1.0 / 30.0).abs() < 1e-6);
    }

    #[test]
    fn copy_paste_delete_and_ease() {
        let mut c = door();
        let sel = BTreeSet::from([KeySel::Key(0, 0), KeySel::Key(0, 1)]);
        let copied = copy_selection(&c, &sel);
        assert_eq!(copied.len(), 2);
        assert_eq!(copied[1].offset, 1.0);
        let pasted = paste(&mut c, &copied, 1.5);
        assert_eq!(c.tracks[0].keys.len(), 4);
        assert_eq!(
            pasted,
            BTreeSet::from([KeySel::Key(0, 2), KeySel::Key(0, 3)])
        );
        assert_eq!(c.tracks[0].keys[3].time, 2.5);
        set_ease(&mut c, &pasted, Ease::Step);
        assert_eq!(c.tracks[0].keys[2].ease, Ease::Step);
        delete_selection(&mut c, &pasted);
        assert_eq!(c.tracks[0].keys.len(), 2);
        assert_eq!(select_all(&c).len(), 4);
        let gone = BTreeSet::from([KeySel::Key(0, 5), KeySel::Event(3), KeySel::Key(1, 0)]);
        assert_eq!(
            valid_selection(&c, &gone),
            BTreeSet::from([KeySel::Key(1, 0)])
        );
    }

    #[test]
    fn keys_keep_their_ease_and_events_get_unique_names() {
        let mut c = door();
        let s = set_key(
            &mut c,
            "Lamp",
            "point_light.intensity",
            0.5,
            KeyValue::Float(3.0),
        );
        assert_eq!(s, Some(KeySel::Key(1, 0)));
        assert_eq!(
            c.tracks[1].keys[0].ease,
            Ease::Smooth,
            "re-keying keeps the ease"
        );
        assert_eq!(c.tracks[1].keys[0].value, KeyValue::Float(3.0));
        let s = set_key(
            &mut c,
            "",
            "transform.scale",
            0.25,
            KeyValue::Vec3([2.0; 3]),
        );
        assert_eq!(s, Some(KeySel::Key(2, 0)));
        assert_eq!(add_event(&mut c, 0.2, "opened"), KeySel::Event(0));
        assert_eq!(c.events[0].name, "opened 2");
        assert_eq!(
            with_part(KeyValue::Vec3([1.0, 2.0, 3.0]), 1, 5.0),
            KeyValue::Vec3([1.0, 5.0, 3.0])
        );
        assert_eq!(parts(KeyValue::Color([0.0; 4])), 4);
        assert_eq!(track_label(&c.tracks[1]), "Lamp · Point Light Intensity");
        assert!(QUICK_EASES.iter().all(|e| Ease::from_name(e).is_some()));
    }
}
