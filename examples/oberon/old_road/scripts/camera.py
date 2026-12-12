"""camera: a third-person camera over the Wayfarer's shoulder, with lock-on.

The mouse turns it round her (the cursor is captured; Esc frees it, a click
takes it back). It keeps out of walls and rocks with a ray cast from her
head to where it wants to be.

**Tab** locks on to the training dummy nearest the middle of the screen
that's in sight (``ctx.camera.pick``), **Q** / **E** step to the next one
left or right, and Tab again lets go. While locked, the camera keeps both
her and the target in frame (``ctx.camera.frame``) and draws a ring on the
target. The lock lets go by itself when the target goes down or gets too
far away. The target's name goes in this entity's ``target`` attribute,
where ``wayfarer.py`` reads it to face the target, lob stones at it and
home bolts in on it.

None of this is lock-on built into the engine: ``pick``, ``frame`` and
``to_screen`` are general camera tools (the same ones keep two players in
a split-free co-op view, or a racing pack in shot), and this script makes a
lock-on out of them.
"""

import math

DISTANCE = 4.6
PIVOT = 1.45  # the height it looks at, above her feet
SENSITIVITY = 1.0 / 600.0  # radians per pixel of mouse movement
PITCH = (-0.5, 0.9)
SMOOTH = 10.0
REACH = 22.0  # how far away a target can be locked on
LET_GO = 30.0  # and how far until the lock lets go
RING = (1.0, 0.45, 0.25, 0.9)


def start(entity, ctx):
    s = entity.state
    s["yaw"] = 0.0
    s["pitch"] = 0.25
    player = ctx.scene.find("Wayfarer")
    if player is not None:
        # Behind her: she faces +Z turned by her yaw, so look along it.
        s["yaw"] = player.transform.rotation_euler[1] + math.pi
    entity.attributes["target"] = ""
    ctx.settings.bind("lock", "tab", "pad_r3")
    ctx.settings.bind("next", "e", "pad_rb")
    ctx.settings.bind("previous", "q", "pad_lb")


def candidates(ctx):
    """The training dummies that are loaded and still standing."""
    return [e for e in ctx.scene if e.attributes.get("health", 0) > 0
            and "group" in e.attributes]


def update(entity, ctx):
    s = entity.state
    inp = ctx.input
    cam = entity.camera
    player = ctx.scene.find("Wayfarer")
    if player is None or cam is None:
        return
    px, py, pz = player.transform.position
    pivot = (px, py + PIVOT, pz)

    if inp.mouse_locked:
        dx, dy = inp.mouse_delta
        s["yaw"] -= dx * SENSITIVITY
        s["pitch"] += dy * SENSITIVITY
    s["pitch"] = max(PITCH[0], min(PITCH[1], s["pitch"]))

    target = lock_on(entity, ctx, player)
    if target is not None:
        # Both in frame, her nearer the middle.
        cam.frame([player, (target, 0.6)], padding=1.35, min_distance=5.5, max_distance=16.0,
                  smooth=6.0)
        # Keep the orbit where the lock leaves the camera, so letting go
        # doesn't swing it round.
        (ex, _, ez), (tx, _, tz) = cam.position, cam.target
        s["yaw"] = math.atan2(ex - tx, ez - tz)
        tx, ty, tz = target.transform.position
        at = cam.to_screen((tx, ty + 1.1, tz))
        if at is not None:
            ctx.hud.image("builtin:ring", at[0], at[1], size=(44, 44), color=RING)
        return

    yaw, pitch = s["yaw"], s["pitch"]
    back = (math.sin(yaw) * math.cos(pitch), math.sin(pitch), math.cos(yaw) * math.cos(pitch))
    distance = DISTANCE
    hit = ctx.physics.raycast(pivot, back, DISTANCE + 0.3, ignore=player)
    if hit is not None and (hit.entity is None or "health" not in hit.entity.attributes):
        distance = max(0.8, hit.distance - 0.3)
    eye = tuple(p + b * distance for p, b in zip(pivot, back))
    # Glides after her, but jumps straight in front of a wall.
    k = 1.0 if distance < DISTANCE else min(1.0, SMOOTH * ctx.time.real_delta)
    cx, cy, cz = cam.position
    cam.position = (cx + (eye[0] - cx) * k, cy + (eye[1] - cy) * k, cz + (eye[2] - cz) * k)
    cam.look_at(pivot)


def lock_on(entity, ctx, player):
    """Takes and switches the lock (Tab, Q, E); returns the target or None."""
    inp = ctx.input
    cam = entity.camera
    names = candidates(ctx)
    current = ctx.scene.find(entity.attributes.get("target", "") or "~")
    if current is not None and current not in names:
        current = None  # it went down
    if current is not None:
        cx, _, cz = current.transform.position
        px, _, pz = player.transform.position
        if math.hypot(cx - px, cz - pz) > LET_GO:
            current = None
    if inp.just_pressed("lock"):
        if current is not None:
            current = None
        else:
            current = cam.pick(names, max_distance=REACH, ignore=player)
    elif current is not None and inp.just_pressed("next"):
        current = cam.pick(names, current=current, step="right", ignore=player) or current
    elif current is not None and inp.just_pressed("previous"):
        current = cam.pick(names, current=current, step="left", ignore=player) or current
    entity.attributes["target"] = current.name if current is not None else ""
    return current
