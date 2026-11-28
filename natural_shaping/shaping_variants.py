"""Prepare bounded alternatives from an explicitly confirmed shaping recipe.

This is an orchestrator over the existing linked renderer and treatment review,
not an automatic detector, aesthetic model, or approval mechanism. A persistent
batch request and deterministic group markers make interrupted runs recoverable.
"""

import copy
import inspect
import json
import os
import re
import uuid

from .errors import WorkflowError
from .geometry import Geometry
from .linked_geometry import LinkedGeometry, _compile_groups, _confirmed_treatment_protection, _validate_protection
from .retouch import Retouch
from .shaping_assist import ShapingAssist
from .storage import digest, project_lock, verify_asset
from .treatment import Treatment
from .treatment_protection import confirmed_scope


OPERATIONS = {"shaping_variants_prepare", "shaping_variants_preview"}


def dispatch(request):
    from .project import Project
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS:
        raise WorkflowError("unknown_operation", "Unknown shaping variants operation.")
    if not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply the project directory in 'project'.")
    method = getattr(ShapingVariants(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc)) from exc
    return method(**request)


def _json(value):
    return (json.dumps(value, ensure_ascii=False, sort_keys=True, indent=2, allow_nan=False) + "\n").encode("utf-8")


def _factors(values):
    from .images import number
    if not isinstance(values, list) or not 2 <= len(values) <= 4:
        raise WorkflowError("invalid_argument", "Choose 2 to 4 distinct strength multipliers.")
    numbers = [number(value, "strength multiplier", 0, 1) for value in values]
    if any(value <= 0 for value in numbers) or len(set(numbers)) != len(numbers):
        raise WorkflowError("invalid_argument", "Strength multipliers must be distinct and greater than zero, up to 1.")
    return numbers


def _batch_id(value):
    if not isinstance(value, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,48}", value):
        raise WorkflowError("invalid_argument", "batch_id must be 1 to 48 ASCII letters, digits, underscores or hyphens.")
    return value


def _commit_request(path, data):
    """Publish a complete immutable request without overwriting a rival.

    The temporary file is in the same directory and is synced before an
    atomic, no-replace Windows rename or POSIX hard link. A process crash
    cannot leave a half-written final request; an orphan temporary is harmless.
    """
    temp = path.with_name("." + path.name + "." + uuid.uuid4().hex + ".tmp")
    try:
        with temp.open("xb") as stream:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        try:
            if os.name == "nt":
                # On Windows os.rename fails rather than replacing a target.
                os.rename(temp, path)
            else:
                os.link(temp, path)
        except FileExistsError:
            if path.is_symlink():
                raise WorkflowError("invalid_path", "A batch request cannot be a symbolic link.")
            if path.read_bytes() != data:
                raise WorkflowError("variant_batch_conflict", "This batch id already refers to another confirmed request.")
    finally:
        temp.unlink(missing_ok=True)


class ShapingVariants:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def _confirmed_recipe(self, expected_version):
        state = ShapingAssist(self.project).shaping_assist_state(expected_version)
        recipe = state.get("linked_recipe")
        if not recipe or recipe.get("confirmed") is not True:
            raise WorkflowError("shaping_confirmation_required", "Confirm the latest source-based shaping proposal first.")
        if recipe["source_version"] != expected_version or recipe["base_version"] != expected_version:
            raise WorkflowError("stale_shaping", "Use the confirmed proposal's current fixed source.")
        with project_lock(self.root):
            self.project._reload()
            self.project._expect(expected_version)
            plan, active = confirmed_scope(self.project)
            if active is None or active["id"] != recipe["treatment_id"] or active["plan_id"] != plan["id"]:
                raise WorkflowError("stale_plan", "The confirmed shaping recipe no longer matches the active plan.")
            binding = {"plan_id": plan["id"], "treatment_sha256": active["content_sha256"],
                       "recipe_sha256": digest(_json(recipe))}
        return recipe, binding

    def _plan(self, expected_version, factors, batch_id):
        batch_id, factors = _batch_id(batch_id), _factors(factors)
        recipe, binding = self._confirmed_recipe(expected_version)
        if not any(group["strength"] > 0 for group in recipe["groups"]):
            raise WorkflowError("invalid_argument", "The confirmed shaping recipe has no positive strength.")
        token = digest(_json({"batch_id": batch_id, "confirmation_id": recipe["confirmation_id"]}))[:20]
        variants = []
        for index, factor in enumerate(factors):
            groups = copy.deepcopy(recipe["groups"])
            for number, group in enumerate(groups):
                group["id"] = "vb_" + token + "_s" + str(index) + "_g" + str(number)
                group["strength"] *= factor
            variants.append({"factor": factor, "groups": groups,
                             "marker": "vb_" + token + "_s" + str(index) + "_"})
        return {"batch_id": batch_id, "source_version": recipe["source_version"],
                "source_sha256": recipe["source_sha256"], "native_size": recipe["native_size"],
                "confirmation_id": recipe["confirmation_id"], "suggestion_id": recipe["suggestion_id"],
                "treatment_id": recipe["treatment_id"], "mask_id": recipe["mask_id"],
                **binding,
                "factors": factors, "variants": variants, "automatic_adoption": False,
                "automatic_aesthetic_winner": None}

    def _validate_scope_locked(self, plan):
        """Rebind the exact approved scope while holding the project lock."""
        self.project._reload()
        self.project._expect(plan["source_version"])
        current_plan, active = confirmed_scope(self.project)
        if (active is None or current_plan["id"] != plan["plan_id"]
                or active["id"] != plan["treatment_id"]
                or active["content_sha256"] != plan["treatment_sha256"]
                or active["plan_id"] != current_plan["id"]):
            raise WorkflowError("stale_plan", "The active confirmed plan or treatment no longer matches this variant batch.")
        if (self.project._version()["image"]["sha256"] != plan["source_sha256"]
                or active["native_size"] != plan["native_size"]):
            raise WorkflowError("stale_shaping", "The confirmed variant source pixels or canvas changed.")
        assistant = ShapingAssist(self.project)
        suggestion, treatment = assistant._current_suggestion(plan["suggestion_id"], plan["source_version"])
        confirmed = self.project._find("shaping_confirmations", plan["confirmation_id"])
        self.project._verify_record("shaping_confirmations", confirmed)
        scope_confirmation = Treatment(self.project)._confirmation(treatment, required=True)
        if (confirmed["suggestion_id"] != suggestion["id"] or confirmed["treatment_id"] != treatment["id"]
                or confirmed["treatment_confirmation_id"] != scope_confirmation["id"]
                or confirmed["mask_id"] != plan["mask_id"]
                or digest(_json(assistant._recipe(suggestion, confirmed))) != plan["recipe_sha256"]):
            raise WorkflowError("stale_shaping", "The confirmed shaping recipe, source, or mask changed.")
        mask = self.project._find("quality_masks", plan["mask_id"])
        self.project._verify_record("quality_masks", mask)
        verify_asset(self.root, mask["mask"])
        verify_asset(self.root, mask["protection"])

    def _preflight(self, plan):
        with project_lock(self.root):
            self._validate_scope_locked(plan)
            base = Geometry(self.project)._load(plan["source_version"], confirmed=True)
            self.project._expect(plan["source_version"])
            if self.project._version()["image"]["sha256"] != plan["source_sha256"] or list(base.size) != plan["native_size"]:
                raise WorkflowError("stale_shaping", "The confirmed source pixels changed.")
            allowed = Retouch(self.project)._mask(base, plan["source_version"], plan["mask_id"])
            if any(allowed.histogram()[1:255]):
                raise WorkflowError("render_soft_mask_unsupported", "Linked shaping needs a binary responsibility mask.")
            allowed, _ = _confirmed_treatment_protection(self.project, plan["source_version"], plan["source_version"],
                                                       base.size, allowed, [], plan["mask_id"])
            for item in plan["variants"]:
                operation = _compile_groups(item["groups"], base.size, source_version=plan["source_version"],
                                            source_sha256=plan["source_sha256"])
                _validate_protection(base.size, operation, allowed)

    def shaping_variants_prepare(self, expected_version, batch_id, factors):
        plan = self._plan(expected_version, factors, batch_id)
        self._preflight(plan)
        with project_lock(self.root):
            self._validate_scope_locked(plan)
            return {"plan": plan, "pixels_modified": False, "candidate_versions": [],
                    "note": "Each multiplier only reduces the confirmed groups; no new direction or stronger target is inferred."}

    def _find_candidate(self, plan, variant, check_scope=True):
        expected = _compile_groups(variant["groups"], tuple(plan["native_size"]),
                                   source_version=plan["source_version"],
                                   source_sha256=plan["source_sha256"])["linked_groups"]
        with project_lock(self.root):
            self.project._reload()
            if check_scope:
                self._validate_scope_locked(plan)
            matches = []
            for version in self.project.data["versions"]:
                params = version.get("parameters", {})
                operations = params.get("operations", [])
                if params.get("operation_geometry") != "render_stack" or len(operations) != 1:
                    continue
                groups = operations[0].get("linked_groups", [])
                if not any(str(group.get("id", "")).startswith(variant["marker"]) for group in groups):
                    continue
                self.project._integrity(version)
                if (groups != expected or params.get("source_version") != plan["source_version"]
                        or params.get("input_version") != plan["source_version"]
                        or params.get("source_sha256") != plan["source_sha256"]
                        or params.get("mask_id") != plan["mask_id"]):
                    raise WorkflowError("integrity_error", "A batch marker is bound to a different linked recipe or source.")
                matches.append(version)
            if len(matches) > 1:
                raise WorkflowError("variant_batch_conflict", "Multiple staged versions claim the same batch slot.")
            return self.project._public_version(matches[0]) if matches else None

    def _compare_locked(self, plan, version_ids):
        """Check authority and reuse/create evidence in one project lock."""
        with project_lock(self.root):
            self._validate_scope_locked(plan)
            workflow = Treatment(self.project)
            for record in reversed(self.project.data.get("treatment_comparisons", [])):
                if record["treatment_id"] == plan["treatment_id"] and record["version_ids"] == version_ids:
                    record = workflow._comparison(record["id"])
                    return workflow._public_comparison(record)
            treatment = workflow._treatment(plan["treatment_id"])
            workflow._confirmation(treatment, required=True)
            versions = [self.project._version(key) for key in version_ids]
            for version in versions:
                reason = workflow._eligible(treatment, version)
                if reason:
                    raise WorkflowError("ineligible_treatment_candidate", "Candidate cannot be compared: " + reason)
            comparison = workflow._make_comparison(treatment, versions)
            self.project._save()
            return workflow._public_comparison(comparison)

    def shaping_variants_preview(self, expected_version, batch_id, factors):
        # Serialize batches separately; existing native operations keep using
        # the normal project lock for their own transactions.
        folder = self.root / "shaping_variant_batches"
        if folder.is_symlink() or (folder.exists() and not folder.is_dir()):
            raise WorkflowError("invalid_path", "Variant batch storage must be a real project directory.")
        folder.mkdir(exist_ok=True)
        with project_lock(folder):
            plan = self._plan(expected_version, factors, batch_id)
            self._preflight(plan)
            request_path = folder / (plan["batch_id"] + ".json")
            data = _json(plan)
            if request_path.is_symlink():
                raise WorkflowError("invalid_path", "A batch request cannot be a symbolic link.")
            if request_path.exists():
                if request_path.read_bytes() != data:
                    raise WorkflowError("variant_batch_conflict", "This batch id already refers to another confirmed request.")
            else:
                _commit_request(request_path, data)
            staged = []
            try:
                for variant in plan["variants"]:
                    if self._plan(expected_version, factors, batch_id) != plan:
                        raise WorkflowError("stale_shaping", "The confirmed proposal changed during variant generation.")
                    version = self._find_candidate(plan, variant)
                    if version is None:
                        version = LinkedGeometry(self.project).linked_geometry_preview(
                            expected_version, expected_version, variant["groups"], plan["mask_id"])["version"]
                    staged.append({"factor": variant["factor"], "version_id": version["id"],
                                   "sha256": version["image"]["sha256"]})
                    self.project._reload()
                    if self.project._version(version["id"])["reviews"]["technical"]["state"] != "passed":
                        self.project.verify(version["id"])
                hashes = [item["sha256"] for item in staged]
                if len(set(hashes)) != len(hashes) or plan["source_sha256"] in hashes:
                    raise WorkflowError("variant_duplicate_pixels", "At least two strengths produced identical pixels or no change; revise the confirmed controls.")
                if self._plan(expected_version, factors, batch_id) != plan:
                    raise WorkflowError("stale_shaping", "The confirmed proposal changed before comparison.")
                version_ids = [item["version_id"] for item in staged]
                comparison = self._compare_locked(plan, version_ids)
                if self._plan(expected_version, factors, batch_id) != plan:
                    raise WorkflowError("stale_shaping", "The confirmed proposal changed during comparison.")
                with project_lock(self.root):
                    self._validate_scope_locked(plan)
                    workflow = Treatment(self.project)
                    comparison = workflow._public_comparison(workflow._comparison(comparison["id"]))
                    return {"status": "ready_for_visual_review", "plan": plan, "candidates": staged,
                            "comparison": comparison, "automatic_adoption": False, "user_acceptance": "pending"}
            except Exception as exc:
                # Staged immutable versions genuinely remain; retries use the
                # same request and deterministic markers instead of claiming
                # a transaction rollback or silently duplicating outputs.
                # The renderer may have committed a version and then failed
                # before returning its id. Scan every deterministic slot so the
                # very first partial response reports those real artifacts.
                recovered = {item["factor"]: item for item in staged}
                recovery_errors = []
                for variant in plan["variants"]:
                    try:
                        version = self._find_candidate(plan, variant, check_scope=False)
                        if version is not None:
                            recovered[variant["factor"]] = {"factor": variant["factor"],
                                "version_id": version["id"], "sha256": version["image"]["sha256"]}
                    except Exception as recovery:
                        recovery_errors.append({"factor": variant["factor"],
                            "code": getattr(recovery, "code", "internal_error"), "message": str(recovery)})
                actual = [recovered[item["factor"]] for item in plan["variants"] if item["factor"] in recovered]
                return {"status": "partial", "plan": plan,
                        "error": {"code": getattr(exc, "code", "internal_error"), "message": str(exc)},
                        "candidates": actual, "recovery_scan_complete": not recovery_errors,
                        "recovery_errors": recovery_errors,
                        "automatic_adoption": False, "user_acceptance": "pending"}
