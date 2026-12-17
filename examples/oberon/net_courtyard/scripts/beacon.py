"""The beacon: the server circles it and counts its laps.

It's a ``server`` Network Object, so only the server's script moves it
(``entity.net.mine`` is True there, and offline). Everyone else sees it
circle, and ``laps``, a synced attribute, counts up on every machine.
"""

import math


def update(entity, ctx):
    if not entity.net.mine:
        return
    radius = float(entity.attributes.get("radius", 4.0))
    lap = max(0.1, float(entity.attributes.get("lap_time", 3.0)))
    t = entity.state.get("t", 0.0) + ctx.time.delta
    entity.state["t"] = t
    angle = 2 * math.pi * t / lap
    y = entity.transform.position[1]
    entity.transform.position = (radius * math.cos(angle), y, radius * math.sin(angle))
    entity.attributes["laps"] = int(t / lap)
