# 首次使用与工具选择

把完整的 `natural-shaping` 文件夹放进应用支持的技能目录，确认能读到 `SKILL.md`。只检查本轮要用的工具。包内有脚本、示例和部分取证资料。软件、连接、凭证、虚拟环境及模型另备。

## 路径与参数

- `SkillRoot` 是含 `SKILL.md` 的目录。Markdown 按所在文件解析。`JobRoot` 是已授权的现有任务目录。原片只读，照片、PSD、预览、日志和模型缓存放技能包外，产物另起名。
- PowerShell 示例存到任务目录的 `.ps1`。按参数块传入两根目录，相对参数按调用位置解析。中文和空格路径用参数、`Join-Path` 和 `-LiteralPath`，勿拼成命令。
- Photoshop 函数接收唯一的已开文档名和实际绝对路径。输出根精确匹配 `allowlistedOutputDirs`，外部网格按[接口](ps-runtime.md)设置 `allowlistedInputDirs`。仍需宿主读写权限。
- [私人库](personal-data.md)可选，用 `~/.codex/natural-shaping.local.json` 或 `--store`。换电脑改私有 `store-config.json` 的媒体根映射即可。

## 能力与依赖

| 需求 | 最小准备 |
| --- | --- |
| 审图、草图与对照 | 能读图和展示。无交互时按[交付要求](../SKILL.md)给等尺度静态图。 |
| Windows 文件处理 | [查 PhotoCraft](photocraft.md) 的实际操作列表。 |
| 生成或局部合成 | 使用当前获授权的 Image 或已接入的 Qwen。无 PS 可用栅格编辑，分层母稿另核。缺工具按[选路](cos-retouch-engines.md#后端选择与缺少工具时的执行)继续。 |
| 原生 PS | Photoshop 与可执行 ES3/JSX 的连接。RetouchRuntime 1.0.7 液化在 21.2.9 [验证](../assets/evidence/native-liquify-validation.json)过 `faceWidth` 和内嵌 v4 `LqMe`。源层要求查[生产参考](production-retouch.md#native-geometry-and-optional-body-reference)。 |
| 蒙版、定位、网格 | [蒙版](mask-tools.md)需独立 CPU 推理环境。[身体参考](../scripts/build_body_reference.py)用 MediaPipe 与本地 `--model-path`。见[人工复核](shape-and-pose.md#可选身体参考只辅助定位)和[记录](../assets/evidence/body-reference-validation.json)。[制作网格](../scripts/build_liquify_mesh.py)只需 Python 标准库。 |
| PNG | [核验](native-file-checks.md)需 PowerShell 与 .NET 编译能力。[无损压缩](../scripts/recompress_png.py)需 Python 3.11+ 标准库。 |

## 首次验证

内置编辑核输入能力和实际候选。新 PS 环境或换脚本后，在可撤回小样验证本次入口、原图保护、尺寸、位深、色彩和输出。环境探测可缓存，实图仍过[三道验收](quality-review.md#三道采用与交付门槛)。超时先查任务、manifest、图层和产物。回滚失败保留日志、停止写入。

在任意目录执行 `python "<技能目录>/scripts/validate_portable.py"`，只读检查清单、SHA-256 和本地引用。当前字节以[包清单](../package-manifest.json)为准。证据记录按其路径说明读取。`origin-not-bundled:` 与 `origin:unbundled/` 指未随包提供的来源。历史哈希、命令和坐标只供复查。
