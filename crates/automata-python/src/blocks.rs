//! Blockout bindings: `at.Block` and `at.BlockFace`.
//!
//! ```python
//! wall = at.Entity("Wall", at.Transform(position=(0, 1.5, 0)),
//!                  at.Block("box", size=(8, 3, 0.5)))
//! door = at.Entity("Door", at.Transform(position=(0, 1, 0)),
//!                  at.Block("box", size=(1.2, 2, 1), subtract=True))
//! ```

use std::collections::HashMap;

use automata_scene::{Block, BlockFace, BlockKind, BlockSide};
use glam::{Mat4, Vec3};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

/// How one side of a block looks: its own material and where its texture
/// sits. ``offset`` slides the texture in repeats; ``scale`` 2 makes it
/// twice as big.
#[pyclass(name = "BlockFace", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyBlockFace {
    pub(crate) inner: BlockFace,
}

#[pymethods]
impl PyBlockFace {
    #[new]
    #[pyo3(signature = (material="", offset=(0.0, 0.0), scale=1.0))]
    fn new(material: &str, offset: (f32, f32), scale: f32) -> PyResult<Self> {
        if !(scale.is_finite() && scale > 0.0) {
            return Err(PyValueError::new_err(format!(
                "scale must be a positive number, not {scale}"
            )));
        }
        if !(offset.0.is_finite() && offset.1.is_finite()) {
            return Err(PyValueError::new_err("offset must be finite numbers"));
        }
        Ok(Self {
            inner: BlockFace {
                material: material.to_owned(),
                uv_offset: [offset.0, offset.1],
                uv_scale: scale,
            },
        })
    }

    /// The side's material file ("" uses the entity's own look).
    #[getter]
    fn material(&self) -> String {
        self.inner.material.clone()
    }

    /// The texture's offset, in repeats.
    #[getter]
    fn offset(&self) -> (f32, f32) {
        (self.inner.uv_offset[0], self.inner.uv_offset[1])
    }

    /// The texture's scale.
    #[getter]
    fn scale(&self) -> f32 {
        self.inner.uv_scale
    }

    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other
            .cast::<Self>()
            .is_ok_and(|o| o.get().inner == self.inner)
    }

    fn __repr__(&self) -> String {
        format!(
            "BlockFace(material={:?}, offset={:?}, scale={})",
            self.inner.material,
            self.offset(),
            self.inner.uv_scale
        )
    }
}

fn side(name: &str) -> PyResult<BlockSide> {
    BlockSide::from_name(name).ok_or_else(|| {
        PyValueError::new_err(format!(
            "unknown block side {name:?}; expected right, left, top, bottom, front or back"
        ))
    })
}

/// A blockout shape centred on its entity: ``"box"``, ``"wedge"`` (a ramp,
/// high at the back), ``"stairs"``, ``"cylinder"`` or ``"arch"``, ``size``
/// metres across (each shape's own default when left out).
///
/// It draws with the entity's ``MeshRenderer`` colour and material (plain
/// grey without one) and collides as static scenery unless
/// ``collider=False``. A ``subtract=True`` block draws nothing: it cuts its
/// shape out of the blocks it overlaps, for doors and windows. Textures
/// are placed in the world, one repeat every ``tile`` metres, so they line
/// up across blocks; ``faces`` gives sides their own look:
///
/// ```python
/// at.Block("box", size=(6, 0.5, 6), faces={"top": at.BlockFace("grass.mat.ron")})
/// ```
///
/// Blocks are baked to triangles once, when the scene loads (or the entity
/// spawns): nothing is rebuilt while the game runs.
#[pyclass(name = "Block", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyBlock {
    pub(crate) inner: Block,
}

#[pymethods]
#[allow(clippy::needless_pass_by_value)] // pyo3 hands over owned maps
impl PyBlock {
    #[new]
    #[pyo3(signature = (
        kind="box", size=None, *, steps=6, sides=16, thickness=0.5, subtract=false,
        collider=true, tile=1.0, world_uv=true, faces=None
    ))]
    #[allow(clippy::too_many_arguments, clippy::fn_params_excessive_bools)]
    fn new(
        kind: &str,
        size: Option<(f32, f32, f32)>,
        steps: u32,
        sides: u32,
        thickness: f32,
        subtract: bool,
        collider: bool,
        tile: f32,
        world_uv: bool,
        faces: Option<HashMap<String, PyRef<'_, PyBlockFace>>>,
    ) -> PyResult<Self> {
        let base = BlockKind::from_name(kind).ok_or_else(|| {
            PyValueError::new_err(format!(
                "unknown block kind {kind:?}; expected box, wedge, stairs, cylinder or arch"
            ))
        })?;
        let kind = match base {
            BlockKind::Stairs { .. } => {
                if !(1..=automata_scene::blocks::MAX_BLOCK_STEPS).contains(&steps) {
                    return Err(PyValueError::new_err(format!(
                        "steps must be 1 to {}, not {steps}",
                        automata_scene::blocks::MAX_BLOCK_STEPS
                    )));
                }
                BlockKind::Stairs { steps }
            }
            BlockKind::Cylinder { .. } | BlockKind::Arch { .. } => {
                let least = if matches!(base, BlockKind::Arch { .. }) {
                    4
                } else {
                    3
                };
                if !(least..=automata_scene::blocks::MAX_BLOCK_SIDES).contains(&sides) {
                    return Err(PyValueError::new_err(format!(
                        "sides must be {least} to {}, not {sides}",
                        automata_scene::blocks::MAX_BLOCK_SIDES
                    )));
                }
                if let BlockKind::Arch { .. } = base {
                    if !(thickness.is_finite() && thickness > 0.0) {
                        return Err(PyValueError::new_err(format!(
                            "thickness must be a positive number, not {thickness}"
                        )));
                    }
                    BlockKind::Arch { thickness, sides }
                } else {
                    BlockKind::Cylinder { sides }
                }
            }
            other => other,
        };
        let size = match size {
            Some((x, y, z)) => {
                let v = Vec3::new(x, y, z);
                if !(v.is_finite() && v.cmpgt(Vec3::ZERO).all()) {
                    return Err(PyValueError::new_err(format!(
                        "size must be three positive numbers, not ({x}, {y}, {z})"
                    )));
                }
                v
            }
            None => kind.default_size(),
        };
        if !(tile.is_finite() && tile > 0.0) {
            return Err(PyValueError::new_err(format!(
                "tile must be a positive number, not {tile}"
            )));
        }
        let mut inner = Block {
            subtract,
            collider,
            tile,
            world_uv,
            ..Block::new(kind, size)
        };
        for (name, face) in faces.iter().flatten() {
            inner.faces[side(name)?.index()] = face.inner.clone();
        }
        Ok(Self { inner })
    }

    /// The shape: "box", "wedge", "stairs", "cylinder" or "arch".
    #[getter]
    fn kind(&self) -> String {
        self.inner.kind.label().to_ascii_lowercase()
    }

    /// Width, height and depth in metres.
    #[getter]
    fn size(&self) -> (f32, f32, f32) {
        self.inner.size.into()
    }

    /// A staircase's steps (None for other shapes).
    #[getter]
    fn steps(&self) -> Option<u32> {
        match self.inner.kind {
            BlockKind::Stairs { steps } => Some(steps),
            _ => None,
        }
    }

    /// A cylinder's or arch's sides (None for other shapes).
    #[getter]
    fn sides(&self) -> Option<u32> {
        match self.inner.kind {
            BlockKind::Cylinder { sides } | BlockKind::Arch { sides, .. } => Some(sides),
            _ => None,
        }
    }

    /// An arch's wall thickness in metres (None for other shapes).
    #[getter]
    fn thickness(&self) -> Option<f32> {
        match self.inner.kind {
            BlockKind::Arch { thickness, .. } => Some(thickness),
            _ => None,
        }
    }

    /// Whether it cuts instead of adding.
    #[getter]
    fn subtract(&self) -> bool {
        self.inner.subtract
    }

    /// Whether it collides as static scenery.
    #[getter]
    fn collider(&self) -> bool {
        self.inner.collider
    }

    /// Metres per texture repeat.
    #[getter]
    fn tile(&self) -> f32 {
        self.inner.tile
    }

    /// Whether textures are placed in the world (True) or on the block.
    #[getter]
    fn world_uv(&self) -> bool {
        self.inner.world_uv
    }

    /// The sides with a look of their own, by name.
    #[getter]
    fn faces(&self) -> HashMap<String, PyBlockFace> {
        BlockSide::ALL
            .into_iter()
            .filter(|s| !self.inner.faces[s.index()].is_default())
            .map(|s| {
                let face = PyBlockFace {
                    inner: self.inner.faces[s.index()].clone(),
                };
                (s.label().to_ascii_lowercase(), face)
            })
            .collect()
    }

    /// The look of one side ("top", "front", ...).
    fn face(&self, side_name: &str) -> PyResult<PyBlockFace> {
        Ok(PyBlockFace {
            inner: self.inner.faces[side(side_name)?.index()].clone(),
        })
    }

    /// This block with ``face`` on ``side``.
    fn with_face(&self, side_name: &str, face: PyRef<'_, PyBlockFace>) -> PyResult<Self> {
        Ok(Self {
            inner: self
                .inner
                .clone()
                .with_face(side(side_name)?, face.inner.clone()),
        })
    }

    /// How many triangles the block bakes to on its own (before any cuts).
    fn triangle_count(&self) -> usize {
        self.inner.bake(Mat4::IDENTITY, &[]).triangles.len()
    }

    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other
            .cast::<Self>()
            .is_ok_and(|o| o.get().inner == self.inner)
    }

    fn __repr__(&self) -> String {
        let s = self.inner.size;
        format!(
            "Block({:?}, size=({}, {}, {}){})",
            self.kind(),
            s.x,
            s.y,
            s.z,
            if self.inner.subtract {
                ", subtract=True"
            } else {
                ""
            }
        )
    }
}
