//! Posing a rigged model's bones for a keyframe clip: the skeleton the
//! scene view draws, turning a gizmo's world turn or move into a bone's
//! local key, mirroring a pose from one side of the body to the other,
//! and the rest pose.
//!
//! Bone keys (`bone.<name>.rotation`, `bone.<name>.position`) hold the
//! bone's own transform from its parent, like a model clip's channels:
//! Euler degrees (XYZ order, like `Transform`) and model units. A clip
//! starts from the rest pose and its bone keys replace what they key.

use automata_assets::anim::{KeyChannel, Pose};
use automata_assets::key_clip::{BoneProperty, KeyValue};
use automata_assets::Rig;
use glam::{EulerRot, Mat4, Quat, Vec3};

/// One bone key's value: the bone, what it keys and the value (degrees
/// or model units).
pub type BoneValue = (String, BoneProperty, [f32; 3]);

/// The nodes that are bones: the skin's joints, or every node of a model
/// without a skin (its parts move as rigid nodes).
#[must_use]
pub fn bones(rig: &Rig) -> Vec<usize> {
    let mut out: Vec<usize> = rig.joints.iter().map(|(n, _)| *n).collect();
    out.sort_unstable();
    out.dedup();
    if out.is_empty() {
        out = (0..rig.nodes.len())
            .filter(|&i| !rig.nodes[i].name.starts_with('\u{1}'))
            .collect();
    }
    out
}

/// The nearest bone above `node` (skipping nodes that aren't bones).
#[must_use]
pub fn parent_bone(rig: &Rig, bones: &[usize], node: usize) -> Option<usize> {
    let mut at = rig.nodes.get(node)?.parent;
    while let Some(p) = at {
        if bones.contains(&p) {
            return Some(p);
        }
        at = rig.nodes.get(p)?.parent;
    }
    None
}

/// The rest pose with `values` laid over it (values for bones the rig
/// lacks are skipped).
#[must_use]
pub fn pose_from(rig: &Rig, values: &[BoneValue]) -> Pose {
    let mut pose = rig.rest_pose();
    for (bone, prop, v) in values {
        let Some(trs) = rig.node(bone).and_then(|n| pose.0.get_mut(n)) else {
            continue;
        };
        match prop {
            BoneProperty::Rotation => trs.rotation = KeyChannel::bone_rotation(*v),
            BoneProperty::Position => trs.translation = Vec3::from(*v),
        }
    }
    pose
}

/// Every node's place in the world for an entity at `model` (its world
/// matrix): `model × import × global`.
#[must_use]
pub fn world_of(rig: &Rig, pose: &Pose, model: Mat4) -> Vec<Mat4> {
    rig.globals(pose)
        .into_iter()
        .map(|g| model * rig.import * g)
        .collect()
}

/// The frame a node's local transform is relative to, in the world: its
/// parent's world matrix, or the model's for a root node.
fn parent_world(rig: &Rig, worlds: &[Mat4], model: Mat4, node: usize) -> Mat4 {
    match rig.nodes.get(node).and_then(|n| n.parent) {
        Some(p) => worlds.get(p).copied().unwrap_or(model * rig.import),
        None => model * rig.import,
    }
}

/// A matrix's turn, without its scale.
fn turn(m: Mat4) -> Quat {
    m.to_scale_rotation_translation().1.normalize()
}

/// The local turn (Euler degrees) that gives `node` the world turn
/// `world`, given where its parent is.
#[must_use]
pub fn local_rotation(rig: &Rig, worlds: &[Mat4], model: Mat4, node: usize, world: Quat) -> Quat {
    (turn(parent_world(rig, worlds, model, node)).inverse() * world).normalize()
}

/// The local position that puts `node` at `world` (a point in the world).
#[must_use]
pub fn local_position(rig: &Rig, worlds: &[Mat4], model: Mat4, node: usize, world: Vec3) -> Vec3 {
    parent_world(rig, worlds, model, node)
        .inverse()
        .transform_point3(world)
}

/// A turn as Euler degrees (XYZ order), each within 180° of `near` (so
/// keys next to each other don't spin the long way round between them).
#[must_use]
pub fn degrees_near(q: Quat, near: [f32; 3]) -> [f32; 3] {
    let (x, y, z) = q.to_euler(EulerRot::XYZ);
    let mut out = [x, y, z].map(f32::to_degrees);
    for (v, n) in out.iter_mut().zip(near) {
        *v += ((n - *v) / 360.0).round() * 360.0;
    }
    // Rounding keeps files readable and stops float noise from making
    // keys look changed.
    out.map(|v| (v * 1000.0).round() / 1000.0)
}

/// What a bone shows in `pose`: its rotation in degrees (near `near`) or
/// its position.
#[must_use]
pub fn value_of(pose: &Pose, node: usize, prop: BoneProperty, near: [f32; 3]) -> [f32; 3] {
    let Some(trs) = pose.0.get(node) else {
        return near;
    };
    match prop {
        BoneProperty::Rotation => degrees_near(trs.rotation, near),
        BoneProperty::Position => trs
            .translation
            .to_array()
            .map(|v| (v * 10_000.0).round() / 10_000.0),
    }
}

/// The bone on the other side of the body: `UpperArm.L` ↔ `UpperArm.R`,
/// `HandL` ↔ `HandR`, `LeftFoot` ↔ `RightFoot`, `l_hand` ↔ `r_hand`.
/// `None` for a bone in the middle.
#[must_use]
pub fn mirror_name(name: &str) -> Option<String> {
    for (a, b) in [("Left", "Right"), ("left", "right"), ("LEFT", "RIGHT")] {
        for (from, to) in [(a, b), (b, a)] {
            if let Some(at) = name.find(from) {
                return Some(format!("{}{to}{}", &name[..at], &name[at + from.len()..]));
            }
        }
    }
    let swap = |c: char| match c {
        'L' => Some('R'),
        'R' => Some('L'),
        'l' => Some('r'),
        'r' => Some('l'),
        _ => None,
    };
    let chars: Vec<char> = name.chars().collect();
    let n = chars.len();
    let seps = ['.', '_', '-', ' ', ':'];
    // A side letter at the end after a separator: `Arm.L`, `arm_l`.
    if n >= 3 && seps.contains(&chars[n - 2]) {
        if let Some(c) = swap(chars[n - 1]) {
            return Some(chars[..n - 1].iter().chain([&c]).collect());
        }
    }
    // At the start before one: `L_Arm`, `r.hand`.
    if n >= 3 && seps.contains(&chars[1]) {
        if let Some(c) = swap(chars[0]) {
            return Some([&c].into_iter().chain(&chars[1..]).collect());
        }
    }
    // A capital side letter at the end of a word: `UpperArmL`.
    if n >= 3 && chars[n - 2].is_lowercase() && matches!(chars[n - 1], 'L' | 'R') {
        let c = swap(chars[n - 1])?;
        return Some(chars[..n - 1].iter().chain([&c]).collect());
    }
    None
}

/// The rig's node for the other side's bone, if it has one.
#[must_use]
pub fn counterpart(rig: &Rig, node: usize) -> Option<usize> {
    let name = mirror_name(&rig.nodes.get(node)?.name)?;
    rig.node(&name)
}

/// A turn reflected through the model's middle (the plane where X is 0).
fn reflect(q: Quat) -> Quat {
    Quat::from_xyzw(q.x, -q.y, -q.z, q.w)
}

/// Which bones a mirror changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mirror {
    /// The whole pose flips: each side takes the other's pose, and bones
    /// in the middle turn the other way.
    Flip,
    /// These bones' (and their children's) pose is copied, mirrored, to
    /// their other-side bones. The bones themselves don't change.
    ToOtherSide(Vec<usize>),
}

/// `pose` mirrored: the local transforms of the bones that change, by
/// node, as (rotation, position when the source bone was moved). Each
/// bone's change from its rest is reflected through the model's middle
/// (the model faces along Z, so its sides are either side of X = 0) and
/// given to its other-side bone, relative to that bone's parent, so a
/// copied arm mirrors the other however the body between them is turned.
/// The rest pose should be symmetric.
#[must_use]
pub fn mirrored(rig: &Rig, pose: &Pose, how: &Mirror) -> Vec<(usize, Quat, Option<Vec3>)> {
    let all = bones(rig);
    // Which bone takes its pose from which.
    let mut from: Vec<(usize, usize)> = Vec::new();
    match how {
        Mirror::Flip => {
            for &b in &all {
                from.push((b, counterpart(rig, b).unwrap_or(b)));
            }
        }
        Mirror::ToOtherSide(chosen) => {
            let under = |b: usize| {
                let mut at = Some(b);
                while let Some(n) = at {
                    if chosen.contains(&n) {
                        return true;
                    }
                    at = rig.nodes.get(n).and_then(|n| n.parent);
                }
                false
            };
            for &b in &all {
                if under(b) {
                    if let Some(other) = counterpart(rig, b) {
                        from.push((other, b));
                    }
                }
            }
        }
    }
    let rest = rig.rest_pose();
    let rest_world = world_of(rig, &rest, Mat4::IDENTITY);
    // The parent's rest frame in the model.
    let frame = |n: usize| parent_world(rig, &rest_world, Mat4::IDENTITY, n);
    let mut out = Vec::new();
    for (to, src) in from {
        let (Some(now), Some(rest_src), Some(rest_to)) =
            (pose.0.get(src), rest.0.get(src), rest.0.get(to))
        else {
            continue;
        };
        let (fs, ft) = (frame(src), frame(to));
        let (qs, qt) = (turn(fs), turn(ft));
        let change = qs * (now.rotation * rest_src.rotation.inverse()) * qs.inverse();
        let rot = (qt.inverse() * reflect(change) * qt * rest_to.rotation).normalize();
        let moved = now.translation - rest_src.translation;
        let pos = (moved.length() > 1e-5).then(|| {
            let d = fs.transform_vector3(moved);
            rest_to.translation + ft.inverse().transform_vector3(Vec3::new(-d.x, d.y, d.z))
        });
        out.push((to, rot, pos));
    }
    out.sort_by_key(|c| c.0);
    out
}

/// Bone keys for a set of changed local transforms, written near the
/// current values (see [`degrees_near`]), leaving out ones that equal
/// what's shown.
#[must_use]
pub fn changed_keys(
    rig: &Rig,
    pose: &Pose,
    changes: &[(usize, Quat, Option<Vec3>)],
) -> Vec<(String, BoneProperty, KeyValue)> {
    let mut out = Vec::new();
    for &(node, rot, pos) in changes {
        let name = rig.nodes[node].name.clone();
        let near = value_of(pose, node, BoneProperty::Rotation, [0.0; 3]);
        let deg = degrees_near(rot, near);
        if pose.0[node].rotation.dot(rot).abs() < 1.0 - 1e-7 {
            out.push((name.clone(), BoneProperty::Rotation, KeyValue::Vec3(deg)));
        }
        if let Some(p) = pos {
            if (pose.0[node].translation - p).length() > 1e-5 {
                let v = p.to_array().map(|v| (v * 10_000.0).round() / 10_000.0);
                out.push((name, BoneProperty::Position, KeyValue::Vec3(v)));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use automata_assets::anim::{RigNode, Trs};

    /// A body facing +Z: hips, a spine, and an arm on each side
    /// (`Arm.L` at +X, the model's left).
    pub(crate) fn body() -> Rig {
        let at = |x: f32, y: f32| Trs {
            translation: Vec3::new(x, y, 0.0),
            ..Trs::IDENTITY
        };
        let node = |name: &str, parent: Option<usize>, rest: Trs| RigNode {
            name: name.into(),
            parent,
            rest,
        };
        Rig {
            nodes: vec![
                node("Hips", None, at(0.0, 1.0)),
                node("Spine", Some(0), at(0.0, 0.3)),
                node("Arm.L", Some(1), at(0.2, 0.3)),
                node("Hand.L", Some(2), at(0.3, 0.0)),
                node("Arm.R", Some(1), at(-0.2, 0.3)),
                node("Hand.R", Some(4), at(-0.3, 0.0)),
            ],
            joints: (0..6).map(|i| (i, Mat4::IDENTITY)).collect(),
            import: Mat4::IDENTITY,
            clips: Vec::new(),
            springs: automata_assets::springs::Springs::default(),
        }
    }

    fn close3(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-4
    }

    #[test]
    fn side_names_swap_in_every_common_style() {
        for (a, b) in [
            ("UpperArm.L", "UpperArm.R"),
            ("hand_r", "hand_l"),
            ("HandL", "HandR"),
            ("LeftFoot", "RightFoot"),
            ("mixamorig:LeftArm", "mixamorig:RightArm"),
            ("L_Thigh", "R_Thigh"),
            ("foot-l", "foot-r"),
        ] {
            assert_eq!(mirror_name(a).as_deref(), Some(b), "{a}");
            assert_eq!(mirror_name(b).as_deref(), Some(a), "{b}");
        }
        for middle in ["Hips", "Spine", "Head", "Ball", "Tail", "L", "SkirtR2"] {
            assert_eq!(mirror_name(middle), None, "{middle}");
        }
        let rig = body();
        assert_eq!(counterpart(&rig, 2), Some(4));
        assert_eq!(counterpart(&rig, 1), None);
    }

    #[test]
    fn a_gizmo_turn_becomes_the_bones_local_key() {
        let rig = body();
        // The entity is turned a quarter round Y and doubled in size.
        let model = Mat4::from_scale_rotation_translation(
            Vec3::splat(2.0),
            Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            Vec3::new(5.0, 0.0, 0.0),
        );
        let values = vec![(
            "Spine".to_string(),
            BoneProperty::Rotation,
            [0.0, 0.0, 30.0],
        )];
        let pose = pose_from(&rig, &values);
        let worlds = world_of(&rig, &pose, model);
        // Turn the left arm 40° more about the world's Y axis.
        let want = Quat::from_rotation_y(40f32.to_radians()) * turn(worlds[2]);
        let local = local_rotation(&rig, &worlds, model, 2, want);
        let mut posed = pose.clone();
        posed.0[2].rotation = local;
        let after = world_of(&rig, &posed, model);
        assert!(turn(after[2]).dot(want).abs() > 1.0 - 1e-5);
        // A move puts the hand where it was dragged to.
        let target = after[3].w_axis.truncate() + Vec3::Y;
        let p = local_position(&rig, &after, model, 3, target);
        posed.0[3].translation = p;
        assert!(close3(
            world_of(&rig, &posed, model)[3].w_axis.truncate(),
            target
        ));
        // Degrees stay near the previous key: 350° next to 0° is -10°.
        let q = Quat::from_rotation_x(350f32.to_radians());
        assert!((degrees_near(q, [0.0; 3])[0] + 10.0).abs() < 1e-3);
        assert!((degrees_near(q, [700.0, 0.0, 0.0])[0] - 710.0).abs() < 1e-3);
    }

    #[test]
    fn mirroring_swaps_the_sides_and_flips_the_middle() {
        let rig = body();
        let values = vec![
            (
                "Arm.L".to_string(),
                BoneProperty::Rotation,
                [0.0, 0.0, 70.0],
            ),
            (
                "Spine".to_string(),
                BoneProperty::Rotation,
                [0.0, 20.0, 0.0],
            ),
            ("Hips".to_string(), BoneProperty::Position, [0.2, 1.0, 0.0]),
        ];
        let pose = pose_from(&rig, &values);
        let flipped = mirrored(&rig, &pose, &Mirror::Flip);
        let mut out = pose.clone();
        for (n, r, p) in &flipped {
            out.0[*n].rotation = *r;
            if let Some(p) = p {
                out.0[*n].translation = *p;
            }
        }
        let a = world_of(&rig, &pose, Mat4::IDENTITY);
        let b = world_of(&rig, &out, Mat4::IDENTITY);
        // Every bone lands at its counterpart's place, mirrored in X.
        for (i, j) in [(0, 0), (1, 1), (2, 4), (3, 5), (4, 2), (5, 3)] {
            let p = a[j].w_axis.truncate();
            assert!(
                close3(b[i].w_axis.truncate(), Vec3::new(-p.x, p.y, p.z)),
                "{i}"
            );
        }
        // Flipping twice gives the pose back.
        let back = mirrored(&rig, &out, &Mirror::Flip);
        for (n, r, _) in back {
            assert!(r.dot(pose.0[n].rotation).abs() > 1.0 - 1e-5, "{n}");
        }
        // The rest pose mirrors to itself.
        let rest = rig.rest_pose();
        assert_eq!(
            changed_keys(&rig, &rest, &mirrored(&rig, &rest, &Mirror::Flip)).len(),
            0
        );
    }

    #[test]
    fn copying_one_arm_to_the_other_leaves_the_rest() {
        let rig = body();
        let values = vec![
            (
                "Arm.L".to_string(),
                BoneProperty::Rotation,
                [0.0, 0.0, 70.0],
            ),
            (
                "Hand.L".to_string(),
                BoneProperty::Rotation,
                [0.0, 30.0, 0.0],
            ),
            (
                "Spine".to_string(),
                BoneProperty::Rotation,
                [0.0, 20.0, 0.0],
            ),
        ];
        let pose = pose_from(&rig, &values);
        let copied = mirrored(&rig, &pose, &Mirror::ToOtherSide(vec![2]));
        let nodes: Vec<usize> = copied.iter().map(|c| c.0).collect();
        assert_eq!(nodes, vec![4, 5], "the right arm and hand only");
        let keys = changed_keys(&rig, &pose, &copied);
        assert_eq!(keys.len(), 2);
        let mut out = pose.clone();
        for (n, r, _) in &copied {
            out.0[*n].rotation = *r;
        }
        // The arms now mirror each other through the turned spine.
        let w = world_of(&rig, &out, Mat4::IDENTITY);
        let spine = turn(w[1]);
        let local = |m: Mat4| spine.inverse() * (m.w_axis.truncate() - w[1].w_axis.truncate());
        let (l, r) = (local(w[3]), local(w[5]));
        assert!(close3(l, Vec3::new(-r.x, r.y, r.z)), "{l} {r}");
    }
}
