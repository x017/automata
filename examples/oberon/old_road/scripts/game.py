"""game: the rules and the words on screen.

* While the cells round the Wayfarer are still loading, it says so (she
  waits for ``ctx.world.ready``).
* Crossing from one half of the world to the other names the place: **The
  Ruins** in the west, **The Burnt Wood** east of x = 128.
* When the last standing dummy of a group falls, the moment plays in slow
  motion (``ctx.time.scale``) and the place is named cleared.
* A line at the bottom lists the keys for the first seconds, and the
  dummies still standing in each group.
"""

WOOD_X = 128.0  # where the Burnt Wood begins (build_level.WOOD_X)
PLACES = {"ruins": "The Ruins", "wood": "The Burnt Wood"}
GROUPS = {"yard": "the training yard", "clearing": "the clearing"}
SLOW_SCALE = 0.25
SLOW_FOR = 1.6  # real seconds
BANNER_FOR = 3.5
HELP_FOR = 14.0
HELP = ("W A S D walk   Shift run   Space jump   Left click punch (twice: cross)   "
        "Right click throw   F bolt   Tab lock on   Q / E next target")


def start(entity, ctx):
    s = entity.state
    s["place"] = None
    s["banner"] = ""
    s["banner_for"] = 0.0
    s["slow_for"] = 0.0
    s["time"] = 0.0
    ctx.subscribe("dummy:down", lambda msg: dummy_down(entity, msg))


def dummy_down(entity, msg):
    """A dummy fell: if it was the last of its group, slow the moment."""
    ctx = msg.ctx
    group = (msg.data or {}).get("group", "")
    standing = [e for e in ctx.scene
                if e.attributes.get("group") == group and e.attributes.get("health", 0) > 0]
    if group and not standing:
        s = entity.state
        ctx.time.scale = SLOW_SCALE
        s["slow_for"] = SLOW_FOR
        s["banner"] = f"You cleared {GROUPS.get(group, group)}"
        s["banner_for"] = BANNER_FOR


def update(entity, ctx):
    s = entity.state
    real = ctx.time.real_delta
    s["time"] += real
    hud = ctx.hud
    w, h = hud.size

    if s["slow_for"] > 0.0:
        s["slow_for"] -= real
        if s["slow_for"] <= 0.0:
            ctx.time.scale = 1.0

    player = ctx.scene.find("Wayfarer")
    if player is not None:
        place = "wood" if player.transform.position[0] >= WOOD_X else "ruins"
        if place != s["place"]:
            if s["place"] is not None or ctx.world.ready:
                s["banner"] = PLACES[place]
                s["banner_for"] = BANNER_FOR
                s["place"] = place

    if not ctx.world.ready and ctx.scene.find("World") is not None and s["place"] is None:
        hud.text("Loading the road...", w / 2, h / 2, size=28, align="center", shadow=True)
        return

    if s["banner_for"] > 0.0:
        s["banner_for"] -= real
        fade = min(1.0, s["banner_for"] / 0.8, (BANNER_FOR - s["banner_for"]) / 0.4 + 0.2)
        hud.text(s["banner"], w / 2, h * 0.2, size=44, align="center",
                 color=(1.0, 0.95, 0.85, max(0.0, fade)), shadow=True)

    if s["time"] < HELP_FOR:
        alpha = min(1.0, (HELP_FOR - s["time"]) / 2.0)
        hud.text(HELP, w / 2, h - 34, size=17, align="center",
                 color=(1.0, 1.0, 1.0, alpha), shadow=True)

    counts = {}
    for e in ctx.scene:
        group = e.attributes.get("group")
        if group in GROUPS:
            up, total = counts.get(group, (0, 0))
            counts[group] = (up + (e.attributes.get("health", 0) > 0), total + 1)
    y = 28
    for group, (up, total) in sorted(counts.items()):
        hud.text(f"{GROUPS[group].capitalize()}: {up} of {total} standing", 20, y, size=18,
                 shadow=True)
        y += 24
