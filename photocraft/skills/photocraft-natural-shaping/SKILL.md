---
name: photocraft-natural-shaping
description: Use the Natural Shaping add-on in PhotoCraft for retouching, outpainting, protected compositing, reusable presets and export. Detect the compatible installed PhotoCraft bundle, query its actual operations, and use its headless core or native workbench as appropriate.
---

# PhotoCraft 自然美型

用户选定草图和整图高 P 时，先探测 `highp_prepare`、`highp_preview` 和 `highp_export`。三项齐全再按[整图高 P 与局部复核](references/workflows.md#整图高-p-与局部复核)交接。若当前核心缺少这些命令，保留用户选定的真实裁框、强度和工具要求，明确指出版本差异。不要静默改用一键试修或替换安装版。

用户明确选择「一键试修」并为本照片启动预览时，按 [一键试修](references/one-click-preview.md) 的范围使用 `one_click_preview`。生成候选后展示全图和局部对照。另存由用户在预览后决定。

在已确认的修图范围内，优先用匹配的 PhotoCraft 便捷包处理固定步骤。用户指定的后端、修图范围和确认要求优先。方案确认前只做只读诊断和草图。

1. 运行 [版本探测脚本](scripts/Find-PhotoCraft.ps1)。已明确指定便捷包时传 `-Bundle`。用户要求当前 PhotoCraft 时可传 `-PhotoCraftPath` 或 `-PhotoCraftVersion`。用 `-RequiredOperation` 核对本轮需要的命令。
2. `ready` 时沿返回的 `core`、`cli`、`launcher` 和 `operations` 执行。[核心参数和 Image 回传](references/workflows.md)列出扩图、预设和确认导出的流程。文件任务优先走核心。读取未保存的画布、用鼠标画区或原生交互时用对应工作台。
3. `choose-host` 时用当前任务中明确的版本或程序路径再次探测。无匹配包或缺命令时，沿用户已允许的修图工具完成适用部分。用户指定 PhotoCraft 时保留这个选择并如实报告限制。已适配版本由包清单和实际探测决定。
4. 内置 Image 由当前会话工具按已批准的目标调用。用包内核心读取请求并提交生成的 PNG。在全图和实际修改区复核结果，确认后才导出。报告真实落盘文件和对照。
