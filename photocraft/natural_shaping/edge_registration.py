"""Guarded candidate registration and seam calibration for edge workflows."""
from dataclasses import dataclass
import math

from PIL import Image

from .errors import WorkflowError


@dataclass(frozen=True)
class RegisteredCandidate:
    image: Image.Image
    evidence: dict


def _vision():
    try:
        import cv2
        import numpy as np
    except ImportError as exc:
        raise WorkflowError("edge_vision_unavailable", "此版本缺少边缘配准组件。") from exc
    return cv2, np


def _features(im, detector, cv2, np, use_alpha=False):
    w, h = im.size
    scale = min(1, math.sqrt(2_400_000 / (w * h)))
    size = (max(1, round(w * scale)), max(1, round(h * scale)))
    view = im if size == im.size else im.resize(size, Image.Resampling.LANCZOS)
    grey = np.asarray(view.convert("L"))
    mask = np.where(np.asarray(view.getchannel("A")) == 255, 255, 0).astype("uint8") if use_alpha else None
    keys, desc = detector.detectAndCompute(grey, mask)
    xy = np.float32([k.pt for k in keys]).reshape(-1, 2)
    xy *= np.float32([w / size[0], h / size[1]])
    return xy, desc


def _reasonable_transform(fit):
    sx, sy = fit[0, 0], fit[1, 1]
    return (.16 <= min(sx, sy) and max(sx, sy) <= 6.5 and .86 <= sx / sy <= 1.16
            and abs(fit[0, 1]) <= sx * .065 and abs(fit[1, 0]) <= sy * .065)


def _warp_candidate(donor, fit, context, sample_box, cv2, np):
    ox, oy, width, height = context
    x0, y0, x1, y1 = sample_box
    corners = np.float32([[(x0 - ox, y0 - oy), (x1 - ox - 1, y0 - oy),
                          (x0 - ox, y1 - oy - 1), (x1 - ox - 1, y1 - oy - 1)]])
    native = cv2.transform(corners, cv2.invertAffineTransform(fit))[0]
    if (np.any(native.min(axis=0) < -2) or native[:, 0].max() > donor.width + 1
        or native[:, 1].max() > donor.height + 1):
        raise WorkflowError("edge_return_coverage", "配准后候选缺少实际需要的边缘像素。")
    aligned = cv2.warpAffine(np.asarray(donor), fit, (width, height), flags=cv2.INTER_CUBIC,
                            borderMode=cv2.BORDER_REPLICATE)
    return Image.fromarray(aligned)


def apply_verified_registration(donor, context, sample_box, evidence):
    """Warp an already bound candidate with its previously validated affine registration."""
    cv2, np = _vision()
    fit = np.asarray(evidence.get("matrix"), dtype=np.float64)
    if (evidence.get("method") != "preserved_feature_affine" or fit.shape != (2, 3)
        or not np.isfinite(fit).all() or not _reasonable_transform(fit)
        or evidence.get("covered_sample_box") != list(sample_box)
        or evidence.get("original_candidate_size") != list(donor.size)
        or donor.getchannel("A").getextrema() != (255, 255)):
        raise WorkflowError("edge_return_alignment", "此前配准与当前候选不匹配。")
    return RegisteredCandidate(_warp_candidate(donor, fit, context, sample_box, cv2, np), evidence)


def recover_canvas(master, donor, context, preserve_edge, sample_box):
    """Recover changed framing from corroborating features on the protected side."""
    cv2, np = _vision()
    ox, oy, width, height = context
    if donor.getchannel("A").getextrema() != (255, 255):
        raise WorkflowError("edge_return_donor_alpha", "候选含透明缺口。")
    known = master.crop((ox, oy, preserve_edge, min(master.height, oy + height)))
    sift = cv2.SIFT_create(nfeatures=7200, contrastThreshold=.018)
    fixed, fd = _features(known, sift, cv2, np, use_alpha=True)
    moving, md = _features(donor, sift, cv2, np)
    if fd is None or md is None or min(len(fd), len(md)) < 30:
        raise WorkflowError("edge_return_alignment", "候选与保留区的可核对特征太少。")
    pairs = cv2.BFMatcher(cv2.NORM_L2).knnMatch(md, fd, k=2)
    unique = {}
    for pair in pairs:
        if len(pair) != 2:
            continue
        a, b = pair
        if a.distance < .74 * b.distance and (a.trainIdx not in unique or a.distance < unique[a.trainIdx].distance):
            unique[a.trainIdx] = a
    links = list(unique.values())
    if len(links) < 30:
        raise WorkflowError("edge_return_alignment", "候选无法可靠对齐已知原片内容。")
    stable_xy = fixed[[p.trainIdx for p in links]]
    donor_xy = moving[[p.queryIdx for p in links]]
    threshold = min(6.0, max(3.0, max(width, height) * .00235))
    fit, mask = cv2.estimateAffine2D(donor_xy, stable_xy, method=cv2.RANSAC,
        ransacReprojThreshold=threshold, maxIters=12000, confidence=.999, refineIters=24)
    if fit is None or mask is None or not np.isfinite(fit).all():
        raise WorkflowError("edge_return_alignment", "候选无法可靠裁回原构图。")
    kept = mask.ravel().astype(bool)
    good = stable_xy[kept]
    if (len(good) < max(30, .52 * len(links)) or np.ptp(good[:, 0]) < known.width * .45
        or np.ptp(good[:, 1]) < known.height * .50 or not _reasonable_transform(fit)):
        raise WorkflowError("edge_return_alignment", "配准证据不够分散或候选改动原有构图过多。")
    aligned = _warp_candidate(donor, fit, context, sample_box, cv2, np)
    residual = np.linalg.norm(cv2.transform(donor_xy[kept, None, :], fit)[:, 0] - good, axis=1)
    return RegisteredCandidate(aligned, {
        "method": "preserved_feature_affine", "matches": len(links), "inliers": len(good),
        "median_residual_px": round(float(np.median(residual)), 3), "matrix": fit.tolist(),
        "covered_sample_box": list(sample_box), "original_candidate_size": list(donor.size),
    })


def _scanline(im, x0, x1, cv2, np):
    rgb = np.asarray(im.convert("RGB"))[:, x0:x1]
    # Compare the edge of each material in a narrow strip and suppress sensor noise.
    lab = cv2.cvtColor(rgb, cv2.COLOR_RGB2LAB).astype("float32").mean(axis=1)
    lab = cv2.GaussianBlur(lab.reshape(-1, 1, 3), (1, 0), sigmaX=.01, sigmaY=1.35)[:, 0]
    return lab


def _seam_shift(reference, proposal, max_shift, cv2, np):
    """Fit a smooth monotone correspondence between the two scanlines."""
    length = len(reference)
    rows = np.arange(0, length, 2)
    shifts = np.arange(-max_shift, max_shift + 1)
    grid = rows[:, None] + shifts
    valid = (grid >= 0) & (grid < length)
    indices = grid.clip(0, length - 1)
    dist = np.abs(reference[rows, None] - proposal[indices])
    cost = (dist @ np.float32((.55, .93, .93))) + .085 * np.abs(shifts) + (~valid) * 2000
    steps = np.arange(len(shifts))
    transition = np.abs(steps[:, None] - steps)
    limits = .95 * transition + (transition > 1) * 2000
    walk = np.empty(cost.shape, dtype=np.int16)
    total = cost[0] + .51 * np.abs(shifts)
    for i in range(1, len(rows)):
        options = total[:, None] + limits
        walk[i] = options.argmin(axis=0)
        total = cost[i] + options[walk[i], steps]
    finish = int(np.argmin(total + .51 * np.abs(shifts)))
    trajectory = np.empty(len(rows), dtype=np.float32)
    for i in range(len(rows) - 1, -1, -1):
        trajectory[i] = shifts[finish]
        if i:
            finish = int(walk[i, finish])
    dense = np.interp(np.arange(length), rows, trajectory).astype("float32")
    dense = cv2.GaussianBlur(dense[:, None], (1, 0), sigmaX=.01, sigmaY=9.0)[:, 0]
    return dense


def calibrate_seam(reference, layer, origin, seam_x, max_shift):
    """Bounded vertical adjustment on the returned band, using only original adjacent pixels."""
    cv2, np = _vision()
    ox, oy = origin
    h = layer.height
    line = seam_x - ox
    if line < 4 or layer.width - line < 3 or h < 24 or max_shift < 1:
        return layer, {"applied": False, "reason": "insufficient_strip"}
    source = reference.crop((seam_x - 5, oy, seam_x, oy + h))
    if source.getchannel("A").getextrema() != (255, 255):
        raise WorkflowError("edge_return_coverage", "原片接缝参考区不完整。")
    a = _scanline(source, 0, 5, cv2, np)
    b = _scanline(layer, line, line + 3, cv2, np)
    field = _seam_shift(a, b, min(max_shift, h // 5), cv2, np)
    dy = np.arange(h, dtype=np.float32)
    lookup = np.clip(dy + field, 0, h - 1).round().astype(int)
    before = np.mean(np.abs(a - b))
    after = np.mean(np.abs(a - b[lookup]))
    if before < 1.5 or after > before * .90 or np.max(np.abs(field)) < 1:
        return layer, {"applied": False, "difference_before": round(float(before), 3),
                       "difference_proposed": round(float(after), 3)}
    x, y = np.meshgrid(np.arange(layer.width, dtype=np.float32), dy)
    fade_x = np.clip((x - line) / (layer.width - line), 0, 1)
    # Correct the join first and gradually release the well-formed outer part.
    taper = np.exp(-3.1 * fade_x**2)
    remapped = cv2.remap(np.asarray(layer.convert("RGB")), x, (y + field[:, None]*taper).astype("float32"),
                         cv2.INTER_CUBIC, borderMode=cv2.BORDER_REPLICATE)
    result = Image.fromarray(remapped)
    result.putalpha(layer.getchannel("A"))
    return result, {"applied": True, "max_shift_px": round(float(np.max(np.abs(field))), 2),
                    "difference_before": round(float(before), 3), "difference_proposed": round(float(after), 3)}
