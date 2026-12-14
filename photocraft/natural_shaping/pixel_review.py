"""Comparable native samples. Thresholds describe change, never aesthetic quality."""
from pathlib import Path

from PIL import Image, ImageChops

from .errors import WorkflowError
from .images import load_image, match_profile, normalize_mask
from .storage import _is_link_or_reparse, file_digest


def checked_file(path, expected=None):
    if not isinstance(path, (str, Path)) or not str(path).strip():
        raise WorkflowError("invalid_argument", "请选择本地文件。")
    path = Path(path)
    if not path.is_absolute() or not path.is_file() or _is_link_or_reparse(path):
        raise WorkflowError("invalid_argument", "请选择存在的普通文件，使用绝对路径。")
    sha = file_digest(path)
    if expected is not None and sha != expected:
        raise WorkflowError("source_changed", "文件与确认时不同，请核对来源。")
    return path, sha


def checked_image(path, expected=None):
    path, sha = checked_file(path, expected)
    image = load_image(path)
    checked_file(path, sha)
    return image, sha


def checked_mask(path, size):
    path, sha = checked_file(path)
    with Image.open(path) as src:
        if (src.size != size or getattr(src, "n_frames", 1) != 1
                or src.getexif().get(274, 1) != 1 or "transparency" in src.info):
            raise WorkflowError("invalid_mask", "须提供同画布、无旋转及透明通道的单帧灰度蒙版。")
    mask = normalize_mask(path, size, {"rect": [0, 0, *size]})
    checked_file(path, sha)
    return mask, sha


def histogram_stats(hist):
    count = sum(hist)
    changed = count - hist[0]
    return {"pixels": count, "changed": changed, "over_8": sum(hist[9:]),
            "over_16": sum(hist[17:]), "over_32": sum(hist[33:]),
            "max": max((k for k, value in enumerate(hist) if value), default=0),
            "mean_max_channel_delta": round(sum(i*n for i, n in enumerate(hist))/count, 4) if count else None}


def difference_report(before, after, allowed=None):
    """A nonzero mask allows a change, including any nonzero feather weight."""
    if before.size != after.size or (allowed is not None and before.size != allowed.size):
        raise WorkflowError("frame_mismatch", "画布尺寸不同，请先按真实裁框对齐。")
    if before.mode != "RGBA" or after.mode != "RGBA" or (allowed is not None and allowed.mode != "L"):
        raise WorkflowError("invalid_argument", "需要 RGBA 图片和灰度蒙版。")
    full, inside = [0]*256, [0]*256
    alpha_changes = 0
    for y in range(0, before.height, 256):
        box = (0, y, before.width, min(y+256, before.height))
        r, g, b, a = ImageChops.difference(before.crop(box), after.crop(box)).split()
        alpha_changes += sum(a.histogram()[1:])
        diff = ImageChops.lighter(ImageChops.lighter(r, g), ImageChops.lighter(b, a))
        full = [u+v for u, v in zip(full, diff.histogram())]
        if allowed is not None:
            inside = [u+v for u, v in zip(inside, diff.histogram(allowed.crop(box)))]
    result = {"dimensions": list(before.size), "metric": "max_abs_rgba_u8",
              "full": histogram_stats(full), "alpha_changed": alpha_changes,
              "icc_exact": before.info.get("icc_profile") == after.info.get("icc_profile")}
    if allowed is not None:
        result["inside"] = histogram_stats(inside)
        result["outside"] = histogram_stats([u-v for u, v in zip(full, inside)])
        result["outside_exact"] = result["outside"]["changed"] == 0
    return result


def review_difference(before, after, mask=None, before_sha256=None, after_sha256=None):
    base, src = checked_image(before, before_sha256)
    candidate, dst = checked_image(after, after_sha256)
    original_profile_exact = candidate.info.get("icc_profile") == base.info.get("icc_profile")
    candidate, color = match_profile(candidate, base)
    allowed, fingerprint = checked_mask(mask, base.size) if mask is not None else (None, None)
    return {**difference_report(base, candidate, allowed), "before_sha256": src, "after_sha256": dst,
            "mask_sha256": fingerprint, "original_icc_exact": original_profile_exact,
            "color_conversion": color, "alignment_verified": False}
