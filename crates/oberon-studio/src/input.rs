//! One frame's input: the window shell fills it from winit events, tests
//! fill it by hand.

/// A key Studio reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// A letter, digit or symbol key, lower case (`'a'`, `'1'`, `'['`).
    Char(char),
    /// Enter / Return.
    Enter,
    /// Escape.
    Escape,
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// Tab.
    Tab,
    /// The arrow keys.
    Left,
    /// See [`Key::Left`].
    Right,
    /// See [`Key::Left`].
    Up,
    /// See [`Key::Left`].
    Down,
    /// Home.
    Home,
    /// End.
    End,
    /// The space bar.
    Space,
    /// F2 (rename).
    F2,
}

/// Held modifier keys.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Mods {
    /// Ctrl, or Cmd on macOS: the shortcut key.
    pub ctrl: bool,
    /// Shift.
    pub shift: bool,
    /// Alt / Option.
    pub alt: bool,
}

/// The mouse buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// The left (main) button.
    Left = 0,
    /// The right button (context menus).
    Right = 1,
    /// The middle button (pans).
    Middle = 2,
}

/// Everything that happened since the last frame.
#[derive(Debug, Clone, Default)]
pub struct Input {
    /// Where the mouse is, in logical pixels.
    pub mouse: (f32, f32),
    /// Buttons held now (left, right, middle).
    pub down: [bool; 3],
    /// Buttons that went down this frame.
    pub pressed: [bool; 3],
    /// Buttons that came up this frame.
    pub released: [bool; 3],
    /// The left press this frame was a double click.
    pub double: bool,
    /// Wheel movement in pixels: `x` right, `y` up (away from you).
    pub scroll: (f32, f32),
    /// Pinch zoom this frame (trackpads): >0 zooms in.
    pub pinch: f32,
    /// Modifiers held.
    pub mods: Mods,
    /// Keys pressed this frame (repeats included).
    pub keys: Vec<Key>,
    /// Text typed this frame.
    pub text: String,
    /// The space bar is held (hand tool while held).
    pub space: bool,
    /// Where the mouse was last frame.
    pub last_mouse: (f32, f32),
}

impl Input {
    /// Whether `b` went down this frame.
    #[must_use]
    pub fn pressed(&self, b: Button) -> bool {
        self.pressed[b as usize]
    }

    /// Whether `b` is held.
    #[must_use]
    pub fn down(&self, b: Button) -> bool {
        self.down[b as usize]
    }

    /// Whether `b` came up this frame.
    #[must_use]
    pub fn released(&self, b: Button) -> bool {
        self.released[b as usize]
    }

    /// Whether `key` was pressed this frame.
    #[must_use]
    pub fn key(&self, key: Key) -> bool {
        self.keys.contains(&key)
    }

    /// Whether the mouse moved since last frame.
    #[must_use]
    pub fn mouse_moved(&self) -> bool {
        self.mouse != self.last_mouse
    }

    /// Forgets this frame's events, keeping what's held.
    pub fn end_frame(&mut self) {
        self.last_mouse = self.mouse;
        self.pressed = [false; 3];
        self.released = [false; 3];
        self.double = false;
        self.scroll = (0.0, 0.0);
        self.pinch = 0.0;
        self.keys.clear();
        self.text.clear();
    }
}
