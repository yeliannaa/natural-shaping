# 内置 Image 高 P 实测提示词

用这三组的原词作参考。按当前照片的光线、姿态和主要问题选最相近的一段，依据已确认的草图改写画幅、部位、目标和保护点。各段原词保留当时的英文写法、角色名和输入关系。

## 按照片选原词

| 当前照片的问题 | 推荐参考 | 可借鉴的写法 |
| --- | --- | --- |
| 眼神或表情偏弱，场馆灯和背景也抢眼 | 夕 C 版 | 联动下眼睑、上颊和嘴角，让妆面、脸部主光、发衣材质与背景一起突出人物。 |
| 全身动作完整，灯牌和溢光抢走注意力 | 阿米娅抬膝版 | 点名手机大小就要看见的眼神和衣料层次，用脚底接地、手势和衣物遮挡保护动作。 |
| 浅色棚拍里白纱、白发和背景难分，彩色道具抢眼 | 迷迭香第 4 张整图 | 局部回暖脸颊，保持冷色环境，用明暗和质感区分浅色材质。 |
| 整图已经成立，只剩现有道具颜色过抢 | 迷迭香红牌 V2 | 从稳定版只处理指定色块，写清力度、标志、边缘、阴影及握点。 |

## 从草图到出图，减少可避免的返修

1. **先用确认过的取景。** 从清楚的源文件按已选裁框准备输入。草图里的框线、编号和说明留在草图上。记录实际输入的画幅和像素尺寸，出图后核对真实画边。简夏阿米娅有一次输入只有 340×425，生成到 1120×1400 后眼睫和布纹仍属于生成细化。需要保住原生细节时，优先用能取得的清楚源图。
2. **给首版两三项能看见的收益。** 把诊断落到具体位置、处理动作、观看尺度。例如全身照里先看到原有眼神，让身后的白字退一档，同时仍读得出深色衣料。脸型与表情按已确认范围，联看颊颌、颈肩和眼睑、上颊、嘴角；这种联动能让改动更明显，也更容易查出单点扭曲。草图上也标出原片最值得保留的一两处，例如真实的回眸、衣摆的动作感或原有光线。
3. **先确定哪些地方要对回原图。** 在草图上点名握点、脚底接触、道具轴线、字样或重复纹样，出图后用实际源坐标核对。只求同一姿势时可先看全图结构；要求文字、棋位、纹样逐一对应时，优先考虑可用的 DIY／局部编辑工具做原像素保护或回贴，并核光色与接缝。史尔特尔和陈的整图收益可见，剑纹、靴带等细节也会被重画。角色的原有美瞳色、挑染和专色也可点名为保护项。提清眼神时，放大比对虹膜色和眼妆形状。
4. **用同裁幅对照决定下一步。** 缩到手机大小核对承诺的两三项收益，放大看脸轴、嘴角、手、接地、服装和道具。裁幅明显变化时，保留原幅、同裁幅未修版及同裁幅修后版。前两张对照取景收益，后两张对照精修收益。候选削弱了原片最有价值的神情、动作或光线时，可以采用原图或仅裁切版，也可以只合入有净收益的局部。整图已成立时，沿稳定版只修剩下的问题。有可用的精确工具时及时切换，避免同一缺陷反复整图生成。按[生成候选验收](quality-review.md#生成候选的采用检查)检查实际采用版。

这些结论来自本轮样片。夕的 A/B/C 各出一张，文字语言、长度和修改范围同时变化。复测措辞时，使用同一输入、模型、目标与候选预算，只改一项写法。在已有任务记录里记实际采用范围、耗时和返修原因，便于判断下次首版是否更容易采用。

## 能指导下一轮的反例

保留有代表性的修前与问题候选，在已有任务记录里写一行原目标、问题位置和后续修法。需要复看样片时，从[本机私人档案](personal-data.md)查实际对照链接。

| 样例 | 看哪里 | 下一次怎么处理 |
| --- | --- | --- |
| 夕 DIY 表情返修 V7 | 放大看嘴角和唇缝的衔接。表情调整后，用户指出嘴角局部扭曲。 | 回到嘴角自然的稳定底图。仍需放松表情时，合看下眼睑、上颊和唇缝，再核原有的唇形和头向。 |
| 迷迭香第 3 张棋盘 V2 | 整图脸和造型成立，放大后仍有个别棋子的形状或位置对不上原图。 | 需要准确棋位时，按原图坐标检查整块棋盘。可可靠对齐时优先用原像素回贴，连同景深及手指的遮挡过渡一起核对。 |
| 史尔特尔高 P V1 | 收硬闪后脸和白裙有层次，原有虹膜颜色发生偏移。 | 提眼神前点名原虹膜颜色和妆形，按同一尺度复核。只剩色偏时在稳定版上局部校色。 |

## 夕 C 版｜场馆场照的整图高 P

输入是 3:2 的 V8 DIY 底图，适合表情、妆面、场光和材质都要一起提起来的场照。C 版的整体质感获正面反馈，剑鞘字样、手套和握点仍需放大对照。V8 是该次底图的版本名，复用时换成当前照片对应的输入。

```text
Polish this exact full-width 3:2 cosplay convention photograph as a high-end but credible photographic retouch. Retain the current horizontal framing, real subject identity, rounded V8 jaw and chin length, head tilt, one-eye bangs, original kneeling stance and all knee and shoe contact points, both hand grips and finger placement. Preserve the complete vertical sword with gold inlay, pale inscribed scabbard, costume shapes, ribbons, teal accessories and tail. Improve the complete frame: calm relaxed closed-lip expression with smoothly joined natural corners and a cooperative lower lid and upper cheek; balanced red-brown eye makeup and muted rose lips; a clear soft directional key across her face and white sleeves without washed-out skin; distinguish dark green hair, soft fabric and metal reflections. Let the crowd, ceiling hotspots and right-side lamp retreat into layered cool blue-gray while keeping the convention environment and original light directions. Use photographic texture, quiet color, and a clear subject-background hierarchy. Keep original image geometry and the real person’s features, with no added props, cropped-out sword tip, teeth or exaggerated smile.
```

## 阿米娅抬膝版｜全身动作与灯牌背景

输入是已选 3:5 裁幅。展台发光字和侧溢光退下去后，双眼、发丝、外套和裙纹更容易读到。抬膝、脚掌接地和双手方向整体接近输入，指尖、戒指、鞋扣仍有改绘。保护和验收应指向本图实际的支撑脚和关节关系。

```text
Edit Image 1, the single cropped photograph of an Amiya cosplayer with one knee raised at the Rhodes Island convention booth. This is a high-end photographic retouch of this exact exposure. Preserve the composition of the supplied approved crop. Return an exact tall 3:5 image, such as 960 × 1600, with the same camera angle, tilt, subject size and placement as the input. Preserve the existing clear margins above the two long rabbit ears, at the sides of both hands, and under the supporting shoe. Retain the blue-black industrial booth, its genuine diagonal lines, the suspended square frames, and the diagonal floor. No reframing, repositioning, changed costume or scene, extra objects or text, border, or illustrations.

Give the original face a clearly more readable eye line at full-frame size. Bring out the existing blue irises, upper lashes and small natural catchlights, refine the brown fringe and fine hair texture, and get a consistent, gently warmer and more dimensional skin tone from face to neck and exposed hand areas. Keep the same person, head tilt, gaze, expression, lips, facial proportions, iris size, hairline, and ear angles. Respect the existing perspective of the two hands and keep the fingers, positions, and turquoise and dark rings exactly consistent with the input. Protect both glove and cuff edges.

Keep the single-leg balance exactly. Maintain the outline and angle of the raised knee, where the bent leg overlaps the black coat, the location and tilt of each blue shoe, the supporting front sole's real point of contact and cast shadow, and all intervening hanging straps, buckles, blue rim highlights, and costume markings. Do not stretch the legs or change the knee, ankle, or hip proportions. Make the dark coat's folds and fabric structure easier to read, separate the black tights from the coat, and preserve the original blue plaid pattern, hems, shoes, and rings. Match garment seams and costume construction across material boundaries. Avoid plastic gloss and over-sharpening.

Visibly reduce the bright blue-white flare at image right and the relative brightness of the already present booth letters behind the hands and head and the lower-left display. Respect existing letter shapes, signage and occlusion, and do not invent visible words. Retain the lateral rim light on hair and fingertips and the original cool convention environment, with a more defined face and a clear but natural separation between the subject and background. Keep the hanging cube shapes and original diagonal wall lines. No added beams, spot effects, or background replacement.
```

## 迷迭香第 4 张｜浅色棚拍整图

输入是已选 4:3 裁幅。脸部灰冷减轻，白发、白沙发和裙料更有层次。首版红牌仍抢眼，且部分蕾丝、毛尾和装饰细节有改绘。适合人物、光色与白色材质一并梳理的首版。

```text
Edit Image 1, the single approved 4:3 crop of the Rosmontis “An Airy Dream” cosplay portrait with a round red cross paddle in a cool blue studio. Produce one visibly polished high-end photographic retouch of this exact exposure. Maintain the supplied full 4:3 frame (for example 1440 × 1080 or 1536 × 1152), original camera viewpoint, subject location and size, and all four edges. Keep the entire gold crown and cat ears, both arms and the large floor-length skirt in view with their original margins. Preserve the white sofa, phonograph, gilt frames, books, white carpet, oversized chess props and visible set geometry. No additional cropping, canvas expansion, new objects, typography, effects, borders, or stylization.

Make the cosplayer's face the first visual read at full frame size. Lift and gently warm the original cool-gray cheek and eye-area shadows, with a natural gradient from cheek to neck, and keep the original skin depth and makeup structure. Clarify the two original green eyes, natural catchlights, upper lashes and pink eye makeup while preserving the exact gaze, calm closed-mouth expression, original lip and chin shape, identity and facial proportions. Refine the silver fringe and hair strands where they overlap the white background, with a credible texture and natural translucency. Retain the original structure, metalwork, points, blue accents and placement of the crown, and the exact furry cat ears and tail.

Preserve the full pose and all original occlusion: the waist-side hand tucked behind the belt and bow; the other arm reaching forward and grasping the red paddle at exactly the original point; the original foreshortening of forearm, fingers, knuckles and wrist. Keep each shoulder, elbow and arm angle, finger count, and visible hand and wrist outline, the costume cuffs, and the contact of the dress with the floor. Legs and shoes stay obscured by the existing skirt. Preserve the red round paddle, its original perspective, single white cross and circular white edge marking, rotation, handle, dimensions and grip. Reduce the red paddle's bright dominance just enough to make the face more salient, retaining a strong clear red shape and original gesture.

Keep the blue studio ambiance and the existing soft directional lighting. Separate the white sofa, silver hair, white lace and pale-blue patterned fabric in tone and texture. Improve the sweep and depth of the dark folds and lace layers without changing the outline, length, cut, trim, bow placement, embroidery motifs, or amount of fabric. Keep the white carpet and skirt connection natural. Slightly reduce distracting cyan glare on the far-right acrylic and bright background touches, preserving the phonograph, frames, books and original set arrangement. Editorial photographic detail with soft natural transitions and authentic textures, no heavy smoothing or halos.
```

## 迷迭香红牌 V2｜从稳定版单独收色

沿用第 4 张整图版，集中压低原红牌和把手的红色，并保护白十字、白圈和手的接点。该次同区域亮度中位数由 V1 的 82.6 降到 V2 的 65.2，原图是 79.8。此数值只说明该图红牌的变化，具体压多少由新图的主次关系决定。

```text
Perform a precise single-region tonal retouch on this exact 4:3 photograph. Only reduce the visual dominance of the circular red cross paddle and its red handle being held at center-right. Make the existing vivid red approximately one fifth more muted and a little darker, like a gently shaded deep red, while the existing white cross and ring stay crisp and the paddle remains recognizably red. The grip, fingers, handle, hole-free paddle shape, cross orientation and shadows all remain exactly the same. Preserve every other part of the photograph from the supplied edit target, including the face, identity and makeup, silver hair, crown, body and dress, blue lighting, white couch, gold frames, books, and white carpet. Keep all original frame edges with the 4:3 ratio. No new pixels outside the narrowly just-red tonal adjustment if possible, and no effects, crop, reframing, or global regrade. Return just the corrected photo.
```
