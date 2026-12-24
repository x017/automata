//! Answers the editor link's calls (see [`crate::editor_link`]) against the
//! running editor: reads come from the document on screen (Play's copy
//! while the game plays), and changes go through the editor's own
//! [`Intent`]s, so each is one normal undo step and shows up at once.

use automata_assets::json::Json;

use super::EditorApp;
use crate::editor_link::{self as link, Call, LinkError};
use crate::ui::{Intent, LogLevel, PlayState};

type Answer = Result<Json, LinkError>;

/// The link methods that change the scene: an Assistant turn notes the
/// total of these when it ends ("3 edits — Ctrl+Z"). Undo/redo, saves
/// and everything that only reads don't count.
const LINK_EDITS: [&str; 11] = [
    "entity.edit",
    "entity.create",
    "entity.duplicate",
    "entity.delete",
    "component.add",
    "component.remove",
    "tiles.paint",
    "tiles.move",
    "terrain.sculpt",
    "prefab.instantiate",
    "prefab.make",
];

/// The largest picture `view.picture` renders, per side.
const MAX_PICTURE: u32 = 4096;

impl EditorApp {
    /// Runs the link as Settings say, and answers what tools sent. Called
    /// every frame and while the window is in the background.
    pub(super) fn serve_link(&mut self) {
        let prefs = &mut self.ui.prefs;
        if prefs.ai_link && prefs.ai_link_token.is_empty() {
            prefs.ai_link_token = automata_net::new_token();
            self.ui.prefs_dirty = true;
        }
        let (on, port) = (self.ui.prefs.ai_link, self.ui.prefs.ai_link_port);
        let token = self.ui.prefs.ai_link_token.clone();
        if let Some((warn, line)) = self.link.configure(on, port, &token) {
            self.ui.log(level(warn), line);
        }
        self.link.set_scene(self.doc.path.as_deref());
        let polled = self.link.poll();
        for (warn, line) in polled.notes {
            self.ui.log(level(warn), line);
        }
        for call in polled.calls {
            let answer = self.link_call(&call);
            if answer.is_ok() && LINK_EDITS.contains(&call.method.as_str()) {
                self.ui.assistant_link_edit();
            }
            self.link.reply(&call, answer.as_ref());
        }
        self.ui.ai_link = self.link.state();
    }

    /// Answers one call.
    pub(super) fn link_call(&mut self, call: &Call) -> Answer {
        match call.method.as_str() {
            "hello" => Ok(self.link_hello()),
            "scene.tree" => Ok(link::scene_tree(self.shown_doc(), self.play.is_some())),
            "scene.select" => self.link_select(call),
            "scene.save" => self.link_save(call),
            "scene.open" => self.link_open(call),
            "scene.kinds" => Ok(link::scene_kinds()),
            "entity.inspect" => {
                let doc = self.shown_doc();
                link::inspect(doc, link::entity_ref(doc, call, "id")?)
            }
            "terrain.sculpt" => {
                if self.ui.play != PlayState::Editing {
                    return Err(LinkError::read_only());
                }
                link::terrain_sculpt(&mut self.doc, call)
            }
            "prefab.instantiate" => {
                if self.ui.play != PlayState::Editing {
                    return Err(LinkError::read_only());
                }
                let path = self.project_path(call, "path", "prefab")?;
                let made = link::instantiate_prefab(&mut self.doc, &path, call)?;
                self.ui
                    .log(LogLevel::Info, format!("Instantiated {}", path.display()));
                Ok(made)
            }
            "prefab.make" => {
                if self.ui.play != PlayState::Editing {
                    return Err(LinkError::read_only());
                }
                let id = self.existing(call)?;
                let path = self.project_path(call, "path", "prefab")?;
                let made = link::make_prefab(&mut self.doc, id, &path)?;
                self.ui.files_changed(Some(&path));
                self.ui
                    .log(LogLevel::Info, format!("Saved prefab {}", path.display()));
                Ok(made)
            }
            "entity.edit" => self.link_edit(call),
            "entity.create" => self.link_create(call),
            "entity.duplicate" => {
                let id = self.existing(call)?;
                self.link_apply(Intent::Duplicate(id))?;
                let new_id = self.doc.selected.filter(|&n| n != id);
                new_id
                    .map(|n| Json::obj([("id", id_json(n))]))
                    .ok_or_else(|| LinkError::failed("it couldn't be duplicated"))
            }
            "entity.delete" => {
                let id = self.existing(call)?;
                self.link_apply(Intent::Delete(id))?;
                Ok(Json::obj([(
                    "deleted",
                    Json::Bool(self.doc.index_of(id).is_none()),
                )]))
            }
            "component.add" | "component.remove" => self.link_component(call),
            "tiles.paint" | "tiles.move" => self.link_tiles(call),
            "edit.undo" | "edit.redo" => {
                let undo = call.method == "edit.undo";
                let able = if undo {
                    self.doc.can_undo()
                } else {
                    self.doc.can_redo()
                };
                if able {
                    self.link_apply(if undo { Intent::Undo } else { Intent::Redo })?;
                }
                let key = if undo { "undone" } else { "redone" };
                Ok(Json::obj([(key, Json::Bool(able))]))
            }
            "play.start" => {
                if self.ui.play == PlayState::Editing {
                    self.apply(Intent::Play);
                }
                Ok(self.play_state())
            }
            "play.pause" => {
                if self.ui.play != PlayState::Editing {
                    self.apply(Intent::Pause);
                }
                Ok(self.play_state())
            }
            "play.stop" => {
                if self.ui.play != PlayState::Editing {
                    self.apply(Intent::Stop);
                }
                Ok(self.play_state())
            }
            "play.state" => Ok(self.play_state()),
            "console.read" => Ok(self.link_console(call)),
            "view.picture" => self.link_picture(call),
            "view.camera" => self.link_camera(call),
            other => Err(LinkError::new(
                LinkError::UNKNOWN_METHOD,
                format!("there's no method \"{other}\"; hello lists them"),
            )),
        }
    }

    /// The document on screen: Play's copy while the game plays.
    fn shown_doc(&self) -> &crate::doc::Document {
        self.play.as_ref().map_or(&self.doc, |p| &p.doc)
    }

    fn link_hello(&self) -> Json {
        let scene = self
            .doc
            .path
            .as_ref()
            .map_or(Json::Null, |p| Json::str(p.display().to_string()));
        Json::obj([
            ("name", Json::str("oberon")),
            ("version", Json::str(env!("CARGO_PKG_VERSION"))),
            ("protocol", Json::Int(link::PROTOCOL.into())),
            ("methods", link::methods_json()),
            ("scene", scene),
            ("project", Json::str(self.link_root().display().to_string())),
            ("playing", Json::Bool(self.play.is_some())),
        ])
    }

    fn play_state(&self) -> Json {
        let state = match self.ui.play {
            PlayState::Editing => "editing",
            PlayState::Playing => "playing",
            PlayState::Paused => "paused",
        };
        Json::obj([("state", Json::str(state))])
    }

    /// Applies an edit as the editor would, refusing while the game plays.
    /// Link edits change only the entities they name: they don't fan out
    /// over the selection or record animation keys.
    fn link_apply(&mut self, intent: Intent) -> Result<(), LinkError> {
        if intent.edits_document() && self.ui.play != PlayState::Editing {
            return Err(LinkError::read_only());
        }
        self.apply_edit(intent);
        Ok(())
    }

    /// The entity the call's `"id"` names (an id, or a name), if it exists.
    fn existing(&self, call: &Call) -> Result<u64, LinkError> {
        link::entity_ref(&self.doc, call, "id")
    }

    /// A path parameter for a file with extension `ext` inside the project:
    /// relative to the project folder, without `..`.
    fn project_path(
        &self,
        call: &Call,
        key: &str,
        ext: &str,
    ) -> Result<std::path::PathBuf, LinkError> {
        let rel = call
            .get(key)
            .and_then(Json::as_str)
            .ok_or_else(|| LinkError::params(format!("needs \"{key}\" (a path in the project)")))?;
        let path = std::path::Path::new(rel);
        let inside = path.is_relative()
            && path
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)));
        if !inside || path.extension().is_none_or(|e| e != ext) {
            return Err(LinkError::params(format!(
                "\"{key}\" must be a .{ext} file inside the project, relative to it (like \"folder/name.{ext}\")"
            )));
        }
        Ok(self.link_root().join(path))
    }

    /// The folder link paths are relative to: the project holding the
    /// scene (the nearest folder up with a pyproject.toml, .venv or
    /// build.ron), else the scene's folder.
    fn link_root(&self) -> std::path::PathBuf {
        crate::pyenv::project_root(&self.ui.project_root)
            .unwrap_or_else(|| self.ui.project_root.clone())
    }

    /// `scene.open`: opens another scene of the project, refusing while
    /// the open one has unsaved changes (unless `discard`) or plays.
    fn link_open(&mut self, call: &Call) -> Answer {
        if self.play.is_some() {
            return Err(LinkError::read_only());
        }
        let path = self.project_path(call, "path", "ron")?;
        if !path.is_file() {
            return Err(LinkError::params(format!(
                "there's no scene at {}",
                path.display()
            )));
        }
        let discard = call.get("discard").and_then(Json::as_bool) == Some(true);
        if self.doc.dirty() && !discard {
            return Err(LinkError::failed(
                "the open scene has unsaved changes: scene.save them first, or pass \"discard\": true",
            ));
        }
        crate::doc::Document::load(&path).map_err(LinkError::failed)?;
        self.open_scene(&path);
        Ok(Json::obj([
            ("scene", Json::str(path.display().to_string())),
            (
                "entities",
                Json::Int(i64::try_from(self.doc.entities.len()).unwrap_or(0)),
            ),
        ]))
    }

    fn link_select(&mut self, call: &Call) -> Answer {
        let ids: Vec<u64> = if let Some(list) = call.get("ids") {
            let list = list.as_arr().ok_or_else(|| {
                LinkError::params("\"ids\" must be a list of entity ids or names")
            })?;
            let doc = self.shown_doc();
            list.iter()
                .map(|v| match v.as_str() {
                    Some(name) => crate::editor_link::entity_named(doc, name),
                    None => v
                        .as_i64()
                        .and_then(|i| u64::try_from(i).ok())
                        .ok_or_else(|| {
                            LinkError::params("\"ids\" must be entity ids (whole numbers) or names")
                        }),
                })
                .collect::<Result<_, _>>()?
        } else if let Some(name) = call.get("id").and_then(Json::as_str) {
            vec![crate::editor_link::entity_named(self.shown_doc(), name)?]
        } else if call.get("id").is_some_and(|v| !matches!(v, Json::Null)) {
            vec![call.id("id")?]
        } else {
            Vec::new() // {"id": null} or nothing: clear
        };
        let doc = self.shown_doc();
        if let Some(&missing) = ids.iter().find(|&&id| doc.index_of(id).is_none()) {
            return Err(LinkError::no_entity(missing));
        }
        let intent = match ids.as_slice() {
            [] => Intent::Select(None),
            [one] => Intent::Select(Some(*one)),
            _ => Intent::SelectMany(ids),
        };
        match &mut self.play {
            // Selection works in Play too (on Play's copy).
            Some(session) => match intent {
                Intent::Select(id) => session.doc.select(id),
                Intent::SelectMany(ids) => session.doc.select_many(&ids),
                _ => {}
            },
            None => self.apply(intent),
        }
        let selected = self.shown_doc().selection();
        Ok(Json::obj([(
            "selected",
            Json::Arr(selected.into_iter().map(id_json).collect()),
        )]))
    }

    fn link_save(&mut self, call: &Call) -> Answer {
        if self.play.is_some() {
            return Err(LinkError::read_only());
        }
        match call.get("path") {
            Some(_) => {
                let full = self.project_path(call, "path", "ron")?;
                if let Some(dir) = full.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| LinkError::failed(e.to_string()))?;
                }
                self.apply(Intent::SaveAs(full));
            }
            None if self.doc.path.is_none() => {
                return Err(LinkError::params(
                    "the scene has never been saved; give a \"path\" (relative to the project)",
                ))
            }
            None => self.apply(Intent::Save),
        }
        if self.doc.dirty() {
            return Err(LinkError::failed("saving failed (console.read says why)"));
        }
        let path = self.doc.path.as_ref().map(|p| p.display().to_string());
        Ok(Json::obj([("path", path.map_or(Json::Null, Json::str))]))
    }

    fn link_edit(&mut self, call: &Call) -> Answer {
        let id = self.existing(call)?;
        let set = call
            .get("set")
            .ok_or_else(|| LinkError::params("needs \"set\": the fields to change"))?;
        let data = link::patched(&self.doc, id, set)?;
        self.link_apply(Intent::SetEntity {
            id,
            data: Box::new(data),
        })?;
        link::inspect(&self.doc, id)
    }

    fn link_create(&mut self, call: &Call) -> Answer {
        if self.ui.play != PlayState::Editing {
            return Err(LinkError::read_only());
        }
        let name = match call.get("name") {
            Some(v) => Some(
                v.as_str()
                    .filter(|n| !n.is_empty() && !n.contains(':'))
                    .ok_or_else(|| {
                        LinkError::params("\"name\" must be a non-empty string without ':'")
                    })?
                    .to_string(),
            ),
            None => None,
        };
        let position = match call.get("position") {
            Some(v) => Some(
                v.as_floats::<3>()
                    .ok_or_else(|| LinkError::params("\"position\" must be [x, y, z]"))?,
            ),
            None => None,
        };
        // Everything below is one undo step.
        self.doc.begin_batch();
        let created = if let Some(data) = call.get("data") {
            match link::entity_from(data) {
                // Exactly where the data says (a paste would nudge it).
                Ok(data) => self.doc.paste_entities(&[data], [0.0; 3]).pop(),
                Err(e) => {
                    self.doc.end_batch();
                    return Err(e);
                }
            }
        } else {
            let kind = call
                .get("kind")
                .and_then(Json::as_str)
                .ok_or_else(|| {
                    LinkError::params("needs \"kind\" (like \"Cube\") or \"data\" (an entity)")
                })
                .and_then(link::create_kind);
            match kind {
                Ok(kind) => {
                    self.apply_edit(Intent::Create(kind));
                    self.doc.selected
                }
                Err(e) => {
                    self.doc.end_batch();
                    return Err(e);
                }
            }
        };
        let Some(id) = created else {
            self.doc.end_batch();
            return Err(LinkError::failed("nothing was created"));
        };
        if let Some(name) = name {
            self.apply_edit(Intent::Rename { id, name });
        }
        if let Some(position) = position {
            self.doc.modify(id, false, |d| {
                d.transform.get_or_insert_with(Default::default).position = position;
            });
        }
        self.doc.end_batch();
        let name = self
            .doc
            .index_of(id)
            .map(|i| self.doc.entities[i].name().to_string());
        Ok(Json::obj([
            ("id", id_json(id)),
            ("name", name.map_or(Json::Null, Json::str)),
        ]))
    }

    fn link_component(&mut self, call: &Call) -> Answer {
        let id = self.existing(call)?;
        let name = call
            .get("component")
            .and_then(Json::as_str)
            .ok_or_else(|| LinkError::params("needs \"component\" (like \"Rigid Body\")"))?;
        let kind = link::component_kind(name)?;
        let i = self
            .doc
            .index_of(id)
            .ok_or_else(|| LinkError::no_entity(id))?;
        let has = kind.present_in(&self.doc.entities[i].data);
        if call.method == "component.add" {
            if has {
                return Err(LinkError::failed(format!(
                    "it already has {}",
                    kind.label()
                )));
            }
            self.link_apply(Intent::AddComponent(id, kind))?;
        } else {
            if !has {
                return Err(LinkError::failed(format!("it has no {}", kind.label())));
            }
            self.link_apply(Intent::RemoveComponent(id, kind))?;
        }
        let i = self
            .doc
            .index_of(id)
            .ok_or_else(|| LinkError::no_entity(id))?;
        let data = &self.doc.entities[i].data;
        if kind.present_in(data) != (call.method == "component.add") {
            return Err(LinkError::failed(format!(
                "{} can't be {} here",
                kind.label(),
                if has { "removed" } else { "added" }
            )));
        }
        Ok(Json::obj([
            ("id", id_json(id)),
            (
                "components",
                Json::Arr(link::components(data).into_iter().map(Json::str).collect()),
            ),
        ]))
    }

    fn link_tiles(&mut self, call: &Call) -> Answer {
        let id = self.existing(call)?;
        let i = self
            .doc
            .index_of(id)
            .ok_or_else(|| LinkError::no_entity(id))?;
        if self.doc.entities[i].data.tilemap.is_none() {
            return Err(LinkError::params(format!(
                "entity {id} has no Tilemap (create one with entity.create {{\"kind\": \"Tilemap\"}})"
            )));
        }
        let edit = link::tile_edit(call)?;
        let before = self.doc.change_counter();
        self.link_apply(Intent::EditTiles {
            id,
            edit,
            gesture: false,
        })?;
        Ok(Json::obj([(
            "changed",
            Json::Bool(self.doc.change_counter() != before),
        )]))
    }

    fn link_console(&self, call: &Call) -> Json {
        let since = call.get("since").and_then(Json::as_i64).unwrap_or(0);
        let limit = call
            .get("limit")
            .and_then(Json::as_i64)
            .map_or(200, |l| usize::try_from(l.clamp(1, 500)).unwrap_or(200));
        let (lines, next) = self
            .ui
            .console_since(u64::try_from(since).unwrap_or(0), limit);
        let lines = lines
            .into_iter()
            .map(|(n, line)| {
                let level = match line.level {
                    LogLevel::Info => "info",
                    LogLevel::Warn => "warn",
                    LogLevel::Error => "error",
                };
                Json::obj([
                    ("n", Json::Int(i64::try_from(n).unwrap_or(i64::MAX))),
                    ("level", Json::str(level)),
                    ("text", Json::str(line.text.clone())),
                ])
            })
            .collect();
        Json::obj([
            ("lines", Json::Arr(lines)),
            ("next", Json::Int(i64::try_from(next).unwrap_or(i64::MAX))),
        ])
    }

    /// The scene view's size in physical pixels (960×540 before the first
    /// frame).
    fn view_size(&self) -> (u32, u32) {
        self.canvas.as_ref().map_or((960, 540), |canvas| {
            let (lw, lh) = canvas.logical_size();
            let view = self.ui.layout(lw, lh).viewport;
            let s = canvas.scale();
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let size = (
                (view.w * s).round().max(1.0) as u32,
                (view.h * s).round().max(1.0) as u32,
            );
            size
        })
    }

    fn link_picture(&mut self, call: &Call) -> Answer {
        let side = |key: &str, default: u32| -> Result<u32, LinkError> {
            match call.get(key) {
                None => Ok(default),
                Some(v) => v
                    .as_i64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| (16..=MAX_PICTURE).contains(n))
                    .ok_or_else(|| {
                        LinkError::params(format!("\"{key}\" must be 16 to {MAX_PICTURE} pixels"))
                    }),
            }
        };
        let (vw, vh) = self.view_size();
        let width = side("width", vw.clamp(16, MAX_PICTURE))?;
        let height = side("height", vh.clamp(16, MAX_PICTURE))?;
        let cam = self.ui.camera;
        let (pixels, w, h) = match &mut self.play {
            Some(session) => {
                self.viewport
                    .render_play(self.renderer.as_mut(), session, cam, width, height)
            }
            None => self
                .viewport
                .render(self.renderer.as_mut(), &self.doc, cam, width, height),
        };
        let png = link::png(pixels, w, h)?;
        Ok(Json::obj([
            ("width", Json::Int(w.into())),
            ("height", Json::Int(h.into())),
            ("format", Json::str("png")),
            (
                "renderer",
                Json::str(if self.renderer.is_some() {
                    "gpu"
                } else {
                    "wireframe"
                }),
            ),
            ("data", Json::str(automata_net::base64(&png))),
        ]))
    }

    fn link_camera(&mut self, call: &Call) -> Answer {
        let mut cam = self.ui.camera;
        let number = |key: &str| -> Result<Option<f32>, LinkError> {
            call.get(key)
                .map(|v| {
                    #[allow(clippy::cast_possible_truncation)]
                    v.as_f64()
                        .map(|f| f as f32)
                        .filter(|f| f.is_finite())
                        .ok_or_else(|| LinkError::params(format!("\"{key}\" must be a number")))
                })
                .transpose()
        };
        if let Some(yaw) = number("yaw")? {
            cam.yaw = yaw.to_radians();
        }
        if let Some(pitch) = number("pitch")? {
            cam.pitch = pitch.clamp(-89.0, 89.0).to_radians();
        }
        if let Some(distance) = number("distance")? {
            cam.distance = distance.clamp(0.05, 100_000.0);
        }
        if let Some(target) = call.get("target") {
            cam.target = target
                .as_floats::<3>()
                .ok_or_else(|| LinkError::params("\"target\" must be [x, y, z]"))?;
        }
        if let Some(two_d) = call.get("two_d") {
            cam.two_d = two_d
                .as_bool()
                .ok_or_else(|| LinkError::params("\"two_d\" must be true or false"))?;
        }
        if call.get("focus").is_some() {
            let doc = self.shown_doc();
            let id = link::entity_ref(doc, call, "focus")?;
            let e = doc
                .index_of(id)
                .map(|i| &doc.entities[i])
                .ok_or_else(|| LinkError::no_entity(id))?;
            if let Some(t) = doc.world_transform(e) {
                cam.target = t.position;
            }
        }
        self.ui.camera = cam;
        Ok(Json::obj([
            ("yaw", Json::Float(f64::from(cam.yaw.to_degrees()))),
            ("pitch", Json::Float(f64::from(cam.pitch.to_degrees()))),
            ("distance", Json::Float(f64::from(cam.distance))),
            ("target", Json::floats(&cam.target)),
            ("two_d", Json::Bool(cam.two_d)),
            ("fov", Json::Float(f64::from(cam.fov))),
        ]))
    }
}

fn level(warn: bool) -> LogLevel {
    if warn {
        LogLevel::Warn
    } else {
        LogLevel::Info
    }
}

fn id_json(id: u64) -> Json {
    Json::Int(i64::try_from(id).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor_link::EditorLink;

    fn app() -> EditorApp {
        let mut app = EditorApp::new(None).unwrap();
        app.link = EditorLink::new(None); // no link.json in the user's config
        app
    }

    fn ask(app: &mut EditorApp, method: &str, params: &str) -> Answer {
        let call = Call {
            conn: 1,
            id: Some(Json::Int(1)),
            method: method.into(),
            params: Json::parse(params).unwrap(),
        };
        app.link_call(&call)
    }

    fn ok(app: &mut EditorApp, method: &str, params: &str) -> Json {
        ask(app, method, params).unwrap_or_else(|e| panic!("{method}: {}", e.message))
    }

    #[test]
    fn only_forward_edits_count_towards_the_note() {
        assert!(LINK_EDITS.contains(&"entity.edit"));
        assert!(LINK_EDITS.contains(&"prefab.make"));
        assert!(!LINK_EDITS.contains(&"edit.undo"));
        assert!(!LINK_EDITS.contains(&"scene.save"));
        assert!(!LINK_EDITS.contains(&"entity.inspect"));
    }

    fn int(j: &Json, key: &str) -> i64 {
        j.get(key).and_then(Json::as_i64).unwrap()
    }

    #[test]
    fn a_tool_selects_by_name_and_opens_scenes() {
        let dir = std::env::temp_dir().join(format!("oberon-link-open-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("levels")).unwrap();
        std::fs::write(dir.join("pyproject.toml"), "[project]\nname = \"g\"\n").unwrap();
        crate::doc::Document::starter()
            .save(Some(&dir.join("level.ron")))
            .unwrap();
        crate::doc::Document::new()
            .save(Some(&dir.join("levels/two.ron")))
            .unwrap();
        let mut app = EditorApp::new(Some(&dir.join("level.ron"))).unwrap();
        app.link = EditorLink::new(None);
        let hello = ok(&mut app, "hello", "{}");
        let project = hello
            .get("project")
            .and_then(Json::as_str)
            .unwrap()
            .to_string();
        assert_eq!(
            std::fs::canonicalize(project).unwrap(),
            std::fs::canonicalize(&dir).unwrap()
        );

        // Names wherever an id goes, scene.select's list too.
        let crate_id = int(
            &ok(
                &mut app,
                "entity.create",
                r#"{"kind": "cube", "name": "Crate"}"#,
            ),
            "id",
        );
        let picked = ok(&mut app, "scene.select", r#"{"ids": ["Crate"]}"#);
        assert_eq!(
            picked.get("selected").unwrap().dump(),
            format!("[{crate_id}]")
        );
        ok(&mut app, "scene.select", r#"{"id": null}"#);
        assert_eq!(app.doc.selection(), Vec::<u64>::new());
        ok(&mut app, "scene.select", r#"{"id": "Crate"}"#);
        assert_eq!(app.doc.selection(), vec![u64::try_from(crate_id).unwrap()]);
        let missing = ask(&mut app, "scene.select", r#"{"ids": ["Crate", "Nope"]}"#).unwrap_err();
        assert_eq!(missing.code, LinkError::NOT_FOUND);

        // Not over unsaved changes, unless told to; never outside the project.
        let refused = ask(&mut app, "scene.open", r#"{"path": "levels/two.ron"}"#).unwrap_err();
        assert!(refused.message.contains("unsaved"), "{}", refused.message);
        let outside = ask(
            &mut app,
            "scene.open",
            r#"{"path": "../x.ron", "discard": true}"#,
        );
        assert!(outside.is_err());
        let gone = ask(
            &mut app,
            "scene.open",
            r#"{"path": "levels/nope.ron", "discard": true}"#,
        );
        assert_eq!(gone.unwrap_err().code, LinkError::INVALID_PARAMS);
        let opened = ok(
            &mut app,
            "scene.open",
            r#"{"path": "levels/two.ron", "discard": true}"#,
        );
        assert!(opened
            .get("scene")
            .and_then(Json::as_str)
            .unwrap()
            .ends_with("two.ron"));
        assert_eq!(
            app.doc.path.as_deref(),
            Some(dir.join("levels/two.ron").as_path())
        );
        // Paths stay relative to the project, not the new scene's folder.
        ok(&mut app, "scene.open", r#"{"path": "level.ron"}"#);
        assert!(app.doc.entities.iter().all(|e| e.name() != "Crate"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_tool_builds_and_changes_a_scene_with_undo() {
        let mut app = app();
        let hello = ok(&mut app, "hello", "{}");
        assert_eq!(int(&hello, "protocol"), 1);
        let count = app.doc.entities.len();
        let cube = ok(
            &mut app,
            "entity.create",
            r#"{"kind": "cube", "name": "Crate", "position": [1, 2, 3]}"#,
        );
        let id = int(&cube, "id");
        assert_eq!(cube.get("name").unwrap().as_str(), Some("Crate"));
        assert_eq!(app.doc.entities.len(), count + 1);
        // Created, named and placed in one undo step.
        ok(&mut app, "edit.undo", "{}");
        assert_eq!(app.doc.entities.len(), count);
        ok(&mut app, "edit.redo", "{}");
        let seen = ok(&mut app, "entity.inspect", &format!(r#"{{"id": {id}}}"#));
        assert_eq!(
            seen.get("data")
                .unwrap()
                .get("transform")
                .unwrap()
                .get("position")
                .unwrap()
                .dump(),
            "[1.0,2.0,3.0]"
        );

        let edited = ok(
            &mut app,
            "entity.edit",
            &format!(
                r#"{{"id": {id}, "set": {{"transform": {{"scale": [2, 2, 2]}}, "hidden": true}}}}"#
            ),
        );
        let data = edited.get("data").unwrap();
        assert_eq!(data.get("hidden"), Some(&Json::Bool(true)));
        let i = app.doc.index_of(u64::try_from(id).unwrap()).unwrap();
        assert_eq!(app.doc.entities[i].data.transform.unwrap().scale, [2.0; 3]);
        ok(&mut app, "edit.undo", "{}");
        assert_eq!(app.doc.entities[i].data.transform.unwrap().scale, [1.0; 3]);

        let bad = ask(
            &mut app,
            "entity.edit",
            &format!(r#"{{"id": {id}, "set": {{"transform": {{"scale": "big"}}}}}}"#),
        )
        .unwrap_err();
        assert_eq!(bad.code, LinkError::INVALID_PARAMS);
        assert!(
            bad.message.starts_with("transform.scale"),
            "{}",
            bad.message
        );

        let added = ok(
            &mut app,
            "component.add",
            &format!(r#"{{"id": {id}, "component": "Rigid Body"}}"#),
        );
        assert!(added
            .get("components")
            .unwrap()
            .dump()
            .contains("Rigidbody"));
        assert!(ask(
            &mut app,
            "component.add",
            &format!(r#"{{"id": {id}, "component": "rigid_body"}}"#)
        )
        .is_err());
        ok(
            &mut app,
            "component.remove",
            &format!(r#"{{"id": {id}, "component": "RigidBody"}}"#),
        );

        let copy = int(
            &ok(&mut app, "entity.duplicate", &format!(r#"{{"id": {id}}}"#)),
            "id",
        );
        assert_ne!(copy, id);
        let selected = ok(
            &mut app,
            "scene.select",
            &format!(r#"{{"ids": [{id}, {copy}]}}"#),
        );
        assert_eq!(selected.get("selected").unwrap().as_arr().unwrap().len(), 2);
        // Deleting one doesn't fan out over the selection.
        let gone = ok(&mut app, "entity.delete", &format!(r#"{{"id": {copy}}}"#));
        assert_eq!(gone.get("deleted"), Some(&Json::Bool(true)));
        assert!(app.doc.index_of(u64::try_from(id).unwrap()).is_some());

        let tree = ok(&mut app, "scene.tree", "{}");
        let names: Vec<String> = tree
            .get("entities")
            .unwrap()
            .as_arr()
            .unwrap()
            .iter()
            .map(|e| e.get("name").unwrap().as_str().unwrap().to_string())
            .collect();
        assert!(names.contains(&"Crate".to_string()), "{names:?}");

        let made = ok(
            &mut app,
            "entity.create",
            r#"{"data": {"name": "Raw", "transform": {"position": [0, 5, 0], "rotation_euler": [0, 0, 0], "scale": [1, 1, 1]}}}"#,
        );
        assert_eq!(made.get("name").unwrap().as_str(), Some("Raw"));
        assert_eq!(
            ask(&mut app, "entity.inspect", r#"{"id": 99999}"#)
                .unwrap_err()
                .code,
            LinkError::NOT_FOUND
        );
        assert_eq!(
            ask(&mut app, "nope", "{}").unwrap_err().code,
            LinkError::UNKNOWN_METHOD
        );
        assert!(ask(&mut app, "entity.create", r#"{"kind": "Dragon"}"#)
            .unwrap_err()
            .message
            .contains("Cube"));
    }

    #[test]
    fn tiles_paint_and_undo() {
        let mut app = app();
        let map = int(
            &ok(&mut app, "entity.create", r#"{"kind": "Tilemap"}"#),
            "id",
        );
        let painted = ok(
            &mut app,
            "tiles.paint",
            &format!(r#"{{"id": {map}, "value": 2, "from": [0, 1], "to": [3, 1]}}"#),
        );
        assert_eq!(painted.get("changed"), Some(&Json::Bool(true)));
        let i = app.doc.index_of(u64::try_from(map).unwrap()).unwrap();
        let tilemap = app.doc.entities[i].data.tilemap.clone().unwrap();
        assert_eq!(tilemap.get(2, 1), 2);
        ok(&mut app, "edit.undo", "{}");
        assert_eq!(
            app.doc.entities[i].data.tilemap.as_ref().unwrap().get(2, 1),
            0
        );
        let cube = int(&ok(&mut app, "entity.create", r#"{"kind": "Cube"}"#), "id");
        assert!(ask(
            &mut app,
            "tiles.paint",
            &format!(r#"{{"id": {cube}, "value": 1, "cells": [[0, 0]]}}"#)
        )
        .unwrap_err()
        .message
        .contains("no Tilemap"));
    }

    #[test]
    fn console_pictures_and_the_camera() {
        let mut app = app();
        app.ui.log(LogLevel::Warn, "first");
        app.ui.log(LogLevel::Info, "second");
        let all = ok(&mut app, "console.read", "{}");
        let lines = all.get("lines").unwrap().as_arr().unwrap();
        assert!(lines.len() >= 2);
        let next = int(&all, "next");
        app.ui.log(LogLevel::Error, "third");
        let more = ok(&mut app, "console.read", &format!(r#"{{"since": {next}}}"#));
        let lines = more.get("lines").unwrap().as_arr().unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].get("text").unwrap().as_str(), Some("third"));
        assert_eq!(lines[0].get("level").unwrap().as_str(), Some("error"));

        let pic = ok(&mut app, "view.picture", r#"{"width": 64, "height": 48}"#);
        assert_eq!((int(&pic, "width"), int(&pic, "height")), (64, 48));
        let data = pic.get("data").unwrap().as_str().unwrap();
        assert!(
            data.starts_with("iVBORw0KGgo"),
            "a PNG in base64: {}",
            &data[..16]
        );
        assert!(ask(&mut app, "view.picture", r#"{"width": 5}"#).is_err());

        let cam = ok(
            &mut app,
            "view.camera",
            r#"{"yaw": 90, "pitch": 30, "distance": 12, "target": [1, 0, 0]}"#,
        );
        assert!((cam.get("yaw").unwrap().as_f64().unwrap() - 90.0).abs() < 1e-3);
        assert!((app.ui.camera.distance - 12.0).abs() < 1e-6);
        assert_eq!(app.ui.camera.target, [1.0, 0.0, 0.0]);
    }

    #[test]
    fn the_scene_is_read_only_while_playing() {
        let mut app = app();
        let id = int(&ok(&mut app, "entity.create", r#"{"kind": "Cube"}"#), "id");
        // Play without scripts or a window: the simulation runs headless.
        let state = ok(&mut app, "play.start", "{}");
        if state.get("state").unwrap().as_str() != Some("playing") {
            return; // Play couldn't start here (logged); nothing to check
        }
        let err = ask(
            &mut app,
            "entity.edit",
            &format!(r#"{{"id": {id}, "set": {{"hidden": true}}}}"#),
        )
        .unwrap_err();
        assert_eq!(err.code, LinkError::READ_ONLY);
        assert_eq!(
            ask(&mut app, "entity.create", r#"{"kind": "Cube"}"#)
                .unwrap_err()
                .code,
            LinkError::READ_ONLY
        );
        assert_eq!(
            ok(&mut app, "scene.tree", "{}").get("playing"),
            Some(&Json::Bool(true))
        );
        let state = ok(&mut app, "play.stop", "{}");
        assert_eq!(state.get("state").unwrap().as_str(), Some("editing"));
        ok(
            &mut app,
            "entity.edit",
            &format!(r#"{{"id": {id}, "set": {{"hidden": true}}}}"#),
        );
    }

    #[test]
    fn a_real_client_talks_to_the_running_editor() {
        let mut app = app();
        app.ui.prefs.ai_link = true;
        app.ui.prefs.ai_link_port = 0; // any free port
        app.serve_link();
        let token = app.ui.prefs.ai_link_token.clone();
        assert_eq!(token.len(), 32, "a token is made on first use");
        let port = app.link.port().unwrap();
        let client = std::thread::spawn(move || {
            let mut c = automata_net::LocalClient::connect(
                port,
                &token,
                Some(link::SUBPROTOCOL),
                std::time::Duration::from_secs(5),
            )
            .unwrap();
            c.send(r#"{"jsonrpc":"2.0","id":1,"method":"hello"}"#)
                .unwrap();
            let hello = c.recv(std::time::Duration::from_secs(10)).unwrap().unwrap();
            c.send(
                r#"{"jsonrpc":"2.0","id":2,"method":"entity.create","params":{"kind":"Sphere"}}"#,
            )
            .unwrap();
            let made = c.recv(std::time::Duration::from_secs(10)).unwrap().unwrap();
            c.send("not json").unwrap();
            let bad = c.recv(std::time::Duration::from_secs(10)).unwrap().unwrap();
            (hello, made, bad)
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !client.is_finished() && std::time::Instant::now() < deadline {
            app.serve_link();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let (hello, made, bad) = client.join().unwrap();
        let hello = Json::parse(&hello).unwrap();
        assert_eq!(int(hello.get("result").unwrap(), "protocol"), 1);
        assert_eq!(int(&hello, "id"), 1);
        let made = Json::parse(&made).unwrap();
        assert!(
            made.get("result").unwrap().get("id").is_some(),
            "{}",
            made.dump()
        );
        assert!(app.doc.entities.iter().any(|e| e.name() == "Sphere"));
        let bad = Json::parse(&bad).unwrap();
        assert_eq!(int(bad.get("error").unwrap(), "code"), LinkError::PARSE);
        assert!(app
            .ui
            .console_since(0, 500)
            .0
            .iter()
            .any(|(_, l)| l.text.contains("a tool connected")));
        app.ui.prefs.ai_link = false;
        app.serve_link();
        assert_eq!(app.ui.ai_link, link::LinkState::Off);
    }
}
