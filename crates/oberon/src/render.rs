//! The viewport renderer: the engine's real GPU output for the scene.
//!
//! Oberon builds a live ECS world from the document, materializes its mesh
//! visuals, records a [`DrawList`], and renders it into an offscreen texture
//! **on the window's own GPU device** (the same [`Renderer`] that presents
//! the editor), then reads the pixels back to composite into the UI. When no
//! renderer is available (headless CI), the viewport falls back to a
//! software wireframe — driven by the same orbit camera — so the editor still
//! shows the scene.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use automata_renderer::{
    DrawList, Faces, FontId, RenderTarget, Renderer, Sprite, TextAtlas, TextStyle, Texture,
};
use automata_scene::{Scene, SceneWorld};
use glam::Vec2;

use crate::bridge::{HudItem, HudKind};

use crate::doc::Document;
use crate::play::{ColliderLines, PlaySession};
use crate::view::ViewCamera;

/// Renders the document's scene to an RGBA8 pixel buffer of `width`×`height`.
///
/// All GPU work goes through a caller-provided [`Renderer`] (the window's), so
/// the editor runs on exactly one device — the real GPU. Without one, it
/// falls back to a wireframe projection so the viewport is never blank.
pub struct ViewportRenderer {
    /// Show Colliders (View menu): collider outlines over the scene, while
    /// editing and in Play.
    pub show_colliders: bool,
    /// The edited document's collider outlines, and the change counter
    /// they were made at.
    edit_colliders: Option<(u64, ColliderLines)>,
    scene: Scene,
    /// Reused offscreen render target and its size (recreated on resize).
    target: Option<(RenderTarget, (u32, u32))>,
    /// Reused output buffer (overwritten each frame, never grown past size).
    frame: Vec<u8>,
    /// The document change counter the GPU world was last built from. When it
    /// matches the document's current counter, the world is reused as-is.
    built_counter: Option<u64>,
    /// Meshes drawn by the last scene-view render.
    meshes: usize,
    /// The camera preview's render target and pixels.
    preview_target: Option<(RenderTarget, (u32, u32))>,
    preview_frame: Vec<u8>,
    /// HUD images scripts drew, loaded once per file (`None`: unreadable).
    hud_textures: HashMap<PathBuf, Option<Texture>>,
    /// Glyphs for HUD text (the engine's atlas, so text matches the game).
    hud_text: Option<TextAtlas>,
    /// Font files that wouldn't load, for the Console (each once).
    hud_font_errors: Vec<String>,
    /// Characters no HUD font could draw, not yet reported.
    hud_missing: Vec<char>,
    /// The edit-time world's entities, in document order.
    entities: Vec<automata_scene::Entity>,
    /// The entity the Inspector's animation preview last posed.
    previewed: Option<automata_scene::Entity>,
    /// The models the Animation panel's bone keys pose, by document id.
    bone_posed: Vec<u64>,
    /// The models the Timeline's Animation tracks pose, by document id.
    clip_posed: Vec<u64>,
    /// The material editor's preview.
    material: MaterialPreview,
    /// The Shader Graph editor's preview.
    graph: GraphPreview,
    /// The Particle editor's preview world, its render target and pixels.
    particles: crate::particle_preview::ParticlePreview,
    particle_target: Option<(RenderTarget, (u32, u32))>,
    particle_frame: Vec<u8>,
}

/// One frame of the Particle editor's preview.
pub struct ParticlePreviewFrame<'a> {
    /// The rendered picture (RGBA8, width, height); `None` without a GPU.
    pub image: Option<(&'a [u8], u32, u32)>,
    /// Without a GPU, the particles to draw as dots instead.
    pub dots: Vec<crate::particle_preview::PreviewDot>,
    /// What the emitter is doing.
    pub stats: crate::particle_preview::PreviewStats,
    /// The camera's view-projection, for the debug overlay.
    pub view_proj: glam::Mat4,
}

/// What a material preview shows: the material as loaded, the shape, the
/// pixel size.
type PreviewKey = (
    Option<std::sync::Arc<automata_assets::MaterialAsset>>,
    crate::ui::MaterialShape,
    (u32, u32),
);

/// The material editor's preview: one shape lit like a studio shot, in a
/// world of its own, redrawn only when the material, shape or size change.
#[derive(Default)]
struct MaterialPreview {
    scene: Scene,
    /// What the pixels show: the material as loaded, the shape, the size.
    shown: Option<PreviewKey>,
    target: Option<(RenderTarget, (u32, u32))>,
    frame: Vec<u8>,
}

impl MaterialPreview {
    /// The preview world: a shape wearing the material at `path`, a key
    /// light from the upper left, and a soft, fogless sky.
    fn build(path: &Path, shape: crate::ui::MaterialShape) -> Scene {
        use crate::ui::MaterialShape;
        use automata_core::scene_file::TransformData;
        use automata_core::{MeshVisualData, PrimitiveData};
        let primitive = match shape {
            MaterialShape::Sphere => PrimitiveData::Sphere { size: 1.7 },
            MaterialShape::Cube => PrimitiveData::Cube { size: 1.15 },
            MaterialShape::Plane => PrimitiveData::Quad { size: 1.9 },
        };
        let rotation_euler = match shape {
            // Turned so the texture's seam is at the back.
            MaterialShape::Sphere => [0.0, std::f32::consts::PI, 0.0],
            MaterialShape::Cube => [0.45, 0.65, 0.0],
            MaterialShape::Plane => [-0.35, 0.0, 0.0],
        };
        let mesh = MeshVisualData {
            primitive,
            color: [1.0; 4],
            surface: automata_scene::Surface::default(),
            draw_distance: 0.0,
            material: path.to_string_lossy().into_owned(),
            parts: Vec::new(),
        };
        Self::studio(
            mesh,
            TransformData {
                rotation_euler,
                ..TransformData::default()
            },
            None,
        )
    }

    /// A studio world: `mesh` placed at `transform`, a key light from the
    /// upper left, a soft, fogless sky and maybe a post effect.
    fn studio(
        mesh: automata_core::MeshVisualData,
        transform: automata_core::scene_file::TransformData,
        post: Option<automata_scene::PostShader>,
    ) -> Scene {
        use automata_core::scene_file::{EntityData, SceneFile};
        let environment = automata_renderer::Environment {
            fog: false,
            god_rays: 0.0,
            sky: false,
            clouds: 0.0,
            background: [0.035, 0.037, 0.042],
            // A soft studio: bright above, warm grey below, no hard horizon
            // for metals to mirror.
            sky_color: [0.95, 0.96, 1.0],
            ground_color: [0.42, 0.4, 0.38],
            ..automata_renderer::Environment::daylight()
        };
        let file = SceneFile {
            version: automata_core::scene_file::SCENE_FILE_VERSION,
            entities: vec![
                EntityData {
                    environment: Some(environment),
                    post_shader: post,
                    ..Default::default()
                },
                EntityData {
                    directional_light: Some(automata_scene::DirectionalLight {
                        direction: glam::Vec3::new(0.6, -0.55, -0.6).normalize(),
                        color: [1.0, 0.97, 0.92],
                        ambient: 0.35,
                        shadows: false,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                EntityData {
                    transform: Some(transform),
                    mesh_visual: Some(mesh),
                    ..Default::default()
                },
            ],
        };
        let mut scene = Scene::new();
        file.apply_to_world(scene.world_mut());
        scene
    }
}

/// What a Shader Graph preview shows: the material and shader as
/// loaded, the request without its clock, and the clock when it moves.
type GraphKey = (
    Option<std::sync::Arc<automata_assets::MaterialAsset>>,
    Option<std::sync::Arc<automata_assets::shader::ShaderAsset>>,
    crate::ui::shader_graph_editor::GraphPreviewRequest,
);

/// The Shader Graph editor's preview world, redrawn when the graph,
/// material, shape or size change (and every frame for a graph that
/// moves).
#[derive(Default)]
struct GraphPreview {
    scene: Scene,
    shown: Option<GraphKey>,
    target: Option<(RenderTarget, (u32, u32))>,
    frame: Vec<u8>,
}

/// A stand-in material wearing the graph at `graph`, for previewing a graph
/// no material uses yet (written to the temp folder once).
fn graph_stand_in_material(graph: &Path) -> Option<PathBuf> {
    let dir = std::env::temp_dir().join(format!("oberon-graph-preview-{}", std::process::id()));
    let stem: String = graph
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let tail = &stem[stem.len().saturating_sub(80)..];
    let path = dir.join(format!("{tail}.mat.ron"));
    let file = automata_assets::MaterialFile {
        shader: std::fs::canonicalize(graph)
            .unwrap_or_else(|_| graph.to_path_buf())
            .to_string_lossy()
            .into_owned(),
        ..automata_assets::MaterialFile::default()
    };
    let text = file.to_ron("preview.mat.ron");
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::write(&path, text).ok()?;
    }
    Some(path)
}

/// Whether two loaded assets are the same load (or both missing).
fn same_arc<T>(a: Option<&std::sync::Arc<T>>, b: Option<&std::sync::Arc<T>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// The box around a mesh visual's geometry (model files are read).
fn mesh_bounds(mesh: &automata_core::MeshVisualData) -> Option<(glam::Vec3, glam::Vec3)> {
    use automata_core::PrimitiveData;
    let half = |size: f32| {
        Some((
            glam::Vec3::splat(-size / 2.0),
            glam::Vec3::splat(size / 2.0),
        ))
    };
    match &mesh.primitive {
        PrimitiveData::Cube { size } | PrimitiveData::Sphere { size } => half(*size),
        PrimitiveData::Quad { size } => Some((
            glam::Vec3::new(-size / 2.0, -size / 2.0, 0.0),
            glam::Vec3::new(size / 2.0, size / 2.0, 0.0),
        )),
        PrimitiveData::Capsule { radius, height } => {
            let (across, tall) = (*radius, *height / 2.0);
            Some((
                glam::Vec3::new(-across, -tall, -across),
                glam::Vec3::new(across, tall, across),
            ))
        }
        PrimitiveData::Custom { mesh } => {
            let mut points = mesh.vertices.iter().map(|v| glam::Vec3::from(v.position));
            let first = points.next()?;
            Some(points.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p))))
        }
        PrimitiveData::Model { path } => automata_assets::load(path).ok().map(|m| (m.min, m.max)),
    }
}

/// `mesh` wearing `material`, turned a little and fitted to the
/// preview's view.
fn fitted_mesh(
    mesh: &automata_core::MeshVisualData,
    material: &Path,
) -> (
    automata_core::MeshVisualData,
    automata_core::scene_file::TransformData,
) {
    let (lo, hi) = mesh_bounds(mesh).unwrap_or((glam::Vec3::splat(-0.5), glam::Vec3::splat(0.5)));
    let extent = (hi - lo).max_element().max(1e-3);
    let scale = 1.75 / extent;
    let rotation_euler = [0.3, 0.6, 0.0];
    let rotation = glam::Quat::from_euler(
        glam::EulerRot::XYZ,
        rotation_euler[0],
        rotation_euler[1],
        rotation_euler[2],
    );
    let centre = rotation * ((lo + hi) / 2.0 * scale);
    let mut worn = mesh.clone();
    worn.material = material.to_string_lossy().into_owned();
    worn.color = [1.0; 4];
    for part in &mut worn.parts {
        part.material.clone_from(&worn.material);
    }
    (
        worn,
        automata_core::scene_file::TransformData {
            position: (-centre).into(),
            rotation_euler,
            scale: [scale; 3],
        },
    )
}

/// A path a script gave (`"sprites/x.png"`), relative to the scene folder.
/// A HUD item's sprites turned and clipped as it asks.
fn hud_fx(item: &HudItem, mut sprites: Vec<Sprite>) -> Vec<Sprite> {
    if let Some([angle, px, py]) = item.turn {
        automata_renderer::shapes::turn_sprites(&mut sprites, angle, Vec2::new(px, py));
    }
    let sprites = match item.clip {
        Some(clip) => automata_renderer::shapes::clip_sprites(sprites, clip),
        None => sprites,
    };
    match &item.warp {
        Some(m) => automata_renderer::vector::warp_sprites(sprites, m),
        None => sprites,
    }
}

fn scene_path(root: &Path, rel: &str) -> PathBuf {
    if Path::new(rel).is_absolute() {
        PathBuf::from(rel)
    } else {
        rel.split(['/', '\\'])
            .fold(root.to_path_buf(), |p, part| p.join(part))
    }
}

/// Moves a playing preview `dt` seconds (at most 0.1, so a stalled frame
/// doesn't jump) at the Animation's speed: looping clips wrap, others stop
/// at their end.
fn step_preview(
    p: &mut crate::ui::AnimPreview,
    anim: &automata_scene::Animation,
    duration: f32,
    dt: f32,
) {
    if !p.playing {
        return;
    }
    p.time += dt.clamp(0.0, 0.1) * anim.speed;
    if anim.looping && duration > 0.0 {
        p.time = p.time.rem_euclid(duration);
    } else if p.time >= duration || p.time <= 0.0 && anim.speed < 0.0 {
        p.time = p.time.clamp(0.0, duration);
        p.playing = false;
    }
}

/// Shows `entity`'s animated model frozen `time` seconds into `clip` (the
/// rest pose for an unknown or empty clip).
fn pose_model(world: &mut SceneWorld, entity: automata_scene::Entity, clip: &str, time: f32) {
    let palette = {
        let Ok(mut animator) = world.get::<&mut automata_scene::Animator>(entity) else {
            return;
        };
        if !animator.pose_at(clip, time) {
            animator.stop();
            animator.advance(0.0);
        }
        animator.palette()
    };
    if let Ok(mut renderer) = world.get::<&mut automata_scene::MeshRenderer>(entity) {
        renderer.joints = Some(palette);
    }
}

impl Default for ViewportRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl ViewportRenderer {
    /// Creates a viewport renderer.
    #[must_use]
    pub fn new() -> Self {
        Self {
            scene: Scene::new(),
            target: None,
            frame: Vec::new(),
            built_counter: None,
            meshes: 0,
            preview_target: None,
            preview_frame: Vec::new(),
            hud_textures: HashMap::new(),
            hud_text: None,
            hud_font_errors: Vec::new(),
            hud_missing: Vec::new(),
            show_colliders: false,
            edit_colliders: None,
            entities: Vec::new(),
            previewed: None,
            bone_posed: Vec::new(),
            clip_posed: Vec::new(),
            material: MaterialPreview::default(),
            graph: GraphPreview::default(),
            particles: crate::particle_preview::ParticlePreview::new(),
            particle_target: None,
            particle_frame: Vec::new(),
        }
    }

    /// Steps the Particle editor's preview of `emitter` by `dt` seconds
    /// (while `playing`; from the start after `restart`) and draws it
    /// `width`×`height`: on the GPU when there's a renderer (which may
    /// simulate it too), else as dots for the editor to draw.
    pub fn render_particles(
        &mut self,
        renderer: Option<&mut Renderer>,
        emitter: &automata_scene::ParticleEmitter,
        (width, height): (u32, u32),
        dt: f32,
        (playing, restart): (bool, bool),
    ) -> ParticlePreviewFrame<'_> {
        let size = (width.max(1), height.max(1));
        if restart {
            self.particles.restart();
        }
        if let Some(r) = renderer.as_deref() {
            // GPU simulation (where the device and emitter can) and
            // textures, as in the game.
            automata_scene::load_particle_textures(self.particles.world_mut(), r);
        }
        let stats = self.particles.step(emitter, dt, playing);
        let camera = self.particles.camera();
        let view_proj = camera.view_proj(size);
        match renderer {
            Some(r) => {
                automata_scene::materialize_visuals(self.particles.world_mut(), r);
                Self::draw_world(
                    r,
                    &mut self.particle_target,
                    &mut self.particle_frame,
                    self.particles.world(),
                    Some(camera),
                    size,
                    Vec::new(),
                    None,
                    None,
                );
                ParticlePreviewFrame {
                    image: Some((self.particle_frame.as_slice(), size.0, size.1)),
                    dots: Vec::new(),
                    stats,
                    view_proj,
                }
            }
            None => ParticlePreviewFrame {
                image: None,
                dots: self.particles.dots(size),
                stats,
                view_proj,
            },
        }
    }

    /// Renders the material at `path` (its editor's unsaved version, if
    /// any) on `shape` into a `width`×`height` buffer for the material
    /// editor. Redraws only when the material, shape or size changed.
    /// `None` without a GPU renderer.
    pub fn render_material(
        &mut self,
        renderer: Option<&mut Renderer>,
        path: &Path,
        shape: crate::ui::MaterialShape,
        width: u32,
        height: u32,
    ) -> Option<(&[u8], u32, u32)> {
        let renderer = renderer?;
        let size = (width.max(1), height.max(1));
        let asset = automata_assets::load_material(&path.to_string_lossy()).ok();
        let p = &mut self.material;
        let same = p.shown.as_ref().is_some_and(|(a, s, z)| {
            *s == shape
                && *z == size
                && match (a, &asset) {
                    (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                }
        });
        if !same {
            p.scene = MaterialPreview::build(path, shape);
            automata_scene::materialize_visuals(p.scene.world_mut(), renderer);
            let camera = automata_renderer::Camera3D {
                fov_y_degrees: 30.0,
                ..automata_renderer::Camera3D::new(glam::Vec3::new(0.0, 0.0, 4.4), glam::Vec3::ZERO)
            };
            Self::draw_world(
                renderer,
                &mut p.target,
                &mut p.frame,
                p.scene.world(),
                Some(camera),
                size,
                Vec::new(),
                None,
                None,
            );
            p.shown = Some((asset, shape, size));
        }
        Some((p.frame.as_slice(), size.0, size.1))
    }

    /// Renders the Shader Graph editor's live preview: a material graph
    /// worn by the first material using it (else a plain stand-in) on the
    /// chosen shape, or a post graph over the studio sphere. `None`
    /// without a GPU renderer.
    pub fn render_shader_graph(
        &mut self,
        renderer: Option<&mut Renderer>,
        req: &crate::ui::shader_graph_editor::GraphPreviewRequest,
    ) -> Option<(&[u8], u32, u32)> {
        use crate::ui::shader_graph_editor::PreviewShape;
        use automata_assets::shader_graph::GraphKind;
        use automata_renderer::ShaderKind;
        let renderer = renderer?;
        let size = (req.width.max(1), req.height.max(1));
        let (shader_kind, material) = match req.kind {
            GraphKind::Material => (
                ShaderKind::Material,
                req.material
                    .clone()
                    .or_else(|| graph_stand_in_material(&req.graph)),
            ),
            GraphKind::Post => (ShaderKind::Post, None),
        };
        let shader = automata_assets::shader::load_shader_file(
            &req.graph,
            &req.graph.to_string_lossy(),
            shader_kind,
        )
        .ok();
        let asset = material
            .as_ref()
            .and_then(|m| automata_assets::load_material(&m.to_string_lossy()).ok());
        let mut key_req = req.clone();
        if !req.animated {
            key_req.time = 0.0;
        }
        let p = &mut self.graph;
        // The same files, shape and size (a moving graph's clock aside).
        let same_setup = p.shown.as_ref().is_some_and(|(a, s, r)| {
            let mut r = r.clone();
            r.time = key_req.time;
            same_arc(a.as_ref(), asset.as_ref())
                && same_arc(s.as_ref(), shader.as_ref())
                && r == key_req
        });
        let same = same_setup
            && p.shown
                .as_ref()
                .is_some_and(|(_, _, r)| r.time.to_bits() == key_req.time.to_bits());
        if !same {
            let structural = !same_setup;
            if structural {
                p.scene = match req.kind {
                    GraphKind::Material => {
                        let material = material.clone().unwrap_or_default();
                        let shape = match req.shape {
                            PreviewShape::Cube => crate::ui::MaterialShape::Cube,
                            PreviewShape::Plane => crate::ui::MaterialShape::Plane,
                            PreviewShape::Sphere | PreviewShape::Selected => {
                                crate::ui::MaterialShape::Sphere
                            }
                        };
                        match (&req.mesh, req.shape) {
                            (Some(mesh), PreviewShape::Selected) => {
                                let (mesh, transform) = fitted_mesh(mesh, &material);
                                MaterialPreview::studio(mesh, transform, None)
                            }
                            _ => MaterialPreview::build(&material, shape),
                        }
                    }
                    GraphKind::Post => MaterialPreview::studio(
                        automata_core::MeshVisualData {
                            primitive: automata_core::PrimitiveData::Sphere { size: 1.7 },
                            color: [0.85, 0.55, 0.35, 1.0],
                            surface: automata_scene::Surface::default(),
                            draw_distance: 0.0,
                            material: String::new(),
                            parts: Vec::new(),
                        },
                        automata_core::scene_file::TransformData::default(),
                        Some(automata_scene::PostShader::new(
                            std::fs::canonicalize(&req.graph)
                                .unwrap_or_else(|_| req.graph.clone())
                                .to_string_lossy()
                                .into_owned(),
                        )),
                    ),
                };
                automata_scene::materialize_visuals(p.scene.world_mut(), renderer);
            }
            let camera = automata_renderer::Camera3D {
                fov_y_degrees: 30.0,
                ..automata_renderer::Camera3D::new(glam::Vec3::new(0.0, 0.0, 4.4), glam::Vec3::ZERO)
            };
            Self::draw_world(
                renderer,
                &mut p.target,
                &mut p.frame,
                p.scene.world(),
                Some(camera),
                size,
                Vec::new(),
                Some(WaterFrame {
                    time: req.time,
                    ripples: None,
                }),
                None,
            );
            p.shown = Some((asset, shader, key_req));
        }
        Some((p.frame.as_slice(), size.0, size.1))
    }

    /// Turns a script HUD into sprites (screen pixels, top-left origin).
    /// Image paths are relative to `root`, the scene folder.
    fn hud_sprites(&mut self, renderer: &Renderer, root: &Path, items: &[HudItem]) -> Vec<Sprite> {
        // Each text item's fonts (font files load the first time).
        let mut fonts = Vec::new();
        for item in items {
            if let HudKind::Text { font, fallback, .. } = &item.kind {
                let atlas = self.hud_text.get_or_insert_with(TextAtlas::new);
                fonts.push(Faces {
                    font: font
                        .as_deref()
                        .map_or(FontId::BUILTIN, |f| atlas.font(&scene_path(root, f))),
                    fallback: fallback
                        .as_deref()
                        .map(|f| atlas.font(&scene_path(root, f))),
                });
            }
        }
        if let Some(atlas) = &mut self.hud_text {
            self.hud_font_errors.extend(atlas.take_font_errors());
            self.hud_missing.extend(atlas.take_missing_chars());
            if !fonts.is_empty() {
                let texts = items
                    .iter()
                    .filter_map(|item| match &item.kind {
                        HudKind::Text { text, size, .. } => Some((text.as_str(), *size)),
                        _ => None,
                    })
                    .zip(fonts.iter().copied())
                    .map(|((text, size), font)| (text, size, font));
                atlas.prepare(renderer, texts);
            }
        }
        let mut out = Vec::new();
        let mut fonts = fonts.into_iter();
        for item in items {
            if let HudKind::Text {
                text,
                size,
                align,
                shadow,
                outline,
                ..
            } = &item.kind
            {
                let faces = fonts.next().unwrap_or_default();
                if let Some(atlas) = &self.hud_text {
                    let style = TextStyle {
                        size: *size,
                        color: item.color,
                        align: *align,
                        shadow: *shadow,
                        outline: *outline,
                        font: faces.font,
                        fallback: faces.fallback,
                    };
                    let glyphs = atlas.sprites(text, item.x, item.y, &style);
                    out.extend(hud_fx(item, glyphs));
                }
            } else {
                let sprites = self.hud_shape(renderer, root, item);
                out.extend(hud_fx(item, sprites));
            }
        }
        out
    }

    /// The sprites for a HUD image, rectangle or quads (before its turn
    /// and clip).
    fn hud_shape(&mut self, renderer: &Renderer, root: &Path, item: &HudItem) -> Vec<Sprite> {
        if let HudKind::Shape(shape) = &item.kind {
            return automata_renderer::vector::mesh_sprites(
                &renderer.white_texture(),
                &shape.triangles(),
            );
        }
        if let HudKind::Quads(points) = &item.kind {
            return automata_renderer::shapes::quad_sprites(
                &renderer.white_texture(),
                Vec2::new(item.x, item.y),
                points,
                item.color,
            );
        }
        let one: Option<Sprite> = Some(item).and_then(|item| {
            let texture = match &item.kind {
                HudKind::Rect => renderer.white_texture(),
                HudKind::Text { .. } | HudKind::Quads(_) | HudKind::Shape(_) => return None,
                HudKind::Image(rel) if rel.starts_with(automata_renderer::BUILTIN_IMAGE_PREFIX) => {
                    renderer.builtin_image(rel)?
                }
                HudKind::Image(rel) => {
                    let path = scene_path(root, rel);
                    self.hud_textures
                        .entry(path)
                        .or_insert_with_key(|path| {
                            let bytes = std::fs::read(path).ok()?;
                            renderer.create_texture_from_bytes(&bytes).ok()
                        })
                        .clone()?
                }
            };
            let is_image = matches!(item.kind, HudKind::Image(_));
            let mut sprite = Sprite::new(texture)
                .position(Vec2::new(item.x, item.y))
                .color(item.color)
                .rotation(item.rotation);
            if let Some([w, h]) = item.size {
                sprite = sprite.size(Vec2::new(w, h));
            } else if let Some(r) = item.style.region.filter(|_| is_image) {
                // Its region's own size, times the HUD's scale.
                sprite.size = Vec2::new(r[2], r[3]) * item.own_scale;
            } else {
                // Its own size, times the HUD's scale (1 = as is).
                sprite.size *= item.own_scale;
            }
            Some(sprite)
        });
        let Some(sprite) = one else {
            return Vec::new();
        };
        if matches!(item.kind, HudKind::Image(_)) && !item.style.is_plain() {
            return automata_renderer::shapes::image_sprites(
                &sprite.texture,
                sprite.position,
                sprite.size,
                sprite.rotation,
                sprite.color,
                &item.style,
            );
        }
        vec![sprite]
    }

    /// Forgets loaded HUD images and fonts (a file changed, or Play
    /// stopped).
    pub fn clear_hud_cache(&mut self) {
        self.hud_textures.clear();
        self.hud_text = None;
    }

    /// HUD font files that failed to load since the last call (each file
    /// once per Play), for the Console.
    pub fn take_hud_font_errors(&mut self) -> Vec<String> {
        std::mem::take(&mut self.hud_font_errors)
    }

    /// Characters HUD text used that no font had, since the last call
    /// (each once per Play), for the Console: see `missing_glyph_message`.
    pub fn take_hud_missing_chars(&mut self) -> Vec<char> {
        std::mem::take(&mut self.hud_missing)
    }

    /// Meshes drawn by the last scene-view render (0 for the wireframe).
    #[must_use]
    pub fn mesh_count(&self) -> usize {
        self.meshes
    }

    /// Renders the edit-time world (as built by the last [`Self::sync`])
    /// through `camera` into a separate `width`×`height` buffer: the
    /// selected camera's preview. Returns `None` without a GPU renderer.
    pub fn render_camera(
        &mut self,
        renderer: Option<&mut Renderer>,
        camera: automata_renderer::Camera3D,
        width: u32,
        height: u32,
    ) -> Option<(&[u8], u32, u32)> {
        let renderer = renderer?;
        self.built_counter?;
        let size = (width.max(1), height.max(1));
        Self::draw_world(
            renderer,
            &mut self.preview_target,
            &mut self.preview_frame,
            self.scene.world(),
            Some(camera),
            size,
            Vec::new(),
            None,
            None,
        );
        Some((self.preview_frame.as_slice(), size.0, size.1))
    }

    /// Rebuilds the GPU world from the document if it changed since the
    /// last build (called by [`Self::render`]; call it first when rendering
    /// a camera preview before the main view).
    pub fn sync(&mut self, renderer: &mut Renderer, doc: &Document) {
        let counter = doc.change_counter();
        if self.built_counter != Some(counter) {
            let file = doc.to_scene_file();
            // Edits rebuild the world; live particles carry over (by
            // entity name) so a fire keeps burning while it's tweaked.
            let live: std::collections::HashMap<String, automata_scene::ParticleState> = self
                .scene
                .world()
                .query::<(&automata_scene::Name, &automata_scene::ParticleState)>()
                .iter()
                .map(|(n, s)| (n.0.clone(), s.clone()))
                .collect();
            // So does the weather's clock: gusts and lightning carry on
            // while the weather is tuned.
            let weather: Option<automata_scene::WeatherState> = self
                .scene
                .world()
                .query::<&automata_scene::WeatherState>()
                .iter()
                .next()
                .cloned();
            self.entities = file.apply_to_world(self.scene.world_mut());
            // Hidden 2D layers drop out of the scene view, and parallax
            // waits for play mode.
            for layers in self
                .scene
                .world_mut()
                .query_mut::<&mut automata_scene::Layers2D>()
            {
                layers.editing = true;
            }
            self.previewed = None;
            if !live.is_empty() {
                let world = self.scene.world_mut();
                let restore: Vec<_> = world
                    .query::<(
                        automata_scene::Entity,
                        &automata_scene::Name,
                        &automata_scene::ParticleEmitter,
                    )>()
                    .iter()
                    .filter_map(|(e, n, _)| live.get(&n.0).map(|s| (e, s.clone())))
                    .collect();
                for (entity, state) in restore {
                    let _ = world.insert_one(entity, state);
                }
            }
            if let Some(state) = weather {
                let world = self.scene.world_mut();
                let env = world
                    .query::<(automata_scene::Entity, &automata_renderer::Environment)>()
                    .iter()
                    .next()
                    .map(|(e, _)| e);
                if let Some(env) = env {
                    let _ = world.insert_one(env, state);
                }
            }
            automata_scene::materialize_visuals(self.scene.world_mut(), renderer);
            automata_scene::load_particle_textures(self.scene.world_mut(), renderer);
            // Animated models hold their clip's first frame while editing.
            automata_scene::attach_animators(self.scene.world_mut(), false);
            automata_scene::animate(self.scene.world_mut(), 0.0);
            self.built_counter = Some(counter);
        }
    }

    /// Where the world ray from `origin` along `dir` first meets a mesh in
    /// the edit-time world (or else the ground, y = 0): the point and the
    /// surface's normal. Where the foliage brush paints.
    #[must_use]
    pub fn surface_under(
        &self,
        origin: glam::Vec3,
        dir: glam::Vec3,
    ) -> Option<(glam::Vec3, glam::Vec3)> {
        self.surface_within(origin, dir, 5_000.0, &[])
    }

    /// The first surface within `max` metres along a ray (or the ground,
    /// y = 0), looking through the entities named in `skip` (a prefab
    /// brush's own copies, so new ones don't pile onto them).
    #[must_use]
    pub fn surface_within(
        &self,
        origin: glam::Vec3,
        dir: glam::Vec3,
        max: f32,
        skip: &[String],
    ) -> Option<(glam::Vec3, glam::Vec3)> {
        let world = self.scene.world();
        let skipped = |e: automata_scene::Entity| {
            !skip.is_empty()
                && world
                    .get::<&automata_scene::Name>(e)
                    .is_ok_and(|n| skip.contains(&n.0))
        };
        let hit = self.built_counter.and_then(|_| {
            automata_scene::raycast_surfaces_except(world, origin, dir, max, &skipped)
        });
        hit.map(|h| (h.point, h.normal)).or_else(|| {
            (dir.y < -1e-3)
                .then(|| (origin + dir * (-origin.y / dir.y), glam::Vec3::Y))
                .filter(|(p, _)| p.distance(origin) < max)
        })
    }

    /// Advances the edit-time world's particle emitters by `dt` seconds,
    /// so fire burns and smoke rises in the scene view while editing.
    pub fn tick_particles(&mut self, dt: f32) {
        if self.built_counter.is_some() {
            automata_scene::preview_particles(self.scene.world_mut(), dt.clamp(0.0, 0.1));
        }
    }

    /// Moves the edit-time world's weather `dt` seconds on (gusts, and
    /// lightning flashing), so every preset shows in the scene view while
    /// editing, as Play would show it (without its sounds). Strikes land
    /// around `eye`, the editor camera.
    pub fn tick_weather(&mut self, dt: f32, eye: glam::Vec3) {
        if self.built_counter.is_none() {
            return;
        }
        let world = self.scene.world_mut();
        let has_weather = world
            .query::<&automata_renderer::Environment>()
            .iter()
            .next()
            .is_some_and(|e| !e.weather.is_clear());
        if has_weather {
            automata_scene::step_weather_around(world, dt.clamp(0.0, 0.1), eye);
        }
    }

    /// Plays or scrubs the Inspector's animation `preview` in the
    /// edit-time world (advancing a playing one by `dt` seconds, at the
    /// Animation's speed, and ending a one-shot clip). The model previewed
    /// before goes back to its clip's first frame when the preview moves
    /// on or ends. Call after [`Self::sync`].
    pub fn preview_animation(
        &mut self,
        doc: &Document,
        preview: Option<&mut crate::ui::AnimPreview>,
        dt: f32,
    ) {
        if self.built_counter.is_none() {
            return;
        }
        let target = preview.and_then(|p| {
            let index = doc.entities.iter().position(|e| e.id == p.id)?;
            let anim = doc.entities[index].data.animation.clone()?;
            Some((*self.entities.get(index)?, anim, p))
        });
        let world = self.scene.world_mut();
        if let Some(previous) = self.previewed.take() {
            if target.as_ref().map(|t| t.0) != Some(previous) {
                let clip = world
                    .get::<&automata_scene::Animation>(previous)
                    .map(|a| a.clip.clone())
                    .unwrap_or_default();
                pose_model(world, previous, &clip, 0.0);
                automata_scene::attach_to_bones(world);
            }
        }
        let Some((entity, anim, p)) = target else {
            return;
        };
        let Some(duration) = world
            .get::<&automata_scene::Animator>(entity)
            .ok()
            .and_then(|a| a.rig().clip(&anim.clip).map(|c| c.duration))
        else {
            return;
        };
        step_preview(p, &anim, duration, dt);
        pose_model(world, entity, &anim.clip, p.time);
        // What's attached to it follows.
        automata_scene::attach_to_bones(world);
        self.previewed = Some(entity);
    }

    /// Shows the Timeline's characters in their clips: per document id, a
    /// clip name, seconds into it and whether it loops (else it holds its
    /// last frame). Models posed before but not now go back to their own
    /// clip's first frame. Call after [`Self::preview_animation`].
    pub fn pose_clips(&mut self, doc: &Document, clips: &[crate::ui::timeline::ClipPose]) {
        if self.built_counter.is_none() || (clips.is_empty() && self.clip_posed.is_empty()) {
            return;
        }
        let entity_of = |id: u64| {
            let i = doc.entities.iter().position(|e| e.id == id)?;
            self.entities.get(i).copied()
        };
        let stale: Vec<automata_scene::Entity> = self
            .clip_posed
            .iter()
            .filter(|id| !clips.iter().any(|(p, ..)| p == *id))
            .filter_map(|&id| entity_of(id))
            .collect();
        let posed: Vec<(automata_scene::Entity, &str, f32, bool)> = clips
            .iter()
            .filter_map(|(id, clip, time, looping)| {
                Some((entity_of(*id)?, clip.as_str(), *time, *looping))
            })
            .collect();
        let world = self.scene.world_mut();
        for entity in stale {
            let clip = world
                .get::<&automata_scene::Animation>(entity)
                .map(|a| a.clip.clone())
                .unwrap_or_default();
            pose_model(world, entity, &clip, 0.0);
        }
        for (entity, clip, time, looping) in posed {
            let duration = world
                .get::<&automata_scene::Animator>(entity)
                .ok()
                .and_then(|a| a.rig().clip(clip).map(|c| c.duration))
                .unwrap_or(0.0);
            let time = if looping && duration > 0.0 {
                time.rem_euclid(duration)
            } else {
                time.clamp(0.0, duration.max(0.0))
            };
            pose_model(world, entity, clip, time);
        }
        automata_scene::attach_to_bones(world);
        self.clip_posed = clips.iter().map(|(id, ..)| *id).collect();
    }

    /// Shows the Animation panel's bone poses (per document id, one local
    /// transform per rig node) on their models in the edit-time world.
    /// Models posed before but not now go back to their clip's first
    /// frame. Call after [`Self::preview_animation`].
    pub fn pose_bones(&mut self, doc: &Document, poses: &[(u64, automata_assets::anim::Pose)]) {
        if self.built_counter.is_none() {
            return;
        }
        let entity_of = |id: u64| {
            let i = doc.entities.iter().position(|e| e.id == id)?;
            self.entities.get(i).copied()
        };
        let stale: Vec<automata_scene::Entity> = self
            .bone_posed
            .iter()
            .filter(|id| !poses.iter().any(|(p, _)| p == *id))
            .filter_map(|&id| entity_of(id))
            .collect();
        let posed: Vec<(automata_scene::Entity, &automata_assets::anim::Pose)> = poses
            .iter()
            .filter_map(|(id, pose)| Some((entity_of(*id)?, pose)))
            .collect();
        if stale.is_empty() && posed.is_empty() && self.bone_posed.is_empty() {
            return;
        }
        let world = self.scene.world_mut();
        for entity in stale {
            let clip = world
                .get::<&automata_scene::Animation>(entity)
                .map(|a| a.clip.clone())
                .unwrap_or_default();
            pose_model(world, entity, &clip, 0.0);
        }
        for (entity, pose) in posed {
            let palette = {
                let Ok(mut animator) = world.get::<&mut automata_scene::Animator>(entity) else {
                    continue;
                };
                animator.show_pose(pose);
                animator.palette()
            };
            if let Ok(mut renderer) = world.get::<&mut automata_scene::MeshRenderer>(entity) {
                renderer.joints = Some(palette);
            }
        }
        automata_scene::attach_to_bones(world);
        self.bone_posed = poses.iter().map(|(id, _)| *id).collect();
    }

    /// Where the bones the document's attached entities follow are in the
    /// edit-time world, by entity id (see [`Document::attach_frame`]).
    #[must_use]
    pub fn attach_frames(&self, doc: &Document) -> std::collections::HashMap<u64, glam::Mat4> {
        let world = self.scene.world();
        doc.entities
            .iter()
            .zip(&self.entities)
            .filter(|(e, _)| e.data.attach.is_some())
            .filter_map(|(e, &entity)| {
                let a = world.get::<&automata_scene::Attachment>(entity).ok()?;
                Some((e.id, automata_scene::bone_world(world, &a)))
            })
            .collect()
    }

    /// Live particles in the edit-time world.
    #[must_use]
    pub fn particle_count(&self) -> usize {
        self.scene
            .world()
            .query::<&automata_scene::ParticleState>()
            .iter()
            .map(automata_scene::ParticleState::len)
            .sum()
    }

    /// Forces the next render to rebuild the GPU world (call when the whole
    /// document is replaced, since a fresh document restarts its counter).
    pub fn invalidate(&mut self) {
        self.built_counter = None;
    }

    /// Renders the document into the internal RGBA8 buffer and returns it.
    ///
    /// `renderer` is the GPU renderer to draw with (the window's); `None`
    /// selects the software wireframe. `cam` is the editor's orbit camera and
    /// drives both paths, so dragging in the viewport moves the view.
    pub fn render(
        &mut self,
        renderer: Option<&mut Renderer>,
        doc: &Document,
        cam: ViewCamera,
        width: u32,
        height: u32,
    ) -> (&[u8], u32, u32) {
        let width = width.max(1);
        let height = height.max(1);
        match renderer {
            Some(renderer) => {
                // Rebuild the live world ONLY when the document changed.
                // Rebuilding every frame respawned the ECS world and
                // re-uploaded every mesh/material each frame.
                self.sync(renderer, doc);
                self.meshes = Self::draw_world(
                    renderer,
                    &mut self.target,
                    &mut self.frame,
                    self.scene.world(),
                    Some(cam.to_camera3d()),
                    (width, height),
                    Vec::new(),
                    None,
                    None,
                );
            }
            None => {
                self.meshes = 0;
                render_wireframe::render_into(doc, cam, width, height, &mut self.frame);
            }
        }
        (self.frame.as_slice(), width, height)
    }

    /// What Show Colliders draws over Play: the session's colliders when
    /// the editor or a script (`ctx.physics.debug`) shows them.
    fn play_colliders(&self, session: &PlaySession) -> Option<ColliderLines> {
        (self.show_colliders || session.script_debug).then(|| session.collider_lines())
    }

    /// Rebuilds the edited document's collider outlines when it changed.
    fn refresh_edit_colliders(&mut self, doc: &Document) {
        let counter = doc.change_counter();
        if self
            .edit_colliders
            .as_ref()
            .is_none_or(|(c, _)| *c != counter)
        {
            self.edit_colliders = Some((counter, PlaySession::edit_collider_lines(doc)));
        }
    }

    /// Renders a running play-mode simulation (its own live ECS world).
    ///
    /// When the scene has a camera, the frame is rendered through it (what
    /// the game will show); otherwise through the editor camera `cam`.
    /// Without a GPU renderer, the session's display document is drawn as a
    /// wireframe instead.
    pub fn render_play(
        &mut self,
        renderer: Option<&mut Renderer>,
        session: &mut PlaySession,
        cam: ViewCamera,
        width: u32,
        height: u32,
    ) -> (&[u8], u32, u32) {
        let width = width.max(1);
        let height = height.max(1);
        match renderer {
            Some(renderer) => {
                let editor_cam = session.scene_camera().is_none().then(|| cam.to_camera3d());
                let play_colliders = self.play_colliders(session);
                let root = session.doc.base_dir();
                let hud = self.hud_sprites(renderer, &root, &session.hud);
                let water = Some(Self::water_frame(session, editor_cam));
                let world = session.scene_mut().world_mut();
                // Uploads only visuals not yet materialized (first frame).
                automata_scene::materialize_visuals(world, renderer);
                automata_scene::load_particle_textures(world, renderer);
                // Videos (on meshes and full screen) go under the HUD.
                let mut overlay = session.present_videos(renderer, (width, height));
                overlay.extend(hud);
                self.meshes = Self::draw_world(
                    renderer,
                    &mut self.target,
                    &mut self.frame,
                    session.scene_mut().world(),
                    editor_cam,
                    (width, height),
                    overlay,
                    water,
                    play_colliders.as_ref(),
                );
            }
            None => {
                render_wireframe::render_into(&session.doc, cam, width, height, &mut self.frame);
            }
        }
        (self.frame.as_slice(), width, height)
    }

    /// Renders the document into the view's GPU texture without reading
    /// it back; [`Renderer::present_composited`] then shows it inside the
    /// UI ([`Self::scene_texture`]). Returns the number of meshes drawn.
    pub fn render_gpu(
        &mut self,
        renderer: &mut Renderer,
        doc: &Document,
        cam: ViewCamera,
        width: u32,
        height: u32,
    ) -> usize {
        self.sync(renderer, doc);
        if self.show_colliders {
            self.refresh_edit_colliders(doc);
        }
        self.meshes = Self::draw_scene(
            renderer,
            &mut self.target,
            self.scene.world(),
            Some(cam.to_camera3d()),
            (width.max(1), height.max(1)),
            Vec::new(),
            None,
            self.show_colliders
                .then(|| self.edit_colliders.as_ref().map(|(_, l)| l))
                .flatten(),
        );
        self.meshes
    }

    /// Bakes the light probe at `center`: renders the document's scene
    /// around it (six 90° faces) and gathers them into the coefficients a
    /// [`automata_scene::LightProbe`] carries.
    ///
    /// The world is built from `doc` first, so an edit made since the last
    /// frame is what gets baked: the probe measures the scene as it is, not
    /// as it was drawn.
    pub fn bake_probe(
        &mut self,
        renderer: &mut Renderer,
        doc: &Document,
        center: glam::Vec3,
        radius: f32,
    ) -> automata_renderer::LightProbe {
        self.sync(renderer, doc);
        let mut draw = DrawList::new();
        automata_scene::record_draw_list(self.scene.world(), &mut draw);
        // 32 texels a face: fine enough to see a room's windows, small
        // enough to bake while the editor waits (6 × 32² texels).
        renderer.bake_light_probe(&mut draw, center, radius, 32)
    }

    /// [`Self::render_play`] into the view's GPU texture, without reading
    /// it back (see [`Self::render_gpu`]).
    pub fn render_play_gpu(
        &mut self,
        renderer: &mut Renderer,
        session: &mut PlaySession,
        cam: ViewCamera,
        width: u32,
        height: u32,
    ) -> usize {
        let editor_cam = session.scene_camera().is_none().then(|| cam.to_camera3d());
        let play_colliders = self.play_colliders(session);
        let root = session.doc.base_dir();
        let hud = self.hud_sprites(renderer, &root, &session.hud);
        let water = Some(Self::water_frame(session, editor_cam));
        let world = session.scene_mut().world_mut();
        automata_scene::materialize_visuals(world, renderer);
        automata_scene::load_particle_textures(world, renderer);
        let size = (width.max(1), height.max(1));
        let mut overlay = session.present_videos(renderer, size);
        overlay.extend(hud);
        self.meshes = Self::draw_scene(
            renderer,
            &mut self.target,
            session.scene_mut().world(),
            editor_cam,
            size,
            overlay,
            water,
            play_colliders.as_ref(),
        );
        self.meshes
    }

    /// The texture the last [`Self::render_gpu`] / [`Self::render_play_gpu`]
    /// drew into.
    #[must_use]
    pub fn scene_texture(&self) -> Option<&RenderTarget> {
        self.target.as_ref().map(|(t, _)| t)
    }

    /// The water as Play draws it this frame: the physics clock and the
    /// ripples, which are simulated around the camera drawn through (the
    /// scene's own, or `editor_cam` when it has none).
    fn water_frame(
        session: &mut PlaySession,
        editor_cam: Option<automata_renderer::Camera3D>,
    ) -> WaterFrame {
        if let Some(camera) = editor_cam.or_else(|| session.scene_camera()) {
            session.set_ripple_view(camera.position, camera.target);
        }
        WaterFrame {
            time: session.water_time(),
            ripples: session.ripples(),
        }
    }

    /// Records `world`, renders it offscreen and reads the pixels back.
    /// `camera` overrides the scene's own camera when given. Returns the
    /// number of meshes drawn.
    fn draw_world(
        renderer: &mut Renderer,
        target: &mut Option<(RenderTarget, (u32, u32))>,
        frame: &mut Vec<u8>,
        world: &SceneWorld,
        camera: Option<automata_renderer::Camera3D>,
        size: (u32, u32),
        overlay: Vec<Sprite>,
        water: Option<WaterFrame>,
        colliders: Option<&ColliderLines>,
    ) -> usize {
        let meshes = Self::draw_scene(
            renderer, target, world, camera, size, overlay, water, colliders,
        );
        if let Some((texture, _)) = target.as_ref() {
            renderer.read_texture_rgba_into(texture, size, frame);
        }
        meshes
    }

    /// Records `world` and renders it into `target` (created or resized to
    /// `size`). Returns the number of meshes drawn.
    fn draw_scene(
        renderer: &mut Renderer,
        target: &mut Option<(RenderTarget, (u32, u32))>,
        world: &SceneWorld,
        camera: Option<automata_renderer::Camera3D>,
        size: (u32, u32),
        overlay: Vec<Sprite>,
        water: Option<WaterFrame>,
        colliders: Option<&ColliderLines>,
    ) -> usize {
        // Reuse the render target across frames (recreate on resize).
        if target.as_ref().map(|(_, s)| *s) != Some(size) {
            *target = Some((renderer.create_render_target(size), size));
        }
        let Some((texture, _)) = target.as_ref() else {
            return 0;
        };
        let mut draw = DrawList::new();
        draw.set_clear_color(wgpu_color(0.012, 0.012, 0.012, 1.0));
        automata_scene::record_draw_list(world, &mut draw);
        automata_physics::record_grass_pushers(world, &mut draw);
        // Play mode runs the waves on the physics clock, so what floats
        // rides exactly the waves that are drawn.
        if let Some(water) = water {
            draw.set_time(water.time);
            if let Some(ripples) = water.ripples {
                draw.set_ripples(ripples);
            }
        }
        // The editor's orbit camera overrides any scene camera so the
        // viewport is freely navigable regardless of scene contents.
        if let Some(camera) = camera {
            draw.set_camera_3d(camera);
            // Sprites and tilemaps lie on z = 0 in the editor's view too.
            draw.set_sprite_view(camera.view_proj(size));
        }
        // Script HUD sprites: screen pixels, drawn over the scene.
        for sprite in overlay {
            draw.screen_sprite(sprite);
        }
        // Show Colliders: outlines over the scene, under the HUD.
        if let Some(lines) = colliders {
            automata_physics::record_debug_lines(
                &mut draw,
                size,
                &renderer.white_texture(),
                &lines.world3d,
                &lines.world2d,
            );
        }
        renderer.render_offscreen(&draw, texture);
        draw.mesh_count()
    }
}

/// What Play hands the renderer about the water: the clock its waves run
/// on and the ripples on top.
struct WaterFrame {
    time: f32,
    ripples: Option<automata_renderer::RippleMap>,
}

fn wgpu_color(r: f64, g: f64, b: f64, a: f64) -> automata_renderer::Color {
    automata_renderer::Color { r, g, b, a }
}

/// A CPU wireframe fallback used when no GPU adapter is present.
///
/// It projects through the same [`crate::view::Projector`] the editor's
/// overlays and picking use, so the fallback lines up with selection boxes
/// and gizmos exactly.
pub mod render_wireframe {
    use glam::Vec3;

    use crate::doc::Document;
    use crate::ui::Rect;
    use crate::view::{self, Projector, ViewCamera};

    type Rgba = (u8, u8, u8, u8);

    /// Renders the document's meshes as wireframes onto an RGBA buffer,
    /// viewed from the editor orbit camera `view`.
    #[must_use]
    pub fn render(doc: &Document, view: ViewCamera, width: u32, height: u32) -> Vec<u8> {
        let mut px = Vec::new();
        render_into(doc, view, width, height, &mut px);
        px
    }

    /// Like [`render`], but reuses `px` (resized to `width*height*4`).
    pub fn render_into(doc: &Document, cam: ViewCamera, width: u32, height: u32, px: &mut Vec<u8>) {
        let (w, h) = (width as usize, height as usize);
        px.clear();
        px.resize(w * h * 4, 0);
        for chunk in px.chunks_exact_mut(4) {
            chunk.copy_from_slice(&[3, 3, 3, 255]);
        }
        let proj = Projector::new(&cam, Rect::new(0.0, 0.0, width as f32, height as f32));
        let mut canvas = Lines {
            px: px.as_mut_slice(),
            w,
            h,
            proj,
        };
        if !cam.two_d {
            canvas.grid(); // (the 2D view's grid is an overlay)
        }
        for entity in &doc.entities {
            if canvas.flat_2d(doc, entity) {
                continue;
            }
            let corners = entity
                .data
                .mesh_visual
                .as_ref()
                .and_then(|_| view::box_corners(&entity.data, doc.attach_frame(entity)));
            if let Some(corners) = corners {
                let col = entity
                    .data
                    .mesh_visual
                    .as_ref()
                    .map_or((232, 234, 240, 255), |m| {
                        let c = |i: usize| (m.color[i].clamp(0.0, 1.0) * 255.0) as u8;
                        (c(0), c(1), c(2), 255)
                    });
                for i in 0..8 {
                    for bit in [1usize, 2, 4] {
                        if i & bit == 0 {
                            canvas.edge(corners[i], corners[i | bit], col);
                        }
                    }
                }
            } else if let Some(t) = entity.data.transform {
                let c = Vec3::from(t.position);
                let col = (150, 156, 170, 255);
                for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                    canvas.edge(c - axis * 0.3, c + axis * 0.3, col);
                }
            }
        }
    }

    struct Lines<'a> {
        px: &'a mut [u8],
        w: usize,
        h: usize,
        proj: Projector,
    }

    impl Lines<'_> {
        fn set(&mut self, x: i32, y: i32, c: Rgba) {
            if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
                let i = ((y as usize) * self.w + x as usize) * 4;
                self.px[i..i + 4].copy_from_slice(&[c.0, c.1, c.2, c.3]);
            }
        }

        fn line(&mut self, a: (f32, f32), b: (f32, f32), c: Rgba) {
            // Reject absurdly long segments (points far behind the camera).
            let limit = 4.0 * (self.w + self.h) as f32;
            if a.0.abs().max(a.1.abs()).max(b.0.abs()).max(b.1.abs()) > limit {
                return;
            }
            let (mut x0, mut y0) = (a.0 as i32, a.1 as i32);
            let (x1, y1) = (b.0 as i32, b.1 as i32);
            let dx = (x1 - x0).abs();
            let dy = -(y1 - y0).abs();
            let sx = if x0 < x1 { 1 } else { -1 };
            let sy = if y0 < y1 { 1 } else { -1 };
            let mut err = dx + dy;
            loop {
                self.set(x0, y0, c);
                if x0 == x1 && y0 == y1 {
                    break;
                }
                let e2 = 2 * err;
                if e2 >= dy {
                    err += dy;
                    x0 += sx;
                }
                if e2 <= dx {
                    err += dx;
                    y0 += sy;
                }
            }
        }

        fn edge(&mut self, a: Vec3, b: Vec3, c: Rgba) {
            if let (Some(pa), Some(pb)) = (self.proj.project(a), self.proj.project(b)) {
                self.line(pa, pb, c);
            }
        }

        /// Sprites as their outline and tilemaps as their painted cells'
        /// (in their tint). Whether `entity` was one.
        fn flat_2d(&mut self, doc: &Document, entity: &crate::doc::EntityEntry) -> bool {
            let data = &entity.data;
            if data.sprite.is_none() && data.tilemap.is_none() {
                return false;
            }
            let Some(model) = doc.world_matrix(entity) else {
                return true;
            };
            let tint = |c: [f32; 4]| {
                let k = |i: usize| (c[i].clamp(0.0, 1.0) * 255.0) as u8;
                (k(0), k(1), k(2), 255)
            };
            let quad = |lines: &mut Self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgba| {
                let p = |x: f32, y: f32| model.transform_point3(Vec3::new(x, y, 0.0));
                let corners = [p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)];
                for i in 0..4 {
                    lines.edge(corners[i], corners[(i + 1) % 4], c);
                }
            };
            if let Some(sprite) = &data.sprite {
                let [w, h] = sprite.size;
                quad(
                    self,
                    -w / 2.0,
                    -h / 2.0,
                    w / 2.0,
                    h / 2.0,
                    tint(sprite.color),
                );
            }
            if let Some(map) = &data.tilemap {
                let s = map.tile_size;
                let c = tint(map.color);
                for y in 0..map.height.min(256) {
                    for x in 0..map.width.min(256) {
                        if map.get(i64::from(x), i64::from(y)) != 0 {
                            let (fx, fy) = (x as f32 * s, y as f32 * s);
                            quad(self, fx, fy, fx + s, fy + s, c);
                        }
                    }
                }
            }
            true
        }

        fn grid(&mut self) {
            let half = 10;
            let hf = half as f32;
            for i in -half..=half {
                let f = i as f32;
                let (ca, cb) = if i == 0 {
                    ((96, 148, 224, 255), (224, 96, 100, 255))
                } else {
                    ((44, 48, 58, 255), (44, 48, 58, 255))
                };
                self.edge(Vec3::new(f, 0.0, -hf), Vec3::new(f, 0.0, hf), ca);
                self.edge(Vec3::new(-hf, 0.0, f), Vec3::new(hf, 0.0, f), cb);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_animation_preview_wraps_loops_and_ends_one_shots() {
        use crate::ui::AnimPreview;
        let mut p = AnimPreview {
            id: 1,
            playing: true,
            time: 1.9,
        };
        let walk = automata_scene::Animation::new("Walk");
        step_preview(&mut p, &walk, 2.0, 0.05);
        step_preview(&mut p, &walk, 2.0, 0.05);
        step_preview(&mut p, &walk, 2.0, 0.05);
        assert!(p.playing && (p.time - 0.05).abs() < 1e-4, "wrapped: {p:?}");
        // A stalled frame moves at most 0.1 s.
        step_preview(&mut p, &walk, 2.0, 5.0);
        assert!((p.time - 0.15).abs() < 1e-4, "{p:?}");
        let once = automata_scene::Animation {
            looping: false,
            speed: 2.0,
            ..walk
        };
        p.time = 1.9;
        step_preview(&mut p, &once, 2.0, 0.1);
        assert!(!p.playing && (p.time - 2.0).abs() < 1e-6, "ends: {p:?}");
        // Paused, time stays put.
        step_preview(&mut p, &once, 2.0, 0.1);
        assert!((p.time - 2.0).abs() < 1e-6);
    }

    #[test]
    fn fallback_viewport_follows_the_orbit_camera() {
        let doc = Document::starter();
        let mut vp = ViewportRenderer::new();
        let a = vp
            .render(None, &doc, ViewCamera::default(), 320, 200)
            .0
            .to_vec();
        let turned = ViewCamera {
            yaw: 2.0,
            ..ViewCamera::default()
        };
        let b = vp.render(None, &doc, turned, 320, 200).0.to_vec();
        assert_eq!(a.len(), 320 * 200 * 4);
        assert_ne!(a, b, "orbiting must change the rendered view");
    }
}
