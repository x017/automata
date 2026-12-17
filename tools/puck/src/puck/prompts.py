"""Starting-point prompts: whole games to make, and help for a broken one.

Each one walks the assistant through Puck's tools in the order that works:
find out, build, write scripts, then prove it with a headless run and tests.
"""

from __future__ import annotations

from typing import Annotated

from mcp.server.mcpserver import MCPServer
from pydantic import Field

_VERIFY = """\
Then prove it works, without asking me to try it:
- run_game with scripted inputs that exercise the game (hold a direction,
  jump, shoot…), and read the report: no script error, and entities ended
  where they should (the player moved, the score went up…). Fix and re-run
  until it does. Ask for pictures (pictures=[…]) when there's a GPU.
- Add a test or two to tests/ for the rules that matter (write_script works
  for tests too), and run_tests until they pass.
- check_project, and fix anything it reports.
Finish with a short summary: what's in the scene, the controls, and what you
checked."""

_LEARN = """\
First: project_info. If there's no project, new_project (template
{template}). Look at scene_kinds and the existing scene (scene_tree), and use
script_api and docs_search before writing code you're unsure of: names that
aren't in the engine's API are the most common mistake."""


def platformer_2d(theme: str = "a forest at dusk", levels: int = 1) -> str:
    """The prompt text for a 2D platformer."""
    return f"""\
Make a 2D side-scrolling platformer with AUTOMATA, themed {theme}, with {levels} level(s).

{_LEARN.format(template="2d")}

Build: a Tilemap for the ground and platforms (paint_tiles; collide on),
a player that runs and jumps with coyote time and a jump buffer (give it a
Character Motor and drive it with entity.motor.move and entity.motor.jump;
its feel is in its settings), things to
collect with a score on the HUD, a hazard that sends the player back to the
start, and a goal at the end. Keep gameplay in scripts attached to entities
(write_script with attach_scene/attach_entity).

{_VERIFY}"""


def walk_3d(theme: str = "a quiet harbour town") -> str:
    """The prompt text for a 3D walking scene."""
    return f"""\
Make a small 3D scene to walk around in with AUTOMATA, themed {theme}.

{_LEARN.format(template="3d")}

Build: ground (a Terrain shaped with sculpt_terrain, or blocks), a few
landmarks from the Create kinds (Block, Ramp, Stairs, Pillar, Arch) and any
models in the project, lights that set a mood (a Directional Light and some
Point Lights), an Environment for the sky and fog, and a Player that walks,
runs and jumps with the camera following. Make repeated things prefabs
(make_prefab, then instantiate_prefab).

{_VERIFY}"""


def top_down_shooter(theme: str = "a neon arena") -> str:
    """The prompt text for a top-down shooter."""
    return f"""\
Make a top-down shooter with AUTOMATA, themed {theme}.

{_LEARN.format(template="2d")}

Build: an arena with walls, a player that moves with WASD and aims and
shoots with the mouse, enemies that come in waves and chase the player,
bullets as a prefab, health and a score on the HUD, and a game-over screen
with restart. Keep the game's rules in its own scripts.

{_VERIFY}"""


def fix_my_game(problem: str = "") -> str:
    """The prompt text for finding and fixing what's broken."""
    told = f"\nWhat I see: {problem}\n" if problem else ""
    return f"""\
Something is wrong with my AUTOMATA game; find out what and fix it.{told}

1. project_info, then run_tests and check_project.
2. run_game on the main scene (and with inputs that reproduce the problem,
   if I described one). A script error in the report gives the file, line
   and frame: read_file there.
3. Fix it at the cause (write_script checks the script before writing; the
   scene tools check every value), then run the same checks again until
   they're clean. Don't weaken a test to make it pass.
Tell me what was wrong and what you changed."""


def register(server: MCPServer) -> None:
    """Adds the prompts to `server`."""

    @server.prompt(title="Make a 2D platformer")
    def make_2d_platformer(
        theme: Annotated[str, Field(description="The setting and look")] = "a forest at dusk",
        levels: Annotated[int, Field(ge=1, le=10)] = 1,
    ) -> str:
        """A side-scrolling platformer: tilemap levels, a player with good jump feel,
        pickups, hazards and a goal, checked with headless runs and tests."""
        return platformer_2d(theme, levels)

    @server.prompt(title="Make a 3D walking scene")
    def make_3d_walk(theme: Annotated[str, Field(description="The setting and look")] = "a quiet harbour town") -> str:
        """A 3D place to walk around: terrain, landmarks, lights, sky and a player."""
        return walk_3d(theme)

    @server.prompt(title="Make a top-down shooter")
    def make_top_down_shooter(theme: Annotated[str, Field(description="The setting and look")] = "a neon arena") -> str:
        """A top-down shooter: waves of enemies, mouse aiming, health, score and restart."""
        return top_down_shooter(theme)

    @server.prompt(title="Fix my game")
    def fix_game(problem: Annotated[str, Field(description="What goes wrong, if you know")] = "") -> str:
        """Find out what's broken (tests, checks, a headless run) and fix it."""
        return fix_my_game(problem)
