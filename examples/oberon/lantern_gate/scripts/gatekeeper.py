"""The Gatekeeper: puts up the goal when the intro hands over, and notices
when the Wanderer reaches the lantern.

The cutscene tells scripts what happens on ``cutscene:<what>`` channels;
``finished`` comes when it ends, skipped or not. Attributes keep the state
where tests (and the Inspector during Play) can see it: ``free`` (the intro
is over) and ``reached`` (she made it).
"""

LANTERN = (0.0, -17.0)  # x, z
REACH = 1.6  # metres
HINT_FOR = 5.0  # seconds


def start(entity, ctx):
    entity.attributes["free"] = False
    entity.attributes["reached"] = False
    entity.state["since"] = 0.0
    ctx.subscribe("cutscene:finished", lambda msg: handed_over(entity))


def handed_over(entity):
    entity.attributes["free"] = True
    entity.state["since"] = 0.0


def update(entity, ctx):
    if not entity.attributes["free"]:
        return
    entity.state["since"] += ctx.time.delta
    w, h = ctx.hud.size
    if not entity.attributes["reached"]:
        wanderer = ctx.scene.find("Wanderer")
        if wanderer is not None:
            x, _, z = wanderer.transform.position
            if (x - LANTERN[0]) ** 2 + (z - LANTERN[1]) ** 2 <= REACH * REACH:
                entity.attributes["reached"] = True
                entity.state["since"] = 0.0
    if entity.attributes["reached"]:
        ctx.hud.text("You reached the lantern.", w / 2, h - 80, 30, align="center",
                     outline=True)
    elif entity.state["since"] < HINT_FOR:
        ctx.hud.text("Walk through the gate to the lantern  (W A S D, Shift to jog)",
                     w / 2, h - 80, 24, align="center", outline=True)
