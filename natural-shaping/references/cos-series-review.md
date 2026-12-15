# 组图、选区与候选复核

## 同组共用什么

按场景、光位、服装和妆造分组。先选一张看得清人物和衣料的代表图，再挑一张最难角度验证。写明谁选、认可到哪处。

| 同组共用 | 每张重新判断 |
| --- | --- |
| 妆色、气质、对比、颗粒感 | 睑缘、露瞳、嘴角、透视、动作。阿米娅三张共用暖色词，分别要保闭眼唇线、侧视蓝瞳、回望近手虚化。 |
| 主光方向、肤色相对白衣的冷暖 | 分开看脸、衣、环境。别让红幕或蓝墙带偏肤色。只有一张偏色就只修那张。 |
| 处理目的与次序 | 重定裁框、轮廓、握点和蒙版。上游几何、显隐或修补改变后重查下游。 |

复用前选继续、替换还是另开版本，避免磨皮、锐化、液化或调色叠两遍。精细蒙版须与底图指纹、朝向、尺寸、版本和来源相符。重新编码后重新核准。工具只能整层覆盖时重建局部设置。

参考 [Capture One 的同名图层处理](https://support.captureone.com/hc/en-us/articles/33593515018269-Copying-layers-options-Skip-Add-or-Replace) · [像素蛋糕的局部追色](https://www.pixcakeai.com/guide/32452) · [开放项目的有序配方](https://github.com/wmc-ccb/ZhaJinWenQianCake/blob/main/engine/formula.py)。

## 局部返修与候选取舍

| 证据 | 优先动作和停止条件 |
| --- | --- |
| 纹理还在，光线压住眼神或衣料 | 按亮度限制明暗与色度，排除邻近保护区。通道已剪切、加锐只剩白边就停。 |
| 光环漏选、手套连椅背 | 分开实体和光晕。手套内点前景，椅背点背景，再查未点过的边缘和指缝。仍误选就加粗框。原片也缺失时转补全。 |
| 旧版有清晰材质 | 核来源和画幅。光向不同时只借纹理。邻近不变点对齐后核两端，手势、遮挡、纹样相位或锐度不合就弃。 |
| 表情变了 | 比睑缘、唇峰、唇缝、嘴角、下巴与头向。目标是保神态时排除额外笑意或张口。 |
| 腕旁有缝 | 先辨真实车线。给模型看整手、扣件、袖口、褶面和投影，只取能独立对齐的异常布纹。手指被改且无法分离就退回。 |

先取位置与材质的交集，再减保护区。确认真实露齿后才沿唇内缘区分牙面、口腔暗部和高光。能恢复原像素时优先恢复。只有整图输出时先留[候选](quality-review.md#生成候选的采用检查)，别承诺其他像素不变。

参考 [Krita 插件的上下文与选区](https://github.com/Acly/krita-ai-diffusion/blob/main/docs/src/content/docs/selections.mdx) · [SAM 2 点选接口](https://github.com/facebookresearch/sam2/blob/main/sam2/sam2_image_predictor.py) · [darktable 组合蒙版](https://docs.darktable.org/usermanual/4.2/en/darkroom/masking-and-blending/masks/drawn-and-parametric/) · [局部修复](https://docs.darktable.org/usermanual/development/en/module-reference/processing-modules/retouch/) · [Lightroom 蒙版交集](https://helpx.adobe.com/lightroom-classic/desktop/process-and-develop-photos/masking.html)。

## 细结构验收

- 光环沿内外缘、镂空和连接件分段查。遇遮挡，看消失点与重现点。耳角从根到尖沿另一侧返回，查悬空、粘背景或糊边。
- 手从袖口走到指尖，再查接触影、指缝、握点两侧和道具。蕾丝看孔洞、底色、针脚、折面与重复单位。精确图文与棋位逐一核准。
- 原问题消失后沿新边界再走一圈。查双边、颜色、纹理尺度、透视、投影和景深。单看蒙版查选区，换深浅底查染边，回实景判融合。半透明区看实际叠色。
- 压窗与提眼分开判。无蒙版只比输入和输出。[沿线抽查](mask-tools.md#沿线抽查和留空检查)用于找疑点，无逐像素标注不能报准确率。

参考 [Boundary IoU](https://arxiv.org/abs/2103.16562) · [Alpha Matting 评测](https://alphamatting.com/eval_27.php)。

## 交付与计时

同显示条件、中性底先看整图，再看彩光下的通道剪切。分别记录目标收益、非目标保留和可信度。只有导出出错时查缩放、锐化、压缩及色彩配置。按目标渠道转换并重开文件，复杂合成做[交付核验](delivery-contract.md)。

同输入、取景与后端留存实际词。首版采用、切候选、模型重算、局部补救、整图重做和变更需求分列。预定 A/B 单列。交付目标未变，送验后因同一要求再改才计返工。整轮认可不拆给每张。并行耗时从首项开始到末项结束，单列人工和等待，重叠不重复，未知留空。

参考 [darktable 观察环境](https://docs.darktable.org/usermanual/development/en/module-reference/utility-modules/darkroom/color-assessment/) · [输出剪切](https://docs.darktable.org/usermanual/development/en/module-reference/utility-modules/darkroom/clipping/) · [Adobe 网页色彩处理](https://helpx.adobe.com/photoshop/desktop/adjust-color/color-profiles/manage-documents-colors-for-online-viewing.html) · [ImgEdit 评测维度](https://github.com/PKU-YuanGroup/ImgEdit)。
