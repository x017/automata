#!/usr/bin/env bash
# Builds an Android APK of a Python game with python-for-android.
#
#   android/build_apk.sh [GAME_DIR|template] [ARCH[,ARCH...]]
#
# GAME_DIR is either
# - `template`: the export template, the player with no game. Games are
#   added to a copy of it by `automata-cli build --target android`, which
#   needs no Android tools. Lands in dist/automata-template-android.apk.
# - a game folder from `automata-cli stage` (it has game.json): the APK
#   runs it with automata.player, like the desktop launchers; or
# - a folder with a main.py to run as is (default: android/app, the spike).
# ARCH is x86_64 (emulators, the default) or arm64-v8a (phones), or several
# separated by commas (one APK for both).
# Needs: python-for-android (develop), rustup, an Android SDK
# (ANDROID_HOME) and NDK r28c (ANDROID_NDK_HOME). The APK lands in dist/.
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
template=0
if [ "${1:-}" = template ]; then
  template=1
  game="$repo/android/player"
  AUTOMATA_PACKAGE="${AUTOMATA_PACKAGE:-org.automata.template}"
  AUTOMATA_NAME="${AUTOMATA_NAME:-AUTOMATA}"
else
  game="$(cd "${1:-$repo/android/app}" && pwd)"
fi
arch="${2:-x86_64}"
arch_args=()
for a in ${arch//,/ }; do arch_args+=(--arch "$a"); done
stage="${AUTOMATA_STAGE:-$repo/target/android-stage}"

# The recipe builds from a clean copy of the repository (tracked files only,
# so local build caches stay out), with the Android pyproject at its root.
rm -rf "$stage"
mkdir -p "$stage"
git -C "$repo" ls-files -z --cached --others --exclude-standard \
  | (cd "$repo" && xargs -0 cp --parents -t "$stage" 2>/dev/null || true)
cp "$repo/android/pyproject.toml" "$stage/pyproject.toml"
export P4A_automata_DIR="$stage"

# The app's files: an exported game goes in game/ next to the player's
# entry point.
private="$game"
if [ $template = 1 ]; then
  private="$stage-private"
  rm -rf "$private"
  mkdir -p "$private"
  cp "$repo/android/player/main.py" "$private/main.py"
elif [ -f "$game/game.json" ]; then
  private="$stage-private"
  rm -rf "$private"
  mkdir -p "$private"
  cp "$repo/android/player/main.py" "$private/main.py"
  cp -a "$game" "$private/game"
fi

mkdir -p "$repo/dist"
cd "$repo/dist"
# Scripts ship as source: the engine loads behaviour scripts from their .py
# files, as on desktop.
p4a_args=(
  --private "$private"
  --no-byte-compile-python
  --package "${AUTOMATA_PACKAGE:-org.automata.spike}"
  --name "${AUTOMATA_NAME:-AUTOMATA}"
  --version "${AUTOMATA_VERSION:-0.1.0}"
  --bootstrap sdl3
  --requirements python3,automata
  --local-recipes "$repo/android/recipes"
  --add-source "$repo/android/java"
  --android-entrypoint org.automata.AutomataActivity
  # Multiplayer (ctx.net): sockets, and the Wi-Fi multicast lock some
  # phones need to receive LAN game announcements (ROADMAP F1e).
  --permission INTERNET
  --permission CHANGE_WIFI_MULTICAST_STATE
  "${arch_args[@]}"
  --orientation landscape
  --android-api "${ANDROID_API:-35}"
  --ndk-api 24
  --sdk-dir "${ANDROID_HOME:?set ANDROID_HOME}"
  --ndk-dir "${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME}"
  --dist-name "automata-${arch//,/-}"
  --skip-prebuilt
)
# Gradle downloads its dependencies from Maven Central, which sometimes
# turns CI away (429 Too Many Requests) or drops a connection. Try again
# then (the compiled recipes are kept, so a retry takes a minute or so);
# any other failure ends the build.
for attempt in 1 2 3; do
  p4a_log="$(mktemp)"
  status=0
  p4a apk "${p4a_args[@]}" 2>&1 | tee "$p4a_log" || status=${PIPESTATUS[0]}
  [ "$status" = 0 ] && break
  if [ "$attempt" -lt 3 ] && grep -qE "Could not (GET|HEAD|resolve|download)|status code (429|5[0-9][0-9])|Connection reset|Read timed out" "$p4a_log"; then
    echo "[WARNING]: a download failed (attempt $attempt of 3); trying again in $((attempt * 60)) s"
    sleep $((attempt * 60))
    continue
  fi
  exit "$status"
done

# Name the APK after its package, so several builds can sit side by side.
built=$(ls -t ./*.apk | head -1)
if [ $template = 1 ]; then
  out="automata-template-android.apk"
else
  out="${AUTOMATA_PACKAGE:-org.automata.spike}-${arch//,/-}.apk"
fi
mv -f "$built" "$out"
echo "built dist/$out"
