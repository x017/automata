//! Oberon's editor link: a local, versioned JSON-RPC 2.0 protocol over a
//! WebSocket, so an AI assistant (through an MCP server) or any script on
//! this computer can read and change the open scene.
//!
//! It is off until the user turns it on (Settings ▸ AI Link). It listens on
//! `127.0.0.1` only, needs a token (`Authorization: Bearer <token>` or
//! `?token=`), refuses web pages, and every change it makes is a normal undo
//! step. While it runs, `link.json` next to the preferences file says where
//! it is (`port`, `token`, `protocol`), readable only by the user.
//!
//! This module is the protocol: the server, the message framing and what
//! reads and changes the document; the editor answers each [`Call`] in
//! `present::link`. The methods are listed in [`METHODS`] and documented
//! in the wiki (Oberon ▸ Editor link).

use std::path::{Path, PathBuf};

use automata_assets::json::{from_json, to_json, Json};
use automata_core::EntityData;
use automata_net::{LocalConfig, LocalEvent, LocalServer};

use crate::doc::{ComponentKind, CreateKind, Document, EntityEntry};
use crate::tiles::{TileEdit, TilePaint};

/// The protocol version the handshake reports (`hello`); the same number
/// as `oberon --version --json` and `automata --version --json`.
pub const PROTOCOL: u32 = automata_cli::TOOL_PROTOCOL;

/// The WebSocket subprotocol a client may ask for (`Sec-WebSocket-Protocol`).
pub const SUBPROTOCOL: &str = "oberon-link.1";

/// The port the link listens on unless the user picks another.
pub const DEFAULT_PORT: u16 = 7850;

/// Every method, with its parameters, as `hello` lists them.
pub const METHODS: [(&str, &str); 22] = [
    (
        "hello",
        "{} → name, version, protocol, methods, scene, playing",
    ),
    (
        "scene.tree",
        "{} → scene, dirty, playing, selected, entities",
    ),
    ("scene.select", "{ids: [id]} or {id: id|null} → selected"),
    ("scene.save", "{path?: relative path} → path"),
    ("entity.inspect", "{id} → id, name, components, data"),
    ("entity.edit", "{id, set: {merge patch of data}} → id, data"),
    (
        "entity.create",
        "{kind?: Cube|Light|…, data?: {…}, name?, position?} → id",
    ),
    ("entity.duplicate", "{id} → id"),
    ("entity.delete", "{id} → deleted"),
    ("component.add", "{id, component} → id, components"),
    ("component.remove", "{id, component} → id, components"),
    (
        "tiles.paint",
        "{id, value, cells: [[x, y]]} or {id, value, from: [x, y], to: [x, y]} → changed",
    ),
    (
        "tiles.move",
        "{id, from: [x, y], to: [x, y], by: [dx, dy]} → changed",
    ),
    ("edit.undo", "{} → undone"),
    ("edit.redo", "{} → redone"),
    ("play.start", "{} → state"),
    ("play.pause", "{} → state"),
    ("play.stop", "{} → state"),
    ("play.state", "{} → state"),
    ("console.read", "{since?: n, limit?: n} → lines, next"),
    (
        "view.picture",
        "{width?, height?} → width, height, format, data (base64 PNG)",
    ),
    (
        "view.camera",
        "{yaw?, pitch? (degrees), distance?, target?, two_d?, focus?: id} → the camera",
    ),
];

/// A request a client sent, for the editor to answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    /// The connection it came on.
    pub conn: u64,
    /// The request's id (`None`: a notification, which gets no answer).
    pub id: Option<Json>,
    /// The method's name.
    pub method: String,
    /// Its parameters (an object; `{}` when none were sent).
    pub params: Json,
}

impl Call {
    /// Parameter `key`, if given and not `null`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Json> {
        self.params.get(key).filter(|v| !matches!(v, Json::Null))
    }

    /// Parameter `key` as an entity id.
    ///
    /// # Errors
    ///
    /// When it's missing or not a whole number.
    pub fn id(&self, key: &str) -> Result<u64, LinkError> {
        let value = self
            .get(key)
            .ok_or_else(|| LinkError::params(format!("needs \"{key}\" (an entity id)")))?;
        as_id(value).ok_or_else(|| {
            LinkError::params(format!(
                "\"{key}\" must be an entity id (a whole number), not {}",
                value.dump()
            ))
        })
    }
}

fn as_id(value: &Json) -> Option<u64> {
    value.as_i64().and_then(|i| u64::try_from(i).ok())
}

/// Why a call failed: a JSON-RPC error code and a message for people.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkError {
    /// The JSON-RPC error code (see the constants).
    pub code: i64,
    /// What went wrong, and what to do about it.
    pub message: String,
}

impl LinkError {
    /// The message isn't JSON.
    pub const PARSE: i64 = -32700;
    /// It's JSON, but not a request.
    pub const INVALID_REQUEST: i64 = -32600;
    /// No such method.
    pub const UNKNOWN_METHOD: i64 = -32601;
    /// The parameters are wrong.
    pub const INVALID_PARAMS: i64 = -32602;
    /// No entity with that id.
    pub const NOT_FOUND: i64 = -32001;
    /// The scene can't be changed while the game plays.
    pub const READ_ONLY: i64 = -32002;
    /// It was understood but couldn't be done.
    pub const FAILED: i64 = -32003;

    /// An error with `code`.
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// Wrong parameters.
    pub fn params(message: impl Into<String>) -> Self {
        Self::new(Self::INVALID_PARAMS, message)
    }

    /// No entity `id`.
    #[must_use]
    pub fn no_entity(id: u64) -> Self {
        Self::new(
            Self::NOT_FOUND,
            format!("there's no entity {id} (scene.tree lists them)"),
        )
    }

    /// Couldn't be done.
    pub fn failed(message: impl Into<String>) -> Self {
        Self::new(Self::FAILED, message)
    }

    /// The scene is playing.
    #[must_use]
    pub fn read_only() -> Self {
        Self::new(
            Self::READ_ONLY,
            "the scene can't be changed while the game plays; call play.stop first",
        )
    }
}

/// How the link is doing, for the status bar and Settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LinkState {
    /// Turned off.
    #[default]
    Off,
    /// Listening.
    Listening {
        /// The port.
        port: u16,
        /// Tools connected right now.
        clients: usize,
    },
    /// It couldn't start (the port is taken, …).
    Failed(String),
}

impl LinkState {
    /// One line about it.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Off => "Off".into(),
            Self::Listening { port, clients: 0 } => {
                format!("Listening on 127.0.0.1:{port}, no tool connected")
            }
            Self::Listening { port, clients: 1 } => {
                format!("Listening on 127.0.0.1:{port}, 1 tool connected")
            }
            Self::Listening { port, clients } => {
                format!("Listening on 127.0.0.1:{port}, {clients} tools connected")
            }
            Self::Failed(why) => format!("Couldn't start: {why}"),
        }
    }
}

/// What a poll brought: calls to answer, and lines for the console
/// (`true`: a warning).
#[derive(Debug, Default)]
pub struct Polled {
    /// Requests to answer.
    pub calls: Vec<Call>,
    /// Connections and refusals, for the console.
    pub notes: Vec<(bool, String)>,
}

/// The link's server, started and stopped to match the settings.
pub struct EditorLink {
    server: Option<LocalServer>,
    /// The settings it last tried to run with: on, port, token.
    tried: Option<(u16, String)>,
    error: Option<String>,
    /// Where `link.json` goes (`None`: nowhere, for tests).
    file: Option<PathBuf>,
    /// The scene file to put in `link.json`.
    scene: Option<PathBuf>,
}

impl EditorLink {
    /// A stopped link that announces itself at `file` while it runs.
    #[must_use]
    pub fn new(file: Option<PathBuf>) -> Self {
        Self {
            server: None,
            tried: None,
            error: None,
            file,
            scene: None,
        }
    }

    /// Where Oberon writes `link.json`: next to the preferences file.
    #[must_use]
    pub fn default_file() -> Option<PathBuf> {
        crate::project::Prefs::path().and_then(|p| Some(p.parent()?.join("link.json")))
    }

    /// Starts, restarts or stops the server so it runs on `port` with
    /// `token` when `on`. It doesn't retry settings that failed until they
    /// change. Returns a line for the console when something happened
    /// (`true`: a warning).
    pub fn configure(&mut self, on: bool, port: u16, token: &str) -> Option<(bool, String)> {
        let wanted = on.then(|| (port, token.to_string()));
        if wanted == self.tried {
            return None;
        }
        let was_running = self.server.take().is_some();
        self.remove_file();
        self.error = None;
        self.tried.clone_from(&wanted);
        let Some((port, token)) = wanted else {
            return was_running.then(|| (false, "AI link stopped".to_string()));
        };
        let config = LocalConfig {
            port,
            token,
            subprotocol: SUBPROTOCOL.into(),
            name: "Oberon".into(),
            ..LocalConfig::default()
        };
        match LocalServer::bind(config) {
            Ok(server) => {
                let port = server.port();
                self.server = Some(server);
                let mut line = format!("AI link listening on 127.0.0.1:{port}");
                if let Err(e) = self.write_file() {
                    line = format!("{line} (couldn't write link.json: {e})");
                }
                Some((false, line))
            }
            Err(e) => {
                let why = if e.kind() == std::io::ErrorKind::AddrInUse {
                    format!("port {port} is in use; pick another in Settings ▸ AI Link")
                } else {
                    e.to_string()
                };
                self.error = Some(why.clone());
                Some((true, format!("AI link couldn't start: {why}")))
            }
        }
    }

    /// Tells `link.json` which scene is open (rewritten when it changes).
    pub fn set_scene(&mut self, scene: Option<&Path>) {
        if self.scene.as_deref() != scene {
            self.scene = scene.map(Path::to_path_buf);
            if self.server.is_some() {
                let _ = self.write_file();
            }
        }
    }

    /// How it's doing.
    #[must_use]
    pub fn state(&self) -> LinkState {
        match (&self.server, &self.error) {
            (Some(server), _) => LinkState::Listening {
                port: server.port(),
                clients: server.connections(),
            },
            (None, Some(why)) => LinkState::Failed(why.clone()),
            (None, None) => LinkState::Off,
        }
    }

    /// The port it listens on, when running.
    #[must_use]
    pub fn port(&self) -> Option<u16> {
        self.server.as_ref().map(LocalServer::port)
    }

    /// Takes in what clients sent: requests to answer (malformed ones are
    /// answered here), and connections coming and going.
    pub fn poll(&mut self) -> Polled {
        let mut out = Polled::default();
        let Some(server) = &mut self.server else {
            return out;
        };
        for event in server.poll() {
            match event {
                LocalEvent::Opened(_) => {
                    out.notes.push((false, "AI link: a tool connected".into()));
                }
                LocalEvent::Closed(_, _) => {
                    out.notes
                        .push((false, "AI link: a tool disconnected".into()));
                }
                LocalEvent::Refused(why) => {
                    out.notes
                        .push((true, format!("AI link refused a connection: {why}")));
                }
                LocalEvent::Message(conn, text) => match parse_call(conn, &text) {
                    Ok(call) => out.calls.push(call),
                    Err((id, error)) => {
                        server.send(conn, &reply_text(&id, Err(&error)));
                    }
                },
            }
        }
        out
    }

    /// Answers `call` (notifications get no answer).
    pub fn reply(&mut self, call: &Call, result: Result<&Json, &LinkError>) {
        let (Some(server), Some(id)) = (&mut self.server, &call.id) else {
            return;
        };
        server.send(call.conn, &reply_text(id, result));
    }

    fn write_file(&self) -> std::io::Result<()> {
        let (Some(path), Some(server), Some((_, token))) = (&self.file, &self.server, &self.tried)
        else {
            return Ok(());
        };
        let scene = self
            .scene
            .as_ref()
            .map_or(Json::Null, |p| Json::str(p.display().to_string()));
        let body = Json::obj([
            ("name", Json::str("oberon")),
            ("version", Json::str(env!("CARGO_PKG_VERSION"))),
            ("protocol", Json::Int(PROTOCOL.into())),
            ("subprotocol", Json::str(SUBPROTOCOL)),
            ("host", Json::str("127.0.0.1")),
            ("port", Json::Int(server.port().into())),
            (
                "url",
                Json::str(format!("ws://127.0.0.1:{}/", server.port())),
            ),
            ("token", Json::str(token.clone())),
            ("pid", Json::Int(std::process::id().into())),
            ("scene", scene),
        ]);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        write_private(path, &(body.dump() + "\n"))
    }

    fn remove_file(&self) {
        if self.server.is_none() {
            if let Some(path) = &self.file {
                // Only our own: another Oberon may have taken over.
                let ours = std::fs::read_to_string(path).is_ok_and(|text| {
                    Json::parse(&text).ok().and_then(|j| j.get("pid")?.as_i64())
                        == Some(i64::from(std::process::id()))
                });
                if ours {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
    }
}

impl Drop for EditorLink {
    fn drop(&mut self) {
        self.server = None;
        self.remove_file();
    }
}

/// Writes `text` to `path`, readable only by this user (it holds the
/// token).
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(text.as_bytes())
}

/// Reads one message as a request; or the error to answer with (and the
/// id to answer to: `null` when it couldn't be read).
///
/// # Errors
///
/// Not JSON, not a request, or parameters that aren't an object.
pub fn parse_call(conn: u64, text: &str) -> Result<Call, (Json, LinkError)> {
    let message = Json::parse(text).map_err(|e| {
        (
            Json::Null,
            LinkError::new(LinkError::PARSE, format!("not JSON: {e}")),
        )
    })?;
    if matches!(message, Json::Arr(_)) {
        return Err((
            Json::Null,
            LinkError::new(
                LinkError::INVALID_REQUEST,
                "batches aren't supported; send one request at a time",
            ),
        ));
    }
    let id = message.get("id").cloned();
    let answer_to = id.clone().unwrap_or(Json::Null);
    let Some(method) = message.get("method").and_then(Json::as_str) else {
        return Err((
            answer_to,
            LinkError::new(
                LinkError::INVALID_REQUEST,
                "a request is {\"jsonrpc\": \"2.0\", \"id\": 1, \"method\": \"…\", \"params\": {…}}",
            ),
        ));
    };
    let params = match message.get("params") {
        None | Some(Json::Null) => Json::Obj(Vec::new()),
        Some(p @ Json::Obj(_)) => p.clone(),
        Some(_) => {
            return Err((
                answer_to,
                LinkError::params("params must be an object (named parameters)"),
            ))
        }
    };
    Ok(Call {
        conn,
        id,
        method: method.to_string(),
        params,
    })
}

/// A JSON-RPC response.
#[must_use]
pub fn reply_text(id: &Json, result: Result<&Json, &LinkError>) -> String {
    let body = match result {
        Ok(value) => ("result", value.clone()),
        Err(e) => (
            "error",
            Json::obj([
                ("code", Json::Int(e.code)),
                ("message", Json::str(e.message.clone())),
            ]),
        ),
    };
    Json::obj([
        ("jsonrpc", Json::str("2.0")),
        ("id", id.clone()),
        (body.0, body.1),
    ])
    .dump()
}

// --- reading the document ---------------------------------------------------

/// The labels of the components `data` has.
#[must_use]
pub fn components(data: &EntityData) -> Vec<&'static str> {
    ComponentKind::ALL
        .iter()
        .filter(|k| k.present_in(data))
        .map(|k| k.label())
        .collect()
}

fn components_json(data: &EntityData) -> Json {
    Json::Arr(components(data).into_iter().map(Json::str).collect())
}

/// One line of the scene tree.
#[must_use]
pub fn entity_summary(doc: &Document, e: &EntityEntry) -> Json {
    let mut out = Json::obj([
        ("id", id_json(e.id)),
        ("name", Json::str(e.name())),
        ("components", components_json(&e.data)),
    ]);
    if let Some(t) = &e.data.transform {
        out.set("position", Json::floats(&t.position));
    }
    if e.data.hidden {
        out.set("hidden", Json::Bool(true));
    }
    if let Some(link) = &e.data.prefab {
        out.set("prefab", Json::str(link.path.clone()));
    }
    if doc.is_selected(e.id) {
        out.set("selected", Json::Bool(true));
    }
    out
}

fn id_json(id: u64) -> Json {
    Json::Int(i64::try_from(id).unwrap_or(i64::MAX))
}

/// `scene.tree`: every entity, in scene order.
#[must_use]
pub fn scene_tree(doc: &Document, playing: bool) -> Json {
    let scene = doc
        .path
        .as_ref()
        .map_or(Json::Null, |p| Json::str(p.display().to_string()));
    Json::obj([
        ("scene", scene),
        ("dirty", Json::Bool(doc.dirty())),
        ("playing", Json::Bool(playing)),
        (
            "selected",
            Json::Arr(doc.selection().into_iter().map(id_json).collect()),
        ),
        (
            "entities",
            Json::Arr(
                doc.entities
                    .iter()
                    .map(|e| entity_summary(doc, e))
                    .collect(),
            ),
        ),
    ])
}

fn entry(doc: &Document, id: u64) -> Result<&EntityEntry, LinkError> {
    doc.index_of(id)
        .map(|i| &doc.entities[i])
        .ok_or_else(|| LinkError::no_entity(id))
}

/// `entity.inspect`: an entity's whole data, as the scene file has it.
///
/// # Errors
///
/// No such entity.
pub fn inspect(doc: &Document, id: u64) -> Result<Json, LinkError> {
    let e = entry(doc, id)?;
    let data = to_json(&e.data).map_err(|err| LinkError::failed(err.to_string()))?;
    let mut out = Json::obj([
        ("id", id_json(id)),
        ("name", Json::str(e.name())),
        ("components", components_json(&e.data)),
        ("data", data),
    ]);
    if let Some(t) = doc.world_transform(e) {
        out.set("world_position", Json::floats(&t.position));
    }
    Ok(out)
}

/// Applies a JSON merge patch (RFC 7386): objects merge key by key, `null`
/// removes a key, anything else replaces.
pub fn merge_patch(target: &mut Json, patch: &Json) {
    let Json::Obj(changes) = patch else {
        *target = patch.clone();
        return;
    };
    if !matches!(target, Json::Obj(_)) {
        *target = Json::Obj(Vec::new());
    }
    let Json::Obj(pairs) = target else {
        return;
    };
    for (key, value) in changes {
        let at = pairs.iter().position(|(k, _)| k == key);
        match (value, at) {
            (Json::Null, Some(i)) => {
                pairs.remove(i);
            }
            (Json::Null, None) => {}
            (value, Some(i)) => merge_patch(&mut pairs[i].1, value),
            (value, None) => {
                let mut fresh = Json::Null;
                merge_patch(&mut fresh, value);
                pairs.push((key.clone(), fresh));
            }
        }
    }
}

/// Entity `id`'s data with `patch` merged in, checked against the scene
/// format.
///
/// # Errors
///
/// No such entity, or the patched data isn't a valid entity (the message
/// says which field).
pub fn patched(doc: &Document, id: u64, patch: &Json) -> Result<EntityData, LinkError> {
    if !matches!(patch, Json::Obj(_)) {
        return Err(LinkError::params(
            "\"set\" must be an object: the fields to change, e.g. {\"transform\": {\"position\": [0, 1, 0]}}",
        ));
    }
    let e = entry(doc, id)?;
    let mut data = to_json(&e.data).map_err(|err| LinkError::failed(err.to_string()))?;
    merge_patch(&mut data, patch);
    from_json(&data).map_err(|err| {
        LinkError::params(format!(
            "{err} (automata schema lists every component's fields)"
        ))
    })
}

/// An entity's data from JSON (`entity.create` with `data`).
///
/// # Errors
///
/// What doesn't fit the scene format.
pub fn entity_from(value: &Json) -> Result<EntityData, LinkError> {
    from_json(value).map_err(|err| LinkError::params(format!("data: {err}")))
}

/// A name with case, spaces, `_` and `-` ignored.
fn plain(name: &str) -> String {
    name.chars()
        .filter(|c| !matches!(c, ' ' | '_' | '-'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// A Create menu entry by its label or type name (`"Point Light"`,
/// `"point_light"`, `"PointLight"`).
///
/// # Errors
///
/// An unknown name (the message lists them).
pub fn create_kind(name: &str) -> Result<CreateKind, LinkError> {
    let wanted = plain(name);
    CreateKind::ALL
        .into_iter()
        .find(|k| plain(k.label()) == wanted || plain(&format!("{k:?}")) == wanted)
        .ok_or_else(|| {
            let all: Vec<&str> = CreateKind::ALL.iter().map(|k| k.label()).collect();
            LinkError::params(format!(
                "there's no \"{name}\" to create; kinds: {}",
                all.join(", ")
            ))
        })
}

/// A component by its label or type name.
///
/// # Errors
///
/// An unknown name (the message lists them).
pub fn component_kind(name: &str) -> Result<ComponentKind, LinkError> {
    let wanted = plain(name);
    ComponentKind::ALL
        .into_iter()
        .find(|k| plain(k.label()) == wanted || plain(&format!("{k:?}")) == wanted)
        .ok_or_else(|| {
            let all: Vec<&str> = ComponentKind::ALL.iter().map(|k| k.label()).collect();
            LinkError::params(format!(
                "there's no component \"{name}\"; components: {}",
                all.join(", ")
            ))
        })
}

fn cell(value: Option<&Json>, what: &str) -> Result<(i64, i64), LinkError> {
    let pair = value.and_then(Json::as_arr).filter(|a| a.len() == 2);
    match pair.map(|a| (a[0].as_i64(), a[1].as_i64())) {
        Some((Some(x), Some(y))) => Ok((x, y)),
        _ => Err(LinkError::params(format!(
            "\"{what}\" must be a cell: [x, y] (whole numbers)"
        ))),
    }
}

/// The most cells one `tiles.paint` may touch.
pub const MAX_TILE_CELLS: i64 = 1 << 20;

/// `tiles.paint` / `tiles.move`'s edit from its parameters.
///
/// # Errors
///
/// Missing or malformed cells, or more than [`MAX_TILE_CELLS`].
pub fn tile_edit(call: &Call) -> Result<TileEdit, LinkError> {
    if call.method == "tiles.move" {
        return Ok(TileEdit::Move {
            from: cell(call.get("from"), "from")?,
            to: cell(call.get("to"), "to")?,
            by: cell(call.get("by"), "by")?,
        });
    }
    let value = call
        .get("value")
        .and_then(Json::as_i64)
        .and_then(|v| i32::try_from(v).ok())
        .ok_or_else(|| {
            LinkError::params("needs \"value\": the tile to paint (0 erases), a whole number")
        })?;
    let cells = if let Some(list) = call.get("cells") {
        let list = list
            .as_arr()
            .ok_or_else(|| LinkError::params("\"cells\" must be a list of [x, y]"))?;
        if list.len() as i64 > MAX_TILE_CELLS {
            return Err(LinkError::params("too many cells for one call"));
        }
        list.iter()
            .map(|c| cell(Some(c), "cells[]"))
            .collect::<Result<Vec<_>, _>>()?
    } else if call.get("from").is_some() {
        let (a, b) = (cell(call.get("from"), "from")?, cell(call.get("to"), "to")?);
        let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
        let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
        if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > MAX_TILE_CELLS {
            return Err(LinkError::params("that rectangle is too big for one call"));
        }
        (y0..=y1)
            .flat_map(|y| (x0..=x1).map(move |x| (x, y)))
            .collect()
    } else {
        return Err(LinkError::params(
            "needs \"cells\": [[x, y], …], or a rectangle \"from\": [x, y], \"to\": [x, y]",
        ));
    };
    Ok(TileEdit::Paint {
        cells,
        paint: TilePaint::Value(value),
        anchor: (0, 0),
    })
}

/// RGBA8 pixels as a PNG.
///
/// # Errors
///
/// When the pixels don't fill `width × height`.
pub fn png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, LinkError> {
    let image = image::RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| LinkError::failed("the picture came out the wrong size"))?;
    let mut out = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| LinkError::failed(format!("couldn't encode the picture: {e}")))?;
    Ok(out.into_inner())
}

/// The `hello` answer's method list.
#[must_use]
pub fn methods_json() -> Json {
    Json::Arr(
        METHODS
            .iter()
            .map(|(name, params)| {
                Json::obj([("name", Json::str(*name)), ("params", Json::str(*params))])
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(method: &str, params: &str) -> Call {
        Call {
            conn: 1,
            id: Some(Json::Int(1)),
            method: method.into(),
            params: Json::parse(params).unwrap(),
        }
    }

    #[test]
    fn requests_are_read_and_bad_ones_explained() {
        let c = parse_call(3, r#"{"jsonrpc":"2.0","id":7,"method":"scene.tree"}"#).unwrap();
        assert_eq!(
            (c.conn, c.id, c.method.as_str()),
            (3, Some(Json::Int(7)), "scene.tree")
        );
        assert_eq!(c.params, Json::Obj(Vec::new()));
        let note = parse_call(3, r#"{"method":"play.stop","params":{"a":1}}"#).unwrap();
        assert_eq!(note.id, None);
        let code = |text: &str| parse_call(1, text).unwrap_err().1.code;
        assert_eq!(code("{oops"), LinkError::PARSE);
        assert_eq!(code("[]"), LinkError::INVALID_REQUEST);
        assert_eq!(code(r#"{"id":1}"#), LinkError::INVALID_REQUEST);
        assert_eq!(
            code(r#"{"id":1,"method":"x","params":[1]}"#),
            LinkError::INVALID_PARAMS
        );
        let (id, _) = parse_call(1, r#"{"id":"a","method":5}"#).unwrap_err();
        assert_eq!(id, Json::str("a"));
    }

    #[test]
    fn replies_are_json_rpc() {
        let ok = reply_text(&Json::Int(2), Ok(&Json::Bool(true)));
        assert_eq!(ok, r#"{"jsonrpc":"2.0","id":2,"result":true}"#);
        let err = reply_text(&Json::Null, Err(&LinkError::no_entity(9)));
        let parsed = Json::parse(&err).unwrap();
        assert_eq!(
            parsed.get("error").unwrap().get("code").unwrap().as_i64(),
            Some(-32001)
        );
    }

    #[test]
    fn merge_patch_follows_rfc_7386() {
        let mut doc = Json::parse(r#"{"a":"b","c":{"d":"e","f":"g"}}"#).unwrap();
        merge_patch(
            &mut doc,
            &Json::parse(r#"{"a":"z","c":{"f":null},"n":{"x":null,"y":1}}"#).unwrap(),
        );
        assert_eq!(doc.dump(), r#"{"a":"z","c":{"d":"e"},"n":{"y":1}}"#);
        let mut arr = Json::parse(r#"{"a":[1,2]}"#).unwrap();
        merge_patch(&mut arr, &Json::parse(r#"{"a":[3]}"#).unwrap());
        assert_eq!(arr.dump(), r#"{"a":[3]}"#);
    }

    #[test]
    fn every_kind_of_entity_goes_through_json_unchanged() {
        let mut doc = Document::new();
        for kind in CreateKind::ALL {
            doc.create(kind);
        }
        for e in &doc.entities {
            let json = to_json(&e.data).unwrap();
            let text = json.dump();
            let back: EntityData = from_json(&Json::parse(&text).unwrap())
                .unwrap_or_else(|err| panic!("{}: {err}\n{text}", e.name()));
            assert_eq!(back, e.data, "{}", e.name());
        }
    }

    #[test]
    fn edits_are_checked_against_the_scene_format() {
        let mut doc = Document::new();
        let id = doc.create(CreateKind::Cube);
        let moved = patched(
            &doc,
            id,
            &Json::parse(r#"{"name":"Box","transform":{"position":[1,2,3]}}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(moved.name.as_deref(), Some("Box"));
        assert_eq!(moved.transform.unwrap().position, [1.0, 2.0, 3.0]);
        let bad = patched(
            &doc,
            id,
            &Json::parse(r#"{"transform":{"position":[1,"up",3]}}"#).unwrap(),
        )
        .unwrap_err();
        assert!(
            bad.message
                .starts_with("transform.position[1]: invalid type"),
            "{}",
            bad.message
        );
        assert_eq!(
            patched(&doc, 999, &Json::Obj(Vec::new())).unwrap_err().code,
            LinkError::NOT_FOUND
        );
        let tree = scene_tree(&doc, false);
        let entities = tree.get("entities").unwrap().as_arr().unwrap();
        assert_eq!(entities.len(), 1);
        assert_eq!(entities[0].get("name").unwrap().as_str(), Some("Cube"));
        assert!(entities[0]
            .get("components")
            .unwrap()
            .dump()
            .contains("Mesh"));
    }

    #[test]
    fn kinds_and_components_go_by_any_spelling() {
        assert_eq!(create_kind("point light").unwrap(), CreateKind::PointLight);
        assert_eq!(create_kind("PointLight").unwrap(), CreateKind::PointLight);
        assert_eq!(create_kind("point_light").unwrap(), CreateKind::PointLight);
        assert!(create_kind("dragon").unwrap_err().message.contains("Cube"));
        assert_eq!(component_kind("light").unwrap(), ComponentKind::Light);
        assert!(component_kind("wings").is_err());
    }

    #[test]
    fn tile_edits_from_cells_or_rectangles() {
        let TileEdit::Paint { cells, paint, .. } = tile_edit(&call(
            "tiles.paint",
            r#"{"value":3,"from":[2,1],"to":[0,0]}"#,
        ))
        .unwrap() else {
            panic!()
        };
        assert_eq!(cells.len(), 6);
        assert_eq!(paint, TilePaint::Value(3));
        let TileEdit::Paint { cells, .. } =
            tile_edit(&call("tiles.paint", r#"{"value":0,"cells":[[5,-2]]}"#)).unwrap()
        else {
            panic!()
        };
        assert_eq!(cells, vec![(5, -2)]);
        assert!(tile_edit(&call("tiles.paint", r#"{"cells":[[1,1]]}"#)).is_err());
        assert!(tile_edit(&call(
            "tiles.paint",
            r#"{"value":1,"from":[0,0],"to":[99999,99999]}"#
        ))
        .is_err());
        assert!(matches!(
            tile_edit(&call(
                "tiles.move",
                r#"{"from":[0,0],"to":[1,1],"by":[2,0]}"#
            ))
            .unwrap(),
            TileEdit::Move { by: (2, 0), .. }
        ));
    }

    #[test]
    fn the_link_starts_stops_and_announces_itself() {
        let dir = std::env::temp_dir().join(format!("oberon-link-{}", std::process::id()));
        let file = dir.join("link.json");
        let mut link = EditorLink::new(Some(file.clone()));
        assert_eq!(link.configure(false, 0, "t"), None);
        let (warn, line) = link.configure(true, 0, "secret").unwrap();
        assert!(
            !warn && line.starts_with("AI link listening on 127.0.0.1:"),
            "{line}"
        );
        let port = link.port().unwrap();
        assert_eq!(link.state(), LinkState::Listening { port, clients: 0 });
        let info = Json::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(info.get("port").unwrap().as_i64(), Some(i64::from(port)));
        assert_eq!(info.get("token").unwrap().as_str(), Some("secret"));
        assert_eq!(info.get("protocol").unwrap().as_i64(), Some(1));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // Same settings: nothing to do.
        assert_eq!(link.configure(true, 0, "secret"), None);
        // A port that's taken fails once, with a reason, and isn't retried.
        let mut other = EditorLink::new(None);
        let (warn, line) = other.configure(true, port, "x").unwrap();
        assert!(warn && line.contains("in use"), "{line}");
        assert!(matches!(other.state(), LinkState::Failed(_)));
        assert_eq!(other.configure(true, port, "x"), None);
        assert_eq!(
            link.configure(false, 0, "secret").unwrap().1,
            "AI link stopped"
        );
        assert!(!file.exists());
        assert_eq!(link.state(), LinkState::Off);
        let _ = std::fs::remove_dir_all(dir);
    }
}
