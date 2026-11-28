# 自然美型工作台

[Windows 便捷包](https://github.com/yeliannaa/natural-shaping/releases/tag/desktop-v0.12.0-pc0.23.1) · [用户快速开始](https://yeliannaa.github.io/natural-shaping/photocraft.html) · [构建指引](BUILD.md)

本目录维护基于 [PhotoCraft v0.23.1](https://github.com/storytold/photocraft/releases/tag/v0.23.1) 的第三方自然美型集成。
本次发行的独立核心与界面源码见 [版本快照 `photocraft-build-source-v0.12.0`](https://github.com/yeliannaa/natural-shaping/tree/photocraft-build-source-v0.12.0)。

便捷包包含补丁版 PhotoCraft、独立核心和 Codex Image 回传脚本。首次启动从校验通过的官方 ZIP 接入 CLI。用户可从「自然美型 → 一键试修」生成光色候选，查看全图和局部对照，再另存成片。

- [`natural_shaping/`](natural_shaping/) 提供文件处理核心及命令协议。
- [`modules/natural-shaping-ui/`](modules/natural-shaping-ui/) 实现原生菜单、工作流和交互预览。
- [`integration/`](integration/) 固定上游 PhotoCraft 版本、接口补丁及校验值。
- [`skills/photocraft-natural-shaping/`](skills/photocraft-natural-shaping/) 提供便捷包内的技能入口。
- [安装与使用](docs/photocraft-portable.md) · [模型调用](docs/model-calls.md) · [构建指引](BUILD.md)
