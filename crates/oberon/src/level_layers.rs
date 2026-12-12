//! The Layers panel's model: a 2D level's draw layers (see
//! [`automata_scene::layers2d`]).
//!
//! The scene keeps its layers in a [`Layers2D`] on one entity, "Layers".
//! Sprites and tilemaps say which layer they're on with their `layer`
//! number, so a layer holds tilemaps and objects alike. Layers in use that
//! have no entry yet still show (as plain "Layer N" rows) and get one the
//! first time they're changed.
//!
//! Collision layers are something else (see [`crate::layers`]).

use automata_core::scene_file::EntityData;
use automata_scene::{Layer2D, Layers2D};

/// The entity that keeps a scene's layers is called this.
pub const LAYERS_ENTITY: &str = "Layers";

/// A scene-wide layer edit (one undo step).
#[derive(Debug, Clone, PartialEq)]
pub enum LevelLayerEdit {
    /// Gives the scene its "Layers" entity, with the layers in use (the
    /// document adds the entity; on its own this changes nothing).
    SetUp,
    /// Adds a layer above the top one.
    Add,
    /// Forgets layer `order`'s name and look (what's on it stays).
    Remove(i32),
    /// Renames layer `order` (giving it an entry if it has none).
    Rename(i32, String),
    /// Swaps layer `order` with the next one up (`true`) or down, and
    /// moves what's on them along.
    Move(i32, bool),
    /// Puts entities (by index) on layer `order`.
    Assign(Vec<usize>, i32),
}

/// Where a scene keeps its layers: the index of the entity with a
/// [`Layers2D`].
#[must_use]
pub fn layers_index(datas: &[EntityData]) -> Option<usize> {
    datas.iter().position(|d| d.layers_2d.is_some())
}

/// The draw layer an entity is on, if it draws in 2D.
#[must_use]
pub fn layer_of(data: &EntityData) -> Option<i32> {
    data.tilemap
        .as_ref()
        .map(|m| m.layer)
        .or_else(|| data.sprite.as_ref().map(|s| s.layer))
}

fn set_layer(data: &mut EntityData, order: i32) {
    if let Some(m) = &mut data.tilemap {
        m.layer = order;
    }
    if let Some(s) = &mut data.sprite {
        s.layer = order;
    }
}

/// One row of the Layers panel.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerRow {
    /// Its settings (defaults for a layer with no entry yet).
    pub layer: Layer2D,
    /// Whether the scene has an entry for it.
    pub saved: bool,
    /// How many sprites and tilemaps are on it.
    pub count: usize,
    /// How many of them are tilemaps.
    pub maps: usize,
}

/// A default name for draw layer `order` from what's on it: a lone
/// tilemap's name, else "Layer N".
fn default_name(datas: &[EntityData], order: i32) -> String {
    let maps: Vec<&EntityData> = datas
        .iter()
        .filter(|d| d.tilemap.as_ref().is_some_and(|m| m.layer == order))
        .collect();
    match maps.as_slice() {
        [one] => one.name.clone().unwrap_or_else(|| format!("Layer {order}")),
        _ => format!("Layer {order}"),
    }
}

/// The panel's rows, top layer first: every saved layer and every draw
/// layer something is on.
#[must_use]
pub fn rows(datas: &[EntityData]) -> Vec<LayerRow> {
    let saved: Vec<Layer2D> = layers_index(datas)
        .and_then(|i| datas[i].layers_2d.as_ref())
        .map(|l| l.layers.clone())
        .unwrap_or_default();
    let mut orders: Vec<i32> = saved.iter().map(|l| l.order).collect();
    orders.extend(datas.iter().filter_map(layer_of));
    orders.sort_unstable();
    orders.dedup();
    orders
        .into_iter()
        .rev()
        .map(|order| {
            let on: Vec<&EntityData> = datas
                .iter()
                .filter(|d| layer_of(d) == Some(order))
                .collect();
            let found = saved.iter().find(|l| l.order == order);
            LayerRow {
                layer: found
                    .cloned()
                    .unwrap_or_else(|| Layer2D::new(&default_name(datas, order), order)),
                saved: found.is_some(),
                count: on.len(),
                maps: on.iter().filter(|d| d.tilemap.is_some()).count(),
            }
        })
        .collect()
}

/// The [`Layers2D`] a scene would start with: an entry for every layer in
/// use, named after what's on it.
#[must_use]
pub fn discover(datas: &[EntityData]) -> Layers2D {
    let mut rows = rows(datas);
    rows.reverse();
    Layers2D::new(rows.into_iter().map(|r| r.layer).collect())
}

/// Makes sure the scene's [`Layers2D`] has an entry for `order` and
/// returns it. `datas[at]` must hold the [`Layers2D`].
fn entry(datas: &mut [EntityData], at: usize, order: i32) -> Option<&mut Layer2D> {
    let name = default_name(datas, order);
    let layers = datas[at].layers_2d.as_mut()?;
    if layers.get(order).is_none() {
        layers.layers.push(Layer2D::new(&name, order));
    }
    layers.get_mut(order)
}

/// Applies `edit`; `datas[at]` holds the scene's [`Layers2D`] (see
/// [`layers_index`]). Returns whether anything changed.
pub fn apply(edit: &LevelLayerEdit, at: usize, datas: &mut [EntityData]) -> bool {
    if datas.get(at).is_none_or(|d| d.layers_2d.is_none()) {
        return false;
    }
    match edit {
        LevelLayerEdit::SetUp => false,
        LevelLayerEdit::Add => {
            let top = rows(datas).first().map_or(-1, |r| r.layer.order);
            let order = top + 1;
            let n = rows(datas).len() + 1;
            let Some(layers) = datas[at].layers_2d.as_mut() else {
                return false;
            };
            layers
                .layers
                .push(Layer2D::new(&format!("Layer {n}"), order));
            true
        }
        LevelLayerEdit::Remove(order) => {
            let Some(layers) = datas[at].layers_2d.as_mut() else {
                return false;
            };
            let before = layers.layers.len();
            layers.layers.retain(|l| l.order != *order);
            layers.layers.len() != before
        }
        LevelLayerEdit::Rename(order, name) => {
            let name = name.trim();
            if name.is_empty() {
                return false;
            }
            let new = datas[at]
                .layers_2d
                .as_ref()
                .is_some_and(|l| l.get(*order).is_none());
            let Some(layer) = entry(datas, at, *order) else {
                return false;
            };
            if layer.name == name && !new {
                return false;
            }
            layer.name = name.to_string();
            true
        }
        LevelLayerEdit::Move(order, up) => {
            // Rows run top first.
            let orders: Vec<i32> = rows(datas).iter().map(|r| r.layer.order).collect();
            let Some(i) = orders.iter().position(|o| o == order) else {
                return false;
            };
            let j = if *up { i.checked_sub(1) } else { Some(i + 1) };
            let Some(&other) = j.and_then(|j| orders.get(j)) else {
                return false;
            };
            // Both get entries so their names and looks travel with them.
            entry(datas, at, *order);
            entry(datas, at, other);
            for d in datas.iter_mut() {
                match layer_of(d) {
                    Some(l) if l == *order => set_layer(d, other),
                    Some(l) if l == other => set_layer(d, *order),
                    _ => {}
                }
            }
            let Some(layers) = datas[at].layers_2d.as_mut() else {
                return false;
            };
            for l in &mut layers.layers {
                if l.order == *order {
                    l.order = other;
                } else if l.order == other {
                    l.order = *order;
                }
            }
            true
        }
        LevelLayerEdit::Assign(indices, order) => {
            let mut changed = false;
            for &i in indices {
                if let Some(d) = datas.get_mut(i) {
                    if layer_of(d).is_some_and(|l| l != *order) {
                        set_layer(d, *order);
                        changed = true;
                    }
                }
            }
            if changed {
                entry(datas, at, *order);
            }
            changed
        }
    }
}

/// Whether the entity sits on a layer that's locked in the editor
/// (`layers`: the scene's).
#[must_use]
pub fn locked(layers: Option<&Layers2D>, data: &EntityData) -> bool {
    layers.zip(layer_of(data)).is_some_and(|(l, o)| l.locked(o))
}

/// Whether the entity sits on a layer that's hidden in the editor.
#[must_use]
pub fn hidden(layers: Option<&Layers2D>, data: &EntityData) -> bool {
    layers.zip(layer_of(data)).is_some_and(|(l, o)| l.hidden(o))
}

#[cfg(test)]
mod tests {
    use super::*;
    use automata_scene::{Sprite2D, Tilemap};

    fn named(name: &str) -> EntityData {
        EntityData {
            name: Some(name.into()),
            ..EntityData::default()
        }
    }

    fn level() -> Vec<EntityData> {
        let mut sky = named("Sky");
        sky.sprite = Some(Sprite2D {
            layer: -10,
            ..Sprite2D::default()
        });
        let mut ground = named("Ground");
        ground.tilemap = Some(Tilemap::new(8, 8));
        let mut coin = named("Coin");
        coin.sprite = Some(Sprite2D {
            layer: 2,
            ..Sprite2D::default()
        });
        vec![sky, ground, coin.clone(), coin, named("Camera")]
    }

    #[test]
    fn layers_in_use_show_top_first_and_are_named_after_their_map() {
        let datas = level();
        let rows = rows(&datas);
        let names: Vec<(&str, i32, usize, bool)> = rows
            .iter()
            .map(|r| (r.layer.name.as_str(), r.layer.order, r.count, r.saved))
            .collect();
        assert_eq!(
            names,
            [
                ("Layer 2", 2, 2, false),
                ("Ground", 0, 1, false),
                ("Layer -10", -10, 1, false)
            ]
        );
        assert_eq!(rows[1].maps, 1);
        let found = discover(&datas);
        assert_eq!(
            found.layers.iter().map(|l| l.order).collect::<Vec<_>>(),
            [-10, 0, 2]
        );
    }

    #[test]
    fn edits_rename_add_reorder_and_assign_in_one_list() {
        let mut datas = level();
        datas.push(EntityData {
            layers_2d: Some(Layers2D::default()),
            ..named(LAYERS_ENTITY)
        });
        let at = layers_index(&datas).unwrap();
        assert!(apply(
            &LevelLayerEdit::Rename(-10, "Sky".into()),
            at,
            &mut datas
        ));
        assert!(!apply(
            &LevelLayerEdit::Rename(-10, "Sky".into()),
            at,
            &mut datas
        ));
        assert!(rows(&datas).last().unwrap().saved);
        assert!(apply(&LevelLayerEdit::Add, at, &mut datas));
        assert_eq!(rows(&datas)[0].layer.order, 3, "above the top");
        // Ground (0) goes up past the coins (2): they swap numbers.
        assert!(apply(&LevelLayerEdit::Move(0, true), at, &mut datas));
        assert_eq!(datas[1].tilemap.as_ref().unwrap().layer, 2);
        assert_eq!(datas[2].sprite.as_ref().unwrap().layer, 0);
        let rows_now: Vec<(String, i32)> = rows(&datas)
            .into_iter()
            .map(|r| (r.layer.name, r.layer.order))
            .collect();
        assert_eq!(rows_now[1], ("Ground".into(), 2), "the name moves along");
        assert!(
            !apply(&LevelLayerEdit::Move(3, true), at, &mut datas),
            "already on top"
        );
        // A coin onto the sky layer; the camera has no layer to move.
        assert!(apply(
            &LevelLayerEdit::Assign(vec![2, 4], -10),
            at,
            &mut datas
        ));
        assert_eq!(datas[2].sprite.as_ref().unwrap().layer, -10);
        assert!(apply(&LevelLayerEdit::Remove(3), at, &mut datas));
        assert!(!apply(&LevelLayerEdit::Remove(3), at, &mut datas));
        let layers = datas[at].layers_2d.clone().unwrap();
        let mut locked_sky = layers.clone();
        locked_sky.get_mut(-10).unwrap().locked = true;
        assert!(locked(Some(&locked_sky), &datas[0]) && !locked(Some(&locked_sky), &datas[1]));
        assert!(!hidden(Some(&layers), &datas[0]) && !locked(None, &datas[0]));
    }
}
