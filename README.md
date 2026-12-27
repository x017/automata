<p align="center">
  <img src="docs/assets/automata-logo.png" alt="AUTOMATA — dark white sci-fi" width="480">
</p>

# AUTOMATA

**A 2D & 3D game engine with a Rust core and Python gameplay scripting.**

Write your game in Python; run it on a native engine. AUTOMATA gives you wgpu
rendering, Rapier physics, Kira audio and an editor (Oberon) for scenes, UI
and play-testing, and keeps every part of a project as a text file you can
read, diff and edit outside the editor.

- **Python-first gameplay.** Behaviour scripts in three styles: decorator,
  procedural and OOP (subclassing).
- **Rust underneath.** A native core, not a Python interpreter drawing
  frames.
- **All-in-one.** Renderer, physics, animation, UI, navigation, networking,
  audio, cutscenes and streamed worlds share one scene and one scripting API.
- **Open and hackable.** Scenes, prefabs, UI and settings are RON/JSON;
  nothing is locked in a binary blob. MIT licensed.

**Who it's for:** indie developers and Python programmers who want to make
2D or 3D games without leaving Python, and anyone who prefers an engine they
can read and modify over one they can only configure.

## Quickstart

The easiest path is the editor. Install Oberon (Linux x86_64 / Windows
64-bit; no admin rights or Python needed):

```console
curl -fsSL https://github.com/x017/automata/releases/download/oberon/install.sh | sh
```

```powershell
irm https://github.com/x017/automata/releases/download/oberon/install.ps1 | iex
```

Then:

```console
oberon new mygame
```

and follow [Your first game in 30 minutes](docs/wiki/tutorials/first-game.md).
Run `oberon self update` to update, and `oberon projects` / `oberon pythons`
to manage your projects and their Python ([Installing
Oberon](docs/wiki/oberon/installing.md)). macOS has no editor download yet:
build it from source.

From a checkout, build the engine and the Python package, then run a scene:

```console
python scripts/build.py             # engine + Python wheel + install
python examples/oberon/machine_requiem/main.py
```

`python scripts/build.py --all` also runs the gates and tests. Requires a
Rust toolchain, Python 3.11+ and (on Linux) `patchelf` for wheel repair.

For a developer install (the `oberon` and `automata` commands on your PATH,
an Oberon menu icon, and the checkout's Python environment managed for you):

```console
scripts/install-dev.sh
automata doctor            # what this checkout is set up with
automata venv info         # the Python environment (shell, pip, update, …)
```

`scripts/install-dev.sh --uninstall` removes it again.

## What's in the box

Maturity is about how much has been proven, not a checklist: this is 0.x, so
any API can still change.

| Area | What you get | Maturity |
|---|---|---|
| Core, ECS & scene files | Fixed-step loop, hecs ECS, events and resources, RON scenes and prefabs | ● Solid |
| Rendering (3D & 2D) | wgpu; style presets from realistic to NieR; shadows, SSAO, water, particles, grass, terrain, a full post chain | ● Solid |
| Physics | Rapier 3D/2D, character controllers, joints, raycasts, ragdolls | ● Solid |
| Animation | Clips, events and root motion, state-machine graph editor, attachments and IK, spring bones | ● Solid |
| Python scripting | The full script API, three styles, hot reload in Oberon's Play; Play mode and `run_scene` behave the same | ● Solid |
| Oberon editor | Scene editing, Inspector, Play, code editor with completion and LSP, graphics tab | ● Solid |
| Game UI | Widgets, layouts, focus and screens, world panels, a Figma-style UI editor | ◐ Works, newer |
| Audio | Music and sound effects (Kira) | ◐ Works, newer |
| Navigation & AI helpers | Navmesh baking, path finding, steering and avoidance agents | ◐ Works, newer |
| Multiplayer | Host/join sessions, Network Object replication, lobby, arena and co-op examples | ◐ Works, newer |
| Big worlds | Terrain, grass and foliage, streamed world cells | ◐ Works, newer |
| Desktop | Linux, Windows and macOS builds; Oberon installers for Linux and Windows | ● Solid |
| Android export | APK template with touch controls, built and emulator-tested by CI | ◐ Works, newer |
| Cutscenes & video | Cutscene player and video playback | ○ Experimental |
| Web | The engine in the browser through Pyodide and WebGL2 | ○ Experimental |

Performance limits and how to measure them are in the [performance
guide](docs/wiki/guides/performance.md).

## Oberon, the editor

![Oberon](docs/assets/oberon/camera.png)

You build scenes visually, inspect entities and their components, attach
Python behaviour scripts, and press Play. Oberon also has a **Graphics** tab
for tuning the sun, environment, tone mapping and fog (with one-click test
scenes), **scene cameras** with frustums and a live preview, a built-in code
editor with completion and LSP, and **Oberon Studio** (`oberon studio`), a
separate Figma-style designer for game menus and HUDs ([Oberon
Studio](docs/wiki/oberon/studio.md)). From source:

```console
cargo run -p oberon --release [level.ron]
```

Start with the [tutorials](docs/wiki/tutorials/README.md) or the
[Oberon manual](docs/wiki/oberon/README.md).

## Documentation

The whole manual is also a website: open `docs/site/index.html` (the landing
page) or `docs/site/docs/index.html` (the docs). To browse it locally with
working screenshots, serve the `docs/` folder:

```console
python3 -m http.server -d docs 8000   # then open http://localhost:8000/site/
```

- [Wiki home](docs/wiki/README.md): guides for the Python API and Oberon
- [Oberon Studio](docs/wiki/oberon/studio.md): designing game menus and HUDs
- [Tutorials](docs/wiki/tutorials/README.md): first scene, coin collector,
  third-person camera, camera rails, lighting & mood, shipping
- [API reference](docs/wiki/api-reference.md)

The full project specification (vision, architecture, acceptance criteria)
is in [`build.md`](build.md); [`docs/architecture.md`](docs/architecture.md)
tracks what's implemented and why.

## Run the engine

```console
cargo run -p automata-core                 # opens a 1280x720 window (Esc quits)
cargo run -p automata-core -- --headless   # no display required
```

## Try Coin Run

Coin Run (`examples/oberon/coin_run`) is the example game the tests and the
workflows play. Nothing is committed for it at the top of the repo: build
the platform you want, straight from the project —

```console
# Desktop (Oberon's Play, or a script-only run)
cargo run -p oberon -- open examples/oberon/coin_run

# Android: an APK for a phone (arm64) or emulator (x86_64), debug-signed
automata-cli build examples/oberon/coin_run --target android

# Web: the exported game and the player that runs it, then serve it
automata-cli build examples/oberon/coin_run --target web
automata-cli serve examples/oberon/coin_run
```

`web/ci/package.sh` puts a game and the player together without the CLI
(see [`web/README.md`](web/README.md)). An export is one command too:
`automata-cli stage examples/oberon/coin_run --out build/stage --zip
build/game.zip`, which is what a web build holds. The Android and web
workflows build and play Coin Run on every push, so it stays working.

Run any example from source, too:

```console
python examples/oberon/coin_run/main.py
python examples/python/headless_demo.py
```

## Running the tests

```console
cargo test --workspace
```

CI enforces `cargo fmt`, Clippy (`-D warnings`), the Rust test suites, the
docs, and the Python test suite on every push.

## Repository layout

```text
automata/
├── build.md                # Project specification (read this first)
├── ROADMAP.md              # Every feature, phased and in order
├── crates/
│   ├── automata-core/      # Lifecycle, time, window runtime, scene files
│   ├── automata-scene/     # ECS scene graph, transforms, animation, particles
│   ├── automata-renderer/  # wgpu 2D/3D renderer, materials, post chain
│   ├── automata-input/     # Keyboard/mouse/gamepad/touch state, actions
│   ├── automata-physics/   # Rapier 2D/3D worlds, hit volumes, projectiles
│   ├── automata-nav/       # Navmesh baking, path finding, nav agents
│   ├── automata-assets/    # glTF / OBJ model loading and caching
│   ├── automata-audio/     # Kira-based music and sound effects
│   ├── automata-net/       # Multiplayer sessions and replication
│   ├── automata-video/     # Video decoding and playback
│   ├── automata-cli/       # `automata-cli`: build, stage, check, schema
│   ├── automata-player/    # The game launcher runtime
│   ├── automata-stamp/     # Build stamps (which build is which)
│   ├── automata-python/    # PyO3 bindings + the `automata` package
│   ├── oberon/             # The editor and command line
│   └── oberon-studio/      # Oberon Studio, the Figma-style UI designer
├── docs/                   # Architecture, wiki, API reference, website
├── examples/
│   ├── oberon/             # 40+ playable example games and demos
│   └── python/             # Runnable Python examples (headless-capable)
├── scripts/                # build.py (one-shot build) and env helpers
├── web/                    # The engine in the browser (Pyodide, WebGL2)
└── tests/                  # Cross-crate integration tests
```

## Contributing

Start with [`CONTRIBUTING.md`](CONTRIBUTING.md) — setup, the test
commands, the shape of a change and review. The
[contributor map](docs/contributor-map.md) says which file a change
belongs in ("where do I change the hit volume API?"), and
[`AGENTS.md`](AGENTS.md) is how AI agents should work in the tree.

## Status

**Version 0.1.9.** The roadmap's twelve tracks (A to L) are essentially
complete; one phase, L1 (gameplay building blocks), is still open. See
[`ROADMAP.md`](ROADMAP.md) for what's planned and
[`CHANGELOG.md`](CHANGELOG.md) for what's in each release, including how
version numbers count: every 10 patches make a minor and every 10 minors
make a major (0.1.9 → 0.2.0 → … → 1.0.0). As 0.x, the engine is usable
but the APIs can still change between releases.

## License

Licensed under the [MIT license](LICENSE).
