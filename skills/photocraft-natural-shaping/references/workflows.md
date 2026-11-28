# 从任务到导出

脚本在受信任的安装中核对版本、三个运行文件和核心协议，再给出实际支持的操作。随包的 `natural-shaping-build.json` 记录该便捷包适配的 PhotoCraft 版本。输出 `ready` 表示可用。

## 本机核心和选图

使用探测返回的绝对 `core` 路径执行 `natural-shaping-core.exe request`。每次从 stdin 传一份 UTF-8 JSON，从 stdout 读取一份 JSON。使用进程参数或临时 UTF-8 文件传递中文路径。核对 `ok` 后再用返回的 `result`，出现配置或输入错误时保留原工作文件。

| 工作 | 核心操作及输入 |
| --- | --- |
| 扩图与局部补全 | `edge_workflow_prepare` 传 `source, job, preset`，新 `job` 的父目录须已存在。已有任务用 `edge_workflow_read` 传 `job`。 |
| 扩图预览和采用 | `edge_workflow_render` 传 `job, candidate, destination`。预设需要检查局部时可加 `preview_only:true`，目标为该任务下的新 `review-*.png`。也可传同任务生成的 `detail_candidate`。采用预览用 `edge_workflow_accept_preview` 传 `job, preview, destination`。 |
| 预设修图 | `photo_workflow_prepare` 传 `source, source_sha256, job, library_root, subject_kind, plan`。已有任务用 `photo_workflow_read` 传 `job`。需要确定方案或编辑区域时，使用对应工作台。 |
| 预设预览和采用 | `photo_workflow_render` 传 `job, export_id, candidate` 等。真人走模型修复时先用 `preview_only:true`。采用用 `photo_workflow_accept_preview` 传 `job, preview_id, preview_sha256`。手办可用已确认的构图和光色预设直接导出。 |

生成预览后核对全图、保护区和接缝。输出里的 `comparisons` 是可点击的全图与局部对照。采用前核对路径、当前任务及预览标识。

## Codex Image 交接

工作台产生的请求文件可用随包核心读取。实际生成 PNG 后再次调用同一命令交回。

```text
natural-shaping-core.exe image-handoff <request.json>
natural-shaping-core.exe image-handoff <request.json> <generated.png>
```

第一个命令返回已校验的 `guide`、`prompt` 和 `result`。把 `guide` 作为实际图片输入，按该 `prompt` 在当前会话中请求内置 Image。第二个命令按任务归档返回图，便捷包工作台会接收它。核心输出和本机交接分别验收，生成工具的可用性由当前会话决定。
