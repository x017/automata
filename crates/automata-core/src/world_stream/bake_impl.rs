//! Far stand-ins: a cheap mesh per cell, baked from the cell itself, shown
//! while the cell isn't loaded so the skyline is always there.
//!
//! A stand-in is the cell's terrain on a coarse grid (coloured by its
//! paint: each layer's colour times its texture's average) plus its meshes simplified by vertex clustering: every vertex
//! snaps to a grid a 48th of a cell wide and triangles that collapse are
//! dropped, so buildings, cliffs and big rocks keep their shape and small
//! props vanish. Models use their simplest level of detail; textured ones
//! take the texture's average colour. Meshes with a draw distance (props
//! meant to vanish anyway) and hidden ones are left out.
//!
//! It's written next to the cell as `<x>_<z>.far.obj` with a `.far.mtl`
//! of flat colours, which the engine loads like any model.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names
)]

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use automata_scene::{
    GlobalTransform, Hidden, MeshVisual, MeshVisualKind, SceneWorld, Terrain, TERRAIN_LAYERS,
};
use glam::{IVec3, Mat4, Vec3};

use crate::scene_file::SceneFile;

use super::{Cell, WorldFile};

/// Most grid samples a side the far terrain keeps.
const TERRAIN_SAMPLES: u32 = 33;
/// Cell widths per clustering grid step.
const CLUSTERS_PER_CELL: f32 = 48.0;

/// A baked stand-in: triangles (world space) grouped by flat colour.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FarMesh {
    /// Each colour's triangles.
    pub groups: Vec<([f32; 3], Vec<[Vec3; 3]>)>,
}

impl FarMesh {
    /// Triangles in all.
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        self.groups.iter().map(|(_, t)| t.len()).sum()
    }

    /// The mesh as an OBJ file naming `mtl` (its material file's name),
    /// and that material file: `(obj, mtl)`.
    #[must_use]
    pub fn to_obj(&self, mtl: &str) -> (String, String) {
        let mut obj = format!("# Far stand-in baked by AUTOMATA\nmtllib {mtl}\n");
        let mut lib = String::from("# Far stand-in colours\n");
        let mut base = 1usize;
        for (i, (colour, tris)) in self.groups.iter().enumerate() {
            let _ = writeln!(
                lib,
                "newmtl c{i}\nKd {} {} {}",
                colour[0], colour[1], colour[2]
            );
            let _ = writeln!(obj, "usemtl c{i}");
            // Shared corners once each.
            let mut index: HashMap<[u32; 3], usize> = HashMap::new();
            let mut verts: Vec<Vec3> = Vec::new();
            let mut faces: Vec<[usize; 3]> = Vec::with_capacity(tris.len());
            for tri in tris {
                let mut f = [0; 3];
                for (k, v) in tri.iter().enumerate() {
                    let key = v.to_array().map(f32::to_bits);
                    f[k] = *index.entry(key).or_insert_with(|| {
                        verts.push(*v);
                        verts.len() - 1
                    });
                }
                faces.push(f);
            }
            for v in &verts {
                let _ = writeln!(obj, "v {} {} {}", v.x, v.y, v.z);
            }
            for f in &faces {
                let _ = writeln!(obj, "f {} {} {}", f[0] + base, f[1] + base, f[2] + base);
            }
            base += verts.len();
        }
        (obj, lib)
    }
}

/// What [`bake_world`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BakeReport {
    /// Stand-ins written (their `.far.obj` paths, relative to the asset
    /// root).
    pub written: Vec<String>,
    /// Cells whose stand-in was already newer than the cell.
    pub up_to_date: usize,
    /// Cells that couldn't be baked, and why.
    pub problems: Vec<String>,
}

/// Bakes the stand-in for one cell of the world file at `world_path`.
///
/// # Errors
/// The cell can't be read.
pub fn bake_cell(file: &WorldFile, world_path: &str, cell: Cell) -> Result<FarMesh, String> {
    let path = file.cell_scene(world_path, cell);
    let full = automata_assets::resolve(&path);
    let text = std::fs::read_to_string(&full)
        .map_err(|e| format!("can't read cell {}: {e}", full.display()))?;
    let mut scene = SceneFile::from_ron(&text).map_err(|e| format!("{path}: {e}"))?;
    let root = automata_assets::root()
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default();
    let _ = scene.resolve_prefabs(&root);
    let mut world = SceneWorld::new();
    scene.apply_to_world(&mut world);
    Ok(bake_world_contents(
        &world,
        file.cell_size / CLUSTERS_PER_CELL,
    ))
}

/// Bakes every cell's stand-in that's missing or older than its cell
/// (all of them with `force`), writing `.far.obj` and `.far.mtl` files.
///
/// # Errors
/// The world file can't be read.
pub fn bake_world(world_path: &str, force: bool) -> Result<BakeReport, String> {
    let file = WorldFile::load(world_path)?;
    let mut report = BakeReport::default();
    for &cell in &file.cells {
        let scene = automata_assets::resolve(&file.cell_scene(world_path, cell));
        let far_rel = file.far_mesh(world_path, cell);
        let far = automata_assets::resolve(&far_rel);
        let modified = |p: &std::path::Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        if !force {
            if let (Some(s), Some(f)) = (modified(&scene), modified(&far)) {
                if f >= s {
                    report.up_to_date += 1;
                    continue;
                }
            }
        }
        match bake_cell(&file, world_path, cell) {
            Ok(mesh) => {
                let mtl = far.with_extension("mtl");
                let mtl_name = mtl
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("far.mtl")
                    .to_string();
                let (obj, lib) = mesh.to_obj(&mtl_name);
                let written = std::fs::write(&mtl, lib).and_then(|()| std::fs::write(&far, obj));
                match written {
                    Ok(()) => report.written.push(far_rel),
                    Err(e) => report.problems.push(format!("{}: {e}", far.display())),
                }
            }
            Err(e) => report.problems.push(e),
        }
    }
    Ok(report)
}

/// The stand-in for everything in `world`, clustered on a `grid`-metre
/// grid.
fn bake_world_contents(world: &SceneWorld, grid: f32) -> FarMesh {
    let mut groups: BTreeMap<[u8; 3], Vec<[Vec3; 3]>> = BTreeMap::new();
    for (e, terrain, g) in
        &mut world.query::<(automata_scene::Entity, &Terrain, &GlobalTransform)>()
    {
        if world.get::<&Hidden>(e).is_err() {
            add_terrain(&mut groups, terrain, g.0);
        }
    }
    for (e, visual, g) in
        &mut world.query::<(automata_scene::Entity, &MeshVisual, &GlobalTransform)>()
    {
        if world.get::<&Hidden>(e).is_ok() || visual.draw_distance > 0.0 {
            continue;
        }
        add_visual(&mut groups, visual, g.0, grid);
    }
    FarMesh {
        groups: groups
            .into_iter()
            .filter(|(_, t)| !t.is_empty())
            .map(|(k, t)| (k.map(|c| f32::from(c) / 255.0), t))
            .collect(),
    }
}

/// A colour as a group key (rounded to a few levels a channel, so similar
/// colours share a material).
fn colour_key(c: [f32; 3]) -> [u8; 3] {
    c.map(|v| {
        let level = (v.clamp(0.0, 1.0) * 15.0).round();
        (level * 17.0) as u8
    })
}

fn add_terrain(groups: &mut BTreeMap<[u8; 3], Vec<[Vec3; 3]>>, terrain: &Terrain, m: Mat4) {
    let r = terrain.resolution();
    let stride = (r - 1).div_ceil(TERRAIN_SAMPLES - 1).max(1);
    let mut picks: Vec<u32> = (0..r).step_by(stride as usize).collect();
    if picks.last() != Some(&(r - 1)) {
        picks.push(r - 1);
    }
    // Each layer's colour as it looks from afar: its colour times its
    // texture's average.
    let layers: Vec<[f32; 3]> = terrain
        .layers
        .iter()
        .take(TERRAIN_LAYERS)
        .map(|layer| {
            let texture = if layer.texture.is_empty() {
                [1.0; 3]
            } else {
                automata_assets::load_image_file(&layer.texture)
                    .map_or([1.0; 3], |t| average_colour(&t))
            };
            [0, 1, 2].map(|k| layer.color[k] * texture[k])
        })
        .collect();
    let (half, step) = (terrain.size * 0.5, terrain.spacing());
    let local = |i: u32, j: u32| {
        let (x, z) = (-half + i as f32 * step, -half + j as f32 * step);
        Vec3::new(x, terrain.sample(i64::from(i), i64::from(j)), z)
    };
    for jj in picks.windows(2) {
        for ii in picks.windows(2) {
            let (i0, i1, j0, j1) = (ii[0], ii[1], jj[0], jj[1]);
            let (a, b, c, d) = (local(i0, j0), local(i0, j1), local(i1, j1), local(i1, j0));
            let centre = (a + c) * 0.5;
            let w = terrain.weights_at(centre.x, centre.z);
            let mut colour = [0.0f32; 3];
            for (layer, weight) in layers.iter().zip(w) {
                for k in 0..3 {
                    colour[k] += layer[k] * weight;
                }
            }
            let tris = groups.entry(colour_key(colour)).or_default();
            let p = |v: Vec3| m.transform_point3(v);
            // The same split as the terrain's own triangles.
            tris.push([p(a), p(b), p(c)]);
            tris.push([p(a), p(c), p(d)]);
        }
    }
}

fn add_visual(
    groups: &mut BTreeMap<[u8; 3], Vec<[Vec3; 3]>>,
    visual: &MeshVisual,
    m: Mat4,
    grid: f32,
) {
    let tint = [visual.color[0], visual.color[1], visual.color[2]];
    let mut meshes: Vec<(&automata_renderer::MeshData, [f32; 3])> = Vec::new();
    let model = match &visual.kind {
        MeshVisualKind::Model { path } => automata_assets::load(path).ok(),
        _ => None,
    };
    if let Some(model) = &model {
        for part in &model.parts {
            // The simplest level of detail the file has.
            let mesh = part.lods.last().unwrap_or(&part.mesh);
            let texture = part
                .texture
                .as_ref()
                .map_or([1.0; 3], |t| average_colour(t));
            let c = [
                part.color[0] * texture[0] * tint[0],
                part.color[1] * texture[1] * tint[1],
                part.color[2] * texture[2] * tint[2],
            ];
            meshes.push((mesh, c));
        }
    } else if !matches!(visual.kind, MeshVisualKind::Model { .. }) {
        meshes.push((&visual.data, tint));
        for part in &visual.parts {
            meshes.push((&part.data, tint));
        }
    }
    for (mesh, colour) in meshes {
        let world: Vec<Vec3> = mesh
            .vertices
            .iter()
            .map(|v| m.transform_point3(Vec3::from(v.position)))
            .collect();
        let tris = cluster(&world, &mesh.indices, grid);
        groups.entry(colour_key(colour)).or_default().extend(tris);
    }
}

/// Vertex clustering: snaps vertices to a `grid`-metre grid (each grid
/// cell's vertices merge at their average) and keeps the triangles that
/// still have three corners, once each.
fn cluster(vertices: &[Vec3], indices: &[u32], grid: f32) -> Vec<[Vec3; 3]> {
    let key = |v: Vec3| (v / grid).floor().as_ivec3();
    let mut sums: HashMap<IVec3, (Vec3, f32)> = HashMap::new();
    for v in vertices {
        let s = sums.entry(key(*v)).or_insert((Vec3::ZERO, 0.0));
        s.0 += *v;
        s.1 += 1.0;
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for tri in indices.chunks_exact(3) {
        let Some(k) = tri
            .iter()
            .map(|&i| vertices.get(i as usize).map(|v| key(*v)))
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        if k[0] == k[1] || k[1] == k[2] || k[0] == k[2] {
            continue;
        }
        // Once per set of corners, whichever way round.
        let mut sorted = [k[0], k[1], k[2]];
        sorted.sort_by_key(|v| (v.x, v.y, v.z));
        if !seen.insert((sorted, winding(k[0], k[1], k[2]))) {
            continue;
        }
        let at = |k: IVec3| {
            let (sum, n) = sums[&k];
            sum / n
        };
        out.push([at(k[0]), at(k[1]), at(k[2])]);
    }
    out
}

/// Which way round three grid keys go (so a two-sided wall keeps both
/// faces).
fn winding(a: IVec3, b: IVec3, c: IVec3) -> bool {
    let n = (b - a).cross(c - a);
    (n.x, n.y, n.z) > (0, 0, 0)
}

/// A texture's average colour (linear), sampled on a grid.
fn average_colour(image: &automata_assets::Image) -> [f32; 3] {
    let (w, h) = (image.width.max(1), image.height.max(1));
    let step = (w.max(h) / 64).max(1);
    let mut sum = [0.0f32; 3];
    let mut n = 0.0f32;
    for y in (0..h).step_by(step as usize) {
        for x in (0..w).step_by(step as usize) {
            let i = ((y * w + x) * 4) as usize;
            if let Some(px) = image.rgba.get(i..i + 3) {
                for k in 0..3 {
                    let s = f32::from(px[k]) / 255.0;
                    sum[k] += s.powf(2.2);
                }
                n += 1.0;
            }
        }
    }
    if n == 0.0 {
        return [1.0; 3];
    }
    sum.map(|s| s / n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use automata_renderer::MeshData;

    #[test]
    fn clustering_keeps_big_shapes_and_drops_small_ones() {
        // A 10 m box keeps its 12 triangles on a 2 m grid; a 0.5 m one
        // collapses to nothing.
        let big = MeshData::cube(10.0);
        let pts: Vec<Vec3> = big
            .vertices
            .iter()
            .map(|v| Vec3::from(v.position))
            .collect();
        assert_eq!(cluster(&pts, &big.indices, 2.0).len(), 12);
        let small = MeshData::cube(0.5);
        let pts: Vec<Vec3> = small
            .vertices
            .iter()
            .map(|v| Vec3::from(v.position) + Vec3::splat(0.75))
            .collect();
        assert_eq!(cluster(&pts, &small.indices, 2.0).len(), 0);
    }

    #[test]
    fn far_terrain_takes_its_layers_texture_colours() {
        // A plain red texture on a white layer: the far ground is red, not
        // the layer's white.
        let dir = std::env::temp_dir().join(format!("automata-far-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("red.png");
        image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255]))
            .save(&png)
            .unwrap();
        let mut terrain = Terrain::new(16.0, 9);
        terrain.layers[0] = automata_scene::TerrainLayer {
            color: [1.0, 1.0, 1.0],
            texture: png.to_string_lossy().into_owned(),
            tile: 4.0,
        };
        let mut world = SceneWorld::new();
        world.spawn((GlobalTransform(Mat4::IDENTITY), terrain));
        let far = bake_world_contents(&world, 1.0);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(far.groups.len(), 1, "{:?}", far.groups);
        let c = far.groups[0].0;
        assert!(c[0] > 0.99 && c[1] < 0.01 && c[2] < 0.01, "{c:?}");
    }

    #[test]
    fn a_cell_bakes_its_terrain_and_meshes_into_flat_colour_groups() {
        let mut world = SceneWorld::new();
        let mut terrain = Terrain::new(64.0, 65);
        terrain.set_heights_with(|x, _| x * 0.1);
        world.spawn((
            automata_scene::Transform::from_position(Vec3::new(32.0, 0.0, 32.0)),
            GlobalTransform(Mat4::from_translation(Vec3::new(32.0, 0.0, 32.0))),
            terrain,
        ));
        world.spawn((
            GlobalTransform(Mat4::from_translation(Vec3::new(10.0, 5.0, 10.0))),
            MeshVisual::cube(8.0, [1.0, 0.0, 0.0, 1.0]),
        ));
        // A prop meant to vanish, and a hidden one: left out.
        world.spawn((
            GlobalTransform(Mat4::IDENTITY),
            MeshVisual::cube(8.0, [0.0, 0.0, 1.0, 1.0]).with_draw_distance(40.0),
        ));
        world.spawn((
            GlobalTransform(Mat4::IDENTITY),
            MeshVisual::cube(8.0, [0.0, 1.0, 0.0, 1.0]),
            Hidden,
        ));
        let far = bake_world_contents(&world, 64.0 / CLUSTERS_PER_CELL);
        // The terrain on a 32 × 32 grid (two triangles a square), plus the cube.
        assert_eq!(far.triangle_count(), 32 * 32 * 2 + 12);
        assert!(far
            .groups
            .iter()
            .any(|(c, t)| c[0] > 0.99 && c[1] + c[2] < 0.01 && t.len() == 12));
        assert!(!far
            .groups
            .iter()
            .any(|(c, _)| c[2] > 0.9 || c[1] > 0.9 && c[0] < 0.1));
        // Terrain corners land where the terrain is, in world space.
        let (min, max) = far
            .groups
            .iter()
            .flat_map(|(_, t)| t.iter().flatten())
            .fold(
                (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
                |(a, b), v| (a.min(*v), b.max(*v)),
            );
        assert!((min.x - 0.0).abs() < 1e-3 && (max.x - 64.0).abs() < 1e-3);
        assert!((min.y + 3.2).abs() < 1e-3);
        let (obj, mtl) = far.to_obj("0_0.far.mtl");
        assert!(obj.starts_with("# Far stand-in") && obj.contains("mtllib 0_0.far.mtl"));
        assert_eq!(mtl.matches("newmtl").count(), far.groups.len());
        let faces = obj.lines().filter(|l| l.starts_with("f ")).count();
        assert_eq!(faces, far.triangle_count());
    }
}
