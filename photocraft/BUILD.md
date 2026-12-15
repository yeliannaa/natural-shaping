# 构建 PhotoCraft 自然美型便捷包

Windows 0.13.0 使用 PhotoCraft v0.23.1，上游提交固定为 `45066c48292e92229ada3459a83453439514c83d`。[本版集成源码](https://github.com/yeliannaa/natural-shaping/tree/33721a0a9e63a0ae945c95cdc08a0ca3c0a8c03d/photocraft)与[发行附件](https://github.com/yeliannaa/natural-shaping/releases/tag/desktop-v0.13.0-pc0.23.1)对应。补丁和上游校验值位于 [`integration/`](integration/)。如需重现旧版，可查看 [0.12.0 源码快照](https://github.com/yeliannaa/natural-shaping/tree/photocraft-build-source-v0.12.0)和[旧发行页](https://github.com/yeliannaa/natural-shaping/releases/tag/desktop-v0.12.0-pc0.23.1)。

## 单独验证开发版核心

在仓库的 `photocraft` 目录使用 Windows x64 和 Python 3.13。建议使用独立虚拟环境。在干净检出中运行以下命令即可检查解码器、执行 Python 测试、构建并验证独立核心。这个流程无需下载 PhotoCraft，也不会调用生成服务。

```powershell
python -m venv .build-venv
$py = (Resolve-Path -LiteralPath '.build-venv/Scripts/python.exe').Path
& $py -m pip install -r requirements-build.txt
& $py -B scripts/studio_preview.py raw-check
& $py -B -m unittest discover -s tests -v
.\scripts\build.ps1 -Python $py -CoreOnly
$core = (Resolve-Path -LiteralPath 'dist/natural-shaping-core/natural-shaping-core.exe').Path
& $py -B scripts/smoke_core.py --core $core
```

脚本会重新构建 `dist/natural-shaping-core`。若只想验证已有程序，运行 `& $py -B scripts/check_raw_core.py --core $core`。构建时先核对锁定依赖，再让独立程序从临时目录读取合成 DNG、单页 RGB16 TIFF 和不带透明通道的 RGB16 PNG，逐样本核对母版和工作副本。DNG 验证使用合成传感器数据，实际相机型号、压缩编码与色彩配置仍需用对应原片检查。

开发者可用 `& $py -B scripts/studio_preview.py raw 原片路径 新目录` 准备输入。保留原件、`master16.tif`、`working8.png` 和记录校验值的 `import.json`。协议调用者先查 `raw_capabilities` 返回的各格式可用性。轻量源码环境可按需安装 `pyproject.toml` 的 `raw-input` 扩展。

## 核心和工作台联调

准备 Rust 1.95.0、Clippy、Visual Studio C++ 工具链和 Windows SDK。下面的联调用临时合成图检查保护区像素、全图和局部切换、旧任务拒绝与按校验值另存。

```powershell
$ui = 'modules/natural-shaping-ui/Cargo.toml'
cargo clippy --locked --manifest-path $ui --all-targets -- -D warnings
cargo test --locked --manifest-path $ui
$env:NS_CHECK_CORE = $core
cargo test --locked --manifest-path $ui --lib frozen_candidate_highp_switch_protection_and_export -- --ignored
```

[桌面检查](../.github/workflows/photocraft.yml)在 Windows 上执行核心与界面测试。它不上传构建产物。完整宿主升级还需验证全新安装、旧工程恢复和导出。

## 构建完整宿主

检出本仓库时请保留 `.gitattributes`，以便 Git 按 LF 换行签出补丁。使用 Rust 1.95.0 和 Windows x64 MSVC 工具链。在上述环境中准备 Git 和官方 PhotoCraft ZIP，解压后将实际的 `photocraft-cli.exe` 路径传给脚本。

```powershell
git clone --branch v0.23.1 --depth 1 https://github.com/storytold/photocraft.git vendor/photocraft
.\scripts\build.ps1 -Python $py -Release -HostConfig integration/photocraft-v0.23.1.json `
  -PhotoCraftCli 'path/to/official/photocraft-cli.exe' `
  -LicenseDirectory 'path/to/official/portable-directory' `
  -Destination 'dist/PhotoCraft-Natural-Shaping-local'
```

中文界面和完整字体集合使用 `CRAFT_I18N_DIR` 与 `CRAFT_FONTS_DIR`。将它们指向上游教程所述的固定版本，参见 [PhotoCraft 的构建说明](https://github.com/storytold/photocraft/blob/v0.23.1/docs/development.md)及[上游发布工作流](https://github.com/storytold/photocraft/blob/v0.23.1/.github/workflows/release.yml)。本地构建的机器路径和产物哈希可能受工具链及配置影响。官方 ZIP 及其中的原版 CLI 由用户自行获取。

升级后可先运行补丁检查，核对源码接入点和锁文件，再构建和验收新便捷包。

```powershell
python scripts/prepare_upstream.py --config integration/photocraft-v0.23.1.json --check-release latest
```
