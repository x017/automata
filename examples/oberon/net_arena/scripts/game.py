"""The game: host or join with ``ctx.net``; the server spawns avatars and
judges every shot.

Keys: **H** hosts on the ``port`` attribute, **J** joins the game at
``address``, **L** leaves.

A shot is a message to the server (``net:shot``) saying where from and
which way. The server checks the shooter fired from their avatar, then
casts the ray with ``at=m.sender``: the drone (and every other network
object) is put back where it was on that player's screen when they fired,
so what they saw hit is what hits. Scores are synced attributes of the
avatars, which only the server changes.

For tests and headless hosts: ``ARENA_HOST=<port>`` and
``ARENA_JOIN=<address>`` start the game by themselves, ``ARENA_NAME``
names the player, and ``ARENA_REPORT=<file>`` writes what this machine saw
as JSON when the scene stops.
"""

import json
import os

AVATAR = "prefabs/avatar.prefab"
STARTS = [(-2.0, 1.0, 4.0), (2.0, 1.0, 4.0), (-4.0, 1.0, 5.0), (4.0, 1.0, 5.0)]
#: How far from their avatar (metres) a shot may start: more is cheating.
REACH = 2.5


def avatar_of(ctx, player):
    return ctx.scene.find(f"Avatar {player}")


def start(entity, ctx):
    st = entity.state
    st["spawned"] = 0
    st["shots"] = {"checked": 0, "hits": 0, "hits_unrewound": 0, "refused": 0}

    def joined(m):
        if not ctx.net.server:
            return
        pos = STARTS[st["spawned"] % len(STARTS)]
        st["spawned"] += 1
        player = m.data["player"]
        ctx.scene.spawn(AVATAR, position=pos, name=f"Avatar {player}", owner=player)

    def shot(m):
        if not ctx.net.server:
            return
        shooter = avatar_of(ctx, m.sender)
        try:
            eye = tuple(float(v) for v in m.data["from"])[:3]
            direction = tuple(float(v) for v in m.data["dir"])[:3]
        except (KeyError, TypeError, ValueError):
            return
        tally = st["shots"]
        x, y, z = shooter.transform.position if shooter else (1e9, 0, 0)
        if (eye[0] - x) ** 2 + (eye[1] - y) ** 2 + (eye[2] - z) ** 2 > REACH * REACH:
            tally["refused"] += 1
            return
        tally["checked"] += 1
        shooter.attributes["shots"] = int(shooter.attributes.get("shots", 0)) + 1
        # Where the drone was on the shooter's screen...
        hit = ctx.physics.raycast(eye, direction, 60.0, ignore=shooter, at=m.sender)
        # ...and, for comparison, where it is now.
        now = ctx.physics.raycast(eye, direction, 60.0, ignore=shooter)
        if now is not None and now.entity.name == "Drone":
            tally["hits_unrewound"] += 1
        if hit is not None and hit.entity.name == "Drone":
            tally["hits"] += 1
            shooter.attributes["score"] = int(shooter.attributes.get("score", 0)) + 1
            drone = hit.entity
            drone.attributes["hits"] = int(drone.attributes.get("hits", 0)) + 1

    ctx.subscribe("net:player_joined", joined)
    ctx.subscribe("net:shot", shot)

    name = os.environ.get("ARENA_NAME") or None
    host_port = os.environ.get("ARENA_HOST")
    join_at = os.environ.get("ARENA_JOIN")
    if host_port:
        ctx.net.host(port=int(host_port), max_players=4, name=name or "Host")
    elif join_at:
        ctx.net.join(join_at, name=name)
    st["seen"] = {}  # avatar name -> where it last was here


def update(entity, ctx):
    a, net, keys = entity.attributes, ctx.net, ctx.input
    seen = entity.state["seen"]
    for e in ctx.scene:
        if (e.name or "").startswith("Avatar "):
            seen[e.name] = [round(v, 3) for v in e.transform.position]
    if net.offline and keys.just_pressed("h"):
        net.host(port=int(a.get("port", 7777)), max_players=4)
    if net.offline and keys.just_pressed("j"):
        net.join(a.get("address", "127.0.0.1:7777"))
    if not net.offline and keys.just_pressed("l"):
        net.leave()
    draw_hud(ctx)


def draw_hud(ctx):
    net, hud = ctx.net, ctx.hud
    status = {"offline": "Offline: H to host, J to join",
              "hosting": f"Hosting on port {net.port}: WASD to walk, Space to shoot",
              "connecting": "Joining...",
              "client": f"Joined (ping {net.rtt * 1000:.0f} ms): WASD to walk, Space to shoot"}
    hud.text(status[net.mode], 24, 32, size=26, shadow=True)
    for i, p in enumerate(net.players):
        me = avatar_of(ctx, p.id)
        score = me.attributes.get("score", 0) if me else 0
        tag = " (you)" if p.me else ""
        hud.text(f"{p.name}{tag}: {score}", 24, 70 + 28 * i, size=22, shadow=True)


def snapshot(e):
    if e is None:
        return None
    n = e.net
    return {"position": [round(v, 3) for v in e.transform.position],
            "mine": n.mine, "owner": n.owner, "authority": n.authority,
            "relevant": n.relevant, "attributes": dict(e.attributes.items())}


def stop(entity, ctx):
    path = os.environ.get("ARENA_REPORT")
    if not path:
        return
    avatars = {e.name: snapshot(e) for e in ctx.scene if (e.name or "").startswith("Avatar ")}
    report = {"me": ctx.net.me, "mode": ctx.net.mode, "avatars": avatars,
              "drone": snapshot(ctx.scene.find("Drone")),
              "lantern": snapshot(ctx.scene.find("Lantern")),
              "seen": entity.state["seen"],
              "shots": entity.state["shots"]}
    with open(path, "w", encoding="utf-8") as f:
        json.dump(report, f)
