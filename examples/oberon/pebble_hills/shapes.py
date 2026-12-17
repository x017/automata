"""Pebble Hills' shared geometry, used by ``build_art.py`` (to draw it) and
``build_level.py`` (to collide with it), so pictures and colliders match.
Plain Python, no dependencies. Units are cells; the y axis points up.
"""

import math

WIDTH, HEIGHT = 48, 22  # the level, in cells
PPU = 8  # pixels per cell in the big pictures (hills, half-pipe, cage)

# The hills: a picture HILLS_SIZE cells big, bottom left at HILLS_AT. Its
# collider is traced from its opaque pixels (Collider2D.outline).
HILLS_AT = (2.0, 1.0)
HILLS_SIZE = (20, 6)


def hill_height(u):
    """The hills' height ``u`` cells from their left edge."""
    h = 2.4 + 1.6 * math.sin(u * 0.55) + 0.45 * math.sin(u * 1.3 + 1.0)
    return max(0.4, min(HILLS_SIZE[1] - 0.2, h))


# The half-pipe: an open polyline, a parabola from rim to rim.
PIPE_CENTRE_X = 33.0
PIPE_HALF_WIDTH = 7
PIPE_BOTTOM = 1.4
PIPE_DEPTH = 6.0


def pipe_points():
    """The half-pipe's points, left rim to right rim, in the world."""
    return [
        (PIPE_CENTRE_X + i, PIPE_BOTTOM + PIPE_DEPTH * (i / PIPE_HALF_WIDTH) ** 2)
        for i in range(-PIPE_HALF_WIDTH, PIPE_HALF_WIDTH + 1)
    ]


# The cage: a closed polyline, a hexagon with a ball bouncing inside.
CAGE_CENTRE = (8.0, 15.0)
CAGE_RADIUS = 3.0


def cage_points():
    """The cage's corners round its centre (relative, flat top)."""
    return [
        (CAGE_RADIUS * math.cos(math.pi / 3 * i), CAGE_RADIUS * math.sin(math.pi / 3 * i)) for i in range(6)
    ]


# The ramp: a plank whose collider is a single segment.
RAMP_FROM = (35.0, 14.0)
RAMP_TO = (45.0, 10.5)
