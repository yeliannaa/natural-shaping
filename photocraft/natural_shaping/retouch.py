"""Deterministic light, colour and small texture-donor finishing.

All output is an unadopted, exactly replayable composite. No face detection,
geometry change, model call or smoothing is hidden behind these operations.
"""

import copy
import inspect
import math

from PIL import Image, ImageChops, ImageDraw, ImageEnhance, ImageStat

from .errors import WorkflowError
from .images import composite_patch, image_asset, load_image, number
from .storage import project_lock, verify_asset


OPERATIONS = {"retouch_defaults", "retouch_preview", "retouch_heal"}
BOUNDS = {"exposure": (-1.5, 1.5), "shadows": (-1, 1), "highlights": (-1, 1),
          "contrast": (-1, 1), "warmth": (-1, 1), "tint": (-1, 1), "saturation": (-1, 1)}
DEFAULTS = {name: 0.0 for name in BOUNDS}
RECIPES = [
    {"id": "neutral", "name": "中性起点", "parameters": dict(DEFAULTS)},
    {"id": "gentle-fill", "name": "轻柔补光", "parameters": {**DEFAULTS, "exposure": .12, "shadows": .16, "highlights": -.08}},
    {"id": "cool-balance", "name": "轻冷色平衡", "parameters": {**DEFAULTS, "warmth": -.10, "saturation": -.04}},
]


def dispatch(request):
    from .project import Project
    request = dict(request)
    op = request.pop("op", None)
    project = request.pop("project", None)
    if op not in OPERATIONS:
        raise WorkflowError("unknown_operation", "Unknown retouch operation.")
    if not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply the project directory in 'project'.")
    method = getattr(Retouch(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)


def _parameters(value):
    if value is None:
        value = {}
    if not isinstance(value, dict) or set(value) - set(BOUNDS):
        raise WorkflowError("invalid_argument", "Supply only the supported light and colour parameters.")
    return {name: number(value.get(name, 0), name, *bounds) for name, bounds in BOUNDS.items()}


def _srgb_linear(x):
    return x / 12.92 if x <= .04045 else ((x + .055) / 1.055) ** 2.4


def _linear_srgb(x):
    return x * 12.92 if x <= .0031308 else 1.055 * x ** (1 / 2.4) - .055


def _tone_lut(parameters):
    """Endpoint-preserving monotone curves, with exposure gain in linear RGB.

    Rational exposure has a soft shoulder rather than hard clipping. Shadow
    and highlight offsets act on log odds; their bounded derivatives remain
    positive throughout the domain. The neutral curve is exactly identity.
    """
    if not any(parameters[name] for name in ("exposure", "shadows", "highlights", "contrast")):
        return list(range(256))
    gain = 2 ** parameters["exposure"]
    contrast = 2 ** parameters["contrast"]
    result = [0]
    for sample in range(1, 255):
        x = _srgb_linear(sample / 255)
        x = _linear_srgb(x * gain / (1 + (gain - 1) * x))
        odds = math.log(x / (1 - x))
        odds += 2 * parameters["shadows"] * (1 - x) ** 3
        x = 1 / (1 + math.exp(-odds))
        odds = math.log(x / (1 - x)) + 2 * parameters["highlights"] * x ** 3
        x = 1 / (1 + math.exp(-odds * contrast))
        result.append(max(0, min(255, round(x * 255))))
    result.append(255)
    return result


def _tone(base, parameters):
    if not any(parameters.values()):
        return base.copy()
    rgb = base.convert("RGB").point(_tone_lut(parameters) * 3)
    if parameters["warmth"] or parameters["tint"]:
        w, t = parameters["warmth"], parameters["tint"]
        gains = (2 ** (.12 * w + .06 * t), 2 ** (-.12 * t), 2 ** (-.12 * w + .06 * t))
        rgb = Image.merge("RGB", tuple(channel.point([min(255, round(i * gain)) for i in range(256)])
                                       for channel, gain in zip(rgb.split(), gains)))
    if parameters["saturation"]:
        rgb = ImageEnhance.Color(rgb).enhance(1 + parameters["saturation"])
    rgb.putalpha(base.getchannel("A"))
    rgb.info = dict(base.info)
    return rgb


def _maximum_difference(before, after):
    result = Image.new("L", before.size, 0)
    for channel in ImageChops.difference(before, after).split():
        result = ImageChops.lighter(result, channel)
    return result


def _stats(image):
    opaque = image.getchannel("A").point([0] * 255 + [255])
    count = opaque.histogram()[255]
    if not count:
        return {"pixels": 0, "mean": [0.0] * 3, "stddev": [0.0] * 3,
                "extrema": [[0, 0]] * 3}, {"opaque_pixels": 0, "channel_low": [0] * 3, "channel_high": [0] * 3}
    rgb = image.convert("RGB")
    stat = ImageStat.Stat(rgb, opaque)
    histograms = [channel.histogram(opaque) for channel in rgb.split()]
    return {"pixels": count, "mean": stat.mean, "stddev": stat.stddev,
            "extrema": [list(pair) for pair in stat.extrema]}, {
                "opaque_pixels": count, "channel_low": [hist[0] for hist in histograms],
                "channel_high": [hist[255] for hist in histograms]}


def _point(value, label, size, radius):
    if (not isinstance(value, (list, tuple)) or len(value) != 2
            or any(isinstance(v, bool) or not isinstance(v, int) for v in value)):
        raise WorkflowError("invalid_argument", label + " must be integer [x, y].")
    x, y = value
    if x - radius < 0 or y - radius < 0 or x + radius >= size[0] or y + radius >= size[1]:
        raise WorkflowError("invalid_rectangle", label + " and its full donor circle must lie inside the native canvas.")
    return list(value)


class Retouch:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def _load(self, expected_version):
        self.project._reload()
        self.project._expect(expected_version)
        self.project._integrity()
        self.project._confirmed_plan()
        return load_image(verify_asset(self.root, self.project._version()["image"]))

    def _mask(self, base, expected_version, mask_id):
        if mask_id is None:
            mask = Image.new("L", base.size, 255)
        else:
            if not isinstance(mask_id, str) or not mask_id:
                raise WorkflowError("invalid_argument", "mask_id must be a saved responsibility mask identifier.")
            if not self.project.data.get("quality_masks"):
                raise WorkflowError("not_found", "No saved responsibility mask exists in this project.")
            record = self.project._find("quality_masks", mask_id)
            self.project._verify_record("quality_masks", record)
            if record["base_version"] != expected_version or record["base_sha256"] != self.project._version(expected_version)["image"]["sha256"]:
                raise WorkflowError("stale_mask", "The responsibility mask belongs to an earlier master.")
            job = self.project._find("jobs", record["job_id"])
            self.project._verify_record("jobs", job)
            if job["base_version"] != expected_version or job["base_sha256"] != record["base_sha256"]:
                raise WorkflowError("stale_mask", "The mask job and current master must match.")
            with Image.open(verify_asset(self.root, record["mask"])) as item:
                mask = item.convert("L")
            with Image.open(verify_asset(self.root, record["protection"])) as item:
                protection = item.convert("L")
            with Image.open(verify_asset(self.root, job["default_mask"])) as item:
                allowed = item.convert("L")
            if mask.size != base.size or protection.size != base.size or allowed.size != base.size:
                raise WorkflowError("mask_size_mismatch", "Mask canvases must match their immutable native master.")
            hard_protect = protection.point([0] + [255] * 255)
            mask = ImageChops.multiply(ImageChops.subtract(mask, hard_protect), allowed)
        # A source-over layer cannot alter fractional-alpha colour while keeping
        # alpha unchanged. Protect it instead of silently changing transparency.
        opaque = base.getchannel("A").point([0] * 255 + [255])
        return ImageChops.multiply(mask, opaque)

    def retouch_defaults(self, expected_version=None):
        with project_lock(self.root):
            self.project._reload()
            if expected_version is not None:
                self.project._expect(expected_version)
            self.project._integrity()
            return {"defaults": dict(DEFAULTS), "bounds": {name: list(bounds) for name, bounds in BOUNDS.items()},
                    "recipes": copy.deepcopy(RECIPES), "alpha_policy": "preserve_nonopaque",
                    "heal": {"radius": 8, "feather": 3, "opacity": 1, "color_match": False, "max_radius": 128},
                    "automatic_face_detection": False, "geometry_changes": False, "smoothing": False}

    def _stage(self, base, candidate, mask, expected_version, parameters, operation, mask_id, feather, opacity):
        from .quality import Quality
        base_version = self.project._version()
        plan = self.project._confirmed_plan()
        job = {"rect": [0, 0, *base.size], "mapping": {"input_size": list(base.size), "origin": [0, 0]}}
        result, patch, effective, checks = composite_patch(base, candidate, job, mask, feather, opacity)
        difference = _maximum_difference(base, result)
        alpha_exact = base.getchannel("A").tobytes() == result.getchannel("A").tobytes()
        profile_exact = base.info.get("icc_profile") == result.info.get("icc_profile")
        nonopaque = base.getchannel("A").point([255] * 255 + [0])
        if not alpha_exact or not profile_exact or ImageChops.multiply(difference, nonopaque).getbbox():
            raise WorkflowError("protection_failed", "Retouching changed a protected transparency sample or colour profile.")
        before_stats, before_clipping = _stats(base)
        after_stats, after_clipping = _stats(result)
        diagnostics = {"operation": operation, "parameters": copy.deepcopy(parameters),
                       "source_version": expected_version, "source_sha256": base_version["image"]["sha256"],
                       "frame_preserved": result.size == base.size, "alpha_preserved": alpha_exact,
                       "icc_preserved": profile_exact, "mask_id": mask_id, "feather": feather, "opacity": opacity,
                       "nonopaque_rgba_exact": True, "outside_mask_rgba_exact": checks["outside_mask_rgba_exact"],
                       "effective_mask_bbox": effective.getbbox(), "changed_bbox": difference.getbbox(),
                       "changed_pixels": sum(difference.histogram()[1:]), "channel_before": before_stats,
                       "channel_after": after_stats, "clipping_before": before_clipping, "clipping_after": after_clipping,
                       "geometry_changed": False, "smoothing": False, "automatic_adoption": False,
                       "alpha_policy": "preserve_nonopaque", "statistics_scope": "opaque native pixels; channel clipping at 0/255"}
        from .pixel_review import histogram_stats
        hist = difference.histogram()
        inside = difference.histogram(effective)
        diagnostics["inside"] = histogram_stats(inside)
        diagnostics["outside"] = histogram_stats([x-y for x, y in zip(hist, inside)])
        checks.update({"alpha_preserved": True, "icc_preserved": True, "nonopaque_rgba_exact": True, "geometry_unchanged": True})
        note = {"tone": "Native light/colour preview", "selective_color": "Selective colour preview",
                "heal": "Small texture-donor preview"}.get(operation, "Native finishing preview")
        version = self.project._add_version(result, "composite", note,
                    plan, checks, base_image=base_version["image"], patch_image=image_asset(self.root, patch),
                    effective_mask=image_asset(self.root, effective), parameters={"retouch": operation, **parameters,
                    "mask_id": mask_id, "feather": feather, "opacity": opacity, "alpha_policy": "preserve_nonopaque"})
        quality = Quality(self.project)
        for collection in ("quality_masks", "quality_reports", "quality_issues", "quality_presets"):
            self.project.data.setdefault(collection, [])
        report = quality._make_report(version, base_version, diagnostics=diagnostics)
        self.project._event("retouch_preview_staged", operation=operation, version_id=version["id"], report_id=report["id"])
        self.project._save()
        return {"version": self.project._public_version(version), "diagnostics": diagnostics, "report": report, "mask_id": mask_id}

    def retouch_preview(self, expected_version, parameters=None, mask_id=None, feather=0, opacity=1):
        parameters = _parameters(parameters)
        feather, opacity = number(feather, "feather", 0, 256), number(opacity, "opacity", 0, 1)
        with project_lock(self.root):
            base = self._load(expected_version)
            mask = self._mask(base, expected_version, mask_id)
            return self._stage(base, _tone(base, parameters), mask, expected_version, parameters, "tone", mask_id, feather, opacity)

    def retouch_heal(self, expected_version, source, target, radius=8, feather=3, opacity=1, mask_id=None, color_match=False):
        if isinstance(radius, bool) or not isinstance(radius, int) or not 1 <= radius <= 128:
            raise WorkflowError("invalid_argument", "radius must be an integer between 1 and 128 native pixels.")
        feather, opacity = number(feather, "feather", 0, 128), number(opacity, "opacity", 0, 1)
        if not isinstance(color_match, bool):
            raise WorkflowError("invalid_argument", "color_match must be true or false.")
        if feather > radius:
            raise WorkflowError("invalid_argument", "Small-spot feather must not exceed its radius.")
        with project_lock(self.root):
            base = self._load(expected_version)
            source, target = _point(source, "source", base.size, radius), _point(target, "target", base.size, radius)
            side = radius * 2 + 1
            sx, sy = source[0] - radius, source[1] - radius
            tx, ty = target[0] - radius, target[1] - radius
            donor = base.crop((sx, sy, sx + side, sy + side))
            destination = base.crop((tx, ty, tx + side, ty + side))
            circle = Image.new("L", (side, side), 0)
            ImageDraw.Draw(circle).ellipse((0, 0, side - 1, side - 1), fill=255)
            donor_opaque = donor.getchannel("A").point([0] * 255 + [255])
            shifts = [0.0] * 3
            if color_match:
                ring = circle.copy()
                inset = max(1, round(radius * .35))
                ImageDraw.Draw(ring).ellipse((inset, inset, side - 1 - inset, side - 1 - inset), fill=0)
                ring = ImageChops.multiply(ring, donor_opaque)
                ring = ImageChops.multiply(ring, destination.getchannel("A").point([0] * 255 + [255]))
                if ring.getbbox():
                    shifts = [max(-12.0, min(12.0, dst - src)) for src, dst in zip(
                        ImageStat.Stat(donor.convert("RGB"), ring).mean, ImageStat.Stat(destination.convert("RGB"), ring).mean)]
                    corrected = Image.merge("RGB", tuple(channel.point([max(0, min(255, round(i + shift))) for i in range(256)])
                                                         for channel, shift in zip(donor.convert("RGB").split(), shifts)))
                    corrected.putalpha(donor.getchannel("A"))
                    donor = corrected
            mask = Image.new("L", base.size, 0)
            mask.paste(ImageChops.multiply(circle, donor_opaque), (tx, ty))
            mask = ImageChops.multiply(mask, self._mask(base, expected_version, mask_id))
            candidate = base.copy()
            candidate.paste(donor, (tx, ty))
            candidate.info = dict(base.info)
            parameters = {"source": source, "target": target, "radius": radius,
                          "color_match": color_match, "color_shift": shifts, "max_color_shift": 12,
                          "method": "native_texture_donor"}
            return self._stage(base, candidate, mask, expected_version, parameters, "heal", mask_id, feather, opacity)
