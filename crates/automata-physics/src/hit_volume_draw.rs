//! Hit volumes as outlines: for Show Colliders (Oberon's Play and
//! `ctx.physics.debug`) and Oberon's scene view. Active volumes are drawn
//! bright, resting ones faint.

use automata_scene::SceneWorld;
use glam::{Quat, Vec3};

use crate::debug::{DebugLine, DebugLines};
use crate::hit_volume::{is_flat, world_pose, HitShape, HitVolume, HitVolumeState};

/// Segments in a full circle.
const SEGMENTS: usize = 24;

/// The colour of an active hit volume's outline.
pub const HIT_ACTIVE_COLOR: [f32; 4] = [1.0, 0.42, 0.16, 1.0];
/// The colour of a resting (inactive) hit volume's outline.
pub const HIT_RESTING_COLOR: [f32; 4] = [0.75, 0.42, 0.28, 0.4];

/// An arc around `center` in the plane of `u` and `v` (unit axes) of
/// `radius`, from angle `from` to `to` (radians), as segments.
fn arc(
    out: &mut Vec<(Vec3, Vec3)>,
    center: Vec3,
    (u, v): (Vec3, Vec3),
    radius: f32,
    (from, to): (f32, f32),
) {
    // A share of a full circle's segments: a few dozen at most.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let steps = ((to - from).abs() / std::f32::consts::TAU * SEGMENTS as f32)
        .ceil()
        .clamp(1.0, SEGMENTS as f32) as usize;
    let at = |t: f32| center + (u * t.cos() + v * t.sin()) * radius;
    let mut last = at(from);
    for i in 1..=steps {
        let t = from + (to - from) * (i as f32 / steps as f32);
        let next = at(t);
        out.push((last, next));
        last = next;
    }
}

/// The outline of `shape` centred on `center`, turned by `rotation`, as
/// world-space segments. `flat` draws just its outline in the XY plane
/// (the 2D world).
#[must_use]
#[allow(clippy::many_single_char_names)] // the turned axes x, y, z
pub fn hit_shape_outline(
    shape: &HitShape,
    center: Vec3,
    rotation: Quat,
    flat: bool,
) -> Vec<(Vec3, Vec3)> {
    use std::f32::consts::{PI, TAU};
    let (x, y, z) = (rotation * Vec3::X, rotation * Vec3::Y, rotation * Vec3::Z);
    let mut out = Vec::new();
    match *shape {
        HitShape::Sphere { radius } => {
            arc(&mut out, center, (x, y), radius, (0.0, TAU));
            if !flat {
                arc(&mut out, center, (x, z), radius, (0.0, TAU));
                arc(&mut out, center, (y, z), radius, (0.0, TAU));
            }
        }
        HitShape::Box { extents } => {
            let h = Vec3::from_array(extents) / 2.0;
            let corner =
                |sx: f32, sy: f32, sz: f32| center + x * h.x * sx + y * h.y * sy + z * h.z * sz;
            let rect = |out: &mut Vec<(Vec3, Vec3)>, sz: f32| {
                let c = [
                    corner(-1.0, -1.0, sz),
                    corner(1.0, -1.0, sz),
                    corner(1.0, 1.0, sz),
                    corner(-1.0, 1.0, sz),
                ];
                for i in 0..4 {
                    out.push((c[i], c[(i + 1) % 4]));
                }
            };
            if flat {
                rect(&mut out, 0.0);
            } else {
                rect(&mut out, -1.0);
                rect(&mut out, 1.0);
                for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    out.push((corner(sx, sy, -1.0), corner(sx, sy, 1.0)));
                }
            }
        }
        HitShape::Capsule {
            half_height,
            radius,
        } => {
            let (top, bottom) = (center + y * half_height, center - y * half_height);
            // The sides and end caps in the XY plane (all a 2D one shows).
            out.push((top + x * radius, bottom + x * radius));
            out.push((top - x * radius, bottom - x * radius));
            arc(&mut out, top, (x, y), radius, (0.0, PI));
            arc(&mut out, bottom, (x, y), radius, (PI, TAU));
            if !flat {
                out.push((top + z * radius, bottom + z * radius));
                out.push((top - z * radius, bottom - z * radius));
                arc(&mut out, top, (z, y), radius, (0.0, PI));
                arc(&mut out, bottom, (z, y), radius, (PI, TAU));
                arc(&mut out, top, (x, z), radius, (0.0, TAU));
                arc(&mut out, bottom, (x, z), radius, (0.0, TAU));
            }
        }
    }
    if flat {
        for (a, b) in &mut out {
            a.z = 0.0;
            b.z = 0.0;
        }
    }
    out
}

/// Adds every hit volume in `world` to the Show Colliders lines: ones
/// that play in the 2D world to `world2d`, the rest to `world3d`. Active
/// ones (as of the last physics step, else their Active setting) are
/// bright ([`HIT_ACTIVE_COLOR`]), resting ones faint.
pub fn add_hit_volume_lines(
    world: &SceneWorld,
    world3d: &mut DebugLines,
    world2d: &mut DebugLines,
) {
    let volumes: Vec<_> = world
        .query::<(automata_scene::Entity, &HitVolume, Option<&HitVolumeState>)>()
        .iter()
        .map(|(e, v, s)| {
            (
                e,
                v.shape,
                v.offset,
                s.map_or(v.active, HitVolumeState::active),
            )
        })
        .collect();
    for (entity, shape, offset, active) in volumes {
        let Some((position, rotation, scale)) = world_pose(world, entity) else {
            continue;
        };
        let flat = is_flat(world, entity);
        let center = position + rotation * (Vec3::from_array(offset) * scale);
        let color = if active {
            HIT_ACTIVE_COLOR
        } else {
            HIT_RESTING_COLOR
        };
        let out = if flat { &mut *world2d } else { &mut *world3d };
        out.lines.extend(
            hit_shape_outline(&shape.scaled(scale), center, rotation, flat)
                .into_iter()
                .map(|(a, b)| DebugLine { a, b, color }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reach(lines: &[(Vec3, Vec3)], center: Vec3) -> f32 {
        lines
            .iter()
            .flat_map(|(a, b)| [a.distance(center), b.distance(center)])
            .fold(0.0, f32::max)
    }

    #[test]
    fn outlines_fit_their_shapes() {
        let c = Vec3::new(1.0, 2.0, 3.0);
        let ball = hit_shape_outline(&HitShape::Sphere { radius: 0.5 }, c, Quat::IDENTITY, false);
        assert_eq!(ball.len(), SEGMENTS * 3);
        assert!((reach(&ball, c) - 0.5).abs() < 1e-4);
        let flat = hit_shape_outline(&HitShape::Sphere { radius: 0.5 }, c, Quat::IDENTITY, true);
        assert_eq!(flat.len(), SEGMENTS);
        assert!(flat
            .iter()
            .all(|(a, b)| a.z.abs() < 1e-6 && b.z.abs() < 1e-6));

        let cube = hit_shape_outline(
            &HitShape::Box {
                extents: [2.0, 2.0, 2.0],
            },
            Vec3::ZERO,
            Quat::from_rotation_y(0.7),
            false,
        );
        assert_eq!(cube.len(), 12);
        assert!((reach(&cube, Vec3::ZERO) - 3f32.sqrt()).abs() < 1e-4);

        let pill = hit_shape_outline(
            &HitShape::Capsule {
                half_height: 1.0,
                radius: 0.25,
            },
            Vec3::ZERO,
            Quat::IDENTITY,
            false,
        );
        let top = pill
            .iter()
            .map(|(a, b)| a.y.max(b.y))
            .fold(f32::MIN, f32::max);
        assert!((top - 1.25).abs() < 1e-4, "{top}");
    }
}
