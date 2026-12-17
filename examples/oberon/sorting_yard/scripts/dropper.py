"""Drops balls: red, blue, red, blue, ghost, and round again.

Each kind is a prefab whose collider sits on its own collision layer (see
the Physics entity's Physics Settings), so the sieve sorts them: red falls
through, blue stays, ghost ignores everything but the floor. Space drops
one of each. With more than ``max_balls`` around, the oldest goes.
"""

import random

ORDER = ["red", "blue", "red", "blue", "ghost"]


def start(entity, ctx):
    entity.state["rng"] = random.Random(3)
    entity.state["balls"] = []
    entity.state["clock"] = 0.0
    entity.attributes["dropped"] = 0


def drop(entity, ctx, kind):
    st, a = entity.state, entity.attributes
    rng = st["rng"]
    n = a["dropped"] + 1
    x, y, z = entity.transform.position
    ball = ctx.scene.spawn(
        f"prefabs/{kind}_ball.prefab",
        position=(x + rng.uniform(-1.5, 1.5), y - 0.6, z + rng.uniform(-1.5, 1.5)),
        name=f"{kind.title()} Ball {n}",
    )
    st["balls"].append(ball)
    a["dropped"] = n
    while len(st["balls"]) > a.get("max_balls", 24):
        st["balls"].pop(0).despawn()


def update(entity, ctx):
    st = entity.state
    st["balls"] = [b for b in st["balls"] if ctx.scene.by_id(b.id) is b]
    interval = max(0.05, entity.attributes.get("interval", 0.5))
    st["clock"] += ctx.time.delta
    while st["clock"] >= interval:
        st["clock"] -= interval
        drop(entity, ctx, ORDER[entity.attributes["dropped"] % len(ORDER)])
    if ctx.input.just_pressed("space"):
        for kind in ("red", "blue", "ghost"):
            drop(entity, ctx, kind)
