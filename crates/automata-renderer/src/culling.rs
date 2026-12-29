//! Occlusion culling: last frame's depth decides what cannot be seen
//! (shader: `shaders/culling.wgsl`).
//!
//! A frame's scene depth becomes a max-depth pyramid — each texel holds how
//! *far* away the scene is at that spot — and its coarsest level is copied
//! back for the CPU, a frame late, with three slots rotating so no frame ever
//! waits for a map (the same shape as [`crate::timing`]). Next frame, a mesh
//! whose bounding sphere projects entirely behind every texel it covers is
//! hidden behind what was drawn there, and is skipped.
//!
//! Every decision here errs towards drawing: no answer yet, a map still on its
//! way, a camera that moved or turned, an orthographic camera, a sphere at or
//! behind the near plane, one whose footprint spans more coarse texels than
//! the test will judge, one whose centre is off screen — all of them draw the
//! mesh. Drawing a hidden mesh costs a pass; hiding a visible one is a bug.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;
use wgpu::TextureUsages as U;

use crate::post::{fullscreen_pass, fullscreen_pipeline};
use crate::shadow::Sphere;

/// WGSL source of the pyramid's two passes.
pub(crate) const CULLING_SHADER: &str = include_str!("shaders/culling.wgsl");

/// The pyramid's texels: view depth in metres, full float so the copy back
/// loses nothing and the CPU reads an `f32` straight from the bytes.
pub(crate) const CULLING_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

/// Levels below full size: half the frame, a quarter, and so on. The last is
/// a coarse grid — a few dozen texels each way — small enough to read back
/// every frame without noticing.
const LEVELS: usize = 5;

/// Frames whose levels are in flight at once: one being written, one being
/// read back, one whose answer just landed.
const SLOTS: usize = 3;

/// How many coarse texels a sphere's footprint may span before the test gives
/// up and draws it. A mesh that close or that large is rarely hidden, and a
/// coarse texel covering it says too little to be sure.
const MAX_TEXELS: i32 = 4;

/// How much farther than everything drawn around it a sphere's nearest point
/// must be (m).
pub(crate) const MARGIN: f32 = 0.05;

/// How much that margin grows with distance: the depth is a frame old, so
/// what moved in between has to be covered.
const MARGIN_SHARE: f32 = 0.02;

/// How far the camera may have moved (m) between the frame that drew the
/// depth and the frame testing against it.
pub(crate) const MAX_MOVE: f32 = 0.5;

/// How far it may have turned: the cosine of the angle between the two
/// forwards. More than this and everything draws — a camera cut invalidates
/// what the old frame saw.
const MAX_TURN: f32 = 0.9995;

/// `n` halved for a pyramid level, never to nothing.
fn half(n: u32) -> u32 {
    n.div_ceil(2).max(1)
}

/// The pyramid's sizes, coarsest last.
fn level_sizes(size: (u32, u32)) -> Vec<(u32, u32)> {
    let mut size = (size.0.max(1), size.1.max(1));
    (0..LEVELS)
        .map(|_| {
            size = (half(size.0), half(size.1));
            size
        })
        .collect()
}

/// The bytes one row of `width` texels takes in a copy: an `f32` per texel,
/// padded to the alignment a texture-to-buffer copy demands.
fn row_bytes(width: u32) -> u32 {
    let bytes = 4 * width;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    bytes.div_ceil(align) * align
}

/// One frame's coarse depth, as the CPU read it back.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Answer {
    /// The coarse level's size in texels.
    pub size: (u32, u32),
    /// How far away the scene is, row by row (metres).
    pub depths: Vec<f32>,
    /// The camera that drew it, and the size it was drawn at.
    pub camera: crate::Camera3D,
    pub scene: (u32, u32),
}

impl Answer {
    /// How far the scene is at a texel (metres).
    #[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)] // texel indices
    fn at(&self, x: i32, y: i32) -> f32 {
        let (w, h) = (self.size.0.max(1) as i32, self.size.1.max(1) as i32);
        let (x, y) = (x.clamp(0, w - 1), y.clamp(0, h - 1));
        self.depths
            .get(y as usize * w as usize + x as usize)
            .copied()
            .unwrap_or(f32::INFINITY)
    }

    /// Whether this answer still describes where the camera is and what it
    /// sees. A frame of lag is fine while the camera holds roughly still; a
    /// cut, a resize or a lens change is not.
    fn matches(&self, camera: &crate::Camera3D, scene: (u32, u32)) -> bool {
        if self.scene != scene || camera.ortho > 0.0 || self.camera.ortho > 0.0 {
            return false;
        }
        let moved = camera.position.distance_squared(self.camera.position);
        if moved > MAX_MOVE * MAX_MOVE {
            return false;
        }
        if forward(camera).dot(forward(&self.camera)) < MAX_TURN {
            return false;
        }
        (camera.fov_y_degrees - self.camera.fov_y_degrees).abs() < 0.01
            && (camera.near - self.camera.near).abs() < 1e-4
            && (camera.far - self.camera.far).abs() < 1e-3
    }
}

/// Where the camera looks.
fn forward(camera: &crate::Camera3D) -> Vec3 {
    (camera.target - camera.position).normalize_or_zero()
}

/// The answer a frame may test against, or `None` when it must draw
/// everything: the feature is off, no readback has landed, or the camera is
/// no longer the one that drew the depth.
fn trusted<'a>(
    on: bool,
    last: Option<&'a Answer>,
    camera: &crate::Camera3D,
    scene: (u32, u32),
) -> Option<&'a Answer> {
    if !on {
        return None;
    }
    last.filter(|answer| answer.matches(camera, scene))
}

/// A frame's occlusion test: the last answer, set up once for the camera and
/// the size the scene is drawn at, then asked about each mesh's sphere.
pub(crate) struct Test<'a> {
    answer: &'a Answer,
    view_proj: Mat4,
    scene: (u32, u32),
    /// Pixels per world unit, one metre away.
    scale: f32,
    near: f32,
}

impl Test<'_> {
    /// Whether `sphere` is hidden behind everything the last frame drew.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_sign_loss
    )] // pixel and texel counts
    pub(crate) fn hidden(&self, sphere: Sphere) -> bool {
        let radius = sphere.radius.max(0.0);
        let center = self.view_proj * sphere.center.extend(1.0);
        // `w` is how far along the view axis the centre is; behind the eye
        // (or on it) there is nothing to test against.
        let depth = center.w;
        let nearest = depth - radius;
        if depth <= 1e-4 || nearest <= self.near {
            return false;
        }
        let x = center.x / depth;
        let y = center.y / depth;
        let off_screen = !(-1.0..=1.0).contains(&x) || !(-1.0..=1.0).contains(&y);
        if off_screen || !(x.is_finite() && y.is_finite()) {
            // Off screen, or a projection that makes no sense: the frustum
            // decides those, not this.
            return false;
        }
        // The nearest point gives the widest the sphere gets on screen.
        let radius_px = radius * self.scale / nearest * (self.scene.1 as f32 * 0.5);
        let cx = (x * 0.5 + 0.5) * self.scene.0 as f32;
        let cy = (0.5 - y * 0.5) * self.scene.1 as f32;
        let factor = (
            self.answer.size.0 as f32 / self.scene.0 as f32,
            self.answer.size.1 as f32 / self.scene.1 as f32,
        );
        let span = |c: f32, r: f32, factor: f32, last: i32| {
            let edge = last.max(0) as f32;
            let start = ((c - r) * factor).floor().clamp(0.0, edge) as i32;
            let end = ((c + r) * factor).ceil().clamp(0.0, edge) as i32;
            (start, end)
        };
        let (left, right) = span(cx, radius_px, factor.0, self.answer.size.0 as i32 - 1);
        let (top, bottom) = span(cy, radius_px, factor.1, self.answer.size.1 as i32 - 1);
        if right - left >= MAX_TEXELS || bottom - top >= MAX_TEXELS {
            return false;
        }
        let mut farthest = 0.0_f32;
        for row in top..=bottom {
            for column in left..=right {
                farthest = farthest.max(self.answer.at(column, row));
            }
        }
        // Far enough behind what was drawn, with the margin that the frame of
        // lag and the coarse grid both need.
        let margin = MARGIN.max(nearest * MARGIN_SHARE);
        nearest - margin > farthest
    }
}

/// One frame's worth of readback: a mappable buffer, and whether its answer
/// is on its way.
struct Slot {
    buffer: wgpu::Buffer,
    /// What the frame the copy was made from looked like.
    snapshot: Option<Snapshot>,
    /// Whether a readback is on its way for this slot.
    pending: bool,
    /// Set by the map callback when `buffer` can be read.
    ready: Arc<AtomicBool>,
}

impl Slot {
    fn new(device: &wgpu::Device, bytes: u64) -> Self {
        Self {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("culling"),
                size: bytes,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            snapshot: None,
            pending: false,
            ready: Arc::new(AtomicBool::new(false)),
        }
    }
}

/// What the frame that drew the depth looked like.
#[derive(Debug, Clone, Copy)]
struct Snapshot {
    camera: crate::Camera3D,
    scene: (u32, u32),
}

/// The pyramid's textures, rebuilt when the scene size changes.
struct Targets {
    /// The scene size they were built for.
    scene: (u32, u32),
    /// Half the frame's, a quarter's, ... coarsest last.
    levels: Vec<wgpu::Texture>,
    /// The coarsest level's size, as copied back.
    coarse: (u32, u32),
}

/// The pyramid, the readbacks and the last answer.
pub(crate) struct Culling {
    layout: wgpu::BindGroupLayout,
    /// Depth to metres; a level to the next one down.
    first: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    targets: Option<Targets>,
    slots: Vec<Slot>,
    /// The slot this frame will copy into, picked at the frame's start.
    chosen: Option<usize>,
    /// A copy recorded, waiting for the frame to be submitted.
    reading: Option<(usize, Snapshot)>,
    /// Where the next frame looks for a slot first.
    next: usize,
    /// The last answer that landed.
    last: Option<Answer>,
    /// Whether meshes are tested at all: the quality preset's call.
    on: bool,
}

impl Culling {
    /// Builds the passes. No textures until a frame asks for them.
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("culling"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        // textureLoad only: GLSL (WebGL2) can't read depth, or
                        // an unfilterable float, through a sampler.
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("culling"),
            source: wgpu::ShaderSource::Wgsl(CULLING_SHADER.into()),
        });
        let pipeline = |entry| {
            fullscreen_pipeline(device, &layout, &shader, entry, CULLING_FORMAT, None, None)
        };
        let (first, down) = (pipeline("fs_depth"), pipeline("fs_down"));
        Self {
            layout,
            first,
            down,
            targets: None,
            slots: Vec::new(),
            chosen: None,
            reading: None,
            next: 0,
            last: None,
            on: false,
        }
    }

    /// Whether meshes are tested for occlusion.
    #[must_use]
    pub(crate) fn on(&self) -> bool {
        self.on
    }

    /// Turns the feature on or off. Off, nothing is recorded, nothing is
    /// tested, and the last answer is dropped, so turning it back on starts
    /// from a clean slate rather than a stale frame.
    pub(crate) fn set_on(&mut self, on: bool) {
        if self.on == on {
            return;
        }
        self.on = on;
        self.targets = None;
        self.slots.clear();
        self.chosen = None;
        self.reading = None;
        self.last = None;
        self.next = 0;
    }

    /// Picks this frame's slot, harvesting one whose answer has landed. A
    /// frame with no free slot records nothing.
    pub(crate) fn frame_start(&mut self) {
        self.chosen = None;
        if !self.on {
            return;
        }
        for step in 0..self.slots.len() {
            let index = (self.next + step) % self.slots.len();
            if self.slots[index].pending {
                if !self.slots[index].ready.load(Ordering::Acquire) {
                    continue; // still on its way; try the next slot
                }
                self.harvest(index);
            }
            self.next = (index + 1) % self.slots.len();
            self.chosen = Some(index);
            return;
        }
    }

    /// A bind group for one pyramid pass: the source, its size in texels,
    /// and the clip planes the depth pass turns raw depth into metres with.
    fn bind(
        &self,
        device: &wgpu::Device,
        src: &wgpu::TextureView,
        size: (u32, u32),
        clip: (f32, f32),
    ) -> wgpu::BindGroup {
        let uniform = [size.0.max(1) as f32, size.1.max(1) as f32, clip.0, clip.1];
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("culling"),
            contents: bytemuck::cast_slice(&uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("culling"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(src),
                },
            ],
        })
    }

    /// Builds the pyramid from the frame's scene depth and copies its
    /// coarsest level where the CPU can read it. Skips the frame when there is
    /// no slot to write into, or no answer worth making (an orthographic
    /// camera: the test does not run there).
    pub(crate) fn record(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        camera: &crate::Camera3D,
        scene: (u32, u32),
        depth: &wgpu::TextureView,
    ) {
        if !self.on || camera.ortho > 0.0 {
            return;
        }
        // The slots and the pyramid follow the scene size. Built here rather
        // than at the frame's start, so a first frame (or a resize) costs one
        // frame with no answer — which draws everything.
        self.ensure(device, scene);
        let Some(slot) = self.chosen.take() else {
            return;
        };
        let Some(t) = &self.targets else {
            return;
        };
        let load = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
        // The scene's depth, raw in [0, 1], becomes metres at half size.
        let first = t.levels[0].create_view(&wgpu::TextureViewDescriptor::default());
        fullscreen_pass(
            encoder,
            "occlusion depth",
            &first,
            load,
            &self.first,
            &self.bind(device, depth, scene, (camera.near, camera.far)),
        );
        // ... and each level the farthest of the one above it.
        for index in 1..t.levels.len() {
            let (from, to) = (&t.levels[index - 1], &t.levels[index]);
            let size = (from.width(), from.height());
            let (from, to) = (
                from.create_view(&wgpu::TextureViewDescriptor::default()),
                to.create_view(&wgpu::TextureViewDescriptor::default()),
            );
            fullscreen_pass(
                encoder,
                "occlusion down",
                &to,
                load,
                &self.down,
                &self.bind(device, &from, size, (0.0, 0.0)),
            );
        }
        // The coarsest level, row by row, into this slot's buffer.
        let (coarse, bytes) = (t.coarse, row_bytes(t.coarse.0));
        let Some(entry) = self.slots.get(slot) else {
            return;
        };
        if entry.buffer.size() != u64::from(bytes) * u64::from(coarse.1) {
            return;
        }
        let Some(texture) = t.levels.last() else {
            return;
        };
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &entry.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes),
                    rows_per_image: Some(coarse.1),
                },
            },
            wgpu::Extent3d {
                width: coarse.0,
                height: coarse.1,
                depth_or_array_layers: 1,
            },
        );
        self.reading = Some((
            slot,
            Snapshot {
                camera: *camera,
                scene,
            },
        ));
    }

    /// Starts the readback once the frame is submitted, and gives the device a
    /// turn so the map can complete. Nothing here waits for it.
    pub(crate) fn submitted(&mut self, device: &wgpu::Device) {
        let Some((slot, snapshot)) = self.reading.take() else {
            return;
        };
        let Some(entry) = self.slots.get_mut(slot) else {
            return;
        };
        entry.snapshot = Some(snapshot);
        entry.pending = true;
        entry.ready.store(false, Ordering::Release);
        let ready = Arc::clone(&entry.ready);
        entry
            .buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                if result.is_ok() {
                    ready.store(true, Ordering::Release);
                }
            });
        let _ = device.poll(wgpu::PollType::Poll);
    }

    /// Reads a landed answer out of its slot and frees the slot for reuse.
    fn harvest(&mut self, slot: usize) {
        let Some(entry) = self.slots.get_mut(slot) else {
            return;
        };
        entry.pending = false;
        let Some(snapshot) = entry.snapshot.take() else {
            return;
        };
        let Some(coarse) = self.targets.as_ref().map(|t| t.coarse) else {
            return;
        };
        let bytes = row_bytes(coarse.0);
        // A failed range (the device went away between the map and here) is
        // no answer; the buffer is not mapped either, so it is not unmapped.
        let depths = entry.buffer.slice(..).get_mapped_range().ok().map(|view| {
            let mut depths = Vec::with_capacity((coarse.0 * coarse.1) as usize);
            for row in 0..coarse.1 {
                let start = (row * bytes) as usize;
                let end = start + (coarse.0 * 4) as usize;
                let Some(texels) = view.get(start..end) else {
                    break;
                };
                depths.extend(
                    texels
                        .chunks_exact(4)
                        .map(|texel| f32::from_ne_bytes([texel[0], texel[1], texel[2], texel[3]])),
                );
            }
            depths
        });
        let Some(depths) = depths else {
            return;
        };
        entry.buffer.unmap();
        if depths.len() == (coarse.0 * coarse.1) as usize {
            self.last = Some(Answer {
                size: coarse,
                depths,
                camera: snapshot.camera,
                scene: snapshot.scene,
            });
        }
    }

    /// Makes sure the pyramid matches the scene size, and the slots its coarse
    /// level: rebuilt — and the last answer forgotten — when either changes.
    fn ensure(&mut self, device: &wgpu::Device, scene: (u32, u32)) {
        let scene = (scene.0.max(1), scene.1.max(1));
        if self.targets.as_ref().is_some_and(|t| t.scene == scene) {
            return;
        }
        let sizes = level_sizes(scene);
        let Some(&coarse) = sizes.last() else {
            return;
        };
        let levels = sizes
            .iter()
            .enumerate()
            .map(|(index, &(w, h))| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("culling"),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: CULLING_FORMAT,
                    usage: if index + 1 == sizes.len() {
                        U::RENDER_ATTACHMENT | U::TEXTURE_BINDING | U::COPY_SRC
                    } else {
                        U::RENDER_ATTACHMENT | U::TEXTURE_BINDING
                    },
                    view_formats: &[],
                })
            })
            .collect();
        self.targets = Some(Targets {
            scene,
            levels,
            coarse,
        });
        let total = u64::from(row_bytes(coarse.0)) * u64::from(coarse.1);
        self.slots = (0..SLOTS).map(|_| Slot::new(device, total)).collect();
        self.last = None;
        self.chosen = None;
        self.reading = None;
        self.next = 0;
    }

    /// For tests: the last answer as its texel count and its closest and
    /// farthest depth (metres), or `None` before a readback lands.
    #[cfg(test)]
    pub(crate) fn stats(&self) -> Option<(usize, f32, f32)> {
        let answer = self.last.as_ref()?;
        let mut min = f32::INFINITY;
        let mut max = f32::NEG_INFINITY;
        for depth in &answer.depths {
            min = min.min(*depth);
            max = max.max(*depth);
        }
        Some((answer.depths.len(), min, max))
    }

    /// The frame's occlusion test, or `None` when every mesh must be drawn.
    #[must_use]
    pub(crate) fn test(&self, camera: &crate::Camera3D, scene: (u32, u32)) -> Option<Test<'_>> {
        let answer = trusted(self.on, self.last.as_ref(), camera, scene)?;
        Some(Test {
            answer,
            view_proj: camera.view_proj(scene),
            scene: (scene.0.max(1), scene.1.max(1)),
            scale: 1.0 / (camera.fov_y_degrees.to_radians() * 0.5).tan(),
            near: camera.near,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    fn answer(size: (u32, u32), depth: f32) -> Answer {
        Answer {
            size,
            depths: vec![depth; (size.0 * size.1) as usize],
            camera: crate::Camera3D::new(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO),
            scene: (160, 90),
        }
    }

    fn test_at(answer: &Answer) -> Test<'_> {
        let camera = answer.camera;
        Test {
            answer,
            view_proj: camera.view_proj(answer.scene),
            scene: answer.scene,
            scale: 1.0 / (camera.fov_y_degrees.to_radians() * 0.5).tan(),
            near: camera.near,
        }
    }

    fn sphere(x: f32, y: f32, z: f32, radius: f32) -> Sphere {
        Sphere {
            center: Vec3::new(x, y, z),
            radius,
        }
    }

    #[test]
    fn the_pyramid_halves_and_never_reaches_zero() {
        assert_eq!(
            level_sizes((160, 90)),
            vec![(80, 45), (40, 23), (20, 12), (10, 6), (5, 3)]
        );
        assert_eq!(level_sizes((5, 5)).last(), Some(&(1, 1)));
        assert_eq!(level_sizes((1, 1)).first(), Some(&(1, 1)));
        assert_eq!(level_sizes((1, 1)).last(), Some(&(1, 1)));
    }

    #[test]
    fn copies_pad_their_rows() {
        assert_eq!(row_bytes(1), 256);
        assert_eq!(row_bytes(64), 256);
        assert_eq!(row_bytes(65), 512);
        assert_eq!(row_bytes(128), 512);
    }

    #[test]
    fn a_sphere_behind_the_wall_is_hidden() {
        // The camera is at z = 5 looking down -z, and everything it sees is
        // 5.0 m away: the wall stands at z = 0. A sphere three metres past it
        // is behind what was drawn there.
        let answer = answer((20, 12), 5.0);
        let test = test_at(&answer);
        assert!(test.hidden(sphere(0.0, 0.0, -3.0, 0.25)));
        // Two metres in front of it, and visible.
        assert!(!test.hidden(sphere(0.0, 0.0, 3.0, 0.25)));
        // A sphere just short of the wall, and visible.
        assert!(!test.hidden(sphere(0.0, 0.0, 0.6, 0.5)));
    }

    #[test]
    fn the_margin_keeps_a_sphere_that_just_clears_the_wall() {
        let answer = answer((20, 12), 5.0);
        let test = test_at(&answer);
        // Its nearest point is half a metre behind the wall: hidden.
        assert!(test.hidden(sphere(0.0, 0.0, -0.75, 0.25)));
        // Its nearest point is at the wall, less than the margin: drawn,
        // because the margin covers what moved since the frame that drew it.
        assert!(!test.hidden(sphere(0.0, 0.0, -0.27, 0.25)));
    }

    #[test]
    fn everything_is_drawn_without_an_answer() {
        let answer = answer((20, 12), 5.0);
        let camera = answer.camera;
        // Nothing read back yet.
        assert!(trusted(true, None, &camera, answer.scene).is_none());
        // The feature is off.
        assert!(trusted(false, Some(&answer), &camera, answer.scene).is_none());
        // A landed answer from this camera is trusted.
        assert!(trusted(true, Some(&answer), &camera, answer.scene).is_some());
    }

    #[test]
    fn a_camera_that_moved_or_turned_is_not_trusted() {
        let answer = answer((20, 12), 5.0);
        let mut camera = answer.camera;
        camera.position += Vec3::new(MAX_MOVE + 0.1, 0.0, 0.0);
        assert!(!answer.matches(&camera, answer.scene));
        // A small drift is fine.
        let mut near = answer.camera;
        near.position += Vec3::new(MAX_MOVE * 0.5, 0.0, 0.0);
        near.target += Vec3::new(MAX_MOVE * 0.5, 0.0, 0.0);
        assert!(answer.matches(&near, answer.scene));
        // Turning far enough is not.
        let mut turned = answer.camera;
        turned.target += Vec3::new(2.0, 0.0, 0.0);
        assert!(!answer.matches(&turned, answer.scene));
        // Nor is a different size or lens.
        assert!(!answer.matches(&answer.camera, (320, 180)));
        let mut lens = answer.camera;
        lens.fov_y_degrees = 90.0;
        assert!(!answer.matches(&lens, answer.scene));
    }

    #[test]
    fn an_orthographic_camera_is_left_alone() {
        let answer = answer((20, 12), 5.0);
        let mut camera = answer.camera;
        camera.ortho = 4.0;
        assert!(!answer.matches(&camera, answer.scene));
    }

    #[test]
    fn a_sphere_covering_many_texels_is_drawn() {
        // A coarse level of a few dozen texels, and four metres of sphere nine
        // metres out: its footprint spans far more than `MAX_TEXELS`, and the
        // test declines to judge — its nearest point is behind the wall.
        let answer = answer((64, 36), 5.0);
        let test = test_at(&answer);
        assert!(!test.hidden(sphere(0.0, 0.0, -4.2, 4.0)));
    }

    #[test]
    fn a_sphere_off_screen_or_behind_the_eye_is_drawn() {
        let answer = answer((20, 12), 5.0);
        let test = test_at(&answer);
        // Far to the side of the view (the frustum decides it), and behind
        // the camera.
        assert!(!test.hidden(sphere(20.0, 0.0, -6.0, 0.25)));
        assert!(!test.hidden(sphere(0.0, 0.0, 6.0, 0.25)));
    }
}
