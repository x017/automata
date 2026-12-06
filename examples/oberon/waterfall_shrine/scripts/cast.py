"""The ward casts: every few seconds a flare of stars bursts from it.

The flare is an effect file (`effects/flare.particles`), so change how it
looks in the Particle editor rather than here.
"""

import random

FLARE = "effects/flare.particles"


def cast(entity, ctx):
    ctx.particles.burst(FLARE, entity)
    entity.attributes["casts"] = entity.attributes.get("casts", 0) + 1
    ctx.after(random.uniform(2.0, 4.0), cast, entity, ctx)  # and again, a while later


def start(entity, ctx):
    entity.attributes["casts"] = 0
    ctx.after(random.uniform(0.5, 1.5), cast, entity, ctx)
