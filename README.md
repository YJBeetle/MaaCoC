<p align="center"><img src="app/src-tauri/icons/128x128.png" width="88" alt=""></p>
<h1 align="center">MaaCoC</h1>

<p align="center"><strong>English</strong> · <a href="README.zh-CN.md">简体中文</a></p>

MaaCoC is a desktop companion for **Clash of Clans** on Android. It uses [MaaFramework](https://github.com/MaaXYZ/MaaFramework) to find opponents, deploy your army and return to the village. You can set loot thresholds, track storage changes and share tactics as plain text.

## [Download MaaCoC](https://github.com/YJBeetle/MaaCoC/releases)

| Platform | Download | How to run |
| --- | --- | --- |
| macOS · Apple silicon | `.dmg` | Drag MaaCoC into Applications. The app is ad hoc signed and has not been notarized. |
| Windows · x64 | `-setup.exe` | Run the installer. It is unsigned. |
| Linux · x86-64 | `.AppImage` | Make the file executable, then run it. |
| Debian / Ubuntu · amd64 | `.deb` | Install with your package manager. |

## First run

1. Install [Android Platform Tools](https://developer.android.com/tools/releases/platform-tools). Connect an Android phone or emulator, authorize debugging and check that `adb devices` shows it as `device`.
2. Prepare an army in the game. In MaaCoC, choose your device under **设置 → 设备** (Settings → Device), then click **未连接** in the top right to connect.
3. Open **挂机** and click **开始刷资源** to start farming. Click **停止刷资源** to stop.

All device tasks in the current source use 1080 × 1920. MaaCoC switches the display before farming, reading or applying an army, or checking Clan Games. It tries to restore the default resolution when the task ends. Connecting and previewing alone leave the display unchanged.

MaaCoC's desktop interface is in Chinese. We tested storage checks, reloading after inactivity and collecting the Star Bonus with the game set to English and Simplified Chinese. Some event dialogs may still need your input.

By default, farming stops once gold, elixir and dark elixir are all confirmed full. If a storage value is unreadable, MaaCoC displays a warning and keeps farming.

Use **配卡 → 方案** to save a preset and **配卡 → 分享** to copy or preview a shared plan. Importing updates the local draft. Only **应用到手机** changes the army on the device.

In builds from the current source, turn on **竞赛 → 挂机时自动推进** before starting a farming run to check Clan Games between attacks. MaaCoC keeps your army and tactics, tracks an active challenge, and can accept a free cumulative Home Village challenge when the board and Start button are recognized. The option is off by default. It never spends gems or discards challenges.

For a read-only recommendation, open Clan Games → Challenges on your phone and select **竞赛 → 读取竞赛** while idle. Clan Games support is not included in v0.1.0.

<details>
<summary>Build from source</summary>

Install the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS, Rust stable, Node.js 22, Python 3, Git, curl and unzip. Run these commands from the repository root in Bash (Git Bash on Windows). On Windows, use `python` if that is the name of your Python 3 executable.

```bash
./scripts/fetch-sdk.sh
python3 scripts/fetch-ocr.py
(cd app && npm ci && npm run tauri -- build --no-bundle)
./scripts/sync-libs.sh release
```

The desktop executable is in `target/release/`. To run the offline checks without a phone, use the same shell after the build.

```bash
if [[ "$OSTYPE" == msys* ]]; then export PATH="$PWD/vendor/bin:$PATH"; fi
cargo test --workspace --no-run
./scripts/sync-libs.sh
cargo test --workspace
cargo run --bin maacoc-engine -- regress
(cd app && node --experimental-strip-types --test tests/*.test.ts)
```

See the [developer guide (中文)](docs/development.md) for the CLI, screenshot replay, platform packages and release checks.

</details>

[User guide (中文)](docs/usage.md) · [Developer guide (中文)](docs/development.md) · [License](LICENSE)

MaaCoC is independent of Supercell. Using game automation may put your account at risk.
