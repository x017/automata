//! Save slots' pictures: one small render of the frame that saved.
//!
//! A slot keeps `saves/<slot>.png` beside its JSON (`ctx.save.slots()` says
//! where each one is); this is the engine's half of it, for the windowed
//! runtime. The frame is drawn *again* at [`SIZE`] on the renderer that drew
//! it, because a draw list's handles belong to that renderer: a second
//! renderer would have no meshes, textures or pipelines of its own.

use std::path::PathBuf;

use automata_renderer::{DrawList, Renderer};
use tracing::{info, warn};

/// How big a slot's picture is: 16:9, the size the save layer asks for.
pub const SIZE: (u32, u32) = (320, 180);

/// Draws the frame once at [`SIZE`] and writes it to every `path`.
pub(crate) fn write_all(renderer: &mut Renderer, draw: &DrawList, paths: &[PathBuf]) {
    if paths.is_empty() {
        return;
    }
    let target = renderer.create_render_target(SIZE);
    renderer.render_offscreen(draw, &target);
    let pixels = renderer.read_texture_rgba(&target, SIZE);
    for path in paths {
        match crate::headless::save_png(path, &pixels, SIZE) {
            Ok(()) => info!(path = %path.display(), "save picture written"),
            Err(error) => warn!(path = %path.display(), "no save picture: {error}"),
        }
    }
}
