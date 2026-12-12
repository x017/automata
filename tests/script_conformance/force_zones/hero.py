"""hero: stands in the Fan's wind and reads what physics tells characters."""


def update(entity, ctx):
    a = entity.attributes
    entity.character_velocity = (0.0, -3.0, 0.0)  # stay put, pressed down
    push = entity.zone_force
    if push != (0.0, 0.0, 0.0) and "push" not in a:
        a["push"] = push
    if entity.ground is not None:
        a["ground"] = entity.ground.name
    fan = ctx.scene.find("Fan")
    if ctx.time.frame == 3:
        a["kind"] = fan.zone.kind
        a["strength"] = fan.zone.strength
        a["falloff"] = fan.zone.falloff
        a["has_zone"] = entity.zone is not None
        fan.zone.enabled = False  # the fan stops
        a["seen_off"] = fan.zone.enabled  # our own write, read back
    if ctx.time.frame == 8:
        a["fan_on"] = fan.zone.enabled
        a["still_pushed"] = entity.zone_force != (0.0, 0.0, 0.0)
        a["launched"] = entity.launched is not None
