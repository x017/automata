"""What Puck's tools do, apart from MCP: one object over the workspace, the
engine and the docs. :mod:`puck.server` wraps each method as a tool.

Every method returns plain data (or raises :class:`ToolFailure` with a
message for the assistant), so it can be tested without an MCP client.
"""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import tempfile
import threading
from pathlib import Path
from typing import Any
from urllib.parse import unquote

from .docs import Docs, DocsError, find_local_docs
from .engine import Engine, EngineError
from .project import ASSET_FOLDERS, PathError, Workspace, check_name, is_project, kind_of
from .scripts import ApiIndex, check_source, type_check

#: `oberon new` templates.
TEMPLATES = ("3d", "2d", "empty")

#: `oberon export` targets.
TARGETS = ("linux", "windows", "macos", "android", "web", "all")

#: Input step actions `run_game` accepts (pictures are its own parameter).
INPUT_ACTIONS = ("hold", "tap", "down", "up", "move")

#: The longest headless run (frames; ten minutes at 60 fps).
MAX_FRAMES = 36_000

#: The most pictures one run takes.
MAX_PICTURES = 8

#: The biggest asset `import_asset` copies (bytes).
MAX_ASSET = 512 * 1024 * 1024

_TIMESTAMP = re.compile(r"^\d{4}-\d\d-\d\dT[\d:.]+Z\s+")
_SIZE = re.compile(r"^(\d{2,5})x(\d{2,5})$")


class ToolFailure(Exception):
    """Something the assistant asked for that couldn't be done, and why."""


class Puck:
    """The workspace, the engine and the docs, with everything the tools do."""

    def __init__(self, workspace: Workspace, engine: Engine, docs: Docs) -> None:
        self.ws = workspace
        self.engine = engine
        self.docs = docs
        self._lock = threading.Lock()
        self._api: ApiIndex | None = None
        self._api_package: Path | None = None
        self._kinds: dict[str, Any] | None = None
        self._schema: dict[str, Any] | None = None

    @classmethod
    def open(cls, folder: str | Path = ".", *, oberon: str | None = None, docs: str | None = None) -> Puck:
        """Puck for `folder`, the `oberon` program and the docs found as documented."""
        ws = Workspace.open(folder)
        return cls(ws, Engine(oberon), Docs(find_local_docs(ws.project, docs)))

    # --- helpers ---------------------------------------------------------------

    def _need_project(self) -> Path:
        if not is_project(self.ws.project):
            raise ToolFailure(f"there's no AUTOMATA project in {self.ws.root} yet; new_project makes one")
        return self.ws.project

    def _json(self, args: list[str], *, cwd: Path | None = None, **kwargs: Any) -> dict[str, Any]:
        try:
            return self.engine.run_json(args, cwd=cwd or self.ws.project, **kwargs)
        except EngineError as e:
            raise ToolFailure(str(e)) from e

    def _path(self, rel: str, **kwargs: Any) -> Path:
        try:
            return self.ws.resolve(rel, **kwargs)
        except PathError as e:
            raise ToolFailure(str(e)) from e

    def scene_calls(
        self, scene: str | None, calls: list[dict[str, Any]], *, new: str | None = None
    ) -> list[Any]:
        """Runs editor-link calls on a scene file with `oberon scene`, all or
        nothing; returns each call's result."""
        args = ["scene"]
        if scene is not None:
            path = self._path(scene, suffixes=(".ron", ".prefab"), exists=new is None)
            if new is not None and path.exists():
                raise ToolFailure(f"{scene} already exists")
            args.append(str(path))
        if new is not None:
            args += ["--new", new]
        with self._lock:
            answer = self._json(args, stdin=json.dumps(calls))
        if not answer.get("ok"):
            error = answer.get("error") or {}
            where = ""
            if len(calls) > 1 and "call" in error:
                where = f" (call {error['call']}, {error.get('method')}; nothing was saved)"
            raise ToolFailure(f"{error.get('message', 'the scene call failed')}{where}")
        return list(answer.get("results", []))

    def _one(self, scene: str, method: str, params: dict[str, Any]) -> Any:
        return self.scene_calls(scene, [{"method": method, "params": params}])[0]

    def _abs(self, rel: str, suffixes: tuple[str, ...], *, exists: bool) -> str:
        return str(self._path(rel, suffixes=suffixes, exists=exists))

    # --- project ---------------------------------------------------------------

    def project_info(self) -> dict[str, Any]:
        """The project, the engine version and where the docs come from."""
        info = self.ws.info()
        try:
            version = self.engine.version()
            info["engine"] = {k: version.get(k) for k in ("name", "version", "protocol")} | {"path": self.engine.command}
        except EngineError as e:
            info["engine"] = {"error": str(e)}
        info["docs"] = self.docs.source
        return info

    def new_project(self, name: str, template: str = "3d", python_env: bool = True) -> dict[str, Any]:
        """`oberon new NAME` inside the workspace; the new project becomes current."""
        try:
            check_name(name, "the project name")
        except PathError as e:
            raise ToolFailure(str(e)) from e
        if template not in TEMPLATES:
            raise ToolFailure(f"template is one of {', '.join(TEMPLATES)}")
        if is_project(self.ws.root):
            raise ToolFailure(
                f"{self.ws.root} is already a project; Puck makes new projects inside the folder it was started in,"
                " so start it in a parent folder to make another"
            )
        target = self.ws.root / name
        if target.exists():
            raise ToolFailure(f"{name} already exists in {self.ws.root}")
        args = ["new", name, "--template", template] + ([] if python_env else ["--no-venv"])
        try:
            out = self.engine.run(args, cwd=self.ws.root, timeout=900)
        except EngineError as e:
            raise ToolFailure(str(e)) from e
        if out.code != 0 or not is_project(target):
            raise ToolFailure(f"oberon new failed (exit {out.code}):\n{out.tail()}")
        self.ws.project = target.resolve()
        self._api = None
        info = self.ws.info()
        info["made_with"] = f"oberon {' '.join(args)}"
        return info

    def list_files(self, folder: str = ".", pattern: str = "*", limit: int = 300) -> dict[str, Any]:
        """Files in the project, with their kinds."""
        try:
            files, cut = self.ws.files(folder, pattern or "*", max(1, min(limit, 5000)))
        except PathError as e:
            raise ToolFailure(str(e)) from e
        return {"folder": folder, "files": files, "more": cut}

    def read_file(self, path: str, offset: int = 1, limit: int = 400) -> dict[str, Any]:
        """A text file's lines."""
        try:
            return self.ws.read_text(path, offset, limit)
        except PathError as e:
            raise ToolFailure(str(e)) from e

    def import_asset(self, source: str, folder: str | None = None) -> dict[str, Any]:
        """Copies a model, texture, sound, font or video into the project (a
        .gltf with the .bin and textures it names)."""
        self._need_project()
        src = Path(source).expanduser()
        if not src.is_file():
            raise ToolFailure(f"there's no file at {source}")
        kind = kind_of(src)
        if kind not in ASSET_FOLDERS:
            raise ToolFailure(
                f"{src.name} is a {kind} file; import_asset takes models (.glb .gltf .obj .fbx), images,"
                " sounds, fonts and videos"
            )
        if src.stat().st_size > MAX_ASSET:
            raise ToolFailure(f"{src.name} is bigger than {MAX_ASSET // (1024 * 1024)} MB")
        dest_dir = self._path(folder or ASSET_FOLDERS[kind])
        files = [src]
        if src.suffix.lower() == ".gltf":
            files += _gltf_parts(src)
        copied = []
        for f in files:
            rel = f.relative_to(src.parent)
            dest = dest_dir / rel
            if not self.ws.inside(dest):
                raise ToolFailure(f"{rel} would land outside the project")
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(f, dest)
            copied.append(self.ws.rel(dest))
        return {"imported": copied, "kind": kind, "use": copied[0]}

    # --- scenes ----------------------------------------------------------------

    def new_scene(self, path: str, template: str = "empty") -> dict[str, Any]:
        """A new scene file: empty, or the starter (a sun, ground and a cube)."""
        self._need_project()
        if template not in ("empty", "starter"):
            raise ToolFailure("template is empty or starter")
        return {"scene": path, **self.scene_calls(path, [{"method": "scene.tree"}], new=template)[0]}

    def scene_tree(self, scene: str) -> dict[str, Any]:
        """Every entity in a scene: id, name, components, position."""
        return self._one(scene, "scene.tree", {})

    def scene_kinds(self) -> dict[str, Any]:
        """What add_entity makes and what add_component adds."""
        kinds = self._kinds
        if kinds is None:
            kinds = self._kinds = self.scene_calls(None, [{"method": "scene.kinds"}])[0]
        return kinds

    def component_schema(self, component: str | None = None) -> dict[str, Any]:
        """The scene format as JSON Schema: every component, or one."""
        if component:
            return self._json(["schema", component])
        schema = self._schema
        if schema is None:
            schema = self._schema = self._json(["schema"])
        return schema

    def inspect_entity(self, scene: str, entity: str | int) -> dict[str, Any]:
        """One entity's full scene data."""
        return self._one(scene, "entity.inspect", {"id": entity})

    def add_entity(
        self,
        scene: str,
        kind: str | None = None,
        data: dict[str, Any] | None = None,
        name: str | None = None,
        position: list[float] | None = None,
    ) -> dict[str, Any]:
        """A new entity, from a kind (like Cube) or full scene data."""
        if (kind is None) == (data is None):
            raise ToolFailure("give a kind (scene_kinds lists them) or data (an entity's scene data), not both")
        params: dict[str, Any] = {"kind": kind} if kind is not None else {"data": data}
        if name is not None:
            params["name"] = name
        if position is not None:
            params["position"] = position
        return self._one(scene, "entity.create", params)

    def edit_entity(self, scene: str, entity: str | int, set: dict[str, Any]) -> dict[str, Any]:  # noqa: A002
        """Changes an entity with a JSON merge patch of its scene data."""
        return self._one(scene, "entity.edit", {"id": entity, "set": set})

    def duplicate_entity(self, scene: str, entity: str | int) -> dict[str, Any]:
        """A copy of an entity (and what rides on it)."""
        return self._one(scene, "entity.duplicate", {"id": entity})

    def remove_entity(self, scene: str, entity: str | int) -> dict[str, Any]:
        """Deletes an entity."""
        return self._one(scene, "entity.delete", {"id": entity})

    def add_component(self, scene: str, entity: str | int, component: str) -> dict[str, Any]:
        """Adds a component with its defaults."""
        return self._one(scene, "component.add", {"id": entity, "component": component})

    def remove_component(self, scene: str, entity: str | int, component: str) -> dict[str, Any]:
        """Removes a component."""
        return self._one(scene, "component.remove", {"id": entity, "component": component})

    def paint_tiles(
        self,
        scene: str,
        entity: str | int,
        value: int,
        cells: list[list[int]] | None = None,
        from_cell: list[int] | None = None,
        to_cell: list[int] | None = None,
    ) -> dict[str, Any]:
        """Paints a tilemap's cells (a list, or a rectangle)."""
        params: dict[str, Any] = {"id": entity, "value": value}
        if cells is not None:
            params["cells"] = cells
        elif from_cell is not None and to_cell is not None:
            params["from"], params["to"] = from_cell, to_cell
        else:
            raise ToolFailure("give cells ([[x, y], …]) or a rectangle (from_cell and to_cell)")
        return self._one(scene, "tiles.paint", params)

    def sculpt_terrain(
        self,
        scene: str,
        entity: str | int,
        tool: str,
        at: list[float],
        radius: float = 4.0,
        strength: float = 0.5,
        dabs: int = 1,
        level: float | None = None,
    ) -> dict[str, Any]:
        """Brush dabs on a terrain: sculpt, or paint its ground layers."""
        params: dict[str, Any] = {"id": entity, "tool": tool, "at": at, "radius": radius, "strength": strength, "dabs": dabs}
        if level is not None:
            params["level"] = level
        return self._one(scene, "terrain.sculpt", params)

    def instantiate_prefab(
        self, scene: str, prefab: str, position: list[float] | None = None, name: str | None = None
    ) -> dict[str, Any]:
        """A linked copy of a prefab in the scene."""
        params: dict[str, Any] = {"path": self._abs(prefab, (".prefab", ".ron"), exists=True)}
        if position is not None:
            params["position"] = position
        if name is not None:
            params["name"] = name
        return self._one(scene, "prefab.instantiate", params)

    def make_prefab(self, scene: str, entity: str | int, path: str) -> dict[str, Any]:
        """Saves an entity (and what rides on it) as a prefab and links it."""
        out = self._one(scene, "prefab.make", {"id": entity, "path": self._abs(path, (".prefab",), exists=False)})
        out["path"] = self.ws.rel(Path(out["path"]))
        return out

    def edit_scene(self, scene: str, calls: list[dict[str, Any]]) -> dict[str, Any]:
        """Several editor-link calls on one scene, saved only if all succeed."""
        if not calls:
            raise ToolFailure("give at least one call")
        fixed = []
        for i, call in enumerate(calls):
            if not isinstance(call, dict) or not isinstance(call.get("method"), str):
                raise ToolFailure(f"call {i} needs a \"method\" (and usually \"params\")")
            params = dict(call.get("params") or {})
            if call["method"] in ("prefab.instantiate", "prefab.make") and isinstance(params.get("path"), str):
                must_exist = call["method"] == "prefab.instantiate"
                params["path"] = self._abs(params["path"], (".prefab", ".ron") if must_exist else (".prefab",), exists=must_exist)
            fixed.append({"method": call["method"], "params": params})
        return {"results": self.scene_calls(scene, fixed)}

    # --- scripts ---------------------------------------------------------------

    def api(self) -> ApiIndex:
        """The engine's Python API, from the project's own `automata` package."""
        if self._api is None:
            package = self._find_package()
            self._api = ApiIndex(package)
            self._api_package = package
        return self._api

    def _find_package(self) -> Path:
        probe = "import automata, os; print(os.path.dirname(automata.__file__))"
        if is_project(self.ws.project):
            try:
                out = self.engine.run(["python", "-c", probe], cwd=self.ws.project, timeout=120)
                path = Path(out.stdout.strip().splitlines()[-1]) if out.code == 0 and out.stdout.strip() else None
                if path is not None and (path / "__init__.py").exists():
                    return path
            except EngineError:
                pass
        try:
            done = subprocess.run(
                [os.environ.get("PUCK_PYTHON", "python3"), "-c", probe], capture_output=True, text=True, timeout=60, check=False
            )
            if done.returncode == 0 and (Path(done.stdout.strip()) / "__init__.py").exists():
                return Path(done.stdout.strip())
        except (OSError, subprocess.TimeoutExpired):
            pass
        raise ToolFailure(
            "can't find the engine's Python package (automata): run `oberon setup` in the project to give it a .venv"
        )

    def script_api(self, name: str | None = None) -> dict[str, Any]:
        """The engine's Python API: an overview, or one name in full."""
        api = self.api()
        return api.lookup(name) if name else api.overview()

    def check_script(self, path: str, code: str | None = None) -> dict[str, Any]:
        """Problems in a script (the file, or `code` as if it were that file)."""
        file = self._path(path, suffixes=(".py",), exists=code is None)
        text = code if code is not None else file.read_text(encoding="utf-8")
        problems = check_source(text, path, self._api_or_none())
        note = None
        if code is None and not any(p["source"] == "python" for p in problems):
            typed, note = type_check(self._need_project(), file)
            problems += typed
        return _problems(path, problems, note)

    def write_script(
        self, path: str, code: str, attach_scene: str | None = None, attach_entity: str | int | None = None
    ) -> dict[str, Any]:
        """Writes a Python script after checking it; attaches it to an entity when asked."""
        self._need_project()
        file = self._path(path, suffixes=(".py",))
        problems = check_source(code, path, self._api_or_none())
        if any(p["source"] == "python" for p in problems):
            out = _problems(path, problems, None)
            out["written"] = False
            out["hint"] = "Nothing was written: fix the syntax error first."
            return out
        if (attach_scene is None) != (attach_entity is None):
            raise ToolFailure("to attach the script, give both attach_scene and attach_entity")
        with self._lock:
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text(code if code.endswith("\n") else code + "\n", encoding="utf-8")
        typed, note = type_check(self.ws.project, file)
        out = _problems(path, problems + typed, note)
        out["written"] = True
        if attach_scene is not None:
            scene_file = self._path(attach_scene, suffixes=(".ron", ".prefab"), exists=True)
            rel = Path(os.path.relpath(file, scene_file.parent)).as_posix()
            self._one(attach_scene, "entity.edit", {"id": attach_entity, "set": {"script": {"path": rel}}})
            out["attached"] = {"scene": attach_scene, "entity": attach_entity, "script_path": rel}
        return out

    def _api_or_none(self) -> ApiIndex | None:
        try:
            return self.api()
        except ToolFailure:
            return None

    # --- checking, running, building ---------------------------------------------

    def check_project(self) -> dict[str, Any]:
        """The project's problems (missing files, bad references, build settings)."""
        self._need_project()
        return self._json(["export", "check", "--json"], timeout=300)

    def run_tests(self, match: str | None = None, path: str | None = None) -> dict[str, Any]:
        """The project's tests, run headless."""
        self._need_project()
        args = ["test"]
        if path:
            args.append(self.ws.rel(self._path(path, exists=True)))
        if match:
            args += ["-k", match]
        report = self._json([*args, "--json"], timeout=1800)
        failed = [t for t in report.get("tests", []) if t.get("outcome") not in ("passed", "skipped")]
        if len(report.get("tests", [])) > 60:
            report["tests"] = failed + [{"note": f"{report.get('passed', 0)} passing tests not listed"}]
        return report

    def run_game(
        self,
        scene: str | None = None,
        frames: int = 120,
        inputs: list[dict[str, Any]] | None = None,
        pictures: list[int] | None = None,
        picture_at_end: bool = False,
        size: str = "1280x720",
        entities: list[str] | None = None,
        log_lines: int = 40,
    ) -> tuple[dict[str, Any], list[bytes]]:
        """Plays a scene headless with scripted input; returns the report and
        the pictures taken (PNG bytes)."""
        self._need_project()
        if not 1 <= frames <= MAX_FRAMES:
            raise ToolFailure(f"frames must be 1 to {MAX_FRAMES}")
        if not _SIZE.match(size):
            raise ToolFailure("size is WIDTHxHEIGHT, like 1280x720")
        pictures = sorted(set(pictures or []))
        if len(pictures) + int(picture_at_end) > MAX_PICTURES:
            raise ToolFailure(f"at most {MAX_PICTURES} pictures a run")
        if any(not 1 <= f <= frames for f in pictures):
            raise ToolFailure("picture frames must be within the run (1 to frames)")
        steps = [_input_step(i, s, frames) for i, s in enumerate(inputs or [])]
        tmp = Path(tempfile.mkdtemp(prefix="puck-run-"))
        try:
            steps += [{"frame": f, "screenshot": str(tmp / f"frame-{f}.png")} for f in pictures]
            args = ["run"]
            if scene:
                args.append(self._abs(scene, (".ron",), exists=True))
            args += ["--frames", str(frames), "--size", size, "--json"]
            if steps:
                (tmp / "input.json").write_text(json.dumps(steps), encoding="utf-8")
                args += ["--input", str(tmp / "input.json")]
            if picture_at_end:
                args += ["--screenshot", str(tmp / "end.png")]
            report = self._json(args, timeout=max(120.0, frames / 20))
            shown = [
                Path(p["path"]).read_bytes()
                for p in report.get("screenshots", [])
                if p.get("ok") and Path(p.get("path", "")).is_file()
            ]
        finally:
            shutil.rmtree(tmp, ignore_errors=True)
        return _summarise(report, entities, log_lines), shown

    def export_game(self, target: str = "linux") -> dict[str, Any]:
        """Builds the game for a platform into build/."""
        self._need_project()
        if target not in TARGETS:
            raise ToolFailure(f"target is one of {', '.join(TARGETS)}")
        return self._json(["export", "--target", target, "--json"], timeout=3600)

    # --- docs ------------------------------------------------------------------

    def docs_search(self, query: str, limit: int = 8) -> dict[str, Any]:
        """Pages of the engine's docs that match."""
        try:
            return self.docs.search(query, max(1, min(limit, 30)))
        except DocsError as e:
            raise ToolFailure(str(e)) from e

    def docs_read(self, page: str) -> str:
        """One docs page in full."""
        try:
            return self.docs.read(page)
        except DocsError as e:
            raise ToolFailure(str(e)) from e


# --- helpers ---------------------------------------------------------------------


def _problems(path: str, problems: list[dict[str, Any]], note: str | None) -> dict[str, Any]:
    problems.sort(key=lambda p: (p["line"], p["column"]))
    out: dict[str, Any] = {
        "path": path,
        "ok": not any(p["severity"] == "error" for p in problems),
        "errors": sum(p["severity"] == "error" for p in problems),
        "warnings": sum(p["severity"] == "warning" for p in problems),
        "problems": problems[:100],
    }
    if note:
        out["note"] = note
    return out


def _input_step(index: int, step: Any, frames: int) -> dict[str, Any]:
    if not isinstance(step, dict):
        raise ToolFailure(f"inputs[{index}] must be an object like {{\"frame\": 1, \"hold\": \"d\", \"frames\": 60}}")
    frame = step.get("frame")
    if not isinstance(frame, int) or not 1 <= frame <= frames:
        raise ToolFailure(f"inputs[{index}].frame must be a whole number from 1 to {frames}")
    actions = [a for a in INPUT_ACTIONS if a in step]
    if len(actions) != 1:
        raise ToolFailure(f"inputs[{index}] needs exactly one of {', '.join(INPUT_ACTIONS)}")
    unknown = set(step) - {"frame", "frames", *INPUT_ACTIONS}
    if unknown:
        raise ToolFailure(f"inputs[{index}] has unknown keys {sorted(unknown)} (pictures go in `pictures`)")
    return dict(step)


def _summarise(report: dict[str, Any], names: list[str] | None, log_lines: int) -> dict[str, Any]:
    log = []
    for line in report.get("log", []):
        text = _TIMESTAMP.sub("", str(line.get("text", "")))
        if "automata_core::app:" in text and line.get("level") == "info":
            continue  # start-up and shut-down chatter
        log.append({"level": line.get("level"), "text": text[:2000]})
    shown_log = log[-max(0, log_lines) :] if log_lines else []
    entities = report.get("entities") or {}
    if names is not None:
        entities = {n: entities[n] for n in names if n in entities}
    kept = dict(list(entities.items())[:60])
    pictures = []
    for p in report.get("screenshots", []):
        pic = {"frame": p.get("frame"), "ok": bool(p.get("ok"))}
        if p.get("error"):
            pic["error"] = p["error"]
        pictures.append(pic)
    out = {
        "ok": report.get("ok"),
        "scene": report.get("scene"),
        "frames": report.get("frames"),
        "ended": report.get("ended"),
        "seconds": report.get("seconds"),
        "error": report.get("error"),
        "log": shown_log,
        "log_lines_hidden": max(0, len(log) - len(shown_log)),
        "entities_frame": report.get("entities_frame"),
        "entities": kept,
    }
    if len(entities) > len(kept):
        out["entities_hidden"] = len(entities) - len(kept)
    if names:
        missing = [n for n in names if n not in entities]
        if missing:
            out["entities_not_found"] = missing
    if pictures:
        out["pictures"] = pictures
    return out


def _gltf_parts(src: Path) -> list[Path]:
    """The files a .gltf names (buffers and images), next to it or below."""
    try:
        data = json.loads(src.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as e:
        raise ToolFailure(f"{src.name} isn't readable glTF JSON: {e}") from e
    parts = []
    for item in [*data.get("buffers", []), *data.get("images", [])]:
        uri = item.get("uri") if isinstance(item, dict) else None
        if not uri or uri.startswith("data:") or "://" in uri:
            continue
        part = (src.parent / unquote(uri)).resolve()
        try:
            part.relative_to(src.parent.resolve())
        except ValueError:
            raise ToolFailure(f"{src.name} names {uri}, outside its folder; copy it by hand") from None
        if not part.is_file():
            raise ToolFailure(f"{src.name} names {uri}, which isn't there")
        parts.append(part)
    return parts
