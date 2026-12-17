//! H2a in both worlds: kinematic bodies carry what stands on them, moving
//! surfaces (conveyors) drag what touches them, and Force Zones push.

use automata_physics::prelude::*;
use automata_physics::{Falloff, ForceZone, PhysicsSettings};
use automata_scene::{Entity, SceneWorld, Transform};
use glam::{Quat, Vec2, Vec3};

const DT: f32 = 1.0 / 60.0;

fn step3(physics: &mut PhysicsWorld3D, scene: &mut SceneWorld, n: usize) {
    for _ in 0..n {
        physics.sync_from_scene(scene);
        physics.move_characters(scene, DT);
        physics.step(scene, DT);
    }
}

fn step2(physics: &mut PhysicsWorld2D, scene: &mut SceneWorld, n: usize) {
    for _ in 0..n {
        physics.sync_from_scene(scene);
        physics.move_characters(scene, DT);
        physics.step(scene, DT);
    }
}

fn pos(scene: &SceneWorld, e: Entity) -> Vec3 {
    scene.get::<&Transform>(e).unwrap().position
}

fn rot(scene: &SceneWorld, e: Entity) -> Quat {
    scene.get::<&Transform>(e).unwrap().rotation
}

/// Moves a kinematic platform by `step` each step (as a script would).
fn shove(scene: &mut SceneWorld, e: Entity, step: Vec3, turn: Quat) {
    let mut t = scene.get::<&mut Transform>(e).unwrap();
    t.position += step;
    t.rotation = (turn * t.rotation).normalize();
}

fn hero3(scene: &mut SceneWorld, at: Vec3) -> Entity {
    scene.spawn((
        Transform::from_position(at),
        RigidBody::kinematic_position(),
        Collider3D::capsule(0.4, 0.3),
        CharacterController::new().snap_to_ground(0.2),
        // Its script's gravity: always pressing down a little.
        CharacterVelocity::new(Vec3::new(0.0, -2.0, 0.0)),
    ))
}

#[test]
fn conveyors_drag_boxes_along_whichever_way_round_the_pair_is() {
    for belt_first in [true, false] {
        let mut scene = SceneWorld::new();
        let belt = || {
            (
                Transform::from_position(Vec3::new(0.0, -0.5, 0.0)),
                Collider3D::cuboid(40.0, 1.0, 40.0).surface_speed(Vec3::new(2.0, 0.0, 0.0)),
            )
        };
        let crate_ = || {
            (
                Transform::from_position(Vec3::new(0.0, 0.5, 0.0)),
                RigidBody::dynamic(),
                Collider3D::cuboid(1.0, 1.0, 1.0).friction(1.0),
            )
        };
        let b = if belt_first {
            scene.spawn(belt());
            scene.spawn(crate_())
        } else {
            let b = scene.spawn(crate_());
            scene.spawn(belt());
            b
        };
        let mut physics = PhysicsWorld3D::new();
        step3(&mut physics, &mut scene, 120);
        let v = physics.velocity(b);
        assert!(
            (v.x - 2.0).abs() < 0.2 && v.z.abs() < 0.05,
            "rides at the belt's speed (belt first: {belt_first}): {v}"
        );
        assert!(pos(&scene, b).x > 3.0, "{}", pos(&scene, b));
    }
}

#[test]
fn turned_conveyors_run_along_their_own_axes_and_carry_characters() {
    let mut scene = SceneWorld::new();
    // A quarter turn about Y: local +X runs along world -Z.
    scene.spawn((
        Transform::from_position(Vec3::new(0.0, -0.5, 0.0))
            .with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2)),
        Collider3D::cuboid(40.0, 1.0, 40.0).surface_speed(Vec3::new(3.0, 0.0, 0.0)),
    ));
    let hero = hero3(&mut scene, Vec3::new(0.0, 1.0, 0.0));
    let mut physics = PhysicsWorld3D::new();
    step3(&mut physics, &mut scene, 60);
    let p = pos(&scene, hero);
    assert!(
        (p.z + 3.0).abs() < 0.3 && p.x.abs() < 0.05,
        "a second at 3 m/s: {p}"
    );
    assert!(physics.grounded(hero));
}

#[test]
fn lifts_and_ferries_carry_characters() {
    let mut scene = SceneWorld::new();
    let lift = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.0, 0.0)),
        RigidBody::kinematic_position(),
        Collider3D::cuboid(4.0, 0.4, 4.0),
    ));
    let hero = hero3(&mut scene, Vec3::new(0.0, 0.95, 0.0));
    let mut physics = PhysicsWorld3D::new();
    step3(&mut physics, &mut scene, 10);
    let start = pos(&scene, hero);
    assert_eq!(physics.ground_of(hero), Some(lift), "stands on the lift");
    // Up 3 m over a second, then 3 m sideways, then back down.
    for (step, n) in [
        (Vec3::new(0.0, 0.05, 0.0), 60),
        (Vec3::new(0.05, 0.0, 0.0), 60),
        (Vec3::new(0.0, -0.05, 0.0), 60),
    ] {
        for _ in 0..n {
            shove(&mut scene, lift, step, Quat::IDENTITY);
            step3(&mut physics, &mut scene, 1);
            let gap = pos(&scene, hero).y - pos(&scene, lift).y;
            assert!((0.85..1.0).contains(&gap), "stays on top: {gap}");
        }
    }
    let moved = pos(&scene, hero) - start;
    assert!((moved - Vec3::new(3.0, 0.0, 0.0)).length() < 0.1, "{moved}");
    assert!(physics.grounded(hero));
}

#[test]
fn spinning_platforms_carry_and_turn_characters() {
    let mut scene = SceneWorld::new();
    let wheel = scene.spawn((
        Transform::default(),
        RigidBody::kinematic_position(),
        Collider3D::cuboid(12.0, 0.4, 12.0),
    ));
    let hero = hero3(&mut scene, Vec3::new(3.0, 0.95, 0.0));
    let mut physics = PhysicsWorld3D::new();
    step3(&mut physics, &mut scene, 10);
    // A quarter turn about +Y over a second: +X swings to -Z.
    let turn = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2 / 60.0);
    for _ in 0..60 {
        shove(&mut scene, wheel, Vec3::ZERO, turn);
        step3(&mut physics, &mut scene, 1);
    }
    let p = pos(&scene, hero);
    assert!(
        (p - Vec3::new(0.0, p.y, -3.0)).length() < 0.15,
        "swung round: {p}"
    );
    let facing = rot(&scene, hero) * Vec3::X;
    assert!(facing.dot(Vec3::NEG_Z) > 0.98, "turned with it: {facing}");
}

#[test]
fn boxes_ride_kinematic_platforms_by_friction() {
    let mut scene = SceneWorld::new();
    let raft = scene.spawn((
        Transform::default(),
        RigidBody::kinematic_position(),
        Collider3D::cuboid(6.0, 0.4, 6.0).friction(1.0),
    ));
    let b = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.7, 0.0)),
        RigidBody::dynamic(),
        Collider3D::cuboid(1.0, 1.0, 1.0).friction(1.0),
    ));
    let mut physics = PhysicsWorld3D::new();
    step3(&mut physics, &mut scene, 30);
    for _ in 0..90 {
        shove(&mut scene, raft, Vec3::new(0.03, 0.0, 0.0), Quat::IDENTITY);
        step3(&mut physics, &mut scene, 1);
    }
    let dx = pos(&scene, b).x;
    assert!((dx - 2.7).abs() < 0.3, "rode along: {dx}");
}

fn zone3(scene: &mut SceneWorld, at: Vec3, zone: ForceZone) -> Entity {
    scene.spawn((
        Transform::from_position(at),
        Collider3D::cuboid(4.0, 4.0, 4.0).sensor(true),
        zone,
    ))
}

fn ball3(scene: &mut SceneWorld, at: Vec3, density: f32) -> Entity {
    scene.spawn((
        Transform::from_position(at),
        RigidBody::dynamic().gravity_scale(0.0),
        Collider3D::ball(0.25).density(density),
    ))
}

#[test]
fn wind_pushes_light_and_heavy_alike_and_wells_pull_in() {
    let mut scene = SceneWorld::new();
    zone3(&mut scene, Vec3::ZERO, ForceZone::directional(Vec3::X, 3.0));
    zone3(
        &mut scene,
        Vec3::new(20.0, 0.0, 0.0),
        ForceZone::radial(4.0).falloff(Falloff::Linear),
    );
    let pebble = ball3(&mut scene, Vec3::new(-1.0, 0.0, 0.0), 0.2);
    let rock = ball3(&mut scene, Vec3::new(-1.0, 0.0, 1.0), 20.0);
    let drifter = ball3(&mut scene, Vec3::new(21.5, 0.0, 0.0), 1.0);
    let outside = ball3(&mut scene, Vec3::new(10.0, 0.0, 0.0), 1.0);
    let mut physics = PhysicsWorld3D::new();
    step3(&mut physics, &mut scene, 30);
    let (vp, vr) = (physics.velocity(pebble), physics.velocity(rock));
    // 3 m/s² for half a second (the first step finds the new sensor).
    assert!((1.4..1.55).contains(&vp.x), "{vp}");
    assert!((vp - vr).length() < 0.01, "mass doesn't matter: {vp} {vr}");
    assert!(
        physics.velocity(drifter).x < -0.1,
        "pulled toward the centre"
    );
    assert_eq!(physics.velocity(outside), Vec3::ZERO);
}

#[test]
fn jump_pads_launch_once_and_respect_layers_and_switches() {
    let mut scene = SceneWorld::new();
    scene.spawn((
        Transform::from_position(Vec3::new(0.0, -0.5, 0.0)),
        Collider3D::cuboid(40.0, 1.0, 40.0),
    ));
    scene.spawn((PhysicsSettings {
        layers: vec!["Ghosts".to_string()],
        ignore: vec![("Ghosts".to_string(), "Default".to_string())],
        ..PhysicsSettings::default()
    },));
    let pad = |x: f32| {
        (
            Transform::from_position(Vec3::new(x, 0.25, 0.0)),
            Collider3D::cuboid(2.0, 0.5, 2.0).sensor(true),
            ForceZone::impulse(Vec3::Y, 8.0),
        )
    };
    scene.spawn(pad(0.0));
    let off = scene.spawn(pad(10.0));
    scene.get::<&mut ForceZone>(off).unwrap().enabled = false;
    let dropped = |scene: &mut SceneWorld, x: f32, layer: &str| {
        scene.spawn((
            Transform::from_position(Vec3::new(x, 3.0, 0.0)),
            RigidBody::dynamic(),
            Collider3D::ball(0.25).on_layer(layer),
        ))
    };
    let jumper = dropped(&mut scene, 0.0, "");
    let ghost = dropped(&mut scene, 0.2, "Ghosts");
    let dud = dropped(&mut scene, 10.0, "");
    let mut physics = PhysicsWorld3D::new();
    let mut top = 0.0_f32;
    let mut launches = 0;
    let mut was_rising = false;
    for _ in 0..240 {
        step3(&mut physics, &mut scene, 1);
        let vy = physics.velocity(jumper).y;
        if vy > 7.0 && !was_rising {
            launches += 1;
        }
        was_rising = vy > 7.0;
        top = top.max(pos(&scene, jumper).y);
    }
    assert!(top > 3.0, "bounced up off the pad: {top}");
    assert!(launches >= 2, "relaunched each landing: {launches}");
    // The ghost's layer passes through the ground as well, so it falls.
    assert!(
        pos(&scene, ghost).y < 0.0,
        "not launched: {}",
        pos(&scene, ghost)
    );
    assert!(pos(&scene, dud).y < 0.5, "switched off");
}

#[test]
fn characters_read_zone_pushes_and_launches() {
    let mut scene = SceneWorld::new();
    scene.spawn((
        Transform::from_position(Vec3::new(0.0, -0.5, 0.0)),
        Collider3D::cuboid(40.0, 1.0, 40.0),
    ));
    zone3(
        &mut scene,
        Vec3::new(0.0, 1.0, 0.0),
        ForceZone::directional(Vec3::Z, 5.0),
    );
    scene.spawn((
        Transform::from_position(Vec3::new(10.0, 0.25, 0.0)),
        Collider3D::cuboid(2.0, 0.5, 2.0).sensor(true),
        ForceZone::impulse(Vec3::Y, 9.0),
    ));
    let windy = hero3(&mut scene, Vec3::new(0.0, 1.0, 0.0));
    let jumper = hero3(&mut scene, Vec3::new(10.0, 3.0, 0.0));
    let mut physics = PhysicsWorld3D::new();
    let mut launched = None;
    for _ in 0..90 {
        physics.begin_frame();
        step3(&mut physics, &mut scene, 1);
        if let Some(l) = physics.launch(jumper) {
            assert!(launched.is_none(), "once on entering");
            launched = Some(l);
        }
    }
    assert!((physics.zone_force(windy) - Vec3::new(0.0, 0.0, 5.0)).length() < 1e-4);
    assert!(
        pos(&scene, windy).z.abs() < 1e-3,
        "the script moves characters, not the zone"
    );
    assert_eq!(physics.zone_force(jumper), Vec3::ZERO);
    let l = launched.expect("landed on the pad");
    assert!((l - Vec3::new(0.0, 9.0, 0.0)).length() < 1e-4, "{l}");
    physics.begin_frame();
    assert_eq!(physics.launch(jumper), None, "handed out once");
}

#[test]
fn surface_speeds_and_zones_round_trip() {
    let c = Collider3D::cuboid(1.0, 1.0, 1.0).surface_speed(Vec3::new(1.0, 0.0, -2.0));
    let text = ron::to_string(&c).unwrap();
    assert!(text.contains("surface_speed"), "{text}");
    assert_eq!(ron::from_str::<Collider3D>(&text).unwrap(), c);
    let plain = ron::to_string(&Collider3D::ball(1.0)).unwrap();
    assert!(!plain.contains("surface_speed"));
    let z = ForceZone::radial(-3.0).falloff(Falloff::Smooth);
    assert_eq!(
        ron::from_str::<ForceZone>(&ron::to_string(&z).unwrap()).unwrap(),
        z
    );
}

// ---- 2D ----

fn hero2(scene: &mut SceneWorld, at: Vec2) -> Entity {
    scene.spawn((
        Transform::from_position(at.extend(0.0)),
        RigidBody::kinematic_position(),
        Collider2D::capsule(0.4, 0.3),
        CharacterController::new().snap_to_ground(0.2),
        CharacterVelocity::new(Vec3::new(0.0, -2.0, 0.0)),
    ))
}

#[test]
fn conveyors_and_lifts_carry_in_2d() {
    let mut scene = SceneWorld::new();
    scene.spawn((
        Transform::from_position(Vec3::new(0.0, -0.5, 0.0)),
        Collider2D::cuboid(40.0, 1.0).surface_speed(Vec3::new(-2.0, 0.0, 0.0)),
    ));
    let b = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.5, 0.0)),
        RigidBody::dynamic(),
        Collider2D::cuboid(1.0, 1.0).friction(1.0),
    ));
    let lift = scene.spawn((
        Transform::from_position(Vec3::new(30.0, 2.0, 0.0)),
        RigidBody::kinematic_position(),
        Collider2D::cuboid(4.0, 0.4),
    ));
    let hero = hero2(&mut scene, Vec2::new(30.0, 2.95));
    let rider = hero2(&mut scene, Vec2::new(5.0, 0.75));
    let mut physics = PhysicsWorld2D::new();
    step2(&mut physics, &mut scene, 10);
    assert_eq!(physics.ground_of(hero), Some(lift));
    let start = pos(&scene, hero);
    let rider_start = pos(&scene, rider);
    for _ in 0..60 {
        shove(&mut scene, lift, Vec3::new(0.03, 0.05, 0.0), Quat::IDENTITY);
        step2(&mut physics, &mut scene, 1);
    }
    let moved = pos(&scene, hero) - start;
    assert!((moved - Vec3::new(1.8, 3.0, 0.0)).length() < 0.1, "{moved}");
    let v = physics.velocity(b);
    assert!((v.x + 2.0).abs() < 0.2, "the box rides the belt: {v}");
    let rode = pos(&scene, rider).x - rider_start.x;
    assert!((rode + 2.0).abs() < 0.2, "so does a character: {rode}");
}

#[test]
fn zones_push_launch_and_report_in_2d() {
    let mut scene = SceneWorld::new();
    let zone = |at: Vec2, z: ForceZone| {
        (
            Transform::from_position(at.extend(0.0)),
            Collider2D::cuboid(4.0, 4.0).sensor(true),
            z,
        )
    };
    scene.spawn(zone(Vec2::ZERO, ForceZone::directional(Vec3::X, 3.0)));
    scene.spawn(zone(Vec2::new(20.0, 0.0), ForceZone::impulse(Vec3::Y, 6.0)));
    let ball = scene.spawn((
        Transform::from_position(Vec3::new(-1.0, 0.0, 0.0)),
        RigidBody::dynamic().gravity_scale(0.0),
        Collider2D::ball(0.25),
    ));
    let hopper = scene.spawn((
        Transform::from_position(Vec3::new(20.0, 0.0, 0.0)),
        RigidBody::dynamic().gravity_scale(0.0),
        Collider2D::ball(0.25),
    ));
    let hero = hero2(&mut scene, Vec2::new(0.5, 1.0));
    let mut physics = PhysicsWorld2D::new();
    physics.begin_frame();
    step2(&mut physics, &mut scene, 30);
    let v = physics.velocity(ball);
    assert!((1.4..1.55).contains(&v.x) && v.y.abs() < 1e-4, "{v}");
    let v = physics.velocity(hopper);
    assert!((v.y - 6.0).abs() < 0.05, "launched: {v}");
    assert!((physics.zone_force(hero) - Vec3::new(3.0, 0.0, 0.0)).length() < 1e-4);
    assert_eq!(physics.launch(hero), None);
}
