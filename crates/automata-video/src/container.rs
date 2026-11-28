//! Reading video files: `WebM` (Matroska) and IVF, down to the packets of
//! one video and one sound track.
//!
//! The whole file is read into memory and indexed once, so seeking and
//! looping are just a jump in the packet list. Game videos are a few
//! megabytes to a few tens of megabytes, so this costs little.

use std::sync::Arc;

use crate::VideoError;

/// The video codecs the engine knows by name (only AV1 decodes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodec {
    /// AV1: decoded.
    Av1,
    /// VP9: recognised, so the message can say what to do.
    Vp9,
    /// VP8: recognised, not decoded.
    Vp8,
    /// Anything else.
    Other,
}

impl VideoCodec {
    /// Its name, for messages.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Av1 => "AV1",
            Self::Vp9 => "VP9",
            Self::Vp8 => "VP8",
            Self::Other => "an unknown codec",
        }
    }
}

/// Sound codecs the engine knows by name (only Vorbis decodes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioCodec {
    /// Vorbis: decoded.
    Vorbis,
    /// Opus: recognised, not decoded.
    Opus,
    /// Anything else.
    Other,
}

impl AudioCodec {
    /// Its name, for messages.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Vorbis => "Vorbis",
            Self::Opus => "Opus",
            Self::Other => "an unknown codec",
        }
    }
}

/// One compressed frame (video) or block (sound) in the file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Packet {
    /// Presentation time in seconds.
    pub time: f64,
    /// Where its bytes are in the file.
    pub offset: usize,
    /// How many bytes.
    pub len: usize,
    /// Whether decoding can start here.
    pub keyframe: bool,
}

/// The sound track of a video.
#[derive(Debug, Clone)]
pub(crate) struct SoundTrack {
    pub codec: AudioCodec,
    pub sample_rate: u32,
    pub channels: u16,
    /// Codec setup (Vorbis: the three Xiph-laced headers).
    pub private: Vec<u8>,
    pub packets: Vec<Packet>,
}

/// A video file, indexed.
#[derive(Debug, Clone)]
pub(crate) struct Container {
    /// The file's bytes.
    pub data: Arc<[u8]>,
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    /// Seconds, from the file or from its last frame.
    pub duration: f64,
    pub video: Vec<Packet>,
    pub sound: Option<SoundTrack>,
}

impl Container {
    /// Indexes a WebM/Matroska or IVF file from its bytes.
    pub fn parse(data: Arc<[u8]>) -> Result<Self, VideoError> {
        if data.starts_with(b"DKIF") {
            parse_ivf(data)
        } else if data.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
            parse_matroska(&data)
        } else {
            Err(VideoError::Format(
                "not a WebM, MKV or IVF video".to_string(),
            ))
        }
    }

    /// A packet's bytes.
    pub fn bytes(&self, packet: &Packet) -> &[u8] {
        &self.data[packet.offset..packet.offset + packet.len]
    }

    /// Seconds between frames (an estimate from the first two).
    pub fn frame_time(&self) -> f64 {
        let mut times: Vec<f64> = self.video.iter().take(8).map(|p| p.time).collect();
        times.sort_by(f64::total_cmp);
        times
            .windows(2)
            .map(|w| w[1] - w[0])
            .find(|d| *d > 0.0)
            .unwrap_or(1.0 / 30.0)
    }
}

// ---------------------------------------------------------------------------
// IVF: a 32-byte header, then (size, timestamp, bytes) per frame.

fn u16_at(d: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([d[at], d[at + 1]])
}

fn u32_at(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

fn parse_ivf(data: Arc<[u8]>) -> Result<Container, VideoError> {
    let bad = |m: &str| VideoError::Format(format!("broken IVF file: {m}"));
    if data.len() < 32 {
        return Err(bad("too short"));
    }
    let header = usize::from(u16_at(&data, 6)).max(32);
    let codec = match &data[8..12] {
        b"AV01" => VideoCodec::Av1,
        b"VP90" => VideoCodec::Vp9,
        b"VP80" => VideoCodec::Vp8,
        _ => VideoCodec::Other,
    };
    let width = u32::from(u16_at(&data, 12));
    let height = u32::from(u16_at(&data, 14));
    let rate = f64::from(u32_at(&data, 16).max(1));
    let scale = f64::from(u32_at(&data, 20).max(1));
    let mut video = Vec::new();
    let mut at = header;
    while at + 12 <= data.len() {
        let len = u32_at(&data, at) as usize;
        let pts = u64::from_le_bytes(data[at + 4..at + 12].try_into().unwrap_or([0; 8]));
        let offset = at + 12;
        if offset + len > data.len() {
            break;
        }
        video.push(Packet {
            time: pts as f64 * scale / rate,
            offset,
            len,
            // IVF doesn't say; AV1 decoders find their own way in.
            keyframe: video.is_empty(),
        });
        at = offset + len;
    }
    if video.is_empty() {
        return Err(bad("no frames"));
    }
    let mut c = Container {
        data,
        codec,
        width,
        height,
        duration: 0.0,
        video,
        sound: None,
    };
    let last = c.video.iter().map(|p| p.time).fold(0.0, f64::max);
    c.duration = last + c.frame_time();
    Ok(c)
}

// ---------------------------------------------------------------------------
// Matroska / WebM: EBML elements (id, size, payload), nested.

/// Element ids used here.
mod id {
    pub const SEGMENT: u32 = 0x1853_8067;
    pub const INFO: u32 = 0x1549_A966;
    pub const TIMESTAMP_SCALE: u32 = 0x2A_D7B1;
    pub const DURATION: u32 = 0x4489;
    pub const TRACKS: u32 = 0x1654_AE6B;
    pub const TRACK_ENTRY: u32 = 0xAE;
    pub const TRACK_NUMBER: u32 = 0xD7;
    pub const TRACK_TYPE: u32 = 0x83;
    pub const CODEC_ID: u32 = 0x86;
    pub const CODEC_PRIVATE: u32 = 0x63A2;
    pub const VIDEO: u32 = 0xE0;
    pub const PIXEL_WIDTH: u32 = 0xB0;
    pub const PIXEL_HEIGHT: u32 = 0xBA;
    pub const AUDIO: u32 = 0xE1;
    pub const SAMPLING_FREQUENCY: u32 = 0xB5;
    pub const CHANNELS: u32 = 0x9F;
    pub const CLUSTER: u32 = 0x1F43_B675;
    pub const CLUSTER_TIMESTAMP: u32 = 0xE7;
    pub const SIMPLE_BLOCK: u32 = 0xA3;
    pub const BLOCK_GROUP: u32 = 0xA0;
    pub const BLOCK: u32 = 0xA1;
    pub const REFERENCE_BLOCK: u32 = 0xFB;
}

/// A size field of all ones: "until the parent ends".
const UNKNOWN: u64 = u64::MAX;

/// Reads an EBML variable-length integer at `at`: (value, length).
/// `keep_marker` keeps the length bit (element ids do).
fn vint(d: &[u8], at: usize, keep_marker: bool) -> Option<(u64, usize)> {
    let first = *d.get(at)?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 || at + len > d.len() {
        return None;
    }
    // The value bits of the first byte (none for 8-byte integers).
    let mask = 0xFF_u64 >> len;
    let mut value = if keep_marker {
        u64::from(first)
    } else {
        u64::from(first) & mask
    };
    let mut all_ones = value == mask;
    for &b in &d[at + 1..at + len] {
        value = (value << 8) | u64::from(b);
        all_ones &= b == 0xFF;
    }
    if !keep_marker && all_ones {
        return Some((UNKNOWN, len));
    }
    Some((value, len))
}

/// An element id (at most 4 bytes in Matroska; longer ones never match).
fn element_id(raw: u64) -> u32 {
    u32::try_from(raw).unwrap_or(u32::MAX)
}

/// A size as an index (sizes past memory saturate, then get clamped).
fn index(size: u64) -> usize {
    usize::try_from(size).unwrap_or(usize::MAX)
}

/// One element: its id and the byte range of its payload.
#[derive(Debug, Clone, Copy)]
struct Element {
    id: u32,
    start: usize,
    end: usize,
}

/// The elements directly inside `start..end`.
fn children(d: &[u8], start: usize, end: usize) -> Vec<Element> {
    let mut out = Vec::new();
    let mut at = start;
    while at < end {
        let Some((id, il)) = vint(d, at, true) else {
            break;
        };
        let Some((size, sl)) = vint(d, at + il, false) else {
            break;
        };
        let payload = at + il + sl;
        let stop = if size == UNKNOWN {
            unknown_end(d, payload, end, element_id(id))
        } else {
            payload.saturating_add(index(size)).min(end)
        };
        out.push(Element {
            id: element_id(id),
            start: payload,
            end: stop,
        });
        at = stop.max(payload);
        if at == payload && size != 0 && size != UNKNOWN {
            break;
        }
    }
    out
}

/// Where an element of unknown size (a live-written Segment or Cluster)
/// ends: at the next element that can't be inside it.
fn unknown_end(d: &[u8], start: usize, end: usize, id: u32) -> usize {
    if id != id::CLUSTER {
        return end;
    }
    let mut at = start;
    while at < end {
        let Some((child, il)) = vint(d, at, true) else {
            return end;
        };
        // A Cluster, Cues or Tags: the next top-level element.
        if matches!(element_id(child), id::CLUSTER | 0x1C53_BB6B | 0x1254_C367) {
            return at;
        }
        let Some((size, sl)) = vint(d, at + il, false) else {
            return end;
        };
        if size == UNKNOWN {
            return end;
        }
        at = (at + il + sl).saturating_add(index(size));
    }
    end
}

fn uint(d: &[u8], e: Element) -> u64 {
    d[e.start..e.end]
        .iter()
        .take(8)
        .fold(0, |v, &b| (v << 8) | u64::from(b))
}

fn float(d: &[u8], e: Element) -> f64 {
    let b = &d[e.start..e.end];
    match b.len() {
        4 => f64::from(f32::from_be_bytes([b[0], b[1], b[2], b[3]])),
        8 => f64::from_be_bytes(b.try_into().unwrap_or([0; 8])),
        _ => 0.0,
    }
}

#[derive(Debug, Default)]
struct TrackInfo {
    number: u64,
    kind: u64,
    codec: String,
    private: Vec<u8>,
    width: u32,
    height: u32,
    rate: f64,
    channels: u16,
}

impl TrackInfo {
    /// This (sound) track with its packets.
    fn sound(&self, packets: Vec<Packet>) -> SoundTrack {
        SoundTrack {
            codec: match self.codec.as_str() {
                "A_VORBIS" => AudioCodec::Vorbis,
                "A_OPUS" => AudioCodec::Opus,
                _ => AudioCodec::Other,
            },
            sample_rate: sample_rate(self.rate),
            channels: self.channels.max(1),
            private: self.private.clone(),
            packets,
        }
    }
}

fn track_info(d: &[u8], entry: Element) -> TrackInfo {
    let mut t = TrackInfo {
        channels: 1,
        rate: 8000.0,
        ..TrackInfo::default()
    };
    for e in children(d, entry.start, entry.end) {
        match e.id {
            id::TRACK_NUMBER => t.number = uint(d, e),
            id::TRACK_TYPE => t.kind = uint(d, e),
            id::CODEC_ID => {
                t.codec = String::from_utf8_lossy(&d[e.start..e.end])
                    .trim_end_matches('\0')
                    .to_string();
            }
            id::CODEC_PRIVATE => t.private = d[e.start..e.end].to_vec(),
            id::VIDEO => {
                for v in children(d, e.start, e.end) {
                    match v.id {
                        id::PIXEL_WIDTH => t.width = u32::try_from(uint(d, v)).unwrap_or(0),
                        id::PIXEL_HEIGHT => t.height = u32::try_from(uint(d, v)).unwrap_or(0),
                        _ => {}
                    }
                }
            }
            id::AUDIO => {
                for a in children(d, e.start, e.end) {
                    match a.id {
                        id::SAMPLING_FREQUENCY => t.rate = float(d, a),
                        id::CHANNELS => t.channels = u16::try_from(uint(d, a)).unwrap_or(1),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    t
}

/// The frames in a block's payload `start..end` after its header, per its
/// lacing (none, Xiph, fixed or EBML): `(offset, len)` each.
fn laced(d: &[u8], start: usize, end: usize, lacing: u8) -> Vec<(usize, usize)> {
    if lacing == 0 {
        return vec![(start, end - start)];
    }
    let Some(&count) = d.get(start) else {
        return Vec::new();
    };
    let frames = usize::from(count) + 1;
    let mut at = start + 1;
    let mut sizes = Vec::with_capacity(frames);
    match lacing {
        // Xiph: each size as a run of 255s plus a final byte.
        1 => {
            for _ in 0..frames - 1 {
                let mut size = 0;
                loop {
                    let Some(&b) = d.get(at) else {
                        return Vec::new();
                    };
                    at += 1;
                    size += usize::from(b);
                    if b != 255 {
                        break;
                    }
                }
                sizes.push(size);
            }
        }
        // EBML: the first size, then signed differences.
        3 => {
            let Some((first, l)) = vint(d, at, false) else {
                return Vec::new();
            };
            at += l;
            let mut size = i64::try_from(first).unwrap_or(0);
            sizes.push(index(first));
            for _ in 1..frames - 1 {
                let Some((raw, l)) = vint(d, at, false) else {
                    return Vec::new();
                };
                at += l;
                let bias = (1_i64 << (7 * l - 1)) - 1;
                size += i64::try_from(raw).unwrap_or(0) - bias;
                sizes.push(usize::try_from(size).unwrap_or(0));
            }
        }
        // Fixed: equal parts.
        _ => {
            let each = (end.saturating_sub(at)) / frames;
            sizes.extend(std::iter::repeat_n(each, frames - 1));
        }
    }
    let used: usize = sizes.iter().sum();
    sizes.push(end.saturating_sub(at + used));
    let mut out = Vec::with_capacity(frames);
    for size in sizes {
        if at + size > end {
            break;
        }
        out.push((at, size));
        at += size;
    }
    out
}

/// A sound track's rate in whole frames per second.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped to 1..=384000 first
fn sample_rate(rate: f64) -> u32 {
    rate.round().clamp(1.0, 384_000.0) as u32
}

/// A (Simple)Block's contents.
struct Block {
    track: u64,
    time: f64,
    keyframe: bool,
    frames: Vec<(usize, usize)>,
}

/// Reads a `SimpleBlock` or `BlockGroup` in a cluster at `base` (in
/// timestamp units, `seconds` each).
fn read_block(d: &[u8], item: Element, base: f64, seconds: f64) -> Option<Block> {
    let (block, keyframe) = match item.id {
        id::SIMPLE_BLOCK => (item, None),
        id::BLOCK_GROUP => {
            let inner = children(d, item.start, item.end);
            let b = inner.iter().find(|e| e.id == id::BLOCK)?;
            let referenced = inner.iter().any(|e| e.id == id::REFERENCE_BLOCK);
            (*b, Some(!referenced))
        }
        _ => return None,
    };
    let (track, tl) = vint(d, block.start, false)?;
    let head = block.start + tl;
    if head + 3 > block.end {
        return None;
    }
    let relative = i16::from_be_bytes([d[head], d[head + 1]]);
    let flags = d[head + 2];
    Some(Block {
        track,
        time: (base + f64::from(relative)) * seconds,
        keyframe: keyframe.unwrap_or(flags & 0x80 != 0),
        frames: laced(d, head + 3, block.end, (flags >> 1) & 3),
    })
}

fn parse_matroska(data: &Arc<[u8]>) -> Result<Container, VideoError> {
    let d: &[u8] = data;
    let bad = |m: &str| VideoError::Format(format!("broken WebM/MKV file: {m}"));
    let top = children(d, 0, d.len());
    let segment = top
        .iter()
        .find(|e| e.id == id::SEGMENT)
        .copied()
        .ok_or_else(|| bad("no segment"))?;
    let mut scale = 1_000_000.0_f64;
    let mut duration = 0.0_f64;
    let mut tracks = Vec::new();
    let mut clusters = Vec::new();
    for e in children(d, segment.start, segment.end) {
        match e.id {
            id::INFO => {
                for i in children(d, e.start, e.end) {
                    match i.id {
                        id::TIMESTAMP_SCALE => scale = uint(d, i) as f64,
                        id::DURATION => duration = float(d, i),
                        _ => {}
                    }
                }
            }
            id::TRACKS => {
                for t in children(d, e.start, e.end) {
                    if t.id == id::TRACK_ENTRY {
                        tracks.push(track_info(d, t));
                    }
                }
            }
            id::CLUSTER => clusters.push(e),
            _ => {}
        }
    }
    let seconds = scale / 1e9;
    let video_track = tracks
        .iter()
        .find(|t| t.kind == 1)
        .ok_or_else(|| bad("no video track"))?;
    let codec = match video_track.codec.as_str() {
        "V_AV1" => VideoCodec::Av1,
        "V_VP9" => VideoCodec::Vp9,
        "V_VP8" => VideoCodec::Vp8,
        _ => VideoCodec::Other,
    };
    let sound_track = tracks.iter().find(|t| t.kind == 2);
    let mut video = Vec::new();
    let mut sound = Vec::new();
    for cluster in clusters {
        let items = children(d, cluster.start, cluster.end);
        let base = items
            .iter()
            .find(|e| e.id == id::CLUSTER_TIMESTAMP)
            .map_or(0, |e| uint(d, *e)) as f64;
        for item in items {
            let Some(block) = read_block(d, item, base, seconds) else {
                continue;
            };
            let target = if block.track == video_track.number {
                &mut video
            } else if sound_track.is_some_and(|s| s.number == block.track) {
                &mut sound
            } else {
                continue;
            };
            for (i, (offset, len)) in block.frames.into_iter().enumerate() {
                target.push(Packet {
                    time: block.time,
                    offset,
                    len,
                    keyframe: block.keyframe && i == 0,
                });
            }
        }
    }
    if video.is_empty() {
        return Err(bad("no video frames"));
    }
    let sound = sound_track.map(|t| t.sound(sound));
    let (width, height) = (video_track.width, video_track.height);
    let mut c = Container {
        data: data.clone(),
        codec,
        width,
        height,
        duration: duration * seconds,
        video,
        sound,
    };
    if c.duration <= 0.0 {
        let last = c.video.iter().map(|p| p.time).fold(0.0, f64::max);
        c.duration = last + c.frame_time();
    }
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_length_integers_read_like_the_spec_says() {
        assert_eq!(vint(&[0x81], 0, false), Some((1, 1)));
        assert_eq!(vint(&[0x40, 0x02], 0, false), Some((2, 2)));
        assert_eq!(
            vint(&[0x1A, 0x45, 0xDF, 0xA3], 0, true),
            Some((0x1A45_DFA3, 4))
        );
        assert_eq!(vint(&[0xFF], 0, false), Some((UNKNOWN, 1)));
        assert_eq!(
            vint(&[0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF], 0, false)
                .unwrap()
                .0,
            UNKNOWN
        );
        assert_eq!(vint(&[0x00], 0, false), None);
        assert_eq!(vint(&[0x40], 0, false), None, "cut short");
    }

    #[test]
    fn laced_blocks_split_into_their_frames() {
        // Xiph: 3 frames of 2, 300 and the rest (1).
        let mut d = vec![2, 2, 255, 45];
        d.extend([7; 2]);
        d.extend([8; 300]);
        d.push(9);
        let f = laced(&d, 0, d.len(), 1);
        assert_eq!(f.iter().map(|x| x.1).collect::<Vec<_>>(), [2, 300, 1]);
        assert_eq!(d[f[2].0], 9);
        // Fixed: 2 equal frames.
        let d = [1, 5, 5, 6, 6];
        assert_eq!(laced(&d, 0, 5, 2), [(1, 2), (3, 2)]);
        // EBML: 3 frames: 4, then 4 + (-1) = 3, then the rest.
        let d = [2, 0x84, 0xBE, 1, 1, 1, 1, 2, 2, 2, 3, 3];
        let f = laced(&d, 0, d.len(), 3);
        assert_eq!(f.iter().map(|x| x.1).collect::<Vec<_>>(), [4, 3, 2]);
    }

    #[test]
    fn rubbish_is_refused_with_a_message() {
        let e = Container::parse(Arc::from(&b"hello"[..])).unwrap_err();
        assert!(e.to_string().contains("not a WebM"), "{e}");
        let e = Container::parse(Arc::from(&[0x1A, 0x45, 0xDF, 0xA3, 0x80][..])).unwrap_err();
        assert!(e.to_string().contains("no segment"), "{e}");
    }
}
