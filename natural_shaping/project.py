"""Independent project, candidate, review and export workflows.

Only project.json is mutable. Every image, source copy, version record and
delivered export is immutable. No method calls a generation model or editor.
"""

import copy
import json
from pathlib import Path
import shutil

from PIL import Image, ImageChops

from .errors import WorkflowError
from .images import (composite_patch, image_asset, load_image, match_profile, normalize_mask,
                     png_bytes, size_pair)
from .storage import (atomic_json, digest, file_digest, identifier, now, project_lock,
                      put_asset, safe_path, verify_asset, write_new)


SCHEMA = 1


def _text(value, label, limit=10000):
    if not isinstance(value, str) or not value.strip() or len(value) > limit:
        raise WorkflowError("invalid_argument", label + " must be a non-empty string up to " + str(limit) + " characters.")
    return value.strip()


def _json_bytes(value):
    return (json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")


class Project:
    def __init__(self, path):
        self.root = Path(path).resolve()
        self.manifest_path = self.root / "project.json"
        self._reload()

    @classmethod
    def create(cls, path, source, name=None):
        root = Path(path).resolve()
        source = Path(source).resolve()
        if root.exists() and (not root.is_dir() or any(item.name != ".natural-shaping.lock" for item in root.iterdir())):
            raise WorkflowError("project_exists", "Choose a new or empty project directory.")
        project_name = _text(name or source.stem, "name", 200)
        original = source.read_bytes() if source.is_file() else None
        image = load_image(source)
        if original != source.read_bytes():
            raise WorkflowError("source_changed", "The source changed during import. Retry after the other editor finishes saving.")
        root.mkdir(parents=True, exist_ok=True)
        with project_lock(root):
            if any(path.name != ".natural-shaping.lock" for path in root.iterdir()):
                raise WorkflowError("project_exists", "Another process already created content in this project directory.")
            # Preserve the original encoding, metadata and all bytes separately.
            original_record = put_asset(root, original, ".source")
            raster = image_asset(root, image)
            version_id = identifier("v")
            timestamp = now()
            version = {"id": version_id, "parent_id": None, "kind": "source", "note": "Imported source",
                       "created_at": timestamp, "image": raster, "risks": [],
                       "reviews": cls._reviews({"source_import_verified": True, "bit_depth": 8})}
            record = {"schema_version": SCHEMA, "project_id": identifier("p"),
                      "name": project_name, "created_at": timestamp,
                      "source": {**original_record, "filename": source.name, "canonical_image": raster,
                                 "exif_orientation_applied": True},
                      "current_version": version_id, "versions": [version], "jobs": [], "candidates": [],
                      "plans": [], "exports": [], "events": []}
            write_new(root / "versions" / (version_id + ".json"), _json_bytes(version))
            atomic_json(root / "project.json", record)
        return cls(root)

    @staticmethod
    def _reviews(checks=None):
        return {"technical": {"state": "passed", "checks": checks or {}, "at": now()},
                "visual": {"state": "pending"}, "user": {"state": "pending"},
                "training": {"state": "not_authorized"}}

    def _reload(self):
        try:
            self.data = json.loads(self.manifest_path.read_text(encoding="utf-8"))
        except (OSError, ValueError) as exc:
            raise WorkflowError("invalid_project", "Could not read project.json: " + str(exc))
        if self.data.get("schema_version") != SCHEMA:
            raise WorkflowError("unsupported_schema", "This project schema is not supported.")
        if not isinstance(self.data.get("versions"), list) or not self.data["versions"]:
            raise WorkflowError("invalid_project", "Project has no immutable versions.")
        self._version(self.data["current_version"])

    def _version(self, version_id=None):
        version_id = version_id or self.data["current_version"]
        for item in self.data["versions"]:
            if item["id"] == version_id:
                return item
        raise WorkflowError("version_not_found", "Unknown version: " + str(version_id))

    def _find(self, collection, item_id):
        for item in self.data[collection]:
            if item["id"] == item_id:
                return item
        raise WorkflowError("not_found", "Unknown " + collection + " identifier: " + str(item_id))

    def _event(self, event_type, **fields):
        self.data["events"].append({"id": identifier("event"), "type": event_type, "at": now(), **fields})

    def _save(self):
        atomic_json(self.manifest_path, self.data)

    def _expect(self, expected_version):
        if not expected_version:
            raise WorkflowError("expected_version_required", "Supply expected_version to protect the current master from stale actions.")
        if expected_version != self.data["current_version"]:
            raise WorkflowError("stale_version", "The current master changed. Refresh the project before applying this action.")

    def _integrity(self, version=None):
        verify_asset(self.root, self.data["source"])
        version = version or self._version()
        verify_asset(self.root, version["image"])
        immutable_path = safe_path(self.root, "versions/" + version["id"] + ".json")
        try:
            original = json.loads(immutable_path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            raise WorkflowError("integrity_error", "The immutable version record is missing or invalid.")
        # Reviews are intentionally mutable and version-scoped; pixels and lineage are not.
        immutable_keys = ("id", "parent_id", "kind", "note", "created_at", "image", "job_id", "candidate_id", "patch_image", "base_image", "plan_id", "effective_mask", "parameters")
        if any(original.get(k) != version.get(k) for k in immutable_keys):
            raise WorkflowError("integrity_error", "Immutable version content or lineage was changed.")
        if version.get("patch_image"):
            verify_asset(self.root, version["patch_image"])
        if version.get("base_image"):
            verify_asset(self.root, version["base_image"])
        if version.get("effective_mask"):
            verify_asset(self.root, version["effective_mask"])

    def _verify_record(self, collection, record):
        path = safe_path(self.root, collection + "/" + record["id"] + ".json")
        try:
            immutable = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            raise WorkflowError("integrity_error", "Immutable " + collection + " record is missing or invalid.")
        if immutable != record:
            raise WorkflowError("integrity_error", "Immutable " + collection + " mapping or provenance was changed.")

    def _public_version(self, version):
        result = copy.deepcopy(version)
        result["image_path"] = str(safe_path(self.root, version["image"]["asset"]))
        result["path"] = result["image_path"]
        result["width"], result["height"] = version["image"]["width"], version["image"]["height"]
        if version.get("base_image"):
            result["base_image_path"] = str(safe_path(self.root, version["base_image"]["asset"]))
        if version.get("patch_image"):
            result["patch_image_path"] = str(safe_path(self.root, version["patch_image"]["asset"]))
        return result

    def _public_job(self, job):
        result = copy.deepcopy(job)
        result["input_path"] = str(safe_path(self.root, job["input_image"]["asset"]))
        result["mask_path"] = str(safe_path(self.root, job["default_mask"]["asset"]))
        return result

    def _public_candidate(self, candidate):
        result = copy.deepcopy(candidate)
        result["image_path"] = str(safe_path(self.root, candidate["image"]["asset"]))
        result["path"] = result["image_path"]
        result["width"], result["height"] = candidate["image"]["width"], candidate["image"]["height"]
        return result

    def status(self):
        with project_lock(self.root):
            self._reload()
            return self._status_locked()

    def _status_locked(self):
        """Validate and return project status while the caller owns the project lock."""
        self._integrity()
        collections = ("treatments", "treatment_confirmations")
        present = [name in self.data for name in collections]
        authority_complete = present[0] == present[1]
        unindexed = {}
        normalized = {}
        for name in collections:
            values = self.data.get(name, [])
            if not isinstance(values, list) or any(not isinstance(v, dict) or not isinstance(v.get("id"), str) or not v["id"] for v in values):
                raise WorkflowError("integrity_error", "Treatment status index is invalid.")
            ids = [v["id"] for v in values]
            if len(ids) != len(set(ids)):
                raise WorkflowError("integrity_error", "Treatment status index contains duplicate identifiers.")
            directory = safe_path(self.root, name)
            if directory.exists() and not directory.is_dir():
                raise WorkflowError("integrity_error", "Treatment record directory is invalid.")
            on_disk = {p.stem for p in directory.glob("*.json")} if directory.exists() else set()
            if not set(ids).issubset(on_disk):
                raise WorkflowError("integrity_error", "An indexed treatment record is missing.")
            unindexed[name] = len(on_disk - set(ids))
            authority_complete = authority_complete and not unindexed[name]
            for value in values:
                self._verify_record(name, value)
            normalized[name] = copy.deepcopy(values)
        from .treatment import _json as treatment_json, _plan_content
        try:
            treatment_index = {t["id"]: t for t in normalized["treatments"]}
            for treatment in treatment_index.values():
                content = {k: v for k, v in treatment.items() if k != "content_sha256"}
                plan = self._find("plans", treatment["plan_id"])
                version = self._version(treatment["source_version"])
                if (digest(treatment_json(content)) != treatment["content_sha256"]
                        or digest(treatment_json(_plan_content(plan))) != treatment["plan_sha256"]
                        or version["image"]["sha256"] != treatment["source_sha256"]):
                    raise WorkflowError("integrity_error", "Treatment status provenance does not match its source or plan.")
            for confirmation in normalized["treatment_confirmations"]:
                treatment = treatment_index[confirmation["treatment_id"]]
                if (confirmation["plan_id"] != treatment["plan_id"]
                        or confirmation["treatment_sha256"] != treatment["content_sha256"]
                        or confirmation["source_version"] != treatment["source_version"]
                        or confirmation["source_sha256"] != treatment["source_sha256"]):
                    raise WorkflowError("integrity_error", "Treatment confirmation does not match its source or plan.")
        except (KeyError, TypeError, ValueError) as exc:
            raise WorkflowError("integrity_error", "Treatment status provenance is incomplete.") from exc
        result = copy.deepcopy(self.data)
        result.update(normalized)
        result["plan_authority_complete"] = authority_complete
        result["unindexed_treatment_record_counts"] = unindexed
        result["project_path"] = str(self.root)
        result["versions"] = [self._public_version(x) for x in self.data["versions"]]
        result["jobs"] = [self._public_job(x) for x in self.data["jobs"]]
        result["candidates"] = [self._public_candidate(x) for x in self.data["candidates"]]
        return result

    def plan(self, summary, risks=None):
        summary = _text(summary, "summary")
        with project_lock(self.root):
            self._reload()
            self._integrity()
            risk_items = []
            for risk in risks or []:
                risk_id = _text(risk.get("id", identifier("risk")), "risk id", 200)
                if any(x["id"] == risk_id for x in risk_items):
                    raise WorkflowError("invalid_argument", "Risk identifiers must be unique.")
                risk_items.append({"id": risk_id, "label": _text(risk.get("label"), "risk label", 1000), "state": "pending"})
            item = {"id": identifier("plan"), "base_version": self.data["current_version"], "summary": summary,
                    "risks": risk_items, "state": "draft", "created_at": now()}
            self.data["plans"].append(item)
            self._event("plan_created", plan_id=item["id"])
            self._save()
            return {"plan": copy.deepcopy(item)}

    def confirm_plan(self, plan_id):
        with project_lock(self.root):
            self._reload()
            self._integrity()
            item = self._find("plans", plan_id)
            if item["base_version"] != self.data["current_version"]:
                raise WorkflowError("stale_plan", "The master changed after this plan was prepared. Create a new plan.")
            item["state"], item["confirmed_at"] = "confirmed", now()
            self._event("plan_confirmed", plan_id=item["id"])
            self._save()
            return {"plan": copy.deepcopy(item)}

    def _confirmed_plan(self):
        from .treatment_protection import confirmed_scope
        return confirmed_scope(self)[0]

    def _add_version(self, image, kind, note, plan, checks, **fields):
        risks = copy.deepcopy(plan["risks"])
        # A fresh pixel version must also recheck risks added during acceptance,
        # including localized quality issues that were not in the original plan.
        for risk in self._version()["risks"]:
            if not any(item["id"] == risk["id"] for item in risks):
                risks.append(copy.deepcopy(risk))
        version = {"id": identifier("v"), "parent_id": self.data["current_version"], "kind": kind,
                   "note": note, "created_at": now(), "image": image_asset(self.root, image),
                   "reviews": self._reviews(checks), "risks": risks,
                   "plan_id": plan["id"], **fields}
        # A fresh version never inherits passing subjective checks or user approval.
        for risk in version["risks"]:
            risk["state"] = "pending"
            risk.pop("notes", None)
        write_new(self.root / "versions" / (version["id"] + ".json"), _json_bytes(version))
        self.data["versions"].append(version)
        self._event("version_staged", version_id=version["id"], kind=kind)
        return version

    def checkpoint(self, image, expected_version, note="Editor checkpoint"):
        with project_lock(self.root):
            self._reload()
            self._expect(expected_version)
            self._integrity()
            plan = self._confirmed_plan()
            raster = load_image(image)
            base = self._version()["image"]
            if raster.size != (base["width"], base["height"]):
                raise WorkflowError("frame_changed", "Checkpoint size differs from the accepted canvas. A new frame requires an explicit frame plan.")
            version = self._add_version(raster, "checkpoint", str(note), plan,
                                        {"input_decoded": True, "frame_preserved": True, "bit_depth": 8})
            self._save()
            return {"version": self._public_version(version)}

    def prepare_patch(self, rect, expected_version, padding=None, target_size=None):
        with project_lock(self.root):
            self._reload()
            self._expect(expected_version)
            self._integrity()
            item = self._prepare_patch_locked(rect, padding, target_size)
            self._save()
            return {"job": self._public_job(item)}

    def _prepare_patch_locked(self, rect, padding=None, target_size=None, issue_id=None):
        """Caller owns the project lock and saves the combined manifest once."""
        from .treatment_protection import confirmed_scope, prepare_binding
        plan, treatment = confirmed_scope(self)
        if not isinstance(rect, (list, tuple)) or len(rect) != 4 or any(isinstance(x, bool) or not isinstance(x, int) for x in rect):
            raise WorkflowError("invalid_argument", "rect must be integer [x, y, width, height].")
        x, y, width, height = rect
        size_pair([width, height], "edit rectangle")
        base_version = self._version()
        image = load_image(verify_asset(self.root, base_version["image"]))
        if x < 0 or y < 0 or x + width > image.width or y + height > image.height:
            raise WorkflowError("invalid_rectangle", "The edit rectangle must be inside the current master canvas.")
        padding = list(padding or [0, 0, 0, 0])
        if len(padding) != 4 or any(isinstance(v, bool) or not isinstance(v, int) or v < 0 or v > 4096 for v in padding):
            raise WorkflowError("invalid_argument", "padding must be [left, top, right, bottom], each between 0 and 4096.")
        left, top, right, bottom = padding
        input_size = size_pair([width + left + right, height + top + bottom], "padded input")
        target = size_pair(target_size or input_size, "target_size")
        if abs(target[0] * input_size[1] - target[1] * input_size[0]) > max(input_size):
            raise WorkflowError("aspect_ratio_mismatch", "target_size must preserve the padded crop aspect ratio within one pixel.")
        origin = (x - left, y - top)
        crop = image.crop((origin[0], origin[1], origin[0] + input_size[0], origin[1] + input_size[1]))
        crop.info = dict(image.info)
        if target != input_size:
            crop = crop.resize(target, Image.Resampling.LANCZOS)
        mask = Image.new("L", image.size, 0)
        mask.paste(255, (x, y, x + width, y + height))
        protection_binding, protection = prepare_binding(self, plan, treatment, image.size)
        mask = ImageChops.subtract(mask, protection)
        if mask.getbbox() is None:
            raise WorkflowError("empty_mask", "The confirmed hard protection leaves no editable pixels in this job.")
        item = {"id": identifier("job"), "base_version": base_version["id"],
                "base_sha256": base_version["image"]["sha256"], "plan_id": plan["id"],
                "rect": list(rect), "padding": padding, "target_size": list(target),
                "mapping": {"origin": list(origin), "input_size": list(input_size), "target_size": list(target),
                            "master_size": list(image.size), "context_is_protected": True},
                "input_image": image_asset(self.root, crop), "default_mask": image_asset(self.root, mask),
                "created_at": now(), "state": "prepared", "treatment_protection": protection_binding}
        if issue_id:
            item["issue_id"] = issue_id
        write_new(self.root / "jobs" / (item["id"] + ".json"), _json_bytes(item))
        self.data["jobs"].append(item)
        self._event("patch_prepared", job_id=item["id"], base_version=item["base_version"])
        return item

    def import_candidate(self, job_id, image, note=""):
        with project_lock(self.root):
            self._reload()
            self._integrity()
            job = self._find("jobs", job_id)
            self._verify_record("jobs", job)
            verify_asset(self.root, job["input_image"])
            raster = load_image(image)
            tw, th = job["target_size"]
            if abs(raster.width * th - raster.height * tw) > max(tw, th):
                raise WorkflowError("aspect_ratio_mismatch", "Candidate aspect ratio differs from the prepared crop. Crop explicitly before importing; no automatic stretching is applied.")
            base = self._version(job["base_version"])
            self._integrity(base)
            raster, profile_policy = match_profile(raster, load_image(verify_asset(self.root, base["image"])))
            item = {"id": identifier("candidate"), "job_id": job_id, "base_version": job["base_version"],
                    "image": image_asset(self.root, raster), "created_at": now(), "note": str(note),
                    "state": "saved", "profile_policy": profile_policy}
            write_new(self.root / "candidates" / (item["id"] + ".json"), _json_bytes(item))
            self.data["candidates"].append(item)
            self._event("candidate_saved", candidate_id=item["id"], job_id=job_id)
            self._save()
            return {"candidate": self._public_candidate(item), "stale": job["base_version"] != self.data["current_version"]}

    def inspect_candidate_crop(self, job_id, image, expected_version, offset=None, frame_in_ui=False):
        """Inspect without altering source; a bounded preview asset may be written."""
        from .candidate_crop import inspect
        from PIL import ImageDraw
        if not isinstance(frame_in_ui, bool):
            raise WorkflowError('invalid_argument', 'frame_in_ui must be a boolean.')
        with project_lock(self.root):
            self._reload()
            self._expect(expected_version)
            self._integrity()
            job = self._find('jobs', job_id)
            self._verify_record('jobs', job)
            verify_asset(self.root, job['input_image'])
            if job['base_version'] != expected_version or job['base_sha256'] != self._version()['image']['sha256']:
                raise WorkflowError('stale_job', 'The task belongs to a different master version.')
            plan = inspect(image, job['target_size'], offset)
            # Re-read a single matching source snapshot and generate a bounded
            # sRGB visual indication of the selected crop. It is not an output.
            rect = plan['crop_rect']
            # A full-canvas preview, not a cropped preview, lets the user see
            # what will be discarded; the rectangle is only an indicator.
            from .candidate_crop import _read
            source_image, source_sha = _read(image)
            if source_sha != plan['source_sha256']:
                raise WorkflowError('source_changed', 'Candidate changed while preparing the preview.')
            if source_image.mode != 'RGBA':
                color_info = dict(source_image.info)
                source_image = source_image.convert('RGBA')
                source_image.info = color_info
            visual, _ = match_profile(source_image, Image.new('RGBA', (1, 1)))
            visual.thumbnail((512, 512), Image.Resampling.LANCZOS)
            scale_x = visual.width / plan['source_size'][0]
            scale_y = visual.height / plan['source_size'][1]
            x, y, w, h = rect
            if not frame_in_ui:
                draw = ImageDraw.Draw(visual)
                x0 = min(visual.width - 1, round(x * scale_x))
                y0 = min(visual.height - 1, round(y * scale_y))
                x1 = max(x0, min(visual.width - 1, round((x + w) * scale_x) - 1))
                y1 = max(y0, min(visual.height - 1, round((y + h) * scale_y) - 1))
                draw.rectangle((x0, y0, x1, y1), outline=(255, 30, 30, 255), width=2)
            visual.info = {}
            preview_asset = image_asset(self.root, visual)
            plan.update({'job_id': job_id, 'base_version': expected_version, 'image_path': str(image), 'frame_in_ui': frame_in_ui,
                         'job_input_sha256': job['input_image']['sha256'], 'preview_asset': preview_asset,
                         'preview_path': str(safe_path(self.root, preview_asset['asset']))})
            return {'crop_plan': plan}

    def import_cropped_candidate(self, job_id, image, crop_rect, expected_sha256, expected_version,
                                 expected_input_sha256, note=''):
        """Publish an explicitly cropped candidate without modifying the source."""
        from .candidate_crop import crop, inspect
        with project_lock(self.root):
            self._reload()
            self._expect(expected_version)
            self._integrity()
            job = self._find('jobs', job_id)
            self._verify_record('jobs', job)
            verify_asset(self.root, job['input_image'])
            if (job['base_version'] != expected_version or job['base_sha256'] != self._version()['image']['sha256']
                    or job['input_image']['sha256'] != expected_input_sha256):
                raise WorkflowError('stale_job', 'The crop proposal no longer matches the current task.')
            # Inspect and crop both bind to the same snapshot digest; stale input
            # between these reads fails before an asset or record is published.
            plan = inspect(image, job['target_size'])
            if plan['source_sha256'] != expected_sha256:
                raise WorkflowError('source_changed', 'Candidate changed since inspection.')
            raster = crop(image, job['target_size'], crop_rect, expected_sha256)
            if raster.mode != 'RGBA':
                color_info = dict(raster.info)
                raster = raster.convert('RGBA')
                raster.info = color_info
            base = self._version(job['base_version'])
            self._integrity(base)
            raster, profile_policy = match_profile(raster, load_image(verify_asset(self.root, base['image'])))
            item = {'id': identifier('candidate'), 'job_id': job_id, 'base_version': job['base_version'],
                    'image': image_asset(self.root, raster), 'created_at': now(), 'note': str(note),
                    'state': 'saved', 'profile_policy': profile_policy,
                    'crop_provenance': {'source_sha256': expected_sha256, 'source_size': plan['source_size'],
                                        'crop_rect': list(crop_rect), 'target_size': list(job['target_size']),
                                        'job_input_sha256': expected_input_sha256, 'resampled': False,
                                        'content_registration_verified': False}}
            write_new(self.root / 'candidates' / (item['id'] + '.json'), _json_bytes(item))
            self.data['candidates'].append(item)
            self._event('candidate_saved', candidate_id=item['id'], job_id=job_id)
            self._save()
            return {'candidate': self._public_candidate(item), 'stale': False}

    def composite(self, candidate_id, mask, expected_version, feather=0, opacity=1):
        with project_lock(self.root):
            self._reload()
            self._expect(expected_version)
            self._integrity()
            candidate = self._find("candidates", candidate_id)
            self._verify_record("candidates", candidate)
            job = self._find("jobs", candidate["job_id"])
            self._verify_record("jobs", job)
            if job["base_version"] != self.data["current_version"]:
                raise WorkflowError("stale_job", "This candidate was generated from another master. Return to its base or prepare a new crop.")
            base_version = self._version()
            if job["base_sha256"] != base_version["image"]["sha256"]:
                raise WorkflowError("integrity_error", "Job base hash differs from the immutable master.")
            plan = self._find("plans", job["plan_id"])
            if plan["state"] != "confirmed":
                raise WorkflowError("plan_confirmation_required", "The generating plan is not confirmed.")
            from .prop_completion import PropCompletion
            PropCompletion(self)._require_generic_stage(job, expected_version)
            base = load_image(verify_asset(self.root, base_version["image"]))
            generated = load_image(verify_asset(self.root, candidate["image"]))
            grayscale = normalize_mask(mask, base.size, job)
            from .treatment_protection import constrain, job_masks
            allowed, protection = job_masks(self, job, base.size)
            grayscale = constrain(grayscale, allowed, protection)
            result, patch, effective_mask, checks = composite_patch(base, generated, job, grayscale, feather, opacity)
            if not effective_mask.getbbox():
                raise WorkflowError("empty_mask", "The effective edit mask is empty.")
            mask_record = image_asset(self.root, effective_mask)
            version = self._add_version(result, "composite", "Masked candidate composite", plan, checks,
                                        job_id=job["id"], candidate_id=candidate["id"],
                                        patch_image=image_asset(self.root, patch), base_image=base_version["image"],
                                        effective_mask=mask_record, parameters={"feather": feather, "opacity": opacity})
            self._save()
            return {"version": self._public_version(version)}

    def adopt(self, version_id, expected_version):
        with project_lock(self.root):
            self._reload()
            self._expect(expected_version)
            version = self._version(version_id)
            self._integrity(version)
            if version["reviews"]["technical"]["state"] != "passed":
                raise WorkflowError("technical_review_required", "A version with pending or failed technical checks cannot become the current master.")
            self.data["current_version"] = version_id
            self._event("version_adopted", version_id=version_id)
            self._save()
            return {"version": self._public_version(version), "current_version": version_id}

    def review(self, version_id, section, state, notes=""):
        allowed = {"technical": {"pending", "failed"}, "visual": {"pending", "passed", "failed"},
                   "user": {"pending", "accepted", "rejected"}, "training": {"not_authorized", "authorized", "excluded"}}
        if section not in allowed or state not in allowed[section]:
            raise WorkflowError("invalid_review", "Unsupported review section/state. Technical 'passed' is reserved for verify, not a manual checkbox.")
        with project_lock(self.root):
            self._reload()
            version = self._version(version_id)
            self._integrity(version)
            if section == "user" and state == "accepted":
                self._require_ready(version, require_accepted=False)
            if section == "training" and state == "authorized" and version["reviews"]["user"]["state"] != "accepted":
                raise WorkflowError("acceptance_required", "Training authorization requires this exact version to be accepted first.")
            previous = version["reviews"][section]
            version["reviews"][section] = {"state": state, "notes": str(notes), "at": now()}
            if section == "technical":
                version["reviews"][section]["checks"] = previous.get("checks", {})
            if (section in ("technical", "visual") and state != "passed") or (section == "user" and state != "accepted"):
                if section != "user":
                    version["reviews"]["user"] = {"state": "pending", "notes": "Review changed after acceptance.", "at": now()}
                version["reviews"]["training"] = {"state": "not_authorized"}
            self._event("review_updated", version_id=version_id, section=section, state=state)
            self._save()
            return {"version": self._public_version(version)}

    def risk(self, version_id, id, label, state="pending", notes=""):
        if state not in ("pending", "passed", "failed"):
            raise WorkflowError("invalid_review", "Risk state must be pending, passed or failed.")
        id, label = _text(id, "risk id", 200), _text(label, "risk label", 1000)
        with project_lock(self.root):
            self._reload()
            version = self._version(version_id)
            self._integrity(version)
            quality_issue = next((issue for issue in self.data.get("quality_issues", []) if issue["id"] == id), None)
            if state == "passed" and quality_issue:
                if quality_issue["state"] == "open" or (version_id == quality_issue["version_id"] and quality_issue["state"] != "dismissed"):
                    raise WorkflowError("issue_review_required", "Use localized issue resolution with repair evidence, or dismiss with a reason; a risk checkbox cannot clear this issue.")
            item = next((x for x in version["risks"] if x["id"] == id), None)
            if item is None:
                item = {"id": id}
                version["risks"].append(item)
            item.update({"label": label, "state": state, "notes": str(notes), "at": now()})
            if state != "passed" and version["reviews"]["user"]["state"] == "accepted":
                version["reviews"]["user"] = {"state": "pending", "notes": "Risk changed after acceptance.", "at": now()}
                version["reviews"]["training"] = {"state": "not_authorized"}
            self._event("risk_updated", version_id=version_id, risk_id=id, state=state)
            self._save()
            return {"version": self._public_version(version)}

    def verify(self, version_id=None):
        with project_lock(self.root):
            self._reload()
            version = self._version(version_id)
            self._integrity(version)
            image = load_image(verify_asset(self.root, version["image"]))
            checks = {"source_asset_intact": True, "version_asset_intact": True, "bit_depth": 8,
                      "dimensions_verified": image.size == (version["image"]["width"], version["image"]["height"])}
            if version["kind"] == "composite":
                base = load_image(verify_asset(self.root, version["base_image"]))
                patch = load_image(verify_asset(self.root, version["patch_image"]))
                replay = Image.alpha_composite(base, patch)
                if replay.tobytes() != image.tobytes():
                    raise WorkflowError("integrity_error", "Saved composite cannot be replayed exactly from its base and patch.")
                checks["composite_replay_exact"] = True
            if not checks["dimensions_verified"]:
                raise WorkflowError("integrity_error", "Stored dimensions do not match the version image.")
            version["reviews"]["technical"] = {"state": "passed", "checks": checks, "at": now()}
            self._event("version_verified", version_id=version["id"])
            self._save()
            return {"version": self._public_version(version)}

    def _require_ready(self, version, require_accepted=True):
        if version["reviews"]["technical"]["state"] != "passed":
            raise WorkflowError("technical_review_required", "Technical checks must pass before final acceptance/export.")
        if version["reviews"]["visual"]["state"] != "passed":
            raise WorkflowError("visual_review_required", "Visual review must pass for this exact version.")
        if any(x["state"] != "passed" for x in version["risks"]):
            raise WorkflowError("risk_review_required", "All photo-specific risks must pass for this exact version.")
        lineage, ancestor = set(), version
        while ancestor:
            if ancestor["id"] in lineage:
                raise WorkflowError("integrity_error", "Version lineage contains a cycle.")
            lineage.add(ancestor["id"])
            ancestor = self._version(ancestor["parent_id"]) if ancestor["parent_id"] else None
        for issue in self.data.get("quality_issues", []):
            if issue["version_id"] in lineage and issue["state"] != "dismissed":
                if issue["state"] == "open" or issue.get("repaired_version") not in lineage:
                    raise WorkflowError("issue_review_required", "An issue on this version lineage still needs a reviewed repair or a recorded dismissal.")
        from .inspection import inspect_blockers
        if inspect_blockers(self, version):
            raise WorkflowError("inspection_review_required", "The active inspection workflow needs a complete, passed review of this exact version before final acceptance/export.")
        from .treatment import treatment_blockers
        if treatment_blockers(self, version):
            raise WorkflowError("treatment_review_required", "Complete the confirmed treatment's actual benefit and connected-detail review for this exact version before final acceptance/export.")
        if require_accepted and version["reviews"]["user"]["state"] != "accepted":
            raise WorkflowError("acceptance_required", "The user has not accepted this exact version. Export a clearly marked candidate or finish acceptance.")

    def preview(self, version_id=None, max_height=720):
        if isinstance(max_height, bool) or not isinstance(max_height, int) or not 120 <= max_height <= 2160:
            raise WorkflowError("invalid_argument", "max_height must be an integer between 120 and 2160.")
        with project_lock(self.root):
            self._reload()
            version = self._version(version_id)
            self._integrity(version)
            image = load_image(verify_asset(self.root, version["image"]))
            if image.height > max_height:
                image = image.resize((max(1, round(image.width * max_height / image.height)), max_height), Image.Resampling.LANCZOS)
            record = image_asset(self.root, image)
            return {"path": str(safe_path(self.root, record["asset"])), "width": image.width,
                    "height": image.height, "version_id": version["id"]}

    def version_snapshot(self, version_id=None, require_accepted=True):
        """Verified, version-bound input for an external editor/export adapter."""
        with project_lock(self.root):
            self._reload()
            version = self._version(version_id)
            self._integrity(version)
            if require_accepted:
                self._require_ready(version)
            elif version["reviews"]["technical"]["state"] != "passed":
                raise WorkflowError("technical_review_required", "Technical checks must pass before adapter export.")
            result = self._public_version(version)
            result["project_id"] = self.data["project_id"]
            result["source_sha256"] = self.data["source"]["sha256"]
            return result

    def generation_job_snapshot(self, job_id, expected_version=None):
        """Read verified generation inputs without changing the project's master."""
        with project_lock(self.root):
            self._reload()
            if expected_version is not None:
                self._expect(expected_version)
            job = self._find("jobs", job_id)
            self._verify_record("jobs", job)
            base = self._version(job["base_version"])
            self._integrity(base)
            verify_asset(self.root, job["input_image"])
            if job["base_sha256"] != base["image"]["sha256"]:
                raise WorkflowError("integrity_error", "Generation job no longer matches its immutable master.")
            plan = self._find("plans", job["plan_id"])
            if plan["state"] != "confirmed":
                raise WorkflowError("plan_confirmation_required", "Confirm the source plan before generating a candidate.")
            if expected_version is not None and job["base_version"] != expected_version:
                raise WorkflowError("stale_job", "The selected generation job belongs to another master version.")
            return {"project": str(self.root), "project_id": self.data["project_id"],
                    "current_version": self.data["current_version"], "job": self._public_job(job),
                    "base_image_path": str(verify_asset(self.root, base["image"]))}

    def export(self, destination, version_id=None, format="PNG", quality=95, require_accepted=True):
        format = str(format).upper()
        if format not in ("PNG", "JPEG"):
            raise WorkflowError("unsupported_format", "Core export supports PNG or JPEG; PSD uses the PhotoCraft adapter.")
        if isinstance(quality, bool) or not isinstance(quality, int) or not 1 <= quality <= 100:
            raise WorkflowError("invalid_argument", "JPEG quality must be an integer between 1 and 100.")
        if not isinstance(require_accepted, bool):
            raise WorkflowError("invalid_argument", "require_accepted must be true or false.")
        destination = Path(destination).resolve()
        if destination.exists():
            raise WorkflowError("export_exists", "Export destination must be a new directory; previous delivery is never overwritten.")
        if destination == self.root or self.root.is_relative_to(destination):
            raise WorkflowError("invalid_path", "Export destination cannot contain the project directory.")
        if destination.is_relative_to(self.root) and not destination.is_relative_to(self.root / "exports"):
            raise WorkflowError("invalid_path", "Exports inside a project must be under its exports directory.")
        with project_lock(self.root):
            self._reload()
            version = self._version(version_id)
            self._integrity(version)
            if require_accepted:
                self._require_ready(version)
            elif version["reviews"]["technical"]["state"] != "passed":
                raise WorkflowError("technical_review_required", "Even candidate exports require passing technical checks.")
            image = load_image(verify_asset(self.root, version["image"]))
            if format == "JPEG" and image.getchannel("A").getextrema() != (255, 255):
                raise WorkflowError("alpha_loss", "JPEG cannot preserve transparency. Use PNG or flatten explicitly in the editor.")
            destination.parent.mkdir(parents=True, exist_ok=True)
            temporary = destination.with_name("." + destination.name + "." + identifier("staging"))
            temporary.mkdir()
            try:
                export_id = identifier("export")
                filename = version["id"] + (".png" if format == "PNG" else ".jpg")
                output = temporary / filename
                if format == "PNG":
                    write_new(output, png_bytes(image))
                else:
                    image.convert("RGB").save(output, format="JPEG", quality=quality, subsampling=0,
                                               icc_profile=image.info.get("icc_profile"))
                reopened = load_image(output)
                if reopened.size != image.size:
                    raise WorkflowError("export_verification_failed", "Export dimensions changed.")
                lossless_exact = reopened.tobytes() == image.tobytes() if format == "PNG" else None
                if format == "PNG" and not lossless_exact:
                    raise WorkflowError("export_verification_failed", "PNG export did not preserve the RGBA pixels.")
                manifest = {"schema_version": SCHEMA, "export_id": export_id, "project_id": self.data["project_id"],
                            "version_id": version["id"], "source_sha256": self.data["source"]["sha256"],
                            "master_sha256": version["image"]["sha256"], "created_at": now(),
                            "delivery_state": "accepted_final" if require_accepted else "candidate",
                            "file": filename, "sha256": file_digest(output), "format": format,
                            "width": image.width, "height": image.height, "bit_depth": 8,
                            "icc_sha256": version["image"].get("icc_sha256"), "png_rgba_exact": lossless_exact,
                            "jpeg_quality": quality if format == "JPEG" else None,
                            "reviews": copy.deepcopy(version["reviews"]), "risks": copy.deepcopy(version["risks"]),
                            "training_authorization_inherited": False}
                write_new(temporary / "manifest.json", _json_bytes(manifest))
                temporary.rename(destination)
            finally:
                if temporary.exists():
                    shutil.rmtree(temporary)
            self.data["exports"].append({"id": export_id, "version_id": version["id"], "format": format,
                                          "state": manifest["delivery_state"], "created_at": manifest["created_at"]})
            self._event("export_delivered", export_id=export_id, version_id=version["id"])
            self._save()
            return {"export_id": export_id, "directory": str(destination), "path": str(destination / filename),
                    "manifest_path": str(destination / "manifest.json"), "manifest": manifest}
