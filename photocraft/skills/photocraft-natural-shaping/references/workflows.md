# 从任务到导出

用探测返回的绝对路径运行 `natural-shaping-core.exe request`。stdin、stdout 各一份 UTF-8 JSON。先查 `ok`，再读 `result`。传绝对路径，新任务目录的父目录须存在。先查 `capabilities`，版本见 `natural-shaping-build.json`。

## 整图高 P 与局部复核

按构图、姿态、神态、光色和场景标出变化及保护区。选定草图后执行三步。

**1. 准备**　`highp_prepare` 传 `source`、`sketch`、新 `job` 和 `plan`（对象或 JSON 文件路径）。以下是 160×110 测试画布的方案样式。真实任务须替换全部示例值，尤其实际确认消息和两份小写 SHA-256。坐标在转正后的原片上，右下不含。复核框与最多 64 个保护框均在裁框内。

```json
{
  "style": "highp",
  "version": "V2",
  "choice": "B",
  "confirmation": "<用户选定本图草图的消息>",
  "design": "<整图可见的改变与保留点>",
  "source_sha256": "<原片的64位小写摘要>",
  "sketch_sha256": "<草图的64位小写摘要>",
  "crop_xyxy": [30, 5, 150, 105],
  "review_xyxy": [45, 25, 120, 93],
  "protect_xyxy": [[30, 5, 50, 25]]
}
```

保存返回的 `job` 和 `plan_digest`。将 `input` 干净裁片与 `prompt` 交给获授权工具。多图入口确有需要时只加同图原生脸部裁片核神态。第一张定取景、姿态、光线和遮挡。带字草图不作底图。

**2. 复核**　`highp_preview` 传上步任务路径 `prepared`、`plan_digest`、`candidate` 和新 `job`。可附与输入裁片同尺寸的灰度 `mask`、内向羽化 `feather`。黑留原片，白用候选，硬保护优先。查 `final.outside.changed`、`comparisons` 和 `comparison_errors`。同宽高比也要叠看眼唇、握点、发丝和背景线。

**3. 另存**　用户确认后 `highp_export` 传复核目录 `job`、预览 `expected_sha256` 和新 PNG `destination`。预览不等于采用。

## 其他核心操作

| 任务 | 调用与输入 |
| --- | --- |
| 高位深 | 查 `raw_input_probe`、`raw_capabilities` 的 `formats.camera_raw`、`formats.tiff16`、`formats.png16`。相应项为真再 `raw_prepare(source, job, source_sha256?)`。核 `verified`，留原件、`master16.tif`，后续用 `working8.png`。 |
| 扩图 | `edge_workflow_prepare(source, job, preset)`、`edge_workflow_read(job)`、`edge_workflow_render(job, candidate, destination)`。局部复核可加 `preview_only:true` 和同任务 `detail_candidate`，预览写入任务下新 `review-*.png`。用 `edge_workflow_accept_preview(job, preview, destination)` 采用。 |
| 预设 | `photo_workflow_prepare(source, source_sha256, job, library_root, subject_kind, plan)`、`photo_workflow_read(job)`、`photo_workflow_render(job, export_id, candidate, …)`。真人模型修复先用 `preview_only:true`，再 `photo_workflow_accept_preview(job, preview_id, preview_sha256)`。手办可按已确认的构图和光色预设导出。 |
| 同组 | `series_match(reference_before, reference_after)` 只借七项光色起点。逐图定取景、遮挡、蒙版和几何点。核眼睑、面颊、唇缝与原尺寸伸缩警告。 |

表中括号列出 JSON 字段，实际以 `op` 指定操作。

## Codex Image 交接

扩图或预设任务先运行第一条，读取校验后的 `guide`、`prompt` 和 `result`。把 `guide` 作图像输入，使用该提示词。取得实际 PNG 后用第二条送回原任务。

```text
natural-shaping-core.exe image-handoff <request.json>
natural-shaping-core.exe image-handoff <request.json> <generated.png>
```
