//! The Particle editor's preview: one emitter in a little world of its own
//! (a dark floor, a key light, a camera that follows how far its particles
//! get), stepped by [`automata_scene::preview_particles`] so one-shot
//! bursts play again after a pause. The simulation is the engine's own, so
//! the preview shows what the game does: on the CPU here, and on the GPU
//! when the editor's renderer draws it on a device that can.
//!
//! Without a GPU the editor draws [`ParticlePreview::dots`], the live
//! particles projected through the same camera. The debug overlay's lines
//! ([`overlay_lines`]) draw over either.

#![forbid(unsafe_code)]

use automata_core::scene_file::{EntityData, SceneFile, TransformData};
use automata_renderer::Camera3D;
use automata_scene::{EmitterShape, Entity, ParticleEmitter, ParticleState, Scene, SceneWorld};
use glam::{Mat4, Vec3, Vec4};

/// The preview camera's vertical field of view, degrees.
const FOV: f32 = 40.0;
/// Segments in an overlay ring.
const RING: usize = 32;
/// The direction the camera looks from (towards the emitter), unnormalized.
const VIEW_FROM: Vec3 = Vec3::new(0.0, 0.35, 1.0);

/// What the preview's emitter is doing, for the debug overlay.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PreviewStats {
    /// Particles alive (about how many on the GPU).
    pub alive: usize,
    /// Alive with the sub-emitters' bursts.
    pub total: usize,
    /// The emitter's `max_particles`.
    pub max: u32,
    /// Sub-emitter bursts playing.
    pub bursts: usize,
    /// Whether the GPU simulates it.
    pub on_gpu: bool,
    /// Seconds since it (last) started.
    pub age: f32,
    /// The box around its particles (none on the GPU).
    pub bounds: Option<(Vec3, Vec3)>,
    /// How many times it has played from the start again.
    pub loops: u32,
}

/// A particle as the software preview draws it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviewDot {
    /// Where on the preview, pixels from its top left.
    pub x: f32,
    /// Where on the preview, pixels from its top left.
    pub y: f32,
    /// Its radius, pixels.
    pub radius: f32,
    /// Its colour now (alpha faded).
    pub color: [f32; 4],
}

/// What a debug-overlay line shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayKind {
    /// The emitter's shape: where particles start.
    Shape,
    /// The box its particles fill now.
    Bounds,
    /// The floor particles collide with.
    Floor,
}

/// A debug-overlay line on the preview, pixels from its top left.
pub type OverlayLine = ((f32, f32), (f32, f32), OverlayKind);

/// The Particle editor's preview world.
pub struct ParticlePreview {
    scene: Scene,
    /// The emitter's entity (`None` until the first step, and after
    /// [`Self::restart`]).
    entity: Option<Entity>,
    /// The emitter the world holds.
    shown: Option<ParticleEmitter>,
    /// Where the camera looks and how much it fits (smoothed).
    frame: Option<(Vec3, f32)>,
    last_age: f32,
    stats: PreviewStats,
}

impl Default for ParticlePreview {
    fn default() -> Self {
        Self::new()
    }
}

impl ParticlePreview {
    /// An empty preview world: a floor and a light, no emitter yet.
    #[must_use]
    pub fn new() -> Self {
        let environment = automata_renderer::Environment {
            fog: false,
            god_rays: 0.0,
            sky: false,
            clouds: 0.0,
            background: [0.03, 0.032, 0.038],
            sky_color: [0.55, 0.6, 0.7],
            ground_color: [0.2, 0.19, 0.18],
            ..automata_renderer::Environment::daylight()
        };
        let file = SceneFile {
            version: automata_core::scene_file::SCENE_FILE_VERSION,
            entities: vec![
                EntityData {
                    environment: Some(environment),
                    ..Default::default()
                },
                EntityData {
                    directional_light: Some(automata_scene::DirectionalLight {
                        direction: Vec3::new(0.5, -0.8, -0.4).normalize(),
                        color: [1.0, 0.96, 0.9],
                        ambient: 0.3,
                        shadows: false,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                EntityData {
                    transform: Some(TransformData {
                        rotation_euler: [-std::f32::consts::FRAC_PI_2, 0.0, 0.0],
                        scale: [40.0, 40.0, 40.0],
                        ..TransformData::default()
                    }),
                    mesh_visual: Some(automata_core::MeshVisualData {
                        primitive: automata_core::PrimitiveData::Quad { size: 1.0 },
                        color: [0.09, 0.09, 0.1, 1.0],
                        surface: automata_scene::Surface {
                            roughness: Some(0.95),
                            metallic: Some(0.0),
                            ..automata_scene::Surface::default()
                        },
                        draw_distance: 0.0,
                        material: String::new(),
                        parts: Vec::new(),
                    }),
                    ..Default::default()
                },
            ],
        };
        let mut scene = Scene::new();
        file.apply_to_world(scene.world_mut());
        Self {
            scene,
            entity: None,
            shown: None,
            frame: None,
            last_age: 0.0,
            stats: PreviewStats::default(),
        }
    }

    /// The preview world (to draw).
    #[must_use]
    pub fn world(&self) -> &SceneWorld {
        self.scene.world()
    }

    /// The preview world (to load textures into).
    pub fn world_mut(&mut self) -> &mut SceneWorld {
        self.scene.world_mut()
    }

    /// What the emitter is doing after the last step.
    #[must_use]
    pub fn stats(&self) -> PreviewStats {
        self.stats
    }

    /// Plays the effect from the start on the next step.
    pub fn restart(&mut self) {
        if let Some(entity) = self.entity.take() {
            let _ = self.scene.despawn(entity);
        }
        self.frame = None;
        self.last_age = 0.0;
        self.stats.loops = 0;
    }

    /// Shows `emitter` (live particles carry over an edit) and, while
    /// `playing`, moves it `dt` seconds (at most 0.1). Returns what it's
    /// doing.
    pub fn step(&mut self, emitter: &ParticleEmitter, dt: f32, playing: bool) -> PreviewStats {
        if self.shown.as_ref() != Some(emitter) {
            self.show(emitter);
        }
        let dt = dt.clamp(0.0, 0.1);
        if playing && dt > 0.0 {
            automata_scene::preview_particles(self.scene.world_mut(), dt);
        }
        let state = self.state();
        let age = state.as_ref().map_or(0.0, ParticleState::age);
        if age + 1e-4 < self.last_age {
            self.stats.loops += 1;
        }
        self.last_age = age;
        self.stats = PreviewStats {
            alive: state.as_ref().map_or(0, ParticleState::len),
            total: state.as_ref().map_or(0, ParticleState::total),
            max: emitter.max_particles,
            bursts: state.as_ref().map_or(0, ParticleState::bursts),
            on_gpu: state.as_ref().is_some_and(ParticleState::on_gpu),
            age,
            bounds: state.as_ref().and_then(ParticleState::bounds),
            loops: self.stats.loops,
        };
        self.follow(emitter, if playing { dt } else { 0.0 });
        self.stats
    }

    /// Puts `emitter` in the world: the one there is changed in place, or
    /// a new entity made.
    fn show(&mut self, emitter: &ParticleEmitter) {
        self.shown = Some(emitter.clone());
        if let Some(entity) = self.entity {
            if let Ok(mut e) = self.scene.world_mut().get::<&mut ParticleEmitter>(entity) {
                *e = emitter.clone();
                return;
            }
        }
        let file = SceneFile {
            version: automata_core::scene_file::SCENE_FILE_VERSION,
            entities: vec![EntityData {
                transform: Some(TransformData::default()),
                particle_emitter: Some(emitter.clone()),
                ..Default::default()
            }],
        };
        let before: Vec<Entity> = self.emitter_entities();
        file.apply_to_world(self.scene.world_mut());
        self.entity = self
            .emitter_entities()
            .into_iter()
            .find(|e| !before.contains(e));
    }

    fn emitter_entities(&self) -> Vec<Entity> {
        self.scene
            .world()
            .query::<(Entity, &ParticleEmitter)>()
            .iter()
            .map(|(e, _)| e)
            .collect()
    }

    /// A copy of the emitter's live state.
    fn state(&self) -> Option<ParticleState> {
        let entity = self.entity?;
        self.scene
            .world()
            .get::<&ParticleState>(entity)
            .ok()
            .map(|s| ParticleState::clone(&s))
    }

    /// Eases the camera towards the particles' box (or, on the GPU, how
    /// far they could get).
    fn follow(&mut self, emitter: &ParticleEmitter, dt: f32) {
        let reach = emitter.reach().clamp(0.3, 400.0);
        let goal = match self.stats.bounds {
            Some((lo, hi)) => {
                // Hold the emitter itself in view as well.
                let (lo, hi) = (lo.min(Vec3::ZERO), hi.max(Vec3::ZERO));
                ((lo + hi) * 0.5, ((hi - lo).length() * 0.5).max(0.4))
            }
            None => (Vec3::new(0.0, reach * 0.3, 0.0), reach * 0.7),
        };
        let goal = (goal.0, goal.1.clamp(0.4, 400.0));
        self.frame = Some(match self.frame {
            None => goal,
            Some((center, radius)) => {
                let k = 1.0 - (-1.5 * dt).exp();
                // It grows fast (nothing leaves the picture) and shrinks slowly.
                let kr = if goal.1 > radius {
                    (k * 4.0).min(1.0)
                } else {
                    k
                };
                (center.lerp(goal.0, k), radius + (goal.1 - radius) * kr)
            }
        });
    }

    /// The camera the preview is drawn through.
    #[must_use]
    pub fn camera(&self) -> Camera3D {
        let (center, radius) = self.frame.unwrap_or((Vec3::new(0.0, 0.5, 0.0), 1.5));
        let distance = radius / (FOV.to_radians() * 0.5).tan() * 1.2;
        Camera3D {
            fov_y_degrees: FOV,
            near: (distance * 0.01).max(0.01),
            far: (distance * 10.0).max(100.0),
            ..Camera3D::new(center + VIEW_FROM.normalize() * distance, center)
        }
    }

    /// The live particles (and the sub-emitters' bursts), projected onto a
    /// preview `size` pixels big, farthest first.
    #[must_use]
    pub fn dots(&self, size: (u32, u32)) -> Vec<PreviewDot> {
        let (Some(emitter), Some(state)) = (self.shown.as_ref(), self.state()) else {
            return Vec::new();
        };
        let camera = self.camera();
        let view_proj = camera.view_proj(size);
        let focal = 1.0 / (camera.fov_y_degrees.to_radians() * 0.5).tan();
        #[allow(clippy::cast_precision_loss)]
        let (w, h) = (size.0 as f32, size.1 as f32);
        let mut dots: Vec<(f32, PreviewDot)> = Vec::new();
        let mut push = |p: Vec3, radius_m: f32, color: [f32; 4]| {
            let clip = view_proj * p.extend(1.0);
            if clip.w <= 1e-4 {
                return;
            }
            let ndc = clip.truncate() / clip.w;
            let radius = (radius_m * focal / clip.w * h * 0.5).clamp(0.6, h * 0.25);
            dots.push((
                clip.w,
                PreviewDot {
                    x: (ndc.x * 0.5 + 0.5) * w,
                    y: (0.5 - ndc.y * 0.5) * h,
                    radius,
                    color,
                },
            ));
        };
        for (p, t) in state.points() {
            let c = emitter.color_over_life(t);
            if c[3] > 0.01 {
                push(p, emitter.size_over_life(t) * 0.5, c);
            }
        }
        for p in state.burst_positions() {
            push(p, emitter.size[0].max(0.02) * 0.4, [0.85, 0.85, 0.9, 0.7]);
        }
        dots.sort_by(|a, b| b.0.total_cmp(&a.0));
        dots.into_iter().map(|(_, d)| d).collect()
    }
}

/// The debug overlay's lines for `emitter` on a preview `size` pixels big
/// seen through `view_proj`: its shape (where particles start), the box
/// its particles fill now (`bounds`) and its collision floor.
#[must_use]
pub fn overlay_lines(
    emitter: &ParticleEmitter,
    bounds: Option<(Vec3, Vec3)>,
    view_proj: Mat4,
    size: (u32, u32),
) -> Vec<OverlayLine> {
    #[allow(clippy::cast_precision_loss)]
    let (w, h) = (size.0 as f32, size.1 as f32);
    let project = |p: Vec3| -> Option<(f32, f32)> {
        let clip: Vec4 = view_proj * p.extend(1.0);
        (clip.w > 1e-4).then(|| {
            let ndc = clip.truncate() / clip.w;
            ((ndc.x * 0.5 + 0.5) * w, (0.5 - ndc.y * 0.5) * h)
        })
    };
    let mut out = Vec::new();
    let mut line = |a: Vec3, b: Vec3, kind: OverlayKind| {
        if let (Some(pa), Some(pb)) = (project(a), project(b)) {
            out.push((pa, pb, kind));
        }
    };
    let s = Vec3::from(emitter.shape_size).abs();
    let ring = |line: &mut dyn FnMut(Vec3, Vec3, OverlayKind), y: f32, rx: f32, rz: f32| {
        for i in 0..RING {
            #[allow(clippy::cast_precision_loss)]
            let a = |i: usize| i as f32 / RING as f32 * std::f32::consts::TAU;
            let p = |a: f32| Vec3::new(a.cos() * rx, y, a.sin() * rz);
            line(p(a(i)), p(a(i + 1)), OverlayKind::Shape);
        }
    };
    match emitter.shape {
        EmitterShape::Point => {
            let k = 0.08;
            line(Vec3::X * -k, Vec3::X * k, OverlayKind::Shape);
            line(Vec3::Y * -k, Vec3::Y * k, OverlayKind::Shape);
            line(Vec3::Z * -k, Vec3::Z * k, OverlayKind::Shape);
        }
        EmitterShape::Sphere => {
            ring(&mut line, 0.0, s.x, s.z);
            // Two upright rings.
            for i in 0..RING {
                #[allow(clippy::cast_precision_loss)]
                let a = |i: usize| i as f32 / RING as f32 * std::f32::consts::TAU;
                let xy = |a: f32| Vec3::new(a.cos() * s.x, a.sin() * s.y, 0.0);
                let zy = |a: f32| Vec3::new(0.0, a.sin() * s.y, a.cos() * s.z);
                line(xy(a(i)), xy(a(i + 1)), OverlayKind::Shape);
                line(zy(a(i)), zy(a(i + 1)), OverlayKind::Shape);
            }
        }
        EmitterShape::Box => box_lines(&mut line, -s, s, OverlayKind::Shape),
        EmitterShape::Cone => {
            // The base, and the cone of directions a metre out.
            ring(&mut line, 0.0, s.x, s.z);
            let spread = emitter.cone_angle.to_radians().clamp(0.0, 1.5).tan();
            let top = (s.x.max(s.z) + spread).max(0.05);
            ring(&mut line, 1.0, top, top);
            for (x, z) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                line(
                    Vec3::new(x * s.x, 0.0, z * s.z),
                    Vec3::new(x * top, 1.0, z * top),
                    OverlayKind::Shape,
                );
            }
        }
    }
    if let Some((lo, hi)) = bounds {
        box_lines(&mut line, lo, hi, OverlayKind::Bounds);
    }
    if let Some(floor) = emitter.floor {
        let r = bounds.map_or(2.0, |(lo, hi)| (hi - lo).length().max(1.0));
        for k in -2..=2 {
            #[allow(clippy::cast_precision_loss)]
            let o = k as f32 * r * 0.5;
            line(
                Vec3::new(-r, floor, o),
                Vec3::new(r, floor, o),
                OverlayKind::Floor,
            );
            line(
                Vec3::new(o, floor, -r),
                Vec3::new(o, floor, r),
                OverlayKind::Floor,
            );
        }
    }
    out
}

/// The twelve edges of the box from `lo` to `hi`.
fn box_lines(
    line: &mut impl FnMut(Vec3, Vec3, OverlayKind),
    lo: Vec3,
    hi: Vec3,
    kind: OverlayKind,
) {
    let c = |i: u8| {
        Vec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        )
    };
    for (a, b) in [
        (0, 1),
        (2, 3),
        (4, 5),
        (6, 7),
        (0, 2),
        (1, 3),
        (4, 6),
        (5, 7),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ] {
        line(c(a), c(b), kind);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_plays_an_effect_and_replays_a_burst() {
        let mut p = ParticlePreview::new();
        let fire = ParticleEmitter::preset("fire").unwrap();
        for _ in 0..30 {
            p.step(&fire, 1.0 / 30.0, true);
        }
        let s = p.stats();
        assert!(
            s.alive > 0 && s.alive <= fire.max_particles as usize,
            "{s:?}"
        );
        assert!(!s.on_gpu, "no renderer: the CPU");
        assert!(s.bounds.is_some());
        let dots = p.dots((320, 240));
        assert_ne!(dots.len(), 0);
        assert!(dots.iter().all(|d| d.x.is_finite() && d.radius > 0.0));
        // Some of the fire is on screen.
        assert!(dots
            .iter()
            .any(|d| (0.0..320.0).contains(&d.x) && (0.0..240.0).contains(&d.y)));

        // Paused: nothing moves.
        let age = p.stats().age;
        p.step(&fire, 0.1, false);
        assert!((p.stats().age - age).abs() < 1e-6);

        // An edit carries the particles over; a restart starts again.
        let smaller = ParticleEmitter {
            rate: 3.0,
            ..fire.clone()
        };
        p.step(&smaller, 1.0 / 30.0, true);
        assert!(p.stats().age > age, "carried over");
        p.restart();
        p.step(&smaller, 1.0 / 30.0, true);
        assert!(p.stats().age < 0.1, "{}", p.stats().age);

        // A one-shot burst plays again after it ends.
        let burst = ParticleEmitter {
            lifetime: [0.2, 0.2],
            rate: 0.0,
            ..ParticleEmitter::preset("starburst").unwrap()
        };
        p.restart();
        for _ in 0..120 {
            p.step(&burst, 1.0 / 30.0, true);
        }
        assert!(p.stats().loops >= 1, "{:?}", p.stats());
    }

    #[test]
    fn the_camera_frames_the_particles() {
        let mut p = ParticlePreview::new();
        let waterfall = ParticleEmitter::preset("waterfall").unwrap();
        for _ in 0..90 {
            p.step(&waterfall, 1.0 / 30.0, true);
        }
        let (lo, hi) = p.stats().bounds.unwrap();
        let cam = p.camera();
        let mid = (lo + hi) * 0.5;
        assert!(cam.target.distance(mid) < (hi - lo).length(), "{cam:?}");
        assert!(cam.sees_sphere(mid, 0.1, 4.0 / 3.0));
    }

    #[test]
    fn overlay_lines_outline_the_shape_bounds_and_floor() {
        let e = ParticleEmitter {
            shape: EmitterShape::Box,
            shape_size: [1.0, 0.5, 1.0],
            floor: Some(0.0),
            ..ParticleEmitter::default()
        };
        let cam = Camera3D::new(Vec3::new(0.0, 2.0, 6.0), Vec3::ZERO);
        let vp = cam.view_proj((400, 300));
        let lines = overlay_lines(
            &e,
            Some((Vec3::splat(-1.0), Vec3::splat(1.0))),
            vp,
            (400, 300),
        );
        let count = |k| lines.iter().filter(|l| l.2 == k).count();
        assert_eq!(count(OverlayKind::Shape), 12);
        assert_eq!(count(OverlayKind::Bounds), 12);
        assert_eq!(count(OverlayKind::Floor), 10);
        // The emitter at the middle of the view.
        let cone = ParticleEmitter {
            shape: EmitterShape::Cone,
            ..ParticleEmitter::default()
        };
        let lines = overlay_lines(&cone, None, vp, (400, 300));
        assert_eq!(lines.len(), 32 * 2 + 4);
        assert!(lines.iter().all(|((x, _), _, _)| (0.0..400.0).contains(x)));
    }
}
