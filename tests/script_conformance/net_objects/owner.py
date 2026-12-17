"""Network Objects offline: everything is yours, and spawn's owner is fine."""


def start(entity, ctx):
    a = entity.attributes
    lamp = ctx.scene.find("Lamp")
    a["mine"] = entity.net.mine
    a["networked"] = entity.net.networked
    a["lamp_mine"] = lamp.net.mine
    a["lamp_offline"] = lamp.net.id is None and lamp.net.authority is None
    ctx.scene.spawn("prefabs/buddy.prefab", position=(0.0, 0.0, 3.0), owner=ctx.net.me)
    try:
        ctx.scene.spawn("prefabs/buddy.prefab", owner=0)
        a["bad_owner_raises"] = False
    except ValueError:
        a["bad_owner_raises"] = True


def update(entity, ctx):
    buddy = ctx.scene.find("Buddy")
    if buddy is not None and buddy.net.mine:
        x, y, z = buddy.transform.position
        buddy.transform.position = (x + 1.0, y, z)
