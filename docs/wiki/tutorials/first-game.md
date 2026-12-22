# Tutorial: Your first game in 30 minutes

**Goal:** a small finished game called *Gem Dash*. You walk around a yard
and collect five gems before 30 seconds run out, and press R to play
again. You'll start from an empty project and end with tests and a build
you can send to a friend.

**You'll learn:**
- making a project
- behaviour scripts (`start` and `update`)
- prefabs, and spawning them
- attributes
- a HUD
- reading an error
- headless tests

**You need:** Oberon installed (see [Installing](../oberon/installing.md):
one command on Linux or Windows; on macOS, build it from source), and a
text editor. VS Code is a good choice, because the project comes set up
for it.

Every step on this page is checked by CI. A script follows it from
`oberon new` to the last test, so what you see here is what happens. The
finished game is in
[`examples/oberon/gem_dash/`](../../../examples/oberon/gem_dash).

## 1. Make the project (3 min)

In a terminal:

<!-- check: new -->
```sh
oberon new gem-dash
cd gem-dash
oberon run
```

A window opens on a small yard. Walk with **WASD** or the arrow keys,
jump with **Space**, and close the window when you've had a look.

<!-- check: run -->

`oberon new` made these files:

| File | What it is |
|---|---|
| `level.ron` | The scene: the ground, the crates, the player, the camera, the sun |
| `scripts/player.py` | The player's script: it reads the keys and moves the camera |
| `tests/test_level.py` | Two tests, which you'll add to in step 6 |
| `.venv/` | The project's own Python, with the engine in it |

Open the folder in your editor (`code .` for VS Code). Completions work
straight away: type `entity.` or `ctx.` in a script to see what's there.

> Prefer an editor with a viewport? Run `oberon open`. Everything on this
> page works there too. Press **Play** instead of `oberon run`, and see
> what scripts print in the **Console**. Scripts reload when you save,
> while the game is still playing.

## 2. Make it yours (2 min)

The player walks with a **Character Motor**: speed, acceleration,
jump height and the rest are settings, not code. Open `level.ron`, find
`character_motor`, and change the walking speed from 5 to 7:

<!-- check: replace level.ron "speed: 5.0," "speed: 7.0," -->
```ron
            character_motor: Some((
                speed: 7.0,
```

Run `oberon run` again: the player is quicker. (In Oberon, select the
Player and change **Speed** in the Inspector.)

The walking lives in `scripts/player.py`, which says where to go and
moves the camera. An entity can exist without a motor, so ask before
driving one — replace the whole file:

<!-- check: write scripts/player.py -->
```python
"""player: walks and jumps (WASD or arrows, Space).

Oberon calls `start` once and `update` every frame for each entity this
script is attached to; `oberon run` and exported games do the same. Type
`ctx.` or `entity.` for everything you can use, with docs.

The player's Character Motor does the walking and jumping: select the
Player and its settings are in the Inspector (speed, acceleration, air
control, turn speed, jump speed, gravity, coyote time, jump buffer). Try
changing them. This script only says where to go, and moves the camera.
"""

from __future__ import annotations

import math
from typing import TYPE_CHECKING

if TYPE_CHECKING:  # types for your editor; nothing is imported when it runs
    from automata.script_api import Camera, Context, Entity

CAMERA_OFFSET = (0.0, 3.0, 8.0)  # where it sits, from the player
CAMERA_SMOOTH = 6.0  # how quickly it catches up (0: stuck to the player)
CAMERA_AIM_SMOOTH = 10.0  # how quickly it turns to look (0: always on it)
CAMERA_LOOK_AHEAD = 0.25  # seconds of walking it looks ahead of the player


def start(entity: Entity, ctx: Context) -> None:
    entity.state["camera_placed"] = False
    print(f"{entity.name} ready")


def update(entity: Entity, ctx: Context) -> None:
    keys = ctx.input
    x = keys.axis("a", "d") + keys.axis("arrow_left", "arrow_right")
    z = keys.axis("w", "s") + keys.axis("arrow_up", "arrow_down")
    motor = entity.motor
    if motor is not None:
        motor.move(x, z)  # forward is -z
        if keys.just_pressed("space"):
            motor.jump()

    camera = ctx.camera
    if camera is not None:
        follow(camera, entity, ctx.time.delta)


def follow(camera: Camera, entity: Entity, dt: float) -> None:
    """Trails the player and looks a little ahead of where it walks."""
    p = entity.transform.position
    motor = entity.motor
    v = motor.velocity if motor is not None else (0.0, 0.0, 0.0)
    goal = (p[0] + CAMERA_OFFSET[0], p[1] + CAMERA_OFFSET[1], p[2] + CAMERA_OFFSET[2])
    look = (p[0] + v[0] * CAMERA_LOOK_AHEAD, p[1] + 0.6, p[2] + v[2] * CAMERA_LOOK_AHEAD)
    if not entity.state["camera_placed"]:  # the first frame starts in place
        entity.state["camera_placed"] = True
        camera.position = goal
        camera.look_at(look)
        return
    k = 1.0 - math.exp(-CAMERA_SMOOTH * dt) if CAMERA_SMOOTH > 0.0 else 1.0
    c = camera.position
    camera.position = (c[0] + (goal[0] - c[0]) * k, c[1] + (goal[1] - c[1]) * k,
                       c[2] + (goal[2] - c[2]) * k)
    camera.look_at(look, smooth=CAMERA_AIM_SMOOTH)
```
## 3. A gem (6 min)

A gem is a small spinning cube that disappears when the player touches
it. There will be five of them, so make one *prefab*, a saved entity you
can make copies of. Make a folder called `prefabs`, and in it a file
called `gem.prefab`:

<!-- check: write prefabs/gem.prefab -->
```ron
(
    version: 2,
    entities: [
        (
            name: Some("Gem"),
            transform: Some((
                position: (0.0, 0.0, 0.0),
                rotation_euler: (0.0, 0.0, 0.0),
                scale: (0.45, 0.45, 0.45),
            )),
            mesh_visual: Some((
                primitive: Cube(
                    size: 1.0,
                ),
                color: (0.25, 0.95, 0.65, 1.0),
            )),
            script: Some((
                path: "scripts/gem.py",
            )),
        ),
    ],
)
```

The last part attaches a script, `scripts/gem.py`. Make that file too:

<!-- check: write scripts/gem.py -->
```python
"""gem: bobs and spins, and is collected when the player comes close."""

import math

PICKUP_DISTANCE = 1.3


def start(entity, ctx):
    entity.state["home"] = entity.transform.position
    entity.attributes["collected"] = False


def update(entity, ctx):
    if entity.attributes["collected"]:
        return
    x, y, z = entity.state["home"]
    t = ctx.time.elapsed
    entity.transform.position = (x, y + 0.2 * math.sin(t * 3.0 + x), z)
    entity.transform.rotation_euler = (0.6, t * 2.0, 0.6)

    player = ctx.scene["Player"]
    if math.dist(player.transform.position, entity.transform.position) < PICKUP_DISTANCE:
        entity.attributes["collected"] = True
        entity.visible = False
        print(f"{entity.name} collected!")
```

Oberon calls `start` once, when the gem appears, and `update` every frame
(60 times a second) after that. They get two things:

- `entity` is this gem: its `transform` (position, rotation, scale),
  whether it's `visible`, and two places to keep values.
  `entity.state` is for this script alone, here where the gem started.
  `entity.attributes` can be read by every script and shows in Oberon's
  Inspector.
- `ctx` is everything else: `ctx.time`, `ctx.scene` (every entity, by
  name), `ctx.input`, `ctx.hud` and more.

Positions are tuples of three numbers, `(x, y, z)`, and y is up. To move
something, give it a whole new tuple, as the bobbing line does.

Nothing uses the prefab yet, so the game looks the same for now.

## 4. The rules (8 min)

One more script runs the game: it puts the gems out, counts down, and
says when you've won or lost. Make `scripts/game.py`:

<!-- check: write scripts/game.py -->
```python
"""game: puts the gems out, counts down, and says when you've won or lost.
Press R to play again once it's over."""

GEM_SPOTS = [(-3.0, 1.0, -2.0), (5.0, 1.0, -6.0), (-7.0, 1.0, -5.0), (7.0, 1.0, 4.0), (-6.0, 1.0, 6.0)]
TIME_LIMIT = 30.0  # seconds
PLAYER_START = (-3.0, 0.9, 2.0)  # where level.ron puts the player


def start(entity, ctx):
    for number, spot in enumerate(GEM_SPOTS, start=1):
        ctx.scene.spawn("prefabs/gem.prefab", position=spot, name=f"Gem {number}")
    entity.attributes["time_left"] = TIME_LIMIT
    entity.attributes["result"] = ""


def update(entity, ctx):
    gems = [e for e in ctx.scene if e.name.startswith("Gem")]
    found = sum(1 for gem in gems if gem.attributes.get("collected"))

    if not entity.attributes["result"]:
        entity.attributes["time_left"] = max(0.0, entity.attributes["time_left"] - ctx.time.delta)
        if gems and found == len(gems):
            entity.attributes["result"] = "You found them all!"
        elif entity.attributes["time_left"] == 0.0:
            entity.attributes["result"] = "Out of time!"
    elif ctx.input.just_pressed("r"):
        play_again(entity, ctx, gems)

    ctx.hud.text(f"Gems {found}/{len(GEM_SPOTS)}   Time {entity.attributes['time_left']:.0f}",
                 16, 16, size=24)
    if entity.attributes["result"]:
        ctx.hud.text(entity.attributes["result"] + "   Press R to play again", 16, 52, size=24)


def play_again(entity, ctx, gems):
    for gem in gems:
        gem.attributes["collected"] = False
        gem.visible = True
    ctx.scene["Player"].transform.position = PLAYER_START
    entity.attributes["time_left"] = TIME_LIMIT
    entity.attributes["result"] = ""
```

A few things to notice:

- `ctx.scene.spawn` makes a copy of the prefab at a spot and gives it a
  name. The copies appear on the next frame, and each one's `start` runs
  then. That's why the win check says `if gems and ...`: on the very
  first frame there are no gems yet.
- `ctx.time.delta` is how long the last frame took, in seconds.
  Subtracting it every frame makes a clock that runs at the same speed on
  every computer.
- `ctx.hud.text` draws text over the game, for this frame only. Drawing
  it every frame keeps it on screen.
- Moving the player is just setting its position.

The script needs an entity to run on. Open `level.ron`, scroll to the
end, and paste this just above the last `    ],` line:

<!-- check: insert level.ron before "    ]," -->
```ron
        (
            name: Some("Game"),
            script: Some((
                path: "scripts/game.py",
            )),
        ),
```

(In Oberon: **+ → Empty**, rename it `Game`, then **Add Component →
Script…** and type `scripts/game.py`.)

Now `oberon run`. That's the whole game: the gems, the clock, winning,
losing and playing again. Try changing `TIME_LIMIT`, or adding a spot to
`GEM_SPOTS`.

<!-- check: run -->

## 5. Break it on purpose (3 min)

Everyone makes typos, so here's what one looks like. In
`scripts/gem.py`, misspell the player's name:

<!-- check: replace scripts/gem.py "ctx.scene[\"Player\"]" "ctx.scene[\"Playr\"]" -->
```python
    player = ctx.scene["Playr"]
```

Run `oberon run`. The game stops and says what went wrong, where, and
what you probably meant:

<!-- check: run fails -->
```text
error in update(Gem 1):
Traceback (most recent call last):
  File "scripts/gem.py", line 21, in update
    player = ctx.scene["Playr"]
KeyError: no entity named 'Playr'; did you mean 'Player'?
```

Read it from the bottom up. The last line is the error, the lines above
show which line of which file was running, and the first line says which
entity's `update` it was. Put the name back, and it runs again:

<!-- check: replace scripts/gem.py "ctx.scene[\"Playr\"]" "ctx.scene[\"Player\"]" -->
```python
    player = ctx.scene["Player"]
```

<!-- check: run -->

Many first mistakes come with a `hint:` line in plain words. For example:

| You wrote | The hint says |
|---|---|
| `entity.transform.position[1] = 2` | positions, rotations and other vectors are tuples of numbers, which can't be changed in place: read them as `x, y, z = entity.transform.position` and set a whole new one, as in `entity.transform.position = (x + 1.0, y, z)` |
| `entity.state["score"] += 1` in `update` | `entity.state` has no `'score'` yet (this script's own values): set it first, in `start()`, or read it with `entity.state.get('score', default)` |
| `math.sin(t)` with no `import math` | add `import math` at the top of the file |
| `def update(entity):` | Oberon calls `update(entity, ctx)`, so write `def update(entity, ctx):` |
| `def udpate(entity, ctx):` | (a warning when the script loads) `udpate()` looks like a misspelling of `update()`, so nothing calls it |

In Oberon, errors show in the Console with the same hint, and the game
keeps running. The broken script waits until you save a fix.

## 6. Test it (5 min)

Playing by hand gets slow, so let the computer check the rules. Tests
run the game with no window, press keys for you, and look at what
happened. Make `tests/test_game.py`:

<!-- check: write tests/test_game.py -->
```python
"""Tests for Gem Dash. Run them with `oberon test`."""

import os

from automata.headless import run_report

LEVEL = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "level.ron")


def test_walking_into_a_gem_collects_it():
    # Hold W for a second: the player walks forward, into Gem 1.
    report = run_report(LEVEL, frames=90, input=[{"frame": 1, "hold": "w", "frames": 60}])
    assert report["ok"], report["error"]
    gems = {name: e["attributes"]["collected"] for name, e in report["entities"].items()
            if name.startswith("Gem")}
    assert gems == {"Gem 1": True, "Gem 2": False, "Gem 3": False, "Gem 4": False, "Gem 5": False}


def test_the_clock_runs_out():
    report = run_report(LEVEL, frames=31 * 60)
    game = report["entities"]["Game"]["attributes"]
    assert game == {"time_left": 0.0, "result": "Out of time!"}
```

`run_report` plays the level for some frames, with keys pressed when you
say, then reports every entity as it ended up: its position and its
attributes. 31 seconds of game take well under a second to test, because
nothing waits for the screen. Run the tests:

```sh
oberon test
```

<!-- check: test -->

All four should pass: these two and the two from `oberon new`. Now move
`Gem 1` in `GEM_SPOTS` and run the tests again: the first one fails,
because W doesn't lead to it any more. When a test fails after a change,
either the change broke something or the test needs updating. Either way,
you find out now rather than from a player.

## 7. Share it (3 min)

```sh
oberon export --target linux      # or windows, or all
```

The game is in `build/`: a folder to zip up and send, and an archive
that's already made. It runs on a computer without Oberon or Python
installed. See [Exporting](../oberon/exporting.md) for icons, the
web, and Android.

<!-- check: same-as examples/oberon/gem_dash -->

## Where next

You've used the main pieces: scripts, prefabs, attributes, the HUD and
tests. From here:

- **Two more small games** to read and change, each about 150 lines of
  script, with tests:
  - [`dodge_ball`](../../../examples/oberon/dodge_ball): dodge or jump the
    balls rolling across an arena, faster and faster. It adds lives,
    randomness, messages between scripts, and a best time that's saved.
  - [`brick_break`](../../../examples/oberon/brick_break): the classic, in
    2D. It adds a paddle, a bouncing ball, levels, and a grid of spawned
    bricks.
- **[Coin collector](coin-collector.md)** builds a similar game in the
  editor, with save data and touch controls.
- **[The scripting reference](../oberon/scripting.md)** covers everything
  `entity` and `ctx` can do.
