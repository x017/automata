//! Painting with a Prefab Brush: the copies it drops, erasing them, its
//! palette, and which entities belong to a brush group.
//!
//! A brush group is an entity with a [`PrefabBrush`]. Each dab places
//! linked instances of its palette's prefabs on the surface under the
//! brush, the first entity of each copy attached to the group (the rest
//! of a many-entity prefab attached to that one), so copies are ordinary
//! entities that follow the group when it moves. A whole stroke is one
//! undo step.

use std::collections::{HashMap, HashSet};

use automata_core::prefab::PrefabLink;
use automata_core::scene_file::AttachData;
use automata_core::{EntityData, SceneFile, TransformData};
use automata_scene::prefab_brush::{dab_seed, BrushPlacement};
use automata_scene::PrefabBrush;
use glam::{Mat4, Vec3};

use super::{Document, EntityEntry};
use crate::fields_prefab_brush::PaletteEdit;

/// Finds the surface a brush ray meets: from `origin` along `dir`, within
/// `reach` metres, the point and normal hit (world space).
pub type SurfaceProbe<'a> = dyn FnMut(Vec3, Vec3, f32) -> Option<(Vec3, Vec3)> + 'a;

/// Position and rotation of `m`, without its scale: how attachments see
/// the entity they follow.
fn unscaled(m: Mat4) -> Mat4 {
    let (_, rotation, translation) = m.to_scale_rotation_translation();
    Mat4::from_rotation_translation(rotation.normalize(), translation)
}

/// Hands out entity names not yet in the scene, quickly (a numbered name
/// per copy, without rescanning every name each time).
struct Names {
    taken: HashSet<String>,
    next: HashMap<String, u32>,
}

impl Names {
    fn new(doc: &Document) -> Self {
        Self {
            taken: doc.entities.iter().map(|e| e.name().to_string()).collect(),
            next: HashMap::new(),
        }
    }

    fn fresh(&mut self, base: &str) -> String {
        if self.taken.insert(base.to_string()) {
            return base.to_string();
        }
        let n = self.next.entry(base.to_string()).or_insert(2);
        loop {
            let name = format!("{base} {n}");
            *n += 1;
            if self.taken.insert(name.clone()) {
                return name;
            }
        }
    }
}

impl Document {
    /// The frame a bone-less attachment to the entity named `name` hangs
    /// from: where that entity is, without its scale. Follows chains (a
    /// copy's part on the copy on its group), at most 8 deep.
    pub(super) fn followed_frame(&self, name: &str, depth: usize) -> Mat4 {
        if depth > 8 {
            return Mat4::IDENTITY;
        }
        let Some(target) = self.entities.iter().find(|e| e.name() == name) else {
            return Mat4::IDENTITY;
        };
        let parent = match &target.data.attach {
            None => Mat4::IDENTITY,
            Some(a) => match self.attach_frames.get(&target.id) {
                Some(m) => *m,
                None if a.bone.is_empty() => self.followed_frame(&a.to, depth + 1),
                None => Mat4::IDENTITY,
            },
        };
        let own = target
            .data
            .transform
            .map_or(Mat4::IDENTITY, |t| crate::view::model_matrix(&t));
        unscaled(parent * own)
    }

    /// The names of brush group `id`'s copies and their parts (see
    /// [`Self::brush_members`]): what its brush looks through.
    #[must_use]
    pub fn brush_member_names(&self, id: u64) -> Vec<String> {
        self.brush_members(id)
            .into_iter()
            .map(|i| self.entities[i].name().to_string())
            .collect()
    }

    /// Indices of every entity belonging to brush group `id`: attached to
    /// it, or to one of those (a many-entity prefab's parts), in scene
    /// order. Empty for entities that aren't brush groups.
    #[must_use]
    pub fn brush_members(&self, id: u64) -> Vec<usize> {
        let Some(group) = self.index_of(id).map(|i| &self.entities[i]) else {
            return Vec::new();
        };
        if group.data.prefab_brush.is_none() {
            return Vec::new();
        }
        let mut names: HashSet<&str> = HashSet::from([group.name()]);
        let mut members = vec![false; self.entities.len()];
        // Chains are short: a pass per link.
        for _ in 0..8 {
            let mut grew = false;
            for (i, e) in self.entities.iter().enumerate() {
                if members[i] || e.id == id {
                    continue;
                }
                if e.data
                    .attach
                    .as_ref()
                    .is_some_and(|a| names.contains(a.to.as_str()))
                {
                    members[i] = true;
                    names.insert(e.name());
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        members
            .iter()
            .enumerate()
            .filter_map(|(i, &m)| m.then_some(i))
            .collect()
    }

    /// Indices of brush group `id`'s copies: the entities attached
    /// straight to it (each copy's first entity).
    #[must_use]
    pub fn brush_copies(&self, id: u64) -> Vec<usize> {
        let Some(name) = self
            .index_of(id)
            .map(|i| self.entities[i].name().to_string())
        else {
            return Vec::new();
        };
        self.entities
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                e.data
                    .attach
                    .as_ref()
                    .is_some_and(|a| a.to == name && a.bone.is_empty())
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Where each of group `id`'s copies stands in the world, by index.
    fn copy_spots(&self, id: u64, frame: Mat4) -> Vec<(usize, Vec3)> {
        self.brush_copies(id)
            .into_iter()
            .filter_map(|i| {
                let t = self.entities[i].data.transform?;
                Some((i, frame.transform_point3(Vec3::from(t.position))))
            })
            .collect()
    }

    /// Reads prefab file `rel` (variants resolved). `None`, with a note
    /// for the app to show, when it can't be read.
    fn read_brush_prefab(&mut self, rel: &str) -> Option<SceneFile> {
        let base = self.base_dir();
        let read = std::fs::read_to_string(base.join(rel))
            .map_err(|e| e.to_string())
            .and_then(|t| SceneFile::from_ron(&t).map_err(|e| e.to_string()));
        match read {
            Ok(mut file) if !file.entities.is_empty() => {
                // Variants arrive resolved (problems noted, as on load).
                for problem in file.resolve_prefabs(&base) {
                    let note = format!("Prefab brush: {problem}");
                    if !self.notes.contains(&note) {
                        self.notes.push(note);
                    }
                }
                Some(file)
            }
            Ok(_) => None,
            Err(e) => {
                let note = format!("Prefab brush: couldn't read {rel}: {e}");
                if !self.notes.contains(&note) {
                    self.notes.push(note);
                }
                None
            }
        }
    }

    /// Adds one copy of prefab `file` (`rel`) at `p`, attached to the
    /// group named `group` (which hangs at `frame`).
    fn add_copy(
        &mut self,
        names: &mut Names,
        (group, frame): (&str, Mat4),
        (rel, file): (&str, &SceneFile),
        p: &BrushPlacement,
    ) {
        let matrix =
            |t: Option<TransformData>| t.map_or(Mat4::IDENTITY, |t| crate::view::model_matrix(&t));
        let root_local = matrix(file.entities[0].transform);
        // The copy keeps the prefab's own turn and size, placed by the brush.
        let (scale, rotation, _) = root_local.to_scale_rotation_translation();
        let root_world =
            Mat4::from_scale_rotation_translation(Vec3::splat(p.scale), p.rotation, p.position)
                * Mat4::from_scale_rotation_translation(scale, rotation, Vec3::ZERO);
        let to_world = root_world * root_local.inverse();
        // The prefab's names become the copy's.
        let renamed: Vec<String> = file
            .entities
            .iter()
            .map(|e| names.fresh(e.name.as_deref().unwrap_or("Entity")))
            .collect();
        let old: HashMap<&str, &str> = file
            .entities
            .iter()
            .zip(&renamed)
            .filter_map(|(e, new)| Some((e.name.as_deref()?, new.as_str())))
            .collect();
        for (i, (source, name)) in file.entities.iter().zip(&renamed).enumerate() {
            let mut data: EntityData = source.clone();
            data.name = Some(name.clone());
            data.prefab = Some(PrefabLink {
                path: rel.to_string(),
                index: u32::try_from(i).unwrap_or(0),
                overrides: Vec::new(),
            });
            let inside = source.attach.as_ref().and_then(|a| old.get(a.to.as_str()));
            if i == 0 {
                data.attach = Some(AttachData {
                    to: group.to_string(),
                    bone: String::new(),
                });
                data.transform = Some(TransformData::from(automata_scene::offset_for(
                    frame, root_world,
                )));
            } else if let (Some(to), Some(a)) = (inside, &mut data.attach) {
                // Follows another part of the prefab: the copy's part now.
                a.to = (*to).to_string();
            } else if data.attach.is_none() {
                // A loose part rides on the copy's first entity.
                let world = to_world * matrix(source.transform);
                data.attach = Some(AttachData {
                    to: renamed[0].clone(),
                    bone: String::new(),
                });
                data.transform = Some(TransformData::from(automata_scene::offset_for(
                    unscaled(root_world),
                    world,
                )));
            }
            // The placement (and new name/attach) shows as overrides.
            let overrides = automata_core::prefab::overrides(source, &data);
            if let Some(link) = &mut data.prefab {
                link.overrides = overrides;
            }
            let id = self.alloc_id();
            self.entities.push(EntityEntry { id, data });
        }
    }

    /// Lays one dab of brush group `id`'s Prefab Brush: copies of its
    /// palette's prefabs over the disc of `radius` metres around `point`
    /// (on a surface facing `normal`), about `density × area × strength`
    /// of them, each on the surface `probe` finds under it and at least
    /// `spacing` from every other copy. Part of a stroke: one undo step
    /// per stroke (until [`Document::end_gesture`]). Returns how many
    /// copies it placed.
    pub fn paint_prefabs(
        &mut self,
        id: u64,
        (point, normal): (Vec3, Vec3),
        radius: f32,
        strength: f32,
        probe: &mut SurfaceProbe<'_>,
    ) -> usize {
        let Some(gi) = self.index_of(id) else {
            return 0;
        };
        let Some(brush) = self.entities[gi].data.prefab_brush.clone() else {
            return 0;
        };
        let group = self.entities[gi].name().to_string();
        let frame = self
            .world_matrix(&self.entities[gi])
            .map_or(Mat4::IDENTITY, unscaled);
        let mut spots: Vec<Vec3> = self
            .copy_spots(id, frame)
            .into_iter()
            .map(|(_, p)| p)
            .collect();
        let seed = dab_seed(point, self.next_id ^ (spots.len() as u64).rotate_left(32));
        let mut files: HashMap<usize, Option<SceneFile>> = HashMap::new();
        let mut names = Names::new(self);
        let mut placed = 0;
        for c in brush.dab(point, normal, radius, strength, seed) {
            let Some((hit, n)) = probe(c.origin, c.dir, c.reach) else {
                continue;
            };
            let Some(p) = brush.place(&c, hit, n) else {
                continue;
            };
            if !brush.fits(p.position, &spots) {
                continue;
            }
            let rel = brush.palette[c.prefab].prefab.clone();
            if let std::collections::hash_map::Entry::Vacant(slot) = files.entry(c.prefab) {
                slot.insert(self.read_brush_prefab(&rel));
            }
            let Some(file) = files.get(&c.prefab).and_then(Option::as_ref) else {
                continue;
            };
            if !self.mid_gesture {
                self.push_undo();
                self.mid_gesture = true;
            }
            let file = file.clone();
            self.add_copy(&mut names, (&group, frame), (&rel, &file), &p);
            spots.push(p.position);
            placed += 1;
        }
        if placed > 0 {
            // Linked copies compare against their prefab when saved.
            for link in self.distinct_links() {
                if self.prefab_base(&link).is_none() {
                    self.load_prefab_base(&link);
                }
            }
            self.touch();
        }
        placed
    }

    /// Erases brush group `id`'s copies standing within `radius` metres of
    /// `point`: all of them at full `strength`, about that share below.
    /// Each copy goes with its parts. Part of a stroke, like
    /// [`Self::paint_prefabs`]. Returns how many copies it removed.
    pub fn erase_prefabs(&mut self, id: u64, point: Vec3, radius: f32, strength: f32) -> usize {
        let Some(gi) = self.index_of(id) else {
            return 0;
        };
        if self.entities[gi].data.prefab_brush.is_none() {
            return 0;
        }
        let frame = self
            .world_matrix(&self.entities[gi])
            .map_or(Mat4::IDENTITY, unscaled);
        let spots = self.copy_spots(id, frame);
        let at: Vec<Vec3> = spots.iter().map(|(_, p)| *p).collect();
        let seed = dab_seed(point, self.next_id);
        let gone: Vec<usize> = PrefabBrush::erase(&at, point, radius, strength, seed)
            .into_iter()
            .map(|k| spots[k].0)
            .collect();
        if gone.is_empty() {
            return 0;
        }
        let mut doomed: HashSet<String> = gone
            .iter()
            .map(|&i| self.entities[i].name().to_string())
            .collect();
        // Their parts, however deep.
        for _ in 0..8 {
            let before = doomed.len();
            for e in &self.entities {
                if e.data
                    .attach
                    .as_ref()
                    .is_some_and(|a| doomed.contains(&a.to))
                {
                    doomed.insert(e.name().to_string());
                }
            }
            if doomed.len() == before {
                break;
            }
        }
        if !self.mid_gesture {
            self.push_undo();
            self.mid_gesture = true;
        }
        let removed: Vec<u64> = self
            .entities
            .iter()
            .filter(|e| doomed.contains(e.name()))
            .map(|e| e.id)
            .collect();
        self.entities.retain(|e| !doomed.contains(e.name()));
        for rid in removed {
            if self.is_selected(rid) {
                self.toggle_selected(rid);
            }
        }
        self.touch();
        gone.len()
    }

    /// Applies a palette edit to brush group `id`. One undo step; false
    /// without a brush or when nothing changed.
    pub fn edit_brush_palette(&mut self, id: u64, edit: &PaletteEdit) -> bool {
        self.modify(id, false, |d| {
            if let Some(b) = &mut d.prefab_brush {
                crate::fields_prefab_brush::edit_palette(b, edit);
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::CreateKind;

    /// A scene folder with a rock prefab (a box, one entity) and a lamp
    /// prefab (a post with a light attached to it).
    fn project() -> (std::path::PathBuf, Document) {
        let dir = std::env::temp_dir().join(format!(
            "oberon_prefab_brush_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(dir.join("prefabs")).unwrap();
        let rock = r#"(version: 1, entities: [(name: Some("Rock"), transform: Some((position: (0.0, 0.0, 0.0), rotation_euler: (0.0, 0.0, 0.0), scale: (2.0, 2.0, 2.0))), mesh_visual: Some((primitive: Cube(size: 1.0), color: (0.5, 0.5, 0.5, 1.0))))])"#;
        std::fs::write(dir.join("prefabs/rock.prefab"), rock).unwrap();
        let lamp = r#"(version: 1, entities: [
            (name: Some("Post"), transform: Some((position: (0.0, 0.0, 0.0), rotation_euler: (0.0, 0.0, 0.0), scale: (1.0, 1.0, 1.0)))),
            (name: Some("Bulb"), transform: Some((position: (0.0, 2.0, 0.0), rotation_euler: (0.0, 0.0, 0.0), scale: (1.0, 1.0, 1.0)))),
        ])"#;
        std::fs::write(dir.join("prefabs/lamp.prefab"), lamp).unwrap();
        let mut doc = Document::new();
        doc.path = Some(dir.join("level.ron"));
        (dir, doc)
    }

    /// Flat ground at height `y`.
    fn ground(y: f32) -> impl FnMut(Vec3, Vec3, f32) -> Option<(Vec3, Vec3)> {
        move |o: Vec3, d: Vec3, _| (d.y < -1e-3).then(|| (o + d * ((y - o.y) / d.y), Vec3::Y))
    }

    fn brush_group(doc: &mut Document, palette: &[&str]) -> u64 {
        let id = doc.create(CreateKind::PrefabBrush);
        for p in palette {
            assert!(doc.edit_brush_palette(id, &PaletteEdit::Add((*p).to_string())));
        }
        id
    }

    #[test]
    fn a_stroke_paints_spaced_linked_copies_attached_to_the_group_in_one_undo_step() {
        let (dir, mut doc) = project();
        let id = brush_group(&mut doc, &["prefabs/rock.prefab"]);
        doc.modify(id, false, |d| {
            let b = d.prefab_brush.as_mut().unwrap();
            b.density = 2.0;
            b.spacing = 1.0;
            d.transform.as_mut().unwrap().position = [10.0, 0.0, 0.0];
        });
        let undo_before = doc.undo.len();
        let mut probe = ground(0.5);
        let mut placed = 0;
        for x in [0.0, 1.0, 2.0, 3.0] {
            placed +=
                doc.paint_prefabs(id, (Vec3::new(x, 0.5, 0.0), Vec3::Y), 3.0, 1.0, &mut probe);
        }
        doc.end_gesture();
        assert!(placed >= 10, "placed {placed}");
        assert_eq!(doc.undo.len(), undo_before + 1, "one step for the stroke");
        let members = doc.brush_members(id);
        assert_eq!(members.len(), placed);
        let group = doc.entities[doc.index_of(id).unwrap()].name().to_string();
        let mut spots = Vec::new();
        for &i in &members {
            let e = &doc.entities[i];
            assert_eq!(e.data.attach.as_ref().unwrap().to, group);
            assert_eq!(e.data.prefab.as_ref().unwrap().path, "prefabs/rock.prefab");
            let world = doc.world_matrix(e).unwrap();
            let (scale, _, at) = world.to_scale_rotation_translation();
            assert!((at.y - 0.5).abs() < 1e-4, "on the ground: {at}");
            assert!(at.x < 7.0, "in world space, not the group's: {at}");
            assert!(
                (1.6 - 1e-3..=2.4 + 1e-3).contains(&scale.x),
                "the prefab's 2 × 0.8..1.2: {scale}"
            );
            spots.push(at);
        }
        for (i, a) in spots.iter().enumerate() {
            for b in &spots[i + 1..] {
                assert!(a.distance(*b) >= 1.0 - 1e-4, "kept apart");
            }
        }
        // Unique names, and the saved file lists the copies as links.
        let mut names: Vec<&str> = doc.entities.iter().map(EntityEntry::name).collect();
        names.sort_unstable();
        let n = names.len();
        names.dedup();
        assert_eq!(names.len(), n);
        let file = doc.to_scene_file();
        let copy = file.entities.iter().find(|e| e.prefab.is_some()).unwrap();
        // Where it sits is the instance's own; following the group shows.
        assert!(copy
            .prefab
            .as_ref()
            .unwrap()
            .overrides
            .contains(&"attach".to_string()));
        // Undo takes the whole stroke away.
        assert!(doc.undo());
        assert_eq!(doc.brush_members(id), Vec::<usize>::new());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn many_entity_prefabs_keep_their_parts_together_and_erase_as_one() {
        let (dir, mut doc) = project();
        let id = brush_group(&mut doc, &["prefabs/lamp.prefab"]);
        doc.modify(id, false, |d| {
            let b = d.prefab_brush.as_mut().unwrap();
            b.density = 0.5;
            b.scale = [1.0, 1.0];
        });
        let mut probe = ground(0.0);
        let placed = doc.paint_prefabs(id, (Vec3::ZERO, Vec3::Y), 4.0, 1.0, &mut probe);
        doc.end_gesture();
        assert!(placed > 0);
        let members = doc.brush_members(id);
        assert_eq!(members.len(), placed * 2, "post and bulb each");
        for &i in &members {
            let e = &doc.entities[i];
            if e.name().starts_with("Bulb") {
                let post = &e.data.attach.as_ref().unwrap().to;
                assert!(post.starts_with("Post"), "the bulb rides its own post");
                let post_at = doc
                    .entities
                    .iter()
                    .find(|p| p.name() == post)
                    .and_then(|p| doc.world_matrix(p))
                    .unwrap()
                    .w_axis;
                let bulb_at = doc.world_matrix(e).unwrap().w_axis;
                assert!(
                    ((bulb_at - post_at).length() - 2.0).abs() < 1e-3,
                    "2 m above it"
                );
            }
        }
        // The eraser takes copies with their parts.
        let removed = doc.erase_prefabs(id, Vec3::ZERO, 100.0, 1.0);
        doc.end_gesture();
        assert_eq!(removed, placed);
        assert_eq!(doc.brush_members(id), Vec::<usize>::new());
        assert!(!doc.entities.iter().any(|e| e.name().starts_with("Bulb")));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn copies_skip_steep_ground_and_missing_prefabs_leave_a_note() {
        let (dir, mut doc) = project();
        let id = brush_group(&mut doc, &["prefabs/rock.prefab"]);
        doc.modify(id, false, |d| {
            let b = d.prefab_brush.as_mut().unwrap();
            b.density = 2.0;
            b.max_slope = 20.0;
        });
        let mut wall = |o: Vec3, d: Vec3, _| Some((o + d, Vec3::new(1.0, 1.0, 0.0).normalize()));
        assert_eq!(
            doc.paint_prefabs(id, (Vec3::ZERO, Vec3::Y), 3.0, 1.0, &mut wall),
            0
        );
        let mut nothing = |_: Vec3, _: Vec3, _| None;
        assert_eq!(
            doc.paint_prefabs(id, (Vec3::ZERO, Vec3::Y), 3.0, 1.0, &mut nothing),
            0
        );
        let missing = brush_group(&mut doc, &["prefabs/gone.prefab"]);
        doc.modify(missing, false, |d| {
            d.prefab_brush.as_mut().unwrap().density = 2.0;
        });
        let mut probe = ground(0.0);
        assert_eq!(
            doc.paint_prefabs(missing, (Vec3::ZERO, Vec3::Y), 3.0, 1.0, &mut probe),
            0
        );
        assert!(doc.notes.iter().any(|n| n.contains("gone.prefab")));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn moving_or_deleting_the_group_takes_its_copies_along() {
        let (dir, mut doc) = project();
        let id = brush_group(&mut doc, &["prefabs/rock.prefab"]);
        doc.modify(id, false, |d| {
            d.prefab_brush.as_mut().unwrap().density = 1.0;
        });
        let mut probe = ground(0.0);
        assert!(doc.paint_prefabs(id, (Vec3::ZERO, Vec3::Y), 3.0, 1.0, &mut probe) > 0);
        doc.end_gesture();
        let first = doc.brush_members(id)[0];
        let before = doc.world_matrix(&doc.entities[first]).unwrap().w_axis;
        doc.modify(id, false, |d| {
            d.transform.as_mut().unwrap().position[2] = 5.0;
        });
        let after = doc.world_matrix(&doc.entities[first]).unwrap().w_axis;
        assert!(
            (after.z - before.z - 5.0).abs() < 1e-4,
            "followed the group"
        );
        let count = doc.entities.len();
        assert!(doc.delete_entity(id));
        assert_eq!(doc.entities.len(), 0, "{count} entities all gone");
        assert!(doc.undo());
        assert_eq!(doc.entities.len(), count, "one undo brings them back");
        std::fs::remove_dir_all(dir).ok();
    }
}
