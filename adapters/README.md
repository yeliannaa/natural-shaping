# PhotoCraft 适配边界

`photocraft.py` 是独立的文件交付适配器。自然美型核心负责项目、版本、候选与蒙版；适配器只负责调用 PhotoCraft 生成并检查分层 PSD。它不连接正在打开的桌面会话，不调用 Photoshop、Qwen 或云端生图。

## Python 接口

```python
from adapters.photocraft import export_layered

result = export_layered(
    cli=configured_cli_path,
    base_png=version_base_path,
    patch_png=full_canvas_rgba_patch_path,  # 可省略，省略时仅导出母版
    output_dir=new_version_bundle_dir,     # 必须尚不存在
    patch_name="袖口修补",
    timeout=60,                            # 每条 RPC 的最长秒数
    cancel_event=None,                     # 可传 threading.Event
)
```

输入契约：

- 母版为归一化后的、不透明 8 位 RGB/RGBA PNG。
- 局部补丁为与母版相同画布尺寸的 8 位 RGBA PNG；有效蒙版已包含在 alpha 中。
- 采用 100% 大小及画布中心定位，补丁像素与母版像素一一对应。不会自动适配、裁切、拉伸或猜测位置。
- 16 位、调色板 PNG、半透明母版会明确拒绝，不隐式降位或拍平。此边界与核心的归一化、色彩处理职责分开。

成功后输出目录只含：

```text
<new_version_bundle_dir>/
├ result.psd       # 稳定母版 + 可选局部修复智能对象
├ result.png       # 实际全分辨率渲染
└ adapter.json     # 输入/EXE/输出 hash、图层树、尺寸、像素检查
```

返回值包含 `output_dir`、`psd_path`、`png_path` 及 `adapter.json` 的全部字段。适配器本身不把技术通过记录成用户认可，也不记录训练授权。

项目交付使用更高一层的入口：

```python
from adapters.photocraft import export_project

result = export_project(
    project, version_id, new_delivery_directory, configured_cli_path,
    require_accepted=True,
)
```

`project` 可为核心 `Project` 实例或项目目录。该入口通过核心 `version_snapshot` 读取并检查确切版本，再以该版本的母版和补丁导出。交付前重新检查该版本的完整性与验收状态；若期间撤回认可，不发布目录。输出另含 `manifest.json`，记录项目及版本 ID、源与母版 hash、审核与风险检查，不自动继承训练授权。`require_accepted=False` 可明确导出技术通过的候选，manifest 标记为 `candidate`。

## JSON 子进程入口

UTF-8 请求文件：

```json
{
  "operation": "export_layered",
  "cli": "<configured photocraft-cli executable>",
  "base_png": "<normalized master PNG>",
  "patch_png": "<same-canvas effective RGBA patch>",
  "output_dir": "<new output bundle directory>",
  "patch_name": "局部修复",
  "timeout": 60
}
```

在项目根目录执行 `python -m adapters.photocraft --request request.json`。也支持 `operation=export_project`，使用上面项目入口的同名参数。标准输出仅返回一条 JSON；成功退出码为 0，失败为 1。错误返回 `ok=false`、`error`、`type`。进程调用不经过 shell，不把密钥或用户配置拼接到命令字符串中。

## 隔离、交付与检查

每次导出启动一个自有的 `photocraft-cli serve`，读写 capability 限定到本次 staging 目录，配置也隔离到该目录。原始输入只复制，不保存回原件。桌面正在打开的文档不会进入此会话。

逐条执行命令，失败后不重发编辑，也不依赖 PhotoCraft `batch` 的事务性。先生成 PSD 与 PNG，再用新文档重开 PSD，检查：

1. 两次图层树、画布宽高及 8 位深度正确。
2. 实际合成与标准 alpha 合成的 RGBA8 最大误差不超过 1。
3. PSD 重开渲染与第一次渲染的 RGBA8 最大误差不超过 1。
4. 补丁 alpha 恰为 0 的区域，PNG 与母版的原始 RGBA8 差值严格为 0。
5. 实际 PNG 及 PSD 重开后的 ICC 配置字节与母版一致；母版与补丁的 ICC 不同则要求先在核心显式转换。

PNG 使用 `doc.save` 全尺寸导出，而非有 2048 像素限制的 `doc.render` 预览接口。检查通过、临时源文件和日志清理后，才将同父目录 staging 改名为新的交付目录。正常失败、超时或取消均删除 staging，并终止本次自建 CLI；不结束用户的 PhotoCraft 实例。突然断电或父进程被强杀可能遗留 `.natural-shaping-export-*` 暂存目录，但不会将其标记为交付结果。

## 验证

普通协议测试无需安装 PhotoCraft：

```text
python -m unittest discover -s tests -p test_photocraft_adapter.py -v
```

设置 `PHOTOCRAFT_CLI` 为实际 EXE 路径后，同一命令额外执行真实引擎测试。2026-10-22 在 PhotoCraft 0.11.1 下 **13/13** 通过，包括：

- 2113 像素长边的实际全尺寸导出、智能对象补丁、中文图层名称与 PSD 重开。
- 蒙版外 RGBA 零差、源文件 hash 保持不变。
- 纯母版交付、注入验收失败后无交付目录及无 staging。
- 带 sRGB ICC 的母版和补丁导出后，PNG 及 PSD 重开均保留该配置。
- 项目候选和终稿分开标记，终稿关联确切版本；期间撤回认可会阻止交付。
- 协议超时、运行中取消、错误 JSON、错位回复 ID、不覆盖已有交付。
- 拒绝隐式转换 16 位输入、拒绝不匹配画布和不合约的透明度。

升级 PhotoCraft 时，先在新版本上运行这些测试；命令或图层树变化集中修改本适配器，不影响核心的项目和版本模型。
