//! World streaming end to end: a strip of cells on disk, walked along.
//! Cells load ahead and unload behind, terrains join at the seams, what
//! the player changed comes back when they return (and through a save),
//! and far cells show baked stand-ins.
//!
//! Its own test binary: the asset root is process-wide.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use automata_core::scene_file::{
    AttributeValue, EntityData, MeshVisualData, PrimitiveData, SceneFile, TransformData,
};
use automata_core::world_stream::{bake, CellMember, FarStandIn, Streaming, WorldFile};
use automata_core::WorldStreamer;
use automata_scene::{Entity, GlobalTransform, Name, SceneWorld, Terrain, TerrainSide, Transform};
use glam::{Mat4, Vec3};

const CELL: f32 = 32.0;
const CELLS: i32 = 8;

fn folder() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("automata-world-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("land")).unwrap();
    dir
}

/// Cell `x`'s terrain: a slope with a different height in each cell (so
/// seams don't match until they're stitched).
fn terrain_for(x: i32) -> Terrain {
    let mut t = Terrain::new(CELL, 17);
    let lift = x as f32 * 1.5;
    t.set_heights_with(|u, v| lift + u * 0.05 + (v * 0.3).sin());
    t
}

fn write_world(dir: &Path) {
    let file = WorldFile {
        cell_size: CELL,
        cells: (0..CELLS).map(|x| (x, 0)).collect(),
        ..WorldFile::default()
    };
    std::fs::write(dir.join("land.world.ron"), file.to_ron().unwrap()).unwrap();
    for x in 0..CELLS {
        let centre = Vec3::new((x as f32 + 0.5) * CELL, 0.0, 0.5 * CELL);
        let mut attributes = BTreeMap::new();
        attributes.insert("open".to_string(), AttributeValue::Bool(false));
        let scene = SceneFile {
            entities: vec![
                EntityData {
                    name: Some(format!("Ground {x}")),
                    transform: Some(TransformData::from(Transform::from_position(centre))),
                    terrain: Some(terrain_for(x)),
                    ..EntityData::default()
                },
                EntityData {
                    name: Some(format!("Crate {x}")),
                    transform: Some(TransformData::from(Transform::from_position(
                        centre + Vec3::new(0.0, 5.0, 0.0),
                    ))),
                    mesh_visual: Some(MeshVisualData {
                        primitive: PrimitiveData::Cube { size: 6.0 },
                        color: [0.6, 0.4, 0.2, 1.0],
                        surface: automata_scene::Surface::default(),
                        draw_distance: 0.0,
                        material: String::new(),
                        parts: Vec::new(),
                    }),
                    attributes,
                    ..EntityData::default()
                },
            ],
            version: 1,
        };
        std::fs::write(
            dir.join("land").join(format!("{x}_0.cell.ron")),
            scene.to_ron().unwrap(),
        )
        .unwrap();
    }
}

/// The main scene: the streamer and the walker it follows.
fn main_scene() -> (SceneWorld, Entity) {
    let mut world = SceneWorld::new();
    world.spawn((
        Name::new("World"),
        WorldStreamer {
            file: "land.world.ron".into(),
            focus: "Walker".into(),
        },
    ));
    let walker = world.spawn((
        Name::new("Walker"),
        Transform::default(),
        GlobalTransform(Mat4::IDENTITY),
    ));
    (world, walker)
}

fn put(world: &mut SceneWorld, e: Entity, at: Vec3) {
    *world.get::<&mut Transform>(e).unwrap() = Transform::from_position(at);
    *world.get::<&mut GlobalTransform>(e).unwrap() = GlobalTransform(Mat4::from_translation(at));
}

/// Steps until every cell near the focus is in (or fails after 10 s).
fn settle(streaming: &mut Streaming, world: &mut SceneWorld) {
    let start = Instant::now();
    loop {
        streaming.step(world);
        let s = streaming.status().expect("streaming");
        if s.ready && s.pending == 0 {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "never settled: {s:?}"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn find(world: &SceneWorld, name: &str) -> Option<Entity> {
    world
        .query::<(Entity, &Name)>()
        .iter()
        .find(|(_, n)| n.0 == name)
        .map(|(e, _)| e)
}

fn loaded_cells(streaming: &Streaming) -> Vec<i32> {
    streaming
        .status()
        .unwrap()
        .loaded
        .iter()
        .map(|c| c.0)
        .collect()
}

#[test]
#[allow(clippy::too_many_lines)]
fn a_walk_through_a_streamed_world() {
    let dir = folder();
    write_world(&dir);
    automata_assets::set_root(Some(&dir));

    // Stand-ins, baked from the cells.
    let report = bake::bake_world("land.world.ron", false).unwrap();
    assert_eq!(report.written.len(), CELLS as usize, "{report:?}");
    assert!(report.problems.is_empty(), "{report:?}");
    assert!(dir.join("land/3_0.far.obj").is_file() && dir.join("land/3_0.far.mtl").is_file());
    // Already newer than the cells: left alone.
    let again = bake::bake_world("land.world.ron", false).unwrap();
    assert_eq!((again.written.len(), again.up_to_date), (0, CELLS as usize));

    let (mut world, walker) = main_scene();
    let mut streaming = Streaming::new();
    put(&mut world, walker, Vec3::new(16.0, 0.0, 16.0));
    settle(&mut streaming, &mut world);
    // 1.25 cells around the walker in cell 0: cells 0 and 1.
    assert_eq!(loaded_cells(&streaming), vec![0, 1]);
    let crate0 = find(&world, "Crate 0").expect("cell 0's crate");
    let member = *world.get::<&CellMember>(crate0).unwrap();
    assert_eq!((member.cell, member.index), ((0, 0), 1));
    // Far cells show stand-ins once their models load.
    let start = Instant::now();
    while streaming.status().unwrap().stand_ins < (CELLS - 2) as usize {
        assert!(start.elapsed() < Duration::from_secs(10), "no stand-ins");
        streaming.step(&mut world);
        std::thread::sleep(Duration::from_millis(1));
    }
    let far: Vec<(i32, i32)> = world.query::<&FarStandIn>().iter().map(|f| f.0).collect();
    assert!(!far.contains(&(0, 0)) && far.contains(&(5, 0)), "{far:?}");

    // Seams: cell 1 took cell 0's edge; normals agree across it.
    let ground = |world: &SceneWorld, x: i32| -> Terrain {
        let e = find(world, &format!("Ground {x}")).unwrap();
        (*world.get::<&Terrain>(e).unwrap()).clone()
    };
    let (a, b) = (ground(&world, 0), ground(&world, 1));
    for j in 0..17 {
        assert!(
            (a.sample(16, j) - b.sample(0, j)).abs() < 1e-5,
            "seam at row {j}"
        );
    }
    assert!(a.has_border(TerrainSide::MaxX) && b.has_border(TerrainSide::MinX));

    // The player opens cell 0's crate and carries cell 1's away… then
    // cell 0's crate is destroyed outright.
    let crate1 = find(&world, "Crate 1").unwrap();
    put(&mut world, crate1, Vec3::new(40.0, 2.0, 3.0));
    world
        .get::<&mut automata_core::scene_file::Attributes>(crate0)
        .unwrap()
        .0
        .insert("open".into(), AttributeValue::Bool(true));
    let ground0 = find(&world, "Ground 0").unwrap();
    world.insert_one(ground0, automata_scene::Hidden).unwrap();
    world.despawn(crate0).unwrap();

    // Walk the strip: cells load ahead and unload behind, a few frames a
    // cell, and no frame spends long on streaming.
    let mut slowest = Duration::ZERO;
    let mut x = 16.0;
    while x < 7.0 * CELL {
        x += 2.0;
        put(&mut world, walker, Vec3::new(x, 0.0, 16.0));
        let t = Instant::now();
        streaming.step(&mut world);
        slowest = slowest.max(t.elapsed());
        std::thread::sleep(Duration::from_millis(1));
    }
    settle(&mut streaming, &mut world);
    assert_eq!(loaded_cells(&streaming), vec![5, 6, 7]);
    assert!(find(&world, "Crate 1").is_none() && find(&world, "Ground 0").is_none());
    // Generous for debug builds on a busy machine; the bench holds the
    // real line.
    assert!(slowest < Duration::from_millis(100), "a {slowest:?} frame");

    // Back again: everything the player did is still so.
    put(&mut world, walker, Vec3::new(16.0, 0.0, 16.0));
    settle(&mut streaming, &mut world);
    assert_eq!(loaded_cells(&streaming), vec![0, 1]);
    assert!(
        find(&world, "Crate 0").is_none(),
        "destroyed stays destroyed"
    );
    let crate1 = find(&world, "Crate 1").unwrap();
    let at = world.get::<&Transform>(crate1).unwrap().position;
    assert!(at.distance(Vec3::new(40.0, 2.0, 3.0)) < 1e-3, "{at}");
    let ground0 = find(&world, "Ground 0").unwrap();
    assert!(world.get::<&automata_scene::Hidden>(ground0).is_ok());

    // A save: the memory as text, into a new game's streaming.
    let saved = streaming.memories(&world);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].0, "land.world.ron");
    let (mut world2, walker2) = main_scene();
    let mut streaming2 = Streaming::new();
    streaming2.set_memory(&mut world2, &saved[0].1).unwrap();
    put(&mut world2, walker2, Vec3::new(16.0, 0.0, 16.0));
    settle(&mut streaming2, &mut world2);
    assert!(find(&world2, "Crate 0").is_none());
    let crate1 = find(&world2, "Crate 1").unwrap();
    assert!(world2.get::<&Transform>(crate1).unwrap().position.x > 39.0);

    // And a new game forgets it all.
    streaming2.forget(&mut world2);
    settle(&mut streaming2, &mut world2);
    let crate0 = find(&world2, "Crate 0").expect("back after forgetting");
    let attrs = world2
        .get::<&automata_core::scene_file::Attributes>(crate0)
        .unwrap()
        .0
        .clone();
    assert_eq!(attrs.get("open"), Some(&AttributeValue::Bool(false)));
    assert_eq!(streaming2.memories(&world2).len(), 0);

    // Out of the world (a house's own scene): its memory is kept for when
    // the world streams again.
    let (mut house, _) = main_scene();
    let s = house
        .query::<(Entity, &WorldStreamer)>()
        .iter()
        .next()
        .unwrap()
        .0;
    house.despawn(s).unwrap();
    streaming.step(&mut house);
    assert!(streaming.status().is_none());
    let (mut outside, walker3) = main_scene();
    put(&mut outside, walker3, Vec3::new(16.0, 0.0, 16.0));
    settle(&mut streaming, &mut outside);
    assert!(find(&outside, "Crate 0").is_none());
    assert!(find(&outside, "Crate 1").is_some());

    let _ = std::fs::remove_dir_all(&dir);
}
