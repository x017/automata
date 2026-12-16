"""game: lays out the bricks, keeps the score, the lives and the level, and
draws the HUD. Clear every brick for the next level, a little faster;
lose the ball three times and it's over (R plays again). The best score
is saved.
"""

COLUMNS, ROWS = 10, 5
BRICK_SIZE = (1.4, 0.5)
GAP = 0.1
TOP_ROW = 4.6  # the first row's height
ROW_COLOURS = [(0.93, 0.33, 0.33), (0.95, 0.6, 0.25), (0.95, 0.85, 0.3),
               (0.4, 0.8, 0.4), (0.35, 0.6, 0.95)]
LIVES = 3
SPEED = 8.0  # the ball's speed on level 1
LEVEL_SPEED_UP = 1.0  # and on each level after that, this much faster


def start(entity, ctx):
    ctx.subscribe("brick", lambda message: scored(entity, message.ctx, message.data))
    ctx.subscribe("ball_lost", lambda message: lost(entity, message.ctx))
    new_game(entity, ctx)


def new_game(entity, ctx):
    entity.attributes["score"] = 0
    entity.attributes["lives"] = LIVES
    entity.attributes["level"] = 1
    entity.attributes["over"] = False
    lay_bricks(entity, ctx)


def lay_bricks(entity, ctx):
    entity.attributes["speed"] = SPEED + LEVEL_SPEED_UP * (entity.attributes["level"] - 1)
    width = COLUMNS * BRICK_SIZE[0] + (COLUMNS - 1) * GAP
    for row in range(ROWS):
        for column in range(COLUMNS):
            x = -width / 2 + BRICK_SIZE[0] / 2 + column * (BRICK_SIZE[0] + GAP)
            y = TOP_ROW - row * (BRICK_SIZE[1] + GAP)
            ctx.scene.spawn("prefabs/brick.prefab", position=(x, y, 0.0),
                            name=f"Brick {row + 1}-{column + 1}",
                            attributes={"points": 10 * (ROWS - row),
                                        "colour": (*ROW_COLOURS[row], 1.0)})
    entity.state["laid"] = False  # the bricks exist from the next frame


def update(entity, ctx):
    bricks = [e for e in ctx.scene if e.name.startswith("Brick") and not e.attributes.get("broken")]
    if bricks:
        entity.state["laid"] = True
    elif entity.state["laid"] and not entity.attributes["over"]:  # cleared: next level
        entity.attributes["level"] += 1
        ctx.scene["Ball"].attributes["launched"] = False
        lay_bricks(entity, ctx)
    if entity.attributes["over"] and ctx.input.just_pressed("r"):
        for brick in bricks:
            brick.despawn()
        new_game(entity, ctx)

    a = entity.attributes
    best = max(ctx.save.get("best", 0), a["score"])
    ctx.hud.text(f"Score {a['score']}   Lives {a['lives']}   Level {a['level']}   Best {best}",
                 16, 16, size=24)
    if a["over"]:
        ctx.hud.text("Game over.   Press R to play again", 16, 52, size=24)
    elif not ctx.scene["Ball"].attributes.get("launched"):
        ctx.hud.text("Space to launch", 16, 52, size=24)


def scored(entity, ctx, points):
    entity.attributes["score"] += points


def lost(entity, ctx):
    if entity.attributes["over"]:
        return
    entity.attributes["lives"] -= 1
    if entity.attributes["lives"] == 0:
        entity.attributes["over"] = True
        ctx.save["best"] = max(ctx.save.get("best", 0), entity.attributes["score"])
