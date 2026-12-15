# Windows x64 安装与回退

1. 下载[配套的自然美型 Windows 包](https://yeliannaa.github.io/natural-shaping/photocraft.html)和[官方 PhotoCraft v0.23.1 ZIP](https://github.com/storytold/photocraft/releases/download/v0.23.1/photocraft-0.23.1-windows-x64-portable.zip)。按[发行页](https://github.com/yeliannaa/natural-shaping/releases)核对 SHA-256。第三方补丁主程序和核心未签名。
2. 只解压自然美型到可写目录。双击 `开始试修.cmd`，选官方 ZIP 或已解压的 `photocraft.exe`。通过校验后接入官方 CLI。也可分开用 `Setup-Natural-Shaping.cmd` 和 `Launch-Natural-Shaping.cmd`。
3. 打开「自然美型 → 快速修图」。[实机教程](https://yeliannaa.github.io/natural-shaping/photocraft.html#quick) · [官方发布页](https://github.com/storytold/photocraft/releases/tag/v0.23.1)

**一键试修**　登录 Codex，选择 2400 万像素、96 MB 以内的 JPEG 或 PNG，点「生成预览」。Codex 接收缩略图，适用时 Image 会收到局部裁片。先确认发送权限。「对照与导出」可找回上次试修。

**整图高 P**　载入原片、草图和[已确认方案 JSON](../skills/photocraft-natural-shaping/references/workflows.md#整图高-p-与局部复核)。点「准备整图高 P」在本机裁图，用获授权的 Image 生成候选。选回候选，可附同尺寸灰度蒙版，点「按保护区回贴并检查差异」。看整图、脸与接缝再「另存成片」。

## 从 0.13.0 或 0.12.0 升级

退出旧版，备份版本目录旁的 `natural-shaping-user-data` 或 `NATURAL_SHAPING_DATA_DIR` 指向的目录。新版并排解压，复用官方 ZIP，先试旧工程副本。启动器更新托管的核心与 CLI 路径，保留自选路径、项目和预设。回退先退新版再开旧版，必要时恢复备份，勿同时写同一工程。
