# 选工具、准备输入与采用候选

## Codex 主导与可选生成后端

完成[本图确认](../SKILL.md#拆解与草图)后，Codex 按[人物目标](portrait-beauty.md)安排执行和验收。单张记录稳定输入、目标、保护区、操作、实际输出和检查。批量按任务 ID 关联源图与结果，不能按返回顺序配对。

### 后端选择与缺少工具时的执行

| 情况 | 做法 |
| --- | --- |
| 已指定工具、隐私范围、暂停或调用前询问 | 遵守当前约束。受限时先做不依赖该工具的部分，别擅自改走云端。 |
| 需要文件准备、保护、回贴或导出 | 未指定先[探测 PhotoCraft](photocraft.md)。精确色调、纹理或可控小形变优先原片上可撤回的编辑。 |
| 整图重新设计，或脸部仍显弱 | 按[高 P 目标](highp-retouch.md)选整图或完整头脸裁片。联动表情、发衣、主光，写清人物需要的实际改动。 |
| 材质或结构缺失 | [密集飞丝](tone-and-edges.md#杂毛与飞丝清理)可早试局部生成。衣带、球拍和鞋先核[结构与实物](structure-review-and-generation.md)。扩图先验完整形态再裁。 |
| 需要生成 | 可用用户选定且本机接入的 Qwen。缺 Qwen 且未限定后端时用获授权的内置 Image。型号未知照实记，包内无权重。 |
| 缺 PS 或资源紧张 | 用获准的栅格工具或保留完整上下文的局部。无编辑工具就说明缺口。勿关未保存文档、改系统配置或购买服务。 |

工具出错、质量不合格和安全拒绝分开记录。拒绝时不以改裁剪、打码或改词绕过。能用真实材料完成的独立工作继续。

### 双后端并行与候选比较

仅在本轮或获授权的本地偏好选双路时使用。两路同一目标、取景和保护点，各先一张。用可持续的会话启动一个本地 Qwen，保留真实进程或作业 ID 与日志。确认启动即发起 Image，无需等本地成片。没有可靠并发支持就串行。记录实际起止与状态，计算重叠才能称并行。

一路失败、暂停或需修运行器时，先验可用结果，不重跑合格候选。后续只解决明确缺口。共用 PS 实例时写入串行，固定候选的只读复核可并行。

### 写一次候选的要求

```text
编辑所附真实照片／裁片，维持原视角与动作。
本轮目标：[具体改变与位置；多个目标先列必要结果]。
保留：[对本图重要的主体、妆造、场景物件及连接锚点]。
结构要求：[握点到道具、腕到袖口、衣带到衣缘等完整关系]。
其余内容以源图为准；不额外改变未授权的脸型、表情或衣装设计。
```

按真实图序写底图、参考、允许改动和最终裁幅。需改轮廓时保留关键关系，别同时锁死全部坐标。提示词无法代替像素保护。

### 尺寸与缩放

1. 锁定指定稳定母稿的宽高、取景、像素原点和对照版本。整图等比适配，局部保留完整连接，工作区和交付框分开。
2. 实测返回宽高及有效区。比例变化要查裁边、新增画面和非等比缩放。不要强拉回去。
3. 尺寸够用就直接用。需要更大成片时可按已验证的[PS 等比放大](production-retouch.md#生成候选的ps等比放大)处理，检查位深与 ICC。放大不会找回原细节。已认可整图只补能对齐的部分。

### 局部输入与原生映射

裁片给足握点、腕袖、接头和邻近材质。实际采纳用另一个可核查的蒙版。记录源版本与尺寸、`[L,T,R,B]`、内容缩放宽高、填边和返回有效区。按边界坐标计算

```text
x = L + (u - padX) * (R - L) / contentWidth
y = T + (v - padY) * (B - T) / contentHeight
```

核像素中心、取整和额外配准。输出变化时重算并验至少两处分散锚点。不要按透明边界或图层包围框猜位置。分别看候选原尺寸与母稿原尺寸。保留 alpha，避免黑白底染边。未知 ICC 不随意贴标签。

### 候选如何采用

- **整图**　授权整图且目标、身份和结构都成立。局部仍须核原有妆线、材质和握点。
- **局部**　有独立净收益，锚点对齐，失败部分可完全排除。合入后重验接缝。
- **仅参考**　方向有用，几何、妆造或纹理偏移。在稳定版重做可控部分。
- **退回**　达不到目标、无法对齐或收益抵不过损伤。可两张都不用。

原候选、合成稿与真实交付分开过[三道验收](quality-review.md#三道采用与交付门槛)。

## 已验证的 PS 几何

### 随包原生液化的有限能力

实测为 Photoshop 21.2.9、RetouchRuntime 1.0.7。先加载[液化模块](../scripts/ps_liquify_runtime.jsx)，再加载[主 runtime](ps-runtime.md)。`liquifyFace` 仅验证 `faceWidth`。`liquifyMesh` 仅支持校验过的内嵌 v4 `LqMe`，不接 `LqMD` 或 v3。[验证记录](../assets/evidence/native-liquify-validation.json)

- `mergedVisible` 禁用 `parent`，需根级可见、Normal、opacity 和 fillOpacity 均 100%、无蒙版与效果的 Photoshop Background。新快照置顶，会烘焙上游状态。
- `target` 隐藏 donor，默认保留原组与栈位。mask、opacity、visible 仅允许缺省或分别为 `white`、100、`true`。对照时隐藏新层并恢复 donor 原显隐。来源哈希由调用者绑定。见[生产细则](production-retouch.md#native-geometry-and-optional-body-reference)。
- 按实图[构建网格](../scripts/build_liquify_mesh.py)。ROI 羽化只软化边缘。新环境或换代码先验证零值、位移与重放。每图查实际方向、保护区、关节和纹理。

坐姿或遮挡可用[身体参考](../scripts/build_body_reference.py)辅助，显式提供本地模型。缺模型或误检则人工定位。高置信点也须[逐点核实](shape-and-pose.md#可选身体参考只辅助定位)。[人工复核证据](../assets/evidence/body-reference-validation.json)

### 数值位移滤镜

原机 Photoshop 21.2.9 的调用如下。迁移前另做可撤回小样。

```javascript
ArtLayer.applyDisplace(
  horizontalScale,
  verticalScale,
  DisplacementMapType.STRETCHTOFIT,
  UndefinedAreas.REPEATEDGEPIXELS,
  mapFile
)
```

使用独立全画幅 RGB 像素层，激活目标文档与 RGB 通道，取消选区。数值图保存为同尺寸扁平 RGB8 PSD，禁做 ICC 转换。照片保留自身位深与配置。位移后用蒙版覆盖完整影响域和过渡。

`sourceOffset=(channel-128)*scale/100`，R 横向、G 纵向、128 中性。内容运动与采样相反。R=192、scale=16 预期 +10.24 px，实测内容左移约 10.235 px。scale=40 时 10 px 对应 25 级差。[标定记录](../assets/evidence/ps-displace-calibration.json)

[dora v2](../assets/evidence/dora-v2-edit-record.json)误把贴脸发束当皮肤，即使 Jacobian 为正、保护点中性仍带弯发束。需重定边界并恢复发丝。v4 的认可不回溯。更换上游形变后检查合并像素、补片、蒙版、背景虚化与光色快照。

## 外部方法的使用边界

2026-10-05 核读公开资料，未接入下列实现。使用前另核当前版本、平台、模型与授权，逐项验证实际像素变化。

| 来源 | 借鉴与限制 |
| --- | --- |
| [photo-cull-retouch 工作流](https://github.com/dudachun/photo-cull-retouch/blob/main/COSKIT_IMAGEGEN_WORKFLOW.md) · [主程序](https://github.com/dudachun/photo-cull-retouch/blob/main/scripts/photo_cull_retouch.py) | 选片、任务生成、修图分开。默认依赖会话 imagegen，本地基线偏光色、肤色阈值与锐化。 |
| [CosKit](https://github.com/DongSky/CosKit) | 历史分支和蒙版外还原。工程测试无法证明实拍质量。 |
| [GPUPixel 接口](https://gpupixel.pixpark.net/zh/call/beauty_effects) · [Windows 构建](https://gpupixel.pixpark.net/zh/guide/build) | 磨皮、美白和关键点驱动美型。所读接口未含腰腿。 |
| [PixelFree C API](https://github.com/uu-code007/PixelFreeEffects/blob/master/doc/api_c.md) · [Python 示例](https://github.com/uu-code007/PixelFreeEffects/blob/master/SMBeautyEngine_win_python/main.py) | 细分五官和身体参数。运行另需 DLL、模型与授权。该 Python 示例无身体绑定。 |
| [skin-retouching-onnxruntime 主链](https://github.com/aoguai/skin-retouching-onnxruntime/blob/master/onnx_skin_retouching/runtime.py) · [部署记录](https://github.com/aoguai/skin-retouching-onnxruntime/blob/master/docs/ONNX_DEPLOYMENT_REPORT.md) | 平整、局部祛瑕和提亮。检测失败可能原样返回。模型和代码许可分开核。 |

## 性能与恢复

[实验摘要](engine-experiment-history.md)只说明各次条件，采用范围查[个人案例](personal-cases.md)。蕾姆母稿约 1.61 GB，含组层 140 条。中间用轻量全图与原尺寸局部。2026-10-07 的 previewBatch 逐张与批量中位数为 1222/1284 ms、1274/1409 ms，未证明加速，未安装。

连接超时先查阶段、图层和产物。回滚失败保留日志并停止写入。PNGSaveOptions 曾导出缺 ICC 的 sRGB 文件，只能补与真实像素相符的配置并验证像素未变。见[生产步骤](production-retouch.md)。
