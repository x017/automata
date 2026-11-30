//! H1c in both worlds: locked axes, fast bodies (CCD), max speed, one-way
//! colliders and tiles, and dropping through them.

use automata_physics::prelude::*;
use automata_physics::DropThrough;
use automata_scene::{Entity, SceneWorld, Tilemap, Transform};
use glam::{Quat, Vec3};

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

fn ground3(scene: &mut SceneWorld) {
    scene.spawn((
        Transform::from_position(Vec3::new(0.0, -0.5, 0.0)),
        Collider3D::cuboid(40.0, 1.0, 40.0),
    ));
}

#[test]
fn locked_axes_hold_against_pushes_and_round_trip() {
    let mut scene = SceneWorld::new();
    let body = RigidBody::dynamic()
        .gravity_scale(0.0)
        .locking_position(false, false, true)
        .locking_rotation(true, true, true);
    let free = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 5.0, 0.0)),
        RigidBody::dynamic().gravity_scale(0.0),
        Collider3D::cuboid(1.0, 1.0, 1.0),
    ));
    let locked = scene.spawn((
        Transform::from_position(Vec3::new(10.0, 5.0, 0.0)),
        body.clone(),
        Collider3D::cuboid(1.0, 1.0, 1.0),
    ));
    let mut physics = PhysicsWorld3D::new();
    physics.sync_from_scene(&mut scene);
    // An off-centre shove sideways and along Z: spins and slides.
    for e in [free, locked] {
        let at = pos(&scene, e) + Vec3::new(0.0, 0.5, 0.0);
        physics.apply_impulse_at(e, Vec3::new(1.0, 0.0, 1.0), at);
    }
    step3(&mut physics, &mut scene, 30);
    assert!(rot(&scene, free).angle_between(Quat::IDENTITY) > 0.1);
    assert!(rot(&scene, locked).angle_between(Quat::IDENTITY) < 1e-4);
    assert!(pos(&scene, free).z > 0.2);
    assert!(pos(&scene, locked).z.abs() < 1e-4, "Z is locked");
    assert!(pos(&scene, locked).x > 10.2, "X is free");

    // Saved and loaded with the scene; plain bodies save as before.
    let text = ron::to_string(&body).unwrap();
    assert!(text.contains("lock_position") && text.contains("lock_rotation"));
    assert_eq!(ron::from_str::<RigidBody>(&text).unwrap(), body);
    let plain = ron::to_string(&RigidBody::dynamic()).unwrap();
    assert!(!plain.contains("lock") && !plain.contains("fast") && !plain.contains("max_speed"));
}

#[test]
fn locks_change_while_running_and_work_in_2d() {
    let mut scene = SceneWorld::new();
    let e = scene.spawn((
        Transform::from_xy(0.0, 5.0),
        RigidBody::dynamic().gravity_scale(0.0),
        Collider2D::cuboid(1.0, 1.0),
    ));
    let mut physics = PhysicsWorld2D::new();
    physics.sync_from_scene(&mut scene);
    scene.get::<&mut RigidBody>(e).unwrap().lock_position = [true, false, false];
    scene.get::<&mut RigidBody>(e).unwrap().lock_rotation = [false, false, true];
    physics.sync_from_scene(&mut scene);
    physics.set_velocity(e, Vec3::new(3.0, 2.0, 0.0));
    physics.apply_impulse(e, Vec3::new(1.0, 0.0, 0.0));
    step2(&mut physics, &mut scene, 30);
    let p = pos(&scene, e);
    assert!(p.x.abs() < 1e-4, "X locked in 2D: {p}");
    assert!(p.y > 5.5, "Y free: {p}");
    assert!(rot(&scene, e).angle_between(Quat::IDENTITY) < 1e-4);
}

/// Where a small ball shot at a thin wall ends up (x). The wall is fixed or
/// a moving (kinematic) panel; the ball has Fast on or off.
fn bullet(fast: bool, moving: bool, two_d: bool) -> f32 {
    let mut scene = SceneWorld::new();
    let body = RigidBody::dynamic().gravity_scale(0.0).fast(fast);
    let wall = RigidBody::kinematic_position();
    let b = if two_d {
        let shape = Collider2D::cuboid(0.2, 4.0);
        if moving {
            scene.spawn((Transform::from_xy(5.0, 0.0), wall, shape));
        } else {
            scene.spawn((Transform::from_xy(5.0, 0.0), shape));
        }
        scene.spawn((Transform::from_xy(-20.3, 0.0), body, Collider2D::ball(0.05)))
    } else {
        let shape = Collider3D::cuboid(0.2, 4.0, 4.0);
        let at = Transform::from_position(Vec3::new(5.0, 0.0, 0.0));
        if moving {
            scene.spawn((at, wall, shape));
        } else {
            scene.spawn((at, shape));
        }
        scene.spawn((
            Transform::from_position(Vec3::new(-20.3, 0.0, 0.0)),
            body,
            Collider3D::ball(0.05),
        ))
    };
    let shot = Vec3::new(200.0, 0.0, 0.0);
    if two_d {
        let mut physics = PhysicsWorld2D::new();
        physics.sync_from_scene(&mut scene);
        physics.set_velocity(b, shot);
        step2(&mut physics, &mut scene, 20);
    } else {
        let mut physics = PhysicsWorld3D::new();
        physics.sync_from_scene(&mut scene);
        physics.set_velocity(b, shot);
        step3(&mut physics, &mut scene, 20);
    }
    pos(&scene, b).x
}

#[test]
fn fast_bodies_dont_pass_through_thin_moving_things() {
    for two_d in [false, true] {
        // Fixed walls stop everything already.
        assert!(bullet(false, false, two_d) < 5.0, "fixed wall (2D {two_d})");
        // A moving panel only stops a Fast bullet.
        let plain = bullet(false, true, two_d);
        let fast = bullet(true, true, two_d);
        assert!(
            plain > 6.0,
            "a plain bullet passes a moving panel (2D {two_d}): {plain}"
        );
        assert!(fast < 5.0, "a fast one hits it (2D {two_d}): {fast}");
    }
}

#[test]
fn max_speed_caps_falling_and_pushed_bodies() {
    let mut scene = SceneWorld::new();
    let capped = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 100.0, 0.0)),
        RigidBody::dynamic().max_speed(3.0),
        Collider3D::ball(0.5),
    ));
    let free = scene.spawn((
        Transform::from_position(Vec3::new(5.0, 100.0, 0.0)),
        RigidBody::dynamic(),
        Collider3D::ball(0.5),
    ));
    let flat = scene.spawn((
        Transform::from_xy(0.0, 100.0),
        RigidBody::dynamic().max_speed(2.0),
        Collider2D::ball(0.5),
    ));
    let mut p3 = PhysicsWorld3D::new();
    let mut p2 = PhysicsWorld2D::new();
    step3(&mut p3, &mut scene, 60);
    step2(&mut p2, &mut scene, 60);
    assert!(p3.velocity(capped).length() <= 3.0 + 1e-3);
    assert!(p3.velocity(free).length() > 8.0);
    assert!(p2.velocity(flat).length() <= 2.0 + 1e-3);
    // A script's set_velocity is capped from the next step too.
    p3.set_velocity(capped, Vec3::new(50.0, 0.0, 0.0));
    step3(&mut p3, &mut scene, 1);
    assert!(p3.velocity(capped).length() <= 3.0 + 1e-3);
    assert_eq!(
        RigidBody::dynamic()
            .max_speed(3.0)
            .limit_speed(Vec3::new(0.0, -6.0, 0.0)),
        Vec3::new(0.0, -3.0, 0.0)
    );
}

#[test]
fn bodies_rise_through_one_way_platforms_and_land_on_them() {
    let mut scene = SceneWorld::new();
    ground3(&mut scene);
    let platform = Collider3D::cuboid(4.0, 0.2, 4.0).one_way(Some(Vec3::Y));
    scene.spawn((Transform::from_position(Vec3::new(0.0, 3.0, 0.0)), platform));
    // A solid one beside it for comparison.
    scene.spawn((
        Transform::from_position(Vec3::new(10.0, 3.0, 0.0)),
        Collider3D::cuboid(4.0, 0.2, 4.0),
    ));
    let up = |scene: &mut SceneWorld, x: f32| {
        scene.spawn((
            Transform::from_position(Vec3::new(x, 1.0, 0.0)),
            RigidBody::dynamic(),
            Collider3D::ball(0.3),
        ))
    };
    let through = up(&mut scene, 0.0);
    let blocked = up(&mut scene, 10.0);
    let mut physics = PhysicsWorld3D::new();
    physics.sync_from_scene(&mut scene);
    for e in [through, blocked] {
        physics.set_velocity(e, Vec3::new(0.0, 9.0, 0.0));
    }
    step3(&mut physics, &mut scene, 180);
    let (a, b) = (pos(&scene, through).y, pos(&scene, blocked).y);
    assert!(
        (3.3..3.5).contains(&a),
        "up through and resting on top: y = {a}"
    );
    assert!(b < 0.5, "bounced off the solid one's underside: y = {b}");

    // Dropping through: it falls to the ground.
    scene.insert_one(through, DropThrough::default()).unwrap();
    step3(&mut physics, &mut scene, 120);
    let a = pos(&scene, through).y;
    assert!(a < 0.5, "dropped through: y = {a}");
    assert!(!physics.dropping(through), "the drop has run out");
}

#[test]
fn a_one_way_direction_turns_with_its_entity() {
    // Solid from the side: pointing -X, so a ball moving +X passes and a
    // ball moving -X is stopped.
    let mut scene = SceneWorld::new();
    let wall = Collider3D::cuboid(0.2, 4.0, 4.0).one_way(Some(Vec3::Y));
    let turned = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2); // local +Y -> world -X
    scene.spawn((
        Transform::from_position(Vec3::ZERO).with_rotation(turned),
        wall,
    ));
    let ball = |scene: &mut SceneWorld, x: f32| {
        scene.spawn((
            Transform::from_position(Vec3::new(x, 0.0, 0.0)),
            RigidBody::dynamic().gravity_scale(0.0),
            Collider3D::ball(0.3),
        ))
    };
    let (from_left, from_right) = (ball(&mut scene, -3.0), ball(&mut scene, 3.0));
    let mut physics = PhysicsWorld3D::new();
    physics.sync_from_scene(&mut scene);
    physics.set_velocity(from_left, Vec3::new(6.0, 0.0, 0.0));
    physics.set_velocity(from_right, Vec3::new(-6.0, 0.0, 0.0));
    step3(&mut physics, &mut scene, 90);
    assert!(pos(&scene, from_right).x < -2.0, "+X side passes");
    assert!(pos(&scene, from_left).x < -0.3, "-X side is solid");
}

#[test]
fn characters_jump_up_through_one_way_platforms_and_drop_down() {
    let mut scene = SceneWorld::new();
    ground3(&mut scene);
    scene.spawn((
        Transform::from_position(Vec3::new(0.0, 2.0, 0.0)),
        Collider3D::cuboid(6.0, 0.2, 6.0).one_way(Some(Vec3::Y)),
    ));
    let hero = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.8, 0.0)),
        RigidBody::kinematic_position(),
        Collider3D::capsule(0.4, 0.3),
        CharacterController::new().snap_to_ground(0.2),
        CharacterVelocity::new(Vec3::new(0.0, 8.0, 0.0)),
    ));
    let mut physics = PhysicsWorld3D::new();
    step3(&mut physics, &mut scene, 20);
    let top = pos(&scene, hero).y;
    assert!(top > 2.8, "jumped up through: y = {top}");
    // Fall back down onto it.
    scene.get::<&mut CharacterVelocity>(hero).unwrap().velocity = Vec3::new(0.0, -6.0, 0.0);
    step3(&mut physics, &mut scene, 60);
    let y = pos(&scene, hero).y;
    assert!((2.7..2.9).contains(&y), "standing on it: y = {y}");
    assert!(physics.grounded(hero));
    // Drop through to the ground.
    physics.drop_through(hero, 0.3);
    step3(&mut physics, &mut scene, 60);
    let y = pos(&scene, hero).y;
    assert!(y < 1.0, "on the ground below: y = {y}");
}

#[test]
fn one_way_tiles_hold_characters_from_above_in_2d() {
    let mut scene = SceneWorld::new();
    // Row 0: solid ground (tile 1). Row 3: a one-way ledge (tile 2).
    let mut map = Tilemap::new(12, 6);
    for cx in 0..12 {
        map.set(cx, 0, 1);
    }
    for cx in 2..10 {
        map.set(cx, 3, 2);
    }
    map.one_way = vec![2];
    assert_eq!(map.one_way_boxes(), vec![[2, 3, 10, 4]]);
    assert_eq!(map.solid_boxes(), vec![[0, 0, 12, 1]]);
    let text = ron::to_string(&map).unwrap();
    assert!(
        text.contains("one_way:[2]") || text.contains("one_way: [2]"),
        "{text}"
    );
    assert_eq!(ron::from_str::<Tilemap>(&text).unwrap().one_way, vec![2]);
    scene.spawn((Transform::from_xy(0.0, 0.0), map));
    let hero = scene.spawn((
        Transform::from_xy(6.0, 1.6),
        RigidBody::kinematic_position(),
        Collider2D::cuboid(0.6, 0.9),
        CharacterController::new().snap_to_ground(0.2),
        CharacterVelocity::new(Vec3::new(0.0, 9.0, 0.0)),
    ));
    let mut physics = PhysicsWorld2D::new();
    step2(&mut physics, &mut scene, 30);
    assert!(pos(&scene, hero).y > 4.6, "jumped up through the ledge");
    scene.get::<&mut CharacterVelocity>(hero).unwrap().velocity = Vec3::new(0.0, -6.0, 0.0);
    step2(&mut physics, &mut scene, 60);
    let y = pos(&scene, hero).y;
    assert!((4.4..4.6).contains(&y), "standing on the ledge: y = {y}");
    scene
        .insert_one(hero, DropThrough { seconds: 0.3 })
        .unwrap();
    step2(&mut physics, &mut scene, 60);
    let y = pos(&scene, hero).y;
    assert!((1.4..1.6).contains(&y), "dropped to the ground: y = {y}");
}

#[test]
fn bodies_drop_through_one_way_platforms_in_2d() {
    let mut scene = SceneWorld::new();
    scene.spawn((
        Transform::from_xy(0.0, 0.0),
        Collider2D::cuboid(4.0, 0.2).one_way(Some(Vec3::Y)),
    ));
    scene.spawn((Transform::from_xy(0.0, -4.0), Collider2D::cuboid(20.0, 1.0)));
    let ball = scene.spawn((
        Transform::from_xy(0.0, 3.0),
        RigidBody::dynamic(),
        Collider2D::ball(0.4),
    ));
    let mut physics = PhysicsWorld2D::new();
    step2(&mut physics, &mut scene, 90);
    let y = pos(&scene, ball).y;
    assert!((0.4..0.6).contains(&y), "on the ledge: y = {y}");
    scene.insert_one(ball, DropThrough::default()).unwrap();
    step2(&mut physics, &mut scene, 90);
    let y = pos(&scene, ball).y;
    assert!((-3.2..-3.0).contains(&y), "on the floor: y = {y}");
}

#[test]
fn each_world_takes_only_its_own_drop_requests() {
    let mut scene = SceneWorld::new();
    let flat = scene.spawn((
        Transform::from_xy(0.0, 3.0),
        RigidBody::dynamic(),
        Collider2D::ball(0.4),
    ));
    let mut p3 = PhysicsWorld3D::new();
    let mut p2 = PhysicsWorld2D::new();
    step3(&mut p3, &mut scene, 1);
    step2(&mut p2, &mut scene, 1);
    scene.insert_one(flat, DropThrough::default()).unwrap();
    p3.sync_from_scene(&mut scene);
    assert!(
        scene.get::<&DropThrough>(flat).is_ok(),
        "the 3D world leaves it"
    );
    p2.sync_from_scene(&mut scene);
    assert!(
        scene.get::<&DropThrough>(flat).is_err(),
        "the 2D world takes it"
    );
    assert!(p2.dropping(flat) && !p3.dropping(flat));
}
