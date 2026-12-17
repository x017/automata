# Net Courtyard

Everyone walks their own avatar around one courtyard: the engine copies
**Network Objects** to every machine (ROADMAP F1c).

```
python examples/oberon/net_courtyard/build_level.py   # writes level.ron and the prefab
cargo run -p oberon --release examples/oberon/net_courtyard/level.ron
```

Press **Play**, then:

| Key | Does |
|---|---|
| **H** | Host a game on the Game's `port` (7777) |
| **J** | Join the game at the Game's `address` (`127.0.0.1:7777`) |
| **WASD** / arrows | Walk your avatar |
| **L** | Leave |

To try it on one machine, play the scene in Oberon and host (H), then run a
second copy that joins:

```
COURTYARD_JOIN=127.0.0.1:7777 COURTYARD_NAME=Bo python -c "import automata as at; at.run_scene('examples/oberon/net_courtyard/level.ron')"
```

## How it works

Three kinds of Network Object, each a different way to share:

- **Avatars** (`prefabs/avatar.prefab`, Authority **Owner**, Max Speed 6).
  `scripts/game.py` runs on every machine, but only the server spawns: on
  `net:player_joined` (which it gets for itself too) it calls
  `ctx.scene.spawn("prefabs/avatar.prefab", name=f"Avatar {player}",
  owner=player)`. The engine makes the avatar on every machine, players
  who join later included, and removes it everywhere when its player
  leaves. `scripts/avatar.py` moves an avatar only when `entity.net.mine`;
  the other copies glide along 0.1 s behind. Its `steps` attribute is
  synced: the owner counts, everyone sees.
- The **Beacon** (in the scene, Authority **Server**). Only the server's
  `scripts/beacon.py` moves it (`entity.net.mine` is true there, and
  offline), and its `laps` attribute counts up on every machine.
- The **Ball** (in the scene, Authority **Server**, Sync Velocity). A
  physics body: it falls and bounces on the server, and the other
  machines' copies follow what arrives (their bodies turn kinematic).

Nothing in the scripts sends positions: the engine sends what changed about
30 times a second.

## Tests

```
pytest examples/oberon/net_courtyard/tests
```

They check the committed files match `build_level.py`, play offline and
hosting alone, then start two processes that talk over UDP: the host and a
guest each walk their avatar somewhere, and each sees the other's arrive.
Oberon's own test (`net_courtyard_replicates_from_play`) hosts it in Play
and joins with the engine's replicator.
