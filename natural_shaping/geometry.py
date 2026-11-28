"""Explicit, bounded same-canvas control drags, independent of host liquify.

This module does not identify faces or judge proportions. Callers declare the
subject and native responsibility regions. Pixels are staged for visual review;
the analytic map's numerical safety does not imply aesthetic acceptance.
"""

import copy
import inspect
import math

from PIL import Image, ImageChops, ImageDraw, ImageFilter

from .errors import WorkflowError
from .images import composite_patch, image_asset, load_image, number
from .retouch import Retouch, _maximum_difference
from .storage import project_lock, verify_asset


OPERATIONS = {"geometry_defaults", "geometry_preview"}
MESH_STEP = 8
MAX_DRAGS = 24
MAX_GRADIENT = .35
# Maximum |d/dr ((1-r)^4 (4r+1))| on [0,1].
KERNEL_GRADIENT = 2.109375
REGION_KINDS = {"face", "body", "hand", "cord", "prop", "hair", "floor", "edge", "canvas"}
SCOPES = {"face": {"face"}, "body": {"body"}, "scene": {"floor", "prop", "edge", "canvas"}}


def dispatch(request):
    from .project import Project
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS:
        raise WorkflowError("unknown_operation", "Unknown geometry operation.")
    if not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply the project directory in 'project'.")
    method = getattr(Geometry(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)


def _label(value, name, maximum=200):
    if not isinstance(value, str) or not value.strip() or len(value) > maximum:
        raise WorkflowError("invalid_argument", name + " must be nonempty text up to " + str(maximum) + " characters.")
    return value.strip()


def _point(value, label, size):
    if not isinstance(value, (list, tuple)) or len(value) != 2:
        raise WorkflowError("invalid_argument", label + " must be native [x, y].")
    return [number(value[0], label + " x", 0, size[0] - 1),
            number(value[1], label + " y", 0, size[1] - 1)]


def _rect(value, size):
    if (not isinstance(value, (list, tuple)) or len(value) != 4
            or any(isinstance(item, bool) or not isinstance(item, int) for item in value)):
        raise WorkflowError("invalid_argument", "Control region rect must be integer native [x, y, width, height].")
    x, y, width, height = value
    if x < 0 or y < 0 or width < 1 or height < 1 or x + width > size[0] or y + height > size[1]:
        raise WorkflowError("invalid_rectangle", "Control region must fit the native canvas.")
    return list(value)


def _kernel(x, y, drag):
    distance = math.hypot(x - drag["source"][0], y - drag["source"][1]) / drag["radius"]
    if distance >= 1:
        return 0.0
    return (1 - distance) ** 4 * (4 * distance + 1)


def _solve(matrix, values):
    """Small partial-pivot solve; reject degenerate controls rather than drift."""
    count = len(matrix)
    augmented = [list(row) + list(value) for row, value in zip(matrix, values)]
    for column in range(count):
        pivot = max(range(column, count), key=lambda index: abs(augmented[index][column]))
        if abs(augmented[pivot][column]) < 1e-8:
            raise WorkflowError("degenerate_controls", "Overlapping control anchors cannot be resolved reliably; merge or separate them.")
        augmented[column], augmented[pivot] = augmented[pivot], augmented[column]
        divisor = augmented[column][column]
        augmented[column] = [value / divisor for value in augmented[column]]
        for row in range(count):
            if row == column:
                continue
            factor = augmented[row][column]
            if factor:
                augmented[row] = [a - factor * b for a, b in zip(augmented[row], augmented[column])]
    return [row[-2:] for row in augmented]


def _field(x, y, drags, coefficients):
    dx = dy = 0.0
    for drag, (cx, cy) in zip(drags, coefficients):
        weight = _kernel(x, y, drag)
        dx += weight * cx
        dy += weight * cy
    return dx, dy


def _inverse(x, y, drags, coefficients):
    sx, sy = x, y
    for _ in range(32):
        dx, dy = _field(sx, sy, drags, coefficients)
        nx, ny = x - dx, y - dy
        if math.hypot(nx - sx, ny - sy) <= 1e-7:
            return nx, ny
        sx, sy = nx, ny
    raise WorkflowError("unsafe_geometry", "The inverse map did not converge; lower the control strength.")


def map_rect(rect, parameters, size):
    """Conservative region tracking, not a detected landmark or exact mask."""
    rect = _rect(rect, size)
    if parameters.get("operation_geometry") == "render_stack":
        for operation in parameters.get("operations", []):
            rect = map_rect(rect, operation, size)
        return rect
    x, y, width, height = rect
    bound = 0.0
    for drag, coefficient in zip(parameters.get("drags", []), parameters.get("coefficients", [])):
        cx, cy = drag["source"]
        nearest_x, nearest_y = min(x + width, max(x, cx)), min(y + height, max(y, cy))
        if math.hypot(nearest_x - cx, nearest_y - cy) < drag["radius"]:
            bound += math.hypot(*coefficient)
    if not bound:
        return rect
    margin = math.ceil(bound) + 2
    left, top = max(0, x - margin), max(0, y - margin)
    right, bottom = min(size[0], x + width + margin), min(size[1], y + height + margin)
    return [left, top, right - left, bottom - top]


def _controls(value, size, strength):
    if not isinstance(value, list) or not 1 <= len(value) <= MAX_DRAGS:
        raise WorkflowError("invalid_argument", "Supply between 1 and 24 named control drags.")
    result, identifiers = [], set()
    for index, item in enumerate(value):
        if not isinstance(item, dict) or set(item) - {"id", "label", "source", "target", "radius"}:
            raise WorkflowError("invalid_argument", "A control supports only id, label, source, target and radius.")
        drag_id = _label(item.get("id", "control-" + str(index + 1)), "control id")
        if drag_id in identifiers:
            raise WorkflowError("invalid_argument", "Control identifiers must be unique.")
        identifiers.add(drag_id)
        source = _point(item.get("source"), "control source", size)
        target = _point(item.get("target"), "control target", size)
        radius = number(item.get("radius", 64), "radius", 8, 2048)
        if (source[0] - radius < 0 or source[1] - radius < 0
                or source[0] + radius > size[0] - 1 or source[1] + radius > size[1] - 1):
            raise WorkflowError("invalid_rectangle", "The full control circle must fit the native canvas; reduce radius or move it inward.")
        dx, dy = (target[0] - source[0]) * strength, (target[1] - source[1]) * strength
        if math.hypot(dx, dy) > min(256, .15 * radius) + 1e-9:
            raise WorkflowError("unsafe_geometry", "Effective drag exceeds 15% of radius or 256 pixels; lower strength or increase radius.")
        result.append({"id": drag_id, "label": _label(item.get("label", drag_id), "control label"),
                       "source": source, "target": target, "effective_target": [source[0] + dx, source[1] + dy],
                       "radius": radius})
    if len({tuple(drag["source"]) for drag in result}) != len(result):
        raise WorkflowError("degenerate_controls", "Use one drag per source anchor.")
    return result


def _regions(value, scope, size, drags):
    if not isinstance(scope, str) or scope not in SCOPES:
        raise WorkflowError("invalid_argument", "Declare scope as face, body or scene.")
    if not isinstance(value, list) or not 1 <= len(value) <= 32:
        raise WorkflowError("invalid_argument", "Declare 1 to 32 native control regions before warping.")
    result, identifiers = [], set()
    for item in value:
        if not isinstance(item, dict) or set(item) - {"id", "kind", "label", "rect"}:
            raise WorkflowError("invalid_argument", "A region supports only id, kind, label and rect.")
        kind = item.get("kind")
        if not isinstance(kind, str) or kind not in REGION_KINDS:
            raise WorkflowError("invalid_argument", "Unsupported control region kind.")
        region_id = _label(item.get("id"), "region id")
        if region_id in identifiers:
            raise WorkflowError("invalid_argument", "Control region identifiers must be unique.")
        identifiers.add(region_id)
        result.append({"id": region_id, "kind": kind, "label": _label(item.get("label"), "region label"),
                       "rect": _rect(item.get("rect"), size)})
    matching = [item for item in result if item["kind"] in SCOPES[scope]]
    if not matching:
        raise WorkflowError("control_region_required", "Include a responsibility region matching the declared face, body or scene scope.")
    for drag in drags:
        for point in (drag["source"], drag["effective_target"]):
            if not any(item["rect"][0] <= point[0] < item["rect"][0] + item["rect"][2]
                       and item["rect"][1] <= point[1] < item["rect"][1] + item["rect"][3] for item in matching):
                raise WorkflowError("control_region_required", "Matching responsibility regions must cover every source and effective target anchor.")
    return result


def _support(size, drags, coefficients):
    image = Image.new("L", size, 0)
    draw = ImageDraw.Draw(image)
    for drag, coefficient in zip(drags, coefficients):
        if not any(coefficient):
            continue
        cx, cy = drag["source"]
        radius = drag["radius"]
        for y in range(max(0, math.floor(cy - radius) + 1), min(size[1], math.ceil(cy + radius))):
            dy = y - cy
            remaining = radius * radius - dy * dy
            if remaining <= 0:
                continue
            half = math.sqrt(remaining)
            left, right = max(0, math.floor(cx - half) + 1), min(size[0] - 1, math.ceil(cx + half) - 1)
            if left <= right:
                draw.line((left, y, right, y), fill=255)
    return image


def _mesh(size, drags, coefficients, support, inverse_fn=None, forward_fn=None, extra_anchors=None):
    bbox = support.getbbox()
    if bbox is None:
        return [], 0.0
    # Native pixel-boundary mesh. Inverse field is evaluated at sample-centred
    # coordinates then converted back to Pillow's boundary coordinates.
    left, top, right, bottom = bbox
    # Include requested anchor pixel boundaries alongside the regular mesh.
    # The analytic anchors are exact; raster interpolation remains explicit.
    anchor_x = {bound for drag in drags for x in (drag["source"][0], drag["effective_target"][0])
                for bound in (math.floor(x), math.floor(x) + 1) if left < bound < right}
    anchor_y = {bound for drag in drags for y in (drag["source"][1], drag["effective_target"][1])
                for bound in (math.floor(y), math.floor(y) + 1) if top < bound < bottom}
    for x, y in extra_anchors or []:
        anchor_x.update(bound for bound in (math.floor(x), math.floor(x) + 1) if left < bound < right)
        anchor_y.update(bound for bound in (math.floor(y), math.floor(y) + 1) if top < bound < bottom)
    xs = sorted({left, right, *range(left, right, MESH_STEP), *anchor_x})
    ys = sorted({top, bottom, *range(top, bottom, MESH_STEP), *anchor_y})
    cache, result, residual = {}, [], 0.0

    def vertex(x, y):
        nonlocal residual
        key = (x, y)
        if key not in cache:
            sx, sy = inverse_fn(x - .5, y - .5) if inverse_fn else _inverse(x - .5, y - .5, drags, coefficients)
            if forward_fn:
                fx, fy = forward_fn(sx, sy)
            else:
                dx, dy = _field(sx, sy, drags, coefficients)
                fx, fy = sx + dx, sy + dy
            residual = max(residual, math.hypot(fx - (x - .5), fy - (y - .5)))
            if not -.500001 <= sx <= size[0] - .499999 or not -.500001 <= sy <= size[1] - .499999:
                raise WorkflowError("unsafe_geometry", "Warp would sample outside the source canvas.")
            cache[key] = (sx + .5, sy + .5)
        return cache[key]

    support_pixels = support.load()
    for y0, y1 in zip(ys, ys[1:]):
        for x0, x1 in zip(xs, xs[1:]):
            # At most 64 support probes per cell; skip blank gaps between
            # disjoint controls instead of creating black-fill contributions.
            if not any(support_pixels[x, y] for y in range(y0, y1) for x in range(x0, x1)):
                continue
            quad = (*vertex(x0, y0), *vertex(x0, y1), *vertex(x1, y1), *vertex(x1, y0))
            result.append(((x0, y0, x1, y1), quad))
    return result, residual


def _annotation(base, drags, regions):
    ratio = min(1, 720 / base.height, 1200 / base.width)
    image = base.convert("RGB").resize((max(1, round(base.width * ratio)), max(1, round(base.height * ratio))), Image.Resampling.LANCZOS)
    draw = ImageDraw.Draw(image)
    for region in regions:
        x, y, width, height = region["rect"]
        draw.rectangle(tuple(round(value * ratio) for value in (x, y, x + width, y + height)), outline=(255, 165, 40), width=2)
    for index, drag in enumerate(drags):
        source = tuple(round(value * ratio) for value in drag["source"])
        target = tuple(round(value * ratio) for value in drag["effective_target"])
        draw.line((*source, *target), fill=(30, 220, 255), width=3)
        for point, color in ((source, (255, 175, 30)), (target, (30, 240, 120))):
            draw.ellipse((point[0] - 3, point[1] - 3, point[0] + 3, point[1] + 3), fill=color)
        draw.text((source[0] + 5, source[1] + 5), str(index + 1), fill=(255, 255, 255))
    image.info = dict(base.info)
    return image


class Geometry:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def _load(self, expected_version=None, confirmed=False):
        self.project._reload()
        if expected_version is not None:
            self.project._expect(expected_version)
        version, seen = self.project._version(), set()
        while version:
            if version["id"] in seen:
                raise WorkflowError("integrity_error", "Version lineage contains a cycle.")
            seen.add(version["id"])
            self.project._integrity(version)
            version = self.project._version(version["parent_id"]) if version["parent_id"] else None
        if confirmed:
            self.project._confirmed_plan()
        return load_image(verify_asset(self.root, self.project._version()["image"]))

    def geometry_defaults(self, expected_version=None):
        with project_lock(self.root):
            self._load(expected_version)
            return {"defaults": {"radius": 64, "strength": 1, "feather": 0},
                    "bounds": {"radius": [8, 2048], "strength": [0, 1], "feather": [0, 256],
                               "max_drags": MAX_DRAGS, "max_drag_pixels": 256, "max_drag_radius_fraction": .15,
                               "max_field_gradient": MAX_GRADIENT},
                    "scopes": sorted(SCOPES), "region_kinds": sorted(REGION_KINDS), "mesh_step": MESH_STEP,
                    "scope_and_regions_required": True, "automatic_face_detection": False,
                    "frame_changes": False, "automatic_adoption": False,
                    "protection": "full-resolution exact destination and inverse donor protection; nonopaque RGBA frozen"}

    def geometry_preview(self, expected_version, drags, scope, control_regions, strength=1, mask_id=None, feather=0):
        strength, feather = number(strength, "strength", 0, 1), number(feather, "feather", 0, 256)
        with project_lock(self.root):
            base = self._load(expected_version, confirmed=True)
            self.project._expect(expected_version)
            drags = _controls(drags, base.size, strength)
            regions = _regions(control_regions, scope, base.size, drags)
            coefficients = _solve([[_kernel(*drag["source"], basis) for basis in drags] for drag in drags],
                                  [[drag["effective_target"][axis] - drag["source"][axis] for axis in range(2)] for drag in drags])
            gradient = sum(KERNEL_GRADIENT * math.hypot(*coefficient) / drag["radius"] for drag, coefficient in zip(drags, coefficients))
            if not math.isfinite(gradient) or gradient > MAX_GRADIENT + 1e-10:
                raise WorkflowError("unsafe_geometry", "Combined control gradient exceeds the conservative no-fold bound; lower strength or separate controls.")
            displacement_bound = sum(math.hypot(*coefficient) for coefficient in coefficients)
            support = _support(base.size, drags, coefficients)
            allowed = Retouch(self.project)._mask(base, expected_version, mask_id)
            mesh, residual = _mesh(base.size, drags, coefficients, support)
            candidate, donor_blocked = base.copy(), Image.new("L", base.size, 0)
            if mesh:
                candidate = base.transform(base.size, Image.Transform.MESH, mesh, Image.Resampling.BILINEAR, fillcolor=(0, 0, 0, 0))
                # Expand a frozen donor by one native pixel before inverse
                # nearest sampling: all four bilinear neighbours are covered.
                frozen_donor = allowed.point([255] + [0] * 255).filter(ImageFilter.MaxFilter(3))
                donor_blocked = frozen_donor.transform(base.size, Image.Transform.MESH, mesh, Image.Resampling.NEAREST, fillcolor=255)
            candidate.info = dict(base.info)
            mask = ImageChops.multiply(allowed, support)
            mask = ImageChops.multiply(mask, ImageChops.invert(donor_blocked))
            mask = ImageChops.multiply(mask, candidate.getchannel("A").point([0] * 255 + [255]))
            job = {"rect": [0, 0, *base.size], "mapping": {"input_size": list(base.size), "origin": [0, 0]}}
            result, patch, effective, checks = composite_patch(base, candidate, job, mask, feather, 1)
            difference = _maximum_difference(base, result)
            nonopaque = base.getchannel("A").point([255] * 255 + [0])
            if (base.getchannel("A").tobytes() != result.getchannel("A").tobytes()
                    or base.info.get("icc_profile") != result.info.get("icc_profile")
                    or ImageChops.multiply(difference, nonopaque).getbbox()):
                raise WorkflowError("protection_failed", "Warp changed protected transparency samples or ICC.")
            base_version = self.project._version()
            parameters = {"operation_geometry": "warp", "scope": scope, "source_version": expected_version,
                          "source_sha256": base_version["image"]["sha256"], "source_canvas": [0, 0, *base.size],
                          "drags": drags, "coefficients": coefficients, "strength": strength,
                          "mask_id": mask_id, "feather": feather,
                          "mapping": {"direction": "source_to_output", "kind": "wendland_c2_rbf", "mesh_step": MESH_STEP,
                                      "max_displacement_bound": displacement_bound, "gradient_bound": gradient,
                                      "raster_interpolation": "bilinear native mesh; analytic anchors exact, raster sampling approximate",
                                      "region_tracking": "conservative displacement envelope; not semantic landmarks"},
                          "protection": "exact destination and bilinear donor footprint; preserve nonopaque RGBA"}
            for region in regions:
                region["mapped_rect"] = map_rect(region["rect"], parameters, base.size)
            parameters["control_regions"] = regions
            annotation = image_asset(self.root, _annotation(base, drags, regions))
            parameters["displacement_preview"] = annotation
            diagnostics = {"operation": "warp", "scope": scope, "source_version": expected_version,
                           "source_sha256": base_version["image"]["sha256"], "frame_preserved": result.size == base.size,
                           "alpha_preserved": True, "icc_preserved": True, "nonopaque_rgba_exact": True,
                           "outside_mask_rgba_exact": checks["outside_mask_rgba_exact"],
                           "source_sampling_hard_protected": True, "inverse_max_residual_pixels": residual,
                           "unmasked_field_gradient_bound": gradient, "unmasked_field_no_fold": True,
                           "hard_freeze_boundary_visual_review_required": True, "mesh_step": MESH_STEP,
                           "mesh_cells": len(mesh), "effective_mask_bbox": effective.getbbox(),
                           "changed_bbox": difference.getbbox(), "changed_pixels": sum(difference.histogram()[1:]),
                           "automatic_face_detection": False, "aesthetic_acceptance": "pending", "automatic_adoption": False,
                           "displacement_preview": annotation, "mapping": copy.deepcopy(parameters["mapping"])}
            checks.update({"alpha_preserved": True, "icc_preserved": True, "nonopaque_rgba_exact": True,
                           "source_sampling_hard_protected": True, "same_canvas": True})
            version = self.project._add_version(result, "composite", "Bounded native control-drag preview",
                        self.project._confirmed_plan(), checks, base_image=base_version["image"],
                        patch_image=image_asset(self.root, patch), effective_mask=image_asset(self.root, effective),
                        parameters=parameters)
            from .quality import Quality
            for collection in ("quality_masks", "quality_reports", "quality_issues", "quality_presets"):
                self.project.data.setdefault(collection, [])
            report = Quality(self.project)._make_report(version, base_version,
                         rects=[region["mapped_rect"] for region in regions], diagnostics=diagnostics)
            self.project._event("geometry_preview_staged", version_id=version["id"], report_id=report["id"], scope=scope)
            self.project._save()
            return {"version": self.project._public_version(version), "diagnostics": diagnostics, "report": report,
                    "displacement_preview_path": str(verify_asset(self.root, annotation)),
                    "control_regions": copy.deepcopy(regions), "mapping": copy.deepcopy(parameters["mapping"])}
