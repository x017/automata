//! GPU particles: emitters with thousands of particles simulated on the
//! GPU instead of the CPU.
//!
//! Each emitter's particles live in a pair of `Rgba32Float` textures (one
//! texel per particle: position and age, velocity and lifetime) and a
//! second pair to write the next step into (ping-pong). A full-screen
//! render pass moves them all, not a compute shader, so it runs on WebGL2
//! and GLES as well as Vulkan, Metal and DX12. The draw then reads each
//! particle back from the texture by instance index.
//!
//! The scene says what an emitter is doing with a [`GpuParticleEmitter`]
//! each frame — how long it's run and how many particles it has made in
//! all — and the renderer works out the step from what it saw last time,
//! so drawing the same frame twice moves nothing. Devices that can't
//! render into float textures report it
//! ([`crate::Renderer::supports_gpu_particles`]) and the scene simulates
//! on the CPU instead.

use std::collections::HashMap;

use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

use crate::particles::ParticleBlend;
use crate::texture::Texture;

/// How many samples the curve and colour tables of a
/// [`GpuParticleEmitter`] hold over a particle's life.
pub const GPU_PARTICLE_SAMPLES: usize = 32;

/// The most particles one GPU emitter keeps.
pub const MAX_GPU_PARTICLES: u32 = 65_536;

/// The format of the particle state textures.
const STATE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;

/// Particles per row of a state texture.
const STATE_WIDTH: u32 = 256;

/// Frames an emitter's state is kept without being drawn before it's let go.
const EVICT_AFTER: u64 = 120;

/// The longest step one frame takes (s): after a stall the particles slow
/// down instead of leaping.
const MAX_STEP: f32 = 0.1;

pub(crate) const GPU_PARTICLE_SHADER: &str = include_str!("shaders/gpu_particles.wgsl");

/// Where a GPU emitter's new particles start.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GpuEmitterShape {
    /// All at the emitter.
    #[default]
    Point,
    /// Inside a sphere of radius `shape_size[0]`, flying outward.
    Sphere,
    /// Inside a box of half-extents `shape_size`.
    Box,
    /// On a disc of radius `shape_size[0]` (a cone's base).
    Cone,
}

impl GpuEmitterShape {
    fn code(self) -> u32 {
        match self {
            Self::Point => 0,
            Self::Sphere => 1,
            Self::Box => 2,
            Self::Cone => 3,
        }
    }
}

/// How a GPU emitter's particles pick a cell of their sprite sheet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GpuFrameMode {
    /// One cell each, at random.
    #[default]
    Random,
    /// Cycling at the frames' `fps`, from a random cell.
    Fps,
    /// Through every cell once over its life.
    OverLife,
}

/// The cells of a sprite sheet a GPU emitter's particles show: `count`
/// cells from `first` (counting along rows) of a `grid` of columns x rows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpuParticleFrames {
    /// Columns and rows of the sheet.
    pub grid: [u32; 2],
    /// The first cell shown.
    pub first: u32,
    /// How many cells to pick from.
    pub count: u32,
    /// Cells per second ([`GpuFrameMode::Fps`]).
    pub fps: f32,
    /// How they're picked.
    pub mode: GpuFrameMode,
}

impl Default for GpuParticleFrames {
    fn default() -> Self {
        Self {
            grid: [1, 1],
            first: 0,
            count: 1,
            fps: 0.0,
            mode: GpuFrameMode::Random,
        }
    }
}

/// One GPU-simulated emitter, as a frame's [`crate::DrawList`] holds it.
///
/// `key` names it from frame to frame; `time` (seconds it's run) and
/// `spawned` (particles it's made in all) only ever grow — the renderer
/// steps by how much they grew since it last saw them, and starts the
/// emitter over if either goes back.
#[derive(Debug, Clone)]
pub struct GpuParticleEmitter {
    /// Which emitter this is (an entity's id, say).
    pub key: u64,
    /// The most particles it has alive at once (at most
    /// [`MAX_GPU_PARTICLES`]). New ones replace the oldest.
    pub capacity: u32,
    /// Seconds it has run.
    pub time: f32,
    /// Particles it has made since it started.
    pub spawned: u64,
    /// About how many are alive now (for the frame's particle budget).
    pub alive: u32,
    /// Its world transform.
    pub place: Mat4,
    /// Particles stay where they were made (`true`) or move with it.
    pub world_space: bool,
    /// Where new particles start.
    pub shape: GpuEmitterShape,
    /// The shape's size (m).
    pub shape_size: [f32; 3],
    /// How far from its up axis particles may leave (degrees).
    pub cone_angle: f32,
    /// Launch speed range (m/s).
    pub speed: [f32; 2],
    /// Lifetime range (s).
    pub lifetime: [f32; 2],
    /// Steady acceleration, world space: gravity and wind (m/s²).
    pub acceleration: Vec3,
    /// How fast they slow down.
    pub drag: f32,
    /// Turbulence strength and the size of its swirls (m).
    pub turbulence: [f32; 2],
    /// Swirl around the emitter's up axis, and pull towards it.
    pub vortex: f32,
    /// Pull towards the emitter (negative pushes away).
    pub attract: f32,
    /// Size at birth and death (m).
    pub size: [f32; 2],
    /// How much smaller than `size` particles may randomly be (0..1).
    pub size_spread: f32,
    /// Most spin (rad/s), either way.
    pub spin: f32,
    /// How much they stretch along their flight (s).
    pub stretch: f32,
    /// How far between `size[0]` and `size[1]` they are over life.
    pub size_curve: [f32; GPU_PARTICLE_SAMPLES],
    /// How fast they move over life (times their velocity).
    pub speed_curve: [f32; GPU_PARTICLE_SAMPLES],
    /// Their colour over life, alpha including fades.
    pub colors: [[f32; 4]; GPU_PARTICLE_SAMPLES],
    /// Blended over the scene or added to it.
    pub blend: ParticleBlend,
    /// Lit by the sun and lights.
    pub lit: bool,
    /// Soft fade where they meet the scene (m; 0 = hard).
    pub soft: f32,
    /// The sprite sheet (`None`: the built-in one).
    pub texture: Option<Texture>,
    /// The cells they show.
    pub frames: GpuParticleFrames,
    /// A sphere around every particle (world space: centre, radius):
    /// drawing is skipped while it's out of view (they keep moving).
    pub bounds: (Vec3, f32),
}

/// The uniforms of the simulation pass, as `Sim` in `gpu_particles.wgsl`.
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct SimUniform {
    place: [[f32; 4]; 4],
    counts: [u32; 4],
    seeds: [u32; 4],
    shape_size: [f32; 4],
    ranges: [f32; 4],
    steady: [f32; 4],
    forces: [f32; 4],
    center: [f32; 4],
    axis: [f32; 4],
    speed_curve: [f32; GPU_PARTICLE_SAMPLES],
}

/// The uniforms a GPU emitter draws with, as `GpuLook` in particles.wgsl.
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct LookUniform {
    to_world: [[f32; 4]; 4],
    sizes: [f32; 4],
    grid: [f32; 4],
    frames: [f32; 4],
    draw: [f32; 4],
    size_curve: [f32; GPU_PARTICLE_SAMPLES],
    colors: [[f32; 4]; GPU_PARTICLE_SAMPLES],
}

/// One emitter's particles on the GPU.
struct Sim {
    capacity: u32,
    width: u32,
    /// `[pair][pos_age, vel_life]`: the pair `current` holds the latest.
    textures: [[wgpu::TextureView; 2]; 2],
    current: usize,
    /// The emitter's `time` and `spawned` as last stepped to.
    time: f32,
    spawned: u64,
    /// The frame it was last drawn in.
    seen: u64,
}

/// One GPU emitter to draw this frame.
pub(crate) struct GpuRun {
    key: u64,
    instances: u32,
    pub(crate) additive: bool,
    lit: bool,
    soft: f32,
    texture: Option<Texture>,
    look: wgpu::Buffer,
}

/// What the renderer needs for GPU particles: the simulation pipeline,
/// every emitter's state, and the draw pipelines.
pub(crate) struct GpuParticles {
    supported: bool,
    update_layout: wgpu::BindGroupLayout,
    update: Option<wgpu::RenderPipeline>,
    draw_layout: wgpu::BindGroupLayout,
    draw_pipelines: Vec<(wgpu::TextureFormat, bool, wgpu::RenderPipeline)>,
    sims: HashMap<u64, Sim>,
    frame: u64,
}

/// Whether `device` can run GPU particles: it renders into two
/// `Rgba32Float` targets at once and reads them back in the vertex stage.
/// `AUTOMATA_GPU_PARTICLES=0` turns them off (everything simulates on the
/// CPU).
pub(crate) fn supported(adapter_float_targets: bool, limits: &wgpu::Limits) -> bool {
    if std::env::var("AUTOMATA_GPU_PARTICLES").is_ok_and(|v| v.trim() == "0") {
        return false;
    }
    adapter_float_targets
        && limits.max_color_attachments >= 2
        && limits.max_color_attachment_bytes_per_sample >= 32
        && limits.max_texture_dimension_2d >= STATE_WIDTH
        && limits.max_sampled_textures_per_shader_stage >= 4
}

/// The state texture size for `capacity` particles: `(width, height)`.
fn state_size(capacity: u32) -> (u32, u32) {
    let capacity = capacity.clamp(1, MAX_GPU_PARTICLES);
    let width = capacity.min(STATE_WIDTH);
    (width, capacity.div_ceil(width))
}

fn texture_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn uniform_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

impl GpuParticles {
    pub(crate) fn new(device: &wgpu::Device, supported: bool) -> Self {
        let update_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gpu particle update"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                texture_entry(1, wgpu::ShaderStages::FRAGMENT),
                texture_entry(2, wgpu::ShaderStages::FRAGMENT),
            ],
        });
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gpu particles"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                texture_entry(3, wgpu::ShaderStages::FRAGMENT),
                uniform_entry(4, wgpu::ShaderStages::VERTEX),
                texture_entry(5, wgpu::ShaderStages::VERTEX),
                texture_entry(6, wgpu::ShaderStages::VERTEX),
            ],
        });
        let update = supported.then(|| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("gpu particle update"),
                source: wgpu::ShaderSource::Wgsl(GPU_PARTICLE_SHADER.into()),
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("gpu particle update"),
                bind_group_layouts: &[Some(&update_layout)],
                immediate_size: 0,
            });
            let target = Some(wgpu::ColorTargetState {
                format: STATE_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("gpu particle update"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_fullscreen"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_update"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[target.clone(), target],
                }),
                multiview_mask: None,
                cache: None,
            })
        });
        Self {
            supported,
            update_layout,
            update,
            draw_layout,
            draw_pipelines: Vec::new(),
            sims: HashMap::new(),
            frame: 0,
        }
    }

    /// Whether this device simulates particles on the GPU.
    pub(crate) fn supported(&self) -> bool {
        self.supported
    }

    /// How many emitters have particles on the GPU now.
    pub(crate) fn live_emitters(&self) -> usize {
        self.sims.len()
    }

    /// Builds the draw pipelines for `format`.
    pub(crate) fn ensure(
        &mut self,
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        camera_layout: &wgpu::BindGroupLayout,
        light_layout: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
    ) {
        if !self.supported {
            return;
        }
        for additive in [false, true] {
            if self
                .draw_pipelines
                .iter()
                .any(|(f, a, _)| *f == format && *a == additive)
            {
                continue;
            }
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("gpu particles"),
                bind_group_layouts: &[
                    Some(camera_layout),
                    Some(&self.draw_layout),
                    None,
                    Some(light_layout),
                ],
                immediate_size: 0,
            });
            let pipeline = crate::particles::create_particle_pipeline(
                device,
                &layout,
                shader,
                "vs_gpu",
                &[],
                format,
                additive,
            );
            self.draw_pipelines.push((format, additive, pipeline));
        }
    }

    fn make_sim(device: &wgpu::Device, capacity: u32) -> Sim {
        let (width, height) = state_size(capacity);
        let view = |label| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: STATE_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        Sim {
            capacity: capacity.clamp(1, MAX_GPU_PARTICLES),
            width,
            textures: [
                [view("particles pos/age A"), view("particles vel/life A")],
                [view("particles pos/age B"), view("particles vel/life B")],
            ],
            current: 0,
            time: 0.0,
            spawned: 0,
            seen: 0,
        }
    }

    /// Steps every emitter in `emitters` on the GPU (one submission ahead
    /// of the frame's) and returns what to draw: those `camera` can see
    /// through a `viewport`, each thinned by `keep` (0..1, the frame's
    /// particle budget). Emitters missing for a while are let go.
    #[allow(clippy::too_many_lines)] // one pass over the emitters
    pub(crate) fn simulate(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        emitters: &[GpuParticleEmitter],
        camera: &crate::Camera3D,
        viewport: (u32, u32),
        keep: f32,
    ) -> Vec<GpuRun> {
        self.frame += 1;
        let frame = self.frame;
        self.sims.retain(|_, s| frame - s.seen < EVICT_AFTER);
        let Some(update) = self.update.as_ref().filter(|_| !emitters.is_empty()) else {
            return Vec::new();
        };
        let view_proj = camera.view_proj(viewport);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("gpu particles"),
        });
        let mut runs = Vec::new();
        for e in emitters {
            let capacity = e.capacity.clamp(1, MAX_GPU_PARTICLES);
            let restart = self
                .sims
                .get(&e.key)
                .is_none_or(|s| s.capacity != capacity || e.time < s.time || e.spawned < s.spawned);
            if restart {
                let sim = Self::make_sim(device, capacity);
                clear(&mut encoder, &sim.textures[0]);
                self.sims.insert(e.key, sim);
            }
            let Some(sim) = self.sims.get_mut(&e.key) else {
                continue;
            };
            sim.seen = frame;
            let dt = (e.time - sim.time).clamp(0.0, MAX_STEP);
            #[allow(clippy::cast_possible_truncation)] // at most the capacity
            let new = (e.spawned - sim.spawned).min(u64::from(capacity)) as u32;
            if dt > 0.0 || new > 0 {
                #[allow(clippy::cast_possible_truncation)] // ring position, index bits
                let uniform = sim_uniform(
                    e,
                    (sim.capacity, sim.width),
                    (sim.spawned % u64::from(capacity)) as u32,
                    new,
                    sim.spawned as u32,
                    dt,
                );
                let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("gpu particle step"),
                    contents: bytemuck::bytes_of(&uniform),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
                let [read, write] = if sim.current == 0 { [0, 1] } else { [1, 0] };
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("gpu particle step"),
                    layout: &self.update_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&sim.textures[read][0]),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&sim.textures[read][1]),
                        },
                    ],
                });
                {
                    let attachment = |view| {
                        Some(wgpu::RenderPassColorAttachment {
                            view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                store: wgpu::StoreOp::Store,
                            },
                        })
                    };
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("gpu particle step"),
                        color_attachments: &[
                            attachment(&sim.textures[write][0]),
                            attachment(&sim.textures[write][1]),
                        ],
                        ..wgpu::RenderPassDescriptor::default()
                    });
                    pass.set_pipeline(update);
                    pass.set_bind_group(0, &bind, &[]);
                    pass.draw(0..3, 0..1);
                }
                sim.current = write;
                sim.time = e.time;
                sim.spawned = e.spawned;
            } else if e.time > sim.time {
                sim.time = e.time;
            }
            if !crate::camera::sphere_in_frustum(&view_proj, e.bounds.0, e.bounds.1) {
                continue;
            }
            let stride = stride_for(keep);
            let look = look_uniform(e, sim.width, stride);
            runs.push(GpuRun {
                key: e.key,
                instances: capacity.div_ceil(stride),
                additive: e.blend == ParticleBlend::Additive,
                lit: e.lit,
                soft: e.soft,
                texture: e.texture.clone(),
                look: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("gpu particle look"),
                    contents: bytemuck::bytes_of(&look),
                    usage: wgpu::BufferUsages::UNIFORM,
                }),
            });
        }
        queue.submit([encoder.finish()]);
        runs
    }

    /// Draws `runs` into `pass` (as [`crate::particles::Particles::record`]
    /// does its batches): additive ones after the rest.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record(
        &self,
        device: &wgpu::Device,
        pass: &mut wgpu::RenderPass<'_>,
        runs: &[GpuRun],
        format: wgpu::TextureFormat,
        axes: (Vec3, Vec3),
        sheet: &Texture,
        depth: &wgpu::TextureView,
        soft: bool,
    ) {
        let (right, up) = axes;
        let ordered = runs
            .iter()
            .filter(|r| !r.additive)
            .chain(runs.iter().filter(|r| r.additive));
        for run in ordered {
            let (Some(sim), Some((_, _, pipeline))) = (
                self.sims.get(&run.key),
                self.draw_pipelines
                    .iter()
                    .find(|(f, a, _)| *f == format && *a == run.additive),
            ) else {
                continue;
            };
            let uniform = [
                right.x,
                right.y,
                right.z,
                if soft { run.soft.max(0.0) } else { 0.0 },
                up.x,
                up.y,
                up.z,
                if run.lit { 1.0 } else { 0.0 },
            ];
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("gpu particle batch"),
                contents: bytemuck::cast_slice(&uniform),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let texture = run.texture.as_ref().unwrap_or(sheet);
            let state = &sim.textures[sim.current];
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("gpu particles"),
                layout: &self.draw_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&texture.inner.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&texture.inner.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(depth),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: run.look.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(&state[0]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::TextureView(&state[1]),
                    },
                ],
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(1, &bind, &[]);
            pass.draw(0..4, 0..run.instances);
        }
    }
}

/// Clears a fresh state pair to "every particle dead" (age 1, life 0).
fn clear(encoder: &mut wgpu::CommandEncoder, pair: &[wgpu::TextureView; 2]) {
    let attachment = |view, color| {
        Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(color),
                store: wgpu::StoreOp::Store,
            },
        })
    };
    let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("gpu particles clear"),
        color_attachments: &[
            attachment(
                &pair[0],
                wgpu::Color {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0,
                },
            ),
            attachment(&pair[1], wgpu::Color::TRANSPARENT),
        ],
        ..wgpu::RenderPassDescriptor::default()
    });
}

/// Draw every `stride`th particle to keep `keep` (0..1) of them.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // small, positive
fn stride_for(keep: f32) -> u32 {
    if keep >= 1.0 || keep.is_nan() {
        1
    } else {
        (1.0 / keep.max(1.0 / 64.0)).ceil() as u32
    }
}

/// The simulation step's uniforms: `new` particles into the slots from
/// `cursor`, the first of them the emitter's `first`th, over `dt` seconds.
fn sim_uniform(
    e: &GpuParticleEmitter,
    (capacity, width): (u32, u32),
    cursor: u32,
    new: u32,
    first: u32,
    dt: f32,
) -> SimUniform {
    // Forces and the vortex work in the particles' space.
    let to_local = if e.world_space {
        Mat4::IDENTITY
    } else {
        e.place.inverse()
    };
    let steady = to_local.transform_vector3(e.acceleration);
    let (center, axis) = if e.world_space {
        (
            e.place.transform_point3(Vec3::ZERO),
            e.place.transform_vector3(Vec3::Y).normalize_or(Vec3::Y),
        )
    } else {
        (Vec3::ZERO, Vec3::Y)
    };
    let keep = 1.0 / (1.0 + e.drag.max(0.0) * dt);
    SimUniform {
        place: e.place.to_cols_array_2d(),
        counts: [capacity, width, cursor, new],
        seeds: [first, e.shape.code(), u32::from(e.world_space), 0],
        shape_size: [
            e.shape_size[0],
            e.shape_size[1],
            e.shape_size[2],
            e.cone_angle.clamp(0.0, 180.0).to_radians().cos(),
        ],
        ranges: [e.speed[0], e.speed[1], e.lifetime[0], e.lifetime[1]],
        steady: [steady.x, steady.y, steady.z, keep],
        forces: [
            e.turbulence[0].max(0.0),
            1.0 / e.turbulence[1].max(0.01),
            e.vortex,
            e.attract,
        ],
        center: [center.x, center.y, center.z, dt],
        axis: [axis.x, axis.y, axis.z, e.time],
        speed_curve: e.speed_curve,
    }
}

/// How an emitter draws: its tables, sheet and thinning.
#[allow(clippy::cast_precision_loss)] // small counts
fn look_uniform(e: &GpuParticleEmitter, width: u32, stride: u32) -> LookUniform {
    let to_world = if e.world_space {
        Mat4::IDENTITY
    } else {
        e.place
    };
    let f = e.frames;
    LookUniform {
        to_world: to_world.to_cols_array_2d(),
        sizes: [e.size[0], e.size[1], e.stretch, e.size_spread],
        grid: [
            f.grid[0].max(1) as f32,
            f.grid[1].max(1) as f32,
            f.first as f32,
            f.count.max(1) as f32,
        ],
        frames: [
            f.fps,
            match f.mode {
                GpuFrameMode::Random => 0.0,
                GpuFrameMode::Fps => 1.0,
                GpuFrameMode::OverLife => 2.0,
            },
            e.spin,
            width as f32,
        ],
        draw: [stride.max(1) as f32, 0.0, 0.0, 0.0],
        size_curve: e.size_curve,
        colors: e.colors,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Rust uniforms are byte for byte the WGSL structs: same size,
    /// whole 16-byte rows.
    #[test]
    fn uniforms_match_the_shaders() {
        let size_of = |source: &str, name: &str| {
            let module = naga::front::wgsl::parse_str(source).unwrap();
            let mut layouter = naga::proc::Layouter::default();
            layouter.update(module.to_ctx()).unwrap();
            let (handle, _) = module
                .types
                .iter()
                .find(|(_, t)| t.name.as_deref() == Some(name))
                .unwrap();
            layouter[handle].size as usize
        };
        assert_eq!(
            size_of(GPU_PARTICLE_SHADER, "Sim"),
            std::mem::size_of::<SimUniform>()
        );
        assert_eq!(
            size_of(crate::particles::PARTICLE_SHADER, "GpuLook"),
            std::mem::size_of::<LookUniform>()
        );
        assert_eq!(std::mem::size_of::<SimUniform>() % 16, 0);
        assert_eq!(std::mem::size_of::<LookUniform>() % 16, 0);
    }

    #[test]
    fn state_textures_fit_the_capacity() {
        assert_eq!(state_size(1), (1, 1));
        assert_eq!(state_size(100), (100, 1));
        assert_eq!(state_size(256), (256, 1));
        assert_eq!(state_size(257), (256, 2));
        assert_eq!(state_size(MAX_GPU_PARTICLES), (256, 256));
        assert_eq!(state_size(MAX_GPU_PARTICLES * 4), (256, 256));
        assert_eq!(state_size(0), (1, 1));
    }

    #[test]
    fn thinning_keeps_about_the_share_asked_for() {
        assert_eq!(stride_for(1.0), 1);
        assert_eq!(stride_for(2.0), 1);
        assert_eq!(stride_for(0.5), 2);
        assert_eq!(stride_for(0.3), 4);
        assert_eq!(stride_for(0.0), 64);
        assert_eq!(stride_for(f32::NAN), 1);
    }

    #[test]
    fn devices_without_float_targets_simulate_on_the_cpu() {
        let limits = wgpu::Limits::downlevel_webgl2_defaults();
        assert!(supported(true, &limits) || std::env::var("AUTOMATA_GPU_PARTICLES").is_ok());
        assert!(!supported(false, &limits));
        let narrow = wgpu::Limits {
            max_color_attachment_bytes_per_sample: 16,
            ..limits
        };
        assert!(!supported(true, &narrow));
    }

    #[test]
    fn the_step_works_in_the_particles_space() {
        let e = GpuParticleEmitter {
            place: Mat4::from_translation(Vec3::new(5.0, 0.0, 0.0))
                * Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2),
            acceleration: Vec3::new(0.0, -9.8, 0.0),
            drag: 1.0,
            ..test_emitter()
        };
        let sim = (8, 8);
        let u = sim_uniform(&e, sim, 3, 2, 11, 0.5);
        assert_eq!(u.counts, [8, 8, 3, 2]);
        assert_eq!(u.seeds[0], 11);
        // Local space: gravity turned into the emitter's frame (its +X is
        // the world's up after the turn).
        assert!((u.steady[0] + 9.8).abs() < 1e-4, "{:?}", u.steady);
        assert!((u.steady[3] - 1.0 / 1.5).abs() < 1e-6);
        assert_eq!(u.center[3], 0.5);
        let world = sim_uniform(
            &GpuParticleEmitter {
                world_space: true,
                ..e
            },
            sim,
            0,
            0,
            0,
            0.1,
        );
        assert!((world.steady[1] + 9.8).abs() < 1e-4);
        assert!((world.center[0] - 5.0).abs() < 1e-5);
        assert!((world.axis[0] + 1.0).abs() < 1e-5, "{:?}", world.axis);
    }

    fn test_emitter() -> GpuParticleEmitter {
        GpuParticleEmitter {
            key: 1,
            capacity: 8,
            time: 0.0,
            spawned: 0,
            alive: 0,
            place: Mat4::IDENTITY,
            world_space: false,
            shape: GpuEmitterShape::Point,
            shape_size: [0.0; 3],
            cone_angle: 30.0,
            speed: [1.0, 2.0],
            lifetime: [1.0, 2.0],
            acceleration: Vec3::ZERO,
            drag: 0.0,
            turbulence: [0.0, 1.0],
            vortex: 0.0,
            attract: 0.0,
            size: [0.1, 0.2],
            size_spread: 0.0,
            spin: 0.0,
            stretch: 0.0,
            size_curve: [0.0; GPU_PARTICLE_SAMPLES],
            speed_curve: [1.0; GPU_PARTICLE_SAMPLES],
            colors: [[1.0; 4]; GPU_PARTICLE_SAMPLES],
            blend: ParticleBlend::Additive,
            lit: false,
            soft: 0.0,
            texture: None,
            frames: GpuParticleFrames::default(),
            bounds: (Vec3::ZERO, 1.0),
        }
    }
}
