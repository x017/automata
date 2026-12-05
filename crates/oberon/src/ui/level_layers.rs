//! The Layers panel (right dock, next to the Inspector): a 2D level's
//! draw layers, top first, each with show and lock (for the editor),
//! opacity, parallax and repeat, reordering, and a way to put the selection
//! on a layer. The model is [`crate::level_layers`]; the numbers and
//! checkboxes are ordinary fields on the scene's "Layers" entity, so undo
//! and saving just work.

use super::{ButtonStyle, CursorHint, EditTarget, Icon, Intent, PlayState, Rect, TextEdit, Ui};
use crate::canvas::Canvas;
use crate::doc::Document;
use crate::fields::{Field, Flag};
use crate::fields2d::{Field2D, Flag2D};
use crate::level_layers::{self, LayerRow, LevelLayerEdit};
use crate::theme::{color, layout};

/// A layer row's height.
const ROW: f32 = 28.0;

impl Ui {
    /// The Layers tab's content. Returns the y after the last row.
    pub(super) fn layers_body(
        &mut self,
        canvas: &mut Canvas,
        doc: &Document,
        x: f32,
        mut y: f32,
        w: f32,
    ) -> f32 {
        let datas: Vec<_> = doc.entities.iter().map(|e| e.data.clone()).collect();
        let rows = level_layers::rows(&datas);
        let owner = level_layers::layers_index(&datas).map(|i| doc.entities[i].id);
        let editing = self.play == PlayState::Editing;
        let Some(owner) = owner else {
            y = self.gfx_note(
                canvas,
                x,
                y,
                w,
                "Layers name the draw layers of sprites and tilemaps and set how they \
                 look: show and lock while editing, opacity, parallax for backgrounds.",
            );
            let r = Rect::new(x, y + 4.0, w, 26.0);
            if self.row_visible(r) {
                let style = self.editable_style(ButtonStyle::Accent);
                let label = if rows.is_empty() {
                    "Add Layers".to_string()
                } else {
                    format!("Set Up {} Layers", rows.len())
                };
                self.tip(
                    r,
                    "Adds a \"Layers\" entity with a layer for each one in use",
                );
                if self.button(canvas, r, &label, style) && editing {
                    let edit = if rows.is_empty() {
                        LevelLayerEdit::Add
                    } else {
                        LevelLayerEdit::SetUp
                    };
                    self.out.push(Intent::EditLevelLayers(edit));
                }
            }
            return y + 40.0;
        };
        for row in &rows {
            y = self.layer_row(canvas, doc, owner, row, x, y, w);
        }
        if rows.is_empty() {
            y = self.gfx_note(canvas, x, y, w, "No layers yet.");
        }
        let add = Rect::new(x, y + 6.0, w, 26.0);
        if self.row_visible(add) {
            let style = self.editable_style(ButtonStyle::Normal);
            self.tip(add, "A new layer above the top one");
            if self.button(canvas, add, "+ Layer", style) && editing {
                self.out.push(Intent::EditLevelLayers(LevelLayerEdit::Add));
            }
        }
        y += 40.0;
        self.gfx_note(
            canvas,
            x,
            y,
            w,
            "Hidden and locked layers only affect the editor. Parallax and repeat show \
             in play mode and the game; the scene view shows layers where they are.",
        )
    }

    /// One layer: its header (show, lock, name, count, move) and, while
    /// it's open, its settings.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn layer_row(
        &mut self,
        canvas: &mut Canvas,
        doc: &Document,
        owner: u64,
        row: &LayerRow,
        x: f32,
        mut y: f32,
        w: f32,
    ) -> f32 {
        let editing = self.play == PlayState::Editing;
        let l = &row.layer;
        let order = l.order;
        let open = self.layer_open == Some(order);
        let r = Rect::new(x - 4.0, y, w + 8.0, ROW);
        if self.row_visible(r) {
            let hot = self.hot(r);
            if open {
                canvas.fill_rounded(r.x, r.y, r.w, r.h, 3.0, color::select());
            } else if hot {
                canvas.fill_rounded(r.x, r.y, r.w, r.h, 3.0, color::hover());
            }
            let cy = y + ROW / 2.0;
            // Show and lock.
            let eye = Rect::new(x, y + 4.0, 20.0, 20.0);
            let lock = Rect::new(x + 22.0, y + 4.0, 20.0, 20.0);
            let (eye_icon, eye_tip) = if l.hidden {
                (Icon::EyeShut, "Hidden in the editor: click to show")
            } else {
                (
                    Icon::Eye,
                    "Click to hide this layer in the editor (the game still shows it)",
                )
            };
            self.tip(eye, eye_tip);
            if self.icon_button(canvas, eye, eye_icon, ButtonStyle::Ghost) && editing {
                self.out.push(Intent::Toggle {
                    id: owner,
                    flag: Flag::TwoD(Flag2D::LayerHidden(order)),
                });
            }
            let (lock_icon, lock_tip, lock_style) = if l.locked {
                (
                    Icon::Lock,
                    "Locked: can't be picked or painted. Click to unlock",
                    ButtonStyle::Normal,
                )
            } else {
                (
                    Icon::Unlock,
                    "Click to lock: what's on it can't be picked or painted",
                    ButtonStyle::Ghost,
                )
            };
            self.tip(lock, lock_tip);
            if self.icon_button(canvas, lock, lock_icon, lock_style) && editing {
                self.out.push(Intent::Toggle {
                    id: owner,
                    flag: Flag::TwoD(Flag2D::LayerLocked(order)),
                });
            }
            // Move up and down.
            let up = Rect::new(x + w - 42.0, y + 4.0, 20.0, 20.0);
            let down = Rect::new(x + w - 20.0, y + 4.0, 20.0, 20.0);
            self.tip(
                up,
                "Draw this layer over the one above (what's on them swaps)",
            );
            if self.icon_button(canvas, up, Icon::Up, ButtonStyle::Ghost) && editing {
                self.out
                    .push(Intent::EditLevelLayers(LevelLayerEdit::Move(order, true)));
            }
            self.tip(down, "Draw this layer under the one below");
            if self.icon_button(canvas, down, Icon::Down, ButtonStyle::Ghost) && editing {
                self.out
                    .push(Intent::EditLevelLayers(LevelLayerEdit::Move(order, false)));
            }
            // The name (click to open, click again to rename) and what's on it.
            let count = if row.maps > 0 {
                format!("{} · {}▦", row.count, row.maps)
            } else {
                row.count.to_string()
            };
            let cw = canvas.measure_text(layout::SMALL_SIZE, &count);
            let name_x = x + 48.0;
            let name_w = (up.x - 8.0 - cw - name_x).max(20.0);
            let name_r = Rect::new(name_x, y + 3.0, name_w, ROW - 6.0);
            let target = EditTarget::LevelLayerName(order);
            if self.is_editing(owner, target) {
                canvas.fill_rounded(
                    name_r.x,
                    name_r.y,
                    name_r.w,
                    name_r.h,
                    3.0,
                    color::viewport_bg(),
                );
                canvas.stroke_rounded(
                    name_r.x,
                    name_r.y,
                    name_r.w,
                    name_r.h,
                    3.0,
                    color::accent(),
                    1.0,
                );
                self.draw_edit_text(canvas, name_r, name_r.x + 5.0);
                self.cursor = CursorHint::Text;
            } else {
                let fg = if l.hidden {
                    color::text_faint()
                } else if row.saved {
                    color::text()
                } else {
                    color::text_dim()
                };
                canvas.text_clipped(
                    name_r.x + 5.0,
                    cy - layout::FONT_SIZE / 2.0 - 1.0,
                    layout::FONT_SIZE,
                    &l.name,
                    fg,
                    name_r.w - 8.0,
                );
                if self.hot(name_r) {
                    self.tip(
                        name_r,
                        &format!(
                            "Draw layer {order}: {} sprites and tilemaps. Click to open; \
                             click an open layer's name to rename it",
                            row.count
                        ),
                    );
                    self.cursor = CursorHint::Pointer;
                    if self.p.pressed {
                        if open && editing {
                            self.edit = Some(TextEdit {
                                id: owner,
                                target,
                                buffer: l.name.clone(),
                                rect: name_r,
                                fresh: true,
                                attr: None,
                            });
                        } else {
                            self.layer_open = Some(order);
                        }
                    }
                }
            }
            canvas.text(
                up.x - 6.0 - cw,
                cy - layout::SMALL_SIZE / 2.0 - 1.0,
                layout::SMALL_SIZE,
                &count,
                color::text_dim(),
            );
        }
        y += ROW + 2.0;
        if !open {
            return y;
        }
        // The open layer's settings.
        let Some(e) = doc.entities.iter().find(|e| e.id == owner) else {
            return y;
        };
        let x = x + 8.0;
        let w = w - 8.0;
        if !row.saved {
            y = self.gfx_note(
                canvas,
                x,
                y,
                w,
                "This layer has no settings yet; changing one keeps it.",
            );
            let keep = Rect::new(x, y, w, 24.0);
            if self.row_visible(keep) {
                let style = self.editable_style(ButtonStyle::Normal);
                if self.button(canvas, keep, "Keep Layer", style) && editing {
                    self.out
                        .push(Intent::EditLevelLayers(LevelLayerEdit::Rename(
                            order,
                            l.name.clone(),
                        )));
                }
            }
            return y + 30.0;
        }
        let f = |f: Field2D| Field::TwoD(f);
        y = self.float_row(
            canvas,
            x,
            y,
            w,
            e,
            "Opacity",
            f(Field2D::LayerOpacity(order)),
        );
        y = self.fields_row(
            canvas,
            x,
            y,
            w,
            e,
            "Parallax",
            &[
                f(Field2D::LayerParallax(order, 0)),
                f(Field2D::LayerParallax(order, 1)),
            ],
        );
        if l.has_parallax() {
            y = self.fields_row(
                canvas,
                x,
                y,
                w,
                e,
                "Origin",
                &[
                    f(Field2D::LayerOrigin(order, 0)),
                    f(Field2D::LayerOrigin(order, 1)),
                ],
            );
        }
        y = self.flag_row(
            canvas,
            x,
            y,
            w,
            e,
            "Repeat X",
            Flag::TwoD(Flag2D::LayerRepeat(order)),
        );
        let half = (w - 6.0) * 0.5;
        let select = Rect::new(x, y, half, 24.0);
        let assign = Rect::new(x + half + 6.0, y, half, 24.0);
        if self.row_visible(select) {
            let on: Vec<u64> = doc
                .entities
                .iter()
                .filter(|e| level_layers::layer_of(&e.data) == Some(order))
                .map(|e| e.id)
                .collect();
            let style = if on.is_empty() {
                ButtonStyle::Disabled
            } else {
                ButtonStyle::Normal
            };
            self.tip(select, "Select every sprite and tilemap on this layer");
            if self.button(canvas, select, "Select All", style) {
                self.out.push(Intent::SelectMany(on));
            }
            let chosen: Vec<usize> = doc
                .entities
                .iter()
                .enumerate()
                .filter(|(_, e)| {
                    doc.is_selected(e.id)
                        && level_layers::layer_of(&e.data).is_some_and(|o| o != order)
                })
                .map(|(i, _)| i)
                .collect();
            let style = if chosen.is_empty() {
                ButtonStyle::Disabled
            } else {
                self.editable_style(ButtonStyle::Normal)
            };
            self.tip(
                assign,
                "Put the selected sprites and tilemaps on this layer",
            );
            if self.button(canvas, assign, "Move Selection Here", style) && editing {
                self.out
                    .push(Intent::EditLevelLayers(LevelLayerEdit::Assign(
                        chosen, order,
                    )));
            }
        }
        y += 30.0;
        let remove = Rect::new(x, y, w, 24.0);
        if self.row_visible(remove) {
            let style = self.editable_style(ButtonStyle::Danger);
            self.tip(
                remove,
                "Forget this layer's name and settings (what's on it stays, on draw layer N)",
            );
            if self.button(canvas, remove, "Remove Layer", style) && editing {
                self.out
                    .push(Intent::EditLevelLayers(LevelLayerEdit::Remove(order)));
                self.layer_open = None;
            }
        }
        y + 34.0
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Layout, Pointer, RightTab};
    use super::*;
    use crate::doc::BrushTool;
    use crate::doc::CreateKind;

    fn click(ui: &mut Ui, c: &mut Canvas, doc: &Document, x: f32, y: f32) -> Vec<Intent> {
        let press = Pointer {
            x,
            y,
            down: true,
            pressed: true,
            ..Pointer::default()
        };
        let mut out = ui.frame(c, doc, press, None);
        out.extend(ui.frame(
            c,
            doc,
            Pointer {
                x,
                y,
                ..Pointer::default()
            },
            None,
        ));
        out
    }

    fn apply(doc: &mut Document, intents: Vec<Intent>) {
        for intent in intents {
            match intent {
                Intent::EditLevelLayers(edit) => {
                    doc.edit_level_layers(&edit);
                }
                Intent::Toggle {
                    id,
                    flag: Flag::TwoD(flag),
                } => {
                    doc.modify(id, false, |d| {
                        crate::fields2d::toggle(d, flag);
                    });
                }
                _ => {}
            }
        }
    }

    #[test]
    fn the_layers_tab_sets_up_hides_locks_and_reorders() {
        let mut c = Canvas::new(1600, 950);
        let insp = Layout::compute(1600.0, 950.0).inspector;
        let mut doc = Document::new();
        let map = doc.create(CreateKind::Tilemap);
        let sprite = doc.create(CreateKind::Sprite);
        let i = doc.index_of(sprite).unwrap();
        doc.entities[i].data.sprite.as_mut().unwrap().layer = 5;
        let mut ui = Ui::new();
        ui.right_tab = RightTab::Layers;
        ui.frame(&mut c, &doc, Pointer::default(), None);
        // No layers yet: one button sets them up from what's in use.
        let x = insp.x + layout::PAD;
        let mut set_up = None;
        for y in ((insp.y + layout::TITLEBAR_H) as i32..(insp.y + 300.0) as i32).step_by(4) {
            let out = click(&mut ui, &mut c, &doc, x + 40.0, y as f32);
            if out.contains(&Intent::EditLevelLayers(LevelLayerEdit::SetUp)) {
                set_up = Some(out);
                break;
            }
        }
        apply(&mut doc, set_up.expect("the Set Up button"));
        let layers = doc.level_layers().expect("a Layers entity").clone();
        assert_eq!(
            layers.layers.iter().map(|l| l.order).collect::<Vec<_>>(),
            [0, 5]
        );
        // The rows run top first: the sprite's layer 5, then the map's 0.
        let first = insp.y + layout::TITLEBAR_H + 10.0;
        let second = first + ROW + 2.0;
        let owner = doc
            .entities
            .iter()
            .find(|e| e.data.layers_2d.is_some())
            .unwrap()
            .id;
        let eye = click(&mut ui, &mut c, &doc, x + 10.0, second + ROW / 2.0);
        assert!(eye.contains(&Intent::Toggle {
            id: owner,
            flag: Flag::TwoD(Flag2D::LayerHidden(0))
        }));
        let lock = click(&mut ui, &mut c, &doc, x + 32.0, second + ROW / 2.0);
        apply(&mut doc, lock);
        assert!(doc.level_layers().unwrap().locked(0));
        // A locked map can't be painted.
        doc.select(Some(map));
        ui.pick_tile(BrushTool::Tile(1));
        assert_eq!(ui.brush_target(&doc), None);
        assert_eq!(ui.tile_target(&doc), None);
        doc.modify(owner, false, |d| {
            crate::fields2d::toggle(d, Flag2D::LayerLocked(0));
        });
        assert_eq!(ui.tile_target(&doc), Some(map));
        // Down on the top row swaps the two layers and what's on them.
        let w = insp.w - 2.0 * layout::PAD;
        let down = click(&mut ui, &mut c, &doc, x + w - 10.0, first + ROW / 2.0);
        assert!(down.contains(&Intent::EditLevelLayers(LevelLayerEdit::Move(5, false))));
        apply(&mut doc, down);
        let i = doc.index_of(sprite).unwrap();
        assert_eq!(doc.entities[i].data.sprite.as_ref().unwrap().layer, 0);
        let i = doc.index_of(map).unwrap();
        assert_eq!(doc.entities[i].data.tilemap.as_ref().unwrap().layer, 5);
        // Clicking a name opens the layer; its settings are ordinary fields.
        click(&mut ui, &mut c, &doc, x + 80.0, first + ROW / 2.0);
        assert_eq!(ui.layer_open, Some(5));
    }
}
