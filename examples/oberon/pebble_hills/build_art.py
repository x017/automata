#!/usr/bin/env python3
"""Draws Pebble Hills' pixel art into ``sprites/`` (no dependencies).

    python examples/oberon/pebble_hills/build_art.py

The tileset, hero and sky come from the platformer example's drawing code
(``../platformer/build_art.py``). This adds:

* ``hills.png``: the rolling hills (their collider is traced from it);
* ``pipe.png``: the half-pipe's rail on its trestles;
* ``cage.png``: the hexagonal cage;
* ``props.png``: 8 frames of 16 px in a row: 0 a boulder, 1 a crescent
  rock (concave), 2 a pebble, 3 a plank (the ramp), 4 the rock dropper.

The shapes come from ``shapes.py``, which ``build_level.py`` uses for the
colliders, so what you see is what collides.
"""

import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "sprites")
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(HERE, "..", "platformer"))
import build_art as base  # noqa: E402  (the platformer's drawing kit)
import shapes  # noqa: E402

T = 16
P = shapes.PPU


def hills():
    w, h = shapes.HILLS_SIZE
    img = base.Image(w * P, h * P)
    for x in range(img.w):
        top = round(shapes.hill_height((x + 0.5) / P) * P)
        for d in range(top):
            y = img.h - 1 - d  # rows run down from the top
            depth = top - 1 - d
            if depth < 2:
                c = base.GRASS_LIGHT if depth == 0 else base.GRASS
            elif depth < 4:
                c = base.GRASS_DARK
            else:
                n = base.noise(x, y, 7)
                c = base.DIRT_DARK if n < 0.12 else base.DIRT_LIGHT if n > 0.9 else base.DIRT
            img.set(x, y, c)
    return img


def pipe():
    """The rail along the curve and a trestle under every other point."""
    pts = shapes.pipe_points()
    left = pts[0][0]
    top = max(y for _, y in pts)
    img = base.Image(round((pts[-1][0] - left) * P) + 1, round(top * P) + 1)

    def at(x, y):
        return round((x - left) * P), img.h - 1 - round(y * P)

    for i, (x, y) in enumerate(pts):
        if i % 2 == 0:
            px, py = at(x, y)
            img.rect(px - 1, py, 2, img.h - py, base.WOOD_DARK)
    for i in range(len(pts) - 1):
        (x0, y0), (x1, y1) = pts[i], pts[i + 1]
        steps = 3 * P
        for s in range(steps + 1):
            t = s / steps
            px, py = at(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t)
            img.set(px, py, base.STONE_LIGHT)
            img.set(px, py + 1, base.STONE)
            img.set(px, py + 2, base.STONE_DARK)
    return img


def cage():
    r = shapes.CAGE_RADIUS
    size = round(2 * r * P) + 4
    img = base.Image(size, size)
    corners = shapes.cage_points()
    for i, (x0, y0) in enumerate(corners):
        x1, y1 = corners[(i + 1) % len(corners)]
        steps = 4 * P
        for s in range(steps + 1):
            t = s / steps
            px = round((x0 + (x1 - x0) * t + r) * P) + 2
            py = size - 1 - (round((y0 + (y1 - y0) * t + r) * P) + 2)
            img.rect(px - 1, py - 1, 2, 2, base.STONE if i % 2 else base.STONE_LIGHT)
    return img


def rock(inside, seed):
    """A speckled stone wherever ``inside(x, y)`` (16 × 16, y down)."""
    img = base.Image(T, T)
    for x in range(T):
        for y in range(T):
            if inside(x, y):
                edge = not all(inside(x + dx, y + dy) for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)))
                n = base.noise(x, y, seed)
                if edge:
                    c = base.STONE_DARK
                elif n < 0.2 or y > 11:
                    c = base.STONE_DARK if n < 0.1 else base.STONE
                else:
                    c = base.STONE_LIGHT if y < 6 else base.STONE
                img.set(x, y, c)
    return img


def boulder():
    def inside(x, y):
        a = math.atan2(y - 8.5, x - 7.5)
        r = 6.8 + 0.9 * math.sin(3 * a) + 0.5 * math.cos(5 * a)
        return 0 <= x < T and 0 <= y < T and (x - 7.5) ** 2 + (y - 8.5) ** 2 < r * r

    return rock(inside, 3)


def crescent():
    def inside(x, y):
        outer = (x - 7.5) ** 2 + (y - 7.5) ** 2 < 7.2**2
        bite = (x - 7.5) ** 2 + (y - 2.0) ** 2 < 6.0**2
        return 0 <= x < T and 0 <= y < T and outer and not bite

    return rock(inside, 5)


def pebble():
    img = base.Image(T, T)
    for x in range(T):
        for y in range(T):
            d = (x - 7.5) ** 2 + (y - 7.5) ** 2
            if d < 56:
                c = base.SLIME_DARK if d > 40 else base.SLIME if (x - 5) ** 2 + (y - 5) ** 2 > 6 else base.WHITE
                img.set(x, y, c)
    return img


def plank():
    img = base.Image(T, T)
    img.rect(0, 6, T, 4, base.WOOD)
    img.rect(0, 6, T, 1, base.hexc("e09a55"))
    img.rect(0, 9, T, 1, base.WOOD_DARK)
    for x in (3, 12):
        img.set(x, 7, base.WOOD_DARK)
    return img


def dropper():
    img = base.Image(T, T)
    for y in range(2, 11):
        inset = (y - 2) // 2
        img.rect(1 + inset, y, T - 2 - 2 * inset, 1, base.WOOD if y % 3 else base.WOOD_DARK)
    img.rect(6, 11, 4, 3, base.STONE_DARK)
    img.rect(1, 2, T - 2, 1, base.INK)
    return img


def props():
    sheet = base.Image(T * 8, T)
    for i, frame in enumerate((boulder(), crescent(), pebble(), plank(), dropper())):
        sheet.paste(frame, i * T, 0)
    return sheet


def images():
    return {
        "tiles.png": base.tileset(),
        "hero.png": base.hero_sheet(),
        "sky.png": base.sky(),
        "hills.png": hills(),
        "pipe.png": pipe(),
        "cage.png": cage(),
        "props.png": props(),
    }


def main(out=OUT):
    os.makedirs(out, exist_ok=True)
    for name, img in images().items():
        img.save(os.path.join(out, name))
        print(f"wrote sprites/{name} ({img.w}x{img.h})")


if __name__ == "__main__":
    main()
