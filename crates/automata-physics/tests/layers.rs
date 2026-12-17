//! Collision layers in both worlds: what touches what, sensors, rays,
//! characters, tilemaps, and changes while running.

use automata_physics::prelude::*;
use automata_scene::{Entity, SceneWorld, Tilemap, Transform};
use glam::Vec3;

const DT: f32 = 1.0 / 60.0;

/// A scene's Physics Settings with these layers and ignored pairs.
fn settings(layers: &[&str], ignore: &[(&str, &str)]) -> PhysicsSettings {
    PhysicsSettings {
        layers: layers.iter().map(ToString::to_string).collect(),
        ignore: ignore
            .iter()
            .map(|(a, b)| ((*a).to_string(), (*b).to_string()))
            .collect(),
        ..PhysicsSettings::default()
    }
}

fn step3(physics: &mut PhysicsWorld3D, scene: &mut SceneWorld, n: usize) -> Vec<PhysicsEvent> {
    let mut events = Vec::new();
    for _ in 0..n {
        physics.sync_from_scene(scene);
        physics.move_characters(scene, DT);
        events.extend(physics.step(scene, DT).collisions);
    }
    events
}

fn step2(physics: &mut PhysicsWorld2D, scene: &mut SceneWorld, n: usize) -> Vec<PhysicsEvent> {
    let mut events = Vec::new();
    for _ in 0..n {
        physics.sync_from_scene(scene);
        physics.move_characters(scene, DT);
        events.extend(physics.step(scene, DT).collisions);
    }
    events
}

fn y(scene: &SceneWorld, e: Entity) -> f32 {
    scene.get::<&Transform>(e).unwrap().position.y
}

fn x(scene: &SceneWorld, e: Entity) -> f32 {
    scene.get::<&Transform>(e).unwrap().position.x
}

fn touched(events: &[PhysicsEvent], a: Entity, b: Entity) -> bool {
    events.iter().any(|e| {
        matches!(e, PhysicsEvent::CollisionStarted { entity_a, entity_b }
            if (*entity_a == a && *entity_b == b) || (*entity_a == b && *entity_b == a))
    })
}

fn ball3(scene: &mut SceneWorld, at: Vec3, collider: Collider3D) -> Entity {
    scene.spawn((Transform::from_position(at), RigidBody::dynamic(), collider))
}

#[test]
fn layers_that_ignore_each_other_pass_through_3d() {
    let mut scene = SceneWorld::new();
    scene.spawn((settings(&["Ghosts", "Props"], &[("Ghosts", "Default")]),));
    let floor = scene.spawn((
        Transform::from_position(Vec3::ZERO),
        Collider3D::cuboid(20.0, 1.0, 20.0),
    ));
    let ghost = ball3(
        &mut scene,
        Vec3::new(-2.0, 3.0, 0.0),
        Collider3D::ball(0.5).on_layer("Ghosts"),
    );
    let prop = ball3(
        &mut scene,
        Vec3::new(2.0, 3.0, 0.0),
        Collider3D::ball(0.5).on_layer("Props"),
    );
    let mut physics = PhysicsWorld3D::new();
    let events = step3(&mut physics, &mut scene, 120);
    assert!(
        y(&scene, ghost) < -2.0,
        "the ghost falls through, y = {}",
        y(&scene, ghost)
    );
    assert!(
        (0.8..1.3).contains(&y(&scene, prop)),
        "the prop lands, y = {}",
        y(&scene, prop)
    );
    assert!(touched(&events, floor, prop) && !touched(&events, floor, ghost));
    assert_eq!(physics.layers().names(), ["Default", "Ghosts", "Props"]);
}

#[test]
fn collides_with_narrows_one_collider_and_works_both_ways() {
    let mut scene = SceneWorld::new();
    scene.spawn((settings(&["Player", "Coins"], &[]),));
    // A coin sensor that only notices the player.
    let coin = scene.spawn((
        Transform::from_position(Vec3::ZERO),
        Collider3D::ball(1.5)
            .sensor(true)
            .on_layer("Coins")
            .colliding_with(&["Player"]),
    ));
    let player = ball3(
        &mut scene,
        Vec3::new(-0.45, 0.0, 0.0),
        Collider3D::ball(0.5).on_layer("Player"),
    );
    let rock = ball3(&mut scene, Vec3::new(0.45, 0.0, 0.0), Collider3D::ball(0.5));
    for e in [player, rock] {
        scene.get::<&mut RigidBody>(e).unwrap().gravity_scale = 0.0;
    }
    let mut physics = PhysicsWorld3D::new();
    let events = step3(&mut physics, &mut scene, 5);
    assert!(touched(&events, coin, player), "{events:?}");
    assert!(!touched(&events, coin, rock), "{events:?}");
    // Default still touches Player and itself.
    assert!(touched(&events, player, rock), "{events:?}");
}

#[test]
fn rays_and_snapshots_see_only_their_layers() {
    let mut scene = SceneWorld::new();
    scene.spawn((settings(&["Glass"], &[]),));
    let glass = scene.spawn((
        Transform::from_position(Vec3::new(2.0, 0.0, 0.0)),
        Collider3D::cuboid(0.2, 4.0, 4.0).on_layer("Glass"),
    ));
    let wall = scene.spawn((
        Transform::from_position(Vec3::new(5.0, 0.0, 0.0)),
        Collider3D::cuboid(0.2, 4.0, 4.0),
    ));
    let mut physics = PhysicsWorld3D::new();
    step3(&mut physics, &mut scene, 1);
    let cast = |filter: &RayFilter| {
        physics
            .cast_ray(Vec3::ZERO, Vec3::X, 50.0, filter)
            .map(|h| h.entity)
    };
    assert_eq!(cast(&RayFilter::everything()), Some(glass));
    assert_eq!(
        cast(&RayFilter::everything().on_layers(&["Default"])),
        Some(wall)
    );
    assert_eq!(
        cast(&RayFilter::everything().on_layers(&["Glass"])),
        Some(glass)
    );
    assert_eq!(cast(&RayFilter::everything().on_layers(&["Nothing"])), None);
    let shape = |filter: &RayFilter| {
        physics
            .cast_shape(
                Shape3D::Ball { radius: 0.3 },
                Vec3::ZERO,
                Vec3::X,
                50.0,
                filter,
            )
            .map(|h| h.entity)
    };
    assert_eq!(
        shape(&RayFilter::everything().on_layers(&["Default"])),
        Some(wall)
    );

    let snap = physics.collider_snapshot();
    let cast = |filter: &RayFilter| {
        snap.cast_ray(Vec3::ZERO, Vec3::X, 50.0, filter)
            .map(|h| h.entity)
    };
    assert_eq!(cast(&RayFilter::everything()), Some(glass));
    assert_eq!(
        cast(&RayFilter::everything().on_layers(&["Default"])),
        Some(wall)
    );
}

#[test]
fn characters_walk_through_what_their_layer_ignores() {
    let mut scene = SceneWorld::new();
    scene.spawn((settings(&["Player", "Bars"], &[("Player", "Bars")]),));
    scene.spawn((
        Transform::from_position(Vec3::new(0.0, -0.5, 0.0)),
        Collider3D::cuboid(40.0, 1.0, 40.0),
    ));
    // Bars the player passes; a wall further on stops it.
    scene.spawn((
        Transform::from_position(Vec3::new(2.0, 1.0, 0.0)),
        Collider3D::cuboid(0.3, 2.0, 6.0).on_layer("Bars"),
    ));
    scene.spawn((
        Transform::from_position(Vec3::new(5.0, 1.0, 0.0)),
        Collider3D::cuboid(0.3, 2.0, 6.0),
    ));
    let hero = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 1.0, 0.0)),
        RigidBody::kinematic_position(),
        Collider3D::capsule(0.4, 0.3).on_layer("Player"),
        CharacterController::new().snap_to_ground(0.3),
        CharacterVelocity::new(Vec3::new(4.0, 0.0, 0.0)),
    ));
    let mut physics = PhysicsWorld3D::new();
    step3(&mut physics, &mut scene, 120);
    let at = x(&scene, hero);
    assert!(
        (4.0..4.9).contains(&at),
        "past the bars, stopped by the wall: x = {at}"
    );
}

#[test]
fn changing_a_layer_while_running_takes_effect() {
    let mut scene = SceneWorld::new();
    scene.spawn((settings(&["Ghosts"], &[("Ghosts", "Default")]),));
    scene.spawn((
        Transform::from_position(Vec3::ZERO),
        Collider3D::cuboid(20.0, 1.0, 20.0),
    ));
    let ball = ball3(&mut scene, Vec3::new(0.0, 2.0, 0.0), Collider3D::ball(0.5));
    let mut physics = PhysicsWorld3D::new();
    step3(&mut physics, &mut scene, 90);
    assert!(y(&scene, ball) > 0.8, "rests on the floor");
    scene.get::<&mut Collider3D>(ball).unwrap().layer = "Ghosts".into();
    step3(&mut physics, &mut scene, 60);
    assert!(
        y(&scene, ball) < 0.0,
        "now falls through, y = {}",
        y(&scene, ball)
    );

    // The table changing works too: once Ghosts touch Default again, a
    // floor below catches it.
    let rest = y(&scene, ball);
    for s in scene.query_mut::<&mut PhysicsSettings>() {
        s.ignore.clear();
    }
    scene.spawn((
        Transform::from_position(Vec3::new(0.0, rest - 3.0, 0.0)),
        Collider3D::cuboid(6.0, 1.0, 6.0),
    ));
    step3(&mut physics, &mut scene, 120);
    let caught = y(&scene, ball) - (rest - 3.0);
    assert!(
        (0.8..1.3).contains(&caught),
        "rests on the lower floor: {caught}"
    );
}

#[test]
fn layers_work_in_2d_with_tilemaps() {
    let mut scene = SceneWorld::new();
    scene.spawn((settings(&["Ground", "Ghosts"], &[("Ghosts", "Ground")]),));
    let mut map = Tilemap::new(10, 1);
    for cx in 0..10 {
        map.set(cx, 0, 1);
    }
    map.collision_layer = "Ground".into();
    let ground = scene.spawn((Transform::from_xy(-5.0, -1.0), map));
    let ball = |scene: &mut SceneWorld, cx: f32, layer: &str| {
        scene.spawn((
            Transform::from_xy(cx, 2.0),
            RigidBody::dynamic(),
            Collider2D::ball(0.4).on_layer(layer),
        ))
    };
    let ghost = ball(&mut scene, -2.0, "Ghosts");
    let crate_ = ball(&mut scene, 2.0, "");
    let mut physics = PhysicsWorld2D::new();
    let events = step2(&mut physics, &mut scene, 120);
    assert!(
        y(&scene, ghost) < -3.0,
        "the ghost falls through the tiles, y = {}",
        y(&scene, ghost)
    );
    assert!(
        y(&scene, crate_) > -0.2,
        "the crate lands, y = {}",
        y(&scene, crate_)
    );
    assert!(touched(&events, ground, crate_) && !touched(&events, ground, ghost));

    let down = |layers: &[&str]| {
        physics
            .cast_ray(
                Vec3::new(2.0, 5.0, 0.0),
                Vec3::NEG_Y,
                20.0,
                &RayFilter::everything().on_layers(layers),
            )
            .map(|h| h.entity)
    };
    assert_eq!(down(&["Ground"]), Some(ground));
    assert_eq!(down(&["Default"]), Some(crate_));
    assert_eq!(down(&["Ghosts"]), None);
}
