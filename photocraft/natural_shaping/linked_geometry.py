"""Editable, explicitly located beauty groups solved as one native warp field.

The caller locates both moving controls and unchanged anchors. This is an
editable relationship recipe, not body detection, a target proportion, or an
aesthetic judgement. The original raster remains the fixed sampling source.
"""

import copy
import inspect
import math

from PIL import Image, ImageChops, ImageDraw, ImageFilter

from .errors import WorkflowError
from .geometry import (Geometry, KERNEL_GRADIENT, MAX_DRAGS, MAX_GRADIENT,
                       _controls, _field, _kernel, _label, _point, _rect,
                       _solve, _support, map_rect)
from .images import number
from .render_stack import RenderStack, _physical_tail, validate_stack_record
from .storage import project_lock, verify_asset


OPERATIONS = {"linked_geometry_defaults", "linked_geometry_preview"}
MAX_GROUPS = 6
MAX_FROZEN_BOUNDARY_DISPLACEMENT = .35
ROLE_KINDS = {"face": "face", "hair": "hair", "neck_shoulder": "body",
              "eyelid": "face", "cheek": "face", "lip_seam": "face",
              "waist_hip": "body", "cloth": "body", "leg": "body",
              "knee_ankle": "body", "ground": "floor", "context": None}
TEMPLATES = [
    {"kind": "face_head", "label": "脸型、假发与颈肩联动", "scope": "face",
     "required_roles": ["face", "hair", "neck_shoulder"],
     "review": "联看全脸轴线、发量、耳颈和肩线；稳定锚点应放在要保留的位置。"},
    {"kind": "waist_hip", "label": "腰髋与衣装联动", "scope": "body",
     "required_roles": ["waist_hip", "cloth"],
     "review": "联看胸腰髋轮廓与衣料走向，保留衣缝、饰件和真实受力。"},
    {"kind": "expression", "label": "神情、眼睑、面颊与唇缝联动", "scope": "face",
     "required_roles": ["face", "eyelid", "cheek", "lip_seam"],
     "review": "分别标记唇缝和上颊或可见眼睑的控制点，可用稳定锚点保持已认可的位置。"},
    {"kind": "leg_balance", "label": "腿、膝踝与接地联动", "scope": "body",
     "required_roles": ["leg", "knee_ankle", "ground"],
     "review": "联看髋膝踝、脚底接触和地板线，稳定接地点应明确设为锚点。"},
]
_TEMPLATES = {item["kind"]: item for item in TEMPLATES}


def dispatch(request):
    from .project import Project
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS:
        raise WorkflowError("unknown_operation", "Unknown linked geometry operation.")
    if not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply the project directory in 'project'.")
    method = getattr(LinkedGeometry(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)


def _inside(point, rect):
    return rect[0] <= point[0] < rect[0] + rect[2] and rect[1] <= point[1] < rect[1] + rect[3]


def _coverage(size, regions):
    mask = Image.new("L", size, 0)
    draw = ImageDraw.Draw(mask)
    for region in regions:
        x, y, width, height = region["rect"]
        draw.rectangle((x, y, x + width - 1, y + height - 1), fill=255)
    return mask


def _confirmed_treatment_protection(project, base_version, current_version, size, allowed, tail, mask_id):
    """Enforce a verified structured treatment on linked fixed-source warps.

    ``tail`` contains the actual immutable parents between current and the
    sampling base. A confirmed scope first introduced after that base cannot
    safely freeze its already-edited pixels when the renderer samples an older
    raster. Likewise, changing the scope of an existing linked recipe requires
    starting from its current image. Legacy projects without structured hard
    protection keep their existing behavior.
    """
    from .treatment_protection import _identity, confirmed_scope, protection_mask

    plan, treatment = confirmed_scope(project)
    protection = protection_mask(treatment, size)
    if mask_id is not None:
        record = project._find("quality_masks", mask_id)
        project._verify_record("quality_masks", record)
        job = project._find("jobs", record["job_id"])
        project._verify_record("jobs", job)
        if job["plan_id"] != plan["id"]:
            raise WorkflowError("stale_plan", "Prepare a linked responsibility mask for the current confirmed plan.")
        # An existing pre-policy mask has no stored binding and is constrained
        # by the confirmed scope below. A bound mask must identify the *same*
        # immutable scope and its stored mask, even on a fixed-source replay.
        if "treatment_protection" in job:
            bound = job["treatment_protection"]
            expected = _identity(treatment, plan["id"], size)
            if not isinstance(bound, dict) or set(bound) != set(expected) | {"protection"}:
                raise WorkflowError("integrity_error", "The linked mask's treatment binding is invalid.")
            if {key: bound[key] for key in expected} != expected:
                raise WorkflowError("stale_treatment", "The linked responsibility mask belongs to a different confirmed treatment.")
            with Image.open(verify_asset(project.root, bound["protection"])) as item:
                saved = item.convert("L")
            if saved.size != tuple(size) or saved.tobytes() != protection.tobytes():
                raise WorkflowError("integrity_error", "The linked mask's bound hard protection changed.")
    binding = (_identity(treatment, plan["id"], size)
               if treatment is not None and protection.getbbox() else None)
    if binding:
        version, seen = project._version(base_version), set()
        while version and version["id"] != treatment["source_version"]:
            if version["id"] in seen:
                raise WorkflowError("integrity_error", "Version lineage contains a cycle.")
            seen.add(version["id"])
            project._integrity(version)
            version = project._version(version["parent_id"]) if version["parent_id"] else None
        if version is None:
            raise WorkflowError("stale_treatment", "Start a new fixed source at or after the confirmed protection's source.")
        project._integrity(version)

    if base_version != current_version:
        for version in tail:
            params = version.get("parameters", {})
            operations = params.get("operations", [])
            if params.get("operation_geometry") == "render_stack" and any("linked_groups" in item for item in operations):
                previous = params.get("linked_treatment_protection")
                if previous != binding:
                    raise WorkflowError("stale_treatment", "The fixed linked recipe has a different protection scope; start from the current image.")
    return ImageChops.subtract(allowed, protection), binding


def _joint_gradient_bound(drags, coefficients):
    """Conservative field bound without adding spatially disjoint supports.

    Each radial kernel's derivative norm is bounded by KERNEL_GRADIENT. Its
    enclosing square overestimates actual circle overlap; a weighted rectangle
    sweep therefore remains an upper bound at *every* native/subpixel point.
    """
    supports = []
    for control, coefficient in zip(drags, coefficients):
        weight = KERNEL_GRADIENT * math.hypot(*coefficient) / control["radius"]
        if weight:
            x, y = control["source"]
            radius = control["radius"]
            supports.append((x - radius, x + radius, y - radius, y + radius, weight))
    xs = sorted({value for support in supports for value in support[:2]})
    maximum = 0.0
    for left, right in zip(xs, xs[1:]):
        x = (left + right) / 2
        events = [(y, delta) for x0, x1, y0, y1, weight in supports if x0 < x < x1
                  for y, delta in ((y0, weight), (y1, -weight))]
        total = 0.0
        for _, delta in sorted(events):
            total += delta
            maximum = max(maximum, total)
    return maximum


def _regions(value, template, size):
    if not isinstance(value, list) or not 1 <= len(value) <= 24:
        raise WorkflowError("invalid_argument", "A linked group requires 1 to 24 named relationship regions.")
    result, identifiers = [], set()
    for item in value:
        if not isinstance(item, dict) or set(item) - {"id", "kind", "label", "rect", "role"}:
            raise WorkflowError("invalid_argument", "A linked region supports id, kind, label, rect and role.")
        region_id = _label(item.get("id"), "relationship region id")
        role, kind = item.get("role"), item.get("kind")
        if (not isinstance(role, str) or role not in ROLE_KINDS or not isinstance(kind, str)
                or kind not in {"face", "body", "hair", "hand", "prop", "floor", "edge", "cord", "canvas"}
                or (ROLE_KINDS[role] is not None and kind != ROLE_KINDS[role])):
            raise WorkflowError("linked_region_required", "Declare a valid relationship role and its corresponding geometry kind.")
        if region_id in identifiers:
            raise WorkflowError("invalid_argument", "Relationship region ids must be unique within their group.")
        identifiers.add(region_id)
        result.append({"id": region_id, "kind": kind, "label": _label(item.get("label", region_id), "region label"),
                       "role": role, "rect": _rect(item.get("rect"), size)})
    missing = set(template["required_roles"]) - {region["role"] for region in result}
    if missing:
        raise WorkflowError("linked_region_required", "Include relationship regions for: " + ", ".join(sorted(missing)) + ".")
    return result


def _compile_groups(value, size, operation_id="linked-joint", source_version=None, source_sha256=None):
    if not isinstance(value, list) or len(value) > MAX_GROUPS:
        raise WorkflowError("invalid_argument", "Supply up to 6 explicitly located linked groups.")
    groups, drags, regions, identifiers, controls_at = [], [], [], set(), {}
    group_controls = {}

    def add(control, group_id, anchor=False):
        key = tuple(control["source"])
        existing = controls_at.get(key)
        delta = [control["effective_target"][axis] - control["source"][axis] for axis in range(2)]
        if existing is not None:
            old_delta = [existing["effective_target"][axis] - existing["source"][axis] for axis in range(2)]
            if (any(abs(a - b) > 1e-9 for a, b in zip(delta, old_delta))
                    or abs(existing["radius"] - control["radius"]) > 1e-9):
                raise WorkflowError("linked_control_conflict", "Shared source points must have the same effective movement and radius in every group.")
            existing["group_ids"].append(group_id)
            if anchor:
                existing["stable_anchor"] = True
            group_controls[group_id].append(existing["id"])
            return
        control = copy.deepcopy(control)
        control["id"] = group_id + ":" + control["id"]
        control["group_ids"], control["stable_anchor"] = [group_id], anchor
        controls_at[key] = control
        drags.append(control)
        group_controls[group_id].append(control["id"])

    for index, item in enumerate(value):
        if not isinstance(item, dict) or set(item) - {"id", "label", "kind", "scope", "strength", "drags", "stable_anchors", "control_regions"}:
            raise WorkflowError("invalid_argument", "A linked group supports id, label, kind, scope, strength, drags, stable_anchors and control_regions.")
        group_id = _label(item.get("id", "group-" + str(index + 1)), "group id", 80)
        if group_id in identifiers:
            raise WorkflowError("invalid_argument", "Linked group identifiers must be unique.")
        identifiers.add(group_id)
        template = _TEMPLATES.get(item.get("kind")) if isinstance(item.get("kind"), str) else None
        if template is None or item.get("scope") != template["scope"]:
            raise WorkflowError("invalid_argument", "Declare a supported linked kind with its explicit face or body scope.")
        strength = number(item.get("strength", 0), "group strength", 0, 1)
        requested = item.get("drags")
        if not isinstance(requested, list) or len(requested) < 2:
            raise WorkflowError("linked_controls_required", "Use at least two moving controls for a linked group.")
        checked = _controls(requested, size, strength)
        checked_regions = _regions(item.get("control_regions"), template, size)
        anchors = item.get("stable_anchors")
        if not isinstance(anchors, list) or not 1 <= len(anchors) <= 12:
            raise WorkflowError("linked_anchors_required", "Include at least one explicitly located stable anchor per group.")
        normalized_anchors, anchor_labels = [], set()
        for anchor_index, anchor in enumerate(anchors):
            if not isinstance(anchor, dict) or set(anchor) - {"id", "label", "point", "radius"}:
                raise WorkflowError("invalid_argument", "A stable anchor supports id, label, point and radius.")
            anchor_id = _label(anchor.get("id", "anchor-" + str(anchor_index + 1)), "anchor id", 80)
            if anchor_id in anchor_labels or anchor_id in {control["id"] for control in checked}:
                raise WorkflowError("invalid_argument", "Moving controls and anchors require unique ids within a group.")
            anchor_labels.add(anchor_id)
            point = _point(anchor.get("point"), "stable anchor", size)
            normalized = {"id": anchor_id, "label": _label(anchor.get("label", anchor_id), "anchor label"),
                          "point": point, "radius": number(anchor.get("radius", 64), "anchor radius", 8, 2048)}
            normalized_anchors.append(normalized)
        zero = _controls([{"id": anchor["id"], "label": anchor["label"], "source": anchor["point"],
                           "target": anchor["point"], "radius": anchor["radius"]} for anchor in normalized_anchors], size, 1)
        if set(tuple(control["source"]) for control in checked) & set(tuple(control["source"]) for control in zero):
            raise WorkflowError("linked_control_conflict", "A moving control cannot also be the group's stable anchor.")
        if item["kind"] == "expression":
            controls = checked + zero
            def in_role(point, roles):
                return any(r["role"] in roles and _inside(point, r["rect"]) for r in checked_regions)
            lips = {tuple(c["source"]) for c in controls if in_role(c["source"], ("lip_seam",))}
            upper = {tuple(c["source"]) for c in controls if in_role(c["source"], ("eyelid", "cheek"))}
            if not (lips - upper and upper - lips):
                raise WorkflowError("linked_region_required", "请分别在唇缝和面颊或眼睑设置独立控制点或保持点。")
        for control in checked + zero:
            if not all(any(_inside(point, region["rect"]) for region in checked_regions)
                       for point in (control["source"], control["effective_target"])):
                raise WorkflowError("linked_region_required", "Relationship regions must contain each source, effective target and stable anchor.")
        related = [region for region in checked_regions if region["role"] in template["required_roles"]]
        for control in checked:
            if not all(any(_inside(point, region["rect"]) for region in related)
                       for point in (control["source"], control["effective_target"])):
                raise WorkflowError("linked_region_required", "Moving controls must stay in this group's declared anatomical or clothing relationship; generic context cannot authorize a new area.")
        # A related rectangle merely covering the anchor is insufficient: its
        # explicitly reviewed union must cover the entire control footprint.
        support = _support(size, checked + zero, [[1, 0]] * (len(checked) + len(zero)))
        if ImageChops.subtract(support, _coverage(size, checked_regions)).getbbox():
            raise WorkflowError("linked_region_required", "Relationship regions must cover the full influence circles, including stable anchors.")
        group_controls[group_id] = []
        for control in checked:
            add(control, group_id)
        for control in zero:
            add(control, group_id, anchor=True)
        group = {"id": group_id, "label": _label(item.get("label", template["label"]), "group label"),
                 "kind": item["kind"], "scope": item["scope"], "strength": strength,
                 "drags": [{key: copy.deepcopy(control[key]) for key in ("id", "label", "source", "target", "radius")}
                           for control in checked], "stable_anchors": normalized_anchors,
                 "control_regions": checked_regions}
        groups.append(group)
        regions.extend({"id": group_id + ":" + region["id"], "kind": region["kind"],
                        "label": group["label"] + " · " + region["label"], "rect": region["rect"]}
                       for region in checked_regions)
    if len(drags) > MAX_DRAGS:
        raise WorkflowError("invalid_argument", "The joint field supports at most 24 unique moving and stable controls.")
    coefficients = _solve([[_kernel(*control["source"], basis) for basis in drags] for control in drags],
                          [[control["effective_target"][axis] - control["source"][axis] for axis in range(2)]
                           for control in drags]) if drags else []
    gradient = _joint_gradient_bound(drags, coefficients)
    gradient_certificate = None
    if not math.isfinite(gradient) or gradient > MAX_GRADIENT + 1e-10:
        # A source-less caller retains the old fail-closed behaviour. The
        # bounded proof applies to these exact fixed binary64 controls and
        # coefficients, not to the renderer or an aesthetic decision.
        if not math.isfinite(gradient) or not source_version or not source_sha256:
            raise WorkflowError("unsafe_linked_geometry", "The joint field exceeds the no-fold gradient bound; reduce linked strengths or separate conflicting controls.")
        try:
            from .gradient_bounds import certify_gradient, matches_gradient_certificate
            gradient_certificate = certify_gradient(drags, coefficients, source_version, source_sha256)
            if not matches_gradient_certificate(gradient_certificate, drags, coefficients, source_version, source_sha256):
                raise ValueError("The spatial bound did not certify this exact source.")
            gradient = gradient_certificate["upper_float_outward"]
        except Exception as exc:
            raise WorkflowError("unsafe_linked_geometry", "The joint field exceeds the no-fold gradient bound; reduce linked strengths or separate conflicting controls.") from exc
    residuals = []
    for control in drags:
        dx, dy = _field(*control["source"], drags, coefficients)
        residual = math.hypot(control["source"][0] + dx - control["effective_target"][0],
                              control["source"][1] + dy - control["effective_target"][1])
        if residual > 1e-6:
            raise WorkflowError("unsafe_linked_geometry", "Joint controls could not meet their moving and stable constraints.")
        if control["stable_anchor"]:
            residuals.append({"id": control["id"], "point": control["source"], "displacement_pixels": math.hypot(dx, dy)})
    if not regions:
        regions = [{"id": "linked-empty-canvas", "kind": "canvas", "label": "空联动配方原样回放", "rect": [0, 0, *size]}]
    scope = "face" if groups and all(group["scope"] == "face" for group in groups) else "body"
    operation = {"id": _label(operation_id, "operation id"), "scope": scope,
                 "scopes": sorted({group["scope"] for group in groups}), "strength": 1,
                 "drags": drags, "coefficients": coefficients, "control_regions": regions,
                 "linked_groups": groups, "stable_anchor_residuals": residuals,
                 "group_controls": group_controls,
                 "mapping": {"kind": "joint_wendland_c2_rbf", "gradient_bound": gradient,
                             "max_displacement_bound": sum(math.hypot(*coefficient) for coefficient in coefficients)}}
    if gradient_certificate is not None:
        operation["mapping"]["coarse_gradient_bound"] = _joint_gradient_bound(drags, coefficients)
        operation["mapping"]["gradient_certificate"] = gradient_certificate
    for region in regions:
        region["mapped_rect"] = map_rect(region["rect"], operation, size)
    return operation


def _validate_protection(size, operation, allowed):
    """Reject moving frozen anchors and a discontinuous cut at a hard freeze.

    Every affected *native* boundary sample is evaluated. Stable anchors constrain
    the analytic map; a hard mask separately freezes exact RGBA and donor pixels.
    """
    for control in operation["drags"]:
        if control["stable_anchor"] or control["source"] == control["effective_target"]:
            continue
        for point in (control["source"], control["effective_target"]):
            if not allowed.getpixel((round(point[0]), round(point[1]))):
                raise WorkflowError("linked_frozen_control", "A moving source or target is frozen; relocate it or explicitly revise protection.")
    support = _support(size, operation["drags"], operation["coefficients"])
    # Both sides of each interior allowed/frozen edge, including one-pixel
    # holes, must have a sufficiently small field before hard compositing.
    boundary = ImageChops.subtract(allowed.filter(ImageFilter.MaxFilter(3)), allowed.filter(ImageFilter.MinFilter(3)))
    boundary = ImageChops.multiply(boundary, support)
    box = boundary.getbbox()
    checked, maximum = 0, 0.0
    if box:
        crop = boundary.crop(box)
        for index, value in enumerate(crop.tobytes()):
            if not value:
                continue
            x, y = box[0] + index % crop.width, box[1] + index // crop.width
            displacement = math.hypot(*_field(x, y, operation["drags"], operation["coefficients"]))
            checked += 1
            maximum = max(maximum, displacement)
            if displacement > MAX_FROZEN_BOUNDARY_DISPLACEMENT + 1e-9:
                raise WorkflowError("linked_frozen_boundary", "The field reaches a hard freeze with visible displacement; lower strength, move the freeze, or add stable anchors around it.")
    operation["freeze_boundary_check"] = {"native_samples_checked": checked, "maximum_displacement_pixels": maximum,
                                           "limit_pixels": MAX_FROZEN_BOUNDARY_DISPLACEMENT}


def _linked_tail(project, base_version, expected_version):
    _physical_tail(project, base_version, expected_version)
    cursor = project._version(expected_version)
    while cursor["id"] != base_version:
        parameters = cursor.get("parameters", {})
        operations = parameters.get("operations", [])
        if (parameters.get("operation_geometry") != "render_stack" or parameters.get("source_version") != base_version
                or len(operations) != 1 or "linked_groups" not in operations[0]):
            raise WorkflowError("linked_render_barrier", "Choose the current raster as a new stable source; a linked edit cannot replace unrelated geometry or finishing.")
        cursor = project._version(cursor["parent_id"])


class LinkedGeometry:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def linked_geometry_defaults(self, expected_version=None):
        with project_lock(self.root):
            Geometry(self.project)._load(expected_version)
            current = self.project._version()
            parameters, groups = current.get("parameters", {}), []
            operations = parameters.get("operations", [])
            base_version, mask_id = current["id"], None
            if (parameters.get("operation_geometry") == "render_stack" and len(operations) == 1
                    and "linked_groups" in operations[0]):
                base_version = validate_stack_record(self.project, current)["id"]
                _linked_tail(self.project, base_version, current["id"])
                groups, mask_id = copy.deepcopy(operations[0]["linked_groups"]), parameters.get("mask_id")
            return {"base_version": base_version, "stable_base": self.project._public_version(self.project._version(base_version)),
                    "groups": groups, "mask_id": mask_id, "templates": copy.deepcopy(TEMPLATES),
                    "role_kinds": copy.deepcopy(ROLE_KINDS),
                    "bounds": {"max_groups": MAX_GROUPS, "max_total_controls": MAX_DRAGS,
                               "strength": [0, 1], "radius": [8, 2048], "min_drags_per_group": 2,
                               "min_stable_anchors_per_group": 1, "max_field_gradient": MAX_GRADIENT,
                               "max_frozen_boundary_displacement_pixels": MAX_FROZEN_BOUNDARY_DISPLACEMENT},
                    "sampling_policy": "one joint field, one native sample from the selected immutable stable source",
                    "automatic_body_detection": False, "automatic_face_detection": False,
                    "automatic_adoption": False, "fixed_target_proportions": False}

    def linked_geometry_preview(self, expected_version, base_version, groups, mask_id=None):
        # The shared renderer reacquires the lock and repeats optimistic input
        # validation before staging, so a master change cannot use stale data.
        with project_lock(self.root):
            Geometry(self.project)._load(expected_version, confirmed=True)
            if not isinstance(base_version, str) or not base_version:
                raise WorkflowError("invalid_argument", "Supply the immutable stable source version.")
            _linked_tail(self.project, base_version, expected_version)
        result = RenderStack(self.project).render_stack_preview(expected_version, base_version,
                            [{"id": "linked-joint", "linked_groups": groups}], mask_id)
        operation = result["version"]["parameters"]["operations"][0]
        result.update({"groups": copy.deepcopy(operation["linked_groups"]),
                       "actual_drags": copy.deepcopy(operation["drags"]),
                       "stable_anchors": copy.deepcopy(operation["stable_anchor_residuals"])})
        from .deformation_review import review_field
        result["diagnostics"].update({"deformation_review": review_field(operation),
                                      "linked_group_count": len(operation["linked_groups"]),
                                      "joint_field_count": 1, "actual_control_count": len(operation["drags"]),
                                      "stable_anchor_residuals": copy.deepcopy(operation["stable_anchor_residuals"]),
                                      "freeze_boundary_check": copy.deepcopy(operation["freeze_boundary_check"]),
                                      "fixed_target_proportions": False})
        return result
