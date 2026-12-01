//! The cross-platform determinism check (H3a).
//!
//! [`run`] builds a fixed scene that touches most of the physics (a box
//! pyramid, rolling balls and capsules, a hinged chain, a driven kart,
//! crates bobbing on wavy water, a Force Zone, a walking character, and a
//! 2D pile with a hinge and a top-down car), drives it with inputs that
//! depend only on the step number, spawns and despawns bodies part-way
//! through, and returns the worlds' combined fingerprint. CI runs it on
//! Linux, Windows, macOS (Intel and Apple Silicon), Android and the web
//! (`python -c "import automata; print(automata.determinism_check())"`)
//! and fails unless every platform prints the same hash, the one in
//! `tests/determinism/expected.txt`.

use automata_renderer::Water;
use automata_scene::{Entity, Name, SceneWorld, Transform};
use glam::{Quat, Vec3};

use crate::components::{
    CharacterController, CharacterVelocity, Collider2D, Collider3D, RigidBody,
};
use crate::vehicle::Vehicle;
use crate::world_state::world_hash;
use crate::{ForceZone, Joint, PhysicsWorld2D, PhysicsWorld3D};

/// The step length the check runs at.
pub const DT: f32 = 1.0 / 60.0;

/// The steps CI runs (ten seconds of game).
pub const DEFAULT_STEPS: u32 = 600;

/// What [`run`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckResult {
    /// The worlds' combined fingerprint after the last step.
    pub hash: u64,
    /// Steps run.
    pub steps: u32,
    /// Bodies in both worlds at the end.
    pub bodies: usize,
}

/// The check's scene and worlds, stepped one step at a time (tests use
/// this to save and restore part-way).
pub struct CheckRun {
    /// The scene.
    pub scene: SceneWorld,
    /// The 3D world.
    pub world3d: PhysicsWorld3D,
    /// The 2D world.
    pub world2d: PhysicsWorld2D,
    step: u32,
    kart: Entity,
    car: Entity,
    hero: Entity,
    doomed: Vec<Entity>,
    throws: Vec<(Entity, Vec3)>,
    throw2d: (Entity, Vec3),
}

impl Default for CheckRun {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for CheckRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CheckRun")
            .field("step", &self.step)
            .finish_non_exhaustive()
    }
}

/// A whole number as a float, exactly (all the check's are small).
#[allow(clippy::cast_precision_loss)]
fn float(n: u32) -> f32 {
    n as f32
}

impl CheckRun {
    /// The scene, before any step.
    #[must_use]
    pub fn new() -> Self {
        let mut scene = SceneWorld::new();
        let throws = build_3d(&mut scene);
        let kart = scene.spawn((
            Name::new("Kart"),
            Transform::from_position(Vec3::new(-12.0, 0.8, 8.0)),
            RigidBody::dynamic(),
            Collider3D::cuboid(1.2, 0.3, 1.8),
            Vehicle {
                controls: false,
                ..Vehicle::four_wheels(1.2, 1.6, 0.2, 0.3)
            },
        ));
        let hero = scene.spawn((
            Name::new("Hero"),
            Transform::from_position(Vec3::new(10.0, 1.0, -10.0)),
            RigidBody::kinematic_position(),
            Collider3D::capsule(0.4, 0.3),
            CharacterController::new().snap_to_ground(0.2),
            CharacterVelocity::new(Vec3::ZERO),
        ));
        let throw2d = build_2d(&mut scene);
        let car = scene.spawn((
            Name::new("Car"),
            Transform::from_xy(-30.0, 2.0),
            RigidBody::dynamic().gravity_scale(0.0),
            Collider2D::cuboid(1.0, 2.0),
            Vehicle {
                controls: false,
                ..Vehicle::new()
            },
        ));
        Self {
            scene,
            world3d: PhysicsWorld3D::new(),
            world2d: PhysicsWorld2D::new(),
            step: 0,
            kart,
            car,
            hero,
            doomed: Vec::new(),
            throws,
            throw2d,
        }
    }

    /// Steps taken.
    #[must_use]
    pub fn steps(&self) -> u32 {
        self.step
    }

    /// The worlds' combined fingerprint now.
    #[must_use]
    pub fn hash(&self) -> u64 {
        world_hash(&self.world3d, &self.world2d)
    }

    /// One step: this step's inputs, a sync, the characters, the step.
    pub fn step(&mut self) {
        self.inputs();
        for world in [0, 1] {
            if world == 0 {
                self.world3d.sync_from_scene(&mut self.scene);
                self.world3d.move_characters(&mut self.scene, DT);
                self.world3d.step(&mut self.scene, DT);
            } else {
                self.world2d.sync_from_scene(&mut self.scene);
                self.world2d.move_characters(&mut self.scene, DT);
                self.world2d.step(&mut self.scene, DT);
            }
        }
        self.step += 1;
    }

    /// The inputs for the coming step: a function of the step number only.
    fn inputs(&mut self) {
        // The physics step number: a restore rewinds the inputs too.
        let n = u32::try_from(self.world3d.steps()).unwrap_or(u32::MAX);
        // Throws, once the bodies exist (after the first sync).
        if n == 1 {
            for &(e, impulse) in &self.throws {
                self.world3d.apply_impulse(e, impulse);
            }
            self.world2d.apply_impulse(self.throw2d.0, self.throw2d.1);
        }
        // The kart: full throttle, weaving every second; brakes at 7 s.
        if let Ok(mut v) = self.scene.get::<&mut Vehicle>(self.kart) {
            v.throttle = if n < 420 { 1.0 } else { 0.0 };
            v.brake = if n < 420 { 0.0 } else { 1.0 };
            v.steer = if (n / 60) % 2 == 0 { 0.6 } else { -0.6 };
        }
        if let Ok(mut v) = self.scene.get::<&mut Vehicle>(self.car) {
            v.throttle = 0.8;
            v.steer = if (n / 45) % 2 == 0 { 0.5 } else { -0.3 };
        }
        // The hero walks a square, jumping every two seconds.
        if let Ok(mut v) = self.scene.get::<&mut CharacterVelocity>(self.hero) {
            let side = [Vec3::X, Vec3::Z, -Vec3::X, -Vec3::Z][((n / 50) % 4) as usize];
            let fall = if n % 120 == 0 {
                6.0
            } else {
                v.velocity.y - 9.81 * DT
            };
            v.velocity = side * 3.0 + Vec3::Y * fall.max(-20.0);
        }
        // New bodies part-way (new handles), some gone later (reused ones).
        if n == 150 {
            for i in 0..6 {
                let e = self.scene.spawn((
                    Transform::from_position(Vec3::new(float(i) * 0.7 - 2.0, 9.0, 3.0)),
                    RigidBody::dynamic(),
                    Collider3D::ball(0.3),
                ));
                self.doomed.push(e);
            }
        }
        if n == 300 {
            for e in self.doomed.drain(..).step_by(2) {
                let _ = self.scene.despawn(e);
            }
        }
        if n == 330 {
            for i in 0..3 {
                self.scene.spawn((
                    Transform::from_position(Vec3::new(float(i) - 1.0, 7.0, -3.0)),
                    RigidBody::dynamic(),
                    Collider3D::cuboid(0.5, 0.5, 0.5),
                ));
            }
        }
        if n == 200 {
            self.world3d
                .apply_impulse(self.doomed[0], Vec3::new(2.0, 1.0, -1.0));
        }
    }
}

/// The 3D part: ground, a pyramid, balls, a chain, water, a zone.
/// Returns the bodies to throw (and how hard) once they exist.
fn build_3d(scene: &mut SceneWorld) -> Vec<(Entity, Vec3)> {
    let mut throws = Vec::new();
    scene.spawn((
        Transform::from_position(Vec3::new(0.0, -0.5, 0.0)),
        Collider3D::cuboid(300.0, 1.0, 300.0),
    ));
    // A ramp, turned.
    scene.spawn((
        Transform {
            position: Vec3::new(6.0, 0.5, 6.0),
            rotation: Quat::from_rotation_z(0.3) * Quat::from_rotation_y(0.4),
            ..Transform::default()
        },
        Collider3D::cuboid(6.0, 0.4, 3.0),
    ));
    // A pyramid of crates: 5 + 4 + 3 + 2 + 1.
    for row in 0..5u32 {
        for i in 0..(5 - row) {
            scene.spawn((
                Transform::from_position(Vec3::new(
                    float(i) * 1.02 - 2.0 + float(row) * 0.51,
                    0.5 + float(row) * 1.0,
                    0.0,
                )),
                RigidBody::dynamic(),
                Collider3D::cuboid(1.0, 1.0, 1.0),
            ));
        }
    }
    // Balls and capsules thrown at it.
    for i in 0..4u32 {
        let collider = if i % 2 == 0 {
            Collider3D::ball(0.4)
        } else {
            Collider3D::capsule(0.3, 0.25)
        };
        let e = scene.spawn((
            Transform::from_position(Vec3::new(8.0 + float(i), 1.0 + float(i) * 0.6, -0.5)),
            RigidBody::dynamic(),
            collider,
        ));
        throws.push((e, Vec3::new(-6.0, 1.0, 0.3 * float(i))));
    }
    // A chain of hinged links hanging from a post, kicked sideways.
    scene.spawn((
        Name::new("Post"),
        Transform::from_position(Vec3::new(-6.0, 8.0, -6.0)),
    ));
    let mut parent = "Post".to_string();
    for i in 0..6u32 {
        let name = format!("Link{i}");
        let link = scene.spawn((
            Name::new(name.clone()),
            Transform::from_position(Vec3::new(-6.0 + float(i + 1) * 0.8, 8.0, -6.0)),
            RigidBody::dynamic(),
            Collider3D::cuboid(0.7, 0.2, 0.2),
            Joint::ball()
                .connected_to(parent.as_str())
                .anchor(Vec3::new(-0.4, 0.0, 0.0)),
        ));
        if i == 5 {
            throws.push((link, Vec3::new(4.0, 0.0, 2.0)));
        }
        parent = name;
    }
    // A wavy pool with crates bobbing in it (waves: sin, cos, time).
    scene.spawn((
        Transform::from_position(Vec3::new(20.0, 0.6, 20.0)),
        Water {
            size: [16.0, 16.0],
            wave_height: 0.3,
            wave_length: 4.0,
            ..Water::default()
        },
    ));
    for i in 0..4u32 {
        scene.spawn((
            Transform::from_position(Vec3::new(17.0 + float(i) * 2.0, 2.0 + float(i), 20.0)),
            RigidBody::dynamic(),
            Collider3D::cuboid(0.8, 0.8, 0.8).density(0.6),
        ));
    }
    // A Force Zone blowing balls along.
    scene.spawn((
        Transform::from_position(Vec3::new(0.0, 1.0, -12.0)),
        Collider3D::cuboid(6.0, 3.0, 6.0).sensor(true),
        ForceZone::directional(Vec3::new(1.0, 0.2, 0.0), 6.0),
    ));
    for i in 0..3u32 {
        scene.spawn((
            Transform::from_position(Vec3::new(-2.0 + float(i), 0.4, -12.0 + float(i) * 0.5)),
            RigidBody::dynamic(),
            Collider3D::ball(0.4),
        ));
    }
    throws
}

/// The 2D part (far from the 3D one; separate worlds anyway). Returns
/// the ball to throw and how hard.
fn build_2d(scene: &mut SceneWorld) -> (Entity, Vec3) {
    scene.spawn((
        Transform::from_xy(0.0, -0.5),
        RigidBody::fixed(),
        Collider2D::cuboid(60.0, 1.0),
    ));
    for row in 0..4u32 {
        for i in 0..(4 - row) {
            scene.spawn((
                Transform::from_xy(float(i) * 1.02 - 1.5 + float(row) * 0.51, 0.5 + float(row)),
                RigidBody::dynamic(),
                Collider2D::cuboid(1.0, 1.0),
            ));
        }
    }
    let ball = scene.spawn((
        Transform::from_xy(8.0, 1.0),
        RigidBody::dynamic(),
        Collider2D::ball(0.5),
    ));
    scene.spawn((Name::new("Pin2D"), Transform::from_xy(10.0, 6.0)));
    scene.spawn((
        Transform::from_xy(12.0, 6.0),
        RigidBody::dynamic(),
        Collider2D::ball(0.3),
        Joint::hinge(Vec3::Z)
            .connected_to("Pin2D")
            .anchor(Vec3::new(-2.0, 0.0, 0.0)),
    ));
    (ball, Vec3::new(-8.0, 2.0, 0.0))
}

/// Runs the check for `steps` steps (see the module docs).
#[must_use]
pub fn run(steps: u32) -> CheckResult {
    let mut check = CheckRun::new();
    for _ in 0..steps {
        check.step();
    }
    CheckResult {
        hash: check.hash(),
        steps,
        bodies: check.world3d.body_count() + check.world2d.body_count(),
    }
}
