# MaaCoC

基于 [MaaFramework](https://github.com/MaaXYZ/MaaFramework) 的《部落冲突》自动战斗客户端。
连接手机或模拟器，自动完成"匹配对手 → 放兵 → 结束回村"的循环。

当前状态：自动战斗已在真机（POCO F3 / Redmi K40）验证可用，带图形界面。
支持自定义配卡、卡组分享和通用投放策略。

## 环境要求

- 挂机时自动切换为 **1080×1920**，结束后尝试恢复默认分辨率。任务停止后可在挂机页点击「恢复默认」，也可在「设置 → 设备」手动调整。模板匹配使用横屏 1280×720 坐标。
- 使用已授权的 ADB 设备。没有首选设备时可自动选中唯一设备，已有首选设备时严格匹配地址。切换设备前先停止任务并断开连接。
- 输入使用 **MaaTouch**，所需 `MaaAgentBinary` 随 SDK 提供并随应用打包。缺失时连接失败，避免 AdbShell 把长按静默降级为单击。
- Rust stable（`rust-toolchain.toml` 会带上 clippy 和 rustfmt）、Node 22。

## 准备依赖

根目录没有 `package.json` —— 前端工程在 **`app/`** 子目录，所有 `npm` 命令都要在那儿跑。

MaaFramework 的 SDK 不进仓库，按平台现拉：

```bash
./scripts/fetch-sdk.sh          # 下载 v5.14.0-beta.1 到 vendor/
python3 scripts/fetch-ocr.py    # 下载并校验满仓检查使用的 OCR 模型
(cd app && npm ci)              # 前端依赖
./scripts/sync-libs.sh          # 把动态库放到 target/debug 旁边
```

## 图形界面

```bash
cd app
./node_modules/.bin/tauri dev    # 注意不要用 npx tauri，那会去装同名的另一个包
```

- **挂机**显示游戏预览和卡牌栏，右侧显示阶段、已完成局数、仓库、对手及收益。详细日志可在底部展开。过期画面和失败读数有单独提示。
- **配卡**支持按中文别名、英文和编号搜索。读取或应用成功后，可对比本地草稿与最近一次手机卡组快照。手机实际容量在应用前预检。
- **战果**保留最近 60 次已结束的挂机记录，可切换场次查看最近 48 个有读数的小时段。每日汇总按场次开始日统计，跨小时的资源变化计入后一次有效读数所在时段。局数按进入战斗准备后成功回营计算。资源净增取首末有效仓库读数之差，包含采集、消耗等变化，间隔至少一分钟才估算每小时收益及剩余时间。战利品 OCR 读全率按三项都读出的次数除以实际尝试次数，包含重读。
- **设置**分为设备、挂机、战斗、界面、高级与诊断。设备连接后不可切换目标，重置设置需要先断开并确认。

### 断线与异常处理

桌面端后台线程独立处理任务收尾、统计、日志和分辨率恢复。单次 ADB 探测失败会进入复查，网络设备只尝试重连原地址，连续三轮失败后才断开。设备已离线时无法保证恢复分辨率。

挂机阶段超过 120 秒、战斗阶段超过 300 秒无进展时，看门狗提示并尝试保存最近画面。流水线继续处理已知弹窗，45 秒内仍无进展则请求停止。长时间休眠造成的采样中断不计入超时。不会自动重开已结束的挂机。

设置的高级页面可查看应用版本、提交号、构建时间和异常截图。桌面运行日志总量上限 32 MiB。异常画面保存在日志目录的 `watchdog` 下，最多 4 张、共 8 MiB。可选节点录制在 `frames/recordings-v1` 下单独保留最多 500 张、共 128 MiB，按最旧优先清理。旧录制及手工样本不参与清理。

没有设备也能开发：前端在开发模式下会自动接上一份 mock 引擎，可以直接在浏览器里
打开 `http://localhost:5173/?page=run&theme=dark&run=1` 驱动和检查界面。
加上 `&storage=sample&metrics=sample` 可查看资源和战果示例，`&storage=failed` 可查看读取失败状态；
`?page=army&theme=dark&connect=1&army=sample` 可预览真实卡牌素材和模拟卡组，所有操作仅修改模拟状态。

## 命令行

只想要引擎和命令行工具、不碰界面，先 `cargo build --workspace`：

```bash
cargo run --bin maacoc-engine -- devices                     # 列设备
cargo run --bin maacoc-engine -- snap frame.png              # 截一帧，报告匹配空间尺寸
cargo run --bin maacoc-engine -- shell wm size               # 通过 MaaFramework 在设备上执行命令
cargo run --bin maacoc-engine -- load                        # 加载资源并列出节点
cargo run --bin maacoc-engine -- run --minutes 10            # 跑自动战斗并打印时间轴
cargo run --bin maacoc-engine -- run --strategy units-first # 先投兵种、战车、英雄，再投法术
cargo run --bin maacoc-engine -- reco FindUnit frame.png     # 在静态帧上试跑某个节点
cargo run --bin maacoc-engine -- regress                     # 对已录制的语料帧重跑识别
cargo run --bin maacoc-engine -- patch AttackStart threshold 0.9   # 只打印 diff
```

应用设置中的“投放策略”可选择法术优先（默认）或兵种优先，停止后切换，下一次运行生效。应用和命令行在开始挂机前统一设备分辨率为 1080×1920，修改分辨率后重建 MaaTouch 控制器。所有预设在收益筛选通过后先执行两次双指缩小，再向右拖动画面，然后开始投放。法术优先和兵种优先仍使用现有左侧投放位置与英雄技能流程。

“左侧分散投放”（CLI：`--strategy left-spread`）在确认对手画面后先执行两次双指缩小，再向右拖动画面，等待稳定后按兵种、战车、英雄、法术顺序投放。兵种在左侧三个点各长按 2 秒，战车和英雄从左侧中央进入；法术在进攻路径五个点各点击 3 次。每位英雄落地后等待 3 秒，再确认战斗仍在进行才点击技能；等待时间在 `SpreadHeroWait.post_delay` 调整。长按只控制节奏，不保证精确数量。

镜头手势、投放坐标、时长和间隔集中在 `assets/pipeline/left-spread.json`，坐标以 MAA 720 高画面为准，左侧分散投放最初在 POCO F3 的 1280×720 画面校准；共用镜头准备及默认预设的投放已在 Xiaomi 13 Ultra 验证。缩放达到游戏下限后继续收拢不会再改变视野；拖移也受地图边界限制。镜头准备只在进入/恢复战斗时执行，不在每个兵种投放前重复。类别顺序由 `engine/src/strategy.rs` 的流水线覆盖配置决定。此预设采用固定位置，没有阵型识别或部队跟随。

“气球探路 + 分散投放”（`--strategy air-probe`）复用相同镜头和主力投放流程，开局先寻找普通气球或火箭气球，在三个点各长按 400 毫秒，再投放主力；没有气球直接跳过。探路只执行一次，时长控制不是精确计数。相关参数在 `assets/pipeline/air-probe.json`。

挂机页在投放前从缓存画面识别卡牌，按从左到右的顺序显示图标、名称和读取时间。能读清数量时显示数量。回村后保留本局结果，下一局重新识别。卡牌栏显示开局建议，悬停查看理由。识别到至少 4 个气球或火箭气球和至少 3 个其他空中主力时建议气球探路。其余阵容若有可读兵种，按增益或破防法术建议出兵或法术优先。两类法术并存或证据不足时不作此建议。建议不会修改预设和自定义战术。

可用 `maacoc-engine replay tests/fixtures/frames` 离线试跑识别、方向判断与首张卡匹配，详见[回放说明](scripts/battle-replay/README.md)。

`regress` 是防资产退化的关键工具：`tests/fixtures/frames/` 里存着真机录下的帧和
当时的识别结果，改模板或改阈值后跑一遍就知道有没有把别的地方弄坏。
索引支持 `expected_hit: false`，可验证灰掉的卡牌不应命中；省略时沿用原有的“应命中”规则。

`patch` 按字节定点改写 `assets/pipeline/main.json`，保留注释和原有排版，
所以一行改动就只有一行 diff。不加 `--write` 时只打印，不落盘。

## 自定义配卡与分享

“配卡”页可以点击“读取手机当前卡组”回填部队、法术和战车；请先回到村庄或打开配兵界面；新版会经过“战斗 → 编辑军队”进入。入口识别失败会提示原因，设备保持连接，可直接重试。读取不会增删部队，遇到相似或无法确认的卡牌会停止。
也可按英文名称选择卡牌，填写数量后点击“应用到手机”。
选卡与已选卡组分别滚动，数量可在两侧编辑；应用操作始终保留在已选卡组下方。
种类计数显示当前配置是否超出支持范围，人口与实际容量仍由手机预检确认。
流程先检查游戏当前开放的卡牌和军队容量，再替换现有配置；配完核对数量及总人口／容量。
失败会停止，不会自动开始战斗。英雄、宠物和装备沿用手机当前配置。
目前最多配置 6 种兵、6 种法术和 3 种战车；未配置的类别会被清空。
活动卡列表包含往期素材，游戏未开放的卡牌会在预检时停止。

“生成分享码”导出 `MC2:` 字符串，包含卡组、当前投放策略和自定义战术。
导入只更新本地配置，点击应用后才操作手机。分享码不携带设备地址、账号或挂机筛选设置。
“自定义战术”可按卡牌排列释放步骤，配置点击次数、固定坐标、步骤前等待和点击后等待（毫秒），最多 32 步／600 次点击。
停止任务后，可在战术页添加步骤并在坐标网格上点选目标，也可使用当前 16:9 横屏画面定格选点。点选只编辑本地坐标，不会点击手机。坐标以 1280×720 匹配空间为准，Y 限制在 40～560，避免点击顶部和底部控制区。
可选择开始前先缩小、向右拖动画面。不可用卡牌会跳过；步骤结束后沿用设置中的通用策略释放剩余卡牌。
点击次数不等同于成功投放数量，点位是否在可投放区域需实机校准。战术默认关闭，停止流程后编辑，下次开始生效。
分享码不兼容旧版格式。
这份格式参考 [MAA 作业协议](https://docs.maa.plus/zh-cn/protocol/copilot-schema.html) 中编队与动作一起存储的思路。

命令行也可使用 `cargo run --bin maacoc-engine -- army army.json --device <serial>`。
使用 `cargo run --bin maacoc-engine -- army-read --device <serial>` 可只读导出当前卡组 JSON。
增加 `--verify-only` 可只检查当前卡组，不移除或添加卡牌。
JSON 形式为 `{"entries":[{"id":"Unit/13_ElectroDragon","count":11}]}`，卡牌 ID 见 `assets/army.json`。
该命令同样会替换三类配置，数量为 0 的条目不要写入。

## 测试与检查

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cd app && npx tsc --noEmit
```

## 打包发布

```bash
cd app
./node_modules/.bin/tauri build --bundles app,dmg     # macOS
./node_modules/.bin/tauri build --bundles nsis        # Windows
./node_modules/.bin/tauri build --bundles deb         # Linux
../scripts/verify-bundle.sh                           # 检查包里确实带了资源和动态库
```

产物在 `target/release/bundle/` 下按类型分目录：`macos/MaaCoC.app`、`dmg/*.dmg`、
`nsis/*.exe`、`deb/*.deb`。

构建前会自动把 `assets/` 和 MaaFramework 的运行库收集进包；可执行文件的 rpath
同时指向自身目录和资源目录，开发和发布两种布局都能加载到库。

CI（`.github/workflows/ci.yml`）在 ubuntu / windows / macos 三个平台上跑格式、
clippy、单元测试和离线识别回归。发布（`.github/workflows/release.yml`）由 tag
触发，产出 macOS `.app`/`.dmg`、Windows 安装包和 Linux `.deb`。

> 尚未做代码签名和公证，第一次打开需要右键 → 打开绕过 Gatekeeper。
> Linux 的 AppImage 暂时没出：runner 上没有 FUSE，`linuxdeploy` 只会报一句
> `failed to run linuxdeploy`，先只发 `.deb`。

## 目录

| 路径 | 内容 |
| --- | --- |
| `engine/` | 引擎库与命令行：设备连接、常驻任务、事件流、识别试跑、离线回归、pipeline 改写 |
| `app/` | Tauri 壳（`src-tauri/` Rust 命令层）+ Material Web 前端（`src/`） |
| `assets/` | 模板图片与 pipeline 定义，被引擎和界面共用 |
| `scripts/` | 拉 SDK、同步/收集动态库、校验产物、无头截图；`refresh-cards/` 见其 README，从游戏更新包重导卡面图 |
| `tests/fixtures/` | 离线回归用的真机语料帧 |
| `src/`、`cmake/`、`CMakeLists.txt` | 旧的 C++ 宿主，仍可用 `cmake -B build && cmake --build build` 构建，但已不是主路径 |

## 界面与配色

界面用 Material Design 3：颜色不是手挑的，而是用 Google 官方
`material-color-utilities` 从一颗种子色（`#F5A623`）按 HCT 算出深浅两套配色，
MWC 组件读同一批 CSS 变量，所以不会出现"这里深蓝那里浅蓝"的漂移。
图标字体和 Roboto 都随包分发，离线也能正常显示。

## 许可

见 `LICENSE`。本项目与 Supercell 无关联。自动化操作存在账号风险，请自行判断。

### 仓库满后停止

挂机刷资源默认在每次出击前检查仓库。只有金币、圣水、黑油全部达到游戏弹窗里的最大储量才停止，不写死容量。容量在本次挂机中缓存；尚有容量缺失时先依次补读三项，后续轮次继续重试缺失容量。三项容量齐全后，顶部数量明确低于已知容量时跳过弹窗，疑似全满时重新打开弹窗核实，每次重新开始挂机时清空缓存。回营后先等待画面稳定，首次读不到金币容量时重新打开提示一次；仍读取失败时提示并继续本轮出击，不把未知容量当作满仓。设置页可以关闭此检查；命令行使用 `--keep-farming` 关闭。

目前已验证中文界面、1280×720 匹配截图的容量弹窗识别。资源数量按顶部三行的位置读取，容量识别只扫描对应提示框的第一行，要求匹配“最大储量”标签及同一行的数字。OCR 模型由 `scripts/fetch-ocr.py` 从 MaaCommonAssets 下载并校验 SHA-256，打包流程会自动拉取。

### 开战收益筛选

设置页可输入最低金币、圣水、黑油及金币＋圣水合计，并选择“任一条件”或“全部条件”。0 表示不限制该项；全部为 0 时任何对手都可开战。筛选默认关闭，运行中不能修改，重新开始后生效。

启用后，在搜索到对手且“下一个”按钮可见时读取可获得战利品：达标才进入原投放策略，不达标搜索下一个；连续三次读不清就跳过当前对手，和收益不足共用连续跳过上限。用完跳过次数后，下一位对手仍未达标或无法辨认时停止。此条件仅衡量资源收益，不评估防御强度或胜率；已开始的战斗恢复时不会重新筛选。

命令行战术验证：`cargo run --bin maacoc-engine -- run --tactics tactics.json`。
配置示例：
```json
{"enabled":true,"prepareCamera":true,"steps":[{"card":"Unit/0_Barbarian","count":5,"x":150,"y":310,"delayMs":0,"intervalMs":150}]}
```


可选的「按仓库余量筛选」默认关闭。开启满仓检查且三项读数均可靠、两分钟内有更新时，忽略已满资源，按剩余容量限制单项门槛和可计入的收益。金币与圣水合计只计算能存入的部分。“任一”模式下，若有条件仍能存下完整门槛，优先按这些条件筛选，避免只差少量就满的资源单独触发开战。所有条件都接近满仓时按实际余量筛选。数据缺失、过期、异常或全满时沿用原筛选条件，判满仍由仓库检查负责。

开启收益筛选后，符合条件的准备画面若能识别出明显集中在一侧的圣水瓶（包括部分低液位样式），挂机页会给出方向提示。该提示基于缩放前的画面，不会改变投放位置或自动结束战斗。

战果页的「策略收益对比」按预设策略和是否开启自定义战术分组。每项资源的小时收益等于各场净增总和除以对应的有效观察总时长，缺失读数不计入。旧记录缺少策略时不参与对比。
