<p align="center"><img src="app/src-tauri/icons/128x128.png" width="88" alt=""></p>
<h1 align="center">MaaCoC</h1>

<p align="center"><a href="README.md">English</a> · <strong>简体中文</strong></p>

MaaCoC 是一款运行在电脑上的**《部落冲突》安卓端助手**。它基于 [MaaFramework](https://github.com/MaaXYZ/MaaFramework)，可以自动匹配对手、投放部队并回营。你可以设定战利品门槛、查看仓库收益，也可以把配卡和战术复制成一段文字发到群里。

## [下载 MaaCoC](https://github.com/YJBeetle/MaaCoC/releases)

| 系统 | 下载文件 | 使用方式 |
| --- | --- | --- |
| macOS · Apple 芯片 | `.dmg` | 将 MaaCoC 拖入「应用程序」。目前采用临时签名，未经 Apple 公证。 |
| Windows · x64 | `-setup.exe` | 双击安装。安装包尚未签名。 |
| Linux · x86-64 | `.AppImage` | 赋予执行权限后直接运行。 |
| Debian / Ubuntu · amd64 | `.deb` | 用系统包管理器安装。 |

## 第一次使用

1. 在电脑安装 [Android 平台工具](https://developer.android.com/tools/releases/platform-tools?hl=zh-cn)。连接安卓手机或模拟器，允许调试，确认 `adb devices` 中目标设备的状态为 `device`。
2. 在游戏中准备好部队。打开 MaaCoC，在「设置 → 设备」选择目标设备，点击右上角「未连接」建立连接。
3. 在「挂机」页点击「开始刷资源」。要结束时点击「停止刷资源」。

当前源码中的挂机、读取或应用卡组、读取部落竞赛都使用 **1080 × 1920**。助手会在任务开始前切换分辨率，结束后尝试恢复默认值。仅连接设备和预览画面时保持手机原样。

桌面界面为中文。仓库检查、闲置重载和领取胜利之星已在简体中文、英文游戏界面实测。部分活动弹窗可能需要手动处理。

默认情况下，确认金币、圣水、黑油全部满仓后自动停止。仓库读数不可靠时会提示并继续。

在「配卡 → 方案」保存常用战术，在「配卡 → 分享」复制分享文本或预览他人的方案。导入只更新本地草稿，点击「应用到手机」才会替换游戏里的配兵。

使用当前源码构建的版本时，可以在开始刷资源前开启「竞赛 → 挂机时自动推进」。助手会在出击前检查挑战进度，已有任务就继续打，空闲时自动接取能用当前军队累计完成的免费家乡挑战。此选项默认关闭，不花宝石，也不放弃挑战。

只想看推荐时，先在手机打开「部落竞赛 → 挑战」，再在空闲状态点击「竞赛 → 读取竞赛」。v0.1.0 尚未包含部落竞赛功能。

[使用与排障](docs/usage.md) · [开发指南](docs/development.md) · [许可协议](LICENSE)

本项目与 Supercell 无关联。使用游戏自动化存在账号风险。
