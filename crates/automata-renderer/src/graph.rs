//! The frame's passes, declared in one place.
//!
//! `Renderer::execute_frame` used to hand-sequence the frame — shadows, the
//! weather's sky map, the point lights' cubes, the scene — with a comment at
//! each step and a timestamp between them. That order lived in the middle of a
//! long function, so a new pass meant editing the one place that already knew
//! about every other pass, and the Profiler's rows were a second list to keep
//! in step by hand.
//!
//! Now [`FRAME`] is the order, and the only one: `execute_frame` walks it once,
//! with an arm per pass and no sequencing of its own, and the GPU timing
//! module (`crate::timing`) labels its spans from the same array. Reordering the frame means reordering
//! this list; adding a pass means a variant, an arm and an entry here, and the
//! Profiler gains the row without being told about it.
//!
//! Nothing runs in a different order than before — this array *is* the order
//! the frame had, written down. What it buys is that the order, the marks and
//! the rows are one list.

/// One thing a frame does to its target, in the order [`FRAME`] lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pass {
    /// Depth from the sun's view, one slice per cascade. A frame with its
    /// shadows off skips the drawing but still writes the mark, so the pass
    /// reads as an empty span rather than a missing row.
    Shadows,
    /// The weather's sky map: a cube of cloud density the lighting reads,
    /// rebuilt only when the weather changes it.
    SkyMap,
    /// Six faces per shadowed point light, for the lights whose surroundings
    /// changed since their cube was last drawn.
    PointShadows,
    /// The scene itself: forward or deferred lighting, the post effects, and
    /// the HUD drawn over them, in one encoder run. Splitting those would mean
    /// threading a timer through a dozen recording functions, so the whole span
    /// is one row.
    Scene,
    /// This frame's depth becomes next frame's occlusion pyramid
    /// (`crate::culling`), which the frame after tests meshes against.
    Occlusion,
}

/// A frame's passes, in the order it records them.
///
/// The same array decides three things, which is the point: what
/// `execute_frame` runs, where the GPU timestamps go (`crate::timing`), and
/// which rows the Profiler shows.
pub const FRAME: [Pass; 5] = [
    Pass::Shadows,
    Pass::SkyMap,
    Pass::PointShadows,
    Pass::Scene,
    Pass::Occlusion,
];

impl Pass {
    /// The pass's name, spelled as the Profiler shows it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Shadows => "Shadows",
            Self::SkyMap => "Sky map",
            Self::PointShadows => "Point shadows",
            Self::Scene => "Scene",
            Self::Occlusion => "Occlusion",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pass_runs_once() {
        for (i, pass) in FRAME.iter().enumerate() {
            assert!(!FRAME[..i].contains(pass), "{} appears twice", pass.name());
        }
    }

    #[test]
    fn each_pass_has_a_name_of_its_own() {
        // The rows are told apart by name, so two passes called "Scene" would
        // quietly merge into one figure in the Profiler.
        let mut names: Vec<&str> = FRAME.iter().map(|pass| pass.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), FRAME.len(), "names: {names:?}");
        assert!(names.iter().all(|name| !name.is_empty()));
    }
}
