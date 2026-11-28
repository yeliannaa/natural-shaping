# 构建 PhotoCraft 自然美型便捷包

本次发行的 PhotoCraft 源码固定在 `45066c48292e92229ada3459a83453439514c83d`。独立核心和界面代码见 [源码快照](https://github.com/yeliannaa/natural-shaping/tree/photocraft-build-source-v0.12.0)。构建后的 Windows ZIP 可从[发行页](https://github.com/yeliannaa/natural-shaping/releases/tag/desktop-v0.12.0-pc0.23.1)获取。源代码补丁和版本校验值位于 [`integration/`](integration/)。

准备 Windows x64、Visual Studio C++ 工具链及 Windows SDK、Rust 1.95、Python 3.13 和 Git。在仓库的 `photocraft` 目录填写以下步骤。下载并解压官方 PhotoCraft ZIP，把实际的 `photocraft-cli.exe` 路径传给脚本。

```powershell
python -m pip install -r requirements-build.txt
git clone --branch v0.23.1 --depth 1 https://github.com/storytold/photocraft.git vendor/photocraft
.\scripts\build.ps1 -Python python -HostConfig integration/photocraft-v0.23.1.json `
  -PhotoCraftCli 'path/to/official/photocraft-cli.exe' `
  -LicenseDirectory 'path/to/official/portable-directory' `
  -Destination 'dist/PhotoCraft-Natural-Shaping-local'
```

中文界面和完整字体集合使用 `CRAFT_I18N_DIR` 与 `CRAFT_FONTS_DIR`。将它们指向上游教程所述的固定版本，参见 [PhotoCraft 的构建说明](https://github.com/storytold/photocraft/blob/v0.23.1/docs/development.md)及[上游发布工作流](https://github.com/storytold/photocraft/blob/v0.23.1/.github/workflows/release.yml)。本地构建的机器路径和产物哈希可能受工具链及配置影响。官方 ZIP 及其中的原版 CLI 由用户自行获取。

升级后可先运行补丁检查，核对源码接入点和锁文件，再构建和验收新便捷包。

```powershell
python scripts/prepare_upstream.py --config integration/photocraft-v0.23.1.json --check-release latest
```
