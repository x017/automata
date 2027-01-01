//! AUTOMATA rendering system.
//!
//! Phase 2 delivered the GPU device, surface, and frame presentation.
//! Phase 3 adds the rendering foundation on top: shaders, vertex/index
//! buffers, textures, materials, cameras, and 2D/3D drawing via
//! [`Renderer`] + [`DrawList`].
//!
//! The crate is built on [`wgpu`] and never exposes `unsafe` code. Public
//! API types that originate in `wgpu` (such as [`Color`]) are re-exported so
//! that simple consumers do not need a direct `wgpu` dependency.

mod batch;
pub mod bidi;
mod camera;
pub mod camera_aim;
mod cluster;
mod composite;
mod compressed;
mod context;
mod culling;
mod draw;
mod environment;
mod error;
mod gpu_particles;
pub mod graph;
mod grass;
mod light;
mod material;
mod mesh;
mod particles;
mod pipeline;
mod post;
mod post_shader;
mod precipitation;
pub mod probe;
mod quality;
mod renderer;
mod shader;
mod shadow;
pub mod shapes;
mod ssao;
mod ssgi;
mod style;
pub mod taa;
pub mod text;
mod texture;
mod timing;
pub mod vector;
mod velocity;
mod water;
mod weather;

pub use camera::{Camera2D, Camera3D};
pub use camera_aim::{GroupFraming, GroupTarget, PickStep, TargetPick};
pub use compressed::{encode, mip_count, BlockFormat, CompressedImage};
pub use context::{probe_gpu, GpuSummary, RenderContext};
pub use draw::{DrawList, MeshLod, Sprite};
pub use environment::{Environment, PostEffects, Tonemapping};
pub use error::{Error, Result};
pub use gpu_particles::{
    GpuEmitterShape, GpuFrameMode, GpuParticleEmitter, GpuParticleFrames, GPU_PARTICLE_SAMPLES,
    MAX_GPU_PARTICLES,
};
pub use grass::{
    blade_mesh as grass_blade_mesh, drawn_blades as grass_drawn_blades, keep_at as grass_keep_at,
    GrassBlade, GrassChunk, GrassField, GrassLook, GrassPusher, MAX_GRASS_PUSHERS,
};
pub use light::{
    PointLight, SpotCone, Sun, DEFAULT_SHADOW_DISTANCE, MAX_POINT_LIGHTS, MAX_POINT_SHADOWS,
};
pub use material::{
    Material, MaterialParams, MaterialTextures, TerrainMaterial, DEFAULT_ROUGHNESS,
};
pub use mesh::{Mesh, MeshData, SkinVertex, Vertex};
pub use particles::{
    sheet_cell, ParticleBatch, ParticleBlend, ParticleInstance, ParticleSprite,
    MAX_PARTICLES_PER_FRAME,
};
pub use probe::{LightProbe, MAX_LIGHT_PROBES};
pub use quality::GraphicsQuality;
pub use renderer::{Renderer, BUILTIN_IMAGE_PREFIX};
pub use shader::{
    check_shader, CheckedShader, Shader, ShaderError, ShaderKind, MATERIAL_TEMPLATE,
    MAX_SHADER_SOURCE, POST_TEMPLATE, SHADER_PARAMS,
};
pub use shapes::{image_pieces, ImageFit, ImagePiece, ImageStyle};
pub use text::{Faces, FontId, TextAlign, TextAtlas, TextStyle};
pub use texture::Texture;
pub use timing::{GpuPassTimes, PassTime};
pub use water::{RippleMap, Water, WaterSurface, RIPPLE_FIELD_SIZE};
pub use weather::{FogVolume, Weather, MAX_FOG_VOLUMES, WEATHER_FIELDS, WEATHER_PRESETS};

pub use wgpu::Color;
pub use wgpu::SurfaceTarget;
pub use wgpu::Texture as RenderTarget;

/// Maximum number of sprite vertices in one batch (quads × 4).
pub(crate) const SPRITE_VERTEX_CAPACITY: usize = 65_536;

/// The most joints a skinned draw can use (the size of the shaders' joint
/// palette).
pub const MAX_JOINTS: usize = 128;
