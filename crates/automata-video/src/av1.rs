//! AV1 decoding through rav1d (the Rust port of dav1d).
//!
//! rav1d's public interface is dav1d's C API (`dav1d_open`,
//! `dav1d_send_data`, `dav1d_get_picture`, …), so this module is the one
//! place in the engine's video code with `unsafe`: every call gets
//! pointers to values this module owns, as the API documents, and each
//! block says why it holds. Outside, [`Av1Decoder`] is safe: packets go
//! in, [`Picture`]s (planes copied out) come back.
#![allow(unsafe_code)]

use std::ptr::NonNull;

use rav1d::include::dav1d::data::Dav1dData;
use rav1d::include::dav1d::dav1d::{Dav1dContext, Dav1dSettings};
use rav1d::include::dav1d::headers::{
    DAV1D_MC_BT709, DAV1D_PIXEL_LAYOUT_I400, DAV1D_PIXEL_LAYOUT_I420, DAV1D_PIXEL_LAYOUT_I422,
};
use rav1d::include::dav1d::picture::Dav1dPicture;
use rav1d::src::lib::{
    dav1d_close, dav1d_data_create, dav1d_data_unref, dav1d_default_settings, dav1d_get_picture,
    dav1d_open, dav1d_picture_unref, dav1d_send_data,
};

use crate::yuv::{Matrix, Planes, Subsampling};
use crate::VideoError;

/// dav1d's "try again": output wanted / input full (minus the
/// platform's `EAGAIN`, as rav1d returns it).
const EAGAIN: i32 = -libc::EAGAIN;

/// A decoded picture: 8-bit planes and how to turn them into colours.
#[derive(Debug, Clone)]
pub(crate) struct Picture {
    /// The timestamp given with its packet (nanoseconds).
    pub timestamp: i64,
    pub planes: Planes,
}

/// An AV1 decoder. Not `Send`: make it on the thread that uses it.
pub(crate) struct Av1Decoder {
    ctx: Option<Dav1dContext>,
}

impl std::fmt::Debug for Av1Decoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Av1Decoder").finish_non_exhaustive()
    }
}

impl Av1Decoder {
    /// A decoder using `threads` threads (0 = one per processor, 1 = none
    /// beyond the caller's).
    pub fn new(threads: u32) -> Result<Self, VideoError> {
        let mut settings = std::mem::MaybeUninit::<Dav1dSettings>::uninit();
        // SAFETY: `dav1d_default_settings` writes a whole `Dav1dSettings`
        // through the pointer, which points at our uninitialised value.
        let mut settings = unsafe {
            dav1d_default_settings(NonNull::new_unchecked(settings.as_mut_ptr()));
            settings.assume_init()
        };
        settings.n_threads = i32::try_from(threads).unwrap_or(0);
        // Hand pictures out as soon as they're ready (latency over speed:
        // a game shows them at their time anyway).
        settings.max_frame_delay = i32::from(threads == 1);
        let mut ctx: Option<Dav1dContext> = None;
        // SAFETY: both pointers are to locals that outlive the call;
        // `dav1d_open` reads the settings and writes the context.
        let result = unsafe {
            dav1d_open(
                Some(NonNull::from(&mut ctx)),
                Some(NonNull::from(&mut settings)),
            )
        };
        if result.0 < 0 || ctx.is_none() {
            return Err(VideoError::Decode(format!(
                "the AV1 decoder didn't start (error {})",
                result.0
            )));
        }
        Ok(Self { ctx })
    }

    /// Decodes one packet (an AV1 temporal unit) with its timestamp;
    /// returns the pictures that came out.
    pub fn decode(&mut self, packet: &[u8], timestamp: i64) -> Result<Vec<Picture>, VideoError> {
        let mut out = Vec::new();
        if packet.is_empty() {
            return Ok(out);
        }
        let mut data = Dav1dData::default();
        // SAFETY: `data` is ours; `dav1d_data_create` gives it a buffer of
        // `packet.len()` bytes (or returns null) that it owns from then on.
        let buf = unsafe { dav1d_data_create(Some(NonNull::from(&mut data)), packet.len()) };
        if buf.is_null() {
            return Err(VideoError::Decode("out of memory".into()));
        }
        // SAFETY: `buf` points at `packet.len()` writable bytes, freshly
        // allocated, so it can't overlap `packet`.
        unsafe { std::ptr::copy_nonoverlapping(packet.as_ptr(), buf, packet.len()) };
        data.m.timestamp = timestamp;
        loop {
            // SAFETY: `ctx` is a live context from `dav1d_open`; `data` is a
            // valid `Dav1dData`, which the call consumes from the front.
            let sent = unsafe { dav1d_send_data(self.ctx, Some(NonNull::from(&mut data))) };
            if sent.0 < 0 && sent.0 != EAGAIN {
                // SAFETY: `data` still owns its buffer; this frees it.
                unsafe { dav1d_data_unref(Some(NonNull::from(&mut data))) };
                return Err(VideoError::Decode(format!(
                    "this isn't AV1 the decoder can read (error {})",
                    sent.0
                )));
            }
            self.drain(&mut out)?;
            if data.sz == 0 {
                break;
            }
        }
        Ok(out)
    }

    /// Takes every picture the decoder has ready.
    fn drain(&mut self, out: &mut Vec<Picture>) -> Result<(), VideoError> {
        loop {
            let mut picture = Dav1dPicture::default();
            // SAFETY: `ctx` is live and `picture` is a default (empty)
            // picture for the call to fill.
            let got = unsafe { dav1d_get_picture(self.ctx, Some(NonNull::from(&mut picture))) };
            if got.0 == EAGAIN {
                return Ok(());
            }
            if got.0 < 0 {
                return Err(VideoError::Decode(format!(
                    "a frame didn't decode (error {})",
                    got.0
                )));
            }
            let copied = copy_planes(&picture);
            // SAFETY: `picture` was filled by `dav1d_get_picture`; this
            // gives its buffers back. Nothing points into it afterwards.
            unsafe { dav1d_picture_unref(Some(NonNull::from(&mut picture))) };
            out.push(copied?);
        }
    }

    /// Pictures still inside after the last packet (the decoder's delay).
    pub fn finish(&mut self) -> Result<Vec<Picture>, VideoError> {
        let mut out = Vec::new();
        self.drain(&mut out)?;
        Ok(out)
    }
}

impl Drop for Av1Decoder {
    fn drop(&mut self) {
        // SAFETY: `ctx` came from `dav1d_open` and is closed only here;
        // `dav1d_close` sets it back to `None`.
        unsafe { dav1d_close(Some(NonNull::from(&mut self.ctx))) };
    }
}

/// Copies a decoded picture's planes out of the decoder's buffers.
fn copy_planes(p: &Dav1dPicture) -> Result<Picture, VideoError> {
    let width = usize::try_from(p.p.w).unwrap_or(0);
    let height = usize::try_from(p.p.h).unwrap_or(0);
    if p.p.bpc != 8 {
        return Err(VideoError::Unsupported(format!(
            "{}-bit video: encode it as 8-bit (e.g. ffmpeg -pix_fmt yuv420p)",
            p.p.bpc
        )));
    }
    let subsampling = match p.p.layout {
        DAV1D_PIXEL_LAYOUT_I400 => Subsampling::Mono,
        DAV1D_PIXEL_LAYOUT_I420 => Subsampling::Half,
        DAV1D_PIXEL_LAYOUT_I422 => Subsampling::HalfWidth,
        _ => Subsampling::Full,
    };
    let (cw, ch) = subsampling.chroma_size(width, height);
    // SAFETY: `seq_hdr` is null or points at the sequence header the
    // picture holds a reference to, alive until `dav1d_picture_unref`.
    let (matrix, full_range) = match p.seq_hdr {
        Some(h) => {
            let h = unsafe { h.as_ref() };
            let matrix = if h.mtrx == DAV1D_MC_BT709 || height >= 720 && h.mtrx == 2 {
                Matrix::Bt709
            } else {
                Matrix::Bt601
            };
            (matrix, h.color_range != 0)
        }
        None => (Matrix::Bt709, false),
    };
    let plane = |index: usize, w: usize, h: usize| -> Vec<u8> {
        let Some(ptr) = p.data[index] else {
            return vec![128; w * h];
        };
        let stride = p.stride[index.min(1)];
        let mut out = Vec::with_capacity(w * h);
        for row in 0..h {
            // SAFETY: dav1d's plane `index` holds `h` rows of at least `w`
            // bytes, `stride` apart (negative strides included), alive
            // until `dav1d_picture_unref`, which happens after this copy.
            let line = unsafe {
                let row = isize::try_from(row).unwrap_or(isize::MAX);
                let start = ptr.as_ptr().cast::<u8>().offset(row * stride);
                std::slice::from_raw_parts(start, w)
            };
            out.extend_from_slice(line);
        }
        out
    };
    let y = plane(0, width, height);
    let (u, v) = if subsampling == Subsampling::Mono {
        (Vec::new(), Vec::new())
    } else {
        (plane(1, cw, ch), plane(2, cw, ch))
    };
    Ok(Picture {
        timestamp: p.m.timestamp,
        planes: Planes {
            width,
            height,
            subsampling,
            matrix,
            full_range,
            y,
            u,
            v,
        },
    })
}
