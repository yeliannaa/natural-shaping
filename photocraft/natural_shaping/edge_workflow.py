"""Prepare and deliver a reusable right-edge Image workflow."""

from pathlib import Path
import json

from PIL import Image, ImageDraw, ImageFilter

from .comparison import build, comparison_path, publish_comparisons
from .edge_return import _integer, png_destination, prepare_edge_return, save_new_png
from .errors import WorkflowError
from .images import load_image, size_pair
from .presets import portable_text, text
from .storage import _is_link_or_reparse, atomic_json, file_digest, publish_verified_copy


PREPARE = "edge_workflow_prepare"
RENDER = "edge_workflow_render"
READ = "edge_workflow_read"
ACCEPT = "edge_workflow_accept_preview"


def _rect(value, width, height, name):
    if not isinstance(value, list) or len(value) != 4:
        raise WorkflowError("invalid_argument", name + " 需要 [x,y,宽,高]。")
    x = _integer(value[0], name, 0, width - 1)
    y = _integer(value[1], name, 0, height - 1)
    return [x, y, _integer(value[2], name, 1, width - x), _integer(value[3], name, 1, height - y)]


def _curve(value, name):
    if not isinstance(value, list) or not 2 <= len(value) <= 16:
        raise WorkflowError("invalid_argument", name + " 需要 2 到 16 个控制点。")
    points = []
    for point in value:
        if not isinstance(point, list) or len(point) != 2:
            raise WorkflowError("invalid_argument", "曲线控制点格式无效。")
        x, y = (_integer(p, name, 0, 255) for p in point)
        if points and (x <= points[-1][0] or y < points[-1][1]):
            raise WorkflowError("invalid_argument", "曲线必须单调且横坐标不可重复。")
        points.append((x, y))
    if points[0][0] != 0 or points[-1][0] != 255:
        raise WorkflowError("invalid_argument", "曲线横坐标须从 0 到 255。")
    return points


def _toned(img, config):
    if config is None:
        return img
    if not isinstance(config, dict) or set(config) - {"global", "local", "region", "feather"}:
        raise WorkflowError("invalid_argument", "光色预设格式无效。")
    def apply(im, points):
        lut = []
        for (x0, y0), (x1, y1) in zip(points, points[1:]):
            lut.extend(round(y0 + (y1 - y0) * (x - x0) / (x1 - x0)) for x in range(x0, x1))
        return im.point((lut + [points[-1][1]]) * 3)
    rgb = img.convert("RGB")
    if "global" in config:
        rgb = apply(rgb, _curve(config["global"], "全局曲线"))
    if "local" in config:
        x, y, w, h = _rect(config.get("region"), img.width, img.height, "局部调光")
        radius = _integer(config.get("feather", 0), "调光羽化", 0, 128)
        mask = Image.new("L", rgb.size)
        ImageDraw.Draw(mask).ellipse((x, y, x + w - 1, y + h - 1), fill=255)
        if radius:
            mask = mask.filter(ImageFilter.GaussianBlur(radius / 2.4))
        rgb = Image.composite(apply(rgb, _curve(config["local"], "局部曲线")), rgb, mask)
    rgb.putalpha(img.getchannel("A"))
    rgb.info = img.info.copy()
    return rgb


def _preset(raw, size):
    keys = {"schema", "edge_width", "guide_extension", "feather", "inset", "seam_shift", "primary_goal", "detail", "tone"}
    if not isinstance(raw, dict) or set(raw) - keys or raw.get("schema") != 1:
        raise WorkflowError("invalid_argument", "请选择有效的边缘扩图预设。")
    w, h = size
    extension = _integer(raw.get("edge_width"), "交付右扩宽度", 4, w // 2)
    inset = _integer(raw.get("inset", 0), "边缘内收", 0, min(256, extension // 2))
    extra = _integer(raw.get("guide_extension", extension + inset), "临时右扩宽度", extension + inset, extension + 512)
    feather = _integer(raw.get("feather", 32), "右缘羽化", 4, min(256, w - 1))
    shift = _integer(raw.get("seam_shift", 36), "最大接缝位移", 0, 48)
    detail = raw.get("detail")
    if detail is not None:
        allowed = {"context", "vertical", "vertical_feather", "inset", "goal"}
        if not isinstance(detail, dict) or set(detail) - allowed:
            raise WorkflowError("invalid_argument", "法杖等局部补全预设格式无效。")
        context = _rect(detail.get("context"), w + extra, h, "局部候选范围")
        dx, dy, dw, dh = context
        if dx >= w - feather:
            raise WorkflowError("invalid_argument", "局部裁片需要包含接缝左侧的保留区。")
        reach = dx + dw - (w + extension)
        detail_inset = _integer(detail.get("inset", 0), "局部内收", 0, min(256, extension // 2, reach))
        vertical = detail.get("vertical", [dy, dy + dh])
        if not isinstance(vertical, list) or len(vertical) != 2:
            raise WorkflowError("invalid_argument", "局部回贴行范围需要起止两行。")
        y0 = _integer(vertical[0], "局部回贴范围", dy, dy + dh - 1)
        y1 = _integer(vertical[1], "局部回贴范围", y0 + 1, dy + dh)
        detail = {"context": context, "vertical": [y0, y1], "inset": detail_inset,
                  "vertical_feather": _integer(detail.get("vertical_feather", 32), "局部羽化", 0, min(256, (y1 - y0) // 2)),
                  "goal": portable_text(text(detail.get("goal"), "局部要求", 2500))}
    return {"schema": 1, "edge_width": extension, "guide_extension": extra, "feather": feather,
            "inset": inset, "seam_shift": shift, "primary_goal": portable_text(text(raw.get("primary_goal"), "扩图要求", 2500)),
            "detail": detail, "tone": raw.get("tone")}


def _guide_prompt(width, height, known_width, goal):
    return (f"Outpaint the attached {width} by {height} photograph, keeping the same aspect ratio, composition and scale. "
            f"Keep the left {known_width} pixels exactly in place. Fill only the {width - known_width}-pixel transparent band on the right. "
            "Keep the existing subject, face, pose, makeup, costume, hands, props and lighting. "
            "Extend the background and only the missing parts of any existing object. Do not recrop, zoom or add borders. "
            + goal)


def edge_workflow_prepare(source, job, preset):
    original = Path(source).resolve()
    source_hash = file_digest(original) if original.is_file() else None
    image = load_image(original)
    if file_digest(original) != source_hash:
        raise WorkflowError("edge_workflow_integrity", "准备过程中原片发生变化，请重试。")
    w, h = image.size
    cfg = _preset(preset, (w, h))
    extra, width = cfg["guide_extension"], cfg["edge_width"]
    if (w + extra) * h > 24_000_000:
        raise WorkflowError("image_too_large", "临时画布超过 2400 万像素。")
    if image.getchannel("A").getextrema() != (255, 255):
        raise WorkflowError("invalid_argument", "起始原片必须具有完整像素覆盖。")
    before = Image.new("RGBA", (w + width, h))
    before.paste(image, (0, 0))
    before.info = image.info.copy()
    image = _toned(image, cfg["tone"])
    guide = Image.new("RGBA", (w + extra, h))
    guide.paste(image, (0, 0))
    guide.info = image.info.copy()
    master = guide.crop((0, 0, w + width, h))
    job = Path(job).resolve()
    if not job.parent.is_dir():
        raise WorkflowError("invalid_destination", "请选择存在的上级目录。")
    try:
        job.mkdir()
    except FileExistsError:
        raise WorkflowError("destination_exists", "请选择新的任务目录。") from None
    images = {"master.png": master, "image-guide.png": guide, "before.png": before}
    detail = cfg["detail"]
    prompts = {"primary": _guide_prompt(w + extra, h, w, cfg["primary_goal"])}
    if detail:
        x, y, dw, dh = detail["context"]
        images["detail-guide.png"] = guide.crop((x, y, x + dw, y + dh))
        prompts["detail"] = _guide_prompt(dw, dh, w - x, detail["goal"])
    for name, raster in images.items():
        save_new_png(raster, job / name)
    atomic_json(job / "workflow.json", {"schema": 1, "preset": cfg, "source_dimensions": [w, h],
        "source_sha256": source_hash, "assets": {name: file_digest(job / name) for name in images}, "prompts": prompts})
    return {"job": str(job), "master": str(job / "master.png"), "guide": str(job / "image-guide.png"),
            "detail_guide": str(job / "detail-guide.png") if detail else None,
            "dimensions": [w+width, h], "prompts": prompts}


def _job_config(job):
    folder = Path(job).resolve()
    manifest = folder / "workflow.json"
    try:
        if not manifest.is_file() or manifest.stat().st_size > 30_000:
            raise ValueError()
        value = json.loads(manifest.read_text(encoding="utf-8"))
        if value["schema"] != 1 or not isinstance(value["source_dimensions"], list) or len(value["source_dimensions"]) != 2:
            raise ValueError()
        image = folder / "master.png"
        files = {"master.png", "image-guide.png"}
        if value["preset"].get("detail"):
            files.add("detail-guide.png")
        if "before.png" in value["assets"]:
            files.add("before.png")
        for name in files:
            asset = folder / name
            if asset.is_symlink() or value["assets"][name] != file_digest(asset):
                raise ValueError()
        size = size_pair(value["source_dimensions"])
        cfg = _preset(value["preset"], size)
    except (ValueError, OSError, TypeError, KeyError):
        raise WorkflowError("edge_workflow_integrity", "任务清单或母版发生变化，请重新准备扩图任务。") from None
    return folder, image, cfg, size, folder / "before.png" if "before.png" in files else image


def edge_workflow_read(job):
    folder, master, cfg, (w, h), _ = _job_config(job)
    extra, width, detail = cfg["guide_extension"], cfg["edge_width"], cfg["detail"]
    guide = folder / "image-guide.png"
    detail_guide = folder / "detail-guide.png" if detail else None
    if not guide.is_file() or detail_guide is not None and not detail_guide.is_file():
        raise WorkflowError("edge_workflow_integrity", "扩图任务缺少生成参考图。")
    prompts = {"primary": _guide_prompt(w + extra, h, w, cfg["primary_goal"])}
    if detail:
        x, _, dw, dh = detail["context"]
        prompts["detail"] = _guide_prompt(dw, dh, w - x, detail["goal"])
    return {"job": str(folder), "master": str(master), "guide": str(guide),
            "detail_guide": str(detail_guide) if detail else None,
            "dimensions": [w + width, h], "prompts": prompts}


def edge_workflow_render(job, candidate, destination, detail_candidate=None, preview_only=False):
    path = png_destination(destination)
    folder, base, cfg, (w, h), original = _job_config(job)
    detail = cfg["detail"]
    if type(preview_only) is not bool:
        raise WorkflowError("invalid_argument", "预览设置必须明确。")
    if preview_only and (not detail or detail_candidate or path.parent.resolve() != folder or not path.stem.startswith("review-")):
        raise WorkflowError("edge_workflow_detail", "整图先审需在本任务目录创建独立预览。")
    if detail and not detail_candidate and not preview_only:
        raise WorkflowError("edge_workflow_detail", "此预设需要检查指定局部。请加入局部候选后合成。")
    if detail_candidate and not detail:
        raise WorkflowError("edge_workflow_detail", "当前预设没有指定局部候选范围。")
    common = {"edge_width": cfg["edge_width"], "feather": cfg["feather"]}
    prep_cfg = {**common, "context": [0, 0, w + cfg["guide_extension"], h], "inset": cfg["inset"]}
    master, layer, origin, evidence = prepare_edge_return(base, candidate, prep_cfg,
        recover_framing=True, seam_shift=cfg["seam_shift"])
    if master.size != (w + cfg["edge_width"], h):
        raise WorkflowError("edge_workflow_integrity", "母版尺寸与任务不一致。")
    if detail_candidate:
        detail_cfg = {**common, **{key: detail[key] for key in ("context", "vertical", "vertical_feather", "inset")}}
        _, patch, (x, y), detail_evidence = prepare_edge_return(base, detail_candidate, detail_cfg,
            recover_framing=True, seam_shift=cfg["seam_shift"])
        ox, oy = origin
        if x != ox:
            raise WorkflowError("edge_workflow_integrity", "局部与整图回贴蒙版边界不一致。")
        alpha = layer.getchannel("A")
        weight = patch.getchannel("A").crop((patch.width - 1, 0, patch.width, patch.height))
        weight = weight.resize(patch.size, Image.Resampling.NEAREST)
        box = (0, y - oy, patch.width, y - oy + patch.height)
        rgb = Image.composite(patch.convert("RGB"), layer.crop(box).convert("RGB"), weight)
        layer.paste(rgb, box[:2])
        layer.putalpha(alpha)
        evidence["detail"] = detail_evidence
    master.alpha_composite(layer, dest=origin)
    if master.getchannel("A").getextrema() != (255, 255):
        raise WorkflowError("edge_return_coverage", "最终裁幅仍有透明空洞。")
    save_new_png(master.convert("RGB"), path)
    comparisons, hashes, comparison_errors = _comparisons(original, path, (w, h), cfg)
    if preview_only:
        atomic_json(path.with_suffix(".json"), {"preview_sha256": file_digest(path),
            "workflow_sha256": file_digest(folder / "workflow.json"), "comparisons": hashes})
        return {**evidence, "preview": str(path.resolve()), "dimensions": list(master.size),
                "comparisons": comparisons, "comparison_sha256": hashes, "comparison_errors": comparison_errors}
    return {**evidence, "destination": str(path.resolve()), "dimensions": list(master.size),
            "automatic_coverage": True, "comparisons": comparisons, "comparison_sha256": hashes,
            "comparison_errors": comparison_errors}


def edge_workflow_accept_preview(job, preview, destination):
    folder, _, cfg, size, original = _job_config(job)
    path = png_destination(destination)
    source = Path(preview)
    receipt = source.with_suffix(".json")
    try:
        if (path.parent.resolve() != folder or not path.stem.startswith("finish-")
                or source.parent.resolve() != folder or not source.stem.startswith("review-")
                or source.suffix.lower() != ".png" or _is_link_or_reparse(source) or _is_link_or_reparse(receipt)
                or receipt.stat().st_size > 4096):
            raise ValueError()
        record = json.loads(receipt.read_text("utf-8"))
        reviewed = record.pop("comparisons", None)
        if record != {"preview_sha256": file_digest(source), "workflow_sha256": file_digest(folder/"workflow.json")} or (
                reviewed is not None and (not isinstance(reviewed, dict)
                or not set(reviewed).issubset({"full", "detail"})
                or any(not isinstance(value, str) or len(value) != 64 for value in reviewed.values()))):
            raise ValueError()
    except (OSError, ValueError, TypeError, AttributeError) as exc:
        raise WorkflowError("edge_workflow_integrity", "找不到同一任务的已核对预览，或预览内容已变化。") from exc
    image = load_image(source)
    if (file_digest(source) != record["preview_sha256"]
            or image.size != (size[0] + cfg["edge_width"], size[1])
            or image.getchannel("A").getextrema() != (255, 255)):
        raise WorkflowError("edge_workflow_integrity", "读取期间预览图已变化。")
    if reviewed is None:
        save_new_png(image.convert("RGB"), path)
        comparisons, hashes, comparison_errors = _comparisons(original, path, size, cfg)
    else:
        try:
            publish_verified_copy(source, path, record["preview_sha256"])
        except FileExistsError as exc:
            raise WorkflowError("destination_exists", "请选择一个新的 PNG 文件名。") from exc
        except (OSError, ValueError) as exc:
            raise WorkflowError("edge_workflow_integrity", "读取期间预览图已变化。") from exc
        comparisons, hashes, comparison_errors = publish_comparisons(source, path.resolve(), reviewed)
    return {"destination": str(path.resolve()), "dimensions": list(image.size),
            "accepted_primary_preview": True, "comparisons": comparisons, "comparison_sha256": hashes,
            "comparison_errors": comparison_errors}


def _comparisons(before, image, size, config):
    w, h = size
    delivery_width = w + config["edge_width"]
    detail = config["detail"]
    if detail:
        x, y, cw, ch = detail["context"]
        region = (x, y, min(cw, delivery_width - x), min(ch, h - y))
    else:
        x = max(0, w - max(config["feather"] * 3, 64))
        region = (x, 0, delivery_width - x, h)
    specifications = (("full", "整图前后对照", None, 1080),
                      ("detail", "右缘局部前后对照", region, 720))
    outputs, hashes, errors = {}, {}, {}
    decoded = {}
    for key, title, crop, height in specifications:
        output = comparison_path(image, key)
        try:
            info = build(before, image, output, title, height, None, None, crop, decoded=decoded)
        except (OSError, ValueError) as exc:
            errors[key] = str(exc)
        else:
            outputs[key] = str(output.resolve())
            hashes[key] = info["page_sha256"]
    return outputs, hashes, errors
