# 局部回贴与漏边检查

先定稳定母版，用同图、同取景、清晰度相当的素材。透视、结构或遮挡错位先解决。保存精确蒙版，进入「自动对齐与局部融合」。同材质默认匹配光色，需要红袖覆盖误画肤色等真实替换才开「保留素材颜色」。

## 先看选区

1. 原尺寸标出要修的线、端点和必须空出的指缝。橙色保护手、道具等不可动部位。黄色验收标记和蓝色修改区分开。真实遮挡处断开分段。
2. 多边形可用「检查多边形漏边」。粉线是疑似漏条，放大核同材质再加入。矩形、笔触、细窄区或曲线无提示时仍须查两端。
3. 空白修改草稿可保留保护区，用「由标记生成选区草稿」起笔。已有笔画不会被替换。弱纹理保留原路径，转角和分岔可加点。检查覆盖再保存，快照只读。
4. 保存后可「预查选区遗漏（无需候选）」。换母版、选区或标记必须重查。标记只在本次会话有效，换母版或新建空草稿会清除。

## 选处理方式

关「保留素材颜色」，展开「按问题选处理方式」。按钮只改方式、强度、羽化、细节框和取样偏移，保留选区与候选对齐。下列像素为约 1.5 MP 母版的试算起点。

| 界面与 `repair_kind` | 适用条件与起点 | 重点检查 |
| --- | --- | --- |
| 去散发 `strand` | 平滑底孤丝或确认新增的小点，1 px、100% | 窄选，避开交叉点、痣与妆线 |
| 淡化交叉亮丝 `fine_light` | 形态学开运算估底。发丝 1 px、100%，金线碎亮 1 px、50% | 两端、断点、灰团和转角光泽 |
| 柔化白线 `soft_print` | 稍展宽浅印线。与上一项均需四周 4 px 不透明余量 | 邻线粘连，无法补缺字 |
| 同图取样 `sample` | `sample_offset: [4,-22]` 取母版右 4 上 22。只用单位变换 | 纹理方向与光向。透明或越界拒绝 |
| 合并反光 `gloss` | 同位素材修双高光，保留吻合颗粒 | 主光带与皱褶 |
| 保纹理调光 `relight` | 借缓变明暗，每通道最多 44 级。2 px、100% | 亮带宽度、两端、网孔和皮纹 |
| 线纹与字样 `pattern` | 真实素材恢复线条，有限增强 | 字序、线宽、内角和接缝 |
| 仅匹配颜色 `chroma` | 取 Lab 色度，保留母版明度。皮革 2 px、50% | 色域压缩、亮端偏色和暗部漏色 |

前四项省略 donor，传 `candidate_id:null`，只有 `sample` 传非零整数偏移。其余用同任务候选。专用方式不能与 `detail_mode`、`repair_cores` 或手动 `tone` 混用。

### 薄纱、织物与署名

- `sheer` 只提亮，羽化 5、强度 100%。照片像素仍须不透明。织纹吻合且参考更亮时局部按比例提亮，保留色差，每通道最多 44 级。否则只借大范围受光。查纱下底色和亮带两端。
- `fabric_light` 试验起点同上。两半细纹都吻合、峰唯一且不触边才自动移动采样，半径上限 24 px。手动位移或缩放关闭自动偏移。查 `parameters.local.components` 内 `sample_offset`、`alignment`、`registered_lift`。织纹不合时只传大范围光，保留高光余量。
- `lettering` 仅恢复同图原署名或标识。按原位取色，禁自动平移和调色。外留 1 px，羽化 1、100%。暗字也要逐笔查。试算可加 `lettering_rect:[x,y,width,height]` 限同一已测连通区内、强度 100%。缺省内收 1 px，细区可能无字心。框外另看。
- `two_tone` 默认关。试验性地按对齐候选轮廓取母版深底浅纹色。每块至少 60 像素，两边须可分前景与底色。查内角、细线、镂空与邻纹。禁用于像素保真的署名。

### 只修一小笔

启用「保护母版纹理与反光」即 `detail_mode:true`，省略 `tone`。不填小框时比较三个尺度的纹理强度与方向，保留母版中更清楚的部分。原错误也可能留下。

`repair_cores:[[100,80,6,5]]` 为母版左、上、宽、高。只圈已确认缺陷，周围尽量留 10 px 同材质。核心取校正素材，约 4 px 后回到母版。每区外框最多 100 万像素，最多 128 框，单边 1–256 px，避开透明、保护与选区外部。采样不足拆框。`adaptive.components[].detail` 给频段权重、反光抑制和像素数。

## 读懂试算

点「试算局部（不建版本）」。左看母版、右看试算。换底图、选区或参数后重算。`quality_patch_probe` 与 `patch_preview` 都传 `adaptive:true` 和该任务已保存的 `mask_id`。试算不建版本或验收报告，生成版本会重新合成。整图和 100% 验收后再采用。

`screening.status` 为 `incomplete` 时分块看，`inspect` 时读 `screening.codes` 与 `areas[].metrics`，`no_flag` 仍需目视。`review_required` 始终为真。上限 1600 万像素母版，原尺寸 RGBA 预览最多 224×224。`all_in_crop:false` 须另看遗漏区。单区外框超过 60 万像素或超过 32 区时分块复查。

| 提示 | 复看位置 |
| --- | --- |
| `texture_shift`、`flat_detail` | 同位纹理被换或变平。沿亮带核网孔。 |
| `chroma_spike`、`tint_reversal` | 亮端和暗部间的突兀色斑 |
| `highlight_drop`、`missing_light` | 金线中段暗结或大块亮带缺口 |
| `uncertain_reflection` | 纹理相关峰低于 0.48。核反光长度和位置。手动对齐或原位强匹配不触发。 |
| `low_recovery` | 织纹吻合，起始平均亮度绝对误差至少 3，降幅低于 25% × 不透明度 |
| `ink_fade`、`edge_residual` | 笔画覆盖，或强度 100% 时连续羽化边缘恢复不足 |

通用和细节模式可选试算专用 `review_goal`。`clean` 查残点，`soften` 查硬边和晕色，`light` 查提亮与原纹，`detail` 查纹样，指定小框时只算核心。与 `repair_kind` 互斥。多问题分开试算。切换目标使旧结果失效。`review_goal`、`lettering_rect`、验收轨迹不传合成接口。

## 选区与画幅接口

- `plan_preview(inspect_margins:true)` 只查草稿。多边形边长至少 120 px、面积至少 10000 px²、短边至少 64 px，沿法线拟合。最多查 128 条边，返回 8 条 `margin_hints`，跳过保护冲突。
- `review_tracks` 用母版整数坐标，例 `[{"kind":"points","points":[[27,36],[54,90]]},{"kind":"band","points":[[7,25],[10,56]]}]`。`loop` 另连首尾。最多 24 组，每组 256 顶点，共 16384 采样点。
- `quality_selection_draft` 传 `project,expected_version,review_tracks,radius`。另可传 `protect_regions,protect_strokes`。保留同版硬保护和已有保护区，追加 `add_strokes` 后走 `region_mask`。半径 1–96 px，法线两侧各搜至多 6 px。唯一点、半径 ≤8、不碰保护区时 `route=quick` 可省单独预查。
- `quality_coverage_check` 传 `project,expected_version,job_id,mask_id,review_tracks`。试算传同轨迹查实际生效范围，见 `structure.tracks` 和 `screening`。只验已标路径，不自动扩区。
- 只在同位底片严格对齐且需恢复原色时用 `registered_review:true`。标记正常、预览包含选区、参考全覆盖且不透明、整个预览 RGBA 逐字节相同，才把 `weak` 和 `weave_changed` 移到 `resolved_by_exact_reference`。其他报警保留。
- `quality_frame_check` 传同取景 `source,candidate`。`check_geometry:false` 只查尺寸。`ratio_error` 看画布。`geometry.content.xy_scale` 为两轴倍率，`x_vs_y` 接近 1 提示等比。`margins_ltrb_px` 给左上右下边中点余量，负数可能缺边。`inliers` 与 `median_residual_px` 看拟合。匹配集中、共线、过少或镜像时回原图核对。勿直接当裁框或变换。

## 合成诊断与上限

`adaptive:true` 才启用。按连通区匹配高频，只移素材采样点，半径 3–10 px。峰触边、纹理弱、峰不可靠、透明缺口或手动变换时不自动移。`sample_offset` 正值向右或下取样。

省 `tone` 时大亮差先补曝光最多 96 级，逐通道残差限 32。手动 `tone` 取消额外补偿，`{"enabled":false}` 保留素材颜色。宽羽化会削弱窄区中心。

`diagnostics.adaptive.components` 查偏移、原因、光色。`composited_seam` 只量蒙版内缘差。`diagnostics.effect.regions` 记变动像素、最大通道差超过 10 的数量和 P95。零变化、P95 ≤3 且无差值超过 10、超量程均需复核。

一般单区外框上限 400 万像素，最多 512 区。蒙版总框、外框面积和、漏边检查与起草画布各限 2400 万像素。

## 本地单进程预览

在 `photocraft` 目录用项目 Python、NumPy 和 OpenCV。每次指定新目录。只做本地预览。

```powershell
python -B -X utf8 scripts/local_patch_preview.py plan.json trial-01
```

计划文件按 UTF-8 存储。文件相对计划所在目录解析，填入实际文件的 SHA-256，坐标单位为母版像素。只传已确认要改动的区域。示例中的矩形是左、上、宽、高。

```json
{
  "master": {"file":"first.png","sha256":"填入首版哈希"},
  "donor": {"file":"publisher.jpg","sha256":"填入同图素材哈希"},
  "target": "恢复原书页浅墨，保留桌沿",
  "regions": [
    {"mode":"target","shape":"polygon","points":[[0,0],[215,0],[160,390],[0,390]]},
    {"mode":"protect","shape":"rect","rect":[128,310,60,70]}
  ],
  "feather": 8,
  "keep_color": false,
  "style": "highp"
}
```

`review_draft`（退出 2）时看 `draft.png`、`result.json`，计划顶层加 `review`，填本次 `draft_sha256` 和 `include`。只选 `suggestions` 中完整、不重复的区域，空数组跳过全部。换目录重跑。成功返回 `preview`，保留 `preview.png`、`result.json` 与 `job/`。目录含原素材，按原片权限管理。
