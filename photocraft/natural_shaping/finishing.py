"""Bounded native noise finishing and explicitly separate resized deliveries.

No learned detail or model is used. Native finishing stages a normal replayable
version. A resize is a derived artifact, never a replacement canvas/version.
"""

import copy
import inspect
import json
import math
from pathlib import Path
import shutil
import tempfile

from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageMath

from .errors import WorkflowError
from .images import composite_patch, image_asset, load_image, number, png_bytes, size_pair
from .lighting import _zone_weight
from .presets import recipe_id
from .quality import _rect
from .retouch import Retouch, _maximum_difference, _stats
from .storage import (digest, file_digest, identifier, now, project_lock,
                      safe_path, verify_asset, write_new)


OPERATIONS = {"finishing_defaults", "finishing_preview", "resize_prepare", "resize_preview",
              "resize_review", "resize_export"}
MAX_ZONES = 12
MAX_RESIZE_PIXELS = 40_000_000
MAX_CPU_FILTER_PIXELS = 4_000_000
TILE = 384
DEFAULT_ZONE = {"luma": 0.0, "chroma": 0.0, "preserve_details": .8, "feather": 12.0}
METHODS = {"lanczos": Image.Resampling.LANCZOS, "bicubic": Image.Resampling.BICUBIC}


def dispatch(request):
    from .project import Project
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS:
        raise WorkflowError("unknown_operation", "Unknown finishing operation.")
    if not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply the project directory in 'project'.")
    method = getattr(Finishing(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)


def _zones(value, size):
    if not isinstance(value, list) or len(value) > MAX_ZONES:
        raise WorkflowError("invalid_argument", "Supply up to 12 explicitly located finishing zones.")
    result, ids = [], set()
    for item in value:
        if not isinstance(item, dict) or set(item) - {"id", "rect", *DEFAULT_ZONE}:
            raise WorkflowError("invalid_argument", "Unknown finishing zone field.")
        key = recipe_id(item.get("id"))
        if key in ids:
            raise WorkflowError("invalid_argument", "Finishing zone ids must be distinct.")
        ids.add(key)
        result.append({"id": key, "rect": _rect(item.get("rect"), size),
            "luma": number(item.get("luma", 0), "luma reduction", 0, 1),
            "chroma": number(item.get("chroma", 0), "chroma reduction", 0, 1),
            "preserve_details": number(item.get("preserve_details", .8), "preserve_details", 0, 1),
            "feather": number(item.get("feather", 12), "zone feather", 0, 64)})
    return sorted(result, key=lambda item: item["id"])


def _edge_pad(image, radius):
    """Replicate crop edges, including one-pixel dimensions, without RGB wraps."""
    w, h = image.size
    result = Image.new(image.mode, (w + radius * 2, h + radius * 2))
    result.paste(image, (radius, radius))
    result.paste(image.crop((0, 0, 1, h)).resize((radius, h), Image.Resampling.NEAREST), (0, radius))
    result.paste(image.crop((w-1, 0, w, h)).resize((radius, h), Image.Resampling.NEAREST), (w+radius, radius))
    result.paste(result.crop((0, radius, result.width, radius+1)).resize((result.width, radius), Image.Resampling.NEAREST), (0, 0))
    result.paste(result.crop((0, radius+h-1, result.width, radius+h)).resize((result.width, radius), Image.Resampling.NEAREST), (0, radius+h))
    return result


def _luma(channels):
    return ImageMath.lambda_eval(lambda e: e["r"] * .299 + e["g"] * .587 + e["b"] * .114,
                                r=channels[0], g=channels[1], b=channels[2])


def _bilateral_tile(image, luma, chroma, preserve_details):
    """5x5 display-RGB bilateral; weights use RGB edges and opaque donors.

    Native tiles include their halo; no downsample, wrapped edges, hallucinated
    texture or fixed skin classification. The colour-distance weights protect
    isoluminant makeup edges as well as luminance edges.
    """
    w, h = image.size
    source = [c.convert("F") for c in image.convert("RGB").split()]
    padded = _edge_pad(image, 2)
    sigma = (6 + 24 * math.sqrt(max(luma, chroma))) * (1 - .75 * preserve_details)
    totals = [Image.new("F", image.size, 0) for _ in range(3)]
    weights = Image.new("F", image.size, 0)
    for dy in range(-2, 3):
        for dx in range(-2, 3):
            shifted = padded.crop((2+dx, 2+dy, 2+dx+w, 2+dy+h))
            difference = _maximum_difference(image.convert("RGB"), shifted.convert("RGB"))
            spatial = math.exp(-(dx*dx+dy*dy) / (2*1.25*1.25))
            lookup = [round(255 * spatial * math.exp(-(v*v) / (2*sigma*sigma))) for v in range(256)]
            weight = ImageChops.multiply(difference.point(lookup), shifted.getchannel("A").point([0]*255+[255])).convert("F")
            weights = ImageMath.lambda_eval(lambda e: e["a"]+e["b"], a=weights, b=weight)
            totals = [ImageMath.lambda_eval(lambda e: e["a"]+e["b"]*e["w"], a=a, b=b.convert("F"), w=weight)
                      for a, b in zip(totals, shifted.convert("RGB").split())]
    filtered = [ImageMath.lambda_eval(lambda e: e["a"] / e["max"](e["w"], 1), a=a, w=weights) for a in totals]
    old_y, new_y = _luma(source), _luma(filtered)
    result = [ImageMath.lambda_eval(lambda e: e["s"] + luma*(e["ny"]-e["oy"])
                    + chroma*((e["f"]-e["ny"])-(e["s"]-e["oy"])) + .5,
                    s=s, f=f, ny=new_y, oy=old_y).convert("L") for s, f in zip(source, filtered)]
    result = Image.merge("RGB", result).convert("RGBA")
    result.putalpha(image.getchannel("A"))
    result.info = dict(image.info)
    return result


def _cpu_filter(base, rect, zone):
    x, y, w, h = rect
    result = base.crop((x, y, x+w, y+h))
    if not zone["luma"] and not zone["chroma"]:
        return result
    for ty in range(y, y+h, TILE):
        for tx in range(x, x+w, TILE):
            right, bottom = min(x+w, tx+TILE), min(y+h, ty+TILE)
            bounds = (max(0, tx-2), max(0, ty-2), min(base.width, right+2), min(base.height, bottom+2))
            cropped = base.crop(bounds)
            filtered = _bilateral_tile(cropped, zone["luma"], zone["chroma"], zone["preserve_details"])
            filtered = filtered.crop((tx-bounds[0], ty-bounds[1], right-bounds[0], bottom-bounds[1]))
            result.paste(filtered, (tx-x, ty-y))
    result.info = dict(base.info)
    return result


def _resize_image(image, size, method, sharpen):
    if image.size == tuple(size) and not sharpen:
        return image.copy()
    # Float premultiplication avoids both invisible-colour fringes and the
    # independent 8-bit clipping of RGBa/alpha under negative-lobed kernels.
    if image.size == tuple(size):
        output = image.copy()
    else:
        alpha = image.getchannel("A").convert("F")
        resampled_alpha = alpha.resize(size, METHODS[method])
        channels = []
        for channel in image.convert("RGB").split():
            premultiplied = ImageMath.lambda_eval(lambda e: e["c"]*e["a"]/255.,
                c=channel.convert("F"), a=alpha).resize(size, METHODS[method])
            channels.append(ImageMath.lambda_eval(lambda e: e["p"]*255./e["max"](e["a"], 1e-6)
                * (e["a"] > 0) + .5, p=premultiplied, a=resampled_alpha).convert("L"))
        output = Image.merge("RGB", channels).convert("RGBA")
        output.putalpha(ImageMath.lambda_eval(lambda e: e["a"]+.5, a=resampled_alpha).convert("L"))
    if sharpen:
        opaque = output.getchannel("A").point([0]*255+[255])
        # Radius-one full donor footprint stays opaque; do not sharpen fringes.
        opaque = opaque.filter(ImageFilter.MinFilter(3))
        rgb = output.convert("RGB")
        detailed = rgb.filter(ImageFilter.UnsharpMask(radius=.7, percent=round(sharpen*60), threshold=3))
        rgb = Image.composite(detailed, rgb, opaque)
        rgb.putalpha(output.getchannel("A"))
        output = rgb
    output.info = dict(image.info)
    return output


def _dump(value):
    return (json.dumps(value, ensure_ascii=False, sort_keys=True, allow_nan=False) + "\n").encode("utf-8")


class Finishing:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def finishing_defaults(self, expected_version=None):
        with project_lock(self.root):
            self.project._reload()
            if expected_version is not None:
                self.project._expect(expected_version)
            self.project._integrity()
            return {"defaults": copy.deepcopy(DEFAULT_ZONE), "bounds": {"max_zones": MAX_ZONES,
                "luma": [0, 1], "chroma": [0, 1], "preserve_details": [0, 1], "feather": [0, 64],
                "max_resize_pixels": MAX_RESIZE_PIXELS, "max_cpu_region_pixels": MAX_CPU_FILTER_PIXELS,
                "resize_scale": [.25, 4], "sharpen": [0, 1]},
                "methods": list(METHODS), "engines": ["cpu_bilateral", "photocraft_guided"],
                "default_engine": "cpu_bilateral", "models_loaded": False, "gpu_used": False,
                "resize_is_separate_artifact": True, "automatic_adoption": False}

    def finishing_preview(self, expected_version, zones, mask_id=None, photocraft_cli=None):
        if photocraft_cli is not None and (not isinstance(photocraft_cli, str) or not photocraft_cli.strip()):
            raise WorkflowError("invalid_argument", "photocraft_cli must be an explicitly configured executable path.")
        with project_lock(self.root):
            native = Retouch(self.project)
            base = native._load(expected_version)
            zones = _zones(zones, base.size)
            allowed = native._mask(base, expected_version, mask_id)
            # Confirmed hard protection continues to apply to native finishing,
            # even when the caller supplies no optional quality mask.
            ancestors, cursor = set(), self.project._version()
            while cursor:
                if cursor["id"] in ancestors:
                    raise WorkflowError("integrity_error", "Version lineage contains a cycle.")
                ancestors.add(cursor["id"])
                cursor = self.project._version(cursor["parent_id"]) if cursor["parent_id"] else None
            protected_regions = []
            from .treatment import Treatment
            workflow = Treatment(self.project)
            for item in reversed(self.project.data.get("treatments", [])):
                if item["source_version"] in ancestors:
                    treatment = workflow._treatment(item["id"])
                    workflow._confirmation(treatment, required=True)
                    if treatment["native_size"] != list(base.size):
                        raise WorkflowError("frame_changed", "Prepare native finishing protection on the current canvas.")
                    protected_regions = [copy.deepcopy(region) for objective in treatment["objectives"] for region in objective["protect"]]
                    break
            protection = Image.new("L", base.size, 0)
            draw = ImageDraw.Draw(protection)
            for region in protected_regions:
                x, y, w, h = region["rect"]
                draw.rectangle((x, y, x+w-1, y+h-1), fill=255)
            allowed = ImageChops.subtract(allowed, protection)
            totals = [Image.new("F", base.size, 0) for _ in range(3)]
            weights = Image.new("F", base.size, 0)
            engines, cpu_pixels = [], 0
            for zone in zones:
                if not zone["luma"] and not zone["chroma"]:
                    continue
                x, y, w, h = zone["rect"]
                box = (x, y, x+w, y+h)
                weight = ImageChops.multiply(_zone_weight((w, h), zone["feather"], "rect"), allowed.crop(box))
                if zone["feather"]:
                    weight = ImageChops.darker(weight, weight.filter(ImageFilter.GaussianBlur(zone["feather"])))
                if not weight.getbbox():
                    continue
                bbox = weight.getbbox()
                native_rect = [x+bbox[0], y+bbox[1], bbox[2]-bbox[0], bbox[3]-bbox[1]]
                px, py, pw, ph = native_rect
                engine = "cpu_bilateral"
                if photocraft_cli is not None:
                    # The host filter's complete finite reach is 34 native px.
                    halo = (max(0, px-36), max(0, py-36), min(base.width, px+pw+36), min(base.height, py+ph+36))
                    context = base.crop(halo)
                    if context.getchannel("A").getextrema() == (255, 255):
                        from adapters.photocraft import AdapterError
                        from adapters.photocraft_finishing import reduce_noise
                        params = {"strength": zone["luma"]*10, "preserveDetails": zone["preserve_details"]*100,
                            "reduceColorNoise": zone["chroma"]*100, "sharpenDetails": 0, "removeJpegArtifact": False}
                        try:
                            filtered = reduce_noise(photocraft_cli, context, params, self.root / ".finishing-tmp")
                        except AdapterError as exc:
                            raise WorkflowError("finishing_adapter_failed", str(exc)) from exc
                        filtered = filtered.crop((px-halo[0], py-halo[1], px+pw-halo[0], py+ph-halo[1]))
                        engine = "photocraft_guided"
                    else:
                        filtered = None
                else:
                    filtered = None
                if filtered is None:
                    cpu_pixels += pw*ph
                    if cpu_pixels > MAX_CPU_FILTER_PIXELS:
                        raise WorkflowError("finishing_work_budget", "CPU fallback is limited to 4 million active region pixels per request; split responsibility regions or explicitly use the configured PhotoCraft CPU filter.")
                    filtered = _cpu_filter(base, native_rect, zone)
                if native_rect != zone["rect"]:
                    whole_zone = base.crop(box)
                    whole_zone.paste(filtered, (bbox[0], bbox[1]))
                    filtered = whole_zone
                engines.append({"zone_id": zone["id"], "engine": engine})
                weight = ImageMath.lambda_eval(lambda e: e["w"] / 255., w=weight.convert("F"))
                weights.paste(ImageMath.lambda_eval(lambda e: e["a"]+e["w"], a=weights.crop(box), w=weight), (x, y))
                for total, before, after in zip(totals, base.crop(box).convert("RGB").split(), filtered.convert("RGB").split()):
                    total.paste(ImageMath.lambda_eval(lambda e: e["a"]+(e["b"]-e["s"])*e["w"],
                        a=total.crop(box), b=after.convert("F"), s=before.convert("F"), w=weight), (x, y))
            channels = [ImageMath.lambda_eval(lambda e: e["s"]+e["d"] / e["max"](e["w"], 1)+.5,
                s=s.convert("F"), d=d, w=weights).convert("L") for s, d in zip(base.convert("RGB").split(), totals)]
            candidate = Image.merge("RGB", channels).convert("RGBA")
            candidate.putalpha(base.getchannel("A"))
            candidate.info = dict(base.info)
            source = self.project._version()
            parameters = {"finishing": "native_noise_v1", "zones": zones, "engines": engines,
                "method": "same_source_normalized_regions", "mask_id": mask_id, "protected_regions": protected_regions,
                "source_version": expected_version, "source_sha256": source["image"]["sha256"]}
            # Zone weights have already been applied once. Only this hard union
            # is used for the replay layer, so feather/soft masks are not squared.
            union = ImageMath.lambda_eval(lambda e: (e["w"] > 0) * 255, w=weights).convert("L")
            job = {"rect": [0, 0, *base.size], "mapping": {"input_size": list(base.size), "origin": [0, 0]}}
            result, patch, effective, checks = composite_patch(base, candidate, job, union)
            difference = _maximum_difference(base, result)
            nonopaque = base.getchannel("A").point([255]*255+[0])
            if (base.getchannel("A").tobytes() != result.getchannel("A").tobytes()
                    or base.info.get("icc_profile") != result.info.get("icc_profile")
                    or ImageChops.multiply(difference, nonopaque).getbbox()
                    or ImageChops.multiply(difference, protection).getbbox()):
                raise WorkflowError("protection_failed", "Finishing changed hard protection, transparency or ICC.")
            before_stats, before_clipping = _stats(base)
            after_stats, after_clipping = _stats(result)
            diagnostics = {"operation": "noise_finishing", **copy.deepcopy(parameters),
                "frame_preserved": True, "alpha_preserved": True, "icc_preserved": True,
                "nonopaque_rgba_exact": True, "hard_protection_rgba_exact": True,
                "outside_mask_rgba_exact": checks["outside_mask_rgba_exact"],
                "changed_bbox": difference.getbbox(), "changed_pixels": sum(difference.histogram()[1:]),
                "channel_before": before_stats, "channel_after": after_stats,
                "clipping_before": before_clipping, "clipping_after": after_clipping,
                "smoothing": bool(engines), "edge_preserving": True, "gpu_used": False,
                "models_loaded": False, "engine_by_zone": engines, "texture_reconstruction": False,
                "cpu_region_pixels": cpu_pixels, "cpu_region_pixel_limit": MAX_CPU_FILTER_PIXELS,
                "geometry_changed": False, "automatic_adoption": False, "visual_acceptance": "pending"}
            checks.update({"alpha_preserved": True, "icc_preserved": True,
                "nonopaque_rgba_exact": True, "hard_protection_rgba_exact": True, "geometry_unchanged": True})
            version = self.project._add_version(result, "composite", "Native edge-preserving noise finishing",
                self.project._confirmed_plan(), checks, base_image=source["image"], patch_image=image_asset(self.root, patch),
                effective_mask=image_asset(self.root, effective), parameters=parameters)
            from .quality import Quality
            quality = Quality(self.project)
            for collection in ("quality_masks", "quality_reports", "quality_issues", "quality_presets"):
                self.project.data.setdefault(collection, [])
            crops = []
            for zone in zones:
                x, y, w, h = zone["rect"]
                cw, ch = min(w, 512), min(h, 512)
                crops.append([x+(w-cw)//2, y+(h-ch)//2, cw, ch])
            report = quality._make_report(version, source, rects=crops or None, diagnostics=diagnostics)
            self.project._event("finishing_preview_staged", version_id=version["id"], report_id=report["id"])
            self.project._save()
            return {"version": self.project._public_version(version), "report": report,
                "diagnostics": diagnostics, "mask_id": mask_id}

    def _record(self, collection, record):
        self.project.data.setdefault(collection, []).append(record)
        write_new(self.root / collection / (record["id"]+".json"), _dump(record))
        return record

    def _resize(self, resize_id, expected_version):
        native = Retouch(self.project)
        native._load(expected_version)
        self.project.data.setdefault("resize_artifacts", [])
        record = self.project._find("resize_artifacts", resize_id)
        self.project._verify_record("resize_artifacts", record)
        source = self.project._version(record["source_version"])
        self.project._integrity(source)
        if source["id"] != expected_version or source["image"]["sha256"] != record["source_sha256"]:
            raise WorkflowError("stale_resize", "Return to the exact stable source or prepare a resize from the current master.")
        if record["project_id"] != self.project.data["project_id"] or record["source_image"] != source["image"]:
            raise WorkflowError("integrity_error", "The derived resize no longer matches its immutable source.")
        for asset in [record["image"], record["whole_preview"], *[a for c in record["crops"] for a in (c["before"], c["after"])]]:
            verify_asset(self.root, asset)
        return record

    def _public_resize(self, record):
        result = copy.deepcopy(record)
        result["image_path"] = str(verify_asset(self.root, record["image"]))
        result["whole_preview_path"] = str(verify_asset(self.root, record["whole_preview"]))
        for crop in result["crops"]:
            crop["before_path"] = str(verify_asset(self.root, crop["before"]))
            crop["after_path"] = str(verify_asset(self.root, crop["after"]))
        reviews = [item for item in self.project.data.get("resize_reviews", []) if item["resize_id"] == record["id"]]
        for review in reviews:
            self.project._verify_record("resize_reviews", review)
        result["visual_review"] = copy.deepcopy(reviews[-1]) if reviews else {"state": "pending"}
        return result

    def resize_prepare(self, expected_version, target_size, method="lanczos", sharpen=0, detail_rects=None):
        if not isinstance(method, str) or method not in METHODS:
            raise WorkflowError("invalid_argument", "Resize method must be lanczos or bicubic.")
        target = size_pair(target_size, "target_size")
        if target[0]*target[1] > MAX_RESIZE_PIXELS:
            raise WorkflowError("image_too_large", "Derived resize is limited to 40 million pixels.")
        sharpen = number(sharpen, "resize sharpen", 0, 1)
        with project_lock(self.root):
            base = Retouch(self.project)._load(expected_version)
            if abs(target[0]*base.height-target[1]*base.width) > max(base.size):
                raise WorkflowError("aspect_ratio_mismatch", "A resized delivery must preserve the stable source aspect ratio within one pixel.")
            scale = [target[0]/base.width, target[1]/base.height]
            if any(v < .25 or v > 4 for v in scale):
                raise WorkflowError("invalid_argument", "Resize scale must stay between 0.25 and 4 times the stable source.")
            result = _resize_image(base, target, method, sharpen)
            preview = result.copy()
            if preview.height > 720:
                preview = preview.resize((max(1, round(preview.width*720/preview.height)), 720), Image.Resampling.LANCZOS)
                preview.info = dict(base.info)
            crops = []
            # The original and output crops are both native 1:1. Their source
            # mapping is explicit; they are not a misleading equal-size overlay.
            if detail_rects is None:
                selected_rects = []
                for label, cx, cy in (("center", .5, .5), ("upper", .5, .2), ("lower", .5, .8)):
                    sw, sh = min(320, base.width), min(240, base.height)
                    sx = min(base.width-sw, max(0, round(cx*base.width-sw/2)))
                    sy = min(base.height-sh, max(0, round(cy*base.height-sh/2)))
                    selected_rects.append((label, [sx, sy, sw, sh]))
            else:
                if not isinstance(detail_rects, list) or not 1 <= len(detail_rects) <= 12:
                    raise WorkflowError("invalid_argument", "Select 1 to 12 native detail rectangles for resize review.")
                selected_rects = [("detail-"+str(i+1), _rect(rect, base.size)) for i, rect in enumerate(detail_rects)]
                if any(max(rect[2:]) > 1024 for _, rect in selected_rects):
                    raise WorkflowError("invalid_argument", "Native resize detail crops must be at most 1024 pixels per side.")
            for label, (sx, sy, sw, sh) in selected_rects:
                ox, oy = round(sx*scale[0]), round(sy*scale[1])
                ow, oh = min(target[0]-ox, max(1, round(sw*scale[0]))), min(target[1]-oy, max(1, round(sh*scale[1])))
                crops.append({"id": label, "source_rect": [sx, sy, sw, sh], "output_rect": [ox, oy, ow, oh],
                    "native_pixels": True, "before": image_asset(self.root, base.crop((sx, sy, sx+sw, sy+sh))),
                    "after": image_asset(self.root, result.crop((ox, oy, ox+ow, oy+oh)))})
            source = self.project._version()
            record = {"id": identifier("resize"), "created_at": now(), "project_id": self.project.data["project_id"],
                "source_version": expected_version, "source_sha256": source["image"]["sha256"], "source_image": source["image"],
                "source_size": list(base.size), "target_size": list(target), "method": method, "sharpen": sharpen,
                "mapping": {"kind": "pixel_center_scale", "scale": scale,
                    "source_to_output": "(source_center+0.5)*scale-0.5", "output_to_source": "(output_center+0.5)/scale-0.5",
                    "origin": [0, 0], "crop": None},
                "alpha_policy": "premultiplied_resampling; native-size zero-sharpen is exact; sharpening excludes nonopaque edges",
                "icc_sha256": source["image"].get("icc_sha256"), "image": image_asset(self.root, result),
                "whole_preview": image_asset(self.root, preview), "crops": crops,
                "diagnostics": {"icc_preserved": result.info.get("icc_profile") == base.info.get("icc_profile"),
                    "alpha_resampled": list(base.size) != list(target), "frame_version_created": False,
                    "identity_rgba_exact": result.tobytes() == base.tobytes() if result.size == base.size else None,
                    "learned_detail": False, "models_loaded": False, "gpu_used": False},
                "user_acceptance": "pending", "training_authorized": False, "automatic_adoption": False}
            self._record("resize_artifacts", record)
            self.project._event("resize_prepared", resize_id=record["id"], source_version=expected_version)
            self.project._save()
            return {"resize": self._public_resize(record)}

    def resize_preview(self, resize_id, expected_version):
        with project_lock(self.root):
            return {"resize": self._public_resize(self._resize(resize_id, expected_version))}

    def resize_review(self, resize_id, expected_version, state, notes, observed_assets):
        if not isinstance(state, str) or state not in {"passed", "failed"} or not isinstance(notes, str) or not notes.strip() or len(notes) > 4000:
            raise WorkflowError("invalid_argument", "Record passed/failed and nonempty actual resize observations.")
        with project_lock(self.root):
            record = self._resize(resize_id, expected_version)
            required = sorted({record["whole_preview"]["sha256"], *[a["sha256"] for c in record["crops"] for a in (c["before"], c["after"])]})
            if (not isinstance(observed_assets, list) or any(not isinstance(a, str) for a in observed_assets)
                    or sorted(set(observed_assets)) != required):
                raise WorkflowError("resize_observation_required", "Actually inspect the resized whole preview and each native source/output crop, then bind their exact asset hashes.")
            review = {"id": identifier("resize-review"), "created_at": now(), "resize_id": resize_id,
                "source_version": expected_version, "image_sha256": record["image"]["sha256"], "state": state,
                "notes": notes.strip(), "observed_assets": required, "user_acceptance": "pending", "training_authorized": False}
            self._record("resize_reviews", review)
            self.project._event("resize_reviewed", resize_id=resize_id, state=state)
            self.project._save()
            return {"resize": self._public_resize(record), "review": review}

    def resize_export(self, resize_id, expected_version, output_directory, require_accepted=False):
        if not isinstance(require_accepted, bool) or not isinstance(output_directory, str) or not output_directory.strip():
            raise WorkflowError("invalid_argument", "Supply output_directory and boolean require_accepted.")
        target = Path(output_directory).expanduser().resolve()
        if target == self.root or self.root.is_relative_to(target):
            raise WorkflowError("invalid_path", "A resize delivery cannot contain its source project.")
        if target.is_relative_to(self.root) and not target.is_relative_to(self.root / "exports"):
            raise WorkflowError("invalid_path", "Deliveries inside a project must be under exports.")
        if target.exists() or target.is_symlink():
            raise WorkflowError("export_exists", "Choose a new delivery directory; existing outputs are never replaced.")
        with project_lock(self.root):
            record = self._resize(resize_id, expected_version)
            public = self._public_resize(record)
            if require_accepted:
                self.project._require_ready(self.project._version(expected_version))
                if public["visual_review"]["state"] != "passed":
                    raise WorkflowError("resize_review_required", "The derived output needs its own completed native visual review.")
            image = load_image(verify_asset(self.root, record["image"]))
            if list(image.size) != record["target_size"] or image.info.get("icc_profile") != load_image(verify_asset(self.root, record["source_image"])).info.get("icc_profile"):
                raise WorkflowError("integrity_error", "Derived image dimensions or ICC differ from its saved resize record.")
            target.parent.mkdir(parents=True, exist_ok=True)
            temporary = Path(tempfile.mkdtemp(prefix=".natural-shaping-resize-", dir=target.parent))
            try:
                path = temporary / "result.png"
                write_new(path, png_bytes(image))
                reopened = load_image(path)
                if (reopened.size != image.size or reopened.tobytes() != image.tobytes()
                        or reopened.info.get("icc_profile") != image.info.get("icc_profile")):
                    raise WorkflowError("export_verification_failed", "Reopened resized PNG differs from the reviewed derived image.")
                manifest = {"schema": "natural-shaping.resized-delivery/v1", "created_at": now(),
                    "resize_id": resize_id, "project_id": record["project_id"], "source_version": expected_version,
                    "source_sha256": record["source_sha256"], "source_size": record["source_size"],
                    "target_size": record["target_size"], "mapping": record["mapping"], "method": record["method"],
                    "sharpen": record["sharpen"], "alpha_policy": record["alpha_policy"], "icc_sha256": record["icc_sha256"],
                    "file": "result.png", "sha256": file_digest(path), "png_rgba_exact": True,
                    "delivery_state": "derived_from_accepted_source" if require_accepted else "candidate",
                    "visual_review": public["visual_review"], "user_acceptance": "pending", "training_authorized": False}
                write_new(temporary / "manifest.json", _dump(manifest))
                if target.exists() or target.is_symlink():
                    raise WorkflowError("export_exists", "The output appeared during delivery; refusing to replace it.")
                temporary.rename(target)
            finally:
                if temporary.exists():
                    shutil.rmtree(temporary)
            self.project._event("resize_exported", resize_id=resize_id, delivery_state=manifest["delivery_state"])
            self.project._save()
            return {"directory": str(target), "path": str(target / "result.png"),
                "manifest_path": str(target / "manifest.json"), "manifest": manifest}
