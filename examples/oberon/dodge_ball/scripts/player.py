"""player: walks and jumps (WASD or arrows, Space).

Oberon calls `start` once and `update` every frame for each entity this
script is attached to; `oberon run` and exported games do the same. Type
`ctx.` or `entity.` for everything you can use, with docs.

The player's Character Motor does the walking and jumping: select the
Player and its settings are in the Inspector (speed, acceleration, air
control, turn speed, jump speed, gravity, coyote time, jump buffer). Try
changing them. This script only says where to go, and moves the camera.
"""

from __future__ import annotations

import math
from typing import TYPE_CHECKING

if TYPE_CHECKING:  # types for your editor; nothing is imported when it runs
    from automata.script_api import Camera, Context, Entity

CAMERA_OFFSET = (0.0, 11.0, 9.0)  # where it sits, from the player: high, to see the arena
CAMERA_SMOOTH = 6.0  # how quickly it catches up (0: stuck to the player)
CAMERA_AIM_SMOOTH = 10.0  # how quickly it turns to look (0: always on it)
CAMERA_LOOK_AHEAD = 0.25  # seconds of walking it looks ahead of the player


def start(entity: Entity, ctx: Context) -> None:
    entity.state["camera_placed"] = False
    print(f"{entity.name} ready")


def update(entity: Entity, ctx: Context) -> None:
    keys = ctx.input
    x = keys.axis("a", "d") + keys.axis("arrow_left", "arrow_right")
    z = keys.axis("w", "s") + keys.axis("arrow_up", "arrow_down")
    motor = entity.motor
    if motor is not None:
        motor.move(x, z)  # forward is -z
        if keys.just_pressed("space"):
            motor.jump()

    camera = ctx.camera
    if camera is not None:
        follow(camera, entity, ctx.time.delta)


def follow(camera: Camera, entity: Entity, dt: float) -> None:
    """Trails the player and looks a little ahead of where it walks."""
    p = entity.transform.position
    motor = entity.motor
    v = motor.velocity if motor is not None else (0.0, 0.0, 0.0)
    goal = (p[0] + CAMERA_OFFSET[0], p[1] + CAMERA_OFFSET[1], p[2] + CAMERA_OFFSET[2])
    look = (p[0] + v[0] * CAMERA_LOOK_AHEAD, p[1] + 0.6, p[2] + v[2] * CAMERA_LOOK_AHEAD)
    if not entity.state["camera_placed"]:  # the first frame starts in place
        entity.state["camera_placed"] = True
        camera.position = goal
        camera.look_at(look)
        return
    k = 1.0 - math.exp(-CAMERA_SMOOTH * dt) if CAMERA_SMOOTH > 0.0 else 1.0
    c = camera.position
    camera.position = (c[0] + (goal[0] - c[0]) * k, c[1] + (goal[1] - c[1]) * k,
                       c[2] + (goal[2] - c[2]) * k)
    camera.look_at(look, smooth=CAMERA_AIM_SMOOTH)
