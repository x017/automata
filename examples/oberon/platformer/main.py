#!/usr/bin/env python3
"""Plays the platformer outside the editor.

    python examples/oberon/platformer/main.py             # in a window
    python examples/oberon/platformer/main.py --headless  # no window, 600 frames
    python examples/oberon/platformer/main.py --level 2   # the cave

A/D or the arrows run, Space jumps (hold it for a higher jump).
"""

import os
import sys

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))
LEVELS = {"1": "level.ron", "2": "level2.ron"}


def main(argv):
    level = argv[argv.index("--level") + 1] if "--level" in argv[:-1] else "1"
    name = LEVELS.get(level)
    if name is None:
        sys.exit(f"there's no level {level} (try {', '.join(LEVELS)})")
    path = os.path.join(HERE, name)
    if "--headless" in argv:
        frames = at.run_scene(path, headless=True, max_frames=600)
        print(f"ran {frames} frames of {name}")
    else:
        at.run_scene(path, title="Pixel Peaks")


if __name__ == "__main__":
    main(sys.argv[1:])
