# 构建 PhotoCraft 自然美型便捷包

Windows x64，上游 v0.23.1 固定提交 `45066c48292e92229ada3459a83453439514c83d`。[补丁与校验值](integration/) · [0.13.1 对应源码](https://github.com/yeliannaa/natural-shaping/tree/2faaae38e103e914b0c31a5c88d944d2aefc72ae/photocraft) · [发行附件](https://github.com/yeliannaa/natural-shaping/releases/tag/desktop-v0.13.1-pc0.23.1) · [0.13.0 回退包](https://github.com/yeliannaa/natural-shaping/releases/tag/desktop-v0.13.0-pc0.23.1) · [0.12.0 快照](https://github.com/yeliannaa/natural-shaping/tree/photocraft-build-source-v0.12.0) · [旧发行页](https://github.com/yeliannaa/natural-shaping/releases/tag/desktop-v0.12.0-pc0.23.1)

## 单独验证开发版核心

进入 `photocraft`，用 Python 3.13 从干净检出执行。以下步骤重建 `dist/natural-shaping-core`，无需 PhotoCraft 或模型服务。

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

已有核心只需 `& $py -B scripts/check_raw_core.py --core $core`。合成 DNG、单页 RGB16 TIFF 和无透明 RGB16 PNG 逐样本核对，具体相机编码另试。

先查 `raw_capabilities`。用 `& $py -B scripts/studio_preview.py raw 原片路径 新目录` 导入，保留原件、`master16.tif`、`working8.png` 和 `import.json`。轻量环境可装 `raw-input` 扩展。

## 核心和工作台联调

Rust 1.95.0、Clippy、MSVC 和 Windows SDK。以下测试包括保护区、切换、拒绝过期任务与按校验值另存。

```powershell
$ui = 'modules/natural-shaping-ui/Cargo.toml'
cargo clippy --locked --manifest-path $ui --all-targets -- -D warnings
cargo test --locked --manifest-path $ui
$env:NS_CHECK_CORE = $core
cargo test --locked --manifest-path $ui --lib frozen_candidate_highp_switch_protection_and_export -- --ignored
```

[Windows CI](../.github/workflows/photocraft.yml)不上传产物。完整升级另验首次启动、旧工程副本和导出。

## 构建完整宿主

保留 `.gitattributes` 以 LF 签出补丁。准备 Git、官方 ZIP 及解压后的 CLI 和许可目录。按[上游构建说明](https://github.com/storytold/photocraft/blob/v0.23.1/docs/development.md)与[发布工作流](https://github.com/storytold/photocraft/blob/v0.23.1/.github/workflows/release.yml)设置 `CRAFT_I18N_DIR`、`CRAFT_FONTS_DIR`。

```powershell
git clone --branch v0.23.1 --depth 1 https://github.com/storytold/photocraft.git vendor/photocraft
.\scripts\build.ps1 -Python $py -Release -HostConfig integration/photocraft-v0.23.1.json `
  -PhotoCraftCli 'path/to/official/photocraft-cli.exe' `
  -LicenseDirectory 'path/to/official/portable-directory' `
  -Destination 'dist/PhotoCraft-Natural-Shaping-local'
```

升级上游时先查补丁接入点和锁文件。

```powershell
python scripts/prepare_upstream.py --config integration/photocraft-v0.23.1.json --check-release latest
```
