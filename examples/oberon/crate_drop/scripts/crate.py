"""Every crate runs this, the spawned ones too.

When the crate has stopped falling (it stayed put for a few frames) it adds
its ``value`` to the Dropper's ``score``, once. A crate that falls off the
world despawns itself.
"""


def start(entity, ctx):
    entity.state["last_y"] = entity.transform.position[1]
    entity.state["still"] = 0
    entity.state["landed"] = False


def update(entity, ctx):
    st = entity.state
    y = entity.transform.position[1]
    if y < -10.0:
        entity.despawn()
        return
    st["still"] = st["still"] + 1 if abs(y - st["last_y"]) < 0.002 else 0
    st["last_y"] = y
    if not st["landed"] and st["still"] >= 10:
        st["landed"] = True
        entity.attributes["landed"] = True
        dropper = ctx.scene.find("Dropper")
        if dropper is not None:
            dropper.attributes["score"] = dropper.attributes.get("score", 0) + entity.attributes.get("value", 1)
