//! Curves and gradients over a particle's life, and the noise turbulence
//! pushes along.

use glam::Vec3;

/// The value of `keys` (`(time, value)`, sorted by time) at `t`, joining
/// keys with straight lines and holding the first and last values outside
/// them. `empty` when there are no keys.
#[must_use]
pub fn sample(keys: &[[f32; 2]], t: f32, empty: f32) -> f32 {
    let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
        return empty;
    };
    if t <= first[0] {
        return first[1];
    }
    if t >= last[0] {
        return last[1];
    }
    for pair in keys.windows(2) {
        let ([t0, v0], [t1, v1]) = (pair[0], pair[1]);
        if t <= t1 {
            let span = t1 - t0;
            if span <= f32::EPSILON {
                return v1;
            }
            return v0 + (v1 - v0) * (t - t0) / span;
        }
    }
    last[1]
}

/// The colour of `keys` (`(time, rgba)`, sorted) at `t`, as [`sample`].
pub(super) fn gradient(keys: &[(f32, [f32; 4])], t: f32) -> Option<[f32; 4]> {
    let first = keys.first()?;
    let last = keys.last()?;
    if t <= first.0 {
        return Some(first.1);
    }
    if t >= last.0 {
        return Some(last.1);
    }
    for pair in keys.windows(2) {
        let ((t0, c0), (t1, c1)) = (pair[0], pair[1]);
        if t <= t1 {
            let span = t1 - t0;
            let f = if span <= f32::EPSILON {
                1.0
            } else {
                (t - t0) / span
            };
            let mut c = [0.0; 4];
            for (i, out) in c.iter_mut().enumerate() {
                *out = c0[i] + (c1[i] - c0[i]) * f;
            }
            return Some(c);
        }
    }
    Some(last.1)
}

/// Whether a curve's keys are usable as they are: times in 0..1, in
/// order, every value finite. (Scripts' keys are cleaned up on the way in;
/// scene files are checked by `automata check`.)
#[must_use]
pub fn curve_problem(keys: &[[f32; 2]]) -> Option<&'static str> {
    if keys.len() > super::MAX_CURVE_KEYS {
        return Some("has more than 32 keys");
    }
    if keys.iter().any(|k| !k[0].is_finite() || !k[1].is_finite()) {
        return Some("has a value that isn't a number");
    }
    if keys.iter().any(|k| !(0.0..=1.0).contains(&k[0])) {
        return Some("has a time outside 0..1");
    }
    if keys.windows(2).any(|w| w[1][0] < w[0][0]) {
        return Some("has times out of order");
    }
    None
}

/// [`curve_problem`] for a gradient.
#[must_use]
pub fn gradient_problem(keys: &[(f32, [f32; 4])]) -> Option<&'static str> {
    let as_curve: Vec<[f32; 2]> = keys
        .iter()
        .map(|(t, c)| {
            let finite = c.iter().all(|x| x.is_finite());
            [*t, if finite { 0.0 } else { f32::NAN }]
        })
        .collect();
    curve_problem(&as_curve)
}

/// A hash of a lattice point to 0..1.
#[allow(clippy::many_single_char_names)] // lattice maths
fn hash(x: i32, y: i32, z: i32, seed: u32) -> f32 {
    #[allow(clippy::cast_sign_loss)] // bits, not values
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f)
        ^ seed.wrapping_mul(0x9e37_79b9);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    #[allow(clippy::cast_precision_loss)] // 24 bits
    let v = (h >> 8) as f32;
    v / 16_777_216.0
}

/// Smooth value noise in -1..1.
#[allow(clippy::cast_possible_truncation, clippy::many_single_char_names)] // lattice cells
fn value_noise(p: Vec3, seed: u32) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let s = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let (x, y, z) = (cell.x as i32, cell.y as i32, cell.z as i32);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let corner = |dx: i32, dy: i32, dz: i32| hash(x + dx, y + dy, z + dz, seed);
    let x00 = lerp(corner(0, 0, 0), corner(1, 0, 0), s.x);
    let x10 = lerp(corner(0, 1, 0), corner(1, 1, 0), s.x);
    let x01 = lerp(corner(0, 0, 1), corner(1, 0, 1), s.x);
    let x11 = lerp(corner(0, 1, 1), corner(1, 1, 1), s.x);
    let y0 = lerp(x00, x10, s.y);
    let y1 = lerp(x01, x11, s.y);
    lerp(y0, y1, s.z) * 2.0 - 1.0
}

/// A smoothly varying direction field in -1..1 per axis: where a
/// particle at `p` is pushed by turbulence.
pub(super) fn noise3(p: Vec3) -> Vec3 {
    Vec3::new(
        value_noise(p, 1),
        value_noise(p + Vec3::new(31.4, 7.7, 19.1), 2),
        value_noise(p + Vec3::new(-11.3, 23.9, 5.3), 3),
    )
}

/// The axis a mesh particle tumbles about, picked from its random `seed`.
pub(super) fn tumble_axis(seed: u32) -> Vec3 {
    #[allow(clippy::cast_possible_wrap)] // bits
    let s = seed as i32;
    let v = Vec3::new(
        hash(s, 0, 0, 7) * 2.0 - 1.0,
        hash(s, 1, 0, 7) * 2.0 - 1.0,
        hash(s, 2, 0, 7) * 2.0 - 1.0,
    );
    v.try_normalize().unwrap_or(Vec3::Y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_join_keys_with_lines_and_hold_their_ends() {
        let keys = [[0.2, 0.0], [0.6, 1.0], [1.0, 0.5]];
        assert_eq!(sample(&keys, 0.0, 9.0), 0.0);
        assert!((sample(&keys, 0.4, 9.0) - 0.5).abs() < 1e-6);
        assert!((sample(&keys, 0.8, 9.0) - 0.75).abs() < 1e-6);
        assert_eq!(sample(&keys, 1.0, 9.0), 0.5);
        assert_eq!(sample(&[], 0.5, 9.0), 9.0);
        let g = [(0.0, [1.0, 0.0, 0.0, 1.0]), (1.0, [0.0, 0.0, 1.0, 0.0])];
        assert_eq!(gradient(&g, 0.5), Some([0.5, 0.0, 0.5, 0.5]));
        assert_eq!(gradient(&[], 0.5), None);
        assert_eq!(curve_problem(&keys), None);
        assert!(curve_problem(&[[0.5, 0.0], [0.2, 1.0]]).is_some());
        assert!(curve_problem(&[[1.5, 0.0]]).is_some());
    }

    #[test]
    fn noise_is_smooth_bounded_and_varied() {
        let mut lo = Vec3::splat(1.0);
        let mut hi = Vec3::splat(-1.0);
        for i in 0..400 {
            #[allow(clippy::cast_precision_loss)]
            let p = Vec3::new(i as f32 * 0.37, i as f32 * 0.11, i as f32 * -0.23);
            let n = noise3(p);
            assert!(n.abs().max_element() <= 1.0);
            // Smooth: a tiny step changes it a little.
            assert!((noise3(p + Vec3::splat(1e-3)) - n).length() < 0.05);
            lo = lo.min(n);
            hi = hi.max(n);
        }
        assert!((hi - lo).min_element() > 0.8, "{lo} {hi}");
        assert!((tumble_axis(5).length() - 1.0).abs() < 1e-5);
        assert_ne!(tumble_axis(5), tumble_axis(6));
    }
}
