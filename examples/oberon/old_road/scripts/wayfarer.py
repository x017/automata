"""wayfarer: you. Walk the old road, spar with the training dummies.

Keys (a gamepad's buttons and D-pad work too): W A S D walk where the camera looks, Shift
sprints, Ctrl walks slowly, Space jumps. The left mouse button (J) punches;
press it again during the jab for a cross. The right mouse button (K)
throws a stone, F (L) fires a bolt. With a target locked on (Tab, in
``camera.py``) she turns to it before she strikes, stones are lobbed to
land on it and bolts home in on it.

Everything here is built from the engine's general pieces; the rules are
this script's own:

* **Moving**: a Character Controller (``entity.character_velocity``) on the
  streamed terrain, with the engine's foot IK planting her feet on slopes.
  She waits for ``ctx.world.ready`` (the cells round her are in) before she
  takes a step, so she never falls through ground that isn't there yet.
* **Punches**: the Left Fist and Right Fist hit volumes ride her hands and
  switch on and off with the clips' animation events (see
  ``models/mannequin.glb.import.ron``). ``ctx.input.buffered`` keeps a
  second press made early in the jab and spends it on the cross.
* **Throwing**: ``ctx.projectiles.fire`` sends a stone or a bolt (prefabs in
  ``prefabs/``) on the ``release`` event of the throw.
* **Hits**: fists and shots both come to ``on_hit``. Anything with a
  ``health`` attribute loses some (``DAMAGE``); every blow that lands
  freezes time for a few hundredths of a second (``ctx.time.freeze``), a
  "hit stop" that makes it feel solid. ``dummy.py`` does the rest.
"""

import math

JOG = 3.8
SPRINT = 6.4
WALK = 1.6
ACCEL = 12.0  # how quickly she gets up to speed
TURN = 12.0  # how quickly she turns to face where she's going
GRAVITY = 20.0
JUMP = 6.2
FALL_LIMIT = -30.0

# Seconds each move takes, and when a queued cross may start.
JAB_TIME = 0.55
CROSS_TIME = 0.72
THROW_TIME = 0.45
CHAIN_FROM = 0.3  # into the jab
QUEUE = 0.35  # a press this early still counts

REACH = 0.85  # how near a target has to be for a punch to land
LUNGE_RANGE = 3.2  # a locked-on target nearer than this is stepped in to
LUNGE_TIME = 0.15  # seconds the step in takes, at the start of the punch

DAMAGE = {"jab": 1, "cross": 2, "stone": 1, "bolt": 1}
HIT_STOP = {"jab": 0.05, "cross": 0.09, "stone": 0.04, "bolt": 0.04}

THROW_SPEED = 13.0  # m/s along the ground, for a lobbed stone
HAND = (0.0, 1.45, 0.45)  # where shots leave, in her own space (+Z ahead)


def start(entity, ctx):
    s = entity.state
    s["yaw"] = entity.transform.rotation_euler[1]
    s["vel"] = (0.0, 0.0)
    s["vy"] = 0.0
    s["air"] = 0.0
    s["ready"] = False
    s["action"] = None
    s["action_time"] = 0.0
    s["shot"] = "stone"
    s["landing"] = 0.0
    s["spawn"] = entity.transform.position
    keys = ctx.settings
    keys.bind("punch", "mouse_left", "j", "pad_west")
    keys.bind("throw", "mouse_right", "k", "pad_north")
    keys.bind("bolt", "f", "l", "pad_rb")
    keys.bind("jump", "space", "pad_south")
    keys.bind("sprint", "shift", "pad_l3")
    keys.bind("walk", "ctrl")
    ctx.input.lock_mouse()


# ----- helpers -------------------------------------------------------------------


def turn_towards(yaw, goal, rate, dt):
    """Turns ``yaw`` towards ``goal`` the short way round (radians)."""
    diff = (goal - yaw + math.pi) % (2 * math.pi) - math.pi
    return yaw + diff * min(1.0, rate * dt)


def camera_axes(ctx):
    """Forward and right along the ground, from where the camera looks."""
    fx, fz = 0.0, -1.0
    cam = ctx.camera
    if cam is not None:
        (ex, _, ez), (tx, _, tz) = cam.position, cam.target
        length = math.hypot(tx - ex, tz - ez)
        if length > 1e-4:
            fx, fz = (tx - ex) / length, (tz - ez) / length
    return (fx, fz), (-fz, fx)


def target_of(ctx):
    """The entity the camera has locked on to, or None."""
    camera = ctx.scene.find("Camera")
    name = camera.attributes.get("target", "") if camera is not None else ""
    return ctx.scene.find(name) if name else None


def lunge_towards(entity, target):
    """The velocity of a step in that brings ``target`` into reach over
    ``LUNGE_TIME``, or None when it's in reach already or too far."""
    if target is None:
        return None
    (x, _, z), (tx, _, tz) = entity.transform.position, target.transform.position
    dx, dz = tx - x, tz - z
    gap = math.hypot(dx, dz)
    if not REACH < gap < LUNGE_RANGE:
        return None
    speed = (gap - REACH) / LUNGE_TIME
    return (dx / gap * speed, dz / gap * speed)


def chest(entity):
    x, y, z = entity.transform.position
    return (x, y + 1.2, z)


def lob(origin, goal, speed=THROW_SPEED, gravity=9.81):
    """The velocity that throws from ``origin`` to land on ``goal``, moving
    ``speed`` m/s along the ground (the stone falls at the scene's
    ``gravity``)."""
    dx, dy, dz = (g - o for g, o in zip(goal, origin))
    ground = math.hypot(dx, dz)
    t = max(ground / speed, 0.2)
    return (dx / t, (dy + 0.5 * gravity * t * t) / t, dz / t)


def clip_for(speed):
    if speed > (JOG + SPRINT) / 2:
        return "Sprint_Loop"
    if speed > (WALK + JOG) / 2:
        return "Jog_Fwd_Loop"
    if speed > 0.15:
        return "Walk_Loop"
    return "Idle_Loop"


# ----- every frame ---------------------------------------------------------------


def update(entity, ctx):
    s = entity.state
    inp = ctx.input
    dt = ctx.time.delta
    if inp.just_pressed("escape"):
        inp.lock_mouse(False)
    elif not inp.mouse_locked and inp.mouse_just_pressed("left"):
        inp.lock_mouse()
        return  # that click was to take the mouse back, not a punch

    # Wait for the ground: until the cells round her are in, stand still.
    if not s["ready"]:
        s["ready"] = ctx.world.ready or ctx.scene.find("World") is None
        entity.character_velocity = (0.0, 0.0, 0.0)
        return

    target = target_of(ctx)
    act(entity, ctx, target)
    move(entity, ctx, target)
    animate(entity, ctx)

    x, y, z = entity.transform.position
    if y < FALL_LIMIT:
        entity.transform.position = s["spawn"]
        s["vy"] = 0.0
        s["ready"] = False  # and wait for the ground there to load


def act(entity, ctx, target):
    """Starts punches and throws, and runs the one under way."""
    s = entity.state
    inp = ctx.input
    action = s["action"]
    if action is not None:
        s["action_time"] += ctx.time.delta
        t = s["action_time"]
        if action == "jab" and t >= CHAIN_FROM and inp.buffered("punch", QUEUE):
            begin(entity, ctx, "cross", target)
        elif t >= {"jab": JAB_TIME, "cross": CROSS_TIME, "throw": THROW_TIME}[action]:
            s["action"] = None
        return
    if inp.buffered("punch", 0.1):
        begin(entity, ctx, "jab", target)
    elif inp.just_pressed("throw"):
        s["shot"] = "stone"
        begin(entity, ctx, "throw", target)
    elif inp.just_pressed("bolt"):
        s["shot"] = "bolt"
        begin(entity, ctx, "throw", target)


def begin(entity, ctx, action, target):
    """Starts a move: faces the target (if any) and plays its clip."""
    s = entity.state
    s["action"] = action
    s["action_time"] = 0.0
    if target is not None:
        (x, _, z), (tx, _, tz) = entity.transform.position, target.transform.position
        s["yaw"] = math.atan2(tx - x, tz - z)
        entity.transform.rotation_euler = (0.0, s["yaw"], 0.0)
    clip = {"jab": "Punch_Jab", "cross": "Punch_Cross", "throw": "Spell_Simple_Shoot"}[action]
    entity.animation.play(clip, loop=False, fade=0.08, restart=True)


def move(entity, ctx, target):
    """Walking, running, jumping and falling, through the controller."""
    s = entity.state
    inp = ctx.input
    dt = ctx.time.delta
    (fx, fz), (rx, rz) = camera_axes(ctx)
    ahead = inp.axis("s", "w") + inp.axis("arrow_down", "arrow_up") + inp.axis("pad_down", "pad_up")
    side = (inp.axis("a", "d") + inp.axis("arrow_left", "arrow_right")
            + inp.axis("pad_left", "pad_right"))
    gx, gz = fx * ahead + rx * side, fz * ahead + rz * side
    length = math.hypot(gx, gz)
    if length > 1.0:
        gx, gz = gx / length, gz / length
    pace = SPRINT if inp.pressed("sprint") else WALK if inp.pressed("walk") else JOG
    if s["action"] is not None:
        pace = 0.0  # planted while she strikes
    vx, vz = s["vel"]
    k = min(1.0, ACCEL * dt)
    vx += (gx * pace - vx) * k
    vz += (gz * pace - vz) * k
    lunge = lunge_towards(entity, target) if s["action"] in ("jab", "cross") else None
    if lunge is not None and s["action_time"] < LUNGE_TIME:
        vx, vz = lunge  # a step in, to bring the target into reach
    s["vel"] = (vx, vz)
    if s["action"] is None and length > 0.1:
        s["yaw"] = turn_towards(s["yaw"], math.atan2(gx, gz), TURN, dt)
        entity.transform.rotation_euler = (0.0, s["yaw"], 0.0)

    grounded = ctx.physics.grounded(entity)
    vy = s["vy"]
    if grounded and vy <= 0.0:
        if s["air"] > 0.45:
            s["landing"] = 0.3
        s["air"] = 0.0
        vy = 0.0  # snap_to_ground keeps her on the ground going downhill
        if s["action"] is None and inp.buffered("jump", 0.15):
            vy = JUMP
    else:
        s["air"] += dt
        vy -= GRAVITY * dt
    s["vy"] = vy
    s["landing"] = max(0.0, s["landing"] - dt)
    entity.character_velocity = (vx, vy, vz)


def animate(entity, ctx):
    """Picks the clip for what she's doing (moves play their own)."""
    s = entity.state
    if s["action"] is not None:
        return
    anim = entity.animation
    if s["air"] > 0.15:
        anim.play("Jump_Loop", fade=0.15)
    elif s["landing"] > 0.0:
        anim.play("Jump_Land", loop=False, fade=0.08)
    else:
        anim.play(clip_for(math.hypot(*s["vel"])), fade=0.2)


# ----- events --------------------------------------------------------------------


def on_animation_event(entity, ctx, name):
    if name != "release":
        return
    s = entity.state
    yaw = s["yaw"]
    x, y, z = entity.transform.position
    hx, hy, hz = HAND
    origin = (x + hx * math.cos(yaw) + hz * math.sin(yaw), y + hy,
              z - hx * math.sin(yaw) + hz * math.cos(yaw))
    target = target_of(ctx)
    ahead = (math.sin(yaw), 0.0, math.cos(yaw))
    if s["shot"] == "stone":
        if target is not None:
            velocity = lob(origin, chest(target))
        else:
            velocity = (ahead[0] * THROW_SPEED, 4.0, ahead[2] * THROW_SPEED)
        ctx.projectiles.fire("prefabs/stone.prefab", origin, velocity=velocity, owner=entity)
    else:
        aim = ahead
        if target is not None:
            tx, ty, tz = chest(target)
            aim = (tx - origin[0], ty - origin[1], tz - origin[2])
        ctx.projectiles.fire("prefabs/bolt.prefab", origin, direction=aim, owner=entity,
                             target=target)


def on_hit(entity, ctx, hit):
    """A fist or a shot struck something. Only things with ``health`` care."""
    other = hit.other
    if other is None or "health" not in other.attributes:
        return
    if other.attributes["health"] <= 0:
        return  # already down
    other.attributes["health"] = max(0, other.attributes["health"] - DAMAGE.get(hit.volume, 1))
    ctx.time.freeze(HIT_STOP.get(hit.volume, 0.04))
    ctx.publish("dummy:struck", {"name": other.name, "by": hit.volume,
                                 "health": other.attributes["health"]})
