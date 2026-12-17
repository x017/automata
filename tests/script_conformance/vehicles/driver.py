"""driver: takes the Kart from the default controls and drives it."""


def update(entity, ctx):
    a = entity.attributes
    v = entity.vehicle
    if ctx.time.frame == 1:
        a["controls_before"] = v.controls
        a["wheels"] = len(v.wheels)
        v.throttle = 1.0
        a["controls_after"] = v.controls  # setting an input took it over
    if ctx.time.frame == 2:
        v.steer = 0.25
        v.brake = 3.0  # clamped to 0..1, read back before it's sent
        a["brake_back"] = v.brake
        v.brake = 0.0
    if ctx.time.frame == 40:
        a["throttle"] = v.throttle
        a["steer"] = v.steer
        a["brake"] = v.brake
        a["controls"] = v.controls
        a["moving"] = v.speed > 1.0
        a["grounded"] = v.grounded
        a["all_wheels_down"] = all(w.grounded for w in v.wheels)
        a["front_turned_right"] = v.wheels[0].steer > 0.0 and v.wheels[2].steer == 0.0
        a["steering_right"] = v.steering > 0.0
        a["went_forward"] = entity.transform.position[2] < -0.5
