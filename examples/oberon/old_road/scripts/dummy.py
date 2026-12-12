"""dummy: a training dummy that reels when struck and falls when beaten.

Attributes (Inspector): ``health`` (Int, 3 to start) and ``group`` (Text:
which set of dummies it belongs to, "yard" or "clearing").

It doesn't know about fists or stones. ``wayfarer.py`` lowers ``health``
when a blow lands; this script notices the drop and reacts: a flinch
(``Hit_Chest`` or ``Hit_Head``) while it has some left, and at 0 it falls
(``Death01``) and says so on the ``dummy:down`` channel. Lying down its
collider is switched off (``entity.solid = False``), so the Wayfarer can
step over it and her shots fly on. After ``REST`` seconds it gets back up
with its health restored.

Dummies live in world cells, so the streamer remembers what happened to
them: knock one down, walk on until its cell unloads, come back, and it's
still down (``health`` is 0 when it loads, and ``start`` lays it straight
back on the ground).
"""

REST = 20.0  # seconds down before it gets back up
IDLE_SPEED = 0.6


def start(entity, ctx):
    s = entity.state
    s["health"] = entity.attributes.get("health", 3)
    s["full"] = 3
    s["down_for"] = 0.0
    s["flinch"] = 0
    if s["health"] <= 0:
        # It was beaten before its cell unloaded: lie straight down.
        entity.animation.play("Death01", loop=False)
        entity.animation.time = 10.0  # past its end: already on the ground
        entity.solid = False


def update(entity, ctx):
    s = entity.state
    health = entity.attributes.get("health", 0)
    anim = entity.animation
    if health < s["health"]:
        if health <= 0:
            anim.play("Death01", loop=False, fade=0.05, speed=1.0, restart=True)
            s["down_for"] = 0.0
            entity.solid = False
            ctx.publish("dummy:down", {"name": entity.name,
                                       "group": entity.attributes.get("group", "")})
        else:
            s["flinch"] += 1
            clip = "Hit_Chest" if s["flinch"] % 2 else "Hit_Head"
            anim.play(clip, loop=False, fade=0.04, speed=1.0, restart=True)
    s["health"] = health

    if health <= 0:
        s["down_for"] += ctx.time.delta
        if s["down_for"] >= REST:
            entity.attributes["health"] = s["full"]
            s["health"] = s["full"]
            entity.solid = True
            anim.play("Idle_Loop", fade=0.8, speed=IDLE_SPEED)
        return
    if not anim.playing or anim.clip == "Idle_Loop":
        anim.play("Idle_Loop", fade=0.25, speed=IDLE_SPEED)
