//! L1d: camera targeting, the general pieces third-person, racing and
//! sports cameras share (lock-on is one thing a game builds with them).
//!
//! - [`Camera3D::to_view`]: where a point shows on screen, from -1 to 1
//!   across it.
//! - [`Camera3D::frame_group`]: the camera that keeps a **target group**
//!   in frame (two players, a player and a target, a race pack): it looks
//!   at the group's weighted centre from far enough back that every
//!   member, with its margin, fits.
//! - [`Camera3D::pick_target`]: what's nearest the middle of the screen
//!   (and in sight, by a test the caller gives), or the next one left or
//!   right of the current one.
//! - [`Camera3D::ease_towards`]: frame-rate independent smoothing, so a
//!   switch between targets slides rather than cuts.
//!
//! Behaviour scripts' `ctx.camera.frame` / `pick` / `to_screen` do the
//! same sums in Python (`automata.script_api.Camera`), and a test holds
//! the two together.

use glam::{Vec2, Vec3};

use crate::Camera3D;

/// One member of a target group.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroupTarget {
    /// Where it is (world space).
    pub position: Vec3,
    /// How strongly it pulls the centre (above 0; 1 for an equal share).
    pub weight: f32,
    /// Room kept around it, in metres (about a character's size).
    pub radius: f32,
}

impl GroupTarget {
    /// A member at `position` with weight 1 and a 1 m margin.
    #[must_use]
    pub fn at(position: Vec3) -> Self {
        Self {
            position,
            weight: 1.0,
            radius: 1.0,
        }
    }
}

/// How [`Camera3D::frame_group`] frames a group.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroupFraming {
    /// The way the camera looks (from the eye towards the group); `None`
    /// keeps the camera's own.
    pub direction: Option<Vec3>,
    /// Extra room around the group (1: just fits; 1.2: a fifth more).
    pub padding: f32,
    /// The closest the eye comes to the group's centre.
    pub min_distance: f32,
    /// The farthest the eye goes from it.
    pub max_distance: f32,
}

impl Default for GroupFraming {
    fn default() -> Self {
        Self {
            direction: None,
            padding: 1.2,
            min_distance: 3.0,
            max_distance: 60.0,
        }
    }
}

/// Which way [`Camera3D::pick_target`] steps from the current target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PickStep {
    /// The one nearest the middle of the screen.
    #[default]
    Nearest,
    /// The next one to the left of the current one.
    Left,
    /// The next one to the right.
    Right,
}

/// What [`Camera3D::pick_target`] may choose.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TargetPick {
    /// The target now (an index into the candidates), to step from and
    /// to leave out of a step.
    pub current: Option<usize>,
    /// Nearest the middle, or the next left or right.
    pub step: PickStep,
    /// Farthest from the eye a candidate may be (`None`: any distance).
    pub max_distance: Option<f32>,
    /// Widest angle from the view direction, in degrees (`None`: anywhere
    /// on screen).
    pub max_angle: Option<f32>,
}

/// The way a camera looks if it can't say: ahead and a little down.
fn fallback_forward() -> Vec3 {
    Vec3::new(0.0, -0.3, -1.0).normalize()
}

/// The camera's forward, right and up axes (right-handed, as rendering
/// uses them).
fn axes(camera: &Camera3D) -> (Vec3, Vec3, Vec3) {
    let forward = (camera.target - camera.position)
        .try_normalize()
        .unwrap_or_else(fallback_forward);
    let up = camera.up.try_normalize().unwrap_or(Vec3::Y);
    let right = forward.cross(up).try_normalize().unwrap_or(Vec3::X);
    (forward, right, right.cross(forward))
}

impl Camera3D {
    /// Where `point` shows through a view `aspect` (width / height) wide:
    /// `(x, y)` from -1 to 1 across the screen (0 the middle, +x right, +y
    /// up), or `None` behind the eye. Points off screen come out beyond
    /// ±1.
    #[must_use]
    pub fn to_view(&self, point: Vec3, aspect: f32) -> Option<Vec2> {
        let (forward, right, up) = axes(self);
        let d = point - self.position;
        let depth = d.dot(forward);
        if depth <= 1e-4 {
            return None;
        }
        let aspect = aspect.max(1e-3);
        let (half_h, half_w) = if self.ortho > 0.0 {
            (self.ortho, self.ortho * aspect)
        } else {
            let t = (self.fov_y_degrees.clamp(1.0, 179.0).to_radians() * 0.5).tan() * depth;
            (t, t * aspect)
        };
        Some(Vec2::new(d.dot(right) / half_w, d.dot(up) / half_h))
    }

    /// The camera that keeps `group` in frame through a view `aspect`
    /// wide: looking at the members' weighted centre along `framing`'s
    /// direction (else this camera's), from just far enough back that a
    /// sphere round every member and its radius fits, times the padding
    /// (within the distance limits). An orthographic camera keeps its
    /// distance and widens instead. No members: this camera, unchanged.
    #[must_use]
    pub fn frame_group(&self, group: &[GroupTarget], framing: &GroupFraming, aspect: f32) -> Self {
        let total: f32 = group.iter().map(|t| t.weight.max(0.0)).sum();
        if group.is_empty() {
            return *self;
        }
        let centre = if total > 1e-6 {
            group
                .iter()
                .fold(Vec3::ZERO, |sum, t| sum + t.position * t.weight.max(0.0))
                / total
        } else {
            #[allow(clippy::cast_precision_loss)] // a handful of members
            let n = group.len() as f32;
            group.iter().fold(Vec3::ZERO, |sum, t| sum + t.position) / n
        };
        let reach = group
            .iter()
            .map(|t| t.position.distance(centre) + t.radius.max(0.0))
            .fold(0.0_f32, f32::max);
        let forward = framing
            .direction
            .and_then(Vec3::try_normalize)
            .unwrap_or_else(|| axes(self).0);
        let aspect = aspect.max(1e-3);
        let padding = framing.padding.max(0.0);
        let (lo, hi) = (
            framing.min_distance.max(0.0),
            framing.max_distance.max(framing.min_distance.max(0.0)),
        );
        let mut out = *self;
        let distance = if self.ortho > 0.0 {
            out.ortho = (reach * padding / aspect.min(1.0)).max(0.01);
            self.position.distance(self.target).clamp(lo, hi)
        } else {
            let half_v = self.fov_y_degrees.clamp(1.0, 179.0).to_radians() * 0.5;
            let half_h = (half_v.tan() * aspect).atan();
            (reach * padding / half_v.min(half_h).sin()).clamp(lo, hi)
        };
        out.target = centre;
        out.position = centre - forward * distance;
        out
    }

    /// The candidate (an index into `candidates`) a pick chooses through
    /// a view `aspect` wide: in front, on screen (or within the max
    /// angle), within the max distance and passing `visible` (a line of
    /// sight test, say). [`PickStep::Nearest`] takes the one nearest the
    /// middle of the screen; [`PickStep::Left`] / [`PickStep::Right`] the
    /// nearest to that side of the current one (of the middle without
    /// one), mostly by how far across, a little by how far up or down.
    /// `None` when nothing qualifies (a step past the last one included).
    #[must_use]
    pub fn pick_target(
        &self,
        candidates: &[Vec3],
        aspect: f32,
        pick: &TargetPick,
        mut visible: impl FnMut(usize) -> bool,
    ) -> Option<usize> {
        let (forward, _, _) = axes(self);
        let aspect = aspect.max(1e-3);
        let from = match pick.current.and_then(|i| candidates.get(i)) {
            Some(p) => self.to_view(*p, aspect).unwrap_or(Vec2::ZERO),
            None => Vec2::ZERO,
        };
        let mut best: Option<(f32, usize)> = None;
        for (i, p) in candidates.iter().enumerate() {
            if pick.step != PickStep::Nearest && pick.current == Some(i) {
                continue;
            }
            let Some(s) = self.to_view(*p, aspect) else {
                continue;
            };
            let d = *p - self.position;
            if pick.max_distance.is_some_and(|m| d.length() > m) {
                continue;
            }
            let shown = match pick.max_angle {
                Some(a) => {
                    d.normalize_or_zero().dot(forward) >= a.clamp(0.0, 180.0).to_radians().cos()
                }
                None => s.x.abs() <= 1.0 && s.y.abs() <= 1.0,
            };
            if !shown {
                continue;
            }
            let across = (s.x - from.x) * aspect;
            let score = match pick.step {
                PickStep::Nearest => Vec2::new(s.x * aspect, s.y).length(),
                PickStep::Right if across > 1e-4 => across + 0.5 * (s.y - from.y).abs(),
                PickStep::Left if across < -1e-4 => -across + 0.5 * (s.y - from.y).abs(),
                PickStep::Left | PickStep::Right => continue,
            };
            if best.is_some_and(|(b, _)| b <= score) {
                continue;
            }
            if visible(i) {
                best = Some((score, i));
            }
        }
        best.map(|(_, i)| i)
    }

    /// This camera moved part of the way to `goal`: its eye, the point it
    /// looks at and its field of view (and orthographic size) each close
    /// `1 - e^(-rate·dt)` of the gap, the same at any frame rate and never
    /// overshooting. A rate of 0 or less snaps.
    #[must_use]
    pub fn ease_towards(&self, goal: &Self, rate: f32, dt: f32) -> Self {
        let k = if rate <= 0.0 {
            1.0
        } else {
            1.0 - (-rate * dt.max(0.0)).exp()
        };
        let mut out = *goal;
        out.position = self.position.lerp(goal.position, k);
        out.target = self.target.lerp(goal.target, k);
        out.fov_y_degrees = self.fov_y_degrees + (goal.fov_y_degrees - self.fov_y_degrees) * k;
        out.ortho = self.ortho + (goal.ortho - self.ortho) * k;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: f32 = 16.0 / 9.0;

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-3
    }

    #[test]
    fn points_land_where_the_screen_shows_them() {
        let cam = Camera3D::new(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO);
        assert_eq!(cam.to_view(Vec3::ZERO, WIDE), Some(Vec2::ZERO));
        assert!(
            cam.to_view(Vec3::new(0.0, 0.0, 11.0), WIDE).is_none(),
            "behind"
        );
        // The top edge: tan(30°) · 10 m up.
        let top = cam
            .to_view(Vec3::new(0.0, 30_f32.to_radians().tan() * 10.0, 0.0), WIDE)
            .unwrap();
        assert!((top.y - 1.0).abs() < 1e-4 && top.x.abs() < 1e-6, "{top:?}");
        let right = cam.to_view(Vec3::new(2.0, 0.0, 0.0), WIDE).unwrap();
        assert!(right.x > 0.0 && right.x < 1.0, "{right:?}");
        // It agrees with the projection rendering uses.
        let p = Vec3::new(1.5, -0.7, -3.0);
        let ndc = cam.view_proj((1600, 900)).project_point3(p);
        let s = cam.to_view(p, WIDE).unwrap();
        assert!(
            (ndc.x - s.x).abs() < 1e-4 && (ndc.y - s.y).abs() < 1e-4,
            "{ndc:?} {s:?}"
        );
        let mut flat = cam;
        flat.ortho = 5.0;
        let s = flat.to_view(Vec3::new(0.0, 5.0, -50.0), 1.0).unwrap();
        assert!((s.y - 1.0).abs() < 1e-5);
    }

    #[test]
    fn a_group_stays_in_frame() {
        let cam = Camera3D::new(Vec3::new(0.0, 5.0, 10.0), Vec3::ZERO);
        let group = [
            GroupTarget::at(Vec3::new(-6.0, 0.0, 0.0)),
            GroupTarget::at(Vec3::new(6.0, 0.0, 0.0)),
        ];
        let framed = cam.frame_group(&group, &GroupFraming::default(), WIDE);
        assert!(close(framed.target, Vec3::ZERO));
        // The same way as before, farther back.
        let before = (cam.target - cam.position).normalize();
        let after = (framed.target - framed.position).normalize();
        assert!(close(before, after));
        for t in &group {
            let s = framed.to_view(t.position, WIDE).unwrap();
            assert!(s.x.abs() < 0.9 && s.y.abs() < 0.9, "{s:?}");
        }
        // Closer together, closer in, but not past the limit.
        let near = [
            GroupTarget::at(Vec3::new(-0.2, 0.0, 0.0)),
            GroupTarget::at(Vec3::new(0.2, 0.0, 0.0)),
        ];
        let close_in = cam.frame_group(&near, &GroupFraming::default(), WIDE);
        assert!((close_in.position.distance(close_in.target) - 3.0).abs() < 1e-4);
        // Weights pull the centre; a direction is kept.
        let lock = [
            GroupTarget::at(Vec3::ZERO),
            GroupTarget {
                weight: 0.5,
                ..GroupTarget::at(Vec3::new(0.0, 0.0, -9.0))
            },
        ];
        let framing = GroupFraming {
            direction: Some(Vec3::new(0.0, 0.0, -1.0)),
            ..GroupFraming::default()
        };
        let locked = cam.frame_group(&lock, &framing, WIDE);
        assert!(close(locked.target, Vec3::new(0.0, 0.0, -3.0)));
        assert!(locked.position.x.abs() < 1e-5 && locked.position.z > 0.0);
        assert_eq!(cam.frame_group(&[], &framing, WIDE), cam);
        // Orthographic: it widens instead of backing off.
        let mut flat = cam;
        flat.ortho = 2.0;
        let flat = flat.frame_group(&group, &GroupFraming::default(), WIDE);
        assert!(flat.ortho > 7.0, "{}", flat.ortho);
    }

    #[test]
    fn picks_the_middle_and_steps_left_and_right() {
        let cam = Camera3D::new(Vec3::new(0.0, 1.0, 10.0), Vec3::new(0.0, 1.0, 0.0));
        let foes = [
            Vec3::new(-3.0, 1.0, 0.0),
            Vec3::new(0.5, 1.0, 0.0),
            Vec3::new(4.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 20.0), // behind
            Vec3::new(60.0, 1.0, 0.0), // off screen
        ];
        let all = |_| true;
        let pick = |p: TargetPick| cam.pick_target(&foes, WIDE, &p, all);
        assert_eq!(pick(TargetPick::default()), Some(1));
        let from = |current, step| TargetPick {
            current: Some(current),
            step,
            ..TargetPick::default()
        };
        assert_eq!(pick(from(1, PickStep::Right)), Some(2));
        assert_eq!(pick(from(1, PickStep::Left)), Some(0));
        assert_eq!(
            pick(from(2, PickStep::Right)),
            None,
            "nothing further right"
        );
        assert_eq!(pick(from(0, PickStep::Right)), Some(1));
        // Out of sight, too far, outside the angle.
        assert_eq!(
            cam.pick_target(&foes, WIDE, &TargetPick::default(), |i| i != 1),
            Some(0)
        );
        let near = TargetPick {
            max_distance: Some(10.2),
            ..TargetPick::default()
        };
        assert_eq!(pick(near), Some(1));
        let narrow = TargetPick {
            max_angle: Some(10.0),
            ..TargetPick::default()
        };
        assert_eq!(cam.pick_target(&foes, WIDE, &narrow, |i| i != 1), None);
        let wide = TargetPick {
            max_angle: Some(170.0),
            ..TargetPick::default()
        };
        assert_eq!(cam.pick_target(&foes, WIDE, &wide, |i| i == 4), Some(4));
        assert_eq!(
            cam.pick_target(&[], WIDE, &TargetPick::default(), all),
            None
        );
    }

    #[test]
    fn easing_slides_the_same_at_any_frame_rate() {
        let a = Camera3D::new(Vec3::ZERO, Vec3::new(0.0, 0.0, -1.0));
        let b = Camera3D::new(Vec3::new(10.0, 0.0, 0.0), Vec3::new(10.0, 0.0, -1.0));
        assert_eq!(a.ease_towards(&b, 0.0, 0.016), b);
        let mut slow = a;
        slow = slow.ease_towards(&b, 4.0, 0.1);
        let mut quick = a;
        for _ in 0..4 {
            quick = quick.ease_towards(&b, 4.0, 0.025);
        }
        assert!((slow.position.x - quick.position.x).abs() < 1e-4);
        assert!(slow.position.x > 0.0 && slow.position.x < 10.0);
    }
}
