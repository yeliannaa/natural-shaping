# 高 P 精修

明确选高 P 或更强整图设计时，在[修前草图](composition-and-key-elements.md#高p确认图让设计方向可审阅)标出**缩到整图也能看到的两三处变化**。现场问题和主观设计分列，沿用[本图确认](../SKILL.md#拆解与草图)。

## 整体设计要回答什么

- **神态**　眼睑、面颊和唇缝怎样一起变？保住眼距、瞳量、原有不对称和头向。禁止用参考人的脸替换本人。
- **体态**　从头肩颈沿胸腰髋看至可见腿段。软衣随形，骨点、握点、硬饰和前后遮挡要可信。
- **妆发**　刘海与轮廓一起设计。保留发色分区、美瞳与角色标记。
- **受光**　调整脸身共同的光，分开皮肤、发丝、绒毛和硬件的反光。背景保留现场纵深与动作空间。

## 生成与人工收尾如何分工

| 当前状态 | 下一步 |
| --- | --- |
| 人物、衣装和场光需要一起重设 | 按[实测原词](highp-image-prompts.md)做整图候选。需要指定力度或[双路比较](cos-retouch-engines.md#双后端并行与候选比较)时查[实际控制项](highp-controls.md)。 |
| 整体已稳，脸的力度不足 | 取稳定版完整头脸、框脸假发和颈肩。统一设计五官和表情，再按[裁片映射](cos-retouch-engines.md#局部输入与原生映射)限定融合范围。 |
| 只剩局部色差、反光、发边或接缝 | 用可控编辑工具收尾。若要[放大交付](cos-retouch-engines.md#尺寸与缩放)，先验证等比缩放，再查发丝、蕾丝与珠链。 |

按[三道验收](quality-review.md#三道采用与交付门槛)检查。感觉脸歪先拆[头倾和透视](portrait-beauty.md#脸部美颜不只等于瘦脸)，不通透先拆[场光和妆色](tone-and-edges.md#全局场光与肤色方向)。同组并排看完成度，保留各张的视角和神情。

案例「瑶」的[竖幅](../assets/examples/yao-highp-portrait-final.jpg)与[横幅](../assets/examples/yao-highp-wide-final.jpg)各有修后复盘。看[竖幅光色](../assets/evidence/highp/yao-highp-portrait-analysis-map.png)、[横幅景深](../assets/evidence/highp/yao-highp-wide-analysis-map.png)或[在线对照](https://yeliannaa.github.io/natural-shaping/highp.html)。
