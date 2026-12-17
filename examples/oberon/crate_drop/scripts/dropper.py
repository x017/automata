"""Drops crates by spawning prefabs (``ctx.scene.spawn``).

Every ``interval`` seconds the Dropper spawns ``prefabs/crate.prefab`` a
little off its centre, turned at random; every ``gold_every``-th drop is
``prefabs/gold_crate.prefab`` instead. Space drops five at once. With more
than ``max_crates`` around, the oldest goes (``despawn``).

``spawn`` returns the new crate's handle straight away: the Dropper keeps
the handles to count and clear its crates. Each crate's own script
(``crate.py``) adds its ``value`` to the Dropper's ``score`` once it lands.
"""

import random


def start(entity, ctx):
    entity.state["rng"] = random.Random(7)
    entity.state["crates"] = []
    entity.state["clock"] = 0.0
    entity.attributes["dropped"] = 0
    entity.attributes["score"] = 0


def drop(entity, ctx):
    st, a = entity.state, entity.attributes
    rng = st["rng"]
    n = a["dropped"] + 1
    gold = n % a.get("gold_every", 5) == 0
    x, y, z = entity.transform.position
    crate = ctx.scene.spawn(
        "prefabs/gold_crate.prefab" if gold else "prefabs/crate.prefab",
        position=(x + rng.uniform(-1.5, 1.5), y - 0.6, z + rng.uniform(-1.5, 1.5)),
        rotation=(rng.uniform(-0.6, 0.6), rng.uniform(0.0, 6.28), rng.uniform(-0.6, 0.6)),
        name=f"Gold Crate {n}" if gold else f"Crate {n}",
    )
    st["crates"].append(crate)
    a["dropped"] = n
    while len(st["crates"]) > a.get("max_crates", 30):
        st["crates"].pop(0).despawn()


def update(entity, ctx):
    st = entity.state
    # Crates that fell off the world despawned themselves.
    st["crates"] = [c for c in st["crates"] if ctx.scene.by_id(c.id) is c]
    interval = max(0.05, entity.attributes.get("interval", 0.4))
    st["clock"] += ctx.time.delta
    while st["clock"] >= interval:
        st["clock"] -= interval
        drop(entity, ctx)
    if ctx.input.just_pressed("space"):
        for _ in range(5):
            drop(entity, ctx)

    a = entity.attributes
    ctx.hud.text(f"Crates {len(st['crates'])}   Dropped {a['dropped']}   Score {a['score']}",
                 24, 24, size=20)
    ctx.hud.text("Space drops five more", 24, 52, size=16, color=(0.85, 0.85, 0.85, 1.0))
