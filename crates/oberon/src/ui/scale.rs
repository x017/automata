//! Interface scale (the editor's own size) and the game UI scale preview
//! (how big `ctx.ui` and `ctx.hud` draw in Play), with their presets and
//! keyboard steps: Ctrl+= / Ctrl+- / Ctrl+0 for the interface, and
//! Ctrl+Alt+= / Ctrl+Alt+- / Ctrl+Alt+0 for the game UI.

use super::{LogLevel, Ui};

/// Interface scale presets, in percent (Window menu, Settings).
pub const INTERFACE_PRESETS: [u16; 6] = [75, 90, 100, 125, 150, 200];

/// The interface scale's range, in percent.
pub const INTERFACE_RANGE: (u16, u16) = (60, 250);

/// Game UI scale presets, in percent.
pub const GAME_UI_PRESETS: [u16; 6] = [50, 75, 100, 125, 150, 200];

/// The game UI scale's range, in percent (`ctx.settings.ui_scale`'s).
pub const GAME_UI_RANGE: (u16, u16) = (50, 300);

/// One step of a scale: bigger, smaller, back to normal, or a preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScaleStep {
    /// 10% bigger.
    Up,
    /// 10% smaller.
    Down,
    /// 100% (for the game UI: the game's own setting again).
    Reset,
    /// This many percent.
    To(u16),
}

/// `current` (a factor, 1.0 = 100%) after `step`: steps of 10%, kept
/// within `range` (percent). `None` = reset.
#[must_use]
pub fn stepped(current: f32, step: ScaleStep, range: (u16, u16)) -> Option<f32> {
    let (lo, hi) = (f32::from(range.0), f32::from(range.1));
    let pct = (current * 100.0).round();
    let next = match step {
        ScaleStep::Up => pct + 10.0,
        ScaleStep::Down => pct - 10.0,
        ScaleStep::Reset => return None,
        ScaleStep::To(p) => f32::from(p),
    };
    // Steps land on multiples of 10% (a preset like 75% steps to 80%).
    let next = match step {
        ScaleStep::Up => (next / 10.0).floor() * 10.0,
        ScaleStep::Down => (next / 10.0).ceil() * 10.0,
        _ => next,
    };
    Some(next.clamp(lo, hi) / 100.0)
}

impl Ui {
    /// Changes the editor's interface scale (saved with the preferences).
    pub fn scale_interface(&mut self, step: ScaleStep) {
        let s = stepped(self.prefs.ui_scale, step, INTERFACE_RANGE).unwrap_or(1.0);
        self.prefs.ui_scale = s;
        self.prefs_dirty = true;
        let pct = (s * 100.0).round();
        self.log(LogLevel::Info, format!("Interface scale {pct}%"));
    }

    /// The game UI scale Play previews (`None`: the game's own
    /// `ctx.settings.ui_scale`).
    #[must_use]
    pub fn game_ui_scale(&self) -> Option<f32> {
        self.prefs.game_ui_scale
    }

    /// Changes the game UI scale Play previews; Reset hands it back to
    /// the game's own setting.
    pub fn scale_game_ui(&mut self, step: ScaleStep) {
        let current = self.prefs.game_ui_scale.unwrap_or(1.0);
        self.prefs.game_ui_scale = stepped(current, step, GAME_UI_RANGE);
        self.prefs_dirty = true;
        match self.prefs.game_ui_scale {
            Some(s) => {
                let pct = (s * 100.0).round();
                self.log(
                    LogLevel::Info,
                    format!("Game UI scale {pct}% in Play (Ctrl+Alt+0: the game's own setting)"),
                );
            }
            None => self.log(
                LogLevel::Info,
                "Game UI scale: the game's own setting (ctx.settings.ui_scale)",
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_land_on_tens_and_stay_in_range() {
        let r = INTERFACE_RANGE;
        assert_eq!(stepped(1.0, ScaleStep::Up, r), Some(1.1));
        assert_eq!(stepped(1.0, ScaleStep::Down, r), Some(0.9));
        assert_eq!(stepped(0.75, ScaleStep::Up, r), Some(0.8));
        assert_eq!(stepped(0.75, ScaleStep::Down, r), Some(0.7));
        assert_eq!(stepped(0.6, ScaleStep::Down, r), Some(0.6));
        assert_eq!(stepped(2.5, ScaleStep::Up, r), Some(2.5));
        assert_eq!(stepped(1.3, ScaleStep::To(125), r), Some(1.25));
        assert_eq!(stepped(1.3, ScaleStep::To(999), r), Some(2.5));
        assert_eq!(stepped(1.3, ScaleStep::Reset, r), None);
    }

    #[test]
    fn interface_and_game_ui_scales_change_and_save() {
        let mut ui = Ui::new();
        ui.prefs.ui_scale = 1.0;
        ui.scale_interface(ScaleStep::Up);
        assert!((ui.prefs.ui_scale - 1.1).abs() < 1e-6);
        assert!(ui.take_prefs_dirty());
        ui.scale_interface(ScaleStep::To(150));
        assert!((ui.prefs.ui_scale - 1.5).abs() < 1e-6);
        ui.scale_interface(ScaleStep::Reset);
        assert!((ui.prefs.ui_scale - 1.0).abs() < 1e-6);

        assert_eq!(
            ui.game_ui_scale(),
            None,
            "the game's own setting by default"
        );
        ui.scale_game_ui(ScaleStep::Up);
        assert_eq!(ui.game_ui_scale(), Some(1.1));
        ui.scale_game_ui(ScaleStep::To(300));
        ui.scale_game_ui(ScaleStep::Up);
        assert_eq!(ui.game_ui_scale(), Some(3.0));
        ui.scale_game_ui(ScaleStep::Reset);
        assert_eq!(ui.game_ui_scale(), None);
    }
}
