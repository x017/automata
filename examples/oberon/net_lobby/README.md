# Net Lobby

Host a game or join one, see who's there, and wave: the smallest
multiplayer project, built on `ctx.net` (ROADMAP F1b).

```
python examples/oberon/net_lobby/build_level.py        # writes level.ron
cargo run -p oberon --release examples/oberon/net_lobby/level.ron
```

Press **Play**, then:

| Key | Does |
|---|---|
| **H** | Host a game on the Lobby's `port` (7777) |
| **J** | Join the game at the Lobby's `address` (`127.0.0.1:7777`) |
| **L** | Leave |
| **1** / **2** / **3** | Wave, cheer, laugh |

To try it on one machine, play the scene in Oberon and host (H), then run a
second copy that joins:

```
LOBBY_JOIN=127.0.0.1:7777 LOBBY_NAME=Bo python -c "import automata as at; at.run_scene('examples/oberon/net_lobby/level.ron')"
```

On a LAN, set the Lobby's `address` attribute to the host's address (the
host may need to allow UDP port 7777 through its firewall). Both copies
must be the same game: `build.ron`'s `name` and `version` match.

## How it works

Everything is in `scripts/lobby.py`, and every machine runs it:

- **H** calls `ctx.net.host(port=7777, max_players=4)` and **J**
  `ctx.net.join(address)`.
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
environment variables) start it without keys, and `LOBBY_REPORT=<file>`
writes what happened when the scene stops.

```
pytest examples/oberon/net_lobby/tests
```

The tests play the lobby alone, against a raw `automata.NetSession` in the
same process, and as two processes over UDP.
