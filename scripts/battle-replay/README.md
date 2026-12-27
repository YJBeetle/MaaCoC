# 离线对照投放方向

本工具只读本地图片和流水线，使用 Python 3.9 以上标准库，不连接设备，不改动运行时。

```sh
python3 scripts/battle-replay/replay.py
python3 -B -m unittest discover scripts/battle-replay
```

每一行输出一个场景。样本采用仓库中三张 1280×720 准备画面，人工标注各图中四个可见圣水瓶建筑的近似中心。SHA-256 用于避免截图更新后沿用旧标注。

- `default` 使用 main.json 中普通兵种和 5 个法术的目标框中心，`spread` 使用 left-spread.json 中 3 个兵种点和 5 个法术点。
- `troop` 和 `spell` 分别计算。每个建筑取到最近投放点的屏幕直线距离，最后按建筑等权平均，单位为像素。重复落在同一个位置只算一个点。
- `left` 为现有位置，`mirror` 为假设按屏幕中线水平翻转的位置。右侧的点可能处在禁放区或遮挡按钮上。工具不生成任何可执行操作。

| 场景 | 普通法术点左侧 / 镜像 | 分散法术点左侧 / 镜像 |
| --- | ---: | ---: |
| 0002 | 282.0 / 152.2 | 343.4 / 212.0 |
| 0020 | 70.9 / 425.8 | 162.7 / 498.5 |
| 0046 | 93.1 / 427.1 | 140.2 / 498.0 |

在这些静态场景中，单纯镜像只让第一个场景更接近标注目标。截图未统一缩放、平移，且未标注资源存量、可落点、兵种行进路线、法术效果或最终收益。不要据此推断实战命中率或启用自动换边。

## 补充样本

按 samples.json 的格式建立自己的标注文件，记录图片文件名、完整 SHA-256 和目标中心坐标数组。按同类目标分批采集，优先使用镜头准备结束后、首次投放前的未遮挡画面。保持坐标在 X 0～1279 和 Y 40～560 内。用以下命令指定本地目录。

```sh
python3 scripts/battle-replay/replay.py --samples /path/to/labels.json --frames /path/to/frames
```

## 用引擎核对卡牌和目标

从仓库根目录运行。请先按主 README 准备本地 SDK。

```sh
cargo build --release --locked --bin maacoc-engine
target/release/maacoc-engine replay tests/fixtures/frames
python3 scripts/battle-replay/replay.py --engine target/release/maacoc-engine
```

`replay` 接受一张 PNG 或包含 index.jsonl、recordings-v1 的录制根目录。按文件路径去重，每张图输出一行 JSON。只对命中 FindNext 的 1280×720 备战画面生成方向和战术建议。其他帧可显示识别卡牌，尺寸不符时标为 unsupported。回放只执行识别，不发送触控。

`recommendation` 依据可读数量选择预设，`firstMatch` 依照预设顺序在原图尝试匹配首张卡。若无建议或未命中，相应字段缺省。静态图片无法模拟后续镜头、部队移动或实际收益。

对照脚本的 `observed` 会核对方向建议中的目标中心，每个中心最多匹配一个 8 像素以内的标注。未给出方向时 matched 和 unmatched 均为 0。三个校准样本中，0002 命中右侧 3 个，0046 命中左侧 4 个，0020 未给出方向。校准样本不能代表其他阵型的准确率。

## 用 APK 导出的仓库素材复核实拍帧

可选脚本依赖 NumPy 和 OpenCV Python。先按 [素材导出说明](../refresh-cards/README.md) 生成建筑目录，再从仓库根目录运行。

```sh
sprites=var/coc-unpack/19.32.21-190032022/resource-buildings
python3 -B scripts/battle-replay/calibrate_buildings.py "$sprites"
python3 -B scripts/battle-replay/calibrate_buildings.py "$sprites" --kind all
python3 -B scripts/battle-replay/calibrate_buildings.py "$sprites" --kind all --fast
python3 -B scripts/battle-replay/calibrate_buildings.py "$sprites" --kind all --inspect /path/to/frame.png
python3 -B scripts/battle-replay/calibrate_buildings.py "$sprites" --kind all --samples /path/to/labels.json --frames /path/to/frames
MAACOC_BUILDING_SPRITES="$sprites" python3 -B -m unittest discover scripts/battle-replay
```

默认只扫圣水库。`--kind` 也可单独选 `gold_storage` 或 `darkelixir_storage`，选 `all` 时联合扫描三类仓库。先在 1280×720 画面中央盲扫各等级素材，再用标注核对。单类扫描比例为 0.34～0.44，联合扫描扩至 0.50，间隔均为 0.02。跳过缩放后短边小于 28 像素的模板。灰度图减去高斯模糊结果后做归一化相关匹配，默认阈值 0.30。

圣水库标注靠近玻璃球中心。用素材里透明度通道值 16～239 的像素质心定位玻璃球，按模板尺寸等比换算，减少底座带来的纵向偏移。半透明区域不足整图 5% 时回退到外框中心。金币和黑油仓库直接使用外框中心。

联合扫描以相距超过 18 像素的建筑分别投票。相同比例要获得过半票数，至少有三座建筑、两类仓库支持。随后从这个比例的全部候选中重新去重，允许同一座建筑在相邻比例上有略高的分数。没有共识时 `commonScale` 为 `null`，不输出有效候选。每个标注只用一次，默认容差为 8 像素。

- 自定义标注沿用 `samples.json`。圣水库用 `targets`，金币和黑油仓库分别用 `gold_storage` 和 `darkelixir_storage`。为所选类别逐一提供坐标数组，空数组表示确认无该类目标。脚本校验素材和已标注帧的 SHA-256。
- 每张图每类一行 JSON。`matched` 记录目标坐标、识别中心及误差，`boxCenter`、`boxErrorPx` 和 `boxMatched` 用于对照同组候选的外框中心。`missed` 和 `extra` 分别列出未命中的标注和未对应到标注的候选。`scaleRejected` 记录被联合比例筛掉的峰值。`--inspect` 只输出盲扫候选和诊断信息，无需标注。

### 可选加速与回退

默认联合扫描遍历所有等级和比例。在 19.32.21 素材上共 460 个组合。显式传入 `--kind all --fast` 时，先用各类最高三级和等级为 5 的倍数的素材，在半分辨率上筛选 151 个组合。去重后取最高分的至多 16 个位置，在原图局部复核同一素材及其相邻比例。获得共同支持的比例后，在原图用该比例重新扫描所有等级。每张图都独立估计，避免镜头变化后沿用上一帧的比例。

加速模式每行额外输出 `fast.estimatedScale` 和 `fast.fallback`。无法估计共同尺度时，`fast.reason` 为 `noConsensus`。原图复扫无法确认估计时，该字段为 `unconfirmedScale`。这两种情况都会重新执行全量扫描。未回退时，`bestRejected` 和 `scaleRejected` 仅涉及原图复扫过的比例。排查其他比例的候选时请去掉 `--fast`。

### 离线复核结果

以 19.32.21 素材复核 0002、0020、0046，圣水库在原有 8 像素容差内从外框中心的 5/12 提升到玻璃球中心的 12/12。同组 12 个候选的平均位置误差从 7.41 降至 3.16 像素。单类扫描仍在结算页 0043 和选模式页 0044 各误报一次。联合扫描在三张备战帧命中圣水库 12/12、金库 12/12、黑油库 3/3，两个反例均未通过比例检查。

早期全量扫描曾在一张单独录制的备战帧上以 0.38 倍命中 9/9，盲扫与带标注复核的输出位置相同。该帧未纳入以下加速测试。

将搜索区下沿从 585 扩到卡牌图标上方的 592 后，用于扩展缩放范围的另三帧从 23/25 提升到 24/25。仍漏掉一座被英雄强化提示遮挡的圣水库，另有一个未标注的金库候选。

使用同一台机器上的 24 张不同截图交替先后运行两种扫描，排除读取图片和初始化模板的耗时。加速和全量扫描在这批图的共同缩放比例、候选类别、中心和模板等级上均一致。7 张回退到全量扫描。单帧中位耗时从 1.948 秒降至 0.419 秒，均值从 1.985 秒降至 0.964 秒。其中单独选出的 5 张回归图有 3 张回退，中位耗时从 1.966 秒增加到 2.101 秒。样本含同一对手在不同阶段的画面，算法输出一致不能证明识别正确或其他场景也会提速。

实际使用前仍需核对备战画面。`level` 只代表最接近的素材等级，无法据此确定真实等级、库存或实战收益。此脚本只用于离线复核。
