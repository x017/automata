//! Script questions to frozen colliders (H1e): shape casts, overlaps and
//! point tests in both worlds, plus Show Colliders' outlines.

use automata_physics::debug::{debug_color, DebugBody};
use automata_physics::prelude::*;
use automata_physics::DebugLines;
use automata_scene::{Entity, SceneWorld, Transform};
use glam::{Quat, Vec2, Vec3};

const DT: f32 = 1.0 / 60.0;

fn settings(layers: &[&str]) -> PhysicsSettings {
    PhysicsSettings {
        layers: layers.iter().map(ToString::to_string).collect(),
        ..PhysicsSettings::default()
    }
}

fn near(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-2
}

/// A 3D yard: a floor, a wall at x = 5 (faces at 4.5 and 5.5), a crate on
/// layer "Props" at x = -4, a sensor at z = 4 and a turned box at z = -4.
struct Yard {
    physics: PhysicsWorld3D,
    floor: Entity,
    wall: Entity,
    crate_: Entity,
    sensor: Entity,
    turned: Entity,
}

fn yard() -> Yard {
    let mut scene = SceneWorld::new();
    scene.spawn((settings(&["Props"]),));
    let floor = scene.spawn((
        Transform::from_position(Vec3::new(0.0, -0.5, 0.0)),
        Collider3D::cuboid(20.0, 1.0, 20.0),
    ));
    let wall = scene.spawn((
        Transform::from_position(Vec3::new(5.0, 1.0, 0.0)),
        Collider3D::cuboid(1.0, 2.0, 2.0),
    ));
    let crate_ = scene.spawn((
        Transform::from_position(Vec3::new(-4.0, 1.0, 0.0)),
        Collider3D::cuboid(1.0, 1.0, 1.0).on_layer("Props"),
    ));
    let sensor = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 1.0, 4.0)),
        Collider3D::ball(1.0).sensor(true),
    ));
    let turned = scene.spawn((
        Transform {
            position: Vec3::new(0.0, 1.0, -4.0),
            rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_4),
            ..Transform::default()
        },
        Collider3D::cuboid(1.0, 1.0, 1.0),
    ));
    let mut physics = PhysicsWorld3D::new();
    physics.sync_from_scene(&mut scene);
    physics.step(&mut scene, DT);
    Yard {
        physics,
        floor,
        wall,
        crate_,
        sensor,
        turned,
    }
}

#[test]
fn spheres_and_boxes_sweep_into_the_first_collider() {
    let y = yard();
    let snap = y.physics.collider_snapshot();
    let ball = QueryShape3D::Sphere { radius: 0.5 };
    let filter = RayFilter::no_sensors();
    let hit = snap
        .cast_shape(
            &ball,
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::X * 3.0,
            50.0,
            &filter,
        )
        .unwrap();
    assert_eq!(hit.entity, y.wall);
    assert!((hit.distance - 4.0).abs() < 1e-3, "{hit:?}");
    assert!(near(hit.point, Vec3::new(4.5, 1.0, 0.0)), "{hit:?}");
    assert!(near(hit.normal, -Vec3::X), "{hit:?}");
    // Too short, and sideways past everything.
    assert!(snap
        .cast_shape(&ball, Vec3::new(0.0, 1.0, 0.0), Vec3::X, 3.9, &filter)
        .is_none());
    assert!(snap
        .cast_shape(&ball, Vec3::new(0.0, 3.0, 0.0), Vec3::X, 50.0, &filter)
        .is_none());
    // A box half a metre wide stops half a metre before the wall.
    let cube = QueryShape3D::Box {
        half_extents: Vec3::splat(0.5),
        rotation: Quat::IDENTITY,
    };
    let hit = snap
        .cast_shape(&cube, Vec3::new(0.0, 1.0, 0.0), Vec3::X, 50.0, &filter)
        .unwrap();
    assert!((hit.distance - 4.0).abs() < 1e-3, "{hit:?}");
    // Down onto the floor; already touching hits at once.
    let hit = snap
        .cast_shape(&ball, Vec3::new(0.0, 3.0, 0.0), -Vec3::Y, 50.0, &filter)
        .unwrap();
    assert_eq!(hit.entity, y.floor);
    assert!((hit.distance - 2.5).abs() < 1e-3, "{hit:?}");
    assert!(near(hit.normal, Vec3::Y));
    let hit = snap
        .cast_shape(&ball, Vec3::new(0.0, 0.2, 0.0), -Vec3::Y, 50.0, &filter)
        .unwrap();
    assert_eq!((hit.entity, hit.distance), (y.floor, 0.0));
    // The turned box shows a corner: a sphere meets it at √½ from its centre.
    let hit = snap
        .cast_shape(&ball, Vec3::new(0.0, 1.0, 0.0), -Vec3::Z, 50.0, &filter)
        .unwrap();
    assert_eq!(hit.entity, y.turned);
    let corner = 0.5 * std::f32::consts::SQRT_2;
    assert!(
        (hit.distance - (4.0 - corner - 0.5)).abs() < 1e-2,
        "{hit:?}"
    );
    // Bad input asks nothing.
    for bad in [
        QueryShape3D::Sphere { radius: -1.0 },
        QueryShape3D::Sphere { radius: f32::NAN },
    ] {
        assert!(snap
            .cast_shape(&bad, Vec3::Y, Vec3::X, 50.0, &filter)
            .is_none());
    }
    assert!(snap
        .cast_shape(&ball, Vec3::Y, Vec3::ZERO, 50.0, &filter)
        .is_none());
}

#[test]
fn casts_honour_layers_ignore_and_sensors() {
    let y = yard();
    let snap = y.physics.collider_snapshot();
    let ball = QueryShape3D::Sphere { radius: 0.5 };
    let from = Vec3::new(0.0, 1.0, 0.0);
    let west = |filter: &RayFilter| snap.cast_shape(&ball, from, -Vec3::X, 50.0, filter);
    assert_eq!(west(&RayFilter::no_sensors()).unwrap().entity, y.crate_);
    assert!(west(&RayFilter::no_sensors().on_layers(&["Default"])).is_none());
    assert!(west(&RayFilter::no_sensors().excluding(y.crate_)).is_none());
    let north = |filter: &RayFilter| snap.cast_shape(&ball, from, Vec3::Z, 50.0, filter);
    assert!(north(&RayFilter::no_sensors()).is_none());
    assert_eq!(north(&RayFilter::everything()).unwrap().entity, y.sensor);
}

#[test]
fn overlaps_and_points_list_entities_nearest_first() {
    let y = yard();
    let snap = y.physics.collider_snapshot();
    let filter = RayFilter::no_sensors();
    // A big ball round the middle touches the floor, wall, crate and the
    // turned box; the floor is nearest.
    let big = QueryShape3D::Sphere { radius: 4.6 };
    let all = snap.overlap(&big, Vec3::new(0.0, 1.0, 0.0), &filter);
    assert_eq!(all.len(), 4, "{all:?}");
    assert_eq!(all[0], y.floor);
    assert!(all.contains(&y.wall) && all.contains(&y.crate_) && all.contains(&y.turned));
    // Each entity once, however many of its colliders touch.
    let mut unique = all.clone();
    unique.dedup();
    assert_eq!(unique.len(), all.len());
    // Sensors only when asked; layers narrow it.
    let small = QueryShape3D::Sphere { radius: 0.2 };
    let at_sensor = Vec3::new(0.0, 1.0, 4.0);
    assert_eq!(
        snap.overlap(&small, at_sensor, &filter),
        [] as [automata_scene::Entity; 0]
    );
    assert_eq!(
        snap.overlap(&small, at_sensor, &RayFilter::everything()),
        [y.sensor]
    );
    let props = RayFilter::no_sensors().on_layers(&["Props"]);
    assert_eq!(
        snap.overlap(&big, Vec3::new(0.0, 1.0, 0.0), &props),
        [y.crate_]
    );
    // A thin box along X reaches both walls but not the floor.
    let bar = QueryShape3D::Box {
        half_extents: Vec3::new(5.0, 0.1, 0.1),
        rotation: Quat::IDENTITY,
    };
    let along = snap.overlap(&bar, Vec3::new(0.0, 1.0, 0.0), &filter);
    assert_eq!(along.len(), 2, "{along:?}");
    // Turned upright, it reaches the floor instead.
    let upright = QueryShape3D::Box {
        half_extents: Vec3::new(5.0, 0.1, 0.1),
        rotation: Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
    };
    assert_eq!(
        snap.overlap(&upright, Vec3::new(0.0, 1.0, 0.0), &filter),
        [y.floor]
    );
    // Points.
    assert_eq!(
        snap.colliders_at(Vec3::new(5.0, 1.0, 0.0), &filter),
        [y.wall]
    );
    assert_eq!(
        snap.colliders_at(Vec3::new(0.0, -0.5, 0.0), &filter),
        [y.floor]
    );
    assert_eq!(
        snap.colliders_at(Vec3::new(0.0, 5.0, 0.0), &filter),
        [] as [automata_scene::Entity; 0]
    );
    assert_eq!(
        snap.colliders_at(Vec3::new(5.0, 1.0, 0.0), &filter.clone().excluding(y.wall)),
        [] as [automata_scene::Entity; 0]
    );
    assert_eq!(
        snap.colliders_at(Vec3::NAN, &filter),
        [] as [automata_scene::Entity; 0]
    );
}

#[test]
fn a_crowd_is_searched_through_its_tree_with_the_same_answers() {
    // Over the tree threshold: a row of 60 balls.
    let mut scene = SceneWorld::new();
    let balls: Vec<Entity> = (0..60)
        .map(|i| {
            scene.spawn((
                Transform::from_position(Vec3::new(i as f32 * 2.0, 0.0, 0.0)),
                Collider3D::ball(0.5),
            ))
        })
        .collect();
    let mut physics = PhysicsWorld3D::new();
    physics.sync_from_scene(&mut scene);
    physics.step(&mut scene, DT);
    let snap = physics.collider_snapshot();
    let filter = RayFilter::no_sensors();
    let probe = QueryShape3D::Sphere { radius: 0.25 };
    let hit = snap
        .cast_shape(&probe, Vec3::new(41.0, 5.0, 0.0), -Vec3::Y, 50.0, &filter)
        .is_none();
    assert!(hit, "between two balls");
    let hit = snap
        .cast_shape(&probe, Vec3::new(40.0, 5.0, 0.0), -Vec3::Y, 50.0, &filter)
        .unwrap();
    assert_eq!(hit.entity, balls[20]);
    assert!((hit.distance - 4.25).abs() < 1e-3);
    let near_ = snap.overlap(
        &QueryShape3D::Sphere { radius: 2.0 },
        Vec3::new(81.0, 0.0, 0.0),
        &filter,
    );
    assert_eq!(near_.len(), 2);
    assert!(near_.contains(&balls[40]) && near_.contains(&balls[41]));
    assert_eq!(
        snap.colliders_at(Vec3::new(118.2, 0.0, 0.0), &filter),
        [balls[59]]
    );
}

/// A 2D room: floor, a wall on "Walls" at x = 6 and a slanted segment.
#[test]
fn circles_and_boxes_ask_the_2d_world() {
    let mut scene = SceneWorld::new();
    scene.spawn((settings(&["Walls"]),));
    let floor = scene.spawn((
        Transform::from_position(Vec3::new(0.0, -0.5, 0.0)),
        Collider2D::cuboid(20.0, 1.0),
    ));
    let wall = scene.spawn((
        Transform::from_position(Vec3::new(6.0, 2.0, 0.0)),
        Collider2D::cuboid(2.0, 4.0).on_layer("Walls"),
    ));
    let ramp = scene.spawn((
        Transform::from_position(Vec3::new(-6.0, 0.0, 0.0)),
        Collider2D::segment(Vec2::new(-2.0, 0.0), Vec2::new(2.0, 4.0)),
    ));
    let coin = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 4.0, 0.0)),
        Collider2D::ball(0.5).sensor(true),
    ));
    let mut physics = PhysicsWorld2D::new();
    physics.sync_from_scene(&mut scene);
    physics.step(&mut scene, DT);
    let snap = physics.collider_snapshot();
    assert_eq!(snap.len(), 4);
    let filter = RayFilter::no_sensors();
    let circle = QueryShape2D::Circle { radius: 0.5 };
    let hit = snap
        .cast_shape(&circle, Vec3::new(0.0, 1.0, 0.0), Vec3::X, 50.0, &filter)
        .unwrap();
    assert_eq!(hit.entity, wall);
    assert!((hit.distance - 4.5).abs() < 1e-3, "{hit:?}");
    assert!(near(hit.point, Vec3::new(5.0, 1.0, 0.0)), "{hit:?}");
    assert!(near(hit.normal, -Vec3::X), "{hit:?}");
    assert!(snap
        .cast_shape(
            &circle,
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::X,
            50.0,
            &filter.clone().on_layers(&["Default"])
        )
        .is_none());
    // A box falls 1.5 m onto the floor.
    let block = QueryShape2D::Box {
        half_extents: Vec2::new(1.0, 0.5),
        angle: 0.0,
    };
    let hit = snap
        .cast_shape(&block, Vec3::new(0.0, 2.0, 0.0), -Vec3::Y, 50.0, &filter)
        .unwrap();
    assert_eq!(hit.entity, floor);
    assert!((hit.distance - 1.5).abs() < 1e-3, "{hit:?}");
    assert!(near(hit.normal, Vec3::Y));
    // Turned a quarter, it's tall: 0.5 m less to fall.
    let tall = QueryShape2D::Box {
        half_extents: Vec2::new(1.0, 0.5),
        angle: std::f32::consts::FRAC_PI_2,
    };
    let hit = snap
        .cast_shape(&tall, Vec3::new(0.0, 2.0, 0.0), -Vec3::Y, 50.0, &filter)
        .unwrap();
    assert!((hit.distance - 1.0).abs() < 1e-3, "{hit:?}");
    // Rays in 2D.
    let ray = snap
        .cast_ray(Vec3::new(-6.0, 5.0, 0.0), -Vec3::Y, 50.0, &filter)
        .unwrap();
    assert_eq!(ray.entity, ramp);
    assert!((ray.point.y - 2.0).abs() < 1e-3, "{ray:?}");
    // Overlaps and points.
    let wide = QueryShape2D::Box {
        half_extents: Vec2::new(4.6, 0.25),
        angle: 0.0,
    };
    // Just over the floor: nothing; dipping into it: the floor alone.
    assert_eq!(
        snap.overlap(&wide, Vec3::new(0.0, 0.5, 0.0), &filter),
        [] as [automata_scene::Entity; 0]
    );
    assert_eq!(
        snap.overlap(&wide, Vec3::new(0.0, 0.1, 0.0), &filter),
        [floor]
    );
    let found = snap.overlap(
        &QueryShape2D::Circle { radius: 6.0 },
        Vec3::new(0.0, 1.0, 0.0),
        &filter,
    );
    assert_eq!(found[0], floor);
    assert_eq!(found.len(), 3, "{found:?}");
    assert_eq!(
        snap.overlap(&circle, Vec3::new(0.0, 4.0, 0.0), &RayFilter::everything()),
        [coin]
    );
    assert_eq!(snap.colliders_at(Vec3::new(6.0, 3.0, 9.0), &filter), [wall]);
    assert_eq!(
        snap.colliders_at(Vec3::new(0.0, 3.0, 0.0), &filter),
        [] as [automata_scene::Entity; 0]
    );
}

fn colours(lines: &DebugLines) -> Vec<[f32; 4]> {
    let mut v: Vec<[f32; 4]> = Vec::new();
    for l in &lines.lines {
        if !v.contains(&l.color) {
            v.push(l.color);
        }
    }
    v
}

#[test]
fn colliders_show_as_coloured_outlines_with_contacts() {
    // A dynamic ball resting on a static floor, a crate on another layer
    // and a sensor.
    let mut scene = SceneWorld::new();
    scene.spawn((settings(&["Props"]),));
    scene.spawn((
        Transform::from_position(Vec3::new(0.0, -0.5, 0.0)),
        Collider3D::cuboid(10.0, 1.0, 10.0),
    ));
    scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.6, 0.0)),
        RigidBody::dynamic(),
        Collider3D::ball(0.5),
    ));
    scene.spawn((
        Transform::from_position(Vec3::new(3.0, 1.0, 0.0)),
        Collider3D::cuboid(1.0, 1.0, 1.0).on_layer("Props"),
    ));
    scene.spawn((
        Transform::from_position(Vec3::new(-3.0, 1.0, 0.0)),
        Collider3D::ball(1.0).sensor(true),
    ));
    let mut physics = PhysicsWorld3D::new();
    for _ in 0..30 {
        physics.sync_from_scene(&mut scene);
        physics.step(&mut scene, DT);
    }
    let lines = physics.debug_lines();
    let c = colours(&lines);
    let awake = debug_color(0, DebugBody::Dynamic, false, false);
    let asleep = debug_color(0, DebugBody::Dynamic, false, true);
    assert!(
        c.contains(&debug_color(0, DebugBody::Static, false, false)),
        "{c:?}"
    );
    assert!(c.contains(&awake) || c.contains(&asleep), "{c:?}");
    assert!(
        c.contains(&debug_color(1, DebugBody::Static, false, false)),
        "{c:?}"
    );
    assert!(
        c.contains(&debug_color(0, DebugBody::Static, true, false)),
        "{c:?}"
    );
    // The ball rests on the floor: a contact under it.
    assert!(
        lines
            .contacts
            .iter()
            .any(|p| p.y.abs() < 0.05 && p.x.abs() < 0.1 && p.z.abs() < 0.1),
        "{:?}",
        lines.contacts
    );
    // Left alone, the ball falls asleep and dims.
    for _ in 0..400 {
        physics.sync_from_scene(&mut scene);
        physics.step(&mut scene, DT);
    }
    assert!(colours(&physics.debug_lines()).contains(&asleep));

    // 2D: outlines on z = 0.
    let mut scene = SceneWorld::new();
    scene.spawn((
        Transform::from_position(Vec3::new(1.0, 2.0, 0.0)),
        RigidBody::kinematic_position(),
        Collider2D::cuboid(2.0, 1.0),
    ));
    let mut physics = PhysicsWorld2D::new();
    physics.sync_from_scene(&mut scene);
    physics.step(&mut scene, DT);
    let lines = physics.debug_lines();
    assert!(lines.lines.len() >= 4, "{lines:?}");
    assert!(lines.lines.iter().all(|l| l.a.z == 0.0 && l.b.z == 0.0));
    assert_eq!(
        colours(&lines),
        [debug_color(0, DebugBody::Kinematic, false, false)]
    );
    let xs: Vec<f32> = lines.lines.iter().flat_map(|l| [l.a.x, l.b.x]).collect();
    let min = xs.iter().copied().fold(f32::INFINITY, f32::min);
    let max = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(
        (min - 0.0).abs() < 1e-3 && (max - 2.0).abs() < 1e-3,
        "{min} {max}"
    );
}

/// A thin box turned exactly a quarter turn, swept flat into a ball (a
/// case GJK misses in the ball's frame), still hits — with the point and
/// normal on the ball.
#[test]
fn quarter_turned_boxes_hit_balls() {
    let mut scene = SceneWorld::new();
    let coin = scene.spawn((
        Transform::from_position(Vec3::new(3.0, 1.0, 0.0)),
        Collider3D::ball(0.25),
    ));
    let mut physics = PhysicsWorld3D::new();
    physics.sync_from_scene(&mut scene);
    physics.step(&mut scene, DT);
    let snap = physics.collider_snapshot();
    let quarter = std::f32::consts::FRAC_PI_2;
    for rotation in [
        Quat::from_rotation_z(quarter),
        Quat::from_rotation_z(-quarter),
        Quat::from_rotation_y(quarter),
    ] {
        let thin = QueryShape3D::Box {
            half_extents: Vec3::new(1.0, 0.1, 0.1),
            rotation,
        };
        let hit = snap
            .cast_shape(
                &thin,
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::X,
                50.0,
                &RayFilter::everything(),
            )
            .expect("the turned box reaches the ball");
        assert_eq!(hit.entity, coin);
        assert!((hit.distance - 2.65).abs() < 1e-3, "{}", hit.distance);
        assert!(
            near(hit.point, Vec3::new(2.75, 1.0, 0.0)),
            "{:?}",
            hit.point
        );
        assert!(near(hit.normal, Vec3::NEG_X), "{:?}", hit.normal);
    }
}

/// Show Colliders on screen (needs a GPU adapter; skipped without one): a
/// 2D segment from bottom-left to top-right is drawn bottom-left to
/// top-right in y-down pixels, so lines are turned the right way round.
#[test]
fn offscreen_debug_lines_draw_where_the_colliders_are() {
    use automata_renderer::{DrawList, Renderer};
    let size = (64, 64);
    let mut scene = SceneWorld::new();
    scene.spawn((
        Transform::default(),
        Collider2D::segment(Vec2::new(-2.0, -2.0), Vec2::new(2.0, 2.0)),
    ));
    let mut physics = PhysicsWorld2D::new();
    physics.sync_from_scene(&mut scene);
    let lines = physics.debug_lines();
    // Checked before the adapter so it runs without a GPU too.
    assert!(!lines.lines.is_empty(), "no debug lines for the segment");
    let view = glam::Mat4::from_scale(Vec3::new(0.25, 0.25, 0.1));
    for l in &lines.lines {
        let at = automata_physics::debug::project_segment(&view, l.a, l.b, Vec2::new(64.0, 64.0));
        eprintln!(
            "debug line {:?} -> {:?} colour {:?}: pixels {at:?}",
            l.a, l.b, l.color
        );
    }
    let Ok(mut renderer) = pollster::block_on(Renderer::new_offscreen(size)) else {
        eprintln!("no GPU adapter; skipping the debug line render test");
        return;
    };

    let mut draw = DrawList::new();
    // An orthographic view of x and y from -4 to 4 (8 pixels per unit),
    // the origin in the middle.
    draw.set_sprite_view(view);
    let drawn = automata_physics::record_debug_lines(
        &mut draw,
        size,
        &renderer.white_texture(),
        &DebugLines::default(),
        &lines,
    );
    assert!(drawn > 0);
    let target = renderer.create_render_target(size);
    renderer.render_offscreen(&draw, &target);
    let pixels = renderer.read_texture_rgba(&target, size);
    // The brightest channel in a 3×3 patch around pixel (x, y).
    let lit = |x: usize, y: usize| -> u8 {
        let mut best = 0;
        for py in y - 1..=y + 1 {
            for px in x - 1..=x + 1 {
                let o = (py * 64 + px) * 4;
                best = best.max(pixels[o]).max(pixels[o + 1]).max(pixels[o + 2]);
            }
        }
        best
    };
    // A coarse picture of what came out, for CI logs.
    for y in (0..64).step_by(2) {
        let row: String = (0..64)
            .step_by(2)
            .map(|x| {
                let o = (y * 64 + x) * 4;
                match pixels[o].max(pixels[o + 1]).max(pixels[o + 2]) {
                    0..=19 => '.',
                    20..=40 => '+',
                    _ => '#',
                }
            })
            .collect();
        eprintln!("{row}");
    }
    // World (1, 1) and (-1, -1) lie on the segment: pixels (40, 24) and
    // (24, 40). The other diagonal, (1, -1) -> (40, 40), stays dark.
    assert!(lit(40, 24) > 40, "upper right: {}", lit(40, 24));
    assert!(lit(24, 40) > 40, "lower left: {}", lit(24, 40));
    assert!(
        lit(40, 40) < 20,
        "lower right should be dark: {}",
        lit(40, 40)
    );
    assert!(
        lit(24, 24) < 20,
        "upper left should be dark: {}",
        lit(24, 24)
    );
}
