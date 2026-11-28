"""Bounded repair methods selected from actual failed objective observations.

No model calls, automatic success declarations, adoption or training consent.
"""
import copy
import inspect
import json

from .errors import WorkflowError
from .execution import _input_rect
from .images import composite_patch, image_asset, load_image, number
from .presets import portable_text, text
from .quality import Quality
from .retouch import Retouch, _parameters, _tone
from .storage import identifier, now, project_lock, verify_asset, write_new
from .treatment import Treatment, _assessment, _lineage


OPERATIONS = {"repair_strategy_options", "repair_strategy_prepare", "repair_strategy_preview",
              "repair_strategy_stage", "repair_strategy_record", "repair_strategy_state", "repair_strategy_cancel"}
COLLECTIONS = ("repair_strategies", "repair_strategy_results", "repair_strategy_cancellations")
STRATEGIES = {
    "linked-tone": dict(label="重新校准光色", method="native_light", reasons=["insufficient_benefit"],
        guidance="Recalibrate light on the declared repair area with complete face, neck, hand, cloth and scene context. Preserve makeup chroma, texture and credible light direction.",
        parameters={"exposure": .45, "shadows": .30, "highlights": -.14, "saturation": -.03}),
    "anchor-align": dict(label="锚点辅助对齐", method="registration", reasons=["alignment"],
        guidance="Use explicit preserved anchors to align the candidate first. Exclude authorized reshaping anchors; reject conflicting geometry rather than forcing a fit.", parameters={}),
    "reblend": dict(label="限定范围重新融合", method="bounded_blend", reasons=["seam", "detail_loss"],
        guidance="Reconsider the adoption mask and inward feather against the stable source. Retain original reliable texture; a softer edge cannot repair an incorrect wrist or rigid prop.",
        parameters={"feather": 8, "opacity": 1}),
    "rebuild-connection": dict(label="完整上下文重建连接", method="generation", reasons=["structure", "seam", "alignment", "detail_loss", "insufficient_benefit"],
        guidance="Rebuild a coherent whole connection within the supplied complete context. Follow hand-to-wrist-to-cuff anatomy, continuous cloth/lace borders, grip and contact shadows. Change only the declared responsibility; do not replace protected detail or merely blur a structural fault.",
        parameters={"feather": 8, "opacity": 1}),
}
REASONS = {reason for strategy in STRATEGIES.values() for reason in strategy["reasons"]}


def _json(value):
    return (json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")


def dispatch(request):
    from .project import Project
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS or not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply a supported repair strategy operation and project.")
    method = getattr(RepairStrategy(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)


class RepairStrategy:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def _load(self, expected_version):
        Treatment(self.project)._load(expected_version)
        self.project._expect(expected_version)
        for key in COLLECTIONS:
            self.project.data.setdefault(key, [])

    def _record(self, collection, record):
        record = json.loads(_json(record))
        write_new(self.root / collection / (record["id"] + ".json"), _json(record))
        self.project.data[collection].append(record)
        return record

    def _strategy(self, strategy_id):
        strategy = self.project._find("repair_strategies", strategy_id)
        self.project._verify_record("repair_strategies", strategy)
        source = self.project._version(strategy["version_id"])
        self.project._integrity(source)
        if source["image"]["sha256"] != strategy["source_sha256"]:
            raise WorkflowError("stale_evidence", "The strategy source no longer agrees with the failed pixels.")
        repair = self.project._find("treatment_repairs", strategy["repair_id"])
        self.project._verify_record("treatment_repairs", repair)
        job = self.project._find("jobs", strategy["job_id"])
        mask = self.project._find("quality_masks", strategy["mask_id"])
        for collection, item in (("jobs", job), ("quality_masks", mask)):
            self.project._verify_record(collection, item)
        if repair["job_id"] != job["id"] or mask["job_id"] != job["id"] or job["base_version"] != source["id"]:
            raise WorkflowError("integrity_error", "Strategy, prepared repair, job and mask must agree.")
        return strategy

    def _failure(self, comparison_id, version_id, objective_id, issue_id):
        workflow = Treatment(self.project)
        comparison = workflow._comparison(comparison_id)
        if version_id not in comparison["version_ids"]:
            raise WorkflowError("treatment_issue_scope", "The failure must belong to this comparison.")
        observation = next((item for item in _assessment(self.project, comparison)["observations"]
            if item["version_id"] == version_id and item["objective_id"] == objective_id), None)
        if observation is None or observation["status"] != "failed":
            raise WorkflowError("treatment_failure_required", "Record an actual failed objective before choosing a repair method.")
        issue = self.project._find("quality_issues", issue_id)
        if (issue["version_id"] != version_id or issue.get("treatment_id") != comparison["treatment_id"]
                or issue.get("treatment_objective") != objective_id or issue["state"] != "open"):
            raise WorkflowError("treatment_issue_scope", "Choose this failed objective's exact open issue.")
        version = self.project._version(version_id)
        self.project._integrity(version)
        if version["image"]["sha256"] != issue["version_sha256"]:
            raise WorkflowError("stale_evidence", "The actual failure evidence changed.")
        verify_asset(self.root, issue["evidence"])
        # The issue's original evidence is authoritative. Choosing a fresh
        # ordinary comparison must not reset the same failed round's history.
        origin = workflow._comparison(issue["treatment_comparison"])
        parent = next((item for item in self.project.data["repair_strategies"]
            if item["repair_id"] == (origin.get("repair") or {}).get("repair_id")), None)
        if parent:
            self._strategy(parent["id"])
        root_issue = parent["root_issue_id"] if parent else issue_id
        history = []
        for result in self.project.data["repair_strategy_results"]:
            self.project._verify_record("repair_strategy_results", result)
            if result["root_issue_id"] == root_issue:
                history.append(copy.deepcopy(result))
        return comparison, issue, observation, root_issue, history

    def _options(self, comparison_id, version_id, objective_id, issue_id, reason):
        if reason not in REASONS:
            raise WorkflowError("invalid_argument", "Select an explicit supported failure reason.")
        comparison, issue, observation, root_issue, history = self._failure(comparison_id, version_id, objective_id, issue_id)
        blocked_methods = set()
        for method in {item["method"] for item in STRATEGIES.values()}:
            attempts = [item for item in history if item["method"] == method]
            if len(attempts) >= 2 and all(item["status"] == "failed" for item in attempts[-2:]):
                blocked_methods.add(method)
        choices = [{"id": key, **copy.deepcopy(value), "blocked": value["method"] in blocked_methods}
                   for key, value in STRATEGIES.items() if reason in value["reasons"]]
        failure_count = 0
        for result in reversed(history):
            if result["status"] != "failed":
                break
            failure_count += 1
        return dict(failure={"comparison_id": comparison_id, "version_id": version_id, "objective_id": objective_id,
            "issue_id": issue_id, "root_issue_id": root_issue, "rect": issue["rect"], "benefit": observation["benefit"],
            "details": observation["details"], "benefit_note": observation["benefit_note"], "details_note": observation["details_note"]},
            strategies=choices, history=history,
            stop={"blocked": all(choice["blocked"] for choice in choices), "blocked_methods": sorted(blocked_methods),
                  "source_revisit_recommended": failure_count >= 2, "consecutive_failed_rounds": failure_count,
                  "stable_version": comparison["baseline_version"],
                  "reason": "Two failed rounds require source/context review and a different method; repeating a twice-failed method is blocked." if failure_count >= 2 else "A prepared round needs actual repair evidence before another round."})

    def repair_strategy_options(self, comparison_id, version_id, objective_id, expected_version, issue_id, reason):
        with project_lock(self.root):
            self._load(expected_version)
            return self._options(comparison_id, version_id, objective_id, issue_id, reason)

    def _public(self, strategy):
        job = self.project._find("jobs", strategy["job_id"])
        mask = self.project._find("quality_masks", strategy["mask_id"])
        repair = self.project._find("treatment_repairs", strategy["repair_id"])
        return {"strategy": copy.deepcopy(strategy), "job": self.project._public_job(job),
                "mask": Quality(self.project)._mask_public(mask), "repair": copy.deepcopy(repair),
                "plan_preview_path": str(verify_asset(self.root, repair["plan_preview"])),
                "user_acceptance": "pending", "training_authorized": False}

    def repair_strategy_prepare(self, comparison_id, version_id, objective_id, expected_version, issue_id, reason, strategy_id, padding=None, target_size=None):
        with project_lock(self.root):
            self._load(expected_version)
            options = self._options(comparison_id, version_id, objective_id, issue_id, reason)
            choice = next((item for item in options["strategies"] if item["id"] == strategy_id), None)
            if choice is None:
                raise WorkflowError("invalid_argument", "Choose a strategy for the stated failure reason.")
            if choice["blocked"]:
                raise WorkflowError("repair_method_exhausted", "Two observed failures block repeating this method; revisit the stable source and choose another method.")
            if version_id != expected_version:
                raise WorkflowError("issue_version_not_current", "Explicitly select the actual failed version before preparing its repair.")
            finished = {item["strategy_id"] for key in ("repair_strategy_results", "repair_strategy_cancellations")
                        for item in self.project.data[key]}
            pending = [item for item in self.project.data["repair_strategies"]
                       if item["root_issue_id"] == options["failure"]["root_issue_id"] and item["id"] not in finished]
            request = dict(padding=padding, target_size=target_size)
            if pending:
                previous = self._strategy(pending[-1]["id"])
                if previous["version_id"] == version_id and previous["strategy_key"] == strategy_id and previous["reason"] == reason and previous["request"] == request:
                    return {**self._public(previous), "reused": True, "stop": options["stop"]}
                raise WorkflowError("repair_round_pending", "Complete actual rechecking of the prepared repair round before preparing another method.")
            result = Treatment(self.project)._treatment_repair_locked(comparison_id, version_id, objective_id, expected_version, padding, target_size, issue_id, save=False)
            for key in COLLECTIONS:
                self.project.data.setdefault(key, [])
            repair, job, mask = result["repair"], result["job"], result["mask"]
            prompt = "\n".join([
                "Repair this supplied photograph according to the existing confirmed goal.",
                "Observed benefit: " + options["failure"]["benefit_note"],
                "Observed detail problem: " + options["failure"]["details_note"],
                "Chosen method: " + choice["guidance"],
                "Confirmed target: " + repair["objective"]["target"],
                "Acceptance: " + repair["objective"]["acceptance"],
                "Native responsibility [x,y,width,height]: " + str(job["rect"]),
                "Editable responsibility in this supplied input [x,y,width,height]: " + str(_input_rect(job["rect"], job)),
                "Supplied input mapping: " + json.dumps(job["mapping"], ensure_ascii=False),
                "Only the responsibility may be adopted; complete surroundings are context, not permission to repaint.",
                "Hard protected native rectangles: " + json.dumps(repair["protect"], ensure_ascii=False),
                "Hard protected rectangles in this supplied input: " + json.dumps([
                    {"rect": _input_rect(region["rect"], job)} for region in repair["protect"]], ensure_ascii=False),
                "Preserve recognizable features, makeup, fingers, camera/prop detail, cloth texture and believable contact shadows.",
                "Return one photographic edit in the supplied aspect ratio; no labels or comparison panels.",
            ])
            strategy = self._record("repair_strategies", dict(id=identifier("repair-strategy"), created_at=now(),
                comparison_id=comparison_id, version_id=version_id, source_sha256=repair["source_sha256"],
                objective_id=objective_id, issue_id=issue_id, root_issue_id=options["failure"]["root_issue_id"],
                reason=reason, strategy_key=strategy_id, label=choice["label"], method=choice["method"],
                guidance=choice["guidance"], parameters=choice["parameters"], prompt=prompt,
                repair_id=repair["id"], job_id=job["id"], mask_id=mask["id"], request=request,
                automatic_adoption=False, user_acceptance="pending", training_authorized=False))
            self.project._event("repair_strategy_prepared", strategy_id=strategy["id"], issue_id=issue_id)
            self.project._save()
            return {**self._public(strategy), "reused": False, "stop": options["stop"]}

    def _active(self, strategy_id, expected_version):
        self._load(expected_version)
        strategy = self._strategy(strategy_id)
        if strategy["version_id"] != expected_version:
            raise WorkflowError("stale_strategy", "Stage against the exact failed input selected for this repair.")
        self._failure(strategy["comparison_id"], expected_version, strategy["objective_id"], strategy["issue_id"])
        if any(item["strategy_id"] == strategy_id for item in self.project.data["repair_strategy_results"]):
            raise WorkflowError("repair_round_completed", "This round already has a recorded actual result.")
        if any(item["strategy_id"] == strategy_id for item in self.project.data["repair_strategy_cancellations"]):
            raise WorkflowError("repair_round_cancelled", "This round was explicitly abandoned; prepare a new method.")
        return strategy

    def repair_strategy_preview(self, strategy_id, expected_version, parameters=None):
        with project_lock(self.root):
            strategy = self._active(strategy_id, expected_version)
            if strategy["method"] != "native_light":
                raise WorkflowError("native_recipe_unavailable", "This strategy needs a candidate or explicit anchor registration, not a tone substitute.")
            chosen = _parameters({**strategy["parameters"], **(parameters or {})})
            retouch = Retouch(self.project)
            base = retouch._load(expected_version)
            mask = retouch._mask(base, expected_version, strategy["mask_id"])
            return retouch._stage(base, _tone(base, chosen), mask, expected_version,
                {**chosen, "repair_strategy_id": strategy_id}, "tone", strategy["mask_id"], 16, 1)

    def repair_strategy_stage(self, strategy_id, candidate_id, expected_version, feather=None, opacity=1):
        with project_lock(self.root):
            strategy = self._active(strategy_id, expected_version)
            if strategy["method"] not in {"generation", "bounded_blend"}:
                raise WorkflowError("strategy_method_required", "Use native light preview or explicit anchor registration for the chosen method.")
            candidate = self.project._find("candidates", candidate_id)
            self.project._verify_record("candidates", candidate)
            if candidate["job_id"] != strategy["job_id"] or candidate["base_version"] != expected_version:
                raise WorkflowError("wrong_strategy_candidate", "Only this exact repair job's candidate may be staged.")
            job = self.project._find("jobs", strategy["job_id"])
            base_version = self.project._version()
            base = load_image(verify_asset(self.root, base_version["image"]))
            generated = load_image(verify_asset(self.root, candidate["image"]))
            mask = Retouch(self.project)._mask(base, expected_version, strategy["mask_id"])
            feather = number(strategy["parameters"].get("feather", 8) if feather is None else feather, "feather", 0, 256)
            opacity = number(opacity, "opacity", 0, 1)
            result, patch, effective, checks = composite_patch(base, generated, job, mask, feather, opacity)
            if not effective.getbbox():
                raise WorkflowError("empty_mask", "No generated pixels remain within the repair responsibility.")
            version = self.project._add_version(result, "composite", "Cause-directed repair preview", self.project._confirmed_plan(), checks,
                job_id=job["id"], candidate_id=candidate_id, base_image=base_version["image"], patch_image=image_asset(self.root, patch),
                effective_mask=image_asset(self.root, effective), parameters=dict(repair_strategy_id=strategy_id,
                    mask_id=strategy["mask_id"], feather=feather, opacity=opacity))
            report = Quality(self.project)._make_report(version, base_version, diagnostics={"repair_strategy_id": strategy_id,
                "method": strategy["method"], "automatic_adoption": False, **checks})
            self.project._event("repair_strategy_candidate_staged", strategy_id=strategy_id, version_id=version["id"])
            self.project._save()
            return {"version": self.project._public_version(version), "report": report, "diagnostics": report["diagnostics"]}

    def repair_strategy_record(self, strategy_id, version_id, expected_version, comparison_id):
        with project_lock(self.root):
            self._load(expected_version)
            strategy = self._strategy(strategy_id)
            if any(item["strategy_id"] == strategy_id for item in self.project.data["repair_strategy_cancellations"]):
                raise WorkflowError("repair_round_cancelled", "An abandoned round cannot acquire a later visual result.")
            previous = next((item for item in self.project.data["repair_strategy_results"] if item["strategy_id"] == strategy_id), None)
            if previous:
                self.project._verify_record("repair_strategy_results", previous)
                if previous["version_id"] != version_id or previous["comparison_id"] != comparison_id:
                    raise WorkflowError("repair_round_completed", "A round records one exact reviewed result; prepare a new round to change methods.")
                return {"result": copy.deepcopy(previous), "idempotent": True}
            comparison = Treatment(self.project)._comparison(comparison_id)
            repair = comparison.get("repair") or {}
            if repair.get("repair_id") != strategy["repair_id"] or version_id not in comparison["version_ids"]:
                raise WorkflowError("repair_evidence_required", "Use the actual prepared repair's dual-baseline recheck.")
            version = self.project._version(version_id)
            self.project._integrity(version)
            lineage = _lineage(self.project, version)
            if not any(item["id"] == strategy["version_id"] for item in lineage[1:]):
                raise WorkflowError("wrong_strategy_candidate", "The reviewed version must come from this repair round.")
            parameters = version.get("parameters", {})
            method = strategy["method"]
            actual_method = False
            if version["parent_id"] == strategy["version_id"]:
                if method == "native_light":
                    actual_method = (parameters.get("repair_strategy_id") == strategy_id
                        and parameters.get("retouch") == "tone" and not version.get("candidate_id"))
                elif method in {"generation", "bounded_blend"}:
                    actual_method = (parameters.get("repair_strategy_id") == strategy_id
                        and version.get("job_id") == strategy["job_id"] and bool(version.get("candidate_id")))
                elif method == "registration" and parameters.get("registration_id"):
                    registration = self.project._find("registrations", parameters["registration_id"])
                    self.project._verify_record("registrations", registration)
                    actual_method = (version.get("job_id") == registration["job_id"] == strategy["job_id"]
                        and version.get("candidate_id") == registration["candidate_id"]
                        and registration["source_version"] == strategy["version_id"])
            if not actual_method:
                raise WorkflowError("strategy_method_required", "Record the exact output of the selected method, not another operation sharing its job or ancestor.")
            observation = next((item for item in _assessment(self.project, comparison)["observations"]
                if item["version_id"] == version_id and item["objective_id"] == strategy["objective_id"]), None)
            if observation is None or observation["status"] == "pending":
                raise WorkflowError("repair_evidence_required", "Actually view and record benefit and details before counting a repair result.")
            result = self._record("repair_strategy_results", dict(id=identifier("repair-result"), created_at=now(),
                strategy_id=strategy_id, root_issue_id=strategy["root_issue_id"], method=strategy["method"],
                version_id=version_id, version_sha256=version["image"]["sha256"], comparison_id=comparison_id,
                status=observation["status"], benefit=observation["benefit"], details=observation["details"],
                benefit_note=observation["benefit_note"], details_note=observation["details_note"],
                user_acceptance="pending", training_authorized=False))
            self.project._event("repair_strategy_result_recorded", strategy_id=strategy_id, result_id=result["id"])
            self.project._save()
            return {"result": copy.deepcopy(result), "idempotent": False}

    def repair_strategy_state(self, expected_version):
        with project_lock(self.root):
            self._load(expected_version)
            strategies = [copy.deepcopy(self._strategy(item["id"])) for item in self.project.data["repair_strategies"]]
            for collection in ("repair_strategy_results", "repair_strategy_cancellations"):
                for item in self.project.data[collection]:
                    self.project._verify_record(collection, item)
            return {"strategies": strategies, "results": copy.deepcopy(self.project.data["repair_strategy_results"]),
                    "cancellations": copy.deepcopy(self.project.data["repair_strategy_cancellations"])}

    def repair_strategy_cancel(self, strategy_id, expected_version, reason):
        reason = portable_text(text(reason, "concrete cancellation reason", 1000))
        if len(reason.strip()) < 8:
            raise WorkflowError("invalid_argument", "Explain why this unreviewed round is being abandoned.")
        with project_lock(self.root):
            self._load(expected_version)
            strategy = self._strategy(strategy_id)
            if strategy["version_id"] != expected_version:
                raise WorkflowError("stale_strategy", "Cancel from this round's exact failed input; no version is adopted implicitly.")
            if any(item["strategy_id"] == strategy_id for item in self.project.data["repair_strategy_results"]):
                raise WorkflowError("repair_round_completed", "An actual reviewed result cannot be erased by cancelling its round.")
            for comparison in self.project.data["treatment_comparisons"]:
                if (comparison.get("repair") or {}).get("repair_id") != strategy["repair_id"]:
                    continue
                verified = Treatment(self.project)._comparison(comparison["id"])
                # A newer 'uninspected' entry must not erase the fact that this
                # round was actually viewed. Inspect immutable observation history,
                # rather than the latest aggregate assessment.
                for review in self.project.data["treatment_reviews"]:
                    if review["comparison_id"] != verified["id"]:
                        continue
                    self.project._verify_record("treatment_reviews", review)
                    if any(item["objective_id"] == strategy["objective_id"]
                           and (item["benefit"] != "uninspected" or item["details"] != "uninspected")
                           for item in review["observations"]):
                        raise WorkflowError("repair_observation_recorded", "This round already has actual viewed observations; record its exact method result before another round.")
            previous = next((item for item in self.project.data["repair_strategy_cancellations"] if item["strategy_id"] == strategy_id), None)
            if previous:
                self.project._verify_record("repair_strategy_cancellations", previous)
                if previous["reason"] != reason:
                    raise WorkflowError("repair_round_cancelled", "Cancellation is immutable; only its exact retry is accepted.")
                return {"cancellation": copy.deepcopy(previous), "idempotent": True}
            cancellation = self._record("repair_strategy_cancellations", dict(id=identifier("repair-cancel"), created_at=now(),
                strategy_id=strategy_id, version_id=expected_version, source_sha256=strategy["source_sha256"],
                reason=reason, counts_as_visual_failure=False, issue_resolved=False))
            self.project._event("repair_strategy_cancelled", strategy_id=strategy_id, cancellation_id=cancellation["id"])
            self.project._save()
            return {"cancellation": copy.deepcopy(cancellation), "idempotent": False}
