"""The extension runner: ``python -m automata.ext list|run …``.

`list` reads the project's ``extensions/`` folder and prints what it
declares — no editor needed. `run` loads the same folder, connects to
the open editor over the editor link, and calls one tool or importer
with a :class:`~automata.ext.Context`.
"""

from __future__ import annotations

import argparse
import sys
import traceback
from typing import Any, Optional

from . import Context, Decl, ExtensionError, Param, declarations, load_dir
from ._link import Client, LinkError, link_info


def _param(decl: Decl, name: str) -> Param:
    for p in decl.params:
        if p.name == name:
            return p
    known = ", ".join(p.name for p in decl.params) or "(none)"
    raise ExtensionError(f"{decl.name} has no parameter {name!r} — it has: {known}")


def _parse_value(param: Param, raw: str) -> Any:
    """One ``--set``/positional/asked string, in the parameter's type."""
    value_type = param.type
    if value_type is bool:
        lowered = raw.strip().lower()
        if lowered in ("1", "true", "yes", "y", "on"):
            return True
        if lowered in ("0", "false", "no", "n", "off"):
            return False
        raise ExtensionError(f"{param.name}: write true or false, not {raw!r}")
    if value_type in (int, float):
        try:
            return value_type(raw)
        except ValueError:
            raise ExtensionError(
                f"{param.name}: {raw!r} isn't a {value_type.__name__}"
            ) from None
    return raw


def _ask(param: Param) -> Any:
    """Prompt once per line until the parameter has a value."""
    if param.required:
        prompt = f"{param.name} ({param.type_name}): "
    else:
        prompt = f"{param.name} ({param.type_name}) [{param.default!r}]: "
    while True:
        try:
            raw = input(prompt)
        except EOFError:
            raise ExtensionError(f"{param.name}: no value given") from None
        raw = raw.strip()
        if not raw:
            if param.required:
                continue
            return param.default
        try:
            return _parse_value(param, raw)
        except ExtensionError as err:
            print(err, file=sys.stderr)


def _values_for(decl: Decl, args: argparse.Namespace) -> dict[str, Any]:
    """Turn --set, positional values and --ask into keyword arguments."""
    provided: dict[str, Any] = {}
    for item in args.set:
        name, sep, raw = item.partition("=")
        if not sep:
            raise ExtensionError(f"--set wants name=value, got {item!r}")
        provided[name] = _parse_value(_param(decl, name), raw)
    pending = [p for p in decl.params if p.name not in provided and p.required]
    if len(args.values) > len(pending):
        raise ExtensionError(
            f"{decl.name} takes {len(pending)} value(s), got {len(args.values)} "
            "(values fill the required parameters, in order; use --set or "
            "--ask for the rest)"
        )
    for param, raw in zip(pending, args.values):
        provided[param.name] = _parse_value(param, raw)
    if args.ask:
        for param in decl.params:
            if param.name not in provided:
                provided[param.name] = _ask(param)
    missing = [p.name for p in decl.params if p.required and p.name not in provided]
    if missing:
        raise ExtensionError(
            f"{decl.name} needs {', '.join(missing)} — pass "
            f"{'them' if len(missing) > 1 else 'it'} as a value, use "
            "--set name=value, or add --ask"
        )
    return provided


def _load(args: argparse.Namespace) -> Optional[int]:
    """Load the folder; on failure print every problem and return 1."""
    try:
        load_dir(args.dir)
    except ExtensionError as err:
        print(err, file=sys.stderr)
        return 1
    return None


def _cmd_list(args: argparse.Namespace) -> int:
    failed = _load(args)
    if failed is not None:
        return failed
    decls = declarations()
    if not decls:
        print(f"no extensions in {args.dir}/ — drop a .py file in there")
        return 0
    files: dict[str, list[Decl]] = {}
    for decl in decls:
        files.setdefault(decl.file, []).append(decl)
    for file, items in files.items():
        print(file)
        for decl in items:
            tail = f" ({decl.signature})" if decl.signature else ""
            if decl.kind == "menu":
                tail = f"{tail} — needs the editor UI"
            elif decl.kind == "panel":
                tail = f"{tail} — needs the editor UI"
            print(f"  {decl.kind:<8} {decl.name:<20} {decl.label}{tail}")
    return 0


def _cmd_run(args: argparse.Namespace) -> int:
    failed = _load(args)
    if failed is not None:
        return failed
    matches = [d for d in declarations() if d.name == args.name]
    if not matches:
        print(
            f"no extension named {args.name!r} — try: python -m automata.ext list",
            file=sys.stderr,
        )
        return 1
    if len(matches) > 1:
        files = ", ".join(d.file for d in matches)
        print(f"{args.name!r} is declared in more than one file: {files}", file=sys.stderr)
        return 1
    decl = matches[0]
    if not decl.runnable:
        print(
            f"{decl.name} is a {decl.kind}: {decl.kind}s need the editor UI, "
            "which lands with the editor host — for now run a tool or an "
            "importer from this list",
            file=sys.stderr,
        )
        return 1
    try:
        values = _values_for(decl, args)
        info = link_info()
        with Client(info) as client:
            ctx = Context(client, info, name=decl.name)
            kwargs = dict(values)
            if decl.takes_ctx:
                kwargs["ctx"] = ctx
            decl.func(**kwargs)
    except (ExtensionError, LinkError, ValueError) as err:
        print(err, file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        print("stopped", file=sys.stderr)
        return 130
    except Exception:
        traceback.print_exc()
        return 1
    return 0


def main(argv: Optional[list[str]] = None) -> int:
    parser = argparse.ArgumentParser(
        prog="python -m automata.ext",
        description="List and run the Oberon extensions in this project.",
    )
    sub = parser.add_subparsers(dest="command", required=True)
    p_list = sub.add_parser(
        "list", help="show what the project's extensions folder declares"
    )
    p_run = sub.add_parser("run", help="run one tool or importer against the open editor")
    for p in (p_list, p_run):
        p.add_argument(
            "--dir",
            default="extensions",
            metavar="FOLDER",
            help="the extensions folder (default: ./extensions)",
        )
    p_run.add_argument("name", help="the function name to run (see list)")
    p_run.add_argument(
        "values",
        nargs="*",
        metavar="VALUE",
        help="required parameters, in order",
    )
    p_run.add_argument(
        "--ask", action="store_true", help="prompt for every parameter"
    )
    p_run.add_argument(
        "--set",
        action="append",
        default=[],
        metavar="NAME=VALUE",
        help="set a parameter by name (repeatable)",
    )
    args, rest = parser.parse_known_args(argv)
    if rest:
        # argparse can't match positionals that an option interrupted
        # (`run tool --dir d file.csv`); they arrive here instead. Pure
        # leftovers are values — anything option-shaped is a real error.
        if args.command == "run" and not any(tok.startswith("-") for tok in rest):
            args.values = rest + list(args.values)
        else:
            parser.error("unrecognized arguments: " + " ".join(rest))
    if args.command == "list":
        return _cmd_list(args)
    return _cmd_run(args)


if __name__ == "__main__":
    sys.exit(main())
