//! The Inspector's Hit Volume section (shape and size, where it sits,
//! whether it's on, the animation events that switch it, its layer) and
//! the hit volumes' outlines in the scene view: bright while on, faint
//! while resting, white when selected.

use glam::{Quat, Vec3};
use tiny_skia::Color;

use super::{CursorHint, EditTarget, Intent, PlayState, Rect, TextEdit, Ui};
use crate::canvas::Canvas;
use crate::doc::{Document, EntityEntry};
use crate::fields::{Choice, Field, Flag};
use crate::fields_hit::{self, HitField, HitFlag, HitText};
use crate::layers::LayerOwner;
use crate::theme::{color, layout};
use crate::view::Projector;

/// A linear RGBA debug colour as a canvas colour.
fn ink([r, g, b, a]: [f32; 4]) -> Color {
    Color::from_rgba(r, g, b, a).unwrap_or_else(color::warn)
}

impl Ui {
    /// The Hit Volume's rows.
    pub(super) fn hit_volume_rows(
        &mut self,
        canvas: &mut Canvas,
        x: f32,
        mut y: f32,
        w: f32,
        e: &EntityEntry,
    ) -> f32 {
        let Some(hv) = e.data.hit_volume.as_ref() else {
            return y;
        };
        let shape = hv.shape;
        let flat = crate::doc::is_2d(&e.data);
        y = self.hit_text_row(canvas, (x, y, w), e, "Name", HitText::Name);
        y = self.choice_row(canvas, x, y, w, e, "Shape", Choice::HitShape);
        match shape {
            automata_physics::HitShape::Sphere { .. } => {
                y = self.float_row(canvas, x, y, w, e, "Radius", Field::Hit(HitField::Radius));
            }
            automata_physics::HitShape::Box { .. } => {
                if flat {
                    y = self.fields_row(
                        canvas,
                        x,
                        y,
                        w,
                        e,
                        "Size",
                        &[
                            Field::Hit(HitField::Extent(0)),
                            Field::Hit(HitField::Extent(1)),
                        ],
                    );
                } else {
                    y = self.vec3_row(canvas, x, y, w, e, "Size", |i| {
                        Field::Hit(HitField::Extent(i))
                    });
                }
            }
            automata_physics::HitShape::Capsule { .. } => {
                y = self.float_row(canvas, x, y, w, e, "Radius", Field::Hit(HitField::Radius));
                y = self.float_row(
                    canvas,
                    x,
                    y,
                    w,
                    e,
                    "Half Height",
                    Field::Hit(HitField::HalfHeight),
                );
            }
        }
        if flat {
            y = self.fields_row(
                canvas,
                x,
                y,
                w,
                e,
                "Offset",
                &[
                    Field::Hit(HitField::Offset(0)),
                    Field::Hit(HitField::Offset(1)),
                ],
            );
        } else {
            y = self.vec3_row(canvas, x, y, w, e, "Offset", |i| {
                Field::Hit(HitField::Offset(i))
            });
        }
        y = self.flag_row(canvas, x, y, w, e, "Active", Flag::Hit(HitFlag::Active));
        y = self.hit_text_row(canvas, (x, y, w), e, "On Event", HitText::OnEvent);
        y = self.hit_text_row(canvas, (x, y, w), e, "Off Event", HitText::OffEvent);
        y = self.layer_rows(canvas, x, y, w, e, LayerOwner::HitVolume);
        y = self.flag_row(
            canvas,
            x,
            y,
            w,
            e,
            "Hits Triggers",
            Flag::Hit(HitFlag::Sensors),
        );
        if let Some(hint) = fields_hit::hint(&e.data) {
            let bad = hv.shape.problem().is_some();
            if self.row_visible(Rect::new(x, y, w, 16.0)) {
                let tint = if bad {
                    color::danger()
                } else {
                    color::text_dim()
                };
                canvas.text(x, y, layout::SMALL_SIZE, hint, tint);
            }
            y += 16.0;
        }
        if e.data.attach.as_ref().is_none_or(|a| a.bone.is_empty()) {
            y = self.gfx_note(
                canvas,
                x,
                y,
                w,
                "Add Attach To Bone to swing it with a hand or foot",
            );
        }
        y
    }

    /// A row with a one-line word field of the Hit Volume (commits on
    /// Enter; empty means none).
    fn hit_text_row(
        &mut self,
        canvas: &mut Canvas,
        (x, y, w): (f32, f32, f32),
        e: &EntityEntry,
        label: &str,
        which: HitText,
    ) -> f32 {
        let Some(text) = fields_hit::get_text(&e.data, which) else {
            return y;
        };
        let r = Rect::new(x + layout::LABEL_W, y, w - layout::LABEL_W, layout::FIELD_H);
        if self.row_visible(r) {
            self.row_label(canvas, x, y, label);
            let text = text.to_string();
            self.hit_text_field(canvas, r, e.id, which, &text);
            self.tip(
                r,
                match which {
                    HitText::Name => "What scripts see in hit.volume (empty: the entity's name)",
                    HitText::OnEvent => "The animation event that switches it on",
                    HitText::OffEvent => {
                        "The animation event that switches it off (or when the clip ends)"
                    }
                },
            );
        }
        y + layout::ROW_STEP
    }

    fn hit_text_field(
        &mut self,
        canvas: &mut Canvas,
        r: Rect,
        id: u64,
        which: HitText,
        text: &str,
    ) {
        let target = EditTarget::HitText(which);
        if self.is_editing(id, target) {
            canvas.fill_rounded(r.x, r.y, r.w, r.h, 3.0, color::viewport_bg());
            canvas.stroke_rounded(r.x, r.y, r.w, r.h, 3.0, color::accent(), 1.0);
            self.draw_edit_text(canvas, r, r.x + 6.0);
            self.cursor = CursorHint::Text;
            return;
        }
        let hot = self.hot(r);
        let bg = if hot { color::hover() } else { color::field() };
        canvas.fill_rounded(r.x, r.y, r.w, r.h, 3.0, bg);
        let (shown, tint) = if text.is_empty() {
            ("none", color::text_faint())
        } else {
            (text, color::text())
        };
        canvas.text_clipped(
            r.x + 6.0,
            r.y + (r.h - layout::FONT_SIZE) / 2.0 - 1.0,
            layout::FONT_SIZE,
            shown,
            tint,
            r.w - 10.0,
        );
        if hot && self.play == PlayState::Editing {
            self.cursor = CursorHint::Text;
            if self.p.pressed {
                self.edit = Some(TextEdit {
                    id,
                    target,
                    buffer: text.to_string(),
                    rect: r,
                    fresh: true,
                    attr: None,
                });
            }
        }
    }

    /// What committing a Hit Volume word does.
    pub(super) fn commit_hit_text(id: u64, which: HitText, buffer: &str) -> Intent {
        Intent::SetHitText {
            id,
            which,
            text: buffer.trim().to_string(),
        }
    }
}

/// The hit volumes' outlines in the scene view, where they stand while
/// editing: bright when Active is ticked, faint when they wait for an
/// event, white when selected.
pub(super) fn draw_hit_volumes(canvas: &mut Canvas, doc: &Document, proj: &Projector) {
    for e in &doc.entities {
        let Some(hv) = &e.data.hit_volume else {
            continue;
        };
        let Some(m) = doc.world_matrix(e) else {
            continue;
        };
        let (scale, rotation, position) = m.to_scale_rotation_translation();
        let rotation = rotation.normalize();
        let flat = crate::doc::is_2d(&e.data);
        let center = position + rotation * (Vec3::from_array(hv.offset) * scale);
        let tint = if doc.is_selected(e.id) {
            color::accent()
        } else if hv.active {
            ink(automata_physics::HIT_ACTIVE_COLOR)
        } else {
            ink(automata_physics::HIT_RESTING_COLOR)
        };
        let width = if hv.active { 1.6 } else { 1.0 };
        draw_outline(
            canvas,
            proj,
            &hv.shape.scaled(scale),
            center,
            rotation,
            flat,
            tint,
            width,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_outline(
    canvas: &mut Canvas,
    proj: &Projector,
    shape: &automata_physics::HitShape,
    center: Vec3,
    rotation: Quat,
    flat: bool,
    tint: Color,
    width: f32,
) {
    for (a, b) in automata_physics::hit_shape_outline(shape, center, rotation, flat) {
        if let (Some(a), Some(b)) = (proj.project(a), proj.project(b)) {
            canvas.line(a.0, a.1, b.0, b.1, tint, width);
        }
    }
}
