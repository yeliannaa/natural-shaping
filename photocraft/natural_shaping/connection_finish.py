"""Bounded low-frequency colour finishing of an already staged connection.

No matching, warping, structure inference or model call is hidden here.  The
input must already have passed its candidate's dedicated staging path.
"""

import copy
import inspect
import json

from PIL import Image, ImageChops, ImageFilter, ImageStat

from .errors import WorkflowError
from .images import image_asset, load_image, number
from .quality import Quality, _difference, _overlay, _rect
from .registration import Registration
from .storage import identifier, now, project_lock, verify_asset, write_new


OPERATIONS = {"connection_finish_inspect", "connection_finish_preview", "connection_finish_state"}
COLLECTIONS = ("connection_inspections", "connection_finishes")
EVIDENCE_PIXELS = 512 * 512
EVIDENCE_SIDE = 8192
INSPECTION_MASKS = ("context_allowed", "context_protection")


def _evidence_fits(context):
    return (context[2] <= EVIDENCE_SIDE and context[3] <= EVIDENCE_SIDE
            and context[2] * context[3] <= EVIDENCE_PIXELS)


def dispatch(request):
    from .project import Project
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS or not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply a connection-finish operation and project directory.")
    method = getattr(ConnectionFinish(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)


def _box(rect):
    x, y, w, h = rect
    return x, y, x + w, y + h


def _contains(outer, inner):
    a, b, c, d = _box(outer)
    x, y, z, w = _box(inner)
    return a <= x and b <= y and c >= z and d >= w


def _json(value):
    return (json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")


def _pixels(image):
    channels = len(image.getbands())
    data = image.tobytes()
    return zip(*(data[c::channels] for c in range(channels)))


class ConnectionFinish:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def _load(self, expected_version):
        Registration(self.project)._load(expected_version)
        self.project._confirmed_plan()
        for collection in COLLECTIONS:
            self.project.data.setdefault(collection, [])

    def _record(self, collection, record):
        record = json.loads(_json(record))
        write_new(self.root / collection / (record["id"] + ".json"), _json(record))
        self.project.data[collection].append(record)
        return record

    def _binding(self, expected_version, version_id, mask_id=None):
        version = self.project._version(version_id)
        self.project._integrity(version)
        if (version["kind"] != "composite" or version.get("parent_id") != expected_version
                or not version.get("job_id") or not version.get("candidate_id")
                or not version.get("effective_mask") or not version.get("patch_image")):
            raise WorkflowError("connection_staged_input_required", "Choose an existing candidate composite staged directly on the current stable source.")
        original_mask = version.get("parameters", {}).get("mask_id")
        if mask_id is None:
            mask_id = original_mask
        reg = Registration(self.project)
        candidate, job, base, _, allowed, protection, _ = reg._binding(version["candidate_id"], expected_version, original_mask)
        if version["job_id"] != job["id"] or version.get("base_image") != self.project._version()["image"]:
            raise WorkflowError("integrity_error", "The staged connection no longer agrees with its candidate, job or stable source.")
        # Prop inputs must have come from their exclusive, preview-bound stage.
        if job.get("prop_completion_id") or any(p.get("job_id") == job["id"] for p in self.project.data.get("prop_completions", [])):
            receipts = [r for r in self.project.data.get("prop_stage_receipts", []) if r["version_id"] == version_id]
            if len(receipts) != 1:
                raise WorkflowError("prop_stage_required", "Finish only a dedicated, already staged prop result.")
            receipt = receipts[0]
            self.project._verify_record("prop_stage_receipts", receipt)
            if (receipt["source_version"] != expected_version or receipt["version_sha256"] != version["image"]["sha256"]
                    or receipt["candidate_id"] != candidate["id"]):
                raise WorkflowError("integrity_error", "The prop stage receipt does not match this input.")
        staged = load_image(verify_asset(self.root, version["image"]))
        effective = Image.open(verify_asset(self.root, version["effective_mask"])).convert("L")
        if staged.size != base.size or effective.size != base.size:
            raise WorkflowError("frame_mismatch", "Connection finishing preserves the exact original canvas.")
        if ImageChops.multiply(effective, allowed.point([255] + [0] * 255)).getbbox():
            raise WorkflowError("protection_failed", "The input's responsibility exceeds its immutable job protection.")
        difference, _ = _difference(base, staged)
        if ImageChops.multiply(difference, effective.point([255] + [0] * 255)).getbbox():
            raise WorkflowError("protection_failed", "The input changes pixels outside its saved responsibility.")
        replay = Image.alpha_composite(base, load_image(verify_asset(self.root, version["patch_image"])))
        if replay.tobytes() != staged.tobytes():
            raise WorkflowError("integrity_error", "The staged input cannot replay from its stable source and saved patch.")
        if (base.getchannel("A").tobytes() != staged.getchannel("A").tobytes()
                or base.info.get("icc_profile") != staged.info.get("icc_profile")):
            raise WorkflowError("protection_failed", "The staged input changed alpha or the source colour profile.")
        if mask_id != original_mask:
            _, _, _, _, extra, extra_protection, _ = reg._binding(version["candidate_id"], expected_version, mask_id)
            allowed = ImageChops.darker(allowed, extra)
            protection = ImageChops.lighter(protection, extra_protection)
        editable = ImageChops.darker(effective, allowed)
        editable = ImageChops.multiply(editable, ImageChops.invert(protection))
        editable = ImageChops.multiply(editable, base.getchannel("A").point([0] * 255 + [255]))
        return version, candidate, job, base, staged, editable, protection, mask_id

    def _public(self, record):
        result = copy.deepcopy(record)
        for field in ("stable", "input", "overlay", "context_stable", "context_input", "context_overlay", "allowed_mask", *INSPECTION_MASKS):
            if field in record:
                result[field + "_path"] = str(verify_asset(self.root, record[field]))
        return result

    def connection_finish_inspect(self, expected_version, version_id, rect, context_rect, kind="wrist", mask_id=None):
        if kind not in ("wrist", "prop", "other"):
            raise WorkflowError("invalid_argument", "Choose wrist, prop or other connection context.")
        with project_lock(self.root):
            self._load(expected_version)
            version, candidate, job, base, staged, allowed, protection, mask_id = self._binding(expected_version, version_id, mask_id)
            rect, context = _rect(rect, base.size), _rect(context_rect, base.size)
            if not _contains(context, rect):
                raise WorkflowError("invalid_rectangle", "Complete connection context must contain the finishing rectangle.")
            if rect[2] * rect[3] > 1500000:
                raise WorkflowError("connection_scope_too_large", "Choose a local connection of at most 1.5 million native pixels.")
            target = Image.new("L", base.size, 0)
            target.paste(255, _box(rect))
            allowed = ImageChops.darker(allowed, target)
            if not allowed.getbbox():
                raise WorkflowError("empty_mask", "The connection does not intersect the staged editable responsibility.")
            overlay = _overlay(staged, allowed, protection)
            local_delta = ImageStat.Stat(ImageChops.difference(base.convert("RGB"), staged.convert("RGB")), allowed).mean
            evidence = {"mask_evidence_status": "available" if _evidence_fits(context) else "context_too_large"}
            if _evidence_fits(context):
                evidence.update(context_allowed=image_asset(self.root, allowed.crop(_box(context))),
                                context_protection=image_asset(self.root, protection.crop(_box(context))))
            record = self._record("connection_inspections", {
                "id": identifier("connection"), "created_at": now(), "project_id": self.project.data["project_id"],
                "source_version": expected_version, "source_sha256": self.project._version()["image"]["sha256"],
                "version_id": version_id, "version_sha256": version["image"]["sha256"], "job_id": job["id"],
                "candidate_id": candidate["id"], "mask_id": mask_id, "rect": rect, "context_rect": context, "kind": kind,
                "stable": self.project._version()["image"], "input": version["image"],
                "overlay": image_asset(self.root, overlay), "allowed_mask": image_asset(self.root, allowed),
                "context_stable": image_asset(self.root, base.crop(_box(context))),
                "context_input": image_asset(self.root, staged.crop(_box(context))),
                "context_overlay": image_asset(self.root, overlay.crop(_box(context))),
                **evidence,
                "native_size": list(base.size), "mean_absolute_source_difference": local_delta,
                "structure_checked": False, "visual_acceptance": "pending", "automatic_adoption": False,
                "interpretation": "Colour difference identifies a place to inspect, not a seam or structure verdict. Only low-frequency matching is available."})
            self.project._event("connection_inspected", inspection_id=record["id"], version_id=version_id)
            self.project._save()
            return {"inspection": self._public(record)}

    def _inspection(self, inspection_id, expected_version):
        record = self.project._find("connection_inspections", inspection_id)
        self.project._verify_record("connection_inspections", record)
        if record["source_version"] != expected_version or record["project_id"] != self.project.data["project_id"]:
            raise WorkflowError("stale_connection", "The connection inspection belongs to another stable source.")
        values = self._binding(expected_version, record["version_id"], record["mask_id"])
        if (record["version_sha256"] != values[0]["image"]["sha256"]
                or record["source_sha256"] != self.project._version()["image"]["sha256"]
                or record["input"] != values[0]["image"]
                or record["stable"] != self.project._version()["image"]
                or record["candidate_id"] != values[1]["id"]
                or record["job_id"] != values[2]["id"]):
            raise WorkflowError("integrity_error", "The inspected source or staged input changed.")
        self._check_mask_evidence(record)
        for key in ("stable", "input", "overlay", "context_stable", "context_input", "context_overlay", "allowed_mask", *INSPECTION_MASKS):
            if key not in record:
                continue
            verify_asset(self.root, record[key])
        if record.get("mask_evidence_status") == "available":
            target = Image.new("L", values[3].size, 0)
            target.paste(255, _box(record["rect"]))
            expected = (ImageChops.darker(values[5], target), values[6])
            with Image.open(verify_asset(self.root, record["allowed_mask"])) as image:
                if image.mode != "L" or image.tobytes() != expected[0].tobytes():
                    raise WorkflowError("integrity_error", "Connection responsibility differs from its current source binding.")
            for key, source in zip(INSPECTION_MASKS, expected):
                with Image.open(verify_asset(self.root, record[key])) as image:
                    if image.mode != "L" or image.tobytes() != source.crop(_box(record["context_rect"])).tobytes():
                        raise WorkflowError("integrity_error", "Connection mask evidence differs from its current source binding.")
        return record, values

    def _check_mask_evidence(self, record):
        status = record.get("mask_evidence_status")
        keys = [key for key in INSPECTION_MASKS if key in record]
        if status is None and not keys:  # Legacy record: absence is not approval.
            return
        if status == "context_too_large" and not keys and not _evidence_fits(record["context_rect"]):
            return
        if status != "available" or len(keys) != len(INSPECTION_MASKS) or not _evidence_fits(record["context_rect"]):
            raise WorkflowError("integrity_error", "Connection mask evidence is incomplete or inconsistent.")
        for key in INSPECTION_MASKS:
            if [record[key]["width"], record[key]["height"]] != record["context_rect"][2:]:
                raise WorkflowError("integrity_error", "Connection mask evidence has inconsistent dimensions.")

    def _historical_inspection(self, record, expected_version, active_plan_id):
        """Verify stored history without granting it current-plan authority.

        The active registration gate deliberately rejects another plan. Check
        the immutable historical lineage and its referenced assets separately;
        this does not re-authorize, stage, or visually approve those pixels.
        """
        self.project._verify_record("connection_inspections", record)
        source = self.project._version()
        version = self.project._version(record["version_id"])
        self.project._integrity(version)
        job = self.project._find("jobs", record["job_id"])
        candidate = self.project._find("candidates", record["candidate_id"])
        self.project._verify_record("jobs", job)
        self.project._verify_record("candidates", candidate)
        plan = self.project._find("plans", job["plan_id"])
        native_size = (source["image"]["width"], source["image"]["height"])
        rect = _rect(record["rect"], native_size)
        context = _rect(record["context_rect"], native_size)
        if (record["project_id"] != self.project.data["project_id"]
                or record["source_version"] != expected_version
                or record["source_sha256"] != source["image"]["sha256"]
                or record["native_size"] != list(native_size)
                or record["kind"] not in ("wrist", "prop", "other")
                or rect[2] * rect[3] > 1500000 or not _contains(context, rect)
                or record["stable"] != source["image"]
                or record["version_sha256"] != version["image"]["sha256"]
                or record["input"] != version["image"]
                or version["kind"] != "composite" or version.get("parent_id") != expected_version
                or version.get("base_image") != source["image"]
                or not version.get("patch_image") or not version.get("effective_mask")
                or version.get("job_id") != job["id"] or version.get("candidate_id") != candidate["id"]
                or candidate["job_id"] != job["id"] or candidate["base_version"] != expected_version
                or job["base_version"] != expected_version or job["base_sha256"] != record["source_sha256"]
                or version.get("plan_id") != job["plan_id"] or plan["base_version"] != expected_version
                or plan["state"] != "confirmed" or job["plan_id"] == active_plan_id):
            raise WorkflowError("integrity_error", "A historical connection inspection has inconsistent source, plan or staged lineage.")
        for key in ("overlay", "allowed_mask"):
            if [record[key]["width"], record[key]["height"]] != list(native_size):
                raise WorkflowError("integrity_error", "A historical connection asset has inconsistent native dimensions.")
        for key in ("context_stable", "context_input", "context_overlay"):
            if [record[key]["width"], record[key]["height"]] != context[2:]:
                raise WorkflowError("integrity_error", "A historical connection context has inconsistent dimensions.")
        self._check_mask_evidence(record)
        for key in ("stable", "input", "overlay", "context_stable", "context_input", "context_overlay", "allowed_mask", *INSPECTION_MASKS):
            if key not in record:
                continue
            verify_asset(self.root, record[key])
        verify_asset(self.root, candidate["image"])
        verify_asset(self.root, job["input_image"])
        verify_asset(self.root, job["default_mask"])
        if record.get("mask_id") is not None:
            mask = self.project._find("quality_masks", record["mask_id"])
            self.project._verify_record("quality_masks", mask)
            if (mask["job_id"] != job["id"] or mask["base_version"] != expected_version
                    or mask["base_sha256"] != record["source_sha256"]):
                raise WorkflowError("integrity_error", "A historical connection mask has inconsistent lineage.")
            for key in ("mask", "protection", "overlay"):
                verify_asset(self.root, mask[key])
        # Direct replay detects a valid-hash patch that does not belong to the
        # staged version even though its immutable reference is intact.
        base = load_image(verify_asset(self.root, source["image"]))
        staged = load_image(verify_asset(self.root, version["image"]))
        patch = load_image(verify_asset(self.root, version["patch_image"]))
        if (base.size != staged.size or base.size != patch.size
                or Image.alpha_composite(base, patch).tobytes() != staged.tobytes()
                or base.getchannel("A").tobytes() != staged.getchannel("A").tobytes()
                or base.info.get("icc_profile") != staged.info.get("icc_profile")):
            raise WorkflowError("integrity_error", "A historical staged connection cannot replay from its stable source.")
        if job.get("prop_completion_id") or any(p.get("job_id") == job["id"] for p in self.project.data.get("prop_completions", [])):
            receipts = [r for r in self.project.data.get("prop_stage_receipts", []) if r["version_id"] == version["id"]]
            if len(receipts) != 1:
                raise WorkflowError("integrity_error", "A historical prop connection lacks its unique stage receipt.")
            receipt = receipts[0]
            self.project._verify_record("prop_stage_receipts", receipt)
            if (receipt["source_version"] != expected_version or receipt["version_sha256"] != version["image"]["sha256"]
                    or receipt["candidate_id"] != candidate["id"]):
                raise WorkflowError("integrity_error", "A historical prop receipt has inconsistent lineage.")

    def connection_finish_preview(self, expected_version, inspection_id, strength=.5, radius=8, max_shift=12, feather=8):
        strength = number(strength, "strength", 0, 1)
        radius = number(radius, "low-frequency radius", 2, 32)
        max_shift = number(max_shift, "maximum RGB correction", 0, 24)
        feather = number(feather, "inward feather", 0, 32)
        with project_lock(self.root):
            self._load(expected_version)
            record, (input_version, candidate, job, stable, staged, editable, protection, mask_id) = self._inspection(inspection_id, expected_version)
            mask = Image.open(verify_asset(self.root, record["allowed_mask"])).convert("L")
            if ImageChops.multiply(mask, editable.point([255] + [0] * 255)).getbbox():
                raise WorkflowError("protection_failed", "The inspected connection exceeds the current immutable responsibility.")
            if feather:
                mask = ImageChops.darker(mask, mask.filter(ImageFilter.GaussianBlur(feather)))
            # Blur only estimates an additive correction field. The input RGB
            # itself is never resampled, blurred or replaced by old texture.
            x, y, w, h = record["rect"]
            pad = int(radius * 3 + 1)
            area = (max(0, x-pad), max(0, y-pad), min(stable.width, x+w+pad), min(stable.height, y+h+pad))
            a = stable.crop(area).convert("RGB").filter(ImageFilter.GaussianBlur(radius))
            b = staged.crop(area).convert("RGB").filter(ImageFilter.GaussianBlur(radius))
            offset = (x-area[0], y-area[1], x+w-area[0], y+h-area[1])
            source_low, staged_low = _pixels(a.crop(offset)), _pixels(b.crop(offset))
            original, weights = _pixels(staged.crop(_box(record["rect"]))), mask.crop(_box(record["rect"])).tobytes()
            pixels, maximum = [], 0
            for rgba, sl, tl, weight in zip(original, source_low, staged_low, weights):
                rgb = tuple(max(0, min(255, round(v + max(-max_shift, min(max_shift, s-t)) * strength * weight / 255)))
                            for v, s, t in zip(rgba[:3], sl, tl))
                maximum = max(maximum, *(abs(v - old) for v, old in zip(rgb, rgba[:3])))
                pixels.append((*rgb, rgba[3]))
            local = Image.new("RGBA", (w, h)); local.putdata(pixels)
            result = staged.copy(); result.paste(local, (x, y)); result.info = dict(stable.info)
            correction, correction_metrics = _difference(staged, result)
            if ImageChops.multiply(correction, mask.point([255] + [0] * 255)).getbbox():
                raise WorkflowError("protection_failed", "Connection finishing changed pixels outside its local responsibility.")
            total_delta, total_metrics = _difference(stable, result)
            support = total_delta.point([0] + [255] * 255)
            original_effective = Image.open(verify_asset(self.root, input_version["effective_mask"])).convert("L")
            if ImageChops.multiply(support, original_effective.point([255] + [0] * 255)).getbbox():
                raise WorkflowError("protection_failed", "Connection finishing expanded the input's original responsibility.")
            patch = result.copy(); patch.putalpha(support)
            if Image.alpha_composite(stable, patch).tobytes() != result.tobytes():
                raise WorkflowError("protection_failed", "Connection output cannot replay from its stable base.")
            checks = {"outside_mask_rgba_exact": True, "alpha_preserved": True, "icc_preserved": True,
                      "geometry_unchanged": True, "frame_preserved": True, "nonopaque_rgba_exact": True}
            parameters = {"connection_finish": inspection_id, "input_version": input_version["id"],
                          "input_sha256": input_version["image"]["sha256"],
                          "mask_id": input_version.get("parameters", {}).get("mask_id"), "correction_mask_id": mask_id,
                          "strength": strength, "radius": radius, "max_shift": max_shift, "feather": feather,
                          "rect": record["rect"], "context_rect": record["context_rect"], "operation": "low_frequency_rgb_match"}
            version = self.project._add_version(result, "composite", "Bounded connection colour finishing",
                self.project._confirmed_plan(), checks, job_id=job["id"], candidate_id=candidate["id"],
                base_image=self.project._version()["image"], patch_image=image_asset(self.root, patch),
                effective_mask=image_asset(self.root, support), parameters=parameters)
            diagnostics = {**parameters, **checks, "maximum_actual_rgb_correction": maximum,
                           "correction_difference": correction_metrics, "total_source_difference": total_metrics,
                           "input_preserved_outside_connection": True, "texture_source": "staged_input",
                           "geometry_changed": False, "structure_repaired": False, "models_called": False,
                           "automatic_adoption": False, "visual_acceptance": "pending"}
            details = [{"id": "connection-context", "label": "Complete connection context", "rect": record["context_rect"], "role": "authorized_change"}]
            preflight = Registration(self.project)._preflight(version, self.project._version(), None, details)
            report = Quality(self.project)._make_report(version, self.project._version(), diagnostics=diagnostics)
            evidence = {"change_evidence_status": "available" if _evidence_fits(record["context_rect"]) else "context_too_large"}
            if _evidence_fits(record["context_rect"]):
                evidence["context_change"] = image_asset(self.root, correction.crop(_box(record["context_rect"])))
            finish = self._record("connection_finishes", {"id": identifier("connection-finish"), "created_at": now(),
                "inspection_id": inspection_id, "source_version": expected_version,
                "input_version": input_version["id"], "input_sha256": input_version["image"]["sha256"],
                "version_id": version["id"], "version_sha256": version["image"]["sha256"], "parameters": parameters,
                "correction_mask": image_asset(self.root, mask), "diagnostics": diagnostics,
                "context_output": image_asset(self.root, result.crop(_box(record["context_rect"]))), **evidence})
            self.project._event("connection_finish_staged", version_id=version["id"], inspection_id=inspection_id)
            self.project._save()
            public = copy.deepcopy(finish)
            public["context_output_path"] = str(verify_asset(self.root, finish["context_output"]))
            if "context_change" in finish:
                public["context_change_path"] = str(verify_asset(self.root, finish["context_change"]))
            return {"inspection": self._public(record), "finish": public, "version": self.project._public_version(version),
                    "diagnostics": diagnostics, "preflight": Registration(self.project)._public(preflight), "report": report}

    def connection_finish_state(self, expected_version):
        with project_lock(self.root):
            self._load(expected_version)
            records = []
            for record in self.project.data["connection_inspections"]:
                # The source field itself must be trusted before it can filter
                # records; otherwise changing it can silently hide an entry.
                self.project._verify_record("connection_inspections", record)
                if record["source_version"] == expected_version:
                    records.append(record)
            active_plan_id = self.project._confirmed_plan()["id"]
            current, unavailable = [], []
            for record in records:
                # Never hide a changed record or missing job as merely stale.
                job = self.project._find("jobs", record["job_id"])
                self.project._verify_record("jobs", job)
                if job["plan_id"] != active_plan_id:
                    self._historical_inspection(record, expected_version, active_plan_id)
                    unavailable.append({"id": record["id"], "status": "unavailable", "reason": "stale_plan",
                                        "message": "The inspection belongs to a different confirmed plan and cannot be previewed."})
                    continue
                self._inspection(record["id"], expected_version)
                current.append(self._public(record))
            return {"inspections": current, "unavailable_inspections": unavailable, "automatic_adoption": False}
