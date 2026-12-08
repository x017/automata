//! The Inspector's Projectile section: how the shots fired from this
//! prefab fly, what they do on contact, their name and layer.

use super::{CursorHint, EditTarget, PlayState, Rect, TextEdit, Ui};
use crate::canvas::Canvas;
use crate::doc::EntityEntry;
use crate::fields::{Choice, Field, Flag};
use crate::fields_projectile::{self, ProjectileField as PF, ProjectileFlag};
use crate::layers::LayerOwner;
use crate::theme::{color, layout};

impl Ui {
    /// The Projectile's rows.
    pub(super) fn projectile_rows(
        &mut self,
        canvas: &mut Canvas,
        x: f32,
        mut y: f32,
        w: f32,
        e: &EntityEntry,
    ) -> f32 {
        let Some(p) = e.data.projectile.as_ref() else {
            return y;
        };
        let contact = p.on_contact;
        let bad = p.problem().is_some();
        y = self.projectile_name_row(canvas, (x, y, w), e);
        let number = |ui: &mut Self, canvas: &mut Canvas, y: f32, label: &str, f: PF| {
            ui.float_row(canvas, x, y, w, e, label, Field::Projectile(f))
        };
        y = number(self, canvas, y, "Speed", PF::Speed);
        y = number(self, canvas, y, "Radius", PF::Radius);
        y = number(self, canvas, y, "Gravity", PF::Gravity);
        y = number(self, canvas, y, "Drag", PF::Drag);
        y = number(self, canvas, y, "Lifetime", PF::Lifetime);
        y = number(self, canvas, y, "Range", PF::Range);
        y = number(self, canvas, y, "Homing", PF::Homing);
        y = self.choice_row(canvas, x, y, w, e, "On Contact", Choice::ProjectileContact);
        if contact == automata_physics::OnContact::Bounce {
            y = number(self, canvas, y, "Bounces", PF::Bounces);
            y = number(self, canvas, y, "Restitution", PF::Restitution);
        }
        y = number(self, canvas, y, "Push", PF::Push);
        y = self.flag_row(
            canvas,
            x,
            y,
            w,
            e,
            "Face Flight",
            Flag::Projectile(ProjectileFlag::Align),
        );
        y = self.layer_rows(canvas, x, y, w, e, LayerOwner::Projectile);
        y = self.flag_row(
            canvas,
            x,
            y,
            w,
            e,
            "Hits Triggers",
            Flag::Projectile(ProjectileFlag::Sensors),
        );
        if let Some(hint) = fields_projectile::hint(&e.data) {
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
        y
    }

    /// The name row: a one-line word field (commits on Enter; empty
    /// means the entity's name).
    fn projectile_name_row(
        &mut self,
        canvas: &mut Canvas,
        (x, y, w): (f32, f32, f32),
        e: &EntityEntry,
    ) -> f32 {
        let Some(text) = fields_projectile::get_name(&e.data) else {
            return y;
        };
        let r = Rect::new(x + layout::LABEL_W, y, w - layout::LABEL_W, layout::FIELD_H);
        if self.row_visible(r) {
            self.row_label(canvas, x, y, "Name");
            let text = text.to_string();
            self.projectile_name_field(canvas, r, e.id, &text);
            self.tip(
                r,
                "What scripts see in hit.volume and the hit channel (empty: the entity's name)",
            );
        }
        y + layout::ROW_STEP
    }

    fn projectile_name_field(&mut self, canvas: &mut Canvas, r: Rect, id: u64, text: &str) {
        let target = EditTarget::ProjectileName;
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
            ("the entity's name", color::text_faint())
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
}
