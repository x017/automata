"""rules: the mission director.

Runs the machine waves, keeps score, and draws the mission HUD: banners,
the score, and the Garden Engine's health bar. Clear every wave and the
mission is complete; R begins again.

Wave enemies are spawned from prefab files, so the same prefabs are usable
from Oberon by hand.
"""

import math

WAVES = [
    [("stubby", 3)],
    [("stubby", 4), ("gunner", 1)],
    [("stubby", 5), ("gunner", 2)],
    [("boss", 1)],
]
PREFABS = {
    "stubby": "prefabs/stubby.prefab",
    "gunner": "prefabs/gunner.prefab",
    "boss": "prefabs/boss.prefab",
}
SPAWN_RADIUS = 15.0
HEAL = 30


def start(entity, ctx):
    s = entity.state
    s["wave"] = -1
    s["delay"] = 1.0
    s["known"] = set()
    s["kills"] = 0
    s["score"] = 0
    s["banner"] = "MACHINE REQUIEM"
    s["sub"] = "the garden remembers"
    s["banner_time"] = 4.0
    s["done"] = False
    s["best"] = int(ctx.save.get("best", 0))
    s["angle"] = ctx.random.uniform(0.0, math.tau)
    entity.attributes["score"] = 0


def spawn_wave(entity, ctx, index):
    s = entity.state
    s["wave"] = index
    s["delay"] = 2.0
    final = index == len(WAVES) - 1
    s["banner"] = "FINAL WAVE" if final else f"WAVE {index + 1} / {len(WAVES)}"
    s["sub"] = "THE GARDEN ENGINE AWAKENS" if final else "machines inbound"
    s["banner_time"] = 3.0

    player = ctx.scene.find("Player")
    if player is not None and index > 0:
        player.state["heal"] = HEAL

    if final:
        ctx.scene.spawn(PREFABS["boss"], position=(0.0, 0.5, -12.0))
        return
    total = sum(n for _, n in WAVES[index])
    i = 0
    for kind, count in WAVES[index]:
        for _ in range(count):
            angle = (s["angle"] + i * math.tau / total
                     + ctx.random.uniform(-0.25, 0.25))
            i += 1
            radius = SPAWN_RADIUS + ctx.random.uniform(-2.0, 2.0)
            ctx.scene.spawn(PREFABS[kind],
                            position=(math.cos(angle) * radius, 0.3,
                                      math.sin(angle) * radius))


def update(entity, ctx):
    s = entity.state
    dt = ctx.time.delta
    s["banner_time"] = max(0.0, s["banner_time"] - dt)

    living = [e for e in ctx.scene
              if e.attributes.get("kind") is not None
              and e.attributes.get("health", 0) > 0]
    ids = {e.id for e in living}
    for _ in s["known"] - ids:
        s["kills"] += 1
        s["score"] += 10
    s["known"] = ids
    entity.attributes["score"] = s["score"]
    entity.attributes["wave"] = s["wave"] + 1
    entity.attributes["done"] = s["done"]

    if s["done"]:
        if ctx.input.just_pressed("r"):
            restart(entity, ctx)
    elif s["wave"] < 0 or not living:
        s["delay"] -= dt
        if s["delay"] <= 0.0:
            if s["wave"] < 0:
                spawn_wave(entity, ctx, 0)
            elif s["wave"] + 1 < len(WAVES):
                spawn_wave(entity, ctx, s["wave"] + 1)
            else:
                finish(entity, ctx)
    draw_hud(entity, ctx)


def finish(entity, ctx):
    s = entity.state
    s["done"] = True
    s["banner"] = "MISSION COMPLETE"
    s["sub"] = "the garden falls silent"
    s["banner_time"] = 8.0
    s["score"] += 500
    s["best"] = max(s["best"], s["score"])
    ctx.save["best"] = s["best"]


def restart(entity, ctx):
    s = entity.state
    s["wave"] = -1
    s["delay"] = 1.0
    s["known"] = set()
    s["kills"] = 0
    s["score"] = 0
    s["done"] = False
    s["banner"] = "MACHINE REQUIEM"
    s["sub"] = "the garden remembers"
    s["banner_time"] = 3.0
    player = ctx.scene.find("Player")
    if player is not None:
        player.state["heal"] = 100


def draw_hud(entity, ctx):
    s = entity.state
    hud = ctx.hud
    w, h = hud.size
    cx, cy = hud.center

    if s["banner_time"] > 0.0 and s["banner"]:
        alpha = min(1.0, s["banner_time"])
        hud.text(s["banner"], cx, h * 0.30, size=52, align="center",
                 color=(0.95, 0.93, 0.88, alpha), shadow=True)
        hud.text(s["sub"], cx, h * 0.30 + 44, size=20, align="center",
                 color=(0.85, 0.82, 0.75, 0.8 * alpha), shadow=True)

    hud.text(f"{s['score']:06d}", w - 48, 40, size=26, align="right",
             color=(0.95, 0.93, 0.88, 0.9), shadow=True)
    hud.text(f"KILLS {s['kills']}", w - 48, 68, size=16, align="right",
             color=(0.9, 0.85, 0.75, 0.7), shadow=True)
    hud.text(f"BEST {s['best']:06d}", w - 48, 88, size=16, align="right",
             color=(0.9, 0.85, 0.75, 0.55), shadow=True)

    for e in ctx.scene:
        if e.attributes.get("kind") == "boss" and e.attributes.get("health", 0) > 0:
            frac = (e.attributes["health"]
                    / max(1, e.attributes.get("max_health", 1)))
            hud.text("THE GARDEN ENGINE", cx, 92, size=20, align="center",
                     color=(0.95, 0.9, 0.85, 0.9), shadow=True)
            hud.rect(cx, 116, 520, 10, (0.0, 0.0, 0.0, 0.6))
            hud.rect(cx - (520 - 520 * frac) / 2, 116, 520 * frac, 6,
                     (0.95, 0.3, 0.25, 1.0))
            break

    if s["done"]:
        hud.rect(cx, cy, w, h, (0.01, 0.0, 0.0, 0.45))
        hud.text("MISSION COMPLETE", cx, cy - 30, size=58, align="center",
                 color=(0.95, 0.93, 0.88, 1.0), shadow=True)
        hud.text(f"score {s['score']}", cx, cy + 30, size=28,
                 align="center", shadow=True)
        hud.text("R to begin again", cx, cy + 70, size=18, align="center",
                 color=(0.85, 0.82, 0.75, 0.7), shadow=True)
