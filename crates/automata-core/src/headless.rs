//! What a headless run can be told to do besides running: press keys and
//! buttons on chosen frames ([`ScriptedInput`]) and save pictures of chosen
//! frames ([`Capture`]).
//!
//! Both are for tools that check a game without a person at the keyboard:
//! tests, CI and AI assistants (`automata run --input … --screenshot …`).
//! Scripted presses go through the same [`InputState`] the keyboard fills,
//! so scripts, `at.Game` loops and the built-in controls all see them.
//! Pictures come from an offscreen renderer the run makes when it starts,
//! drawing exactly what a window would show (the scene, the HUD, the
//! cutscene camera); without a GPU each picture reports why it's missing
//! and the run goes on.

use std::path::PathBuf;

use automata_input::{ElementState, InputState, KeyCode, MouseButton};

/// One scripted input event: on frame `frame` (1 is the first), before the
/// game's update, `action` happens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScriptedInput {
    /// The frame it happens on (1 is the first frame).
    pub frame: u64,
    /// What happens.
    pub action: InputAction,
}

/// What a [`ScriptedInput`] does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InputAction {
    /// A key goes down (and stays down until a [`KeyUp`](Self::KeyUp)).
    KeyDown(KeyCode),
    /// A key comes up.
    KeyUp(KeyCode),
    /// A mouse button goes down.
    ButtonDown(MouseButton),
    /// A mouse button comes up.
    ButtonUp(MouseButton),
    /// The cursor moves to `(x, y)` pixels from the top left.
    MoveMouse(f64, f64),
}

impl InputAction {
    /// The action named `kind` (`"down"`, `"up"` or `"move"`) for `what`: a
    /// key name as scripts spell it (`"w"`, `"space"`, `"arrow_up"`) or a
    /// mouse button (`"mouse_left"`, `"mouse_right"`, `"mouse_middle"` …);
    /// `"move"` takes `at`.
    ///
    /// # Errors
    ///
    /// Says what's wrong with an unknown kind, key or button.
    pub fn parse(kind: &str, what: &str, at: Option<(f64, f64)>) -> Result<Self, String> {
        if kind == "move" {
            let (x, y) = at.ok_or("a mouse move needs a position")?;
            return Ok(Self::MoveMouse(x, y));
        }
        let down = match kind {
            "down" => true,
            "up" => false,
            other => return Err(format!("unknown input event {other:?} (down, up or move)")),
        };
        if let Some(button) = what.strip_prefix("mouse_") {
            let b = MouseButton::from_name(button)
                .ok_or_else(|| format!("unknown mouse button {what:?}"))?;
            return Ok(if down {
                Self::ButtonDown(b)
            } else {
                Self::ButtonUp(b)
            });
        }
        let key = KeyCode::from_name(what).ok_or_else(|| format!("unknown key {what:?}"))?;
        Ok(if down {
            Self::KeyDown(key)
        } else {
            Self::KeyUp(key)
        })
    }

    /// Feeds it to `input`, as the keyboard or mouse would.
    pub fn apply(self, input: &mut InputState) {
        match self {
            Self::KeyDown(k) => input.handle_key(k, ElementState::Pressed),
            Self::KeyUp(k) => input.handle_key(k, ElementState::Released),
            Self::ButtonDown(b) => input.handle_mouse_button(b, ElementState::Pressed),
            Self::ButtonUp(b) => input.handle_mouse_button(b, ElementState::Released),
            Self::MoveMouse(x, y) => input.handle_cursor_moved(x, y),
        }
    }
}

/// Pictures to save during a headless run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capture {
    /// The picture size in pixels (also what `ctx.screen.size` reports).
    pub size: (u32, u32),
    /// The frames to save, and where (PNG files).
    pub shots: Vec<Screenshot>,
}

/// One picture: frame `frame` (1 is the first) saved to `path` as PNG.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screenshot {
    /// The frame (1 is the first).
    pub frame: u64,
    /// The PNG file to write (folders are made).
    pub path: PathBuf,
}

/// How a [`Screenshot`] went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureResult {
    /// The frame it was of.
    pub frame: u64,
    /// The file.
    pub path: PathBuf,
    /// Why there's no picture, or `None` when it was saved.
    pub error: Option<String>,
}

/// The inputs due on `frame`, in the order given.
pub(crate) fn due(script: &[ScriptedInput], frame: u64) -> impl Iterator<Item = InputAction> + '_ {
    script
        .iter()
        .filter(move |s| s.frame == frame)
        .map(|s| s.action)
}

/// Writes tightly packed RGBA8 `pixels` of `size` to `path` as PNG.
pub(crate) fn save_png(
    path: &std::path::Path,
    pixels: &[u8],
    size: (u32, u32),
) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
    }
    image::save_buffer(
        path,
        pixels,
        size.0,
        size.1,
        image::ExtendedColorType::Rgba8,
    )
    .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_parse_to_keys_buttons_and_moves() {
        assert_eq!(
            InputAction::parse("down", "w", None),
            Ok(InputAction::KeyDown(KeyCode::KeyW))
        );
        assert_eq!(
            InputAction::parse("up", "space", None),
            Ok(InputAction::KeyUp(KeyCode::Space))
        );
        assert_eq!(
            InputAction::parse("down", "mouse_left", None),
            Ok(InputAction::ButtonDown(MouseButton::Left))
        );
        assert_eq!(
            InputAction::parse("move", "", Some((10.0, 20.0))),
            Ok(InputAction::MoveMouse(10.0, 20.0))
        );
        assert!(InputAction::parse("down", "nope", None)
            .unwrap_err()
            .contains("unknown key"));
        assert!(InputAction::parse("down", "mouse_thumb", None).is_err());
        assert!(InputAction::parse("hold", "w", None).is_err());
        assert!(InputAction::parse("move", "", None).is_err());
    }

    #[test]
    fn applied_actions_press_and_release_like_the_keyboard() {
        let mut input = InputState::new();
        InputAction::KeyDown(KeyCode::KeyW).apply(&mut input);
        assert!(input.pressed(KeyCode::KeyW) && input.just_pressed(KeyCode::KeyW));
        input.end_frame();
        assert!(input.pressed(KeyCode::KeyW) && !input.just_pressed(KeyCode::KeyW));
        InputAction::KeyUp(KeyCode::KeyW).apply(&mut input);
        assert!(!input.pressed(KeyCode::KeyW) && input.just_released(KeyCode::KeyW));
        InputAction::MoveMouse(3.0, 4.0).apply(&mut input);
        assert_eq!(input.cursor_position(), Some((3.0, 4.0)));
    }

    #[test]
    fn due_picks_one_frames_events_in_order() {
        let script = [
            ScriptedInput {
                frame: 2,
                action: InputAction::KeyDown(KeyCode::KeyA),
            },
            ScriptedInput {
                frame: 3,
                action: InputAction::KeyUp(KeyCode::KeyA),
            },
            ScriptedInput {
                frame: 2,
                action: InputAction::KeyDown(KeyCode::KeyB),
            },
        ];
        let at2: Vec<_> = due(&script, 2).collect();
        assert_eq!(
            at2,
            [
                InputAction::KeyDown(KeyCode::KeyA),
                InputAction::KeyDown(KeyCode::KeyB)
            ]
        );
        assert_eq!(due(&script, 9).count(), 0);
    }
}
