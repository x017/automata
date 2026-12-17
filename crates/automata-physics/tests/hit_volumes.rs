//! L1a: hit volumes in both worlds: sweeping so fast moves don't skip,
//! once per activation, layers, the owner left alone, animation events.

use std::sync::Arc;

use automata_assets::anim::{Channel, Interpolation, Property, RigNode, Trs};
use automata_assets::{Clip, Rig};
use automata_physics::prelude::*;
use automata_physics::{HitEvent, HitVolume, HitVolumeEdit, HitVolumeState, PhysicsSettings};
use automata_scene::{Animator, Entity, Parent, SceneWorld, Transform};
use glam::{Quat, Vec3};

/// No hits.
const NONE: Vec<HitEvent> = Vec::new();

const DT: f32 = 1.0 / 60.0;

fn step3(physics: &mut PhysicsWorld3D, scene: &mut SceneWorld) -> Vec<HitEvent> {
    physics.sync_from_scene(scene);
    physics.move_characters(scene, DT);
    physics.step(scene, DT).hits
}

fn step2(physics: &mut PhysicsWorld2D, scene: &mut SceneWorld) -> Vec<HitEvent> {
    physics.sync_from_scene(scene);
    physics.move_characters(scene, DT);
    physics.step(scene, DT).hits
}

fn wall(scene: &mut SceneWorld, at: Vec3) -> Entity {
    scene.spawn((
        Transform::from_position(at),
        RigidBody::fixed(),
        Collider3D::cuboid(0.1, 2.0, 2.0),
    ))
}

fn set_x(scene: &mut SceneWorld, e: Entity, x: f32) {
    scene.get::<&mut Transform>(e).unwrap().position.x = x;
}

fn set_active(scene: &mut SceneWorld, e: Entity, on: bool) {
    let mut v = scene.get::<&mut HitVolume>(e).unwrap();
    HitVolumeEdit {
        active: Some(on),
        restart: false,
    }
    .apply(&mut v);
}

#[test]
fn a_fast_swing_hits_a_thin_wall_it_jumps_right_over() {
    let mut scene = SceneWorld::new();
    let target = wall(&mut scene, Vec3::new(5.0, 0.0, 0.0));
    let fist = scene.spawn((
        Transform::from_position(Vec3::ZERO),
        HitVolume::sphere(0.2).named("fist").active(true),
    ));
    let mut physics = PhysicsWorld3D::new();
    assert_eq!(step3(&mut physics, &mut scene), NONE);
    // 10 m in one step: from well before the wall to well past it.
    set_x(&mut scene, fist, 10.0);
    let hits = step3(&mut physics, &mut scene);
    assert_eq!(hits.len(), 1, "{hits:?}");
    let h = &hits[0];
    assert_eq!((h.entity, h.hit.other), (fist, target));
    assert_eq!(h.hit.volume, "fist");
    assert_eq!(h.hit.seq, 1);
    assert!(
        (h.hit.direction - Vec3::X).length() < 1e-4,
        "{:?}",
        h.hit.direction
    );
    assert!(
        (h.hit.point.x - 4.95).abs() < 0.02,
        "on the near face: {:?}",
        h.hit.point
    );
    assert_eq!(physics.hits().len(), 1);
    let state = scene.get::<&HitVolumeState>(fist).unwrap();
    assert_eq!((state.activations, state.hits.len()), (1, 1));
}

#[test]
fn each_thing_is_hit_once_per_activation() {
    let mut scene = SceneWorld::new();
    let target = wall(&mut scene, Vec3::ZERO);
    let hazard = scene.spawn((
        Transform::from_position(Vec3::ZERO),
        HitVolume::cuboid([1.0; 3]).active(true),
    ));
    let mut physics = PhysicsWorld3D::new();
    let mut count = 0;
    for _ in 0..30 {
        count += step3(&mut physics, &mut scene).len();
    }
    assert_eq!(count, 1, "sitting in it for half a second: one hit");
    // Off, then on again: a new activation.
    set_active(&mut scene, hazard, false);
    assert_eq!(step3(&mut physics, &mut scene), NONE);
    set_active(&mut scene, hazard, true);
    let hits = step3(&mut physics, &mut scene);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].hit.other, target);
    // A restart while on (a combo's next swing) hits again too.
    HitVolumeEdit {
        active: None,
        restart: true,
    }
    .apply(&mut scene.get::<&mut HitVolume>(hazard).unwrap());
    assert_eq!(step3(&mut physics, &mut scene).len(), 1);
    assert_eq!(scene.get::<&HitVolumeState>(hazard).unwrap().activations, 3);
    // Still: no direction of travel, so from its centre to the point.
    assert!(physics.hits()[0].hit.direction.is_finite());
}

#[test]
fn inactive_volumes_hit_nothing() {
    let mut scene = SceneWorld::new();
    wall(&mut scene, Vec3::ZERO);
    scene.spawn((Transform::from_position(Vec3::ZERO), HitVolume::sphere(1.0)));
    let mut physics = PhysicsWorld3D::new();
    for _ in 0..5 {
        assert_eq!(step3(&mut physics, &mut scene), NONE);
    }
}

#[test]
fn layers_decide_what_it_can_touch() {
    let mut scene = SceneWorld::new();
    scene.spawn((PhysicsSettings {
        layers: vec!["Enemy".into(), "Prop".into(), "Hitbox".into()],
        ..PhysicsSettings::default()
    },));
    let enemy = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.0, 0.0)),
        Collider3D::ball(0.5).on_layer("Enemy"),
    ));
    let _prop = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.0, 1.0)),
        Collider3D::ball(0.5).on_layer("Prop"),
    ));
    let _trigger = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.0, -1.0)),
        Collider3D::ball(0.5).on_layer("Enemy").sensor(true),
    ));
    scene.spawn((
        Transform::from_position(Vec3::ZERO),
        HitVolume::sphere(2.0)
            .on_layer("Hitbox")
            .colliding_with(&["Enemy"])
            .active(true),
    ));
    let mut physics = PhysicsWorld3D::new();
    let hits = step3(&mut physics, &mut scene);
    let others: Vec<Entity> = hits.iter().map(|h| h.hit.other).collect();
    assert_eq!(others, [enemy], "not the prop, nor the trigger");
}

#[test]
fn sensors_are_touched_when_asked() {
    let mut scene = SceneWorld::new();
    let trigger = scene.spawn((
        Transform::from_position(Vec3::ZERO),
        Collider3D::ball(0.5).sensor(true),
    ));
    let mut volume = HitVolume::sphere(1.0).active(true);
    volume.sensors = true;
    scene.spawn((Transform::from_position(Vec3::ZERO), volume));
    let mut physics = PhysicsWorld3D::new();
    let hits = step3(&mut physics, &mut scene);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].hit.other, trigger);
}

#[test]
fn a_volume_leaves_its_own_owner_alone() {
    let mut scene = SceneWorld::new();
    let hero = scene.spawn((
        Transform::from_position(Vec3::ZERO),
        RigidBody::kinematic_position(),
        Collider3D::capsule(0.5, 0.4),
    ));
    // A sword in the hero's hand, reaching into the hero's own capsule.
    scene.spawn((
        Transform::from_position(Vec3::new(0.5, 0.0, 0.0)),
        Parent(hero),
        HitVolume::capsule(0.5, 0.2).named("sword").active(true),
    ));
    // A volume on the hero itself.
    scene
        .insert_one(hero, HitVolume::sphere(0.7).active(true))
        .unwrap();
    let foe = scene.spawn((
        Transform::from_position(Vec3::new(0.9, 0.0, 0.0)),
        Collider3D::ball(0.3),
    ));
    let mut physics = PhysicsWorld3D::new();
    let hits = step3(&mut physics, &mut scene);
    let others: Vec<Entity> = hits.iter().map(|h| h.hit.other).collect();
    assert_eq!(
        others,
        [foe, foe],
        "both hit the foe, not the hero: {hits:?}"
    );
}

#[test]
fn a_child_volume_turns_with_its_parent_and_sweeps_the_arc() {
    let mut scene = SceneWorld::new();
    // Behind the hero (-X), a post the blade only meets halfway round.
    let post = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 0.0, 1.5)),
        Collider3D::ball(0.1),
    ));
    let hero = scene.spawn((Transform::from_position(Vec3::ZERO),));
    scene.spawn((
        Transform::from_position(Vec3::ZERO),
        Parent(hero),
        HitVolume::sphere(0.1)
            .at(Vec3::new(1.5, 0.0, 0.0))
            .active(true),
    ));
    let mut physics = PhysicsWorld3D::new();
    assert_eq!(step3(&mut physics, &mut scene), NONE);
    // Half a turn in one step: the blade passes (0, 0, 1.5) on the way.
    scene.get::<&mut Transform>(hero).unwrap().rotation =
        Quat::from_rotation_y(-std::f32::consts::PI * 0.999);
    let hits = step3(&mut physics, &mut scene);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].hit.other, post);
}

/// A rig whose clip "Swing" (1 s) fires `on` at 0.25 and `off` at 0.75,
/// and "Idle", which fires nothing.
fn swing_rig() -> Arc<Rig> {
    let clip = |name: &str| Clip {
        name: name.into(),
        duration: 1.0,
        channels: vec![Channel {
            node: 0,
            property: Property::Translation,
            interpolation: Interpolation::Linear,
            times: vec![0.0, 1.0],
            values: vec![0.0; 6],
        }],
        events: Vec::new(),
        keyed: Vec::new(),
    };
    let mut swing = clip("Swing");
    swing.add_event(0.25, "on");
    swing.add_event(0.75, "off");
    Arc::new(Rig {
        nodes: vec![RigNode {
            name: "root".into(),
            parent: None,
            rest: Trs::IDENTITY,
        }],
        joints: vec![(0, glam::Mat4::IDENTITY)],
        import: glam::Mat4::IDENTITY,
        clips: vec![swing, clip("Idle")],
        springs: automata_assets::springs::Springs::default(),
    })
}

#[test]
fn animation_events_switch_a_volume_on_and_off() {
    let mut scene = SceneWorld::new();
    let mut animator = Animator::new(swing_rig());
    animator.looping = false;
    animator.play("Swing");
    let hero = scene.spawn((Transform::from_position(Vec3::ZERO), animator));
    let fist = scene.spawn((
        Transform::from_position(Vec3::ZERO),
        Parent(hero),
        HitVolume::sphere(0.5).events("on", "off"),
    ));
    let mut physics = PhysicsWorld3D::new();
    let mut on_steps = Vec::new();
    for i in 0..60 {
        step3(&mut physics, &mut scene);
        if scene.get::<&HitVolume>(fist).unwrap().active {
            on_steps.push(i);
        }
        automata_scene::animate(&mut scene, DT);
    }
    // On from the step after 0.25 s to the step after 0.75 s.
    let (first, last) = (on_steps[0], *on_steps.last().unwrap());
    assert!((14..=17).contains(&first), "{on_steps:?}");
    assert!((43..=46).contains(&last), "{on_steps:?}");
    assert_eq!(on_steps.len(), last - first + 1, "one stretch");
}

#[test]
fn a_swing_cut_short_switches_its_volume_off() {
    let mut scene = SceneWorld::new();
    let mut animator = Animator::new(swing_rig());
    animator.play("Swing");
    let hero = scene.spawn((Transform::from_position(Vec3::ZERO), animator));
    let fist = scene.spawn((
        Transform::from_position(Vec3::ZERO),
        Parent(hero),
        HitVolume::sphere(0.5).events("on", "off"),
    ));
    let mut physics = PhysicsWorld3D::new();
    for _ in 0..24 {
        step3(&mut physics, &mut scene);
        automata_scene::animate(&mut scene, DT);
    }
    step3(&mut physics, &mut scene);
    assert!(scene.get::<&HitVolume>(fist).unwrap().active);
    // Interrupted (a stagger): "off" never fires.
    scene.get::<&mut Animator>(hero).unwrap().play("Idle");
    automata_scene::animate(&mut scene, DT);
    step3(&mut physics, &mut scene);
    assert!(!scene.get::<&HitVolume>(fist).unwrap().active);
}

#[test]
fn a_volume_started_on_stays_on_without_events() {
    let mut scene = SceneWorld::new();
    let fist = scene.spawn((
        Transform::from_position(Vec3::ZERO),
        HitVolume::sphere(0.5).active(true),
    ));
    let mut physics = PhysicsWorld3D::new();
    for _ in 0..10 {
        step3(&mut physics, &mut scene);
    }
    assert!(scene.get::<&HitVolume>(fist).unwrap().active);
}

#[test]
fn a_2d_stomp_hits_what_it_lands_on() {
    let mut scene = SceneWorld::new();
    let goomba = scene.spawn((
        Transform::from_position(Vec3::ZERO),
        Collider2D::cuboid(1.0, 1.0),
    ));
    let hero = scene.spawn((
        Transform::from_position(Vec3::new(0.0, 5.0, 0.0)),
        Collider2D::cuboid(0.8, 1.0),
        RigidBody::kinematic_position(),
    ));
    let feet = scene.spawn((
        Transform::from_position(Vec3::new(0.0, -0.6, 0.0)),
        Parent(hero),
        HitVolume::cuboid([0.6, 0.2, 1.0])
            .named("stomp")
            .active(true),
    ));
    let mut physics = PhysicsWorld2D::new();
    let mut physics3 = PhysicsWorld3D::new();
    assert_eq!(step2(&mut physics, &mut scene), NONE);
    // A 3D world stepping the same scene leaves the 2D volume alone.
    assert_eq!(step3(&mut physics3, &mut scene), NONE);
    // Falls through the goomba's whole height in one step.
    scene.get::<&mut Transform>(hero).unwrap().position.y = -3.0;
    let hits = step2(&mut physics, &mut scene);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!((hits[0].entity, hits[0].hit.other), (feet, goomba));
    assert!((hits[0].hit.direction - Vec3::NEG_Y).length() < 1e-4);
    assert_eq!(hits[0].hit.point.z, 0.0);
}

#[test]
fn a_volume_attached_to_a_bone_follows_the_animation() {
    // The "hand" bone slides +X from 0 to 2 m over a second.
    let rig = Rig {
        nodes: vec![RigNode {
            name: "hand".into(),
            parent: None,
            rest: Trs::IDENTITY,
        }],
        joints: vec![(0, glam::Mat4::IDENTITY)],
        import: glam::Mat4::IDENTITY,
        clips: vec![Clip {
            name: "Reach".into(),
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
    let mut animator = Animator::new(Arc::new(rig));
    animator.looping = false;
    animator.play("Reach");
    let mut scene = SceneWorld::new();
    scene.spawn((
        Transform::from_position(Vec3::ZERO),
        automata_scene::Name("hero".into()),
        animator,
    ));
    let post = scene.spawn((
        Transform::from_position(Vec3::new(1.0, 0.0, 0.0)),
        Collider3D::ball(0.1),
    ));
    scene.spawn((
        Transform::from_position(Vec3::ZERO),
        automata_scene::Attachment::new("hero", "hand", Transform::default()),
        HitVolume::sphere(0.1).active(true),
    ));
    automata_scene::attach_to_bones(&mut scene);
    let mut physics = PhysicsWorld3D::new();
    let mut when = None;
    for i in 0..60 {
        automata_scene::animate(&mut scene, DT);
        let hits = step3(&mut physics, &mut scene);
        if let Some(h) = hits.first() {
            assert_eq!(h.hit.other, post);
            assert!(h.hit.direction.x > 0.99);
            when.get_or_insert(i);
        }
    }
    // The hand's edge reaches the post's (0.8 m) at 0.4 s.
    let when = when.expect("the hand reached the post");
    assert!((22..=26).contains(&when), "hit at step {when}");
}
