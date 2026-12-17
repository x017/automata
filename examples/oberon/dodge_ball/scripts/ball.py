"""ball: rolls straight across the arena and hurts the player it touches.

The arena gives each ball its speed and direction when it spawns it: the
attribute "velocity", in metres per second along x, y and z.
"""

import math

RADIUS = 0.45  # the prefab's sphere is 0.9 across
PLAYER_RADIUS = 0.4  # half the player's width
PLAYER_HALF_HEIGHT = 0.8
EDGE = 13.0  # gone once this far out


def update(entity, ctx):
    vx, _, vz = entity.attributes["velocity"]
    x, y, z = entity.transform.position
    x += vx * ctx.time.delta
    z += vz * ctx.time.delta
    entity.transform.position = (x, y, z)
    if abs(x) > EDGE or abs(z) > EDGE:
        entity.despawn()
        return

    px, py, pz = ctx.scene["Player"].transform.position
    close = math.hypot(px - x, pz - z) < RADIUS + PLAYER_RADIUS
    under = py - PLAYER_HALF_HEIGHT < y + RADIUS  # a jump clears it
    if close and under:
        ctx.publish("player_hit", entity.name)
        entity.despawn()
