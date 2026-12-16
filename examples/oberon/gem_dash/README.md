# Gem Dash

The finished game from the tutorial
[Your first game in 30 minutes](../../../docs/wiki/tutorials/first-game.md).
Collect the five gems before 30 seconds run out, then press R to play
again.

| Key | Action |
| --- | --- |
| W A S D or arrows | Walk |
| Space | Jump |
| R | Play again, once the game is over |

```sh
oberon run          # play it (or `oberon open` and press Play)
oberon test         # the tests, headless
```

| File | What it does |
| --- | --- |
| `level.ron` | The yard from `oberon new`, the player a little faster, and a `Game` entity |
| `prefabs/gem.prefab` | One gem: a small green cube with `scripts/gem.py` |
| `scripts/gem.py` | Bobs and spins; collected when the player comes close |
| `scripts/game.py` | Spawns the gems, counts down, shows the HUD, wins, loses and starts over |
| `scripts/player.py` | The player from `oberon new`, unchanged |
| `tests/test_game.py` | Walks into a gem, and lets the clock run out |

Everything except this README is exactly what the tutorial makes. CI
follows the tutorial from `oberon new` and checks the result against these
files (`scripts/check_tutorial.py`), so change both together.
