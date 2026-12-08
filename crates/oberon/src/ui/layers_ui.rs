//! Collision layers in the Inspector: the layer list and what touches
//! what in Physics Settings, and a Layer (and Collides With) row on
//! colliders, tilemaps and terrain. The model is [`crate::layers`].

use super::{
    color, layout, menus, ButtonStyle, CursorHint, EditTarget, Intent, PlayState, Rect, TextEdit,
    Ui,
};
use crate::canvas::Canvas;
use crate::doc::EntityEntry;
use crate::layers::{self, LayerEdit, LayerOwner};
use automata_physics::{DEFAULT_LAYER, MAX_LAYERS};

/// A menu item that sends a layer edit for entity `id`.
fn item(label: String, checked: Option<bool>, id: u64, edit: LayerEdit) -> menus::MenuItem {
    menus::MenuItem {
        label: match checked {
            Some(true) => format!("✓ {label}"),
            Some(false) => format!("   {label}"),
            None => label,
        },
        shortcut: "",
        action: Some(menus::Action::Intent(Intent::EditLayers { id, edit })),
        enabled: true,
    }
}

impl Ui {
    /// The rows of Physics Settings' Collision Layers: Default, then one
    /// row per layer (its name, what it collides with, remove), then Add.
    pub(super) fn physics_layer_rows(
        &mut self,
        canvas: &mut Canvas,
        x: f32,
        mut y: f32,
        w: f32,
        e: &EntityEntry,
    ) -> f32 {
        let Some(settings) = e.data.physics_settings.clone() else {
            return y;
        };
        let id = e.id;
        let editing = self.play == PlayState::Editing;
        if self.row_visible(Rect::new(x, y, w, 18.0)) {
            canvas.text_in(
                crate::canvas::Face::Medium,
                x,
                y + 2.0,
                layout::FONT_SIZE,
                "Collision Layers",
                color::text(),
            );
        }
        y += 22.0;
        let names = layers::scene_layers_of(&settings);
        for (i, name) in names.iter().enumerate() {
            let r = Rect::new(x, y, w, layout::FIELD_H);
            if self.row_visible(r) {
                let name_w = (w * 0.38).min(140.0);
                let name_r = Rect::new(x, y, name_w, layout::FIELD_H);
                let menu_r = Rect::new(
                    x + name_w + 4.0,
                    y,
                    w - name_w - 4.0 - 28.0,
                    layout::FIELD_H,
                );
                if i == 0 {
                    canvas.text_clipped(
                        x + 6.0,
                        y + (layout::FIELD_H - layout::FONT_SIZE) / 2.0 - 1.0,
                        layout::FONT_SIZE,
                        DEFAULT_LAYER,
                        color::text_dim(),
                        name_w - 8.0,
                    );
                } else {
                    let n = u8::try_from(i - 1).unwrap_or(u8::MAX);
                    self.layer_name_field(canvas, name_r, id, n, name);
                    let rm = Rect::new(x + w - 24.0, y, 24.0, layout::FIELD_H);
                    self.tip(rm, "Remove this layer (what's on it goes to Default)");
                    let style = self.editable_style(ButtonStyle::Danger);
                    if self.button(canvas, rm, "✕", style) && editing {
                        self.out.push(Intent::EditLayers {
                            id,
                            edit: LayerEdit::Remove(i - 1),
                        });
                    }
                }
                let summary = layers::touches_label(&settings, name);
                let (layer, all, s) = (name.clone(), names.clone(), settings.clone());
                self.layer_menu_button(canvas, menu_r, &summary, false, || {
                    all.iter()
                        .map(|other| {
                            let on = s.layers_touch(&layer, other);
                            item(
                                other.clone(),
                                Some(on),
                                id,
                                LayerEdit::Touch(layer.clone(), other.clone(), !on),
                            )
                        })
                        .collect()
                });
            }
            y += layout::ROW_STEP;
        }
        let add = Rect::new(x, y, w, 24.0);
        if self.row_visible(add) {
            let full = names.len() >= MAX_LAYERS;
            let style = self.editable_style(ButtonStyle::Normal);
            self.tip(
                add,
                if full {
                    "A scene has at most 16 layers"
                } else {
                    "Add a collision layer; the menu beside each says what it collides with"
                },
            );
            if self.button(canvas, add, "+ Add Layer", style) && editing && !full {
                self.out.push(Intent::EditLayers {
                    id,
                    edit: LayerEdit::Add,
                });
            }
        }
        y += 30.0;
        self.dim_lines(
            canvas,
            x,
            y,
            w,
            &[
                "Colliders, tilemaps and terrain pick one in their Layer row.",
                "Scripts: ctx.physics.raycast(..., layers=[\"World\"]).",
            ],
        )
    }

    /// A Layer row for an entity's collider, tilemap or terrain, and for a
    /// collider a Collides With row once the scene has layers.
    pub(super) fn layer_rows(
        &mut self,
        canvas: &mut Canvas,
        x: f32,
        mut y: f32,
        w: f32,
        e: &EntityEntry,
        owner: LayerOwner,
    ) -> f32 {
        let id = e.id;
        let current = match owner {
            LayerOwner::Collider => layers::collider_layer(&e.data).map(String::from),
            LayerOwner::Tilemap => e.data.tilemap.as_ref().map(|m| m.collision_layer.clone()),
            LayerOwner::Terrain => e.data.terrain.as_ref().map(|t| t.collision_layer.clone()),
            LayerOwner::HitVolume => e.data.hit_volume.as_ref().map(|v| v.layer.clone()),
            LayerOwner::Projectile => e.data.projectile.as_ref().map(|p| p.layer.clone()),
        };
        let Some(current) = current else {
            return y;
        };
        let names = self.layer_names.clone();
        let known = names.iter().any(|n| layers::same(n, &current));
        let text = if current.is_empty() {
            DEFAULT_LAYER.to_string()
        } else if known {
            current.clone()
        } else {
            format!("{current} (not in Physics Settings)")
        };
        let all = names.clone();
        let cur = current.clone();
        y = self.menu_row(canvas, x, y, w, "Layer", (&text, !known), || {
            let mut items: Vec<menus::MenuItem> = all
                .iter()
                .map(|n| {
                    item(
                        n.clone(),
                        Some(layers::same(n, &cur)),
                        id,
                        LayerEdit::Set(owner, n.clone()),
                    )
                })
                .collect();
            if all.len() == 1 {
                items.push(menus::MenuItem {
                    label: "   Add layers in a Physics Settings component".into(),
                    shortcut: "",
                    action: None,
                    enabled: false,
                });
            }
            items
        });
        let filters = matches!(
            owner,
            LayerOwner::Collider | LayerOwner::HitVolume | LayerOwner::Projectile
        );
        if !filters || names.len() < 2 {
            return y;
        }
        let list = layers::collides_with(&e.data, owner).cloned();
        let text = layers::collides_with_label(list.as_ref());
        y = self.menu_row(canvas, x, y, w, "Collides With", (&text, false), || {
            let mut items = vec![item(
                "What its layer collides with".into(),
                Some(list.is_none()),
                id,
                LayerEdit::CollidesWith(owner, None),
            )];
            items.push(menus::MenuItem {
                label: "-".into(),
                shortcut: "",
                action: None,
                enabled: true,
            });
            items.extend(names.iter().map(|n| {
                let on = list
                    .as_ref()
                    .is_none_or(|l| l.iter().any(|x| layers::same(x, n)));
                item(
                    n.clone(),
                    Some(on),
                    id,
                    LayerEdit::ToggleCollidesWith(owner, n.clone()),
                )
            }));
            items
        });
        y
    }

    /// A one-line field for layer `n`'s name (commits on Enter).
    fn layer_name_field(&mut self, canvas: &mut Canvas, r: Rect, id: u64, n: u8, text: &str) {
        let target = EditTarget::LayerName(n);
        let editing = self.is_editing(id, target);
        let hot = self.hot(r);
        let bg = if editing {
            color::viewport_bg()
        } else if hot {
            color::hover()
        } else {
            color::field()
        };
        canvas.fill_rounded(r.x, r.y, r.w, r.h, 3.0, bg);
        if editing {
            canvas.stroke_rounded(r.x, r.y, r.w, r.h, 3.0, color::accent(), 1.0);
            self.draw_edit_text(canvas, r, r.x + 6.0);
            self.cursor = CursorHint::Text;
            return;
        }
        canvas.text_clipped(
            r.x + 6.0,
            r.y + (r.h - layout::FONT_SIZE) / 2.0 - 1.0,
            layout::FONT_SIZE,
            text,
            color::text(),
            r.w - 10.0,
        );
        if hot && self.play == PlayState::Editing {
            self.cursor = CursorHint::Text;
            self.tip(r, "Click to rename; everything on it follows");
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

    /// A menu button without a label column.
    fn layer_menu_button(
        &mut self,
        canvas: &mut Canvas,
        b: Rect,
        text: &str,
        warn: bool,
        items: impl FnOnce() -> Vec<menus::MenuItem>,
    ) {
        let hot = self.hot(b);
        canvas.fill_rounded(
            b.x,
            b.y,
            b.w,
            b.h,
            3.0,
            if hot { color::hover() } else { color::raised() },
        );
        let tint = if warn { color::warn() } else { color::text() };
        canvas.text_clipped(
            b.x + 6.0,
            b.y + 3.0,
            layout::FONT_SIZE,
            text,
            tint,
            b.w - 24.0,
        );
        let (cx, cy) = (b.x + b.w - 11.0, b.y + b.h / 2.0);
        canvas.fill_polygon(
            &[(cx - 4.0, cy - 2.0), (cx + 4.0, cy - 2.0), (cx, cy + 3.0)],
            color::text_dim(),
        );
        if hot {
            self.cursor = CursorHint::Pointer;
            self.tip(b, "What this layer collides with");
            if self.p.pressed && self.play == PlayState::Editing {
                let items = items();
                if !items.is_empty() {
                    self.open_menu(b.x, b.y + b.h + 2.0, items);
                }
            }
        }
    }
}
