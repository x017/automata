# Multiplayer

Play with friends over a LAN or the internet. One player **hosts** (their
game is the *server*) and the others **join** it, by picking it from the
games on their network, by address, with a short **join code** through
a relay, or through **Steam** (lobbies, friends and invites). A game can
also run on a
**dedicated server**: a headless copy that hosts without playing. Everyone runs
the same scenes and the same scripts, and `ctx.net` tells each script who's
playing and carries messages between machines.

> **What's here so far (ROADMAP F1b to F1i):** connections, the player
> list, join and leave events, messages, objects that copy themselves to
> every machine (**Network Objects**), Play with 2 to 4 players in Oberon,
> over a simulated bad connection if you like, with the traffic in the
> Profiler, finding games on the LAN, dedicated servers
> (`automata-cli build --target server`), players in a web browser, and
> join codes through a relay you run (`automata-cli relay`), and Steam
> lobbies, invites and networking, and for competitive games, movement
> the server checks, fair hit checks and objects sent only to players
> nearby. See the ROADMAP (F1).

Four examples:

- [Net Lobby](../../../examples/oberon/net_lobby/README.md), the smallest
  whole game: host, or join a game it found on your network, see who's
  there, wave.
- [Net Courtyard](../../../examples/oberon/net_courtyard/README.md):
  everyone walks their own avatar around one courtyard, with a beacon and a
  ball the server moves.
- [Co-op Crates](../../../examples/oberon/coop_crates/README.md): 2 to 4
  players push crates onto pads to open a gate. Made for Play's Players
  menu: nothing in it hosts or joins. It also runs as a dedicated server.
- [Net Arena](../../../examples/oberon/net_arena/README.md): a small
  competitive shooting gallery. Avatars the server walks (Predicted),
  shots it checks against what each shooter saw, and a lantern only sent
  to players nearby.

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
| `AUTOMATA_NET_DEDICATED=1` | With `AUTOMATA_NET_HOST`: hosts as a dedicated server |
| `AUTOMATA_NET_SERVER_NAME="Ann's server"` | The dedicated server's name in LAN lists |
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
  UDP port (`0` picks a free one; `ctx.net.port` says which), and on the
  same TCP port for [players in a web browser](#players-in-a-web-browser).
  `max_players` counts you.
- `ctx.net.join(address, name=None)` takes `"192.168.1.20:7777"`, a host
  name (`"game.example.com"`, port 7777 unless you give one),
  `"memory:<port>"` (a game hosted with `memory=True` in the same process,
  for tests) or a WebSocket URL (`"ws://game.example.com:7777"`,
  `"wss://game.example.com"`; see below).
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
the host's computer, and players join the router's public address (or
run a [dedicated server](#dedicated-servers) somewhere with a public
address). Join codes that need no port forwarding come with the relay
(F1g).

## Find games on your network

On a LAN nobody needs to type an address. `ctx.net.lan_games` lists the
games of this game hosted on the local network:

```python
def update(entity, ctx):
    if not ctx.net.offline:
        return
    for i, game in enumerate(ctx.net.lan_games[:9]):
        what = "full" if game.full else f"{game.players}/{game.max_players}"
        ctx.hud.text(f"{i + 1}. {game.name} ({what})", 40, 80 + 30 * i, size=22)
        if ctx.input.just_pressed(str(i + 1)) and game.compatible and not game.full:
            ctx.net.join(game)
```

- Each entry is a `LanGame` with `name` (the host's player name, or a
  dedicated server's name), `address`, `players`, `max_players`, `full`,
  `dedicated`, `compatible` and `ping` (seconds it took to answer).
  `ctx.net.join` takes the entry or its `address`.
- Games of another version are listed with `compatible=False` (joining
  them is refused with `"wrong version"`), so players can see they need to
  update. Games of your version come first, then by name.
- **Reading the list is what searches.** The first read while offline
  starts asking the network, and the list fills within a second and keeps
  up to date: a game that closes drops off after a few seconds. The search
  stops about three seconds after scripts stop reading the list, and when
  you host or join. `ctx.net.search_lan()` and `ctx.net.stop_lan_search()`
  do it by hand, and `search_lan(memory=True)` looks at games hosted with
  `memory=True` in this process (for tests).

How it works: about once a second the game broadcasts a small question
(which game, which version) on UDP ports 7777 to 7786, and every host of
the same game on one of those ports answers with its name and player
count. So host on a port in that range to be found (7777, the default,
is). A firewall must let the port through on the host; Windows asks the
first time a game hosts. Searching works between computers on one network
(the same Wi-Fi or switch), not across the internet. On Android, the
player holds a Wi-Fi multicast lock while the game is in front, since some
phones otherwise drop the broadcasts a hosting phone needs to hear.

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
| **Authority** | Who simulates it. **Server**: the host's game moves it and everyone else sees it (doors, enemies, the ball). **Owner**: one player's machine moves it (their character), the server checks it and passes it on. **Predicted**: the server moves it from its owner's inputs, and the owner's machine moves it at once too, correcting itself when the server disagrees (a competitive game's character; see [Competitive games](#competitive-games)) |
| **Sync Transform** | Copy where it is (on by default) |
| **Sync Velocity** | Copy how fast it's going, for smoother guesses when packets are late |
| **Sync Animation** | Copy the clip or graph state its Animation plays (on by default) |
| **Max Speed** | Owner and Predicted objects: the fastest the server believes they move, in metres per second (0 = no limit). Moves faster than this are cut short, so a player can't teleport |
| **Range** | Only send it to players with something of theirs (their avatar, say) within this many metres (0 = everyone, always). See [Only what's nearby](#only-whats-nearby) |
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
| `mine` | This machine simulates it: the server for Server objects, the owner for Owner and Predicted ones. Offline, everything is `mine` |
| `id` | Its id, the same on every machine (None offline) |
| `owner` | The id of the player who owns it (the host is 1) |
| `authority` | `"server"`, `"owner"` or `"predicted"` (None offline or without a Network Object) |
| `velocity` | Its copied velocity, with Sync Velocity on |
| `relevant` | False while the server isn't sending it here because it's out of range (it waits where it was last seen) |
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
- Snapshots are small: positions travel to the millimetre, rotations
  packed in a few bytes (under 0.2° off), velocities to the cm/s, and
  numbers in as few bytes as they need. A moving object costs about 20
  bytes a snapshot.

### The weather

The server's weather is everyone's. When the server changes it (with
`ctx.weather.set`, a cutscene's Weather cue, or a keyframe clip), every
player's sky fades the same way, and a player who joins mid-fade starts
where the fade has got to. Lightning strikes when the server's does, at the
same bearing and distance from each player's camera, so the flash and the
thunder's delay agree for everyone. Gusts follow the server's clock.

On the players' machines the weather can't be changed. `ctx.weather.set`
does nothing there, and the Console says so once. Reading `ctx.weather`
works everywhere. Change the weather in a script that checks
`ctx.net.server`:

```python
def update(entity, ctx):
    if ctx.net.server and ctx.time.elapsed > 60 and ctx.weather.preset == "clear":
        ctx.weather.set("storm", fade=20)    # every player sees it roll in
```

Leaving the game hands the weather back to the player.

## Competitive games

Owner authority trusts each player about their own avatar (the server only
cuts off moves faster than Max Speed). That's right for co-op, but in a
competitive game a player could still slide through walls. Three things
make it fair:

### Predicted: the server walks every avatar

Give the avatar a **Character Controller** and set its Network Object's
Authority to **Predicted**. Its owner's script sets only how it wants to
move, `character_velocity`, exactly as offline:

```python
# scripts/avatar.py: on the player prefab (Authority: Predicted)
def update(entity, ctx):
    if not entity.net.mine:
        return
    x = ctx.input.axis("a", "d")
    z = ctx.input.axis("w", "s")
    entity.character_velocity = (x * 4, -2, z * 4)
```

The engine sends that to the server about 60 times a second (each input
with its frame's length), never the position. The server walks the avatar
through its Character Controller, so it meets every wall, step and slope
there; frames longer than 0.1 s, more time than really passed, or walking
faster than Max Speed are cut down. On the owner's machine the engine
walks it at once too, so there's no delay to pressing a key. When the
server's state comes back it starts from there and replays the inputs the
server hadn't done yet. A small difference is smoothed out over a few
frames; a big one (more than 1.5 m) jumps. Everyone else sees it glide
along like any other copy. The host's own avatar just moves.

`automata-cli build` warns about a Predicted Network Object without a
Character Controller.

### Fair hit checks

Other players' copies are shown a little in the past (0.1 s, plus the time
the update took to arrive), so a player aiming at a running enemy aims
where it *was*. Let the server judge shots, and ask it to look where the
shooter looked with `at=`:

```python
# scripts/gun.py: the player asks...
ctx.net.send("shot", {"from": eye, "dir": aim}, to="server")

# scripts/game.py: ...and the server checks
def shot(m):
    shooter = ctx.scene.find(f"Avatar {m.sender}")
    hit = ctx.physics.raycast(m.data["from"], m.data["dir"], 60,
                              ignore=shooter, at=m.sender)
    if hit and hit.entity.name.startswith("Avatar "):
        hit.entity.attributes["hp"] -= 10
```

With `at=` (a player, their id, or an entity they own), the server puts
every Network Object (and its children) back where it was on that
player's screen, up to half a second ago, for that ray. Elsewhere, or for
the host's own shots, `at=` changes nothing. Check the shot starts near the
shooter, too (Net Arena allows 2.5 m).

### Only what's nearby

In a big level each player only needs what's near them. A Network Object
with a **Range** is sent only to players with something of theirs within
that many metres; others stop getting its updates, and their copy waits
where they last saw it with `entity.net.relevant` False. It comes back up
to date as soon as they're near again. Players who own nothing (still in
a menu, say) get everything; so does the server, which has it all anyway.
Leave Range at 0 for anything everyone must always see, like the score.

## Dedicated servers

A dedicated server is the game running without a window, sound or a
player: it hosts and runs the shared state (Network Objects, the score,
the server's scripts) for players who all join it. Use one to keep a game
up around the clock, to give every player the same lag, or to put it on a
machine with a public address so nobody forwards a port.

Build one with the CLI:

```
automata-cli build --target server
```

It uses the Linux player, so it runs on any x86-64 Linux machine or
container. In `build/server/<Name>/` you get:

| File | |
|---|---|
| `<name>-server` | The server. Runs until Ctrl+C or `SIGTERM`, logging to the terminal |
| `game/`, `runtime/` | The game and Python, as in the Linux build |
| `Dockerfile` | `docker build -t my-game-server . && docker run -p 7777:7777/udp -p 7777:7777/tcp my-game-server` |
| `<name>-server.service` | A systemd unit, for a server installed in `/opt/<name>-server` |
| `README.txt` | How to run it, for whoever runs the machine |

and `<Name>-<version>-server-linux-x86_64.tar.gz` with all of it. The
settings come from `build.ron`:

```ron
server: (
    port: 7777,        // UDP, and TCP for web browsers
    max_players: 8,    // players, not counting the server
    name: "",          // in LAN lists; "" means "<Name> server"
),
```

`--port`, `--max-players` and `--name` on the server's command line, or
the `AUTOMATA_NET_HOST`, `AUTOMATA_NET_MAX_PLAYERS` and
`AUTOMATA_NET_SERVER_NAME` environment variables, override them
(environment first). Players join it by address, or pick it from
`ctx.net.lan_games`, where it's listed with `dedicated=True`.

Any desktop build is a server too: `./My Game --server` (or the
`AUTOMATA_NET_DEDICATED=1` environment variable with `AUTOMATA_NET_HOST`)
runs it headless as a dedicated server. In a script,
`ctx.net.host(port, max_players, name="Ann's server", dedicated=True)`
does the same from a running game.

What scripts see on a dedicated server:

- `ctx.net.dedicated` and `ctx.net.server` are `True`, `ctx.net.me` is 1
  (the server's id), and `ctx.net.players` lists only those who joined:
  the server isn't a player and gets no `net:player_joined` for itself.
  A game that spawns an avatar per joining player (`net:player_joined` on
  the server) therefore gives the server none, with no changes.
- `max_players` counts players only.
- Scripts run every frame as usual, at the game's frame rate, with no
  window: `ctx.hud` and sounds do nothing, and `ctx.log` and `print` go to
  the terminal (`docker logs`, `journalctl`).
- When the last player leaves, the server keeps running; a game that
  wants a fresh round for the next group starts one then. Co-op Crates
  does (see its `game.py`).

## Players in a web browser

A browser can't send UDP, so a game exported for the web
(`automata-cli build --target web`) joins over a **WebSocket**, and every
host listens for those too: on the same port number, over TCP. Nothing
changes in scripts. `ctx.net.join("game.example.com:7777")` works in the
browser as it does on desktop, and browser players are players like any
other: same events, same messages, same Network Objects, on the same
server as desktop and phone players.

- **Hosting** happens on desktop, Android or a
  [dedicated server](#dedicated-servers). A browser can only join.
  `ctx.net.host` there reports `net:disconnected` with a `"couldn't host"`
  reason, and LAN searches find nothing (browsers can't broadcast).
- **Addresses.** In the browser, `"host:port"` becomes `ws://host:port`, or
  `wss://host:port` on an HTTPS page. Give a URL yourself when the server
  is behind a proxy: `ctx.net.join("wss://game.example.com")`.
- **Links that join.** Opening the game's page with
  `?join=game.example.com:7777&name=Ann` joins that server as the game
  starts (as `AUTOMATA_NET_JOIN` and `AUTOMATA_PLAYER_NAME` do on
  desktop). Players can share it like an invite.
- **Firewalls.** Let the TCP port through as well as the UDP one. A plain
  web request to it (`curl http://your.server:7777/`) answers with a line
  saying it's an AUTOMATA game server, so you can check it's reachable.
- **Leaving.** When a browser player closes the tab, the server sees them
  leave at once (`net:player_left` with `"left"`) rather than after the
  time-out.

### `wss://`: a game on itch.io (or any HTTPS page)

A page served over HTTPS may only open *secure* WebSockets (`wss://`).
itch.io, GitHub Pages and most hosts serve HTTPS, so a game there can't
reach `ws://your.server:7777`. The browser refuses and the game gets
`net:disconnected` with `"... an HTTPS page can only reach wss://
servers"`. The fix is a TLS proxy in front of the server, with a domain
name and a certificate. [Caddy](https://caddyserver.com) gets the
certificate by itself:

1. Point a domain at the server's machine (an `A` record such as
   `game.example.com`).
2. Run the game server as usual (on port 7777), and Caddy beside it:

   ```
   caddy reverse-proxy --from game.example.com --to localhost:7777
   ```

   or, in a `Caddyfile`:

   ```
   game.example.com {
       reverse_proxy localhost:7777
   }
   ```

   Caddy passes WebSockets through as they are. Open TCP ports 80 and 443
   for it (80 is only for getting the certificate) and UDP 7777 for
   desktop players. TCP 7777 can stay closed to the outside now.
3. In the game, browser players join `"wss://game.example.com"` and desktop
   players `"game.example.com:7777"`:

   ```python
   import sys

   if sys.platform == "emscripten":  # in the browser (Pyodide)
       ctx.net.join("wss://game.example.com")
   else:
       ctx.net.join("game.example.com:7777")
   ```

   Or always pass the `wss://` URL to browsers through the page link:
   `https://you.itch.io/my-game?join=wss://game.example.com`.
4. Upload the web build's zip to itch.io as an HTML game ("This file will
   be played in the browser"), as for any web build.

With nginx instead, the server block needs the upgrade headers:

```
location / {
    proxy_pass http://127.0.0.1:7777;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_read_timeout 1h;
}
```

On a page served over plain `http://` (`automata-cli serve` while you
work, or a LAN), `ws://` works directly and needs no proxy.

## Join codes: no ports to open

Joining by address over the internet only works if the host opened a port
on their router (port forwarding), which most players can't or won't do.
A **relay** gets around that: it's a small server that the host and the
players all connect *out* to, and it passes their packets between them.
The host gets a short **join code** from it, like `ABCD-12`, and tells it
to friends, who type it in. Nobody opens anything.

AUTOMATA doesn't run a public relay: you run one for your game, on any
machine everyone can reach (a $5 VPS is plenty):

1. Start it there. It listens on UDP and, for browser players, TCP, both
   on port 7778:

   ```
   automata-cli relay            # or: automata-cli relay --port 9000
   ```

   It prints a line each time a game opens or closes, and runs until
   Ctrl+C. Open UDP and TCP 7778 in the machine's firewall. To keep it
   running, a systemd unit (`/etc/systemd/system/automata-relay.service`,
   then `systemctl enable --now automata-relay`) does:

   ```ini
   [Unit]
   Description=AUTOMATA relay
   After=network-online.target

   [Service]
   ExecStart=/usr/local/bin/automata-cli relay --port 7778
   DynamicUser=yes
   Restart=always

   [Install]
   WantedBy=multi-user.target
   ```
2. Put its address in the game's `build.ron` (port 7778 unless you give
   one; exports copy it into `game.json`):

   ```ron
   BuildConfig(
       name: "My Game",
       version: "1.0",
       relay: "relay.example.com",
   )
   ```
3. Host through it and show the code; join with a code:

   ```python
   # scripts/lobby.py
   def update(entity, ctx):
       if ctx.net.offline and ctx.input.just_pressed("h"):
           ctx.net.host(max_players=4, relay=True)
       if ctx.net.code:  # a frame or two after hosting
           ctx.hud.text(f"Join code: {ctx.net.code}", 24, 32)

   def join_with(ctx, code):       # what the player typed
       ctx.net.join(code)          # "ABCD-12", "abcd12" or "abcd 12"
   ```

Everything else is as when joining by address: the same events, messages
and Network Objects, and players must have the same game and version.

- **Codes** are four letters and two digits. They never use `I` or `O`
  (they look like `1` and `0`). A code is good while the host's game
  lasts; hosting again gives a new one. A code nobody hosts ends in
  `net:disconnected` with `"couldn't connect: no game has that code…"`.
- **Another relay** for one call: `ctx.net.host(relay="relay2.example.com")`,
  or `ctx.net.join("ABCD-12@relay2.example.com")`. The
  `AUTOMATA_NET_RELAY` environment variable stands in for `build.ron`'s
  (to try a game against a relay on your own machine:
  `AUTOMATA_NET_RELAY=127.0.0.1`), and `AUTOMATA_NET_HOST=relay` hosts
  through it as the game starts.
- **Browsers** join with codes too, over a WebSocket to the relay's TCP
  port (a page link: `?join=ABCD-12`, or `?join=ABCD-12&relay=…` for
  another relay). On a plain `http://` page that just works. On an HTTPS
  page (itch.io) the WebSocket must be `wss://`, so put Caddy in front of
  the relay as in [the `wss://` guide](#wss-a-game-on-itchio-or-any-https-page)
  (`caddy reverse-proxy --from relay.example.com --to localhost:7778`)
  and give browsers that URL, while desktop and phones keep the UDP
  address:

  ```python
  import sys

  relay = "wss://relay.example.com" if sys.platform == "emscripten" else "relay.example.com"
  ctx.net.join(f"{code}@{relay}")
  ```
- **If the relay goes away,** the host's game ends with
  `net:disconnected` (`"lost the relay at …"`), and its players' with
  `"server closed"`. If it can't be reached at all, hosting ends at once
  with `"couldn't host: the relay at … didn't answer"`.
- **What the relay sees:** who's connected, and how much they send. It
  forwards packets without reading them; the game's own handshake still
  runs end to end, so it can't put players of another game in yours.
  Each relay takes up to 4096 games of up to 256 players. A host silent
  for 15 seconds is dropped.
- **Latency:** every packet takes a detour through the relay, so pick a
  machine near your players.

## Steam: lobbies, friends and invites

A game on Steam can go over **Steam networking** instead of a port or a
relay. Steam carries the packets, peer to peer when it can and through
Valve's relays when it can't. They're encrypted, and nobody opens a port
or runs a server. The host's game also gets a **Steam lobby**: friends
see it in the game's lobby list and in their friends list ("Join Game"),
and the host can invite them through the overlay.

It works in an exported desktop game started with Steam running, set up
as in [Steam](steam.md#set-up) (an app ID in `build.ron` and the
Steamworks SDK). The scripts are the same as for any other game:

```python
# scripts/lobby.py
def update(entity, ctx):
    net = ctx.net
    if net.offline:
        if net.steam and ctx.input.just_pressed("h"):
            net.host(steam=True, max_players=4)    # a lobby for friends
        for i, lobby in enumerate(net.steam_lobbies[:9]):
            ctx.hud.text(f"{i + 1}: {lobby.name} ({lobby.players}/{lobby.max_players})",
                         24, 80 + 30 * i)
            if ctx.input.just_pressed(str(i + 1)) and lobby.compatible and not lobby.full:
                net.join(lobby)
    elif net.lobby and ctx.input.just_pressed("i"):
        net.invite()                                # the overlay's invite dialog

def start(entity, ctx):
    # A friend's invite accepted in Steam: the game joins it by itself.
    ctx.subscribe("net:invite", lambda m: ctx.log(f"joining {m.data['name']}'s game"))
```

- **`ctx.net.steam`** says whether games can go over Steam here. It's
  False in Oberon's Play, the browser, Android, and a game Steam didn't
  start. `host(steam=True)` and joining a lobby there end at once in
  `net:disconnected`, with the reason (`"couldn't host on Steam: …"`).
- **`host(steam=...)`**: `True` or `"friends"` makes a lobby that friends
  can find. `"public"` lets everyone playing the game see it, `"private"`
  is by invite only, and `"invisible"` isn't listed at all. Players play
  under their Steam names unless you give `name=`. `steam=` doesn't go
  with `relay=` or `dedicated=` (a dedicated server isn't anyone's Steam
  account).
- **`ctx.net.lobby`** is the lobby's ID once Steam has made it (a frame
  or so after hosting) or once you're in it.
- **`ctx.net.steam_lobbies`** lists this game's lobbies as `SteamLobby`
  entries: `id`, `name` (the host's), `players`, `max_players`, `version`,
  `compatible` and `full`, with your version first. As with `lan_games`,
  reading it while offline asks Steam, every few seconds, until you stop
  reading it or host or join. `search_steam_lobbies()` and
  `stop_steam_lobby_search()` do it by hand.
- **`join(...)`** takes a `SteamLobby`, `"lobby:<id>"`, or
  `"steam:<steam id>"` to join a friend's game straight from their 64-bit
  Steam ID, with no lobby needed.
- **Invites.** `ctx.net.invite()` opens the overlay's invite dialog (it
  returns False without a lobby). When a player accepts an invite, or
  clicks "Join Game" in the friends list, the game gets `net:invite`
  (`{"lobby", "friend", "name"}`) and joins the lobby if it's offline. If
  the game wasn't running, Steam starts it with `+connect_lobby <id>`, and
  the same happens on its second frame, once the scripts have subscribed.
- **`AUTOMATA_NET_HOST=steam`** hosts over Steam as the game starts.
- Everything else is as for any other game: events, messages, Network
  Objects, and the same game and version to join.

Under the hood this uses `ISteamMatchmaking` for lobbies and
`ISteamNetworkingMessages` for the packets, through the same `steam_api`
library as achievements. The tests run against a fake `steam_api`
(`crates/automata-python/tests/python/fake_steam/`), whose players meet
in a shared folder and talk over UDP on one machine. To try a game with
it, see `test_steam.py`.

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
`join`, `send`, `update(delta)` (returns the events) and `flush()`.
`at.NetRelay(port)` is a relay in the test's process (`memory=True`: on
the in-process network); call its `update()` while the game runs.
The Net Lobby's tests run a host and a guest as two processes that meet
through one with a join code. See
the Net Lobby's tests for both kinds, the Net Courtyard's for two
processes checking each other's Network Objects, and Co-op Crates' for
three processes started with `AUTOMATA_NET_HOST` / `AUTOMATA_NET_JOIN`
over a simulated bad connection, and two players on a dedicated server.
Net Arena's tests walk a predicted avatar into a pillar over a slow
connection and check the server scores the shots its player saw hit.
The Net Lobby's tests also find a host with a LAN search over UDP, and
`search_lan(memory=True)` does the same inside one process.

## Where it works

| | Hosting, joining and Network Objects | Finding LAN games | Join codes | Dedicated server | Steam |
|---|---|---|---|---|---|
| Oberon Play | ✓ (Players: 2 to 4 opens a window per extra player) | ✓ | ✓ | `ctx.net.host(..., dedicated=True)` | |
| `run_scene` and exported desktop games | ✓ | ✓ | ✓ | ✓ (`--server`) | ✓ (started by Steam, or after `steam.init`) |
| `automata-cli build --target server` | | | | ✓ (x86-64 Linux, Docker, systemd) | |
| Android | ✓ | ✓ | ✓ | | |
| The browser | Joining, over WebSockets ([see above](#players-in-a-web-browser)). Hosting reports `net:disconnected` | | Joining | | |
