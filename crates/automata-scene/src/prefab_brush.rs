//! The prefab brush: painting copies of prefabs onto terrain and meshes.
//!
//! A [`PrefabBrush`] sits on a group entity. It holds a palette of prefab
//! files with weights and the rules for how copies land: how many per
//! square metre, how far apart, how they turn, how big they are, and how
//! much they lean with the surface. An editor paints with it. Every copy
//! is an ordinary entity (a linked prefab instance) attached to the group,
//! so scripts, saving and physics treat copies like any other entity, and
//! moving the group moves them all. Copies of one model share its meshes
//! and draw instanced.
//!
//! This module only does the maths of a dab, so it can be tested and
//! reused without an editor: [`PrefabBrush::dab`] scatters candidate rays
//! over the brush's disc, the caller finds the surface under each one, and
//! [`PrefabBrush::place`] turns a hit into a placement (or rejects it when
//! the surface is too steep). [`PrefabBrush::fits`] keeps copies `spacing`
//! apart.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// The most copies one dab places, however dense the brush.
pub const MAX_COPIES_PER_DAB: usize = 64;

/// One prefab a brush paints, and how often it's picked against the
/// others.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrushPrefab {
    /// The `.prefab` file, relative to the asset root (the scene's folder).
    pub prefab: String,
    /// How likely it is to be picked, against the other entries' weights.
    pub weight: f32,
}

impl Default for BrushPrefab {
    fn default() -> Self {
        Self {
            prefab: String::new(),
            weight: 1.0,
        }
    }
}

impl BrushPrefab {
    /// `prefab` at weight 1.
    #[must_use]
    pub fn new(prefab: impl Into<String>) -> Self {
        Self {
            prefab: prefab.into(),
            weight: 1.0,
        }
    }
}

/// A brush that paints copies of prefabs: its palette and placement rules
/// (see the [module docs](self)).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrefabBrush {
    /// The prefabs it paints, picked at random by weight.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub palette: Vec<BrushPrefab>,
    /// Copies per square metre at full strength.
    pub density: f32,
    /// The least distance between two copies' origins (metres).
    pub spacing: f32,
    /// How far copies turn at random about their up axis (degrees, 0 to
    /// 360).
    pub turn: f32,
    /// The smallest and largest random size (1 is the prefab's own).
    pub scale: [f32; 2],
    /// How much copies lean with the surface: 0 stands them upright, 1
    /// lines them up with its normal.
    pub align: f32,
    /// How far copies sit above (positive) or sink into (negative) the
    /// surface, along their up axis (metres).
    pub offset: f32,
    /// The steepest surface copies land on (degrees from flat, 90: any).
    pub max_slope: f32,
}

impl Default for PrefabBrush {
    fn default() -> Self {
        Self {
            palette: Vec::new(),
            density: 0.25,
            spacing: 1.5,
            turn: 360.0,
            scale: [0.8, 1.2],
            align: 0.0,
            offset: 0.0,
            max_slope: 90.0,
        }
    }
}

/// Where a dab looks for a surface, and what lands there if it finds one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrushCandidate {
    /// The ray's start, above the surface (world space).
    pub origin: Vec3,
    /// The ray's direction (unit, into the surface).
    pub dir: Vec3,
    /// How far along the ray to look.
    pub reach: f32,
    /// Which palette entry lands.
    pub prefab: usize,
    /// Its turn about its up axis (radians).
    pub turn: f32,
    /// Its size.
    pub scale: f32,
}

/// One copy, placed: which prefab and where (world space).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrushPlacement {
    /// Which palette entry.
    pub prefab: usize,
    /// The copy's origin.
    pub position: Vec3,
    /// Its rotation.
    pub rotation: Quat,
    /// Its uniform scale.
    pub scale: f32,
}

impl PrefabBrush {
    /// A brush painting `prefabs`, each at weight 1, with the default
    /// rules.
    #[must_use]
    pub fn new<S: Into<String>>(prefabs: impl IntoIterator<Item = S>) -> Self {
        Self {
            palette: prefabs.into_iter().map(BrushPrefab::new).collect(),
            ..Self::default()
        }
    }

    /// The palette entries that can be picked: a file and a positive
    /// weight.
    fn usable(&self) -> impl Iterator<Item = (usize, &BrushPrefab)> {
        self.palette
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.prefab.is_empty() && p.weight.is_finite() && p.weight > 0.0)
    }

    /// Whether there's anything to paint.
    #[must_use]
    pub fn can_paint(&self) -> bool {
        self.usable().next().is_some()
    }

    /// The palette entry `r` (0..1) picks, weighted. `None` when nothing
    /// can be picked.
    #[must_use]
    pub fn pick(&self, r: f32) -> Option<usize> {
        let total: f32 = self.usable().map(|(_, p)| p.weight).sum();
        if total <= 0.0 {
            return None;
        }
        let mut left = r.clamp(0.0, 1.0) * total;
        let mut last = None;
        for (i, p) in self.usable() {
            last = Some(i);
            if left < p.weight {
                return Some(i);
            }
            left -= p.weight;
        }
        last
    }

    /// The candidates for one dab of `radius` metres at `strength` (0..1)
    /// centred on `center` of a surface facing `normal`: points spread
    /// evenly over the disc, each with a ray back down onto the surface and
    /// the prefab, turn and size that lands there. On average `density ×
    /// area × strength` of them, at most [`MAX_COPIES_PER_DAB`]. The same
    /// `seed` gives the same candidates.
    #[must_use]
    pub fn dab(
        &self,
        center: Vec3,
        normal: Vec3,
        radius: f32,
        strength: f32,
        seed: u64,
    ) -> Vec<BrushCandidate> {
        let mut rng = Rng::new(seed);
        let radius = radius.max(0.0);
        let area = std::f32::consts::PI * radius * radius;
        let wanted = (self.density.max(0.0) * area * strength.clamp(0.0, 1.0)).min(1e4);
        // Whole copies, the fraction left over by chance (so a sparse
        // brush still paints, a copy every few dabs).
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let mut count = wanted.floor() as usize;
        if rng.next() < wanted.fract() {
            count += 1;
        }
        let count = count.min(MAX_COPIES_PER_DAB);
        let up = normal.try_normalize().unwrap_or(Vec3::Y);
        let across = up.any_orthonormal_vector();
        let along = up.cross(across);
        let lift = radius + 1.0;
        let (lo, hi) = self.scale_range();
        (0..count)
            .filter_map(|_| {
                // Uniform over the disc.
                let r = radius * rng.next().sqrt();
                let a = rng.next() * std::f32::consts::TAU;
                let at = center + across * (r * a.cos()) + along * (r * a.sin());
                let prefab = self.pick(rng.next())?;
                let turn = (rng.next() - 0.5) * self.turn.clamp(0.0, 360.0).to_radians();
                let scale = lo + (hi - lo) * rng.next();
                Some(BrushCandidate {
                    origin: at + up * lift,
                    dir: -up,
                    reach: lift * 2.0,
                    prefab,
                    turn,
                    scale,
                })
            })
            .collect()
    }

    /// The copy `c` puts on the surface it hit at `point` (facing
    /// `normal`): upright, or leaning with the surface as much as `align`
    /// says, turned, sized and lifted by `offset`. `None` when the surface
    /// is steeper than `max_slope`.
    #[must_use]
    pub fn place(&self, c: &BrushCandidate, point: Vec3, normal: Vec3) -> Option<BrushPlacement> {
        let n = normal.try_normalize().unwrap_or(Vec3::Y);
        let slope = n.dot(Vec3::Y).clamp(-1.0, 1.0).acos().to_degrees();
        if slope > self.max_slope.clamp(0.0, 180.0) + 1e-3 {
            return None;
        }
        let lean = Quat::from_rotation_arc(Vec3::Y, n);
        let lean = Quat::IDENTITY.slerp(lean, self.align.clamp(0.0, 1.0));
        let up = lean * Vec3::Y;
        Some(BrushPlacement {
            prefab: c.prefab,
            position: point + up * self.offset,
            rotation: (lean * Quat::from_rotation_y(c.turn)).normalize(),
            scale: c.scale,
        })
    }

    /// Whether a copy at `at` keeps `spacing` from every copy in
    /// `others`.
    #[must_use]
    pub fn fits(&self, at: Vec3, others: &[Vec3]) -> bool {
        let gap = self.spacing.max(0.0);
        let gap2 = gap * gap;
        others.iter().all(|o| o.distance_squared(at) >= gap2)
    }

    /// The size range, smallest first, both positive.
    #[must_use]
    pub fn scale_range(&self) -> (f32, f32) {
        let [a, b] = self.scale;
        let a = if a.is_finite() { a.max(0.01) } else { 1.0 };
        let b = if b.is_finite() { b.max(0.01) } else { 1.0 };
        (a.min(b), a.max(b))
    }

    /// Which of `copies` (origins, world space) a dab of the eraser at
    /// `center` with `radius` removes: those within the radius, all of
    /// them at full `strength`, a share of them (picked by `seed`) below.
    #[must_use]
    pub fn erase(
        copies: &[Vec3],
        center: Vec3,
        radius: f32,
        strength: f32,
        seed: u64,
    ) -> Vec<usize> {
        let mut rng = Rng::new(seed);
        let r2 = radius.max(0.0).powi(2);
        let keep = 1.0 - strength.clamp(0.0, 1.0);
        copies
            .iter()
            .enumerate()
            .filter(|(_, p)| p.distance_squared(center) <= r2)
            .filter(|_| rng.next() >= keep)
            .map(|(i, _)| i)
            .collect()
    }
}

/// A seed for a dab at `point`, mixed with `salt` (how many copies there
/// are, say), so dabs in the same place on different strokes differ.
#[must_use]
pub fn dab_seed(point: Vec3, salt: u64) -> u64 {
    let bits = |f: f32| u64::from(f.to_bits());
    let mut h = 0x9E37_79B9_7F4A_7C15_u64 ^ salt;
    for b in [bits(point.x), bits(point.y), bits(point.z)] {
        h = splitmix(h ^ b);
    }
    h
}

fn splitmix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A small deterministic random source (splitmix64).
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// The next number in 0..1.
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = splitmix(self.0);
        #[allow(clippy::cast_precision_loss)]
        let v = (z >> 40) as f32 / (1u64 << 24) as f32;
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rocks() -> PrefabBrush {
        PrefabBrush {
            palette: vec![
                BrushPrefab::new("rock.prefab"),
                BrushPrefab {
                    prefab: "tree.prefab".into(),
                    weight: 3.0,
                },
            ],
            density: 1.0,
            ..PrefabBrush::default()
        }
    }

    #[test]
    fn picks_follow_the_weights_and_skip_unusable_entries() {
        let b = rocks();
        assert_eq!(b.pick(0.0), Some(0));
        assert_eq!(b.pick(0.24), Some(0));
        assert_eq!(b.pick(0.26), Some(1));
        assert_eq!(b.pick(1.0), Some(1));
        let mut none = b.clone();
        none.palette[0].prefab.clear();
        none.palette[1].weight = 0.0;
        assert_eq!(none.pick(0.5), None);
        assert!(!none.can_paint() && b.can_paint());
        assert_eq!(
            PrefabBrush::default().dab(Vec3::ZERO, Vec3::Y, 3.0, 1.0, 1),
            vec![]
        );
    }

    #[test]
    fn a_dab_spreads_about_density_times_area_over_its_disc() {
        let b = rocks();
        let mut total = 0;
        let mut trees = 0;
        for seed in 0..200 {
            let c = b.dab(Vec3::new(5.0, 2.0, 0.0), Vec3::Y, 2.0, 0.5, seed);
            total += c.len();
            for c in &c {
                let flat = Vec3::new(c.origin.x - 5.0, 0.0, c.origin.z);
                assert!(flat.length() <= 2.0 + 1e-4, "inside the disc");
                assert!((c.origin.y - 5.0).abs() < 1e-4, "lifted above it");
                assert_eq!(c.dir, -Vec3::Y);
                assert!((0.8..=1.2).contains(&c.scale));
                assert!(c.turn.abs() <= std::f32::consts::PI + 1e-4);
                trees += usize::from(c.prefab == 1);
            }
        }
        // 1 per m² × 4π m² × 50 % = 2π a dab.
        #[allow(clippy::cast_precision_loss)]
        let mean = total as f32 / 200.0;
        assert!((mean - std::f32::consts::TAU).abs() < 0.3, "mean {mean}");
        #[allow(clippy::cast_precision_loss)]
        let share = trees as f32 / total as f32;
        assert!((share - 0.75).abs() < 0.05, "tree share {share}");
        // Same seed, same dab.
        assert_eq!(
            b.dab(Vec3::ZERO, Vec3::Y, 2.0, 1.0, 7),
            b.dab(Vec3::ZERO, Vec3::Y, 2.0, 1.0, 7)
        );
        let dense = PrefabBrush {
            density: 100.0,
            ..rocks()
        };
        assert_eq!(
            dense.dab(Vec3::ZERO, Vec3::Y, 6.0, 1.0, 1).len(),
            MAX_COPIES_PER_DAB
        );
    }

    #[test]
    fn copies_stand_upright_or_lean_and_skip_steep_ground() {
        let mut b = rocks();
        let c = BrushCandidate {
            origin: Vec3::new(0.0, 10.0, 0.0),
            dir: -Vec3::Y,
            reach: 20.0,
            prefab: 1,
            turn: std::f32::consts::FRAC_PI_2,
            scale: 1.1,
        };
        let slope = Vec3::new(1.0, 1.0, 0.0).normalize();
        let p = b.place(&c, Vec3::new(0.0, 2.0, 0.0), slope).unwrap();
        assert!((p.rotation * Vec3::Y - Vec3::Y).length() < 1e-5, "upright");
        assert!((p.rotation * Vec3::X - -Vec3::Z).length() < 1e-5, "turned");
        assert_eq!((p.prefab, p.scale), (1, 1.1));
        b.align = 1.0;
        b.offset = -0.5;
        let p = b.place(&c, Vec3::new(0.0, 2.0, 0.0), slope).unwrap();
        assert!((p.rotation * Vec3::Y - slope).length() < 1e-5, "leans");
        assert!((p.position - (Vec3::new(0.0, 2.0, 0.0) - slope * 0.5)).length() < 1e-5);
        b.max_slope = 30.0;
        assert!(b.place(&c, Vec3::ZERO, slope).is_none(), "45° is too steep");
        assert!(b.place(&c, Vec3::ZERO, Vec3::Y).is_some());
    }

    #[test]
    fn spacing_and_the_eraser() {
        let b = rocks();
        let others = [Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)];
        assert!(!b.fits(Vec3::new(1.0, 0.0, 0.0), &others));
        assert!(b.fits(Vec3::new(1.5, 0.0, 1.0), &others));
        let copies: Vec<Vec3> = (0..10).map(|i| Vec3::new(i as f32, 0.0, 0.0)).collect();
        assert_eq!(
            PrefabBrush::erase(&copies, Vec3::ZERO, 2.5, 1.0, 3),
            vec![0, 1, 2]
        );
        let some = PrefabBrush::erase(&copies, Vec3::new(4.5, 0.0, 0.0), 10.0, 0.5, 3);
        assert!(!some.is_empty() && some.len() < 10, "about half: {some:?}");
        assert_ne!(dab_seed(Vec3::ZERO, 1), dab_seed(Vec3::ZERO, 2));
    }

    #[test]
    fn brushes_round_trip_through_ron() {
        let b = rocks();
        let text = ron::to_string(&b).unwrap();
        assert_eq!(ron::from_str::<PrefabBrush>(&text).unwrap(), b);
        let bare: PrefabBrush = ron::from_str("(density: 2.0)").unwrap();
        assert_eq!(bare.density, 2.0);
        assert_eq!(bare.spacing, PrefabBrush::default().spacing);
    }
}
