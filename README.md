# 自然美型 · Cos 精修

用 Codex 看原片、选草图。自然档保留原妆和神态，高 P 重设妆面、比例与光线。

[**作品**](https://yeliannaa.github.io/natural-shaping/) · [**安装 Skill**](#安装与使用) · [**Windows 版**](https://yeliannaa.github.io/natural-shaping/photocraft.html) · [**技术原理**](https://yeliannaa.github.io/natural-shaping/principles.html)

<table>
<tr><th>瑶 · 修前</th><th>高 P · 修后</th></tr>
<tr>
<td><a href="docs/assets/yao-highp-wide-whole-before.jpg"><img width="420" src="docs/assets/yao-highp-wide-whole-before.jpg" alt="人物背光，白发和脸部落在暗处"></a></td>
<td><a href="docs/assets/yao-highp-wide-whole-after.jpg"><img width="420" src="docs/assets/yao-highp-wide-whole-after.jpg" alt="脸部提亮，前景手仍虚焦，握杖手清晰"></a></td>
</tr>
</table>

内置 Image 提亮人物，Photoshop 对齐合成。前景的手保持虚焦，握杖的手和眼睛同样清晰。

[放大看发丝和握姿 →](https://yeliannaa.github.io/natural-shaping/highp.html#wide)

## 安装与使用

**用 Codex 精修**　[下载 Skill 2026.12.15](https://github.com/yeliannaa/natural-shaping/releases/download/skill-2026.12.15/natural-shaping-skill-20261215.zip)，按[发行页](https://github.com/yeliannaa/natural-shaping/releases/tag/skill-2026.12.15)核对 SHA-256。解压后把 `natural-shaping` 文件夹完整放进项目的 `.agents/skills/`。在项目中开新对话，附原片并发送下面这句话。

> $natural-shaping 做一版高 P。把脸从暗处提亮，保留眼型和握杖的手。法杖贴边时先画出扩图和裁切范围，等我选好再修。另存到成片目录。

[安装命令与返修示例](https://yeliannaa.github.io/natural-shaping/first-photo.html) · [工具依赖](natural-shaping/references/portability.md) · [Skill 入口](natural-shaping/SKILL.md)

**用 Windows 试光色**　下载 [工作台 0.13.1 预览版](https://github.com/yeliannaa/natural-shaping/releases/tag/desktop-v0.13.1-pc0.23.1) 和 [官方 PhotoCraft 0.23.1](https://github.com/storytold/photocraft/releases/tag/v0.23.1)。只解压工作台，运行 `开始试修.cmd`，选择官方 ZIP。升级先备份用户数据。[看实机步骤](https://yeliannaa.github.io/natural-shaping/photocraft.html) · [构建与回退](photocraft/README.md)

一键试修需要登录 Codex。使用云端前确认照片及裁片的发送权限。实际改图需要可用的编辑工具。

## 从作品看做法

| 想解决的问题 | 看哪里 |
| --- | --- |
| 高 P 后还像本人吗？ | [四组五张对照、草图与署名](docs/arknights.md) · [保留神态](natural-shaping/references/cos-portrait-decisions.md) |
| 双脚贴边，怎么裁？ | [狩司司两张修前草图](https://yeliannaa.github.io/natural-shaping/shousisi.html) |
| 补完遮挡，怎么查穿帮？ | [蕾姆的手腕](docs/rem.md) · [宫本樱的衣带](docs/sakura.md) · [三人合照](docs/group.md) |
| 怎样只动指定区域？ | [拖动蒙版看像素变化](https://yeliannaa.github.io/natural-shaping/principles.html#mask) · [回贴实现](photocraft/natural_shaping/highp.py) |

[12 张成片与认可范围](natural-shaping/assets/examples/README.md) · [审美参考](natural-shaping/references/aesthetic-reference/README.md) · [高 P 实测参数](natural-shaping/references/highp-controls.md) · [校验与维护](docs/README.md)
