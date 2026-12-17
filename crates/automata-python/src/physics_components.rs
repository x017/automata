//! Python bindings for physics components: rigid bodies, colliders, and
//! character controllers.
//!
//! These are plain data holders. The engine reads them when the entity is
//! spawned and drives the simulation; game scripts never touch Rapier.

use automata_physics::{BodyType, CharacterMode};
use pyo3::prelude::*;
use pyo3::types::PyType;

use crate::components::PyTransform;

/// A rigid body: `RigidBody("dynamic" | "static" | "kinematic_velocity" | "kinematic_position")`.
///
/// ```python
/// ball = Entity("ball").add(RigidBody.dynamic()).add(Collider3D.ball(0.5))
/// ```
#[pyclass(name = "RigidBody", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyRigidBody {
    inner: automata_physics::RigidBody,
}

impl PyRigidBody {
    pub(crate) fn inner(&self) -> automata_physics::RigidBody {
        self.inner.clone()
    }

    /// Wraps an engine rigid body for Python (used by scene enumeration).
    pub fn from_inner(inner: automata_physics::RigidBody) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyRigidBody {
    #[new]
    #[pyo3(signature = (
        body_type = "dynamic",
        *,
        gravity_scale = 1.0,
        linear_damping = 0.0,
        angular_damping = 0.0,
        enabled = true,
        lock_position = None,
        lock_rotation = None,
        fast = false,
        max_speed = 0.0,
    ))]
    #[allow(clippy::too_many_arguments, clippy::needless_pass_by_value)] // Python kwargs
    fn new(
        body_type: &str,
        gravity_scale: f32,
        linear_damping: f32,
        angular_damping: f32,
        enabled: bool,
        lock_position: Option<Axes>,
        lock_rotation: Option<Axes>,
        fast: bool,
        max_speed: f32,
    ) -> PyResult<Self> {
        let body_type = parse_body_type(body_type)?;
        if !max_speed.is_finite() || max_speed < 0.0 {
            return Err(pyo3::exceptions::PyValueError::new_err(format!(
                "max_speed is a speed in units per second (0 for no limit), got {max_speed}"
            )));
        }
        Ok(Self {
            inner: automata_physics::RigidBody {
                body_type,
                gravity_scale,
                linear_damping,
                angular_damping,
                enabled,
                lock_position: axes(lock_position.as_ref(), "lock_position")?,
                lock_rotation: axes(lock_rotation.as_ref(), "lock_rotation")?,
                fast,
                max_speed,
            },
        })
    }

    /// A free-moving body affected by gravity.
    #[classmethod]
    fn dynamic(_cls: &Bound<'_, PyType>) -> Self {
        Self {
            inner: automata_physics::RigidBody::dynamic(),
        }
    }

    /// An immovable body (floors, walls).
    #[classmethod]
    fn fixed(_cls: &Bound<'_, PyType>) -> Self {
        Self {
            inner: automata_physics::RigidBody::fixed(),
        }
    }

    /// A kinematic body driven by velocity (moving platforms).
    #[classmethod]
    fn kinematic_velocity(_cls: &Bound<'_, PyType>) -> Self {
        Self {
            inner: automata_physics::RigidBody::kinematic_velocity(),
        }
    }

    /// A kinematic body driven by its transform.
    #[classmethod]
    fn kinematic_position(_cls: &Bound<'_, PyType>) -> Self {
        Self {
            inner: automata_physics::RigidBody::kinematic_position(),
        }
    }

    #[getter]
    fn body_type(&self) -> &'static str {
        match self.inner.body_type {
            BodyType::Dynamic => "dynamic",
            BodyType::Static => "static",
            BodyType::KinematicVelocity => "kinematic_velocity",
            BodyType::KinematicPosition => "kinematic_position",
        }
    }

    /// Which of X, Y, Z it can't move along, e.g. ``"z"`` (``""`` for none).
    #[getter]
    fn lock_position(&self) -> String {
        axes_name(self.inner.lock_position)
    }

    /// Which axes it can't turn around, e.g. ``"xyz"`` (``""`` for none).
    #[getter]
    fn lock_rotation(&self) -> String {
        axes_name(self.inner.lock_rotation)
    }

    /// Checked against walls and moving things along its whole path each
    /// step (continuous collision), for bullets and other quick things.
    #[getter]
    fn fast(&self) -> bool {
        self.inner.fast
    }

    /// The most units per second it can move; 0 for no limit.
    #[getter]
    fn max_speed(&self) -> f32 {
        self.inner.max_speed
    }

    #[getter]
    fn gravity_scale(&self) -> f32 {
        self.inner.gravity_scale
    }

    fn __repr__(&self) -> String {
        let b = &self.inner;
        let mut s = format!("RigidBody({:?}", b.body_type);
        if b.lock_position.contains(&true) {
            let _ = std::fmt::Write::write_fmt(
                &mut s,
                format_args!(", lock_position={:?}", axes_name(b.lock_position)),
            );
        }
        if b.lock_rotation.contains(&true) {
            let _ = std::fmt::Write::write_fmt(
                &mut s,
                format_args!(", lock_rotation={:?}", axes_name(b.lock_rotation)),
            );
        }
        if b.fast {
            s.push_str(", fast=True");
        }
        if b.max_speed > 0.0 {
            let _ = std::fmt::Write::write_fmt(&mut s, format_args!(", max_speed={}", b.max_speed));
        }
        s.push(')');
        s
    }
}

/// Locked axes from Python: a string of axis letters (``"xz"``) or three
/// booleans (``(False, False, True)``).
#[derive(FromPyObject)]
pub(crate) enum Axes {
    Letters(String),
    Flags((bool, bool, bool)),
}

fn axes(value: Option<&Axes>, what: &str) -> PyResult<[bool; 3]> {
    match value {
        None => Ok([false; 3]),
        Some(Axes::Flags((x, y, z))) => Ok([*x, *y, *z]),
        Some(Axes::Letters(letters)) => {
            let mut out = [false; 3];
            for c in letters.chars().filter(|c| !matches!(c, ' ' | ',')) {
                match c.to_ascii_lowercase() {
                    'x' => out[0] = true,
                    'y' => out[1] = true,
                    'z' => out[2] = true,
                    _ => {
                        return Err(pyo3::exceptions::PyValueError::new_err(format!(
                        "{what} takes axis letters like \"xz\" or three booleans, got {letters:?}"
                    )))
                    }
                }
            }
            Ok(out)
        }
    }
}

fn axes_name(flags: [bool; 3]) -> String {
    flags
        .iter()
        .zip(['x', 'y', 'z'])
        .filter_map(|(on, c)| on.then_some(c))
        .collect()
}

/// A one-way direction from Python: `None` for off, else a non-zero vector.
fn one_way_dir(direction: Option<Vec<f32>>, dims: usize) -> PyResult<Option<glam::Vec3>> {
    let Some(d) = direction else {
        return Ok(None);
    };
    let v = match (dims, d.as_slice()) {
        (2, [x, y]) => glam::Vec3::new(*x, *y, 0.0),
        (3, [x, y, z]) => glam::Vec3::new(*x, *y, *z),
        _ => {
            return Err(pyo3::exceptions::PyValueError::new_err(format!(
                "one_way takes a direction of {dims} numbers (the side things land on), got {d:?}"
            )))
        }
    };
    if !v.is_finite() || v.length_squared() < 1e-12 {
        return Err(pyo3::exceptions::PyValueError::new_err(
            "one_way needs a non-zero direction; pass None to make it solid again",
        ));
    }
    Ok(Some(v))
}

/// A surface speed of `dims` numbers.
fn surface_speed_of(speed: &[f32], dims: usize) -> PyResult<glam::Vec3> {
    if speed.len() != dims || speed.iter().any(|x| !x.is_finite()) {
        return Err(pyo3::exceptions::PyValueError::new_err(format!(
            "surface_speed takes {dims} numbers (m/s along the collider's axes), got {speed:?}"
        )));
    }
    Ok(glam::Vec3::new(
        speed[0],
        speed[1],
        speed.get(2).copied().unwrap_or(0.0),
    ))
}

/// `", surface_speed=(x, y, z)"` for a collider's repr (nothing at rest).
fn surface_speed_repr(s: [f32; 3], dims: usize) -> String {
    match s {
        [0.0, 0.0, 0.0] => String::new(),
        [x, y, _] if dims == 2 => format!(", surface_speed=({x}, {y})"),
        [x, y, z] => format!(", surface_speed=({x}, {y}, {z})"),
    }
}

/// `", one_way=(x, y, z)"` for a collider's repr.
fn one_way_repr(dir: Option<[f32; 3]>, dims: usize) -> String {
    match dir {
        None => String::new(),
        Some(d) if dims == 2 => format!(", one_way=({}, {})", d[0], d[1]),
        Some(d) => format!(", one_way=({}, {}, {})", d[0], d[1], d[2]),
    }
}

fn parse_body_type(s: &str) -> PyResult<BodyType> {
    match s {
        "dynamic" => Ok(BodyType::Dynamic),
        "static" | "fixed" => Ok(BodyType::Static),
        "kinematic_velocity" | "kinematic" => Ok(BodyType::KinematicVelocity),
        "kinematic_position" => Ok(BodyType::KinematicPosition),
        other => Err(pyo3::exceptions::PyValueError::new_err(format!(
            "unknown body type {other:?}; expected dynamic, static, kinematic_velocity, or kinematic_position"
        ))),
    }
}

/// A collision layer name, trimmed; `ValueError` for one that's too long
/// or has line breaks.
pub(crate) fn layer_name(name: &str) -> PyResult<String> {
    let name = name.trim();
    if name.chars().count() > 32 || name.contains(['\n', '\r', '\t']) {
        return Err(pyo3::exceptions::PyValueError::new_err(format!(
            "a collision layer name is one line of up to 32 characters, got {name:?}"
        )));
    }
    Ok(name.to_string())
}

/// `", layer=..., collides_with=[...]"` for a collider's repr.
fn layer_repr(layer: &str, with: Option<&Vec<String>>) -> String {
    let mut s = String::new();
    if !layer.is_empty() {
        let _ = std::fmt::Write::write_fmt(&mut s, format_args!(", layer={layer:?}"));
    }
    if let Some(with) = with {
        let _ = std::fmt::Write::write_fmt(&mut s, format_args!(", collides_with={with:?}"));
    }
    s
}

/// A 3D collider: `Collider3D.ball(r)`, `.cuboid(x, y, z)`, `.capsule(hh, r)`.
/// Sizes and the offset are in the entity's own units: it scales with the
/// entity, like its mesh.
#[pyclass(name = "Collider3D", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyCollider3D {
    inner: automata_physics::Collider3D,
}

impl PyCollider3D {
    pub(crate) fn inner(&self) -> automata_physics::Collider3D {
        self.inner.clone()
    }

    /// Wraps an engine collider for Python (used by scene enumeration).
    pub fn from_inner(inner: automata_physics::Collider3D) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyCollider3D {
    /// A spherical collider of the given radius.
    #[classmethod]
    fn ball(_cls: &Bound<'_, PyType>, radius: f32) -> Self {
        Self {
            inner: automata_physics::Collider3D::ball(radius),
        }
    }

    /// A box collider with full extents (x, y, z).
    #[classmethod]
    fn cuboid(_cls: &Bound<'_, PyType>, x: f32, y: f32, z: f32) -> Self {
        Self {
            inner: automata_physics::Collider3D::cuboid(x, y, z),
        }
    }

    /// A capsule collider (Y-aligned) with the given half-height and radius.
    #[classmethod]
    fn capsule(_cls: &Bound<'_, PyType>, half_height: f32, radius: f32) -> Self {
        Self {
            inner: automata_physics::Collider3D::capsule(half_height, radius),
        }
    }

    /// A collider made of a model's exact triangles, built at the entity's
    /// scale. For static scenery (no body, or a static or kinematic one);
    /// on a dynamic body it plays as its convex hull. An empty path means
    /// the entity's own mesh (what its `MeshRenderer` draws).
    #[classmethod]
    #[allow(clippy::needless_pass_by_value)] // pyo3 extracts owned paths
    fn mesh(_cls: &Bound<'_, PyType>, model: std::path::PathBuf) -> Self {
        Self {
            inner: automata_physics::Collider3D::mesh(&model.to_string_lossy()),
        }
    }

    /// A collider shaped like the convex hull of a model's vertices, built
    /// at the entity's scale: the shape for moving bodies a box fits badly.
    #[classmethod]
    #[allow(clippy::needless_pass_by_value)] // pyo3 extracts owned paths
    fn convex_hull(_cls: &Bound<'_, PyType>, model: std::path::PathBuf) -> Self {
        Self {
            inner: automata_physics::Collider3D::convex_hull(&model.to_string_lossy()),
        }
    }

    /// A sensor detects overlaps without producing contact response.
    fn sensor(&self, sensor: bool) -> Self {
        Self {
            inner: self.inner.clone().sensor(sensor),
        }
    }

    /// Set the collider's density (kg/m³).
    fn density(&self, density: f32) -> Self {
        Self {
            inner: self.inner.clone().density(density),
        }
    }

    /// Set the collider's friction.
    fn friction(&self, friction: f32) -> Self {
        Self {
            inner: self.inner.clone().friction(friction),
        }
    }

    /// Set the collider's restitution (bounciness).
    fn restitution(&self, restitution: f32) -> Self {
        Self {
            inner: self.inner.clone().restitution(restitution),
        }
    }

    /// Move the shape's centre away from the entity's origin (local axes,
    /// world units): e.g. up by half its height for a model whose pivot is
    /// at its feet.
    #[pyo3(signature = (x, y, z))]
    fn offset(&self, x: f32, y: f32, z: f32) -> Self {
        Self {
            inner: self.inner.clone().offset([x, y, z]),
        }
    }

    /// Put it on a collision layer (a name from the scene's
    /// ``PhysicsSettings(layers=...)``; ``""`` or ``"Default"`` for the
    /// default one).
    fn layer(&self, name: &str) -> PyResult<Self> {
        Ok(Self {
            inner: self.inner.clone().on_layer(&layer_name(name)?),
        })
    }

    /// Only collide with these layers (and only those whose layer lets
    /// them). ``None`` goes back to whatever its layer collides with.
    #[pyo3(signature = (layers))]
    fn collides_with(&self, layers: Option<Vec<String>>) -> PyResult<Self> {
        let mut inner = self.inner.clone();
        inner.collides_with = match layers {
            Some(names) => Some(
                names
                    .iter()
                    .map(|n| layer_name(n))
                    .collect::<PyResult<_>>()?,
            ),
            None => None,
        };
        Ok(Self { inner })
    }

    /// Make it one-way: things pass through it moving along ``direction``
    /// and land on that side, like a platform you jump up through. The
    /// direction turns with the entity; ``None`` makes it solid again.
    #[pyo3(signature = (direction = Some(vec![0.0, 1.0, 0.0])))]
    fn one_way(&self, direction: Option<Vec<f32>>) -> PyResult<Self> {
        Ok(Self {
            inner: self.inner.clone().one_way(one_way_dir(direction, 3)?),
        })
    }

    /// The one-way direction, or ``None`` for a solid collider.
    #[getter]
    fn one_way_direction(&self) -> Option<Vec<f32>> {
        self.inner.one_way.map(|d| d[..3].to_vec())
    }

    /// Give it a surface speed (m/s, its own axes): what touches it is
    /// carried along, like a conveyor belt or a treadmill. ``(0, 0, 0)``
    /// stops it.
    #[pyo3(signature = (speed))]
    #[allow(clippy::needless_pass_by_value)] // pyo3 extracts owned values
    fn surface_speed(&self, speed: Vec<f32>) -> PyResult<Self> {
        Ok(Self {
            inner: self
                .inner
                .clone()
                .surface_speed(surface_speed_of(&speed, 3)?),
        })
    }

    /// The surface speed (``(0, 0, 0)``: none).
    #[getter]
    fn conveyor_speed(&self) -> (f32, f32, f32) {
        let s = self.inner.surface_speed;
        (s[0], s[1], s[2])
    }

    fn __repr__(&self) -> String {
        format!(
            "Collider3D({:?}{}{}{})",
            self.inner.shape,
            layer_repr(&self.inner.layer, self.inner.collides_with.as_ref()),
            one_way_repr(self.inner.one_way, 3),
            surface_speed_repr(self.inner.surface_speed, 3)
        )
    }
}

/// A 2D collider: `Collider2D.ball(r)`, `.cuboid(x, y)`, `.capsule(hh, r)`,
/// `.polygon(points)`, `.segment(a, b)`, `.polyline(points, closed)` or
/// `.outline(image, size)` (traced from a picture's opaque pixels). It
/// scales with the entity, like its sprite.
#[pyclass(name = "Collider2D", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyCollider2D {
    inner: automata_physics::Collider2D,
}

impl PyCollider2D {
    pub(crate) fn inner(&self) -> automata_physics::Collider2D {
        self.inner.clone()
    }

    /// Wraps an engine collider for Python (used by scene enumeration).
    pub fn from_inner(inner: automata_physics::Collider2D) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyCollider2D {
    /// A circular collider of the given radius.
    #[classmethod]
    fn ball(_cls: &Bound<'_, PyType>, radius: f32) -> Self {
        Self {
            inner: automata_physics::Collider2D::ball(radius),
        }
    }

    /// A box collider with full extents (x, y).
    #[classmethod]
    fn cuboid(_cls: &Bound<'_, PyType>, x: f32, y: f32) -> Self {
        Self {
            inner: automata_physics::Collider2D::cuboid(x, y),
        }
    }

    /// A capsule collider (Y-aligned) with the given half-height and radius.
    #[classmethod]
    fn capsule(_cls: &Bound<'_, PyType>, half_height: f32, radius: f32) -> Self {
        Self {
            inner: automata_physics::Collider2D::capsule(half_height, radius),
        }
    }

    /// A solid polygon through ``points`` (``[(x, y), ...]``, at least 3).
    /// Concave outlines work: they're split into convex parts.
    #[classmethod]
    #[allow(clippy::needless_pass_by_value)] // pyo3 extracts lists as owned Vecs
    fn polygon(_cls: &Bound<'_, PyType>, points: Vec<(f32, f32)>) -> PyResult<Self> {
        checked(automata_physics::Collider2D::polygon(vec2s(&points)))
    }

    /// A thin line from ``a`` to ``b``, for ground, slopes and walls.
    #[classmethod]
    fn segment(_cls: &Bound<'_, PyType>, a: (f32, f32), b: (f32, f32)) -> PyResult<Self> {
        checked(automata_physics::Collider2D::segment(
            glam::Vec2::new(a.0, a.1),
            glam::Vec2::new(b.0, b.1),
        ))
    }

    /// Thin lines through ``points`` (at least 2), and back to the first
    /// when ``closed``: hills, cave walls. Hollow, so for things that
    /// don't fall.
    #[classmethod]
    #[pyo3(signature = (points, closed = false))]
    #[allow(clippy::needless_pass_by_value)] // pyo3 extracts lists as owned Vecs
    fn polyline(_cls: &Bound<'_, PyType>, points: Vec<(f32, f32)>, closed: bool) -> PyResult<Self> {
        checked(automata_physics::Collider2D::polyline(
            vec2s(&points),
            closed,
        ))
    }

    /// A polygon traced round the opaque pixels of ``image`` (a PNG or
    /// JPEG; relative paths resolve like a sprite's), sized and centred
    /// like a sprite of ``size``. ``columns``/``rows``/``frame`` pick one
    /// frame of a sheet; ``alpha`` is how opaque a pixel must be (0 to 1);
    /// ``tolerance`` is how many pixels the outline may cut corners by.
    #[classmethod]
    #[pyo3(signature = (image, size = (1.0, 1.0), *, columns = 1, rows = 1, frame = 0,
                        flip_x = false, flip_y = false, alpha = 0.5, tolerance = 1.0))]
    #[allow(clippy::too_many_arguments)] // Python keyword arguments
    #[allow(clippy::fn_params_excessive_bools)] // Python keyword arguments
    fn outline(
        _cls: &Bound<'_, PyType>,
        image: &str,
        size: (f32, f32),
        columns: u32,
        rows: u32,
        frame: u32,
        flip_x: bool,
        flip_y: bool,
        alpha: f32,
        tolerance: f32,
    ) -> PyResult<Self> {
        let picture = automata_assets::load_image_file(image)
            .map_err(pyo3::exceptions::PyOSError::new_err)?;
        let opts = automata_physics::shapes2d::ImageOutline {
            columns,
            rows,
            frame,
            size: glam::Vec2::new(size.0, size.1),
            flip_x,
            flip_y,
            alpha,
            tolerance,
        };
        let points =
            automata_physics::shapes2d::outline_from_image(&picture, &opts).ok_or_else(|| {
                pyo3::exceptions::PyValueError::new_err(format!(
                    "{image}: frame {frame} has no pixels at least {alpha} opaque"
                ))
            })?;
        checked(automata_physics::Collider2D::polygon(points))
    }

    /// The shape's name: ``"Box"``, ``"Circle"``, ``"Capsule"``,
    /// ``"Polygon"``, ``"Segment"`` or ``"Polyline"``.
    #[getter]
    fn shape(&self) -> &'static str {
        self.inner.shape.label()
    }

    /// A polygon's, segment's (both ends) or polyline's points, else
    /// ``None``.
    #[getter]
    fn points(&self) -> Option<Vec<(f32, f32)>> {
        self.inner
            .shape
            .points()
            .map(|p| p.iter().map(|v| (v.x, v.y)).collect())
    }

    /// Whether a polyline joins its last point to its first.
    #[getter]
    fn closed(&self) -> bool {
        matches!(
            self.inner.shape,
            automata_physics::Shape2D::Polyline { closed: true, .. }
        )
    }

    /// A sensor detects overlaps without producing contact response.
    fn sensor(&self, sensor: bool) -> Self {
        Self {
            inner: self.inner.clone().sensor(sensor),
        }
    }

    /// Set the collider's density.
    fn density(&self, density: f32) -> Self {
        Self {
            inner: self.inner.clone().density(density),
        }
    }

    /// Set the collider's friction.
    fn friction(&self, friction: f32) -> Self {
        Self {
            inner: self.inner.clone().friction(friction),
        }
    }

    /// Set the collider's restitution (bounciness).
    fn restitution(&self, restitution: f32) -> Self {
        Self {
            inner: self.inner.clone().restitution(restitution),
        }
    }

    /// Move the shape's centre away from the entity's origin.
    #[pyo3(signature = (x, y))]
    fn offset(&self, x: f32, y: f32) -> Self {
        Self {
            inner: self.inner.clone().offset([x, y, 0.0]),
        }
    }

    /// Put it on a collision layer (a name from the scene's
    /// ``PhysicsSettings(layers=...)``; ``""`` or ``"Default"`` for the
    /// default one).
    fn layer(&self, name: &str) -> PyResult<Self> {
        Ok(Self {
            inner: self.inner.clone().on_layer(&layer_name(name)?),
        })
    }

    /// Only collide with these layers (and only those whose layer lets
    /// them). ``None`` goes back to whatever its layer collides with.
    #[pyo3(signature = (layers))]
    fn collides_with(&self, layers: Option<Vec<String>>) -> PyResult<Self> {
        let mut inner = self.inner.clone();
        inner.collides_with = match layers {
            Some(names) => Some(
                names
                    .iter()
                    .map(|n| layer_name(n))
                    .collect::<PyResult<_>>()?,
            ),
            None => None,
        };
        Ok(Self { inner })
    }

    /// Make it one-way: things pass through it moving along ``direction``
    /// and land on that side, like a platform you jump up through. The
    /// direction turns with the entity; ``None`` makes it solid again.
    #[pyo3(signature = (direction = Some(vec![0.0, 1.0])))]
    fn one_way(&self, direction: Option<Vec<f32>>) -> PyResult<Self> {
        Ok(Self {
            inner: self.inner.clone().one_way(one_way_dir(direction, 2)?),
        })
    }

    /// The one-way direction, or ``None`` for a solid collider.
    #[getter]
    fn one_way_direction(&self) -> Option<Vec<f32>> {
        self.inner.one_way.map(|d| d[..2].to_vec())
    }

    /// Give it a surface speed (m/s, its own axes): what touches it is
    /// carried along, like a conveyor belt. ``(0, 0)`` stops it.
    #[pyo3(signature = (speed))]
    #[allow(clippy::needless_pass_by_value)] // pyo3 extracts owned values
    fn surface_speed(&self, speed: Vec<f32>) -> PyResult<Self> {
        Ok(Self {
            inner: self
                .inner
                .clone()
                .surface_speed(surface_speed_of(&speed, 2)?),
        })
    }

    /// The surface speed (``(0, 0)``: none).
    #[getter]
    fn conveyor_speed(&self) -> (f32, f32) {
        let s = self.inner.surface_speed;
        (s[0], s[1])
    }

    fn __repr__(&self) -> String {
        let shape = match &self.inner.shape {
            automata_physics::Shape2D::Polygon { points } => {
                format!("Polygon({} points)", points.len())
            }
            automata_physics::Shape2D::Segment { a, b } => {
                format!("Segment(({}, {}), ({}, {}))", a.x, a.y, b.x, b.y)
            }
            automata_physics::Shape2D::Polyline { points, closed } => format!(
                "Polyline({} points{})",
                points.len(),
                if *closed { ", closed" } else { "" }
            ),
            other => format!("{other:?}"),
        };
        format!(
            "Collider2D({}{}{}{})",
            shape,
            layer_repr(&self.inner.layer, self.inner.collides_with.as_ref()),
            one_way_repr(self.inner.one_way, 2),
            surface_speed_repr(self.inner.surface_speed, 2)
        )
    }
}

fn vec2s(points: &[(f32, f32)]) -> Vec<glam::Vec2> {
    points.iter().map(|&(x, y)| glam::Vec2::new(x, y)).collect()
}

/// The collider, or a `ValueError` saying why its shape can't collide.
fn checked(inner: automata_physics::Collider2D) -> PyResult<PyCollider2D> {
    match inner.shape.problem() {
        Some(problem) => Err(pyo3::exceptions::PyValueError::new_err(problem)),
        None => Ok(PyCollider2D { inner }),
    }
}

/// A kinematic character controller component.
///
/// ```python
/// player = (
///     Entity("player")
///     .add(Transform(position=(0, 1, 0)))
///     .add(RigidBody.kinematic_position())
///     .add(Collider3D.capsule(0.5, 0.4))
///     .add(CharacterController(snap_to_ground=0.4))
///     .add(CharacterVelocity((0, 0, 0)))
/// )
/// ```
#[pyclass(name = "CharacterController", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyCharacterController {
    inner: automata_physics::CharacterController,
}

impl PyCharacterController {
    pub(crate) fn inner(&self) -> automata_physics::CharacterController {
        self.inner.clone()
    }

    /// Wraps an engine controller for Python (used by scene enumeration).
    pub fn from_inner(inner: automata_physics::CharacterController) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyCharacterController {
    #[new]
    #[pyo3(signature = (*, mode = "normal", max_slope_climb_angle = std::f32::consts::FRAC_PI_4, min_slope_slide_angle = std::f32::consts::FRAC_PI_6, autostep = None, snap_to_ground = None, offset = 0.05, slide = true))]
    fn new(
        mode: &str,
        max_slope_climb_angle: f32,
        min_slope_slide_angle: f32,
        autostep: Option<f32>,
        snap_to_ground: Option<f32>,
        offset: f32,
        slide: bool,
    ) -> PyResult<Self> {
        let mode = match mode {
            "normal" => CharacterMode::Normal,
            "no_events" => CharacterMode::NoEvents,
            "ghost" => CharacterMode::Ghost,
            other => {
                return Err(pyo3::exceptions::PyValueError::new_err(format!(
                    "unknown mode {other:?}; expected normal, no_events, or ghost"
                )))
            }
        };
        Ok(Self {
            inner: automata_physics::CharacterController {
                mode,
                max_slope_climb_angle,
                min_slope_slide_angle,
                autostep_height: autostep,
                snap_to_ground,
                offset,
                slide,
            },
        })
    }

    fn __repr__(&self) -> String {
        format!("CharacterController({:?})", self.inner.mode)
    }
}

/// Velocity for a character controller: `CharacterVelocity((vx, vy, vz))`.
///
/// Set a new value each frame (the engine does not clear it):
/// `player.get(CharacterVelocity).velocity = (2, 0, 0)`.
#[pyclass(name = "CharacterVelocity", module = "automata._core")]
#[derive(Debug, Clone)]
pub struct PyCharacterVelocity {
    inner: automata_physics::CharacterVelocity,
}

impl PyCharacterVelocity {
    pub(crate) fn inner(&self) -> automata_physics::CharacterVelocity {
        self.inner
    }

    /// Wraps an engine velocity for Python (used by scene enumeration).
    pub fn from_inner(inner: automata_physics::CharacterVelocity) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyCharacterVelocity {
    #[new]
    #[pyo3(signature = (velocity = (0.0, 0.0, 0.0)))]
    fn new(velocity: (f32, f32, f32)) -> Self {
        Self {
            inner: automata_physics::CharacterVelocity::new(glam::Vec3::new(
                velocity.0, velocity.1, velocity.2,
            )),
        }
    }

    /// The current velocity tuple.
    #[getter]
    fn velocity(&self) -> (f32, f32, f32) {
        let v = self.inner.velocity;
        (v.x, v.y, v.z)
    }

    #[setter]
    fn set_velocity(&mut self, value: (f32, f32, f32)) {
        self.inner.velocity = glam::Vec3::new(value.0, value.1, value.2);
    }

    fn __repr__(&self) -> String {
        format!("CharacterVelocity({:?})", self.inner.velocity)
    }
}

// Keep PyTransform referenced so the module mirrors components.rs imports.
#[allow(dead_code)]
fn _assert_transform_used(_t: &PyTransform) {}
