//! Blockout shapes collide (I2a): a baked block is static scenery made of
//! its own triangles, cuts included, unless it has a collider of its own.

use automata_physics::prelude::*;
use automata_scene::{Block, BlockKind, SceneWorld, Transform};
use glam::Vec3;

const DT: f32 = 1.0 / 60.0;

#[test]
fn rays_hit_a_blocks_shape_and_pass_through_its_cut_doorway() {
    let mut scene = SceneWorld::new();
    scene.spawn((PhysicsSettings::default(),));
    // A 4 x 3 wall, 0.5 thick, standing on the ground at z = 0.
    let wall = scene.spawn((
        Block::cube(Vec3::new(4.0, 3.0, 0.5)),
        Transform::from_position(Vec3::new(0.0, 1.5, 0.0)),
    ));
    // A door 1 m wide and 2 m tall through it.
    scene.spawn((
        Block::cube(Vec3::new(1.0, 2.0, 2.0)).subtracting(),
        Transform::from_position(Vec3::new(0.0, 1.0, 0.0)),
    ));
    // A ramp whose slope rises 1 m over 2 m towards -Z.
    let ramp = scene.spawn((
        Block::new(BlockKind::Wedge, Vec3::new(2.0, 1.0, 2.0)),
        Transform::from_position(Vec3::new(10.0, 0.5, 0.0)),
    ));
    let mut physics = PhysicsWorld3D::new();
    physics.sync_from_scene(&mut scene);
    physics.step(&mut scene, DT);
    let filter = RayFilter::default();

    // Beside the door: the wall's face, 0.25 in front of its middle.
    let hit = physics
        .cast_ray(Vec3::new(1.5, 1.0, 5.0), Vec3::NEG_Z, 20.0, &filter)
        .expect("the wall");
    assert_eq!(hit.entity, wall);
    assert!((hit.distance - 4.75).abs() < 1e-3, "{hit:?}");
    // Through the doorway nothing is hit; above it, the lintel is.
    assert!(physics
        .cast_ray(Vec3::new(0.0, 1.0, 5.0), Vec3::NEG_Z, 20.0, &filter)
        .is_none());
    let lintel = physics
        .cast_ray(Vec3::new(0.0, 2.5, 5.0), Vec3::NEG_Z, 20.0, &filter)
        .expect("the lintel");
    assert_eq!(lintel.entity, wall);

    // Straight down onto the ramp's middle: half way up its slope.
    let slope = physics
        .cast_ray(Vec3::new(10.0, 5.0, 0.0), Vec3::NEG_Y, 20.0, &filter)
        .expect("the ramp");
    assert_eq!(slope.entity, ramp);
    assert!((slope.point.y - 0.5).abs() < 1e-3, "{slope:?}");
    let n = Vec3::new(0.0, 2.0, 1.0).normalize();
    assert!(slope.normal.dot(n) > 0.999, "{slope:?}");
}

#[test]
fn a_ball_rolls_down_a_ramp_and_blocks_can_opt_out_of_colliding() {
    let mut scene = SceneWorld::new();
    scene.spawn((PhysicsSettings::default(),));
    scene.spawn((
        Block::cube(Vec3::new(100.0, 1.0, 100.0)),
        Transform::from_position(Vec3::new(0.0, -0.5, 0.0)),
    ));
    scene.spawn((
        Block::new(BlockKind::Wedge, Vec3::new(2.0, 2.0, 4.0)),
        Transform::from_position(Vec3::new(0.0, 1.0, 0.0)),
    ));
    // A ghost block (no collider) where the ball would otherwise stop.
    scene.spawn((
        Block {
            collider: false,
            ..Block::cube(Vec3::new(4.0, 4.0, 1.0))
        },
        Transform::from_position(Vec3::new(0.0, 2.0, 4.0)),
    ));
    let ball = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 3.0, -1.0)),
        RigidBody::dynamic(),
        Collider3D::ball(0.25),
    ));
    let mut physics = PhysicsWorld3D::new();
    for _ in 0..240 {
        physics.sync_from_scene(&mut scene);
        physics.step(&mut scene, DT);
    }
    let p = scene.get::<&Transform>(ball).unwrap().position;
    // Down the slope towards +Z, through the ghost, resting on the floor.
    assert!(p.z > 3.0, "{p}");
    assert!((p.y - 0.25).abs() < 0.05, "{p}");
    // Floor, ramp and ball: the ghost has none.
    assert_eq!(physics.collider_count(), 3);
}

#[test]
fn a_mesh_collider_without_a_model_takes_the_entitys_own_mesh() {
    use automata_scene::MeshVisual;
    let mut scene = SceneWorld::new();
    scene.spawn((PhysicsSettings::default(),));
    // A block converted to a plain mesh: a 2 m ramp's triangles, high at
    // the back.
    let baked =
        Block::new(BlockKind::Wedge, Vec3::new(2.0, 1.0, 2.0)).bake(glam::Mat4::IDENTITY, &[]);
    let ramp = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.5, 0.0)),
        MeshVisual::custom(baked.merged(), [1.0; 4]),
        Collider3D::new(Shape3D::Mesh {
            model: String::new(),
        }),
    ));
    // A plain cube primitive lends its triangles to a hull too.
    let cube = scene.spawn((
        Transform::from_position(Vec3::new(5.0, 0.5, 0.0)),
        MeshVisual::cube(1.0, [1.0; 4]),
        Collider3D::new(Shape3D::ConvexHull {
            model: String::new(),
        }),
    ));
    let mut physics = PhysicsWorld3D::new();
    physics.sync_from_scene(&mut scene);
    physics.step(&mut scene, DT);
    let filter = RayFilter::default();
    let slope = physics
        .cast_ray(Vec3::new(0.0, 5.0, 0.0), Vec3::NEG_Y, 20.0, &filter)
        .expect("the ramp");
    assert_eq!(slope.entity, ramp);
    assert!((slope.point.y - 0.5).abs() < 1e-3, "{slope:?}");
    let top = physics
        .cast_ray(Vec3::new(5.0, 5.0, 0.0), Vec3::NEG_Y, 20.0, &filter)
        .expect("the cube");
    assert_eq!(top.entity, cube);
    assert!((top.point.y - 1.0).abs() < 1e-3, "{top:?}");
}
