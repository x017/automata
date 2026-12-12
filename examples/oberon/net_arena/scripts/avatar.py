"""An avatar: its owner walks it (WASD or the arrows) and shoots (Space)
at the drone.

The avatar is a ``predicted`` Network Object with a Character Controller.
Its owner's script only sets ``character_velocity``: the engine sends that
to the server, which does the walking (so nobody walks through the pillar
or faster than the Network Object's Max Speed), and walks it here at once
too, correcting course if the server ends up somewhere else.

Shots go to the server as a message, which checks them (``game.py``).

For tests and demos: ``ARENA_WALK_TO="x,z"`` walks there by itself, and
``ARENA_AUTOFIRE=<seconds>`` shoots at the drone that often.
"""

import os

AIM_HEIGHT = 0.5  # the gun is half a metre above the avatar's middle


def update(entity, ctx):
    if not entity.net.mine:
        return
    speed = float(entity.attributes.get("speed", 4.0))
    x, y, z = entity.transform.position
    vx = vz = 0.0
    goal = os.environ.get("ARENA_WALK_TO")
    if goal:
        gx, gz = (float(v) for v in goal.split(","))
        dx, dz = gx - x, gz - z
        dist = (dx * dx + dz * dz) ** 0.5
        if dist > 0.05:
            go = min(speed, dist / max(ctx.time.delta, 1e-3))
            vx, vz = dx / dist * go, dz / dist * go
    else:
        dx = ctx.input.axis("a", "d") + ctx.input.axis("left", "right")
        dz = ctx.input.axis("w", "s") + ctx.input.axis("up", "down")
        length = (dx * dx + dz * dz) ** 0.5
        if length > 1e-3:
            vx, vz = dx / length * speed, dz / length * speed
    entity.character_velocity = (vx, -2.0, vz)

    every = float(os.environ.get("ARENA_AUTOFIRE") or 0.0)
    st = entity.state
    st["cooldown"] = st.get("cooldown", 0.0) - ctx.time.delta
    fire = ctx.input.just_pressed("space")
    if every > 0 and st["cooldown"] <= 0:
        fire = True
        st["cooldown"] = every
    if fire:
        shoot(entity, ctx)


def shoot(entity, ctx):
    """Aims at the drone where it is on this screen and asks the server."""
    drone = ctx.scene.find("Drone")
    if drone is None:
        return
    x, y, z = entity.transform.position
    eye = (x, y + AIM_HEIGHT, z)
    tx, ty, tz = drone.transform.position
    direction = (tx - eye[0], ty - eye[1], tz - eye[2])
    ctx.net.send("shot", {"from": eye, "dir": direction}, to="server")
    if ctx.net.offline:
        # Alone, there's no server to ask: score it here.
        hit = ctx.physics.raycast(eye, direction, 60.0, ignore=entity)
        entity.attributes["shots"] = int(entity.attributes.get("shots", 0)) + 1
        if hit is not None and hit.entity.name == "Drone":
            entity.attributes["score"] = int(entity.attributes.get("score", 0)) + 1
