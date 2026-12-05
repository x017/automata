//! AUTOMATA video: cutscenes, intro videos and screens in the world.
//!
//! Videos are **AV1** in **`WebM`** (`.webm`, `.mkv`) or **IVF** (`.ivf`),
//! decoded by [rav1d](https://github.com/memorysafety/rav1d), the Rust port
//! of dav1d. A `WebM`'s sound track plays when it's **Vorbis**. Every
//! platform the engine runs on decodes the same way: no system codecs.
//!
//! - [`probe`] says what a file is and whether it plays ([`VideoInfo`]).
//! - [`VideoStream`] plays one: it decodes ahead (on a worker thread where
//!   there are threads) and [`VideoStream::frame_at`] hands out RGBA
//!   [`Frame`]s at their time. Its sound comes out whole
//!   ([`VideoStream::take_sound`]) for the audio engine to play, so the
//!   sound's position can be the clock the frames follow.
//!
//! Making a video that plays (with ffmpeg):
//!
//! ```text
//! ffmpeg -i in.mp4 -c:v libsvtav1 -crf 35 -pix_fmt yuv420p -c:a libvorbis out.webm
//! ```

mod av1;
mod container;
mod sound;
mod stream;
mod yuv;

use std::path::Path;
use std::sync::Arc;

pub use container::{AudioCodec, VideoCodec};
pub use sound::Sound;
pub use stream::{Frame, VideoStream};
pub use yuv::{Matrix, Planes, Subsampling};

/// File extensions of videos the engine reads (lowercase, no dot).
pub const VIDEO_EXTENSIONS: [&str; 3] = ["webm", "mkv", "ivf"];

/// Whether `path` names a video file.
#[must_use]
pub fn is_video_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| VIDEO_EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Why a video can't be read or played.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VideoError {
    /// The file couldn't be read.
    #[error("{0}")]
    Io(String),
    /// Not a video file, or a broken one.
    #[error("{0}")]
    Format(String),
    /// A video, but in a form the engine doesn't play (with what to do).
    #[error("{0}")]
    Unsupported(String),
    /// The decoder failed.
    #[error("{0}")]
    Decode(String),
}

/// What a video file holds.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoInfo {
    /// Picture width in pixels.
    pub width: u32,
    /// Picture height in pixels.
    pub height: u32,
    /// Length in seconds.
    pub duration: f64,
    /// Frames per second (from the first frames).
    pub frame_rate: f64,
    /// The picture's codec.
    pub codec: VideoCodec,
    /// The sound track's codec, if it has one.
    pub sound: Option<AudioCodec>,
    /// The sound track's channels (0 without one).
    pub sound_channels: u16,
    /// Number of frames.
    pub frames: usize,
}

impl VideoInfo {
    fn of(c: &Container) -> Self {
        Self {
            width: c.width,
            height: c.height,
            duration: c.duration,
            frame_rate: 1.0 / c.frame_time(),
            codec: c.codec,
            sound: c.sound.as_ref().map(|s| s.codec),
            sound_channels: c.sound.as_ref().map_or(0, |s| s.channels),
            frames: c.video.len(),
        }
    }

    /// Seconds per frame.
    #[must_use]
    pub fn frame_time(&self) -> f64 {
        1.0 / self.frame_rate.max(1e-3)
    }

    /// Whether the engine plays it, or what's wrong (with what to do).
    ///
    /// # Errors
    ///
    /// [`VideoError::Unsupported`] for a picture that isn't AV1.
    pub fn playable(&self) -> Result<(), VideoError> {
        if self.codec != VideoCodec::Av1 {
            return Err(VideoError::Unsupported(format!(
                "the picture is {}; the engine plays AV1 video \
                 (ffmpeg: -c:v libsvtav1 -pix_fmt yuv420p)",
                self.codec.name()
            )));
        }
        Ok(())
    }

    /// A problem with the sound track that still lets the picture play.
    #[must_use]
    pub fn sound_problem(&self) -> Option<String> {
        match self.sound {
            Some(AudioCodec::Vorbis) | None => None,
            Some(other) => Some(format!(
                "its sound is {}, which the engine doesn't play: it runs silent \
                 (ffmpeg: -c:a libvorbis)",
                other.name()
            )),
        }
    }
}

/// Reads a video file's header and index (nothing is decoded).
///
/// # Errors
///
/// The file can't be read, or isn't a WebM/MKV/IVF video.
pub fn probe(path: &Path) -> Result<VideoInfo, VideoError> {
    let bytes =
        std::fs::read(path).map_err(|e| VideoError::Io(format!("{}: {e}", path.display())))?;
    probe_bytes(bytes.into())
}

/// [`probe`] for a file's bytes.
///
/// # Errors
///
/// As [`probe`].
pub fn probe_bytes(bytes: Arc<[u8]>) -> Result<VideoInfo, VideoError> {
    Ok(VideoInfo::of(&Container::parse(bytes)?))
}

/// Decodes the first frame of a video (thumbnails, previews).
///
/// # Errors
///
/// As [`VideoStream::open`], or no frame decodes.
pub fn first_frame(path: &Path) -> Result<Frame, VideoError> {
    let bytes =
        std::fs::read(path).map_err(|e| VideoError::Io(format!("{}: {e}", path.display())))?;
    stream::first_frame(bytes.into())
}

use container::Container;
