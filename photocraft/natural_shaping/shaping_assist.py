"""Source-based beauty proposals that become editable, protected linked recipes.

The visual operator supplies observations and coordinates. This module draws
the plan and validates relationships; it does not detect bodies or choose a
target proportion, call a model, modify the photograph or approve a result.
"""

import copy
import inspect
import json
import math

from PIL import Image, ImageDraw, ImageFont

from .errors import WorkflowError
from .aesthetic_context import aesthetic_profile
from .images import image_asset, load_image
from .linked_geometry import _compile_groups, _validate_protection
from .quality import Quality, _overlay, _paint
from .storage import digest, identifier, now, project_lock, verify_asset, write_new
from .treatment import (Treatment, _objectives, _plan_content, _region, _small,
                        _union, _words)


OPERATIONS = {"shaping_assist_prepare", "shaping_assist_import", "shaping_assist_confirm", "shaping_assist_state"}
COLLECTIONS = ("shaping_requests", "shaping_suggestions", "shaping_confirmations")
COMPOSITION_FIELDS = ("subject_space", "action_path", "frame_elements")


def _json(value):
    return (json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")


def dispatch(request):
    from .project import Project
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS or not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply a shaping-assist operation and project directory.")
    method = getattr(ShapingAssist(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)


def _notes(value, label):
    if not isinstance(value, list) or not 1 <= len(value) <= 12:
        raise WorkflowError("invalid_argument", label + " requires one to twelve concrete notes.")
    return [_words(item, label, 1000) for item in value]


def _proposals(values, size, source_version=None, source_sha256=None):
    if not isinstance(values, list) or not 1 <= len(values) <= 3:
        raise WorkflowError("invalid_argument", "Supply one to three source-observed beauty proposals.")
    clean, seen = [], set()
    for raw in values:
        fields = {"id", "label", "observation", "goal", "acceptance", "group", "protect"}
        if not isinstance(raw, dict) or set(raw) != fields:
            raise WorkflowError("invalid_argument", "Each proposal requires id, label, observation, goal, acceptance, group and protect.")
        group = _compile_groups([raw["group"]], size, source_version=source_version,
                                source_sha256=source_sha256)["linked_groups"][0]
        if group["id"] != raw["id"] or raw["id"] in seen:
            raise WorkflowError("invalid_argument", "Proposal and group ids must agree and be unique.")
        seen.add(raw["id"])
        protection = raw["protect"]
        if not isinstance(protection, list) or len(protection) > 3:
            raise WorkflowError("invalid_argument", "A proposal permits up to three explicit hard-protection rectangles.")
        protection = [_region(item, size, "proposal protection") for item in protection]
        clean.append({"id": group["id"], "label": _words(raw["label"], "proposal label", 200),
                      "observation": _words(raw["observation"], "source observation"),
                      "goal": _words(raw["goal"], "proposal goal"),
                      "acceptance": _words(raw["acceptance"], "visible acceptance"),
                      "group": group, "protect": protection})
    # Individual groups being safe does not imply the combined field is safe.
    operation = _compile_groups([item["group"] for item in clean], size,
                                source_version=source_version, source_sha256=source_sha256)
    allowed, protection = _recipe_mask(clean, size)
    _validate_protection(size, operation, allowed)
    return clean, allowed, protection


def _mask_regions(proposals):
    return ([{"mode": "target", "shape": "rect", "rect": region["rect"]}
             for item in proposals for region in item["group"]["control_regions"]]
            + [{"mode": "protect", "shape": "rect", "rect": region["rect"]}
               for item in proposals for region in item["protect"]])


def _recipe_mask(proposals, size):
    return _paint(size, Image.new("L", size, 0), [], _mask_regions(proposals))


def _annotation(base, proposals, protection):
    image = base.copy()
    draw = ImageDraw.Draw(image)
    width = max(2, round(base.width / 500))
    font = ImageFont.load_default(size=max(14, round(base.height / 85)))
    for index, item in enumerate(proposals):
        group = item["group"]
        for region in group["control_regions"]:
            x, y, w, h = region["rect"]
            draw.rectangle((x, y, x + w - 1, y + h - 1), outline=(70, 220, 150, 255), width=width)
        for region in item["protect"]:
            x, y, w, h = region["rect"]
            draw.rectangle((x, y, x + w - 1, y + h - 1), outline=(255, 170, 45, 255), width=width)
        for control in group["drags"]:
            a = tuple(control["source"])
            b = tuple(a[axis] + group["strength"] * (control["target"][axis] - a[axis]) for axis in range(2))
            draw.line([a, b], fill=(85, 190, 255, 255), width=width + 1)
            angle = math.atan2(b[1] - a[1], b[0] - a[0])
            tip = max(7, width * 3)
            draw.line([(b[0] - tip * math.cos(angle - .6), b[1] - tip * math.sin(angle - .6)), b,
                       (b[0] - tip * math.cos(angle + .6), b[1] - tip * math.sin(angle + .6))],
                      fill=(85, 190, 255, 255), width=width)
            tx, ty = a[0] + width + 2, a[1] + width + 2
            box = draw.textbbox((tx, ty), str(index + 1), font=font)
            draw.rectangle((box[0]-3, box[1]-2, box[2]+3, box[3]+2), fill=(20, 35, 50, 230))
            draw.text((tx, ty), str(index + 1), font=font, fill=(255, 255, 255, 255))
        for anchor in group["stable_anchors"]:
            x, y = anchor["point"]
            radius = width * 2
            draw.ellipse((x - radius, y - radius, x + radius, y + radius), outline=(255, 190, 40, 255), width=width)
    # Watermark labels make source drawings distinguishable from retouched outputs.
    title = "PLAN / NOT RETOUCHED"
    title_box = draw.textbbox((5, 5), title, font=font)
    draw.rectangle((0, 0, min(base.width, title_box[2]+10), title_box[3]+10), fill=(15, 25, 35, 255))
    draw.text((5, 5), title, font=font, fill=(255, 255, 255, 255))
    return image


class ShapingAssist:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def _load(self, expected_version):
        Treatment(self.project)._load(expected_version)
        for collection in COLLECTIONS:
            self.project.data.setdefault(collection, [])

    def _record(self, collection, record):
        record = json.loads(_json(record))
        write_new(self.root / collection / (record["id"] + ".json"), _json(record))
        self.project.data[collection].append(record)
        return record

    def _bound(self, collection, record_id, expected_version):
        record = self.project._find(collection, record_id)
        self.project._verify_record(collection, record)
        if record["source_version"] != expected_version or record["source_sha256"] != self.project._version()["image"]["sha256"]:
            raise WorkflowError("stale_shaping", "The proposal belongs to another source version or pixel hash.")
        for name in ("annotation", "source_preview", "mask", "protection", "overlay"):
            if name in record:
                verify_asset(self.root, record[name])
        return record

    def _public(self, record):
        result = copy.deepcopy(record)
        for name in ("annotation", "source_preview", "mask", "protection", "overlay"):
            if name in record:
                result[name + "_path"] = str(verify_asset(self.root, record[name]))
        result["source_path"] = str(verify_asset(self.root, self.project._version(record["source_version"])["image"]))
        return result

    def shaping_assist_prepare(self, expected_version, style="natural"):
        if style not in ("natural", "highp"):
            raise WorkflowError("invalid_argument", "Choose natural or highp explicitly.")
        with project_lock(self.root):
            self._load(expected_version)
            source = self.project._version()
            base = load_image(verify_asset(self.root, source["image"]))
            record = self._record("shaping_requests", {"id": identifier("shaping-task"), "created_at": now(),
                "source_version": expected_version, "source_sha256": source["image"]["sha256"], "native_size": list(base.size),
                "style": style, "source_preview": image_asset(self.root, _small(base)),
                "composition_fields": list(COMPOSITION_FIELDS),
                "instructions": "Actually inspect the whole source and native details. Explain subject/space, action/viewing path, and frame/key elements separately. Distinguish perspective, pose and lighting from geometry. Supply editable full relationship groups and explicit unchanged items; keep coordinated areas unchanged. Never infer hidden anatomy or use fixed face/body ratios. This is a source-based plan, not retouching or edit authorization.",
                "automatic_body_detection": False, "embedded_visual_model": False, "pixels_modified": False})
            self.project._event("shaping_task_prepared", request_id=record["id"])
            self.project._save()
            return {"task": self._public(record)}

    def shaping_assist_import(self, expected_version, request_id, source_sha256, coordinate_size,
                              composition, proposals, preserve_notes, provider="external_visual_review"):
        if provider not in ("manual", "external_visual_review"):
            raise WorkflowError("invalid_argument", "Use manual or external_visual_review with a prepared source task.")
        with project_lock(self.root):
            self._load(expected_version)
            task = self._bound("shaping_requests", request_id, expected_version)
            base = load_image(verify_asset(self.root, self.project._version()["image"]))
            if (source_sha256 != task["source_sha256"] or coordinate_size != list(base.size)
                    or not isinstance(coordinate_size, list) or any(type(v) is not int for v in coordinate_size)):
                raise WorkflowError("stale_evidence", "Use the task's exact source hash and native integer [width,height].")
            if not isinstance(composition, dict) or set(composition) != set(COMPOSITION_FIELDS):
                raise WorkflowError("composition_required", "Explain subject_space, action_path and frame_elements separately.")
            composition = {key: _words(composition[key], key) for key in COMPOSITION_FIELDS}
            preserve_notes = _notes(preserve_notes, "preserve notes")
            proposals, allowed, protection = _proposals(proposals, base.size, expected_version,
                                                        self.project._version()["image"]["sha256"])
            workflow = Treatment(self.project)
            # Reuse the treatment snapshot format under this lock: importing a
            # new suggestion creates a new unconfirmed objective, never grants
            # its new shaping scope through an older confirmed plan.
            objectives = _objectives([{"id": p["id"], "kind": p["group"]["scope"], "label": p["label"],
                "target": p["goal"], "acceptance": p["acceptance"],
                "rect": _union([r["rect"] for r in p["group"]["control_regions"]]),
                "linked": [{"id": p["id"] + "-context", "kind": p["group"]["scope"], "label": "完整联动上下文", "rect": _union([r["rect"] for r in p["group"]["control_regions"]])}],
                "protect": p["protect"]} for p in proposals], base.size)
            plan = {"id": identifier("plan"), "base_version": expected_version,
                    "summary": " / ".join(p["label"] + ": " + p["goal"] for p in proposals),
                    "risks": [], "state": "draft", "created_at": now()}
            self.project.data["plans"].append(plan)
            annotation = image_asset(self.root, _annotation(base, proposals, protection))
            source_preview = image_asset(self.root, _small(base))
            treatment = {"id": identifier("treatment"), "created_at": now(), "source_version": expected_version,
                "source_sha256": source_sha256, "source_original_sha256": self.project.data["source"]["sha256"],
                "native_size": list(base.size), "plan_id": plan["id"], "plan_sha256": digest(_json(_plan_content(plan))),
                "style": task["style"], "objectives": objectives, "guides": [], "aesthetic_context": aesthetic_profile(style=task["style"]),
                "annotation": annotation, "source_preview": source_preview,
                "legend": {"blue": "proposed movement", "green": "complete linked context", "orange": "hard protection and stable anchors"},
                "automatic_landmarks": False, "automatic_aesthetic_score": False, "user_acceptance": "pending", "training_authorized": False}
            treatment["content_sha256"] = digest(_json(treatment))
            workflow._record("treatments", treatment)
            record = self._record("shaping_suggestions", {"id": identifier("shaping-suggestion"), "created_at": now(),
                "source_version": expected_version, "source_sha256": source_sha256, "native_size": list(base.size),
                "request_id": request_id, "style": task["style"], "provider": provider,
                "composition": composition, "proposals": proposals, "preserve_notes": preserve_notes,
                "treatment_id": treatment["id"], "treatment_sha256": treatment["content_sha256"],
                "source_preview": source_preview, "annotation": annotation,
                "mask": image_asset(self.root, allowed), "protection": image_asset(self.root, protection),
                "overlay": image_asset(self.root, _overlay(base, allowed, protection)),
                "status": "unconfirmed", "pixels_modified": False, "automatic_body_detection": False,
                "automatic_adoption": False, "user_acceptance": "pending", "training_authorized": False})
            self.project._event("shaping_suggestion_imported", suggestion_id=record["id"], treatment_id=treatment["id"])
            self.project._save()
            return {"suggestion": self._public(record)}

    def _current_suggestion(self, suggestion_id, expected_version):
        record = self._bound("shaping_suggestions", suggestion_id, expected_version)
        latest = next((r for r in reversed(self.project.data["shaping_suggestions"]) if r["source_version"] == expected_version), None)
        if not latest or latest["id"] != suggestion_id:
            raise WorkflowError("stale_shaping", "A newer source-based suggestion exists; show and confirm that draft.")
        treatment = Treatment(self.project)._treatment(record["treatment_id"])
        latest_treatment = next((r for r in reversed(self.project.data["treatments"]) if r["source_version"] == expected_version), None)
        if treatment["content_sha256"] != record["treatment_sha256"] or not latest_treatment or latest_treatment["id"] != treatment["id"]:
            raise WorkflowError("stale_treatment", "The current source objectives changed; prepare a fresh suggestion.")
        self._bound("shaping_requests", record["request_id"], expected_version)
        return record, treatment

    def _recipe(self, record, confirmation):
        return {"source_version": record["source_version"], "source_sha256": record["source_sha256"],
                "native_size": record["native_size"], "base_version": record["source_version"],
                "groups": [copy.deepcopy(p["group"]) for p in record["proposals"]],
                "mask_id": confirmation["mask_id"], "suggestion_id": record["id"], "confirmation_id": confirmation["id"],
                "treatment_id": record["treatment_id"], "confirmed": True, "automatic_adoption": False}

    def shaping_assist_confirm(self, expected_version, suggestion_id, reviewed=False):
        if reviewed is not True:
            raise WorkflowError("shaping_review_required", "Show the actual source annotation and review the stated scope before confirming.")
        with project_lock(self.root):
            self._load(expected_version)
            record, treatment = self._current_suggestion(suggestion_id, expected_version)
            old = next((r for r in self.project.data["shaping_confirmations"] if r["suggestion_id"] == suggestion_id), None)
            if old:
                self.project._verify_record("shaping_confirmations", old)
                Treatment(self.project)._confirmation(treatment, required=True)
                mask = self.project._find("quality_masks", old["mask_id"])
                self.project._verify_record("quality_masks", mask)
                verify_asset(self.root, mask["mask"])
                verify_asset(self.root, mask["protection"])
                return {"confirmation": copy.deepcopy(old), "linked_recipe": self._recipe(record, old), "suggestion": self._public(record)}
            workflow = Treatment(self.project)
            confirmed = workflow._confirmation(treatment)
            if confirmed is None:
                plan = self.project._find("plans", treatment["plan_id"])
                plan["state"], plan["confirmed_at"] = "confirmed", now()
                confirmed = workflow._record("treatment_confirmations", {"id": identifier("treatment-confirm"), "created_at": now(),
                    "treatment_id": treatment["id"], "treatment_sha256": treatment["content_sha256"],
                    "source_version": expected_version, "source_sha256": treatment["source_sha256"], "plan_id": plan["id"]})
                self.project._event("treatment_confirmed", treatment_id=treatment["id"], confirmation_id=confirmed["id"])
            # The existing locked job builder and unchanged, already displayed
            # mask assets are committed with the confirmation in one manifest
            # save. No second lock window or partially confirmed recipe exists.
            job = self.project._prepare_patch_locked([0, 0, *record["native_size"]])
            mask_image = Image.open(verify_asset(self.root, record["mask"])).convert("L")
            mask = {"id": identifier("mask"), "job_id": job["id"], "base_version": expected_version,
                    "base_sha256": record["source_sha256"], "created_at": now(),
                    "width": record["native_size"][0], "height": record["native_size"][1], "base_mask": "empty",
                    "strokes": [], "regions": _mask_regions(record["proposals"]),
                    "mask": copy.deepcopy(record["mask"]), "protection": copy.deepcopy(record["protection"]),
                    "overlay": copy.deepcopy(record["overlay"]), "protection_wins": True, "editable_bbox": mask_image.getbbox()}
            Quality(self.project)._record("quality_masks", mask)
            confirmation = self._record("shaping_confirmations", {"id": identifier("shaping-confirm"), "created_at": now(),
                "source_version": expected_version, "source_sha256": record["source_sha256"], "suggestion_id": suggestion_id,
                "treatment_id": record["treatment_id"], "treatment_confirmation_id": confirmed["id"],
                "annotation_sha256": record["annotation"]["sha256"], "job_id": job["id"], "mask_id": mask["id"], "reviewed": True,
                "pixels_modified": False, "user_acceptance": "pending", "training_authorized": False})
            self.project._event("shaping_suggestion_confirmed", suggestion_id=suggestion_id, confirmation_id=confirmation["id"])
            self.project._save()
            return {"confirmation": copy.deepcopy(confirmation), "linked_recipe": self._recipe(record, confirmation), "suggestion": self._public(record)}

    def shaping_assist_state(self, expected_version):
        with project_lock(self.root):
            self._load(expected_version)
            output = {}
            for collection in COLLECTIONS:
                records = [self._bound(collection, r["id"], expected_version) for r in self.project.data[collection] if r["source_version"] == expected_version]
                output[collection] = [self._public(r) if collection != "shaping_confirmations" else copy.deepcopy(r) for r in records]
            if output["shaping_suggestions"]:
                output["suggestion"] = output["shaping_suggestions"][-1]
                suggestion = output["suggestion"]
                confirmation = next((item for item in reversed(output["shaping_confirmations"]) if item["suggestion_id"] == suggestion["id"]), None)
                latest_treatment = next((r for r in reversed(self.project.data["treatments"]) if r["source_version"] == expected_version), None)
                if confirmation and latest_treatment and latest_treatment["id"] == suggestion["treatment_id"]:
                    _, treatment = self._current_suggestion(suggestion["id"], expected_version)
                    Treatment(self.project)._confirmation(treatment, required=True)
                    mask = self.project._find("quality_masks", confirmation["mask_id"])
                    self.project._verify_record("quality_masks", mask)
                    verify_asset(self.root, mask["mask"])
                    verify_asset(self.root, mask["protection"])
                    output["linked_recipe"] = self._recipe(suggestion, confirmation)
            if output["shaping_requests"]:
                output["task"] = output["shaping_requests"][-1]
            return output
