//! Studio's own settings, kept between runs beside Oberon's
//! (`studio.ron` in [`oberon::project::config_dir`]): the interface size.
//!
//! Only the window reads and writes them, so tests and `--screenshot` never
//! touch the file.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The interface sizes Ctrl+Alt+= and Ctrl+Alt+− step through.
pub const INTERFACE_SIZES: [f32; 10] = [0.75, 0.85, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5];

/// Studio's settings.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// How big panels, menus and their text are: 1 is as designed, 1.25 a
    /// quarter bigger (on top of the screen's own scale).
    pub interface_size: f32,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            interface_size: 1.0,
        }
    }
}

fn path() -> Option<PathBuf> {
    oberon::project::config_dir().map(|d| d.join("studio.ron"))
}

/// The saved settings, or the defaults.
#[must_use]
pub fn load() -> Prefs {
    let Some(text) = path().and_then(|p| std::fs::read_to_string(p).ok()) else {
        return Prefs::default();
    };
    let p: Prefs = ron::from_str(&text).unwrap_or_default();
    Prefs {
        interface_size: clamp_size(p.interface_size),
    }
}

/// Keeps `p` for the next run (a failure only costs the setting).
pub fn save(p: Prefs) {
    let Some(path) = path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = ron::ser::to_string_pretty(&p, ron::ser::PrettyConfig::default()) {
        let _ = std::fs::write(path, text);
    }
}

/// An interface size within the range Studio offers.
#[must_use]
pub fn clamp_size(size: f32) -> f32 {
    let (lo, hi) = (
        INTERFACE_SIZES[0],
        INTERFACE_SIZES[INTERFACE_SIZES.len() - 1],
    );
    if size.is_finite() {
        size.clamp(lo, hi)
    } else {
        1.0
    }
}

/// The interface size one step bigger (`step > 0`), smaller (`< 0`), or
/// back to 1 (`0`).
#[must_use]
pub fn step_size(current: f32, step: i32) -> f32 {
    match step.signum() {
        1 => INTERFACE_SIZES
            .iter()
            .copied()
            .find(|s| *s > current + 1e-3)
            .unwrap_or(INTERFACE_SIZES[INTERFACE_SIZES.len() - 1]),
        -1 => INTERFACE_SIZES
            .iter()
            .rev()
            .copied()
            .find(|s| *s < current - 1e-3)
            .unwrap_or(INTERFACE_SIZES[0]),
        _ => 1.0,
    }
}
