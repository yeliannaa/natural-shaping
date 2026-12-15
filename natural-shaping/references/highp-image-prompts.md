# 内置 Image 高 P 实测提示词

## 按照片选原词

| 这张照片的难点 | 取哪段 | 重点替换 |
| --- | --- | --- |
| 场灯抢眼，表情弱 | [夕 C](#夕-c-版场馆场照的整图高-p) | 下眼睑、上颊和嘴角联动，脸部主光 |
| 动作完整，灯牌溢光 | [阿米娅抬膝](#阿米娅抬膝版全身动作与灯牌背景) | 支撑脚、手势和衣物遮挡 |
| 白发、白纱与浅背景难分 | [迷迭香 4](#迷迭香第-4-张浅色棚拍整图) | 暖颊、冷环境与反光层次 |
| 整图已稳，单件道具过亮 | [红牌 V2](#迷迭香红牌-v2从稳定版单独收色) | 指定色块、标志、阴影与握点 |

用已选取景的干净底图，重写图号、版号、目标、保护点和画幅。发布照可能已修。简夏阿米娅一张从 340×425 到 1120×1400，新增睫毛和布纹属生成细化。原幅、同裁幅未修、修后三图分开比较取景和精修收益。

[材质与方向](cos-design.md#从确认图到短指令)看写法，[交叠与景深](cos-highp-trials.md)看实测。神态趋同时查[同图参考](cos-portrait-decisions.md)，瘦长时查[画幅](quality-review.md#五官和同组复核)。史尔特尔和陈的剑纹、靴带仍会重绘，精确图文或棋位优先留原像素。

## 按症状选用实测补充句

夕与阿米娅三轮对照，每图每种写法各跑两次。只比同轮同底图。五官保护和光色材质同时变，无法分离单句效果。先改冲突词再增补。

**密集灯点**　夕两次有效。大灯牌已明确压暗时未见稳定增益，另查脸和袖口是否变灰。

> Keep the local contrast of the ceiling light clusters behind the subject lower than the contrast around her visible eye, preserving the direction of the existing venue light and the depth of the scene.

**闭唇变笑**　先排查唇面高光。夕两组更克制，阿米娅未稳定复现。未验证张口或露齿。

> Let the lower eyelid and upper cheek soften together while the lip corners release tension into the cheeks, keeping their natural slight asymmetry without lifting them into a smile.

**夕的眼型**　开合更近，横向眼宽增加，首轮嘴宽偏差也变大。同步核眼角和睑弧。若已获准改脸，去掉相冲突的固定要求。

> Work on this particular face in place. Keep the long lower face and softly rounded chin as photographed, the exact distance from lower lip to chin, the nose tip and nostril width, and the full original span and oblique angle of the closed lips including their uneven corners. Trace the visible eyelids where they overlap the red-brown iris. Keep the original narrow eye opening, outer-corner slope and the exact amount of eye visible under the fringe. Let the other eye remain concealed. Make the high-end finish clearly visible through the light and makeup: refine color transitions over the existing planes of the face, the thin lash line, real catchlight, soft lip texture, fine flyaways, hair sheen, fabric detail and subject-to-background separation. Keep the original feature outlines fixed during this pass. Do not enlarge or round the eyes, shorten the chin, pinch the nose, shrink the mouth, symmetrize the face or substitute a generic beauty face. Retain natural skin texture.

**阿米娅的唇形**　两轮嘴宽估计更近，开眼程度无稳定优势。

> Work on this particular face in place. Keep the width from one lip corner to the other, the distinctive small upper-lip contour, the nose tip and nostril width, the soft cheek-to-jaw turn and the distance from the lower lip to the chin. Trace the existing upper and lower eyelid edges, especially where the lids cover the blue irises. Keep the unequal narrow eye openings, outer-corner slope and original spacing even when refining the dark lash edges. Preserve the minor left/right differences as photographed. Make the high-end finish clearly visible through the light and makeup: refine color transitions over the existing planes of the face, the thin lash line, real catchlight, soft lip texture, fine flyaways, hair sheen, fabric detail and subject-to-background separation. Keep the original feature outlines fixed during this pass. Do not enlarge or round the eyes, shorten the chin, pinch the nose, shrink the mouth, symmetrize the face or substitute a generic beauty face. Retain natural skin texture.

八张五官试验输出的嘴宽、唇缝至下巴距离估计均偏小。小脸受遮挡和妆面影响，优先复查，不设统一纠正量。夕 A/B/C 另各一张，语言、长度和范围同时改变。复测时固定输入、目标、模型和张数，每次只换一项。

## 返修反例

- **夕 DIY V7**　嘴角扭曲。回稳定版联看睑、颊、唇缝和头向。
- **迷迭香 3 棋盘 V2**　局部棋形和位置漂移。按原坐标核全盘、指尖遮挡与景深。
- **史尔特尔 V1**　脸和白裙受光改善，虹膜变色。沿用稳定版局部校色。

## 夕 C 版｜场馆场照的整图高 P

3:2 的 V8 DIY 底图。整体质感获正面反馈。放大复核剑鞘字样、手套与握点。

```text
Polish this exact full-width 3:2 cosplay convention photograph as a high-end but credible photographic retouch. Retain the current horizontal framing, real subject identity, rounded V8 jaw and chin length, head tilt, one-eye bangs, original kneeling stance and all knee and shoe contact points, both hand grips and finger placement. Preserve the complete vertical sword with gold inlay, pale inscribed scabbard, costume shapes, ribbons, teal accessories and tail. Improve the complete frame: calm relaxed closed-lip expression with smoothly joined natural corners and a cooperative lower lid and upper cheek; balanced red-brown eye makeup and muted rose lips; a clear soft directional key across her face and white sleeves without washed-out skin; distinguish dark green hair, soft fabric and metal reflections. Let the crowd, ceiling hotspots and right-side lamp retreat into layered cool blue-gray while keeping the convention environment and original light directions. Use photographic texture, quiet color, and a clear subject-background hierarchy. Keep original image geometry and the real person’s features, with no added props, cropped-out sword tip, teeth or exaggerated smile.
```

## 阿米娅抬膝版｜全身动作与灯牌背景

已选 3:5。灯牌退后，发丝和裙纹更清楚。抬膝和接地接近输入，指尖、戒指、鞋扣仍有改绘。

```text
Edit Image 1, the single cropped photograph of an Amiya cosplayer with one knee raised at the Rhodes Island convention booth. This is a high-end photographic retouch of this exact exposure. Preserve the composition of the supplied approved crop. Return an exact tall 3:5 image, such as 960 × 1600, with the same camera angle, tilt, subject size and placement as the input. Preserve the existing clear margins above the two long rabbit ears, at the sides of both hands, and under the supporting shoe. Retain the blue-black industrial booth, its genuine diagonal lines, the suspended square frames, and the diagonal floor. No reframing, repositioning, changed costume or scene, extra objects or text, border, or illustrations.

Give the original face a clearly more readable eye line at full-frame size. Bring out the existing blue irises, upper lashes and small natural catchlights, refine the brown fringe and fine hair texture, and get a consistent, gently warmer and more dimensional skin tone from face to neck and exposed hand areas. Keep the same person, head tilt, gaze, expression, lips, facial proportions, iris size, hairline, and ear angles. Respect the existing perspective of the two hands and keep the fingers, positions, and turquoise and dark rings exactly consistent with the input. Protect both glove and cuff edges.

Keep the single-leg balance exactly. Maintain the outline and angle of the raised knee, where the bent leg overlaps the black coat, the location and tilt of each blue shoe, the supporting front sole's real point of contact and cast shadow, and all intervening hanging straps, buckles, blue rim highlights, and costume markings. Do not stretch the legs or change the knee, ankle, or hip proportions. Make the dark coat's folds and fabric structure easier to read, separate the black tights from the coat, and preserve the original blue plaid pattern, hems, shoes, and rings. Match garment seams and costume construction across material boundaries. Avoid plastic gloss and over-sharpening.

Visibly reduce the bright blue-white flare at image right and the relative brightness of the already present booth letters behind the hands and head and the lower-left display. Respect existing letter shapes, signage and occlusion, and do not invent visible words. Retain the lateral rim light on hair and fingertips and the original cool convention environment, with a more defined face and a clear but natural separation between the subject and background. Keep the hanging cube shapes and original diagonal wall lines. No added beams, spot effects, or background replacement.
```

## 迷迭香第 4 张｜浅色棚拍整图

已选 4:3。脸部灰冷减轻，白发、沙发和裙料分层。红牌仍抢眼，蕾丝、毛尾与装饰有改绘。

```text
Edit Image 1, the single approved 4:3 crop of the Rosmontis “An Airy Dream” cosplay portrait with a round red cross paddle in a cool blue studio. Produce one visibly polished high-end photographic retouch of this exact exposure. Maintain the supplied full 4:3 frame (for example 1440 × 1080 or 1536 × 1152), original camera viewpoint, subject location and size, and all four edges. Keep the entire gold crown and cat ears, both arms and the large floor-length skirt in view with their original margins. Preserve the white sofa, phonograph, gilt frames, books, white carpet, oversized chess props and visible set geometry. No additional cropping, canvas expansion, new objects, typography, effects, borders, or stylization.

Make the cosplayer's face the first visual read at full frame size. Lift and gently warm the original cool-gray cheek and eye-area shadows, with a natural gradient from cheek to neck, and keep the original skin depth and makeup structure. Clarify the two original green eyes, natural catchlights, upper lashes and pink eye makeup while preserving the exact gaze, calm closed-mouth expression, original lip and chin shape, identity and facial proportions. Refine the silver fringe and hair strands where they overlap the white background, with a credible texture and natural translucency. Retain the original structure, metalwork, points, blue accents and placement of the crown, and the exact furry cat ears and tail.

Preserve the full pose and all original occlusion: the waist-side hand tucked behind the belt and bow; the other arm reaching forward and grasping the red paddle at exactly the original point; the original foreshortening of forearm, fingers, knuckles and wrist. Keep each shoulder, elbow and arm angle, finger count, and visible hand and wrist outline, the costume cuffs, and the contact of the dress with the floor. Legs and shoes stay obscured by the existing skirt. Preserve the red round paddle, its original perspective, single white cross and circular white edge marking, rotation, handle, dimensions and grip. Reduce the red paddle's bright dominance just enough to make the face more salient, retaining a strong clear red shape and original gesture.

Keep the blue studio ambiance and the existing soft directional lighting. Separate the white sofa, silver hair, white lace and pale-blue patterned fabric in tone and texture. Improve the sweep and depth of the dark folds and lace layers without changing the outline, length, cut, trim, bow placement, embroidery motifs, or amount of fabric. Keep the white carpet and skirt connection natural. Slightly reduce distracting cyan glare on the far-right acrylic and bright background touches, preserving the phonograph, frames, books and original set arrangement. Editorial photographic detail with soft natural transitions and authentic textures, no heavy smoothing or halos.
```

## 迷迭香红牌 V2｜从稳定版单独收色

沿用第 4 张整图版，压红牌与把手，护白十字、白圈和手部接点。同区亮度中位数原图 79.8、V1 82.6、V2 65.2，仅供本图复核。

```text
Perform a precise single-region tonal retouch on this exact 4:3 photograph. Only reduce the visual dominance of the circular red cross paddle and its red handle being held at center-right. Make the existing vivid red approximately one fifth more muted and a little darker, like a gently shaded deep red, while the existing white cross and ring stay crisp and the paddle remains recognizably red. The grip, fingers, handle, hole-free paddle shape, cross orientation and shadows all remain exactly the same. Preserve every other part of the photograph from the supplied edit target, including the face, identity and makeup, silver hair, crown, body and dress, blue lighting, white couch, gold frames, books, and white carpet. Keep all original frame edges with the 4:3 ratio. No new pixels outside the narrowly just-red tonal adjustment if possible, and no effects, crop, reframing, or global regrade. Return just the corrected photo.
```
