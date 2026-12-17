//! Keyframe clips: `.clip.ron` files.
//!
//! A keyframe clip animates an entity's **properties** over time, by path:
//! `transform.position`, `mesh_visual.color`, `point_light.intensity`,
//! `attributes.hp` (see [`property_kind`] for the full list). It holds:
//!
//! - a length (0: up to the last key or event) and whether it loops;
//! - [`Track`]s: a target (`""` for the entity playing the clip, or another
//!   entity's name), a property path and its [`Key`]s, each a time, a
//!   value and the [`Ease`] it travels to the next key with;
//! - events: named moments scripts hear about, like a model clip's.
//!
//! The Animation component lists clip files next to a model's own clips,
//! and their names (the file name without `.clip.ron`) play like any other
//! clip: on start, in graph states and blend spaces, from scripts, with
//! crossfades. `automata_scene` binds a clip's tracks to its animator
//! ([`crate::anim::KeyChannel`]) and writes the values to the entities.
//!
//! [`load_key_clip`] reads one through a cache that rereads changed files;
//! [`KeyClip::problems`] lists what's wrong with one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

/// The file extension of keyframe clips (after the name: `door.clip.ron`).
pub const EXTENSION: &str = ".clip.ron";

/// Whether `path` names a keyframe clip (`*.clip.ron`).
#[must_use]
pub fn is_key_clip_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().ends_with(EXTENSION))
}

/// The name a clip file plays by: its file name without `.clip.ron`
/// (`anims/door_open.clip.ron` → `door_open`).
#[must_use]
pub fn key_clip_name(path: &str) -> String {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let lower = file.to_ascii_lowercase();
    if lower.ends_with(EXTENSION) {
        file[..file.len() - EXTENSION.len()].to_string()
    } else if let Some(dot) = file.find('.') {
        file[..dot].to_string()
    } else {
        file.to_string()
    }
}

/// The easing families of [`Ease::Tween`] (the standard Penner set, as
/// `ctx.tween` has them).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    /// A quarter sine wave.
    Sine,
    /// t².
    Quad,
    /// t³.
    Cubic,
    /// t⁴.
    Quart,
    /// t⁵.
    Quint,
    /// Exponential.
    Expo,
    /// A quarter circle.
    Circ,
    /// Overshoots a little, then settles.
    Back,
    /// Springs past and wobbles.
    Elastic,
    /// Bounces like a dropped ball.
    Bounce,
}

impl Family {
    /// Every family, in `ctx.tween`'s order.
    pub const ALL: [Family; 10] = [
        Family::Sine,
        Family::Quad,
        Family::Cubic,
        Family::Quart,
        Family::Quint,
        Family::Expo,
        Family::Circ,
        Family::Back,
        Family::Elastic,
        Family::Bounce,
    ];

    /// The family's name in ease names (`"cubic"`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Family::Sine => "sine",
            Family::Quad => "quad",
            Family::Cubic => "cubic",
            Family::Quart => "quart",
            Family::Quint => "quint",
            Family::Expo => "expo",
            Family::Circ => "circ",
            Family::Back => "back",
            Family::Elastic => "elastic",
            Family::Bounce => "bounce",
        }
    }

    /// The ease-in curve: 0 → 0, 1 → 1.
    fn ease_in(self, t: f32) -> f32 {
        match self {
            Family::Sine => 1.0 - (t * std::f32::consts::FRAC_PI_2).cos(),
            Family::Quad => t * t,
            Family::Cubic => t.powi(3),
            Family::Quart => t.powi(4),
            Family::Quint => t.powi(5),
            Family::Expo => {
                if t <= 0.0 {
                    0.0
                } else {
                    2f32.powf(10.0 * t - 10.0)
                }
            }
            Family::Circ => 1.0 - (1.0 - t * t).max(0.0).sqrt(),
            Family::Back => (BACK + 1.0) * t.powi(3) - BACK * t * t,
            Family::Elastic => {
                if t <= 0.0 || t >= 1.0 {
                    t.clamp(0.0, 1.0)
                } else {
                    -(2f32.powf(10.0 * t - 10.0))
                        * ((10.0 * t - 10.75) * std::f32::consts::TAU / 3.0).sin()
                }
            }
            Family::Bounce => 1.0 - bounce_out(1.0 - t),
        }
    }

    /// The ease-out curve: the ease-in mirrored.
    fn ease_out(self, t: f32) -> f32 {
        match self {
            Family::Bounce => bounce_out(t),
            _ => 1.0 - self.ease_in(1.0 - t),
        }
    }

    /// The ease-in-out curve: in for the first half, out for the second.
    fn ease_in_out(self, t: f32) -> f32 {
        match self {
            // The overshooting ones scale their overshoot for the halves,
            // as easings.net (and `ctx.tween`) do.
            Family::Back => {
                let c = BACK * 1.525;
                if t < 0.5 {
                    (2.0 * t).powi(2) * ((c + 1.0) * 2.0 * t - c) / 2.0
                } else {
                    f32::midpoint(
                        (2.0 * t - 2.0).powi(2) * ((c + 1.0) * (2.0 * t - 2.0) + c),
                        2.0,
                    )
                }
            }
            Family::Elastic => {
                if t <= 0.0 || t >= 1.0 {
                    return t.clamp(0.0, 1.0);
                }
                let s = ((20.0 * t - 11.125) * std::f32::consts::TAU / 4.5).sin();
                if t < 0.5 {
                    -(2f32.powf(20.0 * t - 10.0)) * s / 2.0
                } else {
                    2f32.powf(-20.0 * t + 10.0) * s / 2.0 + 1.0
                }
            }
            _ => {
                if t < 0.5 {
                    self.ease_in(2.0 * t) / 2.0
                } else {
                    1.0 - self.ease_in(2.0 - 2.0 * t) / 2.0
                }
            }
        }
    }
}

/// `back`'s overshoot.
const BACK: f32 = 1.701_58;

fn bounce_out(t: f32) -> f32 {
    let (n, d) = (7.5625, 2.75);
    if t < 1.0 / d {
        n * t * t
    } else if t < 2.0 / d {
        let t = t - 1.5 / d;
        n * t * t + 0.75
    } else if t < 2.5 / d {
        let t = t - 2.25 / d;
        n * t * t + 0.9375
    } else {
        let t = t - 2.625 / d;
        n * t * t + 0.984_375
    }
}

/// Which end of a [`Family`] curve eases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ends {
    /// Starts slow (`in_cubic`).
    In,
    /// Ends slow (`out_cubic`).
    Out,
    /// Starts and ends slow (`in_out_cubic`).
    InOut,
}

/// How a key's value travels to the next key's. Saved by name: `"step"`,
/// `"linear"`, `"smooth"`, or one of the 30 other tween curves (`"out_cubic"`,
/// `"in_out_back"`, `"out_bounce"`, …; the names `ctx.tween` takes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Ease {
    /// Holds the value until the next key, then jumps.
    Step,
    /// A straight line.
    #[default]
    Linear,
    /// A smooth curve through the keys around it (automatic tangents,
    /// flat at the ends and at peaks so it never overshoots a key).
    Smooth,
    /// A tween curve.
    Tween(Family, Ends),
}

impl Ease {
    /// Every ease's name: step, linear, smooth, then the tween curves.
    #[must_use]
    pub fn names() -> Vec<String> {
        let mut out = vec!["step".to_string(), "linear".into(), "smooth".into()];
        for family in Family::ALL {
            for ends in [Ends::In, Ends::Out, Ends::InOut] {
                out.push(Ease::Tween(family, ends).name());
            }
        }
        out
    }

    /// The ease's name (`"out_cubic"`).
    #[must_use]
    pub fn name(self) -> String {
        match self {
            Ease::Step => "step".into(),
            Ease::Linear => "linear".into(),
            Ease::Smooth => "smooth".into(),
            Ease::Tween(family, Ends::In) => format!("in_{}", family.name()),
            Ease::Tween(family, Ends::Out) => format!("out_{}", family.name()),
            Ease::Tween(family, Ends::InOut) => format!("in_out_{}", family.name()),
        }
    }

    /// The ease called `name`: `"out_cubic"`, or the same as
    /// `"easeOutCubic"`, `"ease-out-cubic"` or `"OutCubic"`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        let mut snake = String::new();
        for c in name.trim().chars() {
            if c.is_uppercase() && !snake.is_empty() && !snake.ends_with('_') {
                snake.push('_');
            }
            if c == '-' || c == ' ' {
                snake.push('_');
            } else {
                snake.extend(c.to_lowercase());
            }
        }
        let snake = snake
            .strip_prefix("ease_")
            .map(str::to_string)
            .unwrap_or(snake);
        match snake.as_str() {
            "step" | "constant" => return Some(Ease::Step),
            "linear" => return Some(Ease::Linear),
            "smooth" | "auto" => return Some(Ease::Smooth),
            _ => {}
        }
        let (ends, family) = if let Some(f) = snake.strip_prefix("in_out_") {
            (Ends::InOut, f)
        } else if let Some(f) = snake.strip_prefix("in_") {
            (Ends::In, f)
        } else {
            (Ends::Out, snake.strip_prefix("out_")?)
        };
        let family = Family::ALL.into_iter().find(|f| f.name() == family)?;
        Some(Ease::Tween(family, ends))
    }

    /// How far along the way to the next key the value is at `t` (0 to 1)
    /// of the way there in time (step and smooth answer like linear;
    /// [`Track::sample`] handles them).
    #[must_use]
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Ease::Step | Ease::Linear | Ease::Smooth => t,
            Ease::Tween(family, Ends::In) => family.ease_in(t),
            Ease::Tween(family, Ends::Out) => family.ease_out(t),
            Ease::Tween(family, Ends::InOut) => family.ease_in_out(t),
        }
    }
}

impl Serialize for Ease {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.name())
    }
}

impl<'de> Deserialize<'de> for Ease {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        Ease::from_name(&name).ok_or_else(|| {
            serde::de::Error::custom(format!(
                "unknown ease {name:?} (step, linear, smooth, or a tween curve like out_cubic)"
            ))
        })
    }
}

/// A key's value: a number, a vector (x, y, z), a colour or 4-vector
/// (r, g, b, a) or a flag. Written plainly in files: `1.5`, `(0, 2, 0)`,
/// `(1, 0.5, 0, 1)`, `true`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum KeyValue {
    /// On or off (always steps).
    Bool(bool),
    /// A number.
    Float(f32),
    /// A vector.
    Vec3([f32; 3]),
    /// A colour or 4-vector.
    Color([f32; 4]),
}

impl KeyValue {
    /// The value as four floats (a flag is 0 or 1; missing parts are 0,
    /// except a vector's alpha, 1).
    #[must_use]
    pub fn to_array(self) -> [f32; 4] {
        match self {
            KeyValue::Bool(b) => [f32::from(u8::from(b)), 0.0, 0.0, 0.0],
            KeyValue::Float(v) => [v, 0.0, 0.0, 0.0],
            KeyValue::Vec3([x, y, z]) => [x, y, z, 1.0],
            KeyValue::Color(c) => c,
        }
    }

    /// The type's name for messages (`"number"`).
    #[must_use]
    pub fn type_name(self) -> &'static str {
        match self {
            KeyValue::Bool(_) => "flag",
            KeyValue::Float(_) => "number",
            KeyValue::Vec3(_) => "vector",
            KeyValue::Color(_) => "colour",
        }
    }

    /// Whether every part is a finite number.
    #[must_use]
    pub fn is_finite(self) -> bool {
        self.to_array().iter().all(|v| v.is_finite())
    }

    /// The same kind of value as `self`, made from four floats.
    #[must_use]
    pub fn like(self, v: [f32; 4]) -> KeyValue {
        match self {
            KeyValue::Bool(_) => KeyValue::Bool(v[0] > 0.5),
            KeyValue::Float(_) => KeyValue::Float(v[0]),
            KeyValue::Vec3(_) => KeyValue::Vec3([v[0], v[1], v[2]]),
            KeyValue::Color(_) => KeyValue::Color(v),
        }
    }
}

/// One key: at `time` the track has `value`, travelling to the next key's
/// value with `ease`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Key {
    /// Seconds into the clip.
    pub time: f32,
    /// The value.
    pub value: KeyValue,
    /// How the value travels to the next key's (linear by default).
    #[serde(default, skip_serializing_if = "is_linear")]
    pub ease: Ease,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_linear(e: &Ease) -> bool {
    *e == Ease::Linear
}

/// One animated property of one entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// The entity it animates: `""` for the one playing the clip, or a
    /// child's name (or, failing that, any entity's in the scene).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
    /// The property's path (`"transform.position"`; see
    /// [`property_kind`]).
    pub property: String,
    /// The keys, by time.
    #[serde(default)]
    pub keys: Vec<Key>,
}

impl Track {
    /// The track's value at `time` (seconds; before the first key the
    /// first key's value, after the last the last's), as four floats (see
    /// [`KeyValue::to_array`]). `None` without keys.
    #[must_use]
    pub fn sample(&self, time: f32) -> Option<[f32; 4]> {
        let keys = &self.keys;
        let first = keys.first()?;
        let last = keys[keys.len() - 1];
        if keys.len() == 1 || time.is_nan() || time <= first.time {
            return Some(first.value.to_array());
        }
        if time >= last.time {
            return Some(last.value.to_array());
        }
        let k = keys
            .partition_point(|key| key.time <= time)
            .saturating_sub(1);
        let (a, b) = (keys[k], keys[k + 1]);
        let span = b.time - a.time;
        let frac = if span > 1e-9 {
            (time - a.time) / span
        } else {
            1.0
        };
        let (from, to) = (a.value.to_array(), b.value.to_array());
        if matches!(a.value, KeyValue::Bool(_)) || a.ease == Ease::Step {
            return Some(from);
        }
        if a.ease == Ease::Smooth {
            let (m0, m1) = (self.tangent(k), self.tangent(k + 1));
            let f2 = frac * frac;
            let f3 = f2 * frac;
            let h00 = 2.0 * f3 - 3.0 * f2 + 1.0;
            let h10 = f3 - 2.0 * f2 + frac;
            let h01 = -2.0 * f3 + 3.0 * f2;
            let h11 = f3 - f2;
            return Some(std::array::from_fn(|i| {
                h00 * from[i] + h10 * span * m0[i] + h01 * to[i] + h11 * span * m1[i]
            }));
        }
        let w = a.ease.apply(frac);
        Some(std::array::from_fn(|i| from[i] + (to[i] - from[i]) * w))
    }

    /// Key `k`'s automatic tangent for smooth eases: the slope between
    /// its neighbours (Catmull-Rom), flat at the ends and wherever the key
    /// is a peak or a dip, so the curve never overshoots.
    fn tangent(&self, k: usize) -> [f32; 4] {
        let keys = &self.keys;
        if k == 0 || k + 1 >= keys.len() {
            return [0.0; 4];
        }
        let (before, here, after) = (
            keys[k - 1].value.to_array(),
            keys[k].value.to_array(),
            keys[k + 1].value.to_array(),
        );
        let span = keys[k + 1].time - keys[k - 1].time;
        std::array::from_fn(|i| {
            let peak = (here[i] - before[i]) * (after[i] - here[i]) <= 0.0;
            if peak || span <= 1e-9 {
                0.0
            } else {
                (after[i] - before[i]) / span
            }
        })
    }

    /// The track's value at `time`, as its keys' kind of value.
    #[must_use]
    pub fn value_at(&self, time: f32) -> Option<KeyValue> {
        Some(self.keys.first()?.value.like(self.sample(time)?))
    }
}

/// A named moment in a clip (scripts hear `Entity:animation:<name>`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyEvent {
    /// Seconds into the clip.
    pub time: f32,
    /// The event's name.
    pub name: String,
}

/// A keyframe clip: what a `.clip.ron` file holds. See the module docs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyClip {
    /// The clip's length in seconds; 0 runs to the last key or event.
    #[serde(skip_serializing_if = "is_zero")]
    pub length: f32,
    /// Whether it starts over when it ends (when whoever plays it lets it
    /// loop). Off, it always plays once and holds its last frame.
    pub looping: bool,
    /// The animated properties.
    pub tracks: Vec<Track>,
    /// Named moments, by time.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<KeyEvent>,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

impl Default for KeyClip {
    fn default() -> Self {
        Self {
            length: 0.0,
            looping: true,
            tracks: Vec::new(),
            events: Vec::new(),
        }
    }
}

const HEADER: &str = "// A keyframe clip: tracks of keys by property path, played by an\n\
// Animation component that lists it in clip_files (as \"NAME\").\n";

fn ron_options() -> ron::Options {
    ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
}

impl KeyClip {
    /// An empty clip that loops.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads a clip file's text (keys are put in time order).
    ///
    /// # Errors
    /// The text isn't a keyframe clip (the message says where and why).
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut clip: KeyClip = ron_options().from_str(text).map_err(|e| e.to_string())?;
        clip.tidy();
        Ok(clip)
    }

    /// Puts keys and events in time order.
    pub fn tidy(&mut self) {
        for track in &mut self.tracks {
            track.keys.sort_by(|a, b| a.time.total_cmp(&b.time));
        }
        self.events.sort_by(|a, b| a.time.total_cmp(&b.time));
    }

    /// The file's text, with a header naming the clip.
    #[must_use]
    pub fn to_ron(&self, name: &str) -> String {
        let config = ron::ser::PrettyConfig::new()
            .indentor("    ".into())
            .separate_tuple_members(false)
            .extensions(ron::extensions::Extensions::IMPLICIT_SOME);
        let body = ron_options()
            .to_string_pretty(self, config)
            .unwrap_or_default();
        format!("{}{body}\n", HEADER.replace("NAME", name))
    }

    /// Writes the file (creating its folder).
    ///
    /// # Errors
    /// The file can't be written.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let name = key_clip_name(&path.to_string_lossy());
        std::fs::write(path, self.to_ron(&name))
    }

    /// How long it plays: [`Self::length`], or the last key or event.
    #[must_use]
    pub fn duration(&self) -> f32 {
        if self.length > 0.0 && self.length.is_finite() {
            return self.length;
        }
        let keys = self
            .tracks
            .iter()
            .flat_map(|t| t.keys.iter().map(|k| k.time));
        let events = self.events.iter().map(|e| e.time);
        keys.chain(events)
            .filter(|t| t.is_finite())
            .fold(0.0, f32::max)
    }

    /// The track for `property` on `target`, if there is one.
    #[must_use]
    pub fn track(&self, target: &str, property: &str) -> Option<&Track> {
        self.tracks
            .iter()
            .find(|t| t.target == target && t.property == property)
    }

    /// Sets a key: `property` of `target` is `value` at `time`, going on
    /// to the next key with `ease`. A key already at that time is
    /// replaced; the track is made if it's new.
    pub fn key(&mut self, target: &str, property: &str, time: f32, value: KeyValue, ease: Ease) {
        let at = self
            .tracks
            .iter()
            .position(|t| t.target == target && t.property == property);
        let track = if let Some(i) = at {
            &mut self.tracks[i]
        } else {
            self.tracks.push(Track {
                target: target.to_string(),
                property: property.to_string(),
                keys: Vec::new(),
            });
            let last = self.tracks.len() - 1;
            &mut self.tracks[last]
        };
        let key = Key { time, value, ease };
        if let Some(same) = track.keys.iter_mut().find(|k| (k.time - time).abs() < 1e-6) {
            *same = key;
        } else {
            let i = track.keys.partition_point(|k| k.time <= time);
            track.keys.insert(i, key);
        }
    }

    /// Adds an event at `time`, keeping them by time.
    pub fn event(&mut self, time: f32, name: &str) {
        let i = self.events.partition_point(|e| e.time <= time);
        self.events.insert(
            i,
            KeyEvent {
                time,
                name: name.to_string(),
            },
        );
    }

    /// What's wrong with the clip, for `automata check` and editors:
    /// properties that can't be keyed, values of the wrong kind, keys at
    /// odd times.
    #[must_use]
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.length.is_finite() || self.length < 0.0 {
            out.push(format!("its length ({}) isn't a time", self.length));
        }
        for track in &self.tracks {
            let who = if track.target.is_empty() {
                track.property.clone()
            } else {
                format!("{} of {}", track.property, track.target)
            };
            let Some(kind) = property_kind(&track.property) else {
                out.push(format!(
                    "{who}: {:?} can't be keyed (see the keyable properties)",
                    track.property
                ));
                continue;
            };
            if track.keys.is_empty() {
                out.push(format!("{who} has no keys"));
                continue;
            }
            if bone_property(&track.property).is_some() && !track.target.is_empty() {
                out.push(format!(
                    "{who}: bone tracks animate the clip's own model (leave the target out)"
                ));
            }
            let first = track.keys[0].value;
            for key in &track.keys {
                if !key.time.is_finite() || key.time < 0.0 {
                    out.push(format!("{who}: a key at {} isn't a time", key.time));
                }
                if !key.value.is_finite() {
                    out.push(format!("{who}: the key at {}s isn't a number", key.time));
                }
                if std::mem::discriminant(&key.value) != std::mem::discriminant(&first) {
                    out.push(format!(
                        "{who}: the key at {}s is a {} but the first is a {}",
                        key.time,
                        key.value.type_name(),
                        first.type_name()
                    ));
                    break;
                }
            }
            if !kind.accepts(first) {
                out.push(format!(
                    "{who} takes {}, not a {}",
                    kind.describe(),
                    first.type_name()
                ));
            }
        }
        let duration = self.duration();
        for event in &self.events {
            if event.name.trim().is_empty() {
                out.push(format!("the event at {}s has no name", event.time));
            }
            if !event.time.is_finite() || event.time < 0.0 || event.time > duration + 1e-4 {
                out.push(format!(
                    "event {:?} at {}s is outside the clip (0 to {duration}s)",
                    event.name, event.time
                ));
            }
        }
        out
    }
}

/// What kind of value a keyable property takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    /// A number.
    Number,
    /// A vector (x, y, z).
    Vector,
    /// An RGB colour: a vector or a colour (alpha ignored).
    Rgb,
    /// An RGBA colour or 4-vector (a vector gets alpha 1).
    Rgba,
    /// An attribute: a number, vector, colour or flag (flags step).
    Attribute,
    /// On or off (steps from key to key).
    Flag,
}

impl ValueKind {
    /// Whether a key of `value`'s kind fits.
    #[must_use]
    pub fn accepts(self, value: KeyValue) -> bool {
        match self {
            ValueKind::Number => matches!(value, KeyValue::Float(_)),
            ValueKind::Vector => matches!(value, KeyValue::Vec3(_)),
            ValueKind::Rgb | ValueKind::Rgba => {
                matches!(value, KeyValue::Vec3(_) | KeyValue::Color(_))
            }
            ValueKind::Attribute => true,
            ValueKind::Flag => matches!(value, KeyValue::Bool(_)),
        }
    }

    /// What it takes, for messages.
    #[must_use]
    pub fn describe(self) -> &'static str {
        match self {
            ValueKind::Number => "a number",
            ValueKind::Vector => "a vector (x, y, z)",
            ValueKind::Rgb => "a colour (r, g, b)",
            ValueKind::Rgba => "a colour (r, g, b, a)",
            ValueKind::Attribute => "a number, vector, colour or flag",
            ValueKind::Flag => "on or off (true or false)",
        }
    }
}

/// The properties that can be keyed, with what they take and the
/// component the entity needs (`attributes.<name>` and the material's
/// shader numbers follow patterns: see [`property_kind`]).
pub const KEYABLE: &[(&str, ValueKind, &str)] = &[
    ("transform.position", ValueKind::Vector, "Transform"),
    ("transform.rotation", ValueKind::Vector, "Transform"),
    ("transform.scale", ValueKind::Vector, "Transform"),
    ("mesh_visual.color", ValueKind::Rgba, "Mesh Renderer"),
    ("mesh_visual.emissive", ValueKind::Rgb, "Mesh Renderer"),
    ("point_light.color", ValueKind::Rgb, "Point Light"),
    ("point_light.intensity", ValueKind::Number, "Point Light"),
    ("point_light.range", ValueKind::Number, "Point Light"),
    ("spot_light.color", ValueKind::Rgb, "Spot Light"),
    ("spot_light.intensity", ValueKind::Number, "Spot Light"),
    ("spot_light.range", ValueKind::Number, "Spot Light"),
    (
        "directional_light.color",
        ValueKind::Rgb,
        "Directional Light",
    ),
    (
        "directional_light.ambient",
        ValueKind::Number,
        "Directional Light",
    ),
    ("camera.position", ValueKind::Vector, "Camera"),
    ("camera.target", ValueKind::Vector, "Camera"),
    ("camera.fov", ValueKind::Number, "Camera"),
    ("audio_source.volume", ValueKind::Number, "Audio Source"),
    // A hit volume switched on for part of a clip (a punch's active
    // frames, a hazard's pulse).
    ("hit_volume.active", ValueKind::Flag, "Hit Volume"),
    // The Environment's weather (`automata_renderer::WEATHER_FIELDS`),
    // 0 to 1 (the haze colour linear RGB).
    ("weather.rain", ValueKind::Number, "Environment"),
    ("weather.snow", ValueKind::Number, "Environment"),
    ("weather.dust", ValueKind::Number, "Environment"),
    ("weather.wetness", ValueKind::Number, "Environment"),
    ("weather.snow_cover", ValueKind::Number, "Environment"),
    ("weather.wind", ValueKind::Number, "Environment"),
    ("weather.gusts", ValueKind::Number, "Environment"),
    ("weather.clouds", ValueKind::Number, "Environment"),
    ("weather.haze", ValueKind::Number, "Environment"),
    ("weather.haze_color", ValueKind::Rgb, "Environment"),
    ("weather.fog_noise", ValueKind::Number, "Environment"),
    ("weather.dim", ValueKind::Number, "Environment"),
    ("weather.lightning", ValueKind::Number, "Environment"),
];

/// What a bone track keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BoneProperty {
    /// The bone's turn from its parent (Euler degrees, XYZ order).
    Rotation,
    /// The bone's offset from its parent (in the model's units).
    Position,
}

impl BoneProperty {
    /// The path's ending (`"rotation"`, `"position"`).
    #[must_use]
    pub fn suffix(self) -> &'static str {
        match self {
            Self::Rotation => "rotation",
            Self::Position => "position",
        }
    }
}

/// The bone and what of it a `bone.<name>.rotation` or
/// `bone.<name>.position` path keys (the name may hold dots, as in
/// `bone.UpperArm.L.rotation`). These animate a bone of the clip's own
/// model, like the model's clips do.
#[must_use]
pub fn bone_property(path: &str) -> Option<(&str, BoneProperty)> {
    let rest = path.strip_prefix("bone.")?;
    let (name, prop) = if let Some(name) = rest.strip_suffix(".rotation") {
        (name, BoneProperty::Rotation)
    } else {
        (rest.strip_suffix(".position")?, BoneProperty::Position)
    };
    (!name.trim().is_empty()).then_some((name, prop))
}

/// The path of a bone track (see [`bone_property`]).
#[must_use]
pub fn bone_path(bone: &str, prop: BoneProperty) -> String {
    format!("bone.{bone}.{}", prop.suffix())
}

/// The shader number a `material.*` path names: `material.p0` /
/// `material.p1` (all four of `p0` / `p1`, as a 4-vector) → `(0, 4)` /
/// `(4, 4)`; `material.p0.x` … `material.p1.w` → `(index, 1)`.
#[must_use]
pub fn shader_param(path: &str) -> Option<(usize, usize)> {
    let rest = path.strip_prefix("material.")?;
    let (vector, part) = match rest.split_once('.') {
        Some((v, p)) => (v, Some(p)),
        None => (rest, None),
    };
    let base = match vector {
        "p0" => 0,
        "p1" => 4,
        _ => return None,
    };
    match part {
        None => Some((base, 4)),
        Some(p) => {
            let i = ["x", "y", "z", "w"].iter().position(|c| *c == p)?;
            Some((base + i, 1))
        }
    }
}

/// What `path` takes, or `None` when it can't be keyed. The keyable
/// properties are [`KEYABLE`], `attributes.<name>` (an entity attribute:
/// numbers, vectors, colours, flags) and the material's custom-shader
/// numbers (`material.p0`, `material.p1`, `material.p0.x` …
/// `material.p1.w`; see [`shader_param`]).
#[must_use]
pub fn property_kind(path: &str) -> Option<ValueKind> {
    if let Some((_, kind, _)) = KEYABLE.iter().find(|(p, _, _)| *p == path) {
        return Some(*kind);
    }
    if bone_property(path).is_some() {
        return Some(ValueKind::Vector);
    }
    if path
        .strip_prefix("attributes.")
        .is_some_and(|name| !name.trim().is_empty())
    {
        return Some(ValueKind::Attribute);
    }
    match shader_param(path) {
        Some((_, 4)) => Some(ValueKind::Rgba),
        Some(_) => Some(ValueKind::Number),
        None => None,
    }
}

/// Why a clip didn't load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyClipError {
    /// No file at the path.
    NotFound(String),
    /// The file isn't a keyframe clip.
    Invalid {
        /// The path asked for.
        path: String,
        /// What's wrong.
        message: String,
    },
}

impl std::fmt::Display for KeyClipError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyClipError::NotFound(p) => write!(f, "keyframe clip not found: {p}"),
            KeyClipError::Invalid { path, message } => {
                write!(f, "{path} isn't a keyframe clip: {message}")
            }
        }
    }
}

impl std::error::Error for KeyClipError {}

type ClipEntry = (Option<SystemTime>, Result<Arc<KeyClip>, String>);

static CLIPS: Mutex<BTreeMap<PathBuf, ClipEntry>> = Mutex::new(BTreeMap::new());

/// Loads a clip through the shared cache: relative paths resolve like
/// model paths (against the asset root, then the working directory); a
/// file that changed on disk is read again.
///
/// # Errors
/// The file is missing or isn't a keyframe clip.
pub fn load_key_clip(path: &str) -> Result<Arc<KeyClip>, KeyClipError> {
    let resolved = crate::resolve(path);
    let key = std::fs::canonicalize(&resolved).unwrap_or(resolved);
    let stamp = crate::modified(&key);
    if stamp.is_none() {
        return Err(KeyClipError::NotFound(path.to_string()));
    }
    let invalid = |message: String| KeyClipError::Invalid {
        path: path.to_string(),
        message,
    };
    if let Some((t, result)) = CLIPS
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
        .and_then(|text| KeyClip::parse(&text))
        .map(Arc::new);
    CLIPS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key, (stamp, result.clone()));
    result.map_err(invalid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn bone_paths_name_any_bone_and_key_vectors() {
        assert_eq!(
            bone_property("bone.UpperArm.L.rotation"),
            Some(("UpperArm.L", BoneProperty::Rotation))
        );
        assert_eq!(
            bone_property("bone.mixamorig:Hips.position"),
            Some(("mixamorig:Hips", BoneProperty::Position))
        );
        assert_eq!(bone_property("bone..rotation"), None);
        assert_eq!(bone_property("bone.Arm.scale"), None);
        assert_eq!(bone_property("transform.rotation"), None);
        assert_eq!(property_kind("bone.Head.rotation"), Some(ValueKind::Vector));
        assert_eq!(
            bone_path("Arm.L", BoneProperty::Rotation),
            "bone.Arm.L.rotation"
        );
        let mut clip = KeyClip::new();
        clip.key(
            "",
            "bone.Head.rotation",
            0.0,
            KeyValue::Float(1.0),
            Ease::Linear,
        );
        assert_eq!(clip.problems().len(), 1, "a bone turn is a vector");
    }

    #[test]
    fn every_ease_has_a_name_that_reads_back_and_runs_from_0_to_1() {
        let names = Ease::names();
        // Step and smooth, plus `ctx.tween`'s 31 (linear and 30 curves).
        assert_eq!(names.len(), 33);
        for name in names {
            let ease = Ease::from_name(&name).unwrap();
            assert_eq!(ease.name(), name);
            assert!(close(ease.apply(0.0), 0.0), "{name}");
            assert!(close(ease.apply(1.0), 1.0), "{name}");
        }
        let out_cubic = Some(Ease::Tween(Family::Cubic, Ends::Out));
        assert_eq!(Ease::from_name("easeOutCubic"), out_cubic);
        assert_eq!(Ease::from_name("ease-out-cubic"), out_cubic);
        assert_eq!(Ease::from_name("OutCubic"), out_cubic);
        assert_eq!(Ease::from_name("wobble"), None);
        // The curves `ctx.tween` uses (spot checks against easings.net).
        let ease = |n: &str, t: f32| Ease::from_name(n).unwrap().apply(t);
        assert!(close(ease("out_cubic", 0.5), 0.875));
        assert!(close(ease("in_quad", 0.5), 0.25));
        assert!(close(ease("in_out_quad", 0.25), 0.125));
        assert!(close(ease("out_bounce", 0.5), 0.765_625));
        assert!(ease("out_back", 0.6) > 1.0, "back overshoots");
    }

    fn door() -> KeyClip {
        let mut clip = KeyClip::new();
        clip.looping = false;
        clip.key(
            "Panel",
            "transform.rotation",
            0.0,
            KeyValue::Vec3([0.0; 3]),
            Ease::Tween(Family::Cubic, Ends::Out),
        );
        clip.key(
            "Panel",
            "transform.rotation",
            1.0,
            KeyValue::Vec3([0.0, 90.0, 0.0]),
            Ease::Linear,
        );
        clip.key(
            "",
            "point_light.intensity",
            0.0,
            KeyValue::Float(0.0),
            Ease::Step,
        );
        clip.key(
            "",
            "point_light.intensity",
            0.5,
            KeyValue::Float(4.0),
            Ease::Linear,
        );
        clip.event(1.0, "opened");
        clip
    }

    #[test]
    fn tracks_ease_between_keys_and_hold_outside_them() {
        let clip = door();
        let rot = clip.track("Panel", "transform.rotation").unwrap();
        assert!(close(rot.sample(-1.0).unwrap()[1], 0.0));
        assert!(close(rot.sample(0.5).unwrap()[1], 90.0 * 0.875));
        assert!(close(rot.sample(2.0).unwrap()[1], 90.0));
        let light = clip.track("", "point_light.intensity").unwrap();
        assert!(close(light.sample(0.49).unwrap()[0], 0.0), "step holds");
        assert!(close(light.sample(0.5).unwrap()[0], 4.0));
        assert!(close(clip.duration(), 1.0));
        assert_eq!(clip.problems(), Vec::<String>::new());
    }

    #[test]
    fn smooth_keys_pass_through_and_never_overshoot_peaks() {
        let mut clip = KeyClip::new();
        for (t, v) in [(0.0, 0.0), (1.0, 2.0), (2.0, 3.0), (3.0, 0.0)] {
            clip.key("", "attributes.glow", t, KeyValue::Float(v), Ease::Smooth);
        }
        let track = &clip.tracks[0];
        for (t, v) in [(0.0, 0.0), (1.0, 2.0), (2.0, 3.0), (3.0, 0.0)] {
            assert!(close(track.sample(t).unwrap()[0], v));
        }
        for i in 0..=300 {
            let v = track.sample(i as f32 / 100.0).unwrap()[0];
            assert!((-1e-4..=3.0001).contains(&v), "{v} at {i}");
        }
        // Rising through key 1, its tangent isn't flat: the curve is
        // already climbing faster than a straight line would just after it.
        let after = track.sample(1.1).unwrap()[0];
        assert!(after > 2.0 && after < 2.3, "{after}");
        // Flags always step.
        let mut flags = KeyClip::new();
        flags.key(
            "",
            "attributes.lit",
            0.0,
            KeyValue::Bool(false),
            Ease::Linear,
        );
        flags.key(
            "",
            "attributes.lit",
            1.0,
            KeyValue::Bool(true),
            Ease::Linear,
        );
        assert_eq!(flags.tracks[0].value_at(0.9), Some(KeyValue::Bool(false)));
        assert_eq!(flags.tracks[0].value_at(1.0), Some(KeyValue::Bool(true)));
    }

    #[test]
    fn files_round_trip_and_read_plainly_written_values() {
        let clip = door();
        let text = clip.to_ron("door");
        assert!(text.contains("ease: \"out_cubic\""), "{text}");
        assert!(text.contains("(0.0, 90.0, 0.0)"), "{text}");
        assert_eq!(KeyClip::parse(&text).unwrap(), clip);
        let hand = r#"(
            length: 2,
            tracks: [
                (property: "mesh_visual.color", keys: [
                    (time: 1, value: (1, 0, 0, 1), ease: "easeInOutSine"),
                    (time: 0, value: (1, 1, 1, 1)),
                ]),
                (property: "attributes.on", keys: [(time: 0, value: true)]),
                (property: "camera.fov", keys: [(time: 0, value: 60)]),
                (target: "Panel", property: "transform.position", keys: [
                    (time: 0, value: (0, -2, 3)),
                    (time: 1, value: (0.5, 1, -1.5), ease: "step"),
                ]),
                (property: "attributes.hp", keys: [(time: 0, value: -3)]),
            ],
        )"#;
        let read = KeyClip::parse(hand).unwrap();
        assert!(read.looping);
        assert!(close(read.duration(), 2.0));
        assert_eq!(read.tracks[0].keys[0].time, 0.0, "keys come sorted");
        assert_eq!(
            read.tracks[0].keys[1].value,
            KeyValue::Color([1.0, 0.0, 0.0, 1.0])
        );
        assert_eq!(read.tracks[1].keys[0].value, KeyValue::Bool(true));
        assert_eq!(read.tracks[2].keys[0].value, KeyValue::Float(60.0));
        let panel = read.track("Panel", "transform.position").unwrap();
        assert_eq!(panel.keys[0].value, KeyValue::Vec3([0.0, -2.0, 3.0]));
        assert_eq!(panel.keys[1].value, KeyValue::Vec3([0.5, 1.0, -1.5]));
        assert_eq!(panel.keys[1].ease, Ease::Step);
        assert_eq!(
            read.track("", "attributes.hp").unwrap().keys[0].value,
            KeyValue::Float(-3.0)
        );
        let bad = KeyClip::parse(
            r#"(tracks: [(property: "x", keys: [(time: 0, value: 1, ease: "wobble")])])"#,
        );
        assert!(bad.unwrap_err().contains("unknown ease"));
    }

    #[test]
    fn problems_name_what_cannot_be_keyed_and_mismatched_values() {
        let mut clip = KeyClip::new();
        clip.key(
            "",
            "transform.wobble",
            0.0,
            KeyValue::Float(1.0),
            Ease::Linear,
        );
        clip.key(
            "",
            "transform.position",
            0.0,
            KeyValue::Float(1.0),
            Ease::Linear,
        );
        clip.key(
            "Lamp",
            "point_light.intensity",
            0.0,
            KeyValue::Float(1.0),
            Ease::Linear,
        );
        clip.key(
            "Lamp",
            "point_light.intensity",
            1.0,
            KeyValue::Vec3([1.0; 3]),
            Ease::Linear,
        );
        clip.length = 2.0;
        clip.event(5.0, "late");
        let problems = clip.problems().join("\n");
        assert!(
            problems.contains("\"transform.wobble\" can't be keyed"),
            "{problems}"
        );
        assert!(
            problems.contains("transform.position takes a vector"),
            "{problems}"
        );
        assert!(
            problems.contains("point_light.intensity of Lamp: the key at 1s is a vector"),
            "{problems}"
        );
        assert!(
            problems.contains("event \"late\" at 5s is outside the clip"),
            "{problems}"
        );
        assert_eq!(property_kind("material.p1.z"), Some(ValueKind::Number));
        assert_eq!(shader_param("material.p1.z"), Some((6, 1)));
        assert_eq!(property_kind("material.p0"), Some(ValueKind::Rgba));
        assert_eq!(property_kind("material.p2"), None);
        assert_eq!(property_kind("attributes."), None);
        assert_eq!(key_clip_name("anims/door_open.clip.ron"), "door_open");
        // Every weather field keys on the Environment.
        for name in automata_renderer::WEATHER_FIELDS {
            let kind = if name == "haze_color" {
                ValueKind::Rgb
            } else {
                ValueKind::Number
            };
            assert_eq!(
                property_kind(&format!("weather.{name}")),
                Some(kind),
                "{name}"
            );
        }
        assert_eq!(property_kind("weather.drizzle"), None);
        assert!(is_key_clip_path(Path::new("a/B.CLIP.RON")));
    }

    #[test]
    fn the_cache_rereads_a_changed_file() {
        let dir = std::env::temp_dir().join(format!("automata-key-clip-{}", std::process::id()));
        let path = dir.join("pulse.clip.ron");
        let mut clip = KeyClip::new();
        clip.key(
            "",
            "point_light.intensity",
            0.0,
            KeyValue::Float(1.0),
            Ease::Linear,
        );
        clip.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("// A keyframe clip"), "{text}");
        assert!(text.contains("\"pulse\""), "{text}");
        let p = path.to_str().unwrap();
        assert_eq!(*load_key_clip(p).unwrap(), clip);
        clip.length = 3.0;
        std::thread::sleep(std::time::Duration::from_millis(20));
        clip.save(&path).unwrap();
        // Make sure the stamp moves on file systems with coarse times.
        let later = SystemTime::now() + std::time::Duration::from_secs(2);
        let _ = std::fs::File::options()
            .write(true)
            .open(&path)
            .and_then(|f| f.set_modified(later));
        assert!(close(load_key_clip(p).unwrap().length, 3.0));
        assert!(matches!(
            load_key_clip(dir.join("nope.clip.ron").to_str().unwrap()),
            Err(KeyClipError::NotFound(_))
        ));
        std::fs::remove_dir_all(dir).ok();
    }
}
