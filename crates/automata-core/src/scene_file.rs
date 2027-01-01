//! Scene files: the RON authoring format for worlds.
//!
//! A [`SceneFile`] is plain, versioned data — the on-disk representation a
//! game (or the Oberon editor) saves and loads. Two tolerances keep files
//! durable across engine versions: unknown fields are ignored, and missing
//! fields fall back to defaults, so older engines read newer files and vice
//! versa as far as the overlapping fields allow. [`SCENE_FILE_VERSION`]
//! exists for the day a truly breaking change arrives.
//!
//! Transforms are stored as Euler angles (radians, XYZ order) because scene
//! files are hand-edited; quaternions would round-trip bit-exactly but read
//! as opaque noise. The Euler round-trip drift is far below f32 visual
//! significance.

use automata_renderer::{Camera2D, Camera3D, Environment, MeshData, Water};
/// A mesh's roughness / metalness / glow overrides (saved with its visual).
pub use automata_scene::{Animation, PostShader, Surface};
use automata_scene::{
    DirectionalLight, Entity, MeshVisual, MeshVisualKind, Name, ParticleEmitter, PointLight,
    SceneWorld, SpotLight, Transform,
};
use glam::EulerRot;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The current scene file format version.
///
/// - 1: the first.
/// - 2 (0.1.1): box, ball and capsule colliders, and every collider's
///   offset, are in the entity's own units and follow its scale, like its
///   mesh. Version 1 files gave them in metres whatever the scale; loading
///   one divides them by the scale, so it collides as it did.
pub const SCENE_FILE_VERSION: u32 = 2;

/// Scene file loading and saving failures.
#[derive(Debug, thiserror::Error)]
pub enum SceneFileError {
    /// The RON text is malformed (carries line/column information).
    #[error("invalid scene file: {0}")]
    Parse(#[from] ron::error::SpannedError),
    /// The file was written by a newer engine than this one.
    #[error("scene file version {0} is newer than supported version {SCENE_FILE_VERSION}")]
    UnsupportedVersion(u32),
    /// Serialization failed (not reachable with the current schema's types).
    #[error("scene serialization failed: {0}")]
    Serialize(#[from] ron::Error),
}

/// A serialized scene: a version header plus one record per entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneFile {
    /// Format version; loading rejects files newer than the engine.
    pub version: u32,
    /// Every entity in the scene.
    #[serde(default)]
    pub entities: Vec<EntityData>,
}

/// One entity's authoring data: an optional name plus at most one of each
/// component. Absent components are simply `None` and omitted from the RON.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EntityData {
    /// The entity's name, used for `ctx.scene` lookups.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Local transform (stored as Euler angles for hand-editing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<TransformData>,
    /// Perspective camera.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_3d: Option<Camera3D>,
    /// Orthographic 2D camera.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_2d: Option<Camera2D>,
    /// Moves the entity's 2D camera after another entity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_follow_2d: Option<automata_scene::CameraFollow2D>,
    /// Directional sun light.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directional_light: Option<DirectionalLight>,
    /// A light shining every way from the entity's position.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point_light: Option<PointLight>,
    /// A light shining in a cone along the entity's forward (-Z) axis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spot_light: Option<SpotLight>,
    /// The light that comes from off screen, remembered by a probe at the
    /// entity's position: how far it reaches, and the coefficients a bake
    /// measured (zero until baked).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_probe: Option<automata_scene::LightProbe>,
    /// Makes particles: fire, smoke, sparks (missing fields take their
    /// defaults).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub particle_emitter: Option<ParticleEmitter>,
    /// Scene look: ambient, fog, exposure, tone mapping, background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<Environment>,
    /// A box of fog placed in the scene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fog_volume: Option<automata_scene::FogVolume>,
    /// A user WGSL effect drawn over the frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_shader: Option<automata_scene::PostShader>,
    /// Animated water surface (waves, reflections; refraction and foam on
    /// the Beautiful preset).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water: Option<Water>,
    /// A field of grass blades.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grass: Option<automata_scene::Grass>,
    /// Draws the entity's model at many spots on the ground instead of
    /// once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scatter: Option<automata_scene::Scatter>,
    /// A sculpted, painted heightmap ground.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<automata_scene::Terrain>,
    /// A 2D image (or sprite-sheet frame, animated by clips).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sprite: Option<automata_scene::Sprite2D>,
    /// A grid of 2D tiles from a tileset image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilemap: Option<automata_scene::Tilemap>,
    /// The scene's 2D layers: names, opacity, parallax, show and lock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layers_2d: Option<automata_scene::Layers2D>,
    /// Primitive mesh visual.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh_visual: Option<MeshVisualData>,
    /// A blockout shape (box, ramp, stairs, cylinder, arch), drawn with
    /// the mesh's look and baked to triangles when the scene loads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<automata_scene::Block>,
    /// A prefab brush: the palette and rules an editor paints copies of
    /// prefabs with. Its copies are ordinary entities attached to this
    /// one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefab_brush: Option<automata_scene::PrefabBrush>,
    /// A spot where modular kit pieces join (an editor snaps them).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snap_point: Option<automata_scene::SnapPoint>,
    /// Which clip an animated model plays (the model is the mesh's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animation: Option<Animation>,
    /// Rigid body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rigid_body: Option<automata_physics::RigidBody>,
    /// 3D collider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collider_3d: Option<automata_physics::Collider3D>,
    /// 2D collider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collider_2d: Option<automata_physics::Collider2D>,
    /// Character controller.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_controller: Option<automata_physics::CharacterController>,
    /// Character velocity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_velocity: Option<automata_physics::CharacterVelocity>,
    /// Scene-wide physics: steps per second and smooth motion (one per
    /// scene).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physics_settings: Option<automata_physics::PhysicsSettings>,
    /// A joint holding this entity's body to another's (or to the world).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joint: Option<automata_physics::Joint>,
    /// Pushes what's inside this entity's sensor collider (wind, a gravity
    /// well, a jump pad).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force_zone: Option<automata_physics::ForceZone>,
    /// Walks and jumps this entity's character as its scripts ask
    /// (`entity.motor.move(x, z)`, `entity.motor.jump()`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_motor: Option<automata_physics::CharacterMotor>,
    /// A shape that reports what it touches while it's active (a fist
    /// mid-punch, a kick, a stomp, a hazard switched on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_volume: Option<automata_physics::HitVolume>,
    /// Makes this (a prefab's first entity) a projectile: how shots fired
    /// from the prefab fly and what they do on contact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projectile: Option<automata_physics::Projectile>,
    /// Drives this entity's body like a car: wheels, engine, brakes and
    /// steering (3D), or a top-down car (2D).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vehicle: Option<automata_physics::Vehicle>,
    /// Follows a bone of another entity's model (a sword in a hand); the
    /// entity's `transform` is then its offset in the bone's space.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach: Option<AttachData>,
    /// The scene's navigation mesh: how it's baked and where it's saved
    /// (one per scene, usually on an entity called "Navigation").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub navigation: Option<automata_nav::Navigation>,
    /// Finds its own way around the navigation mesh to a target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nav_agent: Option<automata_nav::NavAgent>,
    /// A hand-placed shortcut for agents from here to another entity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nav_link: Option<automata_nav::NavLink>,
    /// The animated model can go limp, its skeleton thrown about by
    /// physics, and blend back to its animation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ragdoll: Option<automata_scene::Ragdoll>,
    /// Custom named gameplay values (`health: Int(100)`, `team: Text("red")`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attributes: BTreeMap<String, AttributeValue>,
    /// The Python behaviour script attached to the entity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<Script>,
    /// A sound the entity plays (see [`crate::audio_source`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_source: Option<crate::AudioSource>,
    /// A video the entity plays, full screen or on its mesh (see
    /// [`crate::video`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_player: Option<crate::VideoPlayer>,
    /// Plays a cutscene file, on start or when scripts ask (see
    /// [`automata_scene::cutscene`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutscene_player: Option<automata_scene::CutscenePlayer>,
    /// Streams a big world in cells around the camera (see
    /// [`crate::world_stream`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world_streamer: Option<crate::world_stream::WorldStreamer>,
    /// Kept out of the picture and out of physics queries (see
    /// [`automata_scene::Hidden`]); scripts show it with `entity.visible`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Copied to every player in a network game (see [`crate::net`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network_object: Option<crate::NetworkObject>,
    /// The prefab this entity is an instance of (see [`crate::prefab`]):
    /// loading re-syncs it with the prefab file except for the fields it
    /// overrides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefab: Option<crate::prefab::PrefabLink>,
}

/// What an entity is attached to (see [`automata_scene::Attachment`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AttachData {
    /// The name of the entity followed.
    pub to: String,
    /// The bone followed (empty: the entity's origin).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bone: String,
}

/// A custom attribute value: the small set of types an editor can show and
/// a script can read without schema knowledge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AttributeValue {
    /// A true/false flag.
    Bool(bool),
    /// A whole number.
    Int(i64),
    /// A real number.
    Float(f64),
    /// Free text.
    Text(String),
    /// A 3D vector.
    Vec3([f32; 3]),
    /// An RGBA color (components 0..1).
    Color([f32; 4]),
}

impl AttributeValue {
    /// A short type name ("Bool", "Int", …) for editors and error messages.
    #[must_use]
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Bool(_) => "Bool",
            Self::Int(_) => "Int",
            Self::Float(_) => "Float",
            Self::Text(_) => "Text",
            Self::Vec3(_) => "Vec3",
            Self::Color(_) => "Color",
        }
    }
}

/// The custom attributes component: named values attached to an entity.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Attributes(pub BTreeMap<String, AttributeValue>);

/// A Python behaviour script attached to an entity (also its ECS component).
///
/// `path` is relative to the scene file's directory (or absolute). The
/// script defines optional `start(entity, ctx)` / `update(entity, ctx)`
/// functions that runners call for the owning entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Script {
    /// Path to the `.py` file.
    pub path: String,
}

/// Human-editable transform: position, Euler rotation (XYZ, radians), scale.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TransformData {
    /// Translation.
    pub position: [f32; 3],
    /// Euler angles `(x, y, z)` in radians, applied in XYZ order.
    pub rotation_euler: [f32; 3],
    /// Scale per axis.
    pub scale: [f32; 3],
}

impl Default for TransformData {
    fn default() -> Self {
        Self {
            position: [0.0, 0.0, 0.0],
            rotation_euler: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        }
    }
}

impl From<Transform> for TransformData {
    fn from(t: Transform) -> Self {
        Self {
            position: t.position.into(),
            rotation_euler: t.rotation.to_euler(EulerRot::XYZ).into(),
            scale: t.scale.into(),
        }
    }
}

impl From<TransformData> for Transform {
    fn from(d: TransformData) -> Self {
        Self {
            position: d.position.into(),
            rotation: glam::Quat::from_euler(
                EulerRot::XYZ,
                d.rotation_euler[0],
                d.rotation_euler[1],
                d.rotation_euler[2],
            ),
            scale: d.scale.into(),
        }
    }
}

/// The serializable form of a [`MeshVisual`]: a primitive tag plus color,
/// with custom geometry stored verbatim.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshVisualData {
    /// Which primitive (or custom geometry) to build.
    pub primitive: PrimitiveData,
    /// Flat base color, RGBA.
    pub color: [f32; 4],
    /// Roughness, metalness and glow (omitted from the file when unset).
    #[serde(default, skip_serializing_if = "Surface::is_default")]
    pub surface: Surface,
    /// Beyond this camera distance (metres) it isn't drawn; 0 (the
    /// default, omitted from the file) draws it at any distance.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub draw_distance: f32,
    /// A material file (`.mat.ron`, relative to the scene's folder) that
    /// replaces `color` and `surface` (and a model's own materials). Empty
    /// (the default, omitted from the file): none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub material: String,
    /// More geometry with materials of their own (a block converted to a
    /// mesh keeps its face materials this way). Custom meshes only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<automata_scene::MeshPart>,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

/// Primitive geometry descriptors compact enough to hand-edit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PrimitiveData {
    /// A cube of `size` units a side.
    Cube {
        /// Side length before scaling.
        size: f32,
    },
    /// A quad of `size` units a side, facing +Z.
    Quad {
        /// Side length before scaling.
        size: f32,
    },
    /// A sphere `size` units across.
    Sphere {
        /// Diameter before scaling.
        size: f32,
    },
    /// A standing capsule (a bean): `radius` across its round caps and
    /// `height` tall end to end.
    Capsule {
        /// Radius of the round caps.
        radius: f32,
        /// Total height, end to end.
        height: f32,
    },
    /// Hand-built geometry, stored as raw vertices and indices.
    Custom {
        /// The full vertex/index data.
        mesh: MeshData,
    },
    /// A model file (`.glb`, `.gltf` or `.obj`), `/`-separated and relative
    /// to the scene file's folder. The visual's color tints it.
    Model {
        /// The model file.
        path: String,
    },
}

impl From<&MeshVisual> for MeshVisualData {
    fn from(visual: &MeshVisual) -> Self {
        let primitive = match &visual.kind {
            MeshVisualKind::Cube { size } => PrimitiveData::Cube { size: *size },
            MeshVisualKind::Quad { size } => PrimitiveData::Quad { size: *size },
            MeshVisualKind::Sphere { size } => PrimitiveData::Sphere { size: *size },
            MeshVisualKind::Capsule { radius, height } => PrimitiveData::Capsule {
                radius: *radius,
                height: *height,
            },
            MeshVisualKind::Custom => PrimitiveData::Custom {
                mesh: visual.data.clone(),
            },
            MeshVisualKind::Model { path } => PrimitiveData::Model { path: path.clone() },
        };
        Self {
            primitive,
            color: visual.color,
            surface: visual.surface,
            draw_distance: visual.draw_distance,
            material: visual.material.clone(),
            parts: visual.parts.clone(),
        }
    }
}

impl From<&MeshVisualData> for MeshVisual {
    fn from(data: &MeshVisualData) -> Self {
        match &data.primitive {
            PrimitiveData::Cube { size } => MeshVisual::cube(*size, data.color),
            PrimitiveData::Quad { size } => MeshVisual::quad(*size, data.color),
            PrimitiveData::Sphere { size } => MeshVisual::sphere(*size, data.color),
            PrimitiveData::Capsule { radius, height } => {
                MeshVisual::capsule(*radius, *height, data.color)
            }
            PrimitiveData::Custom { mesh } => MeshVisual::custom(mesh.clone(), data.color),
            PrimitiveData::Model { path } => MeshVisual::model(path, data.color),
        }
        .with_surface(data.surface)
        .with_draw_distance(data.draw_distance)
        .with_material(&data.material)
        .with_parts(data.parts.clone())
    }
}

/// The 2D components: sprite, tilemap, 2D camera and follow, 2D collider.
fn capture_2d(world: &SceneWorld, entity: Entity, data: &mut EntityData) {
    data.camera_2d = world.get::<&Camera2D>(entity).ok().map(|c| *c);
    data.sprite = world
        .get::<&automata_scene::Sprite2D>(entity)
        .ok()
        .map(|s| (*s).clone());
    data.tilemap = world
        .get::<&automata_scene::Tilemap>(entity)
        .ok()
        .map(|t| (*t).clone());
    data.layers_2d = world
        .get::<&automata_scene::Layers2D>(entity)
        .ok()
        .map(|l| (*l).clone());
    data.camera_follow_2d = world
        .get::<&automata_scene::CameraFollow2D>(entity)
        .ok()
        .map(|f| (*f).clone());
    data.collider_2d = world
        .get::<&automata_physics::Collider2D>(entity)
        .ok()
        .map(|c| (*c).clone());
}

impl SceneFile {
    /// Captures every entity in a live world, but a streamed world's cells
    /// (their entities and far stand-ins come from the cell files).
    #[must_use]
    pub fn from_world(world: &SceneWorld) -> Self {
        let entities = world
            .iter()
            .filter(|e| {
                !e.has::<crate::world_stream::CellMember>()
                    && !e.has::<crate::world_stream::FarStandIn>()
            })
            .filter_map(|e| capture_entity(world, e.entity()))
            .collect();
        Self {
            version: SCENE_FILE_VERSION,
            entities,
        }
    }

    /// Captures one entity of a live world, as [`SceneFile::from_world`]
    /// does; `None` if it doesn't exist.
    #[must_use]
    pub fn entity_data(world: &SceneWorld, entity: Entity) -> Option<EntityData> {
        capture_entity(world, entity)
    }
}

/// One entity's components as file data.
#[allow(clippy::too_many_lines)] // one step per kind of component
fn capture_entity(world: &SceneWorld, entity: Entity) -> Option<EntityData> {
    let eref = world.entity(entity).ok()?;
    let mut data = EntityData::default();
    if let Some(name) = eref.get::<&Name>() {
        data.name = Some(name.0.clone());
    }
    if let Some(transform) = eref.get::<&Transform>() {
        data.transform = Some(TransformData::from(*transform));
    }
    if let Some(attachment) = eref.get::<&automata_scene::Attachment>() {
        // Saved as its offset: the transform is wherever the bone was.
        data.transform = Some(TransformData::from(attachment.offset));
        data.attach = Some(AttachData {
            to: attachment.to.clone(),
            bone: attachment.bone.clone(),
        });
    }
    if let Some(camera) = eref.get::<&Camera3D>() {
        data.camera_3d = Some(*camera);
    }
    if let Some(light) = eref.get::<&DirectionalLight>() {
        data.directional_light = Some(*light);
    }
    if let Some(light) = eref.get::<&PointLight>() {
        data.point_light = Some(*light);
    }
    if let Some(light) = eref.get::<&SpotLight>() {
        data.spot_light = Some(*light);
    }
    if let Some(emitter) = eref.get::<&ParticleEmitter>() {
        data.particle_emitter = Some(ParticleEmitter::clone(&emitter));
    }
    if let Some(env) = eref.get::<&Environment>() {
        data.environment = Some(*env);
    }
    data.fog_volume = eref.get::<&automata_scene::FogVolume>().map(|v| *v);
    data.post_shader = eref
        .get::<&automata_scene::PostShader>()
        .map(|p| (*p).clone());
    if let Some(water) = eref.get::<&Water>() {
        data.water = Some(*water);
    }
    capture_2d(world, eref.entity(), &mut data);
    data.grass = eref.get::<&automata_scene::Grass>().map(|g| (*g).clone());
    data.terrain = eref.get::<&automata_scene::Terrain>().map(|t| (*t).clone());
    data.scatter = eref.get::<&automata_scene::Scatter>().map(|s| (*s).clone());
    data.block = eref.get::<&automata_scene::Block>().map(|b| (*b).clone());
    data.prefab_brush = eref
        .get::<&automata_scene::PrefabBrush>()
        .map(|b| (*b).clone());
    data.snap_point = eref
        .get::<&automata_scene::SnapPoint>()
        .map(|p| (*p).clone());
    if let Some(visual) = eref.get::<&MeshVisual>() {
        let mut mesh = MeshVisualData::from(&*visual);
        if data.block.is_some() {
            // The block rebuilds the triangles; only the look is kept.
            mesh.primitive = PrimitiveData::Custom {
                mesh: MeshData::new(Vec::new(), Vec::new()),
            };
            mesh.parts.clear();
        }
        data.mesh_visual = Some(mesh);
    }
    if let Some(animation) = eref.get::<&Animation>() {
        data.animation = Some(Animation::clone(&animation));
    }
    if let Some(body) = eref.get::<&automata_physics::RigidBody>() {
        data.rigid_body = Some((*body).clone());
    }
    if let Some(collider) = eref.get::<&automata_physics::Collider3D>() {
        data.collider_3d = Some((*collider).clone());
    }
    if let Some(controller) = eref.get::<&automata_physics::CharacterController>() {
        data.character_controller = Some((*controller).clone());
    }
    if let Some(velocity) = eref.get::<&automata_physics::CharacterVelocity>() {
        data.character_velocity = Some(*velocity);
    }
    data.physics_settings = eref
        .get::<&automata_physics::PhysicsSettings>()
        .map(|s| (*s).clone());
    if let Some(joint) = eref.get::<&automata_physics::Joint>() {
        data.joint = Some((*joint).clone());
    }
    data.force_zone = eref
        .get::<&automata_physics::ForceZone>()
        .map(|z| (*z).clone());
    data.character_motor = eref
        .get::<&automata_physics::CharacterMotor>()
        .map(|m| m.settings());
    data.hit_volume = eref
        .get::<&automata_physics::HitVolume>()
        .map(|v| (*v).clone());
    data.projectile = eref
        .get::<&automata_physics::Projectile>()
        .map(|p| (*p).clone());
    data.vehicle = eref.get::<&automata_physics::Vehicle>().map(|v| {
        // The settings only: the inputs are the game's.
        automata_physics::Vehicle {
            throttle: 0.0,
            steer: 0.0,
            brake: 0.0,
            ..(*v).clone()
        }
    });
    if let Some(n) = eref.get::<&automata_nav::Navigation>() {
        data.navigation = Some((*n).clone());
    }
    if let Some(a) = eref.get::<&automata_nav::NavAgent>() {
        // The settings only: where it's going is the game's.
        data.nav_agent = Some(automata_nav::NavAgent {
            target: None,
            state: automata_nav::AgentState::default(),
            ..(*a).clone()
        });
    }
    if let Some(l) = eref.get::<&automata_nav::NavLink>() {
        data.nav_link = Some((*l).clone());
    }
    if let Some(r) = eref.get::<&automata_scene::Ragdoll>() {
        data.ragdoll = Some((*r).clone());
    }
    if let Some(attributes) = eref.get::<&Attributes>() {
        data.attributes = attributes.0.clone();
    }
    if let Some(script) = eref.get::<&Script>() {
        data.script = Some((*script).clone());
    }
    if let Some(source) = eref.get::<&crate::AudioSource>() {
        data.audio_source = Some((*source).clone());
    }
    if let Some(video) = eref.get::<&crate::VideoPlayer>() {
        data.video_player = Some((*video).clone());
    }
    if let Some(player) = eref.get::<&automata_scene::CutscenePlayer>() {
        data.cutscene_player = Some((*player).clone());
    }
    if let Some(streamer) = eref.get::<&crate::world_stream::WorldStreamer>() {
        data.world_streamer = Some((*streamer).clone());
    }
    data.hidden = eref.has::<automata_scene::Hidden>();
    if let Some(net) = eref.get::<&crate::NetworkObject>() {
        data.network_object = Some((*net).clone());
    }
    Some(data)
}

impl SceneFile {
    /// Spawns every recorded entity into `world`, replacing its contents.
    ///
    /// The inverse of [`SceneFile::from_world`]; editors (Oberon) and
    /// tooling use it to materialize a loaded scene file into a live world
    /// for simulation or rendering. Entities get a `GlobalTransform` so
    /// the renderer's draw-list recording sees them immediately. Returns
    /// the spawned entities, in file order.
    ///
    /// Blocks are baked once everything is in, so subtract blocks cut the
    /// blocks they overlap wherever they are in the file.
    /// Attached entities are then placed where they follow.
    pub fn apply_to_world(&self, world: &mut SceneWorld) -> Vec<Entity> {
        world.clear();
        let spawned = self
            .entities
            .iter()
            .map(|data| spawn_entity(world, data))
            .collect();
        automata_scene::bake_blocks(world);
        // Attached entities (a prefab brush's copies, a sword in a hand)
        // start where they follow, so physics builds their colliders
        // there on the first step.
        automata_scene::attach_to_bones(world);
        spawned
    }

    /// Pretty-printed RON with two-space indentation.
    ///
    /// # Errors
    ///
    /// Returns [`SceneFileError::Serialize`] on failure (not reachable with
    /// the current schema's types).
    pub fn to_ron(&self) -> Result<String, SceneFileError> {
        Ok(ron::ser::to_string_pretty(
            self,
            ron::ser::PrettyConfig::default(),
        )?)
    }

    /// Parses a scene file, rejecting files newer than this engine.
    ///
    /// # Errors
    ///
    /// Returns [`SceneFileError::Parse`] for malformed RON and
    /// [`SceneFileError::UnsupportedVersion`] when `version` is newer than
    /// [`SCENE_FILE_VERSION`].
    pub fn from_ron(text: &str) -> Result<Self, SceneFileError> {
        let mut file: Self = ron::de::from_str(text)?;
        if file.version > SCENE_FILE_VERSION {
            return Err(SceneFileError::UnsupportedVersion(file.version));
        }
        if file.version < 2 {
            for entity in &mut file.entities {
                unscale_colliders(entity);
            }
        }
        file.version = SCENE_FILE_VERSION;
        Ok(file)
    }
}

/// Version 1 to 2: `data`'s colliders, given in metres, into its own units
/// (divided by its scale), so they keep their size now they follow it.
fn unscale_colliders(data: &mut EntityData) {
    let scale = glam::Vec3::from(data.transform.unwrap_or_default().scale);
    if scale == glam::Vec3::ONE {
        return;
    }
    let inverse = |x: f32| if x.abs() > 1e-6 { 1.0 / x } else { 1.0 };
    let inv = glam::Vec3::new(inverse(scale.x), inverse(scale.y), inverse(scale.z));
    if let Some(c) = &mut data.collider_3d {
        c.shape = c.shape.unscaled(scale);
        c.offset = (glam::Vec3::from(c.offset) * inv).to_array();
    }
    if let Some(c) = &mut data.collider_2d {
        c.shape = c.shape.unscaled(scale.truncate());
        c.offset[0] *= inv.x;
        c.offset[1] *= inv.y;
    }
}

/// The 2D components of `data` (sprite, tilemap, layers, follow camera)
/// onto `entity`.
fn insert_2d(world: &mut SceneWorld, entity: Entity, data: &EntityData) {
    if let Some(sprite) = &data.sprite {
        let _ = world.insert_one(entity, sprite.clone());
    }
    if let Some(map) = &data.tilemap {
        let _ = world.insert_one(entity, map.clone());
    }
    if let Some(layers) = &data.layers_2d {
        let _ = world.insert_one(entity, layers.clone());
    }
    if let Some(follow) = &data.camera_follow_2d {
        let _ = world.insert_one(entity, follow.clone());
    }
}

/// Spawns one recorded entity into `world` (with a `GlobalTransform`, so
/// it draws right away) and returns it: what [`SceneFile::apply_to_world`]
/// does for each entity, for adding entities to a running world (Oberon's
/// Play spawning prefabs).
pub fn spawn_entity(world: &mut SceneWorld, data: &EntityData) -> Entity {
    use automata_scene::GlobalTransform;
    let entity = world.spawn(());
    if let Some(name) = &data.name {
        let _ = world.insert_one(entity, Name::new(name.clone()));
    }
    if let Some(transform) = &data.transform {
        let t = Transform::from(*transform);
        let _ = world.insert_one(entity, t);
        let _ = world.insert_one(entity, GlobalTransform(t.to_matrix()));
    }
    if let Some(camera) = &data.camera_3d {
        let _ = world.insert_one(entity, *camera);
    }
    if let Some(camera) = &data.camera_2d {
        let _ = world.insert_one(entity, *camera);
    }
    if let Some(light) = &data.directional_light {
        let _ = world.insert_one(entity, *light);
    }
    if let Some(light) = &data.point_light {
        let _ = world.insert_one(entity, *light);
    }
    if let Some(light) = &data.spot_light {
        let _ = world.insert_one(entity, *light);
    }
    if let Some(emitter) = &data.particle_emitter {
        let _ = world.insert_one(entity, emitter.clone());
    }
    if let Some(env) = &data.environment {
        let _ = world.insert_one(entity, *env);
    }
    if let Some(volume) = data.fog_volume {
        let _ = world.insert_one(entity, volume);
    }
    if let Some(post) = &data.post_shader {
        let _ = world.insert_one(entity, post.clone());
    }
    if let Some(water) = &data.water {
        let _ = world.insert_one(entity, *water);
    }
    if let Some(grass) = &data.grass {
        let _ = world.insert_one(entity, grass.clone());
    }
    if let Some(terrain) = &data.terrain {
        let _ = world.insert_one(entity, terrain.clone());
    }
    insert_2d(world, entity, data);
    if let Some(scatter) = &data.scatter {
        let _ = world.insert_one(entity, scatter.clone());
    }
    if let Some(visual) = &data.mesh_visual {
        let _ = world.insert_one(entity, MeshVisual::from(visual));
    }
    if let Some(block) = &data.block {
        let _ = world.insert_one(entity, block.clone());
    }
    if let Some(brush) = &data.prefab_brush {
        let _ = world.insert_one(entity, brush.clone());
    }
    if let Some(point) = &data.snap_point {
        let _ = world.insert_one(entity, point.clone());
    }
    if let Some(animation) = &data.animation {
        let _ = world.insert_one(entity, animation.clone());
    }
    if let Some(body) = &data.rigid_body {
        let _ = world.insert_one(entity, body.clone());
    }
    if let Some(collider) = &data.collider_3d {
        let _ = world.insert_one(entity, collider.clone());
    }
    if let Some(collider) = &data.collider_2d {
        let _ = world.insert_one(entity, collider.clone());
    }
    if let Some(controller) = &data.character_controller {
        let _ = world.insert_one(entity, controller.clone());
    }
    if let Some(velocity) = &data.character_velocity {
        let _ = world.insert_one(entity, *velocity);
    }
    if let Some(settings) = data.physics_settings.clone() {
        let _ = world.insert_one(entity, settings);
    }
    insert_gameplay(world, entity, data);
    if let Some(attach) = &data.attach {
        let offset = data.transform.map(Transform::from).unwrap_or_default();
        let _ = world.insert_one(
            entity,
            automata_scene::Attachment::new(&attach.to, &attach.bone, offset),
        );
    }
    if !data.attributes.is_empty() {
        let _ = world.insert_one(entity, Attributes(data.attributes.clone()));
    }
    insert_media(world, entity, data);
    entity
}

/// Joints, navigation and ragdolls: the components that make an entity
/// act in play rather than show.
/// The script, sound and video components of `data`.
fn insert_media(world: &mut SceneWorld, entity: Entity, data: &EntityData) {
    if let Some(script) = &data.script {
        let _ = world.insert_one(entity, script.clone());
    }
    if let Some(source) = &data.audio_source {
        let _ = world.insert_one(entity, source.clone());
    }
    if let Some(video) = &data.video_player {
        let _ = world.insert_one(entity, video.clone());
    }
    if let Some(player) = &data.cutscene_player {
        let _ = world.insert_one(entity, player.clone());
    }
    if let Some(streamer) = &data.world_streamer {
        let _ = world.insert_one(entity, streamer.clone());
    }
    if data.hidden {
        let _ = world.insert_one(entity, automata_scene::Hidden);
    }
    if let Some(net) = &data.network_object {
        let _ = world.insert_one(entity, net.clone().sanitized());
    }
}

fn insert_gameplay(world: &mut SceneWorld, entity: Entity, data: &EntityData) {
    if let Some(joint) = &data.joint {
        let _ = world.insert_one(entity, joint.clone());
    }
    if let Some(zone) = &data.force_zone {
        let _ = world.insert_one(entity, zone.clone());
    }
    if let Some(motor) = &data.character_motor {
        let _ = world.insert_one(entity, motor.clone());
    }
    if let Some(volume) = &data.hit_volume {
        let _ = world.insert_one(entity, volume.clone());
    }
    if let Some(projectile) = &data.projectile {
        let _ = world.insert_one(entity, projectile.clone());
    }
    if let Some(vehicle) = &data.vehicle {
        let _ = world.insert_one(entity, vehicle.clone());
    }
    if let Some(n) = &data.navigation {
        let _ = world.insert_one(entity, n.clone());
    }
    if let Some(a) = &data.nav_agent {
        let _ = world.insert_one(entity, a.clone());
    }
    if let Some(l) = &data.nav_link {
        let _ = world.insert_one(entity, l.clone());
    }
    if let Some(r) = &data.ragdoll {
        let _ = world.insert_one(entity, r.sanitized());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use automata_physics::{CharacterController, CharacterVelocity, Collider3D, RigidBody};
    use automata_scene::{Name, Scene};

    #[test]
    fn attributes_and_scripts_round_trip_through_ron_and_the_world() {
        let mut data = EntityData {
            name: Some("enemy".into()),
            script: Some(Script {
                path: "scripts/enemy.py".into(),
            }),
            ..EntityData::default()
        };
        data.attributes
            .insert("health".into(), AttributeValue::Int(100));
        data.attributes
            .insert("speed".into(), AttributeValue::Float(4.5));
        data.attributes
            .insert("team".into(), AttributeValue::Text("red".into()));
        data.attributes
            .insert("boss".into(), AttributeValue::Bool(false));
        data.attributes
            .insert("tint".into(), AttributeValue::Color([1.0, 0.5, 0.0, 1.0]));
        data.attributes
            .insert("spawn".into(), AttributeValue::Vec3([1.0, 2.0, 3.0]));
        let file = SceneFile {
            version: SCENE_FILE_VERSION,
            entities: vec![data, EntityData::default()],
        };
        let text = file.to_ron().unwrap();
        assert!(text.contains("health"), "{text}");
        assert!(text.contains("scripts/enemy.py"), "{text}");
        // Entities without attributes/scripts keep the file terse.
        assert_eq!(text.matches("attributes").count(), 1, "{text}");
        let back = SceneFile::from_ron(&text).unwrap();
        assert_eq!(back, file);

        let mut world = SceneWorld::new();
        back.apply_to_world(&mut world);
        let again = SceneFile::from_world(&world);
        let enemy = again
            .entities
            .iter()
            .find(|e| e.name.as_deref() == Some("enemy"))
            .unwrap();
        assert_eq!(enemy.attributes, file.entities[0].attributes);
        assert_eq!(enemy.script, file.entities[0].script);
    }

    #[test]
    fn world_streamers_round_trip_and_streamed_cells_stay_out() {
        use crate::world_stream::{CellMember, FarStandIn, WorldStreamer};
        let file = SceneFile {
            version: SCENE_FILE_VERSION,
            entities: vec![
                EntityData {
                    name: Some("World".into()),
                    world_streamer: Some(WorldStreamer {
                        file: "land.world.ron".into(),
                        focus: "Hero".into(),
                    }),
                    ..EntityData::default()
                },
                EntityData::default(),
            ],
        };
        let text = file.to_ron().unwrap();
        assert_eq!(text.matches("world_streamer").count(), 1, "{text}");
        assert_eq!(SceneFile::from_ron(&text).unwrap(), file);
        let mut world = SceneWorld::new();
        file.apply_to_world(&mut world);
        // A cell's entities and stand-ins come from the world's files.
        let crate_ = world.spawn((
            Name::new("Crate"),
            CellMember {
                cell: (0, 0),
                index: 0,
            },
        ));
        world.spawn((Name::new("Far"), FarStandIn((3, 0))));
        let saved = SceneFile::from_world(&world);
        assert_eq!(saved.entities.len(), 2, "{saved:?}");
        assert!(saved.entities.contains(&file.entities[0]));
        let one = SceneFile::entity_data(&world, crate_).unwrap();
        assert_eq!(one.name.as_deref(), Some("Crate"));
        world.despawn(crate_).unwrap();
        assert!(SceneFile::entity_data(&world, crate_).is_none());
    }

    #[test]
    fn audio_sources_round_trip_and_stay_terse() {
        let data = EntityData {
            name: Some("Radio".into()),
            transform: Some(TransformData::default()),
            audio_source: Some(crate::AudioSource {
                looping: true,
                spatial: true,
                ..crate::AudioSource::new("sounds/music.ogg")
            }),
            ..EntityData::default()
        };
        let file = SceneFile {
            version: SCENE_FILE_VERSION,
            entities: vec![data, EntityData::default()],
        };
        let text = file.to_ron().unwrap();
        assert_eq!(text.matches("audio_source").count(), 1, "{text}");
        let back = SceneFile::from_ron(&text).unwrap();
        assert_eq!(back, file);
        // Hand-written files may leave settings out.
        let short = SceneFile::from_ron(
            r#"(version: 1, entities: [(name: Some("Bell"), audio_source: Some((clip: "bell.wav")))])"#,
        )
        .unwrap();
        let source = short.entities[0].audio_source.clone().unwrap();
        assert_eq!(source.clip, "bell.wav");
        assert!((source.volume - 1.0).abs() < 1e-6 && !source.looping);

        let mut world = SceneWorld::new();
        back.apply_to_world(&mut world);
        let again = SceneFile::from_world(&world);
        let radio = again
            .entities
            .iter()
            .find(|e| e.name.as_deref() == Some("Radio"))
            .unwrap();
        assert_eq!(radio.audio_source, file.entities[0].audio_source);
    }

    #[test]
    fn cutscene_players_and_hidden_round_trip_and_stay_terse() {
        let file = SceneFile {
            version: SCENE_FILE_VERSION,
            entities: vec![EntityData {
                name: Some("Intro".into()),
                cutscene_player: Some(automata_scene::CutscenePlayer {
                    play_on_start: true,
                    ..automata_scene::CutscenePlayer::new("cutscenes/intro.cutscene.ron")
                }),
                hidden: true,
                ..EntityData::default()
            }],
        };
        let text = file.to_ron().unwrap();
        assert!(text.contains("hidden: true"), "{text}");
        assert!(!text.contains("skippable"), "defaults stay out: {text}");
        let mut world = SceneWorld::new();
        let back = SceneFile::from_ron(&text).unwrap();
        back.apply_to_world(&mut world);
        let again = SceneFile::from_world(&world);
        assert_eq!(again.entities, file.entities);
        let short = SceneFile::from_ron(
            r#"(version: 1, entities: [(name: Some("Gate"), cutscene_player: Some((file: "a.cutscene.ron", hold_input: false)))])"#,
        )
        .unwrap();
        let p = short.entities[0].cutscene_player.clone().unwrap();
        assert!(p.skippable && !p.hold_input && !p.play_on_start);
        assert!(!short.entities[0].hidden);
    }

    #[test]
    fn video_players_round_trip_and_stay_terse() {
        let tv = EntityData {
            name: Some("TV".into()),
            video_player: Some(crate::VideoPlayer {
                target: crate::VideoTarget::Mesh,
                looping: true,
                fit: crate::VideoFit::Cover,
                ..crate::VideoPlayer::new("videos/news.webm")
            }),
            ..EntityData::default()
        };
        let file = SceneFile {
            version: SCENE_FILE_VERSION,
            entities: vec![tv, EntityData::default()],
        };
        let text = file.to_ron().unwrap();
        assert_eq!(text.matches("video_player").count(), 1, "{text}");
        assert!(text.contains("Mesh") && text.contains("Cover"), "{text}");
        assert_eq!(SceneFile::from_ron(&text).unwrap(), file);
        let short = SceneFile::from_ron(
            r#"(version: 1, entities: [(name: Some("Intro"), video_player: Some((clip: "intro.webm", play_on_start: true)))])"#,
        )
        .unwrap();
        let intro = short.entities[0].video_player.clone().unwrap();
        assert_eq!(intro.target, crate::VideoTarget::Screen);
        assert!(intro.play_on_start && intro.skippable && !intro.looping);
        let mut world = SceneWorld::new();
        file.apply_to_world(&mut world);
        let again = SceneFile::from_world(&world);
        let tv = again
            .entities
            .iter()
            .find(|e| e.name.as_deref() == Some("TV"))
            .unwrap();
        assert_eq!(tv.video_player, file.entities[0].video_player);
    }

    #[test]
    fn network_objects_round_trip_and_stay_terse() {
        let file = SceneFile {
            version: SCENE_FILE_VERSION,
            entities: vec![EntityData {
                name: Some("Hero".into()),
                network_object: Some(crate::NetworkObject {
                    max_speed: 12.0,
                    ..crate::NetworkObject::owned().with_attributes(["hp"])
                }),
                ..EntityData::default()
            }],
        };
        let text = file.to_ron().unwrap();
        assert!(!text.contains("transform:"), "defaults stay out: {text}");
        assert_eq!(SceneFile::from_ron(&text).unwrap(), file);
        let short = SceneFile::from_ron(
            r#"(version: 1, entities: [(name: Some("Door"), network_object: Some(()))])"#,
        )
        .unwrap();
        let door = short.entities[0].network_object.clone().unwrap();
        assert_eq!(door, crate::NetworkObject::server());
        assert!(door.transform && door.animation && !door.velocity);
        let mut world = SceneWorld::new();
        file.apply_to_world(&mut world);
        assert_eq!(
            SceneFile::from_world(&world).entities[0].network_object,
            file.entities[0].network_object
        );
    }

    #[test]
    fn mesh_surfaces_round_trip_and_stay_out_of_plain_files() {
        let cube = |surface| SceneFile {
            version: SCENE_FILE_VERSION,
            entities: vec![EntityData {
                mesh_visual: Some(MeshVisualData {
                    primitive: PrimitiveData::Cube { size: 1.0 },
                    color: [1.0; 4],
                    surface,
                    draw_distance: 0.0,
                    material: String::new(),
                    parts: Vec::new(),
                }),
                ..Default::default()
            }],
        };
        let plain = cube(Surface::default()).to_ron().unwrap();
        assert!(!plain.contains("surface"), "{plain}");
        let shiny = cube(Surface {
            metallic: Some(1.0),
            roughness: Some(0.2),
            emissive: [1.0, 0.5, 0.0],
            emissive_strength: 3.0,
            glow_light: 0.5,
            glow_shadows: false,
        });
        let text = shiny.to_ron().unwrap();
        assert!(
            text.contains("metallic") && text.contains("emissive_strength"),
            "{text}"
        );
        assert_eq!(SceneFile::from_ron(&text).unwrap(), shiny);
        // Only what's set is written.
        let rough = cube(Surface {
            roughness: Some(0.9),
            ..Surface::default()
        })
        .to_ron()
        .unwrap();
        assert!(
            rough.contains("roughness") && !rough.contains("metallic"),
            "{rough}"
        );
        // Into a world and back.
        let mut world = SceneWorld::new();
        shiny.apply_to_world(&mut world);
        let again = SceneFile::from_world(&world);
        assert_eq!(again.entities[0].mesh_visual, shiny.entities[0].mesh_visual);
    }

    #[test]
    fn capsules_round_trip_as_their_own_primitive() {
        let scene = SceneFile {
            version: SCENE_FILE_VERSION,
            entities: vec![EntityData {
                mesh_visual: Some(MeshVisualData {
                    primitive: PrimitiveData::Capsule {
                        radius: 0.4,
                        height: 1.6,
                    },
                    color: [1.0; 4],
                    surface: Surface::default(),
                    draw_distance: 0.0,
                    material: String::new(),
                    parts: Vec::new(),
                }),
                ..Default::default()
            }],
        };
        let text = scene.to_ron().unwrap();
        assert!(text.contains("Capsule"), "{text}");
        assert_eq!(SceneFile::from_ron(&text).unwrap(), scene);
        // The primitive builds the same mesh on the way back in.
        let visual = MeshVisual::from(&scene.entities[0].mesh_visual.clone().unwrap());
        assert_eq!(
            visual.kind,
            MeshVisualKind::Capsule {
                radius: 0.4,
                height: 1.6
            }
        );
        assert_eq!(visual.data, automata_renderer::MeshData::capsule(0.4, 0.4));
        // Into a world and back, like every other primitive.
        let mut world = SceneWorld::new();
        scene.apply_to_world(&mut world);
        let again = SceneFile::from_world(&world);
        assert_eq!(again.entities[0].mesh_visual, scene.entities[0].mesh_visual);
    }

    #[test]
    fn materials_round_trip_and_stay_out_of_plain_files() {
        let cube = |material: &str| SceneFile {
            version: SCENE_FILE_VERSION,
            entities: vec![EntityData {
                mesh_visual: Some(MeshVisualData {
                    primitive: PrimitiveData::Cube { size: 1.0 },
                    color: [1.0; 4],
                    surface: Surface::default(),
                    draw_distance: 0.0,
                    material: material.into(),
                    parts: Vec::new(),
                }),
                ..Default::default()
            }],
        };
        let plain = cube("").to_ron().unwrap();
        assert!(!plain.contains("material"), "{plain}");
        let file = cube("materials/brick.mat.ron");
        let text = file.to_ron().unwrap();
        assert!(
            text.contains(r#"material: "materials/brick.mat.ron""#),
            "{text}"
        );
        assert_eq!(SceneFile::from_ron(&text).unwrap(), file);
        // Through the world and back: the visual keeps it.
        let mut world = SceneWorld::new();
        file.apply_to_world(&mut world);
        let mut q = world.query::<&automata_scene::MeshVisual>();
        let visual = q.iter().next().unwrap();
        assert_eq!(visual.material, "materials/brick.mat.ron");
        drop(q);
        assert_eq!(SceneFile::from_world(&world), file);
    }

    #[test]
    fn draw_distances_round_trip_and_default_to_unlimited() {
        let file = SceneFile {
            version: SCENE_FILE_VERSION,
            entities: vec![EntityData {
                mesh_visual: Some(MeshVisualData {
                    primitive: PrimitiveData::Cube { size: 1.0 },
                    color: [1.0; 4],
                    surface: Surface::default(),
                    draw_distance: 80.0,
                    material: String::new(),
                    parts: Vec::new(),
                }),
                ..Default::default()
            }],
        };
        let text = file.to_ron().unwrap();
        assert!(text.contains("draw_distance: 80.0"), "{text}");
        assert_eq!(SceneFile::from_ron(&text).unwrap(), file);
        let mut world = SceneWorld::new();
        file.apply_to_world(&mut world);
        let again = SceneFile::from_world(&world);
        assert_eq!(again.entities[0].mesh_visual, file.entities[0].mesh_visual);
        // Files from before draw distances load as "any distance" and
        // don't gain the field when saved.
        let old = text.replace("draw_distance: 80.0,", "");
        assert_ne!(old, text);
        let loaded = SceneFile::from_ron(&old).unwrap();
        assert_eq!(
            loaded.entities[0]
                .mesh_visual
                .as_ref()
                .unwrap()
                .draw_distance,
            0.0
        );
        assert!(!loaded.to_ron().unwrap().contains("draw_distance"));
    }

    #[test]
    fn blocks_bake_on_load_and_save_as_blocks_not_triangles() {
        use automata_scene::{BakedBlock, Block, BlockFace, BlockSide};
        let wall = EntityData {
            name: Some("Wall".into()),
            transform: Some(TransformData {
                position: [0.0, 1.5, 0.0],
                ..TransformData::default()
            }),
            mesh_visual: Some(MeshVisualData {
                primitive: PrimitiveData::Custom {
                    mesh: MeshData::new(Vec::new(), Vec::new()),
                },
                color: [0.8, 0.4, 0.2, 1.0],
                surface: Surface::default(),
                draw_distance: 0.0,
                material: String::new(),
                parts: Vec::new(),
            }),
            block: Some(Block::cube(glam::Vec3::new(4.0, 3.0, 0.5)).with_face(
                BlockSide::Front,
                BlockFace {
                    material: "brick.mat.ron".into(),
                    ..BlockFace::default()
                },
            )),
            ..Default::default()
        };
        // The door comes first in the file: cuts don't depend on order.
        let door = EntityData {
            name: Some("Door".into()),
            transform: Some(TransformData {
                position: [0.0, 1.0, 0.0],
                ..TransformData::default()
            }),
            block: Some(Block::cube(glam::Vec3::new(1.0, 2.0, 1.0)).subtracting()),
            ..Default::default()
        };
        let file = SceneFile {
            version: SCENE_FILE_VERSION,
            entities: vec![door, wall],
        };
        let text = file.to_ron().unwrap();
        assert!(
            text.contains("block: Some((") && text.contains("subtract: true"),
            "{text}"
        );
        assert_eq!(SceneFile::from_ron(&text).unwrap(), file);

        let mut world = SceneWorld::new();
        let spawned = file.apply_to_world(&mut world);
        {
            let visual = world.get::<&MeshVisual>(spawned[1]).unwrap();
            // Box faces bar the brick front, plus the door's three sides
            // and the cut-up back: more than a plain box's 5 faces.
            assert!(
                visual.data.indices.len() > 5 * 6,
                "{}",
                visual.data.indices.len()
            );
            assert_eq!(visual.parts.len(), 1);
            assert_eq!(visual.parts[0].material, "brick.mat.ron");
            assert_eq!(visual.color, [0.8, 0.4, 0.2, 1.0]);
            assert!(world.get::<&BakedBlock>(spawned[1]).unwrap().collider);
            assert!(world.get::<&MeshVisual>(spawned[0]).is_err());
        }
        // Saved back, the wall is its block and look again, not triangles.
        let again = SceneFile::from_world(&world);
        assert_eq!(again.entities[1].block, file.entities[1].block);
        assert_eq!(again.entities[1].mesh_visual, file.entities[1].mesh_visual);
        assert_eq!(again.entities[0].block, file.entities[0].block);
    }

    #[test]
    fn model_meshes_and_collider_offsets_round_trip() {
        let dir = std::env::temp_dir().join(format!("scene-model-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join("tri.obj");
        std::fs::write(&file_path, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        let path = file_path.to_string_lossy().replace('\\', "/");
        let data = EntityData {
            name: Some("tree".into()),
            transform: Some(TransformData::default()),
            mesh_visual: Some(MeshVisualData {
                primitive: PrimitiveData::Model { path: path.clone() },
                color: [0.5, 1.0, 1.0, 1.0],
                surface: Surface::default(),
                draw_distance: 0.0,
                material: String::new(),
                parts: Vec::new(),
            }),
            collider_3d: Some(
                automata_physics::Collider3D::cuboid(1.0, 1.0, 0.02).offset([0.5, 0.5, 0.0]),
            ),
            ..Default::default()
        };
        let file = SceneFile {
            version: SCENE_FILE_VERSION,
            entities: vec![data],
        };
        let text = file.to_ron().unwrap();
        assert!(text.contains("Model"), "{text}");
        assert!(text.contains("offset"), "{text}");
        assert_eq!(SceneFile::from_ron(&text).unwrap(), file);

        // Into a world: the visual carries the loaded model; and back.
        let mut world = SceneWorld::new();
        file.apply_to_world(&mut world);
        let mut q = world.query::<&automata_scene::MeshVisual>();
        let visual = q.iter().next().cloned().unwrap();
        drop(q);
        assert!(visual.model.is_some(), "the model loads");
        let again = SceneFile::from_world(&world);
        assert_eq!(again.entities[0].mesh_visual, file.entities[0].mesh_visual);
        assert_eq!(again.entities[0].collider_3d, file.entities[0].collider_3d);

        // Colliders without an offset don't write one.
        let plain = SceneFile {
            version: SCENE_FILE_VERSION,
            entities: vec![EntityData {
                collider_3d: Some(automata_physics::Collider3D::ball(0.5)),
                ..Default::default()
            }],
        };
        assert!(!plain.to_ron().unwrap().contains("offset"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn kitchen_sink_world() -> automata_scene::Scene {
        let mut scene = Scene::new();
        let world = scene.world_mut();
        world.spawn((
            Name("player".into()),
            Transform {
                position: glam::Vec3::new(-4.0, 1.4, 0.0),
                rotation: glam::Quat::from_euler(EulerRot::XYZ, 0.0, 0.7, 0.0),
                scale: glam::Vec3::ONE,
            },
            MeshVisual::cube(0.9, [0.95, 0.45, 0.15, 1.0]),
            RigidBody::kinematic_velocity(),
            Collider3D::capsule(0.5, 0.4),
            CharacterController::new().snap_to_ground(0.5),
            CharacterVelocity::default(),
        ));
        world.spawn((
            Name("sun".into()),
            DirectionalLight {
                direction: glam::Vec3::new(-0.45, -1.0, -0.3),
                color: [1.0, 0.96, 0.88],
                ambient: 0.35,
                shadows: true,
                shadow_distance: 60.0,
                ..Default::default()
            },
        ));
        world.spawn((Camera3D::new(
            glam::Vec3::new(0.0, 2.0, 6.0),
            glam::Vec3::ZERO,
        ),));
        world.spawn((Name("lonely".into()),));
        scene
    }

    #[test]
    fn environment_round_trips_and_tolerates_partial_fields() {
        let mut world = SceneWorld::new();
        world.spawn((automata_renderer::Environment::dusk(),));
        let file = SceneFile::from_world(&world);
        let text = file.to_ron().unwrap();
        let back = SceneFile::from_ron(&text).unwrap();
        assert_eq!(back, file);
        assert_eq!(
            back.entities[0].environment,
            Some(automata_renderer::Environment::dusk())
        );
        // Hand-written files may set only a few fields.
        let partial = SceneFile::from_ron(
            "(version: 1, entities: [(environment: Some((exposure: 2.0, tonemapping: Aces)))])",
        )
        .unwrap();
        let env = partial.entities[0].environment.unwrap();
        assert!((env.exposure - 2.0).abs() < f32::EPSILON);
        assert_eq!(env.tonemapping, automata_renderer::Tonemapping::Aces);
        assert!(!env.fog);
    }

    #[test]
    fn physics_settings_round_trip_and_respawn() {
        let settings = automata_physics::PhysicsSettings {
            rate: 120,
            smooth: false,
            ..Default::default()
        };
        let mut world = SceneWorld::new();
        world.spawn((settings.clone(),));
        let file = SceneFile::from_world(&world);
        let text = file.to_ron().unwrap();
        assert!(text.contains("physics_settings"), "{text}");
        let back = SceneFile::from_ron(&text).unwrap();
        assert_eq!(back, file);
        let mut again = SceneWorld::new();
        back.apply_to_world(&mut again);
        assert_eq!(
            automata_physics::PhysicsSettings::find(&again),
            Some(settings)
        );
    }

    #[test]
    fn post_shaders_round_trip_and_respawn() {
        let mut world = SceneWorld::new();
        let post = automata_scene::PostShader::new("shaders/crt.wgsl").with_params(&[0.3, 2.0]);
        world.spawn((post.clone(),));
        let file = SceneFile::from_world(&world);
        let text = file.to_ron().unwrap();
        assert!(text.contains("shader: \"shaders/crt.wgsl\""), "{text}");
        let back = SceneFile::from_ron(&text).unwrap();
        assert_eq!(back, file);
        let mut again = SceneWorld::new();
        back.apply_to_world(&mut again);
        let mut query = again.query::<&automata_scene::PostShader>();
        assert_eq!((&mut query).into_iter().next(), Some(&post));
    }

    #[test]
    fn joints_round_trip_and_fill_in_defaults() {
        use automata_physics::{Joint, JointKind, JointMotor};
        let mut world = SceneWorld::new();
        let door = Joint::hinge(glam::Vec3::Y)
            .connected_to("Frame")
            .anchor(glam::Vec3::new(-0.5, 0.0, 0.0))
            .limits(0.0, 1.6)
            .motor(JointMotor::target(1.2))
            .break_force(500.0);
        world.spawn((Name::new("Door"), door.clone()));
        let file = SceneFile::from_world(&world);
        let back = SceneFile::from_ron(&file.to_ron().unwrap()).unwrap();
        assert_eq!(back, file);
        assert_eq!(back.entities[0].joint.as_ref(), Some(&door));
        let mut loaded = SceneWorld::new();
        back.apply_to_world(&mut loaded);
        let mut q = loaded.query::<&Joint>();
        assert_eq!(q.iter().next(), Some(&door));
        let partial = SceneFile::from_ron(
            "(version: 1, entities: [(joint: Some((kind: Rope, connected: Some(\"Hook\"))))])",
        )
        .unwrap();
        let rope = partial.entities[0].joint.clone().unwrap();
        assert_eq!(rope.kind, JointKind::Rope);
        assert_eq!(rope.connected.as_deref(), Some("Hook"));
        assert!(rope.enabled && rope.motor.is_none());
    }

    #[test]
    fn weather_and_fog_volumes_round_trip() {
        let mut world = SceneWorld::new();
        let env = Environment {
            weather: automata_renderer::Weather::preset("snow").unwrap(),
            ..Environment::daylight()
        };
        world.spawn((env,));
        let fog = automata_scene::FogVolume {
            density: 0.4,
            ..automata_scene::FogVolume::default()
        };
        world.spawn((fog,));
        let text = SceneFile::from_world(&world).to_ron().unwrap();
        assert!(
            text.contains("weather") && text.contains("fog_volume"),
            "{text}"
        );
        let mut loaded = SceneWorld::new();
        SceneFile::from_ron(&text)
            .unwrap()
            .apply_to_world(&mut loaded);
        let back = *loaded.query::<&Environment>().iter().next().unwrap();
        assert_eq!(back.weather.preset_name(), Some("snow"));
        assert_eq!(
            loaded.query::<&automata_scene::FogVolume>().iter().next(),
            Some(&fog)
        );
    }

    #[test]
    fn force_zones_and_surface_speeds_round_trip() {
        use automata_physics::{Collider2D, Falloff, ForceZone};
        let mut world = SceneWorld::new();
        let pad = ForceZone::impulse(glam::Vec3::Y, 12.0).falloff(Falloff::Linear);
        let belt = Collider2D::cuboid(8.0, 1.0).surface_speed(glam::Vec3::X * 3.0);
        world.spawn((Name::new("Pad"), pad.clone()));
        world.spawn((Name::new("Belt"), belt.clone()));
        let file = SceneFile::from_world(&world);
        let text = file.to_ron().unwrap();
        assert!(text.contains("force_zone") && text.contains("surface_speed"));
        let back = SceneFile::from_ron(&text).unwrap();
        assert_eq!(back, file);
        let mut loaded = SceneWorld::new();
        back.apply_to_world(&mut loaded);
        assert_eq!(loaded.query::<&ForceZone>().iter().next(), Some(&pad));
        assert_eq!(loaded.query::<&Collider2D>().iter().next(), Some(&belt));
        let short = SceneFile::from_ron(
            "(version: 1, entities: [(force_zone: Some((kind: Radial, strength: -4.0)))])",
        )
        .unwrap();
        let well = short.entities[0].force_zone.clone().unwrap();
        assert!(well.enabled && well.strength < 0.0 && well.falloff == Falloff::None);
    }

    #[test]
    fn character_motors_round_trip_without_their_state() {
        use automata_physics::CharacterMotor;
        let mut world = SceneWorld::new();
        let mut motor = CharacterMotor::platformer();
        motor.move_towards(1.0, 0.0); // what it's doing isn't saved
        world.spawn((Name::new("Hero"), motor));
        let file = SceneFile::from_world(&world);
        let text = file.to_ron().unwrap();
        assert!(text.contains("character_motor") && text.contains("jump_speed"));
        assert!(!text.contains("state") && !text.contains("wish"), "{text}");
        let back = SceneFile::from_ron(&text).unwrap();
        assert_eq!(back, file);
        let mut loaded = SceneWorld::new();
        back.apply_to_world(&mut loaded);
        let got = loaded.query::<&CharacterMotor>().iter().next().cloned();
        assert_eq!(got, Some(CharacterMotor::platformer()));
        let short =
            SceneFile::from_ron("(version: 1, entities: [(character_motor: Some((speed: 9.0)))])")
                .unwrap();
        let fast = short.entities[0].character_motor.clone().unwrap();
        assert!((fast.speed - 9.0).abs() < 1e-6 && (fast.jump_speed - 7.0).abs() < 1e-6);
    }

    #[test]
    fn hit_volumes_round_trip() {
        use automata_physics::HitVolume;
        let mut world = SceneWorld::new();
        let fist = HitVolume::sphere(0.15)
            .named("fist")
            .events("punch_on", "punch_off")
            .on_layer("Hitbox")
            .colliding_with(&["Enemy"]);
        world.spawn((Name::new("Hand"), fist.clone()));
        let file = SceneFile::from_world(&world);
        let text = file.to_ron().unwrap();
        assert!(text.contains("hit_volume") && text.contains("punch_on"));
        let back = SceneFile::from_ron(&text).unwrap();
        assert_eq!(back, file);
        let mut loaded = SceneWorld::new();
        back.apply_to_world(&mut loaded);
        assert_eq!(loaded.query::<&HitVolume>().iter().next(), Some(&fist));
        let short = SceneFile::from_ron(
            "(version: 1, entities: [(hit_volume: Some((shape: Capsule(half_height: 0.4, radius: 0.05), active: true)))])",
        )
        .unwrap();
        let blade = short.entities[0].hit_volume.clone().unwrap();
        assert!(blade.active && blade.on_event.is_empty());
    }

    #[test]
    fn projectiles_round_trip() {
        use automata_physics::{OnContact, Projectile};
        let mut world = SceneWorld::new();
        let arrow = Projectile::arrow(45.0).named("arrow").on_layer("Shots");
        world.spawn((Name::new("Arrow"), arrow.clone()));
        let file = SceneFile::from_world(&world);
        let text = file.to_ron().unwrap();
        assert!(text.contains("projectile") && text.contains("Stick"));
        let back = SceneFile::from_ron(&text).unwrap();
        assert_eq!(back, file);
        let mut loaded = SceneWorld::new();
        back.apply_to_world(&mut loaded);
        assert_eq!(loaded.query::<&Projectile>().iter().next(), Some(&arrow));
        let short = SceneFile::from_ron(
            "(version: 1, entities: [(projectile: Some((on_contact: Bounce)))])",
        )
        .unwrap();
        let ball = short.entities[0].projectile.clone().unwrap();
        assert_eq!(ball.on_contact, OnContact::Bounce);
        assert!((ball.lifetime - 5.0).abs() < 1e-6, "defaults fill the rest");
    }

    #[test]
    fn vehicles_round_trip_without_their_inputs() {
        use automata_physics::Vehicle;
        let mut world = SceneWorld::new();
        let mut kart = Vehicle::four_wheels(1.2, 1.6, 0.2, 0.3);
        kart.top_speed = 15.0;
        kart.controls = false;
        let mut driving = kart.clone();
        driving.throttle = 1.0;
        world.spawn((Name::new("Kart"), driving));
        let file = SceneFile::from_world(&world);
        let text = file.to_ron().unwrap();
        assert!(
            text.contains("vehicle") && text.contains("wheel_fl"),
            "{text}"
        );
        let back = SceneFile::from_ron(&text).unwrap();
        assert_eq!(back, file);
        let mut loaded = SceneWorld::new();
        back.apply_to_world(&mut loaded);
        assert_eq!(loaded.query::<&Vehicle>().iter().next(), Some(&kart));
        let car = SceneFile::from_ron("(version: 1, entities: [(vehicle: Some(()))])").unwrap();
        let car = car.entities[0].vehicle.clone().unwrap();
        assert!(car.wheels.is_empty() && car.controls);
    }

    #[test]
    fn attachments_save_their_offset() {
        let mut world = SceneWorld::new();
        let offset = Transform::from_position(glam::Vec3::new(0.0, 0.1, 0.0));
        world.spawn((
            Name::new("Hat"),
            // Where the head was last frame: not saved.
            Transform::from_position(glam::Vec3::new(5.0, 2.0, 0.0)),
            automata_scene::Attachment::new("Robot", "Head", offset),
        ));
        let file = SceneFile::from_world(&world);
        let hat = &file.entities[0];
        assert_eq!(hat.transform, Some(TransformData::from(offset)));
        assert_eq!(
            hat.attach,
            Some(AttachData {
                to: "Robot".into(),
                bone: "Head".into()
            })
        );
        let back = SceneFile::from_ron(&file.to_ron().unwrap()).unwrap();
        assert_eq!(back, file);
        let mut loaded = SceneWorld::new();
        back.apply_to_world(&mut loaded);
        let mut q = loaded.query::<&automata_scene::Attachment>();
        let a = q.iter().next().unwrap();
        assert_eq!(
            (a.to.as_str(), a.bone.as_str(), a.offset),
            ("Robot", "Head", offset)
        );
        let short =
            SceneFile::from_ron("(version: 1, entities: [(attach: Some((to: \"Robot\")))])")
                .unwrap();
        assert_eq!(short.entities[0].attach.as_ref().unwrap().bone, "");
    }

    #[test]
    fn water_round_trips_and_tolerates_partial_fields() {
        let mut world = SceneWorld::new();
        world.spawn((Water::ocean(),));
        let file = SceneFile::from_world(&world);
        let back = SceneFile::from_ron(&file.to_ron().unwrap()).unwrap();
        assert_eq!(back, file);
        assert_eq!(back.entities[0].water, Some(Water::ocean()));
        let partial =
            SceneFile::from_ron("(version: 1, entities: [(water: Some((wave_height: 0.5)))])")
                .unwrap();
        let water = partial.entities[0].water.unwrap();
        assert!((water.wave_height - 0.5).abs() < f32::EPSILON);
        assert_eq!(water.size, Water::default().size);
    }

    #[test]
    fn animations_round_trip_and_fill_in_defaults() {
        let walk = Animation {
            speed: 1.5,
            ..Animation::new("Walking")
        };
        let file = SceneFile {
            version: SCENE_FILE_VERSION,
            entities: vec![EntityData {
                animation: Some(walk.clone()),
                ..EntityData::default()
            }],
        };
        let back = SceneFile::from_ron(&file.to_ron().unwrap()).unwrap();
        assert_eq!(back.entities[0].animation, Some(walk.clone()));
        let partial =
            SceneFile::from_ron("(version: 1, entities: [(animation: Some((clip: \"Idle\")))])")
                .unwrap();
        assert_eq!(partial.entities[0].animation, Some(Animation::new("Idle")));
        // Through a live world and back.
        let mut world = SceneWorld::new();
        let spawned = back.apply_to_world(&mut world);
        assert_eq!(spawned.len(), 1);
        assert_eq!(*world.get::<&Animation>(spawned[0]).unwrap(), walk);
        assert_eq!(
            SceneFile::from_world(&world).entities[0].animation,
            Some(walk)
        );
    }

    #[test]
    fn grass_and_scatter_round_trip_with_their_strokes() {
        let grass = automata_scene::Grass {
            density: 25.0,
            strokes: vec![automata_scene::Dab::paint(
                glam::Vec3::new(1.0, 0.5, 2.0),
                glam::Vec3::Y,
                1.5,
            )],
            ..automata_scene::Grass::area(8.0, 6.0)
        };
        let scatter = automata_scene::Scatter::area(10.0, 10.0);
        let file = SceneFile {
            version: 1,
            entities: vec![EntityData {
                grass: Some(grass.clone()),
                scatter: Some(scatter.clone()),
                ..EntityData::default()
            }],
        };
        let back = SceneFile::from_ron(&file.to_ron().unwrap()).unwrap();
        assert_eq!(back.entities[0].grass.as_ref(), Some(&grass));
        assert_eq!(back.entities[0].scatter.as_ref(), Some(&scatter));
        // Fields left out keep their defaults.
        let partial =
            SceneFile::from_ron("(version: 1, entities: [(grass: Some((area: (4.0, 4.0))))])")
                .unwrap();
        let loaded = partial.entities[0].grass.clone().unwrap();
        assert_eq!(loaded.area, [4.0, 4.0]);
        assert!((loaded.height - automata_scene::Grass::default().height).abs() < f32::EPSILON);
        let mut world = automata_scene::SceneWorld::new();
        partial.apply_to_world(&mut world);
        assert_eq!(world.query::<&automata_scene::Grass>().iter().count(), 1);
    }

    #[test]
    fn terrains_round_trip_compactly() {
        let mut terrain = automata_scene::Terrain::new(64.0, 65);
        terrain.set_heights_with(|x, z| 6.0 * automata_scene::terrain::fbm(x * 0.05, z * 0.05));
        terrain.auto_paint(0.5, 1.0, 35.0);
        let mut world = SceneWorld::new();
        world.spawn((Transform::default(), terrain.clone()));
        let ron = SceneFile::from_world(&world).to_ron().unwrap();
        // Heights and paint travel as PNGs, not as thousands of numbers.
        assert!(ron.len() < 40_000, "{} bytes", ron.len());
        let back = SceneFile::from_ron(&ron).unwrap();
        let loaded = back.entities[0].terrain.clone().unwrap();
        assert_eq!(loaded.resolution(), 65);
        let (lo, hi) = terrain.height_range();
        let step = (hi - lo) / 65535.0;
        for (a, b) in loaded.heights().iter().zip(terrain.heights()) {
            assert!((a - b).abs() <= step, "{a} vs {b}");
        }
        assert_eq!(loaded.splat(), terrain.splat());
        let mut world = SceneWorld::new();
        back.apply_to_world(&mut world);
        assert_eq!(world.query::<&automata_scene::Terrain>().iter().count(), 1);
        // A bare entry is a flat default terrain.
        let flat = SceneFile::from_ron("(version: 1, entities: [(terrain: Some(()))])").unwrap();
        let flat = flat.entities[0].terrain.clone().unwrap();
        assert!(flat.heights().iter().all(|h| h.abs() < f32::EPSILON));
    }

    #[test]
    fn particle_emitters_round_trip_and_simulate_once_loaded() {
        let mut world = SceneWorld::new();
        let fire = ParticleEmitter::preset("fire").unwrap();
        world.spawn((Name("campfire".into()), Transform::IDENTITY, fire.clone()));
        let file = SceneFile::from_world(&world);
        let text = file.to_ron().unwrap();
        let back = SceneFile::from_ron(&text).unwrap();
        assert_eq!(back, file);
        assert_eq!(back.entities[0].particle_emitter, Some(fire));
        // Hand-written files may set only a few fields.
        let partial = SceneFile::from_ron(
            "(version: 1, entities: [(particle_emitter: Some((rate: 5.0, \
             blend: Additive, sprite: Puff)))])",
        )
        .unwrap();
        let emitter = partial.entities[0].particle_emitter.clone().unwrap();
        assert!((emitter.rate - 5.0).abs() < f32::EPSILON);
        assert_eq!(emitter.sprite, automata_scene::ParticleSprite::Puff);
        assert_eq!(emitter.lifetime, ParticleEmitter::default().lifetime);
        // Loaded, it makes particles that reach the draw list.
        let mut live = SceneWorld::new();
        back.apply_to_world(&mut live);
        automata_scene::propagate_transforms(&mut live);
        for _ in 0..30 {
            automata_scene::simulate_particles(&mut live, 1.0 / 60.0);
        }
        let mut draw = automata_renderer::DrawList::new();
        automata_scene::record_draw_list(&live, &mut draw);
        assert_eq!(draw.particle_batches().len(), 1);
        assert!(draw.particle_count() > 10, "{}", draw.particle_count());
    }

    #[test]
    fn particles_2_round_trip_in_scene_files() {
        // Curves, gradients, sub-emitters, collisions, trails and lights.
        let mut world = SceneWorld::new();
        let fireworks = ParticleEmitter::preset("fireworks").unwrap();
        let debris = ParticleEmitter {
            gradient: vec![(0.0, [1.0, 0.4, 0.1, 1.0]), (1.0, [0.1, 0.1, 0.1, 0.0])],
            floor: Some(0.0),
            ..ParticleEmitter::preset("debris").unwrap()
        };
        world.spawn((
            Name("rockets".into()),
            Transform::IDENTITY,
            fireworks.clone(),
        ));
        world.spawn((Name("rubble".into()), Transform::IDENTITY, debris.clone()));
        let text = SceneFile::from_world(&world).to_ron().unwrap();
        let back = SceneFile::from_ron(&text).unwrap();
        assert_eq!(back.entities[0].particle_emitter, Some(fireworks));
        assert_eq!(back.entities[1].particle_emitter, Some(debris));
        // By hand: a sub-emitter and a curve, the rest defaults.
        let partial = SceneFile::from_ron(
            "(version: 1, entities: [(particle_emitter: Some((collision: Bounce, \
             size_curve: [(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)], \
             sub_emitters: [(on: Collision, effect: \"smoke\")])))])",
        )
        .unwrap();
        let emitter = partial.entities[0].particle_emitter.clone().unwrap();
        assert_eq!(emitter.collision, automata_scene::ParticleCollision::Bounce);
        assert_eq!(emitter.size_curve.len(), 3);
        assert_eq!(emitter.sub_emitters[0].effect, "smoke");
        assert!((emitter.sub_emitters[0].chance - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn placed_lights_round_trip_and_save_only_what_differs() {
        let mut world = SceneWorld::new();
        let spot = SpotLight {
            color: [1.0, 0.9, 0.7],
            range: 25.0,
            ..SpotLight::new(12.0, 25.0)
        };
        world.spawn((
            Name("torch".into()),
            Transform::from_position(glam::Vec3::new(0.0, 2.0, -1.0)),
            PointLight::default(),
        ));
        world.spawn((Name("headlight".into()), Transform::IDENTITY, spot));
        let file = SceneFile::from_world(&world);
        let text = file.to_ron().unwrap();
        let back = SceneFile::from_ron(&text).unwrap();
        assert_eq!(back, file);
        assert_eq!(back.entities[0].point_light, Some(PointLight::default()));
        assert_eq!(back.entities[1].spot_light, Some(spot));
        // Defaults stay out of the file.
        assert!(
            !text.contains("shadows") && !text.contains("radius"),
            "{text}"
        );
        // Hand-written files may set only a few fields.
        let partial = SceneFile::from_ron(
            "(version: 1, entities: [(point_light: Some((intensity: 5.0)), \
             spot_light: Some((outer_angle: 40.0, shadows: false)))])",
        )
        .unwrap();
        let point = partial.entities[0].point_light.unwrap();
        assert!((point.intensity - 5.0).abs() < f32::EPSILON);
        assert!(point.shadows);
        assert_eq!(point.color, PointLight::default().color);
        let cone = partial.entities[0].spot_light.unwrap();
        assert!(!cone.shadows);
        assert!((cone.outer_angle - 40.0).abs() < f32::EPSILON);
        // Loaded into a world, both light the frame.
        let mut live = SceneWorld::new();
        back.apply_to_world(&mut live);
        let mut draw = automata_renderer::DrawList::new();
        automata_scene::record_draw_list(&live, &mut draw);
        assert_eq!(draw.point_lights().len(), 2);
    }

    #[test]
    fn empty_world_round_trips() {
        let scene = Scene::new();
        let file = SceneFile::from_world(scene.world());
        let text = file.to_ron().expect("serialize");
        assert!(text.contains("version: 2"));
        let back = SceneFile::from_ron(&text).expect("parse");
        assert_eq!(back, file);
    }

    #[test]
    fn kitchen_sink_round_trips() {
        let scene = kitchen_sink_world();
        let file = SceneFile::from_world(scene.world());
        assert_eq!(file.entities.len(), 4);
        let text = file.to_ron().expect("serialize");
        let back = SceneFile::from_ron(&text).expect("parse");
        assert_eq!(back, file);

        let player = file
            .entities
            .iter()
            .find(|e| e.name.as_deref() == Some("player"))
            .expect("player present");
        let transform = player.transform.expect("transform present");
        assert_eq!(transform.position, [-4.0, 1.4, 0.0]);
        assert!((transform.rotation_euler[1] - 0.7).abs() < 1e-5);
        assert_eq!(
            player.mesh_visual.as_ref().expect("visual").primitive,
            PrimitiveData::Cube { size: 0.9 }
        );
        assert!(player.rigid_body.is_some());
        assert!(player.character_controller.is_some());
    }

    #[test]
    fn ron_output_is_human_readable() {
        let scene = kitchen_sink_world();
        let text = SceneFile::from_world(scene.world())
            .to_ron()
            .expect("serialize");
        assert!(text.contains("name: Some(\"player\")"), "{text}");
        assert!(text.contains("Cube"), "{text}");
        assert!(text.contains("rotation_euler"), "{text}");
    }

    #[test]
    fn from_ron_rejects_garbage() {
        assert!(SceneFile::from_ron("this is not ron").is_err());
    }

    #[test]
    fn from_ron_rejects_newer_versions() {
        let text = "SceneFile(version: 99, entities: [])";
        assert!(SceneFile::from_ron(text).is_err());
    }

    #[test]
    fn missing_fields_default_and_unknown_fields_are_ignored() {
        // A minimal file: entities present, everything else absent.
        let text = "SceneFile(version: 1, entities: [(name: Some(\"crate\"))])";
        let file = SceneFile::from_ron(text).expect("parse");
        assert_eq!(file.entities.len(), 1);
        assert_eq!(file.entities[0].name.as_deref(), Some("crate"));
        assert!(file.entities[0].transform.is_none());
    }

    #[test]
    fn version_1_colliders_keep_their_size_now_they_follow_the_scale() {
        use automata_physics::{Collider2D, Collider3D, Shape2D, Shape3D};
        let scaled = |scale: [f32; 3]| TransformData {
            scale,
            ..TransformData::default()
        };
        let old = SceneFile {
            version: 1,
            entities: vec![
                EntityData {
                    name: Some("floor".into()),
                    transform: Some(scaled([40.0, 0.5, 20.0])),
                    collider_3d: Some(Collider3D::cuboid(40.0, 0.5, 20.0).offset([0.0, 1.0, 4.0])),
                    ..Default::default()
                },
                EntityData {
                    name: Some("hero".into()),
                    transform: Some(scaled([2.0, 2.0, 2.0])),
                    collider_3d: Some(Collider3D::capsule(0.6, 0.3)),
                    ..Default::default()
                },
                EntityData {
                    name: Some("orb".into()),
                    transform: Some(scaled([1.0, 4.0, 2.0])),
                    collider_3d: Some(Collider3D::ball(2.0)),
                    ..Default::default()
                },
                EntityData {
                    name: Some("rock".into()),
                    transform: Some(scaled([3.0, 3.0, 3.0])),
                    collider_3d: Some(Collider3D::mesh("rock.glb").offset([0.0, 3.0, 0.0])),
                    ..Default::default()
                },
                EntityData {
                    name: Some("plank".into()),
                    transform: Some(scaled([4.0, 0.5, 1.0])),
                    collider_2d: Some(Collider2D::cuboid(4.0, 0.5).offset([2.0, 1.0, 0.0])),
                    ..Default::default()
                },
                EntityData {
                    name: Some("unscaled".into()),
                    transform: Some(TransformData::default()),
                    collider_3d: Some(Collider3D::cuboid(2.0, 3.0, 4.0)),
                    ..Default::default()
                },
            ],
        };
        let file = SceneFile::from_ron(&old.to_ron().unwrap()).unwrap();
        assert_eq!(file.version, SCENE_FILE_VERSION);
        let c3 = |i: usize| file.entities[i].collider_3d.clone().unwrap();
        let near = |a: glam::Vec3, b: glam::Vec3| assert!(a.abs_diff_eq(b, 1e-5), "{a} vs {b}");
        let Shape3D::Cuboid { extents } = c3(0).shape else {
            panic!()
        };
        near(extents, glam::Vec3::ONE);
        near(c3(0).offset.into(), glam::Vec3::new(0.0, 2.0, 0.2));
        assert_eq!(
            c3(1).shape,
            Shape3D::Capsule {
                half_height: 0.3,
                radius: 0.15
            }
        );
        assert_eq!(c3(2).shape, Shape3D::Ball { radius: 0.5 });
        assert_eq!(
            c3(3).shape,
            Shape3D::Mesh {
                model: "rock.glb".into()
            }
        );
        near(c3(3).offset.into(), glam::Vec3::Y);
        let c2 = file.entities[4].collider_2d.clone().unwrap();
        assert_eq!(
            c2.shape,
            Shape2D::Cuboid {
                extents: glam::Vec2::ONE
            }
        );
        near(c2.offset.into(), glam::Vec3::new(0.5, 2.0, 0.0));
        assert_eq!(
            c3(5).shape,
            Shape3D::Cuboid {
                extents: glam::Vec3::new(2.0, 3.0, 4.0)
            }
        );
        // Each scaled back by physics, it's the size it was.
        assert_eq!(
            c3(1).shape.scaled(glam::Vec3::splat(2.0)),
            Shape3D::Capsule {
                half_height: 0.6,
                radius: 0.3
            }
        );
        // A current file loads as it is.
        let again = SceneFile::from_ron(&file.to_ron().unwrap()).unwrap();
        assert_eq!(again, file);
    }
}
