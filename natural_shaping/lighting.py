"""One-source global and explicitly located regional light/colour finishing.

Zone controls are increments on the same global result. Overlaps are averaged,
never stacked; hard protection remains exact. No semantic detection or model
invocation is implied by a zone's descriptive role.
"""

import copy
import hashlib
import inspect
import math

from PIL import Image, ImageChops, ImageDraw, ImageMath

from .errors import WorkflowError
from .execution import Execution
from .images import _inward_feather, composite_patch, image_asset, load_image, number
from .material_protection import (MATERIAL_DEFAULTS, MATERIAL_PRESETS, MATERIAL_ROLES, MAX_MATERIAL_ZONES,
    apply_material_protection, material_statistics, material_zones as _material_zones)
from .presets import recipe_id
from .quality import Quality, _rect
from .retouch import BOUNDS, DEFAULTS, Retouch, _maximum_difference, _parameters, _stats, _tone
from .storage import project_lock, safe_path, verify_asset


OPERATIONS = {"lighting_defaults", "lighting_preview"}
ROLES = {"face": "脸部", "neck": "颈肩", "skin": "皮肤", "hand": "手部",
         "cloth": "服装", "background": "背景", "other": "其他"}
MAX_ZONES = 12
PRESETS = [
    {"id": "neutral", "label": "中性校准", "global_parameters": dict(DEFAULTS),
     "zone_parameters": dict(DEFAULTS)},
    {"id": "linked-gentle", "label": "整体轻柔提亮", "global_parameters":
     {**DEFAULTS, "exposure": .32, "shadows": .24, "highlights": -.10, "saturation": -.03},
     "zone_parameters": {**DEFAULTS, "exposure": .08, "shadows": .08}},
    {"id": "linked-clear", "label": "暗场通透起点", "global_parameters":
     {**DEFAULTS, "exposure": .50, "shadows": .36, "highlights": -.16, "contrast": -.03, "saturation": -.04},
     "zone_parameters": {**DEFAULTS, "exposure": .12, "shadows": .10}},
]


def dispatch(request):
    from .project import Project
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS:
        raise WorkflowError("unknown_operation", "Unknown linked-lighting operation.")
    if not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply the project directory in 'project'.")
    method = getattr(Lighting(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)


def _zones(value, size):
    if value is None:
        value = []
    if not isinstance(value, list) or len(value) > MAX_ZONES:
        raise WorkflowError("invalid_argument", "Supply at most 12 explicitly located lighting zones.")
    result, ids = [], set()
    fields = {"id", "role", "rect", "parameters", "feather", "shape", "color_preservation", "mask_id", "mask_feather"}
    for raw in value:
        if not isinstance(raw, dict) or set(raw) - fields:
            raise WorkflowError("invalid_argument", "Unknown linked-lighting zone field.")
        key = recipe_id(raw.get("id"))
        role = raw.get("role")
        if key in ids or not isinstance(role, str) or role not in ROLES:
            raise WorkflowError("invalid_argument", "Zone ids must be distinct and roles must be supported descriptive labels.")
        ids.add(key)
        shape = raw.get("shape", "ellipse")
        if shape not in ("ellipse", "rect"):
            raise WorkflowError("invalid_argument", "A lighting zone shape must be ellipse or rect.")
        zone = {"id": key, "role": role, "rect": _rect(raw.get("rect"), size),
            "parameters": _parameters(raw.get("parameters")),
            "feather": number(raw.get("feather", 48), "zone feather", 0, 512), "shape": shape,
            "color_preservation": number(raw.get("color_preservation", .9), "color_preservation", 0, 1)}
        if "mask_id" in raw:
            if not isinstance(raw["mask_id"], str) or not raw["mask_id"].strip():
                raise WorkflowError("invalid_argument", "A zone mask_id must be a nonempty saved responsibility mask id.")
            zone["mask_id"] = raw["mask_id"]
            if "mask_feather" in raw:
                zone["mask_feather"] = number(raw["mask_feather"], "zone mask feather", 0, 256)
        elif "mask_feather" in raw:
            raise WorkflowError("invalid_argument", "Zone mask_feather requires a saved mask_id.")
        result.append(zone)
    # Stable summation makes request list order irrelevant, even at float ties.
    return sorted(result, key=lambda item: item["id"])


def _smoothstep(value):
    value = max(0.0, min(1.0, value))
    return value * value * (3 - 2 * value)


def _zone_weight(size, feather, shape):
    """Native inward-only weights, exactly zero at feathered rectangle edges.

    The ellipse distance uses its native minor radius, rather than applying a
    fixed image row. A rectangle's feather is a separable inward ramp. Neither
    path blurs the photograph itself.
    """
    width, height = size
    if not feather:
        mask = Image.new("L", size, 0)
        getattr(ImageDraw.Draw(mask), "ellipse" if shape == "ellipse" else "rectangle")(
            (0, 0, width - 1, height - 1), fill=255)
        return mask
    if shape == "rect":
        horizontal = Image.new("L", (width, 1))
        horizontal.putdata([round(255 * _smoothstep(min(x, width - 1 - x) / feather)) for x in range(width)])
        vertical = Image.new("L", (1, height))
        vertical.putdata([round(255 * _smoothstep(min(y, height - 1 - y) / feather)) for y in range(height)])
        return ImageChops.darker(horizontal.resize(size), vertical.resize(size))
    radius = min(width, height) / 2
    xs = [((2 * x / (width - 1) - 1) if width > 1 else 0) ** 2 for x in range(width)]
    values = bytearray(width * height)
    for y in range(height):
        yy = ((2 * y / (height - 1) - 1) if height > 1 else 0) ** 2
        start = y * width
        for x, xx in enumerate(xs):
            distance = (1 - math.sqrt(xx + yy)) * radius
            values[start + x] = round(255 * _smoothstep(distance / feather))
    return Image.frombytes("L", size, bytes(values))


def _zone_weight_window(size, feather, shape, window):
    """Evaluate a native zone only inside a requested local rectangle.

    A saved responsibility mask can be tiny even when the enclosing editable
    zone spans a 50 MP image. Coordinates here still refer to the original
    zone, so the cropped result is identical to full-zone evaluation.
    """
    width, height = size
    left, top, right, bottom = window
    out_width, out_height = right - left, bottom - top
    if not feather:
        if shape == "rect":
            return Image.new("L", (out_width, out_height), 255)
        # Pillow's hard ellipse rasterisation must match exactly, including
        # small odd dimensions and boundary pixels.
        return _zone_weight(size, feather, shape).crop(window)
    if shape == "rect":
        horizontal = Image.new("L", (out_width, 1))
        horizontal.putdata([round(255 * _smoothstep(min(x, width - 1 - x) / feather))
                            for x in range(left, right)])
        vertical = Image.new("L", (1, out_height))
        vertical.putdata([round(255 * _smoothstep(min(y, height - 1 - y) / feather))
                          for y in range(top, bottom)])
        return ImageChops.darker(horizontal.resize((out_width, out_height)),
                                 vertical.resize((out_width, out_height)))
    radius = min(width, height) / 2
    xs = [((2 * x / (width - 1) - 1) if width > 1 else 0) ** 2 for x in range(left, right)]
    values = bytearray(out_width * out_height)
    for y in range(top, bottom):
        yy = ((2 * y / (height - 1) - 1) if height > 1 else 0) ** 2
        start = (y - top) * out_width
        for x, xx in enumerate(xs):
            distance = (1 - math.sqrt(xx + yy)) * radius
            values[start + x] = round(255 * _smoothstep(distance / feather))
    return Image.frombytes("L", (out_width, out_height), bytes(values))


def _preserve_chroma(before, after, strength):
    """Blend toward an equal RGB offset, retaining luminance change and makeup chroma.

    The equal offset is bounded by all three channels before application. This
    avoids separate channel clipping creating a saturated edge. It is a colour
    constraint, not semantic makeup detection or a claim of visual acceptance.
    """
    if strength == 0 or before.tobytes() == after.tobytes():
        return after.copy()
    original = [channel.convert("F") for channel in before.convert("RGB").split()]
    changed = [channel.convert("F") for channel in after.convert("RGB").split()]
    delta = ImageMath.lambda_eval(lambda e: (e["rr"] - e["r"]) * .2126 + (e["gg"] - e["g"]) * .7152
                                 + (e["bb"] - e["b"]) * .0722,
                                 r=original[0], g=original[1], b=original[2],
                                 rr=changed[0], gg=changed[1], bb=changed[2])
    delta = ImageMath.lambda_eval(lambda e: e["min"](e["max"](e["d"], -e["min"](e["r"], e["min"](e["g"], e["b"]))),
                                  255 - e["max"](e["r"], e["max"](e["g"], e["b"]))),
                                  d=delta, r=original[0], g=original[1], b=original[2])
    channels = [ImageMath.lambda_eval(lambda e: (e["new"] * (1 - strength) + (e["old"] + e["d"]) * strength + .5),
                                      old=old, new=new, d=delta).convert("L")
                for old, new in zip(original, changed)]
    result = Image.merge("RGB", channels).convert("RGBA")
    result.putalpha(before.getchannel("A"))
    result.info = dict(before.info)
    return result


def _compose(base, global_parameters, zones, material_zones=None, zone_masks=None):
    global_image = _tone(base, global_parameters)
    active = [zone for zone in zones if any(zone["parameters"].values())]
    if not active:
        return apply_material_protection(base, global_image, material_zones or [], _zone_weight)
    # Float delta accumulators avoid sequential 8-bit clipping and avoid an
    # expensive full-frame variant for each zone. Only one zone crop is live.
    totals = [Image.new("F", base.size, 0) for _ in range(3)]
    weights = Image.new("F", base.size, 0)
    for zone in active:
        x, y, width, height = zone["rect"]
        if zone_masks is not None and zone["id"] in zone_masks:
            local_mask = zone_masks[zone["id"]]
            window = local_mask.getbbox()
            if window is None:
                continue
            left, top, right, bottom = window
            box = (x + left, y + top, x + right, y + bottom)
            weight = ImageChops.multiply(_zone_weight_window((width, height), zone["feather"], zone["shape"], window),
                                         local_mask.crop(window))
            x, y = box[:2]
        else:
            box = (x, y, x + width, y + height)
            weight = _zone_weight((width, height), zone["feather"], zone["shape"])
        before = global_image.crop(box)
        before.info = dict(global_image.info)
        after = _preserve_chroma(before, _tone(before, zone["parameters"]), zone["color_preservation"])
        weight = weight.convert("F")
        weight = ImageMath.lambda_eval(lambda e: e["w"] / 255.0, w=weight)
        weights.paste(ImageMath.lambda_eval(lambda e: e["a"] + e["w"], a=weights.crop(box), w=weight), (x, y))
        for total, old, new in zip(totals, before.convert("RGB").split(), after.convert("RGB").split()):
            addition = ImageMath.lambda_eval(lambda e: e["a"] + (e["new"] - e["old"]) * e["w"],
                                            a=total.crop(box), old=old.convert("F"), new=new.convert("F"), w=weight)
            total.paste(addition, (x, y))
    # Divide by at least one: a lone feathered edge stays soft; overlapping
    # fully weighted regions average instead of multiplying their exposure.
    channels = [ImageMath.lambda_eval(lambda e: e["base"] + e["delta"] / e["max"](e["w"], 1) + .5,
                                      base=channel.convert("F"), delta=delta, w=weights).convert("L")
                for channel, delta in zip(global_image.convert("RGB").split(), totals)]
    result = Image.merge("RGB", channels).convert("RGBA")
    result.putalpha(base.getchannel("A"))
    result.info = dict(base.info)
    return apply_material_protection(base, result, material_zones or [], _zone_weight)


class Lighting:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def lighting_defaults(self, expected_version=None):
        with project_lock(self.root):
            self.project._reload()
            if expected_version is not None:
                self.project._expect(expected_version)
            self.project._integrity()
            return {"defaults": dict(DEFAULTS), "bounds": {key: list(value) for key, value in BOUNDS.items()},
                "roles": [{"id": key, "label": label} for key, label in ROLES.items()], "max_zones": MAX_ZONES,
                "zone_defaults": {"parameters": dict(DEFAULTS), "feather": 48, "shape": "ellipse", "color_preservation": .9},
                "material_roles": [{"id": key, "label": label} for key, label in MATERIAL_ROLES.items()],
                "max_material_zones": MAX_MATERIAL_ZONES, "material_zone_defaults": dict(MATERIAL_DEFAULTS),
                "material_presets": copy.deepcopy(MATERIAL_PRESETS), "material_reference": "stable_source_before_global_tone",
                "material_texture_policy": "restore_native_luma_residual_keep_toned_low_frequency",
                "presets": copy.deepcopy(PRESETS), "zone_parameters_are_increments": True,
                "overlap_policy": "normalize_by_max_one_sum_weights", "alpha_policy": "preserve_nonopaque",
                "requires_confirmed_whole_canvas_objective": True, "automatic_zone_detection": False,
                "per_zone_mask_supported": True, "zone_mask_scope": "zone_only_intersect_shape_and_global_protection",
                "zone_mask_feather_bounds": [0, 256], "zone_mask_feather_direction": "inward",
                "automatic_face_detection": False, "geometry_changes": False, "smoothing": False,
                "automatic_adoption": False, "automatic_aesthetic_score": False}

    def lighting_preview(self, treatment_id, expected_version, global_parameters=None, zones=None, mask_id=None, material_zones=None):
        global_parameters = _parameters(global_parameters)
        with project_lock(self.root):
            workflow = Execution(self.project)
            workflow._load(expected_version)
            treatment = workflow._current_treatment(treatment_id, expected_version)
            source = self.project._version()
            base = load_image(verify_asset(self.root, source["image"]))
            if not any(item["kind"] == "canvas" and item["rect"] == [0, 0, *base.size]
                       for item in treatment["objectives"]):
                raise WorkflowError("whole_frame_required", "Linked global lighting requires an explicitly confirmed whole-canvas objective.")
            zones = _zones(zones, base.size)
            material_zones = _material_zones(material_zones, base.size)
            mask = Retouch(self.project)._mask(base, expected_version, mask_id)
            inherited_global_protection = None
            if mask_id is not None:
                saved = self.project._find("quality_masks", mask_id)
                saved_job = self.project._find("jobs", saved["job_id"])
                from .treatment_protection import constrain, job_masks
                global_allowed, inherited_global_protection = job_masks(self.project, saved_job, base.size)
                mask = constrain(mask, global_allowed, inherited_global_protection)
            # Each optional saved mask is verified against the immutable source,
            # its job and its native canvas by the same validation used by
            # retouch. Crop once per zone; do not keep a full 50 MP mask per
            # zone alive while the floating-point accumulators are allocated.
            zone_weights, zone_mask_provenance = {}, []
            for zone in zones:
                if "mask_id" not in zone:
                    continue
                region_mask = Retouch(self.project)._mask(base, expected_version, zone["mask_id"])
                record = self.project._find("quality_masks", zone["mask_id"])
                job = self.project._find("jobs", record["job_id"])
                from .treatment_protection import constrain, job_masks
                allowed, inherited_protection = job_masks(self.project, job, base.size)
                # This is a new structured-treatment feature. A pre-policy job
                # without a binding cannot prove that its mask belongs to the
                # currently confirmed goals even if the pixels are unchanged.
                binding = job.get("treatment_protection")
                if not isinstance(binding, dict) or binding.get("treatment_id") != treatment["id"]:
                    raise WorkflowError("stale_treatment", "Prepare a new job and zone mask for the current confirmed treatment.")
                region_mask = constrain(region_mask, allowed, inherited_protection)
                if zone.get("mask_feather", 0):
                    region_mask = _inward_feather(region_mask, zone["mask_feather"])
                x, y, width, height = zone["rect"]
                zone_weights[zone["id"]] = region_mask.crop((x, y, x + width, y + height))
                record_path = safe_path(self.root, "quality_masks/" + record["id"] + ".json")
                zone_mask_provenance.append({"zone_id": zone["id"], "mask_id": record["id"],
                    "base_version": record["base_version"], "base_sha256": record["base_sha256"],
                    "job_id": record["job_id"], "mask_sha256": record["mask"]["sha256"],
                    "protection_sha256": record["protection"]["sha256"],
                    "record_sha256": hashlib.sha256(record_path.read_bytes()).hexdigest()})
            protection = Image.new("L", base.size, 0)
            if mask_id is not None:
                saved = self.project._find("quality_masks", mask_id)
                with Image.open(verify_asset(self.root, saved["protection"])) as image:
                    protection = image.convert("L").point([0] + [255] * 255)
                protection = ImageChops.lighter(protection, inherited_global_protection)
            draw = ImageDraw.Draw(protection)
            protected_regions = [copy.deepcopy(region) for objective in treatment["objectives"] for region in objective["protect"]]
            for region in protected_regions:
                x, y, width, height = region["rect"]
                draw.rectangle((x, y, x + width - 1, y + height - 1), fill=255)
            mask = ImageChops.subtract(mask, protection)
            toned = _compose(base, global_parameters, zones, zone_masks=zone_weights)
            candidate = apply_material_protection(base, toned, material_zones, _zone_weight)
            job = {"rect": [0, 0, *base.size], "mapping": {"input_size": list(base.size), "origin": [0, 0]}}
            result, patch, effective, checks = composite_patch(base, candidate, job, mask)
            difference = _maximum_difference(base, result)
            nonopaque = base.getchannel("A").point([255] * 255 + [0])
            if (base.getchannel("A").tobytes() != result.getchannel("A").tobytes()
                    or base.info.get("icc_profile") != result.info.get("icc_profile")
                    or ImageChops.multiply(difference, nonopaque).getbbox()
                    or ImageChops.multiply(difference, protection).getbbox()):
                raise WorkflowError("protection_failed", "Linked lighting changed protected transparency, hard pixels or the colour profile.")
            before_stats, before_clipping = _stats(base)
            after_stats, after_clipping = _stats(result)
            overlay = base.convert("RGB")
            draw = ImageDraw.Draw(overlay)
            for zone in zones:
                x, y, width, height = zone["rect"]
                getattr(draw, "ellipse" if zone["shape"] == "ellipse" else "rectangle")(
                    (x, y, x + width - 1, y + height - 1), outline=(0, 220, 255), width=2)
                draw.text((x + 3, y + 3), zone["id"], fill=(0, 220, 255))
            for zone in material_zones:
                x, y, width, height = zone["rect"]
                getattr(draw, "ellipse" if zone["shape"] == "ellipse" else "rectangle")(
                    (x, y, x + width - 1, y + height - 1), outline=(245, 180, 40), width=2)
                draw.text((x + 3, y + 3), zone["id"], fill=(245, 180, 40))
            if protection.getbbox():
                red = Image.new("RGB", base.size, (255, 60, 70))
                overlay = Image.composite(Image.blend(overlay, red, .45), overlay, protection)
            overlay.info = dict(base.info)
            assets = {key: image_asset(self.root, image) for key, image in
                      (("effective_mask", effective), ("protection", protection), ("zone_overlay", overlay))}
            public_assets = {key: {**asset, "image_path": str(verify_asset(self.root, asset))} for key, asset in assets.items()}
            zone_masks = []
            for zone in zones:
                whole_weight = Image.new("L", base.size, 0)
                if zone["id"] in zone_weights:
                    local_mask = zone_weights[zone["id"]]
                    window = local_mask.getbbox()
                    if window is not None:
                        zone_weight = ImageChops.multiply(_zone_weight_window(tuple(zone["rect"][2:]),
                            zone["feather"], zone["shape"], window), local_mask.crop(window))
                        whole_weight.paste(zone_weight, (zone["rect"][0] + window[0], zone["rect"][1] + window[1]))
                else:
                    whole_weight.paste(_zone_weight(tuple(zone["rect"][2:]), zone["feather"], zone["shape"]),
                                       tuple(zone["rect"][:2]))
                asset = image_asset(self.root, ImageChops.multiply(whole_weight, effective))
                zone_masks.append({"id": zone["id"], "role": zone["role"], "rect": list(zone["rect"]),
                                   "mask": {**asset, "image_path": str(verify_asset(self.root, asset))}})
            material_masks, material_stats = [], []
            for zone in material_zones:
                whole_weight = Image.new("L", base.size, 0)
                whole_weight.paste(_zone_weight(tuple(zone["rect"][2:]), zone["feather"], zone["shape"]), tuple(zone["rect"][:2]))
                actual_weight = ImageChops.multiply(whole_weight, effective)
                asset = image_asset(self.root, actual_weight)
                material_masks.append({"id": zone["id"], "role": zone["role"], "rect": list(zone["rect"]),
                    "mask": {**asset, "image_path": str(verify_asset(self.root, asset))}})
                material_stats.append(material_statistics(base, toned, result, zone, actual_weight))
            parameters = {"lighting": "linked_v1", "treatment_id": treatment_id,
                "treatment_sha256": treatment["content_sha256"], "global_parameters": global_parameters,
                "zones": zones, "zone_parameters_are_increments": True,
                "material_zones": material_zones, "material_reference": "stable_source_before_global_tone",
                "material_texture_policy": "restore_native_luma_residual_keep_toned_low_frequency",
                "overlap_policy": "normalize_by_max_one_sum_weights", "mask_id": mask_id,
                "protected_regions": protected_regions, "alpha_policy": "preserve_nonopaque"}
            if zone_mask_provenance:
                parameters["zone_mask_provenance"] = zone_mask_provenance
            diagnostics = {"operation": "linked_lighting", **copy.deepcopy(parameters),
                "source_version": expected_version, "source_sha256": source["image"]["sha256"],
                "frame_preserved": True, "alpha_preserved": True, "icc_preserved": True,
                "nonopaque_rgba_exact": True, "hard_protection_rgba_exact": True,
                "outside_mask_rgba_exact": checks["outside_mask_rgba_exact"],
                "changed_bbox": difference.getbbox(), "changed_pixels": sum(difference.histogram()[1:]),
                "channel_before": before_stats, "channel_after": after_stats,
                "clipping_before": before_clipping, "clipping_after": after_clipping,
                "mask_assets": public_assets, "zone_masks": zone_masks, "geometry_changed": False, "smoothing": False,
                "material_masks": material_masks, "material_statistics": material_stats,
                "automatic_adoption": False, "makeup_visual_acceptance": "uninspected",
                "user_acceptance": "pending", "training_authorized": False}
            checks.update({"alpha_preserved": True, "icc_preserved": True, "nonopaque_rgba_exact": True,
                           "hard_protection_rgba_exact": True, "geometry_unchanged": True})
            version = self.project._add_version(result, "composite", "Linked whole-photo light and colour preview",
                self.project._confirmed_plan(), checks, base_image=source["image"], patch_image=image_asset(self.root, patch),
                effective_mask=assets["effective_mask"], parameters=parameters)
            quality = Quality(self.project)
            report = quality._make_report(version, source, diagnostics=diagnostics)
            self.project._event("lighting_preview_staged", version_id=version["id"], report_id=report["id"], treatment_id=treatment_id)
            self.project._save()
            return {"version": self.project._public_version(version), "report": report,
                    "diagnostics": diagnostics, "mask_id": mask_id}
