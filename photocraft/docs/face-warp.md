# 人脸液化 V6

在配套工作台打开「自然美型 → 可控美型 → 人脸液化」。`face_liquify_preview` 只生成独立预览，母图和工程版本不变。

1. 用 `scripts/face_guides.py` 和本地 [MediaPipe Face Landmarker](https://ai.google.dev/edge/mediapipe/solutions/vision/face_landmarker/python) 为当前脸框生成 478 点 JSON。坐标按母图像素填左、上、右、下，右下不含。查遮挡侧眼角、嘴角、下颌和内唇。
2. 加载标记。可另用同尺寸单通道蒙版，黑冻结、白可改。刘海尖、眼尾、鬓发单独保护。左右按画面方向。
3. 先分别看眼、微笑、下颌、下巴和唇缘，再组合。嘴角靠近下颌时保留限幅。界面选已有父目录，命令行传新任务目录。读取 `preview.png` 和 `face-preview.json`。

## 参数

- `eye_size`、`left_eye_size`、`right_eye_size`　−1 至 1。单眼省略继承双眼，0 保原大小。
- `left_eye_visibility`、`right_eye_visibility`　`auto` 比局部亮度与反差。浓妆、阴影或双眼遮挡时核 `policy.eyes` 的 `possible_occlusion`，按需指定 `visible` 或 `hidden`。黑色蒙版优先。
- `smile`、`jaw_width`、`chin_lift`　−1 至 1。正值依次微笑、放宽下颌、抬下巴。
- `upper_lip`、`lower_lip`　−1 至 1，默认 0。正向鼻，负向颏。上正下负可增厚。单项只动外缘，其他表情项仍可带动全嘴。
- `lip_protection`　0–1，默认按嘴宽、眼距、微笑与下颌方向估计。只减下颌的牵拉。
- `expression_link`　0–1，默认 0。微笑时联动下睑和上颊，已有笑意、闭眼或眯眼会减弱。
- `pose_balance`　0–1，默认 1。设 0 对照关闭近远侧补偿。
- `teeth_protection`　0–1，0 关闭。自动从单笑 0.12 过渡至强下颌 0.65，另受开口和标记可靠性影响。

## 怎么看报告

- **侧脸**　`face_model.rotation` 是 3×3 旋转矩阵，`face_model.expression` 为表情系数。按眼线校倾，偏航正向画右，俯仰正向下。`policy.orientation.source` 为 `matrix` 时结合双侧跨度，旧标记走 `landmarks_2d`，矛盾时 `inconsistent` 退回二维。矩阵损坏或轮廓交叉先重做标记。
- **张口**　上内缘沿 61、80、82、13、312、310、291，下内缘沿 61、88、87、14、317、318、291，外缘看 0、17。`policy.inner_lip_gap_px` 看间距，`policy.oral_region` 看权重。中央开口趋近共同平移，向嘴角减弱。太小、闭合或顺序异常停用。保护会包含舌和暗部，无逐牙识别。
- **强形变**　唇缝围绕共同中心横向缩放。下巴较长时带动更多下颌。`policy.effective.chin_depth` 受下唇至颏距离 31% 和眼距 14%–18% 的较小值限制，姿态可信才提高。`perspective` 记补偿，三个 `*_blend` 自绝对值 0.55 后增强，到 1 最高。
- **限幅**　`face_warp_v6` 的 `effective` 记生效值，`limited` 列尺寸限制。`field_scale` 明显低于 1 时查蒙版和强度。梯度上界 0.35，从母图采样一次。

## 命令行

Pillow、NumPy、OpenCV，制标另需 MediaPipe。参数用连字符。每张重选框，核母图、标记和蒙版摘要。

```powershell
python scripts/face_guides.py photo.png face_landmarker.task face.json --rect 455 58 647 250
python scripts/studio_preview.py face photo.png face.json preview-01 --left-eye-size .45 --right-eye-visibility hidden --smile .54 --expression-link .4 --mask protect.png
python scripts/studio_preview.py face photo.png face.json preview-02 --upper-lip .35 --lower-lip -.25 --jaw-width -.45 --smile .4
python scripts/studio_preview.py face photo.png face.json preview-03 --smile .9 --jaw-width -.8 --teeth-protection 1
```

回归用 `python -m unittest discover -s tests -p test_face_warp.py`。[Rust 面板](../modules/natural-shaping-ui/src/face_preview.rs)的 `local_core_roundtrip` 需设置 `NS_FACE_PYTHON`、`NS_FACE_FIXTURE`、`NS_FACE_JOB` 和源码 `PYTHONPATH`。样本含 source.png、guides.json，任务目录必须尚不存在。
