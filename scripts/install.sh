#!/bin/sh
# Installs Oberon, the AUTOMATA editor and command line, with its own Python.
#
#   curl -fsSL https://github.com/x017/automata/releases/download/oberon/install.sh | sh
#   curl -fsSL …/install.sh | sh -s -- --version 0.1.0 --no-modify-path
#   sh install.sh --archive oberon-linux-x86_64.tar.gz      # offline
#   sh install.sh --uninstall
#
# Each version gets its own folder, and `current` points at the one in use:
#
#   ~/.local/share/oberon/            (--dir, or OBERON_HOME)
#     versions/0.1.0/                 oberon, python/, wheels/, install.sh
#     current -> versions/0.1.0
#     install.json                    what this script did, for `oberon self`
#   ~/.local/bin/oberon -> …/current/oberon   (--bin-dir, or OBERON_BIN_DIR)
#   ~/.local/bin/oberon-studio -> …/current/oberon-studio (the UI designer)
#
# so updating never touches a running Oberon, and going back to a version
# that's still installed works offline. Projects and settings are never
# touched; `--uninstall --purge` also removes ~/.config/oberon.
#
# Linux x86_64 only for now. Windows: install.ps1. macOS: build from source.

set -eu

REPO="x017/automata"
CHANNEL_TAG="oberon"
DEFAULT_BASE="https://github.com/$REPO/releases/download"
MARK_BEGIN="# >>> oberon (added by the Oberon installer) >>>"
MARK_END="# <<< oberon <<<"
KEEP_VERSIONS=2

VERSION="${OBERON_VERSION:-}"
ROOT="${OBERON_HOME:-${XDG_DATA_HOME:-${HOME:-}/.local/share}/oberon}"
BIN_DIR="${OBERON_BIN_DIR:-${HOME:-}/.local/bin}"
ARCHIVE=""
BASE_URL="${OBERON_BASE_URL:-}"
MODIFY_PATH=1
SHORTCUT=1
DOCTOR=1
UNINSTALL=0
PURGE=0
YES=0
QUIET=0

say() { [ "$QUIET" = 1 ] || printf '%s\n' "$*"; }
warn() { printf 'oberon installer: warning: %s\n' "$*" >&2; }
die() {
    printf 'oberon installer: %s\n' "$*" >&2
    exit 1
}

usage() {
    cat <<'EOF'
Installs Oberon, the AUTOMATA editor and command line, with its own Python.

usage: install.sh [options]
  --version V        install version V (default: the newest release)
  --dir DIR          install into DIR (default: ~/.local/share/oberon, or $OBERON_HOME)
  --bin-dir DIR      put the `oberon` command in DIR (default: ~/.local/bin)
  --archive FILE     install from a downloaded oberon-linux-x86_64.tar.gz (offline)
  --base-url URL     download from URL/<tag>/ instead of GitHub releases
  --no-modify-path   don't add the command's folder to ~/.profile and your shell's rc
  --no-shortcut      don't add Oberon to the applications menu
  --no-doctor        don't run `oberon doctor` afterwards
  --uninstall        remove Oberon (projects are kept)
  --purge            with --uninstall: also remove settings (~/.config/oberon)
  -y, --yes          don't ask
  -q, --quiet        print less
  -h, --help         this

Environment: OBERON_VERSION, OBERON_HOME, OBERON_BIN_DIR, OBERON_BASE_URL.
After installing: `oberon new mygame`, `oberon projects`, `oberon pythons`,
`oberon self update`.
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
    --version) VERSION="${2:?--version needs a version}"; shift ;;
    --version=*) VERSION="${1#*=}" ;;
    --dir) ROOT="${2:?--dir needs a folder}"; shift ;;
    --dir=*) ROOT="${1#*=}" ;;
    --bin-dir) BIN_DIR="${2:?--bin-dir needs a folder}"; shift ;;
    --bin-dir=*) BIN_DIR="${1#*=}" ;;
    --archive) ARCHIVE="${2:?--archive needs a file}"; shift ;;
    --archive=*) ARCHIVE="${1#*=}" ;;
    --base-url) BASE_URL="${2:?--base-url needs a URL}"; shift ;;
    --base-url=*) BASE_URL="${1#*=}" ;;
    --no-modify-path) MODIFY_PATH=0 ;;
    --no-shortcut) SHORTCUT=0 ;;
    --no-doctor) DOCTOR=0 ;;
    --uninstall) UNINSTALL=1 ;;
    --purge) PURGE=1 ;;
    -y | --yes) YES=1 ;;
    -q | --quiet) QUIET=1 ;;
    -h | --help) usage; exit 0 ;;
    *) die "unknown option $1 (see --help)" ;;
    esac
    shift
done

[ -n "${HOME:-}" ] || die "HOME isn't set; pass --dir and --bin-dir"
case "$ROOT" in /*) ;; *) ROOT="$(pwd)/$ROOT" ;; esac
case "$BIN_DIR" in /*) ;; *) BIN_DIR="$(pwd)/$BIN_DIR" ;; esac
ROOT="${ROOT%/}"
BIN_DIR="${BIN_DIR%/}"
BASE_URL="${BASE_URL%/}"
[ -n "$BASE_URL" ] || BASE_URL="$DEFAULT_BASE"

# Answers yes when --yes, or when there's nobody to ask.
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

# download URL FILE
download() {
    if need curl; then
        curl -fsSL --retry 2 -o "$2" "$1"
    elif need wget; then
        wget -q -O "$2" "$1"
    else
        die "neither curl nor wget is installed"
    fi
}

sha256_of() {
    if need sha256sum; then
        sha256sum "$1" | cut -d' ' -f1
    elif need shasum; then
        shasum -a 256 "$1" | cut -d' ' -f1
    else
        echo ""
    fi
}

# Strips the PATH block this script added to FILE.
strip_path_block() {
    [ -f "$1" ] || return 0
    grep -qF "$MARK_BEGIN" "$1" || return 0
    tmp="$1.oberon-tmp"
    awk -v b="$MARK_BEGIN" -v e="$MARK_END" '
        $0 == b { skip = 1; next }
        skip && $0 == e { skip = 0; next }
        !skip { print }
    ' "$1" >"$tmp" && cat "$tmp" >"$1" && rm -f "$tmp"
}

# JSON string escaping for paths.
json_str() {
    printf '"%s"' "$(printf '%s' "$1" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g')"
}

desktop_file() {
    echo "${XDG_DATA_HOME:-$HOME/.local/share}/applications/oberon.desktop"
}

studio_desktop_file() {
    echo "${XDG_DATA_HOME:-$HOME/.local/share}/applications/oberon-studio.desktop"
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
    echo "${XDG_CONFIG_HOME:-$HOME/.config}/fish/conf.d/oberon.fish"
}

# --- uninstall --------------------------------------------------------------

uninstall() {
    if [ ! -e "$ROOT/install.json" ] && [ ! -d "$ROOT/versions" ]; then
        die "no Oberon installed in $ROOT (pass --dir if it's elsewhere)"
    fi
    confirm "Remove Oberon from $ROOT? Projects are kept." || die "cancelled"
    for link in "$BIN_DIR/oberon" "$BIN_DIR/oberon-studio"; do
        if [ -L "$link" ]; then
            case "$(readlink "$link")" in "$ROOT"/*) rm -f "$link" ;; esac
        fi
    done
    for rc in "$HOME/.profile" "$HOME/.bashrc" "$HOME/.zshrc"; do
        strip_path_block "$rc"
    done
    fish="$(fish_conf)"
    if [ -f "$fish" ] && grep -qF "$MARK_BEGIN" "$fish"; then rm -f "$fish"; fi
    for desktop in "$(desktop_file)" "$(studio_desktop_file)"; do
        if [ -f "$desktop" ] && grep -qF "$ROOT" "$desktop"; then rm -f "$desktop"; fi
    done
    rm -rf "$ROOT"
    if [ "$PURGE" = 1 ]; then
        rm -rf "${XDG_CONFIG_HOME:-$HOME/.config}/oberon"
        say "removed Oberon and its settings"
    else
        say "removed Oberon (settings are in ${XDG_CONFIG_HOME:-$HOME/.config}/oberon; --purge removes them)"
    fi
    say "your projects are untouched"
}

if [ "$UNINSTALL" = 1 ]; then
    uninstall
    exit 0
fi

# --- platform ---------------------------------------------------------------

os="$(uname -s)"
arch="$(uname -m)"
case "$os" in
Linux) ;;
Darwin) die "there's no macOS Oberon download yet; build it from source: https://github.com/$REPO#building" ;;
MINGW* | MSYS* | CYGWIN*) die "on Windows, use install.ps1 (PowerShell): https://github.com/$REPO/releases/download/$CHANNEL_TAG/install.ps1" ;;
*) die "Oberon doesn't run on $os" ;;
esac
case "$arch" in
x86_64 | amd64) ;;
*) die "there's no Oberon download for $arch Linux yet (only x86_64); build it from source" ;;
esac
ASSET="oberon-linux-x86_64.tar.gz"
need tar || die "tar is needed"

# --- what to install ----------------------------------------------------------

WORK="$(mktemp -d "${TMPDIR:-/tmp}/oberon-install.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT INT TERM

if [ -n "$ARCHIVE" ]; then
    [ -f "$ARCHIVE" ] || die "no such archive: $ARCHIVE"
    TAG=""
else
    if [ -n "$VERSION" ]; then
        TAG="oberon-v$VERSION"
    else
        TAG="$CHANNEL_TAG"
    fi
    # Going back to a version that's still installed needs no download.
    if [ -n "$VERSION" ] && [ -x "$ROOT/versions/$VERSION/oberon" ]; then
        say "Oberon $VERSION is already in $ROOT/versions; switching to it"
        TAG=""
    else
        say "downloading Oberon ${VERSION:-(newest)} from $BASE_URL/$TAG/"
        download "$BASE_URL/$TAG/$ASSET" "$WORK/$ASSET" ||
            die "could not download $BASE_URL/$TAG/$ASSET${VERSION:+ (is $VERSION a released version?)}"
        if download "$BASE_URL/$TAG/SHA256SUMS" "$WORK/SHA256SUMS" 2>/dev/null; then
            want="$(grep " $ASSET\$" "$WORK/SHA256SUMS" | cut -d' ' -f1 | head -n1)"
            got="$(sha256_of "$WORK/$ASSET")"
            if [ -z "$want" ]; then
                die "SHA256SUMS doesn't list $ASSET"
            elif [ -z "$got" ]; then
                warn "no sha256sum or shasum: the download isn't verified"
            elif [ "$want" != "$got" ]; then
                die "the download is damaged: its SHA-256 is $got, expected $want"
            else
                say "checksum OK"
            fi
        else
            warn "the release has no SHA256SUMS: the download isn't verified"
        fi
        ARCHIVE="$WORK/$ASSET"
    fi
fi

mkdir -p "$ROOT/versions"

if [ -n "$ARCHIVE" ]; then
    say "unpacking"
    mkdir "$WORK/unpacked"
    tar -xzf "$ARCHIVE" -C "$WORK/unpacked" || die "could not unpack $ARCHIVE"
    # The archive holds oberon/ (or the files themselves).
    src="$WORK/unpacked"
    [ -x "$src/oberon/oberon" ] && src="$src/oberon"
    [ -x "$src/oberon" ] || die "$ARCHIVE has no oberon executable"
    found="$("$src/oberon" --version 2>/dev/null | sed -n 's/^oberon //p' | head -n1)"
    [ -n "$found" ] || die "the oberon in $ARCHIVE doesn't run here (try \`$src/oberon --version\`)"
    if [ -n "$VERSION" ] && [ "$VERSION" != "$found" ]; then
        die "asked for $VERSION but the archive has Oberon $found"
    fi
    VERSION="$found"
    dest="$ROOT/versions/$VERSION"
    if [ -e "$dest" ]; then
        rm -rf "$dest.old"
        mv "$dest" "$dest.old"
    fi
    mv "$src" "$dest" || cp -R "$src" "$dest"
    rm -rf "$dest.old"
fi
dest="$ROOT/versions/$VERSION"
[ -x "$dest/oberon" ] || die "$dest has no oberon"

# Point `current` at it (-n replaces the old link instead of following it).
if [ -e "$ROOT/current" ] && [ ! -L "$ROOT/current" ]; then
    rm -rf "$ROOT/current"
fi
ln -sfn "versions/$VERSION" "$ROOT/current"

# --- the command, PATH and menu ---------------------------------------------

mkdir -p "$BIN_DIR"
link="$BIN_DIR/oberon"
if [ -e "$link" ] && [ ! -L "$link" ]; then
    die "$link exists and isn't a link this installer made; move it, or pass --bin-dir"
fi
ln -sfn "$ROOT/current/oberon" "$link"
# Oberon Studio, the UI designer, comes in the same download.
studio_link="$BIN_DIR/oberon-studio"
if [ -x "$ROOT/current/oberon-studio" ]; then
    if [ ! -e "$studio_link" ] || [ -L "$studio_link" ]; then
        ln -sfn "$ROOT/current/oberon-studio" "$studio_link"
    fi
elif [ -L "$studio_link" ]; then
    case "$(readlink "$studio_link")" in "$ROOT"/*) rm -f "$studio_link" ;; esac
fi

path_files=""
case ":${PATH:-}:" in
*":$BIN_DIR:"*) on_path=1 ;;
*) on_path=0 ;;
esac
if [ "$MODIFY_PATH" = 1 ]; then
    for rc in $(shell_rc_files); do
        # An update keeps the block it added before, even though the
        # folder is on PATH now (thanks to that block).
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
fi

shortcuts=""
if [ "$SHORTCUT" = 1 ]; then
    desktop="$(desktop_file)"
    mkdir -p "$(dirname "$desktop")"
    icon="$ROOT/current/oberon.png"
    {
        echo "[Desktop Entry]"
        echo "Type=Application"
        echo "Name=Oberon"
        echo "GenericName=Game Editor"
        echo "Comment=The AUTOMATA game editor"
        echo "Exec=\"$ROOT/current/oberon\" open %f"
        [ -f "$icon" ] && echo "Icon=$icon"
        echo "Terminal=false"
        echo "Categories=Development;IDE;Game;"
        echo "Keywords=automata;game;engine;python;editor;"
    } >"$desktop"
    shortcuts="$desktop"
    studio_desktop="$(studio_desktop_file)"
    if [ -x "$ROOT/current/oberon-studio" ]; then
        studio_icon="$ROOT/current/oberon-studio.png"
        [ -f "$studio_icon" ] || studio_icon="$icon"
        {
            echo "[Desktop Entry]"
            echo "Type=Application"
            echo "Name=Oberon Studio"
            echo "GenericName=UI Designer"
            echo "Comment=Design game menus and HUDs for AUTOMATA"
            echo "Exec=\"$ROOT/current/oberon-studio\" %f"
            [ -f "$studio_icon" ] && echo "Icon=$studio_icon"
            echo "Terminal=false"
            echo "Categories=Development;Graphics;Game;"
            echo "Keywords=automata;ui;design;menu;hud;figma;"
        } >"$studio_desktop"
        shortcuts="$shortcuts $studio_desktop"
    elif [ -f "$studio_desktop" ] && grep -qF "$ROOT" "$studio_desktop"; then
        rm -f "$studio_desktop"
    fi
    if need update-desktop-database; then
        update-desktop-database "$(dirname "$desktop")" >/dev/null 2>&1 || true
    fi
fi

# --- receipt and old versions -------------------------------------------------

source_url="$BASE_URL/$CHANNEL_TAG"
{
    printf '{\n'
    printf '  "protocol": 1,\n'
    printf '  "version": %s,\n' "$(json_str "$VERSION")"
    printf '  "root": %s,\n' "$(json_str "$ROOT")"
    printf '  "bin": %s,\n' "$(json_str "$link")"
    printf '  "source": %s,\n' "$(json_str "$source_url")"
    printf '  "path_files": ['
    sep=""
    for f in $path_files; do
        printf '%s%s' "$sep" "$(json_str "$f")"
        sep=", "
    done
    printf '],\n'
    printf '  "shortcuts": ['
    sep=""
    for f in $shortcuts; do
        printf '%s%s' "$sep" "$(json_str "$f")"
        sep=", "
    done
    printf '],\n'
    printf '  "installed": %s\n' "$(json_str "$(date -u +%Y-%m-%dT%H:%M:%SZ)")"
    printf '}\n'
} >"$ROOT/install.json"

# Keep the newest $KEEP_VERSIONS (and always the current one).
kept=0
# shellcheck disable=SC2012 # version folders are plain names
for v in $(ls -1 "$ROOT/versions" | sort -t. -k1,1nr -k2,2nr -k3,3nr); do
    [ -d "$ROOT/versions/$v" ] || continue
    case "$v" in *.old) rm -rf "${ROOT:?}/versions/$v"; continue ;; esac
    if [ "$v" = "$VERSION" ]; then continue; fi
    kept=$((kept + 1))
    if [ "$kept" -ge "$KEEP_VERSIONS" ]; then
        rm -rf "${ROOT:?}/versions/$v"
    fi
done

# --- done ---------------------------------------------------------------------

say ""
say "installed Oberon $VERSION in $ROOT"
say "  command: $link"
if [ "$on_path" = 0 ]; then
    if [ -n "$path_files" ]; then
        say "  added $BIN_DIR to PATH in:$path_files"
        say "  open a new terminal (or run: export PATH=\"$BIN_DIR:\$PATH\")"
    else
        say "  $BIN_DIR isn't on your PATH; add it, or run $link"
    fi
fi
if [ "$DOCTOR" = 1 ]; then
    say ""
    "$link" doctor || warn "\`oberon doctor\` found problems (above); Oberon is installed anyway"
fi
say ""
say "next:"
say "  oberon new mygame      # a project with its own Python"
say "  oberon projects        # the projects you have"
say "  oberon pythons         # the Pythons Oberon can use"
say "  oberon self update     # a newer Oberon"
