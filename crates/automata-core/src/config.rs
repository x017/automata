//! Engine configuration.
//!
//! [`EngineConfig`] is a plain data struct with public fields: construct it
//! with [`EngineConfig::new`] or [`EngineConfig::default`] and adjust fields
//! directly. File-based configuration arrives with the asset system in a
//! later phase.

use crate::window::WindowMode;

/// Log filter applied when neither the configuration nor the `RUST_LOG`
/// environment variable provides one.
pub const DEFAULT_LOG_FILTER: &str = "info";

/// Configuration an [`Application`](crate::Application) is created from.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Human-readable application title.
    pub title: String,

    /// Application version string. Defaults to the engine crate version.
    pub version: String,

    /// `tracing` filter directive, e.g. `"info"` or `"automata_core=debug,wgpu=warn"`.
    ///
    /// Overridden by the `RUST_LOG` environment variable when that is set.
    pub log_filter: String,

    /// Target frame rate for the main loop.
    ///
    /// `None` disables frame pacing and lets the loop run flat out, which is
    /// useful for tests and headless tools.
    pub target_fps: Option<u32>,

    /// Whether the application opens a window or runs headless.
    ///
    /// Headless mode runs the same loop without a window, GPU surface, or
    /// input events — the mode tests, CI, and headless tooling should use.
    pub window_mode: WindowMode,

    /// The color the window is cleared to before each frame is drawn.
    ///
    /// Defaults to a very dark blue; set a sky color for daytime scenes.
    /// Ignored in headless mode (no surface is ever drawn).
    pub clear_color: automata_renderer::Color,

    /// Graphics quality preset (shadow resolution, effects toggles).
    ///
    /// Defaults to high; `low` disables shadows, `beautiful` adds soft
    /// cascaded shadows, PBR light, bloom and refractive water.
    pub graphics_quality: automata_renderer::GraphicsQuality,

    /// How much of the window's pixels the scene is drawn at, `0.5` to
    /// `1.0` (default: native).
    ///
    /// Only the `beautiful` preset has an offscreen scene to draw smaller
    /// and stretch back, so the others draw at the window's size whatever
    /// this says; see `Renderer::set_render_scale`.
    pub render_scale: f32,

    /// Fixed physics timestep, in seconds (default 1/60).
    ///
    /// The physics world steps at this rate regardless of frame rate: the
    /// loop accumulates real time and runs as many fixed steps as fit,
    /// keeping simulation deterministic. Set to `None` to disable the
    /// physics step entirely (e.g. turn-based games).
    pub physics_timestep: Option<f32>,

    /// Headless only: advance every frame by exactly this many seconds
    /// instead of the measured wall-clock time (default `None`).
    ///
    /// Makes headless runs deterministic however fast or slow the machine
    /// is: `ctx.time` moves by the same amount each frame and physics takes
    /// exactly one fixed step per frame when this equals
    /// [`physics_timestep`](Self::physics_timestep). Benchmarks use it so a
    /// slow frame doesn't trigger catch-up physics steps.
    pub fixed_delta: Option<f32>,

    /// Headless only: keys and mouse buttons pressed on chosen frames
    /// (default none). See [`crate::headless`].
    pub input_script: Vec<crate::headless::ScriptedInput>,

    /// Headless only: pictures of chosen frames, saved as PNG (default
    /// none). The run makes an offscreen renderer for them, so the game
    /// sees a screen of [`Capture::size`](crate::headless::Capture::size).
    pub capture: Option<crate::headless::Capture>,
}

impl EngineConfig {
    /// Creates a configuration for an application titled `title`, keeping the
    /// defaults for every other field.
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            title: "AUTOMATA".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            log_filter: DEFAULT_LOG_FILTER.to_owned(),
            target_fps: Some(60),
            window_mode: WindowMode::default(),
            clear_color: automata_renderer::Color {
                r: 0.02,
                g: 0.02,
                b: 0.04,
                a: 1.0,
            },
            graphics_quality: automata_renderer::GraphicsQuality::default(),
            render_scale: 1.0,
            physics_timestep: Some(1.0 / 60.0),
            fixed_delta: None,
            input_script: Vec::new(),
            capture: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_targets_60_fps() {
        let config = EngineConfig::default();
        assert_eq!(config.title, "AUTOMATA");
        assert_eq!(config.log_filter, DEFAULT_LOG_FILTER);
        assert_eq!(config.target_fps, Some(60));
    }

    #[test]
    fn new_sets_title_and_keeps_defaults() {
        let config = EngineConfig::new("My Game");
        assert_eq!(config.title, "My Game");
        assert_eq!(config.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(config.target_fps, Some(60));
        assert!(matches!(config.window_mode, WindowMode::Windowed(_)));
    }
}
