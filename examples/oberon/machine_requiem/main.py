#!/usr/bin/env python3
"""Plays Machine Requiem outside the editor.

    python examples/oberon/machine_requiem/main.py
    python examples/oberon/machine_requiem/main.py --headless   # no window

WASD moves, Space jumps, the left mouse button (or J) swings a light
combo, the right button (or K) a heavy strike, Shift dodges, E fires the
pod, and the mouse turns the camera (Esc frees it).
"""

import os
import sys

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))


def main(argv):
    level = os.path.join(HERE, "level.ron")
    if "--headless" in argv:
        frames = at.run_scene(level, headless=True, max_frames=600)
        print(f"ran {frames} frames of level.ron")
    else:
        at.run_scene(level, title="Machine Requiem")


if __name__ == "__main__":
    main(sys.argv[1:])
