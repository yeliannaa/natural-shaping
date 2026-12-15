# 模型入口与数据去向

在「自然美型 → 模型与任务」选择已确认的项目、任务、入口和提示词。先确认图片与裁片获准发送。

| 入口 | 配置及执行 |
| --- | --- |
| 本地 Qwen | ncnn/Vulkan 程序、模型目录、GPU、步数、CFG、种子，可选 LoRA。本机推理，临时补网格边界后裁回。 |
| 云端 Image API | 将编辑图片与提示词发往指定地址。填模型、尺寸、质量和密钥环境变量名。服务须兼容[OpenAI 图片编辑协议](https://developers.openai.com/api/reference/resources/images/methods/edit)。配置只存变量名，不能用 ChatGPT 登录态代替密钥。 |
| Codex 内置 Image | 开启桥接，导出任务，交给能读该目录的 Codex 会话。等待领取时尚未生图。 |

[一键试修](photocraft-portable.md)用缩略图分析，本机先渲染光色。获授权的真人小修可将必要裁片交给 Image。

## 扩图或预设交给 Codex

点「复制给 Codex 的 Image 任务」，发给当前会话。按[核心交接](../skills/photocraft-natural-shaping/references/workflows.md#codex-image-交接)取图和回传 PNG。每版分配新路径。候选栏非空时点「载入收到的候选」。也可手选其他入口的结果。

核对输入、输出与母版三种尺寸。比例不符先保留再重审取景，勿强拉或暗裁。用蒙版、羽化和对照复核后采用。若母版已换，旧候选只能回原基础版，或另建对应任务。

## 队列

- 本地和云端直连各可同时跑一个。桥接由 Codex 调度。「游戏优先」会停掉本队列当前 Qwen，暂停本地队列。恢复后按原输入和参数从头运行。云端和其他应用不受影响。
- 取消只影响指定任务。重试另建 ID。每次绑定输入哈希、基础版、提示词和参数。独立 worker 可在关闭界面后继续。重开读持久状态。
- 默认 `models/` 在用户设置旁。迁移保留项目和任务记录，重新指定程序、权重和 LoRA 路径。

## 核心协议

每次请求传 `model_root`。配置用 `model_config_get`、`model_config_save`、`model_probe`。桥接用 `generation_claim` 取限定令牌和输入，成功用 `generation_complete`，失败用 `generation_fail`。取消、过期或重复提交会被拒绝。队列查询不返回领取令牌。
