"""The autocomplete contract: every API PyO3 binds has a stub entry.

``automata/_core.pyi`` is what editors autocomplete game scripts against;
``docs/wiki/api-reference.md`` is what humans read. Both are generated
from the PyO3 signatures by ``scripts/gen_core_stub.py``, and these
tests fail CI when either drifts from the Rust source:

* a bound class or function with no stub entry (or a stub entry with
  nothing bound behind it),
* a stub or api-reference index left stale after a signature change,
* — when the native module is importable (the CI wheel) — a runtime
  attribute the stub does not describe.
"""

from __future__ import annotations

import ast
import re
import sys
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(REPO / "scripts"))

import gen_core_stub as gen  # noqa: E402  (path set up above)

STUB = REPO / "crates" / "automata-python" / "python" / "automata" / "_core.pyi"
API_REFERENCE = REPO / "docs" / "wiki" / "api-reference.md"


def _parse_source():
    """The generator's view of the Rust source (fresh, not cached)."""
    classes: dict = {}
    functions: list = []
    impls: list = []
    for path in sorted(gen.SRC.glob("*.rs")):
        gen.parse_file(path, classes, functions, impls)
    return classes, functions


def _registrations() -> tuple[set[str], set[str]]:
    """Rust names registered in lib.rs: (add_class structs, pyfunctions)."""
    lib = (gen.SRC / "lib.rs").read_text(encoding="utf-8")
    structs = set(re.findall(r"add_class::<[A-Za-z0-9_:]+::([A-Za-z0-9_]+)>",
                             lib))
    fns = {m.group(1).split("::")[-1]
           for m in re.finditer(r"wrap_pyfunction!\(\s*([A-Za-z0-9_:]+)", lib)}
    return structs, fns


def _stub_names() -> tuple[set[str], set[str], set[str]]:
    """The stub's public surface: (classes, functions, aliases)."""
    tree = ast.parse(STUB.read_text(encoding="utf-8"))
    classes = {n.name for n in tree.body if isinstance(n, ast.ClassDef)}
    functions = {n.name for n in tree.body if isinstance(n, ast.FunctionDef)}
    aliases = set()
    for n in tree.body:
        if isinstance(n, ast.Assign):
            aliases |= {t.id for t in n.targets if isinstance(t, ast.Name)}
        elif isinstance(n, ast.AnnAssign) and isinstance(n.target, ast.Name):
            aliases.add(n.target.id)
    return classes, functions, aliases


def test_every_bound_name_is_stubbed():
    """A PyO3 binding with no stub entry fails — and so does the reverse."""
    classes, functions = _parse_source()
    reg_structs, reg_fns = _registrations()
    pyi_classes, pyi_fns, _ = _stub_names()

    parsed_structs = {c.rust_name for c in classes.values()}
    assert reg_structs == parsed_structs, (
        "lib.rs registrations and parsed #[pyclass] structs disagree: "
        f"only registered {sorted(reg_structs - parsed_structs)}, "
        f"only parsed {sorted(parsed_structs - reg_structs)}")

    # every bound class is in the stub (Error is hand-written: not a pyclass)
    assert {c.pyname for c in classes.values()} <= pyi_classes
    assert pyi_classes <= {c.pyname for c in classes.values()} | {"Error"}

    # every registered function is in the stub unless its Python name is
    # private by convention (#[pyo3(name = "_...")] is bound, not documented)
    by_rust = {f.rust_name: f.pyname for f in functions}
    for rust in reg_fns:
        pyname = by_rust.get(rust)
        assert pyname is not None, f"registered fn {rust} not parsed at all"
        if not pyname.startswith("_"):
            assert pyname in pyi_fns, (
                f"{rust} binds as {pyname} but _core.pyi has no stub for it")
    # and nothing in the stub is unbound
    assert pyi_fns <= {f.pyname for f in functions}


def test_stub_and_index_are_not_stale():
    """The stub and the api-reference index match a fresh regeneration."""
    text = gen.generate()
    current = STUB.read_text(encoding="utf-8")
    assert current == text, (
        "_core.pyi is stale: run `python3 scripts/gen_core_stub.py`")
    assert gen.index_is_current(text), (
        "the api-reference bound-name index is stale: "
        "run `python3 scripts/gen_core_stub.py`")


def test_api_reference_covers_every_stub_name():
    """Every name editors autocomplete appears in the human reference."""
    classes, functions, aliases = _stub_names()
    doc = API_REFERENCE.read_text(encoding="utf-8")
    # module metadata (__version__, __build__) documents itself in the stub
    names = {n for n in classes | functions | aliases
             if not (n.startswith("__") and n.endswith("__"))}
    missing = sorted(n for n in names if f"`{n}`" not in doc)
    assert not missing, (
        "names in _core.pyi with no api-reference entry: "
        + ", ".join(missing))


def test_runtime_module_matches_stub():
    """With the real extension importable, runtime and stub agree."""
    try:
        import automata._core as core  # type: ignore
    except ImportError:
        pytest.skip("native automata._core not importable here")
    if not str(getattr(core, "__file__", "")).endswith((".so", ".pyd")):
        pytest.skip("shimmed _core, not the compiled extension")

    pyi_classes, pyi_fns, aliases = _stub_names()
    runtime_public = {n for n in dir(core) if not n.startswith("_")}
    stub_public = pyi_classes | pyi_fns | aliases
    unstubbed = sorted(runtime_public - stub_public)
    assert not unstubbed, (
        "runtime names _core.pyi does not describe: " + ", ".join(unstubbed))
    missing = sorted((pyi_classes | pyi_fns) - runtime_public)
    assert not missing, (
        "stub names missing at runtime: " + ", ".join(missing))
