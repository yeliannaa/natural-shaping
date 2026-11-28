"""Fail-closed copying of vector-authored masks to a new editable draft.

Saved masks remain immutable.  Reconstruct pixels under the project lock and
repeat the complete check under that same lock when saving a new mask.
This module does not grant permission to remove confirmed hard protections.
"""
import copy
from contextlib import ExitStack, contextmanager
import inspect
import json
import os
import re
import base64
from io import BytesIO

from PIL import Image, ImageChops, ImageCms

from .errors import WorkflowError
from .quality import Quality, _paint, _rect
from .images import number, png_bytes
from .large_refine_admission import SMALL_SOURCE_PIXELS, large_refine_lease
from .storage import digest, project_lock, safe_path, verify_asset
from .treatment_protection import confirmed_scope, constrain, job_masks
from .prop_completion import PropCompletion

OPERATIONS = {"quality_vector_draft_copy", "quality_vector_draft_copy_guarded",
              "quality_vector_draft_save", "quality_vector_draft_save_guarded",
              "quality_vector_draft_preview", "quality_vector_draft_preview_guarded"}
_READ_ONLY_GUARDED_OPERATIONS = {"quality_vector_draft_copy_guarded", "quality_vector_draft_preview_guarded"}
MAX_SOURCE_PIXELS = 16_000_000
MAX_MASK_BYTES = 32 * 1024 * 1024
MAX_INLINE_BASE64 = 15 * 1024 * 1024
MAX_PREVIEW_EDGE = 1024
MAX_DRAFT_MARKS = 512
MAX_DRAFT_POINTS = 4096
MAX_DRAFT_BYTES = 512 * 1024
MAX_MASK_LINEAGE = 32
_ID = re.compile(r"^[A-Za-z0-9_-]{1,128}$")
_MASK_KEYS = {"id", "job_id", "base_version", "base_sha256", "created_at", "width", "height",
              "base_mask", "strokes", "regions", "mask", "protection", "overlay",
              "protection_wins", "editable_bbox"}
_BINDING_KEYS = {"project_id", "project_root_sha256", "source_version", "source_sha256", "job_id", "job_record_sha256",
                 "plan_id", "plan_sha256", "treatment_id", "treatment_sha256", "mask_id",
                 "mask_record_sha256", "base_mask", "target_sha256", "protection_sha256", "mandatory_sha256",
                 "lineage_sha256", "lineage_depth"}


def dispatch(request):
    from .project import Project
    if not isinstance(request, dict):
        raise WorkflowError("invalid_request", "The request must be a JSON object.")
    request = dict(request)
    op, path = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS or not isinstance(path, str) or not path.strip():
        raise WorkflowError("invalid_request", "Supply a supported operation and project directory.")
    method = getattr(VectorMaskDraft(Project(path)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc)) from exc
    try:
        return method(**request)
    except Exception as exc:
        # A lease cleanup failure must never masquerade as a normal result or
        # an unrelated validation rejection.
        cleanup_failed = (getattr(exc, "_large_refine_cleanup_failed", False)
                          or (isinstance(exc, WorkflowError) and exc.code == "resource_cleanup_failed"))
        if op in _READ_ONLY_GUARDED_OPERATIONS and cleanup_failed:
            original_code = exc.code if isinstance(exc, WorkflowError) else "internal_error"
            raise WorkflowError("resource_cleanup_failed", "Resource lease cleanup failed after " + original_code) from exc
        raise


def _json_hash(value):
    try:
        data = json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"),
                          allow_nan=False).encode("utf-8")
    except (TypeError, ValueError) as exc:
        raise WorkflowError("integrity_error", "The draft source contains invalid metadata.") from exc
    return digest(data)


def _bounded_draft_hash(strokes, regions):
    """Reject oversized or unsupported marks before hashing or raster work."""
    if not isinstance(strokes, list) or not isinstance(regions, list):
        raise WorkflowError("invalid_argument", "Draft strokes and regions must be lists.")
    if len(strokes) + len(regions) > MAX_DRAFT_MARKS:
        raise WorkflowError("draft_too_complex", "Draft mark count exceeds its limit.")
    point_count = 0

    def check_points(points, minimum):
        nonlocal point_count
        if not isinstance(points, list) or len(points) < minimum:
            raise WorkflowError("invalid_region", "Draft points must be a bounded list.")
        point_count += len(points)
        if point_count > MAX_DRAFT_POINTS:
            raise WorkflowError("draft_too_complex", "Draft coordinate count exceeds its limit.")
        for point in points:
            if not isinstance(point, (list, tuple)) or len(point) != 2:
                raise WorkflowError("invalid_region", "Each draft point must be [x, y].")
            number(point[0], "point x", 0, MAX_SOURCE_PIXELS)
            number(point[1], "point y", 0, MAX_SOURCE_PIXELS)

    for stroke in strokes:
        if not isinstance(stroke, dict) or set(stroke) - {"mode", "points", "radius"} or stroke.get("mode") not in ("target", "protect"):
            raise WorkflowError("invalid_region", "A draft stroke has invalid fields.")
        check_points(stroke.get("points"), 1)
        number(stroke.get("radius", 8), "brush radius", .5, 1024)
    for region in regions:
        if not isinstance(region, dict) or set(region) - {"mode", "shape", "rect", "points"} or region.get("mode") not in ("target", "protect"):
            raise WorkflowError("invalid_region", "A draft region has invalid fields.")
        shape = region.get("shape")
        if shape == "polygon":
            if region.get("rect") is not None:
                raise WorkflowError("invalid_region", "A polygon draft must not contain a rectangle.")
            check_points(region.get("points"), 3)
        elif shape in ("rect", "ellipse"):
            rect = region.get("rect")
            if (not isinstance(rect, (list, tuple)) or len(rect) != 4
                    or any(isinstance(v, bool) or not isinstance(v, int) or v < 0 or v > MAX_SOURCE_PIXELS for v in rect)
                    or rect[2] == 0 or rect[3] == 0):
                raise WorkflowError("invalid_rectangle", "A draft rectangle must use bounded integer coordinates.")
            unused_points = region.get("points")
            if unused_points is not None and unused_points != []:
                raise WorkflowError("invalid_region", "A rectangle draft must not contain polygon points.")
        else:
            raise WorkflowError("invalid_region", "Unsupported draft region shape.")
    try:
        data = json.dumps({"strokes": strokes, "regions": regions}, ensure_ascii=False, sort_keys=True,
                          separators=(",", ":"), allow_nan=False).encode("utf-8")
    except (TypeError, ValueError) as exc:
        raise WorkflowError("invalid_argument", "Draft must contain finite JSON values.") from exc
    if len(data) > MAX_DRAFT_BYTES:
        raise WorkflowError("draft_too_complex", "Serialized draft exceeds its byte limit.")
    return digest(data)


def _identifier(value, label):
    if not isinstance(value, str) or _ID.fullmatch(value) is None:
        raise WorkflowError("invalid_argument", label + " must be a bounded project identifier.")
    return value


def _unique(project, collection):
    values = project.data.get(collection)
    if not isinstance(values, list):
        raise WorkflowError("integrity_error", "Missing or invalid " + collection + " index.")
    ids = []
    for value in values:
        if not isinstance(value, dict):
            raise WorkflowError("integrity_error", "Invalid " + collection + " entry.")
        ids.append(_identifier(value.get("id"), collection + " id"))
    if len(ids) != len(set(ids)):
        raise WorkflowError("integrity_error", "Ambiguous duplicate " + collection + " identifier.")


def _load_grayscale(root, asset, size):
    # Read once with a hard byte cap: hash and decode the *same* bytes.  The
    # surrounding project lock coordinates cooperative writers only; it is
    # not a defence against a hostile process replacing directory entries.
    try:
        if not isinstance(asset, dict) or not isinstance(asset.get("asset"), str) or not isinstance(asset.get("sha256"), str):
            raise WorkflowError("integrity_error", "Saved mask metadata is invalid.")
        path = safe_path(root, asset["asset"])
        with path.open("rb") as stream:
            data = stream.read(MAX_MASK_BYTES + 1)
        if len(data) > MAX_MASK_BYTES or digest(data) != asset["sha256"]:
            raise WorkflowError("integrity_error", "A saved mask is too large or its bytes changed.")
        with Image.open(BytesIO(data)) as image:
            if image.format != "PNG" or image.mode != "L" or image.size != size or getattr(image, "n_frames", 1) != 1:
                raise WorkflowError("mask_size_mismatch", "Saved mask must be native-size grayscale.")
            image.load()
            return image.copy()
    except WorkflowError:
        raise
    except (OSError, ValueError) as exc:
        raise WorkflowError("integrity_error", "A saved mask cannot be decoded.") from exc


def _verify_prop_authority(project):
    """Reject hidden/unindexed intrinsic records before assuming a generic job."""
    from .prop_completion import _json as prop_json
    props = project.data.get("prop_completions", [])
    if not isinstance(props, list):
        raise WorkflowError("integrity_error", "The intrinsic prop index is invalid.")
    ids, job_ids = [], []
    for item in props:
        if not isinstance(item, dict):
            raise WorkflowError("integrity_error", "An intrinsic prop record is invalid.")
        ids.append(_identifier(item.get("id"), "prop"))
        job_ids.append(_identifier(item.get("job_id"), "prop job"))
    if len(ids) != len(set(ids)) or len(job_ids) != len(set(job_ids)):
        raise WorkflowError("integrity_error", "The intrinsic prop index is ambiguous.")
    for directory, indexed in (("prop_completions", set(ids)), ("prop_bindings", set(job_ids))):
        path = safe_path(project.root, directory)
        if path.exists() and not path.is_dir():
            raise WorkflowError("integrity_error", "An intrinsic prop directory is invalid.")
        on_disk = {item.stem for item in path.glob("*.json")} if path.exists() else set()
        if on_disk != indexed:
            raise WorkflowError("integrity_error", "Intrinsic prop authority is incomplete.")
    for item in props:
        project._verify_record("prop_completions", item)
        try:
            path = safe_path(project.root, "prop_bindings/" + item["job_id"] + ".json")
            marker = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError) as exc:
            raise WorkflowError("integrity_error", "An intrinsic prop binding cannot be read.") from exc
        if marker != {"job_id": item["job_id"], "prop_id": item["id"], "prop_sha256": digest(prop_json(item))}:
            raise WorkflowError("integrity_error", "An intrinsic prop binding changed.")


class VectorMaskDraft:
    def __init__(self, project):
        self.project, self.root = project, project.root

    @contextmanager
    def _admission_locked(self, expected_version, *, guarded):
        """Hold the project lock and admit large work before any mask decode."""
        _identifier(expected_version, "version")
        with project_lock(self.root), ExitStack() as leases:
            self.project._reload()
            self.project._expect(expected_version)
            self.project._integrity()
            source = self.project._version()["image"]
            size = (source["width"], source["height"])
            if (not all(isinstance(x, int) and not isinstance(x, bool) and x > 0 for x in size)
                    or size[0] * size[1] > MAX_SOURCE_PIXELS):
                raise WorkflowError("preview_too_large", "Vector draft operations are limited to 16 million source pixels.")
            pixels = size[0] * size[1]
            if pixels > SMALL_SOURCE_PIXELS:
                if not guarded:
                    raise WorkflowError("resource_admission_required", "Sources over 8 MP require the guarded operation.")
                admitted_source = copy.deepcopy(source)
                manifest_before = self.project.manifest_path.read_bytes()
                try:
                    if json.loads(manifest_before) != self.project.data:
                        raise WorkflowError("stale_version", "The project changed before resource admission.")
                except (TypeError, ValueError) as exc:
                    raise WorkflowError("stale_version", "The project changed before resource admission.") from exc
                leases.enter_context(large_refine_lease(self.root, pixels))
                self.project._reload()
                self.project._expect(expected_version)
                if self.project.manifest_path.read_bytes() != manifest_before or self.project._version()["image"] != admitted_source:
                    raise WorkflowError("stale_version", "The project or source changed during resource admission.")
                self.project._integrity()
            yield {"size": size, "large_admission_used": pixels > SMALL_SOURCE_PIXELS}

    def _verified_locked(self, expected_version, job_id, mask_id):
        """Reconstruct both assets while owning the project lock; never write."""
        for value, name in ((expected_version, "version"), (job_id, "job"), (mask_id, "mask")):
            _identifier(value, name)
        quality = Quality(self.project)
        quality._load(expected_version)
        for collection in ("versions", "plans", "jobs", "quality_masks"):
            _unique(self.project, collection)
        if not self.project._status_locked()["plan_authority_complete"]:
            raise WorkflowError("integrity_error", "Confirmed treatment authority is incomplete.")
        _verify_prop_authority(self.project)
        record = self.project._find("quality_masks", mask_id)
        job = self.project._find("jobs", job_id)
        self.project._verify_record("quality_masks", record)
        self.project._verify_record("jobs", job)
        keys = set(record)
        if keys not in (_MASK_KEYS, _MASK_KEYS | {"copied_from_mask_id"}) or record.get("base_mask") not in ("empty", "default"):
            raise WorkflowError("unsupported_mask_provenance", "Only complete empty- or default-base vector masks can be copied.")
        _bounded_draft_hash(record.get("strokes"), record.get("regions"))
        if "treatment_protection" not in job:
            raise WorkflowError("unsupported_mask_provenance", "Unbound legacy jobs cannot be copied.")
        source = self.project._version()["image"]
        size = (source["width"], source["height"])
        if (not all(isinstance(x, int) and not isinstance(x, bool) and x > 0 for x in size)
                or size[0] * size[1] > MAX_SOURCE_PIXELS):
            raise WorkflowError("preview_too_large", "Vector copy is limited to 16 million source pixels.")
        if (record["job_id"] != job_id or record["base_version"] != expected_version
                or record["base_sha256"] != source["sha256"] or job["base_version"] != expected_version
                or job["base_sha256"] != source["sha256"] or [record["width"], record["height"]] != list(size)):
            raise WorkflowError("stale_mask", "The source, job and saved mask must match exactly.")
        # Each saved child contains a complete vector recipe, not a delta.
        # Validate the bounded ancestry as provenance, then independently
        # reconstruct the requested child's pixels below. Recheck the chain on
        # every preview and save so a changed ancestor invalidates the draft.
        lineage, seen, ancestor = [], set(), record
        for _ in range(MAX_MASK_LINEAGE):
            ancestor_id = _identifier(ancestor.get("id"), "ancestor mask")
            if ancestor_id in seen:
                raise WorkflowError("unsupported_mask_provenance", "Mask ancestry contains a cycle.")
            seen.add(ancestor_id)
            self.project._verify_record("quality_masks", ancestor)
            if (set(ancestor) not in (_MASK_KEYS, _MASK_KEYS | {"copied_from_mask_id"})
                    or ancestor.get("base_mask") != record["base_mask"]
                    or ancestor.get("job_id") != job_id or ancestor.get("base_version") != expected_version
                    or ancestor.get("base_sha256") != source["sha256"]
                    or [ancestor.get("width"), ancestor.get("height")] != list(size)):
                raise WorkflowError("unsupported_mask_provenance", "Mask ancestry does not match this source, job and base.")
            _bounded_draft_hash(ancestor.get("strokes"), ancestor.get("regions"))
            for field in ("mask", "protection", "overlay"):
                verify_asset(self.root, ancestor[field])
            lineage.append({"id": ancestor_id, "sha256": _json_hash(ancestor)})
            parent_id = ancestor.get("copied_from_mask_id")
            if parent_id is None:
                if "copied_from_mask_id" in ancestor:
                    raise WorkflowError("unsupported_mask_provenance", "Copied mask must name its parent.")
                break
            _identifier(parent_id, "parent mask")
            ancestor = self.project._find("quality_masks", parent_id)
        else:
            raise WorkflowError("unsupported_mask_provenance", "Mask ancestry exceeds its supported limit.")
        plan, treatment = confirmed_scope(self.project)
        if plan["id"] != job["plan_id"]:
            raise WorkflowError("stale_plan", "The job must use the current confirmed plan.")
        # Ordinary plans live in the mutable manifest without their own immutable
        # record.  A verified, confirmed treatment binds its content hash to an
        # immutable record; do not infer equivalent authority for older plans.
        if treatment is None:
            raise WorkflowError("unsupported_mask_provenance", "A confirmed, source-bound treatment is required.")
        verify_asset(self.root, source)
        verify_asset(self.root, job["input_image"])
        verify_asset(self.root, record["overlay"])
        allowed, mandatory = job_masks(self.project, job, size)
        if PropCompletion(self.project)._job_intrinsic(job, expected_version) is not None:
            raise WorkflowError("unsupported_mask_provenance", "Intrinsic prop masks are not supported by vector copy.")
        # For default-base drafts, reconstruct from the job's verified actual
        # raster, not an all-zero image or a client-supplied approximation.
        # The immutable job record binds its asset digest. Read/hash/decode the
        # same bounded bytes under the project lock on every copy/preview/save.
        base_target = (_load_grayscale(self.root, job.get("default_mask"), size)
                       if record["base_mask"] == "default" else Image.new("L", size, 0))
        target, user_protection = _paint(size, base_target, record["strokes"], record["regions"])
        protection = ImageChops.lighter(user_protection, mandatory)
        target = constrain(target, allowed, protection)
        stored_target = _load_grayscale(self.root, record["mask"], size)
        stored_protection = _load_grayscale(self.root, record["protection"], size)
        if (ImageChops.difference(target, stored_target).getbbox() is not None
                or ImageChops.difference(protection, stored_protection).getbbox() is not None):
            raise WorkflowError("mask_reconstruction_mismatch", "Stored target or protection is not reproduced by its vector records.")
        if target.getbbox() is None or list(target.getbbox()) != record["editable_bbox"] or record["protection_wins"] is not True:
            raise WorkflowError("integrity_error", "The vector mask metadata does not match its saved pixels.")
        mandatory_sha = digest(mandatory.tobytes())
        root_name = os.path.normcase(str(self.root.resolve(strict=True)))
        root_sha = digest(("natural-shaping-vector-draft-root-v1\0" + root_name).encode("utf-8"))
        binding = {"project_id": _identifier(self.project.data.get("project_id"), "project"),
                   "project_root_sha256": root_sha,
                   "source_version": expected_version, "source_sha256": source["sha256"],
                   "job_id": job_id, "job_record_sha256": _json_hash(job),
                   "plan_id": plan["id"], "plan_sha256": _json_hash(plan),
                   "treatment_id": treatment["id"] if treatment else None,
                   "treatment_sha256": treatment["content_sha256"] if treatment else None,
                   "mask_id": mask_id, "mask_record_sha256": _json_hash(record), "base_mask": record["base_mask"],
                   "target_sha256": record["mask"]["sha256"], "protection_sha256": record["protection"]["sha256"],
                   "mandatory_sha256": mandatory_sha, "lineage_sha256": _json_hash(lineage),
                   "lineage_depth": len(lineage)}
        return binding, copy.deepcopy(record["strokes"]), copy.deepcopy(record["regions"]), list(size), bool(mandatory.getbbox())

    def quality_vector_draft_copy(self, expected_version, job_id, mask_id):
        return self._copy(expected_version, job_id, mask_id, guarded=False)

    def quality_vector_draft_copy_guarded(self, expected_version, job_id, mask_id):
        return self._copy(expected_version, job_id, mask_id, guarded=True)

    def _copy(self, expected_version, job_id, mask_id, *, guarded):
        with self._admission_locked(expected_version, guarded=guarded) as admission:
            binding, strokes, regions, size, mandatory = self._verified_locked(expected_version, job_id, mask_id)
            return {"binding": binding, "strokes": strokes, "regions": regions, "native_size": size,
                    "saved_mask_modified": False, "project_records_modified": False,
                    "requires_mandatory_protection_display": mandatory,
                    "copy_is_not_a_confirmation": True, "save_requires_revalidation": True,
                    "save_is_idempotent": False, "ambiguous_save_requires_inspection": True,
                    "large_admission_used": admission["large_admission_used"], "resource_reservation": False}

    def quality_vector_draft_preview(self, binding, strokes, regions, rect, request_id):
        """Read-only native crop; the ordinary path admits at most 8 MP sources."""
        return self._preview(binding, strokes, regions, rect, request_id, guarded=False)

    def quality_vector_draft_preview_guarded(self, binding, strokes, regions, rect, request_id):
        """Explicit Windows resource admission for sources over 8 MP, up to 16 MP."""
        return self._preview(binding, strokes, regions, rect, request_id, guarded=True)

    def _preview(self, binding, strokes, regions, rect, request_id, *, guarded):
        if not isinstance(binding, dict) or set(binding) != _BINDING_KEYS:
            raise WorkflowError("invalid_argument", "Supply the exact path-free vector draft binding.")
        _identifier(request_id, "preview request")
        draft_hash = _bounded_draft_hash(strokes, regions)
        with self._admission_locked(binding.get("source_version"), guarded=guarded) as admission:
            source = self.project._version()["image"]
            size = admission["size"]
            x, y, width, height = _rect(rect, size)
            if width > MAX_PREVIEW_EDGE or height > MAX_PREVIEW_EDGE:
                raise WorkflowError("invalid_rectangle", "A native preview crop is limited to 1024 by 1024 pixels.")
            actual, _, _, verified_size, _ = self._verified_locked(binding.get("source_version"), binding.get("job_id"), binding.get("mask_id"))
            if binding != actual or verified_size != list(size):
                raise WorkflowError("stale_draft", "Source, plan, job or saved mask changed; make a new copy.")
            job = self.project._find("jobs", actual["job_id"])
            allowed, mandatory = job_masks(self.project, job, size)
            # _verified_locked already excludes intrinsic prop jobs and checks
            # the saved vector parent.  Recompute the proposed draft with the
            # exact same operations as the save path; do not paint only marks.
            base_target = (_load_grayscale(self.root, job.get("default_mask"), size)
                           if actual["base_mask"] == "default" else Image.new("L", size, 0))
            target, user_protection = _paint(size, base_target, strokes, regions)
            protection = ImageChops.lighter(user_protection, mandatory)
            target = constrain(target, allowed, protection)
            editable = target.getbbox() is not None
            box = (x, y, x + width, y + height)
            target_crop, user_crop, hard_crop, protection_crop, allowed_crop = (
                image.crop(box) for image in (target, user_protection, mandatory, protection, allowed))
            try:
                with Image.open(verify_asset(self.root, source)) as image:
                    if image.mode != "RGBA" or image.size != size:
                        raise WorkflowError("integrity_error", "The source raster does not match immutable metadata.")
                    profile = image.info.get("icc_profile")
                    source_crop = image.crop(box)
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
                blue = Image.new("RGB", (width, height), (65, 200, 250))
                orange = Image.new("RGB", (width, height), (250, 150, 70))
                purple = Image.new("RGB", (width, height), (180, 85, 235))
                overlay_rgb = Image.composite(blue, rgb, target_crop.point([round(v * .40) for v in range(256)]))
                # User and mandatory protection are distinct; mandatory is
                # composited last and wins on overlap. Any nonzero protection
                # is visible; the grayscale outputs retain original coverage.
                overlay_rgb = Image.composite(orange, overlay_rgb, user_crop.point([0] + [round(255 * .55)] * 255))
                overlay_rgb = Image.composite(purple, overlay_rgb, hard_crop.point([0] + [round(255 * .65)] * 255))
                overlay = overlay_rgb.convert("RGBA")
                overlay.putalpha(alpha)
                overlay.info = {"icc_profile": srgb.tobytes()}
            except WorkflowError:
                raise
            except (ImageCms.PyCMSError, OSError, ValueError, TypeError) as exc:
                raise WorkflowError("color_profile_mismatch", "Cannot colour-manage the preview crop: " + str(exc)) from exc

            def inline(image):
                data = png_bytes(image)
                return {"png_base64": base64.b64encode(data).decode("ascii"), "sha256": digest(data),
                        "width": image.width, "height": image.height, "mode": image.mode}

            outputs = {"source": inline(source_display), "target": inline(target_crop),
                       "user_protection": inline(user_crop), "mandatory_protection": inline(hard_crop),
                       "protection": inline(protection_crop), "allowed": inline(allowed_crop),
                       "overlay": inline(overlay)}
            if sum(len(item["png_base64"]) for item in outputs.values()) > MAX_INLINE_BASE64:
                raise WorkflowError("preview_output_too_large", "Choose a smaller preview crop.")
            return {"binding": actual, "draft_sha256": draft_hash, "request_id": request_id,
                    "native_size": list(size), "rect": [x, y, width, height], "outputs": outputs,
                    "color_policy": color_policy, "snapshot": "proposed_vector_mask_only",
                    "saveable": editable, "preview_is_confirmation": False,
                    "save_requires_matching_preview": False, "final_effective_mask": False,
                    "mandatory_protection_wins": True, "source_pixels_modified": False,
                    "project_records_modified": False, "lock_file_may_be_initialized": True,
                    "full_frame_mask_decode": True, "may_full_decode_source": True, "resource_reservation": False,
                    "large_admission_used": admission["large_admission_used"],
                    "overlay_legend": {"target": "blue: constrained draft target coverage",
                        "user_protection": "orange: any nonzero user protection",
                        "mandatory_protection": "purple: any nonzero confirmed mandatory protection, shown last",
                        "alpha": "source alpha retained; grayscale outputs are independent of display transparency"}}

    def quality_vector_draft_save(self, binding, strokes, regions):
        return self._save(binding, strokes, regions, guarded=False)

    def quality_vector_draft_save_guarded(self, binding, strokes, regions):
        return self._save(binding, strokes, regions, guarded=True)

    def _save(self, binding, strokes, regions, *, guarded):
        if not isinstance(binding, dict) or set(binding) != _BINDING_KEYS:
            raise WorkflowError("invalid_argument", "Supply the exact path-free vector draft binding.")
        _bounded_draft_hash(strokes, regions)
        try:
            with self._admission_locked(binding.get("source_version"), guarded=guarded) as admission:
                actual, _, _, _, _ = self._verified_locked(binding.get("source_version"), binding.get("job_id"), binding.get("mask_id"))
                if binding != actual:
                    raise WorkflowError("stale_draft", "Source, plan, job or saved mask changed; make a new copy.")
                if actual["lineage_depth"] >= MAX_MASK_LINEAGE:
                    raise WorkflowError("unsupported_mask_provenance", "Mask ancestry is at its supported save limit.")
                result = Quality(self.project)._region_mask_locked(actual["job_id"], actual["source_version"],
                                                                   actual["base_mask"], strokes, regions, actual["mask_id"])
                result.update({"parent_mask_id": actual["mask_id"], "parent_mask_modified": False,
                               "mandatory_protection_reapplied": True, "automatic_adoption": False,
                               "save_is_idempotent": False, "ambiguous_save_requires_inspection": True,
                               "large_admission_used": admission["large_admission_used"], "resource_reservation": False})
                return result
        except Exception as exc:
            cleanup_failed = (getattr(exc, "_large_refine_cleanup_failed", False)
                              or (isinstance(exc, WorkflowError) and exc.code == "resource_cleanup_failed"))
            if guarded and cleanup_failed:
                raise WorkflowError("mask_save_commit_unknown",
                    "The mask save may have committed. Inspect the project and saved-mask records; do not retry automatically.") from exc
            raise
