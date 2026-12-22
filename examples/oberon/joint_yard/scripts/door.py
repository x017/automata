"""Swings the door open and shut with its hinge motor.

The door's Joint has a motor that pulls to a target angle; this script just
moves the target. Every three seconds (or when you press E) it flips
between open and shut, and the motor swings the door there.

The flip loop is an ``async`` hook: it reads top to bottom, waiting with
``ctx.wait`` instead of counting seconds in state.
"""

OPEN = 1.4  # radians, about 80°
EVERY = 3.0  # seconds
FIRST = 1.0  # the first swing comes sooner


def update(entity, ctx):
    entity.attributes["angle"] = round(entity.joint.angle, 3)


async def start(entity, ctx):
    entity.state["open"] = False
    delay = FIRST
    while True:
        # Hold for `delay` seconds — or let go the moment E is pressed.
        await ctx.wait(delay, until=lambda: ctx.input.just_pressed("e"))
        delay = EVERY
        entity.state["open"] = not entity.state["open"]
        entity.joint.motor_target = OPEN if entity.state["open"] else 0.0
