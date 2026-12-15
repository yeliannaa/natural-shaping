# 自然美型工作台

[Windows 便捷包 0.13.0](https://github.com/yeliannaa/natural-shaping/releases/tag/desktop-v0.13.0-pc0.23.1) · [用户快速开始](https://yeliannaa.github.io/natural-shaping/photocraft.html) · [构建指引](BUILD.md)

本目录维护基于 [PhotoCraft v0.23.1](https://github.com/storytold/photocraft/releases/tag/v0.23.1) 的第三方自然美型集成。
Windows 0.13.0 的[核心与界面源码](https://github.com/yeliannaa/natural-shaping/tree/33721a0a9e63a0ae945c95cdc08a0ca3c0a8c03d/photocraft)对应压缩包内的版本清单。若使用旧版或自行构建，请以核心返回的 `capabilities` 为准。

## 修图流程

| 想完成的工作 | 如何操作与复核 |
| --- | --- |
| 选取景和确定改动 | 用[草稿复核](docs/draft-review.md)标记主体、动作、光色、场景和五官细节，定好裁框和保护区。 |
| 交接高 P 任务 | 按[交接步骤](skills/photocraft-natural-shaping/references/workflows.md#整图高-p-与局部复核)准备干净输入，在已获授权的工具中生成候选，回到工作台切换整图和局部对照，最后另存。 |
| 保持同组神态 | 用[组照复看](docs/series-review.md)比较原图和入选版。用[人脸预览](docs/face-warp.md)前核对标记、遮挡和唇缘。 |
| 修一处材质或接缝 | [局部回贴](docs/adaptive-patch.md)支持对齐、亮度与色调匹配、边缘过渡和选区覆盖检查。复核发丝、反光与连续纹理后再采用。 |
| 保留高位深母版 | 先[探测解码器](BUILD.md#单独验证开发版核心)，保留输入文件和经回读核验的 16 位母版。后续修图使用 8 位工作副本。 |

工作台发现对照文件校验值变化时会清掉旧预览。Windows 下多个任务同时写同一素材时，遇到短暂读取冲突会限次复核文件类型与内容。不同内容不会覆盖已有素材。

## Windows 便捷包

便捷包包含补丁版 PhotoCraft、独立核心和 Codex Image 回传脚本。首次启动从校验通过的官方 ZIP 接入 CLI。用户可从「自然美型 → 快速修图 → 一键试修」生成光色候选，查看全图和局部对照，再另存成片。

切到「整图高 P」可导入原片、草图和方案 JSON，准备好裁片与提示词，再用已授权的 Image 生成候选。选回候选后，检查保护区和对照图再导出。

升级前退出旧版，备份数据目录。把新版解压到旧版旁边，可复用已下载的 PhotoCraft v0.23.1 官方 ZIP。[保留的 0.12.0 版本](https://github.com/yeliannaa/natural-shaping/releases/tag/desktop-v0.12.0-pc0.23.1)可用于回退。

- [`natural_shaping/`](natural_shaping/) 提供文件处理核心及命令协议。
- [`modules/natural-shaping-ui/`](modules/natural-shaping-ui/) 实现原生菜单、工作流和交互预览。
- [`integration/`](integration/) 固定上游 PhotoCraft 版本、接口补丁及校验值。
- [`skills/photocraft-natural-shaping/`](skills/photocraft-natural-shaping/) 提供便捷包内的技能入口。
- [安装与使用](docs/photocraft-portable.md) · [模型调用](docs/model-calls.md) · [构建指引](BUILD.md)
