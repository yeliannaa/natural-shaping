"""Constrained warm-cast reduction and hue/saturation/lightness adjustment.

This is a colour-keyed adjustment, not a semantic background/skin/figure
detector.  Its required saved responsibility mask and confirmed hard protection
remain authoritative.  It operates on the existing encoded RGB samples and
never resizes, reshapes, blurs or synthesizes photographed detail.
"""
import inspect

from PIL import Image, ImageChops

from .errors import WorkflowError
from .images import number
from .retouch import Retouch
from .storage import project_lock
from .treatment_protection import confirmed_scope, constrain, job_masks


OPERATIONS = {"selective_color_defaults", "selective_color_preview"}


def dispatch(request):
    from .project import Project
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS:
        raise WorkflowError("unknown_operation", "Unknown selective-colour operation.")
    if not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply the project directory in 'project'.")
    method = getattr(SelectiveColor(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc)) from exc
    return method(**request)


def _smooth(a, b, value):
    x = max(0.0, min(1.0, (value - a) / (b - a)))
    return x * x * (3 - 2 * x)


def _warm_neutral(base, strength):
    """Reduce a warm red/brown cast while keeping blue/teal and highlights.

    Soft gates use only existing colour values, so similarly coloured skin,
    costume or objects may also qualify: callers must inspect their mask.
    """
    if not strength:
        return base.copy()
    rgb = base.convert("RGB")
    r, g, b = rgb.split()
    rg, rb, gb = ImageChops.subtract(r, g), ImageChops.subtract(r, b), ImageChops.subtract(g, b)
    red_green = rg.point([round(255 * _smooth(.018 * 255, .07 * 255, x)) for x in range(256)])
    red_blue = rb.point([round(255 * _smooth(.015 * 255, .07 * 255, x)) for x in range(256)])
    protect_yellow = gb.point([round(255 * (1 - _smooth(.055 * 255, .16 * 255, x))) for x in range(256)])
    protect_highlights = rgb.convert("L").point([round(255 * (1 - _smooth(.66 * 255, .84 * 255, x))) for x in range(256)])
    weight = ImageChops.multiply(ImageChops.multiply(red_green, red_blue),
                                 ImageChops.multiply(protect_yellow, protect_highlights))
    weight = weight.point([round(x * strength) for x in range(256)])
    neutral = g.point([max(0, min(255, round(x * (1.26 - .54 * x / 255)))) for x in range(256)])
    blue = neutral.point([min(255, x + 4) for x in range(256)])
    target = Image.merge("RGB", (neutral, neutral, blue))
    candidate = Image.composite(target, rgb, weight).convert("RGBA")
    candidate.putalpha(base.getchannel("A"))
    candidate.info = dict(base.info)
    return candidate


def _hsl(base, hue, saturation, lightness):
    """Rotate RGB around the HSL hexagon. Process strips to bound working memory."""
    if not (hue or saturation or lightness):
        return base.copy()
    try:
        import numpy as np
    except ImportError as exc:
        raise WorkflowError("missing_dependency", "分区 HSL 需要 NumPy，请使用带 edge-workflow 的核心。") from exc
    result = base.copy()
    step = max(1, 256_000 // base.width)
    for y in range(0, base.height, step):
        box = (0, y, base.width, min(y+step, base.height))
        samples = np.array(base.crop(box), dtype=np.uint8)
        rgb = samples[:, :, :3].astype(np.float32)
        lo, hi = rgb.min(2), rgb.max(2)
        mid = (lo+hi) * .5
        delta = hi - lo
        if hue:
            r, g, b = rgb.transpose(2, 0, 1)
            den = np.maximum(delta, 1)
            sector = np.where(hi == r, (g-b)/den,
                              np.where(hi == g, (b-r)/den+2, (r-g)/den+4))
            phase = (sector + hue/60)[:, :, None] + np.array([0, 4, 2], dtype=np.float32)
            rgb = lo[:, :, None] + delta[:, :, None]*np.clip(np.abs(phase % 6 - 3) - 1, 0, 1)
        if saturation:
            # A positive adjustment increases chroma only up to the RGB gamut boundary.
            factor = 1 + saturation/100
            if saturation > 0:
                limit = 2*np.minimum(mid, 255-mid)/np.maximum(delta, 1)
                factor = np.minimum(limit, 100/max(.0001, 100-saturation))[:, :, None]
            center = mid[:, :, None]
            rgb = center + (rgb-center)*factor
        if lightness:
            rgb += ((255 if lightness > 0 else 0) - rgb) * (abs(lightness)/100)
        samples[:, :, :3] = np.clip(np.floor(rgb+.5), 0, 255).astype(np.uint8)
        result.paste(Image.fromarray(samples), (0, y))
    return result


class SelectiveColor:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def selective_color_defaults(self, expected_version=None):
        with project_lock(self.root):
            self.project._reload()
            if expected_version is not None:
                self.project._expect(expected_version)
            self.project._integrity()
            return {"modes": [{"id": "neutralize_warm", "label": "暖色偏色压低"},
                              {"id": "hsl", "label": "选区色相、饱和度、明度", "requires": "numpy",
                               "hue": [-180, 180], "saturation": [-100, 100], "lightness": [-100, 100]}],
                    "strength": {"default": .7, "min": 0, "max": 1},
                    "feather": {"default": 0, "min": 0, "max": 256, "direction": "inward"},
                    "requires_saved_responsibility_mask": True,
                    "automatic_semantic_detection": False, "geometry_changes": False,
                    "profile_policy": "preserve embedded ICC; operate on encoded working RGB"}

    def selective_color_preview(self, expected_version, mask_id, strength=None, mode="neutralize_warm", feather=0,
                                hue=0, saturation=0, lightness=0):
        if not isinstance(mask_id, str) or not mask_id:
            raise WorkflowError("invalid_argument", "A saved responsibility mask is required; colour gates are not semantic protection.")
        if mode not in ("neutralize_warm", "hsl"):
            raise WorkflowError("invalid_argument", "Unsupported selective-colour mode.")
        hsl = dict(hue=number(hue, "hue", -180, 180),
                   saturation=number(saturation, "saturation", -100, 100),
                   lightness=number(lightness, "lightness", -100, 100))
        if mode == "hsl":
            if strength is not None:
                raise WorkflowError("invalid_argument", "HSL 与暖色压低不能同时执行。")
            adjustments = hsl
        else:
            if any(hsl.values()):
                raise WorkflowError("invalid_argument", "请先选择 HSL 模式。")
            adjustments = {"strength": number(.7 if strength is None else strength, "strength", 0, 1)}
        feather = number(feather, "feather", 0, 256)
        with project_lock(self.root):
            retouch = Retouch(self.project)
            base = retouch._load(expected_version)
            plan, active = confirmed_scope(self.project)
            mask = retouch._mask(base, expected_version, mask_id)
            record = self.project._find("quality_masks", mask_id)
            job = self.project._find("jobs", record["job_id"])
            if job["plan_id"] != plan["id"]:
                raise WorkflowError("stale_plan", "Prepare a new responsibility mask for the current confirmed plan.")
            allowed, protection = job_masks(self.project, job, base.size)
            mask = constrain(mask, allowed, protection)
            parameters = {"mode": mode, **adjustments, "semantic_detection": False,
                          "working_rgb": "encoded_source_profile", "plan_id": plan["id"],
                          "treatment_id": active["id"] if active else None,
                          "treatment_sha256": active["content_sha256"] if active else None}
            candidate = base.copy()
            bounds = mask.getbbox()
            if bounds:
                render = _hsl if mode == "hsl" else _warm_neutral
                candidate.paste(render(base.crop(bounds), **adjustments), bounds[:2])
            candidate.info = dict(base.info)
            return retouch._stage(base, candidate, mask, expected_version,
                                  parameters, "selective_color", mask_id, feather, 1)
