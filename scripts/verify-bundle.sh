#!/usr/bin/env bash
# Keep the default check non-installing. CI opts into launching the actual
# installer payload, with no device access or working-tree asset fallback.
set -euo pipefail
cd "$(dirname "$0")/.."

REPO="$PWD"
BUNDLE="$REPO/target/release/bundle"
fail() { echo "打包检查失败: $*" >&2; exit 1; }
case "${1:-}" in
    ""|--smoke) ;;
    *) fail "用法: verify-bundle.sh [--smoke]" ;;
esac

staged=(app/src-tauri/native/*)
[ -s "${staged[0]}" ] || fail "请先运行 scripts/stage-native.sh 收集运行库"
for model in det.onnx rec.onnx keys.txt; do
    [ -s "assets/model/ocr/$model" ] || fail "缺少 OCR 模型 $model，请运行 scripts/fetch-ocr.py"
done

one_installer() {
    [ "$#" = 1 ] && [ -s "$1" ] || fail "需要且只允许一个非空安装包: $*"
    printf '%s\n' "$1"
}

check_resources() {
    local dir="$1" item
    for item in LICENSE assets/pipeline/main.json MaaAgentBinary/{maatouch/universal/maatouch,LICENSE} \
                assets/model/ocr/{det.onnx,rec.onnx,keys.txt}; do
        [ -s "$dir/$item" ] || fail "安装包里缺 $item"
    done
    for item in "${staged[@]}"; do
        [ -s "$dir/${item##*/}" ] || fail "安装包里缺运行库 ${item##*/}"
    done
}

check_app() {
    local app="$1" bin="$1/Contents/MacOS/maacoc-app"
    [ -x "$bin" ] || fail "可执行文件缺失: $bin"
    check_resources "$app/Contents/Resources"
    local plugins="$app/Contents/Resources/plugins"
    [ -d "$plugins" ] && [ ! -L "$plugins" ] && [ -z "$(find "$plugins" -mindepth 1 -print -quit)" ] \
        || fail "Resources/plugins 必须是空目录，MaaFramework 会尝试加载其中所有文件"
    [ -s "$app/Contents/Resources/libMaaFramework.dylib" ] || fail "包里缺 libMaaFramework.dylib"
    grep -q MaaFramework <<<"$(otool -L "$bin")" || fail "可执行文件没有链接 MaaFramework"
    grep -q 'path @executable_path/../Resources ' <<<"$(otool -l "$bin")" || fail "缺少指向 Resources 的 rpath"
    codesign --verify --deep --strict "$app"
}

smoke() {
    # A GUI-subsystem application can exit cleanly without doing the check.
    # Require a fresh marker containing the identity of the tested binary.
    local python=python3
    if [ "$1" = nsis ]; then python=python; fi
    (cd "$REPO" && "$python" - "$@" <<'PYTHON'
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

version = json.loads(Path("app/src-tauri/tauri.conf.json").read_text(encoding="utf-8"))["version"]
revision = os.environ.get("GITHUB_SHA") or subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
kind, payload = sys.argv[1:]
with tempfile.TemporaryDirectory() as work:
    marker = Path(work).resolve() / "verified.json"
    if kind == "nsis":
        if sys.platform != "win32" or os.environ.get("GITHUB_ACTIONS") != "true":
            raise RuntimeError("NSIS 安装仅供 Windows CI 使用")
        directory = marker.parent / "MaaCoC"
        # NSIS requires /D to be unquoted and last, even for paths with spaces.
        installer = subprocess.list2cmdline([payload]) + f" /S /D={directory}"
        subprocess.run(installer, cwd=work, timeout=180, check=True)
        exe, = [directory / name for name in ("maacoc-app.exe", "MaaCoC.exe") if (directory / name).is_file()]
        for item in [exe, directory / "LICENSE", directory / "MaaFramework.dll", directory / "MaaAgentBinary/maatouch/universal/maatouch",
                     directory / "MaaAgentBinary/LICENSE",
                     *(directory / p.name for p in Path("app/src-tauri/native").glob("*.dll"))]:
            if not item.is_file() or not item.stat().st_size:
                raise RuntimeError(f"NSIS 安装后缺少文件 {item}")
        command = [str(exe)]
    elif kind in ("deb", "appimage"):
        command = ["xvfb-run", "-a", payload]
        if kind == "appimage":
            # Use the image's own runtime to unpack and execute its AppRun without FUSE.
            command.append("--appimage-extract-and-run")
    else:
        # mktemp on macOS may return /var/folders, where /var points at
        # /private/var. Tauri requires a symlink-free executable path.
        command = [str(Path(payload).resolve(strict=True))]
    subprocess.run([*command, "--verify-installation"], cwd=work, timeout=90, check=True,
                   env=dict(os.environ, MAACOC_VERIFY_MARKER=str(marker)))
    report = json.loads(marker.read_text(encoding="utf-8"))
    print("安装包自检", kind, report)
    if (report["verified"] is not True or report["version"] != version or report["revision"] != revision[:10]
            or report["nodes"] <= 0 or report["cards"] <= 0):
        raise RuntimeError("安装包版本、提交、节点或卡牌校验失败")
PYTHON
    )
}

case "$(uname -s)" in
  Darwin)
    if [ "${1:-}" = --smoke ]; then
        dmg=$(one_installer "$BUNDLE"/dmg/*.dmg)
        mount=$(mktemp -d)
        trap 'rmdir "$mount"' EXIT
        hdiutil attach -readonly -nobrowse -mountpoint "$mount" "$dmg"
        trap 'hdiutil detach "$mount" && { [ ! -d "$mount" ] || rmdir "$mount"; }' EXIT
        app="$mount/MaaCoC.app"
        check_app "$app"
        unset DYLD_LIBRARY_PATH DYLD_FALLBACK_LIBRARY_PATH
        smoke dmg "$app/Contents/MacOS/maacoc-app"
    else
        check_app "$BUNDLE/macos/MaaCoC.app"
    fi
    ;;
  Linux)
    deb=$(one_installer "$BUNDLE"/deb/*.deb)
    root=$(mktemp -d)
    trap 'rm -rf -- "$root"' EXIT
    dpkg-deb -x "$deb" "$root"
    bin="$root/usr/bin/maacoc-app"
    resources="$root/usr/lib/MaaCoC"
    [ -x "$bin" ] || fail "DEB 缺 /usr/bin/maacoc-app"
    check_resources "$resources"
    [ -s "$resources/libMaaFramework.so" ] || fail "DEB 缺 libMaaFramework.so"
    # Check the resolved paths rather than accepting an RPATH string or a
    # machine-wide SDK. Also check indirect dependencies for unresolved names.
    cd "$root"
    unset LD_LIBRARY_PATH LD_PRELOAD APPDIR APPIMAGE APPIMAGE_EXTRACT_AND_RUN
    links=$(ldd "$bin")
    echo "$links"
    if grep -q 'not found' <<<"$links"; then fail "安装包存在未解析的动态库"; fi
    framework=$(awk '$1 ~ /^libMaaFramework\.so(\.|$)/ {print $3}' <<<"$links")
    [ -n "$framework" ] && [ "$(realpath "$framework")" = "$(realpath "$resources/libMaaFramework.so")" ] \
        || fail "可执行文件无法从 DEB 的 /usr/lib/MaaCoC 加载 MaaFramework"
    if [ "${1:-}" = --smoke ]; then
        image=$(one_installer "$BUNDLE"/appimage/*.AppImage)
        [ -x "$image" ] || fail "AppImage 缺少可执行权限"
        smoke deb "$bin"
        smoke appimage "$image"
    fi
    ;;
  MINGW*|MSYS*|CYGWIN*)
    exe=$(one_installer "$BUNDLE"/nsis/*.exe)
    if [ "${1:-}" = --smoke ]; then
        smoke nsis "$(cygpath -w "$exe")"
    fi
    ;;
  *)
    fail "不支持的平台 $(uname -s)"
    ;;
esac
echo "打包检查通过${1:+ $1}"
