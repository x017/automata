"""The game: host or join with ``ctx.net``; the server spawns the avatars.

Keys: **H** hosts on the ``port`` attribute, **J** joins the game at
``address``, **L** leaves.

Only the server spawns network objects. It makes one avatar per player
when they arrive (``net:player_joined``, which it gets for itself too) with
``ctx.scene.spawn(prefab, owner=player)``, and the engine makes the same
avatar on every machine, late joiners included. When a player leaves, the
engine removes their avatar everywhere: nothing to do here.

For tests and headless hosts: ``COURTYARD_HOST=<port>`` (or the
``auto_host`` attribute) and ``COURTYARD_JOIN=<address>`` start the game by
themselves (``memory`` hosts on the in-process network, for tests),
``COURTYARD_NAME`` names the player, and ``COURTYARD_REPORT=<file>``
writes what this machine saw as JSON when the scene stops.
"""

import json
import os

AVATAR = "prefabs/avatar.prefab"
#: Where each player's avatar appears, by arrival order.
STARTS = [(-2.0, 0.5, 2.0), (2.0, 0.5, 2.0), (-2.0, 0.5, -1.0), (2.0, 0.5, -1.0)]


def start(entity, ctx):
    st = entity.state
    st["seen"] = {}  # avatar name -> where it last was here
    st["spawned"] = 0

    def joined(m):
        if not ctx.net.server:
            return
        pos = STARTS[st["spawned"] % len(STARTS)]
        st["spawned"] += 1
        player = m.data["player"]
        ctx.scene.spawn(AVATAR, position=pos, name=f"Avatar {player}", owner=player)

    ctx.subscribe("net:player_joined", joined)

    a = entity.attributes
    name = os.environ.get("COURTYARD_NAME") or a.get("player_name") or None
    host_port = os.environ.get("COURTYARD_HOST") or (a.get("port") if a.get("auto_host") else None)
    join_at = os.environ.get("COURTYARD_JOIN")
    if host_port:
        ctx.net.host(port=int(host_port), max_players=4, name=name or "Host",
                     memory=bool(a.get("memory")))
    elif join_at:
        ctx.net.join(join_at, name=name)


def update(entity, ctx):
    a, net, keys = entity.attributes, ctx.net, ctx.input
    if net.offline and keys.just_pressed("h"):
        net.host(port=int(a.get("port", 7777)), max_players=4,
                 name=a.get("player_name") or None)
    if net.offline and keys.just_pressed("j"):
        net.join(a.get("address", "127.0.0.1:7777"), name=a.get("player_name") or None)
    if not net.offline and keys.just_pressed("l"):
        net.leave()
    a["mode"] = net.mode
    seen = entity.state["seen"]
    for e in ctx.scene:
        if (e.name or "").startswith("Avatar "):
            seen[e.name] = [round(v, 2) for v in e.transform.position]
    draw_hud(ctx)


def draw_hud(ctx):
    net, hud = ctx.net, ctx.hud
    status = {"offline": "Offline: H to host, J to join",
              "hosting": f"Hosting on port {net.port}: WASD to walk, L to leave",
              "connecting": "Joining...",
              "client": f"Joined (ping {net.rtt * 1000:.0f} ms): WASD to walk, L to leave"}
    hud.text(status[net.mode], 24, 32, size=26, shadow=True)
    for i, p in enumerate(net.players):
        tag = " (you)" if p.me else ""
        hud.text(f"{p.name}{tag}", 24, 70 + 28 * i, size=22, shadow=True)
    beacon = ctx.scene.find("Beacon")
    if beacon is not None:
        hud.text(f"Beacon laps: {beacon.attributes.get('laps', 0)}", hud.size[0] - 24, 32,
                 size=22, align="right", shadow=True)


def snapshot(e):
    if e is None:
        return None
    n = e.net
    return {"position": [round(v, 2) for v in e.transform.position],
            "mine": n.mine, "owner": n.owner, "id": n.id, "authority": n.authority,
            "attributes": dict(e.attributes.items())}


def stop(entity, ctx):
    path = os.environ.get("COURTYARD_REPORT")
    if not path:
        return
    avatars = {e.name: snapshot(e) for e in ctx.scene
               if (e.name or "").startswith("Avatar ")}
    report = {"me": ctx.net.me, "mode": ctx.net.mode, "avatars": avatars,
              "seen": entity.state["seen"], "beacon": snapshot(ctx.scene.find("Beacon")),
              "ball": snapshot(ctx.scene.find("Ball"))}
    with open(path, "w", encoding="utf-8") as f:
        json.dump(report, f)
