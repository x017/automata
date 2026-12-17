//! Turning decoded YUV planes into RGBA pixels (sRGB-encoded, as the
//! video was mastered), with fixed-point maths.

/// How the colour planes are sized against the brightness plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subsampling {
    /// Black and white: no colour planes.
    Mono,
    /// 4:2:0: half width, half height (almost every video).
    Half,
    /// 4:2:2: half width, full height.
    HalfWidth,
    /// 4:4:4: full size.
    Full,
}

impl Subsampling {
    /// The colour planes' size for a `width` × `height` picture.
    #[must_use]
    pub fn chroma_size(self, width: usize, height: usize) -> (usize, usize) {
        match self {
            Self::Mono => (0, 0),
            Self::Half => (width.div_ceil(2), height.div_ceil(2)),
            Self::HalfWidth => (width.div_ceil(2), height),
            Self::Full => (width, height),
        }
    }

    fn shift(self) -> (usize, usize) {
        match self {
            Self::Mono | Self::Full => (0, 0),
            Self::Half => (1, 1),
            Self::HalfWidth => (1, 0),
        }
    }
}

/// Which YUV-to-RGB matrix the video was made with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Matrix {
    /// Standard definition.
    Bt601,
    /// High definition (and the default for unmarked HD video).
    Bt709,
}

/// A decoded 8-bit picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planes {
    /// Picture width in pixels.
    pub width: usize,
    /// Picture height in pixels.
    pub height: usize,
    /// How big the colour planes are.
    pub subsampling: Subsampling,
    /// The colour matrix.
    pub matrix: Matrix,
    /// Full range (0..255) rather than TV range (16..235).
    pub full_range: bool,
    /// Brightness, `width` × `height`.
    pub y: Vec<u8>,
    /// Blue difference.
    pub u: Vec<u8>,
    /// Red difference.
    pub v: Vec<u8>,
}

/// Fixed-point scale (14 bits).
const ONE: f32 = 16384.0;

/// `(y scale, y offset, v→r, u→g, v→g, u→b)` in 14-bit fixed point.
fn coefficients(matrix: Matrix, full: bool) -> [i32; 6] {
    // Kr and Kb of each standard.
    let (kr, kb) = match matrix {
        Matrix::Bt601 => (0.299_f32, 0.114_f32),
        Matrix::Bt709 => (0.2126, 0.0722),
    };
    let kg = 1.0 - kr - kb;
    let (ys, yo, cs) = if full {
        (1.0, 0, 1.0)
    } else {
        (255.0 / 219.0, 16, 255.0 / 224.0)
    };
    // The coefficients are all below 3, so they fit easily.
    #[allow(clippy::cast_possible_truncation)]
    let f = |x: f32| (x * ONE).round() as i32;
    [
        f(ys),
        yo,
        f(2.0 * (1.0 - kr) * cs),
        f(2.0 * (1.0 - kb) * kb / kg * cs),
        f(2.0 * (1.0 - kr) * kr / kg * cs),
        f(2.0 * (1.0 - kb) * cs),
    ]
}

impl Planes {
    /// The picture as RGBA8 (alpha 255), `width * height * 4` bytes.
    #[must_use]
    pub fn to_rgba(&self) -> Vec<u8> {
        let mut out = vec![255; self.width * self.height * 4];
        self.write_rgba(&mut out);
        out
    }

    /// Writes the picture as RGBA8 into `out` (`width * height * 4`
    /// bytes; alpha is left as it is).
    ///
    /// # Panics
    ///
    /// If `out` is shorter than `width * height * 4`.
    pub fn write_rgba(&self, out: &mut [u8]) {
        let (width, height) = (self.width, self.height);
        assert!(out.len() >= width * height * 4, "RGBA buffer too small");
        let [ys, yo, vr, ug, vg, ub] = coefficients(self.matrix, self.full_range);
        let (chroma_width, _) = self.subsampling.chroma_size(width, height);
        let (sx, sy) = self.subsampling.shift();
        let mono = self.subsampling == Subsampling::Mono || self.u.is_empty();
        // Clamped to 0..=255 before the cast.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let clamp = |x: i32| ((x + (1 << 13)) >> 14).clamp(0, 255) as u8;
        for row in 0..height {
            let luma_row = &self.y[row * width..(row + 1) * width];
            let chroma_row = (row >> sy) * chroma_width;
            let line = &mut out[row * width * 4..(row + 1) * width * 4];
            for (col, px) in line.chunks_exact_mut(4).enumerate() {
                let luma = (i32::from(luma_row[col]) - yo) * ys;
                if mono {
                    let g = clamp(luma);
                    px[0] = g;
                    px[1] = g;
                    px[2] = g;
                    continue;
                }
                let at = chroma_row + (col >> sx);
                let cb = i32::from(self.u[at]) - 128;
                let cr = i32::from(self.v[at]) - 128;
                px[0] = clamp(luma + vr * cr);
                px[1] = clamp(luma - ug * cb - vg * cr);
                px[2] = clamp(luma + ub * cb);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(y: u8, u: u8, v: u8, matrix: Matrix, full_range: bool) -> [u8; 4] {
        let p = Planes {
            width: 2,
            height: 2,
            subsampling: Subsampling::Half,
            matrix,
            full_range,
            y: vec![y; 4],
            u: vec![u],
            v: vec![v],
        };
        p.to_rgba()[..4].try_into().unwrap()
    }

    #[test]
    fn tv_range_black_white_and_primaries_come_out_right() {
        assert_eq!(solid(16, 128, 128, Matrix::Bt709, false), [0, 0, 0, 255]);
        assert_eq!(
            solid(235, 128, 128, Matrix::Bt709, false),
            [255, 255, 255, 255]
        );
        // BT.709 red: Y 63, U 102, V 240.
        let r = solid(63, 102, 240, Matrix::Bt709, false);
        assert!(r[0] > 250 && r[1] < 5 && r[2] < 5, "{r:?}");
        // BT.601 blue: Y 41, U 240, V 110.
        let b = solid(41, 240, 110, Matrix::Bt601, false);
        assert!(b[2] > 250 && b[0] < 5 && b[1] < 5, "{b:?}");
    }

    #[test]
    fn full_range_uses_every_value() {
        assert_eq!(solid(0, 128, 128, Matrix::Bt601, true), [0, 0, 0, 255]);
        assert_eq!(
            solid(255, 128, 128, Matrix::Bt601, true),
            [255, 255, 255, 255]
        );
        assert_eq!(solid(128, 128, 128, Matrix::Bt601, true)[0], 128);
    }

    #[test]
    fn odd_sizes_and_black_and_white_work() {
        let p = Planes {
            width: 3,
            height: 3,
            subsampling: Subsampling::Half,
            matrix: Matrix::Bt709,
            full_range: true,
            y: vec![200; 9],
            u: vec![128; 4],
            v: vec![128; 4],
        };
        assert_eq!(p.to_rgba().len(), 36);
        let mono = Planes {
            subsampling: Subsampling::Mono,
            u: Vec::new(),
            v: Vec::new(),
            ..p
        };
        assert_eq!(&mono.to_rgba()[32..36], &[200, 200, 200, 255]);
    }
}
