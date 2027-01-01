//! ETC2 blocks: the two-base-colour formats WebGL2 and Android sample.
//!
//! An [`super::BlockFormat::Etc2Rgb`] block is eight bytes like BC1's and an
//! [`super::BlockFormat::Etc2Rgba`] block sixteen like BC3's, but the model
//! inside is a different one: two base colours — four bits a channel each in
//! the *individual* mode, five bits plus a three-bit delta in the
//! *differential* one — each moved by a step out of a small table of modifier
//! magnitudes, plus ETC2's own extra modes: *T* and *H*, which put four
//! colours across the block, and *planar*, which puts three control points on
//! a plane and has no indices at all.
//!
//! The mode is not a field. A differential block whose delta would push a base
//! colour out of its five-bit range is not differential at all: overflow in
//! red means *T*, in green *H*, in blue *planar*. An encoder therefore says
//! "planar" by setting the block's spare bits so that blue overflows while red
//! and green stay in range. [`decode_colour`] reads all five modes;
//! [`encode_colour`] writes individual, differential and planar and keeps
//! whichever decodes back closest to the texels.
//!
//! ETC2 RGBA keeps its alpha in an EAC half before the colours, the way BC3
//! keeps its alpha before its colour: an 8-bit base, a 4-bit multiplier, one
//! of sixteen step tables, and sixteen three-bit indices.

/// The texel each bit of the sixteen pixel indices belongs to, row-major:
/// bit `i` of the index stream is texel `INDEX_ORDER[i]`, which walks the
/// block column by column rather than row by row.
const INDEX_ORDER: [usize; 16] = [0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15];

/// How far a modifier moves a subblock's base colour: the small and the large
/// step of each of the eight tables.
const MODIFIERS: [[i32; 2]; 8] = [
    [2, 8],
    [5, 17],
    [9, 29],
    [13, 42],
    [18, 60],
    [24, 80],
    [33, 106],
    [47, 183],
];

/// Which subblock each texel belongs to, for the horizontal (top and bottom
/// halves) and the vertical (left and right halves) split.
const SUBBLOCKS: [[u8; 16]; 2] = [
    [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1],
    [0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1],
];

/// The four distances the T and H modes put their colours at.
const DISTANCES: [i32; 8] = [3, 6, 11, 16, 23, 32, 41, 64];

/// EAC alpha's sixteen tables of eight steps, in units of the multiplier.
const ALPHA_STEPS: [[i32; 8]; 16] = [
    [-3, -6, -9, -15, 2, 5, 8, 14],
    [-3, -7, -10, -13, 2, 6, 9, 12],
    [-2, -5, -8, -13, 1, 4, 7, 12],
    [-2, -4, -6, -13, 1, 3, 5, 12],
    [-3, -6, -8, -12, 2, 5, 7, 11],
    [-3, -7, -9, -11, 2, 6, 8, 10],
    [-4, -7, -8, -11, 3, 6, 7, 10],
    [-3, -5, -8, -11, 2, 4, 7, 10],
    [-2, -6, -8, -10, 1, 5, 7, 9],
    [-2, -5, -8, -10, 1, 4, 7, 9],
    [-2, -4, -8, -10, 1, 3, 7, 9],
    [-2, -5, -7, -10, 1, 4, 6, 9],
    [-3, -4, -7, -10, 2, 3, 6, 9],
    [-1, -2, -3, -10, 0, 1, 2, 9],
    [-4, -6, -8, -9, 3, 5, 7, 8],
    [-3, -5, -7, -9, 2, 4, 6, 8],
];

/// One channel of a differential block: the five-bit base colour, scaled up to
/// eight bits, and the signed three-bit delta to the other subblock.
#[derive(Clone, Copy)]
struct Base {
    /// The base colour's channel, its top five bits shifted up to eight.
    start: i32,
    /// How far the other subblock's channel is from it, also scaled.
    step: i32,
}

impl Base {
    /// The base and the delta the byte holds: its top five bits and its low
    /// three.
    fn of(byte: u8) -> Self {
        let wide = i32::from(byte) << 3;
        Self {
            start: i32::from(byte & 0xF8),
            step: (wide & 0x18) - (wide & 0x20),
        }
    }

    /// Whether the base and its delta stay inside the channel's range — which
    /// is what makes a block differential rather than T, H or planar.
    fn fits(self) -> bool {
        (0..=255).contains(&(self.start + self.step))
    }

    /// The base as an eight-bit channel value.
    fn lower(self) -> u8 {
        expand(u8::try_from(self.start >> 3).unwrap_or(0))
    }

    /// The base with the delta added, as an eight-bit channel value.
    fn upper(self) -> u8 {
        expand(u8::try_from((self.start + self.step) >> 3).unwrap_or(0))
    }
}

/// A 0..255 clamp that keeps the decoder's arithmetic honest.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped first
fn byte(value: i32) -> u8 {
    value.clamp(0, 255) as u8
}

/// The low eight bits of a bit-fiddling expression.
#[allow(clippy::cast_possible_truncation)] // masked first
fn narrow(value: u32) -> u8 {
    (value & 0xFF) as u8
}

/// A colour with `step` added to every channel, clamped.
fn shifted(colour: [u8; 3], step: i32) -> [u8; 3] {
    colour.map(|channel| byte(i32::from(channel) + step))
}

/// The five-bit value of a differential block's byte, as eight bits.
fn expand(value: u8) -> u8 {
    (value << 3) | (value >> 2)
}

/// The squared colour distance between a block texel and a palette colour.
fn colour_error(texel: [u8; 4], colour: [u8; 3]) -> u64 {
    (0..3)
        .map(|channel| {
            let difference = i32::from(texel[channel]) - i32::from(colour[channel]);
            u64::try_from(difference * difference).unwrap_or(0)
        })
        .sum()
}

/// Decodes a block's sixteen colours, row by row.
#[must_use]
pub(super) fn decode_colour(block: &[u8]) -> [[u8; 3]; 16] {
    // The index stream: the low sixteen bits pick the step, the high ones the
    // sign it goes in.
    let low = (u16::from(block[6]) << 8) | u16::from(block[7]);
    let high = (u16::from(block[4]) << 8) | u16::from(block[5]);
    let flags = block[3];
    if flags & 2 == 0 {
        return decode_individual(block, flags, low, high);
    }
    let (red, green, blue) = (Base::of(block[0]), Base::of(block[1]), Base::of(block[2]));
    if !red.fits() {
        return decode_t(block, low, high);
    }
    if !green.fits() {
        return decode_h(block, low, high);
    }
    if !blue.fits() {
        return decode_planar(block);
    }
    let bases = [
        [red.lower(), green.lower(), blue.lower()],
        [red.upper(), green.upper(), blue.upper()],
    ];
    stepped(bases, flags, low, high)
}

/// The individual mode: a four-bit base colour for each subblock.
fn decode_individual(block: &[u8], flags: u8, low: u16, high: u16) -> [[u8; 3]; 16] {
    let nibble = |channel: u8, top: bool| -> u8 {
        let value = if top { channel >> 4 } else { channel & 0x0F };
        (value << 4) | value
    };
    let bases = [
        [
            nibble(block[0], true),
            nibble(block[1], true),
            nibble(block[2], true),
        ],
        [
            nibble(block[0], false),
            nibble(block[1], false),
            nibble(block[2], false),
        ],
    ];
    stepped(bases, flags, low, high)
}

/// A subblock base plus each texel's table step: what the individual and
/// differential modes both decode to.
fn stepped(bases: [[u8; 3]; 2], flags: u8, mut low: u16, mut high: u16) -> [[u8; 3]; 16] {
    let codes = [usize::from(flags >> 5), usize::from((flags >> 2) & 7)];
    let split = SUBBLOCKS[usize::from(flags & 1)];
    let mut out = [[0_u8; 3]; 16];
    for (index, texel) in INDEX_ORDER.into_iter().enumerate() {
        let sub = usize::from(split[index]);
        let step = MODIFIERS[codes[sub]][usize::from(low & 1)];
        out[texel] = shifted(bases[sub], if high & 1 == 1 { -step } else { step });
        low >>= 1;
        high >>= 1;
    }
    out
}

/// The T mode: two colours the block shares, each with a step either side of
/// it, and two bits an index.
fn decode_t(block: &[u8], low: u16, high: u16) -> [[u8; 3]; 16] {
    let (first, second) = (u32::from(block[0]), u32::from(block[1]));
    let (third, fourth) = (u32::from(block[2]), u32::from(block[3]));
    let colour = [
        narrow((first << 3 & 0xC0) | (first << 4 & 0x30) | (first >> 1 & 0x0C) | (first & 3)),
        narrow((second & 0xF0) | (second >> 4)),
        narrow((second & 0x0F) | (second << 4)),
    ];
    let other = [
        narrow((third & 0xF0) | (third >> 4)),
        narrow((third & 0x0F) | (third << 4)),
        narrow((fourth & 0xF0) | (fourth >> 4)),
    ];
    let distance = DISTANCES[usize::from(((block[3] >> 1) & 6) | (block[3] & 1))];
    let entries = [
        colour,
        shifted(other, distance),
        other,
        shifted(other, -distance),
    ];
    two_bit_indices(entries, low, high)
}

/// The H mode: each half of the block gets its own colour and a step either
/// side of it, four colours over the sixteen texels.
fn decode_h(block: &[u8], low: u16, high: u16) -> [[u8; 3]; 16] {
    let (first, second) = (u32::from(block[0]), u32::from(block[1]));
    let (third, fourth) = (u32::from(block[2]), u32::from(block[3]));
    let mut near = [
        narrow((first << 1 & 0xF0) | (first >> 3 & 0x0F)),
        narrow((first << 5 & 0xE0) | (second & 0x10)),
        narrow((second & 8) | (second << 1 & 6) | (third >> 7)),
    ];
    near[1] |= near[1] >> 4;
    near[2] |= near[2] << 4;
    let mut far = [
        narrow((third << 1 & 0xF0) | (third >> 3 & 0x0F)),
        narrow((third << 5 & 0xE0) | (fourth >> 3 & 0x10)),
        narrow((fourth << 1 & 0xF0) | (fourth >> 3 & 0x0F)),
    ];
    far[1] |= far[1] >> 4;
    // Which pair of distances the block uses: the larger colour decides.
    let mut which = usize::from((block[3] & 4) | ((block[3] << 1) & 2));
    let brighter = near[0] > far[0]
        || (near[0] == far[0] && (near[1] > far[1] || (near[1] == far[1] && near[2] >= far[2])));
    if brighter {
        which += 1;
    }
    let distance = DISTANCES[which];
    let entries = [
        shifted(near, distance),
        shifted(near, -distance),
        shifted(far, distance),
        shifted(far, -distance),
    ];
    two_bit_indices(entries, low, high)
}

/// The two bits an index T and H modes read: one from each half of the stream,
/// the sign lane's shifted up so its lowest bit lands in bit 1.
fn two_bit_indices(entries: [[u8; 3]; 4], low: u16, high: u16) -> [[u8; 3]; 16] {
    let (mut low, mut high) = (u32::from(low), u32::from(high) << 1);
    let mut out = [[0_u8; 3]; 16];
    for texel in INDEX_ORDER {
        out[texel] = entries[usize::try_from((high & 2) | (low & 1)).unwrap_or(0)];
        low >>= 1;
        high >>= 1;
    }
    out
}

/// The planar mode: three control points — one corner, and where the colour
/// reaches at the far ends of the block's two axes — with no indices at all.
fn decode_planar(block: &[u8]) -> [[u8; 3]; 16] {
    let wide = |at: usize| u32::from(block[at]);
    // Red and blue carry six bits, green seven; the blue fields also repeat
    // their low bits into the two below, the way a six-bit value expands.
    let plain = |value: u32| i32::from(narrow(value));
    let repeated = |value: u32| {
        let value = narrow(value);
        i32::from(value | (value >> 6))
    };
    let blue = wide(2) << 2 & 0x60 | wide(2) << 3 & 0x18 | wide(3) >> 5 & 4;
    let origin = [
        plain(wide(0) << 1 & 0xFC | wide(0) >> 5 & 3),
        plain(wide(0) << 7 & 0x80 | wide(1) & 0x7E | wide(0) & 1),
        repeated(wide(1) << 7 & 0x80 | blue),
    ];
    let along = [
        plain(wide(3) << 1 & 0xF8 | wide(3) << 2 & 4 | wide(3) >> 5 & 3),
        plain(wide(4) & 0xFE | wide(4) >> 7),
        repeated(wide(4) << 7 & 0x80 | wide(5) >> 1 & 0x7C),
    ];
    let down = [
        plain(wide(5) << 5 & 0xE0 | wide(6) >> 3 & 0x1C | wide(5) >> 1 & 3),
        plain(wide(6) << 3 & 0xF8 | wide(7) >> 5 & 6 | wide(6) >> 4 & 1),
        plain(wide(7) << 2 | wide(7) >> 4 & 3),
    ];
    let control = [origin, along, down];
    let mut out = [[0_u8; 3]; 16];
    for row in 0..4_i32 {
        for column in 0..4_i32 {
            let texel = usize::try_from(row * 4 + column).unwrap_or(0);
            out[texel] = std::array::from_fn(|channel| {
                let value = column * (control[1][channel] - control[0][channel])
                    + row * (control[2][channel] - control[0][channel])
                    + 4 * control[0][channel]
                    + 2;
                byte(value >> 2)
            });
        }
    }
    out
}

/// Both halves of an ETC2 RGBA block: the EAC alpha half first, then the
/// colours.
#[must_use]
pub(super) fn decode(block: &[u8]) -> ([[u8; 3]; 16], [u8; 16]) {
    (decode_colour(&block[8..]), decode_alpha(&block[..8]))
}

/// Decodes an EAC alpha half: a base, a multiplier, a step table and sixteen
/// three-bit indices.
#[must_use]
pub(super) fn decode_alpha(block: &[u8]) -> [u8; 16] {
    let base = i32::from(block[0]);
    let multiplier = i32::from(block[1] >> 4);
    let steps = ALPHA_STEPS[usize::from(block[1] & 0x0F)];
    // The indices are one 48-bit stream read from the block's last byte
    // backwards, least significant bit first; index `i` of the sixteen belongs
    // to the texel that far from the end of the write order.
    let mut stream = 0_u64;
    for (at, raw) in block[2..8].iter().rev().enumerate() {
        stream |= u64::from(*raw) << (8 * at);
    }
    let mut out = [0_u8; 16];
    for (index, texel) in INDEX_ORDER.into_iter().rev().enumerate() {
        let step = steps[usize::try_from((stream >> (3 * index)) & 7).unwrap_or(0)];
        out[texel] = byte(base + multiplier * step);
    }
    out
}

/// One texel of a block: the four bytes it was given, in `x + 4y` order.
fn texel(block: &[u8; 64], at: usize) -> [u8; 4] {
    [
        block[at * 4],
        block[at * 4 + 1],
        block[at * 4 + 2],
        block[at * 4 + 3],
    ]
}

/// The mean colour of one subblock, rounded to whole channels.
fn subblock_mean(block: &[u8; 64], split: [u8; 16], sub: u8) -> [i32; 3] {
    let mut total = [0_i32; 3];
    let mut count = 0_i32;
    for (at, member) in split.into_iter().enumerate() {
        if member == sub {
            let colour = texel(block, at);
            for (sum, channel) in total.iter_mut().zip(colour) {
                *sum += i32::from(channel);
            }
            count += 1;
        }
    }
    let count = count.max(1);
    total.map(|value| (value + count / 2) / count)
}

/// The table and per-texel index bits that fit one subblock's texels closest
/// around `base`: the smallest squared error over the eight tables.
fn best_table(block: &[u8; 64], split: [u8; 16], sub: u8, base: [u8; 3]) -> (u64, u8, [u8; 16]) {
    let mut best = (u64::MAX, 0_u8, [0_u8; 16]);
    for (code, table) in MODIFIERS.iter().enumerate() {
        let mut indices = [0_u8; 16];
        let mut total = 0_u64;
        for (at, member) in split.into_iter().enumerate() {
            if member != sub {
                continue;
            }
            let colour = texel(block, at);
            let mut pick = (u64::MAX, 0_u8);
            for sign in [false, true] {
                for large in [false, true] {
                    let step = table[usize::from(large)];
                    let step = if sign { -step } else { step };
                    let error = colour_error(colour, shifted(base, step));
                    if error < pick.0 {
                        pick = (error, u8::from(sign) << 1 | u8::from(large));
                    }
                }
            }
            total += pick.0;
            indices[at] = pick.1;
        }
        if total < best.0 {
            best = (total, u8::try_from(code).unwrap_or(0), indices);
        }
    }
    best
}

/// The block a mode's base colours and indices pack into: the colour bytes,
/// the table codes, the mode, the split, and the index stream.
fn assemble(
    bases: [u32; 3],
    codes: [u8; 2],
    indices: [u8; 16],
    flip: u8,
    differential: bool,
) -> [u8; 8] {
    let mut out = [0_u8; 8];
    let bytes: [u8; 3] =
        std::array::from_fn(|channel| u8::try_from(bases[channel] & 0xFF).unwrap_or(0));
    out[..3].copy_from_slice(&bytes);
    let mode = if differential { 2 } else { 0 };
    out[3] = (codes[0] << 5) | (codes[1] << 2) | mode | flip;
    let (mut low, mut high) = (0_u16, 0_u16);
    for (index, texel) in INDEX_ORDER.into_iter().enumerate() {
        let bits = indices[texel];
        if bits & 1 == 1 {
            low |= 1 << index;
        }
        if bits & 2 == 2 {
            high |= 1 << index;
        }
    }
    out[4..6].copy_from_slice(&high.to_be_bytes());
    out[6..8].copy_from_slice(&low.to_be_bytes());
    out
}

/// Individual mode: a four-bit base colour a subblock.
fn individual(block: &[u8; 64], flip: u8) -> [u8; 8] {
    let split = SUBBLOCKS[usize::from(flip)];
    let mut bases = [0_u32; 3];
    let mut codes = [0_u8; 2];
    let mut indices = [0_u8; 16];
    for sub in 0..2_u8 {
        let centre = subblock_mean(block, split, sub);
        let nibble = centre.map(|value| (value * 15 + 127) / 255);
        let base: [u8; 3] =
            std::array::from_fn(|channel| u8::try_from(nibble[channel] * 17).unwrap_or(0));
        let (_, code, picks) = best_table(block, split, sub, base);
        codes[usize::from(sub)] = code;
        for (at, pick) in picks.iter().enumerate() {
            if split[at] == sub {
                indices[at] = *pick;
            }
        }
        let shift = if sub == 0 { 4 } else { 0 };
        bases = std::array::from_fn(|channel| {
            bases[channel] | (u32::try_from(nibble[channel]).unwrap_or(0) << shift)
        });
    }
    assemble(bases, codes, indices, flip, false)
}

/// The five-bit base and three-bit delta of one channel's two subblocks, or
/// `None` when they are too far apart for the delta to reach.
fn fit_channel(first: i32, second: i32) -> Option<(i32, i32)> {
    let mut base = (first * 31 + 127) / 255;
    let other = (second * 31 + 127) / 255;
    let mut step = other - base;
    if !(-4..=3).contains(&step) {
        // Slide the base so the delta fits, keeping the other subblock exact.
        step = step.clamp(-4, 3);
        base = (other - step).clamp(0, 31);
        step = other - base;
        if !(-4..=3).contains(&step) {
            return None;
        }
    }
    Some((base, step))
}

/// Differential mode: one five-bit base colour plus the deltas to the other
/// half — `None` when a channel's halves are too far apart for a three-bit
/// delta.
fn differential(block: &[u8; 64], flip: u8) -> Option<[u8; 8]> {
    let split = SUBBLOCKS[usize::from(flip)];
    let first = subblock_mean(block, split, 0);
    let second = subblock_mean(block, split, 1);
    let mut fitted = [(0_i32, 0_i32); 3];
    for (at, (near, far)) in first.iter().zip(second).enumerate() {
        fitted[at] = fit_channel(*near, far)?;
    }
    let base: [i32; 3] = std::array::from_fn(|channel| fitted[channel].0);
    let deltas: [i32; 3] = std::array::from_fn(|channel| fitted[channel].1);
    let bases = [
        base.map(|value| expand(u8::try_from(value).unwrap_or(0))),
        std::array::from_fn(|channel| {
            expand(u8::try_from(base[channel] + deltas[channel]).unwrap_or(0))
        }),
    ];
    let mut codes = [0_u8; 2];
    let mut indices = [0_u8; 16];
    for sub in 0..2_u8 {
        let (_, code, picks) = best_table(block, split, sub, bases[usize::from(sub)]);
        codes[usize::from(sub)] = code;
        for (at, pick) in picks.iter().enumerate() {
            if split[at] == sub {
                indices[at] = *pick;
            }
        }
    }
    let fields: [u32; 3] = std::array::from_fn(|channel| {
        let bits = u32::try_from(deltas[channel] & 0x7).unwrap_or(0);
        u32::try_from(base[channel]).unwrap_or(0) << 3 | bits
    });
    Some(assemble(fields, codes, indices, flip, true))
}

/// The block's colours as a plane: a least-squares fit of each channel over
/// the block, read at the origin and at the far ends of both axes.
fn planar(block: &[u8; 64]) -> [i32; 9] {
    let mut mean = [0.0_f32; 3];
    for at in 0..16 {
        let colour = texel(block, at);
        mean = std::array::from_fn(|channel| mean[channel] + f32::from(colour[channel]));
    }
    let mean = mean.map(|total| total / 16.0);
    // x and y centred on the block, so the fit is two dot products over
    // 2.25 + 0.25 + 0.25 + 2.25 a row and column.
    let zero = [0.0_f32; 3];
    let (mut across, mut down) = (zero, zero);
    for at in 0..16 {
        let colour = texel(block, at);
        let x = f32::from(u8::try_from(at % 4).unwrap_or(0)) - 1.5;
        let y = f32::from(u8::try_from(at / 4).unwrap_or(0)) - 1.5;
        let spread: [f32; 3] =
            std::array::from_fn(|channel| f32::from(colour[channel]) - mean[channel]);
        across = std::array::from_fn(|channel| across[channel] + x * spread[channel]);
        down = std::array::from_fn(|channel| down[channel] + y * spread[channel]);
    }
    let across = across.map(|total| total / 20.0);
    let down = down.map(|total| total / 20.0);
    // The corners of the plane the decoder reads: the origin, and the two far
    // ends of the axes four texels away.
    let points: [[f32; 3]; 3] = [
        std::array::from_fn(|channel| mean[channel] - 1.5 * across[channel] - 1.5 * down[channel]),
        std::array::from_fn(|channel| mean[channel] + 2.5 * across[channel] - 1.5 * down[channel]),
        std::array::from_fn(|channel| mean[channel] - 1.5 * across[channel] + 2.5 * down[channel]),
    ];
    let mut fields = [0_i32; 9];
    for (at, point) in points.into_iter().enumerate() {
        for (channel, value) in point.into_iter().enumerate() {
            fields[at * 3 + channel] = quantize(value, channel == 1);
        }
    }
    fields
}

/// A plane control point in its field's precision: six bits for red and blue,
/// seven for green.
fn quantize(value: f32, seven: bool) -> i32 {
    let (scale, limit) = if seven { (2.0, 127) } else { (4.0, 63) };
    #[allow(clippy::cast_possible_truncation)] // rounded into a small range
    let stepped = (value / scale).round() as i32;
    stepped.clamp(0, limit)
}

/// Whether a byte's five-bit base and three-bit delta stay in range, which is
/// what keeps a block differential rather than T, H or planar.
fn delta_ok(byte: u8, top: bool) -> bool {
    let spare = if top { 0x80 } else { 0 };
    let base = i32::from(byte & 0x7F | spare);
    (0..=255).contains(&(base + Base::of(byte).step))
}

/// The three control points packed into a block, with the spare bits set so
/// that the decoder reads it as planar rather than differential.
fn pack_planar(fields: [i32; 9]) -> Option<[u8; 8]> {
    let mut out = [0_u8; 8];
    let bit = |value: i32, index: i32| value >> index & 1 == 1;
    let mut put = |at: usize, shift: i32, set: bool| {
        if set {
            out[at] |= 1 << shift;
        }
    };
    // The origin: red's six bits in the first byte's 6..1, green's top bit in
    // its 0 and the rest in the second byte's 6..1, blue's five spread over
    // both and the third.
    for index in 0..6 {
        put(0, 1 + index, bit(fields[0], index));
    }
    put(0, 0, bit(fields[1], 6));
    for index in 0..6 {
        put(1, 1 + index, bit(fields[1], index));
    }
    let blue_spread = [
        (1_usize, 0_i32, 5),
        (2, 4, 4),
        (2, 3, 3),
        (2, 1, 2),
        (2, 0, 1),
        (3, 7, 0),
    ];
    for (at, shift, index) in blue_spread {
        put(at, shift, bit(fields[2], index));
    }
    // Across: red's five bits in the fourth byte, its lowest in that byte's
    // bit 0; green's seven in the fifth byte's 7..1; blue's top bit in the
    // fifth and the rest of the sixth's 7..3.
    for index in 0..5 {
        put(3, 6 - index, bit(fields[3], 5 - index));
    }
    put(3, 0, bit(fields[3], 0));
    for index in 0..7 {
        put(4, 1 + index, bit(fields[4], index));
    }
    put(4, 0, bit(fields[5], 5));
    for index in 0..5 {
        put(5, 7 - index, bit(fields[5], 4 - index));
    }
    // Down: red's six bits across the sixth and seventh, green's seven in the
    // seventh's 4..0 and the eighth's 7..6, blue's six in the eighth's 5..0.
    let red_down = [(5_usize, 2_i32, 5), (5, 1, 4), (5, 0, 3)];
    for (at, shift, index) in red_down {
        put(at, shift, bit(fields[6], index));
    }
    for index in 0..3 {
        put(6, 7 - index, bit(fields[6], 2 - index));
    }
    for index in 0..5 {
        put(6, 4 - index, bit(fields[7], 6 - index));
    }
    put(7, 7, bit(fields[7], 1));
    put(7, 6, bit(fields[7], 0));
    for index in 0..6 {
        put(7, index, bit(fields[8], index));
    }
    // Planar is the differential mode with an out-of-range delta: the diff bit
    // says so, and the spare bits force the overflow into blue.
    out[3] |= 2;
    for byte in &mut out[..2] {
        if delta_ok(*byte, false) {
            continue;
        }
        *byte |= 0x80;
        if delta_ok(*byte, true) {
            continue;
        }
        return None;
    }
    for high in 0..8_u8 {
        for sign in [0_u8, 4] {
            let trial = (out[2] & 0x1B) | (high << 5) | sign;
            let base = i32::from(trial & 0xF8);
            if !(0..=255).contains(&(base + Base::of(trial).step)) {
                out[2] = trial;
                return Some(out);
            }
        }
    }
    None
}

/// The squared colour error of `candidate` against the block's texels.
fn error(candidate: &[u8], block: &[u8; 64]) -> u64 {
    decode_colour(candidate)
        .iter()
        .enumerate()
        .map(|(at, colour)| colour_error(texel(block, at), *colour))
        .sum()
}

/// A block's colours: the best of individual, differential and planar, scored
/// by decoding each back and comparing it with the texels.
#[must_use]
pub(super) fn encode_colour(block: &[u8; 64]) -> [u8; 8] {
    let mut candidates = Vec::with_capacity(5);
    for flip in [0_u8, 1] {
        candidates.push(individual(block, flip));
        candidates.extend(differential(block, flip));
    }
    candidates.extend(pack_planar(planar(block)));
    let mut best = (u64::MAX, [0_u8; 8]);
    for candidate in candidates {
        let missing = error(&candidate, block);
        if missing < best.0 {
            best = (missing, candidate);
        }
    }
    best.1
}

/// The step table entry that lands closest to `alpha`, and how far off it is.
fn nearest(alpha: i32, base: i32, multiplier: i32, steps: &[i32; 8]) -> (usize, u64) {
    let mut best = (0_usize, u64::MAX);
    for (at, step) in steps.iter().enumerate() {
        let difference = i32::from(byte(base + multiplier * step)) - alpha;
        let missing = u64::try_from(difference * difference).unwrap_or(0);
        if missing < best.1 {
            best = (at, missing);
        }
    }
    best
}

/// An EAC alpha half for the block's sixteen alphas: a base, a multiplier and
/// a step table, picked by turning the alphas' spread into a multiplier and
/// fitting the base and the indices to it.
#[must_use]
pub(super) fn encode_alpha(block: &[u8; 64]) -> [u8; 8] {
    let alphas: Vec<i32> = (0..16).map(|at| i32::from(block[at * 4 + 3])).collect();
    let mean = alphas.iter().sum::<i32>() / 16;
    let spread = alphas
        .iter()
        .map(|alpha| (alpha - mean).abs())
        .max()
        .unwrap_or(0);
    let mut best = (u64::MAX, [0_u8; 8]);
    for (table, steps) in ALPHA_STEPS.iter().enumerate() {
        let reach = steps
            .iter()
            .map(|step| step.abs())
            .max()
            .unwrap_or(1)
            .max(1);
        let estimate = ((spread + reach / 2) / reach).clamp(1, 15);
        for multiplier in [estimate - 1, estimate, estimate + 1] {
            let multiplier = multiplier.clamp(1, 15);
            let mut base = mean;
            let mut picks = [0_usize; 16];
            // Two passes: the base those picks imply, then the picks it implies.
            for _ in 0..2 {
                let mut shift = 0;
                for (at, alpha) in alphas.iter().enumerate() {
                    let (pick, _) = nearest(*alpha, base, multiplier, steps);
                    picks[at] = pick;
                    shift += alpha - (base + multiplier * steps[pick]);
                }
                base = (base + shift / 16).clamp(0, 255);
            }
            let mut total = 0_u64;
            for (at, alpha) in alphas.iter().enumerate() {
                let (pick, missing) = nearest(*alpha, base, multiplier, steps);
                picks[at] = pick;
                total += missing;
            }
            if total < best.0 {
                let table = u8::try_from(table).unwrap_or(0);
                best = (total, pack_alpha(base, multiplier, table, picks));
            }
        }
    }
    best.1
}

/// The EAC half those choices pack into: the base, the multiplier over the
/// table's number, and the indices as the 48-bit stream the decoder reads.
fn pack_alpha(base: i32, multiplier: i32, table: u8, picks: [usize; 16]) -> [u8; 8] {
    let mut out = [0_u8; 8];
    out[0] = byte(base);
    out[1] = (u8::try_from(multiplier).unwrap_or(1) << 4) | table;
    let mut stream = 0_u64;
    for (index, texel) in INDEX_ORDER.into_iter().rev().enumerate() {
        let pick = u64::try_from(picks[texel]).unwrap_or(0);
        stream |= pick << (3 * index);
    }
    for at in 0..6 {
        out[7 - at] = u8::try_from((stream >> (8 * at)) & 0xFF).unwrap_or(0);
    }
    out
}
