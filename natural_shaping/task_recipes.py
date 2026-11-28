"""Portable, conditional starting points for confirmed photo responsibilities.

Recipes do not measure attractiveness, infer a body ratio or authorize an edit.
The source-based treatment supplies the actual target and editable rectangle.
"""

import copy

from .errors import WorkflowError


KINDS = {"face", "body", "hand", "cord", "prop", "hair", "floor", "edge", "canvas"}
CONDITIONS = {
    "dark_scene": "暗光场照，需要查看全局曝光与局部光线的关系",
    "deep_face_shadow": "刘海遮光或眼窝、鼻唇阴影较深，需要加强补光并联看面颈与妆容",
    "makeup_preserve": "保留现有妆容层次、唇色与人物辨识特征",
    "expression_stiff": "表情需要眼睛、面颊与嘴角联动评估",
    "hair_flyaways": "有明显杂毛，保留自然细发与假发外轮廓",
    "connected_structure": "腕袖、衣带、手与道具等连接需要完整上下文",
    "dirty_floor": "地面有污点，需要保持接触阴影与透视线",
    "mixed_light": "场景存在混合光，检查面颈手与环境方向是否一致",
    "detail_sensitive": "蕾丝、网格、饰品或精细纹理需要原尺寸复核",
}


def _recipe(key, label, styles, kinds, guidance, risks, *, requires=(), parameters=None, priority=10):
    return {"id": key, "label": label, "styles": styles, "kinds": kinds,
            "requires": list(requires), "guidance": guidance, "risks": risks,
            "parameters": parameters, "native_preview": parameters is not None,
            "priority": priority, "editable_parameters": list(parameters or {}),
            "automatic_aesthetic_score": False, "fixed_body_ratios": False,
            "responsibility_shape": "ellipse" if key in {"dark-face-fill", "deep-shadow-face-fill"} else "rect",
            "feather_fraction": .18 if key in {"dark-face-fill", "deep-shadow-face-fill"} else .02 if "hair" in kinds else .03 if any(item in kinds for item in ("hand", "cord", "prop", "edge")) else .05,
            "feather_limit": 192 if key in {"dark-face-fill", "deep-shadow-face-fill"} else 24 if "hair" in kinds else 32 if any(item in kinds for item in ("hand", "cord", "prop", "edge")) else 64}


RECIPES = [
    _recipe("dark-scene-global", "暗光整图补光起点", ["natural", "highp"], ["canvas"],
        "从整图平衡人物与环境曝光，保留主光方向、明暗层次和场地存在感；确认目标须覆盖整幅。",
        ["抬暗部可能放大噪点或使背景发灰。", "肤色、白衣高光、发丝和黑色衣料都要复核。"],
        requires=("dark_scene",), priority=0,
        parameters={"exposure": .18, "shadows": .16, "highlights": -.08, "saturation": -.02}),
    _recipe("dark-face-fill", "暗光面部补光起点", ["natural", "highp"], ["face"],
        "只补充已确认脸部责任区的光线；结合完整头颈肩判断过渡，不把局部脸亮度当成全局通透。",
        ["矩形责任区边缘可能出现明暗接缝。", "面颈手可能出现色差；眼妆与唇色不可被补光冲淡。"],
        requires=("dark_scene",), priority=0,
        parameters={"exposure": .14, "shadows": .12, "highlights": -.06}),
    _recipe("deep-shadow-face-fill", "面部深阴影补光起点", ["natural", "highp"], ["face"],
        "明确存在刘海遮光、眼窝或鼻唇较深阴影时，加强已确认脸部责任区的补光；结合完整面颈、妆容与衣料查看过渡。",
        ["加强补光可能使深阴影噪点更明显或削弱妆容层次。", "局部改善不能替代面颈光色与全局曝光的复核。"],
        requires=("dark_scene", "deep_face_shadow"), priority=-1,
        parameters={"exposure": .48, "shadows": .34, "highlights": -.10}),
    _recipe("natural-face-design", "自然脸部设计", ["natural"], ["face"],
        "按确认目标协调整体脸型、五官、妆容与表情；保留人物辨识特征。表情变化同时检查眼睛、面颊、鼻唇沟与嘴角。",
        ["仅压两颊会造成瘦脸不自然。", "过度美白、磨皮或去红可能抹掉妆容和表情层次。"]),
    _recipe("highp-face-design", "高P脸部设计", ["highp"], ["face"],
        "在已确认范围内更明确地协调脸型、五官、妆容和表情，保持轴线与肌肉联动，避免局部拼接感。",
        ["力度加大后更容易改变人物辨识特征。", "脸部设计需要同时查看头颈比例与全身视觉重心。"]),
    _recipe("highp-whole-design", "高P整图设计", ["highp"], ["canvas"],
        "依据确认计划统筹人物美型、发衣、姿态、全局光色与场景氛围；变化服从同一画面设计。",
        ["整图生成可能减少妆造、衣纹、饰件和道具细节。", "不要用脸部成功替代全图结构与细节验收。"]),
    _recipe("whole-photo-design", "整图光色与场景协调", ["natural"], ["canvas"],
        "按确认目标协调全局光色、背景深度和主体存在感，保留真实场地关系与人物原有辨识特征。",
        ["路人全部清空可能使背景空旷失真。", "暗背景不能无依据变为纯黑。"]),
    _recipe("hair-flyaway-cleanup", "适量杂毛整理", ["natural", "highp"], ["hair"],
        "清理明确扰乱轮廓、跨越脸部或饰件的杂毛，保留少量自然细发、发束走向和猫耳等发饰结构。",
        ["轮廓清得过净会像剪纸。", "不要将发丝与发饰、线绳混为一类擦除。"]),
    _recipe("wrist-cuff-continuity", "手背腕袖与连接", ["natural", "highp"], ["hand", "cord"],
        "结合完整手背、手腕、袖口和所握物，重建可信的遮挡与连续过渡；花边应贴合衣袖而非直接粘在手上。",
        ["局部看似完整仍可能接不上前臂或袖口。", "手指数量、抓握、衣带成对关系与受力方向都要查看。"]),
    _recipe("prop-structure", "道具结构与透视", ["natural", "highp"], ["prop"],
        "依据完整道具上下文检查正反面、中心轴、曲率、连接长度和透视；允许自然出框，按确认范围补全局部。",
        ["窄裁片可能使模型误判整体形状。", "球拍网线、法杖细管与成对饰件容易生成弯曲或比例错误。"]),
    _recipe("floor-contact-cleanup", "地面与接触关系", ["natural", "highp"], ["floor"],
        "去除确认范围内的明显脏点和杂物，保留地板方向、拼缝、鞋袜边缘和人体接触阴影。",
        ["重复纹理、错位拼缝或消失的接触阴影会暴露修补。", "不得移动地面线来迁就人物轮廓。"]),
    _recipe("body-coherence", "身形与衣装协调", ["natural", "highp"], ["body"],
        "只按确认的身形和衣装目标调整，结合姿态、关节、布料受力和全身视觉重心判断，不套固定身体比例。",
        ["局部收腰或拉腿可能破坏衣纹、骨点与环境线。", "遮挡变化不能替代实际轮廓改善。"]),
    _recipe("edge-seam-cleanup", "轮廓与接缝整理", ["natural", "highp"], ["edge"],
        "在确认的轮廓责任区整理毛边、色边与回贴接缝，保留前后景关系、边缘锐度及材质差异。",
        ["过度羽化会形成主体周围的噪点圈或光晕。", "不能用大范围虚化掩盖结构错误。"]),
]

RELEVANT_CONDITIONS = {
    "dark-scene-global": {"dark_scene", "mixed_light", "detail_sensitive"},
    "dark-face-fill": {"dark_scene", "mixed_light", "makeup_preserve", "expression_stiff", "detail_sensitive"},
    "deep-shadow-face-fill": {"dark_scene", "deep_face_shadow", "mixed_light", "makeup_preserve", "expression_stiff", "detail_sensitive"},
    "natural-face-design": {"dark_scene", "mixed_light", "makeup_preserve", "expression_stiff", "detail_sensitive"},
    "highp-face-design": {"dark_scene", "mixed_light", "makeup_preserve", "expression_stiff", "detail_sensitive"},
    "highp-whole-design": set(CONDITIONS), "whole-photo-design": set(CONDITIONS),
    "hair-flyaway-cleanup": {"hair_flyaways", "detail_sensitive"},
    "wrist-cuff-continuity": {"connected_structure", "detail_sensitive", "mixed_light"},
    "prop-structure": {"connected_structure", "detail_sensitive"},
    "floor-contact-cleanup": {"dirty_floor", "detail_sensitive", "dark_scene", "mixed_light"},
    "body-coherence": {"connected_structure", "detail_sensitive", "mixed_light"},
    "edge-seam-cleanup": {"detail_sensitive", "hair_flyaways", "mixed_light"},
}


def normalize_conditions(value=None):
    if value is None:
        return []
    if (not isinstance(value, list) or len(value) > len(CONDITIONS)
            or any(not isinstance(item, str) or item not in CONDITIONS for item in value)
            or len(set(value)) != len(value)):
        raise WorkflowError("invalid_argument", "conditions must contain distinct supported condition ids.")
    return sorted(value)


def select_recipes(style="natural", kind=None, conditions=None):
    if not isinstance(style, str) or style not in {"natural", "highp"} or (kind is not None and (not isinstance(kind, str) or kind not in KINDS)):
        raise WorkflowError("invalid_argument", "Choose natural/highp and a supported objective kind.")
    conditions = normalize_conditions(conditions)
    result = []
    for recipe in sorted(RECIPES, key=lambda item: (0 if style == "highp" and item["id"].startswith("highp-") else 1,
                                                  item["priority"], RECIPES.index(item))):
        if (style not in recipe["styles"] or (kind is not None and kind not in recipe["kinds"])
                or not set(recipe["requires"]).issubset(conditions)):
            continue
        item = copy.deepcopy(recipe)
        item.pop("priority")
        item["matched_conditions"] = [key for key in conditions if key in RELEVANT_CONDITIONS[item["id"]]]
        item["condition_guidance"] = [CONDITIONS[key] for key in item["matched_conditions"]]
        item["reason"] = ("已明确选择" + ("高P" if style == "highp" else "自然美型")
            + "；目标类型为" + (kind or "待选择")
            + ("；适用条件：" + "、".join(item["condition_guidance"]) if item["matched_conditions"] else "；按确认的责任区和目标执行。"))
        result.append(item)
    return result
