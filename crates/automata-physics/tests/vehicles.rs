//! H2b: vehicles drive, steer, brake and report their wheels, in 3D on
//! Rapier's ray-cast vehicle and in 2D as top-down cars.

use automata_physics::prelude::*;
use automata_physics::VehicleEdit;
use automata_scene::{Attachment, Entity, Name, SceneWorld, Transform};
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

fn state(scene: &SceneWorld, e: Entity) -> VehicleState {
    (*scene.get::<&VehicleState>(e).unwrap()).clone()
}

fn set(scene: &mut SceneWorld, e: Entity, edit: VehicleEdit) {
    edit.apply(&mut scene.get::<&mut Vehicle>(e).unwrap());
}

/// A floor and a kart resting on it, facing -Z.
fn kart_scene() -> (SceneWorld, Entity) {
    let mut scene = SceneWorld::new();
    scene.spawn((
        Transform::from_position(Vec3::new(0.0, -0.5, 0.0)),
        Collider3D::cuboid(400.0, 1.0, 400.0),
    ));
    let kart = scene.spawn((
        Name::new("Kart"),
        Transform::from_position(Vec3::new(0.0, 0.7, 0.0)),
        RigidBody::dynamic(),
        Collider3D::cuboid(1.2, 0.3, 1.8),
        Vehicle::four_wheels(1.2, 1.6, 0.2, 0.3),
    ));
    (scene, kart)
}

#[test]
fn karts_settle_on_their_wheels() {
    let (mut scene, kart) = kart_scene();
    let mut physics = PhysicsWorld3D::new();
    step3(&mut physics, &mut scene, 120);
    let s = state(&scene, kart);
    assert!(s.grounded && s.wheels.iter().all(|w| w.contact), "{s:?}");
    assert!(s.speed.abs() < 0.05, "at rest: {s:?}");
    let y = pos(&scene, kart).y;
    // Wheel centres 0.2 below the chassis, radius 0.3, a little sag.
    assert!(y > 0.35 && y < 0.55, "rides on its suspension: {y}");
    for w in &s.wheels {
        assert!(w.suspension < 0.3 && w.suspension > 0.15, "sags: {w:?}");
    }
}

#[test]
fn throttle_drives_forward_to_the_top_speed_and_brakes_stop() {
    let (mut scene, kart) = kart_scene();
    let mut physics = PhysicsWorld3D::new();
    step3(&mut physics, &mut scene, 60);
    set(
        &mut scene,
        kart,
        VehicleEdit {
            throttle: Some(1.0),
            ..VehicleEdit::default()
        },
    );
    step3(&mut physics, &mut scene, 60);
    let s = state(&scene, kart);
    assert!(s.speed > 6.0, "accelerates at about 12 m/s²: {s:?}");
    assert!(
        pos(&scene, kart).z < -3.0,
        "toward -Z: {:?}",
        pos(&scene, kart)
    );
    assert!(s.wheels.iter().all(|w| w.spin > 5.0), "wheels roll: {s:?}");
    step3(&mut physics, &mut scene, 240);
    let s = state(&scene, kart);
    assert!(
        s.speed > 17.0 && s.speed < 20.5,
        "tops out at 20: {}",
        s.speed
    );
    set(
        &mut scene,
        kart,
        VehicleEdit {
            throttle: Some(0.0),
            brake: Some(1.0),
            ..VehicleEdit::default()
        },
    );
    step3(&mut physics, &mut scene, 150);
    let s = state(&scene, kart);
    assert!(s.speed.abs() < 0.3, "brakes stop it: {}", s.speed);
    let up = scene.get::<&Transform>(kart).unwrap().rotation * Vec3::Y;
    assert!(up.y > 0.95, "stays upright: {up:?}");
}

#[test]
fn steering_turns_right_and_left() {
    for (steer, right) in [(1.0, true), (-1.0, false)] {
        let (mut scene, kart) = kart_scene();
        let mut physics = PhysicsWorld3D::new();
        step3(&mut physics, &mut scene, 60);
        set(
            &mut scene,
            kart,
            VehicleEdit {
                throttle: Some(0.6),
                steer: Some(steer),
                ..VehicleEdit::default()
            },
        );
        step3(&mut physics, &mut scene, 90);
        let s = state(&scene, kart);
        assert!((s.steering - steer).abs() < 1e-3, "full lock: {s:?}");
        assert!(s.wheels[0].steer * steer > 0.4, "front wheels turn: {s:?}");
        assert!(s.wheels[2].steer.abs() < 1e-6, "rear wheels don't");
        let p = pos(&scene, kart);
        let forward = scene.get::<&Transform>(kart).unwrap().rotation * Vec3::NEG_Z;
        if right {
            assert!(
                p.x > 0.5 && forward.x > 0.3,
                "turned right: {p:?} {forward:?}"
            );
        } else {
            assert!(
                p.x < -0.5 && forward.x < -0.3,
                "turned left: {p:?} {forward:?}"
            );
        }
        let up = scene.get::<&Transform>(kart).unwrap().rotation * Vec3::Y;
        assert!(up.y > 0.9, "stays upright: {up:?}");
    }
}

#[test]
fn reverse_backs_up_slowly_and_letting_go_coasts() {
    let (mut scene, kart) = kart_scene();
    let mut physics = PhysicsWorld3D::new();
    step3(&mut physics, &mut scene, 60);
    set(
        &mut scene,
        kart,
        VehicleEdit {
            throttle: Some(-1.0),
            ..VehicleEdit::default()
        },
    );
    step3(&mut physics, &mut scene, 240);
    let s = state(&scene, kart);
    assert!(
        s.speed < -4.5 && s.speed > -6.5,
        "reverses to 6: {}",
        s.speed
    );
    assert!(pos(&scene, kart).z > 2.0);
    set(
        &mut scene,
        kart,
        VehicleEdit {
            throttle: Some(0.0),
            ..VehicleEdit::default()
        },
    );
    step3(&mut physics, &mut scene, 300);
    assert!(state(&scene, kart).speed.abs() < 0.2, "coasted to a stop");
}

#[test]
fn wheel_visuals_spin_steer_and_follow_the_suspension() {
    let (mut scene, kart) = kart_scene();
    let rest = Transform::from_position(Vec3::new(-0.6, -0.2, -0.8));
    let wheel = scene.spawn((
        Name::new("wheel_fl"),
        Transform::default(),
        Attachment::new("Kart", "", rest),
    ));
    let mut physics = PhysicsWorld3D::new();
    step3(&mut physics, &mut scene, 60);
    set(
        &mut scene,
        kart,
        VehicleEdit {
            throttle: Some(0.5),
            steer: Some(1.0),
            ..VehicleEdit::default()
        },
    );
    step3(&mut physics, &mut scene, 20);
    automata_scene::attach_to_bones(&mut scene);
    automata_physics::pose_wheels(&mut scene);
    let s = state(&scene, kart);
    let offset = scene.get::<&Attachment>(wheel).unwrap().offset;
    let expect =
        Quat::from_rotation_y(-s.wheels[0].steer) * Quat::from_rotation_x(-s.wheels[0].spin);
    assert!(
        offset.rotation.angle_between(expect) < 1e-3,
        "{offset:?} {s:?}"
    );
    // Compressed a little, so the wheel rides up.
    assert!(
        offset.position.y > -0.2 && offset.position.y < -0.05,
        "{offset:?}"
    );
    // Steering right swings the axle's end toward +Z (the forward toward
    // +X); the spin leaves the axle alone.
    let axle = offset.rotation * Vec3::X;
    assert!(
        axle.z > 0.3 && axle.y.abs() < 1e-3,
        "steered right: {axle:?}"
    );
}

#[test]
fn top_down_cars_drive_turn_and_grip() {
    let mut scene = SceneWorld::new();
    let car = scene.spawn((
        Transform::default(),
        RigidBody::dynamic(),
        Collider2D::cuboid(1.0, 2.0),
        Vehicle::new(),
    ));
    let mut physics = PhysicsWorld2D::new();
    step2(&mut physics, &mut scene, 5);
    set(
        &mut scene,
        car,
        VehicleEdit {
            throttle: Some(1.0),
            ..VehicleEdit::default()
        },
    );
    step2(&mut physics, &mut scene, 60);
    let s = state(&scene, car);
    assert!(s.speed > 9.0 && s.speed < 13.0, "accelerates: {s:?}");
    assert!(
        pos(&scene, car).y > 4.0,
        "along its +Y: {:?}",
        pos(&scene, car)
    );
    // Steering right turns clockwise; grip keeps it from sliding sideways.
    set(
        &mut scene,
        car,
        VehicleEdit {
            steer: Some(0.5),
            ..VehicleEdit::default()
        },
    );
    step2(&mut physics, &mut scene, 30);
    let rot = scene.get::<&Transform>(car).unwrap().rotation;
    let heading = rot * Vec3::Y;
    assert!(heading.x > 0.3, "turned right: {heading:?}");
    let v = physics.velocity(car);
    let v2 = Vec2::new(v.x, v.y);
    let side = v2.dot(Vec2::new(heading.y, -heading.x)).abs();
    assert!(side < 0.25 * v2.length(), "grips: {v2:?} vs {heading:?}");
    // Brakes stop it.
    set(
        &mut scene,
        car,
        VehicleEdit {
            throttle: Some(0.0),
            steer: Some(0.0),
            brake: Some(1.0),
            ..VehicleEdit::default()
        },
    );
    step2(&mut physics, &mut scene, 60);
    assert!(physics.velocity(car).length() < 0.2);
}

#[test]
fn default_controls_stop_once_a_script_drives() {
    let (mut scene, kart) = kart_scene();
    assert_eq!(
        automata_physics::default_inputs(&mut scene, 1.0, 0.0, 0.0),
        1
    );
    assert!((scene.get::<&Vehicle>(kart).unwrap().throttle - 1.0).abs() < 1e-6);
    set(
        &mut scene,
        kart,
        VehicleEdit {
            throttle: Some(0.25),
            ..VehicleEdit::default()
        },
    );
    assert_eq!(
        automata_physics::default_inputs(&mut scene, 1.0, 0.0, 0.0),
        0
    );
    assert!((scene.get::<&Vehicle>(kart).unwrap().throttle - 0.25).abs() < 1e-6);
}

#[test]
fn full_lock_at_top_speed_slides_rather_than_rolls() {
    let (mut scene, kart) = kart_scene();
    let mut physics = PhysicsWorld3D::new();
    step3(&mut physics, &mut scene, 60);
    set(
        &mut scene,
        kart,
        VehicleEdit {
            throttle: Some(1.0),
            ..VehicleEdit::default()
        },
    );
    step3(&mut physics, &mut scene, 180);
    set(
        &mut scene,
        kart,
        VehicleEdit {
            steer: Some(1.0),
            ..VehicleEdit::default()
        },
    );
    let mut lowest = 1.0_f32;
    for _ in 0..180 {
        step3(&mut physics, &mut scene, 1);
        let up = scene.get::<&Transform>(kart).unwrap().rotation * Vec3::Y;
        lowest = lowest.min(up.y);
    }
    assert!(lowest > 0.8, "stays on its wheels: {lowest}");
    assert!(state(&scene, kart).grounded);
}

/// The kart example's model keeps its wheels as nodes (its import
/// settings turn on Movable Nodes), each at the place its Vehicle's wheel
/// hangs, so driving turns them.
#[test]
fn the_kart_models_wheels_are_movable_nodes_where_the_wheels_are() {
    let path = format!(
        "{}/../../examples/oberon/kart_track/models/kart.glb",
        env!("CARGO_MANIFEST_DIR")
    );
    let model = automata_assets::load(&path).unwrap();
    let rig = model.rig.as_ref().expect("Movable Nodes keeps a rig");
    let vehicle = Vehicle::four_wheels(1.3, 1.6, 0.25, 0.3);
    let pose = rig.rest_pose();
    let globals = rig.globals(&pose);
    for wheel in &vehicle.wheels {
        let node = rig
            .node(&wheel.node)
            .unwrap_or_else(|| panic!("{}", wheel.node));
        let centre = (rig.import * globals[node]).transform_point3(Vec3::ZERO);
        let hangs = Vec3::from(wheel.position) - Vec3::Y * wheel.suspension;
        assert!(
            centre.abs_diff_eq(hangs, 1e-4),
            "{}: {centre} vs {hangs}",
            wheel.node
        );
    }
}
