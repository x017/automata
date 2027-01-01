//! Light probes: the light arriving from off screen.
//!
//! Screen-space GI (`crate::ssgi`) can only bounce light between surfaces the
//! frame can see — a wall around the corner lights nothing. A probe is the
//! other half: a region of the scene that remembers the light arriving in it,
//! gathered away from the frame path, as four spherical-harmonic coefficients.
//! For a diffuse surface that is the whole answer: irradiance from any
//! direction, as `E(n) = c0 + c1 n.x + c2 n.y + c3 n.z` a channel.
//!
//! A frame carries up to [`MAX_LIGHT_PROBES`] of them in the camera uniform
//! (`common.wgsl`'s `probe_irradiance`, which mirrors [`LightProbe::sample`]):
//! each is blended by how far the surface is from it, and the forward and
//! Beautiful paths add the result to their ambient, in the scene's own units.
//!
//! [`gather`] turns a cubemap of the surroundings (six 90° faces, rendered
//! from the probe's centre) into those coefficients; rendering the faces and
//! reading them back is the renderer's job, so the projection itself is plain
//! arithmetic here and tested without a GPU.

use glam::Vec3;

/// The most probes a frame carries: the camera uniform's block has room for
/// this many.
pub const MAX_LIGHT_PROBES: usize = 4;

/// Floats one probe takes in that block: centre and radius (a `vec4`), then one
/// `vec4` per coefficient, whose `a` is unused.
pub const PROBE_STRIDE: usize = 20;

/// Floats the whole block takes: the count in a leading `vec4`, then
/// [`MAX_LIGHT_PROBES`] entries of [`PROBE_STRIDE`].
pub const PROBE_UNIFORM_FLOATS: usize = 4 + PROBE_STRIDE * MAX_LIGHT_PROBES;

/// A region of the scene that remembers the light arriving in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightProbe {
    /// Where the probe sits (m).
    pub center: Vec3,
    /// How far its light reaches before it has faded out (m).
    pub radius: f32,
    /// The four L1 coefficients, per channel, in `c0 + c1 x + c2 y + c3 z`
    /// order.
    pub sh: [Vec3; 4],
}

impl LightProbe {
    /// A probe lit from above and below, which is what a sky and a ground
    /// look like to a diffuse surface: `sky` straight up, `ground` straight
    /// down, their average sideways.
    #[must_use]
    pub fn hemisphere(center: Vec3, radius: f32, sky: Vec3, ground: Vec3) -> Self {
        Self {
            center,
            radius,
            sh: [
                (sky + ground) * 0.5,
                Vec3::ZERO,
                (sky - ground) * 0.5,
                Vec3::ZERO,
            ],
        }
    }

    /// What a surface facing `normal` receives from this probe.
    #[must_use]
    pub fn irradiance(&self, normal: Vec3) -> Vec3 {
        let [c0, c1, c2, c3] = self.sh;
        c0 + c1 * normal.x + c2 * normal.y + c3 * normal.z
    }

    /// How much of this probe a point in the scene gets: 1 at the centre,
    /// falling to 0 at its radius.
    #[must_use]
    pub fn weight(&self, point: Vec3) -> f32 {
        if self.radius <= 0.0 {
            return 0.0;
        }
        (1.0 - self.center.distance(point) / self.radius).clamp(0.0, 1.0)
    }

    /// The light a set of probes gives a surface: each probe's irradiance
    /// blended by [`weight`](Self::weight), with the weights normalized so a
    /// point inside three probes is not three times as bright. No probe in
    /// reach is no light, not black: the ambient the scene already had stays.
    #[must_use]
    pub fn sample(probes: &[Self], point: Vec3, normal: Vec3) -> Vec3 {
        let mut sum = Vec3::ZERO;
        let mut weights = 0.0;
        for probe in probes.iter().take(MAX_LIGHT_PROBES) {
            let weight = probe.weight(point);
            if weight > 0.0 {
                sum += probe.irradiance(normal) * weight;
                weights += weight;
            }
        }
        if weights > 0.0 {
            sum / weights
        } else {
            Vec3::ZERO
        }
    }
}

/// What a gathered radiance gives the `l = 0` coefficient: the clamped
/// cosine's eigenvalue there (`π`) times `Y00² = 1 / 4π`, over the `π` a
/// probe leaves out (it stores what a surface receives, like
/// [`LightProbe::hemisphere`], not the irradiance itself).
const COSINE_L0: f32 = 1.0 / (4.0 * std::f32::consts::PI);
/// And at `l = 1`: `2π/3` times `Y1² = 3 / 4π`, over that same `π`.
const COSINE_L1: f32 = 1.0 / (2.0 * std::f32::consts::PI);

/// The direction through the centre of one texel of a face.
///
/// Faces are in the order the capture renders them — +X, -X, +Y, -Y, +Z, -Z,
/// each a square 90° view — and texels run left to right, top to bottom. The
/// basis matches a camera with that forward and up axis, so a cubemap
/// rendered from the probe's centre lines up texel for texel.
#[must_use]
fn texel_direction(face: usize, x: u32, y: u32, size: u32) -> Vec3 {
    let step = 2.0 / size.max(1) as f32;
    // NDC in -1..=1, y up.
    let u = (x as f32 + 0.5) * step - 1.0;
    let v = 1.0 - (y as f32 + 0.5) * step;
    let (forward, up) = face_axes(face);
    // A right-handed camera: right = forward × up, then up × right.
    let right = forward.cross(up).normalize();
    let up = right.cross(forward).normalize();
    (forward + right * u + up * v).normalize()
}

/// The axis a face looks along and the one that is up in it, in [`gather`]'s
/// order: +X, -X, +Y, -Y, +Z, -Z.
///
/// Capture turns these into cameras — the forward axis as the look-at point
/// one unit away, the up as the camera's up — so the faces it renders line up
/// with the texels [`gather`] reads.
#[must_use]
pub fn face_axes(face: usize) -> (Vec3, Vec3) {
    match face {
        0 => (Vec3::X, Vec3::Y),
        1 => (Vec3::NEG_X, Vec3::Y),
        2 => (Vec3::Y, Vec3::Z),
        3 => (Vec3::NEG_Y, Vec3::Z),
        4 => (Vec3::Z, Vec3::Y),
        _ => (Vec3::NEG_Z, Vec3::Y),
    }
}

/// Projects a cubemap of the surroundings into one probe.
///
/// `faces` are `radiance(face, x, y)`: the linear RGB arriving from that
/// texel, in the order [`texel_direction`] describes, `size` texels a side.
/// Each texel is weighted by the solid angle it covers, so a big cubemap and
/// a small one agree; the result is the probe whose
/// [`irradiance`](LightProbe::irradiance) is what a diffuse surface there
/// receives — `π` times a uniform radiance, and the sky's own light under a
/// bright sky.
#[must_use]
#[allow(clippy::cast_precision_loss)] // texel counts are small
pub fn gather(
    center: Vec3,
    radius: f32,
    size: u32,
    radiance: impl Fn(usize, u32, u32) -> Vec3,
) -> LightProbe {
    let size = size.max(1);
    let step = 2.0 / size as f32;
    let mut l0 = Vec3::ZERO;
    let mut l1 = [Vec3::ZERO; 3];
    for face in 0..6 {
        for y in 0..size {
            for x in 0..size {
                let v = 1.0 - (y as f32 + 0.5) * step;
                let u = (x as f32 + 0.5) * step - 1.0;
                let solid_angle = step * step / (1.0 + u * u + v * v).powf(1.5);
                let light = radiance(face, x, y) * solid_angle;
                let dir = texel_direction(face, x, y, size);
                l0 += light;
                l1[0] += light * dir.x;
                l1[1] += light * dir.y;
                l1[2] += light * dir.z;
            }
        }
    }
    // Shade with the cosine lobe (see the two constants): a uniform
    // radiance `L` then gives `L` in every direction, and a sky of `L` over
    // a black ground gives `L` up and 0 down — the same as
    // `LightProbe::hemisphere`.
    LightProbe {
        center,
        radius,
        sh: [
            l0 * COSINE_L0,
            l1[0] * COSINE_L1,
            l1[1] * COSINE_L1,
            l1[2] * COSINE_L1,
        ],
    }
}

/// Packs up to [`MAX_LIGHT_PROBES`] probes into the camera uniform's block:
/// the count in the first `vec4`'s `x`, then one entry each, any spare entries
/// zeroed.
pub fn pack(probes: &[LightProbe], out: &mut [f32; PROBE_UNIFORM_FLOATS]) {
    out.fill(0.0);
    let count = probes.len().min(MAX_LIGHT_PROBES);
    out[0] = count as f32;
    for (i, probe) in probes.iter().take(MAX_LIGHT_PROBES).enumerate() {
        let at = 4 + i * PROBE_STRIDE;
        out[at..at + 4].copy_from_slice(&[
            probe.center.x,
            probe.center.y,
            probe.center.z,
            probe.radius,
        ]);
        for (k, coefficient) in probe.sh.iter().enumerate() {
            let channel = at + 4 + k * 4;
            out[channel..channel + 3].copy_from_slice(&[
                coefficient.x,
                coefficient.y,
                coefficient.z,
            ]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SKY: Vec3 = Vec3::new(0.4, 0.5, 0.7);
    const GROUND: Vec3 = Vec3::new(0.2, 0.15, 0.1);

    fn probe() -> LightProbe {
        LightProbe::hemisphere(Vec3::ZERO, 10.0, SKY, GROUND)
    }

    #[test]
    fn a_hemisphere_faces_its_own_way() {
        let probe = probe();
        // Up and down are the sky and the ground: the two coefficients are
        // their average and half their difference, which adds back to each
        // (to within an f32's rounding).
        assert!((probe.irradiance(Vec3::Y) - SKY).length() < 1e-6);
        assert!((probe.irradiance(-Vec3::Y) - GROUND).length() < 1e-6);
        // Sideways it is the average of the two, which is what a hemisphere
        // of sky over ground gives a wall.
        let average = (SKY + GROUND) * 0.5;
        assert!((probe.irradiance(Vec3::X) - average).length() < 1e-6);
    }

    #[test]
    fn probes_blend_by_distance() {
        let red = LightProbe::hemisphere(Vec3::new(-2.0, 0.0, 0.0), 4.0, Vec3::X, Vec3::X);
        let blue = LightProbe::hemisphere(Vec3::new(2.0, 0.0, 0.0), 4.0, Vec3::Z, Vec3::Z);
        let probes = [red, blue];
        // At a probe's centre its own light, undiluted.
        let at_red = LightProbe::sample(&probes, Vec3::new(-2.0, 0.0, 0.0), Vec3::Y);
        assert!((at_red - Vec3::X).length() < 1e-6, "at red {at_red:?}");
        // Midway the two weigh the same, so the result is their average.
        let middle = LightProbe::sample(&probes, Vec3::ZERO, Vec3::Y);
        assert!(
            (middle - Vec3::new(0.5, 0.0, 0.5)).length() < 1e-6,
            "middle {middle:?}"
        );
        // Out of reach there is no light at all — the scene's own ambient
        // stays what it was, rather than going black.
        let far = LightProbe::sample(&probes, Vec3::new(0.0, 0.0, 50.0), Vec3::Y);
        assert_eq!(far, Vec3::ZERO);
        assert_eq!(LightProbe::sample(&[], Vec3::ZERO, Vec3::Y), Vec3::ZERO);
    }

    #[test]
    fn cubemap_faces_centres_look_straight_out() {
        // An odd side has a texel dead centre.
        let size = 9;
        let middle = size / 2;
        for (face, axis) in [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ]
        .into_iter()
        .enumerate()
        {
            let dir = texel_direction(face, middle, middle, size);
            assert!((dir - axis).length() < 1e-6, "face {face}: {dir:?}");
        }
        // Rows run top down: one texel above the centre of the +Z face
        // looks up. Its right is -X, as it is for any right-handed camera
        // looking that way (the same basis the capture's views use).
        let up = texel_direction(4, middle, middle - 1, size);
        assert!(up.y > 0.0 && up.z > 0.9, "{up:?}");
        let right = texel_direction(4, middle + 1, middle, size);
        assert!(right.x < 0.0 && right.z > 0.9, "{right:?}");
        // Looking back at -Z, right is +X.
        let back = texel_direction(5, middle + 1, middle, size);
        assert!(back.x > 0.0 && back.z < -0.9, "{back:?}");
    }

    #[test]
    fn a_uniform_cubemap_gathers_its_own_radiance() {
        let light = Vec3::new(0.5, 0.25, 0.1);
        let probe = gather(Vec3::new(1.0, 2.0, 3.0), 4.0, 16, |_, _, _| light);
        assert_eq!(probe.center, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(probe.radius, 4.0);
        // Every direction sees the same radiance: that is what a surface
        // reflects, so the probe reads back as the radiance itself.
        for normal in [Vec3::Y, Vec3::NEG_X, Vec3::new(1.0, 1.0, 1.0).normalize()] {
            let got = probe.irradiance(normal);
            assert!((got - light).length() < 0.005, "{normal:?} gave {got:?}");
        }
    }

    #[test]
    fn a_baked_sky_matches_the_hemisphere_it_resembles() {
        let size = 16;
        let baked = gather(Vec3::ZERO, 10.0, size, |face, x, y| {
            if texel_direction(face, x, y, size).y > 0.0 {
                SKY
            } else {
                GROUND
            }
        });
        let made = LightProbe::hemisphere(Vec3::ZERO, 10.0, SKY, GROUND);
        for normal in [
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::X,
            Vec3::new(0.0, 1.0, 1.0).normalize(),
        ] {
            let (got, want) = (baked.irradiance(normal), made.irradiance(normal));
            assert!(
                (got - want).length() < 0.02,
                "{normal:?}: baked {got:?}, hemisphere {want:?}"
            );
        }
    }

    #[test]
    fn packing_puts_the_count_first_and_drops_what_does_not_fit() {
        let one = probe();
        let mut out = [1.0; PROBE_UNIFORM_FLOATS];
        pack(&[one], &mut out);
        assert_eq!(out[0], 1.0, "the count leads");
        assert_eq!(out[4..8], [0.0, 0.0, 0.0, 10.0], "centre and radius");
        // Coefficients follow, three floats each in a vec4 of their own.
        assert_eq!(out[8..11], [one.sh[0].x, one.sh[0].y, one.sh[0].z]);
        assert_eq!(out[11], 0.0, "the spare channel is zero");
        assert_eq!(out[12..15], [one.sh[1].x, one.sh[1].y, one.sh[1].z]);
        let packed = 4 + PROBE_STRIDE;
        assert!(
            out[packed..].iter().all(|v| *v == 0.0),
            "only one entry was written"
        );
        // More probes than the block holds: the first four go, the rest are
        // dropped rather than overrunning it.
        let many = [one; 6];
        pack(&many, &mut out);
        assert_eq!(out[0], MAX_LIGHT_PROBES as f32);
        let mut empty = [1.0; PROBE_UNIFORM_FLOATS];
        pack(&[], &mut empty);
        assert!(empty.iter().all(|v| *v == 0.0), "an empty block is zeroed");
    }
}
