//! Screen-space global illumination for the Beautiful preset (shader:
//! `shaders/ssgi.wgsl`).
//!
//! One half-resolution pass marches short cosine-weighted rays from each
//! pixel's view position through the depth buffer and gathers the colour of
//! the surfaces they run into: the light those surfaces throw back. A
//! depth-aware blur smooths the result and the post resolve adds it to the
//! scene (`post.wgsl`'s `fs_resolve`), scaled by
//! [`Environment::global_illumination`](crate::Environment::global_illumination)
//! and by [`GI_ALBEDO`] — a neutral albedo, because the engine keeps no
//! material buffer for the frame to read the real one from.
//!
//! What it does not do: surfaces off screen cannot bounce (that is what
//! light probes would add), and the gather is one bounce and diffuse only.

use wgpu::util::DeviceExt;

use crate::post::{fullscreen_pass, fullscreen_pipeline};

/// WGSL source of the bounce-light passes.
pub(crate) const SSGI_SHADER: &str = include_str!("shaders/ssgi.wgsl");

/// The bounced-light texture: rgb the gathered radiance, a the view depth
/// (for the depth-aware blur).
pub(crate) const SSGI_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// How far from a surface bounced light is gathered (m). Short on purpose:
/// the near field is where screen-space GI is both right and visible.
pub(crate) const GI_RADIUS: f32 = 4.0;

/// How far past a surface a sample counts as having hit it (m).
pub(crate) const GI_BIAS: f32 = 0.05;

/// The share of the gathered light a surface reflects: a neutral albedo for
/// materials the frame can't ask about. Multiplied by the environment's
/// strength and applied in the resolve.
pub(crate) const GI_ALBEDO: f32 = 0.45;

/// What a frame's bounce pass needs to know.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SsgiFrame {
    pub camera: crate::Camera3D,
}

/// Size-dependent textures.
pub(crate) struct SsgiTargets {
    size: (u32, u32),
    /// Half resolution: the raw gather, then (after both blurs) the final.
    out: wgpu::Texture,
    /// Half resolution: between the two blur directions.
    tmp: wgpu::Texture,
}

/// The bounce-light passes and their targets.
pub(crate) struct Ssgi {
    layout: wgpu::BindGroupLayout,
    march: wgpu::RenderPipeline,
    blur: wgpu::RenderPipeline,
    pub targets: Option<SsgiTargets>,
}

impl Ssgi {
    pub fn new(device: &wgpu::Device) -> Self {
        let unfilterable = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                // Read with textureLoad: GLSL (WebGL2) can't read depth, or
                // an unfilterable format, through a sampler.
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ssgi"),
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
                unfilterable(1),
                unfilterable(2),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ssgi"),
            source: wgpu::ShaderSource::Wgsl(SSGI_SHADER.into()),
        });
        let pipeline =
            |entry| fullscreen_pipeline(device, &layout, &shader, entry, SSGI_FORMAT, None, None);
        let (march, blur) = (pipeline("fs_march"), pipeline("fs_blur"));
        Self {
            layout,
            march,
            blur,
            targets: None,
        }
    }

    /// Makes sure the targets match the viewport `size`.
    pub fn ensure(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        use wgpu::TextureUsages as U;
        let size = (size.0.max(1), size.1.max(1));
        if self.targets.as_ref().map(|t| t.size) == Some(size) {
            return;
        }
        let half = half_size(size);
        let texture = |label, (w, h): (u32, u32)| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: SSGI_FORMAT,
                usage: U::RENDER_ATTACHMENT | U::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        self.targets = Some(SsgiTargets {
            size,
            out: texture("ssgi", half),
            tmp: texture("ssgi blur", half),
        });
    }

    /// Frees the targets (when leaving the Beautiful preset, or turning
    /// bounce light off).
    pub fn release(&mut self) {
        self.targets = None;
    }

    /// The finished bounce-light texture the resolve adds in.
    pub fn output_view(&self) -> Option<wgpu::TextureView> {
        self.targets
            .as_ref()
            .map(|t| t.out.create_view(&wgpu::TextureViewDescriptor::default()))
    }

    /// Records the gather and both blurs, from the frame's lit scene
    /// (`scene`, the HDR target) and its depth.
    pub fn record(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        frame: &SsgiFrame,
        scene: &wgpu::TextureView,
        depth: &wgpu::TextureView,
    ) {
        let Some(t) = &self.targets else {
            return;
        };
        let view = |tex: &wgpu::Texture| tex.create_view(&wgpu::TextureViewDescriptor::default());
        let (out, tmp) = (view(&t.out), view(&t.tmp));
        let base = uniform(frame, t.size);
        let bind = |src: &wgpu::TextureView, depth: &wgpu::TextureView, step: [f32; 2]| {
            let mut u = base;
            u.size[2] = step[0];
            u.size[3] = step[1];
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("ssgi"),
                contents: bytemuck::bytes_of(&u),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ssgi"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(depth),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(src),
                    },
                ],
            })
        };
        let load = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
        // The gather reads the frame's lit scene and its depth; the blurs
        // then work between `out` and `tmp`.
        fullscreen_pass(
            encoder,
            "ssgi",
            &out,
            load,
            &self.march,
            &bind(scene, depth, [0.0, 0.0]),
        );
        fullscreen_pass(
            encoder,
            "ssgi blur x",
            &tmp,
            load,
            &self.blur,
            &bind(&out, depth, [1.0, 0.0]),
        );
        fullscreen_pass(
            encoder,
            "ssgi blur y",
            &out,
            load,
            &self.blur,
            &bind(&tmp, depth, [0.0, 1.0]),
        );
    }
}

/// Half the viewport, rounded up so every full-resolution pixel pair has
/// a texel.
fn half_size(size: (u32, u32)) -> (u32, u32) {
    (size.0.div_ceil(2).max(1), size.1.div_ceil(2).max(1))
}

fn uniform(frame: &SsgiFrame, size: (u32, u32)) -> SsgiUniform {
    let cam = frame.camera;
    let aspect = size.0 as f32 / size.1.max(1) as f32;
    let forward = (cam.target - cam.position)
        .try_normalize()
        .unwrap_or(glam::Vec3::NEG_Z);
    let right = forward
        .cross(cam.up)
        .try_normalize()
        .unwrap_or(glam::Vec3::X);
    let up = right.cross(forward);
    let tan = (cam.fov_y_degrees * 0.5).to_radians().tan();
    let p = cam.position;
    let r = right * tan * aspect;
    let u = up * tan;
    SsgiUniform {
        view_proj: cam.view_proj(size).to_cols_array(),
        camera: [p.x, p.y, p.z, cam.near],
        forward: [forward.x, forward.y, forward.z, cam.far],
        right: [r.x, r.y, r.z, GI_RADIUS],
        up: [u.x, u.y, u.z, GI_BIAS],
        size: [size.0 as f32, size.1 as f32, 0.0, 0.0],
        params: [0.0, 0.0, 0.0, 0.0],
    }
}

/// The gather's uniform (`SsgiUniform` in ssgi.wgsl).
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SsgiUniform {
    view_proj: [f32; 16],
    camera: [f32; 4],
    forward: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    size: [f32; 4],
    params: [f32; 4],
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_uniform_matches_the_shader_layout() {
        assert_eq!(std::mem::size_of::<SsgiUniform>(), 160);
        assert_eq!(std::mem::size_of::<SsgiUniform>() % 16, 0);
    }

    #[test]
    fn half_size_rounds_up() {
        assert_eq!(half_size((1280, 720)), (640, 360));
        assert_eq!(half_size((5, 3)), (3, 2));
        assert_eq!(half_size((1, 1)), (1, 1));
    }

    #[test]
    fn the_view_rays_reach_the_screen_corners() {
        let frame = SsgiFrame {
            camera: crate::Camera3D::default(),
        };
        let u = uniform(&frame, (200, 100));
        let v = |a: [f32; 4]| glam::Vec3::new(a[0], a[1], a[2]);
        let corner = v(u.camera) + (v(u.forward) + v(u.right) + v(u.up)) * 10.0;
        let clip = frame.camera.view_proj((200, 100)) * corner.extend(1.0);
        let ndc = clip.truncate() / clip.w;
        assert!(
            (ndc.x - 1.0).abs() < 1e-4 && (ndc.y - 1.0).abs() < 1e-4,
            "{ndc}"
        );
        assert_eq!(u.right[3], GI_RADIUS);
    }

    /// The bias has to be far under the gather radius, or short rays would
    /// count as hits on the surface they start from.
    #[test]
    fn the_bias_is_far_under_the_radius() {
        const {
            assert!(GI_BIAS * 10.0 < GI_RADIUS);
            assert!(GI_ALBEDO > 0.0 && GI_ALBEDO < 1.0);
        }
    }
}
