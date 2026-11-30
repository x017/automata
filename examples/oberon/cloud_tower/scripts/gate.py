"""gate: slides from side to side (a kinematic body following its transform).

``amplitude`` cells either side of where it starts, ``speed`` radians per
second. Fast bodies are checked along their whole path against moving
things like this; plain ones only against fixed scenery, so a quick plain
pellet can skip past the gate between two physics steps.
"""

import math


def start(entity, ctx):
    entity.state["home"] = entity.transform.position
    entity.state["t"] = 0.0


def update(entity, ctx):
    st, a = entity.state, entity.attributes
    st["t"] += ctx.time.delta
    x, y, z = st["home"]
    entity.transform.position = (x + a.get("amplitude", 0.6) * math.sin(st["t"] * a.get("speed", 1.5)), y, z)
