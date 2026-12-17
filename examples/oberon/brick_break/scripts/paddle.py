"""paddle: slides left and right (A / D or the arrows), up to the walls."""

SPEED = 14.0  # metres per second
HALF_WIDTH = 1.2  # half the sprite's 2.4
LIMIT = 8.0 - HALF_WIDTH  # the walls' inner edges are at x = -8 and 8


def update(entity, ctx):
    keys = ctx.input
    move = keys.axis("a", "d") + keys.axis("arrow_left", "arrow_right")
    x, y, z = entity.transform.position
    x = min(max(x + move * SPEED * ctx.time.delta, -LIMIT), LIMIT)
    entity.transform.position = (x, y, z)
