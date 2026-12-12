//! Scene-wide physics settings and smooth motion between physics steps.
//!
//! Physics steps at a fixed rate (60 per second by default) while the
//! screen draws at its own (often 144 or 165). Drawing bodies where the
//! last step left them makes them stutter whenever the two rates don't
//! line up. [`MotionSmoothing`] shows them part-way between their last two
//! steps instead, by how far the clock has got towards the next step, the
//! way most engines do ("interpolation"). It costs one step of delay
//! (about 17 ms at 60 Hz) and makes motion as smooth as the screen.
//!
//! The smoothed pose is written into the entity's
//! [`Transform`], so scripts and cameras that
//! follow a body see what's drawn (no jitter between a camera and its
//! target). Before the next step the true pose goes back in, so physics
//! never sees the smoothed one. A script that moves the entity itself in
//! between wins: the body is teleported there, unsmoothed.
//!
//! Smoothed: dynamic [`RigidBody`]s, [`CharacterController`]s (whatever
//! their body) and projectiles in flight, which physics moves once per
//! step. Kinematic and static bodies, [`Remote`]
//! network copies and everything else move when their scripts move them,
//! once per frame, so they're already smooth.

use std::collections::HashMap;

use automata_scene::{Entity, SceneWorld, Transform};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::components::{BodyType, CharacterController, Remote, RigidBody};

/// The slowest physics rate allowed (steps per second).
pub const MIN_RATE: u32 = 10;
/// The fastest physics rate allowed (steps per second).
pub const MAX_RATE: u32 = 240;

/// Component: scene-wide physics settings. One per scene (usually on an
/// entity called "Physics"); without one a scene uses the defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhysicsSettings {
    /// Physics steps per second, from [`MIN_RATE`] to [`MAX_RATE`]
    /// (default 60). 30 is cheaper (phones, many bodies), 120 is steadier
    /// for fast objects and tall stacks. Game speed doesn't change.
    pub rate: u32,
    /// Show bodies and characters part-way between physics steps so they
    /// move as smoothly as the screen draws (default on). Off shows each
    /// step as it is, a little choppier but with no delay.
    pub smooth: bool,
    /// The scene's collision layers after Default (layer 0): up to 15
    /// names. Colliders pick one by name (see [`crate::layers`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<String>,
    /// Pairs of layers that pass through each other (both ways). Every
    /// other pair touches.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ignore: Vec<(String, String)>,
}

impl Default for PhysicsSettings {
    fn default() -> Self {
        Self {
            rate: 60,
            smooth: true,
            layers: Vec::new(),
            ignore: Vec::new(),
        }
    }
}

/// Whether two layer names mean the same layer ("" is Default).
fn same_layer(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        let s = s.trim();
        if s.is_empty() || s.eq_ignore_ascii_case(crate::layers::DEFAULT_LAYER) {
            String::new()
        } else {
            s.to_string()
        }
    };
    norm(a) == norm(b)
}

impl PhysicsSettings {
    /// The rate, clamped to [`MIN_RATE`]..=[`MAX_RATE`].
    #[must_use]
    pub fn clamped_rate(&self) -> u32 {
        self.rate.clamp(MIN_RATE, MAX_RATE)
    }

    /// Seconds per physics step.
    #[must_use]
    pub fn timestep(&self) -> f32 {
        // At most 240: exact in f32.
        #[allow(clippy::cast_precision_loss)]
        let rate = self.clamped_rate() as f32;
        1.0 / rate
    }

    /// The scene's settings: the first entity's with the component.
    #[must_use]
    pub fn find(scene: &SceneWorld) -> Option<Self> {
        scene.query::<&PhysicsSettings>().iter().next().cloned()
    }

    /// The collision layer table these settings describe.
    #[must_use]
    pub fn collision_layers(&self) -> crate::layers::CollisionLayers {
        crate::layers::CollisionLayers::from_names(&self.layers, &self.ignore)
    }

    /// Whether layers `a` and `b` (names; empty is Default) touch.
    #[must_use]
    pub fn layers_touch(&self, a: &str, b: &str) -> bool {
        !self.ignore.iter().any(|(x, y)| {
            (same_layer(x, a) && same_layer(y, b)) || (same_layer(x, b) && same_layer(y, a))
        })
    }

    /// Makes layers `a` and `b` touch or pass through each other.
    pub fn set_layers_touch(&mut self, a: &str, b: &str, touch: bool) {
        self.ignore.retain(|(x, y)| {
            !((same_layer(x, a) && same_layer(y, b)) || (same_layer(x, b) && same_layer(y, a)))
        });
        if !touch {
            self.ignore.push((a.to_string(), b.to_string()));
        }
    }
}

/// A position and rotation (scale isn't simulated).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pose {
    position: Vec3,
    rotation: Quat,
}

impl Pose {
    fn of(t: &Transform) -> Self {
        Self {
            position: t.position,
            rotation: t.rotation,
        }
    }

    fn blend(self, to: Self, alpha: f32) -> Self {
        Self {
            position: self.position.lerp(to.position, alpha),
            rotation: self.rotation.slerp(to.rotation, alpha),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Track {
    /// Before the frame's last step.
    prev: Pose,
    /// After it: the true pose.
    cur: Pose,
    /// What [`MotionSmoothing::show`] last wrote, while it's still there.
    shown: Option<Pose>,
    /// The frame this was last stepped in (stale ones are dropped).
    frame: u64,
}

/// Smooth motion between physics steps (see the [module docs](self)).
///
/// Each frame: [`restore`](Self::restore), then
/// [`before_step`](Self::before_step) before every physics step, then
/// [`after_steps`](Self::after_steps) and [`show`](Self::show) with how far
/// the clock is towards the next step.
#[derive(Debug, Default)]
pub struct MotionSmoothing {
    tracks: HashMap<Entity, Track>,
    frame: u64,
}

impl MotionSmoothing {
    /// A smoother with nothing tracked yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many entities are being smoothed.
    #[must_use]
    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    /// Whether nothing is being smoothed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    /// Forgets everything (smoothing turned off, or a new scene). Call
    /// [`restore`](Self::restore) first to put true poses back.
    pub fn clear(&mut self) {
        self.tracks.clear();
    }

    /// Puts the true poses back before physics runs. Entities whose
    /// transform a script changed since [`show`](Self::show) keep the
    /// script's pose and start again from it, unsmoothed.
    ///
    /// Position and rotation are judged apart: a script that only turns an
    /// entity (facing where it walks, a very common thing to do) is not a
    /// teleport of its position, which would otherwise hand the smoothed,
    /// one-step-old position back to physics every frame and bleed off its
    /// speed.
    pub fn restore(&mut self, scene: &mut SceneWorld) {
        self.tracks.retain(|&entity, track| {
            let Ok(mut t) = scene.get::<&mut Transform>(entity) else {
                return false; // despawned, or lost its transform
            };
            let Some(shown) = track.shown.take() else {
                return true;
            };
            let here = Pose::of(&t);
            if here.position == shown.position {
                t.position = track.cur.position;
            } else {
                // Moved by a script: a teleport. Hold it there until the
                // next step moves it from there.
                track.prev.position = here.position;
                track.cur.position = here.position;
            }
            if here.rotation == shown.rotation {
                t.rotation = track.cur.rotation;
            } else {
                track.prev.rotation = here.rotation;
                track.cur.rotation = here.rotation;
            }
            true
        });
    }

    /// Remembers where every smoothed entity is before a physics step.
    pub fn before_step(&mut self, scene: &SceneWorld) {
        self.frame += 1;
        let frame = self.frame;
        let mut remember = |entity: Entity, t: &Transform| {
            let pose = Pose::of(t);
            self.tracks
                .entry(entity)
                .and_modify(|track| {
                    track.prev = pose;
                    track.frame = frame;
                })
                .or_insert(Track {
                    prev: pose,
                    cur: pose,
                    shown: None,
                    frame,
                });
        };
        for (entity, (t, body)) in &mut scene
            .query::<(Entity, (&Transform, &RigidBody))>()
            .without::<&Remote>()
        {
            if body.enabled && body.body_type == BodyType::Dynamic {
                remember(entity, t);
            }
        }
        for (entity, t) in &mut scene
            .query::<(Entity, &Transform)>()
            .with::<&CharacterController>()
            .without::<&Remote>()
        {
            remember(entity, t);
        }
        // Shots move once per step too (and stuck ones with what they're in).
        for (entity, (t, flight)) in
            &mut scene.query::<(Entity, (&Transform, &crate::projectile::ProjectileFlight))>()
        {
            if matches!(
                flight.phase,
                crate::projectile::FlightPhase::Flying
                    | crate::projectile::FlightPhase::Stuck { .. }
            ) {
                remember(entity, t);
            }
        }
    }

    /// Records the true poses after the frame's steps (if any ran). Entities
    /// no longer smoothed (disabled, made kinematic, despawned) are dropped.
    pub fn after_steps(&mut self, scene: &SceneWorld, stepped: bool) {
        if !stepped {
            return;
        }
        let frame = self.frame;
        self.tracks.retain(|&entity, track| {
            if track.frame != frame {
                return false;
            }
            match scene.get::<&Transform>(entity) {
                Ok(t) => {
                    track.cur = Pose::of(&t);
                    true
                }
                Err(_) => false,
            }
        });
    }

    /// Shows every smoothed entity `alpha` of the way (0 to 1) from its
    /// pose before the last step to its true pose.
    pub fn show(&mut self, scene: &mut SceneWorld, alpha: f32) {
        let alpha = alpha.clamp(0.0, 1.0);
        for (&entity, track) in &mut self.tracks {
            let Ok(mut t) = scene.get::<&mut Transform>(entity) else {
                continue;
            };
            let pose = track.prev.blend(track.cur, alpha);
            t.position = pose.position;
            t.rotation = pose.rotation;
            // Read back what was stored, so the comparison in `restore`
            // is exact.
            track.shown = Some(Pose::of(&t));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::Collider3D;

    fn at(x: f32) -> Transform {
        Transform::from_position(Vec3::new(x, 0.0, 0.0))
    }

    fn x(scene: &SceneWorld, e: Entity) -> f32 {
        scene.get::<&Transform>(e).unwrap().position.x
    }

    /// Moves the dynamic body the way a physics step would.
    fn step(scene: &mut SceneWorld, smooth: &mut MotionSmoothing, e: Entity, dx: f32) {
        smooth.before_step(scene);
        scene.get::<&mut Transform>(e).unwrap().position.x += dx;
    }

    #[test]
    fn settings_default_to_sixty_smooth_steps_and_clamp_the_rate() {
        let s = PhysicsSettings::default();
        assert_eq!((s.rate, s.smooth), (60, true));
        assert!((s.timestep() - 1.0 / 60.0).abs() < 1e-9);
        let fast = PhysicsSettings {
            rate: 10_000,
            ..s.clone()
        };
        assert_eq!(fast.clamped_rate(), MAX_RATE);
        let stopped = PhysicsSettings { rate: 0, ..s };
        assert_eq!(stopped.clamped_rate(), MIN_RATE);

        let mut scene = SceneWorld::new();
        assert_eq!(PhysicsSettings::find(&scene), None);
        scene.spawn((PhysicsSettings {
            rate: 30,
            smooth: false,
            ..Default::default()
        },));
        assert_eq!(PhysicsSettings::find(&scene).unwrap().rate, 30);
        let back: PhysicsSettings = ron::from_str("(rate: 120)").unwrap();
        assert!(back.smooth, "missing fields take their defaults");
    }

    #[test]
    fn bodies_show_between_steps_and_physics_sees_the_true_pose() {
        let mut scene = SceneWorld::new();
        let ball = scene.spawn((at(0.0), RigidBody::dynamic(), Collider3D::ball(0.5)));
        let mut smooth = MotionSmoothing::new();

        smooth.restore(&mut scene);
        step(&mut scene, &mut smooth, ball, 1.0);
        smooth.after_steps(&scene, true);
        smooth.show(&mut scene, 0.25);
        assert!(
            (x(&scene, ball) - 0.25).abs() < 1e-6,
            "a quarter of the way"
        );

        // A frame without a step moves it on by the clock alone.
        smooth.restore(&mut scene);
        assert!(
            (x(&scene, ball) - 1.0).abs() < 1e-6,
            "true pose for physics"
        );
        smooth.after_steps(&scene, false);
        smooth.show(&mut scene, 0.75);
        assert!((x(&scene, ball) - 0.75).abs() < 1e-6);

        // Two steps in one frame blend over the last one only.
        smooth.restore(&mut scene);
        step(&mut scene, &mut smooth, ball, 1.0);
        step(&mut scene, &mut smooth, ball, 1.0);
        smooth.after_steps(&scene, true);
        smooth.show(&mut scene, 0.5);
        assert!((x(&scene, ball) - 2.5).abs() < 1e-6);
    }

    #[test]
    fn a_script_move_between_frames_is_a_teleport() {
        let mut scene = SceneWorld::new();
        let ball = scene.spawn((at(0.0), RigidBody::dynamic()));
        let mut smooth = MotionSmoothing::new();
        step(&mut scene, &mut smooth, ball, 1.0);
        smooth.after_steps(&scene, true);
        smooth.show(&mut scene, 0.5);

        scene.get::<&mut Transform>(ball).unwrap().position.x = 10.0;
        smooth.restore(&mut scene);
        assert!((x(&scene, ball) - 10.0).abs() < 1e-6, "the script wins");
        smooth.after_steps(&scene, false);
        smooth.show(&mut scene, 0.5);
        assert!(
            (x(&scene, ball) - 10.0).abs() < 1e-6,
            "no sliding back towards the old pose"
        );
    }

    #[test]
    fn turning_an_entity_every_frame_costs_it_no_speed() {
        // A character script that faces where it walks writes the rotation
        // every frame. That must not look like a teleport of its position:
        // handing the smoothed (one step old) position back to physics each
        // frame bled off the walk, so characters crawled in Oberon's Play
        // while their scripts asked for full speed.
        let mut scene = SceneWorld::new();
        let hero = scene.spawn((at(0.0), CharacterController::default()));
        let mut smooth = MotionSmoothing::new();
        let mut turn = 0.0_f32;
        for frame in 1..=10 {
            smooth.restore(&mut scene);
            step(&mut scene, &mut smooth, hero, 1.0); // one metre a step
            smooth.after_steps(&scene, true);
            smooth.show(&mut scene, 0.5); // half way to the next step
                                          // The script turns it to face where it's going.
            turn += 0.3;
            scene.get::<&mut Transform>(hero).unwrap().rotation = Quat::from_rotation_y(turn);
            assert!(
                (x(&scene, hero) - (frame as f32 - 0.5)).abs() < 1e-5,
                "frame {frame}: walked to {}, not {}",
                x(&scene, hero),
                frame as f32 - 0.5
            );
        }
    }

    #[test]
    fn only_dynamic_bodies_and_characters_are_smoothed() {
        let mut scene = SceneWorld::new();
        let ball = scene.spawn((at(0.0), RigidBody::dynamic()));
        let wall = scene.spawn((at(0.0), RigidBody::fixed()));
        let lift = scene.spawn((at(0.0), RigidBody::kinematic_position()));
        let hero = scene.spawn((at(0.0), CharacterController::default()));
        let walker = scene.spawn((
            at(0.0),
            RigidBody::kinematic_position(),
            CharacterController::default(),
        ));
        let copy = scene.spawn((at(0.0), RigidBody::dynamic(), Remote));
        let mut off = RigidBody::dynamic();
        off.enabled = false;
        let asleep = scene.spawn((at(0.0), off));
        let mut smooth = MotionSmoothing::new();
        smooth.before_step(&scene);
        smooth.after_steps(&scene, true);
        let mut tracked: Vec<_> = smooth.tracks.keys().copied().collect();
        tracked.sort_by_key(|e| e.id());
        assert_eq!(tracked, vec![ball, hero, walker]);
        for e in [wall, lift, copy, asleep] {
            assert!(!smooth.tracks.contains_key(&e));
        }

        // Made kinematic: dropped at the next step.
        scene.get::<&mut RigidBody>(ball).unwrap().body_type = BodyType::KinematicPosition;
        smooth.before_step(&scene);
        smooth.after_steps(&scene, true);
        assert_eq!(smooth.len(), 2);
        // Despawned: dropped.
        scene.despawn(hero).unwrap();
        scene.despawn(walker).unwrap();
        smooth.show(&mut scene, 0.5);
        smooth.restore(&mut scene);
        assert!(smooth.is_empty());
    }
}
