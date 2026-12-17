"""Runs an exported game: ``python -m automata.player <game folder> [options]``.

The exported game's launcher calls this with the bundled runtime. The game
folder holds ``game.json`` (written by ``automata-cli``) and the
project's scenes, scripts, and assets.

``game.json`` either names a ``main`` script (a code-first game such as
``oop_platformer.py``) or a ``start_scene`` (an Oberon project, run with its
behaviour scripts through ``automata.run_scene``).

``touch_controls`` (from ``build.ron``) sets up the on-screen thumbsticks
and buttons of a scene game (``ctx.input.touch_controls``).

``steam`` (``{"app_id": 480, "restart": false}``, from ``build.ron``)
connects to Steam before the window opens, so the overlay can draw over
it (see ``automata.steam``). With ``restart`` a copy started outside
Steam asks Steam to start it and ends.

Saves and settings (``ctx.save``, ``ctx.settings``) go to a folder named
after the game in the player's user-data folder (see
``automata.script_api.user_data_dir``; ``$AUTOMATA_SAVE_DIR`` overrides it).

Options: ``--headless`` (no window), ``--frames N`` (stop after N frames)
and ``--fixed-delta SECONDS`` (headless: every frame advances by exactly
that much; benchmarks use it). Anything else is passed on to a ``main``
script in ``sys.argv``.

**Dedicated servers.** ``server`` in ``game.json`` (``{"port": 7777,
"max_players": 8, "name": "..."}``, written by ``automata-cli build
--target server``), or the ``--server`` option on any desktop build, runs
the game as a dedicated server: headless, until stopped (Ctrl+C or
SIGTERM, which say goodbye to the players), hosting on ``port`` for up to
``max_players`` players as a server that isn't a player itself (see
``ctx.net.dedicated``). ``--port N``, ``--max-players N`` and ``--name
NAME`` override ``game.json``, and the ``AUTOMATA_NET_*`` environment
variables override both (see ``script_api.NET_HOST_ENV``).
"""

import json
import os
import runpy
import sys
from typing import Any, Dict, List, Optional


def _options(argv: List[str], server: bool = False) -> Dict[str, Any]:
    """Reads the options; ``--port``, ``--max-players`` and ``--name`` only
    for a server (``server``, or ``--server`` given), so a ``main`` script
    still gets its own."""
    opts: Dict[str, Any] = {"headless": False, "frames": None, "fixed_delta": None, "rest": [],
                            "server": False, "port": None, "max_players": None, "name": None}
    valued = {"--port": ("port", int), "--max-players": ("max_players", int),
              "--name": ("name", str)}
    i = 0
    while i < len(argv):
        arg = argv[i]
        key, _, value = arg.partition("=")
        if arg == "--headless":
            opts["headless"] = True
        elif arg == "--server":
            opts["server"] = True
        elif (server or "--server" in argv) and key in valued and (value or i + 1 < len(argv)):
            name, kind = valued[key]
            if not value:
                i += 1
                value = argv[i]
            opts[name] = kind(value)
        elif arg == "--frames" and i + 1 < len(argv):
            opts["frames"] = int(argv[i + 1])
            i += 1
        elif arg.startswith("--frames="):
            opts["frames"] = int(arg.split("=", 1)[1])
        elif arg == "--fixed-delta" and i + 1 < len(argv):
            opts["fixed_delta"] = float(argv[i + 1])
            i += 1
        elif arg.startswith("--fixed-delta="):
            opts["fixed_delta"] = float(arg.split("=", 1)[1])
        else:
            opts["rest"].append(arg)
        i += 1
    return opts


def main(argv: Optional[List[str]] = None) -> int:
    argv = list(sys.argv[1:] if argv is None else argv)
    if not argv:
        print("usage: python -m automata.player <game folder> [--headless] [--frames N]", file=sys.stderr)
        return 2
    folder = argv.pop(0)
    # Windows verbatim paths (\\?\C:\...) break "/"-joined relative paths.
    if folder.startswith("\\\\?\\") and folder[5:6] == ":":
        folder = folder[4:]
    folder = os.path.abspath(folder)
    with open(os.path.join(folder, "game.json"), encoding="utf-8") as f:
        manifest = json.load(f)
    opts = _options(argv, server=isinstance(manifest.get("server"), dict))
    server = _server_settings(manifest, opts)
    if server is not None:
        opts["headless"] = True
    os.chdir(folder)
    if folder not in sys.path:
        sys.path.insert(0, folder)
    # Which engine build the game runs on, first in logs/last_run.log (and
    # the browser console): the version alone stays the same while fixes
    # land, so this is what a bug report needs.
    _say_engine_build()
    if _start_steam(manifest.get("steam"), folder) == "restarting":
        return 0

    if server is not None:
        _announce(manifest, server)
        _stop_on_sigterm()

    main_script = manifest.get("main")
    if main_script:
        path = os.path.join(folder, main_script)
        sys.argv = [path] + (["--headless"] if opts["headless"] else []) + opts["rest"]
        if opts["frames"] is not None:
            _limit_frames(opts["frames"])
        try:
            runpy.run_path(path, run_name="__main__")
        except KeyboardInterrupt:
            if server is None:
                raise
            print("server stopped", flush=True)
        return 0

    import automata as at

    scene = os.path.join(folder, manifest["start_scene"])
    game_options: Dict[str, Any] = {"title": manifest.get("name", "AUTOMATA game")}
    resolution = manifest.get("resolution")
    if resolution:
        game_options["resolution"] = (int(resolution[0]), int(resolution[1]))
    if opts["headless"]:
        game_options["headless"] = True
        if opts["fixed_delta"] is not None:
            game_options["fixed_delta"] = opts["fixed_delta"]
    if server is not None:
        # Headless frames otherwise run as fast as they can: a server keeps
        # the game's pace (and leaves the machine's other cores alone).
        game_options["target_fps"] = SERVER_FPS
    from .script_api import user_data_dir

    save_dir = user_data_dir(manifest.get("name") or os.path.basename(folder))
    try:
        frames = at.run_scene(scene, max_frames=opts["frames"], save_dir=save_dir,
                              touch_controls=manifest.get("touch_controls"), **game_options)
    except KeyboardInterrupt:
        if server is None:
            raise
        print("server stopped", flush=True)
        return 0
    except Exception as exc:
        # A script's error: its own lines and a hint, not the engine's.
        from .scripting import script_error

        text = script_error(exc)
        if text is None:
            raise
        print(text, file=sys.stderr, flush=True)
        return 1
    if server is not None:
        print(f"server stopped after {frames} frames", flush=True)
    elif opts["headless"]:
        print(f"ran {frames} frames of {manifest['start_scene']}")
    return 0


def _say_engine_build() -> None:
    try:
        from . import build_label

        print(f"AUTOMATA engine {build_label()}", file=sys.stderr, flush=True)
    except Exception:  # noqa: BLE001 - never stop a game over a log line
        pass


def _server_settings(manifest: Dict[str, Any], opts: Dict[str, Any]) -> Optional[Dict[str, Any]]:
    """The dedicated server's settings, when this run is one (``game.json``'s
    ``server``, or ``--server``), put in the environment that starts the
    game's networking (environment variables already set win)."""
    from .script_api import (NET_DEDICATED_ENV, NET_DEFAULT_PORT, NET_HOST_ENV,
                             NET_MAX_PLAYERS_ENV, NET_SERVER_NAME_ENV)

    config = manifest.get("server")
    if not isinstance(config, dict):
        if not opts["server"]:
            return None
        config = {}
    game = str(manifest.get("name") or "AUTOMATA game")
    port = opts["port"] if opts["port"] is not None else config.get("port", NET_DEFAULT_PORT)
    players = opts["max_players"] if opts["max_players"] is not None else config.get(
        "max_players", 8)
    name = opts["name"] if opts["name"] is not None else (config.get("name") or f"{game} server")
    env = os.environ
    env.setdefault(NET_HOST_ENV, str(int(port)))
    env.setdefault(NET_MAX_PLAYERS_ENV, str(int(players)))
    env.setdefault(NET_SERVER_NAME_ENV, str(name))
    env.setdefault(NET_DEDICATED_ENV, "1")
    return {"port": env[NET_HOST_ENV], "max_players": env[NET_MAX_PLAYERS_ENV],
            "name": env[NET_SERVER_NAME_ENV]}


SERVER_FPS = 60
"""Frames a second a dedicated server runs (Oberon games)."""


def _announce(manifest: Dict[str, Any], server: Dict[str, Any]) -> None:
    version = manifest.get("version") or "?"
    print(f"{server['name']}: {manifest.get('name', 'game')} {version}, dedicated server on UDP "
          f"port {server['port']} for up to {server['max_players']} players (Ctrl+C stops it)",
          flush=True)


def _stop_on_sigterm() -> None:
    """``docker stop``, systemd and ``kill`` send SIGTERM: stop like Ctrl+C,
    so players get a goodbye instead of waiting to time out."""
    import signal

    def stop(_signum: int, _frame: Any) -> None:
        raise KeyboardInterrupt

    try:
        signal.signal(signal.SIGTERM, stop)
    except (ValueError, OSError, AttributeError):  # not the main thread, or no SIGTERM
        pass


def _start_steam(config: Any, folder: str) -> Optional[str]:
    """Connects to Steam when ``game.json`` asks for it (before any window
    opens). Returns ``"restarting"`` when Steam will start the game instead."""
    if not isinstance(config, dict) or not config.get("app_id"):
        return None
    from . import steam

    client = steam.init(int(config["app_id"]), folders=[folder, os.path.dirname(folder)],
                        restart=bool(config.get("restart")))
    if client.status == "restarting through Steam":
        print("steam: starting the game through Steam")
        return "restarting"
    if not client.available:
        print(f"steam: {client.status}; playing without Steam")
    return None


def _limit_frames(frames: int) -> None:
    """Caps every `Game.run` in a code-first game at `frames` frames."""
    import automata as at

    original = at.Game.run

    def run(self: Any, update: Any = None, max_frames: Optional[int] = None) -> int:
        cap = frames if max_frames is None else min(max_frames, frames)
        return original(self, update, max_frames=cap)

    at.Game.run = run  # type: ignore[method-assign]


if __name__ == "__main__":
    sys.exit(main())
