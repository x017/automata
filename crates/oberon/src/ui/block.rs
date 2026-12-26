//! The Inspector's Block section: the shape and its size, whether it cuts
//! or collides, how textures tile, one side's material and texture
//! placement at a time, and Convert to Mesh. Plus the scene view's face
//! handles, which resize a block by dragging one side.

use automata_scene::BlockSide;
use glam::Vec3;

use super::{ButtonStyle, Intent, Rect, Ui};
use crate::canvas::Canvas;
use crate::doc::{Document, EntityEntry};
use crate::fields::{Choice, Field, Flag};
use crate::fields_block::{self, BlockField as B, BlockFlag};
use crate::theme::{color, layout};
use crate::view::Projector;

/// How close (pixels) the pointer must be to grab a face handle.
pub(super) const HANDLE_GRAB: f32 = 9.0;

/// A block face handle on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct FaceHandle {
    /// Which side.
    pub side: BlockSide,
    /// The face's centre in the world.
    pub world: Vec3,
    /// The face's outward direction in the world (unit).
    pub normal: Vec3,
    /// Where it shows on screen.
    pub screen: (f32, f32),
}

/// The six face handles of `e`'s block, for the ones in front of the
/// camera. Empty without a block or transform.
pub(super) fn face_handles(
    e: &EntityEntry,
    frame: glam::Mat4,
    proj: &Projector,
) -> Vec<FaceHandle> {
    let (Some(block), Some(t)) = (&e.data.block, e.data.transform) else {
        return Vec::new();
    };
    let model = frame * crate::view::model_matrix(&t);
    let half = block.safe_size() * 0.5;
    BlockSide::ALL
        .into_iter()
        .filter_map(|side| {
            let local = side.normal() * half;
            let world = model.transform_point3(local);
            let normal = model.transform_vector3(side.normal()).normalize_or_zero();
            let screen = proj.project(world)?;
            Some(FaceHandle {
                side,
                world,
                normal,
                screen,
            })
        })
        .collect()
}

/// The handle under the pointer at `(px, py)`, nearest first.
pub(super) fn handle_at(handles: &[FaceHandle], px: f32, py: f32) -> Option<FaceHandle> {
    handles
        .iter()
        .map(|h| (h, (h.screen.0 - px).hypot(h.screen.1 - py)))
        .filter(|(_, d)| *d <= HANDLE_GRAB)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(h, _)| *h)
}

/// How far along the line through `origin` in direction `axis` the world
/// ray `(ray_o, ray_d)` passes closest: what a face handle drag measures.
/// `None` when the ray runs along the axis.
pub(super) fn along_axis(origin: Vec3, axis: Vec3, ray_o: Vec3, ray_d: Vec3) -> Option<f32> {
    // Closest points of two lines.
    let w = origin - ray_o;
    let (a, b, c) = (axis.dot(axis), axis.dot(ray_d), ray_d.dot(ray_d));
    let (d, e) = (axis.dot(w), ray_d.dot(w));
    let den = a * c - b * b;
    (den.abs() > 1e-6).then_some((b * e - c * d) / den)
}

/// Draws a block's face handles: small squares in the axis colours, the
/// hot one bright.
pub(super) fn draw_face_handles(
    canvas: &mut Canvas,
    handles: &[FaceHandle],
    hot: Option<BlockSide>,
) {
    let axis = [color::axis_x(), color::axis_y(), color::axis_z()];
    for h in handles {
        let lit = hot == Some(h.side);
        let c = if lit {
            color::gizmo_hot()
        } else {
            axis[h.side.axis()]
        };
        let r = if lit { 6.0 } else { 4.5 };
        canvas.fill_rect(h.screen.0 - r, h.screen.1 - r, r * 2.0, r * 2.0, c);
        canvas.stroke_rect(
            h.screen.0 - r,
            h.screen.1 - r,
            r * 2.0,
            r * 2.0,
            color::border(),
            1.0,
        );
    }
}

/// Outlines every subtract block (they don't draw in the game, so the
/// scene view shows where they cut), dashed in the warning colour.
pub(super) fn draw_cutters(canvas: &mut Canvas, doc: &Document, proj: &Projector) {
    let mut edge = color::warn();
    edge.apply_opacity(0.85);
    for e in &doc.entities {
        if !e.data.block.as_ref().is_some_and(|b| b.subtract) {
            continue;
        }
        let frame = doc.attach_frame(e);
        let Some(corners) = crate::view::box_corners(&e.data, frame) else {
            continue;
        };
        let screen: Vec<Option<(f32, f32)>> = corners.iter().map(|c| proj.project(*c)).collect();
        for i in 0..8 {
            for bit in [1usize, 2, 4] {
                if i & bit != 0 {
                    continue;
                }
                if let (Some(a), Some(b)) = (screen[i], screen[i | bit]) {
                    dashed(canvas, a, b, edge);
                }
            }
        }
    }
}

/// A side as the axis it faces: "+X" for right, "−Z" for back.
fn side_axis(side: BlockSide) -> String {
    let sign = if side.sign() > 0.0 { '+' } else { '−' };
    format!("{sign}{}", ["X", "Y", "Z"][side.axis()])
}

fn dashed(canvas: &mut Canvas, a: (f32, f32), b: (f32, f32), c: tiny_skia::Color) {
    let len = (b.0 - a.0).hypot(b.1 - a.1);
    if len < 1.0 {
        return;
    }
    let dash = 6.0;
    let mut t = 0.0;
    while t < len {
        let t1 = (t + dash).min(len);
        let p = |s: f32| (a.0 + (b.0 - a.0) * s / len, a.1 + (b.1 - a.1) * s / len);
        let (p0, p1) = (p(t), p(t1));
        canvas.line(p0.0, p0.1, p1.0, p1.1, c, 1.5);
        t += dash * 2.0;
    }
}

impl Ui {
    /// The Block's rows.
    pub(super) fn block_rows(
        &mut self,
        canvas: &mut Canvas,
        doc: &Document,
        x: f32,
        mut y: f32,
        w: f32,
        e: &EntityEntry,
    ) -> f32 {
        let Some(block) = e.data.block.clone() else {
            return y;
        };
        let editing = self.play == super::PlayState::Editing;
        y = self.choice_row(canvas, x, y, w, e, "Shape", Choice::BlockKind);
        y = self.fields_row(
            canvas,
            x,
            y,
            w,
            e,
            "Size",
            &[B::Size(0), B::Size(1), B::Size(2)].map(Field::Block),
        );
        y = self.float_row(canvas, x, y, w, e, "Steps", Field::Block(B::Steps));
        y = self.float_row(canvas, x, y, w, e, "Sides", Field::Block(B::Sides));
        y = self.float_row(canvas, x, y, w, e, "Thickness", Field::Block(B::Thickness));
        y = self.flag_row(
            canvas,
            x,
            y,
            w,
            e,
            "Subtract",
            Flag::Block(BlockFlag::Subtract),
        );
        if !block.subtract {
            y = self.flag_row(
                canvas,
                x,
                y,
                w,
                e,
                "Collides",
                Flag::Block(BlockFlag::Collider),
            );
            y = self.float_row(canvas, x, y, w, e, "Tile (m)", Field::Block(B::Tile));
            y = self.flag_row(
                canvas,
                x,
                y,
                w,
                e,
                "World UVs",
                Flag::Block(BlockFlag::WorldUv),
            );
            y = self.face_rows(canvas, doc, x, y, w, e, &block);
        }
        if let Some(hint) = fields_block::hint(&e.data) {
            if self.row_visible(Rect::new(x, y, w, 16.0)) {
                canvas.text(x, y, layout::SMALL_SIZE, hint, color::text_dim());
            }
            y += 18.0;
        }
        if !block.subtract {
            let r = Rect::new(x + layout::LABEL_W, y, w - layout::LABEL_W, layout::FIELD_H);
            if self.row_visible(r) {
                let style = if editing {
                    ButtonStyle::Normal
                } else {
                    ButtonStyle::Disabled
                };
                if self.button(canvas, r, "Convert to Mesh", style) {
                    self.out.push(Intent::ConvertBlock(e.id));
                }
                self.tip(
                    r,
                    "Freeze what it bakes to (cuts and face materials) as a plain mesh",
                );
            }
            y += layout::ROW_STEP;
        }
        y
    }

    /// The side picker and the picked side's material and texture rows.
    #[allow(clippy::too_many_arguments)] // a row group: where, whose, which block
    fn face_rows(
        &mut self,
        canvas: &mut Canvas,
        doc: &Document,
        x: f32,
        mut y: f32,
        w: f32,
        e: &EntityEntry,
        block: &automata_scene::Block,
    ) -> f32 {
        // Six small toggles: the side the rows below edit.
        if self.row_visible(Rect::new(x, y, w, layout::FIELD_H)) {
            self.row_label(canvas, x, y, "Face");
            let avail = w - layout::LABEL_W;
            let bw = avail / 6.0;
            for (i, side) in BlockSide::ALL.into_iter().enumerate() {
                #[allow(clippy::cast_precision_loss)] // six buttons
                let r = Rect::new(
                    x + layout::LABEL_W + bw * i as f32,
                    y,
                    bw - 2.0,
                    layout::FIELD_H,
                );
                let styled = !block.faces[side.index()].is_default();
                let style = if self.block_side == side {
                    ButtonStyle::Active
                } else if styled {
                    ButtonStyle::Normal
                } else {
                    ButtonStyle::Ghost
                };
                // Axis names fit and match the handles' colours in the view.
                let axis = side_axis(side);
                if self.button(canvas, r, &axis, style) {
                    self.block_side = side;
                }
                let tip = if styled {
                    format!(
                        "{} ({axis}): has its own material or texture placement",
                        side.label()
                    )
                } else {
                    format!("{} ({axis}): edit its material and texture", side.label())
                };
                self.tip(r, &tip);
            }
        }
        y += layout::ROW_STEP;
        let side = self.block_side;
        let s = u8::try_from(side.index()).unwrap_or(0);
        let material = block.faces[side.index()].material.trim().to_string();
        y = self.material_row(canvas, doc, x, y, w, e.id, &material, Some(side));
        y = self.fields_row(
            canvas,
            x,
            y,
            w,
            e,
            "UV Offset",
            &[
                Field::Block(B::FaceOffset(s, 0)),
                Field::Block(B::FaceOffset(s, 1)),
            ],
        );
        self.float_row(
            canvas,
            x,
            y,
            w,
            e,
            "UV Scale",
            Field::Block(B::FaceScale(s)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_measures_along_the_face_axis() {
        // The X axis through the origin; a ray straight down at x = 2.
        let t = along_axis(Vec3::ZERO, Vec3::X, Vec3::new(2.0, 5.0, 0.0), Vec3::NEG_Y).unwrap();
        assert!((t - 2.0).abs() < 1e-5);
        // A slanted ray still finds its nearest pass.
        let d = Vec3::new(0.0, -1.0, -1.0).normalize();
        let t = along_axis(Vec3::ZERO, Vec3::X, Vec3::new(-3.0, 4.0, 4.0), d).unwrap();
        assert!((t + 3.0).abs() < 1e-4);
        // Along the axis itself, nothing to measure.
        assert!(along_axis(Vec3::ZERO, Vec3::X, Vec3::new(5.0, 0.0, 0.0), Vec3::X).is_none());
    }

    #[test]
    fn the_nearest_handle_in_reach_is_grabbed() {
        let h = |side, x: f32| FaceHandle {
            side,
            world: Vec3::ZERO,
            normal: side.normal(),
            screen: (x, 100.0),
        };
        let handles = [h(BlockSide::Left, 100.0), h(BlockSide::Right, 110.0)];
        assert_eq!(
            handle_at(&handles, 108.0, 101.0).map(|h| h.side),
            Some(BlockSide::Right)
        );
        assert_eq!(
            handle_at(&handles, 101.0, 99.0).map(|h| h.side),
            Some(BlockSide::Left)
        );
        assert!(handle_at(&handles, 140.0, 100.0).is_none());
    }
}
