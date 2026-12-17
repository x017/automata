"""runner: runs left side-on on a platformer Character Motor."""


def update(entity, ctx):
    a = entity.attributes
    m = entity.motor
    if ctx.time.frame == 1:
        a["speed"] = m.speed
        a["turn_speed"] = m.turn_speed
        m.move(-1.0)
    if ctx.time.frame == 40:
        a["grounded"] = m.grounded
        a["at_speed"] = abs(m.velocity[0] + 6.0) < 0.01
        a["went_left"] = entity.transform.position[0] < -2.0
        a["flat"] = entity.transform.position[2] == 0.0 and m.velocity[2] == 0.0
        a["upright"] = entity.transform.rotation_euler == (0.0, 0.0, 0.0)
