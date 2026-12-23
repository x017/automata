"""Two editor extensions: scatter cubes around the selection, and
import a CSV level.

With the editor open and the link on (Settings ▸ AI Link)::

    python -m automata.ext list
    python -m automata.ext run scatter --ask
    python -m automata.ext run import_csv levels/one.csv

The CSV rows are ``name,kind,x,y,z``; ``#`` starts a comment.
"""

from __future__ import annotations

import csv
import math
from pathlib import Path

from automata import ext


@ext.tool("Scatter rocks", help="Ring cubes around every selected entity.")
def scatter(ctx: ext.Context, count: int = 8, spread: float = 3.0, height: float = 0.5) -> None:
    """Place ``count`` cubes in a ring, ``spread`` around each selection."""
    scene = ctx.scene
    selected = set(scene["selected"])
    spots = [e for e in scene["entities"] if e["id"] in selected and "position" in e]
    if not spots:
        ctx.log("nothing selected — click entities in the Hierarchy first")
        return
    made = 0
    for spot in spots:
        x, y, z = spot["position"]
        for i in range(count):
            angle = 2.0 * 3.141592653589793 * i / count
            ctx.create(
                kind="Cube",
                name=f"rock{spot['id']}_{i}",
                position=(x + math.cos(angle) * spread,
                y + height,
                z + math.sin(angle) * spread,),
            )
            made += 1
    ctx.log(f"placed {made} cubes around {len(spots)} entities — Ctrl+Z takes them back")


@ext.importer("*.csv", name="CSV level")
def import_csv(path: str, ctx: ext.Context) -> None:
    """One entity per row: ``name,kind,x,y,z`` (``#`` comments a row)."""
    full = Path(path)
    if not full.is_absolute() and ctx.project_root is not None:
        full = ctx.project_root / full
    if not full.is_file():
        ctx.log(f"no such file: {full}")
        return
    made = 0
    with open(full, newline="", encoding="utf-8") as handle:
        for row in csv.reader(handle):
            if not row or row[0].lstrip().startswith("#"):
                continue
            if len(row) < 5:
                ctx.log(f"skipping {full.name}:{made + 1} — want name,kind,x,y,z")
                continue
            name, kind, x, y, z = (cell.strip() for cell in row[:5])
            ctx.create(kind=kind, name=name, position=(float(x), float(y), float(z)))
            made += 1
    ctx.log(f"imported {made} entities from {full.name} — save with ctx.save() when happy")


@ext.menu("Level", "Import CSV…")
def import_csv_menu(path: str, ctx: ext.Context) -> None:
    """The menu form of the importer — live once the editor host lands."""
    import_csv(path, ctx)


@ext.panel("Selection stats")
def selection_stats(ctx: ext.Context) -> dict:
    """How many entities the scene has, and how many are selected."""
    scene = ctx.scene
    return {"entities": len(scene["entities"]), "selected": len(scene["selected"])}

