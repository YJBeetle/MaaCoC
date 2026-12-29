# MaaCoC 开发指南

[中文使用说明](../README.zh-CN.md) · [English README](../README.md) · [发版计划](../RELEASE.md)

以下命令从仓库根目录执行，Windows 使用 Git Bash。只调界面可以直接看「浏览器预览」。离线回归和安装包自检都不需要手机。

## 源码入口

| 路径 | 内容 |
| --- | --- |
| [engine/src](../engine/src) | Rust 引擎、设备控制、任务生命周期、识别与 CLI |
| [app/src](../app/src) | TypeScript、Material Web 前端与模拟引擎 |
| [app/src-tauri](../app/src-tauri) | Tauri 命令层、桌面生命周期和打包配置 |
| [assets](../assets) | 流水线、模板与配卡清单 |
| [tests/fixtures/frames](../tests/fixtures/frames) | 离线识别使用的实拍帧和预期结果 |

根目录的 `src/`、`cmake/` 和 `CMakeLists.txt` 属于旧 C++ 宿主。当前桌面端使用 Rust 工作区和 `app/` 下的前端。

## 浏览器预览

使用 Node.js 22 和 npm。前端开发服务器固定使用 5173 端口。

```bash
(cd app && npm ci && npm run dev)
```

浏览器开发模式自动使用模拟引擎。可以预览[挂机与仓库](http://localhost:5173/?page=run&theme=dark&run=1&storage=sample&metrics=sample)、[读取失败](http://localhost:5173/?page=run&run=1&storage=failed)和[配卡](http://localhost:5173/?page=army&theme=dark&connect=1&army=sample)。启动 Tauri 开发模式前先停止独立的 Vite 服务。

[theme.ts](../app/src/theme.ts) 用 Material Color Utilities 的 HCT 和 `SchemeContent` 从种子色 `#F5A623` 生成浅色和深色主题。组件优先使用 `--md-sys-color-*` 变量。Roboto 和 Material Symbols 由 [main.ts](../app/src/main.ts) 导入，随前端打包。

## 原生开发环境

先按 [Tauri 环境要求](https://v2.tauri.app/start/prerequisites/) 安装平台工具，再准备 Rust stable（含 rustfmt、Clippy）、Node.js 22、Python 3、Git、Bash、curl 和 unzip。发布脚本测试需要 Python 3.11 或更高版本。macOS 需要 Xcode 命令行工具，Windows 需要 MSVC C++ 构建工具、Windows SDK 和 WebView2。Windows 的 SDK 解压脚本使用 `python`，请确保它指向 Python 3。

Ubuntu 22.04 的依赖包括 Linux 打包和自检工具。

```bash
sudo apt-get update
sudo apt-get install -y build-essential pkg-config curl unzip libssl-dev \
  libwebkit2gtk-4.1-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev \
  libfuse2 patchelf librsvg2-bin squashfs-tools xvfb xauth
```

首次准备或切换 SDK 后执行以下命令。仅开发 CLI 可跳过 npm 和 `stage-native.sh`。

```bash
./scripts/fetch-sdk.sh           # 默认下载 MaaFramework v5.14.0-beta.1 到 vendor/
python3 scripts/fetch-ocr.py     # 按 SHA-256 校验固定版本的 OCR 模型
(cd app && npm ci)
./scripts/stage-native.sh        # 为 Tauri 准备运行库
cargo build --locked --bin maacoc-engine
./scripts/sync-libs.sh           # 将运行库和 MaaTouch 放入已创建的 target/debug/
(cd app && npm run tauri -- dev)
```

`sync-libs.sh` 需要目标目录已存在。直接运行 release 版 CLI 时先执行 `cargo build --release --locked --bin maacoc-engine`，再执行 `./scripts/sync-libs.sh release`。

## 离线识别与回放

```bash
cargo run --bin maacoc-engine -- load
cargo run --bin maacoc-engine -- reco FindNext tests/fixtures/frames/0007-FindNext.png
cargo run --bin maacoc-engine -- reco FindUnit tests/fixtures/frames/0002-FindUnit.png 0.95
cargo run --bin maacoc-engine -- replay tests/fixtures/frames
cargo run --bin maacoc-engine -- patch AttackStart threshold 0.9
cargo run --bin maacoc-engine -- regress
```

- `load` 输出资源哈希、节点数和任务器状态。可用 `load --assets 路径` 指定资源目录。
- `reco` 在单张截图上测试节点。可在文件名后提供临时阈值。
- `replay` 接受 PNG 或录制目录，每帧输出一行 JSON。战术分析使用缩放前的 1280×720 备战帧，换镜头后不能复用旧坐标。标注与方向评估见[回放说明](../scripts/battle-replay/README.md)。
- `patch` 默认只显示差异。加 `--write` 才会定点写入 [main.json](../assets/pipeline/main.json)，保留注释和排版。
- 修改模板或阈值后运行 `regress`。索引中的 `expected_hit` 默认是 `true`，灰卡等反例应设为 `false`。

### 部落竞赛离线回放

运行 `cargo test -p maacoc-engine --lib clan_auto`，用原生任务引擎和模拟控制器回放村庄、任务列表、详情和进度页。测试按点击与滑动切换截图，检查操作位置和重复截图次数。它不会访问 ADB，也无法证明服务器已接取任务或战斗后进度增长。

命令行挂机可给 `run` 加 `--auto-clan-games`。该选项会在真机上实际接取挑战。手动 `clan-games` 命令始终只读。

运行 `cargo run --bin maacoc-engine -- clan-games tests/fixtures/clan-games/top.png` 查看当前屏的任务与推荐。另两帧 `bottom.png` 和 `active.png` 分别覆盖滚动后的列表和进行中的任务。测试样本已遮去玩家及部落信息。任务表与图标特征的更新步骤见[导出说明](../scripts/clan-games/README.md)。

### 更新识别素材

按[提取工具说明](../scripts/refresh-cards/README.md)安装 Python 依赖。把本地资源包路径填入 `APK`，先在独立目录导出，保留仓库中经真机校准的模板。

```bash
APK='var/coc-unpack/apk/split_install_time_asset_pack.apk'
OUT=$(mktemp -d)
python3 scripts/refresh-cards/extract_ui.py "$APK" "$OUT/sc"
python3 scripts/refresh-cards/export_cards.py "$OUT/sc/ui.sc" --out "$OUT/image/Cards"
python3 scripts/refresh-cards/export_buildings.py "$APK" "$OUT/buildings"
diff -qr assets/image/Cards "$OUT/image/Cards"
```

卡面脚本同时生成 `image/Army/` 和 `army.json`。建筑脚本按等级导出首帧和索引。对比差异后只替换需要更新的文件，再用实拍帧跑回归。

## 真机 CLI

使用已授权的 ADB 设备。先停止并断开桌面端控制器，通过 `devices` 查到地址后替换下面的 `SERIAL`。配卡检查会在手机上导航，`run` 会实际出击。所有设备任务都在开始时确认 1080×1920，结束时尝试恢复默认分辨率。单独执行 `snap` 或离线回放不会调整手机。读取竞赛前先打开游戏中的挑战页。

```bash
cargo run --bin maacoc-engine -- devices
SERIAL='替换为设备序列号或地址'
cargo run --bin maacoc-engine -- snap var/frame.png --device "$SERIAL"
cargo run --bin maacoc-engine -- clan-games --device "$SERIAL"
cargo run --bin maacoc-engine -- army-read --device "$SERIAL" > var/army.json
cargo run --bin maacoc-engine -- army var/army.json --verify-only --device "$SERIAL"
cargo run --bin maacoc-engine -- run --device "$SERIAL" --minutes 10 --strategy units-first --record var/frames
```

只连接一台设备时，`cargo run --bin maacoc-engine -- shell wm size` 可通过引擎查询分辨率。`shell` 会把子命令后的所有参数转交设备，多设备时改用 `adb -s "$SERIAL" shell wm size`。

`army` 去掉 `--verify-only` 会替换部队、法术和战车，未配置的类别会清空。配置格式为 `{"entries":[{"id":"Unit/13_ElectroDragon","count":11}]}`，ID 见 [army.json](../assets/army.json)。

`run` 支持 `spells-first`、`units-first`、`left-spread`、`air-probe` 和试验预设 `smart-spread`。策略覆盖逻辑见 [strategy.rs](../engine/src/strategy.rs)，镜头和分散投放参数见 [left-spread.json](../assets/pipeline/left-spread.json)。可追加 `--loot loot.json`、`--tactics tactics.json`，或用 `--keep-farming` 关闭满仓检查。以下是一个最小的战术文件。

```json
{"enabled":true,"prepareCamera":true,"steps":[{"card":"Unit/0_Barbarian","count":5,"x":150,"y":310,"delayMs":0,"intervalMs":150}]}
```

将上面的 JSON 保存为 `tactics.json` 后，可用 `cargo run --bin maacoc-engine -- run --device "$SERIAL" --minutes 5 --tactics tactics.json` 在手机上执行。

## 提交前检查

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
if [[ "$OSTYPE" == msys* ]]; then export PATH="$PWD/vendor/bin:$PATH"; fi
cargo test --workspace --no-run
./scripts/sync-libs.sh
cargo test --workspace
cargo run --bin maacoc-engine -- regress
(cd app && node --experimental-strip-types --test tests/*.test.ts && npm run build)
python3 scripts/test_publish_release.py
```

前端构建包含 TypeScript 检查。发布测试使用模拟接口。三平台检查配置见 [ci.yml](../.github/workflows/ci.yml)。

## 打包与发布

按当前平台选择一条命令。打包前会自动构建前端并收集动态库。

```bash
# macOS
(cd app && npm run tauri -- build --bundles app,dmg)
# Windows
(cd app && npm run tauri -- build --bundles nsis)
# Ubuntu 22.04
(cd app && APPIMAGE_EXTRACT_AND_RUN=1 NO_STRIP=true npm run tauri -- build --verbose --bundles deb,appimage)
```

产物位于 `target/release/bundle/` 下的 `macos/`、`dmg/`、`nsis/`、`deb/` 或 `appimage/`。每种安装包应只保留一个本次构建产物。

```bash
./scripts/verify-bundle.sh          # 基础检查，不安装、不启动
./scripts/verify-bundle.sh --smoke  # 在干净提交上构建后运行，Windows 仅限 GitHub Actions
```

- macOS 校验应用签名，自检时只读挂载 DMG。当前为临时签名，未经 Apple 公证。
- Windows 基础检查确认 NSIS 安装包存在且非空。CI 静默安装到临时目录后启动自检。安装包未签名。
- Linux 解包 DEB，清除动态库路径覆盖，用 `ldd` 确认 `usr/bin/maacoc-app` 加载包内 `usr/lib/MaaCoC` 下的 MaaFramework。自检分别通过 Xvfb 启动 DEB 中的程序和 AppImage。后者使用 `--appimage-extract-and-run`，不依赖 FUSE 挂载。

自检通过 `--verify-installation` 加载包内资源并运行 OCR，检查 MaaTouch、节点和卡牌，核对版本及提交号。它不连接手机。真机验收和发布清单见[发版计划](../RELEASE.md)。

手动运行 [release.yml](../.github/workflows/release.yml) 只生成构建产物。推送 `v*` 标签时，三个平台全部通过后才会将四份安装包及 `SHA256SUMS` 上传至草稿。核对远端附件和标签后统一公开。上传中断时，重跑原工作流中的失败任务可继续使用同一草稿。
