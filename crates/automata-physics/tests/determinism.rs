//! H3a: the same inputs give the same bits, and a restored world steps on
//! exactly as it did the first time.

use automata_physics::determinism::{self, CheckRun};
use automata_physics::prelude::*;
use automata_scene::{Name, SceneWorld, Transform};
use glam::Vec3;

/// The hero's fall speed lives in the scene, not the physics world: a
/// test that rewinds physics rewinds it too (a game's replay would).
fn hero_velocity(check: &CheckRun) -> Vec3 {
    let mut q = check.scene.query::<(&Name, &CharacterVelocity)>();
    q.iter()
        .find(|(n, _)| n.0 == "Hero")
        .map(|(_, v)| v.velocity)
        .unwrap()
}

fn set_hero_velocity(check: &mut CheckRun, velocity: Vec3) {
    let mut q = check.scene.query::<(&Name, &mut CharacterVelocity)>();
    for (n, v) in &mut q {
        if n.0 == "Hero" {
            v.velocity = velocity;
        }
    }
}

#[test]
fn the_check_gives_the_same_hash_every_run() {
    let a = determinism::run(240);
    let b = determinism::run(240);
    assert_eq!(a, b);
    assert!(a.bodies > 40, "{a:?}");
    // And it depends on how long it ran.
    assert_ne!(a.hash, determinism::run(239).hash);
}

#[test]
fn the_expected_hash_is_the_committed_one() {
    let expected = include_str!("../../../tests/determinism/expected.txt");
    let line = expected
        .lines()
        .find(|l| !l.starts_with('#') && !l.trim().is_empty())
        .unwrap()
        .trim();
    let result = determinism::run(determinism::DEFAULT_STEPS);
    let got = automata_physics::hash_hex(result.hash);
    println!("determinism check: {got} ({} bodies)", result.bodies);
    assert_eq!(
        got, line,
        "the physics changed: if on purpose, put {got} in tests/determinism/expected.txt"
    );
}

#[test]
fn a_restored_world_steps_on_bit_for_bit() {
    let mut check = CheckRun::new();
    // Past the check's spawns and despawns (scene changes a physics
    // restore doesn't undo).
    for _ in 0..340 {
        check.step();
    }
    let saved3 = check.world3d.save_state();
    let saved2 = check.world2d.save_state();
    let hero = hero_velocity(&check);
    let at_save = check.hash();
    assert_eq!(saved3.step(), 340);
    assert_eq!(saved2.step(), 340);

    for _ in 0..120 {
        check.step();
    }
    let first = check.hash();
    assert_ne!(first, at_save);

    check.world3d.restore_state(&saved3, &mut check.scene);
    check.world2d.restore_state(&saved2, &mut check.scene);
    set_hero_velocity(&mut check, hero);
    assert_eq!(check.hash(), at_save, "restore puts back every body");
    assert_eq!(check.world3d.steps(), 340);
    for _ in 0..120 {
        check.step();
    }
    assert_eq!(check.hash(), first, "and stepping on repeats the run");
}

#[test]
fn restoring_where_you_are_changes_nothing() {
    // A fresh pipeline (what a restore makes) steps like the old one.
    let mut a = CheckRun::new();
    let mut b = CheckRun::new();
    for _ in 0..100 {
        a.step();
        b.step();
    }
    let s3 = b.world3d.save_state();
    let s2 = b.world2d.save_state();
    b.world3d.restore_state(&s3, &mut b.scene);
    b.world2d.restore_state(&s2, &mut b.scene);
    for _ in 0..200 {
        a.step();
        b.step();
    }
    assert_eq!(a.hash(), b.hash());
}

#[test]
fn restore_writes_poses_back_and_new_entities_get_fresh_bodies() {
    let mut scene = SceneWorld::new();
    scene.spawn((
        Transform::from_position(Vec3::new(0.0, -0.5, 0.0)),
        Collider3D::cuboid(20.0, 1.0, 20.0),
    ));
    let ball = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 5.0, 0.0)),
        RigidBody::dynamic(),
        Collider3D::ball(0.5),
    ));
    let mut physics = PhysicsWorld3D::new();
    physics.sync_from_scene(&mut scene);
    physics.step(&mut scene, determinism::DT);
    let saved = physics.save_state();
    let y0 = scene.get::<&Transform>(ball).unwrap().position.y;
    for _ in 0..30 {
        physics.sync_from_scene(&mut scene);
        physics.step(&mut scene, determinism::DT);
    }
    let late = scene.spawn((
        Transform::from_position(Vec3::new(3.0, 5.0, 0.0)),
        RigidBody::dynamic(),
        Collider3D::ball(0.5),
    ));
    physics.sync_from_scene(&mut scene);
    assert_eq!(physics.body_count(), 3);
    assert!(scene.get::<&Transform>(ball).unwrap().position.y < y0 - 0.5);

    physics.restore_state(&saved, &mut scene);
    assert!((scene.get::<&Transform>(ball).unwrap().position.y - y0).abs() < 1e-6);
    assert_eq!(physics.steps(), 1);
    assert_eq!(physics.body_count(), 2, "the late ball wasn't there then");
    physics.sync_from_scene(&mut scene);
    assert_eq!(
        physics.body_count(),
        3,
        "and is built again at the next sync"
    );
    assert!(scene.get::<&Transform>(late).is_ok());
}
