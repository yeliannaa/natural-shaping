"""Explicit preserve-anchor registration and native-pixel finishing evidence.

Similarity fitting is a suggestion, never face/body detection or acceptance.
Only the imported candidate's original job and responsibility mask can stage it.
"""

import copy
import inspect
import itertools
import json
import math

from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageStat

from .errors import WorkflowError
from .images import composite_patch, image_asset, load_image, number
from .quality import Quality, _difference, _rect
from .storage import identifier, now, project_lock, verify_asset, write_new


OPERATIONS = {"registration_suggest", "registration_preview", "registration_preflight", "registration_state"}
COLLECTIONS = ("registrations", "registration_preflights")


def _json(value):
    return (json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")


def dispatch(request):
    from .project import Project
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS:
        raise WorkflowError("unknown_operation", "Unknown registration operation.")
    if not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply the project directory in 'project'.")
    method = getattr(Registration(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)


def _point(value, label, size):
    if not isinstance(value, (list, tuple)) or len(value) != 2:
        raise WorkflowError("invalid_anchor", label + " must be a two-coordinate point.")
    return [number(value[0], label + " x", 0, size[0] - 1), number(value[1], label + " y", 0, size[1] - 1)]


def _identifier(value, label):
    if not isinstance(value, str) or not value.strip() or len(value) > 200:
        raise WorkflowError("invalid_argument", label + " must be a nonempty identifier up to 200 characters.")
    return value


def _details(value, size):
    if value is None:
        return []
    if not isinstance(value, list) or len(value) > 16:
        raise WorkflowError("invalid_argument", "Supply at most sixteen explicit detail regions.")
    result, seen = [], set()
    for item in value:
        if not isinstance(item, dict) or set(item) != {"id", "label", "rect", "role"}:
            raise WorkflowError("invalid_argument", "Detail regions require exactly id, label, rect and role.")
        key = _identifier(item["id"], "detail id")
        if key in seen or item["role"] not in ("preserve", "authorized_change"):
            raise WorkflowError("invalid_argument", "Detail identifiers must be unique and use an explicit preservation role.")
        if not isinstance(item["label"], str) or not item["label"].strip() or len(item["label"]) > 500:
            raise WorkflowError("invalid_argument", "Supply a nonempty detail label up to 500 characters.")
        seen.add(key)
        result.append({**item, "rect": _rect(item["rect"], size)})
    return result


def _noncollinear(points):
    if len(points) < 3:
        return False
    xs, ys = zip(*points)
    area = (max(xs) - min(xs)) * (max(ys) - min(ys))
    if area < 4:
        return False
    # A very narrow triangle cannot constrain a credible two-dimensional match.
    return any(abs((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]))
               >= max(2, area * .01) for a, b, c in itertools.combinations(points, 3))


def _least_squares(pairs):
    """Orientation-preserving q -> p similarity, no affine shear or reflection."""
    n = len(pairs)
    qx = sum(q[0] for _, q in pairs) / n
    qy = sum(q[1] for _, q in pairs) / n
    px = sum(p[0] for p, _ in pairs) / n
    py = sum(p[1] for p, _ in pairs) / n
    denominator = sum((q[0] - qx) ** 2 + (q[1] - qy) ** 2 for _, q in pairs)
    if denominator < 1e-8:
        raise WorkflowError("degenerate_anchors", "Preserved candidate anchors must span distinct locations.")
    a = sum((q[0] - qx) * (p[0] - px) + (q[1] - qy) * (p[1] - py) for p, q in pairs) / denominator
    b = sum((q[0] - qx) * (p[1] - py) - (q[1] - qy) * (p[0] - px) for p, q in pairs) / denominator
    return a, b, px - a * qx + b * qy, py - b * qx - a * qy


def _apply(point, fit):
    a, b, tx, ty = fit
    x, y = point
    return [a * x - b * y + tx, b * x + a * y + ty]


def _residuals(pairs, fit):
    return [math.dist(source, _apply(candidate, fit)) for source, candidate in pairs]


def _fit(anchors, size):
    pairs = [(item["source_context"], item["candidate_context"]) for item in anchors]
    threshold = max(1.5, min(8.0, math.hypot(*size) * .003))
    best = None
    # Bounded exhaustive hypotheses avoid a random seed and reject isolated bad clicks.
    for subset in itertools.combinations(range(len(pairs)), 2):
        try:
            trial = _least_squares([pairs[i] for i in subset])
        except WorkflowError:
            continue
        residuals = _residuals(pairs, trial)
        inliers = [i for i, residual in enumerate(residuals) if residual <= threshold]
        score = (len(inliers), -sum(residuals[i] ** 2 for i in inliers))
        if best is None or score > best[0]:
            best = score, inliers
    required = max(3, math.ceil(len(pairs) * .75))
    inliers = best[1] if best and len(best[1]) >= required else list(range(len(pairs)))
    fitted = _least_squares([pairs[i] for i in inliers])
    residuals = _residuals(pairs, fitted)
    inliers = [i for i, value in enumerate(residuals) if value <= threshold]
    consensus = (len(inliers) >= required and _noncollinear([pairs[i][0] for i in inliers])
                 and _noncollinear([pairs[i][1] for i in inliers]))
    a, b, tx, ty = fitted
    scale, rotation = math.hypot(a, b), math.degrees(math.atan2(b, a))
    cx, cy = size[0] / 2, size[1] / 2
    dx, dy = a * cx - b * cy + tx - cx, b * cx + a * cy + ty - cy
    shift_limit = min(96.0, max(4.0, min(size) * .08))
    reasons = []
    if not consensus:
        reasons.append("inconsistent_or_degenerate_anchor_consensus")
    if not .9 <= scale <= 1.1:
        reasons.append("scale_outside_0.9_to_1.1")
    if abs(rotation) > 5:
        reasons.append("rotation_exceeds_5_degrees")
    if math.hypot(dx, dy) > shift_limit:
        reasons.append("translation_exceeds_context_limit")
    if scale <= 1e-6:
        reasons.append("noninvertible_transform")
    fit = {"rms_px": math.sqrt(sum(value * value for value in residuals) / len(residuals)),
           "inlier_rms_px": (math.sqrt(sum(residuals[i] ** 2 for i in inliers) / len(inliers)) if inliers else None),
           "max_residual_px": max(residuals), "residual_threshold_px": threshold,
           "residuals": [{"id": item["id"], "pixels": value, "inlier": i in inliers} for i, (item, value) in enumerate(zip(anchors, residuals))],
           "inlier_ids": [anchors[i]["id"] for i in inliers],
           "outlier_ids": [item["id"] for i, item in enumerate(anchors) if i not in inliers],
           "required_inlier_count": required, "translation_limit_px": shift_limit,
           "consensus_noncollinear": consensus, "reflection_or_shear_allowed": False}
    return {"dx": dx, "dy": dy, "scale": scale, "rotation_degrees": rotation,
            "center": [cx, cy]}, fit, reasons


def _warp(candidate, size, transform):
    image = candidate.resize(size, Image.Resampling.LANCZOS) if candidate.size != size else candidate.copy()
    coverage = Image.new("L", size, 255)
    scale, angle = transform["scale"], math.radians(transform["rotation_degrees"])
    a, b = scale * math.cos(angle), scale * math.sin(angle)
    cx, cy = transform["center"]
    tx, ty = cx + transform["dx"] - a * cx + b * cy, cy + transform["dy"] - b * cx - a * cy
    denominator = a * a + b * b
    if denominator < 1e-12:
        raise WorkflowError("registration_not_applicable", "This registration is not invertible.")
    inverse = (a / denominator, b / denominator, (-a * tx - b * ty) / denominator,
               -b / denominator, a / denominator, (b * tx - a * ty) / denominator)
    if any(abs(value) > 1e-9 for value in (transform["dx"], transform["dy"], transform["rotation_degrees"], scale - 1)):
        image = image.transform(size, Image.Transform.AFFINE, inverse, resample=Image.Resampling.BICUBIC, fillcolor=(0, 0, 0, 0))
        coverage = coverage.transform(size, Image.Transform.AFFINE, inverse, resample=Image.Resampling.BILINEAR, fillcolor=0)
    image.info = dict(candidate.info)
    return image, coverage


def _masked_mean(image, mask):
    if mask.getbbox() is None:
        return None
    return ImageStat.Stat(image.convert("RGB"), mask).mean


def _boundary_metrics(before, after, mask):
    binary = mask.point([0] + [255] * 255)
    inner = ImageChops.subtract(binary, binary.filter(ImageFilter.MinFilter(9)))
    outer = ImageChops.subtract(binary.filter(ImageFilter.MaxFilter(9)), binary)
    opaque = ImageChops.multiply(before.getchannel("A").point([0] * 255 + [255]),
                                  after.getchannel("A").point([0] * 255 + [255]))
    inner, outer = ImageChops.multiply(inner, opaque), ImageChops.multiply(outer, opaque)
    old_in, old_out, new_in, new_out = (_masked_mean(image, band) for image, band in
                                     ((before, inner), (before, outer), (after, inner), (after, outer)))
    metrics = {"inner_samples": sum(inner.histogram()[1:]), "outer_samples": sum(outer.histogram()[1:]),
               "band_width_px": 4, "available": bool(old_in and old_out)}
    if metrics["available"]:
        old_delta, new_delta = [a - b for a, b in zip(old_in, old_out)], [a - b for a, b in zip(new_in, new_out)]
        luma = lambda values: .2126 * values[0] + .7152 * values[1] + .0722 * values[2]
        metrics.update({"before_rgb_jump": old_delta, "after_rgb_jump": new_delta,
                        "rgb_jump_change": sum(abs(a - b) for a, b in zip(new_delta, old_delta)) / 3,
                        "before_luma_jump": luma(old_delta), "after_luma_jump": luma(new_delta),
                        "luma_jump_change": abs(luma(new_delta) - luma(old_delta))})
    return metrics, inner


def _detail_shift(before, after):
    """Small edge-only translation evidence; never an automatic second warp."""
    factor = min(1.0, 128 / max(before.size))
    size = (max(1, round(before.width * factor)), max(1, round(before.height * factor)))
    if min(size) < 16:
        return {"available": False, "reason": "detail_too_small"}
    first, second = (image.convert("L").resize(size, Image.Resampling.LANCZOS).filter(ImageFilter.FIND_EDGES)
                     for image in (before, after))
    pad = 6
    box = (pad, pad, size[0] - pad, size[1] - pad)
    reference = first.crop(box)
    if ImageStat.Stat(reference).mean[0] < .5:
        return {"available": False, "reason": "insufficient_edge_texture"}
    baseline, best = None, None
    for dy in range(-4, 5):
        for dx in range(-4, 5):
            probe = second.crop((box[0] + dx, box[1] + dy, box[2] + dx, box[3] + dy))
            error = ImageStat.Stat(ImageChops.difference(reference, probe)).mean[0]
            if dx == dy == 0:
                baseline = error
            score = (error, dx * dx + dy * dy)
            if best is None or score < best[0]:
                best = score, dx, dy
    improvement = baseline - best[0][0]
    return {"available": True, "search_radius_native_px": 4 / factor,
            "after_to_before_dx": -best[1] / factor, "after_to_before_dy": -best[2] / factor,
            "zero_shift_error": baseline, "best_shift_error": best[0][0],
            "error_reduction": improvement,
            "substantial_shift_evidence": math.hypot(best[1], best[2]) >= 1 and improvement >= max(1.0, baseline * .15),
            "interpretation": "Local edge correspondence evidence; texture, expression and lighting still need visual review."}


def _detail_metrics(before, after, estimate_alignment=False):
    delta = ImageStat.Stat(ImageChops.difference(before.convert("RGB"), after.convert("RGB")))
    # Use equal native crops with border excluded so crop edges cannot manufacture texture.
    old_gray, new_gray = before.convert("L"), after.convert("L")
    old_edges, new_edges = old_gray.filter(ImageFilter.FIND_EDGES), new_gray.filter(ImageFilter.FIND_EDGES)
    if min(before.size) > 4:
        box = (2, 2, before.width - 2, before.height - 2)
        old_edges, new_edges = old_edges.crop(box), new_edges.crop(box)
    old_energy, new_energy = ImageStat.Stat(old_edges).mean[0], ImageStat.Stat(new_edges).mean[0]
    means_before, means_after = ImageStat.Stat(before.convert("RGB")).mean, ImageStat.Stat(after.convert("RGB")).mean
    return {"mean_abs_rgb_change": sum(delta.mean) / 3, "before_edge_energy": old_energy,
            "after_edge_energy": new_energy, "edge_energy_ratio": new_energy / old_energy if old_energy > .01 else None,
            "edge_difference": ImageStat.Stat(ImageChops.difference(old_edges, new_edges)).mean[0],
            "mean_rgb_before": means_before, "mean_rgb_after": means_after,
            "alpha_exact": before.getchannel("A").tobytes() == after.getchannel("A").tobytes(),
            "local_alignment": _detail_shift(before, after) if estimate_alignment else {"available": False, "reason": "not_a_preserved_detail"}}


class Registration:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def _load(self, expected_version):
        self.project._reload()
        self.project._expect(expected_version)
        self.project._integrity()
        for key in (*COLLECTIONS, "quality_masks", "quality_reports", "quality_issues", "quality_presets"):
            self.project.data.setdefault(key, [])

    def _record(self, collection, record):
        record = json.loads(_json(record))
        write_new(self.root / collection / (record["id"] + ".json"), _json(record))
        self.project.data[collection].append(record)
        return record

    def _binding(self, candidate_id, expected_version, mask_id=None, *, allow_cancelled=False):
        candidate = self.project._find("candidates", candidate_id)
        self.project._verify_record("candidates", candidate)
        job = self.project._find("jobs", candidate["job_id"])
        self.project._verify_record("jobs", job)
        if candidate["base_version"] != expected_version or job["base_version"] != expected_version:
            raise WorkflowError("stale_job", "Registration requires the candidate's exact current source job.")
        if job["base_sha256"] != self.project._version()["image"]["sha256"]:
            raise WorkflowError("integrity_error", "The candidate job and immutable source hash differ.")
        plan = self.project._find("plans", job["plan_id"])
        if plan["state"] != "confirmed" or self.project._confirmed_plan()["id"] != plan["id"]:
            raise WorkflowError("stale_plan", "Use the current confirmed source plan for registration.")
        base = load_image(verify_asset(self.root, self.project._version()["image"]))
        image = load_image(verify_asset(self.root, candidate["image"]))
        allowed = Image.open(verify_asset(self.root, job["default_mask"])).convert("L")
        protection = Image.new("L", base.size, 0)
        mask_record = None
        # The prepared execution mask is mandatory even when callers omit a mask selector.
        if job.get("execution_id"):
            from .execution import Execution
            execution = Execution(self.project)._execution(job["execution_id"], expected_version)
            objective = next((item for item in execution["objectives"] if item["job_id"] == job["id"]), None)
            if objective is None:
                raise WorkflowError("integrity_error", "The candidate is not part of its declared execution.")
            intrinsic = self.project._find("quality_masks", objective["mask_id"])
            self.project._verify_record("quality_masks", intrinsic)
            allowed = ImageChops.multiply(allowed, Image.open(verify_asset(self.root, intrinsic["mask"])).convert("L"))
            protection = ImageChops.lighter(protection, Image.open(verify_asset(self.root, intrinsic["protection"])).convert("L"))
        # A treatment repair is prepared through the older patch API: its job's
        # default mask is only the issue rectangle. The immutable repair record,
        # not an optional UI selector, binds the actual hard-protected mask.
        repairs = [item for item in self.project.data.get("treatment_repairs", []) if item.get("job_id") == job["id"]]
        issue = (self.project._find("quality_issues", job["issue_id"]) if job.get("issue_id") else None)
        if len(repairs) > 1 or (issue and issue.get("treatment_id") and not repairs):
            raise WorkflowError("integrity_error", "A treatment repair job requires exactly one immutable responsibility record.")
        if repairs:
            repair = repairs[0]
            self.project._verify_record("treatment_repairs", repair)
            if (repair["version_id"] != expected_version or repair["source_sha256"] != job["base_sha256"]
                    or repair["issue_id"] != job.get("issue_id") or issue is None
                    or issue["version_id"] != expected_version or issue["version_sha256"] != job["base_sha256"]
                    or issue.get("treatment_id") != repair["treatment_id"]
                    or issue.get("treatment_objective") != repair["objective_id"]
                    or issue["rect"] != job["rect"] or job["id"] not in issue["repair_jobs"]):
                raise WorkflowError("integrity_error", "The repair responsibility no longer agrees with this job, issue or immutable source.")
            intrinsic = self.project._find("quality_masks", repair["mask_id"])
            self.project._verify_record("quality_masks", intrinsic)
            if (intrinsic["job_id"] != job["id"] or intrinsic["base_version"] != expected_version
                    or intrinsic["base_sha256"] != job["base_sha256"]):
                raise WorkflowError("integrity_error", "The intrinsic repair mask belongs to another job or source.")
            for strategy in self.project.data.get("repair_strategies", []):
                if strategy.get("job_id") != job["id"]:
                    continue
                self.project._verify_record("repair_strategies", strategy)
                if (strategy["repair_id"] != repair["id"] or strategy["mask_id"] != intrinsic["id"]
                        or strategy["version_id"] != expected_version or strategy["source_sha256"] != job["base_sha256"]):
                    raise WorkflowError("integrity_error", "The repair strategy's job, responsibility and source no longer agree.")
                cancelled = False
                for cancellation in self.project.data.get("repair_strategy_cancellations", []):
                    self.project._verify_record("repair_strategy_cancellations", cancellation)
                    if cancellation["strategy_id"] != strategy["id"]:
                        continue
                    if (cancellation["version_id"] != expected_version
                            or cancellation["source_sha256"] != job["base_sha256"]):
                        raise WorkflowError("integrity_error", "The cancelled round and repair source no longer agree.")
                    cancelled = True
                if cancelled and not allow_cancelled:
                    raise WorkflowError("repair_round_cancelled", "This repair round was abandoned; its old registration cannot stage new pixels.")
            allowed = ImageChops.multiply(allowed, Image.open(verify_asset(self.root, intrinsic["mask"])).convert("L"))
            protection = ImageChops.lighter(protection, Image.open(verify_asset(self.root, intrinsic["protection"])).convert("L"))
        if mask_id:
            mask_record = self.project._find("quality_masks", mask_id)
            self.project._verify_record("quality_masks", mask_record)
            if (mask_record["job_id"] != job["id"] or mask_record["base_version"] != expected_version
                    or mask_record["base_sha256"] != job["base_sha256"]):
                raise WorkflowError("stale_mask", "Registration mask must belong to the same candidate job and source.")
            allowed = ImageChops.multiply(allowed, Image.open(verify_asset(self.root, mask_record["mask"])).convert("L"))
            protection = ImageChops.lighter(protection, Image.open(verify_asset(self.root, mask_record["protection"])).convert("L"))
        from .prop_completion import PropCompletion
        intrinsic = PropCompletion(self.project)._job_intrinsic(job, expected_version)
        if intrinsic is not None:
            allowed = ImageChops.multiply(allowed, intrinsic[0])
            protection = ImageChops.lighter(protection, intrinsic[1])
        allowed = ImageChops.multiply(allowed, ImageChops.invert(protection))
        allowed = ImageChops.multiply(allowed, base.getchannel("A").point([0] * 255 + [255]))
        if allowed.getbbox() is None:
            raise WorkflowError("empty_mask", "The original job and hard protection leave no editable opaque pixels.")
        return candidate, job, base, image, allowed, protection, mask_record

    def _registration(self, registration_id, expected_version, *, allow_cancelled=False):
        record = self.project._find("registrations", registration_id)
        self.project._verify_record("registrations", record)
        if record["project_id"] != self.project.data["project_id"] or record["source_version"] != expected_version:
            raise WorkflowError("stale_registration", "The registration belongs to another project or source version.")
        values = self._binding(record["candidate_id"], expected_version, record["mask_id"], allow_cancelled=allow_cancelled)
        candidate, job, _, _, allowed, protection, _ = values
        if (record["candidate_sha256"] != candidate["image"]["sha256"] or record["job_id"] != job["id"]
                or record["source_sha256"] != job["base_sha256"]
                or image_asset(self.root, allowed)["sha256"] != record["allowed_mask"]["sha256"]
                or image_asset(self.root, protection)["sha256"] != record["protection"]["sha256"]):
            raise WorkflowError("integrity_error", "The registration candidate, source or original mask changed.")
        for key in ("allowed_mask", "protection", "overlay"):
            verify_asset(self.root, record[key])
        return record, values

    def _public(self, record):
        result = copy.deepcopy(record)
        for key in ("allowed_mask", "protection", "overlay"):
            if key in result:
                result[key + "_path"] = str(verify_asset(self.root, result[key]))
        for crop in result.get("crops", []):
            for key in ("before", "after", "difference", "mask_overlay"):
                if key in crop:
                    crop[key + "_path"] = str(verify_asset(self.root, crop[key]))
        return result

    def registration_suggest(self, candidate_id, expected_version, anchors, mask_id=None, detail_regions=None):
        if not isinstance(anchors, list) or not 3 <= len(anchors) <= 32:
            raise WorkflowError("invalid_anchor", "Supply three to thirty-two explicit point pairs.")
        with project_lock(self.root):
            self._load(expected_version)
            candidate, job, base, image, allowed, protection, _ = self._binding(candidate_id, expected_version, mask_id)
            ox, oy = job["mapping"]["origin"]
            width, height = job["mapping"]["input_size"]
            details = _details(detail_regions, base.size)
            normalized, ids = [], set()
            for item in anchors:
                if not isinstance(item, dict) or set(item) != {"id", "source", "candidate", "role"}:
                    raise WorkflowError("invalid_anchor", "Each anchor requires exactly id, source, candidate and role.")
                key = _identifier(item["id"], "anchor id")
                if key in ids or item["role"] not in ("preserve", "authorized_change"):
                    raise WorkflowError("invalid_anchor", "Anchor identifiers must be unique and have an explicit preservation role.")
                ids.add(key)
                source = _point(item["source"], "source anchor", base.size)
                generated = _point(item["candidate"], "candidate anchor", image.size)
                sx, sy = source[0] - ox, source[1] - oy
                if not 0 <= sx < width or not 0 <= sy < height:
                    raise WorkflowError("invalid_anchor", "Source anchors must be inside this candidate's native context.")
                normalized.append({**item, "source": source, "candidate": generated,
                    "source_context": [sx, sy], "candidate_context": [(generated[0] + .5) * width / image.width - .5,
                                                                        (generated[1] + .5) * height / image.height - .5]})
            preserved = [item for item in normalized if item["role"] == "preserve"]
            if len(preserved) < 3 or not _noncollinear([item["source_context"] for item in preserved]) or not _noncollinear([item["candidate_context"] for item in preserved]):
                raise WorkflowError("degenerate_anchors", "Use at least three noncollinear preserved points; authorized shape changes cannot constrain registration.")
            transform, fit, reasons = _fit(preserved, (width, height))
            fit["excluded_ids"] = [item["id"] for item in normalized if item["role"] == "authorized_change"]
            overlay = base.copy()
            draw = ImageDraw.Draw(overlay)
            for item in normalized:
                px, py = item["source"]
                gx, gy = _apply(item["candidate_context"], _matrix(transform))
                gx, gy = gx + ox, gy + oy
                color = (80, 210, 130, 255) if item["id"] in fit["inlier_ids"] else (255, 160, 30, 255)
                draw.line((px, py, gx, gy), fill=color, width=2)
                draw.ellipse((px - 4, py - 4, px + 4, py + 4), outline=color, width=2)
            overlay.info = dict(base.info)
            record = {"id": identifier("registration"), "project_id": self.project.data["project_id"], "created_at": now(),
                "source_version": expected_version, "source_sha256": job["base_sha256"], "job_id": job["id"],
                "job_input_sha256": job["input_image"]["sha256"], "candidate_id": candidate_id,
                "candidate_sha256": candidate["image"]["sha256"], "candidate_size": list(image.size),
                "native_context": copy.deepcopy(job["mapping"]), "mask_id": mask_id,
                "allowed_mask": image_asset(self.root, allowed), "protection": image_asset(self.root, protection),
                "anchors": normalized, "detail_regions": details, "transform": transform, "fit": fit,
                "applicable": not reasons, "reasons": reasons, "overlay": image_asset(self.root, overlay), "crops": [],
                "visual_acceptance": "pending", "automatic_adoption": False, "training_authorized": False,
                "coordinate_policy": "source native pixels; candidate original imported pixels; fit and transform use native context pixels",
                "interpretation": "Explicit preserved anchors support a bounded alignment suggestion. They do not establish anatomy or aesthetic quality."}
            record = self._record("registrations", record)
            self.project._event("registration_suggested", registration_id=record["id"], applicable=record["applicable"])
            self.project._save()
            return {"registration": self._public(record)}

    def registration_preview(self, registration_id, expected_version, feather=0, opacity=1):
        feather, opacity = number(feather, "feather", 0, 256), number(opacity, "opacity", 0, 1)
        with project_lock(self.root):
            self._load(expected_version)
            record, (candidate, job, base, image, allowed, _, _) = self._registration(registration_id, expected_version)
            from .prop_completion import PropCompletion
            PropCompletion(self.project)._require_generic_stage(job, expected_version)
            if not record["applicable"]:
                raise WorkflowError("registration_not_applicable", "This suggestion exceeds the bounded transform or lacks a consistent preserved-anchor match.")
            mapped, coverage = _warp(image, tuple(job["mapping"]["input_size"]), record["transform"])
            native_coverage = Image.new("L", base.size, 0)
            native_coverage.paste(coverage, tuple(job["mapping"]["origin"]))
            allowed = ImageChops.multiply(allowed, native_coverage)
            result, patch, effective, checks = composite_patch(base, mapped, job, allowed, feather, opacity)
            if effective.getbbox() is None:
                raise WorkflowError("empty_mask", "The aligned candidate has no support inside its original responsibility.")
            if base.getchannel("A").tobytes() != result.getchannel("A").tobytes():
                raise WorkflowError("protection_failed", "The registration changed the source alpha channel.")
            checks.update({"alpha_preserved": True, "icc_preserved": base.info.get("icc_profile") == result.info.get("icc_profile"),
                           "original_job_mask_only": True, "automatic_adoption": False})
            version = self.project._add_version(result, "composite", "Preserve-anchor aligned candidate preview",
                self.project._confirmed_plan(), checks, job_id=job["id"], candidate_id=candidate["id"],
                base_image=self.project._version()["image"], patch_image=image_asset(self.root, patch),
                effective_mask=image_asset(self.root, effective), parameters={"registration_id": registration_id,
                    "transform": record["transform"], "mask_id": record["mask_id"], "feather": feather, "opacity": opacity,
                    "source_version": expected_version, "source_sha256": job["base_sha256"]})
            preflight = self._preflight(version, self.project._version(), record, record["detail_regions"])
            report = Quality(self.project)._make_report(version, self.project._version(), diagnostics={
                "registration_id": registration_id, "preflight_id": preflight["id"], "transform": record["transform"],
                **checks, "visual_acceptance": "pending"})
            self.project._event("registration_preview_staged", registration_id=registration_id, version_id=version["id"])
            self.project._save()
            return {"registration": self._public(record), "version": self.project._public_version(version),
                    "preflight": self._public(preflight), "report": report}

    def _preflight(self, version, reference, registration, details):
        before, after = (load_image(verify_asset(self.root, item["image"])) for item in (reference, version))
        if before.size != after.size or version["parent_id"] != reference["id"]:
            raise WorkflowError("stale_evidence", "Preflight requires a direct preview on the exact current source canvas.")
        if not version.get("effective_mask"):
            raise WorkflowError("mask_evidence_required", "Preflight requires a saved effective responsibility mask.")
        mask = Image.open(verify_asset(self.root, version["effective_mask"])).convert("L")
        if version.get("job_id"):
            if not version.get("candidate_id"):
                raise WorkflowError("integrity_error", "A job-based preview must retain its exact candidate binding.")
            _, job, _, _, original_allowed, _, _ = self._binding(version["candidate_id"], reference["id"], version.get("parameters", {}).get("mask_id"), allow_cancelled=True)
            if job["id"] != version["job_id"]:
                raise WorkflowError("integrity_error", "The preview job and candidate do not agree.")
            outside_original = ImageChops.multiply(mask, original_allowed.point([255] + [0] * 255))
            if outside_original.getbbox():
                raise WorkflowError("protection_failed", "The preview's effective mask exceeds its original job or hard protection.")
        maximum, difference = _difference(before, after)
        outside = ImageChops.multiply(maximum, mask.point([255] + [0] * 255))
        if outside.getbbox():
            raise WorkflowError("protection_failed", "The staged version changes samples outside its effective mask.")
        metrics, band = _boundary_metrics(before, after, mask)
        alpha_exact = before.getchannel("A").tobytes() == after.getchannel("A").tobytes()
        risks, crops, chosen = [], [], []
        if metrics["available"] and metrics["rgb_jump_change"] >= 8:
            risks.append({"kind": "boundary_color_or_light_change", "state": "review_required",
                          "reason": "The inner/outer band relationship changed; inspect the actual seam crops.",
                          "rgb_jump_change": metrics["rgb_jump_change"], "luma_jump_change": metrics["luma_jump_change"]})
        # Rank local boundary samples by actual RGB change, then retain separated native crops.
        step, side = 128, min(384, before.width, before.height)
        candidates = []
        delta_rgb = ImageChops.difference(before.convert("RGB"), after.convert("RGB"))
        bbox = band.getbbox()
        if bbox:
            for y in range(bbox[1], bbox[3], step):
                for x in range(bbox[0], bbox[2], step):
                    box = (x, y, min(before.width, x + step), min(before.height, y + step))
                    region = band.crop(box)
                    if region.getbbox():
                        value = sum(ImageStat.Stat(delta_rgb.crop(box), region).mean) / 3
                        candidates.append((value, x + (box[2] - x) // 2, y + (box[3] - y) // 2))
            for _, x, y in sorted(candidates, reverse=True):
                if len(chosen) == 4:
                    break
                x, y = max(0, min(before.width - side, x - side // 2)), max(0, min(before.height - side, y - side // 2))
                if any(abs(x - old[0]) < side // 2 and abs(y - old[1]) < side // 2 for old in chosen):
                    continue
                chosen.append([x, y, side, side])
        regions = [{"id": "boundary-" + str(i + 1), "label": "Native mask boundary", "rect": rect, "role": "boundary"}
                   for i, rect in enumerate(chosen)] + details
        detail_results = []
        for region in regions:
            x, y, width, height = region["rect"]
            box = (x, y, x + width, y + height)
            original, rendered = before.crop(box), after.crop(box)
            difference_image = ImageChops.difference(original.convert("RGB"), rendered.convert("RGB"))
            native_metrics = _detail_metrics(original, rendered, region["role"] == "preserve")
            local_mask = mask.crop(box)
            overlay = rendered.copy()
            tint = Image.new("RGBA", rendered.size, (40, 180, 255, 0))
            tint.putalpha(local_mask.point([round(v * .22) for v in range(256)]))
            overlay = Image.alpha_composite(overlay, tint)
            crop = {**copy.deepcopy(region), "before": image_asset(self.root, original), "after": image_asset(self.root, rendered),
                    "difference": image_asset(self.root, difference_image), "mask_overlay": image_asset(self.root, overlay),
                    "native_pixels": True, "metrics": native_metrics}
            crops.append(crop)
            if region["role"] != "boundary":
                detail_results.append({"id": region["id"], "label": region["label"], "role": region["role"], "rect": region["rect"],
                                       **native_metrics, "metric_interpretation": "Changes are review evidence, not a visual verdict."})
                ratio = native_metrics["edge_energy_ratio"]
                if region["role"] == "preserve" and (native_metrics["mean_abs_rgb_change"] >= 5 or (ratio is not None and ratio < .75)):
                    risks.append({"kind": "preserved_detail_changed", "state": "review_required", "detail_id": region["id"],
                                  "rect": region["rect"], "reason": "Explicitly preserved detail changed or lost high-frequency energy; compare the native crop."})
                if region["role"] == "preserve" and native_metrics["local_alignment"].get("substantial_shift_evidence"):
                    risks.append({"kind": "preserved_detail_alignment_evidence", "state": "review_required", "detail_id": region["id"],
                                  "rect": region["rect"], "reason": "A small edge-only offset explains part of the difference; inspect position and connection before deciding a repair."})
        record = {"id": identifier("preflight"), "project_id": self.project.data["project_id"], "created_at": now(),
                  "source_version": reference["id"], "source_sha256": reference["image"]["sha256"],
                  "version_id": version["id"], "version_sha256": version["image"]["sha256"], "reference_version": reference["id"],
                  "registration_id": registration["id"] if registration else None,
                  "job_id": version.get("job_id"), "candidate_id": version.get("candidate_id"),
                  "effective_mask": version["effective_mask"], "native_size": list(before.size),
                  "metrics": {"boundary": metrics, "difference": difference, "details": detail_results,
                              "outside_mask_rgba_exact": True, "alpha_exact": alpha_exact,
                              "icc_exact": before.info.get("icc_profile") == after.info.get("icc_profile")},
                  "risks": risks, "crops": crops, "visual_acceptance": "pending", "user_acceptance": "pending",
                  "training_authorized": False, "automatic_adoption": False,
                  "interpretation": "Light/color changes and reduced texture flag review locations only. Authorized shape or style changes are excluded from preservation risks. No metric validates realism or beauty."}
        return self._record("registration_preflights", record)

    def registration_preflight(self, version_id, expected_version, registration_id=None, detail_regions=None):
        with project_lock(self.root):
            self._load(expected_version)
            version, reference = self.project._version(version_id), self.project._version()
            self.project._integrity(version)
            registration = None
            if registration_id:
                registration, _ = self._registration(registration_id, expected_version, allow_cancelled=True)
                if (version.get("job_id") != registration["job_id"] or version.get("candidate_id") != registration["candidate_id"]
                        or version.get("parameters", {}).get("registration_id") != registration_id):
                    raise WorkflowError("wrong_registration_version", "Review the staged version from this exact registration, candidate and job.")
            details = _details(detail_regions, (reference["image"]["width"], reference["image"]["height"]))
            if detail_regions is None and registration:
                details = registration["detail_regions"]
            record = self._preflight(version, reference, registration, details)
            self.project._event("registration_preflight_saved", preflight_id=record["id"], version_id=version_id)
            self.project._save()
            return {"preflight": self._public(record)}

    def registration_state(self, expected_version):
        with project_lock(self.root):
            self._load(expected_version)
            registrations, preflights = [], []
            for collection, output in (("registrations", registrations), ("registration_preflights", preflights)):
                for record in self.project.data[collection]:
                    self.project._verify_record(collection, record)
                    if record["source_version"] != expected_version:
                        continue
                    if record["project_id"] != self.project.data["project_id"]:
                        raise WorkflowError("integrity_error", "The record belongs to another project.")
                    self.project._integrity(self.project._version(record["source_version"]))
                    if collection == "registrations":
                        self._registration(record["id"], expected_version, allow_cancelled=True)
                    if "version_id" in record:
                        version = self.project._version(record["version_id"])
                        self.project._integrity(version)
                        if version["image"]["sha256"] != record["version_sha256"]:
                            raise WorkflowError("integrity_error", "Preflight pixels no longer match the bound version.")
                    output.append(self._public(record))
            return {"registrations": registrations, "preflights": preflights}


def _matrix(transform):
    scale, angle = transform["scale"], math.radians(transform["rotation_degrees"])
    a, b = scale * math.cos(angle), scale * math.sin(angle)
    cx, cy = transform["center"]
    return a, b, cx + transform["dx"] - a * cx + b * cy, cy + transform["dy"] - b * cx - a * cy
