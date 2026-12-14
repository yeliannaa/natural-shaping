"""Version-bound responsibility masks, deliberate patch alignment and review evidence.

No generation model or host editor is required. New pixels are staged through the
same immutable composite representation as the original Project workflow.
"""

import copy
import base64
import inspect
import json
from io import BytesIO

from PIL import Image, ImageChops, ImageCms, ImageDraw, ImageFilter, ImageStat

from .errors import WorkflowError
from .images import composite_patch, image_asset, load_image, number, png_bytes
from .presets import (BUILTINS, list_presets, portable_text, recipe_id, text, validate_alignment,
                      validate_recipe, validate_tone)
from .storage import digest, identifier, now, project_lock, safe_path, verify_asset, write_new


OPERATIONS = {"quality_state", "quality_source_preview", "quality_mask_inspect", "region_mask", "plan_preview", "patch_preview", "quality_patch_probe", "quality_report",
              "issue_add", "issue_update", "issue_prepare", "preset_list", "preset_save", "preset_apply",
              "personal_preset_list", "personal_preset_save", "personal_preset_apply", "quality_coverage_check",
              "quality_selection_draft"}
_UNSET = object()


def dispatch(request):
    from .project import Project
    request = dict(request)
    op = request.pop("op", None)
    project = request.pop("project", None)
    if not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply the project directory in 'project'.")
    workflow = Quality(Project(project))
    try:
        method = getattr(workflow, op)
        inspect.signature(method).bind(**request)
        return method(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))


def _json(value):
    return (json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")


def _rect(value, size):
    if (not isinstance(value, (list, tuple)) or len(value) != 4
            or any(isinstance(v, bool) or not isinstance(v, int) for v in value)):
        raise WorkflowError("invalid_rectangle", "rect must be integer [x, y, width, height].")
    x, y, width, height = value
    if x < 0 or y < 0 or width <= 0 or height <= 0 or x + width > size[0] or y + height > size[1]:
        raise WorkflowError("invalid_rectangle", "The rectangle must lie inside its version's native canvas.")
    return list(value)


def _points(value, size, minimum=1):
    if not isinstance(value, list) or not minimum <= len(value) <= 10000:
        raise WorkflowError("invalid_region", "Supply a bounded list of native image coordinates.")
    result = []
    for point in value:
        if not isinstance(point, (list, tuple)) or len(point) != 2:
            raise WorkflowError("invalid_region", "Each point must be [x, y].")
        result.append((number(point[0], "point x", 0, size[0] - 1),
                       number(point[1], "point y", 0, size[1] - 1)))
    return result


def _paint(size, target, strokes, regions):
    """Protection is a union, always applied last, regardless of draw order."""
    if not isinstance(strokes, list) or not isinstance(regions, list) or len(strokes) + len(regions) > 2048:
        raise WorkflowError("invalid_region", "At most 2048 strokes and regions are accepted.")
    protection = Image.new("L", size, 0)
    for kind, items in (("region", regions), ("stroke", strokes)):
        for item in items:
            if not isinstance(item, dict) or item.get("mode") not in ("target", "protect"):
                raise WorkflowError("invalid_region", "Each mark must use mode target or protect.")
            canvas = target if item["mode"] == "target" else protection
            draw = ImageDraw.Draw(canvas)
            if kind == "stroke":
                if set(item) - {"mode", "points", "radius"}:
                    raise WorkflowError("invalid_region", "Stroke accepts only mode, points and radius.")
                points = _points(item.get("points"), size)
                radius = number(item.get("radius", 8), "brush radius", .5, 1024)
                if len(points) > 1:
                    draw.line(points, fill=255, width=max(1, round(radius * 2)), joint="curve")
                for px, py in (points if len(points) == 1 else (points[0], points[-1])):
                    draw.ellipse((px - radius, py - radius, px + radius, py + radius), fill=255)
            else:
                shape = item.get("shape")
                if set(item) - {"mode", "shape", "rect", "points"}:
                    raise WorkflowError("invalid_region", "Region accepts only mode, shape and rectangle or polygon points.")
                if shape == "polygon":
                    draw.polygon(_points(item.get("points"), size, 3), fill=255)
                elif shape in ("rect", "ellipse"):
                    x, y, width, height = _rect(item.get("rect"), size)
                    # Pillow's right/bottom rectangle coordinates are inclusive.
                    getattr(draw, "rectangle" if shape == "rect" else "ellipse")(
                        (x, y, x + width - 1, y + height - 1), fill=255)
                else:
                    raise WorkflowError("invalid_region", "Region shape must be rect, ellipse or polygon.")
    return ImageChops.subtract(target, protection), protection


def _overlay(base, target, protection):
    result = base.copy()
    for mask, color in ((target, (65, 200, 250)), (protection, (250, 150, 70))):
        layer = Image.new("RGBA", base.size, (*color, 0))
        layer.putalpha(mask.point([round(value * .32) for value in range(256)]))
        result = Image.alpha_composite(result, layer)
    result.info = dict(base.info)
    return result


def _difference(before, after):
    channels = ImageChops.difference(before, after).split()
    maximum = Image.new("L", before.size, 0)
    for channel in channels:
        maximum = ImageChops.lighter(maximum, channel)
    histogram = maximum.histogram()
    rgb = ImageStat.Stat(ImageChops.difference(before.convert("RGB"), after.convert("RGB")))
    bbox = maximum.getbbox()
    return maximum, {"changed_pixels": sum(histogram[1:]), "changed_bbox": list(bbox) if bbox else None,
                     "mean_abs_difference": sum(rgb.mean) / 3, "rgb_rms_difference": sum(rgb.rms) / 3}


def _boundary(mask):
    binary = mask.point([0] + [255] * 255)
    # A narrow inward band; never sample the protected side of a drawn edge.
    return ImageChops.subtract(binary, binary.filter(ImageFilter.MinFilter(9)))


def _edge_error(base, mapped, band):
    if band.getbbox() is None:
        return 0.0
    values = ImageStat.Stat(ImageChops.difference(base.convert("RGB"), mapped.convert("RGB")), band).mean
    return sum(values) / 3


def _align(candidate, input_size, alignment):
    mapped = candidate.resize(input_size, Image.Resampling.LANCZOS) if candidate.size != input_size else candidate.copy()
    coverage = Image.new("L", input_size, 255)
    scale, dx, dy = alignment["scale"], alignment["dx"], alignment["dy"]
    if scale != 1 or dx or dy:
        cx, cy = input_size[0] / 2, input_size[1] / 2
        inverse = (1 / scale, 0, cx - (cx + dx) / scale,
                   0, 1 / scale, cy - (cy + dy) / scale)
        mapped = mapped.transform(input_size, Image.Transform.AFFINE, inverse,
                                  resample=Image.Resampling.BICUBIC, fillcolor=(0, 0, 0, 0))
        coverage = coverage.transform(input_size, Image.Transform.AFFINE, inverse,
                                      resample=Image.Resampling.BILINEAR, fillcolor=0)
    return mapped, coverage


class Quality:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def quality_source_preview(self, expected_version, max_side=2048):
        """Version-bound, colour-managed locator only; never a native-detail view."""
        if isinstance(max_side, bool) or not isinstance(max_side, int) or not 256 <= max_side <= 2048:
            raise WorkflowError("invalid_argument", "Preview maximum side must be an integer from 256 to 2048.")
        with project_lock(self.root):
            self._load(expected_version)
            version = self.project._version()
            metadata = version["image"]
            original_size = [metadata["width"], metadata["height"]]
            if original_size[0] * original_size[1] > 64_000_000:
                raise WorkflowError("preview_too_large", "Quality locator is limited to 64 million source pixels; use a bounded native crop.")
            # A canonical version is already an oriented RGBA PNG. Decode it
            # once, thumbnail while open, then copy only the small image.
            with Image.open(verify_asset(self.root, metadata)) as original:
                if list(original.size) != original_size or original.mode != "RGBA":
                    raise WorkflowError("integrity_error", "Canonical source dimensions or mode changed.")
                profile = original.info.get("icc_profile")
                original.thumbnail((max_side, max_side), Image.Resampling.LANCZOS)
                source = original.convert("RGBA")
            try:
                srgb = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB"))
                if profile:
                    incoming = ImageCms.ImageCmsProfile(BytesIO(profile))
                    rgb = ImageCms.profileToProfile(source.convert("RGB"), incoming, srgb, outputMode="RGB", renderingIntent=0)
                    policy = "embedded_icc_to_srgb"
                else:
                    rgb = source.convert("RGB")
                    policy = "untagged_assumed_srgb"
                rgb.putalpha(source.getchannel("A"))
                rgb.info = {"icc_profile": srgb.tobytes()}
            except (ImageCms.PyCMSError, OSError, ValueError, TypeError) as exc:
                raise WorkflowError("color_profile_mismatch", "Cannot create a colour-managed source preview: " + str(exc)) from exc
            record = image_asset(self.root, rgb)
            return {"path": str(verify_asset(self.root, record)), "source_version": expected_version,
                    "source_sha256": version["image"]["sha256"], "native_size": original_size,
                    "preview_size": list(rgb.size), "color_policy": policy,
                    "preview_sha256": record["sha256"], "display_only": True,
                    "native_detail": False, "pixels_modified": False}

    def _checked_mask(self, expected_version, job_id, mask_id, source_record, size):
        from .treatment_protection import confirmed_scope, job_masks
        record = self.project._find("quality_masks", mask_id)
        self.project._verify_record("quality_masks", record)
        job = self.project._find("jobs", job_id)
        self.project._verify_record("jobs", job)
        if (record["job_id"] != job_id or record["base_version"] != expected_version
                or record["base_sha256"] != source_record["sha256"]
                or job["base_version"] != expected_version or job["base_sha256"] != source_record["sha256"]):
            raise WorkflowError("stale_mask", "The mask, job and native source must match exactly.")
        if [record["width"], record["height"]] != list(size):
            raise WorkflowError("mask_size_mismatch", "The saved mask must have the native source dimensions.")
        plan, treatment = confirmed_scope(self.project)
        if job["plan_id"] != plan["id"]:
            raise WorkflowError("stale_plan", "The saved mask does not belong to the active confirmed plan.")
        # An unbound legacy job cannot establish which structured scope it
        # belonged to. Ask for a freshly bound job instead of guessing.
        if "treatment_protection" not in job:
            raise WorkflowError("stale_treatment", "Inspect using a job bound to the current confirmed scope.")
        allowed, hard = job_masks(self.project, job, size)
        return record, job, plan, treatment, allowed, hard

    def quality_selection_draft(self, expected_version, review_tracks, radius,
                                protect_regions=None, protect_strokes=None):
        """Read the confirmed canvas, return editable strokes. Do not create a mask."""
        from .selection_draft import propose
        from .treatment_protection import confirmed_scope, protection_mask
        with project_lock(self.root):
            self._load(expected_version)
            source = self.project._version()["image"]
            if source["width"]*source["height"] > 24000000:
                raise WorkflowError("preview_too_large", "Selection draft exceeds 24 MP.")
            plan, treatment = confirmed_scope(self.project)
            base = load_image(verify_asset(self.root,source))
            result = propose(base,review_tracks,radius,protection_mask(treatment,base.size),
                             [] if protect_regions is None else protect_regions,
                             [] if protect_strokes is None else protect_strokes)
            result.update(base_version=expected_version, base_sha256=source["sha256"],
                          plan_id=plan['id'],treatment_id=treatment['id'] if treatment else None)
            return result

    def quality_coverage_check(self, expected_version, job_id, mask_id, review_tracks):
        """Validate planned landmarks against this job's saved mask before importing a donor."""
        from .structure_review import evaluate
        from .treatment_protection import constrain
        with project_lock(self.root):
            self._load(expected_version)
            source = self.project._version()["image"]
            size = source["width"], source["height"]
            if size[0] * size[1] > 64_000_000:
                raise WorkflowError("preview_too_large", "Coverage check exceeds 64 million pixels.")
            record, _, _, _, allowed, hard = self._checked_mask(
                expected_version, job_id, mask_id, source, size)
            with Image.open(verify_asset(self.root, record["mask"])) as mask, \
                    Image.open(verify_asset(self.root, record["protection"])) as protection:
                if any(im.mode != "L" or im.size != size for im in (mask, protection)):
                    raise WorkflowError("mask_size_mismatch", "Masks must use native dimensions.")
                report = evaluate(review_tracks, constrain(mask, allowed, hard),
                                  ImageChops.lighter(protection, hard))
            report.update(base_version=expected_version, base_sha256=source["sha256"],
                          mask_id=mask_id, mask_sha256=record["mask"]["sha256"], job_id=job_id,
                          review_tracks=review_tracks, final_effective_mask=False)
            return report

    def quality_mask_inspect(self, expected_version, job_id, mask_id, rect):
        """Read an exact saved-mask crop; never assert an operation's final mask.

        PNG files may still be fully decoded by Pillow. All derived PNG bytes
        are returned inline; project records, assets and photos are unchanged.
        """
        with project_lock(self.root):
            self._load(expected_version)
            version = self.project._version()
            source_record = version["image"]
            size = (source_record["width"], source_record["height"])
            if size[0] * size[1] > 64_000_000:
                raise WorkflowError("preview_too_large", "Mask inspection is limited to 64 million source pixels.")
            x, y, width, height = _rect(rect, size)
            if width > 1024 or height > 1024:
                raise WorkflowError("invalid_rectangle", "A native inspection crop is limited to 1024 by 1024 pixels.")
            record, job, plan, treatment, allowed, hard = self._checked_mask(
                expected_version, job_id, mask_id, source_record, size)
            box = (x, y, x + width, y + height)
            hard_crop = hard.crop(box)
            del allowed, hard  # Only validation; never replace the saved mask.
            with Image.open(verify_asset(self.root, source_record)) as image:
                if image.mode != "RGBA" or image.size != size:
                    raise WorkflowError("integrity_error", "The source raster does not match its immutable metadata.")
                profile = image.info.get("icc_profile")
                source_crop = image.crop(box)
            crops = []
            for asset_key in ("mask", "protection"):
                with Image.open(verify_asset(self.root, record[asset_key])) as image:
                    if image.mode != "L" or image.size != size:
                        raise WorkflowError("mask_size_mismatch", "Saved target and protection must be native-size grayscale images.")
                    crops.append(image.crop(box))
            target, protection = crops
            if ImageChops.subtract(hard_crop, protection).getbbox():
                raise WorkflowError("integrity_error", "The saved protection omits the current confirmed hard protection.")
            try:
                srgb = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB"))
                if profile:
                    original_profile = ImageCms.ImageCmsProfile(BytesIO(profile))
                    rgb = ImageCms.profileToProfile(source_crop.convert("RGB"), original_profile, srgb,
                                                   outputMode="RGB", renderingIntent=0)
                    color_policy = "embedded_icc_to_srgb"
                else:
                    rgb = source_crop.convert("RGB")
                    color_policy = "untagged_assumed_srgb"
                alpha = source_crop.getchannel("A")
                source_display = rgb.convert("RGBA")
                source_display.putalpha(alpha)
                source_display.info = {"icc_profile": srgb.tobytes()}
                protected = protection.point([0] + [255] * 255)
                target_visible = ImageChops.subtract(target, protected)
                blue = Image.new("RGB", (width, height), (65, 200, 250))
                orange = Image.new("RGB", (width, height), (250, 150, 70))
                overlay_rgb = Image.composite(blue, rgb, target_visible.point([round(v * .40) for v in range(256)]))
                # This visualization highlights any nonzero saved protection
                # equally; downstream operators still apply their own rules.
                overlay_rgb = Image.composite(orange, overlay_rgb, protected.point([round(v * .55) for v in range(256)]))
                overlay = overlay_rgb.convert("RGBA")
                overlay.putalpha(alpha)
                overlay.info = {"icc_profile": srgb.tobytes()}
            except (ImageCms.PyCMSError, OSError, ValueError, TypeError) as exc:
                raise WorkflowError("color_profile_mismatch", "Cannot colour-manage the inspection crop: " + str(exc)) from exc

            def inline(image):
                data = png_bytes(image)
                return {"png_base64": base64.b64encode(data).decode("ascii"), "sha256": digest(data),
                        "width": image.width, "height": image.height, "mode": image.mode}

            outputs = {"source": inline(source_display), "target": inline(target),
                       "protection": inline(protection), "saved_overlay": inline(overlay)}
            if sum(len(item["png_base64"]) for item in outputs.values()) > 15 * 1024 * 1024:
                raise WorkflowError("preview_output_too_large", "Choose a smaller crop for bounded inline inspection.")
            return {"source_version": expected_version, "source_sha256": source_record["sha256"],
                    "job_id": job_id, "mask_id": mask_id, "plan_id": plan["id"],
                    "treatment_id": treatment["id"] if treatment else None,
                    "mask_sha256": record["mask"]["sha256"], "protection_sha256": record["protection"]["sha256"],
                    "native_size": list(size), "rect": [x, y, width, height], "color_policy": color_policy,
                    "outputs": outputs, "snapshot": "saved_target_and_protection_only",
                    "final_effective_mask": False, "protection_wins_in_overlay": True,
                    "overlay_legend": {"target": "blue scaled by stored target coverage",
                        "protection": "orange at fixed strength for every nonzero saved protection sample",
                        "alpha": "source alpha retained; inspect independent grayscale where overlay is transparent"},
                    "physical_transparency_inferred": False, "source_pixels_modified": False,
                    "project_records_modified": False, "may_full_decode_source": True}

    def _load(self, expected_version=_UNSET):
        self.project._reload()
        if expected_version is not _UNSET:
            self.project._expect(expected_version)
        self.project._integrity()
        for collection in ("quality_masks", "quality_reports", "quality_issues", "quality_presets"):
            self.project.data.setdefault(collection, [])

    def _record(self, collection, record):
        write_new(self.root / collection / (record["id"] + ".json"), _json(record))
        self.project.data[collection].append(record)

    def _mask_public(self, record):
        result = copy.deepcopy(record)
        for key, field in (("mask_path", "mask"), ("protect_path", "protection"), ("overlay_path", "overlay")):
            result[key] = str(verify_asset(self.root, record[field]))
        return result

    def _report_public(self, record):
        result = copy.deepcopy(record)
        result["before_path"] = str(verify_asset(self.root, self.project._version(record["reference_version"])["image"]))
        result["after_path"] = str(verify_asset(self.root, self.project._version(record["version_id"])["image"]))
        for key in ("difference", "overlay"):
            result[key + "_path"] = str(verify_asset(self.root, record[key]))
        for crop in result["crops"]:
            for key in ("before", "after", "difference"):
                crop[key + "_path"] = str(verify_asset(self.root, crop[key]))
        return result

    def quality_state(self, expected_version=None):
        with project_lock(self.root):
            self._load()
            if expected_version is not None:
                self.project._expect(expected_version)
            for collection in ("quality_masks", "quality_reports"):
                for record in self.project.data[collection]:
                    self.project._verify_record(collection, record)
            return {"masks": [self._mask_public(item) for item in self.project.data["quality_masks"]],
                    "reports": [self._report_public(item) for item in self.project.data["quality_reports"]],
                    "issues": copy.deepcopy(self.project.data["quality_issues"]),
                    "presets": list_presets(self.project.data["quality_presets"])}

    def region_mask(self, job_id, expected_version, base_mask="default", strokes=None, regions=None):
        if base_mask not in ("default", "empty"):
            raise WorkflowError("invalid_argument", "base_mask must be default or empty.")
        with project_lock(self.root):
            self._load(expected_version)
            return self._region_mask_locked(job_id, expected_version, base_mask, strokes, regions)

    def _region_mask_locked(self, job_id, expected_version, base_mask, strokes, regions, copied_from_mask_id=None):
        """Save a mask while the caller owns the project lock and has reloaded."""
        if base_mask not in ("default", "empty"):
            raise WorkflowError("invalid_argument", "base_mask must be default or empty.")
        job = self.project._find("jobs", job_id)
        self.project._verify_record("jobs", job)
        if job["base_version"] != expected_version:
            raise WorkflowError("stale_job", "Prepare a mask against the current master job.")
        base = load_image(verify_asset(self.root, self.project._version()["image"]))
        from .treatment_protection import constrain, job_masks
        allowed, inherited_protection = job_masks(self.project, job, base.size)
        target = (Image.open(verify_asset(self.root, job["default_mask"])).convert("L")
                  if base_mask == "default" else Image.new("L", base.size, 0))
        target, protection = _paint(base.size, target, [] if strokes is None else strokes,
                                     [] if regions is None else regions)
        protection = ImageChops.lighter(protection, inherited_protection)
        from .prop_completion import PropCompletion
        intrinsic = PropCompletion(self.project)._job_intrinsic(job, expected_version)
        if intrinsic is not None:
            allowed = ImageChops.multiply(allowed, intrinsic[0])
            protection = ImageChops.lighter(protection, intrinsic[1])
        target = constrain(target, allowed, protection)
        if target.getbbox() is None:
            raise WorkflowError("empty_mask", "The responsibility mask contains no editable pixels in the prepared job.")
        record = {"id": identifier("mask"), "job_id": job_id, "base_version": expected_version,
                  "base_sha256": self.project._version()["image"]["sha256"], "created_at": now(),
                  "width": base.width, "height": base.height, "base_mask": base_mask,
                  "strokes": copy.deepcopy(strokes or []), "regions": copy.deepcopy(regions or []),
                  "mask": image_asset(self.root, target), "protection": image_asset(self.root, protection),
                  "overlay": image_asset(self.root, _overlay(base, target, protection)),
                  "protection_wins": True, "editable_bbox": target.getbbox()}
        if copied_from_mask_id is not None:
            record["copied_from_mask_id"] = copied_from_mask_id
        self._record("quality_masks", record)
        self.project._event("responsibility_mask_saved", mask_id=record["id"], job_id=job_id)
        self.project._save()
        return {"mask": self._mask_public(record)}

    def plan_preview(self, expected_version, plan_id=None, job_id=None, mask_id=None, regions=None, max_height=720, strokes=None,
                     inspect_margins=False):
        if not isinstance(inspect_margins, bool) or (inspect_margins and (mask_id or job_id)):
            raise WorkflowError("invalid_argument", "Check margins on a new polygon draft only.")
        hints = []
        if isinstance(max_height, bool) or not isinstance(max_height, int) or not 120 <= max_height <= 2160:
            raise WorkflowError("invalid_argument", "max_height must be an integer from 120 to 2160.")
        with project_lock(self.root):
            self._load(expected_version)
            if plan_id:
                plan = self.project._find("plans", plan_id)
                if plan["base_version"] != expected_version:
                    raise WorkflowError("stale_plan", "Draw the plan on its current source version.")
            base = load_image(verify_asset(self.root, self.project._version()["image"]))
            if mask_id:
                if regions or strokes:
                    raise WorkflowError("invalid_argument", "Render the saved responsibility mask as-is; save a new mask to apply further marks.")
                record = self.project._find("quality_masks", mask_id)
                self.project._verify_record("quality_masks", record)
                if record["base_version"] != expected_version or (job_id and record["job_id"] != job_id):
                    raise WorkflowError("stale_mask", "The mask does not belong to this version and job.")
                preview = load_image(verify_asset(self.root, record["overlay"]))
                target = Image.open(verify_asset(self.root, record["mask"])).convert("L")
                protection = Image.open(verify_asset(self.root, record["protection"])).convert("L")
            else:
                target = Image.new("L", base.size, 0)
                if job_id:
                    job = self.project._find("jobs", job_id)
                    self.project._verify_record("jobs", job)
                    if job["base_version"] != expected_version:
                        raise WorkflowError("stale_job", "The job belongs to an earlier master.")
                    target = Image.open(verify_asset(self.root, job["default_mask"])).convert("L")
                target, protection = _paint(base.size, target, [] if strokes is None else strokes,
                                             [] if regions is None else regions)
                preview = _overlay(base, target, protection)
                if inspect_margins:
                    from .margin_review import margin_hints
                    hints = margin_hints(base, regions or [], target, protection)
                    if hints:
                        draw = ImageDraw.Draw(preview)
                        for hint in hints:
                            pts = list(map(tuple, hint["region"]["points"]))
                            draw.line(pts + [pts[0]], fill=(255, 60, 180), width=max(2, base.height//420))
            if preview.height > max_height:
                preview = preview.resize((max(1, round(preview.width * max_height / preview.height)), max_height), Image.Resampling.LANCZOS)
            record = image_asset(self.root, preview)
            return {"path": str(verify_asset(self.root, record)), "width": preview.width, "height": preview.height,
                    "native_size": list(base.size), "version_id": expected_version, "plan_id": plan_id,
                    "mask_id": mask_id, "editable_bbox": target.getbbox(), "protected_bbox": protection.getbbox(),
                    "legend": {"blue": "Editable responsibility region", "orange": "Hard protected region"},
                    **({"margin_hints": hints} if inspect_margins else {}),
                    "draft_allowed": True, "pixels_modified": False}

    def _make_report(self, version, reference, rects=None, diagnostics=None):
        self.project._integrity(version)
        self.project._integrity(reference)
        before = load_image(verify_asset(self.root, reference["image"]))
        after = load_image(verify_asset(self.root, version["image"]))
        if before.size != after.size:
            raise WorkflowError("frame_changed", "Quality comparison requires matching native canvases.")
        maximum, metrics = _difference(before, after)
        heat = Image.new("RGBA", before.size, (255, 55, 25, 0))
        heat.putalpha(maximum.point([min(210, value * 4) for value in range(256)]))
        overlay = Image.alpha_composite(before, heat)
        overlay.info = dict(before.info)
        heat_image = Image.merge("RGB", (maximum.point([min(255, value * 4) for value in range(256)]),
                                          maximum.point([min(255, value * 2) for value in range(256)]), maximum))
        if rects is None:
            lineage = set()
            for head in (version, reference):
                ancestor = head
                while ancestor and ancestor["id"] not in lineage:
                    lineage.add(ancestor["id"])
                    ancestor = self.project._version(ancestor["parent_id"]) if ancestor["parent_id"] else None
            known_rects = [issue["rect"] for issue in self.project.data["quality_issues"]
                           if issue["version_id"] in lineage]
            bbox = maximum.getbbox()
            if bbox:
                x0, y0, x1, y1 = bbox
                # Full native detail crops at the edited edge; these are review aids, not defect detections.
                edge = min(512, before.width, before.height)
                center = ((x0 + x1) // 2, (y0 + y1) // 2)
                anchors = [(x0, y0), (x1 - 1, y0), (x0, y1 - 1), (x1 - 1, y1 - 1), center]
                # The whole edit and 32 px of context fit in one native view.
                # Preserve separate issue crops, large edits and legacy reports.
                if ((version.get("parameters", {}).get("detail_mode") is True
                     or version.get("parameters", {}).get("repair_kind"))
                        and max(x1-x0, y1-y0) + 64 <= edge):
                    anchors = [center]
                rects = [[max(0, min(before.width - edge, x - edge // 2)),
                          max(0, min(before.height - edge, y - edge // 2)), edge, edge]
                         for x, y in anchors]
                rects = list({tuple(rect): rect for rect in rects}.values())
            else:
                rects = [[0, 0, min(512, before.width), min(512, before.height)]]
            rects = list({tuple(rect): rect for rect in [*known_rects, *rects]}.values())[:32]
        if not isinstance(rects, list) or len(rects) > 32:
            raise WorkflowError("invalid_argument", "At most 32 detail rectangles are accepted.")
        crops = []
        for rect in rects:
            x, y, width, height = _rect(rect, before.size)
            box = (x, y, x + width, y + height)
            known_issue = next((issue for issue in self.project.data["quality_issues"] if issue["rect"] == list(rect)
                                and issue["version_id"] in (version["id"], reference["id"])), None)
            crops.append({"rect": list(rect), "label": known_issue["label"] if known_issue else "Native detail review",
                          "issue_id": known_issue["id"] if known_issue else None,
                          "before": image_asset(self.root, before.crop(box)),
                          "after": image_asset(self.root, after.crop(box)),
                          "difference": image_asset(self.root, heat_image.crop(box))})
        record = {"id": identifier("quality"), "version_id": version["id"], "reference_version": reference["id"],
                  "version_sha256": version["image"]["sha256"], "reference_sha256": reference["image"]["sha256"],
                  "created_at": now(), "native_size": list(before.size), "metrics": metrics,
                  "difference": image_asset(self.root, heat_image), "overlay": image_asset(self.root, overlay),
                  "crops": crops, "diagnostics": json.loads(_json(diagnostics or {})), "visual_acceptance": "pending",
                  "metric_interpretation": "Pixel differences and boundary discrepancies locate review regions; they do not certify realism, identity or aesthetic quality."}
        self._record("quality_reports", record)
        return self._report_public(record)

    def patch_preview(self, candidate_id, expected_version, mask_id=None, alignment=None, tone=None, feather=0, opacity=1,
                      adaptive=False, detail_mode=False, repair_cores=None, repair_kind=None, sample_offset=None):
        return Quality._render_patch(self, candidate_id, expected_version, mask_id, alignment, tone, feather, opacity,
                                  adaptive, detail_mode, repair_cores, repair_kind, sample_offset, False)

    def quality_patch_probe(self, candidate_id, expected_version, mask_id, alignment=None, tone=None, feather=0, opacity=1,
                            adaptive=False, detail_mode=False, repair_cores=None, repair_kind=None, sample_offset=None,
                            lettering_rect=None, review_goal=None, review_tracks=None, registered_review=False):
        """Project the same composite in memory. Never save a version, report or sidecar."""
        if not mask_id or not adaptive:
            raise WorkflowError("invalid_argument", "Select a saved mask and enable adaptive fusion.")
        from .patch_goals import validate_goal
        validate_goal(review_goal, repair_kind)
        if type(registered_review) is not bool or (registered_review and
                (review_tracks is None or candidate_id is None)):
            raise WorkflowError("invalid_argument", "Registered review requires paths and an external reference.")
        if lettering_rect is not None and (repair_kind != "lettering" or opacity != 1):
            raise WorkflowError("invalid_argument", "An exact lettering core requires lettering at full opacity.")
        return Quality._render_patch(self, candidate_id, expected_version, mask_id, alignment, tone, feather, opacity,
                                  adaptive, detail_mode, repair_cores, repair_kind, sample_offset, True, lettering_rect,
                                  review_goal, review_tracks, registered_review)

    def _render_patch(self, candidate_id, expected_version, mask_id, alignment, tone, feather, opacity,
                      adaptive, detail_mode, repair_cores, repair_kind, sample_offset, probe, lettering_rect=None,
                      review_goal=None, review_tracks=None, registered_review=False):
        from .material_patch import LOCAL, validate_material
        validate_material(repair_kind, sample_offset)
        local_source = repair_kind in LOCAL
        if repair_kind and (not adaptive or detail_mode or tone is not None or not mask_id):
            raise WorkflowError("invalid_argument", "Choose a saved mask and one automatic material mode.")
        if local_source and candidate_id is not None:
            raise WorkflowError("invalid_argument", "Local sampling takes candidate_id=null.")
        if not isinstance(adaptive, bool):
            raise WorkflowError("invalid_argument", "adaptive must be boolean.")
        if repair_cores is not None:
            from .detail_fusion import validate_cores
            validate_cores(repair_cores, detail_mode)
        if not isinstance(detail_mode, bool) or (detail_mode and (not adaptive or tone is not None)):
            raise WorkflowError("invalid_argument", "Detail mode needs adaptive=True and automatic tone.")
        auto_exposure = adaptive and tone is None
        if auto_exposure:
            tone = {"enabled": True, "strength": 1, "max_shift": 32}
        alignment = validate_alignment({} if alignment is None else alignment)
        if local_source and alignment != {"dx": 0, "dy": 0, "scale": 1}:
            raise WorkflowError("invalid_argument", "Local sampling uses native master offsets, not candidate transforms.")
        tone = validate_tone({} if tone is None else tone)
        # Validate before image work, including on degenerate/transparent patches.
        feather, opacity = number(feather, "feather", 0, 256), number(opacity, "opacity", 0, 1)
        with project_lock(self.root):
            self._load(expected_version)
            collection, ident = ("quality_masks", mask_id) if local_source else ("candidates", candidate_id)
            candidate = self.project._find(collection, ident)
            self.project._verify_record(collection, candidate)
            job = self.project._find("jobs", candidate["job_id"])
            self.project._verify_record("jobs", job)
            if job["base_version"] != expected_version or candidate["base_version"] != expected_version:
                raise WorkflowError("stale_job", "Prepare the candidate against the current master before composing.")
            plan = self.project._find("plans", job["plan_id"])
            if plan["state"] != "confirmed":
                raise WorkflowError("plan_confirmation_required", "Confirm the source plan before staging a candidate.")
            base_version = self.project._version()
            if job["base_sha256"] != base_version["image"]["sha256"]:
                raise WorkflowError("integrity_error", "The job base hash differs from the immutable master.")
            if probe and base_version["image"]["width"]*base_version["image"]["height"] > 16000000:
                raise WorkflowError("preview_too_large", "Patch probes support up to 16 million pixels.")
            from .prop_completion import PropCompletion
            PropCompletion(self.project)._require_generic_stage(job, expected_version)
            base = load_image(verify_asset(self.root, base_version["image"]))
            if mask_id:
                record = self.project._find("quality_masks", mask_id)
                self.project._verify_record("quality_masks", record)
                if record["job_id"] != job["id"] or record["base_version"] != expected_version or record["base_sha256"] != job["base_sha256"]:
                    raise WorkflowError("stale_mask", "Mask, candidate job and current version must match.")
                mask = Image.open(verify_asset(self.root, record["mask"])).convert("L")
                verify_asset(self.root, record["protection"])
            else:
                mask = Image.open(verify_asset(self.root, job["default_mask"])).convert("L")
            from .treatment_protection import constrain, job_masks
            allowed, inherited_protection = job_masks(self.project, job, base.size)
            mask = constrain(mask, allowed, inherited_protection)
            if local_source:
                x, y = job["mapping"]["origin"]
                w, h = job["mapping"]["input_size"]
                candidate_image = base.crop((x, y, x+w, y+h))
            else:
                candidate_image = load_image(verify_asset(self.root, candidate["image"]))
            mapped, coverage = _align(candidate_image, tuple(job["mapping"]["input_size"]), alignment)
            master_coverage = Image.new("L", base.size, 0)
            master_coverage.paste(coverage, tuple(job["mapping"]["origin"]))
            mask = ImageChops.multiply(mask, master_coverage)
            mapped_master = Image.new("RGBA", base.size, (0, 0, 0, 0))
            mapped_master.paste(mapped, tuple(job["mapping"]["origin"]))
            band = ImageChops.multiply(_boundary(mask), mapped_master.getchannel("A"))
            before_error = _edge_error(base, mapped_master, band)
            shifts = [0.0, 0.0, 0.0]
            if adaptive:
                from .adaptive_patch import adaptive_patch
                auto_align = not local_source and repair_kind != "lettering" and alignment == {"dx": 0, "dy": 0, "scale": 1}
                requested = mask
                need_source = repair_kind in ("sheer", "fabric_light", "relight", "lettering") or review_goal in ("light", "detail")
                reference = mapped if probe and (need_source or registered_review) else None
                if repair_kind:
                    from .material_patch import material_patch
                    mapped, mask, local = material_patch(base, mapped, mask, job["mapping"]["origin"],
                                                        feather, tone, repair_kind, sample_offset, auto_align)
                else:
                    mapped, mask, local = adaptive_patch(base, mapped, mask, job["mapping"]["origin"],
                                                         feather, tone, auto_align, auto_exposure, detail_mode, repair_cores)
                mapped_master.paste(mapped, tuple(job["mapping"]["origin"]))
            elif tone["enabled"] and band.getbbox():
                source_mean = ImageStat.Stat(base.convert("RGB"), band).mean
                patch_mean = ImageStat.Stat(mapped_master.convert("RGB"), band).mean
                shifts = [max(-tone["max_shift"], min(tone["max_shift"], src - gen)) * tone["strength"]
                          for src, gen in zip(source_mean, patch_mean)]
                channels = [channel.point([max(0, min(255, round(v + shift))) for v in range(256)])
                            for channel, shift in zip(mapped.convert("RGB").split(), shifts)]
                corrected = Image.merge("RGB", channels).convert("RGBA")
                corrected.putalpha(mapped.getchannel("A"))
                mapped = corrected
                mapped_master.paste(mapped, tuple(job["mapping"]["origin"]))
            after_error = _edge_error(base, mapped_master, band)
            result, patch, effective_mask, checks = composite_patch(base, mapped, job, mask,
                                                                    0 if adaptive else feather, opacity)
            if effective_mask.getbbox() is None:
                raise WorkflowError("empty_mask", "No valid aligned candidate pixels remain inside the responsibility mask.")
            parameters = {"feather": feather, "opacity": opacity, "alignment": alignment, "tone": tone,
                          "mask_id": mask_id, "tone_shift": shifts, "alignment_center": "native_context_center"}
            diagnostics = {"seam_before": before_error, "seam_after": after_error,
                           "seam_metric": "mean absolute RGB discrepancy in a 4px inner boundary band",
                           "tone_shift": shifts, "tone_enabled": tone["enabled"], "alignment": alignment,
                           "valid_coverage_bbox": master_coverage.getbbox(), "effective_mask_bbox": effective_mask.getbbox(),
                           "outside_mask_rgba_exact": checks["outside_mask_rgba_exact"],
                           "automatic_alignment": False, "geometry_validated": False}
            if adaptive:
                from .material_patch import inspect_effect
                diagnostics["effect"] = inspect_effect(base, result, requested)
                if repair_kind:
                    parameters.update(repair_kind=repair_kind, sample_offset=sample_offset)
                    diagnostics["tone_enabled"] = repair_kind in ("gloss", "pattern", "relight")
                parameters.update(adaptive=True, local=local)
                if detail_mode:
                    parameters["detail_mode"] = True
                    if repair_cores is not None:
                        parameters["repair_cores"] = repair_cores
                diagnostics.update(adaptive=local, automatic_alignment=auto_align,
                                   composited_seam=_edge_error(base, result, band))
            if probe:
                from .patch_probe import inspect as inspect_patch
                if lettering_rect is not None:
                    _rect(lettering_rect, base.size)
                probe_result = inspect_patch(base, result, requested, effective_mask, repair_kind, feather,
                                             local.get("components", ()), opacity=opacity,
                                             reference=reference, origin=job["mapping"]["origin"],
                                             lettering_rect=lettering_rect, review_goal=review_goal,
                                             repair_cores=repair_cores)
                if review_goal:
                    probe_result["review_goal"] = review_goal
                if review_tracks is not None:
                    from .structure_review import evaluate, attach
                    with Image.open(verify_asset(self.root, record["protection"])) as protected:
                        structure = evaluate(review_tracks, effective_mask, ImageChops.lighter(
                            protected, inherited_protection), base=base, output=result,
                            reference=reference if registered_review else None, origin=job["mapping"]["origin"])
                    if registered_review:
                        from .structure_review import registered_crop
                        registered_crop(probe_result, structure, base, result, reference,
                                        job["mapping"]["origin"], effective_mask, opacity)
                    attach(probe_result, structure, review_tracks, registered_review)
                probe_result.update(base_version=expected_version, base_sha256=job["base_sha256"],
                                    mask_id=mask_id, job_id=job["id"], candidate_id=candidate_id,
                                    parameters=parameters, outside_mask_rgba_exact=checks["outside_mask_rgba_exact"])
                return probe_result
            version = self.project._add_version(result, "composite", "Responsibility-masked candidate preview", plan, checks,
                        job_id=job["id"], candidate_id=candidate_id, patch_image=image_asset(self.root, patch),
                        base_image=base_version["image"], effective_mask=image_asset(self.root, effective_mask), parameters=parameters)
            report = self._make_report(version, base_version, diagnostics=diagnostics)
            diagnostics["mean_abs_difference"] = report["metrics"]["mean_abs_difference"]
            self.project._event("quality_preview_staged", version_id=version["id"], report_id=report["id"])
            self.project._save()
            return {"version": self.project._public_version(version), "diagnostics": diagnostics, "report": report, "mask_id": mask_id}

    def quality_report(self, version_id, reference_version=None, rects=None, expected_version=None):
        with project_lock(self.root):
            self._load()
            if expected_version is not None:
                self.project._expect(expected_version)
            version = self.project._version(version_id)
            reference = self.project._version(reference_version or version["parent_id"] or version["id"])
            report = self._make_report(version, reference, rects)
            self.project._save()
            return {"report": report}

    def _invalidate(self, version, reason):
        version["reviews"]["visual"] = {"state": "pending", "notes": reason, "at": now()}
        version["reviews"]["user"] = {"state": "pending", "notes": reason, "at": now()}
        version["reviews"]["training"] = {"state": "not_authorized"}

    def issue_add(self, version_id, expected_version, rect, label, notes="", evidence_report_id=None):
        label, notes = text(label, "issue label", 500), str(notes)[:6000]
        with project_lock(self.root):
            self._load(expected_version)
            version = self.project._version(version_id)
            self.project._integrity(version)
            rect = _rect(rect, (version["image"]["width"], version["image"]["height"]))
            if evidence_report_id:
                evidence = self.project._find("quality_reports", evidence_report_id)
                self.project._verify_record("quality_reports", evidence)
                if evidence["version_id"] != version_id:
                    raise WorkflowError("stale_evidence", "Issue evidence must show the exact issue version.")
            image = load_image(verify_asset(self.root, version["image"]))
            x, y, width, height = rect
            issue = {"id": identifier("issue"), "version_id": version_id, "version_sha256": version["image"]["sha256"],
                     "rect": rect, "label": label, "notes": notes, "state": "open", "created_at": now(),
                     "evidence_report_id": evidence_report_id,
                     "evidence": image_asset(self.root, image.crop((x, y, x + width, y + height))), "repair_jobs": []}
            self.project.data["quality_issues"].append(issue)
            version["risks"].append({"id": issue["id"], "label": label, "state": "pending", "at": now()})
            self._invalidate(version, "A localized issue was opened on this exact version.")
            self.project._event("quality_issue_opened", issue_id=issue["id"], version_id=version_id)
            self.project._save()
            result = copy.deepcopy(issue)
            result["evidence_path"] = str(verify_asset(self.root, issue["evidence"]))
            return {"issue": result, "version": self.project._public_version(version)}

    def issue_update(self, issue_id, expected_version, state, notes="", repaired_version=None, evidence_report_id=None):
        if state not in ("open", "resolved", "dismissed"):
            raise WorkflowError("invalid_argument", "Issue state must be open, resolved or dismissed.")
        notes = str(notes)[:6000]
        with project_lock(self.root):
            self._load(expected_version)
            issue = self.project._find("quality_issues", issue_id)
            version = self.project._version(issue["version_id"])
            self.project._integrity(version)
            if state == "resolved":
                if issue.get("treatment_id"):
                    raise WorkflowError("treatment_recheck_required", "Recheck this treatment failure against both the original and failed inputs, including the actual defect location, before resolving it.")
                if not repaired_version or not evidence_report_id or repaired_version == version["id"]:
                    raise WorkflowError("repair_evidence_required", "Resolution requires a new repaired descendant version and a quality report for that version.")
                repaired = self.project._version(repaired_version)
                self.project._integrity(repaired)
                ancestor = repaired
                lineage = set()
                while ancestor["parent_id"] and ancestor["id"] not in lineage:
                    lineage.add(ancestor["id"])
                    ancestor = self.project._version(ancestor["parent_id"])
                    if ancestor["id"] == version["id"]:
                        break
                if ancestor["id"] != version["id"]:
                    raise WorkflowError("stale_evidence", "The repaired version must descend from the issue version.")
                evidence = self.project._find("quality_reports", evidence_report_id)
                self.project._verify_record("quality_reports", evidence)
                if evidence["version_id"] != repaired_version:
                    raise WorkflowError("stale_evidence", "The repair report belongs to another version.")
                x, y, width, height = issue["rect"]
                box = (x, y, x + width, y + height)
                original_pixels = load_image(verify_asset(self.root, version["image"])).crop(box)
                repaired_pixels = load_image(verify_asset(self.root, repaired["image"])).crop(box)
                if ImageChops.difference(original_pixels, repaired_pixels).getbbox(alpha_only=False) is None:
                    raise WorkflowError("repair_evidence_required", "The proposed repaired version has no pixel changes inside the issue rectangle.")
                issue.update({"repaired_version": repaired_version, "resolution_report_id": evidence_report_id})
            if state == "dismissed" and not notes.strip():
                raise WorkflowError("dismissal_reason_required", "Record why this issue can be dismissed.")
            issue.update({"state": state, "updated_at": now(), "notes": notes})
            if state == "open":
                issue.pop("repaired_version", None)
                issue.pop("resolution_report_id", None)
                for reviewed in self.project.data["versions"]:
                    if reviewed["id"] == version["id"]:
                        continue
                    for prior_risk in reviewed["risks"]:
                        if prior_risk["id"] == issue_id:
                            prior_risk.update({"state": "pending", "at": now()})
                            self._invalidate(reviewed, "A previously resolved localized issue was reopened.")
            risk = next(item for item in version["risks"] if item["id"] == issue_id)
            # Fixing a descendant cannot retroactively validate the old pixels.
            risk.update({"state": "passed" if state == "dismissed" else "pending", "notes": notes, "at": now()})
            if state == "resolved":
                repaired_risk = next((item for item in repaired["risks"] if item["id"] == issue_id), None)
                if repaired_risk is None:
                    repaired_risk = {"id": issue_id, "label": issue["label"]}
                    repaired["risks"].append(repaired_risk)
                repaired_risk.update({"state": "passed", "notes": notes, "at": now(),
                                      "resolution_report_id": evidence_report_id})
                self._invalidate(repaired, "A localized repair was reviewed; other version checks remain pending.")
            self._invalidate(version, "Localized issue state changed; review this exact version again.")
            self.project._event("quality_issue_updated", issue_id=issue_id, state=state)
            self.project._save()
            return {"issue": copy.deepcopy(issue), "version": self.project._public_version(version)}

    def issue_prepare(self, issue_id, expected_version, padding=None, target_size=None):
        with project_lock(self.root):
            self._load(expected_version)
            issue = self.project._find("quality_issues", issue_id)
            if issue["state"] != "open":
                raise WorkflowError("issue_not_open", "Reopen this issue before preparing another repair.")
            if issue["version_id"] != expected_version:
                raise WorkflowError("issue_version_not_current", "Adopt the issue's exact version before preparing a repair.")
            if issue["version_sha256"] != self.project._version()["image"]["sha256"]:
                raise WorkflowError("integrity_error", "The issue no longer matches its immutable pixel version.")
            job = self.project._prepare_patch_locked(issue["rect"], padding, target_size, issue_id=issue_id)
            issue["repair_jobs"].append(job["id"])
            self.project._event("quality_repair_prepared", issue_id=issue_id, job_id=job["id"])
            self.project._save()
            return {"issue": copy.deepcopy(issue), "job": self.project._public_job(job)}

    def preset_list(self, expected_version=None):
        with project_lock(self.root):
            self._load()
            if expected_version is not None:
                self.project._expect(expected_version)
            return {"presets": list_presets(self.project.data["quality_presets"])}

    def personal_preset_list(self, library_root):
        from .personal_presets import list_personal
        return {"presets": list_personal(library_root)}

    def personal_preset_save(self, library_root, id, label, subject_kind, recipe, replace=False):
        from .personal_presets import save_personal
        return {"preset": save_personal(library_root, id, label, subject_kind, recipe, replace=replace)}

    def personal_preset_apply(self, library_root, id, subject_kind, expected_version):
        from .personal_presets import get_personal
        # Read under the library lock first and release it before the project
        # lock: projects and the shared library never use opposite lock order.
        preset = get_personal(library_root, id, subject_kind)
        with project_lock(self.root):
            self._load(expected_version)
            return {"preset": preset, "recipe": copy.deepcopy(preset["recipe"])}

    def preset_save(self, id, label, recipe):
        id, label, recipe = recipe_id(id), portable_text(text(label, "recipe label", 200)), validate_recipe(recipe)
        if any(item["id"] == id for item in BUILTINS):
            raise WorkflowError("builtin_recipe", "Save a custom preset under a new id; built-in recipes are immutable.")
        with project_lock(self.root):
            self._load()
            item = {"id": id, "label": label, "recipe": recipe, "builtin": False, "updated_at": now()}
            self.project.data["quality_presets"] = [other for other in self.project.data["quality_presets"] if other["id"] != id] + [item]
            self.project._event("recipe_saved", preset_id=id)
            self.project._save()
            return {"preset": copy.deepcopy(item)}

    def preset_apply(self, id, expected_version, create_plan=False):
        if not isinstance(create_plan, bool):
            raise WorkflowError("invalid_argument", "create_plan must be boolean.")
        with project_lock(self.root):
            self._load(expected_version)
            preset = next((item for item in list_presets(self.project.data["quality_presets"]) if item["id"] == id), None)
            if preset is None:
                raise WorkflowError("not_found", "Unknown task preset.")
            recipe = validate_recipe(preset["recipe"])
            result = {"preset": preset, "recipe": recipe}
            if create_plan:
                # Use the same lock and draft-plan representation; never confirm or reshape automatically.
                plan = {"id": identifier("plan"), "base_version": expected_version, "summary": recipe["prompt"],
                        "risks": [{**risk, "state": "pending"} for risk in recipe["risks"]],
                        "state": "draft", "created_at": now(), "preset_id": id,
                        "protection_intent": recipe["protect"]}
                self.project.data["plans"].append(plan)
                self.project._event("plan_created", plan_id=plan["id"], preset_id=id)
                self.project._save()
                result["plan"] = copy.deepcopy(plan)
            return result
