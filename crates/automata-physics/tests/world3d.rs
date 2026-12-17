//! Integration tests for the 3D physics world.

use automata_physics::prelude::*;
use automata_scene::{SceneWorld, Transform};
use glam::Vec3;

const DT: f32 = 1.0 / 60.0;

fn step_n(physics: &mut PhysicsWorld3D, scene: &mut SceneWorld, n: usize) -> PhysicsTick {
    let mut last = PhysicsTick::default();
    for _ in 0..n {
        physics.sync_from_scene(scene);
        physics.move_characters(scene, DT);
        last = physics.step(scene, DT);
    }
    last
}

fn position(scene: &SceneWorld, entity: automata_scene::Entity) -> Vec3 {
    scene.get::<&Transform>(entity).unwrap().position
}

#[test]
fn dynamic_body_falls_under_gravity() {
    let mut scene = SceneWorld::new();
    let ball = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 10.0, 0.0)),
        RigidBody::dynamic(),
        Collider3D::ball(0.5),
    ));

    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 30);

    let y = position(&scene, ball).y;
    assert!(y < 9.0, "ball should have fallen, y = {y}");
}

#[test]
fn ball_lands_on_floor_and_stays() {
    let mut scene = SceneWorld::new();
    let _floor = scene.spawn((
        Transform::from_position(Vec3::ZERO),
        RigidBody::fixed(),
        Collider3D::cuboid(20.0, 1.0, 20.0),
    ));
    let ball = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 3.0, 0.0)),
        RigidBody::dynamic(),
        Collider3D::ball(0.5),
    ));

    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 120);

    let y = position(&scene, ball).y;
    // Ball radius 0.5 resting on floor top (y = 0.5): centre at ~1.0.
    assert!(y > 0.8 && y < 1.3, "ball should rest on the floor, y = {y}");
}

#[test]
fn collision_events_fire_on_contact() {
    let mut scene = SceneWorld::new();
    let floor = scene.spawn((
        Transform::from_position(Vec3::ZERO),
        RigidBody::fixed(),
        Collider3D::cuboid(20.0, 1.0, 20.0),
    ));
    let ball = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 1.05, 0.0)),
        RigidBody::dynamic(),
        Collider3D::ball(0.5),
    ));

    let mut physics = PhysicsWorld3D::new();
    let mut saw_start = false;
    for _ in 0..30 {
        physics.sync_from_scene(&mut scene);
        let tick = physics.step(&mut scene, DT);
        for event in tick.collisions {
            if let PhysicsEvent::CollisionStarted { entity_a, entity_b } = event {
                let pair = [entity_a, entity_b];
                if pair.contains(&ball) && pair.contains(&floor) {
                    saw_start = true;
                }
            }
        }
        if saw_start {
            break;
        }
    }
    assert!(saw_start, "expected a CollisionStarted for ball and floor");
}

#[test]
fn sensor_generates_events_without_response() {
    let mut scene = SceneWorld::new();
    let trigger = scene.spawn((
        Transform::from_position(Vec3::ZERO),
        RigidBody::fixed(),
        Collider3D::cuboid(2.0, 2.0, 2.0).sensor(true),
    ));
    let ball = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.5, 0.0)),
        RigidBody::dynamic(),
        Collider3D::ball(0.5),
    ));

    let mut physics = PhysicsWorld3D::new();
    let mut saw_start = false;
    for _ in 0..30 {
        physics.sync_from_scene(&mut scene);
        let tick = physics.step(&mut scene, DT);
        for event in tick.collisions {
            if let PhysicsEvent::CollisionStarted { entity_a, entity_b } = event {
                let pair = [entity_a, entity_b];
                if pair.contains(&ball) && pair.contains(&trigger) {
                    saw_start = true;
                }
            }
        }
    }
    assert!(saw_start, "sensor should generate CollisionStarted");
    // Sensor gives no contact response: the ball passes through (y < 0).
    assert!(position(&scene, ball).y < 0.5);
}

#[test]
fn raycast_hits_closest_collider() {
    let mut scene = SceneWorld::new();
    let target = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.0, -5.0)),
        RigidBody::fixed(),
        Collider3D::cuboid(1.0, 1.0, 1.0),
    ));

    let mut physics = PhysicsWorld3D::new();
    // One step so the broad phase is ready for queries.
    physics.sync_from_scene(&mut scene);
    physics.step(&mut scene, DT);

    let hit = physics
        .cast_ray(
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            &RayFilter::everything(),
        )
        .expect("ray should hit the cube");
    assert_eq!(hit.entity, target);
    assert!((hit.distance - 4.5).abs() < 0.01, "hit at {}", hit.distance);
    assert!((hit.normal.z - 1.0).abs() < 0.01);

    // Excluding the target entity yields no hit.
    let miss = physics.cast_ray(
        Vec3::ZERO,
        Vec3::new(0.0, 0.0, -1.0),
        100.0,
        &RayFilter::everything().excluding(target),
    );
    assert!(miss.is_none());
}

#[test]
fn rays_and_snapshots_pass_through_hidden_entities() {
    let mut scene = SceneWorld::new();
    let parent = scene.spawn((Transform::default(),));
    let near = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.0, -3.0)),
        RigidBody::fixed(),
        Collider3D::cuboid(1.0, 1.0, 0.2),
        automata_scene::Parent(parent),
    ));
    let far = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.0, -8.0)),
        RigidBody::fixed(),
        Collider3D::cuboid(1.0, 1.0, 0.2),
    ));
    let mut physics = PhysicsWorld3D::new();
    physics.sync_from_scene(&mut scene);
    physics.step(&mut scene, DT);
    let ray = |physics: &PhysicsWorld3D| {
        physics
            .cast_ray(Vec3::ZERO, Vec3::NEG_Z, 100.0, &RayFilter::everything())
            .map(|h| h.entity)
    };
    assert_eq!(ray(&physics), Some(near));
    // Hiding the parent hides its child from rays and snapshots.
    scene.insert_one(parent, automata_scene::Hidden).unwrap();
    physics.sync_from_scene(&mut scene);
    assert_eq!(ray(&physics), Some(far));
    let snap = physics.collider_snapshot();
    let hit = snap.cast_ray(Vec3::ZERO, Vec3::NEG_Z, 100.0, &RayFilter::everything());
    assert_eq!(hit.map(|h| h.entity), Some(far));
    scene.remove_one::<automata_scene::Hidden>(parent).unwrap();
    physics.sync_from_scene(&mut scene);
    assert_eq!(ray(&physics), Some(near));
}

#[test]
fn impulse_changes_velocity() {
    let mut scene = SceneWorld::new();
    let ball = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 100.0, 0.0)),
        RigidBody::dynamic().gravity_scale(0.0),
        Collider3D::ball(0.5),
    ));

    let mut physics = PhysicsWorld3D::new();
    physics.sync_from_scene(&mut scene);
    physics.apply_impulse(ball, Vec3::new(5.0, 0.0, 0.0));
    step_n(&mut physics, &mut scene, 10);

    assert!(position(&scene, ball).x > 0.3, "impulse should push +x");
    assert!(physics.velocity(ball).x > 1.0);
}

#[test]
fn kinematic_position_body_pushes_dynamic() {
    let mut scene = SceneWorld::new();
    let ball = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 5.0, 0.0)),
        RigidBody::dynamic().gravity_scale(0.0),
        Collider3D::ball(0.5),
    ));
    // Platform sweeps toward the ball.
    let platform = scene.spawn((
        Transform::from_position(Vec3::new(-5.0, 5.0, 0.0)),
        RigidBody::kinematic_position(),
        Collider3D::cuboid(1.0, 1.0, 1.0),
    ));

    let mut physics = PhysicsWorld3D::new();
    for _ in 0..120 {
        // Move the platform toward +x before syncing.
        if let Ok(mut t) = scene.get::<&mut Transform>(platform) {
            t.position.x += 4.0 * DT;
        }
        physics.sync_from_scene(&mut scene);
        physics.step(&mut scene, DT);
    }

    assert!(
        position(&scene, ball).x > 0.5,
        "kinematic platform should push the ball, x = {}",
        position(&scene, ball).x
    );
}

#[test]
fn character_controller_walks_and_stays_grounded() {
    let mut scene = SceneWorld::new();
    let _floor = scene.spawn((
        Transform::from_position(Vec3::ZERO),
        RigidBody::fixed(),
        Collider3D::cuboid(40.0, 1.0, 40.0),
    ));
    let character = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 1.5, 0.0)),
        RigidBody::kinematic_position(),
        Collider3D::capsule(0.5, 0.4),
        CharacterController::new().snap_to_ground(0.5),
        CharacterVelocity::new(Vec3::new(2.0, 0.0, 0.0)),
    ));

    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 90);

    let pos = position(&scene, character);
    assert!(pos.x > 1.5, "character should walk +x, x = {}", pos.x);
    // Capsule half_height 0.5 + radius 0.4 → feet at y - 0.9; floor top 0.5.
    assert!(
        (1.3..=1.6).contains(&pos.y),
        "character should stand on the floor, y = {}",
        pos.y
    );
}

#[test]
fn velocity_based_character_collider_follows_the_move() {
    // KinematicVelocityBased characters: the collider must follow the
    // resolved controller move, or it stays at spawn while the scene
    // transform walks on (regression: character fell through the floor).
    let mut scene = SceneWorld::new();
    let _floor = scene.spawn((
        Transform::from_position(Vec3::ZERO),
        RigidBody::fixed(),
        Collider3D::cuboid(40.0, 1.0, 40.0),
    ));
    let character = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 2.0, 0.0)),
        RigidBody::kinematic_velocity(),
        Collider3D::capsule(0.5, 0.4),
        CharacterController::new().snap_to_ground(0.5),
        CharacterVelocity::new(Vec3::new(1.0, -3.0, 0.0)),
    ));

    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 90);

    let pos = position(&scene, character);
    assert!(pos.x > 0.5, "character should walk +x, x = {}", pos.x);
    // Capsule feet at y - 0.9; floor top 0.5 → rest at y = 1.4.
    assert!(
        (1.3..=1.6).contains(&pos.y),
        "character should land on the floor, y = {}",
        pos.y
    );
    assert!(
        physics.grounded(character),
        "character should be grounded after landing"
    );
}

#[test]
fn despawned_entity_leaves_physics_world() {
    let mut scene = SceneWorld::new();
    let ball = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 10.0, 0.0)),
        RigidBody::dynamic(),
        Collider3D::ball(0.5),
    ));

    let mut physics = PhysicsWorld3D::new();
    physics.sync_from_scene(&mut scene);
    assert_eq!(physics.body_count(), 1);

    scene.despawn(ball).unwrap();
    physics.sync_from_scene(&mut scene);
    assert_eq!(physics.body_count(), 0);
}

#[test]
fn collider_offset_moves_the_shape_off_the_entity_origin() {
    // A model whose geometry sits above its origin gets a collider offset
    // so the box covers the mesh, not the pivot.
    let mut scene = SceneWorld::new();
    let target = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.0, -5.0)),
        RigidBody::fixed(),
        Collider3D::cuboid(1.0, 1.0, 1.0).offset([0.0, 0.0, 2.0]),
    ));
    let mut physics = PhysicsWorld3D::new();
    physics.sync_from_scene(&mut scene);
    physics.step(&mut scene, DT);
    let hit = physics
        .cast_ray(
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            &RayFilter::everything(),
        )
        .expect("ray should hit the offset cube");
    assert_eq!(hit.entity, target);
    // The box is centred at z = -3, so its near face is at z = -2.5.
    assert!((hit.distance - 2.5).abs() < 0.01, "hit at {}", hit.distance);
}

#[test]
fn rotated_bodies_spawn_with_their_full_rotation() {
    // A thin wall turned 90° about Y spans Z, not X. (Bodies used to spawn
    // with the quaternion's vector part as the angle: about half the turn.)
    let mut scene = SceneWorld::new();
    let mut t = Transform::from_position(Vec3::ZERO);
    t.rotation = glam::Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    let wall = scene.spawn((t, RigidBody::fixed(), Collider3D::cuboid(10.0, 2.0, 0.2)));
    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 1);
    let filter = RayFilter::everything();
    // Along X through the wall's thin side: hits at x ≈ -0.1.
    let hit = physics
        .cast_ray(Vec3::new(-5.0, 0.0, 0.0), Vec3::X, 20.0, &filter)
        .expect("hits the wall");
    assert_eq!(hit.entity, wall);
    assert!((hit.point.x + 0.1).abs() < 0.02, "{:?}", hit.point);
    // Along X but 3 m to the side: the wall reaches z = ±5, so it hits.
    assert!(physics
        .cast_ray(Vec3::new(-5.0, 0.0, 3.0), Vec3::X, 20.0, &filter)
        .is_some());
}

#[test]
fn collider_snapshots_answer_raycasts_and_list_world_shapes() {
    let mut scene = SceneWorld::new();
    let near = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.0, -3.0)),
        RigidBody::fixed(),
        Collider3D::ball(0.5),
    ));
    let far = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.0, -8.0)),
        RigidBody::fixed(),
        Collider3D::cuboid(2.0, 2.0, 2.0).offset([0.0, 1.0, 0.0]),
    ));
    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 1);
    let snap = physics.collider_snapshot();
    assert_eq!(snap.len(), 2);

    let all = RayFilter::everything();
    let hit = snap
        .cast_ray(Vec3::ZERO, Vec3::new(0.0, 0.0, -2.0), 100.0, &all)
        .unwrap();
    assert_eq!(hit.entity, near);
    assert!((hit.distance - 2.5).abs() < 1e-3, "{}", hit.distance);
    assert!((hit.normal.z - 1.0).abs() < 1e-3);
    let past = snap
        .cast_ray(Vec3::ZERO, -Vec3::Z, 100.0, &all.clone().excluding(near))
        .unwrap();
    assert_eq!(past.entity, far);
    assert!((past.distance - 7.0).abs() < 1e-3, "{}", past.distance);
    assert!(snap.cast_ray(Vec3::ZERO, -Vec3::Z, 2.0, &all).is_none());
    assert!(snap.cast_ray(Vec3::ZERO, Vec3::ZERO, 2.0, &all).is_none());

    let shapes = snap.shapes();
    let (_, cube, _) = shapes.iter().find(|(e, _, _)| *e == far).unwrap();
    match cube {
        WorldShape::Cuboid {
            center,
            half_extents,
            ..
        } => {
            // The collider offset is part of the world centre.
            assert!((*center - Vec3::new(0.0, 1.0, -8.0)).length() < 1e-4);
            assert!((*half_extents - Vec3::ONE).length() < 1e-4);
        }
        other => panic!("expected a cuboid, got {other:?}"),
    }
}

/// Big snapshots answer through a bounding-volume tree; the answers must
/// be the ones testing every collider gives (closest hit, exclusions,
/// sensors, the distance limit).
#[test]
fn big_collider_snapshots_answer_raycasts_like_small_ones() {
    let mut scene = SceneWorld::new();
    let mut balls = Vec::new();
    for i in 0..200_u16 {
        let x = f32::from(i % 20) * 2.0;
        let z = f32::from(i / 20) * 2.0;
        let mut collider = Collider3D::ball(0.5);
        if i == 3 {
            collider.sensor = true;
        }
        balls.push(scene.spawn((Transform::from_position(Vec3::new(x, 0.0, z)), collider)));
    }
    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 1);
    let snap = physics.collider_snapshot();
    assert_eq!(snap.len(), 200);
    let solid = RayFilter::no_sensors();

    // Along the first row: the nearest ball, then past an excluded one.
    let hit = snap
        .cast_ray(Vec3::new(-5.0, 0.0, 0.0), Vec3::X, 100.0, &solid)
        .unwrap();
    assert_eq!(hit.entity, balls[0]);
    assert!((hit.distance - 4.5).abs() < 1e-3, "{}", hit.distance);
    assert!((hit.normal.x + 1.0).abs() < 1e-3);
    let next = snap
        .cast_ray(
            Vec3::new(-5.0, 0.0, 0.0),
            Vec3::X,
            100.0,
            &solid.clone().excluding(balls[0]),
        )
        .unwrap();
    assert_eq!(next.entity, balls[1]);
    assert!((next.distance - 6.5).abs() < 1e-3);
    // Straight down onto every ball; the sensor is skipped unless asked for.
    for (i, ball) in balls.iter().enumerate() {
        let position = scene.get::<&Transform>(*ball).unwrap().position;
        let from = position + Vec3::Y * 3.0;
        let hit = snap.cast_ray(from, -Vec3::Y, 10.0, &solid);
        if i == 3 {
            assert!(hit.is_none());
            let any = snap
                .cast_ray(from, -Vec3::Y, 10.0, &RayFilter::everything())
                .unwrap();
            assert_eq!(any.entity, *ball);
        } else {
            let hit = hit.unwrap();
            assert_eq!(hit.entity, *ball);
            assert!((hit.distance - 2.5).abs() < 1e-3);
        }
        assert!(snap.cast_ray(from, -Vec3::Y, 2.0, &solid).is_none());
    }
    // Between the rows: nothing.
    assert!(snap
        .cast_ray(Vec3::new(-5.0, 0.0, 1.0), Vec3::X, 100.0, &solid)
        .is_none());
}

#[test]
fn a_collider_without_a_body_is_static_scenery_that_scripts_can_move() {
    let mut scene = SceneWorld::new();
    // A floor and a wall with colliders only (how editors place scenery).
    let _floor = scene.spawn((
        Transform::from_position(Vec3::ZERO),
        Collider3D::cuboid(20.0, 1.0, 20.0),
    ));
    let wall = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 2.0, -5.0)),
        Collider3D::cuboid(4.0, 4.0, 1.0),
    ));
    let ball = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 3.0, 0.0)),
        RigidBody::dynamic(),
        Collider3D::ball(0.5),
    ));
    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 120);
    let y = position(&scene, ball).y;
    assert!(y > 0.8 && y < 1.3, "the floor holds the ball, y = {y}");
    // Static: never moved by physics.
    assert_eq!(position(&scene, wall), Vec3::new(0.0, 2.0, -5.0));

    let hit = physics
        .collider_snapshot()
        .cast_ray(
            Vec3::new(0.0, 2.0, 0.0),
            Vec3::NEG_Z,
            50.0,
            &RayFilter::everything(),
        )
        .expect("the wall blocks the ray");
    assert_eq!(hit.entity, wall);
    assert!((hit.distance - 4.5).abs() < 1e-3, "{}", hit.distance);

    // A script moves the wall; the collider follows.
    scene.get::<&mut Transform>(wall).unwrap().position = Vec3::new(0.0, 2.0, -9.0);
    step_n(&mut physics, &mut scene, 1);
    let hit = physics
        .collider_snapshot()
        .cast_ray(
            Vec3::new(0.0, 2.0, 0.0),
            Vec3::NEG_Z,
            50.0,
            &RayFilter::everything(),
        )
        .unwrap();
    assert!((hit.distance - 8.5).abs() < 1e-3, "{}", hit.distance);

    // Removing the collider removes the body.
    let before = physics.body_count();
    scene.remove_one::<Collider3D>(wall).unwrap();
    step_n(&mut physics, &mut scene, 1);
    assert_eq!(physics.body_count(), before - 1);
}

/// Writes a closed ramp (a wedge rising along +X: `y = x` over a 1 m
/// footprint) as an OBJ file and returns its absolute path.
fn ramp_obj(tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("automata-physics-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("ramp.obj");
    std::fs::write(
        &file,
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 0 1\nv 1 0 1\nv 1 1 1\n\
         f 1 3 2\nf 4 5 6\nf 1 2 5\nf 1 5 4\nf 2 3 6\nf 2 6 5\nf 1 4 6\nf 1 6 3\n",
    )
    .unwrap();
    file.to_string_lossy().into_owned()
}

#[test]
fn mesh_colliders_hit_the_real_triangles_at_the_entity_scale() {
    let path = ramp_obj("mesh");
    let mut scene = SceneWorld::new();
    let ramp = scene.spawn((
        Transform::from_position(Vec3::ZERO).with_scale(Vec3::splat(2.0)),
        Collider3D::mesh(&path),
    ));
    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 1);
    assert_eq!(physics.collider_count(), 1);

    // Scaled ×2 the slope is y = x over 0..2: straight down at x = 0.5
    // lands on the slope at y = 0.5, not on the bounding box top (y = 2).
    let all = RayFilter::everything();
    let hit = physics
        .cast_ray(Vec3::new(0.5, 10.0, 1.0), -Vec3::Y, 20.0, &all)
        .unwrap();
    assert_eq!(hit.entity, ramp);
    assert!((hit.point.y - 0.5).abs() < 1e-3, "{:?}", hit.point);
    // Snapshots (what scripts query) agree, and list the mesh's triangles.
    let snap = physics.collider_snapshot();
    let again = snap
        .cast_ray(Vec3::new(1.5, 10.0, 1.0), -Vec3::Y, 20.0, &all)
        .unwrap();
    assert!((again.point.y - 1.5).abs() < 1e-3, "{:?}", again.point);
    let shapes = snap.shapes();
    let WorldShape::Mesh { mesh, .. } = shapes[0].1 else {
        panic!("expected a mesh, got {:?}", shapes[0].1);
    };
    let (verts, tris) = snap.mesh_triangles(mesh).unwrap();
    assert_eq!(tris.len(), 8);
    assert!(verts.iter().any(|v| (v.x - 2.0).abs() < 1e-5));
}

#[test]
fn convex_hulls_give_dynamic_bodies_mass_and_meshes_fall_back_to_them() {
    let path = ramp_obj("hull");
    let mut scene = SceneWorld::new();
    let _floor = scene.spawn((
        Transform::from_position(Vec3::ZERO),
        Collider3D::cuboid(20.0, 1.0, 20.0),
    ));
    let hull = scene.spawn((
        Transform::from_position(Vec3::new(-3.0, 3.0, 0.0)),
        RigidBody::dynamic(),
        Collider3D::convex_hull(&path),
    ));
    // A mesh on a dynamic body plays as its hull instead of a massless
    // triangle soup that would sink through the floor.
    let mesh = scene.spawn((
        Transform::from_position(Vec3::new(3.0, 3.0, 0.0)),
        RigidBody::dynamic(),
        Collider3D::mesh(&path),
    ));
    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 180);
    for entity in [hull, mesh] {
        let y = position(&scene, entity).y;
        // Floor top at 0.5; the ramp's base sits on it.
        assert!((0.3..0.8).contains(&y), "should rest on the floor, y = {y}");
    }
    let shapes = physics.collider_snapshot().shapes();
    assert!(shapes
        .iter()
        .filter(|(e, _, _)| *e == hull || *e == mesh)
        .all(|(_, s, _)| matches!(s, WorldShape::Mesh { .. })));
}

#[test]
fn a_missing_model_spawns_no_collider() {
    let mut scene = SceneWorld::new();
    scene.spawn((
        Transform::from_position(Vec3::ZERO),
        Collider3D::mesh("/definitely/not/here.glb"),
    ));
    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 1);
    assert_eq!(physics.collider_count(), 0);
}

#[test]
fn root_motion_walks_a_character_into_a_wall_and_stops() {
    use automata_assets::anim::{Channel, Interpolation, Property, RigNode, Trs};
    use automata_assets::{Clip, Rig};
    use automata_scene::{Animator, CharacterMotion};

    // A clip whose root bone walks +X at 2 m/s, looping every second.
    let rig = Rig {
        nodes: vec![RigNode {
            name: "root".into(),
            parent: None,
            rest: Trs::IDENTITY,
        }],
        joints: vec![(0, glam::Mat4::IDENTITY)],
        import: glam::Mat4::IDENTITY,
        clips: vec![Clip {
            name: "Walk".into(),
            duration: 1.0,
            channels: vec![Channel {
                node: 0,
                property: Property::Translation,
                interpolation: Interpolation::Linear,
                times: vec![0.0, 1.0],
                values: vec![0.0, 0.0, 0.0, 2.0, 0.0, 0.0],
            }],
            events: Vec::new(),
            keyed: Vec::new(),
        }],
        springs: automata_assets::springs::Springs::default(),
    };
    let mut animator = Animator::new(std::sync::Arc::new(rig));
    animator.root_motion = true;
    animator.play("Walk");

    let mut scene = SceneWorld::new();
    scene.spawn((
        Transform::from_position(Vec3::ZERO),
        RigidBody::fixed(),
        Collider3D::cuboid(40.0, 1.0, 40.0),
    ));
    // A wall whose near face is at x = 3.
    scene.spawn((
        Transform::from_position(Vec3::new(3.5, 2.0, 0.0)),
        RigidBody::fixed(),
        Collider3D::cuboid(1.0, 4.0, 10.0),
    ));
    // No CharacterVelocity: the animation alone moves it.
    let character = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 1.4, 0.0)),
        RigidBody::kinematic_position(),
        Collider3D::capsule(0.5, 0.4),
        CharacterController::new().snap_to_ground(0.5),
        animator,
    ));

    let mut physics = PhysicsWorld3D::new();
    let mut xs = Vec::new();
    for _ in 0..180 {
        physics.sync_from_scene(&mut scene);
        physics.move_characters(&mut scene, DT);
        physics.step(&mut scene, DT);
        automata_scene::animate(&mut scene, DT);
        xs.push(position(&scene, character).x);
    }
    assert!(scene.get::<&CharacterMotion>(character).is_ok());
    // About 2 m/s while free (one frame behind the animation)...
    assert!((xs[59] - 1.97).abs() < 0.1, "x after 1 s = {}", xs[59]);
    // ...then held at the wall: x = 3 minus the capsule radius and offset.
    let x = position(&scene, character).x;
    assert!((2.4..2.65).contains(&x), "stopped at the wall, x = {x}");
    assert!((xs[179] - xs[150]).abs() < 1e-3, "and stays there");
}

/// A network copy (`Remote`) goes where its transform says, whatever its
/// body type, and gets its own type back when the marker goes.
#[test]
fn remote_bodies_follow_their_transform_and_recover() {
    let mut scene = SceneWorld::new();
    let crate_ = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 10.0, 0.0)),
        RigidBody::dynamic(),
        Collider3D::ball(0.5),
    ));
    let walker = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 5.0, 0.0)),
        RigidBody::kinematic_position(),
        Collider3D::capsule(0.5, 0.4),
        CharacterController::new(),
        CharacterVelocity::new(Vec3::new(3.0, 0.0, 0.0)),
    ));
    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 5); // bodies exist, crate falling
    let y = position(&scene, crate_).y;
    assert!(y < 10.0);
    // Becomes remote after its body exists: stops falling, moves when told.
    scene.insert_one(crate_, Remote).unwrap();
    scene.insert_one(walker, Remote).unwrap();
    let walker_x = position(&scene, walker).x;
    step_n(&mut physics, &mut scene, 30);
    assert!(
        (position(&scene, crate_).y - y).abs() < 1e-4,
        "held in place"
    );
    assert!(
        (position(&scene, walker).x - walker_x).abs() < 1e-4,
        "not walked"
    );
    scene.get::<&mut Transform>(crate_).unwrap().position = Vec3::new(4.0, 20.0, 0.0);
    step_n(&mut physics, &mut scene, 2);
    let p = position(&scene, crate_);
    assert!((p - Vec3::new(4.0, 20.0, 0.0)).length() < 1e-3, "{p}");
    // The marker goes: it falls again.
    scene.remove_one::<Remote>(crate_).unwrap();
    step_n(&mut physics, &mut scene, 30);
    assert!(position(&scene, crate_).y < 19.0);
    // Remote from the start: never falls.
    let late = scene.spawn((
        Transform::from_position(Vec3::new(9.0, 9.0, 0.0)),
        RigidBody::dynamic(),
        Collider3D::ball(0.5),
        Remote,
    ));
    step_n(&mut physics, &mut scene, 30);
    assert!((position(&scene, late).y - 9.0).abs() < 1e-4);
}

/// Code that moves a character itself (a network game replaying inputs)
/// drives it several times a frame: each move starts where the last one
/// ended, walls stop it, and placing it puts body and collider there too.
#[test]
fn driven_characters_move_many_times_a_frame_and_place_at_once() {
    let mut scene = SceneWorld::new();
    scene.spawn((
        Transform::from_position(Vec3::ZERO),
        RigidBody::fixed(),
        Collider3D::cuboid(40.0, 1.0, 40.0),
    ));
    // A wall whose near face is at x = 3.
    scene.spawn((
        Transform::from_position(Vec3::new(3.5, 2.0, 0.0)),
        RigidBody::fixed(),
        Collider3D::cuboid(1.0, 4.0, 10.0),
    ));
    let walker = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 1.4, 0.0)),
        RigidBody::kinematic_position(),
        Collider3D::capsule(0.5, 0.4),
        CharacterController::new().snap_to_ground(0.5),
        Remote,
    ));
    let mut physics = PhysicsWorld3D::new();
    let step = Vec3::new(0.05, -0.02, 0.0);
    assert!(
        physics.drive_character(&mut scene, walker, step).is_none(),
        "no body before the first step"
    );
    step_n(&mut physics, &mut scene, 1);
    // Ten moves in one frame add up.
    for _ in 0..10 {
        physics.drive_character(&mut scene, walker, step).unwrap();
    }
    let x = position(&scene, walker).x;
    assert!((x - 0.5).abs() < 0.05, "x = {x}");
    assert!(physics.grounded(walker));
    // A hundred more in one frame: held at the wall.
    for _ in 0..100 {
        physics.drive_character(&mut scene, walker, step).unwrap();
    }
    let x = position(&scene, walker).x;
    assert!((2.4..2.65).contains(&x), "stopped at the wall, x = {x}");
    // Placed back, it walks from there; and the next step keeps it there.
    assert!(physics.place_character(&mut scene, walker, Vec3::new(-2.0, 1.4, 0.0)));
    physics
        .drive_character(&mut scene, walker, Vec3::new(0.1, 0.0, 0.0))
        .unwrap();
    step_n(&mut physics, &mut scene, 1);
    let p = position(&scene, walker);
    assert!((p.x + 1.9).abs() < 0.05, "{p}");
    let hit = physics.collider_snapshot().cast_ray(
        Vec3::new(-6.0, 1.4, 0.0),
        Vec3::X,
        10.0,
        &RayFilter::default(),
    );
    let hit_x = hit.map(|h| h.point.x);
    assert!(
        hit_x.is_some_and(|x| (x + 2.3).abs() < 0.05),
        "collider there: {hit_x:?}"
    );
}

/// A script that moves a character's Transform (a respawn, a checkpoint)
/// takes its body along: it goes on from where it was put, not from where
/// it was.
#[test]
fn moving_a_characters_transform_teleports_its_body() {
    let mut scene = SceneWorld::new();
    // Ground round the origin (top at y = 0), and lower ground (top at
    // y = -2) far off, with nothing in between.
    scene.spawn((
        Transform::from_position(Vec3::new(0.0, -0.5, 0.0)),
        RigidBody::fixed(),
        Collider3D::cuboid(10.0, 1.0, 10.0),
    ));
    scene.spawn((
        Transform::from_position(Vec3::new(50.0, -2.5, 0.0)),
        RigidBody::fixed(),
        Collider3D::cuboid(10.0, 1.0, 10.0),
    ));
    let walker = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.95, 0.0)),
        RigidBody::kinematic_position(),
        Collider3D::capsule(0.5, 0.4),
        CharacterController::new().snap_to_ground(0.2),
        CharacterVelocity::new(Vec3::new(0.0, -3.0, 0.0)),
    ));
    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 20);
    let p = position(&scene, walker);
    assert!((p.y - 0.9).abs() < 0.1, "standing on the near ground: {p}");

    scene.get::<&mut Transform>(walker).unwrap().position = Vec3::new(50.0, 2.0, 0.0);
    step_n(&mut physics, &mut scene, 120);
    let p = position(&scene, walker);
    assert!((p.x - 50.0).abs() < 0.05, "{p}");
    assert!((p.y + 1.1).abs() < 0.1, "fell onto the far ground: {p}");
    let hit = physics.collider_snapshot().cast_ray(
        Vec3::new(44.0, p.y, 0.0),
        Vec3::X,
        10.0,
        &RayFilter::default(),
    );
    let hit_x = hit.map(|h| h.point.x);
    assert!(
        hit_x.is_some_and(|x| (x - 49.6).abs() < 0.05),
        "its collider went too: {hit_x:?}"
    );
}

/// A collider switched off (`entity.solid = False`) lets characters and
/// rays through until it's switched back on.
#[test]
fn colliders_switch_off_and_on() {
    let mut scene = SceneWorld::new();
    scene.spawn((
        Transform::from_position(Vec3::new(0.0, -0.5, 0.0)),
        RigidBody::fixed(),
        Collider3D::cuboid(40.0, 1.0, 40.0),
    ));
    let wall = scene.spawn((
        Transform::from_position(Vec3::new(3.0, 2.0, 0.0)),
        Collider3D::cuboid(0.5, 4.0, 10.0),
    ));
    let walker = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.95, 0.0)),
        RigidBody::kinematic_position(),
        Collider3D::capsule(0.5, 0.4),
        CharacterController::new().snap_to_ground(0.2),
        CharacterVelocity::new(Vec3::new(3.0, 0.0, 0.0)),
    ));
    let mut physics = PhysicsWorld3D::new();
    let ray = |physics: &PhysicsWorld3D| {
        physics
            .collider_snapshot()
            .cast_ray(
                Vec3::new(1.0, 1.0, 3.0),
                Vec3::X,
                10.0,
                &RayFilter::default(),
            )
            .map(|h| h.point.x)
    };
    step_n(&mut physics, &mut scene, 60);
    let x = position(&scene, walker).x;
    assert!((2.2..2.4).contains(&x), "held by the wall: {x}");
    assert!(ray(&physics).is_some_and(|x| (x - 2.75).abs() < 0.01));

    assert!(automata_physics::set_solid(&mut scene, wall, false));
    assert!(!automata_physics::solid(&scene, wall));
    step_n(&mut physics, &mut scene, 30);
    let x = position(&scene, walker).x;
    assert!(x > 3.5, "walked through: {x}");
    assert_eq!(ray(&physics), None);

    automata_physics::set_solid(&mut scene, wall, true);
    step_n(&mut physics, &mut scene, 1);
    assert!(ray(&physics).is_some());
    assert!(automata_physics::solid(&scene, walker));
    let nothing = scene.spawn((Transform::default(),));
    assert!(
        automata_physics::solid(&scene, nothing),
        "nothing to switch: solid"
    );
    assert!(!automata_physics::set_solid(&mut scene, nothing, false));
}

/// Lag compensation moves some colliders back in a copy of the world.
#[test]
fn collider_snapshots_move_colliders_for_a_rewound_check() {
    let mut scene = SceneWorld::new();
    let target = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.0, 5.0)),
        RigidBody::kinematic_position(),
        Collider3D::ball(0.5),
    ));
    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 1);
    let now = physics.collider_snapshot();
    let ray = |s: &ColliderSnapshot, x: f32| {
        s.cast_ray(Vec3::new(x, 0.0, 0.0), Vec3::Z, 20.0, &RayFilter::default())
            .map(|h| h.entity)
    };
    assert_eq!(ray(&now, 0.0), Some(target));
    assert_eq!(ray(&now, 2.0), None);
    // Where it was a moment ago: 2 m to the right.
    let moves = [(target, (Vec3::new(2.0, 0.0, 0.0), glam::Quat::IDENTITY))].into();
    let then = now.moved(&moves);
    assert_eq!(ray(&then, 0.0), None);
    assert_eq!(ray(&then, 2.0), Some(target));
    assert_eq!(ray(&now, 0.0), Some(target), "the original is untouched");
}

#[test]
fn a_force_pushes_for_one_step_only() {
    // A 1 kg box (1 m, density 1) floating without gravity.
    let mut scene = SceneWorld::new();
    let crate_ = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 10.0, 0.0)),
        RigidBody::dynamic().gravity_scale(0.0),
        Collider3D::cuboid(1.0, 1.0, 1.0),
    ));
    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 1);
    physics.apply_force(crate_, Vec3::new(60.0, 0.0, 0.0));
    step_n(&mut physics, &mut scene, 10);
    // 60 N on 1 kg for 1/60 s: 1 m/s, not 10 (it used to last forever).
    let v = physics.velocity(crate_).x;
    assert!((v - 1.0).abs() < 0.01, "v = {v}");
}

#[test]
fn a_force_pushes_a_2d_body_for_one_step_only() {
    let mut scene = SceneWorld::new();
    let puck = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 10.0, 0.0)),
        RigidBody::dynamic().gravity_scale(0.0),
        Collider2D::cuboid(1.0, 1.0),
    ));
    let mut physics = PhysicsWorld2D::new();
    physics.sync_from_scene(&mut scene);
    physics.step(&mut scene, DT);
    let mass_check = physics.velocity(puck).x;
    assert!(mass_check.abs() < 1e-6);
    physics.apply_force(puck, Vec3::new(6.0, 0.0, 0.0));
    let first = {
        physics.step(&mut scene, DT);
        physics.velocity(puck).x
    };
    for _ in 0..9 {
        physics.step(&mut scene, DT);
    }
    let v = physics.velocity(puck).x;
    assert!(first > 0.0, "it moved: {first}");
    assert!((v - first).abs() < 1e-5, "and then coasted: {first} -> {v}");
}

/// How far a ray from `from` along `dir` travels before it hits.
fn ray_distance(physics: &PhysicsWorld3D, from: Vec3, dir: Vec3) -> Option<f32> {
    physics
        .cast_ray(from, dir, 100.0, &RayFilter::everything())
        .map(|hit| hit.distance)
}

fn scaled(position: Vec3, scale: Vec3) -> Transform {
    Transform {
        position,
        scale,
        ..Transform::default()
    }
}

#[test]
fn boxes_balls_and_capsules_follow_their_entity_scale() {
    let mut scene = SceneWorld::new();
    // A unit box stretched to 4 × 1 × 2, its centre at the origin.
    scene.spawn((
        scaled(Vec3::ZERO, Vec3::new(4.0, 1.0, 2.0)),
        Collider3D::cuboid(1.0, 1.0, 1.0),
    ));
    // A ball takes the largest axis: radius 0.5 × 3.
    scene.spawn((
        scaled(Vec3::new(20.0, 0.0, 0.0), Vec3::new(1.0, 3.0, 2.0)),
        Collider3D::ball(0.5),
    ));
    // A capsule: its length from Y (0.5 × 2), its radius from the larger
    // of X and Z (0.25 × 2). So its top is at 1 + 0.5 = 1.5.
    scene.spawn((
        scaled(Vec3::new(40.0, 0.0, 0.0), Vec3::new(1.0, 2.0, 2.0)),
        Collider3D::capsule(0.5, 0.25),
    ));
    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 1);
    let near = |d: Option<f32>, want: f32| {
        let d = d.expect("the ray should hit");
        assert!((d - want).abs() < 0.01, "hit at {d}, want {want}");
    };
    near(
        ray_distance(&physics, Vec3::new(-10.0, 0.0, 0.0), Vec3::X),
        8.0,
    );
    near(
        ray_distance(&physics, Vec3::new(0.0, 10.0, 0.0), -Vec3::Y),
        9.5,
    );
    near(
        ray_distance(&physics, Vec3::new(0.0, 0.0, 10.0), -Vec3::Z),
        9.0,
    );
    near(
        ray_distance(&physics, Vec3::new(20.0, 10.0, 0.0), -Vec3::Y),
        8.5,
    );
    near(
        ray_distance(&physics, Vec3::new(40.0, 10.0, 0.0), -Vec3::Y),
        8.5,
    );
    near(
        ray_distance(&physics, Vec3::new(40.0, 0.0, 10.0), -Vec3::Z),
        9.5,
    );
}

#[test]
fn a_collider_offset_is_scaled_with_its_entity() {
    let mut scene = SceneWorld::new();
    // Offset 1 up, scaled 3 up: the unit box (now 3 tall) sits at y = 3.
    scene.spawn((
        scaled(Vec3::ZERO, Vec3::splat(3.0)),
        RigidBody::fixed(),
        Collider3D::cuboid(1.0, 1.0, 1.0).offset([0.0, 1.0, 0.0]),
    ));
    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 1);
    let d = ray_distance(&physics, Vec3::new(0.0, 10.0, 0.0), -Vec3::Y).unwrap();
    assert!((d - 5.5).abs() < 0.01, "top at {}", 10.0 - d);
}

#[test]
fn a_collider_grows_when_its_entity_is_rescaled() {
    let mut scene = SceneWorld::new();
    let block = scene.spawn((
        scaled(Vec3::ZERO, Vec3::ONE),
        RigidBody::kinematic_position(),
        Collider3D::cuboid(1.0, 1.0, 1.0).offset([0.0, 0.5, 0.0]),
    ));
    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 1);
    let top = |physics: &PhysicsWorld3D| {
        10.0 - ray_distance(physics, Vec3::new(0.0, 10.0, 0.0), -Vec3::Y).unwrap()
    };
    assert!((top(&physics) - 1.0).abs() < 0.01);
    // A script (or a clip) doubles it: the box and its offset follow.
    scene.get::<&mut Transform>(block).unwrap().scale = Vec3::splat(2.0);
    step_n(&mut physics, &mut scene, 1);
    assert!(
        (top(&physics) - 2.0).abs() < 0.01,
        "top at {}",
        top(&physics)
    );
    // A ball dropped on it rests on the bigger box.
    let ball = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 4.0, 0.0)),
        RigidBody::dynamic(),
        Collider3D::ball(0.5),
    ));
    step_n(&mut physics, &mut scene, 120);
    let y = position(&scene, ball).y;
    assert!((y - 2.5).abs() < 0.1, "ball rests at {y}");
}

#[test]
fn a_mirrored_or_flat_scale_still_builds_a_collider() {
    let mut scene = SceneWorld::new();
    scene.spawn((
        scaled(Vec3::ZERO, Vec3::new(-2.0, 1.0, 1.0)),
        Collider3D::cuboid(1.0, 1.0, 1.0),
    ));
    scene.spawn((
        scaled(Vec3::new(0.0, 0.0, -20.0), Vec3::new(1.0, 0.0, 1.0)),
        Collider3D::ball(0.5),
    ));
    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 1);
    let d = ray_distance(&physics, Vec3::new(-10.0, 0.0, 0.0), Vec3::X).unwrap();
    assert!((d - 9.0).abs() < 0.01, "mirrored box hit at {d}");
    assert!(ray_distance(&physics, Vec3::new(0.0, 10.0, -20.0), -Vec3::Y).is_some());
}

#[test]
fn a_character_standing_still_stays_still() {
    // Pressed into the floor every step (the usual `vy = -2` while
    // grounded), it rests where the controller's offset leaves it. With a
    // big normal nudge it used to bob 1 cm every few steps, which a camera
    // following it showed as a shiver.
    let mut scene = SceneWorld::new();
    let _floor = scene.spawn((
        Transform::from_position(Vec3::ZERO),
        RigidBody::fixed(),
        Collider3D::cuboid(40.0, 1.0, 40.0),
    ));
    let character = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 1.5, 0.0)),
        RigidBody::kinematic_position(),
        Collider3D::capsule(0.5, 0.4),
        CharacterController::new().snap_to_ground(0.3),
        CharacterVelocity::new(Vec3::new(0.0, -2.0, 0.0)),
    ));
    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 30);
    let mut low = f32::MAX;
    let mut high = f32::MIN;
    for _ in 0..120 {
        step_n(&mut physics, &mut scene, 1);
        let y = position(&scene, character).y;
        low = low.min(y);
        high = high.max(y);
        assert!(physics.grounded(character), "grounded at y = {y}");
    }
    assert!(high - low < 1e-3, "it bobbed from {low} to {high}");
}

#[test]
fn a_character_sent_upwards_is_not_standing() {
    // Scripts run every drawn frame and physics at its own rate: between two
    // steps, a jump (an upward velocity) must already read as off the
    // ground, or the next frame's "grounded" undoes it.
    let grounded = true;
    assert!(automata_physics::standing(grounded, None));
    let down = CharacterVelocity::new(Vec3::new(3.0, -2.0, 0.0));
    assert!(automata_physics::standing(grounded, Some(&down)));
    let level = CharacterVelocity::new(Vec3::new(3.0, 0.0, 0.0));
    assert!(automata_physics::standing(grounded, Some(&level)));
    let jump = CharacterVelocity::new(Vec3::new(3.0, 7.0, 0.0));
    assert!(!automata_physics::standing(grounded, Some(&jump)));
    assert!(!automata_physics::standing(false, Some(&down)));
}

/// A character walking at `velocity` (pressed down with `vy = -2`, as
/// scripts keep a standing character down) for two seconds: how far it went
/// per second, and its slowest step.
fn walk_speed_3d(tiled: bool, box_shaped: bool, velocity: Vec3) -> (f32, f32) {
    let mut scene = SceneWorld::new();
    let slab = |x: f32, z: f32, w: f32| Transform {
        position: Vec3::new(x, -0.1, z),
        scale: Vec3::new(w, 0.2, w),
        ..Default::default()
    };
    if tiled {
        for i in -4..24 {
            for k in -4..12 {
                scene.spawn((
                    slab(i as f32, k as f32, 1.0),
                    RigidBody::fixed(),
                    Collider3D::cuboid(1.0, 1.0, 1.0),
                ));
            }
        }
    } else {
        scene.spawn((
            slab(0.0, 0.0, 60.0),
            RigidBody::fixed(),
            Collider3D::cuboid(1.0, 1.0, 1.0),
        ));
    }
    let (shape, scale, y) = if box_shaped {
        (
            Collider3D::cuboid(1.0, 1.0, 1.0),
            Vec3::new(0.8, 1.6, 0.8),
            0.9,
        )
    } else {
        (Collider3D::capsule(0.5, 0.5), Vec3::ONE, 1.1)
    };
    let character = scene.spawn((
        Transform {
            position: Vec3::new(0.0, y, 0.2),
            scale,
            ..Default::default()
        },
        RigidBody::kinematic_position(),
        shape,
        CharacterController::new().snap_to_ground(0.3),
        CharacterVelocity::new(Vec3::new(0.0, -2.0, 0.0)),
    ));
    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 30);
    scene
        .get::<&mut CharacterVelocity>(character)
        .unwrap()
        .velocity = velocity;
    let start = position(&scene, character);
    let mut last = start;
    let mut slowest = f32::MAX;
    for _ in 0..120 {
        step_n(&mut physics, &mut scene, 1);
        let now = position(&scene, character);
        slowest = slowest.min(Vec3::new(now.x - last.x, 0.0, now.z - last.z).length() / DT);
        last = now;
    }
    assert!(physics.grounded(character), "it lost the ground");
    let gone = Vec3::new(last.x - start.x, 0.0, last.z - start.z).length();
    (gone / 2.0, slowest)
}

#[test]
fn a_standing_character_walks_and_sprints_at_full_speed() {
    // Pressed down with `vy = -2`, Rapier's controller lost most of the walk
    // (a capsule on a tiled floor crept at 0.05 m/s of 5): it felt like
    // heavy friction.
    for tiled in [false, true] {
        for box_shaped in [false, true] {
            for velocity in [
                Vec3::new(5.0, -2.0, 0.0),
                Vec3::new(8.0, -2.0, 0.0),
                Vec3::new(3.0, -2.0, 3.0),
            ] {
                let asked = Vec3::new(velocity.x, 0.0, velocity.z).length();
                let (speed, slowest) = walk_speed_3d(tiled, box_shaped, velocity);
                let what = format!("tiled {tiled}, box {box_shaped}, asked {asked}");
                assert!((speed - asked).abs() < 0.05, "{what}: it went {speed} m/s");
                assert!(
                    slowest > asked * 0.95,
                    "{what}: a step slowed to {slowest} m/s"
                );
            }
        }
    }
}

/// A capsule walking 5 m/s up (`dir` 1) or down (-1) a ramp of `degrees`
/// for two seconds: (horizontal speed, height gained, steps in the air).
fn ramp_walk(degrees: f32, dir: f32) -> (f32, f32, usize) {
    let mut scene = SceneWorld::new();
    let angle = degrees.to_radians();
    scene.spawn((
        Transform {
            position: Vec3::ZERO,
            rotation: glam::Quat::from_rotation_z(angle),
            scale: Vec3::new(60.0, 0.2, 10.0),
        },
        RigidBody::fixed(),
        Collider3D::cuboid(1.0, 1.0, 1.0),
    ));
    let x = -dir * 6.0;
    let character = scene.spawn((
        Transform::from_position(Vec3::new(x, x * angle.tan() + 0.1 / angle.cos() + 1.1, 0.0)),
        RigidBody::kinematic_position(),
        Collider3D::capsule(0.5, 0.5),
        CharacterController::new().snap_to_ground(0.3),
        CharacterVelocity::new(Vec3::new(0.0, -2.0, 0.0)),
    ));
    let mut physics = PhysicsWorld3D::new();
    step_n(&mut physics, &mut scene, 30);
    scene
        .get::<&mut CharacterVelocity>(character)
        .unwrap()
        .velocity = Vec3::new(5.0 * dir, -2.0, 0.0);
    let start = position(&scene, character);
    let mut airborne = 0;
    for _ in 0..120 {
        step_n(&mut physics, &mut scene, 1);
        airborne += usize::from(!physics.grounded(character));
    }
    let end = position(&scene, character);
    ((end.x - start.x).abs() / 2.0, end.y - start.y, airborne)
}

#[test]
fn a_character_walks_up_and_down_gentle_slopes_at_full_speed() {
    for degrees in [10.0, 25.0] {
        let (up, rose, air) = ramp_walk(degrees, 1.0);
        assert!(up > 4.9, "{degrees}° up: {up} m/s");
        assert!(
            rose > 0.0 && air == 0,
            "{degrees}° up: rose {rose}, {air} steps in the air"
        );
        let (down, fell, air) = ramp_walk(degrees, -1.0);
        assert!(down > 4.9, "{degrees}° down: {down} m/s");
        assert!(
            fell < 0.0 && air == 0,
            "{degrees}° down: fell {fell}, {air} steps in the air"
        );
    }
    // Too steep to climb (the default limit is 45°): it gets nowhere.
    let (_, rose, _) = ramp_walk(55.0, 1.0);
    assert!(rose < 0.1, "it climbed a 55° slope by {rose}");
}
