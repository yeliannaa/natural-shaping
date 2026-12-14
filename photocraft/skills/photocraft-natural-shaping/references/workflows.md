# 从任务到导出

脚本在受信任的安装中核对版本、三个运行文件和核心协议，再给出实际支持的操作。随包的 `natural-shaping-build.json` 记录该便捷包适配的 PhotoCraft 版本。输出 `ready` 表示可用。

## 本机核心和选图

使用探测返回的绝对 `core` 路径执行 `natural-shaping-core.exe request`。每次从 stdin 传一份 UTF-8 JSON，从 stdout 读取一份 JSON。使用进程参数或临时 UTF-8 文件传递中文路径。核对 `ok` 后再用返回的 `result`，出现配置或输入错误时保留原工作文件。

需要 RAW 或 16 位导入时，先看 `capabilities` 的 `raw_input_probe`，再调用 `raw_capabilities` 读取 `formats.camera_raw`、`formats.tiff16`、`formats.png16`。只在相应项为真时调用 `raw_prepare`，传 `source`、新目录 `job` 和可选的 `source_sha256`。核对 `verified` 后保留原文件与 `master16.tif`，将 `working8.png` 用于后续修图。缺少操作或解码器时报告限制。某一格式可用仍需核对具体文件的解码结果。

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

## 整图高 P 与局部复核

本节仅适用于已探测到对应命令的核心。先看实际画面，按构图、人体比例与姿态、脸部妆造和表情、光影色调、场景叙事逐项判断，明确哪些变化在缩略图应当可见。草图标出取景、变化位置和需要锁定的位置。用户选定方案后再准备生成输入。

1. 调用 `highp_prepare`，传绝对路径 `source`、`sketch`、新目录 `job` 和 `plan` 对象。后者包含 `style="highp"`、`version`、`choice`、`confirmation`、`design`、`source_sha256`、`sketch_sha256`、`crop_xyxy`、`review_xyxy`、`protect_xyxy`。确认文字须有会话依据。框使用转正后原片像素，右、下边界不包含在内。保护框为框数组。不要把文字保留要求当作像素锁定。
2. 用已获授权的生成工具处理返回的 `input` 和 `prompt`，保留 `job` 和 `plan_digest`。单图入口只传选定裁幅的干净主图。若入口支持多图，且主图中的眼睑、嘴角等本人特征难辨，可另附同一张原照的原生分辨率局部，只用来核对五官与神态。明确第一张决定构图、姿态、光线和遮挡，不用其他照片、生成脸或带标线的草图作精修输入。
3. `highp_preview` 接收 `prepared`、`plan_digest`、`candidate`、新目录 `job`，可附同裁幅输入尺寸的灰度 `mask` 和向内羽化像素 `feather`。黑色还原原片，白色允许采用，硬保护优先。比例不一致要重新核对取景。同一比例仍须叠图检查对位。检查 `final.outside.changed`、`comparisons` 和 `comparison_errors`，看整图吸引力、眼神、唇角、发丝、手部接触关系及背景直线。
4. 用户确认后用 `highp_export` 传复核目录 `job`、预览的 `expected_sha256` 和新 PNG 路径 `destination`。对照页和预览不代表用户已采用。

同组照片可用 `series_match` 传 `reference_before` 和 `reference_after`，只取七项光色起点。本图的取景、蒙版和几何控制点单独确认。检测框只作定位提示，侧身、假发遮挡和手持物需人工核对。表情联动同时看眼睑、面颊、唇缝，并在原尺寸检查局部伸缩警告。
