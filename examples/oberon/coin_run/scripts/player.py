"""player: camera-relative walking, sprinting and jumping.

The Player's Character Motor does the moving: it speeds up and slows down
instead of starting and stopping dead, turns to face where it walks, keeps
a little steering in the air, still jumps just after running off a ledge
(coyote time) and remembers a jump pressed just before landing (jump
buffer). Its settings are in the Inspector. This script only says where to
go, from the keys and the camera.

The controls are actions (``ctx.settings.bind``), so a settings screen can
rebind them with ``ctx.settings.rebind("jump", "k")`` and the change is
remembered.
"""

import math

SPEED = 5.0  # walking speed (m/s); the motor's own speed is set from it
SPRINT = 1.6  # how much faster it runs with Shift held


def start(entity, ctx):
    controls = ctx.settings
    controls.bind("forward", "w", "arrow_up")
    controls.bind("back", "s", "arrow_down")
    controls.bind("left", "a", "arrow_left")
    controls.bind("right", "d", "arrow_right")
    controls.bind("jump", "space")
    controls.bind("sprint", "shift")


def update(entity, ctx):
    keys = ctx.input
    forward = keys.axis("back", "forward")
    right = keys.axis("left", "right")

    # Walk relative to where the camera looks (flattened onto the ground).
    fx, fz = 0.0, -1.0
    cam = ctx.camera
    if cam is not None:
        (ex, _, ez), (tx, _, tz) = cam.position, cam.target
        length = math.hypot(tx - ex, tz - ez)
        if length > 1e-4:
            fx, fz = (tx - ex) / length, (tz - ez) / length
    rx, rz = -fz, fx
    # The motor shortens diagonals to 1, so they're no faster.
    entity.motor.move(fx * forward + rx * right, fz * forward + rz * right)
    entity.motor.speed = SPEED * (SPRINT if keys.pressed("sprint") else 1.0)
    if keys.just_pressed("jump"):
        entity.motor.jump()
