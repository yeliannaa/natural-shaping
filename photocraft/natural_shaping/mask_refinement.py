"""Immutable raster-based refinement of verified saved responsibility masks.

This module never rewrites a parent record or automatically adopts a version.
Consumers must continue applying their own effective-mask protections.
"""
import base64
import binascii
import copy
import inspect
import json
import os
import re
from contextlib import ExitStack
from io import BytesIO
from pathlib import Path

from PIL import Image, ImageChops, ImageCms

from .errors import WorkflowError
from .images import png_bytes
from .large_refine_admission import SMALL_SOURCE_PIXELS, large_refine_lease
from .prop_completion import PropCompletion
from .quality import Quality, _rect
from .storage import (_is_link_or_reparse, digest, now, project_lock, safe_path,
                      verify_asset, write_immutable_atomic)
from .treatment_protection import confirmed_scope, job_masks

OPERATIONS = {"quality_mask_refine", "quality_mask_refine_guarded",
              "quality_mask_refine_preview", "quality_mask_refine_preview_guarded"}
MAX_SOURCE_PIXELS = 64_000_000
MAX_PREVIEW_SOURCE_PIXELS = 16_000_000
MAX_OPERATIONS = 32
MAX_CROP_EDGE = 1024
MAX_TOUCHED_PIXELS = 8_000_000
MAX_COVERAGE_BASE64 = 1024 * 1024
MAX_PREVIEW_INLINE_BASE64 = 15 * 1024 * 1024


def dispatch(request):
    from .project import Project
    if not isinstance(request, dict):
        raise WorkflowError("invalid_request", "The request must be a JSON object.")
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS:
        raise WorkflowError("unknown_operation", "Unknown mask refinement operation.")
    if not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply the project directory in 'project'.")
    method = getattr(MaskRefinement(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc)) from exc
    try:
        return method(**request)
    except Exception as exc:
        # A cleanup failure can coincide with an otherwise pre-publication
        # unsafe_mask_add rejection. Give cleanup its own protocol code so an
        # older UI cannot mistake the combined failure for permission to drop
        # the pending request; preserve the original error in the message and
        # exception chain for diagnostics.
        if op in ("quality_mask_refine_guarded", "quality_mask_refine_preview_guarded") and getattr(exc, "_large_refine_cleanup_failed", False):
            original_code = exc.code if isinstance(exc, WorkflowError) else "internal_error"
            original_message = exc.message if isinstance(exc, WorkflowError) else str(exc)
            raise WorkflowError("resource_cleanup_failed",
                "Resource lease cleanup failed after " + original_code + ": " + original_message) from exc
        raise


def _json(value):
    return (json.dumps(value, ensure_ascii=False, sort_keys=True, indent=2, allow_nan=False) + "\n").encode("utf-8")


def _hash(value, label):
    if not isinstance(value, str) or not re.fullmatch(r"[0-9a-f]{64}", value):
        raise WorkflowError("invalid_argument", label + " must be a lowercase SHA-256 digest.")
    return value


def _request_id(value):
    if not isinstance(value, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,48}", value):
        raise WorkflowError("invalid_argument", "request_id must be 1 to 48 ASCII letters, digits, underscores or hyphens.")
    return value


def _decode_coverage(item, width, height):
    """Return an exact 8-bit L coverage image, not an external path."""
    if "coverage" in item:
        coverage = item["coverage"]
        if isinstance(coverage, bool) or not isinstance(coverage, int) or not 0 <= coverage <= 255:
            raise WorkflowError("invalid_argument", "Rect coverage must be an integer from 0 to 255.")
        return Image.new("L", (width, height), coverage)
    value = item["coverage_png_base64"]
    if not isinstance(value, str) or len(value) > MAX_COVERAGE_BASE64:
        raise WorkflowError("invalid_argument", "Coverage PNG exceeds its encoded limit.")
    try:
        raw = base64.b64decode(value, validate=True)
    except (binascii.Error, ValueError) as exc:
        raise WorkflowError("invalid_argument", "Coverage PNG must be canonical base64.") from exc
    if base64.b64encode(raw).decode("ascii") != value or len(raw) < 33:
        raise WorkflowError("invalid_argument", "Coverage PNG must be canonical base64.")
    if (raw[:8] != b"\x89PNG\r\n\x1a\n" or raw[12:16] != b"IHDR" or raw[24:26] != b"\x08\x00"
            or int.from_bytes(raw[16:20], "big") != width or int.from_bytes(raw[20:24], "big") != height):
        raise WorkflowError("invalid_argument", "Coverage must be an exact-size, 8-bit grayscale PNG.")
    try:
        with Image.open(BytesIO(raw)) as image:
            if image.format != "PNG" or image.mode != "L" or image.size != (width, height) or getattr(image, "n_frames", 1) != 1:
                raise WorkflowError("invalid_argument", "Coverage must be a single exact-size, 8-bit grayscale PNG.")
            image.load()
            return image.copy()
    except WorkflowError:
        raise
    except (OSError, ValueError, SyntaxError) as exc:
        raise WorkflowError("invalid_argument", "Coverage PNG could not be decoded.") from exc


def _operations(value, size, allow_protection_erase=False):
    if not isinstance(value, list) or not 1 <= len(value) <= MAX_OPERATIONS:
        raise WorkflowError("invalid_argument", "Supply 1 to 32 local operations.")
    result, total_pixels, encoded = [], 0, 0
    for item in value:
        if not isinstance(item, dict):
            raise WorkflowError("invalid_argument", "Each operation must be an object.")
        kind = (item.get("channel"), item.get("action"))
        if kind not in (("target", "add"), ("target", "erase"), ("protection", "add")) and not (allow_protection_erase and kind == ("protection", "erase")):
            raise WorkflowError("invalid_argument", "Use target add/erase or protection add; protection erase is not supported.")
        allowed = {"channel", "action", "rect", "coverage", "coverage_png_base64"}
        if set(item) - allowed or (("coverage" in item) == ("coverage_png_base64" in item)):
            raise WorkflowError("invalid_argument", "Supply exactly one coverage value or inline coverage PNG.")
        x, y, width, height = _rect(item.get("rect"), size)
        if width > MAX_CROP_EDGE or height > MAX_CROP_EDGE:
            raise WorkflowError("invalid_rectangle", "Each refinement rectangle is limited to 1024 by 1024 pixels.")
        total_pixels += width * height
        if total_pixels > MAX_TOUCHED_PIXELS:
            raise WorkflowError("invalid_argument", "Combined local operation area exceeds the limit.")
        encoded += len(item.get("coverage_png_base64", "")) if isinstance(item.get("coverage_png_base64", ""), str) else 0
        if encoded > MAX_COVERAGE_BASE64:
            raise WorkflowError("invalid_argument", "Combined coverage PNG payload exceeds the limit.")
        coverage = _decode_coverage(item, width, height)
        result.append((copy.deepcopy(item), (x, y, x + width, y + height), coverage))
    if all(coverage.getbbox() is None for _, _, coverage in result):
        raise WorkflowError("invalid_argument", "At least one coverage pixel must be nonzero.")
    return result


def _publish_new(path, data):
    """Publish complete bytes without replacing an immutable record or asset.

    A crash can leave a private temporary file but cannot expose a truncated
    final path. Existing identical bytes are accepted for idempotent recovery.
    """
    write_immutable_atomic(path, data)


def _project_directory(root, name):
    """Resolve a required project directory without following it outside root."""
    entry = Path(root) / name
    if _is_link_or_reparse(entry) and not entry.is_dir():
        raise WorkflowError("invalid_path", "A refinement directory link must resolve to an existing directory.")
    folder = safe_path(root, name)
    if not folder.is_dir():
        raise WorkflowError("invalid_path", "A refinement directory is missing or not a directory.")
    return folder


def _asset(root, image, *, publish=True):
    data = png_bytes(image)
    sha = digest(data)
    folder = _project_directory(root, "assets")
    relative = "assets/" + sha + ".png"
    path = folder / (sha + ".png")
    if publish:
        _publish_new(path, data)
    return {"asset": relative, "sha256": sha, "width": image.width, "height": image.height,
            "mode": image.mode, "icc_sha256": digest(image.info["icc_profile"]) if image.info.get("icc_profile") else None}


def _record_bytes(record):
    # Match the project's immutable quality record encoding exactly.
    return (json.dumps(record, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")


def _raster(root, asset, size, label):
    path = verify_asset(root, asset)
    try:
        with Image.open(path) as image:
            if image.mode != "L" or image.size != size or image.format != "PNG":
                raise WorkflowError("mask_size_mismatch", label + " must be a native-size 8-bit grayscale PNG.")
            image.load()
            return image.copy()
    except WorkflowError:
        raise
    except (OSError, ValueError, SyntaxError) as exc:
        raise WorkflowError("integrity_error", label + " cannot be decoded.") from exc


def _saved_overlay(base, target, protection):
    """Produce the byte-identical saved overlay in bounded-height strips.

    The final RGBA image is still full-size. Only the intermediate RGB and L
    images are restricted to a strip; source alpha and ICC remain unchanged.
    """
    overlay = Image.new("RGBA", base.size)
    width, height = base.size
    for top in range(0, height, 256):
        box = (0, top, width, min(height, top + 256))
        source = base.crop(box)
        target_strip = target.crop(box)
        protected = protection.crop(box).point([0] + [255] * 255)
        visible_target = ImageChops.subtract(target_strip, protected)
        rgb = source.convert("RGB")
        blue = Image.new("RGB", source.size, (65, 200, 250))
        orange = Image.new("RGB", source.size, (250, 150, 70))
        rgb = Image.composite(blue, rgb, visible_target.point([round(v * .40) for v in range(256)]))
        rgb = Image.composite(orange, rgb, protected.point([round(v * .55) for v in range(256)]))
        tile = rgb.convert("RGBA")
        tile.putalpha(source.getchannel("A"))
        overlay.paste(tile, (0, top))
    overlay.info = dict(base.info)
    return overlay


def _any_covered(coverage, forbidden):
    touched = coverage.point([0] + [255] * 255)
    return ImageChops.multiply(touched, forbidden).getbbox() is not None


def _target_exceeds_parent_cap(target, allowed, protection):
    """Check the entire saved raster with bounded temporary tiles.

    Applying a child mask can affect the entire image, not only the edited
    crop. A conflict outside the current brush must therefore also reject the
    experimental erase operation instead of being carried into a new child.
    """
    width, height = target.size
    for top in range(0, height, 1024):
        for left in range(0, width, 1024):
            box = (left, top, min(left + 1024, width), min(top + 1024, height))
            cap = ImageChops.subtract(allowed.crop(box), protection.crop(box))
            if ImageChops.subtract(target.crop(box), cap).getbbox() is not None:
                return True
    return False


class MaskRefinement:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def quality_mask_refine(self, expected_version, job_id, parent_mask_id, parent_mask_sha256,
                            parent_protection_sha256, request_id, operations, allow_protection_erase=False):
        """Existing public operation; its resource behavior remains unchanged."""
        return self._quality_mask_refine(expected_version, job_id, parent_mask_id, parent_mask_sha256,
                                         parent_protection_sha256, request_id, operations, guarded=False, allow_protection_erase=allow_protection_erase)

    def quality_mask_refine_guarded(self, expected_version, job_id, parent_mask_id, parent_mask_sha256,
                                    parent_protection_sha256, request_id, operations, allow_protection_erase=False):
        """Explicit experimental admission; large sources are Windows-only."""
        return self._quality_mask_refine(expected_version, job_id, parent_mask_id, parent_mask_sha256,
                                         parent_protection_sha256, request_id, operations, guarded=True, allow_protection_erase=allow_protection_erase)

    def quality_mask_refine_preview(self, expected_version, job_id, parent_mask_id, parent_mask_sha256,
                                    parent_protection_sha256, request_id, operations, rect, allow_protection_erase=False):
        """Read-only native crop of the exact proposed raster refinement."""
        if rect is None:
            raise WorkflowError("invalid_rectangle", "Preview requires an explicit native crop.")
        return self._quality_mask_refine(expected_version, job_id, parent_mask_id, parent_mask_sha256,
                                         parent_protection_sha256, request_id, operations, guarded=False,
                                         allow_protection_erase=allow_protection_erase, preview_rect=rect)

    def quality_mask_refine_preview_guarded(self, expected_version, job_id, parent_mask_id, parent_mask_sha256,
                                            parent_protection_sha256, request_id, operations, rect, allow_protection_erase=False):
        """Use explicit resource admission for preview sources above 8 MP."""
        if rect is None:
            raise WorkflowError("invalid_rectangle", "Preview requires an explicit native crop.")
        return self._quality_mask_refine(expected_version, job_id, parent_mask_id, parent_mask_sha256,
                                         parent_protection_sha256, request_id, operations, guarded=True,
                                         allow_protection_erase=allow_protection_erase, preview_rect=rect)

    def _quality_mask_refine(self, expected_version, job_id, parent_mask_id, parent_mask_sha256,
                             parent_protection_sha256, request_id, operations, *, guarded, allow_protection_erase=False,
                             preview_rect=None):
        if not isinstance(allow_protection_erase, bool):
            raise WorkflowError("invalid_argument", "allow_protection_erase must be boolean.")
        request_id = _request_id(request_id)
        _hash(parent_mask_sha256, "parent_mask_sha256")
        _hash(parent_protection_sha256, "parent_protection_sha256")
        for value, label in ((expected_version, "expected_version"), (job_id, "job_id"), (parent_mask_id, "parent_mask_id")):
            if not isinstance(value, str) or not value or len(value) > 200:
                raise WorkflowError("invalid_argument", label + " must be a nonempty bounded identifier.")
        if not isinstance(operations, list) or not 1 <= len(operations) <= MAX_OPERATIONS:
            raise WorkflowError("invalid_argument", "Supply 1 to 32 local operations.")
        encoded_total = 0
        for item in operations:
            if not isinstance(item, dict) or set(item) - {"channel", "action", "rect", "coverage", "coverage_png_base64"}:
                raise WorkflowError("invalid_argument", "Invalid local operation fields.")
            kind = (item.get("channel"), item.get("action"))
            if kind not in (("target", "add"), ("target", "erase"), ("protection", "add")) and not (allow_protection_erase and kind == ("protection", "erase")):
                raise WorkflowError("invalid_argument", "Use target add/erase or protection add; protection erase is not supported.")
            rect = item.get("rect")
            if (not isinstance(rect, (list, tuple)) or len(rect) != 4
                    or any(isinstance(v, bool) or not isinstance(v, int) or v < 0 or v > MAX_SOURCE_PIXELS for v in rect)):
                raise WorkflowError("invalid_rectangle", "Use a bounded integer native rectangle.")
            if ("coverage" in item) == ("coverage_png_base64" in item):
                raise WorkflowError("invalid_argument", "Supply exactly one coverage value or inline coverage PNG.")
            if "coverage" in item and (isinstance(item["coverage"], bool) or not isinstance(item["coverage"], int)
                                       or not 0 <= item["coverage"] <= 255):
                raise WorkflowError("invalid_argument", "Rect coverage must be an integer from 0 to 255.")
            payload = item.get("coverage_png_base64", "")
            if not isinstance(payload, str):
                raise WorkflowError("invalid_argument", "Coverage PNG must be base64 text.")
            encoded_total += len(payload)
            if encoded_total > MAX_COVERAGE_BASE64:
                raise WorkflowError("invalid_argument", "Combined coverage PNG payload exceeds the limit.")
        request = {"expected_version": expected_version, "job_id": job_id, "parent_mask_id": parent_mask_id,
                   "parent_mask_sha256": parent_mask_sha256, "parent_protection_sha256": parent_protection_sha256,
                   "request_id": request_id, "operations": operations}
        if allow_protection_erase:
            request["allow_protection_erase"] = True
        if any((op["channel"], op["action"]) == ("protection", "erase") for op in operations) and any(
                (op["channel"], op["action"]) == ("target", "add") for op in operations):
            raise WorkflowError("invalid_argument", "Save and inspect protection removal before adding a target.")
        try:
            serialized_request = _json(request)
            request_digest = digest(serialized_request)
            request = json.loads(serialized_request)
            operations = request["operations"]
        except (TypeError, ValueError) as exc:
            raise WorkflowError("invalid_argument", "Request must contain finite JSON values.") from exc
        record_id = "mask-refine-" + digest(request_id.encode("ascii"))[:32]
        with project_lock(self.root), ExitStack() as resource_lease:
            self.project._reload()
            self.project._expect(expected_version)
            self.project._integrity()
            # Validate both parents before decoding full images or publishing
            # any result. Final entries remain unresolved and are inspected by
            # the immutable publisher, including Windows reparse points.
            _project_directory(self.root, "assets")
            record_dir = _project_directory(self.root, "quality_masks")
            version = self.project._version()
            source = version["image"]
            size = (source["width"], source["height"])
            if size[0] * size[1] > MAX_SOURCE_PIXELS:
                raise WorkflowError("preview_too_large", "Raster refinement is limited to 64 million source pixels.")
            if preview_rect is not None:
                if size[0] * size[1] > MAX_PREVIEW_SOURCE_PIXELS or (not guarded and size[0] * size[1] > SMALL_SOURCE_PIXELS):
                    raise WorkflowError("preview_too_large", "Preview is limited to 16 MP, and sources above 8 MP require guarded admission.")
                px, py, pw, ph = _rect(preview_rect, size)
                if pw > MAX_CROP_EDGE or ph > MAX_CROP_EDGE:
                    raise WorkflowError("invalid_rectangle", "Preview crop is limited to 1024 by 1024 pixels.")
                preview_box = (px, py, px + pw, py + ph)
            if guarded and size[0] * size[1] > SMALL_SOURCE_PIXELS:
                # Hold the project lock while checking the source and obtaining
                # the session-scoped resource lease. A non-cooperating writer
                # changing the manifest during admission is detected before any
                # full-frame decoding or result publication.
                admitted_source = copy.deepcopy(source)
                manifest_before = self.project.manifest_path.read_bytes()
                try:
                    if json.loads(manifest_before) != self.project.data:
                        raise WorkflowError("stale_version", "The project changed before large-refinement admission.")
                except (TypeError, ValueError) as exc:
                    raise WorkflowError("stale_version", "The project changed before large-refinement admission.") from exc
                resource_lease.enter_context(large_refine_lease(self.root, size[0] * size[1]))
                self.project._reload()
                self.project._expect(expected_version)
                if self.project.manifest_path.read_bytes() != manifest_before or self.project._version()["image"] != admitted_source:
                    raise WorkflowError("stale_version", "The project or source changed during large-refinement admission.")
                self.project._integrity()
                _project_directory(self.root, "assets")
                record_dir = _project_directory(self.root, "quality_masks")
                version = self.project._version()
                source = version["image"]
            self.project.data.setdefault("quality_masks", [])
            parent = self.project._find("quality_masks", parent_mask_id)
            self.project._verify_record("quality_masks", parent)
            job = self.project._find("jobs", job_id)
            self.project._verify_record("jobs", job)
            if (parent["job_id"] != job_id or parent["base_version"] != expected_version
                    or parent["base_sha256"] != source["sha256"] or job["base_version"] != expected_version
                    or job["base_sha256"] != source["sha256"]):
                raise WorkflowError("stale_mask", "The parent mask, task and source must match exactly.")
            if parent["mask"]["sha256"] != parent_mask_sha256 or parent["protection"]["sha256"] != parent_protection_sha256:
                raise WorkflowError("stale_mask", "The parent mask hashes do not match the requested snapshot.")
            if [parent["width"], parent["height"]] != list(size):
                raise WorkflowError("mask_size_mismatch", "The saved parent mask must match the source canvas.")
            plan, treatment = confirmed_scope(self.project)
            if job["plan_id"] != plan["id"]:
                raise WorkflowError("stale_plan", "The parent task does not match the active confirmed plan.")
            if "treatment_protection" not in job:
                raise WorkflowError("stale_treatment", "Use a task bound to the active confirmed protection scope.")
            allowed, hard = job_masks(self.project, job, size)
            intrinsic = PropCompletion(self.project)._job_intrinsic(job, expected_version)
            if intrinsic is not None:
                allowed = ImageChops.multiply(allowed, intrinsic[0])
                hard = ImageChops.lighter(hard, intrinsic[1])
            target = _raster(self.root, parent["mask"], size, "Parent target")
            protection = _raster(self.root, parent["protection"], size, "Parent protection")
            if ImageChops.subtract(hard, protection).getbbox():
                raise WorkflowError("integrity_error", "The parent protection omits current mandatory protection.")
            parsed = _operations(operations, size, allow_protection_erase)
            # The patch consumer can use the complete child mask and does not
            # independently subtract saved user protection. Therefore reject
            # a conflicting parent anywhere, including outside the brush.
            # This opt-in-only check runs against the untouched parent.
            if (any(item["channel"] == "protection" and item["action"] == "erase"
                    for item, _, _ in parsed)
                    and _target_exceeds_parent_cap(target, allowed, protection)):
                raise WorkflowError("unsafe_mask_parent", "The parent target overlaps protection or exceeds the allowed area; inspect and repair the parent before erasing protection.")
            self.project.data.setdefault("quality_masks", [])
            current = next((record for record in self.project.data["quality_masks"] if record.get("id") == record_id), None)
            if current is not None:
                self.project._verify_record("quality_masks", current)
                if current.get("refine_request_sha256") != request_digest or current.get("refine_request_id") != request_id:
                    raise WorkflowError("mask_refine_conflict", "This request_id is already bound to another refinement.")
                if not isinstance(current.get("created_at"), str):
                    raise WorkflowError("integrity_error", "The saved refinement creation time is invalid.")
            with Image.open(verify_asset(self.root, source)) as original:
                if original.mode != "RGBA" or original.size != size:
                    raise WorkflowError("integrity_error", "The source raster does not match its immutable metadata.")
                original.load()
                # Authorize every target-add against the untouched parent before
                # any operation can modify protection. Only decode each alpha
                # crop, not an additional full-frame alpha or parent copy.
                for item, box, coverage in parsed:
                    if item["channel"] == "target" and item["action"] == "add":
                        bad = allowed.crop(box).point([255] + [0] * 255)
                        alpha = original.crop(box).getchannel("A")
                        bad = ImageChops.lighter(bad, alpha.point([255] * 255 + [0]))
                        bad = ImageChops.lighter(bad, protection.crop(box).point([0] + [255] * 255))
                        bad = ImageChops.lighter(bad, hard.crop(box).point([0] + [255] * 255))
                        if _any_covered(coverage, bad):
                            raise WorkflowError("unsafe_mask_add", "Target add must remain in the allowed task area, opaque source pixels and outside all protection.")
                for item, box, coverage in parsed:
                    channel, action = item["channel"], item["action"]
                    canvas = target if channel == "target" else protection
                    replacement = 255 if action == "add" else 0
                    current_crop = canvas.crop(box)
                    updated = Image.composite(Image.new("L", coverage.size, replacement), current_crop, coverage)
                    if channel == "protection" and action == "erase":
                        updated = ImageChops.lighter(updated, hard.crop(box))
                    canvas.paste(updated, box)
                # Newly added protection wins over target add regardless of
                # operation order; reject the entire conflicting request.
                for item, box, coverage in parsed:
                    if item["channel"] == "target" and item["action"] == "add":
                        bad = protection.crop(box).point([0] + [255] * 255)
                        if _any_covered(coverage, bad):
                            raise WorkflowError("unsafe_mask_add", "Target add overlaps protection added by this request.")
                # Cap only explicitly touched pixels; old saved soft pixels
                # outside the edit are never constrained for a second time.
                for item, box, coverage in parsed:
                    # Removing protection can only increase the permitted cap;
                    # the parent was checked above, so leave its target intact.
                    # Other operations retain their prior capping semantics.
                    if item["channel"] == "protection" and item["action"] == "erase":
                        continue
                    cap = ImageChops.subtract(allowed.crop(box), protection.crop(box))
                    bounded = ImageChops.darker(target.crop(box), cap)
                    target.paste(bounded, box, coverage.point([0] + [255] * 255))
                if preview_rect is not None:
                    source_crop = original.crop(preview_box)
                    target_crop = target.crop(preview_box)
                    protection_crop = protection.crop(preview_box)
                    hard_crop = hard.crop(preview_box)
                    allowed_crop = allowed.crop(preview_box)
                    overlay_crop = _saved_overlay(source_crop, target_crop, protection_crop)

                    def srgb_display(image):
                        # Retain the native-profile outputs for exact pixel
                        # comparison with saved assets. GUI textures do not
                        # interpret ICC, so also provide explicit sRGB.
                        profile = image.info.get("icc_profile")
                        try:
                            output_profile = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB"))
                            rgb = image.convert("RGB")
                            if profile:
                                rgb = ImageCms.profileToProfile(rgb, ImageCms.ImageCmsProfile(BytesIO(profile)),
                                                               output_profile, outputMode="RGB")
                            rgba = rgb.convert("RGBA")
                            rgba.putalpha(image.getchannel("A"))
                            rgba.info = {"icc_profile": output_profile.tobytes()}
                            return rgba
                        except (ImageCms.PyCMSError, OSError, ValueError, TypeError) as exc:
                            raise WorkflowError("color_profile_mismatch", "Cannot convert preview crop to sRGB: " + str(exc)) from exc

                    def inline(image):
                        data = png_bytes(image)
                        return {"png_base64": base64.b64encode(data).decode("ascii"), "sha256": digest(data),
                                "width": image.width, "height": image.height, "mode": image.mode}

                    # Saved protection stores max(user, mandatory), so the
                    # original user layer is not recoverable at overlaps.
                    outputs = {"source": inline(source_crop), "target": inline(target_crop),
                               "protection": inline(protection_crop), "mandatory_protection": inline(hard_crop),
                               "allowed": inline(allowed_crop), "overlay": inline(overlay_crop),
                               "source_display": inline(srgb_display(source_crop)),
                               "overlay_display": inline(srgb_display(overlay_crop))}
                    if sum(len(value["png_base64"]) for value in outputs.values()) > MAX_PREVIEW_INLINE_BASE64:
                        raise WorkflowError("preview_output_too_large", "Choose a smaller preview crop.")
                    root_name = os.path.normcase(str(self.root.resolve(strict=True)))
                    return {"request_id": request_id, "request_sha256": request_digest,
                            "binding": {"project_id": self.project.data.get("project_id"),
                                        "project_root_sha256": digest(("natural-shaping-raster-preview-root-v1\0" + root_name).encode("utf-8")),
                                        "source_version": expected_version, "source_sha256": source["sha256"],
                                        "job_id": job_id, "job_record_sha256": digest(_json(job)),
                                        "parent_mask_id": parent_mask_id, "parent_record_sha256": digest(_json(parent)),
                                        "parent_mask_sha256": parent_mask_sha256,
                                        "parent_protection_sha256": parent_protection_sha256,
                                        "plan_id": plan["id"], "plan_sha256": digest(_json(plan)),
                                        "treatment_id": treatment["id"] if treatment else None,
                                        "treatment_sha256": treatment["content_sha256"] if treatment else None,
                                        "allowed_sha256": digest(allowed.tobytes()),
                                        "mandatory_sha256": digest(hard.tobytes())},
                            "rect": [px, py, pw, ph], "native_size": list(size),
                            "outputs": outputs,
                            "snapshot": "proposed_raster_refinement_only", "project_records_modified": False,
                            "source_pixels_modified": False, "lock_file_may_be_initialized": True,
                            "final_effective_mask": False, "preview_is_confirmation": False,
                            "save_requires_matching_preview": False, "mandatory_protection_reapplied": True,
                            "user_protection_layer_recoverable": False,
                            "protection_semantics": "saved protection combines user and mandatory; overlaps cannot be separated",
                            "native_color_policy": "source and overlay retain the source ICC; these roles are for exact saved-pixel comparison",
                            "display_color_policy": "embedded_icc_to_srgb" if source_crop.info.get("icc_profile") else "untagged_assumed_srgb",
                            "full_frame_mask_decode": True, "may_full_decode_source": True,
                            "resource_reservation": False, "large_admission_used": guarded and size[0] * size[1] > SMALL_SOURCE_PIXELS}
                del allowed
                overlay = _saved_overlay(original, target, protection)
            record_dir = _project_directory(self.root, "quality_masks")
            record_path = record_dir / (record_id + ".json")
            if _is_link_or_reparse(record_path):
                raise WorkflowError("invalid_path", "The immutable refinement record cannot be a link.")
            orphan = None
            if current is None and record_path.exists():
                try:
                    orphan = json.loads(record_path.read_text(encoding="utf-8"))
                except (OSError, ValueError) as exc:
                    raise WorkflowError("integrity_error", "The orphan refinement record is invalid.") from exc
                if (not isinstance(orphan, dict) or orphan.get("refine_request_sha256") != request_digest
                        or orphan.get("refine_request_id") != request_id or not isinstance(orphan.get("created_at"), str)):
                    raise WorkflowError("mask_refine_conflict", "This request_id is already bound to another refinement.")
            publish = current is None and orphan is None
            created_at = current["created_at"] if current is not None else orphan["created_at"] if orphan else now()
            record = {"id": record_id, "job_id": job_id, "base_version": expected_version,
                      "base_sha256": source["sha256"], "created_at": created_at,
                      "width": size[0], "height": size[1], "base_mask": "saved_raster", "strokes": [], "regions": [],
                      "mask": _asset(self.root, target, publish=publish), "protection": _asset(self.root, protection, publish=publish),
                      "overlay": _asset(self.root, overlay, publish=publish),
                      "protection_wins": True, "editable_bbox": list(target.getbbox()) if target.getbbox() else None, "refinement_kind": "raster_derived_v1",
                      "parent_mask_id": parent_mask_id, "parent_mask_sha256": parent_mask_sha256,
                      "parent_protection_sha256": parent_protection_sha256, "refine_request_id": request_id,
                      "refine_request_sha256": request_digest, "refinement_operations": copy.deepcopy(operations),
                      "plan_id": plan["id"], "treatment_id": treatment["id"] if treatment else None,
                      "final_effective_mask": False}
            if current is not None:
                if current != record:
                    raise WorkflowError("integrity_error", "The saved refinement does not match the recomputed request.")
                for key in ("mask", "protection", "overlay"):
                    verify_asset(self.root, current[key])
                return {"mask": Quality(self.project)._mask_public(current), "reused": True,
                        "automatic_adoption": False, "final_effective_mask": False}
            if orphan is not None:
                if orphan != record:
                    raise WorkflowError("integrity_error", "The orphan refinement does not match the recomputed request.")
                # An orphan has no manifest authority. Only publish its assets
                # after replay proves its complete record is the expected one.
                for key, image in (("mask", target), ("protection", protection), ("overlay", overlay)):
                    if _asset(self.root, image) != record[key]:
                        raise WorkflowError("integrity_error", "Recomputed refinement asset changed during recovery.")
            quality = Quality(self.project)
            _publish_new(record_path, _record_bytes(record))
            self.project.data["quality_masks"].append(record)
            self.project._event("responsibility_mask_refined", mask_id=record_id, parent_mask_id=parent_mask_id, job_id=job_id)
            self.project._save()
            return {"mask": quality._mask_public(record), "reused": orphan is not None,
                    "automatic_adoption": False, "final_effective_mask": False}
