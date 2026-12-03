"""The drone: the server sweeps it across the far end, fast.

A ``server`` Network Object, so only the server's script moves it. Other
machines show it a little in the past (they wait for the next update to
glide to), which is why the server checks shots against where each
shooter saw it (see ``game.py``).
"""

import math


def update(entity, ctx):
    if not entity.net.mine:
        return
    sweep = float(entity.attributes.get("sweep", 5.0))
    period = max(0.5, float(entity.attributes.get("period", 3.0)))
    t = entity.state.get("t", 0.0) + ctx.time.delta
    entity.state["t"] = t
    _, y, z = entity.transform.position
    entity.transform.position = (sweep * math.sin(2 * math.pi * t / period), y, z)
