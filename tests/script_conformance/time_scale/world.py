"""Time control: a world time scale, a short freeze, and timers on game
time. Both runners slow the same things the same way."""


def start(entity, ctx):
    a = entity.attributes
    a["game"] = 0.0
    a["real"] = 0.0
    a["frozen_frames"] = 0
    a["fired_at"] = 0
    ctx.time.scale = 0.5
    a["scale_read"] = ctx.time.scale  # what was asked, straight away
    ctx.after(0.105, fire, entity, ctx)


def fire(entity, ctx):
    entity.attributes["fired_at"] = ctx.time.frame


def update(entity, ctx):
    a = entity.attributes
    a["game"] += ctx.time.delta
    a["real"] += ctx.time.real_delta
    if ctx.time.frame == 20:
        ctx.time.freeze(0.04)
    if ctx.time.frozen:
        a["frozen_frames"] += 1
    a["scale_now"] = ctx.time.scale
