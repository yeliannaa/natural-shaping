# 自然美型 · Cosplay 照片后期与漫展修图

**natural-shaping** 是为真人 Cos 照片设计的 AI 修图工具。以封面左图为例，对 Codex 说「压暗石墙，提亮脸，保留笑容，别裁掉光环」。它会先在原片上标出取景和保护区，等你确认草图后再用 Image 精修。

[**作品**](https://yeliannaa.github.io/natural-shaping/) · [**草图**](#修前草图) · [**技术分工**](#技术分工) · [**安装 Skill**](#安装与使用) · [**Windows 版**](https://yeliannaa.github.io/natural-shaping/photocraft.html)

[![新约能天使、迷迭香、女仆装阿米娅站姿与坐姿、夕的五张高 P 成片](docs/assets/arknights/cover.jpg)](https://yeliannaa.github.io/natural-shaping/arknights.html)

[新约能天使](https://yeliannaa.github.io/natural-shaping/arknights.html#exusiai) · [迷迭香](https://yeliannaa.github.io/natural-shaping/arknights.html#rosmontis) · [阿米娅回身](https://yeliannaa.github.io/natural-shaping/arknights.html#amiya-01) · [阿米娅侧坐](https://yeliannaa.github.io/natural-shaping/arknights.html#amiya-02) · [夕](https://yeliannaa.github.io/natural-shaping/arknights.html#dusk)　｜　[修前输入与署名](docs/arknights.md)

## 这张照片想怎么修？

- **自然精修**　保留原妆和神态，细修肤质，提亮暗处的脸。[看自然档示例](https://yeliannaa.github.io/natural-shaping/first-photo.html#request-title)
- **高 P**　用 Image 调整妆面、身形比例和光线。选片时对照原片，看眼型和笑容是否还像本人。[看新约能天使的对照](https://yeliannaa.github.io/natural-shaping/arknights.html#exusiai)
- **局部返修**　在 Windows 版 PhotoCraft 里局部调色。比如只[降低红牌的饱和度](https://yeliannaa.github.io/natural-shaping/principles.html#process)，避开手指和白色图案。

## 从草图到成片

**新约能天使**　试裁 4∶5 会挤到光环和膝部，最终保留原幅。压低石墙反光、分开红发的亮束与暗根后，再看嘴角与眼尾是否还在一起笑。

<table>
<tr><th>修前输入</th><th>修前草图 V1 · 原幅与 4∶5</th><th>高 P 选片</th></tr>
<tr>
<td><a href="docs/assets/arknights/exusiai-before.png"><img src="docs/assets/previews/exusiai-before.webp" width="220" alt="宫本樱出镜的新约能天使，原取景包含光环与膝部"></a></td>
<td><a href="docs/assets/arknights/exusiai-plan.jpg"><img src="docs/assets/arknights/exusiai-plan.jpg" width="582" alt="对照原幅和试裁，标注眼尾、嘴角、肩扣和背景反光"></a></td>
<td><a href="docs/assets/arknights/exusiai-after.png"><img src="docs/assets/previews/exusiai-after.webp" width="220" alt="压暗石墙后红发和露齿笑更突出"></a></td>
</tr>
</table>

点图看大图。修前是这轮使用的照片，部分发布照已有后期。对照[修后复盘](docs/assets/arknights/exusiai-review.jpg)能看到牙齿和肩扣纹样有重绘。

<details>
<summary>展开另外四张修前草图，比较红牌、站姿、坐姿和遮眼的处理</summary>

<table>
<tr><th>迷迭香 · 4∶3</th><th>夕 · 3∶5</th></tr>
<tr>
<td><a href="docs/assets/arknights/rosmontis-plan.jpg"><img width="440" src="docs/assets/arknights/rosmontis-plan.jpg" alt="迷迭香原幅与裁幅，头冠、裙边、红牌保护标记"></a></td>
<td><a href="docs/assets/arknights/dusk-plan.jpg"><img width="440" src="docs/assets/arknights/dusk-plan.jpg" alt="夕的眼睑与发丝、亮窗和近处红色前景"></a></td>
</tr>
<tr><td>保留冠尖与裙边，红牌的颜色留给局部调整。</td><td>保留刘海遮挡，只提清露出的红瞳。</td></tr>
<tr><th>阿米娅 · 回身抬脚</th><th>阿米娅 · 花墙侧坐</th></tr>
<tr>
<td><a href="docs/assets/arknights/amiya-01-plan.jpg"><img width="440" src="docs/assets/arknights/amiya-01-plan.jpg" alt="阿米娅回身抬脚，头饰、裙褶与双鞋的位置"></a></td>
<td><a href="docs/assets/arknights/amiya-02-plan.jpg"><img width="440" src="docs/assets/arknights/amiya-02-plan.jpg" alt="阿米娅侧坐，从横幅取出竖幅的方案"></a></td>
</tr>
<tr><td>站立脚有接触影，抬起的鞋底朝向镜头。</td><td>草图误写“双鞋接地”。右脚只有前掌着地，鞋跟悬空。</td></tr>
</table>

</details>

[**逐张看五套草图、成片和拍摄建议 →**](https://yeliannaa.github.io/natural-shaping/sketches.html)

## 瑶的两张高 P

**竖幅看光线与道具**　内置 Image 提亮脸和双臂，分开白发、裙褶与珠光。杖头贴边，先在 2016 × 2432 的画布上补全，再用 Photoshop 对齐，只合入道具，最后裁回 1569 × 2160。

[![瑶竖幅修前修后，观察法杖外轮廓与脸颈亮度](docs/assets/yao-highp-portrait-whole-compare.jpg)](https://yeliannaa.github.io/natural-shaping/highp.html#portrait)

**横幅看景深**　前伸手离镜头近，保留虚焦。握杖手和眼睛在后方，检查指节与杖杆的接触，再顺着透明环找到吊链。

[![瑶横幅前后对比，近处的手虚，握杖手和脸清楚](docs/assets/yao-highp-wide-whole-compare.jpg)](https://yeliannaa.github.io/natural-shaping/highp.html#wide)

<details>
<summary>放大看脸、握杖手和两张编号分析图（修后复盘）</summary>

![竖幅脸部对比，眼下红棕妆和下颌阴影](docs/assets/yao-highp-portrait-face-compare.jpg)

![横幅局部对比，握持关系与前伸手景深](docs/assets/yao-highp-wide-hands-props-compare.jpg)

![瑶竖幅编号复盘，法杖、珠光与脸颈用光](docs/assets/yao-highp-portrait-analysis-map.png)

![瑶横幅编号复盘，近手、五官与透明饰件](docs/assets/yao-highp-wide-analysis-map.png)

</details>

[图文拆解](docs/highp.md) · [工作画布和实测参数](natural-shaping/references/highp-controls.md) · [如何减少模板脸](natural-shaping/references/cos-portrait-decisions.md)

## 修前草图

**狩司司 114 · 交叠腿坐姿**　A 是原取景，B 上裁 360 像素、下补 120 像素。先给鞋底留空间，再判断腿部比例。斜线区只计划续接地面和扶手，保留原脚。

[![狩司司 114 的 A/B 草图，标记脸、腰、交叠膝、脚下补画范围与动作线](docs/assets/shousisi-114-plan.png)](https://yeliannaa.github.io/natural-shaping/shousisi.html#plan-114)

| 审图角度 | 草图上写清什么 | 这组照片怎么判断 |
| --- | --- | --- |
| 构图与动线 | 画取景框、裁切线和待补范围 | 倾头和双手牵发形成动线，头顶留给双角 |
| 人体与姿态 | 从肩、腰 W 追到膝踝 L | 交叠腿有前后，不能把近膝缩成和远膝一样大 |
| 脸与妆造 | 在脸部 F 标出五官与遮挡 | 保留头部角度，核对眼下、唇妆和发缘 |
| 光色与场景 | 找出最抢眼的亮块 | 压低亮字和靠垫，联看脸、颈、双手肤色 |
| 衣装与道具 | 标出不能断开的连接 | 看腰扣、吊坠与衣缘，检查白扶手是否弯折 |

<details>
<summary>换成持拍坐姿，为什么只从左边裁 160 像素？</summary>

**狩司司 110**　左侧白墙可以收。右侧拍框被前景遮住，先核对持拍手、拍柄、拍喉与网面。补拍时横移机位，拍到完整拍框和双脚，再留一张拍面角度参考。

[![狩司司 110 的修前标注，持拍路径、前景遮挡和保护范围](docs/assets/shousisi-110-plan.png)](https://yeliannaa.github.io/natural-shaping/shousisi.html#plan-110)

</details>

[对照两套修前方案](https://yeliannaa.github.io/natural-shaping/shousisi.html) · [构图与道具保护方法](natural-shaping/references/composition-and-key-elements.md)

## 复杂细节怎么验

<table>
<tr><th>蕾姆 · 手腕</th><th>群像 · 三人补光</th><th>宫本樱 · 衣带</th></tr>
<tr>
<td><a href="https://yeliannaa.github.io/natural-shaping/rem.html"><img src="docs/assets/previews/rem-final.webp" width="292" alt="蕾姆坐姿与相机手"></a></td>
<td><a href="https://yeliannaa.github.io/natural-shaping/group.html"><img src="docs/assets/previews/group-final.webp" width="270" alt="三人不同朝向与受光"></a></td>
<td><a href="https://yeliannaa.github.io/natural-shaping/sakura.html"><img src="docs/assets/previews/sakura-final.webp" width="274" alt="宫本樱双手牵着两侧衣带"></a></td>
</tr>
<tr><td>从手背沿手腕追到蕾丝袖口。</td><td>逐人看眼周和唇色，再看前后层次。</td><td>从腰侧逐根追到握点，核对数量和松紧。</td></tr>
</table>

[蕾姆图解](docs/rem.md) · [三人合照图解](docs/group.md) · [宫本樱图解](docs/sakura.md)

## 技术分工

新图先审片、画草图并确认。只调红牌颜色，可以直接走局部处理。要重设人物与场景光线，先生成整图候选，检查后再决定采用多少。

[![精修流程图。Codex 按 Skill 审图，确认后走生成或直接精修，候选经筛选和局部融合后验收，未通过则返回处理，通过后导出](docs/assets/retouch-flow.svg)](https://yeliannaa.github.io/natural-shaping/principles.html#workflow)

| 工具 | 具体分工 | 从哪里看 |
| --- | --- | --- |
| [Skill](natural-shaping/SKILL.md) 与 Codex | 读原片、画草图、写逐图提示词，审查候选与成片 | [逐图选词](natural-shaping/references/highp-retouch.md) |
| 内置 Image | 按干净底图生成整图或补全候选，检查五官、衣装与场景是否被重画 | [夕的遮眼与红瞳](https://yeliannaa.github.io/natural-shaping/arknights.html#dusk) |
| [PhotoCraft 工作台](photocraft/README.md) | 裁图、对齐、调色、保护区回贴与导出 | [迷迭香的红牌](https://yeliannaa.github.io/natural-shaping/principles.html#process) |
| Photoshop（可选） | 精细选区、几何调整和分层合成 | [瑶的法杖](https://yeliannaa.github.io/natural-shaping/highp.html#controls) |
| 本地 Qwen（可选） | 已部署且选用时生成另一版候选，需另备权重 | [工具选择和采用条件](natural-shaping/references/cos-retouch-engines.md) |

[**交互流程图**](https://yeliannaa.github.io/natural-shaping/principles.html#workflow) · [算法与源码](https://yeliannaa.github.io/natural-shaping/principles.html#methods) · [拖动蒙版看保护区](https://yeliannaa.github.io/natural-shaping/principles.html#mask)

## 安装与使用

**用 Codex 精修**　Skill 负责审图、画草图、写提示词和验收。生成或补全照片需要可用的 Image 或已配置的本地模型。

[下载 Skill 2026.12.15](https://github.com/yeliannaa/natural-shaping/releases/download/skill-2026.12.15/natural-shaping-skill-20261215.zip)，按[发行页](https://github.com/yeliannaa/natural-shaping/releases/tag/skill-2026.12.15)核对 SHA-256。解压后把 `natural-shaping` 文件夹完整放进项目的 `.agents/skills/`。在项目中开新对话，附原片并发送下面这句话。

> $natural-shaping 做一版高 P。把脸从暗处提亮，保留眼型和握杖的手。法杖贴边时先画出扩图和裁切范围，等我选好再修。另存到成片目录。

[安装命令与返修示例](https://yeliannaa.github.io/natural-shaping/first-photo.html) · [工具依赖](natural-shaping/references/portability.md) · [Skill 入口](natural-shaping/SKILL.md)

**用 Windows 试光色**　一键试修需要登录 Codex。下载 [工作台 0.13.1 预览版](https://github.com/yeliannaa/natural-shaping/releases/tag/desktop-v0.13.1-pc0.23.1) 和 [官方 PhotoCraft 0.23.1](https://github.com/storytold/photocraft/releases/tag/v0.23.1)。只解压工作台，运行 `开始试修.cmd`，选择官方 ZIP。升级先备份用户数据。[看实机步骤](https://yeliannaa.github.io/natural-shaping/photocraft.html) · [构建与回退](photocraft/README.md)

使用云端工具前，请确认可以发送这张照片及所选裁片。

[12 张成片与认可范围](natural-shaping/assets/examples/README.md) · [审美参考](natural-shaping/references/aesthetic-reference/README.md) · [高 P 实测参数](natural-shaping/references/highp-controls.md) · [校验与维护](docs/README.md)
