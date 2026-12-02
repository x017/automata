# Multiplayer

Play with friends over a LAN or the internet. One player **hosts** (their
game is the *server*) and the others **join** it by address. Everyone runs
the same scenes and the same scripts, and `ctx.net` tells each script who's
playing and carries messages between machines.

> **What's here so far (ROADMAP F1b to F1d):** connections, the player
> list, join and leave events, messages, objects that copy themselves to
> every machine (**Network Objects**), and Play with 2 to 4 players in
> Oberon, over a simulated bad connection if you like, with the traffic
> in the Profiler. Finding games on a LAN, dedicated servers, browser
> players, join codes and Steam come next. See the ROADMAP (F1).

Three examples:

- [Net Lobby](../../../examples/oberon/net_lobby/README.md), the smallest
  whole game: host or join, see who's there, wave.
- [Net Courtyard](../../../examples/oberon/net_courtyard/README.md):
  everyone walks their own avatar around one courtyard, with a beacon and a
  ball the server moves.
- [Co-op Crates](../../../examples/oberon/coop_crates/README.md): 2 to 4
  players push crates onto pads to open a gate. Made for Play's Players
  menu: nothing in it hosts or joins.

## Play with several players in Oberon

The **Players** button right of Play sets how many play: 1 (just you), or
2 to 4. With more than one, pressing Play

1. hosts the game in Oberon's view, on a free UDP port, as player 1;
2. opens a window for each other player once the game is up: the same
   scene as you're editing it (unsaved changes included), with its scripts
   and prefabs from the scene's folder, joining Oberon's game as players
   2, 3, 4. Their output shows in the Console as `[Player 2] ...`;
3. closes the windows when you press Stop.

The game is started before your scripts run, so a scene that gives each
player an avatar on `net:player_joined` works as it is (see [Spawning for
everyone](#spawning-for-everyone)). `ctx.net.started_for_you` is true in
such a game, and `ctx.net.host()` and `join()` do nothing until it ends.

The same menu can **simulate a connection** for everyone: Good (30 ms),
Fair (100 ms, 2% loss) or Poor (250 ms ± 50, 5% loss). The delay is added
each way, so a round trip takes about twice as long. Every window gets it
too.

### The Profiler's Network view

While a game is on, **Profiler → Network** shows its traffic:

| Row | Means |
|---|---|
| Round trip | To the host (a player), or to the slowest player (the host), in ms |
| Sent, Received | Bytes per second, all connections together |
| Snapshot | The largest Network Object update sent to one player |
| Snapshots, all | Everything the last send cost, all players together |

Next to them: everyone in the game with their round trip, and a graph of
bandwidth and round trips over the last few seconds. **Copy** puts the
figures in the clipboard.

### The same without Oberon

Oberon starts the game with environment variables that `run_scene` and
exported games read too, before the scripts' first frame:

| Variable | Does |
|---|---|
| `AUTOMATA_NET_HOST=7777` | Hosts on that port (`0`: a free one; `memory:7777`: in this process) |
| `AUTOMATA_NET_MAX_PLAYERS=4` | How many may play, with the host |
| `AUTOMATA_NET_JOIN=192.168.1.20:7777` | Joins that game |
| `AUTOMATA_PLAYER_NAME=Ann` | Your name in the player list |
| `AUTOMATA_NET_SIMULATE="latency=100ms, loss=2%"` | A simulated connection (also `jitter`, `duplicate`) |

```
AUTOMATA_NET_HOST=7777 python -c "import automata as at; at.run_scene('level.ron')" &
AUTOMATA_NET_JOIN=127.0.0.1:7777 python -c "import automata as at; at.run_scene('level.ron')"
```

## Host and join

```python
# scripts/lobby.py
def update(entity, ctx):
    if ctx.net.offline and ctx.input.just_pressed("h"):
        ctx.net.host(port=7777, max_players=4)
    if ctx.net.offline and ctx.input.just_pressed("j"):
        ctx.net.join("192.168.1.20:7777")
    if ctx.net.connected and ctx.input.just_pressed("escape"):
        ctx.net.leave()
```

- `ctx.net.host(port=7777, max_players=4, name=None)` opens the game on a
  UDP port (`0` picks a free one; `ctx.net.port` says which). `max_players`
  counts you.
- `ctx.net.join(address, name=None)` takes `"192.168.1.20:7777"`, a host
  name (`"game.example.com"`, port 7777 unless you give one) or
  `"memory:<port>"` (a game hosted with `memory=True` in the same process,
  for tests).
- `name` is the player name others see (at most 32 bytes). By default it's
  the `AUTOMATA_PLAYER_NAME` environment variable, or `"Player 2"` and so
  on.
- `ctx.net.leave()` goes back offline. When the host leaves, the game ends
  for everyone.
- `ctx.net.kick(player)` (the host only) removes a player.

Games only connect to the same game: `build.ron`'s `name` and `version`
(`ctx.net.game`) must match the host's. An older copy is turned away with
`"wrong version"`, so players can't join with a game that no longer
matches.

To play over the internet, the host's router must forward the UDP port to
the host's computer, and players join the router's public address. Join
codes that need no port forwarding come with the relay (F1g).

## Who's playing

| Member | Meaning |
|---|---|
| `ctx.net.mode` | `"offline"`, `"hosting"`, `"connecting"` (waiting for the host's answer) or `"client"` (joined) |
| `ctx.net.offline`, `.hosting`, `.connecting`, `.connected` | The same as flags. `connected` is hosting or joined |
| `ctx.net.server`, `ctx.net.client` | Whether this machine runs the game's shared state (hosting, or offline), or is in someone else's game |
| `ctx.net.me` | Your player id: 1 offline and when hosting, 0 while joining, then the id the host gave you |
| `ctx.net.players` | Everyone in the game, in id order, as `NetPlayer`s with `id`, `name`, `rtt`, `me` and `host`. Empty offline |
| `ctx.net.player(id)` | One player, or `None` |
| `ctx.net.rtt` | Seconds a message takes to the host and back (on a client) |
| `ctx.net.port` | The port you host on, or `None` offline |
| `ctx.net.bandwidth` | `(sent, received)` bytes per second |

The host is always player 1, and ids are never reused in a game. Every
machine sees the same list in the same order, so scripts can agree on
things (player 2 is blue, takes the second seat) without sending anything.
The host sees every player's `rtt`; clients see 0 for the others.

## Events

Network events arrive on channels, like your own messages
([Channels](scripting.md#channels)):

```python
def start(entity, ctx):
    ctx.subscribe("net:player_joined", lambda m: ctx.log(m.data["name"], "joined"))
    ctx.subscribe("net:player_left", lambda m: ctx.log(m.data["name"], "left:", m.data["reason"]))
    ctx.subscribe("net:disconnected", lambda m: ctx.scene.load("menu.ron"))
```

| Channel | `m.data` | When |
|---|---|---|
| `net:connected` | `{"player": id}` | You're in: hosting started, or the host let you in |
| `net:player_joined` | `{"player": id, "name": ...}` | Someone joined. Everyone gets one per player, including themselves and everyone already there, so the host can spawn each player's avatar here |
| `net:player_left` | `{"player", "name", "reason"}` | Someone left: `"left"`, `"timed out"`, `"kicked"` or `"connection error"` |
| `net:disconnected` | `{"reason": ...}` | You're offline again: `"left"`, `"server closed"`, `"kicked"`, `"timed out"`, `"no answer"`, `"full"`, `"wrong game"`, `"wrong version"`, `"connection error"`, or a sentence starting `"couldn't host"` / `"couldn't join"` (a port in use, an address that doesn't resolve) |

A player who stops answering for 5 seconds times out.

## Messages

```python
ctx.net.send("chat", {"text": "hi!"})                 # everyone, you too
ctx.net.send("shoot", {"at": (1, 2, 3)}, to="server")  # just the host
ctx.net.send("pong", to=m.sender)                      # one player
ctx.net.send("aim", {"yaw": 1.2}, reliable=False)      # every frame; the latest wins

def start(entity, ctx):
    ctx.subscribe("net:chat", lambda m: ctx.log(ctx.net.player(m.sender).name, m.data["text"]))
```

- A message sent as `name` arrives on the channel `net:<name>`, with
  `m.data` and `m.sender` (the sender's player id).
- `to` is `"all"` (the default, you included), `"others"`, `"server"` (the
  host) or a player (an id or a `NetPlayer`).
- `data` is numbers, text, `True`/`False`/`None`, and lists and dicts of
  them, at most 32 KB as JSON. Tuples arrive as lists.
- Reliable messages (the default) are resent until they arrive, and one
  sender's arrive in the order sent. `reliable=False` sends once: for
  things sent every frame, where a newer one soon follows.
- Messages arrive next frame, on the host too.

Offline you're player 1 and the server of your own game: messages to
`"all"`, `"server"` or yourself still arrive next frame. A game written for
several players runs alone without special cases.

## Shared objects

Messages are enough for a lobby. For a game, where things move, give the
things everyone should see a **Network Object** (Inspector → Add Component
→ Network Object), and the engine copies them to every machine by itself.

| Setting | What it does |
|---|---|
| **Authority** | Who simulates it. **Server**: the host's game moves it and everyone else sees it (doors, enemies, the ball). **Owner**: one player's machine moves it (their character), the server checks it and passes it on |
| **Sync Transform** | Copy where it is (on by default) |
| **Sync Velocity** | Copy how fast it's going, for smoother guesses when packets are late |
| **Sync Animation** | Copy the clip or graph state its Animation plays (on by default) |
| **Max Speed** | Owner objects: the fastest the server believes they move, in metres per second (0 = no limit). Moves faster than this are cut short, so a player can't teleport |
| **Synced attributes** | A checkbox per attribute of the entity: these copy too (a door's `open`, a player's `hp`) |

Every machine runs the same scripts on every copy, so a script asks whose
the object is before moving it:

```python
# scripts/avatar.py: on the player prefab (Authority: Owner)
def update(entity, ctx):
    if not entity.net.mine:
        return              # someone else's: the engine moves this copy
    move = ctx.input.axis("a", "d")
    x, y, z = entity.transform.position
    entity.transform.position = (x + move * 4 * ctx.time.delta, y, z)
```

`entity.net` says where an entity stands:

| | |
|---|---|
| `mine` | This machine simulates it: the server for Server objects, the owner for Owner ones. Offline, everything is `mine` |
| `id` | Its id, the same on every machine (None offline) |
| `owner` | The id of the player who owns it (the host is 1) |
| `authority` | `"server"` or `"owner"` (None offline or without a Network Object) |
| `velocity` | Its copied velocity, with Sync Velocity on |
| `networked` | Whether it's being copied |

### Objects in the scene

Network Objects placed in the scene exist on every machine already (it's
the same scene), so nothing is created: the engine matches them by name,
in order when names repeat. When a player joins, the engine checks that
their scene has the same Network Objects as the host's; if not (an older
version of the game, say) they leave with a warning, *"the host's scene
has different network objects from yours"*.

### Spawning for everyone

Only the server spawns network objects. When it spawns a prefab whose first
entity has a Network Object, the engine makes it on every machine, players
who join later included. `owner=` says who simulates an Owner object, and
`name=` names it the same everywhere:

```python
# scripts/game.py: the server gives each player an avatar
def start(entity, ctx):
    def joined(m):
        if ctx.net.server:
            player = m.data["player"]
            ctx.scene.spawn("prefabs/avatar.prefab", position=(0, 0.5, 0),
                            name=f"Avatar {player}", owner=player)
    ctx.subscribe("net:player_joined", joined)   # the host gets its own too
```

When the server despawns it, it goes everywhere. When a player leaves,
everything spawned for them goes with them, and scene objects they owned
go back to the server. A client that wants something spawned asks the
server with a message: its own spawns of network prefabs stay on its
machine, with a warning in the Console.

### What happens on the wire

- The server sends what changed about 30 times a second: only the values
  that differ from the last state each player confirmed, so an object
  standing still costs almost nothing. Players who join get everything
  as it is.
- Copies are shown 0.1 s in the past, gliding between the two states
  around that moment, so movement looks smooth whatever the packets do.
  When packets are late, a copy carries on the way it was going for up to
  a quarter of a second, then waits.
- Physics runs where the object is simulated. On other machines its copy
  follows what arrives (its body turns kinematic), so a ball bounces once,
  on the server, and everyone sees the same bounce. Character controllers
  leave copies alone.
- Messages and Network Objects use the same connection: send messages for
  events (a door opened, a goal), Network Objects for things that move.

## Try a bad connection

`ctx.net.simulate(latency=0.1, jitter=0.02, loss=0.05)` makes your
connection worse on purpose, to see the game the way players far away or
on bad Wi-Fi see it: what you send arrives 100 ms late (give or take
20 ms), and 5% of it is lost. `duplicate=` delivers a share twice.
`ctx.net.simulate()` turns it off. It applies to what this machine sends,
so call it on each. In Oberon, the Players menu does it for every player
(see above).

## Testing

Scripts that use `ctx.net` run under `run_scene` too, so tests can play a
game with several players in one process, over the in-process network
(`memory=True`), or start real processes that talk over UDP:

```python
import automata as at

def test_two_players(monkeypatch):
    guest = at.NetSession()            # stands in for another player
    def after(ctx):
        if ctx.time.frame == 5:
            guest.join("memory:39501", game="My Game", version="0.1.0")
        guest.update(1 / 60)
        guest.flush()
    at.run_scene("level.ron", headless=True, max_frames=60, update=after)
```

`at.NetSession` is the connection itself, for tools and tests: `host`,
`join`, `send`, `update(delta)` (returns the events) and `flush()`. See
the Net Lobby's tests for both kinds, the Net Courtyard's for two
processes checking each other's Network Objects, and Co-op Crates' for
three processes started with `AUTOMATA_NET_HOST` / `AUTOMATA_NET_JOIN`
over a simulated bad connection.

## Where it works

| | Hosting, joining and Network Objects |
|---|---|
| Oberon Play | ✓ (Players: 2 to 4 opens a window per extra player) |
| `run_scene` and exported desktop games | ✓ |
| Android | ✓ |
| The browser | Not yet: browsers can't use UDP. `ctx.net.host` and `join` report `net:disconnected` with a `"couldn't"` reason. WebSocket connections come with F1f |
