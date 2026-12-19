"""The gameplay blocks (`automata.gameplay`, `ctx.gameplay`): waves,
fight phases and the game-state stack.

They are plain Python — no engine behind them — so these tests drive
`update()` with a fake context, the way a script's frame would. Every
test uses `delta = 0.5`, `intro = 1.0` and `gap = 1.0`: two frames of
intro before the first wave, two frames of gap after each clear.
"""

import pytest

from automata import gameplay
from automata import script_api as api


class FakeTime:
    def __init__(self, delta=0.5):
        self.delta = delta


class FakeCtx:
    def __init__(self, delta=0.5):
        self.time = FakeTime(delta)
        self.logs = []

    def log(self, message):
        self.logs.append(message)


# -- Waves -----------------------------------------------------------------


def make_waves(waves, gap=1.0, intro=1.0):
    calls = {"spawn": [], "wave": [], "done": 0, "alive": 1}

    def spawn(index, spec, ctx):
        calls["spawn"].append((index, spec))

    def on_wave(index, spec, ctx):
        calls["wave"].append(index)

    def on_done(ctx):
        calls["done"] += 1

    run = gameplay.Waves(waves, spawn, lambda ctx: calls["alive"],
                         gap=gap, intro=intro, on_wave=on_wave,
                         on_done=on_done)
    return run, calls


def test_waves_spawn_after_the_intro_then_wait_for_the_clear():
    ctx = FakeCtx()
    run, calls = make_waves([("a", 2), ("b", 1)])
    assert run.number == 0 and run.current is None

    run.update(ctx)  # frame 1 of the intro
    assert calls["spawn"] == []
    run.update(ctx)  # frame 2: the intro is spent, wave 0 spawns
    assert calls["spawn"] == [(0, ("a", 2))]
    assert run.number == 1 and run.current == ("a", 2)

    calls["alive"] = 3
    for _ in range(5):  # still up: the gap never counts down
        run.update(ctx)
    assert calls["spawn"] == [(0, ("a", 2))]

    calls["alive"] = 0  # cleared: the gap counts down, then wave 1
    run.update(ctx)
    assert calls["spawn"] == [(0, ("a", 2))], "spawned before the gap"
    run.update(ctx)
    assert calls["spawn"] == [(0, ("a", 2)), (1, ("b", 1))]
    assert calls["wave"] == [0, 1]
    assert run.number == 2


def test_waves_finish_once_the_last_wave_is_cleared():
    ctx = FakeCtx()
    run, calls = make_waves([("a", 1)])
    run.update(ctx)
    run.update(ctx)
    assert calls["spawn"] == [(0, ("a", 1))] and calls["done"] == 0

    calls["alive"] = 1
    run.update(ctx)
    assert calls["done"] == 0
    calls["alive"] = 0
    run.update(ctx)  # the gap counts down
    assert calls["done"] == 0
    run.update(ctx)  # ...and the run is over
    assert calls["done"] == 1 and run.finished
    run.update(ctx)
    run.update(ctx)
    assert calls["done"] == 1, "on_done ran twice"


def test_waves_restart_starts_over():
    ctx = FakeCtx()
    run, calls = make_waves([("a", 1)])
    run.update(ctx)
    run.update(ctx)
    assert calls["spawn"] == [(0, ("a", 1))]
    calls["alive"] = 0
    run.update(ctx)
    run.update(ctx)
    assert run.finished

    run.restart()
    assert not run.finished and run.number == 0 and run.current is None
    calls["alive"] = 1
    run.update(ctx)  # the intro counts again
    assert calls["spawn"] == [(0, ("a", 1))]
    run.update(ctx)
    assert calls["spawn"] == [(0, ("a", 1)), (0, ("a", 1))]


def test_waves_need_at_least_one_wave():
    with pytest.raises(ValueError):
        gameplay.Waves([], lambda *a: None, lambda ctx: 0)


# -- Phases ----------------------------------------------------------------


def make_phases(cell, floors=(("a", 0.6), ("b", 0.3), ("c", 0.0)),
                spec=None):
    """A three-phase fight driven by the mutable `cell[0]` gauge."""
    log = []
    if spec is None:
        spec = lambda name: lambda ctx: log.append(name)  # noqa: E731
    phases = [(name, floor, spec(name)) for name, floor in floors]
    run = gameplay.Phases(phases, lambda ctx: cell[0],
                          on_change=lambda name, ctx: log.append(
                              f"change:{name}"))
    return run, log


def test_phases_enter_first_and_follow_the_gauge():
    cell = [1.0]
    run, log = make_phases(cell)
    run.update(FakeCtx())
    assert run.name == "a" and log == ["a"]

    cell[0] = 0.5  # below a's floor: b begins
    run.update(FakeCtx())
    assert run.name == "b"
    assert log == ["a", "change:b", "b"]

    cell[0] = 0.9  # healed: phases never go back
    run.update(FakeCtx())
    assert run.name == "b" and log[-1] == "b"

    cell[0] = 0.0  # one drop straight to the last phase
    run.update(FakeCtx())
    assert run.name == "c"
    assert log == ["a", "change:b", "b", "b", "change:c", "c"]


def test_phases_hooks_run_enter_update_exit_in_order():
    cell = [1.0]

    def spec(name):
        return {
            "enter": lambda ctx: log.append(f"enter:{name}"),
            "update": lambda ctx: log.append(f"update:{name}"),
            "exit": lambda ctx: log.append(f"exit:{name}"),
        }

    log = []
    phases = [(name, floor, spec(name))
              for name, floor in (("a", 0.6), ("b", 0.3), ("c", 0.0))]
    run = gameplay.Phases(phases, lambda ctx: cell[0])
    run.update(FakeCtx())
    cell[0] = 0.0  # crosses b in one frame: enter/exit each, update only c
    run.update(FakeCtx())
    assert log == [
        "enter:a", "update:a",
        "exit:a", "enter:b",
        "exit:b", "enter:c",
        "update:c",
    ]


def test_phases_first_update_picks_the_starting_phase():
    cell = [0.5]  # already below a's floor before the first frame
    run, log = make_phases(cell)
    run.update(FakeCtx())
    assert run.name == "b"
    assert log == ["b"], "a never ran, and starting is not a change"


def test_phases_gauge_already_below_every_floor_starts_on_the_last():
    cell = [0.0]
    run, log = make_phases(cell)
    run.update(FakeCtx())
    assert run.name == "c"
    assert log == ["c"]


def test_phases_reject_an_empty_or_ascending_fight():
    with pytest.raises(ValueError):
        gameplay.Phases([], lambda ctx: 1.0)
    with pytest.raises(ValueError):
        gameplay.Phases([("a", 0.3, None), ("b", 0.6, None)],
                        lambda ctx: 1.0)


# -- GameStack -------------------------------------------------------------


def test_stack_push_pop_runs_hooks_in_order():
    ctx = FakeCtx()
    log = []
    stack = gameplay.GameStack()
    assert stack.top is None and stack.depth == 0 and stack.pop() is None

    stack.push("play", update=lambda ctx: log.append("update:play") or "ok")
    assert stack.top == "play" and stack.depth == 1
    assert stack.update(ctx) == "ok"  # the update's return passes through
    assert log == ["update:play"]

    stack.push("pause",
               enter=lambda ctx: log.append("enter:pause"),
               update=lambda ctx: log.append("update:pause"),
               exit=lambda ctx: log.append("exit:pause"))
    assert stack.top == "pause" and stack.names == ("play", "pause")
    assert stack.has("play") and stack.has("pause")
    stack.update(ctx)
    assert log == ["update:play", "enter:pause", "update:pause"]
    assert log.count("update:play") == 1, "the state below kept running"

    assert stack.pop() == "pause"
    assert stack.top == "play"
    stack.update(ctx)
    assert log[-2:] == ["exit:pause", "update:play"]
    assert stack.depth == 1


def test_stack_replace_swaps_the_top_in_one_update():
    ctx = FakeCtx()
    log = []
    stack = gameplay.GameStack()
    stack.push("menu",
               update=lambda ctx: log.append("update:menu"),
               exit=lambda ctx: log.append("exit:menu"))
    stack.update(ctx)
    stack.replace("settings",
                  enter=lambda ctx: log.append("enter:settings"),
                  update=lambda ctx: log.append("update:settings"))
    assert stack.top == "settings" and stack.depth == 1
    stack.update(ctx)
    assert log == ["update:menu", "exit:menu", "enter:settings",
                   "update:settings"]


def test_stack_changes_made_during_update_wait_for_the_next_one():
    ctx = FakeCtx()
    log = []
    stack = gameplay.GameStack()

    def play(ctx):
        log.append("update:play")
        stack.push("pause", enter=lambda ctx: log.append("enter:pause"))

    stack.push("play", update=play)
    stack.update(ctx)
    assert log == ["update:play"], "the push ran inside the same update"
    assert stack.top == "pause"  # the stack itself changed at once
    stack.update(ctx)
    assert log == ["update:play", "enter:pause"], \
        "the push waited for the next update, then the top ran"


def test_stack_empty_update_does_nothing():
    assert gameplay.GameStack().update(FakeCtx()) is None


# -- The hub ---------------------------------------------------------------


def test_context_carries_the_hub():
    host = api.ScriptHost(api.Backend(), api.KeySource())
    assert isinstance(host.ctx.gameplay, gameplay.Gameplay)
    assert isinstance(host.ctx.gameplay.stack(), gameplay.GameStack)


def test_hub_factories_build_the_blocks():
    hub = gameplay.Gameplay(None)
    assert isinstance(hub.waves([("a", 1)], lambda *a: None,
                                lambda ctx: 0), gameplay.Waves)
    assert isinstance(hub.phases([("a", 0.0, None)], lambda ctx: 1.0),
                      gameplay.Phases)
    assert isinstance(hub.stack(), gameplay.GameStack)
    assert hub.Waves is gameplay.Waves
