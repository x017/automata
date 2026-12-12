//! Keyframe clips' values for the components `automata_scene` doesn't
//! own: entity [`Attributes`], an [`AudioSource`]'s volume and whether a
//! hit volume is active.
//!
//! The animator leaves them in a [`KeyedValues`] component (see
//! [`automata_scene::key_anim`]); [`apply_keyed_values`] puts them on the
//! components after each animation step, in both runners.

use automata_assets::key_clip::KeyValue;
use automata_scene::{Entity, KeyedValues, SceneWorld};

use crate::scene_file::{AttributeValue, Attributes};
use crate::AudioSource;

/// A keyed value: property, value, weight.
type Keyed = (String, KeyValue, f32);

fn mix(from: f32, to: f32, w: f32) -> f32 {
    if w >= 1.0 {
        to
    } else {
        from + (to - from) * w
    }
}

/// The attribute after blending `value` in by `weight`, keeping the
/// attribute's type (a number keyed into a whole-number attribute is
/// rounded; text isn't animated). A new attribute takes the key's type.
fn blend(have: Option<&AttributeValue>, value: KeyValue, weight: f32) -> Option<AttributeValue> {
    let v = value.to_array();
    #[allow(clippy::cast_possible_truncation)] // attribute numbers are f64 / i64
    Some(match (have, value) {
        (Some(AttributeValue::Text(_)), _) => return None,
        (Some(AttributeValue::Bool(_)) | None, KeyValue::Bool(b)) => {
            if weight < 0.5 {
                return None;
            }
            AttributeValue::Bool(b)
        }
        (Some(AttributeValue::Bool(_)), _) => {
            if weight < 0.5 {
                return None;
            }
            AttributeValue::Bool(v[0] > 0.5)
        }
        (Some(AttributeValue::Int(i)), _) => {
            AttributeValue::Int(f64::from(mix(*i as f32, v[0], weight)).round() as i64)
        }
        (Some(AttributeValue::Float(f)), _) => {
            AttributeValue::Float(f64::from(mix(*f as f32, v[0], weight)))
        }
        (None, KeyValue::Float(f)) => AttributeValue::Float(f64::from(f)),
        (Some(AttributeValue::Vec3(a)), _) => {
            AttributeValue::Vec3(std::array::from_fn(|i| mix(a[i], v[i], weight)))
        }
        (None, KeyValue::Vec3(a)) => AttributeValue::Vec3(a),
        (Some(AttributeValue::Color(c)), _) => {
            AttributeValue::Color(std::array::from_fn(|i| mix(c[i], v[i], weight)))
        }
        (None, KeyValue::Color(c)) => AttributeValue::Color(c),
    })
}

/// Applies (and clears) the keyframe values animators left for entity
/// attributes (`attributes.<name>`), audio volume
/// (`audio_source.volume`) and hit volumes (`hit_volume.active`). Run after [`automata_scene::animate`]; the
/// core runner and Oberon's Play both do. Returns the entities whose
/// attributes changed.
pub fn apply_keyed_values(world: &mut SceneWorld) -> Vec<Entity> {
    let mut changed = Vec::new();
    let pending: Vec<(Entity, Vec<Keyed>)> = world
        .query_mut::<(Entity, &mut KeyedValues)>()
        .into_iter()
        .filter(|(_, k)| !k.0.is_empty())
        .map(|(e, k)| (e, std::mem::take(&mut k.0)))
        .collect();
    for (entity, values) in pending {
        for (property, value, weight) in values {
            if property == "audio_source.volume" {
                if let Ok(mut source) = world.get::<&mut AudioSource>(entity) {
                    source.volume = mix(source.volume, value.to_array()[0], weight).max(0.0);
                }
                continue;
            }
            if property == "hit_volume.active" {
                // A flag steps: the stronger side of a blend wins.
                if weight >= 0.5 {
                    if let Ok(mut volume) = world.get::<&mut automata_physics::HitVolume>(entity) {
                        volume.active = value.to_array()[0] > 0.5;
                    }
                }
                continue;
            }
            let Some(name) = property.strip_prefix("attributes.") else {
                continue;
            };
            let has = world.get::<&Attributes>(entity).is_ok();
            if !has {
                if let Some(new) = blend(None, value, weight) {
                    let mut attributes = Attributes::default();
                    attributes.0.insert(name.to_string(), new);
                    let _ = world.insert_one(entity, attributes);
                    changed.push(entity);
                }
                continue;
            }
            if let Ok(mut attributes) = world.get::<&mut Attributes>(entity) {
                if let Some(new) = blend(attributes.0.get(name), value, weight) {
                    if attributes.0.get(name) != Some(&new) {
                        attributes.0.insert(name.to_string(), new);
                        if !changed.contains(&entity) {
                            changed.push(entity);
                        }
                    }
                }
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attributes_keep_their_type_and_volume_follows() {
        let mut world = SceneWorld::new();
        let mut attributes = Attributes::default();
        attributes.0.insert("hp".into(), AttributeValue::Int(10));
        attributes
            .0
            .insert("name".into(), AttributeValue::Text("Bo".into()));
        let e = world.spawn((
            attributes,
            AudioSource::default(),
            KeyedValues(vec![
                ("attributes.hp".into(), KeyValue::Float(14.6), 1.0),
                ("attributes.name".into(), KeyValue::Float(1.0), 1.0),
                ("attributes.lit".into(), KeyValue::Bool(true), 1.0),
                (
                    "attributes.tint".into(),
                    KeyValue::Color([1.0, 0.0, 0.0, 1.0]),
                    0.5,
                ),
                ("audio_source.volume".into(), KeyValue::Float(0.25), 1.0),
            ]),
        ));
        let _ = apply_keyed_values(&mut world);
        let attributes = Attributes::clone(&world.get::<&Attributes>(e).unwrap());
        assert_eq!(attributes.0["hp"], AttributeValue::Int(15));
        assert_eq!(attributes.0["name"], AttributeValue::Text("Bo".into()));
        assert_eq!(attributes.0["lit"], AttributeValue::Bool(true));
        assert_eq!(
            attributes.0["tint"],
            AttributeValue::Color([1.0, 0.0, 0.0, 1.0])
        );
        assert!((world.get::<&AudioSource>(e).unwrap().volume - 0.25).abs() < 1e-6);
        assert_eq!(world.get::<&KeyedValues>(e).unwrap().0.len(), 0);
        // An entity without attributes gets them.
        let bare = world.spawn((KeyedValues(vec![(
            "attributes.speed".into(),
            KeyValue::Float(2.0),
            1.0,
        )]),));
        let _ = apply_keyed_values(&mut world);
        assert_eq!(
            world.get::<&Attributes>(bare).unwrap().0["speed"],
            AttributeValue::Float(2.0)
        );
    }

    #[test]
    fn keys_switch_hit_volumes() {
        let mut world = SceneWorld::new();
        let e = world.spawn((
            automata_physics::HitVolume::sphere(0.2),
            KeyedValues(vec![(
                "hit_volume.active".into(),
                KeyValue::Bool(true),
                1.0,
            )]),
        ));
        let _ = apply_keyed_values(&mut world);
        assert!(world.get::<&automata_physics::HitVolume>(e).unwrap().active);
        // The weaker side of a blend leaves it be.
        world.get::<&mut KeyedValues>(e).unwrap().0.push((
            "hit_volume.active".into(),
            KeyValue::Bool(false),
            0.3,
        ));
        let _ = apply_keyed_values(&mut world);
        assert!(world.get::<&automata_physics::HitVolume>(e).unwrap().active);
        world.get::<&mut KeyedValues>(e).unwrap().0.push((
            "hit_volume.active".into(),
            KeyValue::Bool(false),
            1.0,
        ));
        let _ = apply_keyed_values(&mut world);
        assert!(!world.get::<&automata_physics::HitVolume>(e).unwrap().active);
    }
}
