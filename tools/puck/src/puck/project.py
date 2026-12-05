"""The folder Puck works in, and the project inside it.

Puck writes only inside its **workspace**: the folder it was started in (or
``--project``). The **project** is the AUTOMATA project tools act on: the
workspace itself when it is one, a project folder directly inside it, or the
one `new_project` just made. Every path a tool takes is relative to the
project, and is refused if it would land outside the workspace (``..``,
absolute paths elsewhere, symlinks pointing out).
"""

from __future__ import annotations

import re
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Iterator

#: Files that make a folder an AUTOMATA project (what `oberon` looks for).
PROJECT_MARKERS = ("build.ron", "pyproject.toml", ".venv")

#: Folders listings skip.
SKIP_DIRS = frozenset(
    {".venv", "venv", "build", "dist", "__pycache__", ".git", ".oberon", ".pytest_cache",
     ".ruff_cache", ".mypy_cache", "node_modules", ".idea", ".vscode"}
)

#: File kinds by extension (`.ron` is told apart by its contents).
KINDS = {
    ".prefab": "prefab",
    ".py": "script",
    ".pyi": "script",
    ".glb": "model",
    ".gltf": "model",
    ".obj": "model",
    ".fbx": "model",
    ".bin": "model data",
    ".png": "image",
    ".jpg": "image",
    ".jpeg": "image",
    ".webp": "image",
    ".ktx2": "image",
    ".hdr": "image",
    ".wav": "sound",
    ".ogg": "sound",
    ".mp3": "sound",
    ".flac": "sound",
    ".ttf": "font",
    ".otf": "font",
    ".mp4": "video",
    ".webm": "video",
    ".json": "data",
    ".toml": "config",
    ".md": "text",
    ".txt": "text",
}

#: Asset files `import_asset` copies in, and the folder each kind goes to.
ASSET_FOLDERS = {
    "model": "models",
    "image": "textures",
    "sound": "sounds",
    "font": "fonts",
    "video": "videos",
}

#: The biggest file `read_file` returns (bytes).
MAX_READ = 256 * 1024

try:  # Python 3.11+
    import tomllib
except ModuleNotFoundError:  # pragma: no cover - Python 3.10
    tomllib = None  # type: ignore[assignment]

_NAME = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_\-]{0,63}$")


class PathError(ValueError):
    """A path a tool can't use: outside the workspace, missing, or the wrong kind."""


def is_project(folder: Path) -> bool:
    """Whether `folder` has one of :data:`PROJECT_MARKERS`."""
    return any((folder / marker).exists() for marker in PROJECT_MARKERS)


def check_name(name: str, what: str = "name") -> str:
    """A plain folder or file name: letters, digits, `-` and `_`."""
    if not _NAME.match(name):
        raise PathError(f"{what} must be letters, digits, '-' and '_' (up to 64), like my_game; not {name!r}")
    return name


def kind_of(path: Path) -> str:
    """What sort of file `path` is: scene, prefab, script, model, image, sound…"""
    ext = path.suffix.lower()
    if ext == ".ron":
        name = path.name
        if name == "build.ron":
            return "build settings"
        try:
            head = path.read_text(encoding="utf-8", errors="replace")[:4096]
        except OSError:
            return "ron"
        return "scene" if "entities:" in head else "ron"
    return KINDS.get(ext, "other")


@dataclass
class Workspace:
    """Puck's folder, and the project tools act on."""

    root: Path
    project: Path

    @classmethod
    def open(cls, folder: str | Path) -> Workspace:
        """The workspace at `folder`, with its project found as described above."""
        root = Path(folder).expanduser().resolve()
        if not root.is_dir():
            raise PathError(f"{root} isn't a folder")
        project = root
        if not is_project(root):
            inside = [d for d in sorted(root.iterdir()) if d.is_dir() and d.name not in SKIP_DIRS and is_project(d)]
            if len(inside) == 1:
                project = inside[0]
        return cls(root, project)

    # --- paths ---------------------------------------------------------------

    def inside(self, path: Path) -> bool:
        """Whether `path` (resolved, symlinks followed) is in the workspace."""
        try:
            path.resolve().relative_to(self.root)
        except ValueError:
            return False
        return True

    def resolve(self, rel: str, *, exists: bool = False, suffixes: tuple[str, ...] = ()) -> Path:
        """The project path `rel` names, refused when it leaves the workspace.

        `exists`: it must be there. `suffixes`: allowed file extensions.
        """
        if not isinstance(rel, str) or not rel.strip() or "\x00" in rel:
            raise PathError("needs a path, relative to the project (like scenes/level.ron)")
        given = Path(rel.strip())
        path = given if given.is_absolute() else self.project / given
        if not self.inside(path):
            raise PathError(f"{rel} is outside the project folder; Puck only works inside {self.root}")
        if suffixes and path.suffix.lower() not in suffixes:
            raise PathError(f"{rel} must end in {' or '.join(suffixes)}")
        if exists and not path.exists():
            raise PathError(f"there's no {rel} in the project (list_files shows what there is)")
        return path.resolve() if path.exists() else path

    def rel(self, path: Path) -> str:
        """`path` relative to the project, with forward slashes."""
        try:
            return path.resolve().relative_to(self.project.resolve()).as_posix()
        except ValueError:
            return path.as_posix()

    # --- what's in the project ----------------------------------------------

    def files(self, folder: str = ".", pattern: str = "*", limit: int = 500) -> tuple[list[dict[str, Any]], bool]:
        """Files under `folder` matching `pattern` (a glob on the name), skipping
        tool folders. Returns them and whether the list was cut at `limit`."""
        base = self.resolve(folder, exists=True)
        if not base.is_dir():
            raise PathError(f"{folder} isn't a folder")
        out: list[dict[str, Any]] = []
        for path in _walk(base):
            if not path.match(pattern):
                continue
            if len(out) >= limit:
                return out, True
            out.append({"path": self.rel(path), "kind": kind_of(path), "bytes": path.stat().st_size})
        return out, False

    def read_text(self, rel: str, offset: int = 1, limit: int = 2000) -> dict[str, Any]:
        """A text file's lines `offset`.. (1-based), at most `limit` of them."""
        path = self.resolve(rel, exists=True)
        if path.is_dir():
            raise PathError(f"{rel} is a folder (list_files shows what's in it)")
        if path.stat().st_size > MAX_READ * 16:
            raise PathError(f"{rel} is too big to read ({path.stat().st_size} bytes)")
        data = path.read_bytes()
        if b"\x00" in data[:8192]:
            raise PathError(f"{rel} isn't a text file ({kind_of(path)})")
        lines = data.decode("utf-8", errors="replace").splitlines()
        start = max(offset, 1) - 1
        chunk = lines[start : start + max(limit, 1)]
        text = "\n".join(chunk)
        if len(text) > MAX_READ:
            text = text[:MAX_READ]
        return {
            "path": self.rel(path),
            "lines": len(lines),
            "from": start + 1,
            "to": start + len(chunk),
            "more": start + len(chunk) < len(lines),
            "text": text,
        }

    def info(self) -> dict[str, Any]:
        """The project's name, main scene, scenes, scripts, tests and settings."""
        project = self.project
        if not is_project(project):
            return {
                "project": None,
                "workspace": str(self.root),
                "hint": "There's no AUTOMATA project here yet: new_project makes one.",
            }
        name, main_scene = project.name, None
        pyproject = project / "pyproject.toml"
        if pyproject.exists():
            name, main_scene = _pyproject_name_and_scene(pyproject, name)
        build = project / "build.ron"
        if build.exists():
            text = build.read_text(encoding="utf-8", errors="replace")
            if m := re.search(r'\bname:\s*"([^"]*)"', text):
                name = m.group(1) or name
            if main_scene is None and (m := re.search(r'start_scene:\s*Some\("([^"]*)"\)', text)):
                main_scene = m.group(1)
        files, cut = self.files(limit=5000)
        by_kind: dict[str, list[str]] = {}
        for f in files:
            by_kind.setdefault(f["kind"], []).append(f["path"])
        return {
            "project": str(project),
            "workspace": str(self.root),
            "name": name,
            "main_scene": main_scene,
            "scenes": by_kind.get("scene", []),
            "prefabs": by_kind.get("prefab", []),
            "scripts": [p for p in by_kind.get("script", []) if not p.startswith("tests/")],
            "tests": [p for p in by_kind.get("script", []) if p.startswith("tests/")],
            "assets": {k: len(by_kind.get(k, [])) for k in ("model", "image", "sound", "font", "video")},
            "has_venv": (project / ".venv").exists(),
            "has_build_settings": build.exists(),
            "files_listed": len(files),
            "more_files": cut,
        }


def _walk(base: Path) -> Iterator[Path]:
    """Files under `base`, sorted, skipping :data:`SKIP_DIRS`."""
    for entry in sorted(base.iterdir(), key=lambda p: (p.is_dir(), p.name.lower())):
        if entry.is_dir():
            if entry.name not in SKIP_DIRS and not entry.is_symlink():
                yield from _walk(entry)
        elif entry.is_file():
            yield entry


def _pyproject_name_and_scene(path: Path, name: str) -> tuple[str, str | None]:
    """`[project] name` and `[tool.oberon] scene` from a pyproject.toml."""
    try:
        text = path.read_text(encoding="utf-8")
    except OSError:
        return name, None
    if tomllib is not None:
        try:
            data = tomllib.loads(text)
        except tomllib.TOMLDecodeError:
            return name, None
        scene = data.get("tool", {}).get("oberon", {}).get("scene")
        return str(data.get("project", {}).get("name", name)), scene if isinstance(scene, str) else None
    section, scene = "", None
    for line in text.splitlines():
        line = line.strip()
        if line.startswith("["):
            section = line
        elif m := re.match(r'(name|scene)\s*=\s*"([^"]*)"', line):
            if section == "[project]" and m.group(1) == "name":
                name = m.group(2)
            elif section == "[tool.oberon]" and m.group(1) == "scene":
                scene = m.group(2)
    return name, scene
