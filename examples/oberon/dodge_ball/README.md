# Dodge Ball

Balls roll in from the edge of the arena, aimed at you, more often and
faster as time goes on. Dodge them, or jump over them. Three hits, or a
fall off the edge, and it's over. Your best time is saved.

| Key | Action |
| --- | --- |
| W A S D or arrows | Walk |
| Space | Jump |
| R | Go again, once it's over |

```sh
oberon run          # play it (or `oberon open` and press Play)
oberon test         # the tests, headless
```

It started as `oberon new dodge_ball`. The cube and crates came out, the
camera went up (`CAMERA_OFFSET` in `scripts/player.py`), and these were
added:

| File | What it does |
| --- | --- |
| `scripts/arena.py` | Spawns the balls (`ctx.scene.spawn`, `ctx.random`), counts lives and time, the HUD, the best time (`ctx.save`), starting over |
| `prefabs/ball.prefab` | A red sphere with `scripts/ball.py` |
| `scripts/ball.py` | Rolls along its `velocity` attribute, despawns past the edge, and tells the arena when it hits (`ctx.publish`) |
| `tests/test_arena.py` | The game ends, R starts over, balls roll straight, falling costs a life, the best time is saved |

Things to try: change `GAP`, `SPEED` and `RAMP` at the top of
`scripts/arena.py`, give the player a fourth life, or make some balls
bigger and slower (a second prefab).
