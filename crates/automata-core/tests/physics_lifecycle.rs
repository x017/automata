//! Physics steps inside the engine's headless loop.

use automata_core::{EngineConfig, WindowMode};
use automata_physics::prelude::*;
use automata_scene::Transform;
use glam::Vec3;

#[test]
fn ball_falls_and_lands_inside_headless_loop() {
    let config = EngineConfig {
        window_mode: WindowMode::Headless,
        target_fps: None,
        ..EngineConfig::default()
    };
    let mut app = automata_core::Application::new(config);

    let floor = app.world_mut().scene_mut().spawn((
        Transform::from_position(Vec3::ZERO),
        RigidBody::fixed(),
        Collider3D::cuboid(20.0, 1.0, 20.0),
    ));
    let ball = app.world_mut().scene_mut().spawn((
        Transform::from_position(Vec3::new(0.0, 3.0, 0.0)),
        RigidBody::dynamic(),
        Collider3D::ball(0.5),
    ));
    let _ = floor;

    app.run(|ctx| {
        if ctx.time().frame_count() >= 120 {
            ctx.request_quit();
        }
    })
    .unwrap();

    let y = app
        .world()
        .scene()
        .world()
        .get::<&Transform>(ball)
        .unwrap()
        .position
        .y;
    assert!(y > 0.8 && y < 1.3, "ball should rest on the floor, y = {y}");
}

#[test]
fn hit_volumes_report_through_the_event_queue() {
    use automata_physics::{HitEvent, HitVolume};
    let config = EngineConfig {
        window_mode: WindowMode::Headless,
        target_fps: None,
        ..EngineConfig::default()
    };
    let mut app = automata_core::Application::new(config);
    let post = app.world_mut().scene_mut().spawn((
        Transform::from_position(Vec3::ZERO),
        Collider3D::cuboid(0.05, 2.0, 2.0),
    ));
    let fist = app.world_mut().scene_mut().spawn((
        Transform::from_position(Vec3::new(-3.0, 0.0, 0.0)),
        HitVolume::sphere(0.1).named("jab").active(true),
    ));
    let mut seen: Vec<(automata_scene::Entity, String)> = Vec::new();
    let mut last_seq = 0;
    app.run(|ctx| {
        // Events stay readable for two frames: `seq` tells new ones apart.
        for e in ctx.events().read::<HitEvent>() {
            assert_eq!(e.entity, fist);
            if e.hit.seq > last_seq {
                last_seq = e.hit.seq;
                seen.push((e.hit.other, e.hit.volume.clone()));
            }
        }
        // A metre a frame: far more than the fist's size.
        if let Ok(mut t) = ctx.scene().world_mut().get::<&mut Transform>(fist) {
            t.position.x += 1.0;
        }
        if ctx.time().frame_count() >= 8 {
            ctx.request_quit();
        }
    })
    .unwrap();
    assert_eq!(seen, [(post, "jab".to_string())]);
}
