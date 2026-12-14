# Cos 高 P 实拍对照选词

在已确认的取景内，先按[照片特点选原词](highp-image-prompts.md#按照片选原词)。按成片使用尺寸看，最影响观看的是什么？原词已讲清、照片也能支持时，保留原词即可。已有候选仍出错时，先看原词是否含糊，再决定补一句还是局部修正。英文框完整保留当时的追加段，供核对上下文。它们依赖各自的底图和原词，按本图选用有用的关系，别整套叠加。

| 画面里最容易出错的地方 | 草图上标什么，提示词说什么 | 出图后分开验收 |
|---|---|---|
| [相接的两块颜色互相侵入](#交叠配色) | 以观看者的左右为准，标出基底、细线、独立拼片及指缝 | 先看大色块，再查每根手指的前后与接缝 |
| [虚化的道具被过度锐化](#前后景与接触) | 标出焦平面、原本虚化的位置、物件在哪一根手指后消失 | 先看视线落点，再查遮挡与接触影 |
| [亮窗或地面比人更抢眼](#亮背景与暗眼) | 指明哪些亮块后退，哪些轮廓光与投影保留。眼睛本来可见却偏暗时，再考虑局部补光 | 对照眼周、脸颊与背景各自的变化 |
| [整组变暖或材质越细越抢眼](#原词已够用时) | 先锁住真实神态与清晰范围，只提必要的主体层次 | 看是否出现新花纹、妆色漂移、文字重画 |
| [笑意和眼神各有得失](#笑意与衣装) | 写明第一眼最重要的神态，以及不能改变的睑缘、唇缝和露齿量 | 先定表情，再查头发高光与衣料反射 |

**证据范围**　九张 Cos 照，六个角色。A 用旧词，B 用同一旧词追加下列对应段落。每张同底图、同取景、内置 Image 各生成一次。执行者看过版本标签后倾向 B 六张、A 两张，一张接近。另有一张先导对照，单独列出。同词重跑本身也会变化。以下现象只支持按场景试用，不能分离每句的作用、预测胜率或证明减少了返工。常规修图无需默认生成两版。

## 交叠配色

**拉普兰德，双手交叠。** 原词说了红黑手套和指节交叠，仍有一侧大块变红。B 写明画面右侧是黑底、红色只走细线，另一侧另有红拼片。固定小区域的红色占比为原图 1.69%、A 31.72%、B 4.24%。这个局部数字只提示串色。指节轮廓和红线走向仍有重绘，不能凭颜色放行。换图先重新确认画面左右和实物底色。

```text
On the pair of gloves below the chin, use narrow, muted reflected highlights to identify which finger goes over which. The hand on image right is mostly black, with thin red lines, not a red palm or red fingers. Only the existing red panels on the other hand catch warm light. Leave the negative spaces and overlap pattern intact. Preserve her slightly uneven lip corners and the thin red makeup streak below the eye while reducing the intensity of the brightest background dots.
```

## 前后景与接触

**迷迭香，近景棋局。** B 的睫缘更清楚，羽毛与近处棋子仍留在焦外。两版都改了部分棋子和指尖。若棋局必须可复盘，保留原棋盘像素，逐子核对位置、朝向与倒伏关系。对不上时两版都先不交。

```text
Keep the near chessboard a soft-focus foreground layer. Treat the current standing and fallen chessmen as fixed photographic shapes, including their gaps and contact shadows. Confine the newly resolved fine texture to the in-focus eye and fringe. The hanging feather stays a little soft. Keep its fine line continuous to the ring and retain the small gap between the fingertip and the feather. The existing iris direction and parted lip gap should still tell the story without sharpening the foreground.
```

**阿米娅，回望与托盘。** B 的视线更集中，近手和餐具仍虚。用本图决定托盘边缘在手的哪一面、柄在哪里被挡。手与盘的承托成立后，还需另查叉柄形状、美瞳颜色与头饰文字。

```text
For this set, keep softly luminous skin with warm peach in the cheek, a muted coral lip and soft, directional chestnut sheen. Keep whites matte with cool gray folds and a single small glint on the bell. Match those relative color relationships without neutralizing this frame's own light. Keep the gaze over the shoulder. Resolve the lash line and blue iris in the focal plane, with gentler transitions in the cheeks. The hand and fork nearer the lens should share the original softer focus. Keep the handle disappearing behind the same fingers, and the level plate edge passing over the supporting hand.
```

## 亮背景与暗眼

**夕，刘海下只露一眼。** B 让头后窗格后退。两版露出的眼都清楚，眼周明暗差没有随之增加。若问题在亮窗，优先借最后一句。保留另一眼的遮挡，沿指尖核握点，勿因背景改善就报告眼神也已增强。

```text
Read the visible eye first at phone size: give its existing upper lash edge a dark, tapered line and pick up the single moist reflection within the red lens, leaving the natural fringe shadow. Use broad, low-contrast bands of light on the translucent sleeves, a short narrow reflection at each blue glove fold, and sparse metallic glints on the existing decoration. Leave the occlusion edges where the blue fingertips turn over the gray surface exactly in place. Keep the background windows visibly less contrasty than the face.
```

**W，强逆光全身照。** B 的高窗和地面反光不再那么抢眼，靴底的接触影与斜长影仍成立。贴脸处黑色轮廓容易变成肤色，单查这段边界和指缝。要求手势精确时应保住原有手部。

```text
Concentrate the reflected key on the two eye sockets, leaving depth under the fringe and a single quiet transition to the jaw. The face should read from across the room; only the back rim of the hair should approach pure white. Keep the sunlit strip of dust textured but less prominent than her face. Maintain the dark contact under both boot soles and the angle of each cast shadow, along with the small gaps between the gloved fingers by the cheek.
```

**浊心斯卡蒂，冷暖分光。** 原本就能看到暗侧虹膜时，可借下半圈反光和睑缘小亮点。B 的暗眼局部更易读，暗颊也一并被提亮。缩小看两侧亮度关系，放大查光是否越过虹膜、眼眶、鼻梁或冠饰。不要给闭眼或完全遮住的眼补瞳孔。

```text
At small portrait size the iris on IMAGE RIGHT should be individually readable. In that eye use a small patch of cool bounced light on the existing lower iris and a fine glint at the wet lid margin. Keep the surrounding cheek and eye socket dark blue. Confine the warm highlight to the existing beam at IMAGE LEFT. Preserve the exact diagonal falloff across the nose and the soft shaded mouth. Let the tiny crown highlights stop at the actual metal boundaries.
```

## 原词已够用时

**迷迭香，浅色棚景。** A 的浅背景更柔。B 虽然发丝和绒耳更细，椅背却多出抢眼的绗缝。背景原本安静时，省去对它的材质描述。只需要拉开白色层次时，写明保留原表面、只调明暗。

```text
Separate the similar whites by the shape of the light. Let long cool glints follow individual silver locks, short soft light graze the fuzzy ears and tail, and flat broad highlights turn into blue-gray shadow on the chair. Keep open lace holes transparent to their actual backing. Where the hands meet the carpet, preserve the darker boundary at the wrists and the little tufts in front of the fingertips. Retain the exact alternating overlap of the two arms.
```

**阿米娅，闭眼与白枝。** A 已保住闭眼和前景，睫缘、唇线更好读。B 更暖，枝条更虚。保留闭眼的重点是原有睑弧和嘴角。若枝条本已压住嘴角，拍摄时再留一帧让两者错开，别猜测被挡住的唇线。

```text
For this set, keep softly luminous skin with warm peach in the cheek, a muted coral lip and soft, directional chestnut sheen. Keep whites matte with cool gray folds and a single small glint on the bell. Match those relative color relationships without neutralizing this frame's own light. For this closed-eye frame, light the top plane of the eyelids without opening them. Keep the translucent out-of-focus white stem crossing in front of the cheek and beside the lip as an independent soft edge, without outlining the stem or mistaking it for part of the smile.
```

**阿米娅，牵发与侧视。** 两版接近。写了蓝色美瞳也没能稳定保住原色，头箍字符还有重画。与闭眼、[回望](#前后景与接触)两张共用的暖色段没有带来一致收益。按本张的远近眼、受光、发束穿过指间的位置分别核对。小图读不清的字样应查更清楚的来源或保留原像素。

```text
For this set, keep softly luminous skin with warm peach in the cheek, a muted coral lip and soft, directional chestnut sheen. Keep whites matte with cool gray folds and a single small glint on the bell. Match those relative color relationships without neutralizing this frame's own light. Under the unequal lids keep the existing blue contacts visibly blue, with the smaller sliver of blue on the far side. Follow the soft ribbon of reflected light along each held lock, stopping behind the actual pinching fingertips. Leave the matte four-button panel alone.
```

## 笑意与衣装

**新约能天使，独立先导对照。** B 更接近原有浅笑，皮袖与白衣也更分明。A 的眼神更醒目，石墙更安静。先按本轮约定决定哪一版的神态可信。若仅衣装受益，按[局部候选取舍](cos-series-review.md#局部返修与候选取舍)检查能否单独采用。避免为兼收两版优点，拼接眼睛、嘴角和脸颊。光环另沿实体、内圈及发丝遮挡[连续检查](mask-tools.md#沿线抽查和留空检查)。

```text
Use the shape of each highlight to deliver the strong editorial polish. At phone size, her direct gaze and the soft, slightly asymmetric smile should read first. Find that extra definition inside the existing shapes: a fine dark-to-light edge along the upper lashes rather than opening either eyelid, a gentle transition from raised cheek into lower lid, a small moist highlight within the lower lip, and soft shade just beneath the upper lip across the narrow strip of teeth. Follow the existing locks of ruby hair with slender, broken, directional glints and deep red between them. Shape the seated waist with broad soft half-tones on the white side panels; keep the creased black leather reflections narrower and reserve crisp pinpoints for the two round silver clasps. Keep the halo's lower arc in front of the hair, its open center showing the same stone and hair, and air between the separate gold wing blades. Let only the diffuse glow recede. Preserve fine photographic texture and all original seams and graphic marks.
```
