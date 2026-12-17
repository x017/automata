#!/bin/sh
# Installs this checkout's AUTOMATA tools for development:
#
#   scripts/install-dev.sh
#
# It builds the release tools and the Python wheel, then puts them where
# your shell finds them:
#
#   ~/.local/bin/oberon        -> this checkout's editor and game runtime
#   ~/.local/bin/oberon-studio -> Oberon Studio, the UI designer (`oberon studio`)
#   ~/.local/bin/automata-cli  -> the engine command line
#   ~/.local/bin/automata      -> `automata`: automata-cli + this checkout's .venv
#   ~/.local/share/applications/oberon.desktop   the menu/desktop entry
#   ~/.local/share/applications/oberon-studio.desktop   and Oberon Studio's
#
# The Python environment is the checkout's own .venv (scripts/build.py
# makes it). `automata` manages it:
#
#   automata venv info       what it is and what's installed
#   automata venv shell      a shell with it active
#   automata venv update     rebuild the wheel and reinstall it
#   automata python …        run Python from it
#   automata build / test / check
#
# A game's own .venv is Oberon's: `oberon venv`, `oberon projects`, `oberon pythons`.
#
# Options:
#   --bin-dir DIR    put the commands in DIR (default: ~/.local/bin)
#   --debug          build the debug binaries instead of release
#   --skip-build     link what's already built
#   --skip-python    don't build/install the Python wheel (.venv)
#   --no-desktop     no menu/desktop entry
#   --no-path        don't add the bin folder to your shell's PATH
#   --uninstall      remove the links and the desktop entry (keeps .venv)
#   --purge          with --uninstall: remove .venv too
#   -y, --yes        don't ask
#   -q, --quiet      print less
#   -h, --help       this
#
# Linux and macOS. Windows: use install.ps1 for a release Oberon, or run the
# tools from the checkout.

set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
BIN_DIR="${AUTOMATA_BIN_DIR:-${HOME:-}/.local/bin}"
MARK_BEGIN="# >>> automata dev (added by scripts/install-dev.sh) >>>"
MARK_END="# <<< automata dev <<<"
PROFILE=release
SKIP_BUILD=0
SKIP_PYTHON=0
DESKTOP=1
MODIFY_PATH=1
UNINSTALL=0
PURGE=0
YES=0
QUIET=0

say() { [ "$QUIET" = 1 ] || printf '%s\n' "$*"; }
warn() { printf 'install-dev: warning: %s\n' "$*" >&2; }
die() {
    printf 'install-dev: %s\n' "$*" >&2
    exit 1
}

usage() {
    sed -n '/^# Installs this checkout/,/^# tools from the checkout/p' "$0" | sed 's/^# \{0,1\}//'
}

while [ $# -gt 0 ]; do
    case "$1" in
    --bin-dir) BIN_DIR="${2:?--bin-dir needs a folder}"; shift ;;
    --bin-dir=*) BIN_DIR="${1#*=}" ;;
    --debug) PROFILE=debug ;;
    --skip-build) SKIP_BUILD=1 ;;
    --skip-python) SKIP_PYTHON=1 ;;
    --no-desktop) DESKTOP=0 ;;
    --no-path) MODIFY_PATH=0 ;;
    --uninstall) UNINSTALL=1 ;;
    --purge) PURGE=1 ;;
    -y | --yes) YES=1 ;;
    -q | --quiet) QUIET=1 ;;
    -h | --help) usage; exit 0 ;;
    *) die "unknown option $1 (see --help)" ;;
    esac
    shift
done

[ -n "${HOME:-}" ] || die "HOME isn't set; pass --bin-dir"
case "$BIN_DIR" in /*) ;; *) BIN_DIR="$(pwd)/$BIN_DIR" ;; esac
BIN_DIR="${BIN_DIR%/}"

# Where the tools land.
BIN="$ROOT/target/$PROFILE"
OBERON="$BIN/oberon"
STUDIO="$BIN/oberon-studio"
CLI="$BIN/automata-cli"

desktop_file() {
    echo "${XDG_DATA_HOME:-$HOME/.local/share}/applications/oberon.desktop"
}

studio_desktop_file() {
    echo "${XDG_DATA_HOME:-$HOME/.local/share}/applications/oberon-studio.desktop"
}

icon_file() {
    echo "${XDG_DATA_HOME:-$HOME/.local/share}/icons/oberon.png"
}

confirm() {
    [ "$YES" = 1 ] && return 0
    if [ -r /dev/tty ] && [ -w /dev/tty ]; then
        printf '%s [y/N] ' "$1" >/dev/tty
        read -r answer </dev/tty || return 1
        case "$answer" in y | Y | yes | YES) return 0 ;; *) return 1 ;; esac
    fi
    return 0
}

need() { command -v "$1" >/dev/null 2>&1; }

strip_path_block() {
    [ -f "$1" ] || return 0
    grep -qF "$MARK_BEGIN" "$1" || return 0
    tmp="$1.automata-tmp"
    awk -v b="$MARK_BEGIN" -v e="$MARK_END" '
        $0 == b { skip = 1; next }
        skip && $0 == e { skip = 0; next }
        !skip { print }
    ' "$1" >"$tmp" && cat "$tmp" >"$1" && rm -f "$tmp"
}

shell_rc_files() {
    echo "$HOME/.profile"
    [ -f "$HOME/.bashrc" ] && echo "$HOME/.bashrc"
    if [ -f "$HOME/.zshrc" ] || [ "$(basename "${SHELL:-}")" = zsh ]; then
        echo "$HOME/.zshrc"
    fi
    return 0
}

fish_conf() {
    echo "${XDG_CONFIG_HOME:-$HOME/.config}/fish/conf.d/automata.fish"
}

# A link we made (it points into this checkout) can be replaced; anything
# else is someone's and we leave it alone.
installable_link() {
    link=$1
    [ -e "$link" ] || [ -L "$link" ] || return 0
    if [ -L "$link" ]; then
        case "$(readlink "$link")" in
        "$ROOT"/*) return 0 ;;
        esac
    fi
    return 1
}

uninstall() {
    say "removing the AUTOMATA development install from $BIN_DIR"
    for name in oberon oberon-studio automata-cli automata; do
        link="$BIN_DIR/$name"
        if [ -L "$link" ]; then
            case "$(readlink "$link")" in
            "$ROOT"/*) rm -f "$link" ;;
            esac
        fi
    done
    ours=0
    for desktop in "$(desktop_file)" "$(studio_desktop_file)"; do
        if [ -f "$desktop" ] && grep -qF "$MARK_BEGIN" "$desktop"; then
            rm -f "$desktop"
            ours=1
        fi
    done
    # The icon is ours only when our desktop entry was there to use it.
    icon="$(icon_file)"
    if [ "$ours" = 1 ] && [ -f "$icon" ]; then rm -f "$icon"; fi
    for rc in "$HOME/.profile" "$HOME/.bashrc" "$HOME/.zshrc"; do
        strip_path_block "$rc"
    done
    fish="$(fish_conf)"
    if [ -f "$fish" ] && grep -qF "$MARK_BEGIN" "$fish"; then rm -f "$fish"; fi
    if [ "$PURGE" = 1 ]; then
        rm -rf "$ROOT/.venv"
        say "removed .venv too"
    else
        say "kept $ROOT/.venv (--purge removes it)"
    fi
}

if [ "$UNINSTALL" = 1 ]; then
    uninstall
    exit 0
fi

# --- build -------------------------------------------------------------------

if [ "$SKIP_BUILD" = 0 ]; then
    need cargo || die "cargo isn't on PATH (install Rust from https://rustup.rs)"
    if [ "$PROFILE" = release ]; then profile_flag=--release; else profile_flag=; fi
    say "building the tools ($PROFILE)"
    (cd "$ROOT" && cargo build $profile_flag -p oberon -p oberon-studio -p automata-cli)
fi
[ -x "$OBERON" ] || die "no oberon at $OBERON (build it, or drop --skip-build)"
if [ "$SKIP_PYTHON" = 0 ]; then
    need python3 || die "python3 isn't on PATH"
    say "setting up the Python environment (.venv)"
    if [ "$PROFILE" = release ]; then
        "$ROOT/scripts/build.py" --release --skip-rust
    else
        "$ROOT/scripts/build.py" --skip-rust
    fi
fi
[ -x "$CLI" ] || warn "automata-cli isn't built; the automata command will fall back to PATH"

# --- links -------------------------------------------------------------------

mkdir -p "$BIN_DIR"
for pair in "$OBERON:oberon" "$STUDIO:oberon-studio" "$CLI:automata-cli" "$ROOT/scripts/automata:automata"; do
    source=${pair%:*}
    name=${pair##*:}
    link="$BIN_DIR/$name"
    if ! installable_link "$link"; then
        die "$link exists and isn't from this checkout; move it, or pass --bin-dir"
    fi
    if [ -e "$source" ] || [ -L "$source" ]; then
        ln -sfn "$source" "$link"
        say "linked $link -> $source"
    fi
done

# --- PATH --------------------------------------------------------------------

case ":${PATH:-}:" in
*":$BIN_DIR:"*) on_path=1 ;;
*) on_path=0 ;;
esac
path_files=""
if [ "$MODIFY_PATH" = 1 ]; then
    for rc in $(shell_rc_files); do
        had=0
        if [ -f "$rc" ] && grep -qF "$MARK_BEGIN" "$rc"; then had=1; fi
        strip_path_block "$rc"
        if [ "$on_path" = 0 ] || [ "$had" = 1 ]; then
            {
                echo "$MARK_BEGIN"
                echo "case \":\$PATH:\" in *\":$BIN_DIR:\"*) ;; *) export PATH=\"$BIN_DIR:\$PATH\" ;; esac"
                echo "$MARK_END"
            } >>"$rc"
            path_files="$path_files $rc"
        fi
    done
    fish="$(fish_conf)"
    if [ -f "$fish" ] && grep -qF "$MARK_BEGIN" "$fish"; then fish_had=1; else fish_had=0; fi
    if { [ "$on_path" = 0 ] && need fish; } || [ "$fish_had" = 1 ]; then
        mkdir -p "$(dirname "$fish")"
        {
            echo "$MARK_BEGIN"
            echo "fish_add_path -g \"$BIN_DIR\""
            echo "$MARK_END"
        } >"$fish"
        path_files="$path_files $fish"
    fi
    if [ "$on_path" = 1 ]; then
        say "$BIN_DIR is already on PATH"
    elif [ -n "$path_files" ]; then
        say "added $BIN_DIR to PATH in$path_files (open a new shell)"
    fi
fi

# --- menu / desktop entry -----------------------------------------------------

if [ "$DESKTOP" = 1 ]; then
    desktop="$(desktop_file)"
    if [ -f "$desktop" ] && ! grep -qF "$MARK_BEGIN" "$desktop"; then
        die "$desktop already exists (from another install?); pass --no-desktop to keep it"
    fi
    icon="$(icon_file)"
    mkdir -p "$(dirname "$desktop")" "$(dirname "$icon")"
    cp "$ROOT/docs/assets/oberon-icon.png" "$icon"
    {
        echo "[Desktop Entry]"
        echo "Type=Application"
        echo "Name=Oberon"
        echo "GenericName=Game Editor"
        echo "Comment=The AUTOMATA game editor"
        echo "Exec=\"$BIN_DIR/oberon\" open %f"
        echo "Icon=$icon"
        echo "Terminal=false"
        echo "Categories=Development;IDE;Game;"
        echo "Keywords=automata;game;engine;python;editor;"
        echo "$MARK_BEGIN"
    } >"$desktop"
    say "added the Oberon desktop entry: $desktop"
    studio_desktop="$(studio_desktop_file)"
    if [ -x "$STUDIO" ]; then
        if [ -f "$studio_desktop" ] && ! grep -qF "$MARK_BEGIN" "$studio_desktop"; then
            warn "$studio_desktop already exists (from another install?); left it alone"
        else
            {
                echo "[Desktop Entry]"
                echo "Type=Application"
                echo "Name=Oberon Studio"
                echo "GenericName=UI Designer"
                echo "Comment=Design game menus and HUDs for AUTOMATA"
                echo "Exec=\"$BIN_DIR/oberon-studio\" %f"
                echo "Icon=$icon"
                echo "Terminal=false"
                echo "Categories=Development;Graphics;Game;"
                echo "Keywords=automata;ui;design;menu;hud;figma;"
                echo "$MARK_BEGIN"
            } >"$studio_desktop"
            say "added the Oberon Studio desktop entry: $studio_desktop"
        fi
    fi
    if need update-desktop-database; then
        update-desktop-database "$(dirname "$desktop")" >/dev/null 2>&1 || true
    fi
fi

say ""
say "done. Try:"
say "  oberon new mygame      # or: oberon .   in a project"
say "  automata doctor        # what this checkout is set up with"
say "  automata venv info     # the Python environment"
