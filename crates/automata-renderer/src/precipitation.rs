//! Rain, snow and dust falling around the camera, and lightning bolts
//! (`weather.wgsl`): one instanced draw a frame, every drop placed in the
//! vertex shader from its index and the time.

use bytemuck::{Pod, Zeroable};

use crate::pipeline::{HDR_DEPTH_FORMAT, HDR_FORMAT};
use crate::{GraphicsQuality, Weather};

/// WGSL source of the weather shader (with the shared lighting code).
pub(crate) const WEATHER_SHADER: &str = concat!(
    include_str!("shaders/tonemap.wgsl"),
    include_str!("shaders/common.wgsl"),
    include_str!("shaders/weather.wgsl")
);

/// Segments in a lightning bolt.
const BOLT_SEGMENTS: u32 = 20;

/// The weather shader's uniform (`Precip` in weather.wgsl).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Pod, Zeroable)]
pub(crate) struct PrecipUniform {
    pub box_: [f32; 4],
    pub amounts: [f32; 4],
    pub wind: [f32; 4],
    pub counts: [f32; 4],
    pub dust_color: [f32; 4],
    pub strike: [f32; 4],
    pub cam_right: [f32; 4],
    pub cam_up: [f32; 4],
}

/// How much weather a preset draws: the most rain, snow and dust drops,
/// the box's half size (m), and whether rain is screen streaks instead.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PrecipBudget {
    pub rain: u32,
    pub snow: u32,
    pub dust: u32,
    pub half: f32,
    pub screen_rain: bool,
}

impl PrecipBudget {
    pub(crate) fn for_quality(quality: GraphicsQuality) -> Self {
        let (rain, snow, dust, half) = match quality {
            GraphicsQuality::Low => (500, 1500, 1200, 12.0),
            GraphicsQuality::Medium => (6000, 5000, 4000, 15.0),
            GraphicsQuality::High => (12_000, 9000, 7000, 18.0),
            GraphicsQuality::Ultra | GraphicsQuality::Beautiful => (20_000, 14_000, 10_000, 20.0),
        };
        Self {
            rain,
            snow,
            dust,
            half,
            screen_rain: quality == GraphicsQuality::Low,
        }
    }
}

/// What a frame's weather draws: the uniform and how many instances.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PrecipFrame {
    pub uniform: PrecipUniform,
    pub instances: u32,
}

/// Works out a frame's precipitation: `weather` around `camera` at `time`
/// with the wind blowing along `wind` (m/s), within `budget`. `None` when
/// nothing falls and no bolt shows.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub(crate) fn precip_frame(
    weather: &Weather,
    camera: &crate::Camera3D,
    wind: glam::Vec3,
    time: f32,
    budget: PrecipBudget,
) -> Option<PrecipFrame> {
    let scale = |n: u32, amount: f32| (n as f32 * amount.clamp(0.0, 1.0)).round() as u32;
    let rain = scale(budget.rain, weather.rain);
    let snow = scale(budget.snow, weather.snow);
    let dust = scale(budget.dust, weather.dust);
    let bolt = weather.flash > 0.05 && weather.lightning > 0.0;
    let segments = if bolt { BOLT_SEGMENTS } else { 0 };
    let instances = rain + snow + dust + segments;
    if instances == 0 {
        return None;
    }
    let (right, up) = crate::particles::billboard_axes(camera);
    // The bolt: where the scene says, but inside the camera's far plane.
    let eye = camera.position;
    let [sx, sz, seed] = weather.strike;
    let mut foot = glam::Vec3::new(sx, eye.y - 15.0, sz);
    let reach = (camera.far * 0.85).max(10.0);
    let flat = glam::Vec3::new(foot.x - eye.x, 0.0, foot.z - eye.z);
    if flat.length() > reach {
        foot = glam::Vec3::new(eye.x, foot.y, eye.z) + flat.normalize() * reach;
    }
    let height = (reach * 0.8).clamp(40.0, 260.0);
    // Wrap the time so the drops' lattice stays precise in long sessions.
    let t = time % 3600.0;
    Some(PrecipFrame {
        uniform: PrecipUniform {
            box_: [eye.x, eye.y, eye.z, budget.half],
            amounts: [weather.rain, weather.snow, weather.dust, t],
            wind: [
                wind.x,
                wind.y,
                wind.z,
                f32::from(u8::from(budget.screen_rain)),
            ],
            counts: [rain as f32, snow as f32, dust as f32, segments as f32],
            dust_color: [
                weather.haze_color[0],
                weather.haze_color[1],
                weather.haze_color[2],
                seed,
            ],
            strike: [foot.x, foot.y, foot.z, weather.flash.clamp(0.0, 2.0)],
            cam_right: [right.x, right.y, right.z, 0.0],
            cam_up: [up.x, up.y, up.z, height],
        },
        instances,
    })
}

/// The weather pipelines and their uniform.
pub(crate) struct Precipitation {
    shader: wgpu::ShaderModule,
    layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
    pipelines: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
}

impl Precipitation {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("weather"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("weather"),
            source: wgpu::ShaderSource::Wgsl(WEATHER_SHADER.into()),
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("weather"),
            size: std::mem::size_of::<PrecipUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("weather"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        Self {
            shader,
            layout,
            uniform,
            bind,
            pipelines: Vec::new(),
        }
    }

    /// Builds the pipeline a frame drawing into `format` needs.
    pub(crate) fn ensure(
        &mut self,
        device: &wgpu::Device,
        camera_layout: &wgpu::BindGroupLayout,
        light_layout: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
    ) {
        if self.pipelines.iter().any(|(f, _)| *f == format) {
            return;
        }
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("weather"),
            bind_group_layouts: &[
                Some(camera_layout),
                Some(&self.layout),
                None,
                Some(light_layout),
            ],
            immediate_size: 0,
        });
        let hdr = format == HDR_FORMAT;
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("weather"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..wgpu::PrimitiveState::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: if hdr {
                    HDR_DEPTH_FORMAT
                } else {
                    crate::renderer::DEPTH_FORMAT
                },
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some(if hdr { "fs_hdr" } else { "fs_ldr" }),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.push((format, pipeline));
    }

    /// Uploads a frame's precipitation.
    pub(crate) fn upload(&self, queue: &wgpu::Queue, frame: &PrecipFrame) {
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&frame.uniform));
    }

    /// Records the frame's precipitation into `pass` (drawing into
    /// `format`, the depth attached read-only).
    pub(crate) fn record(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        frame: &PrecipFrame,
        format: wgpu::TextureFormat,
        camera_bind: &wgpu::BindGroup,
        light_bind: &wgpu::BindGroup,
    ) {
        let Some((_, pipeline)) = self.pipelines.iter().find(|(f, _)| *f == format) else {
            return;
        };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, camera_bind, &[]);
        pass.set_bind_group(1, &self.bind, &[]);
        pass.set_bind_group(3, light_bind, &[]);
        pass.draw(0..6, 0..frame.instances);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> crate::Camera3D {
        crate::Camera3D {
            position: glam::Vec3::new(0.0, 2.0, 0.0),
            target: glam::Vec3::new(0.0, 2.0, -1.0),
            ..crate::Camera3D::default()
        }
    }

    #[test]
    fn clear_weather_draws_nothing_and_rain_scales_with_quality() {
        let budget = PrecipBudget::for_quality(GraphicsQuality::High);
        let clear = Weather::default();
        assert!(precip_frame(&clear, &camera(), glam::Vec3::ZERO, 1.0, budget).is_none());
        let rain = Weather::preset("rain").unwrap();
        let f = precip_frame(&rain, &camera(), glam::Vec3::X, 1.0, budget).unwrap();
        assert_eq!(f.instances, 7200, "60% of High's 12000");
        assert!(f.uniform.wind[3] < 0.5, "world drops above Low");
        let low = PrecipBudget::for_quality(GraphicsQuality::Low);
        let f = precip_frame(&rain, &camera(), glam::Vec3::X, 1.0, low).unwrap();
        assert!(f.uniform.wind[3] > 0.5, "Low swaps rain for screen streaks");
        let medium = PrecipBudget::for_quality(GraphicsQuality::Medium);
        let ultra = PrecipBudget::for_quality(GraphicsQuality::Ultra);
        assert!(medium.rain < budget.rain && budget.rain < ultra.rain);
    }

    /// The size naga gives the uniform variable `name` in `source`.
    fn wgsl_uniform_size(source: &str, name: &str) -> u32 {
        let module = naga::front::wgsl::parse_str(source).unwrap();
        let mut layouter = naga::proc::Layouter::default();
        layouter.update(module.to_ctx()).unwrap();
        let (_, var) = module
            .global_variables
            .iter()
            .find(|(_, v)| v.name.as_deref() == Some(name))
            .unwrap();
        layouter[var.ty].size
    }

    #[test]
    fn the_rust_uniforms_match_the_shaders() {
        assert_eq!(
            wgsl_uniform_size(WEATHER_SHADER, "precip") as usize,
            std::mem::size_of::<PrecipUniform>()
        );
        assert_eq!(
            wgsl_uniform_size(WEATHER_SHADER, "light") as usize,
            std::mem::size_of::<crate::light::LightUniform>()
        );
    }

    #[test]
    fn a_flash_adds_a_bolt_inside_the_far_plane() {
        let budget = PrecipBudget::for_quality(GraphicsQuality::Medium);
        let mut storm = Weather {
            rain: 0.0,
            ..Weather::preset("storm").unwrap()
        };
        assert!(precip_frame(&storm, &camera(), glam::Vec3::ZERO, 0.0, budget).is_none());
        storm.flash = 1.0;
        storm.strike = [5000.0, 0.0, 7.0];
        let cam = camera();
        let f = precip_frame(&storm, &cam, glam::Vec3::ZERO, 0.0, budget).unwrap();
        assert_eq!(f.instances, BOLT_SEGMENTS);
        let foot = glam::Vec2::new(f.uniform.strike[0], f.uniform.strike[2]);
        assert!(foot.length() <= cam.far * 0.85 + 1e-3);
        assert!((f.uniform.dust_color[3] - 7.0).abs() < 1e-6, "the seed");
    }
}
