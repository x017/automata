# Net Arena

A small competitive shooting gallery: movement the server checks, shots it
judges fairly, and a lantern only sent to players nearby (ROADMAP F1i).

```
python examples/oberon/net_arena/build_level.py   # writes level.ron and the prefab
cargo run -p oberon --release examples/oberon/net_arena/level.ron
```

Set the **Players** button right of Play to 2 (and a simulated connection,
to feel it), then press **Play**. Or press **H** to host and run a second
copy that joins:

```
ARENA_JOIN=127.0.0.1:7777 ARENA_NAME=Bo python -c "import automata as at; at.run_scene('examples/oberon/net_arena/level.ron')"
```

| Key | Does |
|---|---|
| **H** / **J** / **L** | Host on port 7777 / join `127.0.0.1:7777` / leave |
| **WASD** / arrows | Walk |
| **Space** | Shoot at the drone |

## How it works

- **Avatars** (`prefabs/avatar.prefab`): a Character Controller and a
  Network Object with Authority **Predicted**. `scripts/avatar.py` sets
  only `character_velocity`, and only on its owner's machine. The engine
  sends that to the server, which walks the avatar (into the **Pillar**,
  not through it, and no faster than Max Speed 5), while the owner's
  machine walks it at once and corrects itself when the server disagrees.
- The **Drone** (Authority Server) sweeps 5 m either way every 3 s. Players
  see it 0.1 s or so in the past, so a shot that looked right on their
  screen would miss where the drone is *now*. `scripts/game.py` (on the
  server) checks the shot started near the shooter, then casts
  `ctx.physics.raycast(..., at=m.sender)`: against where the drone was on
  their screen. Scores are synced attributes of the avatars that only the
  server changes.
- The **Lantern** (Range 6) is only sent to players with their avatar
  within 6 m: walk to the far corner to see it bob. Elsewhere its
  `entity.net.relevant` is False.

## Tests

```
pytest examples/oberon/net_arena/tests
```

They check the committed files match `build_level.py`, play hosting alone,
then start two processes that talk over UDP, the guest through a simulated
60 ms connection: the guest walks into the pillar (and both machines stop
it at the same place), shooting the drone where it sees it all the while.
The server scores at least three in four of those shots (each checked
where the drone was on the guest's screen, it would score far fewer
checking where the drone is now), and the guest never gets the lantern.
