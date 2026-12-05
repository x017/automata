"""wanderer: you. W A S D (or the arrows) walk, hold Shift to jog.

Nothing here asks whether the intro is playing. The Director's Cutscene
Player has Hold Input on, so while it plays ``ctx.input`` reads nothing
and she stands still; the moment it ends (or is skipped) the keys come
back and she walks. That's the whole hand-over.

She walks relative to where the camera looks, turns to face where she's
going, and picks Idle, Walk or Jog for her speed. There is no physics
here: ``walkable`` keeps her on the paving, and through the gateway only
once the Gate has risen.
"""

import math

WALK = 1.5
JOG = 3.6
TURN = 10.0  # how fast she turns to face where she's going

COURT = (-7.5, 7.5, -7.6, 9.5)  # x min, x max, z min, z max
YARD = (-6.0, 6.0, -20.0, -8.4)  # beyond the gate
GAP = 0.9  # half the gateway's width, less her shoulders
GATE_OPEN_Y = 3.0  # the Gate's height once it has risen


def inside(area, x, z):
    x0, x1, z0, z1 = area
    return x0 <= x <= x1 and z0 <= z <= z1


def walkable(x, z, gate_open):
    """Whether she can stand at (x, z)."""
    if inside(COURT, x, z) or inside(YARD, x, z):
        return True
    return gate_open and abs(x) <= GAP and YARD[3] <= z <= COURT[2]


def clip_for(speed):
    """The clip that fits a ground speed in m/s."""
    if speed > (WALK + JOG) / 2:
        return "Jog_Fwd_Loop"
    if speed > 0.1:
        return "Walk_Loop"
    return "Idle_Loop"


def turn_towards(yaw, goal, rate, dt):
    """Turns ``yaw`` towards ``goal`` the short way round (radians)."""
    diff = (goal - yaw + math.pi) % (2 * math.pi) - math.pi
    return yaw + diff * min(1.0, rate * dt)


def start(entity, ctx):
    entity.state["yaw"] = entity.transform.rotation_euler[1]


def update(entity, ctx):
    keys = ctx.input
    dt = ctx.time.delta
    forward = keys.axis("s", "w") or keys.axis("arrow_down", "arrow_up")
    right = keys.axis("a", "d") or keys.axis("arrow_left", "arrow_right")

    # Forward is where the camera looks, flattened onto the ground.
    fx, fz = 0.0, -1.0
    cam = ctx.camera
    if cam is not None:
        (ex, _, ez), (tx, _, tz) = cam.position, cam.target
        length = math.hypot(tx - ex, tz - ez)
        if length > 1e-4:
            fx, fz = (tx - ex) / length, (tz - ez) / length
    dx, dz = fx * forward - fz * right, fz * forward + fx * right
    length = math.hypot(dx, dz)
    if length > 1.0:
        dx, dz = dx / length, dz / length
    pace = JOG if keys.pressed("shift") else WALK
    vx, vz = dx * pace, dz * pace

    speed = 0.0
    if length > 0.1:
        gate = ctx.scene.find("Gate")
        gate_open = gate is not None and gate.transform.position[1] >= GATE_OPEN_Y
        x, y, z = entity.transform.position
        # Slide along walls: try the whole step, then each half of it.
        for nx, nz in ((x + vx * dt, z + vz * dt), (x + vx * dt, z), (x, z + vz * dt)):
            if walkable(nx, nz, gate_open):
                speed = math.hypot(nx - x, nz - z) / dt if dt > 0 else 0.0
                entity.transform.position = (nx, y, nz)
                break
        entity.state["yaw"] = turn_towards(entity.state["yaw"], math.atan2(vx, vz), TURN, dt)
        entity.transform.rotation_euler = (0.0, entity.state["yaw"], 0.0)

    anim = entity.animation
    if anim is not None:
        anim.play(clip_for(speed), fade=0.2)
