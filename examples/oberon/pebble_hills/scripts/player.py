"""player: runs and jumps over the hills and through the half-pipe.

A/D or the arrow keys run; Space (or W / up) jumps, higher while held. The
hills are a polygon traced from their picture and the half-pipe is a
polyline, so the character controller walks up and down their slopes (up
to 60 degrees) the same as on boxes.

C shows every collider (``ctx.physics.debug``), and a circle swept up from
the player's head (``ctx.physics.cast_circle``) warns of rocks above.
"""

from __future__ import annotations

from typing import TYPE_CHECKING

if TYPE_CHECKING:  # types for your editor; nothing is imported when it runs
    from automata.script_api import Context, Entity

SPEED = 6.0  # cells per second
ACCEL = 50.0
JUMP = 12.5
GRAVITY = 28.0
FALL_MAX = 18.0
CUT = 0.45  # letting go of jump early keeps this much of the upward speed
COYOTE = 0.1  # seconds after leaving the ground a jump still counts
ROCKS = ("Boulder", "Crescent", "Pebble")


def jump_held(keys) -> bool:
    return keys.pressed("space") or keys.pressed("w") or keys.pressed("arrow_up")


def jump_pressed(keys) -> bool:
    return keys.just_pressed("space") or keys.just_pressed("w") or keys.just_pressed("arrow_up")


def start(entity: Entity, ctx: Context) -> None:
    entity.state.update(vx=0.0, vy=0.0, since_ground=0.0, jumped=False)


def approach(v: float, target: float, step: float) -> float:
    return min(v + step, target) if v < target else max(v - step, target)


def update(entity: Entity, ctx: Context) -> None:
    s = entity.state
    keys = ctx.input
    dt = ctx.time.delta

    x_in = max(-1.0, min(1.0, keys.axis("a", "d") + keys.axis("arrow_left", "arrow_right")))
    s["vx"] = approach(s["vx"], x_in * SPEED, ACCEL * dt)

    grounded = entity.grounded
    s["since_ground"] = 0.0 if grounded else s["since_ground"] + dt
    vy = s["vy"]
    if jump_pressed(keys) and s["since_ground"] <= COYOTE and vy <= 0.0:
        vy, s["since_ground"], s["jumped"] = JUMP, 99.0, True
    elif grounded and vy <= 0.0:
        vy, s["jumped"] = -0.5, False  # a light touch: snap_to_ground follows downhill
    else:
        if vy > 0.0 and s["jumped"] and not jump_held(keys):
            vy *= CUT ** (dt * 60.0) if vy > JUMP * 0.3 else 1.0
        vy = max(vy - GRAVITY * dt, -FALL_MAX)
    s["vy"] = vy
    entity.character_velocity = (s["vx"], vy, 0.0)

    sprite = entity.sprite
    if sprite is not None:
        if abs(x_in) > 0.01:
            sprite.flip_x = x_in < 0
        if not grounded and s["since_ground"] > COYOTE:
            sprite.play("jump" if vy > 0 else "fall")
        else:
            sprite.play("run" if abs(s["vx"]) > 0.5 else "idle")

    # Show Colliders: outlines coloured by layer and body type.
    if keys.just_pressed("c"):
        ctx.physics.debug = not ctx.physics.debug
    # A circle as wide as the player, swept 16 cells up from its head.
    x, y, _ = entity.transform.position
    above = ctx.physics.cast_circle((x, y + 0.5), 0.3, (0, 1), 16.0, ignore=entity)
    rock = above is not None and above.entity is not None and above.entity.name.split()[0] in ROCKS
    entity.attributes["rock_above"] = rock
    if rock:
        ctx.hud.text("Look out above!", 640, 90, size=28, color=(1.0, 0.8, 0.3, 1.0),
                     align="center", shadow=True)
    ctx.hud.text("A/D run, Space jump, C show colliders", 24, 30, size=20, shadow=True)
