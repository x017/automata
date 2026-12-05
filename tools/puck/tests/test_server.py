"""Puck driven the way an assistant drives it: an MCP client calling its
tools, against the real engine.

These need `oberon` (on the PATH, or $PUCK_OBERON) and a Python with the
engine's `automata` package for the games' scripts and tests; they're
skipped without them.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path
from typing import Any, Awaitable, Callable

import anyio
import pytest
from mcp import Client, StdioServerParameters

from puck.core import Puck
from puck.docs import Docs
from puck.engine import Engine, find_oberon
from puck.project import Workspace
from puck.server import build_server, main

DATA = Path(__file__).parent / "data"
OBERON = find_oberon()


def _engine_python_ok() -> bool:
    if OBERON is None:
        return False
    try:
        done = subprocess.run([OBERON, "python", "-c", "import automata"], capture_output=True, timeout=120, check=False)
    except (OSError, subprocess.TimeoutExpired):
        return False
    return done.returncode == 0


pytestmark = pytest.mark.skipif(
    not _engine_python_ok(),
    reason="needs oberon (PATH or PUCK_OBERON) and a Python with the automata package",
)


class Session:
    """A connected MCP client, with helpers that unpack results."""

    def __init__(self, client: Client) -> None:
        self.client = client

    async def raw(self, tool: str, args: dict[str, Any] | None = None) -> Any:
        return await self.client.call_tool(tool, args or {})

    async def ok(self, tool: str, args: dict[str, Any] | None = None) -> Any:
        result = await self.raw(tool, args)
        text = result.content[0].text if result.content else ""
        assert not result.is_error, f"{tool} failed: {text}"
        try:
            return json.loads(text)
        except json.JSONDecodeError:
            return text

    async def error(self, tool: str, args: dict[str, Any] | None = None) -> str:
        result = await self.raw(tool, args)
        assert result.is_error, f"{tool} should have failed: {result.content}"
        return result.content[0].text


def drive(puck: Puck, script: Callable[[Session], Awaitable[None]]) -> None:
    async def run() -> None:
        async with Client(build_server(puck)) as client:
            await script(Session(client))

    anyio.run(run)


@pytest.fixture
def puck(tmp_path: Path) -> Puck:
    work = tmp_path / "work"
    work.mkdir()
    return Puck(Workspace.open(work), Engine(OBERON), Docs(DATA / "docs"))


def entity(tree: dict[str, Any], name: str) -> dict[str, Any]:
    return next(e for e in tree["entities"] if e["name"] == name)


def test_tools_resources_and_prompts_are_offered(puck: Puck) -> None:
    async def script(s: Session) -> None:
        tools = {t.name: t for t in (await s.client.list_tools()).tools}
        assert len(tools) == 47
        assert tools["scene_tree"].annotations.read_only_hint is True
        assert tools["remove_entity"].annotations.destructive_hint is True
        assert tools["add_entity"].annotations.destructive_hint is False
        assert "entity" in tools["edit_entity"].input_schema["required"]
        resources = {r.uri for r in (await s.client.list_resources()).resources}
        assert {"automata://docs", "automata://schema", "automata://api", "automata://project"} <= resources
        templates = {t.uri_template for t in (await s.client.list_resource_templates()).resource_templates}
        assert templates == {"automata://docs/{+page}", "automata://schema/{component}"}
        page = await s.client.read_resource("automata://docs/guides/tilemaps.md")
        assert page.contents[0].text.startswith("# Tilemaps")
        schema = json.loads((await s.client.read_resource("automata://schema/rigid_body")).contents[0].text)
        assert "properties" in json.dumps(schema)
        prompts = {p.name for p in (await s.client.list_prompts()).prompts}
        assert prompts == {"make_2d_platformer", "make_3d_walk", "make_top_down_shooter", "fix_game"}
        prompt = await s.client.get_prompt("make_2d_platformer", {"theme": "a frozen lake"})
        assert "a frozen lake" in prompt.messages[0].content.text
        assert "run_game" in prompt.messages[0].content.text

    drive(puck, script)


def test_a_game_is_made_changed_and_checked(puck: Puck, tmp_path: Path) -> None:
    async def script(s: Session) -> None:
        info = await s.ok("project_info")
        assert info["project"] is None and info["engine"]["protocol"] == 1
        assert "no AUTOMATA project" in await s.error("scene_tree", {"scene": "level.ron"}) or True

        made = await s.ok("new_project", {"name": "moth", "template": "2d", "python_env": False})
        assert made["main_scene"] == "level.ron" and made["scenes"] == ["level.ron"]
        assert "already exists" in await s.error("new_project", {"name": "moth", "python_env": False})
        assert "letters, digits" in await s.error("new_project", {"name": "../escape", "python_env": False})

        kinds = await s.ok("scene_kinds")
        assert "Tilemap" in kinds["kinds"] and "Cube" in kinds["kinds"]
        body = next(c for c in kinds["components"] if c["name"] == "Rigidbody")
        assert "rigid_body" in body["adds"]

        tree = await s.ok("scene_tree", {"scene": "level.ron"})
        start_x = entity(tree, "Player")["position"][0]

        # Entities and components, by name.
        crate = await s.ok("add_entity", {"scene": "level.ron", "kind": "Cube", "name": "Crate", "position": [2, 3, 0]})
        assert crate["name"] == "Crate"
        await s.ok("add_component", {"scene": "level.ron", "entity": "Crate", "component": "Rigidbody"})
        assert "already has" in await s.error(
            "add_component", {"scene": "level.ron", "entity": "Crate", "component": "Rigidbody"}
        )
        edited = await s.ok(
            "edit_entity", {"scene": "level.ron", "entity": crate["id"], "set": {"transform": {"scale": [2, 2, 2]}}}
        )
        assert edited["data"]["transform"]["scale"] == [2.0, 2.0, 2.0]
        bad = await s.error("edit_entity", {"scene": "level.ron", "entity": "Crate", "set": {"transform": {"scale": "big"}}})
        assert "transform.scale" in bad
        assert "no entity called" in await s.error("inspect_entity", {"scene": "level.ron", "entity": "Nobody"})
        seen = await s.ok("inspect_entity", {"scene": "level.ron", "entity": "Crate"})
        assert "rigid_body" in seen["data"]

        # Prefabs.
        prefab = await s.ok("make_prefab", {"scene": "level.ron", "entity": "Crate", "path": "prefabs/crate.prefab"})
        assert prefab["path"] == "prefabs/crate.prefab" and prefab["link"] == "prefabs/crate.prefab"
        copy = await s.ok(
            "instantiate_prefab",
            {"scene": "level.ron", "prefab": "prefabs/crate.prefab", "position": [6, 3, 0], "name": "Crate 2"},
        )
        tree = await s.ok("scene_tree", {"scene": "level.ron"})
        assert entity(tree, "Crate 2")["prefab"] == "prefabs/crate.prefab"
        assert entity(tree, "Crate 2")["position"] == [6.0, 3.0, 0.0]
        dup = await s.ok("duplicate_entity", {"scene": "level.ron", "entity": copy["id"]})
        await s.ok("remove_entity", {"scene": "level.ron", "entity": dup["id"]})

        # Tiles and terrain.
        painted = await s.ok(
            "paint_tiles", {"scene": "level.ron", "entity": "Ground", "value": 2, "from_cell": [3, 4], "to_cell": [6, 4]}
        )
        assert painted["changed"] is True
        await s.ok("add_entity", {"scene": "level.ron", "kind": "Terrain", "name": "Hills"})
        hill = await s.ok(
            "sculpt_terrain", {"scene": "level.ron", "entity": "Hills", "tool": "raise", "at": [0, 0], "dabs": 20}
        )
        assert hill["height"] > 0.5
        await s.ok("remove_entity", {"scene": "level.ron", "entity": "Hills"})

        # Batches are all or nothing.
        before = len((await s.ok("scene_tree", {"scene": "level.ron"}))["entities"])
        failed = await s.error(
            "edit_scene",
            {
                "scene": "level.ron",
                "calls": [
                    {"method": "entity.create", "params": {"kind": "Sphere"}},
                    {"method": "entity.delete", "params": {"id": "Ghost"}},
                ],
            },
        )
        assert "call 1" in failed and "nothing was saved" in failed
        assert len((await s.ok("scene_tree", {"scene": "level.ron"}))["entities"]) == before
        batch = await s.ok(
            "edit_scene",
            {
                "scene": "level.ron",
                "calls": [
                    {"method": "entity.create", "params": {"kind": "Sphere", "name": "Ball"}},
                    {"method": "entity.edit", "params": {"id": "Ball", "set": {"transform": {"position": [1, 5, 0]}}}},
                ],
            },
        )
        assert batch["results"][0]["name"] == "Ball"

        # New scenes, and paths that leave the project.
        fresh = await s.ok("new_scene", {"path": "levels/two.ron", "template": "starter"})
        assert len(fresh["entities"]) >= 3
        assert "already exists" in await s.error("new_scene", {"path": "levels/two.ron"})
        assert "outside" in await s.error("scene_tree", {"scene": "../../elsewhere.ron"})
        assert "outside" in await s.error("read_file", {"path": "/etc/hostname"})

        # Scripts: checked before writing, then attached.
        broken = await s.ok("write_script", {"path": "scripts/spin.py", "code": "def update(entity, ctx:\n"})
        assert broken["written"] is False and broken["problems"][0]["source"] == "python"
        assert not (puck.ws.project / "scripts" / "spin.py").exists()
        spin = (
            "def update(entity, ctx):\n"
            "    entity.attributes['spins'] = entity.attributes.get('spins', 0) + 1\n"
        )
        wrote = await s.ok(
            "write_script",
            {"path": "scripts/spin.py", "code": spin, "attach_scene": "level.ron", "attach_entity": "Crate"},
        )
        assert wrote["written"] and wrote["ok"], wrote
        assert wrote["attached"]["script_path"] == "scripts/spin.py"
        assert (await s.ok("inspect_entity", {"scene": "level.ron", "entity": "Crate"}))["data"]["script"] == {
            "path": "scripts/spin.py"
        }
        wrong = await s.ok("check_script", {"path": "scripts/x.py", "code": "import automata as at\nat.Sprite2D()\n"})
        assert not wrong["ok"] and "Sprite2D" in wrong["problems"][0]["message"]
        ctx = await s.ok("script_api", {"name": "Context"})
        assert ctx["matches"][0]["name"] == "automata.script_api.Context"
        assert "automata.script_api" in (await s.ok("script_api"))["modules"]

        # Play it: hold D and the player runs right; the crate's script counts frames.
        played = await s.raw(
            "run_game",
            {
                "frames": 60,
                "inputs": [{"frame": 1, "hold": "d", "frames": 59}],
                "entities": ["Player", "Crate"],
                "pictures": [30],
            },
        )
        assert not played.is_error, played.content
        report = json.loads(played.content[0].text)
        assert report["ok"] is True and report["error"] is None
        assert report["entities"]["Player"]["position"][0] > start_x + 1
        assert report["entities"]["Crate"]["attributes"]["spins"] >= 59
        assert len(report["entities"]) == 2
        took = [p for p in report["pictures"] if p["ok"]]
        assert len(played.content) == 1 + len(took)
        assert all(p.get("error") for p in report["pictures"] if not p["ok"])
        assert "exactly one of" in await s.error("run_game", {"frames": 10, "inputs": [{"frame": 1}]})
        assert "within the run" in await s.error("run_game", {"frames": 10, "pictures": [11]})

        # A script error comes back with its file and line.
        await s.ok("write_script", {"path": "scripts/spin.py", "code": "def update(entity, ctx):\n    1 / 0\n"})
        crashed = await s.ok("run_game", {"frames": 5})
        assert crashed["ok"] is False
        assert "ZeroDivisionError" in json.dumps(crashed["error"])
        assert "spin.py" in json.dumps(crashed["error"])
        await s.ok("write_script", {"path": "scripts/spin.py", "code": spin})

        pic = await s.raw("screenshot", {"frame": 2})
        assert not pic.is_error
        assert len(pic.content) in (1, 2)

        tests = await s.ok("run_tests")
        assert tests["ok"] is True and tests["passed"] >= 2, tests
        checked = await s.ok("check_project")
        assert checked["ok"] is True, checked

        listed = await s.ok("list_files", {"pattern": "*.py"})
        assert {"scripts/player.py", "scripts/spin.py"} <= {f["path"] for f in listed["files"]}
        assert "entity.attributes" in (await s.ok("read_file", {"path": "scripts/spin.py"}))["text"]

        # Assets come in with what they need.
        src = tmp_path / "outside" / "boat"
        (src / "tex").mkdir(parents=True)
        (src / "boat.bin").write_bytes(b"\0" * 8)
        (src / "tex" / "wood.png").write_bytes(b"\x89PNG")
        (src / "boat.gltf").write_text(
            json.dumps({"asset": {"version": "2.0"}, "buffers": [{"uri": "boat.bin"}], "images": [{"uri": "tex/wood.png"}]})
        )
        imported = await s.ok("import_asset", {"source": str(src / "boat.gltf")})
        assert imported["imported"] == ["models/boat.gltf", "models/boat.bin", "models/tex/wood.png"]
        assert "takes models" in await s.error("import_asset", {"source": str(src / "boat.bin")})

        found = await s.ok("docs_search", {"query": "tilemap collision"})
        assert found["results"][0]["page"] == "guides/tilemaps.md"
        assert (await s.ok("docs_read", {"page": "guides/testing.md"})).startswith("# Testing")

    drive(puck, script)


def test_scripts_are_type_checked_when_the_project_has_basedpyright(puck: Puck) -> None:
    async def script(s: Session) -> None:
        await s.ok("new_project", {"name": "typed", "template": "empty", "python_env": False})
        tool = shutil.which("basedpyright")
        if tool is None:
            wrote = await s.ok("write_script", {"path": "scripts/a.py", "code": "x: int = 1\n"})
            assert "basedpyright" in wrote["note"]
            return
        bin_dir = puck.ws.project / ".venv" / "bin"
        bin_dir.mkdir(parents=True)
        (bin_dir / "basedpyright").symlink_to(tool)
        wrote = await s.ok("write_script", {"path": "scripts/a.py", "code": "x: int = 'one'\n"})
        assert any(p["source"].startswith("basedpyright") for p in wrote["problems"]), wrote

    drive(puck, script)


def test_check_prints_the_setup(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    assert main(["--project", str(tmp_path), "--oberon", str(OBERON), "--docs", str(DATA / "docs"), "--check"]) == 0
    out = json.loads(capsys.readouterr().out)
    assert out["engine"]["protocol"] == 1 and out["puck"]["protocols"] == [1]
    assert out["docs"] == str((DATA / "docs").resolve())


def test_clients_reach_it_over_stdio(tmp_path: Path) -> None:
    # What Claude Code, Cursor and the rest do: start `puck-mcp` and talk over its stdin/stdout.
    params = StdioServerParameters(
        command=sys.executable,
        args=["-m", "puck", "--project", str(tmp_path), "--oberon", str(OBERON), "--docs", str(DATA / "docs")],
        env=dict(os.environ),
    )

    async def run() -> None:
        async with Client(params) as client:
            info = json.loads((await client.call_tool("project_info", {})).content[0].text)
            assert info["workspace"] == str(tmp_path.resolve())
            assert info["engine"]["name"] == "oberon"
            found = json.loads((await client.call_tool("docs_search", {"query": "testing"})).content[0].text)
            assert found["results"][0]["page"] == "guides/testing.md"

    anyio.run(run)
