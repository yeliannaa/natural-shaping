# 自然美型工作台

[Windows 便捷包](https://github.com/yeliannaa/natural-shaping/releases/tag/desktop-v0.12.0-pc0.23.1) · [用户快速开始](https://yeliannaa.github.io/natural-shaping/photocraft.html) · [构建指引](BUILD.md)

本目录维护基于 [PhotoCraft v0.23.1](https://github.com/storytold/photocraft/releases/tag/v0.23.1) 的第三方自然美型集成。
Windows v0.12.0 下载包对应[独立核心与界面源码快照](https://github.com/yeliannaa/natural-shaping/tree/photocraft-build-source-v0.12.0)。`main` 上的更新可从源码构建，使用现有安装包时按 `capabilities` 的实际结果选择操作。

## 开发版修图流程

| 想完成的工作 | 如何操作与复核 |
| --- | --- |
| 选取景和确定改动 | 用[草稿复核](docs/draft-review.md)标记主体、动作、光色、场景和五官细节，定好裁框和保护区。 |
| 交接高 P 任务 | 按[交接步骤](skills/photocraft-natural-shaping/references/workflows.md#整图高-p-与局部复核)准备干净输入，在已获授权的工具中生成候选，回到工作台切换整图和局部对照，最后另存。 |
| 保持同组神态 | 用[组照复看](docs/series-review.md)比较原图和入选版。用[人脸预览](docs/face-warp.md)前核对标记、遮挡和唇缘。 |
| 修一处材质或接缝 | [局部回贴](docs/adaptive-patch.md)支持对齐、亮度与色调匹配、边缘过渡和选区覆盖检查。复核发丝、反光与连续纹理后再采用。 |
| 保留高位深母版 | 先[探测解码器](BUILD.md#单独验证开发版核心)，保留输入文件和经回读核验的 16 位母版。后续修图使用 8 位工作副本。 |

工作台发现对照文件校验值变化时会清掉旧预览。Windows 下多个任务同时写同一素材时，遇到短暂读取冲突会限次复核文件类型与内容。不同内容不会覆盖已有素材。

## Windows 便捷包

便捷包包含补丁版 PhotoCraft、独立核心和 Codex Image 回传脚本。首次启动从校验通过的官方 ZIP 接入 CLI。用户可从「自然美型 → 一键试修」生成光色候选，查看全图和局部对照，再另存成片。

- [`natural_shaping/`](natural_shaping/) 提供文件处理核心及命令协议。
- [`modules/natural-shaping-ui/`](modules/natural-shaping-ui/) 实现原生菜单、工作流和交互预览。
- [`integration/`](integration/) 固定上游 PhotoCraft 版本、接口补丁及校验值。
- [`skills/photocraft-natural-shaping/`](skills/photocraft-natural-shaping/) 提供便捷包内的技能入口。
- [安装与使用](docs/photocraft-portable.md) · [模型调用](docs/model-calls.md) · [构建指引](BUILD.md)
