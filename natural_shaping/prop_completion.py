"""Complete a prop in temporary expanded context, crop to the stable frame.

The working generation canvas is a job, not an adopted image/version. Every
composite route keeps the preparation's intrinsic grip/original-prop protection.
"""

import copy
import inspect
import json
import math

from PIL import Image, ImageChops, ImageDraw, ImageMath

from .errors import WorkflowError
from .images import composite_patch, image_asset, load_image, number, size_pair
from .presets import recipe_id, text
from .quality import Quality, _overlay, _rect
from .retouch import Retouch, _maximum_difference
from .storage import digest, identifier, now, project_lock, safe_path, verify_asset, write_new
from .treatment import Treatment, _json, _plan_content


OPERATIONS = {"prop_prepare", "prop_state", "prop_candidate_preview", "prop_stage"}
MAX_EXPANSION = 2048
MAX_ANCHORS = 16
MAX_LOCAL_PARTS = 8
# Bound the total uncompressed native pixels and file count before allocating crops.
MAX_ANCHOR_VIEW_PIXELS = 512 * 512
MAX_ANCHOR_EVIDENCE_PIXELS = 4 * 1024 * 1024
MAX_ANCHOR_EVIDENCE_IMAGES = 96
ANCHOR_VIEW_COUNT = 6


def dispatch(request):
    from .project import Project
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS:
        raise WorkflowError("unknown_operation", "Unknown prop completion operation.")
    if not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply the project directory in 'project'.")
    method = getattr(PropCompletion(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)


def _anchors(value, size):
    if not isinstance(value, list) or not 1 <= len(value) <= MAX_ANCHORS:
        raise WorkflowError("prop_anchor_required", "Declare 1 to 16 native grip or original-prop protection anchors.")
    result, ids = [], set()
    for item in value:
        if not isinstance(item, dict) or set(item)-{"id", "label", "point", "radius", "rect"}:
            raise WorkflowError("invalid_argument", "A prop anchor supports id, label and either point/radius or rect.")
        key = recipe_id(item.get("id"))
        if key in ids or ("rect" in item) == ("point" in item):
            raise WorkflowError("invalid_argument", "Anchor ids must be distinct; choose a point or a rectangle.")
        ids.add(key)
        anchor = {"id": key, "label": text(item.get("label", key), "anchor label", 200)}
        if "rect" in item:
            if "radius" in item:
                raise WorkflowError("invalid_argument", "A rectangle anchor does not take radius.")
            anchor.update({"shape": "rect", "rect": _rect(item["rect"], size)})
        else:
            point = item["point"]
            if not isinstance(point, (list, tuple)) or len(point) != 2:
                raise WorkflowError("invalid_argument", "An anchor point must be native [x,y].")
            px = number(point[0], "anchor x", 0, size[0]-1)
            py = number(point[1], "anchor y", 0, size[1]-1)
            radius = item.get("radius", 4)
            if isinstance(radius, bool) or not isinstance(radius, int) or not 2 <= radius <= 128:
                raise WorkflowError("invalid_argument", "Point-anchor radius must be an integer from 2 to 128 native pixels.")
            cx, cy = round(px), round(py)
            rect = _rect([cx-radius, cy-radius, radius*2+1, radius*2+1], size)
            anchor.update({"shape": "ellipse", "point": [px, py], "sample_center": [cx, cy], "radius": radius, "rect": rect})
        result.append(anchor)
    return result


def _draw_protection(size, anchors, rectangles):
    image = Image.new("L", size, 0)
    draw = ImageDraw.Draw(image)
    for item in [*anchors, *rectangles]:
        x, y, w, h = item["rect"]
        getattr(draw, "ellipse" if item.get("shape") == "ellipse" else "rectangle")((x, y, x+w-1, y+h-1), fill=255)
    return image


class PropCompletion:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def _load(self, expected_version):
        base = Retouch(self.project)._load(expected_version)
        for collection in ("prop_completions", "prop_previews", "prop_stage_receipts", "quality_masks", "quality_reports", "quality_issues", "quality_presets"):
            self.project.data.setdefault(collection, [])
        return base

    def _record(self, collection, record):
        write_new(self.root / collection / (record["id"]+".json"), _json(record))
        self.project.data.setdefault(collection, []).append(record)
        return record

    def _treatment_protection(self, size):
        ancestors, version = set(), self.project._version()
        while version:
            if version["id"] in ancestors:
                raise WorkflowError("integrity_error", "Version lineage contains a cycle.")
            ancestors.add(version["id"])
            version = self.project._version(version["parent_id"]) if version["parent_id"] else None
        workflow = Treatment(self.project)
        for item in reversed(self.project.data.get("treatments", [])):
            if item["source_version"] not in ancestors:
                continue
            treatment = workflow._treatment(item["id"])
            workflow._confirmation(treatment, required=True)
            if treatment["native_size"] != list(size):
                raise WorkflowError("frame_changed", "Prepare prop protection against the current stable frame.")
            return ([copy.deepcopy(region) for objective in treatment["objectives"] for region in objective["protect"]],
                {"id": treatment["id"], "sha256": treatment["content_sha256"]})
        return [], None

    def _prop(self, job, expected_version):
        matches = [item for item in self.project.data.get("prop_completions", []) if item.get("job_id") == job["id"]]
        if len(matches) != 1:
            raise WorkflowError("invalid_prop_job", "A prop job needs one immutable preparation and intrinsic responsibility.")
        record = matches[0]
        self.project._verify_record("prop_completions", record)
        try:
            binding = json.loads(safe_path(self.root, "prop_bindings/"+job["id"]+".json").read_text(encoding="utf-8"))
        except (OSError, ValueError) as exc:
            raise WorkflowError("integrity_error", "The intrinsic prop job binding is missing or invalid.") from exc
        if binding != {"job_id": job["id"], "prop_id": record["id"], "prop_sha256": digest(_json(record))}:
            raise WorkflowError("integrity_error", "The immutable prop job binding changed.")
        self.project._verify_record("jobs", job)
        source = self.project._version(expected_version)
        self.project._integrity(source)
        plan = self.project._confirmed_plan()
        _, treatment_binding = self._treatment_protection((source["image"]["width"], source["image"]["height"]))
        if (job["base_version"] != expected_version or record["source_version"] != expected_version
                or record["source_sha256"] != source["image"]["sha256"] or job["base_sha256"] != record["source_sha256"]
                or record["project_id"] != self.project.data["project_id"] or job["plan_id"] != record["plan_id"]
                or plan["id"] != record["plan_id"] or digest(_json(_plan_content(plan))) != record["plan_sha256"]
                or record["source_image"] != source["image"]
                or record["stable_frame"] != {"origin": [0, 0], "size": [source["image"]["width"], source["image"]["height"]],
                    "version": expected_version, "sha256": source["image"]["sha256"]}
                or record["job_input_sha256"] != job["input_image"]["sha256"]
                or record["mapping"] != job["mapping"] or record["rect"] != job["rect"]):
            raise WorkflowError("stale_prop", "The prop job no longer matches its stable frame, source pixels or confirmed plan.")
        if treatment_binding != record.get("treatment_binding"):
            raise WorkflowError("stale_prop", "The source-based treatment changed after prop preparation; keep the newer protection by preparing a new prop job.")
        intrinsic = self.project._find("quality_masks", record["mask_id"])
        self.project._verify_record("quality_masks", intrinsic)
        if (intrinsic["job_id"] != job["id"] or intrinsic["base_version"] != expected_version
                or intrinsic["base_sha256"] != record["source_sha256"]
                or intrinsic["mask"] != record["intrinsic_mask"] or intrinsic["protection"] != record["intrinsic_protection"]):
            raise WorkflowError("integrity_error", "The prop's fixed responsibility or grip protection changed.")
        for asset in (job["input_image"], job["default_mask"], intrinsic["mask"], intrinsic["protection"], intrinsic["overlay"]):
            verify_asset(self.root, asset)
        return record, intrinsic

    def _job_intrinsic(self, job, expected_version):
        """Shared composition hook; caller owns the project lock and has reloaded.

        Generic jobs return None. A prop task always reuses its immutable fixed
        mask, even through a broader user mask or another composition surface.
        """
        matches = [item for item in self.project.data.get("prop_completions", []) if item.get("job_id") == job["id"]]
        marker = safe_path(self.root, "prop_bindings/"+job["id"]+".json")
        if not matches and not marker.exists():
            return None
        _, record = self._prop(job, expected_version)
        mask = load_image(verify_asset(self.root, record["mask"])).convert("L")
        protection = load_image(verify_asset(self.root, record["protection"])).convert("L")
        size = (self.project._version(expected_version)["image"]["width"], self.project._version(expected_version)["image"]["height"])
        if mask.size != size or protection.size != size:
            raise WorkflowError("mask_size_mismatch", "Intrinsic prop protection must match its stable frame.")
        return mask, protection

    def _require_generic_stage(self, job, expected_version):
        """Pixel-writing generic routes cannot skip prop preview and preflight."""
        if self._job_intrinsic(job, expected_version) is not None:
            raise WorkflowError("prop_stage_required",
                "This is a prepared prop job. Use prop_candidate_preview and prop_stage with the same candidate, mask, alignment and preview_id.")

    def _public(self, record):
        result = copy.deepcopy(record)
        result["input_annotation_path"] = str(verify_asset(self.root, record["input_annotation"]))
        result["job"] = self.project._public_job(self.project._find("jobs", record["job_id"]))
        result["mask"] = Quality(self.project)._mask_public(self.project._find("quality_masks", record["mask_id"]))
        return result

    def prop_state(self, expected_version, prop_id):
        """Read a complete prepared task; never regenerate, preview or repair records."""
        if not isinstance(prop_id, str) or not prop_id or len(prop_id) > 128:
            raise WorkflowError("invalid_argument", "Select a prepared prop identifier.")
        with project_lock(self.root):
            try:
                self.project._reload()
                self.project._expect(expected_version)
                status = self.project._status_locked()
                if not status["plan_authority_complete"]:
                    raise WorkflowError("integrity_error", "The treatment authority index is incomplete.")
                # All lookup collections must have unique identifiers. In
                # particular, _find must never silently select the first of
                # two conflicting jobs, masks, plans, versions or prop records.
                for name in ("versions", "plans", "jobs", "quality_masks", "prop_completions"):
                    items = self.project.data.get(name, [])
                    if not isinstance(items, list) or any(not isinstance(x, dict) or not isinstance(x.get("id"), str) or not x["id"] for x in items):
                        raise WorkflowError("integrity_error", "The " + name + " index is invalid.")
                    ids = [x["id"] for x in items]
                    if len(ids) != len(set(ids)):
                        raise WorkflowError("integrity_error", "The " + name + " index has duplicate identifiers.")
                props = self.project.data.get("prop_completions", [])
                jobs = [item.get("job_id") for item in props]
                if any(not isinstance(job, str) or not job for job in jobs) or len(jobs) != len(set(jobs)):
                    raise WorkflowError("integrity_error", "The prop-to-job index is invalid.")
                for directory, ids in (("prop_completions", {item["id"] for item in props}),
                                       ("prop_bindings", set(jobs))):
                    path = safe_path(self.root, directory)
                    if path.exists() and not path.is_dir():
                        raise WorkflowError("integrity_error", "A prop record directory is invalid.")
                    on_disk = {item.stem for item in path.glob("*.json")} if path.exists() else set()
                    if on_disk != ids:
                        raise WorkflowError("integrity_error", "A prop record is missing or unindexed.")
                record = next((item for item in props if item["id"] == prop_id), None)
                if record is None:
                    raise WorkflowError("not_found", "The prepared prop is not in the project index.")
                job = self.project._find("jobs", record["job_id"])
                record, mask = self._prop(job, expected_version)
                if record["id"] != prop_id:
                    raise WorkflowError("integrity_error", "The prop and job binding disagree.")
                public = self._public(record)
                return {"prop": public, "job": self.project._public_job(job),
                        "mask": Quality(self.project)._mask_public(mask), "prompt": record["prompt"]}
            except (KeyError, TypeError, ValueError) as exc:
                raise WorkflowError("integrity_error", "The prepared prop or its authority is incomplete.") from exc

    def prop_prepare(self, expected_version, rect, expansion, target_size=None, anchors=None, context_rect=None):
        if (not isinstance(expansion, (list, tuple)) or len(expansion) != 4
                or any(isinstance(v, bool) or not isinstance(v, int) or not 0 <= v <= MAX_EXPANSION for v in expansion)):
            raise WorkflowError("invalid_argument", "expansion must be [left,top,right,bottom], each 0 to 2048 native pixels.")
        with project_lock(self.root):
            base = self._load(expected_version)
            rect = _rect(rect, base.size)
            anchors = _anchors(anchors, base.size)
            context = _rect(context_rect, base.size) if context_rect is not None else [0, 0, *base.size]
            cx, cy, cw, ch = context
            if not (cx <= rect[0] and cy <= rect[1] and rect[0]+rect[2] <= cx+cw and rect[1]+rect[3] <= cy+ch):
                raise WorkflowError("invalid_prop_context", "The context rectangle must contain the complete repair rectangle.")
            protected_regions, treatment_binding = self._treatment_protection(base.size)
            protection = _draw_protection(base.size, anchors, protected_regions)
            allowed = Image.new("L", base.size, 0)
            x, y, w, h = rect
            ImageDraw.Draw(allowed).rectangle((x, y, x+w-1, y+h-1), fill=255)
            allowed = ImageChops.multiply(ImageChops.subtract(allowed, protection), base.getchannel("A").point([0]*255+[255]))
            if not allowed.getbbox():
                raise WorkflowError("empty_mask", "Anchors and hard protection cover the entire proposed prop repair.")
            left, top, right, bottom = expansion
            context_size = size_pair([cw+left+right, ch+top+bottom], "temporary expanded context")
            origin = [cx-left, cy-top]
            if any(not (origin[0] <= a["rect"][0] and origin[1] <= a["rect"][1]
                    and a["rect"][0]+a["rect"][2] <= origin[0]+context_size[0]
                    and a["rect"][1]+a["rect"][3] <= origin[1]+context_size[1]) for a in anchors):
                raise WorkflowError("invalid_prop_context", "Include every preserved grip/prop anchor in the expanded context.")
            target = size_pair(target_size or context_size, "target_size")
            if abs(target[0]*context_size[1]-target[1]*context_size[0]) > max(context_size):
                raise WorkflowError("aspect_ratio_mismatch", "Generation target_size must match the actual temporary expanded context aspect ratio.")
            padding = [x-origin[0], y-origin[1], origin[0]+context_size[0]-x-w, origin[1]+context_size[1]-y-h]
            if max(padding) > 4096:
                raise WorkflowError("prop_context_too_large", "This temporary context exceeds the existing 4096px per-side job padding budget.")
            source, plan = self.project._version(), self.project._confirmed_plan()
            job = self.project._prepare_patch_locked(rect, padding, list(target))
            mask = {"id": identifier("mask"), "job_id": job["id"], "base_version": expected_version,
                "base_sha256": source["image"]["sha256"], "created_at": now(), "width": base.width, "height": base.height,
                "base_mask": "default", "strokes": [], "regions": [{"mode": "protect", "shape": a["shape"], "rect": a["rect"]} for a in anchors]
                    + [{"mode": "protect", "shape": "rect", "rect": a["rect"]} for a in protected_regions],
                "mask": image_asset(self.root, allowed), "protection": image_asset(self.root, protection),
                "overlay": image_asset(self.root, _overlay(base, allowed, protection)),
                "protection_wins": True, "editable_bbox": allowed.getbbox(), "prop_intrinsic": True}
            self._record("quality_masks", mask)
            expanded_input = load_image(verify_asset(self.root, job["input_image"]))
            annotation = self._annotation(expanded_input, base.size, job["mapping"]["origin"], job["mapping"]["input_size"])
            prompt = ("Complete the photographed prop coherently in this temporary expanded input. "
                "Use the extra canvas to resolve its whole silhouette, axis, opposite faces and attachments before natural cropping. "
                "The final photograph remains the existing stable frame; the generated full prop may naturally leave that frame. "
                "Preserve the recognizable person, makeup, body, hands, grip, costume and background. "
                "Only the explicitly damaged prop responsibility will be adopted; no whole-image redesign. "
                f"Stable-frame bounds in expanded native context: {[-origin[0],-origin[1],base.width,base.height]}. "
                f"Repair responsibility in expanded native context: {[x-origin[0],y-origin[1],w,h]}. "
                f"Native context size: {list(context_size)}; supplied generation input size: {list(target)}. "
                "Preserved native anchors: " + "; ".join(a["label"]+" "+str(a["rect"]) for a in anchors)
                + ". Anchor rectangles use stable-frame coordinates, offset them by the stable-frame bounds above. "
                "Do not add annotations, frames, labels or comparison panels. Return exactly the supplied input aspect ratio.")
            record = {"id": identifier("prop"), "created_at": now(), "project_id": self.project.data["project_id"],
                "source_version": expected_version, "source_sha256": source["image"]["sha256"], "source_image": source["image"],
                "stable_frame": {"origin": [0, 0], "size": list(base.size), "version": expected_version, "sha256": source["image"]["sha256"]},
                "plan_id": plan["id"], "plan_sha256": digest(_json(_plan_content(plan))), "job_id": job["id"],
                "job_input_sha256": job["input_image"]["sha256"], "rect": rect, "expansion": list(expansion),
                "context_rect": context,
                "mapping": copy.deepcopy(job["mapping"]), "mask_id": mask["id"], "intrinsic_mask": mask["mask"],
                "intrinsic_protection": mask["protection"], "anchors": anchors, "protected_regions": protected_regions,
                "treatment_binding": treatment_binding,
                "input_annotation": image_asset(self.root, annotation), "prompt": prompt,
                "generation_queue": "existing", "generation_started": False, "frame_changed": False,
                "automatic_adoption": False, "user_acceptance": "pending", "training_authorized": False}
            self._record("prop_completions", record)
            write_new(self.root / "prop_bindings" / (job["id"]+".json"),
                _json({"job_id": job["id"], "prop_id": record["id"], "prop_sha256": digest(_json(record))}))
            self.project._event("prop_prepared", prop_id=record["id"], job_id=job["id"], source_version=expected_version)
            self.project._save()
            return {"prop": self._public(record), "job": self.project._public_job(job), "mask": Quality(self.project)._mask_public(mask), "prompt": prompt}

    @staticmethod
    def _annotation(image, stable_size, origin, native_context, transform=None):
        overlay = image.copy()
        sx, sy = overlay.width/native_context[0], overlay.height/native_context[1]
        left, top = -origin[0], -origin[1]
        draw = ImageDraw.Draw(overlay)
        points = [(left, top), (left+stable_size[0]-1, top), (left+stable_size[0]-1, top+stable_size[1]-1), (left, top+stable_size[1]-1)]
        if transform is not None:
            from .registration import _matrix
            a, b, tx, ty = _matrix(transform)
            denominator = a*a+b*b
            points = [((a*(x-tx)+b*(y-ty))/denominator, (-b*(x-tx)+a*(y-ty))/denominator) for x,y in points]
        points = [(x*sx, y*sy) for x,y in points]
        draw.line(points+[points[0]], fill=(30, 235, 150, 255), width=max(1, round(min(sx, sy)*3)))
        if overlay.height > 720 or overlay.width > 1600:
            scale = min(720/overlay.height, 1600/overlay.width)
            overlay = overlay.resize((max(1, round(overlay.width*scale)), max(1, round(overlay.height*scale))), Image.Resampling.LANCZOS)
        overlay.info = dict(image.info)
        return overlay

    def _binding(self, job_id, candidate_id, expected_version, mask_id=None):
        from .registration import Registration
        job = self.project._find("jobs", job_id)
        prop, intrinsic = self._prop(job, expected_version)
        candidate = self.project._find("candidates", candidate_id)
        self.project._verify_record("candidates", candidate)
        if candidate["job_id"] != job_id:
            raise WorkflowError("wrong_prop_candidate", "Choose the expanded candidate generated for this exact prop job.")
        values = Registration(self.project)._binding(candidate_id, expected_version, mask_id or intrinsic["id"])
        candidate, bound_job, base, image, allowed, protection, _ = values
        if bound_job["id"] != job_id:
            raise WorkflowError("wrong_prop_candidate", "Choose the expanded candidate generated for this exact prop job.")
        iw, ih = job["mapping"]["input_size"]
        if abs(image.width*ih-image.height*iw) > max(iw, ih):
            raise WorkflowError("aspect_ratio_mismatch", "The expanded candidate does not match its actual prepared input aspect ratio.")
        return prop, intrinsic, candidate, job, base, image, allowed, protection

    def _local_parts(self, value, job, base, intrinsic, mapped, coverage):
        """Deform independent donor parts; the stable source is never sampled by a warp."""
        from .geometry import KERNEL_GRADIENT, MAX_DRAGS, MAX_GRADIENT, _controls, _field, _kernel, _mesh, _solve
        if value is None:
            value = []
        if not isinstance(value, list) or len(value) > MAX_LOCAL_PARTS:
            raise WorkflowError("invalid_argument", "local_parts must contain at most eight explicit donor parts.")
        if not value:
            return mapped, coverage, {"recipe": [], "diagnostics": [], "overlay": None}
        ox, oy = job["mapping"]["origin"]
        width, height = mapped.size
        fixed = load_image(verify_asset(self.root, intrinsic["mask"])).convert("L")
        recipe, diagnostics, blends, ids = [], [], [], set()
        union = Image.new("L", base.size)
        any_movement = False
        for item in value:
            if not isinstance(item, dict) or set(item)-{"id", "mask_id", "drags", "strength"}:
                raise WorkflowError("invalid_argument", "A local part supports id, mask_id, drags and optional strength.")
            key = recipe_id(item.get("id"))
            if key in ids:
                raise WorkflowError("invalid_argument", "Local part identifiers must be distinct.")
            ids.add(key)
            mask_record = self.project._find("quality_masks", item.get("mask_id"))
            self.project._verify_record("quality_masks", mask_record)
            if (mask_record["job_id"] != job["id"] or mask_record["base_version"] != job["base_version"]
                    or mask_record["base_sha256"] != job["base_sha256"]):
                raise WorkflowError("stale_mask", "Every local part mask must belong to this exact prop job and stable source.")
            for asset in (mask_record["mask"], mask_record["protection"], mask_record["overlay"]):
                verify_asset(self.root, asset)
            mask = load_image(verify_asset(self.root, mask_record["mask"])).convert("L")
            protected = load_image(verify_asset(self.root, mask_record["protection"])).convert("L")
            if mask.size != base.size or protected.size != base.size:
                raise WorkflowError("mask_size_mismatch", "A local part mask must match the stable frame.")
            if ImageChops.subtract(mask, fixed).getbbox():
                raise WorkflowError("invalid_prop_part_mask", "A local part cannot exceed the intrinsic prop responsibility or protected grip.")
            mask = ImageChops.multiply(mask, ImageChops.invert(protected))
            if not mask.getbbox():
                raise WorkflowError("empty_mask", "The local part has no editable pixels.")
            overlap_bbox = ImageChops.multiply(union, mask).getbbox()
            union = ImageChops.lighter(union, mask)
            strength = number(item.get("strength", 1), "local part strength", 0, 1)
            raw = item.get("drags")
            if not isinstance(raw, list) or not 1 <= len(raw) <= MAX_DRAGS:
                raise WorkflowError("invalid_argument", "Each local part requires one to twenty-four explicit donor controls.")
            native = []
            for drag in raw:
                if not isinstance(drag, dict) or set(drag)-{"id", "label", "source", "target", "radius"}:
                    raise WorkflowError("invalid_argument", "A donor control supports id, label, source, target and radius.")
                normalized = dict(drag)
                for name in ("source", "target"):
                    point = drag.get(name)
                    if not isinstance(point, (list, tuple)) or len(point) != 2:
                        raise WorkflowError("invalid_argument", "Donor control points use stable native [x,y] coordinates.")
                    normalized[name] = [number(point[0], "donor x", ox, ox+width-1),
                                        number(point[1], "donor y", oy, oy+height-1)]
                normalized["radius"] = number(drag.get("radius", 64), "donor radius", 8, 2048)
                native.append(normalized)
            # A transparent working margin lets the existing finite-support field
            # reach a context edge. It contributes no new generated coverage.
            pad = max(0, math.ceil(max(max(d["radius"]-(d["source"][0]-ox),
                d["radius"]-(width-1-d["source"][0]+ox), d["radius"]-(d["source"][1]-oy),
                d["radius"]-(height-1-d["source"][1]+oy)) for d in native)))+2
            padded_size = size_pair([width+pad*2, height+pad*2], "local donor working canvas")
            context_drags = [{**d, "source": [d["source"][0]-ox+pad, d["source"][1]-oy+pad],
                "target": [d["target"][0]-ox+pad, d["target"][1]-oy+pad]} for d in native]
            controls = _controls(context_drags, padded_size, strength)
            for normalized, control in zip(native, controls):
                normalized.update({"id": control["id"], "label": control["label"]})
            coefficients = _solve([[_kernel(*d["source"], b) for b in controls] for d in controls],
                [[d["effective_target"][axis]-d["source"][axis] for axis in range(2)] for d in controls])
            gradient = sum(KERNEL_GRADIENT*math.hypot(*c)/d["radius"] for d,c in zip(controls, coefficients))
            if not math.isfinite(gradient) or gradient > MAX_GRADIENT+1e-10:
                raise WorkflowError("unsafe_geometry", "The local donor field exceeds the conservative no-fold gradient bound.")
            context_mask = mask.crop((ox, oy, ox+width, oy+height))
            moved = any(any(c) for c in coefficients)
            part_image, part_coverage, residual = mapped, coverage, 0.0
            if moved:
                any_movement = True
                support = Image.new("L", padded_size)
                support.paste(context_mask.point([0]+[255]*255), (pad, pad))
                mesh, residual = _mesh(padded_size, controls, coefficients, support)
                donor = Image.new("RGBA", padded_size)
                donor.paste(mapped, (pad, pad))
                valid = Image.new("L", padded_size)
                valid.paste(coverage, (pad, pad))
                box = (pad, pad, pad+width, pad+height)
                part_image = donor.transform(padded_size, Image.Transform.MESH, mesh,
                    Image.Resampling.BICUBIC, fillcolor=(0, 0, 0, 0)).crop(box)
                part_coverage = valid.transform(padded_size, Image.Transform.MESH, mesh,
                    Image.Resampling.BILINEAR, fillcolor=0).crop(box)
            blends.append((context_mask, part_image, part_coverage))
            recipe.append({"id": key, "mask_id": mask_record["id"], "strength": strength, "drags": native})
            diagnostics.append({"id": key, "mask_bbox": list(mask.getbbox()), "gradient_bound": gradient,
                "mask_sha256": mask_record["mask"]["sha256"], "protection_sha256": mask_record["protection"]["sha256"],
                "overlap_with_previous_bbox": list(overlap_bbox) if overlap_bbox else None,
                "overlap_policy": "normalized_mask_weights_from_same_aligned_donor", "source_warped": False,
                "inverse_mesh_residual_px": residual, "working_padding": pad,
                "max_displacement_bound": sum(math.hypot(*c) for c in coefficients),
                "control_residuals_px": [math.hypot(d["source"][0]+_field(*d["source"],controls,coefficients)[0]-d["effective_target"][0],
                    d["source"][1]+_field(*d["source"],controls,coefficients)[1]-d["effective_target"][1]) for d in controls]})
        # All parts sample the same aligned donor. Original mask weight below
        # 255 remains identity. Normalize among valid donors, so transparent
        # working padding never darkens an overlapping part with real coverage.
        if any_movement:
            total = Image.new("F", mapped.size)
            for mask, _, _ in blends:
                total = ImageMath.lambda_eval(lambda e: e["a"]+e["b"], a=total, b=mask.convert("F"))
            remainder = ImageMath.lambda_eval(lambda e: e["max"](255-e["a"],0), a=total)
            weights, total_valid = [], Image.new("F", mapped.size)
            for mask, part, valid in [(remainder,mapped,coverage), *blends]:
                weight = ImageMath.lambda_eval(lambda e: e["m"]*e["v"]*e["a"]/(255*255),
                    m=mask.convert("F"),v=valid.convert("F"),a=part.getchannel("A").convert("F"))
                weights.append((weight,part,valid))
                total_valid = ImageMath.lambda_eval(lambda e: e["a"]+e["b"],a=total_valid,b=weight)
            denominator = ImageMath.lambda_eval(lambda e: e["max"](e["a"],1e-12), a=total_valid)
            def mix(index=None):
                accumulator = Image.new("F", mapped.size)
                for weight, part, valid in weights:
                    sample = valid if index is None else part.getchannel(index)
                    accumulator = ImageMath.lambda_eval(lambda e: e["a"]+e["b"]*e["c"],
                        a=accumulator, b=sample.convert("F"), c=weight)
                return ImageMath.lambda_eval(lambda e: e["convert"](e["a"]/e["b"]+.5,"L"), a=accumulator, b=denominator)
            active = union.crop((ox,oy,ox+width,oy+height)).point([0]+[255]*255)
            mixed = Image.merge("RGBA", tuple(mix(c) for c in "RGBA"))
            mixed_coverage = mix()
            mapped = Image.composite(mixed,mapped,active)
            coverage = Image.composite(mixed_coverage,coverage,active)
        overlay = _overlay(base, union, load_image(verify_asset(self.root, intrinsic["protection"])).convert("L"))
        draw = ImageDraw.Draw(overlay)
        for part in recipe:
            for control in part["drags"]:
                sx,sy = control["source"]
                tx,ty = [s+(t-s)*part["strength"] for s,t in zip(control["source"],control["target"])]
                draw.line((sx,sy,tx,ty), fill=(255,190,40,255), width=2)
                for x,y,color in ((sx,sy,(255,190,40,255)),(tx,ty,(30,240,130,255))):
                    draw.ellipse((x-3,y-3,x+3,y+3), outline=color, width=2)
                draw.text((tx+5,ty+3), part["id"], fill=(255,255,255,255))
        overlay.info = dict(base.info)
        mapped.info = dict(base.info)
        return mapped, coverage, {"recipe": recipe, "diagnostics": diagnostics, "overlay": overlay,
            "overlap_policy": "normalized_mask_weights_from_same_aligned_donor", "source_warped": False}

    def _preview_assets(self, prop, job, base, image, mapped, allowed, staged=None, transform=None, local=None):
        left, top = -job["mapping"]["origin"][0], -job["mapping"]["origin"][1]
        crop = mapped.crop((left, top, left+base.width, top+base.height))
        crop.info = dict(base.info)
        if staged is None:
            staged, _, _, _ = composite_patch(base, mapped, job, allowed)
        annotation = self._annotation(image, base.size, job["mapping"]["origin"], job["mapping"]["input_size"], transform)
        assets = {"expanded_candidate": image_asset(self.root, image), "expanded_annotation": image_asset(self.root, annotation),
            "stable_frame_crop": image_asset(self.root, crop), "masked_preview": image_asset(self.root, staged)}
        if local and local["overlay"] is not None:
            assets["local_parts_overlay"] = image_asset(self.root, local["overlay"])
        return {key: {**asset, "image_path": str(verify_asset(self.root, asset))} for key, asset in assets.items()}

    def _render(self, job_id, candidate_id, expected_version, mask_id, alignment_id, local_parts=None):
        from .registration import Registration, _warp
        prop, intrinsic, candidate, job, base, image, allowed, protection = self._binding(job_id, candidate_id, expected_version, mask_id)
        resolved_mask_id = mask_id or intrinsic["id"]
        registration = None
        coverage = Image.new("L", tuple(job["mapping"]["input_size"]), 255)
        if alignment_id is not None:
            registration, _ = Registration(self.project)._registration(alignment_id, expected_version)
            if registration["candidate_id"] != candidate_id or registration["job_id"] != job["id"]:
                raise WorkflowError("wrong_prop_alignment", "This alignment belongs to another prop candidate or job.")
            if not registration["applicable"]:
                raise WorkflowError("registration_not_applicable", "Use a bounded valid explicit prop alignment.")
            mapped, coverage = _warp(image, tuple(job["mapping"]["input_size"]), registration["transform"])
            allowed = ImageChops.multiply(allowed, load_image(verify_asset(self.root, registration["allowed_mask"])).convert("L"))
        else:
            mapped = image.resize(tuple(job["mapping"]["input_size"]), Image.Resampling.LANCZOS) if list(image.size) != job["mapping"]["input_size"] else image.copy()
        mapped.info = dict(base.info)
        mapped, coverage, local = self._local_parts(local_parts, job, base, intrinsic, mapped, coverage)
        native_coverage = Image.new("L", base.size, 0)
        native_coverage.paste(coverage, tuple(job["mapping"]["origin"]))
        allowed = ImageChops.multiply(allowed, native_coverage)
        result, patch, effective, checks = composite_patch(base, mapped, job, allowed)
        mask = self.project._find("quality_masks", resolved_mask_id)
        fingerprint_data = {"renderer": "prop-v2", "source_version": expected_version,
            "source_sha256": prop["source_sha256"], "frame": prop["stable_frame"], "job_id": job_id,
            "job_input_sha256": job["input_image"]["sha256"], "candidate_id": candidate_id,
            "candidate_sha256": candidate["image"]["sha256"], "mask_id": resolved_mask_id,
            "mask_sha256": mask["mask"]["sha256"], "protection_sha256": mask["protection"]["sha256"],
            "alignment_id": alignment_id, "alignment_sha256": digest(_json(registration)) if registration else None}
        if local["recipe"]:
            fingerprint_data.update({"renderer": "prop-v3-local-parts", "local_parts": local["recipe"],
                "local_part_masks": [{"id": p["id"], "mask_sha256": p["mask_sha256"],
                    "protection_sha256": p["protection_sha256"]} for p in local["diagnostics"]]})
        fingerprint = digest(_json(fingerprint_data))
        return prop, intrinsic, candidate, job, base, image, allowed, protection, mapped, result, patch, effective, checks, registration, fingerprint, local, native_coverage

    @staticmethod
    def _anchor_evidence_plan(anchors, size, fingerprint):
        """Evaluate the complete evidence set before creating any images."""
        boxes = []
        for anchor in anchors:
            x, y, w, h = anchor["rect"]
            boxes.append((max(0, x-24), max(0, y-24), min(size[0], x+w+24), min(size[1], y+h+24)))
        pixels = [(right-left)*(bottom-top) for left, top, right, bottom in boxes]
        requested = {"anchor_count": len(boxes), "image_count": len(boxes)*ANCHOR_VIEW_COUNT,
            "total_pixels": sum(pixels)*ANCHOR_VIEW_COUNT, "largest_view_pixels": max(pixels, default=0)}
        limits = {"image_count": MAX_ANCHOR_EVIDENCE_IMAGES, "total_pixels": MAX_ANCHOR_EVIDENCE_PIXELS,
            "view_pixels": MAX_ANCHOR_VIEW_PIXELS}
        reasons = []
        if requested["largest_view_pixels"] > limits["view_pixels"]:
            reasons.append("view_pixels_exceeded")
        if requested["total_pixels"] > limits["total_pixels"]:
            reasons.append("total_pixels_exceeded")
        if requested["image_count"] > limits["image_count"]:
            reasons.append("image_count_exceeded")
        status = {"state": "not_generated_budget_exceeded" if reasons else "complete",
            "message": ("Anchor evidence was not generated because its complete native views exceed the resource budget; inspect the original preview manually."
                if reasons else "All anchor views are available for human review."),
            "reason_codes": reasons, "requested": requested, "limits": limits,
            "parameter_fingerprint": fingerprint, "review": "human_required"}
        return boxes, status

    def _anchor_preview_evidence(self, prop, job, base, mapped, result, coverage, protection, patch, fingerprint):
        """Native donor evidence for people; all-or-none, with bounded allocations."""
        boxes, status = self._anchor_evidence_plan(prop["anchors"], base.size, fingerprint)
        if status["state"] != "complete":
            return {}, [], status
        ox, oy = job["mapping"]["origin"]
        # Extract alpha once per preview, never once per anchor.
        contribution = patch.getchannel("A")
        assets, evidence = {}, []
        for index, (anchor, box) in enumerate(zip(prop["anchors"], boxes)):
            left, top, right, bottom = box
            views = {"source": base, "mapped_donor": mapped, "coverage": coverage,
                "protection": protection, "contribution_alpha": contribution, "masked_preview": result}
            keys = {}
            for name, image in views.items():
                key = "anchor_%d_%s" % (index, name)
                crop_box = (left-ox, top-oy, right-ox, bottom-oy) if name == "mapped_donor" else box
                crop = image.crop(crop_box)
                if name in ("source", "mapped_donor", "masked_preview"):
                    crop.info = dict(base.info)
                asset = image_asset(self.root, crop)
                assets[key] = {**asset, "image_path": str(verify_asset(self.root, asset))}
                keys[name] = key
            evidence.append({"id": anchor["id"], "label": anchor["label"], "anchor_rect": anchor["rect"],
                "view_rect": [left, top, right-left, bottom-top], "assets": keys,
                "parameter_fingerprint": fingerprint, "review": "human_required"})
        return assets, evidence, status

    def prop_candidate_preview(self, job_id, candidate_id, expected_version, mask_id=None, alignment_id=None, local_parts=None):
        if mask_id is not None and (not isinstance(mask_id, str) or not mask_id):
            raise WorkflowError("invalid_argument", "Select a saved mask identifier.")
        if alignment_id is not None and (not isinstance(alignment_id, str) or not alignment_id):
            raise WorkflowError("invalid_argument", "Select a saved alignment identifier.")
        with project_lock(self.root):
            self._load(expected_version)
            prop, intrinsic, candidate, job, base, image, allowed, protection, mapped, result, patch, _, _, registration, fingerprint, local, coverage = self._render(job_id, candidate_id, expected_version, mask_id, alignment_id, local_parts)
            assets = self._preview_assets(prop, job, base, image, mapped, allowed, result, registration["transform"] if registration else None, local)
            anchor_assets, anchor_evidence, anchor_evidence_status = self._anchor_preview_evidence(prop, job, base, mapped, result, coverage, protection, patch, fingerprint)
            assets.update(anchor_assets)
            record = {"id": identifier("prop-preview"), "created_at": now(), "prop_id": prop["id"], "job_id": job_id,
                "candidate_id": candidate_id, "candidate_sha256": candidate["image"]["sha256"], "source_version": expected_version,
                "source_sha256": prop["source_sha256"], "stable_frame": prop["stable_frame"], "assets": {k:{a:b for a,b in v.items() if a != "image_path"} for k,v in assets.items()},
                "mask_id": mask_id or intrinsic["id"], "alignment_id": alignment_id, "parameter_fingerprint": fingerprint,
                "local_parts": local["recipe"], "local_parts_diagnostics": local["diagnostics"],
                "anchor_evidence": anchor_evidence, "anchor_evidence_status": anchor_evidence_status, "anchor_review": "human_required",
                "frame_changed": False, "pixels_staged": False, "visual_acceptance": "pending", "automatic_adoption": False}
            self._record("prop_previews", record)
            self.project._save()
            return {"prop": self._public(prop), "preview": record, "assets": assets, "anchor_evidence": anchor_evidence, "anchor_evidence_status": anchor_evidence_status,
                "local_parts": local["recipe"], "local_parts_diagnostics": local["diagnostics"]}

    def prop_stage(self, candidate_id, expected_version, mask_id, alignment_id=None, preview_id=None, local_parts=None):
        if not isinstance(mask_id, str) or not mask_id:
            raise WorkflowError("invalid_argument", "Choose a saved responsibility mask id, never an arbitrary mask path.")
        if alignment_id is not None and (not isinstance(alignment_id, str) or not alignment_id):
            raise WorkflowError("invalid_argument", "alignment_id must identify an explicitly saved registration.")
        with project_lock(self.root):
            self._load(expected_version)
            candidate = self.project._find("candidates", candidate_id)
            prop, intrinsic, candidate, job, base, image, allowed, protection, mapped, result, patch, effective, checks, registration, fingerprint, local, _ = self._render(candidate["job_id"], candidate_id, expected_version, mask_id, alignment_id, local_parts)
            previews = [item for item in self.project.data["prop_previews"] if item.get("parameter_fingerprint") == fingerprint]
            if preview_id is not None:
                previews = [item for item in previews if item["id"] == preview_id]
            if not previews:
                raise WorkflowError("prop_preview_required", "Prepare and actually inspect the exact candidate, mask and alignment preview before staging.")
            preview = previews[-1]
            self.project._verify_record("prop_previews", preview)
            for asset in preview["assets"].values():
                verify_asset(self.root, asset)
            if image_asset(self.root, result)["sha256"] != preview["assets"]["masked_preview"]["sha256"]:
                raise WorkflowError("stale_evidence", "The actual staged pixels differ from the bound preview; refresh and inspect the preview.")
            if not effective.getbbox():
                raise WorkflowError("empty_mask", "No supported candidate remains inside the prop responsibility.")
            difference = _maximum_difference(base, result)
            if (result.size != base.size or result.getchannel("A").tobytes() != base.getchannel("A").tobytes()
                    or result.info.get("icc_profile") != base.info.get("icc_profile")
                    or ImageChops.multiply(difference, protection).getbbox()):
                raise WorkflowError("protection_failed", "Prop completion changed the stable frame, alpha, ICC or original grip anchors.")
            assets = self._preview_assets(prop, job, base, image, mapped, effective, result, registration["transform"] if registration else None, local)
            source = self.project._version()
            parameters = {"prop_completion": prop["id"], "source_version": expected_version,
                "source_sha256": source["image"]["sha256"], "stable_frame": prop["stable_frame"],
                "mask_id": mask_id, "intrinsic_mask_id": intrinsic["id"], "alignment_id": alignment_id,
                "registration_id": alignment_id, "temporary_mapping": job["mapping"],
                "preview_id": preview["id"], "parameter_fingerprint": fingerprint,
                "local_parts": local["recipe"], "local_parts_diagnostics": local["diagnostics"],
                "crop_policy": "complete_in_expanded_context_then_crop_to_exact_stable_frame", "frame_changed": False}
            checks.update({"alpha_preserved": True, "icc_preserved": True, "stable_frame_preserved": True, "prop_anchor_rgba_exact": True})
            version = self.project._add_version(result, "composite", "Expanded prop completion cropped to stable frame",
                self.project._confirmed_plan(), checks, job_id=job["id"], candidate_id=candidate_id, parameters=parameters,
                base_image=source["image"], patch_image=image_asset(self.root, patch), effective_mask=image_asset(self.root, effective))
            diagnostics = {"operation": "prop_completion", **parameters, "source_canvas": [0, 0, *base.size],
                "temporary_context_size": job["mapping"]["input_size"], "expanded_candidate_size": list(image.size),
                "anchors": prop["anchors"], "prop_anchor_rgba_exact": True, "alpha_preserved": True, "icc_preserved": True,
                "outside_mask_rgba_exact": checks["outside_mask_rgba_exact"], "changed_bbox": difference.getbbox(),
                "visual_acceptance": "pending", "automatic_adoption": False, "training_authorized": False}
            report = Quality(self.project)._make_report(version, source, diagnostics=diagnostics)
            from .registration import Registration, _detail_metrics
            reg_flow = Registration(self.project)
            self.project.data.setdefault("registration_preflights", [])
            details = [{"id": a["id"], "label": a["label"], "rect": a["rect"], "role": "preserve"} for a in prop["anchors"]]
            preflight = reg_flow._preflight(version, source, registration, details)
            left, top = -job["mapping"]["origin"][0], -job["mapping"]["origin"][1]
            raw = mapped.crop((left, top, left+base.width, top+base.height))
            anchor_evidence = []
            for anchor in prop["anchors"]:
                x, y, w, h = anchor["rect"]
                box = (x, y, x+w, y+h)
                before, after = base.crop(box), raw.crop(box)
                metrics = _detail_metrics(before, after, True)
                evidence = {"id": anchor["id"], "rect": anchor["rect"], "label": anchor["label"], "metrics": metrics,
                    "before": image_asset(self.root, before), "raw_candidate": image_asset(self.root, after),
                    "state": "review_required" if metrics["mean_abs_rgb_change"] >= 5 else "inspect_connection"}
                anchor_evidence.append(evidence)
            receipt = {"id": identifier("prop-stage"), "created_at": now(), "version_id": version["id"],
                "version_sha256": version["image"]["sha256"], "source_version": expected_version,
                "source_sha256": prop["source_sha256"], "candidate_id": candidate_id,
                "preview_id": preview["id"], "parameter_fingerprint": fingerprint, "preflight_id": preflight["id"],
                "local_parts": local["recipe"],
                "raw_anchor_evidence": anchor_evidence, "visual_acceptance": "pending", "automatic_adoption": False}
            self._record("prop_stage_receipts", receipt)
            version["risks"].append({"id": "prop-preflight-"+version["id"], "label": "道具锚点与回裁接缝需原尺寸复核", "state": "pending", "preflight_id": preflight["id"], "receipt_id": receipt["id"]})
            self.project._event("prop_staged", prop_id=prop["id"], candidate_id=candidate_id, version_id=version["id"])
            self.project._save()
            return {"version": self.project._public_version(version), "report": report,
                "diagnostics": diagnostics, "assets": assets, "mask_id": mask_id,
                "local_parts": local["recipe"], "local_parts_diagnostics": local["diagnostics"],
                "preflight": reg_flow._public(preflight), "prop_stage_receipt": receipt}
