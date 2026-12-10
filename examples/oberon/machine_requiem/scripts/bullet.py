"""bullet: one shot, flown straight.

Prefabs set the attributes: ``team`` ("enemy" hurts Echo, "pod" hurts the
machines), ``dir`` (a unit Vec3), ``speed``, ``damage`` and ``life``
(seconds). Hits are simple distance tests: the shot is a glowing point,
not a physics body.
"""


def start(entity, ctx):
    s = entity.state
    s["dir"] = tuple(entity.attributes.get("dir", (0.0, 0.0, 1.0)))
    s["speed"] = float(entity.attributes.get("speed", 10.0))
    s["life"] = float(entity.attributes.get("life", 3.0))
    s["team"] = entity.attributes.get("team", "enemy")
    s["damage"] = int(entity.attributes.get("damage", 5))


def update(entity, ctx):
    s = entity.state
    dt = ctx.time.delta
    x, y, z = entity.transform.position
    dx, dy, dz = s["dir"]
    x += dx * s["speed"] * dt
    y += dy * s["speed"] * dt
    z += dz * s["speed"] * dt
    entity.transform.position = (x, y, z)

    s["life"] -= dt
    if s["life"] <= 0.0 or y < -0.5:
        entity.despawn()
        return

    if s["team"] == "enemy":
        player = ctx.scene.find("Player")
        if player is not None:
            px, py, pz = player.transform.position
            if ((px - x) ** 2 + (py + 0.9 - y) ** 2 + (pz - z) ** 2) < 0.9 ** 2:
                player.state["pending"] = (
                    player.state.get("pending", 0) + s["damage"])
                ctx.particles.burst("sparks", (x, y, z), count=8,
                                    color=(10.0, 2.0, 4.0, 1.0))
                entity.despawn()
    else:
        for other in ctx.scene:
            if other.attributes.get("kind") is None:
                continue
            if other.attributes.get("health", 0) <= 0:
                continue
            ox, oy, oz = other.transform.position
            if ((ox - x) ** 2 + (oy + 0.8 - y) ** 2 + (oz - z) ** 2) < 1.2 ** 2:
                other.attributes["health"] = (
                    other.attributes.get("health", 0) - s["damage"])
                ctx.particles.burst("sparks", (x, y, z), count=6,
                                    color=(0.4, 6.0, 10.0, 1.0))
                entity.despawn()
                return
