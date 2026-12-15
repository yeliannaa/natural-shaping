# 高 P 力度、模板与瑶的实测参数

## 分维度设计力度

[修前方案](highp-retouch.md)按维度组合。比如「脸型明确、神情保持、光色强化」。这些词描述画面目标，不能换算成统一百分比。

| 维度 | 保守 | 明确 | 强化时的边界 |
| --- | --- | --- | --- |
| 脸型 | 顺颊颌凸折 | 协调中下脸与鼻唇 | 重整轮廓仍保头向、透视和个人识别点 |
| 神情 | 整理睑缘 | 联动下睑、上颊与唇缝 | 眉眼、鼻唇、下巴表达同一情绪 |
| 妆面 | 整理晕染 | 重排眼线、修容与唇色 | 强调色彩光泽仍留角色标记 |
| 身形 | 整理软衣堆积 | 贯通头肩颈、胸腰髋与腿 | 体态变化仍符合关节、支撑和受力 |
| 发衣 | 减乱丝和杂褶 | 协调框脸发量、辫子、腰线 | 重设层次仍保形制、发饰和配件连接 |
| 光色 | 统一脸身 | 定主光和背景层次 | 更改氛围时保持肤色、妆色可分 |
| 构图 | 减干扰 | 留动作空间 | 改人物占比时标明新增推断 |

## 定位返修项

- 脸歪先比头倾、透视和鼻唇颏轴线。僵硬先查完整表情，避免镜像五官或单提嘴角。
- 补光后仍暗要看肩臂、衣料、背景和黑位。区分裸肤色偏与有意妆色，分区过渡。
- 局部像贴片，先验角度、尺度，再查光向、色差与蒙版。保留碎发和受力褶。
- 首版力度不足只补欠缺的维度。整体稳定后优先完整头脸局部或单项编辑。

## 可复制的提示词模板

按真实输入替换方括号。第一张定取景，本人原片约束身份和结构，同组借妆色，第三方只借风格。删去未发送的参考和无关调整项。

### 提示词模板 A：整图高P

```text
Edit Image 1 into one coherent high-end cosplay photograph.
Image 1 is the edit target and determines the output framing.
[If supplied: Image 2 is the same person's original photograph, used for
personal features, original makeup, costume and structural grounding.]
[If supplied: Image 3 is a style reference for aesthetic direction only;
do not copy that person's face, pose or composition.]

Approved direction: [describe the intended character, expression, light,
skin rendering and overall finish for this photograph].
Design strengths: [state separate goals for face, expression, makeup,
body, hair/clothing, lighting and background; keep stable areas stable].

Coordinate the complete cheek-jaw-chin contour with the eye, nose,
philtrum and lip relationships, using this person's recognizable features
and actual head perspective. Develop the intended expression through
linked eyelids, upper cheeks, lip line and relaxed mouth corners.
[Describe the desired makeup and which identifying marks must remain.]

[Describe only the approved visible-figure, hairstyle and soft-clothing
changes.] Keep joints, grip, support, costume construction and rigid
props physically coherent. Distinguish hair, fur, lace, fabric and hard
accessories instead of making every material equally smooth or sharp.

Coordinate illumination across the face, neck, body and clothing.
[Specify this photograph's skin-color and lighting goals, if confirmed.]
Keep believable form shadows, contact shadows and background depth.
[Describe the agreed background/composition changes and protected exits.]

Preserve: [this photo's key identity, pose, hand/prop connections,
headpieces, costume coverage, geometry and other agreed anchors].
Do not copy a reference face or introduce unrelated objects.

Return one photograph, without comparison panels, labels or borders.
Keep [approved aspect ratio and framing]. Request [delivery dimensions]
if supported; otherwise keep the same framing at the available native
resolution. Do not crop away protected elements to satisfy the size.
```

### 提示词模板 B：完整脸部局部设计

```text
Edit Image 1 as a localized high-end portrait retouch donor.
Image 1 is the exact edit target. Keep its square crop, head placement,
angle, perspective and gaze; do not zoom, rotate the head or reframe.
[If supplied: Image 2 is this person's original crop for personal features
and authentic makeup; do not restore its exposure problems.]
[If supplied: Image 3 is a same-person series reference for styling and
finish only; do not copy its pose or paste its face.]

The creative edit area is the complete face, cheek-jaw-chin contour and
adjacent upper-neck transition. The primary remaining problem is:
[state one diagnosed revision problem and necessary linked changes].
Design goal: [state the confirmed face proportions, eye design,
expression, makeup and skin-rendering direction that actually apply].

Coordinate nose base, philtrum, lips and chin along the target face's
three-dimensional axis. Preserve natural asymmetry and recognizable
features. Make expression changes through linked eyelids, upper cheeks
and mouth; avoid isolated mouth-corner pulling or enlarged irises.
Keep [specific eyeliner, lashes, role makeup and lipstick details].
Match the neighboring skin and illumination while preserving believable
chin and hair-contact shadows.

Keep the surrounding hair anchors, silhouette, ornaments, collar,
shoulders, costume, hands, props and background as close as possible to
Image 1 to support local compositing. Retain useful photographic texture.
No collage, labels, borders or added objects. Return one photograph with
the same crop and aspect ratio, at [requested size] if supported.
```

## 后端实际能调什么

- 内置 Image 通过输入、文字和裁片控制。实测接口未提供具体型号、seed、steps、CFG 或 denoise。读回实际宽高。
- 本地 Qwen 记录所用运行器、模型与暴露的采样值。[比较两路](cos-retouch-engines.md)时统一目标、保护点和采用范围。
- PS 记录版本、缩放、位移、图层和蒙版。几何先对位，色调再调不透明度。双眼、双唇或双下颌重影要退回。

## 两张瑶高 P 的实测流程

低照度场照用 Image 做整图与完整脸部设计，PS 融合。减裸肤暗红，保留红棕眼妆和唇色。以下均为本组实测，换脸部尺寸或边界材质需重定蒙版。

### 初次整图与脸妆设计的尺寸链（135 v4／140 v3）

| 阶段 | 瑶135：竖幅 | 瑶140：横幅 |
|---|---|---|
| 整图高P编辑目标 | 已整理画面 1569×2160 | 已整理画面 1536×1024 |
| 内置 Image 实际整图输出 | 1069×1472 | 1536×1024 |
| PS 等比放大 | Preserve Details 2.0／deepUpscale；noise 0；高 2160 | Preserve Details 2.0／deepUpscale；noise 0；宽 2160 |
| 放大后画面 | 1569×2160 | 2160×1440 |
| 后续局部脸设计的准备裁剪 | 1024×1024 上下文及 640×640 聚焦裁剪 | 1024×1024 上下文及 640×640 聚焦裁剪 |
| 内置 Image 实际局部输出 | 1254×1254 | 1254×1254 |
| 局部回贴 | PS Bicubic 下采样至 640×640，按裁剪原坐标放置 | PS Bicubic 下采样至 640×640，按裁剪原坐标放置 |
| 局部蒙版 | 完整脸、少量相邻发缘和上颈；Gaussian radius 8 px | 完整脸、相邻发缘和上颈；Gaussian radius 8 px |
| 该阶段输出 | 1569×2160 | 2160×1440 |

### 135 v8 的完整道具与裁回

同组实物照约束法杖，扩出足够空间看完整结构。只放大供体，稳定母稿不再采样。支撑管显长时先收高光，最终可自然出框。

| 阶段 | 本次实际处理 |
|---|---|
| 锁定母稿 | 1569×2160；人物、衣装与背景保持既有版本 |
| 准备补全空间 | 从可靠边界重新扩图，生成工作画布2016×2432；保留的1440×2160内容放在左0、上272 |
| 内置 Image 完整结构候选 | 实际返回1142×1378，先检查顶部支撑、环形结构、轴线及握点 |
| PS 对齐供体 | Preserve Details 2.0／deepUpscale按高2432等比放大，实际2015×2432；用1px画布余量统一到2016×2432，不横向拉伸 |
| 裁回与融合 | 按工作坐标左0、上272取1569×2160；只合入通过复核的法杖头，其他内容沿用稳定母稿 |
| v8材质收尾与交付 | 两根支撑管分别受蒙版控制，以亮度曲线收白亮线，保留间隙与接点；最终1569×2160 |

### 本组 PS 单项设置

RGB 与曲线点范围 0–255，曲线点为（输入,输出）。颜色层用 COLOR，曲线用 LUMINOSITY。由零逐步加至问题解除，发灰或漂白时回退并查蒙版。

| 本组目的与阶段 | 实际设置 | 蒙版与适用边界 |
|---|---|---|
| 135脸颈中间调提亮，局部脸重做前 | 曲线 (0,0),(48,48),(88,93),(128,143),(170,190),(206,218),(236,240),(255,255)；不透明度80% | 脸颈普通皮肤；保护眼唇妆和真实阴影。后续脸部生成会覆盖部分区域 |
| 135同阶段解除局部暗红 | COLOR RGB(224,215,211)，22% | 本图普通皮肤色偏蒙版，保留眼唇妆 |
| 140整图后减少普通皮肤粉色 | COLOR RGB(240,236,232)，42% | 本图裸肤的颜色／亮度门控蒙版，排除眼唇妆 |
| 140整图后补中间调 | 曲线 (0,0),(64,65),(128,137),(170,181),(205,212),(235,237),(255,255)；60% | 脸颈肩臂和手协调受光，保护亮暗两端 |
| 140珠光布料收高光 | 曲线 (0,0),(96,96),(150,148),(190,183),(225,211),(250,234),(255,241)；75% | 珠光衣料＋亮度门控，保留暗部与纹理 |
| 140白色褶皱收高光 | 曲线 (0,0),(150,150),(205,201),(240,233),(255,247)；60% | 白褶单独蒙版，按高光区域调整 |
| 140最终局部脸融合后，协调普通皮肤色偏 | COLOR RGB(224,216,210)，20% | 局部软区域，排除口红，控制眼妆与皮肤交界 |
| 140同一最终阶段，眼下色彩与亮度过渡 | COLOR RGB(204,183,176)，15%；另设曲线 (0,0),(64,64),(128,133),(180,184),(220,220),(255,255)，25% | 只处理眼下到面颊的过渡，保留眼线、睫毛和角色妆色 |
| 135 v8法杖支撑管收高光 | LUMINOSITY曲线 (0,0),(96,96),(160,145),(208,177),(255,207)；85% | 只作用于两根支撑管的精确蒙版，保留间隙、连接和原有几何；数值仅对应本图银色材质 |

## 每轮记录

随[任务档案](personal-data.md)保存实际版本和映射。先比缩图收益，再看同坐标眼睑、面轴、颊颌到颈部的过渡、[发缘](tone-and-edges.md)及握点。单一完整脸部候选应能同时对齐。按[三道验收](quality-review.md#三道采用与交付门槛)决定交付。

```yaml
stage: initial_design_or_revision
mode: highp
target_version: stable_input_version
goal:
  main_problem: 本轮具体问题；首次设计可写一组相互联动的目标
  diagnosis: 原有透视／照明问题与新增设计问题分别判断
  design_strengths:
    face: 保持／保守／明确／强化，并写实际变化
    expression: 本图表情目标与必要联动
    makeup: 需要保留及重新组织的妆面
    body_hair_costume: 已确认范围；成立内容保持
    lighting_background: 本图全局受光、肤色与空间目标
  protected_relationships: 头向、握点、关节、发饰、道具等本图锚点
execution:
  route: whole_image_or_local
  input_roles: 编辑目标／本人原片／同组参考／风格参考
  stable_frame: 指定稳定母稿的实际宽高、取景、像素原点及对照版本
  crop_and_mapping: 生成工作画布、实际裁剪、填边／缩放、裁回及回贴坐标
  backend: 实际使用的后端；未调用的注明未调用
  model: 本次使用的型号与版本
  exposed_parameters: 仅记录接口支持且本次实际使用的参数
  requested_size: 提示词或接口请求尺寸
  actual_output_size: 读文件所得像素尺寸
  ps_finish: 实际缩放方法、图层、颜色／曲线、蒙版范围和半径
review:
  design_gain: 已确认设计目标的提升程度
  structure: 面轴、眼神联动、脸颈发缘、关节与道具连接
  native_details: 妆容、皮肤、发衣和材质是否仍清楚
  actual_adoption: 整图／指定局部／仅参考／弃用
  remaining_issue: 没有则写无；返修时确定一个主要问题及必要联动
  acceptance: 助手检查／独立检查／用户认可分别记录
```
