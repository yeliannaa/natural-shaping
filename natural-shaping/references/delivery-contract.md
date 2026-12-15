# 将验收绑定到实际交付文件

复杂合成、扩图回裁或发生错版时，用任务 manifest 的 `delivery` 或单独一份 `delivery.json`。记录相对路径、实际 SHA-256 与宽高。`source` 是锁定母稿，`composite` 是对齐且处理好尺寸和颜色的工作画布，`export` 是实际交付。用过供体才填 `candidate`。

路径相对记录文件，可含 `../`。母稿按 `source_origin` 原尺寸放置。裁框和责任矩形都是工作画布上的整数 `[left,top,right,bottom]`，右下不含。交付大小等于裁框大小。先完成缩放和对位，复杂变换另留在 runtime 记录中。

## 记录示例

```json
{
  "schema_version": 1,
  "files": {
    "source": {"path": "source.png", "sha256": "<actual-source-sha256>", "size": [1000, 1400]},
    "composite": {"path": "work/composite.png", "sha256": "<actual-composite-sha256>", "size": [1200, 1500]},
    "export": {"path": "final.png", "sha256": "<actual-export-sha256>", "size": [1100, 1400]}
  },
  "mapping": {
    "canvas_size": [1200, 1500],
    "source_origin": [0, 100],
    "delivery_crop": [0, 100, 1100, 1500],
    "export_crop_check": "exact_png"
  },
  "responsibilities": [{"id": "prop", "rect": [800, 100, 1200, 600]}],
  "protections": [
    {"id": "outside", "type": "exact_pixels", "scope": "outside_responsibilities"},
    {"id": "face", "type": "semantic", "rect": [300, 250, 600, 650]}
  ],
  "visual_review": {
    "kind": "manual_visual",
    "export_sha256": "<same-actual-export-sha256>",
    "binding_sha256": "<fingerprint-after-files-and-regions-are-fixed>",
    "views": ["fit", "native", "context"],
    "gates": {"goal": "pass", "structure": "pass", "finish": "pass"},
    "protection_results": {"face": {"status": "pass", "note": "记录本次实际看到的脸部、妆色与连接关系。"}}
  }
}
```

## 检查顺序

固定文件、责任范围和保护项。先取绑定指纹。

```text
python scripts/verify_retouch_delivery.py path/to/task.json --print-binding
```

`binding_ready` 表示可登记。打开实际导出，看全图 `fit`、原尺寸 `native`、两端和邻接结构 `context`。将目标收益 `goal`、身份与结构 `structure`、融合与接缝 `finish` 的实见结论填入 `visual_review`，再查绑定。

```text
python scripts/verify_retouch_delivery.py path/to/task.json
```

成功为 `mechanical_checks_passed`，失败退出码 1。文件内容、尺寸、映射、责任或保护定义改变后须重看。只变相对路径不失效。脚本只读，`manual_visual` 由看图者填写，用户认可另记。

## 保护项与裁框

- `exact_pixels / outside_responsibilities` 查母稿与交付框重叠区内、责任矩形并集以外的全部像素。空集拒绝，新扩边没有原像素可比。`roi` 另查完全落在重叠区内的 `rect`。
- 像素精确保护和 `mapping.export_crop_check=exact_png` 只用同坐标、同颜色表示的原生 8-bit PNG。核 IHDR、ICC、方向、透明声明与全部通道，模式须匹配 L、LA、RGB 或 RGBA。后者比较合成稿裁框与导出。
- JPEG 和高位深用 `binding_only` 绑定文件、尺寸与映射，不能证明裁框像素来源。另查[原生 PNG](../scripts/verify_native_png.ps1)。授权调光或形变可只用 `geometry` 或 `semantic`。填交付可见的工作区矩形，按 ID 在 `protection_results` 写现场观察。

在仓库根目录跑合成测试，只验证脚本行为。

```text
python -B -m unittest discover -s tests -p test_retouch_delivery.py -v
```
