# 用 PhotoCraft CLI 导出分层 PSD

[适配器](photocraft.py)每次启动独立 `photocraft-cli serve`，只读写隔离的暂存目录。原件与已打开桌面文档保持原状。

## Python 接口

```python
from adapters.photocraft import export_layered

result = export_layered(
    cli=configured_cli_path,
    base_png=version_base_path,
    patch_png=full_canvas_rgba_patch_path,  # 可省略，省略时仅导出母版
    output_dir=new_version_bundle_dir,     # 必须尚不存在
    patch_name="袖口修补",
    timeout=60,                            # 每条 RPC 的最长秒数
    cancel_event=None,                     # 可传 threading.Event
)
```

母版用不透明 8 位 RGB/RGBA PNG。可选补丁是同画布 RGBA8，alpha 含有效蒙版。两者 100% 居中逐像素对应，ICC 相同。16 位、调色板、半透明母版或错位尺寸会被拒绝。需转换时先在核心完成。

```text
<new_version_bundle_dir>/
├ result.psd       # 稳定母版 + 可选局部修复智能对象
├ result.png       # 实际全分辨率渲染
└ adapter.json     # 输入/EXE/输出 hash、图层树、尺寸、像素检查
```

返回 `output_dir`、`psd_path`、`png_path` 和 `adapter.json` 字段。项目交付另用下列入口。

```python
from adapters.photocraft import export_project

result = export_project(
    project, version_id, new_delivery_directory, configured_cli_path,
    require_accepted=True,
)
```

传 `Project` 实例或目录。通过 `version_snapshot` 核确切版本，发布前复查完整性和认可。期间被撤回则停止。另写 `manifest.json` 记 ID、哈希、审核和风险。`require_accepted=False` 导出技术候选并标 `candidate`。训练权限另计。

## JSON 子进程入口

从 `photocraft` 执行 `python -m adapters.photocraft --request request.json`。UTF-8 请求也支持 `operation=export_project` 与同名参数。stdout 一份 JSON，成功返回 0，失败返回 1 和 `ok=false`、`error`、`type`。

```json
{
  "operation": "export_layered",
  "cli": "<configured photocraft-cli executable>",
  "base_png": "<normalized master PNG>",
  "patch_png": "<same-canvas effective RGBA patch>",
  "output_dir": "<new output bundle directory>",
  "patch_name": "局部修复",
  "timeout": 60
}
```

## 验收与失败恢复

使用 `doc.save` 全尺寸输出。`doc.render` 预览限 2048 像素。新文档重开 PSD 后检查以下项目。

- 图层树、画布、8 位深度和母版 ICC 字节相符。
- 与标准 alpha 合成比较、重开与首次渲染比较，RGBA8 最大误差各不超过 1。补丁 alpha 为 0 处与母版严格零差。

通过后清临时源和日志，将同父目录的暂存区改名发布。失败不重发编辑，超时或取消只终止自建 CLI 并清暂存。异常断电可能遗留 `.natural-shaping-export-*`，不得当成交付。

```text
python -m unittest discover -s tests -p test_photocraft_adapter.py -v
```

设 `PHOTOCRAFT_CLI` 为实际 EXE 后加跑真实引擎测试。2026-10-22 在 0.11.1 上 13/13 通过，含 2113 像素长边、中文智能对象、PSD 重开、ICC、撤回和失败清理。升级时重跑。
