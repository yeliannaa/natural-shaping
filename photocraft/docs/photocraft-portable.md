# PhotoCraft 自然美型便捷包

自然美型 0.13.0 适用于  PhotoCraft **v0.23.1 Windows x64 便携版**。按公开发行附带的 SHA-256 核对自然美型 ZIP 后，将它解压到日常有写权限的目录。

1. 下载 PhotoCraft 官方便携 ZIP。[下载官方 ZIP](https://github.com/storytold/photocraft/releases/download/v0.23.1/photocraft-0.23.1-windows-x64-portable.zip) · [官方发布页](https://github.com/storytold/photocraft/releases/tag/v0.23.1)
2. 在便捷包内双击 `开始试修.cmd`，在选择框里直接选中官方 ZIP，也可选解压后官方目录里的 `photocraft.exe`。校验并接入官方 CLI 后会打开 PhotoCraft。之后再次双击同一个入口即可启动。
3. 打开「自然美型 → 一键试修」，选一张照片，点「生成预览」。详细准备与启动也可分别使用 `Setup-Natural-Shaping.cmd` 和 `Launch-Natural-Shaping.cmd`。

一键试修需要安装并登录 Codex。打开「自然美型 → 一键试修」，选一张 2400 万像素以内、96 MB 以内的 JPEG 或 PNG，可选填一句要求。点一次「生成预览」，先看首版光色和前后对照。适合的真人局部修复会在后台继续。「对照与导出」可打开上次试修。

## 整图高 P

在「自然美型 → 一键试修」切到「整图高 P」。选原片、草图和已确认方案 JSON，点「准备整图高 P」。方案格式和操作说明见[随包工作流](skills/photocraft-natural-shaping/references/workflows.md#整图高-p-与局部复核)。

将裁好的干净图和复制的提示词交给已授权的 Image。准备步骤只在本机裁图。生成后选回整图候选，可加同尺寸灰度蒙版，点「按保护区回贴并检查差异」。核对整图、五官与保护边缘，确认后点「另存成片」。

## 从 0.12.0 升级

退出旧版，备份数据目录，把新版解压到旧版旁边的独立目录，保留旧目录。首次启动仍需选择官方 ZIP，可复用原来的 0.23.1 文件。先用一份旧工程副本试开。需要回退时，退出新版，打开旧版，必要时还原备份。两版请勿同时写入同一工程。

默认数据目录是版本目录旁的 `natural-shaping-user-data`。如原来的数据放在别处，可用 `NATURAL_SHAPING_DATA_DIR` 指定既有目录。启动器会把软件管理的旧核心和 CLI 路径恢复为随包默认值，保留自选路径、项目和预设。

给 Codex 使用时可让它读取便捷包内的 `skills/photocraft-natural-shaping/SKILL.md`。已安装更新版自然美型 Skill 的用户可直接调用自然美型，由 Skill 探测已安装的便捷包。Image 回传可使用随包的核心命令。内置 Image 需要当前 Codex 会话可用并获得本图的编辑授权。

便捷包内主程序为第三方 PhotoCraft 补丁构建，主程序和自然美型核心目前未签名。官方 CLI 由已校验的原版 ZIP 提供。发行清单记录上游提交、自然美型源码提交和运行文件校验值。
