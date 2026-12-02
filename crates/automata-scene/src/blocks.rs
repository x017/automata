//! Blockout shapes: boxes, ramps, stairs, cylinders and arches that build
//! a level's layout quickly, with subtract blocks cutting doors and
//! windows through them.
//!
//! A [`Block`] is a small description (a shape and its size in metres).
//! [`bake_blocks`] turns each one into ordinary triangles once, when it's
//! first seen: a [`MeshVisual`] to draw (one part per face material) and a
//! [`BakedBlock`] the physics world builds a static collider from. Nothing
//! is recomputed while the game runs.

use std::sync::Arc;

use automata_renderer::{MeshData, Vertex};
use glam::{DMat4, DVec3, Mat4, Vec3};

use crate::csg::{self, CsgVertex, Polygon};
use crate::render::{MeshPart, MeshVisual, MeshVisualKind};
use crate::scene::SceneWorld;
use crate::transform::GlobalTransform;

/// The colour a block gets when its entity has no mesh of its own: a
/// light, neutral grey that shows shading well.
pub const BLOCK_COLOR: [f32; 4] = [0.72, 0.72, 0.74, 1.0];

/// The most sides a cylinder or arch curve may have.
pub const MAX_BLOCK_SIDES: u32 = 64;

/// The most steps a staircase may have.
pub const MAX_BLOCK_STEPS: u32 = 64;

/// The smallest a block may be along any axis, in metres.
pub const MIN_BLOCK_SIZE: f32 = 0.01;

/// A block's shape. Every shape fills the box of the block's `size`,
/// centred on the entity.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum BlockKind {
    /// A plain box.
    Box,
    /// A ramp: full height at the back (-Z), down to nothing at the front
    /// (+Z).
    Wedge,
    /// A staircase climbing from the front (+Z) to the back (-Z).
    Stairs {
        /// How many steps (1 to [`MAX_BLOCK_STEPS`]).
        steps: u32,
    },
    /// An upright cylinder (elliptical when the size's X and Z differ).
    Cylinder {
        /// Sides around (3 to [`MAX_BLOCK_SIDES`]).
        sides: u32,
    },
    /// A wall with a round-topped opening through it along Z.
    Arch {
        /// How thick the wall is beside and above the opening, in metres.
        thickness: f32,
        /// Sides of the full circle the curve is cut from (its top half
        /// is used); 4 to [`MAX_BLOCK_SIDES`].
        sides: u32,
    },
}

impl BlockKind {
    /// Every shape, with its default settings, in menu order.
    pub const ALL: [Self; 5] = [
        Self::Box,
        Self::Wedge,
        Self::Stairs { steps: 6 },
        Self::Cylinder { sides: 16 },
        Self::Arch {
            thickness: 0.5,
            sides: 16,
        },
    ];

    /// The shape's display name.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::Box => "Box",
            Self::Wedge => "Wedge",
            Self::Stairs { .. } => "Stairs",
            Self::Cylinder { .. } => "Cylinder",
            Self::Arch { .. } => "Arch",
        }
    }

    /// The shape named `name` (any case: "box", "wedge" or "ramp",
    /// "stairs", "cylinder", "arch"), with default settings.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.trim().to_ascii_lowercase();
        let name = if name == "ramp" { "wedge" } else { &name };
        Self::ALL
            .into_iter()
            .find(|k| k.label().eq_ignore_ascii_case(name))
    }

    /// The size a new block of this shape starts at, in metres.
    #[must_use]
    pub fn default_size(&self) -> Vec3 {
        match self {
            Self::Box | Self::Cylinder { .. } => Vec3::ONE,
            Self::Wedge => Vec3::new(2.0, 1.0, 3.0),
            Self::Stairs { .. } => Vec3::new(2.0, 1.5, 3.0),
            Self::Arch { .. } => Vec3::new(3.0, 3.0, 0.5),
        }
    }

    /// The same shape with its settings kept in range.
    #[must_use]
    pub fn clamped(self) -> Self {
        match self {
            Self::Stairs { steps } => Self::Stairs {
                steps: steps.clamp(1, MAX_BLOCK_STEPS),
            },
            Self::Cylinder { sides } => Self::Cylinder {
                sides: sides.clamp(3, MAX_BLOCK_SIDES),
            },
            Self::Arch { thickness, sides } => Self::Arch {
                thickness: if thickness.is_finite() {
                    thickness.max(MIN_BLOCK_SIZE)
                } else {
                    0.5
                },
                sides: sides.clamp(4, MAX_BLOCK_SIDES),
            },
            other => other,
        }
    }
}

/// One of a block's six sides. Each face of the built mesh belongs to the
/// side it faces most (a ramp's slope counts as its top; the faces a
/// subtract block cuts belong to the way they face too).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum BlockSide {
    /// Facing +X.
    Right,
    /// Facing -X.
    Left,
    /// Facing +Y.
    Top,
    /// Facing -Y.
    Bottom,
    /// Facing +Z.
    Front,
    /// Facing -Z.
    Back,
}

impl BlockSide {
    /// The six sides, in the order of [`Block::faces`].
    pub const ALL: [Self; 6] = [
        Self::Right,
        Self::Left,
        Self::Top,
        Self::Bottom,
        Self::Front,
        Self::Back,
    ];

    /// Where this side sits in [`Block::faces`].
    #[must_use]
    pub fn index(self) -> usize {
        self as usize
    }

    /// The side's display name.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Right => "Right",
            Self::Left => "Left",
            Self::Top => "Top",
            Self::Bottom => "Bottom",
            Self::Front => "Front",
            Self::Back => "Back",
        }
    }

    /// The side named `name` (any case).
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|s| s.label().eq_ignore_ascii_case(name.trim()))
    }

    /// The axis it faces along: 0 for X, 1 for Y, 2 for Z.
    #[must_use]
    pub fn axis(self) -> usize {
        self.index() / 2
    }

    /// `1.0` facing the positive way, `-1.0` the negative.
    #[must_use]
    pub fn sign(self) -> f32 {
        if self.index() % 2 == 0 {
            1.0
        } else {
            -1.0
        }
    }

    /// The unit vector it faces along.
    #[must_use]
    pub fn normal(self) -> Vec3 {
        let mut n = Vec3::ZERO;
        n[self.axis()] = self.sign();
        n
    }

    /// The side a face with normal `n` belongs to: the axis it points
    /// along most, Y winning ties (so 45° slopes are tops and bottoms),
    /// then Z.
    #[must_use]
    pub fn of_normal(n: Vec3) -> Self {
        let a = n.abs();
        let tie = 1e-4;
        let axis = if a.y + tie >= a.x.max(a.z) {
            1
        } else if a.z + tie >= a.x {
            2
        } else {
            0
        };
        Self::ALL[axis * 2 + usize::from(n[axis] < 0.0)]
    }
}

/// How one side of a block looks: its own material and texture placement.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct BlockFace {
    /// A material file (`.mat.ron`) for this side. Empty: the entity's own
    /// mesh material (or colour).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub material: String,
    /// Slides the texture along the side, in texture repeats.
    #[serde(skip_serializing_if = "is_zero2")]
    pub uv_offset: [f32; 2],
    /// Scales the texture on this side: 2 makes it twice as big.
    #[serde(skip_serializing_if = "is_one")]
    pub uv_scale: f32,
}

impl Default for BlockFace {
    fn default() -> Self {
        Self {
            material: String::new(),
            uv_offset: [0.0; 2],
            uv_scale: 1.0,
        }
    }
}

impl BlockFace {
    /// Whether nothing is changed from the default.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_zero2(v: &[f32; 2]) -> bool {
    v.iter().all(|c| *c == 0.0)
}

#[allow(clippy::trivially_copy_pass_by_ref, clippy::float_cmp)] // serde's signature
fn is_one(v: &f32) -> bool {
    *v == 1.0
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_true(v: &bool) -> bool {
    *v
}

fn yes() -> bool {
    true
}

fn one() -> f32 {
    1.0
}

fn faces_default(faces: &[BlockFace; 6]) -> bool {
    faces.iter().all(BlockFace::is_default)
}

/// A blockout shape: a box, ramp, staircase, cylinder or arch of `size`
/// metres, centred on its entity.
///
/// An entity with a Block shows it (with its own mesh's colour, surface
/// and material when it has a mesh, plain grey otherwise) and, unless
/// `collider` is off, collides as static scenery. A `subtract` block
/// shows nothing in the game: it cuts its shape out of the other blocks it
/// overlaps, for doors and windows.
///
/// Blocks are baked to plain triangles once, when first seen (see
/// [`bake_blocks`]); moving one later moves its baked mesh, and a cut
/// stays where it was made.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Block {
    /// The shape.
    pub kind: BlockKind,
    /// Width, height and depth in metres (the entity's scale multiplies
    /// it).
    pub size: Vec3,
    /// Cuts its shape out of the blocks it overlaps instead of adding
    /// one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub subtract: bool,
    /// Collides as static scenery (ignored for subtract blocks, and when
    /// the entity has its own collider).
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub collider: bool,
    /// Metres per texture repeat: 1 puts one copy of a material's texture
    /// on every metre, however big the block is.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub tile: f32,
    /// Places textures by where faces are in the world (so they line up
    /// across neighbouring blocks and don't stretch with the block's
    /// size or scale). Off: by where they are on the block.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub world_uv: bool,
    /// Each side's material and texture placement, in [`BlockSide::ALL`]
    /// order.
    #[serde(default, skip_serializing_if = "faces_default")]
    pub faces: [BlockFace; 6],
}

impl Default for Block {
    fn default() -> Self {
        Self::new(BlockKind::Box, Vec3::ONE)
    }
}

impl Block {
    /// A block of `kind` and `size` metres, colliding, with world-space
    /// textures one repeat per metre.
    #[must_use]
    pub fn new(kind: BlockKind, size: Vec3) -> Self {
        Self {
            kind,
            size,
            subtract: false,
            collider: true,
            tile: 1.0,
            world_uv: true,
            faces: Default::default(),
        }
    }

    /// A box of `size` metres.
    #[must_use]
    pub fn cube(size: Vec3) -> Self {
        Self::new(BlockKind::Box, size)
    }

    /// This block cutting instead of adding.
    #[must_use]
    pub fn subtracting(mut self) -> Self {
        self.subtract = true;
        self
    }

    /// This block with `face` on `side`.
    #[must_use]
    pub fn with_face(mut self, side: BlockSide, face: BlockFace) -> Self {
        self.faces[side.index()] = face;
        self
    }

    /// The size with every axis at least [`MIN_BLOCK_SIZE`].
    #[must_use]
    pub fn safe_size(&self) -> Vec3 {
        let s = self.size;
        let fix = |v: f32| {
            if v.is_finite() {
                v.abs().max(MIN_BLOCK_SIZE)
            } else {
                1.0
            }
        };
        Vec3::new(fix(s.x), fix(s.y), fix(s.z))
    }

    /// The block's outward-facing polygons in its own space, before any
    /// cuts.
    #[must_use]
    pub fn polygons(&self) -> Vec<Polygon> {
        let h = self.safe_size().as_dvec3() * 0.5;
        match self.kind.clamped() {
            BlockKind::Box => box_polygons(-h, h),
            BlockKind::Wedge => wedge_polygons(h),
            BlockKind::Stairs { steps } => stairs_polygons(h, steps),
            BlockKind::Cylinder { sides } => cylinder_polygons(h, sides, false),
            BlockKind::Arch { thickness, sides } => arch_polygons(h, f64::from(thickness), sides),
        }
    }

    /// Builds the block's mesh with `cutters` (each a subtract block and
    /// its transform into this block's space) cut out. `uv_frame` places
    /// world-space textures: the block's world transform.
    #[must_use]
    pub fn bake(&self, uv_frame: Mat4, cutters: &[(Mat4, &Block)]) -> BlockMesh {
        let mut polygons = self.polygons();
        for (to_local, cutter) in cutters {
            let cut = transform_polygons(cutter.polygons(), to_local.as_dmat4());
            polygons = csg::subtract(polygons, cut);
        }
        if !cutters.is_empty() || matches!(self.kind, BlockKind::Arch { .. }) {
            csg::weld_t_junctions(&mut polygons);
        }
        self.mesh_from(&polygons, uv_frame)
    }

    /// The triangles for `polygons`, grouped by material.
    fn mesh_from(&self, polygons: &[Polygon], uv_frame: Mat4) -> BlockMesh {
        let frame = if self.world_uv {
            uv_frame.as_dmat4()
        } else {
            DMat4::IDENTITY
        };
        let normal_frame = frame.inverse().transpose();
        let tile = if self.tile.is_finite() && self.tile > 1e-4 {
            f64::from(self.tile)
        } else {
            1.0
        };
        let mut groups: Vec<(String, MeshData)> = Vec::new();
        let mut points = Vec::new();
        let mut triangles = Vec::new();
        for polygon in polygons {
            let side = BlockSide::of_normal(polygon.plane.normal.as_vec3());
            let face = &self.faces[side.index()];
            let group = if let Some(i) = groups.iter().position(|(m, _)| *m == face.material) {
                i
            } else {
                groups.push((face.material.clone(), MeshData::new(Vec::new(), Vec::new())));
                groups.len() - 1
            };
            // Textures project along the axis the face points most in the
            // frame they're placed in.
            let world_n = normal_frame
                .transform_vector3(polygon.plane.normal)
                .normalize_or_zero();
            let axis_side = BlockSide::of_normal(world_n.as_vec3());
            let scale = tile * f64::from(face.uv_scale.abs().max(1e-4));
            let mesh = &mut groups[group].1;
            let base = u32::try_from(mesh.vertices.len()).unwrap_or(u32::MAX);
            let first_point = u32::try_from(points.len()).unwrap_or(u32::MAX);
            for v in &polygon.vertices {
                let w = frame.transform_point3(v.pos);
                let (u, t) = project_uv(axis_side, w);
                mesh.vertices.push(Vertex {
                    position: v.pos.as_vec3().to_array(),
                    normal: v.normal.normalize_or_zero().as_vec3().to_array(),
                    #[allow(clippy::cast_possible_truncation)] // texture coordinates
                    uv: [
                        (u / scale) as f32 + face.uv_offset[0],
                        (t / scale) as f32 + face.uv_offset[1],
                    ],
                });
                points.push(v.pos.as_vec3());
            }
            let n = u32::try_from(polygon.vertices.len()).unwrap_or(0);
            for i in 1..n.saturating_sub(1) {
                mesh.indices.extend([base, base + i, base + i + 1]);
                triangles.push([first_point, first_point + i, first_point + i + 1]);
            }
        }
        // The entity's own material draws first.
        groups.sort_by_key(|(m, _)| !m.is_empty());
        BlockMesh {
            groups,
            points,
            triangles,
        }
    }

    /// The box the block fills in its own space, as `(min, max)`.
    #[must_use]
    pub fn local_box(&self) -> (Vec3, Vec3) {
        let h = self.safe_size() * 0.5;
        (-h, h)
    }
}

/// Texture coordinates for world point `p` on a face pointing to `side`:
/// upright on walls, and seen from above on floors.
fn project_uv(side: BlockSide, p: DVec3) -> (f64, f64) {
    match side {
        BlockSide::Right => (-p.z, -p.y),
        BlockSide::Left => (p.z, -p.y),
        BlockSide::Front => (p.x, -p.y),
        BlockSide::Back => (-p.x, -p.y),
        BlockSide::Top => (p.x, p.z),
        BlockSide::Bottom => (p.x, -p.z),
    }
}

/// A baked block: its triangles by material, plus the same surface as one
/// list for collision.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BlockMesh {
    /// One mesh per material file, the entity's own material (`""`) first.
    pub groups: Vec<(String, MeshData)>,
    /// Every corner, in the block's space.
    pub points: Vec<Vec3>,
    /// Corner indices into `points`, counter-clockwise from outside.
    pub triangles: Vec<[u32; 3]>,
}

impl BlockMesh {
    /// All the groups as one mesh (for a block converted to a plain mesh
    /// that keeps a single material).
    #[must_use]
    pub fn merged(&self) -> MeshData {
        let mut out = MeshData::new(Vec::new(), Vec::new());
        for (_, mesh) in &self.groups {
            let base = u32::try_from(out.vertices.len()).unwrap_or(u32::MAX);
            out.vertices.extend_from_slice(&mesh.vertices);
            out.indices.extend(mesh.indices.iter().map(|i| i + base));
        }
        out
    }

    /// The mesh to draw with the entity's own material and the parts with
    /// their own: the inputs of a [`MeshVisual`].
    #[must_use]
    pub fn split(self) -> (MeshData, Vec<MeshPart>) {
        let mut main = MeshData::new(Vec::new(), Vec::new());
        let mut parts = Vec::new();
        for (material, data) in self.groups {
            if material.is_empty() {
                main = data;
            } else {
                parts.push(MeshPart { data, material });
            }
        }
        (main, parts)
    }
}

/// What [`bake_blocks`] leaves on a block's entity: the block it built
/// (so it isn't built again) and the triangles for its static collider.
#[derive(Debug, Clone, Default)]
pub struct BakedBlock {
    /// Collides as static scenery: the block wants a collider and has
    /// triangles.
    pub collider: bool,
    /// Every corner, in the entity's space.
    pub points: Arc<[Vec3]>,
    /// Corner indices into `points`.
    pub triangles: Arc<[[u32; 3]]>,
}

/// Bakes every block not baked yet (see [`Block`]): each added block gets
/// a [`MeshVisual`] of its shape with the subtract blocks overlapping it
/// cut out, and a [`BakedBlock`] for its collider. A new subtract block
/// also rebakes the blocks it overlaps. Returns how many blocks were
/// built. Cheap when there's nothing to do; runs from
/// [`crate::materialize_visuals`] and the physics sync, and after a scene
/// file loads.
pub fn bake_blocks(world: &mut SceneWorld) -> usize {
    let pending: Vec<hecs::Entity> = world
        .query::<hecs::Without<(hecs::Entity, &Block), &BakedBlock>>()
        .iter()
        .map(|(e, _)| e)
        .collect();
    if pending.is_empty() {
        return 0;
    }
    crate::transform::propagate_transforms(world);
    let matrix = |world: &SceneWorld, e: hecs::Entity| {
        world
            .get::<&GlobalTransform>(e)
            .map_or(Mat4::IDENTITY, |g| g.0)
    };
    // Every block, with its world box.
    let blocks: Vec<(hecs::Entity, Block, Mat4, (Vec3, Vec3))> = world
        .query::<(hecs::Entity, &Block)>()
        .iter()
        .map(|(e, b)| (e, b.clone()))
        .collect::<Vec<_>>()
        .into_iter()
        .map(|(e, b)| {
            let m = matrix(world, e);
            let bounds = world_box(&b, m);
            (e, b, m, bounds)
        })
        .collect();
    let mut todo: Vec<hecs::Entity> = pending.clone();
    // New cutters cut blocks that were already baked too.
    for (cutter, block, _, bounds) in &blocks {
        if block.subtract && pending.contains(cutter) {
            for (e, b, _, other) in &blocks {
                if !b.subtract && overlaps(*bounds, *other) && !todo.contains(e) {
                    todo.push(*e);
                }
            }
        }
    }
    let mut built = 0;
    for entity in todo {
        let Some((_, block, m, bounds)) = blocks.iter().find(|(e, ..)| *e == entity) else {
            continue;
        };
        if block.subtract {
            let _ = world.insert_one(entity, BakedBlock::default());
            continue;
        }
        let inverse = m.inverse();
        let cutters: Vec<(Mat4, &Block)> = blocks
            .iter()
            .filter(|(e, b, _, other)| *e != entity && b.subtract && overlaps(*bounds, *other))
            .map(|(_, b, cm, _)| (inverse * *cm, b))
            .collect();
        let baked = block.bake(*m, &cutters);
        let collider = BakedBlock {
            collider: block.collider && !baked.triangles.is_empty(),
            points: baked.points.clone().into(),
            triangles: baked.triangles.clone().into(),
        };
        let (data, parts) = baked.split();
        let visual = match world.get::<&MeshVisual>(entity) {
            Ok(old) => MeshVisual {
                kind: MeshVisualKind::Custom,
                data,
                parts,
                model: None,
                ..MeshVisual::clone(&old)
            },
            Err(_) => MeshVisual::custom(data, BLOCK_COLOR).with_parts(parts),
        };
        let _ = world.insert(entity, (visual, collider));
        // Drawn again from the new mesh.
        let _ = world.remove_one::<crate::render::MeshRenderer>(entity);
        built += 1;
    }
    built
}

/// The world-space box around a block placed by `m`.
fn world_box(block: &Block, m: Mat4) -> (Vec3, Vec3) {
    let (lo, hi) = block.local_box();
    let mut out = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    for i in 0..8 {
        let c = Vec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        );
        let w = m.transform_point3(c);
        out = (out.0.min(w), out.1.max(w));
    }
    out
}

fn overlaps(a: (Vec3, Vec3), b: (Vec3, Vec3)) -> bool {
    a.0.cmplt(b.1).all() && b.0.cmplt(a.1).all()
}

/// `polygons` moved by `m` (any affine transform, mirrors included).
fn transform_polygons(polygons: Vec<Polygon>, m: DMat4) -> Vec<Polygon> {
    let normal_m = m.inverse().transpose();
    let mirrored = m.determinant() < 0.0;
    polygons
        .into_iter()
        .filter_map(|p| {
            let mut vertices: Vec<CsgVertex> = p
                .vertices
                .iter()
                .map(|v| CsgVertex {
                    pos: m.transform_point3(v.pos),
                    normal: normal_m.transform_vector3(v.normal).normalize_or_zero(),
                })
                .collect();
            if mirrored {
                vertices.reverse();
            }
            Polygon::new(vertices)
        })
        .collect()
}

// --- Shapes. ---

/// A flat polygon through `points`, wound to face `outward`.
fn flat(points: &[DVec3], outward: DVec3) -> Option<Polygon> {
    let mut p = Polygon::new(
        points
            .iter()
            .map(|&pos| CsgVertex {
                pos,
                normal: DVec3::ZERO,
            })
            .collect(),
    )?;
    if p.plane.normal.dot(outward) < 0.0 {
        p.vertices.reverse();
        p.plane = Polygon::new(p.vertices.clone())?.plane;
    }
    for v in &mut p.vertices {
        v.normal = p.plane.normal;
    }
    Some(p)
}

/// The six faces of the box from `lo` to `hi`.
fn box_polygons(lo: DVec3, hi: DVec3) -> Vec<Polygon> {
    let c = |i: usize| {
        DVec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        )
    };
    let faces: [([usize; 4], DVec3); 6] = [
        ([1, 3, 7, 5], DVec3::X),
        ([0, 4, 6, 2], DVec3::NEG_X),
        ([2, 6, 7, 3], DVec3::Y),
        ([0, 1, 5, 4], DVec3::NEG_Y),
        ([4, 5, 7, 6], DVec3::Z),
        ([0, 2, 3, 1], DVec3::NEG_Z),
    ];
    faces
        .iter()
        .filter_map(|(idx, n)| flat(&idx.map(c), *n))
        .collect()
}

/// A ramp filling the box of half-size `h`: high at the back (-Z).
fn wedge_polygons(h: DVec3) -> Vec<Polygon> {
    let (x0, x1, y0, y1, z0, z1) = (-h.x, h.x, -h.y, h.y, -h.z, h.z);
    let p = DVec3::new;
    let slope = DVec3::new(0.0, h.z, h.y);
    [
        flat(
            &[p(x0, y0, z0), p(x1, y0, z0), p(x1, y0, z1), p(x0, y0, z1)],
            DVec3::NEG_Y,
        ),
        flat(
            &[p(x0, y0, z0), p(x0, y1, z0), p(x1, y1, z0), p(x1, y0, z0)],
            DVec3::NEG_Z,
        ),
        flat(
            &[p(x0, y0, z1), p(x1, y0, z1), p(x1, y1, z0), p(x0, y1, z0)],
            slope,
        ),
        flat(&[p(x0, y0, z0), p(x0, y0, z1), p(x0, y1, z0)], DVec3::NEG_X),
        flat(&[p(x1, y0, z0), p(x1, y1, z0), p(x1, y0, z1)], DVec3::X),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// A staircase of `steps` filling the box of half-size `h`, climbing
/// towards the back (-Z). Corners where faces meet are shared, so the
/// surface is closed (no cracks for the cuts or the renderer).
#[allow(clippy::many_single_char_names)] // geometry: points, sizes, counts
fn stairs_polygons(h: DVec3, steps: u32) -> Vec<Polygon> {
    let n = steps.max(1);
    let p = DVec3::new;
    let z = |i: u32| h.z - 2.0 * h.z * f64::from(i) / f64::from(n);
    // The top of step `i` (step 0 is the front one); `top(0)` is the floor.
    let top = |i: u32| -h.y + 2.0 * h.y * f64::from(i) / f64::from(n);
    let mut out = Vec::new();
    for i in 0..n {
        let (zf, zb) = (z(i), z(i + 1));
        let (below, y) = (top(i), top(i + 1));
        // Tread and riser.
        out.extend(flat(
            &[p(-h.x, y, zf), p(h.x, y, zf), p(h.x, y, zb), p(-h.x, y, zb)],
            DVec3::Y,
        ));
        out.extend(flat(
            &[
                p(-h.x, below, zf),
                p(h.x, below, zf),
                p(h.x, y, zf),
                p(-h.x, y, zf),
            ],
            DVec3::Z,
        ));
        // This step's column of each side wall, with the corner of the
        // step in front on its front edge.
        for (x, n) in [(h.x, DVec3::X), (-h.x, DVec3::NEG_X)] {
            let mut pts = vec![p(x, -h.y, zf), p(x, -h.y, zb), p(x, y, zb), p(x, y, zf)];
            if i > 0 {
                pts.push(p(x, below, zf));
            }
            out.extend(flat(&pts, n));
        }
    }
    out.extend(flat(
        &[
            p(-h.x, -h.y, -h.z),
            p(-h.x, h.y, -h.z),
            p(h.x, h.y, -h.z),
            p(h.x, -h.y, -h.z),
        ],
        DVec3::NEG_Z,
    ));
    // The floor, with every step's corner along both its long edges.
    let mut floor: Vec<DVec3> = (0..=n).map(|i| p(h.x, -h.y, z(i))).collect();
    floor.extend((0..=n).rev().map(|i| p(-h.x, -h.y, z(i))));
    out.extend(flat(&floor, DVec3::NEG_Y));
    out
}

/// An upright cylinder of `sides` filling the box of half-size `h`, or
/// one lying along Z (for arches) when `along_z`.
#[allow(clippy::many_single_char_names)] // geometry: points, sizes, counts
fn cylinder_polygons(h: DVec3, sides: u32, along_z: bool) -> Vec<Polygon> {
    let n = sides.max(3);
    // Build upright (axis Y, radii X and Z), then turn when asked.
    let (rx, ry, rz) = if along_z {
        (h.x, h.z, h.y)
    } else {
        (h.x, h.y, h.z)
    };
    let turn = |v: DVec3| {
        if along_z {
            DVec3::new(v.x, v.z, v.y)
        } else {
            v
        }
    };
    let ring: Vec<(DVec3, DVec3)> = (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * f64::from(i) / f64::from(n);
            let (s, c) = a.sin_cos();
            let pos = DVec3::new(rx * c, 0.0, rz * s);
            // The ellipse's outward normal.
            let normal = DVec3::new(c / rx, 0.0, s / rz).normalize_or_zero();
            (pos, normal)
        })
        .collect();
    let mut out = Vec::new();
    for i in 0..n as usize {
        let (a, na) = ring[i];
        let (b, nb) = ring[(i + 1) % n as usize];
        let up = DVec3::Y * ry;
        let corners = [(a - up, na), (b - up, nb), (b + up, nb), (a + up, na)];
        let outward = turn((na + nb) * 0.5);
        let mut vertices: Vec<CsgVertex> = corners
            .iter()
            .map(|(p, nrm)| CsgVertex {
                pos: turn(*p),
                normal: turn(*nrm),
            })
            .collect();
        if let Some(mut poly) = Polygon::new(vertices.clone()) {
            if poly.plane.normal.dot(outward) < 0.0 {
                vertices.reverse();
                poly = match Polygon::new(vertices) {
                    Some(p) => p,
                    None => continue,
                };
            }
            out.push(poly);
        }
    }
    for (y, n) in [(ry, DVec3::Y), (-ry, DVec3::NEG_Y)] {
        let cap: Vec<DVec3> = ring.iter().map(|(p, _)| turn(*p + DVec3::Y * y)).collect();
        out.extend(flat(&cap, turn(n)));
    }
    out
}

/// A wall filling the box of half-size `h` with a round-topped opening
/// through it along Z, `thickness` of wall beside and above it.
fn arch_polygons(h: DVec3, thickness: f64, sides: u32) -> Vec<Polygon> {
    let t = thickness.min(h.x * 0.95).min(h.y * 0.95);
    let r = (h.x - t).max(1e-3);
    // The curve's centre: `t` below the top, but never under the floor.
    let cy = (h.y - t - r).max(-h.y);
    let r = r.min(h.y - t - cy).max(1e-3);
    let wall = box_polygons(-h, h);
    let deep = h.z + 1.0;
    let doorway = box_polygons(DVec3::new(-r, -h.y - 1.0, -deep), DVec3::new(r, cy, deep));
    let curve = transform_polygons(
        cylinder_polygons(DVec3::new(r, r, deep), sides, true),
        DMat4::from_translation(DVec3::new(0.0, cy, 0.0)),
    );
    csg::subtract(csg::subtract(wall, doorway), curve)
}

#[cfg(test)]
#[allow(clippy::float_cmp, clippy::cast_possible_truncation)] // exact test values
mod tests {
    use super::*;
    use crate::scene::Scene;
    use crate::transform::Transform;

    /// The volume a closed mesh encloses.
    fn volume(mesh: &BlockMesh) -> f32 {
        mesh.triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| mesh.points[i as usize]);
                a.dot(b.cross(c)) / 6.0
            })
            .sum()
    }

    /// Every edge of a closed mesh is shared by exactly two triangles,
    /// running opposite ways (positions compared, since corners repeat).
    fn assert_closed(mesh: &BlockMesh) {
        use std::collections::HashMap;
        let key = |p: Vec3| (p * 1e4).round().to_array().map(|c| c as i64);
        let mut edges: HashMap<([i64; 3], [i64; 3]), i32> = HashMap::new();
        for t in &mesh.triangles {
            for k in 0..3 {
                let a = key(mesh.points[t[k] as usize]);
                let b = key(mesh.points[t[(k + 1) % 3] as usize]);
                *edges.entry((a, b)).or_default() += 1;
                *edges.entry((b, a)).or_default() -= 1;
            }
        }
        let open = edges.values().filter(|c| **c != 0).count();
        assert_eq!(open, 0, "{open} unmatched edge directions");
    }

    fn bake(block: &Block) -> BlockMesh {
        block.bake(Mat4::IDENTITY, &[])
    }

    #[test]
    fn every_shape_is_closed_and_fills_the_volume_it_should() {
        let size = Vec3::new(2.0, 1.0, 3.0);
        let cases: [(BlockKind, f32); 5] = [
            (BlockKind::Box, 6.0),
            (BlockKind::Wedge, 3.0),
            // Steps 1..=4 of 4: (1+2+3+4)/4 of a quarter of the box each.
            (BlockKind::Stairs { steps: 4 }, 6.0 * 10.0 / 16.0),
            (
                BlockKind::Cylinder { sides: 64 },
                std::f32::consts::PI * 1.0 * 1.5 * 1.0,
            ),
            (
                BlockKind::Arch {
                    thickness: 0.25,
                    sides: 32,
                },
                0.0,
            ),
        ];
        for (kind, expected) in cases {
            let mesh = bake(&Block::new(kind, size));
            assert_closed(&mesh);
            let v = volume(&mesh);
            if let BlockKind::Cylinder { .. } = kind {
                // A 64-gon holds a little less than the circle.
                assert!((v - expected).abs() < expected * 0.01, "{kind:?}: {v}");
            } else if let BlockKind::Arch { .. } = kind {
                assert!(v > 0.5 && v < 6.0, "{kind:?}: {v}");
            } else {
                assert!((v - expected).abs() < 1e-4, "{kind:?}: {v} vs {expected}");
            }
            // Everything stays inside the block's box.
            for p in &mesh.points {
                assert!(p.abs().cmple(size * 0.5 + 1e-4).all(), "{kind:?}: {p}");
            }
        }
    }

    #[test]
    fn an_arch_leaves_an_opening_you_can_see_through() {
        let arch = Block::new(
            BlockKind::Arch {
                thickness: 0.5,
                sides: 16,
            },
            Vec3::new(3.0, 3.0, 0.5),
        );
        let mesh = bake(&arch);
        // No triangle crosses the doorway's middle (x = 0, low down).
        let hit = mesh.triangles.iter().any(|t| {
            let [a, b, c] = t.map(|i| mesh.points[i as usize]);
            let lo = a.min(b).min(c);
            let hi = a.max(b).max(c);
            lo.x < 0.0 && hi.x > 0.0 && lo.y < -0.5 && hi.y > -1.0 && hi.z - lo.z > 0.4
        });
        assert!(!hit, "the doorway is blocked");
        // 3 x 3 x 0.5 less a 2 m wide opening, square below and round on
        // top (centre 0.5 below the top... r = 1).
        let opening = 2.0 * 1.5 + std::f32::consts::PI * 0.5;
        assert!((volume(&mesh) - (4.5 - opening * 0.5)).abs() < 0.05);
    }

    #[test]
    fn a_subtract_block_cuts_a_door_and_its_sides_face_the_right_way() {
        let wall = Block::cube(Vec3::new(4.0, 3.0, 0.5));
        let door = Block::cube(Vec3::new(1.0, 2.0, 1.0)).subtracting();
        // The door sits 0.5 m down (its bottom below the wall's).
        let place = Mat4::from_translation(Vec3::new(0.0, -0.75, 0.0));
        let mesh = wall.bake(Mat4::IDENTITY, &[(place, &door)]);
        assert_closed(&mesh);
        assert!((volume(&mesh) - (6.0 - 1.0 * 1.75 * 0.5)).abs() < 1e-4);
        // The door's lintel faces down into the doorway.
        let lintel = mesh.triangles.iter().any(|t| {
            let [a, b, c] = t.map(|i| mesh.points[i as usize]);
            let n = (b - a).cross(c - a).normalize();
            (a.y - 0.25).abs() < 1e-4 && n.y < -0.99
        });
        assert!(lintel);
    }

    #[test]
    fn world_uvs_tile_one_repeat_per_metre_and_line_up_across_blocks() {
        let block = Block::cube(Vec3::new(4.0, 1.0, 1.0));
        let at = |x: f32| {
            let m = Mat4::from_translation(Vec3::new(x, 0.0, 0.0));
            let mesh = block.bake(m, &[]);
            let front = &mesh.groups[0].1;
            front
                .vertices
                .iter()
                .filter(|v| v.normal == [0.0, 0.0, 1.0])
                .map(|v| (v.position[0] + x, v.uv[0]))
                .collect::<Vec<_>>()
        };
        for x in [0.0, 4.0, 13.5] {
            for (world_x, u) in at(x) {
                assert!((u - world_x).abs() < 1e-4, "u {u} at x {world_x}");
            }
        }
        // Halving the tile doubles the repeats; object mode ignores the
        // placement.
        let fine = Block {
            tile: 0.5,
            world_uv: false,
            ..block.clone()
        };
        let mesh = fine.bake(Mat4::from_translation(Vec3::X * 7.0), &[]);
        let us: Vec<f32> = mesh.groups[0]
            .1
            .vertices
            .iter()
            .filter(|v| v.normal == [0.0, 0.0, 1.0])
            .map(|v| v.uv[0])
            .collect();
        let span = us.iter().copied().fold(f32::MIN, f32::max)
            - us.iter().copied().fold(f32::MAX, f32::min);
        assert!((span - 8.0).abs() < 1e-4);
    }

    #[test]
    fn face_materials_split_the_mesh_and_offset_the_texture() {
        let block = Block::cube(Vec3::ONE)
            .with_face(
                BlockSide::Top,
                BlockFace {
                    material: "grass.mat.ron".into(),
                    uv_offset: [0.25, 0.0],
                    uv_scale: 1.0,
                },
            )
            .with_face(
                BlockSide::Front,
                BlockFace {
                    material: "brick.mat.ron".into(),
                    ..BlockFace::default()
                },
            );
        let mesh = bake(&block);
        let names: Vec<&str> = mesh.groups.iter().map(|(m, _)| m.as_str()).collect();
        assert_eq!(names, ["", "grass.mat.ron", "brick.mat.ron"]);
        assert_eq!(mesh.groups[0].1.indices.len(), 4 * 6);
        let top = &mesh.groups[1].1;
        assert!(top.vertices.iter().all(|v| v.normal == [0.0, 1.0, 0.0]));
        let us: Vec<f32> = top.vertices.iter().map(|v| v.uv[0]).collect();
        assert!(us.iter().any(|u| (u - (-0.25)).abs() < 1e-5));
        assert!(us.iter().any(|u| (u - 0.75).abs() < 1e-5));
        assert_eq!(mesh.merged().indices.len(), 36);
        let (main, parts) = mesh.split();
        assert_eq!(main.indices.len(), 24);
        assert_eq!(parts.len(), 2);
    }

    #[test]
    fn sides_follow_the_way_faces_point() {
        assert_eq!(
            BlockSide::of_normal(Vec3::new(0.0, 0.7, 0.7)),
            BlockSide::Top
        );
        assert_eq!(
            BlockSide::of_normal(Vec3::new(0.6, -0.1, -0.8)),
            BlockSide::Back
        );
        assert_eq!(BlockSide::of_normal(Vec3::NEG_X), BlockSide::Left);
        for side in BlockSide::ALL {
            assert_eq!(BlockSide::of_normal(side.normal()), side);
            assert_eq!(BlockSide::from_name(side.label()), Some(side));
        }
        assert_eq!(BlockKind::from_name("Ramp"), Some(BlockKind::Wedge));
        assert_eq!(
            BlockKind::from_name("stairs"),
            Some(BlockKind::Stairs { steps: 6 })
        );
        assert_eq!(BlockKind::from_name("dome"), None);
    }

    #[test]
    fn baking_a_world_draws_blocks_once_and_cuts_with_subtract_blocks() {
        let mut scene = Scene::new();
        let world = scene.world_mut();
        let wall = world.spawn((
            Block::cube(Vec3::new(4.0, 3.0, 0.5)),
            Transform::from_position(Vec3::new(0.0, 1.5, 0.0)),
            MeshVisual::cube(1.0, [1.0, 0.0, 0.0, 1.0]).with_material("stone.mat.ron"),
        ));
        let plain = world.spawn((
            Block::new(BlockKind::Wedge, Vec3::ONE),
            Transform::from_position(Vec3::new(20.0, 0.0, 0.0)),
        ));
        assert_eq!(bake_blocks(world), 2);
        assert_eq!(bake_blocks(world), 0, "baked once");
        {
            let visual = world.get::<&MeshVisual>(wall).unwrap();
            assert_eq!(visual.kind, MeshVisualKind::Custom);
            assert_eq!(visual.color, [1.0, 0.0, 0.0, 1.0], "keeps its look");
            assert_eq!(visual.material, "stone.mat.ron");
            assert_eq!(visual.data.indices.len(), 36);
            let grey = world.get::<&MeshVisual>(plain).unwrap();
            assert_eq!(grey.color, BLOCK_COLOR);
            assert!(world.get::<&BakedBlock>(plain).unwrap().collider);
        }
        // A door added later cuts the wall it overlaps (and not the ramp).
        let door = world.spawn((
            Block::cube(Vec3::new(1.0, 2.0, 2.0)).subtracting(),
            Transform::from_position(Vec3::new(0.0, 1.0, 0.0)),
        ));
        assert_eq!(bake_blocks(world), 1);
        let cut = world.get::<&MeshVisual>(wall).unwrap();
        assert!(cut.data.indices.len() > 36);
        assert!(
            world.get::<&MeshVisual>(door).is_err(),
            "cutters don't draw"
        );
        assert!(!world.get::<&BakedBlock>(door).unwrap().collider);
    }

    #[test]
    fn blocks_round_trip_through_ron_and_leave_defaults_out() {
        let block = Block::new(BlockKind::Stairs { steps: 8 }, Vec3::new(2.0, 2.0, 4.0));
        let text = ron::to_string(&block).unwrap();
        assert!(
            !text.contains("collider") && !text.contains("faces"),
            "{text}"
        );
        assert_eq!(ron::from_str::<Block>(&text).unwrap(), block);
        let fancy = Block {
            subtract: true,
            tile: 2.0,
            ..block
        }
        .with_face(
            BlockSide::Back,
            BlockFace {
                material: "a.mat.ron".into(),
                ..BlockFace::default()
            },
        );
        let text = ron::to_string(&fancy).unwrap();
        assert_eq!(ron::from_str::<Block>(&text).unwrap(), fancy);
    }
}
