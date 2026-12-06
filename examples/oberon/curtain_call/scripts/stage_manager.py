"""The Stage Manager: brings the house lights up when the audience
applauds, and offers an encore when the opening cutscene ends.

The cutscene tells scripts what happens on ``cutscene:<what>`` channels:
``started``, its own events (``applause`` here, and ``bow`` from the
applause cutscene it plays inside itself), ``skipped``, ``stopped`` and
``finished``. The message's data is the cutscene file.
"""

OPENING = "cutscenes/opening.cutscene.ron"
HOUSE_LIGHTS = ("House Light L", "House Light R")


def start(entity, ctx):
    entity.attributes["shows"] = 0
    entity.attributes["applause"] = 0
    entity.attributes["bows"] = 0
    entity.attributes["curtain"] = "down"
    ctx.subscribe("cutscene:started", lambda msg: opened(entity))
    ctx.subscribe("cutscene:applause", lambda msg: applause(entity, ctx))
    ctx.subscribe("cutscene:bow", lambda msg: bow(entity))
    ctx.subscribe("cutscene:finished", lambda msg: finished(entity, ctx))


def opened(entity):
    entity.attributes["shows"] += 1
    entity.attributes["curtain"] = "up"


def applause(entity, ctx):
    entity.attributes["applause"] += 1
    house_lights(ctx, True)


def bow(entity):
    entity.attributes["bows"] += 1


def finished(entity, ctx):
    entity.attributes["curtain"] = "down"
    # Skipped before the applause? The house lights come up anyway.
    house_lights(ctx, True)


def house_lights(ctx, on):
    for name in HOUSE_LIGHTS:
        light = ctx.scene.find(name)
        if light is not None:
            light.visible = on


def update(entity, ctx):
    if ctx.cutscene.playing:
        return  # it holds the input; nothing to do
    w, h = ctx.hud.size
    ctx.hud.text("Press R for an encore", w / 2, h - 60, 26, align="center", outline=True)
    if ctx.input.just_pressed("r"):
        ctx.cutscene.play(OPENING)
