"""A saved portrait or figurine starting point applied to the current photo plan."""
from pathlib import Path
import json
import tempfile

from PIL import Image, ImageChops, ImageStat

from .comparison import build, comparison_path, publish_comparisons
from .edge_registration import apply_verified_registration, recover_canvas
from .edge_return import save_new_png
from .errors import WorkflowError
from .images import _inward_feather, composite_patch, load_image, match_profile, number
from .personal_presets import _recipe
from .presets import portable_text, recipe_id, text
from .quality import _boundary, _edge_error
from .retouch import _parameters, _tone
from .storage import _is_link_or_reparse, _publish_asset_no_replace, atomic_json, digest, file_digest, publish_verified_copy
from .tone_presets import _subject
from .workflow_presets import delivery_settings, load_favorite


PREPARE = "photo_workflow_prepare"
READ = "photo_workflow_read"
RENDER = "photo_workflow_render"
ACCEPT = "photo_workflow_accept_preview"
MAX_PIXELS = 24_000_000
MAX_TARGETS = 6
GENTLE_DARKENING_LIMIT = 32
PORTRAIT_TONE_REGIONS = {
    "face_neck": ("face", {"exposure": .32, "shadows": .16, "highlights": -.07, "warmth": -.13}),
    "arm": ("skin", {"exposure": .13, "shadows": .06, "warmth": -.32, "saturation": -.06}),
    "background": ("background", {"exposure": -.27, "highlights": -.34, "saturation": -.12}),
}


def _box(values, size, label):
    """Convert normalized end coordinates to a native half-open rectangle."""
    if not isinstance(values, list) or len(values) != 4:
        raise WorkflowError("invalid_rectangle", label + "需要四个归一化边界。")
    x0, y0, x1, y1 = (number(value, label, 0, 1) for value in values)
    w, h = size
    box = (round(w*x0), round(h*y0), round(w*x1), round(h*y1))
    if box[2] - box[0] < 4 or box[3] - box[1] < 4:
        raise WorkflowError("invalid_rectangle", label + "太小。")
    return box


def _subbox(box, crop, label):
    if not (crop[0] <= box[0] and crop[1] <= box[1] and crop[2] >= box[2] and crop[3] >= box[3]):
        raise WorkflowError("invalid_rectangle", label + "须在最终取景内。")
    return [edge - crop[i % 2] for i, edge in enumerate(box)]


def _plan(plan, size, subject):
    fields = {"crop", "target", "extra_targets", "protect", "review", "direction", "gentle_darkening",
              "tone_regions", "image_context"}
    if not isinstance(plan, dict) or set(plan) - fields:
        raise WorkflowError("invalid_argument", "当前照片方案格式无效。")
    w, h = size
    crop = (0, 0, w, h) if plan.get("crop") is None else _box(plan["crop"], size, "构图")
    mask_rects = plan.get("protect", [])
    if not isinstance(mask_rects, list) or len(mask_rects) > 12:
        raise WorkflowError("invalid_argument", "硬保护最多支持十二个区域。")
    extras = plan.get("extra_targets", [])
    if not isinstance(extras, list) or len(extras) >= MAX_TARGETS:
        raise WorkflowError("invalid_argument", f"修复范围最多支持 {MAX_TARGETS} 个区域。")
    direction = plan.get("direction", "")
    if not isinstance(direction, str):
        raise WorkflowError("invalid_argument", "本图要求须为文字。")
    direction = portable_text(text(direction, "本图要求", 600)) if direction.strip() else ""
    tone_regions = plan.get("tone_regions", {})
    if not isinstance(tone_regions, dict) or set(tone_regions) - PORTRAIT_TONE_REGIONS.keys():
        raise WorkflowError("invalid_argument", "真人光色范围有未知区域。")
    image_context = plan.get("image_context")
    if subject == "figurine" and (plan.get("target") is not None or extras or mask_rects or direction
                                  or plan.get("gentle_darkening") or tone_regions or image_context is not None):
        raise WorkflowError("figurine_geometry_locked", "手办流程只接受裁切、原片光色和检查区域。")
    target = None if plan.get("target") is None else _subbox(_box(plan["target"], size, "修复范围"), crop, "修复范围")
    targets = [target] if target else []
    targets.extend(_subbox(_box(box, size, "追加修复范围"), crop, "追加修复范围") for box in extras)
    protect = [_subbox(_box(box, size, "硬保护"), crop, "硬保护") for box in mask_rects]
    if (extras or protect or direction or image_context is not None) and not target:
        raise WorkflowError("invalid_argument", "请先划定局部候选的修复范围。")
    width, height = crop[2]-crop[0], crop[3]-crop[1]
    review = target or [width // 4, height // 4, width - width // 4, height - height // 4]
    if plan.get("review") is not None:
        review = _subbox(_box(plan["review"], size, "检查局部"), crop, "检查局部")
    geometry = {"crop": list(crop), "target": target, "targets": targets, "protect": protect, "review": review,
                "dimensions": [width, height]}
    if tone_regions:
        geometry["tone_regions"] = {key: _subbox(_box(box, size, "真人光色"), crop, "真人光色")
                                    for key, box in tone_regions.items()}
    if image_context is not None:
        geometry["image_context"] = _subbox(_box(image_context, size, "Image 参考裁片"), crop, "Image 参考裁片")
    return geometry, direction


def _bounding_box(targets):
    left, top, right, bottom = zip(*targets)
    return [min(left), min(top), max(right), max(bottom)]


def _targets(geometry):
    # Tasks already reviewed and saved with just one target still use its original mask.
    if "targets" in geometry:
        return geometry["targets"]
    target = geometry["target"]
    return [target] if target else []


def _gentle_regions(value, count):
    if (not isinstance(value, list) or len(value) > count
            or any(type(index) is not int or not 1 <= index <= count for index in value)
            or len(set(value)) != len(value)):
        raise ValueError("Invalid gentle darkening regions")
    return sorted(value)


def _guide_rect(targets, size, marked_context=None):
    x, y, x1, y1 = _bounding_box(targets)
    if marked_context is None:
        margin = max(32, round(max(x1-x, y1-y)*.65))
        w, h = size
        context = [max(0, x-margin), max(0, y-margin), min(w, x1+margin), min(h, y1+margin)]
    else:
        context = marked_context
        _subbox((x, y, x1, y1), context, "修复范围")
    guide_size = context[2]-context[0], context[3]-context[1]
    editable = _mask(guide_size, [_relative(box, context) for box in targets], ())
    if editable.histogram()[255] > .6*guide_size[0]*guide_size[1]:
        raise WorkflowError("candidate_alignment_context", "修复范围占比过大，需保留可供对位的周边内容。")
    return context


def _portrait_master(before, curve, regions):
    if not regions:
        return _tone(before, curve)
    from .lighting import _compose, _zones
    marks = []
    for name, (x, y, x1, y1) in regions.items():
        role, parameters = PORTRAIT_TONE_REGIONS[name]
        width, height = x1 - x, y1 - y
        marks.append({"id": name.replace("_", "-"), "role": role, "rect": [x, y, width, height],
                      "parameters": parameters, "feather": min(180, max(1, min(width, height) // 3)),
                      "color_preservation": .35})
    return _compose(before, curve, _zones(marks, before.size))


def _relative(box, context):
    return [edge - context[i % 2] for i, edge in enumerate(box)]


def _prompt(recipe, targets, context, protected, direction):
    protect_text = " / ".join(recipe["protect"])
    masks = []
    for a, b, c, d in protected:
        for x, y, x1, y1 in targets:
            overlap = [max(a,x), max(b,y), min(c,x1), min(d,y1)]
            if overlap[0] < overlap[2] and overlap[1] < overlap[3]:
                masks.append(str(_relative(overlap, context)))
    zones = " / ".join(f"{i}: {_relative(box, context)}" for i,box in enumerate(targets,1))
    return (f"Edit the supplied {context[2]-context[0]} by {context[3]-context[1]} crop at its exact framing. "
            f"Make changes only inside these numbered regions (left, top, right, bottom): {zones}. "
            "Keep all pixels between marked regions unchanged. "
            "Keep identity, makeup, costume, fingers, material and original colour outside the intended edit. "
            "The surrounding area is used for registration and must remain in the same position. "
            + (f"Keep these protected parts unchanged: {protect_text}. " if protect_text else "")
            + (f"Keep pixels within these hard protection rectangles: {'; '.join(masks)}. " if masks else "")
            + recipe["prompt"]
            + (f"\nInstructions for this photo: {direction}" if direction else ""))


def _manifest_digest(row):
    return digest(json.dumps(row, sort_keys=True, ensure_ascii=False, allow_nan=False, separators=(",", ":")).encode("utf-8"))


def photo_workflow_prepare(source, source_sha256, job, library_root, subject_kind, plan):
    subject = _subject(subject_kind)
    item = load_favorite(library_root, subject)["preset"]
    source = Path(source).resolve()
    if not source.is_file() or file_digest(source) != source_sha256:
        raise WorkflowError("photo_source_changed", "原片已变化，请重新读取画面并核对方案。")
    image = load_image(source)
    if file_digest(source) != source_sha256:
        raise WorkflowError("photo_source_changed", "读取过程中原片发生变化。")
    if image.width*image.height > MAX_PIXELS:
        raise WorkflowError("image_too_large", "预设修图暂支持不超过 2400 万像素。")
    if image.getchannel("A").getextrema() != (255, 255):
        raise WorkflowError("invalid_argument", "请选择完整的不透明原片。")
    geometry, direction = _plan(plan, image.size, subject)
    try:
        gentle = _gentle_regions(plan.get("gentle_darkening", []), len(geometry["targets"]))
    except ValueError as exc:
        raise WorkflowError("invalid_argument", "轻压暗须选择本图已有的修复区。") from exc
    recipe = _recipe(item["recipe"])
    curve = _parameters(item["parameters"])
    export = delivery_settings(item.get("delivery"))
    crop = geometry["crop"]
    before = image.crop(crop)
    targets = geometry["targets"]
    context = _guide_rect(targets, before.size, geometry.get("image_context")) if targets else None
    master = _portrait_master(before, curve, geometry.get("tone_regions", {}))
    assets = {"before.png": before, "master.png": master}
    changed_frame = tuple(crop) != (0, 0, *image.size)
    if changed_frame:
        assets["original.png"] = image
    if context:
        assets["model-guide.png"] = master.crop(context)
    prompt = _prompt(recipe, targets, context, geometry["protect"], direction) if context else None
    root = Path(job).resolve()
    if not root.parent.is_dir():
        raise WorkflowError("invalid_destination", "请选择已有的项目目录。")
    try:
        root.mkdir()
    except FileExistsError as exc:
        raise WorkflowError("destination_exists", "此任务目录已存在。") from exc
    for name, raster in assets.items():
        save_new_png(raster, root/name)
    record = dict(schema=1, source_sha256=source_sha256, subject_kind=subject, favorite=item["label"],
                  tone=curve, recipe=recipe, delivery=export, geometry=geometry, changed_frame=changed_frame,
                  context=context, prompt=prompt, assets={name: file_digest(root/name) for name in assets})
    if len(targets)>1:
        record["multi_region_blend"] = True
    if gentle:
        record["gentle_darkening"] = gentle
    record["integrity"] = _manifest_digest(record)
    atomic_json(root/"photo-workflow.json", record)
    return _summary(root, record)


def _read(job):
    root = Path(job).resolve()
    manifest = root/"photo-workflow.json"
    try:
        if _is_link_or_reparse(manifest) or manifest.stat().st_size > 32_000:
            raise ValueError()
        row = json.loads(manifest.read_text("utf-8"))
        integrity = row.pop("integrity")
        if row["schema"] != 1 or integrity != _manifest_digest(row):
            raise ValueError()
        expected = {"before.png", "master.png"}
        if row["changed_frame"]:
            expected.add("original.png")
        if row["context"]:
            expected.add("model-guide.png")
        if set(row["assets"]) != expected or row["subject_kind"] not in ("figurine", "portrait"):
            raise ValueError()
        targets = _targets(row["geometry"])
        gentle = _gentle_regions(row.get("gentle_darkening", []), len(targets))
        if row["subject_kind"] == "figurine" and (row["context"] or targets or gentle):
            raise ValueError()
        for name, fingerprint in row["assets"].items():
            path = root/name
            if _is_link_or_reparse(path) or file_digest(path) != fingerprint:
                raise ValueError()
    except (ValueError, OSError, TypeError, KeyError, AttributeError) as exc:
        raise WorkflowError("photo_workflow_integrity", "任务或参考素材已变化，请重新准备。") from exc
    return root, row


def _summary(root, row):
    return {"job": str(root), "preset": row["favorite"], "needs_candidate": bool(row["context"]),
            "guide": str(root/"model-guide.png") if row["context"] else None,
            "prompt": row["prompt"], "delivery": row["delivery"], "subject_kind": row["subject_kind"],
            "geometry": row["geometry"], "gentle_darkening": row.get("gentle_darkening", [])}


def photo_workflow_read(job):
    return _summary(*_read(job))


def _mask(size, targets, protection):
    mask = Image.new("L", size)
    for target in targets:
        mask.paste(255, tuple(target))
    for rect in protection:
        mask.paste(0, tuple(rect))
    return mask


def _region_feather(target, minimum, adaptive):
    x, y, x1, y1 = target
    return min(256,max(minimum,round(.15*min(x1-x,y1-y)))) if adaptive else minimum


def _region_matte(size, target, protect, width):
    x, y, x1, y1 = target
    # Match the native canvas at its edges and keep one zero neighbour elsewhere.
    box = (max(0,x-1), max(0,y-1), min(size[0],x1+1), min(size[1],y1+1))
    local_size = (box[2]-box[0],box[3]-box[1])
    mask = _mask(local_size, (_relative(target,box),), [_relative(rect,box) for rect in protect])
    return box, _inward_feather(mask,width) if width else mask


def _soften_regions(size, targets, protect, minimum, strengths, adaptive):
    """Merge inward ramps so disjoint edits cannot leave a hard rectangular seam."""
    merged = Image.new("L",size)
    widths = []
    for target, strength in zip(targets, strengths):
        width = _region_feather(target,minimum,adaptive)
        widths.append(width)
        if not strength:
            continue
        box, local = _region_matte(size,target,protect,width)
        if strength != 1:
            local = local.point([round(value*strength) for value in range(256)])
        merged.paste(ImageChops.lighter(merged.crop(box),local),box[:2])
    return merged, widths


def _gentle_strengths(master, candidate, origin, row):
    targets = _targets(row["geometry"])
    protect = row["geometry"]["protect"]
    recipe = row["recipe"]
    strengths = [1.0]*len(targets)
    for region in row["gentle_darkening"]:
        target = targets[region-1]
        width = _region_feather(target,recipe["feather"],bool(row.get("multi_region_blend")))
        bounds, matte = _region_matte(master.size,target,protect,width)
        patch = candidate.crop(tuple(_relative(bounds,origin)))
        coverage = ImageChops.multiply(matte,patch.getchannel("A"))
        if coverage.getbbox() is None:
            continue
        original = master.crop(bounds).convert("L")
        darkening = ImageChops.subtract(original,patch.convert("L"))
        rendered = ImageChops.multiply(darkening,coverage)
        amount = ImageStat.Stat(rendered,coverage).mean[0]*recipe["opacity"]
        if amount > GENTLE_DARKENING_LIMIT:
            strengths[region-1] = int(100*GENTLE_DARKENING_LIMIT/amount)/100
    return strengths


def _apply_tone_shift(candidate, shifts):
    if not any(shifts):
        return candidate
    layers = [layer.point([max(0, min(255, round(i+shift))) for i in range(256)])
              for layer, shift in zip(candidate.convert("RGB").split(), shifts)]
    return Image.merge("RGBA", (*layers, candidate.getchannel("A")))


def _boundary_match(master, candidate, mask, origin, tone):
    mapped = Image.new("RGBA", master.size)
    mapped.paste(candidate, origin)
    band = ImageChops.multiply(_boundary(mask), mapped.getchannel("A"))
    before = _edge_error(master, mapped, band)
    shifts = [0.0, 0.0, 0.0]
    if tone["enabled"] and band.getbbox():
        a = ImageStat.Stat(master.convert("RGB"), band).mean
        b = ImageStat.Stat(mapped.convert("RGB"), band).mean
        limit, strength = tone["max_shift"], tone["strength"]
        shifts = [max(-limit, min(limit, i-j))*strength for i, j in zip(a, b)]
        candidate = _apply_tone_shift(candidate, shifts)
        mapped.paste(candidate, origin)
    return candidate, {"seam_before": before, "seam_after": _edge_error(master, mapped, band), "tone_shift": shifts}


def _registration_key(candidate, evidence, color, workflow):
    return {"version": 1, "candidate": candidate,
            "integrity": _manifest_digest({"version": 1, "candidate": candidate,
                                           "registration": evidence, "color": color, "workflow": workflow})}


def _read_preview_record(preview, workflow):
    receipt = preview.with_suffix(".json")
    if _is_link_or_reparse(receipt) or receipt.stat().st_size > 32_000:
        raise ValueError("Invalid preview receipt")
    record = json.loads(receipt.read_text("utf-8"))
    if (record["workflow"] != workflow or not isinstance(record["checks"], dict)
            or not isinstance(record["comparisons"], dict)):
        raise ValueError("Preview receipt belongs to another task")
    return record


def _reuse_registration(preview, workflow, candidate, proposed, context, sample):
    if preview is not None:
        try:
            record = _read_preview_record(preview, workflow)
            evidence = record["checks"]["registration"]
            color = {key: record["checks"]["color"][key] for key in ("seam_before", "seam_after", "tone_shift")}
            shifts = color["tone_shift"]
            if (isinstance(shifts, list) and len(shifts) == 3
                    and record.get("alignment") == _registration_key(candidate, evidence, color, workflow)):
                for shift in shifts:
                    number(shift, "边界校色偏移", -255, 255)
                for key in ("seam_before", "seam_after"):
                    number(color[key], "边界差异", 0, 255)
                return apply_verified_registration(proposed, context, sample, evidence), color
        except (OSError, ValueError, TypeError, KeyError, AttributeError, OverflowError, WorkflowError):
            pass
    return None


def _return(master, candidate, row, root, strengths=None, *, workflow=None, reuse_preview=None):
    box = row["context"]
    targets = _targets(row["geometry"])
    x, y, x1, y1 = _bounding_box(targets)
    protect = row["geometry"]["protect"]
    mask = _mask(master.size, targets, protect)
    if mask.getbbox() is None:
        raise WorkflowError("empty_mask", "硬保护覆盖了整个修复范围。")
    guide = load_image(root/"model-guide.png")
    proposed = load_image(candidate)
    if proposed.width*proposed.height > MAX_PIXELS:
        raise WorkflowError("image_too_large", "模型候选超过 2400 万像素。")
    proposed, _ = match_profile(proposed, guide)
    rw, rh = guide.size
    context = (0, 0, rw, rh)
    sample = _relative([x, y, x1, y1], box)
    # Bind the result to the pixels registration actually received, even if a path is overwritten.
    candidate_key = digest(proposed.tobytes()) if workflow is not None else None
    prior = _reuse_registration(reuse_preview, workflow, candidate_key, proposed, context, sample)
    origin = tuple(box[:2])
    recipe = row["recipe"]
    if prior is None:
        preserved = guide.copy()
        # Register with surrounding original features. New pixels never vote on their own placement.
        editable = _mask(master.size, targets, ())
        preserved.putalpha(ImageChops.invert(editable.crop(tuple(box))))
        restored = recover_canvas(preserved, proposed, context, rw, sample)
        normal, color = _boundary_match(master, restored.image, mask, origin, recipe["tone"])
    else:
        restored, color = prior
        normal = _apply_tone_shift(restored.image, color["tone_shift"])
    alignment = _registration_key(candidate_key, restored.evidence, color, workflow) if candidate_key is not None else None
    binding = {"rect": [x, y, x1-x, y1-y], "mapping": {"input_size": [rw, rh], "origin": origin}}
    feather = recipe["feather"]
    adaptive = bool(row.get("multi_region_blend"))
    if strengths is None and row.get("gentle_darkening"):
        strengths = _gentle_strengths(master,normal,origin,row)
        color["gentle_darkening"] = row["gentle_darkening"]
    if adaptive or strengths is not None:
        mask, widths = _soften_regions(master.size,targets,protect,feather,
                                      strengths if strengths is not None else [1]*len(targets), adaptive)
        color["region_feather_px"] = widths
        feather = 0
    if strengths is not None:
        color["region_strengths"] = strengths
    result, _, final_mask, checks = composite_patch(master, normal, binding, mask,
                                                    feather, recipe["opacity"])
    if not final_mask.getbbox():
        raise WorkflowError("empty_mask", "候选没有可回贴像素。")
    details = {"registration": restored.evidence, "registration_reused": prior is not None,
               "color": color, "checks": checks, "alignment": alignment}
    return result, details


def _save_result(image, destination, config):
    if config["format"] == "PNG":
        save_new_png(image, destination)
        return
    with tempfile.NamedTemporaryFile(prefix=".photo-export-", suffix=".tmp", dir=destination.parent, delete=False) as tmp:
        path = Path(tmp.name)
        try:
            image.save(tmp, "JPEG", quality=config["jpeg_quality"], subsampling=0, icc_profile=image.info.get("icc_profile"))
            tmp.close()
            _publish_asset_no_replace(path, destination)
        except FileExistsError as exc:
            raise WorkflowError("destination_exists", "导出文件已存在。") from exc
        finally:
            tmp.close()
            path.unlink(missing_ok=True)


def photo_workflow_render(job, export_id, candidate=None, preview_only=False, region_strengths=None,
                          reuse_preview_id=None):
    root, row = _read(job)
    if bool(candidate) != bool(row["context"]):
        raise WorkflowError("photo_candidate_mismatch", "请选择与当前任务相符的候选流程。")
    if type(preview_only) is not bool or (preview_only and not candidate and not row["geometry"].get("tone_regions")):
        raise WorkflowError("invalid_argument", "请先标记真人分区光色，或选择当前任务的候选。")
    if region_strengths is not None:
        count = len(_targets(row["geometry"]))
        if (not candidate or (count < 2 and not row.get("gentle_darkening"))
                or not isinstance(region_strengths, list) or len(region_strengths) != count):
            raise WorkflowError("invalid_argument", "各区域回贴强度须与当前候选的修复框一一对应。")
        region_strengths = [number(value, "区域回贴强度", 0, 1) for value in region_strengths]
        if not any(region_strengths):
            raise WorkflowError("empty_mask", "至少保留一个修复区的回贴强度。")
    config = delivery_settings(row["delivery"])
    workflow = _manifest_digest(row) if preview_only else None
    reuse_preview = None
    if reuse_preview_id is not None:
        if not preview_only:
            raise WorkflowError("invalid_argument", "只有候选预览可沿用同一任务的配准结果。")
        reuse_preview = _return_path(root, config, recipe_id(reuse_preview_id), True)
    selection = recipe_id(export_id)
    destination = _return_path(root, config, selection, preview_only)
    if destination.exists() or destination.is_symlink():
        raise WorkflowError("destination_exists", "此导出已存在。")
    image = load_image(root/"master.png")
    checks = {"model_calls_required": bool(candidate), "geometry_changed": row["changed_frame"]}
    alignment = None
    if candidate:
        image, detail = _return(image, candidate, row, root, region_strengths,
                                workflow=workflow, reuse_preview=reuse_preview)
        alignment = detail.pop("alignment", None)
        checks.update(detail)
        checks["checks"]["outside_mask_rgba_exact_in_file"] = config["format"] == "PNG"
    image = image.convert("RGB")
    _save_result(image, destination, config)
    outputs, hashes, errors = _comparisons(root, row, destination, fit=bool(row["geometry"].get("tone_regions")))
    results = {**_summary(root, row), "comparisons": outputs, "comparison_sha256": hashes, "comparison_errors": errors,
               "checks": checks, "sha256": file_digest(destination)}
    if preview_only:
        record = {"workflow": workflow, "sha256": results["sha256"], "checks": checks, "alignment": alignment,
                  "comparisons": hashes}
        atomic_json(destination.with_suffix(".json"), record)
        return {**results, "preview": str(destination), "preview_id": selection}
    return {**results, "destination": str(destination)}


def _return_path(root, config, selection, preview):
    suffix = "png" if config["format"] == "PNG" else "jpg"
    prefix = "review" if preview else "finish"
    return root/f"{prefix}-{selection}.{suffix}"


def _comparisons(root, row, destination, *, fit=False):
    r = row["geometry"]["review"]
    before = root/"before.png"
    full_before = root/"original.png" if row["changed_frame"] else before
    outputs, hashes, errors = {}, {}, {}
    decoded = {}
    for key, prior, title, crop in (
        ("full", full_before, "整图前后对照", None),
        ("detail", before, "局部前后对照", [r[0], r[1], r[2]-r[0], r[3]-r[1]]),
    ):
        path = comparison_path(destination, key)
        try:
            info = build(prior, destination, path, title, 900 if crop is None else 720, None, None, crop,
                         after_frame=row["geometry"]["crop"] if key == "full" and row["changed_frame"] else None,
                         decoded=decoded, fit=fit)
        except (OSError, ValueError) as exc:
            errors[key] = str(exc)
        else:
            outputs[key] = str(path)
            hashes[key] = info["page_sha256"]
        if prior != before:
            decoded.pop(prior, None)
    return outputs, hashes, errors


def photo_workflow_accept_preview(job, preview_id, preview_sha256):
    root, row = _read(job)
    selection = recipe_id(preview_id)
    config = delivery_settings(row["delivery"])
    preview = _return_path(root, config, selection, True)
    destination = _return_path(root, config, selection, False)
    try:
        if not (row["context"] or row["geometry"].get("tone_regions")):
            raise ValueError()
        record = _read_preview_record(preview, _manifest_digest(row))
        if (not isinstance(preview_sha256, str) or len(preview_sha256) != 64
                or record["sha256"] != preview_sha256):
            raise ValueError()
        publish_verified_copy(preview, destination, preview_sha256)
    except FileExistsError as exc:
        raise WorkflowError("destination_exists", "此导出文件已存在且内容不同。") from exc
    except (OSError, ValueError, TypeError, KeyError) as exc:
        raise WorkflowError("photo_preview_integrity", "预览已变化或不属于当前任务，请重新回贴预览。") from exc
    outputs, hashes, errors = publish_comparisons(preview, destination, record["comparisons"])
    return {**_summary(root, row), "destination": str(destination), "comparisons": outputs,
            "comparison_sha256": hashes, "comparison_errors": errors, "checks": record["checks"], "sha256": preview_sha256}
