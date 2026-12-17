//! Character Motors in real physics worlds: they walk at their speed on
//! tiled floors, jump, turn, take coyote jumps off ledges and get launched
//! by jump pads, in 3D and 2D.

use automata_physics::prelude::*;
use automata_physics::ForceZone;
use automata_scene::{SceneWorld, Transform};
use glam::Vec3;

const DT: f32 = 1.0 / 60.0;

fn position(scene: &SceneWorld, entity: automata_scene::Entity) -> Vec3 {
    scene.get::<&Transform>(entity).unwrap().position
}

fn motor(
    scene: &mut SceneWorld,
    entity: automata_scene::Entity,
) -> hecs::RefMut<'_, CharacterMotor> {
    scene.get::<&mut CharacterMotor>(entity).unwrap()
}

/// A tiled floor 1 m tiles from x = -4 to 24 (z -4 to 4), and a capsule
/// character with a motor (and no velocity of its own) standing at the
/// origin. `ledge`: the floor ends at x = 3.
fn yard(ledge: bool) -> (SceneWorld, automata_scene::Entity) {
    let mut scene = SceneWorld::new();
    for i in -4..(if ledge { 3 } else { 24 }) {
        for k in -4..4 {
            scene.spawn((
                Transform::from_position(Vec3::new(i as f32 + 0.5, -0.5, k as f32 + 0.5)),
                RigidBody::fixed(),
                Collider3D::cuboid(1.0, 1.0, 1.0),
            ));
        }
    }
    let hero = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 1.05, 0.0)),
        RigidBody::kinematic_position(),
        Collider3D::capsule(0.5, 0.5),
        CharacterController::new().snap_to_ground(0.3),
        CharacterMotor::default(),
    ));
    (scene, hero)
}

fn step(physics: &mut PhysicsWorld3D, scene: &mut SceneWorld, dt: f32) {
    physics.sync_from_scene(scene);
    physics.move_characters(scene, dt);
    physics.step(scene, dt);
}

#[test]
fn a_motor_walks_its_character_at_its_speed_and_turns_it() {
    let (mut scene, hero) = yard(false);
    let mut physics = PhysicsWorld3D::new();
    for _ in 0..30 {
        step(&mut physics, &mut scene, DT);
    }
    assert!(physics.grounded(hero), "it landed");
    motor(&mut scene, hero).move_towards(1.0, 0.0);
    // Up to speed in a quarter second...
    for _ in 0..15 {
        step(&mut physics, &mut scene, DT);
    }
    let start = position(&scene, hero);
    let mut slowest = f32::MAX;
    let mut last = start;
    for _ in 0..120 {
        step(&mut physics, &mut scene, DT);
        let now = position(&scene, hero);
        slowest = slowest.min((now.x - last.x) / DT);
        last = now;
        assert!(physics.grounded(hero), "it stays on the tiles");
    }
    // ... then 5 m/s, every step, over the tile seams.
    let speed = (last.x - start.x) / 2.0;
    assert!((speed - 5.0).abs() < 0.05, "{speed} m/s");
    assert!(slowest > 4.75, "a step slowed to {slowest} m/s");
    // Facing +X: a quarter turn clockwise (forward is -Z).
    let yaw = scene
        .get::<&Transform>(hero)
        .unwrap()
        .rotation
        .to_euler(glam::EulerRot::YXZ)
        .0;
    assert!((yaw + std::f32::consts::FRAC_PI_2).abs() < 1e-3, "{yaw}");
    // The motor set its velocity (it had none).
    let v = scene.get::<&CharacterVelocity>(hero).unwrap().velocity;
    assert!((v.x - 5.0).abs() < 1e-4, "{v:?}");
}

#[test]
fn it_walks_the_same_at_any_physics_rate() {
    // Hold "right" for one second, let go, and see where it stops.
    let walked = |hz: u16| {
        let (mut scene, hero) = yard(false);
        let mut physics = PhysicsWorld3D::new();
        let dt = 1.0 / f32::from(hz);
        for _ in 0..(usize::from(hz) / 2) {
            step(&mut physics, &mut scene, dt);
        }
        let start = position(&scene, hero).x;
        motor(&mut scene, hero).move_towards(1.0, 0.0);
        for _ in 0..usize::from(hz) {
            step(&mut physics, &mut scene, dt);
        }
        motor(&mut scene, hero).move_towards(0.0, 0.0);
        for _ in 0..(usize::from(hz) / 2) {
            step(&mut physics, &mut scene, dt);
        }
        position(&scene, hero).x - start
    };
    let (at60, at120) = (walked(60), walked(120));
    // 5 m/s for a second, minus easing in (1/16 s), plus sliding to a stop.
    assert!((at60 - 5.0).abs() < 0.15, "{at60} m");
    assert!(
        (at60 - at120).abs() < 0.03,
        "60 Hz {at60} m, 120 Hz {at120} m"
    );
}

#[test]
fn it_jumps_lands_and_takes_a_coyote_jump_off_a_ledge() {
    let (mut scene, hero) = yard(true);
    let mut physics = PhysicsWorld3D::new();
    for _ in 0..30 {
        step(&mut physics, &mut scene, DT);
    }
    let ground = position(&scene, hero).y;
    // A jump: 7 m/s against 20 m/s² is about 1.2 m.
    motor(&mut scene, hero).jump();
    let mut top: f32 = 0.0;
    let mut landed = None;
    for i in 0..60 {
        step(&mut physics, &mut scene, DT);
        top = top.max(position(&scene, hero).y - ground);
        if i > 5 && landed.is_none() && physics.grounded(hero) {
            landed = Some(i);
        }
    }
    assert!((top - 1.2).abs() < 0.1, "{top} m");
    assert!(landed.is_some_and(|i| (38..48).contains(&i)), "{landed:?}");
    // Walk off the ledge at x = 3, and jump a moment later: it still jumps.
    motor(&mut scene, hero).move_towards(1.0, 0.0);
    let mut left = None;
    for i in 0..120 {
        step(&mut physics, &mut scene, DT);
        if !physics.grounded(hero) && left.is_none() && position(&scene, hero).x > 2.5 {
            left = Some(i);
            break;
        }
    }
    assert!(left.is_some(), "it walked off");
    step(&mut physics, &mut scene, DT);
    step(&mut physics, &mut scene, DT);
    motor(&mut scene, hero).jump();
    let before = position(&scene, hero).y;
    for _ in 0..8 {
        step(&mut physics, &mut scene, DT);
    }
    assert!(
        position(&scene, hero).y > before + 0.3,
        "a coyote jump, 3 steps after the ledge"
    );
}

#[test]
fn a_jump_pad_launches_a_motor_character() {
    let (mut scene, hero) = yard(false);
    scene.spawn((
        Transform::from_position(Vec3::new(3.0, 0.5, 0.0)),
        Collider3D::cuboid(1.0, 1.0, 1.0).sensor(true),
        ForceZone::impulse(Vec3::Y, 12.0),
    ));
    let mut physics = PhysicsWorld3D::new();
    for _ in 0..30 {
        physics.begin_frame();
        step(&mut physics, &mut scene, DT);
    }
    let ground = position(&scene, hero).y;
    motor(&mut scene, hero).move_towards(1.0, 0.0);
    let mut top: f32 = 0.0;
    for _ in 0..120 {
        physics.begin_frame();
        step(&mut physics, &mut scene, DT);
        top = top.max(position(&scene, hero).y - ground);
    }
    // 12 m/s up against 20 m/s²: 3.6 m, far above a 1.2 m jump.
    assert!(top > 3.0, "{top} m");
}

#[test]
fn a_2d_motor_runs_along_x_and_jumps() {
    let mut scene = SceneWorld::new();
    for i in -4..24 {
        scene.spawn((
            Transform::from_position(Vec3::new(i as f32, -0.5, 0.0)),
            RigidBody::fixed(),
            Collider2D::cuboid(1.0, 1.0),
        ));
    }
    let hero = scene.spawn((
        Transform::from_position(Vec3::new(0.2, 0.9, 0.0)),
        RigidBody::kinematic_position(),
        Collider2D::cuboid(0.4, 0.8),
        CharacterController::new().snap_to_ground(0.3),
        CharacterMotor::platformer(),
    ));
    let mut physics = PhysicsWorld2D::new();
    let step2 = |physics: &mut PhysicsWorld2D, scene: &mut SceneWorld| {
        physics.sync_from_scene(scene);
        physics.move_characters(scene, DT);
        physics.step(scene, DT);
    };
    for _ in 0..30 {
        step2(&mut physics, &mut scene);
    }
    assert!(physics.grounded(hero));
    // Asked to go right and "into the screen": only right counts.
    motor(&mut scene, hero).move_towards(1.0, 1.0);
    for _ in 0..15 {
        step2(&mut physics, &mut scene);
    }
    let start = position(&scene, hero);
    for _ in 0..60 {
        step2(&mut physics, &mut scene);
    }
    let end = position(&scene, hero);
    assert!(
        ((end.x - start.x) - 6.0).abs() < 0.1,
        "{start:?} -> {end:?}"
    );
    assert_eq!(end.z, 0.0);
    // A jump: 11 m/s against 28 m/s² is about 2.2 m.
    let ground = end.y;
    motor(&mut scene, hero).jump();
    let mut top: f32 = 0.0;
    for _ in 0..60 {
        step2(&mut physics, &mut scene);
        top = top.max(position(&scene, hero).y - ground);
    }
    assert!((top - 2.16).abs() < 0.15, "{top} m");
    // A 2D character never turns.
    let r = scene.get::<&Transform>(hero).unwrap().rotation;
    assert!(r.abs_diff_eq(glam::Quat::IDENTITY, 1e-6), "{r:?}");
}
