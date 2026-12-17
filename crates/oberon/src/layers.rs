//! Collision layers in the Inspector: the scene's layer list and table on
//! its Physics Settings, and the layer of each collider, tilemap, terrain
//! and hit volume (see [`automata_physics::layers`]).
//!
//! Renaming or removing a layer edits the whole scene at once, so nothing
//! is left pointing at a name that's gone.

use automata_core::EntityData;
use automata_physics::{DEFAULT_LAYER, MAX_LAYERS};

/// Names offered in turn by [`LayerEdit::Add`].
const SUGGESTED: [&str; 6] = [
    "Player", "Enemies", "Pickups", "Bullets", "World", "Triggers",
];

/// The longest layer name.
pub const MAX_NAME: usize = 32;

/// Which part of an entity a [`LayerEdit::Set`] puts on a layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerOwner {
    /// Its 3D or 2D collider.
    Collider,
    /// Its tilemap's cells.
    Tilemap,
    /// Its terrain.
    Terrain,
    /// Its hit volume.
    HitVolume,
    /// Its projectile (the shots fired from its prefab).
    Projectile,
}

/// A collision layer edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayerEdit {
    /// Adds a layer to the Physics Settings (the next free name).
    Add,
    /// Removes layer `n` of the settings' list (0 is the first after
    /// Default); what was on it goes to Default.
    Remove(usize),
    /// Renames layer `n` of the settings' list; everything on it follows.
    Rename(usize, String),
    /// Makes two layers collide or pass through each other.
    Touch(String, String, bool),
    /// Puts the entity's collider, tilemap or terrain on a layer
    /// ("" is Default).
    Set(LayerOwner, String),
    /// Sets which layers the entity's collider (or hit volume) collides
    /// with (`None`: whatever its layer does).
    CollidesWith(LayerOwner, Option<Vec<String>>),
    /// Adds or takes one layer from the collider's (or hit volume's)
    /// Collides With (starting from every layer when it has none).
    ToggleCollidesWith(LayerOwner, String),
}

/// The scene's layer names, Default first, from the first Physics
/// Settings in `entities`.
pub fn scene_layers<'a>(entities: impl IntoIterator<Item = &'a EntityData>) -> Vec<String> {
    let mut names = vec![DEFAULT_LAYER.to_string()];
    if let Some(s) = entities
        .into_iter()
        .find_map(|d| d.physics_settings.as_ref())
    {
        names.extend(
            s.collision_layers()
                .names()
                .into_iter()
                .skip(1)
                .map(String::from),
        );
    }
    names
}

/// Whether two names mean the same layer ("" is Default).
#[must_use]
pub fn same(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        let s = s.trim();
        if s.is_empty() || s.eq_ignore_ascii_case(DEFAULT_LAYER) {
            String::new()
        } else {
            s.to_string()
        }
    };
    norm(a) == norm(b)
}

/// The layer an entity's collider is on ("" for Default).
#[must_use]
pub fn collider_layer(d: &EntityData) -> Option<&str> {
    d.collider_3d
        .as_ref()
        .map(|c| c.layer.as_str())
        .or_else(|| d.collider_2d.as_ref().map(|c| c.layer.as_str()))
}

/// What an entity's collider (or, for [`LayerOwner::HitVolume`], its hit
/// volume) collides with (`None`: its layer's choice).
#[must_use]
pub fn collides_with(d: &EntityData, owner: LayerOwner) -> Option<&Vec<String>> {
    if owner == LayerOwner::HitVolume {
        return d.hit_volume.as_ref()?.collides_with.as_ref();
    }
    if owner == LayerOwner::Projectile {
        return d.projectile.as_ref()?.collides_with.as_ref();
    }
    d.collider_3d
        .as_ref()
        .map(|c| c.collides_with.as_ref())
        .or_else(|| d.collider_2d.as_ref().map(|c| c.collides_with.as_ref()))
        .flatten()
}

/// Applies `edit` for entity `target` of `entities` (the scene, in
/// order). Returns whether anything changed.
pub fn apply(edit: &LayerEdit, target: usize, entities: &mut [EntityData]) -> bool {
    let before: Vec<EntityData> = entities.to_vec();
    match edit {
        LayerEdit::Add => add(target, entities),
        LayerEdit::Remove(n) => remove(target, *n, entities),
        LayerEdit::Rename(n, to) => rename(target, *n, to, entities),
        LayerEdit::Touch(a, b, touch) => {
            if let Some(s) = entities
                .get_mut(target)
                .and_then(|d| d.physics_settings.as_mut())
            {
                s.set_layers_touch(a, b, *touch);
            }
        }
        LayerEdit::Set(owner, name) => {
            let name = if same(name, "") {
                String::new()
            } else {
                name.trim().to_string()
            };
            if let Some(d) = entities.get_mut(target) {
                set_layer(d, *owner, name);
            }
        }
        LayerEdit::CollidesWith(owner, list) => {
            if let Some(d) = entities.get_mut(target) {
                set_collides_with(d, *owner, list.clone());
            }
        }
        LayerEdit::ToggleCollidesWith(owner, name) => {
            let all = scene_layers(entities.iter());
            if let Some(d) = entities.get_mut(target) {
                let mut list = collides_with(d, *owner).cloned().unwrap_or(all);
                if let Some(i) = list.iter().position(|n| same(n, name)) {
                    list.remove(i);
                } else {
                    list.push(name.clone());
                }
                set_collides_with(d, *owner, Some(list));
            }
        }
    }
    entities != before.as_slice()
}

fn set_layer(d: &mut EntityData, owner: LayerOwner, name: String) {
    match owner {
        LayerOwner::Collider => {
            if let Some(c) = &mut d.collider_3d {
                c.layer.clone_from(&name);
            }
            if let Some(c) = &mut d.collider_2d {
                c.layer = name;
            }
        }
        LayerOwner::Tilemap => {
            if let Some(m) = &mut d.tilemap {
                m.collision_layer = name;
            }
        }
        LayerOwner::Terrain => {
            if let Some(t) = &mut d.terrain {
                t.collision_layer = name;
            }
        }
        LayerOwner::HitVolume => {
            if let Some(v) = &mut d.hit_volume {
                v.layer = name;
            }
        }
        LayerOwner::Projectile => {
            if let Some(p) = &mut d.projectile {
                p.layer = name;
            }
        }
    }
}

fn set_collides_with(d: &mut EntityData, owner: LayerOwner, list: Option<Vec<String>>) {
    if owner == LayerOwner::HitVolume {
        if let Some(v) = &mut d.hit_volume {
            v.collides_with = list;
        }
        return;
    }
    if owner == LayerOwner::Projectile {
        if let Some(p) = &mut d.projectile {
            p.collides_with = list;
        }
        return;
    }
    if let Some(c) = &mut d.collider_3d {
        c.collides_with.clone_from(&list);
    }
    if let Some(c) = &mut d.collider_2d {
        c.collides_with = list;
    }
}

/// Whether `name` can be a new layer's name next to `taken`.
#[must_use]
pub fn valid_name(name: &str, taken: &[String]) -> bool {
    let name = name.trim();
    !name.is_empty()
        && name.chars().count() <= MAX_NAME
        && !name.eq_ignore_ascii_case(DEFAULT_LAYER)
        && !taken.iter().any(|t| t == name)
}

fn add(target: usize, entities: &mut [EntityData]) {
    let Some(s) = entities
        .get_mut(target)
        .and_then(|d| d.physics_settings.as_mut())
    else {
        return;
    };
    if s.layers.len() + 1 >= MAX_LAYERS {
        return;
    }
    let name = SUGGESTED
        .iter()
        .map(ToString::to_string)
        .chain((2..=MAX_LAYERS + SUGGESTED.len()).map(|n| format!("Layer {n}")))
        .find(|n| valid_name(n, &s.layers));
    if let Some(name) = name {
        s.layers.push(name);
    }
}

/// Every place an entity names a layer, for renaming and removing.
fn each_name(d: &mut EntityData, mut f: impl FnMut(&mut String)) {
    if let Some(c) = &mut d.collider_3d {
        f(&mut c.layer);
        c.collides_with.iter_mut().flatten().for_each(&mut f);
    }
    if let Some(c) = &mut d.collider_2d {
        f(&mut c.layer);
        c.collides_with.iter_mut().flatten().for_each(&mut f);
    }
    if let Some(m) = &mut d.tilemap {
        f(&mut m.collision_layer);
    }
    if let Some(t) = &mut d.terrain {
        f(&mut t.collision_layer);
    }
    if let Some(v) = &mut d.hit_volume {
        f(&mut v.layer);
        v.collides_with.iter_mut().flatten().for_each(&mut f);
    }
    if let Some(p) = &mut d.projectile {
        f(&mut p.layer);
        p.collides_with.iter_mut().flatten().for_each(&mut f);
    }
}

fn rename(target: usize, n: usize, to: &str, entities: &mut [EntityData]) {
    let to = to.trim().to_string();
    let Some(s) = entities
        .get_mut(target)
        .and_then(|d| d.physics_settings.as_mut())
    else {
        return;
    };
    let Some(from) = s.layers.get(n).cloned() else {
        return;
    };
    let others: Vec<String> = s
        .layers
        .iter()
        .enumerate()
        .filter(|&(i, _)| i != n)
        .map(|(_, l)| l.clone())
        .collect();
    if from == to || !valid_name(&to, &others) {
        return;
    }
    s.layers[n].clone_from(&to);
    for (a, b) in &mut s.ignore {
        for name in [a, b] {
            if *name == from {
                name.clone_from(&to);
            }
        }
    }
    for d in entities.iter_mut() {
        each_name(d, |name| {
            if *name == from {
                name.clone_from(&to);
            }
        });
    }
}

fn remove(target: usize, n: usize, entities: &mut [EntityData]) {
    let Some(s) = entities
        .get_mut(target)
        .and_then(|d| d.physics_settings.as_mut())
    else {
        return;
    };
    if n >= s.layers.len() {
        return;
    }
    let gone = s.layers.remove(n);
    s.ignore.retain(|(a, b)| *a != gone && *b != gone);
    for d in entities.iter_mut() {
        if let Some(c) = &mut d.collider_3d {
            if let Some(list) = &mut c.collides_with {
                list.retain(|l| *l != gone);
            }
        }
        if let Some(c) = &mut d.collider_2d {
            if let Some(list) = &mut c.collides_with {
                list.retain(|l| *l != gone);
            }
        }
        if let Some(list) = d.hit_volume.as_mut().and_then(|v| v.collides_with.as_mut()) {
            list.retain(|l| *l != gone);
        }
        if let Some(list) = d.projectile.as_mut().and_then(|p| p.collides_with.as_mut()) {
            list.retain(|l| *l != gone);
        }
        each_name(d, |name| {
            if *name == gone {
                name.clear();
            }
        });
    }
}

/// A short summary of a collider's Collides With for its menu button.
#[must_use]
pub fn collides_with_label(list: Option<&Vec<String>>) -> String {
    match list {
        None => "What its layer collides with".to_string(),
        Some(l) if l.is_empty() => "Nothing".to_string(),
        Some(l) => l
            .iter()
            .map(|n| {
                if same(n, "") {
                    DEFAULT_LAYER
                } else {
                    n.as_str()
                }
            })
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// The layers `layer` collides with in these settings, for its menu
/// button ("Everything", "Nothing" or a list).
#[must_use]
pub fn touches_label(settings: &automata_physics::PhysicsSettings, layer: &str) -> String {
    let all = scene_layers_of(settings);
    let on: Vec<&str> = all
        .iter()
        .filter(|other| settings.layers_touch(layer, other))
        .map(String::as_str)
        .collect();
    if on.len() == all.len() {
        "Everything".to_string()
    } else if on.is_empty() {
        "Nothing".to_string()
    } else {
        on.join(", ")
    }
}

/// These settings' layer names, Default first.
#[must_use]
pub fn scene_layers_of(settings: &automata_physics::PhysicsSettings) -> Vec<String> {
    settings
        .collision_layers()
        .names()
        .into_iter()
        .map(String::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use automata_physics::{Collider2D, Collider3D, PhysicsSettings};

    fn scene() -> Vec<EntityData> {
        let settings = EntityData {
            name: Some("Physics".into()),
            physics_settings: Some(PhysicsSettings {
                layers: vec!["Player".into(), "Coins".into()],
                ignore: vec![("Coins".into(), "Coins".into())],
                ..PhysicsSettings::default()
            }),
            ..EntityData::default()
        };
        let coin = EntityData {
            name: Some("Coin".into()),
            collider_2d: Some(
                Collider2D::ball(0.5)
                    .on_layer("Coins")
                    .colliding_with(&["Player", "Coins"]),
            ),
            ..EntityData::default()
        };
        let mut map = automata_scene::Tilemap::new(2, 2);
        map.collision_layer = "Coins".into();
        let tiles = EntityData {
            name: Some("Tiles".into()),
            tilemap: Some(map),
            ..EntityData::default()
        };
        let hero = EntityData {
            name: Some("Hero".into()),
            collider_3d: Some(Collider3D::ball(0.5).on_layer("Player")),
            ..EntityData::default()
        };
        vec![settings, coin, tiles, hero]
    }

    #[test]
    fn add_offers_free_names_up_to_the_limit() {
        let mut s = scene();
        assert!(apply(&LayerEdit::Add, 0, &mut s));
        assert_eq!(
            scene_layers(s.iter()),
            ["Default", "Player", "Coins", "Enemies"]
        );
        while apply(&LayerEdit::Add, 0, &mut s) {}
        let layers = &s[0].physics_settings.as_ref().unwrap().layers;
        assert_eq!(layers.len(), MAX_LAYERS - 1);
        assert!(layers.contains(&"Layer 2".to_string()));
        // Not on an entity without settings.
        assert!(!apply(&LayerEdit::Add, 1, &mut s));
    }

    #[test]
    fn rename_follows_through_the_scene() {
        let mut s = scene();
        assert!(apply(&LayerEdit::Rename(1, " Gems ".into()), 0, &mut s));
        let settings = s[0].physics_settings.as_ref().unwrap();
        assert_eq!(settings.layers, ["Player", "Gems"]);
        assert_eq!(settings.ignore, [("Gems".to_string(), "Gems".to_string())]);
        let coin = s[1].collider_2d.as_ref().unwrap();
        assert_eq!(coin.layer, "Gems");
        assert_eq!(
            coin.collides_with.as_deref(),
            Some(&["Player".to_string(), "Gems".to_string()][..])
        );
        assert_eq!(s[2].tilemap.as_ref().unwrap().collision_layer, "Gems");
        // Taken, Default, empty or too long: refused.
        for bad in ["Player", "default", "  ", &"x".repeat(MAX_NAME + 1)] {
            assert!(
                !apply(&LayerEdit::Rename(1, bad.into()), 0, &mut s),
                "{bad}"
            );
        }
    }

    #[test]
    fn remove_sends_its_things_to_default() {
        let mut s = scene();
        assert!(apply(&LayerEdit::Remove(1), 0, &mut s));
        let settings = s[0].physics_settings.as_ref().unwrap();
        assert_eq!(settings.layers, ["Player"]);
        assert_eq!(settings.ignore.len(), 0);
        let coin = s[1].collider_2d.as_ref().unwrap();
        assert_eq!(coin.layer, "");
        assert_eq!(
            coin.collides_with.as_deref(),
            Some(&["Player".to_string()][..])
        );
        assert_eq!(s[2].tilemap.as_ref().unwrap().collision_layer, "");
        assert_eq!(s[3].collider_3d.as_ref().unwrap().layer, "Player");
    }

    #[test]
    fn hit_volumes_have_their_own_layer_and_follow_renames() {
        let mut s = scene();
        s[3].hit_volume = Some(automata_physics::HitVolume::sphere(0.2));
        assert!(apply(
            &LayerEdit::Set(LayerOwner::HitVolume, "Coins".into()),
            3,
            &mut s
        ));
        assert!(apply(
            &LayerEdit::ToggleCollidesWith(LayerOwner::HitVolume, "Coins".into()),
            3,
            &mut s
        ));
        let v = s[3].hit_volume.clone().unwrap();
        assert_eq!(v.layer, "Coins");
        assert_eq!(v.collides_with.unwrap(), ["Default", "Player"]);
        // The collider beside it is left alone.
        assert_eq!(s[3].collider_3d.as_ref().unwrap().layer, "Player");
        assert_eq!(collides_with(&s[3], LayerOwner::Collider), None);
        assert!(apply(&LayerEdit::Rename(0, "Hero".into()), 0, &mut s));
        let v = s[3].hit_volume.clone().unwrap();
        assert_eq!(v.collides_with.unwrap(), ["Default", "Hero"]);
        assert!(apply(&LayerEdit::Remove(1), 0, &mut s));
        assert_eq!(s[3].hit_volume.as_ref().unwrap().layer, "");
    }

    #[test]
    fn touch_and_collides_with_edits() {
        let mut s = scene();
        assert!(apply(
            &LayerEdit::Touch("Player".into(), "Default".into(), false),
            0,
            &mut s
        ));
        let settings = s[0].physics_settings.clone().unwrap();
        assert!(!settings.layers_touch("", "Player"));
        assert_eq!(touches_label(&settings, "Player"), "Player, Coins");
        assert_eq!(touches_label(&settings, "Coins"), "Default, Player");
        assert_eq!(touches_label(&PhysicsSettings::default(), ""), "Everything");

        // The hero starts with its layer's choice; a toggle starts from all.
        assert!(apply(
            &LayerEdit::ToggleCollidesWith(LayerOwner::Collider, "Coins".into()),
            3,
            &mut s
        ));
        assert_eq!(
            collides_with(&s[3], LayerOwner::Collider).unwrap(),
            &["Default", "Player"]
        );
        assert_eq!(
            collides_with_label(collides_with(&s[3], LayerOwner::Collider)),
            "Default, Player"
        );
        assert!(apply(
            &LayerEdit::CollidesWith(LayerOwner::Collider, None),
            3,
            &mut s
        ));
        assert_eq!(
            collides_with_label(collides_with(&s[3], LayerOwner::Collider)),
            "What its layer collides with"
        );

        assert!(apply(
            &LayerEdit::Set(LayerOwner::Collider, "Default".into()),
            3,
            &mut s
        ));
        assert_eq!(collider_layer(&s[3]), Some(""));
        assert!(apply(
            &LayerEdit::Set(LayerOwner::Tilemap, "Player".into()),
            2,
            &mut s
        ));
        assert_eq!(s[2].tilemap.as_ref().unwrap().collision_layer, "Player");
        assert!(!apply(
            &LayerEdit::Set(LayerOwner::Tilemap, "Player".into()),
            2,
            &mut s
        ));
    }
}
