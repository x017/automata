"""The game: one avatar and one crate per player, pads to cover, a gate.

Play it in Oberon with the **Players** menu next to Play set to 2, 3 or 4:
Oberon hosts, and each extra player gets a window that joins. Nothing here
hosts or joins: the engine does it before the scripts start (see
``ctx.net.started_for_you``), so the same script plays alone too.

Only the server decides. When a player arrives (``net:player_joined``,
which the host gets for itself too) it gives them a lane and spawns their
avatar (owned by them, so they walk it) and a crate (the server's own).
Every frame it pushes crates out of avatars, raises the light over each
covered pad, and counts: when every player's pad has a crate on it, the
gate sinks. ``needed``, ``covered``, ``solved`` and ``solve_time`` are the
Game's synced attributes, so everyone's HUD shows the same.

It also runs as a **dedicated server** (``automata-cli build --target
server``, ROADMAP F1e): a server that isn't a player gets no
``net:player_joined`` for itself, so lanes go only to those who join. It
logs who comes and goes, and when the last player leaves it closes the gate
and starts the round over for the next group.

For tests: ``COOP_REPORT=<file>`` writes what this machine saw as JSON when
the scene stops.
"""

import json
import os

AVATAR = "prefabs/avatar.prefab"
CRATE = "prefabs/crate.prefab"
#: One lane per player (x), and where things start in it (z).
LANES = (-4.5, -1.5, 1.5, 4.5)
START_Z, CRATE_Z, PAD_Z = 5.0, 2.5, -3.5
#: How close an avatar's centre gets to a crate's before it pushes it.
REACH = 0.9
#: A crate this close to a pad's centre (on both axes) covers it.
ON_PAD = 0.45
#: Crates' centres stay this far from the middle (the walls).
BOUNDS = 7.3


def start(entity, ctx):
    st = entity.state
    st["lanes"] = {}  # player id -> lane
    st["seen_solved"] = None
    st["most_covered"] = 0
    st["rounds"] = 0
    gate = ctx.scene.find("Gate")
    st["gate_y"] = gate.transform.position[1] if gate is not None else 0.0

    def joined(m):
        if ctx.net.server:
            add_player(entity, ctx, m.data["player"])
        if ctx.net.dedicated:
            ctx.log(f"{m.data['name']} joined ({len(ctx.net.players)} playing)")

    def left(m):
        if not ctx.net.server:
            return
        lane = st["lanes"].pop(m.data["player"], None)
        crate = ctx.scene.find(f"Crate {lane + 1}") if lane is not None else None
        if crate is not None:
            crate.despawn()  # their avatar goes by itself
        if ctx.net.dedicated:
            ctx.log(f"{m.data['name']} left ({m.data['reason']}; {len(ctx.net.players)} playing)")
            if not st["lanes"]:
                new_round(entity, ctx)

    ctx.subscribe("net:player_joined", joined)
    ctx.subscribe("net:player_left", left)
    if ctx.net.offline:
        add_player(entity, ctx, None)  # playing alone: one lane, no network


def new_round(entity, ctx):
    """Everyone left the dedicated server: close the gate for the next
    group."""
    a, st = entity.attributes, entity.state
    st["rounds"] += 1
    a["solved"] = False
    a["solve_time"] = 0.0
    a["covered"] = 0
    gate = ctx.scene.find("Gate")
    if gate is not None:
        gx, _, gz = gate.transform.position
        gate.transform.position = (gx, st["gate_y"], gz)
    ctx.log(f"everyone left: round {st['rounds'] + 1} is ready")


def add_player(entity, ctx, player):
    lanes = entity.state["lanes"]
    free = [i for i in range(len(LANES)) if i not in lanes.values()]
    if not free:
        return
    lane = free[0]
    lanes[player or 1] = lane
    x = LANES[lane]
    ctx.scene.spawn(AVATAR, position=(x, 0.65, START_Z), name=f"Avatar {player or 1}",
                    owner=player)
    ctx.scene.spawn(CRATE, position=(x, 0.5, CRATE_Z), name=f"Crate {lane + 1}",
                    attributes={"lane": lane})


def named(ctx, prefix):
    return [e for e in ctx.scene if (e.name or "").startswith(prefix)]


def push_crates(ctx):
    """Moves each crate an avatar walks into out of its way, along the
    side it was hit from (unless another crate is there)."""
    crates = named(ctx, "Crate ")
    for avatar in named(ctx, "Avatar "):
        ax, _, az = avatar.transform.position
        for crate in crates:
            cx, cy, cz = crate.transform.position
            dx, dz = cx - ax, cz - az
            if abs(dx) >= REACH or abs(dz) >= REACH:
                continue
            if abs(dz) >= abs(dx):
                nx, nz = cx, az + (REACH if dz >= 0 else -REACH)
            else:
                nx, nz = ax + (REACH if dx >= 0 else -REACH), cz
            nx = max(-BOUNDS, min(BOUNDS, nx))
            nz = max(-BOUNDS, min(BOUNDS, nz))
            blocked = any(
                abs(o.transform.position[0] - nx) < 1.0 and abs(o.transform.position[2] - nz) < 1.0
                for o in crates if o.id != crate.id
            )
            if not blocked:
                crate.transform.position = (nx, cy, nz)


def keep_score(entity, ctx):
    a = entity.attributes
    lanes = set(entity.state["lanes"].values())
    crates = [c.transform.position for c in named(ctx, "Crate ")]
    covered = 0
    for i, x in enumerate(LANES):
        on = i in lanes and any(abs(c[0] - x) < ON_PAD and abs(c[2] - PAD_Z) < ON_PAD
                                for c in crates)
        covered += on
        light = ctx.scene.find(f"Light {i + 1}")
        if light is not None:
            lx, ly, lz = light.transform.position
            goal = 1.4 if on else 0.15
            light.transform.position = (lx, ly + (goal - ly) * min(1.0, 8.0 * ctx.time.delta), lz)
    a["needed"] = len(lanes)
    a["covered"] = covered
    if not a.get("solved") and lanes and covered == len(lanes):
        a["solved"] = True
        a["solve_time"] = round(ctx.time.elapsed, 2)
    gate = ctx.scene.find("Gate")
    if gate is not None and a.get("solved"):
        gx, gy, gz = gate.transform.position
        gate.transform.position = (gx, max(-0.8, gy - 1.5 * ctx.time.delta), gz)


def update(entity, ctx):
    if ctx.net.server:
        push_crates(ctx)
        keep_score(entity, ctx)
    a, st = entity.attributes, entity.state
    st["most_covered"] = max(st["most_covered"], int(a.get("covered", 0)))
    if a.get("solved") and st["seen_solved"] is None:
        st["seen_solved"] = round(ctx.time.elapsed, 2)
    draw_hud(entity, ctx)


def draw_hud(entity, ctx):
    net, hud, a = ctx.net, ctx.hud, entity.attributes
    if net.dedicated:
        who = f"Dedicated server · {len(net.players)} playing"
    elif net.hosting:
        who = f"Hosting · {len(net.players)} player{'s' if len(net.players) != 1 else ''}"
    elif net.connecting:
        who = "Joining..."
    elif net.client:
        who = f"Joined · ping {net.rtt * 1000:.0f} ms"
    else:
        who = "Playing alone (set Players next to Play for 2 to 4)"
    hud.text(who, 24, 32, size=24, shadow=True)
    hud.text(f"Pads covered: {a.get('covered', 0)} / {a.get('needed', 0)}", 24, 64, size=22,
             shadow=True)
    w, h = hud.size
    if a.get("solved"):
        hud.text(f"Solved in {float(a.get('solve_time', 0.0)):.1f} s! The gate is open.",
                 w / 2, 48, size=30, align="center", shadow=True)
    else:
        hud.text("WASD to walk. Push a crate onto every green pad: anyone can push any crate.",
                 w / 2, h - 40, size=20, align="center", shadow=True)


def snapshot(e):
    if e is None:
        return None
    n = e.net
    return {"position": [round(v, 2) for v in e.transform.position], "mine": n.mine,
            "owner": n.owner, "authority": n.authority, "attributes": dict(e.attributes.items())}


def stop(entity, ctx):
    path = os.environ.get("COOP_REPORT")
    if not path:
        return
    report = {
        "me": ctx.net.me, "mode": ctx.net.mode, "players": len(ctx.net.players),
        "rtt": ctx.net.rtt, "dedicated": ctx.net.dedicated, "rounds": entity.state["rounds"],
        "game": dict(entity.attributes.items()),
        "seen_solved": entity.state["seen_solved"],
        "most_covered": entity.state["most_covered"],
        "avatars": {e.name: snapshot(e) for e in named(ctx, "Avatar ")},
        "crates": {e.name: snapshot(e) for e in named(ctx, "Crate ")},
        "lights": {e.name: snapshot(e) for e in named(ctx, "Light ")},
        "gate": snapshot(ctx.scene.find("Gate")),
    }
    with open(path, "w", encoding="utf-8") as f:
        json.dump(report, f)
