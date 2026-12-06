"""Puck's MCP server: the tools, resources and prompts, and `puck-mcp`.

Run it from an MCP client (Claude Code, Cursor, Codex, VS Code, Claude
Desktop) as ``puck-mcp`` (or ``uvx puck-mcp``) in the folder with your game.
It talks over stdio.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from typing import Annotated, Any, Callable, Literal, TypeVar

from mcp.server.mcpserver import Image, MCPServer
from mcp.server.mcpserver.exceptions import ToolError
from mcp.types import ToolAnnotations
from pydantic import Field

from . import __version__, prompts
from .clients import CLIENTS, client_config
from .core import MAX_FRAMES, MAX_VIEW, Puck, ToolFailure
from .engine import SUPPORTED_PROTOCOLS, EngineError
from .project import Workspace

INSTRUCTIONS = """\
Puck makes and changes games for the AUTOMATA engine (Rust core, Python
gameplay scripts, the Oberon editor). Scenes are files (.ron); entities have
components (transform, mesh_visual, rigid_body, collider_3d, sprite,
tilemap, script, …); behaviour is plain Python scripts with
start(entity, ctx) / update(entity, ctx) attached to entities.

How to work:
1. project_info first. No project? new_project.
2. Learn before guessing: scene_kinds (what add_entity/add_component take),
   component_schema (every field), script_api (the Python API),
   docs_search / docs_read (the manual).
3. Change scenes with the scene tools, never by rewriting .ron text: they
   check every value and keep files valid. Entities can be named by id or
   by name. edit_scene does several changes at once, all or nothing.
4. Write scripts with write_script (it checks them first) and attach them.
5. Verify: run_game plays the scene headless with scripted input and
   reports script errors (file, line), the log, and where every entity
   ended up, plus pictures when there's a GPU. run_tests runs the
   project's tests; check_project finds broken references.
Paths are relative to the project folder; Puck only writes inside it.

The running editor: when the user has Oberon open with its AI link on
(Settings → AI Link), the editor_* tools work on the scene open in it, live:
the user sees each change, and each is a normal undo step (editor_undo).
editor_status says whether one is reachable. With no editor (or no display),
start_editor runs one without a window. Use the editor_* tools while the user
works in Oberon (the file tools would change the file under the open
editor); editor_save writes the scene. editor_play runs the game in the
editor; editor_console reads its log; editor_view shows the view.
"""

Entity = Annotated[
    str | int,
    Field(description="The entity: its name (as in scene_tree) or its numeric id"),
]
Scene = Annotated[str, Field(description="The scene file, relative to the project (like level.ron)")]
Vec3 = Annotated[list[float], Field(min_length=3, max_length=3, description="[x, y, z]")]
Cell = Annotated[list[int], Field(min_length=2, max_length=2, description="[x, y] cell")]

READ = ToolAnnotations(read_only_hint=True, destructive_hint=False, open_world_hint=False)
ADD = ToolAnnotations(read_only_hint=False, destructive_hint=False, open_world_hint=False)
CHANGE = ToolAnnotations(read_only_hint=False, destructive_hint=True, open_world_hint=False)
RUN = ToolAnnotations(read_only_hint=False, destructive_hint=False, idempotent_hint=True, open_world_hint=False)

F = TypeVar("F", bound=Callable[..., Any])


def _guard(fn: Callable[..., Any]) -> Any:
    """Calls `fn`, turning Puck's failures into tool errors the model reads."""
    try:
        return fn()
    except (ToolFailure, EngineError) as e:
        raise ToolError(str(e)) from None


def build_server(puck: Puck) -> MCPServer:
    """The MCP server over `puck`."""
    server = MCPServer(
        "puck",
        title="Puck for AUTOMATA",
        instructions=INSTRUCTIONS,
        version=__version__,
        website_url="https://github.com/x017/automata/tree/main/tools/puck",
    )

    # --- project -----------------------------------------------------------------

    @server.tool(annotations=READ)
    def project_info() -> dict[str, Any]:
        """The current project: name, main scene, scenes, prefabs, scripts, tests,
        asset counts, the engine version, and where the docs come from. Start here."""
        return _guard(puck.project_info)

    @server.tool(annotations=ADD)
    def new_project(
        name: Annotated[str, Field(description="Folder name: letters, digits, '-' and '_'")],
        template: Annotated[
            Literal["3d", "2d", "empty"],
            Field(description="3d: walk and jump around a yard of crates; 2d: a side-on platformer; empty: a sun, a sky and a camera"),
        ] = "3d",
        python_env: Annotated[
            bool,
            Field(description="Make the project's .venv now (completions, tests, type checks); takes a little longer"),
        ] = True,
    ) -> dict[str, Any]:
        """Makes a new, ready-to-play project (scene, player script, tests, build
        settings) in the workspace and makes it the current project."""
        return _guard(lambda: puck.new_project(name, template, python_env))

    @server.tool(annotations=READ)
    def list_files(
        folder: Annotated[str, Field(description="A folder in the project")] = ".",
        pattern: Annotated[str, Field(description="A name pattern, like *.py or *.ron")] = "*",
        limit: Annotated[int, Field(ge=1, le=5000)] = 300,
    ) -> dict[str, Any]:
        """The project's files with their kind (scene, prefab, script, model, image,
        sound…), skipping .venv, build and caches."""
        return _guard(lambda: puck.list_files(folder, pattern, limit))

    @server.tool(annotations=READ)
    def read_file(
        path: Annotated[str, Field(description="A text file in the project")],
        offset: Annotated[int, Field(ge=1, description="First line (1-based)")] = 1,
        limit: Annotated[int, Field(ge=1, le=5000, description="How many lines")] = 400,
    ) -> dict[str, Any]:
        """A text file's lines (scripts, tests, scenes, settings)."""
        return _guard(lambda: puck.read_file(path, offset, limit))

    @server.tool(annotations=ADD)
    def import_asset(
        source: Annotated[str, Field(description="The file to copy in: an absolute path on this computer")],
        folder: Annotated[
            str | None,
            Field(description="Where in the project (default: models/, textures/, sounds/, fonts/ or videos/ by kind)"),
        ] = None,
    ) -> dict[str, Any]:
        """Copies a model (.glb .gltf .obj .fbx), image, sound, font or video into
        the project. A .gltf brings the .bin and textures it names."""
        return _guard(lambda: puck.import_asset(source, folder))

    # --- scenes ------------------------------------------------------------------

    @server.tool(annotations=ADD)
    def new_scene(
        path: Annotated[str, Field(description="The new scene file, like levels/level2.ron")],
        template: Annotated[Literal["empty", "starter"], Field(description="starter: a sun, ground and a cube")] = "empty",
    ) -> dict[str, Any]:
        """Makes a new scene file."""
        return _guard(lambda: puck.new_scene(path, template))

    @server.tool(annotations=READ)
    def scene_tree(scene: Scene) -> dict[str, Any]:
        """Every entity in a scene: id, name, components, position, parent and prefab."""
        return _guard(lambda: puck.scene_tree(scene))

    @server.tool(annotations=READ)
    def scene_kinds() -> dict[str, Any]:
        """The kinds add_entity makes (Cube, Player, Tilemap, Point Light…) and the
        components add_component adds, with the scene data each one adds."""
        return _guard(puck.scene_kinds)

    @server.tool(annotations=READ)
    def component_schema(
        component: Annotated[
            str | None,
            Field(description="One component's scene key (like rigid_body); leave out for all of them"),
        ] = None,
    ) -> dict[str, Any]:
        """The scene format as JSON Schema: every component and field with types,
        ranges, defaults and descriptions. Use it to write edit_entity patches."""
        return _guard(lambda: puck.component_schema(component))

    @server.tool(annotations=READ)
    def inspect_entity(scene: Scene, entity: Entity) -> dict[str, Any]:
        """One entity's full scene data (every component and value), as edit_entity takes it."""
        return _guard(lambda: puck.inspect_entity(scene, entity))

    @server.tool(annotations=ADD)
    def add_entity(
        scene: Scene,
        kind: Annotated[str | None, Field(description="What to make, from scene_kinds (like Cube, Player, Tilemap)")] = None,
        data: Annotated[
            dict[str, Any] | None,
            Field(description="Or full scene data for the entity (as inspect_entity shows)"),
        ] = None,
        name: Annotated[str | None, Field(description="Its name (default: from the kind)")] = None,
        position: Annotated[Vec3 | None, Field(description="Where it goes")] = None,
    ) -> dict[str, Any]:
        """Adds an entity to a scene, from a kind or from scene data. Returns its id and name."""
        return _guard(lambda: puck.add_entity(scene, kind, data, name, position))

    @server.tool(annotations=CHANGE)
    def edit_entity(
        scene: Scene,
        entity: Entity,
        set: Annotated[  # noqa: A002
            dict[str, Any],
            Field(
                description="A JSON merge patch of the entity's scene data: "
                '{"transform": {"position": [0, 2, 0]}, "mesh_visual": {"color": [1, 0, 0, 1]}}. '
                "Objects merge, other values replace, null removes a component."
            ),
        ],
    ) -> dict[str, Any]:
        """Changes an entity's components and values. Every value is checked; a
        mistake names the field. Returns the entity as it is now."""
        return _guard(lambda: puck.edit_entity(scene, entity, set))

    @server.tool(annotations=ADD)
    def duplicate_entity(scene: Scene, entity: Entity) -> dict[str, Any]:
        """Copies an entity (and what is attached to it)."""
        return _guard(lambda: puck.duplicate_entity(scene, entity))

    @server.tool(annotations=CHANGE)
    def remove_entity(scene: Scene, entity: Entity) -> dict[str, Any]:
        """Deletes an entity from a scene."""
        return _guard(lambda: puck.remove_entity(scene, entity))

    @server.tool(annotations=ADD)
    def add_component(
        scene: Scene,
        entity: Entity,
        component: Annotated[str, Field(description="A component from scene_kinds (like Rigidbody, Box Collider, Audio Source)")],
    ) -> dict[str, Any]:
        """Adds a component with its default values (then edit_entity to tune it)."""
        return _guard(lambda: puck.add_component(scene, entity, component))

    @server.tool(annotations=CHANGE)
    def remove_component(scene: Scene, entity: Entity, component: str) -> dict[str, Any]:
        """Removes a component from an entity."""
        return _guard(lambda: puck.remove_component(scene, entity, component))

    @server.tool(annotations=CHANGE)
    def paint_tiles(
        scene: Scene,
        entity: Annotated[str | int, Field(description="The entity with the Tilemap")],
        value: Annotated[int, Field(description="0 erases; n > 0 paints tile n-1 of the tileset; n < 0 auto-tile -n-1")],
        cells: Annotated[list[Cell] | None, Field(description="Cells to paint: [[x, y], …]")] = None,
        from_cell: Annotated[Cell | None, Field(description="Or a rectangle's corner")] = None,
        to_cell: Annotated[Cell | None, Field(description="…and its opposite corner")] = None,
    ) -> dict[str, Any]:
        """Paints a tilemap's cells, a list of them or a rectangle."""
        return _guard(lambda: puck.paint_tiles(scene, entity, value, cells, from_cell, to_cell))

    @server.tool(annotations=CHANGE)
    def sculpt_terrain(
        scene: Scene,
        entity: Annotated[str | int, Field(description="The entity with the Terrain")],
        tool: Annotated[
            Literal["raise", "lower", "smooth", "flatten", "noise", "grass", "rock", "sand", "dirt"],
            Field(description="Sculpt (raise, lower, smooth, flatten, noise) or paint a ground layer"),
        ],
        at: Annotated[list[float], Field(min_length=2, max_length=3, description="Where, in world space: [x, z]")],
        radius: Annotated[float, Field(gt=0, description="Brush radius in metres")] = 4.0,
        strength: Annotated[float, Field(ge=0, le=1)] = 0.5,
        dabs: Annotated[int, Field(ge=1, le=200, description="How many brush dabs; one raises about 2% of the radius")] = 1,
        level: Annotated[float | None, Field(description="flatten: the height to level to (default: the ground's height at `at`)")] = None,
    ) -> dict[str, Any]:
        """Shapes a terrain with the editor's brushes. Returns the new height at `at`."""
        return _guard(lambda: puck.sculpt_terrain(scene, entity, tool, at, radius, strength, dabs, level))

    @server.tool(annotations=ADD)
    def instantiate_prefab(
        scene: Scene,
        prefab: Annotated[str, Field(description="The .prefab file, relative to the project")],
        position: Annotated[Vec3 | None, Field(description="Where (default: where the prefab has it)")] = None,
        name: Annotated[str | None, Field(description="A name for the copy")] = None,
    ) -> dict[str, Any]:
        """Places a copy of a prefab, linked to it so changes to the prefab reach it."""
        return _guard(lambda: puck.instantiate_prefab(scene, prefab, position, name))

    @server.tool(annotations=ADD)
    def make_prefab(
        scene: Scene,
        entity: Entity,
        path: Annotated[str, Field(description="The new .prefab file, like prefabs/crate.prefab")],
    ) -> dict[str, Any]:
        """Saves an entity (and what's attached to it) as a reusable prefab, and
        links the entity to it as its first copy."""
        return _guard(lambda: puck.make_prefab(scene, entity, path))

    @server.tool(annotations=CHANGE)
    def edit_scene(
        scene: Scene,
        calls: Annotated[
            list[dict[str, Any]],
            Field(
                description='Calls in order, each {"method": …, "params": {…}}: entity.create {kind|data, name?, '
                "position?}, entity.edit {id, set}, entity.duplicate {id}, entity.delete {id}, component.add / "
                "component.remove {id, component}, tiles.paint {id, value, cells | from+to}, tiles.move {id, from, to, "
                "by}, terrain.sculpt {id, tool, at, radius?, strength?, dabs?, level?}, prefab.instantiate {path, "
                "position?, name?}, prefab.make {id, path}, entity.inspect {id}, scene.tree {}. An id can be a name."
            ),
        ],
    ) -> dict[str, Any]:
        """Several scene changes in one go, saved only if every one succeeds (the
        first error stops the rest and names the call)."""
        return _guard(lambda: puck.edit_scene(scene, calls))

    # --- scripts ------------------------------------------------------------------

    @server.tool(annotations=READ)
    def script_api(
        name: Annotated[
            str | None,
            Field(description="A class, function or member: Entity, Context, Input.axis, script_api.Entity.transform. Leave out for an overview"),
        ] = None,
    ) -> dict[str, Any]:
        """The engine's Python API with signatures and docs, read from the
        project's own engine. Behaviour scripts get `entity`
        (automata.script_api.Entity) and `ctx` (automata.script_api.Context)."""
        return _guard(lambda: puck.script_api(name))

    @server.tool(annotations=CHANGE)
    def write_script(
        path: Annotated[str, Field(description="The .py file, relative to the project (like scripts/enemy.py)")],
        code: Annotated[str, Field(description="The whole file")],
        attach_scene: Annotated[str | None, Field(description="Attach it to an entity in this scene…")] = None,
        attach_entity: Annotated[str | int | None, Field(description="…this entity (name or id)")] = None,
    ) -> dict[str, Any]:
        """Writes a Python script after checking it: syntax (nothing is written on a
        syntax error), names that aren't in the engine's API, hook parameters
        (start/update/stop take entity, ctx), and type errors from the project's
        basedpyright when it has one. Optionally attaches it to an entity."""
        return _guard(lambda: puck.write_script(path, code, attach_scene, attach_entity))

    @server.tool(annotations=READ)
    def check_script(
        path: Annotated[str, Field(description="The script, relative to the project")],
        code: Annotated[str | None, Field(description="Check this text instead of the file, without writing it")] = None,
    ) -> dict[str, Any]:
        """Checks a script the way write_script does, without writing anything."""
        return _guard(lambda: puck.check_script(path, code))

    # --- checking, running, building ------------------------------------------------

    @server.tool(annotations=READ)
    def check_project() -> dict[str, Any]:
        """Problems in the project: missing files, broken references, scripts and
        build settings, each with its file and entity."""
        return _guard(puck.check_project)

    @server.tool(annotations=RUN)
    def run_tests(
        match: Annotated[str | None, Field(description="Only tests whose names match (a pytest -k expression)")] = None,
        path: Annotated[str | None, Field(description="Only this test file")] = None,
    ) -> dict[str, Any]:
        """Runs the project's tests headless; every test's outcome and failure message."""
        return _guard(lambda: puck.run_tests(match, path))

    @server.tool(annotations=RUN, structured_output=False)
    def run_game(
        scene: Annotated[str | None, Field(description="The scene (default: the project's main scene)")] = None,
        frames: Annotated[int, Field(ge=1, le=MAX_FRAMES, description="How many frames to play (60 a second)")] = 120,
        inputs: Annotated[
            list[dict[str, Any]] | None,
            Field(
                description='Scripted input: [{"frame": 1, "hold": "d", "frames": 60}, {"frame": 30, "tap": "space"}, '
                '{"frame": 40, "down": "mouse_left"}, {"frame": 50, "up": "mouse_left"}, {"frame": 10, "move": [640, 360]}]'
            ),
        ] = None,
        pictures: Annotated[list[int] | None, Field(description="Frames to take a picture at (needs a GPU)")] = None,
        picture_at_end: Annotated[bool, Field(description="Take a picture of the last frame")] = False,
        size: Annotated[str, Field(description="Picture and screen size, WIDTHxHEIGHT")] = "1280x720",
        entities: Annotated[list[str] | None, Field(description="Only report these entities (by name)")] = None,
        log_lines: Annotated[int, Field(ge=0, le=1000, description="How many of the last log lines to show")] = 40,
    ) -> list[Any]:
        """Plays a scene headless with scripted input, then reports: whether a script
        raised (with file, line and frame), the log, and every entity's position,
        rotation, scale and attributes at the end, plus the pictures."""
        report, shots = _guard(lambda: puck.run_game(scene, frames, inputs, pictures, picture_at_end, size, entities, log_lines))
        return [report, *(Image(data=png, format="png") for png in shots)]

    @server.tool(annotations=RUN, structured_output=False)
    def screenshot(
        scene: Annotated[str | None, Field(description="The scene (default: the main scene)")] = None,
        frame: Annotated[int, Field(ge=1, le=MAX_FRAMES, description="Which frame to show")] = 30,
        size: str = "1280x720",
    ) -> list[Any]:
        """A picture of a scene after it has played `frame` frames (needs a GPU;
        without one, says so)."""
        report, shots = _guard(lambda: puck.run_game(scene, frame, None, None, True, size, [], 10))
        if not shots:
            why = next((p.get("error") for p in report.get("pictures", []) if p.get("error")), None)
            return [{"ok": False, "error": report.get("error"), "picture": why or "no picture was taken"}]
        return [{"ok": report.get("ok"), "frame": report.get("frames"), "error": report.get("error")}, Image(data=shots[0], format="png")]

    @server.tool(annotations=RUN)
    def export_game(
        target: Annotated[
            Literal["linux", "windows", "macos", "android", "web", "all"],
            Field(description="The platform to build for"),
        ] = "linux",
    ) -> dict[str, Any]:
        """Builds the game into build/ with the project's build settings; reports
        problems and what was built."""
        return _guard(lambda: puck.export_game(target))

    # --- the running editor ---------------------------------------------------------

    @server.tool(annotations=READ)
    def editor_status() -> dict[str, Any]:
        """Whether a running Oberon editor is reachable over its AI link, and what it
        has open (scene, project, playing), with every call editor_calls takes. When
        none is, says why and how to turn the link on."""
        return _guard(puck.editor_status)

    @server.tool(annotations=RUN)
    def start_editor(
        scene: Annotated[str | None, Field(description="The scene to open (default: the project's main scene)")] = None,
    ) -> dict[str, Any]:
        """Starts Oberon without a window (for machines with no display, or when the
        user isn't running it), for the editor_* tools. Uses the user's editor
        instead when one is already running. It stops when Puck does."""
        return _guard(lambda: puck.start_editor(scene))

    @server.tool(annotations=RUN)
    def stop_editor() -> dict[str, Any]:
        """Stops the editor start_editor started (never one the user opened). Save first."""
        return _guard(puck.stop_editor)

    @server.tool(annotations=READ)
    def editor_scene_tree() -> dict[str, Any]:
        """The scene open in the editor, live: every entity (id, name, parent,
        components), what's selected, unsaved changes, and whether it's playing."""
        return _guard(puck.editor_scene_tree)

    @server.tool(annotations=READ)
    def editor_inspect(entity: Entity) -> dict[str, Any]:
        """One entity in the editor, live: its components and every value."""
        return _guard(lambda: puck.editor_inspect(entity))

    @server.tool(annotations=ADD)
    def editor_select(
        entities: Annotated[list[str | int], Field(description="Entities to select (names or ids); [] clears")],
    ) -> dict[str, Any]:
        """Selects entities in the editor, to show the user what you mean."""
        return _guard(lambda: puck.editor_select(entities))

    @server.tool(annotations=CHANGE)
    def editor_edit_entity(
        entity: Entity,
        set: Annotated[  # noqa: A002
            dict[str, Any],
            Field(description='A merge patch of the entity\'s data, like {"transform": {"position": [0, 1, 0]}}; null removes'),
        ],
    ) -> dict[str, Any]:
        """Changes an entity in the editor, live (one undo step)."""
        return _guard(lambda: puck.editor_edit_entity(entity, set))

    @server.tool(annotations=ADD)
    def editor_add_entity(
        kind: Annotated[str | None, Field(description="What to make, from scene_kinds (Cube, Light, Sprite, …)")] = None,
        name: str | None = None,
        position: Vec3 | None = None,
        data: Annotated[dict[str, Any] | None, Field(description="Component data to start with")] = None,
    ) -> dict[str, Any]:
        """Adds an entity to the scene in the editor, live (one undo step)."""
        return _guard(lambda: puck.editor_add_entity(kind, name, position, data))

    @server.tool(annotations=CHANGE)
    def editor_remove_entity(entity: Entity) -> dict[str, Any]:
        """Deletes an entity (and its children) in the editor (one undo step)."""
        return _guard(lambda: puck.editor_remove_entity(entity))

    @server.tool(annotations=CHANGE)
    def editor_calls(
        calls: Annotated[
            list[dict[str, Any]],
            Field(
                description='Editor link calls in order, like [{"method": "component.add", "params": {"id": "Crate", '
                '"component": "rigid_body"}}, {"method": "tiles.paint", "params": {…}}]. editor_status lists them all'
            ),
        ],
    ) -> dict[str, Any]:
        """Any editor link calls on the running editor (components, tiles, terrain,
        prefabs, duplicating, the camera…), one after another, stopping at the first
        that fails. Each is its own undo step."""
        return _guard(lambda: puck.editor_calls(calls))

    @server.tool(annotations=CHANGE)
    def editor_undo(
        steps: Annotated[int, Field(ge=1, le=100)] = 1,
        redo: Annotated[bool, Field(description="Redo instead")] = False,
    ) -> dict[str, Any]:
        """Undoes (or redoes) changes in the editor, as Ctrl+Z does."""
        return _guard(lambda: puck.editor_undo(steps, redo))

    @server.tool(annotations=CHANGE)
    def editor_save(
        path: Annotated[str | None, Field(description="Save as this file in the editor's project (default: its own)")] = None,
    ) -> dict[str, Any]:
        """Saves the scene open in the editor."""
        return _guard(lambda: puck.editor_save(path))

    @server.tool(annotations=CHANGE)
    def editor_open_scene(
        path: Annotated[str, Field(description="A scene in the editor's project, like levels/level2.ron")],
        discard: Annotated[bool, Field(description="Throw away unsaved changes to the open scene")] = False,
    ) -> dict[str, Any]:
        """Opens another scene in the editor (refused with unsaved changes unless discard)."""
        return _guard(lambda: puck.editor_open_scene(path, discard))

    @server.tool(annotations=RUN)
    def editor_play(
        action: Annotated[
            Literal["start", "pause", "stop", "state"],
            Field(description="start (or resume), pause, stop (back to the scene as it was), or just ask"),
        ] = "start",
    ) -> dict[str, Any]:
        """Plays the game in the editor, as its Play button does. start also says
        where the console is, for editor_console(since=…)."""
        return _guard(lambda: puck.editor_play(action))

    @server.tool(annotations=READ)
    def editor_console(
        since: Annotated[int, Field(ge=0, description="Only lines from this number on (from next or console_since)")] = 0,
        limit: Annotated[int, Field(ge=1, le=500)] = 100,
        level: Annotated[Literal["info", "warn", "error"] | None, Field(description="Only this bad or worse")] = None,
    ) -> dict[str, Any]:
        """The editor's console: script errors, print() output, warnings. next is
        the number to pass as since next time."""
        return _guard(lambda: puck.editor_console(since, limit, level))

    @server.tool(annotations=READ, structured_output=False)
    def editor_view(
        width: Annotated[int | None, Field(ge=16, le=MAX_VIEW)] = None,
        height: Annotated[int | None, Field(ge=16, le=MAX_VIEW)] = None,
        yaw: Annotated[float | None, Field(description="Turn the camera to this yaw (degrees)")] = None,
        pitch: Annotated[float | None, Field(description="Tilt (degrees)")] = None,
        distance: Annotated[float | None, Field(gt=0)] = None,
        target: Vec3 | None = None,
        focus: Annotated[Entity | None, Field(description="Frame this entity")] = None,
        two_d: Annotated[bool | None, Field(description="The 2D view")] = None,
    ) -> list[Any]:
        """A picture of the editor's view (the game while playing), after moving the
        camera if asked. Without a GPU the picture is a wireframe."""
        camera = {
            k: v
            for k, v in (
                ("yaw", yaw),
                ("pitch", pitch),
                ("distance", distance),
                ("target", target),
                ("focus", focus),
                ("two_d", two_d),
            )
            if v is not None
        }
        info, png = _guard(lambda: puck.editor_view(width, height, camera))
        return [info, Image(data=png, format="png")]

    # --- docs ---------------------------------------------------------------------

    @server.tool(annotations=READ)
    def docs_search(
        query: Annotated[str, Field(description="Words to look for, like 'tilemap collision' or 'save game'")],
        limit: Annotated[int, Field(ge=1, le=30)] = 8,
    ) -> dict[str, Any]:
        """Searches the engine's manual (tutorials, guides, the API and Oberon)."""
        return _guard(lambda: puck.docs_search(query, limit))

    @server.tool(annotations=READ)
    def docs_read(page: Annotated[str, Field(description="A page from docs_search, like guides/testing.md")]) -> str:
        """One page of the engine's manual, in full (Markdown)."""
        return _guard(lambda: puck.docs_read(page))

    # --- resources ------------------------------------------------------------------

    @server.resource("automata://docs", mime_type="text/markdown", title="AUTOMATA docs index")
    def docs_index() -> str:
        """What AUTOMATA is, and every documentation page with a summary (llms.txt)."""
        return _guard(puck.docs.index_text)

    @server.resource("automata://docs/{+page}", mime_type="text/markdown", title="AUTOMATA docs page")
    def docs_page(page: str) -> str:
        """One documentation page, like automata://docs/guides/testing.md."""
        return _guard(lambda: puck.docs_read(page))

    @server.resource("automata://schema", mime_type="application/json", title="Scene format (JSON Schema)")
    def schema_all() -> str:
        """Every scene component and field, as JSON Schema."""
        return json.dumps(_guard(puck.component_schema), indent=1)

    @server.resource("automata://schema/{component}", mime_type="application/json", title="One component's schema")
    def schema_one(component: str) -> str:
        """One component's JSON Schema, like automata://schema/rigid_body."""
        return json.dumps(_guard(lambda: puck.component_schema(component)), indent=1)

    @server.resource("automata://api", mime_type="application/json", title="Python API overview")
    def api_overview() -> str:
        """The engine's Python classes and functions, with one-line summaries."""
        return json.dumps(_guard(lambda: puck.script_api(None)), indent=1)

    @server.resource("automata://project", mime_type="application/json", title="The current project")
    def project_resource() -> str:
        """The current project, as project_info gives it."""
        return json.dumps(_guard(puck.project_info), indent=1)

    # --- prompts --------------------------------------------------------------------

    prompts.register(server)
    return server


def main(argv: list[str] | None = None) -> int:
    """`puck-mcp`: serve over stdio (or --check the setup)."""
    parser = argparse.ArgumentParser(
        prog="puck-mcp",
        description="Puck: an MCP server for making games with the AUTOMATA engine. "
        "MCP clients start it; it talks over stdio.",
    )
    parser.add_argument("--project", default=".", help="the folder Puck works in (default: the current folder)")
    parser.add_argument("--oberon", help="the oberon program (default: $PUCK_OBERON, then the PATH)")
    parser.add_argument("--link", help="the editor's link.json (default: $PUCK_LINK, then where Oberon writes it)")
    parser.add_argument("--docs", help="an engine checkout's docs/ folder (default: found, else online)")
    parser.add_argument("--check", action="store_true", help="check the setup, print it as JSON and exit")
    parser.add_argument(
        "--client-config",
        choices=CLIENTS,
        metavar="CLIENT",
        help=f"print how to add Puck to an MCP client ({', '.join(CLIENTS)}) and exit",
    )
    parser.add_argument("--version", action="version", version=f"puck-mcp {__version__}")
    args = parser.parse_args(argv)
    if args.client_config:
        try:
            root = Workspace.open(args.project).root
        except (OSError, ValueError) as e:
            print(f"puck-mcp: {e}", file=sys.stderr)
            return 2
        oberon = args.oberon or os.environ.get("PUCK_OBERON")
        print(client_config(args.client_config, root, oberon), end="")
        return 0
    try:
        puck = Puck.open(args.project, oberon=args.oberon, docs=args.docs, link=args.link)
    except (OSError, ValueError) as e:
        print(f"puck-mcp: {e}", file=sys.stderr)
        return 2
    if args.check:
        info = puck.project_info()
        info["puck"] = {"version": __version__, "protocols": list(SUPPORTED_PROTOCOLS)}
        info["editor"] = puck.editor_status()
        print(json.dumps(info, indent=2))
        return 0 if "error" not in info.get("engine", {}) else 1
    try:
        build_server(puck).run("stdio")
    finally:
        puck.editor.stop_serving()
    return 0


if __name__ == "__main__":  # pragma: no cover
    sys.exit(main())
