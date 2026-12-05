//! Posing a rigged model's bones in the scene view while the Animation
//! panel edits one of its clips: its skeleton shows as dots and lines,
//! clicking a dot picks the bone, and the gizmo turns (or, in Move mode,
//! moves) it, keying `bone.<name>.rotation` / `.position` at the playhead.
//! Mirror Pose and Rest Pose key a whole pose at once.

use std::sync::Arc;

use automata_assets::anim::Pose;
use automata_assets::key_clip::{bone_path, bone_property, BoneProperty, KeyValue};
use automata_assets::Rig;
use glam::{EulerRot, Mat4, Quat, Vec3};

use super::palette::{PaletteAction, PaletteItem};
use super::{Canvas, Document, PlayState, Ui};
use crate::bone_pose::{self, BoneValue, Mirror};
use crate::theme::color;
use crate::view::{Gizmo, GizmoMode, Projector};
use automata_core::TransformData;
use tiny_skia::Color;

/// Pixels within which a click picks a bone's dot.
const PICK_RADIUS: f32 = 7.0;

/// The bone posing state.
#[derive(Debug, Default)]
pub struct BonePosing {
    /// The bone the gizmo poses (by name), when one is picked.
    pub bone: Option<String>,
}

/// The rigged model the Animation panel's clip poses, as it stands at
/// the playhead.
pub struct BoneScene {
    /// The entity.
    pub id: u64,
    /// Its model's rig.
    pub rig: Arc<Rig>,
    /// Its world matrix.
    pub model: Mat4,
    /// The clip's bone values at the playhead.
    pub values: Vec<BoneValue>,
    /// The pose those give.
    pub pose: Pose,
    /// Every node's world matrix in that pose.
    pub worlds: Vec<Mat4>,
    /// The nodes that are bones.
    pub bones: Vec<usize>,
}

impl BoneScene {
    /// A bone's place on screen.
    fn screen(&self, node: usize, proj: &Projector) -> Option<(f32, f32)> {
        proj.project(self.worlds.get(node)?.w_axis.truncate())
    }

    /// The bone whose dot is under `(x, y)`, nearest first.
    #[must_use]
    pub fn bone_at(&self, proj: &Projector, x: f32, y: f32) -> Option<usize> {
        self.bones
            .iter()
            .filter_map(|&b| {
                let (sx, sy) = self.screen(b, proj)?;
                let d = (sx - x).hypot(sy - y);
                (d <= PICK_RADIUS).then_some((d, b))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, b)| b)
    }

    /// A bone's place and turn in the world, as a transform for the
    /// gizmo.
    #[must_use]
    pub fn frame(&self, node: usize) -> Option<TransformData> {
        let (_, q, p) = self.worlds.get(node)?.to_scale_rotation_translation();
        let (x, y, z) = q.normalize().to_euler(EulerRot::XYZ);
        Some(TransformData {
            position: p.to_array(),
            rotation_euler: [x, y, z],
            scale: [1.0; 3],
        })
    }

    /// What the clip says a bone's property is at the playhead (its rest
    /// when it has no track).
    fn current(&self, node: usize, prop: BoneProperty) -> [f32; 3] {
        let name = &self.rig.nodes[node].name;
        self.values
            .iter()
            .find(|(b, p, _)| b == name && *p == prop)
            .map_or_else(
                || bone_pose::value_of(&self.pose, node, prop, [0.0; 3]),
                |v| v.2,
            )
    }
}

/// Which property a gizmo mode poses.
fn posed_property(mode: GizmoMode) -> BoneProperty {
    match mode {
        GizmoMode::Move => BoneProperty::Position,
        GizmoMode::Rotate | GizmoMode::Scale => BoneProperty::Rotation,
    }
}

/// The gizmo mode bones pose with: Move moves, the others turn.
#[must_use]
pub fn bone_mode(mode: GizmoMode) -> GizmoMode {
    match mode {
        GizmoMode::Move => GizmoMode::Move,
        GizmoMode::Rotate | GizmoMode::Scale => GizmoMode::Rotate,
    }
}

impl Ui {
    /// The rigged model the Animation panel's clip poses (see
    /// [`BoneScene`]): `None` when the panel is hidden, during Play, or
    /// when its entity shows no rigged model.
    #[must_use]
    pub fn bone_scene(&self, doc: &Document) -> Option<BoneScene> {
        if !self.key_editor_shown() || self.play != PlayState::Editing {
            return None;
        }
        let id = self.keyed.owner?;
        let e = &doc.entities[doc.index_of(id)?];
        let rig = crate::doc::model_rig(&e.data)?;
        let clip = self.shown_clip()?;
        let time = self.keyed.time;
        let values: Vec<BoneValue> = clip
            .tracks
            .iter()
            .filter(|t| t.target.is_empty())
            .filter_map(|t| {
                let (bone, prop) = bone_property(&t.property)?;
                let KeyValue::Vec3(v) = t.value_at(time)? else {
                    return None;
                };
                Some((bone.to_string(), prop, v))
            })
            .collect();
        let model = doc.world_matrix(e).unwrap_or(Mat4::IDENTITY);
        let pose = bone_pose::pose_from(&rig, &values);
        let worlds = bone_pose::world_of(&rig, &pose, model);
        let bones = bone_pose::bones(&rig);
        Some(BoneScene {
            id,
            rig,
            model,
            values,
            pose,
            worlds,
            bones,
        })
    }

    /// The poses the scene view shows for bone keys: the panel's rigged
    /// model in its clip's pose at the playhead (empty otherwise).
    #[must_use]
    pub fn bone_poses(&self, doc: &Document) -> Vec<(u64, Pose)> {
        self.bone_scene(doc)
            .map(|s| vec![(s.id, s.pose)])
            .unwrap_or_default()
    }

    /// The bone the gizmo poses: the picked bone, when the panel's model
    /// is the selected entity and has it.
    #[must_use]
    pub fn posed_bone(&self, scene: &BoneScene, doc: &Document) -> Option<usize> {
        if doc.selected != Some(scene.id) {
            return None;
        }
        scene.rig.node(self.posing.bone.as_deref()?)
    }

    /// The gizmo on the posed bone.
    pub(super) fn bone_gizmo(
        &self,
        scene: Option<&BoneScene>,
        doc: &Document,
        proj: &Projector,
    ) -> Option<(usize, Gizmo)> {
        let scene = scene?;
        let node = self.posed_bone(scene, doc)?;
        let frame = scene.frame(node)?;
        Some((node, Gizmo::build(bone_mode(self.gizmo), &frame, proj)?))
    }

    /// Picks the bone (or, `None`, goes back to moving the entity).
    pub fn pose_bone(&mut self, bone: Option<String>) {
        self.posing.bone = bone;
    }

    /// Keys bone values at the playhead in the panel's clip; `merge`
    /// joins the current gesture's undo step. Returns whether the clip
    /// changed.
    pub fn key_bones(&mut self, keys: &[(String, BoneProperty, KeyValue)], merge: bool) -> bool {
        if keys.is_empty() {
            return false;
        }
        let time = self.keyed.time;
        let mut placed = std::collections::BTreeSet::new();
        let changed = self.edit_clip(merge, |clip| {
            for (bone, prop, value) in keys {
                let path = bone_path(bone, *prop);
                placed.extend(super::key_editor::set_key(clip, "", &path, time, *value));
            }
        });
        if changed && !placed.is_empty() {
            self.keyed.sel = placed;
        }
        changed
    }

    /// Applies a gizmo drag on `node` that put its gizmo at `world` (a
    /// transform in the world): keys its new turn or place.
    pub(super) fn drag_bone(
        &mut self,
        doc: &Document,
        node: usize,
        mode: GizmoMode,
        world: &TransformData,
    ) {
        let Some(scene) = self.bone_scene(doc) else {
            return;
        };
        let prop = posed_property(mode);
        let now = scene.current(node, prop);
        let value = match prop {
            BoneProperty::Rotation => {
                let q = crate::view::rotation_of(world);
                let local =
                    bone_pose::local_rotation(&scene.rig, &scene.worlds, scene.model, node, q);
                bone_pose::degrees_near(local, now)
            }
            BoneProperty::Position => {
                let p = Vec3::from(world.position);
                let local =
                    bone_pose::local_position(&scene.rig, &scene.worlds, scene.model, node, p);
                local.to_array().map(|v| (v * 10_000.0).round() / 10_000.0)
            }
        };
        if crate::keyed_props::differs(KeyValue::Vec3(value), KeyValue::Vec3(now))
            || !scene
                .values
                .iter()
                .any(|(b, p, _)| *b == scene.rig.nodes[node].name && *p == prop)
        {
            let name = scene.rig.nodes[node].name.clone();
            self.key_bones(&[(name, prop, KeyValue::Vec3(value))], true);
        }
    }

    /// Mirrors the pose at the playhead: the whole pose (`whole`), or the
    /// picked bone's limb onto the other side's. Keys what changes.
    pub fn mirror_pose(&mut self, doc: &Document, whole: bool) {
        let Some(scene) = self.bone_scene(doc) else {
            return;
        };
        let how = if whole {
            Mirror::Flip
        } else {
            match self.posing.bone.as_deref().and_then(|b| scene.rig.node(b)) {
                Some(node) if bone_pose::counterpart(&scene.rig, node).is_some() => {
                    Mirror::ToOtherSide(vec![node])
                }
                _ => {
                    self.log(
                        crate::ui::LogLevel::Info,
                        "Pick a bone on one side of the body (like Arm.L) to copy its pose to the other side",
                    );
                    return;
                }
            }
        };
        let changes = bone_pose::mirrored(&scene.rig, &scene.pose, &how);
        let mut keys = bone_pose::changed_keys(&scene.rig, &scene.pose, &changes);
        // Rotations are written near what the clip already has there.
        for (bone, prop, value) in &mut keys {
            if let (Some(node), KeyValue::Vec3(v)) = (scene.rig.node(bone), *value) {
                if *prop == BoneProperty::Rotation {
                    let q = Quat::from_euler(
                        EulerRot::XYZ,
                        v[0].to_radians(),
                        v[1].to_radians(),
                        v[2].to_radians(),
                    );
                    *value = KeyValue::Vec3(bone_pose::degrees_near(q, scene.current(node, *prop)));
                }
            }
        }
        if keys.is_empty() {
            self.log(crate::ui::LogLevel::Info, "The pose is already symmetric");
            return;
        }
        self.key_bones(&keys, false);
    }

    /// Keys every keyed bone back to its rest at the playhead (or, with a
    /// bone picked, just that bone).
    pub fn rest_pose(&mut self, doc: &Document) {
        let Some(scene) = self.bone_scene(doc) else {
            return;
        };
        let rest = scene.rig.rest_pose();
        let only = self
            .posed_bone(&scene, doc)
            .map(|n| scene.rig.nodes[n].name.clone());
        let keys: Vec<(String, BoneProperty, KeyValue)> = scene
            .values
            .iter()
            .filter(|(b, ..)| only.as_ref().is_none_or(|o| o == b))
            .filter_map(|(bone, prop, now)| {
                let node = scene.rig.node(bone)?;
                Some((
                    bone.clone(),
                    *prop,
                    KeyValue::Vec3(bone_pose::value_of(&rest, node, *prop, *now)),
                ))
            })
            .collect();
        self.key_bones(&keys, false);
    }

    /// The bone picker: the model's bones, to pose one with the gizmo.
    pub fn open_pose_bone_picker(&mut self, doc: &Document) {
        let Some(scene) = self.bone_scene(doc) else {
            return;
        };
        let rig = &scene.rig;
        let mut items = vec![PaletteItem {
            label: "None (move the entity)".into(),
            group: "Pose",
            hint: String::new(),
            action: PaletteAction::PoseBone(None),
        }];
        items.extend(scene.bones.iter().map(|&b| {
            let node = &rig.nodes[b];
            let keyed = scene.values.iter().any(|(n, ..)| *n == node.name);
            PaletteItem {
                label: node.name.clone(),
                group: if keyed { "Keyed" } else { "Bone" },
                hint: bone_pose::parent_bone(rig, &scene.bones, b)
                    .map(|p| format!("in {}", rig.nodes[p].name))
                    .unwrap_or_default(),
                action: PaletteAction::PoseBone(Some(node.name.clone())),
            }
        }));
        // Keyed bones first.
        items[1..].sort_by_key(|i| i.group != "Keyed");
        self.open_item_picker(items, "Choose a bone to pose…");
        // Picking a bone shows its gizmo, which needs the model selected.
        if doc.selected != Some(scene.id) {
            self.out.push(super::Intent::Select(Some(scene.id)));
        }
    }

    /// Draws the skeleton of the panel's model: a line from each bone to
    /// its parent bone and a dot on each, the posed one highlighted.
    pub(super) fn draw_skeleton(
        &self,
        canvas: &mut Canvas,
        scene: &BoneScene,
        doc: &Document,
        proj: &Projector,
        hover: Option<usize>,
    ) {
        let posed = self.posed_bone(scene, doc);
        let selected = doc.selected == Some(scene.id);
        let mut line = color::accent();
        line.apply_opacity(if selected { 0.7 } else { 0.35 });
        for &b in &scene.bones {
            let (Some(p), Some(parent)) = (
                scene.screen(b, proj),
                bone_pose::parent_bone(&scene.rig, &scene.bones, b),
            ) else {
                continue;
            };
            if let Some(q) = scene.screen(parent, proj) {
                canvas.line(q.0, q.1, p.0, p.1, line, 1.5);
            }
        }
        for &b in &scene.bones {
            let Some((x, y)) = scene.screen(b, proj) else {
                continue;
            };
            let keyed = scene
                .values
                .iter()
                .any(|(n, ..)| *n == scene.rig.nodes[b].name);
            let fill: Color = if Some(b) == posed {
                color::gizmo_hot()
            } else if Some(b) == hover {
                color::text()
            } else if keyed {
                color::accent()
            } else {
                let mut c = color::text_dim();
                c.apply_opacity(if selected { 1.0 } else { 0.5 });
                c
            };
            let r = if Some(b) == posed || Some(b) == hover {
                4.5
            } else {
                3.0
            };
            canvas.fill_circle(x, y, r + 1.0, color::viewport_bg());
            canvas.fill_circle(x, y, r, fill);
        }
        if let Some(b) = posed.or(hover) {
            if let Some((x, y)) = scene.screen(b, proj) {
                let name = &scene.rig.nodes[b].name;
                canvas.text(
                    x + 8.0,
                    y - 18.0,
                    crate::theme::layout::SMALL_SIZE,
                    name,
                    color::text(),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use automata_assets::key_clip::{bone_path, BoneProperty, KeyValue};
    use automata_assets::KeyClip;
    use glam::Vec3;

    use super::super::{key_editor::KeyAction, BottomTab, Pointer, Ui};
    use crate::canvas::Canvas;
    use crate::doc::Document;
    use crate::view::{GizmoMode, Projector};

    /// A scene with the runner (49 bones, sides ending in `L`/`R`) whose Animation
    /// plays an empty `anims/pose.clip.ron`, selected, with that clip open
    /// in the Animation panel and the camera on the runner.
    fn posing(tag: &str) -> (PathBuf, Document, u64, Ui, Canvas) {
        let dir = std::env::temp_dir().join(format!("oberon-pose-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("anims")).unwrap();
        let mut clip = KeyClip::new();
        clip.length = 1.0;
        clip.save(&dir.join("anims/pose.clip.ron")).unwrap();
        let runner = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/oberon/meadow/models/runner.glb"
        );
        let mut doc = Document::new();
        doc.path = Some(dir.join("level.ron"));
        let id = doc.create_model(runner, "Runner", [0.0; 3]);
        let i = doc.index_of(id).unwrap();
        let anim = doc.entities[i]
            .data
            .animation
            .get_or_insert_with(|| automata_scene::Animation::new("pose"));
        anim.clip = "pose".into();
        anim.clip_files = vec!["anims/pose.clip.ron".into()];
        let mut ui = Ui::new();
        let mut canvas = Canvas::new(1400, 900);
        ui.open_key_clip(id, &dir.join("anims/pose.clip.ron"));
        ui.panels.show_bottom = true;
        ui.bottom_tab = BottomTab::Animation;
        ui.frame(&mut canvas, &doc, Pointer::default(), None);
        ui.focus_selected(&doc);
        ui.frame(&mut canvas, &doc, Pointer::default(), None);
        (dir, doc, id, ui, canvas)
    }

    fn at(x: f32, y: f32, down: bool, pressed: bool) -> Pointer {
        Pointer {
            x,
            y,
            down,
            pressed,
            ..Pointer::default()
        }
    }

    fn click(ui: &mut Ui, c: &mut Canvas, doc: &Document, (x, y): (f32, f32)) {
        ui.frame(c, doc, at(x, y, true, true), None);
        ui.frame(c, doc, at(x, y, false, false), None);
    }

    fn track_count(ui: &Ui) -> usize {
        ui.key_clip().map_or(0, |c| c.tracks.len())
    }

    #[test]
    fn clicking_a_bone_and_turning_it_keys_its_rotation() {
        let (_dir, doc, id, mut ui, mut c) = posing("turn");
        let scene = ui.bone_scene(&doc).expect("the runner's skeleton");
        assert_eq!(scene.id, id);
        assert_eq!(scene.bones.len(), 49);
        let proj = Projector::new(&ui.camera, ui.viewport_rect());
        // Click the left forearm's dot: it's the posed bone.
        let arm = scene.rig.node("ForearmL").unwrap();
        let dot = proj.project(scene.worlds[arm].w_axis.truncate()).unwrap();
        assert_eq!(scene.bone_at(&proj, dot.0, dot.1), Some(arm));
        click(&mut ui, &mut c, &doc, dot);
        assert_eq!(ui.posing.bone.as_deref(), Some("ForearmL"));
        assert_eq!(ui.posed_bone(&scene, &doc), Some(arm));

        // Turn it on one of the gizmo's rings, where no other ring crosses.
        ui.gizmo = GizmoMode::Rotate;
        ui.prefs.snap.enabled = false;
        let (node, g) = ui
            .bone_gizmo(Some(&scene), &doc, &proj)
            .expect("a gizmo on the bone");
        assert_eq!(node, arm);
        let (axis, i) = (0..3)
            .flat_map(|a| (0..g.rings[a].len().saturating_sub(3)).map(move |i| (a, i)))
            .find(|&(a, i)| (i..i + 3).all(|j| g.hit(g.rings[a][j].0, g.rings[a][j].1) == Some(a)))
            .expect("a clear stretch of ring");
        let (grab, next) = (g.rings[axis][i], g.rings[axis][i + 2]);
        let (tx, ty) = (next.0 - grab.0, next.1 - grab.1);
        let len = tx.hypot(ty);
        let step = |k: f32| (grab.0 + tx / len * k, grab.1 + ty / len * k);
        assert_eq!(g.hit(grab.0, grab.1), Some(axis));
        ui.frame(&mut c, &doc, at(grab.0, grab.1, true, true), None);
        for k in [10.0, 25.0, 40.0] {
            let (x, y) = step(k);
            ui.frame(&mut c, &doc, at(x, y, true, false), None);
        }
        let (x, y) = step(40.0);
        ui.frame(&mut c, &doc, at(x, y, false, false), None);

        // One track, one key at the playhead, and the forearm turned
        // about its own joint.
        let clip = ui.key_clip().unwrap().clone();
        assert_eq!(clip.tracks.len(), 1, "{:?}", clip.tracks);
        let track = &clip.tracks[0];
        assert_eq!(
            track.property,
            bone_path("ForearmL", BoneProperty::Rotation)
        );
        assert_eq!(track.target, "");
        assert_eq!(track.keys.len(), 1);
        let after = ui.bone_scene(&doc).unwrap();
        let (_, q0, p0) = scene.worlds[arm].to_scale_rotation_translation();
        let (_, q1, p1) = after.worlds[arm].to_scale_rotation_translation();
        let turned = q0.angle_between(q1).to_degrees();
        assert!(turned > 5.0, "turned {turned}°");
        assert!((p0 - p1).length() < 1e-3 * (1.0 + p0.length()));
        // Its hand moved with it; the other arm didn't.
        let hand = scene.rig.node("HandL").unwrap();
        assert!((scene.worlds[hand].w_axis - after.worlds[hand].w_axis).length() > 1e-4);
        let other = scene.rig.node("HandR").unwrap();
        assert!((scene.worlds[other].w_axis - after.worlds[other].w_axis).length() < 1e-5);
        assert_eq!(ui.bone_poses(&doc).len(), 1);

        // The whole drag is one undo step.
        assert!(ui.key_undo());
        assert_eq!(track_count(&ui), 0);
        // Clicking the dot again goes back to moving the entity.
        ui.key_redo();
        click(&mut ui, &mut c, &doc, dot);
        assert_eq!(ui.posing.bone, None);
        assert!(ui.bone_gizmo(Some(&scene), &doc, &proj).is_none());
    }

    #[test]
    fn mirror_and_rest_pose_key_the_whole_body() {
        let (_dir, doc, _, mut ui, _c) = posing("mirror");
        let rest = ui.bone_scene(&doc).unwrap();
        let (hand_l, hand_r) = (
            rest.rig.node("HandL").unwrap(),
            rest.rig.node("HandR").unwrap(),
        );
        let place = |s: &super::BoneScene, n: usize| {
            s.model
                .inverse()
                .transform_point3(s.worlds[n].w_axis.truncate())
        };
        // The runner is symmetric: each hand mirrors the other.
        let size = (place(&rest, hand_l) - place(&rest, hand_r)).length();
        let mirror = |p: Vec3| Vec3::new(-p.x, p.y, p.z);
        assert!((place(&rest, hand_r) - mirror(place(&rest, hand_l))).length() < size * 0.05);

        // Raise the left arm and mirror the pose: the right arm rises the
        // same way and the left goes back down.
        ui.keyed.time = 0.5;
        ui.key_bones(
            &[(
                "UpperArmL".into(),
                BoneProperty::Rotation,
                KeyValue::Vec3([0.0, 0.0, -70.0]),
            )],
            false,
        );
        let raised = ui.bone_scene(&doc).unwrap();
        assert!((place(&raised, hand_l) - place(&rest, hand_l)).length() > size * 0.2);
        ui.key_action(KeyAction::MirrorPose, &doc);
        let flipped = ui.bone_scene(&doc).unwrap();
        let near = |a: Vec3, b: Vec3| (a - b).length() < size * 0.05;
        assert!(near(
            place(&flipped, hand_r),
            mirror(place(&raised, hand_l))
        ));
        assert!(near(place(&flipped, hand_l), place(&rest, hand_l)));
        let clip = ui.key_clip().unwrap();
        assert!(clip
            .track("", &bone_path("UpperArmR", BoneProperty::Rotation))
            .is_some());
        // Mirroring is one undo step.
        ui.key_undo();
        assert_eq!(track_count(&ui), 1);
        ui.key_redo();

        // Copying a limb: pick the left upper arm (in the raised pose) and
        // Shift-mirror it onto the right; the left stays up.
        ui.key_undo();
        ui.pose_bone(Some("UpperArmL".into()));
        ui.key_action(KeyAction::MirrorBone, &doc);
        let both = ui.bone_scene(&doc).unwrap();
        assert!(near(place(&both, hand_l), place(&raised, hand_l)));
        assert!(near(place(&both, hand_r), mirror(place(&raised, hand_l))));

        // Rest Pose keys every keyed bone back to rest.
        ui.pose_bone(None);
        ui.key_action(KeyAction::RestPose, &doc);
        let back = ui.bone_scene(&doc).unwrap();
        for &b in &back.bones {
            assert!(
                (back.worlds[b].w_axis - rest.worlds[b].w_axis).length() < 1e-4,
                "{}",
                back.rig.nodes[b].name
            );
        }
        assert_eq!(track_count(&ui), 2, "the keyed bones keep their tracks");
    }

    #[test]
    fn the_pose_studio_waver_mirrors_her_wave_to_the_other_hand() {
        let level = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/oberon/pose_studio/level.ron");
        let mut doc = Document::load(&level).unwrap();
        let waver = doc
            .entities
            .iter()
            .find(|e| e.data.name.as_deref() == Some("Waver"))
            .unwrap()
            .id;
        doc.select(Some(waver));
        // The editor finds models from the project folder; tests run in
        // parallel, so point this one at the file itself.
        let model = level.with_file_name("models/mannequin.glb");
        doc.set_model(waver, model.to_str().unwrap());
        let mut ui = Ui::new();
        let mut c = Canvas::new(1400, 900);
        ui.panels.show_bottom = true;
        ui.bottom_tab = BottomTab::Animation;
        ui.frame(&mut c, &doc, Pointer::default(), None);
        assert_eq!(ui.key_clip_name().as_deref(), Some("wave"));
        ui.keyed.time = 0.5;
        let scene = ui.bone_scene(&doc).expect("the mannequin's skeleton");
        assert_eq!(scene.bones.len(), 53);
        let place = |s: &super::BoneScene, bone: &str| {
            let n = s.rig.node(bone).unwrap();
            s.model
                .inverse()
                .transform_point3(s.worlds[n].w_axis.truncate())
        };
        let (right, head) = (place(&scene, "DEF-hand.R"), place(&scene, "DEF-head"));
        assert!(right.y > head.y, "she waves above her head");
        ui.key_action(KeyAction::MirrorPose, &doc);
        let mirrored = ui.bone_scene(&doc).unwrap();
        let left = place(&mirrored, "DEF-hand.L");
        assert!(
            (left - Vec3::new(-right.x, right.y, right.z)).length() < 0.03,
            "{left} mirrors {right}"
        );
        assert!(
            place(&mirrored, "DEF-hand.R").y < head.y,
            "the right arm went down"
        );
    }

    #[test]
    fn the_bone_picker_lists_the_models_bones_and_picks_one() {
        let (_dir, doc, _, mut ui, mut c) = posing("picker");
        ui.key_action(KeyAction::PickBone, &doc);
        let items = ui.palette.as_ref().expect("the picker").matches().len();
        assert_eq!(items, 50, "None plus 49 bones");
        ui.run_palette(super::PaletteAction::PoseBone(Some("Head".into())), &doc);
        assert_eq!(ui.posing.bone.as_deref(), Some("Head"));
        let scene = ui.bone_scene(&doc).unwrap();
        let proj = Projector::new(&ui.camera, ui.viewport_rect());
        assert!(ui.bone_gizmo(Some(&scene), &doc, &proj).is_some());
        // Without the panel there's nothing to pose.
        ui.panels.show_bottom = false;
        ui.frame(&mut c, &doc, Pointer::default(), None);
        assert!(ui.bone_scene(&doc).is_none());
        assert_eq!(ui.bone_poses(&doc).len(), 0);
    }
}
