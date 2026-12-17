# Installing Oberon

Oberon comes as one download per platform: the editor and `oberon`
command, a standalone Python (CPython 3.12) and the engine's wheels. The
installers put it on your `PATH`, add a menu entry, and let it update and
remove itself. You don't need administrator rights, and you don't need a
Python of your own.

**Linux** (x86_64):

```console
curl -fsSL https://github.com/x017/automata/releases/download/oberon/install.sh | sh
```

**Windows** (64-bit), in PowerShell:

```powershell
irm https://github.com/x017/automata/releases/download/oberon/install.ps1 | iex
```

Then open a new terminal and make a project:

```console
oberon new mygame
cd mygame
oberon open
```

[Your first game in 30 minutes](../tutorials/first-game.md) carries on from
here.

macOS has no download yet. [Build it from source](../../../README.md#building).

## What the installers do

1. Download the newest release's archive (`oberon-linux-x86_64.tar.gz` or
   `oberon-windows-x86_64.zip`) and check it against the release's
   `SHA256SUMS`. If the check fails, nothing is installed.
2. Unpack it into its own version folder and point `current` at it.
3. Put `oberon` on your `PATH`, add a menu entry, and run `oberon doctor`.
4. Write `install.json`, a receipt of what they did. `oberon self` reads it.

| | Linux | Windows |
|---|---|---|
| Install folder | `~/.local/share/oberon/` (`$XDG_DATA_HOME`) | `%LOCALAPPDATA%\Oberon\` |
| Versions | `versions/<version>/`, `current` is a link | `versions\<version>\`, `current` is a junction |
| The command | `~/.local/bin/oberon` links to `current/oberon` (and `oberon-studio` to [Oberon Studio](studio.md)) | `current\` is added to your user `PATH` |
| `PATH` | a marked block in `~/.profile`, `~/.bashrc`, `~/.zshrc` (if present), and fish's `conf.d/oberon.fish` | the user `PATH` (registry), so new terminals see it |
| Menu | `~/.local/share/applications/oberon.desktop` and `oberon-studio.desktop` | Start menu **Oberon** and **Oberon Studio**, and an entry in **Settings > Apps** with Uninstall |
| Settings | `~/.config/oberon/` | `%APPDATA%\oberon\` |

The two newest versions are kept, so you can go back to the previous one
without downloading it again (`--version`).

### Options

Pass options after `sh -s --` (Linux). On Windows, run the script as a
script block:

```console
curl -fsSL https://github.com/x017/automata/releases/download/oberon/install.sh | sh -s -- --version 0.1.0
```

```powershell
& ([scriptblock]::Create((irm https://github.com/x017/automata/releases/download/oberon/install.ps1))) -Version 0.1.0
```

| `install.sh` | `install.ps1` | What it does |
|---|---|---|
| `--version V` | `-Version V` | Installs version `V` instead of the newest one. If `V` is still installed, it switches to it without a download. |
| `--archive FILE` | `-Archive FILE` | Installs from an archive you downloaded (offline). |
| `--dir DIR` | `-Dir DIR` | The install folder. |
| `--bin-dir DIR` | `-BinDir DIR` | Where the `oberon` command goes (Windows: another folder gets an `oberon.cmd`). |
| `--base-url URL` | `-BaseUrl URL` | Where releases are downloaded from (a mirror). |
| `--no-modify-path` | `-NoModifyPath` | Leaves `PATH` alone. |
| `--no-shortcut` | `-NoShortcut` | Skips the menu entry. |
| `--no-doctor` | `-NoDoctor` | Skips `oberon doctor` at the end. |
| `--uninstall [--purge]` | `-Uninstall [-Purge]` | Removes Oberon. `--purge` also removes its settings. |
| `-y`, `--yes` | `-Yes` | Doesn't ask. |
| `-q` | `-Quiet` | Prints less. |

The environment variables `OBERON_VERSION`, `OBERON_HOME`, `OBERON_BIN_DIR`
and `OBERON_BASE_URL` set the same things.

### Offline

Every download has its installer inside, next to `oberon`. Unpack the
archive and run it with the archive:

```console
tar -xzf oberon-linux-x86_64.tar.gz
sh oberon/install.sh --archive oberon-linux-x86_64.tar.gz
```

```powershell
Expand-Archive oberon-windows-x86_64.zip .
powershell -ExecutionPolicy Bypass -File oberon\install.ps1 -Archive oberon-windows-x86_64.zip
```

You can also skip installing: the unpacked folder runs as it is. Keep
`python/` and `wheels/` next to `oberon`. Without an install, there's no
`oberon self update`.

## Updating and removing: `oberon self`

```console
oberon self                    # this Oberon's version, install folder and update source
oberon self update --check     # is there a newer one?
oberon self update             # install it and switch to it
oberon self update --version 0.1.0
oberon self uninstall          # remove Oberon (asks first; -y doesn't)
oberon self uninstall --purge  # and its settings
```

`oberon self update` runs the installer again with the choices recorded in
`install.json`: the same folders, `PATH`, menu entry and download source.
The new version installs next to the old one. If the update fails, your
current version stays as it was.

**Your projects keep the engine version they have.** Each project's
`.venv` has its own copy of the engine. After an update, `oberon projects`
shows which projects are behind, and `oberon projects upgrade --all` moves
them to the new engine.

### Which build am I on?

A version can be built more than once, so every part of the engine also
says which build it is: when its code was committed and a hash of the
engine sources, as `0.1.1 (built 2026-12-12 19:24 UTC, source ce47aabd)`.

| Where | What it shows |
|---|---|
| `oberon self info`, **Help > About** | Oberon's build |
| `oberon --version --json` | `built` and `source` (plain `--version` prints only the version) |
| `oberon doctor`, `oberon venv`, `oberon projects` | whether a project's engine is an older build (`older-build`) |
| Build page, `automata-cli templates list` | each export template's build; **Older build** when behind |
| an exported game's `logs/last_run.log` | the first lines: `automata-player …` and `AUTOMATA engine …` |
| a web build | `AUTOMATA engine …` in the browser console |
| Python | `automata.build_label()`, `automata.__build__` |

`oberon self update` installs a newer build of the same version too.
`oberon setup` in a project replaces an older build of its engine, and the
Build page downloads a newer template by itself. When a bug shows up in a
build but not in Play, these are the first things to compare.

Uninstalling removes the program, the command, the `PATH` entries and the
menu entries. It never touches your projects. On Windows, Oberon can't
delete itself while it runs, so the removal finishes a moment after the
command returns. **Settings > Apps > Oberon > Uninstall** does the same.

## Your projects: `oberon projects`

Oberon remembers every project you make with `oberon new`, set up with
`oberon setup`, or open in the editor:

```console
$ oberon projects
NAME      STATUS      ENGINE    USED       FOLDER
coin-run  ready       0.1.1     2h ago     /home/me/games/coin-run
cave      outdated    0.1.0     3d ago     /home/me/games/cave
old-jam   missing     —         2mo ago    /home/me/jam/old-jam

1 project(s) need a .venv or this Oberon's engine (0.1.1): `oberon projects upgrade --all`
1 folder(s) are gone: `oberon projects forget --missing`
```

| Command | What it does |
|---|---|
| `oberon projects [--json]` | Lists them, most recently used first. |
| `oberon projects open NAME` | Opens it in the editor. |
| `oberon projects path NAME` | Prints its folder: `cd "$(oberon projects path cave)"`. |
| `oberon projects add [FOLDER]` | Remembers a project made some other way (default: the current one). |
| `oberon projects forget NAME` | Drops it from the list. Its files stay. `--missing` drops every project whose folder is gone. |
| `oberon projects upgrade [NAME…] [--all] [--dry-run]` | Moves projects to this Oberon's engine. It changes the `automata-engine==` pin in `pyproject.toml` and reinstalls the engine into `.venv`. With no name, it upgrades the current project. `--dry-run` lists what it would do for each project and changes nothing. |

`NAME` is the `name` in the project's `pyproject.toml`, the start of it
if that's unique, or a folder. The status is `ready`, `outdated` (`.venv`
has an older engine), `no-venv`, `no-engine` or `missing` (the folder is
gone).

The list is kept in `projects.ron` in the settings folder. The editor's
recent scenes also add their projects, so projects you opened before the
list existed show up too.

## Pythons: `oberon pythons` and `oberon venv`

The engine is a compiled wheel built for one CPython version (3.12 in the
downloads). A project's `.venv` must be made from a matching interpreter.
Oberon brings its own, so you don't need one. If you want to use another
Python, these commands show which ones work:

```console
$ oberon pythons
VERSION   FROM    ENGINE   PATH
3.12.16   oberon  yes      /home/me/.local/share/oberon/versions/0.1.1/python/bin/python3
3.12.3    PATH    yes      /usr/bin/python3.12
3.11.9    PATH    no       /usr/bin/python3.11
3.13.1    uv      no       /home/me/.local/share/uv/python/cpython-3.13.1-linux-x86_64-gnu/bin/python3.13

the engine (automata-engine 0.1.1) is built for CPython 3.12; a project's .venv needs one of those
```

It looks in these places: Oberon's own Python, `OBERON_PYTHON`, the
interpreter set in Settings, `PATH`, the Windows `py` launcher, and
uv's interpreters. It reads the bundled wheel's tags to fill the
**ENGINE** column.

| Command | What it does |
|---|---|
| `oberon pythons [--json]` | Lists the interpreters, as above. |
| `oberon pythons install [VERSION]` | Gets one with [uv](https://docs.astral.sh/uv/) (`uv python install`). The default is the engine's version. |
| `oberon venv [info] [--json]` | The project's `.venv`: its Python and where that came from, the engine against this Oberon's, and the packages installed. |
| `oberon venv rebuild [--python VERSION\|PATH]` | Deletes `.venv` and makes it again. `--python 3.12`, `3.12.7` or a path picks the interpreter. Oberon checks it against the engine wheel first; `--force` skips the check. Packages you added come back afterwards. |

Rebuild a `.venv` when it breaks, when you move the project to another
machine, or when the Python it was made from has gone.
