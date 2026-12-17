"""game: puts the gems out, counts down, and says when you've won or lost.
Press R to play again once it's over."""

GEM_SPOTS = [(-3.0, 1.0, -2.0), (5.0, 1.0, -6.0), (-7.0, 1.0, -5.0), (7.0, 1.0, 4.0), (-6.0, 1.0, 6.0)]
TIME_LIMIT = 30.0  # seconds
PLAYER_START = (-3.0, 0.9, 2.0)  # where level.ron puts the player


def start(entity, ctx):
    for number, spot in enumerate(GEM_SPOTS, start=1):
        ctx.scene.spawn("prefabs/gem.prefab", position=spot, name=f"Gem {number}")
    entity.attributes["time_left"] = TIME_LIMIT
    entity.attributes["result"] = ""


def update(entity, ctx):
    gems = [e for e in ctx.scene if e.name.startswith("Gem")]
    found = sum(1 for gem in gems if gem.attributes.get("collected"))

    if not entity.attributes["result"]:
        entity.attributes["time_left"] = max(0.0, entity.attributes["time_left"] - ctx.time.delta)
        if gems and found == len(gems):
            entity.attributes["result"] = "You found them all!"
        elif entity.attributes["time_left"] == 0.0:
            entity.attributes["result"] = "Out of time!"
    elif ctx.input.just_pressed("r"):
        play_again(entity, ctx, gems)

    ctx.hud.text(f"Gems {found}/{len(GEM_SPOTS)}   Time {entity.attributes['time_left']:.0f}",
                 16, 16, size=24)
    if entity.attributes["result"]:
        ctx.hud.text(entity.attributes["result"] + "   Press R to play again", 16, 52, size=24)


def play_again(entity, ctx, gems):
    for gem in gems:
        gem.attributes["collected"] = False
        gem.visible = True
    ctx.scene["Player"].transform.position = PLAYER_START
    entity.attributes["time_left"] = TIME_LIMIT
    entity.attributes["result"] = ""
