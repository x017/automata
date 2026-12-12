"""An entity left out of the slow motion: its seconds, timers and keyframe
clip run on real time."""


def start(entity, ctx):
    entity.time_scale = 1.0
    entity.attributes["own"] = 0.0
    entity.attributes["fired_at"] = 0
    ctx.after(0.24, fire, entity, ctx)


def fire(entity, ctx):
    entity.attributes["fired_at"] = ctx.time.frame


def update(entity, ctx):
    entity.attributes["own"] += ctx.time.delta
    entity.attributes["own_scale"] = entity.time_scale
