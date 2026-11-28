"""Scoped external visual observations over actual, immutable treatment evidence.

This bridge provides evidence and validates explicit observations. It does not
run a vision model, infer that an asset was seen, or certify an aesthetic win.
The existing treatment recorder remains the only authority for issue closure.
"""

import copy
import datetime
import inspect
import json
import secrets

from .errors import WorkflowError
from .inspection import _guide_checks
from .presets import portable_text, text
from .quality import _rect
from .storage import digest, identifier, now, project_lock, safe_path, verify_asset, write_new
from .treatment import BENEFITS, DETAILS, Treatment, _json


OPERATIONS = {"visual_review_prepare", "visual_review_claim", "visual_review_complete",
              "visual_review_state", "visual_review_cancel", "visual_review_reopen"}
COLLECTIONS = ("visual_review_tasks", "visual_review_events")
MAX_PAIRS = 16
LEASE_SECONDS = 3600
MAX_REFERENCE_LINEAGE = 512


def dispatch(request):
    from .project import Project
    request = dict(request)
    operation, project = request.pop("op", None), request.pop("project", None)
    if operation not in OPERATIONS:
        raise WorkflowError("unknown_operation", "Unknown visual review operation.")
    if not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply the project directory in 'project'.")
    method = getattr(VisualReview(Project(project)), operation)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)


def _words(value, label, limit):
    return portable_text(text(value, label, limit))


def _timestamp():
    return datetime.datetime.now(datetime.timezone.utc)


def _expired(value):
    try:
        return datetime.datetime.fromisoformat(value) <= _timestamp()
    except (ValueError, TypeError):
        raise WorkflowError("integrity_error", "Invalid visual review claim expiry.")


def _payload_digest(payload):
    return digest(json.dumps(payload, ensure_ascii=False, sort_keys=True, allow_nan=False).encode("utf-8"))


class VisualReview:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def _load(self, expected_version=None):
        Treatment(self.project)._load(expected_version)
        for key in COLLECTIONS:
            self.project.data.setdefault(key, [])

    def _record(self, collection, record):
        record = json.loads(_json(record))
        write_new(self.root / collection / (record["id"] + ".json"), _json(record))
        self.project.data[collection].append(record)
        return record

    def _event(self, task, kind, **fields):
        return self._record("visual_review_events", {"id": identifier("visual-event"),
            "review_id": task["id"], "kind": kind, "created_at": now(), **fields})

    def _task(self, review_id):
        task = self.project._find("visual_review_tasks", review_id)
        self.project._verify_record("visual_review_tasks", task)
        comparison = Treatment(self.project)._comparison(task["comparison_id"])
        if digest(_json(comparison)) != task["comparison_sha256"]:
            raise WorkflowError("stale_evidence", "Visual review comparison changed.")
        master = self.project._version(task["input_version"])
        self.project._integrity(master)
        if master["image"]["sha256"] != task["input_sha256"]:
            raise WorkflowError("stale_evidence", "Visual review master snapshot changed.")
        selected = [item for item in comparison["evidence"] if item["version_id"] == task["version_id"]]
        if selected != task["packet"]["evidence"]:
            raise WorkflowError("stale_evidence", "Visual review evidence selection changed.")
        treatment = Treatment(self.project)._treatment(comparison["treatment_id"])
        candidate = next((item for item in comparison["candidates"] if item["version_id"] == task["version_id"]), None)
        if (candidate is None or task["treatment_id"] != treatment["id"]
                or task["treatment_sha256"] != treatment["content_sha256"]
                or task["source_version"] != treatment["source_version"] or task["style"] != treatment["style"]
                or task["packet"]["annotation"] != treatment["annotation"]
                or task["packet"]["guides"] != treatment["guides"]
                or task["packet"]["candidate_sha256"] != candidate["sha256"]):
            raise WorkflowError("stale_evidence", "Visual review source, plan or candidate snapshot changed.")
        goal_fields = {"checks", "required_evidence_ids"}
        if [{key: value for key, value in item.items() if key not in goal_fields}
                for item in task["packet"]["objectives"]] != candidate["mapped_objectives"]:
            raise WorkflowError("stale_evidence", "Visual review objectives differ from the confirmed comparison.")
        if not 1 <= len(selected) <= MAX_PAIRS:
            raise WorkflowError("integrity_error", "Visual review evidence exceeds its bound.")
        if task["packet"].get("aesthetic_references", []) != self._version_references(task["version_id"]):
            raise WorkflowError("stale_evidence", "Visual review image reference provenance changed.")
        return task

    def _version_references(self, version_id):
        """Carry proven generation references through verified native finishing.

        External editor checkpoints and fresh unbound generated candidates are
        boundaries: their relationship to earlier reference pixels is unknown.
        This does not claim a native tone/heal operation consumed reference input.
        """
        from .execution import Execution
        flow = Execution(self.project)
        reviewed = self.project._version(version_id)
        version, seen, lineage = reviewed, set(), []
        for _step in range(MAX_REFERENCE_LINEAGE):
            if version["id"] in seen:
                raise WorkflowError("integrity_error", "Reference inheritance contains a version lineage cycle.")
            seen.add(version["id"])
            self.project._integrity(version)
            lineage.append({"id": version["id"], "parent_id": version.get("parent_id"),
                            "sha256": version["image"]["sha256"]})
            parameters = version.get("parameters", {})
            if parameters.get("reference_application") == "supplied_to_generation":
                execution = flow._execution(parameters.get("execution_id"))
                references = execution.get("references", [])
                objective = flow._objective(execution, parameters.get("objective_id"))
                candidate = self.project._find("candidates", version.get("candidate_id"))
                self.project._verify_record("candidates", candidate)
                verify_asset(self.root, candidate["image"])
                source = self.project._version(execution["source_version"])
                task_id = parameters.get("reference_task_id")
                actions = [item for item in self.project.data.get("execution_actions", [])
                           if item.get("kind") == "candidate_stage" and item.get("version_id") == version["id"]]
                if len(actions) != 1:
                    raise WorkflowError("stale_evidence", "Reference generation has no unique immutable candidate-stage receipt.")
                action = actions[0]
                self.project._verify_record("execution_actions", action)
                if (not 1 <= len(references) <= 3 or not isinstance(task_id, str) or not task_id
                        or version.get("kind") != "composite" or version.get("parent_id") != source["id"]
                        or version.get("base_image") != source["image"]
                        or parameters.get("source_version") != source["id"]
                        or parameters.get("source_sha256") != source["image"]["sha256"]
                        or parameters.get("execution_sha256") != execution["content_sha256"]
                        or parameters.get("reference_manifest_sha256") != execution.get("reference_manifest_sha256")
                        or version.get("job_id") != objective["job_id"] or candidate.get("job_id") != objective["job_id"]
                        or candidate.get("base_version") != source["id"]
                        or candidate.get("note") != "generation:" + task_id + ":" + candidate["image"]["sha256"]
                        or any(action.get(key) != parameters.get(key) for key in
                            ("execution_id", "objective_id", "execution_sha256", "reference_manifest_sha256", "reference_task_id", "reference_application"))
                        or action.get("source_version") != source["id"] or action.get("source_sha256") != source["image"]["sha256"]
                        or action.get("candidate_id") != candidate["id"] or action.get("job_id") != objective["job_id"]):
                    raise WorkflowError("stale_evidence", "Candidate reference generation, source, manifest or receipt does not match its proven execution.")
                result = copy.deepcopy(references)
                if version["id"] != reviewed["id"]:
                    origin = {"application": "inherited_from_generation", "generation_version": version["id"],
                        "generation_sha256": version["image"]["sha256"], "review_version": reviewed["id"],
                        "review_sha256": reviewed["image"]["sha256"], "native_steps": len(lineage) - 1,
                        "lineage_sha256": digest(_json(lineage)), "native_operation_consumed_references": False}
                    for reference in result:
                        reference["reference_origin"] = copy.deepcopy(origin)
                return result
            # A new generated/imported candidate is a new source of image pixels;
            # do not silently attribute its result to an older reference route.
            if version.get("kind") != "composite" or version.get("candidate_id") or not version.get("parent_id"):
                return []
            if parameters.get("operation_geometry") == "render_stack":
                # Replacement geometry samples its recorded stable source, which
                # may precede its UI parent. Follow the validated pixel source.
                from .render_stack import validate_stack_record
                version = validate_stack_record(self.project, version)
                continue
            native = (parameters.get("retouch") in {"tone", "heal"}
                      or parameters.get("lighting") == "linked_v1"
                      or parameters.get("finishing") == "native_noise_v1"
                      or parameters.get("operation_geometry") == "warp")
            if not native:
                return []
            parent = self.project._version(version["parent_id"])
            self.project._integrity(parent)
            if (version.get("base_image") != parent["image"] or not version.get("patch_image")
                    or not version.get("effective_mask")
                    or (parameters.get("source_version") is not None and parameters["source_version"] != parent["id"])
                    or (parameters.get("source_sha256") is not None and parameters["source_sha256"] != parent["image"]["sha256"])):
                raise WorkflowError("stale_evidence", "Native reference inheritance does not match its exact parent image.")
            version = parent
        raise WorkflowError("integrity_error", "Reference inheritance exceeds the bounded version lineage depth.")

    def _events(self, task):
        result = [item for item in self.project.data["visual_review_events"] if item["review_id"] == task["id"]]
        for event in result:
            self.project._verify_record("visual_review_events", event)
        return result

    def _recorded_submission(self, task):
        suffix = " [" + task["id"] + "]"
        records = [item for item in self.project.data["treatment_reviews"]
            if item["comparison_id"] == task["comparison_id"] and item["reviewer"].endswith(suffix)]
        if len(records) > 1:
            raise WorkflowError("integrity_error", "This visual review has more than one recorded submission.")
        if not records:
            return None
        self.project._verify_record("treatment_reviews", records[0])
        return records[0]

    def _pending(self, task, events):
        # A new lease must never replace a durable submission's payload. Older
        # events contain only its hash; recover their payload from the existing
        # treatment review when the handoff was already committed.
        recorded = self._recorded_submission(task)
        rejected = False
        for event in reversed(events):
            if event["kind"] in {"completed", "cancelled"}:
                return None
            if event["kind"] == "submission_rejected":
                rejected = True
            if event["kind"] == "submitting":
                if rejected and recorded is None:
                    return None
                payload = copy.deepcopy(event.get("payload"))
                if payload is not None and _payload_digest(payload) != event["payload_sha256"]:
                    raise WorkflowError("integrity_error", "Pending visual review payload no longer matches its hash.")
                if recorded is not None:
                    suffix = " [" + task["id"] + "]"
                    restored = {"reviewer": recorded["reviewer"][:-len(suffix)],
                        "observed_assets": copy.deepcopy(recorded["observed_assets"]),
                        "observations": copy.deepcopy(recorded["observations"])}
                    if task["packet"].get("aesthetic_references"):
                        if payload is None or "observed_reference_ids" not in payload:
                            raise WorkflowError("integrity_error", "Reference observations are missing from the durable review submission.")
                        restored["observed_reference_ids"] = copy.deepcopy(payload["observed_reference_ids"])
                    if _payload_digest(restored) != event["payload_sha256"]:
                        raise WorkflowError("integrity_error", "Recorded visual observations differ from their pending payload.")
                    payload = restored
                return {"payload_sha256": event["payload_sha256"], "payload": payload, "recorded": recorded}
        if recorded is not None:
            raise WorkflowError("integrity_error", "Recorded visual observations lack a pending submission event.")
        return None

    def _status(self, task):
        events = self._events(task)
        if not events:
            return {"status": "queued"}
        last = events[-1]
        if last["kind"] == "completed":
            return {"status": "completed", "completion": last}
        if last["kind"] == "cancelled":
            return {"status": "cancelled", "reason": last["reason"]}
        claim = next((item for item in reversed(events) if item["kind"] == "claimed"), None)
        if claim is None:
            raise WorkflowError("integrity_error", "Visual review events lack a claim.")
        pending = self._pending(task, events)
        expired = _expired(claim["expires_at"])
        return {"status": "submitting" if pending else "expired" if expired else "claimed",
                "claim": claim, "claim_expired": expired, "pending": pending}

    def _guard(self, review_id):
        # The per-task OS lock spans treatment_record's separate project lock.
        # It prevents cancel/reclaim and duplicate submissions during handoff.
        if not isinstance(review_id, str) or not review_id.startswith("visual-review-"):
            raise WorkflowError("invalid_argument", "Supply a visual review identifier.")
        directory = safe_path(self.root, "visual_review_locks/" + review_id)
        if not directory.is_dir():
            raise WorkflowError("not_found", "Unknown visual review task.")
        return project_lock(directory)

    def _current(self, task, expected_version):
        if expected_version != task["input_version"]:
            raise WorkflowError("stale_visual_review", "Prepare a new visual review after changing the current master.")

    def _public(self, task, packet=True):
        status = self._status(task)
        result = {key: copy.deepcopy(task[key]) for key in
            ("id", "created_at", "comparison_id", "treatment_id", "version_id", "input_version", "source_version", "style")}
        result.update({"status": status["status"], "automatic_visual_analysis": False,
            "user_acceptance": "pending", "training_authorized": False,
            "recovery_required": bool(status.get("pending")),
            "stale_master": task["input_version"] != self.project.data["current_version"],
            "reopened_from": task.get("reopened_from"), "evidence_count": len(task["packet"]["evidence"]),
            "objective_count": len(task["packet"]["objectives"])})
        if status.get("claim"):
            result["expires_at"] = status["claim"]["expires_at"]
            result["claim_expired"] = status["claim_expired"]
        if status.get("pending"):
            result["pending_payload_sha256"] = status["pending"]["payload_sha256"]
            if packet:
                result["pending_payload"] = copy.deepcopy(status["pending"]["payload"])
        if status.get("completion"):
            result.update({key: copy.deepcopy(status["completion"][key]) for key in
                ("treatment_review_id", "issue_ids", "resolved_issue_ids", "recommendations")})
            if "observed_reference_ids" in status["completion"]:
                result["observed_reference_ids"] = copy.deepcopy(status["completion"]["observed_reference_ids"])
        if status.get("reason"):
            result["reason"] = status["reason"]
        if packet:
            result["packet"] = copy.deepcopy(task["packet"])
            for item in result["packet"]["evidence"]:
                for side in ("before", "after"):
                    item[side + "_path"] = str(verify_asset(self.root, item[side]))
            result["packet"]["annotation_path"] = str(verify_asset(self.root, task["packet"]["annotation"]))
            for reference in result["packet"].get("aesthetic_references", []):
                reference["image_path"] = str(verify_asset(self.root, reference["image"]))
        return result

    def _prepare(self, comparison, expected_version, version_id=None, reopened_from=None):
        version_id = comparison["version_ids"][0] if version_id is None else version_id
        candidate = next((item for item in comparison["candidates"] if item["version_id"] == version_id), None)
        if candidate is None:
            raise WorkflowError("invalid_argument", "Select one candidate in this exact comparison.")
        treatment = Treatment(self.project)._treatment(comparison["treatment_id"])
        evidence = [copy.deepcopy(item) for item in comparison["evidence"] if item["version_id"] == version_id]
        if not 1 <= len(evidence) <= MAX_PAIRS:
            raise WorkflowError("invalid_argument", "Visual review evidence exceeds its single-candidate bound.")
        objectives = []
        for objective in candidate["mapped_objectives"]:
            tags = {objective["kind"], *[item["kind"] for item in objective["linked"]], "edge"}
            if "face" in tags:
                tags.update({"makeup", "expression", "body"})
            goals = copy.deepcopy(objective)
            goals["checks"] = _guide_checks(treatment["style"], sorted(tags))
            goals["required_evidence_ids"] = [item["id"] for item in evidence
                if item["view"] == "whole" or item["objective_id"] == objective["id"]]
            objectives.append(goals)
        source = self.project._version(expected_version)
        packet = {"schema_version": 1, "read_only": True, "native_size": comparison["native_size"],
            "baseline_version": comparison["baseline_version"], "baseline_sha256": comparison["baseline_sha256"],
            "candidate_sha256": candidate["sha256"], "objectives": objectives, "evidence": evidence,
            "annotation": copy.deepcopy(treatment["annotation"]), "guides": copy.deepcopy(treatment["guides"]),
            "repair": copy.deepcopy(comparison["repair"]), "protection_checks": copy.deepcopy(candidate["protection_checks"]),
            "instructions": ["实际打开每组 before 与 after；整图判断全局效果，native 保持原尺寸，context 检查完整连接。",
                "逐目标分开描述实际收益和细节保留；目标改善不能掩盖关联衣料、手腕、道具或回贴边界的新缺陷。",
                "妆容、表情与面颈光色联看；发现失败必须给出 context 内实际问题的原图坐标 issue_rect。",
                "返修同时检查原图和失败版，必须查看实际 issue_native 与 issue_context 两组的两套基线。",
                "不能确定则填写 uninspected；程序只核对证据和来源，不会替代看图判断或用户验收。"],
            "completion_schema": {"observations": "existing treatment observations; all objectives of this candidate required",
                "observed_assets": "all evidence ids actually viewed on both sides; not file paths",
                "failure_location": "issue_rect [x,y,width,height] required for each failed observation",
                "reviewer": "explicit human or Codex reviewer name, 1..60 characters"},
            "limits": {"candidates": 1, "objectives": 4, "evidence_pairs": MAX_PAIRS},
            "automatic_visual_analysis": False}
        references = self._version_references(version_id)
        if references:
            packet["aesthetic_references"] = references
            packet["instructions"].append("实际查看选定参考图，只按声明用途比较光色、妆感、美型力度、构图或材质；不同人的参考不得迁移身份。完成时显式填写 observed_reference_ids。")
            packet["completion_schema"]["observed_reference_ids"] = "all selected reference ids actually viewed; never infer from labels or hash checks"
        task = self._record("visual_review_tasks", {"id": identifier("visual-review"), "created_at": now(),
            "comparison_id": comparison["id"], "comparison_sha256": digest(_json(comparison)),
            "treatment_id": treatment["id"], "treatment_sha256": treatment["content_sha256"],
            "input_version": expected_version, "input_sha256": source["image"]["sha256"],
            "source_version": treatment["source_version"], "version_id": version_id, "style": treatment["style"],
            "packet": packet, **({"reopened_from": reopened_from} if reopened_from else {})})
        safe_path(self.root, "visual_review_locks/" + task["id"]).mkdir(parents=True, exist_ok=True)
        self.project._event("visual_review_prepared", review_id=task["id"], comparison_id=comparison["id"], version_id=version_id)
        return task

    def visual_review_prepare(self, comparison_id, expected_version, version_id=None):
        with project_lock(self.root):
            self._load(expected_version)
            comparison = Treatment(self.project)._comparison(comparison_id)
            task = self._prepare(comparison, expected_version, version_id)
            self.project._save()
            return {"task": self._public(task)}

    def visual_review_claim(self, review_id, expected_version):
        with self._guard(review_id), project_lock(self.root):
            self._load(expected_version)
            task = self._task(review_id)
            self._current(task, expected_version)
            if self._status(task)["status"] not in {"queued", "expired", "submitting"}:
                raise WorkflowError("invalid_transition", "Only queued, expired or interrupted reviews can be claimed.")
            token = secrets.token_urlsafe(32)
            expires = (_timestamp() + datetime.timedelta(seconds=LEASE_SECONDS)).isoformat()
            self._event(task, "claimed", token_sha256=digest(token.encode("utf-8")), expires_at=expires)
            self.project._save()
            return {"task": self._public(task), "claim_token": token, "expires_at": expires}

    def _payload(self, task, observations, observed_assets, reviewer, observed_reference_ids=None):
        reviewer = _words(reviewer, "reviewer", 60)
        required = {item["id"] for item in task["packet"]["evidence"]}
        if (not isinstance(observed_assets, list) or any(not isinstance(item, str) for item in observed_assets)
                or len(observed_assets) != len(set(observed_assets)) or set(observed_assets) != required):
            raise WorkflowError("visual_review_evidence_required", "Explicitly acknowledge every before/after evidence pair in this bounded task.")
        goals = {item["id"]: item for item in task["packet"]["objectives"]}
        if not isinstance(observations, list) or not 1 <= len(observations) <= 16:
            raise WorkflowError("invalid_argument", "Return 1 to 16 concrete goal observations.")
        seen = set()
        normalized = []
        for observation in observations:
            if not isinstance(observation, dict) or set(observation) - {
                    "version_id", "objective_id", "benefit", "details", "benefit_note", "details_note", "evidence_ids", "issue_rect"}:
                raise WorkflowError("invalid_argument", "Unknown visual observation field.")
            if any(not isinstance(observation.get(field), str) for field in ("version_id", "objective_id", "benefit", "details")):
                raise WorkflowError("invalid_argument", "Visual observation identifiers and states must be strings.")
            goal = goals.get(observation.get("objective_id"))
            if goal is None or observation.get("version_id") != task["version_id"]:
                raise WorkflowError("visual_review_scope", "Observe only the selected candidate and its declared objectives.")
            seen.add(goal["id"])
            if observation.get("benefit") not in BENEFITS or observation.get("details") not in DETAILS:
                raise WorkflowError("invalid_argument", "Use supported explicit visual observation states.")
            ids = observation.get("evidence_ids")
            if (not isinstance(ids, list) or any(not isinstance(item, str) for item in ids)
                    or len(ids) != len(set(ids)) or set(ids) != set(goal["required_evidence_ids"])):
                raise WorkflowError("visual_review_evidence_required", "Each objective must cite all its whole, native, linked and actual-issue baselines.")
            failed = observation.get("benefit") in {"unchanged", "worse"} or observation.get("details") == "failed"
            if failed and observation.get("issue_rect") is None:
                raise WorkflowError("visual_review_location_required", "Locate the actual failure inside the declared linked context.")
            entry = {key: observation[key] for key in ("version_id", "objective_id", "benefit", "details")}
            for field in ("benefit_note", "details_note"):
                note = observation.get(field, "")
                if not isinstance(note, str) or len(note) > 2000:
                    raise WorkflowError("invalid_argument", "Visual observation notes must be bounded text.")
                entry[field] = portable_text(note.strip())
            entry["evidence_ids"] = list(ids)
            if observation.get("issue_rect") is not None:
                entry["issue_rect"] = _rect(observation["issue_rect"], tuple(task["packet"]["native_size"]))
            normalized.append(entry)
        if seen != set(goals):
            raise WorkflowError("visual_review_incomplete", "Review every objective in this single-candidate task, or mark an uncertain objective uninspected.")
        result = {"reviewer": reviewer, "observed_assets": list(observed_assets), "observations": normalized}
        references = {item["id"] for item in task["packet"].get("aesthetic_references", [])}
        if references or observed_reference_ids:
            if (not isinstance(observed_reference_ids, list) or any(not isinstance(key, str) for key in observed_reference_ids)
                    or len(set(observed_reference_ids)) != len(observed_reference_ids) or set(observed_reference_ids) != references):
                raise WorkflowError("visual_review_references_required", "Explicitly acknowledge exactly the selected reference images actually viewed.")
            result["observed_reference_ids"] = list(observed_reference_ids)
        return result

    def _claim(self, status, claim_token):
        if not isinstance(claim_token, str) or not claim_token or len(claim_token) > 256:
            raise WorkflowError("invalid_claim", "Supply the private scoped visual review claim token.")
        claim = status.get("claim") or status.get("completion") or {}
        if not secrets.compare_digest(claim.get("token_sha256", ""), digest(claim_token.encode("utf-8"))):
            raise WorkflowError("invalid_claim", "This claim belongs to another attempt or review.")
        if status["status"] not in {"claimed", "submitting", "completed"}:
            raise WorkflowError("invalid_claim", "This visual review claim expired or was cancelled.")
        if status["status"] != "completed" and _expired(claim["expires_at"]):
            raise WorkflowError("invalid_claim", "This visual review claim expired; reclaim it before recovering the pending submission.")
        return claim

    def _result(self, task, completion, idempotent=False):
        review = self.project._find("treatment_reviews", completion["treatment_review_id"])
        self.project._verify_record("treatment_reviews", review)
        repair_issue = (task["packet"].get("repair") or {}).get("issue_id")
        risks = [{key: copy.deepcopy(item[key]) for key in ("id", "version_id", "label", "rect", "state")}
            for item in self.project.data["quality_issues"] if item.get("treatment_id") == task["treatment_id"]
            and (item["version_id"] == task["version_id"] or item["id"] == repair_issue) and item["state"] == "open"]
        return {"task": self._public(task), "treatment_review": copy.deepcopy(review),
            "issue_ids": copy.deepcopy(completion["issue_ids"]), "resolved_issue_ids": copy.deepcopy(completion["resolved_issue_ids"]),
            "recommendations": copy.deepcopy(completion["recommendations"]), "risks": risks, "idempotent": idempotent,
            "automatic_visual_analysis": False, "user_acceptance": "pending", "training_authorized": False}

    def _finish(self, task, payload, token_sha256, payload_sha256, recorded):
        recommendations = []
        for item in payload["observations"]:
            failed = item["benefit"] in {"unchanged", "worse"} or item["details"] == "failed"
            recommendations.append({"objective_id": item["objective_id"],
                "action": "repair" if failed else "inspect" if "uninspected" in {item["benefit"], item["details"]} else "continue_other_checks",
                "note": item["details_note"] if failed else item["benefit_note"],
                **({"rect": copy.deepcopy(item["issue_rect"])} if item.get("issue_rect") is not None else {})})
        completion = self._event(task, "completed", token_sha256=token_sha256, payload_sha256=payload_sha256,
            treatment_review_id=recorded["id"], issue_ids=recorded["issue_ids"], resolved_issue_ids=recorded["resolved_issue_ids"],
            recommendations=recommendations,
            **({"observed_reference_ids": copy.deepcopy(payload["observed_reference_ids"])} if "observed_reference_ids" in payload else {}))
        self.project._event("visual_review_completed", review_id=task["id"], treatment_review_id=recorded["id"])
        self.project._save()
        return completion

    def visual_review_complete(self, review_id, claim_token, expected_version, observations, observed_assets, reviewer, observed_reference_ids=None):
        with self._guard(review_id):
            with project_lock(self.root):
                self._load(expected_version)
                task = self._task(review_id)
                self._current(task, expected_version)
                payload = self._payload(task, observations, observed_assets, reviewer, observed_reference_ids)
                payload_sha256 = _payload_digest(payload)
                status = self._status(task)
                claim = self._claim(status, claim_token)
                if status["status"] == "completed":
                    if status["completion"]["payload_sha256"] != payload_sha256:
                        raise WorkflowError("invalid_transition", "A completed review accepts only an exact idempotent retry; reopen it for new findings.")
                    return self._result(task, status["completion"], True)
                marker = payload["reviewer"] + " [" + review_id + "]"
                pending = status.get("pending")
                if pending:
                    if pending["payload_sha256"] != payload_sha256:
                        raise WorkflowError("invalid_transition", "Recover the exact pending submission before changing its observations.")
                recovered = pending["recorded"] if pending else None
                if recovered is not None:
                    self.project._verify_record("treatment_reviews", recovered)
                    if recovered["observations"] != payload["observations"] or recovered["observed_assets"] != payload["observed_assets"]:
                        raise WorkflowError("integrity_error", "Recovered visual observations differ from their pending payload.")
                    completed = self._finish(task, payload, claim["token_sha256"], payload_sha256, recovered)
                    return self._result(task, completed, True)
                if pending is None:
                    self._event(task, "submitting", payload_sha256=payload_sha256, payload=payload)
                    self.project._save()
            try:
                result = Treatment(self.project).treatment_record(task["comparison_id"], expected_version,
                    payload["observations"], marker, payload["observed_assets"])
            except WorkflowError:
                with project_lock(self.root):
                    self._load()
                    task = self._task(review_id)
                    self._event(task, "submission_rejected")
                    self.project._save()
                raise
            with project_lock(self.root):
                self._load()
                task = self._task(review_id)
                completed = self._finish(task, payload, claim["token_sha256"], payload_sha256, result["review"])
                return self._result(task, completed)

    def visual_review_cancel(self, review_id, expected_version, reason):
        reason = _words(reason, "cancellation reason", 500)
        with self._guard(review_id), project_lock(self.root):
            self._load(expected_version)
            task = self._task(review_id)
            self._current(task, expected_version)
            if self._status(task)["status"] in {"completed", "cancelled"}:
                raise WorkflowError("invalid_transition", "Only an unfinished visual review can be cancelled.")
            if any(item["reviewer"].endswith(" [" + review_id + "]") for item in self.project.data["treatment_reviews"]):
                raise WorkflowError("invalid_transition", "This submission was already recorded; retry its exact completion to recover it.")
            self._event(task, "cancelled", reason=reason)
            self.project._save()
            return {"task": self._public(task)}

    def visual_review_reopen(self, review_id, expected_version, reason):
        reason = _words(reason, "reopen reason", 500)
        with self._guard(review_id), project_lock(self.root):
            self._load(expected_version)
            previous = self._task(review_id)
            if self._status(previous)["status"] not in {"completed", "cancelled"}:
                raise WorkflowError("invalid_transition", "Complete or cancel a review before reopening it.")
            comparison = Treatment(self.project)._comparison(previous["comparison_id"])
            task = self._prepare(comparison, expected_version, previous["version_id"], review_id)
            self.project._event("visual_review_reopened", previous_review_id=review_id, review_id=task["id"], reason=reason)
            self.project._save()
            return {"task": self._public(task)}

    def visual_review_state(self, review_id=None, expected_version=None):
        with project_lock(self.root):
            self._load(expected_version)
            # Listing old tasks must not reread dozens of full-resolution photo
            # sets. Full source, comparison and asset checks run on selection,
            # claim and completion; summaries are never an acceptance result.
            tasks = self.project.data["visual_review_tasks"][-50:]
            for task in tasks:
                self.project._verify_record("visual_review_tasks", task)
            selected = self._task(review_id) if review_id else None
            return {"tasks": [self._public(item, False) for item in reversed(tasks)],
                "selected_task": self._public(selected) if selected else None,
                "automatic_visual_analysis": False, "user_acceptance": "pending", "training_authorized": False}
