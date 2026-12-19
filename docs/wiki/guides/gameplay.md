# Gameplay blocks

Waves of enemies, a boss that changes with its health, a pause menu
over the game: every longer game ends up hand-rolling that
bookkeeping. The gameplay blocks are three small pieces that do it —
**`Waves`**, **`Phases`** and **`GameStack`** — and they are plain
Python with no engine behind them, so a test can drive them frame by
frame with nothing but a fake `time.delta`.

Oberon scripts get them from `ctx.gameplay`; Python games import the
same classes:

```python
from automata import gameplay

waves = gameplay.Waves(WAVES, spawn=spawn, remaining=alive)
```

Characters' state machines and behaviour trees are a different thing:
they live in [`ctx.ai`](../oberon/ai.md).

## Waves

`ctx.gameplay.waves(waves, spawn, remaining, ...)` runs a list of
waves: spawn one, wait until it's cleared, count the gap down, spawn
the next — and run `on_done` once the last is cleared. One call to
`update(ctx)` per frame, from your script's `update` hook:

```python
WAVES = [[("grunt", 4)], [("grunt", 6), ("shooter", 2)],
         [("boss", 1)]]

def start(entity, ctx):
    s = entity.state
    s["alive"] = 0
    s["waves"] = ctx.gameplay.waves(
        WAVES,
        spawn=lambda index, spec, ctx: spawn_wave(entity, ctx, index),
        remaining=lambda ctx: s.get("alive", 0),
        gap=2.0,               # seconds between a cleared wave and the next
        intro=1.0,             # seconds before the first
        on_done=lambda ctx: mission_complete(entity, ctx),
    )

def update(entity, ctx):
    s = entity.state
    s["alive"] = count_alive(ctx)      # your own scan of the scene
    s["waves"].update(ctx)
    entity.attributes["wave"] = s["waves"].number   # 0 first, then 1-based
```

`spawn(index, spec, ctx)` starts wave `index`, and `spec` is
`waves[index]` handed back for convenience, so one spawn function
serves every wave. `remaining(ctx)` says how much of the current wave
is left — whatever the game counts as still fighting: alive enemies,
objectives not yet delivered. While it is above zero the gap never
counts down, so the next wave waits. `on_wave(index, spec, ctx)`
follows each spawn if you want a banner or a sound; `restart()` starts
the run over. `current` is the running wave's spec, `finished` says
the list is done.

The example [Machine Requiem](../../../examples/oberon/machine_requiem/README.md)
runs its whole mission on this block.

## Fight phases

`ctx.gameplay.phases(phases, gauge, ...)` runs the ordered phases of
one fight — a boss that changes pattern as its health drops. Each
phase is `(name, floor, update)` with floors descending: it runs while
`gauge(ctx) >= floor`, and when the gauge drops below, the next phase
begins — `exit` of the old, `enter` of the new, then `on_change` —
phases never go back, even if the gauge rises.

```python
def start(entity, ctx):
    boss = ctx.scene.find("boss")
    s = entity.state
    s["phases"] = ctx.gameplay.phases(
        [
            ("slam", 0.66, {"enter": wind_up, "update": slam}),
            ("enraged", 0.0, enraged),
        ],
        gauge=lambda ctx: (boss.attributes["health"]
                           / max(1, boss.attributes["max_health"])),
        on_change=lambda name, ctx: ctx.log(f"boss enters {name}"),
    )

def update(entity, ctx):
    s = entity.state
    s["phases"].update(ctx)
```

A phase's `update` is a function of `ctx`, or a dict (or object) with
`enter`, `update` and `exit` — any of them may be missing. On the
first `update` the gauge picks where the fight starts (a gauge already
below every floor starts on the last phase), so a half-dead boss
loaded mid-fight begins in the right phase; a single big drop can
cross several phases in one frame, each one's `exit`/`enter` running in
order, with only the phase you land in getting an `update` that frame.
`name` is the current phase, `total` the number of phases.

## Game states

`ctx.gameplay.stack()` is a stack of game states: the top one runs,
the ones below keep their place but stop — a pause menu over the game,
settings over the pause menu.

```python
def start(entity, ctx):
    s = entity.state
    s["stack"] = ctx.gameplay.stack()
    s["stack"].push("play", update=play)

def update(entity, ctx):
    s = entity.state
    s["stack"].update(ctx)      # pending hooks, then the top state

def on_esc(entity, ctx):        # wherever you handle Esc
    s = entity.state
    if s["stack"].top == "play":
        s["stack"].push("pause", enter=pause_enter,
                        update=pause_update, exit=pause_exit)
    else:
        s["stack"].pop()
```

`push(name, enter=, update=, exit=)` adds a state, `pop()` removes the
top and returns its name (`None` on an empty stack), and
`replace(name, ...)` swaps the top. Their hooks run at the next
`update(ctx)` — exit/enter in the order you changed the stack, then
the top state's `update(ctx)`, whose return value passes through.
Changes made *during* an update take effect on the next one, so a
state can open a menu without the menu's `enter` running halfway
through its own frame. `top`, `depth`, `names` and `has(name)` read
the stack without changing it. A pause state that stops the clock
([Time control](../oberon/scripting.md#time-control)):

```python
def pause_enter(ctx):
    ctx.time.scale = 0.0

def pause_exit(ctx):
    ctx.time.scale = 1.0
```

## Testing

The blocks need no engine, so tests drive `update()` directly with a
fake context — `crates/automata-python/tests/python/test_gameplay.py`
shows the pattern for all three.

## See also

- [Machine Requiem](../../../examples/oberon/machine_requiem/README.md) — waves in a finished example
- [AI](../oberon/ai.md) — state machines and behaviour trees for characters
- [API reference](../api-reference.md) — every block's full signature
