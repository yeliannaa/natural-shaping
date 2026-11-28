"""Execute confirmed responsibilities without implicit adoption or model fallback.

Preparation creates immutable jobs, masks and prompts. Native previews and model
composites remain staged versions; existing queue lanes retain game priority.
"""

import copy
import inspect
import json
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw

from .errors import WorkflowError
from .images import composite_patch, image_asset, load_image, number, size_pair
from .quality import Quality, _overlay, _paint
from .retouch import Retouch, _parameters, _tone
from .storage import digest, identifier, now, project_lock, verify_asset, write_new
from .task_recipes import CONDITIONS, normalize_conditions, select_recipes
from .treatment import Treatment, _box, _context, _union
from .aesthetic_context import reference_images, reference_selections, reference_prompt, reference_manifest


OPERATIONS = {"execution_recipes", "execution_prepare", "execution_preview", "execution_submit",
              "execution_stage", "execution_state", "execution_reference_options"}
COLLECTIONS = ("executions", "execution_actions")


def _json(value):
    return (json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")


def dispatch(request):
    from .project import Project
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS:
        raise WorkflowError("unknown_operation", "Unknown execution operation.")
    if not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply the project directory in 'project'.")
    method = getattr(Execution(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)


def _input_rect(rect, job):
    ox, oy = job["mapping"]["origin"]
    iw, ih = job["mapping"]["input_size"]
    tw, th = job["target_size"]
    return [round((rect[0] - ox) * tw / iw, 2), round((rect[1] - oy) * th / ih, 2),
            round(rect[2] * tw / iw, 2), round(rect[3] * th / ih, 2)]


def _prompt(treatment, objective, job, recipe, protection):
    lines = ["Edit this supplied photograph according to the confirmed source-based plan.",
        "Style: " + treatment["style"] + ". Preserve the recognizable person and credible anatomy, costume and props.",
        "All confirmed objectives (context only; this task may edit only its own responsibility):"]
    for item in treatment["objectives"]:
        lines.append(f"- {item['id']} ({item['kind']}): {item['target']} Acceptance: {item['acceptance']}")
        for linked in item["linked"]:
            lines.append(f"  Linked relationship: {linked['label']}; native rectangle {linked['rect']}; input rectangle {_input_rect(linked['rect'], job)}.")
    lines.extend(["Current task: " + objective["id"] + ": " + objective["target"],
        "Editable rectangle in this supplied input [x,y,width,height]: " + str(_input_rect(objective["rect"], job)) + ".",
        "The rest of the input is complete structural and lighting context, not permission to replace it.",
        "Recipe guidance: " + recipe["guidance"],
        "Declared matching conditions: " + " / ".join(recipe.get("condition_guidance", [])),
        "Acceptance for this task: " + objective["acceptance"],
        "Hard pixel protection (source coordinates and supplied-input coordinates; no edit is authorized):"])
    for item in protection:
        lines.append(f"- {item['label']}: source {item['rect']}; input {_input_rect(item['rect'], job)}.")
    if not protection:
        lines.append("- No extra hard rectangle; outside the current editable responsibility remains protected.")
    lines.extend(["Semantic preservation, separately from exact hard pixel protection:",
        "Preserve existing makeup layers, recognizable facial features, fingers, grip, costume ornaments, material texture, and coherent light unless the confirmed target explicitly calls for changing them.",
        "Judge expression through eyes, cheeks and mouth together; judge a connection through the whole wrist/cuff, cord pair, or prop rather than an isolated edge.",
        "Do not erase all background people or make the environment black unless this confirmed target explicitly requires it."])
    for guide in treatment["guides"]:
        if guide["objective_id"] == objective["id"]:
            points = [[round((point[0] - job["mapping"]["origin"][0]) * job["target_size"][0] / job["mapping"]["input_size"][0], 2),
                       round((point[1] - job["mapping"]["origin"][1]) * job["target_size"][1] / job["mapping"]["input_size"][1], 2)] for point in guide["points"]]
            lines.append(f"Confirmed {guide['kind']} guide {guide['label']}: native points {guide['points']}; input points {points}.")
    for preference in treatment.get("aesthetic_context", {}).get("preferences", []):
        lines.append("Configured style guidance: " + preference["guidance"])
        lines.extend("Avoid: " + value for value in preference.get("avoid", []))
    lines.append("Return a coherent photographic edit in the supplied input aspect ratio. Do not add annotations, labels, watermarks or comparison panels.")
    prompt = "\n".join(lines)
    if len(prompt) > 19000:
        raise WorkflowError("prompt_too_large", "The confirmed treatment needs shorter explicit targets or guidance before generation.")
    return prompt


class Execution:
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

    def _current_treatment(self, treatment_id, expected_version):
        workflow = Treatment(self.project)
        treatment = workflow._treatment(treatment_id)
        workflow._confirmation(treatment, required=True)
        if treatment["source_version"] != expected_version:
            raise WorkflowError("stale_treatment", "Prepare execution on the exact confirmed treatment source, not a changed master.")
        latest = next((item for item in reversed(self.project.data["treatments"])
                       if item["source_version"] == expected_version), None)
        if latest is None or latest["id"] != treatment_id:
            raise WorkflowError("stale_treatment", "A newer source-based treatment superseded this execution plan.")
        plan = self.project._confirmed_plan()
        if plan["id"] != treatment["plan_id"]:
            raise WorkflowError("stale_plan", "Execution and current confirmed project plan must agree.")
        return treatment

    def _execution(self, execution_id, expected_version=None):
        record = self.project._find("executions", execution_id)
        self.project._verify_record("executions", record)
        content = {key: value for key, value in record.items() if key != "content_sha256"}
        if digest(_json(content)) != record["content_sha256"] or record["project_id"] != self.project.data["project_id"]:
            raise WorkflowError("integrity_error", "Execution source, goals or project binding changed.")
        treatment = Treatment(self.project)._treatment(record["treatment_id"])
        Treatment(self.project)._confirmation(treatment, required=True)
        source = self.project._version(record["source_version"])
        self.project._integrity(source)
        if (source["image"]["sha256"] != record["source_sha256"]
                or treatment["content_sha256"] != record["treatment_sha256"]
                or record["source_original_sha256"] != self.project.data["source"]["sha256"]):
            raise WorkflowError("integrity_error", "Execution source hash or confirmed goals changed.")
        if expected_version is not None:
            self.project._expect(expected_version)
            if record["source_version"] != expected_version:
                raise WorkflowError("stale_execution", "This execution belongs to another master; prepare from the current confirmed source.")
            self._current_treatment(record["treatment_id"], expected_version)
        for item in record["objectives"]:
            job = self.project._find("jobs", item["job_id"])
            mask = self.project._find("quality_masks", item["mask_id"])
            self.project._verify_record("jobs", job)
            self.project._verify_record("quality_masks", mask)
            if (job.get("execution_id") != record["id"] or job.get("objective_id") != item["objective_id"]
                    or job["base_version"] != record["source_version"] or job["base_sha256"] != record["source_sha256"]
                    or mask["job_id"] != job["id"] or mask["base_version"] != record["source_version"]
                    or mask["base_sha256"] != record["source_sha256"] or job["rect"] != item["rect"]):
                raise WorkflowError("integrity_error", "Execution job, mask and objective provenance no longer agree.")
            for asset in (job["input_image"], job["default_mask"], mask["mask"], mask["protection"], mask["overlay"]):
                verify_asset(self.root, asset)
        for reference in record.get("references", []):
            verify_asset(self.root, reference["image"])
        if record.get("references") and reference_manifest(record["references"]) != record.get("reference_manifest_sha256"):
            raise WorkflowError("integrity_error", "Execution image references changed.")
        return record

    def _objective(self, record, objective_id):
        objective = next((item for item in record["objectives"] if item["objective_id"] == objective_id), None)
        if objective is None:
            raise WorkflowError("objective_not_found", "Choose an objective that belongs to this execution.")
        return objective

    def _public(self, record):
        result = copy.deepcopy(record)
        for reference in result.get("references", []):
            reference["image_path"] = str(verify_asset(self.root, reference["image"]))
        for item in result["objectives"]:
            item["job"] = self.project._public_job(self.project._find("jobs", item["job_id"]))
            item["mask"] = Quality(self.project)._mask_public(self.project._find("quality_masks", item["mask_id"]))
            item["mask"]["protection_path"] = item["mask"]["protect_path"]
        latest = next((item for item in reversed(self.project.data["treatments"])
                       if item["source_version"] == record["source_version"]), None)
        result["stale"] = (record["source_version"] != self.project.data["current_version"]
                           or latest is None or latest["id"] != record["treatment_id"])
        result["stale_reason"] = ("source_changed" if record["source_version"] != self.project.data["current_version"]
                                  else "plan_superseded" if result["stale"] else None)
        return result

    def execution_recipes(self, style="natural", kind=None, conditions=None, expected_version=None):
        recipes = select_recipes(style, kind, conditions)
        with project_lock(self.root):
            self._load(expected_version)
            return {"recipes": recipes, "conditions": [{"id": key, "label": label} for key, label in CONDITIONS.items()],
                    "automatic_aesthetic_score": False, "automatic_condition_detection": False,
                    "parameters_are_editable_starting_points": True}

    def _references(self, treatment, profile_path, profile_read_root):
        try:
            return reference_images(profile_path, profile_read_root, treatment.get("aesthetic_context", {}),
                treatment["style"], sorted({item["kind"] for item in treatment["objectives"]}))
        except WorkflowError as exc:
            if exc.code in {"invalid_image", "not_found", "color_profile_mismatch"}:
                raise WorkflowError(exc.code, "A configured image reference could not be decoded or color-converted; check it in the private reference library.") from None
            raise

    def execution_reference_options(self, treatment_id, expected_version, profile_path=None, profile_read_root=None):
        with project_lock(self.root):
            self._load(expected_version)
            treatment = self._current_treatment(treatment_id, expected_version)
            if not profile_path:
                return {"treatment_id": treatment_id, "source_version": expected_version, "references": [],
                        "available": False, "reason": "aesthetic_reference_configuration"}
            options = []
            for entry, image in self._references(treatment, profile_path, profile_read_root):
                asset = image_asset(self.root, image)
                options.append({**entry, "image": asset, "image_path": str(verify_asset(self.root, asset)),
                    "targets": ["lighting"], "identity": "different_person", "scope": "local_only"})
            return {"treatment_id": treatment_id, "source_version": expected_version, "available": True,
                    "profile_sha256": treatment["aesthetic_context"]["profile_sha256"], "references": options,
                    "automatic_selection": False, "training_authorized": False}

    def execution_prepare(self, treatment_id, expected_version, objective_ids=None, recipe_ids=None,
                          conditions=None, target_size=None, references=None, profile_path=None, profile_read_root=None):
        conditions = normalize_conditions(conditions)
        reference_choices = reference_selections(references)
        with project_lock(self.root):
            self._load(expected_version)
            self.project._expect(expected_version)
            treatment = self._current_treatment(treatment_id, expected_version)
            selected_references = []
            if reference_choices:
                available = {entry["id"]: (entry, image) for entry, image in self._references(treatment, profile_path, profile_read_root)}
                if any(item["id"] not in available for item in reference_choices):
                    raise WorkflowError("aesthetic_reference_scope", "Choose only image references present in this confirmed source plan.")
                for choice in reference_choices:
                    entry, reference_image = available[choice["id"]]
                    selected_references.append({**entry, **choice, "image": image_asset(self.root, reference_image),
                        "source_profile_sha256": treatment["aesthetic_context"]["profile_sha256"]})
            all_objectives = {item["id"]: item for item in treatment["objectives"]}
            if objective_ids is None:
                objective_ids = list(all_objectives)
            if (not isinstance(objective_ids, list) or not objective_ids or len(objective_ids) > 4
                    or any(not isinstance(key, str) or key not in all_objectives for key in objective_ids)
                    or len(set(objective_ids)) != len(objective_ids)):
                raise WorkflowError("invalid_argument", "Select distinct objectives from the confirmed treatment.")
            if recipe_ids is None:
                recipe_ids = {}
            if (not isinstance(recipe_ids, dict) or set(recipe_ids) - set(objective_ids)
                    or any(not isinstance(value, str) for value in recipe_ids.values())):
                raise WorkflowError("invalid_argument", "recipe_ids must map selected objective ids to an applicable recipe id.")
            source = self.project._version()
            image = load_image(verify_asset(self.root, source["image"]))
            protection = [copy.deepcopy(region) for objective in treatment["objectives"] for region in objective["protect"]]
            selections = []
            for key in objective_ids:
                objective = all_objectives[key]
                recipes = select_recipes(treatment["style"], objective["kind"], conditions)
                recipe = next((item for item in recipes if item["id"] == recipe_ids.get(key)), None) if key in recipe_ids else recipes[0] if recipes else None
                if recipe is None:
                    raise WorkflowError("recipe_not_applicable", "The chosen recipe does not match this confirmed style, kind and explicit conditions.")
                if objective["kind"] == "canvas" and objective["rect"] != [0, 0, *image.size]:
                    raise WorkflowError("whole_frame_required", "A whole-photo recipe requires a confirmed canvas objective covering the complete frame.")
                context = _context(_union([objective["rect"], *[item["rect"] for item in objective["linked"]],
                                           *[item["rect"] for item in objective["protect"]]]), image.size)
                requested_size = size_pair(target_size, "target_size") if target_size is not None else context[2:]
                if abs(requested_size[0] * context[3] - requested_size[1] * context[2]) > max(context[2:]):
                    raise WorkflowError("aspect_ratio_mismatch", "target_size must preserve each complete context aspect ratio within one pixel.")
                # Validate the combined protection before writing any job.
                target = Image.new("L", image.size, 0)
                x, y, width, height = objective["rect"]
                getattr(ImageDraw.Draw(target), "ellipse" if recipe["responsibility_shape"] == "ellipse" else "rectangle")(
                    (x, y, x + width - 1, y + height - 1), fill=255)
                mask, protected = _paint(image.size, target, [], [{"mode": "protect", "shape": "rect", "rect": item["rect"]} for item in protection])
                opaque = image.getchannel("A").point([0] * 255 + [255])
                mask = ImageChops.multiply(mask, opaque)
                if not mask.getbbox():
                    raise WorkflowError("empty_mask", "The combined confirmed hard protection leaves no editable pixels for this objective.")
                prompt = _prompt(treatment, objective, {"mapping": {"origin": context[:2], "input_size": context[2:]},
                    "target_size": list(requested_size)}, recipe, protection)
                if selected_references:
                    prompt += "\n" + reference_prompt(selected_references)
                    if len(prompt) > 19000:
                        raise WorkflowError("prompt_too_large", "Shorten the confirmed targets or selected reference guidance.")
                selections.append((objective, recipe, context, list(requested_size), mask, protected, prompt))
            record = {"id": identifier("execution"), "project_id": self.project.data["project_id"], "created_at": now(),
                "treatment_id": treatment_id, "treatment_sha256": treatment["content_sha256"],
                "source_version": expected_version, "source_sha256": source["image"]["sha256"],
                "source_original_sha256": self.project.data["source"]["sha256"], "plan_id": treatment["plan_id"],
                "style": treatment["style"], "conditions": conditions, "objectives": [],
                "references": selected_references, "reference_manifest_sha256": reference_manifest(selected_references),
                "user_acceptance": "pending", "training_authorized": False, "automatic_adoption": False,
                "automatic_aesthetic_score": False}
            for objective, recipe, context, requested_size, mask, protected, prompt in selections:
                crop = image.crop(_box(context))
                crop.info = dict(image.info)
                if list(crop.size) != requested_size:
                    crop = crop.resize(requested_size, Image.Resampling.LANCZOS)
                    crop.info = dict(image.info)
                rect = objective["rect"]
                padding = [rect[0] - context[0], rect[1] - context[1],
                           context[0] + context[2] - rect[0] - rect[2], context[1] + context[3] - rect[1] - rect[3]]
                job = {"id": identifier("job"), "base_version": expected_version, "base_sha256": source["image"]["sha256"],
                    "plan_id": treatment["plan_id"], "rect": rect, "padding": padding, "target_size": requested_size,
                    "mapping": {"origin": context[:2], "input_size": context[2:], "target_size": requested_size,
                                "master_size": list(image.size), "context_is_protected": True},
                    "input_image": image_asset(self.root, crop), "default_mask": image_asset(self.root, mask),
                    "created_at": now(), "state": "prepared", "execution_id": record["id"], "objective_id": objective["id"]}
                self._record("jobs", job)
                mask_record = {"id": identifier("mask"), "job_id": job["id"], "base_version": expected_version,
                    "base_sha256": source["image"]["sha256"], "created_at": now(), "width": image.width, "height": image.height,
                    "base_mask": "default", "strokes": [],
                    "regions": [{"mode": "protect", "shape": "rect", "rect": item["rect"]} for item in protection],
                    "mask": image_asset(self.root, mask), "protection": image_asset(self.root, protected),
                    "overlay": image_asset(self.root, _overlay(image, mask, protected)),
                    "protection_wins": True, "editable_bbox": mask.getbbox(), "execution_id": record["id"]}
                self._record("quality_masks", mask_record)
                record["objectives"].append({"objective_id": objective["id"], "label": objective["label"], "kind": objective["kind"],
                    "rect": rect, "context_rect": context, "linked": copy.deepcopy(objective["linked"]),
                    "protect": copy.deepcopy(protection), "target": objective["target"], "acceptance": objective["acceptance"],
                    "recipe": recipe, "prompt": prompt,
                    "job_id": job["id"], "mask_id": mask_record["id"],
                    "feather": 0 if objective["kind"] == "canvas" else min(recipe["feather_limit"], max(2, round(min(rect[2:]) * recipe["feather_fraction"])))})
            record["content_sha256"] = digest(_json(record))
            record = self._record("executions", record)
            self.project._event("execution_prepared", execution_id=record["id"], treatment_id=treatment_id)
            self.project._save()
            return {"execution": self._public(record)}

    def execution_preview(self, execution_id, objective_id, expected_version, parameters=None):
        with project_lock(self.root):
            self._load(expected_version)
            self.project._expect(expected_version)
            record = self._execution(execution_id, expected_version)
            objective = self._objective(record, objective_id)
            if not objective["recipe"]["native_preview"]:
                raise WorkflowError("native_recipe_unavailable", "This design or structure recipe requires a generated candidate, not a native tone substitute.")
            if parameters is not None and not isinstance(parameters, dict):
                raise WorkflowError("invalid_argument", "parameters must be an editable native tone parameter object.")
            chosen = _parameters({**objective["recipe"]["parameters"], **(parameters or {})})
            retouch = Retouch(self.project)
            base = retouch._load(expected_version)
            mask = retouch._mask(base, expected_version, objective["mask_id"])
            provenance = {"execution_id": execution_id, "objective_id": objective_id,
                          "recipe_id": objective["recipe"]["id"], "execution_sha256": record["content_sha256"],
                          "reference_manifest_sha256": record.get("reference_manifest_sha256"), "reference_application": "not_used_native_preview"}
            result = retouch._stage(base, _tone(base, chosen), mask, expected_version,
                {**chosen, **provenance}, "tone", objective["mask_id"], objective["feather"], 1)
            action = self._record("execution_actions", {"id": identifier("execution-action"), "kind": "native_preview",
                "created_at": now(), **provenance, "source_version": expected_version, "source_sha256": record["source_sha256"],
                "version_id": result["version"]["id"], "parameters": chosen,
                "automatic_adoption": False, "user_acceptance": "pending", "training_authorized": False})
            self.project._event("execution_preview_staged", execution_id=execution_id, version_id=result["version"]["id"])
            self.project._save()
            return {**result, "action": copy.deepcopy(action)}

    def _reference_task_for_candidate(self, execution_id, objective_id, candidate_id, expected_version):
        """Resolve provenance before the project write lock (queue -> project order)."""
        self._load(expected_version)
        record = self._execution(execution_id, expected_version)
        if not record.get("references"):
            return None
        from .generation import GenerationQueue
        actions = [item for item in self.project.data["execution_actions"] if item["execution_id"] == execution_id
                   and item["objective_id"] == objective_id]
        for action in actions:
            self.project._verify_record("execution_actions", action)
        intent = next((item for item in actions if item["kind"] == "submit_intent"), None)
        if intent is not None:
            queue = GenerationQueue(intent["model_root"], auto_start=False)
            with queue._locked() as state:
                tasks = [task for task in state["tasks"] if task.get("candidate_id") == candidate_id and task.get("status") == "succeeded"
                         and task["job_id"] == intent["job_id"] and task.get("reference_manifest_sha256") == record["reference_manifest_sha256"]]
                if len(tasks) == 1:
                    task = tasks[0]
                    queue._verify_task(task)
                    candidate = self.project._find("candidates", candidate_id)
                    if candidate.get("note") == "generation:" + task["id"] + ":" + task["output_sha256"] and candidate["image"]["sha256"] == task["output_sha256"]:
                        return {"task_id": task["id"], "execution_sha256": record["content_sha256"],
                                "reference_manifest_sha256": task["reference_manifest_sha256"]}
        raise WorkflowError("aesthetic_reference_provenance_required", "This candidate has no verified reference-image generation provenance for the selected execution.")

    def execution_stage(self, execution_id, objective_id, candidate_id, expected_version, feather=None):
        reference_task = self._reference_task_for_candidate(execution_id, objective_id, candidate_id, expected_version)
        with project_lock(self.root):
            self._load(expected_version)
            self.project._expect(expected_version)
            record = self._execution(execution_id, expected_version)
            if reference_task and reference_task["execution_sha256"] != record["content_sha256"]:
                raise WorkflowError("integrity_error", "Reference execution changed before staging.")
            objective = self._objective(record, objective_id)
            candidate = self.project._find("candidates", candidate_id)
            self.project._verify_record("candidates", candidate)
            if candidate["job_id"] != objective["job_id"] or candidate["base_version"] != expected_version:
                raise WorkflowError("wrong_execution_candidate", "Only candidates from this exact execution objective job may be staged.")
            job = self.project._find("jobs", objective["job_id"])
            base_version = self.project._version()
            base = load_image(verify_asset(self.root, base_version["image"]))
            generated = load_image(verify_asset(self.root, candidate["image"]))
            mask = Retouch(self.project)._mask(base, expected_version, objective["mask_id"])
            feather = number(objective["feather"] if feather is None else feather, "feather", 0, 256)
            result, patch, effective, checks = composite_patch(base, generated, job, mask, feather, 1)
            if not effective.getbbox():
                raise WorkflowError("empty_mask", "No generated pixels remain inside the confirmed responsibility mask.")
            if base.getchannel("A").tobytes() != result.getchannel("A").tobytes():
                raise WorkflowError("protection_failed", "The staged execution changed source transparency.")
            provenance = {"execution_id": execution_id, "objective_id": objective_id,
                          "recipe_id": objective["recipe"]["id"], "execution_sha256": record["content_sha256"],
                          "reference_manifest_sha256": record.get("reference_manifest_sha256"), "reference_application": "supplied_to_generation" if reference_task else "none",
                          "reference_task_id": reference_task["task_id"] if reference_task else None}
            parameters = {**provenance, "mask_id": objective["mask_id"], "feather": feather, "opacity": 1,
                          "source_version": expected_version, "source_sha256": record["source_sha256"]}
            version = self.project._add_version(result, "composite", "Confirmed execution candidate preview",
                self.project._confirmed_plan(), checks, job_id=job["id"], candidate_id=candidate_id,
                base_image=base_version["image"], patch_image=image_asset(self.root, patch),
                effective_mask=image_asset(self.root, effective), parameters=parameters)
            diagnostics = {**checks, **provenance, "source_sha256": record["source_sha256"],
                           "automatic_adoption": False, "hard_protection_exact": True,
                           "alpha_preserved": True, "icc_preserved": base.info.get("icc_profile") == result.info.get("icc_profile")}
            report = Quality(self.project)._make_report(version, base_version, diagnostics=diagnostics)
            action = self._record("execution_actions", {"id": identifier("execution-action"), "kind": "candidate_stage",
                "created_at": now(), **provenance, "source_version": expected_version, "source_sha256": record["source_sha256"],
                "candidate_id": candidate_id, "job_id": job["id"], "version_id": version["id"], "parameters": parameters,
                "automatic_adoption": False, "user_acceptance": "pending", "training_authorized": False})
            self.project._event("execution_candidate_staged", execution_id=execution_id, version_id=version["id"])
            self.project._save()
            return {"version": self.project._public_version(version), "report": report, "diagnostics": diagnostics, "action": action}

    def execution_submit(self, execution_id, objective_id, expected_version, model_root, provider_ids):
        from .generation import GenerationQueue
        from .model_providers import probe_provider, reference_capability
        if (not isinstance(provider_ids, list) or not 1 <= len(provider_ids) <= 2
                or any(not isinstance(key, str) or not key for key in provider_ids)
                or len(set(provider_ids)) != len(provider_ids)):
            raise WorkflowError("invalid_argument", "Explicitly select one or two distinct configured providers.")
        if not isinstance(model_root, str) or not model_root.strip():
            raise WorkflowError("invalid_argument", "Supply the explicitly configured model_root.")
        model_path = Path(model_root).expanduser().resolve()
        if not (model_path / "config.json").is_file():
            raise WorkflowError("model_configuration_required", "Save explicit provider configuration before submitting an execution.")
        lock_root = self.root / "locks" / "execution-submit"
        lock_root.mkdir(parents=True, exist_ok=True)
        # This separate lock spans queue I/O without nesting the project lock used
        # by GenerationQueue's verified snapshot and candidate importer.
        with project_lock(lock_root):
            queue = GenerationQueue(model_path, auto_start=False)
            config = queue.config_get()["config"]
            with project_lock(self.root):
                self._load(expected_version)
                self.project._expect(expected_version)
                record = self._execution(execution_id, expected_version)
                objective = self._objective(record, objective_id)
                intents = [item for item in self.project.data["execution_actions"]
                           if item["execution_id"] == execution_id and item["objective_id"] == objective_id and item["kind"] == "submit_intent"]
                if len(intents) > 1:
                    raise WorkflowError("integrity_error", "Execution contains duplicate submission intents.")
                intent = intents[0] if intents else None
                if intent:
                    self.project._verify_record("execution_actions", intent)
                    if intent["model_root"] != str(model_path) or set(intent["provider_ids"]) != set(provider_ids):
                        raise WorkflowError("execution_already_submitted", "This objective already has a submission route; retry explicitly in the existing queue or prepare another execution.")
                else:
                    profiles, lanes = [], set()
                    for provider_id in provider_ids:
                        profile = next((item for item in config["providers"] if item["id"] == provider_id), None)
                        if profile is None or not profile.get("enabled"):
                            raise WorkflowError("provider_unavailable", "The selected model profile is missing or disabled.")
                        reference_capability(profile, record.get("references", []), required=True)
                        lane = "local" if profile["kind"] == "qwen_ncnn" else "cloud"
                        if lane in lanes:
                            raise WorkflowError("duplicate_model_lane", "Choose at most one local and one cloud provider; no hidden duplicate route is submitted.")
                        probe = probe_provider(profile)
                        if not probe["ready"]:
                            raise WorkflowError("provider_not_ready", "The explicitly selected provider is not configured and ready: " + probe["reason"])
                        profiles.append(copy.deepcopy(profile))
                        lanes.add(lane)
                    intent = self._record("execution_actions", {"id": identifier("execution-submit"), "kind": "submit_intent",
                        "created_at": now(), "execution_id": execution_id, "objective_id": objective_id,
                        "execution_sha256": record["content_sha256"], "source_version": expected_version,
                        "source_sha256": record["source_sha256"], "job_id": objective["job_id"],
                        "model_root": str(model_path), "provider_ids": provider_ids, "providers": profiles,
                        "prompt": objective["prompt"], "automatic_fallback": False, "automatic_adoption": False,
                        "reference_manifest_sha256": record.get("reference_manifest_sha256"),
                        "user_acceptance": "pending", "training_authorized": False})
                    self.project._event("execution_submission_prepared", execution_id=execution_id, submission_id=intent["id"])
                    self.project._save()
            prompt = intent["prompt"] + "\nExecution request: " + intent["id"]
            status = queue.status(str(self.root))
            tasks = [task for task in status["tasks"] if task["job_id"] == intent["job_id"] and task["prompt"] == prompt]
            reused = bool(tasks)
            if tasks:
                if (len(tasks) != len(provider_ids) or {task["provider_id"] for task in tasks} != set(provider_ids)
                        or len({task["group_id"] for task in tasks}) != 1):
                    raise WorkflowError("integrity_error", "The durable queue submission is incomplete or duplicated; no second group was submitted.")
                for task in tasks:
                    queue._verify_task(task)
                    if task["parameters"] != next(item for item in intent["providers"] if item["id"] == task["provider_id"]):
                        raise WorkflowError("integrity_error", "Queued provider parameters no longer match the execution intent.")
                result = {"group_id": tasks[0]["group_id"], "tasks": tasks}
            else:
                config = queue.config_get()["config"]
                if any(next((item for item in config["providers"] if item["id"] == profile["id"]), None) != profile for profile in intent["providers"]):
                    raise WorkflowError("model_configuration_changed", "Provider configuration changed after the durable intent; restore it or prepare another execution.")
                # Use the queue's verified task writer with the immutable intent
                # profiles. Reading live config a second time in enqueue() would
                # create a race with edits to provider settings after preflight.
                snapshot = self.project.generation_job_snapshot(intent["job_id"], expected_version)
                snapshot["reference_images"] = [{**copy.deepcopy(item), "image_path": str(verify_asset(self.root, item["image"]))}
                                                for item in record.get("references", [])]
                snapshot["reference_manifest_sha256"] = record.get("reference_manifest_sha256")
                group_id = identifier("group")
                with queue._locked() as state:
                    tasks = [queue._store_task(snapshot, group_id, profile, prompt) for profile in intent["providers"]]
                    for task in tasks:
                        if state["lanes"][task["lane"]]["paused"]:
                            task["status"] = "paused"
                        state["tasks"].append(task)
                        queue._event(state, "task_enqueued", task_id=task["id"], group_id=group_id)
                    queue._save(state)
                result = {"group_id": group_id, "tasks": [queue._public(task) for task in tasks]}
            with project_lock(self.root):
                self._load()
                record = self._execution(execution_id)
                receipts = [item for item in self.project.data["execution_actions"] if item.get("submission_id") == intent["id"]]
                for receipt in receipts:
                    self.project._verify_record("execution_actions", receipt)
                task_ids = [item["id"] for item in result["tasks"]]
                if receipts:
                    if len(receipts) != 1 or set(receipts[0]["task_ids"]) != set(task_ids):
                        raise WorkflowError("integrity_error", "Execution submission receipt changed.")
                else:
                    self._record("execution_actions", {"id": identifier("execution-action"), "kind": "submitted",
                        "created_at": now(), "execution_id": execution_id, "objective_id": objective_id,
                        "submission_id": intent["id"], "execution_sha256": record["content_sha256"],
                        "source_version": expected_version, "source_sha256": record["source_sha256"],
                        "group_id": result["group_id"], "task_ids": task_ids, "automatic_adoption": False,
                        "user_acceptance": "pending", "training_authorized": False})
                    self.project._save()
            # The normal queue worker implements local pause/resume and independent
            # cloud progress. No provider fallback or adoption occurs here.
            queue.auto_start = True
            queue.ensure_worker()
            return {"submission": {"id": intent["id"], **result}, "reused": reused}

    def execution_state(self, execution_id=None, expected_version=None):
        with project_lock(self.root):
            self._load(expected_version)
            records = [self._execution(item["id"]) for item in self.project.data["executions"]]
            selected = self._execution(execution_id) if execution_id else next((item for item in reversed(records)
                if item["source_version"] == self.project.data["current_version"]), None)
            actions = []
            for item in self.project.data["execution_actions"]:
                self.project._verify_record("execution_actions", item)
                if selected and item["execution_id"] == selected["id"]:
                    if item.get("version_id"):
                        version = self.project._version(item["version_id"])
                        self.project._integrity(version)
                        if version.get("parameters", {}).get("execution_sha256") != selected["content_sha256"]:
                            raise WorkflowError("integrity_error", "Staged version no longer matches its execution provenance.")
                    actions.append(copy.deepcopy(item))
            candidates = []
            if selected:
                jobs = {item["job_id"]: item["objective_id"] for item in selected["objectives"]}
                for candidate in self.project.data["candidates"]:
                    if candidate["job_id"] in jobs:
                        self.project._verify_record("candidates", candidate)
                        verify_asset(self.root, candidate["image"])
                        candidates.append({**self.project._public_candidate(candidate), "execution_id": selected["id"],
                                           "objective_id": jobs[candidate["job_id"]]})
            return {"executions": [self._public(item) for item in records],
                    "selected_execution": self._public(selected) if selected else None,
                    "actions": actions, "candidates": candidates, "automatic_adoption": False,
                    "automatic_aesthetic_score": False}
