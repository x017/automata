"""camera: the third-person orbit that follows Echo.

Mouse orbits (captured until Esc pauses); Z / C turn it too, so the
camera can be moved without a mouse (E is the pod's, and the arrow keys
move Echo). The camera keeps itself out of walls with a ray cast that only
looks at the level (a machine walking behind Echo doesn't shove it in),
shakes with Echo's hits, and widens a touch while it shakes.
"""

import math

DISTANCE = 7.5
HEIGHT = 2.4
SENSITIVITY = 1.0 / 650.0
PITCH_MIN = -0.45
PITCH_MAX = 0.95
TURN = 1.6  # radians per second on keys
SMOOTH = 10.0


def lerp(a, b, t):
    return tuple(x + (y - x) * t for x, y in zip(a, b))


def normalized(v):
    length = math.sqrt(sum(c * c for c in v)) or 1.0
    return tuple(c / length for c in v)


def start(entity, ctx):
    s = entity.state
    s["yaw"] = 0.0
    s["pitch"] = 0.22
    s["pos"] = None
    s["target"] = None
    ctx.input.lock_mouse()


def update(entity, ctx):
    s = entity.state
    dt = ctx.time.delta
    inp = ctx.input
    player = ctx.scene.find("Player")
    cam = entity.camera
    if player is None or cam is None:
        return

    dx, dy = inp.mouse_delta
    s["yaw"] -= dx * SENSITIVITY
    s["pitch"] = max(PITCH_MIN, min(PITCH_MAX, s["pitch"] + dy * SENSITIVITY))
    s["yaw"] += inp.axis("z", "c") * TURN * dt

    px, py, pz = player.transform.position
    target = (px, py + 1.4, pz)
    if s["target"] is None:
        s["target"] = target
    s["target"] = lerp(s["target"], target, 1.0 - math.exp(-14.0 * dt))
    tx, ty, tz = s["target"]

    pitch = s["pitch"]
    horiz = DISTANCE * math.cos(pitch)
    height = HEIGHT + DISTANCE * math.sin(pitch) * 0.85
    desired = (px + math.sin(s["yaw"]) * horiz, py + height,
               pz + math.cos(s["yaw"]) * horiz)

    # Keep the camera out of walls.
    direction = normalized((desired[0] - tx, desired[1] - ty, desired[2] - tz))
    length = math.dist(desired, (tx, ty, tz))
    hit = ctx.physics.raycast((tx, ty, tz), direction, length, ignore=player,
                              layers=["Default"])
    if hit is not None:
        point = hit.point
        desired = (point[0] - direction[0] * 0.35,
                   point[1] - direction[1] * 0.35,
                   point[2] - direction[2] * 0.35)

    if s["pos"] is None:
        s["pos"] = desired
    s["pos"] = lerp(s["pos"], desired, 1.0 - math.exp(-SMOOTH * dt))

    # Shake with combat, read off Echo's script state (same frame).
    shake = float(player.state.get("shake", 0.0))
    t = ctx.time.elapsed
    sx = math.sin(t * 91.0) * shake * 0.12
    sy = math.cos(t * 77.0) * shake * 0.10
    cam.position = (s["pos"][0] + sx, s["pos"][1] + sy, s["pos"][2])
    cam.target = s["target"]
    cam.fov = 62.0 + min(1.0, shake) * 2.0
