# 原片构图草稿导出与检查

2026-10-04。按[裁框](crop-independent-review.md)在 Photoshop 2020（21.2.9）副本上输出 2 张原幅缩图和 4 张裁切 JPEG。仅裁切、缩图和转 sRGB/8bit。

## 输出与最终裁剪坐标

坐标为原文件像素 `[左, 上, 右, 下]`，右下不包含。四个候选经实际预览检查后保留独立评审坐标，没有继续收紧。

| 图片/方案 | 原像素矩形 | 实际预览尺寸 | 大小 |
|---|---|---:|---:|
| 知更鸟原幅 | `[0,0,4080,3072]` | 1600×1205 | 424,674 B |
| 知更鸟 A：动作竖幅 | `[820,0,3276,3070]` | 1280×1600 | 528,278 B |
| 知更鸟 B：表情手势方幅 | `[800,0,3400,2600]` | 1600×1600 | 596,298 B |
| 蕾姆原幅 | `[0,0,3072,4080]` | 1205×1600 | 439,693 B |
| 蕾姆 A：保可见鞋 | `[760,0,2800,4080]` | 800×1600 | 320,247 B |
| 蕾姆 B：无鞋中景 | `[600,0,2840,2800]` | 1280×1600 | 451,743 B |

六个 Photoshop 导出文件在 `origin:unbundled/codex-history/2026-10-02/new-chat/work/cos-composition-research-20261004/targeted-validation-20261004/previews`。另用 Pillow 将已经导出的预览与说明排成两张 2560×1460 横向对照图；拼版不改源照片和 PSD。每列保持自身比例，采用相同容纳区，横幅留有较多空白；没有拉伸成相同长宽比。两张对照图分别为 884,524 B 和 891,956 B。

## 实际可见检查

已打开六张最终输出中的四张裁剪预览，以及两张横向拼版；另在制作前打开了两张真实原 JPEG。检查是构图与裁剪边界用途，未将缩小预览称作原照片 100% 细节验收。

- 知更鸟 A：双手、两翼、主要袖形和星扣/珠链仍可读；右侧紫袖靠近画边，左侧飘散发丝与下方发尾本来部分延续到画外。没有新增切腕、切肘。左下仍有浅色前景和毛糙发丝背景，纯裁剪没有完全清理。原拍光环顶部缺口保留。
- 知更鸟 B：弯肘在底边上方，双手、手套、手腕装饰和主要袖形保留；下裙纹、部分发尾和腰饰主动舍弃，不能称完整造型照。底部仍会截断连续延伸的衣装/发尾。作为独立方幅景别成立，不能由此认定需要扶正或搬动头部。
- 蕾姆 A：保留原来可见的两只鞋、持机手、相机及抬膝，没有从上下再次削鞋。1:2 画幅仍显窄，近处鞋底分量也未改变；适合作比较候选，不自动推荐代替原幅。头饰和鞋底原有贴边/缺口如实保留。
- 蕾姆 B：底边在抬膝折点下方，没有切在明显膝部转折；黑袖的主要形状与白色绣纹保留，底部蕾丝和白袜继续被有意截去。表情、手与相机更集中，纸片遮住脸颈的部分仍存在。
- 拼版标题、坐标和说明可读，没有压到照片上。第二张另作一次单独查看，确认第一轮批量图像显示中疑似丢字只是显示问题，实际 JPEG 文本完整；没有为此重复导出照片。

裁剪主要改变背景分量和景别，不会解除遮住脸颈的纸片、修复原拍缺口、减轻已有透视或证明姿态必须修改。四个方案还需用户审美判断。

## 文件与会话保留检查

- 两张原 JPEG 导出前后 SHA-256 相同（`origin:unbundled/codex-history/2026-10-02/new-chat/work/cos-composition-research-20261004/targeted-validation-20261004/source-hashes-before.json` / `origin:unbundled/codex-history/2026-10-02/new-chat/work/cos-composition-research-20261004/targeted-validation-20261004/source-hashes-after.json`）。没有保存覆盖原 JPEG。
- 两份既有打开稿件继续存在：`origin:unbundled/02_蓝发羽翼_手肘提亮最终版.psd`、`Cosplay_知更鸟_自然美型v7_20261004`。执行前后的文档名、尺寸、位深、ICC 名、保存状态、历史状态数量与活动层名逐项一致，活动文档恢复为自然美型 v7 工作稿。它原来未保存的状态仍保留；本次未替用户保存或关闭。
- 本次为导出打开的原 JPEG 与新建临时副本均已关闭，不关闭任何既有稿件；偏好与对话框状态恢复。
- 六张 JPEG 均独立解码为 RGB，尺寸与导出计划一致，实际嵌入 ICC 描述为 `sRGB IEC61966-2.1`。JPEG 是 8bit 轻量构图预览，不是保真终稿。

## 执行记录与限制

首次会话快照失败，改为逐文档激活再恢复。第二次导出首张后对象因关闭失效，清理报错，原会话恢复。改成先移除引用再关闭，仅补余下 5 张。

初次保存了 `origin:unbundled/codex-history/2026-10-02/new-chat/work/cos-composition-research-20261004/targeted-validation-20261004/ps-preview-export-result.json`（一张有效导出，终态 failed），其余五张在 `origin:unbundled/codex-history/2026-10-02/new-chat/work/cos-composition-research-20261004/targeted-validation-20261004/ps-preview-export-result-remaining.json`（终态 complete）。后续生成终态 complete 不将前次失败记录改写为成功。两轮原生执行记录分别约 2.44 秒、3.83 秒；这些不是整次研究、方案判断或修图的总耗时。原图保护和会话检查汇总见 `origin:unbundled/codex-history/2026-10-02/new-chat/work/cos-composition-research-20261004/targeted-validation-20261004/preview-preservation-audit.json`，预览尺寸/ICC/hash 见 `origin:unbundled/codex-history/2026-10-02/new-chat/work/cos-composition-research-20261004/targeted-validation-20261004/preview-file-checks.json`。

尚未记录用户接受裁幅。

`origin:unbundled` 仅标记未随包提供的历史来源。
