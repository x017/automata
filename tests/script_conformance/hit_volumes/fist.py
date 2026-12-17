"""fist: flies through the Dummy far faster than its own size each frame,
switched on by script, and counts what on_hit tells it."""


def start(entity, ctx):
    entity.attributes["hits"] = 0


def update(entity, ctx):
    a = entity.attributes
    x, y, z = entity.transform.position
    entity.transform.position = (x + 1.0, y, z)
    hv = entity.hit_volume
    if ctx.time.frame == 1:
        a["shape"] = hv.shape
        a["was_on"] = hv.active
    if ctx.time.frame == 2:
        hv.active = True
        a["seen_on"] = hv.active  # our own write, read back
    if ctx.time.frame == 9:
        a["activations"] = hv.activations
        a["recent"] = len(hv.hits)
        hv.restart()
    if ctx.time.frame == 11:
        a["after_restart"] = hv.activations


def on_hit(entity, ctx, hit):
    a = entity.attributes
    a["hits"] = int(a["hits"]) + 1
    a["volume"] = hit.volume
    a["other"] = hit.other.name if hit.other is not None else ""
    a["dir_x"] = round(hit.direction[0], 3)
    a["by"] = hit.entity.name
