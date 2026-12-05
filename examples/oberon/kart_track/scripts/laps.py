"""laps: counts the red kart's laps and times them; R puts it back on the
track (or it goes back by itself after lying on its roof for 2 s).

Progress is the angle the kart has gone round the infield's centre,
clockwise seen from above: a lap is a full turn past the start line.
The default controls drive the kart; this script only reads
``entity.vehicle`` (setting an input would take the kart over).
"""

import math

LAPS = 3
GRID = (-3.0, 0.8, 8.5)
START = math.pi / 2  # the start line's angle round the centre (x = 0, z > 0)


def up_y(rotation_euler):
    """How much the kart's up points up: 1 upright, below 0 on its roof."""
    a, b, c = rotation_euler
    return math.cos(c) * math.cos(a) - math.sin(c) * math.sin(b) * math.sin(a)


def angle(position):
    return math.atan2(position[2], position[0])


def start(entity, ctx):
    s = entity.state
    s["last"] = angle(entity.transform.position)
    s["progress"] = START - s["last"]  # a little short of the line
    s["lap_start"] = 0.0
    s["upside_down"] = 0.0
    a = entity.attributes
    a["laps"] = 0
    a["best"] = 0.0


def update(entity, ctx):
    s, a = entity.state, entity.attributes
    t = ctx.time.elapsed
    p = entity.transform.position
    now = angle(p)
    step = (now - s["last"] + math.pi) % (2 * math.pi) - math.pi
    s["last"] = now
    s["progress"] -= step
    while s["progress"] >= 2 * math.pi * (a["laps"] + 1):
        lap = t - s["lap_start"]
        s["lap_start"] = t
        a["laps"] += 1
        if a["best"] == 0.0 or lap < a["best"]:
            a["best"] = round(lap, 2)
        print(f"lap {a['laps']}: {lap:.2f} s")

    rot = entity.transform.rotation_euler
    s["upside_down"] = s["upside_down"] + ctx.time.delta if up_y(rot) < 0.2 else 0.0
    if ctx.input.just_pressed("r") or s["upside_down"] > 2.0:
        entity.transform.position = GRID
        entity.transform.rotation_euler = (0.0, -math.pi / 2, 0.0)
        s["upside_down"] = 0.0
        s["last"] = angle(GRID)
        s["progress"] = 2 * math.pi * a["laps"] + START - s["last"]

    car = entity.vehicle
    speed = car.speed * 3.6 if car else 0.0
    lap_no = min(a["laps"] + 1, LAPS)
    ctx.hud.text(f"Lap {lap_no}/{LAPS}   {t - s['lap_start']:5.1f} s", 24, 24, size=22)
    best = f"{a['best']:.2f} s" if a["best"] else "-"
    ctx.hud.text(f"Best {best}   {speed:4.0f} km/h", 24, 54, size=18)
    if a["laps"] >= LAPS:
        ctx.hud.text("Finished! Keep driving, or press R.", 24, 84, size=18,
                     color=(1.0, 0.85, 0.3, 1.0))
    ctx.hud.text("W/S throttle   A/D steer   Space brake   R reset", 24, 690, size=14,
                 color=(0.9, 0.9, 0.9, 1.0))
