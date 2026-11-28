"""Explicit soft colour and native-luminance-detail protection for linked light.

The reference is the current stable source, before either global or zone tone.
No semantic detector, denoiser, geometric operation or donor image is involved.
"""

import math

from PIL import Image, ImageFilter, ImageMath

from .errors import WorkflowError
from .images import number
from .presets import recipe_id
from .quality import _rect


MATERIAL_ROLES = {"lips": "唇妆", "eyes": "眼妆", "skin": "皮肤", "hair": "假发与发丝",
                  "lace": "蕾丝花边", "reflective_cloth": "亮面衣料", "cloth": "其他衣料", "other": "其他"}
MAX_MATERIAL_ZONES = 12
MATERIAL_DEFAULTS = {"shape": "ellipse", "feather": 12, "color_preservation": .85,
                     "texture_preservation": .5, "texture_radius": 2.0}
MATERIAL_PRESETS = [
    {"id": "lip-colour", "label": "唇妆保色", "role": "lips", "color_preservation": .9,
     "texture_preservation": .25, "texture_radius": 1.5, "feather": 8, "shape": "ellipse"},
    {"id": "hair-detail", "label": "假发保细节", "role": "hair", "color_preservation": .7,
     "texture_preservation": .55, "texture_radius": 2.0, "feather": 16, "shape": "ellipse"},
    {"id": "lace-detail", "label": "蕾丝保纹理", "role": "lace", "color_preservation": .5,
     "texture_preservation": .8, "texture_radius": 2.0, "feather": 12, "shape": "rect"},
    {"id": "reflective-detail", "label": "亮面保细节", "role": "reflective_cloth", "color_preservation": .65,
     "texture_preservation": .7, "texture_radius": 3.0, "feather": 20, "shape": "ellipse"},
]


def material_zones(value, size):
    if value is None:
        return []
    if not isinstance(value, list) or len(value) > MAX_MATERIAL_ZONES:
        raise WorkflowError("invalid_argument", "Supply at most 12 explicitly located material protection zones.")
    fields = {"id", "role", "rect", *MATERIAL_DEFAULTS}
    result, ids = [], set()
    for raw in value:
        if not isinstance(raw, dict) or set(raw) - fields:
            raise WorkflowError("invalid_argument", "Unknown material protection zone field.")
        key, role = recipe_id(raw.get("id")), raw.get("role")
        if key in ids or not isinstance(role, str) or role not in MATERIAL_ROLES:
            raise WorkflowError("invalid_argument", "Material ids must be distinct and roles must be supported labels.")
        ids.add(key)
        shape = raw.get("shape", MATERIAL_DEFAULTS["shape"])
        if shape not in ("ellipse", "rect"):
            raise WorkflowError("invalid_argument", "A material protection shape must be ellipse or rect.")
        result.append({"id": key, "role": role, "rect": _rect(raw.get("rect"), size), "shape": shape,
            "feather": number(raw.get("feather", MATERIAL_DEFAULTS["feather"]), "material feather", 0, 512),
            "color_preservation": number(raw.get("color_preservation", MATERIAL_DEFAULTS["color_preservation"]), "material color_preservation", 0, 1),
            "texture_preservation": number(raw.get("texture_preservation", MATERIAL_DEFAULTS["texture_preservation"]), "texture_preservation", 0, 1),
            "texture_radius": number(raw.get("texture_radius", MATERIAL_DEFAULTS["texture_radius"]), "texture_radius", .5, 12)})
    return sorted(result, key=lambda item: item["id"])


def _luma(image):
    # Use one documented display-RGB luminance definition throughout the
    # decomposition. These are image-editor values, not linear scene light.
    red, green, blue = [c.convert("F") for c in image.convert("RGB").split()]
    return ImageMath.lambda_eval(lambda e: e["r"] * .299 + e["g"] * .587 + e["b"] * .114,
                                 r=red, g=green, b=blue)


def _residual(image, rect, radius):
    """Source-coordinate residual, with a surrounding blur halo to avoid crop edges."""
    x, y, width, height = rect
    halo = math.ceil(radius * 4) + 2
    left, top = max(0, x - halo), max(0, y - halo)
    right, bottom = min(image.width, x + width + halo), min(image.height, y + height + halo)
    luma = _luma(image.crop((left, top, right, bottom)))
    low = luma.convert("L").filter(ImageFilter.GaussianBlur(radius)).convert("F")
    local = (x-left, y-top, x-left+width, y-top+height)
    return ImageMath.lambda_eval(lambda e: e["y"] - e["low"], y=luma, low=low).crop(local)


def _material_target(source, toned, zone):
    x, y, width, height = zone["rect"]
    box = (x, y, x + width, y + height)
    before, after = source.crop(box), toned.crop(box)
    if before.tobytes() == after.tobytes():
        return after
    reference = [channel.convert("F") for channel in before.convert("RGB").split()]
    channels = [channel.convert("F") for channel in after.convert("RGB").split()]
    source_y, target_y = _luma(before), _luma(after)
    texture = zone["texture_preservation"]
    if texture:
        old_residual, new_residual = (_residual(image, zone["rect"], zone["texture_radius"])
                                      for image in (source, toned))
        target_y = ImageMath.lambda_eval(lambda e: e["y"] + texture * (e["old"] - e["new"]),
                                         y=target_y, old=old_residual, new=new_residual)
    # First retain processed chroma while adjusting the native detail residual.
    delta = ImageMath.lambda_eval(lambda e: e["target"] - e["current"], target=target_y, current=_luma(after))
    detailed = [ImageMath.lambda_eval(lambda e: e["c"] + e["d"], c=c, d=delta) for c in channels]
    # Source chroma is represented by its RGB channel differences. A common
    # offset preserves those differences while following the requested luma.
    offset = ImageMath.lambda_eval(lambda e: e["target"] - e["source"], target=target_y, source=source_y)
    offset = ImageMath.lambda_eval(lambda e: e["min"](e["max"](e["d"], -e["min"](e["r"], e["min"](e["g"], e["b"]))),
        255 - e["max"](e["r"], e["max"](e["g"], e["b"]))), d=offset, r=reference[0], g=reference[1], b=reference[2])
    color = zone["color_preservation"]
    result_channels = [ImageMath.lambda_eval(lambda e: e["new"] * (1-color) + (e["old"] + e["d"]) * color + .5,
                       new=new, old=old, d=offset).convert("L") for new, old in zip(detailed, reference)]
    result = Image.merge("RGB", result_channels).convert("RGBA")
    result.putalpha(before.getchannel("A"))
    result.info = dict(before.info)
    return result


def apply_material_protection(source, toned, zones, weight_factory):
    active = [z for z in zones if z["color_preservation"] or z["texture_preservation"]]
    if not active or source.tobytes() == toned.tobytes():
        return toned.copy()
    totals = [Image.new("F", source.size, 0) for _ in range(3)]
    weights = Image.new("F", source.size, 0)
    for zone in active:
        x, y, width, height = zone["rect"]
        box = (x, y, x+width, y+height)
        before, after = toned.crop(box), _material_target(source, toned, zone)
        weight = weight_factory((width, height), zone["feather"], zone["shape"]).convert("F")
        weight = ImageMath.lambda_eval(lambda e: e["w"] / 255., w=weight)
        weights.paste(ImageMath.lambda_eval(lambda e: e["a"] + e["w"], a=weights.crop(box), w=weight), (x, y))
        for total, old, new in zip(totals, before.convert("RGB").split(), after.convert("RGB").split()):
            total.paste(ImageMath.lambda_eval(lambda e: e["a"] + (e["new"] - e["old"]) * e["w"],
                a=total.crop(box), old=old.convert("F"), new=new.convert("F"), w=weight), (x, y))
    channels = [ImageMath.lambda_eval(lambda e: e["base"] + e["delta"] / e["max"](e["w"], 1) + .5,
                 base=c.convert("F"), delta=d, w=weights).convert("L") for c, d in zip(toned.convert("RGB").split(), totals)]
    result = Image.merge("RGB", channels).convert("RGBA")
    result.putalpha(source.getchannel("A"))
    result.info = dict(source.info)
    return result


def _masked_mean(image, mask):
    # Float histogram means are quantized and can clip a 510-unit channel-
    # difference error. A native F box reduction measures the actual values,
    # selecting the nonzero support exactly as the displayed mask declares.
    support = mask.point([0] + [255] * 255)
    count = support.histogram()[255]
    if not count:
        return None
    weighted = ImageMath.lambda_eval(lambda e: e["v"] * e["support"] / 255.,
                                     v=image.convert("F"), support=support.convert("F"))
    mean = weighted.resize((1, 1), Image.Resampling.BOX).getpixel((0, 0)) * image.width * image.height / count
    return round(mean, 4)


def material_statistics(source, toned, result, zone, mask):
    x, y, width, height = zone["rect"]
    box = (x, y, x+width, y+height)
    mask = mask.crop(box)
    images = {"source": source, "toned": toned, "protected": result}
    stats = {}
    reference = source.crop(box).convert("RGB").split()
    source_residual = _residual(source, zone["rect"], zone["texture_radius"])
    for key, image in images.items():
        local = image.crop(box)
        channels = local.convert("RGB").split()
        rg = ImageMath.lambda_eval(lambda e: abs((e["r"]-e["g"])-(e["sr"]-e["sg"])),
                                  r=channels[0].convert("F"), g=channels[1].convert("F"),
                                  sr=reference[0].convert("F"), sg=reference[1].convert("F"))
        gb = ImageMath.lambda_eval(lambda e: abs((e["g"]-e["b"])-(e["sg"]-e["sb"])),
                                  g=channels[1].convert("F"), b=channels[2].convert("F"),
                                  sg=reference[1].convert("F"), sb=reference[2].convert("F"))
        chroma_error = ImageMath.lambda_eval(lambda e: (e["rg"]+e["gb"]) / 2., rg=rg, gb=gb)
        residual = _residual(image, zone["rect"], zone["texture_radius"])
        error = ImageMath.lambda_eval(lambda e: abs(e["old"]-e["new"]), old=source_residual, new=residual)
        stats[key] = {"mean_luma": _masked_mean(_luma(local), mask),
                      "source_chroma_error": _masked_mean(chroma_error, mask),
                      "source_luma_detail_error": _masked_mean(error, mask)}
    return {"id": zone["id"], "role": zone["role"], "rect": list(zone["rect"]),
            "mask_nonzero_pixels": sum(mask.histogram()[1:]), "metrics": stats,
            "metric_units": "display_rgb_8bit", "visual_acceptance": "uninspected"}
