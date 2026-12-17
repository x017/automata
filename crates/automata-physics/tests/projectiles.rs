//! L1c: projectiles in both worlds: swept so fast shots never pass through
//! thin walls, gravity, drag, range and lifetime, homing, the four contact
//! kinds, pushes, layers, the shooter left alone, and parked shots reused.

use automata_physics::prelude::*;
use automata_physics::{
    clear_projectiles, fire_projectiles, live_projectiles, FireRequest, FlightPhase, OnContact,
    PhysicsSettings, Projectile, ProjectileEdit, ProjectileFlight, ProjectileHit,
};
use automata_scene::{Entity, Hidden, Name, SceneWorld, Sprite2D, Transform};
use glam::Vec3;

const DT: f32 = 1.0 / 60.0;

/// No hits.
const NONE: Vec<ProjectileHit> = Vec::new();

fn step3(physics: &mut PhysicsWorld3D, scene: &mut SceneWorld) -> Vec<ProjectileHit> {
    physics.sync_from_scene(scene);
    physics.move_characters(scene, DT);
    physics.step(scene, DT).projectile_hits
}

fn step2(physics: &mut PhysicsWorld2D, scene: &mut SceneWorld) -> Vec<ProjectileHit> {
    physics.sync_from_scene(scene);
    physics.move_characters(scene, DT);
    physics.step(scene, DT).projectile_hits
}

fn wall(scene: &mut SceneWorld, at: Vec3) -> Entity {
    scene.spawn((
        Name::new("Wall"),
        Transform::from_position(at),
        RigidBody::fixed(),
        Collider3D::cuboid(0.02, 3.0, 3.0),
    ))
}

/// Fires one shot of `settings` (prefab `key`), making it if needed.
fn fire(
    scene: &mut SceneWorld,
    key: &str,
    settings: &Projectile,
    mut request: FireRequest,
) -> Result<Entity, String> {
    request.prefab = key.to_string();
    fire_projectiles(scene, &[request], |world, _| {
        Ok(world.spawn((Name::new("Shot"), Transform::default(), settings.clone())))
    })
    .remove(0)
}

fn shoot(scene: &mut SceneWorld, settings: &Projectile, from: Vec3, velocity: Vec3) -> Entity {
    // One prefab per settings (parked shots keep theirs).
    fire(
        scene,
        &format!("{settings:?}"),
        settings,
        FireRequest {
            position: from,
            velocity: Some(velocity),
            ..FireRequest::default()
        },
    )
    .unwrap()
}

fn flight(scene: &SceneWorld, e: Entity) -> ProjectileFlight {
    *scene.get::<&ProjectileFlight>(e).unwrap()
}

fn position(scene: &SceneWorld, e: Entity) -> Vec3 {
    scene.get::<&Transform>(e).unwrap().position
}

#[test]
fn a_very_fast_shot_never_passes_through_a_thin_wall() {
    let mut scene = SceneWorld::new();
    let target = wall(&mut scene, Vec3::new(5.0, 0.0, 0.0));
    let mut physics = PhysicsWorld3D::new();
    // 1200 m/s: 20 m a step, the wall is 4 cm thick.
    let shot = shoot(
        &mut scene,
        &Projectile::bullet(1200.0).named("bullet"),
        Vec3::ZERO,
        Vec3::new(1200.0, 0.0, 0.0),
    );
    let hits = step3(&mut physics, &mut scene);
    assert_eq!(hits.len(), 1, "{hits:?}");
    let h = &hits[0];
    assert_eq!((h.projectile, h.other, h.seq), (shot, target, 1));
    assert_eq!((h.name.as_str(), h.outcome), ("bullet", "parked"));
    assert!(
        (h.point.x - 4.99).abs() < 1e-3,
        "on the near face: {:?}",
        h.point
    );
    assert!((h.normal - Vec3::NEG_X).length() < 1e-3, "{:?}", h.normal);
    assert!((h.direction - Vec3::X).length() < 1e-4);
    assert!((h.velocity.x - 1200.0).abs() < 1e-2);
    // Vanished: parked and hidden, not despawned.
    assert_eq!(flight(&scene, shot).phase, FlightPhase::Parked);
    assert!(scene.satisfies::<&Hidden>(shot));
    assert_eq!(physics.projectile_hits().len(), 1);
    assert_eq!(live_projectiles(&scene, None), 0);
    assert_eq!(step3(&mut physics, &mut scene), NONE);
}

#[test]
fn a_thin_ray_reports_the_surface_too() {
    let mut scene = SceneWorld::new();
    let target = wall(&mut scene, Vec3::new(3.0, 0.0, 0.0));
    let mut physics = PhysicsWorld3D::new();
    let ray = Projectile {
        radius: 0.0,
        ..Projectile::bullet(600.0)
    };
    shoot(&mut scene, &ray, Vec3::ZERO, Vec3::new(600.0, 0.0, 0.0));
    let hits = step3(&mut physics, &mut scene);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].other, target);
    assert!((hits[0].point.x - 2.99).abs() < 1e-3, "{:?}", hits[0].point);
}

#[test]
fn gravity_arcs_drag_slows_and_range_and_lifetime_end_it() {
    let mut scene = SceneWorld::new();
    let mut physics = PhysicsWorld3D::new();
    let lob = Projectile {
        gravity: 1.0,
        ..Projectile::default()
    };
    let ball = shoot(&mut scene, &lob, Vec3::ZERO, Vec3::new(10.0, 10.0, 0.0));
    for _ in 0..60 {
        step3(&mut physics, &mut scene);
    }
    let p = position(&scene, ball);
    // After a second: x = 10, y = 10 - g/2 (semi-implicit Euler: a touch
    // lower).
    assert!((p.x - 10.0).abs() < 1e-3, "{p:?}");
    assert!((p.y - (10.0 - 9.81 / 2.0)).abs() < 0.1, "{p:?}");
    let v = flight(&scene, ball).velocity;
    assert!((v.y - (10.0 - 9.81)).abs() < 1e-3, "{v:?}");
    // It faces where it's going (-Z along the velocity).
    let facing = scene.get::<&Transform>(ball).unwrap().rotation * Vec3::NEG_Z;
    assert!((facing - v.normalize()).length() < 1e-4);

    let slow = Projectile {
        drag: 1.0,
        ..Projectile::default()
    };
    let dragged = shoot(&mut scene, &slow, Vec3::ZERO, Vec3::new(0.0, 0.0, -10.0));
    for _ in 0..60 {
        step3(&mut physics, &mut scene);
    }
    let speed = flight(&scene, dragged).velocity.length();
    assert!((speed - 10.0 * (-1.0f32).exp()).abs() < 0.05, "{speed}");

    let short = Projectile {
        range: 3.5,
        ..Projectile::default()
    };
    let ranged = shoot(&mut scene, &short, Vec3::ZERO, Vec3::new(0.0, 0.0, 60.0));
    for _ in 0..3 {
        step3(&mut physics, &mut scene);
    }
    assert!(flight(&scene, ranged).live(), "2 m so far");
    step3(&mut physics, &mut scene);
    assert!(!flight(&scene, ranged).live(), "past 3 m");

    let brief = Projectile {
        lifetime: 0.09,
        ..Projectile::default()
    };
    let timed = shoot(&mut scene, &brief, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
    for _ in 0..5 {
        step3(&mut physics, &mut scene);
    }
    assert!(flight(&scene, timed).live());
    step3(&mut physics, &mut scene);
    assert!(!flight(&scene, timed).live(), "past 0.09 s");
}

#[test]
fn homing_shots_turn_towards_their_target() {
    let mut scene = SceneWorld::new();
    let mut physics = PhysicsWorld3D::new();
    let target = scene.spawn((
        Name::new("Target"),
        Transform::from_position(Vec3::new(0.0, 0.0, -20.0)),
    ));
    let seeker = Projectile {
        homing: 180.0,
        ..Projectile::default()
    };
    let shot = fire(
        &mut scene,
        "seeker.prefab",
        &seeker,
        FireRequest {
            position: Vec3::ZERO,
            velocity: Some(Vec3::new(10.0, 0.0, 0.0)),
            target: Some(target),
            ..FireRequest::default()
        },
    )
    .unwrap();
    for _ in 0..30 {
        step3(&mut physics, &mut scene);
    }
    let v = flight(&scene, shot).velocity;
    assert!((v.length() - 10.0).abs() < 1e-3, "keeps its speed: {v:?}");
    assert!(v.normalize().dot(Vec3::NEG_Z) > 0.99, "turned 90°: {v:?}");
    // A script steers it away and stops it homing.
    ProjectileEdit {
        velocity: Some(Vec3::new(0.0, 5.0, 0.0)),
        target: Some(None),
        vanish: false,
    }
    .apply(&mut scene, shot);
    step3(&mut physics, &mut scene);
    assert_eq!(flight(&scene, shot).velocity, Vec3::new(0.0, 5.0, 0.0));
    assert_eq!(flight(&scene, shot).target, None);
    ProjectileEdit {
        vanish: true,
        ..ProjectileEdit::default()
    }
    .apply(&mut scene, shot);
    assert!(!flight(&scene, shot).live());
}

/// A homing shot steers for the middle of its target's collider: a
/// character whose origin is at its feet is struck in the body, not
/// missed by a shot diving into the ground.
#[test]
fn homing_shots_aim_at_the_middle_of_their_targets_collider() {
    let mut scene = SceneWorld::new();
    let mut physics = PhysicsWorld3D::new();
    scene.spawn((
        Name::new("Ground"),
        Transform::from_position(Vec3::new(0.0, -0.5, 0.0)),
        RigidBody::fixed(),
        Collider3D::cuboid(60.0, 1.0, 60.0),
    ));
    let target = scene.spawn((
        Name::new("Dummy"),
        Transform::from_position(Vec3::new(0.0, 0.0, -12.0)),
        RigidBody::fixed(),
        Collider3D::capsule(0.55, 0.3).offset([0.0, 0.9, 0.0]),
    ));
    let seeker = Projectile {
        homing: 240.0,
        speed: 14.0,
        ..Projectile::default()
    };
    fire(
        &mut scene,
        "bolt.prefab",
        &seeker,
        FireRequest {
            // Fired up and off to the side: homing brings it round.
            position: Vec3::new(0.0, 1.4, 0.0),
            velocity: Some(Vec3::new(9.0, 6.0, -8.0)),
            target: Some(target),
            ..FireRequest::default()
        },
    )
    .unwrap();
    let mut struck = None;
    for _ in 0..90 {
        if let Some(hit) = step3(&mut physics, &mut scene).first() {
            struck = Some((hit.other, hit.point));
            break;
        }
    }
    let (other, point) = struck.expect("it struck something");
    assert_eq!(other, target, "struck the dummy, not the ground ({point})");
    assert!((0.5..1.6).contains(&point.y), "in the body: {point}");
}

#[test]
fn stop_stick_and_bounce() {
    let mut scene = SceneWorld::new();
    let mut physics = PhysicsWorld3D::new();
    let floor = scene.spawn((
        Name::new("Floor"),
        Transform::from_position(Vec3::new(0.0, -0.25, 0.0)),
        RigidBody::fixed(),
        Collider3D::cuboid(50.0, 0.5, 50.0),
    ));
    // Stop: lands and stays where it touched.
    let rock = Projectile {
        on_contact: OnContact::Stop,
        radius: 0.1,
        ..Projectile::default()
    };
    let stone = shoot(
        &mut scene,
        &rock,
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, -30.0, 0.0),
    );
    let mut hits = Vec::new();
    for _ in 0..3 {
        hits.extend(step3(&mut physics, &mut scene));
    }
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!((hits[0].other, hits[0].outcome), (floor, "resting"));
    assert_eq!(flight(&scene, stone).phase, FlightPhase::Resting);
    let rest = position(&scene, stone);
    assert!(
        (rest.y - 0.1).abs() < 0.01,
        "resting on the floor: {rest:?}"
    );
    step3(&mut physics, &mut scene);
    assert_eq!(position(&scene, stone), rest);

    // Stick: stays in a mover and goes where it goes.
    let mover = scene.spawn((
        Name::new("Target"),
        Transform::from_position(Vec3::new(5.0, 1.0, 0.0)),
        RigidBody::kinematic_position(),
        Collider3D::cuboid(1.0, 1.0, 1.0),
    ));
    let arrow = Projectile {
        on_contact: OnContact::Stick,
        radius: 0.0,
        ..Projectile::default()
    };
    let shaft = shoot(
        &mut scene,
        &arrow,
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(60.0, 0.0, 0.0),
    );
    let mut stuck = Vec::new();
    for _ in 0..6 {
        stuck.extend(step3(&mut physics, &mut scene));
    }
    assert_eq!(stuck.len(), 1);
    assert_eq!((stuck[0].other, stuck[0].outcome), (mover, "stuck"));
    let at = position(&scene, shaft);
    assert!((at.x - 4.5).abs() < 0.01, "in the near face: {at:?}");
    scene.get::<&mut Transform>(mover).unwrap().position.z += 2.0;
    step3(&mut physics, &mut scene);
    step3(&mut physics, &mut scene);
    let moved = position(&scene, shaft);
    assert!(
        (moved - (at + Vec3::new(0.0, 0.0, 2.0))).length() < 0.01,
        "{moved:?}"
    );
    // What it's stuck in goes away: so does it.
    let _ = scene.despawn(mover);
    step3(&mut physics, &mut scene);
    assert!(!flight(&scene, shaft).live());

    // Bounce: off the floor, keeping some of its speed, then out of
    // bounces.
    let ball = Projectile {
        bounces: 1,
        restitution: 0.5,
        radius: 0.1,
        align: false,
        ..Projectile::bouncy(0.0, 0.1)
    };
    let bouncer = shoot(
        &mut scene,
        &ball,
        Vec3::new(0.0, 0.5, 3.0),
        Vec3::new(0.0, -20.0, 0.0),
    );
    let mut seen = Vec::new();
    for _ in 0..200 {
        seen.extend(step3(&mut physics, &mut scene));
        if !flight(&scene, bouncer).live() {
            break;
        }
    }
    let outcomes: Vec<_> = seen.iter().map(|h| (h.other, h.outcome, h.seq)).collect();
    assert_eq!(
        outcomes,
        [(floor, "flying", 1), (floor, "parked", 2)],
        "{seen:?}"
    );
    assert!((seen[0].normal - Vec3::Y).length() < 1e-3);
}

#[test]
fn a_slow_bounce_comes_to_rest() {
    let mut scene = SceneWorld::new();
    let mut physics = PhysicsWorld3D::new();
    scene.spawn((
        Transform::from_position(Vec3::new(0.0, -0.25, 0.0)),
        RigidBody::fixed(),
        Collider3D::cuboid(50.0, 0.5, 50.0),
    ));
    let ball = Projectile {
        bounces: 100,
        ..Projectile::bouncy(0.0, 0.1)
    };
    let shot = shoot(
        &mut scene,
        &ball,
        Vec3::new(0.0, 0.3, 0.0),
        Vec3::new(0.0, -0.5, 0.0),
    );
    for _ in 0..90 {
        step3(&mut physics, &mut scene);
    }
    assert_eq!(flight(&scene, shot).phase, FlightPhase::Resting);
}

#[test]
fn shots_push_dynamic_bodies_and_leave_their_shooter_alone() {
    let mut scene = SceneWorld::new();
    let mut physics = PhysicsWorld3D::with_gravity(Vec3::ZERO);
    let shooter = scene.spawn((
        Name::new("Shooter"),
        Transform::from_position(Vec3::ZERO),
        RigidBody::fixed(),
        Collider3D::ball(0.5),
    ));
    let crate_ = scene.spawn((
        Name::new("Crate"),
        Transform::from_position(Vec3::new(4.0, 0.0, 0.0)),
        RigidBody::dynamic(),
        Collider3D::cuboid(0.5, 0.5, 0.5),
    ));
    let push = Projectile {
        push: 5.0,
        ..Projectile::bullet(100.0)
    };
    fire(
        &mut scene,
        "shot.prefab",
        &push,
        FireRequest {
            position: Vec3::ZERO, // inside the shooter
            velocity: Some(Vec3::new(100.0, 0.0, 0.0)),
            owner: Some(shooter),
            ..FireRequest::default()
        },
    )
    .unwrap();
    let mut hits = Vec::new();
    for _ in 0..5 {
        hits.extend(step3(&mut physics, &mut scene));
    }
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!((hits[0].other, hits[0].owner), (crate_, Some(shooter)));
    for _ in 0..10 {
        step3(&mut physics, &mut scene);
    }
    assert!(position(&scene, crate_).x > 4.05, "pushed along");
}

#[test]
fn layers_decide_what_a_shot_touches() {
    let mut scene = SceneWorld::new();
    let mut physics = PhysicsWorld3D::new();
    scene.spawn((PhysicsSettings {
        layers: vec!["Glass".into(), "Shots".into()],
        ignore: vec![("Glass".into(), "Shots".into())],
        ..PhysicsSettings::default()
    },));
    scene.spawn((
        Transform::from_position(Vec3::new(2.0, 0.0, 0.0)),
        RigidBody::fixed(),
        Collider3D::cuboid(0.05, 2.0, 2.0).on_layer("Glass"),
    ));
    let target = wall(&mut scene, Vec3::new(4.0, 0.0, 0.0));
    let shot = Projectile::bullet(300.0).on_layer("Shots");
    shoot(&mut scene, &shot, Vec3::ZERO, Vec3::new(300.0, 0.0, 0.0));
    let hits = step3(&mut physics, &mut scene);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].other, target, "through the glass");
}

#[test]
fn parked_shots_are_reused_and_bad_prefabs_refused() {
    let mut scene = SceneWorld::new();
    let mut physics = PhysicsWorld3D::new();
    let mut made = 0;
    let bullet = Projectile {
        lifetime: 0.05,
        ..Projectile::default()
    };
    let volley = |scene: &mut SceneWorld, made: &mut i32| {
        let requests: Vec<_> = (0..3)
            .map(|i| FireRequest {
                prefab: "bullet.prefab".into(),
                position: Vec3::new(0.0, f32::from(u8::try_from(i).unwrap()), 0.0),
                direction: Some(Vec3::X),
                ..FireRequest::default()
            })
            .collect();
        fire_projectiles(scene, &requests, |world, _| {
            *made += 1;
            Ok(world.spawn((Transform::default(), bullet.clone())))
        })
        .into_iter()
        .map(Result::unwrap)
        .collect::<Vec<_>>()
    };
    let first = volley(&mut scene, &mut made);
    assert_eq!((made, live_projectiles(&scene, None)), (3, 3));
    // Fired with a direction: at the Projectile's speed.
    assert_eq!(flight(&scene, first[0]).velocity, Vec3::new(20.0, 0.0, 0.0));
    for _ in 0..4 {
        step3(&mut physics, &mut scene);
    }
    assert_eq!(live_projectiles(&scene, None), 0);
    let second = volley(&mut scene, &mut made);
    assert_eq!(made, 3, "reused, not made again");
    let mut a = first.clone();
    let mut b = second.clone();
    a.sort();
    b.sort();
    assert_eq!(a, b);
    let f = flight(&scene, second[0]);
    assert_eq!((f.shots, f.age, f.phase), (2, 0.0, FlightPhase::Flying));
    assert!(!scene.satisfies::<&Hidden>(second[0]), "shown again");
    clear_projectiles(&mut scene, Some("other.prefab"));
    assert_eq!(live_projectiles(&scene, Some("bullet.prefab")), 3);
    clear_projectiles(&mut scene, None);
    assert_eq!(live_projectiles(&scene, None), 0);

    let refused = fire_projectiles(
        &mut scene,
        &[FireRequest {
            prefab: "crate.prefab".into(),
            ..FireRequest::default()
        }],
        |world, _| Ok(world.spawn((Transform::default(),))),
    );
    assert!(refused[0].as_ref().unwrap_err().contains("no Projectile"));
}

#[test]
fn shots_on_sprites_fly_in_the_2d_world() {
    let mut scene = SceneWorld::new();
    let mut physics = PhysicsWorld2D::new();
    let target = scene.spawn((
        Transform::from_position(Vec3::new(5.0, 0.0, 0.0)),
        RigidBody::fixed(),
        Collider2D::cuboid(0.02, 3.0),
    ));
    let shot = fire_projectiles(
        &mut scene,
        &[FireRequest {
            prefab: "laser.prefab".into(),
            position: Vec3::new(0.0, 0.0, 0.0),
            velocity: Some(Vec3::new(900.0, 0.0, 3.0)),
            ..FireRequest::default()
        }],
        |world, _| {
            Ok(world.spawn((
                Transform::default(),
                Sprite2D::default(),
                Projectile::bullet(900.0).named("laser"),
            )))
        },
    )
    .remove(0)
    .unwrap();
    let f = flight(&scene, shot);
    assert!(f.flat && f.velocity.z == 0.0);
    // The 3D world leaves it alone.
    let mut physics3d = PhysicsWorld3D::new();
    assert_eq!(step3(&mut physics3d, &mut scene), NONE);
    assert!(flight(&scene, shot).live());
    let hits = step2(&mut physics, &mut scene);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!((hits[0].other, hits[0].name.as_str()), (target, "laser"));
    assert!(
        (hits[0].normal - Vec3::NEG_X).length() < 1e-3,
        "{:?}",
        hits[0].normal
    );
    // Facing +X along its flight in 2D.
    let r = scene.get::<&Transform>(shot).unwrap().rotation;
    assert!((r * Vec3::X - Vec3::X).length() < 1e-4);
}

#[test]
fn thousands_of_shots_at_once() {
    let mut scene = SceneWorld::new();
    let target = scene.spawn((
        Name::new("Wall"),
        Transform::from_position(Vec3::new(10.0, 0.0, 0.0)),
        RigidBody::fixed(),
        Collider3D::cuboid(0.05, 40.0, 40.0),
    ));
    let mut physics = PhysicsWorld3D::new();
    let settings = Projectile::bullet(300.0).named("pellet");
    let requests: Vec<FireRequest> = (0..3000)
        .map(|i| {
            #[allow(clippy::cast_precision_loss)]
            let (y, z) = ((i / 60) as f32 * 0.5 - 12.0, (i % 60) as f32 * 0.4 - 12.0);
            FireRequest {
                prefab: "pellet".into(),
                position: Vec3::new(0.0, y, z),
                velocity: Some(Vec3::new(300.0, 0.0, 0.0)),
                ..FireRequest::default()
            }
        })
        .collect();
    let fired = fire_projectiles(&mut scene, &requests, |world, _| {
        Ok(world.spawn((Name::new("Pellet"), Transform::default(), settings.clone())))
    });
    assert!(fired.iter().all(Result::is_ok));
    assert_eq!(live_projectiles(&scene, None), 3000);
    let started = std::time::Instant::now();
    let mut hits = Vec::new();
    for _ in 0..3 {
        hits.extend(step3(&mut physics, &mut scene));
    }
    let took = started.elapsed();
    // 5 m a step towards a 10 cm wall 10 m away: every one stops there.
    assert_eq!(hits.len(), 3000);
    assert!(hits.iter().all(|h| h.other == target && h.point.x < 10.0));
    assert_eq!(live_projectiles(&scene, None), 0);
    eprintln!("3000 shots, 3 steps: {took:?}");
}
