"""arena: rolls balls at the player, more and faster as time goes on.
Three hits, or falls off the edge, and the game is over. The best time is
saved, so it's still there next time. Press R to go again.
"""

import math

LIVES = 3
GAP = (1.2, 0.35)  # seconds between balls: at the start, and after RAMP
SPEED = (6.0, 12.0)  # a ball's speed: at the start, and after RAMP
RAMP = 60.0  # seconds to get from the first numbers to the second
SAFE_TIME = 1.5  # seconds the player can't be hit after a hit
SPAWN_EDGE = 11.0  # balls start this far from the middle, beyond the ground
AIM = 1.5  # how far from the player a ball may be aimed
START = (0.0, 0.9, 0.0)


def start(entity, ctx):
    ctx.subscribe("player_hit", lambda message: hurt(entity, message.ctx))
    begin(entity)


def begin(entity):
    entity.attributes["lives"] = LIVES
    entity.attributes["time"] = 0.0
    entity.attributes["over"] = False
    entity.state["next_ball"] = GAP[0]
    entity.state["safe_until"] = 0.0
    entity.state["balls"] = 0


def update(entity, ctx):
    player = ctx.scene["Player"]
    t = entity.attributes["time"]
    if entity.attributes["over"]:
        if ctx.input.just_pressed("r"):
            play_again(entity, ctx, player)
    else:
        t = entity.attributes["time"] = t + ctx.time.delta
        if t >= entity.state["next_ball"]:
            roll_ball(entity, ctx, player, t)
            entity.state["next_ball"] = t + between(GAP, t)
        if player.transform.position[1] < -5.0:  # fell off the edge
            hurt(entity, ctx, fell=True)
            player.transform.position = START

    safe = t < entity.state["safe_until"] and not entity.attributes["over"]
    player.visible = not safe or int(t * 10) % 2 == 0  # blink while safe

    best = max(ctx.save.get("best", 0.0), t)
    ctx.hud.text(f"Time {t:.1f}   Lives {entity.attributes['lives']}   Best {best:.1f}",
                 16, 16, size=24)
    if entity.attributes["over"]:
        ctx.hud.text(f"Game over: you lasted {t:.1f} s.   Press R to go again", 16, 52, size=24)


def between(pair, t):
    """From pair[0] at the start to pair[1] after RAMP seconds."""
    k = min(t / RAMP, 1.0)
    return pair[0] + (pair[1] - pair[0]) * k


def roll_ball(entity, ctx, player, t):
    """Spawns a ball at a random spot on the edge, rolling at the player."""
    along = ctx.random.uniform(-SPAWN_EDGE, SPAWN_EDGE)
    x, z = ctx.random.choice([(-SPAWN_EDGE, along), (SPAWN_EDGE, along),
                              (along, -SPAWN_EDGE), (along, SPAWN_EDGE)])
    px, _, pz = player.transform.position
    dx = px + ctx.random.uniform(-AIM, AIM) - x
    dz = pz + ctx.random.uniform(-AIM, AIM) - z
    scale = between(SPEED, t) / (math.hypot(dx, dz) or 1.0)
    entity.state["balls"] += 1
    ctx.scene.spawn("prefabs/ball.prefab", position=(x, 0.45, z),
                    name=f"Ball {entity.state['balls']}",
                    attributes={"velocity": (dx * scale, 0.0, dz * scale)})


def hurt(entity, ctx, fell=False):
    t = entity.attributes["time"]
    if entity.attributes["over"] or (t < entity.state["safe_until"] and not fell):
        return
    entity.attributes["lives"] -= 1
    entity.state["safe_until"] = t + SAFE_TIME
    if entity.attributes["lives"] == 0:
        entity.attributes["over"] = True
        ctx.save["best"] = max(ctx.save.get("best", 0.0), t)


def play_again(entity, ctx, player):
    for e in ctx.scene:
        if e.name.startswith("Ball"):
            e.despawn()
    player.transform.position = START
    begin(entity)
