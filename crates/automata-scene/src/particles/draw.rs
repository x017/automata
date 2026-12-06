//! Particles to the renderer: camera-facing sprites (with trails and
//! ribbons drawn as streaked segments), small meshes, and the lights some
//! particles cast.

use automata_renderer::{
    DrawList, GpuEmitterShape, GpuFrameMode, GpuParticleEmitter, GpuParticleFrames, Material, Mesh,
    ParticleBatch, ParticleInstance, PointLight, Renderer, Texture, GPU_PARTICLE_SAMPLES,
};
use glam::{Mat4, Quat, Vec3};

use super::state::{Particle, ParticleState, Resolved, TRAIL_POINTS, WIND_ACCEL};
use super::{
    curves, EmitterShape, GpuParticles, ParticleEmitter, ParticleTexture, MAX_EMITTER_LIGHTS,
};
use crate::{GlobalTransform, MeshVisual, SceneWorld};

/// Mesh parts: what a mesh particle draws, each with its material.
type Parts = Vec<(Mesh, Material)>;

/// What an emitter's looks were loaded for: an image and a mesh, with the
/// colour the mesh's material takes.
#[derive(Debug, Clone, Default, PartialEq)]
struct LookKey {
    texture: String,
    mesh: String,
    color: [u32; 4],
}

impl LookKey {
    fn of(texture: &str, mesh: &str, color: [f32; 4]) -> Self {
        Self {
            texture: texture.to_string(),
            mesh: mesh.trim().to_string(),
            color: color.map(f32::to_bits),
        }
    }

    fn wants_anything(&self) -> bool {
        !self.texture.is_empty() || !self.mesh.is_empty()
    }
}

/// The meshes an emitter's particles draw as, and the images and meshes
/// of its sub-emitters' effects (runtime only; loaded by
/// [`load_particle_textures`] when there's a renderer).
#[derive(Debug, Clone, Default)]
pub struct ParticleLooks {
    /// What they were loaded for: the emitter's mesh, then each
    /// sub-emitter's effect.
    key: Vec<LookKey>,
    /// The emitter's mesh parts (empty = sprites).
    mesh: Parts,
    /// Each sub-emitter effect's image (`None` = built-in sprites) and
    /// mesh parts.
    subs: Vec<(Option<Texture>, Parts)>,
}

impl ParticleLooks {
    /// Whether the emitter's particles draw as meshes.
    #[must_use]
    pub fn has_mesh(&self) -> bool {
        !self.mesh.is_empty()
    }
}

/// How a particle looks right now.
struct Look {
    position: Vec3,
    velocity: Vec3,
    size: f32,
    color: [f32; 4],
    /// Its opacity from fading in and out and the opacity curve (meshes
    /// shrink by it).
    fade: f32,
}

/// A particle's colour `t` (0..1) into its life, its alpha including
/// the fades, and that fade on its own.
fn color_at(e: &ParticleEmitter, t: f32) -> ([f32; 4], f32) {
    let ramp = |x: f32, width: f32| {
        if width <= 0.0 {
            1.0
        } else {
            (x / width).clamp(0.0, 1.0)
        }
    };
    let mut color = curves::gradient(&e.gradient, t).unwrap_or_else(|| {
        let mut c = [0.0; 4];
        for (i, out) in c.iter_mut().enumerate() {
            *out = e.color[i] + (e.color_end[i] - e.color[i]) * t;
        }
        c
    });
    let fade = ramp(t, e.fade_in)
        * ramp(1.0 - t, e.fade_out)
        * curves::sample(&e.opacity_curve, t, 1.0).max(0.0);
    color[3] *= fade;
    (color, fade)
}

impl ParticleEmitter {
    /// The colour a particle has `t` of the way (0..1) through its life:
    /// the gradient (or `color` → `color_end`), its alpha faded by
    /// `fade_in`, `fade_out` and the opacity curve. For editors' previews.
    #[must_use]
    pub fn color_over_life(&self, t: f32) -> [f32; 4] {
        color_at(self, t.clamp(0.0, 1.0)).0
    }

    /// The size (m) a particle has `t` of the way (0..1) through its life,
    /// before its random spread: `size` shaped by the size curve.
    #[must_use]
    pub fn size_over_life(&self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        let blend = curves::sample(&self.size_curve, t, t);
        (self.size[0] + (self.size[1] - self.size[0]) * blend).max(0.0)
    }
}

fn look(e: &ParticleEmitter, p: &Particle, to_world: Mat4) -> Look {
    let t = (p.age / p.life).clamp(0.0, 1.0);
    let blend = curves::sample(&e.size_curve, t, t);
    let size = (e.size[0] + (e.size[1] - e.size[0]) * blend) * p.scale;
    let (color, fade) = color_at(e, t);
    Look {
        position: to_world.transform_point3(p.position),
        velocity: to_world.transform_vector3(p.velocity),
        size: size.max(0.0),
        color,
        fade,
    }
}

/// The sprite rectangle a particle shows now.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // small counts
pub(super) fn uv(e: &ParticleEmitter, has_texture: bool, p: &Particle) -> [f32; 4] {
    if !has_texture {
        return e.sprite.uv(p.frame);
    }
    let (cols, rows) = (e.sheet[0].max(1), e.sheet[1].max(1));
    let frames = cols * rows;
    let start = if e.sheet_random { p.frame % frames } else { 0 };
    let i = if e.sheet_fps > 0.0 {
        ((p.age.max(0.0) * e.sheet_fps) as u32).wrapping_add(start) % frames
    } else if e.sheet_random {
        start
    } else {
        let t = (p.age / p.life).clamp(0.0, 1.0);
        #[allow(clippy::cast_precision_loss)] // small counts
        let i = (t * frames as f32) as u32;
        i.min(frames - 1)
    };
    automata_renderer::sheet_cell(i % cols, i / cols, cols, rows)
}

/// A stretch of trail or ribbon from `newer` back to `older`: one quad
/// streaked between them.
fn segment(
    newer: Vec3,
    older: Vec3,
    width: f32,
    color: [f32; 4],
    uv: [f32; 4],
) -> ParticleInstance {
    ParticleInstance {
        position: newer.to_array(),
        size: width.max(0.0),
        color,
        uv,
        streak: (newer - older).to_array(),
        rotation: 0.0,
    }
}

/// The particles of one emitter (or one burst) as the renderer draws
/// them: each particle and its trail, or one ribbon through them all.
pub(super) fn batch(
    e: &ParticleEmitter,
    s: &ParticleState,
    place: Mat4,
    texture: Option<&Texture>,
) -> ParticleBatch {
    let to_world = if e.world_space { Mat4::IDENTITY } else { place };
    let has_texture = texture.is_some();
    let mut instances = Vec::with_capacity(s.particles.len());
    if e.ribbon {
        // Oldest to newest, as they were made.
        let mut older: Option<Vec3> = None;
        for p in &s.particles {
            let l = look(e, p, to_world);
            if let Some(older) = older {
                instances.push(segment(
                    l.position,
                    older,
                    l.size * e.trail_width,
                    l.color,
                    uv(e, has_texture, p),
                ));
            }
            older = Some(l.position);
        }
    } else {
        #[allow(clippy::cast_precision_loss)] // a small count
        let points = TRAIL_POINTS as f32;
        for p in &s.particles {
            let l = look(e, p, to_world);
            let uv = uv(e, has_texture, p);
            instances.push(ParticleInstance {
                position: l.position.to_array(),
                size: l.size,
                color: l.color,
                uv,
                streak: (l.velocity * e.stretch).to_array(),
                rotation: p.rotation,
            });
            // The trail narrows and fades to nothing at its end.
            let mut newer = l.position;
            for (k, point) in p.trail.iter().enumerate() {
                let older = to_world.transform_point3(*point);
                #[allow(clippy::cast_precision_loss)] // a small count
                let left = 1.0 - k as f32 / points;
                if newer.distance_squared(older) > 1e-10 {
                    let mut color = l.color;
                    color[3] *= left;
                    instances.push(segment(
                        newer,
                        older,
                        l.size * e.trail_width * left,
                        color,
                        uv,
                    ));
                }
                newer = older;
            }
        }
    }
    ParticleBatch {
        instances,
        blend: e.blend,
        lit: e.lit,
        soft: e.soft,
        texture: texture.cloned(),
        wrap: e.follow_camera.then(|| e.wrap_box()),
        bounds: (!e.follow_camera).then(|| bounds(e, s, to_world)).flatten(),
    }
}

/// A sphere around every particle of a batch, world space: the box they
/// were in after the last step, grown by their size and how far a trail
/// reaches behind.
fn bounds(e: &ParticleEmitter, s: &ParticleState, to_world: Mat4) -> Option<(Vec3, f32)> {
    let (lo, hi) = s.bounds?;
    let center = to_world.transform_point3((lo + hi) * 0.5);
    let scale = to_world
        .x_axis
        .truncate()
        .length()
        .max(to_world.y_axis.truncate().length())
        .max(to_world.z_axis.truncate().length());
    let size = e.size[0].abs().max(e.size[1].abs()) * e.trail_width.max(1.0);
    let streak = e.stretch.abs() * e.speed[0].abs().max(e.speed[1].abs()) * 2.0;
    let trail = e.trail.max(0.0) * e.speed[0].abs().max(e.speed[1].abs()) * 2.0;
    Some((
        center,
        (hi - lo).length() * 0.5 * scale + size + streak + trail,
    ))
}

/// The tables a GPU emitter draws and moves with: how far between its
/// sizes, how fast, and what colour it is over a life.
#[allow(clippy::type_complexity)]
fn gpu_tables(
    e: &ParticleEmitter,
) -> (
    [f32; GPU_PARTICLE_SAMPLES],
    [f32; GPU_PARTICLE_SAMPLES],
    [[f32; 4]; GPU_PARTICLE_SAMPLES],
) {
    let mut size = [0.0; GPU_PARTICLE_SAMPLES];
    let mut speed = [1.0; GPU_PARTICLE_SAMPLES];
    let mut colors = [[0.0; 4]; GPU_PARTICLE_SAMPLES];
    #[allow(clippy::cast_precision_loss)] // 32 samples
    let last = (GPU_PARTICLE_SAMPLES - 1) as f32;
    for i in 0..GPU_PARTICLE_SAMPLES {
        #[allow(clippy::cast_precision_loss)] // 32 samples
        let t = i as f32 / last;
        size[i] = curves::sample(&e.size_curve, t, t);
        speed[i] = curves::sample(&e.speed_curve, t, 1.0);
        colors[i] = color_at(e, t).0;
    }
    (size, speed, colors)
}

/// [`gpu_tables`], for the tests.
#[cfg(test)]
#[allow(clippy::type_complexity)]
pub(super) fn gpu_tables_for_test(
    e: &ParticleEmitter,
) -> (
    [f32; GPU_PARTICLE_SAMPLES],
    [f32; GPU_PARTICLE_SAMPLES],
    [[f32; 4]; GPU_PARTICLE_SAMPLES],
) {
    gpu_tables(e)
}

/// An emitter simulated on the GPU, as the renderer takes it.
pub(super) fn gpu_emitter(
    e: &ParticleEmitter,
    s: &ParticleState,
    place: Mat4,
    texture: Option<&Texture>,
    wind: Vec3,
) -> Option<GpuParticleEmitter> {
    let clock = s.gpu.as_ref()?;
    let (size_curve, speed_curve, colors) = gpu_tables(e);
    let frames = if texture.is_none() {
        e.sprite.frames()
    } else {
        let (cols, rows) = (e.sheet[0].max(1), e.sheet[1].max(1));
        GpuParticleFrames {
            grid: [cols, rows],
            first: 0,
            count: cols * rows,
            fps: e.sheet_fps,
            mode: if e.sheet_fps > 0.0 {
                GpuFrameMode::Fps
            } else if e.sheet_random {
                GpuFrameMode::Random
            } else {
                GpuFrameMode::OverLife
            },
        }
    };
    let origin = place.transform_point3(Vec3::ZERO);
    Some(GpuParticleEmitter {
        key: clock.key,
        capacity: e.max_particles.max(1),
        time: clock.time,
        spawned: clock.spawned,
        alive: clock.alive(e.max_particles),
        place,
        world_space: e.world_space,
        shape: match e.shape {
            EmitterShape::Point => GpuEmitterShape::Point,
            EmitterShape::Sphere => GpuEmitterShape::Sphere,
            EmitterShape::Box => GpuEmitterShape::Box,
            EmitterShape::Cone => GpuEmitterShape::Cone,
        },
        shape_size: e.shape_size,
        cone_angle: e.cone_angle,
        speed: e.speed,
        lifetime: e.lifetime,
        acceleration: Vec3::NEG_Y * e.gravity + wind * (WIND_ACCEL * e.wind),
        drag: e.drag,
        turbulence: [e.turbulence, e.turbulence_scale],
        vortex: e.vortex,
        attract: e.attract,
        size: e.size,
        size_spread: e.size_spread,
        spin: e.spin,
        stretch: e.stretch,
        size_curve,
        speed_curve,
        colors,
        blend: e.blend,
        lit: e.lit,
        soft: e.soft,
        texture: texture.cloned(),
        frames,
        bounds: (origin, e.reach()),
    })
}

/// The lights an emitter's particles cast: up to `lights` of them, spread
/// through the live ones, each as bright as the particle's colour.
#[allow(clippy::many_single_char_names)] // emitter, state, counts
pub(super) fn lights(e: &ParticleEmitter, s: &ParticleState, place: Mat4) -> Vec<PointLight> {
    if e.lights == 0 || e.light_intensity <= 0.0 || s.particles.is_empty() {
        return Vec::new();
    }
    let to_world = if e.world_space { Mat4::IDENTITY } else { place };
    let n = s.particles.len();
    let count = (e.lights.min(MAX_EMITTER_LIGHTS) as usize).min(n);
    (0..count)
        .filter_map(|i| {
            let l = look(e, &s.particles[i * n / count], to_world);
            let k = l.color[3].max(0.0) * e.light_intensity;
            (k > 0.0).then(|| PointLight {
                position: l.position,
                intensity: [l.color[0] * k, l.color[1] * k, l.color[2] * k].map(|c| c.max(0.0)),
                radius: (l.size * 0.5).max(0.02),
                range: e.light_range.max(0.1),
                shadows: false,
                spot: None,
            })
        })
        .collect()
}

/// Where each mesh particle draws: its place, tumbling about its own
/// axis, shrinking as it fades.
pub(super) fn mesh_models(e: &ParticleEmitter, s: &ParticleState, place: Mat4) -> Vec<Mat4> {
    let to_world = if e.world_space { Mat4::IDENTITY } else { place };
    s.particles
        .iter()
        .filter_map(|p| {
            let l = look(e, p, to_world);
            let size = l.size * l.fade;
            (size > 0.0).then(|| {
                let turn = Quat::from_axis_angle(curves::tumble_axis(p.frame), p.rotation);
                Mat4::from_scale_rotation_translation(Vec3::splat(size), turn, l.position)
            })
        })
        .collect()
}

/// Draws one emitter's (or burst's) particles: as meshes when it has
/// them, as sprites otherwise, and their lights.
fn draw_one(
    draw: &mut DrawList,
    e: &ParticleEmitter,
    s: &ParticleState,
    place: Mat4,
    texture: Option<&Texture>,
    meshes: &[(Mesh, Material)],
) {
    if s.particles.is_empty() {
        return;
    }
    for light in lights(e, s, place) {
        draw.point_light(light);
    }
    if meshes.is_empty() || e.ribbon {
        draw.particles(batch(e, s, place, texture));
        return;
    }
    for model in mesh_models(e, s, place) {
        for (mesh, material) in meshes {
            draw.mesh(mesh, model, material);
        }
    }
}

/// Records every emitter's particles into `draw`: one batch each (and one
/// per sub-emitter burst), meshes, and lights.
pub(crate) fn record_particles(
    world: &SceneWorld,
    draw: &mut DrawList,
    hidden: &std::collections::HashSet<hecs::Entity>,
) {
    let wind = (&mut world.query::<&automata_renderer::Environment>())
        .into_iter()
        .next()
        .map_or(Vec3::ZERO, automata_renderer::Environment::wind_vector);
    for (entity, emitter, state, global, texture, looks) in &mut world.query::<(
        hecs::Entity,
        &ParticleEmitter,
        &ParticleState,
        Option<&GlobalTransform>,
        Option<&ParticleTexture>,
        Option<&ParticleLooks>,
    )>() {
        if hidden.contains(&entity) {
            continue;
        }
        let place = global.map_or(Mat4::IDENTITY, GlobalTransform::matrix);
        let texture = texture
            .filter(|t| t.path == emitter.texture)
            .map(|t| &t.texture);
        if let Some(gpu) = gpu_emitter(emitter, state, place, texture, wind) {
            // Drawn even when culled by distance: the renderer keeps
            // stepping it so its last particles finish their lives.
            draw.gpu_particles(gpu);
            continue;
        }
        if state.culled {
            continue;
        }
        let own = looks.filter(|_| !emitter.mesh.is_empty());
        draw_one(
            draw,
            emitter,
            state,
            place,
            texture,
            own.map_or(&[][..], |l| l.mesh.as_slice()),
        );
        for burst in &state.bursts {
            let Some(effect) = state.resolved.effect(burst.sub) else {
                continue;
            };
            let (texture, meshes) = looks
                .and_then(|l| l.subs.get(burst.sub))
                .map_or((None, &[][..]), |(t, m)| (t.as_ref(), m.as_slice()));
            draw_one(draw, effect, &burst.state, burst.place, texture, meshes);
        }
    }
}

/// What an emitter's looks should be loaded for.
fn looks_key(e: &ParticleEmitter, resolved: Option<&Resolved>) -> Vec<LookKey> {
    let mut key = vec![LookKey::of("", &e.mesh, e.color)];
    if let Some(resolved) = resolved {
        key.extend(resolved.effects.iter().map(|fx| {
            fx.as_ref().map_or_else(LookKey::default, |fx| {
                LookKey::of(&fx.texture, &fx.mesh, fx.color)
            })
        }));
    }
    key
}

/// An image file as a texture, found like models are (the asset root,
/// then the working directory).
fn read_texture(path: &str, renderer: &Renderer) -> Option<Texture> {
    let bytes = std::fs::read(automata_assets::resolve(path)).ok()?;
    renderer.create_texture_from_bytes(&bytes).ok()
}

/// The parts a mesh particle draws: a built-in `cube` or `sphere` (1 m
/// across), or a model file, in `color`.
fn mesh_parts(key: &LookKey, renderer: &Renderer) -> Parts {
    if key.mesh.is_empty() {
        return Vec::new();
    }
    let color = key.color.map(f32::from_bits).map(|c| c.max(0.0));
    let visual = match key.mesh.to_ascii_lowercase().as_str() {
        "cube" => MeshVisual::cube(1.0, color),
        "sphere" => MeshVisual::sphere(1.0, color),
        _ => MeshVisual::model(&key.mesh, color),
    };
    let parts = crate::render::visual_meshes(&visual, renderer);
    if parts.is_empty() {
        tracing::warn!(mesh = %key.mesh, "particle mesh failed to load; drawing sprites");
    }
    parts
}

/// Loads what emitters draw with, once per change: image files (so their
/// particles draw with them), meshes for mesh particles, and the images
/// and meshes of their sub-emitters' effects. Called with the renderer
/// each frame, like [`crate::materialize_visuals`]. Images that fail to
/// load draw blank; meshes that fail draw as sprites.
pub fn load_particle_textures(world: &mut SceneWorld, renderer: &Renderer) {
    // Which emitters the GPU simulates.
    let gpu = renderer.supports_gpu_particles();
    let changes: Vec<(hecs::Entity, bool)> = world
        .query::<(hecs::Entity, &ParticleEmitter, Option<&GpuParticles>)>()
        .iter()
        .filter_map(|(entity, e, marked)| {
            let wanted = gpu && e.wants_gpu();
            (wanted != marked.is_some()).then_some((entity, wanted))
        })
        .collect();
    for (entity, wanted) in changes {
        if wanted {
            let _ = world.insert_one(entity, GpuParticles);
        } else {
            let _ = world.remove_one::<GpuParticles>(entity);
        }
    }

    let wanted: Vec<(hecs::Entity, String)> = world
        .query::<(hecs::Entity, &ParticleEmitter, Option<&ParticleTexture>)>()
        .iter()
        .filter(|(_, e, t)| !e.texture.is_empty() && t.is_none_or(|t| t.path != e.texture))
        .map(|(entity, e, _)| (entity, e.texture.clone()))
        .collect();
    for (entity, path) in wanted {
        let texture = read_texture(&path, renderer).unwrap_or_else(|| {
            tracing::warn!(%path, "particle texture failed to load");
            // Remember the failure so it isn't retried every frame.
            renderer.white_texture()
        });
        let _ = world.insert_one(entity, ParticleTexture { path, texture });
    }

    let wanted: Vec<(hecs::Entity, Vec<LookKey>)> = world
        .query::<(
            hecs::Entity,
            &ParticleEmitter,
            Option<&ParticleState>,
            Option<&ParticleLooks>,
        )>()
        .iter()
        .filter_map(|(entity, e, state, looks)| {
            let resolved = state.map(|s| &s.resolved);
            // Most emitters have neither meshes nor sub-emitters: skip
            // them without building a key.
            let plain = e.mesh.is_empty()
                && resolved.is_none_or(|r| {
                    r.effects
                        .iter()
                        .flatten()
                        .all(|fx| fx.texture.is_empty() && fx.mesh.is_empty())
                });
            if plain && looks.is_none() {
                return None;
            }
            let key = looks_key(e, resolved);
            looks.is_none_or(|l| l.key != key).then_some((entity, key))
        })
        .collect();
    for (entity, key) in wanted {
        let looks = if key.iter().any(LookKey::wants_anything) {
            ParticleLooks {
                mesh: mesh_parts(&key[0], renderer),
                subs: key[1..]
                    .iter()
                    .map(|k| {
                        let texture = (!k.texture.is_empty())
                            .then(|| read_texture(&k.texture, renderer))
                            .flatten();
                        (texture, mesh_parts(k, renderer))
                    })
                    .collect(),
                key,
            }
        } else {
            ParticleLooks {
                key,
                ..ParticleLooks::default()
            }
        };
        let _ = world.insert_one(entity, looks);
    }
}
