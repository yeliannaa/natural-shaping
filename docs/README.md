# 案例与教程

[作品首页](https://yeliannaa.github.io/natural-shaping/) · [草图与成片复核](https://yeliannaa.github.io/natural-shaping/sketches.html) · [技术原理](https://yeliannaa.github.io/natural-shaping/principles.html) · [安装 Skill](https://yeliannaa.github.io/natural-shaping/first-photo.html) · [Windows 试修](https://yeliannaa.github.io/natural-shaping/photocraft.html)

GitHub Pages 从 `main` 的 `docs/` 发布。离线可直接打开 `index.html`。GitHub 图文版有[四组高 P](arknights.md)、[瑶](highp.md)、[蕾姆](rem.md)、[三人合照](group.md)和[宫本樱](sakura.md)。

流程变更时，同步核对 [README 流程图](assets/retouch-flow.svg) 和[分步说明](https://yeliannaa.github.io/natural-shaping/principles.html#workflow)。草图保留原始标注，后续发现的错误写在成片复核处。

## 换图

- 代表作按修前、成片、当时的草图和事后复盘成套维护。核对授权、署名和裁幅。试修演示的许可见各自页面。
- 大图链接和 `src` 指向展示原件。换图时同步更新 `srcset` 的等比 WebP 预览，或移除该属性。瑶的整图长边最多 1600 像素，单侧细节最多 1040，竖幅去掉底部账号区。尺寸见[展示清单](assets/highp-showcase.json)。
- 瑶的分析图和狩司司的修前草图应与技能包里的对应文件一致。新增主页或案例页时更新 `sitemap.xml` 和站内入口。
- 在[成片目录](../natural-shaping/assets/examples/index.json)登记版本和认可范围。运行 `python -B tools/sync_example_status.py --write` 同步标签，替换图片后另行复核。修改技能内容后更新[包清单](../natural-shaping/package-manifest.json)。

## 校验

在仓库根目录用 Python 3.11+ 和 Pillow 执行。PNG 行为测试另需 PowerShell。

```sh
python -B tools/sync_example_status.py
python -B tools/check_site.py
python -B natural-shaping/scripts/validate_portable.py
python -B -m unittest discover -s tests -v
```

再用手机和桌面浏览器检查并排对照、放大、复制、蒙版演示和无脚本阅读。工作台另按[构建指南](../photocraft/BUILD.md)测试。
