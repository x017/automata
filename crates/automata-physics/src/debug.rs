//! **Show Colliders**: the physics worlds as coloured lines.
//!
//! [`PhysicsWorld3D::debug_lines`](crate::PhysicsWorld3D::debug_lines) and
//! [`PhysicsWorld2D::debug_lines`](crate::PhysicsWorld2D::debug_lines)
//! outline every collider (Rapier's debug renderer draws the shapes) and
//! list the contact points. Oberon draws them over its view with its
//! gizmo lines; games (`ctx.physics.debug = True`) and Oberon's Play draw
//! them over the frame with [`record_debug_lines`].
//!
//! Colours: the **hue** is the collider's layer (Default green, then cyan,
//! orange, magenta, yellow, blue, red, teal, repeating); the **body type**
//! sets the shade (static dark, dynamic full, kinematic pale); sensors are
//! faint and sleeping bodies dimmed. Contacts are red dots.

use automata_renderer::{DrawList, Sprite, Texture};
use glam::{Mat4, Vec2, Vec3, Vec4};

/// One outline segment, in world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DebugLine {
    /// One end.
    pub a: Vec3,
    /// The other end.
    pub b: Vec3,
    /// Linear RGBA.
    pub color: [f32; 4],
}

/// What a world shows when colliders are shown: outlines and contacts
/// (2D worlds use `z = 0`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DebugLines {
    /// Every collider's outline.
    pub lines: Vec<DebugLine>,
    /// Points where colliders touch.
    pub contacts: Vec<Vec3>,
}

impl DebugLines {
    /// Whether there's nothing to draw.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.contacts.is_empty()
    }
}

/// What kind of body a collider belongs to, for its shade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebugBody {
    /// Doesn't move (also colliders without a body).
    Static,
    /// Moved by physics.
    Dynamic,
    /// Moved by code (characters, platforms).
    Kinematic,
}

/// The hue of each layer (by index; repeats after eight).
pub const LAYER_COLORS: [[f32; 3]; 8] = [
    [0.30, 0.86, 0.42], // Default: green
    [0.25, 0.78, 0.98], // cyan
    [1.00, 0.60, 0.20], // orange
    [0.92, 0.38, 0.88], // magenta
    [0.98, 0.88, 0.28], // yellow
    [0.45, 0.55, 1.00], // blue
    [1.00, 0.36, 0.36], // red
    [0.30, 0.92, 0.78], // teal
];

/// The colour contact points are drawn in.
pub const CONTACT_COLOR: [f32; 4] = [1.0, 0.22, 0.18, 1.0];

/// The colour of a collider on layer `layer` (its index: Default is 0) of
/// a `body`, a sensor or not, asleep or not.
#[must_use]
pub fn debug_color(layer: usize, body: DebugBody, sensor: bool, sleeping: bool) -> [f32; 4] {
    let [r, g, b] = LAYER_COLORS[layer % LAYER_COLORS.len()];
    let (r, g, b) = match body {
        DebugBody::Static => (r * 0.62, g * 0.62, b * 0.62),
        DebugBody::Dynamic => (r, g, b),
        DebugBody::Kinematic => (
            r + (1.0 - r) * 0.45,
            g + (1.0 - g) * 0.45,
            b + (1.0 - b) * 0.45,
        ),
    };
    let mut a = if sensor { 0.45 } else { 1.0 };
    if sleeping {
        a *= 0.35;
    }
    [r, g, b, a]
}

/// The layer index of a collider's membership bits (its lowest bit).
#[must_use]
pub(crate) fn layer_index(memberships: u32) -> usize {
    if memberships == 0 {
        0
    } else {
        memberships.trailing_zeros() as usize
    }
}

/// Pixels across a drawn line.
const LINE_WIDTH: f32 = 1.5;
/// Pixels across a contact dot.
const DOT_SIZE: f32 = 5.0;

/// `p` through `view_proj` as `(x, y, z, w)` clip coordinates.
fn clip(view_proj: &Mat4, p: Vec3) -> Vec4 {
    *view_proj * p.extend(1.0)
}

/// Clip coordinates to screen pixels (top-left origin, `+y` down).
fn to_pixels(c: Vec4, size: Vec2) -> Vec2 {
    let ndc = c.truncate().truncate() / c.w;
    Vec2::new((ndc.x * 0.5 + 0.5) * size.x, (0.5 - ndc.y * 0.5) * size.y)
}

/// The segment `a`–`b` in screen pixels, clipped to what's in front of
/// the camera; `None` when it's all behind.
#[must_use]
pub fn project_segment(view_proj: &Mat4, a: Vec3, b: Vec3, size: Vec2) -> Option<(Vec2, Vec2)> {
    // Keep a sliver in front of the eye (w > 0) so the division is safe.
    const NEAR_W: f32 = 1e-3;
    let (mut ca, mut cb) = (clip(view_proj, a), clip(view_proj, b));
    match (ca.w > NEAR_W, cb.w > NEAR_W) {
        (false, false) => return None,
        (true, false) => cb = ca + (cb - ca) * ((ca.w - NEAR_W) / (ca.w - cb.w)),
        (false, true) => ca = cb + (ca - cb) * ((cb.w - NEAR_W) / (cb.w - ca.w)),
        (true, true) => {}
    }
    let (pa, pb) = (to_pixels(ca, size), to_pixels(cb, size));
    // Way off screen (a huge terrain edge seen edge-on): skip it rather
    // than make a quad the GPU can't place precisely.
    let far = 256.0 * size.max_element().max(1.0);
    if !pa.is_finite() || !pb.is_finite() || pa.abs().max(pb.abs()).max_element() > far {
        return None;
    }
    Some((pa, pb))
}

/// A screen-pixel line as a thin turned quad.
fn line_sprite(white: &Texture, a: Vec2, b: Vec2, color: [f32; 4], width: f32) -> Option<Sprite> {
    let d = b - a;
    let len = d.length();
    if len < 0.25 {
        return None;
    }
    Some(
        Sprite::new(white.clone())
            .position((a + b) * 0.5)
            .size(Vec2::new(len + width * 0.5, width))
            .rotation(crate::det::atan2(d.y, d.x))
            .color(color),
    )
}

/// Draws `world3d` (through the frame's 3D camera) and `world2d` (through
/// its 2D view, as sprites are) over the frame `draw` holds, as screen
/// sprites made from `white` (a 1×1 white texture), under any HUD already
/// added. Call after the scene is recorded, so the cameras are known.
/// Returns the sprites added.
pub fn record_debug_lines(
    draw: &mut DrawList,
    size: (u32, u32),
    white: &Texture,
    world3d: &DebugLines,
    world2d: &DebugLines,
) -> usize {
    let px = Vec2::new(size.0.max(1) as f32, size.1.max(1) as f32);
    let view3 = draw.camera_3d().unwrap_or_default().view_proj(size);
    let view2 = draw
        .sprite_view()
        .or_else(|| draw.camera_2d().map(|c| c.view_proj(size)))
        .unwrap_or_else(|| {
            // No 2D camera: world sprites are in screen pixels.
            glam::camera::rh::proj::directx::orthographic(0.0, px.x, px.y, 0.0, -1.0, 1.0)
        });
    let mut sprites = Vec::new();
    for (lines, view) in [(world3d, view3), (world2d, view2)] {
        for l in &lines.lines {
            if let Some((a, b)) = project_segment(&view, l.a, l.b, px) {
                sprites.extend(line_sprite(white, a, b, l.color, LINE_WIDTH));
            }
        }
        for &p in &lines.contacts {
            let c = clip(&view, p);
            if c.w <= 1e-3 {
                continue;
            }
            let at = to_pixels(c, px);
            if at.x < -DOT_SIZE
                || at.y < -DOT_SIZE
                || at.x > px.x + DOT_SIZE
                || at.y > px.y + DOT_SIZE
            {
                continue;
            }
            sprites.push(
                Sprite::new(white.clone())
                    .position(at)
                    .size(Vec2::splat(DOT_SIZE))
                    .color(CONTACT_COLOR),
            );
        }
    }
    let n = sprites.len();
    draw.screen_sprites_under(sprites);
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use automata_renderer::Camera3D;

    #[test]
    fn colours_follow_layer_body_sensor_and_sleep() {
        let dynamic = debug_color(0, DebugBody::Dynamic, false, false);
        let fixed = debug_color(0, DebugBody::Static, false, false);
        let kinematic = debug_color(0, DebugBody::Kinematic, false, false);
        assert!(fixed[1] < dynamic[1] && dynamic[0] < kinematic[0]);
        assert_ne!(debug_color(1, DebugBody::Dynamic, false, false), dynamic);
        assert_eq!(debug_color(8, DebugBody::Dynamic, false, false), dynamic);
        assert!(debug_color(0, DebugBody::Dynamic, true, false)[3] < 0.5);
        assert!(debug_color(0, DebugBody::Dynamic, false, true)[3] < 0.5);
        assert_eq!(layer_index(0b100), 2);
        assert_eq!(layer_index(0), 0);
    }

    #[test]
    fn segments_project_and_clip_at_the_eye() {
        let size = (800, 600);
        let cam = Camera3D {
            position: Vec3::new(0.0, 0.0, 5.0),
            target: Vec3::ZERO,
            ..Camera3D::default()
        };
        let vp = cam.view_proj(size);
        let px = Vec2::new(800.0, 600.0);
        let (a, b) = project_segment(&vp, Vec3::new(-1.0, 0.0, 0.0), Vec3::X, px).unwrap();
        assert!((a.y - 300.0).abs() < 1e-3 && (b.y - 300.0).abs() < 1e-3);
        assert!(a.x < 400.0 && b.x > 400.0);
        // Up is up the screen.
        let (_, up) = project_segment(&vp, Vec3::ZERO, Vec3::Y, px).unwrap();
        assert!(up.y < 300.0);
        // Behind the eye: gone; crossing it: cut short.
        let behind = Vec3::new(0.0, 0.0, 6.0);
        assert!(project_segment(&vp, behind, behind + Vec3::X, px).is_none());
        assert!(project_segment(&vp, Vec3::ZERO, Vec3::new(0.0, 0.1, 50.0), px).is_some());
    }
}
