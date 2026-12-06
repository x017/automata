"""Puck's parts on their own: the workspace, scripts, docs and the engine
handshake. None of these need the engine installed."""

from __future__ import annotations

import json
import os
import stat
import sys
from pathlib import Path

import pytest

from puck.clients import CLIENTS, client_config
from puck.docs import Docs, DocsError, find_local_docs
from puck.engine import Engine, EngineError, Output, parse_answer
from puck.project import PathError, Workspace, kind_of
from puck.scripts import ApiIndex, check_source
from puck.server import main

DATA = Path(__file__).parent / "data"


# --- the workspace ------------------------------------------------------------------


@pytest.fixture
def game(tmp_path: Path) -> Workspace:
    root = tmp_path / "work"
    (root / "game" / "scripts").mkdir(parents=True)
    (root / "game" / "build.ron").write_text('BuildConfig(name: "Moth", start_scene: Some("level.ron"))\n')
    (root / "game" / "level.ron").write_text("(version: 1, entities: [])\n")
    (root / "game" / "mat.ron").write_text("(albedo: (1, 1, 1))\n")
    (root / "game" / "scripts" / "player.py").write_text("def update(entity, ctx):\n    pass\n")
    (root / "game" / ".venv" / "lib").mkdir(parents=True)
    (root / "game" / ".venv" / "lib" / "hidden.py").write_text("")
    (tmp_path / "secret.txt").write_text("not yours")
    return Workspace.open(root)


def test_the_project_inside_the_workspace_is_found(game: Workspace) -> None:
    assert game.project == game.root / "game"
    info = game.info()
    assert info["name"] == "Moth"
    assert info["main_scene"] == "level.ron"
    assert info["scenes"] == ["level.ron"]
    assert info["scripts"] == ["scripts/player.py"]
    assert info["has_venv"] is True


def test_listing_skips_tool_folders_and_tells_kinds(game: Workspace) -> None:
    files, cut = game.files()
    kinds = {f["path"]: f["kind"] for f in files}
    assert not cut
    assert kinds == {
        "build.ron": "build settings",
        "level.ron": "scene",
        "mat.ron": "ron",
        "scripts/player.py": "script",
    }
    only, _ = game.files(pattern="*.py")
    assert [f["path"] for f in only] == ["scripts/player.py"]
    assert kind_of(Path("x.glb")) == "model"


@pytest.mark.parametrize("bad", ["../../secret.txt", "../../../etc/passwd", "/etc/passwd", "", "a\x00b"])
def test_paths_outside_the_workspace_are_refused(game: Workspace, bad: str) -> None:
    with pytest.raises(PathError):
        game.resolve(bad)


@pytest.mark.skipif(sys.platform == "win32", reason="symlinks need privileges on Windows")
def test_symlinks_out_of_the_workspace_are_refused(game: Workspace, tmp_path: Path) -> None:
    (game.project / "out").symlink_to(tmp_path)
    with pytest.raises(PathError, match="outside"):
        game.resolve("out/secret.txt")
    # Listings don't follow it either.
    assert all(not f["path"].startswith("out/") for f in game.files()[0])


def test_resolve_checks_suffix_and_existence(game: Workspace) -> None:
    assert game.resolve("level.ron", exists=True, suffixes=(".ron",)).name == "level.ron"
    with pytest.raises(PathError, match="end in"):
        game.resolve("scripts/player.py", suffixes=(".ron",))
    with pytest.raises(PathError, match="no nope.ron"):
        game.resolve("nope.ron", exists=True)


def test_reading_pages_through_lines(game: Workspace) -> None:
    (game.project / "long.txt").write_text("\n".join(f"line {i}" for i in range(1, 11)))
    part = game.read_text("long.txt", offset=4, limit=3)
    assert part["text"] == "line 4\nline 5\nline 6"
    assert (part["from"], part["to"], part["lines"], part["more"]) == (4, 6, 10, True)
    (game.project / "blob.bin").write_bytes(b"\x00\x01" * 10)
    with pytest.raises(PathError, match="isn't a text file"):
        game.read_text("blob.bin")


def test_an_empty_folder_has_no_project(tmp_path: Path) -> None:
    ws = Workspace.open(tmp_path)
    assert ws.project == tmp_path.resolve()
    assert ws.info()["project"] is None


# --- scripts ------------------------------------------------------------------------


@pytest.fixture(scope="module")
def api() -> ApiIndex:
    return ApiIndex(DATA / "automata")


def test_the_api_index_reads_stubs_sources_and_init_attributes(api: ApiIndex) -> None:
    overview = api.overview()["modules"]
    assert {e["name"] for e in overview["automata"]} == {"Scene", "Sprite", "Key", "run_scene"}
    assert {e["name"] for e in overview["automata.script_api"]} == {"Input", "Transform", "Context", "Entity"}
    ctx = api.lookup("Context")["matches"][0]
    members = {m["name"].rsplit(".", 1)[1]: m for m in ctx["members"]}
    assert members["input"]["signature"] == "input: Input"
    assert members["input"]["summary"] == "Keys, buttons and the mouse."
    assert "_host" not in members
    size = api.lookup("Sprite.size")["matches"][0]
    assert (size["kind"], size["signature"], size["doc"]) == ("property", "size: tuple[float, float]", "Width and height.")
    load = api.lookup("at.Scene.load")["matches"][0]
    assert load["signature"] == "load(path: str) -> Scene"
    assert api.lookup("Input.axis")["matches"][0]["signature"] == "axis(negative: str, positive: str) -> float"


def test_unknown_names_get_close_matches(api: ApiIndex) -> None:
    missing = api.lookup("Sprit")
    assert missing["matches"] == [] and "automata.Sprite" in missing["similar"]


def test_checks_find_syntax_unknown_names_and_bad_hooks(api: ApiIndex) -> None:
    code = (
        "import automata as at\n"
        "from automata import Scene, Sprite2D\n"
        "from automata.script_api import Context\n"
        "def start(entity, ctx):\n"
        "    at.run_scene('x')\n"
        "    at.Vec9(1)\n"
        "    at.script_api\n"
        "def update(entity):\n"
        "    pass\n"
        "async def stop(entity, ctx):\n"
        "    pass\n"
    )
    found = [(p["line"], p["message"]) for p in check_source(code, "x.py", api)]
    assert (2, "automata has no Sprite2D; did you mean Sprite?") in found
    assert any(line == 6 and "no Vec9" in msg for line, msg in found)
    assert any(line == 8 and "update(entity, ctx)" in msg for line, msg in found)
    assert any(line == 10 and "plain def" in msg for line, msg in found)
    assert len(found) == 4, found
    syntax = check_source("def f(:\n", "x.py", api)
    assert syntax[0]["source"] == "python" and syntax[0]["line"] == 1
    assert check_source("def update(entity, ctx):\n    pass\n", "x.py", None) == []


def test_checks_find_names_the_entity_does_not_have(api: ApiIndex) -> None:
    code = (
        "def update(entity, ctx):\n"
        "    x = entity.position[0]\n"
        "    entity.despwan()\n"
        "    entity.transform.position\n"
        "    entity.name, entity.id, entity.despawn()\n"
        "    ctx.anything_goes\n"  # Context answers names it doesn't list
        "def start(me, c):\n"
        "    me.colour\n"
        "def helper(entity):\n"
        "    entity.whatever\n"  # not a hook: its parameter could be anything
        "def stop(entity, ctx):\n"
        "    entity = ctx.scene\n"
        "    entity.find('x')\n"  # reassigned: no longer the entity
    )
    found = [(p["line"], p["message"]) for p in check_source(code, "x.py", api)]
    assert found == [
        (2, "Entity has no position; did you mean entity.transform.position?"),
        (3, "Entity has no despwan; did you mean entity.despawn?"),
        (8, "Entity has no colour; script_api('Entity') lists what it has"),
    ], found


# --- docs ---------------------------------------------------------------------------


@pytest.fixture
def docs() -> Docs:
    return Docs(DATA / "docs")


def test_docs_index_read_and_search(docs: Docs) -> None:
    pages = {p.page: p for p in docs.index()}
    assert set(pages) == {"README.md", "guides/tilemaps.md", "guides/testing.md"}
    assert pages["guides/tilemaps.md"].section == "Guides"
    assert docs.read("guides/testing").startswith("# Testing")
    assert docs.read("docs/wiki/guides/testing.md").startswith("# Testing")
    found = docs.search("tilemap collision")["results"]
    assert found[0]["page"] == "guides/tilemaps.md"
    assert "collide" in found[0]["snippet"]


@pytest.mark.parametrize("bad", ["../secrets.md", "/etc/passwd", "guides/../../x.md", "a b.md"])
def test_docs_refuse_odd_page_names(docs: Docs, bad: str) -> None:
    with pytest.raises(DocsError):
        docs.read(bad)


def test_docs_download_once_into_the_cache(tmp_path: Path) -> None:
    online = (DATA / "docs").resolve().as_uri() + "/"
    cache = tmp_path / "cache"
    docs = Docs(None, online=online, cache=cache)
    assert docs.read("guides/tilemaps.md").startswith("# Tilemaps")
    assert (cache / "wiki" / "guides" / "tilemaps.md").exists()
    # Searching uses the cached text for snippets, without downloading the rest.
    found = docs.search("collision layer")["results"]
    assert found[0]["page"] == "guides/tilemaps.md" and "snippet" in found[0]
    with pytest.raises(DocsError):
        docs.read("guides/nope.md")


def test_local_docs_are_found_above_a_project(tmp_path: Path) -> None:
    (tmp_path / "docs" / "wiki").mkdir(parents=True)
    (tmp_path / "docs" / "wiki" / "README.md").write_text("# x")
    (tmp_path / "examples" / "game").mkdir(parents=True)
    assert find_local_docs(tmp_path / "examples" / "game") == (tmp_path / "docs").resolve()
    assert find_local_docs(tmp_path, str(tmp_path)) == (tmp_path / "docs").resolve()
    assert find_local_docs(tmp_path, str(tmp_path / "examples")) is None


# --- the engine handshake --------------------------------------------------------------


def fake_oberon(tmp_path: Path, version: dict | str) -> str:
    """A stand-in `oberon` that answers --version with `version`."""
    script = tmp_path / ("oberon.py" if sys.platform == "win32" else "oberon")
    text = version if isinstance(version, str) else json.dumps(version)
    script.write_text(f"#!{sys.executable}\nimport sys\nprint({text!r})\nsys.exit(0)\n")
    script.chmod(script.stat().st_mode | stat.S_IEXEC)
    return str(script)


@pytest.mark.skipif(sys.platform == "win32", reason="the fake engine is a shebang script")
def test_a_protocol_puck_doesnt_know_is_refused_clearly(tmp_path: Path) -> None:
    newer = Engine(fake_oberon(tmp_path, {"name": "oberon", "version": "9.0.0", "protocol": 99}))
    with pytest.raises(EngineError, match=r"protocol 99.*Update Puck"):
        newer.version()
    (tmp_path / "old").mkdir()
    older = Engine(fake_oberon(tmp_path / "old", {"name": "oberon", "version": "0.0.1", "protocol": 0}))
    with pytest.raises(EngineError, match=r"protocol 0.*Update Oberon"):
        older.run_json(["test", "--json"])


@pytest.mark.skipif(sys.platform == "win32", reason="the fake engine is a shebang script")
def test_a_supported_engine_is_accepted(tmp_path: Path) -> None:
    engine = Engine(fake_oberon(tmp_path, {"name": "oberon", "version": "0.1.0", "protocol": 1}))
    assert engine.version()["version"] == "0.1.0"


def test_a_missing_engine_says_how_to_fix_it(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.delenv("PUCK_OBERON", raising=False)
    monkeypatch.setenv("PATH", str(tmp_path))
    with pytest.raises(EngineError, match="PUCK_OBERON"):
        Engine().version()
    with pytest.raises(EngineError, match="can't find the oberon program at /nowhere/oberon"):
        Engine("/nowhere/oberon").version()


def test_answers_are_read_even_after_chatter() -> None:
    out = Output(1, 'warming up\n{"protocol": 1, "ok": false}\n', "")
    assert parse_answer(out, ["test"]) == {"protocol": 1, "ok": False}
    with pytest.raises(EngineError, match="didn't answer in JSON"):
        parse_answer(Output(1, "Traceback: boom", ""), ["run"])
    with pytest.raises(EngineError, match="printed nothing"):
        parse_answer(Output(2, "", "usage: …"), ["run"])


def test_environment_variable_names_the_engine(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    fake = tmp_path / "my-oberon"
    fake.write_text("")
    monkeypatch.setenv("PUCK_OBERON", str(fake))
    assert Engine().command == str(fake)
    assert os.environ["PUCK_OBERON"] == str(fake)


# --- client setup ---------------------------------------------------------------------


def _snippet(text: str, opener: str) -> str:
    start = text.index(opener)
    return text[start : text.index("\n\n", start)]


@pytest.mark.parametrize("client", CLIENTS)
def test_client_config_is_ready_to_paste(client: str, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    import shutil

    monkeypatch.setattr(shutil, "which", lambda name: f"/opt/bin/{name}" if name == "uvx" else None)
    text = client_config(client, tmp_path, "/opt/oberon/oberon")
    project = str(tmp_path.resolve())
    if client in ("cursor", "vscode", "claude-desktop"):
        config = json.loads(_snippet(text, "{"))
        server = config["servers" if client == "vscode" else "mcpServers"]["puck"]
        if client == "vscode":
            assert server["type"] == "stdio"
        # Desktop apps don't see the shell's PATH: absolute paths there.
        assert server["command"] == ("/opt/bin/uvx" if client == "claude-desktop" else "uvx")
        assert server["args"] == ["puck-mcp", "--project", project, "--oberon", "/opt/oberon/oberon"]
    else:
        add = next(line for line in text.splitlines() if line.strip().startswith(("claude mcp add", "codex mcp add")))
        assert add.split(" -- ", 1)[1].split()[:3] == ["uvx", "puck-mcp", "--project"]
    if client == "codex":
        try:
            import tomllib
        except ImportError:  # Python 3.10
            return
        table = tomllib.loads(_snippet(text, "[mcp_servers.puck]"))["mcp_servers"]["puck"]
        assert table["command"] == "uvx" and table["args"][0] == "puck-mcp"


def test_client_config_from_the_command_line(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    assert main(["--project", str(tmp_path), "--client-config", "cursor"]) == 0
    assert '"mcpServers"' in capsys.readouterr().out
    with pytest.raises(SystemExit):
        main(["--client-config", "notepad"])
    with pytest.raises(ValueError, match="Puck knows"):
        client_config("notepad", tmp_path)


# --- release metadata -------------------------------------------------------------------

PACKAGE = Path(__file__).resolve().parent.parent


def test_the_release_metadata_agrees() -> None:
    """pyproject.toml, puck.__version__, server.json (the MCP registry's
    entry) and the README's ownership line must say the same things."""
    import re

    import puck

    pyproject = (PACKAGE / "pyproject.toml").read_text(encoding="utf-8")
    name = re.search(r'^name = "(.+)"$', pyproject, re.M)
    version = re.search(r'^version = "(.+)"$', pyproject, re.M)
    assert name and version
    server = json.loads((PACKAGE / "server.json").read_text(encoding="utf-8"))
    assert puck.__version__ == version.group(1) == server["version"]
    package = server["packages"][0]
    assert package["registryType"] == "pypi" and package["identifier"] == name.group(1)
    assert package["version"] == version.group(1)
    assert len(server["description"]) <= 100 and len(server["title"]) <= 100
    assert re.fullmatch(r"io\.github\.[A-Za-z0-9-]+/[a-zA-Z0-9._-]+", server["name"])
    readme = (PACKAGE / "README.md").read_text(encoding="utf-8")
    assert f"<!-- mcp-name: {server['name']} -->" in readme
    # PyPI shows the README on its own: no links relative to the repository.
    assert not re.search(r"\]\((?!https?://|#)", readme)
