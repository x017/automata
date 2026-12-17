"""jumper: starts on a jump pad and reads its launch, which comes once."""


def update(entity, ctx):
    a = entity.attributes
    entity.character_velocity = (0.0, 0.0, 0.0)  # stays on the pad
    launch = entity.launched
    if launch is not None:
        a["launch"] = launch
        a["launches"] = int(a.get("launches", 0)) + 1
    pad = ctx.scene.find("Pad")
    if ctx.time.frame == 2:
        pad.zone.strength = 5.0
        pad.zone.direction = (0, 2, 0)
    if ctx.time.frame == 8:
        a["pad_strength"] = pad.zone.strength
        a["pad_dir"] = pad.zone.direction
