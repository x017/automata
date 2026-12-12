//! `oberon new`: project templates.
//!
//! A new project works in any IDE from the first minute: a scene, a typed
//! starter script, a test, a `pyproject.toml` pinning the engine to this
//! Oberon's version, and settings that point VS Code, `PyCharm` and
//! basedpyright at the project's own `.venv` (made by
//! [`crate::pyenv::setup_venv`]).

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use automata_core::scene_file::Script;

use crate::doc::{CreateKind, Document};
use crate::pyenv::ENGINE_VERSION;

/// What a new project starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Template {
    /// A ground, a player you can walk and jump around, crates to knock
    /// over and a camera that follows.
    ThreeD,
    /// A side-on platformer: flat platforms, a player that runs and jumps
    /// left and right, and a side camera.
    TwoD,
    /// A sun, a sky and a camera; nothing else.
    Empty,
}

impl Template {
    /// Every template, in menu order.
    pub const ALL: [Self; 3] = [Self::ThreeD, Self::TwoD, Self::Empty];

    /// The command-line name (`3d`, `2d`, `empty`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::ThreeD => "3d",
            Self::TwoD => "2d",
            Self::Empty => "empty",
        }
    }

    /// Reads a command-line name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.name() == name)
    }
}

/// The name a folder gets in `pyproject.toml`: lower case, with runs of
/// anything but letters and digits turned into `-`.
#[must_use]
pub fn package_name(folder: &str) -> String {
    let mut out = String::new();
    for c in folder.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        "game".into()
    } else {
        out
    }
}

/// Writes a new project into `dir` (which must not exist, or be empty).
/// Returns the files written, relative to `dir`. The venv is made
/// separately ([`crate::pyenv::setup_venv`]).
///
/// # Errors
///
/// Returns why the folder can't be used or a file can't be written.
pub fn create(dir: &Path, template: Template) -> Result<Vec<PathBuf>, String> {
    if dir.exists() {
        let mut entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        if entries.next().is_some() {
            return Err(format!(
                "{} already exists and isn't empty; pick a new name",
                dir.display()
            ));
        }
    }
    let folder = dir
        .file_name()
        .map_or_else(|| "game".to_string(), |n| n.to_string_lossy().into_owned());
    let title = folder.clone();
    let package = package_name(&folder);

    let mut files: Vec<(PathBuf, String)> = vec![
        ("pyproject.toml".into(), pyproject(&package)),
        ("pyrightconfig.json".into(), PYRIGHTCONFIG.into()),
        (".vscode/settings.json".into(), vscode_settings()),
        (".vscode/extensions.json".into(), VSCODE_EXTENSIONS.into()),
        (".gitignore".into(), GITIGNORE.into()),
        ("README.md".into(), readme(&title, template)),
        ("tests/test_level.py".into(), test_level(template)),
        ("models/.gitkeep".into(), String::new()),
        ("sounds/.gitkeep".into(), String::new()),
    ];
    match template {
        Template::ThreeD => files.push(("scripts/player.py".into(), PLAYER_3D.into())),
        Template::TwoD => files.push(("scripts/player.py".into(), PLAYER_2D.into())),
        Template::Empty => files.push(("scripts/.gitkeep".into(), String::new())),
    }

    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut written = Vec::new();
    for (rel, text) in files {
        let path = dir.join(&rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        written.push(rel);
    }

    let level = dir.join("level.ron");
    let mut doc = scene(template);
    doc.save(Some(&level))
        .map_err(|e| format!("{}: {e}", level.display()))?;
    written.push("level.ron".into());

    let mut cfg = automata_cli::BuildConfig::for_project(dir, Some(&level));
    cfg.name = title;
    cfg.save(dir)?;
    written.push(automata_cli::CONFIG_FILE.into());
    written.sort();
    Ok(written)
}

/// The template's scene.
#[must_use]
pub fn scene(template: Template) -> Document {
    match template {
        Template::ThreeD => {
            let mut doc = Document::starter();
            if let Some(i) = doc
                .entities
                .iter()
                .position(|e| e.data.name.as_deref() == Some("Player"))
            {
                doc.entities[i].data.script = Some(Script {
                    path: "scripts/player.py".into(),
                });
            }
            add_camera(&mut doc, [-3.0, 4.0, 10.0], [-3.0, 1.0, 2.0]);
            doc.selected = None;
            doc
        }
        Template::TwoD => {
            let mut doc = Document::new();
            // A tile grid (cell (0, 0) at its bottom-left corner): a floor
            // and three ledges to climb, solid for 2D physics. Paint more
            // with the Inspector's brush.
            let ground = doc.create(CreateKind::Tilemap);
            if let Some(idx) = doc.index_of(ground) {
                let data = &mut doc.entities[idx].data;
                data.name = Some("Ground".into());
                if let Some(t) = &mut data.transform {
                    t.position = [-12.0, -2.0, 0.0];
                }
                let mut map = automata_scene::Tilemap::default();
                map.resize(32, 12);
                map.fill((0, 0), (31, 0), 1);
                map.fill((7, 2), (10, 2), 1);
                map.fill((13, 4), (16, 4), 1);
                map.fill((19, 6), (22, 6), 1);
                map.color = [0.36, 0.62, 0.36, 1.0];
                data.tilemap = Some(map);
            }
            let player = doc.create(CreateKind::Player2D);
            if let Some(idx) = doc.index_of(player) {
                let data = &mut doc.entities[idx].data;
                data.name = Some("Player".into());
                if let Some(t) = &mut data.transform {
                    t.position = [-9.5, 0.0, 0.0];
                }
                data.script = Some(Script {
                    path: "scripts/player.py".into(),
                });
            }
            let camera = doc.create(CreateKind::Camera2D);
            if let Some(idx) = doc.index_of(camera) {
                doc.entities[idx].data.name = Some("Camera".into());
            }
            doc.selected = None;
            doc
        }
        Template::Empty => {
            let mut doc = Document::new();
            add_sun(&mut doc);
            add_camera(&mut doc, [0.0, 2.0, 6.0], [0.0, 0.5, 0.0]);
            doc.selected = None;
            doc
        }
    }
}

fn add_sun(doc: &mut Document) {
    let starter = Document::starter();
    if let Some(sun) = starter
        .entities
        .iter()
        .find(|e| e.data.name.as_deref() == Some("Sun"))
    {
        let id = doc.create(CreateKind::Empty);
        if let Some(idx) = doc.index_of(id) {
            doc.entities[idx].data = sun.data.clone();
        }
    }
}

fn add_camera(doc: &mut Document, eye: [f32; 3], target: [f32; 3]) {
    let id = doc.create(CreateKind::Camera);
    if let Some(idx) = doc.index_of(id) {
        let data = &mut doc.entities[idx].data;
        data.name = Some("Camera".into());
        if let Some(t) = &mut data.transform {
            t.position = eye;
        }
        if let Some(camera) = &mut data.camera_3d {
            camera.position = eye.into();
            camera.target = target.into();
        }
    }
}

fn pyproject(package: &str) -> String {
    format!(
        r#"[project]
name = "{package}"
version = "0.1.0"
description = "A game made with AUTOMATA."
requires-python = ">=3.10"
# The engine this project was made with. `oberon setup --upgrade` moves it
# to your Oberon's version.
dependencies = ["automata-engine=={ENGINE_VERSION}"]

[dependency-groups]
# Installed into .venv by `oberon new` / `oberon setup` when Oberon has
# them: the language server behind completions, and the test runner.
dev = ["basedpyright", "pytest"]

[tool.oberon]
# The scene `oberon run` and `oberon open` start with.
scene = "level.ron"

[tool.pytest.ini_options]
testpaths = ["tests"]
"#
    )
}

const PYRIGHTCONFIG: &str = r#"{
  "venvPath": ".",
  "venv": ".venv",
  "include": ["scripts", "tests"],
  "typeCheckingMode": "standard",
  "reportOptionalMemberAccess": "warning"
}
"#;

fn vscode_settings() -> String {
    let python = if cfg!(windows) {
        "${workspaceFolder}/.venv/Scripts/python.exe"
    } else {
        "${workspaceFolder}/.venv/bin/python"
    };
    format!(
        r#"{{
  "python.defaultInterpreterPath": "{python}",
  "python.terminal.activateEnvironment": true,
  "python.testing.pytestEnabled": true,
  "python.testing.pytestArgs": ["tests"],
  "files.exclude": {{
    "**/__pycache__": true,
    ".oberon": true
  }},
  "files.associations": {{
    "*.ron": "rust"
  }}
}}
"#
    )
}

const VSCODE_EXTENSIONS: &str = r#"{
  "recommendations": ["ms-python.python", "detachhead.basedpyright"]
}
"#;

const GITIGNORE: &str = "\
# The project's Python (made by `oberon new` / `oberon setup`)
.venv/
__pycache__/
.pytest_cache/
# Oberon's autosaves and play-mode files
.oberon/
# Exported games
build/
";

fn readme(title: &str, template: Template) -> String {
    let play = match template {
        Template::ThreeD => {
            "Walk with **WASD** or the arrow keys and jump with **Space**. \
             The player's code is in `scripts/player.py`.\n"
        }
        Template::TwoD => {
            "Run with **A**/**D** or the arrow keys and jump with **Space**. \
             The player's code is in `scripts/player.py`. Select **Ground** in \
             Oberon to paint more tiles with the Inspector's brush, and give \
             the player's Sprite a sprite sheet to animate it.\n"
        }
        Template::Empty => {
            "The scene has a sun, a sky and a camera. Add entities in Oberon \
             and scripts in `scripts/`.\n"
        }
    };
    format!(
        "# {title}\n\n\
         A game made with [AUTOMATA](https://github.com/x017/automata).\n\n\
         {play}\n\
         ## Commands\n\n\
         ```sh\n\
         oberon open            # edit level.ron in Oberon\n\
         oberon run             # play it in a window\n\
         oberon test            # run tests/ headless\n\
         oberon export --target linux   # or windows, all\n\
         oberon pip install …   # add a package to this project's Python\n\
         oberon doctor          # check the GPU, Python and editor support\n\
         ```\n\n\
         ## Editing code\n\n\
         The project has its own Python in `.venv`, with the engine and a \
         language server. Open the folder in VS Code (`code .`) or PyCharm \
         and pick `.venv` as the interpreter if it doesn't do so itself: \
         `ctx.` and `entity.` complete with docs, and typos are underlined. \
         Oberon's own code editor uses the same `.venv`.\n\n\
         After cloning the project somewhere else, run `oberon setup` to make \
         `.venv` again.\n"
    )
}

fn test_level(template: Template) -> String {
    let find = match template {
        Template::ThreeD | Template::TwoD => {
            "    assert scene.find(\"Player\") is not None\n    assert scene.find(\"Camera\") is not None\n"
        }
        Template::Empty => "    assert scene.find(\"Camera\") is not None\n",
    };
    format!(
        r#""""Tests for the level. Run them with `oberon test` (or `pytest`)."""

import os

import automata as at

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(ROOT, "level.ron")


def test_the_level_loads():
    scene = at.Scene.load(LEVEL)
{find}

def test_the_level_runs_headless():
    # Scripts run as in Play; no window opens.
    frames = at.run_scene(LEVEL, max_frames=60, headless=True, fixed_delta=1 / 60)
    assert frames == 60
"#
    )
}

const PLAYER_3D: &str = r#""""player: walks and jumps (WASD or arrows, Space).

Oberon calls `start` once and `update` every frame for each entity this
script is attached to; `oberon run` and exported games do the same. Type
`ctx.` or `entity.` for everything you can use, with docs.

The numbers below set how it feels. Try changing them.
"""

from __future__ import annotations

import math
from typing import TYPE_CHECKING

if TYPE_CHECKING:  # types for your editor; nothing is imported when it runs
    from automata.script_api import Camera, Context, Entity

# Walking
SPEED = 5.0  # top speed (metres a second)
ACCELERATION = 40.0  # how quickly it gets up to speed; higher is snappier
DECELERATION = 60.0  # how quickly it stops when you let go
AIR_CONTROL = 0.4  # how much of that steering it keeps in the air (0 to 1)
TURN_SPEED = 14.0  # how quickly it turns to face where it walks (0: never)

# Jumping
JUMP = 7.0  # take-off speed
GRAVITY = 20.0
COYOTE_TIME = 0.1  # seconds after walking off a ledge it can still jump
JUMP_BUFFER = 0.12  # seconds a jump pressed just before landing still counts

# Camera
CAMERA_OFFSET = (0.0, 3.0, 8.0)  # where it sits, from the player
CAMERA_SMOOTH = 6.0  # how quickly it catches up (0: stuck to the player)
CAMERA_AIM_SMOOTH = 10.0  # how quickly it turns to look (0: always on it)
CAMERA_LOOK_AHEAD = 0.25  # seconds of walking it looks ahead of the player


def start(entity: Entity, ctx: Context) -> None:
    s = entity.state
    s["vx"] = s["vy"] = s["vz"] = 0.0
    s["air_time"] = 0.0  # seconds since it last stood on something
    s["jump_wait"] = 99.0  # seconds since Space was pressed
    s["yaw"] = entity.transform.rotation_euler[1]  # the way it faces
    s["camera_placed"] = False
    print(f"{entity.name} ready")


def update(entity: Entity, ctx: Context) -> None:
    keys = ctx.input
    dt = ctx.time.delta
    s = entity.state
    x = keys.axis("a", "d") + keys.axis("arrow_left", "arrow_right")
    z = keys.axis("w", "s") + keys.axis("arrow_up", "arrow_down")
    length = math.hypot(x, z)
    if length > 1.0:  # diagonals aren't faster
        x, z = x / length, z / length

    # Walk: ease the velocity towards where the keys point.
    on_ground = entity.grounded and s["vy"] <= 0.0
    steer = 1.0 if on_ground else AIR_CONTROL
    rate = ACCELERATION if length > 0.0 else DECELERATION
    s["vx"], s["vz"] = approach(s["vx"], s["vz"], x * SPEED, z * SPEED, rate * steer * dt)

    # Jump: a press counts for a moment before landing (the buffer) and
    # just after leaving a ledge (coyote time).
    s["air_time"] = 0.0 if on_ground else s["air_time"] + dt
    s["jump_wait"] = 0.0 if keys.just_pressed("space") else s["jump_wait"] + dt
    if on_ground:
        s["vy"] = -2.0  # pressed onto the ground, so it follows slopes down
    else:
        s["vy"] -= GRAVITY * dt
    if s["jump_wait"] <= JUMP_BUFFER and s["air_time"] <= COYOTE_TIME:
        s["vy"] = JUMP
        s["jump_wait"] = s["air_time"] = 99.0  # one jump per press

    entity.character_velocity = (s["vx"], s["vy"], s["vz"])

    # Turn to face where the keys point (forward is -z).
    if TURN_SPEED > 0.0 and length > 0.0:
        goal = math.atan2(-x, -z)
        turn = (goal - s["yaw"] + math.pi) % math.tau - math.pi  # the short way
        s["yaw"] += turn * min(1.0, TURN_SPEED * dt)
        entity.transform.rotation_euler = (0.0, s["yaw"], 0.0)

    camera = ctx.camera
    if camera is not None:
        follow(camera, entity, s, dt)


def approach(vx: float, vz: float, tx: float, tz: float, step: float) -> tuple[float, float]:
    """(vx, vz) moved towards (tx, tz) by at most `step`."""
    dx, dz = tx - vx, tz - vz
    gap = math.hypot(dx, dz)
    if gap <= step:
        return tx, tz
    return vx + dx / gap * step, vz + dz / gap * step


def follow(camera: Camera, entity: Entity, s: dict, dt: float) -> None:
    """Trails the player and looks a little ahead of where it walks."""
    p = entity.transform.position
    goal = (p[0] + CAMERA_OFFSET[0], p[1] + CAMERA_OFFSET[1], p[2] + CAMERA_OFFSET[2])
    look = (p[0] + s["vx"] * CAMERA_LOOK_AHEAD, p[1] + 0.6, p[2] + s["vz"] * CAMERA_LOOK_AHEAD)
    if not s["camera_placed"]:  # the first frame starts in place
        s["camera_placed"] = True
        camera.position = goal
        camera.look_at(look)
        return
    k = 1.0 - math.exp(-CAMERA_SMOOTH * dt) if CAMERA_SMOOTH > 0.0 else 1.0
    c = camera.position
    camera.position = (c[0] + (goal[0] - c[0]) * k, c[1] + (goal[1] - c[1]) * k,
                       c[2] + (goal[2] - c[2]) * k)
    camera.look_at(look, smooth=CAMERA_AIM_SMOOTH)
"#;

const PLAYER_2D: &str = r#""""player: runs and jumps side-on (A/D or arrows, Space).

Oberon calls `start` once and `update` every frame for each entity this
script is attached to; `oberon run` and exported games do the same. Type
`ctx.` or `entity.` for everything you can use, with docs.

The numbers below set how it feels. Try changing them.

The Camera follows the entity called "Player" by itself: its Follow Camera
2D component's Smoothing (how far behind it trails, in seconds) and Dead
Zone (how far the player moves before it follows) are in the Inspector.
To animate the player, give its Sprite a sprite sheet and clips in the
Inspector, then pick one here: `entity.sprite.play("run")`.
"""

from __future__ import annotations

from typing import TYPE_CHECKING

if TYPE_CHECKING:  # types for your editor; nothing is imported when it runs
    from automata.script_api import Context, Entity

# Running
SPEED = 6.0  # top speed (cells a second)
ACCELERATION = 60.0  # how quickly it gets up to speed; higher is snappier
DECELERATION = 80.0  # how quickly it stops when you let go
AIR_CONTROL = 0.6  # how much of that steering it keeps in the air (0 to 1)

# Jumping
JUMP = 11.0  # take-off speed
GRAVITY = 28.0
COYOTE_TIME = 0.1  # seconds after running off a ledge it can still jump
JUMP_BUFFER = 0.12  # seconds a jump pressed just before landing still counts


def start(entity: Entity, ctx: Context) -> None:
    s = entity.state
    s["vx"] = s["vy"] = 0.0
    s["air_time"] = 0.0  # seconds since it last stood on something
    s["jump_wait"] = 99.0  # seconds since Space was pressed


def update(entity: Entity, ctx: Context) -> None:
    keys = ctx.input
    dt = ctx.time.delta
    s = entity.state
    x = keys.axis("a", "d") + keys.axis("arrow_left", "arrow_right")
    x = max(-1.0, min(1.0, x))

    # Run: ease the velocity towards where the keys point.
    on_ground = entity.grounded and s["vy"] <= 0.0
    steer = 1.0 if on_ground else AIR_CONTROL
    rate = (ACCELERATION if x != 0.0 else DECELERATION) * steer * dt
    goal = x * SPEED
    s["vx"] = min(s["vx"] + rate, goal) if s["vx"] < goal else max(s["vx"] - rate, goal)

    # Jump: a press counts for a moment before landing (the buffer) and
    # just after leaving a ledge (coyote time).
    s["air_time"] = 0.0 if on_ground else s["air_time"] + dt
    s["jump_wait"] = 0.0 if keys.just_pressed("space") else s["jump_wait"] + dt
    if on_ground:
        s["vy"] = -2.0  # pressed onto the ground, so it follows slopes down
    else:
        s["vy"] -= GRAVITY * dt
    if s["jump_wait"] <= JUMP_BUFFER and s["air_time"] <= COYOTE_TIME:
        s["vy"] = JUMP
        s["jump_wait"] = s["air_time"] = 99.0  # one jump per press

    entity.character_velocity = (s["vx"], s["vy"], 0.0)

    # Face the way it runs.
    sprite = entity.sprite
    if sprite is not None and x != 0.0:
        sprite.flip_x = x < 0
"#;

/// The scene `oberon run` / `oberon open` start with in `root`: the
/// `[tool.oberon] scene` of `pyproject.toml`, else `level.ron`, else the
/// only `.ron` scene in the folder.
#[must_use]
pub fn main_scene(root: &Path) -> Option<PathBuf> {
    if let Some(scene) = std::fs::read_to_string(root.join("pyproject.toml"))
        .ok()
        .and_then(|text| tool_oberon_scene(&text))
    {
        let path = root.join(scene);
        if path.is_file() {
            return Some(path);
        }
    }
    let level = root.join("level.ron");
    if level.is_file() {
        return Some(level);
    }
    let scenes: Vec<PathBuf> = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "ron")
                && !p.to_string_lossy().ends_with(".import.ron")
                && p.file_name()
                    .is_some_and(|n| n != automata_cli::CONFIG_FILE)
        })
        .collect();
    match scenes.as_slice() {
        [only] => Some(only.clone()),
        _ => None,
    }
}

/// `scene = "…"` under `[tool.oberon]` in a `pyproject.toml`.
fn tool_oberon_scene(text: &str) -> Option<String> {
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == "[tool.oberon]";
            continue;
        }
        if !inside {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == "scene" {
                let value = value.split('#').next().unwrap_or("").trim();
                return Some(value.trim_matches(['"', '\'']).to_string()).filter(|v| !v.is_empty());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oberon-new-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn package_names_are_lower_case_and_dashed() {
        assert_eq!(package_name("My Game"), "my-game");
        assert_eq!(package_name("rocket__league!!2"), "rocket-league-2");
        assert_eq!(package_name("  "), "game");
    }

    #[test]
    fn every_template_writes_a_playable_project() {
        for template in Template::ALL {
            let dir = temp(template.name()).join("My Game");
            let files = create(&dir, template).unwrap();
            for f in [
                "level.ron",
                "build.ron",
                "pyproject.toml",
                "pyrightconfig.json",
                ".vscode/settings.json",
                ".gitignore",
                "README.md",
                "tests/test_level.py",
            ] {
                assert!(files.contains(&PathBuf::from(f)), "{template:?}: {f}");
                assert!(dir.join(f).is_file());
            }
            let pyproject = std::fs::read_to_string(dir.join("pyproject.toml")).unwrap();
            assert!(pyproject.contains("name = \"my-game\""));
            assert!(pyproject.contains(&format!("automata-engine=={ENGINE_VERSION}")));
            assert_eq!(main_scene(&dir), Some(dir.join("level.ron")));
            let doc = Document::load(&dir.join("level.ron")).unwrap();
            let names: Vec<&str> = doc
                .entities
                .iter()
                .filter_map(|e| e.data.name.as_deref())
                .collect();
            assert!(names.contains(&"Camera"), "{template:?}: {names:?}");
            // 2D scenes are unlit: only the 3D ones get a sun.
            assert_eq!(
                names.contains(&"Sun"),
                template != Template::TwoD,
                "{template:?}: {names:?}"
            );
            let player = doc
                .entities
                .iter()
                .find(|e| e.data.name.as_deref() == Some("Player"));
            if template == Template::Empty {
                assert!(player.is_none());
            } else {
                let script = player.unwrap().data.script.as_ref().unwrap();
                assert_eq!(script.path, "scripts/player.py");
                let code = std::fs::read_to_string(dir.join(&script.path)).unwrap();
                assert!(code.contains("def update(entity: Entity, ctx: Context) -> None:"));
            }
            if template == Template::TwoD {
                // The 2D kit: a solid tile grid, a sprite player with a 2D
                // collider, and a 2D camera following it.
                assert!(crate::doc::scene_is_2d(&doc));
                let has = |f: fn(&automata_core::scene_file::EntityData) -> bool| {
                    doc.entities.iter().any(|e| f(&e.data))
                };
                assert!(has(|d| d.tilemap.as_ref().is_some_and(|m| m.collide)));
                assert!(has(|d| d.sprite.is_some() && d.collider_2d.is_some()));
                assert!(has(|d| d.camera_2d.is_some()
                    && d.camera_follow_2d
                        .as_ref()
                        .is_some_and(|f| f.target == "Player")));
                let code = std::fs::read_to_string(dir.join("scripts/player.py")).unwrap();
                assert!(
                    !code.contains("camera.follow"),
                    "the camera follows by itself"
                );
            }
            // A second time is refused: the folder isn't empty any more.
            assert!(create(&dir, template).unwrap_err().contains("isn't empty"));
        }
    }

    #[test]
    fn the_main_scene_follows_pyproject_then_level_ron_then_the_only_scene() {
        let dir = temp("main");
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(main_scene(&dir), None);
        std::fs::write(dir.join("arena.ron"), "").unwrap();
        std::fs::write(dir.join("build.ron"), "").unwrap();
        assert_eq!(main_scene(&dir), Some(dir.join("arena.ron")));
        std::fs::write(dir.join("level.ron"), "").unwrap();
        assert_eq!(main_scene(&dir), Some(dir.join("level.ron")));
        std::fs::write(
            dir.join("pyproject.toml"),
            "[project]\nname = \"x\"\n\n[tool.oberon]\nscene = \"arena.ron\"  # start here\n",
        )
        .unwrap();
        assert_eq!(main_scene(&dir), Some(dir.join("arena.ron")));
    }
}
