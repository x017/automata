//! Snap point bindings: `at.SnapPoint`.
//!
//! ```python
//! door = at.Entity("Door Edge").add(at.Transform(position=(1.0, 0.0, 0.0)))
//! door.add(at.SnapPoint("door")).add(at.Attach("Wall"))
//! ```

use automata_scene::SnapPoint;
use pyo3::prelude::*;

/// A spot on a modular kit piece where other pieces join: a doorway's
/// edge, a wall's end. Put it on an entity attached to the piece (a part
/// of its prefab). When a piece is dragged in Oberon, its snap points
/// jump onto other pieces' points within half a metre. ``kind`` says what
/// joins here; points snap when their kinds match (ignoring case) or
/// either is empty. A running game ignores snap points.
#[pyclass(name = "SnapPoint", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PySnapPoint {
    pub(crate) inner: SnapPoint,
}

#[pymethods]
impl PySnapPoint {
    #[new]
    #[pyo3(signature = (kind=String::new()))]
    fn new(kind: String) -> Self {
        Self {
            inner: SnapPoint::new(kind),
        }
    }

    /// What joins here (``""``: anything).
    #[getter]
    fn kind(&self) -> String {
        self.inner.kind.clone()
    }

    /// Whether this point and ``other`` may join.
    fn joins(&self, other: &Self) -> bool {
        self.inner.joins(&other.inner)
    }

    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other
            .cast::<Self>()
            .is_ok_and(|o| o.get().inner == self.inner)
    }

    fn __repr__(&self) -> String {
        format!("SnapPoint({:?})", self.inner.kind)
    }
}
