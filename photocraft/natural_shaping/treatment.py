"""Explicit source-based goals, comparable candidates and localized repair evidence.

The module organizes observations; it neither estimates beauty nor selects a
winner. A benefit observation, technical protection and user acceptance are
different facts. No operation calls a model or silently adopts a version.
"""

import copy
import inspect
import json
import re

from PIL import Image, ImageDraw

from .aesthetic_context import aesthetic_profile
from .errors import WorkflowError
from .images import image_asset, load_image, number
from .presets import portable_text, recipe_id, text
from .quality import Quality, _difference, _overlay, _paint, _rect
from .storage import (_is_link_or_reparse, digest, identifier, now, project_lock,
                      safe_path, verify_asset, write_immutable_atomic)


OPERATIONS = {"treatment_prepare", "treatment_confirm", "treatment_compare", "treatment_record",
              "treatment_repair", "treatment_recheck", "treatment_state"}
KINDS = {"face", "body", "hand", "cord", "prop", "hair", "floor", "edge", "canvas"}
COLLECTIONS = ("treatments", "treatment_confirmations", "treatment_comparisons", "treatment_reviews", "treatment_repairs")
BENEFITS = {"improved", "unchanged", "worse", "uninspected"}
DETAILS = {"passed", "failed", "uninspected"}


def _json(value):
    return (json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")


def dispatch(request):
    from .project import Project
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS:
        raise WorkflowError("unknown_operation", "Unknown treatment operation.")
    if not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply the project directory in 'project'.")
    method = getattr(Treatment(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)


def _words(value, label, limit=2000):
    return portable_text(text(value, label, limit))


def _plan_content(plan):
    return {"id": plan["id"], "base_version": plan["base_version"], "summary": plan["summary"],
            "risks": [{"id": item["id"], "label": item["label"]} for item in plan["risks"]]}


def _lineage(project, version):
    result, seen = [], set()
    while version:
        if version["id"] in seen:
            raise WorkflowError("integrity_error", "Version lineage contains a cycle.")
        seen.add(version["id"])
        project._integrity(version)
        result.append(version)
        version = project._version(version["parent_id"]) if version["parent_id"] else None
    return result


def _union(rectangles):
    x, y = min(item[0] for item in rectangles), min(item[1] for item in rectangles)
    right = max(item[0] + item[2] for item in rectangles)
    bottom = max(item[1] + item[3] for item in rectangles)
    return [x, y, right - x, bottom - y]


def _box(rect):
    x, y, width, height = rect
    return x, y, x + width, y + height


def _contains(outer, inner):
    return (outer[0] <= inner[0] and outer[1] <= inner[1]
            and inner[0] + inner[2] <= outer[0] + outer[2]
            and inner[1] + inner[3] <= outer[1] + outer[3])


def _context(rect, size):
    x, y, width, height = rect
    pad = max(16, round(max(width, height) * .2))
    left, top = max(0, x - pad), max(0, y - pad)
    right, bottom = min(size[0], x + width + pad), min(size[1], y + height + pad)
    return [left, top, right - left, bottom - top]


def _region(value, size, label):
    if not isinstance(value, dict) or set(value) - {"id", "kind", "label", "rect"} or value.get("kind") not in KINDS:
        raise WorkflowError("invalid_argument", label + " requires id, supported kind, label and native rect.")
    return {"id": recipe_id(value.get("id")), "kind": value["kind"],
            "label": _words(value.get("label"), label + " label", 200), "rect": _rect(value.get("rect"), size)}


def _objectives(value, size):
    if not isinstance(value, list) or not 1 <= len(value) <= 4:
        raise WorkflowError("invalid_argument", "Declare 1 to 4 concrete treatment objectives.")
    result, seen = [], set()
    for raw in value:
        if not isinstance(raw, dict) or set(raw) - {"id", "kind", "label", "target", "rect", "linked", "protect", "acceptance"}:
            raise WorkflowError("invalid_argument", "Unknown objective field.")
        region = _region({key: raw.get(key) for key in ("id", "kind", "label", "rect")}, size, "objective")
        if region["id"] in seen:
            raise WorkflowError("invalid_argument", "Objective ids must be unique.")
        seen.add(region["id"])
        region.update({"target": _words(raw.get("target"), "concrete target"),
                       "acceptance": _words(raw.get("acceptance"), "visible acceptance criteria"),
                       "linked": [], "protect": []})
        for key in ("linked", "protect"):
            entries = raw.get(key, [])
            if not isinstance(entries, list) or len(entries) > 3:
                raise WorkflowError("invalid_argument", "Each objective allows at most 3 " + key + " regions.")
            local = set()
            for item in entries:
                item = _region(item, size, key + " region")
                if item["id"] in local:
                    raise WorkflowError("invalid_argument", "Related region ids must be unique within their objective.")
                local.add(item["id"])
                region[key].append(item)
        if region["kind"] in {"face", "body", "hand", "cord", "prop"} and not region["linked"]:
            raise WorkflowError("treatment_context_required", "Face, body and connected structures require an explicit complete linked context.")
        target = Image.new("L", size, 0)
        ImageDraw.Draw(target).rectangle((region["rect"][0], region["rect"][1],
            region["rect"][0] + region["rect"][2] - 1, region["rect"][1] + region["rect"][3] - 1), fill=255)
        target, _ = _paint(size, target, [], [{"mode": "protect", "shape": "rect", "rect": item["rect"]} for item in region["protect"]])
        if target.getbbox() is None:
            raise WorkflowError("empty_mask", "Hard protection covers the complete objective; revise the responsibility area.")
        result.append(region)
    return result


def _guides(value, objectives, size):
    if value is None:
        return []
    if not isinstance(value, list) or len(value) > 16:
        raise WorkflowError("invalid_argument", "Supply at most 16 native auxiliary lines or anchors.")
    result, seen = [], set()
    for item in value:
        if (not isinstance(item, dict) or set(item) - {"id", "label", "objective_id", "kind", "points"}
                or item.get("kind") not in {"line", "anchor"} or item.get("objective_id") not in {entry["id"] for entry in objectives}):
            raise WorkflowError("invalid_argument", "Guides require id, label, objective_id, kind and native points.")
        key = recipe_id(item.get("id"))
        if key in seen:
            raise WorkflowError("invalid_argument", "Guide ids must be unique.")
        seen.add(key)
        points = item.get("points")
        if (not isinstance(points, list) or (len(points) != 1 if item["kind"] == "anchor" else not 2 <= len(points) <= 8)):
            raise WorkflowError("invalid_argument", "An anchor has one point; a line has 2 to 8 points.")
        normalized = []
        for point in points:
            if not isinstance(point, (list, tuple)) or len(point) != 2:
                raise WorkflowError("invalid_argument", "Guide points must be native [x,y].")
            normalized.append([number(point[0], "guide x", 0, size[0] - 1), number(point[1], "guide y", 0, size[1] - 1)])
        result.append({"id": key, "label": _words(item.get("label"), "guide label", 200),
                       "objective_id": item["objective_id"], "kind": item["kind"], "points": normalized})
    return result


def _small(image):
    ratio = min(1, 720 / image.height)
    result = image.resize((max(1, round(image.width * ratio)), max(1, round(image.height * ratio))), Image.Resampling.LANCZOS) if ratio < 1 else image.copy()
    result.info = dict(image.info)
    return result


def _annotation(image, objectives, guides):
    result = _small(image).convert("RGB")
    ratio = result.height / image.height
    draw = ImageDraw.Draw(result)
    for index, objective in enumerate(objectives, 1):
        for entries, color in (([objective], (40, 155, 250)), (objective["linked"], (40, 210, 145)),
                               (objective["protect"], (255, 160, 45))):
            for item in entries:
                x, y, width, height = item["rect"]
                rect = tuple(round(value * ratio) for value in (x, y, x + width - 1, y + height - 1))
                draw.rectangle(rect, outline=color, width=2)
                draw.text((rect[0] + 3, rect[1] + 3), str(index), fill=color)
    for index, guide in enumerate(guides, 1):
        points = [(round(x * ratio), round(y * ratio)) for x, y in guide["points"]]
        color = (210, 110, 255)
        if guide["kind"] == "line":
            draw.line(points, fill=color, width=2)
        for x, y in points:
            draw.ellipse((x - 3, y - 3, x + 3, y + 3), outline=color, width=2)
        draw.text((points[0][0] + 4, points[0][1] + 4), "G" + str(index), fill=color)
    result.info = dict(image.info)
    return result


def _assessment(project, comparison):
    states = {(version_id, objective["id"]): {"version_id": version_id, "objective_id": objective["id"],
        "benefit": "uninspected", "details": "uninspected", "benefit_note": "", "details_note": "", "evidence_ids": []}
        for version_id in comparison["version_ids"] for objective in comparison["objectives"]}
    reviews = [item for item in project.data.get("treatment_reviews", []) if item["comparison_id"] == comparison["id"]]
    for review in reviews:
        project._verify_record("treatment_reviews", review)
        for observation in review["observations"]:
            states[(observation["version_id"], observation["objective_id"])] = copy.deepcopy(observation)
    for state in states.values():
        state["status"] = ("failed" if state["benefit"] in {"unchanged", "worse"} or state["details"] == "failed"
                           else "passed" if state["benefit"] == "improved" and state["details"] == "passed" else "pending")
    coverage = {key: sum(item["status"] == key for item in states.values()) for key in ("passed", "failed", "pending")}
    return {"status": "failed" if coverage["failed"] else "pending" if coverage["pending"] else "passed",
            "coverage": {"total": len(states), **coverage}, "observations": list(states.values()), "review_count": len(reviews)}


class Treatment:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def _load(self, expected_version=None):
        self.project._reload()
        if expected_version is not None:
            self.project._expect(expected_version)
        self.project._integrity()
        for key in (*COLLECTIONS, "quality_masks", "quality_reports", "quality_issues", "quality_presets"):
            self.project.data.setdefault(key, [])

    def _record(self, collection, record):
        if collection not in (*COLLECTIONS, "quality_masks"):
            raise WorkflowError("invalid_path", "Treatment records require a known collection.")
        record = json.loads(_json(record))
        record_id = record.get("id") if isinstance(record, dict) else None
        if not isinstance(record_id, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,128}", record_id):
            raise WorkflowError("invalid_path", "Treatment record ids must be simple bounded identifiers.")
        parent = self.root / collection
        # A dangling junction or symlink must not cause a missing target to be
        # created. Existing in-project directory links may resolve normally,
        # but safe_path must first prove the resolved parent stays in the root.
        if _is_link_or_reparse(parent) and not parent.is_dir():
            raise WorkflowError("invalid_path", "Treatment record directory links must resolve to an existing directory.")
        parent = safe_path(self.root, collection)
        if parent.exists() and not parent.is_dir():
            raise WorkflowError("invalid_path", "Treatment record parent must be a directory.")
        # Resolve the parent only: the atomic publisher checks the unresolved
        # final directory entry for symlinks/reparse points before publishing.
        write_immutable_atomic(parent / (record_id + ".json"), _json(record))
        self.project.data[collection].append(record)
        return record

    def _treatment(self, treatment_id):
        record = self.project._find("treatments", treatment_id)
        self.project._verify_record("treatments", record)
        content = {key: value for key, value in record.items() if key != "content_sha256"}
        if digest(_json(content)) != record["content_sha256"]:
            raise WorkflowError("integrity_error", "The treatment goal snapshot changed.")
        source = self.project._version(record["source_version"])
        self.project._integrity(source)
        if source["image"]["sha256"] != record["source_sha256"]:
            raise WorkflowError("stale_evidence", "The treatment source belongs to different pixels.")
        plan = self.project._find("plans", record["plan_id"])
        if digest(_json(_plan_content(plan))) != record["plan_sha256"]:
            raise WorkflowError("stale_plan", "The bound project plan changed; prepare and confirm new objectives.")
        verify_asset(self.root, record["annotation"])
        verify_asset(self.root, record["source_preview"])
        return record

    def _confirmation(self, treatment, required=False):
        records = [item for item in self.project.data["treatment_confirmations"] if item["treatment_id"] == treatment["id"]]
        for item in records:
            self.project._verify_record("treatment_confirmations", item)
            if item["treatment_sha256"] != treatment["content_sha256"] or item["source_sha256"] != treatment["source_sha256"]:
                raise WorkflowError("stale_evidence", "Treatment confirmation belongs to other source pixels or objectives.")
        confirmed = records[-1] if records else None
        if confirmed and self.project._find("plans", treatment["plan_id"])["state"] != "confirmed":
            raise WorkflowError("stale_plan", "The project plan is no longer confirmed.")
        if required and not confirmed:
            raise WorkflowError("treatment_confirmation_required", "Show the source annotation and explicitly confirm the treatment before comparing results.")
        return confirmed

    def _public_treatment(self, record):
        return {**copy.deepcopy(record), "annotation_path": str(verify_asset(self.root, record["annotation"])),
                "source_preview_path": str(verify_asset(self.root, record["source_preview"])),
                "confirmed": bool(self._confirmation(record))}

    def treatment_prepare(self, expected_version, style, objectives, plan_id=None, guides=None, profile_path=None, profile_read_root=None,
                          require_no_existing_plan=False, expected_source_sha256=None, expected_project_id=None):
        if style not in {"natural", "highp"}:
            raise WorkflowError("invalid_argument", "Treatment style must be natural or highp.")
        if type(require_no_existing_plan) is not bool:
            raise WorkflowError("invalid_argument", "require_no_existing_plan must be boolean.")
        if expected_source_sha256 is not None and (not isinstance(expected_source_sha256, str)
                or re.fullmatch(r"[0-9a-f]{64}", expected_source_sha256) is None):
            raise WorkflowError("invalid_argument", "Expected source SHA-256 must be a lowercase 64-digit hex digest.")
        if expected_project_id is not None and (not isinstance(expected_project_id, str)
                or re.fullmatch(r"[A-Za-z0-9_-]{1,128}", expected_project_id) is None):
            raise WorkflowError("invalid_argument", "Expected project ID must be a bounded project identifier.")
        if require_no_existing_plan and (not expected_version or expected_source_sha256 is None or plan_id is not None):
            raise WorkflowError("invalid_argument", "Preparing a fresh project requires a source version and SHA-256 and cannot select an existing plan.")
        with project_lock(self.root):
            # Inspect the original schema before _load supplies optional defaults.
            # Fresh projects may omit both collections; a partially present pair
            # is incomplete and must never be mistaken for a confirmed absence.
            if require_no_existing_plan:
                self.project._reload()
                present = [key in self.project.data for key in ("treatments", "treatment_confirmations")]
                if present[0] != present[1]:
                    raise WorkflowError("incomplete_plan_authority", "Project treatment authority is incomplete; use the existing plan workflow.")
            self._load(expected_version)
            if expected_project_id is not None and self.project.data.get("project_id") != expected_project_id:
                raise WorkflowError("stale_project", "The project differs from the selected draft. Refresh the project.")
            source = self.project._version()
            if expected_source_sha256 is not None and source["image"]["sha256"] != expected_source_sha256:
                raise WorkflowError("stale_source", "The current source pixels differ from the selected draft. Refresh the project.")
            if require_no_existing_plan:
                status = self.project._status_locked()
                if status.get("plan_authority_complete") is not True:
                    raise WorkflowError("incomplete_plan_authority", "Project treatment authority is incomplete; use the existing plan workflow.")
                plans = status.get("plans")
                if not isinstance(plans, list):
                    raise WorkflowError("invalid_project", "Project plan index is invalid.")
                if plans or status["treatments"]:
                    raise WorkflowError("existing_plan", "The project already has a plan or treatment; use the existing plan workflow.")
            image = load_image(verify_asset(self.root, source["image"]))
            objectives = _objectives(objectives, image.size)
            guides = _guides(guides, objectives, image.size)
            context = aesthetic_profile(profile_path, style, sorted({item["kind"] for item in objectives}), profile_read_root)
            if plan_id:
                plan = self.project._find("plans", plan_id)
                if plan["base_version"] != expected_version:
                    raise WorkflowError("stale_plan", "Draw objectives on the exact source of this project plan.")
            else:
                plan = next((item for item in reversed(self.project.data["plans"]) if item["base_version"] == expected_version), None)
                if plan is None:
                    plan = {"id": identifier("plan"), "base_version": expected_version,
                            "summary": " / ".join(item["label"] + ": " + item["target"] for item in objectives),
                            "risks": [], "state": "draft", "created_at": now()}
                    self.project.data["plans"].append(plan)
                    self.project._event("plan_created", plan_id=plan["id"])
            record = {"id": identifier("treatment"), "created_at": now(), "source_version": source["id"],
                "source_sha256": source["image"]["sha256"], "source_original_sha256": self.project.data["source"]["sha256"],
                "native_size": list(image.size), "plan_id": plan["id"], "plan_sha256": digest(_json(_plan_content(plan))),
                "style": style, "objectives": objectives, "guides": guides, "aesthetic_context": context,
                "annotation": image_asset(self.root, _annotation(image, objectives, guides)),
                "source_preview": image_asset(self.root, _small(image)),
                "legend": {"blue": "responsibility", "green": "complete linked context", "orange": "hard pixel protection", "purple": "explicit auxiliary guides"},
                "automatic_landmarks": False, "automatic_aesthetic_score": False, "user_acceptance": "pending", "training_authorized": False}
            record["content_sha256"] = digest(_json(record))
            record = self._record("treatments", record)
            self.project._event("treatment_prepared", treatment_id=record["id"], source_version=source["id"])
            self.project._save()
            return {"treatment": self._public_treatment(record)}

    def treatment_confirm(self, treatment_id, expected_version):
        with project_lock(self.root):
            self._load(expected_version)
            treatment = self._treatment(treatment_id)
            if treatment["source_version"] != expected_version:
                raise WorkflowError("stale_treatment", "Return to the exact treatment source or prepare new source-based objectives.")
            confirmation = self._confirmation(treatment)
            if confirmation is None:
                plan = self.project._find("plans", treatment["plan_id"])
                plan["state"], plan["confirmed_at"] = "confirmed", now()
                confirmation = self._record("treatment_confirmations", {"id": identifier("treatment-confirm"),
                    "created_at": now(), "treatment_id": treatment_id, "treatment_sha256": treatment["content_sha256"],
                    "source_version": expected_version, "source_sha256": treatment["source_sha256"], "plan_id": plan["id"]})
                self.project._event("plan_confirmed", plan_id=plan["id"])
                self.project._event("treatment_confirmed", treatment_id=treatment_id, confirmation_id=confirmation["id"])
                self.project._save()
            return {"treatment": self._public_treatment(treatment), "confirmation": copy.deepcopy(confirmation)}

    def _eligible(self, treatment, version):
        if not self._confirmation(treatment):
            return "plan_unconfirmed"
        if version["id"] == treatment["source_version"]:
            return "baseline_reference"
        lineage = _lineage(self.project, version)
        if treatment["source_version"] not in {item["id"] for item in lineage}:
            return "unrelated_baseline"
        if [version["image"]["width"], version["image"]["height"]] != treatment["native_size"]:
            return "frame_changed"
        if any([item["image"]["width"], item["image"]["height"]] != treatment["native_size"] for item in lineage[:next(index for index, item in enumerate(lineage) if item["id"] == treatment["source_version"]) + 1]):
            return "frame_changed"
        if version.get("plan_id") != treatment["plan_id"]:
            return "wrong_plan"
        if version["reviews"]["technical"]["state"] != "passed":
            return "technical_review_required"
        return None

    def _mapped_objective(self, objective, treatment, version):
        from .inspection import _mapped_from_version
        size = tuple(treatment["native_size"])
        mapped = copy.deepcopy(objective)
        mapped["source_rect"] = list(objective["rect"])
        mapped["rect"] = _mapped_from_version(self.project, version, treatment["source_version"], objective["rect"], size)
        for linked in mapped["linked"]:
            linked["source_rect"] = list(linked["rect"])
            linked["rect"] = _mapped_from_version(self.project, version, treatment["source_version"], linked["rect"], size)
        # Explicit hard protection stays at the same source/output pixels.
        mapped["context_rect"] = _context(_union([mapped["rect"], *[item["rect"] for item in mapped["linked"]],
                                                 *[item["rect"] for item in mapped["protect"]]]), size)
        return mapped

    def _comparison(self, comparison_id):
        record = self.project._find("treatment_comparisons", comparison_id)
        self.project._verify_record("treatment_comparisons", record)
        treatment = self._treatment(record["treatment_id"])
        self._confirmation(treatment, required=True)
        if (record["baseline_version"] != treatment["source_version"] or record["baseline_sha256"] != treatment["source_sha256"]
                or record["treatment_sha256"] != treatment["content_sha256"] or record["objectives"] != treatment["objectives"]):
            raise WorkflowError("stale_evidence", "The candidate comparison uses another treatment baseline.")
        for item in record["candidates"]:
            version = self.project._version(item["version_id"])
            self.project._integrity(version)
            if version["image"]["sha256"] != item["sha256"] or self._eligible(treatment, version):
                raise WorkflowError("stale_evidence", "Candidate evidence no longer matches its eligible immutable version.")
            report = self.project._find("quality_reports", item["quality_report_id"])
            self.project._verify_record("quality_reports", report)
            if (report["version_id"] != item["version_id"] or report["version_sha256"] != item["sha256"]
                    or report["reference_version"] != record["baseline_version"] or report["reference_sha256"] != record["baseline_sha256"]):
                raise WorkflowError("stale_evidence", "Candidate diagnostics belong to another exact baseline or output.")
        for evidence in record["evidence"]:
            verify_asset(self.root, evidence["before"])
            verify_asset(self.root, evidence["after"])
        if record.get("repair"):
            failed = self.project._version(record["repair"]["failed_version"])
            self.project._integrity(failed)
            if failed["image"]["sha256"] != record["repair"]["failed_sha256"]:
                raise WorkflowError("stale_evidence", "Repair evidence belongs to different failed pixels.")
        return record

    def _public_comparison(self, record, version_id=None):
        result = copy.deepcopy(record)
        if version_id is not None:
            result["evidence"] = [item for item in result["evidence"] if item["version_id"] == version_id]
        for item in result["evidence"]:
            item["before_path"] = str(verify_asset(self.root, item["before"]))
            item["after_path"] = str(verify_asset(self.root, item["after"]))
        result.update(_assessment(self.project, record))
        repair_issue = record["repair"]["issue_id"] if record.get("repair") else None
        result["issues"] = [{"id": item["id"], "version_id": item["version_id"], "objective_id": item["treatment_objective"],
            "rect": list(item["rect"]), "label": item["label"], "state": item["state"], "comparison_id": item["treatment_comparison"]}
            for item in self.project.data["quality_issues"] if item.get("treatment_id") == record["treatment_id"]
            and (item["version_id"] in record["version_ids"] or item["id"] == repair_issue)
            and (version_id is None or item["version_id"] == version_id or item["id"] == repair_issue)]
        return result

    def _make_comparison(self, treatment, versions, repair=None):
        baseline = self.project._version(treatment["source_version"])
        before = load_image(verify_asset(self.root, baseline["image"]))
        record = {"id": identifier("treatment-compare"), "created_at": now(), "treatment_id": treatment["id"],
            "treatment_sha256": treatment["content_sha256"], "baseline_version": baseline["id"],
            "baseline_sha256": baseline["image"]["sha256"], "native_size": list(before.size),
            "version_ids": [item["id"] for item in versions], "candidates": [], "objectives": copy.deepcopy(treatment["objectives"]),
            "evidence": [], "repair": copy.deepcopy(repair), "automatic_aesthetic_score": False,
            "automatic_winner": None, "user_acceptance": "pending", "training_authorized": False}
        failed_version = self.project._version(repair["failed_version"]) if repair else None
        failed_image = load_image(verify_asset(self.root, failed_version["image"])) if repair else None
        # Immutable source/crop keys avoid repeatedly encoding the same full
        # context for several candidates. Reuse the original native asset when
        # no crop/resize is needed; ICC and hidden RGBA samples stay identical.
        full_rect = [0, 0, *before.size]
        asset_cache = {(baseline["image"]["sha256"], tuple(full_rect), True): treatment["source_preview"]}

        def pair_asset(image, source_asset, rect, view):
            small = view == "whole"
            key = (source_asset["sha256"], tuple(rect), small)
            if key not in asset_cache:
                if list(rect) == full_rect and (not small or image.height <= 720):
                    asset_cache[key] = source_asset
                else:
                    crop = image.crop(_box(rect))
                    asset_cache[key] = image_asset(self.root, _small(crop) if small else crop)
            return copy.deepcopy(asset_cache[key])
        for version in versions:
            after = load_image(verify_asset(self.root, version["image"]))
            mapped = [self._mapped_objective(item, treatment, version) for item in treatment["objectives"]]
            protections = []
            for objective in mapped:
                for item in objective["protect"]:
                    _, metrics = _difference(before.crop(_box(item["rect"])), after.crop(_box(item["rect"])))
                    protections.append({"objective_id": objective["id"], "region_id": item["id"], "rect": item["rect"],
                                        "rgba_exact": metrics["changed_pixels"] == 0, **metrics})
            report = Quality(self.project)._make_report(version, baseline, [item["rect"] for item in mapped])
            record["candidates"].append({"version_id": version["id"], "label": version["note"], "sha256": version["image"]["sha256"],
                "mapped_objectives": mapped, "protection_checks": protections, "quality_report_id": report["id"]})

            def add(view, rect, objective_id=None, comparison="baseline", source=None, issue_id=None):
                source_asset = failed_version["image"] if source is not None else baseline["image"]
                pair = [pair_asset(source if source is not None else before, source_asset, rect, view),
                        pair_asset(after, version["image"], rect, view)]
                record["evidence"].append({"id": identifier("treatment-evidence"), "version_id": version["id"],
                    "objective_id": objective_id, "view": view, "comparison": comparison, "rect": list(rect),
                    "native_size": list(rect[2:]), "display_size": [pair[0]["width"], pair[0]["height"]],
                    "before": pair[0], "after": pair[1], **({"issue_id": issue_id} if issue_id else {})})

            add("whole", [0, 0, *before.size])
            for objective in mapped:
                add("native", objective["rect"], objective["id"])
                add("context", objective["context_rect"], objective["id"])
            if repair:
                add("whole", [0, 0, *before.size], comparison="repair", source=failed_image)
                objective = next(item for item in mapped if item["id"] == repair["objective_id"])
                add("native", objective["rect"], objective["id"], "repair", failed_image)
                add("context", objective["context_rect"], objective["id"], "repair", failed_image)
                # A newly introduced defect may be in linked context rather
                # than the original target, e.g. a cloth mark below a face.
                # It gets its own unscaled crop in both required comparisons.
                from .inspection import _mapped_from_version
                issue_rect = _mapped_from_version(self.project, version, repair["failed_version"], repair["issue_rect"], before.size)
                issue_context = _context(issue_rect, before.size)
                for comparison_kind, source_image in (("baseline", None), ("repair", failed_image)):
                    add("issue_native", issue_rect, objective["id"], comparison_kind, source_image, repair["issue_id"])
                    add("issue_context", issue_context, objective["id"], comparison_kind, source_image, repair["issue_id"])
        record = self._record("treatment_comparisons", record)
        for version in versions:
            Quality(self.project)._invalidate(version, "This candidate needs fresh objective-benefit and connected-detail observations.")
        self.project._event("treatment_comparison_prepared", comparison_id=record["id"], treatment_id=treatment["id"], version_ids=record["version_ids"])
        return record

    def treatment_compare(self, treatment_id, expected_version, version_ids):
        if not isinstance(version_ids, list) or not 2 <= len(version_ids) <= 4 or any(not isinstance(item, str) for item in version_ids) or len(set(version_ids)) != len(version_ids):
            raise WorkflowError("invalid_argument", "Compare 2 to 4 distinct existing staged versions; the source is the separate baseline.")
        with project_lock(self.root):
            self._load(expected_version)
            treatment = self._treatment(treatment_id)
            self._confirmation(treatment, required=True)
            versions = [self.project._version(key) for key in version_ids]
            for version in versions:
                reason = self._eligible(treatment, version)
                if reason:
                    raise WorkflowError("ineligible_treatment_candidate", "Candidate cannot be compared: " + reason)
            comparison = self._make_comparison(treatment, versions)
            self.project._save()
            return {"comparison": self._public_comparison(comparison)}

    def _failure_issue(self, comparison, version, objective, notes, issue_rect=None):
        issue_rect = list(issue_rect or objective["rect"])
        existing = next((item for item in self.project.data["quality_issues"]
            if item.get("treatment_id") == comparison["treatment_id"] and item["version_id"] == version["id"]
            and item.get("treatment_objective") == objective["id"] and item["rect"] == issue_rect), None)
        if existing is not None:
            existing.update({"updated_at": now(), "notes": notes})
            if existing["state"] != "open":
                existing.update({"state": "open", "updated_at": now(), "notes": notes})
                existing.pop("repaired_version", None)
                existing.pop("resolution_report_id", None)
                for descendant in self.project.data["versions"]:
                    for risk in descendant["risks"]:
                        if risk["id"] == existing["id"]:
                            risk["state"] = "pending"
                            Quality(self.project)._invalidate(descendant, "A treatment objective was observed as failing again.")
            return existing
        image = load_image(verify_asset(self.root, version["image"]))
        issue = {"id": identifier("issue"), "version_id": version["id"], "version_sha256": version["image"]["sha256"],
            "rect": issue_rect, "label": objective["label"], "notes": notes, "state": "open", "created_at": now(),
            "evidence_report_id": next(item["quality_report_id"] for item in comparison["candidates"] if item["version_id"] == version["id"]),
            "evidence": image_asset(self.root, image.crop(_box(issue_rect))), "repair_jobs": [],
            "treatment_id": comparison["treatment_id"], "treatment_comparison": comparison["id"],
            "treatment_objective": objective["id"], "treatment_context": copy.deepcopy(objective)}
        self.project.data["quality_issues"].append(issue)
        version["risks"].append({"id": issue["id"], "label": issue["label"], "state": "pending", "at": now()})
        self.project._event("quality_issue_opened", issue_id=issue["id"], version_id=version["id"])
        return issue

    def treatment_record(self, comparison_id, expected_version, observations, reviewer, observed_assets):
        reviewer = _words(reviewer, "reviewer", 120)
        if not isinstance(observations, list) or not 1 <= len(observations) <= 16:
            raise WorkflowError("invalid_argument", "Record 1 to 16 explicit candidate/objective observations.")
        if not isinstance(observed_assets, list) or len(observed_assets) > 128 or any(not isinstance(item, str) for item in observed_assets):
            raise WorkflowError("invalid_argument", "List the bounded evidence ids actually viewed in this comparison.")
        with project_lock(self.root):
            self._load(expected_version)
            comparison = self._comparison(comparison_id)
            evidence = {item["id"]: item for item in comparison["evidence"]}
            if set(observed_assets) - set(evidence):
                raise WorkflowError("stale_evidence", "Viewed assets belong to this exact treatment comparison only.")
            objectives = {item["id"]: item for item in comparison["objectives"]}
            candidates = {item["version_id"]: item for item in comparison["candidates"]}
            normalized, seen, pair_states = [], set(), {}
            for item in observations:
                if not isinstance(item, dict) or set(item) - {"version_id", "objective_id", "benefit", "details", "benefit_note", "details_note", "evidence_ids", "issue_rect"}:
                    raise WorkflowError("invalid_argument", "Unknown treatment observation field.")
                key = (item.get("version_id"), item.get("objective_id"))
                if key[0] not in candidates or key[1] not in objectives or item.get("benefit") not in BENEFITS or item.get("details") not in DETAILS:
                    raise WorkflowError("invalid_argument", "Observe unique eligible candidate/objective pairs and supported states.")
                failed = item["benefit"] in {"unchanged", "worse"} or item["details"] == "failed"
                objective = next(entry for entry in candidates[key[0]]["mapped_objectives"] if entry["id"] == key[1])
                issue_rect = item.get("issue_rect")
                if issue_rect is not None:
                    if not failed:
                        raise WorkflowError("invalid_argument", "An explicit issue rectangle is allowed only for an observed failure.")
                    issue_rect = _rect(issue_rect, tuple(comparison["native_size"]))
                    if not _contains(objective["context_rect"], issue_rect):
                        raise WorkflowError("treatment_issue_scope", "Locate the defect inside this candidate's confirmed mapped context.")
                position_key = (*key, tuple(issue_rect or objective["rect"]))
                if position_key in seen or (key in pair_states and (not failed or not pair_states[key])):
                    raise WorkflowError("invalid_argument", "Only distinct failed positions may share a candidate/objective in one observation batch.")
                seen.add(position_key)
                pair_states[key] = failed
                entry = {"version_id": key[0], "objective_id": key[1], "benefit": item["benefit"], "details": item["details"]}
                if issue_rect is not None:
                    entry["issue_rect"] = issue_rect
                for field, state in (("benefit_note", item["benefit"]), ("details_note", item["details"])):
                    note = item.get(field, "")
                    if not isinstance(note, str) or len(note) > 2000:
                        raise WorkflowError("invalid_argument", "Observation notes must be short text.")
                    note = portable_text(note.strip())
                    if state != "uninspected" and (len(note) < 8 or note.casefold() in {"looks good", "all passed", "everything ok"}):
                        raise WorkflowError("treatment_observation_required", "Describe the actual benefit and connected details separately; a checkbox is insufficient.")
                    entry[field] = note
                ids = item.get("evidence_ids", [])
                if not isinstance(ids, list) or any(not isinstance(key, str) for key in ids) or set(ids) - set(observed_assets):
                    raise WorkflowError("treatment_evidence_required", "Observation evidence must be viewed assets from this comparison.")
                entry["evidence_ids"] = list(dict.fromkeys(ids))
                comparisons = ["baseline"]
                if comparison.get("repair") and comparison["repair"]["objective_id"] == key[1]:
                    comparisons.append("repair")
                if item["benefit"] != "uninspected" or item["details"] != "uninspected":
                    for kind in comparisons:
                        usable = [evidence[eid] for eid in ids if evidence[eid]["version_id"] == key[0]
                            and evidence[eid]["comparison"] == kind
                            and (evidence[eid]["objective_id"] == key[1] or evidence[eid]["view"] == "whole")]
                        required_views = {"whole", "native", "context"}
                        if comparison.get("repair") and comparison["repair"]["objective_id"] == key[1]:
                            required_views.update({"issue_native", "issue_context"})
                        if required_views - {asset["view"] for asset in usable}:
                            raise WorkflowError("treatment_evidence_required", "Inspect this candidate's whole image, native responsibility and complete context against every required baseline.")
                if item["details"] == "passed" and any(not check["rgba_exact"] for check in candidates[key[0]]["protection_checks"] if check["objective_id"] == key[1]):
                    raise WorkflowError("treatment_protection_failed", "A declared hard protection changed; detail observations cannot certify it as passed.")
                candidate_report = self.project._find("quality_reports", candidates[key[0]]["quality_report_id"])
                if item["benefit"] == "improved" and candidate_report["metrics"]["changed_pixels"] == 0:
                    raise WorkflowError("treatment_benefit_not_visible", "This candidate has exactly unchanged RGBA pixels against the baseline; record it as unchanged rather than an improvement.")
                normalized.append(entry)
            # Validate any repair closure before changing an issue or review.
            resolutions = []
            repair = comparison.get("repair")
            if repair:
                for entry in normalized:
                    if (entry["objective_id"] != repair["objective_id"] or entry["benefit"] != "improved" or entry["details"] != "passed"):
                        continue
                    issue = self.project._find("quality_issues", repair["issue_id"])
                    repaired = self.project._version(entry["version_id"])
                    if issue["version_id"] not in {item["id"] for item in _lineage(self.project, repaired)} or repaired["id"] == issue["version_id"]:
                        raise WorkflowError("stale_evidence", "Only an actual descendant can resolve this treatment failure.")
                    failed = self.project._version(issue["version_id"])
                    before = load_image(verify_asset(self.root, failed["image"])).crop(_box(issue["rect"]))
                    after = load_image(verify_asset(self.root, repaired["image"])).crop(_box(issue["rect"]))
                    if _difference(before, after)[1]["changed_pixels"] == 0:
                        raise WorkflowError("repair_evidence_required", "The repair needs actual changes in the failed responsibility region as well as explicit viewed observations.")
                    resolutions.append((entry, issue, failed, repaired))
            issue_ids = []
            for entry in normalized:
                if entry["benefit"] in {"unchanged", "worse"} or entry["details"] == "failed":
                    candidate = candidates[entry["version_id"]]
                    objective = next(item for item in candidate["mapped_objectives"] if item["id"] == entry["objective_id"])
                    issue = self._failure_issue(comparison, self.project._version(entry["version_id"]), objective,
                        "Benefit: " + entry["benefit_note"] + "\nDetails: " + entry["details_note"], entry.get("issue_rect"))
                    issue_ids.append(issue["id"])
            resolved_ids = []
            for entry, issue, failed, repaired in resolutions:
                report = Quality(self.project)._make_report(repaired, failed, [issue["rect"]])
                notes = "Benefit: " + entry["benefit_note"] + "\nDetails: " + entry["details_note"]
                issue.update({"state": "resolved", "repaired_version": repaired["id"], "resolution_report_id": report["id"], "updated_at": now(), "notes": notes})
                old_risk = next(item for item in failed["risks"] if item["id"] == issue["id"])
                old_risk.update({"state": "pending", "notes": notes, "at": now()})
                new_risk = next((item for item in repaired["risks"] if item["id"] == issue["id"]), None)
                if new_risk is None:
                    new_risk = {"id": issue["id"], "label": issue["label"]}
                    repaired["risks"].append(new_risk)
                new_risk.update({"state": "passed", "notes": notes, "at": now(), "resolution_report_id": report["id"]})
                Quality(self.project)._invalidate(failed, "A descendant repair cannot retroactively validate these failed pixels.")
                resolved_ids.append(issue["id"])
                self.project._event("quality_issue_updated", issue_id=issue["id"], state="resolved")
            review = self._record("treatment_reviews", {"id": identifier("treatment-review"), "created_at": now(),
                "comparison_id": comparison_id, "treatment_id": comparison["treatment_id"], "reviewer": reviewer,
                "observed_assets": list(dict.fromkeys(observed_assets)), "observations": normalized,
                "issue_ids": issue_ids, "resolved_issue_ids": resolved_ids})
            for version_id in {item["version_id"] for item in normalized}:
                Quality(self.project)._invalidate(self.project._version(version_id), "Objective observations changed; complete this version's other visual and user checks separately.")
            self.project._event("treatment_observations_recorded", comparison_id=comparison_id, review_id=review["id"])
            self.project._save()
            return {"comparison": self._public_comparison(comparison), "review": copy.deepcopy(review),
                    "issue_ids": issue_ids, "resolved_issue_ids": resolved_ids, "user_acceptance": "pending", "training_authorized": False}

    def treatment_repair(self, comparison_id, version_id, objective_id, expected_version, padding=None, target_size=None, issue_id=None):
        with project_lock(self.root):
            return self._treatment_repair_locked(comparison_id, version_id, objective_id, expected_version, padding, target_size, issue_id)

    def _treatment_repair_locked(self, comparison_id, version_id, objective_id, expected_version, padding=None, target_size=None, issue_id=None, save=True):
        self._load(expected_version)
        comparison = self._comparison(comparison_id)
        if expected_version != version_id:
            raise WorkflowError("issue_version_not_current", "Explicitly adopt the exact failed candidate before preparing its repair; this operation never adopts it.")
        observation = next((item for item in _assessment(self.project, comparison)["observations"]
            if item["version_id"] == version_id and item["objective_id"] == objective_id), None)
        if observation is None or observation["status"] != "failed":
            raise WorkflowError("treatment_failure_required", "Record an actual failed objective before preparing a localized repair.")
        issues = [item for item in self.project.data["quality_issues"] if item["version_id"] == version_id
            and item.get("treatment_id") == comparison["treatment_id"] and item.get("treatment_objective") == objective_id and item["state"] == "open"]
        if not issues:
            raise WorkflowError("issue_not_open", "The objective has no open failure to repair.")
        if issue_id is not None:
            issue = next((item for item in issues if item["id"] == issue_id), None)
            if issue is None:
                raise WorkflowError("treatment_issue_scope", "Select an open issue belonging to this exact failed candidate and objective.")
        elif len(issues) == 1:
            issue = issues[0]
        else:
            raise WorkflowError("treatment_issue_required", "Several failed positions belong to this objective; select the exact issue_id to repair.")
        candidate = next(item for item in comparison["candidates"] if item["version_id"] == version_id)
        objective = next(item for item in candidate["mapped_objectives"] if item["id"] == objective_id)
        treatment = self._treatment(comparison["treatment_id"])
        version = self.project._version(version_id)
        if version["image"]["sha256"] != issue["version_sha256"]:
            raise WorkflowError("stale_evidence", "The failed pixels no longer match this repair.")
        image = load_image(verify_asset(self.root, version["image"]))
        x, y, width, height = issue["rect"]
        cx, cy, cw, ch = objective["context_rect"]
        minimum = [x - cx, y - cy, cx + cw - (x + width), cy + ch - (y + height)]
        if padding is not None and (not isinstance(padding, list) or len(padding) != 4 or any(isinstance(item, bool) or not isinstance(item, int) or not 0 <= item <= 4096 for item in padding)):
            raise WorkflowError("invalid_argument", "Repair padding must be four integers from 0 to 4096.")
        actual_padding = [max(required, requested) for required, requested in zip(minimum, padding or [0] * 4)]
        if any(item > 4096 for item in actual_padding):
            raise WorkflowError("treatment_context_required", "This linked context exceeds patch padding limits; use a deliberately confirmed larger responsibility task.")
        marks = [{"mode": "protect", "shape": "rect", "rect": region["rect"]}
                 for item in treatment["objectives"] for region in item["protect"]]
        target = Image.new("L", image.size, 0)
        ImageDraw.Draw(target).rectangle((x, y, x + width - 1, y + height - 1), fill=255)
        target, protection = _paint(image.size, target, [], marks)
        if target.getbbox() is None:
            raise WorkflowError("empty_mask", "The repair responsibility has no pixels outside hard protection.")
        job = self.project._prepare_patch_locked(issue["rect"], actual_padding, target_size, issue_id=issue["id"])
        issue["repair_jobs"].append(job["id"])
        mask = self._record("quality_masks", {"id": identifier("mask"), "job_id": job["id"],
            "base_version": version_id, "base_sha256": version["image"]["sha256"], "created_at": now(),
            "width": image.width, "height": image.height, "base_mask": "default", "strokes": [], "regions": marks,
            "mask": image_asset(self.root, target), "protection": image_asset(self.root, protection),
            "overlay": image_asset(self.root, _overlay(image, target, protection)),
            "protection_wins": True, "editable_bbox": list(target.getbbox())})
        preview = image_asset(self.root, _small(_overlay(image, target, protection)))
        record = self._record("treatment_repairs", {"id": identifier("treatment-repair"), "created_at": now(),
            "comparison_id": comparison_id, "treatment_id": comparison["treatment_id"], "version_id": version_id,
            "source_sha256": version["image"]["sha256"], "objective_id": objective_id, "issue_id": issue["id"],
            "job_id": job["id"], "mask_id": mask["id"], "objective": copy.deepcopy(objective),
            "padding": actual_padding, "protect": copy.deepcopy(marks), "plan_preview": preview})
        self.project._event("quality_repair_prepared", issue_id=issue["id"], job_id=job["id"])
        self.project._event("treatment_repair_prepared", repair_id=record["id"], issue_id=issue["id"], job_id=job["id"])
        if save:
            self.project._save()
        return {"repair": copy.deepcopy(record), "job": self.project._public_job(job),
                "mask": Quality(self.project)._mask_public(mask), "plan_preview_path": str(verify_asset(self.root, preview)),
                "comparison_id": comparison_id, "version_id": version_id, "objective_id": objective_id}

    def treatment_recheck(self, comparison_id, version_id, objective_id, expected_version, issue_id=None):
        with project_lock(self.root):
            self._load(expected_version)
            previous = self._comparison(comparison_id)
            treatment = self._treatment(previous["treatment_id"])
            version = self.project._version(version_id)
            reason = self._eligible(treatment, version)
            if reason:
                raise WorkflowError("ineligible_treatment_candidate", "Repair candidate cannot be rechecked: " + reason)
            ancestors = _lineage(self.project, version)
            lineage = {item["id"]: index for index, item in enumerate(ancestors)}
            repairs = []
            for item in self.project.data["treatment_repairs"]:
                if (item["comparison_id"] == comparison_id and item["objective_id"] == objective_id
                        and item["version_id"] in lineage and item["version_id"] != version_id
                        and (issue_id is None or item["issue_id"] == issue_id)):
                    self.project._verify_record("treatment_repairs", item)
                    repairs.append(item)
            if not repairs:
                raise WorkflowError("treatment_repair_required", "Recheck an actual descendant of a localized repair prepared from this failure.")
            if issue_id is None and len({item["issue_id"] for item in repairs}) > 1:
                raise WorkflowError("treatment_issue_required", "Several prepared failure positions are in this lineage; select the exact issue_id to recheck.")
            # A cancelled/reprepared issue can have several repair jobs against
            # the same source. Timestamp order does not identify the operation
            # that produced these pixels. Bind the first actual output after
            # each prepared source to its job / native mask / strategy instead.
            matched, manual = [], []
            for item in repairs:
                output = ancestors[lineage[item["version_id"]] - 1]
                parameters = output.get("parameters", {})
                job_ids, repair_ids = set(), set()
                if output.get("job_id"):
                    job = self.project._find("jobs", output["job_id"])
                    self.project._verify_record("jobs", job)
                    job_ids.add(job["id"])
                if output.get("candidate_id"):
                    candidate = self.project._find("candidates", output["candidate_id"])
                    self.project._verify_record("candidates", candidate)
                    job_ids.add(candidate["job_id"])
                if parameters.get("mask_id"):
                    mask = self.project._find("quality_masks", parameters["mask_id"])
                    self.project._verify_record("quality_masks", mask)
                    job_ids.add(mask["job_id"])
                if parameters.get("repair_strategy_id"):
                    strategy = self.project._find("repair_strategies", parameters["repair_strategy_id"])
                    self.project._verify_record("repair_strategies", strategy)
                    job_ids.add(strategy["job_id"])
                    repair_ids.add(strategy["repair_id"])
                if len(job_ids) > 1 or len(repair_ids) > 1:
                    raise WorkflowError("integrity_error", "The repair output's job, candidate, mask and strategy disagree.")
                if job_ids or repair_ids:
                    if (not job_ids or job_ids == {item["job_id"]}) and (not repair_ids or repair_ids == {item["id"]}):
                        matched.append(item)
                elif not any(strategy["repair_id"] == item["id"] for strategy in self.project.data.get("repair_strategies", [])):
                    # Older manual checkpoints have no operation provenance;
                    # retain that workflow only when its repair is unambiguous.
                    manual.append(item)
            available = matched or manual
            if not available:
                raise WorkflowError("treatment_repair_required", "The actual output job does not belong to this prepared repair.")
            nearest = min(lineage[item["version_id"]] for item in available)
            available = [item for item in available if lineage[item["version_id"]] == nearest]
            if len(available) != 1:
                raise WorkflowError("treatment_repair_ambiguous", "Several repairs share this source; recheck an output bound to its actual repair job.")
            chosen = available[0]
            for strategy in self.project.data.get("repair_strategies", []):
                if strategy["repair_id"] != chosen["id"]:
                    continue
                self.project._verify_record("repair_strategies", strategy)
                for cancellation in self.project.data.get("repair_strategy_cancellations", []):
                    if cancellation["strategy_id"] == strategy["id"]:
                        self.project._verify_record("repair_strategy_cancellations", cancellation)
                        raise WorkflowError("repair_round_cancelled", "The actual output belongs to an abandoned repair round.")
            issue = self.project._find("quality_issues", chosen["issue_id"])
            failed = self.project._version(chosen["version_id"])
            if chosen["source_sha256"] != failed["image"]["sha256"] or issue["version_id"] != failed["id"]:
                raise WorkflowError("stale_evidence", "The selected repair belongs to another failed version.")
            if issue["state"] not in {"open", "resolved"}:
                raise WorkflowError("treatment_failure_required", "A dismissed objective needs an explicitly reopened issue before repair rechecking.")
            repair = {"comparison_id": comparison_id, "repair_id": chosen["id"], "objective_id": objective_id,
                      "failed_version": failed["id"], "failed_sha256": failed["image"]["sha256"], "issue_id": issue["id"],
                      "issue_rect": list(issue["rect"])}
            comparison = self._make_comparison(treatment, [version], repair)
            self.project._save()
            return {"comparison": self._public_comparison(comparison)}

    def treatment_state(self, expected_version=None, treatment_id=None, comparison_id=None, version_id=None):
        with project_lock(self.root):
            self._load(expected_version)
            current = self.project._version()
            lineage = {item["id"] for item in _lineage(self.project, current)}
            treatments = [self._treatment(item["id"]) for item in self.project.data["treatments"]]
            selected = self._treatment(treatment_id) if treatment_id else next((item for item in reversed(treatments) if item["source_version"] in lineage), None)
            comparisons = [self._comparison(item["id"]) for item in self.project.data["treatment_comparisons"]]
            comparison = self._comparison(comparison_id) if comparison_id else next((item for item in reversed(comparisons) if selected and item["treatment_id"] == selected["id"]), None)
            if comparison is not None:
                if selected is not None and comparison["treatment_id"] != selected["id"]:
                    raise WorkflowError("stale_evidence", "Select a comparison belonging to the selected treatment.")
                selected = self._treatment(comparison["treatment_id"])
                version_id = version_id or (current["id"] if current["id"] in comparison["version_ids"] else comparison["version_ids"][0])
                if version_id not in comparison["version_ids"]:
                    raise WorkflowError("stale_evidence", "Select a candidate actually present in this comparison.")
            elif version_id is not None:
                self.project._version(version_id)
            repairs = []
            for item in self.project.data["treatment_repairs"]:
                self.project._verify_record("treatment_repairs", item)
                repairs.append({key: copy.deepcopy(item[key]) for key in ("id", "comparison_id", "treatment_id", "version_id", "objective_id", "issue_id", "job_id", "mask_id")})
            eligible = []
            if selected is not None:
                for version in self.project.data["versions"]:
                    reason = self._eligible(selected, version)
                    eligible.append({"id": version["id"], "note": version["note"], "eligible": reason is None,
                                     "reason": reason, "width": version["image"]["width"], "height": version["image"]["height"]})
            return {"treatments": [{"id": item["id"], "source_version": item["source_version"], "style": item["style"],
                "confirmed": bool(self._confirmation(item)), "label": " / ".join(entry["label"] for entry in item["objectives"])} for item in treatments],
                "comparisons": [{"id": item["id"], "treatment_id": item["treatment_id"], "version_ids": item["version_ids"],
                    "repair": bool(item.get("repair")), **{key: value for key, value in _assessment(self.project, item).items() if key != "observations"}}
                    for item in comparisons],
                "repairs": repairs, "selected_treatment": self._public_treatment(selected) if selected else None,
                "selected_comparison": self._public_comparison(comparison, version_id) if comparison else None,
                "selected_version_id": version_id, "active_treatment_id": selected["id"] if selected else None,
                "eligible_versions": eligible, "current_version": current["id"]}


def treatment_blockers(project, version):
    """Exact candidate observations only; failed siblings do not block a winner."""
    if not project.data.get("treatment_confirmations"):
        return []
    workflow = Treatment(project)
    for key in COLLECTIONS:
        project.data.setdefault(key, [])
    lineage = {item["id"] for item in _lineage(project, version)}
    active = None
    for confirmation in reversed(project.data["treatment_confirmations"]):
        project._verify_record("treatment_confirmations", confirmation)
        treatment = workflow._treatment(confirmation["treatment_id"])
        workflow._confirmation(treatment, required=True)
        if treatment["source_version"] in lineage and treatment["source_version"] != version["id"]:
            active = treatment
            break
    if active is None:
        return []
    comparisons = [item for item in project.data["treatment_comparisons"]
                   if item["treatment_id"] == active["id"] and version["id"] in item["version_ids"]]
    if not comparisons:
        return [{"code": "treatment_review_required", "treatment_id": active["id"], "message": "Compare and inspect this exact candidate against the confirmed source goals."}]
    comparison = workflow._comparison(comparisons[-1]["id"])
    observations = [item for item in _assessment(project, comparison)["observations"] if item["version_id"] == version["id"]]
    if len(observations) != len(active["objectives"]) or any(item["status"] != "passed" for item in observations):
        return [{"code": "treatment_review_required", "treatment_id": active["id"], "comparison_id": comparison["id"], "observations": observations}]
    return []
