"""gun: fires a bolt far faster than the wall is thick each frame, and
counts what on_hit tells it."""


def start(entity, ctx):
    entity.attributes["hits"] = 0
    entity.attributes["max_out"] = 0


def update(entity, ctx):
    a = entity.attributes
    if ctx.time.frame == 2:
        ctx.projectiles.fire("prefabs/bolt.prefab", entity.transform.position,
                             direction=(1, 0, 0), owner=entity)
    a["max_out"] = max(int(a["max_out"]), ctx.projectiles.count("prefabs/bolt.prefab"))
    if ctx.time.frame == 30:
        a["out_at_end"] = ctx.projectiles.count()


def on_hit(entity, ctx, hit):
    a = entity.attributes
    a["hits"] = int(a["hits"]) + 1
    a["name"] = hit.volume
    a["other"] = hit.other.name if hit.other is not None else ""
    a["owner"] = hit.owner.name if hit.owner is not None else ""
    a["outcome"] = hit.outcome
    a["normal_x"] = round(hit.normal[0], 3)
    a["speed_x"] = round(hit.velocity[0])
    a["near_wall"] = abs(hit.point[0]) < 0.1
