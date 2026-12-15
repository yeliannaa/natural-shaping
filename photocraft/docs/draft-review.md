# 从草图到首版复核

在 `photocraft` 目录运行。人先标原片区域，程序只读排序。省略 `candidate` 可先看分工。

```powershell
python -X utf8 -B scripts/draft_review.py plan.json
```

```json
{
  "source": "source.jpg",
  "candidate": "first.png",
  "same_frame": true,
  "regions": [
    [200,120,155,160,"脸和发际线","portrait"],
    [350,320,100,65,"手腕和桌沿","contact"],
    [400,610,165,45,"右下署名","credit"]
  ]
}
```

路径相对计划文件。框按 EXIF 转正的原图填左、上、宽、高、名称、类型。取景不同填 `same_frame: false`，先解决映射。等比重裁也要主动标出。

| 类型 | 复核 |
| --- | --- |
| portrait、lighting、texture | 缩图看人物与受光，原尺寸看肤质。portrait 可用于[组照复看](series-review.md)。 |
| contact、structure、pose、reflection | 标双手、接点与遮挡，沿完整轮廓查两端。 |
| credit、ink、emblem | 核原字序、星点、印章与残笔。看不清就人工确认。 |

`design` 看整图，`native_first` 优先放大，`context` 看相邻连接。偏离超过 3 个原图像素、高频相关性低于 0.40、亮部衰减或纹理不足会提高优先级。有意压光也会报警，透视变化或重绘时匹配可能失效。

[回贴](adaptive-patch.md)只取实际异常处。不要沿大框切开手指或反光。低清原件会破坏高 P 衣料时保留准确的首版。
