//! UI documents placed in the world and over entities (the UI format's
//! version 2 `placement`), drawn in the scene view while editing where
//! Play shows them: a world panel standing on its entity in perspective,
//! and a follow document (a nameplate, a health bar) over every entity it
//! follows, filled in from that entity's name and attributes.
//!
//! They're previews: nothing here takes clicks. The document open in the
//! UI editor is drawn as it's being edited; the others are read from the
//! scene's `ui/` folder, looked at again when their files change.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use automata_core::AttributeValue;
use glam::Vec3;

use super::Rect;
use crate::canvas::Canvas;
use crate::doc::{Document, EntityEntry};
use crate::uidoc::{self, NodeKind, UiDoc, UiNode, UiPlacement};
use crate::view::Projector;

/// How often the `ui/` folder is looked at for new and changed documents.
const RESCAN: Duration = Duration::from_millis(750);
/// The most pixels a world panel's picture gets per design unit (and the
/// fewest), as the game draws them.
const PANEL_K: (f32, f32) = (0.25, 4.0);
/// The largest picture a world panel is drawn into, per side.
const MAX_PICTURE: f32 = 2048.0;
/// The most entities one follow document is drawn over (a crowd of
/// nameplates is still readable, and drawing stays quick).
const MAX_FOLLOWED: usize = 64;

/// One placed document found in the `ui/` folder.
struct Found {
    path: PathBuf,
    modified: Option<SystemTime>,
    doc: UiDoc,
}

/// The scene view's placed UI documents and what draws them.
#[derive(Default)]
pub struct WorldUi {
    /// The `ui/` folder last looked at, and when.
    scanned: Option<(PathBuf, Instant)>,
    /// Its documents shown in the world or over entities.
    found: Vec<Found>,
    /// What world panels are drawn into before they're put in perspective.
    picture: Option<Canvas>,
    /// Pictures for Image widgets.
    images: super::ui_images::UiImages,
}

impl std::fmt::Debug for WorldUi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorldUi")
            .field("documents", &self.found.len())
            .finish_non_exhaustive()
    }
}

/// Whether a document is shown in the world or over entities.
fn placed(doc: &UiDoc) -> Option<&UiPlacement> {
    doc.placement
        .as_ref()
        .filter(|p| matches!(p.mode.as_str(), "world" | "follow"))
}

impl WorldUi {
    /// The placed documents' paths, as last scanned (tests and the
    /// status line).
    #[must_use]
    pub fn paths(&self) -> Vec<&Path> {
        self.found.iter().map(|f| f.path.as_path()).collect()
    }

    /// Looks at `folder` again when it's another folder or [`RESCAN`] has
    /// passed: reads new and changed documents, forgets removed ones.
    pub fn scan(&mut self, folder: &Path, now: Instant) {
        if let Some((dir, at)) = &self.scanned {
            if dir == folder && now.duration_since(*at) < RESCAN {
                return;
            }
        }
        self.scanned = Some((folder.to_path_buf(), now));
        let mut files = Vec::new();
        list_docs(folder, &mut files, 0);
        files.sort();
        let mut found = Vec::new();
        for path in files {
            if uidoc::shadowed_by(&path).is_some() {
                continue; // the .ui.ron beside it is the one the game uses
            }
            let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            let doc = match self.found.iter().position(|f| f.path == path) {
                Some(i) if self.found[i].modified == modified && modified.is_some() => {
                    Some(self.found.swap_remove(i).doc)
                }
                _ => UiDoc::load(&path).ok(),
            };
            if let Some(doc) = doc.filter(|d| placed(d).is_some()) {
                found.push(Found {
                    path,
                    modified,
                    doc,
                });
            }
        }
        self.found = found;
    }

    /// Draws every placed document of `scene` into `rect` of the scene
    /// view. `live` is the document the UI editor shows, drawn as it is
    /// now instead of as saved (it may have just become placed, too).
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        scene: &Document,
        proj: &Projector,
        rect: Rect,
        live: Option<(&Path, &UiDoc)>,
    ) {
        let base = scene.base_dir();
        self.scan(&base.join("ui"), Instant::now());
        let mut docs: Vec<UiDoc> = self
            .found
            .iter()
            .filter(|f| live.is_none_or(|(path, _)| !same_file(path, &f.path)))
            .map(|f| f.doc.clone())
            .collect();
        if let Some((path, doc)) = live {
            if placed(doc).is_some() && path.starts_with(&base) {
                docs.push(doc.clone());
            }
        }
        if docs.is_empty() {
            return;
        }
        let clip = canvas.set_clip(Some((rect.x, rect.y, rect.w, rect.h)));
        for doc in &docs {
            let Some(p) = placed(doc) else { continue };
            if p.mode == "follow" {
                self.draw_follow(canvas, scene, proj, rect, doc, p, &base);
            } else {
                self.draw_world(canvas, scene, proj, doc, p, &base);
            }
        }
        canvas.restore_clip(clip);
    }

    /// A follow document over each entity it follows, far ones first.
    #[allow(clippy::too_many_arguments)]
    fn draw_follow(
        &mut self,
        canvas: &mut Canvas,
        scene: &Document,
        proj: &Projector,
        rect: Rect,
        doc: &UiDoc,
        p: &UiPlacement,
        base: &Path,
    ) {
        let eye = proj.eye();
        let mut spots = Vec::new();
        for e in followed(scene, p).into_iter().take(MAX_FOLLOWED) {
            let Some(t) = scene.world_transform(e) else {
                continue;
            };
            let at = Vec3::from(t.position) + Vec3::from(p.offset);
            let dist = at.distance(eye);
            if p.reach > 0.0 && dist > p.reach {
                continue;
            }
            if let Some(xy) = proj.project(at) {
                spots.push((dist, e, xy));
            }
        }
        spots.sort_by(|a, b| b.0.total_cmp(&a.0));
        // As a 1280 × 720 design would be on a screen this size.
        let k = ((rect.w / 1280.0).min(rect.h / 720.0) * p.scale).max(0.05);
        let (dw, dh) = doc.design_size;
        for (_, e, (sx, sy)) in spots {
            let bound = bound_to(doc, e);
            let origin = (sx - p.pivot.0 * dw * k, sy - p.pivot.1 * dh * k);
            super::ui_editor::paint_document(
                canvas,
                &bound,
                (dw, dh),
                origin,
                k,
                base,
                &mut self.images,
            );
        }
    }

    /// A world panel on its entity (or at its offset in the world), in
    /// perspective; nothing when it's seen from behind.
    fn draw_world(
        &mut self,
        canvas: &mut Canvas,
        scene: &Document,
        proj: &Projector,
        doc: &UiDoc,
        p: &UiPlacement,
        base: &Path,
    ) {
        let on: Vec<Option<&EntityEntry>> = if p.entity.is_empty() {
            vec![None]
        } else {
            followed(scene, p).into_iter().map(Some).collect()
        };
        for e in on {
            let Some(quad) = panel_quad(scene, proj, doc, p, e) else {
                continue;
            };
            let (dw, dh) = doc.design_size;
            let across = quad[0].distance(quad[1]).max(quad[3].distance(quad[2]));
            let scale = canvas.scale().max(0.1);
            let k = (across / dw.max(1e-6)).clamp(PANEL_K.0, PANEL_K.1) * scale;
            let k = k
                .min(MAX_PICTURE / dw.max(1.0))
                .min(MAX_PICTURE / dh.max(1.0));
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let (pw, ph) = (
                (dw * k).ceil().max(1.0) as u32,
                (dh * k).ceil().max(1.0) as u32,
            );
            let picture = self.picture.get_or_insert_with(|| Canvas::new(pw, ph));
            if picture.size() != (pw, ph) {
                picture.resize(pw, ph);
            }
            picture.set_scale(1.0);
            picture.clear(tiny_skia::Color::TRANSPARENT);
            let bound = match e {
                Some(e) => bound_to(doc, e),
                None => doc.clone(),
            };
            super::ui_editor::paint_document(
                picture,
                &bound,
                (dw, dh),
                (0.0, 0.0),
                k,
                base,
                &mut self.images,
            );
            canvas.draw_warped(&picture.pixmap, quad.map(|v| (v.x, v.y)));
        }
    }
}

/// Where a world panel's corners land on the screen (top-left, top-right,
/// bottom-right, bottom-left), as the game works it out: `None` when it's
/// seen from behind or a corner is behind the camera.
#[must_use]
pub fn panel_quad(
    scene: &Document,
    proj: &Projector,
    doc: &UiDoc,
    p: &UiPlacement,
    entity: Option<&EntityEntry>,
) -> Option<[glam::Vec2; 4]> {
    let (dw, dh) = doc.design_size;
    let width = if p.width > 0.0 { p.width } else { 2.0 };
    let height = width * dh / dw.max(1e-6);
    let mut turn = Vec3::from(p.rotation.map(f32::to_radians));
    let mut centre = Vec3::from(p.offset);
    if let Some(e) = entity {
        let t = scene.world_transform(e)?;
        centre += Vec3::from(t.position);
        turn += Vec3::from(t.rotation_euler);
    }
    let eye = proj.eye();
    let (right, up) = if p.billboard {
        camera_axes(proj)
    } else {
        (rotate_euler(Vec3::X, turn), rotate_euler(Vec3::Y, turn))
    };
    if right.cross(up).dot(eye - centre) <= 0.0 {
        return None; // seen from behind
    }
    let mut quad = [glam::Vec2::ZERO; 4];
    for (i, (sx, sy)) in [(-0.5, 0.5), (0.5, 0.5), (0.5, -0.5), (-0.5, -0.5)]
        .into_iter()
        .enumerate()
    {
        let corner = centre + right * (sx * width) + up * (sy * height);
        let (x, y) = proj.project(corner)?;
        quad[i] = glam::Vec2::new(x, y);
    }
    Some(quad)
}

/// The camera's right and up, as the script API works them out (level:
/// right never tilts).
fn camera_axes(proj: &Projector) -> (Vec3, Vec3) {
    let forward = centre_forward(proj).unwrap_or_else(|| Vec3::new(0.0, -0.3, -1.0).normalize());
    let r = Vec3::new(-forward.z, 0.0, forward.x);
    let right = if r.length_squared() < 1e-12 {
        Vec3::X
    } else {
        r.normalize()
    };
    (right, right.cross(forward))
}

/// Where the camera looks: the ray through the middle of the view.
fn centre_forward(proj: &Projector) -> Option<Vec3> {
    let r = proj.rect();
    let (_, dir) = proj.ray(r.x + r.w / 2.0, r.y + r.h / 2.0);
    (dir.length_squared() > 1e-12).then(|| dir.normalize())
}

/// `v` turned by an XYZ Euler rotation (radians), as transforms use.
fn rotate_euler(v: Vec3, euler: Vec3) -> Vec3 {
    let (mut x, mut y, mut z) = (v.x, v.y, v.z);
    let (s, c) = euler.z.sin_cos();
    (x, y) = (x * c - y * s, x * s + y * c);
    let (s, c) = euler.y.sin_cos();
    (x, z) = (x * c + z * s, -x * s + z * c);
    let (s, c) = euler.x.sin_cos();
    (y, z) = (y * c - z * s, y * s + z * c);
    Vec3::new(x, y, z)
}

/// The entities a placement names: by name (`*` and `?` match any
/// letters) and, when it says one, only those with its attribute.
fn followed<'a>(scene: &'a Document, p: &UiPlacement) -> Vec<&'a EntityEntry> {
    if p.entity.is_empty() && p.attribute.is_empty() {
        return Vec::new();
    }
    scene
        .entities
        .iter()
        .filter(|e| {
            let name = e.data.name.as_deref().unwrap_or("");
            (p.entity.is_empty() || glob(&p.entity, name))
                && (p.attribute.is_empty() || e.data.attributes.contains_key(&p.attribute))
        })
        .collect()
}

/// Shell-style matching: `*` is any letters (or none), `?` any one.
#[must_use]
pub fn glob(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    let (mut pi, mut ti) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((sp, st)) = star {
            pi = sp + 1;
            ti = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

/// `doc` with its bound widgets filled in from `entity`: its name, or an
/// attribute (as the script API does it for the game).
#[must_use]
pub fn bound_to(doc: &UiDoc, entity: &EntityEntry) -> UiDoc {
    let mut out = doc.clone();
    let name = entity.data.name.clone().unwrap_or_default();
    let fill = |node: &mut UiNode| bind_node(node, &name, &entity.data.attributes);
    for node in &mut out.nodes {
        walk_mut(node, &fill);
    }
    for c in &mut out.components {
        walk_mut(&mut c.node, &fill);
    }
    out
}

fn walk_mut(node: &mut UiNode, f: &dyn Fn(&mut UiNode)) {
    f(node);
    for c in &mut node.children {
        walk_mut(c, f);
    }
}

fn bind_node(
    node: &mut UiNode,
    name: &str,
    attributes: &std::collections::BTreeMap<String, AttributeValue>,
) {
    if node.bind.is_empty() {
        return;
    }
    let value = if node.bind == "name" {
        AttributeValue::Text(name.to_string())
    } else {
        match attributes.get(&node.bind) {
            Some(v) => v.clone(),
            None => return,
        }
    };
    let number = match &value {
        AttributeValue::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        #[allow(clippy::cast_precision_loss)]
        AttributeValue::Int(i) => Some(*i as f32),
        #[allow(clippy::cast_possible_truncation)]
        AttributeValue::Float(f) => Some(*f as f32),
        AttributeValue::Text(t) => t.trim().parse::<f32>().ok(),
        _ => None,
    };
    match node.kind {
        NodeKind::Label | NodeKind::Button => node.text = attribute_text(&value),
        NodeKind::Progress | NodeKind::Slider | NodeKind::Custom => {
            if let Some(n) = number.filter(|n| n.is_finite()) {
                node.value = n;
            }
        }
        NodeKind::Toggle => {
            let on = match &value {
                AttributeValue::Text(t) => !t.is_empty(),
                _ => number.is_some_and(|n| n != 0.0),
            };
            node.value = if on { 1.0 } else { 0.0 };
        }
        NodeKind::Image => {
            if let AttributeValue::Text(t) = &value {
                node.text.clone_from(t);
            }
        }
        _ => {}
    }
}

/// An attribute as a label shows it (Python's `str`: whole floats without
/// `.0`, `True` / `False`).
fn attribute_text(value: &AttributeValue) -> String {
    match value {
        AttributeValue::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        AttributeValue::Int(i) => i.to_string(),
        AttributeValue::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => {
            #[allow(clippy::cast_possible_truncation)]
            let whole = *f as i64;
            whole.to_string()
        }
        AttributeValue::Float(f) => f.to_string(),
        AttributeValue::Text(t) => t.clone(),
        AttributeValue::Vec3(v) => format!("({}, {}, {})", v[0], v[1], v[2]),
        AttributeValue::Color(c) => format!("({}, {}, {}, {})", c[0], c[1], c[2], c[3]),
        #[allow(unreachable_patterns)]
        other => format!("{other:?}"),
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || match (a.canonicalize(), b.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
}

/// The UI documents under `dir` (and its folders, a few deep).
fn list_docs(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth < 4 {
                list_docs(&path, out, depth + 1);
            }
        } else if uidoc::is_ui_doc_path(&path) {
            out.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_like_the_script_api() {
        assert!(glob("Lantern*", "Lantern North"));
        assert!(glob("*", ""));
        assert!(glob("Foe?", "FoeA"));
        assert!(!glob("Foe?", "FoeAB"));
        assert!(glob("*Sign", "Gate Sign"));
        assert!(!glob("Gate", "Gate Sign"));
        assert!(glob("G*e S*n", "Gate Sign"));
    }

    #[test]
    fn euler_turns_match_the_script_api() {
        let half = std::f32::consts::FRAC_PI_2;
        let v = rotate_euler(Vec3::X, Vec3::new(0.0, half, 0.0));
        assert!(v.distance(Vec3::new(0.0, 0.0, -1.0)) < 1e-5, "{v}");
        let v = rotate_euler(Vec3::Y, Vec3::new(half, 0.0, 0.0));
        assert!(v.distance(Vec3::new(0.0, 0.0, 1.0)) < 1e-5, "{v}");
    }

    #[test]
    fn bound_widgets_show_the_entity() {
        let doc = UiDoc::parse_as(
            r#"{"format": "automata-ui", "version": 2, "nodes": [
                {"kind": "Label", "name": "who", "bind": "name"},
                {"kind": "Progress", "name": "hp", "bind": "flame"},
                {"kind": "Label", "name": "n", "bind": "count"},
                {"kind": "Toggle", "name": "on", "bind": "lit"},
                {"kind": "Label", "name": "free", "text": "as is", "bind": "nothing"}
            ]}"#,
            uidoc::DocFormat::Json,
        )
        .unwrap();
        let mut data = automata_core::EntityData {
            name: Some("Lantern West".into()),
            ..Default::default()
        };
        data.attributes
            .insert("flame".into(), AttributeValue::Float(0.35));
        data.attributes
            .insert("count".into(), AttributeValue::Float(3.0));
        data.attributes
            .insert("lit".into(), AttributeValue::Bool(true));
        let e = EntityEntry { id: 7, data };
        let out = bound_to(&doc, &e);
        assert_eq!(out.nodes[0].text, "Lantern West");
        assert!((out.nodes[1].value - 0.35).abs() < 1e-6);
        assert_eq!(out.nodes[2].text, "3");
        assert!((out.nodes[3].value - 1.0).abs() < 1e-6);
        assert_eq!(
            out.nodes[4].text, "as is",
            "a missing attribute keeps the text"
        );
    }
}
