"""Source-bound, editable region suggestions and seed-guided pixel masks.

No body proportions are used as a detector.  This dependency-free CPU backend
segments only the operator's declared context from actual foreground/background
samples. Suggestions and masks never alter or approve the source photograph.
"""

import copy
import heapq
import inspect
import json
import math
from array import array

from PIL import Image, ImageChops, ImageDraw, ImageFilter

from .errors import WorkflowError
from .images import image_asset, load_image, number
from .quality import Quality, _overlay, _paint, _points, _rect
from .storage import identifier, now, project_lock, verify_asset, write_new


OPERATIONS = {"region_assist_capabilities", "region_assist_prepare", "region_assist_import", "region_assist_refine",
              "region_assist_confirm", "region_assist_state"}
COLLECTIONS = ("region_requests", "region_suggestions", "region_refinements", "region_confirmations")
ROLES = ("face", "neck", "shoulder", "forearm", "wrist", "hair", "subject", "other",
         "eye", "iris", "eyelid", "cheek", "lip_seam", "jaw", "fringe", "makeup",
         "hand", "torso", "waist_hip", "thigh", "knee", "calf", "ankle", "foot",
         "cloth", "metal", "lace", "prop", "background", "contact_shadow")


def _json(value):
    return (json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")


def dispatch(request):
    from .project import Project
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS or not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply a region-assist operation and project directory.")
    method = getattr(RegionAssist(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)


def _text(value, label, limit=200):
    if not isinstance(value, str) or not value.strip() or len(value) > limit:
        raise WorkflowError("invalid_argument", label + " must be nonempty bounded text.")
    return value.strip()


def _regions(regions, size):
    if not isinstance(regions, list) or not 1 <= len(regions) <= 32:
        raise WorkflowError("invalid_region", "Supply one to thirty-two explicit region suggestions.")
    result, seen = [], set()
    for item in regions:
        if (not isinstance(item, dict) or set(item) - {"id", "label", "role", "rect", "context_rect", "anchors", "confidence"}
                or not {"id", "label", "role", "rect", "context_rect"} <= set(item)):
            raise WorkflowError("invalid_region", "Regions require id, label, role, rect and complete context_rect.")
        key, label = _text(item["id"], "region id"), _text(item["label"], "region label", 500)
        if key in seen or item["role"] not in ROLES:
            raise WorkflowError("invalid_region", "Region identifiers must be unique and use a supported declared role.")
        seen.add(key)
        rect, context = _rect(item["rect"], size), _rect(item["context_rect"], size)
        x, y, w, h = rect
        cx, cy, cw, ch = context
        if not (cx <= x and cy <= y and cx + cw >= x + w and cy + ch >= y + h):
            raise WorkflowError("invalid_region", "Complete context must contain its target rectangle.")
        anchors = item.get("anchors", [])
        if not isinstance(anchors, list) or len(anchors) > 32:
            raise WorkflowError("invalid_anchor", "At most thirty-two explicitly named native anchors are accepted.")
        clean, names = [], set()
        for anchor in anchors:
            if not isinstance(anchor, dict) or set(anchor) != {"id", "point", "label"}:
                raise WorkflowError("invalid_anchor", "Region anchors require id, point and label; candidate matching remains explicit.")
            name = _text(anchor["id"], "anchor id")
            if name in names:
                raise WorkflowError("invalid_anchor", "Region anchor identifiers must be unique.")
            names.add(name)
            point = list(_points([anchor["point"]], size)[0])
            if not (cx <= point[0] < cx + cw and cy <= point[1] < cy + ch):
                raise WorkflowError("invalid_anchor", "Anchors must lie in the declared complete context.")
            clean.append({"id": name, "point": point, "label": _text(anchor["label"], "anchor label")})
        result.append({"id": key, "label": label, "role": item["role"], "rect": rect,
                       "context_rect": context, "anchors": clean,
                       "confidence": number(item["confidence"], "external confidence", 0, 1) if "confidence" in item else None})
    return result


def _seed_points(values, context, size, label):
    if not isinstance(values, list) or not 1 <= len(values) <= 64:
        raise WorkflowError("invalid_seed", label + " requires one to sixty-four native points.")
    x, y, w, h = context
    # All sampling and protection use this same nearest native pixel centre.
    # Canonicalize once; truncating here while rounding in the working grid
    # can sample a hard-protected neighbour instead of the checked pixel.
    result = [[math.floor(px + .5), math.floor(py + .5)] for px, py in _points(values, size)]
    if any(not (x <= px < x + w and y <= py < y + h) for px, py in result):
        raise WorkflowError("invalid_seed", "Foreground and background seeds must lie in the declared context.")
    return result


def _distances(rgb, seeds, edge_weight):
    """Deterministic four-neighbour geodesic distance using actual pixel edges.

    Each class has its own source colour prototypes. No skin-colour range,
    pretrained landmark, semantic role or body ratio participates in the fit.
    """
    width, height = rgb.size
    pixels = list(zip(*[channel.tobytes() for channel in rgb.split()]))
    prototypes = list({pixels[i] for i in seeds})
    colour_penalties = array("f", [min(sum(abs(a - b) for a, b in zip(pixel, prototype)) / 765.0
                                     for prototype in prototypes) for pixel in pixels])
    # Keep the heap and stored costs at the same precision. float32 rounding
    # here can re-enqueue an unchanged rounded distance indefinitely.
    costs = array("d", [float("inf")]) * (width * height)
    queue = []
    for index in seeds:
        costs[index] = 0
        heapq.heappush(queue, (0.0, index))
    while queue:
        cost, index = heapq.heappop(queue)
        if cost > costs[index] + 1e-7:
            continue
        x, y = index % width, index // width
        neighbours = []
        if x: neighbours.append(index - 1)
        if x + 1 < width: neighbours.append(index + 1)
        if y: neighbours.append(index - width)
        if y + 1 < height: neighbours.append(index + width)
        old = pixels[index]
        for other in neighbours:
            new = pixels[other]
            edge = sum(abs(a - b) for a, b in zip(old, new)) / 765.0
            colour = colour_penalties[other]
            # Minimax edge prevents the path length dominating a strong boundary;
            # a tiny per-step term resolves equal-colour, equally seeded regions.
            trial = max(cost, edge * edge_weight, colour) + .0005
            if trial < costs[other]:
                costs[other] = trial
                heapq.heappush(queue, (float(costs[other]), other))
    return costs


def seeded_mask(base, context, foreground, background, max_side=384, edge_weight=4):
    """Native-sized proposal; working resolution is explicit, never a trimap oracle."""
    x, y, width, height = context
    scale = min(1.0, max_side / max(width, height))
    size = (max(1, round(width * scale)), max(1, round(height * scale)))
    crop = base.crop((x, y, x + width, y + height)).convert("RGB")
    work = crop.resize(size, Image.Resampling.BILINEAR) if crop.size != size else crop
    def indices(points):
        return sorted({min(size[1] - 1, int((py - y + .5) * size[1] / height)) * size[0]
                       + min(size[0] - 1, int((px - x + .5) * size[0] / width)) for px, py in points})
    fg, bg = indices(foreground), indices(background)
    if set(fg) & set(bg):
        raise WorkflowError("seed_collision", "Opposing seeds occupy one working pixel. Move them or increase max_side.")
    a, b = _distances(work, fg, edge_weight), _distances(work, bg, edge_weight)
    mask = Image.new("L", size)
    mask.putdata([255 if before < after else 0 for before, after in zip(a, b)])
    # Masks alone are resampled. Source photograph pixels are never resampled.
    if size != (width, height):
        mask = mask.resize((width, height), Image.Resampling.BILINEAR)
    result = Image.new("L", base.size, 0)
    result.paste(mask, (x, y))
    return result, {"working_size": list(size), "context_native_size": [width, height],
                    "source_pixels_resampled": False, "algorithm": "seeded_colour_edge_geodesic_v1",
                    "automatic_body_detection": False, "semantic_role_used_for_segmentation": False}


def native_edge_detail(base, coarse, context, foreground, background, radius, strength):
    """Fit visible native edge colours to actual seed colours, inside a narrow band.

    This is a bounded colour-coverage estimate, not semantic hair recognition or
    recovery of hidden strands. Unsupported colours keep the coarse proposal.
    Responsibility, alpha and all hard protection are applied by the caller.
    """
    diagnostics = {"enabled": bool(radius and strength), "radius_native": radius,
                   "strength": strength, "algorithm": "native_seed_colour_coverage_v1",
                   "source_pixels_resampled": False, "semantic_detection": False,
                   "hidden_detail_reconstruction": False, "warnings": []}
    if not radius or not strength:
        diagnostics["status"] = "disabled"
        return coarse, diagnostics
    x, y, width, height = context
    crop = coarse.crop((x, y, x + width, y + height))
    binary = crop.point([0] * 128 + [255] * 128)
    band = ImageChops.subtract(binary.filter(ImageFilter.MaxFilter(2 * radius + 1)),
                              binary.filter(ImageFilter.MinFilter(2 * radius + 1)))
    # Keep antialiased coarse samples even if rounding removes a tiny island.
    fractional = crop.point([0] + [255] * 254 + [0])
    band = ImageChops.lighter(band, fractional)
    count = sum(band.histogram()[1:])
    diagnostics["band_pixels"] = count
    if count > 2_000_000:
        raise WorkflowError("detail_work_limit", "Native edge detail is limited to two million band pixels. Narrow the context or radius.")
    if not count:
        diagnostics["status"] = "no_boundary"
        diagnostics["warnings"].append("No coarse boundary is available; add foreground/background points or narrow the context.")
        return coarse, diagnostics
    rgb = base.convert("RGB")
    fg = sorted({rgb.getpixel(tuple(point)) for point in foreground})
    bg = sorted({rgb.getpixel(tuple(point)) for point in background})
    def squared(a, b):
        return sum((first - second) ** 2 for first, second in zip(a, b))
    # Near-identical samples do not establish useful foreground/background
    # evidence. A fabricated split would make flat colours look like fine hair.
    if max(squared(a, b) for a in fg for b in bg) < 24 ** 2:
        diagnostics["status"] = "insufficient_colour_separation"
        diagnostics["warnings"].append("Foreground/background samples have insufficient colour separation; detail was left unchanged. Add representative points or use manual mask painting.")
        diagnostics["changed_pixels"] = 0
        return coarse, diagnostics
    native = rgb.crop((x, y, x + width, y + height))
    result = crop.copy()
    output, original, pixels, active = result.load(), crop.load(), native.load(), band.load()
    supported = ambiguous = changed = 0
    bounds = band.getbbox()
    for py in range(bounds[1], bounds[3]):
        for px in range(bounds[0], bounds[2]):
            if not active[px, py]:
                continue
            colour = pixels[px, py]
            near_fg = min(fg, key=lambda sample: squared(colour, sample))
            near_bg = min(bg, key=lambda sample: squared(colour, sample))
            vector = tuple(a - b for a, b in zip(near_fg, near_bg))
            denominator = sum(value * value for value in vector)
            if denominator < 24 ** 2:
                ambiguous += 1
                continue
            alpha = max(0.0, min(1.0, sum((c - b) * v for c, b, v in zip(colour, near_bg, vector)) / denominator))
            fitted = tuple(b + alpha * v for b, v in zip(near_bg, vector))
            # Reject colours not explained by the observed foreground/background
            # mixture. Nearby accessories with a new hue are not hair evidence.
            residual = squared(colour, fitted)
            tolerance = max(12 ** 2, denominator * .04)
            if residual > tolerance:
                ambiguous += 1
                continue
            value = round(original[px, py] * (1 - strength) + 255 * alpha * strength)
            output[px, py] = value
            changed += value != original[px, py]
            supported += 1
    refined = coarse.copy()
    refined.paste(result, (x, y))
    diagnostics.update({"status": "refined" if supported else "unsupported_colours",
                        "supported_pixels": supported, "ambiguous_pixels": ambiguous,
                        "changed_pixels": changed})
    if ambiguous:
        diagnostics["warnings"].append("Some native edge colours are not separated by the supplied samples and retain the coarse mask. Inspect fine strands and similar-coloured objects at 1:1.")
    return refined, diagnostics


class RegionAssist:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def _load(self, expected_version=None):
        self.project._reload()
        if expected_version is not None:
            self.project._expect(expected_version)
        self.project._integrity()
        for collection in (*COLLECTIONS, "quality_masks"):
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
            raise WorkflowError("stale_region", "Region evidence belongs to another source version or pixel hash.")
        return record

    def _source_protection(self, expected_version, size):
        """The latest plan's declared hard regions cannot vanish in a generic job.

        Only an exact-source plan is applicable: coordinates from another
        geometry/version are never guessed onto an adopted descendant.
        """
        treatment = next((item for item in reversed(self.project.data.get("treatments", []))
                          if item.get("source_version") == expected_version), None)
        marks = []
        if treatment:
            from .treatment import Treatment
            verified = Treatment(self.project)._treatment(treatment["id"])
            marks = [{"mode": "protect", "shape": "rect", "rect": region["rect"]}
                     for objective in verified["objectives"] for region in objective["protect"]]
        return _paint(size, Image.new("L", size, 0), [], marks)[1]

    def _public(self, record):
        result = copy.deepcopy(record)
        for key in ("source_preview", "annotation", "mask", "protection", "overlay", "context_overlay", "context_source"):
            if key in record:
                result[key + "_path"] = str(verify_asset(self.root, record[key]))
        result["source_path"] = str(verify_asset(self.root, self.project._version(record["source_version"])["image"]))
        return result

    def region_assist_capabilities(self, expected_version=None):
        with project_lock(self.root):
            self._load(expected_version)
            source = self.project._version()
            return {"backend": "pillow_cpu_seeded_edges", "automatic_body_detection": False,
                    "automatic_face_detection": False, "external_suggestions_supported": True,
                    "manual_seed_correction": True, "offline": True, "downloads_models": False,
                    "native_edge_detail": True, "native_detail_max_radius": 32,
                    "native_detail_max_band_pixels": 2_000_000,
                    "uses_gpu": False, "max_regions": 32, "roles": list(ROLES),
                    "source_version": source["id"], "source_sha256": source["image"]["sha256"],
                    "native_size": [source["image"]["width"], source["image"]["height"]],
                    "source_path": str(verify_asset(self.root, source["image"])),
                    "mask_confirmation_required": True, "automatic_adoption": False}

    def region_assist_prepare(self, expected_version, requested_roles=None):
        requested_roles = list(ROLES) if requested_roles is None else requested_roles
        if (not isinstance(requested_roles, list) or not 1 <= len(requested_roles) <= len(ROLES)
                or any(not isinstance(role, str) or role not in ROLES for role in requested_roles)
                or len(set(requested_roles)) != len(requested_roles)):
            raise WorkflowError("invalid_argument", "Select unique supported roles for the bounded visual-location task.")
        with project_lock(self.root):
            self._load(expected_version)
            source = self.project._version()
            base = load_image(verify_asset(self.root, source["image"]))
            small = base.copy()
            small.thumbnail((1440, 720), Image.Resampling.LANCZOS)
            record = self._record("region_requests", {"id": identifier("region-request"), "created_at": now(),
                "source_version": expected_version, "source_sha256": source["image"]["sha256"],
                "native_size": list(base.size), "preview_size": list(small.size), "requested_roles": requested_roles,
                "source_preview": image_asset(self.root, small), "coordinate_convention": "native_top_left_xywh_pixel_centres",
                "instruction": "Inspect the supplied actual photograph. Return at most 32 visible role-labelled target rectangles, complete linked context rectangles and optional named native anchors. Coordinates are from the native image, not the thumbnail. Omit hidden anatomy and uncertain roles; do not infer body positions from fixed proportions. Output is editable location guidance, not semantic ground truth or edit authorization.",
                "automatic_body_detection": False, "pixels_modified": False})
            self.project._event("region_visual_task_prepared", request_id=record["id"])
            self.project._save()
            return {"task": self._public(record)}

    def region_assist_import(self, expected_version, regions, source_sha256, coordinate_size, provider="manual", request_id=None):
        if provider not in ("manual", "external", "external_visual_review"):
            raise WorkflowError("invalid_argument", "provider must be manual or external; importing is not detection.")
        with project_lock(self.root):
            self._load(expected_version)
            source = self.project._version()
            base = load_image(verify_asset(self.root, source["image"]))
            if (source_sha256 != source["image"]["sha256"] or not isinstance(coordinate_size, list)
                    or len(coordinate_size) != 2 or any(isinstance(v, bool) or not isinstance(v, int) for v in coordinate_size)
                    or coordinate_size != list(base.size)):
                raise WorkflowError("stale_evidence", "Suggestions require the exact canonical source hash and native [width,height].")
            if provider == "external_visual_review" and not request_id:
                raise WorkflowError("region_task_required", "External visual review must identify its prepared source-bound task.")
            task = self._bound("region_requests", request_id, expected_version) if request_id else None
            regions = _regions(regions, base.size)
            if task and any(region["role"] not in task["requested_roles"] for region in regions):
                raise WorkflowError("invalid_region", "Suggestions must use roles requested by the visual task.")
            annotation = base.copy()
            draw = ImageDraw.Draw(annotation)
            for index, region in enumerate(regions):
                for rect, color in ((region["context_rect"], (80, 240, 120, 255)), (region["rect"], (65, 200, 250, 255))):
                    x, y, w, h = rect
                    draw.rectangle((x, y, x + w - 1, y + h - 1), outline=color, width=max(1, round(base.width / 600)))
                draw.text(tuple(region["rect"][:2]), str(index + 1), fill=(255, 255, 255, 255))
                for anchor in region["anchors"]:
                    px, py = anchor["point"]
                    draw.ellipse((px - 3, py - 3, px + 3, py + 3), fill=(255, 200, 40, 255))
            small = base.copy()
            small.thumbnail((1440, 720), Image.Resampling.LANCZOS)
            record = self._record("region_suggestions", {"id": identifier("region-suggestion"), "created_at": now(),
                "source_version": expected_version, "source_sha256": source_sha256, "native_size": list(base.size),
                "provider": provider, "request_id": request_id, "regions": regions, "source_preview": image_asset(self.root, small),
                "annotation": image_asset(self.root, annotation), "automatic_body_detection": False,
                "status": "unconfirmed", "pixels_modified": False})
            self.project._event("region_suggestion_imported", suggestion_id=record["id"], provider=provider)
            self.project._save()
            return {"suggestion": self._public(record)}

    def region_assist_refine(self, expected_version, suggestion_id, region_id, foreground, background,
                             protect_regions=None, protect_strokes=None, feather=2, max_side=384, edge_weight=4, mask_id=None,
                             job_id=None, detail_radius=0, detail_strength=1):
        feather = number(feather, "inward feather", 0, 32)
        edge_weight = number(edge_weight, "edge weight", .1, 16)
        detail_strength = number(detail_strength, "native detail strength", 0, 1)
        if isinstance(detail_radius, bool) or not isinstance(detail_radius, int) or not 0 <= detail_radius <= 32:
            raise WorkflowError("invalid_argument", "detail_radius must be an integer between 0 and 32 native pixels.")
        if isinstance(max_side, bool) or not isinstance(max_side, int) or not 64 <= max_side <= 768:
            raise WorkflowError("invalid_argument", "max_side must be an integer between 64 and 768.")
        with project_lock(self.root):
            self._load(expected_version)
            suggestion = self._bound("region_suggestions", suggestion_id, expected_version)
            region = next((item for item in suggestion["regions"] if item["id"] == region_id), None)
            if region is None:
                raise WorkflowError("invalid_region", "Select an imported region identifier.")
            source = self.project._version()
            base = load_image(verify_asset(self.root, source["image"]))
            foreground = _seed_points(foreground, region["context_rect"], base.size, "foreground")
            background = _seed_points(background, region["context_rect"], base.size, "background")
            protect_regions = [] if protect_regions is None else protect_regions
            protect_strokes = [] if protect_strokes is None else protect_strokes
            if not isinstance(protect_regions, list) or not isinstance(protect_strokes, list):
                raise WorkflowError("invalid_region", "Protection regions and strokes must be lists.")
            if any(not isinstance(item, dict) or item.get("mode") != "protect" for item in [*protect_regions, *protect_strokes]):
                raise WorkflowError("invalid_region", "Only hard-protection marks are accepted in protect_regions/protect_strokes.")
            _, protection = _paint(base.size, Image.new("L", base.size, 0), protect_strokes, protect_regions)
            protection = ImageChops.lighter(protection, self._source_protection(expected_version, base.size))
            allowed = Image.new("L", base.size, 255)
            if mask_id:
                saved = self.project._find("quality_masks", mask_id)
                self.project._verify_record("quality_masks", saved)
                if saved["base_version"] != expected_version or saved["base_sha256"] != source["image"]["sha256"]:
                    raise WorkflowError("stale_mask", "Seed mask must belong to the current source.")
                allowed = Image.open(verify_asset(self.root, saved["mask"])).convert("L")
                protection = ImageChops.lighter(protection, Image.open(verify_asset(self.root, saved["protection"])).convert("L"))
                if job_id and saved["job_id"] != job_id:
                    raise WorkflowError("stale_mask", "Preview job and saved responsibility mask must agree.")
            if job_id:
                _, intrinsic_allowed, intrinsic_protection = self._job_limits(job_id, expected_version, base)
                allowed = ImageChops.multiply(allowed, intrinsic_allowed)
                protection = ImageChops.lighter(protection, intrinsic_protection)
            source_alpha = base.getchannel("A")
            protection = ImageChops.lighter(protection, source_alpha.point([255] * 255 + [0]))
            protection = protection.point([0] + [255] * 255)
            if any(protection.getpixel((int(px), int(py))) for px, py in foreground):
                raise WorkflowError("protected_seed", "Foreground seed is hard protected or nonopaque.")
            if detail_radius and detail_strength and any(source_alpha.getpixel(tuple(point)) != 255 for point in background):
                raise WorkflowError("invalid_seed", "Native detail requires opaque background colour samples; hidden RGB is not usable edge evidence.")
            target, diagnostics = seeded_mask(base, region["context_rect"], foreground, background, max_side, edge_weight)
            target, diagnostics["native_detail"] = native_edge_detail(
                base, target, region["context_rect"], foreground, background, detail_radius, detail_strength)
            # The declared context supplies evidence only; target cannot exceed the explicit responsibility rectangle.
            responsibility = Image.new("L", base.size, 0)
            x, y, w, h = region["rect"]
            responsibility.paste(255, (x, y, x + w, y + h))
            target = ImageChops.multiply(target, ImageChops.multiply(responsibility, allowed))
            # Soften against every actual hard boundary, including the job's
            # intrinsic protections. Subtracting only after blur leaves a hard
            # edge on the editable side of an immutable cuff or grip.
            target = ImageChops.subtract(target, protection)
            if feather:
                target = ImageChops.darker(target, target.filter(ImageFilter.GaussianBlur(feather)))
            target = ImageChops.subtract(target, protection)
            if not target.getbbox():
                raise WorkflowError("empty_mask", "The seeds and protection leave no editable target pixels.")
            overlay = _overlay(base, target, protection)
            cx, cy, cw, ch = region["context_rect"]
            record = self._record("region_refinements", {"id": identifier("region-preview"), "created_at": now(),
                "source_version": expected_version, "source_sha256": source["image"]["sha256"],
                "native_size": list(base.size), "suggestion_id": suggestion_id, "region_id": region_id,
                "region": copy.deepcopy(region), "foreground": foreground, "background": background,
                "protect_regions": copy.deepcopy(protect_regions), "protect_strokes": copy.deepcopy(protect_strokes),
                "feather": feather, "max_side": max_side, "edge_weight": edge_weight, "mask_id": mask_id, "job_id": job_id,
                "detail_radius": detail_radius, "detail_strength": detail_strength,
                "mask": image_asset(self.root, target), "protection": image_asset(self.root, protection),
                "overlay": image_asset(self.root, overlay),
                "context_overlay": image_asset(self.root, overlay.crop((cx, cy, cx + cw, cy + ch))),
                "context_source": image_asset(self.root, base.crop((cx, cy, cx + cw, cy + ch))),
                "diagnostics": diagnostics, "editable_bbox": target.getbbox(), "status": "unconfirmed",
                "pixels_modified": False, "protection_wins": True, "inward_feather_only": True})
            self.project._event("region_refinement_previewed", preview_id=record["id"])
            self.project._save()
            return {"preview": self._public(record)}

    def _job_limits(self, job_id, expected_version, base):
        job = self.project._find("jobs", job_id)
        self.project._verify_record("jobs", job)
        if job["base_version"] != expected_version or job["base_sha256"] != self.project._version()["image"]["sha256"]:
            raise WorkflowError("stale_job", "Save a mask on the exact current source job.")
        if job["plan_id"] != self.project._confirmed_plan()["id"]:
            raise WorkflowError("stale_plan", "Mask saving requires the current confirmed source plan.")
        allowed = Image.open(verify_asset(self.root, job["default_mask"])).convert("L")
        protection = self._source_protection(expected_version, base.size)
        intrinsic = []
        if job.get("execution_id"):
            from .execution import Execution
            execution = Execution(self.project)._execution(job["execution_id"], expected_version)
            item = next((item for item in execution["objectives"] if item["job_id"] == job_id), None)
            if item is None:
                raise WorkflowError("integrity_error", "The job is not part of its declared execution.")
            intrinsic.append(item["mask_id"])
        repairs = [item for item in self.project.data.get("treatment_repairs", []) if item.get("job_id") == job_id]
        issue = self.project._find("quality_issues", job["issue_id"]) if job.get("issue_id") else None
        if len(repairs) > 1 or (issue and issue.get("treatment_id") and not repairs):
            raise WorkflowError("integrity_error", "A treatment repair requires its unique intrinsic mask record.")
        for repair in repairs:
            self.project._verify_record("treatment_repairs", repair)
            if (repair["version_id"] != expected_version or repair["source_sha256"] != job["base_sha256"]
                    or repair["issue_id"] != job.get("issue_id") or not issue
                    or issue["version_id"] != expected_version or issue["version_sha256"] != job["base_sha256"]
                    or issue.get("treatment_id") != repair["treatment_id"]
                    or issue.get("treatment_objective") != repair["objective_id"]
                    or issue["rect"] != job["rect"] or job_id not in issue["repair_jobs"]):
                raise WorkflowError("integrity_error", "Intrinsic repair responsibility disagrees with the job and source.")
            intrinsic.append(repair["mask_id"])
        for strategy in self.project.data.get("repair_strategies", []):
            if strategy.get("job_id") != job_id:
                continue
            self.project._verify_record("repair_strategies", strategy)
            for cancellation in self.project.data.get("repair_strategy_cancellations", []):
                self.project._verify_record("repair_strategy_cancellations", cancellation)
                if cancellation["strategy_id"] == strategy["id"]:
                    raise WorkflowError("repair_round_cancelled", "Cannot save new masks into an abandoned repair round.")
        for mask_id in intrinsic:
            saved = self.project._find("quality_masks", mask_id)
            self.project._verify_record("quality_masks", saved)
            if (saved["base_version"] != expected_version or saved["base_sha256"] != job["base_sha256"]
                    or saved["job_id"] != job_id):
                raise WorkflowError("integrity_error", "Intrinsic mask belongs to another source or job.")
            allowed = ImageChops.multiply(allowed, Image.open(verify_asset(self.root, saved["mask"])).convert("L"))
            protection = ImageChops.lighter(protection, Image.open(verify_asset(self.root, saved["protection"])).convert("L"))
        return job, allowed, protection

    def region_assist_confirm(self, expected_version, preview_id, job_id, reviewed=False):
        if reviewed is not True:
            raise WorkflowError("region_review_required", "Inspect the actual source/mask overlay and explicitly set reviewed=true.")
        with project_lock(self.root):
            self._load(expected_version)
            preview = self._bound("region_refinements", preview_id, expected_version)
            self._bound("region_suggestions", preview["suggestion_id"], expected_version)
            base = load_image(verify_asset(self.root, self.project._version()["image"]))
            job, allowed, intrinsic_protection = self._job_limits(job_id, expected_version, base)
            if preview.get("job_id") and preview["job_id"] != job_id:
                raise WorkflowError("region_job_preview_required", "The selected job differs. Re-preview with this exact job before confirming.")
            if preview["mask_id"]:
                saved = self.project._find("quality_masks", preview["mask_id"])
                self.project._verify_record("quality_masks", saved)
                if saved["job_id"] != job_id:
                    raise WorkflowError("stale_mask", "The preview was made with another job's responsibility mask.")
            viewed_target = Image.open(verify_asset(self.root, preview["mask"])).convert("L")
            protection = ImageChops.lighter(intrinsic_protection, Image.open(verify_asset(self.root, preview["protection"])).convert("L"))
            protection = ImageChops.lighter(protection, base.getchannel("A").point([255] * 255 + [0]))
            protection = protection.point([0] + [255] * 255)
            # A job-bound preview already incorporated intrinsic soft weights.
            # Clamp for validation; multiplying them again would change the
            # reviewed edge and make a legitimate exact preview unsaveable.
            target = ImageChops.subtract(ImageChops.darker(viewed_target, allowed), protection)
            if ImageChops.difference(viewed_target, target).getbbox():
                raise WorkflowError("region_job_preview_required", "The selected job changes the viewed mask. Re-preview with job_id, inspect that exact overlay, then confirm.")
            if not target.getbbox():
                raise WorkflowError("empty_mask", "The confirmed job and hard protection leave no editable seed pixels.")
            confirmation_id = identifier("region-confirmation")
            mask = {"id": identifier("mask"), "job_id": job_id, "base_version": expected_version,
                    "base_sha256": self.project._version()["image"]["sha256"], "created_at": now(),
                    "width": base.width, "height": base.height, "base_mask": "region_assist", "strokes": [], "regions": [],
                    "mask": image_asset(self.root, target), "protection": image_asset(self.root, protection),
                    "overlay": image_asset(self.root, _overlay(base, target, protection)), "protection_wins": True,
                    "editable_bbox": target.getbbox(), "region_preview_id": preview_id, "region_confirmation_id": confirmation_id}
            self._record("quality_masks", mask)
            confirmation = self._record("region_confirmations", {"id": confirmation_id, "created_at": now(),
                "source_version": expected_version, "source_sha256": preview["source_sha256"],
                "suggestion_id": preview["suggestion_id"], "preview_id": preview_id, "job_id": job["id"],
                "mask_id": mask["id"], "reviewed": True, "native_anchors": preview["region"]["anchors"],
                "photograph_accepted": False, "training_authorized": False})
            self.project._event("region_mask_confirmed", confirmation_id=confirmation_id, mask_id=mask["id"])
            self.project._save()
            return {"mask": Quality(self.project)._mask_public(mask), "confirmation": confirmation,
                    "native_anchors": copy.deepcopy(preview["region"]["anchors"]),
                    "automatic_candidate_matching": False, "source_pixels_modified": False}

    def region_assist_state(self, expected_version=None):
        with project_lock(self.root):
            self._load(expected_version)
            records = {}
            for collection in COLLECTIONS:
                records[collection] = []
                for record in self.project.data[collection]:
                    self.project._verify_record(collection, record)
                    records[collection].append(self._public(record) if collection != "region_confirmations" else copy.deepcopy(record))
            return records
