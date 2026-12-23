"""Oberon extensions: custom tools, menus, panels and importers, in Python.

An extension is a plain Python file in the project's ``extensions/``
folder. The file declares what it offers with the decorators below;
importing it only records the declarations. Running them is the job of
the runner CLI::

    python -m automata.ext list
    python -m automata.ext run scatter --ask

The runner talks to the open editor over the editor link (Settings ▸
AI Link), so every change an extension makes is a normal undo step.
Tools and importers run today, from the terminal; panels and menu
items are declared now and drawn by the editor host when it lands.

None of the files in this package import the engine — standard-library
Python on purpose, like ``script_api``.
"""

from __future__ import annotations

import hashlib
import importlib.util
import inspect
import types
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Callable, Optional, Union, get_args, get_origin

__all__ = [
    "Context",
    "Decl",
    "ExtensionError",
    "Param",
    "declarations",
    "importer",
    "load_dir",
    "load_file",
    "menu",
    "panel",
    "tool",
]

# A parameter's "no default" marker — a private object, not
# dataclasses.MISSING (which a dataclass field would read as *no default*).
_MISSING = object()


def _scalar(annotation: Any) -> Any:
    """The plain type behind an annotation (``float | None`` → ``float``).

    Returns ``None`` for anything that isn't a scalar type we know how to
    parse: unresolved strings, containers, exotic expressions.
    """
    if annotation is None or annotation is inspect.Parameter.empty:
        return None
    origin = get_origin(annotation)
    if origin is Union or origin is types.UnionType:
        for arg in get_args(annotation):
            if arg is type(None):
                continue
            found = _scalar(arg)
            if found is not None:
                return found
        return None
    if origin is not None:
        return None
    if isinstance(annotation, type):
        return annotation
    return None


def _type_name(t: Any) -> str:
    name = getattr(t, "__name__", None)
    if name:
        return str(name)
    return str(t).replace("typing.", "")


@dataclass(frozen=True)
class Param:
    """One user parameter of a declaration: its name, type and default."""

    name: str
    annotation: Any = None
    default: Any = _MISSING

    @property
    def required(self) -> bool:
        return self.default is _MISSING

    @property
    def type(self) -> Any:
        """The type typed values are parsed with (``str`` when unknown)."""
        default_type = None
        if not self.required and self.default is not None:
            default_type = type(self.default)
        for candidate in (self.annotation, default_type):
            found = _scalar(candidate)
            if found is not None:
                return found
        return str

    @property
    def type_name(self) -> str:
        return _type_name(self.type)


@dataclass(frozen=True)
class Decl:
    """One thing an extension offers the editor."""

    kind: str  # "tool" | "menu" | "panel" | "importer"
    name: str  # the function's name — what `run` matches
    label: str  # the human title
    help: str  # one line (the docstring's first line, by default)
    file: str  # the file it was declared in
    func: Callable[..., Any]
    params: tuple[Param, ...]  # user parameters, ctx left out
    takes_ctx: bool
    menu_path: tuple[str, ...] = ()
    patterns: tuple[str, ...] = ()

    @property
    def runnable(self) -> bool:
        """Whether the runner can invoke it today (menus and panels can't)."""
        return self.kind in ("tool", "importer")

    @property
    def signature(self) -> str:
        """``path, density: float = 0.1`` — the parameters, ctx left out."""
        parts: list[str] = []
        for p in self.params:
            ann = _scalar(p.annotation)
            if p.required:
                parts.append(p.name if ann is None else f"{p.name}: {_type_name(ann)}")
            elif ann is not None:
                parts.append(f"{p.name}: {_type_name(ann)} = {p.default!r}")
            elif p.default is None:
                parts.append(f"{p.name} = None")
            else:
                parts.append(f"{p.name}: {_type_name(type(p.default))} = {p.default!r}")
        return ", ".join(parts)


# The declarations loaded so far, in registration order.
_DECLS: list[Decl] = []
# The file currently being imported (None: not loading one).
_loading: Optional[str] = None


class ExtensionError(RuntimeError):
    """An extension file couldn't be loaded, or a run was misused."""


def declarations() -> tuple[Decl, ...]:
    """Everything registered so far, in registration order."""
    return tuple(_DECLS)


def _reset() -> None:
    """Forget every declaration (used by the tests)."""
    _DECLS.clear()


def _register(
    kind: str,
    func: Callable[..., Any],
    label: str,
    *,
    help: str = "",
    menu_path: tuple[str, ...] = (),
    patterns: tuple[str, ...] = (),
) -> Decl:
    doc = inspect.getdoc(func) or ""
    first = doc.strip().splitlines()[0].strip() if doc.strip() else ""
    params: list[Param] = []
    takes_ctx = False
    for p in inspect.signature(func).parameters.values():
        if p.kind not in (
            inspect.Parameter.POSITIONAL_OR_KEYWORD,
            inspect.Parameter.KEYWORD_ONLY,
        ):
            continue
        if p.name == "ctx":
            takes_ctx = True
            continue
        ann: Any = p.annotation
        if ann is inspect.Parameter.empty:
            ann = None
        elif isinstance(ann, str):
            try:
                ann = inspect.get_annotations(func, eval_str=True).get(p.name, ann)
            except Exception:
                pass  # keep the string; _scalar treats it as unknown
        default = _MISSING if p.default is inspect.Parameter.empty else p.default
        params.append(Param(p.name, ann, default))
    decl = Decl(
        kind=kind,
        name=func.__name__,
        label=label,
        help=help or first,
        file=_loading or getattr(func, "__module__", "<built-in>"),
        func=func,
        params=tuple(params),
        takes_ctx=takes_ctx,
        menu_path=menu_path,
        patterns=patterns,
    )
    _DECLS.append(decl)
    return decl


def tool(label: str, *, help: str = "") -> Callable[[Callable[..., Any]], Callable[..., Any]]:
    """Declare a runnable tool: ``@ext.tool("Scatter rocks")``."""

    def declare(func: Callable[..., Any]) -> Callable[..., Any]:
        _register("tool", func, label, help=help)
        return func

    return declare


def menu(*path: str, help: str = "") -> Callable[[Callable[..., Any]], Callable[..., Any]]:
    """Declare a menu item: ``@ext.menu("Level", "Import CSV…")``.

    Menu items are declared now and drawn by the editor host when it
    lands; the runner can't invoke them yet.
    """
    if not path or not all(isinstance(part, str) and part for part in path):
        raise TypeError("ext.menu needs at least one non-empty path part")

    def declare(func: Callable[..., Any]) -> Callable[..., Any]:
        _register("menu", func, " ▸ ".join(path), help=help, menu_path=path)
        return func

    return declare


def panel(label: str, *, help: str = "") -> Callable[[Callable[..., Any]], Callable[..., Any]]:
    """Declare a dockable panel: ``@ext.panel("Selection stats")``.

    Panels are declared now and drawn by the editor host when it lands;
    the runner can't invoke them yet.
    """

    def declare(func: Callable[..., Any]) -> Callable[..., Any]:
        _register("panel", func, label, help=help)
        return func

    return declare


def importer(
    pattern: str, *more: str, name: str = "", help: str = ""
) -> Callable[[Callable[..., Any]], Callable[..., Any]]:
    """Declare a file importer: ``@ext.importer("*.csv", name="CSV level")``.

    The declared patterns tell the editor which files this extension
    wants; the first parameter (usually ``path``) receives the file.
    """

    def declare(func: Callable[..., Any]) -> Callable[..., Any]:
        _register("importer", func, name or pattern, help=help, patterns=(pattern, *more))
        return func

    return declare


def load_file(path: Path | str) -> list[Decl]:
    """Import one extension file, returning the declarations it added.

    Raises :class:`ExtensionError` — with the file named — when the
    file doesn't import.
    """
    global _loading
    path = Path(path)
    before = len(_DECLS)
    digest = hashlib.sha1(str(path.resolve()).encode()).hexdigest()[:12]
    mod_name = f"oberon_ext_{path.stem}_{digest}"
    spec = importlib.util.spec_from_file_location(mod_name, path)
    if spec is None or spec.loader is None:
        raise ExtensionError(f"{path}: can't be loaded as a Python file")
    module = importlib.util.module_from_spec(spec)
    previous, _loading = _loading, str(path)
    try:
        spec.loader.exec_module(module)
    except Exception as err:
        del _DECLS[before:]
        raise ExtensionError(f"{path}: {err}") from err
    finally:
        _loading = previous
    return _DECLS[before:]


def load_dir(directory: Path | str) -> list[Decl]:
    """Import every ``.py`` file in ``directory``, returning what they declared.

    A folder that doesn't exist declares nothing. Any file that fails
    to import raises :class:`ExtensionError` naming every failure.
    """
    directory = Path(directory)
    if not directory.is_dir():
        return []
    added: list[Decl] = []
    errors: list[str] = []
    for path in sorted(directory.glob("*.py")):
        try:
            added.extend(load_file(path))
        except ExtensionError as err:
            errors.append(str(err))
    if errors:
        raise ExtensionError("\n".join(errors))
    return added


class Context:
    """The extension's window into the open editor (the editor link).

    Every mutating call goes through the link, so it lands as a normal
    undo step; :meth:`call` reaches any link method the
    `editor link <../../oberon/editor-link>` page documents.
    """

    def __init__(
        self,
        client: Any,
        info: Optional[dict] = None,
        name: str = "ext",
    ) -> None:
        self._client = client
        self.info = dict(info) if info else {}
        self.name = name
        self._root: Any = _MISSING

    def call(self, method: str, **params: Any) -> Any:
        """One raw editor-link call; any method, any parameters."""
        return self._client.call(method, **params)

    def log(self, *parts: Any) -> None:
        """Print one line about what the extension is doing."""
        print(f"[{self.name}]", *parts)

    @property
    def scene(self) -> dict:
        """The whole scene tree: scene, dirty, playing, selected, entities."""
        return self.call("scene.tree")

    @property
    def selection(self) -> list:
        """The selected entity ids."""
        return list(self.scene.get("selected") or [])

    def entity(self, entity: Any) -> dict:
        """One entity's full data (an id or a unique name)."""
        return self.call("entity.inspect", id=entity)

    def create(
        self,
        kind: Optional[str] = None,
        name: Optional[str] = None,
        position: Any = None,
        data: Any = None,
    ) -> Any:
        """Create an entity; returns its id."""
        params: dict[str, Any] = {}
        if kind is not None:
            params["kind"] = kind
        if name is not None:
            params["name"] = name
        if position is not None:
            params["position"] = position
        if data is not None:
            params["data"] = data
        return self.call("entity.create", **params)["id"]

    def edit(self, entity: Any, **fields: Any) -> dict:
        """Merge-patch an entity's data (``set=`` on the editor link)."""
        return self.call("entity.edit", id=entity, set=fields)

    def delete(self, entity: Any) -> bool:
        """Delete an entity; whether it existed."""
        return bool(self.call("entity.delete", id=entity).get("deleted"))

    def select(self, entities: Any) -> list:
        """Select entities (ids or names); returns the new selection."""
        if isinstance(entities, (str, int)):
            entities = [entities]
        return list(self.call("scene.select", ids=list(entities)).get("selected") or [])

    def save(self, path: Optional[str] = None) -> Any:
        """Save the open scene (``path``: relative to the project)."""
        params = {} if path is None else {"path": path}
        return self.call("scene.save", **params)

    @property
    def scene_path(self) -> Optional[Path]:
        """Where the open scene lives on disk, when it has been saved."""
        raw = self.info.get("scene")
        return Path(raw) if raw else None

    @property
    def project_root(self) -> Optional[Path]:
        """The project folder (the one with ``build.ron`` above the scene)."""
        if self._root is not _MISSING:
            return self._root
        scene = self.scene_path
        root: Optional[Path] = None
        if scene is not None:
            for folder in scene.parents:
                if (folder / "build.ron").is_file():
                    root = folder
                    break
            if root is None:
                root = scene.parent
        self._root = root
        return root
