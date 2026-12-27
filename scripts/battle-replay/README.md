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

## 用 APK 导出的圣水库复核实拍帧

可选脚本依赖 NumPy 和 OpenCV Python。先按 [素材导出说明](../refresh-cards/README.md) 生成建筑目录，再从仓库根目录运行。

```sh
sprites=var/coc-unpack/19.32.21-190032022/resource-buildings
python3 -B scripts/battle-replay/calibrate_buildings.py "$sprites"
python3 -B scripts/battle-replay/calibrate_buildings.py "$sprites" --scales 0.40 --tolerance 14
```

脚本在画面中央区域盲扫各等级圣水库，跳过缩放后短边小于 28 像素的模板。先用灰度图减去高斯模糊结果，减弱背景和填充量影响，再做归一化相关匹配。默认扫描 0.34～0.44 共六个比例，阈值 0.30。同一目标只计一次。默认采用原有 8 像素容差。原标注靠近液面，素材中心包含底座，可用 14 像素容差对照。输出中的 level 代表最接近的素材等级，实际等级未经验证。

19.32.21 素材在 0002、0020、0046 三张校准帧中，8 像素内分别匹配 0、1、4 个标注，合计 5/12。放宽到 14 像素时匹配 12/12，均选择 18 或 19 级模板、0.40 倍缩放。多尺度搜索在结算页 0043 和选模式页 0044 各误报一次。固定 0.40 倍后两种容差的结果不变，两张反例均无误报。样本有限，不能由此推断其他等级、镜头或建筑的准确率。实际分析仍需先确认备战画面。
