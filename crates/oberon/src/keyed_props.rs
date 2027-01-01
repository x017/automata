//! Keyable properties on the editor's entity data: what a keyframe
//! clip's property path (`"transform.position"`, see
//! [`automata_assets::key_clip::KEYABLE`]) reads and writes on an
//! [`EntityData`]. The Animation panel poses the scene with them and
//! turns edits into keys while recording.
//!
//! Rotations are Euler degrees here, like clip files (the scene keeps
//! radians). The material's shader numbers live in the material file, not
//! on the entity, so they aren't read or written here.

use automata_assets::key_clip::{KeyValue, KEYABLE};
use automata_core::scene_file::{AttributeValue, EntityData};

/// Whether the entity is shown (not Hidden): what the Timeline's
/// Visibility tracks pose. Clips can't key it, so [`keyable`] leaves it
/// out.
pub const VISIBLE: &str = "visible";

/// The keyable properties `data` has the components for, in
/// [`KEYABLE`] order, then its attributes (text attributes can't be
/// keyed).
#[must_use]
pub fn keyable(data: &EntityData) -> Vec<String> {
    let mut out: Vec<String> = KEYABLE
        .iter()
        .map(|(p, _, _)| *p)
        .filter(|p| read(data, p).is_some())
        .map(str::to_string)
        .collect();
    for (name, value) in &data.attributes {
        if !matches!(value, AttributeValue::Text(_)) {
            out.push(format!("attributes.{name}"));
        }
    }
    out
}

/// A short name for a property in lists: `"Position"`, `"Point Light
/// Intensity"`, `"floor"` for an attribute.
#[must_use]
pub fn label(property: &str) -> String {
    if let Some(name) = property.strip_prefix("attributes.") {
        return name.to_string();
    }
    let (component, field) = property.split_once('.').unwrap_or(("", property));
    let words = |s: &str| {
        s.split('_')
            .filter(|w| !w.is_empty())
            .map(|w| {
                let mut c = w.chars();
                c.next()
                    .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    match component {
        "transform" => words(field),
        "mesh_visual" => match field {
            "color" => "Colour".into(),
            "emissive" => "Glow".into(),
            _ => words(field),
        },
        "material" => format!("Shader {field}"),
        "weather" => match field {
            "fog_noise" => "Weather Fog Banks".into(),
            "haze_color" => "Weather Haze Colour".into(),
            _ => format!("Weather {}", words(field)),
        },
        _ => {
            let field = if field == "color" { "colour" } else { field };
            format!("{} {}", words(component), words(field))
        }
    }
}

fn rgb(c: [f32; 3]) -> KeyValue {
    KeyValue::Vec3(c)
}

fn three(v: KeyValue) -> [f32; 3] {
    let a = v.to_array();
    [a[0], a[1], a[2]]
}

/// The value of `property` on `data` (`None` without the component, for
/// a text attribute, or for a path that isn't keyable here).
#[must_use]
pub fn read(data: &EntityData, property: &str) -> Option<KeyValue> {
    if let Some(name) = property.strip_prefix("attributes.") {
        return match data.attributes.get(name)? {
            AttributeValue::Bool(b) => Some(KeyValue::Bool(*b)),
            #[allow(clippy::cast_precision_loss)]
            AttributeValue::Int(i) => Some(KeyValue::Float(*i as f32)),
            #[allow(clippy::cast_possible_truncation)]
            AttributeValue::Float(f) => Some(KeyValue::Float(*f as f32)),
            AttributeValue::Vec3(v) => Some(KeyValue::Vec3(*v)),
            AttributeValue::Color(c) => Some(KeyValue::Color(*c)),
            AttributeValue::Text(_) => None,
        };
    }
    if let Some(field) = property.strip_prefix("weather.") {
        return match data.environment.as_ref()?.weather.field(field)?.as_slice() {
            [v] => Some(KeyValue::Float(*v)),
            [r, g, b] => Some(KeyValue::Vec3([*r, *g, *b])),
            _ => None,
        };
    }
    Some(match property {
        VISIBLE => KeyValue::Bool(!data.hidden),
        "transform.position" => KeyValue::Vec3(data.transform?.position),
        "transform.rotation" => KeyValue::Vec3(data.transform?.rotation_euler.map(f32::to_degrees)),
        "transform.scale" => KeyValue::Vec3(data.transform?.scale),
        "mesh_visual.color" => KeyValue::Color(data.mesh_visual.as_ref()?.color),
        "mesh_visual.emissive" => rgb(data.mesh_visual.as_ref()?.surface.emissive),
        "point_light.color" => rgb(data.point_light.as_ref()?.color),
        "point_light.intensity" => KeyValue::Float(data.point_light.as_ref()?.intensity),
        "point_light.range" => KeyValue::Float(data.point_light.as_ref()?.range),
        "spot_light.color" => rgb(data.spot_light.as_ref()?.color),
        "spot_light.intensity" => KeyValue::Float(data.spot_light.as_ref()?.intensity),
        "spot_light.range" => KeyValue::Float(data.spot_light.as_ref()?.range),
        "light_probe.radius" => KeyValue::Float(data.light_probe.as_ref()?.radius),
        "directional_light.color" => rgb(data.directional_light.as_ref()?.color),
        "directional_light.ambient" => KeyValue::Float(data.directional_light.as_ref()?.ambient),
        "camera.position" => KeyValue::Vec3(data.camera_3d.as_ref()?.position.into()),
        "camera.target" => KeyValue::Vec3(data.camera_3d.as_ref()?.target.into()),
        "camera.fov" => KeyValue::Float(data.camera_3d.as_ref()?.fov_y_degrees),
        "audio_source.volume" => KeyValue::Float(data.audio_source.as_ref()?.volume),
        "hit_volume.active" => KeyValue::Bool(data.hit_volume.as_ref()?.active),
        _ => return None,
    })
}

/// Sets `property` on `data` to `value` (attributes keep their type).
/// Returns false when `data` lacks the component or the path isn't
/// keyable here.
pub fn write(data: &mut EntityData, property: &str, value: KeyValue) -> bool {
    let a = value.to_array();
    if let Some(name) = property.strip_prefix("attributes.") {
        let Some(have) = data.attributes.get_mut(name) else {
            return false;
        };
        *have = match have {
            AttributeValue::Bool(_) => AttributeValue::Bool(a[0] > 0.5),
            #[allow(clippy::cast_possible_truncation)]
            AttributeValue::Int(_) => AttributeValue::Int(a[0].round() as i64),
            AttributeValue::Float(_) => AttributeValue::Float(f64::from(a[0])),
            AttributeValue::Vec3(_) => AttributeValue::Vec3(three(value)),
            AttributeValue::Color(_) => AttributeValue::Color(a),
            AttributeValue::Text(_) => return false,
        };
        return true;
    }
    if property == VISIBLE {
        data.hidden = a[0] <= 0.5;
        return true;
    }
    let (component, field) = property.split_once('.').unwrap_or((property, ""));
    match component {
        "weather" => {
            let Some(env) = data.environment.as_mut() else {
                return false;
            };
            let values: &[f32] = if field == "haze_color" {
                &a[..3]
            } else {
                &a[..1]
            };
            return env.weather.set_field(field, values).is_ok();
        }
        "transform" => {
            let Some(t) = data.transform.as_mut() else {
                return false;
            };
            match field {
                "position" => t.position = three(value),
                "rotation" => t.rotation_euler = three(value).map(f32::to_radians),
                "scale" => t.scale = three(value),
                _ => return false,
            }
        }
        "mesh_visual" => {
            let Some(m) = data.mesh_visual.as_mut() else {
                return false;
            };
            match field {
                "color" => m.color = a,
                "emissive" => m.surface.emissive = three(value),
                _ => return false,
            }
        }
        "point_light" => {
            let Some(l) = data.point_light.as_mut() else {
                return false;
            };
            match field {
                "color" => l.color = three(value),
                "intensity" => l.intensity = a[0].max(0.0),
                "range" => l.range = a[0].max(0.0),
                _ => return false,
            }
        }
        "light_probe" => {
            let Some(p) = data.light_probe.as_mut() else {
                return false;
            };
            match field {
                "radius" => p.radius = a[0].max(0.0),
                _ => return false,
            }
        }
        "spot_light" => {
            let Some(l) = data.spot_light.as_mut() else {
                return false;
            };
            match field {
                "color" => l.color = three(value),
                "intensity" => l.intensity = a[0].max(0.0),
                "range" => l.range = a[0].max(0.0),
                _ => return false,
            }
        }
        "directional_light" => {
            let Some(l) = data.directional_light.as_mut() else {
                return false;
            };
            match field {
                "color" => l.color = three(value),
                "ambient" => l.ambient = a[0].clamp(0.0, 1.0),
                _ => return false,
            }
        }
        "camera" => {
            let Some(c) = data.camera_3d.as_mut() else {
                return false;
            };
            match field {
                "position" => c.position = three(value).into(),
                "target" => c.target = three(value).into(),
                "fov" => c.fov_y_degrees = a[0].clamp(1.0, 179.0),
                _ => return false,
            }
        }
        "audio_source" if field == "volume" => {
            let Some(s) = data.audio_source.as_mut() else {
                return false;
            };
            s.volume = a[0].max(0.0);
        }
        "hit_volume" if field == "active" => {
            let Some(v) = data.hit_volume.as_mut() else {
                return false;
            };
            v.active = a[0] > 0.5;
        }
        _ => return false,
    }
    true
}

/// `value` with each part rounded to 4 decimals (keys recorded from
/// edits stay readable in the file: `90.0`, not `89.99999`).
#[must_use]
pub fn tidy(value: KeyValue) -> KeyValue {
    let r = |v: f32| (v * 10_000.0).round() / 10_000.0;
    match value {
        KeyValue::Bool(b) => KeyValue::Bool(b),
        KeyValue::Float(v) => KeyValue::Float(r(v)),
        KeyValue::Vec3(v) => KeyValue::Vec3(v.map(r)),
        KeyValue::Color(c) => KeyValue::Color(c.map(r)),
    }
}

/// Whether two values differ by more than float noise.
#[must_use]
pub fn differs(a: KeyValue, b: KeyValue) -> bool {
    let (a, b) = (a.to_array(), b.to_array());
    a.iter().zip(&b).any(|(x, y)| (x - y).abs() > 1e-4)
}

/// The keyable properties whose value changed from `before` to `after`,
/// with their new values.
#[must_use]
pub fn changes(before: &EntityData, after: &EntityData) -> Vec<(String, KeyValue)> {
    keyable(after)
        .into_iter()
        .filter_map(|p| {
            let now = read(after, &p)?;
            let was = read(before, &p);
            was.is_none_or(|w| differs(w, now)).then_some((p, now))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use automata_core::scene_file::TransformData;

    fn lamp() -> EntityData {
        let mut d = EntityData {
            name: Some("Lamp".into()),
            transform: Some(TransformData::default()),
            point_light: Some(automata_scene::PointLight::default()),
            ..EntityData::default()
        };
        d.attributes.insert("floor".into(), AttributeValue::Int(2));
        d.attributes
            .insert("tag".into(), AttributeValue::Text("x".into()));
        d
    }

    #[test]
    fn properties_follow_the_components() {
        let d = lamp();
        let props = keyable(&d);
        assert!(props.contains(&"transform.rotation".to_string()));
        assert!(props.contains(&"point_light.intensity".to_string()));
        assert!(props.contains(&"attributes.floor".to_string()));
        assert!(
            !props.contains(&"attributes.tag".to_string()),
            "text can't be keyed"
        );
        assert!(!props.iter().any(|p| p.starts_with("spot_light")));
        assert_eq!(label("point_light.intensity"), "Point Light Intensity");
        assert_eq!(label("transform.position"), "Position");
        assert_eq!(label("mesh_visual.emissive"), "Glow");
        assert_eq!(label("attributes.floor"), "floor");
    }

    #[test]
    fn values_round_trip_with_degrees_and_types_kept() {
        let mut d = lamp();
        assert!(write(
            &mut d,
            "transform.rotation",
            KeyValue::Vec3([0.0, 90.0, 0.0])
        ));
        let t = d.transform.unwrap();
        assert!((t.rotation_euler[1] - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert!(!differs(
            read(&d, "transform.rotation").unwrap(),
            KeyValue::Vec3([0.0, 90.0, 0.0])
        ));
        assert!(write(&mut d, "attributes.floor", KeyValue::Float(2.6)));
        assert_eq!(d.attributes["floor"], AttributeValue::Int(3));
        assert!(write(
            &mut d,
            "point_light.intensity",
            KeyValue::Float(-1.0)
        ));
        assert_eq!(d.point_light.as_ref().unwrap().intensity, 0.0);
        assert!(!write(&mut d, "spot_light.range", KeyValue::Float(1.0)));
        assert!(!write(&mut d, "attributes.tag", KeyValue::Float(1.0)));
        assert_eq!(read(&d, "material.p0"), None);
    }

    #[test]
    fn changes_list_what_moved() {
        let before = lamp();
        let mut after = before.clone();
        after.transform.as_mut().unwrap().position = [0.0, 2.0, 0.0];
        after.name = Some("Renamed".into());
        let c = changes(&before, &after);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].0, "transform.position");
        assert_eq!(
            tidy(KeyValue::Float(89.999_99)),
            KeyValue::Float(90.0),
            "recorded values are tidied"
        );
    }

    #[test]
    fn a_light_probe_radius_is_keyable() {
        let mut d = EntityData {
            light_probe: Some(automata_scene::LightProbe::default()),
            ..EntityData::default()
        };
        assert_eq!(read(&d, "light_probe.radius"), Some(KeyValue::Float(6.0)));
        assert!(write(&mut d, "light_probe.radius", KeyValue::Float(9.0)));
        assert_eq!(d.light_probe.unwrap().radius, 9.0);
        assert_eq!(label("light_probe.radius"), "Light Probe Radius");
        // Without the component there is nothing to key.
        d.light_probe = None;
        assert_eq!(read(&d, "light_probe.radius"), None);
        assert!(!write(&mut d, "light_probe.radius", KeyValue::Float(3.0)));
    }

    #[test]
    fn a_hit_volume_is_switched_by_keys() {
        let mut d = EntityData {
            hit_volume: Some(automata_physics::HitVolume::sphere(0.2).active(false)),
            ..EntityData::default()
        };
        assert!(keyable(&d).contains(&"hit_volume.active".to_string()));
        assert!(!keyable(&lamp()).contains(&"hit_volume.active".to_string()));
        assert_eq!(label("hit_volume.active"), "Hit Volume Active");
        assert_eq!(read(&d, "hit_volume.active"), Some(KeyValue::Bool(false)));
        assert!(write(&mut d, "hit_volume.active", KeyValue::Bool(true)));
        assert_eq!(read(&d, "hit_volume.active"), Some(KeyValue::Bool(true)));
        assert!(!write(
            &mut lamp(),
            "hit_volume.active",
            KeyValue::Bool(true)
        ));
    }

    #[test]
    fn the_environments_weather_is_keyable() {
        let mut data = EntityData {
            environment: Some(automata_renderer::Environment::default()),
            ..EntityData::default()
        };
        let props = keyable(&data);
        assert!(props.contains(&"weather.rain".to_string()), "{props:?}");
        assert!(props.contains(&"weather.haze_color".to_string()));
        assert!(write(&mut data, "weather.rain", KeyValue::Float(0.7)));
        assert!(write(
            &mut data,
            "weather.haze_color",
            KeyValue::Vec3([0.1, 0.2, 0.3])
        ));
        assert_eq!(read(&data, "weather.rain"), Some(KeyValue::Float(0.7)));
        assert_eq!(
            read(&data, "weather.haze_color"),
            Some(KeyValue::Vec3([0.1, 0.2, 0.3]))
        );
        assert!(!write(&mut data, "weather.drizzle", KeyValue::Float(1.0)));
        assert!(!write(
            &mut EntityData::default(),
            "weather.rain",
            KeyValue::Float(1.0)
        ));
        assert_eq!(label("weather.snow_cover"), "Weather Snow Cover");
        assert_eq!(label("weather.fog_noise"), "Weather Fog Banks");
    }
}
