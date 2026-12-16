#!/usr/bin/env python3
"""Writes the Control Room scene: a game UI made in Oberon's UI editor, with
an image panel, a widget drawn by its script, and animations.

    python examples/oberon/control_room/build_level.py   # then open it in Oberon
    cargo run -p oberon --release examples/oberon/control_room/level.ron

A beacon turns on a dark floor. ``ui/hud.ui.ron`` puts a scanner panel on
the screen: a nine-sliced frame image (``ui/panel.png``) behind a Custom
widget, ``radar``, that ``scripts/console.py`` draws each frame with circles,
arcs and lines. The panel slides in with the document's ``intro``
animation; contacts flash an ``alert`` label with the looping ``pulse``
one; and the Ping button's cooldown dial is drawn straight on ``ctx.hud``.

This script also writes ``ui/panel.png``, so it can be remade or restyled.
"""

import os
import struct
import zlib

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))

PANEL_SIZE = 24  # the frame image's size in pixels
PANEL_BORDER = 8  # its nine-slice border: corners that keep their size
FILL = (12, 20, 30, 226)
EDGE = (64, 214, 190, 255)
GLOW = (30, 92, 92, 236)


def panel_pixels(size=PANEL_SIZE):
    """A rounded frame: a dark fill inside a bright 2 px edge and a glow."""
    rows = []
    r = PANEL_BORDER - 1.0
    for y in range(size):
        row = []
        for x in range(size):
            # Distance outside the rounded rectangle's inner corner circles.
            cx = min(max(x + 0.5, r), size - r)
            cy = min(max(y + 0.5, r), size - r)
            d = ((x + 0.5 - cx) ** 2 + (y + 0.5 - cy) ** 2) ** 0.5
            inset = r - d  # pixels inside the edge
            if inset < 0:
                row.append((0, 0, 0, 0))
            elif inset < 2:
                row.append(EDGE)
            elif inset < 3.5:
                row.append(GLOW)
            else:
                row.append(FILL)
        rows.append(row)
    return rows


def write_png(path, rows):
    """An RGBA PNG without needing an image library."""
    h, w = len(rows), len(rows[0])
    raw = b"".join(b"\0" + bytes(c for px in row for c in px) for row in rows)

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    png = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
           + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))
    with open(path, "wb") as f:
        f.write(png)


def build():
    scene = at.Scene()
    scene.add(at.Entity("Environment").add(at.Environment.preset("night")))
    scene.add(
        at.Entity("Moon").add(
            at.DirectionalLight(direction=(-0.4, -1.0, -0.6), color=(0.6, 0.75, 1.0),
                                ambient=0.3)
        )
    )
    scene.add(
        at.Entity("Floor")
        .add(at.Transform(position=(0.0, -0.05, 0.0), scale=(30.0, 0.1, 30.0)))
        .add(at.MeshRenderer.cube(size=1.0, color=(0.08, 0.09, 0.11, 1.0), roughness=0.9))
    )
    scene.add(
        at.Entity("Mast")
        .add(at.Transform(position=(0.0, 1.0, -2.0), scale=(0.25, 2.0, 0.25)))
        .add(at.MeshRenderer.cube(size=1.0, color=(0.3, 0.32, 0.35, 1.0), roughness=0.7))
    )
    console = (
        at.Entity("Beacon")
        .add(at.Transform(position=(0.0, 2.25, -2.0), scale=(0.6, 0.5, 0.6)))
        .add(at.MeshRenderer.cube(size=1.0, color=(0.25, 0.84, 0.75, 1.0), roughness=0.3,
                                  metallic=0.2))
    )
    console.script = "scripts/console.py"
    scene.add(console)
    scene.add(
        at.Entity("Main Camera")
        .add(at.Transform(position=(0.0, 2.4, 4.5)))
        .add(at.Camera3D(position=(0.0, 2.4, 4.5), target=(0.0, 1.6, -2.0)))
    )
    return scene


if __name__ == "__main__":
    write_png(os.path.join(HERE, "ui", "panel.png"), panel_pixels())
    build().save(os.path.join(HERE, "level.ron"))
    print("wrote", os.path.join(HERE, "level.ron"))
