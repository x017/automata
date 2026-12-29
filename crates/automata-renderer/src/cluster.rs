//! Forward+ point light clusters: which lights reach each cell of a
//! screen-tile x depth-slice grid over the view.
//!
//! The lit shaders shade only the lights a pixel's cluster lists, so the
//! cost of a pixel is bounded by [`LIGHTS_PER_CLUSTER`] rather than by how
//! many lights the frame carries. A light is binned conservatively (a whole
//! sphere's worth of tiles and one extra depth slice each way), so a pixel
//! never misses a light that reaches it.
//!
//! The clusters travel to the shader as a `Rgba32Uint` texture the shaders
//! read with `textureLoad` (see `cluster_base` in `common.wgsl`): textures
//! rather than storage buffers, because the web target is WebGL2, which has
//! neither storage buffers nor compute shaders. The binning is on the CPU,
//! which stays cheap: at most [`CLUSTERS`] cells and a few hundred lights,
//! and each light touches only the cells its sphere covers.

use glam::{Mat4, Vec2, Vec3};

use crate::light::FramePoint;

/// Screen tiles across and down: 16 x 9 fills a 16:9 view with roughly
/// square cells (a tile is about 120 px at 1920 px wide).
pub(crate) const TILES_X: u32 = 16;
pub(crate) const TILES_Y: u32 = 9;

/// Depth slices: each covers one octave of the view's depth range, so the
/// far field (where lights are few but cover a lot) gets fewer, larger
/// cells than the near field.
pub(crate) const SLICES: u32 = 16;

/// The most lights one cluster lists: a pixel there shades at most this
/// many. Past it the dimmest are dropped; the renderer sorts a frame's
/// lights by importance (brightness over distance) first, so those are
/// the ones that matter least.
pub(crate) const LIGHTS_PER_CLUSTER: u32 = 8;

/// Light indices per texel, one per channel.
const INDICES_PER_TEXEL: u32 = 4;

/// One texel for the count, then the indices, four to a texel.
const INDEX_TEXELS: u32 = LIGHTS_PER_CLUSTER / INDICES_PER_TEXEL;
pub(crate) const TEXELS_PER_CLUSTER: u32 = 1 + INDEX_TEXELS;

/// The grid's cells: `TILES_X x TILES_Y x SLICES`, in that order.
pub(crate) const CLUSTERS: u32 = TILES_X * TILES_Y * SLICES;

/// Texels in the lookup texture, laid out as one flat strip of this width
/// (a row-major `TEXTURE_WIDTH x TEXTURE_HEIGHT` image). Kept narrow so it
/// fits well inside the smallest texture a WebGL2 device must offer.
pub(crate) const TEXTURE_WIDTH: u32 = 64;
pub(crate) const TEXELS: u32 = CLUSTERS * TEXELS_PER_CLUSTER;
pub(crate) const TEXTURE_HEIGHT: u32 = TEXELS / TEXTURE_WIDTH;

/// The depth slices' scale: `log2(depth / near) * scale` is a depth's
/// height in the grid. Mirrored in `common.wgsl` (`cluster_slice`).
fn slice_scale(near: f32, far: f32) -> f32 {
    let ratio = far.max(near * 1.0001) / near.max(1e-6);
    #[allow(clippy::cast_precision_loss)] // a handful of slices
    let scale = SLICES as f32 / ratio.log2();
    scale
}

/// The slice a depth (metres along the view axis) falls in. Must match
/// `cluster_slice` in `common.wgsl`.
fn slice_of(depth: f32, near: f32, scale: f32) -> u32 {
    let near = near.max(1e-6);
    let t = (depth.max(near) / near).log2() * scale;
    #[allow(clippy::cast_precision_loss)] // a handful of slices
    let top = SLICES as f32 - 0.001;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped
    let slice = t.clamp(0.0, top) as u32;
    slice.min(SLICES - 1)
}

/// The tile a horizontal or vertical UV (0..1) falls in.
fn tile_of(u: f32, tiles: u32) -> u32 {
    #[allow(clippy::cast_precision_loss)] // a handful of tiles
    let scaled = u.clamp(0.0, 1.0) * tiles as f32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped
    let tile = scaled as u32;
    tile.min(tiles - 1)
}

/// The UV box `(min u, min v, max u, max v)` a light's sphere covers, `v`
/// measured from the top of the view like the framebuffer's rows. `None`
/// when the view can't see it. A sphere the camera sits inside (or that
/// crosses the camera's plane) covers the whole view, which is cheap to
/// bin and always right.
fn screen_bounds(view_proj: Mat4, center: Vec3, radius: f32) -> Option<[f32; 4]> {
    let mut lo = Vec2::splat(f32::MAX);
    let mut hi = Vec2::splat(f32::MIN);
    for corner in 0..8 {
        let offset = Vec3::new(
            if (corner & 1) == 0 { -radius } else { radius },
            if (corner & 2) == 0 { -radius } else { radius },
            if (corner & 4) == 0 { -radius } else { radius },
        );
        let clip = view_proj * (center + offset).extend(1.0);
        // Behind the camera (or on its plane): the corners no longer bound
        // what the sphere covers on screen.
        if clip.w <= 1e-4 {
            return Some([0.0, 0.0, 1.0, 1.0]);
        }
        let ndc = clip.truncate() / clip.w;
        let uv = Vec2::new(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
        lo = lo.min(uv);
        hi = hi.max(uv);
    }
    if hi.x < 0.0 || hi.y < 0.0 || lo.x > 1.0 || lo.y > 1.0 {
        return None;
    }
    Some([lo.x.max(0.0), lo.y.max(0.0), hi.x.min(1.0), hi.y.min(1.0)])
}

/// The cluster `world` falls in, worked out as `cluster_base` in
/// `common.wgsl` does (tests only: the shaders do their own).
#[cfg(test)]
fn cluster_of(
    view_proj: Mat4,
    eye: Vec3,
    forward: Vec3,
    near: f32,
    scale: f32,
    world: Vec3,
) -> u32 {
    let clip = view_proj * world.extend(1.0);
    let ndc = clip.truncate() / clip.w;
    let x = tile_of(ndc.x * 0.5 + 0.5, TILES_X);
    let y = tile_of(0.5 - ndc.y * 0.5, TILES_Y);
    let z = slice_of((world - eye).dot(forward), near, scale);
    ClusterLists::cluster(x, y, z)
}

/// A frame's point lights binned into the grid, packed for the shaders.
pub(crate) struct ClusterLists {
    /// [`TEXELS`] `Rgba32Uint` texels, row-major over [`TEXTURE_WIDTH`].
    pub texels: Vec<[u32; 4]>,
}

impl ClusterLists {
    /// How many lights cluster `cluster` lists (its count texel's x).
    #[cfg(test)]
    fn count(&self, cluster: u32) -> u32 {
        self.texels[Self::base(cluster)][0]
    }

    /// The `slot`th light index cluster `cluster` lists.
    #[cfg(test)]
    fn index(&self, cluster: u32, slot: u32) -> u32 {
        let at = Self::base(cluster) + 1 + (slot / INDICES_PER_TEXEL) as usize;
        self.texels[at][(slot % INDICES_PER_TEXEL) as usize]
    }

    /// Where cluster `cluster`'s texels start.
    fn base(cluster: u32) -> usize {
        (cluster * TEXELS_PER_CLUSTER) as usize
    }

    /// The cluster a tile and slice make.
    fn cluster(x: u32, y: u32, z: u32) -> u32 {
        (z * TILES_Y + y) * TILES_X + x
    }
}

/// Bins `lights` (the frame's, strongest first) into the clusters of the
/// view `view_proj` builds from `eye` looking along `forward`, with clip
/// planes `near` and `far` and a viewport of `viewport` pixels.
#[must_use]
pub(crate) fn build(
    view_proj: Mat4,
    eye: Vec3,
    forward: Vec3,
    near: f32,
    far: f32,
    viewport: (u32, u32),
    lights: &[FramePoint],
) -> ClusterLists {
    let mut counts = vec![0u32; CLUSTERS as usize];
    let mut indices = vec![[0u32; LIGHTS_PER_CLUSTER as usize]; CLUSTERS as usize];
    let scale = slice_scale(near, far);
    // The shaders look up with the answer's own projection, which temporal
    // antialiasing jitters by up to a pixel: a margin that wide keeps a
    // light off the wrong side of a tile edge.
    let margin = Vec2::new(
        2.0 / viewport.0.max(1) as f32,
        2.0 / viewport.1.max(1) as f32,
    );
    for (slot, point) in lights.iter().enumerate() {
        #[allow(clippy::cast_possible_truncation)] // MAX_POINT_LIGHTS, far under u32
        let index = slot as u32;
        let light = &point.light;
        let radius = light.effective_range();
        if radius <= 0.0 {
            continue;
        }
        let depth = (light.position - eye).dot(forward);
        if depth + radius <= near {
            continue;
        }
        let Some([u0, v0, u1, v1]) = screen_bounds(view_proj, light.position, radius) else {
            continue;
        };
        let x0 = tile_of(u0 - margin.x, TILES_X);
        let x1 = tile_of(u1 + margin.x, TILES_X);
        let y0 = tile_of(v0 - margin.y, TILES_Y);
        let y1 = tile_of(v1 + margin.y, TILES_Y);
        // A slice either side: the shaders compute the slice in single
        // precision from their own arithmetic, which can land next door.
        let z0 = slice_of(depth - radius, near, scale).saturating_sub(1);
        let z1 = (slice_of(depth + radius, near, scale) + 1).min(SLICES - 1);
        for z in z0..=z1 {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let cell = ClusterLists::cluster(x, y, z) as usize;
                    let used = counts[cell];
                    if used < LIGHTS_PER_CLUSTER {
                        indices[cell][used as usize] = index;
                        counts[cell] = used + 1;
                    }
                }
            }
        }
    }
    let mut texels = vec![[0u32; 4]; TEXELS as usize];
    for cluster in 0..CLUSTERS {
        let base = ClusterLists::base(cluster);
        texels[base] = [counts[cluster as usize], 0, 0, 0];
        let listed = &indices[cluster as usize];
        for (slot, light) in listed
            .iter()
            .take(counts[cluster as usize] as usize)
            .enumerate()
        {
            let texel = base + 1 + slot / INDICES_PER_TEXEL as usize;
            let channel = slot % INDICES_PER_TEXEL as usize;
            texels[texel][channel] = *light;
        }
    }
    ClusterLists { texels }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::light::PointLight;

    /// A camera at the origin looking down -Z, 60 degrees, 0.1 to 1000 m.
    fn view() -> (Mat4, Vec3, Vec3, f32, f32) {
        let camera = crate::Camera3D::new(Vec3::ZERO, Vec3::NEG_Z);
        (
            camera.view_proj((1600, 900)),
            Vec3::ZERO,
            Vec3::NEG_Z,
            0.1,
            1000.0,
        )
    }

    fn point_light(position: Vec3, range: f32) -> FramePoint {
        let mut light = PointLight::new(position, [1.0, 1.0, 1.0]);
        light.range = range;
        FramePoint {
            light,
            source: None,
            shadow: None,
        }
    }

    fn bins(lights: &[FramePoint]) -> ClusterLists {
        let (view_proj, eye, forward, near, far) = view();
        build(view_proj, eye, forward, near, far, (1600, 900), lights)
    }

    #[test]
    fn the_grid_packs_into_whole_texture_rows() {
        assert_eq!(TEXELS, CLUSTERS * TEXELS_PER_CLUSTER);
        assert_eq!(TEXTURE_HEIGHT * TEXTURE_WIDTH, TEXELS);
        // The smallest texture a WebGL2 device must offer is 2048 a side.
        const { assert!(TEXTURE_WIDTH <= 2048 && TEXTURE_HEIGHT <= 2048) };
    }

    #[test]
    fn a_light_ahead_lands_in_the_middle_tiles() {
        let lists = bins(&[point_light(Vec3::new(0.0, 0.0, -10.0), 1.0)]);
        let middle = ClusterLists::cluster(TILES_X / 2, TILES_Y / 2, 8);
        assert_eq!(lists.index(middle, 0), 0, "the light is listed mid-screen");
        // The corner of the view is 20 m from the light's axis: dark.
        for z in 0..SLICES {
            let corner = ClusterLists::cluster(0, 0, z);
            assert_eq!(lists.count(corner), 0, "slice {z} corner stays dark");
        }
    }

    #[test]
    fn a_light_behind_the_camera_is_binned_nowhere() {
        let lists = bins(&[point_light(Vec3::new(0.0, 0.0, 10.0), 5.0)]);
        assert!(lists.texels.iter().all(|texel| texel[0] == 0));
    }

    #[test]
    fn a_light_outside_the_view_is_binned_nowhere() {
        // Far to the right of a 60 degree view, 10 m out.
        let lists = bins(&[point_light(Vec3::new(100.0, 0.0, -10.0), 2.0)]);
        assert!(lists.texels.iter().all(|texel| texel[0] == 0));
    }

    #[test]
    fn a_light_the_camera_sits_inside_covers_the_whole_view() {
        let lists = bins(&[point_light(Vec3::new(0.0, 0.0, -1.0), 5000.0)]);
        for z in 0..SLICES {
            for corner in [
                ClusterLists::cluster(0, 0, z),
                ClusterLists::cluster(TILES_X - 1, TILES_Y - 1, z),
            ] {
                assert_eq!(lists.count(corner), 1, "slice {z} sees the light");
            }
        }
    }

    #[test]
    fn the_slice_grows_with_distance() {
        let near = 0.1;
        let scale = slice_scale(near, 1000.0);
        assert_eq!(slice_of(0.05, near, scale), 0, "inside the near plane");
        assert_eq!(slice_of(near, near, scale), 0);
        let mut previous = 0;
        for depth in [1.0, 4.0, 16.0, 64.0, 256.0, 1000.0] {
            let slice = slice_of(depth, near, scale);
            assert!(slice > previous, "{depth} m is past {previous}");
            assert!(slice < SLICES);
            previous = slice;
        }
    }

    #[test]
    fn overflow_keeps_the_strongest_lights() {
        let lights: Vec<_> = (0..LIGHTS_PER_CLUSTER + 4)
            .map(|_| point_light(Vec3::new(0.0, 0.0, -10.0), 20.0))
            .collect();
        let lists = bins(&lights);
        let middle = ClusterLists::cluster(TILES_X / 2, TILES_Y / 2, 8);
        assert_eq!(lists.count(middle), LIGHTS_PER_CLUSTER);
        for slot in 0..LIGHTS_PER_CLUSTER {
            assert_eq!(lists.index(middle, slot), slot, "in the frame's order");
        }
    }

    #[test]
    fn no_light_is_lost_between_clusters() {
        let (view_proj, eye, forward, near, far) = view();
        let scale = slice_scale(near, far);
        // Lights spread before the camera, some of them well off to a side.
        let lights: Vec<_> = [
            Vec3::new(0.0, 0.0, -3.0),
            Vec3::new(2.0, 1.0, -6.0),
            Vec3::new(-4.0, -1.0, -12.0),
            Vec3::new(8.0, 3.0, -20.0),
            Vec3::new(-12.0, 2.0, -40.0),
            Vec3::new(0.0, 0.0, -0.5),
            Vec3::new(1.5, 0.0, -1.5),
        ]
        .iter()
        .map(|&at| point_light(at, 6.0))
        .collect();
        let lists = bins(&lights);
        let inverse = view_proj.inverse();
        let mut checked = 0;
        for (u, v) in [(0.1, 0.1), (0.5, 0.5), (0.9, 0.15), (0.3, 0.8)] {
            for depth in [0.5, 1.0, 3.0, 12.0, 60.0] {
                // The world point at that pixel and that view depth (the
                // near plane's NDC z is 0).
                let on_near = inverse.project_point3(Vec3::new(u * 2.0 - 1.0, 1.0 - v * 2.0, 0.0));
                let dir = (on_near - eye).normalize();
                let world = eye + dir * (depth / dir.dot(forward));
                let cluster = cluster_of(view_proj, eye, forward, near, scale, world);
                let count = lists.count(cluster);
                for (index, point) in lights.iter().enumerate() {
                    if world.distance(point.light.position) > point.light.effective_range() {
                        continue;
                    }
                    checked += 1;
                    #[allow(clippy::cast_possible_truncation)] // a handful of lights
                    let wanted = index as u32;
                    assert!(
                        (0..count).any(|slot| lists.index(cluster, slot) == wanted),
                        "light {index} reaches {world:?} but isn't in its cluster"
                    );
                }
            }
        }
        assert!(
            checked > 10,
            "only {checked} light-and-point pairs were close"
        );
    }

    #[test]
    fn a_far_light_stays_off_the_near_slices() {
        // 300 m out, 40 m across: it can't reach the first slices.
        let lists = bins(&[point_light(Vec3::new(0.0, 0.0, -300.0), 40.0)]);
        let middle = ClusterLists::cluster(TILES_X / 2, TILES_Y / 2, 0);
        assert_eq!(lists.count(middle), 0, "the near slice is dark");
        let far = ClusterLists::cluster(TILES_X / 2, TILES_Y / 2, SLICES - 1);
        assert_eq!(lists.count(far), 1, "the far slice sees it");
    }
}
