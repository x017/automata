//! AUTOMATA scene system.
//!
//! Phase 4 scope: scene management, entities and components (via the `hecs`
//! ECS — see the evaluation note in the crate README/docs), transform
//! hierarchies, resource handles and registries, and event dispatching.
//!
//! Core pieces:
//!
//! - [`Scene`] — the ECS world plus hierarchy and lifecycle helpers.
//! - [`Transform`] / [`GlobalTransform`] / [`Parent`] — transform hierarchy.
//! - [`Events`] — frame-scoped, type-indexed event queue.
//! - [`Resources`] — type-indexed shared state.
//! - [`Handle`] / [`Assets`] — generational resource handles and registries.
//! - [`MeshRenderer`] / [`SpriteRenderer`] and [`record_draw_list`] — the
//!   scene-to-renderer bridge.
//! - [`Animation`], [`Animator`] and [`animate`] — clip playback (with
//!   crossfades) for animated models, and keyframe clips animating entity
//!   properties ([`key_anim`]).
//! - [`ParticleEmitter`] and [`simulate_particles`] — CPU particles: curves,
//!   forces, collisions, sub-emitters, trails, mesh particles and lights.
//! - [`Grass`] and [`Scatter`] — fields of blades and scattered models,
//!   painted onto the ground.
//! - [`Terrain`] — a heightmap ground, sculpted and painted with brushes.
//! - [`PrefabBrush`] — paints copies of prefabs onto terrain and meshes.
//! - [`SnapPoint`] — where modular kit pieces join, and snapping maths.
//! - [`Ragdoll`] — animated models going limp and blending back.
//! - [`Sprite2D`], [`Tilemap`] and [`CameraFollow2D`] — 2D games.
//! - [`CutscenePlayer`] and [`run_cutscenes`] — cutscenes ([`cutscene`]),
//!   and [`Hidden`], which keeps entities out of the picture.
//! - [`GameClock`] and [`TimeScale`] — slow motion, freezes, and entities
//!   that keep their own pace.
//!
//! All ECS types needed for common game code (`Entity`, queries) are
//! re-exported; `hecs` remains available for advanced use.

pub mod anim_graph;
mod animation;
mod attach;
pub mod blocks;
pub mod csg;
pub mod cutscene;
mod events;
mod foliage;
mod handle;
pub mod ik;
pub mod key_anim;
pub mod layers2d;
mod particles;
mod post_shader;
pub mod prefab_brush;
pub mod ragdoll;
mod render;
mod resources;
pub mod rule_tiles;
mod scene;
pub mod snap;
mod springs;
mod sprite2d;
pub mod terrain;
pub mod tile_pattern;
pub mod tilemap;
mod time;
mod transform;
mod weather;

pub use anim_graph::{GraphLayerState, GraphParam, GraphPlayer, GraphState};
pub use animation::{
    animate, animate_on, animation_state, attach_animators, command_animation, Animation,
    AnimationCommand, AnimationState, Animator, CharacterMotion, FiredEvent, Ground, PlayOptions,
    END_EVENT,
};
pub use attach::{attach_to_bones, bone_frame, bone_in_world, bone_world, offset_for, Attachment};
pub use automata_renderer::{ParticleBlend, ParticleSprite};
pub use blocks::{
    bake_blocks, BakedBlock, Block, BlockFace, BlockKind, BlockMesh, BlockSide, BLOCK_COLOR,
};
pub use cutscene::{
    cutscene_camera, cutscene_holds_input, cutscene_news, cutscene_overlay, cutscene_status,
    hidden_entities, is_hidden, play_cutscene, run_cutscenes, set_visible, skip_cutscene,
    stop_cutscene, CutsceneCue, CutsceneFrame, CutsceneNews, CutsceneNewsKind, CutsceneOptions,
    CutsceneOverlay, CutscenePlayer, CutsceneStatus, Hidden,
};
pub use events::Events;
pub use foliage::{
    raycast_surfaces, raycast_surfaces_except, Dab, Grass, Scatter, SurfaceHit, MAX_AREA,
    MAX_BLADES, MAX_SCATTERED, PAINT_CELL,
};
pub use handle::{Assets, Handle};
pub use key_anim::{KeyBinding, KeyedValues};
pub use layers2d::{Layer2D, Layers2D};
pub use particles::{
    blend_label, burst, curve_problem, gradient_problem, load_particle_textures, preview_particles,
    sample_curve, simulate_particles, simulate_particles_with, spawn_burst, splash_emitter,
    spray_emitter, EmitterShape, FieldValue as ParticleField, GpuParticles, ParticleCollision,
    ParticleEmitter, ParticleLooks, ParticleRays, ParticleSimulation, ParticleState,
    ParticleTexture, SubEmitter, SubEmitterEvent, EFFECT_EXTENSION, GPU_AUTO_PARTICLES,
    MAX_CURVE_KEYS, MAX_EMITTER_LIGHTS, MAX_SUB_EMITTERS, PRESETS as PARTICLE_PRESETS,
};
pub use post_shader::PostShader;
pub use prefab_brush::{BrushPrefab, PrefabBrush};
pub use ragdoll::{
    push_ragdoll, ragdoll_status, set_ragdoll, Ragdoll, RagdollEdit, RagdollLayout, RagdollPose,
    RagdollPush, RagdollStatus,
};
pub use render::{
    materialize_visuals, record_draw_list, DirectionalLight, KeyedLook, LightProbe, MeshPart,
    MeshRenderer, MeshVisual, MeshVisualKind, PointLight, SpotLight, SpriteRenderer, Surface,
};
pub use resources::Resources;
pub use rule_tiles::{
    load_rules, refresh_rule_tiles, NeighbourMatch, TileRule, TileRules, RULES_EXT,
};
pub use scene::{EntityId, Name, Scene, SceneWorld};
pub use snap::{SnapMatch, SnapPoint, SNAP_RADIUS};
pub use springs::SpringSim;
pub use sprite2d::{
    animate_sprites, follow_cameras_2d, ortho_camera_for, scene_camera_2d, CameraFollow2D,
    Sprite2D, SpriteClip, SpriteEdit, SpriteTexture,
};
pub use terrain::{
    default_layers as default_terrain_layers, Sculpt, Side as TerrainSide, Terrain, TerrainLayer,
    MAX_TERRAIN_RESOLUTION, MAX_TERRAIN_SIZE, MIN_TERRAIN_RESOLUTION, TERRAIN_LAYERS,
};
pub use tile_pattern::{
    tile_value, TileOrientation, TilePattern, TileStamp, TILE_FLIP_X, TILE_FLIP_Y,
    TILE_ORIENTATION, TILE_ROTATE,
};
pub use tilemap::{frame_uv, AutoTile, TileClock, Tilemap, MAX_TILEMAP_SIDE};
pub use time::{
    begin_entity_time, has_time_scales, local_dt, ClockTick, GameClock, TimeScale, MAX_FREEZE,
    MAX_TIME_SCALE,
};
pub use transform::{propagate_transforms, GlobalTransform, Parent, Transform};
pub use weather::{
    apply_weather_sync, flash_at, gust_at, last_strike, record_fog_volumes, set_weather,
    set_weather_remote, step_weather, step_weather_around, strike_remote, weather_fields,
    weather_is_remote, weather_status, weather_sync, weather_with, FogVolume, Strike, WeatherFrame,
    WeatherState, WeatherStatus, WeatherSync,
};

pub use hecs::Entity;
