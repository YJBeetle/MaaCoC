# 更新卡面

游戏更新后，从 `.sc` 重新合成家乡战斗条的 Unit、Hero、Spell、Siege 卡牌模板，并导出 Squad 小队预览。

## 为什么需要工具

卡底和人物图分存在 `ui.sc` 的不同符号里。脚本将两者的网格映射到同一画布，
按顶点与 UV 直接绘制成卡牌：
普通兵、活动兵和超级兵按实例名选择 `unit_slot` 的 `attack_button`、
`attack_button_2` 和 `attack_button_3`，这样插入新图层后仍能取到原来的卡底。
小队预览使用绿色的 `attack_button_5`，沿用普通兵的卡面位置和遮罩，待实机校准。
英雄用 `hero_slot` 图层 2，法术用 `spell_slot` 图层 1，攻城机器用 `siege_slot` 图层 1。
数量、等级及卡底 alpha 低于 50% 的边角填成纯绿，供 MAAFW 的
`green_mask` 跳过。
每类卡牌共用一套遮罩位置；咏王另遮住右下角的模式切换开关。
兵种图标按 SC 顶点所在的方形画布定位；可见网格缺少一侧时保留透明留白，避免拉伸后偏移。
攻城机器卡面相对卡底上移，统一遮住感叹号、等级和状态按钮。
战车的 `SIEGE_FACE_BOX` 按 720 高实机画面校准；状态按钮的遮罩包含黑边及高光，避免开关状态影响匹配。
所有卡牌共用 `CARD_RENDER_SCALE = 1.5`：先以较高采样密度绘制，在预乘 alpha 状态下用双线性滤波缩到最终尺寸，模拟设备 1080 高到 MAA 720 高的采样过程。`CARD_SCALE` 仍控制最终尺寸；纯绿遮罩在缩小后绘制，保持颜色精确。

`.sc` 的结构（v6 容器）：

```
SCFILE 容器 = "SC" + 版本 + FlatBuffers 描述头长度 + 描述头 + zstd 帧
描述头      = 包含符号元数据（每条有名字和 16 字节哈希）
正文        = 连续的 [u32 长度][flatbuffers 分块]
              Resources / Exports / TextFields / Shapes / MovieClips / Modifiers / TextureSets
```

当前 `ui.sc` 的外层头部：偏移 `0..1` 是 `SC`，`2..5` 是小端版本号 `6`，`6..7` 是 `0`；
偏移 `8..11` 的 `196476` 是**描述头长度**。描述头位于 `12..196487`，本身也是
FlatBuffers，3043 条符号元数据在其中；zstd 帧从偏移 `196488` 开始。

推导链：`FBExports` 给出「符号名 ↔ 对象 id」，id 解析到 `FBShape` 的绘制命令
`{页号, 顶点数, 起始顶点下标}`，再回 `FBResources.shape_points` 取顶点
`{float x, float y, u16 u, u16 v}`；顶点的 `(x, y)` 决定画布位置，UV 决定纹理采样。

这套格式有公开参考实现（`sc-workshop/SupercellFlash`、`danila-schelkov/supercell-swf`），
schema 直接可用，不需要逆向。

## 准备环境

```bash
pip install pillow zstandard texture2ddecoder
```

## 拉取文件

从设备拉取 APK

```bash
adb pull "$(adb shell pm path com.supercell.clashofclans | tr -d '\r' | sed 's/^package://' | grep /split_install_time_asset_pack.apk)" var/coc-unpack/apk/
```

提取家乡的 `ui.sc`。19.32 版将它和外置的 `ui_*.sctx` 图集放在
`assets/base-attachments/`，提取时按附件头里的原始路径匹配。

```bash
python3 scripts/refresh-cards/extract_ui.py var/coc-unpack/apk/split_install_time_asset_pack.apk var/coc-unpack/sc
```

## 合成卡牌模板

```bash
scripts/refresh-cards/export_cards.py var/coc-unpack/sc/ui.sc
scripts/refresh-cards/export_cards.py var/coc-unpack/sc/ui.sc --out /tmp/cards
```

默认输出到 `assets/image/Cards/{Unit,Squad,Hero,Spell,Siege}/<卡牌名>.png`；
流水线中的 `FindUnit`、`FindHero`、`FindSpell`、`FindSiege` 从这四个目录读取模板。
12 张小队模板单独放在 `Squad` 目录，供解锁后对照。
当前内置 68 张 Unit、6 张 Hero、19 张 Spell、9 张 Siege 的元数据；以后可在 `export_cards.py` 的
对应数组中追加卡牌及其 SC 符号，不扫描旧模板目录，也不导出建筑大师卡牌。
Unit 文件名沿用原模板编号（如 `0_Barbarian.png`、`13_ElectroDragon.png`），
超级兵仍用无编号名称；战车使用游戏中的英文名称，方便在文件夹中浏览。
输出倍率由 `export_cards.py` 顶部的 `CARD_SCALE` 控制。
缩放后宽高上限为 1000 像素。
卡面按各类 slot 的固定位置映射到卡底；英雄肖像使用统一的 SC 画布范围保留留白。
需要按 720 高的实机战斗画面对比倍率时，修改对应常量后重新导出。
卡牌用尽后会变灰，四个 `Find*` 节点均使用反向 `TM_SQDIFF_NORMED`
（`method: 10001`），按像素差异区分彩色可用卡和灰卡。
实机截图核对后的阈值为兵种、英雄、法术、攻城机器均 `0.95`。

常用参数：

| 参数 | 作用 |
|---|---|
| `--out /tmp/cards` | 将模板写到独立输出根目录 |

重复导出会覆盖同名文件，但不会自动删除输出目录里本次未生成的旧 PNG。
发布资源包前应检查这四个目录是否包含最新模板；`--out /tmp/cards` 只用于单独预览，
不会更新流水线正在使用的模板。

## 查看通用 SC 的推导结果

```bash
scripts/refresh-cards/scframes.py var/coc-unpack/sc/ui.sc -o ui.frames.json
scripts/refresh-cards/scframes.py var/coc-unpack/sc/ui.sc --png-out var/coc-unpack/frames
scripts/refresh-cards/scframes.py var/coc-unpack/sc/ui.sc --web-out var/coc-unpack/web
scripts/refresh-cards/scframes.py var/coc-unpack/sc/ui.sc --web-out var/coc-unpack/web --filter capacity_slot
scripts/refresh-cards/scframes.py var/coc-unpack/sc/ui.sc --textures-out var/coc-unpack/textures
```

它会检查保留下来的非零面积矩形是否落在对应纹理页内；无效页号、顶点范围等结构错误会直接报错。
输出 `越界自检: 0 处异常` 说明这批矩形通过了边界检查，但不代表卡面朝向和选块都正确。
树状输出会列出各分块的已读字段和最多 6 个示例；`TextFields` 等未用于卡面推导的内容只统计数量。
`-o` 写出的 JSON 仍包含全部矩形。
`--png-out` 按顶点 `(x, y)` 和 UV 对三角网格做纹理映射，生成各图层的首帧 PNG 与
`index.html` 浏览页。顶点到像素的倍率在 `scrender.py` 的 `PIXELS_PER_UNIT` 中，当前为 1。
输出宽高默认各不超过 1000 像素；可用 `--max-size` 修改。超限时等比缩小，文件名会注明
缩放前后的尺寸（例如 `--2400x1200-to-1000x500.png`），浏览页也会列出两种尺寸。
`--png-out` 取首帧。`--web-out` 生成 `index.html`，将静态图和动画都编码为 WebP（质量 75），适合网页浏览；
它需要系统安装 `img2webp`。`--png-out` 的 PNG 和浏览页仍可独立使用。
`--png-out` 和 `--web-out` 都只保存根 MovieClip 的各图层图片，浏览页按子对象顺序
叠出组合预览，不另存组合图片。图层使用同一画布和透明背景。
根 MovieClip 只有一个图层时，网页只显示该图层一次。
文字层在浏览页的组合图上居中叠加 `######`，并单独显示占位卡片；
文字由浏览器以系统默认字体绘制，图片文件不包含文字。
浏览页都把同一符号的组合图与图层放在一组；顶部可按符号名筛选整组，并显示匹配数量。
导出时可用 `--filter` 按符号名包含的文字筛选，不区分大小写；重复传入时匹配任一条件。
筛选只影响 PNG/WebP 导出及其浏览页，已有目录中其他文件不会因此删除。
在 `--web-out` 中，每个图层从自己的首个有效画面开始，播放自己的完整动画；
父层停止显示后沿用它最后一次可见时的变换，末尾重复画面会缩短。
网页上的各图层动画独立循环，不对齐根对象的时间轴。动画各帧共用一张固定大小的画布。
使用 `.sc` 记录的帧率；`--max-size` 同样控制画布宽高上限。
相邻画面相同时，编码器可能合并帧，但会保留总播放时长。渲染会应用子对象的 2D 矩阵；
嵌套 MovieClip 从首次出现时开始计帧，实例的颜色变换会随层级叠加；文本和裁剪遮罩尚未还原。
`--textures-out` 导出 TextureSets 的各纹理页原尺寸 PNG（`page-000.png` 等），
并生成 `textures.html` 浏览页。每页按 TextureSets 页号读取，优先使用 highres 槽。

## 验收要看什么

1. 检查新模板中的卡面、卡底是否对齐，普通兵为蓝底、超级兵为红底。
2. 检查数量、等级以及卡底 alpha 低于 50% 的边角是否为纯 `(0,255,0)`。
3. 按 MAAFW 的 720 高度匹配实际画面，必要时调整 `CARD_SCALE` 并验证 TemplateMatch 分数。

卡面位置和动态区域目前按 `ui.sc` 这份样本及现有模板确定；游戏更新后如果卡底布局改变，
需复查 `export_cards.py` 中的 `*_FACE_BOX` 与 `*_MASKS`。卡牌名与 SC 符号的对应关系
由脚本内元数据人工维护。

## 配兵界面模板

`export_cards.py` 同时生成 `assets/image/Army/` 和 `assets/army.json`；
使用 `--army-only` 可只更新配兵模板，保留已校准的战斗栏图片。
兵种与法术抽屉为 116×116；战车使用 `train_item_siege_2025` 与独立 `_train` 卡面，尺寸 216×250。
每张卡输出彩色识别图、不可用态提亮灰图、界面预览和总览缩略图；纯绿色区域略过动态信息。
三辆战车总览会重叠，识别图只保留左侧 64 像素。
配兵尺寸和位置依据 POCO F3 的 1280×720 实测画面，游戏更新后需要重新校准。

## 按等级导出家乡资源建筑

沿用卡牌脚本的 Pillow、zstandard、texture2ddecoder 依赖。在仓库根目录执行，输入已拉取的资源 APK，输出目录须尚不存在。

```sh
base=var/coc-unpack/19.32.21-190032022
apk="$base/apk/split_install_time_asset_pack.apk"
python3 scripts/refresh-cards/export_buildings.py "$apk" "$base/resource-buildings"
MAACOC_ASSET_APK="$apk" python3 scripts/refresh-cards/test_export_buildings.py -v
```

也可直接传入与外置纹理同目录的 `buildings.sc`。省略测试环境变量时只跑合成样本。实际 APK 测试在临时目录检查 PNG 模式、尺寸、非空像素和哈希。另请目视检查 `preview.png`。

输出为 `<类别>/<两位等级>.png`。在 19.32.21 中，金矿、圣水收集器各 18 级，暗黑重油钻井 12 级，金库、圣水瓶各 20 级，暗黑重油罐 14 级，共 102 张。`index.json` 记录源文件摘要、原始符号、对象编号、纹理页号、图片尺寸和 SHA-256。升级时对比两版索引可查出改动。缺失整类、等级断档或重复时导出失败，末尾等级的变化需通过对比索引确认。

仅导出常规建筑首帧，排除活动、加速、战争等变体。仓库呈空仓外观，游戏画面还会叠加库存、动画与遮挡。战场定位仍需用真实截图验证缩放和误检。输出留在 `var/`，不随应用分发。
