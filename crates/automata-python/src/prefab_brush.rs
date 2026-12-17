//! Prefab brush bindings: `at.PrefabBrush`.
//!
//! ```python
//! rocks = at.Entity("Rocks", at.Transform(),
//!                   at.PrefabBrush(["prefabs/rock.prefab", ("prefabs/boulder.prefab", 0.25)],
//!                                  density=0.5, spacing=2.0, align=0.6))
//! ```

use automata_scene::{BrushPrefab, PrefabBrush};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;

/// A palette entry: a path, or a ``(path, weight)`` pair.
fn entry(item: &Bound<'_, PyAny>) -> PyResult<BrushPrefab> {
    let (prefab, weight) = if let Ok(path) = item.extract::<String>() {
        (path, 1.0)
    } else if let Ok(pair) = item.extract::<(String, f32)>() {
        pair
    } else {
        return Err(PyTypeError::new_err(
            "palette entries are prefab paths or (path, weight) pairs",
        ));
    };
    if prefab.is_empty() {
        return Err(PyValueError::new_err("a palette entry needs a prefab path"));
    }
    if !(weight.is_finite() && weight > 0.0) {
        return Err(PyValueError::new_err(format!(
            "weight must be a positive number, not {weight} (for {prefab:?})"
        )));
    }
    Ok(BrushPrefab {
        prefab: prefab.replace('\\', "/"),
        weight,
    })
}

/// Checks `value` lies in `lo..=hi`.
fn within(name: &str, value: f32, lo: f32, hi: f32) -> PyResult<f32> {
    if value.is_finite() && (lo..=hi).contains(&value) {
        Ok(value)
    } else {
        Err(PyValueError::new_err(format!(
            "{name} must be {lo} to {hi}, not {value}"
        )))
    }
}

/// A prefab brush: what Oberon paints copies of prefabs with. Put it on
/// an entity (the group); Oberon's Paint brush then drops copies of the
/// ``palette`` prefabs onto the terrain and meshes under the cursor, each
/// a linked prefab instance attached to the group. Copies are ordinary
/// entities: scripts find them, they save with the scene, and moving the
/// group moves them all.
///
/// ``palette`` lists prefab files (relative to the scene's folder), or
/// ``(path, weight)`` pairs to pick some more often. ``density`` is copies
/// per square metre at full strength, ``spacing`` the least distance
/// between two, ``turn`` the random turn about up (degrees), ``scale`` the
/// random size range, ``align`` how much copies lean with the surface (0
/// upright, 1 along its normal), ``offset`` how far they sit above (or,
/// negative, sink into) it, and ``max_slope`` the steepest ground they
/// land on (degrees).
#[pyclass(name = "PrefabBrush", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyPrefabBrush {
    pub(crate) inner: PrefabBrush,
}

#[pymethods]
impl PyPrefabBrush {
    #[new]
    #[pyo3(signature = (
        palette=None, *, density=0.25, spacing=1.5, turn=360.0, scale=(0.8, 1.2),
        align=0.0, offset=0.0, max_slope=90.0
    ))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        palette: Option<Vec<Bound<'_, PyAny>>>,
        density: f32,
        spacing: f32,
        turn: f32,
        scale: (f32, f32),
        align: f32,
        offset: f32,
        max_slope: f32,
    ) -> PyResult<Self> {
        let palette = palette
            .unwrap_or_default()
            .iter()
            .map(entry)
            .collect::<PyResult<Vec<_>>>()?;
        let (lo, hi) = scale;
        if !(lo.is_finite() && hi.is_finite() && lo > 0.0 && hi >= lo) {
            return Err(PyValueError::new_err(format!(
                "scale must be (smallest, largest), both positive, not ({lo}, {hi})"
            )));
        }
        if !offset.is_finite() {
            return Err(PyValueError::new_err("offset must be a number"));
        }
        Ok(Self {
            inner: PrefabBrush {
                palette,
                density: within("density", density, 0.0, 100.0)?,
                spacing: within("spacing", spacing, 0.0, 1000.0)?,
                turn: within("turn", turn, 0.0, 360.0)?,
                scale: [lo, hi],
                align: within("align", align, 0.0, 1.0)?,
                offset,
                max_slope: within("max_slope", max_slope, 0.0, 90.0)?,
            },
        })
    }

    /// The prefabs it paints, as ``(path, weight)`` pairs.
    #[getter]
    fn palette(&self) -> Vec<(String, f32)> {
        self.inner
            .palette
            .iter()
            .map(|p| (p.prefab.clone(), p.weight))
            .collect()
    }

    /// Copies per square metre at full strength.
    #[getter]
    fn density(&self) -> f32 {
        self.inner.density
    }

    /// The least distance between two copies (metres).
    #[getter]
    fn spacing(&self) -> f32 {
        self.inner.spacing
    }

    /// The random turn about up (degrees).
    #[getter]
    fn turn(&self) -> f32 {
        self.inner.turn
    }

    /// The random size range ``(smallest, largest)``.
    #[getter]
    fn scale(&self) -> (f32, f32) {
        self.inner.scale_range()
    }

    /// How much copies lean with the surface (0 upright, 1 along it).
    #[getter]
    fn align(&self) -> f32 {
        self.inner.align
    }

    /// How far copies sit above (or sink into) the surface (metres).
    #[getter]
    fn offset(&self) -> f32 {
        self.inner.offset
    }

    /// The steepest ground copies land on (degrees).
    #[getter]
    fn max_slope(&self) -> f32 {
        self.inner.max_slope
    }

    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other
            .cast::<Self>()
            .is_ok_and(|o| o.get().inner == self.inner)
    }

    fn __repr__(&self) -> String {
        format!(
            "PrefabBrush({:?}, density={}, spacing={})",
            self.palette(),
            self.inner.density,
            self.inner.spacing
        )
    }
}
