"""Internal confirmed-treatment protection for generic job and paste paths.

Callers own the project lock. Existing records are never rewritten. Legacy jobs
are constrained at use time; new jobs also bind their confirmed protection scope.
"""

from PIL import Image, ImageChops, ImageDraw

from .errors import WorkflowError
from .images import image_asset
from .storage import verify_asset


def confirmed_scope(project):
    """Latest applicable scope on a verified branch, preserving the draft gate."""
    lineage, seen = [], set()
    version = project._version()
    while version:
        if version["id"] in seen:
            raise WorkflowError("integrity_error", "Version lineage contains a cycle.")
        project._integrity(version)
        seen.add(version["id"])
        lineage.append(version)
        version = project._version(version["parent_id"]) if version["parent_id"] else None
    applicable = []
    for record in project.data.get("treatments", []):
        # Verify metadata before trusting a mutable manifest's source/plan index.
        project._verify_record("treatments", record)
        if record["source_version"] in seen:
            applicable.append(record)
    verified = {}

    def treatment(record):
        if record["id"] not in verified:
            from .treatment import Treatment
            if "treatment_confirmations" not in project.data:
                raise WorkflowError("integrity_error", "The treatment confirmation index is missing.")
            flow = Treatment(project)
            item = flow._treatment(record["id"])
            flow._confirmation(item, required=True)
            verified[record["id"]] = item
        return verified[record["id"]]

    if applicable:
        treatment(applicable[-1])  # Never skip a newer draft for an old approval.
    plan = next((p for p in reversed(project.data["plans"])
                 if p["state"] == "confirmed" and p["base_version"] in seen), None)
    if plan is None:
        raise WorkflowError("plan_confirmation_required", "Show the composition/retouch plan and confirm it before editing this image.")
    matching = [r for r in applicable if r["plan_id"] == plan["id"]]
    active = treatment(matching[-1]) if matching else None
    if active is not None:
        source_index = next(i for i, v in enumerate(lineage) if v["id"] == active["source_version"])
        if any([v["image"]["width"], v["image"]["height"]] != active["native_size"]
               for v in lineage[:source_index + 1]):
            raise WorkflowError("frame_changed", "Confirmed hard protection cannot cross a changed native canvas.")
    return plan, active


def protection_mask(treatment, size):
    mask = Image.new("L", size, 0)
    if treatment is not None:
        if list(size) != treatment["native_size"]:
            raise WorkflowError("frame_changed", "Hard protection must use its confirmed native canvas.")
        draw = ImageDraw.Draw(mask)
        for objective in treatment["objectives"]:
            for region in objective["protect"]:
                x, y, width, height = region["rect"]
                draw.rectangle((x, y, x + width - 1, y + height - 1), fill=255)
    return mask


def _identity(treatment, plan_id, size):
    return {"policy_version": 1, "plan_id": plan_id, "native_size": list(size),
            "treatment_id": treatment["id"] if treatment else None,
            "treatment_sha256": treatment["content_sha256"] if treatment else None,
            "treatment_source_version": treatment["source_version"] if treatment else None,
            "treatment_source_sha256": treatment["source_sha256"] if treatment else None}


def prepare_binding(project, plan, treatment, size):
    protection = protection_mask(treatment, size)
    return {**_identity(treatment, plan["id"], size), "protection": image_asset(project.root, protection)}, protection


def job_masks(project, job, size):
    """Mandatory protection, independent of an omitted or all-white caller mask."""
    project._verify_record("jobs", job)
    current = project._version()
    if job["base_version"] != current["id"]:
        raise WorkflowError("stale_job", "The job belongs to another current source.")
    if job["base_sha256"] != current["image"]["sha256"]:
        raise WorkflowError("integrity_error", "The job source hash differs from its immutable current version.")
    plan, active = confirmed_scope(project)
    job_plan = project._find("plans", job["plan_id"])
    if job_plan["state"] != "confirmed":
        raise WorkflowError("plan_confirmation_required", "Confirm the job's source plan before applying it.")
    if active is not None and job["plan_id"] != plan["id"]:
        raise WorkflowError("stale_plan", "Prepare this job from the active confirmed structured plan.")
    protection = protection_mask(active, size)
    binding = job.get("treatment_protection")
    if "treatment_protection" in job:
        if not isinstance(binding, dict) or set(binding) != set(_identity(active, job["plan_id"], size)) | {"protection"}:
            raise WorkflowError("integrity_error", "The job's protection binding is missing or invalid.")
        if binding["treatment_id"] is not None:
            from .treatment import Treatment
            try:
                old = Treatment(project)._treatment(binding["treatment_id"])
                Treatment(project)._confirmation(old, required=True)
            except (KeyError, WorkflowError) as exc:
                if isinstance(exc, WorkflowError) and exc.code not in {"not_found", "version_not_found"}:
                    raise
                raise WorkflowError("integrity_error", "The bound treatment or its provenance is missing.") from exc
            if any(binding[k] != value for k, value in _identity(old, job["plan_id"], size).items()):
                raise WorkflowError("integrity_error", "The bound treatment snapshot changed.")
        identity = {k: v for k, v in binding.items() if k != "protection"}
        if identity != _identity(active, job["plan_id"], size):
            raise WorkflowError("stale_treatment", "The structured scope changed; prepare a new job before applying this candidate.")
        with Image.open(verify_asset(project.root, binding["protection"])) as image:
            saved = image.convert("L")
        if saved.size != tuple(size) or saved.tobytes() != protection.tobytes():
            raise WorkflowError("integrity_error", "The job's immutable hard-protection mask changed.")
    # A genuinely old job has no policy binding. Apply the currently verified
    # protection without rewriting the old job or any existing pixel version.
    with Image.open(verify_asset(project.root, job["default_mask"])) as image:
        allowed = image.convert("L")
    if allowed.size != tuple(size):
        raise WorkflowError("mask_size_mismatch", "The job mask no longer matches its native source canvas.")
    return ImageChops.subtract(allowed, protection), protection


def constrain(mask, allowed, protection):
    if mask.size != allowed.size or mask.size != protection.size:
        raise WorkflowError("mask_size_mismatch", "Edit and protection masks must share the native source canvas.")
    # Permission is a cap, not a second opacity pass over an existing soft mask.
    return ImageChops.subtract(ImageChops.darker(mask, allowed), protection)
