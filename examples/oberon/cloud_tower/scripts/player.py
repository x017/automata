"""player: runs and jumps up the tower; Down drops through a platform.

A/D or the arrow keys run; Space (or W / up) jumps, higher while held.
Planks and clouds are one-way: you jump up through them from below and
land on top. Standing on one, press S or the down arrow to drop through
it (``entity.drop_through()``). Solid ground stays solid.
"""

from __future__ import annotations

from typing import TYPE_CHECKING

if TYPE_CHECKING:  # types for your editor; nothing is imported when it runs
    from automata.script_api import Context, Entity

SPEED = 6.5  # cells per second
ACCEL = 60.0
JUMP = 13.5  # take-off speed: about 3 cells high
GRAVITY = 28.0
FALL_MAX = 18.0
CUT = 0.45  # letting go of jump early keeps this much of the upward speed
COYOTE = 0.1  # seconds after leaving a ledge a jump still counts
BUFFER = 0.12  # seconds before landing a jump press is remembered
DROP_SECONDS = 0.25  # long enough to fall clear of a plank or cloud


def jump_held(keys) -> bool:
    return keys.pressed("space") or keys.pressed("w") or keys.pressed("arrow_up")


def jump_pressed(keys) -> bool:
    return keys.just_pressed("space") or keys.just_pressed("w") or keys.just_pressed("arrow_up")


def down_pressed(keys) -> bool:
    return keys.just_pressed("s") or keys.just_pressed("arrow_down")


def start(entity: Entity, ctx: Context) -> None:
    s = entity.state
    s["vx"] = s["vy"] = 0.0
    s["since_ground"] = 0.0
    s["since_press"] = 99.0
    s["jumped"] = False
    s["best"] = entity.transform.position[1]
    entity.attributes["drops"] = 0


def approach(v: float, target: float, step: float) -> float:
    if v < target:
        return min(v + step, target)
    return max(v - step, target)


def update(entity: Entity, ctx: Context) -> None:
    s = entity.state
    keys = ctx.input
    dt = ctx.time.delta

    x_in = keys.axis("a", "d") + keys.axis("arrow_left", "arrow_right")
    x_in = max(-1.0, min(1.0, x_in))
    target = x_in * SPEED
    turning = s["vx"] * target < 0
    s["vx"] = approach(s["vx"], target, ACCEL * dt * (2.0 if turning else 1.0))

    grounded = entity.grounded
    if grounded and down_pressed(keys):
        entity.drop_through(DROP_SECONDS)
        entity.attributes["drops"] = int(entity.attributes.get("drops", 0)) + 1
        grounded = False
        s["since_ground"] = COYOTE + 1.0  # no coyote jump off a drop
        s["vy"] = -2.0

    s["since_ground"] = 0.0 if grounded else s["since_ground"] + dt
    s["since_press"] = 0.0 if jump_pressed(keys) else s["since_press"] + dt
    vy = s["vy"]
    if s["since_press"] <= BUFFER and s["since_ground"] <= COYOTE and vy <= 0.0:
        vy = JUMP
        s["since_press"] = s["since_ground"] = 99.0
        s["jumped"] = True
    elif grounded and vy <= 0.0:
        vy = -2.0  # keep in touch with the ground
        s["jumped"] = False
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
        elif abs(s["vx"]) > 0.5:
            sprite.play("run")
        else:
            sprite.play("idle")

    y = entity.transform.position[1]
    if grounded:
        s["best"] = max(s["best"], y)
    hud = ctx.hud
    hud.text(f"Height {y - 1.5:4.1f}   best {s['best'] - 1.5:4.1f}", 24, 30, size=24, shadow=True)
    hud.text("Down: drop through a plank or cloud", 24, 60, size=18, shadow=True)
