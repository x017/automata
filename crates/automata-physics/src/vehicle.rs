//! H2b: vehicles, the parts the 2D and 3D worlds share.
//!
//! A [`Vehicle`] sits on an entity with a dynamic [`crate::RigidBody`] and
//! a collider (the chassis). Every physics step it turns its inputs —
//! `throttle` (-1..1, negative reverses), `steer` (-1..1, positive turns
//! right) and `brake` (0..1) — into forces:
//!
//! - **3D**: Rapier's ray-cast vehicle. Each [`Wheel`] casts a ray down
//!   from its place on the chassis; a spring and damper hold the chassis
//!   up, and the tyre's grip drives, brakes and corners. The chassis'
//!   forward is -Z (as cameras and agents face), up is +Y.
//! - **2D**: a top-down car with no wheels to simulate: the engine pushes
//!   along the body's local +Y (the top of its sprite), grip takes away
//!   sideways sliding, and it turns in proportion to its speed. Wheels are
//!   ignored. Seen from above, the car's body ignores gravity.
//!
//! Accelerations are in m/s² (world units per second², in 2D), so a light
//! kart and a heavy truck with the same settings drive alike.
//!
//! The world writes a [`VehicleState`] after each step: the speed, whether
//! a wheel touches the ground, and each wheel's spin and suspension.
//! [`pose_wheels`] then turns the wheels' visuals: a node of the chassis
//! model (its import settings need **Movable Nodes**, unless the model is
//! animated already) or another entity — attached to the chassis, or its
//! child — with the wheel's `node` as its name.
//!
//! **Default controls**: with `controls` on (the default), the game's
//! keys and gamepad drive it until a script sets an input (see
//! [`default_inputs`]).

use std::collections::HashMap;

use automata_scene::{Attachment, Entity, MeshRenderer, MeshVisual, Name, SceneWorld, Transform};
use glam::{Quat, Vec3};

/// How quickly steering follows its input (full lock per second, ×).
pub const STEER_RATE: f32 = 5.0;

/// The slowing (m/s²) of a vehicle rolling with neither throttle nor
/// brake: let go, and it coasts to a stop.
pub const COAST: f32 = 1.5;

/// One wheel of a 3D [`Vehicle`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Wheel {
    /// Where the top of its suspension is fixed, in the chassis' local
    /// axes (forward is -Z): the wheel hangs below it.
    pub position: [f32; 3],
    /// Wheel radius (m).
    pub radius: f32,
    /// The suspension's length at rest (m), from `position` to the
    /// wheel's centre.
    pub suspension: f32,
    /// How far the suspension may compress or stretch from rest (m).
    pub travel: f32,
    /// Spring strength, per unit of chassis mass: larger sits higher and
    /// harder.
    pub stiffness: f32,
    /// How quickly bouncing dies down, per unit of chassis mass.
    pub damping: f32,
    /// Tyre grip (a friction coefficient): low slides and drifts, high
    /// corners hard (and may roll a tall vehicle over).
    pub grip: f32,
    /// Whether it turns with the steering (normally the front wheels).
    pub steers: bool,
    /// Whether the engine drives it (normally the rear wheels, or all).
    pub drives: bool,
    /// The visual that spins and steers with it: a node of the chassis'
    /// model, or the name of an entity attached to (or a child of) the
    /// chassis. Empty: none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub node: String,
}

impl Default for Wheel {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            radius: 0.35,
            suspension: 0.3,
            travel: 0.2,
            stiffness: 40.0,
            damping: 4.0,
            grip: 2.0,
            steers: false,
            drives: true,
            node: String::new(),
        }
    }
}

impl Wheel {
    /// A wheel hanging from `position` (chassis axes), `radius` metres.
    #[must_use]
    pub fn new(position: Vec3, radius: f32) -> Self {
        Self {
            position: position.to_array(),
            radius,
            ..Self::default()
        }
    }

    /// Sets whether it steers.
    #[must_use]
    pub fn steers(mut self, steers: bool) -> Self {
        self.steers = steers;
        self
    }

    /// Sets whether the engine drives it.
    #[must_use]
    pub fn drives(mut self, drives: bool) -> Self {
        self.drives = drives;
        self
    }

    /// Sets the visual it turns (see [`Wheel::node`]).
    #[must_use]
    pub fn node(mut self, node: impl Into<String>) -> Self {
        self.node = node.into();
        self
    }

    /// The settings made usable: finite, positive where they must be.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let pos = |v: f32, d: f32| if v.is_finite() && v > 0.0 { v } else { d };
        let p = Vec3::from_array(self.position);
        Self {
            position: if p.is_finite() { p } else { Vec3::ZERO }.to_array(),
            radius: pos(self.radius, 0.35).max(0.01),
            suspension: if self.suspension.is_finite() {
                self.suspension.max(0.0)
            } else {
                0.3
            },
            travel: if self.travel.is_finite() {
                self.travel.max(0.0)
            } else {
                0.2
            },
            stiffness: pos(self.stiffness, 40.0),
            damping: if self.damping.is_finite() {
                self.damping.max(0.0)
            } else {
                4.0
            },
            grip: if self.grip.is_finite() {
                self.grip.max(0.0)
            } else {
                2.0
            },
            steers: self.steers,
            drives: self.drives,
            node: self.node.clone(),
        }
    }
}

fn d_accel() -> f32 {
    12.0
}
fn d_braking() -> f32 {
    25.0
}
fn d_top() -> f32 {
    20.0
}
fn d_reverse() -> f32 {
    6.0
}
fn d_steer() -> f32 {
    30.0
}
fn d_grip() -> f32 {
    30.0
}
fn d_wheelbase() -> f32 {
    2.0
}
fn yes() -> bool {
    true
}
#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_true(b: &bool) -> bool {
    *b
}

/// Component: drives the entity's dynamic body like a car (see the
/// [module docs](self)).
///
/// ```rust
/// # use automata_physics::Vehicle;
/// let mut kart = Vehicle::four_wheels(1.2, 1.8, 0.25, 0.3);
/// kart.throttle = 1.0;
/// assert_eq!(kart.wheels.len(), 4);
/// assert!(kart.wheels[0].steers && !kart.wheels[0].drives);
/// ```
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Vehicle {
    /// The wheels (3D only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wheels: Vec<Wheel>,
    /// How hard the engine pulls at full throttle (m/s²).
    #[serde(default = "d_accel")]
    pub acceleration: f32,
    /// How hard full brakes slow it (m/s²), as far as grip allows.
    #[serde(default = "d_braking")]
    pub braking: f32,
    /// Its top speed forward (m/s; 0: no limit).
    #[serde(default = "d_top")]
    pub top_speed: f32,
    /// Its top speed in reverse (m/s; 0: no reverse).
    #[serde(default = "d_reverse")]
    pub reverse_speed: f32,
    /// How far the wheels turn at full lock (degrees).
    #[serde(default = "d_steer")]
    pub steer_angle: f32,
    /// 2D: how quickly sideways sliding stops (m/s²). Low drifts.
    #[serde(default = "d_grip")]
    pub grip: f32,
    /// 2D: the distance between the axles: shorter turns tighter.
    #[serde(default = "d_wheelbase")]
    pub wheelbase: f32,
    /// Whether the default keys and gamepad drive it (until a script sets
    /// one of its inputs).
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub controls: bool,
    /// Engine input, -1..1 (negative: brake, then reverse).
    #[serde(skip)]
    pub throttle: f32,
    /// Steering input, -1..1 (positive turns right).
    #[serde(skip)]
    pub steer: f32,
    /// Brake input, 0..1.
    #[serde(skip)]
    pub brake: f32,
}

impl Default for Vehicle {
    fn default() -> Self {
        Self {
            wheels: Vec::new(),
            acceleration: d_accel(),
            braking: d_braking(),
            top_speed: d_top(),
            reverse_speed: d_reverse(),
            steer_angle: d_steer(),
            grip: d_grip(),
            wheelbase: d_wheelbase(),
            controls: true,
            throttle: 0.0,
            steer: 0.0,
            brake: 0.0,
        }
    }
}

impl Vehicle {
    /// A vehicle without wheels (a 2D car, or wheels added later).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Four wheels of `radius` at the corners of a `track` × `length`
    /// rectangle, their centres hanging `drop` below the chassis' centre
    /// at rest: the front pair (toward -Z) steers, the rear pair drives.
    /// Their nodes are named `wheel_fl`, `wheel_fr`, `wheel_rl` and
    /// `wheel_rr`.
    #[must_use]
    pub fn four_wheels(track: f32, length: f32, drop: f32, radius: f32) -> Self {
        let (x, z) = (track * 0.5, length * 0.5);
        let up = -drop + Wheel::default().suspension; // the suspension's top
        let wheel = |px: f32, pz: f32, front: bool, node: &str| {
            Wheel::new(Vec3::new(px, up, pz), radius)
                .steers(front)
                .drives(!front)
                .node(node)
        };
        Self {
            wheels: vec![
                wheel(-x, -z, true, "wheel_fl"),
                wheel(x, -z, true, "wheel_fr"),
                wheel(-x, z, false, "wheel_rl"),
                wheel(x, z, false, "wheel_rr"),
            ],
            ..Self::default()
        }
    }

    /// The inputs made usable: finite and in range.
    #[must_use]
    pub fn inputs(&self) -> (f32, f32, f32) {
        let clamp = |v: f32, lo: f32| if v.is_finite() { v.clamp(lo, 1.0) } else { 0.0 };
        (
            clamp(self.throttle, -1.0),
            clamp(self.steer, -1.0),
            clamp(self.brake, 0.0),
        )
    }

    /// What the inputs ask of the drive at `speed` (m/s along forward):
    /// `(drive, brake)`, the engine's acceleration (m/s², negative
    /// backward) and the braking (m/s², at least zero).
    #[must_use]
    pub fn drive(&self, speed: f32) -> (f32, f32) {
        let (throttle, _, brake) = self.inputs();
        let fin = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        let (accel, braking) = (fin(self.acceleration), fin(self.braking));
        let mut brake_accel = brake * braking;
        let mut drive = 0.0;
        if throttle > 0.0 {
            if speed < -0.5 {
                brake_accel = brake_accel.max(throttle * braking); // stop first
            } else {
                drive = throttle * accel * fade(speed, fin(self.top_speed));
            }
        } else if throttle < 0.0 {
            if speed > 0.5 {
                brake_accel = brake_accel.max(-throttle * braking);
            } else {
                drive = throttle * accel * fade(-speed, fin(self.reverse_speed));
                if fin(self.reverse_speed) <= 0.0 {
                    drive = 0.0;
                }
            }
        } else if brake <= 0.0 {
            brake_accel = COAST;
        }
        (drive, brake_accel)
    }

    /// The steering angle (radians, positive turns right) full lock gives.
    #[must_use]
    pub fn max_steer(&self) -> f32 {
        if self.steer_angle.is_finite() {
            self.steer_angle.clamp(0.0, 89.0).to_radians()
        } else {
            0.0
        }
    }
}

/// How much drive is left at `speed` of a `top` speed (0: no limit): full
/// below 90 %, nothing at the top.
fn fade(speed: f32, top: f32) -> f32 {
    if top <= 0.0 {
        return 1.0;
    }
    ((top - speed) / (top * 0.1)).clamp(0.0, 1.0)
}

/// Moves the steering `current` toward `target` (both -1..1) over `dt`.
#[must_use]
pub fn steer_toward(current: f32, target: f32, dt: f32) -> f32 {
    let step = STEER_RATE * dt.max(0.0);
    current + (target - current).clamp(-step, step)
}

/// One wheel as the last step left it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WheelState {
    /// Whether it touches the ground.
    pub contact: bool,
    /// How far it has rolled (radians; grows driving forward).
    pub spin: f32,
    /// How far it's turned (radians, positive right).
    pub steer: f32,
    /// The suspension's length now (m): shorter than at rest when
    /// compressed.
    pub suspension: f32,
}

/// Component: what a [`Vehicle`] did in the last step, written by the
/// physics world.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VehicleState {
    /// Speed along its forward (m/s; negative reversing).
    pub speed: f32,
    /// Whether any wheel touches the ground (2D: always).
    pub grounded: bool,
    /// The steering as it is now (-1..1), easing toward the input.
    pub steering: f32,
    /// Each wheel, in the vehicle's order (3D).
    pub wheels: Vec<WheelState>,
}

impl VehicleState {
    /// A vehicle's state before its first step: still, every wheel
    /// listed.
    #[must_use]
    pub fn resting(vehicle: &Vehicle) -> Self {
        Self {
            wheels: vec![WheelState::default(); vehicle.wheels.len()],
            ..Self::default()
        }
    }
}

/// A script's change to a vehicle: the inputs it sets.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct VehicleEdit {
    /// New throttle, if set.
    pub throttle: Option<f32>,
    /// New steering, if set.
    pub steer: Option<f32>,
    /// New brake, if set.
    pub brake: Option<f32>,
    /// Turns the default controls on or off.
    pub controls: Option<bool>,
}

impl VehicleEdit {
    /// Applies the edit. Setting an input hands the vehicle to the script:
    /// the default controls stop driving it.
    pub fn apply(&self, vehicle: &mut Vehicle) {
        let input = |v: f32, lo: f32| if v.is_finite() { v.clamp(lo, 1.0) } else { 0.0 };
        if let Some(t) = self.throttle {
            vehicle.throttle = input(t, -1.0);
            vehicle.controls = false;
        }
        if let Some(s) = self.steer {
            vehicle.steer = input(s, -1.0);
            vehicle.controls = false;
        }
        if let Some(b) = self.brake {
            vehicle.brake = input(b, 0.0);
            vehicle.controls = false;
        }
        if let Some(c) = self.controls {
            vehicle.controls = c;
        }
    }

    /// Whether it changes nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The default controls: sets `throttle`, `steer` and `brake` on every
/// vehicle whose `controls` are on. Returns how many it drove.
///
/// The frame loops call it with W/S or ↑/↓ (or the gamepad's triggers or
/// left stick up and down) as throttle, A/D or ←/→ (the left stick) as
/// steering, and Space (the south button) as the brake.
pub fn default_inputs(scene: &mut SceneWorld, throttle: f32, steer: f32, brake: f32) -> usize {
    let mut driven = 0;
    for vehicle in scene.query_mut::<&mut Vehicle>() {
        if vehicle.controls {
            vehicle.throttle = throttle;
            vehicle.steer = steer;
            vehicle.brake = brake;
            driven += 1;
        }
    }
    driven
}

/// Turns every vehicle's wheel visuals to match its [`VehicleState`]:
/// spin about the axle, steering about the chassis' up axis, and the
/// suspension's travel. Call each frame after animating (the frame loops
/// do), before drawing.
pub fn pose_wheels(scene: &mut SceneWorld) {
    let vehicles: Vec<(Entity, Vec<Wheel>, VehicleState)> = scene
        .query::<(Entity, &Vehicle, &VehicleState)>()
        .iter()
        .filter(|(_, v, s)| !v.wheels.is_empty() && !s.wheels.is_empty())
        .map(|(e, v, s)| (e, v.wheels.clone(), s.clone()))
        .collect();
    if vehicles.is_empty() {
        return;
    }
    let mut moved_attachments = false;
    let mut by_name: Option<HashMap<String, Vec<Entity>>> = None;
    for (chassis, wheels, state) in vehicles {
        let chassis_name = scene.get::<&Name>(chassis).ok().map(|n| n.0.clone());
        let mut node_turns: Vec<(String, Quat, Vec3)> = Vec::new();
        for (wheel, ws) in wheels.iter().zip(&state.wheels) {
            if wheel.node.is_empty() {
                continue;
            }
            let turn = Quat::from_rotation_y(-ws.steer) * Quat::from_rotation_x(-ws.spin);
            let drop = Vec3::NEG_Y * (ws.suspension - wheel.suspension.max(0.0));
            let names = by_name.get_or_insert_with(|| {
                let mut map: HashMap<String, Vec<Entity>> = HashMap::new();
                for (e, name) in &mut scene.query::<(Entity, &Name)>() {
                    map.entry(name.0.clone()).or_default().push(e);
                }
                map
            });
            let candidates = names.get(&wheel.node).cloned().unwrap_or_default();
            let mut found = false;
            for e in candidates {
                if e == chassis {
                    continue;
                }
                let child = scene
                    .get::<&automata_scene::Parent>(e)
                    .is_ok_and(|p| p.0 == chassis);
                let attached = scene.get::<&Attachment>(e).is_ok_and(|a| {
                    a.bone.is_empty()
                        && (a.resolved() == Some(chassis)
                            || chassis_name.as_deref() == Some(a.to.as_str()))
                });
                if !child && !attached {
                    continue;
                }
                found = true;
                let known = scene.get::<&WheelRest>(e).ok().map(|r| r.0);
                let rest = if let Some(rest) = known {
                    rest
                } else {
                    let offset = if attached {
                        scene.get::<&Attachment>(e).map(|a| a.offset).ok()
                    } else {
                        scene.get::<&Transform>(e).ok().map(|t| *t)
                    }
                    .unwrap_or_default();
                    let _ = scene.insert_one(e, WheelRest(offset));
                    offset
                };
                let posed = Transform {
                    position: rest.position + drop,
                    rotation: turn * rest.rotation,
                    scale: rest.scale,
                };
                if attached {
                    if let Ok(mut a) = scene.get::<&mut Attachment>(e) {
                        a.offset = posed;
                        moved_attachments = true;
                    }
                } else if let Ok(mut t) = scene.get::<&mut Transform>(e) {
                    *t = posed;
                }
            }
            if !found {
                node_turns.push((wheel.node.clone(), turn, drop));
            }
        }
        if !node_turns.is_empty() {
            turn_model_nodes(scene, chassis, &node_turns);
        }
    }
    if moved_attachments {
        automata_scene::attach_to_bones(scene);
    }
}

/// A wheel visual's rest pose (its transform or attachment offset),
/// remembered the first time it turns (an ECS component).
#[derive(Debug, Clone, Copy)]
struct WheelRest(Transform);

/// Turns nodes of `chassis`' model: each `(name, turn, offset)` rotates
/// the node by `turn` in the model's axes and moves it by `offset`, on
/// top of its animated (or rest) pose.
fn turn_model_nodes(scene: &mut SceneWorld, chassis: Entity, turns: &[(String, Quat, Vec3)]) {
    let rig = {
        let Ok(visual) = scene.get::<&MeshVisual>(chassis) else {
            return;
        };
        let Some(rig) = visual.model.as_ref().and_then(|m| m.rig.clone()) else {
            return;
        };
        rig
    };
    let mut pose = scene
        .get::<&automata_scene::Animator>(chassis)
        .map_or_else(|_| rig.rest_pose(), |a| a.pose().clone());
    if !turn_nodes(&rig, &mut pose, turns) {
        return;
    }
    let mut palette = Vec::new();
    rig.palette(&pose, &mut palette);
    if let Ok(mut renderer) = scene.get::<&mut MeshRenderer>(chassis) {
        renderer.joints = Some(palette.into());
    }
}

/// Turns nodes of `rig` in `pose`: each `(name, turn, offset)` rotates
/// the node by `turn` about its own origin, in the entity's axes, and
/// moves it by `offset`. Returns whether any node turned.
fn turn_nodes(
    rig: &automata_assets::Rig,
    pose: &mut automata_assets::Pose,
    turns: &[(String, Quat, Vec3)],
) -> bool {
    let globals = rig.globals(pose);
    let mut changed = false;
    for (name, turn, offset) in turns {
        let Some(node) = rig.node(name) else {
            continue;
        };
        // The node's local transform is in its parent's axes, under the
        // import matrix.
        let parent = rig.nodes[node]
            .parent
            .and_then(|p| globals.get(p).copied())
            .unwrap_or(glam::Mat4::IDENTITY);
        let above = rig.import * parent;
        let Some(trs) = pose.0.get_mut(node) else {
            continue;
        };
        let (_, above_rot, _) = above.to_scale_rotation_translation();
        let local_turn = above_rot.inverse() * *turn * above_rot;
        trs.rotation = (local_turn * trs.rotation).normalize();
        trs.translation += above.inverse().transform_vector3(*offset);
        changed = true;
    }
    changed
}

/// Whether `vehicle` names a wheel node its chassis model can't turn
/// (the model has no such node, or no movable nodes): the names, for
/// warnings.
#[must_use]
pub fn unturnable_nodes(scene: &SceneWorld, chassis: Entity) -> Vec<String> {
    let Ok(vehicle) = scene.get::<&Vehicle>(chassis) else {
        return Vec::new();
    };
    let rig = scene
        .get::<&MeshVisual>(chassis)
        .ok()
        .and_then(|v| v.model.as_ref().and_then(|m| m.rig.clone()));
    let names: Vec<String> = scene.query::<&Name>().iter().map(|n| n.0.clone()).collect();
    vehicle
        .wheels
        .iter()
        .filter(|w| !w.node.is_empty())
        .filter(|w| !names.contains(&w.node))
        .filter(|w| rig.as_ref().is_none_or(|r| r.node(&w.node).is_none()))
        .map(|w| w.node.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn throttle_drives_until_top_speed() {
        let mut v = Vehicle {
            throttle: 1.0,
            ..Vehicle::default()
        };
        assert!((v.drive(0.0).0 - 12.0).abs() < 1e-4);
        assert!(v.drive(20.0).0.abs() < 1e-4, "no drive at top speed");
        // Reverse while rolling forward brakes first.
        v.throttle = -1.0;
        let (drive, brake) = v.drive(5.0);
        assert!(drive.abs() < 1e-4 && (brake - 25.0).abs() < 1e-4);
        let (drive, _) = v.drive(0.0);
        assert!(drive < 0.0, "then reverses");
        assert!(v.drive(-6.0).0.abs() < 1e-4, "up to its reverse speed");
        // Nothing pressed: it coasts.
        v.throttle = 0.0;
        assert!((v.drive(3.0).1 - COAST).abs() < 1e-4);
    }

    #[test]
    fn edits_hand_the_vehicle_to_the_script() {
        let mut v = Vehicle::default();
        VehicleEdit {
            steer: Some(3.0),
            ..VehicleEdit::default()
        }
        .apply(&mut v);
        assert!((v.steer - 1.0).abs() < 1e-6, "clamped");
        assert!(!v.controls);
        VehicleEdit {
            controls: Some(true),
            ..VehicleEdit::default()
        }
        .apply(&mut v);
        assert!(v.controls);
    }

    #[test]
    fn steering_eases_toward_its_input() {
        let s = steer_toward(0.0, 1.0, 0.1);
        assert!((s - 0.5).abs() < 1e-6);
        assert!((steer_toward(s, 1.0, 1.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn model_nodes_turn_about_their_own_origin() {
        use automata_assets::anim::{RigNode, Trs};
        let trs = |t: Vec3, r: Quat| Trs {
            translation: t,
            rotation: r,
            scale: Vec3::ONE,
        };
        // A body turned a quarter about Y, its wheel 1 m along its X.
        let rig = automata_assets::Rig {
            nodes: vec![
                RigNode {
                    name: "body".into(),
                    parent: None,
                    rest: trs(Vec3::ZERO, Quat::from_rotation_y(1.0)),
                },
                RigNode {
                    name: "wheel".into(),
                    parent: Some(0),
                    rest: trs(Vec3::X, Quat::IDENTITY),
                },
            ],
            joints: vec![(0, glam::Mat4::IDENTITY), (1, glam::Mat4::IDENTITY)],
            import: glam::Mat4::from_scale(Vec3::splat(2.0)),
            clips: Vec::new(),
            springs: automata_assets::springs::Springs::default(),
        };
        let mut pose = rig.rest_pose();
        let before = rig.import * rig.globals(&pose)[1];
        let turn = Quat::from_rotation_x(0.7);
        let lift = Vec3::new(0.0, 0.1, 0.0);
        assert!(turn_nodes(&rig, &mut pose, &[("wheel".into(), turn, lift)]));
        assert!(!turn_nodes(
            &rig,
            &mut pose.clone(),
            &[("nope".into(), turn, lift)]
        ));
        let after = rig.import * rig.globals(&pose)[1];
        let (_, r0, t0) = before.to_scale_rotation_translation();
        let (_, r1, t1) = after.to_scale_rotation_translation();
        assert!(t1.abs_diff_eq(t0 + lift, 1e-5), "{t0} {t1}");
        assert!(r1.angle_between(turn * r0) < 1e-3);
    }

    #[test]
    fn vehicles_round_trip_through_ron() {
        let v = Vehicle::four_wheels(1.2, 1.8, 0.25, 0.3);
        let text = ron::to_string(&v).unwrap();
        assert!(!text.contains("controls"), "defaults stay out: {text}");
        let back: Vehicle = ron::from_str(&text).unwrap();
        assert_eq!(back, v);
        let bare: Vehicle = ron::from_str("(wheels: [(position: (0, 0, 0))])").unwrap();
        assert!((bare.wheels[0].radius - 0.35).abs() < 1e-6);
        assert!(bare.controls);
    }
}
