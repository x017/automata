//! Temporal anti-aliasing (shader: `shaders/taa.wgsl`).
//!
//! The cheapest way to a calm image: render each frame through a projection
//! nudged by a fraction of a pixel ([`jitter`]), then keep part of what the
//! pixel showed last frame. Edges land on different samples every frame and
//! average out, for the cost of one full-screen pass.
//!
//! Frame flow: a frame's colour and depth resolve into a history texture
//! ([`Taa::resolve`] hands back the view the post chain draws from); the
//! history holds that frame's colour with its view depth in alpha, which is
//! how the next frame knows whether the point it looks back at was the same
//! surface.
//!
//! Where a pixel's surface was last frame comes from the frame's motion
//! vectors (`velocity.rs`) when they cover it — which is every opaque
//! instanced mesh, however it moved — and from the depth buffer otherwise
//! (sky, water, particles, skinned meshes), which undoes the camera's own
//! motion exactly.
//!
//! Both projections are the camera's without the jitter, this frame's and
//! last frame's, though each frame was drawn through its nudged one: the
//! jitter only moves where a frame's samples land, not the picture. Walking
//! the history back through the nudges would carry every frame's offset into
//! the resolved image, and a still camera would get a picture that shakes by
//! up to half a pixel a frame.

use glam::Mat4;
use wgpu::util::DeviceExt;

use crate::pipeline::HDR_FORMAT;
use crate::post::{fullscreen_pass, fullscreen_pipeline};

/// WGSL source of the resolve pass.
pub(crate) const TAA_SHADER: &str = include_str!("shaders/taa.wgsl");

/// Format of a resolved frame: HDR colour with the view depth in alpha.
pub(crate) const TAA_FORMAT: wgpu::TextureFormat = HDR_FORMAT;

/// How much of a still surface's history a resolved pixel keeps. High enough
/// to settle an edge, low enough that a ghost is gone in a handful of frames.
pub const HISTORY_WEIGHT: f32 = 0.9;

/// What a frame's resolve needs: the projection it was drawn with, the
/// camera's depth range, and the textures to read.
#[derive(Debug, Clone, Copy)]
pub struct TaaFrame<'a> {
    /// This frame's view-projection without [`Taa::jitter`]: what the depth
    /// reprojection inverts, and what the next frame reprojects with.
    pub view_proj: Mat4,
    /// The camera's near plane.
    pub near: f32,
    /// The camera's far plane.
    pub far: f32,
    /// The frame's colour (HDR), as drawn.
    pub color: &'a wgpu::TextureView,
    /// The frame's depth buffer, the same resolution as `color`.
    pub depth: &'a wgpu::TextureView,
    /// The frame's motion vectors (`velocity.rs`): xy, each pixel's UV
    /// offset since the last frame. Zero where the pass covered nothing.
    pub motion: &'a wgpu::TextureView,
}

/// The resolve uniform (`TaaUniform` in taa.wgsl).
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct TaaUniform {
    view_proj: [[f32; 4]; 4],
    prev_view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    /// xy: pixels, zw: 1 / pixels.
    size: [f32; 4],
    /// x: history weight, y: 1 = the history is valid, z: near, w: far.
    params: [f32; 4],
}

/// The sub-pixel offset a frame renders with, in pixels, each in
/// `[-0.5, 0.5)`.
///
/// A Halton (2, 3) walk: it covers the pixel evenly in a few frames and runs
/// the same on every machine, so two runs of the same replay shake the same
/// way. Add it to the projection with [`crate::Camera3D::view_proj_jittered`].
#[must_use]
pub const fn jitter(frame: u64) -> [f32; 2] {
    let index = frame.wrapping_add(1);
    [halton(index, 2) - 0.5, halton(index, 3) - 0.5]
}

/// The radical inverse of `index` in `base`: the Halton sequence.
const fn halton(mut index: u64, base: u64) -> f32 {
    let mut fraction = 1.0f32;
    let mut out = 0.0f32;
    while index > 0 {
        fraction /= base as f32;
        out += fraction * (index % base) as f32;
        index /= base;
    }
    out
}

/// The resolve pass, its history and the camera it remembers.
pub struct Taa {
    layout: wgpu::BindGroupLayout,
    resolve: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    size: (u32, u32),
    /// Two resolved frames, read one and written the other.
    history: Option<[wgpu::Texture; 2]>,
    /// Which of them holds the last resolved frame.
    latest: usize,
    /// The frame count, which drives [`jitter`].
    frame: u64,
    prev_view_proj: Mat4,
    /// Whether the history holds a frame this camera can be resolved against.
    valid: bool,
}

impl Taa {
    /// Creates the pass. The textures follow with [`Taa::resize`], once the
    /// frame knows its size.
    #[must_use]
    pub fn new(device: &wgpu::Device) -> Self {
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                // The colour, depth and motion vectors are read with
                // `textureLoad`; only the history is sampled with a filter.
                sample_type: wgpu::TextureSampleType::Float {
                    filterable: binding == 3,
                },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("taa"),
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
                texture(1),
                texture(2),
                texture(3),
                texture(5),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("taa"),
            source: wgpu::ShaderSource::Wgsl(TAA_SHADER.into()),
        });
        let resolve = fullscreen_pipeline(
            device,
            &layout,
            &shader,
            "fs_resolve",
            TAA_FORMAT,
            None,
            None,
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("taa history"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });
        Self {
            layout,
            resolve,
            sampler,
            size: (0, 0),
            history: None,
            latest: 0,
            frame: 0,
            prev_view_proj: Mat4::IDENTITY,
            valid: false,
        }
    }

    /// The sub-pixel offset the next [`Taa::resolve`] expects the frame to
    /// have been rendered with, in pixels.
    #[must_use]
    pub const fn jitter(&self) -> [f32; 2] {
        jitter(self.frame)
    }

    /// Forgets the history's frame: the next resolve starts from scratch (a
    /// preset flip back and forth must not resolve against a stale image,
    /// but keeps the textures it already allocated).
    pub const fn invalidate(&mut self) {
        self.valid = false;
    }

    /// Drops the history's textures altogether (leaving the Beautiful
    /// preset): sixteen bits per pixel at the window's size is not worth
    /// holding on to while nothing resolves.
    pub fn release(&mut self) {
        self.history = None;
        self.size = (0, 0);
        self.valid = false;
    }

    /// Whether the history holds a frame worth resolving against (a resize
    /// or the first frame starts it over).
    #[must_use]
    pub const fn has_history(&self) -> bool {
        self.valid && self.history.is_some()
    }

    /// The (un-jittered) view-projection of the last resolved frame: what the
    /// motion-vector pass (`crate::velocity`) takes this frame's geometry back
    /// through to find where it was on screen.
    #[must_use]
    pub const fn previous_view_proj(&self) -> Mat4 {
        self.prev_view_proj
    }

    /// Sizes the history textures; a resize starts the history over.
    pub fn resize(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        if self.size == size && self.history.is_some() {
            return;
        }
        let create = |label: &str| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size.0.max(1),
                    height: size.1.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: TAA_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        self.size = size;
        self.history = Some([create("taa history a"), create("taa history b")]);
        self.valid = false;
    }

    /// Resolves this frame's colour against the last resolved frame and hands
    /// back the view to draw with; `None` until [`Taa::resize`] has been given
    /// a size.
    ///
    /// `frame.view_proj` is the camera's projection *without* the jitter
    /// ([`crate::Camera3D::view_proj`]), though the frame was rendered with
    /// [`crate::Camera3D::view_proj_jittered`] and [`Taa::jitter`]: the jitter
    /// only moves where this frame's samples land, so the history stays in
    /// the plain camera's space and a still camera gets a still picture.
    /// Reprojecting through the jittered projection would resample the
    /// history into each frame's nudge, and the picture would shake.
    pub fn resolve(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        frame: &TaaFrame<'_>,
    ) -> Option<wgpu::TextureView> {
        let view_proj = frame.view_proj;
        let history = self.history.as_ref()?;
        let read = history[self.latest].create_view(&wgpu::TextureViewDescriptor::default());
        let write = history[1 - self.latest].create_view(&wgpu::TextureViewDescriptor::default());
        let (width, height) = (self.size.0.max(1) as f32, self.size.1.max(1) as f32);
        let valid = if self.valid { 1.0 } else { 0.0 };
        let uniform = TaaUniform {
            view_proj: view_proj.to_cols_array_2d(),
            prev_view_proj: self.prev_view_proj.to_cols_array_2d(),
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            size: [width, height, 1.0 / width, 1.0 / height],
            params: [HISTORY_WEIGHT, valid, frame.near, frame.far],
        };
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("taa"),
            contents: bytemuck::bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("taa"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(frame.color),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(frame.depth),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&read),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(frame.motion),
                },
            ],
        });
        fullscreen_pass(
            encoder,
            "taa resolve",
            &write,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            &self.resolve,
            &bind,
        );
        self.latest = 1 - self.latest;
        self.valid = true;
        self.prev_view_proj = view_proj;
        self.frame = self.frame.wrapping_add(1);
        Some(write)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jitter_stays_inside_a_pixel() {
        for frame in 0..256 {
            let [x, y] = jitter(frame);
            assert!((-0.5..0.5).contains(&x), "frame {frame}: x {x}");
            assert!((-0.5..0.5).contains(&y), "frame {frame}: y {y}");
        }
    }

    #[test]
    fn jitter_walks_the_pixel_without_repeating() {
        let mut seen = Vec::new();
        for frame in 0..8 {
            let offset = jitter(frame);
            assert!(!seen.contains(&offset), "frame {frame} repeats {offset:?}");
            seen.push(offset);
        }
    }

    #[test]
    fn jitter_is_the_halton_sequence() {
        // 1/2, 1/3 then 1/4, 2/3 then 3/4, 1/9, each moved onto the pixel.
        let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
        let first = jitter(0);
        assert!(close(first[0], 0.0) && close(first[1], 1.0 / 3.0 - 0.5));
        let second = jitter(1);
        assert!(close(second[0], -0.25) && close(second[1], 2.0 / 3.0 - 0.5));
        let third = jitter(2);
        assert!(close(third[0], 0.25) && close(third[1], 1.0 / 9.0 - 0.5));
    }

    #[test]
    fn the_uniform_matches_the_shader() {
        // Three matrices and two vec4s, nothing padded in between.
        assert_eq!(std::mem::size_of::<TaaUniform>(), 3 * 64 + 32);
    }
}
