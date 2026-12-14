"""Estimate a bounded, editable tone preset from an aligned reference pair."""
from PIL import Image, ImageChops, ImageStat

from .errors import WorkflowError
from .highp import _opaque
from .images import match_profile
from .pixel_review import checked_image
from .project import Project
from .retouch import DEFAULTS, BOUNDS, _tone
from .storage import project_lock


def _loss(predicted, target):
    # Cap outliers to reduce the effect of local skin/prop retouching.
    hist = ImageChops.difference(predicted.convert("RGB"), target).histogram()
    return sum(min(i % 256, 40)*n for i, n in enumerate(hist))/(3*target.width*target.height)


def _fit(before, after):
    # Split alternating columns before optimization. The holdout is a sanity
    # check on this one frame, not a claim about other photos in the set.
    def split(im, offset):
        return Image.frombytes(im.mode, (im.height, im.width//2),
                               b"".join(im.crop((x, 0, x+1, im.height)).tobytes()
                                        for x in range(offset, im.width, 2))).transpose(Image.Transpose.TRANSPOSE)
    size = (96, 96)
    a = before.resize(size, Image.Resampling.BOX)
    b = after.convert("RGB").resize(size, Image.Resampling.BOX)
    left, right = split(a, 0), split(b, 0)
    held_source, held_target = split(a, 1), split(b, 1)
    params = dict(DEFAULTS)
    def score(trial):
        return _loss(_tone(left, trial), right)+.04*sum(abs(k) for k in trial.values())
    best = score(params)
    for step in (.32, .16, .08, .04, .02, .01):
        for _ in range(3):
            previous = best
            for key, (minimum, maximum) in BOUNDS.items():
                value = params[key]
                for direction in (-1, 1):
                    v = round(value+direction*step, 3)
                    if minimum <= v <= maximum:
                        trial = {**params, key: v}
                        candidate = score(trial)
                        if candidate < best:
                            params, best = trial, candidate
            if best == previous:
                break
    baseline = _loss(held_source, held_target)
    final = _loss(_tone(held_source, params), held_target)
    if final >= baseline:
        params, final = dict(DEFAULTS), baseline
    return params, round(baseline, 4), round(final, 4), ImageStat.Stat(a.convert("L")).mean[0]


def series_match(reference_before, reference_after, before_sha256=None, after_sha256=None,
                 project=None, expected_version=None, revision=None, session_id=None):
    if (project is None) != (expected_version is None):
        raise WorkflowError("invalid_argument", "请同时提供项目与版本。")
    before, src = checked_image(reference_before, before_sha256)
    after, dst = checked_image(reference_after, after_sha256)
    _opaque(before)
    _opaque(after)
    if before.width*after.height != before.height*after.width:
        raise WorkflowError("frame_mismatch", "请选择相同构图的参考原图和成片。")
    after, color = match_profile(after, before)
    params, first, last, mean = _fit(before, after)
    warnings = []
    if last > 10 or (first > 1 and last > first*.8):
        warnings.append("参考片的差异较多来自局部调整或画面位移，建议逐张复核。")
    if project is not None:
        p = Project(project)
        with project_lock(p.root):
            p._reload()
            p._expect(expected_version)
            p._integrity()
            image = p._version()["image"]
            target, _ = checked_image(p.root/image["asset"], image["sha256"])
        if target.info.get("icc_profile") != before.info.get("icc_profile"):
            warnings.append("当前图片和参考图的色彩配置不同，请核对肤色。")
        if abs(ImageStat.Stat(target.convert("L")).mean[0]-mean) > 30:
            warnings.append("两张照片明暗差别较大，建议重新校准曝光。")
    return dict(parameters=params, before_sha256=src, after_sha256=dst, color=color,
                project=project, expected_version=expected_version, revision=revision, session_id=session_id,
                metric="held_out_rgb_mae_capped_at_40", before_error=first, after_error=last,
                warnings=warnings, automatic_adoption=False, alignment_verified=False)
