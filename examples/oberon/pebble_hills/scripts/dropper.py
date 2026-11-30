"""dropper: drops rocks and pebbles over the hills, the half-pipe and the ramp.

Every ``interval`` seconds it moves to the next x in ``xs`` (a comma list)
and drops the next of a boulder, a crescent and a pebble. The rocks'
colliders were traced from their pictures (``Collider2D.outline``); the
crescent is concave, split into convex parts by the physics. When there
are more than ``most``, the oldest goes. ``dropped`` counts them all.
"""

PREFABS = ["prefabs/boulder.prefab", "prefabs/crescent.prefab", "prefabs/pebble.prefab"]


def start(entity, ctx):
    entity.state["rocks"] = []
    entity.state["clock"] = 0.0
    entity.attributes["dropped"] = 0


def update(entity, ctx):
    st, a = entity.state, entity.attributes
    st["rocks"] = [r for r in st["rocks"] if ctx.scene.by_id(r.id) is r]
    st["clock"] += ctx.time.delta
    if st["clock"] < a.get("interval", 0.7):
        return
    st["clock"] = 0.0
    n = a["dropped"]
    xs = [float(x) for x in str(a.get("xs", "5")).split(",")]
    x = xs[n % len(xs)]
    _, y, _ = entity.transform.position
    entity.transform.position = (x, y, 0.0)
    prefab = PREFABS[n % len(PREFABS)]
    name = prefab.split("/")[-1].split(".")[0].title()
    st["rocks"].append(ctx.scene.spawn(prefab, position=(x, y - 0.8, 0.0), name=f"{name} {n + 1}"))
    a["dropped"] = n + 1
    while len(st["rocks"]) > a.get("most", 24):
        st["rocks"].pop(0).despawn()
    ctx.hud.text(f"Rocks dropped: {n + 1}", 1256, 30, size=20, align="right", shadow=True)
