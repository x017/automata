//! Compressed textures: blocks the GPU samples as they are.
//!
//! A [`CompressedImage`] is a texture as the GPU stores it — 4x4 blocks of
//! BC1 or ETC2 RGB (8 bytes) or BC3 or ETC2 RGBA (16 bytes), one level per
//! mip — instead of 4 bytes per pixel, so it is a quarter of the download and
//! a quarter of the video memory. Nothing is decoded on the way in: the bytes
//! go to `queue.write_texture` as they are, which is what makes a compressed
//! texture cheap to load as well as small.
//!
//! The two families exist because the devices differ: BC is what desktop GPUs
//! sample, ETC2 what WebGL2 and almost every phone does. A project can ship
//! both beside an image ([`crate::BlockFormat::family`] names the file each
//! goes in) and each device reads the one it can sample.
//!
//! [`encode`] cuts an RGBA image into blocks on the CPU — what
//! `automata-cli texture` writes into a `.ktx2` file — and
//! [`BlockFormat::decode`] reads them back for a device that cannot sample
//! them: the browser build (WebGL2 has no BC at all) draws from the decoded
//! pixels, so a project that ships only compressed textures still draws
//! everywhere.

mod etc2;

/// A block-compressed texture format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BlockFormat {
    /// BC1 (DXT1): 8 bytes per 4x4 block, 4x smaller than RGBA8. Its fourth
    /// palette entry is transparent black, so it suits coloured textures
    /// whose alpha is all-or-nothing; `Bc3` carries smooth alpha.
    Bc1,
    /// BC3 (DXT5): 16 bytes per 4x4 block, 4x smaller than RGBA8, with an
    /// interpolated alpha channel of its own.
    Bc3,
    /// ETC2 RGB: 8 bytes per 4x4 block, the format WebGL2 and Android sample.
    /// It has no alpha channel of its own, like `Bc1`.
    Etc2Rgb,
    /// ETC2 RGBA (ETC2 RGB with an EAC alpha half): 16 bytes per 4x4 block,
    /// with a smooth alpha channel, like `Bc3`.
    Etc2Rgba,
}

impl BlockFormat {
    /// Every format, the one to prefer first.
    pub const ALL: [Self; 4] = [Self::Bc3, Self::Bc1, Self::Etc2Rgba, Self::Etc2Rgb];

    /// The format's usual name ("BC1", "ETC2 RGB"), for error messages and
    /// tools.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Bc1 => "BC1",
            Self::Bc3 => "BC3",
            Self::Etc2Rgb => "ETC2 RGB",
            Self::Etc2Rgba => "ETC2 RGBA",
        }
    }

    /// The family of GPUs the format is for — `"bc"` for desktop, `"etc2"`
    /// for WebGL2 and Android — which is also the middle of the file name a
    /// compressed variant ships under (`rock.bc.ktx2`, `rock.etc2.ktx2`).
    #[must_use]
    pub const fn family(self) -> &'static str {
        match self {
            Self::Bc1 | Self::Bc3 => "bc",
            Self::Etc2Rgb | Self::Etc2Rgba => "etc2",
        }
    }

    /// Bytes of one 4x4 block.
    #[must_use]
    pub const fn block_bytes(self) -> u32 {
        match self {
            Self::Bc1 | Self::Etc2Rgb => 8,
            Self::Bc3 | Self::Etc2Rgba => 16,
        }
    }

    /// Whether the format has an alpha channel worth interpolating (`Bc3`,
    /// `Etc2Rgba`) or none at all (`Bc1`, `Etc2Rgb`).
    #[must_use]
    pub const fn has_smooth_alpha(self) -> bool {
        matches!(self, Self::Bc3 | Self::Etc2Rgba)
    }

    /// The wgpu format, in the colour space `srgb` asks for: colour maps
    /// take sRGB, data maps (normals, metal/rough) linear.
    #[must_use]
    pub const fn wgpu(self, srgb: bool) -> wgpu::TextureFormat {
        match (self, srgb) {
            (Self::Bc1, false) => wgpu::TextureFormat::Bc1RgbaUnorm,
            (Self::Bc1, true) => wgpu::TextureFormat::Bc1RgbaUnormSrgb,
            (Self::Bc3, false) => wgpu::TextureFormat::Bc3RgbaUnorm,
            (Self::Bc3, true) => wgpu::TextureFormat::Bc3RgbaUnormSrgb,
            (Self::Etc2Rgb, false) => wgpu::TextureFormat::Etc2Rgb8Unorm,
            (Self::Etc2Rgb, true) => wgpu::TextureFormat::Etc2Rgb8UnormSrgb,
            (Self::Etc2Rgba, false) => wgpu::TextureFormat::Etc2Rgba8Unorm,
            (Self::Etc2Rgba, true) => wgpu::TextureFormat::Etc2Rgba8UnormSrgb,
        }
    }

    /// The Vulkan format number a KTX2 header carries for it.
    #[must_use]
    pub const fn vk(self, srgb: bool) -> u32 {
        match (self, srgb) {
            // VK_FORMAT_BC1_RGBA_UNORM_BLOCK and its sRGB sibling.
            (Self::Bc1, false) => 133,
            (Self::Bc1, true) => 134,
            // VK_FORMAT_BC3_UNORM_BLOCK and its sRGB sibling.
            (Self::Bc3, false) => 137,
            (Self::Bc3, true) => 138,
            // VK_FORMAT_ETC2_R8G8B8_UNORM_BLOCK and its sRGB sibling.
            (Self::Etc2Rgb, false) => 147,
            (Self::Etc2Rgb, true) => 148,
            // VK_FORMAT_ETC2_R8G8B8A8_UNORM_BLOCK and its sRGB sibling.
            (Self::Etc2Rgba, false) => 151,
            (Self::Etc2Rgba, true) => 152,
        }
    }

    /// The format a KTX2 header's Vulkan number stands for, and whether the
    /// file holds sRGB colour. `None` for formats this engine cannot sample.
    #[must_use]
    pub const fn from_vk(vk: u32) -> Option<(Self, bool)> {
        Some(match vk {
            131 | 133 => (Self::Bc1, false),
            132 | 134 => (Self::Bc1, true),
            135 | 137 => (Self::Bc3, false),
            136 | 138 => (Self::Bc3, true),
            147 => (Self::Etc2Rgb, false),
            148 => (Self::Etc2Rgb, true),
            151 => (Self::Etc2Rgba, false),
            152 => (Self::Etc2Rgba, true),
            _ => return None,
        })
    }

    /// Bytes in one row of blocks: what `write_texture` wants for
    /// `bytes_per_row` (which has to be block-aligned, not 256-byte padded).
    #[must_use]
    pub const fn bytes_per_row(self, width: u32) -> u32 {
        width.div_ceil(4) * self.block_bytes()
    }

    /// Bytes a level `width` by `height` takes, blocks at the edges included
    /// (a level smaller than 4 by 4 is still one whole block).
    #[must_use]
    pub const fn level_bytes(self, width: u32, height: u32) -> usize {
        (self.bytes_per_row(width) * height.div_ceil(4)) as usize
    }

    /// Decodes a level into RGBA8, 4 bytes per pixel, row by row: what a
    /// device that cannot sample the blocks draws instead.
    ///
    /// # Panics
    ///
    /// Panics if `data` is shorter than the level's blocks.
    #[must_use]
    pub fn decode(self, data: &[u8], width: u32, height: u32) -> Vec<u8> {
        let bytes = self.level_bytes(width, height);
        let blocked = data.get(..bytes).unwrap_or_else(|| {
            panic!(
                "{} level {width}x{height} needs {bytes} bytes, got {}",
                self.name(),
                data.len()
            )
        });
        let mut out = vec![0_u8; (width * height * 4) as usize];
        let (across, down) = (width.div_ceil(4), height.div_ceil(4));
        let mut block = [0_u8; 16];
        for y in 0..down {
            for x in 0..across {
                let at = ((y * across + x) as usize) * self.block_bytes() as usize;
                let size = self.block_bytes() as usize;
                block[..size].copy_from_slice(&blocked[at..at + size]);
                let (colour, alpha) = match self {
                    Self::Bc1 => (decode_colour(&block[..8], false), [255; 16]),
                    Self::Bc3 => (decode_colour(&block[8..], true), decode_alpha(&block[..8])),
                    Self::Etc2Rgb => (etc2::decode_colour(&block[..8]), [255; 16]),
                    Self::Etc2Rgba => etc2::decode(&block),
                };
                for py in 0..4_u32 {
                    let row = y * 4 + py;
                    if row >= height {
                        break;
                    }
                    for px in 0..4_u32 {
                        let column = x * 4 + px;
                        if column >= width {
                            continue;
                        }
                        let texel = (py * 4 + px) as usize;
                        let out_at = ((row * width + column) * 4) as usize;
                        out[out_at..out_at + 3].copy_from_slice(&colour[texel]);
                        out[out_at + 3] = alpha[texel];
                    }
                }
            }
        }
        out
    }
}

/// A texture as the GPU stores it: [`BlockFormat`] blocks, one level per mip.
#[derive(Clone, PartialEq, Eq)]
pub struct CompressedImage {
    /// The blocks' format.
    pub format: BlockFormat,
    /// The largest level's width in pixels.
    pub width: u32,
    /// The largest level's height in pixels.
    pub height: u32,
    /// Whether the blocks hold sRGB-encoded colour: the file's own claim,
    /// kept for the loader; a slot decides the colour space of the texture
    /// it binds.
    pub srgb: bool,
    /// The levels, largest first, each exactly
    /// [`BlockFormat::level_bytes`] long.
    pub levels: Vec<Vec<u8>>,
}

impl CompressedImage {
    /// How many levels (mips) the image has.
    #[must_use]
    pub fn level_count(&self) -> u32 {
        self.levels.len().try_into().unwrap_or(u32::MAX)
    }

    /// The size of `level` in pixels: half the one above it, never zero.
    #[must_use]
    pub fn level_size(&self, level: u32) -> (u32, u32) {
        let shift = level.min(31);
        ((self.width >> shift).max(1), (self.height >> shift).max(1))
    }

    /// Whether every level has exactly the bytes its size calls for.
    #[must_use]
    pub fn is_consistent(&self) -> bool {
        !self.levels.is_empty()
            && self.width > 0
            && self.height > 0
            && self.levels.iter().enumerate().all(|(level, data)| {
                let (w, h) = self.level_size(level.try_into().unwrap_or(u32::MAX));
                data.len() == self.format.level_bytes(w, h)
            })
    }

    /// The bytes the blocks take in video memory (all levels).
    #[must_use]
    pub fn gpu_bytes(&self) -> usize {
        self.levels.iter().map(Vec::len).sum()
    }

    /// The bytes the same texture takes as RGBA8 (all levels), for the
    /// "1.2 MB -> 0.3 MB" a tool prints.
    #[must_use]
    pub fn rgba_bytes(&self) -> usize {
        (0..self.level_count())
            .map(|level| {
                let (w, h) = self.level_size(level);
                (w * h * 4) as usize
            })
            .sum()
    }

    /// The largest level's pixels, RGBA8: the fallback for devices that
    /// cannot sample the blocks.
    #[must_use]
    pub fn pixels(&self) -> Vec<u8> {
        let level = self.levels.first().cloned().unwrap_or_default();
        self.format.decode(&level, self.width, self.height)
    }
}

impl std::fmt::Debug for CompressedImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "CompressedImage({}x{}, {}, {} levels, {})",
            self.width,
            self.height,
            self.format.name(),
            self.levels.len(),
            if self.srgb { "sRGB" } else { "linear" }
        )
    }
}

/// How many levels a `width` by `height` mip chain has.
#[must_use]
pub const fn mip_count(width: u32, height: u32) -> u32 {
    let largest = if width > height { width } else { height };
    32 - (if largest == 0 { 1 } else { largest }).leading_zeros()
}

/// Halves `rgba` (a `w` by `h` image of four-byte texels) by averaging each
/// 2x2, repeating the last row and column where a side is odd: the level
/// below the largest in a mip chain.
pub(crate) fn downsample(src: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = vec![0_u8; (nw * nh * 4) as usize];
    let at = |x: u32, y: u32, c: u32| {
        u32::from(src[((y.min(h - 1) * w + x.min(w - 1)) * 4 + c) as usize])
    };
    for y in 0..nh {
        for x in 0..nw {
            for c in 0..4 {
                let (sx, sy) = (x * 2, y * 2);
                let sum =
                    at(sx, sy, c) + at(sx + 1, sy, c) + at(sx, sy + 1, c) + at(sx + 1, sy + 1, c);
                out[((y * nw + x) * 4 + c) as usize] =
                    u8::try_from((sum + 2) / 4).unwrap_or(u8::MAX);
            }
        }
    }
    (out, nw, nh)
}

/// Encodes `rgba` — 8-bit RGBA, `width * height` texels — into `format`, with
/// the full mip chain: each level after the largest is a box filter of the
/// one before, and every level is cut into blocks with its last row and
/// column repeated, which is what the GPU samples at the edges.
///
/// Alpha survives when `format` is [`BlockFormat::Bc3`] or
/// [`BlockFormat::Etc2Rgba`]. [`BlockFormat::Bc1`] and
/// [`BlockFormat::Etc2Rgb`] have no alpha channel of their own — neither
/// format's punch-through mode is used — so anything with transparency in it
/// belongs in one of the others.
///
/// `srgb` records the colour space the image is authored for. The blocks are
/// the same either way: the GPU applies the curve when it samples them, so
/// one file serves a colour map and a data map.
///
/// # Panics
///
/// `width` or `height` is zero, or `rgba` is not exactly `width * height`
/// texels of four bytes.
#[must_use]
pub fn encode(
    format: BlockFormat,
    width: u32,
    height: u32,
    srgb: bool,
    rgba: &[u8],
) -> CompressedImage {
    assert!(width > 0 && height > 0, "an image has at least one texel");
    assert_eq!(
        rgba.len(),
        (width as usize) * (height as usize) * 4,
        "rgba holds four bytes for each of the {width}x{height} texels"
    );
    let mut levels = Vec::new();
    let (mut w, mut h) = (width, height);
    let mut level = rgba.to_vec();
    for _ in 0..mip_count(width, height) {
        levels.push(encode_level(format, w, h, &level));
        if w == 1 && h == 1 {
            break;
        }
        (level, w, h) = downsample(&level, w, h);
    }
    CompressedImage {
        format,
        width,
        height,
        srgb,
        levels,
    }
}

/// One level's blocks, left to right and top to bottom.
fn encode_level(format: BlockFormat, width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(format.level_bytes(width, height));
    let mut block = [0_u8; 64];
    for by in 0..height.div_ceil(4) {
        for bx in 0..width.div_ceil(4) {
            for y in 0..4 {
                for x in 0..4 {
                    let column = (bx * 4 + x).min(width - 1);
                    let row = (by * 4 + y).min(height - 1);
                    let from = ((row * width + column) * 4) as usize;
                    let to = ((y * 4 + x) * 4) as usize;
                    block[to..to + 4].copy_from_slice(&rgba[from..from + 4]);
                }
            }
            match format {
                BlockFormat::Bc1 => out.extend_from_slice(&encode_colour(&block, false)),
                // BC3 keeps its alpha half first, the colour second: what
                // `decode` reads back.
                BlockFormat::Bc3 => {
                    out.extend_from_slice(&encode_alpha(&block));
                    out.extend_from_slice(&encode_colour(&block, true));
                }
                BlockFormat::Etc2Rgb => out.extend_from_slice(&etc2::encode_colour(&block)),
                BlockFormat::Etc2Rgba => {
                    out.extend_from_slice(&etc2::encode_alpha(&block));
                    out.extend_from_slice(&etc2::encode_colour(&block));
                }
            }
        }
    }
    out
}

/// The block's colours collapsed onto the direction they spread along most:
/// the axis the sixteen texels actually vary on, which is not always a
/// channel — a red-to-green ramp has its spread square to every one of them.
/// `inset` pulls the two ends in by that share of the spread.
///
/// The axis comes from the power method on the block's covariance, shifted by
/// its trace so that any seed converges on the widest direction rather than
/// the nearest; three seeds are tried and the widest spread wins.
fn axis_endpoints(block: &[u8; 64], inset: f32) -> Option<([u8; 3], [u8; 3])> {
    let mut mean = [0.0_f32; 3];
    for texel in block.chunks_exact(4) {
        for (c, total) in mean.iter_mut().enumerate() {
            *total += f32::from(texel[c]);
        }
    }
    for total in &mut mean {
        *total /= 16.0;
    }
    let mut cov = [[0.0_f32; 3]; 3];
    for texel in block.chunks_exact(4) {
        let spread: [f32; 3] = std::array::from_fn(|c| f32::from(texel[c]) - mean[c]);
        for (i, row) in cov.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                *cell += spread[i] * spread[j];
            }
        }
    }
    let trace = cov[0][0] + cov[1][1] + cov[2][2];
    for (i, row) in cov.iter_mut().enumerate() {
        row[i] += trace;
    }
    let steps = |axis: [f32; 3]| -> [f32; 16] {
        std::array::from_fn(|texel| {
            let at = texel * 4;
            (0..3)
                .map(|c| (f32::from(block[at + c]) - mean[c]) * axis[c])
                .sum()
        })
    };
    let mut best: Option<([f32; 3], [f32; 16])> = None;
    for seed in [[1.0_f32; 3], [1.0, -1.0, 0.0], [0.0, 1.0, -1.0]] {
        let mut axis = seed;
        for _ in 0..8 {
            let next: [f32; 3] =
                std::array::from_fn(|i| (0..3).map(|j| cov[i][j] * axis[j]).sum::<f32>());
            let length = next.iter().map(|x| x * x).sum::<f32>().sqrt();
            if length < 1e-9 {
                break;
            }
            axis = next.map(|x| x / length);
        }
        let along = steps(axis);
        let wide = |along: &[f32; 16]| {
            along.iter().copied().fold(f32::NEG_INFINITY, f32::max)
                - along.iter().copied().fold(f32::INFINITY, f32::min)
        };
        if best.is_none_or(|(_, so_far)| wide(&along) > wide(&so_far)) {
            best = Some((axis, along));
        }
    }
    let (axis, along) = best?;
    let low = along.iter().copied().fold(f32::INFINITY, f32::min);
    let high = along.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let span = high - low;
    if span < 1e-6 {
        return None;
    }
    let at = |t: f32| -> [u8; 3] {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped byte
        let channel = |c: usize| (mean[c] + axis[c] * t).round().clamp(0.0, 255.0) as u8;
        std::array::from_fn(channel)
    };
    let pull_in = span * inset;
    Some((at(low + pull_in), at(high - pull_in)))
}

/// A block's colour endpoints and indices: the box around its colours, and
/// the same box pulled in by a sixteenth a side, whichever leaves less error.
fn encode_colour(block: &[u8; 64], four: bool) -> [u8; 8] {
    let mut lo = [u8::MAX; 3];
    let mut hi = [0_u8; 3];
    for texel in block.chunks_exact(4) {
        for (c, channel) in lo.iter_mut().enumerate() {
            *channel = (*channel).min(texel[c]);
        }
        for (c, channel) in hi.iter_mut().enumerate() {
            *channel = (*channel).max(texel[c]);
        }
    }
    // A sixteenth of each channel's range, at least one step: pulling the
    // endpoints in makes the colours between them land on the block's
    // middle tones, which is usually worth the reach it costs.
    let pull = |top: u8, bottom: u8| -> (u8, u8) {
        let step = u8::try_from((u32::from(top) - u32::from(bottom)) / 16)
            .unwrap_or(u8::MAX)
            .max(1);
        (
            top.saturating_sub(step).max(bottom),
            bottom.saturating_add(step).min(top),
        )
    };
    let inner_hi: [u8; 3] = std::array::from_fn(|c| pull(hi[c], lo[c]).0);
    let inner_lo: [u8; 3] = std::array::from_fn(|c| pull(hi[c], lo[c]).1);
    let mut candidates = vec![(hi, lo), (inner_hi, inner_lo)];
    for inset in [0.0, 1.0 / 16.0] {
        if let Some(pair) = axis_endpoints(block, inset) {
            candidates.push(pair);
        }
    }
    let mut best = ([0_u16; 2], [0_u8; 16], u64::MAX);
    for (top, bottom) in candidates {
        // BC1 reads a pair whose first is not larger as the three-colour
        // mode, so order them the way the decoder will.
        let (first, second) = (rgb565_of(top), rgb565_of(bottom));
        let (c0, c1) = if first >= second {
            (first, second)
        } else {
            (second, first)
        };
        let entries = palette(c0, c1, four);
        let mut indices = [0_u8; 16];
        let mut total = 0_u64;
        for (texel, index) in block.chunks_exact(4).zip(indices.iter_mut()) {
            let mut nearest = (u64::MAX, 0_u8);
            for (at, colour) in entries.iter().enumerate() {
                let distance: u64 = (0..3)
                    .map(|c| {
                        let d = i32::from(texel[c]) - i32::from(colour[c]);
                        u64::try_from(d * d).unwrap_or(0)
                    })
                    .sum();
                if distance < nearest.0 {
                    nearest = (distance, u8::try_from(at).unwrap_or(0));
                }
            }
            *index = nearest.1;
            total += nearest.0;
        }
        if total < best.2 {
            best = ([c0, c1], indices, total);
        }
    }
    let mut out = [0_u8; 8];
    out[0..2].copy_from_slice(&best.0[0].to_le_bytes());
    out[2..4].copy_from_slice(&best.0[1].to_le_bytes());
    let mut packed = 0_u32;
    for (texel, index) in best.1.iter().enumerate() {
        packed |= u32::from(*index) << (2 * texel);
    }
    out[4..8].copy_from_slice(&packed.to_le_bytes());
    out
}

/// A BC3 block's alpha half: the block's lightest and darkest alpha as the
/// endpoints of the eight-value mode, and each texel's step between them.
fn encode_alpha(block: &[u8; 64]) -> [u8; 8] {
    let mut lo = u8::MAX;
    let mut hi = 0_u8;
    for texel in block.chunks_exact(4) {
        lo = lo.min(texel[3]);
        hi = hi.max(texel[3]);
    }
    let entries = alpha_palette(hi, lo);
    let mut packed = 0_u64;
    for (texel, pixels) in block.chunks_exact(4).enumerate() {
        let mut nearest = (u16::MAX, 0_u64);
        for (step, alpha) in entries.iter().enumerate() {
            let distance = u16::from(pixels[3].abs_diff(*alpha));
            if distance < nearest.0 {
                nearest = (distance, u64::try_from(step).unwrap_or(0));
            }
        }
        packed |= nearest.1 << (3 * texel);
    }
    let mut out = [0_u8; 8];
    out[0] = hi;
    out[1] = lo;
    out[2..8].copy_from_slice(&packed.to_le_bytes()[..6]);
    out
}

/// What a BC1 endpoint pair stands for: the two endpoint colours, then the
/// two mixed between them — or, in the three-colour mode `four` skips, one
/// mix and transparent black.
fn palette(c0: u16, c1: u16, four: bool) -> [[u8; 3]; 4] {
    let (a, b) = (rgb565(c0), rgb565(c1));
    let mix = |t: u32, u: u32| -> [u8; 3] {
        // (t*a + u*b) / (t + u), rounded.
        let channel = |x: u8, y: u8| {
            let (x, y) = (u32::from(x), u32::from(y));
            ((t * x + u * y + t.midpoint(u)) / (t + u))
                .try_into()
                .unwrap_or(0)
        };
        [
            channel(a[0], b[0]),
            channel(a[1], b[1]),
            channel(a[2], b[2]),
        ]
    };
    if four || c0 > c1 {
        [a, b, mix(2, 1), mix(1, 2)]
    } else {
        [a, b, mix(1, 1), [0, 0, 0]]
    }
}

/// A BC3 block's eight alpha steps: `a0`, `a1`, six interpolations between
/// them — or four and the hard 0 and 255 of the mode `a0 <= a1` selects.
fn alpha_palette(a0: u8, a1: u8) -> [u8; 8] {
    let (wide, narrow) = (u32::from(a0), u32::from(a1));
    let mut entries = [0_u8; 8];
    entries[0] = a0;
    entries[1] = a1;
    let lerp = |t: u32, u: u32| -> u8 {
        ((t * wide + u * narrow + t.midpoint(u)) / (t + u))
            .try_into()
            .unwrap_or(0)
    };
    if a0 > a1 {
        entries[2] = lerp(6, 1);
        entries[3] = lerp(5, 2);
        entries[4] = lerp(4, 3);
        entries[5] = lerp(3, 4);
        entries[6] = lerp(2, 5);
        entries[7] = lerp(1, 6);
    } else {
        entries[2] = lerp(4, 1);
        entries[3] = lerp(3, 2);
        entries[4] = lerp(2, 3);
        entries[5] = lerp(1, 4);
        entries[6] = 0;
        entries[7] = 255;
    }
    entries
}

/// A block's 4x4 colours: `bc1` honours the 3-colour-and-transparent mode
/// when `c0 <= c1`; BC3's colour block always interpolates four.
fn decode_colour(block: &[u8], four: bool) -> [[u8; 3]; 16] {
    let c0 = u16::from_le_bytes([block[0], block[1]]);
    let c1 = u16::from_le_bytes([block[2], block[3]]);
    let mut indices = 0_u32;
    for (i, byte) in block[4..8].iter().enumerate() {
        indices |= u32::from(*byte) << (8 * i);
    }
    let entries = palette(c0, c1, four);
    let mut out = [[0_u8; 3]; 16];
    for (texel, colour) in out.iter_mut().enumerate() {
        *colour = entries[((indices >> (2 * texel)) & 3) as usize];
    }
    out
}

/// A BC3 block's alpha: `a0, a1` and sixteen 3-bit indices.
fn decode_alpha(block: &[u8]) -> [u8; 16] {
    let mut indices = 0_u64;
    for (i, byte) in block[2..8].iter().enumerate() {
        indices |= u64::from(*byte) << (8 * i);
    }
    let entries = alpha_palette(block[0], block[1]);
    let mut out = [0_u8; 16];
    for (texel, alpha) in out.iter_mut().enumerate() {
        *alpha = entries[((indices >> (3 * texel)) & 7) as usize];
    }
    out
}

/// The nearest 16-bit RGB565 endpoint to an 8-bit colour.
fn rgb565_of(colour: [u8; 3]) -> u16 {
    (u16::from(colour[0] >> 3) << 11) | (u16::from(colour[1] >> 2) << 5) | u16::from(colour[2] >> 3)
}

/// A 16-bit RGB565 colour in 8-bit channels.
fn rgb565(value: u16) -> [u8; 3] {
    let r = u8::try_from((value >> 11) & 0x1F).unwrap_or(0);
    let g = u8::try_from((value >> 5) & 0x3F).unwrap_or(0);
    let b = u8::try_from(value & 0x1F).unwrap_or(0);
    [
        (r << 3) | (r >> 2),
        (g << 2) | (g >> 4),
        (b << 3) | (b >> 2),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(format: BlockFormat, width: u32, height: u32) -> CompressedImage {
        let levels = (0..mip_count(width, height))
            .map(|level| {
                let shift = level;
                format.level_bytes((width >> shift).max(1), (height >> shift).max(1))
            })
            .map(|bytes| vec![0_u8; bytes])
            .collect();
        CompressedImage {
            format,
            width,
            height,
            srgb: true,
            levels,
        }
    }

    #[test]
    fn levels_halve_and_never_reach_zero() {
        let image = image(BlockFormat::Bc1, 128, 64);
        assert_eq!(image.level_count(), 8);
        assert_eq!(image.level_size(0), (128, 64));
        assert_eq!(image.level_size(1), (64, 32));
        assert_eq!(image.level_size(7), (1, 1));
        assert!(image.is_consistent());
    }

    #[test]
    fn blocks_round_up_at_the_edges() {
        assert_eq!(BlockFormat::Bc1.level_bytes(1, 1), 8);
        assert_eq!(BlockFormat::Bc1.level_bytes(4, 4), 8);
        assert_eq!(BlockFormat::Bc1.level_bytes(5, 4), 16);
        assert_eq!(BlockFormat::Bc3.level_bytes(16, 8), 128);
        assert_eq!(BlockFormat::Bc1.bytes_per_row(5), 16);
        assert_eq!(BlockFormat::Etc2Rgb.level_bytes(1, 1), 8);
        assert_eq!(BlockFormat::Etc2Rgba.level_bytes(16, 8), 128);
        assert_eq!(BlockFormat::Etc2Rgba.bytes_per_row(5), 32);
        assert_eq!(BlockFormat::Bc3.family(), "bc");
        assert_eq!(BlockFormat::Etc2Rgb.family(), "etc2");
    }

    #[test]
    fn a_mip_chain_is_sized_level_by_level() {
        // 4x4 BC1: 8 + 8 (2x2, one block) + 8 (1x1, one block).
        let image = image(BlockFormat::Bc1, 4, 4);
        assert!(image.is_consistent());
        assert_eq!(image.gpu_bytes(), 8 * 3);
        assert_eq!(image.rgba_bytes(), (16 + 4 + 1) * 4);
        assert!(!CompressedImage {
            levels: Vec::new(),
            ..image.clone()
        }
        .is_consistent());
    }

    #[test]
    fn the_vulkan_numbers_name_the_formats() {
        for srgb in [false, true] {
            for format in BlockFormat::ALL {
                assert_eq!(
                    BlockFormat::from_vk(format.vk(srgb)),
                    Some((format, srgb)),
                    "{}",
                    format.name()
                );
            }
        }
        assert_eq!(BlockFormat::from_vk(131), Some((BlockFormat::Bc1, false)));
        assert_eq!(BlockFormat::from_vk(145), None); // BC7: not one of ours
        assert_eq!(BlockFormat::from_vk(0), None);
    }

    #[test]
    fn a_solid_single_colour_decodes_to_itself() {
        // BC1, both endpoints 0x800F (r = 16, g = 0, b = 15 in 565) and every
        // index 0: the whole block is that colour, 8-bit as 565 expands it.
        let block = [0x0F_u8, 0x80, 0x0F, 0x80, 0, 0, 0, 0];
        let pixels = BlockFormat::Bc1.decode(&block, 4, 4);
        assert_eq!(pixels.len(), 4 * 4 * 4);
        for px in pixels.chunks_exact(4) {
            assert_eq!(&px[..3], &[132, 0, 123]);
            assert_eq!(px[3], 255);
        }
    }

    #[test]
    fn a_bc3_alpha_block_decodes_its_endpoints() {
        // The alpha half comes first; the colour half is black here.
        let block = |alpha: [u8; 8]| {
            let mut all = [0_u8; 16];
            all[..8].copy_from_slice(&alpha);
            all
        };
        // a0 = a1 = 255: the six-value mode, where index 7 is 255.
        let opaque = block([255, 255, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        let pixels = BlockFormat::Bc3.decode(&opaque, 4, 4);
        assert!(pixels.chunks_exact(4).all(|px| px[3] == 255));
        // a0 = 255, a1 = 0: texel 0's index is 1 (a1, transparent) and the
        // fifteen after it are 0 (a0, opaque).
        let pixels = BlockFormat::Bc3.decode(&block([255, 0, 0x01, 0, 0, 0, 0, 0]), 4, 4);
        assert_eq!(pixels[3], 0, "alpha of the first texel");
        assert_eq!(pixels[7], 255, "alpha of the second");
    }

    #[test]
    fn an_etc2_block_decodes_the_mode_its_bits_name() {
        // Each block lands in a different mode of the format — the mode is
        // not a field but which of the deltas overflows — and the texels
        // below are what that mode stands for.
        // A block, and four of the texels it decodes to.
        type Case = (&'static [u8; 8], [(usize, [u8; 3]); 4]);
        let cases: [Case; 5] = [
            // Individual: two 4-bit base colours, one a half.
            (
                &[0x97, 0x4E, 0x6C, 0x61, 0x87, 0x5B, 0x21, 0xB9],
                [
                    (0, [111, 26, 60]),
                    (3, [166, 81, 115]),
                    (7, [195, 110, 144]),
                    (10, [117, 236, 202]),
                ],
            ),
            // Differential: a 5-bit base and a 3-bit delta.
            (
                &[0x31, 0x44, 0x71, 0x03, 0x38, 0x9E, 0x74, 0xE6],
                [
                    (0, [51, 68, 117]),
                    (3, [41, 58, 107]),
                    (8, [49, 25, 115]),
                    (13, [49, 25, 115]),
                ],
            ),
            // T: red's delta overflows, four colours across the block.
            (
                &[0x06, 0x1B, 0x15, 0xFB, 0xB5, 0x7F, 0x6B, 0x05],
                [
                    (0, [0, 53, 223]),
                    (1, [17, 85, 255]),
                    (6, [49, 117, 255]),
                    (13, [34, 17, 187]),
                ],
            ),
            // H: green's does, one colour a half.
            (
                &[0x1B, 0x06, 0xA1, 0x23, 0x55, 0xF7, 0x8F, 0xBA],
                [
                    (0, [79, 45, 79]),
                    (1, [57, 23, 57]),
                    (6, [40, 91, 74]),
                    (7, [62, 113, 96]),
                ],
            ),
            // Planar: blue's does, and there are no indices at all.
            (
                &[0x00, 0x00, 0x04, 0x02, 0x00, 0x05, 0x14, 0x28],
                [
                    (0, [0, 0, 0]),
                    (4, [41, 40, 41]),
                    (8, [81, 81, 81]),
                    (12, [122, 121, 122]),
                ],
            ),
        ];
        for (block, expected) in cases {
            let pixels = BlockFormat::Etc2Rgb.decode(block, 4, 4);
            for (texel, colour) in expected {
                let wanted = [colour[0], colour[1], colour[2], 255];
                assert_eq!(
                    &pixels[texel * 4..texel * 4 + 4],
                    wanted.as_slice(),
                    "{block:02X?} texel {texel}"
                );
            }
        }
    }

    #[test]
    fn an_eac_alpha_half_decodes_its_indices() {
        // Base 128, multiplier 1, table 0 — steps of 2, 5, ..., up to 14 — and
        // the sixteen 3-bit indices read from the block's last byte backwards.
        let block = [0x80, 0x10, 0, 0, 0, 0, 0x39, 0xE4];
        let pixels = BlockFormat::Etc2Rgba.decode(
            &[0x80, 0x10, 0, 0, 0, 0, 0x39, 0xE4, 0, 0, 0, 0, 0, 0, 0, 0],
            4,
            4,
        );
        let alphas: Vec<u8> = pixels.chunks_exact(4).map(|px| px[3]).collect();
        assert_eq!(
            alphas,
            [125, 125, 125, 130, 125, 125, 125, 142, 125, 125, 125, 130, 125, 125, 113, 130]
        );
        // The same eight bytes through the format's own decoder.
        assert_eq!(
            super::etc2::decode_alpha(&block),
            [125, 125, 125, 130, 125, 125, 125, 142, 125, 125, 125, 130, 125, 125, 113, 130]
        );
    }

    #[test]
    fn etc2_encoding_keeps_a_solid_colour() {
        let rgba: Vec<u8> = (0..16).flat_map(|_| [132_u8, 0, 123, 255]).collect();
        for format in [BlockFormat::Etc2Rgb, BlockFormat::Etc2Rgba] {
            let image = encode(format, 4, 4, true, &rgba);
            assert!(image.is_consistent(), "{format:?}");
            for px in image.pixels().chunks_exact(4) {
                for (got, want) in px[..3].iter().zip([132_u8, 0, 123]) {
                    assert!(got.abs_diff(want) <= 4, "{format:?}: {px:?}");
                }
                assert_eq!(px[3], 255, "{format:?}");
            }
        }
    }

    #[test]
    fn etc2_encoding_a_gradient_stays_within_a_step_of_it() {
        let (mean, worst) = gradient_error(BlockFormat::Etc2Rgb, |x, y| {
            let byte = |value: u32| u8::try_from(value % 256).unwrap_or(0);
            [
                byte(x * 8 + y * 4),
                byte(x * 3 + y * 11),
                byte(x * 7 + y * 2),
                255,
            ]
        });
        assert!(mean <= 8, "mean channel error {mean}");
        assert!(worst <= 40, "worst channel error {worst}");
    }

    #[test]
    fn etc2_keeps_the_alpha_it_was_given() {
        // Four alphas a block apart, with a colour the block keeps.
        let alphas = [0_u8, 85, 170, 255];
        let rgba: Vec<u8> = (0..16)
            .flat_map(|texel| [40_u8, 80, 120, alphas[texel % 4]])
            .collect();
        let image = encode(BlockFormat::Etc2Rgba, 4, 4, false, &rgba);
        let back = image.pixels();
        for (texel, (source, decoded)) in rgba.chunks_exact(4).zip(back.chunks_exact(4)).enumerate()
        {
            assert!(
                source[3].abs_diff(decoded[3]) <= 8,
                "texel {texel}: alpha {} became {}",
                source[3],
                decoded[3]
            );
            assert!(
                (0..3).all(|c| source[c].abs_diff(decoded[c]) <= 8),
                "texel {texel}: colour {source:?} became {decoded:?}"
            );
        }
    }

    #[test]
    fn a_short_level_is_a_panic_not_a_stale_read() {
        let block = [0_u8; 4];
        let panicked = std::panic::catch_unwind(|| BlockFormat::Bc3.decode(&block, 4, 4));
        assert!(panicked.is_err());
    }

    #[test]
    fn the_pixels_of_a_compressed_image_are_its_largest_level() {
        let mut image = image(BlockFormat::Bc1, 4, 4);
        image.levels[0] = vec![0x0F, 0x80, 0x0F, 0x80, 0, 0, 0, 0];
        let pixels = image.pixels();
        assert_eq!(pixels.len(), 64);
        assert_eq!(&pixels[..4], &[132, 0, 123, 255]);
    }

    #[test]
    fn downsampling_averages_and_handles_odd_sizes() {
        // 2x1: black and white average to grey in a 1x1 level.
        let src = [0, 0, 0, 255, 255, 255, 255, 255];
        let (out, w, h) = downsample(&src, 2, 1);
        assert_eq!((w, h), (1, 1));
        assert_eq!(out, [128, 128, 128, 255]);
        // 3x3 shrinks to 1x1 without reading out of bounds.
        let (out, w, h) = downsample(&[7; 36], 3, 3);
        assert_eq!((w, h, out), (1, 1, vec![7; 4]));
    }

    #[test]
    fn encoding_a_solid_colour_keeps_it() {
        // 132 and 123 are exact in RGB565, so nothing is lost.
        let rgba: Vec<u8> = (0..16).flat_map(|_| [132_u8, 0, 123, 255]).collect();
        let image = encode(BlockFormat::Bc1, 4, 4, true, &rgba);
        // 4x4, 2x2, 1x1.
        assert_eq!(image.levels.len(), 3);
        for px in image.pixels().chunks_exact(4) {
            assert_eq!(&px[..3], &[132, 0, 123]);
            assert_eq!(px[3], 255);
        }
    }

    /// Encodes a 16x16 pattern in `format` and returns the mean and worst
    /// channel error between the source and the decoded largest level.
    fn gradient_error(format: BlockFormat, colour: impl Fn(u32, u32) -> [u8; 4]) -> (u32, u32) {
        let (w, h) = (16_u32, 16_u32);
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&colour(x, y));
            }
        }
        let image = encode(format, w, h, true, &rgba);
        let back = image.pixels();
        let mut total = 0_u32;
        let mut worst = 0_u32;
        for (source, decoded) in rgba.chunks_exact(4).zip(back.chunks_exact(4)) {
            for c in 0..3 {
                let error = u32::from(source[c].abs_diff(decoded[c]));
                total += error;
                worst = worst.max(error);
            }
        }
        (total / (w * h * 3), worst)
    }

    #[test]
    fn encoding_a_gradient_stays_within_a_step_of_it() {
        // Channels that vary at different rates, the way a photograph's do.
        let (mean, worst) = gradient_error(BlockFormat::Bc1, |x, y| {
            let byte = |value: u32| u8::try_from(value % 256).unwrap_or(0);
            [
                byte(x * 8 + y * 4),
                byte(x * 3 + y * 11),
                byte(x * 7 + y * 2),
                255,
            ]
        });
        assert!(mean <= 8, "mean channel error {mean}");
        assert!(worst <= 32, "worst channel error {worst}");
    }

    #[test]
    fn a_gradient_across_two_channels_finds_its_axis() {
        // Red falls as green rises: the spread is square to every channel,
        // so a box around the block's channels gets the axis wrong.
        let (mean, worst) = gradient_error(BlockFormat::Bc1, |x, _| {
            let up = u8::try_from(x * 16).unwrap_or(0);
            [up, 255 - up, 128, 255]
        });
        assert!(mean <= 5, "mean channel error {mean}");
        assert!(worst <= 12, "worst channel error {worst}");
    }

    #[test]
    fn encoding_keeps_the_alpha_it_was_given() {
        // Four alphas a block apart, with a colour that survives 565.
        let alphas = [0_u8, 85, 170, 255];
        let rgba: Vec<u8> = (0..16)
            .flat_map(|texel| [40_u8, 80, 120, alphas[texel % 4]])
            .collect();
        let image = encode(BlockFormat::Bc3, 4, 4, false, &rgba);
        // BC3 stores the alpha half of a block first: a0 = 255, a1 = 0 here.
        assert_eq!(&image.levels[0][..2], &[255, 0]);
        let back = image.pixels();
        for (texel, (source, decoded)) in rgba.chunks_exact(4).zip(back.chunks_exact(4)).enumerate()
        {
            assert!(
                source[3].abs_diff(decoded[3]) <= 16,
                "texel {texel}: alpha {} became {}",
                source[3],
                decoded[3]
            );
            assert!(
                (0..3).all(|c| source[c].abs_diff(decoded[c]) <= 24),
                "texel {texel}: colour {source:?} became {decoded:?}"
            );
        }
        assert_eq!(back[3], 0, "a fully transparent texel");
        assert_eq!(back[15], 255, "a fully opaque one");
    }

    #[test]
    fn the_mip_chain_ends_in_one_block() {
        for format in BlockFormat::ALL {
            let image = encode(format, 8, 8, true, &[200_u8; 8 * 8 * 4]);
            assert_eq!(image.level_count(), mip_count(8, 8));
            assert!(image.is_consistent(), "{format:?}");
            let last = image.levels.last().unwrap();
            assert_eq!(last.len(), format.level_bytes(1, 1));
        }
    }

    #[test]
    fn a_two_by_two_image_encodes_both_levels() {
        let rgba: Vec<u8> = (0..4).flat_map(|_| [132_u8, 0, 123, 255]).collect();
        let image = encode(BlockFormat::Bc1, 2, 2, false, &rgba);
        // 2x2 then 1x1, one block each.
        assert_eq!(image.levels.len(), 2);
        assert_eq!(image.levels[0].len(), 8);
        assert_eq!(image.levels[1].len(), 8);
        assert_eq!(image.pixels().len(), 4 * 4);
        assert_eq!(&image.pixels()[..4], &[132, 0, 123, 255]);
    }

    #[test]
    fn encoding_a_buffer_of_the_wrong_length_is_a_panic() {
        let panicked = std::panic::catch_unwind(|| encode(BlockFormat::Bc1, 4, 4, true, &[0; 60]));
        assert!(panicked.is_err());
    }
}
