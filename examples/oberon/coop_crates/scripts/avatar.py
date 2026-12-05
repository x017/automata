"""An avatar: its owner walks it with WASD or the arrow keys.

Every machine runs this on every avatar, but only the owner's machine moves
it (``entity.net.mine``); the other copies follow what arrives. Crates are
the server's: walking into one is enough, the server pushes it.

``COOP_AUTOPILOT=push`` walks your avatar straight up its lane until its
crate is on the pad (for tests and demos).
"""

import os

#: Where the autopilot stops: the pad's z plus the push reach.
PUSH_TO_Z = -3.5 + 0.9
#: Avatars stay inside the walls.
BOUNDS = 7.5


def update(entity, ctx):
    if not entity.net.mine:
        return
    speed = float(entity.attributes.get("speed", 4.0))
    x, y, z = entity.transform.position
    st = entity.state
    st.setdefault("lane_x", x)
    if os.environ.get("COOP_AUTOPILOT") == "push":
        dx, dz = st["lane_x"] - x, PUSH_TO_Z - z
    else:
        dx = ctx.input.axis("a", "d") + ctx.input.axis("left", "right")
        dz = ctx.input.axis("w", "s") + ctx.input.axis("up", "down")
    dist = (dx * dx + dz * dz) ** 0.5
    if dist < 1e-3:
        return
    step = min(dist, speed * ctx.time.delta)
    nx = max(-BOUNDS, min(BOUNDS, x + dx / dist * step))
    nz = max(-BOUNDS, min(BOUNDS, z + dz / dist * step))
    entity.transform.position = (nx, y, nz)
