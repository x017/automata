# Colliders follow their entity's scale, like its mesh: a unit box on a
# floor scaled to 20 × 1 × 20 is 20 m wide, and a block grown by a script
# grows its collider, in Oberon's Play and in run_scene alike.


def down(ctx, x, z):
    """Queues a ray straight down from 10 m over (x, z)."""
    return ctx.physics.cast_ray((x, 10.0, z), (0, -1, 0), 20.0)


def top(ctx, ray):
    hit = ctx.physics.ray_result(ray)
    return -1.0 if hit is None else round(hit.point[1], 3)


def update(entity, ctx):
    s = entity.state
    n = s.get("n", 0)
    s["n"] = n + 1
    out = entity.attributes
    if n == 1:
        s["floor_edge"] = down(ctx, 9.5, 0.0)   # inside the 20 m floor
        s["floor_out"] = down(ctx, 10.5, 0.0)   # just past its edge
        s["block"] = down(ctx, 5.0, 0.0)
    elif n == 2:
        out["floor_edge"] = top(ctx, s["floor_edge"])
        out["floor_out"] = top(ctx, s["floor_out"])
        out["block"] = top(ctx, s["block"])
        ctx.scene.find("Block").transform.scale = (2.0, 3.0, 2.0)
    elif n == 6:
        s["block"] = down(ctx, 5.0, 0.0)
        s["block_side"] = down(ctx, 5.9, 0.0)
    elif n == 7:
        out["block_grown"] = top(ctx, s["block"])
        out["block_side"] = top(ctx, s["block_side"])
        out["done"] = True
