# 组照复看

在 `photocraft` 目录用项目 Python 与 Pillow 生成本地 HTML。用方向键换组、空格对照、「原尺寸」打开文件。焦点在控件时空格操作控件。此独立脚本只展示，不改工程或写偏好。

```powershell
python -B -X utf8 scripts/series_review.py path/to/plan.json path/to/review.html
```

## 从已有草图准备

每组 2–6 张，每张含原图共 2–5 阶段。沿用首版就重复引用文件。`cue` 写该图独有的表情、动作或光线。沿用[草图](draft-review.md)转正后的左、上、宽、高、标签和类型。`portrait` 框留发际、嘴角和相邻遮挡。

```json
{
  "title": "窗边两张",
  "groups": [{
    "title": "侧坐和回头",
    "note": "先按原片看视线，再比两张的眼睑和窗光。",
    "stages": ["原片", "首版", "入选"],
    "items": [
      {
        "id": "01",
        "cue": "视线越过左肩，近眼上睑盖住瞳孔上沿。",
        "source": "01.jpg",
        "versions": ["first01.png", "first01.png"],
        "same_frame": true,
        "regions": [[105, 81, 123, 142, "脸与发丝", "portrait"]]
      },
      {
        "id": "02",
        "cue": "抿唇，窗边发梢偏暖，肩背与窗框分离。",
        "source": "02.jpg",
        "versions": ["first02.png", "keep02.png"],
        "same_frame": true,
        "regions": [[152, 102, 138, 160, "脸与肩", "portrait"]]
      }
    ]
  }]
}
```

- 核实同取景才设 `same_frame: true`。缺标记、主体框非唯一或比例不合时整组只看全图。约两像素的取整容差识别不了等比重裁或人物位移。
- 各版沿原稿位置查看。眼睛变圆时先查眼白、睫缘和妆色，再切回整图核手、物件、景深与光色。
- 可信本机静态 PNG、JPEG 或 WebP，单张最多 2400 万像素。文件名可换 `{"path":"01.jpg","sha256":"<64位摘要>"}`。生成核摘要，打开只复查解码和尺寸。同尺寸换图后重新生成。
- 路径相对计划。HTML 不嵌原图，保留同盘相对位置。`gallery` 可连本地索引锚点。已有同名异内容页面不会被覆盖。
