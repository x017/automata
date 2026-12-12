"""Game scripts: the engine's Python API as a searchable index, and checks.

The index is read (never imported) from the installed ``automata``
package's source and stubs, so it always matches the engine the project
uses: classes, functions, methods and properties with their signatures and
docs. Checks find what an assistant gets wrong most: syntax errors, names
that aren't in the API (``at.Sprite2D``), and hooks with the wrong
parameters. When the project's ``.venv`` has basedpyright (``oberon new``
installs it), its type errors are added too.
"""

from __future__ import annotations

import ast
import difflib
import json
import os
import subprocess
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Iterable

#: Source files of the ``automata`` package that make up its API, by module.
API_FILES = {
    "automata": ("__init__.py", "_core.pyi", "enums.py", "headless.py"),
    "automata.script_api": ("script_api.py",),
}

#: Behaviour-script hooks and the parameters Oberon passes them.
HOOKS = {"start": 2, "update": 2, "stop": 2}

#: The classes of a hook's parameters, in order.
HOOK_PARAMETERS = ("automata.script_api.Entity", "automata.script_api.Context")


@dataclass
class Entry:
    """One documented name: a class, function, method or property."""

    name: str  # qualified: automata.script_api.Entity.position
    kind: str  # class, function, method, property, attribute
    signature: str
    doc: str
    members: list[Entry] = field(default_factory=list)
    #: A class whose instances answer names it doesn't list (``__getattr__``),
    #: or one with base classes: its members can't be checked.
    open_ended: bool = False

    def short(self) -> dict[str, Any]:
        """Name, kind, signature and the doc's first line."""
        return {"name": self.name, "kind": self.kind, "signature": self.signature, "summary": first_line(self.doc)}

    def full(self) -> dict[str, Any]:
        """Everything, members summarised."""
        out: dict[str, Any] = {"name": self.name, "kind": self.kind, "signature": self.signature, "doc": self.doc}
        if self.members:
            out["members"] = [m.short() for m in self.members]
        return out


def first_line(doc: str) -> str:
    """The first paragraph of a docstring, on one line."""
    para = doc.strip().split("\n\n", 1)[0]
    return " ".join(para.split())


class ApiIndex:
    """The engine's Python API, read from the ``automata`` package's files."""

    def __init__(self, package: Path) -> None:
        self.package = package
        self.entries: dict[str, Entry] = {}
        self.exports: dict[str, set[str]] = {}
        for module, files in API_FILES.items():
            names: set[str] = set()
            for name in files:
                path = package / name
                if path.exists():
                    source = path.read_text(encoding="utf-8")
                    tree = ast.parse(source, filename=str(path))
                    names |= self._read(module, tree, source.splitlines())
                    if name == "__init__.py":
                        names |= dunder_all(tree) | top_level_names(tree)
            if module == "automata":
                names |= {p.stem for p in package.glob("*.py*") if not p.stem.startswith("_")}
            self.exports[module] = names
        # `automata` re-exports what its __all__ names; keep entries for those only.
        exported = self.exports.get("automata", set())
        for key in [k for k in self.entries if k.count(".") == 1 and k.startswith("automata.")]:
            if key.split(".", 1)[1] not in exported:
                del self.entries[key]

    def _read(self, module: str, tree: ast.Module, lines: list[str]) -> set[str]:
        names: set[str] = set()
        for node in tree.body:
            entry = _entry(module, node, lines)
            if entry is None:
                continue
            short = entry.name.rsplit(".", 1)[1]
            if short.startswith("_"):
                continue
            names.add(short)
            # A stub's class wins over the runtime file's thin wrapper.
            if entry.name not in self.entries or len(entry.members) > len(self.entries[entry.name].members):
                self.entries[entry.name] = entry
        return names

    # --- lookups -------------------------------------------------------------

    def overview(self) -> dict[str, Any]:
        """Every module's classes and functions, with one-line summaries."""
        out: dict[str, list[dict[str, Any]]] = {}
        for key in sorted(self.entries):
            e = self.entries[key]
            module = key.rsplit(".", 1)[0]
            out.setdefault(module, []).append({"name": key.rsplit(".", 1)[1], "kind": e.kind, "summary": first_line(e.doc)[:140]})
        return {
            "modules": out,
            "hint": "script_api(name) gives one class or function in full, e.g. script_api('Entity') or "
            "script_api('script_api.Context.input'). Behaviour scripts get `entity` "
            "(automata.script_api.Entity) and `ctx` (automata.script_api.Context).",
        }

    def lookup(self, query: str) -> dict[str, Any]:
        """A class, function or member by name (qualified or not), or close matches."""
        q = query.strip().removeprefix("at.")
        found = [e for e in self._all() if _matches(e.name, q)]
        if found:
            found.sort(key=lambda e: (e.name.count("."), e.name))
            return {"query": query, "matches": [e.full() for e in found[:6]]}
        low = q.lower()
        near = sorted({e.name for e in self._all() if low in e.name.lower()}, key=len)[:25]
        return {"query": query, "matches": [], "similar": near, "hint": "Nothing has that name; try one of these."}

    def _all(self) -> Iterable[Entry]:
        for e in self.entries.values():
            yield e
            yield from e.members


def _matches(qualified: str, query: str) -> bool:
    if not query:
        return False
    return qualified == query or qualified.endswith("." + query)


def dunder_all(tree: ast.Module) -> set[str]:
    """The names a module's ``__all__ = [...]`` and ``__all__ += [...]`` list."""
    names: set[str] = set()
    for node in tree.body:
        target: ast.expr | None = None
        value: ast.expr | None = None
        if isinstance(node, ast.Assign) and len(node.targets) == 1:
            target, value = node.targets[0], node.value
        elif isinstance(node, ast.AugAssign):
            target, value = node.target, node.value
        if isinstance(target, ast.Name) and target.id == "__all__" and isinstance(value, (ast.List, ast.Tuple)):
            names |= {e.value for e in value.elts if isinstance(e, ast.Constant) and isinstance(e.value, str)}
    return names


def top_level_names(tree: ast.Module) -> set[str]:
    """Names a module defines, assigns or imports at its top level (public ones)."""
    names: set[str] = set()
    for node in tree.body:
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            names.add(node.name)
        elif isinstance(node, (ast.Import, ast.ImportFrom)):
            names |= {(a.asname or a.name).split(".")[0] for a in node.names if a.name != "*"}
        elif isinstance(node, ast.Assign):
            names |= {t.id for t in node.targets if isinstance(t, ast.Name)}
        elif isinstance(node, ast.AnnAssign) and isinstance(node.target, ast.Name):
            names.add(node.target.id)
    return {n for n in names if not n.startswith("_")}


def _signature(fn: ast.FunctionDef | ast.AsyncFunctionDef, *, drop_self: bool) -> str:
    args = fn.args
    if drop_self and args.args and args.args[0].arg in ("self", "cls"):
        args = ast.arguments(
            posonlyargs=args.posonlyargs,
            args=args.args[1:],
            vararg=args.vararg,
            kwonlyargs=args.kwonlyargs,
            kw_defaults=args.kw_defaults,
            kwarg=args.kwarg,
            defaults=args.defaults[-len(args.args[1:]) :] if args.args[1:] else [],
        )
    ret = f" -> {ast.unparse(fn.returns)}" if fn.returns is not None else ""
    return f"{fn.name}({ast.unparse(args)}){ret}"


def _decorators(fn: ast.FunctionDef | ast.AsyncFunctionDef) -> set[str]:
    return {ast.unparse(d) for d in fn.decorator_list}


def _entry(prefix: str, node: ast.stmt, lines: list[str]) -> Entry | None:
    if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
        return Entry(f"{prefix}.{node.name}", "function", _signature(node, drop_self=False), ast.get_docstring(node) or "")
    if isinstance(node, ast.ClassDef):
        name = f"{prefix}.{node.name}"
        bases = ", ".join(ast.unparse(b) for b in node.bases)
        cls = Entry(name, "class", f"class {node.name}({bases})" if bases else f"class {node.name}", ast.get_docstring(node) or "")
        cls.open_ended = bool(node.bases) or any(
            isinstance(n, (ast.FunctionDef, ast.AsyncFunctionDef)) and n.name in ("__getattr__", "__getattribute__")
            for n in ast.walk(node)
        )
        seen: dict[str, Entry] = {}
        for item in node.body:
            member = _member(name, item)
            if member is None:
                continue
            short = member.name.rsplit(".", 1)[1]
            if short.startswith("_") and short != "__init__":
                continue
            if short in seen:  # a property's setter, or an overload
                if not seen[short].doc and member.doc:
                    seen[short].doc = member.doc
                continue
            seen[short] = member
            cls.members.append(member)
            if short == "__init__" and isinstance(item, (ast.FunctionDef, ast.AsyncFunctionDef)):
                for attr in _init_attributes(name, item, lines):
                    if attr.name.rsplit(".", 1)[1] not in seen:
                        seen[attr.name.rsplit(".", 1)[1]] = attr
                        cls.members.append(attr)
        return cls
    return None


def _init_attributes(cls: str, init: ast.FunctionDef | ast.AsyncFunctionDef, lines: list[str]) -> list[Entry]:
    """Public ``self.x = ...`` attributes `__init__` sets, documented by the
    ``#:`` comments just above them."""
    out = []
    for stmt in init.body:
        if isinstance(stmt, ast.Assign) and len(stmt.targets) == 1:
            target, value, annotation = stmt.targets[0], stmt.value, None
        elif isinstance(stmt, ast.AnnAssign):
            target, value, annotation = stmt.target, stmt.value, stmt.annotation
        else:
            continue
        if not (isinstance(target, ast.Attribute) and isinstance(target.value, ast.Name) and target.value.id == "self"):
            continue
        if target.attr.startswith("_"):
            continue
        if annotation is not None:
            kind = ast.unparse(annotation)
        elif isinstance(value, ast.Call):
            kind = ast.unparse(value.func)
        else:
            kind = ast.unparse(value)[:60] if value is not None else ""
        doc = []
        row = stmt.lineno - 2
        while 0 <= row < len(lines) and lines[row].strip().startswith("#:"):
            doc.insert(0, lines[row].strip()[2:].strip())
            row -= 1
        out.append(Entry(f"{cls}.{target.attr}", "attribute", f"{target.attr}: {kind}", " ".join(doc)))
    return out


def _member(cls: str, item: ast.stmt) -> Entry | None:
    if isinstance(item, (ast.FunctionDef, ast.AsyncFunctionDef)):
        decos = _decorators(item)
        doc = ast.get_docstring(item) or ""
        if "property" in decos or any(d.endswith(".setter") for d in decos):
            ret = f": {ast.unparse(item.returns)}" if item.returns is not None else ""
            return Entry(f"{cls}.{item.name}", "property", f"{item.name}{ret}", doc)
        kind = "staticmethod" if "staticmethod" in decos else "classmethod" if "classmethod" in decos else "method"
        return Entry(f"{cls}.{item.name}", kind, _signature(item, drop_self=kind != "staticmethod"), doc)
    if isinstance(item, ast.AnnAssign) and isinstance(item.target, ast.Name):
        return Entry(f"{cls}.{item.target.id}", "attribute", f"{item.target.id}: {ast.unparse(item.annotation)}", "")
    return None


# --- checks --------------------------------------------------------------------


def check_source(code: str, filename: str, api: ApiIndex | None) -> list[dict[str, Any]]:
    """Problems in a script's source: syntax, unknown engine names, hook shapes."""
    try:
        tree = ast.parse(code, filename=filename)
    except SyntaxError as e:
        return [
            {
                "severity": "error",
                "line": e.lineno or 1,
                "column": e.offset or 1,
                "message": f"syntax error: {e.msg}",
                "source": "python",
            }
        ]
    problems: list[dict[str, Any]] = []
    if api is not None:
        problems += _unknown_names(tree, api)
        problems += _unknown_members(tree, api)
    for node in tree.body:
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)) and node.name in HOOKS:
            count = len(node.args.posonlyargs) + len(node.args.args)
            if node.args.vararg is None and count != HOOKS[node.name]:
                problems.append(
                    {
                        "severity": "error",
                        "line": node.lineno,
                        "column": node.col_offset + 1,
                        "message": f"Oberon calls {node.name}(entity, ctx); this {node.name} takes {count} argument(s)",
                        "source": "puck",
                    }
                )
            if isinstance(node, ast.AsyncFunctionDef):
                problems.append(
                    {
                        "severity": "error",
                        "line": node.lineno,
                        "column": node.col_offset + 1,
                        "message": f"{node.name} must be a plain def: the engine doesn't await hooks",
                        "source": "puck",
                    }
                )
    return problems


def _unknown_names(tree: ast.Module, api: ApiIndex) -> list[dict[str, Any]]:
    problems: list[dict[str, Any]] = []
    aliases: dict[str, str] = {}  # local name -> module
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            for alias in node.names:
                if alias.name in api.exports:
                    aliases[alias.asname or alias.name] = alias.name
        elif isinstance(node, ast.ImportFrom) and node.module in api.exports and node.level == 0:
            known = api.exports[node.module]
            for alias in node.names:
                if alias.name != "*" and alias.name not in known:
                    problems.append(_unknown(node, node.module, alias.name, api))
    for node in ast.walk(tree):
        if isinstance(node, ast.Attribute) and isinstance(node.value, ast.Name) and node.value.id in aliases:
            module = aliases[node.value.id]
            if node.attr not in api.exports[module] and not node.attr.startswith("__"):
                problems.append(_unknown(node, module, node.attr, api))
    return problems


def _unknown_members(tree: ast.Module, api: ApiIndex) -> list[dict[str, Any]]:
    """`entity.position` in a hook, where Entity has no `position`: names read
    on a hook's parameters that their class doesn't have."""
    problems: list[dict[str, Any]] = []
    for node in tree.body:
        if not (isinstance(node, ast.FunctionDef) and node.name in HOOKS):
            continue
        params = [a.arg for a in [*node.args.posonlyargs, *node.args.args]][: len(HOOK_PARAMETERS)]
        assigned = {
            n.id for n in ast.walk(node) if isinstance(n, ast.Name) and isinstance(n.ctx, (ast.Store, ast.Del))
        }
        for param, cls_name in zip(params, HOOK_PARAMETERS):
            cls = api.entries.get(cls_name)
            if cls is None or cls.open_ended or param in assigned:
                continue
            members = {m.name.rsplit(".", 1)[1] for m in cls.members}
            short = cls_name.rsplit(".", 1)[1]
            for sub in ast.walk(node):
                if (
                    isinstance(sub, ast.Attribute)
                    and isinstance(sub.value, ast.Name)
                    and sub.value.id == param
                    and sub.attr not in members
                    and not sub.attr.startswith("__")
                ):
                    problems.append(
                        {
                            "severity": "error",
                            "line": sub.lineno,
                            "column": sub.col_offset + 1,
                            "message": f"{short} has no {sub.attr}{_member_hint(api, short, param, sub.attr, members)}",
                            "source": "puck",
                        }
                    )
    return sorted(problems, key=lambda p: (p["line"], p["column"]))


def _member_hint(api: ApiIndex, cls: str, param: str, name: str, members: set[str]) -> str:
    near = difflib.get_close_matches(name, sorted(members), n=3, cutoff=0.6)
    # Position, rotation and scale live on the entity's transform.
    transform = api.entries.get("automata.script_api.Transform")
    if cls == "Entity" and transform is not None and "transform" in members:
        if name in {m.name.rsplit(".", 1)[1] for m in transform.members}:
            return f"; did you mean {param}.transform.{name}?"
    if near:
        return f"; did you mean {', '.join(f'{param}.{n}' for n in near)}?"
    return f"; script_api('{cls}') lists what it has"


def _unknown(node: ast.AST, module: str, name: str, api: ApiIndex) -> dict[str, Any]:
    low = name.lower()
    near = sorted(n for n in api.exports[module] if low[:4] in n.lower() or n.lower() in low)[:6]
    hint = f"; did you mean {', '.join(near)}?" if near else "; script_api lists what there is"
    return {
        "severity": "error",
        "line": getattr(node, "lineno", 1),
        "column": getattr(node, "col_offset", 0) + 1,
        "message": f"{module} has no {name}{hint}",
        "source": "puck",
    }


def find_basedpyright(project: Path) -> Path | None:
    """The project's own basedpyright, from its .venv."""
    for rel in ("bin/basedpyright", "Scripts/basedpyright.exe", "Scripts/basedpyright"):
        path = project / ".venv" / rel
        if path.exists():
            return path
    return None


def type_check(project: Path, file: Path, timeout: float = 120.0) -> tuple[list[dict[str, Any]], str | None]:
    """basedpyright's errors and warnings for `file`, and a note when it didn't run."""
    tool = find_basedpyright(project)
    if tool is None:
        return [], "type checking skipped: the project's .venv has no basedpyright (`oberon setup` installs it)"
    try:
        done = subprocess.run(
            [str(tool), "--outputjson", str(file)],
            cwd=project,
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
            env={**os.environ, "NODE_OPTIONS": os.environ.get("NODE_OPTIONS", "")},
        )
        report = json.loads(done.stdout or "{}")
    except (OSError, subprocess.TimeoutExpired, json.JSONDecodeError) as e:
        return [], f"type checking failed to run: {e}"
    out = []
    for d in report.get("generalDiagnostics", []):
        if d.get("severity") not in ("error", "warning"):
            continue
        start = d.get("range", {}).get("start", {})
        out.append(
            {
                "severity": d["severity"],
                "line": start.get("line", 0) + 1,
                "column": start.get("character", 0) + 1,
                "message": d.get("message", ""),
                "source": "basedpyright" + (f" ({d['rule']})" if d.get("rule") else ""),
            }
        )
    return out, None
