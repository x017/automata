"""Control Room's console. The scanner's layout, frame image and animations
are in ``ui/hud.ui.ron`` (open it in Oberon's UI editor); this script draws
the one widget the editor can't, fills the others in, and adds a dial on
``ctx.hud``::

    hud = ctx.ui.screen("hud")
    hud.on_draw("radar", draw_radar)        # a Custom widget: we draw it
    hud.set("contacts", "CONTACTS 2")       # a label's text
    hud.animate("signal", "value", 0.4)     # the bar slides there
    hud.play("pulse")                       # an animation made in the editor

Contacts show up on the radar every few seconds. Ping (the button or
Space) clears them once the charge dial at the bottom is full.
"""

import math

SWEEP = 120.0  # degrees a second the radar's beam turns
EVERY = 2.5  # seconds between contacts
CHARGE = 3.0  # seconds a ping takes to charge
MAX_CONTACTS = 5
# Where contacts show up, in turn: (degrees clockwise from up, 0..1 out).
SPOTS = [(40, 0.7), (200, 0.45), (115, 0.85), (300, 0.6), (250, 0.3), (10, 0.5)]

# Widget colours are sRGB, like the theme's and the UI editor's.
TEAL = (0.3, 0.88, 0.78, 1.0)
DIM = (0.3, 0.88, 0.78, 0.25)
RED = (1.0, 0.42, 0.3, 1.0)
# ctx.hud takes colours as the renderer blends them (linear): the same teal
# and amber there are these.
HUD_TEAL = (0.07, 0.75, 0.57, 1.0)
HUD_DIM = (0.07, 0.75, 0.57, 0.25)
HUD_AMBER = (0.79, 0.52, 0.07, 1.0)
HUD_DARK = (0.0, 0.006, 0.007, 0.85)


def start(entity, ctx):
    s = entity.state
    s.update(sweep=0.0, contacts=[], next_at=EVERY, spot=0, charge=1.0, cleared=0)
    hud = ctx.ui.screen("hud")
    hud.on_draw("radar", lambda c: draw_radar(c, s))
    ctx.ui.screens.show("hud")  # plays its show animation, "intro"


def update(entity, ctx):
    s = entity.state
    hud = ctx.ui.screen("hud")
    now = ctx.time.elapsed
    s["sweep"] = (s["sweep"] + SWEEP * ctx.time.delta) % 360.0
    s["charge"] = min(1.0, s["charge"] + ctx.time.delta / CHARGE)

    if now >= s["next_at"]:
        s["next_at"] = now + EVERY
        if len(s["contacts"]) < MAX_CONTACTS:
            angle, out = SPOTS[s["spot"] % len(SPOTS)]
            s["spot"] += 1
            s["contacts"].append({"angle": angle, "out": out, "born": now})
            contacts_changed(hud, s)

    ready = s["charge"] >= 1.0
    hud.set_enabled("ping", ready)
    if ready and (hud.clicked("ping") or ctx.input.pressed("space")):
        s["charge"] = 0.0
        s["cleared"] += len(s["contacts"])
        s["contacts"].clear()
        contacts_changed(hud, s)

    entity.transform.rotate((0.0, ctx.time.delta * (3.0 if s["contacts"] else 0.8), 0.0))
    draw_charge(ctx.hud, s["charge"])
    entity.attributes["contacts"] = len(s["contacts"])
    entity.attributes["cleared"] = s["cleared"]


def contacts_changed(hud, s):
    n = len(s["contacts"])
    hud.set("contacts", f"CONTACTS {n}")
    hud.animate("signal", "value", n / MAX_CONTACTS, 0.4)
    if n and not hud.playing("pulse"):
        hud.set_visible("alert", True)
        hud.play("pulse")
    elif not n:
        hud.stop("pulse")
        hud.set_visible("alert", False)


def draw_radar(c, s):
    """The Custom widget ``radar``: rings, the turning beam, and contacts
    that glow when the beam passes over them."""
    cx, cy = c.center
    r = min(c.width, c.height) / 2 - 4
    c.circle(cx, cy, r, (0.02, 0.07, 0.08, 0.9))
    for ring in (1.0, 0.66, 0.33):
        c.circle(cx, cy, r * ring, DIM, width=1.5)
    c.line(cx - r, cy, cx + r, cy, DIM, width=1)
    c.line(cx, cy - r, cx, cy + r, DIM, width=1)
    sweep = s["sweep"]
    # The beam: a fading wedge behind a bright edge.
    for i, alpha in enumerate((0.05, 0.08, 0.12, 0.18)):
        c.arc(cx, cy, r, sweep - 40 + i * 10, sweep, (0.3, 0.88, 0.78, alpha))
    edge = math.radians(sweep)
    c.line(cx, cy, cx + math.sin(edge) * r, cy - math.cos(edge) * r, TEAL, width=2)
    for k in s["contacts"]:
        a = math.radians(k["angle"])
        x, y = cx + math.sin(a) * r * k["out"], cy - math.cos(a) * r * k["out"]
        # Brightest just after the beam passes it.
        since = (sweep - k["angle"]) % 360.0
        glow = max(0.35, 1.0 - since / 360.0)
        c.circle(x, y, 9, (RED[0], RED[1], RED[2], 0.25 * glow))
        c.circle(x, y, 4, (RED[0], RED[1], RED[2], glow))


def draw_charge(hud, charge):
    """The ping's charge: a ring that fills clockwise, drawn on ``ctx.hud``
    at the bottom middle of the screen."""
    w, h = hud.size
    x, y = w / 2, h - 70
    hud.circle(x, y, 38, HUD_DARK)
    hud.circle(x, y, 32, HUD_DIM, width=6)
    hud.arc(x, y, 32, 0, 360 * charge, HUD_TEAL if charge >= 1 else HUD_AMBER, width=6)
    hud.text("READY" if charge >= 1 else f"{int(charge * 100)}%", x, y - 8, size=16,
             align="center")
