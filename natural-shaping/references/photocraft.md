# PhotoCraft 版本与操作探测

Windows 上运行 [Find-PhotoCraft.ps1](../scripts/Find-PhotoCraft.ps1)，用 `-RequiredOperation` 指定所需操作。可传 `-Bundle` 选便捷包，或用 `-PhotoCraftPath`、`-PhotoCraftVersion` 指定宿主。脚本只查已登记文件和核心能力。

| 返回状态 | 下一步 |
| --- | --- |
| `ready` | 先读返回的 `skill`。文件任务走 `core` 绝对路径，未保存画布和交互走 `launcher`。会话调用 Image，生成的 PNG 交回匹配核心。 |
| `choose-host` | 指定版本或路径重查。 |
| 未安装、不兼容或缺操作 | 说明缺口，按用户限定与[已有授权](cos-retouch-engines.md#后端选择与缺少工具时的执行)选可用路线。 |

## 一键试修

仅在明确授权当前照片使用 Codex 后执行。界面选「快速修图 → 一键试修」，选图后点「生成预览」。Codex 分析缩略图，本地渲染首版。局部候选通过对位检查后才提供另一版。

代理先探测 `-RequiredOperation one_click_preview`。给核心 `request` 传 `op=one_click_preview`、原片绝对路径 `source`、新任务绝对路径 `job`、可选 `instruction` 和 `authorize_ai=true`。展示返回的全图与局部对照，用户选定再另存。
