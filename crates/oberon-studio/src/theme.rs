//! Studio's look: Figma's layout and proportions, in Oberon's colours.
//!
//! Every colour comes from (or sits beside) `oberon::theme::color`, so the
//! two apps read as one family: neutral blacks layered by elevation, paper
//! white text, and hue only where it means something (selection, guides,
//! components).

use tiny_skia::Color;

pub(crate) use oberon::theme::color;

/// The canvas behind the frames (Figma's dark canvas, Oberon's black).
pub(crate) fn canvas_bg() -> Color {
    color::background()
}

/// A screen's area when nothing is behind it: the game's black, a step up
/// from the canvas so the frame reads.
pub(crate) fn screen_bg() -> Color {
    Color::from_rgba8(16, 16, 16, 255)
}

/// Selection outlines and handles: Oberon's snapping blue.
pub(crate) fn select() -> Color {
    color::snap_point()
}

/// Selection blue, see-through (hover outlines, marquee fill).
pub(crate) fn select_soft(a: u8) -> Color {
    Color::from_rgba8(110, 196, 232, a)
}

/// Smart guides and measurements (Figma's red, Oberon's danger).
pub(crate) fn guide() -> Color {
    color::danger()
}

/// Components and instances (Figma's purple, toned to Oberon's palette).
pub(crate) fn component() -> Color {
    Color::from_rgba8(176, 150, 232, 255)
}

/// Panels' background.
pub(crate) fn panel() -> Color {
    color::surface()
}

/// Layout metrics in logical pixels.
pub(crate) mod size {
    /// The left panel (pages, layers, assets).
    pub(crate) const LEFT_W: f32 = 248.0;
    /// The right panel (design, game).
    pub(crate) const RIGHT_W: f32 = 268.0;
    /// A layer row.
    pub(crate) const LAYER_ROW: f32 = 26.0;
    /// Text in panels.
    pub(crate) const TEXT: f32 = 12.0;
    /// Small text (section titles, hints).
    pub(crate) const SMALL: f32 = 11.0;
    /// Inner padding.
    pub(crate) const PAD: f32 = 12.0;
    /// A field's height.
    pub(crate) const FIELD_H: f32 = 26.0;
    /// The floating toolbar's height.
    pub(crate) const TOOLBAR_H: f32 = 44.0;
    /// The resize handles' size on the canvas.
    pub(crate) const HANDLE: f32 = 7.0;
    /// How near (screen pixels) a moved edge snaps to a guide.
    pub(crate) const SNAP: f32 = 5.0;
}
