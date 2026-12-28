//! Cameras producing view-projection matrices for rendering.
//!
//! Conventions: right-handed world space, +Y up, view space looks down -Z.
//! Projection matrices use wgpu's NDC convention (Z in `[0, 1]`, Y up) via
//! `glam::camera::rh::proj::directx`.

use glam::camera::rh::{proj::directx, view};
use glam::{Mat4, Vec2, Vec3};

/// A 2D orthographic camera.
///
/// The view is centered on [`Self::center`] and spans
/// `2 × half_height` world units vertically; the horizontal span follows the
/// viewport's aspect ratio. World space has +Y up.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Camera2D {
    /// Center of the view in world units.
    pub center: Vec2,
    /// Half of the vertical view extent, in world units.
    pub half_height: f32,
}

impl Camera2D {
    /// Creates a 2D camera centered at `center` with the given vertical
    /// half-extent.
    #[must_use]
    pub fn new(center: Vec2, half_height: f32) -> Self {
        Self {
            center,
            half_height,
        }
    }

    /// The view-projection matrix for a viewport of `size` pixels.
    #[must_use]
    pub fn view_proj(&self, viewport: (u32, u32)) -> Mat4 {
        let aspect = viewport.0 as f32 / viewport.1.max(1) as f32;
        let half_width = self.half_height * aspect;
        directx::orthographic(
            self.center.x - half_width,
            self.center.x + half_width,
            self.center.y - self.half_height,
            self.center.y + self.half_height,
            -1.0,
            1.0,
        )
    }
}

/// A 3D camera: perspective, or orthographic when `ortho` is set.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Camera3D {
    /// Camera position in world space.
    pub position: Vec3,
    /// The point the camera looks at.
    pub target: Vec3,
    /// The up direction. Must be normalized and not parallel to the view
    /// direction.
    pub up: Vec3,
    /// Vertical field of view, in degrees.
    pub fov_y_degrees: f32,
    /// Near clip plane distance.
    pub near: f32,
    /// Far clip plane distance.
    pub far: f32,
    /// Orthographic: half the vertical view extent in world units (no
    /// perspective; `fov_y_degrees` is unused). 0 is a perspective camera.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ortho: f32,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_zero(v: &f32) -> bool {
    *v <= 0.0
}

impl Camera3D {
    /// Creates a camera at `position` looking at `target`, with a 60°
    /// vertical field of view and clip planes at 0.1 and 1000.
    #[must_use]
    pub fn new(position: Vec3, target: Vec3) -> Self {
        Self {
            position,
            target,
            up: Vec3::Y,
            fov_y_degrees: 60.0,
            near: 0.1,
            far: 1000.0,
            ortho: 0.0,
        }
    }

    /// The view-projection matrix for a viewport of `size` pixels.
    #[must_use]
    pub fn view_proj(&self, viewport: (u32, u32)) -> Mat4 {
        let aspect = viewport.0 as f32 / viewport.1.max(1) as f32;
        let view = view::look_at_mat4(self.position, self.target, self.up);
        let proj = if self.ortho > 0.0 {
            let (h, w) = (self.ortho, self.ortho * aspect);
            directx::orthographic(-w, w, -h, h, self.near, self.far)
        } else {
            directx::perspective(self.fov_y_degrees.to_radians(), aspect, self.near, self.far)
        };
        proj * view
    }

    /// The view-projection for a viewport `size` pixels, nudged by `jitter`
    /// pixels: what a temporal resolve needs to get a fresh sample of every
    /// edge each frame (see [`crate::taa::jitter`] for the offset).
    ///
    /// The nudge is a translation in clip space, so `jitter` of `[0.0, 0.0]`
    /// gives exactly [`Camera3D::view_proj`].
    #[must_use]
    pub fn view_proj_jittered(&self, viewport: (u32, u32), jitter: [f32; 2]) -> Mat4 {
        let base = self.view_proj(viewport);
        if jitter == [0.0, 0.0] {
            return base;
        }
        let width = viewport.0.max(1) as f32;
        let height = viewport.1.max(1) as f32;
        // Clip x and y are divided by w to reach NDC, so moving them by one
        // unit moves the image by 1/w; y is flipped (NDC points up).
        let offset = Vec3::new(2.0 * jitter[0] / width, -2.0 * jitter[1] / height, 0.0);
        Mat4::from_translation(offset) * base
    }
}

impl Camera3D {
    /// Whether any of a sphere at `center` (world space) of `radius` can be
    /// in view through a viewport `aspect` (width / height) wide. Errs
    /// towards yes: a sphere near a corner of the view may count as seen.
    #[must_use]
    pub fn sees_sphere(&self, center: Vec3, radius: f32, aspect: f32) -> bool {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a ratio
        let width = (aspect.clamp(0.05, 20.0) * 1024.0).round() as u32;
        sphere_in_frustum(&self.view_proj((width.max(1), 1024)), center, radius)
    }
}

/// Whether a sphere at `center` of `radius` touches the frustum of
/// `view_proj` (wgpu's NDC, z in 0..1): it's not wholly outside any of
/// the six planes.
#[must_use]
pub(crate) fn sphere_in_frustum(view_proj: &Mat4, center: Vec3, radius: f32) -> bool {
    let m = view_proj.transpose();
    let (r0, r1, r2, r3) = (m.x_axis, m.y_axis, m.z_axis, m.w_axis);
    let planes = [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r2, r3 - r2];
    let p = center.extend(1.0);
    planes.iter().all(|plane| {
        let normal = plane.truncate().length();
        normal <= 0.0 || plane.dot(p) / normal >= -radius.max(0.0)
    })
}

impl Default for Camera3D {
    /// A camera at `(0, 0, 5)` looking at the origin — useful as a fallback
    /// when a frame draws meshes without setting a camera.
    fn default() -> Self {
        Self::new(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO)
    }
}

/// The implicit 2D camera used when a frame draws sprites without setting
/// one: one world unit per pixel, origin at the top-left corner, +Y down.
pub(crate) fn screen_space_camera(viewport: (u32, u32)) -> Mat4 {
    directx::orthographic(0.0, viewport.0 as f32, viewport.1 as f32, 0.0, -1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEWPORT: (u32, u32) = (1600, 900);

    #[test]
    fn spheres_in_and_out_of_view() {
        let camera = Camera3D::new(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO);
        assert!(camera.sees_sphere(Vec3::ZERO, 0.5, 16.0 / 9.0));
        // Behind the camera, and far off to the side.
        assert!(!camera.sees_sphere(Vec3::new(0.0, 0.0, 9.0), 1.0, 16.0 / 9.0));
        assert!(!camera.sees_sphere(Vec3::new(40.0, 0.0, 0.0), 1.0, 16.0 / 9.0));
        // Just off the side, but big enough to reach in.
        assert!(camera.sees_sphere(Vec3::new(7.0, 0.0, 0.0), 4.0, 16.0 / 9.0));
        // A wider view sees further to the side.
        let side = Vec3::new(5.0, 0.0, 0.0);
        assert!(!camera.sees_sphere(side, 0.1, 1.0));
        assert!(camera.sees_sphere(side, 0.1, 3.0));
        // Past the far plane.
        assert!(!camera.sees_sphere(Vec3::new(0.0, 0.0, -2000.0), 1.0, 1.0));
    }

    #[test]
    fn jitter_moves_the_image_by_its_pixels() {
        let camera = Camera3D::new(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO);
        let size = (200u32, 100u32);
        let plain = camera.view_proj(size);
        assert_eq!(camera.view_proj_jittered(size, [0.0, 0.0]), plain);

        // Half a pixel right and a quarter of one down: x moves by
        // 2 * 0.5 / 200 in NDC, y by 2 * -0.25 / 100 (NDC y points up).
        let jittered = camera.view_proj_jittered(size, [0.5, -0.25]);
        let at = Vec3::ZERO;
        let (a, b) = (plain * at.extend(1.0), jittered * at.extend(1.0));
        assert!((b.x / b.w - a.x / a.w - 0.005).abs() < 1e-6);
        assert!((b.y / b.w - a.y / a.w - 0.005).abs() < 1e-6);
        // Depth is untouched by the nudge.
        assert!((b.z / b.w - a.z / a.w).abs() < 1e-6);
    }

    #[test]
    fn camera_3d_looks_down_minus_z() {
        // Points straight ahead of the camera project to the NDC center.
        let camera = Camera3D::new(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO);
        let ndc = camera.view_proj(VIEWPORT).project_point3(Vec3::ZERO);
        assert!(
            ndc.x.abs() < 1e-5 && ndc.y.abs() < 1e-5,
            "target should be centered: {ndc:?}"
        );
        assert!(
            (0.0..=1.0).contains(&ndc.z),
            "wgpu NDC z must be in [0, 1]: {ndc:?}"
        );
    }

    #[test]
    fn camera_3d_near_plane_maps_to_zero_depth() {
        let camera = Camera3D::new(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO);
        let point_on_near_plane = Vec3::new(0.0, 0.0, 5.0 - camera.near);
        let ndc = camera
            .view_proj(VIEWPORT)
            .project_point3(point_on_near_plane);
        assert!(
            ndc.z.abs() < 1e-4,
            "near plane should map to depth 0 in wgpu NDC: {ndc:?}"
        );
    }

    #[test]
    fn camera_2d_centers_its_center() {
        let camera = Camera2D::new(Vec2::new(100.0, 50.0), 10.0);
        let ndc = camera
            .view_proj(VIEWPORT)
            .project_point3(Vec3::new(100.0, 50.0, 0.0));
        assert!(ndc.x.abs() < 1e-5 && ndc.y.abs() < 1e-5, "{ndc:?}");
    }

    #[test]
    fn camera_2d_respects_aspect_ratio() {
        let camera = Camera2D::new(Vec2::ZERO, 10.0);
        let vp = camera.view_proj(VIEWPORT);
        // The top edge (y = +half_height) maps to NDC y = +1.
        let top = vp.project_point3(Vec3::new(0.0, 10.0, 0.0));
        assert!((top.y - 1.0).abs() < 1e-5, "{top:?}");
        // The right edge spans half_width = half_height * aspect.
        let right = vp.project_point3(Vec3::new(10.0 * (1600.0 / 900.0), 0.0, 0.0));
        assert!((right.x - 1.0).abs() < 1e-4, "{right:?}");
    }

    #[test]
    fn screen_space_maps_pixels_top_left_origin() {
        let vp = screen_space_camera((800, 600));
        let origin = vp.project_point3(Vec3::ZERO);
        assert!((origin.x + 1.0).abs() < 1e-5 && (origin.y - 1.0).abs() < 1e-5);
        let corner = vp.project_point3(Vec3::new(800.0, 600.0, 0.0));
        assert!((corner.x - 1.0).abs() < 1e-5 && (corner.y + 1.0).abs() < 1e-5);
    }
}
