"""An avatar: its owner walks it with WASD or the arrow keys.

Every machine runs this script on every avatar, but only the owner's
machine moves it (``entity.net.mine``): everyone else's copy follows what
the engine receives, a tenth of a second behind, smoothly. ``steps`` is a
synced attribute: the owner counts, everyone sees the count.

``COURTYARD_WALK_TO="x,z"`` walks your avatar there by itself (for tests
and demos).
"""

import os


def update(entity, ctx):
    if not entity.net.mine:
        return
    speed = float(entity.attributes.get("speed", 4.0))
    x, y, z = entity.transform.position
    goal = os.environ.get("COURTYARD_WALK_TO")
    if goal:
        gx, gz = (float(v) for v in goal.split(","))
        dx, dz = gx - x, gz - z
        dist = (dx * dx + dz * dz) ** 0.5
        step = min(dist, speed * ctx.time.delta)
        if dist < 1e-3:
            return
        dx, dz = dx / dist * step, dz / dist * step
    else:
        dx = ctx.input.axis("a", "d") + ctx.input.axis("left", "right")
        dz = ctx.input.axis("w", "s") + ctx.input.axis("up", "down")
        length = (dx * dx + dz * dz) ** 0.5
        if length < 1e-3:
            return
        dx, dz = dx / length * speed * ctx.time.delta, dz / length * speed * ctx.time.delta
    entity.transform.position = (x + dx, y, z + dz)
    entity.attributes["steps"] = int(entity.attributes.get("steps", 0)) + 1
