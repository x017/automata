"""ball: waits on the paddle until Space, then bounces off the walls, the
paddle and the bricks. Where it hits the paddle sets where it goes: the
middle sends it straight up, the ends off to the side.

It tells the game what happened with messages: "brick" (with the brick's
points) and "ball_lost".
"""

import math

RADIUS = 0.2
LEFT, RIGHT, TOP = -8.0, 8.0, 5.7  # the walls' inner edges
PADDLE_HALF = (1.2, 0.2)
BRICK_HALF = (0.7, 0.25)
MAX_ANGLE = math.radians(60)  # off vertical, from the paddle's very end
LAUNCH = math.radians(20)  # off vertical, to the right
SPEED_UP = 0.15  # metres per second faster for every brick
MAX_SPEED = 16.0


def start(entity, ctx):
    entity.attributes["launched"] = False
    entity.state["velocity"] = (0.0, 0.0)


def update(entity, ctx):
    paddle = ctx.scene["Paddle"]
    px, py, _ = paddle.transform.position
    if not entity.attributes["launched"]:
        entity.transform.position = (px, py + PADDLE_HALF[1] + RADIUS, 0.0)
        if ctx.input.just_pressed("space"):
            entity.attributes["launched"] = True
            speed = ctx.scene["Game"].attributes["speed"]
            entity.state["velocity"] = (speed * math.sin(LAUNCH), speed * math.cos(LAUNCH))
        return

    vx, vy = entity.state["velocity"]
    x, y, _ = entity.transform.position
    x, y = x + vx * ctx.time.delta, y + vy * ctx.time.delta

    if x - RADIUS < LEFT or x + RADIUS > RIGHT:
        vx = -vx
        x = min(max(x, LEFT + RADIUS), RIGHT - RADIUS)
    if y + RADIUS > TOP:
        vy = -abs(vy)
    if vy < 0 and overlap(x, y, (px, py), PADDLE_HALF):
        offset = max(-1.0, min(1.0, (x - px) / PADDLE_HALF[0]))
        speed = math.hypot(vx, vy)
        vx, vy = speed * math.sin(offset * MAX_ANGLE), speed * math.cos(offset * MAX_ANGLE)

    for brick in ctx.scene:
        if not brick.name.startswith("Brick") or brick.attributes.get("broken"):
            continue
        bx, by, _ = brick.transform.position
        hit = overlap(x, y, (bx, by), BRICK_HALF)
        if hit is not None:
            brick.attributes["broken"] = True
            brick.despawn()
            # Bounce off the side it went in by least.
            if hit == "x":
                vx = -vx
            else:
                vy = -vy
            speed = math.hypot(vx, vy)
            faster = min(speed + SPEED_UP, MAX_SPEED) / speed
            vx, vy = vx * faster, vy * faster
            ctx.publish("brick", brick.attributes["points"])
            break  # one brick a frame

    entity.transform.position = (x, y, 0.0)
    entity.state["velocity"] = (vx, vy)
    if y < -7.0:
        entity.attributes["launched"] = False
        ctx.publish("ball_lost")


def overlap(x, y, centre, half):
    """None if the ball misses the box; else the axis it overlaps least on,
    "x" or "y": the side it came in through."""
    dx = half[0] + RADIUS - abs(x - centre[0])
    dy = half[1] + RADIUS - abs(y - centre[1])
    if dx <= 0 or dy <= 0:
        return None
    return "x" if dx < dy else "y"
