"""Game-making tasks: what an assistant does for "make me a platformer",
done by a scripted MCP client, to catch regressions in the tools, the
engine and how they fit together.

Each task starts ``puck-mcp`` the way an MCP client does (a process,
talking over stdio), starts from an empty project, builds the game with
Puck's tools only, plays it headless with scripted input, and checks the
game *works*: the player runs and jumps and takes the coin, bullets hit the
enemy, the walker climbs the hill. Each one matches one of Puck's prompts.

These need `oberon` and a Python with the engine's `automata` package, as
test_server.py does; CI runs them in the Puck job.
"""

from __future__ import annotations

import json
import os
import sys
from pathlib import Path
from typing import Any, Awaitable, Callable

import anyio
import pytest
from mcp import Client, StdioServerParameters

from test_server import DATA, OBERON, Session, _engine_python_ok, entity

pytestmark = pytest.mark.skipif(
    not _engine_python_ok(),
    reason="needs oberon (PATH or PUCK_OBERON) and a Python with the automata package",
)

S = "level.ron"


def over_stdio(workspace: Path, task: Callable[[Session], Awaitable[None]]) -> None:
    """Runs `task` against a `puck-mcp` process in `workspace`."""
    params = StdioServerParameters(
        command=sys.executable,
        args=["-m", "puck", "--project", str(workspace), "--oberon", str(OBERON), "--docs", str(DATA / "docs")],
        env=dict(os.environ),
    )

    async def run() -> None:
        async with Client(params) as client:
            await task(Session(client))

    anyio.run(run)


async def write(s: Session, path: str, code: str, attach: str | None = None) -> None:
    """write_script, which must find nothing wrong."""
    args: dict[str, Any] = {"path": path, "code": code}
    if attach is not None:
        args |= {"attach_scene": S, "attach_entity": attach}
    wrote = await s.ok("write_script", args)
    assert wrote["written"] and wrote["ok"], wrote["problems"]


async def play(s: Session, frames: int, inputs: list[dict[str, Any]], names: list[str]) -> dict[str, Any]:
    """run_game, which must end without a script error."""
    report = await s.ok("run_game", {"frames": frames, "inputs": inputs, "entities": names, "log_lines": 20})
    assert report["ok"] is True and report["error"] is None, json.dumps(report, indent=1)[:4000]
    assert report["frames"] == frames
    return report


async def finish(s: Session) -> None:
    """What every task ends with: the project's checks and tests pass."""
    checked = await s.ok("check_project")
    assert checked["ok"] is True, checked
    tests = await s.ok("run_tests")
    assert tests["ok"] is True, tests


# --- a 2D platformer -----------------------------------------------------------------

PLAYER_2D = '''"""Runs (A/D) and jumps (Space); counts coins and remembers its highest point."""

SPEED = 6.0
JUMP = 11.0
GRAVITY = 28.0


def start(entity, ctx):
    entity.state["vy"] = 0.0
    entity.attributes["coins"] = 0
    entity.attributes["peak"] = entity.transform.position[1]


def update(entity, ctx):
    x = max(-1.0, min(1.0, ctx.input.axis("a", "d")))
    vy = entity.state["vy"]
    if entity.grounded:
        vy = JUMP if ctx.input.just_pressed("space") else -2.0
    else:
        vy -= GRAVITY * ctx.time.delta
    entity.state["vy"] = vy
    entity.character_velocity = (x * SPEED, vy, 0.0)
    entity.attributes["peak"] = max(entity.attributes["peak"], entity.transform.position[1])
'''

COIN = '''"""A coin: the player takes it by touching it."""


def update(entity, ctx):
    player = ctx.scene.find("Player")
    if player is None or entity.attributes.get("taken"):
        return
    dx = player.transform.position[0] - entity.transform.position[0]
    dy = player.transform.position[1] - entity.transform.position[1]
    if dx * dx + dy * dy < 1.0:
        entity.attributes["taken"] = True
        entity.visible = False
        player.attributes["coins"] = player.attributes.get("coins", 0) + 1
        ctx.log("coin taken")
'''


def test_a_2d_platformer(tmp_path: Path) -> None:
    async def task(s: Session) -> None:
        await s.ok("new_project", {"name": "hop", "template": "empty", "python_env": False})
        prompt = await s.client.get_prompt("make_2d_platformer", {"theme": "a forest at dusk"})
        assert "tilemap" in prompt.messages[0].content.text.lower()

        # A side-on world: a 2D camera, a floor of tiles, a player and a coin.
        await s.ok("remove_entity", {"scene": S, "entity": "Camera"})
        await s.ok(
            "edit_scene",
            {
                "scene": S,
                "calls": [
                    {"method": "entity.create", "params": {"kind": "Camera 2D", "name": "Camera"}},
                    {"method": "entity.create", "params": {"kind": "Tilemap", "name": "Ground", "position": [-12, -2, 0]}},
                    {"method": "tiles.paint", "params": {"id": "Ground", "value": 1, "from": [0, 0], "to": [15, 0]}},
                    {"method": "entity.create", "params": {"kind": "2D Player", "name": "Player", "position": [-9.5, 0, 0]}},
                    {"method": "entity.create", "params": {"kind": "Sprite", "name": "Coin", "position": [-5, -0.5, 0]}},
                ],
            },
        )
        tree = await s.ok("scene_tree", {"scene": S})
        start_x = entity(tree, "Player")["position"][0]
        await write(s, "scripts/player.py", PLAYER_2D, attach="Player")
        await write(s, "scripts/coin.py", COIN, attach="Coin")

        # Hold D, jump halfway: it runs right, leaves the ground, takes the coin.
        report = await play(s, 90, [{"frame": 1, "hold": "d", "frames": 89}, {"frame": 50, "tap": "space"}], ["Player", "Coin"])
        player, coin = report["entities"]["Player"], report["entities"]["Coin"]
        assert player["position"][0] > start_x + 5, player
        assert player["attributes"]["peak"] > 1.0, player  # it jumped
        assert player["attributes"]["coins"] == 1 and coin["attributes"]["taken"] is True
        assert coin["visible"] is False
        assert any("coin taken" in line["text"] for line in report["log"])

        # Standing still, nothing is taken.
        idle = await play(s, 30, [], ["Player"])
        assert idle["entities"]["Player"]["attributes"]["coins"] == 0
        await finish(s)

    over_stdio(tmp_path, task)


# --- a top-down shooter -----------------------------------------------------------------

SHIP = '''"""The ship: moves with WASD, fires with Space (straight ahead, -z)."""

SPEED = 8.0


def start(entity, ctx):
    entity.attributes["score"] = 0
    entity.attributes["shots"] = 0


def update(entity, ctx):
    x = ctx.input.axis("a", "d")
    z = ctx.input.axis("w", "s")
    pos = entity.transform.position
    dt = ctx.time.delta
    entity.transform.position = (pos[0] + x * SPEED * dt, pos[1], pos[2] + z * SPEED * dt)
    if ctx.input.just_pressed("space"):
        ctx.scene.spawn("prefabs/bullet.prefab", position=(pos[0], pos[1], pos[2] - 1.0))
        entity.attributes["shots"] += 1
'''

BULLET = '''"""A bullet: flies ahead and is gone after 2 seconds."""

SPEED = 30.0


def start(entity, ctx):
    entity.state["age"] = 0.0


def update(entity, ctx):
    dt = ctx.time.delta
    entity.state["age"] += dt
    pos = entity.transform.position
    entity.transform.position = (pos[0], pos[1], pos[2] - SPEED * dt)
    if entity.state["age"] > 2.0:
        entity.despawn()
'''

ENEMY = '''"""An enemy with 3 health: each bullet that reaches it takes one."""


def start(entity, ctx):
    entity.attributes["health"] = 3
    entity.state["hit"] = set()


def update(entity, ctx):
    if entity.attributes["health"] <= 0:
        return
    me = entity.transform.position
    for other in ctx.scene:
        if other.name != "Bullet" or other.id in entity.state["hit"]:
            continue
        pos = other.transform.position
        if abs(pos[0] - me[0]) < 0.8 and abs(pos[2] - me[2]) < 0.8:
            entity.state["hit"].add(other.id)
            other.despawn()
            entity.attributes["health"] -= 1
            if entity.attributes["health"] == 0:
                entity.visible = False
                ship = ctx.scene.find("Ship")
                if ship is not None:
                    ship.attributes["score"] += 1
                ctx.log("enemy down")
'''


def test_a_top_down_shooter(tmp_path: Path) -> None:
    async def task(s: Session) -> None:
        await s.ok("new_project", {"name": "blast", "template": "empty", "python_env": False})
        await s.client.get_prompt("make_top_down_shooter", {"theme": "a neon arena"})

        # An arena seen from above, a ship and an enemy.
        await s.ok("add_entity", {"scene": S, "kind": "Plane", "name": "Floor"})
        await s.ok("edit_entity", {"scene": S, "entity": "Floor", "set": {"transform": {"scale": [20, 1, 20]}}})
        await s.ok("edit_entity", {"scene": S, "entity": "Camera", "set": {"transform": {"position": [0, 18, 6]}}})
        await s.ok("add_entity", {"scene": S, "kind": "Cube", "name": "Ship", "position": [0, 0.5, 0]})
        await s.ok("add_entity", {"scene": S, "kind": "Cube", "name": "Enemy", "position": [0, 0.5, -8]})

        # The bullet is a prefab the ship spawns: made in the scene, saved as
        # a prefab, then taken out of the scene.
        await s.ok("add_entity", {"scene": S, "kind": "Sphere", "name": "Bullet", "position": [0, -50, 0]})
        await s.ok("edit_entity", {"scene": S, "entity": "Bullet", "set": {"transform": {"scale": [0.25, 0.25, 0.25]}}})
        await write(s, "scripts/bullet.py", BULLET, attach="Bullet")
        made = await s.ok("make_prefab", {"scene": S, "entity": "Bullet", "path": "prefabs/bullet.prefab"})
        assert made["entities"] == 1
        await s.ok("remove_entity", {"scene": S, "entity": "Bullet"})
        await write(s, "scripts/ship.py", SHIP, attach="Ship")
        await write(s, "scripts/enemy.py", ENEMY, attach="Enemy")

        # Four shots: three hit, and the enemy is down.
        taps = [{"frame": f, "tap": "space"} for f in (10, 25, 40, 55)]
        report = await play(s, 120, taps, ["Ship", "Enemy"])
        ship, enemy = report["entities"]["Ship"], report["entities"]["Enemy"]
        assert ship["attributes"]["shots"] == 4
        assert enemy["attributes"]["health"] == 0 and enemy["visible"] is False
        assert ship["attributes"]["score"] == 1

        # Moved out of the line of fire, every shot misses.
        dodge = [{"frame": 1, "hold": "d", "frames": 30}] + [{"frame": f, "tap": "space"} for f in (40, 55)]
        missed = await play(s, 100, dodge, ["Ship", "Enemy"])
        assert missed["entities"]["Ship"]["position"][0] > 2
        assert missed["entities"]["Enemy"]["attributes"]["health"] == 3
        await finish(s)

    over_stdio(tmp_path, task)


# --- a 3D place to walk around --------------------------------------------------------

WALK = '''"""Walks with WASD (W is -z), with gravity; remembers its lowest point."""

SPEED = 4.0
GRAVITY = 20.0


def start(entity, ctx):
    entity.state["vy"] = 0.0
    entity.attributes["lowest"] = entity.transform.position[1]


def update(entity, ctx):
    x = ctx.input.axis("a", "d")
    z = ctx.input.axis("w", "s")
    vy = -1.0 if entity.grounded else entity.state["vy"] - GRAVITY * ctx.time.delta
    entity.state["vy"] = vy
    entity.character_velocity = (x * SPEED, vy, z * SPEED)
    entity.attributes["lowest"] = min(entity.attributes["lowest"], entity.transform.position[1])
    entity.attributes["grounded"] = entity.grounded
'''


def test_a_3d_walk(tmp_path: Path) -> None:
    async def task(s: Session) -> None:
        await s.ok("new_project", {"name": "stroll", "template": "empty", "python_env": False})
        await s.client.get_prompt("make_3d_walk", {"theme": "a quiet harbour town"})

        # Ground with a hill ahead, a path of sand, landmarks and a lamp.
        await s.ok("add_entity", {"scene": S, "kind": "Terrain", "name": "Land"})
        hill = await s.ok(
            "sculpt_terrain",
            {"scene": S, "entity": "Land", "tool": "raise", "at": [0, -12], "radius": 6, "strength": 0.6, "dabs": 40},
        )
        assert hill["height"] > 2
        await s.ok("sculpt_terrain", {"scene": S, "entity": "Land", "tool": "sand", "at": [0, 0], "radius": 3})
        await s.ok(
            "edit_scene",
            {
                "scene": S,
                "calls": [
                    {"method": "entity.create", "params": {"kind": "Pillar", "name": "Pillar", "position": [4, 0, -6]}},
                    {"method": "entity.create", "params": {"kind": "Arch", "name": "Gate", "position": [7, 0, -4]}},
                    {"method": "entity.create", "params": {"kind": "Point Light", "name": "Lamp", "position": [2, 3, -2]}},
                    {"method": "entity.create", "params": {"kind": "Player", "name": "Walker", "position": [0, 3, 0]}},
                ],
            },
        )
        await write(s, "scripts/walk.py", WALK, attach="Walker")

        # It lands, then walks forward up the hill, never through the ground.
        report = await play(s, 240, [{"frame": 60, "hold": "w", "frames": 180}], ["Walker"])
        walker = report["entities"]["Walker"]
        assert walker["position"][2] < -6, walker
        assert walker["position"][1] > 2, walker  # up on the hill
        assert walker["attributes"]["lowest"] > 0.5 and walker["attributes"]["grounded"] is True

        picture = await s.raw("screenshot", {"frame": 30, "size": "320x180"})
        assert not picture.is_error  # a picture with a GPU, a note without
        await finish(s)

    over_stdio(tmp_path, task)
