//! Replication's building blocks (ROADMAP F1c), without the engine.
//!
//! `automata_core::net` copies objects between machines: the machine in
//! charge of an object reads it from its world, and everyone else gets its
//! state about 30 times a second and shows it a little in the past,
//! blended between the states received. This module has the parts that
//! don't need a world, so they're tested on their own:
//!
//! - [`ObjectState`]: what's copied of one object (its place, animation
//!   and synced attributes), and [`StateDelta`], the difference between
//!   two of them;
//! - [`RepMsg`]: the messages, carried by [`Session::send_system`]:
//!   snapshots (delta-compressed against a state the receiver
//!   acknowledged), owners' updates, the scene's objects for a joining
//!   player, spawns, despawns and ownership changes;
//! - [`Baselines`] (the server's record of what it sent each client) and
//!   [`Received`] (a client's record of what it got), which agree on the
//!   state each delta starts from;
//! - [`Track`], the states received for one object, sampled at any time
//!   with interpolation (and a short extrapolation over lost packets);
//! - [`Clock`], which maps a sender's clock onto ours;
//! - [`Input`]: one frame of a player's controls for an object the server
//!   moves for them (*predicted* objects, ROADMAP F1i), sent in
//!   [`RepMsg::Input`] with the unacknowledged ones repeated.
//!
//! States go over the wire quantized ([`ObjectState::quantized`]):
//! positions to the millimetre as variable-length integers (raw floats
//! beyond 16 km), rotations as the smallest three components in 32 bits,
//! velocities to the centimetre per second, ids as variable-length
//! integers. A moving object costs about half what full floats did.
//!
//! [`Session::send_system`]: crate::Session::send_system

use std::collections::{BTreeMap, VecDeque};

use crate::wire::Reader;

/// An object's id in a network game, the same on every machine. Objects
/// placed in the scene get small ones from the server, spawned objects
/// ids from [`FIRST_SPAWNED`] up.
pub type NetId = u32;

/// The first id given to a spawned object.
pub const FIRST_SPAWNED: NetId = 1 << 20;

/// How many past snapshots a server remembers per client (and a client
/// keeps) as delta baselines: about a second at 30 a second.
pub const HISTORY: usize = 32;

/// A synced attribute's value (the scene file's attribute types).
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// True or false.
    Bool(bool),
    /// A whole number.
    Int(i64),
    /// A real number.
    Float(f64),
    /// Text.
    Text(String),
    /// A 3D vector.
    Vec3([f32; 3]),
    /// A colour.
    Color([f32; 4]),
}

/// Where an object is: position, rotation (a quaternion, `x y z w`) and
/// scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// Position.
    pub position: [f32; 3],
    /// Rotation quaternion `[x, y, z, w]`.
    pub rotation: [f32; 4],
    /// Scale per axis.
    pub scale: [f32; 3],
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
        }
    }
}

/// What an object's animation is doing.
#[derive(Clone, Debug, PartialEq)]
pub enum AnimSync {
    /// Playing clips directly.
    Clip {
        /// The clip, or `None` in the rest pose.
        clip: Option<String>,
        /// Seconds into it.
        time: f32,
        /// Playback rate.
        speed: f32,
        /// Whether it starts over at the end.
        looping: bool,
        /// Whether time advances.
        playing: bool,
    },
    /// An animation graph picks the clips: its number parameters.
    Graph {
        /// `(name, value)` in name order.
        params: Vec<(String, f32)>,
    },
}

/// What's copied of one object.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObjectState {
    /// Its place (`None` when the transform isn't synced).
    pub pose: Option<Pose>,
    /// Its velocity in metres per second (`None` when not synced): shown
    /// to scripts, and followed past the newest state over lost packets.
    pub velocity: Option<[f32; 3]>,
    /// Its animation (`None` when not synced or it has none).
    pub anim: Option<AnimSync>,
    /// Its synced attributes, in name order.
    pub attrs: Vec<(String, Value)>,
}

impl ObjectState {
    /// The state as the receiver rebuilds it: positions to the millimetre,
    /// rotations to the 32-bit smallest three, velocities to the
    /// centimetre per second. The server keeps these as baselines, so
    /// what it compares is what the client has.
    #[must_use]
    pub fn quantized(&self) -> Self {
        let mut s = self.clone();
        if let Some(p) = s.pose.as_mut() {
            p.position = quantize_position(p.position);
            p.rotation = unpack_rotation(pack_rotation(p.rotation));
        }
        if let Some(v) = s.velocity.as_mut() {
            *v = quantize_velocity(*v);
        }
        s
    }
}

/// One frame of a player's controls for a *predicted* object (one the
/// server moves for them, ROADMAP F1i): the velocity its script asked
/// for, how long the frame was, and which way it faces. The player moves
/// it the same way at once and the server checks it: each input is
/// numbered so the server can say which it has done.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Input {
    /// Its number, from 1, one more each frame.
    pub seq: u32,
    /// The frame's length in seconds.
    pub dt: f32,
    /// The velocity asked for (metres per second).
    pub velocity: [f32; 3],
    /// Which way it faces (`x y z w`).
    pub rotation: [f32; 4],
}

impl Input {
    /// The input as the server reads it (`dt` in tenths of a millisecond,
    /// the velocity to the centimetre per second, the rotation in 32
    /// bits): the player moves by this, so both move alike.
    #[must_use]
    pub fn quantized(self) -> Self {
        Self {
            seq: self.seq,
            dt: from_steps(to_steps(self.dt, DT_STEPS).clamp(0, 0xffff), DT_STEPS),
            velocity: quantize_velocity(self.velocity),
            rotation: unpack_rotation(pack_rotation(self.rotation)),
        }
    }
}

/// The most inputs one [`InputBatch`] carries (the newest).
pub const MAX_INPUTS: usize = 64;

/// A player's newest inputs for one object, in order and numbered one
/// after another (the ones the server hasn't acknowledged, repeated so a
/// lost packet costs nothing), and what its animation is doing.
#[derive(Clone, Debug, PartialEq)]
pub struct InputBatch {
    /// The object.
    pub id: NetId,
    /// Consecutive inputs, oldest first (at most [`MAX_INPUTS`] are sent).
    pub inputs: Vec<Input>,
    /// Its animation, when it's copied.
    pub anim: Option<AnimSync>,
}

// --- encoding --------------------------------------------------------------

/// A growing byte buffer (little-endian).
#[derive(Default)]
struct Buf(Vec<u8>);

impl Buf {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.u32(v.to_bits());
    }
    fn f64(&mut self, v: f64) {
        self.u64(v.to_bits());
    }
    fn f32s(&mut self, v: &[f32]) {
        for x in v {
            self.f32(*x);
        }
    }
    /// A lightning strike's message.
    fn strike(&mut self, angle: f32, distance: f32, seed: f32) {
        self.u8(STRIKE);
        self.f32s(&[angle, distance, seed]);
    }
    fn str8(&mut self, v: &str) {
        let b = cut(v, 255).as_bytes();
        self.u8(u8::try_from(b.len()).unwrap_or(u8::MAX));
        self.0.extend_from_slice(b);
    }
    fn str16(&mut self, v: &str) {
        let b = cut(v, usize::from(u16::MAX)).as_bytes();
        self.u16(u16::try_from(b.len()).unwrap_or(u16::MAX));
        self.0.extend_from_slice(b);
    }
    /// A count that's been checked to fit (lists are cut to `u16::MAX`).
    fn count(&mut self, n: usize) {
        self.u16(u16::try_from(n).unwrap_or(u16::MAX));
    }
    /// An unsigned number in 7-bit groups, low first (small ones are short).
    fn var(&mut self, mut v: u64) {
        while v >= 0x80 {
            #[allow(clippy::cast_possible_truncation)] // the low 7 bits
            self.u8((v as u8 & 0x7f) | 0x80);
            v >>= 7;
        }
        #[allow(clippy::cast_possible_truncation)] // under 0x80
        self.u8(v as u8);
    }
    /// A signed number, zigzagged so small negatives are short too.
    fn zig(&mut self, v: i64) {
        #[allow(clippy::cast_sign_loss)] // the zigzag's bit pattern
        self.var(((v << 1) ^ (v >> 63)) as u64);
    }
}

fn read_var(r: &mut Reader<'_>) -> Option<u64> {
    let mut v = 0u64;
    for i in 0..10 {
        let b = r.u8()?;
        v |= u64::from(b & 0x7f) << (7 * i);
        if b & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

fn read_zig(r: &mut Reader<'_>) -> Option<i64> {
    let v = read_var(r)?;
    #[allow(clippy::cast_possible_wrap)] // undoing the zigzag
    Some((v >> 1) as i64 ^ -((v & 1) as i64))
}

fn read_id(r: &mut Reader<'_>) -> Option<NetId> {
    NetId::try_from(read_var(r)?).ok()
}

// --- quantization ------------------------------------------------------------

/// Positions go to the millimetre while every axis is closer to the
/// origin than this (metres); further out an f32 can't hold millimetres
/// exactly, so they go whole.
const QUANTIZED_RANGE: f32 = 16_000.0;

fn quantizable(p: &[f32; 3]) -> bool {
    p.iter().all(|x| x.is_finite() && x.abs() < QUANTIZED_RANGE)
}

/// `x` in `1/scale` steps (clamped far beyond any game's numbers).
#[allow(clippy::cast_possible_truncation)] // clamped first
fn to_steps(x: f32, scale: f64) -> i64 {
    if !x.is_finite() {
        return 0;
    }
    (f64::from(x) * scale).round().clamp(-1e15, 1e15) as i64
}

#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn from_steps(q: i64, scale: f64) -> f32 {
    (q as f64 / scale) as f32
}

const MILLIMETRES: f64 = 1000.0;
const CENTIMETRES: f64 = 100.0;
/// Input frame lengths go in tenths of a millisecond.
const DT_STEPS: f64 = 10_000.0;
/// Each of the three smaller rotation components, scaled to ±1, in
/// `±ROTATION_STEPS` steps (10 bits each with zero exact).
const ROTATION_STEPS: f32 = 511.0;

/// A rotation as its three smallest components (the largest follows from
/// them, made positive): 2 bits for which is largest, 10 bits each.
#[must_use]
pub fn pack_rotation(q: [f32; 4]) -> u32 {
    let len = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    let q = if len.is_finite() && len > 1e-6 {
        q.map(|v| v / len)
    } else {
        [0.0, 0.0, 0.0, 1.0]
    };
    let mut big = 3;
    for i in 0..3 {
        if q[i].abs() > q[big].abs() {
            big = i;
        }
    }
    let sign = if q[big] < 0.0 { -1.0 } else { 1.0 };
    #[allow(clippy::cast_possible_truncation)] // 0..=3
    let mut bits = big as u32;
    let mut shift = 2;
    for (i, v) in q.iter().enumerate() {
        if i == big {
            continue;
        }
        let unit = (v * sign / std::f32::consts::FRAC_1_SQRT_2).clamp(-1.0, 1.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=1022
        let n = ((unit * ROTATION_STEPS).round() + ROTATION_STEPS) as u32;
        bits |= n << shift;
        shift += 10;
    }
    bits
}

/// The rotation [`pack_rotation`] packed (normalized).
#[must_use]
pub fn unpack_rotation(bits: u32) -> [f32; 4] {
    let big = (bits & 3) as usize;
    let mut q = [0.0f32; 4];
    let mut shift = 2;
    let mut sum = 0.0;
    for (i, v) in q.iter_mut().enumerate() {
        if i == big {
            continue;
        }
        #[allow(clippy::cast_precision_loss)] // 10 bits
        let n = ((bits >> shift) & 0x3ff) as f32;
        *v = (n - ROTATION_STEPS) / ROTATION_STEPS * std::f32::consts::FRAC_1_SQRT_2;
        sum += *v * *v;
        shift += 10;
    }
    q[big] = (1.0 - sum).max(0.0).sqrt();
    let len = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if len > 1e-6 {
        q.map(|v| v / len)
    } else {
        [0.0, 0.0, 0.0, 1.0]
    }
}

fn quantize_position(p: [f32; 3]) -> [f32; 3] {
    if quantizable(&p) {
        p.map(|x| from_steps(to_steps(x, MILLIMETRES), MILLIMETRES))
    } else {
        p
    }
}

fn quantize_velocity(v: [f32; 3]) -> [f32; 3] {
    v.map(|x| from_steps(to_steps(x, CENTIMETRES), CENTIMETRES))
}

fn write_velocity(b: &mut Buf, v: &[f32; 3]) {
    for x in v {
        b.zig(to_steps(*x, CENTIMETRES));
    }
}

fn read_velocity(r: &mut Reader<'_>) -> Option<[f32; 3]> {
    let mut v = [0.0; 3];
    for x in &mut v {
        *x = from_steps(read_zig(r)?, CENTIMETRES);
    }
    Some(v)
}

/// `text` cut to at most `max` bytes, on a character boundary.
fn cut(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn read_f32s<const N: usize>(r: &mut Reader<'_>) -> Option<[f32; N]> {
    let mut out = [0.0; N];
    for v in &mut out {
        *v = r.f32()?;
    }
    Some(out)
}

fn write_value(b: &mut Buf, v: &Value) {
    match v {
        Value::Bool(x) => {
            b.u8(0);
            b.u8(u8::from(*x));
        }
        Value::Int(x) => {
            b.u8(1);
            b.i64(*x);
        }
        Value::Float(x) => {
            b.u8(2);
            b.f64(*x);
        }
        Value::Text(x) => {
            b.u8(3);
            b.str16(x);
        }
        Value::Vec3(x) => {
            b.u8(4);
            b.f32s(x);
        }
        Value::Color(x) => {
            b.u8(5);
            b.f32s(x);
        }
    }
}

fn read_value(r: &mut Reader<'_>) -> Option<Value> {
    Some(match r.u8()? {
        0 => Value::Bool(r.u8()? != 0),
        1 => Value::Int(r.i64()?),
        2 => Value::Float(r.f64()?),
        3 => Value::Text(r.str16()?),
        4 => Value::Vec3(read_f32s(r)?),
        5 => Value::Color(read_f32s(r)?),
        _ => return None,
    })
}

fn write_anim(b: &mut Buf, a: Option<&AnimSync>) {
    match a {
        None => b.u8(0),
        Some(AnimSync::Clip {
            clip,
            time,
            speed,
            looping,
            playing,
        }) => {
            b.u8(1);
            b.str8(clip.as_deref().unwrap_or(""));
            b.u8(u8::from(clip.is_some()) | u8::from(*looping) << 1 | u8::from(*playing) << 2);
            b.f32(*time);
            b.f32(*speed);
        }
        Some(AnimSync::Graph { params }) => {
            b.u8(2);
            let params = &params[..params.len().min(255)];
            b.u8(u8::try_from(params.len()).unwrap_or(u8::MAX));
            for (name, value) in params {
                b.str8(name);
                b.f32(*value);
            }
        }
    }
}

#[allow(clippy::option_option)] // cut short / no animation / one
fn read_anim(r: &mut Reader<'_>) -> Option<Option<AnimSync>> {
    Some(match r.u8()? {
        0 => None,
        1 => {
            let clip = r.str8()?;
            let flags = r.u8()?;
            Some(AnimSync::Clip {
                clip: (flags & 1 != 0).then_some(clip),
                looping: flags & 2 != 0,
                playing: flags & 4 != 0,
                time: r.f32()?,
                speed: r.f32()?,
            })
        }
        2 => {
            let n = r.u8()?;
            let mut params = Vec::with_capacity(usize::from(n));
            for _ in 0..n {
                params.push((r.str8()?, r.f32()?));
            }
            Some(AnimSync::Graph { params })
        }
        _ => return None,
    })
}

const POSITION: u8 = 1;
const ROTATION: u8 = 2;
const SCALE: u8 = 4;
const NO_POSE: u8 = 8;
const ANIM: u8 = 16;
const ATTRS: u8 = 32;
const VELOCITY: u8 = 64;
/// With [`POSITION`]: the position is whole floats (it's beyond
/// [`QUANTIZED_RANGE`]), not millimetres.
const POSITION_RAW: u8 = 128;

/// The difference between two [`ObjectState`]s: what a snapshot sends for
/// an object that changed.
#[derive(Clone, Debug, Default, PartialEq)]
#[allow(clippy::option_option)] // unchanged / now none / now some
pub struct StateDelta {
    position: Option<[f32; 3]>,
    rotation: Option<[f32; 4]>,
    scale: Option<[f32; 3]>,
    no_pose: bool,
    velocity: Option<Option<[f32; 3]>>,
    anim: Option<Option<AnimSync>>,
    set: Vec<(String, Value)>,
    removed: Vec<String>,
}

impl StateDelta {
    /// What turns `base` (nothing: a full state) into `now`, or `None`
    /// when they're the same.
    #[must_use]
    #[allow(clippy::float_cmp)] // any change at all is sent
    pub fn between(base: Option<&ObjectState>, now: &ObjectState) -> Option<Self> {
        let mut d = Self::default();
        let old_pose = base.and_then(|b| b.pose);
        match (old_pose, now.pose) {
            (_, None) => d.no_pose = base.is_none() || old_pose.is_some(),
            (None, Some(p)) => {
                d.position = Some(p.position);
                d.rotation = Some(p.rotation);
                d.scale = Some(p.scale);
            }
            (Some(o), Some(p)) => {
                d.position = (o.position != p.position).then_some(p.position);
                d.rotation = (o.rotation != p.rotation).then_some(p.rotation);
                d.scale = (o.scale != p.scale).then_some(p.scale);
            }
        }
        if base.is_none_or(|b| b.velocity != now.velocity) {
            d.velocity = Some(now.velocity);
        }
        if base.is_none_or(|b| b.anim != now.anim) {
            d.anim = Some(now.anim.clone());
        }
        let old: BTreeMap<&str, &Value> = base
            .map(|b| b.attrs.iter().map(|(k, v)| (k.as_str(), v)).collect())
            .unwrap_or_default();
        for (k, v) in &now.attrs {
            if old.get(k.as_str()) != Some(&v) {
                d.set.push((k.clone(), v.clone()));
            }
        }
        for k in old.keys() {
            if !now.attrs.iter().any(|(n, _)| n == k) {
                d.removed.push((*k).to_string());
            }
        }
        // A full state always says something, so the receiver learns the
        // object exists.
        (base.is_none() || d != Self::default()).then_some(d)
    }

    /// `base` with this delta applied.
    #[must_use]
    pub fn apply(&self, base: Option<&ObjectState>) -> ObjectState {
        let mut s = base.cloned().unwrap_or_default();
        if self.no_pose {
            s.pose = None;
        } else if self.position.is_some() || self.rotation.is_some() || self.scale.is_some() {
            let mut p = s.pose.unwrap_or_default();
            if let Some(v) = self.position {
                p.position = v;
            }
            if let Some(v) = self.rotation {
                p.rotation = v;
            }
            if let Some(v) = self.scale {
                p.scale = v;
            }
            s.pose = Some(p);
        }
        if let Some(v) = self.velocity {
            s.velocity = v;
        }
        if let Some(a) = &self.anim {
            s.anim.clone_from(a);
        }
        for (k, v) in &self.set {
            match s.attrs.binary_search_by(|(n, _)| n.as_str().cmp(k)) {
                Ok(i) => s.attrs[i].1 = v.clone(),
                Err(i) => s.attrs.insert(i, (k.clone(), v.clone())),
            }
        }
        s.attrs.retain(|(k, _)| !self.removed.contains(k));
        s
    }

    fn write(&self, b: &mut Buf) {
        let mut mask = 0;
        if let Some(p) = &self.position {
            mask |= POSITION;
            if !quantizable(p) {
                mask |= POSITION_RAW;
            }
        }
        if self.rotation.is_some() {
            mask |= ROTATION;
        }
        if self.scale.is_some() {
            mask |= SCALE;
        }
        if self.no_pose {
            mask |= NO_POSE;
        }
        if self.anim.is_some() {
            mask |= ANIM;
        }
        if self.velocity.is_some() {
            mask |= VELOCITY;
        }
        if !self.set.is_empty() || !self.removed.is_empty() {
            mask |= ATTRS;
        }
        b.u8(mask);
        if let Some(v) = &self.position {
            if mask & POSITION_RAW == 0 {
                for x in v {
                    b.zig(to_steps(*x, MILLIMETRES));
                }
            } else {
                b.f32s(v);
            }
        }
        if let Some(v) = &self.rotation {
            b.u32(pack_rotation(*v));
        }
        if let Some(v) = &self.scale {
            b.f32s(v);
        }
        if let Some(v) = self.velocity {
            match v {
                Some(v) => {
                    b.u8(1);
                    write_velocity(b, &v);
                }
                None => b.u8(0),
            }
        }
        if let Some(a) = &self.anim {
            write_anim(b, a.as_ref());
        }
        if mask & ATTRS != 0 {
            let set = &self.set[..self.set.len().min(255)];
            b.u8(u8::try_from(set.len()).unwrap_or(u8::MAX));
            for (k, v) in set {
                b.str8(k);
                write_value(b, v);
            }
            let removed = &self.removed[..self.removed.len().min(255)];
            b.u8(u8::try_from(removed.len()).unwrap_or(u8::MAX));
            for k in removed {
                b.str8(k);
            }
        }
    }

    fn read(r: &mut Reader<'_>) -> Option<Self> {
        let mask = r.u8()?;
        let mut d = Self {
            no_pose: mask & NO_POSE != 0,
            ..Self::default()
        };
        if mask & POSITION != 0 {
            d.position = Some(if mask & POSITION_RAW == 0 {
                let mut p = [0.0; 3];
                for x in &mut p {
                    *x = from_steps(read_zig(r)?, MILLIMETRES);
                }
                p
            } else {
                read_f32s(r)?
            });
        }
        if mask & ROTATION != 0 {
            d.rotation = Some(unpack_rotation(r.u32()?));
        }
        if mask & SCALE != 0 {
            d.scale = Some(read_f32s(r)?);
        }
        if mask & VELOCITY != 0 {
            d.velocity = Some(match r.u8()? {
                0 => None,
                1 => Some(read_velocity(r)?),
                _ => return None,
            });
        }
        if mask & ANIM != 0 {
            d.anim = Some(read_anim(r)?);
        }
        if mask & ATTRS != 0 {
            for _ in 0..r.u8()? {
                d.set.push((r.str8()?, read_value(r)?));
            }
            for _ in 0..r.u8()? {
                d.removed.push(r.str8()?);
            }
        }
        Some(d)
    }
}

/// One snapshot: the server's objects as they were at `time`, as changes
/// from the snapshot `base` (0: from nothing).
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    /// The snapshot's number (from 1, rising).
    pub tick: u32,
    /// The snapshot it's a delta from, or 0.
    pub base: u32,
    /// The server's clock when it was taken, in seconds.
    pub time: f64,
    /// Objects new or changed since `base`.
    pub changes: Vec<(NetId, StateDelta)>,
    /// Objects in `base` that aren't in this one (gone, or too far from
    /// the receiver to matter).
    pub removed: Vec<NetId>,
    /// For the receiver's predicted objects: the newest of its inputs the
    /// server has done, `(object, input number)`, so it can redo the rest.
    pub acks: Vec<(NetId, u32)>,
}

/// A replication message (inside [`crate::Session::send_system`]).
#[derive(Clone, Debug, PartialEq)]
pub enum RepMsg {
    /// Server to client, unreliable: the objects' states.
    Snapshot(Snapshot),
    /// Client to server, unreliable: the objects it owns (full states),
    /// and the newest snapshot it has (`ack`, 0 for none).
    Update {
        /// The newest snapshot the client rebuilt.
        ack: u32,
        /// The client's clock, in seconds.
        time: f64,
        /// The moment of the server's game the client is showing, on the
        /// server's clock (negative before it's seen any): what the
        /// server rewinds to when it checks this player's shots.
        view: f64,
        /// `(id, state)` of each object it owns.
        objects: Vec<(NetId, ObjectState)>,
    },
    /// Client to server, unreliable, about every frame: its controls for
    /// the predicted objects it owns.
    Input {
        /// The newest snapshot the client rebuilt.
        ack: u32,
        /// The client's clock, in seconds.
        time: f64,
        /// As in [`RepMsg::Update`].
        view: f64,
        /// One batch per object.
        objects: Vec<InputBatch>,
    },
    /// Server to a joining client, reliable: the objects placed in the
    /// scene that are still there, by key (`"Crate#0"`), with their owners,
    /// and the hash of the scene's network objects (to check both run the
    /// same scene).
    SceneObjects {
        /// The server's scene hash.
        hash: u64,
        /// `(id, key, owner)` of each.
        objects: Vec<(NetId, String, u64)>,
    },
    /// Server to clients, reliable: a spawned object.
    Spawn {
        /// Its id.
        id: NetId,
        /// The prefab file to make it from (relative to the scene).
        prefab: String,
        /// Its name (empty: the prefab's).
        name: String,
        /// Its owner.
        owner: u64,
        /// Its state now.
        state: ObjectState,
    },
    /// Server to clients, reliable: an object is gone.
    Despawn(NetId),
    /// Server to clients, reliable: an object has a new owner.
    Owner(NetId, u64),
    /// Server to clients, reliable: the scene's weather, when its fade
    /// changes and to each player who joins (the server's weather is
    /// everyone's).
    Weather(WeatherSync),
    /// Server to clients, reliable: lightning struck. Each machine places
    /// it at the same bearing and distance from its own camera, so the
    /// flash and the thunder's delay agree.
    Strike {
        /// Its bearing (radians around Y).
        angle: f32,
        /// How far from the camera it came down (m).
        distance: f32,
        /// Its bolt's shape.
        seed: f32,
    },
}

/// The weather fading on the server: the weather the fade started from and
/// the one it's heading to (each field's numbers in the engine's field
/// order, so this crate needs no renderer), how long the fade takes and
/// how far into it the server is, and the weather's clock (for gusts).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WeatherSync {
    /// The weather the fade started from.
    pub from: Vec<f32>,
    /// The weather it's heading to.
    pub to: Vec<f32>,
    /// How long the fade takes (s).
    pub fade: f32,
    /// How far into it (s).
    pub elapsed: f32,
    /// Seconds the weather has run.
    pub time: f32,
}

/// The most numbers a weather is sent with (more is a broken message).
const MAX_WEATHER_NUMBERS: usize = 64;

const SNAPSHOT: u8 = 1;
const UPDATE: u8 = 2;
const SCENE_OBJECTS: u8 = 3;
const SPAWN: u8 = 4;
const DESPAWN: u8 = 5;
const OWNER: u8 = 6;
const INPUT: u8 = 7;
const WEATHER: u8 = 8;
const STRIKE: u8 = 9;

fn write_full(b: &mut Buf, s: &ObjectState) {
    // A delta from nothing always exists.
    StateDelta::between(None, s).unwrap_or_default().write(b);
}

fn read_full(r: &mut Reader<'_>) -> Option<ObjectState> {
    StateDelta::read(r).map(|d| d.apply(None))
}

fn write_weather(b: &mut Buf, w: &WeatherSync) {
    b.u8(WEATHER);
    for list in [&w.from, &w.to] {
        let list = &list[..list.len().min(MAX_WEATHER_NUMBERS)];
        b.u8(u8::try_from(list.len()).unwrap_or(u8::MAX));
        b.f32s(list);
    }
    b.f32s(&[w.fade, w.elapsed, w.time]);
}

/// A batch: the object, the first input's number and how many, each
/// input's frame length, velocity and rotation, then the animation.
fn write_batch(b: &mut Buf, batch: &InputBatch) {
    b.var(u64::from(batch.id));
    let inputs = &batch.inputs[batch.inputs.len().saturating_sub(MAX_INPUTS)..];
    b.var(u64::from(inputs.first().map_or(0, |i| i.seq)));
    b.u8(u8::try_from(inputs.len()).unwrap_or(u8::MAX));
    for input in inputs {
        #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)] // clamped
        b.u16(to_steps(input.dt, DT_STEPS).clamp(0, 0xffff) as u16);
        write_velocity(b, &input.velocity);
        b.u32(pack_rotation(input.rotation));
    }
    write_anim(b, batch.anim.as_ref());
}

fn read_batch(r: &mut Reader<'_>) -> Option<InputBatch> {
    let id = read_id(r)?;
    let first = u32::try_from(read_var(r)?).ok()?;
    let n = r.u8()?;
    if usize::from(n) > MAX_INPUTS {
        return None;
    }
    let mut inputs = Vec::with_capacity(usize::from(n));
    for i in 0..u32::from(n) {
        inputs.push(Input {
            seq: first.checked_add(i)?,
            dt: from_steps(i64::from(r.u16()?), DT_STEPS),
            velocity: read_velocity(r)?,
            rotation: unpack_rotation(r.u32()?),
        });
    }
    Some(InputBatch {
        id,
        inputs,
        anim: read_anim(r)?,
    })
}

impl RepMsg {
    /// The message as bytes.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut b = Buf::default();
        match self {
            Self::Snapshot(s) => {
                b.u8(SNAPSHOT);
                b.u32(s.tick);
                b.u32(s.base);
                b.f64(s.time);
                let changes = &s.changes[..s.changes.len().min(usize::from(u16::MAX))];
                b.count(changes.len());
                for (id, d) in changes {
                    b.var(u64::from(*id));
                    d.write(&mut b);
                }
                let removed = &s.removed[..s.removed.len().min(usize::from(u16::MAX))];
                b.count(removed.len());
                for id in removed {
                    b.var(u64::from(*id));
                }
                let acks = &s.acks[..s.acks.len().min(255)];
                b.u8(u8::try_from(acks.len()).unwrap_or(u8::MAX));
                for (id, seq) in acks {
                    b.var(u64::from(*id));
                    b.var(u64::from(*seq));
                }
            }
            Self::Update {
                ack,
                time,
                view,
                objects,
            } => {
                b.u8(UPDATE);
                b.u32(*ack);
                b.f64(*time);
                b.f64(*view);
                let objects = &objects[..objects.len().min(usize::from(u16::MAX))];
                b.count(objects.len());
                for (id, s) in objects {
                    b.var(u64::from(*id));
                    write_full(&mut b, s);
                }
            }
            Self::Input {
                ack,
                time,
                view,
                objects,
            } => {
                b.u8(INPUT);
                b.u32(*ack);
                b.f64(*time);
                b.f64(*view);
                let objects = &objects[..objects.len().min(255)];
                b.u8(u8::try_from(objects.len()).unwrap_or(u8::MAX));
                for batch in objects {
                    write_batch(&mut b, batch);
                }
            }
            Self::SceneObjects { hash, objects } => {
                b.u8(SCENE_OBJECTS);
                b.u64(*hash);
                let list = &objects[..objects.len().min(usize::from(u16::MAX))];
                b.count(list.len());
                for (id, key, owner) in list {
                    b.u32(*id);
                    b.str16(key);
                    b.u64(*owner);
                }
            }
            Self::Spawn {
                id,
                prefab,
                name,
                owner,
                state,
            } => {
                b.u8(SPAWN);
                b.u32(*id);
                b.str16(prefab);
                b.str16(name);
                b.u64(*owner);
                write_full(&mut b, state);
            }
            Self::Despawn(id) => {
                b.u8(DESPAWN);
                b.u32(*id);
            }
            Self::Owner(id, owner) => {
                b.u8(OWNER);
                b.u32(*id);
                b.u64(*owner);
            }
            Self::Weather(w) => write_weather(&mut b, w),
            Self::Strike {
                angle,
                distance,
                seed,
            } => b.strike(*angle, *distance, *seed),
        }
        b.0
    }

    /// Reads a message, or `None` when it's cut short or unknown.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let mut r = Reader::new(bytes);
        let msg = match r.u8()? {
            SNAPSHOT => {
                let (tick, base, time) = (r.u32()?, r.u32()?, r.f64()?);
                let n = r.u16()?;
                let mut changes = Vec::with_capacity(usize::from(n).min(4096));
                for _ in 0..n {
                    changes.push((read_id(&mut r)?, StateDelta::read(&mut r)?));
                }
                let n = r.u16()?;
                let mut removed = Vec::with_capacity(usize::from(n).min(4096));
                for _ in 0..n {
                    removed.push(read_id(&mut r)?);
                }
                let n = r.u8()?;
                let mut acks = Vec::with_capacity(usize::from(n));
                for _ in 0..n {
                    acks.push((read_id(&mut r)?, u32::try_from(read_var(&mut r)?).ok()?));
                }
                Self::Snapshot(Snapshot {
                    tick,
                    base,
                    time,
                    changes,
                    removed,
                    acks,
                })
            }
            UPDATE => {
                let (ack, time, view) = (r.u32()?, r.f64()?, r.f64()?);
                let n = r.u16()?;
                let mut objects = Vec::with_capacity(usize::from(n).min(4096));
                for _ in 0..n {
                    objects.push((read_id(&mut r)?, read_full(&mut r)?));
                }
                Self::Update {
                    ack,
                    time,
                    view,
                    objects,
                }
            }
            INPUT => {
                let (ack, time, view) = (r.u32()?, r.f64()?, r.f64()?);
                let n = r.u8()?;
                let mut objects = Vec::with_capacity(usize::from(n));
                for _ in 0..n {
                    objects.push(read_batch(&mut r)?);
                }
                Self::Input {
                    ack,
                    time,
                    view,
                    objects,
                }
            }
            SCENE_OBJECTS => {
                let hash = r.u64()?;
                let n = r.u16()?;
                let mut objects = Vec::with_capacity(usize::from(n).min(4096));
                for _ in 0..n {
                    objects.push((r.u32()?, r.str16()?, r.u64()?));
                }
                Self::SceneObjects { hash, objects }
            }
            SPAWN => Self::Spawn {
                id: r.u32()?,
                prefab: r.str16()?,
                name: r.str16()?,
                owner: r.u64()?,
                state: read_full(&mut r)?,
            },
            DESPAWN => Self::Despawn(r.u32()?),
            OWNER => Self::Owner(r.u32()?, r.u64()?),
            WEATHER => {
                let mut list = || -> Option<Vec<f32>> {
                    let n = usize::from(r.u8()?);
                    if n > MAX_WEATHER_NUMBERS {
                        return None;
                    }
                    (0..n).map(|_| r.f32()).collect()
                };
                let (from, to) = (list()?, list()?);
                Self::Weather(WeatherSync {
                    from,
                    to,
                    fade: r.f32()?,
                    elapsed: r.f32()?,
                    time: r.f32()?,
                })
            }
            STRIKE => Self::Strike {
                angle: r.f32()?,
                distance: r.f32()?,
                seed: r.f32()?,
            },
            _ => return None,
        };
        r.done().then_some(msg)
    }
}

// --- baselines -------------------------------------------------------------

/// The objects in one snapshot, by id.
pub type Objects = BTreeMap<NetId, ObjectState>;

/// The server's record of the snapshots it sent one client, so each new
/// one is a delta from the newest the client acknowledged.
#[derive(Debug, Default)]
pub struct Baselines {
    sent: VecDeque<(u32, Objects)>,
    acked: u32,
}

impl Baselines {
    /// An empty record (the next snapshot is sent whole).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The client says it has snapshot `tick`.
    pub fn ack(&mut self, tick: u32) {
        if tick > self.acked {
            self.acked = tick;
        }
    }

    /// The newest snapshot the client acknowledged (0: none).
    #[must_use]
    pub fn acked(&self) -> u32 {
        self.acked
    }

    /// Makes snapshot `tick` of `objects` for this client, as a delta from
    /// the newest acknowledged one still remembered, and remembers it.
    /// States are [quantized](ObjectState::quantized) first, as the client
    /// will rebuild them. Add the client's input acknowledgements to the
    /// returned [`Snapshot::acks`].
    pub fn snapshot(&mut self, tick: u32, time: f64, objects: Objects) -> Snapshot {
        let objects: Objects = objects
            .into_iter()
            .map(|(id, s)| (id, s.quantized()))
            .collect();
        let base = self
            .sent
            .iter()
            .find(|(t, _)| *t == self.acked)
            .map(|(t, o)| (*t, o));
        let empty = Objects::new();
        let (base_tick, base_objects) = base.unwrap_or((0, &empty));
        let mut changes = Vec::new();
        for (id, state) in &objects {
            if let Some(d) = StateDelta::between(base_objects.get(id), state) {
                changes.push((*id, d));
            }
        }
        let removed = base_objects
            .keys()
            .filter(|id| !objects.contains_key(id))
            .copied()
            .collect();
        let snap = Snapshot {
            tick,
            base: base_tick,
            time,
            changes,
            removed,
            acks: Vec::new(),
        };
        self.sent.push_back((tick, objects));
        // Forget the oldest, but never the acknowledged baseline.
        while self.sent.len() > HISTORY {
            let acked = self.acked;
            let Some(i) = self.sent.iter().position(|(t, _)| *t != acked) else {
                break;
            };
            self.sent.remove(i);
        }
        // Baselines older than the acknowledged one are never used again.
        let acked = self.acked;
        while self.sent.len() > 1 && self.sent.front().is_some_and(|(t, _)| *t < acked) {
            self.sent.pop_front();
        }
        snap
    }
}

/// A client's record of the snapshots it rebuilt, to rebuild the next
/// ones from.
#[derive(Debug, Default)]
pub struct Received {
    kept: VecDeque<(u32, Objects)>,
    newest: u32,
}

impl Received {
    /// Nothing received yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The newest snapshot rebuilt (0: none), to acknowledge.
    #[must_use]
    pub fn newest(&self) -> u32 {
        self.newest
    }

    /// Rebuilds a snapshot from its base, or `None` when it's older than
    /// the newest one or its base is unknown (the server sends the next
    /// one from a base the client has).
    pub fn rebuild(&mut self, snap: &Snapshot) -> Option<&Objects> {
        if snap.tick <= self.newest {
            return None;
        }
        let mut objects = if snap.base == 0 {
            Objects::new()
        } else {
            self.kept.iter().find(|(t, _)| *t == snap.base)?.1.clone()
        };
        for id in &snap.removed {
            objects.remove(id);
        }
        for (id, d) in &snap.changes {
            let state = d.apply(objects.get(id));
            objects.insert(*id, state);
        }
        self.newest = snap.tick;
        self.kept.push_back((snap.tick, objects));
        while self.kept.len() > HISTORY {
            self.kept.pop_front();
        }
        self.kept.back().map(|(_, o)| o)
    }
}

// --- interpolation ---------------------------------------------------------

/// How far past its newest state an object keeps moving (seconds) when
/// states stop arriving, before it waits where it is.
pub const MAX_EXTRAPOLATION: f64 = 0.25;

/// The states received for one object, by the (local) time they stand for.
#[derive(Debug, Default, Clone)]
pub struct Track {
    samples: VecDeque<(f64, ObjectState)>,
}

impl Track {
    /// An empty track.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the state the object had at `time`. Older states than the
    /// newest are dropped (they arrived out of order), and states more
    /// than a second older than the newest are forgotten.
    pub fn push(&mut self, time: f64, state: ObjectState) {
        if self.samples.back().is_some_and(|(t, _)| *t >= time) {
            return;
        }
        self.samples.push_back((time, state));
        while self.samples.len() > 2 && self.samples.front().is_some_and(|(t, _)| time - t > 1.0) {
            self.samples.pop_front();
        }
    }

    /// The newest state received.
    #[must_use]
    pub fn latest(&self) -> Option<&ObjectState> {
        self.samples.back().map(|(_, s)| s)
    }

    /// Forgets everything (after a teleport-like change of owner).
    pub fn clear(&mut self) {
        self.samples.clear();
    }

    /// The object as it was at `time`: blended between the states either
    /// side of it, the newest one moved on a little along its last motion
    /// when `time` is past it (at most [`MAX_EXTRAPOLATION`]), or the
    /// oldest before the first.
    #[must_use]
    pub fn sample(&self, time: f64) -> Option<ObjectState> {
        let (first_t, first) = self.samples.front()?;
        if time <= *first_t {
            return Some(first.clone());
        }
        let n = self.samples.len();
        for i in 1..n {
            let (t0, a) = &self.samples[i - 1];
            let (t1, b) = &self.samples[i];
            if time <= *t1 {
                #[allow(clippy::cast_possible_truncation)]
                let k = ((time - t0) / (t1 - t0)) as f32;
                return Some(blend(a, b, k, time - t0));
            }
        }
        let (t1, last) = &self.samples[n - 1];
        let ahead = (time - t1).min(MAX_EXTRAPOLATION);
        let mut out = last.clone();
        advance_anim(&mut out, ahead);
        if let (Some(v), Some(p)) = (last.velocity, out.pose.as_mut()) {
            #[allow(clippy::cast_possible_truncation)]
            let ahead = ahead as f32;
            for axis in 0..3 {
                p.position[axis] += v[axis] * ahead;
            }
        } else if n >= 2 {
            let (t0, prev) = &self.samples[n - 2];
            if let (Some(p0), Some(p1), Some(p)) = (prev.pose, last.pose, out.pose.as_mut()) {
                #[allow(clippy::cast_possible_truncation)]
                let k = (ahead / (t1 - t0)) as f32;
                for axis in 0..3 {
                    p.position[axis] =
                        p1.position[axis] + (p1.position[axis] - p0.position[axis]) * k;
                }
            }
        }
        Some(out)
    }
}

/// `a` moved toward `b` by `k` (0..1); discrete things (the clip,
/// attributes) are `a`'s until `b` is reached. `since` is how long after
/// `a` this is, to move the animation's clock on.
fn blend(a: &ObjectState, b: &ObjectState, k: f32, since: f64) -> ObjectState {
    if k >= 1.0 {
        return b.clone();
    }
    let mut out = a.clone();
    if let (Some(va), Some(vb), Some(v)) = (a.velocity, b.velocity, out.velocity.as_mut()) {
        for axis in 0..3 {
            v[axis] = lerp(va[axis], vb[axis], k);
        }
    }
    if let (Some(pa), Some(pb), Some(p)) = (a.pose, b.pose, out.pose.as_mut()) {
        for axis in 0..3 {
            p.position[axis] = lerp(pa.position[axis], pb.position[axis], k);
            p.scale[axis] = lerp(pa.scale[axis], pb.scale[axis], k);
        }
        p.rotation = nlerp(pa.rotation, pb.rotation, k);
    }
    if let (Some(AnimSync::Graph { params: pa }), Some(AnimSync::Graph { params: pb })) =
        (&a.anim, &b.anim)
    {
        let params = pa
            .iter()
            .map(|(name, v)| {
                let to = pb.iter().find(|(n, _)| n == name).map_or(*v, |(_, w)| *w);
                (name.clone(), lerp(*v, to, k))
            })
            .collect();
        out.anim = Some(AnimSync::Graph { params });
    } else {
        advance_anim(&mut out, since);
    }
    out
}

fn advance_anim(state: &mut ObjectState, seconds: f64) {
    if let Some(AnimSync::Clip {
        time,
        speed,
        playing: true,
        ..
    }) = state.anim.as_mut()
    {
        #[allow(clippy::cast_possible_truncation)]
        let seconds = seconds as f32;
        *time += seconds * *speed;
    }
}

fn lerp(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

/// Normalized linear blend of two rotations, the short way round (close
/// enough to a slerp between snapshots a thirtieth of a second apart).
fn nlerp(a: [f32; 4], b: [f32; 4], k: f32) -> [f32; 4] {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let sign = if dot < 0.0 { -1.0 } else { 1.0 };
    let mut q = [0.0; 4];
    for i in 0..4 {
        q[i] = lerp(a[i], b[i] * sign, k);
    }
    let len = q.iter().map(|x| x * x).sum::<f32>().sqrt();
    if len > 1e-6 {
        for v in &mut q {
            *v /= len;
        }
        q
    } else {
        b
    }
}

/// Maps a remote machine's clock onto ours from the messages it stamps:
/// the offset is the smallest `ours - theirs` seen (the quickest trip),
/// drifting up slowly so it follows clocks that run apart.
#[derive(Debug, Default, Clone, Copy)]
pub struct Clock {
    offset: Option<f64>,
}

impl Clock {
    /// Not synced yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A message stamped `theirs` arrived at `ours`; returns when it was
    /// sent, on our clock.
    pub fn observe(&mut self, theirs: f64, ours: f64) -> f64 {
        let sample = ours - theirs;
        let offset = match self.offset {
            Some(o) if sample >= o => o + (sample - o) * 0.01,
            _ => sample,
        };
        self.offset = Some(offset);
        theirs + offset
    }

    /// `theirs` on our clock (`None` before the first message).
    #[must_use]
    pub fn local(&self, theirs: f64) -> Option<f64> {
        self.offset.map(|o| theirs + o)
    }

    /// `ours` on their clock (`None` before the first message): the
    /// moment of theirs that we see at `ours`.
    #[must_use]
    pub fn remote(&self, ours: f64) -> Option<f64> {
        self.offset.map(|o| ours - o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(x: f32) -> Pose {
        Pose {
            position: [x, 0.0, 0.0],
            ..Pose::default()
        }
    }

    fn state(x: f32, hp: i64) -> ObjectState {
        ObjectState {
            pose: Some(pose(x)),
            velocity: None,
            anim: Some(AnimSync::Clip {
                clip: Some("Walk".into()),
                time: 0.5,
                speed: 1.0,
                looping: true,
                playing: true,
            }),
            attrs: vec![
                ("hp".into(), Value::Int(hp)),
                ("team".into(), Value::Text("red".into())),
            ],
        }
    }

    #[test]
    fn deltas_carry_only_changes_and_rebuild_the_state() {
        let a = state(1.0, 10);
        assert_eq!(StateDelta::between(Some(&a), &a), None);
        let mut b = a.clone();
        b.pose.as_mut().unwrap().position[0] = 2.0;
        b.attrs[0].1 = Value::Int(9);
        b.attrs.remove(1);
        let d = StateDelta::between(Some(&a), &b).unwrap();
        assert!(d.rotation.is_none() && d.scale.is_none() && d.anim.is_none());
        assert_eq!(d.set, vec![("hp".to_string(), Value::Int(9))]);
        assert_eq!(d.removed, vec!["team".to_string()]);
        assert_eq!(d.apply(Some(&a)), b);
        // From nothing: the whole state, even an empty one.
        let full = StateDelta::between(None, &b).unwrap();
        assert_eq!(full.apply(None), b);
        let empty = ObjectState::default();
        assert_eq!(
            StateDelta::between(None, &empty).unwrap().apply(None),
            empty
        );
        // Dropping the pose is a change too.
        let mut c = b.clone();
        c.pose = None;
        assert_eq!(
            StateDelta::between(Some(&b), &c).unwrap().apply(Some(&b)),
            c
        );
    }

    #[test]
    fn messages_round_trip_and_reject_garbage() {
        let graph = ObjectState {
            pose: None,
            velocity: Some([0.0, -9.5, 1.0]),
            anim: Some(AnimSync::Graph {
                params: vec![("speed".into(), 2.5)],
            }),
            attrs: vec![
                ("c".into(), Value::Color([0.1, 0.2, 0.3, 1.0])),
                ("f".into(), Value::Float(0.25)),
                ("on".into(), Value::Bool(true)),
                ("v".into(), Value::Vec3([1.0, 2.0, 3.0])),
            ],
        };
        let mut baselines = Baselines::new();
        let mut objects = Objects::new();
        objects.insert(1, state(1.0, 3));
        objects.insert(FIRST_SPAWNED, graph.clone());
        let mut snap = baselines.snapshot(1, 12.5, objects);
        snap.acks = vec![(FIRST_SPAWNED, 70_000), (3, 1)];
        let all = [
            RepMsg::Snapshot(snap),
            RepMsg::Update {
                ack: 7,
                time: 3.25,
                view: 2.5,
                objects: vec![(9, state(-4.0, 1)), (10, ObjectState::default())],
            },
            RepMsg::Input {
                ack: 3,
                time: 1.5,
                view: -1.0,
                objects: vec![
                    InputBatch {
                        id: FIRST_SPAWNED,
                        inputs: (40..43)
                            .map(|seq| {
                                Input {
                                    seq,
                                    dt: 1.0 / 60.0,
                                    velocity: [1.25, -9.81, 3.0],
                                    rotation: [0.0, 0.38, 0.0, 0.92],
                                }
                                .quantized()
                            })
                            .collect(),
                        anim: Some(AnimSync::Graph {
                            params: vec![("speed".into(), 2.5)],
                        }),
                    },
                    InputBatch {
                        id: 2,
                        inputs: Vec::new(),
                        anim: None,
                    },
                ],
            },
            RepMsg::SceneObjects {
                hash: 0xDEAD_BEEF,
                objects: vec![(1, "Crate#0".into(), 1), (2, "Door#0".into(), 3)],
            },
            RepMsg::Spawn {
                id: FIRST_SPAWNED + 1,
                prefab: "prefabs/player.prefab".into(),
                name: "Player 2".into(),
                owner: 2,
                state: graph,
            },
            RepMsg::Despawn(4),
            RepMsg::Owner(4, 2),
            RepMsg::Weather(WeatherSync {
                from: vec![0.0; 15],
                to: (0..15u8).map(|i| f32::from(i) / 15.0).collect(),
                fade: 8.0,
                elapsed: 2.5,
                time: 61.25,
            }),
            RepMsg::Weather(WeatherSync::default()),
            RepMsg::Strike {
                angle: 1.5,
                distance: 210.0,
                seed: 417.0,
            },
        ];
        for m in all {
            let bytes = m.encode();
            assert_eq!(RepMsg::decode(&bytes).as_ref(), Some(&m));
            for n in 0..bytes.len() {
                assert_eq!(RepMsg::decode(&bytes[..n]), None, "{m:?} cut at {n}");
            }
            let mut longer = bytes.clone();
            longer.push(0);
            assert_eq!(RepMsg::decode(&longer), None, "trailing bytes");
        }
        assert_eq!(RepMsg::decode(&[99]), None);
    }

    /// The server sends deltas from what the client acknowledged; the
    /// client rebuilds every snapshot it can, whatever got lost.
    #[test]
    fn snapshots_rebuild_through_loss_and_reordering() {
        let mut server = Baselines::new();
        let mut client = Received::new();
        let world = |t: u32| {
            let mut o = Objects::new();
            #[allow(clippy::cast_precision_loss)]
            o.insert(1, state(t as f32, 10));
            o.insert(2, state(0.0, 5)); // never changes
            if t < 4 {
                o.insert(3, state(-1.0, 1)); // despawned at 4
            }
            o
        };
        // 1 arrives: a full snapshot.
        let s1 = server.snapshot(1, 0.0, world(1));
        assert_eq!(s1.base, 0);
        assert_eq!(client.rebuild(&s1), Some(&world(1)));
        server.ack(client.newest());
        // 2 is lost; 3 is a delta from 1 and still works.
        let _lost = server.snapshot(2, 0.1, world(2));
        let s3 = server.snapshot(3, 0.2, world(3));
        assert_eq!(s3.base, 1);
        assert_eq!(s3.changes.len(), 1, "only the moving object: {s3:?}");
        assert_eq!(client.rebuild(&s3), Some(&world(3)));
        server.ack(3);
        let s4 = server.snapshot(4, 0.3, world(4));
        assert_eq!(s4.removed, vec![3]);
        let s5 = server.snapshot(5, 0.4, world(5));
        // 5 arrives before 4: 4 is then too old and ignored.
        assert_eq!(client.rebuild(&s5), Some(&world(5)));
        assert_eq!(client.rebuild(&s4), None);
        // A base the client never had: the snapshot can't be rebuilt.
        let mut other = Received::new();
        assert_eq!(other.rebuild(&s5), None);
        assert_eq!(other.newest(), 0);
    }

    #[test]
    fn baselines_fall_back_to_full_when_the_ack_is_forgotten() {
        let mut server = Baselines::new();
        let mut o = Objects::new();
        o.insert(1, state(0.0, 1));
        server.snapshot(1, 0.0, o.clone());
        server.ack(1);
        for t in 2..=(u32::try_from(HISTORY).unwrap() + 3) {
            server.snapshot(t, 0.0, o.clone());
        }
        // 1 is still kept: it's the acknowledged baseline.
        let s = server.snapshot(100, 0.0, o.clone());
        assert_eq!(s.base, 1);
        assert_eq!(s.changes, Vec::new());
        // Acknowledging something never sent (or long gone) means full.
        server.ack(5000);
        let s = server.snapshot(101, 0.0, o);
        assert_eq!(s.base, 0);
        assert_eq!(s.changes.len(), 1);
    }

    #[test]
    fn tracks_interpolate_extrapolate_and_hold() {
        let mut track = Track::new();
        assert!(track.sample(0.0).is_none());
        track.push(1.0, state(0.0, 1));
        track.push(1.1, state(1.0, 2));
        track.push(1.05, state(9.0, 9)); // late: ignored
        let x = |s: ObjectState| s.pose.unwrap().position[0];
        assert!((x(track.sample(1.05).unwrap()) - 0.5).abs() < 1e-5);
        assert_eq!(x(track.sample(0.5).unwrap()), 0.0);
        // Discrete values switch when the newer state is reached.
        assert_eq!(track.sample(1.05).unwrap().attrs[0].1, Value::Int(1));
        assert_eq!(track.sample(1.1).unwrap().attrs[0].1, Value::Int(2));
        // Past the newest: keeps going for a while, then waits.
        assert!((x(track.sample(1.15).unwrap()) - 1.5).abs() < 1e-4);
        let far = x(track.sample(5.0).unwrap());
        assert!((far - 3.5).abs() < 1e-3, "{far}");
        // The clip's clock moves on with time.
        let Some(AnimSync::Clip { time, .. }) = track.sample(1.05).unwrap().anim else {
            panic!()
        };
        assert!((time - 0.55).abs() < 1e-5);
        assert_eq!(track.latest().map(|s| x(s.clone())), Some(1.0));
        // With a synced velocity, that's what it follows.
        let mut moving = Track::new();
        let mut s = state(0.0, 1);
        s.velocity = Some([0.0, 0.0, 2.0]);
        moving.push(0.0, s);
        let z = moving.sample(0.1).unwrap().pose.unwrap().position[2];
        assert!((z - 0.2).abs() < 1e-5, "{z}");
    }

    /// What goes over the wire is quantized: positions to the millimetre,
    /// rotations in 32 bits, velocities to the centimetre per second, and
    /// a moving object's snapshot entry is under half its old 46 bytes.
    #[test]
    fn states_are_quantized_and_small() {
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let rotations = [
            [0.0, 0.0, 0.0, 1.0],
            [0.0, half, 0.0, half],
            [0.1, -0.7, 0.2, -0.68],
            [-0.5, 0.5, -0.5, 0.5],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, -1.0],
            [f32::NAN, 0.0, 0.0, 1.0],
        ];
        for q in rotations {
            let back = unpack_rotation(pack_rotation(q));
            let len = q.iter().map(|v| v * v).sum::<f32>().sqrt();
            let dot: f32 = if len.is_finite() {
                q.iter().zip(back).map(|(a, b)| a / len * b).sum()
            } else {
                back[3]
            };
            // Under a fifth of a degree off (the same rotation, maybe negated).
            assert!(
                dot.abs() > (0.2_f32.to_radians() / 2.0).cos(),
                "{q:?} → {back:?}"
            );
        }
        assert_eq!(
            unpack_rotation(pack_rotation([0.0, 0.0, 0.0, 1.0])),
            [0.0, 0.0, 0.0, 1.0]
        );
        let s = ObjectState {
            pose: Some(Pose {
                position: [12.3456, -0.0004, 1500.0006],
                rotation: [0.1, -0.7, 0.2, -0.68],
                scale: [1.0; 3],
            }),
            velocity: Some([2.34567, -9.81, 0.004]),
            anim: None,
            attrs: Vec::new(),
        };
        let q = s.quantized();
        let p = q.pose.unwrap();
        assert_eq!(p.position, [12.346, -0.0, 1500.001]);
        assert_eq!(q.velocity, Some([2.35, -9.81, 0.0]));
        assert_eq!(q.quantized(), q, "quantizing twice changes nothing");
        // What's sent is what's rebuilt.
        let mut server = Baselines::new();
        let mut client = Received::new();
        let mut objects = Objects::new();
        objects.insert(FIRST_SPAWNED + 5, s.clone());
        let snap = server.snapshot(1, 0.0, objects.clone());
        let bytes = RepMsg::Snapshot(snap).encode();
        let Some(RepMsg::Snapshot(snap)) = RepMsg::decode(&bytes) else {
            panic!()
        };
        assert_eq!(client.rebuild(&snap).unwrap()[&(FIRST_SPAWNED + 5)], q);
        // A step later it moved: position, rotation and velocity change.
        server.ack(1);
        let mut moved = s;
        let pose = moved.pose.as_mut().unwrap();
        pose.position[0] += 0.3;
        pose.rotation = [0.0, 0.38, 0.0, 0.92];
        moved.velocity = Some([3.0, 0.0, 1.0]);
        objects.insert(FIRST_SPAWNED + 5, moved);
        let snap = server.snapshot(2, 0.0, objects);
        let header = 1 + 4 + 4 + 8 + 2 + 2 + 1;
        let entry = RepMsg::Snapshot(snap).encode().len() - header;
        assert!(entry <= 23, "{entry} bytes for a moving object");
        // Far away, positions go whole.
        let far = ObjectState {
            pose: Some(Pose {
                position: [20_000.123, 0.0, 0.0],
                ..Pose::default()
            }),
            ..ObjectState::default()
        };
        assert_eq!(far.quantized().pose.unwrap().position[0], 20_000.123);
        let mut objects = Objects::new();
        objects.insert(1, far.clone());
        let snap = Baselines::new().snapshot(1, 0.0, objects);
        let Some(RepMsg::Snapshot(snap)) = RepMsg::decode(&RepMsg::Snapshot(snap).encode()) else {
            panic!()
        };
        assert_eq!(Received::new().rebuild(&snap).unwrap()[&1], far.quantized());
    }

    #[test]
    fn inputs_quantize_and_batches_send_the_newest() {
        let input = Input {
            seq: 9,
            dt: 0.016_666,
            velocity: [5.004, -1.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
        }
        .quantized();
        assert_eq!(input.dt, 0.0167);
        assert_eq!(input.velocity, [5.0, -1.0, 0.0]);
        assert_eq!(input.quantized(), input);
        let batch = InputBatch {
            id: 4,
            inputs: (1..=100).map(|seq| Input { seq, ..input }).collect(),
            anim: None,
        };
        let msg = RepMsg::Input {
            ack: 0,
            time: 0.0,
            view: -1.0,
            objects: vec![batch],
        };
        let Some(RepMsg::Input { objects, .. }) = RepMsg::decode(&msg.encode()) else {
            panic!()
        };
        let seqs: Vec<u32> = objects[0].inputs.iter().map(|i| i.seq).collect();
        assert_eq!(
            seqs,
            (37..=100).collect::<Vec<_>>(),
            "the newest MAX_INPUTS"
        );
        assert!(objects[0].inputs.iter().all(|i| *i
            == Input {
                seq: i.seq,
                ..input
            }));
    }

    #[test]
    fn rotations_blend_the_short_way() {
        let a = [0.0, 0.0, 0.0, 1.0];
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let b = [0.0, half, 0.0, half]; // 90° about Y
        let m = nlerp(a, b, 0.5);
        let len: f32 = m.iter().map(|v| v * v).sum();
        assert!((len - 1.0).abs() < 1e-5);
        assert!(m[1] > 0.3 && m[1] < 0.4, "{m:?}");
        // The same rotation written negated still blends to itself.
        let neg = [-0.0, -half, -0.0, -half];
        let same = nlerp(b, neg, 0.5);
        assert!((same[1].abs() - half).abs() < 1e-5, "{same:?}");
    }

    #[test]
    fn clocks_follow_the_quickest_trip() {
        let mut clock = Clock::new();
        assert_eq!(clock.local(5.0), None);
        // Their clock is 100 s behind ours; trips take 0.05–0.2 s.
        assert!((clock.observe(0.0, 100.2) - 100.2).abs() < 1e-9);
        let sent = clock.observe(1.0, 101.05);
        assert!((sent - 101.05).abs() < 1e-9, "a quicker trip resets it");
        let sent = clock.observe(2.0, 102.2);
        assert!(
            (sent - 102.0515).abs() < 1e-3,
            "slower trips nudge it: {sent}"
        );
        assert!(clock.local(3.0).is_some());
        let ours = clock.local(3.0).unwrap();
        assert!((clock.remote(ours).unwrap() - 3.0).abs() < 1e-9);
        assert_eq!(Clock::new().remote(1.0), None);
    }
}
