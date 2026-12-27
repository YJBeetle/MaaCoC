#!/usr/bin/env bash
# Collect the runtime libraries the bundle has to carry. Tauri copies everything
# under app/src-tauri/native into the resource directory, which is next to the
# executable on Windows and inside the .app on macOS.
set -euo pipefail
cd "$(dirname "$0")/.."

DEST=app/src-tauri/native
mkdir -p "$DEST"
find "$DEST" -type f ! -name .gitkeep -delete

# MaaFramework treats both a missing plugins path and every entry in it as
# loadable libraries. Tauri's resource glob drops empty directories, so use
# macOS.files to carry a genuinely empty directory without a marker or demo.
if [ "$(uname -s)" = Darwin ]; then
    mkdir -p "$DEST/.empty-plugins"
fi

copied=0
for file in vendor/bin/*; do
    case "$file" in
        # These controllers capture or drive the Linux desktop. Both Wayland
        # backends link MaaLinuxControlUnit, which pulls in libei and PipeWire.
        # MaaCoC uses the Android controller and the headless controller only.
        */libMaaLinuxControlUnit.so*|*/libMaaKWinControlUnit.so*|*/libMaaWlRootsControlUnit.so*) continue ;;
        *.dylib|*.so|*.so.*|*.dll) cp -f "$file" "$DEST"/ && copied=$((copied + 1)) ;;
        *) ;;
    esac
done
if [ "$copied" = 0 ]; then
    echo "vendor/bin 里没有动态库，先跑 scripts/fetch-sdk.sh" >&2
    exit 1
fi
echo "已收集 $copied 个运行库到 $DEST"
