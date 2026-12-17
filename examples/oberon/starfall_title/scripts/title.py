"""The title menu, lantern nameplates and the gate's sign: all three are
UI documents made in Oberon's UI editor (``ui/``), and this script only
answers them.

- ``ui/title.ui.json`` is a screen over the live scene. Its ``intro``
  animation (its show animation) cuts the camera to ``ShotSky``, glides to
  ``ShotGate`` and fires ``menu_ready``; ``start`` glides to ``ShotPlay``
  and fires ``begin``.
- ``ui/lantern.ui.json`` follows every entity with a ``flame`` attribute
  (its placement): the name and the flame bar are bound to the lantern.
  **Light** fills that lantern's flame.
- ``ui/sign.ui.json`` is a panel on the ``Gate Sign`` entity in the
  world. Click **Ring** from up to 16 m away.
"""


def start(entity, ctx):
    ctx.ui.design_size = (1280, 720)
    entity.state["rings"] = 0
    entity.state["playing"] = False
    ctx.ui.screens.show("title", pause=False)


def update(entity, ctx):
    title = ctx.ui.screen("title")
    if title.fired("menu_ready"):
        entity.state["ready"] = True
    if title.clicked("play"):
        title.play("start")
    if title.fired("begin"):
        ctx.ui.screens.hide("title")
        entity.state["playing"] = True
    lit = ctx.ui.screen("lantern").clicked_on("light")
    if lit is not None:
        lit.attributes["flame"] = 1.0
    if ctx.ui.screen("sign").clicked("ring"):
        entity.state["rings"] += 1
        ctx.ui.screen("sign").set("count", f"Rung {entity.state['rings']}x")
