"""enemy: the machine host.

One script, three bodies, chosen by the prefab's ``kind`` attribute:

- ``stubby``: a ground machine that chases and swipes.
- ``gunner``: a floating orb that strafes and fires bursts.
- ``boss``: the Garden Engine: a slow colossus with ring bursts, aimed
  spreads and a ground slam, faster and angrier under half health.

Health is the ``health`` attribute; Echo's blade and pod lower it (and a
cut sets ``knock``, a shove this script plays out), and this script
explodes the machine when it runs out.

Melee is a hit volume on the machine (the stubby's ``swipe`` in front of
it, the Garden Engine's ``slam`` around its feet) switched on for a moment
when the blow lands, so it reaches exactly as far as the volume. Shots are
engine projectiles (``prefabs/enemy_bullet.prefab``, see bullet.py). Hits
on Echo are published on ``echo:hurt``; she decides whether they land.
"""

import math

STUBBY_REACH = 1.5  # how close a stubby comes before it swipes (metres)
FAN_STEP = 0.22  # radians between the Garden Engine's aimed shots


def start(entity, ctx):
    s = entity.state
    s["kind"] = entity.attributes.get("kind", "stubby")
    s["health"] = entity.attributes.get("health", 40)
    s["max_health"] = entity.attributes.get("max_health", s["health"])
    s["stagger"] = 0.0
    s["t"] = ctx.random.uniform(0.0, 6.0)
    s["attack_cd"] = ctx.random.uniform(0.4, 1.4)
    s["windup"] = 0.0
    s["fire_cd"] = ctx.random.uniform(1.2, 2.6)
    s["burst"] = 0
    s["burst_cd"] = 0.0
    s["strafe"] = 1.0 if ctx.random.random() < 0.5 else -1.0
    s["strafe_t"] = ctx.random.uniform(2.0, 5.0)
    s["spawn"] = entity.transform.position
    s["base_y"] = 1.8 if s["kind"] == "gunner" else entity.transform.position[1]
    s["phase"] = 1
    s["anim"] = None
    s["ring_cd"] = 3.0
    s["aim_cd"] = 1.5
    s["slam_cd"] = 4.0
    s["slam"] = 0.0
    s["strike"] = 0.0  # seconds the melee volume stays on
    s["knock"] = (0.0, 0.0)
    s["scale"] = tuple(entity.transform.scale)  # the prefab's size


def update(entity, ctx):
    s = entity.state
    dt = ctx.time.delta
    s["t"] += dt
    health = entity.attributes.get("health", 0)
    if health < s["health"]:
        s["stagger"] = 0.18
        x, y, z = entity.transform.position
        lift = 1.5 if s["kind"] == "boss" else 0.6
        ctx.particles.burst("sparks", (x, y + lift, z), count=10,
                            color=(10.0, 3.0, 1.0, 1.0))
    if health <= 0:
        die(entity, ctx)
        return
    s["health"] = health
    if dt <= 0.0:
        return  # paused, or a hit-stop: hold still
    knocked(entity, s, dt)
    if s["strike"] > 0.0:
        s["strike"] -= dt
        if s["strike"] <= 0.0 and entity.hit_volume is not None:
            entity.hit_volume.active = False

    player = ctx.scene.find("Player")
    if player is None:
        return
    if s["kind"] == "stubby":
        stubby(entity, ctx, player, dt)
    elif s["kind"] == "gunner":
        gunner(entity, ctx, player, dt)
    else:
        boss(entity, ctx, player, dt)


def die(entity, ctx):
    s = entity.state
    x, y, z = entity.transform.position
    if s["kind"] == "boss":
        for _ in range(5):
            ctx.particles.burst(
                "debris",
                (x + ctx.random.uniform(-1.5, 1.5),
                 y + ctx.random.uniform(0.5, 3.0),
                 z + ctx.random.uniform(-1.5, 1.5)),
                count=40)
        ctx.particles.burst("magic", (x, y + 2.0, z), count=60)
        ctx.audio.play("sounds/boss_die.wav", volume=0.8)
    else:
        ctx.particles.burst("debris", (x, y + 0.5, z), count=24)
        ctx.particles.burst("sparks", (x, y + 0.5, z), count=16,
                            color=(10.0, 4.0, 2.0, 1.0))
        ctx.audio.play("sounds/explode.wav", volume=0.5,
                       pitch=ctx.random.uniform(0.85, 1.15))
    entity.despawn()


def knocked(entity, s, dt):
    """Takes up a shove from Echo's blade (the ``knock`` attribute): it
    slides the machine back and dies away over a few tenths of a second."""
    knock = entity.attributes.get("knock")
    if knock is not None and any(knock):
        entity.attributes["knock"] = (0.0, 0.0, 0.0)
        if s["kind"] != "boss":  # the colossus doesn't budge
            s["knock"] = (knock[0], knock[2])
    kx, kz = s["knock"]
    fade = math.exp(-9.0 * dt)
    s["knock"] = (kx * fade, kz * fade)


def strike(entity, s, seconds=0.12):
    """Switches the machine's melee hit volume on for one blow. Each blow is
    a new activation, so it can hit Echo again."""
    if entity.hit_volume is not None:
        entity.hit_volume.restart()
        s["strike"] = seconds


def on_hit(entity, ctx, hit):
    """The machine's melee volume touched Echo (its shots are bullet.py's)."""
    if hit.projectile is not None or hit.other is None:
        return
    if hit.other.name != "Player":
        return
    damage = int(entity.attributes.get("damage", 8))
    ctx.publish("echo:hurt", {"damage": damage, "point": hit.point})
    ctx.particles.burst("sparks", hit.point, count=12)


def pulse(entity, s, amount):
    """Squashes the machine around its prefab size (a wind-up's tell)."""
    sx, sy, sz = s["scale"]
    entity.transform.scale = (sx * amount, sy / amount, sz * amount)


def face(entity, dx, dz):
    # The CC0 models are authored facing +Z; the engine's forward is -Z.
    entity.transform.rotation_euler = (0.0, math.atan2(-dx, -dz) + math.pi, 0.0)


def fall(entity, s, dt, gravity=22.0):
    """Gravity for character-driven machines (once per frame).

    A character controller moves only as its script says, so falling is
    the script's job too. It uses only what every runner has
    (`entity.grounded`, `entity.character_velocity`).
    """
    vy = s.get("vy", 0.0)
    if entity.grounded and vy <= 0.0:
        vy = -2.0  # keeps the controller pressed onto the ground
    else:
        vy -= gravity * dt
    s["vy"] = vy
    return vy


def animate(entity, clip, loop=True, fade=0.1, restart=False):
    """Plays a clip if it's a new one (or `restart`), so loops don't reset."""
    anim = entity.animation
    if anim is None:
        return
    s = entity.state
    if clip != s.get("anim") or restart:
        s["anim"] = clip
        anim.play(clip, loop=loop, fade=fade, restart=restart)


def stubby(entity, ctx, player, dt):
    s = entity.state
    pos = entity.transform.position
    target = player.transform.position
    dx, dz = target[0] - pos[0], target[2] - pos[2]
    dist = math.hypot(dx, dz) or 1e-4
    s["attack_cd"] -= dt
    s["stagger"] = max(0.0, s["stagger"] - dt)
    face(entity, dx, dz)
    vy = fall(entity, s, dt)

    kx, kz = s["knock"]
    if s["windup"] > 0.0:
        s["windup"] -= dt
        entity.character_velocity = (kx, vy, kz)
        pulse(entity, s, 1.0 + math.sin(s["t"] * 40.0) * 0.08)
        if s["windup"] <= 0.0:
            pulse(entity, s, 1.0)
            strike(entity, s)  # the swipe: whatever's in front gets it
            s["attack_cd"] = 1.5
    elif dist > STUBBY_REACH:
        speed = float(entity.attributes.get("speed", 3.6))
        if s["stagger"] > 0.0:
            speed *= 0.2
        entity.character_velocity = (dx / dist * speed + kx, vy,
                                     dz / dist * speed + kz)
    else:
        entity.character_velocity = (kx, vy, kz)
        if s["attack_cd"] <= 0.0:
            s["windup"] = 0.45
            s["attack_cd"] = 99.0

    if s["windup"] > 0.0:
        animate(entity, "CharacterArmature|Attack", loop=False)
    elif dist > STUBBY_REACH:
        animate(entity, "CharacterArmature|Run")
    else:
        animate(entity, "CharacterArmature|Idle")

    if pos[1] < -5.0:
        entity.despawn()


def gunner(entity, ctx, player, dt):
    s = entity.state
    pos = entity.transform.position
    target = player.transform.position
    dx, dz = target[0] - pos[0], target[2] - pos[2]
    dist = math.hypot(dx, dz) or 1e-4

    s["strafe_t"] -= dt
    if s["strafe_t"] <= 0.0:
        s["strafe"] = -s["strafe"]
        s["strafe_t"] = ctx.random.uniform(2.5, 5.0)

    # Hold a ring around Echo: close in when far, back off when near.
    want = 8.0
    radial = (dist - want) * 0.9
    mx = dx / dist * radial - dz / dist * s["strafe"] * 2.2
    mz = dz / dist * radial + dx / dist * s["strafe"] * 2.2
    speed = math.hypot(mx, mz)
    if speed > 6.0:
        mx, mz = mx / speed * 6.0, mz / speed * 6.0
    kx, kz = s["knock"]
    nx = max(-28.0, min(28.0, pos[0] + (mx + kx) * dt))
    nz = max(-28.0, min(28.0, pos[2] + (mz + kz) * dt))
    entity.transform.position = (
        nx,
        s["base_y"] + math.sin(s["t"] * 2.2) * 0.25,
        nz,
    )
    face(entity, dx, dz)

    s["fire_cd"] -= dt
    s["burst_cd"] -= dt
    if s["burst"] > 0 and s["burst_cd"] <= 0.0:
        shot(entity, ctx, player, spread=0.05, speed=11.0)
        s["burst"] -= 1
        s["burst_cd"] = 0.14
    if s["fire_cd"] <= 0.0 and s["burst"] <= 0:
        s["burst"] = 3
        s["burst_cd"] = 0.0
        s["fire_cd"] = ctx.random.uniform(2.0, 3.0)

    if s["burst"] > 0:
        animate(entity, "CharacterArmature|Shoot", loop=False)
    elif math.hypot(mx, mz) > 0.4:
        animate(entity, "CharacterArmature|Run")
    else:
        animate(entity, "CharacterArmature|Idle")


def chest(entity):
    """Where shots leave a machine, above its feet."""
    return 2.2 if entity.attributes.get("kind") == "boss" else 0.55


def fire(entity, ctx, position, direction, speed):
    """One engine projectile from ``prefabs/enemy_bullet.prefab``: it can't
    strike the machine that fired it or any other (collision layers)."""
    velocity = tuple(c * speed for c in direction)
    ctx.projectiles.fire("prefabs/enemy_bullet.prefab", position,
                         velocity=velocity, owner=entity)


def shot(entity, ctx, player, spread=0.06, speed=11.0, turn=0.0):
    """A shot at Echo's chest, ``turn`` radians off to the side (a fan) and
    up to ``spread`` off at random."""
    px, py, pz = entity.transform.position
    pos = (px, py + chest(entity), pz)
    target = player.transform.position
    aim = [target[0] - pos[0], target[1] + 1.0 - pos[1], target[2] - pos[2]]
    if turn:
        c, sn = math.cos(turn), math.sin(turn)
        aim[0], aim[2] = aim[0] * c - aim[2] * sn, aim[0] * sn + aim[2] * c
    length = math.sqrt(sum(c * c for c in aim)) or 1.0
    aim = [c / length for c in aim]
    aim[0] += ctx.random.uniform(-spread, spread)
    aim[1] += ctx.random.uniform(-spread, spread)
    aim[2] += ctx.random.uniform(-spread, spread)
    length = math.sqrt(sum(c * c for c in aim)) or 1.0
    direction = tuple(c / length for c in aim)
    fire(entity, ctx, pos, direction, speed)
    ctx.particles.burst("sparks", pos, direction, count=4,
                        color=(8.0, 1.5, 1.5, 1.0))


def boss(entity, ctx, player, dt):
    s = entity.state
    pos = entity.transform.position
    target = player.transform.position
    dx, dz = target[0] - pos[0], target[2] - pos[2]
    dist = math.hypot(dx, dz) or 1e-4
    face(entity, dx, dz)
    vy = fall(entity, s, dt)

    health = entity.attributes.get("health", s["max_health"])
    if s["phase"] == 1 and health < s["max_health"] * 0.5:
        s["phase"] = 2
        ctx.particles.burst("magic", (pos[0], pos[1] + 2.0, pos[2]), count=50)
        ctx.audio.play("sounds/boss_roar.wav", volume=0.8)

    # Close in to striking range.
    speed = float(entity.attributes.get("speed", 1.7)) * (1.5 if s["phase"] == 2 else 1.0)
    s["stagger"] = max(0.0, s["stagger"] - dt)
    if dist > 6.0 and s["stagger"] <= 0.0:
        entity.character_velocity = (dx / dist * speed, vy, dz / dist * speed)
    else:
        entity.character_velocity = (0.0, vy, 0.0)

    # Slam: a telegraphed stomp when Echo is close.
    s["slam_cd"] -= dt
    if s["slam"] > 0.0:
        s["slam"] -= dt
        pulse(entity, s, 1.0 + math.sin(s["t"] * 30.0) * 0.05)
        if s["slam"] <= 0.0:
            pulse(entity, s, 1.0)
            strike(entity, s)  # the shockwave: all around its feet
            ctx.particles.burst("debris", (pos[0], 0.3, pos[2]), count=40)
            ctx.audio.play("sounds/slam.wav", volume=0.7)
            s["slam_cd"] = 4.0 if s["phase"] == 2 else 7.0
    elif dist < 4.5 and s["slam_cd"] <= 0.0:
        s["slam"] = 0.8

    # Ring bursts.
    attacked = False
    s["ring_cd"] -= dt
    if s["ring_cd"] <= 0.0:
        ring(entity, ctx, 16 if s["phase"] == 1 else 24)
        s["ring_cd"] = 5.0 if s["phase"] == 1 else 3.2
        attacked = True

    # Aimed fans: one shot straight at Echo, the rest spread out to either
    # side, so a sidestep (or a dodge) gets out of the way.
    s["aim_cd"] -= dt
    if s["aim_cd"] <= 0.0:
        shots = 5 if s["phase"] == 1 else 7
        for i in range(shots):
            turn = (i - (shots - 1) / 2) * FAN_STEP
            shot(entity, ctx, player, spread=0.02, speed=10.0, turn=turn)
        s["aim_cd"] = 2.8 if s["phase"] == 1 else 2.0
        attacked = True

    if s["slam"] > 0.0:
        animate(entity, "Punch", loop=False)
    elif attacked:
        animate(entity, "Shoot", loop=False, restart=True)
    elif dist > 6.0:
        animate(entity, "Walk")
    else:
        animate(entity, "Idle")


def ring(entity, ctx, count):
    x, y, z = entity.transform.position
    y += chest(entity)
    phase = ctx.random.uniform(0.0, math.tau)
    for i in range(count):
        angle = phase + i * math.tau / count
        direction = (math.cos(angle), 0.0, math.sin(angle))
        fire(entity, ctx, (x, y, z), direction, 8.0)
