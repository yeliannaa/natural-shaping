# 自然美型工作台

[**下载 0.13.1**](https://github.com/yeliannaa/natural-shaping/releases/tag/desktop-v0.13.1-pc0.23.1) · [**安装与回退**](docs/photocraft-portable.md) · [**实机演示**](https://yeliannaa.github.io/natural-shaping/photocraft.html) · [**构建**](BUILD.md)

基于 [PhotoCraft 0.23.1](https://github.com/storytold/photocraft/releases/tag/v0.23.1) 的第三方 Windows 工作台。登录 Codex 后可直接试光色。做整图高 P 时，先确认取景和保护区，把候选带回本机复核再导出。

## 只用候选里的一个局部

例如只想补左边的衣纹，同时保住左上角的手。白区采用候选，黑区保留底图，边缘向内过渡。点图可调整选区，观察受影响的像素数。

[![120×100 测试图。左侧选择 80 列并保护左上角 20×20 像素。回贴后区外改动从 4,400 降到 0。](../docs/assets/mask-example.svg)](https://yeliannaa.github.io/natural-shaping/principles.html#mask)

## 按任务查用法

| 想做什么 | 从哪里开始 |
| --- | --- |
| 选裁幅，保住原片中的手和道具 | [标草图](docs/draft-review.md) → [准备高 P 与导出](skills/photocraft-natural-shaping/references/workflows.md#整图高-p-与局部复核) |
| 只修一处接缝、反光或漏选 | [蒙版演示](https://yeliannaa.github.io/natural-shaping/principles.html#mask) → [回贴与验收参数](docs/adaptive-patch.md) |
| 看同组有没有改变眼神或唇形 | [组照复看](docs/series-review.md) · [人脸形变预览](docs/face-warp.md) |
| 导入高位深照片 | [检查解码器](BUILD.md#单独验证开发版核心)，保留 16 位母版，另用 8 位副本修图 |
| 选本地或云端工具 | [三种模型入口与数据去向](docs/model-calls.md) |

## 开发入口

[文件核心](natural_shaping/) · [原生界面](modules/natural-shaping-ui/) · [上游补丁](integration/) · [随包 Skill](skills/photocraft-natural-shaping/SKILL.md) · [PSD 交付](adapters/README.md)

上方 0.13.1 安装包对应[固定源码](https://github.com/yeliannaa/natural-shaping/tree/2faaae38e103e914b0c31a5c88d944d2aefc72ae/photocraft)。其他构建先查 `capabilities`。
