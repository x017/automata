"""watcher: has no Character Motor."""


def update(entity, ctx):
    if ctx.time.frame == 1:
        entity.attributes["no_motor"] = entity.motor is None
        try:
            ctx.scene["Walker"].motor.move(1.0, 0.0)  # as it asks itself
            entity.attributes["can_ask_another"] = True
        except AttributeError:
            entity.attributes["can_ask_another"] = False
