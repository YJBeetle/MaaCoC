# 部落竞赛任务与图标

在仓库根目录离线运行。使用本机最近留存的资源包 `split_install_time_asset_pack.apk`，无需手机或网络。以下示例使用游戏 19.32.21 的本地路径。换版时将 `apk` 改为对应文件。

## 复查现有版本

`export_tasks.py` 只需 Python 标准库。渲染与生成特征还需要 Pillow、zstandard、texture2ddecoder、NumPy 和 OpenCV。已验证的环境为 Python 3.14、Pillow 12.0.0、zstandard 0.25.0、texture2ddecoder 1.0.6、numpy 2.4.1、opencv-python 4.13.0.92。

下面的命令将结果写进新的 `var/` 子目录，并逐字节比较任务表和特征文件。两个 `cmp` 都没有输出且退出码为 0 即表示一致。

```sh
apk=var/coc-unpack/19.32.21-190032022/apk/split_install_time_asset_pack.apk
mkdir -p var
work=$(mktemp -d var/clan-games.XXXXXX)
python3 -B scripts/clan-games/export_tasks.py "$apk" --out "$work/clan_tasks.json"
cmp "$work/clan_tasks.json" engine/src/clan_tasks.json
python3 -B scripts/clan-games/render_icons.py "$apk" --tasks "$work/clan_tasks.json" --out "$work/icons"
python3 -B scripts/clan-games/export_icons.py "$work/icons" --out "$work/clan_icons.bin"
cmp "$work/clan_icons.bin" engine/src/clan_icons.bin
```

## 处理流程

1. `export_tasks.py` 从任务表读取启用且有正分值、正时限的任务。一个图标可以对应多个分数，图标和分数的组合必须唯一。
2. `render_icons.py` 默认读取 `engine/src/clan_tasks.json`。它按任务的 `icon` 查找导出符号，并用 `score` 和 `name` 建立映射。只从 APK 提取任务所引用的 `ui.sc`、`buildings.sc`、`buildings2.sc` 及同名数字纹理页。脚本在临时目录中复用卡牌工具的 SC 解析和首帧渲染逻辑，正常完成或抛出异常时清理临时目录。输出目录必须位于仓库 `var/` 下且尚不存在。成功后保留透明 PNG 和 `index.json` 供离线核对。
3. `export_icons.py` 从索引和 PNG 生成图标键、可用分值及 18×18 归一化对比度特征。直接运行时默认写入 `engine/src/clan_icons.bin`，仅复查时应像上例一样指定 `--out`。

19.32.21 的 277 条任务共引用 218 个不同图标，其中 UI 107 个、家乡建筑 66 个、第二组建筑 45 个。渲染成功只说明符号可解析。新版应另用任务面板截图核对识别结果，尤其注意相似图标、遮挡和动态角标。确认后一起更新 `engine/src/clan_tasks.json` 和 `engine/src/clan_icons.bin`。APK、纹理页、渲染图片与中间索引仅留在本地。
