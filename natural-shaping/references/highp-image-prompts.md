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

若本图难点是多种材质、方向标注、角色特效或多图分工，按[从确认图到短指令](cos-design.md#从确认图到短指令)补入必要的一两句。交叠配色、焦平面、明暗主次和同组调色可按[九张实拍对照与先导图](cos-highp-trials.md)选择补充或省略。文中的英文追加段有实际出图记录，设计页的中文示例只演示写法。

眼神跑向另一侧、抿唇变露齿、提亮后补出眼珠，或精修后多人神态趋同时，先按[本张可见关系与同图裁片](cos-portrait-decisions.md)取舍。原幅变瘦或多出边缘时查[画幅与内容比例](quality-review.md#五官和同组复核)。

## 按症状选用实测补充句

先说明哪张是编辑底图，其他图只提供哪些线索。再写本图的视觉重点、具体处理位置与力度、要保住的关系、输出画幅和最容易犯的错误。初次以保留本人特征为目标时优先查同机位、未经二次变形的清楚版本。局部返修沿用指定稳定版，早期图只用于核对。发布照可能已经修过，只能说明接近本次输入的程度。

以下来自夕、阿米娅两张照片的三轮对照。每轮每图每种写法各两次。后两段五官保护词与光色、材质说明一起测试，无法分离个别词的贡献。各轮的底图及基础词有变化，只比较同轮同底图。按当前问题取舍，遇到与原词冲突的要求先改原词，避免整段叠加。

**密集灯点争夺注意力。** 夕的两次对照支持让背景局部反差低于眼周，保留场光和深度。大块灯牌在原词已明确压暗时，追加类似句没有稳定收益。缩图核对灯点是否退后，同时看人脸和袖口有无变灰。

> Keep the local contrast of the ceiling light clusters behind the subject lower than the contrast around her visible eye, preserving the direction of the existing venue light and the depth of the scene.

**闭唇平静却容易被修成笑。** 在原本要求平静闭唇的前提下，夕的两组更克制，阿米娅未稳定重现。先判断唇线真的紧绷还是高光造成错觉。自然表情直接保留，张口、露齿等表情没有在这轮验证。

> Let the lower eyelid and upper cheek soften together while the lip corners release tension into the cheeks, keeping their natural slight asymmetry without lifting them into a smile.

**要求高 P 质感且保留原来五官。** 从本图挑最易偏移的形状，妆面、受光、发丝和材质承担精修力度。以下两段是各自实测追加原词。只在保留原形的范围内使用。已选脸型设计时写清允许变化的轮廓，删去矛盾的固定要求。闭眼、侧脸或不同瞳色时按输入重写，不能照搬可见眼或眼神光。

夕的可见眼上下开合更接近输入，但横向眼宽反而增加。第一轮嘴宽偏差也增大。复用时同时看内外眼角和眼睑弧线。

> Work on this particular face in place. Keep the long lower face and softly rounded chin as photographed, the exact distance from lower lip to chin, the nose tip and nostril width, and the full original span and oblique angle of the closed lips including their uneven corners. Trace the visible eyelids where they overlap the red-brown iris. Keep the original narrow eye opening, outer-corner slope and the exact amount of eye visible under the fringe. Let the other eye remain concealed. Make the high-end finish clearly visible through the light and makeup: refine color transitions over the existing planes of the face, the thin lash line, real catchlight, soft lip texture, fine flyaways, hair sheen, fabric detail and subject-to-background separation. Keep the original feature outlines fixed during this pass. Do not enlarge or round the eyes, shorten the chin, pinch the nose, shrink the mouth, symmetrize the face or substitute a generic beauty face. Retain natural skin texture.

阿米娅两轮的嘴宽估计值更接近输入，开眼程度没有稳定优势。不要用睫毛变清晰代替眼形核对。

> Work on this particular face in place. Keep the width from one lip corner to the other, the distinctive small upper-lip contour, the nose tip and nostril width, the soft cheek-to-jaw turn and the distance from the lower lip to the chin. Trace the existing upper and lower eyelid edges, especially where the lids cover the blue irises. Keep the unequal narrow eye openings, outer-corner slope and original spacing even when refining the dark lash edges. Preserve the minor left/right differences as photographed. Make the high-end finish clearly visible through the light and makeup: refine color transitions over the existing planes of the face, the thin lash line, real catchlight, soft lip texture, fine flyaways, hair sheen, fabric detail and subject-to-background separation. Keep the original feature outlines fixed during this pass. Do not enlarge or round the eyes, shorten the chin, pinch the nose, shrink the mouth, symmetrize the face or substitute a generic beauty face. Retain natural skin texture.

五官试验中八张输出的嘴宽和唇缝至下巴距离估计值都比本轮输入小。原图脸小，定位受遮挡和妆面影响。把这两个位置列为[优先复看项](quality-review.md#五官和同组复核)，不设统一纠正量。没有独立盲评或提速证明。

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
