# Net Lobby

Host a game or join one, find games on your network, see who's there, and
wave: the smallest multiplayer project, built on `ctx.net` (ROADMAP F1b,
F1e, F1g).

```
python examples/oberon/net_lobby/build_level.py        # writes level.ron
cargo run -p oberon --release examples/oberon/net_lobby/level.ron
```

Press **Play**, then:

| Key | Does |
|---|---|
| **H** | Host a game on the Lobby's `port` (7777) |
| **R** | With a relay: host through it, and show the join code |
| **J** | Join the game at the Lobby's `address` (`127.0.0.1:7777`) |
| **L** | Leave |
| **1** / **2** / **3** | Offline: join that game on your network. In a game: wave, cheer, laugh |

To try it on one machine, play the scene in Oberon and host (H), then run a
second copy that joins:

```
LOBBY_JOIN=127.0.0.1:7777 LOBBY_NAME=Bo python -c "import automata as at; at.run_scene('examples/oberon/net_lobby/level.ron')"
```

On a LAN you don't need the address: while offline, the lobby lists the
games hosted on your network, with their players and ping, and **1**-**3**
join one. (The host may need to allow UDP port 7777 through its firewall.)
A game elsewhere is joined by address: set the Lobby's `address` attribute
and press **J**. Both copies must be the same game: `build.ron`'s `name`
and `version` match; another version is listed but can't be joined.

Over the internet, try a **join code**: run a relay (`automata-cli relay`,
here on your machine), and start the lobby with it:

```
automata-cli relay &
AUTOMATA_NET_RELAY=127.0.0.1 LOBBY_HOST=relay python -c "import automata as at; at.run_scene('examples/oberon/net_lobby/level.ron')"
```

The host's HUD shows a code like `ABCD-12`; a second copy joins with it:

```
AUTOMATA_NET_RELAY=127.0.0.1 LOBBY_JOIN=ABCD-12 LOBBY_NAME=Bo python -c "import automata as at; at.run_scene('examples/oberon/net_lobby/level.ron')"
```

A real game puts the relay's address in `build.ron` (`relay:
"relay.example.com"`) instead.

## How it works

Everything is in `scripts/lobby.py`, and every machine runs it:

- **H** calls `ctx.net.host(port=7777, max_players=4)` and **J**
  `ctx.net.join(address)`.
- Offline, the HUD lists `ctx.net.lan_games`. Reading it starts a search:
  the game asks the network who's hosting this game (on ports 7777 to
  7786) about once a second, and the list keeps up to date until you stop
  reading it or join. **1**-**3** pass an entry to `ctx.net.join`.
- `net:player_joined` and `net:player_left` add lines to the chat log.
  Every machine gets them, for every player, itself included.
- Each machine raises one seat per player in `ctx.net.players`. The list is
  in id order and the host is player 1, so everyone raises the same seats
  without sending anything.
- **1**-**3** call `ctx.net.send("emote", {"kind": "wave"})`, which goes to
  everyone (the sender too). `ctx.subscribe("net:emote", ...)` receives it
  with `m.sender`, and hops that player's seat.

What players see of each other's *objects* (moving avatars, crates) is
replication, which comes next (F1c).

For tests and headless hosts, the Lobby's `auto_host`, `auto_join` and
`auto_wave` attributes (or the `LOBBY_HOST`, `LOBBY_JOIN` and `LOBBY_WAVE`
environment variables) start it without keys, `LOBBY_FIND=1` joins the
first game found on the network, and `LOBBY_REPORT=<file>` writes what
happened when the scene stops.

```
pytest examples/oberon/net_lobby/tests
```

The tests play the lobby alone, against a raw `automata.NetSession` in the
same process, and as two processes over UDP: joining by address, finding
the host with a LAN search, over a WebSocket, and meeting through a relay
with a join code.
