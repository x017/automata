"""Looks straight down twice a frame and counts the balls resting on the
sieve and on the floor (not the ones still falling).

A plain ray stops at the first collider: the sieve (or a ball on it). With
``layers=["Red"]`` the ray only sees red balls, so it looks through the
sieve at the red ones on the floor below.
"""

SIEVE_TOP = 3.0


def update(entity, ctx):
    a = entity.attributes
    origin = entity.transform.position
    plain = ctx.physics.raycast(origin, (0, -1, 0), 20)
    red = ctx.physics.raycast(origin, (0, -1, 0), 20, layers=["Red"])
    a["sees"] = plain.entity.name if plain and plain.entity else ""
    a["sees_red"] = red.entity.name if red and red.entity else ""

    counts = {"Red": [0, 0], "Blue": [0, 0], "Ghost": [0, 0]}
    for e in ctx.scene:
        kind = (e.name or "").split(" ")[0]
        if kind in counts and (e.name or "").endswith(tuple("0123456789")):
            y = e.transform.position[1]
            if SIEVE_TOP < y < SIEVE_TOP + 0.6:  # resting on the sieve
                counts[kind][0] += 1
            elif y < 0.6:  # on the floor
                counts[kind][1] += 1
    for kind, (up, down) in counts.items():
        a[f"{kind.lower()}_on_sieve"] = up
        a[f"{kind.lower()}_on_floor"] = down

    ctx.hud.text(
        f"On the sieve: {counts['Blue'][0]} blue, {counts['Red'][0]} red, {counts['Ghost'][0]} ghost",
        24, 24, size=20,
    )
    ctx.hud.text(
        f"On the floor: {counts['Red'][1]} red, {counts['Blue'][1]} blue, {counts['Ghost'][1]} ghost",
        24, 52, size=20,
    )
    ctx.hud.text(
        f"Straight down: {a['sees'] or '-'}   Only red: {a['sees_red'] or '-'}",
        24, 80, size=16, color=(0.85, 0.85, 0.85, 1.0),
    )
