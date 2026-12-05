#!/usr/bin/env python3
"""Draws Cloud Tower's pixel art into ``sprites/`` (no dependencies).

    python examples/oberon/cloud_tower/build_art.py

The tileset, hero and sky come from the platformer example's drawing code
(``../platformer/build_art.py``), so the two games match. This adds
``props.png``: 8 frames of 16 px in a row:

* 0: a wooden plank, the one-way ledge tile;
* 1: a cloud, for the one-way cloud platforms;
* 2: a pellet;
* 3: a striped steel gate;
* 4: a hopper.
"""

import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "sprites")
sys.path.insert(0, os.path.join(HERE, "..", "platformer"))
import build_art as base  # noqa: E402  (the platformer's drawing kit)

T = 16


def plank():
    img = base.Image(T, T)
    img.rect(0, 1, T, 5, base.WOOD)
    img.rect(0, 1, T, 1, base.hexc("e09a55"))
    img.rect(0, 5, T, 1, base.WOOD_DARK)
    for x in (3, 12):
        img.set(x, 3, base.WOOD_DARK)  # nails
    # Two brackets under it, so it reads as a ledge you can jump through.
    for x in (2, 13):
        img.rect(x, 6, 1, 4, base.WOOD_DARK)
    return img


def cloud():
    img = base.Image(T, T)
    for x in range(T):
        for y in range(4, 13):
            bumps = 4 + 2 * ((x // 4) % 2)
            if y >= bumps and not (y > 10 and (x < 1 or x > 14)):
                img.set(x, y, base.WHITE if y < 10 else base.hexc("c9d4ea"))
    return img


def pellet():
    img = base.Image(T, T)
    for x in range(T):
        for y in range(T):
            d = (x - 7.5) ** 2 + (y - 7.5) ** 2
            if d < 9:
                img.set(x, y, base.GOLD_LIGHT if d < 3 else base.GOLD)
            elif d < 16:
                img.set(x, y, base.GOLD_DARK)
    return img


def gate():
    img = base.Image(T, T)
    img.rect(0, 5, T, 6, base.STONE)
    img.rect(0, 5, T, 1, base.STONE_LIGHT)
    img.rect(0, 10, T, 1, base.STONE_DARK)
    for x in range(0, T, 4):
        img.rect(x, 7, 2, 2, base.GOLD)
    return img


def hopper():
    img = base.Image(T, T)
    for y in range(2, 11):
        inset = (y - 2) // 2
        img.rect(1 + inset, y, T - 2 - 2 * inset, 1, base.STONE if y % 3 else base.STONE_LIGHT)
    img.rect(6, 11, 4, 4, base.STONE_DARK)
    img.rect(1, 2, T - 2, 1, base.INK)
    return img


def props():
    sheet = base.Image(T * 8, T)
    for i, frame in enumerate((plank(), cloud(), pellet(), gate(), hopper())):
        sheet.paste(frame, i * T, 0)
    return sheet


def images():
    return {
        "tiles.png": base.tileset(),
        "hero.png": base.hero_sheet(),
        "sky.png": base.sky(),
        "props.png": props(),
    }


def main(out=OUT):
    os.makedirs(out, exist_ok=True)
    for name, img in images().items():
        img.save(os.path.join(out, name))
        print(f"wrote sprites/{name} ({img.w}x{img.h})")


if __name__ == "__main__":
    main()
