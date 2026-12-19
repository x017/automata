"""Gameplay building blocks: waves, fight phases and a game-state stack.

The same classes scripts reach through ``ctx.gameplay``::

    from automata import gameplay

    waves = gameplay.Waves(WAVES, spawn=spawn, remaining=alive)
    stack = gameplay.GameStack()
    stack.push("play", update=play)

See the guide "Gameplay blocks". State machines and behaviour trees
for characters live in ``ctx.ai`` / :mod:`automata.ai`.
"""

from .script_api import Gameplay, GameStack, Phases, Waves

__all__ = ["Gameplay", "GameStack", "Phases", "Waves"]
