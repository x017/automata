"""enemy: the machine host.

One script, three bodies, chosen by the prefab's ``kind`` attribute:

- ``stubby``: a ground machine that chases and swipes.
- ``gunner``: a floating orb that strafes and fires bursts.
- ``boss``: the Garden Engine: a slow colossus with ring bursts, aimed
  spreads and a ground slam, faster and angrier under half health.

Health is the ``health`` attribute; the player's strikes lower it and this
script explodes the machine when it runs out. Damage to Echo is queued on
her ``incoming`` attribute (she decides whether it lands).
"""

import math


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


def hurt_player(player, ctx, damage):
    player.state["pending"] = player.state.get("pending", 0) + damage


def face(entity, dx, dz):
    # The CC0 models are authored facing +Z; the engine's forward is -Z.
    entity.transform.rotation_euler = (0.0, math.atan2(-dx, -dz) + math.pi, 0.0)


def fall(entity, s, dt, gravity=22.0):
    """Manual gravity for character-driven machines.

    Uses only what every runner has (`entity.grounded`,
    `entity.character_velocity`): unlike the engine's velocity extras,
    that also works in Oberon's Play mode and in exported games.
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

    if s["windup"] > 0.0:
        s["windup"] -= dt
        entity.character_velocity = (0.0, vy, 0.0)
        pulse = 1.0 + math.sin(s["t"] * 40.0) * 0.08
        entity.transform.scale = (pulse, 1.0 / pulse, pulse)
        if s["windup"] <= 0.0:
            entity.transform.scale = (1.0, 1.0, 1.0)
            if dist < 2.8:
                hurt_player(player, ctx, int(entity.attributes.get("damage", 8)))
                ctx.particles.burst(
                    "sparks", (pos[0] + dx * 0.4, pos[1] + 0.7, pos[2] + dz * 0.4),
                    count=12)
            s["attack_cd"] = 1.5
    elif dist > 2.0:
        speed = float(entity.attributes.get("speed", 3.6))
        if s["stagger"] > 0.0:
            speed *= 0.2
        entity.character_velocity = (dx / dist * speed, vy, dz / dist * speed)
    else:
        entity.character_velocity = (0.0, vy, 0.0)
        if s["attack_cd"] <= 0.0:
            s["windup"] = 0.45
            s["attack_cd"] = 99.0

    if s["windup"] > 0.0:
        animate(entity, "CharacterArmature|Attack", loop=False)
    elif dist > 2.0:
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
    nx = max(-28.0, min(28.0, pos[0] + mx * dt))
    nz = max(-28.0, min(28.0, pos[2] + mz * dt))
    entity.transform.position = (
        nx,
        s["base_y"] + math.sin(s["t"] * 2.2) * 0.25,
        nz,
    )
    face(entity, dx, dz)

    s["fire_cd"] -= dt
    s["burst_cd"] -= dt
    if s["burst"] > 0 and s["burst_cd"] <= 0.0:
        shot(entity, ctx, player, spread=0.05, speed=11.0, damage=5)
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


def shot(entity, ctx, player, spread=0.06, speed=11.0, damage=5):
    px, py, pz = entity.transform.position
    pos = (px, py + chest(entity), pz)
    target = player.transform.position
    aim = [target[0] - pos[0], target[1] + 1.0 - pos[1], target[2] - pos[2]]
    length = math.sqrt(sum(c * c for c in aim)) or 1.0
    aim = [c / length for c in aim]
    aim[0] += ctx.random.uniform(-spread, spread)
    aim[1] += ctx.random.uniform(-spread, spread)
    aim[2] += ctx.random.uniform(-spread, spread)
    length = math.sqrt(sum(c * c for c in aim)) or 1.0
    direction = tuple(c / length for c in aim)
    ctx.scene.spawn("prefabs/enemy_bullet.prefab",
                    position=(pos[0], pos[1], pos[2]),
                    attributes={"dir": direction, "speed": speed,
                                "damage": damage})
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
    vy = fall(entity, s, dt)
    if dist > 6.0 and s["stagger"] <= 0.0:
        entity.character_velocity = (dx / dist * speed, vy, dz / dist * speed)
    else:
        entity.character_velocity = (0.0, vy, 0.0)

    # Slam: a telegraphed stomp when Echo is close.
    s["slam_cd"] -= dt
    if s["slam"] > 0.0:
        s["slam"] -= dt
        pulse = 1.0 + math.sin(s["t"] * 30.0) * 0.05
        entity.transform.scale = (pulse, 1.0 / pulse, pulse)
        if s["slam"] <= 0.0:
            entity.transform.scale = (1.0, 1.0, 1.0)
            if dist < 5.5:
                hurt_player(player, ctx, int(entity.attributes.get("damage", 20)))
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

    # Aimed spreads.
    s["aim_cd"] -= dt
    if s["aim_cd"] <= 0.0:
        shots = 5 if s["phase"] == 1 else 7
        for i in range(shots):
            offset = (i - (shots - 1) / 2) * 0.14
            shot(entity, ctx, player, spread=0.02 + abs(offset) * 0.1,
                 speed=10.0, damage=6)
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
        ctx.scene.spawn("prefabs/enemy_bullet.prefab",
                        position=(x, y, z),
                        attributes={"dir": direction, "speed": 8.0,
                                    "damage": 6})
