"""Read-only, explicitly bounded sampling of a manually located linked field.

This is an advisory measurement only: it neither segments materials nor
enforces a cap during rendering. It does not create image or project records.
"""
import hashlib
import inspect
import json
import math

from PIL import Image

from .errors import WorkflowError
from .geometry import Geometry, _field, _rect
from .images import number
from .linked_geometry import _compile_groups, _confirmed_treatment_protection, _validate_protection
from .retouch import Retouch
from .storage import project_lock, verify_asset
from .treatment_protection import confirmed_scope

OPERATIONS = {"mixed_material_preflight", "mixed_material_preflight_context"}
MAX_PIXELS = 16_000_000
MAX_SAMPLES = 100_000
MAX_FIELD_TERMS = 1_200_000
MAX_SIDE = 1024


def dispatch(request):
    from .project import Project
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS:
        raise WorkflowError("unknown_operation", "Unknown mixed-material preflight operation.")
    if not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply the project directory in 'project'.")
    method = getattr(MixedMaterialPreflight(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)


def _identity(value, label):
    if not isinstance(value, str) or not value.strip():
        raise WorkflowError("invalid_argument", f"Supply {label}.")
    return value


def _canonical_hash(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True, ensure_ascii=False,
                                     separators=(",", ":"), allow_nan=False).encode("utf-8")).hexdigest()


def _current_authority(project, expected_version):
    """Caller owns the project lock; return only a verified current snapshot."""
    project._reload()
    project._expect(expected_version)
    # _find and _version select by identifier: reject ambiguous indexes before
    # using them as authority for this diagnostic.
    for name in ("versions", "plans", "jobs", "quality_masks"):
        items = project.data.get(name, [])
        if (not isinstance(items, list) or any(not isinstance(item, dict)
                or not isinstance(item.get("id"), str) or not item["id"] for item in items)):
            raise WorkflowError("integrity_error", "The " + name + " index is invalid.")
        identifiers = [item["id"] for item in items]
        if len(identifiers) != len(set(identifiers)):
            raise WorkflowError("integrity_error", "The " + name + " index has duplicate identifiers.")
    status = project._status_locked()
    if not status["plan_authority_complete"]:
        raise WorkflowError("integrity_error", "The treatment authority index is incomplete; inspect the project records before preflight.")
    plan, treatment = confirmed_scope(project)
    return project._version(), plan, treatment


class MixedMaterialPreflight:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def mixed_material_preflight_context(self, expected_version):
        """Return an identity snapshot, not a promise of future validity."""
        _identity(expected_version, "expected_version")
        with project_lock(self.root):
            version, plan, treatment = _current_authority(self.project, expected_version)
            return {"expected_version": expected_version, "base_version": expected_version,
                    "source_sha256": version["image"]["sha256"],
                    "expected_plan_id": plan["id"], "expected_plan_sha256": _canonical_hash(plan),
                    "expected_treatment_id": treatment["id"] if treatment else None,
                    "expected_treatment_sha256": treatment["content_sha256"] if treatment else None,
                    "snapshot_only": True, "future_preflight_rechecks_authority": True,
                    "project_records_written": False, "pixels_written": False,
                    "lock_file_may_be_created_or_initialized": True}

    def mixed_material_preflight(self, expected_version, base_version, expected_plan_id, expected_plan_sha256,
                                 expected_treatment_id, expected_treatment_sha256, mask_id, mask_sha256,
                                 protection_sha256, groups, rect, sample_step,
                                 sample_budget, displacement_limit=None):
        """Measure an analytic field at grid points inside a source-coordinate rect."""
        _identity(expected_version, "expected_version")
        _identity(base_version, "base_version")
        _identity(expected_plan_id, "expected_plan_id")
        _identity(expected_plan_sha256, "expected_plan_sha256")
        _identity(mask_id, "mask_id")
        _identity(mask_sha256, "mask_sha256")
        _identity(protection_sha256, "protection_sha256")
        if expected_treatment_id is not None:
            _identity(expected_treatment_id, "expected_treatment_id")
            _identity(expected_treatment_sha256, "expected_treatment_sha256")
        elif expected_treatment_sha256 is not None:
            raise WorkflowError("invalid_argument", "No treatment ID may not have a treatment SHA-256.")
        if not isinstance(groups, list) or not groups:
            raise WorkflowError("linked_controls_required", "Supply at least one explicitly located linked group.")
        if base_version != expected_version:
            raise WorkflowError("preflight_current_source_only", "This preflight requires the current master as its fixed source.")
        step = number(sample_step, "sample_step", .25, 16)
        if (isinstance(sample_budget, bool) or not isinstance(sample_budget, int)
                or not 1 <= sample_budget <= MAX_SAMPLES):
            raise WorkflowError("invalid_argument", f"sample_budget must be an integer from 1 to {MAX_SAMPLES}.")
        limit = None if displacement_limit is None else number(displacement_limit, "displacement_limit", 0, 256)
        with project_lock(self.root):
            version, plan, treatment = _current_authority(self.project, expected_version)
            # Check the actual image header before the full decode. verify_asset
            # also verifies the bytes against their immutable asset identity.
            source_path = verify_asset(self.root, version["image"])
            try:
                with Image.open(source_path) as image:
                    size = image.size
            except (OSError, ValueError) as exc:
                raise WorkflowError("integrity_error", "Cannot inspect the current image: " + str(exc))
            if size[0] * size[1] > MAX_PIXELS:
                raise WorkflowError("preflight_image_too_large", f"This advisory preflight supports at most {MAX_PIXELS} source pixels.")
            base = Geometry(self.project)._load(expected_version, confirmed=True)
            if base.size != size or [*size] != [version["image"]["width"], version["image"]["height"]]:
                raise WorkflowError("integrity_error", "Current image dimensions differ from its immutable record.")
            treatment_id = treatment["id"] if treatment is not None else None
            treatment_sha256 = treatment["content_sha256"] if treatment is not None else None
            if plan["id"] != expected_plan_id:
                raise WorkflowError("stale_plan", "The confirmed plan changed; refresh preflight inputs.")
            plan_sha256 = _canonical_hash(plan)
            if plan_sha256 != expected_plan_sha256:
                raise WorkflowError("stale_plan", "The confirmed plan contents changed; refresh preflight inputs.")
            if treatment_id != expected_treatment_id or treatment_sha256 != expected_treatment_sha256:
                raise WorkflowError("stale_treatment", "The confirmed treatment changed; refresh preflight inputs.")
            record = self.project._find("quality_masks", mask_id)
            self.project._verify_record("quality_masks", record)
            if record["mask"]["sha256"] != mask_sha256 or record["protection"]["sha256"] != protection_sha256:
                raise WorkflowError("stale_mask", "The saved target or protection identity changed.")
            job = self.project._find("jobs", record["job_id"])
            self.project._verify_record("jobs", job)
            if treatment is not None and "treatment_protection" not in job:
                raise WorkflowError("stale_treatment", "The mask predates the confirmed treatment; create a bound mask.")
            allowed = Retouch(self.project)._mask(base, expected_version, mask_id)
            if any(allowed.histogram()[1:255]):
                raise WorkflowError("render_soft_mask_unsupported", "Linked geometry requires a binary responsibility mask.")
            allowed, binding = _confirmed_treatment_protection(
                self.project, base_version, expected_version, base.size, allowed, [], mask_id)
            area = _rect(rect, base.size)
            x, y, width, height = area
            if width > MAX_SIDE or height > MAX_SIDE:
                raise WorkflowError("invalid_rectangle", f"Preflight sample rectangles are limited to {MAX_SIDE} pixels per side.")
            nx = math.ceil((width - 1) / step) + 1
            ny = math.ceil((height - 1) / step) + 1
            count = nx * ny
            if count > sample_budget:
                raise WorkflowError("preflight_budget_exceeded", "The explicit sample budget cannot cover this rectangle at the requested step.")
            operation = _compile_groups(groups, base.size, source_version=expected_version,
                                        source_sha256=version["image"]["sha256"])
            if count * max(1, len(operation["drags"])) > MAX_FIELD_TERMS:
                raise WorkflowError("preflight_budget_exceeded", "The control-weighted sampling budget is exceeded.")
            _validate_protection(base.size, operation, allowed)
            maximum, position = -1.0, None
            for iy in range(ny):
                sy = y + min(iy * step, height - 1)
                for ix in range(nx):
                    sx = x + min(ix * step, width - 1)
                    dx, dy = _field(sx, sy, operation["drags"], operation["coefficients"])
                    displacement = math.hypot(dx, dy)
                    if not math.isfinite(displacement):
                        raise WorkflowError("preflight_nonfinite", "Field sampling produced a non-finite result.")
                    if displacement > maximum:
                        maximum, position = displacement, [sx, sy]
            field_identity = {"drags": operation["drags"], "coefficients": operation["coefficients"],
                              "gradient_bound": operation["mapping"]["gradient_bound"]}
            field_hash = _canonical_hash(field_identity)
            identity = {"expected_version": expected_version, "base_version": base_version,
                        "source_sha256": version["image"]["sha256"], "plan_id": plan["id"],
                        "plan_sha256": plan_sha256,
                        "treatment_id": treatment_id, "treatment_sha256": treatment_sha256,
                        "treatment_protection": binding,
                        "job_id": record["job_id"], "mask_id": mask_id, "mask_sha256": mask_sha256,
                        "protection_sha256": protection_sha256, "groups": operation["linked_groups"],
                        "compiled_field_sha256": field_hash,
                        "rect": area, "sample_step": step, "sample_budget": sample_budget,
                        "displacement_limit": limit, "algorithm": "grid_field_samples_v1"}
            fingerprint = _canonical_hash(identity)
            result = "no_limit_selected" if limit is None else (
                "sample_exceeds_limit" if maximum > limit else "no_sample_exceeds_limit_not_proven")
            return {"identity": identity, "fingerprint_sha256": fingerprint,
                    "sample": {"coordinate_space": "source_native_pixels", "grid_includes_endpoints": True,
                               "count": count, "maximum_sampled_pixels": maximum,
                               "maximum_sample_position": position, "limit_comparison": result},
                    "freeze_boundary": operation["freeze_boundary_check"],
                    "limits": {"max_samples": MAX_SAMPLES, "max_field_terms": MAX_FIELD_TERMS,
                               "max_source_pixels": MAX_PIXELS, "max_rect_side": MAX_SIDE,
                               "sampling_budget_scope": "grid_samples_only",
                               "freeze_boundary_scan_budgeted": False,
                               "total_cpu_time_hard_limit": False,
                               "process_tree_memory_hard_limit": False},
                    "advisory_only": True, "continuous_upper_bound_certified": False,
                    "enforced_on_preview": False, "material_segmentation": False,
                    "donor_or_inverse_sampling_checked": False, "aesthetic_acceptance": False,
                    "project_records_written": False, "pixels_written": False,
                    "lock_file_may_be_created_or_initialized": True}
