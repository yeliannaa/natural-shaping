# PhotoCraft 版本探测与选路

Windows 上运行 [版本探测脚本](../scripts/Find-PhotoCraft.ps1)。脚本读取准备程序登记的便捷包，核对版本和运行文件，再查询核心实际能力。可用 `-PhotoCraftPath` 或 `-PhotoCraftVersion` 指定本次要配合的 PhotoCraft，或用 `-Bundle` 指定已选定的便捷包。用 `-RequiredOperation` 验证任务需要的操作。

- `ready` 时，先读探测返回的 `skill`。使用它返回的绝对核心路径执行文件任务，使用配套启动入口处理未保存画布和原生交互。内置 Image 由当前会话调用，并经包内核心交回生成的 PNG。
- `choose-host` 时根据本次指定的版本或路径再次探测。无匹配版本或缺少操作时，沿已获许可的其他工具路线完成适用部分。用户指定了 PhotoCraft 时说明当前版本限制。

本轮判断以实际文件和返回的操作列表为准。探测不会下载、安装软件或上传图片。

## 一键试修

在 PhotoCraft 的「快速修图」页选择照片，可选填一句要求，再点「生成预览」。视觉分析由已登录的 Codex 处理，首版由 PhotoCraft 在本机渲染。局部候选适合时在后台尝试，通过对位才提供另一版。

代理已获得这张照片的一键试修授权时，用 `-RequiredOperation one_click_preview` 探测。向匹配核心的 `request` 发送 `op=one_click_preview`、原片绝对路径 `source`、新任务绝对路径 `job`、可选 `instruction` 和 `authorize_ai=true`。用返回的全图和局部对照交付首版预览，另存前请用户选择。
