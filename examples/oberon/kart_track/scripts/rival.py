"""rival: drives the blue kart round the oval through ``entity.vehicle``.

It steers for the next point of a loop down the middle of the road,
brakes into the bends, and backs out if it gets stuck against a wall.
Setting ``throttle`` / ``steer`` / ``brake`` hands a vehicle to its
script; this one also starts with Default Controls off, so the keys never
drive it.
"""

import math

#: The racing line: the road's middle, round the oval clockwise seen
#: from above (the start straight runs toward +X).
LINE = [
    (-8.0, 11.5), (8.0, 11.5), (15.0, 10.0), (18.5, 5.0), (18.5, -5.0), (15.0, -9.5),
    (8.0, -10.5), (-8.0, -10.5), (-15.0, -9.5), (-18.5, -5.0), (-18.5, 5.0), (-15.0, 10.0),
]
REACH = 5.0  # metres: close enough to a point to aim for the next
STEER = 1.6  # steering per radian off course
CORNER_SPEED = 10.0  # m/s through the bends


def forward(rotation_euler):
    """The way the kart faces (its -Z), on the ground: (x, z)."""
    a, b, _ = rotation_euler
    x, z = -math.sin(b), -math.cos(a) * math.cos(b)
    n = math.hypot(x, z) or 1.0
    return x / n, z / n


def start(entity, ctx):
    entity.state["next"] = 1
    entity.state["stuck"] = 0.0
    entity.state["reverse"] = 0.0
    entity.attributes["laps"] = 0


def update(entity, ctx):
    car = entity.vehicle
    if car is None:
        return
    x, _, z = entity.transform.position
    i = entity.state.get("next", 1)
    tx, tz = LINE[i]
    if math.hypot(tx - x, tz - z) < REACH:
        i = (i + 1) % len(LINE)
        entity.state["next"] = i
        if i == 1:
            entity.attributes["laps"] += 1
        tx, tz = LINE[i]
    fx, fz = forward(entity.transform.rotation_euler)
    dx, dz = tx - x, tz - z
    # Right of facing (fx, fz) is (-fz, fx): positive steer turns right.
    off = math.atan2(dx * -fz + dz * fx, dx * fx + dz * fz)
    steer = max(-1.0, min(1.0, off * STEER))
    s = entity.state
    if s["reverse"] > 0.0:
        # Backing away from a wall: reverse, steering the other way.
        s["reverse"] -= ctx.time.delta
        car.drive(throttle=-1.0, steer=-steer)
        return
    s["stuck"] = s["stuck"] + ctx.time.delta if abs(car.speed) < 0.5 else 0.0
    if s["stuck"] > 1.0:
        s["stuck"] = 0.0
        s["reverse"] = 1.2
    fast = car.speed > CORNER_SPEED
    if abs(off) > 0.35 and fast:
        car.drive(throttle=0.0, steer=steer, brake=0.6)
    else:
        car.drive(throttle=1.0, steer=steer)
    entity.attributes["lap_point"] = i
