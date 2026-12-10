"""player: Echo, an android blade unit.

Camera-relative movement (WASD), jump (Space), a three-hit light combo
(left mouse / J), a heavy strike (right mouse / K), a dodge with
invincibility frames (Shift), and a pod that snipes the nearest machine
(E / middle mouse).

Health lives here. Machines add to Echo's live script state
(``pending``); this script decides whether the hit lands (it doesn't
during a dodge) and reboots Echo at her spawn point when it reaches zero.

The CC0 character model stands on its origin (feet), so the entity is at
ground level and every height below is measured in metres above it.
"""

import math

MAX_HEALTH = 100
SPEED = 7.0
ACCEL = 24.0
JUMP = 8.5
GRAVITY = 26.0
EYE = 1.4  # camera / aim height above the feet

# Light combo: (wind-up, active, recovery) per step.
LIGHT_STEPS = ((0.06, 0.10, 0.13), (0.06, 0.10, 0.16), (0.10, 0.14, 0.30))
LIGHT_DAMAGE = (10, 12, 22)
LIGHT_REACH = 1.3
LIGHT_RADIUS = 1.6
HEAVY_WIND, HEAVY_ACTIVE, HEAVY_RECOVER = 0.20, 0.12, 0.30
HEAVY_DAMAGE = 34
HEAVY_REACH = 1.5
HEAVY_RADIUS = 2.2

DODGE_TIME = 0.22
DODGE_SPEED = 16.0
DODGE_COOLDOWN = 0.55
IFRAMES = 0.32

POD_COOLDOWN = 0.22
POD_RANGE = 26.0
COMBO_KEEP = 1.1

# The CC0 models are authored facing +Z; the engine's forward is -Z.
MODEL_YAW = math.pi

# Clips of the character model.
ANIM_IDLE = "CharacterArmature|Idle_Sword"
ANIM_RUN = "CharacterArmature|Run"
ANIM_ATTACK = "CharacterArmature|Sword_Slash"
ANIM_ROLL = "CharacterArmature|Roll"
ANIM_DEATH = "CharacterArmature|Death"


def forward(yaw):
    """Unit (x, z) the entity faces: yaw 0 faces -Z, like the camera."""
    return (-math.sin(yaw), -math.cos(yaw))


def start(entity, ctx):
    s = entity.state
    s["spawn"] = tuple(entity.transform.position)
    s["health"] = MAX_HEALTH
    s["facing"] = 0.0
    s["vy"] = 0.0
    s["vel"] = (0.0, 0.0)
    s["attack"] = None
    s["dodge"] = 0.0
    s["dodge_dir"] = (0.0, -1.0)
    s["dodge_cd"] = 0.0
    s["invuln"] = 0.0
    s["pod_cd"] = 0.0
    s["dead"] = 0.0
    s["flash"] = 0.0
    s["shake"] = 0.0
    s["combo"] = 0
    s["combo_time"] = 0.0
    s["hint"] = 16.0
    s["deaths"] = 0
    s["pod_kick"] = 0.0
    s["anim"] = None
    entity.attributes["health"] = MAX_HEALTH
    entity.attributes["max_health"] = MAX_HEALTH
    ctx.input.lock_mouse()


def update(entity, ctx):
    s = entity.state
    inp = ctx.input
    dt = ctx.time.delta

    # Mouse capture: Esc lets go, a click takes it back, a second Esc quits.
    s["esc_time"] = max(0.0, s.get("esc_time", 0.0) - dt)
    if inp.just_pressed("escape"):
        if s["esc_time"] > 0.0:
            quit_game = getattr(ctx, "quit", None)
            if quit_game is not None:
                quit_game()
        else:
            s["esc_time"] = 0.8
            inp.lock_mouse(False)
    elif not inp.mouse_locked and inp.mouse_just_pressed("left"):
        inp.lock_mouse()
        s["esc_time"] = 0.0

    s["invuln"] = max(0.0, s["invuln"] - dt)
    s["dodge_cd"] = max(0.0, s["dodge_cd"] - dt)
    s["pod_cd"] = max(0.0, s["pod_cd"] - dt)
    s["combo_time"] = max(0.0, s["combo_time"] - dt)
    s["flash"] = max(0.0, s["flash"] - dt * 3.0)
    s["shake"] = max(0.0, s["shake"] - dt * 2.2)
    s["hint"] = max(0.0, s["hint"] - dt)
    s["pod_kick"] = max(0.0, s["pod_kick"] - dt * 6.0)
    s["hit_anim"] = max(0.0, s.get("hit_anim", 0.0) - dt)
    if s["combo_time"] <= 0.0:
        s["combo"] = 0

    hurt(entity, ctx)
    if s["dead"] > 0.0:
        s["dead"] -= dt
        entity.character_velocity = (0.0, 0.0, 0.0)
        if s["dead"] <= 0.0:
            reboot(entity, ctx)
        animate(entity, ctx)
        draw_hud(entity, ctx)
        return

    move(entity, ctx)
    combat(entity, ctx)
    pod(entity, ctx)
    visuals(entity, ctx)
    animate(entity, ctx)
    draw_hud(entity, ctx)


def hurt(entity, ctx):
    """Applies the damage machines queued and any heal the mission grants.

    Machines add to Echo's live script state (``pending``), so two hits in
    one frame both land; this script is the only place that applies them,
    which is what makes a dodge's invincibility exact.
    """
    s = entity.state
    incoming = s.get("pending", 0)
    if incoming:
        s["pending"] = 0
        if s["invuln"] > 0.0:
            x, y, z = entity.transform.position
            ctx.particles.burst("motes", (x, y + 1.0, z), count=8)
        else:
            s["health"] -= incoming
            s["flash"] = 1.0
            s["shake"] = 0.6
            s["combo"] = 0
            entity.attributes["health"] = s["health"]
            x, y, z = entity.transform.position
            ctx.particles.burst("sparks", (x, y + 1.0, z), count=16,
                                color=(9.0, 1.4, 1.4, 1.0))
            s["hit_anim"] = 0.22
    heal = s.get("heal", 0)
    if heal:
        s["heal"] = 0
        s["health"] = min(MAX_HEALTH, s["health"] + heal)
        entity.attributes["health"] = s["health"]
    if s["health"] <= 0.0 and s["dead"] <= 0.0:
        s["dead"] = 2.6
        s["attack"] = None
        x, y, z = entity.transform.position
        ctx.particles.burst("debris", (x, y + 1.0, z), count=30)


def reboot(entity, ctx):
    s = entity.state
    s["deaths"] += 1
    s["health"] = MAX_HEALTH
    s["invuln"] = 2.0
    s["vy"] = 0.0
    s["vel"] = (0.0, 0.0)
    s["attack"] = None
    s["combo"] = 0
    s["anim"] = None
    entity.transform.position = s["spawn"]
    entity.attributes["health"] = MAX_HEALTH
    entity.attributes["deaths"] = s["deaths"]


def camera_yaw(entity, ctx):
    """The direction the camera looks, flattened: where "forward" means."""
    cam = ctx.camera
    if cam is None:
        return entity.state["facing"]
    ex, _, ez = cam.position
    tx, _, tz = cam.target
    if math.hypot(tx - ex, tz - ez) < 1e-4:
        return entity.state["facing"]
    return math.atan2(-(tx - ex), -(tz - ez))


def move(entity, ctx):
    s = entity.state
    inp = ctx.input
    dt = ctx.time.delta
    ahead = max(-1.0, min(1.0, inp.axis("s", "w") + inp.axis("down", "up")))
    side = max(-1.0, min(1.0, inp.axis("a", "d") + inp.axis("left", "right")))
    yaw = camera_yaw(entity, ctx)
    fx, fz = forward(yaw)
    rx, rz = -fz, fx
    mx = fx * ahead + rx * side
    mz = fz * ahead + rz * side
    length = math.hypot(mx, mz)
    if length > 1.0:
        mx, mz = mx / length, mz / length
    moving = length > 0.01

    # Face where she runs; while swinging, face the nearest machine.
    if s["dodge"] <= 0.0:
        if s["attack"] is not None:
            target = nearest_enemy(ctx, entity, 10.0)
            if target is not None:
                tx, _, tz = target.transform.position
                px, _, pz = entity.transform.position
                s["facing"] = math.atan2(-(tx - px), -(tz - pz))
        elif moving:
            s["facing"] = math.atan2(-mx, -mz)
    entity.transform.rotation_euler = (0.0, s["facing"] + MODEL_YAW, 0.0)

    # Dodge: a burst in the input direction (or straight ahead).
    if (inp.just_pressed("shift") and s["dodge_cd"] <= 0.0
            and s["dodge"] <= 0.0 and s["attack"] is None):
        dx, dz = (mx, mz) if moving else forward(s["facing"])
        length = math.hypot(dx, dz) or 1.0
        s["dodge_dir"] = (dx / length, dz / length)
        s["dodge"] = DODGE_TIME
        s["dodge_cd"] = DODGE_COOLDOWN
        s["invuln"] = max(s["invuln"], IFRAMES)
        s["attack"] = None
        s["anim"] = None
        x, y, z = entity.transform.position
        ctx.particles.burst("dust", (x, y + 0.2, z), count=12)
        ctx.audio.play("sounds/dodge.wav", volume=0.4)

    # Walk (slower mid-swing), or dash.
    vx, vz = s["vel"]
    if s["dodge"] > 0.0:
        s["dodge"] -= dt
        vx = s["dodge_dir"][0] * DODGE_SPEED
        vz = s["dodge_dir"][1] * DODGE_SPEED
    else:
        speed = SPEED * (0.25 if s["attack"] is not None else 1.0)
        k = min(1.0, ACCEL * dt / max(speed, 0.01))
        vx += (mx * speed - vx) * k
        vz += (mz * speed - vz) * k
    s["vel"] = (vx, vz)

    grounded = entity.grounded
    vy = s["vy"]
    if grounded and vy <= 0.0:
        vy = -2.0  # keep the controller pressed onto slopes
    else:
        vy -= GRAVITY * dt
    if inp.just_pressed("space") and grounded and s["attack"] is None:
        vy = JUMP
        ctx.audio.play("sounds/jump.wav", volume=0.35)
    s["vy"] = vy
    entity.character_velocity = (vx, vy, vz)


def timings(attack):
    if attack["kind"] == "light":
        return LIGHT_STEPS[attack["step"]]
    return HEAVY_WIND, HEAVY_ACTIVE, HEAVY_RECOVER


def combat(entity, ctx):
    s = entity.state
    inp = ctx.input
    dt = ctx.time.delta
    light = inp.mouse_just_pressed("left") or inp.just_pressed("j")
    heavy = inp.mouse_just_pressed("right") or inp.just_pressed("k")

    if s["attack"] is None and s["dodge"] <= 0.0:
        if light:
            s["attack"] = {"kind": "light", "step": 0, "t": 0.0,
                           "hit": False, "queued": False}
        elif heavy:
            s["attack"] = {"kind": "heavy", "step": 0, "t": 0.0,
                           "hit": False, "queued": False}
    elif s["attack"] is not None:
        a = s["attack"]
        if light:
            a["queued"] = True
        a["t"] += dt
        wind, active, recover = timings(a)
        if not a["hit"] and a["t"] >= wind:
            a["hit"] = True
            strike(entity, ctx)
        if a["t"] >= wind + active + recover:
            if a["queued"] and a["kind"] == "light" and a["step"] < len(LIGHT_STEPS) - 1:
                s["attack"] = {"kind": "light", "step": a["step"] + 1, "t": 0.0,
                               "hit": False, "queued": False}
                s["anim"] = None
            else:
                s["attack"] = None
                s["anim"] = None


def strike(entity, ctx):
    """One swing's hit: a sphere in front of Echo finds every machine in it."""
    s = entity.state
    a = s["attack"]
    x, y, z = entity.transform.position
    fx, fz = forward(s["facing"])
    if a["kind"] == "light":
        reach, radius = LIGHT_REACH, LIGHT_RADIUS
        damage = LIGHT_DAMAGE[a["step"]]
    else:
        reach, radius = HEAVY_REACH, HEAVY_RADIUS
        damage = HEAVY_DAMAGE
    center = (x + fx * reach, y + 1.0, z + fz * reach)
    hits = 0
    for target in ctx.physics.overlap_sphere(center, radius, ignore=entity):
        if target.attributes.get("kind") is None:
            continue
        if target.attributes.get("health", 0) <= 0:
            continue
        target.attributes["health"] = target.attributes.get("health", 0) - damage
        tx, ty, tz = target.transform.position
        ctx.particles.burst("sparks", (tx, ty + 0.7, tz),
                            count=10 + damage // 3,
                            color=(12.0, 7.0, 2.5, 1.0))
        hits += 1
    s["shake"] = max(s["shake"], 0.8 if a["kind"] == "heavy" else 0.4)
    if hits:
        s["combo"] += hits
        s["combo_time"] = COMBO_KEEP
        ctx.audio.play("sounds/heavy.wav" if a["kind"] == "heavy" else "sounds/slash.wav",
                       volume=0.4, pitch=0.9 + 0.1 * a["step"])
    else:
        ctx.audio.play("sounds/swing.wav", volume=0.25)


def nearest_enemy(ctx, entity, max_distance):
    px, py, pz = entity.transform.position
    best = None
    best_d = max_distance * max_distance
    for other in ctx.scene:
        if other.attributes.get("kind") is None:
            continue
        if other.attributes.get("health", 0) <= 0:
            continue
        ox, oy, oz = other.transform.position
        d = (ox - px) ** 2 + (oy - py) ** 2 + (oz - pz) ** 2
        if d < best_d:
            best, best_d = other, d
    return best


def pod(entity, ctx):
    """E fires a pod bolt at the nearest machine (or straight ahead)."""
    s = entity.state
    inp = ctx.input
    if not (inp.just_pressed("e") or inp.mouse_just_pressed("middle")):
        return
    if s["pod_cd"] > 0.0:
        return
    s["pod_cd"] = POD_COOLDOWN
    s["pod_kick"] = 1.0
    px, py, pz = entity.transform.position
    fx, fz = forward(s["facing"])
    target = nearest_enemy(ctx, entity, POD_RANGE)
    origin = (px + fx * 0.4, py + 1.5, pz + fz * 0.4)
    if target is not None:
        tx, ty, tz = target.transform.position
        aim = (tx - origin[0], ty + 0.8 - origin[1], tz - origin[2])
    else:
        aim = (fx * 10.0, 0.0, fz * 10.0)
    length = math.sqrt(sum(c * c for c in aim)) or 1.0
    direction = tuple(c / length for c in aim)
    ctx.scene.spawn("prefabs/pod_bullet.prefab", position=origin,
                    attributes={"dir": direction})
    ctx.particles.burst("magic", origin, direction, count=6,
                        color=(0.4, 3.0, 6.0, 1.0))
    ctx.audio.play("sounds/pod.wav", volume=0.3)


def visuals(entity, ctx):
    """Sweeps the blade trail through swings and keeps the pod on station."""
    s = entity.state
    x, y, z = entity.transform.position
    fx, fz = forward(s["facing"])
    rx, rz = -fz, fx

    blade = ctx.scene.find("Blade")
    if blade is not None:
        if s["attack"] is not None:
            a = s["attack"]
            wind, active, recover = timings(a)
            span = max(0.01, active + recover)
            p = max(0.0, min(1.0, (a["t"] - wind * 0.5) / span))
            swing = 1.3 - 2.6 * p
            bx, bz = forward(s["facing"] + swing)
            blade.transform.position = (x + bx * 1.0 + rx * 0.25, y + 1.2,
                                        z + bz * 1.0 + rz * 0.25)
            blade.transform.rotation_euler = (0.5, s["facing"] + swing, 0.7)
            if wind * 0.5 <= a["t"] <= wind + active + recover * 0.5:
                ctx.particles.burst(
                    "motes",
                    (blade.transform.position[0], blade.transform.position[1],
                     blade.transform.position[2]),
                    count=2, color=(1.2, 3.0, 4.0, 1.0))
        else:
            blade.transform.position = (x, -100.0, z)  # sheathed, out of sight

    pod = ctx.scene.find("Pod")
    if pod is not None:
        bob = math.sin(ctx.time.elapsed * 4.0) * 0.06
        pod.transform.position = (
            x - rx * 0.55 - fx * (0.15 + s["pod_kick"] * 0.15),
            y + 1.6 + bob,
            z - rz * 0.55 - fz * (0.15 + s["pod_kick"] * 0.15),
        )
        pod.transform.rotation_euler = (0.0, s["facing"], 0.0)


def animate(entity, ctx):
    """Picks the character clip for what Echo is doing."""
    s = entity.state
    anim = entity.animation
    if anim is None:
        return
    if s["dead"] > 0.0:
        clip, loop = ANIM_DEATH, False
    elif s.get("hit_anim", 0.0) > 0.0:
        clip, loop = "CharacterArmature|HitRecieve", False
    elif s["dodge"] > 0.0:
        clip, loop = ANIM_ROLL, False
    elif s["attack"] is not None:
        clip, loop = ANIM_ATTACK, False
    elif math.hypot(*s["vel"]) > 0.8:
        clip, loop = ANIM_RUN, True
    else:
        clip, loop = ANIM_IDLE, True
    if clip != s["anim"]:
        s["anim"] = clip
        anim.play(clip, loop=loop, fade=0.12, restart=True)


def draw_hud(entity, ctx):
    s = entity.state
    hud = ctx.hud
    w, h = hud.size
    cx, cy = hud.center

    if s["flash"] > 0.0:
        hud.rect(w / 2, h / 2, w, h, (0.8, 0.05, 0.03, 0.35 * s["flash"]))

    # NieR-ish thin health bar, top left.
    x0, y0, bar_w = 40.0, 46.0, 260.0
    frac = max(0.0, s["health"]) / MAX_HEALTH
    hud.text("ECHO  ·  BLADE UNIT", x0, y0 - 18, size=16,
             color=(0.95, 0.93, 0.88, 0.85), shadow=True)
    hud.rect(x0 + bar_w / 2, y0 + 8, bar_w + 6, 12, (0.0, 0.0, 0.0, 0.55))
    if frac > 0:
        color = (0.95, 0.93, 0.9, 1.0) if frac > 0.3 else (1.0, 0.35, 0.3, 1.0)
        hud.rect(x0 + (bar_w * frac) / 2, y0 + 8, bar_w * frac, 8, color)
    hud.text(f"{max(0, int(s['health']))}", x0 + bar_w + 18, y0 + 8,
             size=16, color=(0.95, 0.93, 0.88, 0.9), shadow=True)

    # Dodge readiness: a small diamond that fills back up.
    ready = s["dodge_cd"] <= 0.0
    hud.rect(x0 + 8, y0 + 30, 8, 8, (0.95, 0.93, 0.88, 0.9 if ready else 0.25))

    if s["combo"] > 1:
        alpha = min(1.0, s["combo_time"] + 0.3)
        hud.text(f"{s['combo']} HITS", w - 48, h - 96, size=36,
                 align="right", color=(1.0, 0.9, 0.75, alpha), shadow=True)

    if s["hint"] > 0.0:
        alpha = min(1.0, s["hint"])
        hud.text("WASD move · Space jump · LMB/J light · RMB/K heavy · Shift dodge · E pod",
                 cx, h - 40, size=17, align="center",
                 color=(0.95, 0.93, 0.88, 0.8 * alpha), shadow=True)

    if s["dead"] > 0.0:
        hud.rect(cx, cy, w, h, (0.02, 0.0, 0.0, 0.55))
        hud.text("SYSTEM FAILURE", cx, cy - 20, size=54, align="center",
                 color=(1.0, 0.25, 0.2, 1.0), shadow=True)
        hud.text(f"rebooting in {max(0.0, s['dead']):.1f}",
                 cx, cy + 40, size=22, align="center", shadow=True)
