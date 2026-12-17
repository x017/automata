//! H1d: polygons (convex or not), segments and polylines in the 2D world,
//! and tilemaps colliding as outlines instead of boxes.

use automata_physics::prelude::*;
use automata_physics::RayFilter;
use automata_scene::{Entity, SceneWorld, Tilemap, Transform};
use glam::{Vec2, Vec3};

const DT: f32 = 1.0 / 60.0;

fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

fn pos(scene: &SceneWorld, e: Entity) -> Vec3 {
    scene.get::<&Transform>(e).unwrap().position
}

fn step(physics: &mut PhysicsWorld2D, scene: &mut SceneWorld, n: usize) {
    for _ in 0..n {
        physics.sync_from_scene(scene);
        physics.step(scene, DT);
    }
}

/// A ball rolled at 8 u/s across the top of an overhang: the bottom row is
/// filled only on the left, so boxes would meet in a seam under the ball.
/// Returns the largest upward speed while crossing and the final x.
fn roll_over_overhang(ground: impl FnOnce(&mut SceneWorld)) -> (f32, f32) {
    let mut scene = SceneWorld::new();
    ground(&mut scene);
    let ball = scene.spawn((
        Transform::from_xy(6.0, 2.46),
        RigidBody::dynamic(),
        Collider2D::ball(0.45).friction(0.0),
    ));
    let mut physics = PhysicsWorld2D::new();
    let mut bump = 0.0f32;
    for i in 0..150 {
        physics.sync_from_scene(&mut scene);
        if i == 1 {
            physics.set_velocity(ball, Vec3::new(8.0, 0.0, 0.0));
        }
        physics.step(&mut scene, DT);
        let x = pos(&scene, ball).x;
        if i > 5 && (8.0..12.0).contains(&x) {
            bump = bump.max(physics.velocity(ball).y);
        }
    }
    (bump, pos(&scene, ball).x)
}

#[test]
fn tilemaps_collide_as_outlines_without_seams() {
    let mut map = Tilemap::new(20, 2);
    for x in 0..20 {
        map.set(x, 1, 1);
    }
    for x in 0..10 {
        map.set(x, 0, 1);
    }
    // What the cells used to make: two boxes meeting at x = 10 on top.
    assert_eq!(map.solid_boxes(), vec![[0, 0, 10, 2], [10, 1, 20, 2]]);
    let (box_bump, box_x) = roll_over_overhang(|scene| {
        for (x0, y0, x1, y1) in [(0.0, 0.0, 10.0, 2.0), (10.0, 1.0, 20.0, 2.0)] {
            scene.spawn((
                Transform::from_xy(f32::midpoint(x0, x1), f32::midpoint(y0, y1)),
                Collider2D::cuboid(x1 - x0, y1 - y0),
            ));
        }
    });
    let (outline_bump, outline_x) = roll_over_overhang(|scene| {
        scene.spawn((Transform::from_xy(0.0, 0.0), map));
    });
    assert!(
        box_bump > 0.5,
        "boxes catch the ball on the seam: {box_bump}"
    );
    assert!(outline_bump < 0.05, "the outline doesn't: {outline_bump}");
    assert!(outline_x > box_x + 0.2, "{outline_x} vs {box_x}");
}

#[test]
fn concave_polygons_fall_and_rest_on_segments() {
    let mut scene = SceneWorld::new();
    scene.spawn((
        Transform::from_xy(0.0, 0.0),
        Collider2D::segment(v(-20.0, 0.0), v(20.0, 0.0)),
    ));
    // An L, its corner at the origin: 3 square units.
    let l = vec![
        v(0.0, 0.0),
        v(2.0, 0.0),
        v(2.0, 1.0),
        v(1.0, 1.0),
        v(1.0, 2.0),
        v(0.0, 2.0),
    ];
    let body = scene.spawn((
        Transform::from_xy(0.0, 4.0),
        RigidBody::dynamic().locking_rotation(false, false, true),
        Collider2D::polygon(l),
    ));
    let mut physics = PhysicsWorld2D::new();
    step(&mut physics, &mut scene, 120);
    let y = pos(&scene, body).y;
    assert!(y.abs() < 0.05, "resting on the line: {y}");
    // It's solid: a ray from the side stops at its edge, not its corner.
    let hit = physics
        .cast_ray(
            Vec3::new(-5.0, 1.5, 0.0),
            Vec3::X,
            20.0,
            &RayFilter::default(),
        )
        .unwrap();
    assert_eq!(hit.entity, body);
    assert!(
        (hit.point.x - pos(&scene, body).x).abs() < 0.02,
        "{:?}",
        hit.point
    );
    let hit = physics
        .cast_ray(
            Vec3::new(5.0, 1.5, 0.0),
            -Vec3::X,
            20.0,
            &RayFilter::default(),
        )
        .unwrap();
    assert!(
        (hit.point.x - (pos(&scene, body).x + 1.0)).abs() < 0.02,
        "the notch is empty: {:?}",
        hit.point
    );
}

#[test]
fn balls_roll_down_polyline_hills() {
    let mut scene = SceneWorld::new();
    let hill = vec![
        v(-12.0, 6.0),
        v(-6.0, 2.0),
        v(0.0, 0.0),
        v(12.0, 0.0),
        v(14.0, 8.0),
    ];
    scene.spawn((
        Transform::from_xy(0.0, 0.0),
        Collider2D::polyline(hill, false),
    ));
    let ball = scene.spawn((
        Transform::from_xy(-10.0, 6.5),
        RigidBody::dynamic(),
        Collider2D::ball(0.5),
    ));
    let mut physics = PhysicsWorld2D::new();
    step(&mut physics, &mut scene, 90);
    let p = pos(&scene, ball);
    assert!(
        p.x > -8.0 && p.y < 5.0 && physics.velocity(ball).x > 1.0,
        "rolling down the slope: {p:?}"
    );
    step(&mut physics, &mut scene, 600);
    let p = pos(&scene, ball);
    assert!(
        p.x > -12.0 && p.x < 14.0 && p.y > 0.45 && p.y < 6.6,
        "still in the valley: {p:?}"
    );
}

#[test]
fn closed_polylines_are_hollow_walls() {
    let mut scene = SceneWorld::new();
    let square = vec![v(-5.0, -5.0), v(5.0, -5.0), v(5.0, 5.0), v(-5.0, 5.0)];
    scene.spawn((
        Transform::from_xy(0.0, 0.0),
        Collider2D::polyline(square, true).restitution(1.0),
    ));
    let ball = scene.spawn((
        Transform::from_xy(0.0, 0.0),
        RigidBody::dynamic().gravity_scale(0.0),
        Collider2D::ball(0.5).restitution(1.0).friction(0.0),
    ));
    let mut physics = PhysicsWorld2D::new();
    physics.sync_from_scene(&mut scene);
    physics.set_velocity(ball, Vec3::new(13.0, 7.0, 0.0));
    step(&mut physics, &mut scene, 300);
    let p = pos(&scene, ball);
    assert!(p.x.abs() < 4.6 && p.y.abs() < 4.6, "still inside: {p:?}");
    assert!(physics.velocity(ball).length() > 10.0, "bouncing round");
}

#[test]
fn shapes_that_cant_collide_fall_back_and_say_why() {
    let line = Shape2D::Polygon {
        points: vec![v(0.0, 0.0), v(1.0, 1.0), v(2.0, 2.0)],
    };
    assert!(line.problem().unwrap().contains("one line"));
    let two = Shape2D::Polygon {
        points: vec![v(0.0, 0.0), v(1.0, 1.0)],
    };
    assert!(two.problem().unwrap().contains("at least 3"));
    let dot = Shape2D::Segment {
        a: v(1.0, 1.0),
        b: v(1.0, 1.0),
    };
    assert!(dot.problem().is_some());
    assert!(Shape2D::Polyline {
        points: vec![v(0.0, 0.0)],
        closed: false
    }
    .problem()
    .is_some());
    assert!(
        Collider2D::polygon(vec![v(0.0, 0.0), v(1.0, 0.0), v(0.0, 1.0)])
            .shape
            .problem()
            .is_none()
    );
    // They still spawn (as a small circle) instead of failing.
    let mut scene = SceneWorld::new();
    let e = scene.spawn((
        Transform::from_xy(0.0, 0.0),
        RigidBody::dynamic(),
        Collider2D::new(two),
    ));
    let mut physics = PhysicsWorld2D::new();
    step(&mut physics, &mut scene, 2);
    assert_eq!(physics.body_count(), 1);
    assert!(pos(&scene, e).y < 0.0, "falls");
}

#[test]
fn shapes_save_and_load_and_cast() {
    for collider in [
        Collider2D::polygon(vec![v(0.0, 0.0), v(1.0, 0.0), v(0.5, 1.0)]),
        Collider2D::segment(v(-1.0, 0.0), v(1.0, 0.5)),
        Collider2D::polyline(vec![v(0.0, 0.0), v(1.0, 0.0), v(2.0, 1.0)], true),
    ] {
        let text = ron::to_string(&collider).unwrap();
        let back: Collider2D = ron::from_str(&text).unwrap();
        assert_eq!(back, collider, "{text}");
    }
    let old: Collider2D = ron::from_str("(shape: Polyline(points: [(0.0, 0.0), (1.0, 0.0)]), density: 1.0, friction: 0.5, restitution: 0.0, sensor: false, enabled: true)").unwrap();
    assert_eq!(
        old.shape,
        Shape2D::Polyline {
            points: vec![v(0.0, 0.0), v(1.0, 0.0)],
            closed: false
        }
    );

    let mut scene = SceneWorld::new();
    let ground = scene.spawn((
        Transform::from_xy(0.0, 0.0),
        Collider2D::segment(v(-10.0, 0.0), v(10.0, 0.0)),
    ));
    let mut physics = PhysicsWorld2D::new();
    step(&mut physics, &mut scene, 1);
    let triangle = Shape2D::Polygon {
        points: vec![v(-0.5, -0.5), v(0.5, -0.5), v(0.0, 0.5)],
    };
    let hit = physics
        .cast_shape(
            &triangle,
            Vec3::new(0.0, 5.0, 0.0),
            -Vec3::Y,
            10.0,
            &RayFilter::default(),
        )
        .unwrap();
    assert_eq!(hit.entity, ground);
    assert!((hit.distance - 4.5).abs() < 0.02, "{}", hit.distance);
}
