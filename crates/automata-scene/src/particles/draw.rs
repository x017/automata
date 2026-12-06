//! Particles to the renderer: camera-facing sprites (with trails and
//! ribbons drawn as streaked segments), small meshes, and the lights some
//! particles cast.

use automata_renderer::{
    DrawList, Material, Mesh, ParticleBatch, ParticleInstance, PointLight, Renderer, Texture,
};
use glam::{Mat4, Quat, Vec3};

use super::state::{Particle, ParticleState, Resolved, TRAIL_POINTS};
use super::{curves, ParticleEmitter, ParticleTexture, MAX_EMITTER_LIGHTS};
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

fn look(e: &ParticleEmitter, p: &Particle, to_world: Mat4) -> Look {
    let ramp = |x: f32, width: f32| {
        if width <= 0.0 {
            1.0
        } else {
            (x / width).clamp(0.0, 1.0)
        }
    };
    let t = (p.age / p.life).clamp(0.0, 1.0);
    let blend = curves::sample(&e.size_curve, t, t);
    let size = (e.size[0] + (e.size[1] - e.size[0]) * blend) * p.scale;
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
    }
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
