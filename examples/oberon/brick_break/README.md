# Brick Break

The classic, in 2D. Keep the ball in play with the paddle and break every
brick for the next level, where the ball is a little faster. Lose it three
times and the game is over. Your best score is saved.

| Key | Action |
| --- | --- |
| A / D or ← / → | Move the paddle |
| Space | Launch the ball |
| R | Play again, once it's over |

```sh
oberon run          # play it (or `oberon open` and press Play)
oberon test         # the tests, headless
```

It started as `oberon new brick_break --template 2d`. The tilemap and the
player came out, and the camera stays still. Every shape is a plain
coloured sprite with no picture, and nothing uses the physics engine: the
ball's script does its own bouncing, which is about 30 lines.

| File | What it does |
| --- | --- |
| `level.ron` | Three walls, the paddle, the ball, the `Game` entity and a camera |
| `scripts/paddle.py` | Slides with the keys, up to the walls |
| `scripts/ball.py` | Waits for Space; bounces off walls, the paddle (where it hits sets the angle) and bricks; tells the game with `ctx.publish` |
| `scripts/game.py` | Spawns the 50 bricks, keeps score, lives and level, the HUD, the best score (`ctx.save`), starting over |
| `prefabs/brick.prefab`, `scripts/brick.py` | One brick; its colour comes from the attribute it's spawned with |
| `tests/test_game.py` | The paddle stops at the wall, Space launches, a lost ball costs a life, game over and R, the next level |

Things to try: make some bricks take two hits (count them in an
attribute), give the paddle a power-up that widens it, or add a second
ball.
