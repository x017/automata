//! Keyframe clips on the ECS world: an [`crate::Animator`] plays a
//! `.clip.ron`'s tracks ([`automata_assets::key_clip`]) like a model's
//! clips, and this writes their values to the entities.
//!
//! An Animation's clip files join its model's clips (or, without a rigged
//! model, an empty rig's) under their file names, with one extra rig node
//! per animated property ([`KeyChannel`]). So crossfades, graphs, blend
//! spaces and events treat them like any clip; each frame the animator's
//! pose holds every property's blended value, and `apply_key_writes`
//! puts it on the target entity: its `Transform`, mesh colour, light,
//! camera, or (through [`KeyedValues`], for `automata_core`) its
//! attributes, audio volume and hit volume's `active` flag.

use std::sync::{Arc, Mutex, PoisonError, Weak};

use automata_assets::anim::RigNode;
use automata_assets::key_clip::{key_clip_name, shader_param, KeyValue};
use automata_assets::{Clip, ClipEvent, KeyChannel, KeyClip, Rig};
use glam::{Quat, Vec3};
use hecs::Entity;

use crate::render::{DirectionalLight, KeyedLook, MeshVisual, PointLight, SpotLight};
use crate::scene::{Name, SceneWorld};
use crate::transform::{Parent, Transform};

/// One property an animator's clip files animate: its rig node, the
/// entity it's on and the property.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyBinding {
    /// The node holding its value (see [`KeyChannel`]).
    pub node: usize,
    /// `""` for the animated entity, else another entity's name.
    pub target: String,
    /// The property path (`"transform.position"`).
    pub property: String,
    /// The kind of value its keys hold (a flag, number, vector, colour).
    pub kind: KeyValue,
}

/// A rig with clip files' clips added.
#[derive(Debug, Clone)]
pub(crate) struct KeyedRig {
    pub rig: Arc<Rig>,
    pub bindings: Arc<[KeyBinding]>,
    /// Per clip: whether it never loops (a clip file saying so).
    pub once: Arc<[bool]>,
}

/// A cached [`KeyedRig`], with what it was made from (held, so their
/// addresses stay theirs).
struct CacheEntry {
    base: Option<Weak<Rig>>,
    files: Vec<(String, Arc<KeyClip>)>,
    made: Weak<Rig>,
    bindings: Arc<[KeyBinding]>,
    once: Arc<[bool]>,
}

static CACHE: Mutex<Vec<CacheEntry>> = Mutex::new(Vec::new());

/// The empty rig of an entity animated by clip files alone.
fn empty_rig() -> Rig {
    Rig {
        nodes: Vec::new(),
        joints: Vec::new(),
        import: glam::Mat4::IDENTITY,
        clips: Vec::new(),
        springs: automata_assets::springs::Springs::default(),
    }
}

/// `base` (a model's rig, or an empty one) with the clips of `files` (the
/// Animation's clip files) added under their names, replacing any model
/// clip of the same name. `None` when there are no clip files. Files that
/// don't load are logged and left out. Entities with the same model and
/// files share the result.
pub(crate) fn keyed_rig(base: Option<&Arc<Rig>>, files: &[String]) -> Option<KeyedRig> {
    let files: Vec<&String> = files.iter().filter(|f| !f.trim().is_empty()).collect();
    if files.is_empty() {
        return None;
    }
    let loaded: Vec<(String, Arc<KeyClip>)> = files
        .iter()
        .filter_map(|f| match automata_assets::load_key_clip(f) {
            Ok(clip) => Some(((*f).clone(), clip)),
            Err(e) => {
                tracing::warn!("{e}");
                None
            }
        })
        .collect();
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    cache.retain(|e| e.made.strong_count() > 0);
    let same_base = |e: &CacheEntry| match (&e.base, base) {
        (None, None) => true,
        (Some(w), Some(b)) => std::ptr::eq(w.as_ptr(), Arc::as_ptr(b)),
        _ => false,
    };
    let same_files = |e: &CacheEntry| {
        e.files.len() == loaded.len()
            && e.files
                .iter()
                .zip(&loaded)
                .all(|(a, b)| a.0 == b.0 && Arc::ptr_eq(&a.1, &b.1))
    };
    if let Some(hit) = cache.iter().find(|e| same_base(e) && same_files(e)) {
        if let Some(rig) = hit.made.upgrade() {
            return Some(KeyedRig {
                rig,
                bindings: hit.bindings.clone(),
                once: hit.once.clone(),
            });
        }
    }
    let made = build(base.map(|b| &**b), &loaded);
    cache.push(CacheEntry {
        base: base.map(Arc::downgrade),
        files: loaded,
        made: Arc::downgrade(&made.rig),
        bindings: made.bindings.clone(),
        once: made.once.clone(),
    });
    Some(made)
}

fn build(base: Option<&Rig>, files: &[(String, Arc<KeyClip>)]) -> KeyedRig {
    let mut rig = base.cloned().unwrap_or_else(empty_rig);
    let mut once = vec![false; rig.clips.len()];
    let mut bindings: Vec<KeyBinding> = Vec::new();
    for (path, file) in files {
        let mut keyed = Vec::new();
        for track in &file.tracks {
            let Some(first) = track.keys.first() else {
                continue;
            };
            if automata_assets::key_clip::property_kind(&track.property).is_none() {
                tracing::warn!(
                    "{path}: {:?} can't be keyed; that track is left out",
                    track.property
                );
                continue;
            }
            if let Some((bone, prop)) = automata_assets::key_clip::bone_property(&track.property) {
                // The model's own bone: keyed straight into its node.
                let node = base
                    .filter(|_| track.target.is_empty())
                    .and_then(|b| b.node(bone).filter(|&n| n < b.nodes.len()));
                let Some(node) = node else {
                    tracing::warn!(
                        "{path}: the model has no bone {bone:?}; that track is left out"
                    );
                    continue;
                };
                keyed.push(KeyChannel {
                    node,
                    rotation: prop == automata_assets::key_clip::BoneProperty::Rotation,
                    bone: true,
                    track: Arc::new(track.clone()),
                });
                continue;
            }
            let node = if let Some(b) = bindings
                .iter()
                .find(|b| b.target == track.target && b.property == track.property)
            {
                b.node
            } else {
                let node = rig.nodes.len();
                rig.nodes.push(RigNode {
                    name: format!("\u{1}key{}", bindings.len()),
                    parent: None,
                    rest: KeyChannel::REST,
                });
                bindings.push(KeyBinding {
                    node,
                    target: track.target.clone(),
                    property: track.property.clone(),
                    kind: first.value,
                });
                node
            };
            keyed.push(KeyChannel {
                node,
                rotation: track.property == "transform.rotation",
                bone: false,
                track: Arc::new(track.clone()),
            });
        }
        let clip = Clip {
            name: key_clip_name(path),
            duration: file.duration(),
            channels: Vec::new(),
            events: file
                .events
                .iter()
                .map(|e| ClipEvent {
                    time: e.time,
                    name: e.name.clone(),
                })
                .collect(),
            keyed,
        };
        if let Some(i) = rig.clips.iter().position(|c| c.name == clip.name) {
            rig.clips[i] = clip;
            once[i] = !file.looping;
        } else {
            rig.clips.push(clip);
            once.push(!file.looping);
        }
    }
    KeyedRig {
        rig: Arc::new(rig),
        bindings: bindings.into(),
        once: once.into(),
    }
}

/// Values for the properties `automata_scene` doesn't own (attributes,
/// audio volume): the keyed value and how much of it to blend in, for
/// `automata_core` to apply and clear each frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeyedValues(pub Vec<(String, KeyValue, f32)>);

impl KeyedValues {
    /// Sets a property's value (replacing one not applied yet).
    fn set(&mut self, entry: (String, KeyValue, f32)) {
        if let Some(have) = self.0.iter_mut().find(|e| e.0 == entry.0) {
            *have = entry;
        } else {
            self.0.push(entry);
        }
    }
}

/// One animator's property values this frame: `(binding, value, weight)`
/// (see [`KeyChannel::decode`]).
pub(crate) type KeyWrites = (Entity, Arc<[KeyBinding]>, Vec<(usize, [f32; 4], f32)>);

/// Finds the entity a track targets: the animated entity itself for
/// `""`, else its descendant with that name, else any entity named so.
fn resolve(world: &SceneWorld, owner: Entity, target: &str) -> Option<Entity> {
    if target.is_empty() {
        return Some(owner);
    }
    let mut any = None;
    for (entity, name) in &mut world.query::<(Entity, &Name)>() {
        if name.0 != target {
            continue;
        }
        let mut up = world.get::<&Parent>(entity).ok().map(|p| p.0);
        let mut depth = 0;
        while let Some(parent) = up {
            if parent == owner {
                return Some(entity);
            }
            depth += 1;
            if depth > 64 {
                break;
            }
            up = world.get::<&Parent>(parent).ok().map(|p| p.0);
        }
        any = any.or(Some(entity));
    }
    any
}

fn mix(from: f32, to: f32, w: f32) -> f32 {
    if w >= 1.0 {
        to
    } else {
        from + (to - from) * w
    }
}

fn mix3(from: [f32; 3], to: [f32; 4], w: f32) -> [f32; 3] {
    std::array::from_fn(|i| mix(from[i], to[i], w))
}

fn mix_vec(from: Vec3, to: [f32; 4], w: f32) -> Vec3 {
    Vec3::from(mix3(from.into(), to, w))
}

/// Writes the animators' property values to their entities. Targets that
/// are missing, or lack the property's component, are skipped (`automata
/// check` warns about them).
pub(crate) fn apply_key_writes(world: &mut SceneWorld, writes: Vec<KeyWrites>) {
    let mut looks: Vec<(Entity, KeyedLook)> = Vec::new();
    let mut extra: Vec<(Entity, KeyedValues)> = Vec::new();
    for (owner, bindings, values) in writes {
        for (index, value, weight) in values {
            let Some(binding) = bindings.get(index) else {
                continue;
            };
            let Some(entity) = resolve(world, owner, &binding.target) else {
                continue;
            };
            let property = binding.property.as_str();
            if property.starts_with("attributes.")
                || property == "audio_source.volume"
                || property == "hit_volume.active"
            {
                let entry = (property.to_string(), binding.kind.like(value), weight);
                if let Ok(mut keyed) = world.get::<&mut KeyedValues>(entity) {
                    keyed.set(entry);
                } else if let Some((_, k)) = extra.iter_mut().find(|(e, _)| *e == entity) {
                    k.set(entry);
                } else {
                    extra.push((entity, KeyedValues(vec![entry])));
                }
                continue;
            }
            if property.starts_with("mesh_visual.") || property.starts_with("material.") {
                write_look(world, entity, property, value, weight, &mut looks);
                continue;
            }
            write_property(world, entity, property, value, weight);
        }
    }
    for (entity, look) in looks {
        let _ = world.insert_one(entity, look);
    }
    for (entity, keyed) in extra {
        let _ = world.insert_one(entity, keyed);
    }
}

fn write_property(world: &mut SceneWorld, entity: Entity, property: &str, v: [f32; 4], w: f32) {
    let (component, field) = property.split_once('.').unwrap_or((property, ""));
    match component {
        "transform" => {
            let Ok(mut t) = world.get::<&mut Transform>(entity) else {
                return;
            };
            match field {
                "position" => t.position = mix_vec(t.position, v, w),
                "scale" => t.scale = mix_vec(t.scale, v, w),
                "rotation" => {
                    let q = Quat::from_array(v).normalize();
                    t.rotation = if w >= 1.0 { q } else { t.rotation.slerp(q, w) };
                }
                _ => {}
            }
        }
        "point_light" => {
            let Ok(mut light) = world.get::<&mut PointLight>(entity) else {
                return;
            };
            match field {
                "color" => light.color = mix3(light.color, v, w),
                "intensity" => light.intensity = mix(light.intensity, v[0], w).max(0.0),
                "range" => light.range = mix(light.range, v[0], w).max(0.0),
                _ => {}
            }
        }
        "spot_light" => {
            let Ok(mut light) = world.get::<&mut SpotLight>(entity) else {
                return;
            };
            match field {
                "color" => light.color = mix3(light.color, v, w),
                "intensity" => light.intensity = mix(light.intensity, v[0], w).max(0.0),
                "range" => light.range = mix(light.range, v[0], w).max(0.0),
                _ => {}
            }
        }
        "directional_light" => {
            let Ok(mut light) = world.get::<&mut DirectionalLight>(entity) else {
                return;
            };
            match field {
                "color" => light.color = mix3(light.color, v, w),
                "ambient" => light.ambient = mix(light.ambient, v[0], w).clamp(0.0, 1.0),
                _ => {}
            }
        }
        "weather" => {
            let Ok(mut env) = world.get::<&mut automata_renderer::Environment>(entity) else {
                return;
            };
            let Some(have) = env.weather.field(field) else {
                return;
            };
            let to: Vec<f32> = have
                .iter()
                .enumerate()
                .map(|(i, from)| mix(*from, v[i.min(3)], w))
                .collect();
            let _ = env.weather.set_field(field, &to);
        }
        "camera" => {
            let Ok(mut camera) = world.get::<&mut automata_renderer::Camera3D>(entity) else {
                return;
            };
            match field {
                "position" => camera.position = mix_vec(camera.position, v, w),
                "target" => camera.target = mix_vec(camera.target, v, w),
                "fov" => {
                    camera.fov_y_degrees = mix(camera.fov_y_degrees, v[0], w).clamp(1.0, 179.0);
                }
                _ => {}
            }
        }
        _ => {}
    }
}

/// Mesh colour, emissive and shader numbers: kept in the entity's
/// [`KeyedLook`] for the renderer (and the colour and emissive on its
/// [`MeshVisual`] too).
fn write_look(
    world: &mut SceneWorld,
    entity: Entity,
    property: &str,
    v: [f32; 4],
    w: f32,
    new_looks: &mut Vec<(Entity, KeyedLook)>,
) {
    let Ok(mut visual) = world.get::<&mut MeshVisual>(entity) else {
        return;
    };
    let mut look = world
        .get::<&KeyedLook>(entity)
        .ok()
        .map(|l| (*l).clone())
        .or_else(|| {
            new_looks
                .iter()
                .find(|(e, _)| *e == entity)
                .map(|(_, l)| l.clone())
        })
        .unwrap_or_default();
    let before = look.clone();
    match property {
        "mesh_visual.color" => {
            let c: [f32; 4] = std::array::from_fn(|i| mix(visual.color[i], v[i], w));
            visual.color = c;
            look.color = Some(c);
        }
        "mesh_visual.emissive" => {
            let e = mix3(visual.surface.emissive, v, w);
            visual.surface.emissive = e;
            look.emissive = Some(e);
        }
        _ => {
            let Some((start, count)) = shader_param(property) else {
                return;
            };
            for i in 0..count {
                let slot = &mut look.shader[start + i];
                *slot = Some(mix(slot.unwrap_or(v[i]), v[i], w));
            }
        }
    }
    drop(visual);
    if look == before && world.get::<&KeyedLook>(entity).is_ok() {
        return;
    }
    look.applied = false;
    if let Ok(mut have) = world.get::<&mut KeyedLook>(entity) {
        *have = look;
    } else if let Some((_, l)) = new_looks.iter_mut().find(|(e, _)| *e == entity) {
        *l = look;
    } else {
        new_looks.push((entity, look));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::{animate, attach_animators, command_animation, Animation, Animator};
    use crate::{AnimationCommand, PlayOptions, Scene};
    use automata_assets::key_clip::{Ease, Ends, Family};

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    /// Writes clip files into a fresh folder; returns their paths.
    fn clips(test: &str, files: &[(&str, KeyClip)]) -> Vec<String> {
        let dir =
            std::env::temp_dir().join(format!("automata-key-anim-{test}-{}", std::process::id()));
        files
            .iter()
            .map(|(name, clip)| {
                let path = dir.join(format!("{name}.clip.ron"));
                clip.save(&path).unwrap();
                path.to_string_lossy().into_owned()
            })
            .collect()
    }

    fn lift() -> KeyClip {
        let mut clip = KeyClip::new();
        clip.looping = false;
        let v = |y: f32| KeyValue::Vec3([0.0, y, 0.0]);
        clip.key("", "transform.position", 0.0, v(0.0), Ease::Linear);
        clip.key("", "transform.position", 2.0, v(4.0), Ease::Linear);
        clip.key(
            "",
            "point_light.intensity",
            0.0,
            KeyValue::Float(1.0),
            Ease::Tween(Family::Quad, Ends::In),
        );
        clip.key(
            "",
            "point_light.intensity",
            2.0,
            KeyValue::Float(5.0),
            Ease::Linear,
        );
        clip.key(
            "Cage",
            "transform.scale",
            0.0,
            KeyValue::Vec3([1.0; 3]),
            Ease::Step,
        );
        clip.key(
            "Cage",
            "transform.scale",
            1.0,
            KeyValue::Vec3([2.0; 3]),
            Ease::Linear,
        );
        clip.event(1.0, "halfway");
        clip
    }

    fn sink() -> KeyClip {
        let mut clip = KeyClip::new();
        clip.key(
            "",
            "transform.position",
            0.0,
            KeyValue::Vec3([0.0, -2.0, 0.0]),
            Ease::Linear,
        );
        clip
    }

    #[test]
    fn bone_tracks_turn_and_move_the_models_own_bones() {
        use automata_assets::anim::{RigNode, Trs};
        let arm = Trs {
            translation: Vec3::new(0.0, 1.0, 0.0),
            ..Trs::IDENTITY
        };
        let base = Arc::new(Rig {
            nodes: vec![
                RigNode {
                    name: "UpperArm.L".into(),
                    parent: None,
                    rest: arm,
                },
                RigNode {
                    name: "Hand.L".into(),
                    parent: Some(0),
                    rest: arm,
                },
            ],
            ..empty_rig()
        });
        let mut wave = KeyClip::new();
        let deg = |z: f32| KeyValue::Vec3([0.0, 0.0, z]);
        wave.key("", "bone.UpperArm.L.rotation", 0.0, deg(0.0), Ease::Linear);
        wave.key("", "bone.UpperArm.L.rotation", 1.0, deg(90.0), Ease::Linear);
        let up = KeyValue::Vec3([0.0, 1.5, 0.0]);
        wave.key("", "bone.Hand.L.position", 0.0, up, Ease::Linear);
        // Left out: a bone the model lacks, and a bone of another entity.
        wave.key("", "bone.Tail.rotation", 0.0, deg(10.0), Ease::Linear);
        wave.key(
            "Other",
            "bone.Hand.L.rotation",
            0.0,
            deg(10.0),
            Ease::Linear,
        );
        assert_eq!(wave.problems().len(), 1, "{:?}", wave.problems());
        let files = clips("bones", &[("wave", wave)]);
        let keyed = keyed_rig(Some(&base), &files).unwrap();
        assert!(keyed.bindings.is_empty(), "bones need no property nodes");
        assert_eq!(keyed.rig.nodes.len(), 2);
        let clip = keyed.rig.clip("wave").unwrap();
        assert_eq!(clip.keyed.len(), 2);
        let mut pose = keyed.rig.rest_pose();
        clip.sample_into(0.5, &mut pose);
        let (axis, angle) = pose.0[0].rotation.to_axis_angle();
        assert!(close(angle.to_degrees(), 45.0) && close(axis.z.abs(), 1.0));
        assert_eq!(pose.0[0].translation, arm.translation, "rotation only");
        assert_eq!(pose.0[1].translation, Vec3::new(0.0, 1.5, 0.0));
        assert_eq!(pose.0[1].rotation, Quat::IDENTITY);
    }

    #[test]
    fn clip_files_animate_an_entity_without_a_model() {
        let files = clips("plain", &[("lift", lift()), ("sink", sink())]);
        let mut scene = Scene::new();
        let lift = scene.spawn((
            Transform::default(),
            PointLight::default(),
            Animation {
                clip: "lift".into(),
                clip_files: files.clone(),
                ..Animation::default()
            },
        ));
        let cage = scene.spawn((Transform::default(), Name::new("Cage")));
        scene.set_parent(cage, lift);
        let world = scene.world_mut();
        animate(world, 0.0);
        animate(world, 1.0);
        let at = world.get::<&Transform>(lift).unwrap().position;
        assert!(close(at.y, 2.0), "{at}");
        let light = world.get::<&PointLight>(lift).unwrap().intensity;
        assert!(close(light, 1.0 + 4.0 * 0.25), "in_quad halfway: {light}");
        let scale = world.get::<&Transform>(cage).unwrap().scale;
        assert!(close(scale.x, 2.0), "the child: {scale}");
        let state = world.get::<&Animator>(lift).unwrap().state();
        assert_eq!(state.clips, ["lift", "sink"]);
        assert!(!state.looping, "the file says it plays once");
        assert!(
            state.events.iter().any(|e| e.name == "halfway"),
            "{:?}",
            state.events
        );
        // It ends, holds its last frame, and says so.
        animate(world, 1.5);
        let at = world.get::<&Transform>(lift).unwrap().position;
        assert!(close(at.y, 4.0), "{at}");
        let state = world.get::<&Animator>(lift).unwrap().state();
        assert!(!state.playing);
        assert!(state.events.iter().any(|e| e.name == crate::END_EVENT));
        // Once it's stopped, a script may move the entity.
        world.get::<&mut Transform>(lift).unwrap().position.y = 9.0;
        animate(world, 0.1);
        assert!(close(
            world.get::<&Transform>(lift).unwrap().position.y,
            9.0
        ));
    }

    #[test]
    fn clip_files_crossfade_and_answer_to_play() {
        let files = clips("fade", &[("lift", lift()), ("sink", sink())]);
        let mut scene = Scene::new();
        let e = scene.spawn((
            Transform::default(),
            Animation {
                clip: "lift".into(),
                clip_files: files,
                ..Animation::default()
            },
        ));
        let world = scene.world_mut();
        animate(world, 0.0);
        animate(world, 1.0); // y = 2
        let play = AnimationCommand::Play {
            clip: "sink".into(),
            options: PlayOptions {
                fade: 1.0,
                ..PlayOptions::default()
            },
        };
        assert!(command_animation(world, e, &play));
        animate(world, 0.5);
        // Halfway through the fade (smoothstep: 0.5), lift (still going
        // underneath) is at 3 and sink at -2: the blend is between them.
        let y = world.get::<&Transform>(e).unwrap().position.y;
        assert!(close(y, 0.5), "{y}");
        animate(world, 1.0);
        let y = world.get::<&Transform>(e).unwrap().position.y;
        assert!(close(y, -2.0), "{y}");
        let missing = AnimationCommand::Play {
            clip: "nope".into(),
            options: PlayOptions::default(),
        };
        assert!(!command_animation(world, e, &missing));
    }

    #[test]
    fn graphs_play_clip_files_by_name() {
        let files = clips("graph", &[("lift", lift()), ("sink", sink())]);
        let dir = std::path::Path::new(&files[0])
            .parent()
            .unwrap()
            .to_path_buf();
        let graph = automata_assets::AnimGraph::starter(&["sink", "lift"]);
        let path = dir.join("door.anim.ron");
        graph.save(&path, "door.anim.ron").unwrap();
        let mut scene = Scene::new();
        let e = scene.spawn((
            Transform::default(),
            Animation {
                graph: path.to_string_lossy().into_owned(),
                clip_files: files,
                ..Animation::default()
            },
        ));
        let world = scene.world_mut();
        animate(world, 0.1);
        let y = world.get::<&Transform>(e).unwrap().position.y;
        assert!(close(y, -2.0), "the entry state plays sink: {y}");
        let go = AnimationCommand::PlayState {
            layer: String::new(),
            state: "lift".into(),
            fade: 0.0,
        };
        assert!(command_animation(world, e, &go));
        animate(world, 0.0);
        animate(world, 1.0);
        let y = world.get::<&Transform>(e).unwrap().position.y;
        assert!(close(y, 2.0), "{y}");
    }

    #[test]
    fn weather_keys_move_the_environments_weather() {
        let mut clip = KeyClip::new();
        clip.looping = false;
        clip.key("", "weather.rain", 0.0, KeyValue::Float(0.0), Ease::Linear);
        clip.key("", "weather.rain", 2.0, KeyValue::Float(1.0), Ease::Linear);
        clip.key(
            "",
            "weather.haze_color",
            0.0,
            KeyValue::Vec3([0.2, 0.3, 0.4]),
            Ease::Step,
        );
        let files = clips("weather", &[("squall", clip)]);
        let mut scene = Scene::new();
        let e = scene.spawn((
            automata_renderer::Environment::default(),
            Animation {
                clip: "squall".into(),
                clip_files: files,
                ..Animation::default()
            },
        ));
        let world = scene.world_mut();
        animate(world, 0.0);
        animate(world, 1.0);
        let w = world
            .get::<&automata_renderer::Environment>(e)
            .unwrap()
            .weather;
        assert!(close(w.rain, 0.5), "{}", w.rain);
        assert!(close(w.haze_color[2], 0.4), "{:?}", w.haze_color);
        // Values past a field's range are clamped like any weather.
        assert!(w.snow.abs() < f32::EPSILON);
    }

    #[test]
    fn an_editor_showing_the_scene_writes_nothing() {
        let files = clips("editor", &[("lift", lift())]);
        let mut scene = Scene::new();
        let e = scene.spawn((
            Transform::from_position(Vec3::new(0.0, 7.0, 0.0)),
            Animation {
                clip: "lift".into(),
                clip_files: files,
                ..Animation::default()
            },
        ));
        let world = scene.world_mut();
        assert_eq!(attach_animators(world, false), 1);
        animate(world, 0.0);
        assert!(close(world.get::<&Transform>(e).unwrap().position.y, 7.0));
    }

    #[test]
    fn looks_attributes_and_named_targets() {
        let mut clip = KeyClip::new();
        clip.key(
            "",
            "mesh_visual.color",
            0.0,
            KeyValue::Color([1.0, 0.0, 0.0, 1.0]),
            Ease::Linear,
        );
        clip.key(
            "",
            "mesh_visual.color",
            1.0,
            KeyValue::Color([0.0, 0.0, 1.0, 1.0]),
            Ease::Linear,
        );
        clip.key("", "material.p0.y", 0.0, KeyValue::Float(0.0), Ease::Linear);
        clip.key("", "material.p0.y", 1.0, KeyValue::Float(1.0), Ease::Linear);
        clip.key(
            "",
            "attributes.hp",
            0.0,
            KeyValue::Float(10.0),
            Ease::Linear,
        );
        clip.key(
            "",
            "attributes.hp",
            1.0,
            KeyValue::Float(20.0),
            Ease::Linear,
        );
        clip.key(
            "Lamp",
            "spot_light.range",
            0.0,
            KeyValue::Float(3.0),
            Ease::Linear,
        );
        clip.key(
            "Ghost",
            "transform.position",
            0.0,
            KeyValue::Vec3([1.0; 3]),
            Ease::Linear,
        );
        let files = clips("looks", &[("glow", clip)]);
        let mut scene = Scene::new();
        let e = scene.spawn((
            MeshVisual::cube(1.0, [1.0; 4]),
            Animation {
                clip: "glow".into(),
                clip_files: files,
                ..Animation::default()
            },
        ));
        // Not a child: found by name anywhere in the scene.
        let lamp = scene.spawn((SpotLight::default(), Name::new("Lamp")));
        let world = scene.world_mut();
        animate(world, 0.0);
        animate(world, 0.5);
        let color = world.get::<&MeshVisual>(e).unwrap().color;
        assert!(close(color[0], 0.5) && close(color[2], 0.5), "{color:?}");
        let look = world.get::<&KeyedLook>(e).unwrap().clone();
        assert_eq!(look.color, Some(color));
        assert!(close(look.shader[1].unwrap(), 0.5));
        assert!(!look.applied);
        let keyed = world.get::<&KeyedValues>(e).unwrap().clone();
        assert_eq!(keyed.0.len(), 1);
        assert_eq!(keyed.0[0].0, "attributes.hp");
        assert_eq!(keyed.0[0].1, KeyValue::Float(15.0));
        assert!(close(world.get::<&SpotLight>(lamp).unwrap().range, 3.0));
        // The model-less entity has no joints to pose.
        assert!(!world.get::<&Animator>(e).unwrap().skinned());
    }

    /// Key nodes ride at the end of a model's rig: its bones keep their
    /// places, so entities attached to them still follow, while the
    /// clip file moves the entity.
    #[test]
    fn bones_still_carry_attachments_beside_key_nodes() {
        use automata_assets::anim::Trs;
        let rig = Arc::new(Rig {
            nodes: vec![
                RigNode {
                    name: "Shoulder".into(),
                    parent: None,
                    rest: Trs {
                        translation: glam::Vec3::Y,
                        ..Trs::IDENTITY
                    },
                },
                RigNode {
                    name: "Hand".into(),
                    parent: Some(0),
                    rest: Trs {
                        translation: glam::Vec3::new(0.5, 0.0, 0.0),
                        ..Trs::IDENTITY
                    },
                },
            ],
            joints: vec![(0, glam::Mat4::IDENTITY), (1, glam::Mat4::IDENTITY)],
            import: glam::Mat4::IDENTITY,
            clips: Vec::new(),
            springs: automata_assets::springs::Springs::default(),
        });
        let files = clips("bones", &[("lift", lift())]);
        let animation = Animation {
            clip: "lift".into(),
            clip_files: files,
            ..Animation::default()
        };
        let animator = Animator::for_entity(Some(rig), &animation, true).unwrap();
        assert!(animator.rig().nodes.len() > 2, "key nodes were added");
        assert_eq!(animator.rig().node("Hand"), Some(1), "after the bones");
        assert_eq!(animator.palette().len(), 2);
        let mut scene = Scene::new();
        let robot = scene.spawn((
            Name::new("Robot"),
            Transform::default(),
            animation,
            animator,
        ));
        let cage = scene.spawn((Transform::default(), Name::new("Cage")));
        scene.set_parent(cage, robot);
        let sword = scene.spawn((
            Transform::default(),
            crate::Attachment::new("Robot", "Hand", Transform::default()),
        ));
        let world = scene.world_mut();
        animate(world, 0.0);
        animate(world, 1.0);
        crate::attach::attach_to_bones(world);
        let at = world.get::<&Transform>(robot).unwrap().position;
        assert!(close(at.y, 2.0), "{at}");
        let hand = world.get::<&Transform>(sword).unwrap().position;
        assert!(
            hand.distance(glam::Vec3::new(0.5, 3.0, 0.0)) < 1e-3,
            "the hand, lifted with the robot: {hand}"
        );
    }

    #[test]
    fn model_clips_and_clip_files_share_one_list() {
        use automata_assets::anim::Trs;
        let rig = Arc::new(Rig {
            nodes: vec![RigNode {
                name: "Root".into(),
                parent: None,
                rest: Trs::IDENTITY,
            }],
            joints: vec![(0, glam::Mat4::IDENTITY)],
            import: glam::Mat4::IDENTITY,
            clips: vec![
                Clip {
                    name: "Idle".into(),
                    duration: 1.0,
                    channels: Vec::new(),
                    events: Vec::new(),
                    keyed: Vec::new(),
                },
                Clip {
                    name: "sink".into(),
                    duration: 1.0,
                    channels: Vec::new(),
                    events: Vec::new(),
                    keyed: Vec::new(),
                },
            ],
            springs: automata_assets::springs::Springs::default(),
        });
        let files = clips("model", &[("lift", lift()), ("sink", sink())]);
        let animation = Animation {
            clip: "Idle".into(),
            clip_files: files.clone(),
            ..Animation::default()
        };
        let a = Animator::for_entity(Some(rig.clone()), &animation, true).unwrap();
        // A clip file named like a model clip replaces it.
        assert_eq!(a.clip_names(), ["Idle", "sink", "lift"]);
        assert!(a.skinned());
        assert_eq!(a.palette().len(), 1, "the model's joints, nothing more");
        assert_eq!(a.key_bindings().len(), 3);
        // The same model and files share one rig.
        let b = Animator::for_entity(Some(rig), &animation, true).unwrap();
        assert!(Arc::ptr_eq(a.rig(), b.rig()));
    }
}
