#!/usr/bin/env python3
"""Generate ``automata/_core.pyi`` from the PyO3 declarations in
``crates/automata-python/src``.

The stub is the autocomplete surface every game script types against;
keeping it by hand is how it drifts. This reads the signatures PyO3
already carries — ``#[pyclass]``, ``#[pymethods]``, ``#[pyfunction]``,
``#[pyo3(signature = ...)]`` and the ``///`` doc comments — and writes
the stub.

    python3 scripts/gen_core_stub.py            # rewrite the stub
    python3 scripts/gen_core_stub.py --check    # fail if it is stale
    python3 scripts/gen_core_stub.py -o OUT     # write somewhere else

Classes and functions keep the order of the stub they replace (new
names append in registration order), so a regeneration diffs as content,
not churn.
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "crates" / "automata-python" / "src"
STUB = ROOT / "crates" / "automata-python" / "python" / "automata" / "_core.pyi"

# ---------------------------------------------------------------------------
# Rust -> Python type mapping
# ---------------------------------------------------------------------------

_SCALARS = {
    "i8": "int", "i16": "int", "i32": "int", "i64": "int", "i128": "int",
    "isize": "int", "u8": "int", "u16": "int", "u32": "int", "u64": "int",
    "u128": "int", "usize": "int", "f32": "float", "f64": "float",
    "bool": "bool", "String": "str", "str": "str", "char": "str",
    "PathBuf": "str", "():": "None",
}

_TYPING = {
    "Vec": "list", "VecDeque": "list", "HashMap": "dict", "BTreeMap": "dict",
    "HashSet": "set", "BTreeSet": "set", "PyDict": "dict", "PyList": "list",
    "PyTuple": "tuple", "PySet": "set", "PyString": "str",
    "PySequence": "Sequence", "PyFrozenSet": "frozenset",
}

_unknown: set[str] = set()
# rust struct/enum name -> python class name, filled before rendering
REGISTRY: dict[str, str] = {
    "Vec3": "Vec3", "Vec2": "Vec2", "AttributeValue": "AttributeValue",
    "Error": "Error",
}


def split_generics(text: str) -> tuple[str, list[str]] | None:
    """``Vec<String>`` -> ``("Vec", ["String"])``; None when unbalanced."""
    open_at = text.find("<")
    if open_at < 0:
        return None
    depth = 0
    for i in range(open_at, len(text)):
        if text[i] == "<":
            depth += 1
        elif text[i] == ">":
            depth -= 1
            if depth == 0:
                inner = text[open_at + 1:i]
                return text[:open_at].strip(), split_top_level(inner)
    return None


def split_top_level(text: str) -> list[str]:
    """Split on commas that are not inside ``<>``, ``()`` or ``[]``."""
    parts, depth, quote, start = [], 0, "", 0
    for i, ch in enumerate(text):
        if quote:
            if ch == quote and text[i - 1] != "\\":
                quote = ""
            continue
        if ch == '"':          # only double quotes: `'` is a Rust lifetime
            quote = ch
        elif ch in "<([":
            depth += 1
        elif ch in ">)]":
            depth -= 1
        elif ch == "," and depth == 0:
            parts.append(text[start:i].strip())
            start = i + 1
    tail = text[start:].strip()
    if tail:
        parts.append(tail)
    return [p for p in parts if p]


def rust_to_pyi(rust: str, self_name: str | None = None) -> str:
    """One Rust type as it appears in the stub."""
    t = " ".join(rust.split())
    t = re.sub(r"&\s*'[^']+\s+", "&", t)          # &'static str, &'a T
    t = t.replace("&'_ ", "&").replace("&mut ", "&")
    while t.startswith("&"):
        t = t[1:].strip()
    t = t.replace("r#", "")
    if t in ("self", "Self"):
        return self_name or "Any"
    if t in ("()", "Box<()>"):
        return "None"
    if t.startswith("(") and t.endswith(")") and not t.startswith("(str,"):
        inner = t[1:-1].strip()
        if inner:
            parts = split_top_level(inner)
            if parts and all("(" not in p for p in parts):
                mapped = [rust_to_pyi(x, self_name) for x in parts]
                if mapped == ["float"] * 3:
                    return "Vec3"
                if mapped == ["float"] * 2:
                    return "Vec2"
                return "tuple[" + ", ".join(mapped) + "]"
        return "tuple[Any, ...]"
    if t in _SCALARS:
        return _SCALARS[t]
    if t.startswith("PyResult<"):
        if ">" not in t:
            _unknown.add(t)
            return "Any"
        inner = t[len("PyResult<"):t.rindex(">")]
        return rust_to_pyi(inner, self_name)
    arr = re.fullmatch(r"\[([^;]+);\s*\d+\]", t)
    if arr:
        return f"tuple[{rust_to_pyi(arr.group(1), self_name)}, ...]"
    if t.startswith("Option<"):
        inner = t[len("Option<"):t.rindex(">")]
        return f"{rust_to_pyi(inner, self_name)} | None"
    arr = re.fullmatch(r"\[([^;]+);\s*\d+\]", t)
    if arr:
        return f"tuple[{rust_to_pyi(arr.group(1), self_name)}, ...]"
    gen = split_generics(t)
    if gen:
        base, args = gen
        base = base.split("::")[-1].strip()
        if base in ("Vec", "VecDeque"):
            return f"list[{', '.join(rust_to_pyi(a, self_name) for a in args)}]"
        if base in ("HashMap", "BTreeMap"):
            return f"dict[{', '.join(rust_to_pyi(a, self_name) for a in args)}]"
        if base in ("HashSet", "BTreeSet"):
            return f"set[{', '.join(rust_to_pyi(a, self_name) for a in args)}]"
        if base in _TYPING:
            py = _TYPING[base]
            joined = ", ".join(rust_to_pyi(a, self_name) for a in args)
            return f"{py}[{joined}]" if py[0].isupper() else f"{py}[{joined}]"
        if base in ("Bound", "Py"):
            inner = args[-1]
            if inner in ("PyAny", "Any"):
                return "Any"
            named = inner.split("::")[-1]
            if named == "PyDict":
                return "dict[Any, Any]"
            if named == "PyList":
                return "list[Any]"
            if named == "PyTuple":
                return "tuple[Any, ...]"
            if named == "PyBytes":
                return "bytes"
            if named == "Self":
                return self_name or "Any"
            if named in _TYPING:
                return _TYPING[named]
            if named in REGISTRY:
                return REGISTRY[named]
            if re.fullmatch(r"[A-Z][A-Za-z0-9_]*", named):
                _unknown.add(t)
            return "Any"
        if base in ("Cow",):
            return rust_to_pyi(args[0], self_name)
        if base == "PhantomData":
            return "Any"
        _unknown.add(t)
        return "Any"
    if t in ("Py<PyAny>", "PyAny", "&PyAny", "Bound<'_, PyAny>", "PyObject"):
        return "Any"
    if t == "PyDict":
        return "dict[Any, Any]"
    if t == "PyList":
        return "list[Any]"
    if t == "PyTuple":
        return "tuple[Any, ...]"
    if t in ("PyType", "type"):
        return "type"
    if "::" in t:
        named = t.split("::")[-1]
        if named in _SCALARS:
            return _SCALARS[named]
        if named in ("Vec3", "Vec2", "Quat", "Mat4"):
            return named if named in ("Vec3", "Vec2") else "Any"
        _unknown.add(t)
        return "Any"
    if re.fullmatch(r"[A-Z][A-Za-z0-9_]*", t):
        if t in REGISTRY:
            return REGISTRY[t]
        _unknown.add(t)
        return "Any"
    _unknown.add(t)
    return "Any"


def rust_default(expr: str) -> str:
    """A ``#[pyo3(signature)]`` default as Python source."""
    e = expr.strip()
    e = re.sub(r"\btrue\b", "True", e)
    e = re.sub(r"\bfalse\b", "False", e)
    if e.startswith("String::new()"):
        return '""'''
    if e in ("Vec::new()", "vec![]"):
        return "[]"
    if e.startswith("Some(") and e.endswith(")"):
        return rust_default(e[5:-1])
    if e.endswith("::new()"):
        head = e.split("::")[0]
        return {"Vec": "[]", "HashMap": "{}", "BTreeMap": "{}",
                "HashSet": "set()", "BTreeSet": "set()"}.get(head, e)
    if e.startswith("vec![") or e.startswith("vec! ["):
        inner = e[e.index("[") + 1:e.rindex("]")]
        return f"[{inner}]"
    if e.startswith("&"):
        return rust_default(e[1:])
    if e.endswith(".to_string()"):
        return repr(e[1:e.index(".to_string()")].strip('"'))
    if "::" in e or e.startswith("!"):
        return "..."  # path constants and macros: pyi's "some value"
    return e


# ---------------------------------------------------------------------------
# Source parsing
# ---------------------------------------------------------------------------

class Class:
    def __init__(self, pyname, rust_name, docs, file, line):
        self.pyname = pyname
        self.rust_name = rust_name
        self.docs = docs
        self.file = file
        self.line = line
        self.fields: list[tuple[str, str]] = []
        self.members: list[dict] = []   # methods / properties / __init__


class Function:
    def __init__(self, pyname, docs, params, ret, file, line,
                 rust_name=None):
        self.pyname = pyname
        self.rust_name = rust_name or pyname
        self.docs = docs
        self.params = params            # list of (name, pyi_type, default|None, kind)
        self.ret = ret
        self.file = file
        self.line = line


def brace_delta(line: str) -> int:
    """``{``/``}`` balance of a source line, ignoring comments/strings."""
    line = re.sub(r'r#*".*?"#*', "", line)
    line = re.sub(r'"(?:\\.|[^"\\])*"', "", line)
    line = re.sub(r"'(?:\\.|[^'\\])*'", "", line)
    line = re.sub(r"//.*", "", line)
    return line.count("{") - line.count("}")


def collect_attrs(lines: list[str], i: int) -> tuple[str, int]:
    """One ``#[...]`` attribute (possibly multiline) -> text, next line."""
    text = lines[i]
    while text.count("[") > text.count("]"):
        i += 1
        text += "\n" + lines[i]
    return text, i + 1


def parse_signature(attr: str) -> tuple[str | None, list[str] | None]:
    """From a ``#[pyo3(...)]`` attr: (name, signature tokens)."""
    name = None
    head = attr.split("signature", 1)[0]
    m = re.search(r'name\s*=\s*"([^"]+)"', head)
    if m:
        name = m.group(1)
    sig = None
    key = "signature"
    at = attr.find(key)
    if at >= 0:
        eq = attr.find("=", at)
        depth, j = 0, eq
        started = False
        while j < len(attr):
            if attr[j] == "(":
                depth += 1
                started = True
            elif attr[j] == ")":
                depth -= 1
                if started and depth == 0:
                    break
            j += 1
        sig = attr[eq + 1:j + 1].strip()
        if sig.startswith("(") and sig.endswith(")"):
            sig = sig[1:-1]
        sig = " ".join(sig.split())
    return name, (split_top_level(sig) if sig is not None else None)


def split_params(text: str) -> list[tuple[str, str]]:
    """Rust parameter list -> [(name, type)]."""
    out = []
    for part in split_top_level(text):
        part = part.strip()
        if not part:
            continue
        if ":" not in part:
            continue
        name, ty = part.split(":", 1)
        name = name.strip().removeprefix("mut ")
        if name.startswith("r#"):
            name = name[2:]
        name = name.removeprefix("_")
        ty = ty.strip()
        if ty.startswith("Python<") or ty == "Python<'_>":
            continue  # pyo3's hidden interpreter token
        if name in ("slf", "this") and "Self" in ty:
            name = "self"
        out.append((name, ty))
    return out


def skip_body(lines: list[str], i: int) -> int:
    """From a ``{`` (or ``;``) at line i, past the matching ``}``."""
    while i < len(lines) and "{" not in lines[i] and ";" not in lines[i]:
        i += 1
    if i >= len(lines):
        return i
    if ";" in lines[i] and "{" not in lines[i]:
        return i + 1
    depth = 0
    while i < len(lines):
        depth += brace_delta(lines[i])
        i += 1
        if depth <= 0:
            return i
    return i


def py_params(rust_params, sig_tokens, self_name, classmethod,
              raw=False) -> list:
    """Rendered parameters: [(name, type, default, kind)]."""
    kinds = {}
    var_kw = None
    if sig_tokens:
        for tok in sig_tokens:
            tok = tok.strip()
            if tok == "*":
                kinds["*"] = True
                continue
            if tok.startswith("**"):
                var_kw = tok[2:].strip().split("=")[0].strip()
                continue
            name = tok.split("=")[0].split(":")[0].strip()
            default = None
            if "=" in tok:
                default = rust_default(tok.split("=", 1)[1])
            kinds[name] = default
        out = []
        for name, ty in rust_params:
            if name in ("self", "cls"):
                continue
            if name == var_kw:
                out.append((name, "Any", None, "**"))
                continue
            mapped = ty if raw else rust_to_pyi(ty, self_name)
            out.append((name, mapped, kinds.get(name), None))
        # keyword-only marker: insert '*' where the signature puts it
        if any(t.strip() == "*" for t in sig_tokens):
            first_kw = None
            seen_star = False
            for t in sig_tokens:
                t = t.strip()
                if t == "*":
                    seen_star = True
                    continue
                n = t.split("=")[0].strip()
                if seen_star and first_kw is None and n in {p[0] for p in out}:
                    first_kw = n
            if first_kw:
                for i, (n, _, _, _) in enumerate(out):
                    if n == first_kw:
                        out.insert(i, ("*", None, None, "star"))
                        break
        return out
    out = []
    for name, ty in rust_params:
        if name == "self":
            continue
        if name == "cls" and classmethod:
            out.append(("cls", "type", None, None))
            continue
        mapped = ty if raw else rust_to_pyi(ty, self_name)
        out.append((name, mapped, None, None))
    if classmethod and not any(p[0] == "cls" for p in out):
        out.insert(0, ("cls", "type", None, None))
    return out


def parse_file(path: Path, classes: dict, functions: list, impls: list):
    lines = path.read_text(encoding="utf-8").splitlines()
    rel = str(path.relative_to(ROOT))
    docs: list[str] = []
    pending_pyclass: tuple[str, str, list] | None = None
    pending_fn_attr: str | None = None
    pending_getter = False
    pending_setter = False
    pending_new = False
    pending_classmethod = False
    pending_staticmethod = False
    pending_pyfunction = False
    i = 0
    n = len(lines)
    while i < n:
        raw = lines[i]
        s = raw.strip()
        if s.startswith("///"):
            docs.append(s[3:].lstrip())
            i += 1
            continue
        if s.startswith("//"):
            i += 1
            continue
        if s.startswith("#["):
            attr, i = collect_attrs(lines, i)
            flat = " ".join(attr.split())
            if flat.startswith("#[pyclass"):
                pyname = re.search(r'name\s*=\s*"([^"]+)"', flat)
                rust_struct = None  # comes from the struct line
                pending_pyclass = (pyname.group(1) if pyname else None,
                                   None, list(docs))
                docs = []
                # doc comments and derives may sit between attr and struct
                while i < n and (lines[i].strip().startswith("#[")
                                 or lines[i].strip().startswith("///")):
                    if lines[i].strip().startswith("///"):
                        docs.append(lines[i].strip()[3:].lstrip())
                        i += 1
                    else:
                        _, i = collect_attrs(lines, i)
                # struct/enum line (possibly `pub struct Name {`)
                m = re.match(r"\s*(?:pub\s+)?(?:struct|enum)\s+([A-Za-z0-9_]+)",
                             lines[i]) if i < n else None
                if m:
                    rust_struct = m.group(1)
                    pyname_final = pending_pyclass[0] or rust_struct
                    docs_cls = pending_pyclass[2]
                    if pyname_final not in classes:
                        classes[pyname_final] = Class(
                            pyname_final, rust_struct, docs_cls, rel, i + 1)
                    i = skip_body(lines, i)
                    pending_pyclass = None
                    docs = []
                continue
            if flat.startswith("#[pymethods"):
                while i < n and lines[i].strip().startswith("#["):
                    _, i = collect_attrs(lines, i)
                m = re.match(r"\s*impl\s+(?:<[^>]*>\s*)?([A-Za-z0-9_:]+)",
                             lines[i]) if i < n else None
                if m:
                    impls.append((m.group(1).split("::")[-1], path, i, docs))
                    docs = []
                i += 1
                continue
            if flat.startswith("#[pyfunction]"):
                pending_pyfunction = True
                docs_fn = list(docs)
                docs = []
                # more attrs may follow (#[pyo3(...)])
                while i < n and lines[i].strip().startswith("#["):
                    a2, i = collect_attrs(lines, i)
                    if "#[pyo3" in a2:
                        pending_fn_attr = " ".join(a2.split())
                m = re.match(r"\s*(?:pub\s+)?fn\s+([A-Za-z0-9_]+)",
                             lines[i]) if i < n else None
                if m:
                    rust_name = m.group(1)
                    # params may span lines
                    params_text, ret, i = read_fn(lines, i)
                    pyname = rust_name
                    if pending_fn_attr:
                        nm, _ = parse_signature(pending_fn_attr)
                        if nm:
                            pyname = nm
                    _, sig_tokens = (parse_signature(pending_fn_attr)
                                     if pending_fn_attr else (None, None))
                    params = py_params(split_params(params_text), sig_tokens,
                                       None, False, raw=True)
                    functions.append(Function(
                        pyname, docs_fn, params, ret, rel, i,
                        rust_name=rust_name))
                    pending_pyfunction = False
                    pending_fn_attr = None
                    i = skip_body(lines, i)
                docs = []
                continue
            # getter/setter/new/classmethod/staticmethod/pyo3 on methods
            if s.startswith("#[getter]"):
                pending_getter = True
                continue
            if s.startswith("#[setter]"):
                pending_setter = True
                continue
            if s.startswith("#[new]"):
                pending_new = True
                continue
            if s.startswith("#[classmethod]"):
                pending_classmethod = True
                continue
            if s.startswith("#[staticmethod]"):
                pending_staticmethod = True
                continue
            if s.startswith("#[pyo3"):
                pending_fn_attr = (pending_fn_attr or "") + " " + flat
                continue
            continue  # #[derive], #[allow], #[serde], ...
        if s.startswith("impl ") and not pending_pyfunction:
            # Only #[pymethods] impls are Python-facing; plain impls are
            # Rust-side helpers (constructors and all) and trait impls are
            # not Python at all.
            docs = []
            i += 1
            continue
        m = re.match(r"(?:pub\s+)?fn\s+([A-Za-z0-9_]+)", s)
        if m and (pending_getter or pending_setter or pending_new
                  or pending_classmethod or pending_staticmethod
                  or pending_fn_attr or docs or True):
            rust_name = m.group(1)
            sig_text, ret, i = read_fn(lines, i)
            member = {
                "rust": rust_name,
                "docs": list(docs),
                "getter": pending_getter,
                "setter": pending_setter,
                "new": pending_new,
                "classmethod": pending_classmethod,
                "staticmethod": pending_staticmethod,
                "attr": pending_fn_attr,
                "params_raw": sig_text,
                "ret": ret,
                "file": rel,
                "line": i,
            }
            if pending_getter or pending_setter:
                member["pyname"] = rust_name
            elif pending_fn_attr:
                nm, sig = parse_signature(pending_fn_attr)
                member["pyname"] = nm or rust_name
                member["sig_tokens"] = sig
            else:
                member["pyname"] = rust_name
                member["sig_tokens"] = None
            # A bare fn inside an impl gets attached later; at module scope
            # without #[pyfunction] it is not Python-facing — record only
            # when it carries Python attributes or sits in an impl (impls
            # are scanned separately).
            if (pending_getter or pending_setter or pending_new
                    or pending_classmethod or pending_staticmethod
                    or pending_fn_attr):
                member["_attach"] = True
            functions_bare.append(member) if not member.get("_attach") else None
            if member.get("_attach"):
                pending_members.append(member)
            docs = []
            pending_getter = pending_setter = pending_new = False
            pending_classmethod = pending_staticmethod = False
            pending_fn_attr = None
            i = skip_body(lines, i)
            continue
        if s and not s.startswith(("#", "}", "{")):
            docs = []  # any other code clears pending docs
        i += 1


def read_fn(lines: list[str], i: int) -> tuple[str, str, int]:
    """From a ``fn name(`` line: (params, return, line-of-body-or-next).

    Handles ``-> T {`` on the same line, headers that span lines, and
    functions with no return type.
    """
    text = lines[i]
    at = text.find("(")
    if at < 0:
        return "", "None", i + 1
    depth, k, j = 0, at, i
    while True:
        while k < len(text):
            if text[k] == "(":
                depth += 1
            elif text[k] == ")":
                depth -= 1
                if depth == 0:
                    break
            k += 1
        else:
            j += 1
            if j >= len(lines):
                return "", "None", j
            text += " " + lines[j].strip()
            continue
        break
    params = text[at + 1:k]
    after = text[k + 1:]
    while not any(t in after for t in ("{", "where", ";")):
        if j + 1 >= len(lines):
            break
        st = lines[j + 1].strip()
        if st.startswith(("#[", "//", "fn ", "pub fn", "}", "impl ", "pub(crate)")):
            break
        j += 1
        text += " " + st
        after = text[k + 1:]
    ret = "None"
    if "->" in after:
        ret = after.split("->", 1)[1]
        cut = len(ret)
        for stop in ("{", "where"):
            idx = ret.find(stop)
            if idx >= 0:
                cut = min(cut, idx)
        depth = 0
        for idx, ch in enumerate(ret):
            if ch in "[(<":
                depth += 1
            elif ch in "])>":
                depth -= 1
            elif ch == ";" and depth == 0 and idx < cut:
                cut = idx
        ret = " ".join(ret[:cut].split()).rstrip(",").strip()
    return params, ret, j


pending_members: list[dict] = []
functions_bare: list[dict] = []


def parse_impl_members(path: Path, start: int, class_rust: str, classes: dict,
                       out_members: dict):
    """Parse one ``impl`` block's methods into its class."""
    lines = path.read_text(encoding="utf-8").splitlines()
    rel = str(path.relative_to(ROOT))
    if " for " in lines[start].split("{")[0]:
        return
    docs: list[str] = []
    attr = None
    getter = setter = new = classmethod_ = staticmethod_ = False
    i = start
    # skip to the opening brace of the impl
    while i < len(lines) and "{" not in lines[i]:
        i += 1
    i += 1
    depth = 1
    while i < len(lines) and depth > 0:
        s = lines[i].strip()
        if s.startswith("///"):
            docs.append(s[3:].lstrip())
            i += 1
            continue
        if s.startswith("//"):
            i += 1
            continue
        if s.startswith("#["):
            atxt, i2 = collect_attrs(lines, i)
            flat = " ".join(atxt.split())
            if flat.startswith("#[getter]"):
                getter = True
            elif flat.startswith("#[setter]"):
                setter = True
            elif flat.startswith("#[new]"):
                new = True
            elif flat.startswith("#[classmethod]"):
                classmethod_ = True
            elif flat.startswith("#[staticmethod]"):
                staticmethod_ = True
            elif flat.startswith("#[pyo3"):
                attr = (attr or "") + " " + flat
            i = i2
            continue
        m = re.match(r"(?:pub\s+)?(?:unsafe\s+)?fn\s+(r#)?([A-Za-z0-9_]+)", s)
        if m and depth >= 1:
            rust_name = m.group(2)
            sig_text, ret, i = read_fn(lines, i)
            pyname = rust_name
            sig_tokens = None
            if attr:
                nm, sig = parse_signature(attr)
                if nm:
                    pyname = nm
                sig_tokens = sig
            if new:
                pyname = "__init__"
            elif (getter or setter) and not attr and pyname.startswith("set_"):
                pyname = pyname[4:]
            is_dunder = (pyname.startswith("__") and pyname.endswith("__"))
            if not pyname.startswith("_") or pyname in ("__init__",) \
                    or is_dunder:
                out_members.setdefault(class_rust, []).append({
                    "pyname": pyname,
                    "rust": rust_name,
                    "docs": list(docs),
                    "getter": getter,
                    "setter": setter,
                    "new": new,
                    "classmethod": classmethod_,
                    "staticmethod": staticmethod_,
                    "params_raw": sig_text,
                    "sig_tokens": sig_tokens,
                    "ret": ret,
                    "file": rel,
                    "line": i,
                })
            docs = []
            attr = None
            getter = setter = new = classmethod_ = staticmethod_ = False
            i = skip_body(lines, i)
            continue
        depth += brace_delta(lines[i])
        if depth <= 0:
            break
        if s and not s.startswith(("}", "{", ")", "]")):
            docs = []
        i += 1


def render_params(params) -> str:
    parts = []
    for name, ty, default, kind in params:
        if name == "*":
            parts.append("*")
            continue
        piece = f"{name}: {ty}" if ty else name
        if default is not None:
            piece += f" = {default}"
        parts.append(piece)
    return ", ".join(parts)


def quote_docs(docs: list[str], indent: str) -> str:
    """A docstring block, or '' when there is nothing to say."""
    while docs and not docs[0].strip():
        docs = docs[1:]
    while docs and not docs[-1].strip():
        docs = docs[:-1]
    if not docs:
        return ""
    lines = [ln.rstrip() for ln in docs]
    lines = [ln.replace('\\', '\\\\').replace('"""', '\\"\\"\\"')
             for ln in lines]
    if len(lines) == 1:
        return f'{indent}"""{lines[0]}"""\n'
    body = "\n".join((indent + ln) if ln else "" for ln in lines[1:])
    return f'{indent}"""{lines[0]}\n{body}\n{indent}"""\n'


def render_member(m: dict, self_name: str) -> list[str]:
    out: list[str] = []
    indent = "    "
    if m["getter"]:
        ret = rust_to_pyi(m["ret"], self_name)
        out.append(f"{indent}@property")
        out.append(f'{indent}def {m["pyname"]}(self) -> {ret}: ...')
        return out
    if m["setter"]:
        ty = "Any"
        # setter params: fn set_x(&mut self, value: T)
        rp = split_params(m["params_raw"])
        for name, t in rp:
            if name not in ("self", "value"):
                ty = rust_to_pyi(t, self_name)
        attr = m["pyname"]
        out.append(f"{indent}@{attr}.setter")
        out.append(f'{indent}def {attr}(self, value: {ty}) -> None: ...')
        return out
    if m["new"]:
        pyname = "__init__"
    else:
        pyname = m["pyname"]
    rp = split_params(m["params_raw"])
    params = py_params(rp, m.get("sig_tokens"), self_name,
                       m["classmethod"] or m["staticmethod"])
    if m["staticmethod"]:
        pass  # no self/cls injected
    ret = rust_to_pyi(m["ret"], self_name)
    if m["new"]:
        ret = "None"
    args = []
    for name, ty, default, kind in params:
        if name == "*":
            args.append("*")
            continue
        if m["staticmethod"] and name == "cls":
            continue
        if kind == "**":
            args.append(f"**{name}: Any")
            continue
        piece = f"{name}: {ty}" if ty else name
        if default is not None:
            piece += f" = {default}"
        args.append(piece)
    if m["new"]:
        if not args or args[0] != "self":
            args.insert(0, "self")
    elif not m["staticmethod"]:
        first = (args[0].split(":")[0].split("=")[0].strip()
                 if args else None)
        if first not in ("self", "cls"):
            if m["classmethod"]:
                args.insert(0, "cls")
            else:
                args.insert(0, "self")
    sig = f'{indent}def {pyname}({", ".join(args)}) -> {ret}: ...'
    if m["classmethod"] and not pyname.startswith("__"):
        out.append(f"{indent}@classmethod")
    if m["staticmethod"]:
        out.append(f"{indent}@staticmethod")
    if m["docs"]:
        out.append(f'{indent}def {pyname}({", ".join(args)}) -> {ret}:')
        block = quote_docs(m["docs"], indent + "    ")
        out.append(block.rstrip("\n"))
        out.append(f'{indent}    ...')
        return out
    if m["classmethod"] and not sig.startswith("    @"):
        out.append(f"{indent}@classmethod")
    if m["staticmethod"]:
        out.append(f"{indent}@staticmethod")
    out.append(sig)
    return out


def render_class(cls: Class, members: list[dict],
                 carryover: list[str] | None = None) -> list[str]:
    out = [f"class {cls.pyname}:"]
    doc = quote_docs(cls.docs, "    ")
    if doc:
        out.append(doc.rstrip("\n"))
        out.append("")
    for name, ty in cls.fields:
        out.append(f"    {name}: {ty}")
    if carryover:
        out.extend(carryover)
    seen_props: set[str] = set()
    for m in members:
        if m["setter"]:
            # attach under the property name line already emitted
            out.extend(render_member(m, cls.pyname))
            continue
        if m["getter"]:
            seen_props.add(m["rust"])
        out.extend(render_member(m, cls.pyname))
    return out


def render_function(fn: Function) -> list[str]:
    args = []
    for name, ty, default, kind in fn.params:
        if name == "*":
            args.append("*")
            continue
        if kind == "**":
            args.append(f"**{name}: Any")
            continue
        piece = f"{name}: {rust_to_pyi(ty)}" if ty else name
        if default is not None:
            piece += f" = {default}"
        args.append(piece)
    head = f"def {fn.pyname}({', '.join(args)}) -> {rust_to_pyi(fn.ret)}:"
    if fn.docs:
        out = [head]
        out.append(quote_docs(fn.docs, "    ").rstrip("\n"))
        out.append("    ...")
        return out
    return [head + " ..."]


def load_stub_order(stub_text: str) -> tuple[list[str], list[str], str]:
    """Existing stub: (class order, function order, leading header)."""
    classes, functions = [], []
    first_class_at = None
    for m in re.finditer(r"^(class|def) ([A-Za-z0-9_]+)", stub_text, re.M):
        if m.group(1) == "class":
            classes.append(m.group(2))
        else:
            functions.append(m.group(2))
        if first_class_at is None and m.group(1) == "class":
            first_class_at = m.start()
    header = stub_text[:first_class_at] if first_class_at else ""
    return classes, functions, header


def parse_registrations() -> tuple[list[str], list[str]]:
    """lib.rs: add_class / wrap_pyfunction in order."""
    lib = (SRC / "lib.rs").read_text(encoding="utf-8")
    classes, functions = [], []
    for m in re.finditer(r"add_class::<[A-Za-z0-9_:]+::([A-Za-z0-9_]+)>",
                         lib):
        classes.append(m.group(1))
    for m in re.finditer(r"wrap_pyfunction!\(\s*([A-Za-z0-9_:]+)", lib):
        functions.append(m.group(1).split("::")[-1])
    return classes, functions


def generate() -> str:
    classes: dict[str, Class] = {}
    functions: list[Function] = []
    impls: list = []
    for path in sorted(SRC.glob("*.rs")):
        parse_file(path, classes, functions, impls)
    REGISTRY.clear()
    REGISTRY.update({"Vec3": "Vec3", "Vec2": "Vec2",
                     "AttributeValue": "AttributeValue", "Error": "Error"})
    for c in classes.values():
        REGISTRY[c.rust_name] = c.pyname
        REGISTRY.setdefault(c.pyname, c.pyname)
    # impl blocks -> members (parse_file recorded rust type names)
    members_by_rust: dict[str, list[dict]] = {}
    for rust_name, path, start, _docs in impls:
        if rust_name in classes or True:
            parse_impl_members(path, start, rust_name, classes, members_by_rust)
    # map rust struct -> pyname
    rust_to_py = {c.rust_name: c.pyname for c in classes.values()}
    # also match impls whose rust name equals a pyname already
    for c in classes.values():
        rust_to_py.setdefault(c.pyname, c.pyname)

    old = STUB.read_text(encoding="utf-8") if STUB.exists() else ""
    old_classes, old_functions, _ = load_stub_order(old)

    def order(names, old_list):
        seen = set()
        out = [n for n in old_list if n in names and not seen.add(n)]
        out += [n for n in names if n not in out]
        return out

    class_order = order(list(classes), old_classes)
    # functions: python names of parsed functions
    fn_by_name = {f.pyname: f for f in functions
                  if not f.pyname.startswith("_")
                  or (f.pyname.startswith("__") and f.pyname.endswith("__"))}
    fn_order = order(list(fn_by_name), old_functions)

    # fields for classes from #[pyo3(get/set)] struct fields
    parse_struct_fields(classes)

    # names the generator produces per class (for the carry-over filter)
    produced: dict[str, set[str]] = {}
    for pyname, cls in classes.items():
        names = {f[0] for f in cls.fields}
        for m in members_by_rust.get(cls.rust_name, []) or []:
            names.add(m["pyname"])
        produced[pyname] = names
    carry = old_carryovers(old, produced)

    # header = everything before the first class the generator emits
    # (module docstring, imports, aliases, __version__, class Error, ...)
    header = ""
    cut = -1
    for pyname in class_order:
        at = old.find(f"class {pyname}:")
        if at >= 0:
            cut = at
            header = old[:at]
            break
    # module-level aliases the hand file parked between classes
    # (ParticleCollision = Literal[...]) stay module-level in the output
    if cut >= 0:
        extra: list[str] = []
        tail = old[cut:].splitlines()
        k = 0
        while k < len(tail):
            if re.match(r"[A-Z][A-Za-z0-9_]*\s*=\s*.+$", tail[k]):
                stmt = [tail[k]]
                depth = tail[k].count("[") - tail[k].count("]") \
                    + tail[k].count("(") - tail[k].count(")")
                while depth > 0 and k + 1 < len(tail):
                    k += 1
                    stmt.append(tail[k])
                    depth += tail[k].count("[") - tail[k].count("]") \
                        + tail[k].count("(") - tail[k].count(")")
                extra.extend(stmt)
            k += 1
        if extra:
            header = header.rstrip("\n") + "\n\n" + "\n".join(extra) + "\n"
    lines: list[str] = []
    if header:
        lines.append(header.rstrip("\n") + "\n")
    for i, pyname in enumerate(class_order):
        cls = classes[pyname]
        members = members_by_rust.get(cls.rust_name, [])
        if not members:
            members = members_by_rust.get(pyname, [])
        block = render_class(cls, members, carry.get(pyname))
        if i or header:
            lines.append("")
        lines.extend(block)
    if fn_order:
        lines.append("")
    for i, pyname in enumerate(fn_order):
        if i:
            lines.append("")
        lines.extend(render_function(fn_by_name[pyname]))
    text = "\n".join(lines)
    if not text.endswith("\n"):
        text += "\n"
    return text


def old_carryovers(old_text: str, produced: dict[str, set[str]]) -> dict:
    """Curated class-level annotations the generator does not produce.

    ``ParticleEmitter`` and ``Weather`` expose their fields dynamically
    (``__getattr__`` over the engine struct), so no PyO3 signature carries
    them — the hand stub documented them. Keep exactly those lines (with
    their docstrings) and only when the name is otherwise missing.
    """
    out: dict[str, list[str]] = {}
    cur: str | None = None
    in_doc = False
    lines = old_text.splitlines()
    i = 0
    while i < len(lines):
        m = re.match(r"class ([A-Za-z0-9_]+):", lines[i])
        if m:
            cur = m.group(1)
            in_doc = False
            i += 1
            continue
        if cur is None:
            i += 1
            continue
        if re.match(r"^class |^def ", lines[i]):
            cur = None
            in_doc = False
            continue
        was_in_doc = in_doc
        if lines[i].count('"""') % 2 == 1:
            in_doc = not in_doc
        if was_in_doc:
            i += 1
            continue
        # class-level type aliases (ParticleCollision = Literal[...])
        m = re.match(r"    ([A-Z][A-Za-z0-9_]*)\s*=\s*.+$", lines[i])
        if m:
            out.setdefault(cur, []).append(lines[i])
            i += 1
            continue
        m = re.match(r"    ([a-z_][a-z0-9_]*):\s*(.+)$", lines[i])
        if m and m.group(1) not in produced.get(cur, set()):
            block = [lines[i]]
            j = i + 1
            # an indented docstring may follow the annotation
            if j < len(lines) and lines[j].strip().startswith('"""'):
                while j < len(lines):
                    block.append(lines[j])
                    stripped = lines[j].strip()
                    if j > i and stripped.endswith('"""') and (
                            stripped == '"""' or len(stripped) > 3):
                        break
                    j += 1
            out.setdefault(cur, []).extend(block)
            i = j if j == i + 1 else j + 1
            continue
        i += 1
    return out


def parse_struct_fields(classes: dict):
    """`#[pyo3(get)]` / `#[pyo3(get, set)]` struct fields -> annotations."""
    for path in sorted(SRC.glob("*.rs")):
        lines = path.read_text(encoding="utf-8").splitlines()
        i = 0
        while i < len(lines):
            s = lines[i].strip()
            if re.match(r"(?:pub\s+)?struct\s+([A-Za-z0-9_]+)", s):
                m = re.match(r"(?:pub\s+)?struct\s+([A-Za-z0-9_]+)", s)
                rust = m.group(1)
                cls = next((c for c in classes.values()
                            if c.rust_name == rust), None)
                i += 1
                want_field = False
                while i < len(lines) and not lines[i].strip().startswith("}"):
                    t = lines[i].strip()
                    if t.startswith("#[pyo3("):
                        if "get" in t:
                            want_field = True
                        # attr and field can share one line
                        after = t[t.rfind("]") + 1:].strip().rstrip(",")
                        fm = re.match(
                            r"(?:pub\s+)?([A-Za-z0-9_]+)\s*:\s*(.+)$", after)
                        if fm and cls is not None:
                            cls.fields.append((fm.group(1),
                                               rust_to_pyi(fm.group(2),
                                                           cls.pyname)))
                            want_field = False
                        i += 1
                        continue
                    if t.startswith("#["):
                        want_field = False
                        i += 1
                        continue
                    fm = re.match(r"(?:pub\s+)?([A-Za-z0-9_]+)\s*:\s*(.+),?$",
                                  t)
                    if fm and cls is not None and want_field:
                        cls.fields.append(
                            (fm.group(1), rust_to_pyi(fm.group(2), cls.pyname)))
                    if not t.startswith("///"):
                        want_field = False
                    i += 1
            i += 1


INDEX_START = "<!-- generated:bound-name-index:start -->"
INDEX_END = "<!-- generated:bound-name-index:end -->"
API_REFERENCE = ROOT / "docs" / "wiki" / "api-reference.md"


def _first_line(docs: list[str]) -> str:
    for ln in docs:
        s = ln.strip()
        if s:
            return s
    return ""


def render_index(stub_text: str) -> str:
    """The api-reference index block for every public name in the stub."""
    import ast
    tree = ast.parse(stub_text)
    classes, functions, aliases = [], [], []
    summaries: dict[str, str] = {}
    for node in tree.body:
        if isinstance(node, ast.ClassDef):
            classes.append(node.name)
            doc = ast.get_docstring(node) or ""
        elif isinstance(node, ast.FunctionDef):
            functions.append(node.name)
            doc = ast.get_docstring(node) or ""
        elif isinstance(node, ast.Assign):
            for t in node.targets:
                if isinstance(t, ast.Name) and not t.id.startswith("__"):
                    aliases.append(t.id)
            doc = ""
        else:
            continue
        first = (doc.strip().splitlines() or [""])[0].strip()
        summaries[node.name if hasattr(node, "name") else ""] = first
    out = [INDEX_START,
           "## Index of every bound name",
           "",
           "Generated from the PyO3 signatures by",
           "`scripts/gen_core_stub.py` — every name `automata._core` binds,",
           "so a bound API can never go undocumented. The prose above stays",
           "hand-written; this table is the completeness floor.",
           ""]
    for title, names in (("Classes", classes), ("Functions", functions),
                         ("Type aliases", aliases)):
        if not names:
            continue
        out += [f"### {title}", "", "| Name | Summary |", "|---|---|"]
        for n in sorted(names):
            s = summaries.get(n, "").replace("|", "\\|")
            out.append(f"| `{n}` | {s} |")
        out.append("")
    out.append(INDEX_END)
    return "\n".join(out)


def write_index(stub_text: str) -> bool:
    """Rewrite the generated block in api-reference.md. True if changed."""
    block = render_index(stub_text)
    text = API_REFERENCE.read_text(encoding="utf-8")
    if INDEX_START in text and INDEX_END in text:
        head = text.split(INDEX_START)[0]
        tail = text.split(INDEX_END)[1]
        new = head + block + tail
    else:
        new = text.rstrip("\n") + "\n\n" + block + "\n"
    if new != text:
        API_REFERENCE.write_text(new, encoding="utf-8")
        return True
    return False


def index_is_current(stub_text: str) -> bool:
    block = render_index(stub_text)
    text = API_REFERENCE.read_text(encoding="utf-8")
    return block in text


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--check", action="store_true",
                    help="exit 1 when the stub would change")
    ap.add_argument("-o", "--output", type=Path, default=None)
    args = ap.parse_args(argv)
    text = generate()
    out = args.output or STUB
    if args.check:
        current = out.read_text(encoding="utf-8") if out.exists() else ""
        if current != text:
            sys.stderr.write(
                "_core.pyi is stale: run `python3 scripts/gen_core_stub.py`\n")
            return 1
        if not args.output and not index_is_current(text):
            sys.stderr.write(
                "api-reference index is stale: "
                "run `python3 scripts/gen_core_stub.py`\n")
            return 1
        print("_core.pyi is up to date")
        return 0
    out.write_text(text, encoding="utf-8")
    print(f"wrote {out} ({len(text.splitlines())} lines)")
    if not args.output and write_index(text):
        print(f"wrote the bound-name index in {API_REFERENCE.relative_to(ROOT)}")
    if _unknown:
        print(f"unmapped Rust types ({len(_unknown)}):", file=sys.stderr)
        for t in sorted(_unknown):
            print(f"  {t}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
