"""gem: bobs and spins, and is collected when the player comes close."""

import math

PICKUP_DISTANCE = 1.3


def start(entity, ctx):
    entity.state["home"] = entity.transform.position
    entity.attributes["collected"] = False


def update(entity, ctx):
    if entity.attributes["collected"]:
        return
    x, y, z = entity.state["home"]
    t = ctx.time.elapsed
    entity.transform.position = (x, y + 0.2 * math.sin(t * 3.0 + x), z)
    entity.transform.rotation_euler = (0.6, t * 2.0, 0.6)

    player = ctx.scene["Player"]
    if math.dist(player.transform.position, entity.transform.position) < PICKUP_DISTANCE:
        entity.attributes["collected"] = True
        entity.visible = False
        print(f"{entity.name} collected!")
