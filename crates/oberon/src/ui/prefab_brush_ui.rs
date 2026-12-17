//! The Inspector's Prefab Brush section: the brush tools, the palette
//! (each prefab's name, weight and a remove button; `.prefab` files dropped
//! from Files join it), and the placement rules.

use super::{ButtonStyle, Intent, Rect, Ui};
use crate::canvas::Canvas;
use crate::doc::{Document, EntityEntry};
use crate::fields::Field;
use crate::fields_prefab_brush::{entry_label, BrushField as B, PaletteEdit};
use crate::theme::layout;

impl Ui {
    /// The Prefab Brush section's rows, from `y`; returns where they end.
    pub(super) fn prefab_brush_rows(
        &mut self,
        canvas: &mut Canvas,
        doc: &Document,
        (x, y, w): (f32, f32, f32),
        e: &EntityEntry,
    ) -> f32 {
        let Some(brush) = &e.data.prefab_brush else {
            return y;
        };
        let mut y = self.brush_rows(canvas, x, y, w);
        if brush.palette.is_empty() {
            y = self.gfx_note(
                canvas,
                x,
                y,
                w,
                "Drop .prefab files here from Files to paint them",
            );
        }
        let row_w = w - 28.0;
        for (i, entry) in brush.palette.iter().enumerate() {
            let Ok(slot) = u8::try_from(i) else {
                break;
            };
            let ny = self.float_row(
                canvas,
                x,
                y,
                row_w,
                e,
                entry_label(&entry.prefab),
                Field::PrefabBrush(B::Weight(slot)),
            );
            let rm = Rect::new(x + row_w + 4.0, y, 24.0, layout::FIELD_H);
            if self.row_visible(rm) {
                let style = self.editable_style(ButtonStyle::Ghost);
                if self.button(canvas, rm, "×", style) && style != ButtonStyle::Disabled {
                    self.out.push(Intent::EditBrushPalette {
                        id: e.id,
                        edit: PaletteEdit::Remove(i),
                    });
                }
                self.tip(
                    rm,
                    &format!(
                        "Stop painting {} (copies already painted stay)",
                        entry.prefab
                    ),
                );
            }
            y = ny;
        }
        for (label, field) in [
            ("Density", B::Density),
            ("Spacing", B::Spacing),
            ("Turn", B::Turn),
            ("Scale Min", B::Scale(0)),
            ("Scale Max", B::Scale(1)),
            ("Follow Slope", B::Align),
            ("Height Offset", B::Offset),
            ("Max Slope", B::MaxSlope),
        ] {
            y = self.float_row(canvas, x, y, w, e, label, Field::PrefabBrush(field));
        }
        let copies = doc.brush_copies(e.id).len();
        let text = if brush.can_paint() {
            format!("{copies} copies · each a linked prefab · moving this moves them")
        } else {
            format!("{copies} copies · give a prefab some weight to paint")
        };
        self.gfx_note(canvas, x, y, w, &text) + 6.0
    }
}
