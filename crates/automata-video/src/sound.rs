//! A video's sound track, decoded whole (Vorbis, through symphonia).

use symphonia_core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia_core::packet::Packet as CodecPacket;
use symphonia_core::units::{Duration, Timestamp};

use crate::container::{AudioCodec, Container};
use crate::VideoError;

/// Decoded sound: stereo frames at `sample_rate`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sound {
    /// Frames per second.
    pub sample_rate: u32,
    /// `[left, right]` per frame, in -1..1.
    pub frames: Vec<[f32; 2]>,
}

impl Sound {
    /// Its length in seconds.
    #[must_use]
    pub fn duration(&self) -> f64 {
        self.frames.len() as f64 / f64::from(self.sample_rate.max(1))
    }
}

/// Decodes the sound track of `c`: `Ok(None)` without one.
///
/// # Errors
///
/// The track isn't Vorbis, or doesn't decode.
pub(crate) fn decode(c: &Container) -> Result<Option<Sound>, VideoError> {
    let Some(track) = &c.sound else {
        return Ok(None);
    };
    if track.codec != AudioCodec::Vorbis {
        return Err(VideoError::Unsupported(format!(
            "the sound is {}; the engine plays Vorbis sound in videos (ffmpeg: -c:a libvorbis)",
            track.codec.name()
        )));
    }
    let mut params = AudioCodecParameters::new();
    params
        .for_codec(symphonia_core::codecs::audio::well_known::CODEC_ID_VORBIS)
        .with_sample_rate(track.sample_rate)
        .with_extra_data(track.private.clone().into_boxed_slice());
    let options = AudioDecoderOptions::default();
    let mut decoder = symphonia_codec_vorbis::VorbisDecoder::try_new(&params, &options)
        .map_err(|e| VideoError::Decode(format!("the Vorbis sound doesn't start: {e}")))?;
    let mut frames = Vec::new();
    let mut sample_rate = track.sample_rate;
    let mut scratch: Vec<f32> = Vec::new();
    for (i, p) in track.packets.iter().enumerate() {
        let bytes = c.bytes(p).to_vec();
        let packet = CodecPacket::new(
            0,
            Timestamp::new(i64::try_from(i).unwrap_or(i64::MAX)),
            Duration::new(0),
            bytes,
        );
        let buffer = match decoder.decode(&packet) {
            Ok(b) => b,
            // A damaged block is skipped, as players do.
            Err(e) => {
                tracing::debug!("video sound: skipped a block: {e}");
                continue;
            }
        };
        sample_rate = buffer.spec().rate();
        let channels = buffer.spec().channels().count().max(1);
        scratch.clear();
        buffer.copy_to_vec_interleaved(&mut scratch);
        for frame in scratch.chunks_exact(channels) {
            let left = frame[0];
            let right = if channels > 1 { frame[1] } else { left };
            frames.push([left, right]);
        }
    }
    Ok(Some(Sound {
        sample_rate,
        frames,
    }))
}
