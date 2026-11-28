"""Constrained warm-cast reduction for explicitly selected photo regions.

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


class SelectiveColor:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def selective_color_defaults(self, expected_version=None):
        with project_lock(self.root):
            self.project._reload()
            if expected_version is not None:
                self.project._expect(expected_version)
            self.project._integrity()
            return {"modes": [{"id": "neutralize_warm", "label": "暖色偏色压低"}],
                    "strength": {"default": .7, "min": 0, "max": 1},
                    "feather": {"default": 0, "min": 0, "max": 256, "direction": "inward"},
                    "requires_saved_responsibility_mask": True,
                    "automatic_semantic_detection": False, "geometry_changes": False,
                    "profile_policy": "preserve embedded ICC; operate on encoded working RGB"}

    def selective_color_preview(self, expected_version, mask_id, strength=.7, mode="neutralize_warm", feather=0):
        if not isinstance(mask_id, str) or not mask_id:
            raise WorkflowError("invalid_argument", "A saved responsibility mask is required; colour gates are not semantic protection.")
        if mode != "neutralize_warm":
            raise WorkflowError("invalid_argument", "Unsupported selective-colour mode.")
        strength = number(strength, "strength", 0, 1)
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
            parameters = {"mode": mode, "strength": strength, "semantic_detection": False,
                          "working_rgb": "encoded_source_profile", "plan_id": plan["id"],
                          "treatment_id": active["id"] if active else None,
                          "treatment_sha256": active["content_sha256"] if active else None}
            candidate = base.copy()
            bounds = mask.getbbox()
            if bounds:
                candidate.paste(_warm_neutral(base.crop(bounds), strength), bounds[:2])
            candidate.info = dict(base.info)
            return retouch._stage(base, candidate, mask, expected_version,
                                  parameters, "selective_color", mask_id, feather, 1)
