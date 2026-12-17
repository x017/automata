"""chase_camera: follows the red kart from behind and above."""

import math

DISTANCE = 6.5
HEIGHT = 2.8
SMOOTH = 4.0


def forward(rotation_euler):
    """The way the kart faces (its -Z), on the ground: (x, z)."""
    a, b, _ = rotation_euler
    x, z = -math.sin(b), -math.cos(a) * math.cos(b)
    n = math.hypot(x, z) or 1.0
    return x / n, z / n


def update(entity, ctx):
    kart = ctx.scene.find("Kart")
    if kart is None:
        return
    fx, fz = forward(kart.transform.rotation_euler)
    entity.camera.follow(kart, offset=(-fx * DISTANCE, HEIGHT, -fz * DISTANCE),
                         smooth=SMOOTH, look_height=0.8)
