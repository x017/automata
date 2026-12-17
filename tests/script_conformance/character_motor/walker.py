"""walker: walks right on its Character Motor, sped up, then jumps."""

import math


def update(entity, ctx):
    a = entity.attributes
    m = entity.motor
    if ctx.time.frame == 1:
        a["speed_before"] = m.speed
        m.move(1.0, 0.0)
        m.speed = 6.0
        m.air_control = 5.0  # clamped to 0..1, read back before it's sent
        a["speed_after"] = m.speed
        a["store_speed"] = ctx.get("Walker:motor:speed")
        a["air_control"] = m.air_control
        a["moving_x"], a["moving_z"] = m.moving
    if ctx.time.frame == 40:
        a["grounded"] = m.grounded
        a["at_speed"] = abs(m.velocity[0] - 6.0) < 0.01
        a["went_right"] = entity.transform.position[0] > 2.0
        yaw = entity.transform.rotation_euler[1]
        a["faces_right"] = abs(yaw + math.pi / 2) < 0.05
        m.jump()
    if ctx.time.frame == 45:
        a["in_the_air"] = not m.grounded
        a["rising"] = m.velocity[1] > 0.0
        a["jump_speed"] = m.jump_speed
