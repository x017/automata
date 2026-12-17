"""The title menu, its options, lantern nameplates and the gate's sign: all
are UI documents made in Oberon's UI editor (``ui/``), and this script only
answers them.

- ``ui/title.ui.json`` is a screen over the live scene. Its ``intro``
  animation (its show animation) cuts the camera to ``ShotSky``, glides to
  ``ShotGate`` and fires ``menu_ready``; ``start`` glides to ``ShotPlay``
  and fires ``begin``. **Options** opens ``ui/options.ui.json`` over it.
- ``ui/options.ui.json`` sets the volume, the interface size and whether
  the lanterns wear nameplates. ``ctx.settings`` keeps them between runs.
  **Back**, Escape or the gamepad's B button returns to the title.
- ``ui/lantern.ui.json`` follows every entity with a ``flame`` attribute
  (its placement): the name and the flame bar are bound to the lantern.
  **Light** fills that lantern's flame.
- ``ui/sign.ui.json`` is a panel on the ``Gate Sign`` entity in the
  world. Click **Ring** from up to 16 m away, or, once the game has begun,
  press Tab or an arrow key (or the gamepad's d-pad) to focus it and Enter
  (or A) to ring.

Every menu works with the mouse, the keyboard and a gamepad.
"""


def start(entity, ctx):
    ctx.ui.design_size = (1280, 720)
    entity.state["rings"] = 0
    entity.state["playing"] = False
    ctx.ui.screen("lantern").visible = ctx.settings.get("nameplates", True)
    ctx.ui.screens.show("title", pause=False)


def update(entity, ctx):
    title = ctx.ui.screen("title")
    if title.fired("menu_ready"):
        entity.state["ready"] = True
    if title.clicked("play"):
        title.play("start")
    if title.clicked("options"):
        open_options(ctx)
    if title.fired("begin"):
        ctx.ui.screens.hide("title")
        entity.state["playing"] = True
        # No menu is up now: keys and the gamepad move between the panels
        # in the world (the sign's Ring button).
        ctx.ui.keyboard_navigation = True
    answer_options(ctx)
    lit = ctx.ui.screen("lantern").clicked_on("light")
    if lit is not None:
        lit.attributes["flame"] = 1.0
    if ctx.ui.screen("sign").clicked("ring"):
        entity.state["rings"] += 1
        ctx.ui.screen("sign").set("count", f"Rung {entity.state['rings']}x")


def open_options(ctx):
    """Shows the options with the player's current settings."""
    options = ctx.ui.screen("options")
    options.set("volume", ctx.settings.volume)
    options.set("ui_scale", ctx.settings.ui_scale)
    options.set("nameplates", ctx.settings.get("nameplates", True))
    ctx.ui.screens.show("options")


def answer_options(ctx):
    """Applies what the player changes in the options as they change it."""
    options = ctx.ui.screen("options")
    if not options:
        return
    if options.changed("volume"):
        ctx.settings.volume = options.get("volume")
    if options.changed("ui_scale"):
        ctx.settings.ui_scale = options.get("ui_scale")
    if options.changed("nameplates"):
        on = options.get("nameplates")
        ctx.settings["nameplates"] = on
        ctx.ui.screen("lantern").visible = on
    if options.clicked("back"):
        ctx.ui.screens.back()
