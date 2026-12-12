//! The Modular Keep sample (`examples/oberon/modular_keep/`), made the way
//! a person makes it in Oberon. Blocks make the ground, the paving and a
//! dais. A modular kit of wall, doorway and pillar pieces, each with Snap
//! Points riding on it, is saved as prefabs. The pieces are then dragged
//! roughly into place and **snap** end to end; Array repeats them. Crates
//! dropped from the air land with **Drop to Floor**, and rocks and bushes
//! are painted round the walls with the **Prefab Brush**. Every edit goes
//! through the same `Document` calls the editor's menus, gizmo and
//! Inspector make.
//!
//! The test rebuilds the keep and checks the committed files still match.
//! To rewrite them (after changing the build below):
//!
//! ```sh
//! OBERON_WRITE_KEEP=1 cargo test -p oberon --no-default-features --test modular_keep
//! ```

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::many_single_char_names, // `rounded` scans characters
    clippy::too_many_lines // `build` is the keep, edit by edit
)]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use automata_core::scene_file::{AttributeValue, MeshVisualData, Script, TransformData};
use automata_core::SceneFile;
use glam::Vec3;
use oberon::doc::{ArraySpec, ComponentKind, CreateKind, Document};
use oberon::fields_prefab_brush::PaletteEdit;

/// Half the courtyard's width: the walls run along x, z = ±HALF.
const HALF: f32 = 8.0;
/// The kit's wall length (pieces join every 4 m).
const PIECE: f32 = 4.0;
const WALL_HEIGHT: f32 = 3.0;
const PILLAR_HEIGHT: f32 = 3.6;
/// The paving's top (the courtyard floor).
const PAVING: f32 = 0.2;
/// The dais's top.
const DAIS: f32 = 1.0;

/// The prefab files the build writes, by name.
const PREFABS: [&str; 6] = ["wall", "doorway", "pillar", "crate", "rock", "bush"];

fn example_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/oberon/modular_keep")
}

fn index(doc: &Document, id: u64) -> usize {
    doc.index_of(id).expect("entity")
}

fn name_of(doc: &Document, id: u64) -> String {
    doc.entities[index(doc, id)].name().to_string()
}

fn world_at(doc: &Document, i: usize) -> Vec3 {
    doc.world_matrix(&doc.entities[i])
        .unwrap()
        .w_axis
        .truncate()
}

/// Gives entity `id` a colour (Add Component ▸ Mesh Renderer, then the
/// Inspector's colour; a block keeps its shape and takes the colour).
fn paint(doc: &mut Document, id: u64, rgb: [f32; 3]) {
    doc.add_component(id, ComponentKind::Mesh);
    doc.modify(id, false, |d| {
        if let Some(MeshVisualData { color, .. }) = &mut d.mesh_visual {
            *color = [rgb[0], rgb[1], rgb[2], 1.0];
        }
    });
}

/// Create ▸ `kind`, renamed and placed (the Inspector's Name and Position).
fn create(doc: &mut Document, kind: CreateKind, name: &str, at: [f32; 3]) -> u64 {
    let id = doc.create(kind);
    doc.rename_entity(id, name);
    doc.modify(id, false, |d| {
        d.transform
            .get_or_insert_with(TransformData::default)
            .position = at;
    });
    id
}

/// Sets a block's size (the Inspector's Size field).
fn size(doc: &mut Document, id: u64, s: [f32; 3]) {
    doc.modify(id, false, |d| {
        d.block.as_mut().unwrap().size = Vec3::from(s);
    });
}

/// With `piece` selected, Create ▸ Snap Point (it rides on the piece),
/// named, moved to `at` on the piece and given its kind.
fn snap_point(doc: &mut Document, piece: u64, name: &str, at: [f32; 3], kind: &str) {
    doc.select(Some(piece));
    let p = create(doc, CreateKind::SnapPoint, name, at);
    doc.modify(p, false, |d| {
        d.snap_point = Some(automata_scene::SnapPoint::new(kind));
    });
}

/// Right-click ▸ Save as Prefab: writes the piece and what rides on it
/// to `dir/prefabs/<file>.prefab`; the piece becomes its first instance.
fn save_prefab(doc: &mut Document, dir: &Path, id: u64, file: &str) -> SceneFile {
    let prefab = doc.prefab_of(id).unwrap();
    let path = dir.join("prefabs").join(format!("{file}.prefab"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, prefab.to_ron().unwrap()).unwrap();
    assert!(doc.link_prefab_parts(id, &format!("prefabs/{file}.prefab")));
    prefab
}

/// Drops a copy of a kit prefab near `near`, turned `turn` about Y, then
/// drags it there with the Move gizmo: it snaps onto the closest
/// matching snap point within half a metre, as in the editor. Returns
/// the piece.
fn drop_piece(
    doc: &mut Document,
    (rel, prefab): (&str, &SceneFile),
    near: [f32; 3],
    turn: f32,
) -> u64 {
    let id = doc.instantiate_linked(rel, prefab, near)[0];
    doc.modify(id, false, |d| {
        d.transform.as_mut().unwrap().rotation_euler[1] = turn;
    });
    drag_to(doc, id, near)
}

/// Drags piece `id` with the Move gizmo so it would sit at `near`; snap
/// points pull it the last bit. Returns `id`.
fn drag_to(doc: &mut Document, id: u64, near: [f32; 3]) -> u64 {
    doc.select(Some(id));
    let e = &doc.entities[index(doc, id)];
    let mut world = doc.world_transform(e).unwrap();
    world.position = near;
    let m = doc
        .snap_to_points(id, &world)
        .expect("it snaps onto the kit");
    let offset = m.offset();
    assert!(offset.length() < 0.5, "snapped from within reach: {offset}");
    world.position = (Vec3::from(near) + offset).to_array();
    let local = doc.local_from_world(&doc.entities[index(doc, id)], world);
    doc.modify(id, true, |d| d.transform = Some(local));
    doc.end_gesture();
    id
}

/// The edit-time world the scene view raycasts against (blocks baked,
/// transforms placed), as Oberon's viewport builds it.
fn edit_world(doc: &Document) -> automata_scene::SceneWorld {
    let mut world = automata_scene::SceneWorld::new();
    doc.to_scene_file().apply_to_world(&mut world);
    automata_scene::bake_blocks(&mut world);
    automata_scene::propagate_transforms(&mut world);
    world
}

/// Where a ray first meets the edit-time world, skipping entities named in
/// `skip` (else the ground plane, y = 0), as the viewport's raycast does.
fn surface(
    world: &automata_scene::SceneWorld,
    origin: Vec3,
    dir: Vec3,
    max: f32,
    skip: &[String],
) -> Option<(Vec3, Vec3)> {
    let skipped = |e: automata_scene::Entity| {
        world
            .get::<&automata_scene::Name>(e)
            .is_ok_and(|n| skip.contains(&n.0))
    };
    automata_scene::raycast_surfaces_except(world, origin, dir, max, &skipped)
        .map(|h| (h.point, h.normal))
        .or_else(|| {
            (dir.y < -1e-3)
                .then(|| (origin + dir * (-origin.y / dir.y), Vec3::Y))
                .filter(|(p, _)| p.distance(origin) < max)
        })
}

/// Edit ▸ Drop to Floor on the selection, as Oberon runs it.
fn drop_to_floor(doc: &mut Document) -> usize {
    let world = edit_world(doc);
    let moves: Vec<(u64, f32)> = doc
        .drop_plans()
        .iter()
        .filter_map(|p| {
            let hits: Vec<Option<f32>> = p
                .footprint
                .iter()
                .map(|&(x, z)| {
                    let origin = Vec3::new(x, p.top + 0.05, z);
                    surface(&world, origin, Vec3::NEG_Y, 10_000.0, &p.skip)
                        .map(|(hit, _)| hit.y)
                        .filter(|y| *y <= origin.y + 1e-3)
                })
                .collect();
            automata_scene::snap::rest_offset(p.bottom, &hits).map(|dy| (p.id, dy))
        })
        .collect();
    doc.lift_entities(&moves)
}

/// Builds the keep in a scratch folder: `dir/level.ron` and its prefabs.
fn build(dir: &Path) -> Document {
    let mut doc = Document::new();
    doc.path = Some(dir.join("level.ron"));

    // ── Blocks: the ground, the courtyard's paving, a dais and its stairs.
    let ground = create(&mut doc, CreateKind::Block, "Ground", [0.0, -0.5, 0.0]);
    size(&mut doc, ground, [44.0, 1.0, 44.0]);
    paint(&mut doc, ground, [0.36, 0.5, 0.3]);
    let paving = create(
        &mut doc,
        CreateKind::Block,
        "Paving",
        [0.0, PAVING / 2.0, 0.0],
    );
    size(&mut doc, paving, [2.0 * HALF, PAVING, 2.0 * HALF]);
    paint(&mut doc, paving, [0.62, 0.6, 0.56]);
    let dais = create(&mut doc, CreateKind::Block, "Dais", [2.0, DAIS / 2.0, -5.5]);
    size(&mut doc, dais, [5.0, DAIS, 3.0]);
    paint(&mut doc, dais, [0.55, 0.5, 0.46]);
    // Stairs climb from the front (+Z) up to the dais's edge.
    let stairs = create(
        &mut doc,
        CreateKind::Stairs,
        "Dais Stairs",
        [2.0, DAIS / 2.0, -3.25],
    );
    size(&mut doc, stairs, [2.0, DAIS, 1.5]);
    paint(&mut doc, stairs, [0.55, 0.5, 0.46]);

    // ── The kit. A wall with a snap point at each bottom end…
    let stone = [0.7, 0.66, 0.6];
    let wall = create(
        &mut doc,
        CreateKind::Block,
        "Wall",
        [0.0, WALL_HEIGHT / 2.0, 30.0],
    );
    size(&mut doc, wall, [PIECE, WALL_HEIGHT, 0.5]);
    paint(&mut doc, wall, stone);
    for (end, x) in [("Wall End L", -PIECE / 2.0), ("Wall End R", PIECE / 2.0)] {
        snap_point(&mut doc, wall, end, [x, -WALL_HEIGHT / 2.0, 0.0], "wall");
    }
    // … a doorway (an arch block) with the same ends, so it fits anywhere
    // a wall does …
    let door = create(
        &mut doc,
        CreateKind::Arch,
        "Doorway",
        [6.0, WALL_HEIGHT / 2.0, 30.0],
    );
    size(&mut doc, door, [PIECE, WALL_HEIGHT, 0.5]);
    paint(&mut doc, door, stone);
    for (end, x) in [("Door End L", -PIECE / 2.0), ("Door End R", PIECE / 2.0)] {
        snap_point(&mut doc, door, end, [x, -WALL_HEIGHT / 2.0, 0.0], "wall");
    }
    // … and a corner pillar: one point at its foot that wall ends join.
    let pillar = create(
        &mut doc,
        CreateKind::Pillar,
        "Pillar",
        [-6.0, PILLAR_HEIGHT / 2.0, 30.0],
    );
    size(&mut doc, pillar, [1.0, PILLAR_HEIGHT, 1.0]);
    paint(&mut doc, pillar, [0.5, 0.47, 0.44]);
    snap_point(
        &mut doc,
        pillar,
        "Pillar Foot",
        [0.0, -PILLAR_HEIGHT / 2.0, 0.0],
        "wall",
    );
    let wall_file = save_prefab(&mut doc, dir, wall, "wall");
    let door_file = save_prefab(&mut doc, dir, door, "doorway");
    let pillar_file = save_prefab(&mut doc, dir, pillar, "pillar");
    let wall_kit = ("prefabs/wall.prefab", &wall_file);
    let door_kit = ("prefabs/doorway.prefab", &door_file);
    let pillar_kit = ("prefabs/pillar.prefab", &pillar_file);

    // ── Props: a physics crate, and a rock and a bush for the brush.
    let crate_id = create(&mut doc, CreateKind::Cube, "Crate", [12.0, 0.5, 30.0]);
    paint(&mut doc, crate_id, [0.62, 0.44, 0.26]);
    doc.add_component(crate_id, ComponentKind::RigidBody);
    doc.add_component(crate_id, ComponentKind::Collider);
    let crate_file = save_prefab(&mut doc, dir, crate_id, "crate");
    let rock = create(&mut doc, CreateKind::Pillar, "Rock", [15.0, 0.35, 30.0]);
    doc.modify(rock, false, |d| {
        let b = d.block.as_mut().unwrap();
        b.kind = automata_scene::BlockKind::Cylinder { sides: 6 };
        b.size = Vec3::new(1.2, 0.7, 1.0);
    });
    paint(&mut doc, rock, [0.46, 0.44, 0.42]);
    save_prefab(&mut doc, dir, rock, "rock");
    let bush = create(&mut doc, CreateKind::Sphere, "Bush", [18.0, 0.45, 30.0]);
    doc.modify(bush, false, |d| {
        d.transform.as_mut().unwrap().scale = [1.3, 0.9, 1.3];
    });
    paint(&mut doc, bush, [0.25, 0.42, 0.22]);
    save_prefab(&mut doc, dir, bush, "bush");
    // The originals were only for making the kit: delete them.
    for id in [wall, door, pillar, crate_id, rock, bush] {
        let parts: Vec<u64> = std::iter::once(id)
            .chain(doc.riders(id).into_iter().map(|i| doc.entities[i].id))
            .collect();
        for part in parts.into_iter().rev() {
            doc.delete_entity(part);
        }
    }

    // ── The walls, round the courtyard anticlockwise from the north-west
    // corner. Each piece is dropped near where it goes and snaps the rest
    // of the way; Array repeats a wall along a side.
    let quarter = std::f32::consts::FRAC_PI_2;
    let nw = doc.instantiate_linked(
        pillar_kit.0,
        pillar_kit.1,
        [-HALF, PILLAR_HEIGHT / 2.0, -HALF],
    )[0];
    let _ = nw;
    // North: one wall snapped to the pillar, then Array: three more.
    let north = drop_piece(&mut doc, wall_kit, [-HALF + 2.2, 1.5, -HALF - 0.2], 0.0);
    doc.array(north, ArraySpec::line(3, [PIECE, 0.0, 0.0]));
    drop_piece(&mut doc, pillar_kit, [HALF + 0.2, 1.8, -HALF + 0.15], 0.0);
    // East: turned a quarter, snapped to the pillar, arrayed south.
    let east = drop_piece(&mut doc, wall_kit, [HALF + 0.1, 1.5, -HALF + 2.3], quarter);
    doc.array(east, ArraySpec::line(3, [0.0, 0.0, PIECE]));
    drop_piece(&mut doc, pillar_kit, [HALF - 0.2, 1.8, HALF + 0.1], 0.0);
    // South: piece by piece, with the doorway second, each snapped to the
    // last one's end.
    drop_piece(&mut doc, wall_kit, [HALF - 2.3, 1.5, HALF + 0.1], 0.0);
    drop_piece(&mut doc, door_kit, [HALF - 6.2, 1.5, HALF - 0.2], 0.0);
    drop_piece(&mut doc, wall_kit, [HALF - 9.7, 1.5, HALF + 0.2], 0.0);
    drop_piece(&mut doc, wall_kit, [HALF - 14.3, 1.5, HALF], 0.0);
    drop_piece(&mut doc, pillar_kit, [-HALF - 0.1, 1.8, HALF - 0.2], 0.0);
    // West: turned, snapped to the south-west pillar, arrayed north (its
    // far end lands on the first pillar).
    let west = drop_piece(&mut doc, wall_kit, [-HALF + 0.15, 1.5, HALF - 2.2], quarter);
    doc.array(west, ArraySpec::line(3, [0.0, 0.0, -PIECE]));

    // ── Crates: dropped in from above, then Edit ▸ Drop to Floor lands
    // them on whatever is under each: the paving, the dais, the ground.
    let crates: Vec<u64> = [
        [-4.0, 3.0, 3.0],
        [-2.5, 4.5, 4.5],
        [-5.5, 2.5, -4.0],
        [1.2, 3.5, -5.8],
        [11.0, 2.0, 3.0],
    ]
    .into_iter()
    .map(|at| doc.instantiate_linked("prefabs/crate.prefab", &crate_file, at)[0])
    .collect();
    doc.select_many(&crates);
    assert_eq!(drop_to_floor(&mut doc), crates.len(), "every crate fell");

    // ── Rocks and bushes: a Prefab Brush group, painted in dabs round the
    // outside of the walls.
    let rocks = create(&mut doc, CreateKind::PrefabBrush, "Rocks", [0.0, 0.0, 0.0]);
    doc.edit_brush_palette(rocks, &PaletteEdit::Add("prefabs/rock.prefab".into()));
    doc.edit_brush_palette(rocks, &PaletteEdit::Add("prefabs/bush.prefab".into()));
    doc.modify(rocks, false, |d| {
        let b = d.prefab_brush.as_mut().unwrap();
        b.density = 0.12;
        b.spacing = 2.2;
        b.scale = [0.7, 1.4];
        b.palette[0].weight = 2.0;
    });
    let world = edit_world(&doc);
    let copies = doc.brush_member_names(rocks);
    let mut probe = |o: Vec3, d: Vec3, max: f32| surface(&world, o, d, max, &copies);
    for k in 0..16 {
        let a = k as f32 / 16.0 * std::f32::consts::TAU;
        let r = 13.0 + 1.5 * (3.0 * a).sin();
        let at = Vec3::new(r * a.cos(), 0.0, r * a.sin());
        doc.paint_prefabs(rocks, (at, Vec3::Y), 3.0, 1.0, &mut probe);
    }
    doc.end_gesture();

    // ── A sun, a sky, and a camera that tours the keep.
    let sun = create(&mut doc, CreateKind::Light, "Sun", [0.0, 12.0, 0.0]);
    doc.modify(sun, false, |d| {
        d.transform.as_mut().unwrap().rotation_euler = [-0.9, 0.5, 0.0];
    });
    create(&mut doc, CreateKind::Environment, "Sky", [0.0; 3]);
    let camera = create(&mut doc, CreateKind::Camera, "Tour Camera", [0.0; 3]);
    let (target, distance, yaw, pitch) = ([2.0_f32, 1.0, 0.0], 28.0_f32, 0.6_f32, 0.5_f32);
    let flat = distance * pitch.cos();
    let eye = [
        target[0] + flat * yaw.sin(),
        target[1] + distance * pitch.sin(),
        target[2] + flat * yaw.cos(),
    ];
    doc.modify(camera, false, |d| {
        let t = d.transform.as_mut().unwrap();
        t.position = eye;
        // Looking at the target (as the script will on the first frame).
        let to = Vec3::from(target) - Vec3::from(eye);
        t.rotation_euler = [(to.y / to.length()).asin(), (-to.x).atan2(-to.z), 0.0];
        d.script = Some(Script {
            path: "scripts/tour.py".into(),
        });
        for (k, v) in [
            ("target", AttributeValue::Vec3(target)),
            ("distance", AttributeValue::Float(f64::from(distance))),
            ("yaw", AttributeValue::Float(f64::from(yaw))),
            ("pitch", AttributeValue::Float(f64::from(pitch))),
            ("spin", AttributeValue::Float(0.1)),
        ] {
            d.attributes.insert(k.into(), v);
        }
    });
    doc.select(None);
    doc.save(None).expect("save the keep");
    doc
}

/// A file's text with each number rounded to 3 places, so tiny float
/// differences between platforms don't count as changes.
fn rounded(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let starts =
            c.is_ascii_digit() || (c == '-' && chars.get(i + 1).is_some_and(char::is_ascii_digit));
        let in_word = i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
        if !starts || in_word {
            out.push(c);
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < chars.len()
            && (chars[j].is_ascii_digit()
                || matches!(chars[j], '.' | 'e' | 'E')
                || (matches!(chars[j], '-' | '+') && matches!(chars[j - 1], 'e' | 'E')))
        {
            j += 1;
        }
        let number: String = chars[i..j].iter().collect();
        match number.parse::<f64>() {
            Ok(v) if number.contains(['.', 'e', 'E']) => {
                let r = (v * 1000.0).round() / 1000.0;
                let _ = write!(out, "{:?}", if r == 0.0 { 0.0 } else { r });
            }
            _ => out.push_str(&number),
        }
        i = j;
    }
    out
}

#[test]
fn the_keep_is_built_from_snapped_kit_pieces_dropped_crates_and_painted_rocks() {
    let dir = std::env::temp_dir().join(format!("oberon_keep_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = build(&dir);

    // Every snap point meets another: the ring of walls is closed, with no
    // gaps or overlaps between pieces.
    let points: Vec<(String, Vec3)> = doc
        .entities
        .iter()
        .enumerate()
        .filter(|(_, e)| e.data.snap_point.is_some())
        .map(|(i, e)| (e.name().to_string(), world_at(&doc, i)))
        .collect();
    // 4 pillars + 16 wall-length pieces, two ends each.
    assert_eq!(points.len(), 4 + 16 * 2);
    for (name, p) in &points {
        let partner = points
            .iter()
            .filter(|(n, q)| n != name && q.distance(*p) < 1e-3)
            .count();
        assert!(partner >= 1, "{name} at {p} joins nothing");
        assert!(p.y.abs() < 1e-4, "{name} on the ground: {p}");
    }
    for corner in [[-HALF, -HALF], [HALF, -HALF], [HALF, HALF], [-HALF, HALF]] {
        let at = Vec3::new(corner[0], 0.0, corner[1]);
        let meeting = points.iter().filter(|(_, q)| q.distance(at) < 1e-3).count();
        assert_eq!(meeting, 3, "a pillar and two wall ends at {at}");
    }
    // The pieces are linked prefab copies: 15 walls, 1 doorway, 4 pillars.
    let linked = |rel: &str| {
        doc.entities
            .iter()
            .filter(|e| {
                e.data
                    .prefab
                    .as_ref()
                    .is_some_and(|l| l.path == rel && l.index == 0)
            })
            .count()
    };
    assert_eq!(linked("prefabs/wall.prefab"), 15);
    assert_eq!(linked("prefabs/doorway.prefab"), 1);
    assert_eq!(linked("prefabs/pillar.prefab"), 4);
    // The doorway sits in the south wall.
    let door = doc
        .entities
        .iter()
        .position(|e| {
            e.data
                .block
                .as_ref()
                .is_some_and(|b| matches!(b.kind, automata_scene::BlockKind::Arch { .. }))
        })
        .unwrap();
    let at = world_at(&doc, door);
    assert!(
        (at.z - HALF).abs() < 1e-3 && (at.x - 2.0).abs() < 1e-3,
        "{at}"
    );

    // Each crate rests on what's under it.
    let mut floors = Vec::new();
    for (i, e) in doc.entities.iter().enumerate() {
        if e.data
            .prefab
            .as_ref()
            .is_some_and(|l| l.path == "prefabs/crate.prefab")
        {
            let bottom = world_at(&doc, i).y - 0.5;
            floors.push((bottom * 100.0).round() / 100.0);
        }
    }
    floors.sort_by(f32::total_cmp);
    assert_eq!(floors, [0.0, PAVING, PAVING, PAVING, DAIS], "{floors:?}");

    // Rocks and bushes round the outside, on the ground, riding on their
    // brush group.
    let rocks = doc
        .entities
        .iter()
        .find(|e| e.name() == "Rocks")
        .unwrap()
        .id;
    let copies = doc.brush_copies(rocks);
    assert!(copies.len() >= 25, "{} copies", copies.len());
    for &i in &copies {
        let p = world_at(&doc, i);
        let r = Vec3::new(p.x, 0.0, p.z).length();
        assert!(r > HALF + 1.0, "outside the walls: {p}");
        assert!(p.y.abs() < 0.5, "on the ground: {p}");
    }
    let kinds: std::collections::BTreeSet<&str> = copies
        .iter()
        .filter_map(|&i| Some(doc.entities[i].data.prefab.as_ref()?.path.as_str()))
        .collect();
    assert_eq!(kinds.len(), 2, "rocks and bushes: {kinds:?}");

    // The committed files match the build.
    let committed = example_dir();
    let files: Vec<String> = std::iter::once("level.ron".to_string())
        .chain(PREFABS.iter().map(|p| format!("prefabs/{p}.prefab")))
        .collect();
    if std::env::var_os("OBERON_WRITE_KEEP").is_some() {
        for f in &files {
            let to = committed.join(f);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(dir.join(f), to).unwrap();
        }
    }
    for f in &files {
        let built = std::fs::read_to_string(dir.join(f)).unwrap();
        let saved = std::fs::read_to_string(committed.join(f))
            .unwrap_or_else(|e| panic!("{f}: {e} (run with OBERON_WRITE_KEEP=1)"));
        assert!(
            rounded(&built) == rounded(&saved),
            "{f} is stale (run with OBERON_WRITE_KEEP=1)"
        );
    }
    // And it loads back as it was built.
    let reloaded = Document::load(&committed.join("level.ron")).unwrap();
    assert_eq!(reloaded.entities.len(), doc.entities.len());
    assert_eq!(name_of(&reloaded, reloaded.entities[0].id), "Ground");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rounding_ignores_float_noise_only() {
    assert_eq!(
        rounded("(1.0000001, -2.5, 3)"),
        rounded("(1.0, -2.5000002, 3)")
    );
    assert_ne!(rounded("(1.01, 2.0)"), rounded("(1.02, 2.0)"));
    assert_eq!(rounded("Stairs(steps: 6)"), "Stairs(steps: 6)");
    assert_eq!(rounded("\"Wall 2\""), "\"Wall 2\"");
}
