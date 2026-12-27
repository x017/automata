# The `oberon` command

`oberon` is the editor, and also a command line for everything you don't
need a window for: making projects, playing and testing them, exporting,
and running the project's own Python.

```console
oberon new mygame          # a project, with its own Python in .venv
cd mygame
oberon open                # the editor (plain `oberon` does the same)
oberon run                 # play the main scene in a window
oberon test                # run tests/ headless
code .                     # VS Code: completions and type checks from .venv
```

Every command has `--help`, for example `oberon new --help`. `oberon help`
lists them all.

## Commands

| Command | What it does |
|---|---|
| `oberon [open] [SCENE\|FOLDER]` | Opens the editor. A project folder opens its main scene. |
| `oberon new NAME [--template 3d\|2d\|empty]` | Makes a project folder and its `.venv`. |
| `oberon setup [--upgrade]` | Makes or repairs the project's `.venv`. `--upgrade` moves the project to this Oberon's engine. |
| `oberon run [SCENE] [--headless] [--frames N]` | Plays a scene without the editor. With `--input moves.json --report out.json --screenshot out.png` it plays scripted input and writes what happened (see [Tools, JSON & headless runs](tools-and-json.md)). |
| `oberon test [ARGS…] [--json]` | Runs `tests/` with pytest. Extra arguments go to pytest. `--json` prints the results as JSON. |
| `oberon check [PROJECT] [--lang CODE]` | Says what a build would need — the start scene, scripts, models, sounds, fonts and string tables — without building. `--lang ja` checks one language: its `@font`, and the keys it has no text for (see [Localization](localization.md#checking-one-language)). |
| `oberon export [--target linux\|windows\|macos\|android\|web\|server\|all]` | Builds the game. `oberon export check`, `init`, `serve`, `stage`, `steampipe` (the scripts that upload a build to Steam, see [Uploading a build](steam.md#uploading-a-build-oberon-export-steampipe)), `keygen` and `templates` work the same as [`automata-cli`](exporting.md); without a project they use the one the current folder is in. |
| `oberon bench SCENE [--frames N] [--out stats.json]` | Times a scene in headless Play (see [Performance](../guides/performance.md)). |
| `oberon python [ARGS…]` | Runs the project's own Python. |
| `oberon pip [ARGS…]` | Installs packages into the project's Python. |
| `oberon doctor` | Checks the GPU, the bundled Python, the project's `.venv` and the language server, and says how to fix what's missing. |
| `oberon schema [COMPONENT] [--list]` | Prints the JSON Schema of scene files: every component and field with its type, default, range and description. |
| `oberon scene [FILE] [--calls JSON] [--new empty\|starter] [--dry-run]` | Reads or changes a scene file with the [editor link](editor-link.md#without-the-editor-oberon-scene)'s calls, without opening the editor. It always answers in JSON. |
| `oberon ui [check\|convert\|schema]` | Checks UI documents the way the game loads them, converts `.ui.ron` to `.ui.json` and back without loss, or prints the JSON Schema (see [The UI format](ui-format.md#checking-and-converting-oberon-ui)). |
| `oberon studio [FOLDER]` | Opens [Oberon Studio](studio.md), the Figma-style UI designer that comes with Oberon, on the project's `ui/` folder. Its own options pass through (`--screenshot FILE` draws it into a PNG for CI). |
| `oberon serve [SCENE\|FOLDER] [--port N] [--link-file PATH] [--until-stdin-closes]` | Runs the editor without a window, with its [editor link](editor-link.md#without-a-window-oberon-serve) on, for tools and AI assistants on machines with no display. |
| `oberon projects [list\|open\|path\|add\|forget\|upgrade]` | The projects you've made or opened, their `.venv` and engine; `upgrade --all` moves them to this Oberon's engine (see [Installing Oberon](installing.md#your-projects-oberon-projects)). |
| `oberon pythons [list\|install VERSION]` | The Python interpreters Oberon finds and which of them can run the engine (see [Pythons](installing.md#pythons-oberon-pythons-and-oberon-venv)). |
| `oberon venv [info\|rebuild --python VERSION]` | The project's `.venv`: what's in it, or make it again from another Python. |
| `oberon self [update\|uninstall]` | This Oberon's install: update it or remove it (see [Installing Oberon](installing.md#updating-and-removing-oberon-self)). |
| `oberon --version [--json]` | Prints the version. `--json` adds the tool protocol version. |

Commands that work on a project find it from the current folder. The
project is the nearest folder, going upwards, that has a `pyproject.toml`,
a `.venv` or a `build.ron`. The main scene is `[tool.oberon] scene` in
`pyproject.toml`, which is `level.ron` in new projects.

### Exit codes

The commands are made for scripts and CI:
- `0` means success.
- `1` means failure, such as a failed test, a missing project, or a
  `doctor` check marked FAIL.
- `2` means bad usage, such as an unknown option or a missing argument.

`run`, `test`, `python` and `pip` exit with their child process's code, so
`oberon test` fails a CI job exactly when pytest does.

For scripts and AI assistants, `run`, `test`, `export` and `--version` can
answer in JSON instead. See [Tools, JSON & headless runs](tools-and-json.md).

## New projects

`oberon new mygame` makes:

```text
mygame/
  level.ron               the main scene: ground, a player, a camera, a light
  scripts/player.py       walks and jumps, with type hints
  tests/test_level.py     loads the level and runs 60 frames headless
  models/  sounds/        drop assets here
  pyproject.toml          pins automata-engine to this Oberon's version
  pyrightconfig.json      type checking for scripts/ and tests/
  .vscode/                uses .venv, runs pytest, suggests the Python extensions
  build.ron               export settings
  README.md  .gitignore
  .venv/                  the project's Python (not committed)
```

The templates are `3d` (the default), `2d` (a side-view platformer
start: a painted tilemap, a sprite player and a 2D camera that follows it)
and `empty` (only a sun, a sky and a camera). The `3d` and `2d` players
speed up and slow down instead of starting and stopping dead, still jump
for a moment after running off a ledge (coyote time) and when Space comes
just before landing (a jump buffer), and the 3D one turns to face where it
walks, with a camera that trails it. The numbers for all of that sit at
the top of `scripts/player.py`, each with a comment saying what it does. Use `--no-venv` to skip
making `.venv`, then run `oberon setup` later. Use `--python PATH` to make
`.venv` from a different interpreter.

## The project's Python

Every project has its own Python in `.venv`, so projects don't share or
fight over packages. It holds:
- **automata-engine**, the same version as your Oberon
- **basedpyright**, the language server behind completions and type checks
- **pytest**, for `oberon test`

Oberon's download comes with a standalone CPython and these packages as
wheels, next to the executable in `python/` and `wheels/`. `oberon new`
builds `.venv` from them **offline**, so you don't need Python installed and
nothing is downloaded. It uses [uv](https://docs.astral.sh/uv/) when uv is
on your `PATH` (it's faster), and `python -m venv` otherwise.

One interpreter does everything. The project's `.venv` runs:
- Play mode
- `oberon run`
- `oberon test`
- the language server in Oberon's [code editor](code-editor.md)

VS Code and PyCharm pick it up too. **Settings → Python → Interpreter**
still overrides it, for Play, if you set it.

When you open a project whose `.venv` is missing, or whose engine is older
than your Oberon, Play still runs and the Console says what to do. Run
`oberon setup` after cloning a project, and `oberon setup --upgrade` after
updating Oberon.

`oberon pip install requests` adds a package to the project. It works
whether `.venv` was made with pip or with uv. Use your scripts' imports as
usual.

### Environment variables

| Variable | Use |
|---|---|
| `OBERON_PYTHON` | Makes `.venv` from this interpreter instead of the bundled one. |
| `OBERON_WHEELS` | A folder of wheels (the engine, basedpyright, pytest) to install from. |

These are for building Oberon from source, where there's no bundle yet.
To use them, build a wheel with
`maturin build -m crates/automata-python/Cargo.toml -o wheels` and set
`OBERON_WHEELS=$PWD/wheels`.

## In CI

A project made by `oberon new` tests itself with no window and no GPU:

```yaml
- run: oberon setup
- run: oberon test
- run: oberon run --headless --frames 300
- run: oberon export check
```

`oberon doctor` reports a missing GPU as a warning, not a failure, because
`test` and `run --headless` don't need one.

## Making the download

`scripts/bundle_oberon.py` assembles `oberon` with `python/` (from
[python-build-standalone](https://github.com/astral-sh/python-build-standalone))
and `wheels/`. It builds the engine wheel with that same interpreter, so the
wheel's tags match it:

```console
cargo build --release -p oberon
python scripts/bundle_oberon.py --oberon target/release/oberon --out dist/oberon --archive
```

The bundle also gets the platform's installer (`install.sh` or
`install.ps1`) and icon, and the archive is named the way the installers
download it: `oberon-linux-x86_64.tar.gz`, `oberon-windows-x86_64.zip`.

The Export templates workflow does this for Linux and Windows. On each
runner it then hides every other Python and checks the result: `oberon new`
works offline, `doctor`, `test`, `run --headless` and `export check` all
pass, and `scripts/check_completions.py` confirms that the language server
completes `ctx.` with docs and flags a misspelt `entity.animaton`.
Then it installs the archive with the installer (Windows PowerShell 5.1
and PowerShell 7 on Windows) and runs `oberon self`, `projects`,
`pythons`, `venv` and `self uninstall`. The job's last step publishes the
archives, both installers, `SHA256SUMS` and `VERSION` to the `oberon`
release (the newest one) and to `oberon-v<version>`.
