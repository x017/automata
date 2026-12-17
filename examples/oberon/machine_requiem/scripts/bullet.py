"""bullet: what a shot does when it strikes something.

Shots are engine projectiles (each prefab's Projectile): the engine flies
them, sweeps every step so a fast shot can't skip through Echo or a wall,
keeps them off whoever fired them, and reuses finished ones. Collision
layers pick what each kind can strike (enemy shots: Echo and the level;
pod shots: machines and the level). This script only says what a hit
means, from the prefab's attributes: ``team`` ("enemy" hurts Echo, "pod"
hurts machines) and ``damage``.

Echo isn't hurt directly: she's told (the ``echo:hurt`` channel) and her
own script decides whether it lands, which is what makes a dodge exact.
"""

ENEMY_SPARKS = (10.0, 2.0, 4.0, 1.0)
POD_SPARKS = (0.4, 6.0, 10.0, 1.0)


def on_hit(entity, ctx, hit):
    other = hit.other
    damage = int(entity.attributes.get("damage", 5))
    if entity.attributes.get("team", "enemy") == "enemy":
        if other is not None and other.name == "Player":
            ctx.publish("echo:hurt", {"damage": damage, "point": hit.point})
        ctx.particles.burst("sparks", hit.point, count=8, color=ENEMY_SPARKS)
        return
    if (other is not None and other.attributes.get("kind") is not None
            and other.attributes.get("health", 0) > 0):
        other.attributes["health"] = other.attributes["health"] - damage
    ctx.particles.burst("sparks", hit.point, count=6, color=POD_SPARKS)
