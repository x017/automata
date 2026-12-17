"""follow_camera: a third-person camera that trails the Wanderer (Q / E orbit).

It starts exactly where the intro's last shot ends, so when the intro hands
the view back there's no cut. It runs during the intro too (out of sight),
which keeps it settled behind her.
"""

import math

DISTANCE = 4.5
HEIGHT = 1.8
LOOK_HEIGHT = 1.1
SMOOTH = 5.0
TURN = 2.0  # radians per second


def start(entity, ctx):
    entity.state["yaw"] = 0.0


def update(entity, ctx):
    player = ctx.scene.find("Wanderer")
    if player is None:
        return
    yaw = entity.state["yaw"] + ctx.input.axis("q", "e") * TURN * ctx.time.delta
    entity.state["yaw"] = yaw
    cam = entity.camera
    cam.follow(player, offset=(DISTANCE * math.sin(yaw), HEIGHT, DISTANCE * math.cos(yaw)),
               smooth=SMOOTH)
    x, y, z = player.transform.position
    cam.look_at((x, y + LOOK_HEIGHT, z))
