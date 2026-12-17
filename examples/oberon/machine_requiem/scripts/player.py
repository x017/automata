"""player: Echo, an android blade unit.

Camera-relative movement (WASD), jump (Space), a three-hit light combo
(left mouse / J), a heavy strike (right mouse / K), a dodge with
invincibility frames (Shift), a pod that snipes the nearest machine
(E / middle mouse), and a pause (Esc).

Her sword is the model's own, and the Blade entity rides its bone with a
hit volume the slash's animation events switch on and off: a cut hits what
the blade actually sweeps through (``combat`` and ``on_hit``). The pod
fires engine projectiles (``prefabs/pod_bullet.prefab``).

Health lives here. Machines and their shots don't touch it: they publish
``echo:hurt`` and this script decides whether the hit lands (it doesn't
during a dodge), and reboots Echo at her spawn point when it reaches zero.
The mission publishes ``echo:heal`` between waves.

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

# The sword slash clip is 0.875 s: a wind-up over the left shoulder, then
# the cut, live from 0.16 s to 0.34 s (the slash_on / slash_off events in
# models/echo.glb.import.ron), sweeping chest-high across the front about
# 1.2 m out and down to the right. Each step plays it at its own speed;
# times below are in clip seconds.
LIGHT = (
    {"speed": 1.35, "damage": 10, "end": 0.54},
    {"speed": 1.35, "damage": 12, "end": 0.54},
    {"speed": 1.1, "damage": 22, "end": 0.70},  # the finisher
)
HEAVY = {"speed": 0.8, "damage": 34, "end": 0.75}
CHAIN_AT = 0.38  # a queued light step starts once the cut is through
LOCK_RANGE = 6.0  # a swing turns Echo to the nearest machine this close
LUNGE_UNTIL = 0.2  # she steps in until just after the cut begins
LUNGE_SPEED = 11.0
KNOCK_LIGHT = 3.0  # m/s a cut shoves a machine
KNOCK_HEAVY = 8.0
HITSTOP_LIGHT = 0.045  # seconds the world holds still when a cut lands
HITSTOP_HEAVY = 0.085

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
    s["pending"] = 0
    s["heal"] = 0
    s["paused"] = False
    entity.attributes["health"] = MAX_HEALTH
    entity.attributes["max_health"] = MAX_HEALTH
    ctx.input.lock_mouse()
    # What machines, shots and the mission tell Echo (see the module docs).
    ctx.subscribe("echo:hurt", lambda msg: queue_hurt(entity, msg.data))
    ctx.subscribe("echo:heal", lambda msg: queue_heal(entity, msg.data))


def queue_hurt(entity, data):
    """A machine's hit, kept for ``hurt`` (two in one frame both count)."""
    entity.state["pending"] = entity.state.get("pending", 0) + int(data["damage"])


def queue_heal(entity, amount):
    entity.state["heal"] = entity.state.get("heal", 0) + int(amount)


def update(entity, ctx):
    s = entity.state
    inp = ctx.input
    dt = ctx.time.delta

    if pause(entity, ctx):
        draw_hud(entity, ctx)
        return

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


def pause(entity, ctx):
    """Esc pauses: the world's time stops (``ctx.time.scale = 0``), so the
    machines, their shots, the waves and every animation hold still, and
    the mouse is let go. Esc or a click carries on; Enter quits (where
    there's a window to close). Returns whether the game is paused."""
    s = entity.state
    inp = ctx.input
    if not s["paused"]:
        if inp.just_pressed("escape"):
            s["paused"] = True
            ctx.time.scale = 0.0
            inp.lock_mouse(False)
            return True
        if not inp.mouse_locked and inp.mouse_just_pressed("left"):
            inp.lock_mouse()  # the window lost the mouse: take it back
        return False
    if inp.just_pressed("escape") or inp.mouse_just_pressed("left"):
        s["paused"] = False
        ctx.time.scale = 1.0
        inp.lock_mouse()
        return False
    if inp.just_pressed("enter"):
        # The standalone game (main.py, run through run_scene) has a window
        # to close. Oberon's Play doesn't offer ctx.quit (stop with Play's
        # Stop button), so there Enter does nothing.
        quit_game = getattr(ctx, "quit", None)
        if quit_game is not None:
            quit_game()
    return True


def hurt(entity, ctx):
    """Applies the damage machines reported and any heal the mission grants.

    They arrive as messages (``queue_hurt``), so two hits in one frame both
    land; this is the only place that applies them, which is what makes a
    dodge's invincibility exact. A swing isn't cut short by a hit (she
    flinches only when she isn't swinging), and a rebooting Echo takes no
    more damage.
    """
    s = entity.state
    incoming = s.get("pending", 0)
    if incoming:
        s["pending"] = 0
        if s["dead"] > 0.0:
            pass
        elif s["invuln"] > 0.0:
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

    # Face where she runs (a swing turns her to its machine as it starts).
    if s["dodge"] <= 0.0 and s["attack"] is None and moving:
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

    # Walk (slower mid-swing; ``lunge`` steps her in), or dash.
    vx, vz = s["vel"]
    if s["dodge"] > 0.0:
        s["dodge"] -= dt
        vx = s["dodge_dir"][0] * DODGE_SPEED
        vz = s["dodge_dir"][1] * DODGE_SPEED
    elif (s["attack"] is not None and s["attack"]["target"] is not None
          and s["attack"]["t"] <= LUNGE_UNTIL):
        pass  # the lunge sets her pace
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


def combat(entity, ctx):
    """The light combo and the heavy strike, step by step.

    Each step plays the sword slash from the start (at its own speed); the
    Blade's hit volume rides Echo's sword bone and switches itself on and
    off with the clip's ``slash_on`` / ``slash_off`` events, so what the
    blade visibly sweeps through is what gets hit. A light press during a
    step queues the next one; it starts once the cut is through.
    """
    s = entity.state
    inp = ctx.input
    dt = ctx.time.delta
    light = inp.mouse_just_pressed("left") or inp.just_pressed("j")
    heavy = inp.mouse_just_pressed("right") or inp.just_pressed("k")

    a = s["attack"]
    if a is None:
        if s["dodge"] <= 0.0 and (light or heavy):
            begin_step(entity, ctx, "heavy" if heavy and not light else "light", 0)
        return
    if light:
        a["queued"] = True
    step = HEAVY if a["kind"] == "heavy" else LIGHT[a["step"]]
    a["t"] += dt * step["speed"]  # clip seconds
    lunge(entity, ctx, a)
    last = a["kind"] == "heavy" or a["step"] == len(LIGHT) - 1
    if a["queued"] and not last and a["t"] >= CHAIN_AT:
        begin_step(entity, ctx, "light", a["step"] + 1)
    elif a["t"] >= step["end"]:
        s["attack"] = None
        s["anim"] = None


def begin_step(entity, ctx, kind, index):
    """Starts one swing: the slash from the top, facing the nearest machine."""
    s = entity.state
    step = HEAVY if kind == "heavy" else LIGHT[index]
    target = nearest_enemy(ctx, entity, LOCK_RANGE)
    s["attack"] = {"kind": kind, "step": index, "t": 0.0, "queued": False,
                   "target": None if target is None else target.id}
    s["swing_damage"] = step["damage"]
    s["swing_heavy"] = kind == "heavy"
    if target is not None:
        tx, _, tz = target.transform.position
        px, _, pz = entity.transform.position
        s["facing"] = math.atan2(-(tx - px), -(tz - pz))
    anim = entity.animation
    if anim is not None:
        anim.play(ANIM_ATTACK, loop=False, fade=0.06, restart=True,
                  speed=step["speed"])
    s["anim"] = ANIM_ATTACK


def lunge(entity, ctx, a):
    """Before the cut lands, Echo steps in towards the machine she faces, so
    a swing started a little out of reach still connects."""
    s = entity.state
    if a["t"] > LUNGE_UNTIL or a["target"] is None:
        return
    target = ctx.scene.by_id(a["target"])
    if target is None or target.attributes.get("health", 0) <= 0:
        a["target"] = None
        return
    tx, _, tz = target.transform.position
    px, _, pz = entity.transform.position
    gap = math.hypot(tx - px, tz - pz) - target_reach(target)
    if gap <= 0.0:
        s["vel"] = (0.0, 0.0)
        return
    fx, fz = forward(s["facing"])
    speed = min(LUNGE_SPEED, gap / max(ctx.time.delta, 1e-3))
    s["vel"] = (fx * speed, fz * speed)


def target_reach(target):
    """How close Echo stops when she lunges at a machine: its body's radius
    plus a blade's length, so the cut lands on it."""
    return 2.2 if target.attributes.get("kind") == "boss" else 1.25


def on_animation_event(entity, ctx, name):
    """Echo's own clip events: the swing's sound as the cut starts."""
    if name == "slash_on":
        heavy = entity.state.get("swing_heavy", False)
        ctx.audio.play("sounds/swing.wav", volume=0.3, pitch=0.8 if heavy else 1.0)


def on_hit(entity, ctx, hit):
    """The Blade's hit volume touched something (it belongs to Echo, so her
    script hears it). Pod shots are bullet.py's business."""
    if hit.projectile is not None or hit.volume != "blade":
        return
    other = hit.other
    if other is None or other.attributes.get("kind") is None:
        return
    if other.attributes.get("health", 0) <= 0:
        return
    s = entity.state
    heavy = s.get("swing_heavy", False)
    damage = s.get("swing_damage", LIGHT[0]["damage"])
    other.attributes["health"] = other.attributes["health"] - damage
    # A shove along the cut, for the machine's script to play out.
    dx, _, dz = hit.direction
    px, _, pz = entity.transform.position
    ox, _, oz = other.transform.position
    away = math.hypot(ox - px, oz - pz) or 1.0
    push = KNOCK_HEAVY if heavy else KNOCK_LIGHT
    other.attributes["knock"] = (((ox - px) / away + dx * 0.5) * push, 0.0,
                                 ((oz - pz) / away + dz * 0.5) * push)
    ctx.particles.burst("sparks", hit.point, count=10 + damage // 3,
                        color=(12.0, 7.0, 2.5, 1.0))
    s["combo"] += 1
    s["combo_time"] = COMBO_KEEP
    s["shake"] = max(s["shake"], 0.8 if heavy else 0.4)
    step = s["attack"]["step"] if s["attack"] is not None else 0
    ctx.audio.play("sounds/heavy.wav" if heavy else "sounds/slash.wav",
                   volume=0.4, pitch=0.9 + 0.1 * step)
    # Hit-stop: the world holds still for a blink, so the cut feels solid.
    ctx.time.freeze(HITSTOP_HEAVY if heavy or damage >= 20 else HITSTOP_LIGHT)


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
    # An engine projectile: it homes a little on the machine it was aimed
    # at, never strikes Echo, and bullet.py says what its hit does.
    ctx.projectiles.fire("prefabs/pod_bullet.prefab", origin,
                         direction=direction, owner=entity, target=target)
    ctx.particles.burst("magic", origin, direction, count=6,
                        color=(0.4, 3.0, 6.0, 1.0))
    ctx.audio.play("sounds/pod.wav", volume=0.3)


def visuals(entity, ctx):
    """A glint trail along the blade while its cut is live, and the pod on
    station at her shoulder."""
    s = entity.state
    x, y, z = entity.transform.position
    fx, fz = forward(s["facing"])
    rx, rz = -fz, fx

    blade = ctx.scene.find("Blade")
    if blade is not None and blade.hit_volume is not None and blade.hit_volume.active:
        ctx.particles.burst("motes", blade.transform.position, count=3,
                            color=(1.2, 3.0, 4.0, 1.0))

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
    elif s["attack"] is not None:
        return  # each swing plays its own slash (begin_step)
    elif s.get("hit_anim", 0.0) > 0.0:
        clip, loop = "CharacterArmature|HitRecieve", False
    elif s["dodge"] > 0.0:
        clip, loop = ANIM_ROLL, False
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
        hud.text("WASD move · Space jump · LMB/J light · RMB/K heavy · Shift dodge"
                 " · E pod · Esc pause",
                 cx, h - 40, size=17, align="center",
                 color=(0.95, 0.93, 0.88, 0.8 * alpha), shadow=True)

    if s["paused"]:
        hud.rect(cx, cy, w, h, (0.0, 0.0, 0.0, 0.5))
        hud.text("PAUSED", cx, cy - 20, size=54, align="center",
                 color=(0.95, 0.93, 0.88, 1.0), shadow=True)
        hud.text("Esc or click to carry on  ·  Enter to quit", cx, cy + 36,
                 size=20, align="center", color=(0.85, 0.82, 0.75, 0.85),
                 shadow=True)
    elif s["dead"] > 0.0:
        hud.rect(cx, cy, w, h, (0.02, 0.0, 0.0, 0.55))
        hud.text("SYSTEM FAILURE", cx, cy - 20, size=54, align="center",
                 color=(1.0, 0.25, 0.2, 1.0), shadow=True)
        hud.text(f"rebooting in {max(0.0, s['dead']):.1f}",
                 cx, cy + 40, size=22, align="center", shadow=True)
