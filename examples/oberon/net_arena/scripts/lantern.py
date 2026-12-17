"""The lantern: the server bobs it. Its Network Object has a ``range`` of
6 m, so only players with something of theirs that close are sent it
(interest management); everyone else's copy waits where they last saw it,
with ``entity.net.relevant`` False."""

import math


def update(entity, ctx):
    if not entity.net.mine:
        return
    t = entity.state.get("t", 0.0) + ctx.time.delta
    entity.state["t"] = t
    x, _, z = entity.transform.position
    entity.transform.position = (x, 1.5 + 0.5 * math.sin(t * 2.0), z)
