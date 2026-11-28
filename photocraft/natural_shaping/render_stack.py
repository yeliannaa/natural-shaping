"""Re-render an editable continuous geometry recipe from one fixed raster.

Only explicit native geometry is supported. Generated patches, healing, tone,
checkpoints and canvas changes are barriers. Maps compose before the one raster
sample; this does not reconstruct the intermediate raster blends of old edits.
"""

import copy
import inspect
import math

from PIL import Image, ImageChops, ImageFilter

from .errors import WorkflowError
from .geometry import (Geometry, KERNEL_GRADIENT, MAX_GRADIENT, MESH_STEP,
                       _annotation, _controls, _field, _inverse, _label, _mesh,
                       _regions, _solve, _support, map_rect)
from .images import composite_patch, image_asset, load_image, number
from .retouch import Retouch, _maximum_difference
from .storage import project_lock, verify_asset


OPERATIONS = {"render_stack_defaults", "render_stack_preview"}
MAX_OPERATIONS = 8
MAX_COMPOSED_INVERSE_GRADIENT = .55


def dispatch(request):
    from .project import Project
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS:
        raise WorkflowError("unknown_operation", "Unknown stable-render operation.")
    if not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply the project directory in 'project'.")
    method = getattr(RenderStack(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)


def _header(project, version):
    project._integrity(version)
    parameters = version.get("parameters", {})
    parent = project._version(version["parent_id"]) if version["parent_id"] else None
    if parameters.get("operation_geometry") != "render_stack" or not parent:
        raise WorkflowError("integrity_error", "Stable render needs an immutable input and geometry recipe.")
    source = project._version(parameters.get("source_version"))
    project._integrity(source)
    project._integrity(parent)
    if (parameters.get("input_version") != parent["id"]
            or parameters.get("input_sha256") != parent["image"]["sha256"]
            or parameters.get("source_sha256") != source["image"]["sha256"]
            or parameters.get("source_canvas") != [0, 0, source["image"]["width"], source["image"]["height"]]
            or (parent["image"]["width"], parent["image"]["height"]) != (source["image"]["width"], source["image"]["height"])):
        raise WorkflowError("integrity_error", "Stable source and immediate input must match their immutable records.")
    return source, parent


def _physical_tail(project, base_version, input_version):
    """Verify actual parents even when a recipe replaces their raster edits."""
    current, seen, result = project._version(input_version), set(), []
    while current["id"] != base_version:
        if current["id"] in seen:
            raise WorkflowError("integrity_error", "Version lineage contains a cycle.")
        seen.add(current["id"])
        project._integrity(current)
        if not current["parent_id"]:
            raise WorkflowError("render_base_not_ancestor", "Stable source must be an ancestor of the current input.")
        parameters = current.get("parameters", {})
        marker = parameters.get("operation_geometry")
        if marker not in {"warp", "render_stack"}:
            raise WorkflowError("render_barrier", "The selected source crosses a non-recomputable raster stage; start from that stage or a later input.")
        parent = project._version(current["parent_id"])
        if marker == "warp":
            if (parameters.get("source_version") != parent["id"]
                    or parameters.get("source_sha256") != parent["image"]["sha256"]):
                raise WorkflowError("integrity_error", "Geometry source does not match its actual input.")
        else:
            _header(project, current)
        result.append(current)
        current = parent
    project._integrity(current)
    return result


def validate_stack_record(project, version):
    """Inspection hook: verify input, stable source, ancestry and barriers."""
    source, parent = _header(project, version)
    _physical_tail(project, source["id"], parent["id"])
    parameters = version["parameters"]
    if (not isinstance(parameters.get("operations"), list)
            or len(parameters["operations"]) > MAX_OPERATIONS
            or parameters.get("scope") not in {"face", "body", "scene"}
            or not parameters.get("control_regions")):
        raise WorkflowError("integrity_error", "Stable render recipe or responsibility context is missing.")
    if parameters.get("render_source") != source["image"]:
        raise WorkflowError("integrity_error", "The stable render's sampled raster is not its recorded source.")
    for key in ("render_source", "render_mask", "displacement_preview"):
        verify_asset(project.root, parameters[key])
    return source


def _raw(parameters, operation_id):
    if "linked_groups" in parameters:
        return {"id": operation_id, "linked_groups": copy.deepcopy(parameters["linked_groups"])}
    return {"id": operation_id, "scope": parameters["scope"], "strength": parameters.get("strength", 1),
            "drags": [{key: copy.deepcopy(drag[key]) for key in ("id", "label", "source", "target", "radius")}
                      for drag in parameters["drags"]],
            "control_regions": [{key: copy.deepcopy(region[key]) for key in ("id", "kind", "label", "rect")}
                                for region in parameters["control_regions"]]}


def _recipe(project, base_version, current_version):
    """Follow semantic geometry; a stack replaces the raster tail to its source."""
    current, groups, masks, metadata, contexts, seen = project._version(current_version), [], set(), [], [], set()
    while current["id"] != base_version:
        if current["id"] in seen:
            raise WorkflowError("integrity_error", "Stable recipe contains a cycle.")
        seen.add(current["id"])
        parameters = current.get("parameters", {})
        marker = parameters.get("operation_geometry")
        if marker == "render_stack":
            source = validate_stack_record(project, current)
            # Reject a source chosen inside a replaced tail. It cannot express
            # these maps relative to that already sampled intermediate raster.
            ancestor, found = source, False
            while ancestor:
                if ancestor["id"] == base_version:
                    found = True
                    break
                ancestor = project._version(ancestor["parent_id"]) if ancestor["parent_id"] else None
            if not found:
                raise WorkflowError("render_base_conflict", "Choose the existing stack's fixed source or an earlier compatible ancestor.")
            group = [_raw(item, item["id"]) for item in parameters["operations"]]
            contexts.extend(copy.deepcopy(parameters.get("baseline_regions", parameters["control_regions"])))
            masks.add(parameters.get("mask_id"))
            metadata.extend({"id": item["id"], "input_version": None, "input_image_path": None,
                             "input_policy": "preceding analytic operation; no intermediate raster"} for item in group)
            groups.append(group)
            current = source
        elif marker == "warp":
            if parameters.get("feather", 0):
                raise WorkflowError("render_blend_unsupported", "A feathered raster geometry stage cannot be imported as an equivalent one-sample recipe.")
            groups.append([_raw(parameters, current["id"])])
            contexts.extend(copy.deepcopy(parameters["control_regions"]))
            masks.add(parameters.get("mask_id"))
            source = project._version(current["parent_id"])
            metadata.append({"id": current["id"], "input_version": source["id"],
                             "input_image_path": str(verify_asset(project.root, source["image"])),
                             "input_policy": "recorded native input"})
            current = source
        else:
            raise WorkflowError("render_barrier", "The stable recipe crosses a non-geometry raster stage.")
    if len(masks) > 1:
        raise WorkflowError("render_mask_conflict", "One-sample geometry requires one unchanged common responsibility mask.")
    operations = [operation for group in reversed(groups) for operation in group]
    mask_id = next(iter(masks), None)
    if mask_id:
        mask = project._find("quality_masks", mask_id)
        project._verify_record("quality_masks", mask)
        if mask["base_version"] != base_version:
            raise WorkflowError("stale_mask", "The common responsibility mask must belong to the selected fixed source.")
    return operations, mask_id, metadata, contexts


def _compile(value, size, source_version=None, source_sha256=None):
    if not isinstance(value, list) or len(value) > MAX_OPERATIONS:
        raise WorkflowError("invalid_argument", "A stable recipe supports up to 8 geometry operations.")
    result, identifiers = [], set()
    for index, item in enumerate(value):
        if isinstance(item, dict) and "linked_groups" in item:
            if set(item) - {"id", "linked_groups"}:
                raise WorkflowError("invalid_argument", "A linked operation supports only id and linked_groups.")
            if len(value) != 1:
                raise WorkflowError("linked_recipe_conflict", "Linked groups must share one joint field; start a separate stable source before combining other geometry.")
            from .linked_geometry import _compile_groups
            result.append(_compile_groups(item["linked_groups"], size, item.get("id", "linked-joint"),
                                          source_version, source_sha256))
            continue
        if not isinstance(item, dict) or set(item) - {"id", "scope", "drags", "strength", "control_regions"}:
            raise WorkflowError("invalid_argument", "An operation supports only id, scope, drags, strength and control_regions.")
        operation_id = _label(item.get("id", "operation-" + str(index + 1)), "operation id")
        if operation_id in identifiers:
            raise WorkflowError("invalid_argument", "Operation identifiers must be unique.")
        identifiers.add(operation_id)
        strength = number(item.get("strength", 1), "strength", 0, 1)
        drags = _controls(item.get("drags"), size, strength)
        regions = _regions(item.get("control_regions"), item.get("scope"), size, drags)
        coefficients = _solve([[_kernel_at(drag["source"], basis) for basis in drags] for drag in drags],
                              [[drag["effective_target"][axis] - drag["source"][axis] for axis in range(2)] for drag in drags])
        gradient = sum(KERNEL_GRADIENT * math.hypot(*coefficient) / drag["radius"] for drag, coefficient in zip(drags, coefficients))
        if not math.isfinite(gradient) or gradient > MAX_GRADIENT + 1e-10:
            raise WorkflowError("unsafe_geometry", "An operation exceeds the conservative gradient bound; lower strength.")
        operation = {"id": operation_id, "scope": item["scope"], "strength": strength, "drags": drags,
                     "coefficients": coefficients, "control_regions": regions,
                     "mapping": {"kind": "wendland_c2_rbf", "gradient_bound": gradient,
                                 "max_displacement_bound": sum(math.hypot(*coefficient) for coefficient in coefficients)}}
        for region in regions:
            region["mapped_rect"] = map_rect(region["rect"], operation, size)
        result.append(operation)
    inverse_gradient = math.prod(1 / (1 - operation["mapping"]["gradient_bound"]) for operation in result) - 1
    if inverse_gradient > MAX_COMPOSED_INVERSE_GRADIENT + 1e-10:
        raise WorkflowError("unsafe_render_stack", "The combined inverse map is too strong for the native mesh; lower operation strengths.")
    return result, inverse_gradient


def _kernel_at(point, basis):
    from .geometry import _kernel
    return _kernel(*point, basis)


def _composed_inverse(x, y, operations):
    for operation in reversed(operations):
        x, y = _inverse(x, y, operation["drags"], operation["coefficients"])
    return x, y


def _composed_forward(x, y, operations):
    for operation in operations:
        dx, dy = _field(x, y, operation["drags"], operation["coefficients"])
        x, y = x + dx, y + dy
    return x, y


def _composed_support(size, operations):
    result, later_bound = Image.new("L", size, 0), 0.0
    for operation in reversed(operations):
        drags = [{**drag, "radius": drag["radius"] + later_bound} for drag in operation["drags"]]
        result = ImageChops.lighter(result, _support(size, drags, operation["coefficients"]))
        later_bound += operation["mapping"]["max_displacement_bound"]
    return result


def _aggregate_regions(operations, old_contexts, size, old_bound, expand=True):
    """Keep old and new context even after all operations are removed."""
    grouped = {}
    total = max(old_bound, sum(operation["mapping"]["max_displacement_bound"] for operation in operations))
    margin = math.ceil(total) + 2 if total and expand else 0
    regions = [*old_contexts, *(region for operation in operations for region in operation["control_regions"])]
    for region in regions:
        kind = region["kind"]
        x, y, width, height = region["rect"]
        left, top = max(0, x - margin), max(0, y - margin)
        right, bottom = min(size[0], x + width + margin), min(size[1], y + height + margin)
        if kind not in grouped:
            grouped[kind] = [left, top, right, bottom, region["label"]]
        else:
            bounds = grouped[kind]
            bounds[:4] = [min(bounds[0], left), min(bounds[1], top), max(bounds[2], right), max(bounds[3], bottom)]
    return [{"id": "render-" + kind, "kind": kind, "label": value[4],
             "rect": [value[0], value[1], value[2] - value[0], value[3] - value[1]],
             "mapped_rect": [value[0], value[1], value[2] - value[0], value[3] - value[1]],
             "mapping": "conservative old/new context envelope"} for kind, value in grouped.items()]


class RenderStack:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def _defaults(self, expected_version):
        Geometry(self.project)._load(expected_version)
        current = self.project._version()
        marker = current.get("parameters", {}).get("operation_geometry")
        barriers = []
        if marker == "render_stack":
            base_version = validate_stack_record(self.project, current)["id"]
        else:
            cursor, accepted = current, []
            while cursor.get("parameters", {}).get("operation_geometry") == "warp":
                parameters = cursor["parameters"]
                if parameters.get("feather", 0):
                    barriers.append({"code": "render_blend_unsupported", "version_id": cursor["id"]})
                    break
                # A saved mask belongs to the immediately preceding source;
                # keep it fixed instead of silently moving it to an older base.
                if accepted and (parameters.get("mask_id") or any(item["parameters"].get("mask_id") for item in accepted)):
                    barriers.append({"code": "render_mask_conflict", "version_id": cursor["id"]})
                    break
                accepted.append(cursor)
                cursor = self.project._version(cursor["parent_id"])
            base_version = cursor["id"]
        operations, mask_id, metadata, _ = _recipe(self.project, base_version, current["id"])
        return {"base_version": base_version, "stable_base": self.project._public_version(self.project._version(base_version)),
                "operations": operations, "mask_id": mask_id, "operation_metadata": metadata,
                "eligible": bool(operations) or marker == "render_stack", "barriers": barriers,
                "can_start_at_current": True, "supported": ["geometry"], "unsupported": ["tone", "heal", "generation", "checkpoint", "feather", "soft_mask"],
                "bounds": {"max_operations": MAX_OPERATIONS, "max_composed_inverse_gradient": MAX_COMPOSED_INVERSE_GRADIENT},
                "sampling_policy": "compose inverse maps, sample fixed source once; common binary mask applied at final output and original donor"}

    def render_stack_defaults(self, expected_version):
        with project_lock(self.root):
            return self._defaults(expected_version)

    def render_stack_preview(self, expected_version, base_version, operations, mask_id=None):
        with project_lock(self.root):
            current_image = Geometry(self.project)._load(expected_version, confirmed=True)
            self.project._expect(expected_version)
            if not isinstance(base_version, str) or not base_version:
                raise WorkflowError("invalid_argument", "Supply the fixed source version.")
            current, source = self.project._version(), self.project._version(base_version)
            physical_tail = _physical_tail(self.project, base_version, expected_version)
            old_operations, inherited_mask, _, old_contexts = _recipe(self.project, base_version, expected_version)
            if inherited_mask is not None and mask_id is None:
                mask_id = inherited_mask
            if (base_version != expected_version and mask_id != inherited_mask):
                raise WorkflowError("render_mask_conflict", "Keep the fixed recipe's common mask; start a new source to change responsibility coordinates.")
            base = load_image(verify_asset(self.root, source["image"]))
            if base.size != current_image.size or base.info.get("icc_profile") != current_image.info.get("icc_profile"):
                raise WorkflowError("frame_changed", "Stable rendering requires the same canvas and ICC as its current input.")
            compiled, inverse_gradient = _compile(operations, base.size, source["id"], source["image"]["sha256"])
            if len(compiled) == 1 and "linked_groups" in compiled[0]:
                from .linked_geometry import _linked_tail
                _linked_tail(self.project, base_version, expected_version)
            # Historical incremental maps may exceed the new composition
            # budget; callers must still be able to lower or remove them.
            old_bound = sum(_compile([operation], base.size, source["id"], source["image"]["sha256"])[0][0]["mapping"]["max_displacement_bound"]
                            for operation in old_operations)
            regions = _aggregate_regions(compiled, old_contexts, base.size, old_bound)
            baseline_regions = _aggregate_regions(compiled, old_contexts, base.size, old_bound, expand=False)
            if not regions:
                raise WorkflowError("control_region_required", "An empty recipe can roll back existing geometry, but cannot invent responsibility context.")
            allowed = Retouch(self.project)._mask(base, base_version, mask_id)
            if any(allowed.histogram()[1:255]):
                raise WorkflowError("render_soft_mask_unsupported", "One-sample geometry currently requires a binary responsibility mask.")
            # Linked geometry must inherit a verified structured treatment's
            # hard protection even when the caller omits the mask or supplies
            # an older full-white responsibility mask. Resolve within this
            # same lock before rendering or creating immutable assets.
            linked_treatment_protection = None
            linked_path = any("linked_groups" in item for item in compiled + old_operations)
            if linked_path:
                from .linked_geometry import _confirmed_treatment_protection
                allowed, linked_treatment_protection = _confirmed_treatment_protection(
                    self.project, base_version, expected_version, base.size, allowed, physical_tail, mask_id)
            for operation in compiled:
                if "linked_groups" in operation:
                    from .linked_geometry import _validate_protection
                    _validate_protection(base.size, operation, allowed)
            support = _composed_support(base.size, compiled)
            anchors = [point for operation in compiled for drag in operation["drags"] for point in (drag["source"], drag["effective_target"])]
            mesh, residual = _mesh(base.size, [], [], support,
                                 inverse_fn=lambda x, y: _composed_inverse(x, y, compiled),
                                 forward_fn=lambda x, y: _composed_forward(x, y, compiled), extra_anchors=anchors)
            sampled, donor_blocked = base.copy(), Image.new("L", base.size, 0)
            if mesh:
                sampled = base.transform(base.size, Image.Transform.MESH, mesh, Image.Resampling.BILINEAR, fillcolor=(0, 0, 0, 0))
                donor_frozen = allowed.point([255] + [0] * 255).filter(ImageFilter.MaxFilter(3))
                donor_blocked = donor_frozen.transform(base.size, Image.Transform.MESH, mesh, Image.Resampling.NEAREST, fillcolor=255)
            sampled.info = dict(base.info)
            render_mask = ImageChops.multiply(ImageChops.multiply(allowed, support), ImageChops.invert(donor_blocked))
            render_mask = ImageChops.multiply(render_mask, sampled.getchannel("A").point([0] * 255 + [255]))
            job = {"rect": [0, 0, *base.size], "mapping": {"input_size": list(base.size), "origin": [0, 0]}}
            rendered, _, _, _ = composite_patch(base, sampled, job, render_mask)
            # Replay remains relative to the actual immediate input, while all
            # resampling above used only the explicitly recorded fixed source.
            difference = _maximum_difference(current_image, rendered)
            replay_mask = difference.point([0] + [255] * 255)
            result, patch, effective, checks = composite_patch(current_image, rendered, job, replay_mask)
            if result.tobytes() != rendered.tobytes():
                raise WorkflowError("protection_failed", "The fixed-source render could not be replayed exactly over its actual input.")
            if (base.getchannel("A").tobytes() != result.getchannel("A").tobytes()
                    or ImageChops.multiply(_maximum_difference(base, result), base.getchannel("A").point([255] * 255 + [0])).getbbox()):
                raise WorkflowError("protection_failed", "Stable rendering changed protected alpha or hidden RGBA.")
            scopes = sorted({operation["scope"] for operation in compiled} | {region["kind"] for region in regions if region["kind"] in {"face", "body"}})
            scope = "face" if "face" in scopes else "body" if "body" in scopes else "scene"
            if not scopes:
                scopes = [scope]
            mapping = {"direction": "source_to_output", "kind": "composed_wendland_c2_rbf", "mesh_step": MESH_STEP,
                       "max_displacement_bound": sum(operation["mapping"]["max_displacement_bound"] for operation in compiled),
                       "composed_inverse_gradient_bound": inverse_gradient, "region_tracking": "conservative displacement envelope",
                       "raster_interpolation": "one bilinear native mesh sample from fixed source"}
            annotation = image_asset(self.root, _annotation(base, [drag for operation in compiled for drag in operation["drags"]], regions))
            parameters = {"operation_geometry": "render_stack", "scope": scope, "scopes": scopes,
                          "source_version": base_version, "source_sha256": source["image"]["sha256"], "source_canvas": [0, 0, *base.size],
                          "input_version": expected_version, "input_sha256": current["image"]["sha256"],
                          "operations": compiled, "control_regions": regions, "baseline_regions": baseline_regions,
                          "mask_id": mask_id, "feather": 0,
                          "mapping": mapping, "render_source": source["image"], "render_mask": image_asset(self.root, render_mask),
                          "displacement_preview": annotation, "protection": "fixed-source destination and original bilinear donor footprint"}
            if linked_treatment_protection is not None:
                parameters["linked_treatment_protection"] = linked_treatment_protection
            diagnostics = {"operation": "stable_geometry_render", "source_version": base_version, "input_version": expected_version,
                           "sampling_passes": int(bool(mesh)), "intermediate_raster_sampling": False,
                           "inverse_max_residual_pixels": residual, "composed_inverse_gradient_bound": inverse_gradient,
                           "alpha_preserved": True, "icc_preserved": True, "nonopaque_rgba_exact": True,
                           "outside_mask_rgba_exact": checks["outside_mask_rgba_exact"], "source_sampling_hard_protected": True,
                           "mesh_cells": len(mesh), "changed_pixels": sum(difference.histogram()[1:]), "changed_bbox": difference.getbbox(),
                           "rollback_to_source": not compiled, "automatic_adoption": False, "aesthetic_acceptance": "pending",
                           "common_freeze_boundary_visual_review_required": True, "mapping": mapping}
            if linked_path:
                diagnostics["linked_treatment_protection_applied"] = linked_treatment_protection is not None
                diagnostics["linked_treatment_id"] = (linked_treatment_protection["treatment_id"]
                                                       if linked_treatment_protection else None)
            if len(compiled) == 1 and "linked_groups" in compiled[0]:
                linked = compiled[0]
                diagnostics.update({"linked_group_count": len(linked["linked_groups"]), "joint_field_count": 1,
                                    "actual_control_count": len(linked["drags"]),
                                    "stable_anchor_residuals": copy.deepcopy(linked["stable_anchor_residuals"]),
                                    "freeze_boundary_check": copy.deepcopy(linked["freeze_boundary_check"]),
                                    "fixed_target_proportions": False})
            checks.update({"alpha_preserved": True, "icc_preserved": True, "nonopaque_rgba_exact": True,
                           "stable_source_single_sample": True, "same_canvas": True})
            version = self.project._add_version(result, "composite", "Fixed-source geometry recipe preview",
                       self.project._confirmed_plan(), checks, base_image=current["image"], patch_image=image_asset(self.root, patch),
                       effective_mask=image_asset(self.root, effective), parameters=parameters)
            from .quality import Quality
            for collection in ("quality_masks", "quality_reports", "quality_issues", "quality_presets"):
                self.project.data.setdefault(collection, [])
            report = Quality(self.project)._make_report(version, current, rects=[region["rect"] for region in regions], diagnostics=diagnostics)
            self.project._event("render_stack_staged", version_id=version["id"], source_version=base_version, report_id=report["id"])
            self.project._save()
            return {"version": self.project._public_version(version), "report": report, "diagnostics": diagnostics,
                    "stable_base": self.project._public_version(source), "operations": [_raw(item, item["id"]) for item in compiled],
                    "control_regions": copy.deepcopy(regions), "mapping": copy.deepcopy(mapping),
                    "displacement_preview_path": str(verify_asset(self.root, annotation))}
