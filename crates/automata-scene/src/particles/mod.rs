//! Particle emitters: fire, smoke, sparks, dust, splashes, magic, and
//! motes floating in the air around the camera.
//!
//! A [`ParticleEmitter`] is plain data saved with the scene: how many
//! particles to make, where, how they move, and how they look over their
//! life. [`simulate_particles`] runs them on the CPU each frame (keeping
//! each emitter's live particles in a [`ParticleState`] beside it), and
//! [`crate::record_draw_list`] hands them to the renderer as one
//! [`automata_renderer::ParticleBatch`] per emitter.
//!
//! [`ParticleEmitter::preset`] gives ready-made looks; [`spawn_burst`]
//! fires a one-shot effect at a point (sparks where a shot hits), which
//! cleans itself up when its particles are gone.
//!
//! Beyond the basics an emitter can shape its particles over their life
//! with curves and a colour gradient, push them with wind, turbulence, a
//! vortex or attraction, let them hit the ground and colliders (bounce,
//! die or stick), fire other effects when they're born, die or hit
//! something ([`SubEmitter`]), leave trails or join into a ribbon, draw
//! as small meshes, and light their surroundings. Effects can be kept in
//! `.particles` files (an emitter in RON) and named wherever a preset is.

use automata_renderer::{ParticleBlend, ParticleSprite, Texture};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::{GlobalTransform, SceneWorld, Transform};

mod curves;
mod draw;
mod effects;
mod state;

pub use curves::{curve_problem, gradient_problem, sample as sample_curve};
pub use draw::ParticleLooks;
pub use effects::EFFECT_EXTENSION;
pub use state::ParticleState;
use state::Surroundings;

/// Where an emitter's particles start, in its entity's space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum EmitterShape {
    /// All from the entity's position.
    Point,
    /// Anywhere in a ball of radius `shape_size.x`, flying outward.
    Sphere,
    /// Anywhere in a box of half extents `shape_size`.
    Box,
    /// From a disc of radius `shape_size.x` facing up (+Y).
    #[default]
    Cone,
}

impl EmitterShape {
    /// Every shape.
    pub const ALL: [Self; 4] = [Self::Point, Self::Sphere, Self::Box, Self::Cone];

    /// Its name in the editor.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Point => "Point",
            Self::Sphere => "Sphere",
            Self::Box => "Box",
            Self::Cone => "Cone",
        }
    }
}

/// What particles do when they hit the ground or a collider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum ParticleCollision {
    /// They pass through everything.
    #[default]
    None,
    /// They bounce off, losing `bounce` and `friction`; ones that run out
    /// of speed on the ground come to rest there.
    Bounce,
    /// They die where they hit (rain).
    Die,
    /// They stop where they hit and stay for the rest of their life
    /// (arrows of light, snow on a ledge).
    Stick,
}

impl ParticleCollision {
    /// Every mode.
    pub const ALL: [Self; 4] = [Self::None, Self::Bounce, Self::Die, Self::Stick];

    /// Its name in the editor and scripts.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Bounce => "Bounce",
            Self::Die => "Die",
            Self::Stick => "Stick",
        }
    }
}

/// Where an emitter's particles are simulated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum ParticleSimulation {
    /// On the GPU when it can be and the emitter is big
    /// ([`GPU_AUTO_PARTICLES`] or more), else on the CPU.
    #[default]
    Auto,
    /// Always on the CPU (scripts can read every particle's position).
    Cpu,
    /// On the GPU whenever it can be: on a device that renders into float
    /// textures, for an emitter without collisions, sub-emitters, trails,
    /// ribbons, meshes, lights or `follow_camera`. Otherwise the CPU.
    Gpu,
}

impl ParticleSimulation {
    /// Every mode.
    pub const ALL: [Self; 3] = [Self::Auto, Self::Cpu, Self::Gpu];

    /// Its name in the editor and scripts.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Cpu => "CPU",
            Self::Gpu => "GPU",
        }
    }
}

/// How many particles (`max_particles`) make an emitter simulate on the
/// GPU when its [`ParticleSimulation`] is `Auto`.
pub const GPU_AUTO_PARTICLES: u32 = 2_048;

/// When a [`SubEmitter`] fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum SubEmitterEvent {
    /// As each particle is made (a puff at a muzzle).
    Birth,
    /// Where each particle dies (fireworks bursting).
    #[default]
    Death,
    /// Where a particle hits the ground or a collider (rain splashing);
    /// the burst faces away from the surface.
    Collision,
}

impl SubEmitterEvent {
    /// Every event.
    pub const ALL: [Self; 3] = [Self::Birth, Self::Death, Self::Collision];

    /// Its name in the editor and scripts.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Birth => "Birth",
            Self::Death => "Death",
            Self::Collision => "Collision",
        }
    }
}

/// Another effect an emitter's particles set off: a one-off burst where a
/// particle is born, dies or hits something. Sparks that smoke, rain that
/// splashes, rockets that burst.
///
/// The burst plays where it was set off and is drawn with the emitter
/// that fired it; its own sub-emitters don't fire (one level deep).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubEmitter {
    /// When it fires.
    pub on: SubEmitterEvent,
    /// The effect: a preset name (`"smoke"`) or a `.particles` file.
    pub effect: String,
    /// Particles per burst; 0 = the effect's own burst (or a second's
    /// worth of a continuous one).
    pub count: u32,
    /// The chance each event fires it, 0..1 (0.2 = one in five).
    pub chance: f32,
    /// Turns a birth or death burst to fly along the particle's motion
    /// instead of up. (Collision bursts always face away from the surface.)
    pub align: bool,
}

impl Default for SubEmitter {
    fn default() -> Self {
        Self {
            on: SubEmitterEvent::Death,
            effect: String::new(),
            count: 0,
            chance: 1.0,
            align: false,
        }
    }
}

/// The most keys a curve or gradient keeps.
pub const MAX_CURVE_KEYS: usize = 32;
/// The most sub-emitters an emitter has.
pub const MAX_SUB_EMITTERS: usize = 8;
/// The most lights one emitter adds.
pub const MAX_EMITTER_LIGHTS: u32 = 16;

/// The built-in looks, by name.
pub const PRESETS: [&str; 14] = [
    "Fire",
    "Smoke",
    "Sparks",
    "Dust",
    "Splash",
    "Magic",
    "Motes",
    "Embers",
    "Fireworks",
    "Starburst",
    "Debris",
    "Swirl",
    "Waterfall",
    "Spell",
];

/// Makes particles: a scene component (saved with the scene).
///
/// Particles leave within `cone_angle` of the entity's up (+Y) axis
/// (spheres fly outward instead), slow down by `drag`, fall by `gravity`
/// (negative rises, like smoke), and over their `lifetime` grow or shrink
/// from `size[0]` to `size[1]` and fade from `color` to `color_end`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools)] // independent switches, as in the editor
pub struct ParticleEmitter {
    /// Making new particles (existing ones live out their lives either way).
    pub emitting: bool,
    /// New particles per second.
    pub rate: f32,
    /// Particles made all at once when it starts.
    pub burst: u32,
    /// Seconds it makes particles for; 0 = forever.
    pub duration: f32,
    /// Despawns the entity once it's done making particles and the last
    /// one is gone (one-off effects).
    pub one_shot: bool,
    /// The most alive at once.
    pub max_particles: u32,
    /// How long each lives: between `lifetime[0]` and `lifetime[1]` seconds.
    pub lifetime: [f32; 2],
    /// Where they start.
    pub shape: EmitterShape,
    /// The shape's size: a sphere's or cone's radius (x), a box's half
    /// extents (m).
    pub shape_size: [f32; 3],
    /// How far from straight up they may leave (degrees; 180 = any way).
    pub cone_angle: f32,
    /// Starting speed: between `speed[0]` and `speed[1]` m/s.
    pub speed: [f32; 2],
    /// Downward acceleration (m/s²; 9.81 falls like a stone, negative rises).
    pub gravity: f32,
    /// How quickly they slow down (per second; 0 = never).
    pub drag: f32,
    /// Size at birth and at death (m).
    pub size: [f32; 2],
    /// How much sizes vary (0 = all the same, 1 = down to nothing).
    pub size_spread: f32,
    /// Colour at birth (linear RGBA; over 1 glows on Beautiful).
    pub color: [f32; 4],
    /// Colour at death.
    pub color_end: [f32; 4],
    /// The share of its life a particle takes to fade in (0..1).
    pub fade_in: f32,
    /// The share of its life it takes to fade out at the end (0..1).
    pub fade_out: f32,
    /// The fastest they spin (radians per second, either way).
    pub spin: f32,
    /// Stretches particles back along their motion: the streak is this
    /// many seconds of travel (sparks; 0 = round).
    pub stretch: f32,
    /// How they blend: over the scene (smoke) or adding light (fire).
    pub blend: ParticleBlend,
    /// Lit by the sun and lights (smoke, dust), or glowing (fire, sparks).
    pub lit: bool,
    /// Fade over this many metres where they meet the scene behind (0 = a
    /// hard edge).
    pub soft: f32,
    /// The built-in sprite, when there's no `texture`.
    pub sprite: ParticleSprite,
    /// An image file to use instead of the built-in sprite (empty = none).
    pub texture: String,
    /// The image's frames, columns by rows; a sheet of more than one plays
    /// once over each particle's life.
    pub sheet: [u32; 2],
    /// Particles stay where they were made when the entity moves (smoke
    /// trails); off, they move with it.
    pub world_space: bool,
    /// Fills the air around the camera wherever it goes (dust motes, snow,
    /// pollen): the box the particles are made in (twice `shape_size`, at
    /// least half a metre a side) repeats through space, and each particle
    /// is drawn at its copy nearest the camera.
    pub follow_camera: bool,

    // ---- Over their life ----
    /// How size goes from `size[0]` to `size[1]` over a particle's life:
    /// `(time, blend)` keys, time 0..1 through its life, blend 0 =
    /// `size[0]` and 1 = `size[1]` (a 0, 1, 0 curve grows then shrinks).
    /// Empty = a straight line.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub size_curve: Vec<[f32; 2]>,
    /// Colours over a particle's life: `(time, [r, g, b, a])` keys, time
    /// 0..1. Replaces `color` and `color_end` when it has any keys.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gradient: Vec<(f32, [f32; 4])>,
    /// Multiplies opacity over a particle's life: `(time, opacity)` keys
    /// (on top of `fade_in` and `fade_out`). Empty = 1 throughout.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub opacity_curve: Vec<[f32; 2]>,
    /// Multiplies how fast particles move over their life: `(time,
    /// factor)` keys (a burst that hangs in the air, then drifts). Empty =
    /// 1 throughout.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub speed_curve: Vec<[f32; 2]>,
    /// Plays the image's frames at this many per second, looping (0 = once
    /// over each particle's life).
    #[serde(skip_serializing_if = "unset::zero")]
    pub sheet_fps: f32,
    /// Starts each particle on a random frame of the image (with
    /// `sheet_fps` 0: shows that one frame all its life, as variants).
    #[serde(skip_serializing_if = "unset::off")]
    pub sheet_random: bool,

    // ---- Forces ----
    /// How much the Environment's wind pushes them (0 = not at all, 1 = a
    /// gale pushes at 6 m/s²; negative blows them upwind).
    #[serde(skip_serializing_if = "unset::zero")]
    pub wind: f32,
    /// Strength of a swirling, noisy push (m/s²): smoke that curls,
    /// embers that wander.
    #[serde(skip_serializing_if = "unset::zero")]
    pub turbulence: f32,
    /// The size of the turbulence's swirls (m).
    #[serde(skip_serializing_if = "unset::one")]
    pub turbulence_scale: f32,
    /// Spins particles around the emitter's up axis (negative the other
    /// way); stronger farther out.
    #[serde(skip_serializing_if = "unset::zero")]
    pub vortex: f32,
    /// Pulls particles toward the emitter (m/s²; negative pushes away).
    #[serde(skip_serializing_if = "unset::zero")]
    pub attract: f32,

    // ---- Collisions ----
    /// What they do when they hit the `floor` or a collider. Colliders
    /// need the game's physics (Play, or a running game); particles that
    /// `follow_camera` never collide.
    #[serde(skip_serializing_if = "unset::collision")]
    pub collision: ParticleCollision,
    /// How much speed a bounce keeps, 0..1.
    #[serde(skip_serializing_if = "unset::bounce")]
    pub bounce: f32,
    /// How much sliding speed each bounce loses, 0..1.
    #[serde(skip_serializing_if = "unset::friction")]
    pub friction: f32,
    /// A flat floor at this height (world Y, m) they hit as well as the
    /// colliders; `None` = colliders only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub floor: Option<f32>,

    // ---- Sub-emitters ----
    /// Effects set off where particles are born, die or hit something (at
    /// most 8).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sub_emitters: Vec<SubEmitter>,

    // ---- Trails ----
    /// Each particle leaves a trail this many seconds long (0 = none).
    #[serde(skip_serializing_if = "unset::zero")]
    pub trail: f32,
    /// A trail's width where it leaves the particle, times the particle's
    /// size; it narrows and fades to nothing at the end. Also a ribbon's
    /// width.
    #[serde(skip_serializing_if = "unset::one")]
    pub trail_width: f32,
    /// Joins the particles into one ribbon, oldest to newest, instead of
    /// drawing each (a sword's swish, a comet's tail from a moving emitter).
    #[serde(skip_serializing_if = "unset::off")]
    pub ribbon: bool,

    // ---- Meshes ----
    /// Draws each particle as a small mesh instead of a sprite: `"cube"`,
    /// `"sphere"`, or a model file (debris, leaves, coins). They tumble by
    /// `spin`, take their colour from `color`, and shrink instead of
    /// fading. Empty = sprites.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mesh: String,

    // ---- Light ----
    /// Up to this many of the particles light their surroundings (sparks,
    /// embers, a fire's flicker; at most 16, and each frame shades only as
    /// many lights as the graphics quality allows).
    #[serde(skip_serializing_if = "unset::count")]
    pub lights: u32,
    /// Those lights' brightness, times each particle's colour.
    #[serde(skip_serializing_if = "unset::one")]
    pub light_intensity: f32,
    /// How far their light reaches (m).
    #[serde(skip_serializing_if = "unset::light_range")]
    pub light_range: f32,

    // ---- Performance ----
    /// Where its particles are simulated: `Auto` (the GPU for big
    /// emitters, where it can), `Cpu` or `Gpu`.
    #[serde(skip_serializing_if = "unset::simulation")]
    pub simulation: ParticleSimulation,
    /// Past this distance from the camera (m) it makes fewer particles,
    /// down to a tenth at ten times it (0 = always all).
    #[serde(skip_serializing_if = "unset::zero")]
    pub lod_distance: f32,
    /// Past this distance from the camera (m) it makes none and draws
    /// nothing; the ones it has live out their lives (0 = never).
    #[serde(skip_serializing_if = "unset::zero")]
    pub cull_distance: f32,
}

/// What scene files leave out: Particles 2.0 fields at their defaults, so
/// files written before them (and emitters that don't use them) stay as
/// they were.
mod unset {
    use super::ParticleCollision;

    #[allow(clippy::trivially_copy_pass_by_ref)] // serde passes a reference
    fn same(v: &f32, default: f32) -> bool {
        v.to_bits() == default.to_bits()
    }
    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub fn zero(v: &f32) -> bool {
        same(v, 0.0)
    }
    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub fn one(v: &f32) -> bool {
        same(v, 1.0)
    }
    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub fn bounce(v: &f32) -> bool {
        same(v, 0.5)
    }
    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub fn friction(v: &f32) -> bool {
        same(v, 0.2)
    }
    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub fn light_range(v: &f32) -> bool {
        same(v, 3.0)
    }
    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub fn off(v: &bool) -> bool {
        !*v
    }
    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub fn count(v: &u32) -> bool {
        *v == 0
    }
    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub fn collision(v: &ParticleCollision) -> bool {
        *v == ParticleCollision::None
    }
    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub fn simulation(v: &super::ParticleSimulation) -> bool {
        *v == super::ParticleSimulation::Auto
    }
}

impl Default for ParticleEmitter {
    fn default() -> Self {
        Self {
            emitting: true,
            rate: 20.0,
            burst: 0,
            duration: 0.0,
            one_shot: false,
            max_particles: 500,
            lifetime: [1.0, 2.0],
            shape: EmitterShape::Cone,
            shape_size: [0.1, 0.1, 0.1],
            cone_angle: 25.0,
            speed: [1.0, 2.0],
            gravity: 0.0,
            drag: 0.0,
            size: [0.3, 0.6],
            size_spread: 0.2,
            color: [1.0, 1.0, 1.0, 1.0],
            color_end: [1.0, 1.0, 1.0, 0.0],
            fade_in: 0.1,
            fade_out: 0.3,
            spin: 0.0,
            stretch: 0.0,
            blend: ParticleBlend::Alpha,
            lit: false,
            soft: 0.5,
            sprite: ParticleSprite::Dot,
            texture: String::new(),
            sheet: [1, 1],
            world_space: true,
            follow_camera: false,
            size_curve: Vec::new(),
            gradient: Vec::new(),
            opacity_curve: Vec::new(),
            speed_curve: Vec::new(),
            sheet_fps: 0.0,
            sheet_random: false,
            wind: 0.0,
            turbulence: 0.0,
            turbulence_scale: 1.0,
            vortex: 0.0,
            attract: 0.0,
            collision: ParticleCollision::None,
            bounce: 0.5,
            friction: 0.2,
            floor: None,
            sub_emitters: Vec::new(),
            trail: 0.0,
            trail_width: 1.0,
            ribbon: false,
            mesh: String::new(),
            lights: 0,
            light_intensity: 1.0,
            light_range: 3.0,
            simulation: ParticleSimulation::Auto,
            lod_distance: 0.0,
            cull_distance: 0.0,
        }
    }
}

impl ParticleEmitter {
    /// A built-in look by name, any case (see [`PRESETS`]): `"fire"`,
    /// `"smoke"`, `"sparks"` (a one-off burst), `"dust"` (motes drifting
    /// in a 8 x 3 x 8 m box), `"splash"` (a one-off burst), `"magic"` or
    /// `"motes"` (specks of dust all around the camera that glint where
    /// the sun reaches them), `"embers"` (sparks that wander up on the
    /// wind and light what's near), `"fireworks"` (rockets with trails that
    /// burst into a `"starburst"`), `"debris"` (a one-off burst of tumbling
    /// cubes that bounce off colliders) or `"swirl"` (motes spiralling up
    /// around the emitter, with trails).
    #[must_use]
    #[allow(clippy::too_many_lines)] // one table of looks
    pub fn preset(name: &str) -> Option<Self> {
        let base = Self::default();
        Some(match name.to_ascii_lowercase().as_str() {
            "fire" => Self {
                rate: 45.0,
                max_particles: 200,
                lifetime: [0.6, 1.1],
                shape_size: [0.25, 0.1, 0.25],
                cone_angle: 12.0,
                speed: [0.6, 1.4],
                gravity: -1.8,
                drag: 0.8,
                size: [0.6, 0.15],
                size_spread: 0.35,
                color: [2.0, 1.15, 0.4, 1.0],
                color_end: [1.2, 0.18, 0.03, 1.0],
                fade_in: 0.12,
                fade_out: 0.5,
                spin: 1.2,
                blend: ParticleBlend::Additive,
                soft: 0.3,
                sprite: ParticleSprite::Flame,
                ..base
            },
            "smoke" => Self {
                rate: 7.0,
                max_particles: 100,
                lifetime: [3.5, 5.5],
                shape_size: [0.2, 0.1, 0.2],
                cone_angle: 10.0,
                speed: [0.5, 0.9],
                gravity: -0.25,
                drag: 0.3,
                size: [0.5, 2.6],
                size_spread: 0.3,
                color: [0.3, 0.29, 0.28, 0.5],
                color_end: [0.55, 0.55, 0.56, 0.0],
                fade_in: 0.15,
                fade_out: 0.5,
                spin: 0.4,
                lit: true,
                soft: 0.8,
                sprite: ParticleSprite::Puff,
                ..base
            },
            "sparks" => Self {
                rate: 0.0,
                burst: 24,
                one_shot: true,
                max_particles: 200,
                lifetime: [0.25, 0.6],
                shape: EmitterShape::Point,
                cone_angle: 70.0,
                speed: [3.0, 7.0],
                gravity: 9.81,
                drag: 1.5,
                size: [0.07, 0.03],
                size_spread: 0.3,
                // Bright enough to read against a daylight sky.
                color: [8.0, 4.0, 1.2, 1.0],
                color_end: [4.0, 0.9, 0.1, 1.0],
                fade_in: 0.0,
                fade_out: 0.4,
                stretch: 0.03,
                blend: ParticleBlend::Additive,
                soft: 0.0,
                sprite: ParticleSprite::Spark,
                ..base
            },
            "dust" => Self {
                rate: 6.0,
                max_particles: 120,
                lifetime: [5.0, 8.0],
                shape: EmitterShape::Box,
                shape_size: [4.0, 1.5, 4.0],
                cone_angle: 180.0,
                speed: [0.02, 0.08],
                drag: 0.2,
                size: [0.04, 0.04],
                size_spread: 0.5,
                color: [1.0, 0.95, 0.85, 0.6],
                color_end: [1.0, 0.95, 0.85, 0.6],
                fade_in: 0.3,
                fade_out: 0.4,
                lit: true,
                soft: 0.0,
                ..base
            },
            "splash" => Self {
                rate: 0.0,
                burst: 40,
                one_shot: true,
                max_particles: 200,
                lifetime: [0.6, 1.1],
                shape_size: [0.3, 0.1, 0.3],
                cone_angle: 30.0,
                speed: [2.5, 5.0],
                gravity: 9.81,
                drag: 0.4,
                size: [0.12, 0.3],
                size_spread: 0.4,
                color: [0.85, 0.92, 1.0, 0.8],
                color_end: [0.85, 0.92, 1.0, 0.0],
                fade_in: 0.0,
                fade_out: 0.5,
                stretch: 0.02,
                lit: true,
                soft: 0.2,
                ..base
            },
            "magic" => Self {
                rate: 30.0,
                max_particles: 150,
                lifetime: [1.0, 1.8],
                shape: EmitterShape::Sphere,
                shape_size: [0.4, 0.4, 0.4],
                speed: [0.1, 0.4],
                gravity: -0.4,
                drag: 0.5,
                size: [0.18, 0.02],
                size_spread: 0.3,
                color: [0.6, 0.4, 2.0, 1.0],
                color_end: [1.5, 0.5, 2.0, 1.0],
                fade_in: 0.2,
                fade_out: 0.5,
                spin: 2.0,
                blend: ParticleBlend::Additive,
                soft: 0.0,
                sprite: ParticleSprite::Star,
                ..base
            },
            "motes" => Self {
                rate: 32.0,
                burst: 260,
                max_particles: 320,
                lifetime: [6.0, 10.0],
                shape: EmitterShape::Box,
                shape_size: [5.0, 2.5, 5.0],
                cone_angle: 180.0,
                speed: [0.02, 0.1],
                gravity: -0.01,
                drag: 0.3,
                size: [0.035, 0.035],
                size_spread: 0.6,
                color: [1.0, 0.95, 0.82, 0.8],
                color_end: [1.0, 0.95, 0.82, 0.8],
                fade_in: 0.2,
                fade_out: 0.3,
                blend: ParticleBlend::Additive,
                lit: true,
                soft: 0.0,
                follow_camera: true,
                ..base
            },
            "embers" => Self {
                rate: 14.0,
                max_particles: 120,
                lifetime: [2.0, 3.5],
                shape_size: [0.3, 0.1, 0.3],
                cone_angle: 20.0,
                speed: [0.6, 1.4],
                gravity: -0.6,
                drag: 0.6,
                size: [0.05, 0.02],
                size_spread: 0.4,
                color: [6.0, 2.2, 0.5, 1.0],
                color_end: [2.5, 0.4, 0.05, 1.0],
                fade_in: 0.05,
                fade_out: 0.5,
                blend: ParticleBlend::Additive,
                soft: 0.0,
                sprite: ParticleSprite::Spark,
                turbulence: 2.5,
                turbulence_scale: 0.6,
                wind: 0.6,
                lights: 2,
                light_intensity: 0.15,
                light_range: 2.5,
                ..base
            },
            "fireworks" => Self {
                rate: 0.8,
                burst: 1,
                max_particles: 8,
                lifetime: [1.1, 1.5],
                shape: EmitterShape::Point,
                cone_angle: 12.0,
                speed: [10.0, 13.0],
                gravity: 9.81,
                drag: 0.2,
                size: [0.12, 0.08],
                size_spread: 0.0,
                color: [6.0, 3.5, 1.5, 1.0],
                color_end: [6.0, 3.0, 1.0, 1.0],
                fade_in: 0.0,
                fade_out: 0.05,
                blend: ParticleBlend::Additive,
                soft: 0.0,
                sprite: ParticleSprite::Spark,
                trail: 0.5,
                trail_width: 0.8,
                sub_emitters: vec![SubEmitter {
                    on: SubEmitterEvent::Death,
                    effect: "starburst".into(),
                    ..SubEmitter::default()
                }],
                lights: 1,
                light_intensity: 0.3,
                light_range: 6.0,
                ..base
            },
            "starburst" => Self {
                rate: 0.0,
                burst: 70,
                one_shot: true,
                max_particles: 200,
                lifetime: [1.0, 1.6],
                shape: EmitterShape::Sphere,
                shape_size: [0.05, 0.05, 0.05],
                speed: [5.0, 7.0],
                gravity: 2.5,
                drag: 1.4,
                size: [0.1, 0.05],
                size_spread: 0.3,
                gradient: vec![
                    (0.0, [8.0, 6.0, 3.0, 1.0]),
                    (0.3, [6.0, 1.5, 3.5, 1.0]),
                    (1.0, [1.5, 0.3, 2.5, 0.0]),
                ],
                fade_in: 0.0,
                fade_out: 0.3,
                blend: ParticleBlend::Additive,
                soft: 0.0,
                sprite: ParticleSprite::Spark,
                trail: 0.25,
                trail_width: 0.7,
                lights: 3,
                light_intensity: 0.4,
                light_range: 10.0,
                ..base
            },
            "debris" => Self {
                rate: 0.0,
                burst: 24,
                one_shot: true,
                max_particles: 100,
                lifetime: [2.5, 3.5],
                shape_size: [0.2, 0.1, 0.2],
                cone_angle: 55.0,
                speed: [3.0, 6.0],
                gravity: 9.81,
                drag: 0.1,
                size: [0.15, 0.15],
                size_spread: 0.5,
                color: [0.45, 0.42, 0.38, 1.0],
                color_end: [0.45, 0.42, 0.38, 1.0],
                fade_in: 0.0,
                fade_out: 0.15,
                spin: 8.0,
                lit: true,
                soft: 0.0,
                mesh: "cube".into(),
                collision: ParticleCollision::Bounce,
                bounce: 0.35,
                friction: 0.4,
                ..base
            },
            "swirl" => Self {
                rate: 40.0,
                max_particles: 200,
                lifetime: [1.5, 2.2],
                shape_size: [0.8, 0.1, 0.8],
                cone_angle: 5.0,
                speed: [0.3, 0.6],
                gravity: -1.5,
                drag: 2.0,
                size: [0.08, 0.02],
                size_spread: 0.3,
                color: [0.4, 1.2, 2.0, 1.0],
                color_end: [1.6, 0.4, 2.0, 1.0],
                fade_in: 0.15,
                fade_out: 0.5,
                blend: ParticleBlend::Additive,
                soft: 0.0,
                sprite: ParticleSprite::Star,
                vortex: 1.5,
                attract: 0.5,
                trail: 0.3,
                trail_width: 0.6,
                ..base
            },
            "waterfall" => Self {
                rate: 2_400.0,
                max_particles: 6_000,
                lifetime: [1.4, 2.0],
                shape: EmitterShape::Box,
                shape_size: [1.2, 0.05, 0.12],
                cone_angle: 10.0,
                speed: [0.3, 0.8],
                gravity: 9.8,
                drag: 0.2,
                size: [0.16, 0.55],
                size_spread: 0.4,
                color: [0.78, 0.88, 0.98, 0.5],
                color_end: [0.92, 0.96, 1.0, 0.0],
                fade_in: 0.05,
                fade_out: 0.35,
                stretch: 0.03,
                lit: true,
                soft: 0.4,
                sprite: ParticleSprite::Puff,
                turbulence: 0.8,
                turbulence_scale: 0.7,
                lod_distance: 30.0,
                cull_distance: 150.0,
                ..base
            },
            "spell" => Self {
                rate: 90.0,
                max_particles: 400,
                lifetime: [1.0, 1.6],
                shape_size: [0.9, 0.1, 0.9],
                cone_angle: 4.0,
                speed: [0.2, 0.6],
                gravity: -0.8,
                drag: 1.2,
                size: [0.14, 0.0],
                size_spread: 0.4,
                color: [0.5, 0.8, 2.4, 1.0],
                color_end: [1.8, 0.5, 2.4, 1.0],
                gradient: vec![
                    (0.0, [0.6, 0.9, 2.6, 1.0]),
                    (0.6, [1.2, 0.6, 2.6, 1.0]),
                    (1.0, [2.0, 0.4, 1.6, 0.0]),
                ],
                fade_in: 0.1,
                fade_out: 0.3,
                spin: 3.0,
                blend: ParticleBlend::Additive,
                soft: 0.0,
                sprite: ParticleSprite::Star,
                vortex: 3.0,
                attract: 0.8,
                ..base
            },
            _ => return None,
        })
    }

    /// The box `follow_camera` particles repeat in, metres per side.
    #[must_use]
    pub fn wrap_box(&self) -> [f32; 3] {
        self.shape_size.map(|h| (h * 2.0).max(0.5))
    }

    /// Whether its particles can be simulated on the GPU: nothing it does
    /// needs the CPU (collisions, sub-emitters, trails, ribbons, meshes,
    /// lights, following the camera).
    #[must_use]
    pub fn can_simulate_on_gpu(&self) -> bool {
        self.collision == ParticleCollision::None
            && self.sub_emitters.is_empty()
            && self.trail <= 0.0
            && !self.ribbon
            && self.mesh.trim().is_empty()
            && self.lights == 0
            && !self.follow_camera
    }

    /// Whether it asks to be simulated on the GPU (where the device can):
    /// `Gpu`, or `Auto` with [`GPU_AUTO_PARTICLES`] or more, and nothing
    /// that needs the CPU.
    #[must_use]
    pub fn wants_gpu(&self) -> bool {
        self.can_simulate_on_gpu()
            && match self.simulation {
                ParticleSimulation::Cpu => false,
                ParticleSimulation::Gpu => true,
                ParticleSimulation::Auto => self.max_particles >= GPU_AUTO_PARTICLES,
            }
    }

    /// About how far from the emitter its particles get (m): its shape,
    /// how far they fly and fall in a lifetime, and their size. Slowed by
    /// drag; a bound for culling, not exact.
    #[must_use]
    pub fn reach(&self) -> f32 {
        let life = self.lifetime[0].max(self.lifetime[1]).max(0.0);
        // Drag k: distance v(1 - e^-kt)/k instead of vt.
        let slowed = |t: f32| {
            let k = self.drag.max(0.0);
            if k < 1e-3 {
                t
            } else {
                (1.0 - (-k * t).exp()) / k
            }
        };
        let speed = self.speed[0].abs().max(self.speed[1].abs());
        let fly = speed * slowed(life);
        let fall = 0.5 * self.gravity.abs() * life * life;
        let fall = if self.drag > 1e-3 {
            // Terminal velocity g/k.
            fall.min(self.gravity.abs() / self.drag * life)
        } else {
            fall
        };
        let wind = self.wind.abs() * state::WIND_ACCEL * 0.5 * life * life;
        let swirl = (self.turbulence + self.attract.abs() + self.vortex.abs()) * 0.5 * life * life;
        let shape = Vec3::from(self.shape_size).abs().length();
        let size = self.size[0].abs().max(self.size[1].abs());
        (shape + fly + fall + wind.min(50.0) + swirl.min(50.0) + size).min(10_000.0)
    }

    /// The share of its rate it keeps at `distance` from the camera:
    /// everything inside `lod_distance`, falling off with distance past
    /// it (to a tenth), and nothing past `cull_distance`.
    #[must_use]
    pub fn lod_at(&self, distance: f32) -> f32 {
        if self.cull_distance > 0.0 && distance > self.cull_distance {
            return 0.0;
        }
        if self.lod_distance > 0.0 && distance > self.lod_distance {
            return (self.lod_distance / distance).clamp(0.1, 1.0);
        }
        1.0
    }

    /// The preset this emitter is exactly (see [`PRESETS`]), if any.
    #[must_use]
    pub fn preset_name(&self) -> Option<&'static str> {
        PRESETS
            .into_iter()
            .find(|name| Self::preset(name).as_ref() == Some(self))
    }
}

/// A value for [`ParticleEmitter::set_field`], as scripts send them.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    /// `True` / `False`.
    Bool(bool),
    /// A number.
    Number(f32),
    /// A tuple of numbers.
    Numbers(Vec<f32>),
    /// A name or path (`None` from a script arrives as an empty one).
    Text(String),
    /// A list of values that aren't all numbers: curve keys
    /// (`[[0, 1], [1, 0]]`), gradient keys, sub-emitters.
    List(Vec<FieldValue>),
    /// Named values: one sub-emitter (`{"on": "death", "effect": "smoke"}`).
    Map(Vec<(String, FieldValue)>),
}

impl ParticleEmitter {
    /// Every field's name, as scripts and scene files spell it.
    pub const FIELDS: [&'static str; 55] = [
        "emitting",
        "rate",
        "burst",
        "duration",
        "one_shot",
        "max_particles",
        "lifetime",
        "shape",
        "shape_size",
        "cone_angle",
        "speed",
        "gravity",
        "drag",
        "size",
        "size_spread",
        "color",
        "color_end",
        "fade_in",
        "fade_out",
        "spin",
        "stretch",
        "blend",
        "lit",
        "soft",
        "sprite",
        "texture",
        "sheet",
        "world_space",
        "follow_camera",
        "size_curve",
        "gradient",
        "opacity_curve",
        "speed_curve",
        "sheet_fps",
        "sheet_random",
        "wind",
        "turbulence",
        "turbulence_scale",
        "vortex",
        "attract",
        "collision",
        "bounce",
        "friction",
        "floor",
        "sub_emitters",
        "trail",
        "trail_width",
        "ribbon",
        "mesh",
        "lights",
        "light_intensity",
        "light_range",
        "simulation",
        "lod_distance",
        "cull_distance",
    ];

    /// Sets field `name` (see [`Self::FIELDS`]) from a script's value,
    /// clamped to what makes sense. Pairs (`lifetime`, `speed`, `size`)
    /// take one number for both; colours take RGB or RGBA; names (`shape`,
    /// `blend`, `sprite`, `collision`) any case. Curves take `(time,
    /// value)` pairs, gradients `(time, (r, g, b, a))` (or `(time, r, g,
    /// b, a)`), sub-emitters a list of maps with `on`, `effect`, `count`,
    /// `chance` and `align`; an empty list clears them. `floor` takes a
    /// height, or nothing for none.
    ///
    /// # Errors
    ///
    /// An unknown field, or a value of the wrong kind.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::too_many_lines,
        clippy::items_after_statements
    )] // counts; one arm per field
    pub fn set_field(&mut self, name: &str, value: &FieldValue) -> Result<(), String> {
        let wrong = || format!("wrong kind of value for {name}: {}", value.describe());
        let number = || match value {
            FieldValue::Number(v) if v.is_finite() => Ok(*v),
            _ => Err(wrong()),
        };
        let flag = || match value {
            FieldValue::Bool(b) => Ok(*b),
            FieldValue::Number(v) => Ok(*v != 0.0),
            _ => Err(wrong()),
        };
        let count = || number().map(|v| v.max(0.0).round() as u32);
        let numbers = |n: usize| match value {
            FieldValue::Number(v) => Ok(vec![*v; n]),
            FieldValue::Numbers(v) if v.len() >= n && v.iter().all(|x| x.is_finite()) => {
                Ok(v.clone())
            }
            _ => Err(wrong()),
        };
        let pair = || numbers(2).map(|v| [v[0], v[1]]);
        let color = || match value {
            FieldValue::Numbers(v) if v.len() == 3 => Ok([v[0], v[1], v[2], 1.0]),
            FieldValue::Numbers(v) if v.len() == 4 => Ok([v[0], v[1], v[2], v[3]]),
            _ => Err(wrong()),
        };
        let text = || match value {
            FieldValue::Text(s) => Ok(s.clone()),
            _ => Err(wrong()),
        };
        fn named<T: Copy>(
            text: &str,
            all: &[T],
            label: impl Fn(T) -> &'static str,
        ) -> Result<T, String> {
            all.iter()
                .copied()
                .find(|&x| label(x).eq_ignore_ascii_case(text))
                .ok_or_else(|| {
                    let options: Vec<String> =
                        all.iter().map(|&x| label(x).to_lowercase()).collect();
                    format!(
                        "unknown value {text:?}; expected one of {}",
                        options.join(", ")
                    )
                })
        }
        match name {
            "emitting" => self.emitting = flag()?,
            "rate" => self.rate = number()?.max(0.0),
            "burst" => self.burst = count()?,
            "duration" => self.duration = number()?.max(0.0),
            "one_shot" => self.one_shot = flag()?,
            "max_particles" => self.max_particles = count()?,
            "lifetime" => {
                let [a, b] = pair()?;
                self.lifetime = [a.max(0.01), b.max(a.max(0.01))];
            }
            "shape" => self.shape = named(&text()?, &EmitterShape::ALL, EmitterShape::label)?,
            "shape_size" => {
                let v = numbers(3)?;
                self.shape_size = [v[0].max(0.0), v[1].max(0.0), v[2].max(0.0)];
            }
            "cone_angle" => self.cone_angle = number()?.clamp(0.0, 180.0),
            "speed" => self.speed = pair()?,
            "gravity" => self.gravity = number()?,
            "drag" => self.drag = number()?.max(0.0),
            "size" => {
                let [a, b] = pair()?;
                self.size = [a.max(0.0), b.max(0.0)];
            }
            "size_spread" => self.size_spread = number()?.clamp(0.0, 1.0),
            "color" => self.color = color()?,
            "color_end" => self.color_end = color()?,
            "fade_in" => self.fade_in = number()?.clamp(0.0, 1.0),
            "fade_out" => self.fade_out = number()?.clamp(0.0, 1.0),
            "spin" => self.spin = number()?,
            "stretch" => self.stretch = number()?.max(0.0),
            "blend" => {
                self.blend = named(
                    &text()?,
                    &[ParticleBlend::Alpha, ParticleBlend::Additive],
                    blend_label,
                )?;
            }
            "lit" => self.lit = flag()?,
            "soft" => self.soft = number()?.max(0.0),
            "sprite" => {
                self.sprite = named(&text()?, &ParticleSprite::ALL, ParticleSprite::label)?;
            }
            "texture" => self.texture = text()?,
            "sheet" => {
                let v = numbers(2)?;
                self.sheet = [v[0].max(1.0).round() as u32, v[1].max(1.0).round() as u32];
            }
            "world_space" => self.world_space = flag()?,
            "follow_camera" => self.follow_camera = flag()?,
            "size_curve" => self.size_curve = curve_keys(value).ok_or_else(wrong)?,
            "opacity_curve" => self.opacity_curve = curve_keys(value).ok_or_else(wrong)?,
            "speed_curve" => self.speed_curve = curve_keys(value).ok_or_else(wrong)?,
            "gradient" => self.gradient = gradient_keys(value).ok_or_else(wrong)?,
            "sheet_fps" => self.sheet_fps = number()?.clamp(0.0, 240.0),
            "sheet_random" => self.sheet_random = flag()?,
            "wind" => self.wind = number()?.clamp(-10.0, 10.0),
            "turbulence" => self.turbulence = number()?.clamp(0.0, 1_000.0),
            "turbulence_scale" => self.turbulence_scale = number()?.clamp(0.01, 1_000.0),
            "vortex" => self.vortex = number()?.clamp(-1_000.0, 1_000.0),
            "attract" => self.attract = number()?.clamp(-1_000.0, 1_000.0),
            "collision" => {
                self.collision =
                    named(&text()?, &ParticleCollision::ALL, ParticleCollision::label)?;
            }
            "bounce" => self.bounce = number()?.clamp(0.0, 1.0),
            "friction" => self.friction = number()?.clamp(0.0, 1.0),
            "floor" => {
                self.floor = match value {
                    FieldValue::Number(v) if v.is_finite() => Some(*v),
                    FieldValue::Text(t) if t.is_empty() => None,
                    FieldValue::Bool(false) => None,
                    _ => return Err(wrong()),
                };
            }
            "sub_emitters" => {
                let items: &[FieldValue] = match value {
                    FieldValue::List(items) => items,
                    FieldValue::Numbers(v) if v.is_empty() => &[],
                    FieldValue::Map(_) => std::slice::from_ref(value),
                    _ => return Err(wrong()),
                };
                if items.len() > MAX_SUB_EMITTERS {
                    return Err(format!("at most {MAX_SUB_EMITTERS} sub_emitters"));
                }
                self.sub_emitters = items
                    .iter()
                    .map(|item| SubEmitter::from_field(item, named))
                    .collect::<Result<_, _>>()?;
            }
            "trail" => self.trail = number()?.clamp(0.0, 10.0),
            "trail_width" => self.trail_width = number()?.clamp(0.0, 100.0),
            "ribbon" => self.ribbon = flag()?,
            "mesh" => self.mesh = text()?.trim().to_string(),
            "lights" => self.lights = count()?.min(MAX_EMITTER_LIGHTS),
            "light_intensity" => self.light_intensity = number()?.clamp(0.0, 1_000.0),
            "light_range" => self.light_range = number()?.clamp(0.0, 1_000.0),
            "simulation" => {
                self.simulation = named(
                    &text()?,
                    &ParticleSimulation::ALL,
                    ParticleSimulation::label,
                )?;
            }
            "lod_distance" => self.lod_distance = number()?.clamp(0.0, 100_000.0),
            "cull_distance" => self.cull_distance = number()?.clamp(0.0, 100_000.0),
            _ => return Err(format!("ParticleEmitter has no field {name:?}")),
        }
        Ok(())
    }
}

impl ParticleEmitter {
    /// Field `name`'s value (see [`Self::FIELDS`]) as scripts and the
    /// editor read it — what [`Self::set_field`] takes back unchanged.
    /// Names (`shape`, `blend`, `sprite`, `collision`) are lowercase; curves
    /// are lists of `(time, value)` pairs, gradients of `(time, (r, g, b,
    /// a))`, sub-emitters of maps; no `floor` is an empty text.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<FieldValue> {
        use FieldValue::{Bool, List, Map, Number, Numbers, Text};
        #[allow(clippy::cast_precision_loss)] // counts far below 2^24
        let count = |n: u32| Number(n as f32);
        let name_of = |label: &str| Text(label.to_lowercase());
        let curve = |keys: &[[f32; 2]]| List(keys.iter().map(|k| Numbers(k.to_vec())).collect());
        Some(match name {
            "emitting" => Bool(self.emitting),
            "rate" => Number(self.rate),
            "burst" => count(self.burst),
            "duration" => Number(self.duration),
            "one_shot" => Bool(self.one_shot),
            "max_particles" => count(self.max_particles),
            "lifetime" => Numbers(self.lifetime.to_vec()),
            "shape" => name_of(self.shape.label()),
            "shape_size" => Numbers(self.shape_size.to_vec()),
            "cone_angle" => Number(self.cone_angle),
            "speed" => Numbers(self.speed.to_vec()),
            "gravity" => Number(self.gravity),
            "drag" => Number(self.drag),
            "size" => Numbers(self.size.to_vec()),
            "size_spread" => Number(self.size_spread),
            "color" => Numbers(self.color.to_vec()),
            "color_end" => Numbers(self.color_end.to_vec()),
            "fade_in" => Number(self.fade_in),
            "fade_out" => Number(self.fade_out),
            "spin" => Number(self.spin),
            "stretch" => Number(self.stretch),
            "blend" => name_of(blend_label(self.blend)),
            "lit" => Bool(self.lit),
            "soft" => Number(self.soft),
            "sprite" => name_of(self.sprite.label()),
            "texture" => Text(self.texture.clone()),
            "sheet" => Numbers(vec![self.sheet[0] as f32, self.sheet[1] as f32]),
            "world_space" => Bool(self.world_space),
            "follow_camera" => Bool(self.follow_camera),
            "size_curve" => curve(&self.size_curve),
            "gradient" => List(
                self.gradient
                    .iter()
                    .map(|(t, c)| List(vec![Number(*t), Numbers(c.to_vec())]))
                    .collect(),
            ),
            "opacity_curve" => curve(&self.opacity_curve),
            "speed_curve" => curve(&self.speed_curve),
            "sheet_fps" => Number(self.sheet_fps),
            "sheet_random" => Bool(self.sheet_random),
            "wind" => Number(self.wind),
            "turbulence" => Number(self.turbulence),
            "turbulence_scale" => Number(self.turbulence_scale),
            "vortex" => Number(self.vortex),
            "attract" => Number(self.attract),
            "collision" => name_of(self.collision.label()),
            "bounce" => Number(self.bounce),
            "friction" => Number(self.friction),
            "floor" => self.floor.map_or_else(|| Text(String::new()), Number),
            "sub_emitters" => List(
                self.sub_emitters
                    .iter()
                    .map(|sub| {
                        Map(vec![
                            ("on".into(), name_of(sub.on.label())),
                            ("effect".into(), Text(sub.effect.clone())),
                            ("count".into(), count(sub.count)),
                            ("chance".into(), Number(sub.chance)),
                            ("align".into(), Bool(sub.align)),
                        ])
                    })
                    .collect(),
            ),
            "trail" => Number(self.trail),
            "trail_width" => Number(self.trail_width),
            "ribbon" => Bool(self.ribbon),
            "mesh" => Text(self.mesh.clone()),
            "lights" => count(self.lights),
            "light_intensity" => Number(self.light_intensity),
            "light_range" => Number(self.light_range),
            "simulation" => name_of(self.simulation.label()),
            "lod_distance" => Number(self.lod_distance),
            "cull_distance" => Number(self.cull_distance),
            _ => return None,
        })
    }
}

impl FieldValue {
    /// The value as an error message shows it.
    fn describe(&self) -> String {
        match self {
            Self::Bool(b) => b.to_string(),
            Self::Number(n) => n.to_string(),
            Self::Numbers(v) => format!("{v:?}"),
            Self::Text(t) => format!("{t:?}"),
            Self::List(items) => {
                let items: Vec<String> = items.iter().map(Self::describe).collect();
                format!("[{}]", items.join(", "))
            }
            Self::Map(pairs) => {
                let pairs: Vec<String> = pairs
                    .iter()
                    .map(|(k, v)| format!("{k:?}: {}", v.describe()))
                    .collect();
                format!("{{{}}}", pairs.join(", "))
            }
        }
    }

    /// The numbers in it, if it's only numbers (a `Numbers`, or a list of
    /// numbers).
    fn numbers(&self) -> Option<Vec<f32>> {
        let v = match self {
            Self::Numbers(v) => v.clone(),
            Self::List(items) => items
                .iter()
                .map(|x| match x {
                    Self::Number(n) => Some(*n),
                    _ => None,
                })
                .collect::<Option<_>>()?,
            _ => return None,
        };
        v.iter().all(|x| x.is_finite()).then_some(v)
    }

    /// Its items, when it's a list (an empty `Numbers` is an empty list).
    fn items(&self) -> Option<Vec<Self>> {
        match self {
            Self::List(items) => Some(items.clone()),
            Self::Numbers(v) if v.is_empty() => Some(Vec::new()),
            // A flat list of pairs reads as `[t0, v0, t1, v1, ...]`.
            Self::Numbers(v) => Some(v.chunks(2).map(|c| Self::Numbers(c.to_vec())).collect()),
            _ => None,
        }
    }
}

/// Curve keys from a script's `[(t, v), ...]`: times clamped to 0..1 and
/// sorted, at most [`MAX_CURVE_KEYS`].
fn curve_keys(value: &FieldValue) -> Option<Vec<[f32; 2]>> {
    let mut keys = value
        .items()?
        .iter()
        .map(|item| match item.numbers()?.as_slice() {
            [t, v] => Some([t.clamp(0.0, 1.0), *v]),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    if keys.len() > MAX_CURVE_KEYS {
        return None;
    }
    keys.sort_by(|a, b| a[0].total_cmp(&b[0]));
    Some(keys)
}

/// Gradient keys from `[(t, (r, g, b, a)), ...]` or `[(t, r, g, b, a), ...]`
/// (RGB keys are opaque).
#[allow(clippy::many_single_char_names)] // time and rgba
fn gradient_keys(value: &FieldValue) -> Option<Vec<(f32, [f32; 4])>> {
    let key = |item: &FieldValue| -> Option<(f32, [f32; 4])> {
        let flat = match (item.numbers(), item) {
            (Some(v), _) => v,
            (None, FieldValue::List(pair)) => match pair.as_slice() {
                [FieldValue::Number(t), color] => {
                    let mut v = vec![*t];
                    v.extend(color.numbers()?);
                    v
                }
                _ => return None,
            },
            _ => return None,
        };
        if !flat.iter().all(|x| x.is_finite()) {
            return None;
        }
        match flat.as_slice() {
            [t, r, g, b] => Some((t.clamp(0.0, 1.0), [*r, *g, *b, 1.0])),
            [t, r, g, b, a] => Some((t.clamp(0.0, 1.0), [*r, *g, *b, *a])),
            _ => None,
        }
    };
    let items = match value {
        FieldValue::List(items) => items.clone(),
        FieldValue::Numbers(v) if v.is_empty() => Vec::new(),
        _ => return None,
    };
    let mut keys = items.iter().map(key).collect::<Option<Vec<_>>>()?;
    if keys.len() > MAX_CURVE_KEYS {
        return None;
    }
    keys.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(keys)
}

impl SubEmitter {
    /// One sub-emitter from a script's map (`{"on": "collision", "effect":
    /// "splash", "count": 6}`); `named` reads the event's name.
    fn from_field(
        value: &FieldValue,
        named: impl Fn(
            &str,
            &[SubEmitterEvent],
            fn(SubEmitterEvent) -> &'static str,
        ) -> Result<SubEmitterEvent, String>,
    ) -> Result<Self, String> {
        let FieldValue::Map(pairs) = value else {
            return Err(format!(
                "a sub-emitter is a map like {{\"on\": \"death\", \"effect\": \"smoke\"}}, not {}",
                value.describe()
            ));
        };
        let mut sub = Self::default();
        for (key, v) in pairs {
            let bad = || {
                format!(
                    "wrong kind of value for sub-emitter {key}: {}",
                    v.describe()
                )
            };
            match (key.as_str(), v) {
                ("on", FieldValue::Text(t)) => {
                    sub.on = named(t, &SubEmitterEvent::ALL, SubEmitterEvent::label)?;
                }
                ("effect", FieldValue::Text(t)) => sub.effect = t.trim().to_string(),
                ("count", FieldValue::Number(n)) if n.is_finite() => {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let n = n.clamp(0.0, 10_000.0).round() as u32;
                    sub.count = n;
                }
                ("chance", FieldValue::Number(n)) if n.is_finite() => {
                    sub.chance = n.clamp(0.0, 1.0);
                }
                ("align", FieldValue::Bool(b)) => sub.align = *b,
                ("on" | "effect" | "count" | "chance" | "align", _) => return Err(bad()),
                _ => {
                    return Err(format!(
                        "a sub-emitter has no {key:?}; it has on, effect, count, chance and align"
                    ))
                }
            }
        }
        if sub.effect.is_empty() {
            return Err(
                "a sub-emitter needs an effect (a preset name or a .particles file)".into(),
            );
        }
        Ok(sub)
    }
}

/// A blend mode's name in the editor and scripts.
#[must_use]
pub fn blend_label(blend: ParticleBlend) -> &'static str {
    match blend {
        ParticleBlend::Alpha => "Alpha",
        ParticleBlend::Additive => "Additive",
    }
}

/// A particle image loaded from [`ParticleEmitter::texture`] (runtime only).
#[derive(Debug, Clone)]
pub struct ParticleTexture {
    /// The file it came from.
    pub path: String,
    /// The image on the GPU.
    pub texture: Texture,
}

/// The ray test [`simulate_particles_with`] takes: from one world point to
/// another, the first collider in the way as where it was hit and the
/// surface's normal there.
pub type ParticleRays<'a> = &'a dyn Fn(Vec3, Vec3) -> Option<(Vec3, Vec3)>;

/// Runs every emitter for `dt` seconds: adds a [`ParticleState`] to new
/// ones, moves and ages their particles, makes new ones, plays their
/// sub-emitters, and despawns finished one-shot emitters. Particles that
/// collide hit only their `floor` here; [`simulate_particles_with`] gives
/// them the scene's colliders too.
pub fn simulate_particles(world: &mut SceneWorld, dt: f32) {
    step_emitters(world, dt, false, None);
}

/// [`simulate_particles`] with the scene's colliders: particles whose
/// emitters collide hit what `rays` finds (a physics world's ray cast).
pub fn simulate_particles_with(world: &mut SceneWorld, dt: f32, rays: ParticleRays<'_>) {
    step_emitters(world, dt, false, Some(rays));
}

/// [`simulate_particles`] for an editor's preview: emitters that finish
/// (one-shot bursts, say) play again after a short pause instead of
/// despawning, so the world keeps matching the document being edited.
pub fn preview_particles(world: &mut SceneWorld, dt: f32) {
    step_emitters(world, dt, true, None);
}

/// Marks an emitter whose particles the renderer simulates on the GPU
/// (runtime only). [`load_particle_textures`] adds it where the device
/// can ([`automata_renderer::Renderer::supports_gpu_particles`]) and the
/// emitter [`ParticleEmitter::wants_gpu`]; without a renderer (tests,
/// servers) every emitter runs on the CPU.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GpuParticles;

/// Where the camera is, for distance LOD: a playing cutscene's shot, else
/// the first camera.
pub(crate) fn camera_position(world: &SceneWorld) -> Option<Vec3> {
    crate::cutscene::cutscene_camera(world)
        .or_else(|| {
            (&mut world.query::<&automata_renderer::Camera3D>())
                .into_iter()
                .next()
                .copied()
        })
        .map(|c| c.position)
}

/// Seeds for each entity's particles: distinct and nonzero.
fn seed_for(entity: hecs::Entity) -> u64 {
    entity.to_bits().get().wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

fn step_emitters(world: &mut SceneWorld, dt: f32, replay: bool, rays: Option<ParticleRays<'_>>) {
    if replay {
        let done: Vec<hecs::Entity> = world
            .query::<(hecs::Entity, &ParticleEmitter, &ParticleState)>()
            .iter()
            .filter(|(_, e, s)| s.finished(e) && s.age >= e.lifetime[1] + PREVIEW_PAUSE)
            .map(|(entity, _, _)| entity)
            .collect();
        for entity in done {
            let _ = world.remove_one::<ParticleState>(entity);
        }
    }
    let fresh: Vec<hecs::Entity> = world
        .query::<hecs::Without<hecs::With<hecs::Entity, &ParticleEmitter>, &ParticleState>>()
        .iter()
        .collect();
    for entity in fresh {
        let _ = world.insert_one(entity, ParticleState::seeded(seed_for(entity)));
    }
    // Emitters removed (in the editor, say) drop their particles.
    let orphans: Vec<hecs::Entity> = world
        .query::<hecs::Without<hecs::With<hecs::Entity, &ParticleState>, &ParticleEmitter>>()
        .iter()
        .collect();
    for entity in orphans {
        let _ = world.remove_one::<ParticleState>(entity);
    }
    let around = Surroundings {
        wind: (&mut world.query::<&automata_renderer::Environment>())
            .into_iter()
            .next()
            .map_or(Vec3::ZERO, automata_renderer::Environment::wind_vector),
        rays,
    };
    // Editors' previews always show the whole effect.
    let eye = if replay { None } else { camera_position(world) };
    let mut finished = Vec::new();
    let world_dt = dt;
    for (entity, (emitter, state, global, gpu, own)) in &mut world.query::<(
        hecs::Entity,
        (
            &ParticleEmitter,
            &mut ParticleState,
            Option<&GlobalTransform>,
            Option<&GpuParticles>,
            Option<&crate::TimeScale>,
        ),
    )>() {
        let dt = crate::local_dt(own, world_dt);
        let place = global.map_or(Mat4::IDENTITY, GlobalTransform::matrix);
        let lod = eye.map_or(1.0, |eye| {
            emitter.lod_at(eye.distance(place.transform_point3(Vec3::ZERO)))
        });
        state.lod_skip = 1.0 - lod;
        state.culled = lod <= 0.0;
        if gpu.is_some() && emitter.wants_gpu() {
            state.step_gpu(emitter, dt);
        } else {
            if state.gpu.is_some() {
                state.leave_gpu();
            }
            state.resolved.refresh(&emitter.sub_emitters);
            state.step(emitter, place, dt, &around, true);
        }
        if emitter.one_shot && !replay && state.finished(emitter) {
            finished.push(entity);
        }
    }
    for entity in finished {
        let _ = world.despawn(entity);
    }
}

/// Seconds a finished effect rests before an editor preview replays it.
const PREVIEW_PAUSE: f32 = 0.8;

pub use draw::load_particle_textures;
pub(crate) use draw::record_particles;

/// Spawns a one-off effect at `position`: `emitter` (a preset, say) set to
/// burst `count` particles (or its own `burst`; a second's worth for
/// continuous effects like fire) and despawn when they're gone. Its up
/// axis turns to `direction` (sparks fly off a wall along its normal).
pub fn spawn_burst(
    world: &mut SceneWorld,
    emitter: ParticleEmitter,
    position: Vec3,
    direction: Option<Vec3>,
    count: Option<u32>,
) -> hecs::Entity {
    let emitter = emitter.as_burst(count);
    let rotation = direction
        .and_then(Vec3::try_normalize)
        .map_or(Quat::IDENTITY, |d| Quat::from_rotation_arc(Vec3::Y, d));
    let transform = Transform {
        position,
        rotation,
        ..Transform::IDENTITY
    };
    let global = GlobalTransform(transform.to_matrix());
    world.spawn((transform, global, emitter))
}

/// The splash of something hitting water at `speed` m/s (downward) with a
/// footprint `radius` metres across: the `"splash"` preset, scaled. Just
/// past `min_speed` it's a few droplets; a body slamming in at 8 m/s
/// throws a tall crown of them.
#[must_use]
pub fn splash_emitter(speed: f32, radius: f32, min_speed: f32) -> ParticleEmitter {
    let base = ParticleEmitter::preset("splash").unwrap_or_default();
    // 0 at the threshold, 1 at ~6.5 m/s over it (a dive from a pier).
    let power = ((speed - min_speed) / 6.5).clamp(0.0, 1.6);
    let radius = radius.clamp(0.05, 3.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a small count
    let burst = (12.0 + 90.0 * power * radius.sqrt()).clamp(8.0, 260.0) as u32;
    ParticleEmitter {
        burst,
        max_particles: burst,
        shape_size: [radius * 0.8, 0.05, radius * 0.8],
        cone_angle: 22.0 + 10.0 * power,
        speed: [1.2 + 2.6 * power, 2.4 + 5.0 * power],
        lifetime: [0.5 + 0.3 * power, 0.9 + 0.6 * power],
        size: [0.08 + 0.08 * power, 0.2 + 0.18 * power],
        ..base
    }
}

/// Spray blown off a wave crest by `wind` (0..1): fine white mist that
/// drifts downwind (point the burst's up axis downwind and a little up).
#[must_use]
pub fn spray_emitter(wind: f32) -> ParticleEmitter {
    let wind = wind.clamp(0.0, 1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a small count
    let burst = (10.0 + 22.0 * wind) as u32;
    ParticleEmitter {
        emitting: true,
        rate: 0.0,
        burst,
        one_shot: true,
        max_particles: burst,
        lifetime: [0.6, 1.3],
        shape: EmitterShape::Box,
        shape_size: [1.2, 0.1, 0.5],
        cone_angle: 20.0,
        speed: [2.0 + 3.0 * wind, 3.5 + 5.0 * wind],
        gravity: 2.5,
        drag: 1.2,
        size: [0.18, 0.7],
        size_spread: 0.5,
        color: [0.94, 0.97, 1.0, 0.7],
        color_end: [0.92, 0.96, 1.0, 0.0],
        fade_in: 0.05,
        fade_out: 0.6,
        lit: true,
        soft: 0.3,
        ..ParticleEmitter::default()
    }
}

/// Makes `count` extra particles from `entity`'s emitter next frame.
/// Returns false when it has no emitter.
pub fn burst(world: &mut SceneWorld, entity: hecs::Entity, count: u32) -> bool {
    if world.get::<&ParticleEmitter>(entity).is_err() {
        return false;
    }
    if let Ok(mut state) = world.get::<&mut ParticleState>(entity) {
        state.burst(count);
        return true;
    }
    let mut state = ParticleState::seeded(seed_for(entity));
    state.burst(count);
    world.insert_one(entity, state).is_ok()
}

#[cfg(test)]
mod tests;
