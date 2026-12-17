//! Building with modular kits: what rides on a piece (its parts and snap
//! points), snapping a dragged piece's points onto other pieces' points
//! or its corners onto other corners, dropping things onto the floor, and
//! Array (repeating a piece, with its parts, along a line or a grid).

use std::collections::{HashMap, HashSet};

use automata_core::{EntityData, TransformData};
use automata_scene::snap::{self, SnapMatch};
use glam::{Mat4, Vec3};

use super::{turn_about_y, Document, EntityEntry};

/// Position and rotation of `m`, without its scale: how attachments see
/// the entity they follow.
fn unscaled(m: Mat4) -> Mat4 {
    let (_, rotation, translation) = m.to_scale_rotation_translation();
    Mat4::from_rotation_translation(rotation.normalize(), translation)
}

/// Most distinct corners a custom mesh offers for vertex snapping; past
/// this its bounding box's corners stand in.
const MAX_MESH_CORNERS: usize = 512;

/// How an Array repeats a piece: `count` copies along `step` (each turned
/// `turn_y` radians about Y from the one before), and that whole line
/// repeated in `rows` rows `row_step` apart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArraySpec {
    /// Copies along the line, besides the original.
    pub count: usize,
    /// From one copy to the next (metres, world space).
    pub step: [f32; 3],
    /// Turn from one copy to the next about Y (radians).
    pub turn_y: f32,
    /// Rows, counting the first (1: just the line).
    pub rows: usize,
    /// From one row to the next (metres, world space).
    pub row_step: [f32; 3],
}

impl ArraySpec {
    /// A line of `count` copies `step` apart.
    #[must_use]
    pub fn line(count: usize, step: [f32; 3]) -> Self {
        Self {
            count,
            step,
            turn_y: 0.0,
            rows: 1,
            row_step: [0.0; 3],
        }
    }

    /// How many copies it makes (the original isn't one).
    #[must_use]
    pub fn copies(&self) -> usize {
        (self.count + 1) * self.rows.max(1) - 1
    }
}

/// One thing to drop onto the floor: where to look for the surface and
/// how far its lowest point is from it.
#[derive(Debug, Clone, PartialEq)]
pub struct DropPlan {
    /// The entity.
    pub id: u64,
    /// Its lowest point (world Y).
    pub bottom: f32,
    /// Its highest point (world Y): rays start just above it.
    pub top: f32,
    /// Where to cast rays down (world XZ).
    pub footprint: [(f32, f32); 5],
    /// What the rays look through: the entity and what rides on it.
    pub skip: Vec<String>,
}

/// The corners an entity offers for vertex snapping, in its own space: a
/// block's corners, a custom mesh's distinct vertices, else its bounding
/// box's corners. Empty for entities that show nothing.
#[must_use]
pub fn local_corners(data: &EntityData) -> Vec<Vec3> {
    if !crate::view::has_visual(data) {
        return Vec::new();
    }
    if let Some(block) = &data.block {
        let points = block
            .polygons()
            .into_iter()
            .flat_map(|p| p.vertices.into_iter().map(|v| v.pos.as_vec3()));
        return snap::distinct_points(points, 1e-4);
    }
    if let Some(automata_core::PrimitiveData::Custom { mesh }) =
        data.mesh_visual.as_ref().map(|m| &m.primitive)
    {
        if mesh.vertices.len() <= MAX_MESH_CORNERS * 4 {
            let points =
                snap::distinct_points(mesh.vertices.iter().map(|v| Vec3::from(v.position)), 1e-4);
            if points.len() <= MAX_MESH_CORNERS {
                return points;
            }
        }
    }
    let (c, h) = crate::view::local_bounds(data);
    box_corners(c - h, c + h).to_vec()
}

/// The eight corners of the box `lo`..`hi`.
fn box_corners(lo: Vec3, hi: Vec3) -> [Vec3; 8] {
    [
        Vec3::new(lo.x, lo.y, lo.z),
        Vec3::new(hi.x, lo.y, lo.z),
        Vec3::new(lo.x, hi.y, lo.z),
        Vec3::new(hi.x, hi.y, lo.z),
        Vec3::new(lo.x, lo.y, hi.z),
        Vec3::new(hi.x, lo.y, hi.z),
        Vec3::new(lo.x, hi.y, hi.z),
        Vec3::new(hi.x, hi.y, hi.z),
    ]
}

impl Document {
    /// Indices of the entities riding on entity `id`: attached to it with
    /// no bone, or to one of those (a prefab's parts and snap points), in
    /// scene order.
    #[must_use]
    pub fn riders(&self, id: u64) -> Vec<usize> {
        let Some(root) = self.index_of(id).map(|i| &self.entities[i]) else {
            return Vec::new();
        };
        let mut names: HashSet<&str> = HashSet::from([root.name()]);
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
                    .is_some_and(|a| a.bone.is_empty() && names.contains(a.to.as_str()))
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

    /// The ids of entity `id` and everything riding on it.
    fn piece_ids(&self, id: u64) -> HashSet<u64> {
        let mut ids: HashSet<u64> = self
            .riders(id)
            .into_iter()
            .map(|i| self.entities[i].id)
            .collect();
        ids.insert(id);
        ids
    }

    /// Where entity `e` is in the world (its origin).
    fn world_point(&self, e: &EntityEntry) -> Option<Vec3> {
        self.world_matrix(e).map(|m| m.w_axis.truncate())
    }

    /// Snap point snapping: with piece `id` at `world` (its world
    /// transform during a drag), the closest pair of compatible snap
    /// points, one riding on the piece and one elsewhere, within
    /// [`snap::SNAP_RADIUS`]. Moving the piece by the match's offset
    /// makes them meet.
    #[must_use]
    pub fn snap_to_points(&self, id: u64, world: &TransformData) -> Option<SnapMatch> {
        let root = &self.entities[self.index_of(id)?];
        let now = unscaled(self.world_matrix(root)?);
        let then = unscaled(crate::view::model_matrix(world));
        let to_then = then * now.inverse();
        let piece = self.piece_ids(id);
        let mut moving: Vec<(Vec3, &str)> = Vec::new();
        let mut still: Vec<(Vec3, &str)> = Vec::new();
        for e in &self.entities {
            let Some(point) = &e.data.snap_point else {
                continue;
            };
            let Some(at) = self.world_point(e) else {
                continue;
            };
            if e.id == id {
                // A snap point being placed itself doesn't snap.
                continue;
            }
            if piece.contains(&e.id) {
                moving.push((to_then.transform_point3(at), &point.kind));
            } else {
                still.push((at, &point.kind));
            }
        }
        snap::snap_offset(&moving, &still, snap::SNAP_RADIUS)
    }

    /// An entity's snapping corners in the world.
    fn world_corners(&self, e: &EntityEntry) -> Vec<Vec3> {
        let Some(m) = self.world_matrix(e) else {
            return Vec::new();
        };
        local_corners(&e.data)
            .into_iter()
            .map(|p| m.transform_point3(p))
            .collect()
    }

    /// Vertex snapping: with piece `id` at `world`, the corner of another
    /// entity nearest the cursor on screen (within `reach` pixels) and the
    /// piece's corner nearest that one. `screen` projects world points.
    #[must_use]
    pub fn snap_to_vertex(
        &self,
        id: u64,
        world: &TransformData,
        cursor: (f32, f32),
        reach: f32,
        screen: &dyn Fn(Vec3) -> Option<(f32, f32)>,
    ) -> Option<SnapMatch> {
        let root = &self.entities[self.index_of(id)?];
        let now = self.world_matrix(root)?;
        let to_then = {
            let mut then = *world;
            // Turning or sizing isn't part of a move; only where it is.
            then.rotation_euler = self.world_transform(root)?.rotation_euler;
            then.scale = self.world_transform(root)?.scale;
            crate::view::model_matrix(&then) * now.inverse()
        };
        let piece = self.piece_ids(id);
        let mut moving = Vec::new();
        let mut still = Vec::new();
        for e in &self.entities {
            if piece.contains(&e.id) {
                moving.extend(
                    self.world_corners(e)
                        .into_iter()
                        .map(|p| to_then.transform_point3(p)),
                );
            } else {
                still.extend(self.world_corners(e));
            }
        }
        snap::nearest_vertex_offset(&moving, &still, cursor, reach, screen)
    }

    /// The selected entities to drop onto the floor (each once: one riding
    /// on another selected entity goes with it), with where to look.
    #[must_use]
    pub fn drop_plans(&self) -> Vec<DropPlan> {
        let selected = self.selection();
        let riding: HashSet<u64> = selected
            .iter()
            .flat_map(|&id| self.riders(id))
            .map(|i| self.entities[i].id)
            .collect();
        selected
            .into_iter()
            .filter(|id| !riding.contains(id))
            .filter_map(|id| {
                let e = &self.entities[self.index_of(id)?];
                let m = self.world_matrix(e)?;
                let (lo, hi) = if crate::view::has_visual(&e.data) {
                    let (c, h) = crate::view::local_bounds(&e.data);
                    box_corners(c - h, c + h).into_iter().fold(
                        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
                        |(lo, hi), p| {
                            let w = m.transform_point3(p);
                            (lo.min(w), hi.max(w))
                        },
                    )
                } else {
                    let p = m.w_axis.truncate();
                    (p, p)
                };
                let mut skip: Vec<String> = self
                    .riders(id)
                    .into_iter()
                    .map(|i| self.entities[i].name().to_string())
                    .collect();
                skip.push(e.name().to_string());
                Some(DropPlan {
                    id,
                    bottom: lo.y,
                    top: hi.y,
                    footprint: snap::footprint(lo, hi),
                    skip,
                })
            })
            .collect()
    }

    /// Moves entities up (or down) by world distances, one undo step:
    /// what Drop to Floor does once the app has found the floor. Returns
    /// how many moved.
    pub fn lift_entities(&mut self, moves: &[(u64, f32)]) -> usize {
        let moves: Vec<(u64, f32)> = moves
            .iter()
            .copied()
            .filter(|(id, dy)| dy.abs() > 1e-5 && dy.is_finite() && self.index_of(*id).is_some())
            .collect();
        if moves.is_empty() {
            return 0;
        }
        self.push_undo();
        for &(id, dy) in &moves {
            let i = self.index_of(id).unwrap_or_default();
            let e = &self.entities[i];
            let Some(mut world) = self.world_transform(e) else {
                continue;
            };
            world.position[1] += dy;
            let local = self.local_from_world(e, world);
            self.entities[i].data.transform = Some(local);
        }
        self.touch();
        moves.len()
    }

    /// Repeats entity `id`, with everything riding on it, as `spec` says:
    /// each copy's parts are renamed and follow that copy. One undo step;
    /// the original and its copies are selected, so they move as one.
    /// Returns the copies' ids (their first entities), row by row.
    pub fn array(&mut self, id: u64, spec: ArraySpec) -> Vec<u64> {
        let Some(idx) = self.index_of(id) else {
            return Vec::new();
        };
        if spec.copies() == 0 {
            return Vec::new();
        }
        let root = self.entities[idx].clone();
        let parts: Vec<EntityEntry> = self
            .riders(id)
            .into_iter()
            .map(|i| self.entities[i].clone())
            .collect();
        let Some(world) = self.world_transform(&root) else {
            return Vec::new();
        };
        self.push_undo();
        let mut taken: HashSet<String> =
            self.entities.iter().map(|e| e.name().to_string()).collect();
        let mut fresh = |base: &str| {
            let mut n = 2;
            let mut name = base.to_string();
            while taken.contains(&name) {
                name = format!("{base} {n}");
                n += 1;
            }
            taken.insert(name.clone());
            name
        };
        let base_of = |name: &str| -> String {
            // "Wall 3" copies as "Wall 4", not "Wall 3 2".
            match name.rsplit_once(' ') {
                Some((head, tail)) if tail.parse::<u32>().is_ok() => head.to_string(),
                _ => name.to_string(),
            }
        };
        let mut added: Vec<EntityEntry> = Vec::new();
        let mut ids = Vec::new();
        for r in 0..spec.rows.max(1) {
            for k in 0..=spec.count {
                if r == 0 && k == 0 {
                    continue;
                }
                #[allow(clippy::cast_precision_loss)] // counts are small
                let (kf, rf) = (k as f32, r as f32);
                let mut at = world;
                for axis in 0..3 {
                    at.position[axis] += spec.step[axis] * kf + spec.row_step[axis] * rf;
                }
                at.rotation_euler = turn_about_y(&at, spec.turn_y * kf);
                let mut names: HashMap<String, String> = HashMap::new();
                let mut data = root.data.clone();
                let name = fresh(&base_of(root.name()));
                names.insert(root.name().to_string(), name.clone());
                data.name = Some(name);
                data.transform = Some(self.local_from_world(&root, at));
                let new_id = self.alloc_id();
                added.push(EntityEntry { id: new_id, data });
                ids.push(new_id);
                for part in &parts {
                    let mut data = part.data.clone();
                    let name = fresh(&base_of(part.name()));
                    names.insert(part.name().to_string(), name.clone());
                    data.name = Some(name);
                    if let Some(a) = &mut data.attach {
                        if let Some(to) = names.get(&a.to) {
                            a.to.clone_from(to);
                        }
                    }
                    let part_id = self.alloc_id();
                    added.push(EntityEntry { id: part_id, data });
                }
            }
        }
        // The copies go right after the original and its parts.
        let after = self
            .riders(id)
            .into_iter()
            .chain([idx])
            .max()
            .unwrap_or(idx);
        let tail = self.entities.split_off(after + 1);
        self.entities.extend(added);
        self.entities.extend(tail);
        let mut all = vec![id];
        all.extend(&ids);
        self.select_many(&all);
        self.touch();
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{ComponentKind, CreateKind};

    /// A 4 m wall piece at `x` with a snap point at each end (kind
    /// `kind`), riding on it.
    fn wall(doc: &mut Document, x: f32, kind: &str) -> u64 {
        let id = doc.create(CreateKind::Block);
        let name = doc.entities[doc.index_of(id).unwrap()].name().to_string();
        doc.modify(id, false, |d| {
            d.block.as_mut().unwrap().size = Vec3::new(4.0, 3.0, 0.5);
            d.transform.as_mut().unwrap().position = [x, 1.5, 0.0];
        });
        for end in [-2.0, 2.0] {
            let end_name = doc.unique_name("End");
            let i = doc.add_entity_named(&end_name);
            let p = doc.entities[i].id;
            doc.modify(p, false, |d| {
                d.snap_point = Some(automata_scene::SnapPoint::new(kind));
                d.attach = Some(automata_core::scene_file::AttachData {
                    to: name.clone(),
                    bone: String::new(),
                });
                d.transform.as_mut().unwrap().position = [end, -1.5, 0.0];
            });
        }
        id
    }

    fn at(doc: &Document, id: u64) -> Vec3 {
        let e = &doc.entities[doc.index_of(id).unwrap()];
        doc.world_matrix(e).unwrap().w_axis.truncate()
    }

    #[test]
    fn a_kit_piece_saved_as_a_prefab_keeps_its_snap_points() {
        let dir = std::env::temp_dir().join(format!("oberon_kit_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut doc = Document::new();
        doc.path = Some(dir.join("level.ron"));
        let a = wall(&mut doc, 0.0, "wall");
        let file = doc.prefab_of(a).unwrap();
        assert_eq!(file.entities.len(), 3, "the wall and both ends");
        assert!(file.entities[1].snap_point.is_some());
        std::fs::write(dir.join("wall.prefab"), file.to_ron().unwrap()).unwrap();
        assert!(doc.link_prefab_parts(a, "wall.prefab"));
        let links: Vec<u32> = std::iter::once(doc.index_of(a).unwrap())
            .chain(doc.riders(a))
            .map(|i| doc.entities[i].data.prefab.as_ref().unwrap().index)
            .collect();
        assert_eq!(links, [0, 1, 2]);
        assert!(doc.undo(), "linking is one step");
        assert!(doc.entities.iter().all(|e| e.data.prefab.is_none()));
        assert!(doc.redo());

        // A second copy: its ends follow it, not the first wall, and
        // keep their offsets from it.
        let ids = doc.instantiate_linked("wall.prefab", &file, [10.0, 1.5, 0.0]);
        assert_eq!(ids.len(), 3);
        let copy = ids[0];
        let ends = doc.riders(copy);
        assert_eq!(ends.len(), 2, "the copy's own ends");
        let xs: Vec<f32> = ends
            .iter()
            .map(|&i| doc.world_matrix(&doc.entities[i]).unwrap().w_axis.x)
            .collect();
        assert!(
            (xs[0] - 8.0).abs() < 1e-4 && (xs[1] - 12.0).abs() < 1e-4,
            "{xs:?}"
        );
        // Saved, the renamed attach shows as an override and survives.
        let saved = doc.to_scene_file();
        let end = &saved.entities[ends[0]];
        let overrides = &end.prefab.as_ref().unwrap().overrides;
        assert!(
            overrides.iter().any(|o| o.starts_with("attach")),
            "{overrides:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_dragged_wall_snaps_its_end_onto_the_next_walls_end() {
        let mut doc = Document::new();
        let a = wall(&mut doc, 0.0, "wall");
        let b = wall(&mut doc, 10.0, "wall");
        assert_eq!(doc.riders(a).len(), 2, "both ends ride on it");
        // Drag B to 4.3: its left end (2.3) is 0.3 from A's right end (2).
        let mut world = doc
            .world_transform(&doc.entities[doc.index_of(b).unwrap()])
            .unwrap();
        world.position[0] = 4.3;
        let m = doc.snap_to_points(b, &world).expect("a snap");
        assert!(
            (m.offset() - Vec3::new(-0.3, 0.0, 0.0)).length() < 1e-4,
            "{m:?}"
        );
        // Too far: no snap.
        world.position[0] = 5.0;
        assert!(doc.snap_to_points(b, &world).is_none());
        // Kinds that don't join don't snap.
        let c = wall(&mut doc, 20.0, "door");
        let mut world = doc
            .world_transform(&doc.entities[doc.index_of(c).unwrap()])
            .unwrap();
        world.position[0] = -4.2;
        assert!(doc.snap_to_points(c, &world).is_none());
        // Moving a snap point itself doesn't snap it.
        let end = doc.entities[doc.riders(b)[0]].id;
        let near = TransformData {
            position: [2.1, 0.0, 0.0],
            ..TransformData::default()
        };
        assert!(doc.snap_to_points(end, &near).is_none());
    }

    #[test]
    fn vertex_snapping_puts_a_corner_on_the_corner_under_the_cursor() {
        let mut doc = Document::new();
        let a = doc.create(CreateKind::Block); // 1 m box at (0, 0.5, 0)
        let b = doc.create(CreateKind::Block);
        doc.modify(b, false, |d| {
            d.transform.as_mut().unwrap().position = [3.0, 0.5, 0.0];
        });
        let screen = |v: Vec3| Some((v.x * 100.0, -v.y * 100.0));
        // Dragging B near A, the cursor on A's top right corner (0.5, 1).
        let mut world = doc
            .world_transform(&doc.entities[doc.index_of(b).unwrap()])
            .unwrap();
        world.position[0] = 1.2;
        let m = doc
            .snap_to_vertex(b, &world, (50.0, -100.0), 12.0, &screen)
            .expect("a corner");
        assert!((m.to - Vec3::new(0.5, 1.0, m.to.z)).length() < 1e-4);
        // B's nearest corner (its left side, x = 0.7) lands there.
        assert!((m.from.x - 0.7).abs() < 1e-4 && (m.offset().x + 0.2).abs() < 1e-4);
        let _ = a;
    }

    #[test]
    fn drop_plans_look_under_each_selected_thing_once() {
        let mut doc = Document::new();
        let crate_id = wall(&mut doc, 0.0, "");
        doc.modify(crate_id, false, |d| {
            d.transform.as_mut().unwrap().position[1] = 5.0;
        });
        let end = doc.entities[doc.riders(crate_id)[0]].id;
        doc.select_many(&[crate_id, end]);
        let plans = doc.drop_plans();
        assert_eq!(plans.len(), 1, "the end rides on the wall");
        let p = &plans[0];
        assert!((p.bottom - 3.5).abs() < 1e-4 && (p.top - 6.5).abs() < 1e-4);
        assert_eq!(p.skip.len(), 3, "the wall and its two ends");
        assert_eq!(doc.lift_entities(&[(crate_id, -3.5)]), 1);
        assert!((at(&doc, crate_id).y - 1.5).abs() < 1e-4);
        assert!((at(&doc, end).y - 0.0).abs() < 1e-4, "the end came along");
        assert!(doc.undo());
        assert!((at(&doc, crate_id).y - 5.0).abs() < 1e-4);
    }

    #[test]
    fn array_repeats_a_piece_with_its_parts_in_rows() {
        let mut doc = Document::new();
        let a = wall(&mut doc, 0.0, "wall");
        let before = doc.entity_count();
        let spec = ArraySpec {
            count: 2,
            step: [4.0, 0.0, 0.0],
            turn_y: 0.0,
            rows: 2,
            row_step: [0.0, 0.0, 6.0],
        };
        assert_eq!(spec.copies(), 5);
        let copies = doc.array(a, spec);
        assert_eq!(copies.len(), 5);
        assert_eq!(doc.entity_count(), before + 5 * 3, "each with its two ends");
        let last = *copies.last().unwrap();
        assert!((at(&doc, last) - Vec3::new(8.0, 1.5, 6.0)).length() < 1e-4);
        // Each copy's ends ride on that copy.
        let ends = doc.riders(last);
        assert_eq!(ends.len(), 2);
        let xs: Vec<f32> = ends
            .iter()
            .map(|&i| at(&doc, doc.entities[i].id).x)
            .collect();
        assert!(
            xs.iter().any(|x| (x - 6.0).abs() < 1e-4) && xs.iter().any(|x| (x - 10.0).abs() < 1e-4)
        );
        // Names stay unique.
        let mut names: Vec<&str> = doc.entities.iter().map(EntityEntry::name).collect();
        let n = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), n);
        assert_eq!(doc.selection().len(), 6);
        assert!(doc.undo());
        assert_eq!(doc.entity_count(), before);
        let _ = ComponentKind::SnapPoint;
    }
}
