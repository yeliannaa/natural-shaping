# 开发版人脸液化 V6

工作台菜单为「自然美型 → 可控美型 → 人脸液化」。在同一版核心与界面构建后可用。Python 开发入口为 `scripts/studio_preview.py face`，协议名为 `face_liquify_preview`。操作独立生成预览，保留母图和工程版本。

## 使用顺序

1. 选择母图。用 `scripts/face_guides.py` 和本地 MediaPipe 人脸标记模型给一个人脸框生成 JSON。框用原生像素的左、上、右、下边界，右下不包含。核对眼角、唇缝与下巴，尤其要检查遮挡侧的估计点。
2. 在人脸液化页读取对应的 478 点 JSON。可选同尺寸单通道灰度蒙版。黑色冻结，白色允许调整。自动遮挡只能保护推测的眼睛区域，刘海末端、眼尾和鬓发需要另外勾出。
3. 左右按画面方向命名。先分别调整眼睛、微笑、下颌、下巴，再按需单调上下唇外缘。想让笑意传到下眼睑和面颊，再增加眼颊联动。要减弱下颌对嘴形的影响，可以取消自动保护并提高唇周保护量。
4. 选已有输出父目录，点击生成独立预览。每次创建新子目录，含 `preview.png` 和 `face-preview.json`。结果可在 PhotoCraft 打开。命令行要传尚不存在的任务目录。

## 侧脸与张口

先核对两侧嘴角、下颌点以及唇内缘。新标记可包含 `face_model.rotation` 和 `face_model.expression`。前者为从 MediaPipe 面部变换矩阵提取的 3×3 旋转矩阵，后者为原图的表情系数。生成标记后，渲染只读这些数据。标记生成方式见 [MediaPipe Face Landmarker](https://ai.google.dev/edge/mediapipe/solutions/vision/face_landmarker/python)。

V6 按眼线消除画面内倾斜，再把面部朝向投影到眼线坐标。偏航正值朝画面右侧，俯仰正值向下。角度仅为单图估计。报告的 `policy.orientation.source` 取 `matrix` 时，结合面部朝向与双侧跨度调整近远侧形变。旧标记走 `landmarks_2d`。朝向超出可信范围或与标记明显矛盾时走 `inconsistent`，保留二维估计。损坏的矩阵、无效表情值和畸形轮廓会报错，请重新生成标记。关闭“根据脸部偏转平衡两侧”可以复核姿态补偿效果。

正向微笑会带动嘴角外上方的面颊。已有明显笑意时，减少重复提拉。下眼睑和上面颊默认不额外移动，需要时开启“微笑带动眼睑与面颊”。左右眼分别依据闭眼和眯眼系数减弱上提。该联动使用局部位移和表情系数，不能模拟真实肌肉受力。先看单独微笑，再逐步叠加下颌。脸部遮挡或嘴角过近时，应保留安全限制，改用单项预览。

“牙齿保形”沿上下唇内缘估计口腔开口，将中央区域的位移向共同平移靠拢，越接近嘴角越弱。露齿笑与大张口讲话的保护力度不同。闭合、开口太小或内缘顺序异常时自动停用。报告的 `policy.oral_region` 记录间距、几何检查和有效权重，权重只在微笑、下颌或下巴带动嘴部时使用。此功能不能识别单颗牙、补画或美白牙齿，口腔暗部和舌头也可能受保护。

上唇外缘和下唇外缘采用相同的位移方向。正值朝鼻子，负值朝下巴。若需要两唇都显厚，先小幅提高上唇、降低下唇，再看口腔宽度和牙齿轮廓。可把微笑和下颌先设为零，分别预览唇缘，最后叠加表情。单独的唇缘调整不移动上下唇内缘之间的区域。表情和下颌控制仍可带动整张嘴，若需要原位保留特定像素请用黑色蒙版。

使用完整的 478 点标记。上唇内缘由 61、80、82、13、312、310、291 连成，下唇内缘由 61、88、87、14、317、318、291 连成。0 和 17 定位上下唇外缘。大幅侧转、张口或遮挡时，如果这些点交叉、偏离实际唇线，先人工校正。报告的 `policy.inner_lip_gap_px` 记录调整前内缘的中轴间距，`policy.effective.perspective` 记录补偿权重。

## 强形变

下巴力度按眼距、眼线到下巴的高度、下唇到下巴的间距估算。分辨率较低时仍保留整段滑杆行程。下巴越长，两侧下颌参与上提的范围越大。侧脸嘴角挨近下颌时，系统会降低对脸长估计的依赖。

放宽和收窄下颌时，唇缝附近围绕同一中心沿脸部横轴缩放，离开唇周后平滑过渡到脸颊。收窄时根据张口程度保留少量整体上移。微笑同时开启时，调整两侧作用范围，减少嘴角折弯。若提示嘴角与下颌点过近，先核对侧脸可见轮廓，可单独预览下巴和表情。

预览报告标识为 `face_warp_v6`。`policy.effective.chin_depth` 以眼距为单位，表示下巴的基础位移系数，最多取下唇至下巴距离的 31% 和眼距的 18% 中较小的一项。只有姿态可信且下半脸较长时，眼距上限才会从 14% 逐渐提高。实际位移还受滑杆、轮廓权重、蒙版和全局限幅影响。三个 `*_blend` 在对应输入绝对值超过 0.55 后平滑增加，1 时达到最高权重。若 `policy.field_scale` 明显低于 1，先复核蒙版边界和高强度控制。预览始终从母图一次采样。

## 命令行

在工作台源码目录，用安装了 Pillow、NumPy、OpenCV 的 Python 运行。生成标记还需要 MediaPipe。以下两个步骤可以用不同的 Python 环境。

```powershell
python scripts/face_guides.py photo.png face_landmarker.task face.json --rect 455 58 647 250
python scripts/studio_preview.py face photo.png face.json preview-01 --left-eye-size .45 --right-eye-visibility hidden --smile .54 --expression-link .4 --mask protect.png
python scripts/studio_preview.py face photo.png face.json preview-02 --upper-lip .35 --lower-lip -.25 --jaw-width -.45 --smile .4
python scripts/studio_preview.py face photo.png face.json preview-03 --smile .9 --jaw-width -.8 --teeth-protection 1
```

上面坐标只演示调用格式。其他照片需重新选框，不能沿用其他图的 JSON。母图、标记、蒙版都会核对文件摘要。

| JSON 参数 | 取值与默认行为 |
|---|---|
| `eye_size`、`left_eye_size`、`right_eye_size` | −1 到 1。省略单眼值时继承双眼，显式 0 保持该眼大小。 |
| `left_eye_visibility`、`right_eye_visibility` | `auto` 根据两眼局部亮度和对比度差异做保守判断。可指定 `visible`、`hidden`，黑色蒙版始终有效。 |
| `smile`、`jaw_width`、`chin_lift` | −1 到 1。正值分别表示微笑、放宽下颌、抬下巴。 |
| `upper_lip`、`lower_lip` | −1 到 1，默认 0。分别控制上、下唇外缘。正值上移，负值下移。 |
| `lip_protection` | 0 到 1。省略时根据嘴宽、眼距与微笑和下颌作用方向自动调节。只减弱下颌对唇周的牵拉。 |
| `expression_link` | 0 到 1，默认 0。正向微笑时让可见侧的下眼睑与面颊共同上移。 |
| `pose_balance` | 0 到 1，默认 1。结合朝向与两侧下颌、嘴角和可见眼宽调节侧脸补偿。设为 0 关闭附加平衡。 |
| `teeth_protection` | 0 到 1。省略时自动按下颌与下巴力度调整，单笑取 0.12，强下颌调整取 0.65，中间平滑过渡。关闭“自动牙齿保形”后可手动设值。0 为关闭。实际权重还受张口程度、原有笑意及标记可靠度影响。 |

命令行使用对应的连字符名称。JSON 记录的 `policy.eyes` 给出遮挡原因和蒙版覆盖数据，`effective` 给出各控制的生效值，`limited` 列出因原生尺寸而限幅的项。位移场仍可能按 `field_scale` 整体缩小，最后核验梯度上界不超过 0.35。采用一次母图颜色采样。

`possible_occlusion` 表示一侧纹理很弱且和另一侧差异明显。浓妆、阴影或异常高光有可能误判，两侧都被挡住时建议手工指定。`pose_asymmetry` 是二维几何比例，角度估计另见 `orientation`。此工具不补画被挡住的眼睛。

回归可运行 `python -m unittest discover -s tests -p test_face_warp.py`。Rust 面板单测位于 `modules/natural-shaping-ui/src/face_preview.rs`。其中 `local_core_roundtrip` 需要显式配置 NS_FACE_PYTHON、NS_FACE_FIXTURE、NS_FACE_JOB 和指向源码目录的 PYTHONPATH。样本目录含 source.png 和 guides.json，输出目录需尚不存在。
