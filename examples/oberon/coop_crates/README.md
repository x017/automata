# Co-op Crates

Two to four players push crates onto pads to open the gate (ROADMAP F1d).
Made to try **Play with several players** in Oberon: nothing in it hosts or
joins, the editor does.

```
python examples/oberon/coop_crates/build_level.py   # writes level.ron and the prefabs
cargo run -p oberon --release examples/oberon/coop_crates/level.ron
```

Set the **Players** button right of Play to 2, 3 or 4 (and, if you like, a
simulated connection), then press **Play**. Oberon hosts, and a window
opens for each other player. **WASD** or the arrows walk your avatar; walk
into a crate to push it. When every player's pad has a crate on it, the
gate sinks. Played alone, you get one lane and one pad.

The **Profiler**'s Network view shows the round trips, bandwidth and
snapshot sizes while you play.

## How it works

- `scripts/game.py` runs on every machine; only the server decides. On
  `net:player_joined` (the host gets one for itself too) it gives the
  player a lane and spawns their **avatar** (`prefabs/avatar.prefab`,
  Authority Owner, `owner=player`) and a **crate** (`prefabs/crate.prefab`,
  Authority Server). When a player leaves, the engine removes their avatar
  everywhere and the script removes their crate.
- Every frame the server pushes crates out of avatars (anyone can push any
  crate), raises the **light** over each covered pad, and counts. The
  Game's synced attributes (`needed`, `covered`, `solved`, `solve_time`)
  give every machine the same HUD; the **Gate** is a server Network
  Object, so it sinks everywhere.
- `scripts/avatar.py` moves an avatar only on its owner's machine
  (`entity.net.mine`). `COOP_AUTOPILOT=push` walks it up its lane by
  itself, for tests and demos.

Oberon starts the game from environment variables the engine reads before
the scripts run, so the same works by hand:

```
AUTOMATA_NET_HOST=7777 python -c "import automata as at; at.run_scene('examples/oberon/coop_crates/level.ron')" &
AUTOMATA_NET_JOIN=127.0.0.1:7777 python -c "import automata as at; at.run_scene('examples/oberon/coop_crates/level.ron')"
```

## On a dedicated server

```
automata-cli build examples/oberon/coop_crates --target server
"examples/oberon/coop_crates/build/server/Co-op Crates/co-op-crates-server"
```

The server hosts on UDP port 7777 for up to 4 players (`build.ron`'s
`server` section) and doesn't play itself: lanes go only to those who
join, by address or from the Net Lobby-style LAN list. It logs who comes
and goes, and once everyone has left it closes the gate and resets the
score for the next group (ROADMAP F1e). Any desktop build does the same
with `--server`.

## Tests

```
pytest examples/oberon/coop_crates/tests
```

They check the committed files match `build_level.py`, solve it alone and
hosting alone, then play it as three processes over UDP, every one sending
through a simulated bad connection (100 ms each way, 2 % loss): each walks
up their lane, the server pushes the crates, and everyone sees the pads
covered and the gate open. Two more play it on a dedicated server: two
players solve it and leave, and the server starts the round over; and the
server build's game folder runs under `python -m automata.player` until a
`SIGTERM`, after which its player hears "server closed" at once. Oberon's own test
(`three_players_solve_coop_crates_over_a_bad_connection`) hosts it from
Play with the Players setting and joins with two of the engine's sessions.
