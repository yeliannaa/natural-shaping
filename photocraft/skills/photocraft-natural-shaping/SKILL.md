---
name: photocraft-natural-shaping
description: Use the PhotoCraft Natural Shaping workbench for one-click previews, confirmed High-P edits, outpainting, protected compositing, presets and verified export.
---

# PhotoCraft 自然美型

先核本图授权与指定工具。方案确认前只诊断、画草图。明确为当前照片启动[一键试修](references/one-click-preview.md)才用 `one_click_preview`，看全图和局部后由用户决定另存。

1. 运行[探测脚本](scripts/Find-PhotoCraft.ps1)，用 `-RequiredOperation` 查所需操作。可传 `-Bundle`、`-PhotoCraftPath` 或 `-PhotoCraftVersion`。
2. `choose-host` 时按指定版本或路径重查。`ready` 时使用返回的 `core`、`cli`、`launcher` 和 `operations`。文件任务走[核心](references/workflows.md)，未保存画布和鼠标画区走工作台。
3. 已选[整图高 P](references/workflows.md#整图高-p-与局部复核)须支持 `highp_prepare`、`highp_preview`、`highp_export`。缺操作就说明差异，保留裁框和力度，仅用获准替代。勿擅换试修或替换安装版。
4. 用当前会话获授权的 Image 生成，交回实际 PNG。复核整图、改动与保护区，获确认后导出，报告路径与对照。
