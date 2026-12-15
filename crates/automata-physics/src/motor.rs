//! [`CharacterMotor`]: how a player character walks and jumps, done by the
//! engine.
//!
//! A [`CharacterController`](crate::CharacterController) moves a character
//! by the [`CharacterVelocity`] it's given and resolves the collisions; the
//! motor decides that velocity. Game code only says what the player wants
//! ([`CharacterMotor::move_towards`], [`CharacterMotor::jump`]); every
//! physics step the motor eases the walk up to speed and back down, keeps
//! diagonals no faster than straight lines, applies gravity, presses the
//! character onto the ground so it follows slopes down, jumps for a moment
//! after it walks off a ledge (coyote time) and for a press that comes just
//! before it lands (a jump buffer), lets Force Zones push it and jump pads
//! launch it, and (in 3D) turns it to face where it walks.
//!
//! It runs inside the fixed physics step, so it moves the same at any frame
//! rate, in Oberon's Play, `run_scene`, exported games and the browser.

use glam::{Quat, Vec2, Vec3};

use crate::components::CharacterVelocity;

/// The speed a standing character is pressed onto the ground with, so it
/// follows slopes down instead of running off them.
pub const GROUND_PRESS: f32 = -2.0;

/// How quickly a Force Zone's sideways push fades once it stops (per
/// second) on the ground: friction.
const ZONE_FADE_GROUND: f32 = 4.0;
/// ... and in the air.
const ZONE_FADE_AIR: f32 = 1.0;

/// "Never": a timer that has run out.
const NEVER: f32 = f32::MAX;

/// Component: walks and jumps a character, as a player character moves.
///
/// Needs a [`CharacterController`](crate::CharacterController) on the same
/// entity: the motor sets its [`CharacterVelocity`] every physics step
/// (whatever else sets it is overwritten). The fields are its settings,
/// saved with the scene; what it's been asked to do and how it's moving
/// aren't.
///
/// ```rust
/// # use automata_physics::motor::CharacterMotor;
/// let mut motor = CharacterMotor::default();
/// motor.speed = 6.0;
/// motor.move_towards(1.0, 0.0); // walk right (+x) until told otherwise
/// motor.jump(); // jump as soon as it can
/// ```
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CharacterMotor {
    /// Top walking speed (metres a second).
    pub speed: f32,
    /// How quickly it gets up to speed (metres a second, per second);
    /// higher is snappier.
    pub acceleration: f32,
    /// How quickly it stops when it's no longer asked to walk.
    pub deceleration: f32,
    /// How much of that steering it keeps in the air (0 to 1).
    pub air_control: f32,
    /// How quickly it turns to face where it walks (0: never; 3D only).
    pub turn_speed: f32,
    /// Take-off speed of a jump (metres a second, upwards).
    pub jump_speed: f32,
    /// How quickly it falls (metres a second, per second).
    pub gravity: f32,
    /// The fastest it falls.
    pub max_fall_speed: f32,
    /// Seconds after walking off a ledge it can still jump.
    pub coyote_time: f32,
    /// Seconds a jump asked for just before landing still counts.
    pub jump_buffer: f32,
    /// What it's been asked to do and how it moves (not saved).
    #[serde(skip)]
    state: MotorState,
}

/// What a motor has been asked to do and how it's moving.
#[derive(Debug, Clone, Copy, PartialEq)]
struct MotorState {
    /// Where it's asked to walk: x along +X, y along +Z (as asked; a step
    /// shortens it to 1).
    wish: Vec2,
    /// Its own velocity: the walk, a Force Zone's drift and the vertical.
    walk: Vec2,
    drift: Vec3,
    vertical: f32,
    /// Seconds since a jump was asked for ([`NEVER`]: not since the last).
    jump_wait: f32,
    /// Seconds since it last stood on something.
    air_time: f32,
    /// Standing (on something and not going up) at its last step.
    grounded: bool,
    /// The way it faces (radians about +Y; forward is -Z), once known.
    yaw: Option<f32>,
}

impl Default for MotorState {
    fn default() -> Self {
        Self {
            wish: Vec2::ZERO,
            walk: Vec2::ZERO,
            drift: Vec3::ZERO,
            vertical: 0.0,
            jump_wait: NEVER,
            // Not known to have stood yet: no coyote jump in mid-air.
            air_time: NEVER,
            grounded: false,
            yaw: None,
        }
    }
}

impl Default for CharacterMotor {
    /// The `3d` new-project player's feel.
    fn default() -> Self {
        Self {
            speed: 5.0,
            acceleration: 40.0,
            deceleration: 60.0,
            air_control: 0.4,
            turn_speed: 14.0,
            jump_speed: 7.0,
            gravity: 20.0,
            max_fall_speed: 50.0,
            coyote_time: 0.1,
            jump_buffer: 0.12,
            state: MotorState::default(),
        }
    }
}

/// What the physics world tells a motor at a step.
#[derive(Debug, Clone, Copy, Default)]
pub struct MotorContact {
    /// The character stood on something after its last move.
    pub grounded: bool,
    /// The Force Zones' push on it (m/s²).
    pub push: Vec3,
    /// A jump pad's launch velocity, new since its last step.
    pub launch: Option<Vec3>,
    /// A side-on (2D) character: it walks along X only and doesn't turn.
    pub two_d: bool,
}

impl CharacterMotor {
    /// The `2d` new-project player's feel: quicker, higher jumps, harder
    /// falls (a side-on platformer).
    #[must_use]
    pub fn platformer() -> Self {
        Self {
            speed: 6.0,
            acceleration: 60.0,
            deceleration: 80.0,
            air_control: 0.6,
            turn_speed: 0.0,
            jump_speed: 11.0,
            gravity: 28.0,
            ..Self::default()
        }
    }

    /// Asks it to walk along `x` (+X) and `z` (+Z; forward is -Z), each -1
    /// to 1, until asked otherwise: `move_towards(0.0, 0.0)` stops it.
    /// Longer than 1 is shortened to 1, so diagonals aren't faster. A
    /// side-on character uses `x` only.
    pub fn move_towards(&mut self, x: f32, z: f32) {
        self.state.wish = Vec2::new(finite(x), finite(z));
    }

    /// Where it's asked to walk (`x`, `z`).
    #[must_use]
    pub fn wish(&self) -> (f32, f32) {
        (self.state.wish.x, self.state.wish.y)
    }

    /// Asks it to jump: at once when it stands (or just walked off a
    /// ledge), else as soon as it lands within
    /// [`jump_buffer`](Self::jump_buffer) seconds.
    pub fn jump(&mut self) {
        self.state.jump_wait = 0.0;
    }

    /// Its velocity at its last step (metres a second).
    #[must_use]
    pub fn velocity(&self) -> Vec3 {
        let s = &self.state;
        Vec3::new(s.walk.x, s.vertical, s.walk.y) + s.drift
    }

    /// Sets its velocity (knockback, a dash, a respawn's stop): it goes on
    /// from there, easing back to walking.
    pub fn set_velocity(&mut self, velocity: Vec3) {
        let v = Vec3::new(finite(velocity.x), finite(velocity.y), finite(velocity.z));
        self.state.walk = Vec2::new(v.x, v.z);
        self.state.drift = Vec3::ZERO;
        self.state.vertical = v.y;
    }

    /// Whether it stood on something (and wasn't going up) at its last
    /// step.
    #[must_use]
    pub fn grounded(&self) -> bool {
        self.state.grounded
    }

    /// Forgets what it was asked and how it moved (a level restart).
    pub fn reset(&mut self) {
        self.state = MotorState::default();
    }

    /// The settings' names, as scenes and scripts call them.
    pub const SETTINGS: [&'static str; 10] = [
        "speed",
        "acceleration",
        "deceleration",
        "air_control",
        "turn_speed",
        "jump_speed",
        "gravity",
        "max_fall_speed",
        "coyote_time",
        "jump_buffer",
    ];

    /// The setting called `name` (one of [`SETTINGS`](Self::SETTINGS)).
    #[must_use]
    pub fn setting(&self, name: &str) -> Option<f32> {
        Some(match name {
            "speed" => self.speed,
            "acceleration" => self.acceleration,
            "deceleration" => self.deceleration,
            "air_control" => self.air_control,
            "turn_speed" => self.turn_speed,
            "jump_speed" => self.jump_speed,
            "gravity" => self.gravity,
            "max_fall_speed" => self.max_fall_speed,
            "coyote_time" => self.coyote_time,
            "jump_buffer" => self.jump_buffer,
            _ => return None,
        })
    }

    /// Sets the setting called `name`: negatives become 0 and
    /// `air_control` stays within 0 to 1. False (and nothing changes) for
    /// an unknown name or a value that isn't a number.
    pub fn set_setting(&mut self, name: &str, value: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        let top = if name == "air_control" { 1.0 } else { f32::MAX };
        match self.setting_mut(name) {
            Some(slot) => {
                *slot = value.clamp(0.0, top);
                true
            }
            None => false,
        }
    }

    fn setting_mut(&mut self, name: &str) -> Option<&mut f32> {
        Some(match name {
            "speed" => &mut self.speed,
            "acceleration" => &mut self.acceleration,
            "deceleration" => &mut self.deceleration,
            "air_control" => &mut self.air_control,
            "turn_speed" => &mut self.turn_speed,
            "jump_speed" => &mut self.jump_speed,
            "gravity" => &mut self.gravity,
            "max_fall_speed" => &mut self.max_fall_speed,
            "coyote_time" => &mut self.coyote_time,
            "jump_buffer" => &mut self.jump_buffer,
            _ => return None,
        })
    }

    /// Its settings alone, as a scene saves it (at rest, asked nothing).
    #[must_use]
    pub fn settings(&self) -> Self {
        let mut out = self.clone();
        out.reset();
        out
    }

    /// Its settings set from `other`, keeping what it's doing.
    pub fn set_settings(&mut self, other: &Self) {
        let state = self.state;
        *self = other.clone();
        self.state = state;
    }

    /// One physics step of `dt` seconds: the velocity to move the character
    /// by, given what the world says about it.
    pub fn step(&mut self, dt: f32, contact: MotorContact) -> Vec3 {
        let s = &mut self.state;
        let wish = if contact.two_d {
            Vec2::new(s.wish.x.clamp(-1.0, 1.0), 0.0)
        } else if s.wish.length_squared() > 1.0 {
            s.wish.normalize()
        } else {
            s.wish
        };
        let on_ground = contact.grounded && s.vertical <= 0.0;

        // Walk: ease towards where it's asked to go, with less grip in the
        // air.
        let steer = if on_ground {
            1.0
        } else {
            self.air_control.clamp(0.0, 1.0)
        };
        let rate = if wish == Vec2::ZERO {
            self.deceleration
        } else {
            self.acceleration
        };
        s.walk = approach(s.walk, wish * self.speed, rate.max(0.0) * steer * dt);

        // Force Zones: a sideways push builds a drift that fades out of
        // them (faster on the ground); pushing up or down lifts.
        let fade = if on_ground {
            ZONE_FADE_GROUND
        } else {
            ZONE_FADE_AIR
        };
        let push = Vec3::new(contact.push.x, 0.0, contact.push.z);
        s.drift = (s.drift + push * dt) * (1.0 - (fade * dt).min(1.0));
        let lift = contact.push.y * dt;

        // Jump: a request counts for a moment before landing (the buffer)
        // and just after leaving a ledge (coyote time).
        s.air_time = if on_ground {
            0.0
        } else {
            (s.air_time + dt).min(NEVER)
        };
        if on_ground && lift <= 0.0 {
            s.vertical = GROUND_PRESS;
        } else {
            s.vertical = (s.vertical + lift - self.gravity * dt).max(-self.max_fall_speed.abs());
        }
        if s.jump_wait <= self.jump_buffer && s.air_time <= self.coyote_time {
            s.vertical = self.jump_speed;
            s.jump_wait = NEVER; // one jump per request
            s.air_time = NEVER;
        } else if s.jump_wait < NEVER {
            s.jump_wait += dt;
        }

        // A jump pad tops the velocity up along its launch, once.
        if let Some(launch) = contact.launch {
            let v =
                crate::zones::launched(Vec3::new(s.walk.x, s.vertical, s.walk.y) + s.drift, launch);
            s.drift = Vec3::new(v.x - s.walk.x, 0.0, v.z - s.walk.y);
            s.vertical = v.y;
            s.air_time = NEVER;
        }

        if contact.two_d {
            s.walk.y = 0.0;
            s.drift.z = 0.0;
        }
        s.grounded = on_ground && s.vertical <= 0.0;
        self.velocity()
    }

    /// The rotation to face where it walks after a step of `dt` seconds,
    /// given its rotation now, or `None` when it doesn't turn (no
    /// [`turn_speed`](Self::turn_speed), not walking, or side-on).
    pub fn face(&mut self, dt: f32, rotation: Quat, two_d: bool) -> Option<Quat> {
        let s = &mut self.state;
        let yaw = *s
            .yaw
            .get_or_insert_with(|| rotation.to_euler(glam::EulerRot::YXZ).0);
        if two_d || self.turn_speed <= 0.0 || s.wish == Vec2::ZERO {
            return None;
        }
        // Forward is -Z: facing +X is a quarter turn clockwise.
        let goal = (-s.wish.x).atan2(-s.wish.y);
        let turn = (goal - yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;
        let yaw = yaw + turn * (self.turn_speed * dt).min(1.0);
        s.yaw = Some(yaw);
        Some(Quat::from_rotation_y(yaw))
    }
}

/// `v` moved towards `target` by at most `step`.
fn approach(v: Vec2, target: Vec2, step: f32) -> Vec2 {
    let gap = target - v;
    let length = gap.length();
    if length <= step {
        target
    } else {
        v + gap / length * step
    }
}

/// `v`, or 0 when it isn't a number.
fn finite(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

/// A script's requests to a [`CharacterMotor`] in one frame
/// (`entity.motor.move(x, z)`, `jump()`, `velocity = ...`, `speed = ...`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MotorEdit {
    /// Where to walk from now on (`x`, `z`).
    pub wish: Option<[f32; 2]>,
    /// Jump (now, or on landing).
    pub jump: bool,
    /// A new velocity to go on from.
    pub velocity: Option<Vec3>,
    /// New settings, by name (see [`CharacterMotor::SETTINGS`]).
    pub settings: Vec<(String, f32)>,
}

impl MotorEdit {
    /// Whether it asks for nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Hands the requests to `motor`: settings first, then the velocity,
    /// the walk and the jump. Unknown settings are left out.
    pub fn apply(&self, motor: &mut CharacterMotor) {
        for (name, value) in &self.settings {
            motor.set_setting(name, *value);
        }
        if let Some(v) = self.velocity {
            motor.set_velocity(v);
        }
        if let Some([x, z]) = self.wish {
            motor.move_towards(x, z);
        }
        if self.jump {
            motor.jump();
        }
    }
}

/// Runs every motor whose character `owns` says this world moves for a
/// step of `dt` seconds: sets its [`CharacterVelocity`] and, when it turns,
/// its rotation. `contact` tells each one what the world knows of it.
pub(crate) fn drive_motors(
    scene: &mut automata_scene::SceneWorld,
    dt: f32,
    owns: impl Fn(hecs::Entity) -> bool,
    contact: impl Fn(hecs::Entity) -> MotorContact,
) {
    let mut velocities = Vec::new();
    for (entity, motor, transform) in &mut scene.query::<(
        hecs::Entity,
        &mut CharacterMotor,
        Option<&mut automata_scene::Transform>,
    )>() {
        if !owns(entity) {
            continue;
        }
        let contact = contact(entity);
        let velocity = motor.step(dt, contact);
        if let Some(t) = transform {
            if let Some(rotation) = motor.face(dt, t.rotation, contact.two_d) {
                t.rotation = rotation;
            }
        }
        velocities.push((entity, velocity));
    }
    for (entity, velocity) in velocities {
        if let Ok(mut v) = scene.get::<&mut CharacterVelocity>(entity) {
            v.velocity = velocity;
            continue;
        }
        let _ = scene.insert_one(entity, CharacterVelocity::new(velocity));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn ground() -> MotorContact {
        MotorContact {
            grounded: true,
            ..MotorContact::default()
        }
    }

    #[test]
    fn it_eases_up_to_speed_and_back_down() {
        let mut m = CharacterMotor::default();
        m.move_towards(1.0, 0.0);
        let first = m.step(DT, ground()).x;
        assert!(first > 0.0 && first < 1.0, "eases in: {first}");
        for _ in 0..10 {
            m.step(DT, ground());
        }
        assert!((m.velocity().x - 5.0).abs() < 1e-5, "{:?}", m.velocity());
        assert!((m.velocity().y - GROUND_PRESS).abs() < 1e-6, "pressed down");
        m.move_towards(0.0, 0.0);
        let mut frames = 0;
        while m.step(DT, ground()).x > 0.0 {
            frames += 1;
        }
        assert!((4..=6).contains(&frames), "slides a little: {frames}");
    }

    #[test]
    fn edits_set_settings_by_name() {
        let mut m = CharacterMotor::default();
        let edit = MotorEdit {
            wish: Some([0.0, -1.0]),
            jump: true,
            velocity: Some(Vec3::new(1.0, 2.0, 3.0)),
            settings: vec![
                ("speed".into(), 9.0),
                ("air_control".into(), 3.0),
                ("gravity".into(), -1.0),
                ("nope".into(), 1.0),
            ],
        };
        edit.apply(&mut m);
        assert_eq!(m.setting("speed"), Some(9.0));
        assert_eq!(m.setting("air_control"), Some(1.0));
        assert_eq!(m.setting("gravity"), Some(0.0));
        assert_eq!(m.setting("nope"), None);
        assert!(!m.set_setting("speed", f32::NAN));
        assert_eq!(m.wish(), (0.0, -1.0));
        assert_eq!(m.velocity(), Vec3::new(1.0, 2.0, 3.0));
        for name in CharacterMotor::SETTINGS {
            assert!(m.setting(name).is_some(), "{name}");
        }
        assert!(MotorEdit::default().is_empty() && !edit.is_empty());
    }

    #[test]
    fn diagonals_are_no_faster() {
        let mut m = CharacterMotor::default();
        m.move_towards(1.0, -1.0);
        for _ in 0..30 {
            m.step(DT, ground());
        }
        let v = m.velocity();
        assert!((Vec2::new(v.x, v.z).length() - 5.0).abs() < 1e-4, "{v:?}");
        assert_eq!(m.wish().0, m.wish().1.abs());
    }

    #[test]
    fn jumps_forgive_late_and_early_presses() {
        // Coyote time: a jump 4 steps (67 ms) after leaving the ground.
        let mut m = CharacterMotor::default();
        m.step(DT, ground());
        for _ in 0..4 {
            m.step(DT, MotorContact::default());
        }
        m.jump();
        assert!((m.step(DT, MotorContact::default()).y - 7.0).abs() < 1e-5);
        // Not after 10 (167 ms).
        let mut m = CharacterMotor::default();
        m.step(DT, ground());
        for _ in 0..10 {
            m.step(DT, MotorContact::default());
        }
        m.jump();
        assert!(m.step(DT, MotorContact::default()).y < 0.0);

        // A buffer: asked 5 steps before landing, it jumps on landing...
        let mut m = CharacterMotor::default();
        m.set_velocity(Vec3::new(0.0, -3.0, 0.0));
        m.jump();
        for _ in 0..5 {
            assert!(m.step(DT, MotorContact::default()).y < 0.0);
        }
        assert!((m.step(DT, ground()).y - 7.0).abs() < 1e-5);
        // ... once: the next landing doesn't jump again.
        assert!(m.step(DT, MotorContact::default()).y > 0.0);
        m.set_velocity(Vec3::new(0.0, -3.0, 0.0));
        assert!(m.step(DT, ground()).y < 0.0);
        // ... but not 12 steps (200 ms) before.
        let mut m = CharacterMotor::default();
        m.set_velocity(Vec3::new(0.0, -3.0, 0.0));
        m.jump();
        for _ in 0..12 {
            m.step(DT, MotorContact::default());
        }
        assert!(m.step(DT, ground()).y < 0.0);
    }

    #[test]
    fn it_falls_no_faster_than_its_limit() {
        let mut m = CharacterMotor::default();
        for _ in 0..600 {
            m.step(DT, MotorContact::default());
        }
        assert!((m.velocity().y + 50.0).abs() < 1e-4, "{:?}", m.velocity());
    }

    #[test]
    fn side_on_it_walks_along_x_only_and_never_turns() {
        let mut m = CharacterMotor::platformer();
        m.move_towards(-1.0, 1.0);
        let two_d = MotorContact {
            two_d: true,
            ..ground()
        };
        for _ in 0..30 {
            m.step(DT, two_d);
        }
        let v = m.velocity();
        assert!((v.x + 6.0).abs() < 1e-5 && v.z == 0.0, "{v:?}");
        assert_eq!(m.face(DT, Quat::IDENTITY, true), None);
    }

    #[test]
    fn it_turns_the_short_way_to_face_where_it_walks() {
        let mut m = CharacterMotor::default();
        m.move_towards(1.0, 0.0); // +X: a quarter turn clockwise
        let mut r = Quat::IDENTITY;
        for _ in 0..60 {
            r = m.face(DT, r, false).unwrap();
        }
        let yaw = r.to_euler(glam::EulerRot::YXZ).0;
        assert!((yaw + std::f32::consts::FRAC_PI_2).abs() < 1e-3, "{yaw}");
        // From facing +X (-π/2) to +Z (π or -π): on through -π, not back.
        m.move_towards(0.0, 1.0);
        let next = m
            .face(DT, r, false)
            .unwrap()
            .to_euler(glam::EulerRot::YXZ)
            .0;
        assert!(next < yaw, "{yaw} -> {next}");
        // Not walking, it stays as it is.
        m.move_towards(0.0, 0.0);
        assert_eq!(m.face(DT, r, false), None);
    }

    #[test]
    fn jump_pads_launch_it_once_and_zones_push_it() {
        let mut m = CharacterMotor::default();
        let pad = MotorContact {
            launch: Some(Vec3::new(0.0, 12.0, 0.0)),
            ..ground()
        };
        assert!((m.step(DT, pad).y - 12.0).abs() < 1e-5);
        // Then it flies under gravity (no coyote jump off the pad either).
        m.jump();
        let up = m.step(DT, MotorContact::default()).y;
        assert!(up < 12.0 && up > 11.0, "{up}");
        // Wind blows it along, and the drift fades after.
        let mut m = CharacterMotor::default();
        let wind = MotorContact {
            push: Vec3::new(10.0, 0.0, 0.0),
            ..MotorContact::default()
        };
        for _ in 0..30 {
            m.step(DT, wind);
        }
        let blown = m.velocity().x;
        assert!(blown > 2.0, "{blown}");
        for _ in 0..60 {
            m.step(DT, ground());
        }
        assert!(m.velocity().x < 0.2 * blown);
    }

    #[test]
    fn settings_round_trip_without_what_it_is_doing() {
        let mut m = CharacterMotor::platformer();
        m.move_towards(1.0, 0.0);
        m.step(DT, ground());
        let text = ron::to_string(&m).unwrap();
        assert!(!text.contains("state"), "{text}");
        let back: CharacterMotor = ron::from_str(&text).unwrap();
        assert_eq!(back.speed, 6.0);
        assert_eq!(back.wish(), (0.0, 0.0));
        // Missing settings take the defaults.
        let short: CharacterMotor = ron::from_str("(speed: 9.0)").unwrap();
        assert_eq!((short.speed, short.jump_speed), (9.0, 7.0));
    }

    #[test]
    fn nonsense_from_scripts_is_ignored() {
        let mut m = CharacterMotor::default();
        m.move_towards(f32::NAN, f32::INFINITY);
        m.set_velocity(Vec3::new(f32::NAN, 1.0, 0.0));
        assert_eq!(m.wish(), (0.0, 0.0));
        assert!(m.step(DT, ground()).is_finite());
    }
}
