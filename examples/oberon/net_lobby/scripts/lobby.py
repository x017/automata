"""The lobby: host or join a game with ``ctx.net``, see who's there, wave.

Keys: **H** hosts on the ``port`` attribute, **J** joins the game at
``address``, **L** leaves, **1** / **2** / **3** wave, cheer or laugh.
Offline, the lobby lists the games hosted on your network
(``ctx.net.lan_games``, ROADMAP F1e), and **1** / **2** / **3** join one.
With a relay (``build.ron``'s ``relay``, or ``AUTOMATA_NET_RELAY``), **R**
hosts through it and shows the join code others join with (F1g).

Everything here runs on every machine. Each one raises a seat per player
in ``ctx.net.players`` (the host is player 1, so everyone agrees on the
order) and hops the sender's seat when an emote arrives on ``net:emote``.
The host is nothing special to the script, except that it was the one
that called ``ctx.net.host``.

For tests and headless hosts: ``auto_host`` / ``auto_join`` (or the
``LOBBY_HOST=<port>`` (``relay``: through the relay) and
``LOBBY_JOIN=<address or join code>`` environment variables) start the
game by themselves, ``auto_wave`` (``LOBBY_WAVE=1``) waves once
someone else is there, ``LOBBY_FIND=1`` joins the first game found on the
network, and ``LOBBY_REPORT=<file>`` writes what happened as JSON when the
scene stops.
"""

import json
import os

EMOTES = {"1": "wave", "2": "cheer", "3": "laugh"}
UP, DOWN = 0.0, -1.2


def say(entity, line):
    print(f"lobby: {line}", flush=True)  # a headless host's log (and CI's)
    chat = entity.state["chat"]
    chat.append(line)
    del chat[:-8]


def on_emote(entity, ctx, m):
    kind = m.data.get("kind") if isinstance(m.data, dict) else None
    if kind not in EMOTES.values():
        return  # a newer game's emote: ignore it
    who = ctx.net.player(m.sender)
    say(entity, f"{who.name if who else m.sender} {kind}s")
    entity.state["emotes"].append([m.sender, kind])
    entity.attributes["emotes"] = len(entity.state["emotes"])
    seat = seat_of(ctx, m.sender)
    if seat is not None:
        entity.state[f"tween{int(seat.name[-1]) - 1}"] = ctx.tween(seat, "position", (seat.transform.position[0], UP + 1.0, 0.0), 0.18,
                  ease="out_quad", start=(seat.transform.position[0], UP, 0.0), yoyo=True, loop=2)


def seat_of(ctx, player_id):
    ids = [p.id for p in ctx.net.players]
    if player_id not in ids or ids.index(player_id) >= 4:
        return None
    return ctx.scene.find(f"Seat {ids.index(player_id) + 1}")


def start(entity, ctx):
    st = entity.state
    st["chat"], st["emotes"], st["seen"] = [], [], []
    st["waved"] = False
    st["code"] = None  # the join code, once a relay gave one
    a = entity.attributes
    a["emotes"] = 0

    def joined(m):
        say(entity, f"{m.data['name']} joined")
        st["seen"].append(m.data["name"])

    ctx.subscribe("net:player_joined", joined)
    ctx.subscribe("net:player_left",
                  lambda m: say(entity, f"{m.data['name']} left ({m.data['reason']})"))
    ctx.subscribe("net:disconnected", lambda m: say(entity, f"offline: {m.data['reason']}"))
    ctx.subscribe("net:emote", lambda m: on_emote(entity, ctx, m))

    name = os.environ.get("LOBBY_NAME") or a.get("player_name") or None
    memory = bool(a.get("memory"))
    host_port = os.environ.get("LOBBY_HOST") or (a.get("port") if a.get("auto_host") else None)
    join_at = os.environ.get("LOBBY_JOIN") or (a.get("address") if a.get("auto_join") else None)
    if host_port == "relay":
        ctx.net.host(max_players=4, name=name or "Host", relay=True)
        st["relayed"] = True
    elif host_port:
        ctx.net.host(port=int(host_port), max_players=4, name=name or "Host", memory=memory)
    elif join_at:
        ctx.net.join(join_at, name=name)
    elif memory:
        ctx.net.search_lan(memory=True)  # this process's games (tests)
    st["found"] = None  # the game LOBBY_FIND joined


def update(entity, ctx):
    a, st, net = entity.attributes, entity.state, ctx.net
    keys = ctx.input
    if net.offline and keys.just_pressed("h"):
        net.host(port=int(a.get("port", 7777)), max_players=4,
                 name=a.get("player_name") or None, memory=bool(a.get("memory")))
    if net.offline and net.relay and keys.just_pressed("r"):
        net.host(max_players=4, name=a.get("player_name") or None, relay=True)
        st["relayed"] = True
    if net.offline:
        st["relayed"] = False
    if net.code and net.code != st["code"]:
        st["code"] = net.code
        say(entity, f"join code {net.code}")
    if net.offline and keys.just_pressed("j"):
        net.join(a.get("address", "127.0.0.1:7777"), name=a.get("player_name") or None)
    if not net.offline and keys.just_pressed("l"):
        net.leave()
    games = net.lan_games if net.offline else ()  # reading it keeps looking
    for i, game in enumerate(games[:3]):
        if keys.just_pressed(str(i + 1)) and game.compatible:
            net.join(game, name=a.get("player_name") or None)
    if games and os.environ.get("LOBBY_FIND") == "1" and st["found"] is None:
        st["found"] = [games[0].name, games[0].address, games[0].players]
        say(entity, f"found {games[0].name} at {games[0].address}")
        net.join(games[0], name=os.environ.get("LOBBY_NAME") or None)
    for key, kind in EMOTES.items():
        if net.connected and keys.just_pressed(key):
            net.send("emote", {"kind": kind})
    auto_wave = os.environ.get("LOBBY_WAVE") == "1" or a.get("auto_wave")
    if auto_wave and not st["waved"] and len(net.players) >= 2:
        st["waved"] = True
        net.send("emote", {"kind": "wave"})

    a["mode"] = net.mode
    a["players"] = len(net.players)
    # Seats: up for each player, down when free (tweens finish hops first).
    for i in range(4):
        seat = ctx.scene.find(f"Seat {i + 1}")
        if seat is None:
            continue
        x = seat.transform.position[0]
        want = UP if i < len(net.players) else DOWN
        moving = st.get(f"tween{i}")
        if abs(seat.transform.position[1] - want) > 0.01 and (moving is None or moving.done):
            st[f"tween{i}"] = ctx.tween(seat, "position", (x, want, 0.0), 0.35, ease="out_back")
    draw_hud(ctx, st, games)


def draw_hud(ctx, st, games=()):
    net, hud = ctx.net, ctx.hud
    status = {"offline": ("Offline: H to host, R to host with a join code, J to join"
                          if net.relay else "Offline: H to host, J to join"),
              "hosting": (f"Hosting, join code {net.code}: L to leave" if net.code else
                          "Hosting through the relay..." if st.get("relayed") else
                          f"Hosting on port {net.port}: L to leave"),
              "connecting": "Joining...",
              "client": f"Joined (ping {net.rtt * 1000:.0f} ms): L to leave"}[net.mode]
    hud.text(status, 24, 32, size=26, shadow=True)
    for i, p in enumerate(net.players):
        tag = " (you)" if p.me else ""
        host = " - host" if p.host else ""
        ping = f"  {p.rtt * 1000:.0f} ms" if net.hosting and not p.me else ""
        hud.text(f"{i + 1}. {p.name}{tag}{host}{ping}", 24, 70 + 28 * i, size=22, shadow=True)
    if net.connected:
        hud.text("1 wave   2 cheer   3 laugh", 24, hud.size[1] - 40, size=22, shadow=True)
    elif net.offline:
        hud.text("Games on your network:" if games else "Looking for games on your network...",
                 24, 80, size=22, shadow=True)
        for i, g in enumerate(games[:3]):
            what = "another version" if not g.compatible else (
                "full" if g.full else f"{g.players}/{g.max_players} players")
            kind = ", dedicated" if g.dedicated else ""
            hud.text(f"{i + 1}. {g.name} ({what}{kind})  {g.ping * 1000:.0f} ms", 40,
                     112 + 28 * i, size=20, shadow=True,
                     color=(1, 1, 1, 1) if g.compatible and not g.full else (1, 1, 1, 0.5))
    for i, line in enumerate(reversed(st["chat"])):
        hud.text(line, hud.size[0] - 24, hud.size[1] - 40 - 26 * i, size=20, align="right",
                 color=(1, 1, 1, max(0.25, 1.0 - 0.12 * i)), shadow=True)


def stop(entity, ctx):
    path = os.environ.get("LOBBY_REPORT")
    if not path:
        return
    st = entity.state
    report = {"me": ctx.net.me, "mode": ctx.net.mode, "code": st["code"], "seen": st["seen"],
              "found": st["found"],
              "emotes": st["emotes"], "chat": st["chat"],
              "players": [[p.id, p.name] for p in ctx.net.players]}
    with open(path, "w", encoding="utf-8") as f:
        json.dump(report, f)
